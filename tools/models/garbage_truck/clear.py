# SPDX-License-Identifier: GPL-3.0-or-later
"""Does a bin turn on the lift without touching the truck? Blender -b garbage_truck.blend -P clear.py"""
import bpy, os, math, bmesh
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree
HERE = os.path.dirname(os.path.abspath(__file__))
with bpy.data.libraries.load(HERE + "/../bins/bins.blend") as (s, d): d.objects = [n for n in s.objects if "green" in n]
for o in d.objects: bpy.context.scene.collection.objects.link(o)
bpy.context.view_layer.update()
dg = bpy.context.evaluated_depsgraph_get()
def tree(o, M):
    me = o.evaluated_get(dg).data; me.calc_loop_triangles()
    return BVHTree.FromPolygons([M @ v.co for v in me.vertices], [t.vertices[:] for t in me.loop_triangles])
still = {n: tree(bpy.data.objects[n], bpy.data.objects[n].matrix_world) for n in ("tailgate", "packer_slide", "packer_blade")}
p = Vector((0, 3.80, 1.38))
for name, at, hinge in (("bin_240_green", (.45, 4.312, .077), (0, .374, 1.0)), ("bin_660_green", (0, 4.358, 0), (0, .385, 1.105))):
    for a in range(0, 141, 6):
        M = Matrix.Translation(p) @ Matrix.Rotation(math.radians(a), 4, "X") @ Matrix.Translation(-p) @ Matrix.Translation(at)
        hit = []
        for part, lid in (("body", 0), ("lid", 0 if a < 90 else (a - 90) * 118 / 42)):
            h = Matrix.Translation(hinge) @ Matrix.Rotation(math.radians(-lid if part == "lid" else 0), 4, "X") @ Matrix.Translation(-Vector(hinge))
            t = tree(d.objects[[o.name for o in d.objects].index(name + "_" + part)], M @ h)
            hit += [part + ">" + n for n, s in still.items() if t.overlap(s)]
        if hit: print("HIT", name, a, hit)
    print("DONE", name)

for name, at, hinge in (("bin_240_green", (.45, 4.312, .077), (0, .374, 1.0)), ("bin_660_green", (0, 4.358, 0), (0, .385, 1.105))):
    o = [q for q in d.objects if q.name == name + "_lid"][0]
    row = []
    for a in range(90, 145, 6):
        M = Matrix.Translation(p) @ Matrix.Rotation(math.radians(a), 4, "X") @ Matrix.Translation(-p) @ Matrix.Translation(at)
        best = 0
        for lid in range(0, 121, 5):
            t = tree(o, M @ Matrix.Translation(hinge) @ Matrix.Rotation(math.radians(-lid), 4, "X") @ Matrix.Translation(-Vector(hinge)))
            if any(t.overlap(s) for s in still.values()): break
            best = lid
        row.append((a, best))
    print("LIDMAX", name, row)
