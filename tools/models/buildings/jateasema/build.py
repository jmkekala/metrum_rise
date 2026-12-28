# SPDX-License-Identifier: GPL-2.0-only

"""Waste station with a landfill, LOD0-3: Blender -b --factory-startup -P build.py. Lot centre is the origin, street on -Y."""
import math, os, sys
import random
import bmesh, bpy
from mathutils import Vector as V, Matrix, noise
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.join(HERE, "..", "scripts"), os.path.join(HERE, "..")]; sys.dont_write_bytecode = True
import asset_build, waste_atlas as L
import importlib.util
sp = importlib.util.spec_from_file_location("lot", os.path.join(HERE, "site.py")); lot = importlib.util.module_from_spec(sp); sp.loader.exec_module(lot)      # not Python's own "site"
from kit import *
import kit
kit.PL = PL = .5
A = asset_build.Asset(L.ASSET, HERE, L.VARIANTS, L.DEFAULT_VARIANT)
tri = lambda q: (lambda m: m if m <= 1 else 2 - m)(q % 2)                      # a tile mirrored over and over
step = lambda a, b, x: (lambda t: t * t * (3 - 2 * t))(max(0, min(1, (x - a) / (b - a))))


def ground(name, a, b, h=None):
    """Where a point of the ground lies on one of the wide tiles: a runs along it, b across; vertices must stand on b's folds."""
    y0, n, hh, t = L.BANDS[name]; return (a / t, (y0 + 2 + (n - 4) * tri(b / (h or hh))) / L.SIZE)


def window(B, o, u, u0, u1, z0, z1, mull=1, glass="pane", d=.12):
    """Frame, mullions and one glass pane set d deep in an opening of a wall."""
    o, u = V(o), V(u); n = u.cross(UP); R = Matrix((u, -n, UP)).transposed().to_4x4(); F = Matrix.Translation(o) @ R; f = .06
    B.box((u0+.01, d+.035, z0+.01), (u1-.01, d+.05, z1-.01), "black", F, sides={"-y": (glass, lambda p: ((V(p)-o).dot(u)-u0)/(u1-u0), lambda p: (p[2]-z0)/(z1-z0)), "+y": None, "+x": None, "-x": None, "+z": None, "-z": None})
    for a, b, c, e in ((u0, u0+f, z0, z1), (u1-f, u1, z0, z1), (u0+f, u1-f, z0, z0+f), (u0+f, u1-f, z1-f, z1)): B.box((a, d, c), (b, d+.05, e), "dark", F, sides={"+y": None})
    for i in range(1, mull+1): x = u0+(u1-u0)*i/(mull+1); B.box((x-f/2, d, z0+f), (x+f/2, d+.05, z1-f), "dark", F, sides={"+y": None, "+z": None, "-z": None})
    if z0 > .3: B.box((u0-.04, -.05, z0-.03), (u1+.04, d, z0+.004), "dark", F)


# ================================================================= the landfill
MX0, MX1, MY0, MY1 = lot.MOUND
def outline(x, y):
    """Metres inside the mound's foot, a rectangle with wide round corners and a wandering line."""
    r = 13.0; cx, cy = (MX0 + MX1) / 2, (MY0 + MY1) / 2; qx, qy = abs(x - cx) - (MX1 - cx) + r, abs(y - cy) - (MY1 - cy) + r
    return r - math.hypot(max(qx, 0), max(qy, 0)) - min(max(qx, qy), 0)
RAMP = ((-3.0, 8.0, 0.0), (12.5, 23.5, 5.9))                                   # the haul road up from the yard: foot and head, x y z
def mound(x, y):
    d = outline(x, y); top = 9.6 - 3.9 * step(-2, 9, x) + .5 * noise.noise(V((x * .06, y * .08, 4)))       # the old cells to the west are full, the open one to the east is lower
    d += .8 * noise.noise(V((x * .11, y * .11, 9))) * min(1, max(0, d) / 3); z = .54 * d - .02; k = 1.6
    z = min(z, top) if abs(z - top) > k else min(z, top) - (k - abs(z - top)) ** 2 / (4 * k)              # a soft shoulder
    (ax, ay, az), (bx, by, bz) = RAMP; u, v = bx - ax, by - ay; m = math.hypot(u, v); t = ((x - ax) * u + (y - ay) * v) / m; s = abs((x - ax) * v - (y - ay) * u) / m
    if -2 < t < m + 6: road = az + (bz - az) * max(0, min(1, t / m)); w = 1 - step(2.6, 6.5, s); w *= 1 - step(m, m + 6, t); z = z + (road - z) * w * step(-2, 2, t)
    return max(z, -.35)


def region_waste(x, y):
    """Metres inside the open cell: its face runs down to the yard, its top is the bench the compactor works on."""
    d = min(x - 9.5, 36.0 - x, y - 8.6, 33.0 - y); a, b = x - 9.5, y - 8.6
    q = min(d, (a + (33 - y)) * .7 - 3.0, ((36 - x) + (33 - y)) * .7 - 4, ((36 - x) + b) * .7 - 3.0, (x + 6.5 - y) * .7 + 9.2)
    return q + 1.5 * noise.noise(V((x * .22, y * .22, 1))) + .6 * noise.noise(V((x * .6, y * .6, 2)))
def region_soil(x, y):
    """Cover soil: a collar round the open cell and the haul road."""
    (ax, ay, _), (bx, by, _) = RAMP; u, v = bx - ax, by - ay; m = math.hypot(u, v); t = ((x - ax) * u + (y - ay) * v) / m; s = abs((x - ax) * v - (y - ay) * u) / m
    road = min(2.6 - s, t + 1.5, m + 4 - t); return max(region_waste(x, y) + 3.2, road) + .7 * noise.noise(V((x * .3, y * .3, 7)))


def grid_mound(B, lod):
    n = (28, 14, 7, 5)[lod]; dy = (MY1 - MY0) / n; xs = [MX0 + (MX1 - MX0) * i / (36, 24, 14, 9)[lod] for i in range((36, 24, 14, 9)[lod] + 1)]; ys = [MY0 + dy * j for j in range(n + 1)]
    Z = [[mound(x, y) if 0 < i < len(xs) - 1 and 0 < j < n else -.35 for i, x in enumerate(xs)] for j, y in enumerate(ys)]   # the outer ring always under the ground
    def base(x, y):                                                             # the drawn surface itself, so a patch can lie on it
        i = min(len(xs) - 2, max(0, int((x - xs[0]) / (xs[1] - xs[0])))); j = min(n - 1, max(0, int((y - MY0) / dy))); u, v = (x - xs[i]) / (xs[1] - xs[0]), (y - ys[j]) / dy
        a, b, c, d = Z[j][i], Z[j][i + 1], Z[j + 1][i + 1], Z[j + 1][i]; return a + u * (b - a) + v * (c - b) if u >= v else a + v * (d - a) + u * (c - d)
    off_s = lambda x, y: -.45 + .62 * step(-.7, .5, region_soil(x, y))
    def lumps(x, y): return .34 * noise.noise(V((x * .5, y * .5, 3))) + .20 * noise.noise(V((x * 1.3, y * 1.3, 5)))
    def off_w(x, y): q = region_waste(x, y); return -.5 + 1.0 * step(-.7, .6, q) + (lumps(x, y) + .15 if q > .3 else 0) + .55 * step(1, 5, q) * step(24, 15, y) * step(9, 11, y)
    def patch(name, f, x0, x1, nx, ny, y0, per, fold=None, under=lambda x, y: False):
        """A body lying on the slope, its rim sunk below the grass so the edge is where the two surfaces meet."""
        B.new(); hx, hy = (x1 - x0) / nx, per; P = {}
        for j in range(ny + 1):
            for i in range(nx + 1): x, y = x0 + i * hx, y0 + j * hy; o = f(x, y); P[i, j] = (x, y, base(x, y) + o, o)
        for j in range(ny):
            for i in range(nx):
                q = [P[i, j], P[i + 1, j], P[i + 1, j + 1], P[i, j + 1]]
                if max(p[3] for p in q) < -.12 or max(p[2] for p in q) < -.05 or all(under(p[0], p[1]) for p in q): continue
                fl = fold and True or abs(q[0][2] - q[2][2]) <= abs(q[1][2] - q[3][2])
                for t in ((0, 1, 2), (0, 2, 3)) if fl else ((0, 1, 3), (1, 2, 3)): B.face([q[k][:3] for k in t], [ground(name, q[k][0], q[k][1] - y0, fold) for k in t], True)
    B.new()
    for j in range(n):
        for i in range(len(xs) - 1):
            q = [(xs[i], ys[j], Z[j][i]), (xs[i + 1], ys[j], Z[j][i + 1]), (xs[i + 1], ys[j + 1], Z[j + 1][i + 1]), (xs[i], ys[j + 1], Z[j + 1][i])]
            if max(p[2] for p in q) < -.02 or (lod < 3 and min(region_waste(p[0], p[1]) for p in q) > 1.8 and all(region_waste((q[0][0] + q[2][0]) / 2 + a, (q[0][1] + q[2][1]) / 2 + b) > 1.8 for a in (-.8, 0, .8) for b in (-.6, 0, .6))): continue
            tex = "waste" if lod == 3 and region_waste((q[0][0] + q[2][0]) / 2, (q[0][1] + q[2][1]) / 2) > 0 else "grass"      # far away the open cell is just another colour of ground
            uv = [ground(tex, p[0], (j + k) * (dy if lod < 2 else L.BANDS[tex][2])) for p, k in zip(q, (0, 0, 1, 1))]
            for t in ((0, 1, 2), (0, 2, 3)): B.face([q[k] for k in t], [uv[k] for k in t], True)
    if lod < 3:
        hx = xs[1] - xs[0]; a = math.ceil((-9.5 - MX0) / hx); patch("soil", off_s, xs[a], xs[-1], len(xs) - 1 - a, n - 1, MY0, dy, max(2.5, dy), lambda x, y: region_waste(x, y) > 1.6)
        k = (1.25, 2.5, 2.5)[lod]; ny = int(round(27.5 / k)); patch("waste", off_w, 7.5, 38.5, (32, 14, 9)[lod], ny, 7.5, k)
    return base, (lambda x, y: base(x, y) + (off_w(x, y) if lod < 3 else .45))


