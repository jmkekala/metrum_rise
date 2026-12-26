# SPDX-License-Identifier: GPL-2.0-only

"""Original, metre-based church artwork. Run with a Python with numpy, scipy and Pillow."""
from pathlib import Path
import sys
import math

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "scripts"))
import atlas
import glazing
import weathering

SIZE, CELL, PAD = 2048, 512, 12
PIPE_STRIP = (1.5, 5.5)
# Each portrait/elevation has its own physical coordinate system. The image
# changes with the masonry height, even when a reveal is flattened.
PANELS = {
    "transept": (0, 9.0, 13.65), "tower": (1, 7.0, 18.3),
    "belfry": (2, 6.22, 4.7), "nave": (3, 5.8, 10.25),
    "stone": (4, 12, 13), "roof": (5, 12, 10),
    "side_door": (6, 7.2, 6.8), "rear": (7, 8.8, 5.15),
    "spire": (8, 5.2, 16.0), "tower_side": (9, 7, 18.3),
    "turret": (10, 6.5, 13.5), "service": (11, 6.6, 5.15),
    "porch": (12, 3.1, 3.85), "rear_door": (13, 6.6, 5.15),
    "ashlar": (14, 5, 6), "metal": (15, 4, 4),
}

# Centre, sill, width, spring line, crown, infill. Coordinates in metres.
OPENINGS = {
    "transept": [(0, 1.17, 3.92, 6.48, 8.9, "tracery")],
    "tower": [(0, .57, 2.18, 3.02, 4.36, "portal"),
              (0, 8.52, .36, 9.85, 9.85, "slit")] +
             [(x, 12.75, .38, 14.03, 14.03, "slit") for x in (-.87, 0, .87)],
    "belfry": [(x, .22, 1.18, 3.10, 3.82, "louvre") for x in (-.93, .93)],
    "nave": [(0, 1.18, 2.0, 6.01, 7.34, "tracery")],
    "side_door": [(0, .36, 1.22, 3.12, 3.12, "door")],
    "rear": [(0, 1.30, 1.12, 3.44, 3.44, "window")],
    "turret": [(0, z, .36, z+1.15, z+1.15, "slit") for z in (2.2, 6.1, 9.6)],
    "service": [(0, 1.22, 1.09, 3.43, 3.43, "window")],
    "rear_door": [(0, .36, 1.15, 3.12, 3.12, "door")],
    "porch": [(0, .28, 1.18, 2.68, 2.68, "door")],
}
MORTAR, DRESS, FRAME, GLASS, RED, TIMBER, IRON, PLASTER, GOLD, SOOT = range(1, 11)
BASE, BASE_JOINT, ARCH, GLOBE, BRACKET = range(11, 16)
OXBLOOD = 24
STONE = list(range(16, 24))
PALETTE = {OXBLOOD:(83,43,34), BASE:(77,77,73), BASE_JOINT:(102,100,93), ARCH:(153,145,133),
           GLOBE:(213,211,195), BRACKET:(48,44,41), MORTAR:(198,192,180), DRESS:(217,211,198), FRAME:(111,79,60),
           GLASS:(52,57,60), RED:(139,58,48), TIMBER:(69,58,50), IRON:(82,72,64),
           PLASTER:(198,192,174), GOLD:(157,130,76), SOOT:(40,36,33)}
PALETTE.update(dict(zip(STONE, [(168,167,159),(154,151,143),(195,189,176),
    (184,170,151),(163,158,151),(189,180,159),(182,165,158),(200,193,181)])))


