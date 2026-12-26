// SPDX-License-Identifier: GPL-3.0-or-later

//! Thin parking inspector, debug fleet and versioned parked-render bridge. The render path reads
//! the snapshot only: moving and parked cars come from one custody state, and no call here
//! takes the core lock for them (`PARK-02`).

use super::*;
use crate::simulation::parking::stats::DepartureOutcome;

#[godot_api(secondary)]
impl SimulationNode {
    /// Isolated capture/test command: creates one real resident household and an ordinary trip.
    #[func]
    pub fn debug_add_parking_commuter(&mut self, home: i32, target: i32) -> i32 {
        self.lock_core()
            .debug_add_parking_commuter(home as usize, target as usize)
            .map_or(-1, |i| i as i32)
    }

    /// Isolated capture command: schedules an ordinary move-in of a household of `members`
    /// (two adults, then children) from a border; with `carless` it owns no car, so it is
    /// dropped off (`PARK-34`).
    #[func]
    pub fn debug_add_parking_move_in(&mut self, home: i32, members: i32, carless: bool) -> i32 {
        self.lock_core()
            .debug_add_parking_move_in(home as usize, members.clamp(1, 16) as u16, carless)
            .map_or(-1, |i| i as i32)
    }

    /// Isolated fixture clock reset, allowed only before any resident exists.
    #[func]
    pub fn debug_reset_parking_capture_clock(&mut self) {
        self.lock_core().debug_reset_parking_capture_clock();
    }

    /// Schedules capture departures through the existing saved timing wheel.
    #[func]
    pub fn debug_schedule_parking_capture(&mut self, minute: i32, returning: bool) -> i32 {
        self.lock_core()
            .debug_schedule_parking_capture(minute.clamp(0, 1439) as u16, returning) as i32
    }

    /// Advances a deliberately constructed isolated fixture through the ordinary simulation.
    #[func]
    pub fn debug_advance_parking_capture(&mut self, minute: i32) {
        self.lock_core()
            .debug_advance_parking_capture(minute.clamp(0, 1439) as u16);
    }

    /// Explicit debug/test command, O(places), never part of ordinary gameplay initialization.
    #[func]
    pub fn debug_fill_parking(&mut self) -> i32 {
        let mut core = self.lock_core();
        core.publish_pending_building_site_changes();
        core.parking.fill_test_fleet() as i32
    }

    /// Local inspection counts and rejected asset-layout diagnostics; no simulation decisions.
    #[func]
    pub fn get_parking_info(&self) -> VarDictionary {
        let core = self.lock_core();
        let (places, vehicles, stored) = core.parking.counts();
        let mut result = VarDictionary::new();
        result.set("places", places as i64);
        result.set("vehicles", vehicles as i64);
        result.set("stored", stored as i64);
        let breakdown = core.parking.vehicle_breakdown();
        result.set("parked", breakdown.parked as i64);
        result.set("moving", breakdown.moving as i64);
        result.set("borrowed", breakdown.borrowed as i64);
        result.set("reserved", breakdown.reserved as i64);
        let mut departures = VarDictionary::new();
        for outcome in DepartureOutcome::ALL {
            departures.set(outcome.label(), core.parking.departures.count(outcome) as i64);
        }
        result.set("departures", departures);
        let mut phases = VarDictionary::new();
        for trip in &core.agents.parking_trip {
            let name = format!("{:?}", trip.phase);
            let previous = phases
                .get(name.as_str())
                .and_then(|v| v.try_to::<i64>().ok())
                .unwrap_or(0);
            phases.set(name.as_str(), previous + 1);
        }
        result.set("phases", phases);
        let indoor = core
            .agents
            .parking_trip
            .iter()
            .enumerate()
            .filter(|&(i, trip)| {
                !trip.vehicle.is_none()
                    && core.agents.transit_mode[i] == crate::simulation::economy::agents::MODE_CAR
                    && core.agents.transit[i]
                        == crate::simulation::economy::agents::TRANSIT_IN_BUILDING
            })
            .count();
        result.set("resident_cars_in_buildings", indoor as i64);
        result.set(
            "diagnostics",
            PackedStringArray::from_iter(
                core.parking_rejection_lines()
                    .iter()
                    .map(|line| GString::from(line.as_str())),
            ),
        );
        result
    }

    /// The parked chunks of the current snapshot the renderer has not installed. `full` asks for
    /// every chunk: a later snapshot lists them, and its payload says `full`. Lock-free.
    #[func]
    pub fn get_parked_car_chunks(&self, full: bool) -> VarDictionary {
        let snapshot = self.snapshot.read().unwrap();
        snapshot.parked.offer(full);
        pack_parked(&snapshot.parked, snapshot.vehicle_world_epoch)
    }

