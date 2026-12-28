# SPDX-License-Identifier: GPL-3.0-or-later
"""Kuntosali: a small gym in a brick box, the equipment standing behind real glass. Metres, Z up, street on -Y, lot 30 x 30.
blender -b --factory-startup -P build.py ; writes export/kuntosali_lod0..3.glb"""
import bpy, json, math, os, random, sys
from mathutils import Vector as V, Matrix
HERE = os.path.dirname(os.path.abspath(__file__)); TEX = HERE+"/tex/"; REG = json.load(open(TEX+"regions.json")); N = 2048.; NAME = "kuntosali"; LOD = 0
UP = V((0, 0, 1)); X0, X1, Y0, Y1 = -13.5, 1.5, -5., 7.; FL, WT, ZB, ZT = .06, 4.1, 4.1, 5.3; T = .22       # floor, wall top, band
FRONT = (.6, 9.9, .45, 3.7); SIDE = (.6, 5.4, .45, 3.7); DOOR = (10.85, 14.35, FL, 3.01); LOBBY = (.8, 3.4, .45, 3.7)
FONT = os.path.join(HERE, "../../../../godot/assets/ui/fonts/OpenSans_SemiCondensed-Bold.ttf")
rnd = lambda *k: random.Random(repr(k)).random()
R = lambda a, ax: Matrix.Rotation(math.radians(a), 4, ax)
Tr = lambda *p: Matrix.Translation(p)

class M:
    def __init__(s): s.v, s.f, s.uv, s.c, s.mi, s.X = [], [], [], [], [], Matrix()
    def poly(s, pts, reg, uv, col, glass=False):
        x, y, w, h = REG[reg]; i = len(s.v); s.v += [tuple(s.X @ V(p)) for p in pts]; s.f.append(tuple(range(i, i+len(pts))))
        s.uv += [((x+.5+a*(w-1))/N, 1-(y+.5+(1-b)*(h-1))/N) for a, b in uv]; s.c += [(k, k, k*.985, 1) for k in col]; s.mi.append(1 if glass else 0)
    def quad(s, pts, reg, uv=(0, 0, 1, 1), col=(1, 1, 1, 1), glass=False):
        u0, v0, u1, v1 = uv; s.poly(pts, reg, [(u0, v0), (u1, v0), (u1, v1), (u0, v1)], col, glass)
    def box(s, a, b, reg, M4=None, col=1., faces="xXyYzZ", uv=(0, 0, 1, 1)):
        (x0, y0, z0), (x1, y1, z1) = a, b; p = [V(q) for q in ((x0,y0,z0),(x1,y0,z0),(x1,y1,z0),(x0,y1,z0),(x0,y0,z1),(x1,y0,z1),(x1,y1,z1),(x0,y1,z1))]
        if M4: p = [M4 @ q for q in p]
        for k, q in dict(y=(0,1,5,4), X=(1,2,6,5), Y=(2,3,7,6), x=(3,0,4,7), Z=(4,5,6,7), z=(3,2,1,0)).items():
            if k in faces: s.quad([p[i] for i in q], reg, uv, (col*(.72 if k == "z" else 1 if k == "Z" else .9),)*4)
    def bar(s, a, b, w, reg, n=None, col=1., lids=False):
        n = n or (6 if LOD == 0 else 3); a, b = V(a), V(b); d = b-a; q = Tr(*a) @ d.to_track_quat("Z", "Y").to_matrix().to_4x4()
        r = [(w*.5*math.cos(2*math.pi*(i+.5)/n), w*.5*math.sin(2*math.pi*(i+.5)/n)) for i in range(n)]; L = d.length
        for i in range(n): p, t = r[i], r[(i+1) % n]; s.quad([q@V((*p, 0)), q@V((*t, 0)), q@V((*t, L)), q@V((*p, L))], reg, col=(col,)*4)
        if lids: s.poly([q@V((*p, L)) for p in r], reg, [(.5, .5)]*n, (col,)*n); s.poly([q@V((*p, 0)) for p in r[::-1]], reg, [(.5, .5)]*n, (col*.9,)*n)
    def path(s, pts, w, reg, n=None):
        for a, b in zip(pts, pts[1:]): s.bar(a, b, w, reg, n)

def wall(m, o, u, w, z0, z1, holes, reg, uw, uh, shade=lambda z: 1., v0=0.):
    """A wall seen from its outer side (u x Z), cut into panels of uw x uh, with openings (a, b, c, d)."""
    o, u = V(o), V(u); P = lambda a, z: V((o.x+u.x*a, o.y+u.y*a, z))
    us = sorted({0, w, *[q for h in holes for q in h[:2]], *[uw*i for i in range(1, int(w/uw)+1) if uw*i < w-1e-3]}); zs = sorted({z0, z1, *[q for h in holes for q in h[2:4]], *[v0+uh*i for i in range(1, 9) if z0 < v0+uh*i < z1-1e-3]})
    for a, b in zip(us, us[1:]):
        k = int((a+b)/2/uw); r = reg % (k % 2) if "%" in reg else reg
        for c, d in zip(zs, zs[1:]):
            if any(h[0]-1e-6 <= a and b <= h[1]+1e-6 and h[2]-1e-6 <= c and d <= h[3]+1e-6 for h in holes): continue
            j = int(((c+d)/2-v0)/uh); m.quad([P(a,c), P(b,c), P(b,d), P(a,d)], r, (a/uw-k, (c-v0)/uh-j, b/uw-k, (d-v0)/uh-j), (shade(c), shade(c), shade(d), shade(d)))
