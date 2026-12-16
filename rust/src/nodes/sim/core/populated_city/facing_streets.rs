// SPDX-License-Identifier: GPL-3.0-or-later

//! The land between two facing streets (`ZONE-27`, `PARCEL-12`): on the benchmark city's parcels,
//! the bands' land reaches from each row street's curb to the band's middle, so each side of a
//! band holds land of its district's land use at its depth.

use super::*;

// A 1 + 1 street's curb lies 5 m off its centre line, as the fixture's row streets.
const CURB_M: f32 = ROW_CURB_OFFSET_M;

// The fixture's bands between row streets whose cross streets are widened in place (their
// kerbside parking): each side of a band holds land of its district's land use reaching its
// depth.
#[test]
fn the_fixtures_bands_split_their_land_between_facing_streets() {
    let side = 800.0;
    assert_parcel_bands_split_between_facing_streets(side);
}

// For each band and each of its two row streets, the
// built and free parcels of the band's land use on the street's half of the band reach from its
// curb to the band's middle, the district's depth on parcels (rows are `2 x (curb + depth)`
// apart). `O(P v)` for the city's `P` parcels of `v` vertices.
fn assert_parcel_bands_split_between_facing_streets(side: f32) {
    use crate::simulation::parcels::land_use::LandUse;
    let core = zoned_city(side);
    let row_z = row_z_for(side);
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
        let depth = district.depth_m();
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
