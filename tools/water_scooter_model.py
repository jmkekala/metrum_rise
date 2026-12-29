# SPDX-License-Identifier: GPL-3.0-or-later

"""VIRI, the two-seat water scooter (docs/vehicles.md). Rebuilds viri.glb and viri_far.glb from nothing.

    blender -b --factory-startup -P tools/water_scooter_model.py -- godot/assets/models/water_scooter

Metres, front at -Y (in the GLBs: Y up, front +Z, the rider's left +X). The origin is on the centre line, at the still
waterline and at the middle of the length: at rest the keel is 0.28 m under it.
One surface, colours in COLOR_0. Our own shape, name and lettering; nothing is loaded from anywhere.

Nodes that move, each about its own axes (as in the GLB):
  steer   the handlebar, about its up axis, which leans back 30 degrees; 25 degrees each way, plus is left
  nozzle  about its up axis; 20 degrees each way, and minus is left (the water has to leave to the left)
  bucket  the reverse bucket, child of the nozzle, about X; 0 is up, -78 degrees is down over the outlet
Empties: seat, foot_l, foot_r, bow_l, bow_r, board on the hull; grip_l, grip_r on steer; jet on nozzle.
"""
import math
import os
import sys

import bmesh
import bpy
from mathutils import Matrix, Vector as V
from mathutils.bvhtree import BVHTree
from mathutils.geometry import tessellate_polygon

SCENE = bpy.context.scene

# What a face is made of, in COLOR_0's alpha as (kind + 1) / 16: water_scooter.gdshader has the same list.
GELCOAT, VINYL, SOFT, STEEL, PLASTIC, CLEAR, PRINT = range(7)
WHITE, HULL, ACCENT = (224, 221, 211, GELCOAT), (52, 60, 66, GELCOAT), (160, 76, 50, GELCOAT)
SADDLE, SADDLE_SIDE, PIPING = (64, 66, 69, VINYL), (44, 46, 48, VINYL), (160, 76, 50, VINYL)
SEAT, SEAT_SIDE, RUBBER, BLACK = (64, 66, 69, PLASTIC), (44, 46, 48, PLASTIC), (40, 41, 42, SOFT), (24, 25, 27, PLASTIC)
GREY, METAL, GLASS, MIRROR = (104, 108, 112, PLASTIC), (158, 161, 163, STEEL), (30, 42, 48, CLEAR), (150, 166, 174, CLEAR)
PALE = (206, 220, 214, PRINT)

STEER_LEAN = math.radians(30)
STEER_AT = V((0, -.47, .79))
STEER_UP = V((0, math.sin(STEER_LEAN), math.cos(STEER_LEAN)))
STEER_FRAME = Matrix.Rotation(-STEER_LEAN, 3, "X")
STEER_RANGE, NOZZLE_RANGE, BUCKET_DOWN = 25, 20, -78
NOZZLE_AT = V((0, 1.500, -.100))
BUCKET_AT = V((0, 1.545, -.100))
SHARP_ANGLE = math.radians(34)
DECK_TREE = None   # the bare hull, for laying things on it


# ---- small mathematics ----

def linear(colour):
    """An sRGB colour of 0 to 255 as linear 0 to 1."""
    return tuple(c / 255 / 12.92 if c < 10.3 else ((c / 255 + .055) / 1.055) ** 2.4 for c in colour[:3])


def smooth(a, b, x):
    """0 before a, 1 after b, softly between."""
    t = min(1, max(0, (x - a) / (b - a)))
    return t * t * (3 - 2 * t)


def curve(*points):
    """A smooth function through (at, value) points that never swings past them (monotone cubic)."""
    xs, ys = zip(*points)
    step = [b - a for a, b in zip(xs, xs[1:])]
    slope = [(b - a) / h for a, b, h in zip(ys, ys[1:], step)]
    tangent = [slope[0]]
    for i in range(1, len(slope)):
        a, b = slope[i - 1], slope[i]
        wa, wb = 2 * step[i] + step[i - 1], step[i] + 2 * step[i - 1]
        tangent.append(0 if a * b <= 0 else (wa + wb) / (wa / a + wb / b))
    tangent.append(slope[-1])

    def value(x):
        if x <= xs[0]:
            return ys[0]
        if x >= xs[-1]:
            return ys[-1]
        i = max(k for k in range(len(step)) if xs[k] <= x)
        h, t = step[i], (x - xs[i]) / step[i]
        return ((1 + 2 * t) * (1 - t) ** 2 * ys[i] + t * (1 - t) ** 2 * h * tangent[i]
                + t * t * (3 - 2 * t) * ys[i + 1] + t * t * (t - 1) * h * tangent[i + 1])
    return value


def through(points, steps):
    """Points along a smooth line through `points` (Catmull-Rom)."""
    p = [V(q) for q in points]
    p = [2 * p[0] - p[1]] + p + [2 * p[-1] - p[-2]]
    line = []
    for a, b, c, d in zip(p, p[1:], p[2:], p[3:]):
        for k in range(steps):
            t = k / steps
            line.append(.5 * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t * t + (3 * b - a - 3 * c + d) * t ** 3))
    return line + [p[-2]]


def circle(r, n):
    return [(r * math.cos(k * math.tau / n), r * math.sin(k * math.tau / n)) for k in range(n)]


