# SPDX-License-Identifier: GPL-3.0-or-later
"""What the driver's trousers and sleeves touch: the black faces they cut, by place."""
import bpy
from mathutils.bvhtree import BVHTree


def tree(o, wanted):
    names = [m.name for m in o.data.materials]
    faces = [p for p in o.data.polygons if names[p.material_index] in wanted and p.center.x > 0]
    points = [v.co for v in o.data.vertices]
    return BVHTree.FromPolygons(points, [tuple(p.vertices) for p in faces]), faces


soft, inside = bpy.data.objects["cab_soft"], bpy.data.objects["cab_inside"]
black, faces = tree(inside, {"trim_black"})
for cloth in ("cloth_navy", "cloth_shirt"):
    hit = {j for _, j in tree(soft, {cloth})[0].overlap(black)}
    for j in sorted(hit, key=lambda j: faces[j].center.x)[::4]:
        print("AT", cloth, [round(c, 3) for c in faces[j].center])
