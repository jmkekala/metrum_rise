# SPDX-License-Identifier: GPL-3.0-or-later
"""Builds the solar panel models and their textures, from nothing but this file:

    blender -b --factory-startup -P build_solar.py

Writes export/*.glb, export/solar_{albedo,normal,orm}.png and solar.blend beside this file.
Everything below is in the game's axes: metres, +Y up, +Z the low (down-slope, sunny) edge.
"""
import json
import math
import os
import struct
import zlib

import bpy
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "export")

# ---- Real sizes, metres ----
W = 1.134            # Module width, roof and ground alike.
ROOF_L, FIELD_L = 1.762, 2.278  # 108 and 144 half cells.
THICK, LIP, GAP = 0.030, 0.011, 0.020
PITCH = W + GAP
RAIL_Y0, RAIL_Y1 = 0.060, 0.100  # Roof rail; the module's glass ends 0.130 above the roof.
TILT, LOW = math.radians(25), 0.80
COLS = 8
TABLE = COLS * PITCH  # 9.232: tables stand side by side at exactly this step.
YARD_TILT, YARD_LOW, YARD_COLS = math.radians(35), 0.45, 3
SINK = -0.5

# ---- The atlas: name -> (x0, y0, x1, y1) in pixels from the top left ----
N = 1024
FIELD_HALF, ROOF_HALF = (8, 8, 504, 504), (520, 8, 1016, 393)
FIELD_FAR, ROOF_FAR = (16, 528, 272, 784), (304, 528, 560, 725)
SWATCH = {
    "steel": (584, 416, 840, 544), "alu": (856, 416, 1016, 448), "black": (856, 464, 1016, 496),
    "silver": (856, 512, 1016, 544), "back": (584, 560, 648, 624), "case": (664, 560, 728, 624),
    "under": (744, 560, 808, 624), "front": (584, 640, 744, 777), "gapside": (824, 560, 1016, 624),
}


# ---- Textures ----
def box_down(a, k):
    h, w = a.shape[0] // k, a.shape[1] // k
    return a[:h * k, :w * k].reshape(h, k, w, k, -1).mean((1, 3))


def module_half(size, length, rows, lip, gap_tone, seed):
    """Half a module, bottom row of pixels at its short frame, top row at its middle.
    Linear colour, (rough, metal), and height of the lip for the normal map."""
    k = 4
    w, h = (size[2] - size[0]) * k, (size[3] - size[1]) * k
    x = (np.arange(w) + .5) / w * W
    y = (1 - (np.arange(h) + .5) / h) * length / 2
    x, y = np.meshgrid(x, y)
    rng = np.random.default_rng(seed)
    cw, ch = 0.184, (length / 2 - LIP - .016) / rows  # 10 mm free at the frame, 6 at the middle.
    x0, y0 = (W - 6 * cw) / 2, LIP + .010
    cx, cy = (x - x0) / cw, (y - y0) / ch
    i, j = np.floor(cx).astype(int), np.floor(cy).astype(int)
    inside = (i >= 0) & (i < 6) & (j >= 0) & (j < rows)
    fx, fy = (cx - i) * cw, (cy - j) * ch
    dx, dy = np.minimum(fx, cw - fx), np.minimum(fy, ch - fy)
    # A half cell keeps the clipped corners of the whole one on one long side only.
    outer = np.where(j % 2 == 0, fy, ch - fy)
    cell = inside & (dx > .0011) & (dy > .0008) & (dx + outer > .0065)
    shade = 1 + rng.uniform(-.07, .07, (rows, 6))[np.clip(j, 0, rows - 1), np.clip(i, 0, 5)]
    colour = np.where(cell[..., None], np.array([.0095, .0108, .0150]) * shade[..., None], np.array(gap_tone))
    # A little dust where water dries against the lower frame.
    dust = .006 * np.exp(-(y - LIP) / .03)
    colour = colour + dust[..., None] * np.array([1, .95, .85])
    frame = (np.minimum(x, W - x) < LIP) | (y < LIP)
    colour = np.where(frame[..., None], np.array(lip), colour)
    rough = np.where(frame, .42, .20 + 8 * dust)
    metal = np.where(frame, .3, 0.)
    return colour, np.dstack([rough, metal]), box_down(np.where(frame, .0015, 0.)[..., None], k)[..., 0], k


