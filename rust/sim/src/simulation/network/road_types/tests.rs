// SPDX-License-Identifier: GPL-3.0-or-later

//! The layout check, widths, built-ins and name rules (`ROAD-101`).

use super::*;

const S: RoadPart = RoadPart::Sidewalk {
    width_m: crate::config::SIDEWALK_WIDTH,
    cycling: false,
};
const F: RoadPart = RoadPart::CarLane { forward: true };
const B: RoadPart = RoadPart::CarLane { forward: false };
const W: RoadPart = RoadPart::Footpath {
    width_m: FOOTPATH_DEFAULT_WIDTH_M,
    cycling: false,
};
const P: RoadPart = RoadPart::Parking;

fn median(style: MedianStyle, width_m: f32) -> RoadPart {
    RoadPart::Median(RoadMedian { style, width_m })
}

fn grass(width_m: f32) -> RoadPart {
    median(MedianStyle::KerbedGrass, width_m)
}

fn refused(parts: &[RoadPart]) -> (&'static str, Option<usize>) {
    let refusal = check_layout(parts).expect_err("the layout is refused");
    (refusal.reason, refusal.part)
}

#[test]
fn every_layout_refusal_has_its_key_and_part() {
    let m = grass(3.0);
    let cases: &[(&[RoadPart], &str, Option<usize>)] = &[
        (&[W, S], "layout_footpath_alone", Some(0)),
        (&[S, B, W, F, S], "layout_footpath_alone", Some(2)),
        (&[], "layout_no_car_lane", None),
        (&[S], "layout_no_car_lane", None),
        (&[S, B, S, F, S], "layout_sidewalks", Some(2)),
        (&[S, B, P, F, S], "layout_parking_at_kerb", Some(2)),
        (&[S, P, P, F, S], "layout_parking_at_kerb", Some(2)),
        // Per side: a parking lane needs its own side's sidewalk (D4).
        (&[P, B, F], "layout_parking_needs_sidewalk", Some(0)),
        (&[B, F, P], "layout_parking_needs_sidewalk", Some(2)),
        (&[P, B, F, S], "layout_parking_needs_sidewalk", Some(0)),
        (&[S, B, F, P], "layout_parking_needs_sidewalk", Some(3)),
        (&[S, P, S], "layout_no_car_lane", None),
        (&[S, P, P, S], "layout_no_car_lane", None),
        (&[B, S, F], "layout_sidewalks", Some(1)),
        (&[B, B, m, m, F], "layout_two_medians", Some(3)),
        (&[F, B], "layout_lane_order", Some(1)),
        (&[m, B, F], "layout_median_at_edge", Some(0)),
        (&[S, B, m, m, F, S], "layout_two_medians", Some(3)),
        (&[S, F, B, S], "layout_lane_order", Some(2)),
        (&[S, B, F, B, S], "layout_lane_order", Some(3)),
        (&[S, S], "layout_no_car_lane", None),
        (&[S, m, S], "layout_no_car_lane", None),
        (&[S, F, F, F, F, F, S], "too_many_lanes", None),
        (&[S, B, B, B, B, B, F, S], "too_many_lanes", None),
        (
            &[S, B, grass(1.0), F, S],
            "median_width_out_of_range",
            Some(2),
        ),
        (
            &[S, B, grass(f32::NAN), F, S],
            "median_width_out_of_range",
            Some(2),
        ),
        (&[S, F, m, F, S], "median_requires_both_directions", Some(2)),
        (&[S, m, F, S], "median_requires_both_directions", Some(1)),
        (&[S, B, B, m, S], "median_requires_both_directions", Some(3)),
        (&[S, B, m, B, F, S], "layout_lanes_split", Some(2)),
        (&[S, B, F, m, F, S], "layout_lanes_split", Some(3)),
        (&[S, m, B, F, S], "layout_median_at_edge", Some(1)),
        (&[S, B, F, m, S], "layout_median_at_edge", Some(3)),
    ];
    for (parts, reason, part) in cases {
        assert_eq!(refused(parts), (*reason, *part), "{parts:?}");
    }
}

