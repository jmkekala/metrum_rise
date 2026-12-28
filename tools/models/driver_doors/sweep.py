# SPDX-License-Identifier: GPL-3.0-or-later
from work import *
d,b=read('src/sweeper/closeup/katuharja.glb')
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
 ms.append(tag(a,f,m))
a,f=ms[0]
ms[0]=tag(a,f,groups(a,f)==2784)
save(ms,(.64,1.27),(.57,1.09,.73),2.29)
