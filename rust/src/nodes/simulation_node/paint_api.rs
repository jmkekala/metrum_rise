// SPDX-License-Identifier: GPL-3.0-or-later

//! The paint tool's bridge (`PARCEL-09` part 2, `docs/parcels.md` section 19.7): the pointer's
//! press, moves and release in, the preview's texel changes out as packed arrays by chunk.
//! Godot owns the pointer and decides which events cancel (escape, right-click, a change of tool
//! or setting, a release over the interface); Rust owns every texel, block and land-use
//! decision. The gesture lives on the node (main thread only), as the road tool's session does,
//! and each call that reads or writes the paint holds the core for its own work only: the
//! preview is packed after the core is released.

use super::*;
use crate::nodes::sim::paint::PaintGesture;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::paint::{
    CHUNK_TEXELS, ChunkKey, PAINT_VALUES, Paint, PaintTool, TexelChange, chunk_of,
};
use crate::simulation::parcels::types::Point;
use crate::simulation::zoning::profiles::ZoneProfileRuntime;

/// The bridge's paint gesture and the buffers its preview is packed from. Main thread only;
/// not simulation state, never saved.
#[derive(Default)]
pub(super) struct PaintBridge {
    gesture: PaintGesture,
    // (chunk, the texel's index in its chunk, the value's code), sorted to pack by chunk
    sorted: Vec<(ChunkKey, i32, u8)>,
    chunks: Vec<i32>,
    texels: Vec<i32>,
    values: Vec<u8>,
    // rest previews planned (round X1), for the idle tests
    pub(super) rest_plans: u64,
}

impl PaintBridge {
    // The gesture in progress's changes, empty without one.
    pub(super) fn preview(&self) -> &[TexelChange] {
        self.gesture.preview()
    }

    // The preview as the bridge returns it: `active`, `count`, and by chunk `chunks` (`[x, z,
    // first, count]` per chunk, ascending), `texels` (each texel's index in its chunk, row by
    // row, `CHUNK_TEXELS` a row, ascending in each chunk) and `values` (the codes the commit
    // writes there). `O(c log c)` for `c` changes; the buffers are kept between calls.
    fn pack(&mut self) -> VarDictionary {
        by_chunk(
            self.gesture.preview(),
            &mut self.sorted,
            &mut self.chunks,
            &mut self.texels,
            &mut self.values,
        );
        let mut result = VarDictionary::new();
        result.set("active", self.gesture.is_active());
        result.set("count", self.texels.len() as i64);
        result.set("chunks", PackedInt32Array::from(self.chunks.as_slice()));
        result.set("texels", PackedInt32Array::from(self.texels.as_slice()));
        result.set("values", PackedByteArray::from(self.values.as_slice()));
        // round F2: why the press was refused (zoning is by frontage lines; the drag is F3's)
        result.set("refusal", self.gesture.refusal().unwrap_or_default());
        result
    }
}

#[godot_api(secondary)]
impl SimulationNode {
    /// Begins a paint gesture at the world point `at` (`x`, `z` in metres) and returns its
    /// preview; a gesture in progress is cancelled first. `tool`: 0 brush, 1 block fill, 2 stroke
    /// along a road side; `value`: a paint code of `paint_values` (0 erase, 1 to 9 the land uses,
    /// 10 keep empty, 11 park); `radius_m`: the brush's radius, held to 5 to 100 m, read by the
    /// brush only. An unknown tool or value, or a point that is not finite, begins nothing and
    /// returns an inactive, empty preview. Waits for the core.
    ///
    /// The preview: `active` (bool), `count` (texels), `chunks` (`PackedInt32Array`, per chunk
    /// `[x, z, first, count]`, chunks being 512 m world cells, ascending), `texels`
    /// (`PackedInt32Array`, each changed texel's index in its chunk, `j * 256 + i` for the 2 m
    /// texel `(i, j)` from the chunk's smallest corner, ascending within a chunk) and `values`
    /// (`PackedByteArray`, the code the commit writes at each).
    #[func]
    pub fn paint_begin(
        &mut self,
        tool: i32,
        value: i32,
        radius_m: f64,
        at: Vector2,
    ) -> VarDictionary {
        let (Some(tool), Some(value), Some(at)) =
            (paint_tool(tool, radius_m), paint_value(value), point_mm(at))
        else {
            self.paint.gesture.cancel();
            return self.paint.pack();
        };
        {
            let mut core = CoreGuard::new(
                Self::wait_for_shared_core(&self.core_turnstile, &self.core),
                &self.snapshot,
            );
            self.paint.gesture.begin(&mut core, tool, value, at);
        }
        self.paint.pack()
    }

