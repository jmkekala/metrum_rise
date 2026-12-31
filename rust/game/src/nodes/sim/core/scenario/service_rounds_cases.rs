// SPDX-License-Identifier: GPL-3.0-or-later

//! The city's own vehicles as a part of the day (`docs/traffic.md` "Service vehicles"): cars brake
//! for them and they empty the bins, so a loaded city, another number of workers and somebody
//! looking on must leave the day as it is. So with the hospital's ambulances (`CIV-04`).

use super::super::frame::FRAME_DT_S;
use super::super::service_rounds::Duty;
use super::super::street_scene::place_explicit;
use super::census_fixtures::busy_town;
use super::save_fixtures::{agent_states, differing_tables, save, save_and_load};
use super::hospital_fixtures;
use crate::assets::scan_pack_dir;
use crate::nodes::sim::core::SimCore;
use crate::simulation::core::scheduler::{SLOTS_PER_HOUR, SLOTS_PER_MINUTE};
use crate::simulation::economy::agents::{AgentHandle, MODE_CAR, ON_CALL_SPEED_FACTOR};
use crate::simulation::economy::definitions::{
    load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use crate::simulation::economy::fiscal::POLICY_HOSPITAL_FEE;
use crate::simulation::economy::households::happiness::CAUSES;
use crate::simulation::parcels::hash::fnv1a;
use godot::prelude::Vector2;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const BASES: [&str; 2] = [
    "upkeep:building.government.katuvarikko",
    "upkeep:building.government.jateasema",
];

// The busy starter town with a depot, a waste station and a hospital with two ambulances beside its
// main street, in the night after they came or as soon after as a garbage truck stands at bins with
// its check on the way while a sweeper is on the road, and with an ambulance out: the bins of its
// eight days are partly full, some to overflowing.
fn served_town() -> SimCore {
    let (mut core, mut fetched) = (busy_town().core, Fetched::default());
    let [homes, dirty] = on_dirty_streets(&core);
    assert!(homes > 0 && dirty == homes, "{dirty} of {homes} families without a depot");
    let mods = concat!(env!("CARGO_MANIFEST_DIR"), "/../../godot/bootstrap/mods");
    for pack in scan_pack_dir(Path::new(mods)).packs {
        for (manifest, dir) in pack.assets {
            if BASES.contains(&manifest.qualified_id(&pack.pack.pack_id).as_str()) {
                core.allocator.registry.register(&pack.pack.pack_id, manifest, dir);
            }
        }
    }
    hospital_fixtures::register(&mut core, true);
    for base in BASES.into_iter().chain([hospital_fixtures::WITH_BAYS]) {
        let mut spots = (0..24).flat_map(|k| [-30.0, 30.0].map(|z| Vector2::new(-420.0 - 25.0 * k as f32, z)));
        let placed = spots.find_map(|at| place_explicit(&mut core, base, at).ok());
        assert!(placed.is_some(), "no room for {base}");
    }
    assert!(core.set_fiscal_policy_value(POLICY_HOSPITAL_FEE, 140.0));
    let day = core.time.day_index;
    let came = core.time.absolute_slot();
    let busy = |core: &SimCore| core.seen_services().any(|v| v.works) && sweeps(core);
    while core.time.day_index == day || core.time.minute_of_day < 720 || !busy(&core) {
        fetched.look(&core);
        core.step_frame(FRAME_DT_S);
        assert!(core.time.day_index < day + 3, "no sweeper was out while a truck stood at bins");
    }
    let hours = (core.time.absolute_slot() - came) / SLOTS_PER_HOUR;
    fetched.report(&format!("in the {hours} h since the hospital came"));
    // Somebody more falls ill at home, for whom an ambulance goes at once.
    let hospital = core.households.hospitals.rows()[0].building;
    let patient = (0..core.agents.len()).find(|&i| {
        let was = std::mem::replace(&mut core.agents.agents.ill[i], 1);
        let falls_ill = was == 0 && core.households.wants_bed(i, &core.agents);
        if !falls_ill {
            core.agents.agents.ill[i] = was;
        }
        falls_ill
    });
    let patient = patient.expect("somebody well is at home");
    core.allocator.count_ill_worker(core.agents.work_building[patient], true);
    hospital_fixtures::call(&mut core, patient, hospital);
    assert!(!hospital_fixtures::ambulances(&core).is_empty());
    core
}

fn sweeps(core: &SimCore) -> bool {
    core.seen_services().any(|v| v.duty == Duty::Sweep && v.on_lane)
}

// The families with a home and those of them who feel their street is dirty (`CIV-10`).
fn on_dirty_streets(core: &SimCore) -> [usize; 2] {
    let (catalog, tuning) =
        (load_runtime_economy_catalog().unwrap(), load_runtime_economy_tuning().unwrap());
    let (_, streets) = CAUSES.iter().find(|(name, _)| *name == "streets").unwrap();
    let housed = (0..core.households.households.len())
        .map(|id| core.cause_inputs(id, &catalog, &tuning))
        .filter(|inputs| inputs.home.is_some());
    housed.fold([0; 2], |[all, dirty], inputs| {
        [all + 1, dirty + usize::from(streets(&inputs, &tuning.happiness).points < 0)]
    })
}

// The residents in a hospital bed (`CIV-04`) whose illness has a day left.
fn in_beds(core: &SimCore) -> Vec<AgentHandle> {
    let last = load_runtime_economy_tuning().unwrap().illness.days;
    (0..core.agents.len())
        .filter(|&i| core.agents.is_in_bed(i) && core.agents.ill_day(i) < last)
        .map(|i| core.agents.handles.handle(i))
        .collect()
}

// The hospital's fetches as seen from frame to frame, in slots.
#[derive(Default)]
struct Fetched {
    // Each open fetch of a patient, by its asking: the patient, when first seen, when its ambulance
    // left.
    open: Vec<(AgentHandle, u64, Option<u64>)>,
    // From the call to the bed, for each patient an ambulance brought.
    to_bed: Vec<u64>,
    // How long each ambulance was out.
    out: Vec<u64>,
    // The most patients without an ambulance on its way at once.
    waiting: usize,
    // The most an ambulance drove on a road, in times its limit.
    fastest: f32,
    // Since when each vehicle in a lane has stood where it is, by its render id, and the longest that
    // any stood, in slots.
    places: HashMap<u64, (usize, u32, u64)>,
    stood: u64,
}

impl Fetched {
    fn look(&mut self, core: &SimCore) {
        let now = core.time.absolute_slot();
        self.look_at_the_road(core, now);
        let fetches = core.households.hospitals.rows().iter().flat_map(|row| row.fetches());
        let fetches: Vec<_> = fetches.filter(|fetch| !fetch.who.agent.is_none()).collect();
        self.waiting = self.waiting.max(fetches.iter().filter(|f| f.vehicle.is_none()).count());
        let Self { open, to_bed, out, .. } = self;
        open.retain(|&(patient, asked, left)| {
            let goes_on = fetches.iter().any(|fetch| fetch.who.agent == patient);
            if !goes_on {
                out.extend(left.map(|left| now - left));
                let brought = core.agents.resolve_agent(patient).is_some_and(|i| core.agents.is_in_bed(i));
                to_bed.extend(brought.then_some(now - asked));
            }
            goes_on
        });
        for fetch in fetches {
            let at = open.iter().position(|row| row.0 == fetch.who.agent).unwrap_or_else(|| {
                open.push((fetch.who.agent, now, None));
                open.len() - 1
            });
            if !fetch.vehicle.is_none() {
                open[at].2.get_or_insert(now);
            }
        }
    }

    fn look_at_the_road(&mut self, core: &SimCore, now: u64) {
        let (agents, lanes) = (&core.agents, &core.transit_network.lane_system.lanes);
        for i in 0..agents.len() {
            let (id, lane) = (agents.render_id[i], agents.current_lane_id[i]);
            if agents.transit_mode[i] != MODE_CAR || lane == usize::MAX {
                self.places.remove(&id);
                continue;
            }
            let at = agents.lane_distance[i].to_bits();
            let place = self.places.entry(id).or_insert((lane, at, now));
            if (place.0, place.1) != (lane, at) {
                *place = (lane, at, now);
            }
            self.stood = self.stood.max(now - place.2);
        }
        for i in hospital_fixtures::ambulances(core) {
            let edge = lanes.get(agents.current_lane_id[i]).map(|lane| lane.edge_id);
            if let Some(edge) = edge.and_then(|edge| core.region_graph.get_edge(edge)) {
                self.fastest = self.fastest.max(agents.speed[i] / edge.speed_limit);
            }
        }
    }

    fn report(&self, what: &str) {
        let hours = |slots: u64| slots as f64 / SLOTS_PER_HOUR as f64;
        let most = |all: &[u64]| hours(all.iter().copied().max().unwrap_or(0));
        let mean = hours(self.to_bed.iter().sum()) / self.to_bed.len().max(1) as f64;
        eprintln!(
            "AMBULANCES {what}: {} ended with an ambulance, {} brought to bed in {mean:.2} h, at most \
             {:.2} h, out at most {:.2} h, {} waiting at most, {:.3} times the limit at most, a \
             vehicle stood {} s at most",
            self.out.len(), self.to_bed.len(), most(&self.to_bed), most(&self.out), self.waiting,
            self.fastest, self.stood / SLOTS_PER_MINUTE,
        );
        // On a call an ambulance drives faster than the limit, and nobody stands for good.
        assert!(self.fastest > 1.0 && self.fastest <= ON_CALL_SPEED_FACTOR + 1e-5, "{}", self.fastest);
        assert!(self.stood <= 240 * SLOTS_PER_MINUTE, "{} slots", self.stood);
    }
}

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("metrum-services-{name}-{}.sqlite", std::process::id()))
}

