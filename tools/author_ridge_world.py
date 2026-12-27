#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""
Write the hand-authored ridge world `godot/bootstrap/worlds/ridge.sqlite`, 4,096 m square.

An invented landscape, no surveyed data: a sandy ridge the ice left in a great lake. It comes in
from the west edge, swings round a long bay like a hook and leaves over a chain of low islands at
the north edge. One main road follows it from edge to edge, through four open plains and over the
narrow necks between them. The tables of named places are the map's source: change one entry and
run the script again. World X is east, Z is south, metres from the centre; heights are over the
lake. The output is deterministic: the same numpy and scipy give the same bytes.

The trees placed by hand are in `ridge_world_plants.py`; the forests are areas here, which the game
fills. The file's format, its classes and the smaller helpers are `author_lake_world.py`'s.
Needs numpy and scipy. `--preview FILE.npz` also writes the grids, for drawing the map.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

import numpy as np
from scipy import ndimage
from scipy.interpolate import CubicSpline
from scipy.spatial import cKDTree

from author_lake_world import (BEACH, CELL, HERB, LAKE_LEVEL, MEADOW, MESIC, PAINTED, ROCKY, WATER,
                               ground_tests, smooth, soft_min, write)
from ridge_world_plants import plants

SIDE = 4096.0
N = int(SIDE / CELL) + 1
AXIS = np.linspace(-SIDE / 2, SIDE / 2, N)
X, Z = np.meshgrid(AXIS, AXIS)
SEED = 2300
ICE = 135.0     # the bearing the ice moved along: ridges, islands and points are long that way

# ---- The map's places. ----
# The main road, from just inside the west edge to just inside the north edge.
ROAD = [(-2046, -420), (-1700, -380), (-1350, -150), (-1000, 170), (-640, 400), (-330, 720),
        (20, 1010), (420, 1240), (850, 1290), (1180, 1040), (1230, 640), (1010, 280), (720, -30),
        (575, -235), (395, -345), (225, -455), (120, -615), (15, -765), (-150, -855), (-290, -985),
        (-385, -1150), (-540, -1270), (-700, -1375), (-800, -1510), (-930, -1625), (-1090, -1715),
        (-1195, -1830), (-1262, -1950), (-1300, -2046)]

# Land: (place, line of (x, z, half-width)), softly joined.
LAND = [
    ("west shore", [(-2250, -250, 420), (-1950, -330, 220), (-1700, -300, 200)]),
    ("Arrival", [(-1560, 0, 330), (-1180, 300, 350)]),
    ("west ridge", [(-1000, 200, 170), (-810, 310, 60), (-650, 395, 34), (-520, 510, 60), (-330, 740, 180),
                    (-60, 980, 150)]),
    ("Southfield", [(-160, 1050, 260), (260, 1390, 390), (640, 1500, 300)]),
    ("South Neck", [(700, 1330, 130), (850, 1290, 70), (1010, 1210, 36), (1130, 1090, 60)]),
    ("Eastplain", [(1190, 960, 170), (1360, 640, 390), (1190, 330, 310)]),
    ("east ridge", [(960, 230, 150), (820, 80, 50), (700, -55, 34), (580, -190, 60), (420, -370, 180)]),
    ("Hook Head", [(440, -560, 300), (110, -880, 390), (-240, -1080, 280)]),
    ("Hook Point", [(-420, -1150, 190), (-600, -1310, 110), (-700, -1375, 58)]),
    ("far east shore", [(2250, -1700, 520), (2200, -1000, 330)]),
    ("far south shore", [(-2200, 1750, 560), (-1700, 2200, 400)]),
]
# The islands the road goes on over to the north edge: (x, z, half-width) along the ridge's line,
# wide where an island was and narrow where a sound between two of them filled with sand.
CHAIN = [(-700, -1375, 66), (-765, -1455, 34), (-830, -1540, 62), (-915, -1615, 92), (-1010, -1670, 60),
         (-1085, -1712, 31), (-1150, -1775, 66), (-1215, -1860, 118), (-1262, -1950, 122), (-1310, -2060, 175)]