def far_picture(rect, near, near_rect, length, gap_tone):
    """Four columns by two rows of modules seen from afar, resampled from the near picture so that
    the brightness is the same, with the contrast of its lines lowered."""
    pad, k = 16, 6
    near = box_down(near, 5)  # To about the grid sampled below, or the cell lines come out as stray bars.
    w, h = rect[2] - rect[0], rect[3] - rect[1]
    x = ((np.arange((w + 2 * pad) * k) + .5) / k - pad) / w * 4 * PITCH
    y = (h - ((np.arange((h + 2 * pad) * k) + .5) / k - pad)) / h * 2 * (length + GAP)
    mx, my = np.mod(x, PITCH) - GAP / 2, np.mod(y, length + GAP) - GAP / 2
    mx, my = np.meshgrid(mx, my)
    on = (mx > 0) & (mx < W) & (my > 0) & (my < length)
    my = np.where(my > length / 2, length - my, my)
    nh, nw = near.shape[:2]
    c = np.clip((mx / W * nw).astype(int), 0, nw - 1)
    r = np.clip(((1 - my / (length / 2)) * nh).astype(int), 0, nh - 1)
    full = np.where(on[..., None], near[r, c], np.array(gap_tone))
    pic = box_down(full, k)
    mean = pic[pad:-pad, pad:-pad].mean((0, 1))
    return mean + (pic - mean) * .7


def srgb(a):
    a = np.clip(a, 0, 1)
    return np.where(a <= .0031308, a * 12.92, 1.055 * a ** (1 / 2.4) - .055)