def litter(B, at, spots, n, seed, big=1.0, cols=("bagk", "bagw", "card", "bagk", "wood", "bagk", "steel", "card", "bagw")):
    """Bags, boxes and boards lying on a surface; at(x, y) is its height, spots() a random place on it."""
    r = random.Random(seed)
    for i in range(n):
        x, y = spots(r); z = at(x, y); c = cols[i % len(cols)]; s = r.uniform(.18, .34) * big; M = Matrix.Translation((x, y, z)) @ Matrix.Rotation(r.uniform(0, 6.28), 4, "Z") @ Matrix.Rotation(r.uniform(-.35, .35), 4, "X")
        if c.startswith("bag"):                                       # a tied bag: two frusta of five sides
            B.T, keep = (B.T @ M if B.T else M), B.T; B.cone((0, 0, -.12), (0, 0, s * .55), s * .8, s, 6, c, None, None); B.cone((0, 0, s * .55), (0, 0, s * 1.1), s, s * .3, 6, c, None); B.T = keep
        elif c == "wood": B.box((-s * 2.0, -.07, -.1), (s * 2.0, .07, .05), c, M)
        else: s *= .8; B.box((-s, -s * .7, -.12), (s, s * .7, s * .6), c, M @ Matrix.Shear("XY", 4, (r.uniform(-.35, .35), r.uniform(-.35, .35))), sides={"-z": None})      # a crushed box


def compactor(B, lod, at):
    """A landfill compactor at work on the bench: steel drums with teeth, a cab, a blade in front."""
    x, y = 24.0, 23.0; a = math.radians(205); z = min(at(x + dx, y + dy) for dx in (-2, 0, 2) for dy in (-2, 0, 2)) + .12; B.T = Matrix.Translation((x, y, z)) @ Matrix.Rotation(a, 4, "Z"); n = (11, 8, 6)[lod]
    for sx in (-1.25, 1.25):
        for wy in (-1.75, 1.75):
            B.cone((sx - .55, wy, .82), (sx + .55, wy, .82), .78, .78, n, "steel", "dark", "dark")
            if lod == 0:
                for i in range(5):
                    for k in (-.27, .27): t = 2 * math.pi * (i + (.5 if k > 0 else 0)) / 5; B.box((-.1, -.1, 0), (.1, .1, .15), "steel", Matrix.Translation((sx + k, wy + .76 * math.sin(t), .82 + .76 * math.cos(t))) @ Matrix.Rotation(-t, 4, "X"), sides={"-z": None})
    B.box((-.62, -3.0, .7), (.62, 3.1, 1.45), "dark"); B.box((-1.0, .35, 1.45), (1.0, 3.25, 2.25), "yellow", sides={"+y": "dark"}); B.box((-1.0, -2.9, 1.35), (1.0, -1.35, 1.75), "yellow")
    B.box((-.85, -1.35, 1.45), (.85, .35, 1.95), "yellow"); g = "black"                                 # not window glass: that would light up at night
    B.box((-.8, -1.3, 1.95), (.8, .3, 3.15), "dark", sides={k: g for k in ("-y", "+y", "+x", "-x")}); B.box((-.95, -1.5, 3.15), (.95, .5, 3.3), "yellow")
    if lod == 0:
        for sx in (-.82, .82):
            for sy in (-1.32, .32): B.box((sx - .05, sy - .05, 1.95), (sx + .05, sy + .05, 3.15), "dark")
        B.cone((.55, 2.4, 2.25), (.55, 2.4, 3.05), .07, .07, 8, "dark"); B.cone((0, -.6, 3.3), (0, -.6, 3.45), .09, .07, 8, "yellow")
        for sx in (-.7, .7): B.bar((sx, -2.7, 1.1), (sx, -3.45, .85), .14, "yellow")
        for k in range(5): B.box((-1.95 + k * .78, -3.58, 1.25), (-1.17 + k * .78, -3.52, 1.6), "yellow" if k % 2 else "dark")
    B.box((-1.95, -3.6, .1), (1.95, -3.45, 1.3), "yellow"); B.T = None


def wells(B, lod, at):
    """Gas wells on the covered cells: a concrete ring, a riser with a swan neck, and the black line that gathers the gas."""
    W = ((-33, 21.0), (-24.5, 31.0), (-15.5, 18.5), (-35, 33.5), (-11, 33.5), (2.5, 34.5)); n = 5 if lod == 0 else 4
    for i, (x, y) in enumerate(W):
        z = at(x, y)
        if lod < 2: B.cone((x, y, z - .4), (x, y, z + .28), .55, .55, 10 if lod == 0 else 6, "conc_")
        if lod == 0: B.tube([(x, y, z + .2), (x, y, z + 2.1)], .09, n, "tank"); B.tube([(x, y, z + 2.06), (x + .22, y, z + 2.3), (x + .46, y, z + 2.06)], .085, n, "tank")
        else: B.box((x - .14, y - .14, z - .3), (x + .14, y + .14, z + 2.2), "tank", sides={"-z": None})
        if lod == 0: B.box((x - .3, y - .5, z + .6), (x - .1, y - .28, z + 1.25), "steel"); B.box((x - .22, y - .4, z - .2), (x - .17, y - .35, z + .62), "steel")
    if lod < 2:
        runs = [[W[4], (-15, 27), (-22, 24), (-29, 18), (-37.0, 9.5), (-38.6, 6.0)], [W[1], (-22, 24)], [W[2], (-20, 19.5), (-25.7, 21)], [W[0], (-31.5, 15.8)]]
        for k, run in enumerate(runs):
            pts = []
            for (ax, ay), (bx, by) in zip(run, run[1:]):
                m = max(1, round(math.hypot(bx - ax, by - ay) / (2.4 if lod == 0 else 9)))
                pts += [(ax + (bx - ax) * i / m, ay + (by - ay) * i / m) for i in range(m)]
            P = [(x, y, max(.12, at(x, y) + .10)) for x, y in pts + [run[-1]]]
            for a, b in zip(P, P[1:]): B.cone(a, b, .11, .11, 5 if lod == 0 else 3, "black", None, None)
        B.tube([(-38.6, 6.0, .12), (-38.6, -8.2, .12)], .11, n, "black"); B.tube([(-38.6, -8.2, .1), (-38.6, -8.2, .75), (-38.6, -9.05, .75)], .11, n, "tank")


