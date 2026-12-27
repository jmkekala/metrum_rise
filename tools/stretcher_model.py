# SPDX-License-Identifier: GPL-3.0-or-later
"""Builds the medics' wheeled stretcher (docs/vehicles.md "The stretcher").

    blender -b --factory-startup -P tools/stretcher_model.py -- OUT.glb [STILL.png]

Metres, its head to -y here (+z in the game), wheels on z = 0. Three objects: `stretcher`, its
`legs`, which fold up to the bed when it is loaded, and `blanket`, which is shown only over someone
who lies on it.
"""
import math
import sys

import bpy
from mathutils import Matrix, Vector

LONG, WIDE, TOP = 1.92, 0.54, 0.74
args = sys.argv[sys.argv.index("--") + 1:]
bpy.ops.wm.read_factory_settings(use_empty=True)
PAINTS = {}


def paint(name, srgb, rough, metal=0.0):
    if name not in PAINTS:
        material = bpy.data.materials.new(name)
        material.use_nodes = True
        shader = material.node_tree.nodes["Principled BSDF"]
        linear = [((c / 255 + 0.055) / 1.055) ** 2.4 if c > 10 else c / 255 / 12.92 for c in srgb]
        shader.inputs["Base Color"].default_value = (*linear, 1)
        shader.inputs["Roughness"].default_value = rough
        shader.inputs["Metallic"].default_value = metal
        PAINTS[name] = material
    return PAINTS[name]


FRAME = ("frame", (222, 176, 26), 0.42)
STEEL = ("steel", (168, 172, 176), 0.36, 0.6)
PAD = ("pad", (30, 34, 42), 0.62)
RUBBER = ("rubber", (38, 38, 39), 0.85)
STRAP = ("strap", (176, 38, 30), 0.7)
SHEET = ("sheet", (206, 214, 216), 0.9)
WOOL = ("wool", (58, 104, 128), 0.95)
parts = []


def finish(thing, colour, smooth=True):
    thing.data.materials.append(paint(*colour))
    for face in thing.data.polygons:
        face.use_smooth = smooth
    parts.append(thing)
    return thing


