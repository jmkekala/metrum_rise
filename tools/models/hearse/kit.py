# SPDX-License-Identifier: GPL-3.0-or-later
"""The hearse's build helpers: panels cut from a smooth surface, lamps, lathes, lofts. From the estate."""
import sys, os
H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, H); sys.dont_write_bytecode = True
from meshkit import *
import bmesh
bpy.ops.wm.read_factory_settings(use_empty=True)
from surface import *
K = dict(noise=0); Vec = V                                 # V is an array of points further down
paint = mat("paint_car", (246, 246, 246), .26, **K); black = mat("trim_black", (30, 31, 33), .6, **K); gloss = mat("frit_black", (12, 13, 14), .42, **K)
seal = mat("seal", (16, 16, 17), .8, **K); dark = mat("seal_dark", (9, 9, 10), .9, **K); tyre = mat("tyre", (26, 26, 27), .9, **K); rim = mat("rim", (206, 207, 208), .3, .22, **K); disc = mat("alu_disc", (120, 122, 124), .4, .6, **K)
lining = mat("lining", (96, 97, 98), .8, **K); head = mat("cloth_head", (176, 174, 168), .9, **K); carpet = mat("cloth_carpet", (34, 35, 37), .95, **K)
seat = mat("seat", (52, 55, 60), .85, **K); panelc = mat("seat_panel", (84, 88, 94), .85, **K); dash = mat("trim_black_dash", (46, 48, 51), .7, **K); screen_m = mat("screen", (18, 24, 30), .1, **K)
chrome = mat("alu", (190, 192, 194), .25, .6, **K); mirror = mat("mirror", (170, 180, 190), .05, .9, **K); whitep = mat("white", (232, 232, 228), .5, **K)
glf = mat("glass_front", (14, 20, 24), .03, alpha=.24, **K); glr = mat("glass_rear", (10, 14, 17), .03, alpha=.40, **K); clear = mat("glass_cover", (40, 44, 46), .03, alpha=.10, **K); redc = mat("glass_cover_red", (120, 12, 10), .03, alpha=.34, **K)
GLASS = {"glass_front": .24, "glass_rear": .40, "glass_cover": .10, "glass_cover_red": .34}
lred = mat("lamp_red", (128, 5, 8), .15, emit=.15, **K); amber = mat("lamp_amber", (222, 96, 8), .15, emit=.15, **K); lwhite = mat("lamp_white", (232, 236, 240), .1, emit=.2, **K)
refl = mat("lamp_bowl", (168, 172, 178), .3, .28, **K); bowlw = mat("lamp_bowl_white", (226, 230, 234), .2, .3, **K); reflexr = mat("lamp_reflex", (120, 12, 10), .2, **K)
def tag(m, sid): n = bpy.data.materials.get(m.name+"_%d" % sid) or m.copy(); n.name = m.name+"_%d" % sid; return n
OBJ = []; COUNT = {}
NAMES = dict(skin={1: "door_front_left", -1: "door_cab_right", 2: "tailgate"}, glass={1: "door_front_glass_left", -1: "door_cab_glass_right", 2: "tailgate_glass"}, trim={1: "door_front_trim_left", -1: "door_cab_trim_right", 2: "tailgate_trim"})
FRONT = TAILG = None                                            # set by hearse.py: <= 0 on what opens, for x >= 0
def code(c, sg):
    if FRONT is None: return np.zeros(len(c), int)
    return np.where(FRONT(c) < 0, sg, np.where(TAILG(c) < 0, 2, 0)).astype(int)
def regions(f, t): global FRONT, TAILG; FRONT, TAILG = f, t

