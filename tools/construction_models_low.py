# SPDX-License-Identifier: GPL-3.0-or-later

"""The far versions of the things on a building site: the same models without their small pieces.
blender -b --factory-startup -P tools/construction_models_low.py, after construction_models.py"""
import bpy, bmesh, os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE); sys.dont_write_bytecode = True
import construction_models as K
for n, least in (("digger", .28), ("site_hut", .5), ("site_toilet", .5), ("site_skip", .5), ("site_timber", .15), ("site_bricks", .1), ("site_blocks", .1), ("site_lamp", .06), ("site_fence", 0)):
    for o in list(bpy.context.scene.objects): bpy.data.objects.remove(o)
    bpy.ops.import_scene.gltf(filepath=f"{K.OUT}/{n}.glb"); roots = [o for o in bpy.context.scene.objects if o.parent is None]
    if n == "site_fence":
        p = K.Part("fence_low"); [p.prof([(-.03, z-.03), (.03, z), (-.03, z+.03)], -1.72, 1.72, K.LGT, 0) for z in (.16, 1.1, 2.0)]; [p.rod((x, 0, .1), (x, 0, 2.05), .03, K.LGT, 3, False) for x in (-1.72, 1.72)]; p.box(-1.95, -1.55, -.35, .35, 0, .14, K.CON, 0); o = p.done(); bpy.data.objects.remove(roots[0]); roots = [o]
    elif n in ("site_bricks", "site_blocks", "site_timber"):
        t = {"site_bricks": (.96, 1.13, .13, .93, K.BRK), "site_blocks": (.97, 1.17, .13, .92, K.CON), "site_timber": (1.05, 4.2, .1, .47, K.WOD)}[n]; bpy.data.objects.remove(roots[0]); p = K.Part(n+"_low"); p.box(-t[0]/2, t[0]/2, -t[1]/2, t[1]/2, 0, t[2], K.WOD, 0); p.box(-t[0]/2, t[0]/2, -t[1]/2, t[1]/2, t[2], t[3], t[4], 0); roots = [p.done()]
    else:
        for o in [q for r in roots for q in [r]+r.children_recursive]:
            bm = bmesh.new(); bm.from_mesh(o.data); bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-5); seen = set(); drop = []
            for v in bm.verts:
                if v in seen: continue
                isle = [v]; seen.add(v)
                for q in isle:
                    for e in q.link_edges:
                        w = e.other_vert(q)
                        if w not in seen: seen.add(w); isle.append(w)
                d = sorted(max(q.co[i] for q in isle)-min(q.co[i] for q in isle) for i in range(3))
                if d[1] < least: drop += isle
            bmesh.ops.delete(bm, geom=drop, context="VERTS"); bm.to_mesh(o.data); bm.free()
        for o in [q for r in roots for q in r.children_recursive][::-1]:
            if not o.data.polygons and not o.children: bpy.data.objects.remove(o)
    K.export([o for o in bpy.context.scene.objects if o.parent is None], n+"_low")