def rounded(w, h, r, n):
    """A rounded rectangle, counter-clockwise, n steps in each corner."""
    r = min(r, w / 2 - 1e-4, h / 2 - 1e-4)
    corners = ((1, 1), (-1, 1), (-1, -1), (1, -1))
    return [(sx * (w / 2 - r) + r * math.cos(a), sy * (h / 2 - r) + r * math.sin(a))
            for q, (sx, sy) in enumerate(corners) for a in [math.pi / 2 * (q + k / n) for k in range(n + 1)]]


# ---- building parts ----

def material():
    if "viri" in bpy.data.materials:
        return bpy.data.materials["viri"]
    m = bpy.data.materials.new("viri")
    m.use_nodes = True
    m.use_backface_culling = True
    shader = m.node_tree.nodes["Principled BSDF"]
    shader.inputs["Roughness"].default_value = .45
    tint = m.node_tree.nodes.new("ShaderNodeVertexColor")
    tint.layer_name = "Color"
    m.node_tree.links.new(tint.outputs[0], shader.inputs["Base Color"])
    return m


class Part:
    """One node of the model, put together of closed solids."""

    def __init__(self, name, at=V(), turn=None, parent=None):
        self.name, self.parent = name, parent
        self.frame = Matrix.Translation(at) @ (turn.to_4x4() if turn else Matrix())
        self.bm = bmesh.new()
        self.colour = self.bm.faces.layers.int.new("colour")
        self.colours = []

    def face(self, verts, colour):
        if colour not in self.colours:
            self.colours.append(colour)
        f = self.bm.faces.new(verts)
        f[self.colour] = self.colours.index(colour)
        return f

    def loft(self, rings, colour, closed=False, close_colour=None):
        """A skin over rings of points. `colour` may be a function of (ring, point)."""
        pick = colour if callable(colour) else lambda i, k: colour
        rows = [[self.bm.verts.new(p) for p in ring] for ring in rings]
        n, faces = len(rows[0]), []
        for i, (a, b) in enumerate(zip(rows, rows[1:] + (rows[:1] if closed else []))):
            for k in range(n):
                j = (k + 1) % n
                faces.append(self.face((a[k], a[j], b[j], b[k]), pick(i, k)))
        if not closed:
            for i, row in ((0, rows[0]), (len(rows) - 2, rows[-1])):
                flat = flatten([v.co for v in row])
                for t in tessellate_polygon([flat]):
                    faces.append(self.face([row[q] for q in t], close_colour or pick(i, 0)))
        bmesh.ops.recalc_face_normals(self.bm, faces=faces)
        return faces

    def sweep(self, points, section, colour, side=V((1, 0, 0))):
        """A section of (across, along the normal) carried along points; a list of sections gives each point its own."""
        points, rings = [V(p) for p in points], []
        for i, p in enumerate(points):
            along = (points[min(i + 1, len(points) - 1)] - points[max(i - 1, 0)]).normalized()
            u = (side - along * side.dot(along)).normalized()
            w = along.cross(u)
            rings.append([p + u * a + w * b for a, b in (section[i] if isinstance(section[0], list) else section)])
        self.loft(rings, colour)

    def rod(self, a, b, r, colour, n=12, r2=None):
        a, b = V(a), V(b)
        side = V((0, 0, 1)) if abs((b - a).normalized().z) < .9 else V((1, 0, 0))
        self.sweep([a, b], [circle(r, n), circle(r if r2 is None else r2, n)], colour, side)

    def lathe(self, at, profile, colour, n):
        """A closed profile of (along Y, radius) turned about the Y axis through `at`."""
        at = V(at)
        self.loft([[at + V((r * math.cos(a), y, r * math.sin(a))) for y, r in profile]
                   for a in [k * math.tau / n for k in range(n)]], colour, closed=True)

    def box(self, at, size, colour, r=.004, turn=None, n=2):
        """A box with rounded upright corners and a small chamfer above and below."""
        turn, at = turn or Matrix.Identity(3), V(at)
        outline = rounded(size[0], size[1], r, n)
        e, h = min(r, size[2] / 3), size[2] / 2
        fx, fy = 1 - 2 * e * .7 / size[0], 1 - 2 * e * .7 / size[1]
        levels = ((fx, fy, -h), (1, 1, -h + e), (1, 1, h - e), (fx, fy, h))
        self.loft([[at + turn @ V((x * a, y * b, z)) for x, y in outline] for a, b, z in levels], colour)

    def done(self):
        mesh = bpy.data.meshes.new(self.name)
        self.bm.normal_update()
        self.bm.to_mesh(mesh)
        tint = mesh.color_attributes.new("Color", "BYTE_COLOR", "CORNER")
        for polygon, i in zip(mesh.polygons, [f[self.colour] for f in self.bm.faces]):
            for corner in polygon.loop_indices:
                tint.data[corner].color = (*linear(self.colours[i]), (self.colours[i][3] + 1) / 16)
        self.bm.free()
        mesh.transform(self.frame.inverted())
        mesh.polygons.foreach_set("use_smooth", [True] * len(mesh.polygons))
        mesh.set_sharp_from_angle(angle=SHARP_ANGLE)
        mesh.materials.append(material())
        return place(bpy.data.objects.new(self.name, mesh), self.frame, self.parent)


