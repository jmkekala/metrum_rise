// SPDX-License-Identifier: GPL-3.0-or-later

//! Site-only batches. A catalog owns its jobs, so late results cannot enter another catalog.

use super::machines;
use super::plan::{CRANE_BASES_M, Thing};
use super::slice::{self, Model};
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::render::building_lod::{self, spatial::SpatialBatches, window_lighting::WindowUse};
use crate::nodes::sim::render::buildings::building_part_pose;
use crate::assets::BodyClass;
use crate::nodes::sim::render::vehicle_catalogue::{TIERS, VehicleCatalogue};
use crate::simulation::buildings::allocator::LotRect;
use glam::{Mat4, Quat, Vec3, Vec4Swizzles};
use godot::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

#[derive(Default)]
struct Buffer {
    previous: Vec<f32>,
    rows: Vec<f32>,
}

#[derive(Default)]
struct Batches(BTreeMap<[i32; 3], Buffer>);

impl Batches {
    fn push(&mut self, key: [i32; 3], pose: Mat4, custom: [f32; 4]) {
        let buffer = &mut self.0.entry(key).or_default().rows;
        buffer.extend(building_lod::pack_transform(pose));
        buffer.extend(custom);
    }

    fn pieces(&mut self, kind: i32, pose: Mat4, pieces: &[Mat4]) {
        if pieces.is_empty() {
            return;
        }
        let rows = &mut self.0.entry([kind, 0, 0]).or_default().rows;
        for piece in pieces {
            rows.extend(building_lod::pack_transform(pose * *piece));
            rows.extend([0.0; 4]);
        }
    }

    fn one(&mut self, model: SiteModel, tier: usize, pose: Mat4) {
        self.push([FIRST_MODEL - model as i32, tier.min(1) as i32, 0], pose, [0.0; 4]);
    }

    // Puts the batches that are not as they were into `result`.
    fn changes(&mut self, result: &mut VarDictionary) {
        for (&[kind, tier, scheme], buffer) in &mut self.0 {
            if buffer.previous != buffer.rows {
                result.set(Vector3i::new(kind, tier, scheme), PackedFloat32Array::from(&buffer.rows[..]));
                std::mem::swap(&mut buffer.previous, &mut buffer.rows);
            }
            buffer.rows.clear();
        }
    }
}

// All that the still rows of one site depend on.
#[derive(Clone, PartialEq)]
pub(super) struct Seen {
    id: usize,
    pub asset: String,
    pub key: u64,
    pub at: Vec3,
    pub facing: [f32; 2],
    pub p: f32,
    tier: usize,
    is_sliced: bool,
    pub is_night: bool,
    vehicles: u64,
}

#[derive(Default)]
pub(crate) struct Draw {
    pub(super) models: HashMap<String, Arc<OnceLock<Model>>>,
    still: Batches,
    // The digger and the crane alone: their rows are new every frame.
    moving: Batches,
    // What `still` was made from.
    pub(super) seen: Vec<Seen>,
    // The world was replaced: `still` holds the old one's rows, also when the new one has no site.
    is_stale: bool,
    /// The generation of the site rows last followed.
    pub(crate) generation: u64,
    // Whether the game runs.
    pub(super) runs: bool,
    // How long the diggers have dug and the cranes swung, seconds: while the game runs, by day.
    dug_s: f64,
    swung_s: f64,
    last: Option<Instant>,
    #[cfg(debug_assertions)]
    pub(crate) forced: Option<(usize, f32)>,
}

impl Draw {
    pub(crate) fn reset_world(&mut self) {
        #[cfg(debug_assertions)]
        { self.forced = None; }
        self.seen.clear();
        self.is_stale = true;
    }

    fn override_site(&self) -> Option<(usize, f32)> {
        #[cfg(debug_assertions)]
        { self.forced }
        #[cfg(not(debug_assertions))]
        { None }
    }

    pub(crate) fn forced_index(&self) -> Option<usize> {
        self.override_site().map(|(id, _)| id)
    }
}

