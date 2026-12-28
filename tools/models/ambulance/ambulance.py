# SPDX-License-Identifier: GPL-3.0-or-later
"""Close-up ambulance, draft 1. Nose at -Y, origin on the ground at the plan centre, 5.95 x 2.05 m."""
import bpy, bmesh, sys, os, math
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE+"/../estate")
from meshkit import *
from mathutils.geometry import delaunay_2d_cdt
OUT = HERE+"/look/"
bpy.ops.wm.read_factory_settings(use_empty=True)
K = dict(noise=0)
yellow = mat("paint_yellow", (226, 186, 28), .28, **K); redp = mat("paint_red", (188, 34, 28), .3, **K)
black = mat("trim_black", (30, 31, 33), .6, **K); seal = mat("seal", (18, 18, 19), .8, **K); tyre = mat("tyre", (26, 26, 27), .9, **K); rim = mat("rim", (150, 153, 156), .35, .8, **K)
lining = mat("lining", (206, 208, 206), .6, **K); floor = mat("floor", (92, 98, 104), .7, **K); seat = mat("seat", (46, 52, 60), .85, **K); blue = mat("beacon_blue", (14, 48, 190), .06, emit=.12, **K)
chrome = mat("alu", (190, 192, 194), .25, .9, **K); mirror = mat("mirror", (200, 205, 210), .03, 1, **K); whitep = mat("white", (232, 232, 228), .5, **K); orange = mat("blanket", (206, 92, 36), .85, **K)
gl = mat("glass_clear", (150, 170, 168), .02, alpha=.12, **K); gf = mat("glass_frosted", (196, 208, 208), .35, alpha=.35, **K)
clear = mat("lens_clear", (235, 240, 242), .02, alpha=.04, **K); lred = mat("lamp_red", (170, 16, 14), .15, emit=.15, **K); amber = mat("lamp_amber", (232, 126, 20), .15, emit=.15, **K); lwhite = mat("lamp_white", (236, 240, 244), .08, emit=.35, **K); refl = mat("lamp_bowl", (150, 154, 160), .3, .25, **K); bowlw = mat("lamp_bowl_white", (226, 230, 234), .2, .3, **K)
# surface ids of the documented numbering, written per face corner beside part and paint
SURF = {}
def tag(m, sid): n = m.copy(); n.name = m.name+"_%d" % sid; SURF[n.name] = sid; return n
PAINT = {"paint_yellow", "paint_red"}

# ---------- outline: nose, bonnet, windscreen, roof, tail (y, z)
PROF = [(-2.90,.27),(-2.955,.34),(-2.965,.50),(-2.955,.66),(-2.93,.72),(-2.925,.80),(-2.90,1.0),(-2.85,1.12),(-2.74,1.20),(-2.50,1.275),(-2.22,1.35),(-2.12,1.40),(-1.72,1.83),(-1.36,2.20),(-1.24,2.30),(-1.08,2.385),(-.85,2.435),(-.4,2.47),(.6,2.49),(1.8,2.485),(2.6,2.46),(2.84,2.43),(2.925,2.37),(2.955,2.28),(2.97,1.6),(2.975,1.0),(2.975,.62),(2.975,.40)]
S = [0]
for a, b in zip(PROF, PROF[1:]): S.append(S[-1]+math.dist(a, b))
def prof(s):
    s = max(0, min(S[-1]-1e-6, s)); i = max(k for k in range(len(S)-1) if S[k] <= s); t = (s-S[i])/(S[i+1]-S[i])
    g = lambda j: PROF[max(0, min(len(PROF)-1, j))]
    p0, p1, p2, p3 = g(i-1), g(i), g(i+1), g(i+2)
    out = []
    for k in (0, 1):
        m1 = (p2[k]-p0[k])*.35; m2 = (p3[k]-p1[k])*.35       # tight tangents keep the edges where they are drawn
        out.append((2*t**3-3*t*t+1)*p1[k]+(t**3-2*t*t+t)*m1+(-2*t**3+3*t*t)*p2[k]+(t**3-t*t)*m2)
    return V((0, *out))
def s_at(y=None, z=None, lo=0, hi=None):
    """Arc position on the outline of a height (nose or tail) or a length (roof)."""
    hi = hi or S[-1]; best = min(range(600), key=lambda i: abs((prof(lo+(hi-lo)*i/599).z-z) if z is not None else (prof(lo+(hi-lo)*i/599).y-y))); return lo+(hi-lo)*best/599
def half(y, z):
    w = 1.025-.105*max(0, (z-1.0)/1.45)**1.7-.02*max(0, (.6-z)/.4)
    if y < -1.9: w -= .13*((-1.9-y)/1.05)**2
    return w
R = .11                                                              # corner radius; do not reuse the name
def shift(s): p = prof(s); return .20*max(0, min(1, (-1.0-p.y)/1.6))      # nose and windscreen curve back toward the sides
def nrm(s): d = prof(s+.01)-prof(s-.01); return V((0, -d.z, d.y)).normalized()  # outward
def skin(s, b, d=0):
    """Point of the nose-roof-tail skin: s along the outline, b across (-1..1), d outward."""
    p = prof(s); n = nrm(s); w = half(p.y+shift(s)-n.y*R, p.z-n.z*R); k = max(0, (abs(b)-(1-R/w))/(R/w)); k = min(k, 1)
    e = R*(1-math.sqrt(max(0, 1-k*k))); q = V((b*w, p.y+shift(s)*b*b, p.z))-n*e
    sd = V((math.copysign(1, b), 0, 0)); a = math.asin(k); return q+(n*math.cos(a)+sd*math.sin(a))*d
def side(y, z, sgn, d=0): return V((sgn*(half(y, z)+d), y, z))
def edge(s0, s1, n):
    """Side outline: where the rounded skin ends."""
    out = []
    for i in range(n+1): s = s0+(s1-s0)*i/n; q = skin(s, 1); out.append((q.y, q.z))
    return out

