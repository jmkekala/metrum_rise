# SPDX-License-Identifier: GPL-2.0-only

"""Nilsiä Church exterior. Run in background Blender, from the repository root."""
import math
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Vector, geometry

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[2] / "scripts")]
import asset_build
import downpipes
import facade_atlas as art
import handrails
import roof_safety

BLENDER_MIN = asset_build.BLENDER_MIN
asset_build.check_toolchain()
ASSET = "nilsia_church"
BUILD = asset_build.Asset(ASSET, str(HERE), ["tahko_quartzite"], "tahko_quartzite")
TOWER_Y = -16.6
FRONT = TOWER_Y - 3.5
SPIRE_FOOT = 24.64
SPIRE_TIP = 40.06
CROSS_TOP = 41.42
STEPS = [(-.12,0),(-.12,.57),(.84,.57),(.84,.38),(1.20,.38),(1.20,.19),(1.56,.19),(1.56,0)]
FLIGHTS = [handrails.Flight(-1.89,1.89,FRONT,-1,STEPS,side=side) for side in ("right","left")]
# Hardware swatches in the metal cell are shared by close geometry and atlas artwork.
PATCH = {name: art.uv("metal", x, 3.5) for name,x in
         [("wood",-1.5),("black",-.5),("lamp",.5),("ladder",1.5)]}
def hardware_paint(name):
    return roof_safety.Paint(art.SIZE,patch=tuple(a*art.SIZE for a in PATCH[name]))

# On the pier beside the sanctuary lancet, up to the rake at this station.
EAVE = roof_safety.Eave((5.70,8.92),(5.70,14.72),8.21,.05,8.33,0)
ACCESS = roof_safety.WallLadder(EAVE,4.57,foot=.20)
ACCESS.length = EAVE.z_edge - ACCESS.foot
PIPES = []
for y,sign in [(-9,1),(9,-1)]:
    for side in (-1,1):
        x0,x1=sorted([side*5.2,side*12.55])
        if sign==-1:
            x0,x1=x1,x0
        length=abs(x1-x0)
        PIPES.append(downpipes.eave_pipe((x0,y),(x1,y),.54 if abs(x0)>10 else length-.54,
                                          6.8,6.85/4.5,.24))


def inside(x,y,poly):
    hit=False
    for (a,b),(c,d) in zip(poly,poly[1:]+poly[:1]):
        if (b>y)!=(d>y) and x < (c-a)*(y-b)/(d-b)+a:
            hit=not hit
    return hit


def arch(spec,n):
    cx,z,w,s,top,_=spec
    r=w/2
    if top<=s+.001:
        return [(cx-r,z),(cx+r,z),(cx+r,top),(cx-r,top)]
    rise=top-s
    off=(rise*rise-r*r)/(2*r)
    radius=r+off
    ang=math.atan2(rise,off)
    half=[(cx-off+radius*math.cos(ang*k/n),s+radius*math.sin(ang*k/n))
          for k in range(n+1)]
    return [(cx-r,z),(cx+r,z)]+half+[(2*cx-x,h) for x,h in reversed(half[:-1])]


class Solid:
    def __init__(self):
        self.verts=[]
        self.faces=[]
        self.uvs=[]
        self.index={}

    def face(self,points,uvs):
        ids=[]
        for p in points:
            key=tuple(round(float(v),6) for v in p)
            if key not in self.index:
                self.index[key]=len(self.verts)
                self.verts.append(key)
            ids.append(self.index[key])
        if len(set(ids))<3:
            return
        self.faces.append(ids)
        self.uvs.append(uvs)

    def flat(self,points,panel="ashlar"):
        # Fixed samples on short returns, hardware and edge metal.
        if panel=="gable_face":
            uv=art.uv("nave",1.25,8.72)
        else:
            uv=PATCH[panel] if panel in PATCH else art.uv(panel,0,1)
        self.face(points,[uv]*len(points))

    def object(self,name):
        me=bpy.data.meshes.new(name)
        me.from_pydata(self.verts,[],self.faces)
        uv=me.uv_layers.new(name="UVMap")
        for f,coords in zip(me.polygons,self.uvs):
            for j,p in zip(f.loop_indices,coords):
                uv.data[j].uv=p
        bm=bmesh.new()
        bm.from_mesh(me)
        bmesh.ops.remove_doubles(bm,verts=bm.verts[:],dist=.000012)
        bmesh.ops.recalc_face_normals(bm,faces=bm.faces[:])
        bm.to_mesh(me)
        bm.free()
        return bpy.data.objects.new(name,me)