def tube(points, radius, colour, bend=0.06, sides=8):
    curve = bpy.data.curves.new("tube", "CURVE")
    curve.dimensions = "3D"
    curve.bevel_depth = radius
    curve.bevel_resolution = max(sides // 4 - 1, 0)
    curve.use_fill_caps = True
    line = curve.splines.new("POLY")
    points = [Vector(p) for p in points]
    out = [points[0]]
    for before, at, after in zip(points, points[1:], points[2:]):
        a, b = (before - at), (after - at)
        r = min(bend, a.length * 0.45, b.length * 0.45)
        a, b = at + a.normalized() * r, at + b.normalized() * r
        out += [a.lerp(at, t).lerp(at.lerp(b, t), t) for t in (0, 0.25, 0.5, 0.75, 1)]
    out.append(points[-1])
    line.points.add(len(out) - 1)
    for slot, p in zip(line.points, out):
        slot.co = (*p, 1)
    thing = bpy.data.objects.new("tube", curve)
    bpy.context.collection.objects.link(thing)
    bpy.context.view_layer.objects.active = thing
    bpy.ops.object.select_all(action="DESELECT")
    thing.select_set(True)
    bpy.ops.object.convert(target="MESH")
    return finish(bpy.context.active_object, colour)


def box(at, size, colour, round_m=0.02, turn=0.0, segments=2):
    bpy.ops.mesh.primitive_cube_add(size=1, location=at)
    thing = bpy.context.active_object
    thing.scale = size
    bpy.ops.object.transform_apply(location=False, scale=True)
    soft = thing.modifiers.new("soft", "BEVEL")
    soft.width, soft.segments = round_m, segments
    bpy.ops.object.modifier_apply(modifier="soft")
    thing.rotation_euler = (turn, 0, 0)
    return finish(thing, colour)


def wheel(at, radius, wide):
    for r, w, colour in ((radius, wide, RUBBER), (radius * 0.62, wide * 1.12, STEEL)):
        bpy.ops.mesh.primitive_cylinder_add(vertices=20, radius=r, depth=w, location=at,
            rotation=(0, math.pi / 2, 0))
        thing = bpy.context.active_object
        soft = thing.modifiers.new("soft", "BEVEL")
        soft.width, soft.segments, soft.limit_method = 0.008, 2, "ANGLE"
        bpy.ops.object.modifier_apply(modifier="soft")
        finish(thing, colour)


half, side = LONG / 2, WIDE / 2
# The bed's frame, one loop, and its push bars at both ends.
rim = TOP - 0.07
for s in (-1, 1):
    tube([(0, -half, rim), (s * side, -half, rim), (s * side, half, rim), (0, half, rim)], 0.017, FRAME)
    for end in (-1, 1):
        tube([(s * side * 0.8, end * half, rim), (s * side * 0.8, end * (half + 0.16), rim + 0.13),
            (0, end * (half + 0.18), rim + 0.15)], 0.014, STEEL)
bed, parts = parts, []
# The crossed legs with their lower rails, and the wheels in forks.
for s in (-1, 1):
    x = s * side * 0.86
    tube([(x, -half + 0.22, rim), (x * 0.94, half - 0.3, 0.2)], 0.016, FRAME)
    tube([(x * 0.9, half - 0.22, rim), (x * 0.84, -half + 0.3, 0.2)], 0.016, FRAME)
    tube([(x, -half + 0.2, 0.2), (x, half - 0.2, 0.2)], 0.015, STEEL)
    for end in (-1, 1):
        y = end * (half - 0.24)
        tube([(x, y, 0.2), (x, y + end * 0.02, 0.1)], 0.014, STEEL)
        wheel((x, y + end * 0.02, 0.1), 0.1, 0.042)
for y in (-half + 0.3, 0.0, half - 0.3):
    tube([(-side * 0.86, y, 0.2), (side * 0.86, y, 0.2)], 0.012, STEEL)
legs, parts = parts, bed
# The mattress in three pads under a sheet, a pillow, the side rails.
box((0, 0.36, TOP - 0.02), (WIDE - 0.05, 1.1, 0.07), PAD, 0.025)
box((0, -0.57, TOP - 0.02), (WIDE - 0.05, 0.72, 0.07), PAD, 0.025)
box((0, 0.02, TOP + 0.017), (WIDE - 0.12, 1.74, 0.014), SHEET, 0.006)
box((0, -0.76, TOP + 0.05), (WIDE - 0.18, 0.28, 0.07), SHEET, 0.03, segments=3)
for s in (-1, 1):
    x = s * (side + 0.012)
    tube([(x, -0.42, rim), (x, -0.36, rim + 0.2), (x, 0.36, rim + 0.2), (x, 0.42, rim)], 0.011, STEEL)
    for y in (-0.14, 0.14):
        tube([(x, y, rim), (x, y, rim + 0.2)], 0.008, STEEL)
bed, parts = parts, legs
# The red bag on the lower rails.
box((0, 0.1, 0.31), (0.32, 0.46, 0.2), STRAP, 0.04, segments=3)
box((0, 0.1, 0.38), (0.325, 0.05, 0.075), SHEET, 0.01)


def join(name):
    bpy.ops.object.select_all(action="DESELECT")
    for part in parts:
        part.select_set(True)
    bpy.context.view_layer.objects.active = parts[0]
    bpy.ops.object.join()
    thing = bpy.context.active_object
    thing.name = thing.data.name = name
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    parts.clear()
    return thing


legs = join("legs")
parts = bed
stretcher = join("stretcher")
# The blanket: over the feet, the legs and the chest, hanging down the sides, two straps across it.
OVER = [(-0.42, 0.21), (-0.2, 0.24), (0.1, 0.215), (0.45, 0.16), (0.72, 0.17), (0.84, 0.24), (0.93, 0.13), (0.95, 0.03)]


def over(y):
    for (a, h), (b, k) in zip(OVER, OVER[1:]):
        if y <= b:
            t = (y - a) / (b - a)
            t = t * t * (3 - 2 * t)
            return h + (k - h) * t
    return OVER[-1][1]


def sheet(ys, wide, lift, colour):
    across = 18
    vertices, faces = [], []
    for y in ys:
        for i in range(across + 1):
            u = i / across * 2 - 1
            angle = u * math.pi / 2
            x = math.sin(angle) ** 1 * wide
            z = over(y) * max(math.cos(angle), 0.0) ** 0.62
            fold = 0.006 * math.sin(y * 31 + u * 5) + 0.004 * math.sin(u * 17 - y * 12)
            vertices.append((x, y, TOP + 0.01 - 0.07 * abs(u) ** 6 + z + fold * (lift == 0) + lift))
    for j in range(len(ys) - 1):
        for i in range(across):
            a = j * (across + 1) + i
            faces.append((a, a + 1, a + across + 2, a + across + 1))
    mesh = bpy.data.meshes.new("sheet")
    mesh.from_pydata(vertices, [], faces)
    thing = bpy.data.objects.new("sheet", mesh)
    bpy.context.collection.objects.link(thing)
    finish(thing, colour)
    thing.data.materials[0].use_backface_culling = False


sheet([-0.42 + 1.37 * i / 30 for i in range(31)], side - 0.005, 0.0, WOOL)
sheet([-0.44, -0.4, -0.34, -0.3], side - 0.002, 0.008, SHEET)
for y in (-0.12, 0.42):
    sheet([y - 0.025, y + 0.025], side + 0.006, 0.012, STRAP)
blanket = join("blanket")
print("TRIANGLES", [(o.name, sum(len(f.vertices) - 2 for f in o.data.polygons)) for o in (stretcher, legs, blanket)])
bpy.ops.export_scene.gltf(filepath=args[0], export_format="GLB", export_yup=True, export_apply=True,
    export_animations=False, export_cameras=False, export_lights=False)
if len(args) > 1:
    scene = bpy.context.scene
    scene.world = bpy.data.worlds.new("w")
    scene.world.use_nodes = True
    scene.world.node_tree.nodes["Background"].inputs[0].default_value = (0.6, 0.7, 0.85, 1)
    sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN"))
    sun.data.energy, sun.rotation_euler = 3.0, (0.7, 0.3, 0.4)
    camera = bpy.data.objects.new("c", bpy.data.cameras.new("c"))
    camera.location = (2.3, -2.2, 1.7)
    camera.rotation_euler = (Vector((0, 0, 0.45)) - camera.location).to_track_quat("-Z", "Y").to_euler()
    for thing in (sun, camera):
        bpy.context.collection.objects.link(thing)
    scene.camera = camera
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 24
    scene.render.resolution_x, scene.render.resolution_y = 900, 600
    scene.render.filepath = args[1]
    bpy.ops.render.render(write_still=True)
