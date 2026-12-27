# SPDX-License-Identifier: GPL-3.0-or-later
"""SKUUT, the city's shared e-scooter. Blender -b --factory-startup -P tools/scooter_model.py
Metres, front at -Y (the GLBs: Y up, front +Z), origin on the ground in the middle. One surface, colours in COLOR_0.
Nodes that move: `steer` turns about its own up axis (which leans back 13 degrees), `wheel_front`, `wheel_rear` and `stand` about their own X.
Our own shape and name."""
import bpy, bmesh, json, math, os, sys
from mathutils import Matrix, Vector as V
HERE = os.path.dirname(os.path.abspath(__file__)); S = bpy.context.scene
ROOT = os.path.dirname(HERE); FONT = ROOT+"/godot/assets/ui/fonts/OpenSans_SemiCondensed-Bold.ttf"
VIO, CRM, DRK, BLK, RUB, GRY, ALU = (98, 74, 134), (226, 220, 204), (54, 54, 57), (26, 26, 28), (36, 35, 35), (112, 114, 117), (164, 166, 168)
RED, AMB, LMP, SCR = (150, 26, 22), (204, 116, 24), (246, 242, 226), (20, 40, 44)
NAME = "SKUUT"
lin = lambda c: tuple(x/255/12.92 if x < 10.3 else ((x/255+.055)/1.055)**2.4 for x in c)
RAKE = math.radians(13); AX = V((0, math.sin(RAKE), math.cos(RAKE))); FOOT = V((0, -.435, .14)); on = lambda z: FOOT+AX*((z-FOOT.z)/AX.z)
FRONT, REAR, R = V((0, -.47, .135)), V((0, .46, .135)), .135
def mat():
    if "scooter" in bpy.data.materials: return bpy.data.materials["scooter"]
    m = bpy.data.materials.new("scooter"); m.use_nodes = True; nt = m.node_tree; b = nt.nodes["Principled BSDF"]; b.inputs["Roughness"].default_value = .5; a = nt.nodes.new("ShaderNodeVertexColor"); a.layer_name = "Color"; nt.links.new(a.outputs[0], b.inputs["Base Color"]); return m
def rr(w, h, r, n):
    """A rounded rectangle, round and round."""
    r = min(r, w/2-1e-4, h/2-1e-4); return [(sx*(w/2-r)+r*math.cos(a), sy*(h/2-r)+r*math.sin(a)) for q, (sx, sy) in enumerate(((1, 1), (-1, 1), (-1, -1), (1, -1))) for a in [math.pi/2*(q+k/n) for k in range(n+1)]]
