# SPDX-License-Identifier: GPL-2.0-only

"""Build the hall from the wall schedule, steelwork and the painted bays."""
import math
import sys
from pathlib import Path

import bpy
import bmesh
from mathutils import Vector, geometry

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[2] / 'scripts')]
import facade_atlas as L
import asset_build
import downpipes as DP
import roof_safety as RS
import glb_split_ground

asset_build.check_toolchain()
A = asset_build.Asset(L.NAME, str(HERE), L.VARIANTS, 'light_blue')
PAVE = .045
SOUTH, NORTH = -2.5, 13.9
WEST, STEP, EAST = -18.6, 3.1, 18.6
OFF_W, OFF_E, FRONT = -18., 1.4, -5.25
RIDGE = (SOUTH + NORTH) / 2
PITCH, OVER, EDGE = .10, .35, .19
WEST_H, EAST_H, OFFICE_H = 7.28, 8.65, 6.5
HIGH_TEX = L.subrect(L.OFFICE,L.OFFICE_SIZE,L.HIGH)
LOW_TEX = L.subrect(L.OFFICE,L.OFFICE_SIZE,L.LOW)

def patch(i):
    return lambda co: L.CHIPS[i]

class Mesh:
    def __init__(self):
        self.bm = bmesh.new()
        self.uv = self.bm.loops.layers.uv.new('UVMap')
        self.vertices = {}

    def face(self, points, mapping):
        verts = []
        for point in points:
            key = tuple(round(n, 4) for n in point)
            if key not in self.vertices:
                self.vertices[key] = self.bm.verts.new(key)
            verts.append(self.vertices[key])
        face = self.bm.faces.new(verts)
        for loop in face.loops:
            u,v = mapping(loop.vert.co)
            loop[self.uv].uv = (u/1024,v/1024)

    def object(self,name):
        return asset_build.to_object(self,name)

def rectangle(a,b,c,d):
    return [(a,b),(c,b),(c,d),(a,d)]

def edges(loop):
    return zip(loop,loop[1:]+loop[:1])

def region_uv(rect, coord, width, height):
    x,y,w,h=rect
    def uv(co):
        s,z=coord(co)
        return x+w*s/width, y+h*z/height
    return uv

# Each bay owns its entire facade picture. On near tiers we recess the subregion
# carrying the glazing or door. Far tiers can draw the same picture on one quad.
def painted(region, size, holes):
    return (size[0],region,size[1],[(box,None,depth) for box,depth in holes])

def plain(width,panel=False,holes=()):
    return (width,L.PANEL_TILE if panel else L.SHEET_TILE,10.1,holes)

def corner():
    return (.13,None,10.1,[])

def divided(length,n,panel=False,windows=False):
    w=length/n
    return [plain(w,panel,[((w*.19,5.08,w*.81,6.36),HIGH_TEX,.14)] if windows else []) for _ in range(n)]

def trim(bays):
    return [corner(),*bays,corner()]

