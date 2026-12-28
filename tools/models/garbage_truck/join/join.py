# SPDX-License-Identifier: GPL-3.0-or-later
"""Puts the reduced bodies on the lorry's own frame, cab and wheels, tier by tier, and writes the asset."""
import json,struct,os,re,shutil,sys
import numpy as np
from PIL import Image
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from look0 import rd,A
N='garbage_truck_18t'; O=sys.argv[1]; os.makedirs(O,exist_ok=True)
col=json.load(open('colours.json')); s=lambda c:round(255*(12.92*c if c<=.0031308 else 1.055*c**(1/2.4)-.055))
mats=sorted({str(m) for k in range(3) for m in np.load('lod%d.npz'%k)['m']}); print(len(mats),'materials')
S=40; X0,Y0=4,690                                                      # squares where the cargo box's sides were
cell={m:(X0+(i%9)*S,Y0+(i//9)*S) for i,m in enumerate(mats)}
al=Image.open(A+'rigid_box_18t_albedo_plain.png').convert('RGBA'); orm=Image.open(A+'rigid_box_18t_orm.png').convert('RGB'); em=Image.open(A+'rigid_box_18t_emission.png').convert('RGB'); no=Image.open(A+'rigid_box_18t_normal.png').convert('RGB')
for m,(x,y) in cell.items():
    c,r,me=col[m]; b=(x,y,x+S,y+S); al.paste((*[s(v) for v in c[:3]],255),b); orm.paste((255,round(255*r[0]),round(255*me[0])),b); em.paste((0,0,0),b); no.paste((128,128,255),b)
al.convert(Image.open(A+'rigid_box_18t_albedo_plain.png').mode).save(O+f'/{N}_albedo_green.png',optimize=True); orm.save(O+f'/{N}_orm.png',optimize=True); em.save(O+f'/{N}_emission.png',optimize=True); no.save(O+f'/{N}_normal.png',optimize=True)
def body(k):
    if k<3: d=np.load('lod%d.npz'%k); return d['p'],d['n'],d['m']
    lo,hi=np.array([-1.25,1.05,-3.8]),np.array([1.25,3.55,1.95]); p,n=[],[]
    for ax in range(3):
        for sg in (0,1):
            u,v=(ax+1)%3,(ax+2)%3; q=np.zeros((4,3)); q[:,ax]=(lo,hi)[sg][ax]; q[:,u]=[lo[u],hi[u],hi[u],lo[u]]; q[:,v]=[lo[v],lo[v],hi[v],hi[v]]
            if not sg: q=q[::-1]
            e=np.zeros(3); e[ax]=1 if sg else -1; p+=[q[[0,1,2]],q[[0,2,3]]]; n+=[e,e]
    return np.array(p),np.array(n),np.array(['body_green']*12)
for k in range(4):
    a,f,j=rd(A+'rigid_box_18t_lod%d.glb'%k); P,NO,U,C=(a[x] for x in ('POSITION','NORMAL','TEXCOORD_0','COLOR_0')); c=P[f]
    gone=(C[f[:,0],0]==0)&(c[:,:,1].min(1)>.98)&(c[:,:,2].min(1)<1.9)
    if k==3: gone|=(C[f[:,0],0]==0)&(c[:,:,2].min(1)<-3.5)&(c[:,:,1].max(1)>3)
    f=f[~gone]; use,ix=np.unique(f,return_inverse=True); f=ix.reshape(-1,3); base=[P[use],NO[use],U[use],C[use]]
    p,n,m=body(k); uv=np.array([[(cell[str(x)][0]+S/2)/1024,(cell[str(x)][1]+S/2)/1024] for x in m])
    rows=np.hstack([p.reshape(-1,3),np.repeat(n,3,0),np.repeat(uv,3,0)]); rows,ix=np.unique(rows.round(4),axis=0,return_inverse=True); g=ix.reshape(-1,3)+len(use)
    P=np.vstack([base[0],rows[:,:3]]).astype('f4'); NO=np.vstack([base[1],rows[:,3:6]]).astype('f4'); U=np.vstack([base[2],rows[:,6:]]).astype('f4'); C=np.vstack([base[3],np.tile([0,0,0,255],(len(rows),1))]).astype('u1'); F=np.vstack([f,g]).astype('u4')
    out=bytearray(); vs=[]; ac=[]
    def put(x,t,ct,**kw):
        vs.append({'buffer':0,'byteOffset':len(out),'byteLength':x.nbytes}); ac.append({'bufferView':len(vs)-1,'componentType':ct,'count':len(x),'type':t,**kw}); out.extend(x.tobytes()); out.extend(b'\0'*(-len(out)%4)); return len(ac)-1
    at={'POSITION':put(P,'VEC3',5126,min=P.min(0).tolist(),max=P.max(0).tolist()),'NORMAL':put(NO,'VEC3',5126),'TEXCOORD_0':put(U,'VEC2',5126),'COLOR_0':put(C,'VEC4',5121,normalized=True)}
    ii=put(F.reshape(-1),'SCALAR',5125)
    d=dict(j); d.update(nodes=[{'mesh':0,'name':f'{N}_LOD{k}'}],meshes=[{'name':f'{N}_LOD{k}','primitives':[{'attributes':at,'indices':ii,'material':0}]}],accessors=ac,bufferViews=vs,buffers=[{'byteLength':len(out)}])
    d['materials'][0]['name']=N
    for im in d.get('images',[]): im['uri']=im['uri'].replace('rigid_box_18t',N).replace('albedo_plain','albedo_green')
    t=json.dumps(d,separators=(',',':')).encode(); t+=b' '*(-len(t)%4)
    open(O+f'/{N}_lod{k}.glb','wb').write(struct.pack('<III',0x46546C67,2,28+len(t)+len(out))+struct.pack('<II',len(t),0x4E4F534A)+t+struct.pack('<II',len(out),0x4E4942)+out)
    print(k,len(F),'gone',int(gone.sum()),P.min(0),P.max(0),d.get('images'))
t=open(A+'asset.toml').read(); t=t.replace('rigid_box_18t',N).replace('Rigid Box Truck','Garbage truck').replace('length_m = 7.9','length_m = 8.0').replace('width_m = 2.53','width_m = 2.55').replace('height_m = 3.7','height_m = 3.65').replace('seats = 2','seats = 2\nspawn_weight = 0.0')
bl=re.split(r'\n(?=\[)',t); bl=[b for b in bl if not('name = "haulier"' in b or 'group = "marker"' in b and 'position = "side"' in b or 'group = "marker"' in b and 'position = "rear"' in b or 'side = "rear"\nrow = "cargo"' in b)]
t='\n'.join(bl).replace('name = "plain"','name = "green"').replace('albedo_plain','albedo_green'); open(O+'/asset.toml','w').write(t.rstrip()+'\n')
