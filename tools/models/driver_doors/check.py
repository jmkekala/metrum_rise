# SPDX-License-Identifier: GPL-3.0-or-later
from work import *
ms=list(readmesh(dest));j=json.load(open('out/hinges.json'))[path.split('/')[1]]
h=[j['x'],j['z']]
w=[1.96,2.48,2.48,2.93,2.29][i]
center=[h[0]-.12,(j['lower_y']+j['upper_y'])/2,h[1]-w*.23]
render(ms,h,-.16,center,w,True,1280,920).save('src/door_work/inspection/row%d.png'%(i+5))
for (a,f),(b,g) in zip(meshes,ms):
 assert np.all(b[g,12]==b[g[:,0],12,None])
 for k in np.unique(a[:,12]):
  if k:
   assert np.array_equal(a[f[a[f[:,0],12]==k]],b[g[b[g[:,0],12]==k]])
 print(i,len(f),len(g),(b[g[:,0],12]==25).sum())
