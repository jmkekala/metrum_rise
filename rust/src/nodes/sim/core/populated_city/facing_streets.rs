// SPDX-License-Identifier: GPL-3.0-or-later

//! The land between two facing streets (`ZONE-27`): each side keeps its rows to the middle
//! whatever the paint order, and painting one side never changes the other side's unpainted
//! cells. Before the fix a street's paint captured the facing street's curb on its own grid
//! frame (`continuity::pinned_candidates`) wherever the curbs lay a whole number of cells apart
//! and their frames out of step: the side painted first kept its rows, the other side lost rows
//! to holes, and a band painted in one stroke kept no road link and cut no lot.

use super::*;
use crate::simulation::zoning::cells::{CellBounds, CellSelectionShape};
use std::collections::BTreeMap;

// A 1 + 1 street's curb lies 5 m off its centre line, as the fixture's row streets.
const CURB_M: f32 = ROW_CURB_OFFSET_M;

#[derive(Clone, Copy, Debug)]
enum Order {
    OneStroke,
    SouthFirst,
    NorthFirst,
}

const ORDERS: [Order; 3] = [Order::OneStroke, Order::SouthFirst, Order::NorthFirst];

// Two streets 400 m long along x, curbs `gap` metres apart, the north street's frame `shift`
// metres out of step with the south street's. `closed`: cross streets close the block at both
// ends, the facing streets drawn in opposite directions, as a player draws a block round.
#[derive(Clone, Copy, Debug)]
struct Scene {
    gap: f32,
    shift: f32,
    closed: bool,
}

impl Scene {
    fn north_z(self) -> f32 {
        self.gap + 2.0 * CURB_M
    }

    // The land between the curbs.
    fn band(self) -> CellBounds {
        CellBounds {
            min: DVec2::new(-190.0, f64::from(CURB_M)),
            max: DVec2::new(190.0, f64::from(self.north_z() - CURB_M)),
        }
    }

    // The south half of the band and the north half, each short of the middle by a metre, so a
    // cell of the other side ending at the middle lies in neither.
    fn halves(self) -> [CellBounds; 2] {
        let band = self.band();
        let middle = (band.min.y + band.max.y) * 0.5;
        [
            CellBounds {
                min: band.min,
                max: DVec2::new(band.max.x, middle - 1.0),
            },
            CellBounds {
                min: DVec2::new(band.min.x, middle + 1.0),
                max: band.max,
            },
        ]
    }

    fn build(self) -> SimCore {
        let mut core = SimCore {
            treasury: CityTreasury::new(FUNDED_TREASURY),
            benchmark_mode: true,
            ..SimCore::new(WorldConfig::new(2048.0, 2048.0, 40.0, 10.0))
        };
        core.precompute_road_mesh_data();
        install_city_stock(&mut core);
        let n = self.north_z();
        let east = 200.0 + self.shift;
        let roads = if self.closed {
            vec![
                ((-200.0, 0.0), (east, 0.0)),
                ((east, n), (-200.0, n)),
                ((-200.0, 0.0), (-200.0, n)),
                ((east, 0.0), (east, n)),
            ]
        } else {
            vec![
                ((-200.0, 0.0), (200.0, 0.0)),
                ((-200.0 + self.shift, n), (east, n)),
            ]
        };
        for (a, b) in roads {
            add_road(&mut core, a, b, 1);
            // A commit's deferred lot plan is adopted before the next edit, as frames do.
            core.prepare_cell_lots_internal();
            assert_generated_as_a_load(&mut core, "road");
        }
        core
    }
}

// The cells of `bounds` as (frame, x, y, road links), sorted: what generation decided; with
// `paint`, each cell's paint too.
fn cells(core: &SimCore, bounds: CellBounds, paint: bool) -> Vec<String> {
    let cells = &core.zoning.cells;
    let mut rows = Vec::new();
    cells.visit_in_bounds(bounds, |key| {
        rows.push(format!(
            "{:?} {} {} {:?} {:?}",
            cells.frame(key.grid),
            key.x,
            key.y,
            cells.frontages(key),
            paint.then(|| cells.profile(key))
        ));
    });
    rows.sort();
    rows
}

// Every chunk's generated cells, as the overlay shows them, equal a load's.
fn assert_generated_as_a_load(core: &mut SimCore, step: &str) {
    core.generate_every_cell_chunk();
    assert_eq!(
        core.zoning.cells.digests().1,
        core.freshly_generated_cells(),
        "{step}: generated cells against a load's"
    );
}

