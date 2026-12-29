# SPDX-License-Identifier: GPL-3.0-or-later
"""Lamelli 8: eight-storey concrete slab block, 1970s. Metres, Z up, street on -Y.
blender -b --factory-startup -P build.py -- [scheme] ; writes export/lamelli_8_lod0..3.glb"""
import bpy, json, math, os, random, sys
from mathutils import Vector as V, Matrix
HERE = os.path.dirname(os.path.abspath(__file__)); TEX = HERE+"/tex/"; REG = json.load(open(TEX+"regions.json")); N = 2048.
UP = V((0, 0, 1)); F0, FH, FLOORS = 1.0, 3.0, 8; TOP = F0+FH*FLOORS; X0, BAYS, B = -22.5, 15, 3.0; YF, YB, YP = -6.0, 5.6, 7.1
STAIR = (2, 7, 12); LOD = 0; NAME = "lamelli_8"; FURNITURE = True

class M:
    def __init__(s): s.v, s.f, s.uv, s.c, s.mi = [], [], [], [], []
    def quad(s, pts, reg, uv=(0, 0, 1, 1), col=(1, 1, 1, 1), glass=False, flip=False):
        """pts: lower left, lower right, upper right, upper left seen from outside. uv in shares of the region, v upwards."""
        x, y, w, h = REG[reg]; u0, v0, u1, v1 = uv; q = [(u0, v0), (u1, v0), (u1, v1), (u0, v1)]
        i = len(s.v); s.v += [tuple(p) for p in pts]; s.f.append((i, i+1, i+2, i+3))
        s.uv += [((x+.5+a*(w-1))/N, 1-(y+.5+(1-b)*(h-1))/N) for a, b in q]; s.c += [(k, k, k*.985, 1) for k in col]; s.mi.append(1 if glass else 0)
    def box(s, a, b, reg, M4=None, col=1., faces="xXyYzZ", uv=(0, 0, 1, 1)):
        (x0, y0, z0), (x1, y1, z1) = a, b; p = [V(q) for q in ((x0,y0,z0),(x1,y0,z0),(x1,y1,z0),(x0,y1,z0),(x0,y0,z1),(x1,y0,z1),(x1,y1,z1),(x0,y1,z1))]
        if M4: p = [M4 @ q for q in p]
        for k, q in dict(y=(0,1,5,4), X=(1,2,6,5), Y=(2,3,7,6), x=(3,0,4,7), Z=(4,5,6,7), z=(3,2,1,0)).items():
            if k in faces: s.quad([p[i] for i in q], reg, uv, (col*(.8 if k == "z" else 1),)*4)
    def bar(s, a, b, w, reg, sides=4, col=1.):
        a, b = V(a), V(b); d = b-a; q = Matrix.Translation(a) @ d.to_track_quat("Z", "Y").to_matrix().to_4x4()
        r = [(w*.5*math.cos(2*math.pi*(i+.5)/sides)/math.cos(math.pi/sides), w*.5*math.sin(2*math.pi*(i+.5)/sides)/math.cos(math.pi/sides)) for i in range(sides)]
        for i in range(sides): (x0, y0), (x1, y1) = r[i], r[(i+1) % sides]; s.quad([q@V((x0,y0,0)), q@V((x1,y1,0)), q@V((x1,y1,d.length)), q@V((x0,y0,d.length))], reg, col=(col,)*4)
        if sides > 4:                                              # lids for pipes and pots
            for i in range(1, sides-2, 2): s.quad([q@V((*r[0], d.length)), q@V((*r[i], d.length)), q@V((*r[i+1], d.length)), q@V((*r[min(i+2, sides-1)], d.length))], reg, col=(col*.8,)*4)

def rnd(*k): return random.Random(repr(k)).random()
def pick(name, n, *k):
    i = int(rnd(name, *k)*n) % n
    if name == "plinth" and i % 2 and rnd("tag", *k) > .22: i -= 1          # graffiti only here and there
    return "%s%d" % (name, i)
def tone(k, z):
    """Age by height: panels differ, dark run-off under the roof, splash at the ground."""
    t = .93+.07*rnd("tone", *k); t *= 1-.16*max(0, min(1, (z-TOP+1.4)/1.8)); return t*(1-.12*max(0, 1-(z-F0+1)/2.5))

def wall(m, o, u, w, z0, z1, holes, reg, key, uw=B, uh=FH, vz0=None):
    """One panel with openings (a, b, c, d) in panel metres; texture follows the panel, so stains sit under the sills."""
    if LOD >= 2: holes = [t for t in holes if t[2] < .5 and t[0] == .3]
    o, u = V(o), V(u); vz0 = z0 if vz0 is None else vz0; P = lambda a, z: V((o.x+u.x*a, o.y+u.y*a, z))
    us = sorted({0, w, *[q for t in holes for q in t[:2]]}); zs = sorted({z0, z1, *[q for t in holes for q in t[2:4]]})
    for a, b in zip(us, us[1:]):
        run = None; spans = []
        for c, d in zip(zs, zs[1:]):
            if any(t[0] <= a+1e-6 and b <= t[1]+1e-6 and t[2] <= c+1e-6 and d <= t[3]+1e-6 for t in holes): run = None; continue
            if run: run[1] = d
            else: run = [c, d]; spans.append(run)
        for c, d in spans: m.quad([P(a,c), P(b,c), P(b,d), P(a,d)], reg, (a/uw, (c-vz0)/uh, b/uw, (d-vz0)/uh), (tone(key, c), tone(key, c), tone(key, d), tone(key, d)))
def reveal(m, o, u, h, depth, reg="wht", bottom="flash", shade=.72):
    o, u = V(o), V(u); n = u.cross(UP); a, b, c, d = h; P = lambda x, z, e=0: V((o.x+u.x*x-n.x*e, o.y+u.y*x-n.y*e, z))
    s = .8; k = (1*s, 1*s, .85*s, .85*s)
    m.quad([P(a,c), P(a,c,depth), P(a,d,depth), P(a,d)], reg, col=k); m.quad([P(b,c,depth), P(b,c), P(b,d), P(b,d,depth)], reg, col=k)
    m.quad([P(a,d,depth), P(b,d,depth), P(b,d), P(a,d)], reg, col=(shade*.8,)*4); m.quad([P(a,c), P(b,c), P(b,c,depth), P(a,c,depth)], bottom)
