// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine-independent context-action rules and deterministic authoring names/angles.
//! Selection queries are O(selected objects); names are resolved once per command.

use std::collections::HashSet;

/// What a selected object of the asset editor is, which decides the actions it offers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ObjectKind {
    /// A model part of the building.
    Mesh,
    /// The door people use.
    Entrance,
    /// Where the lot's drive meets the street.
    Driveway,
    /// A car parking bay.
    Parking,
    /// A site's loading bay.
    Loading,
    /// A building's loading door (`PARCEL-13` round P13f): a door on its wall, not a site's bay.
    LoadingDoor,
    /// A yard surface.
    Yard,
}

impl ObjectKind {
    /// The kind of an editor object from its `kind` and, for an anchor, its anchor type; `None` for
    /// one the editor does not edit.
    pub fn parse(kind: &str, anchor: &str) -> Option<Self> {
        match (kind, anchor) {
            ("mesh", _) => Some(Self::Mesh),
            ("surface", _) => Some(Self::Yard),
            ("anchor", "entrance") => Some(Self::Entrance),
            ("anchor", "driveway") => Some(Self::Driveway),
            ("anchor", "parking") => Some(Self::Parking),
            ("anchor", "loading_bay") => Some(Self::Loading),
            ("anchor", "loading_door") => Some(Self::LoadingDoor),
            _ => None,
        }
    }

    /// Whether the object can be turned.
    pub fn rotates(self) -> bool {
        matches!(
            self,
            Self::Mesh | Self::Entrance | Self::Parking | Self::Loading | Self::LoadingDoor
        )
    }

    /// Whether the object can be duplicated; a building has one entrance.
    pub fn duplicates(self) -> bool {
        self != Self::Entrance
    }
}

/// `base`, or `base` with the first free number after it, added to `used`. An empty base becomes
/// `Object`.
pub fn unique_name(base: &str, used: &mut HashSet<String>) -> String {
    let base = if base.trim().is_empty() {
        "Object"
    } else {
        base.trim()
    };
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    for suffix in 2u64.. {
        let candidate = format!("{base} {suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!()
}

/// The angle in -180 to 180 degrees, drawn to a right angle within 4 degrees of it and otherwise
/// rounded to a tenth.
pub fn rotation_degrees(angle: f32) -> f32 {
    // Explicit cardinal magnetism matches the existing authoring gesture, not LOD policy.
    let angle = (angle + 180.0).rem_euclid(360.0) - 180.0;
    let cardinal = (angle / 90.0).round() * 90.0;
    if (angle - cardinal).abs() <= 4.0 {
        cardinal
    } else {
        (angle * 10.0).round() / 10.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constrained_objects_never_advertise_unsupported_actions() {
        assert!(!ObjectKind::Driveway.rotates());
        assert!(!ObjectKind::Yard.rotates());
        assert!(!ObjectKind::Entrance.duplicates());
        assert!(ObjectKind::Entrance.rotates());
        assert!(ObjectKind::Mesh.duplicates());
        assert!(ObjectKind::parse("ghost", "").is_none());
    }

    #[test]
    fn names_and_angles_are_repeatable() {
        let mut used = HashSet::from(["Parking".into(), "Parking 2".into()]);
        assert_eq!(unique_name("Parking", &mut used), "Parking 3");
        assert_eq!(unique_name("Parking", &mut used), "Parking 4");
        assert_eq!(rotation_degrees(448.0), 90.0);
        assert_eq!(rotation_degrees(-448.0), -90.0);
        assert_eq!(rotation_degrees(45.0), 45.0);
    }
}
