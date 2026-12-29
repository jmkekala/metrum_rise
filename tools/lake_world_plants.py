"""
The lake world's hand-placed trees, bushes and boulders, for `author_lake_world.py`.

Everything that stands on the world's open ground is in the tables here: the game leaves its own
lone meadow trees out of a world with starting plants (`lay_starting_plants`,
`rust/game/src/nodes/simulation_node/vegetation_api.rs`). World X is east, Z is south, metres.
"""

from __future__ import annotations

import numpy as np

# Models per kind: (species ordinal, mesh variant, height in metres), as `canopy_model` in
# `rust/sim/src/simulation/vegetation/edits.rs` numbers them.
MODELS = {
    "pine": [(0, 0, 21.26), (0, 1, 19.89), (0, 3, 9.55)],
    "spruce": [(0, 2, 21.10), (0, 5, 14.10), (0, 8, 12.60)],
    "birch": [(1, 0, 23.30), (1, 1, 21.35), (1, 3, 18.34)],
    "aspen": [(1, 2, 22.27), (1, 5, 18.35), (1, 8, 19.51)],
    "alder": [(1, 12, 11.17), (1, 13, 9.645), (1, 14, 13.767)],
    "rowan": [(1, 15, 7.92), (1, 16, 10.617), (1, 17, 7.03)],
    "juniper": [(2, 4, 0.97)],
    "boulder": [(3, i, 1.0) for i in range(6)],
    "lupine": [(2, 16, 1.0)],
}
# Keeps the height given here: the renderer adds no spread of its own (`edits::FIXED_LOOK`).
FIXED_LOOK = 0x80

# Groves on grass: (place, line, half-width, stems, [(kind, share, lowest, highest)]).
GROVES = [
    ("town grove, north-west", [(-232, -58), (-196, -88), (-176, -122)], 19, 51,
     [("birch", .78, 13, 21), ("aspen", .22, 14, 19)]),
    ("town grove, north", [(22, -92), (52, -66)], 15, 29, [("birch", 1, 12, 20)]),
    ("town grove by the road", [(-186, 142), (-160, 132)], 9, 14, [("birch", 1, 14, 20)]),
    ("town grove, east slope", [(70, 54), (84, 92)], 9, 15, [("birch", .7, 10, 18), ("rowan", .3, 6, 9)]),
    ("town grove, south slope", [(-112, 226), (-74, 250)], 14, 27, [("aspen", .75, 13, 20), ("birch", .25, 12, 18)]),
    ("copse between the fields", [(-352, -172), (-300, -206), (-262, -204)], 17, 46,
     [("birch", .55, 12, 21), ("spruce", .25, 7, 17), ("aspen", .2, 13, 19)]),
    ("copse by the west field", [(-706, 44), (-664, 6)], 17, 37, [("birch", .8, 11, 20), ("spruce", .2, 6, 15)]),
    ("copse by the road", [(-428, 204), (-402, 214)], 11, 17, [("birch", .8, 13, 20), ("rowan", .2, 5, 8)]),
    ("copse on the east bank", [(196, -218), (240, -184)], 18, 41, [("birch", .6, 12, 20), ("spruce", .4, 7, 18)]),
    ("wood in the west field", [(-532, 14), (-486, 42), (-438, 40)], 19, 58,
     [("birch", .45, 12, 21), ("spruce", .4, 7, 19), ("pine", .15, 15, 21)]),
    # The beach's old pines, two loose groups and a gap between them that shows the lake.
    ("behind the beach, north", [(44, 246), (28, 276), (20, 296)], 13, 19,
     [("pine", .75, 15, 21), ("birch", .25, 9, 15)]),
    ("behind the beach, south", [(24, 392), (44, 428), (66, 462)], 14, 24,
     [("pine", .8, 14, 21), ("birch", .2, 10, 16)]),
    ("beach junipers", [(20, 262), (12, 330), (30, 410)], 14, 19, [("juniper", 1, .7, 1.7)]),
    # The far bank and the clearings.
    ("north bank field", [(-330, -330), (-296, -352)], 14, 22, [("birch", .8, 11, 19), ("rowan", .2, 5, 8)]),
    ("north clearing", [(246, -574), (270, -596)], 13, 20, [("birch", 1, 12, 20)]),
    ("knoll meadow", [(600, -78), (628, -92)], 12, 17, [("birch", .7, 10, 18), ("rowan", .3, 6, 9)]),
    ("south clearing", [(118, 852), (150, 872)], 14, 22, [("birch", .8, 11, 20), ("spruce", .2, 6, 14)]),
    ("west glen", [(-622, -386), (-640, -352)], 13, 20, [("birch", .8, 11, 19), ("spruce", .2, 6, 14)]),
    ("birch hill's foot", [(-470, 418), (-436, 398)], 15, 24, [("birch", 1, 12, 20)]),
    ("south field's edge", [(-330, 640), (-296, 612)], 15, 24, [("birch", .8, 11, 20), ("rowan", .2, 5, 8)]),
    # The pond in the northern forest: open on the south side, alder and birch at its ends.
    ("pond, west end", [(502, -628), (512, -606)], 12, 15, [("alder", .6, 6, 13), ("birch", .4, 9, 17)]),
    ("pond, east end", [(628, -672), (634, -650)], 12, 14, [("alder", .6, 6, 13), ("birch", .4, 9, 17)]),
    ("beyond the south field", [(-420, 700), (-380, 716)], 12, 15, [("aspen", 1, 13, 19)]),
    # The town site's own trees, round its edges: what the first look down at the map shows.
    ("town, above the river", [(-92, -262), (-52, -240)], 15, 24, [("birch", .7, 11, 20), ("aspen", .3, 13, 18)]),
    ("town, west side", [(-300, -20), (-322, 22), (-316, 52)], 15, 32,
     [("birch", .6, 12, 21), ("spruce", .25, 7, 17), ("rowan", .15, 5, 8)]),
    ("town, lake side", [(128, 104), (146, 140)], 12, 18, [("birch", .8, 11, 19), ("rowan", .2, 5, 8)]),
    ("town, before the beach", [(-36, 330), (-10, 366)], 13, 20, [("birch", .6, 11, 19), ("pine", .4, 14, 20)]),
    ("river meadow", [(-262, -470), (-230, -432)], 15, 26, [("birch", .6, 11, 20), ("spruce", .4, 7, 18)]),
    ("far bank, middle", [(96, -470), (142, -452)], 15, 26, [("birch", .65, 11, 20), ("spruce", .35, 7, 18)]),
    ("far bank, north", [(-20, -600), (20, -626), (64, -622)], 16, 32,
     [("birch", .55, 12, 21), ("spruce", .3, 7, 18), ("aspen", .15, 13, 19)]),
    ("west field, north", [(-520, -190), (-482, -160)], 16, 27, [("birch", .7, 11, 20), ("spruce", .3, 7, 17)]),
]

