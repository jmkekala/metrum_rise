// SPDX-License-Identifier: GPL-3.0-or-later

//! Road-type Godot API methods (`ROAD-101`): the road types the Roads menu, Road Properties and
//! the road builder list, the layout check the builder asks on every edit, and the player's
//! library edits. The library is `user://road_types.json`, read on first use (the tests' isolated
//! profile moves `user://` with it). The road tool draws a type by its id
//! (`road_tool_set_road_type`, which looks it up here, round R2-6), and Road Properties applies
//! one through `preview_edge_cross_section` / `set_edge_cross_section`.
//!
//! A part crosses the bridge as a dictionary: `{"kind": "sidewalk"}`, `{"kind": "car_lane",
//! "forward": bool}`, `{"kind": "median", "style": 1 painted | 2 kerbed grass | 3 kerbed paving,
//! "width_m": float}`, `{"kind": "parking"}` (a kerbside parking lane, `PARK-05`) or
//! `{"kind": "footpath"}` (a walkway's single part). A car road has a sidewalk part at either
//! end, at both or at none (`ROAD-107`); a listed type or checked layout gives the sides as
//! `sidewalks` (0 none, 1 left, 2 right, 3 both). A type also has `speed_kmh` (one of
//! `SPEEDS_KMH`, the Finnish posted limits; 0 for a walkway), `zoning` and `street_lights`, and
//! `gravel`, which only the built-in Gravel Road sets (`ROAD-148`): no library call takes it.

use super::super::*;
use crate::simulation::network::graph::{MedianStyle, RoadMedian};
use crate::simulation::network::road_types::cost as road_cost;
use crate::simulation::network::road_types::library::{RoadTypeLibrary, check_type};
use crate::simulation::network::road_types::{
    DEFAULT_SPEED_KMH, FOOTPATH_DEFAULT_WIDTH_M, FOOTPATH_MAX_WIDTH_M, FOOTPATH_MIN_WIDTH_M,
    FOOTPATH_WIDTH_STEP_M, RoadAttributes, RoadCrossSection, RoadPart, RoadType, RoadTypePockets,
    RoadTypeRefusal, SPEEDS_KMH, layout_widths, type_of,
};
use crate::simulation::network::types::EdgeClass;
use godot::classes::ProjectSettings;

const LIBRARY_PATH: &str = "user://road_types.json";

impl SimulationNode {
    // Runs `f` on the library, creating its handle (no file access) on first use.
    pub(super) fn with_road_types<R>(&self, f: impl FnOnce(&mut RoadTypeLibrary) -> R) -> R {
        let mut library = self
            .road_types
            .lock()
            .expect("road type library lock poisoned");
        let library = library.get_or_insert_with(|| {
            let path = ProjectSettings::singleton().globalize_path(LIBRARY_PATH);
            RoadTypeLibrary::new(path.to_string())
        });
        f(library)
    }

    /// The id of the first usable road type, built-ins first, whose layout builds `section` at
    /// `speed_kmh` with `street_lights`, paved or `gravel`, or the empty string for a road no type
    /// has (Road Properties' "Custom layout"). Zoning is not matched ([`type_of`]).
    pub(crate) fn road_type_of(
        &self,
        section: RoadCrossSection,
        speed_kmh: u16,
        street_lights: bool,
        gravel: bool,
    ) -> GString {
        self.matching_road_type(section, speed_kmh, (street_lights, gravel), |ty| ty.id.as_str())
    }

    /// The name of that road type ([`Self::road_type_of`]), or the empty string (the Junction
    /// window's rows, `ROAD-95` round R5c2).
    pub(crate) fn road_type_name_of(
        &self,
        section: RoadCrossSection,
        speed_kmh: u16,
        street_lights: bool,
        gravel: bool,
    ) -> GString {
        self.matching_road_type(section, speed_kmh, (street_lights, gravel), |ty| ty.name.as_str())
    }

    // `field` of the road type `type_of` matches, or the empty string.
    fn matching_road_type(
        &self,
        section: RoadCrossSection,
        speed_kmh: u16,
        (street_lights, gravel): (bool, bool),
        field: fn(&RoadType) -> &str,
    ) -> GString {
        self.with_road_types(|library| {
            type_of(library.types(), section, speed_kmh, street_lights, gravel)
                .map_or_else(GString::new, |ty| field(ty).into())
        })
    }
}

