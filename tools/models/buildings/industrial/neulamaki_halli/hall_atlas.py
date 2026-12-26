# SPDX-License-Identifier: GPL-2.0-only

"""The Neulamaki hall family's atlas kit. Coordinates are final pixels, V up.

Every hall of the family is built from the same parts at the same three
heights (hall 6.6 m, two-storey office end 7.4 m, low corrugated wing 5.0 m),
so they share this atlas layout; only the marked yard strip follows each
asset's own plan, which its facade_atlas.py describes as a Layout.

Three wall bands (hall, office end, side wing) map height from the ground to
V and wrap in U at 64 px/m, so the panel joints, plinth, fascia and the runs
under it follow every wall. The openings are whole regions, the clerestory
and office ribbons one tiling band. Each variant changes the wall pattern
(precast concrete, horizontal sandwich panels, corrugated steel), so each has
its own ORM and normal map; the glazing is the same, so one emission mask.
Further schemes only recolour a family, so they reuse its ORM and normal.
"""

from dataclasses import dataclass, field
from pathlib import Path
import sys

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "scripts"))
import atlas
import glazing
import weathering

# Scheme: wall family. The first scheme of each family names its ORM and
# normal map; the default scheme's are unsuffixed.
FAMILY = {"concrete_white": "concrete", "cream_panel": "panel",
          "grey_corrugated": "corrugated", "concrete_brown_trim": "concrete",
          "brown_panel": "panel", "green_panel": "panel", "red_corrugated": "corrugated"}
VARIANTS = tuple(FAMILY)
SIZE = 1024
PPM = 64                                  # along every wall band and the ribbon

# Wall bands: rows, and the metres from the block's base (z 0.07) they span.
BASE_Z = .07
Z0 = .12                                  # top of the yard's asphalt
HALL_TOP, OFFICE_TOP, WING_TOP = 6.6, 7.4, 5.0
HALL, OFFICE, WING = (8, 232), (244, 468), (480, 616)
BAND_H = {HALL: HALL_TOP - BASE_Z, OFFICE: OFFICE_TOP - BASE_Z, WING: WING_TOP - BASE_Z}
TOP = {"hall": HALL_TOP, "office": OFFICE_TOP, "wing": WING_TOP}
BAND = {"hall": HALL, "office": OFFICE, "wing": WING}
CLEAR_LO, CLEAR_HI = 4.8, 5.8             # hall clerestory
PLINTH, FASCIA_H = .45, .45               # concrete foot, dark roof-edge band
RIBBON = (628, 676)                       # 2 m module, tiles in U
MODULE = 128

# Whole-opening regions (x0, y0, x1, y1).
SDOOR = (8, 688, 160, 840)                # 4.5 x 4.5 m sectional door
DOCK = (176, 688, 320, 840)               # 4.2 x 4.4 m dock opening, shelter round the door
PDOOR_A = (336, 688, 386, 792)            # 1.1 x 2.3 m pedestrian doors
PDOOR_B = (400, 688, 450, 792)
OENTRY = (466, 688, 552, 820)             # 1.9 x 2.9 m office entrance, transom at 2.2 m
SWIN = (568, 688, 616, 736)               # 1.0 x 1.0 m wing window
LOUVRE = (632, 688, 712, 748)
ROOF = (852, 884)
YARD = (8, 924, 1016, 1016)               # the marked front strip, lot edge to Layout.front

(MAIN, OFFICE_W, WING_W, FOOT, FASCIA, FRAME, GLASS, DOOR_GREY, DOOR_A, DOOR_B,
 SHELTER, HAZARD, FELT, STEEL, DARK, ROAD, WHITE, WEED, CRACK, STRIPE, PILASTER,
 SKIP, DRUM, WOOD, RUBBER, TRAILER, ROOFLIGHT) = range(27)

