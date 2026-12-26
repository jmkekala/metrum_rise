# SPDX-License-Identifier: GPL-3.0-or-later
from work import *
d,b=read('src/truck/closeup/truck.glb')
def keys(p):
 return [tuple(sorted(map(bytes,t))) for t in np.rint(p*1e5).astype('i4')]
wanted=[[],[]]
for n in d['nodes']:
 if n['name'].startswith('cab_door_') and n['name'].endswith('left'):
  for pr in d['meshes'][n['mesh']]['primitives']:
   p=accessor(d,b,pr['attributes']['POSITION']).astype(float)
   wanted[d['materials'][pr['material']].get('alphaMode')=='BLEND'].extend(keys(p[accessor(d,b,pr['indices']).reshape(-1,3)]))
ms=[]
for (a,f),w in zip(meshes,wanted):
 s=set(w);m=np.array([k in s for k in keys(a[f,:3].astype(float))])
 print(len(w),m.sum());assert m.sum()==len(w) and (a[f[m],12]==0).all()
 # Fixed lower cab moulding extends past the hinge.
 if not ms:
  flags=groups(a,f[m])
  assert sum(flags==8)==5
  m[np.where(m)[0][flags==8]]=False
 ms.append(tag(a,f,m))
a,f=ms[0];b=Build(a,f);dark=a[np.where((tex[(a[:,11]*len(tex)).astype(int),(a[:,10]*len(tex)).astype(int),:3]==[58,60,64]).all(1))[0][0]]
src=f[(a[f[:,0],12]==25)&(a[f[:,0],14]==131)]
idx,inv=np.unique(src,return_inverse=True)
back=a[idx].copy();back[:,0]-=.032;back[:,3:9]*=-1;back[:,10:]=dark[10:];back[:,12]=25
b=Build(np.vstack([a,back]),np.vstack([f,inv.reshape(-1,3)[:,::-1]+len(a)]))
edges={}
for tri in src:
 for u,v in zip(tri,np.roll(tri,-1)):
  key=tuple(sorted((u,v)))
  if key in edges:del edges[key]
  else:edges[key]=(u,v)
for u,v in edges.values():
 p,q=a[[u,v],:3];dx=np.array([.032,0,0])
 b.face([q-dx*.54,p-dx*.54,p-dx,q-dx],cell(a,0),25)
b.box(.97,1.108,1.043,1.171,2.966,3.54,dark)
b.box(.92,1.09,1.16,1.42,3.59,3.64,dark)
b.box(1.05,1.111,1.158,1.178,2.58,3.52,dark)
b.loft([[(1.109,y,z),(1.142,y,z),(1.142,y,3.485),(1.109,y,3.485)] for y,z in [(1.058,2.983),(1.14,2.85),(1.193,2.69)]],dark,25)
b.box(.19,.254,1.165,1.402,2.65,3.62,dark)
b.box(.225,.959,1.282,1.339,3.627,3.671,dark)
ms[0]=b.done()
save(ms,(1.147,3.5),(1.08,1.79,3.02),2.48)
