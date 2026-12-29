# SPDX-License-Identifier: GPL-2.0-only

"""Original steel, joinery and hardstanding artwork. Run with Python, numpy, scipy and Pillow."""
import sys
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / 'scripts'))
import atlas
import glazing
import weathering

NAME = 'teollisuushalli'
VARIANTS = {
    'light_blue': ((133, 164, 182), (116, 148, 171)),
    'strong_blue': ((111, 152, 179), (53, 98, 148)),
    'grey_white': ((175, 178, 174), (151, 158, 158)),
    'red_oxide': ((132, 68, 58), (111, 57, 51)),
}
SHEET, PANEL, WHITE, CONC, GLASS, RUBBER, LEAF, STEEL, ROOF, ROAD, LINE, DARK, BLUE, LENS = range(14)
COLOURS = [(0, 0, 0), (0, 0, 0), (211, 212, 204), (143, 141, 130),
           glazing.BASE, (53, 57, 57), (177, 183, 180), (145, 148, 143),
           (124, 133, 137), (107, 107, 102), (201, 199, 181), (72, 76, 74),
           (43, 76, 100), (185, 181, 156)]
SURFACE = dict(enumerate([(0.42, 0), (.38, 0), (.43, 0), (.87, 0),
                           (.08, 0), (.83, 0), (.45, 0), (.36, .78), (.5, .12),
                           (.92, 0), (.83, 0), (.57, .14), (.48, 0), (.23, 0)]))
# Atlas rectangles are left, bottom, width, height. Bay openings have coordinates
# in metres from the bay's left jamb and pavement datum, shared with build.py.
OFFICE = (8, 8, 216, 418)
ENTRY = (240, 8, 152, 418)
BAY = (410, 8, 362, 418)
SMALL = (796, 12, 80, 150)
LOUVRE = (895, 14, 115, 73)
SHEET_TILE = (8, 448, 99, 292)
PANEL_TILE = (258, 448, 99, 292)
FAR_WEST = (794, 306, 216, 103)
FAR_EAST = (794, 176, 216, 112)
FAR_REAR_W = (124, 451, 112, 177)
FAR_REAR_E = (374, 451, 112, 193)
FAR_RETURN = (132, 649, 69, 84)
PLATES = [(896, 110, 46, 39), (960, 110, 46, 39)]
YARD = (504, 448, 512, 292)
ROOF_BAND = (0, 760, 1024, 105)
PIPE_STRIP = (890, 898)
FASCIA = (0, 956, 1024, 64)
OFFICE_SIZE, ENTRY_SIZE, BAY_SIZE = (3.4, 6.5), (2.4, 6.5), (7.7, 8.65)
LOW = (.36, .92, 3.04, 2.50)
HIGH = (.16, 4.55, 3.24, 5.94)
MAIN_DOOR = (.36, .035, 2.04, 2.40)
ENTRY_HIGH = (.22, 4.55, 2.18, 5.94)
SHUTTER = (1.30, .035, 6.40, 5.12)
PARK = (-17.6, -6.35, 2.62, 5.0, 5)
CHIPS = {i: (22 + i * 70, 931) for i in range(14)}

def subrect(region, size, box):
    x, y, w, h = region
    dx, dz = size
    a, b, c, d = box
    return x + w*a/dx, y + h*b/dz, w*(c-a)/dx, h*(d-b)/dz

def fill(c, r, mid, **kw):
    x, y, w, h = r
    c.paint(x, x+w, y, y+h, mid, **kw)

def casing(c, r, columns, transom=False, door=False):
    x, y, w, h = r
    fill(c, r, WHITE, height=.017)
    border = 4.0 if not door else 4.8
    for j in range(columns):
        left = x + border + (w-border)*j/columns
        right = x + (w-border)*(j+1)/columns
        sill = y + (h*.26 if door else border)
        c.paint(left, right, sill, y+h-border, RUBBER, height=.009)
        c.paint(left+1.1, right-1.1, sill+1, y+h-border-1, GLASS, height=.004)
    if transom:
        c.paint(x+2, x+w-2, y+.68*h, y+.68*h+2.5, WHITE, height=.018)
    if door:
        c.paint(x+3, x+w-3, y+2, y+.26*h, LEAF, height=.012)
        c.paint(x+w*.50+2, x+w*.50+4, y+.36*h, y+.53*h, STEEL, height=.029)
    c.paint(x, x+w, y, y+1.8, STEEL, height=.021)