# Patches: constant colour points for small solids (props, copings, reveals).
PATCH = {k: (40 + 60 * i, 904) for i, k in enumerate(
    (STEEL, DARK, FASCIA, SKIP, DRUM, WOOD, TRAILER, FOOT, ROAD, RUBBER, ROOFLIGHT))}

BASE = {
    MAIN: (182, 179, 168), OFFICE_W: (186, 184, 176), WING_W: (146, 151, 150),
    FOOT: (150, 148, 140), FASCIA: (54, 54, 52), FRAME: (60, 61, 60),
    GLASS: (52, 56, 59), DOOR_GREY: (178, 180, 176), DOOR_A: (58, 86, 136),
    DOOR_B: (178, 146, 72), SHELTER: (34, 34, 34), HAZARD: (196, 162, 52),
    FELT: (74, 76, 75), STEEL: (150, 154, 150), DARK: (44, 45, 44),
    ROAD: (84, 85, 84), WHITE: (178, 176, 164), WEED: (86, 96, 62),
    CRACK: (64, 64, 61), STRIPE: (192, 189, 178), PILASTER: (72, 72, 70),
    SKIP: (52, 82, 128), DRUM: (128, 58, 44), WOOD: (150, 128, 96),
    RUBBER: (30, 30, 30),
    TRAILER: (122, 126, 124), ROOFLIGHT: (198, 202, 196),
}
SCHEMES = {
    "concrete_white": {},
    "cream_panel": {MAIN: (202, 192, 164), OFFICE_W: (202, 192, 164),
                    WING_W: (176, 178, 172), STRIPE: (146, 54, 44),
                    FRAME: (40, 54, 86), DOOR_A: (40, 56, 96), DOOR_B: (146, 54, 44),
                    FASCIA: (88, 66, 52)},
    "grey_corrugated": {MAIN: (136, 141, 140), OFFICE_W: (184, 184, 178),
                        WING_W: (128, 133, 133), DOOR_A: (36, 62, 148),
                        DOOR_B: (36, 62, 148), FASCIA: (64, 68, 70)},
    "concrete_brown_trim": {MAIN: (188, 182, 168), OFFICE_W: (190, 184, 172),
                            FASCIA: (78, 56, 42), FRAME: (66, 50, 40), PILASTER: (86, 64, 50),
                            DOOR_A: (122, 54, 40), DOOR_B: (122, 54, 40)},
    "brown_panel": {MAIN: (136, 110, 84), OFFICE_W: (136, 110, 84), WING_W: (150, 147, 138),
                    STRIPE: (70, 52, 40), FASCIA: (58, 46, 38), FRAME: (58, 46, 38),
                    DOOR_A: (190, 148, 66), DOOR_B: (190, 148, 66)},
    "green_panel": {MAIN: (124, 142, 122), OFFICE_W: (124, 142, 122), WING_W: (160, 163, 156),
                    STRIPE: (58, 72, 60), FASCIA: (52, 60, 54), FRAME: (52, 58, 54),
                    DOOR_A: (176, 168, 140), DOOR_B: (142, 58, 44)},
    "red_corrugated": {MAIN: (126, 60, 48), OFFICE_W: (188, 184, 174), WING_W: (146, 148, 144),
                       FASCIA: (60, 62, 62), FRAME: (58, 60, 60),
                       DOOR_A: (64, 66, 68), DOOR_B: (64, 66, 68)},
}


@dataclass
class Block:
    """One parapeted box: its kind sets the height and wall band; openings
    are {wall index: [(s0, z0, s1, z1, region)]}, walls running front, east,
    rear, west, each measured from its left end seen from outside."""
    name: str
    kind: str
    plan: tuple                           # x0, x1, y0, y1 in Blender metres
    openings: dict


