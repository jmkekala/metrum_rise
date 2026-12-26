# SPDX-License-Identifier: GPL-2.0-only

"""Paint the plant's exterior. Coordinates are final pixels, V up."""

from pathlib import Path
import sys

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "scripts"))
import atlas
import glazing
import weathering

VARIANTS = ("red_sheet", "grey_panel", "brown_brick")
SIZE = 1024
LOW, HIGH, RIBBON, BRIDGE = (8, 176), (200, 360), (382, 460), (478, 554)
PLANT_ROOF, STACK, TANK, GALV, SOOT, EDGE, LAMP = range(7)
STRIPS = [(568, 612), (626, 678), (690, 735)]
PATCH = {GALV: (700, 758), SOOT: (757, 758), EDGE: (812, 758), LAMP: (876, 771)}
SHUTTER = (8, 752, 207, 909)
STAFF = (226, 752, 301, 909)
LOUVRE = (324, 752, 486, 906)
STAIR = (506, 750, 610, 912)
FUEL = (632, 778, 821, 909)
BADGE = (839, 791, 1006, 902)
BOILER_DECK = (640, 573, 1008, 607)
YARD = (8, 928, 1016, 1016)
# One dedicated paved frontage strip. The unmarked rear yard uses the same asphalt.
YARD_BLANK = (958, 958)
YARD_HALF_WIDTH, YARD_HALF_DEPTH, YARD_FRONTAGE_END = 29.5, 24.75, -15
PARKING_LEFT, PARKING_COUNT, PARKING_WIDTH = -21, 4, 2.65
PARKING_ENTRY, PARKING_LENGTH = -24.50, 5.20
FUEL_EDGES = (19.6, 25.4)
FUEL_DASHES = ((-23.6, -22.0), (-21.1, -19.5), (-18.6, -17.0))


def stalls():
    """Staff bay stripe centres as (left, right, entry, end), in Blender metres."""
    return [(PARKING_LEFT + i * PARKING_WIDTH, PARKING_LEFT + (i + 1) * PARKING_WIDTH,
             PARKING_ENTRY, PARKING_ENTRY + PARKING_LENGTH) for i in range(PARKING_COUNT)]


def fuel_bay():
    """Freight entry (x, y), width and length measured from the dashed lines."""
    entry = FUEL_DASHES[0][0]
    return sum(FUEL_EDGES) / 2, entry, FUEL_EDGES[1] - FUEL_EDGES[0], FUEL_DASHES[-1][1] - entry

MAIN, UPPER, FOOT, JOINT, FRAME, GLASS, RAIL, FELT, CEMENT, ZINC, DARK, RED, ROAD, WHITE, OCHRE, LIP, SKIN, SHUT, BEAM = range(
    19)
BASE = [(125, 61, 50), (173, 176, 172), (136, 133, 123), (90, 87, 78), (151, 155, 149),
        (51, 57, 59), (136, 143, 142), (71, 74, 73), (158, 156, 145), (153, 158, 153),
        (47, 49, 47), (144, 41, 28), (65, 67, 67), (176, 174, 157), (173, 145, 82),
        (92, 98, 98), (145, 150, 148), (106, 113, 111), (82, 88, 87)]