# Points run out from the shores and coves cut into them: (line of (x, z, half-width)).
POINTS = [
    [(-120, -1370, 80), (-215, -1490, 54), (-262, -1552, 34)], [(330, -1230, 80), (250, -1350, 50), (212, -1402, 30)],
    [(700, -640, 80), (840, -510, 54), (905, -448, 34)], [(760, -900, 60), (690, -1010, 40), (655, -1062, 26)],
    [(-1010, 640, 80), (-905, 760, 52), (-868, 806, 32)], [(-1120, -190, 60), (-1220, -315, 40), (-1262, -372, 26)],
    [(-260, 1160, 60), (-380, 1095, 40), (-430, 1062, 24)], [(760, 1700, 90), (880, 1815, 60), (940, 1880, 38)],
    [(1700, 760, 100), (1820, 870, 70), (1885, 935, 42)], [(1500, 260, 80), (1590, 160, 60), (1625, 118, 40)],
    [(120, -390, 60), (215, -270, 40), (255, -218, 24)], [(-1700, 380, 90), (-1770, 470, 60), (-1800, 520, 40)],
    [(1330, 1040, 80), (1420, 1150, 56), (1455, 1200, 36)], [(-160, 660, 60), (-70, 760, 40), (-25, 805, 24)],
]
COVES = [
    [(-1760, 640, 90), (-1540, 480, 45)], [(140, 860, 75), (240, 1040, 40)], [(1950, 250, 80), (1740, 330, 45)],
    [(520, -1350, 90), (400, -1200, 45)], [(20, -1580, 85), (110, -1400, 50), (170, -1290, 24)],
    [(1010, -830, 80), (850, -770, 48), (730, -770, 24)], [(-1240, 850, 70), (-1170, 700, 44), (-1130, 620, 22)],
    [(-760, -120, 70), (-880, 0, 40), (-950, 60, 20)], [(-520, 960, 60), (-390, 880, 34), (-320, 860, 18)],
    [(1120, 1640, 80), (960, 1580, 46), (850, 1560, 22)], [(2010, 660, 70), (1850, 580, 42), (1760, 550, 20)],
    [(1600, 1270, 70), (1530, 1110, 42), (1500, 1010, 20)], [(-230, -590, 60), (-120, -560, 32), (-70, -580, 16)],
    [(-1990, 260, 60), (-1880, 160, 34)], [(-330, 1420, 60), (-220, 1500, 40), (-130, 1520, 20)],
    [(740, 480, 60), (850, 455, 44), (890, 450, 36)], [(320, 1850, 40), (190, 1690, 26)],
]
# The ridge's crest: (place, line of (x, z, height over the ground, half-width)). It dips over Hook
# Head so that a street can leave the road for the plain there.
RIDGES = [
    ("west ridge", [(-2150, -500, 12, 90), (-1720, -420, 14, 85), (-1330, -160, 18, 90), (-1000, 110, 16, 85),
                    (-810, 305, 7, 55), (-650, 395, 2.5, 40), (-520, 510, 5, 50), (-300, 700, 16, 85),
                    (30, 930, 17, 85), (420, 1160, 14, 85), (840, 1270, 9, 60), (1010, 1210, 2.5, 40),
                    (1130, 1090, 5, 50)]),
    ("east ridge", [(1110, 900, 12, 80), (1090, 520, 18, 90), (930, 210, 14, 80), (820, 80, 5, 50),
                    (700, -55, 2.5, 40), (560, -215, 6, 50), (365, -385, 15, 80), (185, -475, 18, 85),
                    (110, -580, 9, 70), (65, -650, 7, 60), (20, -725, 9, 70), (-60, -825, 19, 90), (-200, -905, 17, 90), (-345, -1030, 16, 85),
                    (-440, -1195, 14, 80), (-580, -1310, 9, 65), (-700, -1385, 5, 50)]),
    ("north chain", [(-700, -1385, 5, 50), (-765, -1455, 2.4, 36), (-835, -1550, 5, 46), (-935, -1645, 8, 56),
                     (-1020, -1690, 4, 45), (-1085, -1712, 2.4, 36), (-1165, -1795, 6, 50), (-1240, -1880, 10, 62),
                     (-1300, -1980, 10, 66), (-1340, -2090, 11, 70)]),
    ("side ridge", [(-1420, 420, 7, 60), (-1130, 640, 8, 60)]),
]
# (place, x, z, length, width, bearing from north, height).
HILLS = [("Lookout Hill", 1650, 800, 380, 240, 135, 13), ("south rise", 520, 1620, 380, 220, 135, 7),
         ("far shore", 2050, -1500, 900, 420, 135, 18), ("far shore", -1950, 1900, 900, 420, 135, 16)]
