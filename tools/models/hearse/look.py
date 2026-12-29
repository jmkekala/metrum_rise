# SPDX-License-Identifier: GPL-3.0-or-later
"""Stills with back faces hidden, as the game draws them. ... -P look.py -- <views>"""
import sys, os, math; H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, H); sys.dont_write_bytecode = True
from meshkit import *
import bpy; from mathutils import Vector as Vec3
q = sys.argv[sys.argv.index("--")+1:]; col = (22, 23, 26)
for m in bpy.data.materials:
    if not m.use_nodes: continue
    n, l = m.node_tree.nodes, m.node_tree.links; b = n.get("Principled BSDF"); o = n.get("Material Output")
    if not b: continue
    if m.name == "paint_car": b.inputs["Base Color"].default_value = [((c/255+.055)/1.055)**2.4 for c in col]+[1]
    if m.name.startswith("glass"): b.inputs["Transmission Weight"].default_value = 0; b.inputs["Alpha"].default_value = {"glass_front": .24, "glass_rear": .40, "glass_cover": .10, "glass_cover_red": .34}.get(m.name, .3); continue
    g, t, x = n.new("ShaderNodeNewGeometry"), n.new("ShaderNodeBsdfTransparent"), n.new("ShaderNodeMixShader"); l.new(g.outputs["Backfacing"], x.inputs[0]); l.new(b.outputs[0], x.inputs[1]); l.new(t.outputs[0], x.inputs[2]); l.new(x.outputs[0], o.inputs[0])
g = Mesh("ground"); g.face([(-80,-80,0),(80,-80,0),(80,80,0),(-80,80,0)], mat("asphalt", (92,93,95), .9)); g.build()
setup(1100, 700, 16, sun=(math.radians(48), 0, math.radians(50))); S = bpy.data.objects["sun"]
VW = dict(front=((3.9,-6.2,1.6),(0,-.3,.75),45,50), side=((13,0,1.0),(0,0,.92),72,50), rear=((3.8,6.4,2.0),(0,.5,.85),45,150), back=((0,10,1.2),(0,0,.95),100,150), lamp=((1.9,-4.4,1.2),(.6,-2.7,.70),60,50), cabin=((3.2,-2.3,1.6),(.2,-.75,1.0),55,60), saloon=((3.6,2.2,1.5),(0,1.2,1.2),45,60), open=((2.4,6.0,1.9),(0,1.8,1.0),40,150), room=((.35,4.7,1.55),(0,1.4,1.25),42,160), top=((0,3.0,10),(0,0,.7),60,150), door=((3.4,.6,1.5),(.7,-.8,.95),40,60))
OPEN = {"tailgate": (Vec3((0, 2.500, 1.800)), "X", math.radians(97)), "door_front": (Vec3((.915, -1.455, 0)), "Z", 1.1)}
parts = [o for o in bpy.data.objects if o.name.startswith("tailgate") or (o.name.startswith("door_front") and "left" in o.name)]
def turn(on):
    for o in parts: k = OPEN["tailgate" if o.name.startswith("tail") else "door_front"]; o.matrix_world = Matrix.Translation(k[0]) @ Matrix.Rotation(k[2]*on, 4, k[1]) @ Matrix.Translation(-k[0])
if os.path.exists(H+"/glb/coffin.glb") and any(v in ("open", "room", "saloon") for v in q): load(H+"/glb/coffin.glb", (0, 1.45, .678), 0)
for v in q:
    e, a, f, s = VW[v]; S.rotation_euler.z = math.radians(s); turn(1 if v in ("open", "room", "door") else 0); shot(H+"/look/%s.jpg" % v, e, a, f)
