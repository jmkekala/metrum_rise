# SPDX-License-Identifier: GPL-3.0-or-later
import sys,os
sys.path.insert(0,os.path.abspath('work'))
from base import *
import numpy as np,bpy,random
V=np.array
root='out/'
counts={}
def mat(name,fac=[1,1,1,1],tex=None):
 m=dict(name=name,pbrMetallicRoughness=dict(baseColorFactor=fac,metallicFactor=0,roughnessFactor=.55))
 if tex!=None:m['pbrMetallicRoughness']['baseColorTexture']=dict(index=tex)
 return m
glass=mat('glass',[.32,.49,.52,.13]);glass.update(alphaMode='BLEND',doubleSided=True);glass['pbrMetallicRoughness']['roughnessFactor']=.12
def save(name,materials,images,objects,empty={}):
 buf=bytearray();views=[];acc=[];meshes=[];nodes=[];imgs=[]
 def view(raw):
  i=len(views);views.append(dict(buffer=0,byteOffset=len(buf),byteLength=len(raw)));buf.extend(raw);buf.extend(bytes(-len(buf)%4));return i
 for f in images:imgs.append(dict(name=os.path.basename(f)[:-4],bufferView=view(open(f,'rb').read()),mimeType='image/png'))
 def add(a,k):
  a=np.asarray(a,'H' if k==1 else 'f');i=len(acc);acc.append(dict(bufferView=view(a.tobytes()),componentType=5123 if k==1 else 5126,count=len(a),type={1:'SCALAR',2:'VEC2',3:'VEC3'}[k]))
  if k==3:acc[-1].update(min=a.min(0).tolist(),max=a.max(0).tolist())
  return i
 total=0
 for obj,(origin,groups) in objects.items():
  prim=[]
  for m,(p,n,t,I) in groups.items():
   total+=len(I)//3
   prim.append(dict(attributes=dict(POSITION=add(V(p)-origin,3),NORMAL=add(n,3),TEXCOORD_0=add(t,2)),indices=add(I,1),material=m))
  nodes.append(dict(name=obj,mesh=len(meshes),translation=origin));meshes.append(dict(name=obj,primitives=prim))
 for key,pos in empty.items():nodes.append(dict(name=key,translation=pos))
 d=dict(asset=dict(version='2.0'),scene=0,scenes=[dict(nodes=list(range(len(nodes))))],nodes=nodes,meshes=meshes,materials=materials,buffers=[dict(byteLength=len(buf))],bufferViews=views,accessors=acc)
 if imgs:d.update(images=imgs,textures=[dict(source=i) for i in range(len(imgs))])
 s=json.dumps(d).encode();s+=b' '*(-len(s)%4)
 open(root+'kiosk_'+name+'.glb','wb').write(struct.pack('<4sIII4s',b'glTF',2,28+len(buf)+len(s),len(s),b'JSON')+s+struct.pack('<I4s',len(buf),b'BIN\0')+buf)
 counts[name]=(total,list(objects));print(name,total,flush=True)
def group():return ([],[],[],[])
def poly(g,pts,uv,n=None):
 p,N,t,I=g;a=len(p);p.extend(pts);t.extend(uv)
 if n is None:
  n=np.cross(V(pts[1])-pts[0],V(pts[2])-pts[0]);n=n/np.linalg.norm(n)
 N.extend([n]*len(pts))
 for i in range(2,len(pts)):I.extend([a,a+i-1,a+i])