def reveal(m, o, u, h, depth, reg="frame"):
    o, u = V(o), V(u); n = u.cross(UP); a, b, c, d = h; P = lambda x, z, e=0: V((o.x+u.x*x-n.x*e, o.y+u.y*x-n.y*e, z))
    for q, k in (((a,c,0),(a,c,1),(a,d,1),(a,d,0)), .8), (((b,c,1),(b,c,0),(b,d,0),(b,d,1)), .8), (((a,d,1),(b,d,1),(b,d,0),(a,d,0)), .55), (((a,c,0),(b,c,0),(b,c,1),(a,c,1)), 1): m.quad([P(x, z, e*depth) for x, z, e in q], reg, col=(k,)*4)
def flat(m, o, u, h, depth, reg, glass=False):
    o, u = V(o), V(u); n = u.cross(UP); a, b, c, d = h; m.quad([(o.x+u.x*x-n.x*depth, o.y+u.y*x-n.y*depth, z) for x, z in ((a,c),(b,c),(b,d),(a,d))], reg, glass=glass)
def glazing(m, o, u, h, splits, reg, cross=None):
    """Frame and clear panes; far off, one painted pane."""
    if LOD > 1: flat(m, o, u, h, -.02, reg); return
    a, b, c, d = h; o3, u3 = V(o), V(u); n = u3.cross(UP); reveal(m, o, u, h, T)
    def fr(p, q, z0, z1, w=.03):
        A = o3+u3*p-n*.10; G = Matrix((( u3.x, -n.x, 0, A.x), (u3.y, -n.y, 0, A.y), (0, 0, 1, 0), (0, 0, 0, 1))); m.box((0, -w, z0), (q-p, w, z1), "frame", G)
    fr(a, b, c, c+.07); fr(a, b, d-.07, d); xs = [a+.035]+[a+s for s in splits]+[b-.035]
    for x in xs: fr(x-.035, x+.035, c+.07, d-.07)
    if cross: fr(a+.07, b-.07, cross-.035, cross+.035, .028)
    flat(m, o, u, (a+.07, b-.07, c+.07, d-.07), .10, "frame", True)