def pane(m, o, u, h, depth, reg, mirror=False, col=1.):
    o, u = V(o), V(u); n = u.cross(UP); a, b, c, d = h; P = lambda x, z: V((o.x+u.x*x-n.x*depth, o.y+u.y*x-n.y*depth, z))
    m.quad([P(a,c), P(b,c), P(b,d), P(a,d)], reg, (1, 0, 0, 1) if mirror else (0, 0, 1, 1), (col, col, col*.86, col*.86))

# ---------------------------------------------------------------- street
def street(m):
    u = (1, 0, 0)
    for i in range(BAYS):
        x = X0+i*B
        if i in STAIR: tower(m, x, "ABC"[STAIR.index(i)]); continue
        o = (x, YF, 0); lft = i % 5 in (0, 3); cel = LOD < 3 and i % 2 == 0
        ch = [(1.05, 1.95, .38, .80)] if cel else []
        wall(m, (x, YF+.05, 0), u, B, 0, F0, ch, pick("plinth", 4, i), ("pl", i), B, F0)
        for h in ch:
            if LOD < 2: reveal(m, (x, YF+.05, 0), u, h, .12, "conc", "conc")
            pane(m, (x, YF+.05, 0), u, h, .12 if LOD < 2 else -.03, "cellar")
        # the window band runs through each pair of bays: window, sheet, sheet, window
        for k in range(FLOORS):
            z = F0+k*FH; c, d = z+.85, z+2.25; a, b = (.35, 3.0) if lft else (0, 2.65); reg = pick("white", 6, i, k); hole = (a, b, c, d)
            wall(m, o, u, B, z, z+FH, [hole], reg, ("w", i, k)); dep = .16 if LOD < 2 else -.03
            if LOD < 2:
                P = lambda q, zz, e=0: (x+q, YF+e, zz); s = .75
                m.quad([P(a,d,dep), P(b,d,dep), P(b,d), P(a,d)], "wht", col=(.55,)*4); m.quad([P(a,c,-.04), P(b,c,-.04), P(b,c+.02,dep), P(a,c+.02,dep)], "flash")
                m.quad([P(a,c-.05,-.04), P(b,c-.05,-.04), P(b,c,-.04), P(a,c,-.04)], "flash", col=(.7,)*4)
                if lft: m.quad([P(a,c), P(a,c,dep), P(a,d,dep), P(a,d)], "wht", col=(s, s, .6, .6))
                else: m.quad([P(b,c,dep), P(b,c), P(b,d), P(b,d,dep)], "wht", col=(s, s, .6, .6))
            w0, w1 = (a, a+1.9) if lft else (b-1.9, b); r = rnd("win", i, k)
            pane(m, o, u, (w0, w1, c, d), dep, "win%d" % (0 if r < .4 else 1 if r < .62 else 2 if r < .84 else 3), not lft)
            s0, s1 = (w1, b) if lft else (a, w0); e = dep-.05 if LOD < 2 else dep
            q = "infill%d" % int(rnd("inf", i, k)*4); m.quad([(x+s0, YF+e, c), (x+s1, YF+e, c), (x+s1, YF+e, d), (x+s0, YF+e, d)], q, (0, 0, .7, 1), (.97, .97, .72, .72))
            if LOD < 2: xx = x+(s0 if lft else s1); q = [(xx, YF+dep, c), (xx, YF+e, c), (xx, YF+e, d), (xx, YF+dep, d)]; m.quad(q if lft else [q[1], q[0], q[3], q[2]], "dark")
            if LOD == 0 and rnd("vent", i, k) < .16 and r >= .62:                          # an opened vent sash
                ax = x+(w1 if lft else w0); sg = -1 if lft else 1; m.bar((ax+sg*.02, YF+.12, c+.70), (ax+sg*.30, YF-.12, c+.70), .05, "dark"); G = Matrix.Translation((ax+sg*.02, YF+.1, c+.08)) @ Matrix.Rotation(-sg*.75, 4, "Z")
                m.box((0 if sg > 0 else -.38, -.02, 0), (.38 if sg > 0 else 0, .02, 1.24), "dark", G)
def tower(m, x, letter):
    """Stair bay: raw concrete, a step in front of the white wall, one window at every half landing."""
    y = YF-.35; u = (1, 0, 0); o = (x, y, 0); top = TOP+1.1; ent = (.3, 2.7, .15, 2.62)
    wall(m, o, u, B, 0, F0+2.4, [ent], pick("raw", 6, x), ("t", x), B, 3.4)
    for k in range(FLOORS-1):
        z = F0+2.4+k*FH; h = (.85, 2.15, z, z+1.2) if False else (.85, 2.15, z+.25, z+1.45)
        wall(m, o, u, B, z, z+FH, [h], pick("raw", 6, x, k), ("t", x, k)); dep = .2 if LOD < 2 else -.03
        if LOD < 2: reveal(m, o, u, h, dep, "conc")
        pane(m, o, u, h, dep, "stairwin")
    z = F0+2.4+(FLOORS-1)*FH; wall(m, o, u, B, z, top, [], pick("raw", 6, x, 9), ("t", x, 9))
    for sx, a in ((x, 0), (x+B, 1)):
        P = [(sx, YF, 0), (sx, y, 0)] if a == 0 else [(sx, y, 0), (sx, YF, 0)]
        for k in range(FLOORS+1): z0, z1 = k*FH, min((k+1)*FH, top); m.quad([(*P[0][:2], z0), (*P[1][:2], z0), (*P[1][:2], z1), (*P[0][:2], z1)], "raw0", (0, 0, .12, 1), (tone(("s", x, k), z0),)*4)
    m.box((x, YF, TOP+.4), (x+B, YF+.3, top), "conc", faces="xXY", col=.8); m.box((x-.05, y-.05, top), (x+B+.05, YF+.35, top+.07), "flash")
    entrance(m, x, y, ent, letter)

