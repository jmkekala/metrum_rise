# SPDX-License-Identifier: GPL-2.0-only

"""Drive-in car wash, LOD0-3, and its moving machine: Blender -b --factory-startup -P build.py. Lot centre is the origin, street on -Y."""
import json, math, os, sys
import bpy, bmesh
from mathutils import Vector as V, Matrix
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.join(HERE, "..", "scripts")]; sys.dont_write_bytecode = True
import asset_build, wash_atlas as L
from kit import Build, band, wrap, UP
from glb_images import strip_embedded_images
from window_emission import rewrite_glb_emission
A = asset_build.Asset(L.ASSET, HERE, L.VARIANTS, L.DEFAULT_VARIANT)
CX, T = 4.0, .2                                                              # middle of the bay, wall thickness
X0, X1, Y0, Y1, H = CX-2.7, CX+2.7, 2.0, 12.8, 5.0                           # hall
XI, XJ, YI, YJ, HC = X0+T, X1-T, Y0+T, Y1-T, 4.55                            # inside, ceiling
DW, DH = 3.8, 3.6                                                            # door
AX, AY, AH = 9.1, 5.2, 3.2                                                   # machine room: east wall, front wall, height
GY, GZ = (3.0, 11.8), (.75, 3.45)                                            # glass side
GP = 11.7                                                                    # gantry parked
BX, BYO, BZ, BR, TZ, TY, TR = 1.74, -.62, (.22, 2.95), .42, 3.12, .22, .38   # brushes on the gantry: sideways, ahead, heights, radius; the top one
SX, SY = 11.7, -8.6                                                          # sign pillar


def brush(B, a, b, r, n, rings, twist=.35):
    """Hanging strips round a shaft: a star section that turns along its length."""
    a, b = V(a), V(b); q = (b-a).to_track_quat("Z", "Y").to_matrix(); x, y, w, h = L.R["in_strip"]; B.cone(a-(b-a).normalized()*.06, b+(b-a).normalized()*.06, .05, .05, 6, "steel")
    def ring(i):
        t = i/rings; k = 1-.10*(i % 2); e = .80 if i in (0, rings) else 1
        return [tuple(a+(b-a)*t+q @ V((e*k*r*(1 if j % 2 else .70)*math.cos(2*math.pi*j/n+twist*i), e*k*r*(1 if j % 2 else .70)*math.sin(2*math.pi*j/n+twist*i), 0))) for j in range(n)]
    P = [ring(i) for i in range(rings+1)]; U = lambda i, j: ((x+2+(w-4)*j/n)/L.SIZE, (y+2+(h-4)*(i % 2))/L.SIZE); B.new()
    for i in range(rings):
        for j in range(n):
            m = (j+1) % n
            for f in (((i, j), (i, m), (i+1, m)), ((i, j), (i+1, m), (i+1, j))): B.face([P[p][o] for p, o in f], [U(p, j+1 if o == m else j) for p, o in f], True)
    for i, c, s in ((0, a, -1), (rings, b, 1)):
        for j in range(n): B.new(); f = [tuple(c), P[i][j], P[i][(j+1) % n]][::s]; B.face(f, [(U(0, 2)), U(1, 2), U(1, 4)], False)


