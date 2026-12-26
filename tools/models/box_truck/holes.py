# SPDX-License-Identifier: GPL-3.0-or-later
"""Finds gaps: solids black, the world magenta, back faces hidden.

Any magenta inside the truck's outline is a place one can see through that
is not a window. Panes are dark green, lamp covers are clear.

    Blender -b truck_closeup.blend -P holes.py
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.dont_write_bytecode = True
from meshkit import *

for m in bpy.data.materials:
    if not m.use_nodes or not m.node_tree.nodes.get("Material Output"):
        continue
    nodes, links = m.node_tree.nodes, m.node_tree.links
    out = nodes["Material Output"]
    clear = nodes.new("ShaderNodeBsdfTransparent")
    if m.name == "glass_cover":
        links.new(clear.outputs[0], out.inputs[0])
        continue
    flat = nodes.new("ShaderNodeEmission")
    flat.inputs[0].default_value = ((0, .25, .05, 1)
                                    if m.name == "glass_front"
                                    else (0, 0, 0, 1))
    geo = nodes.new("ShaderNodeNewGeometry")
    mix = nodes.new("ShaderNodeMixShader")
    links.new(geo.outputs["Backfacing"], mix.inputs[0])
    links.new(flat.outputs[0], mix.inputs[1])
    links.new(clear.outputs[0], mix.inputs[2])
    links.new(mix.outputs[0], out.inputs[0])

setup(1000, 640, 4)
scene = bpy.context.scene
scene.cycles.use_denoising = False
scene.cycles.transparent_max_bounces = 64
sky = scene.world.node_tree.nodes["Background"]
sky.inputs[0].default_value = (1, 0, 1, 1)
sky.inputs[1].default_value = 3
scene.view_settings.view_transform = "Standard"
VIEWS = (((4.6, -8, 2.2), (0, -1.5, 1.7), 45),
         ((4.0, -4.2, 2.4), (0, -3.0, 1.8), 40),
         ((-4.0, -1.0, 3.2), (0, -2.6, 2.0), 40),
         ((0, -7.5, 1.6), (0, -3, 1.7), 50),
         ((4.5, 8.5, 2.2), (0, 2.5, 1.9), 40),
         ((-2.6, 7.0, 4.8), (0, 1.0, 2.4), 34),
         ((4.6, -2.6, 1.2), (0, -2.6, 1.3), 40),
         ((-4.6, 2.0, 1.2), (0, 2.0, 1.2), 34))
for i, (eye, target, lens) in enumerate(VIEWS):
    shot(HERE + "/look/h%d.jpg" % i, eye, target, lens)