#[godot_api(secondary)]
impl SimulationNode {
    /// Every road type (`ROAD-101`): `types`, the built-ins in the Roads menu's order then the
    /// player's in library order, and `error` with `error_detail`: empty, `library_unreadable`
    /// (the file does not parse; it is left untouched and edits are refused until it is fixed)
    /// or `library_newer_version` (read-only). Each type is a dictionary of `id`, `name`,
    /// `builtin`, `usable`, `parts` (see the module docs), `speed_kmh` (0 for a walkway),
    /// `zoning`, `street_lights`, `gravel` and the fields of [`Self::check_road_layout`] but
    /// `suggested_name` (so also `build_per_m` and `upkeep_per_m_day`, 0 for an unusable type):
    /// an unusable type (kept in the file, never drawn) carries its `invalid_reason`. `speeds`
    /// holds the speeds every car road type takes, for the road builder's signs: `kmh` (slowest
    /// first), `default_kmh` (the built-ins') and `no_zoning_from_kmh` (80: the builder
    /// suggests zoning off once a new type reaches it; the type's flag decides). `O(types x
    /// parts)`; the file is read once. Each type includes `pockets` (`left`, `right`, `body_m`);
    /// `pocket_lengths` gives the shared default/min/max/step metre grid.
    #[func]
    pub fn get_road_types(&self) -> VarDictionary {
        self.with_road_types(|library| {
            let mut types = VarArray::new();
            for ty in library.types() {
                types.push(&type_to_variant(ty).to_variant());
            }
            let error = library.error();
            let speeds = vdict! {
                "kmh": PackedInt32Array::from_iter(SPEEDS_KMH.map(i32::from)),
                "default_kmh": i64::from(DEFAULT_SPEED_KMH),
                "no_zoning_from_kmh": i64::from(RoadAttributes::speed_kmh_of(
                    crate::config::HIGH_SPEED_ROAD_THRESHOLD_MS,
                )),
            };
            vdict! {
                "types": types,
                "speeds": speeds,
                "sidewalk_widths": vdict! {
                    "default_m": crate::config::SIDEWALK_WIDTH,
                    "min_m": crate::simulation::network::graph::SIDEWALK_WIDTH_MIN_M,
                    "max_m": crate::simulation::network::graph::SIDEWALK_WIDTH_MAX_M,
                    "step_m": crate::simulation::network::graph::SIDEWALK_WIDTH_STEP_M,
                },
                "cycling_min_width_m": crate::simulation::network::graph::CYCLING_MIN_WIDTH_M,
                "footpath_widths": vdict! {
                    "default_m": FOOTPATH_DEFAULT_WIDTH_M,
                    "min_m": FOOTPATH_MIN_WIDTH_M,
                    "max_m": FOOTPATH_MAX_WIDTH_M,
                    "step_m": FOOTPATH_WIDTH_STEP_M,
                },
                "pocket_lengths": vdict! {
                    "default_m": crate::simulation::network::pockets::POCKET_BODY_DEFAULT_M,
                    "min_m": crate::simulation::network::pockets::POCKET_BODY_MIN_M,
                    "max_m": crate::simulation::network::pockets::POCKET_BODY_MAX_M,
                    "step_m": crate::simulation::network::pockets::POCKET_BODY_STEP_M,
                },
                "error": error.as_ref().map_or("", |error| error.reason),
                "error_detail": error.as_ref().map_or("", |error| error.detail.as_str()),
            }
        })
    }

