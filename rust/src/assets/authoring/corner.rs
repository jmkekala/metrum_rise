// SPDX-License-Identifier: GPL-3.0-or-later

//! The asset editor's Street control (`ZONE-15`, docs/asset_editor.md "Corner assets"): which of
//! a corner lot's two streets the main entrance opens onto and a Driveway serves. The entrance
//! carries `street = "side"` (the front street is the default, written as no key); a Driveway's
//! street is the lot edge it lies on, so choosing it moves the Driveway onto that edge, keeping
//! its distance from the lot's street corner, and turns it to point into the lot. The side
//! street needs the building's `corner_side`. Pure: the editor's command writes the result into
//! its document. Constant work per edit.

use crate::assets::CornerSide;
use crate::assets::asset::geometry::{
    clamp_driveway_to_street_edge, driveway_street_axis, driveway_to_other_street,
};
use crate::assets::asset::validation::ZONE_CELL_M;
use serde_json::Value;

/// What choosing a street writes into one anchor.
#[derive(Debug, PartialEq)]
pub(crate) enum StreetEdit {
    /// The main entrance's `street` key: `Some("side")`, or `None` to remove it (the front).
    Entrance(Option<&'static str>),
    /// A Driveway's new `position` and inward `forward`, asset-local.
    Driveway {
        position: [f64; 3],
        forward: [f64; 3],
    },
}

// Position fields' precision, as `site_move` rounds (0.1 mm).
fn round(value: f32) -> f64 {
    (f64::from(value) * 10_000.0).round() / 10_000.0
}

fn number(value: &Value, index: usize) -> f32 {
    value[index].as_f64().unwrap_or(0.0) as f32
}

/// Anchor `anchor` of the editor document `params` set onto `street` (`"front"` or `"side"`).
/// Refused, with the reason the editor shows, for another anchor kind, an unknown street, a side
/// street without `corner_side` and a frontage off the lot axes.
pub(crate) fn set_street(
    params: &Value,
    anchor: usize,
    street: &str,
) -> Result<StreetEdit, String> {
    let entry = &params["anchors"][anchor];
    let side_street = match street {
        "front" => false,
        "side" => true,
        _ => return Err("Choose the front or the side street".into()),
    };
    let hand = CornerSide::from_name(params["corner_side"].as_str().unwrap_or_default());
    if side_street && hand.is_none() {
        return Err(
            "Only a corner lot has a side street: choose Corner lot under Site → Footprint & frontage first"
                .into(),
        );
    }
    let kind = entry["anchor_type"].as_str().unwrap_or_default();
    if kind == "entrance" && entry["name"] == "main" {
        return Ok(StreetEdit::Entrance(side_street.then_some("side")));
    }
    if kind != "driveway" {
        return Err("Only the main entrance and a Driveway open onto a street".into());
    }
    let frontage = &params["frontage_forward"];
    let cardinal = |v: f32| (v.abs() >= 0.98 || v.abs() <= 0.02).then(|| v.round());
    let (Some(fx), Some(fz)) = (cardinal(number(frontage, 0)), cardinal(number(frontage, 2)))
    else {
        return Err("Set the frontage along a lot axis first".into());
    };
    let outward = [fx, fz];
    let side = hand.map(|hand| hand.side_axis(outward));
    let half = ["lot_width_cells", "lot_depth_cells"]
        .map(|key| params[key].as_f64().unwrap_or(1.0) as f32 * ZONE_CELL_M * 0.5);
    let half_width = entry["width_m"].as_f64().unwrap_or(3.0) as f32 * 0.5;
    let position = &entry["position"];
    let pos = [number(position, 0), number(position, 2)];
    let from = driveway_street_axis(
        outward,
        side,
        [number(&entry["forward"], 0), number(&entry["forward"], 2)],
    );
    let to = side.filter(|_| side_street).unwrap_or(outward);
    let [x, z] = if from == to {
        clamp_driveway_to_street_edge(half, to, half_width, pos)
    } else {
        driveway_to_other_street(half, from, to, half_width, pos)
    };
    Ok(StreetEdit::Driveway {
        position: [round(x), round(number(position, 1)), round(z)],
        // `0.0 - v`, not `-v`: a zero component stays `0`, never `-0` in the written TOML.
        forward: [0.0 - f64::from(to[0]), 0.0, 0.0 - f64::from(to[1])],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn document(corner_side: Option<&str>) -> Value {
        json!({
            "lot_width_cells": 4, "lot_depth_cells": 4, "frontage_forward": [0.0, 0.0, 1.0],
            "corner_side": corner_side,
            "anchors": [
                {"anchor_type": "entrance", "name": "main", "position": [15.5, 0.0, -0.75], "forward": [0.707, 0.0, 0.707]},
                {"anchor_type": "driveway", "name": "car", "position": [11.5, 0.0, 20.0], "forward": [0.0, 0.0, -1.0], "width_m": 4.0},
                {"anchor_type": "parking", "name": "spot", "position": [0.0, 0.0, 0.0], "forward": [0.0, 0.0, -1.0]},
            ],
        })
    }

    // The grocery variant's side Driveway (`ZONE-15` trial): 8.5 m from the street corner on the
    // front edge (x 11.5) goes to z 11.5 on the right-hand side edge, pointing -X, and back.
    #[test]
    fn a_driveway_switches_street_about_the_corner_and_the_door_names_its_street() {
        let params = document(Some("right"));
        let side = set_street(&params, 1, "side").unwrap();
        assert_eq!(
            side,
            StreetEdit::Driveway {
                position: [20.0, 0.0, 11.5],
                forward: [-1.0, 0.0, 0.0]
            }
        );
        let mut moved = params.clone();
        moved["anchors"][1]["position"] = json!([20.0, 0.0, 11.5]);
        moved["anchors"][1]["forward"] = json!([-1.0, 0.0, 0.0]);
        assert_eq!(
            set_street(&moved, 1, "front").unwrap(),
            StreetEdit::Driveway {
                position: [11.5, 0.0, 20.0],
                forward: [0.0, 0.0, -1.0]
            }
        );
        assert_eq!(
            set_street(&params, 0, "side").unwrap(),
            StreetEdit::Entrance(Some("side"))
        );
        assert_eq!(
            set_street(&params, 0, "front").unwrap(),
            StreetEdit::Entrance(None)
        );
        // A left-hand lot's side edge is -X and its corner at x -20: 31.5 m from it on the front
        // edge is z -11.5 on the side edge.
        let left = set_street(&document(Some("left")), 1, "side").unwrap();
        assert_eq!(
            left,
            StreetEdit::Driveway {
                position: [-20.0, 0.0, -11.5],
                forward: [1.0, 0.0, 0.0]
            }
        );
    }

    #[test]
    fn the_side_street_needs_a_corner_lot_and_only_the_door_and_driveways_have_a_street() {
        let ordinary = document(None);
        assert!(
            set_street(&ordinary, 0, "side")
                .unwrap_err()
                .contains("Only a corner lot")
        );
        assert!(
            set_street(&ordinary, 1, "side")
                .unwrap_err()
                .contains("Only a corner lot")
        );
        // A Driveway left on the side edge after the corner lot is cleared goes back to the front.
        let mut stranded = ordinary.clone();
        stranded["anchors"][1]["position"] = json!([20.0, 0.0, 11.5]);
        stranded["anchors"][1]["forward"] = json!([-1.0, 0.0, 0.0]);
        assert_eq!(
            set_street(&stranded, 1, "front").unwrap(),
            StreetEdit::Driveway {
                position: [18.0, 0.0, 20.0],
                forward: [0.0, 0.0, -1.0]
            }
        );
        let corner = document(Some("right"));
        assert!(
            set_street(&corner, 2, "side")
                .unwrap_err()
                .contains("Only the main entrance")
        );
        assert!(
            set_street(&corner, 0, "back")
                .unwrap_err()
                .contains("front or the side")
        );
    }
}