# ---------- objects from arrays, with the surface's own normals
class Skin:
    def __init__(s, name): s.name, s.V, s.F, s.N, s.M, s.mats, s.k, s.sides, s.D, s.stay, s.force = name, [], [], [], [], [], 0, (1, -1), [], False, None
    def add(s, V, F, N, m, both=True):
        if not len(F): return
        fr = sys._getframe(1); fr = fr.f_back if fr.f_code.co_name != '<module>' else fr; COUNT[fr.f_lineno] = COUNT.get(fr.f_lineno, 0)+len(F)*(len(s.sides) if both else 1)
        for sg in s.sides if both else (1,):               # a pair of materials: the driver's side, the other side
            q_ = m if not isinstance(m, tuple) else m[0 if sg > 0 else 1]
            if q_ not in s.mats: s.mats.append(q_)
            q = np.array([sg, 1, 1]); s.V.append(V*q); s.F.append((F if sg > 0 else F[:, ::-1])+s.k); s.N.append(N*q); s.M += [s.mats.index(q_)]*len(F); s.k += len(V); s.D.append(np.zeros(len(F), int) if s.stay else np.full(len(F), sg if s.force == 1 else s.force) if s.force is not None else code(V[F].mean(1), sg))
    def done(s):
        V, F, N = map(np.vstack, (s.V, s.F, s.N)); M_, D = np.array(s.M), np.concatenate(s.D)
        for d, nm in ((0, s.name), *NAMES[s.name].items()):
            G = F[D == d]
            if not len(G): continue
            used, G = np.unique(G, return_inverse=True); G = G.reshape(-1, 3); me = bpy.data.meshes.new(nm); me.from_pydata(V[used].tolist(), [], G.tolist())
            for m in s.mats: me.materials.append(m)
            me.polygons.foreach_set("material_index", M_[D == d]); me.polygons.foreach_set("use_smooth", [True]*len(G)); me.update(); me.normals_split_custom_set_from_vertices(N[used].tolist())
            assert len(me.polygons) == len(G), nm
            o = bpy.data.objects.new(nm, me); bpy.context.scene.collection.objects.link(o); OBJ.append(o)
def flange(V, F, N, a, b, tuck=0.0):
    """Walls round the edge of a piece from depth `a` to `b` below the surface; `tuck` leans them under."""
    E = rims(F); E = E[~((np.abs(V[E]) [:, :, 0] < 1e-6).all(1))]
    if not len(E): return np.zeros((0, 3)), np.zeros((0, 3), int), np.zeros((0, 3))
    p, q = V[E[:, 0]], V[E[:, 1]]; n0, n1 = N[E[:, 0]], N[E[:, 1]]; out = np.cross(q-p, (n0+n1)/2); out /= np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-9)
    # one wall normal a corner of the outline, so that the edge shades as a bend
    acc = np.zeros_like(V); np.add.at(acc, E[:, 0], out); np.add.at(acc, E[:, 1], out); acc /= np.maximum(np.linalg.norm(acc, axis=1, keepdims=True), 1e-9)
    w0, w1 = acc[E[:, 0]], acc[E[:, 1]]; n = len(E); W = np.vstack([p-n0*a, q-n1*a, q-n1*b-w1*tuck, p-n0*b-w0*tuck]); i = np.arange(n); G = np.vstack([np.stack([i+n, i, i+3*n], 1), np.stack([i+n, i+3*n, i+2*n], 1)])
    return W, G, np.vstack([w0, w1, w1, w0])
def whole(M, least=.0080):
    """`M` without its islands smaller than `least` square metres."""
    V, F = M[0], M[1]; key = np.unique(np.round(V, 5), axis=0, return_inverse=True)[1].ravel(); c = np.arange(key.max()+1); T = key[F]
    while True:
        low = c[T].min(1); n = c.copy(); [np.minimum.at(n, T[:, k], low) for k in range(3)]
        if (n == c).all(): break
        c = n
    a = np.linalg.norm(np.cross(V[F[:, 1]]-V[F[:, 0]], V[F[:, 2]]-V[F[:, 0]]), axis=1)/2; area = np.bincount(c[T[:, 0]], a, len(c)); keep = area[c[T[:, 0]]] >= least
    if keep.all(): return M
    print("ISLANDS dropped", len(set(c[T[:, 0]][~keep])), "area cm2", round(1e4*a[~keep].sum(), 1)); used, G = np.unique(F[keep], return_inverse=True); return (V[used], G.reshape(-1, 3))+tuple(M[2:])