def flatten(points):
    """Points of a flat ring as 2D points in their own plane."""
    normal = V()
    for a, b in zip(points, points[1:] + points[:1]):
        normal += (a - points[0]).cross(b - points[0])
    turn = normal.rotation_difference(V((0, 0, 1)))
    return [V((*(turn @ (p - points[0])).xy, 0)) for p in points]


def place(thing, frame, parent):
    SCENE.collection.objects.link(thing)
    thing.parent = parent
    thing.matrix_basis = (parent.matrix_world.inverted() if parent else Matrix()) @ frame
    bpy.context.view_layer.update()
    return thing


def empty(name, at, parent):
    thing = bpy.data.objects.new(name, None)
    thing.empty_display_size = .05
    return place(thing, Matrix.Translation(at), parent)


# ---- the hull and deck: one closed skin over long lines from bow to stern ----

KEEL_Z = curve((-1.64, .365), (-1.61, .29), (-1.53, .15), (-1.38, -.02), (-1.12, -.17), (-.8, -.25), (-.4, -.28), (1.5, -.28))
CHINE_X = curve((-1.64, .02), (-1.5, .10), (-1.3, .20), (-1.0, .32), (-.6, .425), (0, .48), (.6, .492), (1.5, .482))
CHINE_Z = curve((-1.64, .378), (-1.5, .25), (-1.3, .125), (-1.0, .015), (-.6, -.06), (0, -.095), (1.5, -.105))
EDGE_X = curve((-1.64, .045), (-1.625, .105), (-1.585, .17), (-1.5, .255), (-1.35, .35), (-1.1, .45), (-.8, .525), (-.4, .575), (.1, .592), (.7, .592), (1.2, .575), (1.5, .55))
EDGE_Z = curve((-1.64, .405), (-1.2, .345), (-.6, .28), (0, .232), (.6, .205), (1.5, .165))
RIM_Z = curve((-1.64, .447), (-1.45, .475), (-1.15, .49), (-.8, .475), (-.4, .42), (0, .365), (.5, .325), (.9, .295), (1.2, .228), (1.5, .200))
RIM_WIDTH = curve((-1.64, .012), (-1.4, .04), (-.7, .065), (.8, .07), (1.2, .06), (1.5, .05))
CROWN_Z = curve((-1.64, .455), (-1.5, .52), (-1.3, .57), (-1.1, .61), (-.9, .645), (-.6, .66))
FLOOR_Z = curve((-.7, .175), (-.2, .145), (.6, .145), (1.2, .172), (1.5, .176))
POST_FOOT_X = curve((-.6, .285), (-.4, .262), (0, .245), (.7, .25), (1.05, .235), (1.2, .20))
POST_TOP_X = curve((-.6, .225), (-.4, .205), (0, .205), (.7, .215), (1.05, .19), (1.2, .15))
POST_Z = curve((-.6, .575), (-.5, .55), (-.36, .485), (-.15, .43), (.5, .425), (1.0, .47), (1.06, .41), (1.15, .22), (1.2, .172), (1.5, .176))

# where the long lines are in a section
LINE_TUNNEL, LINE_CHINE, LINE_EDGE, LINE_RIM = 2, 10, 14, 18
LINE_FLOOR_OUT, LINE_FLOOR_IN, LINE_TOP = 23, 24, 29
FAR_LINES = (0, 10, 13, 14, 17, 21, 23, 24, 27, 29)

STATIONS = (-1.64, -1.625, -1.595, -1.55, -1.49, -1.42, -1.33, -1.22, -1.1, -.97, -.87, -.80, -.75,
            -.705, -.665, -.625, -.585, -.545, -.505, -.47, -.38, -.22, 0, .35, .70, .72, .82, .92, 1.02, 1.05,
            1.09, 1.12, 1.15, 1.20, 1.215, 1.28, 1.36, 1.44, 1.5)
FAR_STATIONS = (-1.64, -1.57, -1.38, -1.05, -.70, -.48, .3, .98, 1.18, 1.5)