def make_wall(mesh,start,end,height,bays,level):
    a=Vector(start)
    direction=(Vector(end)-a).normalized()
    outward=Vector((direction.y,-direction.x))
    assert abs(sum(v[0] for v in bays)-(Vector(end)-a).length)<.0001,(start,end,bays)
    bottom=[]
    top=[]
    offset=0.
    for width,rect,atlas_height,openings in bays:
        origin=a+direction*offset
        def point(s,z,depth=0):
            xy=origin+direction*s-outward*depth
            return (xy.x,xy.y,z+PAVE)
        def coord(co):
            return (co.xy-origin).dot(direction), co.z-PAVE
        outline=rectangle(0,-.02,width,height)
        uv=region_uv(rect,coord,width,atlas_height) if rect else patch(L.WHITE)
        included=[(box,texture,depth if level<2 else 0) for box,texture,depth in openings
                  if level<2 or texture is not None]
        if not included:
            mesh.face([point(*p) for p in outline],uv)
        else:
            loops=[outline]+[rectangle(*box) for box,_,_ in included]
            pts=[Vector(p) for loop in loops for p in loop]
            segments=[(4*i+j,4*i+(j+1)%4) for i in range(len(loops)) for j in range(4)]
            verts,_,faces,_,_,_=geometry.delaunay_2d_cdt(pts,segments,[],0,1e-7)
            for face in faces:
                coords=[verts[j] for j in face]
                centre=sum(coords,Vector((0,0)))/len(coords)
                if any(b[0]<centre.x<b[2] and b[1]<centre.y<b[3] for b,_,_ in included):
                    continue
                mesh.face([point(*p) for p in coords],uv)
            for box,texture,depth in included:
                loop=rectangle(*box)
                if depth:
                    for p,q in edges(loop):
                        mesh.face([point(*p),point(*q),point(*q,depth),point(*p,depth)],patch(L.WHITE if depth<.2 else L.STEEL))
                skin=uv
                if texture:
                    x,z,r,t=box
                    skin=region_uv(texture,lambda co:(coord(co)[0]-x,coord(co)[1]-z),r-x,t-z)
                mesh.face([point(*p,depth) for p in loop],skin)
        bottom.append(point(0,-.02))
        top.append(point(0,height))
        offset+=width
    return bottom,top

def body(name,limits,height,walls,level):
    x0,x1,y0,y1=limits
    ring=rectangle(x0,y0,x1,y1)
    mesh=Mesh()
    floor,lid=[],[]
    for (p,q),bays in zip(edges(ring),walls):
        a,b=make_wall(mesh,p,q,height,bays,level)
        floor+=a
        lid+=b
    mesh.face(floor,patch(L.CONC))
    mesh.face(lid,patch(L.SHEET))
    return mesh.object(name)

def prism(name,x0,x1,profile,side_uv,ends):
    """Extrude a clockwise or counter-clockwise Y/Z roof or canopy profile."""
    mesh=Mesh()
    for (a,b),texture in zip(edges(profile),side_uv):
        mesh.face([(x0,*a),(x1,*a),(x1,*b),(x0,*b)],texture)
    for x in (x0,x1):
        mesh.face([(x,*p) for p in profile],ends)
    return mesh.object(name)

def roof(name,x0,x1,eave):
    y0,y1=SOUTH-OVER,NORTH+OVER
    b=PAVE+eave-.013
    profile=[(y0,b),(y1,b),(y1,b+EDGE),(RIDGE,b+EDGE+(RIDGE-y0)*PITCH),(y0,b+EDGE)]
    roof_uv=lambda co:(64*co.x,760+105*(1-abs(co.y-RIDGE)/(RIDGE-y0)))
    gutter=lambda co:(64*co.x,882+22*(co.z-b)/EDGE)
    gable=lambda co:(64*co.y,956+62*(co.z-b)/(EDGE+(RIDGE-y0)*PITCH))
    return prism(name,x0,x1,profile,[patch(L.WHITE),gutter,roof_uv,roof_uv,gutter],gable)

def shed(name,x0,x1,front,back,z):
    b=PAVE+z-.015
    profile=[(front,b),(back,b),(back,b+.16+(back-front)*.10),(front,b+.16)]
    gutter=lambda co:(64*co.x,885+17*(co.z-b)/.16)
    sheet=lambda co:(64*co.x,760+95*(co.y-front)/(back-front))
    return prism(name,x0,x1,profile,[patch(L.WHITE),patch(L.WHITE),sheet,gutter],patch(L.WHITE))

def cuboid(name,lo,hi,mid,top_uv=None):
    x0,y0,z0=lo
    x1,y1,z1=hi
    ring=rectangle(x0,y0,x1,y1)
    mesh=Mesh()
    for a,b in edges(ring):
        mesh.face([(*a,z0),(*b,z0),(*b,z1),(*a,z1)],patch(mid))
    mesh.face([(*p,z0) for p in ring],patch(mid))
    mesh.face([(*p,z1) for p in ring],top_uv or patch(mid))
    return mesh.object(name)

