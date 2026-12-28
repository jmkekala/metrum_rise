# SPDX-License-Identifier: GPL-3.0-or-later
# ---------- last steps of sweeper.py: the work paint's picture, the middle, what nobody can see, totals
import numpy as np
from mathutils.bvhtree import BVHTree
src = open(H+"/grime.py").read(); REG = eval(src[src.index("REG = ")+6:src.index("\n", src.index("REG = "))])
for nm, n in (("Base Color", "work_albedo"), ("Roughness", "work_orm")):
    nd, l = orange.node_tree.nodes, orange.node_tree.links; t = nd.new("ShaderNodeTexImage"); t.image = bpy.data.images.load(H+"/%s.png" % n)
    if nm == "Roughness": t.image.colorspace_settings.name = "Non-Color"; q = nd.new("ShaderNodeSeparateColor"); l.new(t.outputs[0], q.inputs[0]); l.new(q.outputs[1], nd["Principled BSDF"].inputs[nm]); l.new(q.outputs[2], nd["Principled BSDF"].inputs["Metallic"])
    else: l.new(t.outputs[0], nd["Principled BSDF"].inputs[nm])
bpy.context.view_layer.update()
for o in OBJ:                                                          # baked normals, so trimming cannot change them
    dg = bpy.context.evaluated_depsgraph_get(); me = bpy.data.meshes.new_from_object(o.evaluated_get(dg)); o.modifiers.clear(); o.data = me
def where(c, n):
    k = max(range(3), key=lambda i: abs(n[i])); r = REG[("side", "back", "top")[k]]; a, b = ((c.y, c.z), (c.x, c.z), (c.x, c.y))[k]
    return (r[0]+min(max((a-r[4])*r[6], 1), r[2]-1))/1024, 1-(r[1]+min(max(r[3]-(b-r[5])*r[7], 1), r[3]-1))/1024
for o in OBJ:
    if orange.name not in [m.name for m in o.data.materials]: continue
    k = [m.name for m in o.data.materials].index(orange.name); uv = o.data.uv_layers.new(name="UVMap")
    for p in o.data.polygons:
        if p.material_index == k:
            for i in p.loop_indices: uv.data[i].uv = where(o.data.vertices[o.data.loops[i].vertex_index].co, p.normal)
tri = lambda: {o.name: sum(len(p.vertices)-2 for p in o.data.polygons) for o in OBJ}
print("TRIS before trimming", sum(tri().values()))
# A face that no eye above the ground can see goes. Glass, wheels and brush gear hide nothing: they are clear or move.
MOVES = ("wheel_", "brush_")
P0, F0 = [], []
for o in OBJ:
    if o.name.startswith(MOVES) and o.name != "brush_beam": continue
    b = len(P0); P0 += [v.co.copy() for v in o.data.vertices]
    F0 += [[b+i for i in p.vertices] for p in o.data.polygons if not o.data.materials[p.material_index].name.startswith("glass")]
tree = BVHTree.FromPolygons(P0, F0); eyes = []
for k in range(150):                                                   # an even spread over the sky, down to a little under the horizon
    z = -.10+1.09*(k+.5)/150; a = k*2.399963; eyes.append(V((math.sqrt(1-z*z)*math.cos(a), math.sqrt(1-z*z)*math.sin(a), z)))
if "--whole" not in sys.argv:
    for o in OBJ:
        if o.name.startswith(MOVES) and o.name != "brush_beam": continue
        me = o.data; cn = [c.vector.copy() for c in me.corner_normals]; gone = []
        for p in me.polygons:
            vs = [me.vertices[i].co for i in p.vertices]; c = p.center; n = p.normal; seen = False; pts = [c]
            for a, b in zip(vs, vs[1:]+vs[:1]):                        # points no more than 3 cm apart, close to the edges too
                k = min(14, max(2, math.ceil(max((a-c).length, (b-c).length, (a-b).length)/.03)))
                pts += [c+(a-c)*(i/k*.97)+(b-c)*(j/k*.97) for i in range(k+1) for j in range(k+1-i) if i+j]
            es = [e for e in eyes if e.dot(n) > .02]
            for q in pts:
                q = q+n*4e-4
                if any(tree.ray_cast(q, e)[0] is None for e in es): seen = True; break
            if me.materials[p.material_index].name in ("seal", "dark_inside"): seen = seen or p.area > 1e-6 and abs(p.normal.x) > .5
            if not seen: gone.append(p.index)
        if not gone: continue
        bm = bmesh.new(); bm.from_mesh(me); ly = bm.loops.layers.float_vector.new("keep_n"); bm.faces.ensure_lookup_table()
        i = 0
        for f, p in zip(bm.faces, me.polygons):
            for l, li in zip(f.loops, p.loop_indices): l[ly] = cn[li]
        bmesh.ops.delete(bm, geom=[bm.faces[i] for i in gone], context="FACES"); bm.to_mesh(me); bm.free()
        a = me.attributes["keep_n"].data; me.normals_split_custom_set([a[i].vector.normalized() for i in range(len(me.loops))]); me.attributes.remove(me.attributes["keep_n"])
bd = lambda f, i: f(v.co[i] for o in OBJ for v in o.data.vertices)
DY = -(bd(min, 1)+bd(max, 1))/2; print("SHIFT", round(DY, 4))
for o in OBJ: o.data.transform(Matrix.Translation((0, DY, 0)))
print("TRIS", sum(tri().values()), tri()); print("BOUNDS", [[round(bd(f, i), 3) for i in range(3)] for f in (min, max)])
bpy.context.scene["shift_y"] = DY; bpy.ops.wm.save_as_mainfile(filepath=H+"/sweeper_closeup.blend", compress=True)