class Sheet:
    """A piece of the body's surface."""
    def __init__(s, M): s.M = M
    def split(s, fn, gap=.0042):
        a = Sheet(cut(s.M, lambda p: fn(p)+gap)); s.M = cut(s.M, lambda p: gap-fn(p)); return a
    def inside(s, fn): return Sheet(cut(s.M, fn))
    def put(s, obj, m, ratio=.3, lift=0.0, thick=.018, wall=None, back=None, round_=.0025):
        V, F = thin(whole(s.M) if m is paint else s.M, ratio); N = normal(V); V = V+N*lift
        if round_ and thick:                                # the rim folds in: a bright line along each joint
            E = rims(F); E = E[~((np.abs(V[E])[:, :, 0] < 1e-6).all(1))]; w = np.unique(E); W, G, Q = flange(V, F, N, 0, round_, -round_*.8)
            if len(G): h = len(Q)//4; mid = .55; ns = np.vstack([N[E[:, 0]], N[E[:, 1]]]); Q = np.vstack([ns, Q[2*h:]*.8+np.vstack([N[E[:, 1]], N[E[:, 0]]])*.35]); Q /= np.linalg.norm(Q, axis=1, keepdims=True); obj.add(W, G, Q, m)
        obj.add(V, F, N, m)
        if thick: W, G, Q = flange(V, F, N, round_, thick); W, G, Q = (shiftrim(V, F, N, round_, thick)) if round_ else (W, G, Q); obj.add(W, G, Q, wall or (dark if m is paint else m))
        if back: obj.add(V-N*thick, F[:, ::-1], -N, back)
        return s
def shiftrim(V, F, N, r, t):
    W, G, Q = flange(V, F, N, r, t); return W+Q*r*.8, G, Q
def finer(M, fn, n=1, margin=.03):
    V, F = cut(M, grown(fn, margin))
    for _ in range(n):
        E = np.sort(np.vstack([F[:, [0, 1]], F[:, [1, 2]], F[:, [2, 0]]]), 1); E, i = np.unique(E, axis=0, return_inverse=True); i = i.reshape(-1); k = len(F); a, b, c = len(V)+i[:k], len(V)+i[k:2*k], len(V)+i[2*k:]
        mid = (V[E[:, 0]]+V[E[:, 1]])/2; c0 = np.abs(mid[:, 0]) < 1e-7; mid = onto(mid, 2); mid[c0, 0] = 0; V = np.vstack([V, mid]); F = np.vstack([np.stack(q, 1) for q in ((F[:, 0], a, c), (F[:, 1], b, a), (F[:, 2], c, b), (a, b, c))])
    return V, F
def pad(obj, src, fn, m, up=.012, ratio=.35, bev=.006, below=.004, fine=0):
    """A moulding that stands on the surface inside fn <= 0, its edge rounded."""
    if fine: src = finer(src, fn, fine)
    """A moulding that stands on the surface inside fn <= 0, its edge rounded."""
    V, F = thin(cut(src, lambda p: fn(p)+bev), ratio)
    if not len(F): return
    N = normal(V); E = rims(F); obj.add(V+N*up, F, N, m); rows = [(up, 0, 0), (up-.3*bev, .7*bev, .75), (up-bev, bev, 1.45), (-below, bev, 1.57)]
    E = E[~((np.abs(V[E])[:, :, 0] < 1e-6).all(1))]; p, q = V[E[:, 0]], V[E[:, 1]]; n0, n1 = N[E[:, 0]], N[E[:, 1]]; out = np.cross(q-p, n0+n1); out /= np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-9)
    acc = np.zeros_like(V); np.add.at(acc, E[:, 0], out); np.add.at(acc, E[:, 1], out); acc /= np.maximum(np.linalg.norm(acc, axis=1, keepdims=True), 1e-9); w0, w1 = acc[E[:, 0]], acc[E[:, 1]]; k = len(E); i = np.arange(k)
    for (h0, o0, a0), (h1, o1, a1) in zip(rows, rows[1:]):
        W = np.vstack([p+n0*h0+w0*o0, q+n1*h0+w1*o0, q+n1*h1+w1*o1, p+n0*h1+w0*o1]); Q = np.vstack([n0*math.cos(a0)+w0*math.sin(a0), n1*math.cos(a0)+w1*math.sin(a0), n1*math.cos(a1)+w1*math.sin(a1), n0*math.cos(a1)+w0*math.sin(a1)])
        obj.add(W, np.vstack([np.stack([i+k, i, i+3*k], 1), np.stack([i+k, i+3*k, i+2*k], 1)]), Q, m)