def png(path, a):
    a = np.clip(a * 255 + .5, 0, 255).astype(np.uint8)
    raw = np.hstack([np.zeros((a.shape[0], 1), np.uint8), a.reshape(a.shape[0], -1)]).tobytes()
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", a.shape[1], a.shape[0], 8, 2, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def textures():
    albedo = np.full((N, N, 3), .02)
    orm = np.dstack([np.ones((N, N)), np.full((N, N), .5), np.zeros((N, N))])
    normal = np.dstack([np.full((N, N), .5), np.full((N, N), .5), np.ones((N, N))])

    def put(rect, colour, rm, pad=8):
        """Sets a rectangle and repeats its edge outward, so that the far mips do not mix."""
        x0, y0, x1, y1 = rect
        ys, xs = np.clip(np.arange(y0 - pad, y1 + pad), y0, y1 - 1) - y0, np.clip(np.arange(x0 - pad, x1 + pad), x0, x1 - 1) - x0
        albedo[y0 - pad:y1 + pad, x0 - pad:x1 + pad] = colour[ys][:, xs]
        orm[y0 - pad:y1 + pad, x0 - pad:x1 + pad, 1:] = rm[ys][:, xs]

    for half, far, length, rows, lip, tone, seed in (
            (FIELD_HALF, FIELD_FAR, FIELD_L, 12, (.42, .43, .44), (.055, .06, .07), 3),
            (ROOF_HALF, ROOF_FAR, ROOF_L, 9, (.030, .031, .033), (.020, .021, .024), 5)):
        colour, rm, height, k = module_half(half, length, rows, lip, tone, seed)
        put(half, box_down(colour, k), box_down(rm, k))
        px = W / (half[2] - half[0])
        gy, gx = np.gradient(height, px)
        n = np.dstack([-gx, gy, np.ones_like(gx)])
        n /= np.linalg.norm(n, axis=2, keepdims=True)
        normal[half[1]:half[3], half[0]:half[2]] = n * .5 + .5
        gap = (.035, .037, .034) if half is FIELD_HALF else (.008, .008, .008)
        for source, target in ((colour, albedo), (rm, orm)):
            tone_ = gap if source is colour else (.8, 0.)
            pic = far_picture(far, source, half, length, tone_)
            x0, y0, x1, y1 = far
            part = target[y0 - 16:y1 + 16, x0 - 16:x1 + 16]
            part[..., -pic.shape[2]:] = pic
    rng = np.random.default_rng(9)

    def flat(name, tone, rough, metal, noise=0., streak=0.):
        x0, y0, x1, y1 = SWATCH[name]
        h, w = y1 - y0, x1 - x0
        field = rng.standard_normal((h, w))
        for _ in range(3):
            field = (field + np.roll(field, 1, 0) + np.roll(field, 1, 1) + np.roll(field, -1, 1)) / 4
        field /= field.std()
        line = np.repeat(rng.standard_normal((h, 1)), w, 1)
        value = 1 + noise * field + streak * line
        put(SWATCH[name], value[..., None] * np.array(tone), np.dstack([np.full((h, w), rough) + noise * .3 * field, np.full((h, w), metal)]))

    flat("steel", (.36, .375, .385), .52, .3, .07, .02)
    flat("alu", (.20, .205, .21), .48, .3, .02, .03)
    flat("black", (.030, .031, .033), .42, .3, .02)
    flat("silver", (.42, .43, .44), .40, .3, .02, .02)
    flat("back", (.022, .024, .030), .45, 0, .03)
    flat("case", (.62, .63, .62), .5, 0, .01)
    flat("under", (.012, .012, .013), .9, 0)
    # The side of a far roof array: the frame above, the shadowed gap below it.
    flat("gapside", (.030, .031, .033), .5, .2)
    x0, y0, x1, y1 = SWATCH["gapside"]
    albedo[y0 + 15:y1 + 8, x0 - 8:x1 + 8] = .010
    # The inverter's front: a lid seam, a dark display with one small green light, louvres.
    flat("front", (.62, .63, .62), .5, 0, .01)
    x0, y0, x1, y1 = SWATCH["front"]
    lid = albedo[y0:y1, x0:x1]
    lid[8:10, 8:-8] = lid[-10:-8, 8:-8] = lid[8:-8, 8:10] = lid[8:-8, -10:-8] = .30
    lid[30:46, 62:98] = .02
    lid[36:39, 90:93] = (.05, .5, .12)
    for r in range(88, 122, 6):
        lid[r:r + 2, 30:-30] = .22
    os.makedirs(OUT, exist_ok=True)
    png(os.path.join(OUT, "solar_albedo.png"), srgb(albedo))
    png(os.path.join(OUT, "solar_normal.png"), normal)
    png(os.path.join(OUT, "solar_orm.png"), orm)


