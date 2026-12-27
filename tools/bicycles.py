#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""
The city's two bicycles (docs/vehicles.md "Bicycles"), built from tubes, rings and plates.

  blender -b --factory-startup -P tools/bicycles.py -- <output folder>

`city` is a step-through city bike with 28 inch wheels, mudguards, a rack and a front basket;
`small` is a one-size bike with 24 inch wheels, one low main tube, a tall seat post and high bars.
Each is written twice: `<name>_far.gltf` for the crowd and `<name>_near.gltf` for a close camera.

Model space is the walkers': Y up, forwards +Z, left +X, the origin on the ground under the crank.
Both bikes put the saddle, crank and grips at the same places (RIDER), which is where
`people/export_crowd.py` seats a figure, so any figure rides either bike.

Vertex data for `bicycle.gdshader` (which reads COLOR as CUSTOM0): COLOR.rgb the part's colour, COLOR.a what moves it (0 nothing,
1/3 a wheel, 2/3 the crank, 1 a pedal, carried round but level); UV2 the pivot (z, y) it moves about;
UV.x 1 where the rider's own frame colour goes, UV.y the roughness.
"""
import json
import math
import os
import sys

import numpy as np

# What the rider touches, metres: (y, z), and how far to the side.
RIDER = {
    "saddle": (0.835, -0.235),
    "crank": (0.285, 0.0),
    "crank_length": 0.165,
    "pedal_side": 0.105,
    "grip": (1.055, 0.215),
    "grip_side": 0.27,
}

STILL, WHEEL, CRANK, PEDAL = 0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0
PAINT = (1.0, 1.0, 1.0)
BLACK = (0.025, 0.025, 0.028)
RUBBER = (0.02, 0.02, 0.021)
CHROME = (0.55, 0.56, 0.57)
LEATHER = (0.17, 0.075, 0.03)
WICKER = (0.36, 0.22, 0.10)
RED = (0.45, 0.02, 0.02)
LAMP = (0.75, 0.75, 0.70)


class Build:
    """Collects vertices with their colours and pivots; `fine` picks the near model's detail."""

    def __init__(self, fine):
        self.fine = fine
        self.at, self.normal, self.colour, self.uv, self.pivot, self.faces = [], [], [], [], [], []

    def add(self, points, normals, faces, colour, kind=STILL, pivot=(0.0, 0.0), rough=0.5):
        """`colour` PAINT marks the frame's paint; `pivot` is (y, z)."""
        first = len(self.at)
        for p, n in zip(points, normals):
            n = np.asarray(n, float)
            self.at.append(np.asarray(p, float))
            self.normal.append(n / max(np.linalg.norm(n), 1e-9))
            self.colour.append((*colour, kind))
            self.uv.append((1.0 if colour is PAINT else 0.0, rough))
            self.pivot.append((pivot[1], pivot[0]))
        for f in faces:
            # Counter-clockwise seen from where its normals point.
            a, c, d = (self.at[first + i] for i in f)
            out = sum(self.normal[first + i] for i in f)
            self.faces.append(tuple(first + i for i in (f if np.cross(c - a, d - a) @ out >= 0 else f[::-1])))

    def tube(self, points, radius, colour, sides=None, closed=False, caps=True, squash=1.0, **more):
        """A round tube along `points`; `radius` one number or one per point."""
        sides = sides or (8 if self.fine else 4)
        points = [np.asarray(p, float) for p in points]
        n = len(points)
        radii = radius if isinstance(radius, (list, tuple)) else [radius] * n
        ring_at, ring_normal = [], []
        side = None
        for i, p in enumerate(points):
            back = points[(i - 1) % n] if closed or i > 0 else p
            ahead = points[(i + 1) % n] if closed or i < n - 1 else p
            way = (ahead - back) / np.linalg.norm(ahead - back)
            if side is None:
                other = np.array([1.0, 0, 0]) if abs(way[0]) < 0.9 else np.array([0, 1.0, 0])
                side = np.cross(way, other)
            side = side - way * (side @ way)
            side /= np.linalg.norm(side)
            up = np.cross(way, side)
            for s in range(sides):
                a = 2 * math.pi * (s + 0.5) / sides
                out = side * math.cos(a) + up * math.sin(a) * squash
                ring_at.append(p + out * radii[i])
                ring_normal.append(out)
        faces = []
        for i in range(n if closed else n - 1):
            j = (i + 1) % n
            for s in range(sides):
                t = (s + 1) % sides
                faces += [(i * sides + s, i * sides + t, j * sides + t), (i * sides + s, j * sides + t, j * sides + s)]
        if caps and not closed and self.fine:
            for i, turn in ((0, -1), (n - 1, 1)):
                loop = [i * sides + s for s in range(sides)]
                faces += [(loop[0], loop[s + 1], loop[s])[::turn] for s in range(1, sides - 1)]
        self.add(ring_at, ring_normal, faces, colour, **more)

    def box(self, low, high, colour, **more):
        for axis in range(3):
            for end in (0, 1):
                if more.get("open_top") and axis == 1 and end == 1:
                    continue
                normal = np.zeros(3)
                normal[axis] = 1 if end else -1
                a, b = [k for k in range(3) if k != axis]
                corners = []
                for u, v in ((0, 0), (1, 0), (1, 1), (0, 1)):
                    p = np.zeros(3)
                    p[axis] = (low, high)[end][axis]
                    p[a], p[b] = (low, high)[u][a], (low, high)[v][b]
                    corners.append(p)
                self.add(corners, [normal] * 4, [(0, 1, 2), (0, 2, 3)], colour,
                         **{k: v for k, v in more.items() if k != "open_top"})

    def strip(self, left, right, normals, colour, **more):
        """A ribbon between two lines of points (drawn from both sides by the shader)."""
        n = len(left)
        self.add([p for pair in zip(left, right) for p in pair], [m for m in normals for _ in (0, 1)],
                 [f for i in range(n - 1) for f in ((2 * i, 2 * i + 1, 2 * i + 3), (2 * i, 2 * i + 3, 2 * i + 2))],
                 colour, **more)