OBJ = []
ST = (.11, .22); EDGE = (.89, .91, .93, .95, .965, .98, .992)
class Part:
    """A sheet panel cut from flat outlines, bent onto the body and given thickness."""
    def __init__(s, name, pivot=(0,0,0)): s.name, s.bm, s.mats, s.pivot = name, bmesh.new(), [], V(pivot)
    def mi(s, m):
        if m not in s.mats: s.mats.append(m)
        return s.mats.index(m)
    def panel(s, loops, fn, m, thick=.03, step=(.34, .20), stripe=None, back=None, flip=False):
        pts = [V((a, b, 0)) for lp in loops for a, b in lp]; bm = bmesh.new(); vs = [bm.verts.new(p) for p in pts]
        for v in list(bm.verts): bm.verts.remove(v)
        ed, k = [], 0
        for lp in loops: ed += [(k+i, k+(i+1) % len(lp)) for i in range(len(lp))]; k += len(lp)
        cv, _, cf, *_ = delaunay_2d_cdt([V(p[:2]) for p in pts], ed, [], 0, 1e-6)
        inside = lambda x, y, lp: sum((a[1] > y) != (b[1] > y) and x < (b[0]-a[0])*(y-a[1])/(b[1]-a[1])+a[0] for a, b in zip(lp, lp[1:]+lp[:1])) % 2
        vs = [bm.verts.new((*p, 0)) for p in cv]; area = 0
        for t in cf:
            x, y = (sum(cv[i][j] for i in t)/len(t) for j in (0, 1))
            if inside(x, y, loops[0]) and not any(inside(x, y, lp) for lp in loops[1:]): area += bm.faces.new([vs[i] for i in t]).calc_area()
        bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")
        ar = lambda lp: abs(sum(a[0]*b[1]-b[0]*a[1] for a, b in zip(lp, lp[1:]+lp[:1])))/2
        want = ar(loops[0])-sum(ar(lp) for lp in loops[1:])
        if abs(area-want) > 1e-3+.01*want: print("PANEL AREA", s.name, round(area, 4), round(want, 4))
        cuts = []
        for ax in (0, 1):
            lo, hi = min(p[ax] for p in pts), max(p[ax] for p in pts); n = int((hi-lo)/step[ax])
            cuts += [(ax, lo+(hi-lo)*(i+1)/(n+1)) for i in range(n)]
        if stripe: cuts += stripe[0]
        if step in (ST, (.12, .22), (.14, .20)): cuts += [(1, q*c) for q in (1, -1) for c in EDGE]
        for c in cuts:
            if len(c) == 2: co = V((c[1], 0, 0)) if c[0] == 0 else V((0, c[1], 0)); no = V((1, 0, 0)) if c[0] == 0 else V((0, 1, 0))
            else: co, no = V((*c[1], 0)), V((*c[2], 0))
            bmesh.ops.bisect_plane(bm, geom=bm.verts[:]+bm.edges[:]+bm.faces[:], plane_co=co, plane_no=no, dist=1e-5)
        bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-5); bm.normal_update()
        for f in bm.faces:
            if f.normal.z < 0: f.normal_flip()
        fm = {f: s.mi(stripe[1](f.calc_center_median()) if stripe else m) for f in bm.faces}
        bk = s.mi(back or black); vo, vi = {}, {}
        for v in bm.verts: vo[v] = s.bm.verts.new(fn(v.co.x, v.co.y, 0)-s.pivot); vi[v] = s.bm.verts.new(fn(v.co.x, v.co.y, -thick)-s.pivot) if thick else None
        def add(q, i, sm):
            try: f = s.bm.faces.new(q[::-1] if flip else q); f.material_index = i; f.smooth = sm
            except ValueError: pass
        for f in bm.faces:
            q = [vo[v] for v in f.verts]; add(q, fm[f], True)
            if thick: add([vi[v] for v in reversed(f.verts)], bk, True)
        def onhole(e):
            m_ = (e.verts[0].co+e.verts[1].co)/2
            for lp in loops[1:]:
                for p_, q_ in zip(lp, lp[1:]+lp[:1]):
                    P_, D_ = V((*p_, 0)), V((*q_, 0))-V((*p_, 0)); t_ = max(0, min(1, (m_-P_).dot(D_)/max(D_.length_squared, 1e-12)))
                    if (P_+D_*t_-m_).length < 1e-3: return True
        if thick:
            for e in bm.edges:
                if len(e.link_loops) == 1: l = e.link_loops[0]; a, b = l.vert, l.link_loop_next.vert; add([vo[b], vo[a], vi[a], vi[b]], s.mi(seal) if len(loops) > 1 and onhole(e) else fm[l.face], False)
        bm.free(); return s
    def mesh(s, M):
        """Take a Mesh-kit mesh in body space."""
        for f, i in zip(M.f, M.m):
            g = s.bm.faces.new([s.bm.verts.new(V(M.v[k])-s.pivot) for k in f]); g.material_index = s.mi(M.mats[i])
        return s
    def done(s, part=0, smooth_all=False):
        me = bpy.data.meshes.new(s.name); s.bm.normal_update(); s.bm.to_mesh(me)
        for m in s.mats: me.materials.append(m)
        ca = me.color_attributes.new("ids", "FLOAT_COLOR", "CORNER")
        for p in me.polygons:
            n = s.mats[p.material_index].name; g = SURF.get(n, 0); c = (part/255, g/255, 0 if g or n not in PAINT else 1, 1)
            for l in p.loop_indices: ca.data[l].color = c
        o = bpy.data.objects.new(s.name, me); o.location = s.pivot; bpy.context.scene.collection.objects.link(o)
        if smooth_all:
            for p in me.polygons: p.use_smooth = True
        me.set_sharp_from_angle(angle=math.radians(35)); OBJ.append(o); return o

def rr(x0, y0, x1, y1, r=.06, n=6):
    """Rounded rectangle, counter-clockwise."""
    o = []
    for cx, cy, a in ((x1-r, y0+r, -90), (x1-r, y1-r, 0), (x0+r, y1-r, 90), (x0+r, y0+r, 180)): o += [(cx+r*math.cos(math.radians(a+90*i/n)), cy+r*math.sin(math.radians(a+90*i/n))) for i in range(n+1)]
    return o
def rounded(p, r=.05, n=6):
    o = []
    for i, q in enumerate(p):
        a, b, c = V(p[i-1]), V(q), V(p[(i+1) % len(p)]); u, w = (a-b), (c-b); k = min(r, u.length*.45, w.length*.45); A, B = b+u.normalized()*k, b+w.normalized()*k
        for j in range(n+1): t = j/n; z = A*(1-t)**2+b*2*t*(1-t)+B*t*t; o.append((z.x, z.y))
    return o
def grow(p, d):
    """Offset a counter-clockwise loop outward."""
    o = []
    for i, q in enumerate(p):
        e = (V(p[(i+1) % len(p)])-V(p[i-1])).normalized(); o.append((q[0]+e.y*d, q[1]-e.x*d))
    return o

# ---------- livery: red band with slanted strokes behind it
def livery(c):
    y, z = c.x, c.y
    if z < .60 and y < -2.35: return black
    if .92 < z < 1.24 and y > -2.62: return redp
    for k in range(3):
        a = 1.86+.26*k+(z-1.24)*.55
        if z >= 1.24 and a < y < a+.15: return redp
    return yellow
slant = V((.55, -1)).normalized(); slant = V((-1, .55)).normalized()
STR = ([(1, .60), (1, .92), (1, 1.24)]+[(2, (1.86+.26*k+w, 1.24), slant) for k in range(3) for w in (0, .15)], livery)

