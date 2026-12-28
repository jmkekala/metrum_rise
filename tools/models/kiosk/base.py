# SPDX-License-Identifier: GPL-3.0-or-later
import glob,json,struct,os,math
from math import *
def read(f):
 b=open(f,'rb').read(); n=int.from_bytes(b[12:16],'little');d=json.loads(b[20:20+n]);b=b[28+n:]
 def get(i):
  a=d['accessors'][i];v=d['bufferViews'][a['bufferView']];return list(struct.iter_unpack(['3f','3f','2f','H'][i],b[v['byteOffset']:v['byteOffset']+v['byteLength']]))
 return d,b,get(0),get(1),get(2),[i[0] for i in get(3)]
def src(l):return glob.glob('in/kiosk_1/*lod%d*'%l)[0]
if __name__=='__main__' and __file__.endswith('base.py'):
 for l in range(2):
  d,b,p,n,t,I=read(src(l))
  for j in range(0,len(I),6):
   ids=I[j:j+6];q=list(zip(*(p[i]+t[i] for i in ids)));a,b,c,u,v=[(min(r),max(r)) for r in q]
   if b[0]<2.7 and (b[1]-b[0]>.24 or u[0]>.65 and v[0]>.59):print(l,j,*['%.3f:%.3f'%r for r in [a,b,c,u,v]])
