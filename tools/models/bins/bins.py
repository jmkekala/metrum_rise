# SPDX-License-Identifier: GPL-3.0-or-later
"""The two bins a garbage truck empties: 240 litres on two wheels, 660 on four castors.

Metres; front (the rim the lift catches) at -Y, origin on the ground at the plan centre.
Each has a body and a lid, whose hinge line is printed. `low` makes a far version of one.

    Blender -b --factory-startup -P bins.py
"""
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.dont_write_bytecode = True
import bpy
bpy.ops.wm.read_factory_settings(use_empty=True)
from kit import *

PLASTIC = {
    "green": mat("bin_green", (44, 82, 58), .48),
    "brown": mat("bin_brown", (66, 50, 40), .52),
    "grey": mat("bin_grey", (58, 62, 65), .50),
}
rubber = mat("tyre", (26, 26, 27), .9)
hub = mat("trim_black", (40, 41, 43), .6)
zinc = mat("alu_galv", (156, 160, 163), .4, .7)
label = mat("white", (222, 222, 216), .5)
ink = mat("plate_ink", (24, 26, 26), .6)
WORD = {"green": "SEKA", "grey": "SEKA", "brown": "BIO"}


def ring(w, d, z, r, y=0, n=4):
    return [V((a, b, z)) for a, b in rr(-w / 2, y - d / 2, w / 2, y + d / 2, r, n)]


def shell(part, levels, m, n):
    """A tub from (width, depth, height, corner radius, y) levels, open or closed at the ends."""
    part.rings([ring(w, d, z, r, y, n) for w, d, z, r, y in levels], m)


def gusset(part, x, y, z, size, m, along="x"):
    """The triangular web under a rim."""
    if along == "x":
        part.ext([(y, z), (y + size * .62, z), (y + size * .62, z - size)], "x", x - .005, x + .005, m, 0)
    else:
        s = 1 if x > 0 else -1
        part.ext([(x, z), (x - s * size * .62, z), (x - s * size * .62, z - size)], "y", y - .005, y + .005, m, 0)


def lid_surface(part, w, d, y, z, rise, m, n, back, lip):
    """A domed lid with a rolled skirt, a raised field and a pull edge at the front."""
    def dome(a, b):
        u, v = 2 * a / w, 2 * (b - y) / d
        field = 1 / (1 + math.exp((max(abs(u) * 1.0, abs(v)) - .74) * 60))
        return rise * (1 - abs(u) ** 2.6) * (1 - .75 * abs(v) ** 2.6) + .010 * field
    bm = bmesh.new()
    loop = rr(-w / 2, y - d / 2, w / 2, y + d / 2, .055, n)
    shares = (1, .965, .90, .80, .76, .72, .5, .25) if n > 2 else (1, .8, .4)
    rows = []
    for s in shares:
        rows.append([bm.verts.new((a * s, y + (b - y) * s, z + dome(a * s, y + (b - y) * s))) for a, b in loop])
    skirt = [bm.verts.new((a * 1.004, y + (b - y) * 1.004, z - .030)) for a, b in loop]
    under = [bm.verts.new((a * .97, y + (b - y) * .97, z - .030)) for a, b in loop]
    inside = [[bm.verts.new((a * s, y + (b - y) * s, z + dome(a * s, y + (b - y) * s) - .006)) for a, b in loop]
              for s in ((.96, .5) if n > 2 else (.96,))]
    order = inside[::-1] + [under, skirt] + rows
    k = len(loop)
    for A, B in zip(order, order[1:]):
        for i in range(k):
            j = (i + 1) % k
            bm.faces.new([A[i], A[j], B[j], B[i]])
    bm.faces.new(order[0][::-1])
    bm.faces.new(order[-1])
    bmesh.ops.triangulate(bm, faces=[f for f in bm.faces if len(f.verts) > 4])
    part.take(bm, m)
    # pull edge
    part.ext(rounded([(-lip / 2, y - d / 2 + .02), (-lip / 2 + .03, y - d / 2 - .030), (lip / 2 - .03, y - d / 2 - .030),
                      (lip / 2, y - d / 2 + .02)], .02, 3 if n > 2 else 1), "z", z - .014, z - .002, m, .003 if n > 2 else 0, 1)


def wheel(part, x, y, r, w, low):
    n = 12 if low else 28
    s = 1 if x > 0 else -1
    o = (x - s * w / 2, y, r)
    if low:
        part.turn([(0, 0, rubber), (0, r, rubber), (w, r, rubber), (w, r * .62, hub), (w * .8, 0, hub)], o, (s, 0, 0), rubber, n)
        return
    part.turn([(0, 0, hub), (.006, r * .62, hub), (0, r * .66, rubber), (0, r * .90, rubber), (w * .16, r, rubber),
               (w * .84, r, rubber), (w, r * .90, rubber), (w, r * .66, rubber), (w * .86, r * .62, hub),
               (w * .70, r * .56, hub), (w * .70, r * .28, hub), (w * 1.0, r * .24, hub), (w * 1.06, r * .16, hub),
               (w * 1.06, 0, hub)], o, (s, 0, 0), rubber, n)
    for k in range(6):                                   # spokes
        a = math.pi * k / 3
        q = V((x + s * w * .30, y + r * .43 * math.cos(a), r + r * .43 * math.sin(a)))
        part.box((-w * .12, -r * .17, -.006), (w * .12, r * .17, .006), hub, 0, 1,
                 Matrix.Translation(q) @ Matrix.Rotation(a, 4, "X"))


