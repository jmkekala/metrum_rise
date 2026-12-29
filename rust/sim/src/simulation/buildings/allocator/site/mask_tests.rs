// SPDX-License-Identifier: GPL-3.0-or-later

//! `T1` of the soft yards (`RENDER-108`): the paving the ground shader draws, by its ported
//! arithmetic over the packed tiles, against the exact outline of the bundled packs' yards, at
//! several headings, lattice offsets and levels. A square whose corners do not name the piece a
//! point needs is still drawn wrong: those points are counted, and every wrong point must be one.

use super::model::BuildingSiteSurfaceClient;
use super::outline::{OutlineRing, rounded_outline};
use super::pack_fixtures::{PackSite, TURNS, pack_sites};
use super::query::push_site_parts;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::terrain::graded::mask_fixtures::{
    Slot, cell_hm, corners_name_nearest, every_piece, frame, level_code, paving_mask,
};
use crate::simulation::terrain::graded::{
    Level, SiteBuffer, SiteSource, TILE_M, TileKey, bake_tiles,
};
use glam::DVec2;
use godot::prelude::Vector2;
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::Path;

// How far from a bare edge points are tested, metres: over the whole worn band.
const NEAR_M: f64 = 1.05;
// How far a drawn edge may lie from the exact one, metres.
const RIGHT_M: f64 = 1.0e-3;
const LEVELS: [Level; 3] = [Level::Gl0, Level::Gl1, Level::Gl2];

// One yard with its drawn rings, alone in the world.
struct Yard {
    lot: [Vector2; 4],
    surfaces: Vec<BuildingSiteSurfaceClient>,
    rings: Vec<OutlineRing>,
}

impl SiteSource for Yard {
    fn ready(&self) -> bool {
        true
    }

    fn sites_in_bounds(&self, _: [f64; 4], out: &mut SiteBuffer) {
        push_site_parts((&self.lot, 0.0), &self.surfaces, Some(&self.rings), &Default::default(), out);
    }
}

// A stretch of the outline in `f64`: a straight one from `a` to `b`, or a whole arc.
struct Stretch {
    a: DVec2,
    b: DVec2,
    arc: Option<(DVec2, f64)>,
}

impl Stretch {
    fn distance(&self, p: DVec2) -> f64 {
        if let Some((centre, radius)) = self.arc {
            // In the arc's sector the circle is nearest; the sector is under half a turn.
            let middle = ((self.a + self.b) * 0.5 - centre).normalize();
            let half = middle.dot((self.a - centre).normalize());
            let v = p - centre;
            if v.normalize_or_zero().dot(middle) >= half {
                return (v.length() - radius).abs();
            }
            return p.distance(self.a).min(p.distance(self.b));
        }
        let along = self.b - self.a;
        let t = ((p - self.a).dot(along) / along.length_squared()).clamp(0.0, 1.0);
        p.distance(self.a + along * t)
    }

    // Whether a point within `reach` of the stretch can lie at `p`.
    fn near(&self, p: DVec2, reach: f64) -> bool {
        let bulge = if self.arc.is_some() { self.a.distance(self.b) * 0.5 } else { 0.0 };
        let grown = DVec2::splat(reach + bulge);
        p.cmpge(self.a.min(self.b) - grown).all() && p.cmple(self.a.max(self.b) + grown).all()
    }
}

fn to_f64(p: Vector2) -> DVec2 {
    DVec2::new(f64::from(p.x), f64::from(p.y))
}

// Whether a ring's paving holds `p`: even-odd over its sides, an arc's crossings of the ray
// counted on the circle itself.
fn holds(ring: &OutlineRing, p: DVec2) -> bool {
    let n = ring.points.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (to_f64(ring.points[i]), to_f64(ring.points[(i + 1) % n]));
        if (a.y <= p.y) != (b.y <= p.y) && (b.y > a.y) == ((b - a).perp_dot(p - a) > 0.0) {
            inside = !inside;
        }
    }
    // Then the ground between an arc and its chord changes sides.
    for i in 0..n {
        let (a, b) = (to_f64(ring.points[i]), to_f64(ring.points[(i + 1) % n]));
        if let Some(centre) = ring.centre(i).map(DVec2::from_array) {
            let radius = f64::from(ring.radii[i]);
            let out = (b - a).perp_dot(p - a) * radius.signum() < 0.0;
            if out && p.distance(centre) < radius.abs() {
                inside = radius > 0.0;
            }
        }
    }
    inside
}

