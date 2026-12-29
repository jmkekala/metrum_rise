# SPDX-License-Identifier: GPL-3.0-or-later
"""Close-up of the Estate Compact. Nose at -Y, origin on the ground at the plan centre.
    Blender -b --factory-startup -P estate.py"""
import sys, os
H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, H); sys.dont_write_bytecode = True
from meshkit import *
import bmesh
bpy.ops.wm.read_factory_settings(use_empty=True)
from surface import *
K = dict(noise=0); Vec = V                                 # V is an array of points further down
paint = mat("paint_car", (246, 246, 246), .26, **K); black = mat("trim_black", (30, 31, 33), .6, **K); gloss = mat("frit_black", (12, 13, 14), .42, **K)
seal = mat("seal", (16, 16, 17), .8, **K); dark = mat("seal_dark", (9, 9, 10), .9, **K); tyre = mat("tyre", (26, 26, 27), .9, **K); rim = mat("rim", (206, 207, 208), .3, .22, **K); disc = mat("alu_disc", (120, 122, 124), .4, .6, **K)
lining = mat("lining", (96, 97, 98), .8, **K); head = mat("cloth_head", (176, 174, 168), .9, **K); carpet = mat("cloth_carpet", (34, 35, 37), .95, **K)
seat = mat("seat", (52, 55, 60), .85, **K); panelc = mat("seat_panel", (84, 88, 94), .85, **K); dash = mat("trim_black_dash", (46, 48, 51), .7, **K); screen_m = mat("screen", (18, 24, 30), .1, **K)
chrome = mat("alu", (190, 192, 194), .25, .6, **K); mirror = mat("mirror", (170, 180, 190), .05, .9, **K); whitep = mat("white", (232, 232, 228), .5, **K)
glf = mat("glass_front", (14, 20, 24), .03, alpha=.24, **K); glr = mat("glass_rear", (10, 14, 17), .03, alpha=.40, **K); clear = mat("glass_cover", (40, 44, 46), .03, alpha=.10, **K); redc = mat("glass_cover_red", (120, 12, 10), .03, alpha=.34, **K)
GLASS = {"glass_front": .24, "glass_rear": .40, "glass_cover": .10, "glass_cover_red": .34}
lred = mat("lamp_red", (128, 5, 8), .15, emit=.15, **K); amber = mat("lamp_amber", (222, 96, 8), .15, emit=.15, **K); lwhite = mat("lamp_white", (232, 236, 240), .1, emit=.2, **K)
refl = mat("lamp_bowl", (168, 172, 178), .3, .28, **K); bowlw = mat("lamp_bowl_white", (226, 230, 234), .2, .3, **K); reflexr = mat("lamp_reflex", (120, 12, 10), .2, **K)
def tag(m, sid): n = bpy.data.materials.get(m.name+"_%d" % sid) or m.copy(); n.name = m.name+"_%d" % sid; return n
OBJ = []; COUNT = {}; DOOR = None; DOOR_NAMES = dict(skin="door_back_%s", glass="door_back_glass_%s", trim="door_back_trim_%s")

# ---------- objects from arrays, with the surface's own normals
class Skin:
    def __init__(s, name): s.name, s.V, s.F, s.N, s.M, s.mats, s.k, s.sides, s.D, s.stay, s.force = name, [], [], [], [], [], 0, (1, -1), [], False, None
    def add(s, V, F, N, m, both=True):
        if not len(F): return
        fr = sys._getframe(1); fr = fr.f_back if fr.f_code.co_name != '<module>' else fr; COUNT[fr.f_lineno] = COUNT.get(fr.f_lineno, 0)+len(F)*(len(s.sides) if both else 1)
        for sg in s.sides if both else (1,):               # a pair of materials: the driver's side, the other side
            q_ = m if not isinstance(m, tuple) else m[0 if sg > 0 else 1]
            if q_ not in s.mats: s.mats.append(q_)
            q = np.array([sg, 1, 1]); s.V.append(V*q); s.F.append((F if sg > 0 else F[:, ::-1])+s.k); s.N.append(N*q); s.M += [s.mats.index(q_)]*len(F); s.k += len(V); s.D.append(np.full(len(F), sg*s.force) if s.force is not None else np.where(DOOR(V[F].mean(1)) < 0, sg, 0) if DOOR and not s.stay else np.zeros(len(F), int))
    def done(s):
        V, F, N = map(np.vstack, (s.V, s.F, s.N)); M_, D = np.array(s.M), np.concatenate(s.D)
        for d, nm in ((0, s.name), (1, DOOR_NAMES[s.name] % "left"), (-1, DOOR_NAMES[s.name] % "right")):
            G = F[D == d]
            if not len(G): continue
            used, G = np.unique(G, return_inverse=True); G = G.reshape(-1, 3); me = bpy.data.meshes.new(nm); me.from_pydata(V[used].tolist(), [], G.tolist())
            for m in s.mats: me.materials.append(m)
            me.polygons.foreach_set("material_index", M_[D == d]); me.polygons.foreach_set("use_smooth", [True]*len(G)); me.update(); me.normals_split_custom_set_from_vertices(N[used].tolist())
            assert len(me.polygons) == len(G), nm
            o = bpy.data.objects.new(nm, me); bpy.context.scene.collection.objects.link(o); OBJ.append(o)
def flange(V, F, N, a, b, tuck=0.0):
    """Walls round the edge of a piece from depth `a` to `b` below the surface; `tuck` leans them under."""
    E = rims(F); E = E[~((np.abs(V[E]) [:, :, 0] < 1e-6).all(1))]
    if not len(E): return np.zeros((0, 3)), np.zeros((0, 3), int), np.zeros((0, 3))
    p, q = V[E[:, 0]], V[E[:, 1]]; n0, n1 = N[E[:, 0]], N[E[:, 1]]; out = np.cross(q-p, (n0+n1)/2); out /= np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-9)
    # one wall normal a corner of the outline, so that the edge shades as a bend
    acc = np.zeros_like(V); np.add.at(acc, E[:, 0], out); np.add.at(acc, E[:, 1], out); acc /= np.maximum(np.linalg.norm(acc, axis=1, keepdims=True), 1e-9)
    w0, w1 = acc[E[:, 0]], acc[E[:, 1]]; n = len(E); W = np.vstack([p-n0*a, q-n1*a, q-n1*b-w1*tuck, p-n0*b-w0*tuck]); i = np.arange(n); G = np.vstack([np.stack([i+n, i, i+3*n], 1), np.stack([i+n, i+3*n, i+2*n], 1)])
    return W, G, np.vstack([w0, w1, w1, w0])
def whole(M, least=.0080):
    """`M` without its islands smaller than `least` square metres."""
    V, F = M[0], M[1]; key = np.unique(np.round(V, 5), axis=0, return_inverse=True)[1].ravel(); c = np.arange(key.max()+1); T = key[F]
    while True:
        low = c[T].min(1); n = c.copy(); [np.minimum.at(n, T[:, k], low) for k in range(3)]
        if (n == c).all(): break
        c = n
    a = np.linalg.norm(np.cross(V[F[:, 1]]-V[F[:, 0]], V[F[:, 2]]-V[F[:, 0]]), axis=1)/2; area = np.bincount(c[T[:, 0]], a, len(c)); keep = area[c[T[:, 0]]] >= least
    if keep.all(): return M
    print("ISLANDS dropped", len(set(c[T[:, 0]][~keep])), "area cm2", round(1e4*a[~keep].sum(), 1)); used, G = np.unique(F[keep], return_inverse=True); return (V[used], G.reshape(-1, 3))+tuple(M[2:])
