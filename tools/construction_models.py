# SPDX-License-Identifier: GPL-3.0-or-later

"""The things on every building site, written to godot/assets/models/construction/.
blender -b --factory-startup -P tools/construction_models.py [-- look]
Metres, Z up, noses at -Y; the GLBs are Y up. Colours are in the vertices. Parts that move are nodes of their own with
the origin on their axle; `pose_digger` and `pose_crane` show how they go. My own shapes, no real make."""
import bpy, bmesh, math, os, sys
from mathutils import Vector as V, Matrix
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__))); OUT = ROOT+"/godot/assets/models/construction"; HERE = ROOT+"/rust/target/construction"; S = bpy.context.scene
YEL, DRK, BLK, GRY, LGT, WHT = (200, 142, 34), (52, 53, 55), (30, 30, 31), (112, 114, 116), (158, 160, 160), (206, 206, 200)
GLS, RUB, CON, WOD, BRK, BLU, REDD, SAN, GRN, HIV = (34, 44, 50), (38, 37, 36), (158, 156, 150), (190, 158, 112), (146, 84, 64), (70, 94, 116), (132, 52, 42), (166, 142, 106), (66, 92, 78), (214, 200, 40)
lin = lambda c: tuple((x/255/12.92 if x < 10.3 else ((x/255+.055)/1.055)**2.4) for x in c)
def shade(R, c): f = R.choice((.88, .95, 1., 1.05)); return tuple(int(q*f) for q in c)
def paint():
    if "site_paint" in bpy.data.materials: return bpy.data.materials["site_paint"]
    m = bpy.data.materials.new("site_paint"); m.use_nodes = True; nt = m.node_tree; b = nt.nodes["Principled BSDF"]; b.inputs["Roughness"].default_value = .55; a = nt.nodes.new("ShaderNodeVertexColor"); a.layer_name = "Color"; nt.links.new(a.outputs[0], b.inputs["Base Color"]); return m
class Part:
    def __init__(s, name, at=(0, 0, 0), parent=None): s.name, s.at, s.parent, s.bm = name, V(at), parent, bmesh.new(); s.col = s.bm.faces.layers.int.new("c"); s.cols = []; s.sm = s.bm.faces.layers.int.new("s")
    def _add(s, bm, col, bevel=0, smooth=False):
        if bevel: bmesh.ops.bevel(bm, geom=[e for e in bm.edges if e.is_manifold and e.calc_face_angle(0) > .6], offset=bevel, segments=1, affect="EDGES", clamp_overlap=True)
        if col not in s.cols: s.cols.append(col)
        i = s.cols.index(col); m = {v: s.bm.verts.new(v.co) for v in bm.verts}
        for f in bm.faces:
            g = s.bm.faces.new([m[v] for v in f.verts]); g[s.col] = i; g[s.sm] = int(smooth and len(f.verts) == 4)
        bm.free()
    def prof(s, pts, x0, x1, col, bevel=.02):
        """An outline of (forward, z) points drawn across from x0 to x1."""
        bm = bmesh.new(); a = [bm.verts.new((x0, -f, z)) for f, z in pts]; b = [bm.verts.new((x1, -f, z)) for f, z in pts]; n = len(pts)
        bm.faces.new(a); bm.faces.new(b[::-1]); [bm.faces.new((a[i], b[i], b[(i+1) % n], a[(i+1) % n])) for i in range(n)]
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces); s._add(bm, col, bevel)
    def box(s, x0, x1, y0, y1, z0, z1, col, bevel=.015): s.prof([(-y0, z0), (-y1, z0), (-y1, z1), (-y0, z1)], x0, x1, col, bevel)
    def rod(s, a, b, r, col, n=8, caps=True, r2=None):
        a, b = V(a), V(b); d = (b-a).normalized(); u = d.cross(V((0, 0, 1)) if abs(d.z) < .9 else V((1, 0, 0))).normalized(); w = d.cross(u); bm = bmesh.new(); o = math.pi/4 if n == 4 else 0
        A, B = ([bm.verts.new(c+(u*math.cos(o+k*math.tau/n)+w*math.sin(o+k*math.tau/n))*q) for k in range(n)] for c, q in ((a, r), (b, r2 or r)))
        [bm.faces.new((A[k], A[(k+1) % n], B[(k+1) % n], B[k])) for k in range(n)]
        if caps: bm.faces.new(A[::-1]); bm.faces.new(B)
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces); s._add(bm, col, 0, n > 4)
    def done(s):
        me = bpy.data.meshes.new(s.name); s.bm.to_mesh(me); a = me.color_attributes.new("Color", "BYTE_COLOR", "CORNER"); c = [s.cols[f[s.col]] for f in s.bm.faces]; sm = [f[s.sm] for f in s.bm.faces]
        for p, k, q in zip(me.polygons, c, sm):
            p.use_smooth = bool(q)
            for l in p.loop_indices: a.data[l].color = (*lin(k), 1)
        me.materials.append(paint()); o = bpy.data.objects.new(s.name, me); S.collection.objects.link(o); o.location = s.at
        if s.parent: o.parent = s.parent
        s.bm.free(); return o