def half_section(y, plain=False):
    """The right half of the hull and deck across at y, from the keel to the middle of the top."""
    keel, chine_x, chine_z = KEEL_Z(y), CHINE_X(y), CHINE_Z(y)
    size = min(1, chine_x / .4)
    bottom = lambda x: keel + (chine_z - keel) * x / chine_x
    # the water intake is a shallow hollow under the keel, the pump sits in a tunnel open to the stern
    half = min(chine_x * .3, .11 if y < 1.18 else .165)
    hollow = 0
    if .71 < y < 1.06:
        hollow = .10 * smooth(1.06, .90, y) if y > .9 else .10
    if y > 1.21:
        hollow = .36
    if plain:
        hollow = 0
    line = [(0, keel + hollow), (half - .006 * size, bottom(half) + max(0, hollow - bottom(half) + keel)), (half, bottom(half))]
    # two strakes on each side: a flat step, sharp at its outer edge
    for part in (.52, .76):
        x, w = chine_x * part, .034 * size
        line += [(x, bottom(x)), (x + w, bottom(x) - .002), (x + w + .003 * size, bottom(x + w))]
    line += [(chine_x, chine_z), (chine_x + .032 * size, chine_z - .002)]
    # the side, hollow at the bow and nearly straight at the stern, up to the rubbing strake
    edge_x, edge_z = EDGE_X(y), EDGE_Z(y)
    low, high = V(line[-1]), V((edge_x - .010, edge_z - .032))
    flare = .10 * smooth(-.4, -1.3, y) * smooth(-1.64, -1.4, y) - .012
    for t in (.3, .6, .85):
        p = low.lerp(high, t)
        line.append((p.x - flare * math.sin(math.pi * t) * .5, p.y))
    line += [tuple(high), (edge_x + .010, edge_z - .022), (edge_x + .010, edge_z + .018), (edge_x - .012, edge_z + .028)]
    # the rim round the deck
    rim, width = RIM_Z(y), RIM_WIDTH(y)
    out = edge_x - .012 - .3 * width
    line += [(edge_x - .012 - .06 * width, edge_z + .028 + .6 * (rim - edge_z - .028)), (out, rim - .10 * width), (out - .35 * width, rim), (out - width, rim - .08 * width)]
    inner, inner_z = line[-1]
    # before the feet the deck is a crowned bow, behind them two footwells beside the post under the saddle
    bow = [(inner * (1 - q), inner_z + (CROWN_Z(y) - inner_z) * math.sin(q * math.pi / 2) ** .9) for q in (.08, .17, .30, .42, .55, .68, .84, 1)]
    floor, foot, top, post = FLOOR_Z(y), POST_FOOT_X(y), POST_TOP_X(y), POST_Z(y)
    outer = inner - .045
    well = [(inner - .012, inner_z - .35 * (inner_z - floor)), (outer, floor), (foot + .02, floor), (foot, floor + .12 * (post - floor)),
            (foot + (top - foot) * .6, floor + .6 * (post - floor)), (top, post - .05 * (post - floor)), (top * .5, post), (0, post)]
    w = smooth(-.80, -.47, y)
    return line + [(a + (c - a) * w, b + (d - b) * w) for (a, b), (c, d) in zip(bow, well)]


def on_deck(y, x, z):
    """Leans the stern back: the deck reaches further than the bottom."""
    return V((x, y + .22 * (z + .28) * smooth(1.22, 1.5, y), z))


def hull_ring(y, lines=None):
    half = half_section(y, plain=bool(lines))
    half = [half[i] for i in lines] if lines else half
    return [on_deck(y, x, z) for x, z in half] + [on_deck(y, -x, z) for x, z in half[-2:0:-1]]


def hull_colour(stations, lines):
    def pick(ring, point):
        n = len(lines)
        i = lines[point if point < n - 1 else 2 * n - 3 - point]
        y = stations[ring]
        if i < LINE_TUNNEL and y >= .70 and len(lines) > LINE_TOP:
            return BLACK
        if i < LINE_CHINE + 3:
            return HULL
        if i < LINE_EDGE:
            return ACCENT
        if i < LINE_EDGE + 3:
            return BLACK
        if len(lines) < LINE_TOP and (i == LINE_FLOOR_OUT and y > -.6 or i >= LINE_FLOOR_OUT and y > 1.1):
            return RUBBER   # the far one has no mats, only their colour
        return WHITE
    return pick


def add_hull(part, far=False):
    stations = FAR_STATIONS if far else STATIONS
    lines = FAR_LINES if far else tuple(range(LINE_TOP + 1))
    part.loft([hull_ring(y, lines if far else None) for y in stations], hull_colour(stations, lines), close_colour=HULL)


# ---- the saddle and the cowl: soft bodies over the deck ----

def soft_ring(y, w, top_w, low, top, steps, r=.08, power=.62):
    """A body's section: sides that lean in, a rounded crown. Returns points from the low middle, right, over, left."""
    r = min(r, (top - low) * .6)
    half = [(0, low), (w * .9, low), (w, low + .018), (w + (top_w - w) * .55, low + .018 + (top - r - low - .018) * .5)]
    for k in range(steps + 1):
        a = k * math.pi / 2 / steps
        half.append((top_w * max(0, math.cos(a)) ** power if k < steps else 0, top - r + r * math.sin(a) ** power))
    return [V((x, y, z)) for x, z in half] + [V((-x, y, z)) for x, z in half[-2:0:-1]]


SADDLE_TOP = curve((-.40, .60), (-.30, .622), (-.1, .605), (.15, .578), (.40, .583), (.52, .605), (.60, .655), (.70, .682), (.90, .69), (1.02, .682), (1.09, .655), (1.115, .60))
SADDLE_W = curve((-.40, .15), (-.25, .175), (.1, .215), (.4, .232), (.8, .222), (1.03, .20), (1.09, .17), (1.115, .12))
SADDLE_TOP_W = curve((-.40, .09), (-.25, .115), (.1, .16), (.4, .19), (.8, .175), (1.03, .15), (1.09, .125), (1.115, .09))
SADDLE_LOW = curve((-.4, .455), (-.15, .40), (.5, .395), (.95, .445), (1.09, .47), (1.115, .51))
SADDLE_AT = (-.40, -.32, -.20, -.06, .07, .20, .33, .43, .50, .55, .60, .65, .71, .82, .94, 1.01, 1.05, 1.08, 1.1, 1.115)