def wall(c, rect, height, mid, scale_x):
    x, y, w, h = rect
    sy, sx, Y, X = c.field(x, x+w, y, y+h)
    z = (Y-y)*height/h
    u = (X-x)*scale_x/w
    if mid == SHEET:
        phase = ((z-.48)/.15) % 1
        rib = np.clip((.37-np.abs(phase-.5))*6, 0, 1)
        relief = .013 * rib
        shade = 1 - .065*(1-rib)
    else:
        joint = np.minimum((z-.48)%1.09, 1.09-(z-.48)%1.09)
        joint = np.minimum(joint, abs((u+scale_x/2)%scale_x-scale_x/2))
        relief = -.012 * np.clip(1-joint/.018, 0, 1)
        shade = 1 - .23*np.clip(1-joint/.022, 0, 1)
    c.paint(x,x+w,y,y+h,mid,shade=shade,height=relief)
    # Sheet fixings at the rail lines; a tiny washer surrounds the screw.
    if mid == SHEET:
        for row in np.arange(.6,height,1.2):
            for pos in np.arange(.3,scale_x,1.05):
                c.disc(x+w*pos/scale_x,y+h*row/height,.70,mid=STEEL,height=.014)
    pl = y+h*.45/height
    c.paint(x,x+w,y,pl,CONC,height=-.012)
    c.paint(x,x+w,pl,pl+1.5,STEEL,height=.011)
    return pl

def overhead(c):
    x,y,w,h = subrect(BAY,BAY_SIZE,SHUTTER)
    fill(c,(x,y,w,h),WHITE,height=.018)
    c.paint(x+3,x+w-3,y+1,y+h-4,RUBBER,height=.004)
    c.paint(x+5,x+w-5,y+2.5,y+h-6,LEAF,height=.010)
    for i in range(1,9):
        row=y+2+(h-8)*i/9
        c.paint(x+5,x+w-5,row,row+1.0,DARK,height=.002)
        for k in (5,9,13):
            c.lift(x+5,x+w-5,row+k,row+k+.7,-.0025)
    for i in range(5):
        a=x+10+i*(w-18)/5
        c.rounded_rect(a,y+h*.449,(w-28)/5, h*.086,3,RUBBER,height=.019)
        c.rounded_rect(a+2,y+h*.449+2,(w-28)/5-4,h*.086-4,1.8,GLASS,height=.004)
    c.rounded_rect(x+w-26,y+17,12,3,1.2,DARK)
    # Pushbutton box beside the jamb: stop over open, with a galvanized conduit.
    a=x+w+5
    c.paint(a+2,a+3,y+9,y+56,STEEL)
    c.paint(a,a+5,y+47,y+57,DARK)
    c.disc(a+2.5,y+54,1.1,mid=WHITE)
    c.disc(a+2.5,y+50,1.1,mid=LEAF)

def hardstanding(c):
    x,y,w,h=YARD
    sy,sx,Y,X=c.field(x,x+w,y,y+h)
    east=(X-x)*40/w-20
    north=(Y-y)*30/h-15
    # Wheel paths from the street soften toward the parking and workshop doors.
    tracks=np.zeros_like(X)
    for centre in (6.95,14.65):
        for offset in (-.92,.92):
            tracks += np.exp(-((east-centre-offset)/.36)**2) * np.clip((-2-north)/2,0,1)
    mottled=atlas.noise(c,77,9)[sy,sx]
    aggregate=atlas.noise(c,78,.45)[sy,sx]
    fill(c,YARD,ROAD,shade=1+.048*mottled+.10*aggregate-.075*tracks,height=.0012*aggregate)
    def coord(a,b):
        return x+(a+20)*w/40, y+(b+15)*h/30
    a,b,p,length,count=PARK
    for j in range(count+1):
        c.stroke(coord(a+j*p,b),coord(a+j*p,b-length),1.55,mid=LINE,height=.001)
    c.stroke(coord(a,b),coord(a+count*p,b),1.45,mid=LINE,height=.001)
    for px,py in ((2.15,-6.4),(17.7,-9.3)):
        u,v=coord(px,py)
        c.disc(u,v,3.5,mid=DARK)
        c.disc(u,v,2.7,mid=STEEL)
        for dx in (-1.6,0,1.6):
            c.stroke((u+dx,v-1.5),(u+dx,v+1.5),.6,mid=DARK)