const CONCRETE: i32 = -1;
const REBAR: i32 = -2;
const WOOD: i32 = -3;
const STEEL: i32 = -4;
const DECK: i32 = -5;
const NET: i32 = -6;
const SAND: i32 = -7;
const SHEET: i32 = -8;
const HEAP: i32 = -9;
// The models of `SITE_MODELS` count down from here, the vehicles' buckets are the tier of this.
const FIRST_MODEL: i32 = -20;
const VEHICLE: i32 = -100;

// The site rows' progress goes by such steps: at every one of them all of the still rows are made anew.
const STEPS: f32 = 1000.0;
// Nobody works between these hours: fewer cars, and the machines rest.
const NIGHT_FROM: u16 = 21;
const NIGHT_TO: u16 = 6;

macro_rules! site_models {
    ($($name:ident $path:literal),* $(,)?) => {
        #[derive(Clone, Copy)]
        enum SiteModel { $($name),* }
        /// The models of the things on a site by number, `file/node` where a file holds several.
        pub(crate) const SITE_MODELS: &[&str] = &[$($path),*];
    };
}

site_models! {
    Digger "digger/digger",
    House "digger/house",
    Boom "digger/boom",
    Stick "digger/stick",
    Bucket "digger/bucket",
    BoomLeft "digger/boom_ram_l_barrel",
    BoomLeftRod "digger/boom_ram_l_rod",
    BoomRight "digger/boom_ram_r_barrel",
    BoomRightRod "digger/boom_ram_r_rod",
    StickRam "digger/stick_ram_barrel",
    StickRod "digger/stick_ram_rod",
    BucketRam "digger/bucket_ram_barrel",
    BucketRod "digger/bucket_ram_rod",
    CraneBase "crane_base",
    CraneSection "crane_section",
    CraneTop "crane_top/crane_top",
    CraneTrolley "crane_top/crane_trolley",
    CraneRope "crane_top/crane_rope",
    CraneHook "crane_top/crane_hook",
    Load "site_load",
    Hut "site_hut",
    Stair "site_stair",
    Toilet "site_toilet",
    Skip "site_skip",
    Bricks "site_bricks",
    Blocks "site_blocks",
    Timber "site_timber",
    Mixer "site_mixer",
    Rebar "site_rebar",
    Lamp "site_lamp",
    Fence "site_fence",
}

// The digger's in the order `machines::digger` poses them.
const DIGGER: [SiteModel; machines::DIGGER_PARTS] = [
    SiteModel::Digger, SiteModel::House, SiteModel::Boom, SiteModel::Stick, SiteModel::Bucket,
    SiteModel::BoomLeft, SiteModel::BoomLeftRod, SiteModel::BoomRight, SiteModel::BoomRightRod,
    SiteModel::StickRam, SiteModel::StickRod, SiteModel::BucketRam, SiteModel::BucketRod,
];