def pattern(c, band, mid, brick):
    a, b = band
    c.paint(0, SIZE, a, b, mid)
    sy, sx, Y, X = c.field(0, SIZE, a, b)
    metres = (Y-a)/(b-a)*(12.8 if band == LOW else 10.8)
    if brick:
        row = np.floor(metres/.078)
        frac = (X/16 + (row % 2)*.5) % 1
        bed = np.minimum((metres/.078) % 1, 1-(metres/.078) % 1)
        groove = np.maximum(np.clip(1-bed/.09, 0, 1),
                            np.clip(1-np.minimum(frac, 1-frac)/.045, 0, 1))
        tone = np.sin(173.3*np.floor(X/16+(row % 2)*.5)+row*81.2)
        c.shade[sy, sx] *= 1+.104*tone+.15*groove
        c.height[sy, sx] = .0045*(1-groove)
        for z in ([4.2, 8.4, 12.5] if band == LOW else [3.6, 7.2, 10.55]):
            p = a+z/(12.8 if band == LOW else 10.8)*(b-a)
            c.paint(0, SIZE, p-1.3, p+1.3, FOOT, height=.006)
    else:
        # Folded vertical trapezoids, broad panel modules and fastened horizontal laps.
        phase = np.abs((X % 16)-8)
        c.height[sy, sx] = .013*np.clip((phase-4)/1.7, 0, 1)
        c.shade[sy, sx] *= 1+.021*np.sin(np.floor(X/64)*2.72)-.055*(phase < 3.8)
        for x in range(0, SIZE, 128):
            c.paint(x, x+1.1, a, b, mid, shade=.77, height=-.004)
        for frac in (.333, .666, .985):
            p = a+(b-a)*frac
            c.paint(0, SIZE, p-.55, p+.55, mid, shade=.74, height=.008)
            for x in range(5, SIZE, 32):
                c.disc(x, p-1.7, .61, mid, shade=.60, height=.004)
    if band == LOW:
        p = a+(b-a)*.10
        c.paint(0, SIZE, a, p, FOOT, height=0)
        for x in range(0, SIZE, 192):
            c.paint(x, x+1.25, a, p, JOINT, height=-.004)
        c.paint(0, SIZE, p, p+1.6, LIP, height=.014)


def glazing_band(c):
    a, b = RIBBON
    c.paint(0, SIZE, a, b, FRAME, height=.012)
    for x in range(0, SIZE, 64):
        for lo, hi in [(a+4, a+49), (a+52, b-4)]:
            c.paint(x+2.4, x+61.6, lo, hi, GLASS, height=0)
    x, y, r, t = STAIR
    c.paint(x, r, y, t, FRAME, height=.014)
    for i in range(10):
        yy = y+i*(t-y)/10
        for a, b in [(x+5, x+49), (x+54, r-5)]:
            c.paint(a, b, yy+2.7, yy+14.8, GLASS, height=0)


def label(c, rect, value):
    from PIL import Image, ImageDraw, ImageFont
    x, y, r, t = rect
    w, h = (r-x)*c.ss, (t-y)*c.ss
    im = Image.new("L", (w, h))
    font = ImageFont.load_default(size=round(h*.85))
    d = ImageDraw.Draw(im)
    d.text((w/2, h/2), value, fill=255, font=font, anchor="mm", stroke_width=0)
    sy, sx = c.sl(x, r, y, t)
    c.mid[sy, sx][np.flipud(np.asarray(im)) > 100] = WHITE