ISLANDS = [
    ("Bay Island", 90, 190, 680, 270, 131, 13), ("Bay Island's tail", 450, 560, 220, 80, 140, 4),
    ("skerry", 590, 690, 80, 44, 135, 2), ("Long Skerry", -470, -380, 460, 100, 139, 6),
    ("skerry", -770, -640, 110, 50, 130, 3), ("skerry", -250, -130, 90, 44, 120, 2),
    ("Mouth Island", -1420, -1080, 330, 150, 142, 7), ("skerry", -1200, -900, 100, 46, 135, 3),
    ("skerry", -1680, -1420, 230, 90, 138, 4), ("skerry", -1800, -1560, 90, 44, 130, 2),
    ("North Island", 990, -1040, 700, 310, 129, 13), ("skerry", 1290, -560, 260, 90, 140, 5),
    ("skerry", 1450, -430, 80, 44, 135, 2), ("skerry", 430, -1620, 330, 110, 135, 6),
    ("skerry", 220, -1800, 100, 50, 120, 3), ("skerry", 1700, -190, 190, 80, 140, 4),
    ("skerry", -640, -1790, 240, 90, 137, 5), ("skerry", -790, -1930, 90, 46, 130, 2),
    ("South Island", -780, 1290, 560, 240, 130, 11), ("skerry", -420, 1650, 210, 80, 138, 4),
    ("skerry", -300, 1760, 80, 44, 135, 2), ("skerry", -1230, 1060, 170, 70, 135, 3),
    ("Last Island", 1560, 1700, 460, 200, 130, 9), ("skerry", 1270, 1880, 110, 56, 135, 3),
]
# (place, x, z, half-width east, half-width south, level over the lake).
PONDS = [("Kettle Pond", -1830, -90, 50, 34, 2.5), ("Hook Pond", -230, -1190, 48, 34, 2.5)]
BEACHES = [("South Beach", 330, 1790, 170), ("Long Beach", 960, 30, 140), ("Hook Beach", -440, -880, 150)]
# The plains a town fits on, and other ground cut out of the forest: (place, line, half-width).
OPEN = [("Arrival", [(-1520, 30), (-1220, 290)], 185), ("Southfield", [(60, 1290), (400, 1440)], 190),
        ("Eastplain", [(1340, 660), (1260, 400)], 190), ("Hook Head", [(370, -590), (40, -900)], 185)]
# Clearings by the road that show the water from it.
VIEWS = [("West Neck", [(-740, 345), (-560, 470)], 46), ("South Neck", [(930, 1265), (1090, 1140)], 46),
         ("East Neck", [(790, 45), (620, -160)], 46), ("first sound", [(-735, -1420), (-800, -1500)], 42),
         ("second sound", [(-1040, -1690), (-1120, -1745)], 42), ("Hook Beach", [(-300, -960), (-400, -900)], 26)]
LEAFY = [("Boat Bay", [(-1520, 400), (-1430, 520)], 90), ("Kettle Bay", [(160, 1090), (300, 1080)], 60),
         ("Reed Bay", [(1690, 270), (1690, 430)], 90), ("Heron Bay", [(310, -1210), (450, -1130)], 70)]


def soft_max(a, b, k):
    return -soft_min(-a, -b, k)


def noise(seed, wave, stretch=1.0, bearing=0.0):
    """Smooth noise of unit deviation, features `wave` metres across and `stretch` times that along `bearing`."""
    grain = max(CELL, wave / 12)                    # drawn on a coarse grid, read along turned axes
    n = int(SIDE * 1.5 / grain) + 8
    raw = np.random.default_rng(SEED + seed).normal(size=(n, n))
    raw = ndimage.gaussian_filter(raw, (wave / grain / 3, wave * stretch / grain / 3), mode="wrap")
    a = np.radians(bearing)
    along, across = X * np.sin(a) - Z * np.cos(a), X * np.cos(a) + Z * np.sin(a)
    return ndimage.map_coordinates(raw / raw.std(), [across / grain + n / 2, along / grain + n / 2],
                                   order=1 if grain == CELL else 3, mode="wrap")


def spline(points, step=4.0):
    """A smooth line through the points; columns after x and z run straight from point to point."""
    p = np.array(points, float)
    s = np.r_[0, np.cumsum(np.hypot(*np.diff(p[:, :2], axis=0).T))]
    t = np.linspace(0, s[-1], int(s[-1] / step) + 1)
    line = CubicSpline(s, p[:, :2], bc_type="natural")(t)
    return np.c_[line, *[np.interp(t, s, p[:, k]) for k in range(2, p.shape[1])]]


