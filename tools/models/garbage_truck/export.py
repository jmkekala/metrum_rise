# SPDX-License-Identifier: GPL-3.0-or-later
"""The close-up as one GLB of named parts.

    Blender -b garbage_truck.blend -P export.py
"""
import os

import bpy

HERE = os.path.dirname(os.path.abspath(__file__))
os.makedirs(HERE + "/glb", exist_ok=True)
ALPHA = {"glass_front": .24, "glass_cover": .06, "glass_visor": .86}

for m in bpy.data.materials:
    if m.name in ALPHA:
        b = m.node_tree.nodes["Principled BSDF"]
        b.inputs["Transmission Weight"].default_value = 0
        b.inputs["Alpha"].default_value = ALPHA[m.name]
        m.surface_render_method = "BLENDED"
# The passenger's door, by the names of tools/driven_closeup.py.
for o in bpy.data.objects:
    if o.name.startswith("cab_door") and o.name.endswith("right"):
        o.name = o.name.replace("cab_door", "door_cab")
for o in bpy.data.objects:
    o.select_set(o.type == "MESH" and o.name != "ground")
bpy.ops.export_scene.gltf(
    filepath=HERE + "/glb/garbage_truck.glb", export_format="GLB",
    use_selection=True, export_yup=True, export_vertex_color="NONE",
    export_lights=False, export_cameras=False)
