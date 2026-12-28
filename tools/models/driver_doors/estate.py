# SPDX-License-Identifier: GPL-3.0-or-later
from work import *
a,f=meshes[0];g=groups(a,f)
x,y,z=a[f,:3].mean(1).T
m=np.isin(g,[8,30,33,106,149,169,266,267,275,276,291])|((g==45)&(z>-.198))|((g==154)&(z>-.196)&(z<.77)&(y>.93)&(y<1.072-.079*z)&(x>.76))
a,f=tag(a,f,m&(a[f[:,0],12]==0))
a,f=split(a,f,np.isin(g,[190,40])&(a[f[:,0],12]==0),[(2,-.192,1),(1,.344,1),(2,.88,-1)])
b=Build(a,f);black,dash,paint,lining=[cell(a,k) for k in [5,2,8,9]]
# Back the original exterior sheets with a recessed inner skin.
orig,tri=meshes[0]
take=((g==30)|(g==33))&(orig[tri[:,0],12]==0)
src=tri[take]
idx,inv=np.unique(src,return_inverse=True)
back=orig[idx].copy()
back[:,0]-=.014
back[:,2]-=np.clip((back[:,2]-.73)*.19,0,.03)
back[:,3:6]*=-1
back[:,6:9]*=-1
back[:,10:]=black[10:]
back[:,12]=25
b=Build(np.vstack([a,back]),np.vstack([f,inv.reshape(-1,3)[:,::-1]+len(a)]))
def band(rows,m,k=0):
 b.loft([[(x,y,z),(x,y,Z),(X,y,Z),(X,y,z)] for y,x,X,z,Z in rows],m,k)
band([(.344,.805,.826,-.187,.884),(.46,.79,.84,-.187,.896),(.85,.788,.869,-.187,.896),(.936,.78,.814,-.187,.889),(.959,.77,.788,-.187,.634)],dash,25)
band([(.914,.78,.811,-.186,.71),(.969,.772,.791,-.186,.61),(1.016,.78,.811,-.186,-.03)],black,25)
b.box(.779,.804,.485,.87,-.136,.66,lining,25)
b.box(.746,.792,.766,.811,.32,.54,black,25)
b.box(.74,.749,.782,.801,.345,.51,cell(a,11),25)
b.box(.736,.807,.268,.335,-.246,.919,dash)
b.box(.79,.825,.316,.337,-.208,.929,black)
band([(.297,.724,.791,.875,.929),(.852,.736,.833,.883,.946),(.95,.708,.73,.871,.998)],dash)
band([(.30,.742,.83,-.224,-.197),(.88,.755,.839,-.224,-.197),(1.024,.741,.788,-.224,-.197),(1.334,.624,.652,-.224,-.197)],black)
a,f=meshes[1]
save([b.done(),tag(a,f,groups(a,f)==3)],(.865,.918),(.71,.81,.34),1.96)