#[test]
fn valid_layouts_build_their_cross_section() {
    let paving = median(MedianStyle::KerbedPaving, 2.0);
    let RoadPart::Median(paving_median) = paving else {
        unreachable!()
    };
    let section = |fwd_lanes, bkw_lanes, median| RoadCrossSection {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        footpath_width_m: FOOTPATH_DEFAULT_WIDTH_M,
        fwd_lanes,
        bkw_lanes,
        median,
        parking: RoadParking::NONE,
        sidewalks: SidewalkSides::BOTH,
    };
    let parked = |left, right| RoadCrossSection {
        parking: RoadParking { left, right },
        ..section(1, 1, None)
    };
    let bare = |fwd_lanes, bkw_lanes, median| RoadCrossSection {
        sidewalks: SidewalkSides::NONE,
        ..section(fwd_lanes, bkw_lanes, median)
    };
    let cases: &[(&[RoadPart], RoadCrossSection)] = &[
        (&[W], RoadCrossSection::WALKWAY),
        (&[B, F], bare(1, 1, None)),
        (&[F], bare(1, 0, None)),
        (&[B, B, paving, F, F], bare(2, 2, Some(paving_median))),
        (&[S, B, F, S], section(1, 1, None)),
        (&[S, F, S], section(1, 0, None)),
        (&[S, B, S], section(0, 1, None)),
        (&[S, B, F, F, S], section(2, 1, None)),
        (
            &[S, B, B, paving, F, F, S],
            section(2, 2, Some(paving_median)),
        ),
        (&[S, B, B, B, B, F, F, F, F, S], section(4, 4, None)),
        // One side only (`ROAD-107`): the end with the sidewalk names the side.
        (
            &[S, B, F],
            RoadCrossSection {
                sidewalks: SidewalkSides::LEFT,
                ..bare(1, 1, None)
            },
        ),
        (
            &[B, F, S],
            RoadCrossSection {
                sidewalks: SidewalkSides::RIGHT,
                ..bare(1, 1, None)
            },
        ),
        (
            &[F, S],
            RoadCrossSection {
                sidewalks: SidewalkSides::RIGHT,
                ..bare(1, 0, None)
            },
        ),
        (
            &[S, B, B, paving, F, F],
            RoadCrossSection {
                sidewalks: SidewalkSides::LEFT,
                ..bare(2, 2, Some(paving_median))
            },
        ),
        (&[S, P, B, F, P, S], parked(true, true)),
        (&[S, P, B, F, S], parked(true, false)),
        (&[S, B, F, P, S], parked(false, true)),
        (
            &[S, P, B, F],
            RoadCrossSection {
                sidewalks: SidewalkSides::LEFT,
                ..parked(true, false)
            },
        ),
        (
            &[B, F, P, S],
            RoadCrossSection {
                sidewalks: SidewalkSides::RIGHT,
                ..parked(false, true)
            },
        ),
        (
            &[S, F, P, S],
            RoadCrossSection {
                parking: RoadParking {
                    left: false,
                    right: true,
                },
                ..section(1, 0, None)
            },
        ),
    ];
    for (parts, expected) in cases {
        let section = check_layout(parts).unwrap();
        assert_eq!(section, *expected);
        // The canonical layout is the drawn one and checks back to the same cross-section.
        assert_eq!(section.parts(), *parts);
        assert_eq!(check_layout(&section.parts()), Ok(section));
    }
}