def wheel(b, hub, radius):
    y, z = hub
    spin = {"kind": WHEEL, "pivot": hub}
    around = 32 if b.fine else 14
    ring = lambda r, count: [(0, y + r * math.cos(2 * math.pi * i / count), z + r * math.sin(2 * math.pi * i / count))
                             for i in range(count)]
    tyre = 0.021
    b.tube(ring(radius - tyre, around), tyre, RUBBER, sides=8 if b.fine else 3, closed=True, rough=0.9, **spin)
    if b.fine:
        b.tube(ring(radius - 2 * tyre - 0.004, around), 0.011, CHROME, sides=6, closed=True, rough=0.3, **spin)
        b.tube([(-0.045, y, z), (0.045, y, z)], 0.022, CHROME, sides=10, rough=0.3, **spin)
    count = 24 if b.fine else 6
    for i in range(count):
        a = 2 * math.pi * i / count
        out = np.array([0, math.cos(a), math.sin(a)])
        across = np.array([0, -math.sin(a), math.cos(a)])
        centre = np.array([0, y, z])
        side = np.array([0.03 * (1 if i % 2 else -1), 0, 0])
        if b.fine:
            b.tube([centre + out * 0.02 + side, centre + out * (radius - 0.045)], 0.0017, CHROME, sides=3, caps=False,
                   rough=0.35, **spin)
        else:
            width = 0.006
            p, q = centre + side, centre + out * (radius - 0.03)
            b.add([p - across * width, p + across * width, q + across * width, q - across * width],
                  [np.array([1.0, 0, 0])] * 4, [(0, 1, 2), (0, 2, 3)], CHROME, rough=0.4, **spin)