def facade(mesh,outline,world,panel,level,origin=0):
    """Partition the wall at each opening and return the arched reveal to its closure."""
    def uv(p):
        if panel in ("stone","ashlar"):
            _,w,h=art.PANELS[panel]
            span=max(v[0] for v in outline)-min(v[0] for v in outline)
            height=max(v[1] for v in outline)-min(v[1] for v in outline)
            return art.uv(panel,p[0]*min(.96*w/span,1),p[1]*min(.96*h/height,1))
        return art.uv(panel,p[0],p[1]-origin)
    specs=art.OPENINGS.get(panel,[]) if level<2 else []
    if not specs:
        mesh.face([world(u,z,0) for u,z in outline],[uv(p) for p in outline])
        return
    holes=[]
    for spec in specs:
        path=[(x,z+origin) for x,z in arch(spec,7 if level==0 else 3)]
        if all(inside(x,z,outline) for x,z in path):
            holes.append((spec,path))
    if not holes:
        mesh.face([world(u,z,0) for u,z in outline],[uv(p) for p in outline])
        return
    points=list(outline)
    loops=[list(range(len(outline)))]
    for spec,path in holes:
        loops.append(list(range(len(points),len(points)+len(path))))
        points+=path
    verts,_,tris,*_=geometry.delaunay_2d_cdt([Vector(p) for p in points],[],loops,0,1e-7)
    for tri in tris:
        coords=[tuple(verts[k]) for k in tri]
        cx=sum(p[0] for p in coords)/3
        cz=sum(p[1] for p in coords)/3
        if inside(cx,cz,outline) and not any(inside(cx,cz,path) for _,path in holes):
            mesh.face([world(u,z,0) for u,z in coords],[uv(p) for p in coords])
    for spec,path in holes:
        depth={"portal":.52,"louvre":.36,"tracery":.29}.get(spec[-1],.16)
        if panel=="nave":
            depth=.085
        back=[world(u,z,depth) for u,z in path]
        if spec[-1]=="tracery":
            cx,sill,width,spring,top,kind=spec
            inner=arch((cx,sill+.115,width-.23,spring,top-.13,kind),7 if level==0 else 3)
            for j,p in enumerate(path):
                k=(j+1)%len(path)
                points=[back[j],back[k],world(*inner[k],depth),world(*inner[j],depth)]
                mesh.flat(points,"wood")
                mesh.flat([world(*inner[j],depth),world(*inner[k],depth),
                           world(*inner[k],depth+.13),world(*inner[j],depth+.13)],"wood")
            mesh.face([world(*p,depth+.13) for p in inner],[uv(p) for p in inner])
        else:
            mesh.face(back,[uv(p) for p in path])
        for j,(u,z) in enumerate(path):
            k=(j+1)%len(path)
            v,h=path[k]
            ret=[world(u,z,0),world(v,h,0),back[k],back[j]]
            mesh.face(ret,[art.uv("ashlar",a,b) for a,b in
                           [(-.2,.5),(-.2,.5+math.hypot(v-u,h-z)),(.1,.5+math.hypot(v-u,h-z)),(.1,.5)]])


def gable(name,cx,cy,width,start,end,eave,ridge,along_x,ends,side,level,over=.24,rake=.12,shared=()):
    """Local u crosses the ridge. v runs along it, from start to end."""
    m=Solid()
    r=width/2
    def P(u,v,z):
        return (cx+v,cy+u,z) if along_x else (cx+u,cy+v,z)
    bottom=-.02
    if level==3:
        if name=="Transverse gable":
            start,end=-12.79,12.79
        if name=="Offset rear entry":
            end=22.13
    breaks=[start,-5.20,5.20,end] if side=="wing" else [start,end]
    profile=[(-r,bottom),(r,bottom),(r,eave),(0,ridge),(-r,eave)]
    for a,b in zip(breaks,breaks[1:]):
        m.flat([P(u,v,bottom) for u,v in [(-r,a),(r,a),(r,b),(-r,b)]])
    for v,sign,panel in [(start,1,ends[0]),(end,-1,ends[1])]:
        facade(m,profile,lambda u,z,d:P(u,v+sign*d,z),panel,level)
    for s in (-1,1):
        for a,b in zip(breaks,breaks[1:]):
            panel="side_door" if side=="wing" and s not in shared and (a>=5 or b<=-5) else ("stone" if side=="wing" else side)
            mid=(a+b)/2
            outline=[(a-mid,bottom),(b-mid,bottom),(b-mid,eave),(a-mid,eave)]
            facade(m,outline,lambda u,z,d:P(s*(r-d),u+mid,z),panel,level)
            pts=[P(0,a,ridge),P(s*r,a,eave),P(s*r,b,eave),P(0,b,ridge)]
            m.face(pts,[art.uv("roof",u,z) for u,z in [(-5.94,8.9),(-5.94,.1),(5.94,.1),(5.94,8.9)]])
    body=m.object(name)
    if level==3:
        return [body]
    roof=Solid()
    # A thin shell with a pitched soffit. Twin gables meet in a common valley.
    ra,rb=[r+(0 if s in shared else over) for s in (-1,1)]
    slope=(ridge-eave)/r
    a,b=start-rake,end+rake
    for sign,radius in [(-1,ra),(1,rb)]:
        u=sign*radius
        edge=ridge-radius*slope
        runs=max(1,math.ceil((b-a)/11.88))
        for j in range(runs):
            v0=a+(b-a)*j/runs
            v1=a+(b-a)*(j+1)/runs
            half=(v1-v0)/2
            height=min(9.85,math.hypot(radius,ridge-edge))
            for dz in (-.045,.13):
                points=[P(0,v0,ridge+dz),P(u,v0,edge+dz),P(u,v1,edge+dz),P(0,v1,ridge+dz)]
                roof.face(points,[art.uv("roof",x,y) for x,y in [(-half,height),(-half,.1),(half,.1),(half,height)]])
            roof.flat([P(u,v0,edge-.045),P(u,v1,edge-.045),P(u,v1,edge+.13),P(u,v0,edge+.13)],"roof")
        for v in (a,b):
            roof.flat([P(0,v,ridge-.045),P(u,v,edge-.045),P(u,v,edge+.13),P(0,v,ridge+.13)],"roof")
    return [body,roof.object(name+" sheet")]