#[test]
fn widths_sum_to_the_edge_width_plus_sidewalks() {
    let (widths, carriageway, total) = layout_widths(&[S, B, B, grass(3.0), F, F, S]);
    assert_eq!(widths, [1.5, 3.5, 3.5, 3.0, 3.5, 3.5, 1.5]);
    assert_eq!((carriageway, total), (17.0, 20.0));
    let section = check_layout(&[S, B, B, grass(3.0), F, F, S]).unwrap();
    assert_eq!(
        carriageway,
        Edge::cross_section_width_m(
            section.fwd_lanes,
            section.bkw_lanes,
            section.median,
            Default::default()
        )
    );
    // A walkway is its footpath, as wide as a 0 + 0 edge.
    let (widths, carriageway, total) = layout_widths(&[W]);
    assert_eq!((widths, carriageway, total), (vec![2.0], 2.0, 2.0));
    assert_eq!(
        carriageway,
        Edge::cross_section_width_m(0, 0, None, Default::default())
    );
    // Refused layouts still have widths for the builder to draw.
    assert_eq!(layout_widths(&[S, F, B, S]).2, 10.0);
    // One sidewalk (`ROAD-107`): the other end gets its shoulder.
    assert_eq!(layout_widths(&[S, B, F]), (vec![1.5, 3.5, 3.5], 7.0, 9.25));
    assert_eq!(layout_widths(&[B, F, S]), (vec![3.5, 3.5, 1.5], 7.0, 9.25));
    // Without sidewalks the roadbed builds a 0.75 m shoulder each side.
    let (widths, carriageway, total) = layout_widths(&[B, grass(3.0), F]);
    assert_eq!((widths, carriageway, total), (vec![3.5, 3.0, 3.5], 10.0, 11.5));
    let section = check_layout(&[B, grass(3.0), F]).unwrap();
    assert_eq!(
        carriageway,
        Edge::cross_section_width_m(
            section.fwd_lanes,
            section.bkw_lanes,
            section.median,
            section.parking
        )
    );
}

#[test]
fn sidewalk_layout_widths_use_the_half_metre_grid_on_each_side() {
    let sidewalk = |width_m| RoadPart::Sidewalk { width_m, cycling: false };
    let widths = [1.5, 2.0, 2.5, 3.0, 3.5, 4.0];
    for (left, right) in widths.into_iter().zip(widths.into_iter().rev()) {
        let parts = [sidewalk(left), B, F, sidewalk(right)];
        let section = check_layout(&parts).unwrap();
        assert_eq!(section.parts(), parts);
        // 3.5 + 3.5 m of asphalt and a combined 5.5 m of sidewalk.
        assert_eq!(
            layout_widths(&parts),
            (vec![left, 3.5, 3.5, right], 7.0, 12.5)
        );
    }
    for bad in [1.25, 4.5, f32::NAN] {
        assert_eq!(
            refused(&[sidewalk(bad), B, F, S]),
            ("sidewalk_width_out_of_range", Some(0))
        );
        assert_eq!(
            refused(&[S, B, F, sidewalk(bad)]),
            ("sidewalk_width_out_of_range", Some(3))
        );
    }
}

