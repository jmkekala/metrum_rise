# SPDX-License-Identifier: GPL-3.0-or-later
from people import *

def outfit(b,h):
    for i,k in enumerate(h.K):
        if k=="wrist":
            h.V[i]+=.025*b.d2*[np.sign(h.V[i][0]),1,1]
            h.C[i][:]=.96
    tee=top(b,dict(T=ease(b.T,.009),hem=.937,rows=9,sleeve=.387,
                   ra=[.068,.064,.061,.05,.03]),N=24,slot=SI["layer"])
    sleevefolds(b,tee,.008)
    for side in [tee.sl,tee.sr]:
        for i in side[-2]: tee.C[i]*=.64
    edge_in(tee,.004,.04,SI["layer"])
    collar(tee,[(-.003,.009),(-.015,.009),(-.021,-.014)],SI["layer"])
    shorts=trousers(b,dict(T=trT(b,.009),rl=[.097,.092,.09,.08,.07],
                    waist=1.008,up=6,under=(.90,.021,False),shorts=True,amp=.009),N=20)
    # Long creases radiating from the hip, deepening toward the hem.
    for side in [shorts.sl,shorts.sr]:
        for k,row in enumerate(side[1:]):
            for j,i in enumerate(row):
                x,y,z=shorts.V[i]
                angle=np.arctan2(y,abs(x)-.10)
                fold=np.cos(6*angle+z*9)+.55*np.cos(4*angle-z*14)
                shorts.V[i]+=.0038*fold*min(1,k/3)*A([np.sign(x)*np.cos(angle),np.sin(angle),0])
                shorts.C[i]*=.82+.17*fold
    shoe=shoes(b,dict(sole=.014,wide=1.12,high=.079,laces=False),.272)
    # Dark returns inside the cloth meet the limb, even seen end-on.
    for cloth in [tee,shorts]:
        n=len(cloth.F)
        for side in [cloth.sl,cloth.sr]:
            ring=side[-1]
            loop=cloth.returns[ring[0]]
            pts=cloth.P()[loop]
            end=cloth.v(pts.mean(0)+.46*(pts-pts.mean(0)),.22)
            cloth.strip(loop,end,SI["layer" if cloth==tee else "trousers"])
            cloth.f(end,SI["layer" if cloth==tee else "trousers"])
        cloth.follow(A([i<n and max(q)<=max(cloth.sr[-1]) for i,q in enumerate(cloth.F)]))
    tee.f(tee.grid[-1],SI['layer'])
    tee.rider=True
    tee.fit=arm_clearance
    return [h,tee,shorts,shoe,limbs(b,h),vest(),shades(b)]

def arm_clearance(b,P,W):
    # Leave room for the foam during the inward swing. Fade to the exact
    # hand and shoulder positions so the grip and the armhole stay closed.
    q=mir(P)
    t,_=b.along(q,b.armline())
    side=np.sign(P[:,0])
    arm=sst(.168,.206,q[:,0])*sst(.89,1.04,P[:,2])
    amp=np.interp(t,[0,.15,.23,.31,.4,.515],[0,.8,1,1,.65,0])*.051*arm
    P[:,0]+=amp*side*.88
    P[:,2]+=amp*.47
    hold=.186*sst(.04,.2,t)*sst(.5,.36,t)*arm
    W*=1-hold[:,None]
    for g,s in [(1,"L"),(-1,"R")]:
        W[:,BI["clav."+s]]+=hold*(side==g)