class P:
    def __init__(s, name, M=Matrix(), parent=None, low=False): s.name, s.M, s.parent, s.low, s.bm, s.cols = name, M, parent, low, bmesh.new(), []; s.L = s.bm.faces.layers.int.new("c")
    def col(s, c):
        if c not in s.cols: s.cols.append(c)
        return s.cols.index(c)
    def loft(s, rings, c, cap=True, close=False):
        i = s.col(c); q = [[s.bm.verts.new(p) for p in r] for r in rings]; n = len(q[0]); fs = []
        for a, b in zip(q, q[1:]+(q[:1] if close else [])): fs += [s.bm.faces.new((a[k], a[(k+1) % n], b[(k+1) % n], b[k])) for k in range(n)]
        if cap and not close: fs += [s.bm.faces.new(q[0][::-1]), s.bm.faces.new(q[-1])]
        for f in fs: f[s.L] = i
        bmesh.ops.recalc_face_normals(s.bm, faces=fs); return fs
    def sweep(s, pts, sect, c, side=V((1, 0, 0))):
        """A section of (across, along the normal) carried along points; `sect` may be a list with one each."""
        pts = [V(p) for p in pts]; rings = []
        for i, p in enumerate(pts):
            t = (pts[min(i+1, len(pts)-1)]-pts[max(i-1, 0)]).normalized(); u = (side-t*side.dot(t)).normalized(); w = t.cross(u); q = sect[i] if isinstance(sect[0], list) else sect; rings.append([p+u*a+w*b for a, b in q])
        s.loft(rings, c)
    def rod(s, a, b, r, c, n=10, r2=None):
        a, b = V(a), V(b); d = (b-a).normalized(); side = V((0, 0, 1)) if abs(d.z) < .9 else V((1, 0, 0)); n = max(5, n//2) if s.low else n; f = lambda q: [(q*math.cos(k*math.tau/n), q*math.sin(k*math.tau/n)) for k in range(n)]; s.sweep([a, b], [f(r), f(r2 or r)], c, side)
    def lathe(s, at, prof, c, n=40):
        """(x, radius) turned about the X axis through `at`, a closed profile."""
        n = 12 if s.low else n; at = V(at); s.loft([[at+V((x, r*math.cos(a), r*math.sin(a))) for x, r in prof] for a in [k*math.tau/n for k in range(n)]], c, close=True)
    def box(s, at, d, c, r=.004, M=None):
        q = rr(d[0], d[1], r, 1 if s.low else 2); e = min(r, d[2]/3); at = V(at); M = M or Matrix.Identity(3); z = d[2]/2; k = [((d[0]-e)/d[0], -z), (1, -z+e), (1, z-e), ((d[0]-e)/d[0], z)]; s.loft([[at+M @ V((x*f, y*f, h)) for x, y in q] for f, h in k], c)
    def text(s, t, at, size, M, c):
        cu = bpy.data.curves.new("t", "FONT"); cu.body = t; cu.font = bpy.data.fonts.load(FONT, check_existing=True); cu.size = size; cu.align_x = cu.align_y = "CENTER"; cu.resolution_u = 3; cu.extrude = .0006; cu.space_character = 1.06; o = bpy.data.objects.new("t", cu); S.collection.objects.link(o); bpy.context.view_layer.update(); me = bpy.data.meshes.new_from_object(o); bpy.data.objects.remove(o); i = s.col(c)
        b = bmesh.new(); b.from_mesh(me); m = {v: s.bm.verts.new(V(at)+M @ v.co) for v in b.verts}
        for f in b.faces: s.bm.faces.new([m[v] for v in f.verts])[s.L] = i
        b.free()
    def done(s):
        me = bpy.data.meshes.new(s.name); s.bm.normal_update(); s.bm.to_mesh(me); a = me.color_attributes.new("Color", "BYTE_COLOR", "CORNER")
        for p, i in zip(me.polygons, [f[s.L] for f in s.bm.faces]):
            for l in p.loop_indices: a.data[l].color = (*lin(s.cols[i]), 1)
        me.transform(s.M.inverted()); me.polygons.foreach_set("use_smooth", [True]*len(me.polygons)); me.set_sharp_from_angle(angle=math.radians(38)); me.materials.append(mat()); o = bpy.data.objects.new(s.name, me); S.collection.objects.link(o); o.parent = s.parent
        o.matrix_basis = (s.parent.matrix_world.inverted() if s.parent else Matrix()) @ s.M; s.bm.free(); bpy.context.view_layer.update(); return o
def wheel(name, at, parent, motor, low):
    w = P(name, Matrix.Translation(at), parent, low); x = .027; w.lathe(at, [(-x*.55, .100), (-x, .108), (-x, .120), (-x*.72, .130), (-x*.25, R), (x*.25, R), (x*.72, .130), (x, .120), (x, .108), (x*.55, .100)], RUB); y = .019
    w.lathe(at, [(-y, .090), (-y, .104), (y, .104), (y, .090)], ALU)
    if motor: w.lathe(at, [(-.024, .012), (-.026, .070), (-.018, .092), (.018, .092), (.026, .070), (.024, .012)], DRK); low or w.lathe(at, [(-.0275, .040), (-.0275, .044), (.0275, .044), (.0275, .040)], ALU)
    else:
        w.rod(at-V((.026, 0, 0)), at+V((.026, 0, 0)), .026, ALU, 20)
        for k in range(5): a = k*math.tau/5; d = V((0, math.cos(a), math.sin(a))); w.sweep([at+d*.02, at+d*.055, at+d*.094], [rr(.030, .030, .008, 2), rr(.022, .018, .006, 2), rr(.030, .026, .008, 2)], ALU)
    if not low:
        for k in range(36):   # the tread
            a = k*math.tau/36; d = V((0, math.cos(a), math.sin(a))); t = V((0, -d.z, d.y)); q = 1 if k % 2 else -1; w.sweep([at+d*(R-.0005)+t*.004+V((q*.004, 0, 0)), at+d*(.1305)-t*.004+V((q*.0195, 0, 0))], rr(.004, .003, .001, 1), BLK, side=t)
        w.rod(at+d*.098+V((.010, 0, 0)), at+d*.085+V((.024, 0, 0)), .003, BLK, 6)
    return w.done()
def scooter(low=False):
    n = 1 if low else 4; b = P("scooter", low=low); prof = lambda w, h, r: rr(w, h, r, n)
    # the deck holds the battery; the neck rises from it to the head tube
    ys = [(-.285, .100, .050), (-.255, .150, .066), (-.21, .178, .072), (.28, .178, .072), (.325, .160, .066), (.36, .118, .052)]; b.loft([[V((x, y, .122+z)) for x, z in prof(w, h, .022)] for y, w, h in ys], DRK)
    b.loft([[V((x, y, z)) for x, y in rr(.152, .50, .035, n+1)] for y, z in ()] or [[V((x, .035+y, z)) for x, y in rr(.156, .50, .035, n+1)] for z in (.150, .1605)], BLK)
    if not low:
        for k in range(9): b.box(((k-4)*.0165, .035, .1612), (.007, .455, .0022), RUB, .001)   # the grip's ribs
        for s in (-1, 1): b.loft([[V((s*(.0885+e), y, .122+z)) for y, z in rr(.50*f, .026*f, .010, 3)] for e, f in ((-.002, 1), (.0025, 1), (.0035, .97))], VIO); b.text(NAME, (s*.0925, .03, .122), .026, Matrix(((0, 0, s), (s, 0, 0), (0, 1, 0))), CRM); b.box((s*.0895, -.232, .122), (.004, .030, .016), AMB, .001)
    neck = [(0, -.205, .125), (0, -.250, .130), (0, -.284, .155), (0, -.304, .205), (0, -.328, .270), (0, -.362, .335), on(.372)]; b.sweep(neck, [prof(w, h, .02) for w, h in ((.13, .060), (.112, .062), (.092, .062), (.078, .060), (.070, .060), (.062, .058), (.050, .050))], VIO)
    b.rod(on(.318), on(.432), .034, VIO, 24); low or [b.rod(on(z), on(z+.010), .037, DRK, 24) for z in (.312, .428)]
    for s in (-1, 1): b.sweep([(s*.046, .315, .120), (s*.048, .37, .118), (s*.046, .42, .126), (s*.045, .475, .135)], [prof(.020, h, .006) for h in (.046, .044, .040, .036)], DRK); b.rod((s*.034, REAR.y, REAR.z), (s*.060, REAR.y, REAR.z), .013, GRY, 6)
    arc = lambda c, r, a0, a1, k: [V((0, c.y+r*math.cos(math.radians(a)), c.z+r*math.sin(math.radians(a)))) for a in [a0+(a1-a0)*i/k for i in range(k+1)]]
    b.sweep(arc(REAR, .154, 176, 22, 4 if low else 16), [(-.036, -.010), (-.036, -.004), (-.026, .004), (.026, .004), (.036, -.004), (.036, -.010), (.028, -.003), (-.028, -.003)][::-1], DRK)
    b.box((0, .612, .207), (.050, .016, .026), RED, .004, Matrix.Rotation(-.35, 3, "X")); low or b.box((0, .619, .172), (.060, .004, .040), CRM, .001, Matrix.Rotation(-.12, 3, "X"))
    root = b.done()
    st = P("steer", Matrix.Translation(on(.375)) @ Matrix.Rotation(-RAKE, 4, "X"), root, low); up = Matrix.Rotation(-RAKE, 3, "X")
    st.rod(on(.300), on(1.105), .0215, DRK, 20)
    sl = [(.452, .046, .046), (.475, .066, .062), (.53, .070, .066), (.93, .062, .058), (.965, .046, .046)]; st.loft([[on(z)+up @ V((x, y, 0)) for x, y in prof(w, d, .022)] for z, w, d in sl], VIO)
    if not low:
        for s in (-1, 1): st.text(NAME, on(.735)+V((s*.0335, 0, 0)), .066, up @ Matrix(((0, 0, s), (0, s, 0), (-1, 0, 0))), CRM)
        st.text(NAME, on(.90)+up @ V((0, -.0325, 0)), .0185, up @ Matrix(((1, 0, 0), (0, 0, -1), (0, 1, 0))), CRM)
    # the fork, the guard and the light
    st.sweep([on(.296)+V((-.058, 0, 0)), on(.300), on(.296)+V((.058, 0, 0))], prof(.050, .030, .010), DRK, side=V((0, 1, 0)))
    for s in (-1, 1): st.sweep([on(.300)+V((s*.050, 0, 0)), on(.235)+V((s*.053, -.004, 0)), V((s*.050, -.455, .165)), V((s*.048, FRONT.y, FRONT.z-.012))], [prof(.018, d, .007) for d in (.044, .040, .036, .034)], DRK); st.rod((s*.034, FRONT.y, FRONT.z), (s*.062, FRONT.y, FRONT.z), .011, GRY, 6)
    st.sweep(arc(FRONT, .150, 12, 128, 3 if low else 12), [(-.034, -.010), (-.034, -.004), (-.024, .004), (.024, .004), (.034, -.004), (.034, -.010), (.026, -.003), (-.026, -.003)][::-1], DRK)
    st.box(on(1.030)+up @ V((0, -.034, 0)), (.052, .036, .044), DRK, .010, up); st.rod(on(1.030)+up @ V((0, -.050, 0)), on(1.030)+up @ V((0, -.056, 0)), .017, LMP, 18)
    # the bar, its grips and what is on it
    T = on(1.112); bar = [T+V((x, y, z)) for x, y, z in ((-.27, .040, .008), (-.20, .030, .008), (-.10, .006, .004), (0, 0, 0), (.10, .006, .004), (.20, .030, .008), (.27, .040, .008))]; k = 5 if low else 14; st.sweep(bar, [(.0135*math.cos(a), .0135*math.sin(a)) for a in [i*math.tau/k for i in range(k)]], DRK, side=V((0, 0, 1)))
    st.box(T+up @ V((0, .002, .006)), (.092, .070, .036), DRK, .012, up)
    for s in (-1, 1):
        g = bar[1 if s < 0 else 5]; e = bar[0 if s < 0 else 6]; d = (e-g).normalized(); st.rod(g-d*.045, e, .0175, RUB, 16)
        if low: continue
        [st.rod(g-d*.045+d*(.008+i*.0135), g-d*.045+d*(.012+i*.0135), .0186, BLK, 16) for i in range(8)]; st.rod(e, e+d*.012, .0175, AMB, 16, .013)
        h = g-d*.068; st.rod(h-d*.012, h+d*.012, .019, DRK, 14); st.sweep([h+V((0, -.016, -.004)), h+d*.022+V((0, -.044, -.008)), h+d*.075+V((0, -.052, -.010)), h+d*.115+V((0, -.046, -.011))], [prof(*q, .003) for q in ((.012, .010), (.012, .008), (.011, .007), (.013, .008))], GRY, side=V((0, 0, 1)))
        c = [h+V((0, -.018, -.006)), h-d*.05+V((0, -.050, -.030)), V((s*.030, T.y-.050, T.z-.085)), on(.985)+up @ V((s*.016, -.016, 0))]; q = [c[0]*(1-t)**3+c[1]*3*t*(1-t)**2+c[2]*3*t*t*(1-t)+c[3]*t**3 for t in [i/10 for i in range(11)]]; st.sweep(q, [(.0030*math.cos(a), .0030*math.sin(a)) for a in [i*math.tau/6 for i in range(6)]], BLK)
    if not low:
        st.box(T+up @ V((0, .010, .0245)), (.062, .044, .003), SCR, .004, up); st.text("18", T+up @ V((0, .010, .0265)), .024, up @ Matrix.Rotation(math.pi, 3, "Z"), CRM)
        # a code to scan, below the screen
        a, F = on(1.005)+up @ V((0, .026, 0)), up @ Matrix(((-1, 0, 0), (0, 0, 1), (0, 1, 0))); st.box(a, (.040, .040, .010), CRM, .003, F); G = "111010111 101001101 111011111 000110010 110101011 011011001 111001101 101110010 111010111".split()
        for i, row in enumerate(G):
            for j, z in enumerate(row):
                if z == "1": q = .0035; o = a+F @ V(((j-4)*q, (4-i)*q, .0052)); f = st.bm.faces.new([st.bm.verts.new(o+F @ V((x*q/2, y*q/2, 0))) for x, y in ((-1, -1), (1, -1), (1, 1), (-1, 1))]); f[st.L] = st.col(BLK)
        r = bar[2]; st.lathe(r+V((-.018, 0, 0)), [(-.010, .012), (-.010, .020), (.010, .020), (.010, .012)], DRK, 18); st.sweep([r+V((-.022, .016, -.006)), r+V((-.024, .030, -.018)), r+V((-.026, .036, -.030))], prof(.022, .006, .002), GRY)   # the thumb throttle, on the right as one rides (-X)
        l = bar[4]+V((-.02, 0, .014)); st.rod(l, l+V((0, 0, .014)), .017, ALU, 18, .009)
    steer = st.done(); wheel("wheel_front", FRONT, steer, False, low); wheel("wheel_rear", REAR, root, True, low)
    A = V((.045, -.03, .098)); k = P("stand", Matrix.Translation(A), root, low); k.rod(A-V((.016, 0, 0)), A+V((.016, 0, 0)), .011, GRY, 10); k.sweep([A+V((.012, 0, 0)), A+V((.028, -.008, -.045)), A+V((.052, -.018, -.092))], prof(.012, .012, .004), GRY); k.box(A+V((.054, -.019, -.0945)), (.034, .026, .007), BLK, .002); k.done(); return root
def tree(o): return [o]+o.children_recursive
def export(o, name):
    for q in S.objects: q.select_set(q in tree(o))
    bpy.context.view_layer.objects.active = o; bpy.ops.export_scene.gltf(filepath=f"{ROOT}/godot/assets/models/scooter/{name}.glb", use_selection=True, export_animations=False, export_vertex_color="ACTIVE")
    v = [q.matrix_world @ p.co for q in tree(o) for p in q.data.vertices]; print("MODEL", name, sum(len(p.vertices)-2 for q in tree(o) for p in q.data.polygons), "tris", [q.name for q in tree(o)], "size", [round(max(p[i] for p in v)-min(p[i] for p in v), 3) for i in range(3)], "lowest", round(min(p.z for p in v), 4))
def crowd(o, folder, name, keep=1.):
    """The city's riders' one, as tools/bicycles.py writes them for `bicycle.gdshader`: one mesh, a corner a point, the
    wheels marked to turn about their hubs and the stand up out of sight. `keep` is the part of the triangles left."""
    import numpy as np; sys.path.insert(0, HERE); from bicycles import WHEEL, write
    at, normal, colour, uv, pivot, faces, seen = [], [], [], [], [], [], {}
    for q in [q for q in tree(o) if q.name != "stand"]:
        if keep < 1: m = q.modifiers.new("fewer", "DECIMATE"); m.ratio = keep
        me = q.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh(); me.calc_loop_triangles(); M = q.matrix_world; N = M.to_3x3(); tint = me.color_attributes["Color"].data; w = q.name.startswith("wheel"); hub = M.translation if w else V()
        for t in me.loop_triangles:
            f = []
            for l in t.loops:
                p, n, c = M @ me.vertices[me.loops[l].vertex_index].co, (N @ V(me.corner_normals[l].vector)).normalized(), tint[l].color; row = (p.x, p.z, -p.y, n.x, n.z, -n.y, *c[:3], WHEEL if w else 0., -hub.y if w else 0., hub.z if w else 0.); key = tuple(round(x, 4) for x in row)
                if key not in seen: seen[key] = len(at); at.append(row[:3]); normal.append(row[3:6]); colour.append(row[6:10]); uv.append((0., .5)); pivot.append(row[10:])
                f.append(seen[key])
            if len(set(f)) == 3: faces.append(f)
    write(folder, name, {k: np.array(v, "f4") for k, v in dict(at=at, normal=normal, colour=colour, uv=uv, pivot=pivot).items()} | {"faces": np.array(faces, "u2")}); print("CROWD", name, len(at), "points", len(faces), "triangles")
if __name__ == "__main__":
    for q in list(S.objects): bpy.data.objects.remove(q)
    if "crowd" in sys.argv:   # -- crowd FOLDER
        for name, keep in (("scooter_near", 1.), ("scooter_far", .22)): crowd(scooter(low=True), sys.argv[-1], name, keep)
    else: export(scooter(), "skuut")