def nearest(line):
    d, i = cKDTree(line[:, :2]).query(np.c_[X.ravel(), Z.ravel()])
    return d.reshape(X.shape), i.reshape(X.shape)


def tube(line):
    """How far inside a line of varying half-width each sample lies, and that half-width."""
    s = spline(line)
    d, i = nearest(s)
    return s[i, 2] - d, s[i, 2]


def oval(x, z, length, width, bearing):
    """Distance ratio in a turned oval, 1 on its edge."""
    a = np.radians(bearing)
    along = (X - x) * np.sin(a) - (Z - z) * np.cos(a)
    across = (X - x) * np.cos(a) + (Z - z) * np.sin(a)
    return np.hypot(along / (length / 2), across / (width / 2))


def reach(places, wander):
    """How far inside the nearest of the places each sample lies; a small place's edge wanders less."""
    return np.max([r - nearest(spline(line))[0] + min(1, r / 90) * wander for _, line, r in places], axis=0)


def near_any(places, inner, outer):
    """1 at the places' centres, falling to 0 between `inner` and `outer` of their radius."""
    return np.max([smooth(outer * r, inner * r, np.hypot(X - x, Z - z)) for _, x, z, r in places], axis=0)


def at(grid, p):
    return ndimage.map_coordinates(grid, [(p[:, 1] + SIDE / 2) / CELL, (p[:, 0] + SIDE / 2) / CELL],
                                   order=1, mode="nearest")


def build_shore(road_d):
    """Signed distance to the lake's shore, positive on land, and the ground that is island."""
    land = np.full(X.shape, -1e3)
    size = np.zeros(X.shape)                        # local half-width: a neck's shore wanders less
    for _, line in LAND:
        inside, half = tube(line)
        land = soft_max(land, inside, 70)
        size = np.maximum(size, half * smooth(260, 0, -inside))
    land += 95 * smooth(90, 230, size)
    beach = near_any(BEACHES, .45, 1)
    broad = smooth(35, 230, size)
    calm = broad * (1 - .75 * beach)
    wander = 60 * noise(1, 330, 2.0, ICE) + 40 * noise(2, 150, 1.9, ICE)
    detail = 20 * noise(3, 64, 1.5, ICE) + 7 * noise(4, 27)
    land += calm * (wander + detail) + (1 - calm) * (1 - .6 * beach) * .2 * detail
    # Headlands and inlets where a rougher noise peaks; they fade inland and leave the plains whole.
    rough, by_shore = noise(25, 210, 2.2, ICE), smooth(190, 60, np.abs(land))
    land += calm * by_shore * (110 * smooth(1.1, 2.4, rough) - 130 * smooth(1.0, 2.3, -rough))
    land += calm * by_shore * 26 * noise(26, 95, 1.8, ICE)
    for line in POINTS:
        land = soft_max(land, tube(line)[0] + .55 * detail, 34)
    for line in COVES:
        land = soft_min(land, -tube(line)[0] - .45 * detail, 30)
    land -= 40 * beach * broad
    # The chain to the north edge, and dry banks beside the road wherever it goes.
    inside, half = tube(CHAIN)
    land = soft_max(land, inside + smooth(34, 90, half) * (.8 * detail + 14 * noise(27, 110, 1.6, ICE)), 26)
    land = soft_max(land, 27 + 2.5 * noise(5, 90) - road_d, 8)
    isle = np.full(X.shape, -1e3)
    for _, x, z, length, width, bearing, _ in ISLANDS:
        body = (1 - oval(x, z, length, width, bearing)) * width / 2
        isle = np.maximum(isle, body + min(1, width / 170) * (30 * noise(6, 150, 1.5, ICE) + .8 * detail))
    land = np.where(road_d > 90, np.maximum(land, isle), land)
    # Crumbs of the noise are not places: islets under 2,000 m2 and shut-in water under 9,000 m2 go.
    for sign, least in ((1, 2000), (-1, 9000)):
        labels, count = ndimage.label(sign * land > 0)
        area = np.bincount(labels.ravel(), minlength=count + 1) * CELL ** 2
        land = np.where((area[labels] < least) & (labels > 0), -sign * 2.0, land)
    return ndimage.gaussian_filter(land, .7), isle, beach