class Sheet:
    """A piece of the body's surface."""
    def __init__(s, M): s.M = M
    def split(s, fn, gap=.0042):
        a = Sheet(cut(s.M, lambda p: fn(p)+gap)); s.M = cut(s.M, lambda p: gap-fn(p)); return a
    def inside(s, fn): return Sheet(cut(s.M, fn))
    def put(s, obj, m, ratio=.3, lift=0.0, thick=.018, wall=None, back=None, round_=.0025):
        V, F = thin(whole(s.M) if m is paint else s.M, ratio); N = normal(V); V = V+N*lift
        if round_ and thick:                                # the rim folds in: a bright line along each joint
            E = rims(F); E = E[~((np.abs(V[E])[:, :, 0] < 1e-6).all(1))]; w = np.unique(E); W, G, Q = flange(V, F, N, 0, round_, -round_*.8)
            if len(G): h = len(Q)//4; mid = .55; ns = np.vstack([N[E[:, 0]], N[E[:, 1]]]); Q = np.vstack([ns, Q[2*h:]*.8+np.vstack([N[E[:, 1]], N[E[:, 0]]])*.35]); Q /= np.linalg.norm(Q, axis=1, keepdims=True); obj.add(W, G, Q, m)
        obj.add(V, F, N, m)
        if thick: W, G, Q = flange(V, F, N, round_, thick); W, G, Q = (shiftrim(V, F, N, round_, thick)) if round_ else (W, G, Q); obj.add(W, G, Q, wall or (dark if m is paint else m))
        if back: obj.add(V-N*thick, F[:, ::-1], -N, back)
        return s
def shiftrim(V, F, N, r, t):
    W, G, Q = flange(V, F, N, r, t); return W+Q*r*.8, G, Q
def finer(M, fn, n=1, margin=.03):
    V, F = cut(M, grown(fn, margin))
    for _ in range(n):
        E = np.sort(np.vstack([F[:, [0, 1]], F[:, [1, 2]], F[:, [2, 0]]]), 1); E, i = np.unique(E, axis=0, return_inverse=True); i = i.reshape(-1); k = len(F); a, b, c = len(V)+i[:k], len(V)+i[k:2*k], len(V)+i[2*k:]
        mid = (V[E[:, 0]]+V[E[:, 1]])/2; c0 = np.abs(mid[:, 0]) < 1e-7; mid = onto(mid, 2); mid[c0, 0] = 0; V = np.vstack([V, mid]); F = np.vstack([np.stack(q, 1) for q in ((F[:, 0], a, c), (F[:, 1], b, a), (F[:, 2], c, b), (a, b, c))])
    return V, F
def pad(obj, src, fn, m, up=.012, ratio=.35, bev=.006, below=.004, fine=0):
    """A moulding that stands on the surface inside fn <= 0, its edge rounded."""
    if fine: src = finer(src, fn, fine)
    """A moulding that stands on the surface inside fn <= 0, its edge rounded."""
    V, F = thin(cut(src, lambda p: fn(p)+bev), ratio)
    if not len(F): return
    N = normal(V); E = rims(F); obj.add(V+N*up, F, N, m); rows = [(up, 0, 0), (up-.3*bev, .7*bev, .75), (up-bev, bev, 1.45), (-below, bev, 1.57)]
    E = E[~((np.abs(V[E])[:, :, 0] < 1e-6).all(1))]; p, q = V[E[:, 0]], V[E[:, 1]]; n0, n1 = N[E[:, 0]], N[E[:, 1]]; out = np.cross(q-p, n0+n1); out /= np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-9)
    acc = np.zeros_like(V); np.add.at(acc, E[:, 0], out); np.add.at(acc, E[:, 1], out); acc /= np.maximum(np.linalg.norm(acc, axis=1, keepdims=True), 1e-9); w0, w1 = acc[E[:, 0]], acc[E[:, 1]]; k = len(E); i = np.arange(k)
    for (h0, o0, a0), (h1, o1, a1) in zip(rows, rows[1:]):
        W = np.vstack([p+n0*h0+w0*o0, q+n1*h0+w1*o0, q+n1*h1+w1*o1, p+n0*h1+w0*o1]); Q = np.vstack([n0*math.cos(a0)+w0*math.sin(a0), n1*math.cos(a0)+w1*math.sin(a0), n1*math.cos(a1)+w1*math.sin(a1), n0*math.cos(a1)+w0*math.sin(a1)])
        obj.add(W, np.vstack([np.stack([i+k, i, i+3*k], 1), np.stack([i+k, i+3*k, i+2*k], 1)]), Q, m)
def line(obj, fn, m, w=.004, up=.002, ratio=.3, only=None, src=None):
    """A thin bead that follows the edge fn = 0."""
    M = src or BODY; V, F = thin(cut(M, fn), ratio); N = normal(V); E = rims(F); E = E[~((np.abs(V[E])[:, :, 0] < 1e-6).all(1))]
    p, q = V[E[:, 0]], V[E[:, 1]]; out = np.cross(q-p, N[E[:, 0]]+N[E[:, 1]]); out /= np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-9); acc = np.zeros_like(V); np.add.at(acc, E[:, 0], out); np.add.at(acc, E[:, 1], out); acc /= np.maximum(np.linalg.norm(acc, axis=1, keepdims=True), 1e-9)
    if only: k = (only(p) <= 0) & (only(q) <= 0); E = E[k]; p, q = p[k], q[k]
    n0, n1, w0, w1 = N[E[:, 0]], N[E[:, 1]], acc[E[:, 0]], acc[E[:, 1]]; k = len(E); i = np.arange(k); rows = [(-w, -.003, -1.3), (-w*.55, up, -.4), (w*.55, up, .4), (w, -.003, 1.3)]
    for (o0, h0, a0), (o1, h1, a1) in zip(rows, rows[1:]):
        W = np.vstack([p+n0*h0+w0*o0, q+n1*h0+w1*o0, q+n1*h1+w1*o1, p+n0*h1+w0*o1]); Q = np.vstack([n0*math.cos(a0)+w0*math.sin(a0), n1*math.cos(a0)+w1*math.sin(a0), n1*math.cos(a1)+w1*math.sin(a1), n0*math.cos(a1)+w0*math.sin(a1)]); obj.add(W, np.vstack([np.stack([i+k, i, i+3*k], 1), np.stack([i+k, i+3*k, i+2*k], 1)]), Q, m)
def pocket(obj, src, fn, depth, wall, floor, ratio=.4, lean=0.0):
    """A recess: walls that look into it and a floor `depth` below the surface."""
    V, F = thin(cut(src, fn), ratio); N = normal(V); W, G, Q = flange(V, F, N, 0, depth, lean); obj.add(W, G[:, ::-1], -Q, wall)
    if floor: obj.add(V-N*depth, F, N, floor)
X, Y, Z = 0, 1, 2
def yz(pts, r=.02): f = poly2(soft(pts, r)); return lambda p: np.where(p[:, 0] > .30, f(p[:, 1], p[:, 2]), 1.0)
def xz(pts, r=.02, back=True): f = poly2(soft(pts, r)); return lambda p: np.where((p[:, 1] > 0) == back, f(np.abs(p[:, 0]), p[:, 2]), 1.0)
uf = lambda p: p[:, 0]+(p[:, 1]-nz(p[:, 2])); ur = lambda p: p[:, 0]+(tz(p[:, 2])-p[:, 1])             # along the nose or tail and round its corner
def uz(pts, u, r=.02, back=True): f = poly2(soft(pts, r)); return lambda p: np.where((p[:, 1] > 0) == back, f(u(p), p[:, 2]), 1.0)
def both(*fs): return lambda p: np.maximum.reduce([f(p) for f in fs])
def either(*fs): return lambda p: np.minimum.reduce([f(p) for f in fs])
def neg(f): return lambda p: -f(p)
def grown(f, d): return lambda p: f(p)-d

BODY = build(.02); FINE = None; full = Sheet(BODY); rest = Sheet(BODY)
print("BODY", len(BODY[1]))
arch = lambda p: np.minimum.reduce([np.where(p[:, 0] > .45, np.hypot(p[:, 1]-a, p[:, 2]-WR)-AR, 1.0) for a in AX])
rest.M = cut(rest.M, neg(arch))