# ---------------------------------------------------------------- shell
F, E, W, B = ((X0, Y0, 0), (1, 0, 0), X1-X0), ((X1, Y0, 0), (0, 1, 0), Y1-Y0), ((X0, Y1, 0), (0, -1, 0), Y1-Y0), ((X1, Y1, 0), (-1, 0, 0), X1-X0)
WSIDE = (Y1-Y0-SIDE[1], Y1-Y0-SIDE[0], SIDE[2], SIDE[3]); HIGH = [(q, q+1.2, 2.6, 3.2) for q in (5.0, 7.2, 9.4)]; REAR = (2.2, 3.2, FL, 2.16)
def shell(m):
    sh = lambda z: 1-.14*max(0, 1-z/.9)-.10*max(0, (z-3.4)/.7); far = LOD > 1
    for (o, u, w), holes in ((F, [FRONT, (10.4, 15, 0, WT)]), (E, [LOBBY]+HIGH), (W, [WSIDE]), (B, [REAR])):
        wall(m, o, u, w, 0, WT, [h for h in holes if not far or h[2] == 0], "brick%d", 3.0, 4.2, sh)
    glazing(m, F[0], F[1], FRONT, [1.86*i for i in range(1, 5)], "front"); glazing(m, W[0], W[1], WSIDE, [1.6, 3.2], "side"); glazing(m, E[0], E[1], LOBBY, [1.3], "lobby")
    for h in HIGH:
        if LOD < 3: LOD < 2 and reveal(m, E[0], E[1], h, .12); flat(m, E[0], E[1], h, .12 if LOD < 2 else -.02, "small")
    if LOD < 2: reveal(m, B[0], B[1], REAR, .1)
    if LOD < 3: flat(m, B[0], B[1], REAR, .1 if LOD < 2 else -.02, "sdoor")
    # larch front of the entrance and its doors
    o = (X0+10.4, Y0, 0); dh = (DOOR[0]-10.4, DOOR[1]-10.4, DOOR[2], DOOR[3]); wall(m, o, (1, 0, 0), 4.6, 0, WT, [] if far else [dh], "wood", 3, 4.1)
    a, b, c, d = DOOR; glazing(m, F[0], F[1], DOOR, [.70, 1.75, 2.80], "doors", 2.42)
    if LOD < 2:
        for x in (X0+a+1.75-.12, X0+a+1.75+.12): m.bar((x, Y0-.0, .75), (x, Y0-.0, 1.85), .035, "steel")
        m.box((X0+a-.2, Y0-1.15, 3.12), (X0+b+.2, Y0, 3.26), "frame"); m.box((X0+a-.1, Y0-1.05, 3.105), (X0+b+.1, Y0-.1, 3.12), "wood", faces="z")
        for x in (X0+a+.6, X0+b-.6): m.box((x-.12, Y0-.7, 3.09), (x+.12, Y0-.46, 3.105), "lamp", faces="z")
        m.box((X0+a+.6, Y0-.95, .055), (X0+b-.6, Y0-.15, .075), "iblack", faces="xXyZ")
        for x in (X0+FRONT[0], ): m.box((x-.05, Y0-.09, FRONT[2]-.05), (X0+FRONT[1]+.05, Y0, FRONT[2]), "flash")
        m.box((X0-.09, Y0+SIDE[0]-.05, SIDE[2]-.05), (X0, Y0+SIDE[1]+.05, SIDE[2]), "flash")
        for x, y, dx, dy in ((X0-.06, Y1-.35, 0, 0), (X1+.06, Y1-.35, 0, 0)): m.bar((x, y, .12), (x, y, ZB), .10, "dark", 8 if LOD == 0 else 4)
        m.box((X1, .2, 2.2), (X1+.10, .42, 2.42), "lamp"); m.box((X1-13.2, Y1, 2.3), (X1-12.98, Y1+.1, 2.52), "lamp")
        m.box((X1-1.55, Y1, 1.2), (X1-.95, Y1+.05, 1.9), "flash"); m.box((X1-6.2, Y1, 2.5), (X1-5., Y1+.04, 3.3), "grille")
    # band, roof
    e = .12 if LOD < 3 else 0; bx0, bx1, by0, by1 = X0-e, X1+e, Y0-e, Y1+e
    for o, u, w in (((bx0, by0, 0), (1, 0, 0), bx1-bx0), ((bx1, by0, 0), (0, 1, 0), by1-by0), ((bx1, by1, 0), (-1, 0, 0), bx1-bx0), ((bx0, by1, 0), (0, -1, 0), by1-by0)):
        wall(m, o, u, w, ZB, ZT, [], "band", 4, 1.2, v0=ZB)
        if LOD < 3: q = V(o)+V(u)*w; n = V(u).cross(UP); m.quad([(o[0], o[1], ZB), (o[0]-n.x*e, o[1]-n.y*e, ZB), (q.x-n.x*e, q.y-n.y*e, ZB), (q.x, q.y, ZB)], "frame", col=(.6,)*4)
        if LOD < 3: q = V(o)+V(u)*w; p = .3; i = V(u)*p; m.quad([(o[0], o[1], ZT), (q.x, q.y, ZT), V((q.x, q.y, ZT))-i-n*p, V((o[0], o[1], ZT))+i-n*p], "flash"); a_, b_ = V((o[0], o[1], 0))+i-n*p, V((q.x, q.y, 0))-i-n*p; m.quad([(b_.x, b_.y, ZT-.45), (a_.x, a_.y, ZT-.45), (a_.x, a_.y, ZT), (b_.x, b_.y, ZT)], "flash", col=(.7,)*4)
    p, z = .3 if LOD < 3 else 0, ZT-.45 if LOD < 3 else ZT; xs = [bx0+p+(bx1-bx0-2*p)*i/4 for i in range(5)]; ys = [by0+p+(by1-by0-2*p)*i/3 for i in range(4)]
    for i in range(4):
        for j in range(3): m.quad([(xs[i], ys[j], z), (xs[i+1], ys[j], z), (xs[i+1], ys[j+1], z), (xs[i], ys[j+1], z)], "roof", ((0, 0, 1, 1), (1, 0, 0, 1), (0, 1, 1, 0), (1, 1, 0, 0))[(i+2*j) % 4])
    if LOD > 2: return
    m.box((-9.2, 1.2, z), (-6.4, 3.0, z+1.25), "wht"); m.box((-6.4, 1.6, z+.25), (-3.6, 2.4, z+.95), "flash"); m.box((-3.6, 1.5, z), (-2.8, 2.5, z+1.0), "flash")      # the big air handler and its duct
    for x in (-.9, .5):
        m.box((x-.45, 4.2, z+.12), (x+.45, 4.6, z+.85), "wht")
        if LOD == 0: m.bar((x-.1, 4.19, z+.49), (x-.1, 4.17, z+.49), .56, "dark", 12, lids=True)
    if LOD < 2:
        for i in range(2): m.box((-9.21+0*i, 1.35+i*.8, z+.25), (-9.2, 2.05+i*.8, z+1.05), "grille", faces="x"); m.box((-8.9+i*1.3, 1.19, z+.25), (-7.8+i*1.3, 1.2, z+1.05), "grille", faces="y")
        for x, y in ((-12, 4.8), (-10.6, -2.6), (-4.4, 5.2), (-1.4, -2.2)): m.bar((x, y, z), (x, y, z+.55), .16, "dark", 6); m.bar((x, y, z+.5), (x, y, z+.62), .3, "dark", 6, lids=True)
        for x in (-11.2, -4.6): m.box((x-.7, -1.4, z), (x+.7, 0., z+.3), "flash"); m.quad([(x-.62, -1.32, z+.3), (x+.62, -1.32, z+.3), (x+.62, -.08, z+.3), (x-.62, -.08, z+.3)], "wht")