# ---------- body sides
AX, AR, WR, WA = (-1.95, 1.71), .43, .35, .43
top = edge(s_at(z=.42, hi=S[6]), S[-1], 160)
def arch(cy): return [(cy+WA*math.cos(a), .35+WA*math.sin(a)) for a in [math.radians(x) for x in range(187, -8, -5)]]
WX = math.sqrt(WA*WA-.05**2); cut = lambda cy: [(cy-WX, .40)]+[q for q in arch(cy) if q[1] > .405]+[(cy+WX, .40)]
bottom = [(top[0][0], .40)]+cut(AX[0])+cut(AX[1])
bottom = [(q[0], max(q[1], .40)) for q in bottom]
sideloop = bottom+[(top[-1][0], .40)]+top[::-1][1:]
FD = rounded([(-1.47, .45), (-.44, .45), (-.44, 2.27), (-1.13, 2.27), (-1.80, 1.52), (-1.83, 1.02), (-1.49, .80)], .06)
FW = rounded([(-1.68, 1.40), (-.56, 1.40), (-.56, 2.15), (-1.08, 2.15), (-1.68, 1.49)], .06)
SD = rr(-.36, .45, .88, 2.262, .07); SW = rr(-.16, 1.42, .68, 2.06, .08); QW = rr(1.12, 1.42, 1.80, 2.06, .08)
def flipx(lp): return lp
for sg, nm in ((1, "left"), (-1, "right")):
    fn = lambda a, b, d, sg=sg: side(a, b, sg, d); fl = sg < 0; door = nm == "right"
    b = Part("side_"+nm); holes = [grow(FD, .009), QW]+([rr(-.369, .441, .889, 2.271, .079)] if door else [SW])
    b.panel([sideloop]+holes, fn, yellow, .035, stripe=STR, back=lining, flip=fl)
    b.panel([grow(FD, .014), grow(FD, -.012)], lambda a, z, d, f=fn: f(a, z, d-.028), seal, .006, flip=fl)
    b.panel([rr(-.42, .0, .42, 0.001)] if 0 else [grow(QW, .0)], lambda a, z, d, f=fn: f(a, z, d-.012), tag(gf, 38), .006, back=tag(gf, 38), flip=fl); b.panel([grow(QW, .035), grow(QW, -.010)], lambda a, z, d, f=fn: f(a, z, d+.003), seal, .02, flip=fl)
    if not door: b.panel([SW], lambda a, z, d, f=fn: f(a, z, d-.012), tag(gf, 38), .006, back=tag(gf, 38), flip=fl); b.panel([grow(SW, .035), grow(SW, -.010)], lambda a, z, d, f=fn: f(a, z, d+.003), seal, .02, flip=fl)
    # sill, arch lips, rub strip, side repeater and marker
    b.panel([[(-1.50, .28), (1.26, .28), (1.26, .398), (-1.50, .398)]], lambda a, z, d, f=fn: f(a, z, d-.02), black, .03, flip=fl)
    b.panel([[(2.16, .33), (2.90, .33), (2.90, .398), (2.16, .398)]], lambda a, z, d, f=fn: f(a, z, d-.02), black, .03, flip=fl)
    for cy in AX:
        lip = [(cy+r*math.cos(math.radians(a)), .35+r*math.sin(math.radians(a))) for r, rg in ((WA+.045, range(7, 174, 5)), (WA-.005, range(172, 6, -5))) for a in rg]
        b.panel([lip], lambda a, z, d, f=fn: f(a, z, d+.012), black, .03, flip=fl)
    b.panel([rr(-2.55, 1.00, -2.44, 1.05, .02)], lambda a, z, d, f=fn: f(a, z, d+.008), tag(amber, 4 if sg > 0 else 5), .01, flip=fl)
    # sliding-door rail
    if door: b.panel([[(.92, 1.27), (2.55, 1.27), (2.55, 1.30), (.92, 1.30)]], lambda a, z, d, f=fn: f(a, z, d+.004), black, .01, flip=fl)
    b.done()
    # front door: own part, hinge at its front edge
    fd = Part("door_front_"+nm, (sg*1.0, -1.62, 1.0)); fd.panel([FD, FW], fn, yellow, .045, stripe=STR, back=lining, flip=fl)
    fd.panel([FW], lambda a, z, d, f=fn: f(a, z, d-.014), tag(gl, 33), .005, back=tag(gl, 33), flip=fl); fd.panel([grow(FW, .03), grow(FW, -.010)], lambda a, z, d, f=fn: f(a, z, d+.003), seal, .02, flip=fl)
    fd.panel([rr(-1.40, .52, -.52, 1.28, .08)], lambda a, z, d, f=fn: f(a, z, d-.048), seat, .03, flip=fl)
    h = Mesh("h"); hx = half(-.6, 1.14); cup = sorted((sg*(hx+.004), sg*(hx+.006)))
    h.box((min(sg*(hx+.028), sg*(hx+.045)), -.72, 1.31), (max(sg*(hx+.028), sg*(hx+.045)), -.52, 1.345), black)
    for y in (-.715, -.545): h.box((min(sg*hx, sg*(hx+.03)), y, 1.312), (max(sg*hx, sg*(hx+.03)), y+.02, 1.343), black)
    # mirror: arm, housing, glass facing back
    mx = half(-1.62, 1.5)
    for z in (1.50, 1.66): h.bar((sg*(mx-.04), -1.60, z), (sg*(mx+.10), -1.66, z+.02), .045, black)
    cx, cz = sg*(mx+.1425), 1.64
    ring = lambda k, y, rad: [V((cx+(a*k), y, cz+(c*k if k == 1 else c*(1-(1-k)*.55)))) for a, c in rr(-.0825, -.170, .0825, .170, rad, 8)]
    rows = [ring(.30+.70*math.sin(t*math.pi/2), -1.680-.072*math.cos(t*math.pi/2), .035+.027*t) for t in (0, .15, .3, .45, .6, .75, .88, 1)]+[ring(1, -1.632, .062), ring(.90, -1.626, .052), ring(.89, -1.640, .052)]
    for A, B in zip(rows, rows[1:]):
        for k in range(len(A)): n = (k+1) % len(A); h.face([A[k], A[n], B[n], B[k]], black)
    h.face(rows[0][::-1], black); h.face(rows[-1], seal)
    for z0, z1 in ((-.145, .035), (.050, .145)):                      # main glass and wide-angle glass, facing back
        h.face([V((cx+a, -1.639, cz+c)) for a, c in rr(-.068, z0, .068, z1, .028, 4)][::-1], mirror)
    a = [V((cx+.062*t, -1.7225-.022*(1-t*t), cz+.062)) for t in (-1, -.6, -.2, .2, .6, 1)]
    for p, q in zip(a, a[1:]): h.bar(p, q, .016, tag(amber, 4 if sg > 0 else 5))
    fd.mesh(h); fd.done()
# sliding side door, on the kerb side
sg = -1; fn = lambda a, b, d: side(a, b, -1, d)
sd = Part("door_side_right", (-1.0, .26, 1.0)); sd.panel([SD, SW], fn, yellow, .045, stripe=STR, back=lining, flip=True)
sd.panel([SW], lambda a, z, d: fn(a, z, d-.014), tag(gf, 38), .006, back=tag(gf, 38), flip=True); sd.panel([grow(SW, .035), grow(SW, -.010)], lambda a, z, d: fn(a, z, d+.003), seal, .02, flip=True)
h = Mesh("h"); hx = half(-.2, 1.3); h.box((-hx-.045, -.27, 1.27), (-hx-.028, -.235, 1.40), black)
for z in (1.275, 1.375): h.box((-hx-.03, -.265, z), (-hx, -.24, z+.02), black)
sd.mesh(h); sd.done()

