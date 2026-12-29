# SPDX-License-Identifier: GPL-3.0-or-later
"""The close-up as one GLB of named parts. Blender -b estate_closeup.blend -P export.py"""
import bpy, os
H = os.path.dirname(os.path.abspath(__file__)); os.makedirs(H+"/closeup", exist_ok=True)
A = {"glass_front": .24, "glass_rear": .40, "glass_cover": .06, "glass_cover_red": .34}
for m in bpy.data.materials:
    if m.use_nodes and m.name in A: b = m.node_tree.nodes["Principled BSDF"]; b.inputs["Transmission Weight"].default_value = 0; b.inputs["Alpha"].default_value = A[m.name]; m.surface_render_method = "BLENDED"
for o in bpy.data.objects: o.select_set(o.type == "MESH" and o.name != "ground")
bpy.ops.export_scene.gltf(filepath=H+"/closeup/estate.glb", export_format="GLB", use_selection=True, export_yup=True, export_vertex_color="NONE", export_lights=False, export_cameras=False)