def ground():
    return cuboid('asphalt',(-20,-15,0),(20,15,PAVE),L.ROAD,
                  region_uv(L.YARD,lambda p:(p.x+20,p.y+15),40,30))

def beam(name,a,b,width,thickness,mid):
    a,b=Vector(a),Vector(b)
    axis=(b-a).normalized()
    reference=Vector((1,0,0)) if abs(axis.x)<.85 else Vector((0,1,0))
    v=axis.cross(reference).normalized()*thickness/2
    u=axis.cross(v).normalized()*width/2
    offsets=[-v-u,v-u,v+u,-v+u]
    mesh=Mesh()
    for p,q in edges(offsets):
        mesh.face([a+p,a+q,b+q,b+p],patch(mid))
    for p in (a,b):
        mesh.face([p+o for o in offsets],patch(mid))
    return mesh.object(name)

def stack(x,y,r,top,n):
    mesh=Mesh()
    rings=[(r,top-1.36),(r,top-.23),(r*1.33,top-.18),(r*1.33,top),
           (r*.84,top),(r*.84,top-.75)]
    rings=[[(x+radius*math.cos(i*math.tau/n),y+radius*math.sin(i*math.tau/n),z)
            for i in range(n)] for radius,z in rings]
    for a,b,mid in zip(rings,rings[1:],(L.STEEL,L.STEEL,L.DARK,L.STEEL,L.DARK)):
        for i in range(n):
            j=(i+1)%n
            mesh.face([a[i],a[j],b[j],b[i]],patch(mid))
    mesh.face(rings[0],patch(L.STEEL))
    mesh.face(rings[-1],patch(L.DARK))
    return mesh.object('extract')

def front_bays():
    return [painted(L.OFFICE,L.OFFICE_SIZE,[(L.LOW,.16),(L.HIGH,.16)]) for _ in range(5)]+[
        painted(L.ENTRY,L.ENTRY_SIZE,[(L.MAIN_DOOR,.22),(L.ENTRY_HIGH,.16)])]

