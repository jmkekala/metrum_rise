# SPDX-License-Identifier: GPL-2.0-only

"""Mesh builder of the Upkeep buildings: boxes, bars, tubes, walls with openings, letters, all on one atlas."""
import math
import bmesh, bpy
from mathutils import Vector as V, Matrix
from mathutils.geometry import tessellate_polygon
import waste_atlas as L, signs
UP, PL = V((0, 0, 1)), .3


class Build:
    def __init__(s): s.bm = bmesh.new(); s.uv = s.bm.loops.layers.uv.new("UVMap"); s.inn = False; s.mi = 0; s.T = None; s.new()
    def new(s): s.d = {}
    def vert(s, p):
        k = tuple(round(c, 5) for c in p)
        if k not in s.d: s.d[k] = s.bm.verts.new(s.T @ V(p) if s.T else p)
        return s.d[k]
    def face(s, pts, uvs, smooth=False):
        vs = [s.vert(p) for p in pts]
        if len(set(vs)) < 3: return
        if s.bm.faces.get(vs): return
        f = s.bm.faces.new(vs); f.smooth = smooth; f.material_index = s.mi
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
    def word(s, text, size, x, y, z, depth, n, sw, M=None, edges=True):
        w, shapes = signs.word(text, n); x0 = x - w * size / 2
        for loops in shapes:
            s.new(); P = lambda p, d: tuple((M or Matrix()) @ V((x0 + p[0]*size, y - d, z + p[1]*size))); pts = [p for l in loops for p in l]
            for t in tessellate_polygon([[V((*p, 0)) for p in l] for l in loops]):
                a, b, c = (pts[i] for i in t)
                if (b[0]-a[0])*(c[1]-a[1]) - (b[1]-a[1])*(c[0]-a[0]) < 0: b, c = c, b
                s.flat([P(a, depth), P(b, depth), P(c, depth)], sw)
            for l in loops if edges else ():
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