# The river's trees: alder in tight clumps at the water, a birch or two behind, open bank between
# them: (x, z, half-width, stems, share of birch).
RIVER_CLUMPS = [
    (-236, -882, 16, 13, .2), (-186, -806, 14, 10, .2), (-124, -806, 15, 11, .3), (-200, -716, 15, 10, .2),
    (-122, -716, 13, 8, .2), (-238, -622, 16, 14, .2), (-150, -628, 15, 11, .3), (-176, -520, 15, 13, .2),
    (-86, -510, 13, 8, .4), (-92, -424, 14, 11, .3), (-20, -352, 13, 9, .2), (24, -410, 15, 11, .3),
    (82, -322, 12, 7, .3), (-2, -292, 11, 5, .2), (28, -232, 12, 7, .4), (100, -196, 14, 12, .2),
    (72, -132, 13, 8, .2), (152, -128, 15, 13, .2), (118, -76, 11, 5, .5), (206, -90, 14, 10, .3),
    (244, -44, 12, 8, .1), (236, -10, 15, 13, .2), (160, 16, 13, 9, .3), (196, 78, 14, 10, .2),
]

# Trees that stand alone, or two or three together: (kind, x, z, height).
LONE = [
    ("birch", -262, 26, 21), ("birch", -254, 34, 18), ("pine", -132, -196, 20.5), ("birch", -22, 182, 21),
    ("birch", -386, -42, 20), ("birch", -396, -50, 17.5), ("birch", -389, -58, 15), ("pine", -604, 118, 20),
    ("pine", -596, 128, 18), ("birch", -560, 232, 20.5), ("spruce", -150, -306, 18), ("birch", -236, 330, 20),
    ("aspen", -330, 330, 19), ("aspen", -322, 338, 17), ("aspen", -334, 341, 15), ("birch", -20, 612, 20),
    ("birch", 292, -470, 21), ("pine", 318, -250, 20), ("pine", 330, -258, 21), ("birch", -40, -166, 19),
    ("birch", -420, 520, 20), ("birch", 540, 850, 19), ("rowan", -128, 190, 7), ("rowan", 6, 150, 8),
    ("birch", -96, -128, 19), ("birch", -88, -134, 17), ("birch", -4, -30, 20), ("pine", 118, 200, 20),
    ("birch", -212, 190, 19), ("birch", -204, 196, 16.5), ("spruce", -398, -250, 17), ("spruce", -406, -243, 13),
    ("birch", -440, -100, 20), ("birch", 60, -520, 20), ("birch", 180, -400, 19), ("rowan", 172, -394, 7),
    ("birch", -470, -330, 20), ("aspen", 78, 4, 18),
]
# Birches beside the road between the forest and the town site: (x along it, side, distance, height).
ROADSIDE = [
    (-668, 1, 16, 19), (-655, 1, 15, 21), (-638, 1, 17, 18), (-618, 1, 15, 20), (-604, 1, 16, 17),
    (-640, -1, 16, 20), (-622, -1, 15, 18), (-528, -1, 15, 20), (-514, -1, 16, 18.5), (-498, -1, 15, 21),
    (-486, -1, 17, 17), (-340, 1, 15, 20), (-326, 1, 16, 18), (-309, 1, 15, 21), (-318, -1, 16, 19),
]

