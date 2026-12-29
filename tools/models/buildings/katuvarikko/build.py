# SPDX-License-Identifier: GPL-2.0-only

"""Street maintenance depot, LOD0-3: Blender -b --factory-startup -P build.py. Lot centre is the origin, street on -Y."""
import math, os, sys
import bmesh, bpy
from mathutils import Vector as V, Matrix, noise
from mathutils.geometry import tessellate_polygon
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.join(HERE, "..", "scripts")]; sys.dont_write_bytecode = True
import asset_build, depot_atlas as L, signs
A = asset_build.Asset(L.ASSET, HERE, L.VARIANTS, L.DEFAULT_VARIANT)
SIGN = "PUHTAANAPITO"
X0, X1, Y0, Y1, H, RY, RZ, T = -5.0, 10.0, 4.0, 16.0, 5.4, 10.0, 6.1, .2     # hall: walls, eave, ridge, wall thickness
M = (RZ - H) / (RY - Y0)                                                     # roof slope
DOORS = (-1.0, 6.0); DW, DH = 4.0, 4.0                                       # sectional doors: closed, open
OX, OY, OZ = (-14.0, -5.0), (6.0, 15.0), 3.2                                 # office
PL, BPL = .36, 3.5 * .085                                                    # plinth heights: hall, office
BX, BY = (11.5, 17.9), (8.6, 14.4)                                           # grit bay, outside
UP = V((0, 0, 1))


class Build:
    def __init__(s): s.bm = bmesh.new(); s.uv = s.bm.loops.layers.uv.new("UVMap"); s.inn = False; s.new()
    def new(s): s.d = {}
    def vert(s, p):
        k = tuple(round(c, 5) for c in p)
        if k not in s.d: s.d[k] = s.bm.verts.new(p)
        return s.d[k]
    def face(s, pts, uvs, smooth=False):
        vs = [s.vert(p) for p in pts]
        if len(set(vs)) < 3: return
        f = s.bm.faces.new(vs); f.smooth = smooth
        for l, u in zip(f.loops, uvs): l[s.uv].uv = u
    def flat(s, pts, sw, smooth=False):
        """A face in one plain colour; or (region, fu, fv) for artwork."""
        if isinstance(sw, tuple): return s.region(pts, *sw, smooth=smooth)
        if s.inn and "in_" + sw in L.SWATCH: sw = "in_" + sw
        x, y, w, h = L.SWATCH[sw]; n = len(pts)
        ex = [max(p[i] for p in pts) - min(p[i] for p in pts) for i in range(3)]; i, j = sorted(sorted(range(3), key=lambda k: -ex[k])[:2]); lo = [min(p[k] for p in pts) for k in range(3)]; m = max(ex) or 1
        s.face(pts, [((x + w * (.2 + .6 * (p[i] - lo[i]) / m)) / L.SIZE, (y + h * (.2 + .6 * (p[j] - lo[j]) / m)) / L.SIZE) for p in pts], smooth)
    def region(s, pts, name, fu, fv, smooth=False):
        x, y, w, h = L.R[name]; e = 1.5
        s.face(pts, [((x + e + (w - 2 * e) * fu(p)) / L.SIZE, (y + e + (h - 2 * e) * fv(p)) / L.SIZE) for p in pts], smooth)
    def box(s, a, b, sw, M=None, sides=None):
        """Closed box; sides maps -z +z -y +x +y -x to another colour, or None to leave a hidden side out."""
        s.new(); (x0, y0, z0), (x1, y1, z1) = a, b
        p = [V(q) for q in ((x0,y0,z0),(x1,y0,z0),(x1,y1,z0),(x0,y1,z0),(x0,y0,z1),(x1,y0,z1),(x1,y1,z1),(x0,y1,z1))]
        if M: p = [M @ q for q in p]
        for k, q in zip(("-z", "+z", "-y", "+x", "+y", "-x"), ((0,3,2,1),(4,5,6,7),(0,1,5,4),(1,2,6,5),(2,3,7,6),(3,0,4,7))):
            c = (sides or {}).get(k, sw)
            if c: s.flat([p[i] for i in q], c)
    def bar(s, a, b, w, sw, h=None):
        a, b = V(a), V(b); d = b - a; h = h or w
        s.box((-w/2, -h/2, 0), (w/2, h/2, d.length), sw, Matrix.Translation(a) @ d.to_track_quat("Z", "Y").to_matrix().to_4x4())
    def cone(s, a, b, r0, r1, n, sw, cap0="same", cap1="same", inside=False):
        """Round bar, frustum or disc from a to b with smooth sides."""
        a, b = V(a), V(b); q = (b - a).to_track_quat("Z", "Y").to_matrix(); R = lambda c, r: [tuple(c + q @ V((r * math.cos(2*math.pi*i/n), r * math.sin(2*math.pi*i/n), 0))) for i in range(n)]
        p0, p1 = R(a, r0), R(b, r1); s.new()
        for i in range(n):
            j = (i + 1) % n
            if isinstance(sw, tuple): x, y, w, h = L.R[sw[0]]; uv = [((x + 2 + (w - 4) * u) / L.SIZE, (y + 2 + (h - 4) * v) / L.SIZE) for u, v in ((i/n, 0), ((i+1)/n, 0), ((i+1)/n, 1), (i/n, 1))]; t = -1 if inside else 1; s.face((p0[i], p0[j], p1[j], p1[i])[::t], uv[::t], True)
            else: s.flat((p0[i], p0[j], p1[j], p1[i]), sw, True)
        s.new(); sc = sw if isinstance(sw, str) else "black"
        if cap0: s.flat(p0[::-1], sc if cap0 == "same" else cap0)
        s.new()
        if cap1: s.flat(p1, sc if cap1 == "same" else cap1)
    def tube(s, pts, r, n, sw):
        for a, b in zip(pts, pts[1:]): s.cone(a, b, r, r, n, sw)
    def coil(s, c, R, r, n, m, sw, axis=0):
        """A ring of hose round the x (0) or y (1) axis."""
        s.new(); ring = []
        for i in range(n):
            t = 2*math.pi*i/n; o = []
            for k in range(m):
                f = 2*math.pi*k/m; q = (R + r*math.cos(f)); a = (r*math.sin(f), q*math.cos(t), q*math.sin(t))
                o.append((c[0]+a[0], c[1]+a[1], c[2]+a[2]) if axis == 0 else (c[0]+a[1], c[1]-a[0], c[2]+a[2]))
            ring.append(o)
        for i in range(n):
            for k in range(m): s.flat((ring[i][k], ring[(i+1) % n][k], ring[(i+1) % n][(k+1) % m], ring[i][(k+1) % m]), sw, True)
    def slab(s, o, u, W, zs, t, holes, out, inn, rev, ends=True):
        """Wall t thick with real openings. o: outer foot, u: along (outward = u x Z). out/inn: (u, z) -> uv, or a colour."""
        s.new(); o, u = V(o), V(u); n = u.cross(UP); P = lambda a, z, d=0: tuple(o + u*a + UP*z - n*d)
        us = sorted({0, W, *[q for h in holes for q in h[:2]]}); zs = sorted({*zs, *[q for h in holes for q in h[2:4]]})
        void = lambda i, j: not (0 <= i < len(us)-1 and 0 <= j < len(zs)-1) or any(h[0]-1e-6 <= us[i] and us[i+1] <= h[1]+1e-6 and h[2]-1e-6 <= zs[j] and zs[j+1] <= h[3]+1e-6 for h in holes)
        def put(f, q, d): pts = [P(a, z, d) for a, z in q]; s.flat(pts, f) if isinstance(f, (str, tuple)) else s.face(pts, [f(a, z) for a, z in q])
        for i in range(len(us)-1):
            for j in range(len(zs)-1):
                if void(i, j): continue
                a, b, c, d = us[i], us[i+1], zs[j], zs[j+1]
                put(out, ((a, c), (b, c), (b, d), (a, d)), 0)
                if inn: put(inn, ((b, c), (a, c), (a, d), (b, d)), t)
                for vi, vj, p, q in ((i-1, j, (a, d), (a, c)), (i+1, j, (b, c), (b, d)), (i, j-1, (a, c), (b, c)), (i, j+1, (b, d), (a, d))):
                    if void(vi, vj) and (ends or 0 <= vi < len(us)-1): s.flat((P(*q), P(*p), P(*p, t), P(*q, t)), rev if 0 <= vi < len(us)-1 and 0 <= vj < len(zs)-1 else "conc_" if q[1] <= PL+.01 and p[1] <= PL+.01 else "clad_")
    def word(s, text, size, x, y, z, depth, n, sw):
        w, shapes = signs.word(text, n); x0 = x - w * size / 2
        for loops in shapes:
            s.new(); P = lambda p, d: (x0 + p[0]*size, y - d, z + p[1]*size); pts = [p for l in loops for p in l]
            for t in tessellate_polygon([[V((*p, 0)) for p in l] for l in loops]):
                a, b, c = (pts[i] for i in t)
                if (b[0]-a[0])*(c[1]-a[1]) - (b[1]-a[1])*(c[0]-a[0]) < 0: b, c = c, b
                s.flat([P(a, depth), P(b, depth), P(c, depth)], sw)
            for l in loops:
                area = sum(l[i-1][0]*l[i][1] - l[i][0]*l[i-1][1] for i in range(len(l)))
                if (area < 0) == (l is loops[0]): l = l[::-1]
                for i in range(len(l)): a, b = l[i-1], l[i]; s.flat([P(a, 0), P(b, 0), P(b, depth), P(a, depth)], sw)
        return w * size
    def done(s, name):
        zero = [f for f in s.bm.faces if f.calc_area() < 1e-7]
        if zero: print(name, "ZERO-AREA", len(zero), [tuple(round(c, 3) for c in f.calc_center_median()) for f in zero[:4]])
        bmesh.ops.triangulate(s.bm, faces=[f for f in s.bm.faces if len(f.verts) > 4])
        me = bpy.data.meshes.new(name); s.bm.to_mesh(me); s.bm.free(); return bpy.data.objects.new(name, me)