# ---------- skin: bumper, grille, lamps, bonnet, windscreen, roof, tail
b = Part("skin"); sk = lambda off=0: (lambda a, c, d: skin(a, c, d+off))
def strip(z0=None, z1=None, s0=None, s1=None, b0=-1, b1=1): return [(s0, b0), (s1, b0), (s1, b1), (s0, b1)]
F = lambda z: s_at(z=z, hi=S[9]); T = lambda z: s_at(z=z, lo=S[21])
g = .004
low, mid, gr0, gr1 = F(.40), F(.60), F(.76), F(1.05)
fog = lambda s: rr(low+.03, s*.80-.10, low+.11, s*.80+.10, .02) if 0 else None
b.panel([strip(s0=0, s1=low)], sk(), black, .03, ST)
b.panel([strip(s0=low+g, s1=mid-g), rr(low+.03, -.52, mid-.03, .52, .03)], sk(), black, .03, ST)
b.panel([strip(s0=mid, s1=gr0-g)], sk(), yellow, .03, ST)
hl = {q: rounded([(gr0+.02, q*.58), (gr1+.05, q*.56), (gr1+.10, q*.80), (gr1+.06, q*.985), (gr0+.05, q*.985)][::q], .06, 5) for q in (1, -1)}
grille = rr(gr0+.03, -.50, gr1-.02, .50, .05)
hoodS = s_at(y=-2.20, lo=S[7], hi=S[12])
b.panel([strip(s0=gr0+g, s1=hoodS), hl[1], hl[-1], grille], sk(), yellow, .03, ST)
for i in range(4): a = gr0+.055+i*.06; b.panel([[(a, -.50), (a+.026, -.50), (a+.026, .50), (a, .50)]], sk(-.012), black, .03, (.2, .2))
b.panel([grille], sk(-.055), seal, .01, (.2, .2)); b.panel([rr(low+.03, -.52, mid-.03, .52, .03)], sk(-.04), seal, .01, (.2, .2))
for q in (1, -1):                                                    # headlamp: bowl, three lamps behind one clear cover
    b.panel([hl[q]], sk(-.085), black, .01, ST)
    hb = abs(skin(gr0+.165, q, 0).x)
    holes_ = [[(gr0+.165+R_*1.04*math.cos(2*math.pi*k/28), q*at_+R_*1.04/hb*math.sin(2*math.pi*k/28)) for k in range(28)] for at_, R_ in ((.668, .066), (.848, .074))]
    b.panel([grow(hl[q], .002)]+holes_, sk(-.022), refl, .012, ST, back=black)
    for at, lamp_r, m in ((.668, .066, 8), (.848, .074, 7)):
        o_ = skin(gr0+.165, q*at, -.024); ax_ = (skin(gr0+.165, q*at, 0)-skin(gr0+.165, q*at, -.1)).normalized(); ax_ = (ax_+V((0, -1.2, 0))).normalized()
        e1 = ax_.cross(V((0, 0, 1))).normalized(); e2 = e1.cross(ax_); H = Mesh("bowl"); n_ = 28
        rows = [(-.012, 1.10, refl), (.004, 1.12, refl), (.004, 1.0, tag(bowlw, m)), (-.012, .97, tag(bowlw, m)), (-.026, .84, tag(bowlw, m)), (-.038, .62, tag(bowlw, m)), (-.046, .34, tag(bowlw, m)), (-.046, .20, refl), (-.018, .17, refl), (-.012, .0, refl)]
        P_ = lambda d_, k_, j: o_+ax_*d_+(e1*math.cos(2*math.pi*j/n_)+e2*math.sin(2*math.pi*j/n_))*lamp_r*k_
        for (d0, k0, mm), (d1, k1, _) in zip(rows, rows[1:]):
            for j in range(n_):
                f_ = [P_(d0, k0, j), P_(d0, k0, j+1), P_(d1, k1, j+1), P_(d1, k1, j)]; H.face((f_ if k1 > 0 else f_[:3])[::-1], mm)
        L = Part("headlamp_%s_%d" % ("l" if q > 0 else "r", m)); L.mesh(H); bmesh.ops.remove_doubles(L.bm, verts=L.bm.verts, dist=1e-5); L.done(0, True)
    a = sorted((q*.61, q*.95)); b.panel([rr(gr0+.045, a[0], gr0+.075, a[1], .012)], sk(-.014), tag(lwhite, 9), .02, ST)
    a = sorted((q*.70, q*.95)); b.panel([rr(gr1-.0, a[0], gr1+.035, a[1], .015)], sk(-.014), tag(amber, 4 if q > 0 else 5), .02, ST)
    b.panel([hl[q]], sk(-.002), clear, .004, ST, back=clear); b.panel([grow(hl[q], .010), grow(hl[q], -.006)], sk(.004), seal, .025, ST)
    a = sorted((q*.66, q*.84)); b.panel([rr(low+.05, a[0], low+.12, a[1], .025)], sk(.006), tag(lwhite, 10), .02, ST)
    a = sorted((q*.12, q*.30)); b.panel([rr(gr0+.09, a[0], gr0+.14, a[1], .012)], sk(.012), tag(blue, 13), .03, ST)      # grille flashers
ws0, ws1 = s_at(y=-2.12, lo=S[7], hi=S[13]), s_at(y=-1.27, lo=S[10], hi=S[17]); wsl = rr(ws0+.02, -.90, ws1, .90, .07)
b.panel([strip(s0=hoodS+g, s1=ws0-g)], sk(-.012), black, .03, ST)                                       # wiper tray
for q in (1, -1):                                                    # metal under the joint of bonnet, pillar and side
    U = Mesh("joint"); n_ = 40; rows = []
    for i in range(n_+1):
        s_ = hoodS-.12+(ws1-hoodS+.12)*i/n_; e_ = skin(s_, 1)
        rows.append([skin(s_, q*b_, -.016) for b_ in (.86, .92, .96, .985)]+[V((q*(half(e_.y, e_.z-dz)-.016), e_.y+dz*.25, e_.z-dz)) for dz in (.03, .09, .16)])
    for A_, B_ in zip(rows, rows[1:]):
        for k in range(len(A_)-1): f_ = [A_[k], A_[k+1], B_[k+1], B_[k]]; U.face(f_, yellow); U.face(f_[::-1], yellow)
    J = Part("joint_%s" % ("l" if q > 0 else "r")); J.mesh(U); J.done(0, True)
rs = T(2.27); b.panel([strip(s0=ws0, s1=rs-.012), wsl], sk(), yellow, .035, (.12, .22), back=lining)
b.panel([wsl], sk(-.008), tag(gl, 32), .006, (.14, .20), back=tag(gl, 32)); b.panel([grow(wsl, .008), grow(wsl, -.035)], sk(-.003), seal, .012, ST)
t0, t1 = T(.50), T(2.27)                                             # tail: frame with one opening, two doors
dl = [rr(t1+.0, .003, t0, .80, .012), rr(t1, -.80, t0, -.003, .012)]; opening = rr(t1-.009, -.809, t0+.009, .809, .03)
TS = ([(0, T(.92)), (0, T(1.24))], lambda c: redp if T(1.24) < c.x < T(.92) else yellow)
b.panel([strip(s0=rs-.012, s1=S[-1]-.0), opening]+[rr(T(1.62), min(q*.845, q*.985), T(.98), max(q*.845, q*.985), .02) for q in (1, -1)], sk(), yellow, .035, ST, stripe=TS, back=lining)
for q in (1, -1):
    a = sorted((q*.848, q*.982))
    for z0, z1, m in ((1.60, 1.36, tag(lred, 3)), (1.355, 1.20, tag(amber, 4 if q > 0 else 5)), (1.195, 1.12, tag(lwhite, 6)), (1.115, 1.0, tag(lred, 11))):
        b.panel([rr(T(z0), a[0], T(z1), a[1], .012)], sk(.006), m, .04, (.05, .03))
b.done()
WINr = lambda q: rr(T(2.12), min(q*.10, q*.70), T(1.42), max(q*.10, q*.70), .07)
for q, nm in ((1, "left"), (-1, "right")):
    lp = dl[0] if q > 0 else dl[1]; w = WINr(q); hinge = skin(T(1.2), q*.80, -.01); d = Part("door_rear_"+nm, (hinge.x, hinge.y, 0))
    d.panel([lp, w], sk(), yellow, .045, ST, stripe=TS, back=lining); d.panel([w], sk(-.012), tag(gf, 35), .006, ST, back=tag(gf, 35)); d.panel([grow(w, .03), grow(w, -.010)], sk(.003), seal, .02, ST)
    if q > 0: d.panel([rr(t1+.01, -.03, t0-.01, .03, .01)], sk(-.012), seal, .02, ST)      # flap over the joint
    h = Mesh("h")
    for z in (.72, 1.30, 2.18): p = skin(T(z), q*.80); h.box((p.x-.03, p.y-.005, z-.05), (p.x+.03, min(p.y+.028, 2.998), z+.05), black)
    if q < 0:
        p = skin(T(1.32), -.10); h.box((p.x-.02, min(p.y+.028, 2.981), 1.24), (p.x+.015, min(p.y+.045, 2.998), 1.40), black)
        for z in (1.245, 1.375): h.box((p.x-.015, p.y-.002, z), (p.x+.01, min(p.y+.03, 2.982), z+.02), black)
    else: p = skin(T(.80), .45); h.box((p.x-.06, p.y+.0, .84), (p.x+.06, p.y+.02, .865), tag(lwhite, 12))
    d.mesh(h); d.done()