// What stands still on the plot at progress `p`.
fn furnish(rows: &mut Batches, model: &Model, pose: Mat4, seen: &Seen, vehicles: &VehicleCatalogue) {
    let (p, tier) = (seen.p, seen.tier);
    if p < 0.985 && tier < 2 {
        for &panel in &model.plan.fence {
            rows.one(SiteModel::Fence, tier, pose * panel);
        }
    }
    let mut vehicle = |class: BodyClass, which: u64, at: Mat4| {
        let Some(drawn) = vehicles.pick(class, seen.key.wrapping_add(which)) else { return };
        // Every tier: each one's material draws it at its own distances alone.
        for tier in 0..TIERS {
            let bucket = usize::from(drawn.look) * TIERS + tier;
            rows.push([VEHICLE, bucket as i32, 0], at, drawn.custom(0.0, 0));
        }
    };
    for thing in &model.plan.things {
        if let Thing::Van | Thing::Car(_) = thing.thing {
            let at = pose * thing.pose;
            match thing.thing {
                Thing::Van if (0.03..0.955).contains(&p) => vehicle(BodyClass::Van, 0, at),
                Thing::Car(i) if (0.03..0.93).contains(&p) && !seen.is_night =>
                    vehicle(BodyClass::Car, u64::from(i) + 1, at),
                _ => {}
            }
        }
    }
    for thing in &model.plan.things {
        let at = pose * thing.pose;
        let (kind, from, to) = match thing.thing {
            Thing::Hut | Thing::HutOnHut => {
                if p < 0.93 {
                    rows.one(SiteModel::Hut, tier, at);
                    if thing.thing == Thing::HutOnHut && p > 0.10 {
                        rows.one(SiteModel::Hut, tier, at * Mat4::from_translation(Vec3::new(0.0, 2.82, 0.0)));
                        rows.one(SiteModel::Stair, tier, at);
                    }
                }
                continue;
            }
            Thing::Digger => {
                if p < 0.62 && tier < 2 {
                    let left = if p < 0.4 { 1.0 } else { 1.0 - (p - 0.4) * 3.0 };
                    let size = 2.3 * (0.75 + p.min(0.34) * 0.75) * left;
                    rows.push([HEAP, 0, 0], at * Mat4::from_translation(Vec3::new(5.1, 0.0, 2.7))
                        * Mat4::from_scale(Vec3::splat(size)), [0.0; 4]);
                }
                continue;
            }
            Thing::Crane | Thing::IdleDigger | Thing::Van | Thing::Car(_) => continue,
            Thing::Toilet => (SiteModel::Toilet, 0.0, 0.92),
            Thing::Lamp => (SiteModel::Lamp, 0.0, 0.92),
            Thing::Skip => (SiteModel::Skip, 0.10, 0.94),
            Thing::Rebar => (SiteModel::Rebar, 0.0, 0.45),
            Thing::Bricks => (SiteModel::Bricks, 0.08, 0.80),
            Thing::Blocks => (SiteModel::Blocks, 0.08, 0.80),
            Thing::Timber => (SiteModel::Timber, 0.08, 0.80),
            Thing::Mixer => (SiteModel::Mixer, 0.08, 0.80),
        };
        if tier < 2 && p >= from && p < to {
            rows.one(kind, tier, at);
        }
    }
}

// The digger and the crane, `dug_s` and `swung_s` into their work.
fn machines(rows: &mut Batches, model: &Model, pose: Mat4, seen: &Seen, cut: f32, dug_s: f64, swung_s: f64) {
    let (p, tier) = (seen.p, seen.tier);
    // No two next to each other in step.
    let apart = f64::from((seen.key >> 8) as u8) / 255.0;
    for thing in &model.plan.things {
        let at = pose * thing.pose;
        match thing.thing {
            Thing::Digger | Thing::IdleDigger if p < 0.34 => {
                let time = (thing.thing == Thing::Digger).then_some(dug_s + apart * machines::DIG_S);
                let parts = if tier == 0 { machines::DIGGER_PARTS } else { machines::DIGGER_LOW_PARTS };
                for (part, own) in machines::digger(time).into_iter().zip(DIGGER).take(parts) {
                    rows.one(own, tier, at * part);
                }
            }
            Thing::Crane if (0.10..0.86).contains(&p) => {
                let aim = model.middle - thing.pose.w_axis.xz();
                let crane = machines::crane(swung_s, model.top, cut, aim, seen.key & 1 == 1);
                let base = thing.room[1].min_element() * 2.0 / CRANE_BASES_M[0];
                rows.one(SiteModel::CraneBase, tier, at * Mat4::from_scale(Vec3::new(base.min(1.0), 1.0, base.min(1.0))));
                for i in 0..crane.sections {
                    rows.one(SiteModel::CraneSection, tier, at * machines::section(i));
                }
                rows.one(SiteModel::CraneTop, tier, at * crane.top);
                rows.one(SiteModel::CraneTrolley, tier, at * crane.trolley);
                rows.one(SiteModel::CraneRope, tier, at * crane.rope);
                rows.one(SiteModel::CraneHook, tier, at * crane.hook);
                if let Some(load) = crane.load {
                    rows.one(SiteModel::Load, tier, at * load);
                }
            }
            _ => {}
        }
    }
}