# ---------- outlines
HL = uz([(.362, .632), (.76, .652), (1.165, .700), (1.262, .800), (.95, .800), (.435, .800)], uf, [.02, .03, .03, .03, .03, .025], False)
TL = uz([(.655, .826), (1.02, .850), (1.105, .876), (1.135, 1.000), (.655, .996)], ur, [.012, .04, .03, .03, .012])
GR = xz([(-.4, .632), (.335, .632), (.405, .805), (-.4, .805)], .02, False); GRI = grown(GR, -.018)
LG = xz([(-.5, .255), (.455, .255), (.535, .385), (.30, .385), (.29, .372), (-.5, .372)], .018, False)
FG = xz([(.600, .262), (.700, .262), (.765, .390), (.585, .390)], .02, False)
WSb, WSt = .982, 1.388
SCR = lambda p: np.maximum.reduce([np.where(p[:, 1] < .3, 0, 1)+poly2(soft([(-.7, .90), (.700, .90), (.700, .99), (.640, WSt), (-.7, WSt)], [0, 0, 0, .05, 0]))(p[:, 0], p[:, 2]), -.985+.24*p[:, 0]**2+.012-p[:, 1]])
COWL = lambda p: np.maximum.reduce([p[:, 0]-.690, (-1.055+.24*p[:, 0]**2)-p[:, 1], p[:, 1]-(-.970+.24*p[:, 0]**2), .8-p[:, 2]])
BON = lambda p: np.maximum.reduce([p[:, 0]-(.712+.055*(p[:, 1]+2.0)), nz(.81)+bowf(p[:, 0], .75)+.022-p[:, 1], p[:, 1]-(-1.058+.24*p[:, 0]**2), .72-p[:, 2]])
belt = lambda y: 1.020+.052*np.clip((y+.05)/1.0, -1, 1)-.018*(np.clip(y, -1, 0))**2
ybelt = [(-.80, .967), (-.45, .992), (0, 1.027), (.5, 1.055), (1.0, 1.074), (1.645, 1.080)]
DLO = yz(ybelt+[(1.600, 1.345), (.6, 1.362), (.05, 1.355), (-.12, 1.310)], [.03, .2, .3, .3, .3, .05, .05, .3, .12, .10])
RW = xz([(-.6, 1.052), (.648, 1.052), (.603, 1.325), (-.6, 1.325)], .035)
TG = lambda p: np.maximum(1.5-p[:, 1], np.minimum(poly2([(-.7, .632), (.602, .632), (.602, .83), (.612, .99), (.690, 1.035), (.632, 1.352), (-.7, 1.352)])(p[:, 0], p[:, 2])-.008, 9))
BELT = lambda p: p[:, 2]-np.interp(p[:, 1], [q[0] for q in ybelt], [q[1] for q in ybelt])-.014
FD_ = yz([(-.925, .338), (.200, .338), (.200, 1.50), (-.925, 1.50)], [.05, .02, 0, 0])
RD_ = yz([(.200, .338), (.775, .338), (.862, .56), (.935, .72), (.955, 1.50), (.200, 1.50)], [.02, .05, .12, .12, 0, 0])
FD = both(FD_, BELT); RD = both(RD_, BELT)
WIN2 = lambda p: np.maximum.reduce([DLO(p)-.003, .2005-p[:, 1], p[:, 1]-(.10*(p[:, 2]-1.02))-.9445])
DOOR_ = either(grown(RD, .003), WIN2); DOOR = lambda p: DOOR_(p)
LOW = lambda p: p[:, 2]-np.where(p[:, 1] < -1.5, .248, np.where(p[:, 1] > 1.5, .305, .331))
FB = lambda p: np.maximum(p[:, 1]+1.38, p[:, 2]-.700); RB = lambda p: np.maximum(1.27-p[:, 1], p[:, 2]-.628)

# ---------- skin: each panel leaves the sheet it is cut from
S_ = Skin("skin"); sk = Skin("glass")
trash = rest.split(HL, .002); trash = rest.split(TL, .002); rest.split(GR, 0); rest.split(LG, 0); rest.split(FG, 0)
rest.split(LOW, .002).put(S_, black, .055)
screen_ = rest.split(SCR, .002); cowl = rest.split(COWL, .002); bon = rest.split(BON); dlo = rest.split(DLO, .002)
bon.put(S_, paint, .16); cowl.put(S_, black, .25, lift=-.010)
tg = rest.split(TG); rwin = tg.split(RW, .001)
PLATE = xz([(-.3, .640), (.292, .640), (.292, .772), (-.3, .772)], .018); tg.split(PLATE, 0); pocket(S_, BODY, PLATE, .022, paint, paint, .5)
tg.put(S_, paint, .20, back=lining)
fb = rest.split(FB); rb = rest.split(RB); fb.put(S_, paint, .19); rb.put(S_, paint, .18)
fd = rest.split(FD); rd = rest.split(RD); fd.put(S_, paint, .19); rd.put(S_, paint, .19)
FEN = lambda p: np.maximum.reduce([p[:, 1]+.925, .3-p[:, 2], p[:, 2]-.988]); fen = rest.split(FEN); fen.put(S_, paint, .28)
FUEL = lambda p: np.where((p[:, 0] > .6), poly2(soft([(1.44, .845), (1.585, .845), (1.585, .965), (1.44, .965)], .03))(p[:, 1], p[:, 2]), 1.0)
ROOF = lambda p: np.where(p[:, 2] > 1.2, np.maximum(p[:, 0]-.602, 0*p[:, 1]-1), 1.0); rest.split(ROOF, .001).put(S_, paint, .10, round_=0, thick=.004); rest.put(S_, paint, .19)
# rubber and black under every joint
JOINTS = either(*[(lambda f: lambda p: np.abs(f(p))-.016)(f) for f in (BON, TG, FB, RB, FD, RD, LOW, FEN, TL, HL, SCR, COWL, DLO)])
j = Sheet(cut(cut(BODY, neg(arch)), JOINTS)); j = j.inside(neg(either(grown(HL, -.002), grown(TL, -.002), GR, LG, FG, grown(DLO, -.03), grown(SCR, -.03)))); 
for keep_ in (True, False):                                  # the ring round the door stays on the body, what lies across it goes with the door
    V, F = thin(cut(j.M, neg(grown(DOOR_, -.016)) if keep_ else grown(DOOR_, -.016)), .11); N = normal(V); S_.force = 0 if keep_ else 1; S_.add(V-N*.012, F, N, seal)
S_.force = None

# windscreen: pane, black band behind its edge, rubber
def pane(sheet, fn, band, g, src=None):
    inner = grown(fn, -band); a = sheet.split(inner, 0); V, F = thin(a.M, .12); N = normal(V); sk.add(V-N*.004, F, N, g)
    V, F = thin(sheet.M, .3); N = normal(V); S_.add(V-N*.004, F, N, gloss); W, G, Q = flange(V-N*.004, F, N, 0, .012); S_.add(W, G, Q, gloss); S_.add(V-N*.010, F[:, ::-1], -N, dark)
pane(screen_, SCR, .034, glf)
pane(rwin, RW, .040, glr)
# side windows: panes in black frames, split at the door joints
B0, B1 = .150, .252
def sidewin(a, b, sa, sb): return lambda p: np.maximum.reduce([DLO(p)+.020, (a+sa*(p[:, 2]-1.02))-p[:, 1], p[:, 1]-(b+sb*(p[:, 2]-1.02))])
W1 = sidewin(-.60, B0, 0, .02); W2 = sidewin(B1, .885, .02, .09); W3 = sidewin(1.005, 1.66, .06, 0)
rnd = lambda f, r=.018: (lambda p: f(p))
for w, g in ((W1, glf), (W2, glr), (W3, glr)):
    a = dlo.split(w, 0); V, F = thin(a.M, .15); N = normal(V); sk.add(V-N*.009, F, N, g)
