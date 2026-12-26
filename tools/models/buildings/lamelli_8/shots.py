# SPDX-License-Identifier: GPL-3.0-or-later
"""blender -b -P shots.py -- outdir name=file.glb ... [views]; same cameras for old and new model."""
import bpy, sys, math, os
from mathutils import Vector as V
arg = sys.argv[sys.argv.index("--")+1:]; OUT = arg[0]; files = [a.split("=") for a in arg[1:] if "=" in a]; only = [a for a in arg[1:] if "=" not in a]
F, B = (-.55, -.7, .6), (.5, .75, .6)
VIEWS = dict(street=((-34, -46, 20), (0, 0, 11), 50, F), walk=((-13, -19, 1.8), (-4, -5, 6.5), 62, F), door=((.8, -12.6, 1.7), (-.1, -6, 1.9), 55, (-.2, -.8, .5)), yard=((30, 42, 22), (0, 0, 11), 50, B), balcony=((9, 19, 6), (3, 6, 9.5), 48, B), roof=((-28, -30, 44), (-3, 0, 25), 45, F), gable=((38, -22, 9), (20, -2, 11), 55, (.75, -.5, .6)))
if os.environ.get("SET") == "tower": VIEWS = dict(street=((-46, -62, 26), (0, 0, 20.5), 54, F), walk=((-15, -22, 1.8), (-1, -5, 12), 66, F), door=((-1.2, -14.2, 1.7), (-.1, -7, 1.9), 55, (-.2, -.8, .5)), yard=((44, 58, 28), (0, 0, 20.5), 54, B), balcony=((-2, 24, 9), (-6, 9, 12), 48, B), roof=((-26, -30, 62), (0, 0, 39), 40, F), gable=((46, -14, 12), (8, -2, 19), 55, (.75, -.5, .6)))
for d in (60, 130, 260): VIEWS["far%d" % d] = ((-.55*d, -.8*d, .25*d), (0, 0, 14), 50 if d < 100 else 26 if d < 200 else 14, F)
def scene(path):
    bpy.ops.wm.read_factory_settings(use_empty=True); bpy.ops.import_scene.gltf(filepath=path); sc = bpy.context.scene; sc.render.engine = "BLENDER_EEVEE"; sc.eevee.use_raytracing = True; sc.eevee.use_shadows = True; sc.eevee.taa_render_samples = 32
    for m in bpy.data.materials:                                    # daylight: no window glow
        if m.use_nodes and "Principled BSDF" in m.node_tree.nodes: m.node_tree.nodes["Principled BSDF"].inputs["Emission Strength"].default_value = 0
    sc.render.resolution_x, sc.render.resolution_y = 1200, 800; sc.view_settings.view_transform = "AgX"; sc.view_settings.look = "AgX - Medium High Contrast"; sc.view_settings.exposure = .55
    w = bpy.data.worlds.new("w"); sc.world = w; w.use_nodes = True; b = w.node_tree.nodes["Background"]; b.inputs[0].default_value = (.55, .68, .9, 1); b.inputs[1].default_value = .75
    bpy.ops.mesh.primitive_plane_add(size=800); g = bpy.context.object; m = bpy.data.materials.new("g"); m.use_nodes = True; m.node_tree.nodes["Principled BSDF"].inputs[0].default_value = (.10, .14, .05, 1); m.node_tree.nodes["Principled BSDF"].inputs["Roughness"].default_value = 1; g.data.materials.append(m)
    L = bpy.data.lights.new("s", "SUN"); L.energy = 3.6; L.angle = .009; L.color = (1, .95, .86); s = bpy.data.objects.new("s", L); sc.collection.objects.link(s); c = bpy.data.cameras.new("c"); cam = bpy.data.objects.new("c", c); sc.collection.objects.link(cam); sc.camera = cam; return sc, c, cam, s
for name, path in files:
    sc, c, cam, s = scene(path)
    for v, (p, t, fov, sun) in VIEWS.items():
        if only and v not in only: continue
        cam.location = p; cam.rotation_euler = (V(t)-V(p)).to_track_quat("-Z", "Y").to_euler(); c.angle = math.radians(fov); s.rotation_euler = V(sun).to_track_quat("Z", "Y").to_euler()
        sc.render.image_settings.file_format = "JPEG"; sc.render.image_settings.quality = 93; sc.render.filepath = f"{OUT}/{name}_{v}.jpg"; bpy.ops.render.render(write_still=True)
