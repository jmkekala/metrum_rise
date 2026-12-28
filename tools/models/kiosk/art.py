# SPDX-License-Identifier: GPL-3.0-or-later
# five columns, low bit at top
font=dict(zip('ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-.,:+/!?ÄÖ ','''7e0909097e 7f49494936 3e41414122 7f4141221c 7f49494941 7f09090901 3e4149497a 7f0808087f 00417f4100 2040413f01 7f08142241 7f40404040 7f020c027f 7f0408107f 3e4141413e 7f09090906 3e4151215e 7f09192946 2649494932 01017f0101 3f4040403f 1f2040201f 7f2018207f 6314081463 0304780403 6151494543 3e4549513e 00427f4000 6251494946 2241494936 1814127f10 2745454539 3e49494932 0171090503 3649494936 264949493e 0808080808 0060600000 0080600000 0036360000 08083e0808 6010080403 00005f0000 0201510906 7815141578 3845444538 0000000000'''.split()))
def rgb(c):return V(list(bytes.fromhex(c)))
W='fff3cd';D='1c2936';R='cf3428';Y='ffbf21';B='15549b';G='007663';P='992852'
def box(x,y,w,h,c):A[y:y+h,x:x+w]=rgb(c)
def dot(x,y,w,h,c):
 yy,xx=np.ogrid[:len(A),:A.shape[1]];A[((xx-x)/w)**2+((yy-y)/h)**2<=1]=rgb(c)