def equipment(c):
    a, b = BRIDGE
    c.paint(0, SIZE, a, b, SKIN)
    for x in range(0, SIZE, 16):
        c.paint(x, x+2, a, b, SKIN, shade=.84, height=.012)
    c.paint(0, SIZE, a, a+10, BEAM, height=.02)
    c.paint(0, SIZE, b-4, b, RAIL, height=.018)
    for x in range(0, SIZE, 256):
        c.paint(x, x+3, a+9, b, RAIL, height=.012)
        c.paint(x+21, x+54, a+31, a+52, LIP, height=.014)
        for y in range(a+33, a+51, 4):
            c.paint(x+23, x+52, y, y+1.8, DARK, height=-.004)
    for i, mid in enumerate([FELT, CEMENT, ZINC]):
        a, b = STRIPS[i]
        c.paint(0, SIZE, a, b, mid)
        for x in range(0, SIZE, 64 if i != 1 else 256):
            c.paint(x, x+1.3, a, b, mid, shade=.82, height=.004)
        if i:
            c.paint(0, SIZE, a+2, a+3.5, mid, shade=.78, height=-.003)
    # Formwork lifts and mildly variable casting bays run around the concrete shaft.
    a, b = STRIPS[STACK]
    sy, sx, Y, X = c.field(0, SIZE, a, b)
    lift = (Y-a)/(b-a)*18
    c.shade[sy, sx] *= (1+.027*np.sin(np.floor(lift)*41.4)-.075*(lift % 1 < .11))
    for k in (4, 12):
        xx = k*64
        c.paint(xx-6, xx+6, b-1.65, b-.42, RED)
        c.paint(xx-5, xx+5, a+26, a+27.25, RED)
    a, b = STRIPS[TANK]
    for y in (a+10, a+20, a+30, a+40):
        c.paint(0, SIZE, y, y+.62, LIP, height=.007)
    c.paint(741, 805, a+21, a+30, BEAM)
    label(c, (743, a+21, 803, a+30), "AK 01")
    a, b = STRIPS[PLANT_ROOF]
    for yy in range(a+3, b, 8):
        c.paint(0, SIZE, yy, yy+.7, FELT, shade=.80, height=.004)
    # Sheet-metal roof curbs also locate the two extracts when their hoods flatten.
    x0,y0,x1,y1 = BOILER_DECK
    for x,y in [(-18,4),(-12.4,9.4)]:
        u = x0 + (x + 22.8)/17.6*(x1-x0)
        v = y0 + (y + 1.6)/17.1*(y1-y0)
        c.paint(u-30,u+30,v-2.25,v+2.25,LIP,height=.012)
        c.paint(u-26,u+26,v-1.7,v+1.7,RAIL,height=.018)
    for k, mid in [(GALV, RAIL), (SOOT, DARK), (EDGE, LIP), (LAMP, RED)]:
        x, y = PATCH[k]
        c.paint(x-17, x+17, y-9, y+9, mid)
    x, y, r, t = SHUTTER
    c.paint(x, r, y, t, FRAME)
    c.paint(x+5, r-5, y+3, t-21, SHUT)
    for yy in range(y+4, t-21, 7):
        c.paint(x+5, r-5, yy, yy+1.3, LIP, height=.007)
    for xx in range(x+17, r-16, 29):
        c.rounded_rect(xx, y+77, 21, 7, 2, FRAME, height=.007)
        c.rounded_rect(xx+1, y+78, 19, 5, 2, GLASS)
    c.paint(x+3, r-3, t-19, t-3, BEAM)
    label(c, (x+5, t-18, r-5, t-4), "HUOLTO   /   01")
    # Fuel receiving shutter shares its construction but carries the operating label.
    x, y, r, t = FUEL
    c.paint(x, r, y, t, FRAME)
    c.paint(x+5, r-5, y+3, t-19, SHUT)
    for yy in range(y+4, t-19, 6):
        c.paint(x+5, r-5, yy, yy+1.2, LIP, height=.007)
    for xx in range(x+17, r-18, 29):
        c.rounded_rect(xx, y+61, 20, 6, 2, GLASS)
    c.paint(x+3, r-3, t-17, t-3, BEAM)
    label(c, (x+4, t-16, r-4, t-4), "POLTTOAINE   /   02")
    x, y, r, t = BADGE
    c.paint(x, r, y, t, BEAM)
    c.paint(x+3, x+8, y+5, t-5, OCHRE)
    label(c, (x+11, y+28, r-4, t-3), "K 1")
    label(c, (x+11, y+5, r-4, y+26), "KATTILAHALLI")
    x, y, r, t = STAFF
    c.paint(x, r, y, t, FRAME)
    c.paint(x+5, r-5, y+3, t-5, BEAM)
    c.paint(x+13, r-13, y+82, t-14, FRAME)
    c.paint(x+15, r-15, y+84, t-16, GLASS)
    c.paint(r-17, r-9, y+67, y+70, RAIL, height=.017)
    x, y, r, t = LOUVRE
    c.paint(x, r, y, t, FRAME)
    c.paint(x+4, r-4, y+4, t-4, DARK)
    for yy in range(y+6, t-6, 8):
        c.paint(x+5, r-5, yy, yy+4.8, LIP, height=.017)
    c.paint(x+79, x+82, y+4, t-4, FRAME, height=.02)