    /// Moving cars and, when something changed, the parked chunks of the same snapshot, so no
    /// car shows twice or vanishes across a bay handoff. O(visible cars + unseen parked chunks);
    /// nothing for the parked side when no chunk changed. Never waits for the simulation.
    #[func]
    pub fn get_vehicle_frame(&self, full: bool) -> VarDictionary {
        let snapshot = self.snapshot.read().unwrap();
        let mut result = VarDictionary::new();
        result.set(
            "cars",
            crate::nodes::sim::bridge::agents::get_car_render_data(&snapshot),
        );
        if snapshot.parked.offer(full) {
            result.set(
                "parked",
                pack_parked(&snapshot.parked, snapshot.vehicle_world_epoch),
            );
        }
        result
    }

    /// The bay paint of the lots (`PARK-30`) the renderer does not hold, which holds the paint
    /// of world `epoch` up to `revision`: an empty dictionary when that is the snapshot's, else
    /// `epoch`, `revision`, `full` (another world's paint: clear it first) and `chunks`, each
    /// `chunk` with its `rows` (12 floats an instance; empty: the chunk lost its paint). O(1)
    /// when nothing changed. Never waits for the simulation.
    #[func]
    pub fn get_lot_paint(&self, epoch: i64, revision: i64) -> VarDictionary {
        let snapshot = self.snapshot.read().unwrap();
        pack_lot_rows(
            &snapshot.lot_paint,
            snapshot.vehicle_world_epoch,
            epoch as u64,
            revision as u64,
        )
    }

    /// The paving edges of the lots (`RENDER-83`) the renderer does not hold, as
    /// [`Self::get_lot_paint`] answers the paint: each `chunk`'s `rows` 16 floats a piece (pose,
    /// then the mitres, flags and kind, `allocator/site/edging.rs`). O(1) when nothing changed.
    #[func]
    pub fn get_lot_edges(&self, epoch: i64, revision: i64) -> VarDictionary {
        let snapshot = self.snapshot.read().unwrap();
        pack_lot_rows(
            &snapshot.lot_edges,
            snapshot.vehicle_world_epoch,
            epoch as u64,
            revision as u64,
        )
    }

    /// The registered fence family's pieces as the fence renderer loads them (`PARCEL-13` round
    /// P13w, `lot_fences.gd`): `revision`, the asset registry's; `tiers`, the most a piece has;
    /// `pieces`, by code (0 the post, 1 the bay, 2 the half bay, then the gates; from 16 the
    /// houses' and shops' yard props, round P13x; from 512 the grave rows, `PARCEL-98`), each with its
    /// `code`, `asset`, `dir`, `lods` (its tiers' model files), `starts` (where each tier starts,
    /// metres of camera distance), `end` (the last tier's end: the fence's draw distance, a yard
    /// prop's far cut), `variants`
    /// (the default first) and `cutout` (the chain link's coverage, texels a diamond and alpha
    /// cutoff; empty for none) and `lamp` (a lamp's head height, offset and count, `PARCEL-94`;
    /// empty for none); from 1024 the lamps of the buildings' yard prop parts (`PARCEL-101`), without
    /// a model. No pieces while no family is registered: nothing is drawn. Read at
    /// a pack load, never a frame. O(pieces).
    #[func]
    pub fn get_lot_fence_catalogue(&self) -> VarDictionary {
        use crate::nodes::sim::render::stream::layers::parked::fences::{
            FENCE_TIERS, fence_catalogue,
        };
        let (shared, turnstile) = (Arc::clone(&self.core), Arc::clone(&self.core_turnstile));
        let core = Self::wait_for_shared_core(&turnstile, &shared);
        let registry = &core.allocator.registry;
        let mut pieces = VarArray::new();
        for piece in fence_catalogue(registry) {
            let mut item = VarDictionary::new();
            item.set("code", i64::from(piece.code));
            item.set("asset", piece.asset.as_str());
            item.set("dir", piece.dir.as_str());
            item.set("lods", PackedStringArray::from_iter(piece.lods.iter().map(GString::from)));
            item.set("starts", PackedFloat32Array::from(piece.starts.as_slice()));
            item.set("end", piece.end);
            item.set(
                "variants",
                PackedStringArray::from_iter(piece.variants.iter().map(GString::from)),
            );
            let cutout = piece.cutout.map_or_else(Vec::new, |c| c.to_vec());
            item.set("cutout", PackedFloat32Array::from(cutout.as_slice()));
            let lamp = (piece.lamp).map_or_else(Vec::new, |l| vec![l.height_m, l.offset_m, f32::from(l.count)]);
            item.set("lamp", PackedFloat32Array::from(lamp.as_slice()));
            pieces.push(&item.to_variant());
        }
        let mut result = VarDictionary::new();
        result.set("revision", registry.revision() as i64);
        result.set("tiers", i64::from(FENCE_TIERS));
        result.set("pieces", pieces);
        result
    }