def txt(x,y,s,w,h,c):
 a=V([[(v>>i)&1 for ch in s for v in bytes.fromhex(font[ch]+'00')] for i in range(7)])
 mask=a[np.arange(h)*7//h][:,np.arange(w)*(len(s)*6-1)//w].astype(bool)
 A[y:y+h,x:x+w][mask]=rgb(c)
def png(f,a):
 h,w=a.shape[:2];im=bpy.data.images.new(f,width=w,height=h,alpha=False);q=np.ones((h,w,4),'f');q[:,:,:3]=np.clip(a[::-1],0,255)/255
 im.pixels.foreach_set(q.ravel());im.filepath_raw=os.path.abspath(root+'tex/'+f+'.png');im.file_format='PNG';im.save();bpy.data.images.remove(im)
for i,(title,lines) in enumerate([('UUTISET',['TORI SAA UUDEN KELLON','JÄÄT LÄHTIVÄT YÖLLÄ','LINJA 7 PALAA KESÄKSI']),('SÄÄ',['HELSINKI     +14  PILVISTÄ','TURKU        +16  SELKEÄÄ','OULU          +8  SADETTA']),('TULOKSET',['KETUT - KARHUT    2-1','LOKIT - SIIAT     3-3','SARJA JATKUU MAANANTAINA']),('MENOT',['KESÄTORI     KLO  9.00','TANSSIT      KLO 19.00','YÖBUSSI EI KULJE'])]):
 A=np.zeros((256,320,3));txt(8,6,str(101+i)+'   TEKSTI    18.05.03   19:42:0'+str(i),297,10,'ffffff');box(6,25,308,46,'102aca');txt(16,33,title,len(title)*25,30,'ffff00')
 for j,s in enumerate(lines):txt(12,89+40*j,s,len(s)*9,16,['00ffff','ffffff','00ff60'][j])
 for j,c in enumerate(['ff3333','12ff55','ffff00','00ffff']):txt(10+j*80,230,str(101+j),42,14,c)
 png('teletext_'+str(i+1),A)
atlas=np.zeros((1024,1024,3));rough=np.ones_like(atlas)*154;tiles={}
def tile(k,c,r=154):
 global A
 i=len(tiles);x=i%8*128;y=i//8*128;tiles[k]=(x+4,y+4,120,120);A=atlas[y:y+128,x:x+128];A[:]=rgb(c);rough[y:y+128,x:x+128]=r
def label(s,y,h,c=W):txt(10,y,s,108,h,c)
for i,(c,s,p) in enumerate([(R,'KAHVI','1,20'),(Y,'PÄIVÄ','UUTISET'),(G,'PULLA','2,50'),(B,'KESÄ','JÄÄTELÖ'),(P,'ARPA','VOITTO?'),(D,'YÖPALA','3,00')]):
 tile('ad'+str(i),c);ink=D if i==1 else W
 label(s,11,19,ink);dot(64,65,47,30,[Y,R,Y,'70cfe7',Y,R][i])
 if i==0:
  dot(89,66,15,11,W);dot(89,66,10,7,Y);dot(59,76,23,9,W);box(36,58,47,18,W);dot(59,58,23,7,W);dot(59,58,20,5,'542820')
  for x in [50,61,72]:box(x,40,2,10,W)
 if i==1:
  label('KUKA',44,15);label('VOITTI?',68,14)
 if i==2:
  for a in range(125):
   t=a*.14;dot(int(64+.29*a*cos(t)),int(64+.18*a*sin(t)),3,2,'a44c22')
 if i==3:
  for a in range(28):box(46+a//2,61+a,36-a,1,Y)
  dot(64,56,22,14,'ffafac');dot(64,47,17,11,W)
 if i==4:txt(34,48,'7',60,35,D)
 if i==5:
  dot(64,65,40,12,Y);dot(64,63,44,6,'88341a');box(24,62,80,2,Y)
 label(p,99,19,ink)
tile('hours',W);box(6,6,116,29,R);label('AVOINNA',11,18)
for i,s in enumerate(['MA-PE 7-21','LA    8-21','SU    9-21']):label(s,43+27*i,17,D)
tile('closed',R);box(6,6,116,116,W);box(10,10,108,108,R);label('SULJETTU',39,50)
tile('clock',W)
for i in range(60):
 a=i*pi/30
 for j in range(52-(7 if i%5==0 else 1),54):dot(int(64+j*sin(a)),int(64-j*cos(a)),1,1,D)
for a,h in [(-2.25,29),(-1.88,41)]:
 for j in range(h):dot(int(64+j*sin(a)),int(64-j*cos(a)),2,2,D)
dot(64,64,4,4,R)
tile('cal',W);box(4,4,120,31,R);label('TOUKOKUU',10,16)
for i in range(31):txt(9+i%7*16,42+i//7*16,str(i+1),12,9,R if i%7==6 else D)
tile('news','ded7bd');label('AAMU',10,18,D);box(8,32,112,3,D);box(10,39,62,42,'687277');dot(44,55,14,12,'c5beb1');dot(44,78,23,8,D)
for x in range(10,120,23):
 for y in range(40 if x>74 else 85,120,4):box(x,y,19,1,D)
tile('blind','a59f89')
for y in range(0,128,12):box(0,y,128,2,'514f49');box(0,y+2,128,2,'d6d1bc')
for x in (13,114):box(x,0,2,128,'716a58')
tile('till',D);box(10,10,108,27,'224c43');txt(45,15,'3,20',65,15,'94ffc1')
for y in range(45,115,16):
 for x in range(10,116,14):box(x,y,11,12,R if x>100 else W)
tile('slip',W);label('RASTI',8,14,R)
for x in range(10,118,11):
 for y in range(28,114,11):box(x,y,9,9,R);box(x+1,y+1,7,7,W)
for i,s in enumerate(['LIMU','KOLA','SIMA','SIPSI','SUOLA','KARKKI','SALMIAK','MINTTU','PURO','SAVU','HILE','POMMI']):
 c=[G,R,'e78919',B,R,P,D,G,B,R,'39aacf','e55523'][i];tile(i,c,106)
 box(1,8,126,3,Y);box(1,116,126,3,Y);dot(64,61,54,38,W if i>=8 else Y)
 txt(14,48,s,100,21,D);txt(40,78,'100',48,10,R)
 for y in (16,100):box(25,y,78,3,W)
 A[:]*=(.78+.22*np.sin(np.arange(128)*pi/128))[None,:,None]
for i,s in enumerate(['KYLMÄÄ','MAKEISET','LEHDET','KAHVI','KIRJEET','1,50','0,90','NAKIT']):
 tile(s,[B,R,G,D,'e69316',Y,Y,R][i]);label(s,31,66,D if i in (4,5,6) else W)
tile('packs',D)
for j in range(3):
 for i in range(7):
  x=5+i*17;y=5+j*40;box(x,y,16,34,W);c=[R,G,D,B][(i//2+j)%4];box(x,y,16,15,c);dot(x+8,y+15,5,4,Y);box(x+2,y+22,12,2,c);box(x,y+30,16,4,'c5b99d')
tile('vents',D)
for y in range(10,120,9):box(8,y,112,3,'868e89')
tile('floor','beb9a8')
for y in range(0,128,16):
 for x in range(0,128,16):box(x,y,15,15,['dbd1bb','c5bca3'][(x//16+y//16)%2])
tile('wood','ad6436')
for y in range(128):A[y]+=8*sin(y*.6)+5*cos(y)
tile('bun','d8953b')
for i in range(120):dot(int(64+i*.44*cos(i*.17)),int(64+i*.44*sin(i*.17)),5,5,'883917')
tile('strip',W)
for x in range(7,115,28):box(x,22,23,84,Y);txt(x+1,43,'1,2',21,36,D)
for k,c in dict(cream='efe0be',milk='fff7de',blue='347191',teal='196461',red='b32920',metal='a2aaa4',ink='242931',rubber='14191d',gold='ffa712',brown='633727',bread='e5a450',green='315648',wall='dacdb1',silver='d4d7cc',rust='ac4323',grey='646663',pink='ec8070',sky='94c7c7').items():
 tile(k,c,72 if k in ['metal','silver'] else 179);A[:]*=np.linspace(.995,.86,128)[:,None,None]
tile('price',D);label('3,20',32,62,'79efa6')
tile('sweets',D)
for j in range(2):
 for i in range(5):
  x=5+i*24;y=5+j*60;box(x,y,22,57,[R,B,G,P][(i+j)%4]);dot(x+11,y+25,10,15,Y);box(x+3,y+22,16,6,W);box(x+3,y+46,16,3,W)
rng=np.random.default_rng(42);noise=rng.normal(0,4,(1024,1024,1));png('kioski',atlas+noise);png('roughness',rough+noise*2)
