# SPDX-License-Identifier: GPL-3.0-or-later
"""Pistetalo 12: a point tower of two shifted halves, 13 and 11 floors, with the stair between them. Shares the parts and
textures of lamelli_8. blender -b --factory-startup -P build.py -- [scheme]"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE+"/../lamelli_8")
import build as L
from build import rnd, pick, wall, reveal, pane, tone, B, FH, F0, V, Matrix
L.NAME = "pistetalo_12"; L.FURNITURE = False
# x0, x1, front, back, floors
L_, R_ = (-10.5, -1.5, -6.0, 9.0, 13), (1.5, 10.5, -9.0, 6.0, 11); CF, CB, CN = -7.05, 7.0, 13
def use(front, back, floors): L.YF, L.YB, L.YP, L.FLOORS, L.TOP = front, back, back+1.5, floors, F0+FH*floors

def bay(m, o, u, k, kind, key):
    """One bay of one storey. w: window in a white panel, s: the coloured strip that runs up the house, r: raw concrete."""
    z = F0+k*FH; dep = .16 if L.LOD < 2 else -.03
    if kind == "r": wall(m, o, u, B, z, z+FH, [], pick("raw", 6, *key, k), (*key, k)); return
    r = rnd("w", *key, k); win = "win%d" % (0 if r < .4 else 1 if r < .62 else 2 if r < .84 else 3); h = (.55, 2.45, z+.85, z+2.25)
    if kind == "w": wall(m, o, u, B, z, z+FH, [h], pick("white", 6, *key, k), (*key, k))
    else:
        o_, u_ = V(o), V(u); P = lambda a, c: V((o_.x+u_.x*a, o_.y+u_.y*a, c)); a, b, c, d = h; e = .3; T = tone((*key, k), z)
        def q(x0, x1, z0, z1, reg, uv): m.quad([P(x0, z0), P(x1, z0), P(x1, z1), P(x0, z1)], reg, uv, (T,)*4)
        w = pick("white", 6, *key, k); q(0, e, z, z+FH, w, (0, 0, e/B, 1)); q(B-e, B, z, z+FH, w, (1-e/B, 0, 1, 1)); f = pick("front", 4, *key, k); g = pick("front", 4, *key, k, 1); n = B-2*e
        q(e, B-e, z, c, f, (0, 0, n/2.8, .82)); q(e, B-e, d, z+FH, g, (0, 0, n/2.8, .72)); j = pick("infill", 4, *key, k); q(e, a, c, d, j, (0, 0, .23, 1)); q(b, B-e, c, d, j, (.5, 0, .73, 1))
    if L.LOD < 2: reveal(m, o, u, h, dep)
    pane(m, o, u, h, dep, win, rnd("mir", *key, k) < .5)
def face(m, o, u, kinds, floors, key, lo=0):
    o, u = V(o), V(u)
    for i, kd in enumerate(kinds):
        p = o+u*(i*B); n = u.cross(V((0, 0, 1)))
        if lo == 0: wall(m, p-n*.05, u, B, 0, F0, [], pick("plinth", 4, *key, i), (*key, "p", i), B, F0)
        for k in range(lo, floors): bay(m, p, u, k, kd, (*key, i))
def strip(m, a, b, z0, z1, key):
    """A plain raw wall from a to b (seen from outside left to right), storey by storey."""
    a, b = V(a), V(b); w = (b-a).length; u = (b-a)/w; z = z0
    while z < z1-.01:
        t = min(z1, (int(round((z-F0)/FH))+1)*FH+F0 if z >= F0 else F0); n = max(1, round(w/B)); d = w/n
        for j in range(n): wall(m, a+u*(j*d), u, d, z, t, [], pick("raw", 6, *key, j, z), (*key, j, z), max(B, d), FH)
        z = t
def half(m, spec, s):
    x0, x1, yf, yb, n = spec; use(yf, yb, n)
    face(m, (x0, yf, 0), (1, 0, 0), "wsw", n, (s, "f"))
    if s == "L": face(m, (x0, yb, 0), (0, -1, 0), "wwsww", n, (s, "s")); inner = 1
    else: face(m, (x1, yf, 0), (0, 1, 0), "wwsww", n, (s, "s")); inner = -1
    for i in range(3):                                                    # balcony side
        wall(m, (x1-i*B, yb-.05, 0), (-1, 0, 0), B, 0, F0, [], pick("plinth", 4, s, "b", i), (s, "pb", i), B, F0)
        for k in range(n): L.backbay(m, s+str(i), k, (x1-i*B, yb, 0), (-1, 0, 0), True)
    L.stack(m, x0, x1, s); roof(m, x0, x1, yf, yb, L.TOP, s)
def rim(m, a, b, c, d, top):
    t = .28; zp = top+.5
    for p, q, f in (((a-.05, c-.05), (b+.05, c+t), "yYZ"), ((a-.05, d-t), (b+.05, d+.05), "yYZ"), ((a-.05, c+t), (a+t, d-t), "xXZ"), ((b-t, c+t), (b+.05, d-t), "xXZ")):
        m.box((*p, top-.02), (*q, zp-.14), "conc", faces=f.replace("Z", ""), col=.86); m.box((p[0]-.03, p[1]-.03, zp-.14), (q[0]+.03, q[1]+.03, zp), "flash", faces=f+("xX" if "y" in f else ""))
def roof(m, x0, x1, y0, y1, top, s):
    z = top+.05; nx, ny = (2, 3) if L.LOD < 3 else (1, 1); lod = L.LOD
    for i in range(nx):
        for j in range(ny): a, b = x0+(x1-x0)*i/nx, x0+(x1-x0)*(i+1)/nx; c, d = y0+(y1-y0)*j/ny, y0+(y1-y0)*(j+1)/ny; m.quad([(a, c, z), (b, c, z), (b, d, z), (a, d, z)], "roof", (1, 1, 0, 0) if (i+j) % 2 else (0, 0, 1, 1), (.93+.07*rnd("rf", s, i, j),)*4)
    rim(m, x0, x1, y0, y1, top)
    if lod > 2: return
    X, Y = (x0+x1)/2, (y0+y1)/2; w = -1 if s == "L" else 1
    for j, (dx, dy) in enumerate(((-2.2, -4.8), (1.9, -1.6), (-1.6, 2.2), (2.0, 5.2))):              # fans on kerbs
        x, y, k = X+dx, Y+dy, 1+.35*(j == 1); q = "wht" if j % 2 else "steel"; S = 8 if lod == 0 else 6; m.box((x-.55*k, y-.55*k, z), (x+.55*k, y+.55*k, z+.38), "flash" if j % 3 else "wht")
        if lod < 2: m.bar((x, y, z+.38), (x, y, z+.72), .62*k, q, S); m.bar((x, y, z+.72), (x, y, z+.88), .95*k, q, S)
    if lod > 1: return
    for j in range(7): x, y = X+(-3.4 if j % 2 else 3.3), Y-6+j*2.0; m.bar((x, y, z), (x, y, z+.55), .13, "black", 6 if lod == 0 else 4)
    m.box((X-.15, y0+1.2, z+.12), (X+.15, y1-1.2, z+.2), "steel", faces="xXyYZ")
    if s == "R":                                                          # the low roof: plant that serves the house, a duckboard to it
        m.box((X-3.4, Y-.6, z), (X-1.2, Y+.9, z+1.5), "dsheet"); m.box((X-3.5, Y-.7, z+1.5), (X-1.1, Y+1.0, z+1.6), "flash"); m.box((x0+.4, Y+1.6, z+.04), (X+2.6, Y+2.2, z+.09), "wood", faces="xXyYZ", col=.55)
        if lod == 0:
            for q in range(5): m.box((X-3.1, Y-.66, z+.4+q*.16), (X-1.5, Y-.6, z+.47+q*.16), "steel", faces="yZz")
            L.dish(m, (X+2.6, Y-5.4, z+1.0), .6, .3); m.bar((X+2.6, Y-5.3, z), (X+2.6, Y-5.3, z+1.0), .07, "steel")
def core(m):
    use(CF, CB, CN); L.tower(m, -1.5, "A"); top = L.TOP; y = CF-.35
    strip(m, (-1.5, L_[2], 0), (-1.5, CF, 0), 0, top, ("c", 0))                                      # to the left half
    strip(m, (1.5, R_[2], 0), (1.5, y, 0), 0, 0, ("c", 1)) if False else strip(m, (1.5, y+.35, 0), (1.5, CB, 0), F0+FH*R_[4], top, ("c", 2))
    a, b = (1.5, y, 0), (1.5, R_[2], 0); strip(m, a, b, 0, F0+FH*R_[4], ("c", 3))                     # the right half's flank beside the door
    strip(m, (-1.5, CB, 0), (-1.5, L_[3], 0), 0, top, ("c", 4))                                      # the left half's flank at the back
    face(m, (1.5, CB, 0), (-1, 0, 0), "w", CN, ("cb",))
    z = top+.05; m.quad([(-1.5, y, z), (1.5, y, z), (1.5, CB, z), (-1.5, CB, z)], "roof"); m.box((1.22, y, top-.02), (1.55, CB, top+.5), "flash", faces="xXyYZ"); m.box((-1.5, CB-.28, top-.02), (1.5, CB+.05, top+.5), "flash", faces="yYZ")
    a, b = (-3.6, -3.4, z), (1.1, 2.6, z+2.9)                                                          # lift room and its aerials
    m.box(a, b, "dsheet", faces="xXyY"); m.box((a[0]-.12, a[1]-.12, b[2]), (b[0]+.12, b[1]+.12, b[2]+.14), "flash", faces="xXyYz"); m.quad([(a[0], a[1], b[2]+.14), (b[0], a[1], b[2]+.14), (b[0], b[1], b[2]+.14), (a[0], b[1], b[2]+.14)], "roof", (0, 0, .9, .9))
    if L.LOD < 2:
        m.quad([(a[0]-.02, .9, z), (a[0]-.02, 0, z), (a[0]-.02, 0, z+2), (a[0]-.02, .9, z+2)], "steel", col=(.8,)*4); L.mast(m, (.2, 1.6, b[2]))
        for q, an in enumerate((.4, 2.5, 4.6)):
            px, py = -1.7+1.5*L.math.cos(an), -.9+1.5*L.math.sin(an); m.bar((px, py, b[2]), (px, py, b[2]+2.6), .09, "steel", 4); G = Matrix.Translation((px, py, b[2]+1.2)) @ Matrix.Rotation(an, 4, "Z"); m.box((.08, -.16, 0), (.22, .16, 1.5), "wht", G); m.box((-.2, -.12, -.5), (-.05, .12, -.1), "wht", G)
    if L.LOD == 0:
        for q in range(9): m.bar((a[0]-.12, 1.5, z+.2+q*.32), (a[0]-.12, 1.95, z+.2+q*.32), .03, "steel", 3)
        for q in (1.5, 1.95): m.bar((a[0]-.12, q, z), (a[0]-.12, q, z+3.6), .04, "steel", 3)
        bx, by = -5.6, -6.75                                                                          # bench, bin and bikes in the corner of the left half
        for q in (.2, 1.6): m.box((bx+q-.05, by, 0), (bx+q+.05, by+.4, .42), "conc")
        for q in (0, .14, .28): m.box((bx, by+q, .42), (bx+1.8, by+.11+q, .47), "rail")
        m.bar((-3.1, by+.2, 0), (-3.1, by+.2, .8), .4, "dark", 8); m.bar((-3.1, by+.2, .8), (-3.1, by+.2, .86), .44, "steel", 8)
        for q in range(4): m.bar((-9.6+q*.7, -6.9, 0), (-9.6+q*.7, -6.9, .55), .035, "steel"); m.bar((-9.6+q*.7, -6.3, 0), (-9.6+q*.7, -6.3, .55), .035, "steel"); m.bar((-9.6+q*.7, -6.9, .55), (-9.6+q*.7, -6.3, .55), .035, "steel")
        for q, c in ((0, "teal"), (2, "red")): L.bike(m, (-9.48+q*.7, -7.35, 0), L.math.pi/2+.07*(q-1), c)
def parts(m): half(m, L_, "L"); half(m, R_, "R"); core(m)
L.parts = parts
L.run(HERE)