def band(name, shift=0.0):
    y0, n, h, t = L.BANDS[name]; return lambda u, z: ((u + shift) / t, (y0 + min(z, h) / h * n) / L.SIZE)
def wrap(q, p):                       # there and back again, so a region repeats without a seam
    q = (q / p) % 2; return q if q <= 1 else 2 - q
def plan(name, px, py, o=(0, 0)): return (name, lambda p: wrap(p[0] - o[0], px), lambda p: wrap(p[1] - o[1], py))
rz = lambda y, up=0.0: H + M * (min(y, 2*RY - y) - Y0) + up      # underside of the roof


def disc_brush(B, c, axis, r, n):
    """Side brush: hub plate with a skirt of bristles, axis pointing at the bristle side."""
    c, a = V(c), V(axis).normalized(); k = "in_bristle" if B.inn else "bristle"
    B.cone(c - a*.04, c + a*.03, r*.58, r*.58, n, "dark"); B.cone(c - a*.13, c - a*.03, r*.16, r*.16, 8, "steel")
    B.cone(c + a*.26, c + a*.02, r, r*.56, n, (k,), None, None)
    B.cone(c + a*.16, c + a*.26, r*.42, r, n, (k,), None, None, inside=True); B.cone(c + a*.12, c + a*.16, r*.42, r*.42, n, "black", None, "black")


def roll_brush(B, a, b, r, n):
    k = "in_bristle" if B.inn else "bristle"; a, b = V(a), V(b); d = (b - a).normalized(); B.cone(a - d*.12, b + d*.12, .06, .06, 8, "steel")
    m = 4
    for i in range(m): B.cone(a + (b-a)*i/m, a + (b-a)*(i+.93)/m, r, r, n, (k,), "wood" if not B.inn else "in_wood", "wood" if not B.inn else "in_wood")


def window(B, o, u, u0, u1, z0, z1, mull=1, glass="pane", d=.12):
    """Frame, mullions and one glass pane set d deep in an opening of a wall."""
    o, u = V(o), V(u); n = u.cross(UP); R = Matrix((u, -n, UP)).transposed().to_4x4(); F = Matrix.Translation(o) @ R; f = .06
    B.box((u0+.01, d+.035, z0+.01), (u1-.01, d+.05, z1-.01), "black", F, sides={"-y": (glass, lambda p: ((V(p)-o).dot(u)-u0)/(u1-u0), lambda p: (p[2]-z0)/(z1-z0)), "+y": None, "+x": None, "-x": None, "+z": None, "-z": None})
    for a, b, c, e in ((u0, u0+f, z0, z1), (u1-f, u1, z0, z1), (u0+f, u1-f, z0, z0+f), (u0+f, u1-f, z1-f, z1)): B.box((a, d, c), (b, d+.05, e), "dark", F, sides={"+y": None})
    for i in range(1, mull+1): x = u0+(u1-u0)*i/(mull+1); B.box((x-f/2, d, z0+f), (x+f/2, d+.05, z1-f), "dark", F, sides={"+y": None, "+z": None, "-z": None})
    if z0 > .3: B.box((u0-.04, -.05, z0-.03), (u1+.04, d, z0+.004), "dark", F)