@dataclass
class Layout:
    """One hall of the family, Blender metres, front facing -Y."""
    name: str
    lot: tuple                            # x0, x1, y0, y1: the asphalt slab
    front: float                          # the marked strip runs from the lot edge to here
    blocks: list
    entrance: tuple                       # (x, y) of the main door, on its wall
    driveway_x: float
    loading: tuple                        # (x, y, dx, dy): the truck stop's entry edge and heading
    loading_size = (3.5, 8.0)             # width, length of the truck stop
    stalls: list                          # groups of (x of the first stall's left line, count)
    ladder: tuple                         # (rear eave p, q, block kind, s along p->q, [clear spans])
    canopies: list = field(default_factory=list)       # (x0, x1, y0, y1)
    plant: list = field(default_factory=list)          # (rect, kind)
    rooflights: list = field(default_factory=list)     # (x, y, kind)
    vents: list = field(default_factory=list)          # (x, y, kind)
    skip: tuple = None                    # (x0, x1, y0, y1)
    trailer: tuple = None                 # (x0, y0) of the bed's corner
    drums: list = field(default_factory=list)
    pallets: list = field(default_factory=list)        # (x0, x1, y0, y1, height)
    weeds: list = field(default_factory=list)          # x spans of the weed strip along the front
    patches: list = field(default_factory=list)        # (x, y, w, h) re-laid asphalt
    oil: list = field(default_factory=list)            # x of oil stains in front of doors
    seed: int = 1974
    parking_in: float = .20              # entry setback from the asphalt edge


def metres(band, Y):
    a, b = band
    return BASE_Z + (Y - a) / (b - a) * BAND_H[band]


def row(band, z):
    a, b = band
    return a + (z - BASE_Z) / BAND_H[band] * (b - a)


# ------------------------------------------------------------- wall bands
def wall_band(c, band, mid, kind, pilasters=False):
    a, b = band
    c.paint(0, SIZE, a, b, mid)
    sy, sx, Y, X = c.field(0, SIZE, a, b)
    z = metres(band, Y)
    top = BASE_Z + BAND_H[band]
    if kind == "concrete":
        # Storey-high precast panels four metres wide, each cast a shade
        # apart, with sealant joints between them.
        col, lift = np.floor(X / 256), np.floor((z - BASE_Z) / 3.3)
        c.shade[sy, sx] *= 1 + .06 * np.sin(col * 2.71 + lift * 1.37)
        joint = (np.minimum(X % 256, 256 - X % 256) < 1.2) | (np.abs((z - BASE_Z) % 3.3) < .035)
        c.height[sy, sx] = np.where(joint, -.010, 0)
        c.shade[sy, sx] *= np.where(joint, .62, 1)
    elif kind == "panel":
        # Horizontal sandwich panels a metre high, a coloured cover strip
        # over every eighth-metre vertical joint.
        lap = (z - BASE_Z) % 1.0
        c.height[sy, sx] = .004 * np.clip(lap / .06, 0, 1) - .006 * (lap < .02)
        c.shade[sy, sx] *= np.where(lap < .02, .80, 1 + .02 * np.sin(np.floor(z) * 3.1))
        for x in range(0, SIZE, 512):
            c.paint(x, x + 6, a, b, STRIPE, height=.006)
    elif kind == "corrugated":
        # Vertical corrugation at a 15 cm pitch.
        phase = (X % 10) / 10
        c.height[sy, sx] = .009 * (.5 + .5 * np.cos(phase * 2 * np.pi))
        c.shade[sy, sx] *= 1 + .02 * np.sin(np.floor(X / 64) * 1.9)
        for zz in np.arange(1.2, top - FASCIA_H, 1.2):
            r = row(band, zz)
            for x in range(4, SIZE, 20):
                c.disc(x, r, .5, mid, shade=.72, height=.012)
    else:                                  # render on blockwork
        n = atlas.noise(c, 31, 6.0, 6.0)[sy, sx]
        c.shade[sy, sx] *= 1 + .018 * n
        c.height[sy, sx] = .0006 * n
    if pilasters:
        for x in range(120, SIZE, 256):
            c.bevel(x, x + 14, a, b, .02, 2, axes="x")
            c.paint(x, x + 14, a, b, PILASTER)
    c.paint(0, SIZE, a, row(band, PLINTH), FOOT, height=0)
    c.paint(0, SIZE, row(band, PLINTH), row(band, PLINTH) + 1.2, FOOT, height=.012)
    f = row(band, top - FASCIA_H)
    c.paint(0, SIZE, f, b, FASCIA, height=.018)
    c.paint(0, SIZE, f - 1, f + .6, FASCIA, shade=.8, height=.03)
    for x in range(0, SIZE, 192):
        c.paint(x, x + .8, f, b, FASCIA, shade=.75, height=.012)