    /// Checks a road type, a layout (an array of part dictionaries left to right along the
    /// road's forward direction) at `speed_kmh` with `zoning` and `street_lights` (`ROAD-101`):
    /// `is_valid`;
    /// `invalid_reason` and `detail` (`part <index>`) when refused (`layout_unknown_part` for a
    /// dictionary that is not a part, else the layout check's keys, then `speed_out_of_range`
    /// for a speed not in `SPEEDS_KMH`; a walkway's speed is not checked); the
    /// cross-section a valid layout builds as `fwd_lanes`, `bkw_lanes`, `median_style` (0 none),
    /// `median_width`, `parking` (bit 0 left, bit 1 right) and `sidewalks` (the sides, 0 none,
    /// 1 left, 2 right, 3 both; 0 when refused); `speed_kmh` (as checked; 0 for a walkway),
    /// `zoning` and `street_lights` (as given; they change no cost);
    /// `part_widths_m` (one per part, refused layouts included), `carriageway_m` (the road's
    /// width between its sidewalks) and `total_m` (sidewalks, and a 0.75 m shoulder on each side
    /// without one, included); `build_per_m` and `upkeep_per_m_day`, the valid type's cost per
    /// metre on the ground (`ROAD-101`: 15 and 0.1 for the 2-Lane Road; a bridge costs three
    /// times, a tunnel five; 0 when refused); and `suggested_name`, a free name for a new type
    /// of a valid layout with `pockets` (`{left, right, body_m}`, `ROAD-128`): "2+2 Grass 3 m",
    /// "1+1 Pockets", with " (2)" when taken; else empty; and `pocket_refusal`, why a valid
    /// layout cannot take `pockets` (`RoadTypePockets::fits`), else empty. `O(parts)` plus
    /// the name lookup's `O(types)`.
    #[func]
    pub fn check_road_layout(
        &self,
        parts: VarArray,
        speed_kmh: i32,
        zoning: bool,
        street_lights: bool,
        pockets: VarDictionary,
    ) -> VarDictionary {
        let parts = match parts_from_variant(&parts) {
            Ok(parts) => parts,
            Err(refusal) => {
                let mut result = layout_to_variant(&[], Err(&refusal));
                result.set("is_valid", false);
                result.set("speed_kmh", speed_kmh);
                result.set("zoning", zoning);
                result.set("street_lights", street_lights);
                set_cost(&mut result, None, false);
                result.set("suggested_name", "");
                return result;
            }
        };
        let checked = check_type(&parts, speed_kmh.into()).map_err(RoadTypeRefusal::from);
        let verdict = checked.as_ref().map(|(section, _)| *section);
        let mut result = layout_to_variant(&parts, verdict.as_ref().map_err(|refusal| *refusal));
        let checked_speed = checked
            .as_ref()
            .map_or(i64::from(speed_kmh), |(_, speed)| i64::from(*speed));
        result.set("speed_kmh", checked_speed);
        result.set("zoning", zoning);
        result.set("street_lights", street_lights);
        set_cost(&mut result, checked.as_ref().ok().copied(), false);
        result.set("is_valid", verdict.is_ok());
        let pockets = pockets_from_variant(&pockets);
        // A layout that cannot take its pockets is still a layout: the strip keeps drawing it.
        let pocket_refusal = verdict
            .as_ref()
            .ok()
            .and_then(|section| pockets.fits(section).err());
        result.set("pocket_refusal", pocket_refusal.unwrap_or(""));
        let name = verdict.map_or_else(
            |_| String::new(),
            |section| self.with_road_types(|library| library.suggested_name(section, pockets)),
        );
        result.set("suggested_name", name.as_str());
        result
    }

    /// Adds a road type to the player's library (`ROAD-101`), its layout `parts` at
    /// `speed_kmh` with `zoning` and `street_lights`: `{id}` when written, else `{invalid_reason, detail}`: the
    /// layout check's keys, `layout_unknown_part`, `speed_out_of_range`, `name_empty`,
    /// `name_too_long`, `name_invalid_characters`, `name_taken` (any type, built-ins included,
    /// ignoring case), `library_unreadable`, `library_newer_version` or
    /// `library_write_failed`. Library edits are not undoable and never change a built road.
    #[func]
    pub fn create_road_type(
        &self,
        name: GString,
        parts: VarArray,
        speed_kmh: i32,
        zoning: bool,
        street_lights: bool,
        pockets: VarDictionary,
    ) -> VarDictionary {
        let created = parts_from_variant(&parts).and_then(|parts| {
            self.with_road_types(|library| {
                library.create(
                    &name.to_string(),
                    &parts,
                    speed_kmh.into(),
                    zoning,
                    street_lights,
                    pockets_from_variant(&pockets),
                )
            })
        });
        match created {
            Ok(id) => vdict! { "id": id.as_str() },
            Err(refusal) => refusal_to_variant(&refusal),
        }
    }

    /// Reads the road-type library file again (`ROAD-101`, the road builder on opening), so a
    /// file fixed or edited by hand lists without a restart; [`Self::get_road_types`] then gives
    /// the fresh list. Writes always re-read the file first. `O(types x parts)`.
    #[func]
    pub fn reload_road_types(&self) {
        self.with_road_types(RoadTypeLibrary::reload);
    }

    /// Checks a type name before a create or an update (`ROAD-101`, the road builder's name
    /// field): the empty string when [`Self::create_road_type`] (`id` empty) or
    /// [`Self::update_road_type`] of custom type `id` would accept it, else `name_empty`,
    /// `name_too_long`, `name_invalid_characters` or `name_taken`. Uses the list as last read;
    /// the write checks again. `O(types x name)`.
    #[func]
    pub fn check_road_type_name(&self, name: GString, id: GString) -> GString {
        self.with_road_types(|library| library.check_name(&name.to_string(), &id.to_string()))
            .err()
            .map_or_else(GString::new, |refusal| refusal.reason.into())
    }

