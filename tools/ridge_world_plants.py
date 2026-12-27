#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""
The ridge world's hand-placed trees, bushes and boulders, for `author_ridge_world.py`.

The ridge is mesic forest for the game, which grows it spruce-led; the pines that make it look like
a sandy ridge stand here, along its crest and beside the road, and push the game's own trees aside.
The open ground's trees are all here too, as in `lake_world_plants.py`, whose `Planter` and models
this uses. World X is east, Z is south, metres.
"""

from __future__ import annotations

import numpy as np

from lake_world_plants import Planter

PINES = [("pine", 1, 12, 21.5)]
OLD_PINES = [("pine", .94, 15, 21.5), ("birch", .06, 9, 15)]
BIRCHES = [("birch", .8, 11, 20.5), ("rowan", .2, 5, 8)]
MIXED = [("birch", .55, 12, 21), ("spruce", .25, 7, 17), ("aspen", .2, 13, 19)]

# Pine stands along the ridge: (place, line, half-width, stems).
RIDGE = [
    ("west edge", [(-1990, -462), (-1720, -420), (-1540, -300)], 46, 335),
    ("over Arrival", [(-1500, -275), (-1330, -160), (-1180, -30)], 50, 375),
    ("down to West Neck", [(-1130, 10), (-1000, 110), (-850, 255)], 46, 290),
    ("beyond West Neck", [(-500, 530), (-400, 610), (-300, 700)], 44, 245),
    ("over Southfield, west", [(-260, 735), (-120, 840), (30, 930)], 50, 350),
    ("over Southfield, east", [(90, 965), (260, 1075), (420, 1160)], 48, 305),
    ("down to South Neck", [(480, 1185), (680, 1240), (840, 1265)], 38, 245),
    ("Eastplain, south", [(1140, 1060), (1110, 900), (1095, 760)], 46, 275),
    ("Eastplain, north", [(1090, 690), (1090, 520), (1010, 340)], 48, 305),
    ("down to East Neck", [(980, 280), (900, 170), (830, 95)], 42, 190),
    ("beyond East Neck", [(545, -230), (450, -320), (365, -385)], 42, 205),
    ("Hook Head, east", [(320, -410), (175, -490), (100, -590)], 50, 290),
    ("Hook Head, middle", [(65, -650), (-45, -810), (-130, -870)], 50, 305),
    ("Hook Head, west", [(-200, -905), (-345, -1030), (-400, -1110)], 48, 275),
    ("Hook Point", [(-440, -1195), (-580, -1310), (-690, -1380)], 44, 275),
    ("first island", [(-850, -1560), (-935, -1640), (-1010, -1680)], 44, 190),
    ("last island", [(-1165, -1800), (-1240, -1880), (-1290, -1970), (-1310, -2020)], 62, 305),
    ("side ridge", [(-1420, 420), (-1270, 530), (-1130, 640)], 34, 160),
]
# Pines beside the road where it runs through the ridge's forest: (metres along it from, to, stems).
ROADSIDE = [(40, 1050, 230), (1100, 1450, 80), (1850, 2350, 120), (2450, 2700, 50), (3050, 3350, 60),
            (3700, 3850, 20), (4500, 4850, 90), (5300, 5850, 130), (6150, 7000, 210), (7320, 7520, 40),
            (7700, 8060, 90)]
# Groves: (place, line, half-width, stems, [(kind, share, lowest, highest)]).
GROVES = [
    # The necks: a few pines by the water, wide gaps between them.
    ("West Neck, bay side", [(-672, 352), (-650, 366)], 9, 5, PINES),
    ("West Neck, lake side", [(-636, 442), (-600, 474)], 10, 6, PINES),
    ("South Neck", [(966, 1262), (1000, 1246)], 10, 5, PINES),
    ("East Neck", [(716, -76), (742, -48)], 9, 5, PINES),
    ("East Neck, bay side", [(640, -98), (662, -72)], 9, 5, PINES),
    ("first sound", [(-742, -1462), (-760, -1480)], 8, 4, PINES),
    ("second sound", [(-1072, -1730), (-1050, -1722)], 8, 4, PINES),
    # Old pines behind the beaches, with gaps that show the lake.
    ("South Beach, west", [(230, 1700), (262, 1716)], 20, 24, OLD_PINES),
    ("South Beach, east", [(372, 1722), (416, 1758)], 20, 26, OLD_PINES),
    ("Long Beach", [(900, 86), (946, 92), (1010, 98)], 16, 30, OLD_PINES),
    ("Hook Beach, west", [(-470, -930), (-440, -944)], 18, 24, OLD_PINES),
    ("Hook Beach, east", [(-352, -884), (-376, -912)], 14, 16, OLD_PINES),
    ("Hook Beach junipers", [(-470, -900), (-380, -870)], 14, 14, [("juniper", 1, .7, 1.7)]),
    ("South Beach junipers", [(260, 1735), (400, 1765)], 14, 14, [("juniper", 1, .7, 1.7)]),
    ("Long Beach junipers", [(900, 72), (1010, 76)], 10, 12, [("juniper", 1, .7, 1.7)]),
    # The plains: copses at their rims, so the middle stays free to build on.
    ("Arrival, west", [(-1690, 20), (-1676, 70)], 16, 30, MIXED),
    ("Arrival, north", [(-1470, -92), (-1430, -70)], 15, 26, BIRCHES),
    ("Arrival, south", [(-1410, 330), (-1370, 352)], 15, 24, BIRCHES),
    ("Arrival, east", [(-1080, 300), (-1060, 344)], 15, 26, MIXED),
    ("Southfield, west", [(-100, 1260), (-78, 1304)], 16, 28, BIRCHES),
    ("Southfield, south", [(150, 1470), (196, 1486)], 16, 28, MIXED),
    ("Southfield, east", [(560, 1430), (586, 1470)], 16, 26, BIRCHES),
    ("Southfield, by the road", [(214, 1196), (250, 1216)], 11, 15, BIRCHES),
    ("Eastplain, north", [(1200, 246), (1240, 236)], 15, 24, BIRCHES),
    ("Eastplain, east", [(1500, 560), (1510, 610)], 15, 26, MIXED),
    ("Eastplain, south", [(1300, 830), (1350, 846)], 15, 24, MIXED),
    ("Eastplain, by the road", [(1262, 560), (1266, 600)], 10, 13, BIRCHES),
    ("Hook Head, north", [(-120, -1060), (-76, -1086)], 15, 26, BIRCHES),
    ("Hook Head, east", [(420, -680), (446, -640)], 15, 26, MIXED),
    ("Hook Head, by the ridge", [(110, -700), (134, -676)], 11, 15, BIRCHES),
    ("Hook Head, far side", [(236, -880), (270, -850)], 15, 24, BIRCHES),
]
# Trees that stand alone on the plains, or two or three together: (kind, x, z, height).
LONE = [
    ("birch", -1560, 40, 20.5), ("birch", -1552, 48, 17.5), ("pine", -1330, 90, 20.5), ("birch", -1240, 240, 20),
    ("birch", -1450, 220, 19.5), ("aspen", -1380, 10, 19), ("birch", 60, 1330, 20.5), ("birch", 68, 1338, 17),
    ("pine", 330, 1330, 20), ("birch", 430, 1470, 20), ("birch", 180, 1400, 19), ("birch", 1330, 480, 20.5),
    ("birch", 1338, 489, 17), ("pine", 1400, 640, 20), ("aspen", 1400, 420, 19), ("birch", 1360, 740, 20),
    ("birch", 270, -700, 20.5), ("birch", 262, -692, 18), ("pine", 60, -880, 20), ("birch", 350, -590, 19.5),
    ("birch", -20, -960, 20), ("aspen", 160, -800, 19),
]
# Field stones cleared to one spot, with what grew up between them: (x, z, half-width, stones).
CAIRNS = [(-1500, 170, 8, 5), (-1290, 330, 8, 5), (270, 1500, 8, 5), (20, 1260, 8, 5), (1440, 540, 8, 5),
          (1320, 380, 8, 4), (330, -720, 8, 5), (30, -980, 8, 5)]
# Boulders on the islands' and points' stony tips: (x, z, half-width, stones, largest).
SHORE_STONES = [(-215, -1500, 34, 7, 1.6), (236, -1370, 30, 6, 1.5), (900, -455, 28, 6, 1.5), (-890, 785, 28, 6, 1.4),
                (930, 1870, 30, 6, 1.5), (1880, 925, 30, 7, 1.6), (1620, 125, 26, 6, 1.4), (-600, -520, 30, 7, 1.5),
                (-200, -120, 30, 6, 1.5), (430, 540, 34, 6, 1.4)]


class SlopePlanter(Planter):
    """A planter for a road on a hillside, whose cut and fill reach further than Lakeside's,
    and for shores whose waterline runs further from the drawn one."""

    def clear(self, kind, x, z):
        tree = kind not in ("juniper", "boulder")
        return (super().clear(kind, x, z) and np.hypot(*(self.road - (x, z)).T).min() >= 14.2
                and self.rise(x, z, 6.6 if tree else 3.4) <= (2.1 if tree else .85)
                and self.dry(x, z) >= (11 if tree else 5) and max(abs(x), abs(z)) < 2030)

    def pines(self, line, start, end, near, spread, count):
        """Pines on both sides of a line, from `near` metres off it and thinning out over `spread`."""
        line = np.asarray(line, float)
        along = np.r_[0, np.cumsum(np.hypot(*np.diff(line, axis=0).T))]
        placed = tries = 0
        while placed < count and tries < count * 40:
            tries += 1
            s = self.rng.uniform(start, min(end, along[-1]))
            i = int(np.clip(np.searchsorted(along, s), 1, len(line) - 1))
            ahead = (line[i] - line[i - 1]) / (along[i] - along[i - 1])
            across = np.array([-ahead[1], ahead[0]]) * self.rng.choice([-1, 1])
            x, z = line[i - 1] + ahead * (s - along[i - 1]) + across * (near + abs(self.rng.normal(0, spread)))
            if self.clear("pine", x, z):
                self.add("pine", x, z, self.rng.triangular(12, 19, 21.5))
                placed += 1


def plants(dry, rise, rocky, road):
    """Every row of `world_starting_plants`; the arguments are those of `lake_world_plants.plants`."""
    p = SlopePlanter(dry, rise, rocky, np.asarray(road))
    for kind, x, z, height in LONE:
        p.one(kind, x, z, height)
    for _, line, width, count in RIDGE:
        p.pines(line, 0, np.inf, 0, .7 * width, count)
    for start, end, count in ROADSIDE:
        p.pines(p.road, start, end, 14.5, 11, count)
    for _, line, width, count, kinds in GROVES:
        p.grove(line, width, count, kinds)
    for x, z, width, stones in CAIRNS:
        p.grove([(x, z)], width, stones, [("boulder", 1, .5, 1.3)])
        p.grove([(x, z)], width, 3, [("rowan", .5, 4, 7), ("birch", .5, 5, 10)])
        p.grove([(x, z)], width, 3, [("juniper", 1, .7, 1.6)])
    for x, z, width, stones, largest in SHORE_STONES:
        p.grove([(x, z)], width, stones, [("boulder", 1, .6, largest)], gather=.9)
    if p.refused:
        raise SystemExit("no room for: " + "; ".join(p.refused))
    return p.rows
