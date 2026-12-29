# SPDX-License-Identifier: GPL-3.0-or-later
from work import *
original=doc
ms=list(readmesh('src/door_work/inspection/tmp/ambulance_closeup.glb'))
for (a,f),(b,h) in zip(meshes,ms):
 print(a.shape,b.shape,f.shape,h.shape)
 for col in [slice(0,12),slice(13,16)]:
  print(np.max(abs(a[f,col]-b[h,col])))
 print(np.unique(b[:,12],return_counts=True))
import work
work.doc=original
a,f=ms[0];b=Build(a,f)
b.box(.12,.89,.81,1.008,1.836,1.94,cell(a,5))
b.box(.864,.966,.408,.515,.406,1.466,cell(a,23))
b.box(.865,.939,.954,1.012,.639,1.283,cell(a,0),25)
b.box(.884,.939,1.144,1.204,1.025,1.267,cell(a,4),25)
b.box(.879,.885,1.172,1.19,1.046,1.24,cell(a,17),25)
ms[0]=b.done()
save(ms,(1.,1.812),(.88,1.35,1.11),2.93)