// The agents, the bins, the service vehicles, and the whole raw save, which is left at `file`.
fn state(core: &mut SimCore, file: &Path) -> [u64; 4] {
    let hash = |text: String| fnv1a(text.as_bytes());
    let agents = hash(format!("{:?}", agent_states(core)));
    let bins = hash(format!("{:?}", core.saved_garbage()));
    let vehicles: Vec<_> = (core.seen_services())
        .map(|v| (v.id, v.duty, v.at, v.dir, v.speed.to_bits(), v.works))
        .collect();
    let vehicles = hash(format!("{vehicles:?} {}", core.saved_services().unwrap()));
    save(core, file);
    [agents, bins, vehicles, fnv1a(&std::fs::read(file).unwrap())]
}

fn run_hour(core: &mut SimCore, mut look: impl FnMut(&mut SimCore)) {
    loop {
        look(core);
        if core.step_frame(FRAME_DT_S).hourly_ticks > 0 {
            return;
        }
    }
}

#[test]
fn a_served_towns_day_is_the_same_after_a_load_on_any_workers_and_with_somebody_looking() {
    let (mut core, mut fetched) = (served_town(), Fetched::default());
    let [live_file, file] = ["live", "other"].map(temp);
    let mut load = || save_and_load(&mut core, &file);
    let (mut loaded, mut alone, mut eight, mut seen) = (load(), load(), load(), load());
    let [one, more] = [1, 8].map(|n| rayon::ThreadPoolBuilder::new().num_threads(n).build().unwrap());
    // Somebody looks at every building's bins in turn and the city is drawn.
    let mut frame = 0;
    let mut look = |core: &mut SimCore| {
        frame += 1;
        let i = frame % core.allocator.buildings.len();
        core.prepare_site_queries();
        if core.garbage_is_planned(i) {
            core.garbage_of(i);
        }
        if frame % 64 == 0 {
            core.build_snapshot();
        }
    };

    let start = state(&mut core, &live_file);
    let (loads, mut rested, mut worked) = (core.service_loads(Duty::Collect), false, false);
    let mut healed = 0;
    for hour in 0..=24 {
        if hour > 0 {
            let patients = in_beds(&core);
            run_hour(&mut core, |core| fetched.look(core));
            healed += (patients.into_iter())
                .filter_map(|patient| core.agents.resolve_agent(patient))
                .filter(|&i| core.agents.ill[i] == 0)
                .count();
            run_hour(&mut loaded, |_| {});
            one.install(|| run_hour(&mut alone, |_| {}));
            more.install(|| run_hour(&mut eight, |_| {}));
            run_hour(&mut seen, &mut look);
        }
        let live = state(&mut core, &live_file);
        eprintln!("day {} minute {}: {live:016x?}", core.time.day_index, core.time.minute_of_day);
        for (other, what) in [(&mut loaded, "loaded"), (&mut alone, "1 worker"), (&mut eight, "8 workers")] {
            assert_eq!(
                live, state(other, &file),
                "{what}, hour {hour}: [agents, bins, vehicles, save] differ, tables {:?}",
                differing_tables(&live_file, &file)
            );
        }
        // What is drawn may lay yards, which a save holds; nothing the day is made of may change.
        assert_eq!(live[..3], state(&mut seen, &file)[..3], "looked at, hour {hour}");
        rested |= core.service_loads(Duty::Sweep) == [(0, true); 4];
        worked |= core.service_loads(Duty::Collect) != loads;
    }
    // The trucks have worked, and the sweepers were home between two nights.
    assert!(rested, "the sweepers never came home");
    eprintln!("{healed} patients healed, {} in bed", in_beds(&core).len());
    assert!(healed > 0, "nobody healed in a hospital bed");
    // Their families paid for it, and the budget says so.
    let [closed, open] = [&core.households.last_day_totals, &core.households.day_totals]
        .map(|day| day.hospital_fees);
    eprintln!("hospital fees {closed:.2} in the closed day, {open:.2} since");
    assert!(closed + open > 0.0, "nobody paid the hospital fee");
    assert_eq!(core.budget_history.back().unwrap().hospital_fees, closed);
    fetched.report("the day");
    assert!(!fetched.to_bed.is_empty(), "no ambulance brought anyone to bed");
    // Each ambulance at home is drawn in its bay, in the loaded city too, which showed none before.
    let drawn = [&mut core, &mut loaded, &mut seen].map(hospital_fixtures::assert_drawn);
    assert_eq!(drawn, [drawn[0]; 3]);
    // The depot's streets are swept, so the families on them lack nothing there.
    let [homes, dirty] = on_dirty_streets(&core);
    assert!(dirty < homes, "{dirty} of {homes} families beside a depot");
    assert!(worked && start[1] != state(&mut core, &live_file)[1]);
    for file in [live_file, file] {
        let _ = std::fs::remove_file(file);
    }
}