    /// Moves the gesture's cursor to `at` (`x`, `z` in metres) and returns the whole preview, as
    /// `paint_begin` does: the brush paints the way there, the stroke's stretch ends there, a
    /// fill stays as clicked. Without a gesture, or for a point that is not finite, nothing
    /// moves and the core is not taken. Waits for the core.
    #[func]
    pub fn paint_move(&mut self, at: Vector2) -> VarDictionary {
        if let Some(at) = point_mm(at)
            && self.paint.gesture.is_active()
        {
            let mut core = CoreGuard::new(
                Self::wait_for_shared_core(&self.core_turnstile, &self.core),
                &self.snapshot,
            );
            self.paint.gesture.move_to(&mut core, at);
        }
        self.paint.pack()
    }

    /// Commits the gesture: writes exactly the last preview, as one step of the game's undo
    /// history, and ends the gesture. Returns the texels written (0 without a gesture or for one
    /// that changes nothing, which leaves no undo step), or -1 when the paint changed under the
    /// gesture (an undo or a load while the pointer was down): nothing is written then. Waits
    /// for the core.
    #[func]
    pub fn paint_commit(&mut self) -> i64 {
        if !self.paint.gesture.is_active() {
            return 0;
        }
        let mut core = CoreGuard::new(
            Self::wait_for_shared_core(&self.core_turnstile, &self.core),
            &self.snapshot,
        );
        self.paint
            .gesture
            .commit(&mut core)
            .map_or(-1, |written| written as i64)
    }

    /// Ends the gesture in progress without an edit. Never takes the core.
    #[func]
    pub fn paint_cancel(&mut self) {
        self.paint.gesture.cancel();
    }

    /// Why the zoned free parcel under the world point `at` (`x`, `z` metres) stays empty (round
    /// X1, `docs/parcels.md` 19.27), for the paint tool's controls once the pointer rests: `found`
    /// (a zoned free parcel lies there), `key` (its free key, as `query lots` names it), `refusal`
    /// (its lot verdict as `query lots` gives it: its first candidate's refusal, empty when a
    /// building of its land use can take it), `reason` (the player's words for it, empty for
    /// none) and `ms` (the time the core was held). Waits for the core: the parcel's lookup and
    /// one placement per candidate asset of its land use. Once per rest, never per frame.
    #[func]
    pub fn paint_refusal_at(&mut self, at: Vector2) -> VarDictionary {
        let mut result = VarDictionary::new();
        let start = Instant::now();
        let empty = point_mm(at).and_then(|at| {
            let mut core = CoreGuard::new(
                Self::wait_for_shared_core(&self.core_turnstile, &self.core),
                &self.snapshot,
            );
            core.empty_parcel_at(at)
        });
        let refusal = (empty.as_ref()).and_then(|e| e.refusal.clone()).unwrap_or_default();
        let reason = if refusal.is_empty() {
            String::new()
        } else {
            crate::nodes::sim::paint::refusal_line(&refusal)
        };
        result.set("found", empty.is_some());
        result.set("key", empty.map_or(0, |e| e.key as i64));
        result.set("refusal", GString::from(refusal.as_str()));
        result.set("reason", GString::from(reason.as_str()));
        result.set("ms", start.elapsed().as_secs_f64() * 1000.0);
        result
    }