def uv(panel, x, z):
    i,w,h = PANELS[panel]
    return ((i%4*CELL+PAD+(x/w+.5)*(CELL-2*PAD))/SIZE,
            (i//4*CELL+PAD+z/h*(CELL-2*PAD))/SIZE)


def crown(x, radius, spring, rise):
    # Two circular arcs meeting on the centreline of a pointed arch.
    if rise < 1e-6:
        return spring + x*0
    offset = (rise*rise-radius*radius)/(2*radius)
    return spring + np.sqrt(np.maximum(0, (radius+offset)**2-(abs(x)+offset)**2))


def opening(x,z,spec):
    cx,sill,width,spring,top,kind = spec
    dx=x-cx
    return (abs(dx)<=width/2)&(z>=sill)&(z<=crown(dx,width/2,spring,top-spring))


def noise_field(c, seed, spacing):
    return atlas.noise(c,seed,spacing,spacing)


def paint_cell(name):
    i,w,h=PANELS[name]
    c=atlas.Canvas(CELL, ppm=(CELL-2*PAD)/math.sqrt(w*h))
    sy,sx,Y,X=c.field(0,CELL,0,CELL)
    x=((X-PAD)/(CELL-2*PAD)-.5)*w
    z=(Y-PAD)/(CELL-2*PAD)*h
    rng=np.random.default_rng(1905+i)
    coarse=noise_field(c,50+i,18)
    grit=noise_field(c,110+i,2.2)
    grain=rng.normal(0,1,x.shape).astype('f')
    dressed = name == "ashlar"
    spire = name == "spire"
    # Mineral streaks follow bedding, independent of surface height.
    mineral = atlas.noise(c, 370+i, 4.4, .82)
    # Joints share coordinates on both sides of the bed. Only their outline
    # uses noise. The split stone height field consists of planes and steps.
    half_joint = .006 if dressed or spire else .008
    zz = z + .017*np.sin(1.55*x + .45*z) + .013*coarse + .004*grit
    c.mid[:] = MORTAR
    c.height[:] = 0
    c.shade[:] = 1 + .012*grit
    lower = -1.2
    while lower < h + 1:
        if spire:
            course = rng.uniform(.23, .35)
        elif dressed:
            course = rng.uniform(.37, .51)
        elif rng.random() < .17:
            course = rng.uniform(.17, .27)
        else:
            course = rng.uniform(.35, .59)
        left = -w/2 - rng.uniform(.35, 1.65)
        while left < w/2 + 1:
            width = rng.uniform(.44, .95) if spire else rng.uniform(.64, 1.58)
            right = left + width
            # Clip work to the stone and the few centimetres of joint wander.
            cols = slice(max(0, int(((left-.12)/w+.5)*(CELL-2*PAD)*c.ss+PAD*c.ss)),
                         min(CELL*c.ss, int(((right+.12)/w+.5)*(CELL-2*PAD)*c.ss+PAD*c.ss)+1))
            rows = slice(max(0, int(((lower-.12)/h*(CELL-2*PAD)+PAD)*c.ss)),
                         min(CELL*c.ss, int(((lower+course+.12)/h*(CELL-2*PAD)+PAD)*c.ss)+1))
            if cols.stop <= cols.start or rows.stop <= rows.start:
                left = right
                continue
            sel = (rows, cols)
            # x and z in metres from the lower left arris of this block.
            v = zz[sel] - lower
            u = (x[sel] - left + .009*coarse[sel] + .003*grit[sel]
                 + .085*np.sin(4*x[sel]+lower)*(v-course/2))
            dx = np.minimum(u, width-u)
            dz = np.minimum(v, course-v)
            edge = np.minimum(np.minimum(dx, dz),
                              (dx + 1.35*dz - rng.uniform(.012, .066))*.7)
            # A pair of thinner slabs occasionally takes the place of one block.
            double = not (dressed or spire) and course > .45 and rng.random() < .27
            if double:
                seam = v - course*rng.uniform(.4,.58) + rng.uniform(-.04,.04)*(u-width/2)
                edge = np.minimum(edge, abs(seam))
            face = edge > half_joint
            mat = DRESS if dressed else int(rng.choice(STONE))
            if dressed:
                depth = .004 + .0006*grit[sel]
                shade = rng.uniform(.97, 1.01) + .012*coarse[sel] + .009*grit[sel]
            else:
                # The broad split face can lean a little in either direction.
                # Separate planar flakes break its edges and throw short highlights.
                depth = (rng.uniform(.014, .023) + rng.uniform(-.016, .016)*(u/width-.5)
                         + rng.uniform(-.025, .025)*(v/course-.5))
                shade = (.97 + .035*coarse[sel] + .064*mineral[sel]
                         + .031*grit[sel] + .045*grain[sel])
                # A quarry split often exposes a single broad shelf. Its arris
                # crosses the block in two straight runs and can leave through
                # an end or a bed. The older skin beside it is slightly duller.
                direction = u/width if rng.random() < .5 else 1-u/width
                rise = v if rng.random() < .5 else course-v
                trace = (rng.uniform(.09, .90) + rng.uniform(-1.2,.85)*direction
                         + rng.uniform(-1.0,1.0)*np.maximum(direction-rng.uniform(.2,.8), 0))
                cut = rise - course*trace + .006*grit[sel]
                shelf = np.clip(cut/.023, 0, 1)
                depth += shelf*(rng.uniform(.009, .024) + .012*direction)
                mineral_skin = np.clip((cut+.014*mineral[sel])/.024, 0, 1)
                shade += rng.uniform(.12,.27)*(mineral_skin-.60)
                for _ in range(rng.integers(1, 4)):
                    centre = rng.uniform(0, 1)*width
                    along = u - centre
                    reach = rng.uniform(.24, .72)*width
                    bed = (v - rng.uniform(.02, .97)*course - rng.uniform(-.42, .42)*along
                           + rng.uniform(-.42, .42)*np.maximum(along, 0) + .006*grit[sel])
                    if rng.random() < .5:
                        bed = -bed
                    back = rng.uniform(.13, .34)
                    facet = np.clip(np.minimum.reduce((
                        bed/.018, 1-bed/back, (reach-abs(along))/.14)), 0, 1)
                    depth += rng.uniform(.012, .025)*facet
                    # Newly exposed quartz and grey mineral skins lie in plates.
                    # Their intrinsic tone is independent of the lighting direction.
                    shade += rng.uniform(-.18, .18)*np.minimum(facet*3, 1)
                if not spire:
                    # A split block swells to an asymmetric, chipped central face.
                    # Slopes run across the block rather than only along the beds.
                    shoulder = np.minimum(dx / (.18*width), dz / (.29*course))
                    depth += .042*np.clip(shoulder, 0, 1)
                    depth += .008*np.clip(grit[sel], -1.4, 1.4) + .006*mineral[sel]
                    shade += .075*grit[sel] + .065*coarse[sel]
            bevel = np.clip((edge-half_joint)/.012, 0, 1)
            c.mid[sel][face] = mat
            if double:
                c.mid[sel][face & (seam > 0)] = int(rng.choice(STONE))
            c.height[sel][face] = (depth*bevel)[face]
            c.shade[sel][face] = shade[face]
            left = right
        lower += course

    def layer(mask,mid,ht=0,shade=1):
        c.mid[mask]=mid
        c.height[mask]=ht if np.isscalar(ht) else ht[mask]
        c.shade[mask]=shade if np.isscalar(shade) else shade[mask]

    # Larger, alternating headers and stretchers at the exposed corners.
    if name in ("tower", "tower_side", "transept", "side_door", "service", "rear_door", "rear", "nave"):
        row = np.floor((z+.013*grit)/.67)
        end = w/2 - abs(x)
        quoin_w = .55+.31*(row%2)
        arris = np.minimum(np.minimum((z+.013*grit)%.67, .67-(z+.013*grit)%.67),
                           quoin_w-end)
        q = (end < quoin_w) & (end >= -.02)
        layer(q,MORTAR,.006)
        tone = .96+.085*grit+.07*mineral+.07*coarse+.05*np.sin(9*row)
        layer(q&(arris>.009),STONE[2],.033+.040*np.clip(arris/.13,0,1)+.011*grit,tone)

    ground_walls = ("tower","tower_side","transept","nave","stone","side_door",
                    "service","rear_door","rear","turret","porch")
    if name in ("roof","metal"):
        spacing=.54
        seam=np.minimum(x%spacing,spacing-x%spacing)
        lift=np.clip(1-seam/.023,0,1)
        horizontal=np.minimum(z%2.8,2.8-z%2.8)
        if name=="metal":
            # Keep a metre-scale patch of the original ashlar for the granite treads.
            stair=(z>1.24)&(z<2.99)
            stair_shade=(.74+.055*grit+.06*coarse+.055*np.sin(c.mid*1.8))
            stair_height=c.height[stair]*.19
        c.mid[:]=RED if name=="roof" else IRON
        c.height[:]=.027*lift+.004*np.clip(1-horizontal/.018,0,1)
        c.shade[:]=.98+.052*coarse+.025*grit+.019*np.sin(np.floor(x/spacing)*8.8)
        if name=="metal":
            layer(stair,ARCH,.01,stair_shade)
            c.height[stair]=stair_height
    if name in ("transept","nave","porch"):
        start={"transept":9.68,"nave":7.98,"porch":0}[name]
        layer(z>start,PLASTER,.008+.002*grit,.97+.065*coarse+.026*grain)
        if name=="transept":
            apex=h-.55
            cross=((abs(x)<.047)&(z<apex-.23)&(z>start+.3))|((abs(x)<w*.074)&(abs(z-(apex-.89))<.055))
            layer(cross,DRESS,-.025,.74)
    if name in ground_walls:
        base = z < .78
        bed = np.floor((z+.006*grit)/.38)
        end = (x+.59*bed+.012*coarse)%1.15
        bed_edge = (z+.006*grit)%.38
        joint = (end<.018)|(bed_edge<.015)
        shade = .98+.16*grit+.10*coarse+.15*np.sin(11*bed+5*np.floor((x+.59*bed)/1.15))
        layer(base,BASE,.034+.010*grit,shade)
        layer(base&joint,BASE_JOINT,.009,.90+.07*coarse)
    if name=="metal":
        # Fixed samples for the hardware and joinery, away from the sheet UVs.
        for left,mid in [(-2,FRAME),(-1,BRACKET),(0,GLOBE),(1,OXBLOOD)]:
            layer((abs(x-left-.5)<.14)&(abs(z-3.5)<.14),mid,.01)
    for spec in OPENINGS.get(name,[]):
        cx,sill,width,spring,top,kind=spec
        dx=x-cx
        rim={"portal":.73,"tracery":.29,"louvre":.19,"slit":.13,"door":.28}.get(kind,.17)
        rr=width/2
        margin=opening(x,z,(cx,sill-.09,width+2*rim,spring if top>spring else top+rim,top+rim,kind))
        joint=np.where(z>spring, np.mod(np.arctan2(z-spring,dx)+.04,math.pi/11)<.024,
                       np.mod(z-sill+.23,.47)<.023)
        layer(margin,DRESS,.018+.0008*grit,.99+.022*coarse+.013*grit)
        layer(margin&joint,MORTAR,.006,.98)
        if kind=="portal":
            inner_order=opening(x,z,(cx,sill-.09,width+.71,spring,top+.36,kind))
            layer(margin&~inner_order&~joint,ARCH,.034,.95+.07*coarse+.045*grit)
        inner=opening(x,z,spec)
        frame=opening(x,z,(cx,sill+.075,width-.15,spring,top-.09 if top>spring else top,kind))
        layer(inner,FRAME,.016,.92+.08*grit)
        if kind=="louvre":
            blade=(z-sill)%.24
            layer(frame,RED,.012+.055*(blade/.24),.62+.28*(blade/.24)+.04*grit)
            layer(frame&(blade<.043),SOOT,-.02)
        elif kind in ("portal","door"):
            leaf=2.50 if kind=="portal" else 2.24
            if name=="porch":
                leaf=2.08
            layer(frame,TIMBER,.005,.89+.065*grit)
            if kind=="portal":
                layer(frame&(abs(dx)<.024),BRACKET,.012)
                leaf_glass=(abs(abs(dx)-.49)<.32)&(z>sill+1.30)&(z<sill+2.23)
                layer(frame&leaf_glass,GLASS,0)
                layer(frame&leaf_glass&(abs(abs(dx)-.49)<.023),TIMBER,.024)
                tympanum=frame&(z>sill+leaf)
                layer(tympanum,DRESS,.024,.80+.035*coarse)
                cross=((abs(dx)<.044)&(z>3.50)&(z<4.11))|((abs(dx)<.24)&(abs(z-3.86)<.045))
                layer(tympanum&cross,ARCH,.055,.71)
            else:
                leaf=min(2.24,top-sill-.34)
                light=frame&(z>sill+leaf+.055)
                layer(light,GLASS,0)
                layer(light&(abs(abs(dx)-width/6)<.023),FRAME,.032)
                raised=(abs(dx)<rr*.68)&(z>sill+.29)&(z<sill+leaf-.19)
                layer(raised&frame,TIMBER,.025,.99+.08*grit)
                layer(frame&(abs(dx+.37*width)<.034)&(abs(z-(sill+1.04))<.11),IRON,.045)
            # Lamp and mounting ring survive in the far-tier elevation artwork.
            lamp_z = 3.24 if kind=="portal" else top+.19
            radius=np.hypot(dx,z-lamp_z)
            layer(radius<.146,BRACKET,.025)
            layer(radius<.106,GLOBE,.060)
        else:
            layer(frame,GLASS,0)
            if kind!="slit":
                count=4 if width>2.5 else 2
                pitch=width/count
                mull=np.abs((dx+rr+pitch/2)%pitch-pitch/2)
                pitch_z=1.87 if kind=="tracery" else .83
                hbar=abs((z-sill+pitch_z/2)%pitch_z-pitch_z/2)
                major=(mull<.072)|(hbar<.073)
                lead=(abs((dx+rr+pitch/4)%(pitch/2)-pitch/4)<.020)|(abs((z-sill+pitch_z/6)%(pitch_z/3)-pitch_z/6)<.020)
                layer(frame&lead,FRAME,.011)
                layer(frame&major,FRAME,.041,.91+.055*grit)
        if kind not in ("louvre","door","portal"):
            layer((abs(dx)<rr+.12)&(z>=sill-.13)&(z<sill),RED,.026,.94)
    if name=="tower":
        plaque=(abs(x)<.89)&(abs(z-6.45)<.29)
        edge=np.minimum(.89-abs(x),.29-abs(z-6.45))
        layer(plaque,DRESS,-.030*np.clip(edge/.042,0,1),.85+.02*grit)
    if name in ("transept","nave","tower","side_door","tower_side","rear","service","rear_door","turret"):
        # A broken damp tide at grade and a softer deposit below the coping.
        wall = np.isin(c.mid, STONE+[MORTAR])
        top = {"transept": 9.68, "nave": 7.98}.get(name, h)
        weather = np.clip(.8+.28*coarse, .20, 1.4)
        deposit = .24*np.exp(-np.maximum(z,0)/.65) + .12*np.exp(-abs(top-z)/.85)
        c.shade[wall] *= (1-weather*deposit)[wall]
    # All four bottom cells meet in a continuous painted rainwater strip.
    if i<4:
        layer(Y<8,RED,.011,.85+.04*np.cos(X*np.pi/32))
    we=weathering.Weather(c,clean=(GLASS,),steel=(RED,IRON))
    we.grime(.027)
    if name=="roof":
        we.roof(PAD,CELL-PAD,PAD,CELL-2*PAD,h,(RED,))
    elif name in OPENINGS and name!="belfry":
        we.splash(PAD,CELL-PAD,PAD,CELL-PAD,STONE,ppm=(CELL-2*PAD)/h)
    border=(X<PAD)|(X>CELL-PAD)|(Y<PAD)|(Y>CELL-PAD)
    c.mid[border & ((Y>=7) if i<4 else True)]=atlas.UNPAINTED
    c.pad()
    cav=atlas.cavity(c,1.5,.027)
    lut=np.zeros((256,3),np.float32)
    for mid,col in PALETTE.items():
        lut[mid]=col
    surf={mid:(.81,0) for mid in PALETTE}
    surf.update({mid:(rough,0) for mid,rough in zip(STONE,(.69,.72,.65,.68,.73,.70,.67,.66))})
    surf.update({GLASS:(.085,0),DRESS:(.62,0),MORTAR:(.84,0),RED:(.48,.05),
                 BRACKET:(.49,.16),OXBLOOD:(.55,.04),GLOBE:(.32,0),IRON:(.55,.42),GOLD:(.4,.68),TIMBER:(.69,0)})
    rough_var = np.where(np.isin(c.mid, STONE), .014*grit + .14*(1-c.shade), 0)
    mask=atlas.coverage(c,GLASS)
    rgb=glazing.rooms(mask>.5,atlas.albedo(c,lut,.085*cav))
    em=glazing.night_rooms(mask>0,atlas.emission(c,GLASS))
    em=np.maximum(em,atlas.emission_colours(c,{GLOBE:(230,204,169)}))
    return [atlas.to_u8(a) for a in (rgb,atlas.orm(c,surf,rough_var=rough_var,cavity_ao=.21*cav),
                                      atlas.normal_map(c,(GLASS,)),em)]


def main():
    out=HERE/"export"
    out.mkdir(exist_ok=True)
    sheets=[np.empty((SIZE,SIZE,3),np.uint8) for _ in range(4)]
    for name,(i,_,_) in PANELS.items():
        print("Painting",name,flush=True)
        y,x=divmod(i,4)
        for sheet,cell in zip(sheets,paint_cell(name)):
            sheet[y*CELL:(y+1)*CELL,x*CELL:(x+1)*CELL]=cell
    for sheet,suffix in zip(sheets,("albedo_tahko_quartzite","orm","normal","emission")):
        atlas.save(sheet,out/f"nilsia_church_{suffix}.png")


if __name__=="__main__":
    main()