def parts(level):
    width=STEP-WEST
    depth=NORTH-SOUTH
    side_windows=[((1.1,5.12,4.65,6.36),HIGH_TEX,.16)]
    service=[((1.60,.035,2.76,2.32),L.SMALL,.21)]
    east_end=trim([plain(5.2,True,service),plain(6.05,True,side_windows),
                   plain(depth-11.51,True,[((1.55,5.35,3.15,6.34),L.LOUVRE,.10)])])
    west_end=trim(divided(depth-.26,3,windows=True))
    rear_w=trim(divided(width-.26,4,windows=True))
    rear_e=trim(divided(EAST-STEP-.26,3,True,True))
    west_front=trim(divided(width-.26,3))
    if level==3:
        west_end=[(depth,L.FAR_WEST,WEST_H,[])]
        east_end=[(depth,L.FAR_EAST,EAST_H,[])]
        rear_w=trim([((width-.26)/4,L.FAR_REAR_W,WEST_H,[])]*4)
        rear_e=trim([((EAST-STEP-.26)/3,L.FAR_REAR_E,EAST_H,[])]*3)
        west_front=trim([plain(width-.26)])
    west=body('ribbed hall',(WEST,STEP,SOUTH,NORTH),WEST_H,
              [west_front,[plain(depth)],rear_w,west_end],level)
    loading=[]
    for plate in L.PLATES:
        w,r,h,holes=painted(L.BAY,L.BAY_SIZE,[(L.SHUTTER,.28)])
        loading.append((w,r,h,holes+[((1.3,5.37,2.01,5.94),plate,0)]))
    production=body('production',(STEP,EAST,SOUTH,NORTH),EAST_H,
             [[(.05,None,10,[])]+loading+[(.05,None,10,[])],
              east_end,rear_e,[plain(depth,True)]],level)
    off_depth=SOUTH+.12-FRONT
    side=[plain(off_depth,False,[((.82,.92,2.05,2.5),LOW_TEX,.16),((.82,4.55,2.05,5.94),HIGH_TEX,.16)])]
    if level==3:
        side=[(off_depth,L.FAR_RETURN,OFFICE_H,[])]
    office=body('offices',(OFF_W,OFF_E,FRONT,SOUTH+.12),OFFICE_H,
                [front_bays(),side,[plain(OFF_E-OFF_W)],side],level)
    pieces=[west,production,office,roof('west roof',WEST-OVER,STEP+.04,WEST_H),
            roof('east roof',STEP-OVER,EAST+OVER,EAST_H),
            shed('office eave',OFF_W-.26,OFF_E+.26,FRONT-.35,SOUTH+.16,OFFICE_H-.008),
            shed('entrance awning',-1.30,1.70,FRONT-1.38,FRONT+.09,2.71)]
    # Dogleg brackets expose daylight between the wall and the canopy.
    if level<=1:
        for x in (-1.05,1.45):
            pieces.append(beam('awning stay',(x,FRONT+.03,2.29),(x,FRONT-1.20,2.81),.075,.09,L.WHITE))
    # A second personnel entrance on the east gable, under a narrow folded hood.
    door_y=SOUTH+.13+2.18
    hood=cuboid('side door hood',(EAST-.04,door_y-.97,2.66),(EAST+1.10,door_y+.97,2.81),L.WHITE,patch(L.ROOF))
    pieces.append(hood)
    if level<=1:
        for y in (door_y-.76,door_y+.76):
            pieces.append(beam('hood stay',(EAST-.04,y,2.35),(EAST+.97,y,2.70),.07,.08,L.WHITE))
    # Hooded air intake with visibly open louvres in the side texture.
    x,y=-8.1,8.05
    z=WEST_H+.19+(y-NORTH)*-PITCH
    unit=cuboid('galvanized intake',(x-1.15,y-.57,z-.16),(x+1.15,y+.57,z+.70),L.STEEL)
    uv=unit.data.uv_layers.active
    for poly in unit.data.polygons:
        if abs(poly.normal.y)>.9:
            for j in poly.loop_indices:
                v=unit.data.vertices[unit.data.loops[j].vertex_index].co
                px,py=region_uv(L.LOUVRE,lambda p:(p.x-x+1.15,p.z-z+.16),2.30,.86)(v)
                uv.data[j].uv=(px/1024,py/1024)
    pieces.extend([unit,cuboid('intake cover',(x-1.23,y-.65,z+.69),(x+1.23,y+.65,z+.80),L.DARK)])
    for x,y,r,top in ((11.8,7.55,.30,10.50),(14.1,7.55,.19,10.22),(-13.3,8.2,.18,8.93)):
        if level<2 or r>.18:
            pieces.append(stack(x,y,r,top,(12,8,5,4)[level]))
    if level<=1:
        for x in (4.35,11.68,17.8):
            pieces.append(beam('light arm',(x,SOUTH+.025,5.82),(x,SOUTH-.33,5.98),.07,.08,L.DARK))
            pieces.append(cuboid('floodlight',(x-.22,SOUTH-.46,5.90),(x+.22,SOUTH-.25,6.03),L.DARK))
            pieces.append(cuboid('diffuser',(x-.19,SOUTH-.455,5.88),(x+.19,SOUTH-.265,5.92),L.LENS))
    return pieces