# ---- the digger, 15 t: 2.5 m wide, turns on its tracks
def P(o, at, d): return o.matrix_basis
def digger():
    t = Part("digger")
    for s in (-1, 1):
        x0, x1 = sorted((s*.78, s*1.26)); L, R = 1.55, .39; path = [(-L+(2*L)*k/16, .02) for k in range(17)]+[(L+math.sin(a)*R, .41-math.cos(a)*R) for a in [math.pi*k/9 for k in range(1, 9)]]; path += [(-f, .82-z) for f, z in path]
        n = len(path)
        for i in range(n):
            (f, z), (g, y) = path[i], path[(i+1) % n]; d = V((g-f, y-z)).normalized(); q = V((d.y, -d.x)); a, b = V((f, z))+d*.015, V((g, y))-d*.015
            t.prof([a, b, b+q*-.05, a+q*-.05], x0, x1, RUB, 0); c = (a+b)/2; t.prof([c-d*.025, c+d*.025, c+d*.02+q*.035, c-d*.02+q*.035], x0+.01, x1-.01, RUB, 0)
        i0, i1 = sorted((s*.84, s*1.20)); t.prof([(-1.35, .26), (1.35, .26), (1.35, .58), (-1.35, .58)], i0, i1, DRK, .03)
        for f, r in ((-1.55, .31), (1.55, .31)): t.rod((i0-.01, -f, .41), (i1+.01, -f, .41), r, DRK, 16); t.rod((i0-.03, -f, .41), (i1+.03, -f, .41), .13, YEL, 10)
        for k in range(6): t.rod((i0-.01, -(-1.1+k*.44), .19), (i1+.01, -(-1.1+k*.44), .19), .10, GRY, 10)
    t.box(-.85, .85, -.75, .75, .42, .72, DRK, .06); t.rod((0, 0, .7), (0, 0, .92), .62, GRY, 20); root = t.done()
    h = Part("house", (0, 0, .92), root); Z = -.92
    h.box(-1.2, 1.2, -1.45, 1.75, .02, .20, DRK, .03)
    arc = [(math.sin(a)*1.24, 1.55+math.cos(a)*.62) for a in [math.pi*(-.5+k/12) for k in range(13)]]   # the counterweight's round back
    bm = bmesh.new(); lo = [bm.verts.new((x, y, .08)) for x, y in arc+[(1.24, 1.15), (-1.24, 1.15)]]; hi = [bm.verts.new((v.co.x*.985, v.co.y-.02, 1.02)) for v in lo]; n = len(lo); bm.faces.new(lo); bm.faces.new(hi[::-1]); [bm.faces.new((lo[i], lo[(i+1) % n], hi[(i+1) % n], hi[i])) for i in range(n)]; bmesh.ops.recalc_face_normals(bm, faces=bm.faces); h._add(bm, DRK, .035)
    h.box(-1.22, 1.22, .10, 1.16, .20, 1.10, YEL, .05); h.box(-1.0, 1.0, .25, 1.45, 1.08, 1.24, YEL, .05); h.box(-.55, .55, .5, 1.3, 1.23, 1.30, DRK, .02)
    h.box(-1.22, -.42, -1.25, .12, .20, .92, YEL, .05); h.box(-1.16, -.48, -1.15, .02, .91, .95, DRK, .01)          # tank and tool box on the right
    for s in (-1, 1):
        for k in range(6): h.box(*sorted((s*1.205, s*1.235)), .72, 1.06, .42+k*.09, .46+k*.09, BLK, 0)
        h.box(*sorted((s*1.215, s*1.23)), .16, .62, .30, 1.0, YEL, .008); h.box(*sorted((s*1.225, s*1.25)), .52, .57, .6, .72, BLK, 0)
    h.rod((-.7, .95, 1.2), (-.7, .95, 1.62), .055, DRK, 10); h.rod((-.7, .95, 1.62), (-.7, 1.02, 1.70), .055, DRK, 10)
    c0, c1 = .24, 1.20   # the cab, on the left
    side = [(-.12, .20), (1.42, .20), (1.50, .75), (1.22, 1.98), (-.02, 2.02), (-.12, 1.1)]; h.prof([(f*.96+.02, z) for f, z in side], c0+.03, c1-.03, GLS, .03)
    for x in (c0, c1-.06):
        for a, b, w in (((1.42, .2), (1.50, .75), .07), ((1.50, .75), (1.22, 1.98), .06), ((-.02, 2.02), (-.12, 1.1), .09), ((-.12, 1.1), (-.12, .2), .09), ((.50, .2), (.46, 2.0), .06)): h.box(0, 0, 0, 0, 0, 0, YEL, 0) if False else h.prof([(a[0]-w/2, a[1]), (a[0]+w/2, a[1]), (b[0]+w/2, b[1]), (b[0]-w/2, b[1])], x, x+.06, YEL, .01)
        h.prof([(-.14, .2), (1.44, .2), (1.47, .62), (-.14, .72)], x, x+.055, YEL, .015)
    h.prof([(1.40, .2), (1.49, .2), (1.53, .5), (1.46, .5)], c0, c1, YEL, .01); h.prof([(-.10, 1.98), (1.30, 1.95), (1.34, 2.02), (1.2, 2.10), (-.06, 2.12)], c0-.03, c1+.03, YEL, .025); h.box(c0+.2, c1-.2, -.9, -.3, 2.10, 2.15, DRK, .01)
    h.box(c0+.1, c0+.24, -1.36, -1.28, 2.03, 2.13, WHT, .01); h.box(c1-.24, c1-.1, -1.36, -1.28, 2.03, 2.13, WHT, .01); h.rod((c1+.02, -1.2, 1.15), (c1+.22, -1.32, 1.35), .015, BLK, 6); h.box(c1+.16, c1+.32, -1.36, -1.31, 1.3, 1.62, BLK, .01); h.rod((c0+.45, -.1, 2.1), (c0+.45, -.1, 2.24), .06, (190, 104, 20), 10)
    for a, b in (((-1.18, -1.22, .95), (-1.18, -1.22, 1.4)), ((-1.18, -1.22, 1.4), (-1.18, -.1, 1.4)), ((-1.18, -.1, 1.4), (-1.18, -.1, .95)), ((c1+.03, -1.2, .75), (c1+.03, -1.2, 1.5))): h.rod(a, b, .018, BLK, 6)
    for x in (-.36, .06): h.prof([(-.1, .2), (.62, .2), (.50, .82), (.2, .86)], x, x+.07, DRK, .015)
    house = h.done(); X = -.115
    b = Part("boom", (X, -.35, .66), house); b.prof([(-.14, -.12), (.1, -.2), (1.7, .42), (2.1, .48), (4.5, -.13), (4.72, -.08), (4.72, .10), (4.55, .2), (2.35, 1.04), (1.75, 1.02), (0, .2), (-.14, .12)], -.19, .19, YEL, .03)
    for q in (-.21, .17): b.prof([(1.7, .62), (2.15, .62), (2.12, .84), (1.8, .86)], q, q+.04, DRK, .01)
    for q in (-.12, .06): b.prof([(1.75, .95), (2.25, .98), (2.05, 1.26), (1.9, 1.26)], q, q+.06, DRK, .01)
    b.rod((-.23, 0, 0), (.23, 0, 0), .11, DRK, 12); b.rod((-.25, -4.6, 0), (.25, -4.6, 0), .10, DRK, 12); b.box(.19, .27, -1.62, -1.5, .75, .9, WHT, .01); [b.rod((x, -2.3, 1.05), (x, -4.4, .27), .02, BLK, 6) for x in (-.13, -.08, .13)]; boom = b.done()
    k = Part("stick", (0, -4.6, 0), boom); k.prof([(-.62, .12), (-.55, .02), (-.1, -.2), (.25, -.22), (2.35, -.12), (2.45, -.03), (2.45, .08), (2.3, .14), (.35, .40), (-.5, .38), (-.62, .32)], -.15, .15, YEL, .025)
    for q in (-.10, .05): k.prof([(.2, .34), (.75, .3), (.6, .56), (.48, .56)], q, q+.05, DRK, .01)
    k.rod((-.2, -2.36, 0), (.2, -2.36, 0), .075, DRK, 10); stick = k.done()
    u = Part("bucket", (0, -2.36, 0), stick); shell = [(.02, .36), (.38, .46), (.74, .40), (1.0, .16), (1.10, -.14), (1.12, -.36)]; inn = [(f*.93, z*.90-.01) for f, z in shell]
    for i in range(5): u.prof([shell[i], shell[i+1], inn[i+1], inn[i]], -.46, .46, DRK, 0)
    for x in (-.48, .44): u.prof([(-.02, -.08)]+[(f+.01, z+.01) for f, z in shell], x, x+.04, DRK, 0)
    for i in range(5): x = -.42+i*.21; u.prof([(1.05, -.30), (1.15, -.30), (1.12, -.55), (1.09, -.55)], x-.045, x+.045, GRY, .005)
    for q in (-.14, .09): u.prof([(-.1, -.09), (.12, -.09), (.2, .4), (.0, .58), (-.1, .54)], q, q+.05, DRK, .01)
    bucket = u.done()
    def ram(name, pa, a, pb, b_, r, L):   # a barrel and a rod, each turned towards the other's pin
        B = Part(name+"_barrel", a, pa); B.rod((0, .06, 0), (0, -L, 0), r, DRK, 10); B.rod((-r*1.25, 0, 0), (r*1.25, 0, 0), r*.95, DRK, 8); R_ = Part(name+"_rod", b_, pb); R_.rod((0, .05, 0), (0, -L*.98, 0), r*.55, LGT, 10); R_.rod((-r*1.2, 0, 0), (r*1.2, 0, 0), r*.9, DRK, 8); return B.done(), R_.done()
    for s in (-1, 1): ram("boom_ram_"+("r" if s < 0 else "l"), house, (X+s*.29, -1.12, .30), boom, (s*.29, -1.9, .72), .075, 1)
    ram("stick_ram", boom, (0, -2.0, 1.17), stick, (0, .5, .26), .08, 1); ram("bucket_ram", stick, (0, -.54, .48), bucket, (0, .03, .48), .065, 1)
    # a barrel as long as the shortest the ram gets, and a rod that reaches the rest
    k = kids(root); R_ = {}
    for i in range(41):
        pose_digger(root, *dig(i/40))
        for r in RAMS: R_.setdefault(r, []).append((k[r+"_barrel"].matrix_world.translation-k[r+"_rod"].matrix_world.translation).length)
    for r, d in R_.items():
        L = min(d)*.93; print("RAM", r, round(min(d), 2), round(max(d), 2), "ok" if max(d) < 2*L else "TOO SHORT")
        for e in ("_barrel", "_rod"): k[r+e].data.transform(Matrix.Diagonal((1, L, 1, 1)))
    return root