def mudguard(b, hub, radius, start, end, colour):
    """An arc over a wheel, degrees from straight up, positive forwards."""
    count = 16 if b.fine else 6
    left, right, normals = [], [], []
    for i in range(count + 1):
        a = math.radians(start + (end - start) * i / count)
        out = np.array([0, math.cos(a), math.sin(a)])
        p = np.array([0, *hub]) + out * (radius + 0.018)
        left.append(p + (0.03, 0, 0))
        right.append(p - (0.03, 0, 0))
        normals.append(out)
    if not b.fine:
        b.strip(left, right, normals, colour, rough=0.35)
        return
    # Rolled edges: the middle stands proud of the two sides.
    middle = [(p + q) / 2 + n * 0.012 for p, q, n in zip(left, right, normals)]
    side = np.array([0.8, 0, 0])
    b.strip(left, middle, [n + side for n in normals], colour, rough=0.35)
    b.strip(middle, right, [n - side for n in normals], colour, rough=0.35)


def drive(b, rear_hub, guard):
    """Cranks, pedals, chainring and the chain guard on the right (-X)."""
    y, z = RIDER["crank"]
    length, side = RIDER["crank_length"], RIDER["pedal_side"]
    for s, sign in ((-1, 1), (1, -1)):  # the right pedal is up at phase 0
        turning = {"kind": CRANK, "pivot": (y, z)}
        b.tube([(s * 0.05, y, z), (s * 0.062, y + sign * length, z)], 0.011, CHROME, rough=0.3, **turning)
        # A pedal is placed at its axle; the shader carries that round and keeps it level.
        py = y + sign * length
        low, high = (s * side - 0.045, py - 0.012, z - 0.042), (s * side + 0.045, py + 0.012, z + 0.042)
        if b.fine:
            b.box(low, high, BLACK, kind=PEDAL, pivot=(y, z), rough=0.8)
        else:
            b.add([(low[0], py, low[2]), (high[0], py, low[2]), (high[0], py, high[2]), (low[0], py, high[2])],
                  [(0, 1, 0)] * 4, [(0, 1, 2), (0, 2, 3)], BLACK, kind=PEDAL, pivot=(y, z), rough=0.8)
    if b.fine:
        ring = [(-0.04, y + 0.085 * math.cos(2 * math.pi * i / 24), z + 0.085 * math.sin(2 * math.pi * i / 24))
                for i in range(24)]
        b.tube(ring, 0.006, CHROME, sides=4, closed=True, kind=CRANK, pivot=(y, z), rough=0.3)
        b.tube([(-0.06, y, z), (0.06, y, z)], 0.02, BLACK, sides=8)
        for top in (0.082, -0.082):
            b.tube([(-0.042, y + top, z), (-0.042, rear_hub[0] + top * 0.45, rear_hub[1])], 0.004, BLACK, sides=4)
    # The guard: a tapering plate from before the chainring to behind the hub.
    ry, rz = rear_hub
    reach = 0.0 if guard == "full" else 0.45
    end_z, end_y = rz + (z - rz) * reach, ry + (y - ry) * reach
    x = -0.058
    outline = [(y - 0.10, z + 0.03), (y - 0.02, z + 0.105), (y + 0.07, z + 0.085), (y + 0.112, z),
               (end_y + 0.055, end_z), (end_y - 0.05, end_z)]
    if guard == "half":
        outline = [(y + 0.02, z + 0.115), (y + 0.112, z + 0.06), (y + 0.112, z), (end_y + 0.065, end_z),
                   (end_y + 0.03, end_z), (y + 0.06, z)]
    points = [(x, *p) for p in outline]
    b.add(points, [(-1, 0, 0)] * len(points), [(0, i, i + 1) for i in range(1, len(points) - 1)], PAINT, rough=0.35)