def gas_station(B, lod):
    near = lod < 2; n = (18, 12, 8, 6)[lod]
    B.cone((-40.0, -13.4, -.02), (-40.0, -13.4, 5.6), 1.25, 1.25, n, "tank", None, None); B.cone((-40.0, -13.4, 5.6), (-40.0, -13.4, 6.05), 1.25, .35, n, "tank", None)
    a, b = (-39.6, -11.4, -.02 if not near else .12), (-36.2, -9.0, 2.55); B.box(a, b, "grey", sides={"+z": "soffit"})
    if lod == 3: return
    if near:
        B.box((-39.5, -11.3, -.02), (-36.3, -9.1, .12), "conc_"); B.box((-37.6, -11.44, .14), (-36.6, -11.4, 2.2), "dark", sides={"-y": ("door", lambda p: p[0] + 37.6, lambda p: (p[2] - .14) / 2.06)})
        B.tube([(-39.4, -12.5, 1.0), (-38.4, -12.5, 1.0), (-38.4, -11.4, 1.0)], .10, 8 if lod == 0 else 5, "tank"); B.cone((-37.2, -9.6, 2.5), (-37.2, -9.6, 4.6), .13, .13, 8 if lod == 0 else 5, "steel")
    if lod == 0:
        for z in (1.5, 3.4, 5.55): B.cone((-40.0, -13.4, z), (-40.0, -13.4, z + .07), 1.275, 1.275, n, "tank")
        for i in range(10): B.box((-40.22, -14.86, .5 + i * .52), (-39.78, -14.82, .53 + i * .52), "steel")
        for q in (-40.24, -39.8): B.box((q, -14.87, .3), (q + .04, -14.82, 6.2), "steel"); [B.box((q, -14.82, z), (q + .04, -14.6, z + .05), "steel") for z in (.6, 3.0, 5.3)]
        for k in range(4): B.box((-39.3 + k * .4, -11.42, 1.55 + 0), (-38.98 + k * .4, -11.4, 2.2), "dark")                     # louvres
    for x in (-41.6, -35.4) if near else (): B.cone((x, -15.7, -.1), (x, -15.7, 1.0), .08, .08, 8, "yellow")


# ================================================================= the hall. Built with its door to -Y, then turned a quarter so it faces east.
W2, D, H, RZ, T = 10.0, 19.0, 7.0, 9.0, .25; M = (RZ - H) / W2
DW, DH = lot.DOOR_W, lot.DOOR_H
TURN = Matrix.Translation((lot.DOOR_X, lot.DOOR_Y, 0)) @ Matrix.Rotation(math.pi / 2, 4, "Z")
rz = lambda x, up=0.0: RZ - M * abs(x) + up
def heap_z(x, y):
    """The tipped waste in the hall, highest at the back wall, with a loader's bite at its foot."""
    r = 3.5 * step(10.4, 16.4, y) * (1 - .30 * step(3.5, 9.0, abs(x + 1.0))) + .45 * noise.noise(V((x * .6, y * .6, 3))) + .22 * noise.noise(V((x * 1.7, y * 1.7, 8)))
    return max(-.05, r - .28 - .9 * max(0, 1 - math.hypot(x - 2.5, y - 11.6) / 2.4))


def hall(B, lod):
    B.T = TURN; near = lod < 2; ext = band("clad" if lod == 0 else "rib"); inn = band("inner"); zs = [0, PL, H]; d = [(W2 - DW / 2, W2 + DW / 2, 0, DH)]; X0, X1 = -W2, W2; ap = 1.0
    if near:
        B.slab((X0, 0, 0), (1, 0, 0), 2 * W2, zs, T, d, ext, inn, "dark"); B.slab((X1, D, 0), (-1, 0, 0), 2 * W2, zs, T, [], band("rib"), inn, "dark")
        B.slab((X1, T, 0), (0, 1, 0), D - 2 * T, zs, T, [], band("rib"), inn, "dark"); B.slab((X0, D - T, 0), (0, -1, 0), D - 2 * T, zs, T, [], ext, inn, "dark")
    else:
        for k, (o, u, w) in enumerate((((X0, 0), (1, 0), 2 * W2), ((X1, 0), (0, 1), D), ((X1, D), (-1, 0), 2 * W2), ((X0, D), (0, -1), D))): B.slab((*o, 0), (*u, 0), w, zs, .5, d if k == 0 and lod == 2 else [], ext, None, "dark", ends=False)
        if lod == 2:                                                            # a shallow dark room with the heap at its back
            B.inn = True; B.new(); a, b, y = -DW / 2, DW / 2, 6.0
            for q, c in ((((a, .5, .02), (b, .5, .02), (b, y, .02), (a, y, .02)), "conc_"), (((a, y, .02), (b, y, .02), (b, y, DH), (a, y, DH)), "dark"), (((a, .5, .02), (a, y, .02), (a, y, DH), (a, .5, DH)), "conc_"), (((b, y, .02), (b, .5, .02), (b, .5, DH), (b, y, DH)), "conc_"), (((a, .5, DH), (a, y, DH), (b, y, DH), (b, .5, DH)), "dark")): B.flat(q, c)
            B.inn = False; B.new(); B.face([(a, 2.6, .03), (b, 2.6, .03), (b, y - .05, 3.0), (a, y - .05, 3.0)], [ground("in_waste", *q) for q in ((a, 0), (b, 0), (b, 2.5), (a, 2.5))])
        else: B.box((-DW / 2, -.05, 0), (DW / 2, .1, DH), "black")
    for y, sg in ((0, -1), (D, 1)):                                             # gable triangles
        for yy, f, s_ in ((y, ext if sg < 0 else band("rib"), sg), (y - sg * T, inn, -sg)):
            if s_ != sg and not near: continue
            B.new(); q = [(X0, H), (X1, H), (0, RZ)]; q = q if s_ < 0 else [q[1], q[0], q[2]]; B.face([(x, yy, z) for x, z in q], [f((x + W2) if s_ < 0 else (W2 - x), z) for x, z in q])
    ov, th = .45, .18; ys = [-ov, T, D - T, D + ov]; xs = [X0 - ov, X0 + T, 0, X1 - T, X1 + ov]
    for i in range(3):
        for j in range(4): B.new(); B.flat([(xs[j], ys[i], rz(xs[j])), (xs[j], ys[i + 1], rz(xs[j])), (xs[j + 1], ys[i + 1], rz(xs[j + 1])), (xs[j + 1], ys[i], rz(xs[j + 1]))], "in_ceil" if i == 1 and j in (1, 2) else "soffit")
    far = ("roof", lambda p: wrap(p[1], 3.0), lambda p: wrap(p[0], 3.4))
    e = [ys[0]] + [3.0 * i for i in range(1, 6)] + [ys[3]]
    for a, b in ((X0 - ov, 0), (0, X1 + ov)):
        for q0, q1 in zip(e, e[1:]) if near else ((ys[0], ys[3]),): B.new(); B.flat([(a, q0, rz(a) + th), (b, q0, rz(b) + th), (b, q1, rz(b) + th), (a, q1, rz(a) + th)], "roof_" if lod == 0 or lod > 1 else far)
    for y, sg in ((ys[0], -1), (ys[3], 1)):
        for a, b in ((X0 - ov, 0), (0, X1 + ov)): B.new(); q = [(a, y, rz(a)), (b, y, rz(b)), (b, y, rz(b) + th), (a, y, rz(a) + th)]; B.flat(q if sg < 0 else q[::-1], "dark")
    for x, sg in ((X0 - ov, -1), (X1 + ov, 1)): B.new(); q = [(x, ys[3], rz(x)), (x, ys[0], rz(x)), (x, ys[0], rz(x) + th), (x, ys[3], rz(x) + th)]; B.flat(q if sg < 0 else q[::-1], "dark")
    if lod == 0:
        for i in range(20):                                                     # standing seams
            y = ys[0] + .03 + i * 1.0442
            for a, b in ((X0 - ov, 0), (0, X1 + ov)): B.box((0, 0, 0), (1, 1, 1), "seam", Matrix(((b - a, 0, 0, a), (0, .035, 0, y), (rz(b) - rz(a), 0, .05, rz(a) + th + .001), (0, 0, 0, 1))), sides={"-z": None, "+x" if b == 0 else "-x": None})
        B.box((-.17, ys[0], RZ + th - .02), (.17, ys[3], RZ + th + .05), "dark")
        def ribs(o, u, us, top, bot=lambda q: PL + .05, gaps=()):               # a rib every 0.4 m
            o, u = V(o), V(u); n = u.cross(UP); f = band("clad"); q = us[0]
            while q < us[1]:
                zz = [(bot(q), top(q))]
                for a, b, h0, h1 in gaps:
                    if a - .1 < q < b + .1: zz = [s_ for z0, z1 in zz for s_ in ((z0, min(z1, h0)), (max(z0, h1), z1)) if s_[1] - s_[0] > .05]
                for z0, z1 in zz:
                    B.new(); E = [(q - .10, 0), (q - .07, .035), (q + .07, .035), (q + .10, 0)]; P = lambda e, z: tuple(o + u * e[0] + n * e[1] + UP * z)
                    for a, b in zip(E, E[1:]): B.face((P(a, z0), P(b, z0), P(b, z1), P(a, z1)), [f(a[0], z0), f(b[0], z0), f(b[0], z1), f(a[0], z1)])
                    if z0 > 4: B.flat([P(e_, z0) for e_ in E[::-1]], "clad_")
                q += .4
        ribs((X0, 0, 0), (1, 0, 0), (.4, 2 * W2 - .2), lambda q: rz(q - W2), gaps=[(W2 - DW / 2 - .25, W2 + DW / 2 + .25, 0, DH + .25), (W2 - 3.6, W2 + 3.6, 5.6, 7.35)])
        ribs((X0, D, 0), (0, -1, 0), (.4, D - .2), lambda q: H, bot=lambda q: 3.52 if 1.8 < q < 14.2 else PL + .05)
        for x, y in ((X0, 0), (X1, 0), (X1, D), (X0, D)): sx, sy = (-1 if x == X0 else 1), (-1 if y == 0 else 1); B.box((min(x - sx * .16, x + sx * .045), min(y - sy * .16, y + sy * .045), PL - .02), (max(x - sx * .16, x + sx * .045), max(y - sy * .16, y + sy * .045), H), "dark")
    if near:                                                                    # gutters and downpipes
        for x, sg in ((X0 - ov, -1), (X1 + ov, 1)):
            z = rz(x) + .10; a, b = sorted((x, x + sg * .16)); B.box((a, ys[0], z - .14), (b, ys[3], z), "dark", sides={"+z": "black"}); wx = X0 if sg < 0 else X1
            for y in (.35, D - .35):
                p = [(x + sg * .08, y, z - .13), (x + sg * .08, y, z - .26), (wx + sg * .13, y, z - .62), (wx + sg * .13, y, .24), (wx + sg * .28, y, .12)]
                B.tube(p, .055, 5, "dark") if lod == 0 else B.bar(p[2], p[3], .1, "dark")
    if lod < 3:
        for y in (5.0, 9.5, 14.0): x = 3.4; z = rz(x) + th; n = (12, 8, 6)[lod]; B.cone((x, y, z - .12), (x, y, z + .55), .3, .3, n, "steel", None, None); B.cone((x, y, z + .52), (x, y, z + .7), .46, .44, n, "steel", "black"); B.cone((x, y, z + .7), (x, y, z + .82), .44, .08, n, "steel", None)
        a, b = -DW / 2, DW / 2; f = "yellow"; B.box((a - .22, -.09, 0), (a + .02, .07, DH - .02), f); B.box((b - .02, -.09, 0), (b + .22, .07, DH - .02), f); B.box((a - .22, -.09, DH - .02), (b + .22, .07, DH + .22), f)
        B.box((-3.45, -.14, 5.95), (3.45, 0, 7.2), "dark", sides={"-y": "sign"}); B.word("JÄTEASEMA", .72, 0, -.135, 6.15, .04 if lod == 0 else .012, 3 if lod == 0 else 2, "dark", edges=lod == 0)
    else: B.box((-3.45, -.14, 5.95), (3.45, 0, 7.2), "sign")
    if near:
        n = 10 if lod == 0 else 6
        for x in (-DW / 2 - .5, DW / 2 + .5): B.cone((x, -.55, -.05), (x, -.55, .9), .11, .11, n, "yellow", None, None); B.cone((x, -.55, .9), (x, -.55, 1.15), .11, .09, n, "dark", None)
    if lod < 3: z = (.012, .03, .05)[lod]; B.new(); B.flat([(-3.6, -5.2, z), (3.6, -5.2, z), (3.6, 0, z), (-3.6, 0, z)], ("apron", lambda p: (p[0] + 3.6) / 7.2, lambda p: (p[1] + 5.2) / 5.2))
    if lod == 0:
        for x in (-W2 + 1.0, -4.3, 4.3, W2 - 1.0): B.box((x - .05, -.18, 4.6), (x + .05, 0, 4.7), "dark"); B.box((x - .2, -.38, 4.55), (x + .2, -.12, 4.68), "dark", sides={"-z": "lamp"})
    if near: hall_inside(B, lod)
    B.T = None


