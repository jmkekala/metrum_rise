# SPDX-License-Identifier: GPL-3.0-or-later
"""Stills of the new truck with back faces hidden, as the game draws them.

    Blender -b truck_closeup.blend -P look.py -- <views> [white]
"""
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.dont_write_bytecode = True
from meshkit import *
from views import VW
import bpy

args = sys.argv[sys.argv.index("--") + 1:]
PAINT = (238, 238, 236) if "white" in args else (238, 238, 236)
ALPHA = {"glass_front": .24, "glass_cover": .10, "glass_visor": .86}


def linear(c):
    return ((c / 255 + .055) / 1.055) ** 2.4


if any(a[:3] == "tip" or a[:4] == "wait" for a in args):
    exec(open(HERE + "/demo.py").read())

for m in bpy.data.materials:
    if not m.use_nodes:
        continue
    nodes, links = m.node_tree.nodes, m.node_tree.links
    b = nodes.get("Principled BSDF")
    out = nodes.get("Material Output")
    if not b:
        continue
    if m.name == "paint_car":
        b.inputs["Base Color"].default_value = [*map(linear, PAINT), 1]
    if m.name.startswith("glass"):
        b.inputs["Transmission Weight"].default_value = 0
        b.inputs["Alpha"].default_value = ALPHA.get(m.name, .3)
        continue
    geo = nodes.new("ShaderNodeNewGeometry")
    clear = nodes.new("ShaderNodeBsdfTransparent")
    mix = nodes.new("ShaderNodeMixShader")
    # shadows come from both sides of a face, or trimmed parts would leak
    path = nodes.new("ShaderNodeLightPath")
    hide = nodes.new("ShaderNodeMath")
    hide.operation = "SUBTRACT"
    hide.use_clamp = True
    links.new(geo.outputs["Backfacing"], hide.inputs[0])
    links.new(path.outputs["Is Shadow Ray"], hide.inputs[1])
    links.new(hide.outputs[0], mix.inputs[0])
    links.new(b.outputs[0], mix.inputs[1])
    links.new(clear.outputs[0], mix.inputs[2])
    links.new(mix.outputs[0], out.inputs[0])

ground = Mesh("ground")
ground.face([(-80, -80, 0), (80, -80, 0), (80, 80, 0), (-80, 80, 0)],
            mat("asphalt", (92, 93, 95), .9))
ground.build()
setup(1100, 700, 24, sun=(math.radians(48), 0, 0))
sun = bpy.data.objects["sun"]
for name in (a for a in args if a in VW):
    eye, target, lens, azimuth = VW[name]
    sun.rotation_euler.z = math.radians(azimuth)
    shot(HERE + "/look/%s.jpg" % name, eye, target, lens)
