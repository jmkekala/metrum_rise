# SPDX-License-Identifier: GPL-2.0-only

"""Maatila's elevation tiles. Coordinates in each elevation are metres from its left foot."""
from dataclasses import dataclass
from pathlib import Path
import sys

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "scripts"))
import atlas
import glazing
import weathering

VARIANTS = ("punamulta", "punamulta_dark_roofs", "keltamulta")
TIMBER, HOUSE, TRIM, ROOF, HROOF, ZINC, GLASS, BASE, FRAME, DOOR, IRON, GRAVEL, SOOT, BRICK, SLAT = range(15)
PIPE_STRIP = (158, 162)
# Full-width repeating roof strips and bin skins. Rows are measured up from the eave/base.
BANDS = {"roof": (5, 57), "hroof": (67, 121), "gutter": (147, 167), "bin": (179, 278)}

@dataclass(frozen=True)
class Opening:
    kind: str
    x: float
    z: float
    w: float
    h: float
    depth: float = .15

def window(x, z=1.18, w=1.52, h=1.30):
    return Opening("window", x, z, w, h)

def vehicle(x, w, h, kind="sectional"):
    return Opening(kind, x, .08, w, h, .24)

@dataclass(frozen=True)
class Elevation:
    w: float
    h: float
    ppm: float
    skin: str
    openings: tuple = ()

E = {
    "hall_yard": Elevation(29, 5.45, 19, "hall", tuple(vehicle(x, 5.2, 4.18) for x in (5, 13.6, 22.2)) + (Opening("service",27,.10,1.05,2.12),)),
    "hall_back": Elevation(29,5.45,13,"hall",tuple(window(x,2.9,2.05,.88) for x in (4,11,18,25))),
    "hall_end": Elevation(10,7.65,18,"hall",(window(5,2.05,2.25,1.18),)),
    "barn_side": Elevation(24,3.85,22,"barn",tuple(window(x,1.22,1.50,1.06) for x in (2.25,6,9.75,17.9,21.7)) + (vehicle(13.7,3.24,2.96,"sliding"),)),
    "barn_back": Elevation(24,3.85,15,"barn",tuple(window(x,1.22,1.50,1.06) for x in (2.4,7.2,12,16.8,21.6))),
    "barn_end": Elevation(10,7.05,22,"barn",(vehicle(5,3.35,3.0,"sliding"),Opening("vent",5,4.55,1.45,.80))),
    "dryer_side": Elevation(8,12.8,19,"dryer",(window(1.27,2.0,.94,.78),window(6.73,2.0,.94,.78))),
    "dryer_end": Elevation(7.2,16.4,20,"dryer",(vehicle(3.6,3.8,3.7,"sliding"),window(3.6,13.05,1.72,.86))),
    "house_front": Elevation(10,4.38,29,"house",(window(1.9),window(8.1))),
    "house_back": Elevation(10,4.38,24,"house",(window(2.35),window(5.15,.99,1.10,1.05),window(8))),
    "house_end": Elevation(8,7.85,27,"house",(window(4,1.18,1.8,1.36),window(4,4.39,1.44,1.24))),
    "porch_end": Elevation(3.15,3.95,36,"house",(Opening("entry",1.575,.34,1.02,2.12,.12),)),
    "porch_side": Elevation(2.1,2.67,30,"house",(window(1.04,1.13,.92,.90),)),
    "intake_end": Elevation(4.3,4.7,23,"hall",(vehicle(2.15,2.98,2.85,"sliding"),)),
    "intake_side": Elevation(4.1,3.35,21,"hall",()),
}
# Pack rectangular, non-repeating elevations with six pixels of gutter on every side.
def layout():
    dims = {k:(round(e.w*e.ppm*0.98),round(e.h*e.ppm*0.98)) for k,e in E.items()}
    dims.update(yard=(313,285), chimney=(34,72))
    # Split every free rectangle the chosen tile crosses. Contained rectangles
    # can be discarded, leaving candidate positions along the exposed edges.
    free = [(0,288,1024,1024)]
    result = {}
    for key,(w,h) in sorted(dims.items(),key=lambda kv:-max(kv[1])):
        W,H=w+12,h+12
        fits=[(min(r-l-W,t-b-H),max(r-l-W,t-b-H),l,b) for l,b,r,t in free
              if r-l>=W and t-b>=H]
        if not fits:
            raise ValueError(f"No atlas space for {key}")
        _,_,x,y=min(fits)
        parts=[]
        for l,b,r,t in free:
            if r<=x or t<=y or l>=x+W or b>=y+H:
                parts.append((l,b,r,t))
                continue
            if l<x: parts.append((l,b,x,t))
            if r>x+W: parts.append((x+W,b,r,t))
            if b<y: parts.append((l,b,r,y))
            if t>y+H: parts.append((l,y+H,r,t))
        free=[p for p in set(parts) if not any(q!=p and q[0]<=p[0] and q[1]<=p[1]
              and q[2]>=p[2] and q[3]>=p[3] for q in parts)]
        result[key]=(x+6,y+6,w,h)
    return result