# These paintings let the distant mesh use continuous faces on the return
# walls. Every stamp samples the same wall, window and closure as the near mesh.
def far_walls():
    high=subrect(OFFICE,OFFICE_SIZE,HIGH)
    low=subrect(OFFICE,OFFICE_SIZE,LOW)
    def repeated(w,panel):
        return (w,PANEL_TILE if panel else SHEET_TILE,[((.19*w,5.08,.81*w,6.36),high)])
    corner=(.13,None,[])
    return [
        (FAR_WEST,7.28,[corner]+[repeated((16.4-.26)/3,False)]*3+[corner]),
        (FAR_EAST,8.65,[corner,(5.2,PANEL_TILE,[((1.60,.035,2.76,2.32),SMALL)]),
                        (6.05,PANEL_TILE,[((1.1,5.12,4.65,6.36),high)]),
                        (4.89,PANEL_TILE,[((1.55,5.35,3.15,6.34),LOUVRE)]),corner]),
        (FAR_REAR_W,7.28,[repeated((21.7-.26)/4,False)]),
        (FAR_REAR_E,8.65,[repeated((15.5-.26)/3,True)]),
        (FAR_RETURN,6.5,[(2.87,SHEET_TILE,[((.82,.92,2.05,2.50),low),
                                            ((.82,4.55,2.05,5.94),high)])])]

