# SPDX-License-Identifier: GPL-3.0-or-later
"""Looks at the bearers with the coffin: Blender -b --factory-startup -P bearers.py -- close|carry"""
import sys, os; H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, H); sys.dont_write_bytecode = True
from meshkit import *
import bpy; from mathutils import Vector as Vv
SLOTS = ("skin", "top", "layer", "trousers", "shoes", "sole", "hair", "white", "iris", "pupil", "band", "trim")
SUIT = {"skin": (.80, .62, .53), "top": (.105, .11, .125), "layer": (.90, .90, .88), "trousers": (.10, .105, .12), "shoes": (.05, .05, .05), "sole": (.06, .06, .06), "hair": (.33, .27, .21), "white": (.78, .76, .74), "iris": (.40, .47, .52), "pupil": (.03, .03, .03), "band": (.1, .1, .12), "trim": (.04, .04, .045)}
ARMS = ("clav_", "arm_", "fore_", "hand_", "fing_"); lin = lambda c: c/12.92 if c < .04 else ((c+.055)/1.055)**2.4
def figure(x, y, a, act, share, arms=None, wears={}):
    was = set(bpy.data.objects); acts = set(bpy.data.actions); bpy.ops.import_scene.gltf(filepath=H+"/glb/bearer.glb"); new = [o for o in bpy.data.objects if o not in was]; rig = next(o for o in new if o.type == "ARMATURE"); ob = next(o for o in new if o.type == "MESH" and o.find_armature())
    for o in new:
        if o.type == "MESH" and o is not ob: o.hide_render = True
    A = {q.name.split(".")[0]: q for q in bpy.data.actions if q not in acts}; me = ob.data; uv = me.uv_layers[0].data; c = me.color_attributes.new("wear", "BYTE_COLOR", "CORNER"); d = SUIT | wears
    for l in range(len(me.loops)): c.data[l].color = (*[lin(q) for q in d[SLOTS[min(int(uv[l].uv.x*16), 11)]]], 1)
    m = bpy.data.materials.new("suit"); m.use_nodes = True; nt = m.node_tree; b = nt.nodes["Principled BSDF"]; b.inputs["Roughness"].default_value = .75; k = nt.nodes.new("ShaderNodeVertexColor"); k.layer_name = "wear"; nt.links.new(k.outputs[0], b.inputs["Base Color"]); me.materials.clear(); me.materials.append(m); rig.animation_data.action = None
    for t in rig.animation_data.nla_tracks: t.mute = True
    def pose(n, sh):
        q = A[n]; rig.animation_data.action = q
        if q.slots: rig.animation_data.action_slot = q.slots[0]
        f0, f1 = q.frame_range; f = f0+sh*(f1-f0); bpy.context.scene.frame_set(int(f), subframe=f % 1); bpy.context.view_layer.update(); return {p.name: p.matrix_basis.copy() for p in rig.pose.bones}
    up = pose(arms, .5) if arms else {}; body = pose(act, share); rig.animation_data.action = None
    for p in rig.pose.bones: p.matrix_basis = (up if arms and p.name.startswith(ARMS) else body)[p.name]
    e = bpy.data.objects.new("root", None); bpy.context.scene.collection.objects.link(e)
    for o in new:
        if o.parent is None: o.parent = e
    e.location = (x, y, 0); e.rotation_euler = (0, 0, a); bpy.context.view_layer.update()
    print("HANDS", act, arms, [tuple(round(v, 2) for v in (rig.matrix_world @ rig.pose.bones["fing_"+s].head)) for s in "LR"], "tris", sum(len(p.vertices)-2 for p in me.polygons))
bpy.ops.wm.read_factory_settings(use_empty=True); g = Mesh("ground"); g.face([(-80,-80,0),(80,-80,0),(80,80,0),(-80,80,0)], mat("asphalt", (110,111,113), .9)); g.build(); setup(1100, 700, 20, sun=(math.radians(48), 0, math.radians(60)))
v = sys.argv[-1]; OTHER = {"hair": (.16, .13, .11), "skin": (.84, .66, .57)}
if v == "close": figure(-.45, 0, 0, "stand", .1); figure(.45, .1, math.radians(35), "stand", .5, None, OTHER); figure(1.35, 0, math.pi, "stand", .3); shot(H+"/look/close.jpg", (.9, -4.2, 1.55), (.42, 0, .95), 50)
elif v == "face": figure(0, 0, 0, "stand", .1); shot(H+"/look/face.jpg", (.6, -1.9, 1.55), (0, 0, 1.36), 55)
else:
    Z = .53; load(H+"/glb/coffin.glb", (0, 0, Z)); figure(0, -1.42, 0, "walk", .15, "pull"); figure(0, 1.49, 0, "walk", .65, "carry", OTHER); shot(H+"/look/carry.jpg", (4.6, -3.6, 1.7), (0, 0, .85), 45)
