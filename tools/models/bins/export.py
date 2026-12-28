# SPDX-License-Identifier: GPL-3.0-or-later
"""One GLB a bin, body and lid as parts: Blender -b bins.blend -P export.py"""
import os, bpy
HERE = os.path.dirname(os.path.abspath(__file__)); os.makedirs(HERE+"/glb", exist_ok=True)
for name in sorted({o.name.rsplit("_", 1)[0] for o in bpy.data.objects if o.type == "MESH"}):
    for o in bpy.data.objects: o.select_set(o.name in (name+"_body", name+"_lid"))
    bpy.ops.export_scene.gltf(filepath=HERE+"/glb/"+name+".glb", export_format="GLB", use_selection=True, export_apply=True, export_yup=True)