RAMS = ("boom_ram_l", "boom_ram_r", "stick_ram", "bucket_ram")
def kids(root): return {o.name.split(".")[0]: o for o in root.children_recursive}|{"digger": root}
def pose_digger(root, turn, boom, stick, bucket):
    """Degrees: the house to its left, and each of boom, stick and bucket down from straight ahead of what carries it."""
    k = kids(root); k["house"].rotation_euler.z = math.radians(turn)
    for n, a in (("boom", boom), ("stick", stick), ("bucket", bucket)): k[n].rotation_euler.x = math.radians(a)
    bpy.context.view_layer.update()
    for r in RAMS:
        a, b = k[r+"_barrel"], k[r+"_rod"]
        for o, to in ((a, b), (b, a)):
            d = o.parent.matrix_world.inverted() @ to.parent.matrix_world @ to.location-o.location; o.rotation_euler.x = math.atan2(-d.z, -d.y)
DIG = [(0, 0, -34, 62, 25), (.16, 0, -14, 62, 10), (.34, 0, -10, 104, 42), (.46, 0, -40, 112, 74), (.62, 62, -42, 92, 76), (.72, 62, -42, 72, -5), (.80, 62, -42, 72, -5), (1, 0, -34, 62, 25)]
def dig(t):
    t %= 1
    for a, b in zip(DIG, DIG[1:]):
        if a[0] <= t <= b[0]: q = (t-a[0])/(b[0]-a[0]); q = q*q*(3-2*q); return [x+(y-x)*q for x, y in zip(a[1:], b[1:])]