def pavement(c):
    x, y, r, t = YARD
    c.paint(x, r, y, t, ROAD)

    def pt(a, b):
        return (x + (a + YARD_HALF_WIDTH) / (2 * YARD_HALF_WIDTH) * (r - x),
                y + (b + YARD_HALF_DEPTH) / (YARD_FRONTAGE_END + YARD_HALF_DEPTH) * (t - y))

    def line(p, q, mid=WHITE):
        c.stroke(pt(*p), pt(*q), 1.7, mid, shade=.87)
    bays = stalls()
    for left, _, entry, end in bays:
        line((left, entry), (left, end))
    _, last_edge, entry, end = bays[-1]
    line((last_edge, entry), (last_edge, end))
    line((bays[0][0], end), (last_edge, end))
    for xx in FUEL_EDGES:
        for start, end in FUEL_DASHES:
            line((xx, start), (xx, end), OCHRE)
    # Heel-proof channel grate across the delivery threshold.
    gx, gy = pt(18.2, -15.72)
    gr, gt = pt(27.0, -15.38)
    c.paint(gx, gr, gy, gt, LIP)
    for xx in np.arange(gx+1, gr-2, 3.0):
        c.paint(xx, xx+1.6, gy+.5, gt-.5, DARK)
    sy, sx, Y, X = c.field(x, r, y, t)
    asphalt = c.mid[sy, sx] == ROAD
    wear = np.zeros_like(X)
    for xx in (20.9, 23.4, -6.8, -4.6):
        stripe = pt(xx, -24)[0]
        wear += np.exp(-((X-stripe)/7.1)**2)
    grain = np.random.default_rng(824).normal(0, .065, X.shape)
    c.shade[sy, sx] *= np.where(asphalt, 1+grain+.075*wear, 1)
    # Hatched keep-clear beside the service roller.
    for xx in [-3, -2.2, -1.4, -.6]:
        line((xx, -16.1), (xx+1.7, -18.2), OCHRE)


def export(variants):
    for family, schemes in [(False, [v for v in variants if v != "brown_brick"]),
                            (True, [v for v in variants if v == "brown_brick"])]:
        if not schemes:
            continue
        c = atlas.Canvas()
        pattern(c, LOW, MAIN, family)
        pattern(c, HIGH, UPPER, family)
        glazing_band(c)
        equipment(c)
        pavement(c)
        c.check_bands({"ribbon": (RIBBON, [GLASS, FRAME]), "roof": (STRIPS[0], [FELT, LIP, RAIL])})
        w = weathering.Weather(c, clean=(GLASS, RED))
        w.grime()
        w.fade((MAIN, UPPER, SKIN, SHUT))
        w.wash((MAIN, UPPER, CEMENT))
        w.plinth(0, SIZE, LOW[0], LOW[0]+16.8, (FOOT,), ppm=13.125)
        c.pad()
        assert np.all(c.mid != atlas.UNPAINTED)
        cav = atlas.cavity(c)
        glass = atlas.coverage(c, [GLASS]) > .45
        out = HERE/"export"
        out.mkdir(exist_ok=True)

        def save(key, arr):
            atlas.save(arr, out/("voimalaitos_"+key+".png"))
        surf = {i: (.62, 0.) for i in range(len(BASE))}
        for i in (RAIL, ZINC):
            surf[i] = (.45, .80)
        for i in (MAIN, UPPER):
            surf[i] = (.81 if family else .49, 0.)
        surf.update({GLASS: (.086, 0), FOOT: (.84, 0), FELT: (.89, 0), ROAD: (.92, 0),
                     SKIN: (.50, .18), DARK: (.93, 0), CEMENT: (.80, 0)})
        suffix = "_brown_brick" if family else ""
        save("normal"+suffix, atlas.normal_map(c, flat_ids=(GLASS,)))
        save("orm"+suffix, atlas.orm(c, surf, cavity_ao=cav*.23))
        if not family:
            emit = atlas.emission_colours(c, {GLASS: (255, 255, 255), RED: (255, 17, 6)})
            save("emission", glazing.night_rooms(glass, emit, merge=0))
        for scheme in schemes:
            lut = np.zeros((256, 3), np.float32)
            lut[:len(BASE)] = BASE
            if scheme == "grey_panel":
                lut[[MAIN, UPPER, SKIN]] = [(72, 79, 82), (139, 145, 146), (106, 116, 119)]
            if family:
                lut[[MAIN, UPPER, SKIN]] = [(115, 76, 58), (134, 88, 64), (113, 122, 122)]
            rgb = atlas.albedo(c, lut, grime=cav*.10)
            save("albedo_"+scheme, glazing.rooms(glass, rgb, merge=0))


if __name__ == "__main__":
    export(sys.argv[1:] or VARIANTS)
