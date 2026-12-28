# SPDX-License-Identifier: GPL-3.0-or-later
import glob,os,sys
exec(open('tools/driven_closeup.py').read().rsplit('\nmain()',1)[0])
from scipy.sparse import coo_matrix
from scipy.sparse.csgraph import connected_components
i=int(sys.argv[1])
path=glob.glob('shipped/*'+['compact','rigid*','garbage*','*ela','*harja'][i]+'/*.glb')[0] if not i in [1,2] else glob.glob('shipped/*'+['','rigid','garbage'][i]+'*/*.glb')[0]
dest='out'+path[7:]
os.makedirs(os.path.dirname(dest),exist_ok=True)
tex=np.array(Image.open(path[:-4]+'_albedo.png'))
def readmesh(p):
 global doc
 doc,data=read(p)
 for pr in doc['meshes'][0]['primitives']:
  yield np.hstack([accessor(doc,data,k) for k in pr['attributes'].values()]),accessor(doc,data,pr['indices']).reshape(-1,3)
meshes=list(readmesh(path))
def groups(a,f):
 v=a[:,:3]
 _,w=np.unique(np.round(v,5),axis=0,return_inverse=True)
 x=w.reshape(-1)[f]
 g=coo_matrix((np.ones(x.size),(x.ravel(),np.roll(x,1,1).ravel())),shape=(x.max()+1,)*2)
 l=connected_components(g,directed=False)[1][x[:,0]]
 _,idx=np.unique(l,return_index=True)
 ids=np.zeros(l.max()+1,int);ids[l[np.sort(idx)]]=np.arange(len(idx))
 return ids[l]