# ------------------------------------------------------------------ the machine: each part about its own origin
def gantry(B, lod):
    B.inn = True; near = lod == 0
    cover = lambda x0, x1, z0, z1: ("in_panel", lambda p: (p[0]-x0)/(x1-x0), lambda p: (p[2]-z0)/(z1-z0))
    for s in (-1, 1):
        a, b = sorted((s*1.36, s*2.10)); side = {"-z": None, "-x": "white", "+x": "white"}
        B.box((a, -.10, .10), (b, .62, 3.5), "white", sides={**side, "-y": "plum"}); B.box((a+.04, -.02, .04), (b-.04, .54, .10), "black", sides={"+z": None})
        if near:
            B.box((a+.10, -.13, .5), (b-.10, -.10, 3.2), "dark", sides={"+y": None})
            for z in (.7, 1.15, 1.6, 2.05, 2.5, 2.95): B.cone((s*1.36, -.045, z), (s*1.31, -.045, z), .022, .012, 6, "steel", None)      # water nozzles
            B.tube([(s*1.352, -.045, .6), (s*1.352, -.045, 3.05)], .014, 6, "steel")
            for y in (.06, .46): B.cone((s*1.62-.03, y, .10), (s*1.62+.03, y, .10), .06, .06, 10, "black")
            x = s*2.10; q = lambda p: ((p[1]+.10)/.72); B.box((min(x, x+s*.012), .02, 1.0), (max(x, x+s*.012), .50, 1.9), "clad_")
    z0, z1 = 3.5, 3.98; B.box((-2.10, -.86, z0), (2.10, .62, z1), "white", sides={"-y": cover(-2.10, 2.10, z0, z1), "+y": cover(-2.10, 2.10, z0, z1), "-z": "dark"})
    if near:
        B.box((-2.0, -.72, z0-.05), (2.0, -.52, z0+.01), "steel", sides={"+z": None})                                                    # trolley rail
        B.box((-.21, -.90, z0-.46), (.21, -.84, z0+.02), "black", sides={"-y": ("lights", lambda p: (p[0]+.21)/.42, lambda p: (p[2]-z0+.46)/.48)})
        for s in (-1, 1):
            B.cone((s*2.06, .30, z0-.18), (s*2.06, .30, z0), .10, .10, 10, "steel"); B.box((s*1.33-.03, TY-.08, TZ-.55), (s*1.33+.03, TY+.08, z0), "steel", sides={"+z": None})
        B.box((1.0, .0, z1), (1.7, .45, z1+.16), "dark", sides={"-z": None}); B.tube([(1.0, .2, z1+.08), (.5, .2, z1+.14), (-.4, .2, z1+.10), (-1.2, .3, z1+.05)], .035, 6, "hose")
    B.inn = False


def side_brush(B, lod): B.inn = True; brush(B, (0, 0, BZ[0]), (0, 0, BZ[1]), BR, *((22, 14) if lod == 0 else (8, 3))); B.box((-.13, -.10, 3.22), (.13, .10, 3.46), "dark", sides={"+z": None}); B.cone((0, 0, BZ[1]+.05), (0, 0, 3.23), .05, .05, 6, "steel", None, None); B.inn = False
def top_brush(B, lod): B.inn = True; brush(B, (-1.24, 0, 0), (1.24, 0, 0), TR, *((22, 12) if lod == 0 else (8, 3))); B.inn = False
def curtain(B, lod):
    """One metre of door from the drum down; the game stretches it. Its bottom bar is the next part."""
    B.inn = True; f = ("curtain", lambda p: (p[0]+DW/2)/DW, lambda p: p[2]+1); B.box((-DW/2-.04, -.012, -1), (DW/2+.04, .012, 0), "clad_", sides={"-y": f, "+y": f, "+z": None, "-z": None}); B.inn = False
def door_bar(B, lod): B.inn = True; B.box((-DW/2-.05, -.035, 0), (DW/2+.05, .035, .11), "dark"); B.box((-DW/2, -.04, .03), (DW/2, -.034, .08), "apricot", sides={"+y": None}); B.inn = False
DY = YI+.06                                                                  # the curtain runs just inside the front wall
OPEN = .04                                                                   # metres of curtain below the lintel when open
PARTS = {"gantry": (gantry, (CX, GP, 0), None), "brush_left": (side_brush, (-BX, BYO, 0), "gantry"), "brush_right": (side_brush, (BX, BYO, 0), "gantry"), "brush_top": (top_brush, (0, TY, TZ), "gantry"),
         "door_curtain": (curtain, (CX, DY, DH+.10), None), "door_bar": (door_bar, (CX, DY, DH+.10-OPEN-.11), None)}