def hall(B, lod):
    near = lod < 2; W, D = X1-X0, Y1-Y0; ext = band("clad" if lod == 0 else "rib", X0); inn = band("inner"); zs = [0, PL, H]
    d = [(c-X0-DW/2, c-X0+DW/2) for c in DOORS]
    if not near:                                                          # closed block; the open door a dark picture of a room
        cs = [((X0, Y0), (1, 0), W), ((X1, Y0), (0, 1), D), ((X1, Y1), (-1, 0), W), ((X0, Y1), (0, -1), D)]
        holes = [(d[1][0], d[1][1], 0, DH)] if lod == 2 else []
        for k, ((x, y), u, w) in enumerate(cs): B.slab((x, y, 0), (*u, 0), w, zs, .5, holes if k == 0 else [], ext, None, "in_conc_", ends=False)
        if lod == 2: B.inn = True; B.box((DOORS[1]-DW/2, Y0+.5, .02), (DOORS[1]+DW/2, Y0+3, DH), "wood", sides={"-y": None, "-z": "conc_"}); B.inn = False
        if lod == 2:                                                       # turn that box inside out
            fs = [f for f in B.bm.faces if all(Y0+.49 < v.co.y < Y0+3.01 and DOORS[1]-DW/2-.01 < v.co.x < DOORS[1]+DW/2+.01 for v in f.verts)]; bmesh.ops.reverse_faces(B.bm, faces=fs)
    else:
        B.slab((X0, Y0, 0), (1, 0, 0), W, zs, T, [(a, b, 0, DH) for a, b in d], ext, inn, "dark")
        B.slab((X1, Y1, 0), (-1, 0, 0), W, zs, T, [], ext, inn, "dark")
        B.slab((X1, Y0+T, 0), (0, 1, 0), D-2*T, zs, T, [], band("clad" if lod == 0 else "rib", T), inn, "dark"); B.slab((X0, Y1-T, 0), (0, -1, 0), D-2*T, zs, T, [], band("clad" if lod == 0 else "rib", T), inn, "dark")
    for x, sg in ((X1, 1), (X0, -1)):                                      # gable triangles, inside and out
        tri = [(Y0, H), (Y1, H), (RY, RZ)]
        for xx, f, s_ in ((x, band("clad" if lod == 0 else "rib"), sg), (x-sg*T, inn, -sg)):
            if s_ != sg and not near: continue
            B.new(); q = tri if s_ > 0 else tri[::-1]; B.face([(xx, y, z) for y, z in q], [f((y-Y0)*sg, z) for y, z in q])
    # roof: two slopes, 0.16 thick, 0.4 m over the walls; its underside is a ceiling inside and a soffit outside
    ov, th = .4, .16; xs = [X0-.3, X0+T, X1-T, X1+.3]; ys = [Y0-ov, Y0+T, RY, Y1-T, Y1+ov]; zu = lambda y: rz(y)
    for i in range(3):
        for j in range(4):
            B.new(); B.flat([(xs[i], ys[j], zu(ys[j])), (xs[i], ys[j+1], zu(ys[j+1])), (xs[i+1], ys[j+1], zu(ys[j+1])), (xs[i+1], ys[j], zu(ys[j]))], "in_ceil" if i == 1 and j in (1, 2) else "soffit")
    pr = lambda p: wrap(p[0]-X0, 3.0); far = ("roof", pr, lambda p: wrap(p[1], 3.1))
    for a, b in ((Y0-ov, RY), (RY, Y1+ov)):
        e = [xs[0]] + [X0+3*i for i in range(1, 5)] + [xs[3]]                  # quads 3 m wide, so the painted seams repeat
        for q0, q1 in zip(e, e[1:]): B.new(); B.flat([(q0, a, zu(a)+th), (q1, a, zu(a)+th), (q1, b, zu(b)+th), (q0, b, zu(b)+th)], "roof_" if lod == 0 else far)
    for x, sg in ((xs[0], -1), (xs[3], 1)):
        B.new(); q = [(ys[0], zu(ys[0])), (RY, RZ), (ys[4], zu(ys[4])), (ys[4], zu(ys[4])+th), (RY, RZ+th), (ys[0], zu(ys[0])+th)]
        for f in ([q[0], q[1], q[4], q[5]], [q[1], q[2], q[3], q[4]]): f = f if sg > 0 else f[::-1]; B.flat([(x, y, z) for y, z in f], "dark")
    for y, sg in ((ys[0], -1), (ys[4], 1)): q = [(xs[0], y, zu(y)), (xs[3], y, zu(y)), (xs[3], y, zu(y)+th), (xs[0], y, zu(y)+th)]; B.new(); B.flat(q if sg < 0 else q[::-1], "dark")
    if lod == 0:
        for i in range(26):                                                 # standing seams
            x = xs[0]+.02+i*.6231
            for a, b in ((Y0-ov, RY), (RY, Y1+ov)): B.box((0, 0, 0), (1, 1, 1), "seam", Matrix(((.035, 0, 0, x), (0, b-a, 0, a), (0, zu(b)-zu(a), .05, zu(a)+th-.01), (0, 0, 0, 1))), sides={"-z": None, "+y" if b == RY else "-y": None})
        B.box((xs[0], RY-.16, RZ+th-.02), (xs[3], RY+.16, RZ+th+.05), "dark")
    if near:                                                                # gutters and downpipes, both eaves
        for y, sg in ((ys[0], -1), (ys[4], 1)):
            z = zu(y)+.10; a, b = sorted((y, y+sg*.15)); B.box((xs[0], a, z-.13), (xs[3], b, z), "dark", sides={"+z": "black"})
            wy = Y0 if sg < 0 else Y1
            for x in (X0+.18, X1-.18):
                p = [(x, y+sg*.075, z-.12), (x, y+sg*.075, z-.24), (x, wy+sg*.10, z-.58), (x, wy+sg*.10, .24), (x, wy+sg*.24, .12)]
                if lod == 0:
                    B.tube(p, .05, 8, "dark")
                    for zz in (1.4, 3.4): B.box((x-.07, min(wy, wy+sg*.13), zz), (x+.07, max(wy, wy+sg*.13), zz+.03), "steel")
                else: B.bar(p[2], p[3], .09, "dark")
    if lod == 0:                                                            # snow guard over the doors, roof ventilators
        for dz in (.12, .24): B.tube([(X0+.2, 4.5, rz(4.5)+th+dz), (X1-.2, 4.5, rz(4.5)+th+dz)], .018, 6, "steel")
        for i in range(8): x = X0+.4+i*2.028; B.bar((x, 4.5, rz(4.5)+th-.02), (x, 4.5, rz(4.5)+th+.28), .03, "steel"); B.bar((x, 4.75, rz(4.75)+th-.01), (x, 4.5, rz(4.5)+th+.24), .025, "steel")
    if lod < 3:
        for x in (0.0, 5.0):
            y = 11.2; z = rz(y)+th; n = 12 if lod == 0 else 8; B.cone((x, y, z-.1), (x, y, z+.55), .24, .24, n, "steel", None, None); B.cone((x, y, z+.52), (x, y, z+.66), .38, .36, n, "steel", "black"); B.cone((x, y, z+.66), (x, y, z+.76), .36, .06, n, "steel", None)
    if lod == 0:                                                            # the ribs of the sheet, 0.2 m apart, and its trims
        def ribs(o, u, us, top, bot=lambda q: PL+.05, shift=0.0, gaps=()):
            o, u = V(o), V(u); n = u.cross(UP); f = band("clad", shift)
            q = us[0]
            while q < us[1]:
                zz = [(bot(q), top(q))]
                for a, b, h0, h1 in gaps:
                    if a-.05 < q < b+.05: zz = [s_ for z0, z1 in zz for s_ in ((z0, min(z1, h0)), (max(z0, h1), z1)) if s_[1]-s_[0] > .05]
                for z0, z1 in zz:
                    B.new(); E = [(q-.05, 0), (q-.028, .03), (q+.028, .03), (q+.05, 0)]; P = lambda e, z: tuple(o+u*e[0]+n*e[1]+UP*z)
                    for a, b in zip(E, E[1:]): B.face((P(a, z0), P(b, z0), P(b, z1), P(a, z1)), [f(a[0], z0), f(b[0], z0), f(b[0], z1), f(a[0], z1)])
                    z0 > 4 and B.flat([P(e, z0) for e in E[::-1]], "clad_")    # the other feet stand on the trim
                q += .2
        g = [(a-.2, b+.2, 0, DH+.2) for a, b in d]
        ribs((X0, Y0, 0), (1, 0, 0), (.3, W-.2), lambda q: H, shift=X0, gaps=g+[(2.95, 12.05, 4.32, 5.18)]); ribs((X1, Y1, 0), (-1, 0, 0), (.3, W-.2), lambda q: H, shift=X0)
        ribs((X1, Y0, 0), (0, 1, 0), (.3, D-.2), lambda q: rz(Y0+q)+.01); ribs((X0, Y1, 0), (0, -1, 0), (.3, D-.2), lambda q: rz(Y1-q)+.01, bot=lambda q: 3.5 if 6.0 < Y1-q < 15.1 else PL+.05)
        for x, y in ((X0, Y0), (X1, Y0), (X1, Y1), (X0, Y1)): sx, sy = (-1 if x == X0 else 1), (-1 if y == Y0 else 1); B.box((min(x-sx*.14, x+sx*.04), min(y-sy*.14, y+sy*.04), PL-.02), (max(x-sx*.14, x+sx*.04), max(y-sy*.14, y+sy*.04), H), "dark")
        for a, b in ((0, d[0][0]-.2), (d[0][1]+.2, d[1][0]-.2), (d[1][1]+.2, W)): B.box((X0+a, Y0-.055, PL-.01), (X0+b, Y0, PL+.05), "dark")
        B.box((X0, Y1, PL-.01), (X1, Y1+.055, PL+.05), "dark"); B.box((X1, Y0, PL-.01), (X1+.055, Y1, PL+.05), "dark"); B.box((X0-.055, Y0, PL-.01), (X0, OY[0], PL+.05), "dark")
    # doors: orange surrounds, one shut with a row of openings, one up under the ceiling
    if lod < 3:
        for c in DOORS:
            a, b = c-DW/2, c+DW/2; yb = Y0+.06
            B.box((a-.18, Y0-.075, 0), (a+.02, yb, DH-.02), "orange"); B.box((b-.02, Y0-.075, 0), (b+.18, yb, DH-.02), "orange"); B.box((a-.18, Y0-.075, DH-.02), (b+.18, yb, DH+.18), "orange")
    c = DOORS[0]; a, b = c-DW/2, c+DW/2
    def section(nme): x, y, w, h = L.R[nme]; return lambda u, z, r: ((x+1.5+(w-3)*u/DW)/L.SIZE, (y+1.5+(h-3)*(z-.5*r)/.5)/L.SIZE)
    for r in range(8) if near else ():
        f, g_ = section("panel"), section("in_panel"); ho = [(.25+k*.9, .25+k*.9+.8, .59, .91) for k in range(4)] if r == 3 else []; ho = [(p, q, 1.5+.09, 1.5+.41) for p, q, _, _ in ho]
        B.slab((a, Y0+.09, 0), (1, 0, 0), DW, [.5*r+(.02 if r == 0 else 0), .5*r+.5], .05, ho, lambda u, z, r=r: f(u, z, r), lambda u, z, r=r: g_(u, z, r), "dark")
    if not near: B.box((a, Y0-(.02 if lod == 2 else .05), 0), (b, Y0+.1, DH), "clad_" if lod == 3 else ("panel", lambda p: (p[0]-a)/DW, lambda p: p[2]/DH))
    if lod == 3: c = DOORS[1]; B.box((c-DW/2, Y0-.05, 0), (c+DW/2, Y0+.1, DH), "black")
    if lod == 0:
        B.box((a+.02, Y0+.085, 0), (b-.02, Y0+.145, .025), "black"); B.box((c-.12, Y0+.05, .62), (c+.12, Y0+.092, .66), "steel")
    if not near: return
    # ---------------------------------------------------------------- the room
    B.inn = True; xi, xj, yi, yj = X0+T, X1-T, Y0+T, Y1-T
    for i in range(5):
        for j in range(4):
            q0, q1 = xi+(xj-xi)*i/5, xi+(xj-xi)*(i+1)/5; r0, r1 = yi+(yj-yi)*j/4, yi+(yj-yi)*(j+1)/4
            B.new(); B.region([(q0, r0, .02), (q1, r0, .02), (q1, r1, .02), (q0, r1, .02)], "floor", lambda p: wrap(p[0]-xi, 2.92), lambda p: wrap(p[1]-yi, 2.9))
    for c in DOORS: B.new(); q = [(c-DW/2, Y0-.0, .02), (c+DW/2, Y0-.0, .02), (c+DW/2, yi, .02), (c-DW/2, yi, .02)]; B.region(q, "floor", lambda p: (p[0]-c+DW/2)/DW, lambda p: (p[1]-Y0)/4); B.flat([(c-DW/2, Y0, -.05), (c+DW/2, Y0, -.05), (c+DW/2, Y0, .02), (c-DW/2, Y0, .02)], "steel")
    c = DOORS[1]
    for r in range(8):                                                      # the open leaf on its rails
        y0 = Y0+.75+r*.5; g_ = ("in_panel", lambda p: (p[0]-c+DW/2)/DW, lambda p, y0=y0: (p[1]-y0)/.5); B.box((c-DW/2+.02, y0, 4.22), (c+DW/2-.02, y0+.5, 4.27), "clad_", sides={"-z": g_, "+y": None if r < 7 else "clad_", "-y": None if r else "black"})
    if lod == 0:
        for c in DOORS:
            top = 8.9
            for x in (c-DW/2-.05, c+DW/2+.05):
                B.box((x-.03, yi, .02), (x+.03, yi+.07, 4.1), "steel"); B.bar((x, yi+.04, 4.08), (x, yi+.42, 4.25), .05, "steel"); B.box((x-.03, yi+.4, 4.22), (x+.03, top, 4.28), "steel")
                B.bar((x, top-.06, 4.27), (x, top-.06, rz(top)-.0), .03, "steel")
            B.cone((c-DW/2-.05, yi+.12, 4.45), (c+DW/2+.05, yi+.12, 4.45), .035, .035, 6, "steel")
            for x in (c-DW/2+.05, c+DW/2-.2): B.cone((x, yi+.12, 4.45), (x+.15, yi+.12, 4.45), .11, .11, 10, "black")
    # frames: two portals and purlins
    for x in (xi+.1, 2.5, xj-.1) if lod == 0 else (2.5,):
        for y in (yi+.1, yj-.1): B.box((x-.09, y-.1, .02), (x+.09, y+.1, rz(y)-.02), "steel", sides={"+z": None, "-z": None})
        for y0, y1 in ((yi, RY), (RY, yj)): B.box((0, 0, 0), (1, 1, 1), "steel", Matrix(((.16, 0, 0, x-.08), (0, y1-y0, 0, y0), (0, rz(y1)-rz(y0), .3, rz(y0)-.31), (0, 0, 0, 1))), sides={"+z": None})
    if lod == 0:
        for y in (6.0, 8.0, 12.0, 14.0): B.box((xi, y-.05, rz(y)-.13), (xj, y+.05, rz(y)-.012), "steel", sides={"+z": None})
    for x in (-1.88, 3.96):                                                 # over the pools painted on the floor
        for y in (7.1, 12.9):
            B.box((x-.75, y-.06, 4.86), (x+.75, y+.06, 4.93), "tube", sides={"+z": "white"})
            if lod == 0: [B.box((x+q-.01, y-.01, 4.92), (x+q+.01, y+.01, rz(y)), "steel") for q in (-.6, .6)]
    # back wall: tool board, bench, hose reel, shelves
    yb = yj; tb = (3.0, 6.3); lo_ = 1.05
    B.box((tb[0], yb-.03, lo_), (tb[1], yb, 2.55), "wood", sides={"-y": ("pegboard", lambda p: (p[0]-tb[0])/3.3, lambda p: (p[2]-lo_)/1.5), "+y": None})
    B.box((3.0, yb-.72, .86), (5.0, yb-.02, .92), "wood"); [B.box((x-.03, y-.03, .02), (x+.03, y+.03, .86), "steel") for x in (3.05, 4.95) for y in (yb-.67, yb-.08)]; B.box((3.02, yb-.68, .3), (4.98, yb-.05, .33), "steel")
    if lod == 0:
        B.box((3.2, yb-.6, .92), (3.75, yb-.3, 1.14), "orange"); B.box((3.42, yb-.47, 1.14), (3.53, yb-.43, 1.2), "black"); B.box((4.5, yb-.7, .92), (4.75, yb-.5, 1.06), "drum")   # toolbox, vice
        B.box((3.15, yb-.6, .33), (3.6, yb-.2, .6), "drum"); B.box((3.9, yb-.6, .33), (4.5, yb-.2, .55), "clad_")
        def tool(x, kind):                                                 # long tools hang head up, leaning on nothing
            y = yb-.09; B.cone((x, y, .74 if x > 5.0 else 1.12), (x, y, 2.2), .016, .016, 6, "wood")
            for z in (1.35, 2.05): B.box((x-.03, y-.02, z), (x+.03, yb-.02, z+.02), "black")
            if kind == "broom": B.box((x-.21, y-.04, 2.2), (x+.21, y+.04, 2.25), "wood"); B.box((x-.21, y-.045, 2.25), (x+.21, y+.045, 2.36), "wood", sides={k: ("in_bristle", lambda p: (p[0]-x+.21)/.42, lambda p: (p[2]-2.25)/.11) for k in ("-y", "+y")})
            if kind == "shovel": B.box((x-.12, y-.012, 2.16), (x+.12, y+.012, 2.46), "steel")
            if kind == "scoop": B.box((x-.19, y-.02, 2.12), (x+.19, y+.02, 2.5), "orange")
            if kind == "rake":
                B.box((x-.2, y-.015, 2.2), (x+.2, y+.015, 2.23), "dark"); [B.box((x-.19+i*.093, y-.008, 2.23), (x-.182+i*.093, y+.008, 2.32), "dark") for i in range(5)]
        for x, k in ((5.12, "broom"), (5.55, "scoop"), (5.9, "broom"), (3.25, "shovel"), (3.6, "shovel"), (4.05, "rake"), (4.55, "broom")): tool(x, k)
        for i, x in enumerate((3.85, 4.28, 4.82)): B.box((x-.02, yb-.06, 1.3), (x+.02, yb-.03, 1.52), "black" if i % 2 else "orange"); B.box((x-.05, yb-.06, 1.52), (x+.05, yb-.03, 1.57), "steel")
    x = 7.3; z = 1.65                                                        # hose reel
    B.box((x-.12, yb-.14, z-.45), (x+.12, yb, z+.45), "dark")
    n = 16 if lod == 0 else 8
    for y in (yb-.18, yb-.48): B.cone((x, y-.015, z), (x, y+.015, z), .42, .42, n, "orange")
    B.cone((x, yb-.47, z), (x, yb-.14, z), .33, .33, n, "black", None, None)
    if lod == 0:
        for k in range(4): B.coil((x, yb-.24-k*.06, z), .35, .032, 14, 5, "black", 1)
        B.tube([(x+.36, yb-.33, z), (x+.38, yb-.33, .9), (x+.3, yb-.34, .55), (x+.1, yb-.36, .42), (x-.12, yb-.36, .5), (x-.2, yb-.34, .8)], .02, 6, "black"); B.cone((x-.2, yb-.34, .8), (x-.2, yb-.34, 1.02), .028, .016, 6, "steel")
    for zz in (.45, .95, 1.45, 1.95): B.box((8.2, yb-.5, zz), (9.55, yb-.02, zz+.03), "steel")
    for q in (8.2, 9.51): [B.box((q, y, .02), (q+.04, y+.04, 2.1), "steel") for y in (yb-.5, yb-.06)]
    if lod == 0:
        for q0, w, zz, h, col in ((8.3, .35, .48, .3, "drum"), (8.75, .5, .48, .36, "clad_"), (8.3, .55, .98, .28, "wood"), (9.0, .4, .98, .34, "drum"), (8.35, .3, 1.48, .25, "black"), (8.8, .3, 1.48, .3, "orange"), (9.18, .28, 1.48, .22, "clad_"), (8.3, .9, 1.98, .26, "wood")): B.box((q0, yb-.44, zz), (q0+w, yb-.1, zz+h), col)
        for x, y in ((9.3, 14.3), (9.3, 13.62)): B.cone((x, y, .02), (x, y, .9), .29, .29, 14, "drum"); [B.cone((x, y, q), (x, y, q+.03), .302, .302, 14, "drum") for q in (.3, .6)]
    n = 14 if lod == 0 else 8                                                # brushes on the east wall
    for y, zz in ((6.6, 1.75), (7.9, 1.75), (9.2, 1.75)): disc_brush(B, (xj-.16, y, zz), (-1, 0, 0), .5, min(n, 12))
    roll_brush(B, (xj-.45, 10.2, .37), (xj-.45, 12.2, .37), .32, min(n, 12))
    if lod == 0:
        for y in (10.12, 12.28): B.box((xj-.75, y-.05, .02), (xj-.15, y+.05, .32), "wood")
        B.box((xi+.02, 12.2, .02), (xi+.5, 14.6, 1.95), "drum"); [B.box((xi+.5, 12.2+.6*k+.02, .12), (xi+.515, 12.2+.6*k+.58, 1.9), "clad_") for k in range(4)]     # lockers
        B.box((xi, 9.0, .02), (xi+.05, 10.0, 2.12), "dark"); B.box((xi+.05, 9.86, 1.0), (xi+.09, 9.93, 1.06), "steel")   # door to the office
        B.box((xj-.14, 4.9, 1.2), (xj, 5.4, 1.9), "white"); B.box((xj-.16, 5.05, 1.5), (xj-.13, 5.25, 1.7), "dark")          # switchboard
    B.inn = False