# ---- Geometry ----
class Shape:
    def __init__(self):
        self.v, self.f, self.uv = [], [], []

    def face(self, points, uvs):
        base = len(self.v)
        self.v += [tuple(map(float, p)) for p in points]
        self.f.append(tuple(range(base, base + len(points))))
        self.uv += uvs

    def swatch_face(self, points, name):
        """A face in a plain material: its longer side along the picture, never stretched past it."""
        p = np.array(points, float)
        x0, y0, x1, y1 = SWATCH[name]
        a = p[1] - p[0]
        la = np.linalg.norm(a)
        n = np.cross(a, p[2] - p[0])
        b = np.cross(n, a)
        a, b = a / la, b / np.linalg.norm(b)
        s, t = (p - p[0]) @ a, (p - p[0]) @ b
        if np.ptp(t) > np.ptp(s):
            s, t = t, -s
        s, t = s - s.min(), t - t.min()
        long, wide = max(s.max(), 1.2), max(t.max(), .15)
        self.face(points, [((x0 + q / long * (x1 - x0)) / N, 1 - (y0 + r / wide * (y1 - y0)) / N) for q, r in zip(s, t)])

    def box(self, o, a, b, c, name, skip=""):
        """The box o + [0,1]a + [0,1]b + [0,1]c, with a x b along c. `skip` names faces left out:
        a A b B c C, small the near end and capital the far one."""
        o, a, b, c = (np.array(q, float) for q in (o, a, b, c))
        assert np.dot(np.cross(a, b), c) > 0
        for key, p in {"c": (o, o + b, o + a + b, o + a), "C": (o + c, o + a + c, o + a + b + c, o + b + c),
                       "a": (o, o + c, o + b + c, o + b), "A": (o + a, o + a + b, o + a + b + c, o + a + c),
                       "b": (o, o + a, o + a + c, o + c), "B": (o + b, o + b + c, o + a + b + c, o + a + b)}.items():
            if key not in skip:
                self.swatch_face(p, name)

    def channel(self, o, along, open_, up, name, t=.006, caps=True):
        """A cold-formed C section: web at o, flanges toward `open_`, `up` its height."""
        o, along, e, u = (np.array(q, float) for q in (o, along, open_, up))
        le, lu = np.linalg.norm(e), np.linalg.norm(u)
        te, tu = e / le * t, u / lu * t
        p = [0 * e, e, e + tu, te + tu, te + u - tu, e + u - tu, e + u, u]
        turned = np.dot(np.cross(e, u), along) < 0
        if turned:
            p = p[::-1]
        for i in range(8):
            q, r = o + p[i], o + p[(i + 1) % 8]
            self.swatch_face((q, r, r + along, q + along), name)
        if caps:
            for quad in ((0, 1, 2, 3), (0, 3, 4, 7), (4, 5, 6, 7)):
                ring = [o + p[7 - i if turned else i] for i in quad]
                if turned:
                    ring = ring[::-1]
                self.swatch_face(ring[::-1], name)
                self.swatch_face([q + along for q in ring], name)

    def prism(self, o, along, r, name):
        """A three-sided upright post, the cheap stand-in for a far one."""
        o, along = np.array(o, float), np.array(along, float)
        ring = [o + r * np.array([math.sin(q), 0, math.cos(q)]) for q in (0, 2 * math.pi / 3, 4 * math.pi / 3)]
        for i in range(3):
            self.swatch_face((ring[i], ring[(i + 1) % 3], ring[(i + 1) % 3] + along, ring[i] + along), name)

    def picture(self, o, a, b, rect, u=(0, 1), v=(0, 1)):
        """One quad with a part of the atlas; `u`, `v` measured from its lower left."""
        o, a, b = (np.array(q, float) for q in (o, a, b))
        x0, y0, x1, y1 = rect
        at = lambda s, t: ((x0 + s * (x1 - x0)) / N, 1 - (y1 - t * (y1 - y0)) / N)
        self.face((o, o + a, o + a + b, o + b), [at(u[0], v[0]), at(u[1], v[0]), at(u[1], v[1]), at(u[0], v[1])])

    def module(self, o, x, s, n, length, half, side, back):
        """One module: its underside's lower left corner, unit axes across, up the slope and out.
        `back`: "" none, "cells" glass on both sides, or a swatch."""
        o, x, s, n = (np.array(q, float) for q in (o, x, s, n))
        a, b, c = x * W, s * length, n * THICK
        self.box(o, a, b, c, side, "cC")
        self.picture(o + c, a, b / 2, half)
        self.picture(o + c + b / 2, a, b / 2, half, v=(1, 0))
        if back == "cells":
            self.picture(o + a, -a, b / 2, half)
            self.picture(o + a + b / 2, -a, b / 2, half, v=(1, 0))
        elif back:
            self.swatch_face((o, o + b, o + a + b, o + a), back)


X, Y, Z = np.eye(3)