# ------------------------------------------------------------------ the building
def hall(B, lod):
    near = lod < 2; W, D = X1-X0, Y1-Y0; inn = band("inner"); zs = [0, .3, H]; dr = [(CX-DW/2-X0, CX+DW/2-X0, 0, DH)]; gl = [(Y1-GY[1], Y1-GY[0], *GZ)]
    clad = lambda sh=0.0: band("clad", sh); wt = T if near else .3
    if near:
        B.slab((X0, Y0, 0), (1, 0, 0), W, zs, T, dr, clad(1.3), inn, "plum"); B.slab((X1, Y1, 0), (-1, 0, 0), W, zs, T, [], clad(1.3), inn, "dark")
        B.slab((X1, Y0+T, 0), (0, 1, 0), D-2*T, zs, T, [], clad(1.5), inn, "dark"); B.slab((X0, Y1-T, 0), (0, -1, 0), D-2*T, zs, T, [(a-T, b-T, c, d) for a, b, c, d in gl], clad(1.5), inn, "dark")
        B.inn = True; B.new(); B.flat([(XI, YI, HC), (XI, YJ, HC), (XJ, YJ, HC), (XJ, YI, HC)], "ceil"); B.inn = False
    else:
        for (x, y), u, w, hs in (((X0, Y0), (1, 0, 0), W, dr if lod == 2 else []), ((X1, Y0), (0, 1, 0), D, []), ((X1, Y1), (-1, 0, 0), W, []), ((X0, Y1), (0, -1, 0), D, [])): B.slab((x, y, 0), u, w, zs, .5, hs, clad(1.3), None, "in_conc_", ends=False)
        if lod == 2:                                                       # a small room behind the door
            a, b = CX-DW/2, CX+DW/2; y = Y0+4; q = [(a, Y0+.3), (b, Y0+.3), (b, y), (a, y)]; B.inn = True
            for (p, r), f in zip(((q[1], q[2]), (q[2], q[3]), (q[3], q[0])), ("clad_", "plum", "clad_")): B.new(); B.flat([(*r, 0), (*r, DH), (*p, DH), (*p, 0)][::-1], f)
            B.new(); B.flat([(*p, .02) for p in q], "conc_"); B.new(); B.flat([(*p, DH) for p in q[::-1]], "ceil"); B.inn = False
        else: B.box((CX-DW/2, Y0-.05, 0), (CX+DW/2, Y0+.1, DH), "black")
        B.box((X0-.02, GY[0], GZ[0]), (X0+.1, GY[1], GZ[1]), "dark", sides={"-x": ("pane", lambda p: wrap(p[1]-GY[0], 2.2), lambda p: (p[2]-GZ[0])/(GZ[1]-GZ[0]))})
    # flat roof behind a parapet: the plum band runs round, with a thin apricot line below it
    z0, z1, o = 3.98, 5.12, .06
    for a, b in (((X0-o, Y0-o), (X1+o, Y0+.16)), ((X0-o, Y1-.16), (X1+o, Y1+o)), ((X0-o, Y0+.16), (X0+.16, Y1-.16)), ((X1-.16, Y0+.16), (X1+o, Y1-.16))): B.box((*a, z0), (*b, z1), "plum", sides={"+z": "dark"})
    if lod < 3:
        k = o+.012
        for a, b in (((X0-k, Y0-k), (X1+k, Y0-o+.01)), ((X0-k, Y1+o-.01), (X1+k, Y1+k)), ((X0-k, Y0-o), (X0-o+.01, Y1+o)), ((X1+o-.01, Y0-o), (X1+k, Y1+o))): B.box((*a, z0+.05), (*b, z0+.14), "apricot")
    B.new(); B.region([(X0+.1, Y0+.1, H-.12), (X1-.1, Y0+.1, H-.12), (X1-.1, Y1-.1, H-.12), (X0+.1, Y1-.1, H-.12)], "roof", lambda p: (p[1]-Y0)/D, lambda p: (p[0]-X0)/W)
    if lod < 3:                                                             # two steam fans and a hatch
        n = 12 if lod == 0 else 8
        for y in (5.0, 9.6): B.box((CX-.42, y-.42, H-.14), (CX+.42, y+.42, H+.14), "steel", sides={"-z": None}); B.cone((CX, y, H+.13), (CX, y, H+.42), .30, .30, n, "steel", None, None); B.cone((CX, y, H+.40), (CX, y, H+.56), .46, .28, n, "dark", "black")
    if near: B.word("AUTOPESU", .58, CX, Y0-o, 4.27, .05 if lod == 0 else .012, 4 if lod == 0 else 2, "glow")
    elif lod == 2: B.word("AUTOPESU", .58, CX, Y0-o, 4.27, .012, 2, "glow")
    # door surround, corner trims, foot trim
    a, b = CX-DW/2, CX+DW/2
    if lod < 3: B.box((a-.16, Y0-.07, 0), (a+.02, Y0+.05, DH-.02), "plum"); B.box((b-.02, Y0-.07, 0), (b+.16, Y0+.05, DH-.02), "plum"); B.box((a-.16, Y0-.07, DH-.02), (b+.16, Y0+.05, DH+.16), "plum")
    if lod == 0:
        for x, y in ((X0, Y0), (X1, Y0), (X1, Y1), (X0, Y1)): sx, sy = (-1 if x == X0 else 1), (-1 if y == Y0 else 1); B.box((min(x+sx*.03, x-sx*.09), min(y+sy*.03, y-sy*.09), .28), (max(x+sx*.03, x-sx*.09), max(y+sy*.03, y-sy*.09), z0), "dark", sides={"+z": None})
        for y in (Y1-1.0,):
            B.tube([(X0-.13, y, z0+.05), (X0-.13, y, .22), (X0-.30, y, .10)], .045, 8, "dark"); [B.box((X0-.15, y-.06, q), (X0, y+.06, q+.03), "steel") for q in (1.0, 2.6)]
        B.box((X0+.02, Y0-.045, 3.72), (a-.18, Y0, 3.9), "dark"); 
        for x in (X0+.42, X1-.42): B.box((x-.05, Y0-.16, 3.35), (x+.05, Y0, 3.44), "dark"); B.box((x-.14, Y0-.30, 3.32), (x+.14, Y0-.10, 3.41), "dark", sides={"-z": "lamp"})
        B.box((a-.14, Y0-.085, 0), (a-.02, Y0-.068, 1.1), "white", sides={"-y": ("stripes", lambda p: p[2]/1.1, lambda p: (p[0]-a+.14)/.12)}); B.box((b+.02, Y0-.085, 0), (b+.14, Y0-.068, 1.1), "white", sides={"-y": ("stripes", lambda p: p[2]/1.1, lambda p: (p[0]-b-.02)/.12)})
        for i in range(3): e0, e1 = a+(b-a)*i/3, a+(b-a)*(i+1)/3; B.box((e0, Y0-.09, DH+.02), (e1, Y0-.068, DH+.14), "white", sides={"-y": ("stripes", lambda p: (p[0]-e0)/(e1-e0), lambda p: (p[2]-DH-.02)/.12), "+x": None, "-x": None})
    if not near: return
    # the glass side: aluminium frame, five panes one can see through
    x = X0+.09; f = .06; ys = [GY[0]+(GY[1]-GY[0])*i/5 for i in range(6)]
    for y in (ys if lod == 0 else (ys[0], ys[5])): c = max(ys[0]+f/2, min(ys[5]-f/2, y)); B.box((x-.04, c-f/2, GZ[0]), (x+.04, c+f/2, GZ[1]), "steel", sides={"+z": None, "-z": None})
    for z in (GZ[0], GZ[1]-f, 1.95) if lod == 0 else (GZ[0], GZ[1]-f): B.box((x-.035, ys[0]+f, z), (x+.035, ys[5]-f, z+f), "steel", sides={"+y": None, "-y": None})
    B.box((X0-.07, GY[0]-.05, GZ[0]-.05), (X0+T+.03, GY[1]+.05, GZ[0]+.004), "steel")
    B.mi = 1; B.new(); B.flat([(x, ys[5]-f, GZ[0]+f), (x, ys[0]+f, GZ[0]+f), (x, ys[0]+f, GZ[1]-f), (x, ys[5]-f, GZ[1]-f)], "white"); B.mi = 0
    # ---------------------------------------------------------------- the bay
    z = .02; fl = ("floor", lambda p: (p[1]-YI)/(YJ-YI), lambda p: (p[0]-XI)/(XJ-XI)); B.new(); B.flat([(XI, YI, z), (XJ, YI, z), (XJ, YJ, z), (XI, YJ, z)], fl)
    B.new(); B.flat([(a, Y0, z), (b, Y0, z), (b, YI, z), (a, YI, z)], ("floor", lambda p: .01, lambda p: (p[0]-XI)/(XJ-XI))); B.flat([(a, Y0, -.05), (b, Y0, -.05), (b, Y0, z), (a, Y0, z)], "steel")
    zd = z+.006; n = 3 if lod == 0 else 1; g0, g1 = YI+.9, YJ-1.9
    for i in range(n): q0, q1 = g0+(g1-g0)*i/n, g0+(g1-g0)*(i+1)/n; B.new(); B.flat([(CX-.16, q0, zd), (CX+.16, q0, zd), (CX+.16, q1, zd), (CX-.16, q1, zd)], ("grate", lambda p: (p[1]-q0)/(q1-q0), lambda p: (p[0]-CX+.16)/.32))
    B.inn = True
    for s in (-1, 1):
        B.box((CX+s*1.62-.03, YI+.5, 0), (CX+s*1.62+.03, YJ, z+.035), "steel", sides={"-z": None})                                     # floor rails
        x = CX+s*2.28
        for y in (YI+1.6, YI+5.0, YI+8.4):
            B.box((x-.07, y-.75, HC-.16), (x+.07, y+.75, HC-.07), "tube", sides={"+z": "white"})
            if lod == 0: B.box((x-.02, y-.6, HC-.08), (x+.02, y+.6, HC), "steel", sides={"+z": None})
    B.cone((CX-DW/2-.08, DY, DH+.30), (CX+DW/2+.08, DY, DH+.30), .10, .10, 8, "dark"); B.box((CX-DW/2-.14, YI, DH+.02), (CX+DW/2+.14, YI+.32, DH+.52), "white", sides={"-y": None, "-z": None})      # the door's drum
    if lod == 0:
        for q in (a-.03, b+.03): B.box((q-.05, YI, .02), (q+.05, DY+.05, DH+.02), "steel", sides={"-y": None})
        # hoses and pipes along the east wall, an apron of water pipes round the door, a stop sign for the driver on the back wall
        for i, zz in enumerate((3.70, 3.80, 3.90)): B.tube([(XJ-.05, YI+.35, zz), (XJ-.05, YJ, zz)], .022, 6, "steel" if i else "plum")
        B.tube([(XJ-.05, 7.4, 3.7), (XJ-.05, 7.4, 1.25)], .022, 6, "steel"); B.box((XJ-.14, 7.2, 1.0), (XJ, 7.6, 1.5), "steel"); B.box((XJ-.15, 7.32, 1.32), (XJ-.138, 7.48, 1.42), "red")
        for q in (a+.02, b-.02): B.tube([(q, YI+.42, .1), (q, YI+.42, 3.5)], .02, 6, "steel"); [B.cone((q, YI+.42, z_), (q+(.05 if q < CX else -.05), YI+.42, z_), .02, .012, 6, "steel", None) for z_ in (.5, 1.1, 1.7, 2.3)]
        B.tube([(a+.02, YI+.42, 3.5), (b-.02, YI+.42, 3.5)], .02, 6, "steel")
        B.tube([(CX+1.9, YJ-.1, HC-.05), (CX+1.95, YJ-.35, 4.1), (CX+1.6, YJ-.45, 3.9)], .03, 6, "hose")
        for x in (XI+.10,): B.box((x-.10, YI+.05, .02), (x+.12, YI+.35, .5), "dark"); 
    B.inn = False


