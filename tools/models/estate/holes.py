# SPDX-License-Identifier: GPL-3.0-or-later
"""Back faces hidden, every solid black, the panes too, the world magenta: any magenta on the car is a hole."""
import sys, os, math; H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, H); sys.dont_write_bytecode = True
from meshkit import *
for m in bpy.data.materials:
    if not m.use_nodes: continue
    n, l = m.node_tree.nodes, m.node_tree.links; o = n.get("Material Output")
    if not o: continue
    e = n.new("ShaderNodeEmission"); e.inputs[0].default_value = (0, .25, .05, 1) if m.name.startswith("glass_") and "cover" not in m.name else (0, 0, 0, 1); g, t, x = n.new("ShaderNodeNewGeometry"), n.new("ShaderNodeBsdfTransparent"), n.new("ShaderNodeMixShader")
    if "glass" in m.name and "cover" in m.name: l.new(t.outputs[0], o.inputs[0]); continue
    l.new(g.outputs["Backfacing"], x.inputs[0]); l.new(e.outputs[0], x.inputs[1]); l.new(t.outputs[0], x.inputs[2]); l.new(x.outputs[0], o.inputs[0])
setup(900, 560, 4); bpy.context.scene.cycles.use_denoising = False; bpy.context.scene.cycles.transparent_max_bounces = 64; w = bpy.context.scene.world.node_tree.nodes["Background"]; w.inputs[0].default_value = (1, 0, 1, 1); w.inputs[1].default_value = 3
bpy.context.scene.view_settings.view_transform = "Standard"
for i, (e, a, f) in enumerate((((2.6,-5,1.7),(0,-.3,.65),55), ((5.6,-.9,.7),(0,-.9,.6),60), ((5.6,1.0,.7),(0,1.0,.6),60), ((3,5,1.8),(0,.3,.65),55), ((0,5.5,2.6),(0,.4,.8),60), ((-3.5,1.5,3.8),(0,0,.8),55), ((-3.2,-4,.35),(0,-.4,.6),50), ((1.5,4.5,.3),(0,.8,.6),55))): shot(H+"/look/h%d.jpg" % i, e, a, f)
