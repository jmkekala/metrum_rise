# SPDX-License-Identifier: GPL-3.0-or-later
"""Ambulance, normal detail levels: LOD0-3, two paint sets, facts file. Outlines come from ../ambulance.py,
so both models keep one shape. Run: Blender -b --factory-startup -P build.py"""
import bpy, bmesh, sys, os, math, json, struct, hashlib, subprocess
import numpy as np
from mathutils.bvhtree import BVHTree
HERE = os.path.dirname(os.path.abspath(__file__)); N = "ambulanssi_ela"; EX = HERE+"/export/"; os.makedirs(EX, exist_ok=True)
SRC = open(HERE+"/../ambulance.py").read().split("def flipx")[0]     # outlines and surface functions only
exec(compile(SRC.replace("os.path.dirname(os.path.abspath(__file__))", repr(HERE+"/..")), "outlines", "exec"))
HERE = os.path.dirname(EX.rstrip("/"))                       # the outline script sets its own
BLUE_OK = False                # the game takes white, amber or red beacons only; True gives the blue ones lamp id 13
SZ, SS = 1024, 2; PXM = 158.0; SMAX = S[-1]
F = lambda z: s_at(z=z, hi=S[9]); T = lambda z: s_at(z=z, lo=S[21])
low, mid, gr0, gr1 = F(.40), F(.60), F(.76), F(1.05); t0, t1 = T(.50), T(2.27)
ws0, ws1 = s_at(y=-2.12, lo=S[7], hi=S[13]), s_at(y=-1.27, lo=S[10], hi=S[17])
hoodS = s_at(y=-2.20, lo=S[7], hi=S[12])

# ---------------------------------------------------------------- atlas (row 0 at the bottom, so v goes up)
SIDE = {1: (8, 4), -1: (8, 362)}; SKIN = (8, 724, 944, 226); DISC = (8, 960, 58, 58); PLATE = (80, 966, 220, 47)
us = lambda sg: (lambda y, z: ((SIDE[sg][0]+(y+3.0)*PXM)/SZ, (SIDE[sg][1]+(z-.25)*PXM)/SZ))
uk = lambda s, b: ((SKIN[0]+s/SMAX*SKIN[2])/SZ, (SKIN[1]+(b+1)/2*SKIN[3])/SZ)
#        name: (plain sRGB, livery sRGB, rough, metal, emission sRGB)
M = {"none": ((225,)*3, (226, 186, 28), .35, 0, 0), "yellow": ((225,)*3, (226, 186, 28), .30, 0, 0), "red": ((225,)*3, (188, 34, 28), .32, 0, 0),
     "trim": ((34, 35, 37),)*2+(.6, 0, 0), "seal": ((20, 20, 21),)*2+(.8, 0, 0), "gap": ((120,)*3, (92, 74, 20), .6, 0, 0), "tyre": ((27, 27, 28),)*2+(.9, 0, 0), "rim": ((150, 153, 156),)*2+(.4, .7, 0),
     "white": ((225,)*3, (236, 236, 232), .45, 0, 0), "redtext": ((225,)*3, (176, 24, 22), .4, 0, 0), "plate": ((232, 232, 228),)*2+(.45, 0, 0), "eu": ((232, 232, 228), (24, 62, 150), .45, 0, 0), "ink": ((232, 232, 228), (16, 16, 18), .45, 0, 0),
     "bowl": ((86, 90, 95),)*2+(.25, .6, 0), "glass": ((54, 60, 64),)*2+(.08, 0, (30, 30, 29)), "l_red": ((120, 18, 16),)*2+(.2, 0, (255, 28, 20)), "l_amber": ((186, 104, 24),)*2+(.2, 0, (255, 150, 24)),
     "l_white": ((205, 209, 212),)*2+(.15, 0, (255, 250, 238)), "blue": ((30, 74, 205),)*2+(.18, 0, (40, 90, 255) if BLUE_OK else 0), "mirror": ((120, 126, 132),)*2+(.12, .5, 0)}
KEY = list(M); SW = [k for k in KEY if k not in ("none", "gap", "white", "redtext", "eu", "ink")]
swatch = {k: (966, 6+44*i, 52, 40) for i, k in enumerate(SW)}
ids = np.zeros((SZ*SS, SZ*SS), np.uint8)
def fill(loops, name):
    """Even-odd fill of outlines given in atlas pixels."""
    P = np.array([p for l in loops for p in l])*SS; x0, y0 = np.floor(P.min(0)).astype(int); x1, y1 = np.ceil(P.max(0)).astype(int)+1
    x0, y0, x1, y1 = (int(np.clip(v, 0, SZ*SS)) for v in (x0, y0, x1, y1))
    if x1 <= x0 or y1 <= y0: return
    X, Y = np.meshgrid(np.arange(x0, x1)+.5, np.arange(y0, y1)+.5); In = np.zeros(X.shape, bool)
    for l in loops:
        for a, b in zip(l, list(l[1:])+[l[0]]):
            ax, ay, bx, by = a[0]*SS, a[1]*SS, b[0]*SS, b[1]*SS
            if ay == by: continue
            In ^= ((ay > Y) != (by > Y)) & (X < (bx-ax)*(Y-ay)/(by-ay)+ax)
    ids[y0:y1, x0:x1][In] = KEY.index(name)
