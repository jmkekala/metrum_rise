# SPDX-License-Identifier: GPL-3.0-or-later
"""Mesh kit of the sweeper: soft-edged solids gathered into named parts. Metres, Z up, nose at -Y."""
import bpy, bmesh, math, os, sys
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from meshkit import mat as _mat, setup, shot, Mesh, V, Matrix, UP
from mathutils.geometry import delaunay_2d_cdt
def mat(n, rgb, rough=.6, metal=0., **k): return _mat(n, rgb, rough, metal, noise=0, **k)
OBJ = []
def rr(x0, y0, x1, y1, r=.03, n=5):
    r = min(r, abs(x1-x0)*.499, abs(y1-y0)*.499); o = []
    for cx, cy, a in ((x1-r, y0+r, -90), (x1-r, y1-r, 0), (x0+r, y1-r, 90), (x0+r, y0+r, 180)): o += [(cx+r*math.cos(math.radians(a+90*i/n)), cy+r*math.sin(math.radians(a+90*i/n))) for i in range(n+1)]
    return o
def rounded(p, r=.05, n=5):
    o = []
    for i, q in enumerate(p):
        a, b, c = V(p[i-1]), V(q), V(p[(i+1) % len(p)]); u, w = (a-b), (c-b); k = min(r, u.length*.45, w.length*.45); A, B = b+u.normalized()*k, b+w.normalized()*k
        for j in range(n+1): t = j/n; z = A*(1-t)**2+b*2*t*(1-t)+B*t*t; o.append((z.x, z.y))
    return o
def area(lp): return sum(a[0]*b[1]-b[0]*a[1] for a, b in zip(lp, lp[1:]+lp[:1]))/2
def ccw(lp): return lp if area(lp) > 0 else lp[::-1]
def grow(p, d):
    p = ccw(p); o = []
    for i, q in enumerate(p):
        e = (V(p[(i+1) % len(p)])-V(p[i-1])).normalized(); o.append((q[0]+e.y*d, q[1]-e.x*d))
    return o
def spline(pts, n=8):
    """Catmull-Rom through the points."""
    P = [V(p) for p in pts]; P = [P[0]*2-P[1]]+P+[P[-1]*2-P[-2]]; o = []
    for i in range(1, len(P)-2):
        a, b, c, d = P[i-1:i+3]
        for j in range(n): t = j/n; o.append(.5*((2*b)+(c-a)*t+(2*a-5*b+4*c-d)*t*t+(-a+3*b-3*c+d)*t**3))
    return o+[P[-2]]