    /// The twelve paint values in code order, each a Dictionary: `code` (0 to 11), `name`,
    /// `color`, `icon` (a HUD icon name), `zones` (true for the nine land uses) and `stocked` (false for a land use whose
    /// zoning profile no enabled pack has a building for, which the palette greys as it greys
    /// such a profile today; it stays paintable). A land use's name and colour are its zoning
    /// profile's. `O(values + profiles)`.
    #[func]
    pub fn paint_values(&self) -> VarArray {
        let core = self.lock_core();
        let mut values = VarArray::new();
        for code in 0..PAINT_VALUES as u8 {
            let Some(paint) = Paint::from_code(code) else {
                continue;
            };
            let (name, stocked, icon) = match paint {
                Paint::None => ("Erase".to_owned(), true, "erase"),
                Paint::KeepEmpty => ("Keep empty".to_owned(), true, "free_lots"),
                Paint::Park => ("Park".to_owned(), true, "parks"),
                Paint::Land(land_use) => land_use_entry(&core, land_use),
            };
            let [r, g, b] = paint_colour(&core, paint);
            let color = Color::from_rgb(r, g, b);
            let mut entry = VarDictionary::new();
            entry.set("code", i64::from(code));
            entry.set("name", GString::from(name.as_str()));
            entry.set("icon", GString::from(icon));
            entry.set("color", color);
            entry.set("zones", paint.land_use().is_some());
            entry.set("stocked", stocked);
            values.push(&entry.to_variant());
        }
        values
    }
}

// The colours of the three values that zone nothing, sRGB.
const ERASE_COLOUR: [f32; 3] = [0.92, 0.92, 0.92];
const KEEP_EMPTY_COLOUR: [f32; 3] = [0.55, 0.55, 0.6];
const PARK_COLOUR: [f32; 3] = [0.3, 0.68, 0.32];

/// A paint value's colour, sRGB: the one definition that the paint tool's palette
/// (`paint_values`) and the ground's tint (`get_parcel_paint_palette`, round T2) both read. A land
/// use's is its zoning profile's, keep empty's when no profile is loaded for it. `O(1)` lookups.
pub(super) fn paint_colour(core: &SimCore, paint: Paint) -> [f32; 3] {
    match paint {
        Paint::None => ERASE_COLOUR,
        Paint::KeepEmpty => KEEP_EMPTY_COLOUR,
        Paint::Park => PARK_COLOUR,
        Paint::Land(land_use) => land_use_profile(core, land_use)
            .map_or(KEEP_EMPTY_COLOUR, |profile| {
                profile.ui_color_rgb.map(|c| f32::from(c) / 255.0)
            }),
    }
}

// The zoning profile of a land use's zone type and density, when one is loaded.
fn land_use_profile(core: &SimCore, land_use: LandUse) -> Option<&ZoneProfileRuntime> {
    let (zone, density) = land_use.zoning();
    (core
        .zoning
        .profiles
        .runtime_id_for_zone_density(zone, density))
    .and_then(|id| core.zoning.profiles.profile_by_runtime_id(id))
}

// A land use's name, stock and icon: the first two from the zoning profile of its zone type and
// density, the icon the palette's for that zone type and density.
fn land_use_entry(core: &SimCore, land_use: LandUse) -> (String, bool, &'static str) {
    let icon = LAND_USE_ICONS[usize::from(land_use.id() - 1)];
    let Some(profile) = land_use_profile(core, land_use) else {
        return (format!("{land_use:?}"), false, icon);
    };
    let stocked = core
        .stocked_zone_profiles
        .binary_search(&profile.runtime_id)
        .is_ok();
    (profile.display_name.clone(), stocked, icon)
}

// The palette's icon of each land use, by id: the zone type's, with its density's silhouette
// above low density (`zoning_panel.gd`'s rule).
const LAND_USE_ICONS: [&str; 9] = [
    "residential",
    "residential_medium",
    "residential_high",
    "commercial",
    "commercial_medium",
    "commercial_high",
    "industrial",
    "industrial_medium",
    "industrial_high",
];