px = lambda uv, l: [tuple(c*SZ for c in uv(*p)) for p in l]
rect = lambda x, y, w, h: [(x, y), (x+w, y), (x+w, y+h), (x, y+h)]
def letters(body, size):
    t = text(body, size, (0, 0, 0), (0, 0, 0), black, 0); bpy.context.view_layer.update()
    me = bpy.data.meshes.new_from_object(t.evaluated_get(bpy.context.evaluated_depsgraph_get())); bpy.data.objects.remove(t); me.calc_loop_triangles()
    return [[me.vertices[i].co[:2] for i in q.vertices] for q in me.loop_triangles]
def ring(uv, l, d, name): fill([px(uv, grow(l, d)), px(uv, l)], name)
dl = [rr(t1, .012, t0, .80, .03), rr(t1, -.80, t0, -.012, .03)]
WINr = lambda q, n=3: rr(T(2.12), min(q*.10, q*.70), T(1.42), max(q*.10, q*.70), .07, n)
def paint():
    for sg in (1, -1):
        u = us(sg); x, y = SIDE[sg]; fill([rect(x-6, y-3, 962, 356)], "yellow"); R_ = lambda a, b, c, d: [(a, b), (c, b), (c, d), (a, d)]
        fill([px(u, R_(-2.62, .92, 3.03, 1.24))], "red")
        for k in range(3): a = 1.86+.26*k; fill([px(u, [(a, 1.24), (a+.15, 1.24), (a+.15+.68, 2.47), (a+.68, 2.47)])], "red")
        for t in letters("AMBULANSSI", .235 if sg > 0 else .18): fill([px(u, [((.28 if sg > 0 else .26)+a*sg, (.995 if sg > 0 else 1.015)+c) for a, c in t])], "white")
        for t in letters("ELÄ", .15): fill([px(u, [(2.47+a*sg, .64+c) for a, c in t])], "redtext")
        ring(u, FD, .010, "gap"); ring(u, FW, .03, "seal"); ring(u, QW, .035, "seal")
        if sg > 0: ring(u, SW_, .035, "seal")
        else: ring(u, SD, .010, "gap"); ring(u, SW_, .035, "seal"); fill([px(u, R_(.92, 1.27, 2.55, 1.30))], "trim")
        for cy in AX: fill([px(u, [(cy+(WA+.045)*math.cos(a), max(.24, .35+(WA+.045)*math.sin(a))) for a in np.linspace(0, 2*math.pi, 40)[:-1]])], "trim")
        for l_ in (FW, QW, SW_): fill([px(u, l_)], "glass")            # seen on LOD3 only, the nearer tiers have real panes
        fill([px(u, R_(-3.03, .24, 3.03, .40))], "trim")
        for y_ in (0, 1.5): fill([px(u, R_(y_-.11, 2.23, y_+.11, 2.31))], "trim"); fill([px(u, R_(y_-.095, 2.24, y_+.095, 2.30))], "bowl")
    x, y, w, h = SKIN; fill([rect(x-6, y-4, w+12, h+8)], "yellow"); B_ = lambda s0, s1, b0=-1.04, b1=1.04: [(s0, b0), (s1, b0), (s1, b1), (s0, b1)]
    fill([px(uk, B_(T(1.24), T(.92)))], "red"); fill([px(uk, B_(-.05, mid))], "trim"); fill([px(uk, B_(t0+.01, SMAX+.05))], "trim")
    fill([px(uk, rr(gr0+.03, -.50, gr1-.02, .50, .05))], "seal")
    for i in range(4): a = gr0+.055+i*.06; fill([px(uk, B_(a, a+.026, -.49, .49))], "bowl")
    for q in (1, -1):
        hl = rounded([(gr0+.02, q*.58), (gr1+.05, q*.56), (gr1+.10, q*.80), (gr1+.06, q*.985), (gr0+.05, q*.985)][::q], .06, 5); fill([px(uk, grow(hl, .012))], "seal"); fill([px(uk, hl)], "bowl")
        fill([px(uk, rr(T(1.62), min(q*.84, q*.985), T(.98), max(q*.84, q*.985), .02))], "seal")
        ring(uk, dl[0] if q > 0 else dl[1], .010, "gap"); ring(uk, WINr(q), .03, "seal"); fill([px(uk, WINr(q))], "glass")
        for z in (.72, 1.30, 2.18): fill([px(uk, B_(T(z)-.05, T(z)+.05, q*.80-.03, q*.80+.03))], "trim")
    fill([px(uk, B_(hoodS, ws0+.02, -.98, .98))], "trim"); fill([px(uk, rr(ws0-.01, -.93, ws1+.03, .93, .08))], "seal")
    fill([px(uk, B_(T(1.40), T(1.24), -.12, -.08))], "trim")
    for t in letters("AMBULANSSI", .27): fill([px(uk, [(gr1+.15+c, -a/.95) for a, c in t])], "redtext")
    x, y, w, h = DISC; c = (x+w/2, y+h/2); O = lambda r: [(c[0]+r*w/2*math.cos(a), c[1]+r*w/2*math.sin(a)) for a in np.linspace(0, 2*math.pi, 40)[:-1]]
    fill([rect(x-4, y-4, w+8, h+8)], "tyre"); fill([O(.62)], "rim")
    for k in range(10): a = 2*math.pi*k/10; fill([[(c[0]+w/2*(.44*math.cos(a)+.05*math.cos(b)), c[1]+w/2*(.44*math.sin(a)+.05*math.sin(b))) for b in np.linspace(0, 2*math.pi, 9)[:-1]]], "seal")
    fill([O(.17)], "seal")
    x, y, w, h = PLATE; m = w/.52; fill([rect(x-3, y-3, w+6, h+6)], "plate"); fill([rect(x, y, .046*m, h)], "eu")
    for body, size, a0, b0, nm in (("ELÄ-112", .098, .022, -.036, "ink"), ("FIN", .020, -.236, -.042, "plate")):
        for t in letters(body, size): fill([[(x+w/2+(a*(.92 if size > .05 else 1)+a0)*m, y+h/2+(c_+b0)*m) for a, c_ in t]], nm)
    for k, (x, y, w, h) in swatch.items(): fill([rect(x, y, w, h)], k)
