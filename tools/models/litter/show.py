# SPDX-License-Identifier: GPL-3.0-or-later
"""Stills: Blender -b --factory-startup -P show.py -- <sacks|small|overfull|tipped>"""
import bpy, math, os, random, sys
from mathutils import Vector as V, Matrix, Euler
HERE = os.path.dirname(os.path.abspath(__file__)); S = bpy.context.scene; BINS = HERE+"/../bins/glb/"
for o in list(S.objects): bpy.data.objects.remove(o)
src = {}
for f in sorted(os.listdir(HERE+"/glb")):
    bpy.ops.import_scene.gltf(filepath=HERE+"/glb/"+f); o = bpy.context.selected_objects[0]; o.data.transform(o.matrix_world); o.matrix_world = Matrix(); src[f[:-4]] = o
for o in src.values(): o.hide_render = True
made = []
def put(n, x, y, a=0, z=0, tip=(0, 0)):
    o = bpy.data.objects.new(n, src[n].data); S.collection.objects.link(o); o.location = (x, y, z); o.rotation_euler = Euler((tip[0], tip[1], math.radians(a))); made.append(o)
def bin_(n, M, open_):
    bpy.ops.import_scene.gltf(filepath=BINS+n+".glb"); h = V((0, .374, 1.0)) if "240" in n else V((0, .385, 1.105))
    for o in bpy.context.selected_objects:
        t = Matrix.Translation(h) @ Matrix.Rotation(math.radians(-open_), 4, "X") @ Matrix.Translation(-h) if "_lid" in o.name else Matrix()
        o.matrix_world = M @ t @ o.matrix_world; made.append(o)
bpy.ops.mesh.primitive_plane_add(size=60); g = bpy.context.object; m = bpy.data.materials.new("asphalt"); m.use_nodes = True; nt = m.node_tree; b = nt.nodes["Principled BSDF"]; b.inputs["Roughness"].default_value = .92
t = nt.nodes.new("ShaderNodeTexNoise"); t.inputs["Scale"].default_value = 900; r = nt.nodes.new("ShaderNodeValToRGB"); r.color_ramp.elements[0].color = (.07, .07, .072, 1); r.color_ramp.elements[1].color = (.17, .17, .168, 1); nt.links.new(t.outputs[0], r.inputs[0]); nt.links.new(r.outputs[0], b.inputs["Base Color"]); g.data.materials.append(m)
w = bpy.data.worlds.new("w"); S.world = w; w.use_nodes = True; w.node_tree.nodes["Background"].inputs[0].default_value = (.55, .68, .85, 1); w.node_tree.nodes["Background"].inputs[1].default_value = .75
l = bpy.data.lights.new("sun", "SUN"); l.energy = 3.4; l.angle = .02; l.color = (1, .95, .86); s = bpy.data.objects.new("sun", l); S.collection.objects.link(s); s.rotation_euler = (math.radians(50), 0, math.radians(35))
S.render.engine = "CYCLES"; S.cycles.samples = 32; S.cycles.use_denoising = True; S.view_settings.view_transform = "AgX"; S.view_settings.look = "AgX - Medium High Contrast"; S.render.image_settings.file_format = "JPEG"; S.render.image_settings.quality = 92
cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam")); S.collection.objects.link(cam); S.camera = cam
def shot(f, at, to, lens, wh=(1600, 900)):
    if f[:-4] != sys.argv[-1]:
        for o in made: bpy.data.objects.remove(o)
        made.clear(); return
    cam.location = at; cam.rotation_euler = (V(to)-V(at)).to_track_quat("-Z", "Y").to_euler(); cam.data.lens = lens; S.render.resolution_x, S.render.resolution_y = wh; S.render.filepath = HERE+"/look/"+f; bpy.ops.render.render(write_still=True)
    for o in made: bpy.data.objects.remove(o)
    made.clear()
for i, n in enumerate(("sack_black", "sack_black_b", "sack_grey", "bag_white", "sack_torn")): put(n, (-1.35, -.65, .02, .52, 1.12)[i], 0, 0)
shot("sacks.jpg", (0, -3.6, 1.35), (-.05, 0, .27), 42)
small = ("bottle_brown", "bottle_green", "bottle_plastic", "can", "can_crushed", "milk_carton", "coffee_cup", "paper_ball")
for i, n in enumerate(small): put(n, -.62+.3*(i % 5), .28 if i < 5 else -.02, 35)
put("pizza_box", -.42, -.42, 14); put("pizza_box_open", .05, -.48, -8); put("newspaper", .60, -.36, 20)
shot("small.jpg", (0, -1.75, 1.35), (0, -.09, 0), 45)
# Overfull bins by a house.
bin_("bin_240_green", Matrix.Rotation(math.radians(-14), 4, "Z"), 42); bin_("bin_240_brown", Matrix.Translation((.72, .05, 0)) @ Matrix.Rotation(math.radians(6), 4, "Z"), 0)
put("bag_white", .02, -.03, 40, .93); put("sack_black", -.68, .0, 20); put("sack_grey", -.52, -.62, 100); put("bag_white", -1.05, -.50, 200)
shot("overfull.jpg", (-1.1, -4.1, 1.75), (-.15, 0, .5), 48)
# The tipped bin.
bin_("bin_240_green", Matrix.Translation((1.75, .62, .37)) @ Matrix.Rotation(math.radians(112), 4, "Z") @ Matrix.Rotation(math.radians(-86), 4, "X"), 176)
R = random.Random(4); put("sack_torn", -.55, .05, 25); put("sack_black_b", .1, 1.0, 130); put("bag_white", -1.35, .55, 70)
put("pizza_box_open", -1.15, -.55, 30); put("pizza_box", -.1, -.85, -22); put("pizza_box", -1.9, .1, 60); put("newspaper", .55, -.95, 35)
there = [(-.55, .05, .42), (.1, 1.0, .4), (-1.35, .55, .25), (-1.15, -.45, .36), (-.1, -.85, .27), (-1.9, .1, .27), (.55, -.95, .36)]
for i in range(70):
    a = R.gauss(-2.3, .75); d = abs(R.gauss(.9, .55))+.25; x, y = -.2+d*math.cos(a), .15+d*math.sin(a)*.9
    if any(math.hypot(x-X, y-Y) < q+.08 for X, Y, q in there): continue
    there.append((x, y, .10)); put(R.choice(small+("paper_ball", "can", "can_crushed", "bottle_brown")), x, y, R.uniform(0, 360))
shot("tipped.jpg", (-1.5, -4.0, 1.9), (-.35, -.05, .2), 40)