def sign(m):
    y = Y0-.12
    if LOD < 3:
        for body, size, x, up in (("LEPOSYKE", 1.2, -8.45, .18), ("KUNTOSALI", .62, -.75, .38)):
            c = bpy.data.curves.new("t", "FONT"); c.body = body; c.font = bpy.data.fonts.load(FONT, check_existing=True); c.size = size; c.extrude = .035 if LOD < 2 else 0; c.resolution_u = 3 if LOD == 0 else 1; c.align_x = "CENTER"; c.space_character = 1.06
            o = bpy.data.objects.new("t", c); me = o.to_mesh(); G = Tr(x, y-.05, ZB+up) @ R(90, "X")
            for f in me.polygons: m.poly([G @ me.vertices[i].co for i in f.vertices], "letter" if f.normal.z > .5 or LOD > 1 else "frame", [(.5, .5)]*len(f.vertices), (1,)*len(f.vertices))
            o.to_mesh_clear()
        pulse = [(-6.05, 0), (-5.75, 0), (-5.62, .12), (-5.5, 0), (-5.38, 0), (-5.28, -.12), (-5.12, .44), (-4.94, -.30), (-4.8, 0), (-4.6, 0), (-4.45, .09), (-4.3, 0), (-2.25, 0)]      # one beat, then rest
        for (a, p), (b, q) in zip(pulse, pulse[1:]):
            d = V((b-a, 0, q-p)).normalized(); n = V((-d.z, 0, d.x))*.032; A, C_ = V((a, y-.06, ZB+.6+p))-d*.012, V((b, y-.06, ZB+.6+q))+d*.012; m.quad([A-n, C_-n, C_+n, A+n], "pulse")
    else: m.quad([(-10.3, y-.03, ZB+.34), (-6.6, y-.03, ZB+.34), (-6.6, y-.03, ZB+.86), (-10.3, y-.03, ZB+.86)], "letter", col=(.6,)*4)
    if LOD > 2: return
    for s in (-1, 1):                                                    # the barbell beside it
        for a, b, h in ((.36, .50, .37), (.53, .65, .26), (.68, .76, .15)): x = sorted((-11.95+s*a, -11.95+s*b)); m.box((x[0], y-.09, ZB+.6-h), (x[1], y-.02, ZB+.6+h), "letter")
    m.box((-11.95-.36, y-.08, ZB+.565), (-11.95+.36, y-.02, ZB+.635), "letter")

# ---------------------------------------------------------------- the hall
XP, YP, IT = -2.9, -.4, T                                                # partition and lobby back wall
CEIL = 3.95
def hall(m):
    if LOD > 1: return
    x0, x1, y0, y1 = X0+IT, X1-IT, Y0+IT, Y1-IT; sh = lambda z: .82+.18*min(1, z/1.2)
    nx, ny = 4, 3
    for i in range(nx):                                                  # floor of the hall, then the lobby
        for j in range(ny): a, b = x0+(XP-x0)*i/nx, x0+(XP-x0)*(i+1)/nx; c, d = y0+(y1-y0)*j/ny, y0+(y1-y0)*(j+1)/ny; k = lambda x, y: .72+.28*min(1, (y1-y)/2, (x-x0+1)/2); m.quad([(a, c, FL), (b, c, FL), (b, d, FL), (a, d, FL)], "rubber", (0, 0, (b-a)/4, (d-c)/4), (k(a,c), k(b,c), k(b,d), k(a,d)))
    m.quad([(XP, y0, FL), (x1, y0, FL), (x1, YP, FL), (XP, YP, FL)], "rubber", (0, 0, 1, 1)); m.quad([(-12.6, -.1, FL+.012), (-4.2, -.1, FL+.012), (-4.2, 1.5, FL+.012), (-12.6, 1.5, FL+.012)], "turf", (0, 0, 1, 1))
    for i in range(4):
        for j in range(3): a, b = x0+(x1-x0)*i/4, x0+(x1-x0)*(i+1)/4; c, d = y0+(y1-y0)*j/3, y0+(y1-y0)*(j+1)/3; m.quad([(a, d, CEIL), (b, d, CEIL), (b, c, CEIL), (a, c, CEIL)], "ceil")
    I = lambda h, w: (w-h[1], w-h[0], h[2], h[3]); D = y1-y0
    wall(m, (x0, y0, 0), (0, 1, 0), D, FL, CEIL, [(SIDE[0]-IT, SIDE[1]-IT, *SIDE[2:])], "inwall", 3, 3.9, sh); wall(m, (x0, y1, 0), (1, 0, 0), XP-x0, FL, CEIL, [], "inwall", 3, 3.9, sh)
    wall(m, (XP, y1, 0), (0, -1, 0), y1-YP, FL, CEIL, [(1.6, 2.6, FL, 2.16)], "inwall", 3, 3.9, sh); wall(m, (XP, YP, 0), (1, 0, 0), x1-XP, FL, CEIL, [], "inwall", 3, 3.9, sh); m.quad([(XP+.0, y1-1.6, FL), (XP, y1-2.6, FL), (XP, y1-2.6, 2.16), (XP, y1-1.6, 2.16)], "sdoor", col=(.9,)*4)
    blast(m, y1)
    wall(m, (x1, YP, 0), (0, -1, 0), YP-y0, FL, CEIL, [(YP-y0-(LOBBY[1]-IT), YP-y0-(LOBBY[0]-IT), *LOBBY[2:])], "inwall", 3, 3.9, sh)
    fw = X1-X0-2*IT; f = [(fw-(h[1]-IT), fw-(h[0]-IT), h[2], h[3]) for h in (FRONT, DOOR)]; wall(m, (x1, y0, 0), (-1, 0, 0), fw, FL, CEIL, f, "inwall", 3, 3.9, sh)
    for i in range(3): m.quad([(XP-.02, 3.35-i*1.3, .55), (XP-.02, 2.1-i*1.3, .55), (XP-.02, 2.1-i*1.3, 2.35), (XP-.02, 3.35-i*1.3, 2.35)], "mirror")
    for x in (-11.6, -8.3, -5.):
        for y in (-3.2, .4, 4.2): m.box((x-.75, y-.06, 3.72), (x+.75, y+.06, 3.80), "tube", faces="xXyYz")
    for x in (-1.9, .2): m.box((x-.6, -2.7, CEIL-.05), (x+.6, -2.5, CEIL-.01), "tube", faces="xXyYz")
    if LOD == 0: m.path([(-13.0, -4.2, 3.6), (-13.0, 6.4, 3.6)], .28, "isteel", 8); m.path([(-3.3, -4.2, 3.6), (-3.3, 6.4, 3.6)], .28, "isteel", 8)

