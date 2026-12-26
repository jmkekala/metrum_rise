# SPDX-License-Identifier: GPL-3.0-or-later
# LAST STEPS: bake the normals, count, save (run by truck.py)
view = bpy.context.view_layer
view.update()
deps = bpy.context.evaluated_depsgraph_get()
for o in [o for o in bpy.data.objects if o.type == "MESH" and o.modifiers]:
    baked = bpy.data.meshes.new_from_object(
        o.evaluated_get(deps), preserve_all_data_layers=True, depsgraph=deps)
    o.modifiers.clear()
    o.data = baked

if "--whole" not in sys.argv:
    with open(os.path.join(HERE, "trim.py")) as source:
        exec(compile(source.read(), "trim.py", "exec"))

total = 0
low, high = np.full(3, 1e9), np.full(3, -1e9)
used = set()
for o in sorted(bpy.data.objects, key=lambda o: o.name):
    if o.type != "MESH":
        continue
    o.data.calc_loop_triangles()
    count = len(o.data.loop_triangles)
    total += count
    co = np.empty(len(o.data.vertices) * 3)
    o.data.vertices.foreach_get("co", co)
    co = co.reshape(-1, 3)
    low, high = np.minimum(low, co.min(0)), np.maximum(high, co.max(0))
    slots = {p.material_index for p in o.data.polygons}
    used |= {o.data.materials[i].name for i in slots}
    print("  %-26s %7d" % (o.name, count))
print("TRIS", total)
print("BOUNDS", low.round(3), high.round(3))
print("MATERIALS", len(used), sorted(used))
bpy.ops.wm.save_as_mainfile(
    filepath=os.path.join(HERE, "truck_closeup.blend"), compress=False)
print("BY LINE", sorted(COUNT.items(), key=lambda kv: -kv[1])[:26])