def hall_inside(B, lod):
    B.inn = True; xi, xj, yi, yj = -W2 + T, W2 - T, T, D - T
    for i in range(5):
        for j in range(5):
            q0, q1, r0, r1 = xi + (xj - xi) * i / 6, xi + (xj - xi) * (i + 1) / 6, yi + (yj - yi) * j / 5, yi + (yj - yi) * (j + 1) / 5
            B.new(); B.region([(q0, r0, .02), (q1, r0, .02), (q1, r1, .02), (q0, r1, .02)], "floor", lambda p, i=i, q0=q0, q1=q1: ((p[0] - q0) / (q1 - q0) - .5) * (1 if i % 2 else -1) + .5, lambda p, j=j, r0=r0, r1=r1: ((p[1] - r0) / (r1 - r0) - .5) * (1 if j % 2 else -1) + .5)
    a, b = -DW / 2, DW / 2; B.new(); B.region([(a, 0, .02), (b, 0, .02), (b, yi, .02), (a, yi, .02)], "floor", lambda p: (p[0] - a) / DW, lambda p: p[1] / 4); B.flat([(a, 0, -.05), (b, 0, -.05), (b, 0, .02), (a, 0, .02)], "steel")
    for r in range(10):                                                         # the raised leaf under the roof
        y0 = .8 + r * .55; B.box((a + .02, y0, DH + .28), (b - .02, y0 + .55, DH + .33), "clad_", sides={"-z": ("in_panel", lambda p: (p[0] - a) / DW, lambda p, y0=y0: (p[1] - y0) / .55), "+y": None if r < 9 else "clad_", "-y": None if r else "black"})
    if lod == 0:
        for x in (a - .06, b + .06):
            B.box((x - .035, yi, .02), (x + .035, yi + .08, DH + .1), "steel"); B.bar((x, yi + .05, DH + .08), (x, yi + .5, DH + .3), .06, "steel"); B.box((x - .035, yi + .48, DH + .27), (x + .035, 6.5, DH + .34), "steel"); B.bar((x, 6.4, DH + .32), (x, 6.4, rz(x)), .035, "steel")
        B.cone((a, yi + .14, DH + .55), (b, yi + .14, DH + .55), .05, .05, 6, "steel")
    for y in (yi + .15, 4.9, 9.5, 14.1, yj - .15) if lod == 0 else (4.9, 9.5, 14.1):          # frames
        for x, sg in ((xi + .14, 1), (xj - .14, -1)): B.box((x - .14, y - .09, .02), (x + .14, y + .09, rz(x) - .02), "steel", sides={"+z": None, "-z": None})
        for x0, x1 in ((xi, 0), (0, xj)): B.box((0, 0, 0), (1, 1, 1), "steel", Matrix(((x1 - x0, 0, 0, x0), (0, .16, 0, y - .08), (rz(x1) - rz(x0), 0, .38, rz(x0) - .39), (0, 0, 0, 1))), sides={"+z": None})
    if lod == 0:
        for x in (-7.5, -4.8, 4.8, 7.5): B.box((x - .05, yi, rz(x) - .15), (x + .05, yj, rz(x) - .012), "steel", sides={"+z": None})
    for y in (3.2, 8.0, 12.6):
        for x in (-5.4, 5.4): B.box((x - .08, y - .8, 6.7), (x + .08, y + .8, 6.78), "tube", sides={"+z": "white"}); lod == 0 and [B.box((x - .01, y + q - .01, 6.77), (x + .01, y + q + .01, rz(x)), "steel") for q in (-.6, .6)]
    # push walls of concrete round the heap
    t, h = .4, 3.2; c = lambda ax: ("floor", lambda p: .15 + .6 * wrap(p[ax], 8.0), lambda p: .25 + .5 * p[2] / 3.2); g = 9.3
    for x0, x1 in ((xi + .3, xi + .3 + t), (xj - .3 - t, xj - .3)): B.box((x0, g, 0), (x1, yj, h), "conc_", sides={"+x": c(1), "-x": c(1), "-z": None, "+y": None})
    B.box((xi + .3 + t, yj - t, 0), (xj - .3 - t, yj, h), "conc_", sides={"-y": c(0), "-z": None, "+x": None, "-x": None, "+y": None})
    s = .625 if lod == 0 else 1.25; x0, x1, y0 = xi + .3 + t - .05, xj - .3 - t + .05, 10.0; nx, ny = math.ceil((x1 - x0) / s), math.ceil((yj - t + .05 - y0) / s); B.new()
    P = lambda i, j: (lambda x, y: (x, y, heap_z(x, y)))(x0 + (x1 - x0) * i / nx, min(y0 + j * s, yj - t + .05))
    for j in range(ny):
        for i in range(nx):
            q = [P(i, j), P(i + 1, j), P(i + 1, j + 1), P(i, j + 1)]
            if max(p[2] for p in q) < .021: continue
            uv = [ground("in_waste", (i + a) * s, (j + b_) * s) for a, b_ in ((0, 0), (1, 0), (1, 1), (0, 1))]
            for t3 in ((0, 1, 2), (0, 2, 3)) if (i + j) % 2 else ((0, 1, 3), (1, 2, 3)): B.face([q[k] for k in t3], [uv[k] for k in t3], True)
    litter(B, heap_z, lambda r: (r.uniform(-8.0, 8.0), r.uniform(11.2, 17.6)), 22 if lod == 0 else 6, 5, 1.0 if lod == 0 else 1.5)
    B.inn = False