def build():
    line = spline(ROAD)
    road_d, road_i = nearest(line)
    land, isle, beach = build_shore(road_d)
    dry = land > 0
    # Metres to the water: the blended field runs shallow in places, so not above the true distance.
    dw = np.where(dry, np.minimum(land + 1, ndimage.distance_transform_edt(dry) * CELL), 0)

    # Ground: gentle plains, the ridge's crest with one flank steeper than the other, hills.
    ground = 1.6 + 5.2 * (1 - np.exp(-dw / 170))
    ground += smooth(40, 200, dw) * (1.0 * noise(7, 420, 1.6, ICE) + .22 * noise(8, 110))
    crest = 1 + .10 * noise(9, 230, 1.5, ICE) + .05 * noise(10, 90)
    esker = np.zeros(X.shape)
    for _, places in RIDGES:
        s = spline(places)
        d, i = nearest(s)
        d = np.abs(d + 9 * noise(24, 130)) * smooth(-1, 60, d)
        height, half = ndimage.gaussian_filter1d(s[:, 2:], 12, axis=0, mode="nearest").T
        fall = 1.7 * (np.hypot(d, 14) - 14) / half[i] * (1 + .5 * d / half[i])
        esker = np.maximum(esker, height[i] * crest * np.exp(-fall))
    knobs = sum(p[6] * np.exp(-k * oval(*p[1:6]) ** 2) for k, table in ((1.4, HILLS), (1.6, ISLANDS)) for p in table)
    ground += esker + knobs + smooth(5, 12, knobs) * .8 * noise(11, 70)

    # Banks: points stand steeper and stony, bays run low, beaches lowest.
    round_ = ndimage.gaussian_filter(dry.astype(float), 90 / CELL)      # the land's share round about
    point = smooth(.46, .30, round_) * smooth(120, 260, road_d) * (1 - beach) * (dw < 45)
    h = soft_min((.16 - .10 * beach + .16 * point) * dw, ground, 1.5)
    pond, pond_level = np.full(X.shape, 1e3), np.zeros(X.shape)
    for k, (_, x, z, rx, rz, level) in enumerate(PONDS):
        out = (np.hypot((X - x) / rx, (Z - z) / rz) - 1) * min(rx, rz) + 4 * noise(20 + k, 60)
        rim = np.minimum(level + .22 * np.maximum(out, 0) + smooth(0, 12, out), .3 * dw)
        t = smooth(0, 70, out)
        bank = h * t + rim * (1 - t)
        h = np.where(out < 90, np.where(out > 0, bank, level - 3 * (1 - np.exp(np.minimum(out, 0) * .14 / 3))), h)
        pond_level = np.where(out < pond, level, pond_level)
        pond = np.minimum(pond, out)

    # The road's bed: the ground's own line, evened along its length, benched into the slope.
    bed = ndimage.gaussian_filter1d(at(h, line), 22, mode="nearest")
    t = smooth(34, 8, road_d)
    h = np.where(dry, h * (1 - t) + bed[road_i] * t, h)
    # No cliffs: ground steeper than about 20 degrees slumps.
    for _ in range(25):
        gz, gx = np.gradient(h, CELL)
        steep = np.clip(ndimage.gaussian_filter((np.hypot(gx, gz) > .34).astype(float), 1.5) * 2, 0, 1)
        h = np.where(dry & (pond > 0), h + steep * (ndimage.gaussian_filter(np.maximum(h, 0), 1.5) - h), h)
    h = np.where(dry, np.maximum(h, np.minimum(.12 * dw, .5)), h)
    # Under water: a shelf by the beaches, shoals where the ridge runs on, basins of 9 to 16 m.
    basin = 15 + 2.5 * noise(12, 500, 1.8, ICE)
    slope = .10 - .075 * near_any(BEACHES, .2, 2.2) + .09 * point
    off = ndimage.distance_transform_edt(~dry) * CELL
    out = np.minimum(np.maximum(-land, 0), off)
    lake_bed = -basin * (1 - np.exp(-(.25 * out + .75 * off) * slope / basin))
    h = np.where(dry, h, np.minimum(lake_bed + np.minimum(esker * .5, -lake_bed * .75), -.05))

    # Cover: forest but for the named openings, birch and alder low and by the bays.
    edge = 34 * noise(14, 260, 1.4, ICE) + 20 * noise(15, 120) + 14 * noise(13, 52)
    opened, views = reach(OPEN, edge), reach(VIEWS, 1.1 * edge)
    leafy = np.maximum(reach(LEAFY, .8 * edge), smooth(.50, .62, round_) * smooth(70, 20, dw) * 40 - 20 + .5 * edge)
    sandy = esker + .9 * noise(17, 80) > 3.6        # the ridge's own forest, no birch
    grove = (noise(18, 95, 1.5, ICE) > 1.55) & (opened < 150)
    biome = np.full(X.shape, MESIC, np.uint8)
    biome[((leafy > 0) | ((opened > -55) & (noise(16, 190) > .2))) & ~sandy] = HERB
    biome[(beach > .05) & (dw < 130)] = MESIC
    biome[(isle > 0) & (knobs > 3)] = MESIC
    biome[((opened > 0) & ~grove & (esker < 5)) | (views > 0)] = MEADOW
    biome[(knobs > 10) & (noise(19, 75) > -.2) & (isle < 0)] = ROCKY
    biome[(point > .35) & (dw < 16 + 5 * noise(21, 50)) & dry] = ROCKY | PAINTED
    biome[(beach > .3) & (dw < 24 + 4 * noise(22, 70)) & dry] = BEACH
    biome[~dry | (pond <= 0)] = WATER

    height = (h + LAKE_LEVEL).astype(np.float32)
    fills, open_fills, depth = [], [], np.zeros(X.shape, np.float32)
    # The road's ridge parts the lake in several waters of one level: a fill in the deepest of each.
    labels, count = ndimage.label(height <= LAKE_LEVEL)
    lakes = [k for k in range(1, count + 1) if ((labels == k) & ~dry).any()]
    seeds = [(np.unravel_index(np.where(labels == k, height, 1e9).argmin(), X.shape), LAKE_LEVEL) for k in lakes]
    seeds += [((round((z + SIDE / 2) / CELL), round((x + SIDE / 2) / CELL)), LAKE_LEVEL + level)
              for _, x, z, _, _, level in PONDS]
    for (row, col), level in seeds:
        labels, _ = ndimage.label(height <= level)
        wet = labels == labels[row, col]
        depth = np.maximum(depth, np.where(wet, level - height, 0))
        at_edge = wet[0].any() or wet[-1].any() or wet[:, 0].any() or wet[:, -1].any()
        (open_fills if at_edge else fills).append((float(X[row, col]), float(Z[row, col]), level))
    return dict(height=height, biome=biome, shore=-land, pond=pond, pond_level=LAKE_LEVEL + pond_level,
                esker=esker, depth=depth, fills=fills, open_fills=open_fills)