# ---------------------------------------------------------------- entrance, with a hall behind clear glass
def entrance(m, x, y, h, letter):
    a, b, z0, z1 = x+h[0], x+h[1], h[2], h[3]; yd = y+1.25; T = "tile"
    if LOD >= 2:
        m.quad([(a, y+.02, z0), (b, y+.02, z0), (b, y+.02, z1), (a, y+.02, z1)], "woodh", col=(.35,)*4); m.quad([(a+.15, y, z0+.1), (a+1.15, y, z0+.1), (a+1.15, y, z1-.4), (a+.15, y, z1-.4)], "stairwin")
    else:
        # brick-lined porch
        m.quad([(a, y, z0), (a, yd, z0), (a, yd, z1), (a, y, z1)], T, (0, 0, .52, 1), (.85, .7, .6, .75)); m.quad([(b, yd, z0), (b, y, z0), (b, y, z1), (b, yd, z1)], T, (0, 0, .52, 1), (.7, .85, .75, .6))
        m.quad([(a, yd, z1), (b, yd, z1), (b, y, z1), (a, y, z1)], "wht", col=(.62,)*4); m.quad([(a, y, z0), (b, y, z0), (b, yd, z0), (a, yd, z0)], "conc", col=(.85, .85, .7, .7))
        # door screen: leaf 1.0 x 2.1, side light, transom; varnished wood
        d0, d1 = a+.18, a+1.18; tz = z0+2.12; W = "wood"
        for q0, q1 in ((a, d0), (d1, d1+.1), (b-.1, b)): m.box((q0, yd-.05, z0), (q1, yd+.05, z1), W, faces="yYxX")
        m.box((d0, yd-.05, tz), (b-.1, yd+.05, tz+.1), "woodh", faces="yYzZ"); m.box((d0, yd-.05, z1-.08), (b-.1, yd+.05, z1), "woodh", faces="yYz"); m.box((d1+.1, yd-.05, z0), (b-.1, yd+.05, z0+.38), "woodh", faces="yYZ")
        g = [(d1+.1, b-.1, z0+.38, tz), (d0, b-.1, tz+.1, z1-.08), (d0+.13, d1-.13, z0+.34, tz-.14)]
        m.box((d0, yd-.03, z0), (d0+.13, yd+.02, tz), W, faces="yYX"); m.box((d1-.13, yd-.03, z0), (d1, yd+.02, tz), W, faces="yYx"); m.box((d0+.13, yd-.03, z0), (d1-.13, yd+.02, z0+.34), "woodh", faces="yYZ"); m.box((d0+.13, yd-.03, tz-.14), (d1-.13, yd+.02, tz), "woodh", faces="yYz")
        m.quad([(d0+.02, yd-.035, z0+.02), (d1-.02, yd-.035, z0+.02), (d1-.02, yd-.035, z0+.2), (d0+.02, yd-.035, z0+.2)], "steel")
        for p, q, c, d in g: m.quad([(p, yd, c), (q, yd, c), (q, yd, d), (p, yd, d)], "wht", glass=True)
        m.bar((d1-.2, yd-.1, z0+.85), (d1-.2, yd-.1, z0+1.45), .035, "steel")
        for q in (.9, 1.4): m.bar((d1-.2, yd-.1, z0+q), (d1-.2, yd-.02, z0+q), .025, "steel")
        hall(m, a, b, z0, z1, yd)
        # name board, door phone, letters
        m.box((b-.03, yd-.95, z0+1.1), (b, yd-.35, z0+1.9), "dark", faces="xyY"); m.quad([(b-.032, yd-.36, z0+1.12), (b-.032, yd-.94, z0+1.12), (b-.032, yd-.94, z0+1.88), (b-.032, yd-.36, z0+1.88)], "board")
        m.box((d0-.14, yd-.09, z0+1.25), (d0-.03, yd-.05, z0+1.5), "steel")
        if LOD == 0:
            m.quad([(a+.004, yd-.95, z0+1.2), (a+.004, yd-.35, z0+1.2), (a+.004, yd-.35, z0+1.62), (a+.004, yd-.95, z0+1.62)], "notice")
            m.box((a+.45, y+.25, z1-.09), (a+.75, y+.55, z1-.005), "lamp", faces="xXyYz")
    # canopy: thin slab on two posts, dark edge, felt on top, a lantern with the letter
    ca, cb, cy, cz = x-.45, x+B+.45, y-1.55, 2.78
    m.box((ca, cy, cz), (cb, y, cz+.16), "conc", faces="z", col=.72); m.quad([(ca, cy, cz+.3), (cb, cy, cz+.3), (cb, y, cz+.3), (ca, y, cz+.3)], "roof", (0, 0, .8, .32))
    for f, q0, q1 in (("y", (ca, cy), (cb, cy)), ("x", (ca, y), (ca, cy)), ("X", (cb, cy), (cb, y))): m.quad([(*q0, cz-.02), (*q1, cz-.02), (*q1, cz+.33), (*q0, cz+.33)], "fascia", (0, 0, 1 if f == "y" else .4, 1)); 
    if LOD < 3:
        for px in (ca+.18, cb-.18): m.bar((px, cy+.2, 0), (px, cy+.2, cz), .09, "dark", 4 if LOD else 6)
    lx, lz, e = ca+.42, cz-.12, .27; m.box((lx-e, cy-.16, lz), (lx+e, cy, lz+2*e), "dark", faces="xXZz"); m.quad([(lx-e, cy-.16, lz), (lx+e, cy-.16, lz), (lx+e, cy-.16, lz+2*e), (lx-e, cy-.16, lz+2*e)], "sign"+letter)
    # landing, step, grate, rail, and what gathers at a door
    m.box((a-.35, y-1.45, 0), (b+.35, y, .15), "conc", faces="xXyZ")
    if LOD < 2:
        m.quad([(a+.2, y-.75, .155), (a+1.2, y-.75, .155), (a+1.2, y-.2, .155), (a+.2, y-.2, .155)], "black")
    if LOD == 0 and FURNITURE:
        s = 1 if letter != "B" else -1; ex = (b if s > 0 else a)+s*.28
        for yy in (y-1.35, y-.7, y-.1): m.bar((ex, yy, .15), (ex, yy, 1.05), .04, "steel")
        for z in (.6, 1.05): m.bar((ex, y-1.35, z), (ex, y-.1, z), .04, "steel")
        bx = x+(B+.55 if s > 0 else -2.35)                                                    # bench, bin
        for q in (.2, 1.6): m.box((bx+q-.05, y+.02-.42, 0), (bx+q+.05, y-.02, .42), "conc")
        for q in (0, .14, .28): m.box((bx, y-.42+q, .42), (bx+1.8, y-.31+q, .47), "rail")
        gx = x+(-.75 if s > 0 else B+.75); m.bar((gx, y-.2, 0), (gx, y-.2, .8), .4, "dark", 8); m.bar((gx, y-.2, .8), (gx, y-.2, .86), .44, "steel", 8)
        rx = x+(-3.3 if s > 0 else B+1.5)                                                     # bicycle rack with bikes
        for q in range(4): m.bar((rx+q*.7, y-.75, 0), (rx+q*.7, y-.75, .55), .035, "steel"); m.bar((rx+q*.7, y-.15, 0), (rx+q*.7, y-.15, .55), .035, "steel"); m.bar((rx+q*.7, y-.75, .55), (rx+q*.7, y-.15, .55), .035, "steel")
        for q in range(3):
            if rnd("bike", x, q) < .7: bike(m, (rx+.12+q*.7, y-1.05+.12*rnd("by", x, q), 0), math.pi/2+.16*(rnd("bq", x, q)-.5), ("red", "teal", "black", "blue")[int(rnd("bc", x, q)*4)])