def annex(B, lod):
    """Machine room: dark sheet, a steel door, louvres."""
    x0 = X1; r = band("rib"); near = lod < 2; zs = [0, .3, AH]
    for o, u, w in (((x0, AY, 0), (1, 0, 0), AX-x0), ((AX, AY, 0), (0, 1, 0), Y1-.4-AY), ((AX, Y1-.4, 0), (-1, 0, 0), AX-x0)): B.slab(o, u, w, zs, .1, [], r, None, "dark", ends=False)
    y1 = Y1-.4; B.box((x0, AY-.06, AH-.12), (AX+.06, y1+.06, AH+.16), "dark", sides={"-x": None, "+z": ("roof", lambda p: (p[1]-AY)/8, lambda p: (p[0]-x0)/3)})
    if near: B.box((x0+.75, AY-.05, .03), (x0+1.70, AY+.02, 2.13), "dark", sides={"-y": ("door", lambda p: (p[0]-x0-.75)/.95, lambda p: (p[2]-.03)/2.1), "+y": None}); B.box((x0+.6, AY-.7, -.03), (x0+1.85, AY, .03), "conc_")
    if lod == 0:
        for z in range(6): B.box((AX, 8.0, 1.7+z*.12), (AX+.05, 9.2, 1.78+z*.12), "steel")
        B.box((x0+1.05, AY-.18, 2.32), (x0+1.40, AY, 2.42), "dark", sides={"-z": "lamp"}); B.box((AX, 10.4, .5), (AX+.32, 11.3, 1.2), "white"); B.box((AX+.32, 10.5, .55), (AX+.335, 11.05, 1.15), "dark")
        B.cone((x0+1.5, 8, AH+.1), (x0+1.5, 8, AH+.75), .09, .09, 8, "steel"); B.cone((x0+1.5, 8, AH+.75), (x0+1.5, 8, AH+.83), .16, .16, 8, "steel")


