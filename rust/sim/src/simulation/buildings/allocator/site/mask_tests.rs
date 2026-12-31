// SPDX-License-Identifier: GPL-3.0-or-later

//! `T1` of the soft yards (`RENDER-108`): the paving the ground shader draws, by its ported
//! arithmetic over the packed tiles, against the exact outline of the bundled packs' yards, at
//! several headings, lattice offsets and levels: no point is drawn as paving where the ground is
//! open, or as open where it is paved, and the worn band's distance is the outline's. And the grass
//! blades' roots by their ported mask and rule: up to a soft edge, none on bare paving.

use super::model::BuildingSiteSurfaceClient;
use super::outline::{OutlineRing, rounded_outline};
use super::pack_fixtures::{PackSite, TURNS, pack_sites};
use super::query::push_site_parts;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::terrain::graded::grass_mask_fixtures::{GrassMask, ragged};
use crate::simulation::terrain::graded::mask_fixtures::{
    Slot, cell_hm, frame, level_code, paving_mask,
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
// How far in from a soft edge the ground reads its distance, metres: the worn band.
const WORN_M: f64 = 1.0;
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
    // the grass fringe's width at the two ends
    soft: [f64; 2],
}

impl Stretch {
    // Whether grass grows in over it.
    fn is_soft(&self) -> bool {
        self.soft[0].max(self.soft[1]) > 1.0e-6
    }