#[test]
fn the_builtins_build_todays_roads_menu() {
    let expected = [
        ("Walkway", 0, 0, 1.5),
        ("2-Lane Road", 1, 1, 2.0),
        ("4-Lane Road", 2, 2, 3.0),
        ("One-Way 1L", 1, 0, 2.0),
        ("One-Way 2L", 2, 0, 2.5),
        ("Gravel Road", 1, 1, 2.0),
        // No sidewalks: the widths keep their zero code.
        ("Country Road", 1, 1, 1.5),
    ];
    assert_eq!(BUILTIN_ROAD_TYPES.len(), expected.len());
    for (builtin, (name, fwd_lanes, bkw_lanes, sidewalk_m)) in
        BUILTIN_ROAD_TYPES.iter().zip(expected)
    {
        let ty = RoadType::from_builtin(builtin);
        assert_eq!(ty.name, name);
        assert!(ty.builtin && ty.id.starts_with("builtin:"));
        let section = check_layout(&ty.parts).unwrap();
        assert_eq!(
            section,
            RoadCrossSection {
                sidewalk_widths: SidewalkWidths::new(sidewalk_m, sidewalk_m).unwrap(),
                footpath_width_m: FOOTPATH_DEFAULT_WIDTH_M,
                fwd_lanes,
                bkw_lanes,
                median: None,
                parking: RoadParking::NONE,
                sidewalks: SidewalkSides::both_or_none(fwd_lanes > 0 && name != "Country Road"),
            }
        );
        assert_eq!(ty.usable(), Some(section));
        // Every paved built-in draws today's edge: 50 km/h (none for the walkway), sidewalks,
        // zoning. The gravel road is slower and unlit (`ROAD-148`); the country road is faster, unlit
        // and without lots, as marker posts need (`ROAD-152`).
        assert_eq!(ty.gravel, name == "Gravel Road");
        let country = name == "Country Road";
        assert_eq!(ty.street_lights, !ty.gravel && !country);
        assert_eq!(ty.zoning, !country);
        if ty.gravel || country {
            assert_eq!(ty.speed_kmh, if country { 80 } else { 40 });
            continue;
        }
        assert_eq!(ty.speed_kmh, if fwd_lanes > 0 { 50 } else { 0 });
        if fwd_lanes > 0 {
            let attributes = RoadAttributes::new(ty.speed_kmh, section.sidewalks, ty.zoning);
            assert_eq!(attributes, RoadAttributes::DEFAULT);
        }
    }
    assert_eq!(
        RoadAttributes::DEFAULT.speed_ms.to_bits(),
        RoadAttributes::new(50, SidewalkSides::BOTH, true).speed_ms.to_bits()
    );
    assert_eq!(RoadAttributes::speed_kmh_of(config::DEFAULT_URBAN_ROAD_SPEED_MS), 50);
    let types: Vec<RoadType> = BUILTIN_ROAD_TYPES
        .iter()
        .map(RoadType::from_builtin)
        .collect();
    let id_of =
        |section, speed| type_of(&types, section, speed, true, false).map(|ty| ty.id.as_str());
    assert_eq!(id_of(RoadCrossSection::WALKWAY, 50), Some("builtin:walkway"));
    let two_lane = BUILTIN_ROAD_TYPES[1].cross_section;
    assert_eq!(id_of(two_lane, 50), Some("builtin:road_2l"));
    assert_eq!(id_of(check_layout(&[S, B, F, S]).unwrap(), 50), None);
    // Sidewalks, speed and street lights are part of the match.
    assert_eq!(id_of(two_lane, 60), None);
    assert!(type_of(&types, two_lane, 50, false, false).is_none());
    // So is the surface: the gravel road's section, speed and lights on asphalt match nothing.
    let gravel = type_of(&types, two_lane, 40, false, true).map(|ty| ty.id.as_str());
    assert_eq!(gravel, Some("builtin:gravel"));
    assert!(type_of(&types, two_lane, 40, false, false).is_none());
    assert_eq!(id_of(check_layout(&[B, F]).unwrap(), 50), None);
    let divided = check_layout(&[S, B, grass(3.0), F, S]).unwrap();
    assert!(type_of(&types, divided, 50, true, false).is_none());
}

#[test]
fn speeds_are_the_posted_limits() {
    let road = check_layout(&[S, B, F, S]).unwrap();
    for speed in [20, 50, 70, 80, 100, 120] {
        assert_eq!(check_speed_kmh(road, speed), Ok(speed as u16));
    }
    for speed in [0, 10, 15, 90, 110, 125, 130, -20, 65_556] {
        assert_eq!(check_speed_kmh(road, speed), Err("speed_out_of_range"));
    }
    assert_eq!(check_speed_kmh(RoadCrossSection::WALKWAY, 999), Ok(0));
    let tool = RoadAttributes::from_tool(100, 0, false, true).unwrap();
    assert_eq!(
        tool.speed_ms.to_bits(),
        (100.0_f32 * config::KMH_TO_MPS).to_bits()
    );
    assert_eq!(RoadAttributes::speed_kmh_of(tool.speed_ms), 100);
    assert_eq!(
        RoadAttributes::from_tool(5, 3, true, true),
        Err("speed_out_of_range")
    );
}