pocket(S_, cut(BODY, DLO), W1, .010, seal, None, .45); pocket(S_, cut(BODY, DLO), W2, .010, seal, None, .45); pocket(S_, cut(BODY, DLO), W3, .010, seal, None, .45)
for lo_, hi_ in ((-9, .200), (.200, .945), (.945, 9)):
    q = Sheet(cut(dlo.M, lambda p, lo_=lo_, hi_=hi_: np.maximum(lo_+.0025*(lo_ > -5)-(p[:, 1]-(.10*(p[:, 2]-1.02) if lo_ > .9 else 0)), (p[:, 1]-(.10*(p[:, 2]-1.02) if hi_ > .9 else 0))-hi_+.0025))); q.put(S_, black, .25, lift=-.003, thick=.02)
# weather strip along the belt, a thin bright line under the glass
line(S_, grown(DLO, -.003), seal, .008, .004, .25)

# ---------- mouldings
def strip(a, b, z0, z1, r=.012): return yz([(a, z0), (b, z0), (b, z1), (a, z1)], r)
DS = cut(BODY, neg(arch))
pad(S_, DS, strip(-.905, .186, .462, .506), black, .013); pad(S_, DS, strip(.214, .758, .462, .506), black, .013)
UF = uz([(.60, .455), (1.42, .455), (1.42, .495), (.60, .495)], uf, .012, False); URs = uz([(.70, .445), (1.62, .445), (1.62, .485), (.70, .485)], ur, .012)
pad(S_, cut(DS, lambda p: p[:, 1]+1.80), UF, black, .013); pad(S_, cut(DS, lambda p: 1.690-p[:, 1]), URs, black, .013)
pad(S_, BODY, xz([(-.2, .789), (.258, .789), (.258, .812), (-.2, .812)], .01), black, .020, .2, .006, .004, 2)      # grip over the plate
for a, b in ((.485, .592),): pad(S_, BODY, uz([(a+.03, .384), (b+.05, .384), (b+.05, .450), (a+.03, .450)], ur, .008), reflexr, .004, .3, .003, .004, 1)
line(S_, lambda p: np.where(p[:, 2] > 1.2, np.maximum(p[:, 0]-.602, -p[:, 1]-.135), 1.0), seal, .006, .0012, .2, lambda p: np.where((p[:, 1] > -.09) & (p[:, 1] < 1.60) & (p[:, 0] > .59), -1, 1))   # roof seams
print("skin done")

# ---------- grille, intake, fog lamps
pocket(S_, BODY, GR, .055, black, dark, .4); line(S_, grown(GR, -.006), black, .010, .006, .25)
BARS = [(GRI, .652+i*.0265, .0080, .004) for i in range(6)]
pocket(S_, BODY, LG, .06, black, dark, .4)
BARS += [(LG, .278+i*.027, .0045, .010) for i in range(4)]
pocket(S_, BODY, FG, .045, black, black, .5)

# ---------- lamps. Tail: a dark tub, coloured cells with ribs between them, a clear cover
pocket(S_, BODY, TL, .050, black, dark, .5)
def cell(fn, m, deep=.016, wall=.030, within=TL):
    s = Sheet(cut(finer(BODY, both(fn, within)), both(fn, grown(within, -.010)))); V, F = thin(s.M, .22)
    if not len(F): return print("EMPTY CELL", m)
    N = normal(V); S_.add(V-N*deep, F, N, m); W, G, Q = flange(V, F, N, deep, wall); S_.add(W, G, Q, m if 0 else black)
zone = lambda u0, u1, z0, z1, k=0: (lambda p: np.maximum.reduce([u0-ur(p), ur(p)-u1, z0-p[:, 2]+k*(ur(p)-.8), p[:, 2]-z1-k*(ur(p)-.8)]))

AMB = (tag(amber, 4), tag(amber, 5))
cell(zone(.6, .738, .917, 1.1), AMB); cell(zone(.6, .738, .7, .908), tag(lwhite, 6))
for z0, z1 in ((.7, .908), (.917, 1.1)): cell(zone(.747, .862, z0, z1, .06), tag(lred, 3)); cell(zone(.869, .985, z0, z1, .06), tag(lred, 3))
cell(zone(.994, 1.2, .7, 1.1), tag(lred, 1))
def cover(fn, m): V, F = thin(cut(BODY, grown(fn, -.003)), .5); N = normal(V); sk.add(V-N*.002, F, N, m); line(S_, grown(fn, -.0025), seal, .005, .0012, .25)
cover(TL, clear); cover(HL, clear)
# headlamp: a bezel with two round bowls, a bright strip below, an amber corner
pocket(S_, BODY, HL, .10, black, dark, .5); cell(lambda p: 1.0-uf(p), AMB, .014, .05, HL)
def lathe(M, rows, o, ax, n=40):
    """rows: (distance along the axis, radius, material of the band to the next row), seen from the axis' end."""
    ax = Vec(ax).normalized(); e1 = ax.cross(Vec((0, 0, 1)) if abs(ax.z) < .9 else Vec((0, 1, 0))).normalized(); e2 = ax.cross(e1); P = lambda d, r, k: Vec(o)+ax*d+(e1*math.cos(2*math.pi*k/n)+e2*math.sin(2*math.pi*k/n))*r
    for (d0, r0, m), (d1, r1, _) in zip(rows, rows[1:]):
        for k in range(n):
            q = [P(d0, r0, k), P(d0, r0, k+1), P(d1, r1, k+1), P(d1, r1, k)]
            if r1 < 1e-6: q = q[:3]
            elif r0 < 1e-6: q = [q[0], q[2], q[3]]
            M.face(q, m)
class Kit(Mesh):
    """Parts put together from solids; shared corners, smooth but for real edges."""
    def done(s, at=(0, 0, 0), angle=35, recalc=False):
        if s.name in DOOR_NAMES and not getattr(s, "split_", 0):
            c = np.array([np.mean([tuple(s.v[k]) for k in f], axis=0) for f in s.f]); d = np.where(DOOR(np.abs(c)*[1, 0, 1]+c*[0, 1, 0]) < 0, np.sign(c[:, 0]), 0).astype(int); all_, name = (s.f, s.m), s.name; s.split_ = 1
            for g, nm in ((1, DOOR_NAMES[name] % "left"), (-1, DOOR_NAMES[name] % "right"), (0, name)):
                s.f, s.m, s.name = [f for f, e in zip(all_[0], d) if e == g], [m for m, e in zip(all_[1], d) if e == g], nm; o = s.done(at, angle, recalc)
            return o
        bm = bmesh.new()
        for f, i in zip(s.f, s.m):
            try: g = bm.faces.new([bm.verts.new(Vec(s.v[k])-Vec(at)) for k in f]); g.material_index = i; g.smooth = True
            except ValueError: pass
        bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-5); bmesh.ops.dissolve_degenerate(bm, edges=bm.edges, dist=1e-6)
        if recalc: bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
        me = bpy.data.meshes.new(s.name); bm.to_mesh(me); bm.free()
        for m in s.mats: me.materials.append(m)
        me.set_sharp_from_angle(angle=math.radians(angle)); o = bpy.data.objects.new(s.name, me); o.location = at; bpy.context.scene.collection.objects.link(o); OBJ.append(o); return o