    /// Renames custom road type `id` to `name` and gives it `parts`, `speed_kmh`, `zoning` and
    /// `street_lights` (pass the current values for what stays) (`ROAD-101`). Returns the empty string when
    /// written, else the refusal key: those of [`Self::create_road_type`],
    /// `road_type_builtin` or `road_type_unknown`. Roads already built keep their own layout.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub fn update_road_type(
        &self,
        id: GString,
        name: GString,
        parts: VarArray,
        speed_kmh: i32,
        zoning: bool,
        street_lights: bool,
        pockets: VarDictionary,
    ) -> GString {
        let updated = parts_from_variant(&parts).and_then(|parts| {
            self.with_road_types(|library| {
                library.update(
                    &id.to_string(),
                    &name.to_string(),
                    &parts,
                    speed_kmh.into(),
                    zoning,
                    street_lights,
                    pockets_from_variant(&pockets),
                )
            })
        });
        updated
            .err()
            .map_or_else(GString::new, |refusal| refusal.reason.into())
    }

    /// Deletes custom road type `id` (`ROAD-101`). Returns the empty string when written, else
    /// `road_type_builtin`, `road_type_unknown`, `library_unreadable`, `library_newer_version`
    /// or `library_write_failed`. Roads already built keep their own layout.
    #[func]
    pub fn delete_road_type(&self, id: GString) -> GString {
        self.with_road_types(|library| library.delete(&id.to_string()))
            .err()
            .map_or_else(GString::new, |refusal| refusal.reason.into())
    }
}

fn refusal_to_variant(refusal: &RoadTypeRefusal) -> VarDictionary {
    vdict! {
        "invalid_reason": refusal.reason,
        "detail": refusal.detail.as_str(),
    }
}

fn type_to_variant(ty: &RoadType) -> VarDictionary {
    let mut result = layout_to_variant(&ty.parts, ty.verdict.as_ref());
    if let Some(section) = ty.usable().filter(|section| section.is_walkway()) {
        result.set("footpath_width_m", section.footpath_width_m);
    }
    result.set("id", ty.id.as_str());
    result.set("name", ty.name.as_str());
    result.set("builtin", ty.builtin);
    result.set("usable", ty.verdict.is_ok());
    result.set("speed_kmh", i64::from(ty.speed_kmh));
    result.set("zoning", ty.zoning);
    result.set("street_lights", ty.street_lights);
    result.set("gravel", ty.gravel);
    result.set(
        "pockets",
        vdict! { "left": ty.pockets.left, "right": ty.pockets.right, "body_m": ty.pockets.body_m },
    );
    set_cost(
        &mut result,
        ty.usable().map(|section| (section, ty.speed_kmh)),
        ty.gravel,
    );
    let mut parts = VarArray::new();
    for part in &ty.parts {
        parts.push(&part_to_variant(*part).to_variant());
    }
    result.set("parts", parts);
    result
}

// A usable type's cost on the ground (`ROAD-101`): `build_per_m` and `upkeep_per_m_day` (a bridge
// costs three times, a tunnel five), 0 for an unusable one.
fn set_cost(result: &mut VarDictionary, usable: Option<(RoadCrossSection, u16)>, gravel: bool) {
    let weight = usable.map_or(0.0, |(section, speed_kmh)| {
        road_cost::road_weight(section, speed_kmh, EdgeClass::Standard, gravel)
    });
    result.set("build_per_m", road_cost::build_per_m(weight));
    result.set("upkeep_per_m_day", road_cost::upkeep_per_m_day(weight));
}

// The verdict and widths of a layout, shared by the list and the check.
fn layout_to_variant(
    parts: &[RoadPart],
    verdict: Result<&RoadCrossSection, &RoadTypeRefusal>,
) -> VarDictionary {
    let (widths, carriageway_m, total_m) = layout_widths(parts);
    let section = verdict.ok().copied();
    let (reason, detail) = verdict.err().map_or(("", ""), |refusal| {
        (refusal.reason, refusal.detail.as_str())
    });
    let median = section.and_then(|section| section.median);
    let sidewalk_widths = section.map_or_else(Default::default, |section| section.sidewalk_widths);
    vdict! {
        "invalid_reason": reason,
        "detail": detail,
        "fwd_lanes": section.map_or(0, |section| i64::from(section.fwd_lanes)),
        "bkw_lanes": section.map_or(0, |section| i64::from(section.bkw_lanes)),
        "median_style": i64::from(RoadMedian::style_code(median)),
        "median_width": median.map_or(0.0, |median| median.width_m),
        "parking": section.map_or(0, |section| i64::from(section.parking.code())),
        "sidewalks": section.map_or(0, |section| i64::from(section.sidewalks.bits())),
        "sidewalk_left_m": sidewalk_widths.on_lateral(false),
        "sidewalk_right_m": sidewalk_widths.on_lateral(true),
        "cycling": i64::from(sidewalk_widths.cycling().bits()),
        "part_widths_m": PackedFloat32Array::from(widths.as_slice()),
        "carriageway_m": carriageway_m,
        "total_m": total_m,
    }
}