# ---- the crane: base, as many 3 m sections as it takes, and a top that turns
def crane():
    CY = (190, 150, 58); b = Part("crane_base"); b.box(-2.3, 2.3, -.45, .45, 0, .45, GRY, .03); b.box(-.45, .45, -2.3, 2.3, 0, .45, GRY, .03)
    for x, y in ((-1.5, -1.5), (1.5, -1.5), (1.5, 1.5), (-1.5, 1.5)): b.box(x-.75, x+.75, y-.75, y+.75, 0, .5, CON, .04); b.box(x-.7, x+.7, y-.7, y+.7, .52, 1.0, CON, .04)
    b.box(-.95, .95, -.95, .95, .45, 1.2, CY, .03); base = b.done()
    m = Part("crane_section"); q = .8; C = [(-q, -q), (q, -q), (q, q), (-q, q)]
    for i in range(4):
        (x, y), (u, w) = C[i], C[(i+1) % 4]; m.rod((x, y, 0), (x, y, 3), .085, CY, 4, False); m.rod((x, y, 0), (u, w, 0), .05, CY, 4, False); m.rod((x, y, 0), (u, w, 1.5), .045, CY, 4, False); m.rod((u, w, 1.5), (x, y, 3), .045, CY, 4, False)
    [m.rod((s*.22, .55, 0), (s*.22, .55, 3), .02, GRY, 4, False) for s in (-1, 1)]; [m.rod((-.22, .55, .15+k*.3), (.22, .55, .15+k*.3), .014, GRY, 4, False) for k in range(10)]; section = m.done()
    t = Part("crane_top"); t.rod((0, 0, 0), (0, 0, .45), 1.0, DRK, 16); t.box(-.9, .9, -.9, .9, .45, 1.0, CY, .04)
    for x, y in C: t.rod((x*.95, y*.95, 1.0), (x*.12, y*.3, 6.4), .075, CY, 4, False)
    for z in (2.6, 4.2): f = 1-(z-1)/5.4; [t.rod((C[i][0]*f*.95, C[i][1]*f*.95, z), (C[(i+1) % 4][0]*f*.95, C[(i+1) % 4][1]*f*.95, z), .045, CY, 4, False) for i in range(4)]
    def truss(y0, y1, z, n, w, h):
        d = (y1-y0)/n; A = lambda k, s: V((s*w, y0+d*k, z)); T = lambda k: V((0, y0+d*(k+.5), z+h))
        for s in (-1, 1): t.rod(A(0, s), A(n, s), .065, CY, 4, False); [t.rod(A(k, s), T(k), .035, CY, 4, False) for k in range(n)]; [t.rod(T(k), A(k+1, s), .035, CY, 4, False) for k in range(n)]
        t.rod(T(0), T(n-1), .07, CY, 4, False); [t.rod(A(k, -1), A(k, 1), .035, CY, 4, False) for k in range(n+1)]; return T
    T = truss(-.9, -40, 1.0, 26, .6, 1.15); truss(.9, 12, .9, 6, .65, .01)
    t.box(-.75, .75, 1.0, 11.8, .84, .90, GRY, 0)
    for y in (9.2, 10.1, 11.0): t.box(-.62, .62, y, y+.8, -1.1, 1.1, CON, .04)
    t.box(-.5, .5, 5.2, 6.8, .95, 1.8, DRK, .04)
    for y in (-15, -29): p = min((T(k) for k in range(26)), key=lambda v: abs(v.y-y)); t.rod((0, 0, 6.4), p, .035, DRK, 4, False)
    [t.rod((0, 0, 6.4), (s*.6, 10.6, 1.0), .035, DRK, 4, False) for s in (-1, 1)]; t.rod((0, 0, 6.3), (0, 0, 7.3), .025, GRY, 4); t.rod((0, 0, 7.3), (0, 0, 7.45), .09, REDD, 8)
    t.box(.95, 2.25, -1.35, .55, -.35, 1.75, GLS, .03); t.box(.92, 2.28, -1.30, .58, -.40, .25, WHT, .03); t.box(.90, 2.30, -1.45, .60, 1.70, 1.84, WHT, .03); [t.box(x, x+.07, y, y+.07, .2, 1.72, WHT, 0) for x in (.93, 2.2) for y in (-1.36, -.3, .5)]
    [t.rod((s*.75, 1, 1.9), (s*.75, 11.8, 1.9), .02, CY, 4, False) for s in (-1, 1)]; [t.rod((s*.75, 1+k*1.8, .9), (s*.75, 1+k*1.8, 1.9), .02, CY, 4, False) for s in (-1, 1) for k in range(7)]; top = t.done()
    r = Part("crane_trolley", (0, -20, .92), top); r.box(-.7, .7, -.7, .7, -.16, -.04, DRK, .02); [r.rod((x-.04, y, 0), (x+.04, y, 0), .1, GRY, 8) for x in (-.6, .6) for y in (-.5, .5)]; tr = r.done()
    r = Part("crane_rope", (0, 0, -.12), tr); [r.rod((x, y, 0), (x, y, -1), .016, BLK, 4, False) for x in (-.16, .16) for y in (-.1, .1)]; r.done()
    k = Part("crane_hook", (0, 0, -8.12), tr); k.box(-.24, .24, -.14, .14, -.5, .1, YEL, .03); pts = [V((0, 0, -.5)), V((0, 0, -.72))]+[V((math.sin(a)*.14, 0, -.86+math.cos(a)*.14)) for a in [k_*math.pi/5 for k_ in range(1, 8)]]; [k.rod(a, c, .035, DRK, 6) for a, c in zip(pts, pts[1:])]; k.done(); return base, section, top