def saddle(b, post_foot, post_radius=0.014):
    y, z = RIDER["saddle"]
    b.tube([post_foot, (0, y - 0.05, z)], post_radius, CHROME, rough=0.3)
    # Rings from the back to the nose: half width, top and where.
    stations = [(0.075, -0.115, 0.0), (0.095, -0.07, 0.006), (0.075, 0.0, 0.0), (0.03, 0.07, -0.004), (0.018, 0.14, -0.006)]
    if not b.fine:
        stations = [stations[0], stations[2], stations[4]]
    ring = [(-1, -0.045), (-0.9, -0.012), (-0.45, 0.0), (0.45, 0.0), (0.9, -0.012), (1, -0.045)] if b.fine else [(-1, -0.045), (-0.5, 0), (0.5, 0), (1, -0.045)]
    points, normals, faces = [], [], []
    for half, ahead, lift in stations:
        for u, drop in ring:
            points.append((u * half, y + lift + drop, z + ahead))
            normals.append((u * 0.8, 1.0 + drop * 8, 0.0))
    n = len(ring)
    for i in range(len(stations) - 1):
        for k in range(n - 1):
            p = i * n + k
            faces += [(p, p + n, p + n + 1), (p, p + n + 1, p + 1)]
    faces += [(k, k + 1, 0) for k in range(1, n - 1)]
    b.add(points, normals, faces, LEATHER, rough=0.55)


def bars(b, stem_top, centre, rise):
    """Swept-back bars from the stem's clamp to the grips, with a bell on the near model."""
    gy, gz = RIDER["grip"]
    side = RIDER["grip_side"]
    b.tube([stem_top, centre], 0.013, CHROME, rough=0.25)
    for s in (-1, 1):
        line = [centre, (s * 0.10, centre[1] + rise * 0.15, centre[2] + 0.02), (s * 0.22, gy - 0.005, gz + 0.11),
                (s * side, gy, gz + 0.045)]
        if not b.fine:
            line = [centre, line[2], line[3]]
        b.tube(line, 0.011, CHROME, rough=0.25)
        b.tube([(s * side, gy, gz + 0.055), (s * (side + 0.012), gy - 0.004, gz - 0.065)], 0.016, BLACK, rough=0.85)
        if b.fine:
            b.tube([(s * (side - 0.02), gy - 0.01, gz + 0.08), (s * (side + 0.02), gy - 0.03, gz + 0.0)], 0.005, CHROME)
    if b.fine:
        b.tube([(0.13, centre[1] + 0.03, centre[2] + 0.035), (0.13, centre[1] + 0.055, centre[2] + 0.035)],
               [0.024, 0.012], CHROME, sides=10, rough=0.2)


def rack(b, hub, radius, joint):
    y, z = hub
    top = y + radius + 0.055
    front, back = z + 0.20, z - 0.20
    for s in ((-0.055, 0.055) if b.fine else (-0.05, 0.05)):
        b.tube([(s, top, front), (s, top, back)], 0.006, BLACK, sides=None if b.fine else 3)
        b.tube([(s, top, z - 0.1), (s, y, z)], 0.005, BLACK, sides=None if b.fine else 3)
    if b.fine:
        for k in range(5):
            at = front + (back - front) * k / 4
            b.tube([(-0.055, top, at), (0.055, top, at)], 0.005, BLACK, sides=5)
        b.tube([(0, top, front), joint], 0.006, BLACK)
        b.box((-0.03, top - 0.06, back - 0.025), (0.03, top - 0.015, back - 0.005), RED, rough=0.3)


def basket(b, low, high):
    """A wicker basket, open at the top."""
    (x0, y0, z0), (x1, y1, z1) = low, high
    flare = 0.03
    bottom = [(x0, y0, z0), (x1, y0, z0), (x1, y0, z1), (x0, y0, z1)]
    top = [(x0 - flare, y1, z0), (x1 + flare, y1, z0), (x1 + flare, y1, z1 + flare), (x0 - flare, y1, z1 + flare)]
    around = [(0, 0, -1), (1, 0, 0), (0, 0, 1), (-1, 0, 0)]
    for i in range(4):
        j = (i + 1) % 4
        rows = 5 if b.fine else 1
        for r in range(rows):
            u, v = r / rows, (r + 1) / rows
            mix = lambda k, t: tuple(np.array(bottom[k]) * (1 - t) + np.array(top[k]) * t)
            shade = tuple(c * (0.75 if r % 2 else 1.1) for c in WICKER)
            b.add([mix(i, u), mix(j, u), mix(j, v), mix(i, v)], [around[i]] * 4, [(0, 1, 2), (0, 2, 3)], shade, rough=0.9)
    b.add(bottom, [(0, 1, 0)] * 4, [(0, 1, 2), (0, 2, 3)], tuple(c * 0.6 for c in WICKER), rough=0.9)
    if b.fine:
        b.tube(top, 0.009, WICKER, sides=6, closed=True, rough=0.9)