def limbs(b,h):
    m=Part("limbs","legs")
    m.fit=arm_clearance
    for g in (1,-1):
        for arm in (False,True):
            # height or distance down arm, transverse and sagittal radii, rear offset (mm)
            rows=([(152,50,51,0),(215,46,48,0),(259,41,42,1),(280,40,42,4),
                   (301,41,40,2),(337,45,43,0),(377,42,40,-2),(448,32,31,0),
                   (478,29,30,0),(500,26,28,0),(520,19,25,0)] if arm else
                  [(625,68,71,0),(567,61,64,1),(532,58,60,0),(505,57,60,-4),
                   (483,55,56,-4),(457,51,51,1),(422,53,55,6),(376,58,64,13),
                   (335,55,61,12),(277,45,51,10),(196,32,39,7),(135,29,34,4),
                   (101,33,36,1),(78,30,35,0),(53,26,30,0)])
            prev=None
            for t,w,r,dy in rows:
                a=np.arange(20 if arm else 14)*2*np.pi/(20 if arm else 14)
                if arm:
                    c=b.SH+min(.28,t*.001)*b.d1+max(0,t*.001-.28)*b.d2
                    d=unit(b.d1 if t<280 else b.d2)
                else:
                    c=A([.102,np.interp(t,[88,495],[.016,-.010]),t*.001])
                    d=A([0,0,-1])
                x=unit(np.cross(d,[0,1,0]))
                points=c+.001*(np.outer(w*np.cos(a),x)+np.outer(r*np.sin(a)-dy,np.cross(d,x)))
                if arm and t>=497:
                    palm=h.P()[(A(h.K)=="wrist") & (h.P()[:,0]*g>0)]
                    palm=palm*[g,1,1]
                    palm=palm[np.argsort(np.arctan2((palm-c)@np.cross(d,x),(palm-c)@x)%(2*np.pi))]
                    palm+=b.d2*(t-520)*.001
                    points=points*(520-t)/42+palm*(t-478)/42
                tone=.67 if t in (625,152,53) else .97-.10*np.cos(a*2)**8*(t in (457,280))
                ring=m.v(points*[g,1,1],tone,"sleeve" if arm else "legs")
                if prev: m.strip(*( (prev,ring) if g>0 else (ring,prev)),SI["skin"])
                if arm and t==520:
                    for i in ring:m.K[i]="hand"
                prev=ring

    return m

def shades(b):
    m=Part("glasses","head")
    for g in (1,-1):
        def point(x,y,z): return b.eye+A([g*x,y,z])*.001
        upper=[]; lower=[]
        for x,y,z,h in [(7,-102,3,8),(15,-101,-1,16),(30,-98,-3,19),(49,-91,-1,19),(63,-79,2,16),(73,-58,6,10)]:
            upper.append(point(x,y,z+h)); lower.append(point(x,y+3,z-h))
        rows=[m.v(A(lower)* (1-t)+A(upper)*t,A([.32,.46,.61])*v) for t,v in [(0,.38),(.65,.75),(1,1.55)]]
        for a,c in zip(rows,rows[1:]):
            m.strip(a if g>0 else c,c if g>0 else a,11,False)
        for path,r in [(upper+[point(79,-18,11),point(81,22,10),point(79,45,1)],3.7),
                       (lower+[upper[-1]],1.9),([upper[0],point(0,-102,11)],3),
                       ([point(79,39,5),point(72,68,-4),point(56,96,-9),point(32,108,-11),point(0,115,-12)],2.8)]:
            cord(m,path,r*.001,11,"head",5)
    return m