def yard(B, lod):
    near = lod < 2; z = (.012, .03, .05, .05)[lod]; flat = lambda x0, y0, x1, y1, sw: (B.new(), B.flat([(x0, y0, z), (x1, y0, z), (x1, y1, z), (x0, y1, z)], sw))
    # the pillar: four sides, the name going down each
    s, top = .55, 5.6; B.box((SX-.42, SY-.42, -.1), (SX+.42, SY+.42, .35), "conc_"); B.box((SX-s, SY-s, .35), (SX+s, SY+s, top), "plum", sides={"-z": "dark"}); B.box((SX-s-.02, SY-s-.02, top-.42), (SX+s+.02, SY+s+.02, top-.30), "apricot"); B.box((SX-s-.02, SY-s-.02, .62), (SX+s+.02, SY+s+.02, .68), "apricot") if near else None
    if lod < 3:
        for k in range(4):
            M = Matrix.Translation((SX, SY, 0)) @ Matrix.Rotation(k*math.pi/2, 4, "Z")
            if lod == 2 and k == 2: continue
            for i, ch in enumerate("PESTE"): B.word(ch, .60, 0, -s, 4.32-i*.82, .03 if lod == 0 else .012, 4 if lod == 0 else 2, "glow", M)
    # the way in: wet concrete apron, two guide lines, a stop bar
    if lod < 3: flat(CX-3.0, Y0-5.2, CX+3.0, Y0, ("apron", lambda p: (p[0]-CX+3)/6, lambda p: (p[1]-Y0+5.2)/5.2))
    if near:
        for s_ in (-1, 1): z += .004; flat(CX+s_*1.9-.05, Y0-5.2, CX+s_*1.9+.05, Y0-.5, "white"); z -= .004
        n = 10 if lod == 0 else 6
        for x, y in ((CX-DW/2-.40, Y0-.45), (CX+DW/2+.40, Y0-.45), (.92, -2.15)):
            B.cone((x, y, -.05), (x, y, .72), .085, .085, n, "dark", None, None); B.cone((x, y, .72), (x, y, .9), .085, .085, n, "apricot", None, None); B.cone((x, y, .9), (x, y, 1.0), .085, .07, n, "dark", None)
    # payment post on its island, the programme board behind it
    px, py = .92, -1.2
    if lod < 3: B.box((px-.32, py-.55, -.05), (px+.32, py+1.35, .13), "conc_", sides={"-z": None}); B.box((px-.20, py-.18, .13), (px+.20, py+.18, 1.52), "steel", sides={"+x": ("pay", lambda p: (p[1]-py+.18)/.36, lambda p: (p[2]-.72)/.8 if p[2] > .73 else 0)} if near else {})
    if near:
        B.box((px-.26, py-.24, 1.52), (px+.36, py+.24, 1.60), "plum"); y = py+.95
        B.box((px-.06, y-.36, .55), (px+.02, y+.36, 1.95), "dark", sides={"+x": ("board", lambda p: (p[1]-y+.36)/.72, lambda p: (p[2]-.55)/1.4)}); [B.box((px-.05, y+q-.03, .1), (px+.01, y+q+.03, .56), "dark") for q in (-.28, .28)]
    # vacuum between the two bays, its hose on a boom; a rack for beating the mats; a bin
    vx, vy = VAC
    if lod < 3: B.box((vx-.45, vy-1.1, -.05), (vx+.45, vy+.9, .13), "conc_", sides={"-z": None}); B.box((vx-.28, vy-.22, .13), (vx+.28, vy+.22, 1.55), "steel", sides={"-y": ("vac", lambda p: (p[0]-vx+.28)/.56, lambda p: (p[2]-.13)/1.42)} if near else {}); B.cone((vx, vy, 1.55), (vx, vy, 1.86), .24, .20, 14 if lod == 0 else 6, "plum")
    if near:
        B.tube([(vx, vy+.32, .1), (vx, vy+.32, 2.45), (vx, vy-.15, 2.62), (vx, vy-.75, 2.62)], .03, 6 if lod == 0 else 3, "steel")
        for k, s_ in enumerate((-1, 1)) if lod == 0 else ():
            c = [V((vx+s_*.04, vy-.72, 2.62)), V((vx+s_*.10, vy-1.05, 1.0)), V((vx+s_*.62, vy-.55, -.35)), V((vx+s_*.33, vy+.04, 1.12))]; pt = lambda t: tuple(c[0]*(1-t)**3+c[1]*3*t*(1-t)**2+c[2]*3*t*t*(1-t)+c[3]*t**3)
            B.tube([pt(i/12) for i in range(13)], .028, 7, "black"); B.box((vx+s_*.30-.04, vy-.02, 1.05), (vx+s_*.30+.04, vy+.1, 1.28), "apricot")
        rx, ry = RACK; 
        for x in (rx-1.1, rx, rx+1.1): B.box((x-.03, ry-.03, -.05), (x+.03, ry+.03, 1.25), "steel", sides={"-z": None})
        for q in (.75, 1.22): B.box((rx-1.13, ry-.03, q), (rx+1.13, ry+.03, q+.05), "steel")
        for x, w in ((rx-.72, .5), (rx+.45, .62)):
            for d in (-.045, .045): B.box((x-w/2, ry+d-.012, .52 if d < 0 else .78), (x+w/2, ry+d+.012, 1.29), "black", sides={k: ("mat", lambda p: (p[0]-x+w/2)/w, lambda p: (p[2]-.5)/.8) for k in ("-y", "+y")})
            B.box((x-w/2, ry-.057, 1.27), (x+w/2, ry+.057, 1.295), "black")
        x, y = BIN; B.cone((x, y, 0), (x, y, .82), .22, .26, 12 if lod == 0 else 6, "dark"); B.cone((x, y, .80), (x, y, .92), .28, .16, 12 if lod == 0 else 6, "plum")
    if near:
        for bx in BAYX:
            for q in (-1.25, 1.25): flat(bx+q-.05, BAYY-2.5, bx+q+.05, BAYY+2.5, "white")
        flat(BAYX[0]-1.25, BAYY+2.4, BAYX[0]+1.25, BAYY+2.5, "white"); flat(BAYX[1]-1.25, BAYY+2.4, BAYX[1]+1.25, BAYY+2.5, "white")
