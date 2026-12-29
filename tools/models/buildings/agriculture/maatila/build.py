# SPDX-License-Identifier: GPL-2.0-only

"""Build the maatila shell in a background Blender 5.2+ process."""
import math
import sys
from dataclasses import dataclass
from pathlib import Path

import bmesh
import bpy
from mathutils import Vector, geometry

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[2] / "scripts")]
import asset_build
import downpipes as DP
import facade_atlas as L
import roof_safety as RS

BLENDER_MIN = asset_build.BLENDER_MIN
asset_build.check_toolchain()
A = asset_build.Asset("maatila", str(HERE), L.VARIANTS, L.VARIANTS[0])
THICK = .18

def region(key,u,v):
    x,y,w,h=L.REGIONS[key]
    return ((x+.5+(w-1)*u)/1024,(y+.5+(h-1)*v)/1024)

def band(key,u,v):
    a,b=L.BANDS[key]
    return (u,(a+.5+(b-a-1)*v)/1024)

def patch(key):
    return region(key,.5,.5)

class Shell:
    def __init__(self):
        self.bm=bmesh.new()
        self.uv=self.bm.loops.layers.uv.new("UVMap")
        self.verts={}

    def polygon(self,points,uvs,smooth=False):
        verts=[]
        for point in points:
            key=tuple(round(float(v),5) for v in point)
            if key not in self.verts:
                self.verts[key]=self.bm.verts.new(key)
            verts.append(self.verts[key])
        face=self.bm.faces.new(verts)
        face.smooth=smooth
        for loop,uv in zip(face.loops,uvs):
            loop[self.uv].uv=uv

    def face(self,points,uvfn):
        self.polygon(points,[uvfn(Vector(p)) for p in points])

    def solid(self,name):
        return asset_build.to_object(self,name)

@dataclass(frozen=True)
class Building:
    name: str
    x: float
    y: float
    turned: bool
    front: str
    back: str
    end: str
    rise: float
    over: float
    domestic: bool=False
    gutters: bool=True

    @property
    def length(self): return L.E[self.front].w
    @property
    def width(self): return L.E[self.end].w
    @property
    def height(self): return L.E[self.front].h
    @property
    def slope(self): return 2*self.rise/self.width

    def pos(self,x,y,z=0):
        return (self.x-y,self.y+x,z) if self.turned else (self.x+x,self.y+y,z)

    def corners(self):
        a,b=self.length/2,self.width/2
        return [(-a,-b),(a,-b),(a,b),(-a,b)]

    def eave(self,rear):
        i=2 if rear else 0
        corners=self.corners()
        start,end=[self.pos(*corners[k])[:2] for k in (i,i+1)]
        return RS.Eave(start,end,self.height,self.over,
                       self.height-self.over*self.slope+THICK,self.slope)

HALL=Building("konehalli",-7,19.55,False,"hall_yard","hall_back","hall_end",2.02,.45)
BARN=Building("navetta",-24.5,-1,True,"barn_side","barn_back","barn_end",3.02,.5)
DRYER=Building("dryer",16.2,9.3,True,"dryer_side","dryer_side","dryer_end",3.42,.42)
HOUSE=Building("farmhouse",-10,-16.5,True,"house_front","house_back","house_end",3.28,.45,True)
PORCH=Building("porch",-5.2,-16.5,False,"porch_side","porch_side","porch_end",1.10,.30,True,False)
INTAKE=Building("intake",10.7,9.3,False,"intake_side","intake_side","intake_end",1.12,.30,False,False)
BUILDINGS=(HALL,BARN,DRYER,HOUSE,PORCH,INTAKE)
BINS=((26.65,5.45,8.82),(26.65,13.15,9.55))
# The gravel never runs below a building. A narrow construction joint separates
# it from each threshold. The slight crown puts the material over the game terrain.
YARD=[(-2.7,-25),(4.55,-25),(4.35,-20),(5.6,-15.3),(9.2,-10.4),(14.3,-5.7),
      (19.2,-1.9),(23.3,.4),(23.4,2.9),(19.9,4.9),(14.3,4.65),(11.6,5.9),
      (8.61,7.1),(8.61,11.5),(7.6,13.0),(7.4,14.51),(-21.4,14.51),
      (-21.8,12.0),(-19.44,10.6),(-19.44,-10.5),(-17.5,-12.3),
      (-13.7,-10.9),(-7.9,-10.8),(-5.85,-11.3),(-5.7,-14.8),
      (-3.14,-15.8),(-3.14,-17.55),(-2.35,-18.4),(-2.1,-21.4)]