def vest():
    m=Part("vest","foam")
    # Centre to armhole, up over the shoulder. Each row gives height, inside
    # and outside x and front/back depths from the centre plane, in mm.
    profile=[
        (1055,5,168,139,134),(1064,5,173,149,144),(1140,5,176,151,146),
        (1149,5,174,146,141),(1154,5,172,137,132),(1160,5,174,147,142),
        (1168,5,177,153,148),(1240,5,177,156,155),(1249,5,172,151,150),
        (1254,5,169,141,140),(1260,5,170,152,152),(1270,5,168,158,159),
        (1344,5,145,159,171),(1354,5,143,153,165),(1360,5,142,143,155),
        (1367,7,141,151,162),(1385,20,141,145,157),(1420,51,145,125,142),
        (1464,72,151,86,111),(1496,77,151,47,83),(1510,77,148,12,48)]
    us=[0,.055,.32,.6,.81,.95,1]
    def pt(g,d,z,u):
        _,lo,hi,f,b=[np.interp(z,axis,col) for col in cols]
        k=np.interp(z,[1250,1344,1510],[1,.64,.14])
        return A([g*(lo+(hi-lo)*u),18+d*((f if d<0 else b)-k*(52*u**3+8*u)),z-15*u*max(0,(z-1410)/100)])
    cols=list(zip(*profile));axis=cols[0]
    for g in (1,-1):
        for d in (-1,1):
            grid=[]
            for z,*_ in profile:
                tone=.26 if z in (1154,1254,1360) else .71 if z in (1055,1149,1160,1249,1260,1354,1367) else 1
                row=m.v(A([pt(g,d,z,u) for u in us])*.001,tone*A([.55,.93,1,1,.97,.9,.61]))
                if grid: m.strip(grid[-1],row,1,False)
                grid.append(row)
            inner=[]
            for row in grid:
                p=m.P()[row]; k=np.clip((p[:,2]-1.425)/.07,0,1)
                r=m.v(p-np.stack([.009*g*np.linspace(0,1,len(row)),d*.036*(1-k),.036*k],1),.31)
                if inner:m.strip(inner[-1],r,1,False)
                inner.append(r)
            m.strip(grid[0],inner[0],1,False)
            for i in (0,-1):
                m.strip([r[i] for r in grid],[r[i] for r in inner],1,False)
            if d<0: front,under=grid[-1],inner[-1]
            else:
                m.strip(front,grid[-1],1,False);m.strip(under,inner[-1],1,False)
                for i in (0,-1):m.f([front[i],grid[-1][i],inner[-1][i],under[i]],1)
        last=None
        for z in [1058,1070,1160,1240,1264]:
            row=m.v(A([[g*x,y,z] for x,y in [(157,-68),(183,-42),(191,7),(187,59),(161,96)]])*.001,[.35,.8,1,.8,.35])
            if last: m.strip(last,row,10,False)
            last=row
    m.orient(lambda p: column(p,ease(man().T,.03),2.5),None)
    # Correct the winding around rolled edges from the exterior sheets.
    done=A([all(m.C[i][0] != .31 for i in q) and max(m.V[i][2] for i in q)<1.40 for q in m.F])
    m.follow(done)
    def box(x,y,z,w,h,depth,tone):
        rows=[]
        for dy,k in [(0,1),(-depth,.9)]:
            bevel=min(3,w*.2,h*.2)
            corners=[(-w/2+bevel,-h/2),(w/2-bevel,-h/2),(w/2,-h/2+bevel),(w/2,h/2-bevel),
                     (w/2-bevel,h/2),(-w/2+bevel,h/2),(-w/2,h/2-bevel),(-w/2,-h/2+bevel)]
            row=m.v(A([[x+a*k,y+dy,z+b*k] for a,b in corners])*.001,tone*k)
            rows.append(row)
        m.strip(*rows[::-1],11); m.f(rows[1],11); m.f(rows[0][::-1],11)
    for d in (-1,1):
        last=None
        for z,*_ in profile[:16]:
            p=pt(1,d,z,0); p[1]+=d*2
            row=m.v(A([p*[-1,1,1],p])*.001,.45)
            if last: m.strip(last if d<0 else row,row if d<0 else last,11 if d<0 else 1,False)
            last=row
    for z in (1101,1200,1304):
        for g in (-1,1):
            last=None
            for dz,t in [(-17,.42),(-14,.85),(14,.85),(17,.42)]:
                row=m.v(A([pt(g,-1,z+dz,u)+[0,-4,0] for u in us]+[[g*182,-44,z+dz],[g*194,6,z+dz],[g*191,58,z+dz],[g*165,105,z+dz]] if z<1250 else [pt(g,-1,z+dz,u)+[0,-4,0] for u in us]+[[g*154,-85,z+dz]])*.001,t)
                if last: m.strip(last if g>0 else row,row if g>0 else last,11,False)
                last=row
        y=pt(1,-1,z,0)[1]-6
        box(-10,y,z,48,46,13,.29)
        box(20,y,z,20,19,10,.93)
        for g in (-1,1):
            box(19,y,z+g*18,16,8,12,.54)
            box(39*g,y+4,z,8,44,12,.94)
        box(-12,y-13,z,36,35,3,1.)
        box(-12,y-16,z,24,24,1,.28)
        for g in (-1,1):
            box(g*53,y+2,z,7,39,7,.34)
            box(17,y-11,z+g*18,16,8,4,1.)
            box(-12,y-17,z+g*5,13,2,1,.92)
    box(0,-142,1340,13,28,9,.95)
    box(0,-151,1337,6,12,1,.2)
    P=m.P()
    P[:,0]*=.94+.06*sst(1.25,1.40,P[:,2])
    m.put(P)
    return m