REGIONS=layout()

def artwork(c,key):
    e=E[key]
    x0,y0,w,h=REGIONS[key]
    sx,sy=w/e.w,h/e.h
    def rect(a,b,d,f,mid,ht=0,shade=1):
        c.paint(x0+a*sx,x0+b*sx,y0+d*sy,y0+f*sy,mid=mid,height=ht,shade=shade)
    def line(a,b,d,f,width,mid,ht=.012):
        c.stroke((x0+a*sx,y0+b*sy),(x0+d*sx,y0+f*sy),width*sx,mid=mid,height=ht)
    iy,ix,Y,X=c.field(x0,x0+w,y0,y0+h)
    u,v=(X-x0)/sx,(Y-y0)/sy
    house=e.skin=="house"
    board=v if house else u
    pitch=.145 if house else .205
    phase=(board/pitch)%1
    rng=atlas.hash_unit(np.floor(board/pitch),len(key))
    # Timber pigment varies board by board, with long grain and chalked ends.
    shade=(.80+.28*rng+.055*np.sin(board*194+np.sin((u if house else v)*1.6))+
           .04*np.sin(3*u+np.sin(v*.9))+.065*np.sin(u*.7+v*.37))
    relief=.013*phase if house else .019*np.clip((.15-np.abs(phase-.5))*10,0,1)
    c.paint(x0,x0+w,y0,y0+h,mid=HOUSE if house else TIMBER,height=relief,shade=shade)
    base={"barn":.98,"house":.46,"dryer":.57,"hall":.33}[e.skin]
    rect(0,e.w,0,base,BASE)
    rect(0,e.w,base,base+.085,TRIM,.017)
    # Casting joints and aggregate on the exposed foundation.
    by,bx,Yb,Xb=c.field(x0,x0+w,y0,y0+base*sy)
    c.shade[by,bx]=.83+.14*np.sin(Xb*.095+np.sin(Yb*.29))+.12*atlas.hash_unit(Xb.astype(int),Yb.astype(int))
    if e.skin=="dryer":
        a,b=4.75,12.25
        cy,cx,yy,xx=c.field(x0,x0+w,y0+a*sy,y0+b*sy)
        z=(yy-y0)/sy; s=(xx-x0)/sx
        rib=(z/.31)%1
        c.mid[cy,cx]=SLAT
        c.height[cy,cx]=.032*np.clip(rib*7,0,1)*np.clip((1-rib)*1.4,0,1)
        c.shade[cy,cx]=.71+.22*rib+.09*np.sin(s*3.5+z*.3)
        for a0 in np.linspace(.15,e.w-.15,5):
            rect(a0-.045,a0+.045,a,b,ZINC,.034)
        for z0 in (a-.10,b):
            rect(0,e.w,z0,z0+.12,TRIM,.025)
    for edge in (0,e.w-.15):
        rect(edge,edge+.15,base,e.h,TRIM,.022)
    for op in e.openings:
        a,b=op.x-op.w/2,op.x+op.w/2
        d,f=op.z,op.z+op.h
        trim=.105 if op.kind=="window" else .11
        rect(a-trim,b+trim,max(.02,d-trim),f+trim,TRIM,.02)
        rect(a,b,d,f,FRAME,.006)
        if op.kind=="window":
            rect(a+.045,b-.045,d+.045,f-.045,GLASS)
            rect(op.x-.033,op.x+.033,d,f,TRIM,.018)
            cross=d+op.h*(.69 if house else .5)
            rect(a,b,cross-.026,cross+.026,TRIM,.017)
            rect(a-.15,b+.15,d-.1,d-.055,TRIM,.035)
        elif op.kind=="vent":
            for z in np.arange(d+.04,f-.02,.12):
                rect(a+.045,b-.045,z,z+.064,IRON,.026)
        elif op.kind in ("entry","service"):
            rect(a+.035,b-.035,d+.025,f-.04,DOOR,.007)
            if op.kind=="entry":
                rect(a+.13,b-.13,d+1.16,f-.16,TRIM,.014)
                rect(a+.17,b-.17,d+1.2,f-.20,GLASS)
                rect(op.x-.02,op.x+.02,d+1.2,f-.20,TRIM,.019)
                for side in (a+.12,op.x+.04):
                    rect(side,side+.34,d+.15,d+.99,FRAME,.016)
                    rect(side+.027,side+.313,d+.185,d+.96,DOOR,.011)
            rect(b-.185,b-.055,d+.99,d+1.024,ZINC,.028)
        else:
            rect(a+.045,b-.045,d+.03,f-.04,IRON,.004)
            if op.kind=="sectional":
                for z in np.arange(d+.39,f-.05,.47):
                    rect(a+.06,b-.06,z,z+.025,FRAME,.014,.66)
                for x in np.linspace(a+.55,b-.55,5):
                    rect(x-.32,x+.32,f-.94,f-.59,FRAME,.014)
                    rect(x-.265,x+.265,f-.89,f-.64,GLASS)
                rect(b-.8,b-.47,d+.88,d+.93,ZINC,.025)
            else:
                for x in np.arange(a+.13,b-.05,.16):
                    rect(x,x+.02,d+.04,f-.04,FRAME,.013,.75)
                rect(op.x-.028,op.x+.028,d,f,FRAME,.015)
                for x in (a+.1,op.x+.07):
                    line(x,d+.22,x+op.w*.46,f-.18,.065,IRON)
                rect(a-.25,b+.25,f+.12,f+.19,IRON,.035)