def blast(m, y1):
    """The way down to the bedrock hall: a blast door with its wheel, ajar for nobody."""
    x, y = -4.35, y1-.02; m.box((x-.85, y-.08, FL), (x+.85, y, 2.42), "igrey", faces="xXyZ"); m.box((x-.72, y-.20, FL+.04), (x+.72, y-.08, 2.26), "idark", faces="xXZz"); m.quad([(x-.72, y-.20, FL+.04), (x+.72, y-.20, FL+.04), (x+.72, y-.20, 2.26), (x-.72, y-.20, 2.26)], "blast")
    m.quad([(x-1.0, y-.03, 2.62), (x+1.0, y-.03, 2.62), (x+1.0, y-.03, 3.06), (x-1.0, y-.03, 3.06)], "down"); n = 14 if LOD == 0 else 7; c = V((x, y-.32, 1.2)); q = [c+V((.24*math.cos(2*math.pi*i/n), 0, .24*math.sin(2*math.pi*i/n))) for i in range(n+1)]; m.path(q, .04, "isteel", 5 if LOD == 0 else 3); m.bar(c, c+V((0, .12, 0)), .07, "isteel")
    for i in range(3): m.bar(c, c+V((.24*math.cos(2*math.pi*i/3+.5), 0, .24*math.sin(2*math.pi*i/3+.5))), .03, "isteel")
    for z in (.5, 1.85): m.bar((x-.78, y-.18, z-.12), (x-.78, y-.18, z+.12), .09, "isteel")
def disc(m, c, ax, r, t, reg="iblack", hub="isteel"):
    """A weight plate on the x axis (ax 0) or lying flat (ax 2)."""
    c = V(c); d = V((1, 0, 0)) if ax == 0 else V((0, 0, 1)) if ax == 2 else V((0, 1, 0)); n = 14 if LOD == 0 else 7; m.bar(c-d*t/2, c+d*t/2, 2*r, reg, n, lids=True)
    if LOD == 0 and hub: m.bar(c-d*(t/2+.006), c+d*(t/2+.006), r*.42, hub, 8, lids=True)
def barbell(m, c, plates=((.225, .05, "iblack"),), L=2.1):
    x, y, z = c; m.bar((x-L/2, y, z), (x+L/2, y, z), .03, "isteel")
    for s in (-1, 1):
        q = .67
        for r, t, reg in plates: disc(m, (x+s*(q+t/2), y, z), 0, r, t, reg); q += t+.008
P = lambda *k: [dict(b=(.225, .05, "iblack"), r=(.225, .055, "ired"), u=(.225, .05, "iblue"), o=(.225, .04, "iochre"), s=(.16, .03, "iblack"))[q] for q in k]
def rack(m, x, y, load, h=1.35):
    """Power rack, open to the street side."""
    X = m.X; m.X = X @ Tr(x, y, FL)
    for sx in (-.58, .58):
        for sy in (-.6, .6): m.box((sx-.035, sy-.035, 0), (sx+.035, sy+.035, 2.3), "iochre")
        for z in (.05, 2.26): m.box((sx-.03, -.6, z-.035), (sx+.03, .6, z+.035), "iochre")
        m.box((sx-.025, -.6, .62), (sx+.025, .6, .67), "isteel")
        if LOD == 0:
            for q in range(4): m.bar((sx, .66, .5+q*.42), (sx+math.copysign(.24, sx), .66, .5+q*.42), .05, "isteel")
            for q, (r, t, g) in enumerate(P("b", "s", "o")): disc(m, (sx+math.copysign(.10, sx), .66, .5+q*.42), 0, r, .08, g)
    for z, yy in ((2.26, -.6), (2.26, .6), (.05, .6)): m.box((-.58, yy-.03, z-.035), (.58, yy+.03, z+.035), "iochre")
    m.bar((-.58, -.35, 2.26), (.58, -.35, 2.26), .034, "isteel"); m.box((-1.25, -1.3, 0), (1.25, .7, .03), "iblack", faces="xXyYZ"); barbell(m, (0, -.68, h), load); m.X = X
def bench(m, x, y, a=0, load=None):
    X = m.X; m.X = X @ Tr(x, y, FL) @ R(a, "Z"); m.box((-.14, -.75, .40), (.14, .5, .48), "ired" if load else "iblack"); m.box((-.03, -.6, .05), (.03, .4, .40), "idark")
    for q in (-.62, .42): m.box((-.28, q-.03, 0), (.28, q+.03, .06), "idark")
    if load:
        for s in (-.55, .55): m.box((s-.03, .42, 0), (s+.03, .48, 1.05), "idark"); m.box((s-.03, .1, 0), (s+.03, .7, .05), "idark")
        barbell(m, (0, .40, 1.03), load)
    m.X = X
