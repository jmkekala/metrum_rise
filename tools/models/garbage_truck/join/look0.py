# SPDX-License-Identifier: GPL-3.0-or-later
import json,struct,numpy as np,sys
from PIL import Image,ImageDraw
import os
A=os.path.dirname(os.path.abspath(__file__))+'/../../../../godot/bootstrap/mods/vehicles/assets/vehicle.utility.rigid_box_18t/'
T={5121:np.uint8,5123:np.uint16,5125:np.uint32,5126:np.float32}; W={'SCALAR':1,'VEC2':2,'VEC3':3,'VEC4':4}
def rd(f):
    b=open(f,'rb').read(); n=struct.unpack('<I',b[12:16])[0]; j=json.loads(b[20:20+n]); d=b[28+n:]
    def ac(i):
        a=j['accessors'][i]; v=j['bufferViews'][a['bufferView']]; return np.frombuffer(d,T[a['componentType']],a['count']*W[a['type']],v.get('byteOffset',0)+a.get('byteOffset',0)).reshape(a['count'],-1)
    p=j['meshes'][0]['primitives'][0]; return {k:ac(v) for k,v in p['attributes'].items()}, ac(p['indices']).reshape(-1,3), j
if __name__=='__main__':
    im=Image.open(A+'rigid_box_18t_albedo_plain.png').convert('RGB'); print(im.size); dr=ImageDraw.Draw(im)
    for k in range(4):
        a,f,j=rd(A+'rigid_box_18t_lod%d.glb'%k); P=a['POSITION']; C=a['COLOR_0']; U=a['TEXCOORD_0']
        c=P[f]; box=(c[:,:,2].max(1)<2.02)&(c[:,:,1].min(1)>.98)&(C[f[:,0],0]==0)
        un=(c[:,:,2].max(1)<2.02)&(C[f[:,0],0]==0)&~box
        lo=lambda m:(U[f[m]].reshape(-1,2).min(0)*im.size[0]).round(),
        print(k,len(f),'box',box.sum(),'box uv',(U[f[box]].reshape(-1,2).min(0)*im.size[0]).round(),(U[f[box]].reshape(-1,2).max(0)*im.size[0]).round(),'rear low',un.sum(), 'ids',np.unique(C[f[box][:,0]],axis=0).tolist()[:12], 'z of cab min',c[~box&(C[f[:,0],0]==0)&(c[:,:,1].min(1)>1.2)][:,:,2].min() )
        if k==0:
            for t in U[f[~box]]: dr.polygon([tuple(q) for q in t*im.size[0]],outline=(255,0,0))
            for t in U[f[box]]: dr.polygon([tuple(q) for q in t*im.size[0]],outline=(0,0,255))
    im.save('atlas.png')