BIN_RADIUS=3.35

def facade(m,g,key,p0,p1,gable,level,blank=False):
    e=L.E[key]
    dx,dy=p1[0]-p0[0],p1[1]-p0[1]
    w=math.hypot(dx,dy)
    tx,ty=dx/w,dy/w
    def point(s,z,depth=0):
        return g.pos(p0[0]+tx*s-ty*depth,p0[1]+ty*s+tx*depth,z)
    def uv(q):
        return region(key,q[0]/w,q[1]/e.h)
    outer=[(0,0),(w,0),(w,g.height)]
    if gable: outer.append((w/2,g.height+g.rise))
    outer.append((0,g.height))
    holes=[] if level>=2 or blank else list(e.openings)
    if not holes:
        m.polygon([point(*q) for q in outer],[uv(q) for q in outer])
        return
    # A constrained triangulation leaves the surrounding wall continuous, with
    # no full-height grid passing behind the reveal or through the soffit.
    loops=[outer]
    for op in holes:
        a,b=op.x-op.w/2,op.x+op.w/2
        d,f=op.z,op.z+op.h
        rim=[(a,d),(b,d),(b,f),(a,f)]
        loops.append(rim)
        m.polygon([point(*q,op.depth) for q in rim],[uv(q) for q in rim])
        for q,r in zip(rim,rim[1:]+rim[:1]):
            # The reveals take the adjacent casing, never the closure's glass.
            shift=[(0,0),(.035,0),(0,.04),(-.035,0)][rim.index(q)]
            if q==rim[0]: shift=(0,-.035)
            mid=uv(((q[0]+r[0])/2+shift[0],(q[1]+r[1])/2+shift[1]))
            m.polygon([point(*q),point(*r),point(*r,op.depth),point(*q,op.depth)],
                      [mid]*4)
    coords=[];edges=[]
    for loop in loops:
        n=len(coords)
        coords.extend(Vector(q) for q in loop)
        edges.extend((n+i,n+(i+1)%len(loop)) for i in range(len(loop)))
    vs,_,faces,*_=geometry.delaunay_2d_cdt(coords,edges,[],0,1e-6)
    for face in faces:
        q=[vs[i] for i in face]
        s,z=sum(v.x for v in q)/3,sum(v.y for v in q)/3
        if any(abs(s-op.x)<op.w/2 and op.z<z<op.z+op.h for op in holes):
            continue
        m.polygon([point(v.x,v.y) for v in q],[uv(v) for v in q])