def roof(cols, rows, lod):
    """Panels close to a roof that is level here: the game tilts the whole about +X by the pitch."""
    m = Shape()
    wide, deep = cols * PITCH - GAP, rows * (ROOF_L + GAP) - GAP
    single = cols * rows == 1
    reach = PITCH / 2 if single else wide / 2 + .03
    if lod == 2:
        o = np.array([-wide / 2, 0, deep / 2])
        top = RAIL_Y1 + THICK
        for p, a in ((o, X * wide), (o + X * wide, -Z * deep), (o + X * wide - Z * deep, -X * wide), (o - Z * deep, Z * deep)):
            m.picture(p, a, Y * top, SWATCH["gapside"])
        if single:
            m.picture(o + Y * top, X * W, -Z * deep / 2, ROOF_HALF)
            m.picture(o + Y * top - Z * deep / 2, X * W, -Z * deep / 2, ROOF_HALF, v=(1, 0))
        else:
            m.picture(o + Y * top, X * wide, -Z * deep, ROOF_FAR)
        return m
    for r in range(rows):
        low = deep / 2 - r * (ROOF_L + GAP)
        for c in range(cols):
            m.module((-wide / 2 + c * PITCH, RAIL_Y1, low), X, -Z, Y, ROOF_L, ROOF_HALF, "black", "back" if lod == 0 else "")
        for q in (.25, .75):
            z = low - q * ROOF_L
            m.box((-reach, RAIL_Y0, z + .02), X * 2 * reach, -Z * .04, Y * (RAIL_Y1 - RAIL_Y0), "alu", "" if lod == 0 else "cC")
            if lod:
                continue
            for x in ((-.4, .4) if single else np.linspace(-2, 2, 5)):  # Roof brackets.
                m.box((x - .03, 0, z + .09), X * .06, -Z * .13, Y * .006, "steel", "c")
                m.box((x - .02, .006, z + .028), X * .04, -Z * .008, Y * .084, "steel", "cC")
            for c in range(cols + 1):  # Clamps: between modules, and at the ends.
                x0, x1 = -wide / 2 + c * PITCH - GAP - .008, -wide / 2 + c * PITCH + .008
                if c == 0:
                    x0 = -reach if single else x0 + .012
                if c == cols:
                    x1 = reach if single else x1 - .012
                m.box((x0, RAIL_Y1 + THICK, z + .03), X * (x1 - x0), -Z * .06, Y * .004, "black", "c")
    return m


def table(lod, inverter=False):
    """The ground table: posts, rafters, purlins and two rows of upright modules."""
    m = Shape()
    s, n = np.array([0, math.sin(TILT), -math.cos(TILT)]), np.array([0, math.cos(TILT), math.sin(TILT)])
    full = 2 * FIELD_L + GAP
    mid = np.array([0, LOW + full / 2 * math.sin(TILT), 0])  # Middle of the modules' underside.
    frames = [(i - 1) * TABLE / 3 for i in range(3)]
    purlin, beam, reach = .08, .10, 1.25
    foot = lambda q: mid + s * q - n * (purlin + beam)  # The rafter's underside at q up the slope.
    top_at = lambda q: (mid + s * q)[1] - (purlin / math.cos(TILT)) - .03
    if lod >= 2:
        o = mid - X * (TABLE - GAP) / 2 - s * full / 2
        a, b, c = X * (TABLE - GAP) / 2, s * full, n * THICK
        for i in range(2):
            m.picture(o + c + a * i, a, b, FIELD_FAR)
        m.swatch_face((o, o + b, o + 2 * a + b, o + 2 * a), "back")
        if lod == 2:
            m.box(o, 2 * a, b, c, "silver", "cC")
        for x in frames:
            for q in (-reach, reach):
                z, h = (mid + s * q)[2], (mid + s * q)[1] - SINK
                if lod == 2:
                    m.prism((x, SINK, z), Y * h, .06, "steel")
                elif q > 0:  # Two flat faces, back to back.
                    p = [np.array(k) for k in ((x - .05, SINK, z), (x + .05, SINK, z), (x + .05, SINK + h, z), (x - .05, SINK + h, z))]
                    m.swatch_face(p, "steel")
                    m.swatch_face(p[::-1], "steel")
        if inverter and lod == 2:
            m.box((-.35, .75, -1.23), X * .7, Y * .6, Z * .1, "case", "Cb")
        return m
    for r in range(2):
        low = mid + s * (-full / 2 + r * (FIELD_L + GAP))
        if lod == 0:
            for c in range(COLS):
                m.module(low + X * (c * PITCH - (TABLE - GAP) / 2), X, s, n, FIELD_L, FIELD_HALF, "silver", "cells")
        else:
            o, a, b, c = low - X * (TABLE - GAP) / 2, X * (TABLE - GAP) / 2, s * FIELD_L, n * THICK
            m.box(o, 2 * a, b, c, "silver", "cC")
            for i in range(2):
                m.picture(o + c + a * i, a, b, FIELD_FAR, v=(0, .5))
                m.picture(o + a * (i + 1), -a, b, FIELD_FAR, v=(0, .5))
        for q in (.25, .75):
            o = low + s * (q * FIELD_L - .02) - n * purlin - X * TABLE / 2
            if lod == 0:
                m.channel(o, X * TABLE, s * .045, n * purlin, "steel")
            else:
                m.box(o, X * TABLE, s * .045, n * purlin, "steel", "aA")
    for x in frames:
        o = foot(-1.95) + X * x
        if lod == 0:
            m.channel(o, s * 3.9, X * .05, n * beam, "steel")
        else:
            m.box(o, X * .05, s * 3.9, n * beam, "steel", "C")
        for q in (-reach, reach):
            z = (mid + s * q)[2]
            if lod == 0:
                m.channel((x, SINK, z + .06), Y * (top_at(q) - SINK), -X * .07, -Z * .12, "steel")
            else:
                m.box((x - .07, SINK, z + .06), X * .07, -Z * .12, Y * (top_at(q) - SINK), "steel", "cC")
        # The brace from the rear post to the middle of the rafter.
        p, q = np.array([x - .045, .75, (mid + s * reach)[2] + .03]), foot(-.15) + X * (x - .045) + n * .03
        d = q - p
        side = np.cross(d, X)
        side *= .04 / np.linalg.norm(side)
        m.box(p, X * .04, side, d, "steel", "" if lod == 0 else "cC")
    if inverter:
        z = (mid + s * reach)[2] - .06
        m.box((-.35, .75, z - .30), X * .7, Y * .6, Z * .26, "case", "c")
        m.picture((.35, .75, z - .30), -X * .7, Y * .6, SWATCH["front"])
        if lod == 0:
            for y in (.85, 1.22):
                m.box((-.30, y, z - .04), X * .6, Y * .04, Z * .04, "steel", "c")
            m.box((-.38, 1.36, z - .36), X * .76, Y * .008, Z * .36, "steel")  # The rain hood.
            m.box((.18, SINK, z - .19), X * .06, -Z * .06, Y * (.75 - SINK), "under", "cC")
    return m