COWL_TOP = curve((-1.45, .47), (-1.40, .545), (-1.3, .605), (-1.1, .685), (-.9, .755), (-.72, .805), (-.6, .805), (-.5, .765), (-.4, .69), (-.33, .625), (-.27, .56))
COWL_LOW = curve((-.80, .42), (-.62, .53), (-.5, .52), (-.33, .465), (-.27, .47))
COWL_W = curve((-1.45, .03), (-1.40, .08), (-1.3, .135), (-1.1, .205), (-.9, .255), (-.72, .268), (-.6, .248), (-.5, .226), (-.33, .165), (-.27, .13))
COWL_TOP_W = curve((-1.45, .015), (-1.3, .075), (-1.1, .13), (-.9, .175), (-.7, .195), (-.5, .160), (-.33, .10), (-.27, .07))
COWL_AT = (-1.45, -1.42, -1.37, -1.28, -1.16, -1.03, -.90, -.79, -.71, -.64, -.58, -.52, -.46, -.40, -.33, -.27)


def add_saddle(part, far=False):
    steps = 2 if far else 7
    at = (-.40, .15, .50, .64, 1.0, 1.115) if far else SADDLE_AT

    def pick(ring, point):
        n = steps + 5
        i = point if point < n - 1 else 2 * n - 3 - point
        if far:
            return SADDLE if i > 3 else SADDLE_SIDE
        return SADDLE_SIDE if i < 6 else PIPING if i == 6 else SADDLE
    part.loft([soft_ring(y, SADDLE_W(y), SADDLE_TOP_W(y), SADDLE_LOW(y), SADDLE_TOP(y), steps) for y in at], pick, close_colour=SADDLE_SIDE)


def add_cowl(part, far=False):
    steps = 2 if far else 6
    at = (-1.42, -1.1, -.72, -.58, -.30) if far else COWL_AT

    def pick(ring, point):
        n = steps + 5
        i = point if point < n - 1 else 2 * n - 3 - point
        return HULL if i <= 3 else SEAT_SIDE if at[ring] >= -.60 else ACCENT
    part.loft([soft_ring(y, COWL_W(y), COWL_TOP_W(y), .42 if far else COWL_LOW(y), COWL_TOP(y), steps, .11, .75) for y in at], pick, close_colour=SEAT_SIDE)


def add_screen(part, far=False):
    """The small smoked windscreen, a bent plate that grows out of the cowl."""
    n, rings = 2 if far else 10, []
    for h in ((0, 1) if far else (0, .35, .7, .92, 1)):
        w = .205 - .06 * h ** 2.2
        at = lambda x, back: V((x * w, -.835 + .19 * h - .02 * h * h + .115 * x * x + back, .69 + .245 * h - .075 * h * h * x * x))
        across = [2 * k / n - 1 for k in range(n + 1)]
        rings.append([at(x, 0) for x in across] + [at(x * .97, .009) for x in across[::-1]])
    part.loft(rings, GLASS)


# ---- the small things ----

def add_mats(part):
    """Ribbed mats in the footwells and on the boarding deck."""
    for side in (-1, 1):
        rings = []
        for y in [-.44 + 1.52 * k / 14 for k in range(15)]:
            line = half_section(y)
            out, inn, z = line[LINE_FLOOR_OUT][0] - .012, line[LINE_FLOOR_IN][0] + .006, line[LINE_FLOOR_OUT][1]
            rings.append([V((side * x, y, z + h)) for x, h in ((out, -.01), (out, .005), (out - .004, .008), (inn + .004, .008), (inn, .005), (inn, -.01))])
        part.loft(rings, RUBBER)
        for k in range(14):
            y = -.41 + k * .108
            line = half_section(y)
            out, inn, z = line[LINE_FLOOR_OUT][0] - .024, line[LINE_FLOOR_IN][0] + .018, line[LINE_FLOOR_OUT][1] + .0085
            low, high = V((side * inn, y - .012, z)), V((side * out, y + .012, z))
            part.sweep([low, high], [(-.007, -.003), (.007, -.003), (.004, .004), (-.004, .004)], GREY, side=V((0, 1, 0)))
    rings = []
    for y in (1.215, 1.23, 1.35, 1.44, 1.462):
        w = .41 if 1.22 < y < 1.45 else .39
        z = FLOOR_Z(y)
        rings.append([on_deck(y, x, z + h) for x, h in ((-w, -.01), (-w, .005), (-w + .004, .008), (w - .004, .008), (w, .005), (w, -.01))])
    part.loft(rings, RUBBER)
    for k in range(7):
        y = 1.24 + k * .033
        a, b = on_deck(y, -.385, FLOOR_Z(y) + .0085), on_deck(y, .385, FLOOR_Z(y) + .0085)
        part.sweep([a, b], [(-.007, -.003), (.007, -.003), (.004, .004), (-.004, .004)], GREY, side=V((0, 1, 0)))


def add_bumper(part):
    """The soft bumper round the bow, over the rubbing strake."""
    right = [V((EDGE_X(y) + .004 - .016 * smooth(-1.34, -1.22, y), y - (.012 if y < -1.6 else 0), EDGE_Z(y) - .002)) for y in (-1.22, -1.3, -1.4, -1.48, -1.54, -1.585, -1.615, -1.635)]
    path = right + [V((0, -1.658, .403))] + [V((-p.x, p.y, p.z)) for p in right[::-1]]
    grow = [.35, .7, .95, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, .95, .7, .35]
    part.sweep(path, [rounded(.044 * g, .084 * g, .02 * g, 2) for g in grow], RUBBER, side=V((0, -1, 0)))