def hall(m, a, b, z0, z1, y):
    """Half a flight up from the door to the ground-floor landing; two flat doors at its back."""
    zc, yb = z1+.5, y+3.4; yl = y+2.0; n = 5; r = (F0-z0)/n; L = 1.05
    m.quad([(a, y, z0), (b, y, z0), (b, yl, z0), (a, yl, z0)], "terrazzo"); m.quad([(a, yl, F0), (b, yl, F0), (b, yb, F0), (a, yb, F0)], "terrazzo")
    m.quad([(a, yb, zc), (b, yb, zc), (b, y, zc), (a, y, zc)], "inceil"); m.quad([(b, y, z1), (a, y, z1), (a, y, zc), (b, y, zc)], "inwall")
    for p in ([(a, y, z0), (a, yb, z0), (a, yb, zc), (a, y, zc)], [(b, yb, z0), (b, y, z0), (b, y, zc), (b, yb, zc)], [(a, yb, z0), (b, yb, z0), (b, yb, zc), (a, yb, zc)]): m.quad(p, "inwall", col=(.8, .8, 1, 1))
    for p in ([(a+.003, y, z0), (a+.003, yb, z0), (a+.003, yb, z0+1.25), (a+.003, y, z0+1.25)], [(b-.003, yb, z0), (b-.003, y, z0), (b-.003, y, z0+1.25), (b-.003, yb, z0+1.25)]): m.quad(p, "acc", col=(.62,)*4)
    for i in range(n):
        q0 = yl-(n-1-i)*.28-.28; m.box((a, q0, z0), (b, q0+.28 if i < n-1 else yl, z0+r*(i+1)), "terrazzo", faces="yZ", col=.95)
    for q in (.28, 1.45): m.quad([(a+q, yb-.01, F0), (a+q+.9, yb-.01, F0), (a+q+.9, yb-.01, F0+2.0), (a+q, yb-.01, F0+2.0)], "flatdoor")
    m.quad([(a+.01, y+.15, z0+1.0), (a+.01, y+.95, z0+1.0), (a+.01, y+.95, z0+1.6), (a+.01, y+.15, z0+1.6)], "post")
    m.box((b-.12, y+.2, z0+.12), (b-.02, y+.85, z0+.7), "wht"); m.box(((a+b)/2-.55, y+1.1, zc-.09), ((a+b)/2+.55, y+1.35, zc-.01), "lamp", faces="xXyYz"); m.box(((a+b)/2-.55, yb-.8, zc-.09), ((a+b)/2+.55, yb-.6, zc-.01), "lamp", faces="xXyYz")
    if LOD == 0:
        m.bar((b-.12, yl-1.4, z0+.95), (b-.12, yl, F0+.95), .05, "rail"); m.bar((b-.12, yl, F0+.95), (b-.12, yb, F0+.95), .05, "rail")
        for q in (.0, .35, .7): m.bar((b-.12, yl-1.4+q*2, z0+.1+q*1.2), (b-.12, yl-1.4+q*2, z0+.95+q*1.2), .025, "dark")

def bike(m, at, yaw, colour):
    T = Matrix.Translation(at) @ Matrix.Rotation(yaw, 4, "Z")
    for cx in (0, 1.02):
        r = [(cx+.33*math.cos(t*math.pi/4), .34+.33*math.sin(t*math.pi/4)) for t in range(8)]
        for i in range(8): (p, q), (p2, q2) = r[i], r[(i+1) % 8]; m.bar(T@V((p, 0, q)), T@V((p2, 0, q2)), .035, "rubber", 3)
    P = dict(r=(0, .34), f=(1.02, .34), c=(.42, .30), s=(.30, .82), h=(.84, .84), t=(.30, .92), b=(.80, 1.0))
    for p, q in ("rc", "cs", "sh", "ch", "hf", "rs", "st", "hb"): m.bar(T@V((P[p][0], 0, P[p][1])), T@V((P[q][0], 0, P[q][1])), .035, colour, 3)
    m.box((.2, -.06, .92), (.42, .06, .97), "black", T); m.bar(T@V((.8, -.25, 1.0)), T@V((.8, .25, 1.0)), .03, "black", 3)

