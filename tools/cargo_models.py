# SPDX-License-Identifier: GPL-3.0-or-later
"""Builds what goods are loaded with (docs/vehicles.md "Loading goods"): a roll cage with cartons, and
a lorry's tail lift with one of its arms.

    blender -b --factory-startup -P tools/cargo_models.py -- OUT.glb [STILL.png]

Metres. The cage stands on z = 0 round the origin and is pushed towards +y here (-z in the game). The
lift's plate reaches from y = 0 backwards to -y, its top on z = 0. The arm is 1 m long towards -y.
"""
import math
import sys

import bpy
from mathutils import Vector

args = sys.argv[sys.argv.index("--") + 1:]
bpy.ops.wm.read_factory_settings(use_empty=True)
PAINTS = {}
STEEL = ("cage_steel", (176, 180, 184), 0.38, 0.7)
PLATE = ("lift_plate", (142, 146, 150), 0.5, 0.6)
DARK = ("lift_dark", (52, 54, 57), 0.6, 0.3)
YELLOW = ("lift_yellow", (232, 178, 28), 0.5, 0.0)
RUBBER = ("cage_rubber", (40, 40, 42), 0.85, 0.0)
CARTONS = [("carton_%d" % i, c, 0.88, 0.0) for i, c in enumerate([(178, 136, 92), (190, 150, 106), (164, 122, 80)])]
TAPE = ("carton_tape", (206, 178, 136), 0.55, 0.0)
LABEL = ("carton_label", (226, 226, 220), 0.7, 0.0)
CRATE = ("crate_blue", (44, 84, 138), 0.55, 0.0)
parts = []


def paint(name, srgb, rough, metal):
    if name not in PAINTS:
        material = bpy.data.materials.new(name)
        material.use_nodes = True
        shader = material.node_tree.nodes["Principled BSDF"]
        linear = [((c / 255 + 0.055) / 1.055) ** 2.4 for c in srgb]
        shader.inputs["Base Color"].default_value = (*linear, 1)
        shader.inputs["Roughness"].default_value = rough
        shader.inputs["Metallic"].default_value = metal
        PAINTS[name] = material
    return PAINTS[name]


def box(low, high, colour, round_m=0.0):
    low, high = Vector(low), Vector(high)
    bpy.ops.mesh.primitive_cube_add(size=1, location=(low + high) / 2)
    thing = bpy.context.active_object
    thing.scale = high - low
    bpy.ops.object.transform_apply(location=False, scale=True)
    if round_m:
        soft = thing.modifiers.new("soft", "BEVEL")
        soft.width, soft.segments = round_m, 2
        bpy.ops.object.modifier_apply(modifier="soft")
    thing.data.materials.append(paint(*colour))
    parts.append(thing)


def rod(start, end, radius, colour, sides=8):
    start, end = Vector(start), Vector(end)
    bpy.ops.mesh.primitive_cylinder_add(vertices=sides, radius=radius, depth=(end - start).length, location=(start + end) / 2)
    thing = bpy.context.active_object
    thing.rotation_euler = (end - start).to_track_quat("Z", "Y").to_euler()
    bpy.ops.object.shade_smooth_by_angle(angle=0.9)
    thing.data.materials.append(paint(*colour))
    parts.append(thing)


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


def carton(x, y, z, size, colour):
    w, d, h = size
    box((x - w / 2, y - d / 2, z), (x + w / 2, y + d / 2, z + h), CARTONS[colour], 0.006)
    # The tape over the lid and down both ends, a label on the back.
    box((x - 0.025, y - d / 2 - 0.001, z + h * 0.72), (x + 0.025, y + d / 2 + 0.001, z + h + 0.001), TAPE)
    box((x + w * 0.16, y - d / 2 - 0.002, z + h * 0.3), (x + w * 0.38, y - d / 2 + 0.002, z + h * 0.62), LABEL)


HALF_X, HALF_Y, TOP, BED = 0.36, 0.40, 1.66, 0.17
for x in (-1, 1):
    for y in (-1, 1):
        cx, cy = x * (HALF_X - 0.05), y * (HALF_Y - 0.07)
        rod((cx - 0.016, cy, 0.055), (cx + 0.016, cy, 0.055), 0.055, RUBBER, 18)
        box((cx - 0.026, cy - 0.02, 0.05), (cx - 0.019, cy + 0.02, BED - 0.02), STEEL)
        box((cx + 0.019, cy - 0.02, 0.05), (cx + 0.026, cy + 0.02, BED - 0.02), STEEL)
        rod((x * HALF_X, y * HALF_Y, BED - 0.02), (x * HALF_X, y * HALF_Y, TOP), 0.014, STEEL, 10)