def report(a,f,test):
 g=groups(a,f)
 for j in np.unique(g):
  h=f[g==j];p=a[h.ravel()];u=p[:,:3];l=u.min(0);r=u.max(0);x,y,z=l;X,Y,Z=r
  if test(x,y,z,X,Y,Z,p[0,12]):
   print(j,len(h),*np.round(np.r_[l,r]*1000).astype(int),'/',' '.join(map(str,np.unique(p[:,12]).astype(int))),np.unique(((p[:,10]*tex.shape[0]//16)%8+8*((p[:,11]*tex.shape[0]//16)%8)).astype(int))[:12])
import ctypes as ct
draw=ct.CDLL('src/door_work/inspection/raster.dylib').draw
def render(ms,hinge,angle,center,width,opened=False,w=810,h=660):
 d=np.array([1,.21,angle]);d/=np.linalg.norm(d);r=np.cross([0,1,0],d);r/=np.linalg.norm(r)
 mat=np.stack([r,np.cross(r,d),d]).T
 pic=np.full((h,w,3),[194,204,211],np.float32);dep=np.full((h,w),-1e5,np.float32)
 for glass,(a,f) in enumerate(ms):
  v=a[:,:3].copy();n=a[:,3:6].copy()
  if opened:
   c,s=np.cos(1.1),np.sin(1.1);rot=np.array([[c,0,s],[0,1,0],[-s,0,c]])
   m=a[:,12]==25;o=[hinge[0],0,hinge[1]]
   v[m]=(v[m]-o)@rot+o;n[m]=n[m]@rot
  uv=(a[:,10:12]*len(tex)).astype(int)%len(tex)
  col=tex[uv[:,1],uv[:,0]].astype(float)
  col[a[:,14]>127,:3]*=[.32,.56,.77]
  light=np.clip(.69+n@[.22,.39,.17]+.16*abs(n@d),.38,1.3)
  rgb=col[:,:3]*light[:,None]+5
  if glass:rgb=rgb*.7+np.array([55,61,65])
  pos=(v-center)@mat*w/width+[w/2,h/2,0]
  data=np.ascontiguousarray(np.c_[pos,rgb,col[:,3]/255 if glass else np.ones(len(a))][f],np.float32)
  draw(w,h,ct.c_void_p(pic.ctypes.data),ct.c_void_p(dep.ctypes.data),len(f),ct.c_void_p(data.ctypes.data),glass)
 return Image.fromarray(pic.clip(0,255).astype('uint8')).resize((w//2,h//2),Image.Resampling.LANCZOS)
def save(ms,hinge,center,width):
 out=bytearray()
 for pr,(a,f) in zip(doc['meshes'][0]['primitives'],ms):
  for k,b in zip([*pr['attributes'].values(),pr['indices']],[a[:,:3],a[:,3:6],a[:,6:10],a[:,10:12],a[:,12:],f.reshape(-1,1)]):
   ac=doc['accessors'][k];b=b.astype(TYPES[ac['componentType']])
   if 'min' in ac:ac.update(min=b.min(0).tolist(),max=b.max(0).tolist())
   ac['count']=len(b);doc['bufferViews'][ac['bufferView']].update(byteOffset=len(out),byteLength=b.nbytes);out.extend(b.tobytes())
 doc['buffers'][0]['byteLength']=len(out)
 t=json.dumps(doc,separators=(',',':')).encode();t+=b' '*(-len(t)%4)
 open(dest,'wb').write(struct.pack('<5I',0x46546c67,2,28+len(t)+len(out),len(t),0x4e4f534a)+t+struct.pack('<2I',len(out),0x004e4942)+out)
 ms=list(readmesh(dest))
 v=np.vstack([a[a[:,12]==25,:3] for a,f in ms])
 print(v.min(0),v.max(0),[sum(len(f) for a,f in m) for m in (meshes,ms)])
 j='out/hinges.json';info=json.load(open(j)) if os.path.isfile(j) else {}
 info[path.split('/')[1]]=dict(x=hinge[0],z=hinge[1],lower_y=float(v[:,1].min()),upper_y=float(v[:,1].max()))
 json.dump(info,open(j,'w'),indent=2)
 row=Image.new('RGB',(4*560,440))
 for k,ang in enumerate([.34,.34,.16,-1.32]):
  cen=np.array(center)+([width*.135,0,width*.055] if k>=2 else np.zeros(3))
  row.paste(render(ms if k else meshes,hinge,ang,cen,width,k>=2,1120,880),(560*k,0))
 row.save('src/door_work/inspection/row%d.png'%i)
def tag(a,f,m):
 idx=np.unique(f[m]);dup=np.intersect1d(idx,f[~m]);b=np.vstack([a,a[dup]]);b[idx,12]=25
 remap=np.arange(len(a));remap[dup]=len(a)+np.arange(len(dup));h=f.copy();h[~m]=remap[h[~m]]
 return b,h
def split(a,f,m,planes):
 # intersect selected triangles with convex half spaces
 points=list(a);faces=[];flags=[]
 def emit(poly,b):
  for j in range(2,len(poly)):
   faces.append([poly[0],poly[j-1],poly[j]]);flags.append(b)
 for tri in f[m]:
  poly=list(tri)
  for axis,val,sign in planes:
   inside=[];outside=[]
   for j,q in enumerate(poly):
    p=poly[j-1];d=(points[p][axis]-val)*sign;e=(points[q][axis]-val)*sign
    if d*e<0:
     v=points[p]+d/(d-e)*(points[q]-points[p]);v[axis]=val;v[12:]=points[p][12:]
     inside.append(len(points));outside.append(len(points));points.append(v)
    if e>=0:inside.append(q)
    if e<=0:outside.append(q)
   if len(inside)<3:emit(poly,False);poly=[];break
   emit(outside,False);poly=inside
  emit(poly,True)
 return tag(np.array(points),np.vstack([f[~m],faces]),np.r_[np.zeros((~m).sum(),bool),flags].astype(bool))
class Build:
 def __init__(self,a,f):
  self.a=a;self.f=f;self.v=[];self.h=[]
 def face(self,poly,mat,part=0):
  p=np.array(poly,float)
  for j in range(2,len(p)):
   q=p[[0,j-1,j]];n=np.cross(q[1]-q[0],q[2]-q[0])
   if np.linalg.norm(n)<1e-10:continue
   n/=np.linalg.norm(n);t=np.cross([0,1,0] if abs(n[1])<.9 else [1,0,0],n);t/=np.linalg.norm(t)
   self.h.append(np.arange(3)+len(self.v)+len(self.a))
   for pt in q:self.v.append(np.r_[pt,n,t,1,mat[10:12],part,0,mat[14],255])
 def loft(self,rows,mat,part=0):
  # rings CCW as seen from end
  self.face(rows[0][::-1],mat,part);self.face(rows[-1],mat,part)
  for a,b in zip(rows,rows[1:]):
   for j in range(len(a)):self.face([a[j-1],a[j],b[j],b[j-1]],mat,part)
 def box(self,x,X,y,Y,z,Z,mat,part=0):
  self.loft([[(x,y,k),(X,y,k),(X,Y,k),(x,Y,k)] for k in (z,Z)],mat,part)
 def done(self):return np.vstack([self.a,self.v]),np.vstack([self.f,self.h])
def cell(a,k):
 return a[np.where(np.all(np.isclose(a[:,10:12],1-(128-16*(np.array([k%8,k//8])+.5))/len(tex)),1))[0][0]]