# Field stones cleared to one spot, with what grew up between them: (x, z, half-width, stones).
CAIRNS = [(-300, 108, 8, 5), (-566, -20, 9, 6), (-196, 356, 8, 5), (-150, -236, 7, 4), (346, -372, 8, 5),
          (-420, 356, 8, 5)]
# Boulders along the lake's rocky points and on the island: (x, z, half-width, stones, largest).
SHORE_STONES = [(400, 498, 34, 7, 1.5), (604, 196, 26, 6, 1.4), (692, 486, 26, 6, 1.5), (212, 520, 24, 5, 1.2),
                (366, 146, 24, 5, 1.3), (500, 330, 34, 9, 1.7)]
# The island's trees, bent by nothing but age: (kind, x, z, height).
ISLAND = [
    ("pine", 486, 322, 17), ("pine", 497, 331, 20), ("pine", 509, 326, 18.5), ("pine", 516, 335, 15),
    ("pine", 482, 326, 12), ("pine", 503, 334, 16.5), ("pine", 490, 327, 14.5), ("pine", 512, 331, 12.5),
    ("birch", 491, 338, 11), ("birch", 522, 328, 10), ("birch", 499, 322, 12.5), ("rowan", 503, 340, 6.5),
]

# Lupines on the road's verges, as they have run wild along Finnish roads: (from x, to x, side, stems).
LUPINES = [(-604, -548, 1, 190), (-536, -470, 1, 170), (-590, -520, -1, 210), (-404, -352, 1, 130),
           (-300, -262, -1, 110)]