// Paints `zone` with a brush of `radius` along the band at `z`, then derives the lots.
fn paint(core: &mut SimCore, zone: ZoneType, z: f64, radius: f64) {
    let profile = core
        .zoning
        .profiles
        .runtime_id_for_zone_density(zone, ZoneDensity::Low)
        .unwrap();
    let path = [DVec2::new(-150.0, z), DVec2::new(150.0, z)];
    let preview =
        core.preview_cell_selection_internal(CellSelectionShape::Brush { radius_m: radius }, &path);
    assert!(!preview.selection.cells.is_empty());
    assert!(core.apply_cell_selection_internal(&preview, profile));
    core.prepare_cell_lots_internal();
}

// Paints the band industrial in `order`: one stroke, or a strip on each side half the band deep
// (whole cells), checking after the first strip that the other half's cells did not change.
fn paint_band(core: &mut SimCore, scene: Scene, order: Order) {
    let band = scene.band();
    let (z0, z1) = (band.min.y, band.max.y);
    let depth = (f64::from(scene.gap) / 20.0).floor() * 10.0;
    let south = (z0 + depth * 0.5, depth * 0.5 - 1.0);
    let north = (z1 - depth * 0.5, depth * 0.5 - 1.0);
    let [south_half, north_half] = scene.halves();
    let (first, second, other) = match order {
        Order::OneStroke => {
            paint(
                core,
                ZoneType::Industrial,
                (z0 + z1) * 0.5,
                (z1 - z0) * 0.5 - 1.0,
            );
            assert_generated_as_a_load(core, "one stroke");
            return;
        }
        Order::SouthFirst => (south, north, north_half),
        Order::NorthFirst => (north, south, south_half),
    };
    let unpainted = cells(core, other, true);
    paint(core, ZoneType::Industrial, first.0, first.1);
    assert_generated_as_a_load(core, "first strip");
    assert_eq!(
        cells(core, other, true),
        unpainted,
        "{scene:?} {order:?}: the first strip changed the other side's cells"
    );
    paint(core, ZoneType::Industrial, second.0, second.1);
    assert_generated_as_a_load(core, "second strip");
}

// The band's lots on the street at `road_z`: (lot depth in cells, count).
fn lots_on(core: &SimCore, scene: Scene, road_z: f32) -> BTreeMap<u8, usize> {
    let band = scene.band();
    let mut lots = BTreeMap::new();
    for parcel in core.zoning.parcels() {
        let Some(lot) = parcel.cell_lot() else {
            continue;
        };
        let centre = f64::from(parcel.center().y);
        let edge = core.region_graph.edge(parcel.edge_idx());
        let start = core.region_graph.node(edge.start_node).pos;
        let end = core.region_graph.node(edge.end_node).pos;
        if centre > band.min.y
            && centre < band.max.y
            && (start.z - road_z).abs() < 1.0
            && (end.z - road_z).abs() < 1.0
        {
            *lots.entry(lot.depth()).or_default() += 1;
        }
    }
    lots
}

// Each paint order gives the same cells (and both strip orders the same paint: an odd band's
// strips leave its middle row unpainted), painting one side leaves the other side's cells as they
// were, and every step's cells equal a load's. With eight cells or more between the curbs, each
// side holds four-deep lots.
fn assert_even_split(scene: Scene) {
    let mut products = Vec::new();
    for order in ORDERS {
        let mut core = scene.build();
        // The band unpainted first, as the zoning tool's overlay shows it.
        core.generate_every_cell_chunk();
        paint_band(&mut core, scene, order);
        let product = [false, true].map(|paint| cells(&core, scene.band(), paint));
        if scene.gap >= 80.0 {
            for road_z in [0.0, scene.north_z()] {
                let lots = lots_on(&core, scene, road_z);
                assert!(
                    lots.get(&4).is_some_and(|&count| count >= 5),
                    "{scene:?} {order:?}: the street at z {road_z} holds lots {lots:?}"
                );
            }
        }
        products.push((order, product));
    }
    for (order, product) in &products[1..] {
        assert_eq!(
            product[0], products[0].1[0],
            "{scene:?}: {order:?} against one stroke"
        );
    }
    assert_eq!(
        products[1].1[1], products[2].1[1],
        "{scene:?}: the strip orders' paint"
    );
}

#[test]
fn facing_streets_80_m_apart_split_their_land_in_every_paint_order() {
    assert_even_split(Scene {
        gap: 80.0,
        shift: 2.5,
        closed: false,
    });
}

#[test]
fn facing_streets_7_to_11_cells_apart_split_their_land_in_every_paint_order() {
    for gap in [70.0, 90.0, 100.0, 110.0] {
        assert_even_split(Scene {
            gap,
            shift: 2.5,
            closed: false,
        });
    }
}

#[test]
fn a_block_drawn_round_splits_its_land_in_every_paint_order() {
    // Its inner length, 393 m, is no whole number of cells, so its facing curbs' frames are out
    // of step.
    assert_even_split(Scene {
        gap: 80.0,
        shift: 3.0,
        closed: true,
    });
}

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