SW_ = rr(-.16, 1.42, .68, 2.06, .08)                                 # sliding-door window (SW is the swatch list here)
def save(name, table):
    a = table[ids].reshape(SZ, SS, SZ, SS, 3).mean((1, 3)); im = bpy.data.images.new(name, SZ, SZ, alpha=False, float_buffer=False); im.colorspace_settings.name = "Non-Color"
    im.pixels.foreach_set(np.concatenate([a, np.ones((SZ, SZ, 1))], 2).astype(np.float32).ravel()); im.filepath_raw = EX+name+".png"; im.file_format = "PNG"; im.save()
def textures():
    paint(); tab = lambda f: np.array([f(M[k]) for k in KEY], np.float32)
    save(N+"_albedo_plain", tab(lambda v: [c/255 for c in v[0]])); save(N+"_albedo_ambulance", tab(lambda v: [c/255 for c in v[1]]))
    save(N+"_orm", tab(lambda v: [1, v[2], v[3]])); save(N+"_emission", tab(lambda v: [c/255 for c in v[4]] if v[4] else [0, 0, 0])); save(N+"_normal", tab(lambda v: [128/255, 128/255, 1]))

# ---------------------------------------------------------------- mesh
class Body:
    def __init__(s): s.bm = bmesh.new(); s.uv = s.bm.loops.layers.uv.new("UVMap"); s.idl = s.bm.faces.layers.int.new("ids"); s.d = {}; s.keep = None
    def new(s): s.d = {}
    def face(s, pts, uvs, part=0, surf=0, paint=0):
        vs = []
        for p in pts:
            k = tuple(round(c, 4) for c in p)
            if k not in s.d: s.d[k] = s.bm.verts.new(p)
            vs.append(s.d[k])
        if len(set(vs)) < 3: return
        f = s.bm.faces.new(vs); f.smooth = True; f[s.idl] = part*65536+surf*256+(0 if surf else paint)
        for l, u in zip(f.loops, uvs): l[s.uv].uv = u
    def flat(s, pts, sw, **k):
        x, y, w, h = swatch[sw]; n = len(pts); s.face(pts, [((x+w*(.5+.3*math.cos(6.283*i/n)))/SZ, (y+h*(.5+.3*math.sin(6.283*i/n)))/SZ) for i in range(n)], **k)
    def box(s, a, b, sw, skip="", **k):
        (x0, y0, z0), (x1, y1, z1) = a, b; p = [V(q) for q in ((x0,y0,z0),(x1,y0,z0),(x1,y1,z0),(x0,y1,z0),(x0,y0,z1),(x1,y0,z1),(x1,y1,z1),(x0,y1,z1))]
        for nm, q in zip("btfrki", ((0,3,2,1),(4,5,6,7),(0,1,5,4),(1,2,6,5),(2,3,7,6),(3,0,4,7))):
            if nm not in skip: s.flat([p[i] for i in q], sw, **k)
    def sheet(s, loops, fn, uv, cuts=(), flip=False, sw=None, **k):
        """Flat outline (first loop) minus holes, cut along the lines, bent by fn."""
        pts = [V(p) for l in loops for p in l]; ed, i = [], 0
        for l in loops: ed += [(i+j, i+(j+1) % len(l)) for j in range(len(l))]; i += len(l)
        cv, _, cf, *_ = delaunay_2d_cdt(pts, ed, [], 0, 1e-6); bm = bmesh.new(); vs = [bm.verts.new((*p, 0)) for p in cv]
        ins = lambda x, y, l: sum((a[1] > y) != (b[1] > y) and x < (b[0]-a[0])*(y-a[1])/(b[1]-a[1])+a[0] for a, b in zip(l, l[1:]+l[:1])) % 2
        for t in cf:
            x, y = (sum(cv[i][j] for i in t)/len(t) for j in (0, 1))
            if ins(x, y, loops[0]) and not any(ins(x, y, l) for l in loops[1:]): bm.faces.new([vs[i] for i in t])
        bm.normal_update(); bmesh.ops.dissolve_limit(bm, angle_limit=.001, verts=bm.verts[:], edges=bm.edges[:])
        for ax, c in cuts: bmesh.ops.bisect_plane(bm, geom=bm.verts[:]+bm.edges[:]+bm.faces[:], plane_co=(c, 0, 0) if ax == 0 else (0, c, 0), plane_no=(1, 0, 0) if ax == 0 else (0, 1, 0), dist=1e-5)
        bmesh.ops.triangulate(bm, faces=bm.faces[:]); bm.normal_update()
        for f in bm.faces:
            q = [v.co for v in f.verts]; q = q[::-1] if f.normal.z < 0 else q; q = q[::-1] if flip else q
            p3 = [fn(c.x, c.y) for c in q]
            s.flat(p3, sw, **k) if sw else s.face(p3, [uv(c.x, c.y) for c in q], **k)
        bm.free()