def office(B, lod):
    near = lod < 2; W, D = OX[1]-OX[0], OY[1]-OY[0]; f = band("brick"); zs = [0, OZ]
    front = [(.8, 2.6, .95, 2.25), (3.5, 5.3, .95, 2.25), (6.95, 8.55, 0, 2.3)]; west = [(1.3, 2.5, .95, 2.25), (5.2, 7.0, .95, 2.25)]; back = [(1.2, 1.9, 1.45, 2.25), (4.6, 6.4, .95, 2.25)]
    S = (((OX[0], OY[0], 0), (1, 0, 0), W, front, 0), ((OX[0], OY[1], 0), (0, -1, 0), D, west, .9), ((OX[1], OY[1], 0), (-1, 0, 0), W, back, 0))
    for o, u, w, hs, sh in S:
        B.slab(o, u, w, zs, .3 if near else .4, hs if near else [], band("brick", sh), None, "dark", ends=False)
        for h in hs:
            if h[2] == 0: continue
            if near: window(B, o, u, *h, mull=1 if h[1]-h[0] > 1 else 0)
            elif lod == 2: o_, u_ = V(o), V(u); n = u_.cross(UP); R = Matrix.Translation(o_) @ Matrix((u_, -n, UP)).transposed().to_4x4(); B.box((h[0], -.02, h[2]), (h[1], .1, h[3]), "dark", R, sides={"-y": ("pane", lambda p: .5+.45*math.sin(p[0]+p[1]), lambda p, h=h: (p[2]-h[2])/(h[3]-h[2]))})
    x = OX[0]+6.95; y = OY[0]
    if near:                                                                # entrance: door and side light in one frame
        B.box((x+.06, y+.12, .05), (x+1.06, y+.17, 2.17), "dark", sides={"-y": ("door", lambda p: p[0]-x-.06, lambda p: (p[2]-.05)/2.12)})
        window(B, (OX[0], y, 0), (1, 0, 0), 6.95+1.12, 6.95+1.6, .05, 2.23, 0)
        for a, b, c, d in ((x, x+.06, 0, 2.3), (x+1.06, x+1.12, 0, 2.3), (x+.06, x+1.06, 2.17, 2.3), (x+1.12, x+1.6, 2.23, 2.3)): B.box((a, y+.1, c), (b, y+.18, d), "dark")
        B.box((x, y-.0, -.05), (x+1.6, y+.3, .05), "conc_"); B.box((x-.1, y-1.1, -.05), (x+1.7, y, .035), "conc_"); 
        B.box((x+.05, y-.75, .03), (x+1.05, y-.15, .045), "black")
        B.box((x-.35, y-1.25, 2.52), (OX[1]-.05, y+.02, 2.64), "dark", sides={"-z": "soffit"})
        if lod == 0:
            for q in (x-.2, OX[1]-.3): B.bar((q, y-1.1, 2.63), (q, y+.02, 2.98), .025, "steel")
            B.box((x+.5, y-.62, 2.505), (x+.9, y-.42, 2.522), "lamp")
            B.box((x-.42, y-.12, 1.25), (x-.12, y, 1.65), "steel"); B.box((x-.4, y-.125, 1.55), (x-.14, y-.12, 1.57), "black")       # letter box
    elif lod == 2: B.box((x, y-.02, 0), (x+1.6, y+.1, 2.3), "dark"); B.box((x-.35, y-1.25, 2.52), (OX[1]-.05, y+.02, 2.64), "dark")
    z0, z1, o = OZ-.18, OZ+.32, .07                                          # fascia round a flat roof
    B.box((OX[0]-o, OY[0]-o, z0), (OX[1]-.0, OY[0]+.18, z1), "dark"); B.box((OX[0]-o, OY[1]-.18, z0), (OX[1]-.0, OY[1]+o, z1), "dark"); B.box((OX[0]-o, OY[0]+.18, z0), (OX[0]+.18, OY[1]-.18, z1), "dark")
    B.new(); B.region([(OX[0]+.1, OY[0]+.1, OZ), (OX[1], OY[0]+.1, OZ), (OX[1], OY[1]-.1, OZ), (OX[0]+.1, OY[1]-.1, OZ)], "bitumen", lambda p: (p[0]-OX[0])/9.1, lambda p: (p[1]-OY[0])/9.1)
    if lod < 3: B.cone((-8.4, 12, OZ-.05), (-8.4, 12, OZ+.6), .11, .11, 8, "steel"); B.cone((-8.4, 12, OZ+.6), (-8.4, 12, OZ+.7), .2, .2, 8, "steel"); B.box((-12.4, 9.0, OZ-.05), (-11.3, 10.1, OZ+.3), "steel", sides={"+z": "soffit"})
    if lod == 0:
        B.tube([(OX[0]-.12, OY[1]-.4, z0), (OX[0]-.12, OY[1]-.4, .24), (OX[0]-.3, OY[1]-.4, .12)], .045, 8, "dark"); [B.box((OX[0]-.14, OY[1]-.46, q), (OX[0], OY[1]-.34, q+.03), "steel") for q in (1.0, 2.4)]
        xx = OX[0]; B.box((xx-.42, 11.0, .55), (xx-.1, 11.85, 1.15), "white", sides={"-x": ("round", lambda p: (11.85-p[1])/.85, lambda p: (p[2]-.55)/.6)}); [B.box((xx-.42, q, .5), (xx, q+.04, .55), "steel") for q in (11.12, 11.7)]   # heat pump
        B.tube([(xx-.05, 11.5, 1.12), (xx-.05, 11.5, 2.7)], .035, 6, "white")