# ---------------------------------------------------------------- yard side: three balcony stacks
def yard(m):
    u = (-1, 0, 0)
    for i in range(BAYS):
        x1 = X0+(i+1)*B; o = (x1, YB, 0); bal = i % 5 in (1, 2, 3)
        wall(m, (x1, YB-.05, 0), u, B, 0, F0, [], pick("plinth", 4, "b", i), ("pb", i), B, F0)
        for k in range(FLOORS): backbay(m, i, k, o, u, bal)
def backbay(m, i, k, o, u, bal):
    for _ in (0,):
        if 1:
            z = F0+k*FH; dep = .14 if LOD < 2 else -.03
            if not bal:
                h = (.55, 2.45, z+.85, z+2.25); wall(m, o, u, B, z, z+FH, [h], pick("white", 6, "b", i, k), ("b", i, k))
                if LOD < 2: reveal(m, o, u, h, dep)
                r = rnd("bw", i, k); pane(m, o, u, h, dep, "win%d" % (0 if r < .4 else 1 if r < .7 else 3)); continue
            fl = rnd("side", i) < .5; dr = (.3, 1.15, z+.08, z+2.18) if fl else (1.85, 2.7, z+.08, z+2.18); w = (1.35, 2.75, z+.88, z+2.18) if fl else (.25, 1.65, z+.88, z+2.18)
            wall(m, o, u, B, z, z+FH, [dr, w] if LOD < 2 else [], "conc", ("c", i, k), B, FH)
            for h, n in ((dr, "bdoor%d" % (rnd("d", i, k) < .4)), (w, "bwin%d" % (rnd("v", i, k) < .4))): pane(m, o, u, h, .04 if LOD < 2 else -.03, n, col=.86)
def stacks(m):
    for s in range(3): stack(m, X0+s*15+3, X0+s*15+12, s)
def stack(m, xa, xb, s):
    t = .08; yo = YP
    for j in range(4):                                             # side walls and dividers, raw at the outside
        x = xa+j*B; end = j in (0, 3); th = .1 if end else .06; y1 = yo if end else yo-.08; bot = 0 if end else F0
        if LOD == 3 and not end: continue
        for k in range(-1 if end else 0, FLOORS):
            z0 = F0+k*FH if k >= 0 else 0; z1 = F0+(k+1)*FH; c0, c1 = tone(("st", s, j, k), z0), tone(("st", s, j, k), z1); rg = pick("raw", 6, s, j, k) if end else "conc"; f = (z1-z0)/FH
            m.quad([(x-th, y1, z0), (x-th, YB, z0), (x-th, YB, z1), (x-th, y1, z1)][::1], rg, (0, 0, .5, f), (c0, c0*.85, c1*.85, c1)); m.quad([(x+th, YB, z0), (x+th, y1, z0), (x+th, y1, z1), (x+th, YB, z1)], rg, (.5, 0, 1, f), (c0*.85, c0, c1, c1*.85))
            m.quad([(x+th, y1, z0), (x-th, y1, z0), (x-th, y1, z1), (x+th, y1, z1)], rg, (0, 0, .07, f), (c0, c0, c1, c1))
    for k in range(FLOORS+1):
        z = F0+k*FH
        m.quad([(xa, yo, z), (xb, yo, z), (xb, YB, z), (xa, YB, z)][::-1] if False else [(xa, YB, z), (xb, YB, z), (xb, yo, z), (xa, yo, z)], "conc" if k < FLOORS else "roof", col=(.6, .6, .85, .85)) if False else m.quad([(xb, yo, z), (xa, yo, z), (xa, YB, z), (xb, YB, z)], "conc" if k < FLOORS else "roof", col=(.85, .85, .6, .6))
        m.quad([(xa, yo, z-.18), (xb, yo, z-.18), (xb, YB, z-.18), (xa, YB, z-.18)], "conc", col=(.72, .72, .5, .5))
        for j in range(3 if LOD < 3 else 0): m.quad([(xb-j*B, yo+.01, z-.18), (xb-j*B-B, yo+.01, z-.18), (xb-j*B-B, yo+.01, z), (xb-j*B, yo+.01, z)], "slab")
    m.box((xa-.14, YB, TOP), (xb+.14, yo+.08, TOP+.1), "flash", faces="xXYZ")
    for k in range(FLOORS):
        for j in range(3): balcony(m, xa+j*B, F0+k*FH, (s, j, k))