def paint():
    c=atlas.Canvas()
    for key in E:
        artwork(c,key)
    for key,(lo,hi) in BANDS.items():
        iy,ix,y,x=c.field(0,1024,lo,hi)
        if key=="bin":
            v=(y-lo)/(hi-lo)
            wave=np.cos(2*np.pi*v*51)
            seam=(x%128)<1.9
            c.paint(0,1024,lo,hi,mid=ZINC,height=.009*wave+.008*seam,
                    shade=.90+.064*np.sin(x*2*np.pi/256+v*4)+.04*wave-.14*seam)
            for a in range(0,1024,128):
                for b in range(lo+4,hi-1,9):
                    c.disc(a+3,b,.9,mid=IRON,height=.012)
            # Horizontal laps between bolted courses and a pair of upright
            # galvanised stiffeners, repeated at half the bin circumference.
            for b in np.linspace(lo+12,hi-7,6):
                c.paint(0,1024,b,b+.85,mid=ZINC,shade=.73,height=.014)
            for a in (54,566):
                c.paint(a,a+7,lo+3,hi-1,mid=ZINC,shade=.82,height=.035)
                for b in np.arange(lo+6,hi-2,7):
                    c.disc(a+3.5,b,.95,mid=IRON,height=.044)
        elif key=="gutter":
            c.paint(0,1024,lo,hi,mid=TRIM,height=.012)
            c.paint(0,1024,156,166,mid=FRAME,height=.021,shade=.92)
            for a in range(0,1024,64):
                c.paint(a,a+2,156,166,mid=IRON,height=.03)
        else:
            pitch=32 if key=="roof" else 26.25641026
            seam=np.clip(1-np.minimum(x%pitch,pitch-x%pitch)/1.6,0,1)
            c.paint(0,1024,lo,hi,mid=ROOF if key=="roof" else HROOF,
                    height=.026*seam,shade=.9+.11*atlas.hash_unit(np.floor(x/pitch),31)+.033*np.cos(x*2*np.pi/128))
    # A single mapped surface across the apron and drive. Wheel sweeps share the
    # same world coordinates as the gravel outline, so they continue round corners.
    x0,y0,w,h=REGIONS["yard"]
    iy,ix,y,x=c.field(x0,x0+w,y0,y0+h)
    u=(x-x0)/w*60-30; v=(y-y0)/h*50-25
    tracks=np.zeros_like(x)
    for offset in (-1.08,1.08):
        centre=1+.012*(v+23)**2
        tracks+=np.exp(-((u-centre-offset)/.53)**2)
        radius=np.hypot(u+8,v+3)
        tracks+=np.exp(-((radius-11-offset)/.62)**2)*np.clip((v+12)/10,0,1)
    speck=atlas.hash_unit(np.floor(x*1.5),np.floor(y*1.5),72)
    c.paint(x0,x0+w,y0,y0+h,mid=GRAVEL,shade=.73+.35*speck+.06*np.sin(.48*u+np.cos(v*.72))+
            .05*np.sin(v*1.5-u*.38)-.13*np.minimum(tracks,1),height=.004*speck)
    x0,y0,w,h=REGIONS["chimney"]
    c.paint(x0,x0+w,y0,y0+h,mid=BRICK)
    for row,y in enumerate(range(y0,y0+h,5)):
        c.paint(x0,x0+w,y,y+.6,mid=BASE,height=-.005)
        for x in range(x0+row%2*6,x0+w,12):
            c.paint(x,x+.7,y,min(y+5,y0+h),mid=BASE,height=-.005)
    c.paint(0,32,130,139,mid=SOOT)
    # One folded gore on each conical bin lid, separate from the barrel ribs.
    sy,sx,Y,X=c.field(48,1024,130,139)
    crease=np.maximum(1-np.abs(X-61)/3,0)
    c.paint(48,1024,130,139,mid=ZINC,shade=.90+.075*np.sin(X*.021),
            height=.012*crease)
    weather=weathering.Weather(c,clean=(GLASS,),steel=(ZINC,))
    for key,e in E.items():
        x,y,w,h=REGIONS[key]
        p=h/e.h
        base={"barn":.98,"house":.46,"dryer":.57,"hall":.33}[e.skin]
        weather.plinth(x,x+w,y,y+base*p,(BASE,),ppm=p)
        weather.splash(x,x+w,y+base*p,y+h,(TIMBER,HOUSE),ppm=p)
        weather.shelter(x,x+w,y+h-12,y+h,(TIMBER,HOUSE))
    for key in ("roof","hroof"):
        lo,hi=BANDS[key]
        weather.roof(0,1024,lo,hi-lo,5,(ROOF,HROOF))
    c.pad()
    return c