at = lambda d: (lambda s, b: skin(s, b, d))
LENS = []                                                            # (id, group, side, position, colour, corners) from LOD0
def lens(B, sid, grp, col, q, s0, s1, b0, b1, pos, sw, log, d=.010, splits=()):
    bs = [b0]+[c for c in splits if b0 < c < b1]+[b1]; pts = []
    B.new()
    for a, c in zip(bs, bs[1:]):
        r = [(s0, q*a), (s1, q*a), (s1, q*c), (s0, q*c)]; r = r[::-1] if q > 0 else r; p = [skin(*v, d) for v in r]; pts += p; B.flat(p, sw, surf=sid)
    if log: LENS.append((sid, grp, "left" if q > 0 else "right", pos, col, pts))
KS = {0: [0, 2, 4, 5, 7, 9, 11, 13, 14, 15, 16, 17, 18, 20, 21, 22, 23, 24, 26, 27], 1: [0, 2, 5, 7, 9, 11, 14, 16, 18, 21, 23, 25, 27], 2: [0, 2, 7, 11, 14, 17, 21, 23, 25, 27], 3: [0, 2, 7, 11, 15, 21, 25]}
def tier(lod):
    B = Body(); near = lod < 2; ks = [S[k] for k in KS[lod]]
    if lod == 3: ks[-1] = SMAX
    ks = sorted(set(ks)); bc = {0: [.5, .912, .955, .985], 1: [.6, .912, .97], 2: [], 3: []}[lod]
    nr = 3 if lod == 0 else 1; ln = lambda l: l if lod == 0 else None
    def bend(s, b, d=0):
        p = skin(s, b, d)
        if lod == 3 and p.y > 2.7: p.y = 2.985
        if lod == 3 and p.y < -2.55: p.y = -2.985 if p.z < .9 else -2.93
        return p
    # skin, split where the paint starts and stops
    wsl = rr(ws0+.02, -.90, ws1, .90, .07, nr) if near else [(ws0+.02, -.86), (ws1, -.86), (ws1, .86), (ws0+.02, .86)]
    rear = [WINr(q, nr) if near else [(T(2.12), min(q*.10, q*.70)), (T(1.42), min(q*.10, q*.70)), (T(1.42), max(q*.10, q*.70)), (T(2.12), max(q*.10, q*.70))] for q in (1, -1)]
    cuts = [(0, s) for s in ks[1:-1]]+[(1, q*c) for c in bc for q in (1, -1)]; st = lambda a, b: [(a, -1), (b, -1), (b, 1), (a, 1)]
    if lod < 3:
        holes = [wsl]+rear if near else []
        B.sheet([st(0, mid)], bend, uk, cuts, True); B.sheet([st(mid, t0+.01)]+holes, bend, uk, cuts, True, paint=255); B.sheet([st(t0+.01, SMAX)], bend, uk, cuts, True)
        d = 0 if near else .03
        B.sheet([wsl], at(d), uk, cuts if near else [(0, s) for s in ks if ws0 < s < ws1], True, sw="glass", surf=32)
        for w in rear: B.sheet([w], at(min(d, .010)), uk, cuts if near else (), True, sw="glass", surf=35)
    else: B.sheet([st(0, SMAX)], bend, uk, cuts, True, paint=255)
    # sides
    ed = [(lambda q: (q.y, q.z))(bend(s, 1)) for s in ks]; e2 = [p for p in ed if p[1] > .41]
    for sg in (1, -1):
        fl = sg < 0; u = us(sg); fn = lambda a, z, d=0, sg=sg: side(a, z, sg, d)
        if near:
            arcs = [[(cy+WX*c, .40) for c in (-1,)]+[(cy+WA*math.cos(a), .35+WA*math.sin(a)) for a in np.linspace(math.pi-.35, .35, 9 if lod == 0 else 5)]+[(cy+WX, .40)] for cy in AX]
            lp = [(e2[0][0], .40)]+arcs[0]+arcs[1]+[(e2[-1][0], .40)]+e2[::-1]; sc = [(1, z) for z in ((1.0, 1.5, 2.0) if lod == 0 else (1.4,))]+[(0, y) for y in ((-2.4, -1.9) if lod == 0 else (-2.0,))]
            fw = FW if lod == 0 else [(-1.68, 1.40), (-.56, 1.40), (-.56, 2.15), (-1.08, 2.15), (-1.68, 1.49)]; w2 = [rr(-.16, 1.42, .68, 2.06, .08, nr), rr(1.12, 1.42, 1.80, 2.06, .08, nr)]
            B.new(); B.sheet([lp, fw]+w2, fn, u, sc, fl, paint=255); B.sheet([fw], fn, u, sc, fl, sw="glass", surf=33)
            for w in w2: B.sheet([w], fn, u, sc, fl, sw="glass", surf=38)
        else:
            lp = [(e2[0][0], .40), (e2[-1][0], .40)]+e2[::-1] if lod == 2 else ed[::-1]
            B.new(); B.sheet([lp], fn, u, (), fl, paint=255)
            if lod == 2:
                B.sheet([[(-1.68, 1.40), (-.56, 1.40), (-.56, 2.15), (-1.08, 2.15), (-1.68, 1.49)]], lambda a, z, f=fn: f(a, z, .012), u, (), fl, sw="glass", surf=33)
                for a, b in ((-.16, .68), (1.12, 1.80)): B.sheet([[(a, 1.42), (b, 1.42), (b, 2.06), (a, 2.06)]], lambda y, z, f=fn: f(y, z, .012), u, (), fl, sw="glass", surf=38)
    # bumper lip sets the front of the plan box in every tier
    if lod < 3: B.new(); B.box((-.50, -2.985, .44), (.50, -2.93, .58), "trim", "k")
    # lamps: the same faces on every tier that has them
    if lod < 3:
        for q in (1, -1):
            L_ = lambda *a, **k: lens(B, *a, log=lod == 0, **k); side_ = 4 if q > 0 else 5; gi = "indicator_left" if q > 0 else "indicator_right"
            L_(8, "high_beam", "white", q, gr0+.10, gr0+.23, .60, .74, "front", "l_white"); L_(7, "low_beam", "white", q, gr0+.10, gr0+.23, .77, .905, "front", "l_white")
            L_(9, "daytime", "white", q, gr0+.045, gr0+.078, .61, .905, "front", "l_white"); L_(side_, gi, "amber", q, gr1-.02, gr1+.03, .66, .905, "front", "l_amber")
            if near: L_(10, "fog_front", "white", q, low+.05, low+.12, .66, .84, "front", "l_white")
            sp = dict(splits=(.915, .955)) if near else {}; b1 = .982 if near else .91
            for sid, g_, col, z0, z1, sw in ((3, "tail_brake", "red", 1.60, 1.36, "l_red"), (side_, gi, "amber", 1.35, 1.20, "l_amber"), (6, "reverse", "white", 1.19, 1.12, "l_white"), (11, "fog_rear", "red", 1.11, 1.0, "l_red")):
                if near or sid != 11: L_(sid, g_, col, q, T(z0), T(z1), .85, b1, "rear", sw, **sp)
    # light bars
    zr = lambda y: prof(s_at(y=y, lo=S[15], hi=S[21])).z; bid = dict(surf=13) if BLUE_OK and lod < 3 else {}
    for y0, y1, w in ((-.92, -.66, .74), (2.42, 2.62, .60)):
        z = max(zr(y0), zr(y1))-.03; B.new()
        if lod == 3 and y0 > 0: continue
        if near:
            B.box((-w, y0+.02, z), (w, y1-.02, z+.065), "trim", "b"); B.box((-.20, y0, z+.065), (.20, y1, z+.195), "trim", "b")
            for sg in (1, -1): a, c = sorted((sg*.21, sg*w)); B.box((a, y0, z+.065), (c, y1, z+.18), "blue", "b" if lod else "", **bid)
            B.box((-w, y0+.015, z+.18), (w, y1-.015, z+.195), "trim", "b") if lod == 0 else None
        else: B.box((-w, y0, z), (w, y1, z+.18), "blue", "b" if lod == 2 else "bri", **bid)
    # mirrors
    if lod < 3:
        for sg in (1, -1):
            mx = half(-1.62, 1.5); cx, cz = sg*(mx+.1425), 1.64; B.new()
            if lod == 0:
                O = lambda k, y, r: [V((cx+a*k, y, cz+c*(1-(1-k)*.55))) for a, c in rr(-.0825, -.17, .0825, .17, r, 2)]
                rows = [O(.45, -1.75, .03), O(.88, -1.725, .05), O(1, -1.685, .055), O(1, -1.63, .055)]
                for P, Q in zip(rows, rows[1:]):
                    for k in range(len(P)): n = (k+1) % len(P); B.flat([P[k], P[n], Q[n], Q[k]], "trim")
                B.flat(rows[0][::-1], "trim"); B.flat(rows[-1][::-1][::-1], "mirror")
                for z in (1.50, 1.66): a, c = sorted((sg*(mx-.03), sg*(mx+.08))); B.box((a, -1.68, z), (c, -1.64, z+.04), "trim", "ri"[::-1])
            else: a, c = sorted((sg*(mx-.02 if lod == 1 else mx+.06), sg*(mx+.225))); B.box((a, -1.735, cz-.17), (c, -1.63, cz+.17), "trim")
    # number plates, on flat ground of their own
    if near:
        x, y, w, h = PLATE; uvp = [(x/SZ, y/SZ), ((x+w)/SZ, y/SZ), ((x+w)/SZ, (y+h)/SZ), (x/SZ, (y+h)/SZ)]; B.new()
        for c, yaw in ((V((0, -2.9885, .51)), 1), (skin(T(.76), .45, .006), -1)): B.face([c+V((a*yaw, 0, b)) for a, b in ((-.26, -.055), (.26, -.055), (.26, .055), (-.26, .055))], uvp)
    # underside, sills and wheel housings
    B.new()
    if near:
        B.box((-.53, -2.90, .27), (.53, 2.93, .42), "seal", "t" if lod else "t")
        for sg in (1, -1):
            for y0, y1 in ((-1.50, 1.26), (2.16, 2.92)): a, c = sorted((sg*.53, sg*1.0)); B.box((a, y0, .28), (c, y1, .41), "trim", "t")
            for cy in AX:
                n = 6 if lod == 0 else 4; A = np.linspace(-.1, math.pi+.1, n+1); r = .455; xi, xo = sg*.53, sg*1.0; P = lambda x, a: V((x, cy+r*math.cos(a), .35+r*math.sin(a)))
                for a, c in zip(A, A[1:]): q = [P(xi, a), P(xo, a), P(xo, c), P(xi, c)]; B.flat(q if sg < 0 else q[::-1], "seal")
                q = [P(xi, a) for a in A]; B.flat(q if sg > 0 else q[::-1], "seal")
    elif lod == 2: B.flat([V(p) for p in ((-.95, -2.90, .30), (-.95, 2.93, .30), (.95, 2.93, .30), (.95, -2.90, .30))], "seal")
    # wheels
    t = .1175
    for ax, cy in enumerate(AX):
        for sg in (1, -1):
            part = 1+ax*2+(sg < 0); c = V((sg*.86, cy, .35)); B.new(); x, y, w, h = DISC
            if lod == 3: a = 1.002 if True else 0; q = [V((sg*1.0, cy+d*.33, z)) for d, z in ((-1, 0), (1, 0), (1, .42), (-1, .42))]; B.flat(q if sg > 0 else q[::-1], "tyre"); continue
            n = {0: 16, 1: 10, 2: 8}[lod]; a0 = -math.pi/2+(math.pi/8 if lod == 2 else 0); r0 = .35 if lod < 2 else .35/math.cos(math.pi/8)
            rows = {0: [(-t, 0), (-t, .325), (-t*.8, r0), (t*.8, r0), (t, .325), (t-.01, .222), (t-.05, .19), (t-.015, .06), (t-.015, 0)], 1: [(-t, 0), (-t, r0), (t, r0), (t-.02, .22), (t-.02, 0)], 2: [(-t, r0), (t+.03, r0), (t+.03, 0)]}[lod]
            pt = lambda o, r, k: c+V((sg*o, r*math.cos(a0+2*math.pi*k/n), r*math.sin(a0+2*math.pi*k/n)))
            for i, ((o0, r_0), (o1, r_1)) in enumerate(zip(rows, rows[1:])):
                face_ = o0 > 0 and (o1 > 0) and not (r_0 == r_1)
                for k in range(n):
                    q = [(o0, r_0, k), (o1, r_1, k), (o1, r_1, k+1), (o0, r_0, k+1)]
                    if r_1 == 0: q = [q[0], q[1], q[3]]
                    elif r_0 == 0: q = [q[0], q[1], q[2]]
                    q = q[::-1] if sg > 0 else q; p = [pt(*v) for v in q]; kw = dict(part=part) if near else {}
                    if face_: B.face(p, [((x+w/2+(v[1]*math.cos(a0+2*math.pi*v[2]/n))/.36*w/2)/SZ, (y+h/2+(v[1]*math.sin(a0+2*math.pi*v[2]/n))/.36*h/2)/SZ) for v in q], **kw)
                    else: B.flat(p, "tyre", **kw)
    return B