def line(obj, fn, m, w=.004, up=.002, ratio=.3, only=None, src=None):
    """A thin bead that follows the edge fn = 0."""
    M = src or BODY; V, F = thin(cut(M, fn), ratio); N = normal(V); E = rims(F); E = E[~((np.abs(V[E])[:, :, 0] < 1e-6).all(1))]
    p, q = V[E[:, 0]], V[E[:, 1]]; out = np.cross(q-p, N[E[:, 0]]+N[E[:, 1]]); out /= np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-9); acc = np.zeros_like(V); np.add.at(acc, E[:, 0], out); np.add.at(acc, E[:, 1], out); acc /= np.maximum(np.linalg.norm(acc, axis=1, keepdims=True), 1e-9)
    if only: k = (only(p) <= 0) & (only(q) <= 0); E = E[k]; p, q = p[k], q[k]
    n0, n1, w0, w1 = N[E[:, 0]], N[E[:, 1]], acc[E[:, 0]], acc[E[:, 1]]; k = len(E); i = np.arange(k); rows = [(-w, -.003, -1.3), (-w*.55, up, -.4), (w*.55, up, .4), (w, -.003, 1.3)]
    for (o0, h0, a0), (o1, h1, a1) in zip(rows, rows[1:]):
        W = np.vstack([p+n0*h0+w0*o0, q+n1*h0+w1*o0, q+n1*h1+w1*o1, p+n0*h1+w0*o1]); Q = np.vstack([n0*math.cos(a0)+w0*math.sin(a0), n1*math.cos(a0)+w1*math.sin(a0), n1*math.cos(a1)+w1*math.sin(a1), n0*math.cos(a1)+w0*math.sin(a1)]); obj.add(W, np.vstack([np.stack([i+k, i, i+3*k], 1), np.stack([i+k, i+3*k, i+2*k], 1)]), Q, m)
def pocket(obj, src, fn, depth, wall, floor, ratio=.4, lean=0.0):
    """A recess: walls that look into it and a floor `depth` below the surface."""
    V, F = thin(cut(src, fn), ratio); N = normal(V); W, G, Q = flange(V, F, N, 0, depth, lean); obj.add(W, G[:, ::-1], -Q, wall)
    if floor: obj.add(V-N*depth, F, N, floor)
X, Y, Z = 0, 1, 2
def yz(pts, r=.02): f = poly2(soft(pts, r)); return lambda p: np.where(p[:, 0] > .30, f(p[:, 1], p[:, 2]), 1.0)
def xz(pts, r=.02, back=True): f = poly2(soft(pts, r)); return lambda p: np.where((p[:, 1] > 0) == back, f(np.abs(p[:, 0]), p[:, 2]), 1.0)
uf = lambda p: p[:, 0]+(p[:, 1]-nz(p[:, 2])); ur = lambda p: p[:, 0]+(tz(p[:, 2])-p[:, 1])             # along the nose or tail and round its corner
def uz(pts, u, r=.02, back=True): f = poly2(soft(pts, r)); return lambda p: np.where((p[:, 1] > 0) == back, f(u(p), p[:, 2]), 1.0)
def both(*fs): return lambda p: np.maximum.reduce([f(p) for f in fs])
def either(*fs): return lambda p: np.minimum.reduce([f(p) for f in fs])
def neg(f): return lambda p: -f(p)
def grown(f, d): return lambda p: f(p)-d