# ================================================================= office, booth, weighbridge
def office(B, lod):
    """Low staff room against the hall's street side, dark-framed windows in a light plaster wall."""
    x0, x1, y0, y1, h = -31.0, -19.0, -22.5, -17.0, 3.2; near = lod < 1; hs = [(1.2, 3.0, .95, 2.25), (4.4, 6.2, .95, 2.25), (8.45, 9.55, 0, 2.2)]
    f = lambda sh: ("inner_out", sh)
    pl = lambda u, z: None
    S = (((x0, y0), (1, 0), x1 - x0, hs), ((x1, y0), (0, 1), y1 - y0, [(1.6, 3.4, .95, 2.25)]), ((x0, y1), (0, -1), y1 - y0, [(1.9, 3.1, 1.35, 2.25)]))
    for o, u, w, ho in S:
        B.slab((*o, 0), (*u, 0), w, [0, .3, h], .3 if near else .4, ho if near else [], "white", None, "dark", ends=False)
        for q in ho:
            if q[2] == 0: continue
            if near: window(B, (*o, 0), (*u, 0), *q, mull=1 if q[1] - q[0] > 1.3 else 0)
            elif lod < 3: o_, u_ = V((*o, 0)), V((*u, 0)); n = u_.cross(UP); R = Matrix.Translation(o_) @ Matrix((u_, -n, UP)).transposed().to_4x4(); B.box((q[0], -.03, q[2]), (q[1], .1, q[3]), "dark", R, sides={"-y": ("pane", lambda p: .5, lambda p, q=q: (p[2] - q[2]) / (q[3] - q[2]))})
        if near: o_, u_ = V((*o, 0)), V((*u, 0)); n = u_.cross(UP); R = Matrix.Translation(o_) @ Matrix((u_, -n, UP)).transposed().to_4x4(); [B.box((a, -.03, -.05), (b, 0, .3), "conc_", R, sides={"+y": None}) for a, b in (((0, 8.45), (9.55, w)) if w > 6 else ((0, w),))]
    a = x0 + 8.45
    if near: B.box((a + .04, y0 + .12, .05), (a + 1.06, y0 + .17, 2.16), "dark", sides={"-y": ("door", lambda p: (p[0] - a - .04) / 1.02, lambda p: (p[2] - .05) / 2.11)}); B.box((a, y0 + .1, 2.16), (a + 1.1, y0 + .3, 2.2), "dark"); [B.box((q, y0 + .1, 0), (q + .04, y0 + .3, 2.16), "dark") for q in (a, a + 1.06)]; B.box((a - .2, y0 - 1.0, -.05), (a + 1.3, y0 + .3, .04), "conc_"); B.box((a - .35, y0 - 1.15, 2.5), (a + 1.45, y0 + .02, 2.62), "dark", sides={"-z": "soffit"})
    elif lod < 3: B.box((a, y0 - .03, 0), (a + 1.1, y0 + .1, 2.2), "dark")
    if lod == 0:
        for q in (a - .2, a + 1.3): B.bar((q, y0 - 1.0, 2.61), (q, y0 + .02, 2.95), .025, "steel")
        B.box((a + .35, y0 - .6, 2.485), (a + .75, y0 - .4, 2.5), "lamp"); B.box((x0 + 6.9, y0 - .32, .5), (x0 + 7.75, y0 - .05, 1.12), "white", sides={"-y": ("round", lambda p: (p[0] - x0 - 6.9) / .85, lambda p: (p[2] - .5) / .62)}); [B.box((x0 + 6.95 + q, y0 - .3, .42), (x0 + 7.0 + q, y0, .5), "steel") for q in (0, .7)]
        B.bar((x0 + 3.7, y0 - .5, .42), (x0 + 4.2, y0 - .5, .42), .02, "steel") if False else None
    z0, z1, o = h - .16, h + .3, .08; B.box((x0 - o, y0 - o, z0), (x1 + o, y0 + .16, z1), "dark"); B.box((x0 - o, y0 + .16, z0), (x0 + .16, y1 - .06, z1), "dark"); B.box((x1 - .16, y0 + .16, z0), (x1 + o, y1 - .06, z1), "dark")
    B.new(); B.region([(x0 + .1, y0 + .1, h + .02), (x1 - .1, y0 + .1, h + .02), (x1 - .1, y1, h + .02), (x0 + .1, y1, h + .02)], "bitumen", lambda p: (p[0] - x0) / 12, lambda p: (p[1] - y0) / 5.5)
    if lod < 3: B.box((-27.5, -20.6, h - .02), (-26.3, -19.4, h + .4), "steel"); B.cone((-23, -19.6, h - .05), (-23, -19.6, h + .7), .12, .12, 8 if lod == 0 else 5, "steel")