// What was found at one level and heading.
#[derive(Clone, Copy, Default)]
struct Found {
    tested: usize,
    wrong: usize,
    // the farthest wrong point from the outline, metres
    worst_m: f64,
    // points on the paving whose drawn distance to the edge is off by over a millimetre
    off: usize,
    // wrong points whose square names their nearest piece: no list would put them right
    named: usize,
}

impl Found {
    fn add(&mut self, other: &Self) {
        self.tested += other.tested;
        self.wrong += other.wrong;
        self.worst_m = self.worst_m.max(other.worst_m);
        self.off += other.off;
        self.named += other.named;
    }
}

// The yard of `site` at heading `turn`, its place moved to `offset` from the corner of four tiles.
fn yard(site: &PackSite, turn: usize, offset: [f32; 2]) -> Option<Yard> {
    let placed = site.placed(turn);
    let rings = placed.with(rounded_outline)?;
    let shift = Vector2::from_array(offset) - PackSite::at(turn, Vector2::ZERO).floor();
    let moved = |ring: &OutlineRing| {
        let mut out = OutlineRing::new(ring.surface);
        for (i, &point) in ring.points.iter().enumerate() {
            out.push_side(point + shift, ring.radii[i], ring.runs(i));
        }
        out
    };
    let mut surfaces = placed.surfaces.clone();
    for point in surfaces.iter_mut().flat_map(|s| &mut s.vertices_world) {
        *point += shift;
    }
    Some(Yard {
        lot: placed.lot.map(|p| p + shift),
        surfaces,
        rings: rings.iter().map(moved).collect(),
    })
}

// Tests the yard's ground on a grid of `step` metres at every level.
fn test_yard(yard: &Yard, terrain: &TerrainSystem, roadbed: &RoadbedSystem, step: f64) -> [Found; 3] {
    let (mut bare, mut hard) = (Vec::new(), Vec::new());
    for ring in &yard.rings {
        let n = ring.points.len();
        for i in 0..n {
            let (a, b) = (to_f64(ring.points[i]), to_f64(ring.points[(i + 1) % n]));
            let arc = ring.centre(i).map(|c| (DVec2::from_array(c), f64::from(ring.radii[i]).abs()));
            let length = ring.side_length(i);
            let at = |s: f64| a + (b - a) * (s / length);
            let mut done = 0.0;
            for &[from, to, ..] in ring.runs(i) {
                if arc.is_some() {
                    bare.push(Stretch { a, b, arc });
                } else {
                    if from - done > RIGHT_M {
                        hard.push(Stretch { a: at(done), b: at(from), arc });
                    }
                    bare.push(Stretch { a: at(from), b: at(to), arc });
                }
                done = to;
            }
            if length - done > RIGHT_M {
                hard.push(Stretch { a: at(done), b, arc });
            }
        }
    }
    let low = bare.iter().fold(DVec2::INFINITY, |low, s| low.min(s.a.min(s.b))) - 2.0;
    let high = bare.iter().fold(DVec2::NEG_INFINITY, |high, s| high.max(s.a.max(s.b))) + 2.0;
    let first = TileKey::at(low.x, low.y);
    let last = TileKey::at(high.x, high.y);
    let tiles: Vec<TileKey> =
        (first.z..=last.z).flat_map(|z| (first.x..=last.x).map(move |x| TileKey { x, z })).collect();
    let cell_m = f64::from(terrain.cell_size_m());
    let slots = LEVELS.map(|level| {
        let mut baked = Vec::new();
        bake_tiles(terrain, roadbed, yard, &tiles, level, &mut baked).expect("the yard bakes");
        baked.iter().map(|payload| Slot::packed(payload, cell_m)).collect::<Vec<_>>()
    });
    let bounds = [low.x, low.y, high.x, high.y];
    let pieces: Vec<_> = tiles.iter().map(|tile| every_piece(yard, bounds, tile.origin())).collect();
    let nearest = |stretches: &[Stretch], p: DVec2| {
        let near = stretches.iter().filter(|s| s.near(p, NEAR_M));
        near.map(|s| s.distance(p)).fold(f64::INFINITY, f64::min)
    };
    let mut found = [Found::default(); 3];
    let [columns, rows] = ((high - low) / step).to_array().map(|n| n as usize);
    for j in 0..rows {
        for i in 0..columns {
            // Off the lattice's own lines.
            let p = low + DVec2::new(i as f64, j as f64) * step + DVec2::new(0.0031, 0.0047);
            let edge_m = nearest(&bare, p);
            if edge_m > NEAR_M {
                continue;
            }
            let inside = yard.rings.iter().any(|ring| holds(ring, p));
            // Beyond a side with a wall or a road past it nothing is drawn as open ground.
            if !inside && nearest(&hard, p) < edge_m {
                continue;
            }
            let tile = TileKey::at(p.x, p.y);
            let slot = tiles.iter().position(|t| *t == tile).expect("a baked tile");
            let local = p - DVec2::from_array(tile.origin());
            debug_assert!(local.cmpge(DVec2::ZERO).all() && local.cmple(DVec2::splat(TILE_M)).all());
            let local = [local.x as f32, local.y as f32];
            for (found, (level, slots)) in found.iter_mut().zip(LEVELS.iter().zip(&slots)) {
                let frame = frame(level_code(*level), cell_hm(terrain));
                let mask = paving_mask(frame, &slots[slot], local);
                found.tested += 1;
                if (mask.class > 0) == inside || edge_m <= RIGHT_M {
                    let off = (f64::from(mask.edge_m) - edge_m).abs() > RIGHT_M;
                    found.off += usize::from(inside && mask.class > 0 && off);
                    continue;
                }
                found.wrong += 1;
                found.worst_m = found.worst_m.max(edge_m);
                if corners_name_nearest(frame, &slots[slot], &pieces[slot], local, 1.0e-3) {
                    found.named += 1;
                }
            }
        }
    }
    found
}

