# SPDX-License-Identifier: GPL-3.0-or-later
# TRIM: drops the faces nobody can see (run by finish.py, after baking)
# A face stays when a ray from any point on it reaches the open air. Glass
# hides nothing; the cab's roof and large floors stay, for their shade.
# Wheels turn, so each is judged alone and hides nothing else.
from mathutils.bvhtree import BVHTree

EYES = []
for k in range(180):                 # an even spread, down to under the horizon
    z = -.80 + 1.79 * (k + .5) / 180
    a = k * 2.399963
    r = math.sqrt(1 - z * z)
    EYES.append(V((r * math.cos(a), r * math.sin(a), z)))
AROUND = []
for k in range(180):
    z = -1 + 2 * (k + .5) / 180
    a = k * 2.399963
    r = math.sqrt(1 - z * z)
    AROUND.append(V((r * math.cos(a), r * math.sin(a), z)))


def tree_of(objects):
    points, faces = [], []
    for o in objects:
        base = len(points)
        points += [v.co.copy() for v in o.data.vertices]
        names = [m.name for m in o.data.materials]
        faces += [[base + i for i in p.vertices] for p in o.data.polygons
                  if not names[p.material_index].startswith("glass")]
    return BVHTree.FromPolygons(points, faces)


def samples(me, p):
    """Points on a face, close to its edges too. Rubber and the dark backing
    are often seen through a slit, so theirs lie closer together."""
    narrow = me.materials[p.material_index].name.startswith("seal")
    gap, most = (.008, 30) if narrow else (.04, 12)
    vs = [me.vertices[i].co for i in p.vertices]
    c = p.center
    yield c
    for a, b in zip(vs, vs[1:] + vs[:1]):
        longest = max((a - c).length, (b - c).length, (a - b).length)
        k = min(most, max(2, math.ceil(longest / gap)))
        for i in range(k + 1):
            for j in range(k + 1 - i):
                if i + j:
                    yield c + (a - c) * (i / k * .97) + (b - c) * (j / k * .97)


def above_ground(q, e):
    """Whether the ray leaves the truck's outline at an eye's height."""
    if e.z >= 0:
        return True
    out = min((1.7 * math.copysign(1, e.x) - q.x) / (e.x or 1e-9),
              (4.4 * math.copysign(1, e.y) - q.y) / (e.y or 1e-9))
    return q.z + e.z * out > .35


def seen(me, p, tree, eyes, ground):
    n = p.normal
    ways = [e for e in eyes if e.dot(n) > .02]
    for q in samples(me, p):
        q = q + n * 4e-4
        for e in ways:
            if ((not ground or above_ground(q, e))
                    and tree.ray_cast(q, e)[0] is None):
                return True
    return False


def drop(o, gone):
    """Deletes faces and keeps every remaining corner's normal."""
    me = o.data
    normals = [c.vector.copy() for c in me.corner_normals]
    bm = bmesh.new()
    bm.from_mesh(me)
    layer = bm.loops.layers.float_vector.new("keep_n")
    bm.faces.ensure_lookup_table()
    for f, p in zip(bm.faces, me.polygons):
        for loop, i in zip(f.loops, p.loop_indices):
            loop[layer] = normals[i]
    bmesh.ops.delete(bm, geom=[bm.faces[i] for i in gone], context="FACES")
    bm.to_mesh(me)
    bm.free()
    kept = [d.vector.normalized() for d in me.attributes["keep_n"].data]
    me.normals_split_custom_set(kept)
    me.attributes.remove(me.attributes["keep_n"])


meshes = [o for o in bpy.data.objects if o.type == "MESH"]
fixed = [o for o in meshes if not o.name.startswith("wheel_")]
# What opens hides nothing either: the shutter before the hold, the passenger's door before the cab.
opens = lambda o: o.name in ("lifter", "packer_slide", "packer_blade") or (o.name.startswith("cab_door") and o.name.endswith("right"))
whole_tree = tree_of([o for o in fixed if not opens(o)])
for o in meshes:
    if o.name.startswith("backing"):
        continue
    turning = o not in fixed
    tree = tree_of([o]) if turning else whole_tree
    eyes = AROUND if turning else EYES
    gone = [p.index for p in o.data.polygons
            if not (o.name == "cab" and p.normal.z > .3)
            and not (p.normal.z > .9 and p.area > .02)
            and not seen(o.data, p, tree, eyes, not turning)]
    if gone:
        drop(o, gone)