def bin240(name, colour, lid=None, low=False):
    """0.58 wide, 0.74 deep, 1.07 high."""
    m, ml, n = PLASTIC[colour], PLASTIC[lid or colour], 1 if low else 4
    B = Part(name + "_body")
    T = 1.005                                            # top of the rim
    walls = [(.430, .470, .040, .05, -.035), (.448, .490, .055, .06, -.035), (.462, .520, .30, .06, -.022),
             (.500, .580, .84, .06, -.005), (.508, .592, .925, .06, 0)]
    rim_ = [(.508, .592, .952, .06, 0), (.570, .655, .952, .06, 0), (.578, .663, .958, .06, 0),
            (.578, .663, .978, .06, 0), (.560, .645, .982, .055, 0), (.560, .645, 1.000, .055, 0), (.555, .640, T, .055, 0)]
    inner = [(.500, .585, T, .05, 0), (.494, .578, .92, .05, 0), (.440, .485, .10, .05, -.03)]
    if low:
        walls, rim_, inner = [walls[0], walls[4]], [rim_[1], rim_[6]], [inner[0], inner[2]]
    shell(B, walls + rim_ + inner, m, n)
    AX = (.262, .100)                                    # axle, y and z
    if not low:
        # front: two upright steps, the shallow field between them, corner feet, webs under the rim
        def front_y(z): return -.035 - .245 + (z - .055) / (.925 - .055) * (.035 + .245 - .296)
        for g in (1, -1):
            B.rings([[V((g * (x + .0 * z), front_y(z) - e, z)) for x, e in ((.120, -.012), (.128, .007), (.205, .007), (.222, -.012))]
                     for z in (.075, .30, .60, .905)], m)
            B.box((g * .150, -.268, 0), (g * .205, -.20, .06), m, .010, 2)
            B.box((g * .150, .02, 0), (g * .205, .09, .06), m, .010, 2)
        for x in (-.19, -.065, .065, .19):
            gusset(B, x, -.326, .955, .060, m)
        for g in (1, -1):
            for y in (-.21, -.02, .17):
                gusset(B, g * .284, y, .955, .055, m, "y")
        # name field
        B.ext(rr(-.085, .640, .085, .770, .012, 3), "y", front_y(.70) - .0035, front_y(.70) + .02, label, .001, 1)
        B.text(WORD[colour], .062, frame((0, front_y(.70) - .0035, .705), (1, 0, 0), UP), ink, .0015, .0006)
    # housings that hold the axle, wheels
    for g in (1, -1):
        B.ext([(.10, .06), (.10, .30), (.215, .30), (.292, .145), (.292, .070), (.24, .055)], "x", g * .150, g * .212, m, 0 if low else .012, 2)
        wheel(B, g * .248, AX[0], AX[1], .046, low)
    B.cyl((-.225, *AX), (.225, *AX), .011, zinc, 5 if low else 12)
    # handle: two brackets and a bar behind the rim
    for g in (1, -1):
        B.ext([(.30, .925), (.30, .992), (.372, 1.018), (.392, 1.010), (.392, .985), (.35, .940)], "x", g * .175, g * .205, m, 0 if low else .006, 2)
    B.cyl((-.245, .374, 1.000), (.245, .374, 1.000), .0145, m, 6 if low else 16)
    body = B.done(35)
    L = Part(name + "_lid")
    lid_surface(L, .575, .650, -.004, 1.038, .032, ml, n, .33, .40)
    for g in (1, -1):
        for x in (.105, .235):
            L.ext([(.28, 1.010), (.28, 1.050), (.365, 1.026), (.392, 1.012), (.386, .985), (.362, .985), (.352, 1.008)],
                  "x", g * (x - .012), g * (x + .012), ml, 0 if low else .004, 1)
    return body, L.done(35)


def castor(part, x, y, r, low, brake):
    w = .048
    turn = Matrix.Translation((x, y, 0)) @ Matrix.Rotation(math.radians(24), 4, "Z")
    part.M = turn
    wheel(part, .0001 + w * 0, .045, r, w, low)
    top = 2 * r + .045
    if low:
        part.box((-.035, -.03, r), (.035, .05, top), zinc, 0)
    else:
        for s in (1, -1):
            part.ext([(.030, r - .025), (.062, r - .022), (.066, r + .010), (.040, top - .020), (-.045, top - .020), (-.040, top - .055)],
                     "x", s * .033, s * .037, zinc, .001, 1)
        part.box((-.037, -.045, top - .022), (.037, .045, top - .016), zinc, .001, 1)
        part.cyl((0, 0, top - .018), (0, 0, top), .040, zinc, 20)
        part.cyl((-.045, .045, r), (.045, .045, r), .011, zinc, 10)
        if brake:
            part.box((-.034, .070, 2 * r + .000), (.034, .150, 2 * r + .010), zinc, .003, 1)
            part.box((-.030, .145, 2 * r - .012), (.030, .160, 2 * r + .008), PLASTIC["grey"], .003, 1)
    part.M = None


