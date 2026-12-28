#!/usr/bin/env python3
"""
Write the hand-authored lake world `godot/bootstrap/worlds/<name>.sqlite`.

An invented landscape, no surveyed data: a lake with a sandy beach beside the town site, a river in
from the north and out to the south-east, low forested moraine hills in the north, a granite knoll
in the east, and one main road in from the west. The tables of named places below are the map's
source: change one entry and run the script again. World X is east, Z is south, metres from the
centre. The output is deterministic: the same numpy and scipy give the same bytes.

The trees of the open ground are placed one by one or grove by grove in `lake_world_plants.py`; the
forests are areas here, which the game fills. The file is a `WorldDefinition` of format 9
(`rust/sim/src/simulation/world_definition.rs`), the first with `world_starting_plants`.
Needs numpy and scipy. `--preview FILE.npz` also writes the
grids, for drawing the map outside the game.
"""

from __future__ import annotations

import argparse
import json
import sqlite3
from pathlib import Path

import numpy as np
from scipy import ndimage
from scipy.interpolate import CubicSpline
from scipy.spatial import cKDTree

from lake_world_plants import plants

REPO_ROOT = Path(__file__).resolve().parents[1]
FORMAT_VERSION = 10
SIDE = 2048.0
CELL = 4.0
CHUNK_M = 512.0
N = int(SIDE / CELL) + 1
AXIS = np.linspace(-SIDE / 2, SIDE / 2, N)
X, Z = np.meshgrid(AXIS, AXIS)

# Class ids and flags, `rust/sim/src/simulation/biome.rs`. A painted sample keeps its class in the
# game's own shore band; a beach counts only as painted.
MESIC, HERB, ROCKY, OPEN_MIRE, MEADOW, WATER = 0, 1, 3, 6, 8, 11
PAINTED, ROCK_ADD = 0x40, 0x10
BEACH = 14 | PAINTED

LAKE_LEVEL = 80.0
POND_LEVEL = 85.0

# ---- The map's places. Each table is one kind of shape; every entry names its place. ----
# A line is a list of (x, z); `r` is the half-width around it. A single point is a disc.

TOWN = (-70.0, 60.0)

# 1. Arrival: the two-lane main road from just inside the west edge to the town site. It bends
# with the ground, through forest first and then along the foot of the birch hill's field.
ROAD = [(-1023, 338), (-900, 322), (-770, 268), (-640, 232), (-500, 190), (-370, 128),
        (-230, 88), (-70, 60)]

# Water: river centre lines as (x, z, width), and the lake's shore clockwise from the river mouth.
RIVER_IN = [
    (-150, -1090, 26), (-205, -930, 24), (-150, -780, 26), (-205, -640, 30), (-130, -500, 25),
    (-20, -400, 21), (45, -290, 17), (70, -190, 22), (165, -90, 26), (205, 20, 28), (290, 110, 40),
    (340, 190, 60),
]
RIVER_OUT = [
    (690, 430, 60), (770, 480, 34), (835, 580, 26), (900, 640, 24), (950, 740, 26), (1090, 800, 30),
]
LAKE = [
    (300, 125), (362, 158), (405, 128), (452, 112), (498, 58), (566, 38), (628, 72), (634, 128),
    (604, 168), (612, 214), (668, 236), (742, 228), (806, 270), (822, 336), (784, 392), (716, 424),
    (676, 470), (690, 540), (664, 612), (596, 640), (530, 628), (478, 588), (462, 536), (418, 498),
    (392, 512), (396, 566), (374, 634), (322, 690), (248, 712), (196, 676), (182, 612), (206, 556),
    (212, 506), (174, 462), (118, 416), (84, 340), (92, 268), (136, 222), (196, 206), (240, 158),
]
ISLAND = (500.0, 330.0, 46.0, 27.0)
POND = (560.0, -640.0, 62.0, 38.0)

# 3. The beach: a shallow crescent between the two forested points.
BEACH_CENTRE = (92.0, 332.0)
BEACH_RADIUS = 165.0
# 4. Exposed points whose steeper bank lets the game show its shore rock: (x, z, r).
ROCKY_POINTS = [(400, 500, 60), (606, 190, 48), (690, 480, 40), (212, 512, 36), (372, 150, 40)]