def yard(lod):
    """Three roof modules on a low stand for a back yard; under 4 m along every axis."""
    m = Shape()
    s, n = np.array([0, math.sin(YARD_TILT), -math.cos(YARD_TILT)]), np.array([0, math.cos(YARD_TILT), math.sin(YARD_TILT)])
    wide = YARD_COLS * PITCH - GAP
    mid = np.array([0, YARD_LOW + ROOF_L / 2 * math.sin(YARD_TILT), 0])
    o = mid - s * ROOF_L / 2 - X * wide / 2
    if lod == 2:
        a, b, c = X * wide, s * ROOF_L, n * THICK
        m.box(o, a, b, c, "black", "cC")
        m.picture(o + c, a, b, ROOF_FAR, u=(0, .75), v=(0, .5))
        m.swatch_face((o, o + b, o + a + b, o + a), "back")
    else:
        for c in range(YARD_COLS):
            m.module(o + X * c * PITCH, X, s, n, ROOF_L, ROOF_HALF, "black", "back")
        for q in (.25, .75):
            m.box(o + X * -.03 + s * (q * ROOF_L - .02) - n * .04, X * (wide + .06), s * .04, n * .04, "alu", "" if lod == 0 else "aAC")
    for x in (-1.15, 1.15):
        if lod < 2:
            m.box(mid + X * (x - .02) - s * .78 - n * .09, X * .04, s * 1.56, n * .05, "steel", "" if lod == 0 else "C")
        for q in (-.6, .6):
            p = mid + s * q
            h = p[1] - .09 / math.cos(YARD_TILT) + .015 - SINK
            if lod == 2:
                m.prism((x, SINK, p[2]), Y * (h + .07), .03, "steel")
            else:
                m.box((x - .025, SINK, p[2] + .025), X * .05, -Z * .05, Y * h, "steel", "" if lod == 0 else "cC")
        if lod == 0:  # The tie between the two legs.
            m.box((x + .025, .25, .5), X * .012, -Z * 1.0, Y * .04, "steel")
    return m