# ---------------------------------------------------------------- export: own small GLB writer, ids as exact bytes
def export(B, lod):
    me = bpy.data.meshes.new("%s_LOD%d" % (N, lod)); bmesh.ops.triangulate(B.bm, faces=B.bm.faces[:]); B.bm.normal_update()
    lone = [v for v in B.bm.verts if not v.link_faces]; bmesh.ops.delete(B.bm, geom=lone, context="VERTS"); B.bm.to_mesh(me); me.set_sharp_from_angle(angle=math.radians(35))
    uv = me.uv_layers["UVMap"].data; idv = me.attributes["ids"].data; seen, idx, vv = {}, [], []; small = 0
    for p in me.polygons:
        if p.area < 1e-8: small += 1; continue
        i_ = idv[p.index].value; col = (i_ >> 16, (i_ >> 8) & 255, i_ & 255, 255)
        for l in p.loop_indices:
            c = me.vertices[me.loops[l].vertex_index].co; n = me.corner_normals[l].vector; r = (c.x, c.z, -c.y, n.x, n.z, -n.y, uv[l].uv.x, 1-uv[l].uv.y); k = (tuple(round(q, 6) for q in r), col)
            if k not in seen: seen[k] = len(vv); vv.append((r, col))
            idx.append(seen[k])
    A = np.array([v[0] for v in vv], np.float32); C = np.array([v[1] for v in vv], np.uint8); I = np.array(idx, np.uint16); blobs = [A[:, :3], A[:, 3:6], A[:, 6:8], C, I]; views, buf = [], b""
    for b, tg in zip(blobs, (34962,)*4+(34963,)): d = np.ascontiguousarray(b).tobytes(); views.append(dict(buffer=0, byteOffset=len(buf), byteLength=len(d), target=tg)); buf += d+b"\0"*(-len(d) % 4)
    n = len(A); acc = [dict(bufferView=0, componentType=5126, count=n, type="VEC3", min=[float(q) for q in A[:, :3].min(0)], max=[float(q) for q in A[:, :3].max(0)]), dict(bufferView=1, componentType=5126, count=n, type="VEC3"), dict(bufferView=2, componentType=5126, count=n, type="VEC2"), dict(bufferView=3, componentType=5121, normalized=True, count=n, type="VEC4"), dict(bufferView=4, componentType=5123, count=len(I), type="SCALAR")]
    im = [N+"_emission.png", N+"_normal.png", N+"_orm.png", N+"_albedo_plain.png"]
    j = dict(asset=dict(version="2.0", generator="metrum ambulance build"), scene=0, scenes=[dict(nodes=[0])], nodes=[dict(name=me.name, mesh=0)], meshes=[dict(name=me.name, primitives=[dict(attributes=dict(POSITION=0, NORMAL=1, TEXCOORD_0=2, COLOR_0=3), indices=4, material=0)])],
             materials=[dict(name=N, emissiveFactor=[0, 0, 0], emissiveTexture=dict(index=0), normalTexture=dict(index=1), occlusionTexture=dict(index=2), pbrMetallicRoughness=dict(baseColorTexture=dict(index=3), metallicRoughnessTexture=dict(index=2)))],
             textures=[dict(source=i, sampler=0) for i in range(4)], samplers=[dict(magFilter=9729, minFilter=9987)], images=[dict(uri=f, mimeType="image/png") for f in im], accessors=acc, bufferViews=views, buffers=[dict(byteLength=len(buf))])
    js = json.dumps(j, separators=(",", ":")).encode(); js += b" "*(-len(js) % 4); f = "%s%s_lod%d.glb" % (EX, N, lod)
    open(f, "wb").write(struct.pack("<III", 0x46546C67, 2, 28+len(js)+len(buf))+struct.pack("<II", len(js), 0x4E4F534A)+js+struct.pack("<II", len(buf), 0x004E4942)+buf)
    return me, A[:, :3], C, I.reshape(-1, 3), small