#[test]
fn names_are_trimmed_bounded_and_compared_ignoring_case() {
    assert_eq!(clean_name("  Boulevard \t"), Ok("Boulevard"));
    assert_eq!(clean_name("   "), Err("name_empty"));
    assert_eq!(clean_name(&"é".repeat(40)), Ok("é".repeat(40).as_str()));
    assert_eq!(clean_name(&"é".repeat(41)), Err("name_too_long"));
    assert_eq!(clean_name("Main\nStreet"), Err("name_invalid_characters"));
    assert_eq!(clean_name("Main\u{7}"), Err("name_invalid_characters"));
    assert!(same_name("Kävelykatu", " KÄVELYKATU "));
    assert!(same_name("2-lane road", "2-Lane Road"));
    assert!(!same_name("Road", "Roads"));
}

#[test]
fn suggested_names_describe_the_layout_and_skip_taken_ones() {
    let section = |parts: &[RoadPart]| check_layout(parts).unwrap();
    let divided = section(&[S, B, B, grass(3.0), F, F, S]);
    assert_eq!(
        suggested_name(divided, Default::default(), |_| false),
        "2+2 Grass 3 m"
    );
    let painted = section(&[S, B, median(MedianStyle::Painted, 1.5), F, S]);
    assert_eq!(
        suggested_name(painted, Default::default(), |_| false),
        "1+1 Painted 1.5 m"
    );
    assert_eq!(
        suggested_name(section(&[S, F, F, S]), Default::default(), |_| false),
        "2+0"
    );
    // A road with one sidewalk names its side (`ROAD-107`).
    assert_eq!(
        suggested_name(section(&[S, B, F]), Default::default(), |_| false),
        "1+1 L"
    );
    assert_eq!(
        suggested_name(section(&[F, S]), Default::default(), |_| false),
        "1+0 R"
    );
    assert_eq!(
        suggested_name(section(&[B, grass(3.0), F, S]), Default::default(), |_| {
            false
        }),
        "1+1 R Grass 3 m"
    );
    assert_eq!(
        suggested_name(section(&[S, P, B, F, P, S]), Default::default(), |_| false),
        "1+1 Parking"
    );
    assert_eq!(
        suggested_name(section(&[S, B, F, P, S]), Default::default(), |_| false),
        "1+1 Parking R"
    );
    let taken = ["2+2 grass 3 m", "2+2 Grass 3 m (2)"];
    let is_taken = |name: &str| taken.iter().any(|taken| same_name(taken, name));
    assert_eq!(
        suggested_name(divided, Default::default(), is_taken),
        "2+2 Grass 3 m (3)"
    );
    assert_eq!(
        suggested_name(RoadCrossSection::WALKWAY, Default::default(), |name| {
            same_name(name, "Walkway")
        }),
        "Walkway (2)"
    );
    // Turn pockets follow the layout (`ROAD-128`).
    let pockets = |left, right| RoadTypePockets {
        left,
        right,
        ..Default::default()
    };
    let two_lane = section(&[S, B, F, S]);
    assert_eq!(
        suggested_name(two_lane, pockets(true, true), |_| false),
        "1+1 Pockets"
    );
    assert_eq!(
        suggested_name(two_lane, pockets(false, true), |_| false),
        "1+1 Pocket R"
    );
    assert_eq!(
        suggested_name(two_lane, pockets(true, false), |name| {
            name == "1+1 Pocket L"
        }),
        "1+1 Pocket L (2)"
    );
    assert_eq!(
        suggested_name(two_lane, pockets(false, false), |_| false),
        "1+1"
    );
}

