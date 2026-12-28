# SPDX-License-Identifier: GPL-3.0-or-later
# inspect final GLB buffers, including node translations
from collections import defaultdict
def exported(name):
 f='out/kiosk_'+name+'.glb';data=open(f,'rb').read();length=int.from_bytes(data[12:16],'little')
 d=json.loads(data[20:20+length]);b=data[28+length:]
 def get(i):
  a=d['accessors'][i];v=d['bufferViews'][a['bufferView']]
  return np.frombuffer(b,dtype='H' if a['componentType']==5123 else 'f',offset=v['byteOffset'],count=a['count']*dict(SCALAR=1,VEC2=2,VEC3=3)[a['type']]).reshape(a['count'],-1)
 tri=[];names=[]
 for node in d['nodes']:
  if 'mesh' not in node:continue
  for pr in d['meshes'][node['mesh']]['primitives']:
   idx=get(pr['indices']).reshape(-1,3)
   q=get(pr['attributes']['POSITION'])[idx]+V(node['translation'])
   normals=get(pr['attributes']['NORMAL'])[idx]
   cross=np.cross(q[:,1]-q[:,0],q[:,2]-q[:,0])
   assert (np.sum(cross*normals[:,0],axis=1)>0).all()
   tri.extend(q);names.extend([node['name']]*len(q))
 return V(tri),V(names)
def testplanes(q,names):
 norm=np.cross(q[:,1]-q[:,0],q[:,2]-q[:,0]);norm/=np.linalg.norm(norm,axis=1)[:,None]
 planes=defaultdict(list)
 for i,(t,n) in enumerate(zip(q,norm)):
  a=np.argmax(abs(n));n=n*np.sign(n[a]);planes[tuple(np.round([*n,t[0]@n],5))].append(i)
 bad=set()
 for key,L in planes.items():
  if len(L)<2:continue
  pts=np.delete(q[L],np.argmax(abs(V(key[:3]))),2)
  mn=pts.min(1);mx=pts.max(1)
  pairs=np.argwhere(np.triu(((mx[:,None,:]-mn>1e-6)&(mx-mn[:,None,:]>1e-6)).all(-1),1))
  if not len(pairs):continue
  a,b=pts[pairs[:,0]],pts[pairs[:,1]]
  e=np.concatenate([a-np.roll(a,1,1),b-np.roll(b,1,1)],axis=1)[:,:,::-1]*[1,-1]
  A=e@a.transpose(0,2,1);B=e@b.transpose(0,2,1)
  for i,j in pairs[((np.minimum(A.max(2),B.max(2))-np.maximum(A.min(2),B.min(2)))>1e-7).all(1)]:
   bad.add((str(names[L[i]]),str(names[L[j]]),str(np.round(key,4))))
 assert not bad,sorted(bad)
for name in counts:
 q,names=exported(name);p=q.reshape(-1,3)
 assert len(q)==counts[name][0]
 if name.startswith('lod'):
  testplanes(q,names)
  continue
 assert len(q)<=dict(outside=3000,inside=6000,closed=200)[name]
 testplanes(q,names)
 if name=='outside':
  assert (p.min(0)>=[-4.4,-.00001,-6.7]).all() and (p.max(0)<=[4.4,6,2.1]).all()
  for a,h in [(-2.795,-1.755),(-.425,1.175)]:
   mask=(q[:,:,0].min(1)<h)&(q[:,:,0].max(1)>a)&(q[:,:,2].max(1)>1.075)
   assert not mask.any(),names[mask]
 else:
  assert p[:,1].min()>=0 and p[:,1].max()<=2.84
  assert p[:,2].min()>-2.265
  assert not ((p[:,0]>-2.795)&(p[:,0]<-1.755)&(p[:,2]>.975)).any()
  bounds=[(-3.025,1.075),(1.175,1.075),(1.4046,1.0293),(1.5993,.8993),(1.7293,.7046),(1.775,.475),(1.775,-2.325),(-3.025,-2.325)]
  for (x,z),(X,Z) in zip(bounds,bounds[1:]+bounds[:1]):
   assert np.max((X-x)*(p[:,2]-z)-(Z-z)*(p[:,0]-x))<=0
  if name=='inside':
   for key,pos in stands.items():
    mask=((q.max(1)>V(pos)-[.3,-.00001,.3])&(q.min(1)<V(pos)+[.3,1.75,.3])).all(1)
    assert not mask.any(),(key,names[mask])
 print(name,'passed geometry bounds',flush=True)