def curve(a, bend, c, count):
    a, bend, c = (np.array(p, float) for p in (a, bend, c))
    return [(1 - t) ** 2 * a + 2 * t * (1 - t) * bend + t * t * c for t in np.linspace(0, 1, count)]


def frame_ends(b, rear, front, radius, seat_low, seat_high, head_low):
    """Stays to the rear hub and the fork to the front one."""
    for s in (-1, 1):
        b.tube([(s * 0.02, *RIDER["crank"]), (s * 0.055, *rear)], 0.009, PAINT, sides=None if b.fine else 3, rough=0.35)
        b.tube([(s * 0.015, *seat_high), (s * 0.055, *rear)], 0.007, PAINT, sides=None if b.fine else 3, rough=0.35)
        shoulder = (s * 0.045, head_low[0] - 0.05, head_low[1] + 0.015)
        line = curve(shoulder, (s * 0.05, front[0] + 0.12, front[1] - 0.05), (s * 0.052, *front), 6) if b.fine \
            else [shoulder, (s * 0.052, *front)]
        b.tube(line, 0.010, PAINT, rough=0.35)
    if b.fine:
        b.tube([(-0.045, head_low[0] - 0.05, head_low[1] + 0.015), (0.045, head_low[0] - 0.05, head_low[1] + 0.015)], 0.014, PAINT, rough=0.35)


def city(b):
    radius = 0.345
    rear, front = (radius, -0.47), (radius, 0.66)
    crank = RIDER["crank"]
    wheel(b, rear, radius)
    wheel(b, front, radius)
    mudguard(b, rear, radius, -105, 42, PAINT)
    mudguard(b, front, radius, -70, 28, PAINT)
    head_low, head_high = (0.70, 0.475), (0.90, 0.405)
    seat_high = (0.70, -0.185)
    b.tube([(0, *head_low), (0, *head_high)], 0.021, PAINT, rough=0.35)
    b.tube([(0, *crank), (0, *seat_high)], 0.016, PAINT, rough=0.35)
    count = 9 if b.fine else 4
    b.tube(curve((0, 0.72, 0.468), (0, 0.36, 0.30), (0, *crank), count), 0.018, PAINT, rough=0.35)
    b.tube(curve((0, 0.84, 0.425), (0, 0.47, 0.22), (0, 0.45, -0.075), count), 0.014, PAINT, rough=0.35)
    frame_ends(b, rear, front, radius, crank, seat_high, head_low)
    drive(b, rear, "full")
    saddle(b, (0, *seat_high))
    bars(b, (0, *head_high), (0, 1.02, 0.365), 0.03)
    rack(b, rear, radius, (0, 0.66, -0.17))
    basket(b, (-0.14, 0.80, 0.50), (0.14, 1.00, 0.74))
    if b.fine:
        b.tube([(0, 0.735, 0.515), (0, 0.735, 0.56)], [0.018, 0.034], CHROME, sides=10, rough=0.25)
        b.tube([(0.05, 0.345, -0.47), (0.075, 0.31, -0.79)], 0.007, BLACK)