def booth(B, lod):
    """Kerbed island between the lanes with the weighing booth, its window over the bridge."""
    x0, x1, y0, y1, h = .65, 2.95, -27.3, -23.5, 2.75; near = lod < 1
    B.box((.4, -29.5, -.05), (3.2, -21.8, .13), "conc_", sides={"-z": None})
    ho = {0: [(.5, 1.8, 1.0, 2.2)], 1: [(.5, 3.3, 1.0, 2.2)], 2: [(.6, 1.6, .13, 2.23)], 3: [(1.0, 3.0, 1.0, 2.2)]}
    for k, (o, u, w) in enumerate((((x0, y0), (1, 0), x1 - x0), ((x1, y0), (0, 1), y1 - y0), ((x1, y1), (-1, 0), x1 - x0), ((x0, y1), (0, -1), y1 - y0))):
        o3, u3 = V((*o, 0)), V((*u, 0)); n = u3.cross(UP); R = Matrix.Translation(o3) @ Matrix((u3, -n, UP)).transposed().to_4x4()
        if near:
            B.slab(o3, u3, w, [.13, h], .12, ho[k], "clad_", None, "dark", ends=False)
            for q in ho[k]:
                if k == 2: B.box((q[0], .06, q[2]), (q[1], .11, q[3]), "dark", R, sides={"-y": ("door", lambda p: abs(p[0] - x1 + .6), lambda p, q=q: (p[2] - q[2]) / 2.1)})
                else: window(B, o3, u3, *q, mull=1 if k == 1 else 0, d=.05)
        else:
            B.new(); P = lambda a, z: tuple(o3 + u3 * a + UP * z); B.flat([P(0, .13), P(w, .13), P(w, h), P(0, h)], "clad_")
            if lod in (1, 2) and k != 2: q = ho[k][0]; B.box((q[0], -.03, q[2]), (q[1], .05, q[3]), "dark", R, sides={"-y": ("pane", lambda p: .5, lambda p, q=q: (p[2] - q[2]) / 1.2), "+y": None})
    B.box((x0 - .35, y0 - .35, h), (x1 + .45, y1 + .35, h + .22), "dark", sides={"-z": "soffit"})
    if lod < 2:
        B.box((x0 + .1, -26.6, h + .35), (x0 + .16, -24.2, h + .95), "dark", sides={"-x": ("s_vaaka", lambda p: (-24.2 - p[1]) / 2.4, lambda p: (p[2] - h - .35) / .6)})
        B.box((x0 + .24, y0 - .30, h + .3), (x1 - .16, y0 - .24, h + .85), "dark", sides={"-y": ("s_vaaka", lambda p: (p[0] - x0 - .24) / (x1 - x0 - .4), lambda p: (p[2] - h - .3) / .55)}); [B.box((x, y0 - .24, h + .2), (x + .05, y0 - .19, h + .8), "dark") for x in (x0 + .4, x1 - .4)]
        [B.box((x0 + .16, y, h + .2), (x0 + .21, y + .05, h + .9), "dark") for y in (-26.3, -24.6)]
    if lod == 0:
        B.box((x1 + .1, -23.2, .13), (x1 + .18, -23.12, 1.5), "steel"); B.box((x1 + .02, -23.3, 1.25), (x1 + .24, -23.02, 1.75), "yellow", sides={"+x": "dark"})         # intercom at a cab's height
        for y in (-29.1, -22.2):
            for x in (.8, 2.8): B.cone((x, y, .1), (x, y, 1.05), .08, .08, 8, "yellow", None); B.cone((x, y, .7), (x, y, .85), .084, .084, 8, "black", None, None)


def bridge(B, lod):
    """Pit-mounted weighbridge, level with the yard, so wheels stay on the ground the game carries them on."""
    x0, x1, y0, y1 = lot.BRIDGE; z = (.014, .03, .05, .07)[lod]; n = 4
    for i in range(n if lod < 3 else 1): a, b = (y0 + (y1 - y0) * i / n, y0 + (y1 - y0) * (i + 1) / n) if lod < 3 else (y0, y1); B.new(); B.flat([(x0, a, z), (x1, a, z), (x1, b, z), (x0, b, z)], ("deck", lambda p: (p[0] - x0) / (x1 - x0), lambda p, a=a, b=b: (p[1] - a) / (b - a)))
    if lod > 1: return
    for x in (x0 - .14, x1 + .02): B.box((x, y0 + .3, -.05), (x + .12, y1 - .3, .2), "yellow", sides={"-z": None})
    for a, b in ((y0 - .28, y0 - .02), (y1 + .02, y1 + .28)): B.box((x0 - .1, a, -.05), (x1 + .1, b, z), "steel", sides={"-z": None, "+z": ("grate", lambda p: (p[0] - x0 + .1) / 3.4, lambda p, a=a: (p[1] - a) / .26)})
    for y, c in ((y1 + 1.0, "lamp"), ):                                         # traffic light and display past the bridge
        B.box((x1 + .5, y - .06, -.1), (x1 + .62, y + .06, 2.6), "mast"); B.box((x1 + .36, y - .16, 2.0), (x1 + .76, y - .02, 3.0), "black")
        if lod == 0: [B.cone((x1 + .56, y - .15, zz), (x1 + .56, y - .19, zz), .11, .11, 10, q, None) for zz, q in ((2.75, "rust"), (2.25, "green"))]


def gate(B, lod):
    near = lod < 2; gy = lot.GATE_Y; s = 1 if lod == 0 else 0
    posts = [(-5.1, .12), (.35, .12), (2.35, .12), (7.85, .12)]
    if lod < 3: [B.box((x - r, gy - r, -.1), (x + r, gy + r, 2.3), "mast", sides={"-z": None}) for x, r in posts]
    def leaf(hx, w):                                                            # folded back into the yard along the drive
        y0, y1 = gy + .25, gy + .25 + w; t = .05
        for z in (.18, 1.0, 1.95): B.box((hx - t / 2, y0, z), (hx + t / 2, y1, z + .07), "mast")
        for i in range(5 if lod == 0 else 2): y = y0 + (y1 - y0 - .06) * i / (4 if lod == 0 else 1); B.box((hx - t / 2, y, .25), (hx + t / 2, y + .06, 1.95), "mast", sides={"+z": None, "-z": None})
        if lod == 0:
            for a, b in ((0, .5), (.5, 1)): B.bar((hx, y0 + w * a + .05, .25), (hx, y0 + w * b, 1.0), .035, "mast"); B.bar((hx, y0 + w * a + .05, 1.95), (hx, y0 + w * b, 1.05), .035, "mast")
            for i in range(16): y = y0 + .15 + (w - .2) * i / 16; B.box((hx - .008, y, .25), (hx + .008, y + .016, 1.95), "steel", sides={"+z": None, "-z": None})
        B.box((hx - .035, y0 + w * .3, 1.2), (hx + .035, y0 + w * .7, 1.45), "white", sides={k: ("stripes", lambda p: (p[1] - y0 - w * .3) / (w * .4), lambda p: (p[2] - 1.2) / .25) for k in ("-x", "+x")})
    if near: leaf(-5.1, 4.9); leaf(7.85, 4.9)
    # name board at the street and the signs of the way in
    if lod < 3:
        x0, x1, y = 11.0, 17.4, gy - 1.2; B.box((x0, y - .06, 1.3), (x1, y + .06, 3.3), "green", sides={"-y": "green"}); [B.box((x, y + .06, -.1), (x + .14, y + .2, 3.2), "mast", sides={"-z": None}) for x in (x0 + .7, x1 - .84)]
        B.box((x0 + .12, y - .075, 1.42), (x1 - .12, y - .06, 3.18), "sign", sides={"+y": None}) if near else None
        if near: B.word("JÄTEASEMA", .72, (x0 + x1) / 2, y - .075, 2.05, .03 if lod == 0 else .01, 3 if lod == 0 else 2, "green", edges=lod == 0); B.box((x0 + .35, y - .085, 1.66), (x1 - .35, y - .075, 1.76), "green", sides={"+y": None})
    if near:
        def sign(x, y, z, w, h, reg, face="-y"):
            B.box((x - .035, y, -.1), (x + .035, y + .07, z + h), "mast", sides={"-z": None}); f = (reg, lambda p: (p[0] - x + w / 2) / w, lambda p: (p[2] - z) / h); B.box((x - w / 2, y - .03, z), (x + w / 2, y, z + h), "steel", sides={"-y": f})
        sign(1.35, gy - .1, 2.0, 1.6, .43, "s_tulo")