def yard(B, lod):
    near = lod < 2
    # sign: dark letters on a pale board that glows a little at night
    B.box((-1.95+.05, Y0-.13, 4.34), (6.9, Y0-.0, 5.16), "dark", sides={"-y": "sign"})
    if near: B.word(SIGN, .52, 2.5, Y0-.125, 4.49, .035 if lod == 0 else .012, 4 if lod == 0 else 2, "dark")
    elif lod == 2: B.word(SIGN, .52, 2.5, Y0-.125, 4.49, .012, 2, "dark")
    if lod == 0:                                                            # wall lamps
        for x, z in ((2.5, 3.3), (X0+.75, 3.3), (X1-.75, 3.3)): B.box((x-.05, Y0-.16, z), (x+.05, Y0, z+.09), "dark"); B.box((x-.15, Y0-.3, z-.03), (x+.15, Y0-.1, z+.07), "dark", sides={"-z": "lamp"})
        B.box((X1, 9.9, 3.5), (X1+.16, 10.0, 3.59), "dark"); B.box((X1+.1, 9.8, 3.47), (X1+.3, 10.1, 3.57), "dark", sides={"-z": "lamp"})
    # bollards beside each door
    if near:
        n = 10 if lod == 0 else 6
        for c in DOORS:
            for x in (c-DW/2-.36, c+DW/2+.36):
                B.cone((x, Y0-.42, -.05), (x, Y0-.42, .72), .085, .085, n, "dark", None, None); B.cone((x, Y0-.42, .72), (x, Y0-.42, .9), .085, .085, n, "white", None, None); B.cone((x, Y0-.42, .9), (x, Y0-.42, 1.0), .085, .07, n, "dark", None)
    # grit bay of stacked concrete blocks
    (a, b), (c, d), t, h = BX, BY, .45, .8
    def blocks(p, q, r, z, along):
        """Row of blocks from p to q along x or y; r is the row's outer line."""
        n = max(1, round((q-p)/1.6)); 
        for i in range(n):
            e = .008*(-1)**(i+int(z/h)); u0, u1 = p+(q-p)*i/n, p+(q-p)*(i+1)/n
            lo = (u0, r+e, z) if along == "x" else (r+e, u0, z); hi = (u1, r+t+e, z+h) if along == "x" else (r+t+e, u1, z+h)
            k = .13*((i*3+int(z/h)*2) % 4); f = ("conc", lambda p_, lo=lo, k=k: min(1, k+((p_[0]-lo[0])+(p_[1]-lo[1]))/4.2), lambda p_, lo=lo: .04+.45*(p_[2]-lo[2])/h+.48*(int(k*8) % 2)); top = ("conc", lambda p_, lo=lo, k=k: min(1, k+((p_[0]-lo[0])+(p_[1]-lo[1]))/4.2), lambda p_, lo=lo: min(1, ((p_[1] if along == "x" else p_[0])-(lo[1] if along == "x" else lo[0]))/2))
            B.box(lo, hi, f, sides={"+z": top, "-z": None})
    if lod < 2:
        for k in range(2):
            z = k*h; m = .8 if k else 0
            blocks(a, b, d-t, z, "x"); blocks(c+m, d-t, a, z, "y"); blocks(c+m, d-t, b-t, z, "y")
            if k and lod == 0:                                              # lifting studs along the top
                for x in [a+.4+i*.8 for i in range(8)]: B.cone((x, d-t/2, 2*h-.01), (x, d-t/2, 2*h+.05), .11, .09, 6, "conc_", None)
    else:
        for lo, hi in (((a, d-t, 0), (b, d, 2*h)), ((a, c, 0), (a+t, d-t, 2*h)), ((b-t, c, 0), (b, d-t, 2*h))): B.box(lo, hi, "conc_")
    s = .4 if lod == 0 else .8; s = s if lod < 2 else 1.6                    # the heap: 34 degrees, a loader's bite out of its front
    x0, y0 = a+t-.1, c-.3; nx, ny = math.ceil((b-a-2*t+.2)/s), math.ceil((d-t+.1-y0)/s)
    def top(x, y):
        q = max(12.9, min(15.9, x)); r = math.hypot(x-q, (y-13.3)); z = 1.5-.66*max(0, r-.1)+.07*noise.noise(V((x*.9, y*.9, 3)))+.03*noise.noise(V((x*2.7, y*2.7, 1)))
        r2 = math.hypot(x-15.6, y-10.4); z -= .55*max(0, 1-r2/1.5)**.7
        return max(-.06, z)
    P = [[(min(x0+i*s, b-t+.1), min(y0+j*s, d-t+.1)) for i in range(nx+1)] for j in range(ny+1)]; B.new()
    for j in range(ny):
        for i in range(nx):
            q = [P[j][i], P[j][i+1], P[j+1][i+1], P[j+1][i]]; q = [(x, y, top(x, y)) for x, y in q]
            if max(p[2] for p in q) < -.03: continue
            ij = [(i, j), (i+1, j), (i+1, j+1), (i, j+1)]; w = lambda k: (lambda m: m if m <= 4 else 8-m)(k % 8)/4 if lod == 0 else (k % 2)
            X, Y, W_, H_ = L.R["sand"]; uv = [((X+3+(W_-6)*w(p))/L.SIZE, (Y+3+(H_-6)*w(r))/L.SIZE) for p, r in ij]
            fl = abs(q[0][2]+q[2][2]) >= abs(q[1][2]+q[3][2])
            for t3 in (((0, 1, 2), (0, 2, 3)) if fl else ((0, 1, 3), (1, 2, 3))): B.face([q[k] for k in t3], [uv[k] for k in t3], True)
    # wash-down pad: channel drain across it, post with hose
    if near: B.box((12.1, -.75, -.05), (17.3, -.45, .012), "steel", sides={"+z": ("grate", lambda p: wrap(p[0]-12.1, 2.6), lambda p: (p[1]+.75)/.3), "-z": None})
    if lod < 3: B.box((17.35, 1.7, -.05), (17.55, 1.9, 1.5), "dark"); B.box((17.28, 1.62, 1.5), (17.62, 1.98, 1.55), "steel")
    if lod == 0:
        x, y, z = 17.32, 1.8, 1.12; B.cone((x+.04, y, z), (x-.16, y, z), .05, .05, 8, "steel")
        for k in range(3): B.coil((x-.03-k*.05, y, z-.12), .21, .025, 14, 5, "black", 0)
        B.box((x-.02, y-.1, .5), (x+.04, y+.1, .72), "orange"); B.tube([(x-.05, y+.05, .55), (x-.12, y+.22, .3), (x-.05, y+.3, .03)], .02, 6, "black")
    if near:                                                                # a low white kerb a vehicle rolls over; the way in is a painted line
        for a, b, o, ax in ((-4, 5, 17.72, 1), (11.5, 17.98, -4, 0), (11.5, 17.98, 4.74, 0)):
            pr = [(0, -.02), (.07, .06), (.19, .06), (.26, -.02)]; at = lambda q, t: (o+q[0], t, q[1]) if ax else (t, o+q[0], q[1]); B.new()
            for q, r in zip(pr, pr[1:]): f = [at(q, a), at(r, a), at(r, b), at(q, b)]; B.flat(f if ax else f[::-1], "white")
            for t, s_ in ((a, 1), (b, -1)) if lod == 0 else (): f = [at(q, t) for q in pr]; B.flat(f if s_*(1 if ax else -1) < 0 else f[::-1], "white")
    if lod < 3:                                                             # paint and the door's concrete apron lie on the yard
        z = (.012, .03, .05)[lod]; flat = lambda x0, y0, x1, y1, sw: (B.new(), B.flat([(x0, y0, z), (x1, y0, z), (x1, y1, z), (x0, y1, z)], sw))
        flat(3.2, Y0-4.8, 8.8, Y0, ("apron", lambda p: (p[0]-3.2)/5.6, lambda p: (p[1]-Y0+4.8)/4.8))
    if near:
        flat(11.5, -3.74, 11.62, 4.74, "white")
        for q in ((-2.4, -2.6, -2.28, 3.1), (.28, -2.6, .4, 3.1), (-2.28, -2.6, .28, -2.48)): flat(*q, "white")
        if lod == 0:                                                        # corner ticks, and an orange stop bar at the door
            flat(-2.0, 2.98, 0, 3.1, "orange")
    if lod < 3:                                                             # open skip with sweepings
        x0, x1, y0, y1, h, i_ = 15.7, 17.6, -8.6, -5.2, 1.35, .10; k = .45
        lo = [(x0+.12, y0+k, .12), (x1-.12, y0+k, .12), (x1-.12, y1-k, .12), (x0+.12, y1-k, .12)]; hi = [(x0, y0, h), (x1, y0, h), (x1, y1, h), (x0, y1, h)]
        ri = [(x0+i_, y0+i_, h), (x1-i_, y0+i_, h), (x1-i_, y1-i_, h), (x0+i_, y1-i_, h)]; f_ = [(x0+.13, y0+.2, .98), (x1-.13, y0+.2, 1.05), (x1-.13, y1-.2, 1.22), (x0+.13, y1-.2, 1.12)]
        for j in range(4):
            m = (j+1) % 4
            for q in ((lo[j], lo[m], hi[m], hi[j]), (hi[j], hi[m], ri[m], ri[j]), (ri[j], ri[m], f_[m], f_[j])): B.new(); B.flat(q, "drum")
        B.new(); B.flat(f_, ("sand", lambda p: (p[0]-x0)/1.9, lambda p: (p[1]-y0)/3.4))
        for x in (x0+.35, x1-.45) if near else (): B.box((x, y0+k, -.02), (x+.1, y1-k, .13), "dark", sides={"+z": None, "-z": None})
        if lod == 0:
            for y in (y0+1.0, y1-1.0): B.bar((x0+.10, y, .14), (x0-.02, y, h-.02), .07, "drum"); B.bar((x1-.10, y, .14), (x1+.02, y, h-.02), .07, "drum")
    # spare brushes: a pallet between the doors, a worn roller by the east wall
    if near:
        n = 18 if lod == 0 else 8; x, y = 2.5, Y0-.95
        for k in range(5): B.box((x-.6, y-.4+k*.17, .11), (x+.6, y-.28+k*.17, .135), "wood", sides={"-z": None})
        for q in (-.55, -.05, .45): B.box((x+q, y-.4, 0), (x+q+.1, y+.4, .11), "wood")
        disc_brush(B, (x-.02, y, .40), (0, 0, -1), .42, n); disc_brush(B, (x+.03, y+.02, .72), (0, 0, -1), .42, n)
        roll_brush(B, (10.62, 5.6, .44), (10.62, 7.6, .44), .32, min(n, 16))
        for q in (5.52, 7.68): B.box((10.32, q-.05, 0), (10.92, q+.05, .39), "wood")
        # barriers, folded away side by side at the yard's edge
        for i, x in enumerate((17.1, 17.45) if lod == 0 else (17.1,)):
            y = -11.6+.18*i
            for z in (.45, .85): B.box((x-.02, y, z), (x+.02, y+2.2, z+.2), "white", sides={k: ("stripes", lambda p: (p[1]-y)/2.2, lambda p: (p[2]-z)/.2) for k in ("-x", "+x")})
            for q in (.25, 1.95): B.box((x-.02, y+q-.025, .04), (x+.02, y+q+.025, 1.1), "steel"); B.box((x-.28, y+q-.04, -.01), (x+.28, y+q+.04, .05), "black")


def build_lod(lod):
    B = Build(); hall(B, lod); office(B, lod); yard(B, lod); return B.done("%s_LOD%d" % (L.ASSET, lod))


if __name__ == "__main__":
    for o in list(bpy.data.objects): bpy.data.objects.remove(o, do_unlink=True)
    bpy.ops.wm.save_as_mainfile(filepath=os.path.join(HERE, "source.blend")); mat = A.material(); col = bpy.context.scene.collection
    for k in range(4):
        o = build_lod(k); o.data.materials.append(mat); col.objects.link(o); o.data.calc_loop_triangles(); v = o.data.vertices
        print("STATS LOD%d" % k, len(o.data.loop_triangles), [tuple(round(f(p.co[i] for p in v), 2) for i in range(3)) for f in (min, max)])
    print(A.export_all()); bpy.ops.wm.save_mainfile()
