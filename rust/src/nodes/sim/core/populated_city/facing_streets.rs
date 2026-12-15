// SPDX-License-Identifier: GPL-3.0-or-later

//! The land between two facing streets (`ZONE-27`): each side keeps its rows to the middle
//! whatever the paint order, and painting one side never changes the other side's unpainted
//! cells. Before the fix a street's paint captured the facing street's curb on its own grid
//! frame (`continuity::pinned_candidates`) wherever the curbs lay a whole number of cells apart
//! and their frames out of step: the side painted first kept its rows, the other side lost rows
//! to holes, and a band painted in one stroke kept no road link and cut no lot.

use super::*;

// A 1 + 1 street's curb lies 5 m off its centre line, as the fixture's row streets.
const CURB_M: f32 = ROW_CURB_OFFSET_M;

// The fixture's bands between row streets whose cross streets are widened in place (their
// kerbside parking): every cell between two facing curbs stands, painted, and each side of a
// band holds lots of its district's depth on its own street. On the parcels' city (`PARCEL-12`
// round p12-P1-6) each side of a band holds land of its district's land use reaching its depth.
#[test]
fn the_fixtures_bands_split_their_land_between_facing_streets() {
    let side = 800.0;
    assert_parcel_bands_split_between_facing_streets(side);
    let core = zoned_city_on(side, CityLand::Cells);
    let row_z = row_z_for(side, CityLand::Cells);
    let half_x = 0.5 * CROSS_SPACING_M * (crosses_for(side) - 1) as f32;
    for (band, rows) in row_z.windows(2).enumerate() {
        let district = band_district(band);
        let (z0, z1) = (rows[0] + CURB_M, rows[1] - CURB_M);
        // Mid-block columns, away from the corners and the small parking lots.
        for block in 0..(2.0 * half_x / CROSS_SPACING_M) as usize {
            let x = -half_x + (block as f32 + 0.25) * CROSS_SPACING_M;
            let mut z = z0 + 0.5 * CELL_M;
            while z < z1 {
                let key = core
                    .zoning
                    .cells
                    .pick(DVec2::new(f64::from(x), f64::from(z)));
                assert!(
                    key.is_some_and(|key| core.zoning.cells.profile(key).is_some_and(|p| p != 0)),
                    "band {band}: no painted cell at ({x}, {z})"
                );
                z += CELL_M;
            }
        }
        let deepest = |road_z: f32| {
            core.zoning
                .parcels()
                .iter()
                .filter(|parcel| {
                    let centre = parcel.center().y;
                    let edge = core.region_graph.edge(parcel.edge_idx());
                    let start = core.region_graph.node(edge.start_node).pos;
                    let end = core.region_graph.node(edge.end_node).pos;
                    centre > z0
                        && centre < z1
                        && (start.z - road_z).abs() < 1.0
                        && (end.z - road_z).abs() < 1.0
                })
                .filter_map(|parcel| parcel.cell_lot().map(|lot| lot.depth()))
                .max()
        };
        // The district's deepest lots: homes three cells, factories four, the grocery five.
        let wanted = match district.depth_cells {
            3 => 3,
            5 => 4,
            depth => depth - 1,
        };
        for road_z in rows {
            assert!(
                deepest(*road_z).is_some_and(|depth| depth >= wanted),
                "band {band} ({} a side): the street at z {road_z} holds lots no deeper than {:?}",
                district.depth_cells,
                deepest(*road_z)
            );
        }
    }
}

// The parcel half: on the parcels' city, for each band and each of its two row streets, the
// built and free parcels of the band's land use on the street's half of the band reach from its
// curb to the band's middle, the district's depth on parcels (rows are `2 x (curb + depth)`
// apart). `O(P v)` for the city's `P` parcels of `v` vertices.
fn assert_parcel_bands_split_between_facing_streets(side: f32) {
    use crate::simulation::parcels::land_use::LandUse;
    let core = zoned_city_on(side, CityLand::Parcels);
    let row_z = row_z_for(side, CityLand::Parcels);
    let book = &core.parcels;
    let metres = |polygon: &[[i64; 2]]| -> Vec<f32> {
        polygon.iter().map(|p| p[1] as f32 / 1000.0).collect()
    };
    // Each parcel's land use and its vertices' z, built and free.
    let mut land: Vec<(LandUse, Vec<f32>)> = (book.built().iter())
        .map(|(_, record)| (record.land_use, metres(&record.polygon)))
        .collect();
    for (block, free) in book.painted_blocks() {
        for (parcel, &key) in free.free_parcels().iter().zip(&free.keys) {
            let Some(land_use) = book.free_parcel(key).and_then(|p| p.land_use) else {
                continue;
            };
            let world = book.to_world(block, &parcel.polygon).expect("a painted block");
            land.push((land_use, metres(&world)));
        }
    }
    for (band, rows) in row_z.windows(2).enumerate() {
        let district = band_district(band);
        let depth = district.depth_m(CityLand::Parcels);
        let middle = 0.5 * (rows[0] + rows[1]);
        for &road_z in rows {
            let reach = (land.iter())
                .filter(|(land_use, _)| *land_use == district.land_use())
                .filter(|(_, zs)| {
                    let centre = zs.iter().sum::<f32>() / zs.len() as f32;
                    // between the street and the band's middle
                    (centre - road_z) * (middle - road_z) > 0.0
                        && (centre - middle) * (road_z - middle) > 0.0
                })
                .map(|(_, zs)| zs.iter().map(|z| (z - road_z).abs()).fold(0.0, f32::max))
                .fold(0.0, f32::max)
                - CURB_M;
            assert!(
                reach >= depth - 1.0,
                "band {band} ({:?}): the street at z {road_z} holds land {reach} m deep, its \
                 depth {depth} m",
                district.land_use()
            );
        }
    }
}