// The yards of `sites` at every heading and `offsets`, on a grid of `step` metres: printed by
// level and heading, and all together.
fn count(sites: &[PackSite], offsets: &[[f32; 2]], step: f64) -> Found {
    let config = WorldConfig::new(640.0, 640.0, 40.0, 10.0);
    let terrain = TerrainSystem::from_world_config(&config);
    let roadbed = RoadbedSystem::new(64.0);
    let cases: Vec<(usize, usize, [f32; 2])> = (0..sites.len())
        .flat_map(|s| (0..TURNS).flat_map(move |t| offsets.iter().map(move |&o| (s, t, o))))
        .collect();
    let results: Vec<_> = cases
        .par_iter()
        .filter_map(|&(s, turn, offset)| {
            let yard = yard(&sites[s], turn, offset)?;
            Some(((s, turn), test_yard(&yard, &terrain, &roadbed, step)))
        })
        .collect();
    let mut all = Found::default();
    let mut lines: BTreeMap<(usize, String), Found> = BTreeMap::new();
    for ((s, turn), found) in &results {
        for (level, found) in found.iter().enumerate() {
            all.add(found);
            lines.entry((level, format!("heading {turn}"))).or_default().add(found);
            lines.entry((level, "all".to_owned())).or_default().add(found);
            if sites[*s].home {
                lines.entry((level, "homes".to_owned())).or_default().add(found);
            }
        }
    }
    for ((level, what), found) in &lines {
        println!(
            "T1 {:?} {what}: {} tested, {} wrong ({:.3} %), worst {:.3} m, {} of them named; \
             edge distance off at {}",
            LEVELS[*level],
            found.tested,
            found.wrong,
            100.0 * found.wrong as f64 / found.tested.max(1) as f64,
            found.worst_m,
            found.named,
            found.off,
        );
    }
    all
}

#[test]
fn the_drawn_paving_is_the_outline_where_a_corner_names_it() {
    let bundled = concat!(env!("CARGO_MANIFEST_DIR"), "/../../godot/bootstrap/mods");
    let mut sites = pack_sites(Path::new(bundled));
    sites.retain(|site| !site.generated);
    let all = count(&sites, &[[0.13, -0.21]], 0.05);
    assert!(all.tested > 100_000, "{} points", all.tested);
    assert_eq!(all.named, 0, "wrong points whose square names their edge");
}

#[test]
#[ignore = "record: PAVING_MODS=<folder of packs> cargo test --lib the_drawn_paving_on_given_packs -- --ignored --nocapture"]
fn the_drawn_paving_on_given_packs() {
    let mods = std::env::var_os("PAVING_MODS").expect("PAVING_MODS names a folder of packs");
    let sites = pack_sites(Path::new(&mods));
    let offsets = [[0.0, 0.0], [0.13, -0.21]];
    for generated in [false, true] {
        println!("generated {generated}");
        let some: Vec<_> = sites.iter().filter(|s| s.generated == generated).cloned().collect();
        let all = count(&some, &offsets, 0.05);
        assert_eq!(all.named, 0, "wrong points whose square names their edge");
    }
}