# ---- what stands about
def things_hat(c=None):
    c = c or WHT
    p = Part("hard_hat"); n = 14; ring = lambda a, r, z: [V((math.sin(k*math.tau/n)*r*.88, -math.cos(k*math.tau/n)*r, z)) for k in range(n)]
    bm = bmesh.new(); L = [[bm.verts.new(v) for v in ring(0, r, z)] for r, z in ((.128, 0), (.126, .035), (.112, .078), (.080, .108), (.035, .122))]; [bm.faces.new((A_[k], A_[(k+1) % n], B_[(k+1) % n], B_[k])) for A_, B_ in zip(L, L[1:]) for k in range(n)]; bm.faces.new(L[-1]); brim = [bm.verts.new((v.co.x*1.10, v.co.y*(1.42 if v.co.y < -.05 else 1.10), -.006)) for v in L[0]]; [bm.faces.new((brim[k], brim[(k+1) % n], L[0][(k+1) % n], L[0][k])) for k in range(n)]; bmesh.ops.recalc_face_normals(bm, faces=bm.faces); p._add(bm, c, 0, True); p.box(-.018, .018, -.09, .09, .10, .128, c, .006); return p.done()
def things():
    o = {}
    p = Part("site_hut"); p.box(-3, 3, -1.22, 1.22, .22, 2.78, (176, 180, 178), .03); [p.box(x, x+.035, *sorted((s*1.21, s*1.235)), .4, 2.6, (164, 168, 166), 0) for x in [-2.9+k*.2 for k in range(30)] for s in (-1, 1)]
    [p.box(x0, x1, y0, y1, z0, z1, BLU, .015) for x0, x1, y0, y1, z0, z1 in ((-3.03, 3.03, -1.26, 1.26, .14, .32), (-3.03, 3.03, -1.26, 1.26, 2.66, 2.84), (-3.03, -2.87, -1.26, -1.1, .2, 2.8), (2.87, 3.03, -1.26, -1.1, .2, 2.8), (-3.03, -2.87, 1.1, 1.26, .2, 2.8), (2.87, 3.03, 1.1, 1.26, .2, 2.8))]
    p.box(-2.35, -1.45, -1.29, -1.2, .3, 2.35, (120, 128, 130), .015); p.box(-1.62, -1.56, -1.33, -1.27, 1.25, 1.35, BLK, 0); p.box(-2.1, -1.7, -1.30, -1.28, 1.5, 2.1, GLS, 0)
    for x in (-.6, 1.3): p.box(x-.05, x+1.25, -1.28, -1.2, 1.15, 2.2, WHT, .01); p.box(x+.03, x+1.17, -1.30, -1.27, 1.23, 2.12, GLS, 0)
    [p.box(-2.45, -1.35, -1.75-k*.28+.2, -1.28, 0, .28-k*.13, GRY, .01) for k in range(2)]; [p.box(x-.15, x+.15, y-.15, y+.15, 0, .15, CON, .01) for x in (-2.7, 0, 2.7) for y in (-1, 1)]; o["site_hut"] = p.done()
    p = Part("site_stair"); [p.box(x0, x1, -2.2, -1.3, z, z+.05, GRY, 0) for x0, x1, z in [(-2.6, -1.1, 2.88)]+[(-1.1+k*.27, -.83+k*.27, 2.68-k*.2) for k in range(14)]]   # to the door of a hut on a hut
    for y in (-2.2, -1.3): p.rod((-1.1, y, 2.8), (2.75, y, 0), .05, GRY, 4); y > -2 or [p.rod(a, b, .022, YEL, 6) for a, b in (((-1.1, y, 3.9), (2.6, y, 1.1)), ((-2.6, y, 3.9), (-1.1, y, 3.9)), ((-2.6, y, 2.9), (-2.6, y, 3.9)), ((-1.1, y, 2.9), (-1.1, y, 3.9)), ((.8, y, 1.45), (.8, y, 2.5)), ((2.6, y, .1), (2.6, y, 1.1)), ((-2.6, y, 3.4), (-1.1, y, 3.4)))]
    [p.rod((x, y, 0), (x, y, 2.9), .04, GRY, 6) for x in (-2.55, -1.15) for y in (-2.15, -1.35)]; o["site_stair"] = p.done()
    p = Part("site_lamp"); p.box(-.45, .45, -.6, .6, .35, 1.0, YEL, .04); [p.rod((s*.45, 0, .28), (s*.62, 0, .28), .28, RUB, 14) for s in (-1, 1)]; p.rod((0, .3, 1.0), (0, .3, 6.2), .05, LGT, 8); p.rod((-.7, .3, 6.2), (.7, .3, 6.2), .03, DRK, 6); [p.box(x-.17, x+.17, .10, .28, 6.0, 6.4, DRK, .01) for x in (-.55, -.18, .18, .55)]; [p.box(x-.14, x+.14, .08, .10, 6.03, 6.37, (250, 244, 224), 0) for x in (-.55, -.18, .18, .55)]; [p.rod((s*.3, a, .45), (s*1.0, a*1.8, 0), .03, DRK, 6) for s in (-1, 1) for a in (-.5, .5)]; o["site_lamp"] = p.done()
    p = Part("site_toilet"); p.box(-.58, .58, -.58, .58, .04, 2.1, GRN, .03); p.box(-.62, .62, -.62, .62, 0, .14, DRK, .02); p.box(-.60, .60, -.60, .60, 2.08, 2.28, WHT, .06); p.box(-.42, .42, -.61, -.57, .2, 2.0, (78, 106, 92), .01); p.box(.26, .34, -.64, -.6, 1.0, 1.14, WHT, .005); [p.box(-.3, .3, -.62, -.6, 1.7+k*.06, 1.73+k*.06, DRK, 0) for k in range(4)]; p.rod((.4, .4, 2.2), (.4, .4, 2.6), .045, WHT, 8); o["site_toilet"] = p.done()
    p = Part("site_skip"); out = [(-2.0, 1.45), (-1.45, .2), (1.45, .2), (2.0, 1.45)]; i_ = [(-1.9, 1.45), (-1.38, .28), (1.38, .28), (1.9, 1.45)]
    [p.prof([out[k], out[k+1], i_[k+1], i_[k]], -.9, .9, (108, 76, 48), 0) for k in range(3)]; [p.prof(out, x, x+.05, (108, 76, 48), 0) for x in (-.92, .87)]; [p.box(-.98, .98, s*2.0-.05, s*2.0+.05, 1.38, 1.5, DRK, .01) for s in (-1, 1)]; [p.box(*sorted((s*.88, s*.99)), -2, 2, 1.38, 1.5, DRK, .01) for s in (-1, 1)]; [p.prof([(f-.06, .25), (f+.06, .25), (f*1.25+.06, 1.4), (f*1.25-.06, 1.4)], s*.95-.03, s*.95+.03, DRK, 0) for s in (-1, 1) for f in (-1.2, -.4, .4, 1.2)]; [p.box(x-.08, x+.08, -1.3, 1.3, 0, .2, DRK, .01) for x in (-.6, .6)]
    p.prof([(-1.7, .9), (-.9, 1.15), (0, 1.0), (.8, 1.3), (1.7, .95)], -.85, .85, (134, 120, 102), .1); [p.rod((-.6+k*.3, -1.2+k*.5, 1.0), (-.1+k*.2, .2+k*.4, 1.75-k*.12), .05, WOD, 4) for k in range(4)]; o["site_skip"] = p.done()
    p = Part("site_barrow"); p.prof([(-.42, .62), (-.3, .34), (.28, .30), (.62, .62), (.56, .62), (.25, .35), (-.27, .39), (-.36, .62)], -.33, .33, GRN, 0); [p.prof([(-.42, .62), (-.3, .34), (.28, .30), (.62, .62)], x, x+.02, GRN, 0) for x in (-.34, .32)]; p.prof([(-.33, .55), (-.05, .72), (.25, .68), (.5, .56), (.25, .36), (-.25, .4)], -.31, .31, SAN, .03)
    for s in (-1, 1): p.rod((s*.12, -.78, .2), (s*.24, .3, .32), .018, DRK, 6); p.rod((s*.24, .3, .32), (s*.29, 1.02, .74), .018, DRK, 6); p.rod((s*.285, .9, .67), (s*.292, 1.05, .76), .026, BLK, 8); p.rod((s*.24, .25, .32), (s*.27, .35, 0), .018, DRK, 6)
    p.rod((-.045, -.78, .2), (.045, -.78, .2), .2, RUB, 14); p.rod((-.13, -.78, .2), (.13, -.78, .2), .02, GRY, 6); o["site_barrow"] = p.done()
    p = Part("site_mixer"); [p.rod((s*.42, .45, 0), (s*.1, 0, .85), .03, DRK, 6) for s in (-1, 1)]; [p.rod((s*.42, -.45, 0), (s*.1, 0, .85), .03, DRK, 6) for s in (-1, 1)]; prof = [(-.42, .16), (-.32, .33), (.12, .40), (.36, .30), (.56, .2)]; ax = V((0, -.72, .69)).normalized(); c = V((0, 0, 1.0)); [p.rod(c+ax*a[0], c+ax*b[0], a[1], (176, 118, 44), 16, i == 0, b[1]) for i, (a, b) in enumerate(zip(prof, prof[1:]))]; p.rod(c+ax*.50, c+ax*.555, .17, BLK, 16); p.rod(c-ax*.02, c+ax*.03, .415, DRK, 20); p.box(.42, .72, -.2, .25, .7, 1.1, (176, 118, 44), .03); [p.rod((s*.42-.03, .45, .14), (s*.42+.03, .45, .14), .14, RUB, 12) for s in (-1, 1)]; o["site_mixer"] = p.done()
    def pallet(p): [p.box(x-.05, x+.05, -.6, .6, .02, .10, WOD, 0) for x in (-.45, 0, .45)]; [p.box(-.5, .5, y-.05, y+.05, .10, .13, WOD, 0) for y in (-.55, -.33, -.11, .11, .33, .55)]
    p = Part("site_bricks"); pallet(p); import random; R = random.Random(2); base = V(BRK)
    for k in range(6):
        for i in range(4):
            for j in range(4): f = R.choice((.88, .96, 1., 1.08)); p.box(-.47+i*.237, -.245+i*.237, -.56+j*.282, -.29+j*.282, .13+k*.135, .255+k*.135, tuple(int(q*f) for q in base), 0)
    o["site_bricks"] = p.done(); p = Part("site_blocks"); pallet(p); [p.box(-.48+i*.325, -.17+i*.325, -.58+j*.39, -.20+j*.39, .13+k*.2, .32+k*.2, CON, .008) for k in range(4) for i in range(3) for j in range(3)]; o["site_blocks"] = p.done()
    p = Part("site_timber"); [p.box(x-.05, x+.05, y-.05, y+.05, 0, .1, WOD, 0) for x in (0,) for y in (0,)]; [p.box(-.55, .55, y-.05, y+.05, 0, .1, (150, 124, 90), 0) for y in (-1.5, 0, 1.5)]
    for k in range(5): [p.box(-.52+i*.21, -.33+i*.21, -2.1+R.uniform(-.08, .08), 2.1+R.uniform(-.08, .08), .1+k*.075, .165+k*.075, shade(R, WOD), 0) for i in range(5)]
    o["site_timber"] = p.done(); p = Part("site_rebar"); [p.box(-.4, .4, y-.05, y+.05, 0, .1, (150, 124, 90), 0) for y in (-2, 0, 2)]
    for k in range(3): [p.rod((-.25+i*.055+k*.02, -3, .12+k*.035), (-.25+i*.055+k*.02, 3+R.uniform(-.15, .15), .12+k*.035), .016, (104, 66, 46), 5) for i in range(9-k)]
    o["site_rebar"] = p.done(); p = Part("site_load"); [p.box(-1.7, 1.7, y, y+.55, .0, .09, WOD, .005) for y in (-.6, .05)]; [p.box(-1.65, 1.65, -.58, .58, .1+k*.1, .18+k*.1, (178, 148, 104), .005) for k in range(4)]; [p.rod((x, y, .5), (0, 0, 2.6), .012, BLK, 4, False) for x in (-1.4, 1.4) for y in (-.5, .5)]; o["site_load"] = p.done()
    p = Part("site_fence"); [p.rod((x, 0, .1), (x, 0, 2.05), .021, LGT, 6) for x in (-1.72, 1.72)]; [p.rod((-1.72, 0, z), (1.72, 0, z), .019, LGT, 6, False) for z in (.16, 2.0)]; [p.rod((-1.72+k*.156, 0, .16), (-1.72+k*.156, 0, 2.0), .005, LGT, 4, False) for k in range(1, 22)]; [p.rod((-1.72, 0, .16+k*.23), (1.72, 0, .16+k*.23), .005, LGT, 4, False) for k in range(1, 8)]; p.box(-1.95, -1.55, -.35, .35, 0, .14, CON, .03); o["site_fence"] = p.done()
    o["hard_hat"] = things_hat()
    return o
