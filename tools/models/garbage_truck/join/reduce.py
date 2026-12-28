# SPDX-License-Identifier: GPL-3.0-or-later
"""The garbage truck's body in three reduced versions. Blender -b --factory-startup -P reduce.py"""
import bpy, bmesh, numpy as np, os
H=os.path.dirname(os.path.abspath(__file__)); G=H+'/../glb/garbage_truck.glb'
KEEP=('body','tailgate','lifter','packer_slide','packer_blade','hydraulics')
# smallest loose part kept, triangles wanted
for k,(least,want) in enumerate(((.16,2600),(.45,800),(1.0,200))):
    bpy.ops.wm.read_factory_settings(use_empty=True); bpy.ops.import_scene.gltf(filepath=G)
    pts,nor,mats=[],[],[]
    obs=[o for o in bpy.data.objects if o.type=='MESH' and o.name in KEEP[:6 if k==0 else 3]]
    tot=0; done=[]
    for o in obs:
        me=o.data.copy(); me.transform(o.matrix_world); bm=bmesh.new(); bm.from_mesh(me); bmesh.ops.remove_doubles(bm,verts=bm.verts,dist=2e-4)
        seen=set(); kill=[]
        for v in bm.verts:
            if v in seen: continue
            st=[v]; seen.add(v); comp=[]
            while st:
                q=st.pop(); comp.append(q)
                for e in q.link_edges:
                    w=e.other_vert(q)
                    if w not in seen: seen.add(w); st.append(w)
            c=np.array([x.co for x in comp]); d=c.max(0)-c.min(0)
            if np.linalg.norm(d)<least or np.sort(d)[1]<least*.12: kill+=comp
        bmesh.ops.delete(bm,geom=kill,context='VERTS')
        bmesh.ops.dissolve_limit(bm,angle_limit=.09+.06*k,verts=bm.verts,edges=bm.edges,delimit={'MATERIAL'}); bmesh.ops.triangulate(bm,faces=bm.faces)
        me2=bpy.data.meshes.new('r'); bm.to_mesh(me2); [me2.materials.append(m) for m in me.materials]; n=bpy.data.objects.new('r_'+o.name,me2); bpy.context.scene.collection.objects.link(n); done.append(n); tot+=len(me2.polygons)
    r=min(1,want/max(tot,1)); print('LOD',k,'before',tot,'ratio',round(r,2))
    for n in done:
        if r<1: m=n.modifiers.new('d','DECIMATE'); m.ratio=r
        me=n.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh(); me.calc_loop_triangles()
        for t in me.loop_triangles:
            if t.area<1e-6: continue
            pts.append([tuple(me.vertices[i].co) for i in t.vertices]); nor.append(tuple(t.normal)); mats.append(me.materials[t.material_index].name.split('.')[0])
    p=np.array(pts); p=np.stack([p[...,0],p[...,2],-p[...,1]],-1); n=np.array(nor); n=np.stack([n[:,0],n[:,2],-n[:,1]],-1)
    np.savez(H+'/lod%d.npz'%k,p=p,n=n,m=np.array(mats)); print('LOD',k,len(p),p.reshape(-1,3).min(0),p.reshape(-1,3).max(0))
cols={m.name:list(m.node_tree.nodes['Principled BSDF'].inputs[i].default_value if i=='Base Color' else [m.node_tree.nodes['Principled BSDF'].inputs[i].default_value] for i in ('Base Color','Roughness','Metallic')) for m in bpy.data.materials if m.node_tree and 'Principled BSDF' in m.node_tree.nodes}
import json; json.dump({k:[list(x) for x in v] for k,v in cols.items()},open(H+'/colours.json','w'))