def ribbon(c):
    a, b = RIBBON
    c.paint(0, SIZE, a, b, FRAME, height=.015)
    for x in range(0, SIZE, MODULE):
        for half in (0, MODULE // 2):
            lo = x + half + (3.2 if half == 0 else 2.2)
            c.paint(lo, x + half + 62, a + 3.2, b - 3.2, GLASS, height=0)


# ---------------------------------------------------------------- openings
def panels(c, x, y, r, t, rows):
    """A sectional door leaf: horizontal panels with rounded grooves."""
    c.paint(x, r, y, t, DOOR_GREY, height=0)
    step = (t - y) / rows
    for k in range(1, rows):
        yy = y + k * step
        c.paint(x, r, yy - .9, yy + .9, DOOR_GREY, shade=.70, height=-.006)
    for k in range(rows):
        c.bevel(x, r, y + k * step + 1, y + (k + 1) * step - 1, .006, 2, axes="y")
    return step


def openings(c):
    x, y, r, t = SDOOR
    c.paint(x, r, y, t, FRAME, height=.02)
    step = panels(c, x + 4, y, r - 4, t - 5, 9)
    wy = y + 6 * step
    for k in range(4):
        wx = x + 10 + k * 35.5
        c.rounded_rect(wx, wy + 3, 27, step - 6, 2, GLASS, height=0)
    c.paint(x + 4, r - 4, y, y + 3, RUBBER)

    x, y, r, t = DOCK
    # Black curtain shelter with hazard-striped edges round a sectional door,
    # two bumpers at the sill.
    c.paint(x, r, y, t, SHELTER, height=.03)
    for xx in (x + 1, r - 4):
        for k, yy in enumerate(np.arange(y + 6, t - 12, 9)):
            c.paint(xx, xx + 3, yy, yy + 5, HAZARD if k % 2 == 0 else SHELTER, height=.03)
    panels(c, x + 16, y + 8, r - 16, t - 22, 8)
    c.paint(x + 16, r - 16, y, y + 8, DARK, height=0)
    for xx in (x + 22, r - 34):
        c.paint(xx, xx + 12, y + 4, y + 13, RUBBER, height=.04)

    for (x, y, r, t), mid in [(PDOOR_A, DOOR_A), (PDOOR_B, DOOR_B)]:
        c.paint(x, r, y, t, FRAME, height=.02)
        leaf = y + 2.1 / 2.3 * (t - y)
        c.paint(x + 3, r - 3, y, leaf, mid, height=0)
        c.paint(x + 12, r - 12, leaf - 32, leaf - 8, FRAME, height=.004)
        c.paint(x + 13.5, r - 13.5, leaf - 30.5, leaf - 9.5, GLASS, height=0)
        c.paint(r - 11, r - 5, y + 44, y + 46, STEEL, height=.02)
        c.paint(x + 3, r - 3, leaf, t - 3, FRAME, shade=.85, height=.01)

    x, y, r, t = OENTRY
    c.paint(x, r, y, t, FRAME, height=.02)
    tr = y + 2.2 / 2.9 * (t - y)
    mid = (x + r) / 2
    for lo, hi in [(x + 4, mid - 1.5), (mid + 1.5, r - 4)]:
        c.paint(lo, hi, y + 10, tr - 3, GLASS, height=0)
        c.paint(lo, hi, y + 28, y + 31, FRAME, height=.006)
    c.paint(x + 4, r - 4, tr + 3, t - 4, GLASS, height=0)
    for xx in (mid - 6, mid + 3):
        c.paint(xx, xx + 3, y + 40, y + 52, STEEL, height=.02)

    x, y, r, t = SWIN
    c.paint(x, r, y, t, FRAME, height=.015)
    c.paint(x + 4, r - 4, y + 4, t - 4, GLASS, height=0)

    x, y, r, t = LOUVRE
    c.paint(x, r, y, t, FRAME, height=.01)
    c.paint(x + 3, r - 3, y + 3, t - 3, DARK)
    for yy in np.arange(y + 5, t - 5, 5):
        c.paint(x + 4, r - 4, yy, yy + 3, STEEL, height=.015)

    a, b = ROOF
    c.paint(0, SIZE, a, b, FELT)
    # Re-felted patches of different age along the roll direction.
    rng = np.random.default_rng(7)
    x = 0.0
    while x < SIZE - 40:
        w = rng.uniform(40, 150)
        c.mul(x, min(x + w, SIZE), a, b, rng.choice([.88, .94, 1.0, 1.07, 1.12]))
        x += w
    for yy in np.arange(a + 2, b, 6.4):
        c.paint(0, SIZE, yy, yy + .7, FELT, shade=.82, height=.004)
    for k, (px, py) in PATCH.items():
        c.paint(px - 17, px + 17, py - 7, py + 7, k)


# -------------------------------------------------------------------- yard
def yard_pt(lay, x, y):
    a, v0, r, v1 = YARD
    x0, x1, y0, _ = lay.lot
    return (a + (x - x0) / (x1 - x0) * (r - a), v0 + (y - y0) / (lay.front - y0) * (v1 - v0))


STALL_W, STALL_L = 2.6, 5.0


def stalls(lay):
    """(left x, right x, front y, rear y) of each marked staff space, Blender metres."""
    y0 = lay.lot[2] + lay.parking_in
    return [(x0 + STALL_W * k, x0 + STALL_W * (k + 1), y0, y0 + STALL_L)
            for x0, n in lay.stalls for k in range(n)]


def loading_corners(lay):
    """Four stripe-centre corners of the freight stop, in Blender metres."""
    x, y, dx, dy = lay.loading
    width, length = lay.loading_size
    across = (-dy * width / 2, dx * width / 2)
    return [(x + side * across[0] + end * dx * length,
             y + side * across[1] + end * dy * length)
            for end, side in ((0, -1), (1, -1), (1, 1), (0, 1))]


def pavement(c, lay):
    x, y, r, t = YARD
    c.paint(x, r, y, t, ROAD)
    rng = np.random.default_rng(lay.seed)
    lx0, lx1, ly0, _ = lay.lot
    front = lay.front

    def line(p, q, mid=WHITE, w=1.6, shade=.9):
        c.stroke(yard_pt(lay, *p), yard_pt(lay, *q), w, mid, shade=shade)
    for x0, x1, y0, y1 in stalls(lay):
        for xx in (x0, x1):
            line((xx, y0), (xx, y1))
    # Yellow dashed sidelines distinguish the freight stop from staff parking.
    corners = loading_corners(lay)
    for a, b in ((corners[0], corners[1]), (corners[3], corners[2])):
        for start, end in ((0, .24), (.38, .62), (.76, 1)):
            line(tuple(p + start * (q - p) for p, q in zip(a, b)),
                 tuple(p + end * (q - p) for p, q in zip(a, b)),
                 HAZARD, w=1.7)
    # Cracks wander across the old asphalt; weeds take the longer ones. The
    # count follows the strip's area, so every hall's yard is as worn.
    area = (lx1 - lx0) * (front - ly0)
    for k in range(round(34 * area / (49.5 * 9.75))):
        p = np.array([rng.uniform(lx0 + .25, lx1 - .25), rng.uniform(ly0 + .15, front - .2)])
        heading = rng.uniform(0, np.pi)
        weed = k % 3 == 0
        for _ in range(rng.integers(3, 7)):
            heading += rng.normal(0, .5)
            q = p + rng.uniform(.8, 1.8) * np.array([np.cos(heading), np.sin(heading)])
            q = np.clip(q, (lx0 + .15, ly0 + .15), (lx1 - .15, front - .1))
            line(tuple(p), tuple(q), WEED if weed else CRACK, w=1.7 if weed else .9,
                 shade=1.0)
            p = q
    # A strip of weeds along the hall front, broken by the doorways.
    for lo, hi in lay.weeds:
        line((lo, front - .15), (hi, front - .15), WEED, w=1.8, shade=1.0)
    sy, sx, Y, X = c.field(x, r, y, t)
    asphalt = c.mid[sy, sx] == ROAD
    n = atlas.noise(c, 77, 18.0, 8.0)[sy, sx]
    grain = rng.normal(0, .05, X.shape)
    # Patched rectangles and oil stains in front of the doors.
    patch = np.zeros_like(X)
    for px, py, pw, ph in lay.patches:
        (u0, v0), (u1, v1) = yard_pt(lay, px - pw / 2, py - ph / 2), yard_pt(lay, px + pw / 2, py + ph / 2)
        patch += ((X > u0) & (X < u1) & (Y > v0) & (Y < v1)) * .07
    oil = np.zeros_like(X)
    for px in lay.oil:
        u, v = yard_pt(lay, px, front - 2.0)
        oil += np.exp(-(((X - u) / 9) ** 2 + ((Y - v) / 5) ** 2))
    c.shade[sy, sx] *= np.where(asphalt, 1 + grain + .05 * n + patch - .16 * np.clip(oil, 0, 1), 1)


# ------------------------------------------------------------------ export
def weather(c):
    w = weathering.Weather(c, clean=(GLASS,),
                           steel=(FELT, STEEL, WING_W, DOOR_GREY, TRAILER, SKIP))
    walls = (MAIN, OFFICE_W, WING_W, STRIPE, PILASTER)
    w.grime(.07)
    # Broad water stains from a leaking coping: wide, irregular and long,
    # unlike the catalog's thin rain runs.
    stain = atlas.smoothstep(.3, 1.7, atlas.noise(c, 911, 7.0, 70.0))
    wall_ids = np.isin(c.mid, walls)
    w.fade(walls + (DOOR_A, DOOR_B, DOOR_GREY, FASCIA, SKIP, DRUM), amount=.16)
    w.wash(walls, amount=.02)
    for band in (HALL, OFFICE, WING):
        a, b = band
        ppm = (b - a) / BAND_H[band]
        top = BASE_Z + BAND_H[band]
        f = row(band, top - FASCIA_H)
        w.plinth(0, SIZE, a, row(band, PLINTH), (FOOT,), ppm=ppm)
        # Old flat roofs: the coping leaks, so dark runs hang from the fascia
        # and rust bleeds from the joint fixings under it. Stronger than the
        # catalog's moderate level, for the 1970s brief (notes.md).
        w.runs(0, SIZE, a, f, walls, amount=.30, fall=1.8 * ppm, noise="long")
        sy, sx, Y, X = c.field(0, SIZE, a, f)
        w.f["D"][sy, sx] += (.58 * stain[sy, sx] * np.exp(-(f - Y) / (3.0 * ppm))
                             * wall_ids[sy, sx])
        w.runs(0, SIZE, f - .6 * ppm, f, walls, amount=.14, fall=.4 * ppm)

        def rust(Y, X, nz, f=f, ppm=ppm):
            near = np.exp(-((np.minimum(X % 256, 256 - X % 256)) / 2.5) ** 2)
            return .85 * near * atlas.smoothstep(.2, 1.4, nz("runs")) * np.exp(-(f - Y) / (1.2 * ppm))
        w.add("R", 0, SIZE, a, f, rust, walls)
        w.add("R", 0, SIZE, f, b, lambda Y, X, nz: .10 * nz("blotch"), (FASCIA,))
    for x, y, r, t in (SDOOR, DOCK):
        w.door(x, r, y, t, (DOOR_GREY,))
    for x, y, r, t in (PDOOR_A, PDOOR_B):
        w.door(x, r, y, t, (DOOR_A, DOOR_B), handle=(r - 8, y + 45))
    w.add("R", 0, SIZE, 896, 912, lambda Y, X, nz: .25 * nz("blotch"), (SKIP, DRUM, TRAILER))
    return w


def export(lay, here, variants=VARIANTS):
    """Paint each wall family once, then save every requested scheme's albedo
    from it; the family's ORM and normal go with its first scheme."""
    out = Path(here) / "export"
    out.mkdir(exist_ok=True)
    for family in dict.fromkeys(FAMILY[v] for v in variants):
        schemes = [v for v in variants if FAMILY[v] == family]
        c = atlas.Canvas()
        wall_band(c, HALL, MAIN, family)
        office = {"panel": "panel"}.get(family, "render")
        wall_band(c, OFFICE, OFFICE_W, office, pilasters=office == "render")
        wall_band(c, WING, WING_W, "corrugated")
        ribbon(c)
        openings(c)
        pavement(c, lay)
        c.check_bands({"ribbon": (RIBBON, [GLASS, FRAME]), "roof": (ROOF, [FELT]),
                       "hall": (HALL, [MAIN, STRIPE, FOOT, FASCIA]),
                       "wing": (WING, [WING_W, FOOT, FASCIA])})
        w = weather(c)
        c.pad()
        assert np.all(c.mid != atlas.UNPAINTED)
        cav = atlas.cavity(c)
        w.dust(cav, (MAIN, OFFICE_W, WING_W))
        glass = atlas.coverage(c, [GLASS]) > .45

        def save(key, arr):
            atlas.save(arr, out / f"{lay.name}_{key}.png")
        surf = {i: (.80, 0.) for i in BASE}
        surf.update({GLASS: (glazing.ROUGHNESS, 0.), FRAME: (.42, .55), STEEL: (.45, .75),
                     DOOR_GREY: (.50, .30), FELT: (.92, 0.), ROAD: (.93, 0.), FASCIA: (.55, .35),
                     SHELTER: (.85, 0.), RUBBER: (.90, 0.),
                     SKIP: (.62, .45), TRAILER: (.55, .55), DRUM: (.58, .45),
                     ROOFLIGHT: (.35, 0.)})
        if family == "corrugated":
            surf[MAIN] = (.52, .35)
        if family == "panel":
            surf[MAIN] = surf[OFFICE_W] = (.55, .20)
        surf[WING_W] = (.52, .35)
        suffix = pattern_suffix(family)
        save("normal" + suffix, atlas.normal_map(c, flat_ids=(GLASS,)))
        save("orm" + suffix, atlas.orm(c, surf, cavity_ao=cav * .25))
        if family == FAMILY[VARIANTS[0]]:
            emit = atlas.emission_colours(c, {GLASS: (255, 255, 255)})
            save("emission", glazing.night_rooms(glass, emit, merge=0))
        for scheme in schemes:
            lut = np.zeros((256, 3), np.float32)
            for k, v in {**BASE, **SCHEMES[scheme]}.items():
                lut[k] = v
            rgb = atlas.albedo(c, lut, grime=cav * .12)
            save("albedo_" + scheme, glazing.rooms(glass, rgb, merge=0))


def pattern_suffix(family):
    """'' for the default family, else '_' + the family's first scheme."""
    first = next(v for v in VARIANTS if FAMILY[v] == family)
    return "" if first == VARIANTS[0] else "_" + first