// The gesture of a tool code; the brush's radius in millimetres (the brush holds it to its
// range). `None` for an unknown code or a radius that is not finite.
fn paint_tool(code: i32, radius_m: f64) -> Option<PaintTool> {
    match code {
        0 if radius_m.is_finite() => Some(PaintTool::Brush {
            radius: (radius_m * 1000.0).round() as i64,
        }),
        1 => Some(PaintTool::Fill),
        2 => Some(PaintTool::Stroke),
        _ => None,
    }
}

// The paint value of a code, `None` outside 0 to 11.
fn paint_value(code: i32) -> Option<Paint> {
    u8::try_from(code).ok().and_then(Paint::from_code)
}

// A world point in millimetres from Godot's `(x, z)` in metres, rounded as the block maker
// rounds; `None` when not finite.
fn point_mm(at: Vector2) -> Option<Point> {
    let mm = |m: f32| {
        f64::from(m)
            .is_finite()
            .then(|| (f64::from(m) * 1000.0).round() as i64)
    };
    Some([mm(at.x)?, mm(at.y)?])
}

// The changes by chunk, as `PaintBridge::pack` describes them.
fn by_chunk(
    preview: &[TexelChange],
    sorted: &mut Vec<(ChunkKey, i32, u8)>,
    chunks: &mut Vec<i32>,
    texels: &mut Vec<i32>,
    values: &mut Vec<u8>,
) {
    sorted.clear();
    sorted.extend(preview.iter().map(|change| {
        let (i, j) = (
            change.texel[0].rem_euclid(CHUNK_TEXELS),
            change.texel[1].rem_euclid(CHUNK_TEXELS),
        );
        (
            chunk_of(change.texel),
            j * CHUNK_TEXELS + i,
            change.new.code(),
        )
    }));
    sorted.sort_unstable();
    chunks.clear();
    texels.clear();
    values.clear();
    for run in sorted.chunk_by(|a, b| a.0 == b.0) {
        let (x, z) = run[0].0;
        chunks.extend([x, z, texels.len() as i32, run.len() as i32]);
        for &(_, index, code) in run {
            texels.push(index);
            values.push(code);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_value_and_point_codes_are_checked() {
        assert_eq!(
            paint_tool(0, 20.0),
            Some(PaintTool::Brush { radius: 20_000 })
        );
        assert_eq!(paint_tool(1, f64::NAN), Some(PaintTool::Fill));
        assert_eq!(paint_tool(2, 0.0), Some(PaintTool::Stroke));
        for (code, radius) in [(0, f64::NAN), (0, f64::INFINITY), (3, 20.0), (-1, 20.0)] {
            assert_eq!(paint_tool(code, radius), None);
        }
        assert_eq!(paint_value(0), Some(Paint::None));
        assert_eq!(paint_value(11), Some(Paint::Park));
        assert_eq!(paint_value(4), Some(Paint::Land(LandUse::CommercialLow)));
        assert_eq!(paint_value(12), None);
        assert_eq!(paint_value(-1), None);
        assert_eq!(point_mm(Vector2::new(1.5, -0.0004)), Some([1_500, 0]));
        assert_eq!(point_mm(Vector2::new(f32::NAN, 0.0)), None);
    }

    #[test]
    fn the_preview_is_packed_by_chunk() {
        let change = |texel, new| TexelChange {
            texel,
            old: Paint::None,
            new,
        };
        let park = Paint::Park;
        let preview = [
            change([257, 3], park),
            change([-1, 0], Paint::KeepEmpty),
            change([0, 1], park),
            change([255, 0], park),
            change([256, 0], Paint::Land(LandUse::IndustrialHigh)),
        ];
        let (mut sorted, mut chunks, mut texels, mut values) = Default::default();
        by_chunk(&preview, &mut sorted, &mut chunks, &mut texels, &mut values);
        assert_eq!(chunks, [-1, 0, 0, 1, 0, 0, 1, 2, 1, 0, 3, 2]);
        assert_eq!(texels, [255, 255, 256, 0, 3 * 256 + 1]);
        assert_eq!(values, [10, 11, 11, 9, 11]);
    }
}
