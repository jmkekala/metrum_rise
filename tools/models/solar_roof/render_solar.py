# SPDX-License-Identifier: GPL-3.0-or-later
"""Preview pictures of the exported GLBs: blender -b --factory-startup -P render_solar.py -- [name ...]
The roof, ground and hedge here are stand-ins, not game assets."""
import math, os, sys, time
import bpy
from mathutils import Matrix, Vector
HERE = os.path.dirname(os.path.abspath(__file__))
want = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
G = lambda x, y, z: Vector((x, -z, y))  # From the game's axes to Blender's.

def clear():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    sc = bpy.context.scene
    sc.render.engine = "CYCLES"; sc.cycles.samples = 40; sc.cycles.use_denoising = True
    pref = bpy.context.preferences.addons["cycles"].preferences
    pref.compute_device_type = "METAL"; pref.get_devices()
    for d in pref.devices: d.use = True
    sc.cycles.device = "GPU"
    sc.view_settings.view_transform = "AgX"; sc.view_settings.exposure = 0.7
    w = bpy.data.worlds.new("w"); sc.world = w; w.use_nodes = True
    t = w.node_tree; sky = t.nodes.new("ShaderNodeTexGradient"); co = t.nodes.new("ShaderNodeTexCoord"); sep = t.nodes.new("ShaderNodeSeparateXYZ"); ramp = t.nodes.new("ShaderNodeValToRGB")
    t.links.new(co.outputs["Generated"], sep.inputs[0]); t.links.new(sep.outputs[2], ramp.inputs[0])
    ramp.color_ramp.elements[0].color = (.62, .70, .78, 1); ramp.color_ramp.elements[1].color = (.13, .27, .55, 1); ramp.color_ramp.elements[1].position = .7
    t.links.new(ramp.outputs[0], t.nodes["Background"].inputs[0]); t.nodes["Background"].inputs[1].default_value = .9
    sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN")); sun.data.energy = 3.6; sun.data.angle = .01
    sun.rotation_euler = (-G(-.45, -.75, -.6)).to_track_quat("Z", "Y").to_euler(); sc.collection.objects.link(sun)

cache = {}
def put(name, x=0, y=0, z=0, tilt=0, turn=0):
    key = (name, bpy.context.scene.as_pointer())
    if name not in cache:
        old = set(bpy.data.objects); bpy.ops.import_scene.gltf(filepath=os.path.join(HERE, "export", name + ".glb"))
        o = [q for q in bpy.data.objects if q not in old and q.type == "MESH"][0]
        o.rotation_mode = "XYZ"; cache[name] = o.data; bpy.data.objects.remove(o)
    o = bpy.data.objects.new(name, cache[name]); bpy.context.scene.collection.objects.link(o)
    o.matrix_world = Matrix.Translation(G(x, y, z)) @ Matrix.Rotation(turn, 4, "Z") @ Matrix.Rotation(tilt, 4, "X")
    return o

def plain(name, verts, faces, colour, rough=.8, noise=0):
    me = bpy.data.meshes.new(name); me.from_pydata([G(*v) for v in verts], [], faces)
    m = bpy.data.materials.new(name); m.use_nodes = True; b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*colour, 1); b.inputs["Roughness"].default_value = rough
    if noise:
        t = m.node_tree; n = t.nodes.new("ShaderNodeTexNoise"); n.inputs["Scale"].default_value = noise; n.inputs["Detail"].default_value = 8
        r = t.nodes.new("ShaderNodeValToRGB"); r.color_ramp.elements[0].color = (*[c * .55 for c in colour], 1); r.color_ramp.elements[1].color = (*[c * 1.5 for c in colour], 1)
        co = t.nodes.new("ShaderNodeTexCoord"); t.links.new(co.outputs["Object"], n.inputs[0]); t.links.new(n.outputs[0], r.inputs[0]); t.links.new(r.outputs[0], b.inputs["Base Color"])
    me.materials.append(m); o = bpy.data.objects.new(name, me); bpy.context.scene.collection.objects.link(o)

def ground(): plain("grass", [(-900, 0, 900), (900, 0, 900), (900, 0, -900), (-900, 0, -900)], [(0, 1, 2, 3)], (.085, .12, .04), .95, .6)

def house(pitch, lod):
    """A plain 11 x 8 m gable house with a seamed roof, ridge along x."""
    p = math.radians(pitch); half, eave, over = 4.0, 4.0, .5
    ridge = eave + half * math.tan(p)
    plain("wall", [(-5, 0, 4), (5, 0, 4), (5, eave, 4), (-5, eave, 4), (-5, 0, -4), (5, 0, -4), (5, eave, -4), (-5, eave, -4), (-5, ridge, 0), (5, ridge, 0)],
          [(0, 1, 2, 3), (5, 4, 7, 6), (1, 5, 6, 9, 2), (4, 0, 3, 8, 7)], (.55, .42, .22))
    d = over * math.tan(p); y0 = eave - d + .12; y1 = ridge + .12
    plain("roof", [(-5.4, y0, 4.5), (5.4, y0, 4.5), (5.4, y1, 0), (-5.4, y1, 0), (-5.4, y0, -4.5), (5.4, y0, -4.5),
                   (-5.4, y0 - .15, 4.5), (5.4, y0 - .15, 4.5), (5.4, y1 - .15, 0), (-5.4, y1 - .15, 0)], [(0, 1, 2, 3), (5, 4, 3, 2), (6, 7, 1, 0), (7, 8, 2, 1), (9, 6, 0, 3)], (.16, .055, .045), .5)
    n = Vector((0, math.cos(p), math.sin(p)))
    for i in range(19):
        x = -5.4 + i * .6
        a, b = Vector((x - .01, y0, 4.5)), Vector((x - .01, y1, 0)); e = Vector((.02, 0, 0)); h = n * .03
        plain("seam", [a, a + e, b + e, b, a + h, a + e + h, b + e + h, b + h], [(4, 5, 6, 7), (0, 4, 7, 3), (1, 2, 6, 5)], (.16, .055, .045), .5)
    s = .46
    put("solar_roof_array_4x2_lod%d" % lod, 0, y0 + (y1 - y0) * s + .03 * math.cos(p), 4.5 * (1 - s) + .03 * math.sin(p), p)