def drainage():
    # (wall endpoints, soffit, distances along it, opening/canopy clearances).
    # Workshop outlets stand in the end margins beside the sectional doors.
    bay=[('sectional door',.05+i*7.7+1.3,.05+i*7.7+6.4) for i in range(2)]
    ends=[((STEP,SOUTH),(EAST,SOUTH),EAST_H,(.53,14.97),bay),
          ((EAST,NORTH),(STEP,NORTH),EAST_H,(.62,14.86),[]),
          ((STEP,NORTH),(WEST,NORTH),WEST_H,(.65,20.94),[]),
          ((WEST,SOUTH),(STEP,SOUTH),WEST_H,(.36,21.2),[])]
    pipes=[]
    for a,b,z,sites,avoid in ends:
        for s in sites:
            p=DP.eave_pipe(a,b,s,PAVE+z-.013,0,OVER)
            pipes.append((p,avoid))
    # The office's full-height clerestory leaves only 0.32 m between units.
    # The two corner outlets turn onto the short returns of its oversailing roof.
    for a,b in (((OFF_W,SOUTH+.12),(OFF_W,FRONT)),((OFF_E,FRONT),(OFF_E,SOUTH+.12))):
        s=(abs(b[1]-a[1])-.38) if a[0]==OFF_W else .38
        # Both returns carry a narrow window between the corner and the hall.
        pipes.append((DP.slab_pipe(a,b,s,PAVE+OFFICE_H-.023),[('return window',.82,2.05)]))
    return pipes

PIPES=drainage()
def access(a,b,height,s):
    eave=RS.Eave(a,b,PAVE+height-.013,OVER,PAVE+height-.013+EDGE,PITCH)
    return RS.WallLadder(eave,s,foot=PAVE+.14)

LADDERS=[access((EAST,NORTH),(STEP,NORTH),EAST_H,5.21),
         access((STEP,NORTH),(WEST,NORTH),WEST_H,10.85)]

def check_layout():
    errors=[]
    for i,(pipe,spans) in enumerate(PIPES):
        errors+=DP.problems(pipe,'outlet %s'%i,spans)
    for wall,count,width in zip(LADDERS,(3,4),(EAST-STEP,STEP-WEST)):
        w=(width-.26)/count
        spans=[('rear clerestory',.13+w*(j+.19),.13+w*(j+.81)) for j in range(count)]
        spans += [('pipe',p.s-DP.A,p.s+DP.A) for p,_ in PIPES
                  if (p.p0-wall.eave.p0.xy).length<.001]
        errors+=RS.problems(wall,'rear ladder',spans)
    return errors

def build_lod(level):
    pieces=parts(level)
    sites=PIPES if level<3 else PIPES[:2]+PIPES[-2:]
    pipes=DP.solids([p for p,_ in sites],*DP.MODES[level],L.PIPE_STRIP,1024)
    kit=RS.solids(LADDERS,level,RS.Paint(1024,strip=L.PIPE_STRIP))
    pieces.extend(asset_build.to_object(mesh,name) for mesh,name in pipes+kit)
    obj=asset_build.union(ground(),pieces)
    obj.name=f'{L.NAME}_LOD{level}'
    obj.data.name=obj.name+'_mesh'
    bm=bmesh.new()
    bm.from_mesh(obj.data)
    bmesh.ops.remove_doubles(bm,verts=bm.verts[:],dist=.00005)
    bmesh.ops.recalc_face_normals(bm,faces=bm.faces[:])
    if level>=2:
        bmesh.ops.dissolve_limit(bm,angle_limit=.0001,verts=bm.verts[:],edges=bm.edges[:],delimit={'UV','MATERIAL'})
    bm.to_mesh(obj.data)
    bm.free()
    return obj

def build_all():
    return A.build_all(check_layout,build_lod)

def split_yard():
    # The game reads each part's whole bounds as solid, so the lot-wide yard
    # baked in with the hall would make every parking spot overlap it. Each
    # tier is split after export into the hall (same file) and its flat yard,
    # which the game ignores as ground dressing (asset.toml lists both parts).
    for level in A.levels:
        lod=f'{A.export_dir}/{L.NAME}_lod{level}.glb'
        yard=f'{A.export_dir}/{L.NAME}_yard_lod{level}.glb'
        print(glb_split_ground.split(lod,lod,yard))

if __name__=='__main__':
    A.main(build_all)
    split_yard()