def building(g,level):
    m=Shell()
    a,b=g.length/2,g.width/2
    corners=g.corners()
    for i,key in enumerate((g.front,g.end,g.back,g.end)):
        buried=(g==INTAKE and i==1) or (g==PORCH and i==3)
        facade(m,g,key,corners[i],corners[(i+1)%4],i%2,level,buried)
    m.polygon([g.pos(*p) for p in corners],[patch("yard")]*4)
    roof="hroof" if g.domestic else "roof"
    def ring(o,dz):
        pts=[(-a-o,-b-o),(a+o,-b-o),(a+o,0),(a+o,b+o),(-a-o,b+o),(-a-o,0)]
        return [g.pos(x,y,g.height+g.rise-abs(y)*g.slope+dz) for x,y in pts]
    inside,edge,top=ring(0,0),ring(g.over,0),ring(g.over,THICK)
    for i in range(6):
        j=(i+1)%6
        if level==3:
            m.polygon([inside[i],inside[j],top[j],top[i]],[band("gutter",.20,.18)]*4)
            continue
        m.polygon([inside[i],inside[j],edge[j],edge[i]],[band("gutter",.20,.18)]*4)
        gutter=i in (0,3) and g.gutters
        k=math.dist(edge[i],edge[j])/16
        uv=[band("gutter",u,v) for u,v in ((0,.02),(k,.02),(k,.99),(0,.99))]
        if not gutter: uv=[band("gutter",.23,.17)]*4
        m.polygon([edge[i],edge[j],top[j],top[i]],uv)
    for ids in ((0,1,2,5),(3,4,5,2)):
        us=(0,(g.length+2*g.over)/16,(g.length+2*g.over)/16,0)
        m.polygon([top[i] for i in ids],[band(roof,u,v) for u,v in zip(us,(0,0,1,1))])
    return m.solid(g.name)

def rainwater(g):
    pipes=[]
    for rear in (False,True):
        e=g.eave(rear)
        a=e.p0; b=a+e.t*e.length
        for s in ((.48,e.length-.48) if g.length>20 else (.52,)):
            pipes.append((DP.eave_pipe(a,b,s,g.height,g.slope,g.over),rear))
    return pipes

def safety():
    e=HOUSE.eave(True)
    wall=RS.WallLadder(e,3.83)
    ladder=RS.RoofLadder(e,wall.s,e.roof_z(-2.48))
    return [wall,ladder]

def check_layout():
    issues=[]
    for g in BUILDINGS:
        if not g.gutters: continue
        for pipe,rear in rainwater(g):
            openings=L.E[g.back if rear else g.front].openings
            avoid=[(o.kind,o.x-o.w/2,o.x+o.w/2) for o in openings]
            issues+=DP.problems(pipe,g.name,avoid)
    wall=safety()[0]
    avoid=[(o.kind,o.x-o.w/2,o.x+o.w/2) for o in L.E[HOUSE.back].openings]
    avoid.extend(("pipe",p.s-DP.A,p.s+DP.A) for p,rear in rainwater(HOUSE) if rear)
    issues+=RS.problems(wall,"farmhouse ladder",avoid)
    return issues

def stack():
    # At the top of the rear ladder. The flue floor stays above the high side
    # of the roof penetration even at the ridge-facing corner.
    m=Shell()
    x,y,_=HOUSE.pos(5-3.83,1.28)
    side=lambda p:region("chimney",((p.x+p.y-x-y)/1.7+.5)%1,(p.z-5.4)/3.5)
    iron=lambda p:band("gutter",.15,.68)
    soot=lambda p:(.016,134/1024)
    asset_build.open_stack(m,x-.36,x+.36,y-.34,y+.34,5.7,8.66,.12,.91,side,iron,soot,iron)
    return m.solid("brick flue")

def silo(x,y,eave,level):
    n=(40,24,16,8)[level]
    m=Shell()
    ring_spec=[(BIN_RADIUS-.085,0),(BIN_RADIUS-.085,.32),(BIN_RADIUS,.36),
               (BIN_RADIUS,eave),(BIN_RADIUS-.01,eave+.12),(.29,eave+1.83),(.25,eave+1.98)]
    if level>=2:
        ring_spec=[(BIN_RADIUS,0),(BIN_RADIUS,eave),(.24,eave+1.98)]
    rings=[[(x+r*math.cos(2*math.pi*i/n),y+r*math.sin(2*math.pi*i/n),z)
            for i in range(n)] for r,z in ring_spec]
    for a,b in zip(rings,rings[1:]):
        za,zb=a[0][2],b[0][2]
        wall=za<.4 and zb==eave
        cone=za>=eave and zb>eave+.3
        for i in range(n):
            j=(i+1)%n
            if wall:
                uv=[band("bin",u,v) for u,v in ((2*i/n,0),(2*(i+1)/n,0),(2*(i+1)/n,1),(2*i/n,1))]
            elif cone:
                uv=[(u/1024,v/1024) for u,v in ((55,131),(980,131),(980,138),(55,138))]
            else:
                uv=[region("barn_end",.10,.08) if zb<=.36 else band("bin",.14,.6)]*4
            m.polygon([a[i],a[j],b[j],b[i]],uv,smooth=wall)
    m.polygon(rings[0],[patch("yard")]*n)
    m.polygon(rings[-1],[band("bin",.25,.6)]*n)
    return m.solid("galvanized bin")