def treadmill(m, x, y, a=0):
    X = m.X; m.X = X @ Tr(x, y, FL) @ R(a, "Z"); m.box((-.4, -.95, .04), (.4, .85, .18), "idark"); m.box((-.27, -.9, .18), (.27, .6, .19), "iblack", faces="Z"); m.box((-.36, .45, .18), (.36, .85, .30), "idark")
    for s in (-.37, .37): m.box((s-.035, .55, .18), (s+.035, .66, 1.18), "isteel", Matrix.Shear("XY", 4, (0, 0))); m.bar((s, .55, .95), (s, .02, .92), .05, "iblack")
    G = Tr(0, .58, 1.18) @ R(-28, "X"); m.box((-.42, -.04, 0), (.42, .05, .34), "idark", G); m.quad([G @ V(p) for p in ((-.22, -.045, .08), (.22, -.045, .08), (.22, -.045, .29), (-.22, -.045, .29))], "screen"); m.X = X
def cycle(m, x, y, a=0):
    X = m.X; m.X = X @ Tr(x, y, FL) @ R(a, "Z"); disc(m, (0, .42, .36), 0, .25, .05, "idark")
    for q in (-.5, .55): m.box((-.25, q-.04, 0), (.25, q+.04, .07), "idark")
    m.path([(0, -.5, .06), (0, .1, .28), (0, .55, .06)], .08, "iochre"); m.path([(0, -.02, .25), (0, -.22, .92)], .07, "idark"); m.path([(0, .12, .25), (0, .40, 1.05)], .07, "idark"); m.box((-.10, -.38, .92), (.10, -.08, 1.0), "iblack")
    m.path([(-.22, .52, 1.12), (-.22, .38, 1.08), (.22, .38, 1.08), (.22, .52, 1.12)], .035, "iblack"); m.box((-.1, .40, 1.10), (.1, .43, 1.24), "idark")
    for s in (-1, 1): m.bar((s*.05, 0, .30), (s*.12, .03+s*.14, .30+s*.08), .035, "isteel")
    m.X = X
def dumbbells(m, x, y, L=3.6):
    """Two tiers along the back wall, light to heavy."""
    X = m.X; m.X = X @ Tr(x, y, FL)
    for s in (0, L/2, L): m.box((s-.03, -.05, 0), (s+.03, .02, .98), "idark"); m.box((s-.03, -.5, 0), (s+.03, .02, .05), "idark")
    for t, z in enumerate((.45, .85)):
        m.box((0, -.42+.12*t, z-.03), (L, -.06+.06*t, z), "idark"); n = 11 if LOD == 0 else 6
        for i in range(n):
            r = .045+.06*(i/(n-1)*.6+.4*(1-t)); cx = .18+i*(L-.36)/(n-1)
            for yy in (-.36+.12*t, -.14+.08*t): m.bar((cx, yy-.05, z+r), (cx, yy+.05, z+r), 2*r, "iblack", 6, lids=True)
            if LOD == 0: m.bar((cx, -.31+.12*t, z+r), (cx, -.19+.08*t, z+r), .032, "isteel", 4)
    m.X = X
def cable(m, x, y, a=0):
    """Crossover: two weight towers and the beam between."""
    X = m.X; m.X = X @ Tr(x, y, FL) @ R(a, "Z")
    for s in (-1.35, 1.35):
        m.box((s-.24, -.16, 0), (s+.24, .16, .06), "idark"); m.box((s-.2, -.05, .06), (s-.14, .05, 2.25), "iochre"); m.box((s+.14, -.05, .06), (s+.2, .05, 2.25), "iochre")
        for q in range(12 if LOD == 0 else 1): z = .1+q*.062; m.box((s-.12, -.08, z), (s+.12, .08, z+(.052 if LOD == 0 else .74)), "iblack")
        m.bar((s, 0, .84), (s, 0, 2.2), .02, "isteel", 3); k = -math.copysign(.24, s); m.bar((s+k, 0, 2.1), (s+k*1.4, 0, 1.45), .012, "iblack", 3); m.bar((s+k*1.4-.05, -.02, 1.42), (s+k*1.4+.05, .02, 1.42), .035, "iblack", 4)
    m.box((-1.55, -.05, 2.25), (1.55, .05, 2.33), "iochre"); m.bar((-.5, -.12, 2.2), (.5, -.12, 2.2), .035, "isteel"); m.X = X
def pulldown(m, x, y, a=0):
    X = m.X; m.X = X @ Tr(x, y, FL) @ R(a, "Z"); m.box((-.3, .4, 0), (.3, .7, .06), "idark")
    for s in (-.2, .2): m.box((s-.03, .5, .06), (s+.03, .58, 2.2), "iochre")
    m.box((-.12, .46, .1), (.12, .62, .95), "iblack"); m.box((-.04, -.1, 2.14), (.04, .58, 2.22), "iochre"); m.box((-.18, -.25, .44), (.18, .12, .52), "ired"); m.box((-.04, -.1, 0), (.04, 0, .44), "idark"); m.box((-.05, -.1, .03), (.05, .5, .09), "idark"); m.bar((0, 0, 2.14), (0, -.04, 1.86), .012, "iblack", 3)
    m.path([(-.58, -.04, 1.78), (-.3, -.04, 1.86), (.3, -.04, 1.86), (.58, -.04, 1.78)], .032, "isteel"); m.X = X