def pane(sheet, fn, band, g, src=None):
    inner = grown(fn, -band); a = sheet.split(inner, 0); V, F = thin(a.M, .12); N = normal(V); sk.add(V-N*.004, F, N, g)
    V, F = thin(sheet.M, .3); N = normal(V); S_.add(V-N*.004, F, N, gloss); W, G, Q = flange(V-N*.004, F, N, 0, .012); S_.add(W, G, Q, gloss); S_.add(V-N*.010, F[:, ::-1], -N, dark)
def lathe(M, rows, o, ax, n=40):
    """rows: (distance along the axis, radius, material of the band to the next row), seen from the axis' end."""
    ax = Vec(ax).normalized(); e1 = ax.cross(Vec((0, 0, 1)) if abs(ax.z) < .9 else Vec((0, 1, 0))).normalized(); e2 = ax.cross(e1); P = lambda d, r, k: Vec(o)+ax*d+(e1*math.cos(2*math.pi*k/n)+e2*math.sin(2*math.pi*k/n))*r
    for (d0, r0, m), (d1, r1, _) in zip(rows, rows[1:]):
        for k in range(n):
            q = [P(d0, r0, k), P(d0, r0, k+1), P(d1, r1, k+1), P(d1, r1, k)]
            if r1 < 1e-6: q = q[:3]
            elif r0 < 1e-6: q = [q[0], q[2], q[3]]
            M.face(q, m)
class Kit(Mesh):
    """Parts put together from solids; shared corners, smooth but for real edges."""
    def done(s, at=(0, 0, 0), angle=35, recalc=False):
        if s.name in NAMES and not getattr(s, "split_", 0):
            c = np.array([np.mean([tuple(s.v[k]) for k in f], axis=0) for f in s.f]); d = code(np.abs(c)*[1, 0, 1]+c*[0, 1, 0], 1); d = np.where(d == 1, np.where(c[:, 0] > 0, 1, -1), d); all_, name = (s.f, s.m), s.name; s.split_ = 1
            for g, nm in (*NAMES[name].items(), (0, name)):
                s.f, s.m, s.name = [f for f, e in zip(all_[0], d) if e == g], [m for m, e in zip(all_[1], d) if e == g], nm; o = s.done(at, angle, recalc) if s.f else None
            return o
        bm = bmesh.new()
        for f, i in zip(s.f, s.m):
            try: g = bm.faces.new([bm.verts.new(Vec(s.v[k])-Vec(at)) for k in f]); g.material_index = i; g.smooth = True
            except ValueError: pass
        bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-5); bmesh.ops.dissolve_degenerate(bm, edges=bm.edges, dist=1e-6)
        if recalc: bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
        me = bpy.data.meshes.new(s.name); bm.to_mesh(me); bm.free()
        for m in s.mats: me.materials.append(m)
        me.set_sharp_from_angle(angle=math.radians(angle)); o = bpy.data.objects.new(s.name, me); o.location = at; bpy.context.scene.collection.objects.link(o); OBJ.append(o); return o
def on(x, y, z): p = onto(np.array([[abs(x), y, z]], float), 8); n = normal(p)[0]; p = p[0]; g = 1 if x >= 0 else -1; return Vec((p[0]*g, p[1], p[2])), Vec((n[0]*g, n[1], n[2]))
def loft(M, rings, m, cap=True):
    for A, B in zip(rings, rings[1:]):
        for k in range(len(A)): n = (k+1) % len(A); M.face([A[k], A[n], B[n], B[k]], m)
    if cap: M.face(rings[0][::-1], m); M.face(rings[-1], m)