def bake(variants):
    dest=HERE/"export"
    c=paint()
    cav=atlas.cavity(c)
    mask=atlas.coverage(c,GLASS)>=.5
    surfaces=[(.86,0),(.77,0),(.63,0),(.46,0),(.53,0),(.54,.80),(.085,0),(.92,0),
              (.62,0),(.65,0),(.53,0),(.95,0),(.93,0),(.91,0),(.61,.18)]
    colors=[(146,63,44),(205,203,184),(223,218,199),(112,119,120),(89,78,72),(173,176,174),
            (55,58,61),(152,149,135),(63,66,61),(83,98,86),(76,77,72),(148,139,124),
            (44,39,34),(129,77,60),(171,181,178)]
    for variant in variants:
        lut=np.zeros((256,3),np.float32)
        lut[:len(colors)]=colors
        if variant=="punamulta_dark_roofs":
            lut[[TIMBER,HOUSE,ROOF,HROOF]]=[(136,60,44),(218,205,173),(63,69,70),(68,66,62)]
        if variant=="keltamulta":
            lut[[TIMBER,HOUSE,ROOF,HROOF]]=[(171,125,66),(221,201,150),(119,125,124),(98,92,82)]
        rgb=glazing.rooms(mask,atlas.albedo(c,lut,.09*cav),merge=0)
        atlas.save(rgb,dest/f"maatila_albedo_{variant}.png")
    if VARIANTS[0] in variants:
        atlas.save(atlas.orm(c,dict(enumerate(surfaces)),cavity_ao=.28*cav),dest/"maatila_orm.png")
        atlas.save(atlas.normal_map(c,flat_ids=(GLASS,)),dest/"maatila_normal.png")
        atlas.save(glazing.night_rooms(mask,atlas.emission(c,GLASS),merge=0),dest/"maatila_emission.png")

if __name__=="__main__":
    bake(sys.argv[1:] or VARIANTS)

