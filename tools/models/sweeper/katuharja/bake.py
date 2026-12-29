# SPDX-License-Identifier: GPL-3.0-or-later
"""Pictures of the close-up for the normal tiers' atlas. Blender -b ../sweeper_closeup.blend -P bake.py"""
import bpy, os, math, sys
from mathutils import Vector as V
H = os.path.dirname(os.path.abspath(__file__)); os.makedirs(H+"/bake", exist_ok=True); sys.path.insert(0, H); sys.dont_write_bytecode = True
from atlas import VIEWS
S = bpy.context.scene; DY = S["shift_y"]
for m in bpy.data.materials:                                           # unlit colour with soft contact shade, or roughness and metal
    if not m.use_nodes or "Principled BSDF" not in m.node_tree.nodes: continue
    n, l = m.node_tree.nodes, m.node_tree.links; b = n["Principled BSDF"]; o = n["Material Output"]; e = n.new("ShaderNodeEmission"); e.name = "E"; mx = n.new("ShaderNodeMix"); mx.data_type = "RGBA"; mx.blend_type = "MULTIPLY"; mx.inputs["Factor"].default_value = 1; mx.name = "AOMIX"
    ao = n.new("ShaderNodeAmbientOcclusion"); ao.inputs["Distance"].default_value = .12; r = n.new("ShaderNodeMapRange"); r.inputs["To Min"].default_value = .35; l.new(ao.outputs["AO"], r.inputs[0]); q = n.new("ShaderNodeCombineColor"); q.name = "ORM"; q.inputs[0].default_value = 1
    if m.name.startswith("glass_clear"): mx.inputs["A"].default_value = (.036, .044, .050, 1)
    elif m.name.startswith("glass"): mx.inputs["A"].default_value = (.5, .5, .5, 1)
    elif b.inputs["Base Color"].is_linked: l.new(b.inputs["Base Color"].links[0].from_socket, mx.inputs["A"])
    else: mx.inputs["A"].default_value = b.inputs["Base Color"].default_value
    l.new(r.outputs[0], mx.inputs["B"]); l.new(mx.outputs["Result"], e.inputs[0])
    ro = b.inputs["Roughness"]; q.inputs[2].default_value = b.inputs["Metallic"].default_value; q.inputs[1].default_value = .08 if m.name.startswith("glass_clear") else ro.default_value
    if ro.is_linked: l.new(ro.links[0].from_socket, q.inputs[1])
    if m.name == "glass_cover": t = n.new("ShaderNodeBsdfTransparent"); l.new(t.outputs[0], o.inputs[0]); m["skip"] = 1
    else: l.new(e.outputs[0], o.inputs[0])
f = bpy.data.objects["cab_fittings"].data; import bmesh; bm = bmesh.new(); bm.from_mesh(f); bmesh.ops.delete(bm, geom=[x for x in bm.faces if abs(x.calc_center_median().x) > .69 and x.calc_center_median().z > 1.2 or x.calc_center_median().x and abs(x.calc_center_median().x) > .45 and x.calc_center_median().z > 1.25], context="FACES"); bm.to_mesh(f)
cam = bpy.data.objects.new("bake", bpy.data.cameras.new("bake")); S.collection.objects.link(cam); S.camera = cam; cam.data.type = "ORTHO"; cam.data.clip_end = 50
S.render.engine = "CYCLES"; S.cycles.samples = 48; S.cycles.use_denoising = False; S.render.film_transparent = True; S.render.image_settings.file_format = "PNG"; S.render.image_settings.color_mode = "RGBA"; S.render.resolution_percentage = 100; S.cycles.transparent_max_bounces = 16
if S.world: S.world = None
for kind in ("albedo", "orm"):
    for m in bpy.data.materials:
        if m.use_nodes and "E" in m.node_tree.nodes: nt = m.node_tree; nt.links.new(nt.nodes["AOMIX"].outputs["Result"] if kind == "albedo" else nt.nodes["ORM"].outputs[0], nt.nodes["E"].inputs[0])
    S.view_settings.view_transform = "Standard" if kind == "albedo" else "Raw"; S.cycles.samples = 48 if kind == "albedo" else 16
    for nm, (w, h, look, up, mid, wide, keep) in VIEWS.items():
        d = V(look); mid = V(mid)+V((0, DY, 0)); cam.matrix_world = d.to_track_quat("-Z", "Y").to_matrix().to_4x4(); z = -d; x = V(up).cross(z).normalized(); from_ = mid-d*10
        from mathutils import Matrix
        cam.matrix_world = Matrix.Translation(from_) @ Matrix((x, V(up), z)).transposed().to_4x4(); S.render.resolution_x, S.render.resolution_y = w, h; cam.data.ortho_scale = wide if w >= h else wide*h/w
        for o in bpy.data.objects:
            if o.type == "MESH": o.hide_render = not keep(o.name)
        S.render.filepath = H+"/bake/%s_%s.png" % (nm, kind); bpy.ops.render.render(write_still=True)
