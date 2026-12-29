# SPDX-License-Identifier: GPL-3.0-or-later
"""Stills of the exported tiers in a row. Blender -b --factory-startup -P view.py"""
import bpy, os, math, sys; H = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [H+"/.."]; from kit import *
bpy.ops.wm.read_factory_settings(use_empty=True)
for i in range(4):
    bpy.ops.import_scene.gltf(filepath=H+"/export/katuharja_lod%d.glb" % i)
    for o in bpy.context.selected_objects:
        o.location.x += i*3.6-5.4
        for m in o.data.materials: m.use_backface_culling = True
        n, l = (lambda t: (t.nodes, t.links))(o.data.materials[0].node_tree); q = n["Principled BSDF"]; out = [k for k in n if k.type == "OUTPUT_MATERIAL"][0]; g = n.new("ShaderNodeNewGeometry"); t = n.new("ShaderNodeBsdfTransparent"); x = n.new("ShaderNodeMixShader"); l.new(g.outputs["Backfacing"], x.inputs[0]); l.new(q.outputs[0], x.inputs[1]); l.new(t.outputs[0], x.inputs[2]); l.new(x.outputs[0], out.inputs[0])
        if q.inputs["Base Color"].is_linked and q.inputs["Base Color"].links[0].from_node.type != "TEX_IMAGE": l.new([k for k in n if k.type == "TEX_IMAGE" and "albedo" in k.image.name][0].outputs[0], q.inputs["Base Color"])
g = Mesh("ground"); g.face([(-80,-80,0),(80,-80,0),(80,80,0),(-80,80,0)], mat("asphalt", (92, 93, 95), .9)); g.build()
setup(1800, 640, 32, sun=(math.radians(48), 0, 0)); S = bpy.data.objects["sun"]
S.rotation_euler.z = math.radians(40); shot(H+"/../look/lod_front.jpg", (4, -17, 5), (0, 0, .7), 42)
S.rotation_euler.z = math.radians(160); shot(H+"/../look/lod_back.jpg", (-4, 17, 5), (0, 0, .7), 42)
