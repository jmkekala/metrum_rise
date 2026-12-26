# SPDX-License-Identifier: GPL-3.0-or-later
"""The coffin: 2.02 x .66 x .52 m, white with pale wood mouldings, a bar along each side and a grip across each end for two bearers.
Its foot goes ahead of the car's way (-Y), origin on its underside at the middle. Two nodes: coffin (near) and coffin_low.
    Blender -b --factory-startup -P coffin.py"""
import sys, os; H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, H); sys.dont_write_bytecode = True
exec(compile(open(H+"/kit.py").read(), "kit.py", "exec"))
white = mat("body_white", (226, 224, 216), .38, **K); birch = mat("body_birch", (172, 134, 92), .5, **K); steel = mat("steel_grip", (168, 166, 160), .3, .7, **K); foot = mat("trim_black_foot", (30, 28, 27), .8, **K)
# plan half-widths along the length: widest at the shoulders, a third from the head (+Y)
PLAN = [(-1.0, .235), (-.55, .272), (0, .308), (.42, .325), (.70, .312), (1.0, .262)]
def ring(z, k, e=0.0, r=.03):
    """The outline at height z, scaled k across and shortened e at the ends, its corners cut."""
    p = [(w*k, y*(1-e)) for y, w in PLAN]; a, b = p[0], p[-1]
    p = [(a[0]-r, a[1]), (a[0], a[1]+r)]+p[1:-1]+[(b[0], b[1]-r), (b[0]-r, b[1])]
    return [Vec((x, y, z)) for x, y in p]+[Vec((-x, y, z)) for x, y in reversed(p)]
def body(M, low):
    rows = [(0, .90, .012, birch), (.045, .90, .012, birch), (.055, .875, .016, white), (.285, .965, .003, white), (.292, 1.0, -.006, birch), (.322, 1.0, -.006, birch), (.330, .965, .004, white), (.375, .945, .010, white), (.468, .60, .085, white), (.485, .56, .095, birch), (.500, .54, .100, birch), (.506, .50, .108, white), (.516, .0, .108, white)]
    if low: rows = [rows[i] for i in (0, 2, 3, 4, 6, 8, 12)]
    R = [ring(z, max(k, .02), e, .03 if k else .001) for z, k, e, _ in rows]
    M.face(R[0][::-1], foot)
    for A, B, (_, _, _, m) in zip(R, R[1:], rows):
        for i in range(len(A)): n = (i+1) % len(A); M.face([A[i], A[n], B[n], B[i]], m)
    M.face(R[-1], white)
def grips(M, low):
    n = 5 if low else 10; hw = lambda y: float(np.interp(y, *zip(*PLAN)))*.945
    for sg in (1, -1):
        ys = (-.72, .72); tubes(M, [(sg*(hw(y)+.036), y, .205) for y in np.linspace(*ys, 4 if low else 9)], [.0125]*(4 if low else 9), steel, n)
        if not low:
            for y in (-.60, -.2, .2, .60):
                tubes(M, [(sg*(hw(y)-.012), y, .205), (sg*(hw(y)+.036), y, .205)], [.009, .009], steel, 8); lathe(M, [(-.004, .030, steel), (.005, .027, steel), (.009, 0, steel)], (sg*(hw(y)-.004), y, .205), (sg, 0, -.25), 14)
            for y in ys: egg(M, (sg*(hw(y)+.036), y, .205), .017, .020, .017, birch, 10, rows=5)
        # the end's grip: two arms and a wooden bar between them, reached from behind and with the arms back
        for x in (.165, -.165): tubes(M, [(x, sg*.965, .255), (x, sg*1.075, .262), (x, sg*1.115, .270)], [.012, .012, .012], steel, n)
        tubes(M, [(-.225, sg*1.115, .270), (.225, sg*1.115, .270)], [.0155, .0155], birch, n)
for nm, low in (("coffin", False), ("coffin_low", True)): M = Kit(nm); body(M, low); grips(M, low); M.done(angle=28, recalc=True)
print("TRIS", {o.name: sum(len(p.vertices)-2 for p in o.data.polygons) for o in OBJ}); os.makedirs(H+"/glb", exist_ok=True)
def export(name, obs):
    for o in bpy.data.objects: o.select_set(o in obs)
    bpy.ops.export_scene.gltf(filepath=H+"/glb/%s.glb" % name, export_format="GLB", use_selection=True, export_yup=True, export_vertex_color="NONE", export_lights=False, export_cameras=False)
for o in OBJ: export(o.name, [o])
OBJ[1].location.x = 1.4; OBJ[1].hide_render = False
g = Mesh("ground"); g.face([(-80,-80,0),(80,-80,0),(80,80,0),(-80,80,0)], mat("asphalt", (92,93,95), .9)); g.build(); setup(1100, 700, 24, sun=(math.radians(48), 0, math.radians(120))); shot(H+"/look/coffin.jpg", (2.9, 2.6, 1.7), (.45, 0, .2), 48)