sha = lambda p: hashlib.sha256(open(p, "rb").read()).hexdigest(); r4 = lambda v: [round(float(c), 4) for c in v]
gl_ = lambda p: (p.x, p.z, -p.y)

def check(T_):
    """The documented validator points that can be read from the exported tiers."""
    out = []; ok = lambda c, m: out.append(("ok   " if c else "FAIL ")+m); P0 = T_[0][1]; nm = lambda P, C, m: P[np.isin(np.arange(len(P)), np.unique(m))]
    for lod, (me, P, C, I, small) in enumerate(T_):
        lim = (3500, 1000, 260, 40)[lod]; ok(len(I) <= lim, "LOD%d %d triangles, limit %d" % (lod, len(I), lim)); ok(small == 0, "LOD%d zero-area faces: %d" % (lod, small)); ok(abs(P[:, 1].min()) < 1e-3, "LOD%d lowest point %.4f" % (lod, P[:, 1].min()))
        b = P[np.abs(P[:, 0]) < 1.05]; ok(np.abs(b[:, 2].min()+2.985) < .004 and abs(b[:, 2].max()-2.985) < .004, "LOD%d length %.4f .. %.4f" % (lod, b[:, 2].min(), b[:, 2].max()))
        ok(all((C[t] == C[t[0]]).all() for t in I), "LOD%d ids uniform per triangle" % lod); g = set(C[:, 1].tolist()); r = set(C[:, 0].tolist())
        if lod < 2: ok({3, 4, 5, 6, 7, 8, 9, 32, 33} <= g and r == {0, 1, 2, 3, 4}, "LOD%d ids %s parts %s" % (lod, sorted(g), sorted(r)))
        elif lod == 2: ok(r == {0} and {3, 4, 5, 6, 7, 8, 9, 32, 33} <= g, "LOD2 ids %s" % sorted(g))
        else: ok(g == {0} and r == {0}, "LOD3 no ids")
        # faces pointing inward: seen from the body's middle
        A = P[I]; nr = np.cross(A[:, 1]-A[:, 0], A[:, 2]-A[:, 0]); mid_ = A.mean(1); q = C[I[:, 0]]; paint_ = q[:, 2] == 255; ctr = np.stack([np.zeros(len(I)), np.full(len(I), 1.4), np.clip(mid_[:, 2], -2, 1)], 1)
        s_ = ((mid_-ctr)*nr).sum(1); ok((s_[paint_ | (q[:, 1] > 0)] > 0).all(), "LOD%d painted, lamp and glass faces turned inward: %d" % (lod, int((s_[paint_ | (q[:, 1] > 0)] <= 0).sum())))
        if lod < 2:
            bt = [t for t in I.tolist() if C[t[0], 0] == 0]; tree = BVHTree.FromPolygons([V(p) for p in P.tolist()], bt); worst = 9
            for w in range(1, 5):
                q = P[C[:, 0] == w]; c = np.array([(.86 if w % 2 else -.86), .35, 1.95 if w < 3 else -1.71]); rad = np.hypot(q[:, 1]-c[1], q[:, 2]-c[2]).max(); ok(rad < .355 and np.abs(q[:, 0]-c[0]).max() < .1225, "LOD%d wheel %d radius %.4f half width %.4f" % (lod, w, rad, np.abs(q[:, 0]-c[0]).max()))
                for a in ((0, 35, -35) if w < 3 else (0,)):
                    a = math.radians(a)
                    for p in q: d = p-c; v = V((c[0]+d[0]*math.cos(a)+d[2]*math.sin(a), p[1], c[2]-d[0]*math.sin(a)+d[2]*math.cos(a))); worst = min(worst, tree.find_nearest(v)[3])
            ok(worst >= .010, "LOD%d wheel clearance straight and at 35 degrees: %.1f mm" % (lod, worst*1000))
    return out