# ================================================================= yard furniture
CONT = ((13.0, "rust", "l_metal", "s_metalli"), (18.2, "green", "l_wood", "s_puu"), (23.4, "blue", "l_card", "s_pahvi"), (28.6, "grey", "bagw", "s_lasi"))
def container(B, lod, cx, col, load, word):
    """Hook-lift roll-off container, 6.0 x 2.45 x 2.2 m, its doors to the yard."""
    x0, x1, y0, y1, h = cx - 1.22, cx + 1.22, -38.9, -32.9, 2.2; b = .18; t = .07
    if lod == 3: B.box((x0, y0, 0), (x1, y1, h), col, sides={"-z": None, "+z": "card" if load == "l_card" else "wood" if load == "l_wood" else "steel"}); return
    for q, o in ((((x0, y0), (x1, y0)), 0), (((x1, y0), (x1, y1)), 0), (((x1, y1), (x0, y1)), 0), (((x0, y1), (x0, y0)), 0)): (ax, ay), (bx, by) = q; B.new(); B.flat([(ax, ay, b), (bx, by, b), (bx, by, h), (ax, ay, h)], col)
    B.new(); ri = [(x0 + t, y0 + t), (x1 - t, y0 + t), (x1 - t, y1 - t), (x0 + t, y1 - t)]; ro = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]; nx, ny = ((4, 8), (2, 4), (1, 2))[lod]; r = random.Random(int(cx * 10))
    P = [[(x0 + t + (x1 - x0 - 2 * t) * i / nx, y0 + t + (y1 - y0 - 2 * t) * j / ny, 1.62 + (.42 * math.sin(math.pi * i / nx) * math.sin(math.pi * j / ny) + r.uniform(-.08, .12) if 0 < i < nx and 0 < j < ny else 0)) for i in range(nx + 1)] for j in range(ny + 1)]
    for i in range(4): m = (i + 1) % 4; B.flat([(*ro[i], h), (*ro[m], h), (*ri[m], h), (*ri[i], h)], col); B.flat([(*ri[i], h), (*ri[m], h), (*ri[m], 1.62), (*ri[i], 1.62)], "dark" if False else col)
    B.new()
    for j in range(ny):
        for i in range(nx): q = [P[j][i], P[j][i + 1], P[j + 1][i + 1], P[j + 1][i]]; B.flat(q, (load, lambda p: (p[1] - y0) / 6, lambda p: (p[0] - x0) / 2.44) if load != "bagw" else "bagw", True)
    if lod < 2:
        for x in (x0 + .55, x1 - .67): B.box((x, y0 + .1, -.02), (x + .12, y1 - .1, b), "dark", sides={"-z": None, "+z": None})
        B.new(); B.flat([(x0, y1, b), (x1, y1, b), (x1, y0, b), (x0, y0, b)], "dark")
        m = 8 if lod == 0 else 3
        for i in range(m):                                                      # ribs down the long sides
            y = y0 + .12 + (y1 - y0 - .32) * i / (m - 1)
            for a, c, out in ((x0 - .06, x0, "+x"), (x1, x1 + .06, "-x")): B.box((a, y, b), (c, y + .09, h - .1), col, sides={out: None})
        for a, c, out in ((x0 - .07, x0, "+x"), (x1, x1 + .07, "-x")): B.box((a, y0, h - .1), (c, y1, h), col, sides={out: None})
    if lod == 0:
        B.box((cx - .04, y1, b), (cx + .04, y1 + .05, h - .05), col, sides={"-y": None})
        for s in (-1, 1): B.cone((cx + s * .3, y1 + .06, b + .1), (cx + s * .3, y1 + .06, h - .1), .025, .025, 6, "steel"); B.box((min(cx + s * .3, cx + s * .62), y1 + .04, 1.0), (max(cx + s * .3, cx + s * .62), y1 + .08, 1.05), "steel"); B.box((cx + s * 1.22 - .1, y1, b), (cx + s * 1.22 + .1, y1 + .06, h), col, sides={"-y": None})
        for x in (x0 + .61, x1 - .61): B.cone((x - .12, y1 - .25, .1), (x + .12, y1 - .25, .1), .1, .1, 8, "steel"); B.cone((x - .12, y0 + .25, .1), (x + .12, y0 + .25, .1), .1, .1, 8, "steel")
        B.bar((cx - .35, y0 - .06, .3), (cx, y0 - .12, 1.35), .09, "dark"); B.bar((cx + .35, y0 - .06, .3), (cx, y0 - .12, 1.35), .09, "dark")
        if load == "bagw": litter(B, lambda x, y: 1.75, lambda r: (r.uniform(cx - .8, cx + .8), r.uniform(y0 + .6, y1 - .6)), 12, 9, .8, ("tank", "bagw", "steel"))
    if lod < 2:                                                                 # its board, on a post beside the doors
        px = x1 + .75; B.box((px - .04, y1 - .4, -.1), (px + .04, y1 - .32, 2.9), "mast", sides={"-z": None}); B.box((px - .8, y1 - .32, 2.35), (px + .8, y1 - .28, 2.78), "steel", sides={"+y": (word, lambda p: (px + .8 - p[0]) / 1.6, lambda p: (p[2] - 2.35) / .43)})


def bays(B, lod):
    """Two open bays of stacked concrete blocks along the east fence: garden waste and crushed stone."""
    x0, x1, t, h = 34.0, 41.4, .6, .8; Y = (-27.0, -18.0, -9.0)
    def row(p, q, r, z, along):
        n = max(1, round((q - p) / 2.4))
        for i in range(n):
            e = .012 * (-1) ** (i + int(z / h)); u0, u1 = p + (q - p) * i / n, p + (q - p) * (i + 1) / n; lo = (u0, r + e, z) if along == "x" else (r + e, u0, z); hi = (u1, r + t + e, z + h) if along == "x" else (r + t + e, u1, z + h); k = .13 * ((i * 3 + int(z / h) * 2) % 4)
            f = ("conc", lambda p_: min(1, k + ((p_[0] - lo[0]) + (p_[1] - lo[1])) / 8), lambda p_: .04 + .17 * (p_[2] - lo[2]) / h + .2 * (int(k * 8) % 4)); B.box(lo, hi, f, sides={"-z": None if z == 0 else "conc_"})
    if lod == 0:
        for k in range(3):
            z = k * h; m = (0, 0, 1.8)[k]; row(Y[0] - t / 2, Y[2] + t / 2, x1 - t, z, "y")
            for y in Y: row(x0 + m, x1 - t - .013, y - t / 2, z, "x")
    else:
        B.box((x1 - t, Y[0] - t / 2, 0), (x1, Y[2] + t / 2, 3 * h), "conc_", sides={"-z": None}); [B.box((x0 + .8, y - t / 2, 0), (x1 - t, y + t / 2, 3 * h), "conc_", sides={"-z": None, "+x": None}) for y in Y]
    for yc, tex, sd, hh in ((-22.5, "l_wood", 1, 1.9), (-13.5, "soil", 2, 2.2)):
        s = (.625, 1.25, 2.5, 2.5)[lod]; a, b, c, d = x0 + .1, x1 - t + .05, yc - 4.25, yc + 4.25; nx, ny = math.ceil((b - a) / s), math.ceil((d - c) / s); B.new()
        def top(x, y): return max(-.06, hh * step(a + .1, a + 4.2, x) * (1 - .35 * (abs(y - yc) / 4.2) ** 2) + (.20 if tex == "soil" else .42) * noise.noise(V((x * .9, y * .9, sd))) - .12)
        P = lambda i, j: (lambda x, y: (x, y, top(x, y)))(a + (b - a) * i / nx, c + (d - c) * j / ny)
        for j in range(ny):
            for i in range(nx):
                q = [P(i, j), P(i + 1, j), P(i + 1, j + 1), P(i, j + 1)]
                if max(p[2] for p in q) < .0: continue
                if tex == "soil": uv = [ground("soil", (i + u) * s, (j + v) * s) for u, v in ((0, 0), (1, 0), (1, 1), (0, 1))]
                else: X, Y_, W_, H_ = L.R[tex]; m1, m2 = round(5.0 / s) or 1, max(1, round(2.5 / s)); uv = [((X + 3 + (W_ - 6) * tri((i + u) / m1)) / L.SIZE, (Y_ + 3 + (H_ - 6) * tri((j + v) / m2)) / L.SIZE) for u, v in ((0, 0), (1, 0), (1, 1), (0, 1))]
                for t3 in ((0, 1, 2), (0, 2, 3)) if (i + j) % 2 else ((0, 1, 3), (1, 2, 3)): B.face([q[k] for k in t3], [uv[k] for k in t3], True)
        if lod < 2: w = "s_risut" if tex != "soil" else "s_kivi"; B.box((x1 - t - .06, yc - 1.0, 2.5), (x1 - t, yc + 1.0, 3.03), "steel", sides={"-x": (w, lambda p: (yc + 1.0 - p[1]) / 2.0, lambda p: (p[2] - 2.5) / .53)}); [B.box((x1 - t, yc + q, 2.35), (x1 - t + .06, yc + q + .06, 3.0), "mast") for q in (-.7, .64)]
        if lod == 0 and tex != "soil":
            r = random.Random(3)
            for i in range(15): x, y = r.uniform(a + 1.6, b - .4), r.uniform(c + .6, d - .6); z = top(x, y); an, l = r.uniform(0, 6.28), r.uniform(.5, 1.1); B.bar((x - l * math.cos(an), y - l * math.sin(an), z - .05), (x + l * math.cos(an), y + l * math.sin(an), z + r.uniform(.15, .5)), r.uniform(.03, .06), "brown" if i % 3 else "tank")