fn part_to_variant(part: RoadPart) -> VarDictionary {
    match part {
        RoadPart::Sidewalk { width_m, cycling } => {
            vdict! { "kind": "sidewalk", "width_m": width_m, "cycling": cycling }
        }
        RoadPart::CarLane { forward } => vdict! { "kind": "car_lane", "forward": forward },
        RoadPart::Median(median) => vdict! {
            "kind": "median",
            "style": median.style as i64,
            "width_m": median.width_m,
        },
        RoadPart::Footpath { width_m, cycling } => {
            vdict! { "kind": "footpath", "width_m": width_m, "cycling": cycling }
        }
        RoadPart::Parking => vdict! { "kind": "parking" },
    }
}

fn parts_from_variant(parts: &VarArray) -> Result<Vec<RoadPart>, RoadTypeRefusal> {
    parts
        .iter_shared()
        .enumerate()
        .map(|(index, part)| {
            part_from_variant(&part)
                .map_err(|reason| RoadTypeRefusal::new(reason, format!("part {index}")))
        })
        .collect()
}

// One part dictionary: `layout_unknown_part` for an unknown kind or a missing or mistyped field,
// `unknown_median_style` for a style code outside 1..=3. The width is checked by the layout.
fn part_from_variant(part: &Variant) -> Result<RoadPart, &'static str> {
    const UNKNOWN: &str = "layout_unknown_part";
    let part: VarDictionary = part.try_to().map_err(|_| UNKNOWN)?;
    let field = |key: &str| part.get(key).ok_or(UNKNOWN);
    let kind: GString = field("kind")?.try_to().map_err(|_| UNKNOWN)?;
    let width_or = |default| match part.get("width_m") {
        None => Ok(default),
        Some(value) => width_from_variant(&value).ok_or(UNKNOWN),
    };
    // Absent on a walking-only part.
    let cycling = || {
        part.get("cycling").map_or(Ok(false), |on| on.try_to::<bool>().map_err(|_| UNKNOWN))
    };
    match kind.to_string().as_str() {
        "sidewalk" => Ok(RoadPart::Sidewalk {
            width_m: width_or(crate::config::SIDEWALK_WIDTH)?,
            cycling: cycling()?,
        }),
        "footpath" => Ok(RoadPart::Footpath {
            width_m: width_or(FOOTPATH_DEFAULT_WIDTH_M)?,
            cycling: cycling()?,
        }),
        "parking" => Ok(RoadPart::Parking),
        "car_lane" => Ok(RoadPart::CarLane {
            forward: field("forward")?.try_to().map_err(|_| UNKNOWN)?,
        }),
        "median" => {
            let style: i64 = field("style")?.try_to().map_err(|_| UNKNOWN)?;
            let style = i32::try_from(style)
                .ok()
                .and_then(MedianStyle::from_code)
                .ok_or("unknown_median_style")?;
            // GDScript may send a whole width as an int.
            let width_m = width_from_variant(&field("width_m")?).ok_or(UNKNOWN)?;
            Ok(RoadPart::Median(RoadMedian { style, width_m }))
        }
        _ => Err(UNKNOWN),
    }
}

// Godot sends authored widths as floats or whole numbers.
fn width_from_variant(value: &Variant) -> Option<f32> {
    value
        .try_to::<f64>()
        .ok()
        .or_else(|| value.try_to::<i64>().ok().map(|width| width as f64))
        .map(|width| width as f32)
}

/// The builder and road tool share this configuration; omitted fields mean the defaults.
pub(super) fn pockets_from_variant(value: &VarDictionary) -> RoadTypePockets {
    RoadTypePockets {
        left: value
            .get("left")
            .and_then(|v| v.try_to::<bool>().ok())
            .unwrap_or(false),
        right: value
            .get("right")
            .and_then(|v| v.try_to::<bool>().ok())
            .unwrap_or(false),
        body_m: value
            .get("body_m")
            .and_then(|v| v.try_to::<f32>().ok())
            .unwrap_or(crate::simulation::network::pockets::POCKET_BODY_DEFAULT_M),
    }
}