def on(x, y, z): p = onto(np.array([[abs(x), y, z]], float), 8); n = normal(p)[0]; p = p[0]; g = 1 if x >= 0 else -1; return Vec((p[0]*g, p[1], p[2])), Vec((n[0]*g, n[1], n[2]))
LAMPS = Kit("lamps"); holes = []
for x, z, R, m in ((.722, .737, .060, 7), (.552, .733, .056, 8)):
    c, n = on(x, float(nz(z)+bowf(x, z)), z); c0, n0 = np.array(c), np.array(n); holes.append(lambda p, c0=c0, n0=n0, R=R: R*1.02-np.linalg.norm((p-c0)-((p-c0)@n0)[:, None]*n0, axis=1))
    w = tag(bowlw, m)
    for sg in (1, -1):
        c, n = on(sg*x, float(nz(z)+bowf(x, z)), z); lathe(LAMPS, [(-.026, R*1.12, refl), (-.018, R*1.09, refl), (-.018, R*1.0, w), (-.034, R*.93, w), (-.048, R*.76, w), (-.057, R*.50, w), (-.060, R*.27, refl), (-.038, R*.25, refl), (-.031, R*.16, refl), (-.029, 0, refl)], c, n)
LAMPS.done(recalc=False)
bez = Sheet(cut(BODY, both(grown(HL, -.001), lambda p: uf(p)-.992, *holes))); V, F = thin(bez.M, .6); N = normal(V); S_.add(V-N*.026, F, N, refl)
cell2 = lambda fn, m, deep: (lambda V, F: S_.add(V-normal(V)*deep, F, normal(V), m))(*thin(cut(BODY, fn), .7))
pad(S_, BODY, both(grown(HL, -.008), lambda p: np.maximum.reduce([.395-p[:, 0], p[:, 0]-.655, p[:, 2]-.687, .664-p[:, 2]])), tag(lwhite, 9), -.012, .15, .003, .014, 2)
for a, b in ((GR, .0), (HL, .0)): pass
# fuel flap, on the kerb side
S_.sides = (-1,); line(S_, FUEL, seal, .0024, .0005, .3); S_.sides = (1, -1)
# ---------- lining
IN = lambda p: np.maximum.reduce([-.88-p[:, 1], p[:, 1]-1.72, .28-p[:, 2], .010-DLO(p), .004-SCR(p), .004-RW(p), p[:, 1]*0+np.where(p[:, 2] < .9, .5-p[:, 0], -1)])
for fn, m in ((lambda p: p[:, 2]-.96, dash), (lambda p: np.maximum(.945-p[:, 2], p[:, 2]-1.31), lining), (lambda p: 1.285-p[:, 2], head)):
    for part_ in (grown(DOOR_, -.004), neg(grown(DOOR_, .004))):
     V, F = thin(cut(BODY, both(IN, fn, part_)), .10); N = normal(V); S_.add(V-N*(.036 if m is dash else .040 if m is lining else .044), F[:, ::-1], -N, m)
for f, part_ in ((DLO, grown(DOOR_, -.004)), (DLO, neg(grown(DOOR_, .004))), (SCR, lambda p: p[:, 0]*0-1)): V, F = thin(cut(BODY, both(part_, lambda p, f=f: np.abs(f(p)+.002)-.026, lambda p: 1.60-p[:, 1] if 0 else p[:, 1]*0-1)), .18); N = normal(V); S_.add(V-N*.030, F[:, ::-1], -N, lining)
V, F = thin(cut(BODY, both(grown(DOOR_, -.004), neg(arch))), .25); N = normal(V); W, G, Q = flange(V, F, N, .012, .046); S_.add(W, G, Q, dark)
V, F = thin(cut(BODY, grown(DOOR_, .0045)), .25); N = normal(V); W, G, Q = flange(V, F, N, .002, .050); S_.stay = True; S_.add(W, G[:, ::-1], -Q, paint); S_.stay = False
S_.done(); sk.done(); print("BY LINE", sorted(((n, k) for k, n in COUNT.items()), reverse=True)[:24]); print("surface parts", sum(len(q) for q in S_.F), sum(len(q) for q in sk.F))

# ---------- solids
def loft(M, rings, m, cap=True):
    for A, B in zip(rings, rings[1:]):
        for k in range(len(A)): n = (k+1) % len(A); M.face([A[k], A[n], B[n], B[k]], m)
    if cap: M.face(rings[0][::-1], m); M.face(rings[-1], m)
def rr(x0, y0, x1, y1, r=.06, n=6):
    o = []
    for cx, cy, a in ((x1-r, y0+r, -90), (x1-r, y1-r, 0), (x0+r, y1-r, 90), (x0+r, y0+r, 180)): o += [(cx+r*math.cos(math.radians(a+90*i/n)), cy+r*math.sin(math.radians(a+90*i/n))) for i in range(n+1)]
    return o
def tubes(M, path, rad, m, n=12, sq=1.0, flat=None):
    path = [Vec(p) for p in path]; rings = []
    for i, p in enumerate(path):
        way = (path[min(i+1, len(path)-1)]-path[max(i-1, 0)]).normalized(); a = way.cross(UP if abs(way.z) < .9 else Vec((0, 1, 0))).normalized(); up = a.cross(way)
        rings.append([p+(a*math.cos(2*math.pi*k/n)+up*sq*math.sin(2*math.pi*k/n))*rad[i] for k in range(n)])
    loft(M, rings, m)
def egg(M, at, rx, ry, rz, m, n=20, lo=-1.0, hi=1.0, shape=lambda x, y, z: (x, y, z), rows=12):
    at = Vec(at); loft(M, [[at+Vec(shape(rx*math.sqrt(max(1-t*t, .002))*math.cos(2*math.pi*k/n), ry*math.sqrt(max(1-t*t, .002))*math.sin(2*math.pi*k/n), rz*t)) for k in range(n)] for t in [math.sin((lo+(hi-lo)*i/rows)*math.pi/2) for i in range(rows+1)]], m)
def slab(M, x0, x1, y0, y1, z0, z1, m, r=.012, X=None):
    """A box with rounded upright edges and softened top and bottom."""
    e = min(r*.5, (z1-z0)*.3); P = lambda k, z: [(X @ Vec((x, y, z))) if X else Vec((x, y, z)) for x, y in rr(x0+k, y0+k, x1-k, y1-k, r, 3)]
    loft(M, [P(e, z0), P(0, z0+e), P(0, z1-e), P(e, z1)], m)

T = Kit("trim")
nosey = lambda x, z: float(nz(z)+bowf(x, z))
def reach(fn, z): x = np.linspace(0, .7, 400); f = fn(np.stack([x, x*0-2.1, x*0+z], 1)); return float(x[f <= 0].max())
for fn, z, h, d in BARS:                                        # bars across the grille and the intake, their front edge round
    e = reach(fn, z)+.004; loft(T, [[Vec((x, nosey(x, z)+d+a, z+b)) for a, b in ((.030, -h), (.004, -h), (0, -h*.5), (0, h*.5), (.004, h), (.030, h))] for x in [e*(-1+k/8) for k in range(17)]], black)
for k in range(-11, 12):
    x = k*.042; z1 = .382 if abs(x) > .29 else .370
    if abs(x) < .455: loft(T, [[Vec((x+a, nosey(x, z)+.013+b, z)) for a, b in ((-.003, 0), (.003, 0), (.003, .02), (-.003, .02))] for z in (.262, .30, .34, z1)], black)
# spoiler with the high brake lamp
prof = [(1.585, .0015), (1.66, .010), (1.745, .016), (1.800, .012), (1.838, .001), (1.848, -.010), (1.844, -.026), (1.826, -.034), (1.785, -.036), (1.70, -.03)]
rings = []
for i in range(41):
    x = -.612+1.224*i/40; e = min(1, (1-abs(x)/.612)/.05); e = math.sqrt(max(0, 1-(1-e)**2)); q = 1.744; b = -.045*(abs(x)/.6)**2.5
    rings.append([Vec((x, 1.70+(y-1.70)*(.90+.10*e)+b, (float(rc(y)) if y < 1.80 else float(rc(1.80))-(y-1.80)*.10)-.085*x*x+d*(.25+.75*e))) for y, d in prof])