# ---------- underside, arches, step, light bars, wipers
u = Mesh("under"); u.box((-.84, -2.62, .27), (.84, 2.90, .34), black); u.box((-.88, 2.82, .37), (.88, 3.0, .493), black)
for i in range(9): u.box((-.8+i*.18, 2.84, .493), (-.72+i*.18, 2.98, .498), chrome)
def liner(cy, sg):
    A = [math.radians(a) for a in range(-6, 187, 6)]; xi, xo = sg*.60, sg*.955
    for a, c in zip(A, A[1:]):
        p = [(x, cy+.45*math.cos(t), .35+.45*math.sin(t)) for x, t in ((xi, a), (xo, a), (xo, c), (xi, c))]; u.face(p, seal); u.face(p[::-1], seal)
    d = [(xi, cy+.45*math.cos(a), .35+.45*math.sin(a)) for a in A]; u.face(d, seal); u.face(d[::-1], seal)
for cy in AX: liner(cy, 1); liner(cy, -1)
zr = lambda y: prof(s_at(y=y, lo=S[15], hi=S[21])).z
def loft(M, rings, m):
    for A, B in zip(rings, rings[1:]):
        for k in range(len(A)): n = (k+1) % len(A); M.face([A[k], A[n], B[n], B[k]], m)
    M.face(rings[0][::-1], m); M.face(rings[-1], m)
def rbox(M, x0, x1, y0, y1, z0, z1, m, r=.035, e0=0, e1=0):
    """Bar along x with a rounded section; e0, e1 round its ends over that length."""
    cy, cz = (y0+y1)/2, (z0+z1)/2; xs = [(x0, .72 if e0 else 1)]
    if e0: xs += [(x0+e0*f, .72+.28*math.sin(f*math.pi/2)) for f in (.25, .5, .75, 1)]
    if e1: xs += [(x1-e1*f, .72+.28*math.sin(f*math.pi/2)) for f in (1, .75, .5, .25)]
    xs.append((x1, .72 if e1 else 1))
    loft(M, [[V((x, cy+a*k, z0+(c+(z1-z0)/2)*(k*.5+.5))) for a, c in rr(-(y1-y0)/2, -(z1-z0)/2, (y1-y0)/2, (z1-z0)/2, r, 5)] for x, k in xs], m)
def lightbar(y0, y1, w):
    z = max(zr(y0), zr(y1))-.02; m = tag(blue, 13)
    for sg in (1, -1): a, c = sorted((sg*w*.55, sg*w*.75)); u.box((a, y0+.05, z-.03), (c, y1-.05, z+.03), black)
    rbox(u, -w, w, y0, y1, z+.02, z+.065, black, .02, .05, .05); rbox(u, -.20, .20, y0+.012, y1-.012, z+.06, z+.165, black, .04)
    for sg in (1, -1):
        for k in range(3): a, c = sorted((sg*(.205+k*(w-.215)/3), sg*(.205+(k+1)*(w-.215)/3-.008))); end = .06 if k == 2 else 0; rbox(u, a, c, y0+.008, y1-.008, z+.062, z+.162, m, .04, end if sg < 0 else 0, end if sg > 0 else 0)
lightbar(-.92, -.66, .74); lightbar(2.42, 2.62, .60)
for sg in (1, -1):                                                   # scene lamps high on the sides
    for y in (.0, 1.5):
        x = half(y, 2.24); a, c = sorted((sg*(x-.01), sg*(x+.03))); u.box((a, y-.11, 2.33-.10), (c, y+.11, 2.33-.02), black); a, c = sorted((sg*(x+.03), sg*(x+.034))); u.box((a, y-.095, 2.24), (c, y+.095, 2.30), lwhite)
for c0, tip in ((-.62, .08), (.10, .80)):
    A = skin(ws0-.02, c0, .01); B = skin(ws0+.10, (c0+tip)/2, .03); u.bar(A, B, .02, seal); u.bar(skin(ws0+.055, c0+.02, .012), skin(ws0+.075, tip, .012), .016, seal)
Part("fittings").mesh(u).done()

# ---------- wheels
def lathe(M, rows, cx, n=60):
    """rows: (x offset outward, radius, material of the band to the next row)."""
    pt = lambda x, r, k: (cx[3]*(x)+cx[0], cx[1]+r*math.cos(2*math.pi*k/n), cx[2]+r*math.sin(2*math.pi*k/n))
    for (x0, r0, m), (x1, r1, _) in zip(rows, rows[1:]):
        for k in range(n):
            q = [pt(x0, r0, k), pt(x1, r1, k), pt(x1, r1, k+1), pt(x0, r0, k+1)]
            if r1 < 1e-6: q = [q[0], q[1], q[3]]
            elif r0 < 1e-6: q = [q[0], q[1], q[2]]
            M.face(q if cx[3] < 0 else q[::-1], m)
part = 1; WHEELS = []
for ax, cy in enumerate(AX):
    for sg, nm in ((1, "left"), (-1, "right")):
        c = (sg*.86, cy, WR); M = Mesh("w"); t = .1175
        lathe(M, [(-t, 0, seal), (-t, .20, tyre), (-t*1.03, .285, tyre), (-t*1.01, .315, tyre), (-t*.95, .335, tyre), (-t*.84, .346, tyre), (-t*.72, .35, tyre), (-.045, .35, seal), (-.04, .342, seal), (-.03, .342, seal), (-.025, .35, tyre), (.025, .35, seal), (.03, .342, seal), (.04, .342, seal), (.045, .35, tyre), (t*.72, .35, tyre), (t*.84, .346, tyre), (t*.95, .335, tyre), (t*1.01, .315, tyre), (t*1.03, .285, tyre), (t+.002, .245, tyre), (t-.004, .222, rim), (t-.012, .215, rim), (t-.05, .195, rim), (t-.055, .165, rim), (t-.02, .10, rim), (t-.02, .06, black), (t+.01, .055, black), (t+.01, 0, black)], (*c, sg))
        for k in range(10):                                         # vents and bolts
            a = 2*math.pi*k/10; y, z = cy+.150*math.cos(a), WR+.150*math.sin(a); x = c[0]+sg*(t-.040); X = Matrix.Translation((x, y, z)) @ Matrix.Rotation(a, 4, "X"); M.box((-.014, -.022, -.02), (.014, .022, .02), seal, X)
        for k in range(6): a = 2*math.pi*(k+.5)/6; y, z = cy+.082*math.cos(a), WR+.082*math.sin(a); x0, x1 = sorted((c[0]+sg*(t-.03), c[0]+sg*(t-.004))); M.box((x0, y-.012, z-.012), (x1, y+.012, z+.012), chrome)
        P = Part("wheel_%s_%s" % (("front", "rear")[ax], nm), c); P.mesh(M); bmesh.ops.remove_doubles(P.bm, verts=P.bm.verts, dist=1e-5); WHEELS.append(P.done(part, True)); part += 1