def balcony(m, x, z, key):
    y = YP; e = .1; a, b = x+e, x+B-e; r = lambda *q: rnd("bal", *key, *q); glazed = r("g") < .36; reg = "front%d" % int(r("f")*4)
    z0, z1 = z+.03, z+1.06; k = .93+.07*r("t")
    m.quad([(b, y+.02, z0), (a, y+.02, z0), (a, y+.02, z1), (b, y+.02, z1)], reg, col=(k,)*4)
    if LOD < 2: m.quad([(a, y-.02, z0), (b, y-.02, z0), (b, y-.02, z1), (a, y-.02, z1)], "conc", col=(.7,)*4); m.box((a, y-.04, z1), (b, y+.05, z1+.04), "flash", faces="yYZ")
    if glazed:
        top = z+FH-.18
        if LOD < 2:
            m.quad([(b, y, z1+.04), (a, y, z1+.04), (a, y, top), (b, y, top)], "wht", glass=True); m.box((a, y-.03, top-.05), (b, y+.03, top), "steel", faces="yY")
            for q in (range(5) if LOD == 0 else (0, 2, 4)): xx = a+(b-a)*q/4; m.box((xx-.018, y-.025, z1+.04), (xx+.018, y+.025, top), "steel", faces="xXyY" if LOD == 0 else "Y")
        else: m.quad([(b, y, z1), (a, y, z1), (a, y, top), (b, y, top)], "win0", (.05, .1, .6, .9), (1.,)*4)
        if r("c") < .4 and LOD < 2: w = .5+.9*r("cw"); s = r("cs") < .5; p, q = (a, a+w) if s else (b-w, b); m.quad([(q, y-.09, z+1.0), (p, y-.09, z+1.0), (p, y-.09, top), (q, y-.09, top)], "curtain", (0, 0, w/1.6, 1), (.9, .9, .8, .8))
    elif LOD < 2: m.bar((a, y, z1+.13), (b, y, z1+.13), .045, "steel"); [m.bar((a+(b-a)*q, y, z1), (a+(b-a)*q, y, z1+.13), .03, "steel") for q in ((.04, .5, .96) if LOD == 0 else ())]
    if LOD == 0:
        if r("lamp") < .5: m.box((x+1.4, YB, z+2.3), (x+1.6, YB+.1, z+2.45), "wht")
        kind = r("life")
        if kind < .20: chairs(m, x+.8, z, r)
        elif kind < .34: bike(m, (x+.7, YB+.95, z), 0, ("red", "teal", "black", "blue")[int(r("bc")*4)])
        elif kind < .48:                                             # drying rack
            for q in range(6): m.bar((x+.7+q*.18, y-.95, z+.95), (x+.7+q*.18, y-.25, z+.95), .015, "steel", 3)
            for q in range(3): c = ("wht", "blue", "petal", "cream", "teal")[int(r("cl", q)*5)]; xx = x+.7+q*.42; m.quad([(xx, y-.3, z+.45), (xx+.3, y-.3, z+.45), (xx+.3, y-.3, z+.95), (xx, y-.3, z+.95)], c); m.quad([(xx+.3, y-.31, z+.45), (xx, y-.31, z+.45), (xx, y-.31, z+.95), (xx+.3, y-.31, z+.95)], c)
        elif kind < .56: m.box((x+.3, YB+.05, z), (x+1.0, YB+.55, z+1.7), "cream"); m.box((x+1.05, YB+.1, z), (x+1.5, YB+.5, z+.5), "rail")
        if not glazed:
            q = r("rail")
            if q < .20:                                              # flower boxes
                for p in (.35, 1.45): m.box((x+p, y+.05, z1-.2), (x+p+.95, y+.24, z1+.02), "wht" if r("fb") < .5 else "rail"); flowers(m, x+p, y+.14, z1+.02, .95, key+(p,))
            elif q < .29: w = .8; p = x+.5+r("rx")*1.1; m.quad([(p+w, y+.035, z+.12), (p, y+.035, z+.12), (p, y+.06, z1+.16), (p+w, y+.06, z1+.16)], "pattern"); m.quad([(p, y-.05, z+.55), (p+w, y-.05, z+.55), (p+w, y-.03, z1+.16), (p, y-.03, z1+.16)], "pattern", (0, .5, 1, 1)); m.quad([(p+w, y+.06, z1+.165), (p, y+.06, z1+.165), (p, y-.03, z1+.165), (p+w, y-.03, z1+.165)], "pattern", (0, .9, 1, 1))
            elif q < .36: dish(m, (x+.45+2*r("dx"), y+.12, z1+.25))
            elif q < .42: m.quad([(b, y+.03, z1+.05), (a, y+.03, z1+.05), (a, y+.03, z1+.75), (b, y+.03, z1+.75)], "wicker") if False else None
def flowers(m, x, y, z, w, key):
    """Two leaning rows and a cap: reads as a full box of plants for ten triangles."""
    g = ("bloomr", "bloomy", "leaf")[int(rnd("fc", *key)*3)]; n = 4; H = [.10+.13*rnd("fh", *key, q) for q in range(n+1)]
    for q in range(n):
        a, b = x+w*q/n, x+w*(q+1)/n; ya, yb = (.16+.05*rnd("fy", *key, q+e) for e in (0, 1)); t = V((0, 0, 0)); u = (q % 2*.5, 0, q % 2*.5+.5, 1)
        m.quad([(b, y+yb*.75, z-.05), (a, y+ya*.75, z-.05), (a, y+.05, z+H[q]), (b, y+.05, z+H[q+1])], g, u, (.7, .7, 1, 1)); m.quad([(a, y-ya*.75, z-.02), (b, y-yb*.75, z-.02), (b, y-.05, z+H[q+1]), (a, y-.05, z+H[q])], g, u, (.7, .7, 1, 1)); m.quad([(b, y+.05, z+H[q+1]), (a, y+.05, z+H[q]), (a, y-.05, z+H[q]), (b, y-.05, z+H[q+1])], g, u)
def chairs(m, x, z, r):
    c = "wicker" if r("ch") < .6 else "wht"; y = YB+.85
    for q in (0, 1.25):
        m.box((x+q-.24, y-.24, z+.38), (x+q+.24, y+.24, z+.45), c); bx = x+q+(-.24 if q == 0 else .2); m.box((bx, y-.24, z+.45), (bx+.04, y+.24, z+.95), c)
        for p in (-.2, .2): m.box((x+q+p-.02, y-.22, z), (x+q+p+.02, y+.22, z+.38), c, faces="xX")
    m.bar((x+.62, y, z), (x+.62, y, z+.62), .06, "dark"); m.bar((x+.62, y, z+.62), (x+.62, y, z+.66), .55, c, 8)
    if r("par") < .5: m.box((x+.55, y-.06, z+.66), (x+.69, y+.06, z+.8), "red"); 
def dish(m, at, r=.36, yaw=.5):
    T = Matrix.Translation(at) @ Matrix.Rotation(yaw, 4, "Z") @ Matrix.Rotation(-1.15, 4, "X"); ring = [T@V((r*math.cos(i*math.pi/5), r*math.sin(i*math.pi/5), .0)) for i in range(10)]; c = T@V((0, 0, -.09))
    for i in range(0, 10, 2): p = [c, ring[i], ring[(i+1) % 10], ring[(i+2) % 10]]; m.quad(p, "wht"); m.quad(p[::-1], "wht", col=(.7,)*4)
    m.bar(T@V((0, r, 0)), T@V((0, .05, .4)), .02, "steel", 3); m.box((-.04, 0, .36), (.04, .1, .46), "dark", T)