    /// The fences of industrial plots (`PARCEL-13` round P13v) the renderer does not hold, as
    /// [`Self::get_lot_paint`] answers the paint: each `chunk`'s `rows` 16 floats an instance
    /// (a row-major 3 x 4 transform, the piece's code, the variant, two zeros;
    /// `nodes/sim/core/lot_fences.rs`). O(1) when nothing changed.
    #[func]
    pub fn get_lot_fences(&self, epoch: i64, revision: i64) -> VarDictionary {
        let snapshot = self.snapshot.read().unwrap();
        pack_lot_rows(
            &snapshot.lot_fences,
            snapshot.vehicle_world_epoch,
            epoch as u64,
            revision as u64,
        )
    }

    /// Records that the renderer installed a payload. O(1), lock-free; an answer from a replaced
    /// world or an older serial changes nothing, so it cannot discard a newer pose.
    #[func]
    pub fn acknowledge_parked_cars(&self, epoch: i64, serial: i64) {
        let snapshot = self.snapshot.read().unwrap();
        if snapshot.vehicle_world_epoch == epoch as u64 {
            snapshot.parked.acknowledge(serial as u64);
        }
    }
}

// The bay paint or paving edge payload `parked_cars.gd` hands to the stream node (`PARK-30`,
// `RENDER-83`): nothing when the renderer holds `epoch` and `revision` already; else every chunk
// changed after `revision`, or every chunk with rows when `epoch` is another world's or
// `revision` a replaced store's (`full`: the renderer clears first).
// O(1) unchanged, else O(chunks with rows + changed rows).
pub(super) fn pack_lot_rows(
    paint: &crate::simulation::buildings::lot_rows::RowsPublication,
    world: u64,
    epoch: u64,
    revision: u64,
) -> VarDictionary {
    let mut result = VarDictionary::new();
    // A revision past the store's is a replaced store's (a load): as another world.
    let full = world != epoch || revision > paint.revision;
    if !full && revision == paint.revision {
        return result;
    }
    result.set("epoch", world as i64);
    result.set("revision", paint.revision as i64);
    result.set("full", full);
    let mut chunks = VarArray::new();
    for (&(x, z), chunk) in paint.chunks.iter() {
        if (full && chunk.is_empty()) || (!full && chunk.version <= revision) {
            continue;
        }
        let mut update = VarDictionary::new();
        update.set("chunk", Vector2i::new(x, z));
        // The chunk's buildings' rows, joined here, off the simulation's frame.
        let mut rows = PackedFloat32Array::new();
        rows.resize(chunk.len());
        chunk.copy_rows(rows.as_mut_slice());
        update.set("rows", rows);
        chunks.push(&update.to_variant());
    }
    result.set("chunks", chunks);
    result
}

// The parked payload `parked_cars.gd` installs: a snapshot's parked chunks not yet installed,
// with its vehicle world `epoch`. O(unseen chunks + their cars).
pub(super) fn pack_parked(
    parked: &crate::simulation::parking::ParkedPublication,
    epoch: u64,
) -> VarDictionary {
    let mut result = VarDictionary::new();
    result.set("epoch", epoch as i64);
    result.set("serial", parked.serial as i64);
    result.set("full", parked.holds_full());
    let mut updates = VarArray::new();
    for parked in parked.unseen() {
        let (key, chunk) = (parked.key, &parked.chunk);
        let mut update = VarDictionary::new();
        update.set("chunk", Vector2i::new(key.0, key.1));
        update.set("version", chunk.version as i64);
        let mut buckets = VarDictionary::new();
        let mut identities = VarDictionary::new();
        for (bucket, poses, custom, ids) in chunk.rows() {
            buckets.set(bucket as i32, parked_rows(poses, custom));
            identities.set(
                bucket as i32,
                PackedInt64Array::from_iter(ids.iter().map(|&id| id as i64)),
            );
        }
        update.set("buckets", buckets);
        update.set("identities", identities);
        updates.push(&update.to_variant());
    }
    result.set("chunks", updates);
    result
}

// A parked bucket's MultiMesh rows: each pose followed by its custom data (`RENDER-65`), the
// moving cars' row shape. O(cars), once per changed chunk.
fn parked_rows(poses: &[f32], custom: &[f32]) -> PackedFloat32Array {
    use crate::nodes::sim::render::car_visual::ROW;
    let mut rows = PackedFloat32Array::new();
    rows.resize(poses.len() / 12 * ROW);
    for ((row, pose), data) in rows
        .as_mut_slice()
        .as_chunks_mut::<ROW>()
        .0
        .iter_mut()
        .zip(poses.as_chunks::<12>().0)
        .zip(custom.as_chunks::<4>().0)
    {
        row[..12].copy_from_slice(pose);
        row[12..].copy_from_slice(data);
    }
    rows
}