def shot(name, eye, look, fov, w, h, border=None):
    sc = bpy.context.scene; cam = bpy.data.objects.new("c", bpy.data.cameras.new("c")); sc.collection.objects.link(cam); sc.camera = cam
    cam.data.sensor_fit = "VERTICAL"; cam.data.angle = math.radians(fov); cam.data.clip_end = 3000
    cam.location = G(*eye); cam.rotation_euler = (G(*look) - cam.location).to_track_quat("-Z", "Y").to_euler()
    sc.render.resolution_x, sc.render.resolution_y = w, h; sc.render.use_border = sc.render.use_crop_to_border = bool(border)
    if border:
        bw, bh = border; sc.render.border_min_x, sc.render.border_max_x = .5 - bw / w / 2, .5 + bw / w / 2; sc.render.border_min_y, sc.render.border_max_y = .5 - bh / h / 2, .5 + bh / h / 2
    sc.render.filepath = os.path.join(HERE, "renders", name + ".png"); t = time.time(); bpy.ops.render.render(write_still=True); print("SHOT", name, round(time.time() - t, 1))

def scene(name):
    if want and not any(name.startswith(q) for q in want): return False
    clear(); cache.clear(); return True

if scene("roof_close"):
    ground(); house(40, 0); shot("roof_close", (3.5, 8.6, 9.5), (.1, 5.7, 2.2), 42, 960, 600)
if scene("roof_detail"):
    ground(); house(40, 0); shot("roof_detail", (3.6, 5.2, 5.2), (1.5, 5.25, 2.5), 50, 960, 600)
if scene("roof_far"):
    ground(); house(40, 2); shot("roof_far", (60, 75, 85), (0, 4, 0), 75, 1920, 1080, (320, 200))
if scene("table_close"):
    ground(); put("solar_table_lod0", 0); put("solar_table_inverter_lod0", -9.232); shot("table_close", (7.2, 1.75, 7.0), (-1.5, 1.4, 0), 55, 960, 600)
if scene("table_back"):
    ground(); put("solar_table_lod0", 0); put("solar_table_inverter_lod0", -9.232); shot("table_back", (-5.2, 1.7, -6.0), (-8.0, 1.35, 0), 60, 960, 600)
if scene("table_seam"):
    ground(); put("solar_table_lod0", -4.616); put("solar_table_lod0", 4.616); shot("table_seam", (.6, 1.75, 4.6), (-.1, 1.7, 0), 55, 960, 600)
if scene("farm"):
    ground()
    for r in range(5):
        for c in range(8): put("solar_table_lod2" if c else "solar_table_inverter_lod2", (c - 3.5) * 9.232, 0, (r - 2) * 9)
    shot("farm", (36, 44, 62), (0, 0, 2), 40, 1440, 720)
if scene("farm_far"):
    ground()
    for r in range(5):
        for c in range(8): put("solar_table_lod3", (c - 3.5) * 9.232, 0, (r - 2) * 9)
    shot("farm_far", (150, 190, 230), (0, 0, 0), 75, 1920, 1080, (320, 200))
if scene("yard"):
    ground(); put("solar_yard_lod0"); shot("yard", (2.6, 1.7, 3.4), (0, .75, 0), 45, 960, 600)
F = 540 / math.tan(math.radians(37.5))
for model, size, pairs, mid in (("solar_table", 9.232, ((0, 512, 1), (1, 256, 2), (2, 128, 3)), 1.6), ("solar_roof_array_4x2", 4.696, ((0, 512, 1), (1, 256, 2)), 0)):
    for near, px, far in pairs:
        for k in (near, far):
            if scene("lod_%s_%d_%d" % (model, px, k)):
                roof = "roof" in model; d = size * F / px
                ground()
                if roof: plain("r", [(-9, 0, 9), (9, 0, 9), (9, 11, -4), (-9, 11, -4)], [(0, 1, 2, 3)], (.16, .055, .045), .5)
                p = math.atan2(11, 13)
                put("%s_lod%d" % (model, k), 0, 9 * 11 / 13 + .01 if roof else 0, 0, p if roof else 0)
                at = Vector((0, 9 * 11 / 13 if roof else mid, 0)); v = Vector((.45, .42, .8)).normalized() * d
                shot("lod_%s_%d_%d" % (model, px, k), at + v, at, 75, 1920, 1080, (int(px * 1.1), int(px * .75)))