# ---------------------------------------------------------------- gables and roof
def gables(m):
    d = YB-YF; n = 4; w = d/n
    for sx, u, y0 in ((X0, (0, -1, 0), YB), (X0+BAYS*B, (0, 1, 0), YF)):
        for j in range(n):
            o = (sx, y0+u[1]*j*w, 0); wall(m, o, u, w, 0, F0, [], pick("plinth", 4, "g", sx, j), ("gp", sx, j), w, F0)
            for k in range(FLOORS):
                z = F0+k*FH; h = (w/2-.5, w/2+.5, z+1.5, z+2.05) if j == (1 if u[1] > 0 else 2) else None
                wall(m, o, u, w, z, z+FH, [h] if h else [], pick("raw", 6, "g", sx, j, k), ("g", sx, j, k), w, FH)
                if h:
                    if LOD < 2: reveal(m, o, u, h, .16, "conc")
                    pane(m, o, u, h, .16 if LOD < 2 else -.03, "smallwin")
def roof(m):
    x0, x1, z, zp = X0, X0+BAYS*B, TOP+.05, TOP+.5; t = .3
    if LOD < 3:
        nx, ny = 9, 2
        for i in range(nx):
            for j in range(ny): a, b, c, d = x0+(x1-x0)*i/nx, x0+(x1-x0)*(i+1)/nx, YF+(YB-YF)*j/ny, YF+(YB-YF)*(j+1)/ny; fl = (i+j) % 2; m.quad([(a, c, z), (b, c, z), (b, d, z), (a, d, z)], "roof", (1, 1, 0, 0) if fl else (0, 0, 1, 1), (.93+.07*rnd("rf", i, j),)*4)
    else: m.quad([(x0, YF, z), (x1, YF, z), (x1, YB, z), (x0, YB, z)], "roof")
    for a, b, f in (((x0-.05, YF-.05), (x1+.05, YF+t), "yYZ"), ((x0-.05, YB-t), (x1+.05, YB+.05), "yYZ"), ((x0-.05, YF+t), (x0+t, YB-t), "xXZ"), ((x1-t, YF+t), (x1+.05, YB-t), "xXZ")):
        m.box((*a, TOP-.02), (*b, zp-.14), "conc", faces=f.replace("Z", ""), col=.86); m.box((a[0]-.03, a[1]-.03, zp-.14), (b[0]+.03, b[1]+.03, zp), "flash", faces=f+("xX" if "y" in f else ""))
    for s, i in enumerate(STAIR):                                       # lift rooms in dark sheet
        cx = X0+(i+.5)*B; a, b = (cx-2.3, -2.6, z), (cx+2.3, 1.8, z+2.5)
        m.box(a, b, "dsheet", faces="xXyY"); m.box((a[0]-.12, a[1]-.12, b[2]), (b[0]+.12, b[1]+.12, b[2]+.14), "flash", faces="xXyYz"); m.quad([(a[0], a[1], b[2]+.14), (b[0], a[1], b[2]+.14), (b[0], b[1], b[2]+.14), (a[0], b[1], b[2]+.14)], "roof", (0, 0, .9, .9))
        if LOD > 1: continue
        m.quad([(b[0]+.02, -1.2, z), (b[0]+.02, -.3, z), (b[0]+.02, -.3, z+2.0), (b[0]+.02, -1.2, z+2.0)], "steel", col=(.8,)*4); m.box((cx-1.2, b[1], z+1.2), (cx+.2, b[1]+.08, z+1.9), "black", faces="xXYZz")
        if LOD == 0:
            for q in range(5): m.box((cx-1.2, b[1]+.08, z+1.24+q*.13), (cx+.2, b[1]+.13, z+1.29+q*.13), "steel", faces="YZz")
            for q in range(8): m.bar((a[0]-.12, .9, z+.2+q*.32), (a[0]-.12, 1.35, z+.2+q*.32), .03, "steel", 3)
            for q in (.9, 1.35): m.bar((a[0]-.12, q, z), (a[0]-.12, q, z+3.3), .04, "steel", 3)
        if s == 1:                                                     # phone masts
            for q, an in enumerate((.4, 2.5, 4.6)):
                px, py = cx+1.7*math.cos(an), -.4+1.5*math.sin(an); m.bar((px, py, b[2]), (px, py, b[2]+2.6), .09, "steel", 6 if LOD == 0 else 4); G = Matrix.Translation((px, py, b[2]+1.2)) @ Matrix.Rotation(an, 4, "Z"); m.box((.08, -.16, 0), (.22, .16, 1.5), "wht", G); m.box((-.2, -.12, -.5), (-.05, .12, -.1), "wht", G)
        elif s == 0: mast(m, (cx+1.6, .9, b[2]))
        else:
            for q in (-1, 1): m.bar((cx+q, -.4, b[2]), (cx+q, -.4, b[2]+.55), .55, "flash", 8); m.bar((cx+q, -.4, b[2]+.55), (cx+q, -.4, b[2]+.68), .8, "flash", 8)
    if LOD > 2: return
    for j, x in enumerate((-19.4, -10.6, -7, -4.2, 4.4, 7.4, 11, 19.6)):      # exhaust fans on kerbs
        y = (-1.9, 1.6, -2.6, 2.4)[j % 4]; k = 1+.35*(j % 3 == 1); m.box((x-.55*k, y-.55*k, z), (x+.55*k, y+.55*k, z+.38), "flash" if j % 3 else "wht")
        if LOD < 2: S = 8 if LOD == 0 else 6; m.bar((x, y, z+.38), (x, y, z+.72), .62*k, "wht" if j % 2 else "steel", S); m.bar((x, y, z+.72), (x, y, z+.88), .95*k, "wht" if j % 2 else "steel", S)
    if LOD > 1: return
    for j in range(18):                                                  # soil vents
        x = -20.8+j*2.45; y = 3.6 if j % 2 else -4.3+.8*(j % 3); m.bar((x, y, z), (x, y, z+.55), .13, "black", 6 if LOD == 0 else 4)
        if LOD == 0: m.bar((x, y, z+.55), (x, y, z+.68), .24, "black", 6)
    for a, b in ((-18.5, -13), (-13, -3), (2.4, 13), (13, 18.8)): m.box((a, -.05, z+.12), (b, .25, z+.2), "steel", faces="xXyYZ")     # cable tray
    for a, b in ((-12.7, -2.4), (2.4, 12.6)): m.box((a, 2.95, z+.04), (b, 3.55, z+.09), "wood", faces="xXyYZ", col=.55)                  # duckboards
    m.box((9.3, -4.4, z), (10.3, -3.4, z+.4), "wht"); m.box((-2.0, 3.0, z), (-.2, 4.2, z+.95), "flash"); m.box((.4, 3.1, z), (1.7, 4.1, z+.75), "wht")
    if LOD == 0:
        for q in range(4): m.box((-1.9, 4.2, z+.15+q*.18), (-.3, 4.24, z+.22+q*.18), "dark", faces="YZz")
        dish(m, (-15.6, -4.4, z+1.0), .6, .3); m.bar((-15.6, -4.3, z), (-15.6, -4.3, z+1.0), .07, "steel")