def small(m):
    for i, (x, r) in enumerate(((-12.6, .10), (-12.2, .11), (-11.75, .12), (-11.25, .135))):      # kettlebells at the turf's end
        y, z = 1.95, FL+r*.9; reg = ("iochre", "iblue", "ired", "iblack")[i]; m.bar((x, y, FL), (x, y, FL+r*1.7), 2*r, reg, 8 if LOD == 0 else 5, lids=True)
        if LOD == 0: m.path([(x-.06, y, FL+r*1.6), (x-.055, y, FL+r*1.6+.1), (x+.055, y, FL+r*1.6+.1), (x+.06, y, FL+r*1.6)], .03, reg, 5)
    m.box((-12.75, 1.7, FL), (-11.0, 2.2, FL+.02), "iblack", faces="xXyYZ")
    m.bar((-4.2, .7, 1.05), (-4.2, .7, 2.15), .36, "ired", 12 if LOD == 0 else 6, lids=True); m.bar((-4.2, .7, 2.15), (-4.2, .7, CEIL), .025, "iblack", 3)      # punch bag
    for k, (x, y, r, reg) in enumerate(((-12.75, 6.2, .32, "iblue"), (-12.75, 5.5, .27, "igrey"))):      # exercise balls
        n, q = (12, 7) if LOD == 0 else (6, 4)
        for i in range(n):
            for j in range(q): S = lambda a, b: (x+r*math.sin(b*math.pi/q)*math.cos(2*math.pi*a/n), y+r*math.sin(b*math.pi/q)*math.sin(2*math.pi*a/n), FL+r-r*math.cos(b*math.pi/q)); f = [S(i, j), S(i+1, j), S(i+1, j+1), S(i, j+1)]; f = f[1:] if j == 0 else f[:3] if j == q-1 else f; f = f if j else [S(0, 0), S(i+1, 1), S(i, 1)][::1]; m.poly(f, reg, [(.5, .5)]*len(f), (.8+.2*j/q,)*len(f))
    # sled on the turf
    m.box((-6.1, .4, FL+.02), (-5.3, 1.0, FL+.10), "idark"); m.bar((-5.7, .7, FL+.1), (-5.7, .7, FL+.55), .05, "isteel")
    for q, g in enumerate(("iblack", "iblack", "ired")): disc(m, (-5.7, .7, FL+.13+q*.06), 2, .225, .05, g)
    for yy in (.45, .95): m.bar((-5.35, yy, FL+.1), (-5.25, yy, FL+1.0), .045, "iochre")
    m.box((-10.6, 6.25, FL), (-9.6, 6.75, FL+.6), "iwood"); m.box((-10.5, 6.3, FL+.6), (-9.8, 6.7, FL+1.05), "iwood")      # jump boxes