# Ground: (place, x, z, length, width, bearing from north, height).
HILLS = [
    ("north-west hill", -740, -740, 560, 340, 155, 31),
    ("hill over the town", -400, -590, 440, 290, 150, 27),
    ("north hill", 150, -800, 540, 330, 158, 34),
    ("north-east hill", 440, -400, 400, 250, 150, 17),
    ("far north-east hill", 860, -760, 480, 320, 155, 30),
    ("birch hill", -640, 560, 440, 290, 152, 18),
    ("south hill", -250, 860, 360, 230, 150, 14),
    ("south-east hill", 480, 860, 420, 240, 150, 14),
    ("town rise", -120, 20, 620, 480, 100, 3.2),
    ("island", 500, 330, 74, 44, 100, 3.6),
    ("bridge west bank", 2, -300, 90, 64, 160, 1.8),
    ("bridge east bank", 92, -278, 90, 64, 160, 2.2),
]
# 7. The granite knoll, with its lookout top, and a lower shoulder by the lake.
KNOLLS = [("lookout", 800, -130, 420, 310, 160, 38), ("shoulder", 905, 130, 230, 170, 150, 14)]
LOOKOUT = [("lookout top", [(818, -146), (778, -112)], 27),
           ("open rock face towards the lake", [(778, -112), (738, -62)], 15)]
# 8. The ground rises this much over the last stretch to the map's edge, away from road and rivers.
EDGE_RISE, EDGE_WIDTH = 5.0, 170.0

# Forest, spruce-led: (place, line, r).
WOODS = [
    ("north forest", [(-1150, -760), (-600, -780), (0, -800), (600, -760), (1150, -700)], 320),
    ("north-west slope", [(-1100, -480), (-760, -470)], 170),
    ("hill over the town", [(-460, -560), (-330, -470)], 130),
    ("east forest", [(860, -600), (850, -150), (900, 250), (930, 600), (760, 900)], 240),
    ("north-east slope", [(520, -520), (560, -330)], 110),
    ("wood by the river mouth", [(300, 0), (420, 40), (560, -30)], 72),
    ("south forest", [(-1100, 990), (-500, 960), (100, 940), (600, 900), (1150, 960)], 165),
    ("south shore", [(250, 800), (420, 740), (590, 740), (740, 640)], 85),
    ("lake peninsula", [(430, 690), (408, 540)], 60),
    ("beach south point", [(60, 545), (130, 520), (190, 510)], 40),
    ("south-west shore", [(140, 640), (190, 740)], 46),
    ("beach north point", [(186, 176), (226, 176)], 26),
    ("arrival forest", [(-1080, 330), (-900, 322), (-800, 290)], 150),
    ("west edge, north", [(-1060, -330), (-1050, -40)], 90),
    ("west edge, south", [(-1060, 520), (-1040, 860)], 100),
    ("wood in the north field", [(-560, -120), (-470, -80)], 34),
    ("wood in the south field", [(-250, 430), (-120, 470), (-60, 540)], 48),
]
# Birch, aspen and grey alder in stands large enough for a forest floor.
LEAFY = [
    ("birch hill", [(-690, 640), (-590, 470)], 100),
    ("birch hill's foot by the road", [(-640, 340), (-560, 330)], 34),
    ("south field", [(-300, 830), (-210, 740)], 62),
]
# Open ground cut out of the forest: clearings, and the links between them.
OPEN = [
    ("north clearing", [(265, -560)], 100),
    ("river clearing", [(-30, -600)], 80),
    ("link between the clearings", [(-30, -590), (110, -545), (265, -555)], 34),
    ("link to the east field", [(265, -540), (300, -420), (290, -300)], 46),
    ("path to the pond", [(320, -590), (440, -620), (520, -650)], 17),
    ("west glen", [(-600, -420), (-640, -300)], 78),
    ("south clearing", [(130, 860)], 92),
    ("south clearing's link", [(130, 830), (40, 720), (-20, 650)], 42),
    ("south-east clearing", [(570, 855)], 74),
    ("knoll meadow", [(612, -70)], 70),
    ("open river bend", [(-100, -455), (-50, -430)], 48),
    ("view down the road to the lake", [(-640, 262), (-400, 230), (-100, 250), (80, 330)], 72),
    ("town site", [(-190, 40), (20, 40)], 130),
    ("bridge approaches", [(-40, -300), (130, -280)], 34),
]
ROAD_STRIP = 13.0