def side_x(y, z):
    """How far out the hull's side is at y and z."""
    line = half_section(y)[LINE_CHINE:LINE_EDGE + 1]
    for (a, b), (c, d) in zip(line, line[1:]):
        if b <= z <= d:
            return a + (c - a) * (z - b) / (d - b)
    return line[0][0] if z < line[0][1] else line[-1][0]


def add_sponsons(part):
    for side in (-1, 1):
        rings = []
        for y, size in ((.66, .12), (.72, .42), (.82, .78), (.96, 1), (1.32, 1), (1.42, .9), (1.465, .62)):
            x, z = side_x(y, -.02), -.028
            rings.append([V((side * (x + a * size), y, z + b * size)) for a, b in ((-.03, .05), (.022, .05), (.044, .036), (.048, .0), (.046, -.052), (.030, -.058), (.012, -.04), (-.03, -.04))])
        part.loft(rings, SEAT)


def add_letters(part, hull_tree):
    """VIRI on both sides, drawn here as slanted bars and laid on the hull."""
    t = .23   # a stroke's width in letter heights
    v = [[(0, 1), (.25, 1), (.41, .34), (.57, 1), (.82, 1), (.53, 0), (.29, 0)]]
    i = [[(0, 0), (t, 0), (t, 1), (0, 1)]]
    arc = [(.42 + .30 * math.cos(a), .69 + .31 * math.sin(a)) for a in [math.pi / 2 - k * math.pi / 8 for k in range(9)]]
    inner = [(.42 + .085 * math.cos(a), .69 + .10 * math.sin(a)) for a in [math.pi / 2 - k * math.pi / 8 for k in range(9)]]
    r = [[(0, 0), (t, 0), (t, 1), (0, 1)]]
    r += [[(t, 1), (t, .79), inner[0], arc[0]], [(t, .59), (t, .38), arc[-1], inner[-1]]]
    r += [[inner[k], inner[k + 1], arc[k + 1], arc[k]] for k in range(8)]
    r += [[(.30, .38), (.50, .38), (.76, 0), (.50, 0)]]
    word, x = [], 0
    for letter, width in ((v, .82), (i, t), (r, .76), (i, t)):
        word += [[(a + x, b) for a, b in piece] for piece in letter]
        x += width + .17
    size, slant, length = .098, .22, x - .17
    for side in (-1, 1):
        for piece in word:
            corners = []
            for a, b in piece:
                along = (a - length / 2 + b * slant) * size
                y, z = .30 + side * along, .017 + b * size
                hit = hull_tree.ray_cast(V((side * 2, y, z)), V((-side, 0, 0)))[0]
                corners.append(part.bm.verts.new(hit + V((side * .003, 0, 0))))
            f = part.face(corners, WHITE)
            f.normal_update()
            if f.normal.x * side < 0:
                f.normal_flip()


def add_stern(part):
    """The grab handle, the pump, the ride plate, the intake's bars and the eyes for a rope."""
    path = through([(-.13, 1.03, .50), (-.150, 1.11, .515), (-.135, 1.185, .545), (-.06, 1.205, .56), (.06, 1.205, .56), (.135, 1.185, .545), (.150, 1.11, .515), (.13, 1.03, .50)], 2)
    part.sweep(path, circle(.0135, 8), METAL, side=V((0, 0, 1)))
    # a dark lid over the box under the passenger
    turn = Matrix.Rotation(math.radians(-70), 3, "X")
    part.loft([[V((0, 1.099, .335)) + turn @ V((a * f, b * f, h)) for a, b in rounded(.24, .125, .035, 4)] for f, h in ((1, -.03), (1, .004), (.95, .010))], HULL)
    x, y, z = NOZZLE_AT
    part.lathe((x, 0, z), [(1.20, .0), (1.20, .118), (1.36, .118), (1.38, .110), (1.43, .062), (1.515, .044), (1.515, .036), (1.47, .035), (1.47, .0)][1:-1], GREY, 20)
    part.rod((x, 1.46, z), (x, 1.475, z), .044, BLACK, 20)
    part.lathe((x, 0, z), [(1.335, .112), (1.335, .124), (1.355, .124), (1.355, .112)], METAL, 20)
    part.box((0, 1.375, -.222), (.308, .33, .018), GREY, .02)
    for k in range(3):
        part.box(((k - 1) * .09, 1.375, -.233), (.012, .29, .014), GREY, .003)
    for k in range(5):
        a = (k - 2) * .038
        at = KEEL_Z(.9) + (CHINE_Z(.9) - KEEL_Z(.9)) * abs(a) / CHINE_X(.9)
        part.rod((a, .705, at + .012), (a, 1.055, at + .012), .0055, METAL, 6)
    part.box((0, .88, KEEL_Z(.9) + .020), (.19, .012, .012), METAL, .003)
    for s in (-1, 1):   # eyes for a rope, at the stern
        c = on_deck(1.5, s * .36, .06)
        part.sweep(through([c + V((-.022, -.01, 0)), c + V((-.016, .022, 0)), c + V((.016, .022, 0)), c + V((.022, -.01, 0))], 2), circle(.005, 6), METAL, side=V((0, 0, 1)))
    c = V((0, -1.585, .235))
    part.sweep(through([c + V((0, .02, .030)), c + V((0, -.024, .020)), c + V((0, -.020, -.018)), c + V((0, .03, -.026))], 2), circle(.006, 6), METAL)