def rr(x0, y0, x1, y1, r=.06, n=6):
    o = []
    for cx, cy, a in ((x1-r, y0+r, -90), (x1-r, y1-r, 0), (x0+r, y1-r, 90), (x0+r, y0+r, 180)): o += [(cx+r*math.cos(math.radians(a+90*i/n)), cy+r*math.sin(math.radians(a+90*i/n))) for i in range(n+1)]
    return o
def tubes(M, path, rad, m, n=12, sq=1.0, flat=None):
    path = [Vec(p) for p in path]; rings = []
    for i, p in enumerate(path):
        way = (path[min(i+1, len(path)-1)]-path[max(i-1, 0)]).normalized(); a = way.cross(UP if abs(way.z) < .9 else Vec((0, 1, 0))).normalized(); up = a.cross(way)
        rings.append([p+(a*math.cos(2*math.pi*k/n)+up*sq*math.sin(2*math.pi*k/n))*rad[i] for k in range(n)])
    loft(M, rings, m)
def egg(M, at, rx, ry, rz, m, n=20, lo=-1.0, hi=1.0, shape=lambda x, y, z: (x, y, z), rows=12):
    at = Vec(at); loft(M, [[at+Vec(shape(rx*math.sqrt(max(1-t*t, .002))*math.cos(2*math.pi*k/n), ry*math.sqrt(max(1-t*t, .002))*math.sin(2*math.pi*k/n), rz*t)) for k in range(n)] for t in [math.sin((lo+(hi-lo)*i/rows)*math.pi/2) for i in range(rows+1)]], m)
def slab(M, x0, x1, y0, y1, z0, z1, m, r=.012, X=None):
    """A box with rounded upright edges and softened top and bottom."""
    e = min(r*.5, (z1-z0)*.3); P = lambda k, z: [(X @ Vec((x, y, z))) if X else Vec((x, y, z)) for x, y in rr(x0+k, y0+k, x1-k, y1-k, r, 3)]
    loft(M, [P(e, z0), P(0, z0+e), P(0, z1-e), P(e, z1)], m)

def cushion(C, w, d, h, m, A, r=.05, top=1.0, crown=.0):
    rows = [(0, .86), (.012, .95), (.035, 1)]+[(h*f, 1) for f in (.3, .55, .8)]+[(h-.012, .95), (h, .84)]; rows.sort(); rings = []
    for z, k in rows: t_ = 1+(top-1)*z/h; rings.append([A @ Vec((x*k*t_, y*k-(crown*math.sin(math.pi*z/h) if y < 0 else 0), z)) for x, y in rr(-w/2, -d/2, w/2, d/2, r, 3)])
    loft(C, rings, m)
bandm = mat("plate_blue", (24, 62, 150), .4, **K); ink = mat("plate_ink", (16, 16, 18), .5, **K)
def plate(name, at, n):
    n = Vec(n).normalized(); x = Vec((0, 0, 1)).cross(n).normalized(); X = Matrix((x, n.cross(x), n)).transposed().to_4x4(); X = Matrix.Translation(at) @ X
    M = Kit(name); slab(M, -.268, .268, -.063, .063, -.02, .004, black, .010, X); M.box((-.26, -.055, 0), (.26, .055, .006), whitep, X); M.box((-.257, -.052, .001), (-.217, .052, .0066), bandm, X); M.done(recalc=True)
    for body, size, px, py, m in (("KEV-418", .098, .020, -.036, ink), ("FIN", .020, -.237, -.042, whitep)):
        q = text(body, size, (0, 0, 0), (0, 0, 0), m, 0); q.data.resolution_u = 4; bpy.context.view_layer.update(); me = bpy.data.meshes.new_from_object(q.evaluated_get(bpy.context.evaluated_depsgraph_get())); bpy.data.objects.remove(q)
        for v in me.vertices: v.co = X @ Vec((v.co.x*(.92 if size > .05 else 1)+px, v.co.y+py, .0074))
        o = bpy.data.objects.new(name+"_"+body[:3], me); bpy.context.scene.collection.objects.link(o); OBJ.append(o)