def lobby(m):
    m.box((-1.9, -1.35, FL), (.2, -.75, 1.08), "desk"); m.box((-2.0, -1.45, 1.08), (.3, -.7, 1.13), "idark"); m.box((-1.2, -1.05, 1.13), (-.8, -1.0, 1.42), "iblack"); m.box((-.4, -1.2, 1.13), (-.1, -.9, 1.28), "ired")
    m.quad([(-2.72, YP-.02, 1.3), (-1.84, YP-.02, 1.3), (-1.84, YP-.02, 2.53), (-2.72, YP-.02, 2.53)], "poster0")
    m.box((.35, -.8, FL), (1.2, YP, 2.0), "idark"); m.quad([(.42, -.81, .4), (1.13, -.81, .4), (1.13, -.81, 1.9), (.42, -.81, 1.9)], "mirror")
    if LOD == 0:
        for z in range(4):
            for q in range(6): m.bar((.5+q*.11, -.83, .5+z*.36), (.5+q*.11, -.83, .72+z*.36), .06, ("iblue", "ired", "iochre", "iwht")[(z+q//3) % 4], 5)
        for s in (.62, 1.0): m.bar((-3.2+s, -4.5, FL), (-3.2+s, -4.5, FL+.95), .06, "isteel")
        m.box((-2.66, -4.6, .9), (-2.12, -4.4, 1.02), "idark")
def equipment(m):
    if LOD > 1: return
    for i in range(3): treadmill(m, -12.3+i*1.15, -3.55, 180)
    for i in range(2): cycle(m, -8.75+i*.95, -3.55, 180)
    bench(m, -6.4, -2.9, 180, P("b", "s")); bench(m, -4.5, -2.9, 180, P("r", "o"))
    rack(m, -11.4, 4.2, P("r", "u", "s")); rack(m, -8.3, 4.2, P("b", "b")); dumbbells(m, -8.95, 6.76); bench(m, -6.2, 4.6, 24); cable(m, -5.9, 2.4)
    pulldown(m, -3.75, 3.9, 90); small(m); lobby(m)
    if LOD == 0: barbell(m, (-9.4, .7, FL+.24), P("u", "b"))

# ---------------------------------------------------------------- outside
def outside(m):
    if LOD > 2: return
    z = .02
    if LOD < 2:                                                          # bay lines
        for i in range(5): y = -8+i*2.5; m.box((8.6, y-.05, z-.02), (13.4, y+.05, z), "paint", faces="Z")
    # pull-up and dip rig on rubber tiles
    m.box((-13.1, -9.4, -.05), (-8.3, -6.9, .04), "tiles", faces="xXyYZ"); K = "dark"
    post = [(-12.6, -8.9, 2.5), (-12.6, -7.4, 2.5), (-11.0, -8.9, 2.5), (-11.0, -7.4, 2.5), (-9.5, -8.9, 2.0)]
    for x, y, h in post: m.bar((x, y, .04), (x, y, h), .10, K, 8 if LOD == 0 else 4, lids=True)
    for a, b in (((-12.6, -8.9, 2.4), (-11., -8.9, 2.4)), ((-12.6, -7.4, 2.2), (-11., -7.4, 2.2)), ((-11., -8.9, 1.9), (-9.5, -8.9, 1.9)), ((-12.6, -8.9, 2.4), (-12.6, -7.4, 2.4)), ((-11., -8.9, 2.4), (-11., -7.4, 2.4))): m.bar(a, b, .045, "steel")
    if LOD < 2:
        for i in range(1, 5): y = -8.9+.3*i; m.bar((-12.6, y, 2.4), (-11., y, 2.4), .034, "steel")
        for y in (-7.9, -7.35): m.path([(-10.3, y, .04), (-10.3, y, 1.2), (-8.7, y, 1.2), (-8.7, y, .04)], .05, "steel")
    # bicycle stand by the door, a bench, a bin
    for i in range(6):
        x = -6.7+i*.62; m.path([(x, -8.0, 0), (x, -8.0, .78), (x, -7.3, .78), (x, -7.3, 0)] if LOD else [(x, -8.0, 0), (x, -8.0, .68), (x, -7.9, .78), (x, -7.4, .78), (x, -7.3, .68), (x, -7.3, 0)], .05, "steel")
    if LOD < 2:
        for i in range(4): m.box((-6.6, -6.35+i*.12, .43), (-4.8, -6.26+i*.12, .47), "wood", uv=(0, .4, .2, .44))
        for x in (-6.3, -5.1): m.box((x-.04, -6.33, 0), (x+.04, -5.92, .43), "dark")
        m.bar((-4.1, -6.1, 0), (-4.1, -6.1, .85), .42, "dark", 10 if LOD == 0 else 6, lids=True)
        for x, y in ((1.9, -4.6),): m.bar((x, y, 0), (x, y, .9), .12, "dark", 8, lids=True); m.bar((x, y, .62), (x, y, .78), .125, "letter", 8)
def parts(m): shell(m); sign(m); hall(m); equipment(m); outside(m)

def material():
    m = bpy.data.materials.new(NAME+"_vcol"); m.use_backface_culling = True; m.use_nodes = True; n, l = m.node_tree.nodes, m.node_tree.links; b = n["Principled BSDF"]
    def img(p, data=True): t = n.new("ShaderNodeTexImage"); t.image = bpy.data.images.load(TEX+p); t.image.colorspace_settings.name = "Non-Color" if data else "sRGB"; return t
    a = img("kuntosali_albedo_brick.png", False); vc = n.new("ShaderNodeVertexColor"); vc.layer_name = "Col"; mx = n.new("ShaderNodeMix"); mx.data_type = "RGBA"; mx.blend_type = "MULTIPLY"; mx.inputs[0].default_value = 1
    l.new(a.outputs[0], mx.inputs[6]); l.new(vc.outputs[0], mx.inputs[7]); l.new(mx.outputs[2], b.inputs["Base Color"])
    o = img("kuntosali_orm.png"); sp = n.new("ShaderNodeSeparateColor"); l.new(o.outputs[0], sp.inputs[0]); l.new(sp.outputs[1], b.inputs["Roughness"]); l.new(sp.outputs[2], b.inputs["Metallic"])
    nm = n.new("ShaderNodeNormalMap"); l.new(img("kuntosali_normal.png").outputs[0], nm.inputs["Color"]); l.new(nm.outputs[0], b.inputs["Normal"]); l.new(img("kuntosali_emission.png", False).outputs[0], b.inputs["Emission Color"]); b.inputs["Emission Strength"].default_value = 1
    g = bpy.data.materials.new(NAME+"_glass"); g.use_nodes = True; q = g.node_tree.nodes["Principled BSDF"]; q.inputs["Base Color"].default_value = (.42, .52, .53, 1); q.inputs["Roughness"].default_value = .06; q.inputs["Alpha"].default_value = .16; g.surface_render_method = "BLENDED"; return m, g
def make(lod, mats):
    global LOD; LOD = lod; m = M(); parts(m); me = bpy.data.meshes.new(NAME+"_lod%d" % lod); me.from_pydata(m.v, [], m.f)
    for q in mats[:2 if lod < 2 else 1]: me.materials.append(q)
    me.polygons.foreach_set("material_index", m.mi); uv = me.uv_layers.new(name="UVMap"); col = me.color_attributes.new("Col", "FLOAT_COLOR", "CORNER"); me.color_attributes.active_color = col; me.color_attributes.render_color_index = 0
    uv.data.foreach_set("uv", [c for q in m.uv for c in q]); col.data.foreach_set("color", [c for q in m.c for c in q]); me.update(); bad = [p.index for p in me.polygons if p.area < 1e-7]
    o = bpy.data.objects.new(me.name, me); bpy.context.scene.collection.objects.link(o); print("LOD", lod, "tris", sum(len(f)-2 for f in m.f), "flat faces", len(bad)); return o
if __name__ == "__main__":
    bpy.ops.wm.read_factory_settings(use_empty=True); mats = material(); os.makedirs(HERE+"/export", exist_ok=True)
    for q in range(4):
        o = make(q, mats); bpy.ops.object.select_all(action="DESELECT"); o.select_set(True); bpy.context.view_layer.objects.active = o
        bpy.ops.export_scene.gltf(filepath=HERE+"/export/%s_lod%d.glb" % (NAME, q), use_selection=True, export_yup=True, export_vertex_color="ACTIVE", export_animations=False)