BAYX, BAYY, VAC, RACK, BIN = (-10.2, -6.0), 1.2, (-8.1, 2.2), (-6.0, 4.6), (-8.1, 4.5)


def build_lod(lod):
    B = Build(); hall(B, lod); annex(B, lod); yard(B, lod); return B.done("%s_LOD%d" % (L.ASSET, lod))


def moving(lod):
    """The machine as separate nodes, each about its own axis, standing parked."""
    out = {}
    for n, (f, at, parent) in PARTS.items():
        B = Build(); f(B, lod); o = B.done(n); o.location = at; o.scale = (1, 1, OPEN) if n == "door_curtain" else (1, 1, 1); o.data.name = n
        if parent: o.parent = out[parent]
        out[n] = o
    return out


if __name__ == "__main__":
    for o in list(bpy.data.objects): bpy.data.objects.remove(o, do_unlink=True)
    bpy.ops.wm.save_as_mainfile(filepath=os.path.join(HERE, "source.blend")); mat = A.material(); col = bpy.context.scene.collection
    glass = bpy.data.materials.new("autopesu_glass"); glass.use_nodes = True; b = next(n for n in glass.node_tree.nodes if n.type == "BSDF_PRINCIPLED"); b.inputs["Base Color"].default_value = (.42, .52, .53, 1); b.inputs["Alpha"].default_value = .16; b.inputs["Roughness"].default_value = .06; glass.surface_render_method = "BLENDED"; glass.use_backface_culling = False
    for k in range(4):
        o = build_lod(k); o.data.materials.append(mat); k < 2 and o.data.materials.append(glass); col.objects.link(o); o.data.calc_loop_triangles(); v = o.data.vertices
        print("STATS LOD%d" % k, len(o.data.loop_triangles), [tuple(round(f(p.co[i] for p in v), 2) for i in range(3)) for f in (min, max)])
    print(A.export_all())
    for k in (0, 1):
        ps = moving(k); n = 0
        for q in bpy.data.objects: q.select_set(False)
        for o in ps.values(): o.data.materials.append(mat); col.objects.link(o); o.select_set(True); o.data.calc_loop_triangles(); n += len(o.data.loop_triangles)
        print("STATS machine", k, n); path = os.path.join(HERE, "export", "autopesu_machine_lod%d.glb" % k)
        nt = mat.node_tree; from window_emission import set_state; set_state(mat, 1.0, A.tint)
        bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", use_selection=True, export_yup=True, export_apply=True, export_keep_originals=True, export_cameras=False, export_lights=False); strip_embedded_images(path); rewrite_glb_emission(path, (0, 0, 0))
        for n_, o in list(ps.items())[::-1]: bpy.data.objects.remove(o, do_unlink=True)
    bpy.ops.wm.save_mainfile()