def facts(T_):
    P0 = T_[0][1]; C0 = T_[0][2]; I0 = T_[0][3]; lamps = []
    for sid, grp, sd, pos, col, pts in LENS:
        q = [V(gl_(p)) for p in pts]; n = V((0, 0, 0)); ar = 0; ce = V((0, 0, 0))
        for i in range(0, len(q), 4):
            a, b, c, d = q[i:i+4]; m = (c-a).cross(d-b)/2; n += m; ce += (a+b+c+d)/4*m.length; ar += m.length
        n = n.normalized(); ce /= ar; h = V((0, 1, 0)).cross(n).normalized(); u = n.cross(h); ex = lambda ax: 2*max(abs((p-ce).dot(ax)) for p in q)
        lamps.append(dict(group=grp, lamp=sid, side=sd, position=pos, colour=col, centre=r4(ce), facing=r4(n), width_m=round(ex(h), 4), height_m=round(ex(u), 4)))
    lamps.sort(key=lambda l: (l["lamp"], l["position"] != "front", l["side"] != "left")); area = lambda g: round(sum(float(np.linalg.norm(np.cross(P0[t[1]]-P0[t[0]], P0[t[2]]-P0[t[0]])))/2 for t in I0 if C0[t[0], 1] == g), 3)
    head = subprocess.run(["git", "-C", HERE, "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip(); f = lambda n: dict(file=n, sha256=sha(EX+n)); pv = HERE+"/preview.png"
    bx = P0[np.abs(P0[:, 0]) < 1.05]
    d = dict(schema="metrum-model-facts", version=3, kind="vehicle", name=N, path="vehicles/van/"+N, source=dict(commit=head, dirty=True, blender=bpy.app.version_string.split()[0]), license="CC-BY-4.0", bounds=dict(min=r4(P0.min(0)), max=r4(P0.max(0))),
        body=dict([("class", "van"), ("length_m", 5.97), ("width_m", 2.05), ("width_mirrors_m", round(float(P0[:, 0].max()-P0[:, 0].min()), 3)), ("height_m", round(float(P0[:, 1].max()), 3)), ("wheelbase_m", 3.66), ("front_overhang_m", 1.035), ("rear_overhang_m", 1.275), ("ground_clearance_m", .27)]),
        axles=[dict(z=1.95, track_m=1.72, steer=True, twin=False), dict(z=-1.71, track_m=1.72, steer=False, twin=False)],
        wheels=[dict(id="wheel_"+a+"_"+s, part=1+i*2+k, axle=i, side=s, centre=[.86*(1-2*k), .35, (1.95, -1.71)[i]], radius_m=.35, width_m=.235, steer=i == 0) for i, a in enumerate(("front", "rear")) for k, s in enumerate(("left", "right"))],
        attributes=dict(set="COLOR_0", r="part", g="surface", b="paint", version=1), lamps=lamps, glass=[dict(group=g, id=i, area_m2=area(i)) for g, i in (("glass_windscreen", 32), ("glass_front_side", 33), ("glass_rear", 35), ("glass_saloon", 38))],
        cargo=dict(min=[-.90, .62, -2.88], max=[.90, 2.34, .34], door="rear"), doors=[dict(side="left", row="front", centre=[1.025, 0.0, .955], width_m=1.03), dict(side="right", row="front", centre=[-1.025, 0.0, .955], width_m=1.03), dict(side="right", row="cargo", centre=[-1.025, 0.0, -.26], width_m=1.24), dict(side="rear", row="cargo", centre=[0.0, 0.0, -2.985], width_m=1.56)],
        coupling=None, interior=None, lods=[dict(file="%s_lod%d.glb" % (N, i), triangles=len(T_[i][3]), sha256=sha("%s%s_lod%d.glb" % (EX, N, i)), wheel_parts=i < 2, lamp_ids=i < 3, glass_ids=i < 3) for i in range(4)],
        textures=dict(orm=f(N+"_orm.png"), emission=f(N+"_emission.png"), normal=f(N+"_normal.png")), variants=[dict(name="plain", albedo=f(N+"_albedo_plain.png"), paint=True), dict(name="ambulance", albedo=f(N+"_albedo_ambulance.png"), paint=False)], default_variant="plain", preview=dict(file="preview.png", sha256=sha(pv) if os.path.exists(pv) else "0"*64))
    json.dump(d, open(EX+N+".model.json", "w"), indent=2, ensure_ascii=False)

textures(); TI = [export(tier(i), i) for i in range(4)]; rep = check(TI); facts(TI); open(HERE+"/checks.txt", "w").write("\n".join(rep)+"\n"); print("\n".join(rep))