    // The fringe's width beside `p`.
    fn soft_at(&self, p: DVec2) -> f64 {
        let along = self.b - self.a;
        let t = ((p - self.a).dot(along) / along.length_squared()).clamp(0.0, 1.0);
        self.soft[0] + (self.soft[1] - self.soft[0]) * t
    }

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

// Pushes the parts of the straight bare stretch `ends` of ring `index` that have open ground
// beyond them: a stretch may run some centimetres along or under the next surface, where nothing
// ends. Beyond is 0.5 mm out, and 6 mm, further than two sides of a joint lie apart.
fn push_open(
    rings: &[OutlineRing],
    index: usize,
    ends: [DVec2; 2],
    soft: [f64; 2],
    out: &mut Vec<Stretch>,
) {
    let [a, b] = ends;
    let along = (b - a).normalize_or_zero();
    let length = a.distance(b);
    let open = |s: f64| {
        [5.0e-4, 6.0e-3].into_iter().all(|off| {
            let p = a + along * s - along.perp() * off;
            !rings.iter().enumerate().any(|(i, ring)| i != index && holds(ring, p))
        })
    };
    let steps = (length / 0.02).ceil().max(1.0) as usize;
    let middle = |k: usize| length * (k as f64 + 0.5) / steps as f64;
    let mut from = 0.0;
    let mut state = open(middle(0));
    for k in 1..=steps {
        let next = if k < steps { open(middle(k)) } else { !state };
        if next == state {
            continue;
        }
        let mut s = length;
        if k < steps {
            let (mut low, mut high) = (middle(k - 1), middle(k));
            for _ in 0..30 {
                let half = 0.5 * (low + high);
                if open(half) == state { low = half } else { high = half }
            }
            s = low;
        }
        if state && s > from {
            let soft = [from, s].map(|s| soft[0] + (soft[1] - soft[0]) * (s / length));
            out.push(Stretch { a: a + along * from, b: a + along * s, arc: None, soft });
        }
        (from, state) = (s, next);
    }
}

// What was found at one level and heading.
#[derive(Clone, Copy, Default)]
struct Found {
    tested: usize,
    wrong: usize,
    // the farthest wrong point from the outline, metres
    worst_m: f64,
    // points on the paving under a metre from a soft edge whose drawn distance to the nearest
    // edge is off by over a millimetre, and those beside hard edges alone, where nothing reads it
    off: usize,
    off_hard: usize,
}

impl Found {
    fn add(&mut self, other: &Self) {
        self.tested += other.tested;
        self.wrong += other.wrong;
        self.worst_m = self.worst_m.max(other.worst_m);
        self.off += other.off;
        self.off_hard += other.off_hard;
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

// The stretches of the yard's edges with open ground beyond, and the others.
fn stretches(yard: &Yard) -> [Vec<Stretch>; 2] {
    let (mut bare, mut hard) = (Vec::new(), Vec::new());
    for (index, ring) in yard.rings.iter().enumerate() {
        let n = ring.points.len();
        for i in 0..n {
            let (a, b) = (to_f64(ring.points[i]), to_f64(ring.points[(i + 1) % n]));
            let arc = ring.centre(i).map(|c| (DVec2::from_array(c), f64::from(ring.radii[i]).abs()));
            let length = ring.side_length(i);
            let at = |s: f64| a + (b - a) * (s / length);
            let mut done = 0.0;
            for &[from, to, soft_a, soft_b] in ring.runs(i) {
                let soft = [soft_a, soft_b];
                if arc.is_some() {
                    bare.push(Stretch { a, b, arc, soft });
                } else {
                    if from - done > RIGHT_M {
                        hard.push(Stretch { a: at(done), b: at(from), arc, soft: [0.0; 2] });
                    }
                    push_open(&yard.rings, index, [at(from), at(to)], soft, &mut bare);
                }
                done = to;
            }
            if length - done > RIGHT_M {
                hard.push(Stretch { a: at(done), b, arc, soft: [0.0; 2] });
            }
        }
    }
    [bare, hard]
}

// Tests the yard's ground on a grid of `step` metres at every level.
fn test_yard(yard: &Yard, terrain: &TerrainSystem, roadbed: &RoadbedSystem, step: f64) -> [Found; 3] {
    let [bare, hard] = stretches(yard);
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
    let least = |stretches: &mut dyn Iterator<Item = &Stretch>, p: DVec2| {
        let near = stretches.filter(|s| s.near(p, NEAR_M));
        near.map(|s| s.distance(p)).fold(f64::INFINITY, f64::min)
    };
    let nearest = |stretches: &[Stretch], p: DVec2| least(&mut stretches.iter(), p);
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
            let worn = inside
                && edge_m < WORN_M
                && least(&mut bare.iter().filter(|s| s.is_soft()), p) < WORN_M;
            let tile = TileKey::at(p.x, p.y);
            let slot = tiles.iter().position(|t| *t == tile).expect("a baked tile");
            let local = p - DVec2::from_array(tile.origin());
            debug_assert!(local.cmpge(DVec2::ZERO).all() && local.cmple(DVec2::splat(TILE_M)).all());
            let local = [local.x as f32, local.y as f32];
            for (found, (level, slots)) in found.iter_mut().zip(LEVELS.iter().zip(&slots)) {
                let frame = frame(level_code(*level), cell_hm(terrain));
                let mask = paving_mask(frame, &slots[slot], local, false);
                found.tested += 1;
                if (mask.class > 0) == inside || edge_m <= RIGHT_M {
                    let off = inside
                        && mask.class > 0
                        && edge_m < WORN_M
                        && (f64::from(mask.edge_m) - edge_m).abs() > RIGHT_M;
                    found.off += usize::from(off && worn);
                    found.off_hard += usize::from(off && !worn);
                    continue;
                }
                found.wrong += 1;
                found.worst_m = found.worst_m.max(edge_m);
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
            "T1 {:?} {what}: {} tested, {} wrong ({:.3} %), worst {:.3} m; edge \
             distance off at {}, beside hard edges alone at {}",
            LEVELS[*level],
            found.tested,
            found.wrong,
            100.0 * found.wrong as f64 / found.tested.max(1) as f64,
            found.worst_m,
            found.off,
            found.off_hard,
        );
    }
    all
}

// Nothing is drawn wrong, at any level: so the levels agree too.
fn assert_exact(all: &Found) {
    assert_eq!(all.wrong, 0, "points drawn on the wrong side of the outline");
    assert_eq!(all.off, 0, "points whose distance to a soft edge is off");
}

#[test]
fn the_drawn_paving_is_the_outline() {
    let bundled = concat!(env!("CARGO_MANIFEST_DIR"), "/../../godot/bootstrap/mods");
    let mut sites = pack_sites(Path::new(bundled));
    sites.retain(|site| !site.generated);
    let all = count(&sites, &[[0.13, -0.21]], 0.05);
    assert!(all.tested > 100_000, "{} points", all.tested);
    assert_exact(&all);
}

#[test]
#[ignore = "record: PAVING_MODS=<folder of packs> cargo test --lib the_drawn_paving_on_given_packs -- --ignored --nocapture"]
fn the_drawn_paving_on_given_packs() {
    let mods = std::env::var_os("PAVING_MODS").expect("PAVING_MODS names a folder of packs");
    let sites = pack_sites(Path::new(&mods));
    let offsets = [[0.0, 0.0], [0.13, -0.21]];
    let found = [false, true].map(|generated| {
        println!("generated {generated}");
        let some: Vec<_> = sites.iter().filter(|s| s.generated == generated).cloned().collect();
        count(&some, &offsets, 0.05)
    });
    found.iter().for_each(assert_exact);
}

// How far out from a yard its lawn is tested, metres.
const LAWN_M: f64 = 3.0;
// No root stands nearer to a hard edge, metres.
const KERB_M: f64 = 0.07;

// What the blades' roots do round the yards.
#[derive(Clone, Copy, Default)]
struct Roots {
    tested: usize,
    standing: usize,
    // roots on paving no fleck covers, and nearer than 7 cm to a hard bare edge; the farthest in
    on_paving: usize,
    deepest_m: f64,
    at_kerb: usize,
    nearest_kerb_m: f64,
    // over 2 m from the yard: tested, answered otherwise than before, and that on exposed rock,
    // whose wider taps reach paving from there, with how far off it still happens
    away: usize,
    changed: usize,
    rock: usize,
    rock_m: f64,
    // the outermost root across the soft edges and the hard ones, a line every quarter of a metre:
    // lines, lines without a root, and the sums of its distance and of its distance before
    lines: [usize; 2],
    without: [usize; 2],
    now_m: [f64; 2],
    before_m: [f64; 2],
}

impl Roots {
    fn add(&mut self, other: &Self) {
        self.tested += other.tested;
        self.standing += other.standing;
        self.on_paving += other.on_paving;
        self.deepest_m = self.deepest_m.max(other.deepest_m);
        self.at_kerb += other.at_kerb;
        self.nearest_kerb_m = self.nearest_kerb_m.max(other.nearest_kerb_m);
        self.away += other.away;
        self.changed += other.changed;
        self.rock += other.rock;
        self.rock_m = self.rock_m.max(other.rock_m);
        for kind in 0..2 {
            self.lines[kind] += other.lines[kind];
            self.without[kind] += other.without[kind];
            self.now_m[kind] += other.now_m[kind];
            self.before_m[kind] += other.before_m[kind];
        }
    }
}

// Tests the yard's roots at `GL0`, which the terrain draws past the blades' reach, on a grid of
// `step` metres and on the lines out from its bare edges.
fn test_roots(yard: &Yard, terrain: &TerrainSystem, roadbed: &RoadbedSystem, step: f64) -> Roots {
    let [bare, walled] = stretches(yard);
    let low = bare.iter().fold(DVec2::INFINITY, |low, s| low.min(s.a.min(s.b))) - LAWN_M;
    let high = bare.iter().fold(DVec2::NEG_INFINITY, |high, s| high.max(s.a.max(s.b))) + LAWN_M;
    let mut roots = Roots::default();
    if bare.is_empty() {
        return roots;
    }
    // The mask reaches the rock taps and a texel further.
    let [from, to] = [low - 2.5, high + 2.5];
    let (first, last) = (TileKey::at(from.x, from.y), TileKey::at(to.x, to.y));
    let tiles: Vec<TileKey> =
        (first.z..=last.z).flat_map(|z| (first.x..=last.x).map(move |x| TileKey { x, z })).collect();
    let mut baked = Vec::new();
    bake_tiles(terrain, roadbed, yard, &tiles, Level::Gl0, &mut baked).expect("the yard bakes");
    let cell_m = f64::from(terrain.cell_size_m());
    let slots: Vec<Slot> = baked.iter().map(|payload| Slot::packed(payload, cell_m)).collect();
    let area = [from.x, from.y, to.x, to.y];
    let mask = GrassMask::over(area, frame(level_code(Level::Gl0), cell_hm(terrain)), |[x, z]| {
        let tile = TileKey::at(x, z);
        let [ox, oz] = tile.origin();
        let slot = tiles.iter().position(|t| *t == tile).expect("a baked tile");
        (&slots[slot], [(x - ox) as f32, (z - oz) as f32])
    });
    // Each ring with the box about its corners and its arcs' circles, past which it holds nothing.
    let boxed: Vec<_> = (yard.rings.iter())
        .map(|ring| {
            let corners = ring.points.iter().map(|&p| (to_f64(p), 0.0));
            let arcs = (0..ring.points.len()).filter_map(|i| {
                Some((DVec2::from_array(ring.centre(i)?), f64::from(ring.radii[i]).abs()))
            });
            let (low, high) = corners.chain(arcs).fold(
                (DVec2::INFINITY, DVec2::NEG_INFINITY),
                |(low, high), (p, r)| (low.min(p - r), high.max(p + r)),
            );
            (ring, low, high)
        })
        .collect();
    let inside = |p: DVec2| {
        (boxed.iter())
            .any(|&(ring, low, high)| p.cmpge(low).all() && p.cmple(high).all() && holds(ring, p))
    };
    let nearest = |p: DVec2, soft: bool| {
        (bare.iter().filter(|s| s.is_soft() == soft))
            .map(|s| (s.distance(p), s))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    };
    let [columns, rows] = ((high - low) / step).to_array().map(|n| n as usize);
    for j in 0..rows {
        for i in 0..columns {
            let p = low + DVec2::new(i as f64, j as f64) * step + DVec2::new(0.0031, 0.0047);
            let root = mask.root(p.to_array(), false);
            roots.tested += 1;
            roots.standing += usize::from(root.now);
            let (soft, hard) = (nearest(p, true), nearest(p, false));
            let far = |hit: &Option<(f64, &Stretch)>| hit.map_or(f64::INFINITY, |(d, _)| d);
            let edge_m = far(&soft).min(far(&hard));
            let paved = inside(p);
            let yard_m = walled.iter().map(|s| s.distance(p)).fold(edge_m, f64::min);
            if yard_m > 2.0 && !paved {
                roots.away += 1;
                let rock = mask.root(p.to_array(), true);
                roots.changed += usize::from(root.now != root.before);
                if rock.now != rock.before {
                    roots.rock += 1;
                    roots.rock_m = roots.rock_m.max(yard_m);
                }
            }
            if !root.now {
                continue;
            }
            let flecks = soft.map_or(0.0, |(d, s)| {
                s.soft_at(p) * f64::from(ragged(p.to_array().map(|v| v as f32))) - d
            });
            if paved && flecks < 0.0 {
                roots.on_paving += 1;
                roots.deepest_m = roots.deepest_m.max(edge_m);
            }
            let short = KERB_M - far(&hard);
            if short > 0.0 {
                roots.at_kerb += 1;
                roots.nearest_kerb_m = roots.nearest_kerb_m.max(short);
            }
        }
    }
    // Out along each edge's normal, from the flecks' farthest reach on.
    for (index, stretch) in bare.iter().enumerate() {
        let length = stretch.a.distance(stretch.b);
        let kind = usize::from(!stretch.is_soft());
        for k in 0..(length / 0.25) as usize {
            let on = stretch.a + (stretch.b - stretch.a) * ((k as f64 + 0.5) * 0.25 / length);
            let (on, out) = match stretch.arc {
                Some((centre, radius)) => {
                    let spoke = (on - centre).normalize();
                    let on = centre + spoke * radius;
                    (on, if inside(on + spoke * 0.01) { -spoke } else { spoke })
                }
                None => (on, -(stretch.b - stretch.a).normalize().perp()),
            };
            // Open lawn that is this stretch's own as far as the blades stood off before.
            let own = |d: f64| {
                let p = on + out * d;
                !inside(p) && bare.iter().enumerate().all(|(i, s)| i == index || s.distance(p) > d)
            };
            if !(1..=5).all(|k| own(0.25 * f64::from(k))) {
                continue;
            }
            let first = |stands: &dyn Fn(DVec2) -> bool| {
                (-30..=200).map(|k| f64::from(k) * 0.01).find(|&d| stands(on + out * d))
            };
            let now = first(&|p| mask.root(p.to_array(), false).now);
            let before = first(&|p| mask.root(p.to_array(), false).before);
            let (Some(now), Some(before)) = (now, before) else {
                roots.without[kind] += 1;
                continue;
            };
            roots.lines[kind] += 1;
            roots.now_m[kind] += now.abs();
            roots.before_m[kind] += before.abs();
        }
    }
    roots
}

// The roots round the yards of `sites` at every heading and `offsets`, printed: every `of`-th
// yard from `part` on.
fn count_roots(
    sites: &[PackSite],
    offsets: &[[f32; 2]],
    step: f64,
    [part, of]: [usize; 2],
) -> Roots {
    let config = WorldConfig::new(640.0, 640.0, 40.0, 10.0);
    let terrain = TerrainSystem::from_world_config(&config);
    let roadbed = RoadbedSystem::new(64.0);
    let cases: Vec<(usize, usize, [f32; 2])> = (0..sites.len())
        .flat_map(|s| (0..TURNS).flat_map(move |t| offsets.iter().map(move |&o| (s, t, o))))
        .skip(part)
        .step_by(of)
        .collect();
    let results: Vec<_> = cases
        .par_iter()
        .filter_map(|&(s, turn, offset)| {
            let yard = yard(&sites[s], turn, offset)?;
            Some((s, test_roots(&yard, &terrain, &roadbed, step)))
        })
        .collect();
    let mut all = Roots::default();
    let mut lines: BTreeMap<&str, Roots> = BTreeMap::new();
    for (s, roots) in &results {
        all.add(roots);
        lines.entry(&sites[*s].name).or_default().add(roots);
    }
    for (what, r) in lines.iter().map(|(name, r)| (*name, r)).chain([("all", &all)]) {
        let mean = |sum: f64, n: usize| sum / n.max(1) as f64;
        println!(
            "ROOTS {what}: {} tested, {} stand, {} on bare paving (to {:.3} m), {} at a hard edge \
             (short by {:.3} m), {} of {} changed over 2 m away, on rock {} (to {:.2} m); outermost root from a soft edge \
             {:.3} m (before {:.3}, {} lines, {} without), from a hard one {:.3} m ({:.3}, {}, {})",
            r.tested, r.standing, r.on_paving, r.deepest_m, r.at_kerb, r.nearest_kerb_m, r.changed,
            r.away, r.rock, r.rock_m, mean(r.now_m[0], r.lines[0]), mean(r.before_m[0], r.lines[0]), r.lines[0],
            r.without[0], mean(r.now_m[1], r.lines[1]), mean(r.before_m[1], r.lines[1]), r.lines[1],
            r.without[1],
        );
    }
    all
}

fn assert_roots(all: &Roots) {
    assert_eq!(all.on_paving, 0, "roots on bare paving");
    assert_eq!(all.at_kerb, 0, "roots within 7 cm of a hard edge");
    assert_eq!(all.changed, 0, "roots over 2 m from a yard that stand otherwise than before");
    // The rock taps lie 1.87 m off at most and read texels 0.71 m further.
    assert!(all.rock_m < 2.6, "roots on rock changed {:.2} m from a yard", all.rock_m);
    assert!(all.now_m[0] < 0.10 * all.lines[0] as f64, "the outermost roots stand off a soft edge");
}

// Every site at two of its eight headings.
fn assert_grass_stands_up_to_the_yards_edge(headings: usize) {
    let bundled = concat!(env!("CARGO_MANIFEST_DIR"), "/../../godot/bootstrap/mods");
    let mut sites = pack_sites(Path::new(bundled));
    sites.retain(|site| !site.generated);
    let all = count_roots(&sites, &[[0.13, -0.21]], 0.05, [headings, 4]);
    assert!(all.away > 100_000 && all.lines.iter().all(|&n| n > 100), "{:?}", all.lines);
    assert_roots(&all);
}

#[test]
fn the_grass_stands_up_to_the_yards_edge_along_the_axes() {
    assert_grass_stands_up_to_the_yards_edge(0);
}

#[test]
fn the_grass_stands_up_to_the_yards_edge_an_eighth_round() {
    assert_grass_stands_up_to_the_yards_edge(1);
}

#[test]
fn the_grass_stands_up_to_the_yards_edge_a_quarter_round() {
    assert_grass_stands_up_to_the_yards_edge(2);
}

#[test]
fn the_grass_stands_up_to_the_yards_edge_three_eighths_round() {
    assert_grass_stands_up_to_the_yards_edge(3);
}

#[test]
#[ignore = "record: PAVING_MODS=<folder of packs> cargo test --lib the_grass_on_given_packs -- --ignored --nocapture"]
fn the_grass_on_given_packs() {
    let mods = std::env::var_os("PAVING_MODS").expect("PAVING_MODS names a folder of packs");
    let sites = pack_sites(Path::new(&mods));
    assert_roots(&count_roots(&sites, &[[0.13, -0.21]], 0.05, [0, 1]));
}