def bins(B, lod):
    """New bins waiting for their yards: a row of 660s and 240s in the colours the lorry collects."""
    x = 9.6
    for i, (w, d, h, c) in enumerate(((1.25, .77, 1.12, "green"), (1.25, .77, 1.12, "green"), (1.25, .77, 1.12, "brown"), (.58, .72, 1.0, "green"), (.58, .72, 1.0, "grey"), (.58, .72, 1.0, "brown"), (.58, .72, 1.0, "green"))):
        y = -19.2 + .45; k = .07; X0, X1, Y0, Y1 = x, x + w, -14.6, -14.6 + d; x = X1 + .16; B.new()
        lo = [(X0 + k, Y0 + k, .1), (X1 - k, Y0 + k, .1), (X1 - k, Y1 - k, .1), (X0 + k, Y1 - k, .1)]; hi = [(X0, Y0, h - .12), (X1, Y0, h - .12), (X1, Y1, h - .12), (X0, Y1, h - .12)]
        for j in range(4): m = (j + 1) % 4; B.new(); B.flat([lo[j], lo[m], hi[m], hi[j]], c)
        B.new(); B.flat(lo[::-1], c); B.box((X0 - .03, Y0 - .04, h - .13), (X1 + .03, Y1 + .03, h - .06), c); B.box((X0 + .04, Y0 + .02, h - .06), (X1 - .04, Y1 - .04, h), c, sides={"-z": None})
        for wx in ((X0 + .06, X1 - .12) if lod == 0 else ()):
            for wy in ((Y0 + .15, Y1 - .15) if w > 1 else (Y1 - .1,)): B.cone((wx, wy, .1), (wx + .06, wy, .1), .1, .1, 6, "black")
BINS = (9.55, 17.0, -14.7, -13.75)


def masts(B, lod):
    for x, y, a in MASTS:
        c, s = math.cos(a), math.sin(a); n = 6 if lod == 0 else 5
        if lod < 2: B.cone((x, y, -.1), (x, y, .35), .28, .28, n, "conc_", None)
        B.cone((x, y, .3 if lod < 2 else -.1), (x, y, 11.0), .11, .06, n if lod < 2 else 3, "mast", None); B.bar((x - s * .9, y + c * .9, 10.9), (x + s * .9, y - c * .9, 10.9), .09, "mast")
        for q in (-.65, .65) if lod < 2 else (): R = Matrix.Translation((x - s * q, y + c * q, 10.95)) @ Matrix.Rotation(a, 4, "Z") @ Matrix.Rotation(.45, 4, "Y"); B.box((.05, -.24, -.06), (.5, .24, .08), "dark", R, sides={"-z": "lamp"})
MASTS = ((9.0, -29.5, math.pi / 2), (-11.0, 5.2, -math.pi / 4), (41.2, 4.5, -math.pi * .75), (-37.0, -38.4, math.pi / 4))


def fence(B, lod):
    """Wire fence on steel posts round the lot, open at the two lanes."""
    X, Y, F = lot.FX, lot.FY, lot.GATE_Y; runs = [[(-5.1, F), (-X, F), (-X, Y), (X, Y), (X, F), (7.85, F)], [(.35, F), (2.35, F)]]
    for run in runs:
        for (ax, ay), (bx, by) in zip(run, run[1:]):
            m = max(1, round(math.hypot(bx - ax, by - ay) / (3.3, 7.5, 9.0, 60)[lod])); w = (.06, .08, .1, .1)[lod]; ln = lambda z, r: B.bar((ax, ay, z), (bx, by, z), r, "mast")
            for i in range(m) if lod < 3 else (): x, y = ax + (bx - ax) * i / m, ay + (by - ay) * i / m; B.box((x - w / 2, y - w / 2, -.12), (x + w / 2, y + w / 2, 2.0), "mast", sides={"-z": None})
            ln(1.97, (.045, .06, .09, .1)[lod])
            if lod < 1: ln(.12, .03)
            for z in ((.42, .73, 1.04, 1.35, 1.66), (.75, 1.35), (1.0,), (1.0,))[lod]: ln(z, (.016, .035, .07, .09)[lod])


def paint(B, lod):
    """Lines and arrows on the yard."""
    if lod > 1: return
    z = (.012, .03)[lod]; flat = lambda p, c="white": (B.new(), B.flat([(x, y, z) for x, y in p], c)); rect = lambda x0, y0, x1, y1, c="white": flat([(x0, y0), (x1, y0), (x1, y1), (x0, y1)], c)
    rect(3.5, -34.6, 6.7, -34.3)                                               # stop line before the bridge
    for x, y, s in ((5.1, -37.6, 1), (-2.3, -33.0, -1), (-2.3, -20.5, -1)): rect(x - .09, min(y, y + s * 1.5), x + .09, max(y, y + s * 1.5)); q = [(x - .38, y + s * 1.5), (x + .38, y + s * 1.5), (x, y + s * 2.5)]; flat(q if s > 0 else q[::-1])
    for y in (lot.DOOR_Y - 2.0, lot.DOOR_Y + 1.88): rect(-8.7, y, -4.0, y + .12, "yellow")                       # guide lines for backing in
    for cx, *_ in CONT:
        for x in (cx - 1.75, ): rect(x, -38.9, x + .1, -32.2)


def gulls(B, at):
    r = random.Random(8)
    for x, y in ((14.5, 26.5), (18.2, 27), (30.5, 24), (27, 15)):
        B.T = Matrix.Translation((x, y, at(x, y) + .02)) @ Matrix.Rotation(r.uniform(0, 6.28), 4, "Z"); B.cone((0, -.17, .2), (0, .2, .15), .085, .03, 5, "gull"); B.cone((0, -.17, .26), (0, -.26, .30), .055, .03, 5, "gull", None); B.box((-.09, -.1, .19), (.09, .24, .215), "steel"); B.box((-.015, -.02, -.05), (.015, .01, .14), "yellow"); B.T = None


def build_lod(lod):
    B = Build(); C = {}
    def part(name, f): n = sum(len(q.verts) - 2 for q in B.bm.faces); r = f(); C[name] = sum(len(q.verts) - 2 for q in B.bm.faces) - n; return r
    base, waste = part("mound", lambda: grid_mound(B, lod)); part("hall", lambda: hall(B, lod)); part("office", lambda: office(B, lod)); part("booth", lambda: booth(B, lod)); part("bridge", lambda: bridge(B, lod)); part("gate", lambda: gate(B, lod)); part("bays", lambda: bays(B, lod)); part("fence", lambda: fence(B, lod)); part("paint", lambda: paint(B, lod)); part("gas", lambda: gas_station(B, lod))
    for c in CONT: part("cont" + c[1], lambda: container(B, lod, *c))
    if lod < 3:
        part("wells", lambda: wells(B, lod, base)); part("masts", lambda: masts(B, lod)); part("compactor", lambda: compactor(B, lod, waste))
    if lod < 2: part("bins", lambda: bins(B, lod)); part("litter", lambda: litter(B, waste, lambda r: (r.uniform(12.5, 33.5), r.uniform(10.5, 21.5)), 42 if lod == 0 else 6, 2, 1.15 if lod == 0 else 1.7))
    if lod == 3: z = base(24, 23); B.box((22, 20.5, z - .5), (26, 25.5, z + 2.6), "yellow", sides={"-z": None})
    if lod == 0: part("gulls", lambda: gulls(B, waste))
    print("STATS parts", lod, C); return B.done("%s_LOD%d" % (L.ASSET, lod))


if __name__ == "__main__":
    for o in list(bpy.data.objects): bpy.data.objects.remove(o, do_unlink=True)
    bpy.ops.wm.save_as_mainfile(filepath=os.path.join(HERE, "source.blend")); mat = A.material(); col = bpy.context.scene.collection
    for k in range(4):
        o = build_lod(k); o.data.materials.append(mat); col.objects.link(o); o.data.calc_loop_triangles(); v = o.data.vertices
        print("STATS LOD%d" % k, len(o.data.loop_triangles), [tuple(round(f(p.co[i] for p in v), 2) for i in range(3)) for f in (min, max)])
    print(A.export_all()); bpy.ops.wm.save_mainfile()
