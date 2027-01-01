// SPDX-License-Identifier: GPL-3.0-or-later

//! The smoke over the city's chimneys as the game draws it (`CIV-07`, `docs/economy.md` "Chimney
//! smoke"); what smokes is decided in [`crate::nodes::sim::render::chimney_smoke`].

use super::*;
use crate::nodes::sim::render::chimney_smoke::{HOME_DAYS, HOME_HOURS, home_smokes};

#[godot_api(secondary)]
impl SimulationNode {
    /// Follows the buildings and the day, once a frame; whether [`Self::take_chimney_smoke`] has
    /// chunks to hand over. Takes the core only when the published buildings or day moved or the
    /// day's turn still looks at chunks, and keeps the last frame's while the simulation is busy.
    /// O(1) in a frame without a change; on the day's turn one chunk a frame.
    #[func]
    pub fn update_chimney_smoke(&mut self) -> bool {
        let (key, day) = {
            let snapshot = self.snapshot.read().unwrap();
            (snapshot.queries.buildings, snapshot.queries.day_index)
        };
        if self.chimney_smoke.is_current(key, day) {
            return self.chimney_smoke.has_changed();
        }
        let shared = Arc::clone(&self.core);
        let Some(mut core) = Self::try_lock_shared_core(&shared) else {
            return false;
        };
        core.prepare_site_queries();
        self.chimney_smoke
            .update(&core.allocator, core.world_epoch, core.time.day_index)
    }

    /// The chunks whose smoke changed since the last call, a dictionary each: `chunk` (512 m, as
    /// the building chunks), `buffer` for a `MultiMesh` with custom data (16 floats an instance,
    /// empty when the chunk has no smoke left) and `works`, how many of its first instances are
    /// works' plumes; the others are thin. An instance's transform is the opening's middle, scaled
    /// by its width; its custom data are strength 0 to 1, tone (0 white steam to 1 black), seed 0
    /// to 1 and kind: 0 a works', 1 a home's (at the hours of [`Self::get_home_smoke_hours`]), 2 a
    /// small workplace's, all day, 3 the great plume of a power plant and its like, one of the
    /// `works`. O(changed instances).
    #[func]
    pub fn take_chimney_smoke(&mut self) -> VarArray {
        let mut out = VarArray::new();
        for ((x, z), smoke) in self.chimney_smoke.changed() {
            let mut item = VarDictionary::new();
            item.set("chunk", Vector2i::new(x, z));
            let rows = smoke.map_or(&[][..], |smoke| &smoke.rows);
            item.set("buffer", PackedFloat32Array::from(rows));
            item.set("works", smoke.map_or(0, |smoke| smoke.works as i64));
            out.push(&item.to_variant());
        }
        self.chimney_smoke.acknowledge();
        out
    }

    /// The numbers of the homes' rule for the shader: a home smokes one day in the first, from
    /// the second to the third hour and from the fourth to the fifth, on the days whose number
    /// leaves `floor(seed * first)` when divided by the first.
    #[func]
    pub fn get_home_smoke_hours() -> PackedFloat32Array {
        let [[a, b], [c, d]] = HOME_HOURS;
        PackedFloat32Array::from([HOME_DAYS as f32, a, b, c, d])
    }

    /// Whether the home chimney with `seed` smokes on `day` at `hour`, the rule the shader follows.
    #[func]
    pub fn does_home_chimney_smoke(seed: f32, day: i64, hour: f32) -> bool {
        home_smokes(seed, day as u32, hour)
    }
}