def bin660(name, colour, lid=None, low=False):
    """1.36 wide over its grips, 0.77 deep, 1.21 high."""
    m, ml, n = PLASTIC[colour], PLASTIC[lid or colour], 1 if low else 4
    B = Part(name + "_body")
    T = 1.105
    walls = [(1.02, .530, .245, .05, 0), (1.055, .560, .262, .07, 0), (1.10, .600, .50, .07, 0), (1.160, .655, .93, .07, 0),
             (1.168, .662, 1.00, .07, 0)]
    rim_ = [(1.168, .662, 1.035, .07, 0), (1.250, .745, 1.035, .06, 0), (1.260, .755, 1.043, .06, 0), (1.260, .755, 1.070, .06, 0),
            (1.240, .735, 1.074, .055, 0), (1.240, .735, 1.098, .055, 0), (1.234, .729, T, .055, 0)]
    inner = [(1.155, .650, T, .06, 0), (1.145, .640, 1.0, .06, 0), (1.05, .555, .29, .06, 0)]
    if low:
        walls, rim_, inner = [walls[0], walls[4]], [rim_[1], rim_[6]], [inner[0], inner[2]]
    shell(B, walls + rim_ + inner, m, n)
    if not low:
        for k in range(7):
            gusset(B, -.48 + k * .16, -.372, 1.038, .085, m)
            B.ext([(.372, 1.038), (.325, 1.038), (.325, .953)], "x", -.485 + k * .16, -.475 + k * .16, m, 0)
        for g in (1, -1):
            for y in (-.26, .26):
                gusset(B, g * .624, y, 1.038, .080, m, "y")
        B.ext(rr(-.15, .640, .15, .800, .015, 3), "y", -.3225, -.29, label, .001, 1)
        B.text(WORD[colour], .105, frame((0, -.3225, .72), (1, 0, 0), UP), ink, .002, .0006)
    # grips at the ends: a trunnion the lift's arms can take, and webs to the wall
    for g in (1, -1):
        for y in (-.155, .155):
            B.ext([(.585, .86), (.60, 1.04), (.640, 1.085), (.680, 1.060), (.680, 1.005), (.655, .985)], "y", y - .016, y + .016, m, 0 if low else .006, 2,
                  Matrix.Scale(-1, 4, (1, 0, 0)) if g < 0 else None)
        B.cyl((g * .658, -.165, 1.032), (g * .658, .165, 1.032), .017, m, 6 if low else 16)
        for y in (-.215, .215):
            castor(B, g * .43, y, .100, low, y < 0)
            B.box((g * .43 - .06, y - .055, .243), (g * .43 + .06, y + .055, .262), m, 0 if low else .006, 1)
    body = B.done(35)
    L = Part(name + "_lid")
    lid_surface(L, 1.235, .725, 0, 1.140, .062, ml, n, .37, 1.0)
    for x in (-.45, -.15, .15, .45):
        L.ext([(.33, 1.112), (.33, 1.150), (.392, 1.128), (.402, 1.100), (.385, 1.085), (.366, 1.105)], "x", x - .018, x + .018, ml, 0 if low else .005, 1)
    if not low:                                          # the long pull bar on posts
        for k in range(6):
            x = -.42 + k * .168
            L.box((x - .010, -.352, 1.128), (x + .010, -.318, 1.176), ml, .004, 1)
        L.bar((-.50, -.336, 1.180), (.50, -.336, 1.180), .052, .013, ml, .005, 2)
        for g in (1, -1):
            L.bar((g * .50, -.336, 1.180), (g * .555, -.336, 1.145), .052, .013, ml, .005, 2)
    return body, L.done(35)


HINGES = {"bin_240": (.374, 1.000), "bin_660": (.385, 1.105)}
if __name__ == "__main__":
    SET = [("bin_240_green", bin240, "green", 0), ("bin_240_brown", bin240, "brown", 0), ("bin_240_grey", bin240, "grey", 0),
           ("bin_660_green", bin660, "green", 0), ("bin_240_low", bin240, "green", 1), ("bin_660_low", bin660, "green", 1)]
    for name, make, colour, low in SET:
        parts = make(name, colour, low=bool(low))
        view = bpy.context.evaluated_depsgraph_get()
        tris, lo, hi = 0, V((9, 9, 9)), V((-9, -9, -9))
        for o in parts:
            e = o.evaluated_get(view).data
            e.calc_loop_triangles()
            tris += len(e.loop_triangles)
            for v in e.vertices:
                lo, hi = V(map(min, lo, v.co)), V(map(max, hi, v.co))
        print("BIN %-14s %6d tris  %.2f x %.2f x %.2f m  from z %.3f" % (name, tris, *(hi - lo), lo.z))
    bpy.ops.wm.save_as_mainfile(filepath=HERE + "/bins.blend")
