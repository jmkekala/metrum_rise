# SPDX-License-Identifier: GPL-3.0-or-later
"""Ambulance stills from the exported files, first draft's cameras. Args after --: front side drive rear heli lods."""
import bpy, sys, os, math
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE+"/../estate"); sys.dont_write_bytecode = True
from meshkit import *
OUT = HERE+"/look/"; q = sys.argv[sys.argv.index("--")+1:]; bpy.ops.wm.read_factory_settings(use_empty=True)
C = load(HERE+"/closeup/ambulanssi_ela_closeup.glb"); 
for m in bpy.data.materials:                                         # the id bytes in COLOR_0 are data, not a tint
    if not m.use_nodes: continue
    for n in [n for n in m.node_tree.nodes if n.type in ("VERTEX_COLOR", "ATTRIBUTE")]:
        for l in list(n.outputs[0].links):
            mix = l.to_node; keep = next((i for i in mix.inputs if i.enabled and i != l.to_socket and i.type == "RGBA"), None); out = [k for o_ in mix.outputs for k in o_.links]
            for k in out:
                if keep and keep.links: m.node_tree.links.new(keep.links[0].from_socket, k.to_socket)
                elif keep: v = keep.default_value[:]; m.node_tree.links.remove(k); k_ = k
            if keep and not keep.links:
                b = m.node_tree.nodes.get("Principled BSDF"); b.inputs["Base Color"].default_value = v
g0 = Mesh("ground"); g0.face([(-80,-80,0),(80,-80,0),(80,80,0),(-80,80,0)], mat("asphalt", (92, 93, 95), .9)); g0.build()
setup(1600, 1000, 96, sun=(math.radians(48), 0, math.radians(50))); O = bpy.data.objects
if "front" in q: shot(OUT+"ambulance_front.jpg", (4.3, -6.6, 1.9), (0, -.35, 1.15), 42)
if "side" in q: shot(OUT+"ambulance_side.jpg", (11.5, 0, 1.5), (0, 0, 1.25), 58)
if "heli" in q:
    h = load(HERE+"/../../../godot/assets/models/helicopter/helicopter.glb", (-4.6, 2.2, 0), 0); shot(OUT+"ambulance_beside_helicopter.jpg", (6.2, -11.5, 2.6), (-2.2, 0, 1.4), 38); h.location.x = 200
O["sun"].rotation_euler.z = math.radians(-150)
if "drive" in q:
    e = load(HERE+"/../../../godot/bootstrap/mods/vehicles/assets/vehicle.civil.estate_compact/estate_compact_lod0.glb", (3.4, .4, 0), 0); shot(OUT+"ambulance_drive_distance.jpg", (.9, 9.2, 3.0), (1.2, -2, 1.1), 26); e.location.x = 100
if "rear" in q:
    for n, a in (("door_rear_left", -100), ("door_rear_right", 100)): o = O[n]; o.rotation_mode = "XYZ"; o.rotation_euler.z += math.radians(a)
    d = O["door_side_right"]; d.location += V((-.075, 1.22, 0)); shot(OUT+"ambulance_rear_open.jpg", (-2.7, 8.3, 2.05), (-.25, 1.0, 1.2), 42)
if "lods" in q:
    C.location.x = 300; O["sun"].rotation_euler.z = math.radians(50); E = HERE+"/ambulanssi_ela/export/ambulanssi_ela"
    for i in range(4):
        old = set(bpy.data.materials); load("%s_lod%d.glb" % (E, i), (-6+i*4, 0, 0))
        for m in set(bpy.data.materials)-old:
            for n in m.node_tree.nodes:
                if n.type == "TEX_IMAGE" and "albedo" in n.image.filepath+n.image.name: n.image = bpy.data.images.load(E+"_albedo_ambulance.png", check_existing=True)
            b = next(n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED"); t = next(n for n in m.node_tree.nodes if n.type == "TEX_IMAGE" and "albedo" in n.image.filepath); m.node_tree.links.new(t.outputs["Color"], b.inputs["Base Color"])
    shot(OUT+"ambulance_detail_levels.jpg", (6, -16, 3.6), (0, 0, 1.0), 40); shot(OUT+"ambulance_detail_levels_back.jpg", (-9, 15, 3.6), (0, 0, 1.0), 40)
if "preview" in q:                                                   # studio view of the normal model, for the facts file
    C.location.x = 300; O["sun"].rotation_euler.z = math.radians(50); E = HERE+"/ambulanssi_ela/export/ambulanssi_ela"; old = set(bpy.data.materials); load(E+"_lod0.glb", (0, 0, 0))
    for m in set(bpy.data.materials)-old:
        b = next(n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED"); t = next(n for n in m.node_tree.nodes if n.type == "TEX_IMAGE" and "albedo" in n.image.filepath+n.image.name)
        t.image = bpy.data.images.load(E+"_albedo_ambulance.png", check_existing=True); m.node_tree.links.new(t.outputs["Color"], b.inputs["Base Color"])
    bpy.context.scene.render.resolution_x = bpy.context.scene.render.resolution_y = 1024;
    shot(HERE+"/ambulanssi_ela/preview.jpg", (6.2, -8.4, 3.0), (0, 0, 1.1), 40)
