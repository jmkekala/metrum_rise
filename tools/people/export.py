# SPDX-License-Identifier: GPL-3.0-or-later
"""Builds the people seen from near (docs/vehicles.md "People from near"), each a glb with one mesh,
its skeleton and its clips; nothing is taken from elsewhere:

    blender -b --factory-startup -P tools/people/export.py -- godot/assets/models/people

people.py puts a person together from body, head, hair and clothes; clips.py poses the walk, the run
and the rest. The game's side is godot/scripts/tools/walker_figure.gd, which knows the strides.
"""
import sys, os; sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bpy, bmesh; import numpy as np; from mathutils import Matrix, Quaternion
import trims; import people as PP; from people import SI, BONES; from body import PARENT, joints; from clips import clips
OUT = sys.argv[sys.argv.index("--")+1]
WHO = dict(man=("man", "jacket", "short", 1.5), woman=("woman", "coat", "tail", 1.41), officer=("man", "police", "short", 1.5), medic_man=("man", "work", "short", 1.5), medic_woman=("woman", "work", "tail", 1.41), bearer=("man", "suit", "short", 1.5), rider=("man", "rider", "swept", 1.5)); RUN, FPS = 3.1, 60


def loose(at, hem, piece, v):
    """How freely the wind moves vertex `v`, 0 to 1: a jacket's or coat's hem most, sleeves a little."""
    if o == "rider":
        x, y, z = at[v]
        if piece == SI["layer"] and abs(x) > .21: return .12*np.clip((1.41-z)/.16,0,1)
        if piece == SI["trousers"]: return .14*np.clip((.72-z)/.15,0,1)
        return 0.
    if piece != 1: return 0.
    x, _, up = at[v]
    if abs(x) > .27: return .22
    return float(max(np.clip(1-(up-hem)/.42, 0, 1)**1.6, .06))


for name, (who, o, h, stride) in WHO.items():
    bpy.ops.wm.read_factory_settings(use_empty=True); sc = bpy.context.scene; sc.render.fps = FPS; b = PP.BODIES[who](); b.size_shoe = {"man": 1., "woman": .93}[who]; p = PP.Person(b, PP.OUTFIT[who](b, o), h, hat=o == "police"); K = clips(b, stride, RUN if who == "man" else 2.9, civilian=name in ("man", "woman", "rider")); z = b.size
    if o == "rider": K.pop("carry", None)
    ar = bpy.data.armatures.new("skeleton"); rig = bpy.data.objects.new("skeleton", ar); sc.collection.objects.link(rig); bpy.context.view_layer.objects.active = rig; bpy.ops.object.mode_set(mode="EDIT"); J = joints(b)
    for n in BONES:
        e = ar.edit_bones.new(n.replace(".", "_")); e.head = J[n]*z; e.tail = J[n]*z+np.array([0, .08, 0]); e.roll = 0
        if PARENT.get(n): e.parent = ar.edit_bones[PARENT[n].replace(".", "_")]
    bpy.ops.object.mode_set(mode="OBJECT"); assert all((ar.bones[n.replace(".", "_")].matrix_local.to_3x3()-Matrix.Identity(3)).median_scale < 1e-4 for n in BONES)
    me = bpy.data.meshes.new(name); me.from_pydata([tuple(map(float, v*z)) for v in p.P], [], [tuple(q) for q in p.F]); ob = bpy.data.objects.new(name, me); sc.collection.objects.link(ob); me.polygons.foreach_set("use_smooth", [True]*len(me.polygons)); me.set_sharp_from_angle(angle=np.radians(60))
    c = me.color_attributes.new("tint", "FLOAT_COLOR", "POINT"); t = np.ones((len(p.P), 4)); t[:, :3] = np.clip(p.C, 0, 1); c.data.foreach_set("color", t.ravel()); me.color_attributes.active_color = c; me.color_attributes.render_color_index = 0
    uv = me.uv_layers.new(name="slot"); at = np.array([v*z for v in p.P])
    hem = min(at[v][2] for f, s in zip(me.polygons, p.S) if int(s) == 1 for v in f.vertices if abs(at[v][0]) < .2)
    for f, s in zip(me.polygons, p.S):
        # glTF counts v from the top, so the game reads how loose a vertex hangs.
        for l, v in zip(f.loop_indices, f.vertices): uv.data[l].uv = ((int(s)+.5)/16, 1-loose(at, hem, int(s), v))
    m = bpy.data.materials.new("cloth"); me.materials.append(m)
    if o in ("police", "rider"):
        ob.shape_key_add(name="Basis"); k = ob.shape_key_add(name="shout"); k.data.foreach_set("co", ((p.P+p.shout)*z).astype("f4").ravel())
        if o == "rider": k.value = 0.0
    for j, n in enumerate(BONES):
        g = ob.vertex_groups.new(name=n.replace(".", "_"))
        for v in np.where(p.W[:, j] > .01)[0]: g.add([int(v)], float(p.W[v, j]), "REPLACE")
    d = ob.modifiers.new("rig", "ARMATURE"); d.object = rig; ob.parent = rig; rig.animation_data_create()
    for cn, (L, secs, *once) in K.items():
        act = bpy.data.actions.new(cn); rig.animation_data.action = act; n = len(L); last = {}
        for i in range(n if once else n+1 if n > 1 else 2):
            R, mv = L[i % n]
            for bn in BONES:
                pb = rig.pose.bones[bn.replace(".", "_")]; pb.rotation_mode = "QUATERNION"; q = Matrix(R.get(bn, np.eye(3)).tolist()).to_quaternion()
                if bn in last and q.dot(last[bn]) < 0: q.negate()
                last[bn] = q; pb.rotation_quaternion = q; pb.keyframe_insert("rotation_quaternion", frame=i)
            pb = rig.pose.bones["hips"]; pb.location = [float(v)*z for v in mv]; pb.keyframe_insert("location", frame=i)
        tr = rig.animation_data.nla_tracks.new(); tr.name = cn; tr.strips.new(cn, 0, act).name = cn; rig.animation_data.action = None
        tr.mute = False
    bpy.ops.export_scene.gltf(filepath=OUT+"/"+name+".glb", export_format="GLB", export_yup=True, export_animations=True, export_animation_mode="NLA_TRACKS", export_force_sampling=True, export_frame_range=False, export_optimize_animation_size=False, export_vertex_color="ACTIVE", export_all_vertex_colors=False, export_materials="EXPORT", export_morph=True, export_morph_normal=True, export_skins=True, export_influence_nb=4, export_def_bones=False)
    if o != "rider": trims.lay(OUT+"/"+name+".glb")
    print("INFO made", name, p.tris(), len(p.P), os.path.getsize(OUT+"/"+name+".glb"))