def add_plate(part, x, y, outline, colour, height):
    """A thin plate laid on the bow's skin, its outline as (x, y) round the place."""
    ground = lambda u, v: DECK_TREE.ray_cast(V((u, v, 2)), V((0, 0, -1)))[0]
    normal = DECK_TREE.ray_cast(V((x, y, 2)), V((0, 0, -1)))[1]
    foot = [ground(x + a, y + b) for a, b in outline]
    middle = ground(x, y)
    part.loft([[p - normal * .012 for p in foot], [p + normal * height * .6 for p in foot],
               [middle + (p - middle) * .93 + normal * height for p in foot]], colour)


def add_cockpit(part):
    """The display, the mirrors and the cap of the tank."""
    turn = Matrix.Rotation(math.radians(-38), 3, "X") @ Matrix.Rotation(math.pi, 3, "Z")
    at = V((0, -.625, .838))
    part.box(at, (.190, .098, .036), BLACK, .016, turn, 3)
    face = lambda u, v, h=.0195: at + turn @ V((u, v, h))
    part.box(face(0, 0, .0185), (.158, .070, .004), GLASS, .008, turn, 2)
    for k in range(6):   # a row of revs over two plain fields
        part.box(face(-.055 + k * .022, .020, .0212), (.016, .009 + k * .0014, .003), PALE if k < 4 else ACCENT, .001, turn, 1)
    part.box(face(-.030, -.010, .0212), (.060, .026, .003), PALE, .003, turn, 1)
    part.box(face(.040, -.003, .0212), (.044, .008, .003), PALE, .002, turn, 1)
    part.box(face(.040, -.018, .0212), (.044, .008, .003), GREY, .002, turn, 1)
    for s in (-1, 1):
        part.sweep(through([(s * .20, -.86, .66), (s * .27, -.84, .725), (s * .335, -.80, .765)], 4), rounded(.070, .024, .010, 2), SEAT_SIDE, side=V((0, 1, 0)))
        look = Matrix.Rotation(s * math.radians(10), 3, "Z") @ Matrix.Rotation(math.radians(-82), 3, "X")
        c = V((s * .375, -.775, .800))
        outline = [(x + .10 * y * s, y) for x, y in rounded(.160, .078, .030, 3)]
        levels = ((.45, -.052), (.80, -.036), (1, 0), (1, .012), (.93, .016))
        part.loft([[c + look @ V((a * f, b * f, h)) for a, b in outline] for f, h in levels], HULL)
        part.loft([[c + look @ V((a * .88, b * .84, h)) for a, b in outline] for h in (.010, .0178)], MIRROR)
    add_plate(part, .375, -.83, circle(.034, 14), SEAT_SIDE, .010)
    for s in (-1, 1):   # three slits for air on each side of the bow
        for k in range(3):
            y = -1.13 + k * .062
            slit = [(a, b) for a, b in rounded(.115, .024, .010, 1)]
            slit = [(a * .92 + b * .4, b - a * .5) for a, b in slit]
            add_plate(part, s * (.262 + k * .012), y, [(a * s, b) for a, b in slit][::s], BLACK, .003)


def build_steer(root, far=False):
    part = Part("steer", STEER_AT, STEER_FRAME, root)
    hub = STEER_AT + STEER_UP * .070
    points = [(-.405, .140, .022), (-.25, .080, .030), (-.16, .016, .018), (-.08, 0, .002), (.08, 0, .002), (.16, .016, .018), (.25, .080, .030), (.405, .140, .022)]
    points = [hub + V(p) for p in points]
    if far:
        part.sweep([points[0], points[2], points[5], points[7]], circle(.022, 4), BLACK, side=V((0, 0, 1)))
        return part.done()
    part.rod(STEER_AT + STEER_UP * -.030, hub, .030, BLACK, 18, .034)
    part.sweep(through(points, 2), circle(.0125, 8), HULL, side=V((0, 0, 1)))
    # the pad over the middle, a soft lump with an accent plate
    pad = [(-.034, .60), (-.026, .92), (-.004, 1), (.016, .94), (.027, .74)]
    outline = rounded(.215, .098, .034, 4)
    part.loft([[hub + STEER_FRAME @ V((x * f, y * f + .004, z + .012)) for x, y in outline] for z, f in pad], SEAT_SIDE)
    part.box(hub + STEER_FRAME @ V((0, .004, .0395)), (.110, .040, .005), ACCENT, .012, STEER_FRAME, 3)
    for s in (-1, 1):
        inner, end = points[1 if s < 0 else 6], points[0 if s < 0 else 7]
        d = (end - inner).normalized()
        start = inner + d * .025
        part.rod(start, end + d * .002, .0165, RUBBER, 12)
        for k in range(6):
            part.rod(start + d * (.014 + k * .019), start + d * (.023 + k * .019), .0180, BLACK, 10)
        for a in (start - d * .006, end - d * .003):
            part.rod(a, a + d * .009, .0225, SEAT_SIDE, 10)
        # the switches on the left, the throttle housing on the right, a lever before each grip
        part.rod(start - d * .046, start - d * .008, .0245, SEAT_SIDE, 12)
        pivot = start - d * .030
        lever = [pivot + V((0, -.018, -.004)), pivot + d * .020 + V((0, -.050, -.006)), pivot + d * .065 + V((0, -.056, -.007)), pivot + d * .115 + V((0, -.048, -.008))]
        part.sweep(through(lever, 2), rounded(.016, .010, .004, 2), GREY, side=V((0, 0, 1)))
        for k in range(2):
            part.rod(pivot + d * (.013 * (k * 2 - 1)) + V((0, .010, .015)), pivot + d * (.013 * (k * 2 - 1)) + V((0, .015, .027)), .006, ACCENT if s > 0 and k else PALE, 6)
    return part.done()


