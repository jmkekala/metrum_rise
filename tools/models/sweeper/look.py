# SPDX-License-Identifier: GPL-3.0-or-later
"""Stills with the game's road dirt imitated and back faces hidden. -b sweeper_closeup.blend -P look.py -- VIEW..."""
import sys, os; H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, H)
from kit import *
for o in bpy.data.objects:                                            # the ground bends the bristles, as the shader will
    if o.name.startswith("brush_bristles"):
        for v in o.data.vertices:
            if v.co.z < .003: v.co.z = .003+abs(v.co.z)*.05
for m in list(bpy.data.materials):
    if not m.use_nodes: continue
    n, l = m.node_tree.nodes, m.node_tree.links; b, o = n.get("Principled BSDF"), n.get("Material Output")
    if not b: continue
    if m.name.startswith("glass"): b.inputs["Transmission Weight"].default_value = 0; b.inputs["Alpha"].default_value = .13 if m.name == "glass_clear" else .10; b.inputs["Base Color"].default_value = (.03, .045, .05, 1) if m.name == "glass_clear" else (.8, .85, .9, 1); continue
    g = n.new("ShaderNodeNewGeometry")
    if m.name.startswith(("paint_", "work_charcoal", "work_white", "work_red", "trim_", "seal", "tyre", "cast", "alu", "rim", "bristle")):
        big = n.new("ShaderNodeTexNoise"); big.inputs["Scale"].default_value = 3.1; mid = n.new("ShaderNodeTexNoise"); mid.inputs["Scale"].default_value = 17; mid.inputs["Detail"].default_value = 5; s = n.new("ShaderNodeSeparateXYZ")
        for q in (big, mid): l.new(g.outputs["Position"], q.inputs["Vector"])
        l.new(g.outputs["Position"], s.inputs[0])
        def M(op, a, c): k = n.new("ShaderNodeMath"); k.operation = op; k.use_clamp = op == "MULTIPLY"; [l.new(v, k.inputs[i]) if hasattr(v, "links") else setattr(k.inputs[i], "default_value", v) for i, v in enumerate((a, c))]; return k.outputs[0]
        low = n.new("ShaderNodeMapRange"); low.interpolation_type = "SMOOTHSTEP"; low.inputs[1].default_value = 1.15; low.inputs[2].default_value = .30; l.new(M("ADD", s.outputs[2], M("SUBTRACT", M("MULTIPLY", big.outputs["Fac"], .5), .25)), low.inputs[0])
        film = M("ADD", M("MULTIPLY", low.outputs[0], M("MULTIPLY", mid.outputs["Fac"], .9)), M("MULTIPLY", mid.outputs["Fac"], .10)); mx = n.new("ShaderNodeMix"); mx.data_type = "RGBA"; mx.inputs["A"].default_value = b.inputs["Base Color"].default_value; mx.inputs["B"].default_value = (.17, .145, .115, 1); l.new(film, mx.inputs["Factor"]); l.new(mx.outputs["Result"], b.inputs["Base Color"])
        r = n.new("ShaderNodeMix"); r.inputs["A"].default_value = b.inputs["Roughness"].default_value; r.inputs["B"].default_value = .85; l.new(film, r.inputs["Factor"]); l.new(r.outputs["Result"], b.inputs["Roughness"])
    t, x = n.new("ShaderNodeBsdfTransparent"), n.new("ShaderNodeMixShader"); l.new(g.outputs["Backfacing"], x.inputs[0]); l.new(b.outputs[0], x.inputs[1]); l.new(t.outputs[0], x.inputs[2]); l.new(x.outputs[0], o.inputs[0])
g = Mesh("ground"); g.face([(-80,-80,0),(80,-80,0),(80,80,0),(-80,80,0)], mat("asphalt", (92, 93, 95), .9)); g.build()
VW = dict(thumb=((3.9, -6.3, 2.2), (0, -.1, .86), 52, 50), front=((3.6, -6.0, 1.7), (0, -.35, .90), 50, 50), side=((9.5, 0, 1.2), (0, 0, .98), 72, 60), back=((-3.1, 5.6, 1.9), (0, .3, .95), 50, 205), brush=((1.55, -3.55, 1.05), (.12, -1.75, .30), 52, 40), chase=((.5, 6.6, 2.7), (0, -.4, .85), 38, 155), rear=((-.9, 6.4, 1.75), (0, 0, 1.06), 72, 165), cab=((2.1, -3.2, 1.75), (0, -.9, 1.25), 52, 40), side2=((-9.5, 0, 1.2), (0, 0, .98), 72, -60), nose=((0, -8, 1.2), (0, 0, 1.0), 85, 25), wheel=((2.4, -.2, .75), (.5, .35, .5), 40, 60), tail=((1.6, 4.0, 1.35), (0, 2.0, 1.0), 50, 150), top=((1.2, 4.2, 4.6), (0, .6, 1.4), 45, 150), corner=((1.6, -3.0, 1.95), (.55, -1.35, 1.80), 95, 40), arms=((0, -3.4, 1.25), (0, -1.6, .40), 55, 30))
q = sys.argv[sys.argv.index("--")+1:]; setup(*((1024, 768) if q == ['thumb'] else (1200, 800)), 40, sun=(rad_ := math.radians(48), 0, 0)); S = bpy.data.objects["sun"]
for v in q: e, a, f, s = VW[v]; S.rotation_euler.z = math.radians(s); shot(H+"/look/%s.jpg" % v, e, a, f)