def small(b):
    radius = 0.30
    rear, front = (radius, -0.435), (radius, 0.60)
    crank = RIDER["crank"]
    wheel(b, rear, radius)
    wheel(b, front, radius)
    mudguard(b, rear, radius, -100, 40, CHROME)
    mudguard(b, front, radius, -65, 28, CHROME)
    head_low, head_high = (0.62, 0.445), (0.78, 0.395)
    seat_high = (0.60, -0.155)
    b.tube([(0, *head_low), (0, *head_high)], 0.023, PAINT, rough=0.35)
    b.tube([(0, *crank), (0, *seat_high)], 0.018, PAINT, rough=0.35)
    # One stout main tube, dipping low between the wheels.
    count = 10 if b.fine else 5
    b.tube(curve((0, 0.69, 0.42), (0, 0.38, 0.22), (0, 0.42, -0.10), count), 0.026, PAINT, sides=10 if b.fine else 5, rough=0.35)
    if b.fine:
        b.tube([(0, 0.44, 0.10), (0, *crank)], 0.012, PAINT, rough=0.35)
    frame_ends(b, rear, front, radius, crank, seat_high, head_low)
    drive(b, rear, "half")
    saddle(b, (0, *seat_high), 0.015)
    bars(b, (0, *head_high), (0, 0.93, 0.375), 0.12)
    rack(b, rear, radius, (0, 0.58, -0.15))
    # The lamp stands on the head tube.
    b.tube([(0, 0.80, 0.43), (0, 0.80, 0.50)], [0.022, 0.040], CHROME, sides=10 if b.fine else 5, rough=0.25)
    if b.fine:
        b.add([(0.037 * math.cos(a), 0.80 + 0.037 * math.sin(a), 0.501) for a in np.linspace(0, 2 * math.pi, 11)[:-1]],
              [(0, 0, 1)] * 10, [(0, i, i + 1) for i in range(1, 9)], LAMP, rough=0.2)
        b.tube([(0.05, 0.30, -0.435), (0.075, 0.27, -0.75)], 0.007, BLACK)


MODELS = {"city": city, "small": small}


def make(name, fine):
    b = Build(fine)
    MODELS[name](b)
    return {"at": np.array(b.at, "f4"), "normal": np.array(b.normal, "f4"), "colour": np.array(b.colour, "f4"),
            "uv": np.array(b.uv, "f4"), "pivot": np.array(b.pivot, "f4"), "faces": np.array(b.faces, "u2")}


def write(folder, name, model):
    parts = [("POSITION", model["at"], "VEC3"), ("NORMAL", model["normal"], "VEC3"), ("COLOR_0", model["colour"], "VEC4"),
             ("TEXCOORD_0", model["uv"], "VEC2"), ("TEXCOORD_1", model["pivot"], "VEC2")]
    blob, views, accessors, attributes = b"", [], [], {}
    for key, data, kind in parts:
        attributes[key] = len(accessors)
        accessors.append({"bufferView": len(views), "componentType": 5126, "count": len(data), "type": kind})
        if key == "POSITION":
            accessors[-1].update(min=data.min(0).tolist(), max=data.max(0).tolist())
        views.append({"buffer": 0, "byteOffset": len(blob), "byteLength": data.nbytes, "target": 34962})
        blob += data.tobytes()
    index = model["faces"].ravel()
    accessors.append({"bufferView": len(views), "componentType": 5123, "count": len(index), "type": "SCALAR"})
    views.append({"buffer": 0, "byteOffset": len(blob), "byteLength": index.nbytes, "target": 34963})
    blob += index.tobytes()
    blob += b"\0" * (-len(blob) % 4)
    document = {"asset": {"version": "2.0", "generator": "tools/bicycles.py"}, "scene": 0, "scenes": [{"nodes": [0]}],
                "nodes": [{"mesh": 0, "name": name}],
                "meshes": [{"name": name, "primitives": [{"attributes": attributes, "indices": len(accessors) - 1}]}],
                "accessors": accessors, "bufferViews": views, "buffers": [{"uri": name + ".bin", "byteLength": len(blob)}]}
    os.makedirs(folder, exist_ok=True)
    with open(f"{folder}/{name}.gltf", "w") as out:
        json.dump(document, out, indent=1)
        out.write("\n")
    with open(f"{folder}/{name}.bin", "wb") as out:
        out.write(blob)


if __name__ == "__main__":
    target = sys.argv[sys.argv.index("--") + 1]
    for name in MODELS:
        for fine in (False, True):
            model = make(name, fine)
            write(target, f"{name}_{'near' if fine else 'far'}", model)
            print("BICYCLE %s %s: %d vertices, %d triangles" % (name, "near" if fine else "far", len(model["at"]), len(model["faces"])))
