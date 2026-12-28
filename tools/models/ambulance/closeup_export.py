# SPDX-License-Identifier: GPL-3.0-or-later
"""Close-up ambulance as one GLB with named parts. Run: Blender -b ambulance_closeup.blend -P closeup_export.py"""
import bpy, os, json, struct, math
HERE = os.path.dirname(os.path.abspath(__file__)); OUT = HERE+"/closeup/ambulanssi_ela_closeup.glb"; os.makedirs(HERE+"/closeup", exist_ok=True)
D = bpy.data; body = [o for o in D.objects if o.type == "MESH" and o.name not in ("ground",)]
# glass and beacons leave their panels and become parts of their own; those on a door follow the door
def kind(m):
    n = m.name
    if n.startswith("beacon_blue"): return "beacon"
    if n.startswith("glass_"): return "glass"
    if n == "lens_clear": return "headlamp_cover"
for o in list(body):
    ks = {i: kind(s.material) for i, s in enumerate(o.material_slots) if s.material}
    for k in sorted({v for v in ks.values() if v}):
        me = o.data.copy(); c = o.copy(); c.data = me; c.name = k+"_"+o.name; c.parent = None; bpy.context.scene.collection.objects.link(c)
        import bmesh
        for tgt, keep in ((me, True), (o.data, False)):
            bm = bmesh.new(); bm.from_mesh(tgt); bmesh.ops.delete(bm, geom=[f for f in bm.faces if (ks.get(f.material_index) == k) != keep], context="FACES"); bm.to_mesh(tgt); bm.free()
        bpy.context.view_layer.update(); w = o.matrix_world.copy(); c.parent = o; c.matrix_world = w
for m in D.materials:                                                # plain see-through glass, no transmission extension
    if not m.use_nodes or kind(m) not in ("glass", "headlamp_cover"): continue
    b = m.node_tree.nodes["Principled BSDF"]; b.inputs["Transmission Weight"].default_value = 0; fr = "frosted" in m.name; gls = "glass" in m.name; b.inputs["Alpha"].default_value = .82 if fr else (.42 if gls else .10)
    if gls and not fr: b.inputs["Base Color"].default_value = (.018, .030, .042, 1); b.inputs["Roughness"].default_value = .04
    if fr: b.inputs["Base Color"].default_value = (.17, .21, .225, 1); b.inputs["Roughness"].default_value = .18
    m.surface_render_method = "BLENDED"
for o in D.objects: o.select_set(o.type == "MESH" and o.name != "ground")
bpy.ops.export_scene.gltf(filepath=OUT, export_format="GLB", use_selection=True, export_yup=True, export_vertex_color="ACTIVE", export_active_vertex_color_when_no_material=True, export_lights=False, export_cameras=False)
# ids as exact bytes, as in the normal model
d = open(OUT, "rb").read(); n = struct.unpack_from("<I", d, 12)[0]; j = json.loads(d[20:20+n]); buf = bytearray(d[28+n:]); tris = {}
for m in j["meshes"]:
    for p in m["primitives"]:
        tris[m["name"]] = tris.get(m["name"], 0)+j["accessors"][p["indices"]]["count"]//3; c = p["attributes"].get("COLOR_0")
        if c is None: continue
        a = j["accessors"][c]; v = j["bufferViews"][a["bufferView"]]
        if a["componentType"] != 5123: continue
        o = v.get("byteOffset", 0)+a.get("byteOffset", 0); w = 4 if a["type"] == "VEC4" else 3; st = v.get("byteStride", 2*w); nb = bytearray()
        for i in range(a["count"]):
            q = struct.unpack_from("<%dH" % w, buf, o+i*st); q = [x/257 for x in q]+([255] if w == 3 else []); assert all(abs(x-round(x)) < .26 for x in q), q; nb += bytes(round(x) for x in q)
        while len(buf) % 4: buf.append(0)
        j["bufferViews"].append(dict(buffer=0, byteOffset=len(buf), byteLength=len(nb), target=34962)); buf += nb; a.update(bufferView=len(j["bufferViews"])-1, componentType=5121, type="VEC4", normalized=True); a.pop("byteOffset", None)
j["buffers"][0]["byteLength"] = len(buf)
while len(buf) % 4: buf.append(0)
js = json.dumps(j, separators=(",", ":")).encode(); js += b" "*(-len(js) % 4)
open(OUT, "wb").write(struct.pack("<III", 0x46546C67, 2, 28+len(js)+len(buf))+struct.pack("<II", len(js), 0x4E4F534A)+js+struct.pack("<II", len(buf), 0x004E4942)+bytes(buf))
print("CLOSEUP", sum(tris.values()), "triangles", len(j["nodes"]), "nodes", sorted(x["name"] for x in j["nodes"]))