def smooth(a, b, v):
    t = np.clip((v - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def soft_min(a, b, k):
    t = np.clip(.5 + .5 * (b - a) / k, 0, 1)
    return b + (a - b) * t - k * t * (1 - t)


def noise(seed, wave):
    """Smooth noise of unit deviation with features about `wave` metres across."""
    pad = int(3 * wave / CELL)
    raw = np.random.default_rng(seed).normal(size=(N + 2 * pad, N + 2 * pad))
    raw = ndimage.gaussian_filter(raw, wave / CELL / 3)[pad:-pad, pad:-pad]
    return raw / raw.std()


def spline(points, step=2.0, closed=False):
    p = np.array(points, float)
    if closed:
        p = np.vstack([p, p[:1]])
    s = np.r_[0, np.cumsum(np.hypot(*np.diff(p[:, :2], axis=0).T))]
    t = np.arange(0, s[-1] + (0 if closed else step / 2), step)
    line = CubicSpline(s, p[:, :2], bc_type="periodic" if closed else "natural")(t)
    return np.c_[line, np.interp(t, s, p[:, 2])] if p.shape[1] > 2 else line


def nearest(line):
    d, i = cKDTree(line[:, :2]).query(np.c_[X.ravel(), Z.ravel()])
    return d.reshape(X.shape), i.reshape(X.shape)


def stream(points):
    """Signed distance to a river's bank, negative in the water."""
    line = spline(points)
    d, i = nearest(line)
    return d - line[i, 2] / 2


def outline(points):
    """Signed distance to a closed shore, negative inside."""
    line = spline(points, closed=True)
    d, _ = nearest(line)
    inside = np.zeros(X.shape, bool)
    for (x0, z0), (x1, z1) in zip(line, np.roll(line, -1, axis=0)):
        if z0 == z1:
            continue
        rows = (Z > min(z0, z1)) & (Z <= max(z0, z1))
        inside ^= rows & (X < x0 + (Z - z0) * (x1 - x0) / (z1 - z0))
    return np.where(inside, -d, d)


def blob(cx, cz, rx, rz, seed, wobble):
    """Signed distance, near enough, to a wobbly ellipse."""
    r = np.hypot((X - cx) / rx, (Z - cz) / rz)
    return (r - 1) * min(rx, rz) + wobble * noise(seed, 60)


def hill(cx, cz, length, width, bearing, height=1.0):
    a = np.radians(bearing)
    along = (X - cx) * np.sin(a) - (Z - cz) * np.cos(a)
    across = (X - cx) * np.cos(a) + (Z - cz) * np.sin(a)
    return height * np.exp(-1.4 * ((along / (length / 2)) ** 2 + (across / (width / 2)) ** 2))


def hills(shapes):
    return sum(hill(*shape[1:]) for shape in shapes)


def cover(shapes):
    """The strongest of the hills at each sample, 1 at a top."""
    return np.max([hill(*shape[1:6]) for shape in shapes], axis=0)


def reach(places, wander):
    """How far inside the nearest of the places each sample lies, in metres; negative outside.
    Edges follow `wander`, a small place's less, so a grove stays where the table puts it."""
    best = np.full(X.shape, -1e9)
    for _, line, r in places:
        points = np.array(line, float) if len(line) == 1 else spline(line, step=4.0)
        d, _ = nearest(points)
        best = np.maximum(best, r - d + min(1, r / 90) * wander)
    return best


def build():
    # Water: one lake level throughout, and a pond of its own level in the north-east woods.
    ripple = 4.5 * noise(1, 90) + 1.6 * noise(2, 38)
    island = blob(*ISLAND, 3, 4)
    beach = smooth(BEACH_RADIUS, BEACH_RADIUS - 85, np.hypot(X - BEACH_CENTRE[0], Z - BEACH_CENTRE[1]))
    lake = outline(LAKE)
    ripple *= (1 - .8 * beach) * (1 - .6 * smooth(0, 60, lake))     # rivers keep their width
    shore = soft_min(soft_min(stream(RIVER_IN), lake, 14), stream(RIVER_OUT), 14)
    shore = np.maximum(shore + ripple, -island)
    pond = blob(*POND, 4, 9)

    # Dry land, before its banks: rising softly from the water, then the hills.
    dw = np.maximum(shore, 0)
    road_d, _ = nearest(spline(ROAD))
    town_d = np.hypot((X - TOWN[0]) / 1.15, Z - TOWN[1])
    calm = smooth(330, 180, town_d)
    land = LAKE_LEVEL + 1.7 + 5.5 * (1 - np.exp(-dw / 260))
    land += (1 - calm) * (1.0 * noise(5, 300) * smooth(30, 160, dw) + .16 * noise(6, 80) * smooth(15, 70, dw))
    knoll = cover(KNOLLS)
    land += hills(HILLS) + hills(KNOLLS)
    land += .55 * noise(7, 90) * smooth(.3, .7, cover(HILLS[:5]))
    land += (1.5 * noise(8, 60) + .4 * noise(9, 28)) * smooth(.35, .75, knoll)
    edge = SIDE / 2 - np.maximum(np.abs(X), np.abs(Z))
    land += EDGE_RISE * smooth(EDGE_WIDTH, 0, edge) * smooth(30, 150, road_d) * smooth(30, 150, dw)
    hollow = smooth(190, 60, pond)
    land = land * (1 - hollow) + (POND_LEVEL + 1.3 + .02 * np.maximum(pond, 0)) * hollow
    land = np.maximum(land, LAKE_LEVEL + 1.5)

    # Banks meet the water at its level, so the shore follows the outline and not the grid.
    point = np.max([smooth(r, .4 * r, np.hypot(X - x, Z - z)) for x, z, r in ROCKY_POINTS], axis=0)
    point = np.maximum(point, smooth(8, -4, island))
    h = LAKE_LEVEL + soft_min((.13 - .09 * beach + .17 * point) * dw, land - LAKE_LEVEL + 1.2 * point, 1.2)
    pond_bank = POND_LEVEL + soft_min(.10 * np.maximum(pond, 0), land - POND_LEVEL + 9 * smooth(60, 200, pond), 1.0)
    h = np.where(pond > 0, np.minimum(h, pond_bank), h)
    deep = 5.0
    bed = LAKE_LEVEL - deep * (1 - np.exp(np.minimum(shore, 0) * (.17 - .135 * beach + .12 * point) / deep))
    h = np.where(shore <= 0, bed, h)
    h = np.where(pond <= 0, POND_LEVEL - 2.5 * (1 - np.exp(pond * .14 / 2.5)), h).astype(np.float32)

    # Ground cover: the places' edges wander at three scales, the small groves' hardly at all.
    fine = 9 * noise(12, 46)
    wander = 30 * noise(10, 260) + 18 * noise(11, 120) + fine
    woods = reach(WOODS, wander)
    leafy = reach(LEAFY, wander)
    opened = np.maximum(reach(OPEN, .6 * wander), ROAD_STRIP + 5 * noise(17, 60) - road_d)
    woods = np.minimum(woods, -opened)
    leafy = np.minimum(leafy, road_d - ROAD_STRIP)

    biome = np.full(X.shape, MEADOW, np.uint8)
    forest = woods > 0
    biome[forest] = MESIC
    # Birch and alder also in stretches of the forest edge and along the lake's shore.
    broad = ((woods < 38) & (noise(18, 170) > .3)) | ((shore < 45) & (noise(19, 150) > -.35))
    biome[forest & broad] = HERB
    biome[leafy > 0] = HERB
    biome[knoll + .11 * noise(22, 65) > .52] = ROCKY
    biome[reach(LOOKOUT, 26 * noise(25, 44)) > 0] = MEADOW | ROCK_ADD
    biome[(island < 0) & (shore > 0)] = ROCKY | PAINTED
    biome[island + 5 * noise(9, 91) < -9] = MESIC | PAINTED  # soil on its back, for its pines
    biome[(point > .45) & (shore > 0) & (shore < 26) & forest] = ROCKY | PAINTED
    mire = (pond < 34 + 13 * noise(23, 70)) & (pond > 0)
    biome[mire] = OPEN_MIRE
    sand = (shore > 0) & (shore < 25 + 4 * noise(24, 70)) & (beach > .35)
    biome[sand] = BEACH
    biome[(shore <= 0) | (pond <= 0)] = WATER

    fills, open_fills = [], []
    depth = np.zeros(X.shape, np.float32)
    for x, z, level in ((400.0, 400.0, LAKE_LEVEL), (POND[0], POND[1], POND_LEVEL)):
        labels, _ = ndimage.label(h <= level)
        wet = labels == labels[int((z + SIDE / 2) / CELL), int((x + SIDE / 2) / CELL)]
        depth = np.maximum(depth, np.where(wet, level - h, 0))
        at_edge = wet[0].any() or wet[-1].any() or wet[:, 0].any() or wet[:, -1].any()
        (open_fills if at_edge else fills).append((x, z, level))
    return dict(height=h, biome=biome, shore=shore, pond=pond, depth=depth, fills=fills, open_fills=open_fills)


def road_points():
    """The road as the road tool would draw it: a point every 20 m or so."""
    line = spline(ROAD, step=20.0)
    line[-1] = ROAD[-1]
    return [(round(float(x), 2), round(float(z), 2)) for x, z in line]


def ground_tests(world):
    """What a `Planter` asks of a square world's ground: `dry`, `rise` and `rocky`."""
    side = (len(world["height"]) - 1) * CELL
    # Metres to the nearest wet sample, less the sample the water's edge may lie beyond it.
    shore = (ndimage.distance_transform_edt(world["biome"] != WATER) - 1) * CELL

    def dry(x, z):
        return ndimage.map_coordinates(shore, [[(z + side / 2) / CELL], [(x + side / 2) / CELL]], order=1)[0]

    def rise(x, z, reach):
        """The most the ground differs from the point's own height within `reach`."""
        near = np.arange(-reach, reach + .1, reach / 3)
        row = (z + side / 2 + near[:, None] + 0 * near) / CELL
        col = (x + side / 2 + near + 0 * near[:, None]) / CELL
        heights = ndimage.map_coordinates(world["height"], [row, col], order=1)
        return np.abs(heights - heights[3, 3]).max()

    def rocky(x, z):
        return world["biome"][round((z + side / 2) / CELL), round((x + side / 2) / CELL)] & 0x0f == ROCKY

    return dry, rise, rocky


def report(world):
    h, wet = world["height"], (world["shore"] <= 0) | (world["pond"] <= 0)
    flooded = world["depth"] > 0
    gz, gx = np.gradient(np.maximum(h, np.where(world["shore"] <= 0, LAKE_LEVEL, 0)), CELL)
    slope = np.hypot(gx, gz) * 100
    dry = ~wet
    road = np.array(road_points())
    at = [(road[:, 1] + SIDE / 2) / CELL, (road[:, 0] + SIDE / 2) / CELL]
    profile = ndimage.map_coordinates(h, at, order=1)
    run = np.hypot(*np.diff(road, axis=0).T)
    town = (np.hypot(X - TOWN[0], Z - TOWN[1]) < 200) & dry
    forest = np.isin(world["biome"] & 0x0f, [MESIC, HERB, ROCKY])
    return {
        "under_3_pct": round(float((slope[dry] < 3).mean() * 100)),
        "under_8_pct": round(float((slope[dry] < 8).mean() * 100)),
        "steepest_pct": round(float(slope[dry].max())),
        "town_98th_pct": round(float(np.percentile(slope[town], 98)), 1),
        "land_m": [round(float(h[dry].min()), 2), round(float(h.max()), 1)],
        "water_pct": round(float(wet.mean() * 100), 1),
        "forest_pct": round(float(forest.mean() * 100)),
        "beach_ha": round(float((world["biome"] == BEACH).sum() * CELL ** 2 / 1e4), 2),
        "flood_differs": int((flooded != wet).sum()),
        "road_grade_pct": round(float((np.abs(np.diff(profile)) / run).max() * 100), 1),
        "road_m": round(float(run.sum())),
        "fills": [world["fills"], world["open_fills"]],
    }


SCHEMA = """
CREATE TABLE world_definition_meta(
    format_version INTEGER NOT NULL, name TEXT NOT NULL, width_m REAL NOT NULL,
    height_m REAL NOT NULL, terrain_cell_m REAL NOT NULL, terrain_chunk_m REAL NOT NULL,
    terrain_base_elevation_m REAL NOT NULL, env_cell_m REAL NOT NULL, zone_cell_m REAL NOT NULL
);
CREATE TABLE world_terrain_chunks(
    chunk_x INTEGER NOT NULL, chunk_z INTEGER NOT NULL, width_samples INTEGER NOT NULL,
    height_samples INTEGER NOT NULL, source_height_blob_f32_le BLOB NOT NULL,
    PRIMARY KEY(chunk_x, chunk_z)
);
CREATE TABLE world_lake_fills(
    world_x REAL NOT NULL, world_z REAL NOT NULL, surface_elevation_m REAL NOT NULL
);
CREATE TABLE world_open_water_fills(
    world_x REAL NOT NULL, world_z REAL NOT NULL, surface_elevation_m REAL NOT NULL
);
CREATE TABLE world_resource_deposit_chunks(
    resource_id TEXT NOT NULL, chunk_x INTEGER NOT NULL, chunk_z INTEGER NOT NULL,
    width_samples INTEGER NOT NULL, height_samples INTEGER NOT NULL,
    richness_blob_u16_le BLOB NOT NULL, PRIMARY KEY(resource_id, chunk_x, chunk_z)
);
CREATE TABLE world_biome_chunks(
    chunk_x INTEGER NOT NULL, chunk_z INTEGER NOT NULL, width_samples INTEGER NOT NULL,
    height_samples INTEGER NOT NULL, class_blob_u8 BLOB NOT NULL, PRIMARY KEY(chunk_x, chunk_z)
);
CREATE TABLE world_starting_roads(
    road INTEGER NOT NULL, point INTEGER NOT NULL, world_x REAL NOT NULL, world_z REAL NOT NULL,
    fwd_lanes INTEGER NOT NULL, bkw_lanes INTEGER NOT NULL, road_type TEXT NOT NULL,
    PRIMARY KEY(road, point)
);
CREATE TABLE world_starting_plants(
    world_x REAL NOT NULL, world_z REAL NOT NULL, yaw REAL NOT NULL, scale REAL NOT NULL,
    species INTEGER NOT NULL, variant INTEGER NOT NULL
);
"""


def write(path, world, road, plant_rows):
    """The world file: a square world's grids and fills, its starting road, a Country Road, and its
    plants' rows."""
    count = len(world["height"])
    side = (count - 1) * CELL
    path.unlink(missing_ok=True)
    db = sqlite3.connect(path)
    db.executescript(SCHEMA)
    db.execute("INSERT INTO world_definition_meta VALUES (?,?,?,?,?,?,?,?,?)",
               (FORMAT_VERSION, path.stem, side, side, CELL, CHUNK_M, LAKE_LEVEL, 40.0, 10.0))
    span = int(CHUNK_M / CELL)
    for table, grid, kind in (("world_terrain_chunks", world["height"], "<f4"),
                              ("world_biome_chunks", world["biome"], "u1")):
        for z in range(0, count, span):
            for x in range(0, count, span):
                part = grid[z:z + span, x:x + span]
                db.execute(f"INSERT INTO {table} VALUES (?,?,?,?,?)",
                           (x // span, z // span, part.shape[1], part.shape[0], part.astype(kind).tobytes()))
    db.executemany("INSERT INTO world_lake_fills VALUES (?,?,?)", world["fills"])
    db.executemany("INSERT INTO world_open_water_fills VALUES (?,?,?)", world["open_fills"])
    db.executemany("INSERT INTO world_starting_roads VALUES (0,?,?,?,1,1,?)",
                   [(i, x, z, "builtin:country") for i, (x, z) in enumerate(road)])
    db.executemany("INSERT INTO world_starting_plants VALUES (?,?,?,?,?,?)", plant_rows)
    db.commit()
    db.execute("VACUUM")
    db.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--output", type=Path, help="world file; its name is the New Game entry")
    parser.add_argument("--preview", type=Path, help="also write the grids as .npz")
    args = parser.parse_args()
    world = build()
    stats = report(world)
    print(json.dumps(stats))
    if stats["flood_differs"]:
        raise SystemExit("the game would flood other ground than the drawn water")
    if args.output:
        write(args.output, world, road_points(), plants(*ground_tests(world), spline(ROAD)))
    if args.preview:
        np.savez_compressed(args.preview, height=world["height"], biome=world["biome"],
                            shore=np.minimum(world["shore"], world["pond"]),
                            level=np.where(world["pond"] < 100, POND_LEVEL, LAKE_LEVEL), road=np.array(road_points()))


if __name__ == "__main__":
    main()