# ---------- cab and patient room
I = Mesh("i"); FZ = .62
I.box((-.90, -2.05, .40), (.90, -.40, .52), floor); I.box((-.59, -.34, .50), (.59, 2.88, FZ), floor)
for sg in (1, -1):
    a, c = sorted((sg*.59, sg*.94))
    for y0, y1 in ((-.34, 1.25), (2.17, 2.88)): I.box((a, y0, .50), (c, y1, FZ), floor)
I.box((-.92, -.40, .52), (.92, -.36, 1.45), lining); I.box((-.92, -.40, 2.02), (.90, -.36, 2.36), lining)
for x0, x1 in ((-.92, -.42), (.42, .92)): I.box((x0, -.40, 1.45), (x1, -.36, 2.02), lining)
I.box((-.42, -.385, 1.45), (.42, -.375, 2.02), gl)
glass_d = mat("screen", (22, 30, 38), .1, **K); dash = mat("trim_black_dash", (52, 56, 62), .7, **K)
I.box((-.62, -2.86, .37), (.62, -2.62, .66), black)                    # behind the bumper's openings
DB = Mesh("dash")
def dash_at(x):
    h = .075*math.exp(-((x-.43)/.20)**4); e_ = max(0, (abs(x)-.80)/.09)
    pr = [(-2.12, .96), (-2.12, 1.24), (-2.06, 1.275), (-1.95, 1.285+h*.5), (-1.80, 1.275+h), (-1.735, 1.262+h), (-1.715, 1.235+h), (-1.73, 1.205+h*.2), (-1.755, 1.15), (-1.735, 1.09), (-1.75, 1.00), (-1.82, .95)]
    return [V((x, y, z-.03*e_*e_)) for y, z in pr]
loft(DB, [dash_at(-.89+1.78*i/40) for i in range(41)], dash)
Dp = Part("dash"); Dp.mesh(DB); bmesh.ops.remove_doubles(Dp.bm, verts=Dp.bm.verts, dist=1e-6); bmesh.ops.recalc_face_normals(Dp.bm, faces=Dp.bm.faces); Dp.done(0, True)
I.box((-.14, -1.79, .55), (.14, -1.60, 1.16), black); I.box((-.12, -1.745, 1.10), (.12, -1.728, 1.215), glass_d); I.box((.27, -1.758, 1.17), (.59, -1.738, 1.262), glass_d)
for x in (-.70, -.32, .72): I.box((x-.07, -1.745, 1.125), (x+.07, -1.732, 1.185), seal)       # air vents
I.bar((.43, -1.72, 1.08), (.43, -1.50, 1.17), .05, black)
hub = V((.43, -1.47, 1.18)); ax1 = V((1, 0, 0)); ax2 = V((0, .38, .92)).normalized()
WHEEL_ = [hub+(ax1*math.cos(2*math.pi*j/40)+ax2*math.sin(2*math.pi*j/40))*.195 for j in range(41)]
for a in (0, 180, 270): r = math.radians(a); I.bar(hub, hub+(ax1*math.cos(r)+ax2*math.sin(r))*.19, .03, black)
I.box((.37, -1.51, 1.13), (.49, -1.45, 1.23), black)
C = Mesh("seats")                                                    # soft things: shared corners, smooth
belt = mat("cloth_belt", (24, 25, 27), .9, **K); panelc = mat("seat_panel", (74, 82, 92), .85, **K)
def cushion(w, d, h, m, A, r=.05, top=1.0, crown=.0):
    """A soft block from z 0 to h, w by d, its far end `top` as wide; every edge is round."""
    rows = [(0, .86), (.012, .95), (.035, 1)]+[(h*f, 1) for f in (.25, .5, .75)]+[(h-.035, 1), (h-.012, .95), (h, .84)]
    rings = []
    for z, k in rows:
        t = 1+(top-1)*z/h; rings.append([A @ V((x*k*t, y*k+crown*math.sin(math.pi*z/h)*(1 if y < 0 else 0)*-1, z)) for x, y in rr(-w/2, -d/2, w/2, d/2, r, 5)])
    loft(C, rings, m)
def tubes(path, rad, m, n=12, sq=1.0):
    """A limb along `path` with a radius a point; `sq` flattens it across."""
    path = [V(p) for p in path]; rings = []; side_ = None
    for i, p in enumerate(path):
        way = (path[min(i+1, len(path)-1)]-path[max(i-1, 0)]).normalized(); side_ = way.cross(UP if abs(way.z) < .9 else V((0, 1, 0))).normalized(); up = side_.cross(way)
        rings.append([p+(side_*math.cos(2*math.pi*k/n)+up*sq*math.sin(2*math.pi*k/n))*rad[i] for k in range(n)])
    loft(C, rings, m)
def egg(at, rx, ry, rz, m, n=20, lo=-1.0, hi=1.0, shape=lambda x, y, z: (x, y, z)):
    at = V(at); rows = [lo+(hi-lo)*i/12 for i in range(13)]
    loft(C, [[at+V(shape(rx*math.sqrt(max(1-t*t, .002))*math.cos(2*math.pi*k/n), ry*math.sqrt(max(1-t*t, .002))*math.sin(2*math.pi*k/n), rz*t)) for k in range(n)] for t in rows], m)
def chair(x, y, z, face=1, m=seat):
    B = Matrix.Translation((x, y, z)) @ (Matrix.Identity(4) if face > 0 else Matrix.Rotation(math.pi, 4, "Z"))
    cushion(.40, .50, .15, panelc, B @ Matrix.Translation((0, -.01, .005)), .07)
    for q in (1, -1): cushion(.09, .49, .18, m, B @ Matrix.Translation((q*.215, -.005, 0)) @ Matrix.Rotation(q*.10, 4, "Y"), .04)
    A = B @ Matrix.Translation((0, .25, .10)) @ Matrix.Rotation(-.20, 4, "X")
    cushion(.37, .11, .60, panelc, A, .045, .88, .02)
    for q in (1, -1): cushion(.09, .16, .56, m, A @ Matrix.Translation((q*.205, -.015, 0)) @ Matrix.Rotation(-q*.045, 4, "Y"), .04, .9)
    cushion(.42, .06, .59, m, A @ Matrix.Translation((0, .045, 0)), .028, .9)
    for q in (1, -1): p0 = A @ V((q*.06, .01, .58)); p1 = A @ V((q*.06, .005, .70)); tubes([p0, p1], [.007, .007], chrome, 8)
    cushion(.26, .10, .19, m, A @ Matrix.Translation((0, -.005, .655)), .045, .86)
    I.box((x-.2, y-.2, z-.22), (x+.2, y+.2, z-.02), black); I.box((x-.23, y-.23, z-.04), (x+.23, y+.23, z+.01), black)
    tubes([A @ V((-.24, .02, -.02)), A @ V((-.25, -.03, .06))], [.016, .02], black, 8)              # buckle