loft(T, rings, paint)
zz = lambda x: float(rc(1.80))-.004-.085*x*x-.0125; L3 = tag(lred, 2)
for a, b, h, d, m in ((-.165, .165, .0125, .8445, black), (-.150, .150, .0085, .8465, L3)):
    loft(T, [[Vec((x, 1+d-.012-.045*(abs(x)/.6)**2.5, zz(x)-h)), Vec((x, 1+d+.004-.045*(abs(x)/.6)**2.5, zz(x)-h)), Vec((x, 1+d+.004-.045*(abs(x)/.6)**2.5, zz(x)+h)), Vec((x, 1+d-.012-.045*(abs(x)/.6)**2.5, zz(x)+h))] for x in [a+(b-a)*k/8 for k in range(9)]], m)
# handles over their cups, rails, aerial
for sg in (1, -1):
    for cy, cz in HANDLES:
        cy += .012; ys = [cy-.098, cy-.090, cy-.075, cy-.04, cy, cy+.04, cy+.070, cy+.082, cy+.088]; off = [-.010, .006, .020, .027, .029, .027, .021, .008, -.010]
        w = [float(wz(cz)+wy(y)) for y in ys]; tubes(T, [(sg*(a+o), y, cz+.004+.02*(y-cy)) for y, a, o in zip(ys, w, off)], [.010, .0125, .0135, .014, .014, .014, .0135, .0125, .010], black, 12, .95)
        egg(T, (sg*(w[-2]+.004), cy+.102, cz+.005), .010, .013, .013, black, 12, rows=5)
    rx = lambda y: sg*(.565-.012*((y-.75)/.85)**2); rz = lambda y: float(rc(y))-.085*.565**2
    ys = [-.075, -.05, .02, .14, .4, .75, 1.1, 1.35, 1.50, 1.575, 1.60]; up = [-.004, .010, .030, .044, .046, .046, .046, .044, .032, .012, -.004]
    tubes(T, [(rx(y), y, min(rz(y)+u, 1.4555)) for y, u in zip(ys, up)], [.012, .0135]+[.0125]*7+[.0135, .012], black, 14, .85)
    for y in (.72,): tubes(T, [(rx(y), y-.0, rz(y)-.01), (rx(y), y, rz(y)+.040)], [.020, .012], black, 10)
fin = [(1.44, 0, .010), (1.47, .012, .016), (1.51, .032, .013), (1.545, .046, .008), (1.565, .050, .004), (1.580, .020, .012), (1.585, 0, .010)]
loft(T, [[Vec((x*w, y0+(1 if 0 else 0)+k*(.05), float(rc(1.50))-.004+h)) for x, k in ((1, 0), (.8, .5), (.4, 1), (-.4, 1), (-.8, .5), (-1, 0), (-.6, -.6), (.6, -.6))] for h, w, y0 in ((0, .026, 1.50), (.012, .020, 1.51), (.028, .011, 1.525), (.044, .005, 1.54), (.050, .002, 1.545))], black)
# mirrors: painted shell, black foot, glass facing back, indicator strip
for sg in (1, -1):
    cx, cz, y1 = sg*.912, 1.030, -.742
    ring = lambda k, y, r, kz=1: [Vec((cx+a*k, y, cz+c*kz)) for a, c in rr(-.096, -.062, .096, .062, r, 6)]
    rows = [ring(.42+.58*math.sin(t*math.pi/2), y1-.012-.105*math.cos(t*math.pi/2), .040, .36+.64*math.sin(t*math.pi/2)) for t in (0, .12, .27, .42, .57, .72, .86, 1)]
    loft(T, rows, paint, False); T.face(rows[0][::-1], paint); r2 = [rows[-1], ring(1, y1, .040), ring(.95, y1+.002, .038, .93)]; loft(T, r2, black, False); r3 = [r2[-1], ring(.92, y1-.010, .036, .90)]; loft(T, r3, black, False); T.face(r3[-1], mirror)
    tubes(T, [(sg*.780, -.800, .968), (sg*.815, -.802, .978), (sg*.850, -.805, .990)], [.040, .032, .030], black, 14, .6)
    loft(T, [[Vec((sg*(.9125+x), y1-.118+dy+.018*(1-(1-abs((x-.045)/.05))) , 1.0234+z)) for dy, z in ((-.0045, -.010), (-.0045, .010), (.03, .010), (.03, -.010))] for x in (0, .02, .045, .07)], AMB[0 if sg > 0 else 1])
    # triangle in the corner of the window that carries it
    c = on(sg*.80, -.74, .995)[0]
# wipers: front pair, one behind
def onscreen(x, z, d): s = 1e-3; y = float(ws(z))+.24*x*x; t = (float(ws(z+s))-float(ws(z)))/s; n = Vec((.48*x, -1, t)).normalized(); return Vec((x, y, z))+n*d
def onback(x, z, d): s = 1e-3; y = float(rw(z))-.045*(abs(x)/.6)**2.5; t = (float(rw(z+s))-float(rw(z)))/s; n = Vec((0, 1, -t)).normalized(); return Vec((x, y, z))+n*d
for px, x0, x1, z1 in ((.50, .56, -.03, 1.050), (-.10, -.06, -.62, 1.052)):
    q = lambda t: onscreen(x0+(x1-x0)*t, .996+(z1-.996)*t-.012*math.sin(t*math.pi), .012); piv = Vec((px+.03, -1.012+.24*px*px, .985)); mid = q(.48)+Vec((0, -.004, .012))
    tubes(T, [piv+Vec((0, 0, -.02)), piv+Vec((0, 0, .014))], [.016, .013], black, 12); tubes(T, [piv+Vec((0, 0, .010)), piv*.6+mid*.4+Vec((0, -.006, .012)), mid], [.0095, .008, .005], black, 8, .6); tubes(T, [q(k/10) for k in range(11)], [.0055]*11, seal, 6, 1.3); tubes(T, [q(k/10)+Vec((0, -.004, .008)) for k in range(1, 10)], [.0045]*9, black, 6)
P0, P1 = onback(.02, 1.078, .016), onback(-.30, 1.100, .016); tubes(T, [onback(.02, 1.078, -.01), onback(.02, 1.078, .026)], [.022, .017], black, 14); tubes(T, [P0, (P0+P1)/2+Vec((0, .008, .004)), P1], [.011, .009, .006], black, 8, .6); tubes(T, [onback(.05-.45*k/8, 1.086+.022*k/8, .007) for k in range(9)], [.006]*9, seal, 6, 1.3)
# exhaust: a hollow pipe; tow eye cap; plates' lamp
lathe(T, [(-.40, .020, disc), (-.10, .022, chrome), (0, .0275, chrome), (.002, .0265, chrome), (-.002, .0245, dark), (-.08, .023, dark), (-.08, 0, dark)], (-.49, 2.205, .196), (0, 1, 0), 24)
for sg in (1, -1):                                              # fog lamps
    c, n = on(sg*.672, float(nz(.326)+bowf(.672, .326)), .326); lathe(T, [(-.040, .046, black), (-.012, .044, black), (-.012, .038, chrome), (-.020, .035, bowlw), (-.028, .022, bowlw), (-.031, 0, bowlw)], c, (n+Vec((0, -.6, 0))).normalized(), 24)
for q in (1, -1): slab(T, *sorted((q*.755, q*.800)), .30, .70, .690, .735, dash); slab(T, *sorted((q*.780, q*.800)), .33, .50, .800, .820, chrome)
T.done(recalc=True)