def road_points():
    """The road as the road tool would draw it: a point every 20 m or so."""
    return [(round(float(x), 2), round(float(z), 2)) for x, z in spline(ROAD, step=20.0)]


def report(world):
    h, wet = world["height"], world["biome"] == WATER
    surface = np.where(world["pond"] <= 0, world["pond_level"], np.maximum(h, LAKE_LEVEL))
    gz, gx = np.gradient(surface, CELL)
    slope = np.degrees(np.arctan(np.hypot(gx, gz)))
    road = np.array(road_points())
    profile, run = at(h, road), np.hypot(*np.diff(road, axis=0).T)
    to_water = ndimage.distance_transform_edt(~wet) * CELL
    level_ground = ~wet & (to_water > 20) & (slope < 6)
    return {
        "land_pct": round(float((~wet).mean() * 100), 1),
        "highest_m": round(float(h.max() - LAKE_LEVEL), 1),
        "steepest_deg": round(float(slope[~wet].max()), 1),
        "level_ha": {place: round(float((level_ground & (np.hypot(X - np.mean([p[0] for p in line]),
                     Z - np.mean([p[1] for p in line])) < 420)).sum() * CELL ** 2 / 1e4), 1) for place, line, _ in OPEN},
        "beach_ha": round(float((world["biome"] == BEACH).sum() * CELL ** 2 / 1e4), 2),
        "flood_differs": int(((world["depth"] > 0) != wet).sum()),
        "road_m": round(float(run.sum())),
        "road_grade_pct": round(float((np.abs(np.diff(profile)) / run).max() * 100), 1),
        "road_over_lake_m": [round(float(v - LAKE_LEVEL), 1) for v in (profile.min(), profile.max())],
        "road_to_water_m": round(float(at(to_water, road).min()), 1),
        "fills": [world["fills"], world["open_fills"]],
    }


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
        np.savez_compressed(args.preview, height=world["height"], biome=world["biome"], shore=world["shore"],
                            pond=world["pond"], road=np.array(road_points()))


if __name__ == "__main__":
    main()