class Part:
    def __init__(s, name): s.name, s.bm, s.mats, s.M = name, bmesh.new(), [], None
    def mi(s, m):
        if m not in s.mats: s.mats.append(m)
        return s.mats.index(m)
    def take(s, bm, m=None, M=None):
        """Moves a finished piece into the part; m None keeps the faces' own material numbers."""
        M = (s.M if s.M and not M else (s.M @ M if s.M else M)); mp = {}
        if bm.edges and all(len(e.link_faces) == 2 for e in bm.edges): bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
        for v in bm.verts: mp[v] = s.bm.verts.new(M @ v.co if M else v.co)
        i = s.mi(m) if m else None; turned = M is not None and M.determinant() < 0
        for f in bm.faces:
            try: g = s.bm.faces.new([mp[v] for v in (reversed(f.verts) if turned else f.verts)]); g.material_index = f.material_index if i is None else i
            except ValueError: pass
        bm.free(); return s
    def soft(s, bm, r, seg, ang=30):
        if r > 0:
            bm.normal_update(); e = [e for e in bm.edges if len(e.link_faces) == 2 and e.calc_face_angle(0) > math.radians(ang)]
            if e: bmesh.ops.bevel(bm, geom=e, offset=r, segments=seg, profile=.5, affect="EDGES", clamp_overlap=True, material=-1)
    def box(s, a, b, m, r=.005, seg=2, M=None):
        bm = bmesh.new(); a, b = [min(p, q) for p, q in zip(a, b)], [max(p, q) for p, q in zip(a, b)]
        v = [bm.verts.new((x, y, z)) for z in (a[2], b[2]) for y in (a[1], b[1]) for x in (a[0], b[0])]
        for q in ((0,2,3,1),(4,5,7,6),(0,1,5,4),(1,3,7,5),(3,2,6,7),(2,0,4,6)): bm.faces.new([v[i] for i in q])
        s.soft(bm, min(r, .45*min(q-p for p, q in zip(a, b))), seg); return s.take(bm, m, M)
    def bar(s, a, b, w, h, m, r=.004, seg=2, up=UP):
        """Flat bar from a to b: w across, h along `up`."""
        a, b = V(a), V(b); z = (b-a).normalized(); x = V(up).cross(z).normalized(); y = z.cross(x)
        return s.box((-w/2, -h/2, 0), (w/2, h/2, (b-a).length), m, r, seg, Matrix.Translation(a) @ Matrix((x, y, z)).transposed().to_4x4())
    def ext(s, loop, ax, lo, hi, m, r=.006, seg=2, M=None, ang=30):
        """A flat outline pushed along an axis: x takes (y, z), y takes (x, z), z takes (x, y)."""
        loop = ccw(loop); lo, hi = min(lo, hi), max(lo, hi); bm = bmesh.new(); P = {"x": lambda a, b, c: (c, a, b), "y": lambda a, b, c: (a, c, b), "z": lambda a, b, c: (a, b, c)}[ax]
        A = [bm.verts.new(P(a, b, lo)) for a, b in loop]; B = [bm.verts.new(P(a, b, hi)) for a, b in loop]; n = len(loop)
        bm.faces.new(A[::-1]); bm.faces.new(B)
        for i in range(n): j = (i+1) % n; bm.faces.new([A[i], A[j], B[j], B[i]])
        if ax == "y": bmesh.ops.reverse_faces(bm, faces=bm.faces)
        s.soft(bm, r, seg, ang); bmesh.ops.triangulate(bm, faces=[f for f in bm.faces if len(f.verts) > 4]); return s.take(bm, m, M)
    def panel(s, loops, fn, m, thick=.02, cuts=(), r=0, back=None, pick=None, flip=False, M=None):
        """A sheet with holes, cut from flat outlines and laid on fn(a, b, outward)."""
        loops = [ccw(l) for l in loops]; pts = [p for l in loops for p in l]; ed, k = [], 0
        for l in loops: ed += [(k+i, k+(i+1) % len(l)) for i in range(len(l))]; k += len(l)
        cv, _, cf, *_ = delaunay_2d_cdt([V(p) for p in pts], ed, [], 0, 1e-6)
        ins = lambda x, y, lp: sum((a[1] > y) != (b[1] > y) and x < (b[0]-a[0])*(y-a[1])/(b[1]-a[1])+a[0] for a, b in zip(lp, lp[1:]+lp[:1])) % 2
        bm = bmesh.new(); vs = [bm.verts.new((*p, 0)) for p in cv]; got = 0
        for t in cf:
            x, y = (sum(cv[i][j] for i in t)/len(t) for j in (0, 1))
            if ins(x, y, loops[0]) and not any(ins(x, y, l) for l in loops[1:]): got += bm.faces.new([vs[i] for i in t]).calc_area()
        want = area(loops[0])-sum(area(l) for l in loops[1:])
        if abs(got-want) > 1e-3+.01*want: print("PANEL AREA", s.name, got, want)
        bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")
        for a, c in cuts: bmesh.ops.bisect_plane(bm, geom=bm.verts[:]+bm.edges[:]+bm.faces[:], plane_co=(c, 0, 0) if a == 0 else (0, c, 0), plane_no=(1, 0, 0) if a == 0 else (0, 1, 0), dist=1e-5)
        bm.normal_update()
        for f in bm.faces:
            if f.normal.z < 0: f.normal_flip()
        out = bmesh.new(); vo = {v: out.verts.new(fn(v.co.x, v.co.y, 0)) for v in bm.verts}; vi = {v: out.verts.new(fn(v.co.x, v.co.y, -thick)) for v in bm.verts}; ib = s.mi(back or m)
        def add(q, i): f = out.faces.new(q[::-1] if flip else q); f.material_index = i
        for f in bm.faces: i = s.mi(pick(f.calc_center_median()) if pick else m); add([vo[v] for v in f.verts], i); add([vi[v] for v in reversed(f.verts)], ib)
        for e in bm.edges:
            if len(e.link_loops) == 1: l = e.link_loops[0]; a, b = l.vert, l.link_loop_next.vert; add([vo[b], vo[a], vi[a], vi[b]], s.mi(pick(l.face.calc_center_median()) if pick else m))
        bm.free()
        if r: s.soft(out, r, 2, 60)
        return s.take(out, None, M)
    def rings(s, R, m, caps=True, closed=True):
        bm = bmesh.new(); Q = [[bm.verts.new(p) for p in g] for g in R]; n = len(R[0])
        for A, B in zip(Q, Q[1:]):
            for k in range(n if closed else n-1): j = (k+1) % n; bm.faces.new([A[k], A[j], B[j], B[k]])
        if caps:
            for g, w in ((Q[0], 1), (Q[-1], 0)): bm.faces.new(g[::-1] if w else g)
            bmesh.ops.triangulate(bm, faces=[f for f in bm.faces if len(f.verts) > 4])
        return s.take(bm, m)
    def tube(s, path, r, m, n=10, sub=0, squash=1):
        """A hose or rod along points; r a number or a function of the share along it."""
        P = spline(path, sub) if sub else [V(p) for p in path]; R = []; side = None; rf = r if callable(r) else (lambda t: r)
        L = [0]
        for a, b in zip(P, P[1:]): L.append(L[-1]+(b-a).length)
        for i, p in enumerate(P):
            w = (P[min(i+1, len(P)-1)]-P[max(i-1, 0)]).normalized()
            side = (w.cross(UP if abs(w.z) < .9 else V((0, 1, 0))) if side is None else side-w*side.dot(w)).normalized(); u = side.cross(w); q = rf(L[i]/L[-1])
            R.append([p+(side*math.cos(2*math.pi*k/n)+u*squash*math.sin(2*math.pi*k/n))*q for k in range(n)][::-1])
        return s.rings(R, m)
    def corrugated(s, path, r, m, pitch=.022, n=16):
        """A ribbed suction hose."""
        P = spline(path, 24); L = [0]
        for a, b in zip(P, P[1:]): L.append(L[-1]+(b-a).length)
        def at(d):
            i = max(j for j in range(len(L)) if L[j] <= d); i = min(i, len(P)-2); return P[i].lerp(P[i+1], (d-L[i])/(L[i+1]-L[i]))
        k = int(L[-1]/pitch); D = [(j+f, q) for j in range(k) for f, q in ((0, .90), (.25, 1), (.6, 1), (.8, .90))]; tot = L[-1]
        pts = [at(min(d*tot/k, tot)) for d, _ in D]; rad = [q*r for _, q in D]; side = None; R = []
        for i, p in enumerate(pts):
            w = (pts[min(i+2, len(pts)-1)]-pts[max(i-2, 0)]).normalized(); side = (w.cross(V((1, 0, 0)) if abs(w.x) < .8 else UP) if side is None else side-w*side.dot(w)).normalized(); u = side.cross(w)
            R.append([p+(side*math.cos(2*math.pi*h/n)+u*math.sin(2*math.pi*h/n))*rad[i] for h in range(n)][::-1])
        return s.rings(R, m)
    def turn(s, rows, o, ax, m, n=28, a0=0):
        """Rows of (distance along the axis, radius[, material]); each band takes its first row's material."""
        o, z = V(o), V(ax).normalized(); x = z.cross(UP if abs(z.z) < .9 else V((0, 1, 0))).normalized(); y = z.cross(x); bm = bmesh.new()
        G = [[bm.verts.new(o+z*q[0])] if q[1] < 1e-6 else [bm.verts.new(o+z*q[0]+(x*math.cos(a0+2*math.pi*k/n)+y*math.sin(a0+2*math.pi*k/n))*q[1]) for k in range(n)] for q in rows]
        for A, B, q in zip(G, G[1:], rows):
            i = s.mi(q[2] if len(q) > 2 else m)
            for k in range(n):
                j = (k+1) % n; f = [A[k % len(A)], A[j % len(A)], B[j % len(B)], B[k % len(B)]]; f = [v for h, v in enumerate(f) if v not in f[:h]]
                if len(f) > 2: bm.faces.new(f).material_index = i
        return s.take(bm)
    def cyl(s, a, b, r, m, n=20, c=.003):
        a, b = V(a), V(b); L = (b-a).length; c = min(c, L*.4, r*.4)
        return s.turn([(0, 0), (0, r-c), (c, r), (L-c, r), (L, r-c), (L, 0)], a, b-a, m, n)
    def bolt(s, at, ax, r, m, h=.007): return s.turn([(-.001, 0), (-.001, r), (h*.75, r), (h, r*.8), (h, 0)], at, ax, m, 6)
    def rivet(s, at, ax, r, m, h=.0028, n=4):
        o, z = V(at), V(ax).normalized(); x = z.cross(UP if abs(z.z) < .9 else V((0, 1, 0))).normalized(); y = z.cross(x); i = s.mi(m)
        R = [[s.bm.verts.new((s.M @ q) if s.M else q) for q in [o+z*d+(x*math.cos(2*math.pi*k/n)+y*math.sin(2*math.pi*k/n))*w for k in range(n)]] for d, w in ((-.0004, r), (h, r*.55))]
        for k in range(n): f = s.bm.faces.new([R[0][k], R[0][(k+1) % n], R[1][(k+1) % n], R[1][k]]); f.material_index = i
        f = s.bm.faces.new(R[1]); f.material_index = i; return s
    def text(s, body, size, M, m, fat=0, lift=.0012, wide=1, sp=1):
        c = bpy.data.curves.new(body, "FONT"); c.body = body; c.size = size; c.align_x = "CENTER"; c.align_y = "CENTER"; c.offset = fat; c.space_character = sp; c.resolution_u = 4; o = bpy.data.objects.new(body, c); bpy.context.scene.collection.objects.link(o); bpy.context.view_layer.update()
        me = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get())); bpy.data.objects.remove(o); bm = bmesh.new(); bm.from_mesh(me); bm.normal_update()
        for f in bm.faces:
            if f.normal.z < 0: f.normal_flip()
        for v in bm.verts: v.co = (v.co.x*wide, v.co.y, lift)
        return s.take(bm, m, M)
    def done(s, sharp=40, weld=True, wn=True):
        if weld: bmesh.ops.remove_doubles(s.bm, verts=s.bm.verts, dist=1e-6)
        me = bpy.data.meshes.new(s.name); s.bm.to_mesh(me); s.bm.free()
        for m in s.mats: me.materials.append(m)
        me.polygons.foreach_set("use_smooth", [True]*len(me.polygons)); me.set_sharp_from_angle(angle=math.radians(sharp))
        o = bpy.data.objects.new(s.name, me); bpy.context.scene.collection.objects.link(o)
        if weld and wn: w = o.modifiers.new("wn", "WEIGHTED_NORMAL"); w.keep_sharp = True
        OBJ.append(o); return o
def frame(o, right, up):
    """Matrix whose x is `right`, y is `up` and z faces out."""
    x, y = V(right).normalized(), V(up).normalized(); return Matrix.Translation(V(o)) @ Matrix((x, y, x.cross(y))).transposed().to_4x4()