# ---------- wheels
part = 1; t = WW
for ax, cy in enumerate(AX):
    for sg, nm in ((1, "left"), (-1, "right")):
        c = (sg*WX, cy, WR); M = Kit("wheel_%s_%s" % (("front", "rear")[ax], nm))
        lathe(M, [(-t, 0, dark), (-t, .21, tyre), (-t*1.03, .262, tyre), (-t*1.01, .288, tyre), (-t*.95, .306, tyre), (-t*.86, .3155, tyre), (-t*.74, .32, tyre), (-.040, .32, seal), (-.036, .313, seal), (-.028, .313, seal), (-.024, .32, tyre), (.024, .32, seal), (.028, .313, seal), (.036, .313, seal), (.040, .32, tyre), (t*.74, .32, tyre), (t*.86, .3155, tyre), (t*.95, .306, tyre), (t*1.01, .288, tyre), (t*1.03, .262, tyre), (t*.99, .234, tyre), (t*.94, .227, rim), (t*.93, .221, rim), (t*.88, .213, rim), (t*.70, .206, rim), (0, .200, rim), (-.03, .198, dark), (-.03, .15, dark), (-.03, 0, dark)], c, (sg, 0, 0), 52)
        lathe(M, [(-.012, .142, disc), (.004, .140, disc), (.004, .078, dark), (.02, .070, dark), (.02, 0, dark)], c, (sg, 0, 0), 28)
        X = lambda a: Matrix.Translation(c) @ Matrix.Rotation(a, 4, "X")
        for k in range(6):                                      # broad spokes, a hollow down the middle of each
            for q in (1, -1):
                rings = []
                for r, wd, ins, x in ((.040, .012, .001, .70), (.080, .021, .006, .735), (.135, .018, .010, .79), (.185, .018, .013, .84), (.214, .026, .014, .86)):
                    y0, y1 = ins, ins+wd*1.25; f = t*x; sec = [(f-.026, y0), (f-.026, y1), (f-.006, y1), (f, y1-.004), (f, y0+.004), (f-.005, y0)]; rings.append([X(2*math.pi*k/6) @ Vec((sg*a, q*b, r)) for a, b in sec])
                loft(M, rings, rim)
            rings = [[X(2*math.pi*k/6) @ Vec((sg*a, b, r)) for a, b in ((t*x-.024, -w), (t*x-.024, w), (t*x-.010, w), (t*x-.010, -w))] for r, x, w in ((.05, .71, .008), (.12, .775, .012), (.206, .855, .016))]; loft(M, rings, rim)
        lathe(M, [(t*.50, .060, rim), (t*.72, .060, rim), (t*.76, .054, rim), (t*.76, .034, rim), (t*.70, .031, black), (t*.82, .029, chrome), (t*.84, .024, chrome), (t*.845, 0, chrome)], c, (sg, 0, 0), 28)
        for k in range(5): a = 2*math.pi*(k+.5)/5; lathe(M, [(t*.70, .0075, chrome), (t*.80, .0070, chrome), (t*.80, 0, chrome)], (c[0], c[1]+.044*math.cos(a), c[2]+.044*math.sin(a)), (sg, 0, 0), 8)
        M.done(c, 32, True); part += 1

# ---------- inside
I = Kit("cabin"); slab(I, -.82, .82, -1.02, 1.95, .24, .30, carpet); slab(I, -.76, .76, -1.05, -1.0, .24, .85, dark)
slab(I, -.77, .77, 1.13, 1.84, .925, .945, carpet); slab(I, -.80, .80, 1.06, 1.12, .30, .94, carpet)
for sg in (1, -1): a, c = sorted((sg*.74, sg*.84)); slab(I, a, c, -.70, .10, .62, .68, dash, .02)
def dash_at(x):
    h = .060*math.exp(-((x-.36)/.19)**4); e = max(0, (abs(x)-.65)/.09); pr = [(-1.04, .60), (-1.04, .845), (-1.00, .890), (-.91, .930+h*.5), (-.78, .925+h), (-.715, .915+h), (-.690, .885+h), (-.705, .855+h*.2), (-.725, .80), (-.705, .74), (-.725, .66), (-.80, .60)]
    return [Vec((x, y, z-.03*e*e)) for y, z in pr]
loft(I, [dash_at(-.745+1.49*i/32) for i in range(33)], dash)
slab(I, -.13, .13, -.76, -.62, .30, .84, dash, .03); slab(I, -.11, .11, -.70, .22, .30, .50, dash, .04); slab(I, -.10, .10, -.624, -.612, .70, .81, screen_m, .01); slab(I, .20, .52, -.700, -.682, .845, .925, screen_m, .008)
for x in (-.66, -.20, .20, .66): slab(I, x-.055, x+.055, -.722, -.696, .775, .830, seal, .012)
tubes(I, [(0, -.42, .48), (0, -.43, .60)], [.010, .010], black, 10); egg(I, (0, -.43, .62), .024, .024, .030, black, 14)
hub = Vec((.36, -.565, .735)); ax1 = Vec((1, 0, 0)); ax2 = Vec((0, -.40, .917)).normalized(); axn = ax1.cross(ax2)
tubes(I, [(.36, -.72, .665), hub], [.034, .030], black, 14)
for a in (0, 180, 270): r = math.radians(a); d = ax1*math.cos(r)+ax2*math.sin(r); tubes(I, [hub+d*.03, hub+d*.11-axn*.0, hub+d*.18], [.022, .016, .014], black, 10, .5)
egg(I, hub, .070, .030, .060, black, 20)
loft(I, [[hub+(ax1*math.cos(j)+ax2*math.sin(j))*(.185+.0145*math.cos(2*math.pi*k/10))+axn*.0145*math.sin(2*math.pi*k/10) for k in range(10)] for j in [2*math.pi*i/40 for i in range(41)]], black, False)
slab(I, -.10, .10, -.345, -.325, 1.262, 1.318, black, .02); slab(I, -.092, .092, -.327, -.323, 1.268, 1.312, mirror, .016); tubes(I, [(0, -.35, 1.30), (0, -.32, 1.36)], [.008, .008], black, 8)
C = Kit("soft"); belt_ = mat("cloth_belt", (24, 25, 27), .9, **K)
def cushion(w, d, h, m, A, r=.05, top=1.0, crown=.0):
    rows = [(0, .86), (.012, .95), (.035, 1)]+[(h*f, 1) for f in (.3, .55, .8)]+[(h-.012, .95), (h, .84)]; rows.sort(); rings = []
    for z, k in rows: t_ = 1+(top-1)*z/h; rings.append([A @ Vec((x*k*t_, y*k-(crown*math.sin(math.pi*z/h) if y < 0 else 0), z)) for x, y in rr(-w/2, -d/2, w/2, d/2, r, 3)])
    loft(C, rings, m)
def chair(x, y, z, front=True):
    B = Matrix.Translation((x, y, z)); cushion(.40, .50, .15, panelc, B @ Matrix.Translation((0, -.01, .005)), .07)
    for q in (1, -1): cushion(.09, .49, .18 if front else .155, seat, B @ Matrix.Translation((q*.215, -.005, 0)) @ Matrix.Rotation(q*.10, 4, "Y"), .04)
    A = B @ Matrix.Translation((0, .25, .10)) @ Matrix.Rotation(-.24, 4, "X"); cushion(.37, .11, .58, panelc, A, .045, .88, .02)
    for q in (1, -1): cushion(.09, .16 if front else .12, .54, seat, A @ Matrix.Translation((q*.205, -.015 if front else 0, 0)) @ Matrix.Rotation(-q*.045, 4, "Y"), .04, .9)
    cushion(.42, .06, .57, seat, A @ Matrix.Translation((0, .045, 0)), .028, .9)
    for q in (1, -1): tubes(C, [A @ Vec((q*.06, .01, .56)), A @ Vec((q*.06, .005, .66))], [.007, .007], chrome, 8)
    cushion(.26, .10, .17, seat, A @ Matrix.Translation((0, -.005, .605)), .045, .86)