fn stage(rows: &mut Batches, model: &Model, pose: Mat4, p: f32, tier: usize, cut: f32) {
    if p >= 1.0 {
        return;
    }
    if p <= 0.12 {
        rows.pieces(CONCRETE, pose * Mat4::from_scale(Vec3::new(1.0, 1.5, 1.0)), &model.floors[0].slab);
        if tier == 0 {
            rows.pieces(REBAR, pose, &model.bars);
        }
        return;
    }
    if p < 0.72 {
        let index = (cut / 3.0).floor() as usize;
        if let Some(floor) = model.floors.get(index) {
            let y = index as f32 * 3.0;
            let h = (cut - y).max(0.01);
            rows.pieces(CONCRETE, pose, &floor.slab);
            for &band in &floor.band {
                let mut wall = band;
                wall.y_axis.y = h;
                wall.w_axis.y = y + h * 0.5;
                rows.push([CONCRETE, 0, 0], pose * wall, [0.0; 4]);
            }
        }
    }
    let pole = if model.timber { WOOD } else { STEEL };
    for (i, lift) in model.lifts.iter().enumerate().take(model.shown_lifts(p, cut)) {
        let y = i as f32 * 2.0;
        if tier < 2 {
            rows.pieces(pole, pose, &lift.posts);
            rows.pieces(DECK, pose, &lift.decks);
            if tier == 0 {
                rows.pieces(pole, pose, &lift.rails);
            }
        }
        if !model.timber && y < model.top * (0.82 - p) / 0.07 {
            rows.pieces(NET, pose, &lift.sheets);
        } else if tier == 2 {
            rows.pieces(SHEET, pose, &lift.sheets);
        }
    }
}

fn sand(rows: &mut Batches, pose: Mat4, lot: LotRect, p: f32) {
    let [w, d] = lot.size();
    let pad = slice::box_at(lot.centre().into(), 0.045, Vec3::new(w - 0.4, 0.02, d - 0.4));
    rows.push([SAND, 0, 0], pose * pad, [p, 0.0, 0.0, 0.0]);
}

impl Draw {
    /// Whether sites are drawn, shown by the debug override or to be drawn anew: then every frame
    /// needs the core (`CODE-32`). `O(1)`.
    pub(crate) fn has_work(&self) -> bool {
        self.is_stale || !self.seen.is_empty() || self.override_site().is_some()
    }

    // The machines work by day while the game runs, at one speed however fast the days go. The crane
    // ends its round first, so nothing hangs from it over night.
    fn run_clocks(&mut self, runs: bool, is_night: bool) {
        let now = Instant::now();
        let step = self.last.replace(now).map_or(0.0, |last| (now - last).as_secs_f64().min(0.1));
        self.runs = runs;
        if !runs {
            return;
        }
        if !is_night {
            self.dug_s += step;
        }
        if !is_night || !machines::crane_rests(self.swung_s) {
            self.swung_s += step;
        }
    }
}