box((-HALF_X, -HALF_Y, BED - 0.03), (HALF_X, HALF_Y, BED), STEEL, 0.006)
for x in (-1, 1):
    for z in (BED + 0.28, BED + 0.62, BED + 0.96, TOP):
        rod((x * HALF_X, -HALF_Y, z), (x * HALF_X, HALF_Y, z), 0.011 if z == TOP else 0.007, STEEL, 6)
    for i in range(1, 6):
        y = -HALF_Y + 2 * HALF_Y * i / 6
        rod((x * HALF_X, y, BED), (x * HALF_X, y, TOP), 0.005, STEEL, 6)
for z in (BED + 0.28, BED + 0.62, BED + 0.96, TOP):
    rod((-HALF_X, HALF_Y, z), (HALF_X, HALF_Y, z), 0.011 if z == TOP else 0.007, STEEL, 6)
# The bar that is pushed, and a strap across the open side.
rod((-HALF_X, -HALF_Y, 1.08), (HALF_X, -HALF_Y, 1.08), 0.013, STEEL, 10)
carton(-0.165, -0.17, BED, (0.31, 0.40, 0.34), 0)
carton(0.165, -0.19, BED, (0.31, 0.36, 0.30), 1)
carton(0.0, 0.20, BED, (0.62, 0.32, 0.36), 2)
carton(-0.10, -0.15, BED + 0.345, (0.44, 0.42, 0.28), 1)
carton(0.23, -0.17, BED + 0.305, (0.19, 0.30, 0.24), 0)
carton(0.02, 0.20, BED + 0.365, (0.56, 0.32, 0.30), 0)
carton(-0.16, 0.02, BED + 0.67, (0.32, 0.44, 0.26), 2)
box((0.03, -0.20, BED + 0.67), (0.33, 0.22, BED + 0.84), CRATE, 0.01)
carton(0.17, 0.02, BED + 0.845, (0.27, 0.36, 0.2), 1)
cage = join("roll_cage")

WIDE, LONG = 1.08, 1.66
box((-WIDE, -LONG + 0.22, -0.045), (WIDE, 0.0, 0.0), PLATE, 0.004)
# The end comes down to a ramp.
bpy.ops.mesh.primitive_cube_add(size=1, location=(0, -LONG + 0.11, -0.0225))
ramp = bpy.context.active_object
ramp.scale = (2 * WIDE, 0.22, 0.045)
bpy.ops.object.transform_apply(location=True, scale=True)
for v in ramp.data.vertices:
    if v.co.y < -LONG + 0.05 and v.co.z > -0.01:
        v.co.z = -0.037
ramp.data.materials.append(paint(*PLATE))
parts.append(ramp)
for i in range(9):
    y = -0.12 - i * 0.155
    box((-WIDE + 0.12, y - 0.006, 0.0), (WIDE - 0.12, y + 0.006, 0.004), DARK)
for s in (-1, 1):
    box((s * (WIDE - 0.05) - 0.04, -LONG + 0.24, 0.0), (s * (WIDE - 0.05) + 0.04, -0.02, 0.003), YELLOW)
lift = join("tail_lift")
box((-0.03, -1.0, -0.055), (0.03, 0.0, 0.055), DARK, 0.008)
arm = join("lift_arm")
print("TRIANGLES", [(o.name, sum(len(f.vertices) - 2 for f in o.data.polygons)) for o in (cage, lift, arm)])
bpy.ops.export_scene.gltf(filepath=args[0], export_format="GLB", export_yup=True, export_apply=True,
    export_animations=False, export_cameras=False, export_lights=False)
if len(args) > 1:
    lift.location, arm.location = (1.9, 0.6, 0.05), (0.75, 0.6, 0.1)
    scene = bpy.context.scene
    scene.world = bpy.data.worlds.new("w")
    scene.world.use_nodes = True
    scene.world.node_tree.nodes["Background"].inputs[0].default_value = (0.6, 0.7, 0.85, 1)
    sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN"))
    sun.data.energy, sun.rotation_euler = 3.0, (0.7, -0.3, 0.4)
    camera = bpy.data.objects.new("c", bpy.data.cameras.new("c"))
    camera.location = (2.6, -4.0, 2.4)
    camera.rotation_euler = (Vector((0.8, 0, 0.65)) - camera.location).to_track_quat("-Z", "Y").to_euler()
    for thing in (sun, camera):
        bpy.context.collection.objects.link(thing)
    scene.camera = camera
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 24
    scene.render.resolution_x, scene.render.resolution_y = 1000, 700
    scene.render.filepath = args[1]
    bpy.ops.render.render(write_still=True)