#[test]
fn pockets_fit_the_layout_they_are_saved_with() {
    // A left pocket on a divided two-way road takes a lane's width out of a raised median and
    // leaves its kerb stub (`ROAD-128`); right pockets and undivided roads always have room.
    let road = |fwd_lanes, bkw_lanes, style, width_m| RoadCrossSection {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        footpath_width_m: FOOTPATH_DEFAULT_WIDTH_M,
        fwd_lanes,
        bkw_lanes,
        median: RoadMedian::from_tool(style, width_m).unwrap(),
        parking: RoadParking::NONE,
        sidewalks: SidewalkSides::BOTH,
    };
    let pockets = |left, right| RoadTypePockets {
        left,
        right,
        body_m: 60.0,
    };
    let left = Err("pocket_requires_wide_median");
    assert_eq!(pockets(true, true).fits(&road(1, 1, 0, 0.0)), Ok(()));
    assert_eq!(pockets(true, true).fits(&road(1, 1, 2, 3.0)), left);
    assert_eq!(pockets(true, false).fits(&road(1, 1, 1, 1.0)), left);
    assert_eq!(pockets(true, true).fits(&road(1, 1, 2, 4.0)), Ok(()));
    assert_eq!(pockets(false, true).fits(&road(1, 1, 2, 3.0)), Ok(()));
    assert_eq!(pockets(true, false).fits(&road(2, 0, 0, 0.0)), Ok(()));
    assert_eq!(
        pockets(true, true).fits(&road(3, 3, 0, 0.0)),
        Err("pocket_lane_limit")
    );
    assert_eq!(pockets(false, true).fits(&road(3, 3, 0, 0.0)), Ok(()));
}

#[test]
fn footpath_widths_use_the_half_metre_grid() {
    for steps in 3..=10 {
        let width_m = steps as f32 * 0.5;
        let part = RoadPart::Footpath { width_m, cycling: false };
        let section = check_layout(&[part]).unwrap();
        assert_eq!(section.footpath_width_m, width_m);
        assert_eq!(section.parts(), [part]);
        assert_eq!(layout_widths(&[part]), (vec![width_m], width_m, width_m));
    }
    for width_m in [0.0, 1.0, 1.25, 2.25, 5.5, f32::NAN, f32::INFINITY] {
        assert_eq!(
            refused(&[RoadPart::Footpath { width_m, cycling: false }]),
            ("footpath_width_out_of_range", Some(0)),
        );
    }
}

// `ROAD-153`: cycling needs 3.5 m, on a walkway and on each sidewalk, and the parts give back
// the cross-section they came from.
#[test]
fn cycling_needs_a_wide_path() {
    let path = |width_m| RoadPart::Footpath {
        width_m,
        cycling: true,
    };
    let side = |width_m, cycling| RoadPart::Sidewalk { width_m, cycling };
    assert_eq!(refused(&[path(3.0)]), ("cycling_needs_width", Some(0)));
    let section = check_layout(&[path(3.5)]).unwrap();
    assert_eq!(section.sidewalk_widths.cycling(), SidewalkSides::RIGHT);
    assert_eq!(section.parts(), [path(3.5)]);
    assert_eq!(section.base_name(), CYCLE_PATH_NAME);

    assert_eq!(
        refused(&[side(1.5, false), B, F, side(3.0, true)]),
        ("cycling_needs_width", Some(3))
    );
    let parts = [side(1.5, false), B, F, side(3.5, true)];
    let section = check_layout(&parts).unwrap();
    assert_eq!(section.sidewalk_widths.cycling(), SidewalkSides::RIGHT);
    assert_eq!(section.parts(), parts);
    // A road with one sidewalk keeps cycling on that side.
    let left = check_layout(&[side(4.0, true), F]).unwrap();
    assert_eq!(left.sidewalk_widths.cycling(), SidewalkSides::LEFT);
}