chair(.43, -.93, .80); chair(-.43, -.93, .80)
def driver(x, y, z):
    """Sits on the seat whose cushion top is at z, facing -Y, both hands on the wheel."""
    red = mat("cloth_red", (168, 34, 30), .9, **K); navy = mat("cloth_navy", (30, 38, 56), .9, **K); band = mat("cloth_band", (214, 216, 208), .55, **K)
    skinm = mat("skin_tone", (206, 158, 130), .6, **K); hair = mat("cloth_hair", (74, 54, 38), .85, **K); boot = mat("trim_black_boot", (26, 26, 28), .7, **K)
    T_ = lambda dx, dy, dz: V((x+dx, y+dy, z+dz))
    # hips to neck, wide at the shoulders
    torso = [(.02, .12, .165, .125), (.07, .12, .172, .130), (.16, .12, .158, .118), (.28, .135, .165, .118), (.38, .150, .190, .122), (.46, .160, .200, .112), (.52, .165, .165, .090), (.555, .165, .095, .068), (.575, .160, .062, .058)]
    loft(C, [[T_(rx*math.copysign(abs(math.cos(a_))**.8, math.cos(a_)), oy+ry*math.sin(a_), h_) for a_ in [2*math.pi*k/24 for k in range(24)]] for h_, oy, rx, ry in torso], red)
    for h_, oy, rx, ry in ((.20, .124, .165, .122), (.36, .147, .190, .125)):
        loft(C, [[T_((rx+g_)*math.copysign(abs(math.cos(a_))**.8, math.cos(a_)), oy+(ry+g_)*math.sin(a_), h_+dz) for a_ in [2*math.pi*k/24 for k in range(24)]] for dz, g_ in ((0, .001), (.004, .005), (.041, .005), (.045, .001))], band)
    tubes([T_(0, .160, .55), T_(0, .145, .64)], [.056, .052], skinm, 14)
    # head: narrower at the jaw, a brow, a nose, ears, short hair
    def face_(px, py, pz):
        j = max(0, -pz/.12); k = 1-.30*j; f_ = -.012*j if py < 0 else 0
        return (px*k, py*(1-.18*j)+f_, pz)
    H_ = (0, .115, .735)
    egg(T_(*H_), .076, .098, .120, skinm, 24, shape=face_)
    egg(T_(0, .122, .757), .083, .104, .110, hair, 24, lo=.02, shape=lambda px, py, pz: (px, py+(.026 if py < 0 else 0), pz)); egg(T_(0, .160, .735), .078, .070, .085, hair, 20)
    tubes([T_(0, .026, .752), T_(0, .013, .724), T_(0, .024, .712)], [.006, .011, .008], skinm, 10)
    egg(T_(0, .118, .775), .089, .112, .094, navy, 28, lo=.0, shape=lambda px, py, pz: (px, py, pz))      # cap and its peak
    loft(C, [[T_(x_*w_, .030-d_-.028*(1-x_*x_)*(d_/.07), .790-.016*(d_/.07)-.012*x_*x_+t_) for x_, t_ in [(-1+.25*i, 0) for i in range(9)]+[(1-.25*i, .007) for i in range(9)]] for d_, w_ in ((-.03, .078), (.02, .076), (.045, .066), (.062, .050))], navy)
    for q in (1, -1):
        egg(T_(q*.077, .125, .728), .010, .020, .030, skinm, 12); egg(T_(q*.030, .0290, .745), .010, .006, .0045, boot, 10)
        sh = T_(q*.185, .160, .455); el = T_(q*.245, -.075, .275); w_ = V((.43+q*.172, -1.440, 1.235)); mid_ = (sh+el)/2+V((q*.018, .0, 0))
        egg(sh, .068, .068, .070, red, 16); tubes([sh, mid_, el, el+(w_-el)*.45, el+(w_-el)*.86], [.064, .056, .050, .044, .036], red, 14)
        tubes([el+(w_-el)*.52, el+(w_-el)*.64], [.0475, .044], band, 14)
        hd = el+(w_-el)*.97; egg(hd, .036, .044, .036, skinm, 14)
        for t_ in range(4): c_ = w_+V((q*.004, .0, .028-.019*t_)); tubes([c_+V((0, .030, .002)), c_+V((0, -.012, .012)), c_+V((-q*.004, -.022, -.008))], [.0095, .0095, .008], skinm, 8)
        kn = T_(q*.135, -.375, .045); hp = T_(q*.092, .06, .075); an = T_(q*.125, -.520, -.335)
        tubes([hp, (hp+kn)/2+V((0, 0, .012)), kn], [.088, .080, .064], navy, 16); egg(kn, .064, .062, .064, navy, 14); tubes([kn, (kn+an)/2, an], [.060, .054, .044], navy, 14)
        tubes([an+V((0, .05, -.03)), an+V((0, -.02, -.035)), an+V((0, -.12, -.055)), an+V((0, -.18, -.062))], [.040, .046, .042, .026], boot, 12, .8)
    # belt over the left shoulder, on the chest and across the lap
    tubes([T_(.16, .20, .545), T_(.125, .085, .525), T_(.085, .035, .45), T_(.02, .008, .34), T_(-.07, -.004, .22), T_(-.145, .012, .12), T_(-.19, .07, .05)], [.024]*7, belt, 8, .3)
driver(.43, -.93, .955)
axn = ax1.cross(ax2)                                                # the rim of the steering wheel
loft(C, [[hub+(q_-hub)*(1+.0155/.195*math.cos(2*math.pi*k/10))+axn*.0155*math.sin(2*math.pi*k/10) for k in range(10)] for q_ in WHEEL_], black)
# lining, ceiling, cupboards on the driver's side, stretcher in the middle, attendant seat
for sg in (1, -1):
    for y0, y1 in (((-.34, 2.80),) if sg > 0 else ((.95, 2.80),)):
        for z0, z1, d in ((FZ, 1.36, .055), (2.10, 2.30, .085)): x = half(1, z1)-d; a, c = sorted((sg*(x-.015), sg*x)); [I.box((a, p, q), (c, t, z1), lining) for p, t, q in ((y0, 1.25, z0), (1.25, 2.17, max(z0, .82)), (2.17, y1, z0))]
I.box((-.86, -.34, 2.345), (.86, 2.80, 2.36), lining)
for y in (.3, 1.2, 2.1): I.box((-.10, y-.3, 2.335), (.10, y+.3, 2.345), mat("ceiling_lamp", (250, 250, 244), .4, emit=2.5, **K))
for sg in (1, -1):                                                   # boxed wheel wells, hollow
    a, c = sorted((sg*.50, sg*.90)); d, e = sorted((sg*.50, sg*.59))
    I.box((a, 1.20, .81), (c, 2.22, .86), lining); I.box((d, 1.25, FZ), (e, 2.17, .81), lining)
    for y0, y1 in ((1.20, 1.25), (2.17, 2.22)): I.box((a, y0, FZ), (c, y1, .81), lining)
for i, (y0, y1) in enumerate(((-.32, .30), (.32, .94), (.96, 1.58))):
    I.box((.55, y0, FZ), (.90, y1, 1.36), lining)
    for z in (.70, .92, 1.14): I.box((.535, y0+.03, z), (.55, y1-.03, z+.19), whitep); I.box((.52, (y0+y1)/2-.08, z+.14), (.535, (y0+y1)/2+.08, z+.16), chrome)
    I.box((.62, y0, 2.06), (.84, y1, 2.32), gf)
I.box((.60, .02, 1.36), (.84, .30, 1.62), black); I.box((.592, .05, 1.40), (.60, .27, 1.58), glass_d)
I.bar((.0, -.2, 2.28), (.0, 2.7, 2.28), .03, chrome)
L_ = Mesh("inside")
sx = -.12                                                          # stretcher: rails, folding legs, mattress, blanket
for x in (sx-.27, sx+.27): L_.bar((x, .55, 1.02), (x, 2.55, 1.02), .035, chrome); L_.bar((x, .8, .74), (x, 2.3, 1.0), .03, chrome); L_.bar((x, .8, 1.0), (x, 2.3, .74), .03, chrome); L_.bar((x, .7, .74), (x, 2.4, .74), .035, chrome)
for y in (.75, 2.35):
    for x in (sx-.27, sx+.27): L_.box((x-.02, y-.06, FZ), (x+.02, y+.06, FZ+.12), tyre)