impl SpatialBatches {
    // Every frame O(active sites) and the few rows of their machines; the still rows only when a site
    // came, went, got further or changed its tier. Never waits for a worker or scans finished buildings.
    pub(crate) fn site_frame(&mut self, core: &SimCore, eye: Vec3) -> VarDictionary {
        let forced = self.sites.override_site();
        let clock = core.construction_clock_slots();
        let members = &core.site_rows.published().members;
        let hour = core.time.minute_of_day / 60;
        let is_night = !(NIGHT_TO..NIGHT_FROM).contains(&hour);
        self.sites.run_clocks(core.time.speed_multiplier > 0.0, is_night);
        let mut seen = Vec::with_capacity(members.len() + 1);
        for id in members.iter().copied().chain(forced.map(|v| v.0)) {
            let Some(b) = core.allocator.buildings.get(id) else { continue };
            let p = forced.filter(|v| v.0 == id).map_or_else(|| b.construction_progress(clock), |v| v.1);
            if p >= 1.0 {
                continue;
            }
            let at = Vec3::new(b.center_x, b.support_height_m, b.center_y);
            let distance = at.distance(eye);
            if !self.sites.models.contains_key(&b.asset_id)
                && let Some(entry) = core.allocator.registry.get(&b.asset_id)
            {
                let result = Arc::new(OnceLock::new());
                self.sites.models.insert(b.asset_id.clone(), Arc::clone(&result));
                let parts = entry.manifest.mesh_parts.clone();
                let dir = entry.asset_dir.clone();
                let front = entry.manifest.building_frontage_forward();
                let lot = core.allocator.sites().lot_of(b, core.config.zone_cell_m);
                crate::thread_pools::spawn(move || {
                    let _ = result.set(slice::build(dir.as_ref(), &parts, front, lot));
                });
            }
            seen.push(Seen {
                id,
                asset: b.asset_id.clone(),
                key: b.appearance_key(),
                at,
                facing: [b.facing_dir.x, b.facing_dir.y],
                p: (p * STEPS).floor() / STEPS,
                tier: usize::from(distance > 120.0) + usize::from(distance > 350.0),
                is_sliced: self.sites.models.get(&b.asset_id).is_some_and(|model| model.get().is_some()),
                is_night,
                vehicles: core.vehicle_catalogue.revision,
            });
        }
        let is_new = self.sites.is_stale || seen != self.sites.seen;
        for site in &seen {
            let b = &core.allocator.buildings[site.id];
            let pose = Mat4::from_rotation_translation(
                Quat::from_rotation_y(b.facing_dir.x.atan2(b.facing_dir.y)), site.at);
            let model = self.sites.models.get(&b.asset_id).and_then(|model| model.get());
            let cut = model.map_or(0.0, |model| ((site.p - 0.12) / 0.60).clamp(0.0, 1.0) * model.top);
            if let Some(model) = model {
                machines(&mut self.sites.moving, model, pose, site, cut, self.sites.dug_s, self.sites.swung_s);
            }
            if !is_new {
                continue;
            }
            let rows = &mut self.sites.still;
            sand(rows, pose, core.allocator.sites().lot_of(b, core.config.zone_cell_m), site.p);
            let (Some(model), Some(entry)) = (model, core.allocator.registry.get(&b.asset_id)) else { continue };
            stage(rows, model, pose, site.p, site.tier, cut);
            furnish(rows, model, pose, site, &core.vehicle_catalogue);
            if cut <= 0.0 {
                continue;
            }
            let Some(range) = self.assets.get(&b.asset_id) else { continue };
            let scheme = entry.manifest.building.as_ref().and_then(|d| d.appearance.as_ref())
                .map_or(0, |a| a.scheme_for(site.key)) as i32;
            // The signs below hold no fourth use, so a workplace that closes is lit as a business.
            let mut custom =
                building_lod::window_lighting::parameters(site.key, WindowUse::without_hours(b.zone_type));
            // Schedule times are positive. Their signs carry the profile, freeing w for the world cut.
            if custom[3] == 2.0 { custom[0] = -custom[0]; }
            if custom[3] == 3.0 { custom[1] = -custom[1]; }
            custom[3] = if site.p >= 0.72 { f32::MAX } else { site.at.y + cut };
            for part in range.clone() {
                let fallback = &self.parts[part].fallback;
                let lod = fallback[[0, 1, usize::MAX][site.tier].min(fallback.len() - 1)];
                let world = building_part_pose(Vector2::new(site.at.x, site.at.z), site.at.y,
                    b.facing_dir, Some(entry), &entry.manifest.mesh_parts[self.catalog[part].index]);
                rows.push([part as i32, lod as i32, scheme], world, custom);
            }
        }
        let mut result = VarDictionary::new();
        self.sites.moving.changes(&mut result);
        if is_new {
            self.sites.still.changes(&mut result);
            self.sites.seen = seen;
            self.sites.is_stale = false;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_end_without_residue() {
        let lot = LotRect::centred([3, 3], 10.0);
        let model = slice::build("".as_ref(), &[], [0.0, 0.0, 1.0], lot);
        for (p, bars, posts) in [(0.06, true, false), (0.4, false, true), (0.94, false, false), (1.0, false, false)] {
            let mut rows = Batches::default();
            stage(&mut rows, &model, Mat4::IDENTITY, p, 0, model.top * p);
            assert_eq!(rows.0.contains_key(&[REBAR, 0, 0]), bars);
            assert_eq!(rows.0.contains_key(&[STEEL, 0, 0]), posts);
            assert_eq!(rows.0.is_empty(), p >= 0.90);
        }
    }
}