def spout(p,q,r,level):
    m=Shell();p,q=Vector(p),Vector(q)
    travel=(q-p).normalized()
    ax=travel.cross(Vector((0,0,1))).normalized()
    ay=travel.cross(ax)
    n=(10,8,6,4)[level]
    rims=[[end+r*(math.cos(2*math.pi*i/n)*ax+math.sin(2*math.pi*i/n)*ay)
           for i in range(n)] for end in (p,q)]
    for i in range(n):
        j=(i+1)%n
        m.polygon([rims[0][i],rims[0][j],rims[1][j],rims[1][i]],
                  [band("bin",u,v) for u,v in ((0,.31),(0,.33),(.4,.33),(.4,.31))],smooth=True)
    for rim in rims: m.polygon(rim,[band("bin",0,.36)]*n)
    return m.solid("grain distributor")

def gravel(level):
    m=Shell()
    outline=YARD if level<3 else [YARD[i] for i in (0,1,2,3,5,7,8,9,10,12,13,15,16,17,18,19,20,21,23,25,26,28)]
    for z in (0,.055):
        m.polygon([(x,y,z) for x,y in outline],[region("yard",(x+30)/60,(y+25)/50) for x,y in outline])
    for (x,y),(a,b) in zip(outline,outline[1:]+outline[:1]):
        m.polygon([(x,y,0),(a,b,0),(a,b,.055),(x,y,.055)],[patch("yard")]*4)
    return m.solid("gravel court")

def steps():
    m=Shell()
    profile=[(-4.18,0),(-3.18,0),(-3.18,.17),(-3.49,.17),(-3.49,.34),(-4.18,.34)]
    ends=[[(x,y,z) for x,z in profile] for y in (-17.25,-15.75)]
    stone=region("barn_side",.28,.15)
    for end in ends: m.polygon(end,[stone]*len(end))
    for i in range(len(profile)):
        j=(i+1)%len(profile)
        m.polygon([ends[0][i],ends[0][j],ends[1][j],ends[1][i]],[stone]*4)
    return m.solid("porch steps")

def build_lod(level):
    shells=[building(g,level) for g in BUILDINGS]
    shells.extend([steps(),stack(),gravel(level)])
    for x,y,z in BINS:
        shells.append(silo(x,y,z,level))
        shells.append(spout((18.15,9.52,14.35),(x,y,z+1.86),.145,level))
    pipes=[p for g in BUILDINGS if g.gutters for p,_ in rainwater(g)]
    fittings=DP.solids(pipes,*(DP.MODES[level] if level<3 else (0,False)),L.PIPE_STRIP,1024)
    fittings+=RS.solids(safety(),level,RS.Paint(1024,strip=L.PIPE_STRIP))
    shells.extend(asset_build.to_object(m,n) for m,n in fittings)
    obj=asset_build.union(shells[0],shells[1:])
    bm=bmesh.new()
    bm.from_mesh(obj.data)
    bmesh.ops.remove_doubles(bm,verts=bm.verts[:],dist=.000015)
    bmesh.ops.recalc_face_normals(bm,faces=bm.faces[:])
    bm.to_mesh(obj.data)
    bm.free()
    obj.name=f"maatila_LOD{level}"
    obj.data.name=obj.name
    return obj

def build_all():
    return A.build_all(check_layout,build_lod)

if __name__=="__main__":
    A.main(build_all)