L_.box((sx-.26, 1.10, 1.03), (sx+.26, 2.55, 1.13), seat); L_.box((-.26, 0, 0), (.26, .62, .10), seat, Matrix.Translation((sx, 1.10, 1.03)) @ Matrix.Rotation(math.pi-.55, 4, "X") @ Matrix.Translation((0, 0, -.10)))
L_.box((sx-.27, 1.45, 1.12), (sx+.27, 2.5, 1.16), orange); L_.box((sx-.18, .62, 1.36), (sx+.18, .85, 1.44), whitep, )
Part("stretcher_inside").mesh(L_).done()
chair(-.62, 1.55, .92, 1)
Part("interior").mesh(I).done()
S_ = Part("seats"); S_.mesh(C); bmesh.ops.remove_doubles(S_.bm, verts=S_.bm.verts, dist=1e-6); bmesh.ops.recalc_face_normals(S_.bm, faces=S_.bm.faces); S_.done(0, True)

# ---------- lettering, own objects
def fine(me, step=.03):
    """Cut flat letters into small pieces so that they follow the bent body instead of dipping under it."""
    bm = bmesh.new(); bm.from_mesh(me)
    for ax in (0, 1):
        q = [v.co[ax] for v in bm.verts]; c = math.floor(min(q)/step)*step+step
        while c < max(q): bmesh.ops.bisect_plane(bm, geom=bm.verts[:]+bm.edges[:]+bm.faces[:], plane_co=[c if i == ax else 0 for i in range(3)], plane_no=[float(i == ax) for i in range(3)], dist=1e-5); c += step
    bm.to_mesh(me); bm.free()
def decal(body, size, y, z, sg, m, name):
    t = text(body, size, (0, 0, 0), (0, 0, 0), m, 0); t.name = name; bpy.context.view_layer.update()
    me = bpy.data.meshes.new_from_object(t.evaluated_get(bpy.context.evaluated_depsgraph_get())); bpy.data.objects.remove(t)
    fine(me, .06)
    for v in me.vertices: a, c = v.co.x, v.co.y; v.co = side(y+a*sg, z+c, sg, .004)
    if sg < 0: pass
    o = bpy.data.objects.new(name, me); bpy.context.scene.collection.objects.link(o); OBJ.append(o)
for sg, nm in ((1, "left"), (-1, "right")):
    decal("AMBULANSSI", .235 if sg > 0 else .18, .28 if sg > 0 else .26, .995 if sg > 0 else 1.015, sg, whitep, "text_side_"+nm); decal("ELÄ", .15, 2.47, .64, sg, redp, "text_name_"+nm)
bpy.context.view_layer.update(); tx, dr = bpy.data.objects['text_side_right'], bpy.data.objects['door_side_right']; tx.parent = dr; tx.matrix_parent_inverse = dr.matrix_world.inverted()
def front(body, size, s, name, mirrored):
    t = text(body, size, (0, 0, 0), (0, 0, 0), redp, 0); bpy.context.view_layer.update(); me = bpy.data.meshes.new_from_object(t.evaluated_get(bpy.context.evaluated_depsgraph_get())); bpy.data.objects.remove(t)
    fine(me)
    for v in me.vertices: v.co = skin(s+v.co.y, (-1 if mirrored else 1)*v.co.x/.95, .004)
    if mirrored: me.flip_normals()
    o = bpy.data.objects.new(name, me); bpy.context.scene.collection.objects.link(o); OBJ.append(o)
front("AMBULANSSI", .27, gr1+.15, "text_bonnet_mirrored", True)      # reads right in a driver's mirror

# ---------- number plates: own objects, ordinary layout (blue band, FIN, black on white, 520 x 110 mm)
bandm = mat("plate_blue", (24, 62, 150), .4, **K); ink = mat("plate_ink", (16, 16, 18), .5, **K)
def plate(name, at, yaw, parent=None):
    """at: middle of the plate's back; yaw 0 faces the nose side (-Y)."""
    M = Mesh(name); M.box((-.26, -.008, -.055), (.26, 0, .055), whitep); M.box((-.257, -.0088, -.052), (-.215, -.008, .052), bandm); o = M.build(); OBJ.append(o)
    for body, size, x, z, m in (("ELÄ-112", .098, .022, -.036, ink), ("FIN", .020, -.236, -.042, whitep)):
        t = text(body, size, (0, 0, 0), (math.pi/2, 0, 0), m, 0); bpy.context.view_layer.update(); me = bpy.data.meshes.new_from_object(t.evaluated_get(bpy.context.evaluated_depsgraph_get())); bpy.data.objects.remove(t)
        for v in me.vertices: v.co = (v.co.x*(.92 if size > .05 else 1)+x, -.0094, v.co.y+z)
        c = bpy.data.objects.new(name+"_"+("number" if size > .05 else "country"), me); bpy.context.scene.collection.objects.link(c); c.parent = o; OBJ.append(c)
    o.location = at; o.rotation_euler.z = yaw
    if parent: bpy.context.view_layer.update(); w = o.matrix_world.copy(); o.parent = parent; o.matrix_world = w
bpy.context.view_layer.update()
plate("plate_front", skin((low+mid)/2, 0, .022), 0)
plate("plate_rear", skin(T(.76), .45, .004), math.pi, bpy.data.objects["door_rear_left"])

dg = bpy.context.evaluated_depsgraph_get(); tot = {}
for o in OBJ: tot[o.name] = sum(len(p.vertices)-2 for p in o.data.polygons)
print("AMBULANCE TRIS", sum(tot.values()), tot)
P = [o.matrix_world @ V(c) for o in OBJ for c in o.bound_box]; bpy.context.view_layer.update(); P = [o.matrix_world @ V(c) for o in OBJ for c in o.bound_box]
print("BOUNDS", [[round(f(p[i] for p in P), 3) for i in range(3)] for f in (min, max)])
bpy.ops.wm.save_as_mainfile(filepath=HERE+"/ambulance_closeup.blend")

# ---------- stills
g0 = Mesh("ground"); g0.face([(-80,-80,0),(80,-80,0),(80,80,0),(-80,80,0)], mat("asphalt", (92, 93, 95), .9)); g0.build()
q = "--" in sys.argv and sys.argv[sys.argv.index("--")+1:] or ["front", "rear", "side", "drive"]
setup(1600, 1000, 96, sun=(math.radians(48), 0, math.radians(50)))
if "front" in q: shot(OUT+"ambulance_front.jpg", (4.3, -6.6, 1.9), (0, -.35, 1.15), 42)
if "side" in q: shot(OUT+"ambulance_side.jpg", (11.5, 0, 1.5), (0, 0, 1.25), 58)
bpy.data.objects["sun"].rotation_euler.z = math.radians(-150)
if "drive" in q:
    car = HERE+"/../../../godot/bootstrap/mods/vehicles/assets/vehicle.civil.estate_compact/estate_compact_lod0.glb"; e = load(car, (3.4, .4, 0), 0)
    shot(OUT+"ambulance_drive_distance.jpg", (.9, 9.2, 3.0), (1.2, -2, 1.1), 26); e.location.x = 100
if "rear" in q:
    N = bpy.data.objects; N["door_rear_left"].rotation_euler.z = math.radians(-100); N["door_rear_right"].rotation_euler.z = math.radians(100)
    d = N["door_side_right"]; d.location += V((-.075, 1.22, 0))
    shot(OUT+"ambulance_rear_open.jpg", (-2.7, 8.3, 2.05), (-.25, 1.0, 1.2), 42)