binfaces=[]
for l in range(2):
 d,b,p,n,t,I=read(src(l));body=group();panes=group()
 for j in range(0,len(I),3):
  ids=I[j:j+3]
  if all(p[i][0]<-3.02 and p[i][1]<.48 for i in ids) and any(p[i][0]<-3.04 for i in ids):continue
  if all(-1.2<p[i][0]<-.75 and p[i][2]>1.7 and p[i][1]<1.1 for i in ids):
   if not l:binfaces.append(([p[i] for i in ids],t[ids[0]][0]))
   continue
  if j in [k+3 for k in (39,57,75,183,201,240,252,282,294,324,336,366,378,408,426)]:continue
  if j not in (39,57,75,183,201,240,252,282,294,324,336,366,378,408,426):
   a=len(body[0])
   for dest,L in zip(body,[p,n,t]):dest.extend(L[i] for i in ids)
   body[3].extend(range(a,a+3));continue
  i,k,h=ids;u,y=V(t[i])*1024;v,x=V(t[h])*1024
  def point(A,B):return V(p[i])+(V(p[k])-p[i])*((A-u)/(v-u))+(V(p[h])-p[k])*((B-y)/(x-y))
  def rect(g,a,b,c,e):
   q=V([(a,e),(b,e),(b,c),(a,c)])
   poly(g,[point(*r) for r in q],q/1024,n[i])
  cuts=[(916,974)] if j==75 else [(921,970)] if j<100 else [(672,701),(704,735),(738,769),(772,784),(787,799),(802,814),(817,829),(832,867),(870,903)]
  if j==183:cuts[1:2]=[(706,717),(721,733)]
  a=u
  for r,s in cuts:
   if not u<r<s<v:continue
   rect(body,a,r,x,y)
   C,E={39:(735,783),57:(668,y),75:(621,y)}.get(j,(687,727) if x<700 else (731,791 if r in [706,721] else 794))
   E=min(E,y)
   if C>x:rect(body,r,s,x,C)
   if E<y:rect(body,r,s,E,y)
   if r==721:
    rect(body,r,723,761,769)
    rect(panes,r,723,C,761);rect(panes,r,723,769,E);rect(panes,723,s,C,E)
   else:rect(panes,r,s,C,E)
   a=s
  rect(body,a,v,x,y)
 print('body',len(body[3])//3,'glass',len(panes[3])//3)
 save('lod'+str(l),d['materials']+[glass],['in/kiosk_1/'+z['uri'] for z in d['images']],{d['nodes'][0]['name']:([0]*3,{0:body}),'glass':([0]*3,{1:panes})})
exec(open('work/art.py').read())
opaque=mat('kioski',tex=0);opaque['pbrMetallicRoughness'].update(metallicRoughnessTexture=dict(index=1),roughnessFactor=1)
textures=['out/tex/'+i+'.png' for i in ['kioski','roughness']]
tv=mat('tv_screen',tex=2);tv.update(emissiveTexture=dict(index=2),emissiveFactor=[1]*3)
light=mat('tubes');light.update(emissiveFactor=[1,.94,.8])
objects={}
def obj(key,x=0,z=0,m=0):
 global g,offset,T
 g=group();offset=[x,0,z];T=lambda a:a
 objects[key]=(offset,{m:g})
def transform(x,y,z,a=0,b=0):
 global T
 C,S=cos(a),sin(a);c,s=cos(b),sin(b)
 T=lambda q:V([x,y,z])+V([[C,S*s,S*c],[0,c,-s],[-S,C*s,C*c]])@q
def face(q,k,m=None):
 dest=g if m is None else list(objects.values())[-1][1].setdefault(m,group())
 x,y,w,h=tiles.get(k,(0,0,1024,1024))
 uv=V([[x,y+h],[x+w,y+h],[x+w,y],[x,y]])/1024 if len(q)==4 else [[(x+w*(.5+.49*cos(i*2*pi/len(q))))/1024,(y+h*(.5-.49*sin(i*2*pi/len(q))))/1024] for i in range(len(q))]
 poly(dest,[T(V(a)) for a in q],uv)
def F(x,y,z,w,h,k,m=None):
 face([(x-w/2,y-h/2,z),(x+w/2,y-h/2,z),(x+w/2,y+h/2,z),(x-w/2,y+h/2,z)],k,m)
def Bx(x,y,z,w,h,d,k,f=None,top=None):
 p=[(x+i*w/2,y+j*h/2,z+l*d/2) for l in [-1,1] for i,j in [(-1,-1),(1,-1),(1,1),(-1,1)]]
 for ids,col in zip(['4567','1032','5126','0473','7623','0154'],[k if f==None else f,k,k,k,top or k,k]):face([p[int(i)] for i in ids],col)
def cyl(x,y,z,r,h,k,N=10,axis=1,top=None,r2=None,cap=True):
 def ring(t,R):
  return [V([x,y,z])+np.roll([R*cos(a),R*sin(a),t],axis-2) for a in np.arange(N)*2*pi/N]
 a=ring(-h/2,r);b=ring(h/2,r if r2==None else r2)
 for i in range(N):face([a[i-1],a[i],b[i],b[i-1]],k)
 if cap:face(a[::-1],k);face(b,top or k)
def clock(x,y,z,r):
 cyl(x,y,z,r,.07,'ink',32,2);cyl(x,y,z+.04,r*.91,.012,'milk',32,2,'clock')
def reset():transform(0,0,0)
def count():return sum(len(g[3])//3 for o,ms in objects.values() for g in ms.values())
stands={'stand_keeper':[.38,.035,-.105],'stand_guest':[1.31,.035,-.17]}
obj('room')
outline=[(-2.992,1.043),(-2.81,1.043),(-2.81,.95),(-1.74,.95),(-1.74,1.043),(-.425,1.043),(-.425,.998),(1.165,.998),(1.375,.956),(1.543,.844),(1.656,.675),(1.698,.466),(1.698,-.725),(1.74,-.725),(1.74,-2.255),(-2.992,-2.255)]
# clockwise in plan gives +Y. triangulate concave floor via strips
for h,k in [(.035,'floor'),(2.812,'cream')]:
 for (x,z),(X,Z) in zip(outline,outline[1:]):
  if X<=x:continue
  q=[(x,h,z),(X,h,Z),(X,h,-2.255),(x,h,-2.255)]
  if h>2:q=q[::-1]
  poly(g,q,[[((a+3)*25+tiles[k][0]+1)/1024,((b+2.3)*34+tiles[k][1]+1)/1024] for a,_,b in q])

for i,((x,z),(X,Z)) in enumerate(zip(outline,outline[1:]+outline[:1])):
 if i==2:continue
 h=1.054 if 6<=i<=11 else 2.812
 face([(X,.035,Z),(x,.035,z),(x,h,z),(X,h,Z)],'wall' if h>2 else 'teal')

# rear door, trim
Bx(.275,1.107,-2.235,1.03,2.15,.032,'brown')
Bx(.275,1.10,-2.21,.93,2.08,.04,'teal')
Bx(.61,1.06,-2.17,.145,.035,.05,'silver')
Bx(-.62,.92,-2.241,4.7,.1,.023,'teal')
Bx(-.62,2.59,-2.23,4.7,.12,.042,'red')
for x in [-2.1,-.62,.9]:Bx(x,2.791,-.65,.026,.032,3.18,'metal')
for z in [-1.52,-.55,.42]:Bx(-.64,2.787,z,4.66,.018,.024,'metal')
for x in [-1.88,.48]:
 for z in [-1.14,.35]:Bx(x,2.717,z,1.36,.102,.27,'silver','cream')
obj('tubes',m=2)
for x in [-1.88,.48]:
 for z in [-1.14,.35]:
  for s in [-.065,.065]:cyl(x,2.642,z+s,.027,1.24,'full',6,0)
obj('backbar')
Bx(-.9,1.126,-1.69,1.45,2.19,.28,'brown','ink')
for x in [-1.61,-.19]:Bx(x,1.158,-1.48,.04,2.25,.25,'cream')
for i in range(7):
 y=.56+i*.24
 Bx(-.90,y,-1.43,1.39,.036,.3,'cream','strip')
 if i>=3:
  for j in range(4):Bx(-1.41+j*.34,y+.115,-1.43,.33,.193,.18,'red','packs' if i>3 else 'sweets')
 else:
  for j in range(10):Bx(-1.51+j*.136,y+.115,-1.416,.13,.193,.195,'red',4+(j//2+i)%8)
Bx(-.9,2.192,-1.41,1.4,.15,.23,'red','MAKEISET')
Bx(-.91,.29,-1.4,1.35,.49,.33,'teal')
clock(-.91,2.49,-1.59,.195)
Bx(-.91,2.32,-1.64,.05,.22,.05,'ink')
Bx(1.25,1.45,-2.229,.48,.68,.04,'cream','cal')
for x,k in [(-2.64,'ad2'),(-1.98,'ad4')]:Bx(x,2.335,-2.216,.52,.472,.05,'cream',k)
obj('cooler')
Bx(-2.18,1.06,-1.91,.91,2.04,.67,'cream','sky')
for x in [-2.61,-1.75]:Bx(x,1.063,-1.47,.065,2.06,.32,'silver')
Bx(-2.18,2.01,-1.46,.86,.24,.31,'blue','KYLMÄÄ')
Bx(-2.18,.18,-1.46,.86,.25,.31,'metal','vents')
for i in range(5):
 y=.326+i*.308;Bx(-2.18,y,-1.45,.8,.024,.24,'milk','strip')
 for j in range(7):
  x=-2.51+j*.11
  Bx(x,y+.112,-1.41,.092,.194,.115,['green','brown','gold'][j%3],(i+j//3)%3)
  Bx(x,y+.235,-1.41,.054,.056,.055,['red','gold','teal'][j%3])
F(-2.18,1.096,-1.295,.795,1.58,'full',3)
Bx(-1.804,1.08,-1.25,.035,.64,.06,'ink')
obj('press')
# freestanding newsstand faces entry
transform(-2.73,0,-.495,1.327)
Bx(0,.84,0,1.04,1.6,.15,'teal','brown')
for j in range(4):
 y=.32+j*.312;z=.36-j*.071
 Bx(0,y,z-.126,1.07,.05,.31,'metal','red')
 for i in range(4):Bx(-.39+i*.26,y+.186,z,.244,.315,.05,'cream',['news','ad1','ad3','news','ad4','ad5','ad2'][(i+j*2)%7])
 Bx(0,y+.091,z+.04,1.055,.019,.016,'silver')
Bx(0,1.65,.064,1.07,.15,.17,'teal','LEHDET')
obj('snacks')
transform(-1.115,0,-.63,.32)
Bx(0,.82,0,.68,1.54,.18,'red','ink')
for j in range(5):
 y=.174+.287*j
 Bx(0,y,.163,.73,.041,.31,'cream','strip')
 for i in range(4):
  x=(i-1.5)*.167;k=(i+j)%5+3
  # gusseted packets
  for a,h,w in [(.026,.034,.152),(.091,.138,.161),(.187,.133,.155),(.265,.029,.151)]:
   ring=[(x+X*w/2,y+a,.21+Z*h/2) for X,Z in [(-1,1),(1,1),(1,-1),(-1,-1)]]
   if a==.026:face(ring[::-1],'gold')
   else:
    for u in range(4):
     v=(u+1)%4;face([prev[u],prev[v],ring[v],ring[u]],k if u==0 and a==.187 else ['gold','blue','red'][i%3])
   prev=ring
  face(ring,'gold')
  Bx(x,y+.27,.21,.148,.014,.042,'gold')
Bx(0,1.68,.06,.71,.166,.22,'gold','MAKEISET')
obj('service')
Bx(-.06,.53,.663,2.04,.989,.57,'teal')
Bx(-.06,1.026,.652,2.09,.068,.657,'wood',top='cream')
Bx(-.06,.963,.955,2.03,.026,.022,'red')
# register
Bx(.71,1.121,.548,.384,.118,.368,'ink','grey')
Bx(.71,1.24,.545,.33,.135,.28,'cream')
transform(.71,1.338,.535,0,-.32)
Bx(0,0,0,.32,.11,.21,'cream',top='till')
reset()
Bx(.787,1.425,.61,.039,.22,.04,'ink')
Bx(.787,1.54,.61,.234,.096,.07,'grey','price')
Bx(.433,1.081,.865,.21,.04,.18,'gold',top='slip')
Bx(.414,1.116,.907,.014,.012,.14,'blue')
# coffee station
for x in [-.85,-.62]:
 cyl(x,1.303,.59,.096,.438,'metal',12)
 for y in [1.093,1.497]:cyl(x,y,.59,.103,.057,'ink')
 Bx(x,1.564,.59,.138,.079,.102,'rubber')
 Bx(x,1.47,.704,.052,.045,.099,'ink')
 Bx(x,1.433,.746,.028,.054,.031,'ink')
 F(x,1.31,.689,.111,.075,'KAHVI')
for x in [-.81,-.65]:
 cyl(x,1.17,.857,.042,.215,'red',8,r2=.061)
 for i in range(5):cyl(x,1.20+i*.02,.857,.062,.009,'milk',8,cap=False)
# pastry case
for y in [1.08,1.242,1.419]:Bx(-.278,y,.765,.437,.028,.36,'silver','gold')
for x in [-.481,-.075]:Bx(x,1.25,.931,.022,.34,.02,'metal')
F(-.275,1.25,.949,.43,.331,'full',3)
for j in range(2):
 for i in range(3):cyl(-.411+i*.133,1.128+j*.162,.825,.056,.064,'bread',8,top='bun',r2=.062)
for j in range(2):
 for i in range(3):cyl(-.411+i*.133,1.171+j*.162,.825,.061,.025,'bread',8,top='bun',r2=.046)
F(-.28,1.257,.956,.106,.052,'1,50')
# roller
Bx(-.269,1.115,.471,.42,.108,.211,'metal','NAKIT')
for i in range(5):cyl(-.27,1.19,.386+i*.043,.019,.371,'silver',6,0)
for i in range(3):cyl(-.29,1.225,.408+i*.062,.021,.23,'rust',7,0)
obj('table')
cyl(1.31,.067,.494,.249,.061,'ink',14)
cyl(1.31,.54,.494,.049,.89,'metal')
cyl(1.31,1.01,.494,.345,.077,'wood',20,top='cream')
cyl(1.35,1.112,.59,.039,.123,'red',10,top='brown',r2=.052)
transform(1.29,1.059,.373,.28)
Bx(0,0,0,.32,.016,.217,'cream',top='news')
obj('crt')
transform(.892,2.192,-1.688,-.307,.188)
Bx(0,0,-.13,.577,.462,.29,'grey','vents')
Bx(0,0,.083,.712,.549,.206,'ink','grey')
Bx(-.047,.015,.19,.573,.453,.02,'rubber')
Bx(.303,.039,.19,.077,.336,.014,'ink','vents')
for i in range(4):Bx(.135+i*.047,-.236,.195,.024,.018,.021,'red' if i==3 else 'silver')
obj('tv_screen',m=1)
transform(.892,2.192,-1.688,-.307,.188)
F(-.047,.015,.202,.539,.413,'full')
reset()

obj('bracket')
Bx(.892,1.842,-1.72,.808,.047,.79,'ink')
Bx(.892,1.84,-2.168,.12,.215,.165,'grey')
obj('notices')
transform(-2.952,0,.06,pi/2)
for i in range(3):
 Bx((i-1)*.58,1.76,0,.553,.809,.034,'wood','ad'+str([2,0,3][i]))
Bx(0,1.20,0,1.81,.102,.026,'teal')
reset()
Bx(-2.268,.038,.398,.922,.011,.833,'rubber',top='vents')
Bx(.234,1.626,-2.179,.485,.645,.017,'cream','ad4')
# gum, small tickets and change
for j in range(3):
 Bx(.939,1.11+j*.077,.856,.155,.068,.123,'blue',6+j)
cyl(.253,1.081,.827,.093,.037,'teal',12,top='green')
for x in [.23,.278]:cyl(x,1.105,.827,.015,.007,'gold',8)
# newspapers and napkins near coffee
Bx(-.965,1.18,.859,.125,.23,.139,'metal','vents')
Bx(-.965,1.317,.859,.087,.05,.024,'milk')
print('TOTAL',count())
save('inside',[opaque,tv,light,glass],textures+['out/tex/teletext_1.png'],objects,stands)
inside=objects;objects={}
obj('blind')
for i in range(6,12):
 x,z=outline[i];X,Z=outline[i+1]
 for y,h in [(1.041,2.17),(2.17,2.827)]:
  face([(x-.009,y,z-.009),(X-.009,y,Z-.009),(X-.009,h,Z-.009),(x-.009,h,z-.009)],'blind')
for y,h in [(.02,1.15),(1.15,2.17),(2.17,2.83)]:F(-2.275,(y+h)/2,.925,1.05,h-y,'blind')
Bx(.37,1.068,.995,1.598,.042,.019,'grey')
obj('closed_sign')
transform(-2.266,1.546,.956,-.01)
Bx(0,0,0,.676,.213,.019,'cream','closed')
for s in [-1,1]:
 face([(s*.254,.106,0),(s*.246,.106,0),(0,.31,0),(.007*s,.31,0)][::s],'ink')
cyl(0,.31,0,.017,.024,'metal',8,2)
save('closed',[opaque],textures,objects)
closed_objs=objects;objects={}
obj('litter_bin',-.975,1.925)
for q,u in binfaces:
 x,y,*_=tiles['green' if u<.1 else 'grey'];poly(g,q,[(x/1024,y/1024)]*3)
cyl(-.975,1.009,1.925,.154,.022,'grey',10,top='rubber')
cyl(-.975,1.022,1.925,.129,.006,'ink',10,top='rubber')
obj('bench',-3.1875,-.525)
for i in range(3):
 Bx(-3.083-i*.108,.445,-.525,.101,.05,2,'wood')
 for z in [-1.375,.325]:cyl(-3.083-i*.108,.473,z,.007,.004,'grey',6)
for z in [-1.375,.325]:
 Bx(-3.29,.2,z,.05,.4,.05,'grey');Bx(-3.19,.411,z,.31,.023,.052,'grey')
obj('hours',-2.275,.999)
Bx(-2.275,1.933,.999,.416,.358,.023,'ink','hours')
obj('street_clock',-1.356,1.115)
clock(-1.356,2.421,1.115,.273)
obj('poster',-1.356,1.105)
Bx(-1.356,1.612,1.105,.605,.83,.052,'ink')
Bx(-1.356,1.612,1.139,.56,.787,.013,'cream','ad0')
for s in [-1,1]:
 for t in [-1,1]:cyl(-1.356+.281*s,1.612+t*.392,1.135,.009,.006,'metal',6,2)
obj('letter_box',3.65,1.135)
transform(3.65,0,1.135,-.31)
cyl(0,.449,0,.056,.806,'grey',12)
cyl(0,.041,0,.171,.082,'ink',12)
Bx(0,1.093,0,.537,.642,.403,'gold')
Bx(0,1.435,0,.563,.052,.429,'gold')
Bx(0,1.30,.204,.432,.072,.016,'ink')
Bx(0,1.345,.233,.46,.028,.096,'gold')
Bx(0,1.032,.207,.456,.34,.018,'brown')
Bx(0,1.032,.222,.442,.329,.017,'gold')
F(0,1.128,.232,.361,.083,'KIRJEET')
Bx(-.036,.984,.235,.201,.114,.01,'cream','news')
cyl(.17,.976,.243,.023,.024,'grey',10,2)
for i,(x,z,a) in enumerate([(-3.626,1.442,.225),(2.355,1.464,-.398)]):
 obj('board_'+str(i+1),x,z)
 for side in [0,pi]:
  transform(x,0,z,a+side,.23)
  # local +y points toward positive z, reverse lean around hinge
  transform(x,1.057,z,a+side,-.23)
  for t in [-1,1]:
   Bx(.286*t,-.535,.018,.041 if side==0 else .039,1.091,.045,'ink')
   Bx(.286*t,-1.061,.018,.056,.037,.057,'rubber')
  Bx(0,-.478,.026,.55,.872,.034,'ink')
  Bx(0,-.478,.049,.514,.825,.021,'cream','ad'+str([1,3][i] if side==0 else [5,2][i]))
 transform(x,1.061,z,a)
 cyl(0,0,0,.041,.65,'metal',10,0)
obj('bike_rack',3.361,-1.67)
transform(3.361,0,-1.67)
for z in [-.315,.315]:
 Bx(0,.062,z,1.937,.065,.067,'metal')
 for s in [-1,1]:Bx(.88*s,.015,z,.157,.03,.127,'grey')
for x in [-.675,0,.675]:
 for s in [-1,1]:
  X=x+.053*s
  for z in [-.315,.315]:cyl(X,.247,z,.02,.326,'metal',8)
  cyl(X,.403,0,.02,.66,'metal',8,2)
save('outside',[opaque],textures,objects)
exec(open('work/check.py').read())