def build_nozzle(root):
    part = Part("nozzle", NOZZLE_AT, None, root)
    x, y, z = NOZZLE_AT
    part.lathe((x, 0, z), [(1.488, .066), (1.488, .073), (1.505, .073), (1.515, .070), (1.60, .058), (1.645, .054), (1.645, .046), (1.60, .048), (1.53, .064)], METAL, 20)
    for s in (-1, 1):   # the pins the bucket hangs on
        part.rod((s * .064, BUCKET_AT.y, z), (s * .0725, BUCKET_AT.y, z), .012, GREY, 10)
    return part.done()


def build_bucket(nozzle):
    """A curved scoop on two cheeks. It rests over the nozzle and swings down behind the outlet."""
    part = Part("bucket", BUCKET_AT, None, nozzle)
    span = [math.radians(a) for a in (36, 48, 60, 72, 84, 96, 108, 118)]
    rings = []
    for a in span:
        section = []
        for t in [k / 6 * 2 - 1 for k in range(7)]:
            section.append((t * .088, .146 - .016 * t * t))
        section += [(q * .97, r - .008) for q, r in section[::-1]]
        rings.append([BUCKET_AT + V((x, r * math.cos(a), r * math.sin(a))) for x, r in section])
    part.loft(rings, ACCENT)
    for s in (-1, 1):
        outline = [(.016 * math.cos(a), .016 * math.sin(a)) for a in [math.radians(q) for q in (150, 190, 230, 270, 310, 350)]]
        outline += [(.127 * math.cos(a), .127 * math.sin(a)) for a in [math.radians(q) for q in (44, 58, 72, 86, 100, 112)]]
        part.loft([[BUCKET_AT + V((x, a, b)) for a, b in outline] for x in (s * .0735, s * .0805)], GREY)
        part.rod(BUCKET_AT + V((s * .079, 0, 0)), BUCKET_AT + V((s * .086, 0, 0)), .010, METAL, 10)
    return part.done()


# ---- the whole craft ----

def viri():
    hull = Part("viri")
    add_hull(hull)
    global DECK_TREE
    hull_tree = DECK_TREE = BVHTree.FromBMesh(hull.bm)
    for add in (add_saddle, add_cowl, add_screen, add_mats, add_bumper, add_sponsons, add_stern, add_cockpit):
        add(hull)
    add_letters(hull, hull_tree)
    root = hull.done()
    steer = build_steer(root)
    nozzle = build_nozzle(root)
    build_bucket(nozzle)
    grip = STEER_AT + STEER_UP * .070 + V((.340, .115, .025))
    empty("seat", (0, .29, .69), root)
    empty("board", (0, 1.40, .185), root)
    empty("jet", (0, 1.645, NOZZLE_AT.z), nozzle)
    for name, s in (("l", 1), ("r", -1)):
        empty("grip_" + name, (s * grip.x, grip.y, grip.z), steer)
        empty("foot_" + name, (s * .365, .02, .155), root)
        empty("bow_" + name, (s * (side_x(-.55, 0) + .01), -.55, 0), root)
    return root


def viri_far():
    part = Part("viri_far")
    for add in (add_hull, add_saddle, add_cowl, add_screen):
        add(part, far=True)
    part.rod((0, 1.36, NOZZLE_AT.z), (0, 1.645, NOZZLE_AT.z), .10, GREY, 6, .06)
    root = part.done()
    build_steer(root, far=True)
    return root


def tree(thing):
    return [thing] + thing.children_recursive


def export(root, path):
    for thing in SCENE.objects:
        thing.select_set(thing in tree(root))
    bpy.context.view_layer.objects.active = root
    bpy.ops.export_scene.gltf(filepath=path, use_selection=True, export_animations=False, export_vertex_color="ACTIVE")
    meshes = [q for q in tree(root) if q.type == "MESH"]
    points = [q.matrix_world @ v.co for q in meshes for v in q.data.vertices]
    size = [round(max(p[i] for p in points) - min(p[i] for p in points), 3) for i in range(3)]
    counts = {q.name: sum(len(p.vertices) - 2 for p in q.data.polygons) for q in meshes}
    print("MODEL", os.path.basename(path), sum(counts.values()), "triangles", counts, "size", size)


def clear():
    for thing in list(SCENE.objects):
        bpy.data.objects.remove(thing)


if __name__ == "__main__":
    folder = os.path.abspath(sys.argv[sys.argv.index("--") + 1]) if "--" in sys.argv else os.getcwd()
    for build, name in ((viri, "viri"), (viri_far, "viri_far")):
        clear()
        export(build(), os.path.join(folder, name + ".glb"))