def mast(m, p):
    x, y, z = p; m.bar(p, (x, y, z+4.2), .08, "steel", 4)
    for h, L, n in ((3.9, 1.7, 7), (3.2, 1.2, 4)):
        m.bar((x-L*.4, y, z+h), (x+L*.6, y, z+h), .035, "steel", 3)
        for q in range(n): xx = x-L*.4+L*q/(n-1); e = .38-.03*q; m.bar((xx, y-e, z+h), (xx, y+e, z+h), .02, "steel", 3)
    if LOD == 0:
        for an in (0, 2.1, 4.2): m.bar((x, y, z+2.4), (x+1.0*math.cos(an)*.8, y+1.0*math.sin(an)*.8, z), .015, "dark", 3)

# ---------------------------------------------------------------- material, export
def material(scheme):
    m = bpy.data.materials.new(NAME+"_vcol"); m.use_backface_culling = True; m.use_nodes = True; n, l = m.node_tree.nodes, m.node_tree.links; b = n["Principled BSDF"]
    def img(p, data=True):
        t = n.new("ShaderNodeTexImage"); t.image = bpy.data.images.load(TEX+p); t.image.colorspace_settings.name = "Non-Color" if data else "sRGB"; return t
    a = img("lamelli_8_albedo_%s.png" % scheme, False); vc = n.new("ShaderNodeVertexColor"); vc.layer_name = "Col"; mx = n.new("ShaderNodeMix"); mx.data_type = "RGBA"; mx.blend_type = "MULTIPLY"; mx.inputs[0].default_value = 1
    l.new(a.outputs[0], mx.inputs[6]); l.new(vc.outputs[0], mx.inputs[7]); l.new(mx.outputs[2], b.inputs["Base Color"])
    o = img("lamelli_8_orm.png"); sp = n.new("ShaderNodeSeparateColor"); l.new(o.outputs[0], sp.inputs[0]); l.new(sp.outputs[1], b.inputs["Roughness"]); l.new(sp.outputs[2], b.inputs["Metallic"])
    nm = n.new("ShaderNodeNormalMap"); l.new(img("lamelli_8_normal.png").outputs[0], nm.inputs["Color"]); l.new(nm.outputs[0], b.inputs["Normal"])
    l.new(img("lamelli_8_emission.png", False).outputs[0], b.inputs["Emission Color"]); b.inputs["Emission Strength"].default_value = 1
    g = bpy.data.materials.new(NAME+"_glass"); g.use_nodes = True; q = g.node_tree.nodes["Principled BSDF"]; q.inputs["Base Color"].default_value = (.30, .37, .40, 1); q.inputs["Roughness"].default_value = .05; q.inputs["Alpha"].default_value = .26; g.surface_render_method = "BLENDED"
    return m, g
def parts(m): street(m); yard(m); stacks(m); gables(m); roof(m)
def make(lod, mats):
    global LOD; LOD = lod; m = M(); parts(m)
    me = bpy.data.meshes.new(NAME+"_lod%d" % lod); me.from_pydata(m.v, [], m.f)
    for q in mats: me.materials.append(q)
    me.polygons.foreach_set("material_index", m.mi); uv = me.uv_layers.new(name="UVMap"); col = me.color_attributes.new("Col", "FLOAT_COLOR", "CORNER"); me.color_attributes.active_color = col; me.color_attributes.render_color_index = 0
    uv.data.foreach_set("uv", [c for f in m.f for i in f for c in m.uv[i]]); col.data.foreach_set("color", [c for f in m.f for i in f for c in m.c[i]]); me.update()
    o = bpy.data.objects.new(me.name, me); bpy.context.scene.collection.objects.link(o); print("LOD", lod, "tris", 2*len(m.f), "glass", 2*sum(m.mi)); return o
def run(here):
    arg = sys.argv[sys.argv.index("--")+1:] if "--" in sys.argv else []; sch = arg[0] if arg else "grass_green"
    bpy.ops.wm.read_factory_settings(use_empty=True); mats = material(sch); os.makedirs(here+"/export", exist_ok=True)
    for q in range(4 if len(arg) < 2 else int(arg[1])):
        o = make(q, mats); bpy.ops.object.select_all(action="DESELECT"); o.select_set(True); bpy.context.view_layer.objects.active = o
        bpy.ops.export_scene.gltf(filepath=here+"/export/%s_lod%d%s.glb" % (NAME, q, "" if len(arg) < 2 else "_"+sch), use_selection=True, export_yup=True, export_vertex_color="ACTIVE", export_animations=False)
if __name__ == "__main__": run(HERE)