CZ = .315
chair(.36, -.10, CZ); chair(-.36, -.10, CZ); chair(.38, .80, .335, False); chair(-.38, .80, .335, False)
cushion(.30, .48, .15, panelc, Matrix.Translation((0, .79, .335)), .05); cushion(.30, .12, .52, panelc, Matrix.Translation((0, 1.05, .435)) @ Matrix.Rotation(-.24, 4, "X"), .04)
def driver(x, y, z):
    """Ordinary clothes: a knitted jumper over a shirt, jeans. Faces -Y, both hands on the wheel."""
    top = mat("cloth_jumper", (92, 112, 104), .92, **K); shirt = mat("cloth_collar", (214, 214, 208), .85, **K); jeans = mat("cloth_jeans", (44, 58, 84), .9, **K); skinm = mat("skin_tone", (206, 158, 130), .6, **K); hair = mat("cloth_hair", (78, 56, 38), .85, **K); boot = mat("trim_black_boot", (46, 36, 30), .7, **K)
    T_ = lambda dx, dy, dz: Vec((x+dx, y+dy+.04*max(0, min(dz, .6))/.6, z+dz))
    torso = [(.02, .12, .165, .125), (.07, .12, .172, .130), (.16, .12, .160, .120), (.28, .135, .165, .118), (.38, .150, .188, .120), (.45, .160, .194, .110), (.50, .165, .172, .092), (.535, .165, .120, .075), (.560, .160, .072, .062)]
    loft(C, [[T_(rx*math.copysign(abs(math.cos(a))**.8, math.cos(a)), oy+ry*math.sin(a), h) for a in [2*math.pi*k/24 for k in range(18)]] for h, oy, rx, ry in torso], top)
    loft(C, [[T_(r*math.cos(a), .152+r*.95*math.sin(a), h+(.012*math.sin(a))) for a in [2*math.pi*k/18 for k in range(18)]] for h, r in ((.548, .072), (.572, .066), (.586, .062), (.580, .055))], shirt)
    tubes(C, [T_(0, .160, .55), T_(0, .140, .64)], [.056, .052], skinm, 14); H_ = (0, .115, .725)
    def face_(px, py, pz): j = max(0, -pz/.12); return (px*(1-.30*j), py*(1-.18*j)+(-.012*j if py < 0 else 0), pz)
    egg(C, T_(*H_), .075, .097, .116, skinm, 24, shape=face_, rows=16)
    # short hair: a cap that is higher over the brow and comes down to the nape
    def cap_(px, py, pz): f_ = max(0, -py/.10); return (px, py+.030*f_*(1-pz/.12), pz+.020*f_)
    egg(C, T_(0, .124, .735), .084, .103, .116, hair, 28, lo=.06, shape=cap_, rows=10); egg(C, T_(0, .158, .715), .078, .066, .085, hair, 20)
    tubes(C, [T_(0, .024, .742), T_(0, .010, .714), T_(0, .022, .702)], [.006, .011, .008], skinm, 10)
    for q in (1, -1):
        egg(C, T_(q*.077, .125, .716), .010, .020, .030, skinm, 12, rows=8); egg(C, T_(q*.030, .0270, .735), .010, .006, .0045, boot, 10, rows=6); tubes(C, [T_(q*.014, .022, .750), T_(q*.046, .030, .750)], [.0035, .0025], hair, 6)
        sh = T_(q*.180, .160, .440); el = T_(q*.250, -.075, .235); w = hub+ax1*(q*.172)+ax2*.062-axn*0; mid = (sh+el)/2+Vec((q*.018, 0, 0))
        egg(C, sh, .066, .066, .068, top, 16, rows=8); tubes(C, [sh, mid, el, el+(w-el)*.45, el+(w-el)*.80], [.062, .055, .049, .043, .036], top, 14); tubes(C, [el+(w-el)*.78, el+(w-el)*.92], [.030, .028], skinm, 12)
        egg(C, el+(w-el)*.96+Vec((0, .010, 0)), .034, .042, .034, skinm, 14, rows=8)
        for i in range(4): c = w+ax2*(.028-.019*i); tubes(C, [c+Vec((0, .026, .004)), c+Vec((0, -.014, .010)), c+Vec((-q*.004, -.022, -.008))], [.0095, .0095, .008], skinm, 8)
        kn = T_(q*.150, -.400, .115); hp = T_(q*.092, .06, .070); an = T_(q*.120, -.700, -.110)
        tubes(C, [hp, (hp+kn)/2+Vec((0, 0, .012)), kn], [.088, .078, .062], jeans, 16); egg(C, kn, .062, .060, .062, jeans, 14, rows=8); tubes(C, [kn, (kn+an)/2, an], [.058, .052, .042], jeans, 14)
        tubes(C, [an+Vec((0, .05, -.03)), an+Vec((0, -.04, -.03)), an+Vec((0, -.12, .0)), an+Vec((0, -.18, .03))], [.036, .044, .040, .026], boot, 12, .8)
    tubes(C, [T_(.16, .20, .53), T_(.130, .085, .505), T_(.085, .035, .43), T_(.02, .008, .32), T_(-.07, -.004, .20), T_(-.145, .012, .11), T_(-.19, .07, .05)], [.024]*7, belt_, 8, .3)
driver(.36, -.10, CZ+.155)
C.done(angle=60, recalc=True); I.done(recalc=True)

# ---------- arches, closed on every side
U = Kit("arches"); A = [math.radians(a) for a in range(-20, 201, 10)]
for cy in AX:
    for sg in (1, -1):
        xi, xo, R = sg*.448, None, AR+.006; pt = lambda x, a, r=R: Vec((x if x is not None else sg*(on(.88, cy+r*math.cos(a), max(.21, WR+r*math.sin(a)))[0].x-.010), cy+r*math.cos(a), WR+r*math.sin(a)))
        for a, b in zip(A, A[1:]): q = [pt(xi, a), pt(xo, a), pt(xo, b), pt(xi, b)]; U.face(q if sg > 0 else q[::-1], dark); q = [Vec((xi, cy, WR)), pt(xi, a), pt(xi, b)]; U.face(q if sg > 0 else q[::-1], dark)
o = U.done()

# ---------- number plates (blue band, black on white, 520 x 110 mm)
bandm = mat("plate_blue", (24, 62, 150), .4, **K); ink = mat("plate_ink", (16, 16, 18), .5, **K)
def plate(name, at, n):
    n = Vec(n).normalized(); x = Vec((0, 0, 1)).cross(n).normalized(); X = Matrix((x, n.cross(x), n)).transposed().to_4x4(); X = Matrix.Translation(at) @ X
    M = Kit(name); slab(M, -.268, .268, -.063, .063, -.02, .004, black, .010, X); M.box((-.26, -.055, 0), (.26, .055, .006), whitep, X); M.box((-.257, -.052, .001), (-.217, .052, .0066), bandm, X); M.done(recalc=True)
    for body, size, px, py, m in (("KEV-418", .098, .020, -.036, ink), ("FIN", .020, -.237, -.042, whitep)):
        q = text(body, size, (0, 0, 0), (0, 0, 0), m, 0); q.data.resolution_u = 4; bpy.context.view_layer.update(); me = bpy.data.meshes.new_from_object(q.evaluated_get(bpy.context.evaluated_depsgraph_get())); bpy.data.objects.remove(q)
        for v in me.vertices: v.co = X @ Vec((v.co.x*(.92 if size > .05 else 1)+px, v.co.y+py, .0074))
        o = bpy.data.objects.new(name+"_"+body[:3], me); bpy.context.scene.collection.objects.link(o); OBJ.append(o)
plate("plate_front", (0, -2.237, .455), (0, -1, 0)); zc = .706; sl = float(tz(zc+.05)-tz(zc-.05))/.1; n = Vec((0, 1, -sl)).normalized(); plate("plate_rear", Vec((0, float(tz(zc)), zc))-n*.012, n)

bpy.context.view_layer.update(); tot = {o.name: sum(len(p.vertices)-2 for p in o.data.polygons) for o in OBJ}; print("TRIS", sum(tot.values()), tot)
P = [o.matrix_world @ Vec(c) for o in OBJ for c in o.bound_box]; print("BOUNDS", [[round(f(p[i] for p in P), 3) for i in range(3)] for f in (min, max)])
bpy.ops.wm.save_as_mainfile(filepath=H+"/estate_closeup.blend")