def loft(name,cx,cy,rings,n,panels,phase=0):
    """Level rings with independent radii keep the courses level up each facet."""
    m=Solid()
    def ring(z,rx,ry):
        return [(cx+rx*math.cos(phase+2*math.pi*k/n),cy+ry*math.sin(phase+2*math.pi*k/n),z) for k in range(n)]
    layers=[ring(*row) for row in rings]
    m.flat(layers[0])
    if panels[-1]=="ashlar":
        m.face(layers[-1],[art.uv("ashlar",(x-cx)*.72,3+(y-cy)*.72)
                           for x,y,z in layers[-1]])
    else:
        m.flat(layers[-1])
    for j,(a,b) in enumerate(zip(layers,layers[1:])):
        panel=panels[j]
        for k in range(n):
            l=(k+1)%n
            pts=[a[k],a[l],b[l],b[k]]
            w=math.dist(a[k],a[l]); w2=math.dist(b[k],b[l])
            _,tw,th=art.PANELS[panel]
            if panel=="turret":
                # Two stair lights per revolution, with vertical stagger between the two runs.
                uv=[art.uv(panel,((t%(n//2))/(n//2)-.5)*tw,z) for t,z in
                    [(k,a[k][2]),(l,a[l][2]),(l,b[l][2]),(k,b[k][2])]]
                if l%(n//2)==0:
                    uv[1]=art.uv(panel,tw/2,a[l][2]); uv[2]=art.uv(panel,tw/2,b[l][2])
            elif panel=="spire":
                # Adjacent facets take different cuts of the same bedding.
                # Keep vertical coordinates continuous through the foot ring.
                mid=(-1.50,.32,1.56,-.63,1.06,-1.18,.70,-.18)[k]
                uv=[art.uv(panel,mid+u,z-SPIRE_FOOT+.18) for u,z in
                    [(-w/2,a[k][2]),(w/2,a[l][2]),(w2/2,b[l][2]),(-w2/2,b[k][2])]]
            else:
                w=min(w,tw*.98); w2=min(w2,tw*.98)
                dz=rings[j+1][0]-rings[j][0]
                h=min(th*.97,math.hypot(dz,(w-w2)/2) if panel=="roof" else dz)
                uv=[art.uv(panel,u,z) for u,z in [(-w/2,.02),(w/2,.02),(w2/2,h+.02),(-w2/2,h+.02)]]
            if b[l]==b[k]:
                pts,uv=pts[:3],uv[:3]
            m.face(pts,uv)
    return m.object(name)


def square(name,cx,cy,r,z0,z1,panels,level):
    m=Solid()
    for sign in (-1,1):
        outline=[(-r,z0),(r,z0),(r,z1),(-r,z1)]
        for axis,panel in [(0,panels[0 if sign<0 else 1]),(1,panels[2])]:
            def P(u,z,d):
                return (cx+u,cy+sign*(r-d),z) if axis==0 else (cx+sign*(r-d),cy+u,z)
            facade(m,outline,P,panel,level,origin=(z0 if panel=="belfry" else 0))
    for z in (z0,z1):
        corners=[(-1,-1),(1,-1),(1,1),(-1,1)]
        m.face([(cx+a*r,cy+b*r,z) for a,b in corners],
               [art.uv("ashlar",a*2.4,3+b*2.8) for a,b in corners])
    return m.object(name)


def extrude(name,outline,point,panel="ashlar"):
    m=Solid()
    rings=[[point(x,z,k) for x,z in outline] for k in (0,1)]
    def surface(points):
        if panel!="steps":
            m.flat(points,panel)
            return
        # Project dressed granite across each tread and up the risers.
        n=(Vector(points[1])-Vector(points[0])).cross(Vector(points[2])-Vector(points[0]))
        a,b=(0,1) if abs(n.z)>max(abs(n.x),abs(n.y)) else (1 if abs(n.x)>abs(n.y) else 0,2)
        mid_a=sum(v[a] for v in points)/len(points)
        mid_b=sum(v[b] for v in points)/len(points)
        m.face(points,[art.uv("metal",(v[a]-mid_a)*.79,2.13+.69*(v[b]-mid_b))
                       for v in points])
    for ring in rings:
        surface(ring)
    for i in range(len(outline)):
        j=(i+1)%len(outline)
        surface([rings[0][i],rings[1][i],rings[1][j],rings[0][j]])
    return m.object(name)


def hood(level):
    # The dressed portal steps forward twice, casting its own shadow.
    parts=[]
    for w,top,band,front in [(2.18,4.36,.34,.17),(2.86,4.70,.33,.36)]:
        inner=arch((0,.40,w,3.02,top,"portal"),7 if level==0 else 3)
        outer=arch((0,.40,w+band*2,3.02,top+band,"portal"),7 if level==0 else 3)
        m=Solid()
        for j in range(1,len(inner)):
            k=(j+1)%len(inner)
            for path,dist in [(inner,front),(outer,front)]:
                u,z=path[j]; v,h=path[k]
                m.flat([(u,FRONT+.02,z),(v,FRONT+.02,h),(v,FRONT-dist,h),(u,FRONT-dist,z)])
            for dist in (-.02,front):
                path=[inner[j],inner[k],outer[k],outer[j]]
                m.face([(u,FRONT-dist,z) for u,z in path],[art.uv("tower",u,z) for u,z in path])
        for j in (0,1):
            m.flat([(p[j][0],FRONT-d,p[j][1]) for p,d in [(inner,-.02),(inner,front),(outer,front),(outer,-.02)]])
        parts.append(m.object("Portal archivolt"))
    return parts


def tower(level):
    parts=[square("West tower",0,TOWER_Y,3.5,-.025,18.3,("tower","tower_side","tower_side"),level)]
    def course(name,rings,panel):
        parts.append(loft(name,0,TOWER_Y,[(z,r*math.sqrt(2),r*math.sqrt(2)) for z,r in rings],
                          4,[panel]*(len(rings)-1),math.pi/4))
    if level<3:
        course("Cornice",[(17.98,3.48),(18.15,3.69),(18.38,3.69)],"ashlar")
    skirt=[(18.20,4.04),(18.36,4.04),(19.98,3.07)]
    if level==3:
        skirt=[skirt[0],skirt[-1]]
    course("Hipped sheet-metal belfry skirt",skirt,"roof")
    parts.append(square("Bell chamber",0,TOWER_Y,3.11,19.88,24.58,("belfry",)*3,level))
    if level<3:
        course("Bell cornice",[(24.44,3.09),(24.55,3.20),(24.68,3.15)],"ashlar")
    # The octagon stands inside the square wall head. A narrow plinth
    # first takes the spring of the spire, tapering to the cross socket.
    # One ring rounds the lower third, 0.20 m proud of a straight taper.
    foot = [(SPIRE_FOOT,2.36),(25.04,2.32)] if level<3 else [(24.55,2.36)]
    spire = foot + [(29.72,1.85),(SPIRE_TIP,.16)]
    parts.append(loft("Octagonal quartzite spire",0,TOWER_Y,
        [(z,r,r) for z,r in spire],8,["spire"]*(len(spire)-1),math.pi/8))
    sides=(12,6,6,4)[level]
    for x in (-2.90,2.90):
        for y in (-2.90,2.90):
            rings=[(19.24,.52),(24.77,.52),(24.90,.62),(25.06,.62),
                   (25.18,.52),(28.00,.098),(28.09,.145),(28.20,.12),(28.32,0)]
            if level in (1,2):
                rings=[rings[i] for i in (0,1,3,5,8)]
            elif level==3:
                rings=[(24.54,.55),(25.08,.55),(28.32,0)]
            parts.append(loft("Stone pinnacle",x,TOWER_Y+y,[(z,r,r) for z,r in rings],sides,
                              ["ashlar"]*(len(rings)-1),math.pi/sides))
    if level<3:
        parts.append(loft("Cross socket",0,TOWER_Y,[(39.97,.16,.16),(40.12,.31,.31),
            (40.27,.27,.27),(40.38,.13,.13)],8,["ashlar"]*3))
    cross=[(-.09,-1.43),(.09,-1.43),(.09,-.66),(.45,-.66),(.45,-.48),
           (.09,-.48),(.09,0),(-.09,0),(-.09,-.48),(-.45,-.48),(-.45,-.66),(-.09,-.66)]
    parts.append(extrude("Finial cross",cross,lambda x,z,k:(x,TOWER_Y-.085+.17*k,CROSS_TOP+z),"metal"))
    parts.append(extrude("Portal flight",STEPS if level<3 else [(-.12,0),(-.12,.57),(.84,.57),(1.56,0)],lambda d,z,k:(-1.89+3.78*k,FRONT-d,z-.001),"steps"))
    if level<2:
        parts+=hood(level)
    return parts


def sacristy(level):
    # Rectangular lower east annex with three visible hipped planes.
    m=Solid()
    x0,x1=-4.4,4.4
    y0,y1=13.50,20.10
    h=5.15
    for x,panel in [(x0,"service"),(x1,"rear_door")]:
        mid=(y0+y1)/2
        outline=[(-3.3,-.015),(3.3,-.015),(3.3,h),(-3.3,h)]
        facade(m,outline,lambda u,z,d:(x-math.copysign(d,x),mid+u,z),panel,level)
    for y,panel in [(y0,"stone"),(y1,"rear")]:
        facade(m,[(x0,-.015),(x1,-.015),(x1,h),(x0,h)],
               lambda u,z,d:(u,y+(-d if y==y1 else d),z),panel,level)
    for z in (-.015,h):
        m.flat([(x0,y0,z),(x1,y0,z),(x1,y1,z),(x0,y1,z)])
    roof=Solid()
    a,b=x0-.25,x1+.25
    f,t=y0-.22,y1+.25
    e=h+.06
    ring=[(a,f,e),(b,f,e),(b,t,e),(a,t,e)]
    # Hip narrows to a short longitudinal ridge against the high east gable.
    p=(0,f+.42,11.45); q=(0,t-4.13,11.45)
    base=[(x,y,z-.14) for x,y,z in ring]
    roof.flat(base,"roof")
    for j in range(4):
        k=(j+1)%4
        roof.flat([base[j],base[k],ring[k],ring[j]],"roof")
        face=[ring[j],ring[k]]+[[p],[q,p],[q],[p,q]][j]
        uv=[art.uv("roof",(v[0] if j%2==0 else v[1]-(f+t)/2),v[2]-e+.08) for v in face]
        roof.face(face,uv)
    return [m.object("Sacristy"),roof.object("Sacristy hip")]


def vent(x,y,z,axis,sign,level):
    # Low arched sheet hood emerges upslope directly out of the parent sheet.
    m=Solid()
    n=8 if level==0 else 4
    arch_pts=[(.57*math.cos(k*math.pi/n),.35*math.sin(k*math.pi/n)) for k in range(n+1)]
    arch_pts += [(-.57,-.19),(.57,-.19)]
    def P(u,d,h):
        return (x+u,y+sign*d,z+h) if axis=="y" else (x+sign*d,y+u,z+h)
    a=[P(u,0,h) for u,h in arch_pts]
    b=[P(u*.9,-.68,h+.17) for u,h in arch_pts]
    m.flat(a,"metal")
    m.flat(b,"roof")
    for j in range(len(a)):
        k=(j+1)%len(a)
        m.flat([a[j],a[k],b[k],b[j]],"roof")
    return m.object("Eyebrow vent")


def elevation(origin, across, outside):
    """Map horizontal facade distance, height and outward projection to the plan."""
    x,y=origin
    return lambda u,z,d:(x+u*across[0]+d*outside[0],y+u*across[1]+d*outside[1],z)


def sill(world, spec):
    cx,z,w,_,_,_=spec
    profile=[(-.19,z+.012),(.24,z-.14),(.24,z-.205),(-.19,z-.045)]
    return extrude("Folded oxide-red sill",profile,
                   lambda d,h,k:world(cx+(k-.5)*(w+.27),h,d),"roof")


def frame_grid(world, spec, level):
    cx,sill_z,w,spring,top,kind=spec
    r=w/2
    back=.42 if w>2.5 else .215
    profile=arch(spec,7 if level==0 else 3)
    curve=profile[2:]
    def crown_at(u):
        for (a,z),(b,h) in zip(curve,curve[1:]):
            if b<=u<=a and a-b>1e-6:
                return h+(z-h)*(u-b)/(a-b)
        return spring
    def bar(name,outline,front):
        if level==1:
            # Housed in the perimeter frame at the ends. Set the transoms a
            # rebate behind the stiles so the bars need no cuts into the glazing.
            rear,thick=(.034,.066) if name=="Timber transom" else (.108,.057)
            return extrude(name,outline,lambda u,h,k:world(u,h,-back+rear+k*thick),"wood")
        thickness=front if w>2.5 else front*.75
        return extrude(name,outline,lambda u,h,k:world(u,h,-back-.012+k*thickness),"wood")
    cols=4 if w>2.5 else 2
    parts=[]
    for j in range(1,cols):
        u=cx-r+j*w/cols
        a,b=u-.067,u+.067
        parts.append(bar("Timber mullion",[(a,sill_z+.035),(b,sill_z+.035),
                         (b,crown_at(b)-.045),(a,crown_at(a)-.045)],.167))
    z=sill_z+1.87
    while z<top-.5:
        extent=r
        if z>spring:
            for (a,za),(b,zb) in zip(curve,curve[1:]):
                if za<=z<=zb and zb>za:
                    extent=a+(b-a)*(z-za)/(zb-za)
                    break
        reach=extent-.042
        parts.append(bar("Timber transom",[(cx-reach,z-.072),(cx+reach,z-.072),
                         (cx+reach,z+.072),(cx-reach,z+.072)],.143))
        z+=1.87
    return parts


def globe(world, z, offset, level):
    """Porcelain globe in a dark circular socket. Its face samples the lamp mask."""
    m=Solid()
    rings=[]
    n=10 if level==0 else 6
    for d,r in [(-.022,.135),(.040,.135),(.048,.108),(.112,.106),(.168,.065),(.186,.022)]:
        rings.append([world(r*math.cos(2*math.pi*i/n),z+r*math.sin(2*math.pi*i/n),offset+d)
                      for i in range(n)])
    m.flat(rings[0],"black")
    for j,(a,b) in enumerate(zip(rings,rings[1:])):
        for i in range(n):
            k=(i+1)%n
            m.flat([a[i],a[k],b[k],b[i]],"black" if j<2 else "lamp")
    m.flat(rings[-1],"lamp")
    return m.object("Globe on circular socket")


def plinth_run(world,lo,hi):
    # Return to the wall through a bevel at the head of the rock-faced footing.
    m=Solid()
    profile=[(-.045,-.009),(.066,-.009),(.066,.685),(.018,.767),(-.045,.767)]
    rings=[[world(u,z,d) for d,z in profile] for u in (lo,hi)]
    for ring in rings:
        m.flat(ring,"metal")
    # Long walls use several metre-scale cuts of the same foundation course.
    count=max(1,math.ceil((hi-lo)/10.8))
    for i in range(count):
        a=lo+(hi-lo)*i/count
        b=lo+(hi-lo)*(i+1)/count
        for j,(d,z) in enumerate(profile):
            e,h=profile[(j+1)%len(profile)]
            points=[world(a,z,d),world(b,z,d),world(b,h,e),world(a,h,e)]
            uv=[art.uv("stone",u,v) for u,v in
                [((a-b)/2,.018+.89*z),((b-a)/2,.018+.89*z),
                 ((b-a)/2,.018+.89*h),((a-b)/2,.018+.89*h)]]
            m.face(points,uv)
    return m.object("Chamfered foundation course")


def small_hood(world,level):
    # A projected gable over the lancet. The pointed underside clears the glass.
    outer=[(-1.61,6.59),(0,10.29),(1.61,6.59)]
    inner=[(-1.33,6.48),(0,9.68),(1.33,6.48)]
    parts=[extrude("Lancet gablet coping",outer+inner[::-1],
                   lambda u,z,k:world(u,z,-.07+.39*k))]
    # The gable face stands proud with the coping. Its underside traces the
    # dressed arch so a band of rough fieldstone cannot cut across the hood.
    curve=arch((0,5.9,2.64,6.01,7.71,"tracery"),5 if level==0 else 2)[2:]
    spandrel=[(-1.53,6.66),(0,10.23),(1.53,6.66)]+curve
    parts.append(extrude("Lancet gablet face",spandrel,
                         lambda u,z,k:world(u,z,-.08+.31*k),"gable_face"))
    roof=[(-1.64,6.62),(0,10.40),(1.64,6.62),(1.58,6.59),(0,10.24),(-1.58,6.59)]
    if level==0:
        parts.append(extrude("Gablet sheet roof",roof,lambda u,z,k:world(u,z,-.17+.52*k),"roof"))
    x,y,_=world(0,0,.16)
    rings=[(10.15,.16,.16),(10.44,.20,.20),(10.54,.145,.145),(10.82,.11,.11),(10.96,0,0)]
    if level:
        rings=[rings[i] for i in (0,1,4)]
    parts.append(loft("Gablet pinnacle",x,y,rings,4 if level else 6,["ashlar"]*(len(rings)-2)+["metal"]))
    return parts


def valley_head(sign,level):
    """A folded chute from the valley turns beside the buttress into a hopper."""
    world=elevation((sign*12.55,0),(0,sign),(sign,0))
    m=Solid()
    # Sections along the rain's path, horizontal until the last vertical drop.
    sections=[(.00,.045,6.98,.26),(.13,.27,6.85,.24),(.59,.28,6.47,.18),
              (.68,.21,6.31,.16),(.68,.20,5.72,.16)]
    rings=[]
    for u,d,z,w in sections:
        rings.append([world(u+a*w/2,z,d+b*.075) for a,b in [(-1,-1),(1,-1),(1,1),(-1,1)]])
    m.flat(rings[0],"roof")
    m.flat(rings[-1],"roof")
    for a,b in zip(rings,rings[1:]):
        for i in range(4):
            j=(i+1)%4
            m.flat([a[i],a[j],b[j],b[i]],"roof")
    parts=[m.object("Valley discharge chute")]
    m=Solid()
    rings=[]
    for z,w,d0,d1 in [(5.35,.17,.06,.24),(5.60,.46,-.016,.39),(5.92,.46,-.016,.39),
                       (5.92,.39,.018,.355),(5.66,.31,.045,.30)]:
        rings.append([world(.68+a*w/2,z,d) for a,d in [(-1,d0),(1,d0),(1,d1),(-1,d1)]])
    m.flat(rings[0],"roof")
    for a,b in zip(rings,rings[1:]):
        for i in range(4):
            j=(i+1)%4
            m.flat([a[i],a[j],b[j],b[i]],"roof")
    m.flat(rings[-1],"metal")
    parts.append(m.object("Open valley hopper"))
    pipe=downpipes.slab_pipe((sign*12.62,-sign*4.5),(sign*12.62,sign*4.5),5.18,5.35)
    parts.append(asset_build.to_object(downpipes.solid(pipe,8 if level==0 else 4,
                 level==0,art.PIPE_STRIP,art.SIZE),"Valley fall pipe"))
    return parts


def elevation_details(level):
    if level==3:
        ramp=[(-.08,-.008),(-.08,.28),(.64,-.008)]
        return [extrude("Rear porch threshold",ramp,
                        lambda d,z,k:(-2.42+(k-.5)*1.62,22+d,z))]
    parts=[]
    def foot(world,a,b,gap=0):
        if level==0:
            for lo,hi in ([(a,-gap),(gap,b)] if gap else [(a,b)]):
                parts.append(plinth_run(world,lo,hi))
    def opening_details(world,panel):
        for spec in art.OPENINGS[panel]:
            cx,z,w,spring,top,kind=spec
            if kind in ("door","portal"):
                if level==0:
                    parts.append(globe(world,3.24 if kind=="portal" else top+.19,
                                       -.52 if kind=="portal" else 0,level))
                if kind=="door":
                    stairs=[(-.18,.002),(-.18,z),(.32,z),(.32,z/2),(.64,z/2),(.64,.002)]
                    parts.append(extrude("Service door steps",stairs,
                        lambda d,h,k:world((k-.5)*(w+.44),h,d),"steps"))
            elif kind!="louvre" and level<2:
                parts.append(sill(world,spec))
                if kind=="tracery" and (level==0 or w>2.5):
                    parts.extend(frame_grid(world,spec,level))
    for sign in (-1,1):
        def side(x,y):
            return elevation((sign*x,y),(0,1),(sign,0))
        for y in (-4.5,4.5):
            world=side(12.55,y)
            foot(world,-4.55,4.55)
            opening_details(world,"transept")
        for y in (-12.12,11.82):
            world=side(5.70,y)
            foot(world,-2.96,2.96)
            opening_details(world,"nave")
            if y>0:
                parts.extend(small_hood(world,level))
            for end in (-1,1):
                foot(elevation((sign*5.45,y+end*2.9),(1,0),(0,end)),-.29,.29)
        for end in (-1,1):
            world=elevation((sign*8.875,end*9),(1,0),(0,end))
            foot(world,-3.72,3.72,.65)
            opening_details(world,"side_door")
        world=side(4.4,16.8)
        foot(world,-3.35,3.35,.62 if sign>0 else 0)
        opening_details(world,"rear_door" if sign>0 else "service")
        foot(side(3.5,TOWER_Y),-3.54,3.54)
        foot(side(5.2,0),-15.66,14.66)
        parts.extend(valley_head(sign,level))
    for y,end in [(FRONT,-1),(TOWER_Y+3.5,1)]:
        world=elevation((0,y),(1,0),(0,end))
        foot(world,-3.55,3.55,1.12 if end==-1 else 0)
        if end==-1:
            opening_details(world,"tower")
    for y,end in [(-15.64,-1),(14.62,1)]:
        foot(elevation((0,y),(1,0),(0,end)),-5.25,5.25)
    rear=elevation((0,20.10),(1,0),(0,1))
    foot(rear,-4.466,4.466)
    opening_details(rear,"rear")
    porch=elevation((-2.42,22),(1,0),(0,1))
    foot(porch,-1.616,1.616,.62)
    opening_details(porch,"porch")
    for sign in (-1,1):
        foot(elevation((-2.42+sign*1.55,20.95),(0,1),(sign,0)),-1.19,1.10)
    if level==0:
        n=24
        parts.append(loft("Turret plinth",3.78,-14.85,[(-.011,2.13,2.13),(.685,2.13,2.13),
                          (.77,2.071,2.071)],n,["stone","stone"],math.pi/n))
    return parts


def check_layout():
    bad=[issue for flight in FLIGHTS for issue in handrails.problems(flight,"portal flight",door_w=2.18)]
    for pipe in PIPES:
        bad+=downpipes.problems(pipe,"transept rainwater head",[("door",3.0,4.35)])
    bad+=roof_safety.problems(ACCESS,"sanctuary service ladder",[("sanctuary lancet",1.90,3.90)])
    return bad


def build_lod(level):
    # Earth plan: two adjacent transverse ridges, both crossing the nave.
    parts=gable("Nave and sanctuary",0,0,10.4,-15.64,14.62,6.8,14.34,False,
                ("stone","stone"),"stone",level)
    for y,s in [(-4.5,1),(4.5,-1)]:
        parts+=gable("Transverse gable",0,y,9,-12.55,12.55,6.8,13.65,True,
                     ("transept","transept"),"wing",level,shared=(s,))
    for y in (-12.12,11.82):
        parts+=gable("Sanctuary lancet" if y>0 else "Nave lancet",0,y,5.8,-5.70,5.70,6.74,10.25,True,
                     ("nave","nave"),"stone",level,over=.075,rake=.05)
    parts+=sacristy(level)
    parts+=gable("Offset rear entry",-2.42,0,3.1,19.80,22.00,2.18,3.85,False,
                 ("stone","porch"),"stone",level,over=.13,rake=.13)
    parts+=tower(level)
    n=(24,16,12,8)[level]
    turret_rings=[(-.015,2.07,2.07),(13.25,2.07,2.07),(13.43,2.20,2.20),
                  (13.60,2.18,2.18),(16.82,.05,.05)]
    turret_skin=["turret","ashlar","roof","roof"]
    if level==3:
        turret_rings=[turret_rings[0],turret_rings[1],(16.82,0,0)]
        turret_skin=["turret","roof"]
    parts.append(loft("Round stair turret",3.78,-14.85,turret_rings,n,turret_skin,math.pi/n))
    # The battered rock-faced pier has flashing only on its top surface.
    for sign in (-1,1):
        pier=Solid()
        inner=12.48
        profile=[(inner,-.012),(13.12,-.012),(12.99,5.74),(12.79,6.96),(inner,7.04)]
        rings=[[(sign*u,y,z) for u,z in profile] for y in (-.49,.49)]
        def pier_uv(u,z):
            return art.uv("service",-2.89+u*.67,min(z,.78)+max(0,z-.78)*.66)
        for ring in rings:
            pier.face(ring,[pier_uv(u-12.7,z) for u,z in profile])
        for j in range(len(profile)):
            k=(j+1)%len(profile)
            pts=[rings[0][j],rings[1][j],rings[1][k],rings[0][k]]
            panel="roof" if j==3 else "stone"
            pier.face(pts,[art.uv("roof",y,.5) if panel=="roof" else pier_uv(y,z) for _,y,z in pts])
        parts.append(pier.object("Valley buttress"))
    if level<=2:
        for x in (-12.58,12.58):
            for y in (-4.5,4.5):
                parts.append(loft("Gable finial",x,y,[(13.46,.18,.18),(13.87,.21,.21),(14.25,.087,.087)],
                                  6 if level==0 else 4,["ashlar","metal"]))
        for x in (-8.9,8.9):
            for y,sign in [(-6.76,-1),(6.76,1)]:
                parts.append(vent(x,y,13.78-2.26*6.85/4.5,"y",sign,level))
    # Open flue beside the east gable.
    stack=Solid()
    class StackFaces:
        def face(self,coords,paint):
            if paint=="side":
                uv=[art.uv("roof",x+y-15,z-7) for x,y,z in coords]
                stack.face(coords,uv)
            else:
                stack.flat(coords,paint)
    asset_build.open_stack(StackFaces(),1.25,2.10,14.10,14.88,7.6,14.56,.16,1.03,
                           "side","roof","metal","ashlar")
    parts.append(stack.object("Sacristy flue"))
    parts.extend(asset_build.to_object(b,name) for b,name in handrails.solids(FLIGHTS,level,hardware_paint("black")))
    pipe_mode=((8,True),(4,False),(0,False),(0,False))[level]
    parts.extend(asset_build.to_object(b,name) for b,name in downpipes.solids(PIPES,*pipe_mode,art.PIPE_STRIP,art.SIZE))
    access=ACCESS
    if level==1:
        access=roof_safety.WallLadder(EAVE,ACCESS.s,foot=ACCESS.foot,
                                      brackets=[ACCESS.brackets[0],ACCESS.brackets[-1]])
        access.length=ACCESS.length
    parts.extend(asset_build.to_object(b,name) for b,name in roof_safety.solids(
        [access],level,hardware_paint("ladder"),modes=((1,True),(3,True),(4,False),(None,False))))
    parts.extend(elevation_details(level))
    obj=asset_build.union(parts[0],parts[1:])
    obj.data.materials.clear()
    # The exact solver can leave straight edges where coplanar operand faces met.
    bm=bmesh.new()
    bm.from_mesh(obj.data)
    bmesh.ops.remove_doubles(bm,verts=bm.verts[:],dist=.000015)
    bmesh.ops.dissolve_limit(bm,angle_limit=.00015,verts=bm.verts[:],edges=bm.edges[:],delimit={'UV'})
    bmesh.ops.recalc_face_normals(bm,faces=bm.faces[:])
    bm.to_mesh(obj.data)
    bm.free()
    obj.name=f"{ASSET}_LOD{level}"
    return obj


def build_all():
    return BUILD.build_all(check_layout,build_lod)


if __name__=="__main__":
    bpy.context.preferences.filepaths.save_version=0
    BUILD.main(build_all)