def compose_far(c):
    c.far_glass_samples=[]
    for target,height,bays in far_walls():
        x,y,w,h=target
        sy,sx,Y,X=c.field(x,x+w,y,y+h)
        s=(X-x)/w*sum(b[0] for b in bays)
        z=(Y-y)/h*height
        u,v=np.zeros_like(X),np.zeros_like(Y)
        offset=0
        for width,rect,holes in bays:
            col=(s>=offset)&(s<offset+width)
            if rect:
                rx,ry,rw,rh=rect
                u[col]=rx+(s[col]-offset)*rw/width
                v[col]=ry+z[col]*rh/10.1
            else:
                u[col],v[col]=CHIPS[WHITE]
            for (a,b,e,f),(rx,ry,rw,rh) in holes:
                mask=col&(s>=a+offset)&(s<e+offset)&(z>=b)&(z<f)
                u[mask]=rx+(s[mask]-offset-a)*rw/(e-a)
                v[mask]=ry+(z[mask]-b)*rh/(f-b)
            offset+=width
        iy,ix=(v*c.ss).astype(int),(u*c.ss).astype(int)
        centre=slice(c.ss//2,None,c.ss)
        src_y=iy[centre,centre]//c.ss
        src_x=ix[centre,centre]//c.ss
        glazing_pixels=c.mid[iy[centre,centre],ix[centre,centre]]==GLASS
        c.far_glass_samples.append((x,y,w,h,glazing_pixels,src_y,src_x))
        for channel in (c.mid,c.shade,c.ao,c.height,*c.weather.f.values()):
            channel[sy,sx]=channel[iy,ix]

GLYPHS={'0':('111','101','101','101','111'),'1':('010','110','010','010','111'),
        '2':('111','001','111','100','111'),'T':('111','010','010','010','010'),
        'O':('111','101','101','101','111'),'I':('1','1','1','1','1'),
        'M':('10001','11011','10101','10101','10001'),'S':('111','100','111','001','111')}
def lettering(c,r,word):
    x,y,w,h=r
    fill(c,r,BLUE,height=.009)
    letters=[GLYPHS[k] for k in word]
    n=sum(len(t[0])+1 for t in letters)-1
    unit=min(.8*w/n,.68*h/5)
    left=x+(w-unit*n)/2
    base=y+(h-5*unit)/2
    for glyph in letters:
        for row,line in enumerate(reversed(glyph)):
            for j,ch in enumerate(line):
                if ch=='1':
                    c.paint(left+j*unit,left+(j+1)*unit,base+row*unit,base+(row+1)*unit,WHITE)
        left+=(len(glyph[0])+1)*unit

def paint():
    c=atlas.Canvas(1024,atlas.SS,64)
    walls=[(OFFICE,6.5,SHEET,3.4),(ENTRY,6.5,SHEET,2.4),(BAY,8.65,PANEL,7.7),
           (SHEET_TILE,10.1,SHEET,5.6),(PANEL_TILE,10.1,PANEL,5.6)]
    plinths=[wall(c,*spec) for spec in walls]
    for region,size,opening,count,transom,door in (
        (OFFICE,OFFICE_SIZE,LOW,2,True,False),(OFFICE,OFFICE_SIZE,HIGH,3,False,False),
        (ENTRY,ENTRY_SIZE,MAIN_DOOR,2,False,True),(ENTRY,ENTRY_SIZE,ENTRY_HIGH,2,False,False)):
        casing(c,subrect(region,size,opening),count,transom,door)
    overhead(c)
    for plate,number in zip(PLATES,('01','02')):
        lettering(c,plate,number)
    fill(c,SMALL,WHITE,height=.016)
    x,y,w,h=SMALL
    c.paint(x+4,x+w-4,y+2,y+h-4,LEAF,height=.008)
    casing(c,(x+11,y+65,w-22,62),1)
    c.stroke((x+w-19,y+65),(x+w-9,y+65),2,mid=STEEL,height=.02)
    x,y,w,h=LOUVRE
    fill(c,LOUVRE,WHITE,height=.015)
    c.paint(x+3,x+w-3,y+3,y+h-3,DARK)
    for row in np.arange(y+5,y+h-5,5):
        c.paint(x+4,x+w-4,row,row+2.8,STEEL,height=.022)
    hardstanding(c)
    for i,(x,y) in CHIPS.items():
        c.paint(x-18,x+18,y-9,y+9,i)
    c.paint(0,1024,882,904,WHITE,height=.009)
    c.paint(0,1024,882,885,STEEL,height=.002)
    sy,sx,Y,X=c.field(0,1024,760,865)
    phase=(X%16)/16
    crest=np.clip((.19-abs(phase-.5))*10,0,1)
    c.paint(0,1024,760,865,ROOF,shade=1-.035*(1-crest),height=.025*crest)
    c.paint(0,1024,861,865,STEEL,height=.028)
    sy,sx,Y,X=c.field(0,1024,956,1020)
    rib=np.clip((.32-abs((X%8)/8-.5))*6,0,1)
    c.paint(0,1024,956,1020,WHITE,shade=.95+.05*rib,height=.01*rib)
    c.check_bands({'gutter':((882,904),(WHITE,STEEL)), 'roof':((760,865),(ROOF,STEEL)),
                   'rake sheet':((956,1020),(WHITE,))})
    for region,ids in ((YARD,(ROAD,LINE,STEEL,DARK)),(LOUVRE,(STEEL,DARK,WHITE))):
        x,y,w,h=region
        assert set(np.unique(c.mid[c.sl(x,x+w,y,y+h)])) <= set(ids)
    wear=weathering.Weather(c,clean=(GLASS,),steel=(SHEET,PANEL,WHITE,STEEL,LEAF,ROOF))
    wear.grime()
    wear.fade((SHEET,PANEL,WHITE,ROOF))
    for (r,height,mid,_),pl in zip(walls,plinths):
        x,y,w,h=r
        wear.plinth(x,x+w,y,pl,(CONC,))
        wear.splash(x,x+w,pl,y+h,(mid,),ppm=h/height)
    wear.roof(0,1024,760,105,8.6,(ROOF,))
    for region,size,opening in ((BAY,BAY_SIZE,SHUTTER),(ENTRY,ENTRY_SIZE,MAIN_DOOR)):
        x,y,w,h=subrect(region,size,opening)
        wear.door(x,x+w,y,y+h,(LEAF,WHITE))
    c.shade *= 1+.023*atlas.noise(c,91,12)+.015*atlas.noise(c,92,.8)
    compose_far(c)
    c.pad()
    return c

def matching_rooms(c,image):
    for x,y,w,h,glass,rows,cols in c.far_glass_samples:
        image[y:y+h,x:x+w][glass]=image[rows[glass],cols[glass]]
    return image

def export(variants):
    c=paint()
    out=HERE/'export'
    out.mkdir(exist_ok=True)
    stem=str(out/NAME)
    cavity=atlas.cavity(c,1.5,.012)
    c.weather.dust(cavity,(CONC,LEAF,ROOF))
    glass=atlas.coverage(c,GLASS)
    rough=.023*atlas.noise(c,83,6)*(c.mid != GLASS)
    atlas.save(atlas.orm(c,SURFACE,rough,.38*cavity),stem+'_orm.png')
    atlas.save(atlas.normal_map(c,flat_ids=(GLASS,)),stem+'_normal.png')
    emission=glazing.night_rooms(glass>0,atlas.emission(c,GLASS),merge=0)
    atlas.save(matching_rooms(c,emission),stem+'_emission.png')
    for variant in variants:
        lut=np.zeros((256,3),np.float32)
        lut[:len(COLOURS)]=COLOURS
        lut[SHEET],lut[PANEL]=VARIANTS[variant]
        rgb=glazing.rooms(glass>=.5,atlas.albedo(c,lut,.17*cavity),merge=0)
        rgb[glass>=.5]=np.clip(rgb[glass>=.5],45,70)
        atlas.save(matching_rooms(c,rgb),stem+'_albedo_'+variant+'.png')

if __name__=='__main__':
    export(sys.argv[1:] or VARIANTS)