class Planter:
    """Places plants with the game's clearances, so none of them is left out there."""

    def __init__(self, dry, rise, rocky, road):
        self.dry, self.rise, self.rocky, self.road = dry, rise, rocky, road
        self.rng = np.random.default_rng(71)
        self.rows, self.trees, self.stones, self.refused = [], [], [], []

    def clear(self, kind, x, z):
        """Whether the game has room: a tree's 6 m footprint (4 m beyond a road's ditch), level and
        off the bare rock."""
        tree = kind not in ("juniper", "boulder")
        room = 6.6 if tree else 3.4
        if self.dry(x, z) < (8.7 if tree else 3.7) or np.hypot(*(self.road - (x, z)).T).min() < (13.9 if tree else 11.4):
            return False
        if (self.rocky(x, z) and kind != "boulder") or self.rise(x, z, room) > (2.8 if tree else 1.1):
            return False
        others, least = (self.stones, 3.05) if kind == "boulder" else (self.trees, 2.9 if tree else 1.2)
        return not others or np.hypot(*(np.array(others) - (x, z)).T).min() >= least

    def add(self, kind, x, z, height):
        models = MODELS[kind]
        if kind == "boulder":
            species, variant, model = models[self.rng.integers(len(models))]
        else:
            # The model nearest in height, with a coin's toss between the two nearest.
            near = sorted(models, key=lambda m: abs(np.log(height / m[2])))[:2]
            pick = near[1] if len(near) > 1 and abs(np.log(height / near[1][2])) < .28 and self.rng.random() < .5 else near[0]
            species, variant, model = pick
        (self.stones if kind == "boulder" else self.trees).append((x, z))
        self.rows.append((round(float(x), 2), round(float(z), 2), round(float(self.rng.uniform(0, 2 * np.pi)), 3),
                          round(float(height / model), 3), species, (variant + 1) | FIXED_LOOK))

    def one(self, kind, x, z, height):
        if not self.clear(kind, x, z):
            self.refused.append(f"{kind} at {x:.0f}, {z:.0f}")
        self.add(kind, x, z, height)

    def grove(self, line, width, count, kinds, gather=.62):
        """Stems gathered toward the line; the tall ones in the middle, the low ones at the edge."""
        line = np.array(line, float)
        steps = np.hypot(*np.diff(line, axis=0).T) if len(line) > 1 else np.zeros(0)
        at = np.r_[0, np.cumsum(steps)]
        shares = np.cumsum([k[1] for k in kinds])
        placed = tries = 0
        while placed < count and tries < count * 60:
            tries += 1
            s = self.rng.uniform(0, at[-1])
            spread = min(abs(self.rng.normal(0, gather)), 1.15)
            a = self.rng.uniform(0, 2 * np.pi)
            x = np.interp(s, at, line[:, 0]) + np.cos(a) * spread * width
            z = np.interp(s, at, line[:, 1]) + np.sin(a) * spread * width
            kind, _, low, high = kinds[int(np.searchsorted(shares, self.rng.random() * shares[-1]))]
            if not self.clear(kind, x, z):
                continue
            t = np.clip(1 - .75 * spread + self.rng.normal(0, .22), 0, 1)
            self.add(kind, x, z, low + (high - low) * t)
            placed += 1

    def verge(self, start, end, side, count):
        """Lupines beside the road in drifts of a few metres, thinning out into the field."""
        line = self.road[(self.road[:, 0] >= start) & (self.road[:, 0] <= end)]
        at = np.r_[0, np.cumsum(np.hypot(*np.diff(line, axis=0).T))]
        hearts = self.rng.uniform(0, at[-1], max(3, count // 32))
        stems = []
        for _ in range(count * 30):
            if len(stems) >= count:
                break
            s = self.rng.choice(hearts) + self.rng.normal(0, 4.5)
            if not 1 < s < at[-1] - 1:
                continue
            here, ahead, behind = (np.array([np.interp(s + d, at, line[:, i]) for i in (0, 1)]) for d in (0, 1, -1))
            along = (ahead - behind) / np.hypot(*(ahead - behind))
            x, z = here + np.array([-along[1], along[0]]) * side * (8.9 + abs(self.rng.normal(0, 1.7)))
            if stems and np.hypot(*(np.array(stems) - (x, z)).T).min() < .56:
                continue
            if self.trees and np.hypot(*(np.array(self.trees) - (x, z)).T).min() < 1.2:
                continue
            stems.append((x, z))
            species, variant, _ = MODELS["lupine"][0]
            self.rows.append((round(float(x), 2), round(float(z), 2), round(float(self.rng.uniform(0, 2 * np.pi)), 3),
                              round(float(self.rng.uniform(.75, 1.2)), 3), species, (variant + 1) | FIXED_LOOK))


def plants(dry, rise, rocky, road):
    """Every row of `world_starting_plants`. `dry` gives a point's distance to water in metres,
    `rise(x, z, reach)` how uneven the ground about it is, `rocky` whether it is bare rock and
    `road` the road's line as points a few metres apart."""
    p = Planter(dry, rise, rocky, np.asarray(road))
    for kind, x, z, height in LONE + ISLAND:
        p.one(kind, x, z, height)
    for x, side, away, height in ROADSIDE:
        i = int(np.argmin(np.abs(p.road[:, 0] - x)))
        along = p.road[min(i + 1, len(p.road) - 1)] - p.road[max(i - 1, 0)]
        across = np.array([-along[1], along[0]]) / np.hypot(*along) * side
        p.one("birch", *(p.road[i] + across * away), height)
    for _, line, width, count, kinds in GROVES:
        p.grove(line, width, count, kinds)
    for x, z, width, count, birch in RIVER_CLUMPS:
        p.grove([(x, z)], width, count, [("alder", 1 - birch, 5.5, 13), ("birch", birch, 9, 17)])
    for x, z, width, stones in CAIRNS:
        p.grove([(x, z)], width, stones, [("boulder", 1, .5, 1.3)])
        p.grove([(x, z)], width, 3, [("rowan", .5, 4, 7), ("birch", .5, 5, 10)])
        p.grove([(x, z)], width, 3, [("juniper", 1, .7, 1.6)])
    for x, z, width, stones, largest in SHORE_STONES:
        p.grove([(x, z)], width, stones, [("boulder", 1, .6, largest)], gather=.9)
    for start, end, side, count in LUPINES:
        p.verge(start, end, side, count)
    if p.refused:
        raise SystemExit("no room for: " + "; ".join(p.refused))
    return p.rows
