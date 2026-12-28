# SPDX-License-Identifier: GPL-3.0-or-later
"""Stills with back faces hidden, as the game draws them. ... -P look.py -- <views>"""
import sys, os, math; H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, H); sys.dont_write_bytecode = True
from meshkit import *
import bpy
q = sys.argv[sys.argv.index("--")+1:]; col = (150, 30, 30)
for m in bpy.data.materials:
    if not m.use_nodes: continue
    n, l = m.node_tree.nodes, m.node_tree.links; b = n.get("Principled BSDF"); o = n.get("Material Output")
    if not b: continue
    if m.name == "paint_car": b.inputs["Base Color"].default_value = [((c/255+.055)/1.055)**2.4 for c in col]+[1]
    if m.name.startswith("glass"): b.inputs["Transmission Weight"].default_value = 0; b.inputs["Alpha"].default_value = {"glass_front": .24, "glass_rear": .40, "glass_cover": .10}.get(m.name, .3); continue
    g, t, x = n.new("ShaderNodeNewGeometry"), n.new("ShaderNodeBsdfTransparent"), n.new("ShaderNodeMixShader"); l.new(g.outputs["Backfacing"], x.inputs[0]); l.new(b.outputs[0], x.inputs[1]); l.new(t.outputs[0], x.inputs[2]); l.new(x.outputs[0], o.inputs[0])
g = Mesh("ground"); g.face([(-80,-80,0),(80,-80,0),(80,80,0),(-80,80,0)], mat("asphalt", (92,93,95), .9)); g.build()
setup(1100, 700, 32, sun=(math.radians(48), 0, math.radians(50))); S = bpy.data.objects["sun"]
VW = dict(grille=((-.5,-3.6,1.3),(.1,-2.1,.75),70,60), foot=((2.0,-1.9,1.35),(.75,-.9,.97),110,50), sill=((2.2,2.9,.9),(.85,1.7,.7),70,100), front=((3.4,-5,1.5),(0,-.2,.6),45,50), side=((9,0,.9),(0,0,.72),72,50), rear=((3.0,5,1.7),(0,.2,.6),45,150), back=((0,9,1.0),(0,0,.75),110,150), chase=((.4,7.2,2.6),(0,0,.8),45,150),
  lamp=((1.7,-3.6,1.1),(.55,-2.0,.70),60,50), tail=((1.9,3.5,1.35),(.55,1.95,.85),60,150), cabin=((3.0,-1.6,1.55),(.2,-.1,.98),60,50), wheel=((2.6,-1.7,.55),(.85,-1.35,.38),70,50), nose=((0,-7,1.0),(0,0,.62),95,20), top=((0,2.5,8),(0,0,.7),60,150), door=((2.6,.9,1.25),(.85,.35,.85),60,60), rearin=((-.9,4.0,1.6),(0,1.2,1.05),60,150))
for v in q: e, a, f, s = VW[v]; S.rotation_euler.z = math.radians(s); shot(H+"/look/%s.jpg" % v, e, a, f)