def export(obs, name):
    for o in S.objects: o.select_set(False)
    for r in obs: [q.select_set(True) for q in [r]+r.children_recursive]
    bpy.ops.export_scene.gltf(filepath=f"{OUT}/{name}.glb", use_selection=True, export_animations=False, export_vertex_color="ACTIVE")
    print("MODEL", name, sum(len(p.vertices)-2 for r in obs for q in [r]+r.children_recursive for p in q.data.polygons), "tris", [q.name for r in obs for q in [r]+r.children_recursive])
if __name__ == "__main__":
    for o in list(S.objects): bpy.data.objects.remove(o)
    d = digger(); pose_digger(d, 0, 0, 0, 0); export([d], "digger"); base, sec, top = crane()
    for c, n in ((base, "crane_base"), (sec, "crane_section"), (top, "crane_top")): export([c], n)
    T = things(); [export([o], n) for n, o in T.items()]
    # the pictures
    bpy.ops.mesh.primitive_plane_add(size=300); g = bpy.context.object; m = bpy.data.materials.new("g"); m.use_nodes = True; m.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (.36, .28, .19, 1); g.data.materials.append(m)
    w = bpy.data.worlds.new("w"); S.world = w; w.use_nodes = True; w.node_tree.nodes["Background"].inputs[0].default_value = (.55, .68, .85, 1); w.node_tree.nodes["Background"].inputs[1].default_value = .8
    l = bpy.data.lights.new("sun", "SUN"); l.energy = 3.6; l.angle = .02; l.color = (1, .95, .86); s = bpy.data.objects.new("sun", l); S.collection.objects.link(s); s.rotation_euler = (math.radians(48), 0, math.radians(-38))
    S.render.engine = "CYCLES"; S.cycles.samples = 24; S.cycles.use_denoising = True; S.view_settings.view_transform = "AgX"; S.view_settings.look = "AgX - Medium High Contrast"; S.render.image_settings.file_format = "JPEG"; S.render.resolution_x, S.render.resolution_y = 1300, 800
    cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam")); S.collection.objects.link(cam); S.camera = cam
    def shot(f, at, to, lens): cam.location = at; cam.rotation_euler = (V(to)-V(at)).to_track_quat("-Z", "Y").to_euler(); cam.data.lens = lens; S.render.filepath = HERE+"/look/"+f; bpy.ops.render.render(write_still=True)
    for i, (n, o) in enumerate(T.items()): o.location = (200, i*5, 0)
    base.location = (100, 0, 0); sec.location = (100, 0, 1.2); top.location = (100, 0, 4.2)
    pose_digger(d, *dig(.40)); shot("m_digger.jpg", (9.5, -10.5, 4.2), (.2, -2.2, 1.5), 40)
    shot("m_crane.jpg", (128, -34, 16), (101, -8, 4), 32)
    for n, x, y, a in (("site_hut", -2.5, 2.5, 0), ("site_toilet", 2.2, 2.6, 0), ("site_skip", 5, 2.4, 60), ("site_barrow", -3.4, -1.6, 140), ("site_mixer", -1.6, -1.2, 30), ("site_bricks", 0, -1, 15), ("site_blocks", 1.6, -1.2, -10), ("site_timber", 3.8, -1.2, 70), ("site_fence", -6.4, 1, 60), ("site_load", 200, 200, 0), ("site_rebar", 1, -3.2, 80), ("site_stair", 200, 200, 0), ("site_lamp", -4.9, .2, -20), ("hard_hat", -2.4, -2.6, 20)): T[n].location = (x-50, y, 0); T[n].rotation_euler.z = math.radians(a)
    shot("m_things.jpg", (-50.5, -12, 5.2), (-50.2, .3, .7), 38)