# ---- Out ----
def material():
    mat = bpy.data.materials.new("solar")
    mat.use_nodes = True
    mat.use_backface_culling = True
    tree = mat.node_tree
    shader = tree.nodes["Principled BSDF"]
    group = bpy.data.node_groups.new("glTF Material Output", "ShaderNodeTree")
    group.interface.new_socket("Occlusion", in_out="INPUT", socket_type="NodeSocketFloat")
    gltf = tree.nodes.new("ShaderNodeGroup")
    gltf.node_tree = group
    pictures = {}
    for name in ("albedo", "normal", "orm"):
        node = tree.nodes.new("ShaderNodeTexImage")
        node.image = bpy.data.images.load(os.path.join(OUT, "solar_%s.png" % name))
        node.image.colorspace_settings.name = "sRGB" if name == "albedo" else "Non-Color"
        pictures[name] = node
    split, bump = tree.nodes.new("ShaderNodeSeparateColor"), tree.nodes.new("ShaderNodeNormalMap")
    link = tree.links.new
    link(pictures["albedo"].outputs[0], shader.inputs["Base Color"])
    link(pictures["orm"].outputs[0], split.inputs[0])
    link(split.outputs[0], gltf.inputs[0])
    link(split.outputs[1], shader.inputs["Roughness"])
    link(split.outputs[2], shader.inputs["Metallic"])
    link(pictures["normal"].outputs[0], bump.inputs["Color"])
    link(bump.outputs[0], shader.inputs["Normal"])
    return mat


def thing(name, shape, mat):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata([(x, -z, y) for x, y, z in shape.v], [], shape.f)
    layer = mesh.uv_layers.new(name="UVMap")
    layer.data.foreach_set("uv", np.array(shape.uv).ravel())
    mesh.materials.append(mat)
    mesh.validate()
    made = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(made)
    return made


def drop_placeholders(path):
    """The exporter leaves a 1 x 1 picture beside each file name; glTF allows only one of them."""
    data = open(path, "rb").read()
    n = struct.unpack("<I", data[12:16])[0]
    head, rest = json.loads(data[20:20 + n]), data[20 + n:]
    for image in head["images"]:
        assert "uri" in image, image
        image.pop("bufferView", None)
        image.pop("mimeType", None)
    text = json.dumps(head, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    body = struct.pack("<II", len(text), 0x4E4F534A) + text + rest
    open(path, "wb").write(b"glTF" + struct.pack("<II", 2, 12 + len(body)) + body)


def main():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    textures()
    mat = material()
    models = {"solar_roof_module": [roof(1, 1, k) for k in range(3)], "solar_roof_array_4x2": [roof(4, 2, k) for k in range(3)],
              "solar_table": [table(k) for k in range(4)], "solar_table_inverter": [table(k, True) for k in range(4)],
              "solar_yard": [yard(k) for k in range(3)]}
    for row, (name, tiers) in enumerate(models.items()):
        for k, shape in enumerate(tiers):
            made = thing("%s_LOD%d" % (name, k), shape, mat)
            bpy.ops.object.select_all(action="DESELECT")
            made.select_set(True)
            path = os.path.join(OUT, "%s_lod%d.glb" % (name, k))
            bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", use_selection=True, export_yup=True, export_animations=False,
                                      export_keep_originals=True, export_cameras=False, export_lights=False)
            drop_placeholders(path)
            print("TRIANGLES", made.name, sum(len(f.vertices) - 2 for f in made.data.polygons))
    for made in bpy.context.scene.objects:  # Laid out side by side, only in the .blend.
        name, k = made.name.rsplit("_LOD", 1)
        made.location = (int(k) * 11, list(models).index(name) * 7, 0)
    bpy.ops.wm.save_as_mainfile(filepath=os.path.join(HERE, "solar.blend"), relative_remap=True)


if __name__ == "__main__":
    main()
