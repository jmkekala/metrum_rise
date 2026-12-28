# SPDX-License-Identifier: GPL-3.0-or-later
"""Close-up of the rigid box truck the player drives. Metres; nose at -Y, left at +X, origin on the ground at the plan centre.
Outline, wheels and lamps are those of the traffic's rigid_box_18t; the design is our own.
    Blender -b --factory-startup -P truck.py"""
import sys, os, math
H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, H); sys.dont_write_bytecode = True
import bpy; bpy.ops.wm.read_factory_settings(use_empty=True)
from panels import *
from math import pi, radians as rad

# ---------- materials
paint = mat("paint_car", (246, 246, 246), .26); white = mat("paint_white", (226, 228, 226), .45); bump = mat("trim_black_bumper", (58, 60, 63), .62); black = mat("trim_black", (28, 29, 31), .6); gloss = mat("frit_black", (12, 13, 14), .35)
frame_m = mat("steel_frame", (38, 38, 40), .55); iron = mat("steel_iron", (62, 60, 58), .6, .4); galv = mat("alu_galv", (150, 154, 157), .5, .7); alu = mat("alu", (196, 199, 202), .35, .75); alup = mat("alu_profile", (186, 190, 193), .42, .55); chrome = mat("alu_bright", (208, 210, 212), .22, .85); slatm = mat("alu_slat", (206, 209, 211), .40, .35)
rim = mat("rim", (196, 198, 200), .38, .35); tyre = mat("tyre", (26, 26, 27), .9); wall_m = mat("hose_tyre_wall", (25, 25, 26), .9); hose = mat("hose", (22, 22, 24), .6); hosey = mat("hose_red", (150, 34, 26), .5); hoseb = mat("hose_blue", (30, 74, 140), .5)
lining = mat("lining", (112, 113, 114), .8); head = mat("cloth_head", (172, 170, 164), .9); dash = mat("trim_black_dash", (58, 60, 64), .7); dash2 = mat("trim_black_dash2", (92, 94, 97), .7); carpet = mat("floor", (44, 45, 47), .9); seatm = mat("seat", (44, 48, 56), .85); seatp = mat("seat_panel", (84, 90, 100), .85); belt = mat("cloth_belt", (24, 25, 27), .9); screen_m = mat("screen", (16, 26, 38), .1)
whitep = mat("white", (232, 232, 228), .5); wood = mat("floor_wood", (92, 70, 48), .8); mirror = mat("mirror", (170, 180, 190), .05, .9); yel = mat("reflect_yellow", (222, 176, 30), .32); ink = mat("plate_ink", (16, 16, 18), .5); pblue = mat("plate_blue", (24, 62, 150), .4)
glf = mat("glass_front", (14, 20, 24), .03, alpha=.24); clear = mat("glass_cover", (40, 44, 46), .03, alpha=.10); smoke = mat("glass_visor", (10, 11, 12), .08, alpha=.86)
lred = mat("lamp_red", (150, 8, 10), .15, emit=.15); amber = mat("lamp_amber", (226, 104, 10), .15, emit=.15); lwhite = mat("lamp_white", (232, 236, 240), .1, emit=.2); bowl = mat("lamp_bowl", (168, 172, 178), .3, .28); bowlw = mat("lamp_bowl_white", (226, 230, 234), .2, .3); reflex = mat("lamp_reflex", (138, 14, 12), .2); reflexa = mat("lamp_reflex_orange", (206, 96, 14), .2)
def tag(m, i): n = bpy.data.materials.get(m.name+"_%d" % i) or m.copy(); n.name = m.name+"_%d" % i; return n
AMB = (tag(amber, 4), tag(amber, 5)); MARK = 15
FW, RW, WR = -2.55, 1.95, .52                                  # axles and wheel radius
def lin(*kn): t, v = zip(*kn); return lambda q: np.interp(q, t, v)

# ================================================= CAB: one smooth shape, cut into panels
wz = spline((1.0, 1.166), (1.4, 1.160), (1.8, 1.141), (2.2, 1.115), (2.6, 1.082), (2.75, 1.066))
yf = lambda z: np.where(z < 1.62, -3.850+.024*(z-1.02), -3.8356+.03*0+.196*(z-1.62)-.0)+.012*0
def yf(z):                                                    # upright below, leaning back with the windscreen, one soft bend between
    a = -3.852+.030*(z-1.0); b = -3.834+.200*(z-1.60); return smax(a, b, .10)-.012
bow = lambda x, z: (.062+.050*step(1.6, 2.4, z))*x*x+.03*np.maximum(x-.75, 0)**1.5
def cabfn(x, y, z):
    crease = .007*np.exp(-np.sqrt(((z-1.545-.0*y)/.045)**2+.10))*(1-step(-2.35, -2.2, y))*step(-3.72, -3.5, y)
    f = smax(yf(z)+bow(x, z)-y, x-wz(z)-crease, .16); f = smax(f, z-(2.712-.022*x*x+.05*np.minimum(y+3.35, 0)), .085); f = smax(f, y+2.15, .035); f = smax(f, .990-z, .012)
    q = ((y+2.70)/.105)**2+((z-1.470)/.052)**2; return f+np.where((x > .8) & (q < 1), .022*(1-np.minimum(q, 1))**2, 0)        # the hollow behind the handle
use(cabfn, (1.18, -3.87, -2.14, .97, 2.74)); BODY = build(.02); print("CAB", len(BODY[1]))
CS = Skin("cab"); GS = Skin("glass"); GS.name = "glass"; ARC = .655
archfn = lambda p: np.where(p[:, 0] > .57, np.hypot(p[:, 1]-FW, p[:, 2]-WR)-ARC, 1.0)
WS = xz([(-.5, 1.700), (.985, 1.700), (.952, 2.490), (-.5, 2.490)], [0, .075, .10, 0])
COWL = xz([(-.5, 1.605), (1.000, 1.605), (.992, 1.694), (-.5, 1.694)], [0, .02, .01, 0])
FLAP = xz([(-.5, 1.075), (.955, 1.075), (.955, 1.598), (-.5, 1.598)], [0, .05, .03, 0])
GR = xz([(-.5, 1.115), (.690, 1.115), (.735, 1.415), (-.5, 1.415)], [0, .035, .05, 0])
SLOT = xz([(-.5, 1.475), (.60, 1.475), (.62, 1.520), (-.5, 1.520)], [0, .018, .018, 0])
DR_ = yz([(-3.505, 1.045), (-2.550, 1.045), (-2.550, 2.585), (-3.395, 2.585), (-3.505, 1.80)], [.05, .02, .07, .10, .25])
DR = both(DR_, lambda p: ARC+.022-np.hypot(p[:, 1]-FW, p[:, 2]-WR))
DW = yz([(-3.425, 1.755), (-3.205, 1.755), (-3.125, 1.640), (-2.632, 1.640), (-2.632, 2.488), (-3.335, 2.488)], [.04, .05, .06, .06, .06, .07])
VENT = yz([(-2.445, 1.72), (-2.265, 1.72), (-2.265, 2.08), (-2.445, 2.08)], .025)
door = lambda p: DR(p); CS.door = GS.door = door
rest = Sheet(cut(BODY, neg(archfn)))
rest.split(WS, .001); cowl = rest.split(COWL, .002); flap = rest.split(FLAP); flap.split(GR, 0); flap.split(SLOT, 0); drs = rest.split(DR); drs.split(DW, .001); rest.split(VENT, 0)
under = rest.split(lambda p: np.where(p[:, 2] < 1.035, -normal(p)[:, 2]*-1+.0-.0+ (-.5)*0-.5+ (1.0+normal(p)[:, 2])*0, 1.0) if 0 else p[:, 2]-1.0275, 0); under.put(CS, dark, .04, thick=0)
back = rest.split(lambda p: -2.162-p[:, 1], 0); back.put(CS, paint, .02, thick=0)
roof = rest.split(lambda p: 2.700-p[:, 2], 0) if 0 else None
cowl.put(CS, black, .25, lift=-.012); flap.put(CS, paint, .12); drs.put(CS, paint, .08); rest.put(CS, paint, .065)
JO = either(*[(lambda f: lambda p: np.abs(f(p))-.016)(f) for f in (FLAP, DR, WS, COWL)])
j = Sheet(cut(cut(BODY, neg(archfn)), JO)).inside(neg(either(GR, SLOT, grown(DW, -.03), grown(WS, -.03))))
for keep in (True, False):
    f_, N_ = thin(cut(j.M, neg(grown(DR, -.016)) if keep else grown(DR, -.016)), .15), None; V_, F_ = f_; N_ = normal(V_); CS.force = 0 if keep else 1; CS.add(V_-N_*.013, F_, N_, seal)
CS.force = None
# the door's own edge and the frame it shuts in
V_, F_ = thin(cut(BODY, grown(DR, -.004)), .10); N_ = normal(V_); W, G, Q = flange(V_, F_, N_, .012, .050); CS.force = 1; CS.add(W, G, Q, dark); CS.force = None
V_, F_ = thin(cut(cut(BODY, neg(archfn)), grown(DR, .0045)), .10); N_ = normal(V_); W, G, Q = flange(V_, F_, N_, .002, .050); CS.stay = True; CS.add(W, G[:, ::-1], -Q, paint); CS.stay = False
def pane(fn, g, band, deep, forced):
    """A pane with a black printed edge, rubber round it and a reveal to the lining."""
    CS.force = GS.force = forced; V, F = thin(cut(BODY, grown(fn, -band)), .16); N = normal(V); GS.add(V-N*deep, F, N, g)
    V, F = thin(cut(BODY, fn), .35); N = normal(V); strip(CS, V, F, N, -band-.004, .002, deep+.001, gloss, 1); strip(CS, V, F, N, -band-.004, .002, deep+.005, dark)
    W, G, Q = flange(V, F, N, 0, .054); CS.add(W, G[:, ::-1], -Q, seal)
    # an inner frame that covers the joint between the reveal and the lining
    strip(CS, V, F, N, -.003, .034, .0540, seal)
    CS.force = GS.force = None
pane(WS, glf, .036, .005, 0); pane(DW, glf, .022, .010, 1); line(CS, grown(WS, .002), seal, .008, .005, .2, src=BODY); CS.force = 1; line(CS, grown(DW, .003), seal, .008, .005, .2, src=BODY); CS.force = None
# grille: a dark mouth with a frame; the bars are solids below
pocket(CS, BODY, GR, .070, black, dark, .25); line(CS, grown(GR, .004), black, .016, .010, .22, src=BODY); pocket(CS, BODY, SLOT, .04, black, dark, .25)
pocket(CS, BODY, VENT, .035, black, dark, .3); line(CS, grown(VENT, .003), black, .008, .005, .25, src=BODY)
# mouldings: a swage along the front flap, the gutter over the door
CS.force = None; line(CS, both(grown(DR_, .030), lambda p: -99*np.ones(len(p))) if 0 else lambda p: np.where(p[:, 2] > 2.3, DR_(p)-.030, 9.0), seal, .007, .007, .3, src=BODY, only=lambda p: np.where((p[:, 2] > 2.60) & (p[:, 1] < -2.20), -1, 1))
# lining
IN = lambda p: np.maximum.reduce([1.165-p[:, 2], .014-WS(p), .014-DW(p)])
dr_in = grown(DR, -.016)
for part_ in (0, 1):
    for fn, m in ((lambda p: np.maximum(p[:, 2]-1.62, 0*p[:, 1]-9), dash), (lambda p: np.maximum(1.612-p[:, 2], p[:, 2]-2.56), lining), (lambda p: 2.55-p[:, 2], head)):
        V_, F_ = thin(cut(BODY, both(IN, fn, dr_in if part_ else neg(grown(dr_in, -.022)))), .06); N_ = normal(V_)
        W = V_-N_*(.052 if part_ else .048)
        # where the offset is deeper than a bend is wide, the sheet folds over itself: those faces go
        if len(F_): F_ = F_[(np.cross(W[F_[:, 1]]-W[F_[:, 0]], W[F_[:, 2]]-W[F_[:, 0]])*N_[F_].mean(1)).sum(1) > 0]
        if len(F_): CS.force = part_; CS.add(W, F_[:, ::-1], -N_, m)
CS.force = None
line(CS, both(neg(archfn), lambda p: 1.040-p[:, 2]), seal, .016, .006, .4, src=BODY, only=lambda p: np.abs(p[:, 2]-1.040)-.003)      # rubber along the lower edge
CS.done(); GS.done()
def on(x, y, z, sh=None): p = onto(np.array([[abs(x), y, z]], float), 10); n = normal(p)[0]; p = p[0]; g = 1 if x >= 0 else -1; return Vec((p[0]*g, p[1], p[2])), Vec((n[0]*g, n[1], n[2]))
def front(x, z): return float(yf(np.float64(z))+bow(abs(x), z))
nW = lambda x, z: on(x, front(x, z), z)                       # point and outward way on the cab's front
sideX = lambda y, z: on(1.16, y, z)[0].x

T = Part("cab_trim"); DT = {1: Part("cab_door_trim_left"), -1: Part("cab_door_trim_right")}
for i in range(6):                                            # grille bars, bent with the front
    z = 1.145+i*.0480; e = .690+.045*(z-1.115)/.30+.002; X_ = [e*(-1+k/8) for k in range(17)]
    T.rings([[V((x, front(x, z)+a, z+b)) for a, b in ((.045, -.004), (.006, -.015), (-.004, -.012), (-.006, 0), (.002, .010), (.045, .012))] for x in X_], bump if i % 2 else black)
for x in (-.46, -.23, 0, .23, .46): T.box((x-.006, front(x, 1.26)+.012, 1.11), (x+.006, front(x, 1.26)+.05, 1.42), black, 0)
for k in range(-14, 15): T.box((k*.042-.003, front(k*.042, 1.497)+.008, 1.472), (k*.042+.003, front(k*.042, 1.497)+.02, 1.523), black, 0)
for g in (1, -1):                                             # louvres behind the door, grab handles on the front, screenwash nozzles
    for i in range(8): z = 1.745+i*.042; x = sideX(-2.35, z); T.bar((g*(x-.012), -2.442, z), (g*(x-.012), -2.268, z), .030, .006, black, .001, 1, up=V((g*.8, 0, .6)))
    a, b = nW(g*.80, 1.555), nW(g*.55, 1.560); T.tube([a[0]-a[1]*.004, a[0]+a[1]*.030, a[0]*.9+b[0]*.1+a[1]*.040, a[0]*.1+b[0]*.9+b[1]*.040, b[0]+b[1]*.030, b[0]-b[1]*.004], .0085, black, 10, 3)
    for q in (a, b): T.cyl(q[0]-q[1]*.002, q[0]+q[1]*.008, .017, black, 14)
    for z in (1.10, 1.585): q = nW(g*.90, z); T.cyl(q[0]-q[1]*.002, q[0]+q[1]*.005, .012, black, 12)
# wipers: three blades on the big screen
def scr(x, z, d): p, n = nW(x, z); return p+n*d
for px, tip in ((.60, -.02), (.02, -.60), (-.56, -.93)):
    if px < -.5: px, tip = -.52, -.90
    q = lambda t: scr(px-.02+(tip-px)*t, 1.722+.055*math.sin(t*pi*.5)+.02*t, .006); piv = scr(px+.04, 1.655, -.012); pn = nW(px, 1.655)[1]; mid = q(.52)+V((0, -.022, .004))
    T.cyl(piv-pn*.01, piv+pn*.040, .020, black, 14); T.bar(piv+pn*.032, piv*.55+mid*.45+pn*.008, .024, .012, black, .003, 1, up=pn); T.bar(piv*.55+mid*.45+pn*.008, mid, .013, .007, black, .002, 1, up=pn)
    T.tube([q(k/10)+V((0, -.004, 0)) for k in range(11)], .0055, seal, 6); T.tube([q(k/10)+V((0, -.016, 0)) for k in range(1, 10)], .006, black, 6, 0, .7)
# sun visor: a smoked blade on four brackets, with two marker lamps in the roof above it
VX = [1.075*(-1+k/14) for k in range(29)]
def visor(x, s, d): return V((x, front(x, 2.53)-.025-.165*s+.05*(abs(x)/1.075)**6*s, 2.578-.062*s-.030*s*s+d))
for part_, m, t in ((GS, smoke, .006),):
    P = Part("visor"); P.rings([[visor(x, s, d) for s, d in ((.0, 0), (.33, 0), (.66, 0), (1, 0), (1.02, -.004), (1, -.008), (.66, -.007), (.33, -.007), (0, -.007))] for x in VX], gloss)
    P.rings([[visor(x, 1.0, d)+V((0, e, 0)) for e, d in ((-.006, .003), (-.010, -.003), (-.006, -.012), (.004, -.012), (.004, .003))] for x in VX], black); P.done()
for x in (-.93, -.32, .32, .93): T.bar(scr(x, 2.548, -.01), visor(x, .55, -.010), .022, .012, black, .003, 1)
for x in (-.86, -.43, 0, .43, .86):                           # roof markers over the visor
    p, n = on(x, front(x, 2.62)-.02, 2.625); X_ = frame(p, V((0, 0, 1)).cross(n).normalized(), n.cross(V((0, 0, 1)).cross(n)).normalized())
    T.ext(rr(-.045, -.016, .045, .016, .012, 3), "z", -.004, .006, black, .002, 1, X_); T.ext(rr(-.037, -.0105, .037, .0105, .009, 3), "z", .004, .012, tag(amber if x else amber, MARK), .003, 1, X_)
# doors: handle, lock, mirrors on two arms, a step edge
for g, nm in ((1, "left"), (-1, "right")):
    D = DT[g]; x = lambda y, z: g*sideX(y, z)
    D.tube([(x(-2.80, 1.488)-g*.004, -2.812, 1.488), (x(-2.8, 1.488)+g*.026, -2.790, 1.489), (x(-2.8, 1.49)+g*.033, -2.75, 1.490), (x(-2.8, 1.49)+g*.033, -2.66, 1.491), (x(-2.8, 1.49)+g*.026, -2.615, 1.492), (x(-2.8, 1.49)-g*.004, -2.595, 1.492)], .0125, black, 12, 3, .85)
    D.cyl((x(-2.58, 1.43)-g*.002, -2.62, 1.418), (x(-2.58, 1.43)+g*.004, -2.62, 1.418), .013, alu, 14, .002)
    p, n = on(g*1.16, -3.445, 1.27); X_ = frame(p, V((0, g, 0)), (0, 0, 1)); D.ext(rr(-.042, -.036, .042, .036, .012, 3), "z", -.004, .008, black, .002, 1, X_); D.ext(rr(-.035, -.030, .035, .030, .010, 3), "z", .006, .0155, AMB[0 if g > 0 else 1], .004, 2, X_)      # side repeater
    my, cx = -3.470, g*1.392                                  # mirror gear
    for z, y0 in ((2.400, -3.385), (1.735, -3.470)):
        a = V((x(y0, z)-g*.006, y0, z)); D.box((min(a.x, a.x+g*.018), y0-.034, z-.036), (max(a.x, a.x+g*.018), y0+.034, z+.036), black, .006)
        D.tube([a, a+V((g*.05, -.02, 0)), V((g*1.32, -3.505, z)), V((g*1.372, -3.505, z)), V((g*1.387, -3.505, z+(-.020 if z > 2 else .020))), V((g*1.387, -3.505, z+(-.09 if z > 2 else .06)))], .0125, black, 10, 4)
    D.tube([(g*1.387, -3.505, 1.77), (g*1.387, -3.505, 2.33)], .0125, black, 10)
    def shell(z0, z1, w, dp, r, deep=.55):
        cz = (z0+z1)/2; hz = (z1-z0)/2; hx = w/2; y1 = -3.388
        ring = lambda k, y, kz: [V((cx+a*k, y, cz+c*kz)) for a, c in rr(-hx, -hz, hx, hz, r, 5)]
        R = [ring(.40+.60*math.sin(t*pi/2), y1-.012-dp*math.cos(t*pi/2), .62+.38*math.sin(t*pi/2)) for t in (0, .15, .32, .5, .7, .86, 1)]+[ring(1, y1, 1), ring(.95, y1+.003, .97), ring(.93, y1-.010, .955)]
        D.rings(R, black); D.panel([rr(cx-hx*.92, cz-hz*.95, cx+hx*.92, cz+hz*.95, r*.85, 5)], lambda a, b, d, y1=y1: V((a, y1-.0095+d, b)), mirror, .002, flip=True)
    shell(1.930, 2.345, .200, .085, .045); shell(1.758, 1.918, .190, .075, .045)
    for z in (2.24, 2.04, 1.84): D.box((cx-.022, -3.515, z-.020), (cx+.022, -3.462, z+.020), black, .006)
    if g < 0:                                                 # the kerb mirror over the right door
        D.tube([(x(-3.05, 2.52), -3.05, 2.545), (x(-3.05, 2.52)-.07, -3.05, 2.575), (x(-3.05, 2.52)-.13, -3.05, 2.55)], .010, black, 8, 3)
        c = V((x(-3.05, 2.52)-.135, -3.05, 2.50)); D.rings([[c+V((a*k-.02*h, b*k, h)) for a, b in rr(-.075, -.115, .075, .115, .045, 5)] for h, k in ((.045, .45), (.036, .75), (.018, .95), (0, 1), (-.004, .97))], black)
        D.rings([[c+V((a*k, b*k, h)) for a, b in rr(-.068, -.108, .068, .108, .04, 5)] for h, k in ((-.002, 1), (-.012, .75), (-.018, .3))], mirror)
    D.done()
T.done()

# ================================================= BUMPER with the lamps
bb = lambda x: .112*x*x
yb = lambda z: -3.95+.036*(1-step(.545, .590, z))+.045*(1-step(.375, .425, z))+.022*step(.945, 1.0, z)
def bumfn(x, y, z):
    f = smax(yb(z)+bb(x)-y, x-1.190+.010*(1-step(.545, .590, z)), .17); f = smax(f, z-1.006, .022); f = smax(f, .38-z, .02); return smax(f, y+3.165, .01)
use(bumfn, (1.20, -3.96, -3.155, .37, 1.01)); BUM = build(.02); print("BUMPER", len(BUM[1])); BS = Skin("bumper"); BS.sides = (1, -1); LG_ = Skin("lamp_glass")
HL = xz([(.535, .598), (1.010, .598), (1.050, .640), (1.050, .840), (1.010, .872), (.550, .872)], [.02, .03, .03, .03, .03, .03])
MID = xz([(-.4, .660), (.430, .660), (.455, .900), (-.4, .900)], [0, .03, .04, 0]); FOG = xz([(.795, .452), (.955, .452), (.955, .542), (.795, .542)], .016); LOWG = xz([(.31, .452), (.735, .452), (.735, .532), (.31, .532)], .014)
ST1 = yz([(-3.62, .735), (-3.29, .735), (-3.29, .945), (-3.62, .945)], .025); ST2 = yz([(-3.62, .455), (-3.27, .455), (-3.27, .665), (-3.62, .665)], .025)
bod = Sheet(cut(BUM, lambda p: np.where(p[:, 0] > .57, ARC-.004-np.hypot(p[:, 1]-FW, p[:, 2]-WR), -1.0)))
for f in (HL, MID, FOG, LOWG, ST1, ST2): bod.split(f, 0)
lowp = bod.split(lambda p: p[:, 2]-.568, .0016); lowp.put(BS, black, .09, thick=.03); bod.put(BS, bump, .085, thick=.03)
V_, F_ = thin(cut(cut(BUM, neg(HL)), lambda p: np.maximum(np.abs(p[:, 2]-.568)-.024, 0*p[:, 0]-9)), .5); N_ = normal(V_); BS.add(V_-N_*.012, F_, N_, dark)
pocket(BS, BUM, MID, .075, bump, dark, .25); line(BS, grown(MID, .002), bump, .010, .005, .25, src=BUM); pocket(BS, BUM, LOWG, .05, black, dark, .25); pocket(BS, BUM, FOG, .055, black, black, .3); pocket(BS, BUM, HL, .110, black, dark, .3)
# a dark sheet behind the recesses, so that no joint between them shows daylight
KS = Skin("backing_bumper"); V_, F_ = thin(cut(BUM, lambda p: np.maximum.reduce([p[:, 0]-.905, .415-p[:, 2], p[:, 2]-.985, p[:, 1]+3.70])), .06)
N_ = normal(V_); W_ = V_-N_*.118
# moved inwards, the sheet folds over at tight corners; those faces go
turn_ = np.cross(W_[F_[:, 1]]-W_[F_[:, 0]], W_[F_[:, 2]]-W_[F_[:, 0]])
F_ = F_[(turn_*N_[F_].sum(1)).sum(1) > 0]
KS.add(W_, F_, N_, dark); KS.done()
# step wells
for f in (ST1, ST2):
    V_, F_ = thin(cut(BUM, f), .3); N_ = normal(V_); q = [1, 1, 1]; E = rims(F_); a, b = V_[E[:, 0]], V_[E[:, 1]]; inn = lambda u: u*np.array([0, 1, 1])+np.array([.93, 0, 0]); W = np.vstack([a, b, inn(b), inn(a)]); d = b-a; w = np.cross(d, np.tile([1., 0, 0], (len(d), 1))); w /= np.maximum(np.linalg.norm(w, axis=1, keepdims=True), 1e-9); n = len(E); i = np.arange(n)
    BS.add(W, np.vstack([np.stack([i, i+n, i+3*n], 1), np.stack([i+n, i+2*n, i+3*n], 1)]), np.vstack([-w]*4), black); BS.add(inn(V_), F_, N_*0+np.array([1., 0, 0]), dark)
# lamps behind one clear cover: low beam, high beam, the daytime strip, the amber corner
ax_ = lambda g: V((g*.158, -.987, 0)); L = Part("lamps"); holes = []
for x, m, y in ((.8073, 7, -3.8438), (.6469, 8, -3.8695)):
    c0 = np.array([x, y, .7625+.008]); n0 = np.array([.158, -.987, 0]); holes.append(lambda p, c0=c0, n0=n0: .0750-np.linalg.norm((p-c0)-((p-c0)@n0)[:, None]*n0, axis=1)); w = tag(bowlw, m)
    for g in (1, -1): L.turn([(-.012, .083, bowl), (.004, .082, chrome), (.007, .078, chrome), (.004, .0735, bowl), (-.004, .072, w), (-.024, .066, w), (-.042, .052, w), (-.053, .034, w), (-.056, .020, bowl), (-.030, .019, bowl), (-.020, .013, bowl), (-.018, 0, bowl)], (g*x, y, .7705), ax_(g), bowl, 24)
bez = lambda p: np.maximum.reduce([grown(HL, -.001)(p), p[:, 0]-.884, *[h(p) for h in holes]]); V_, F_ = thin(cut(BUM, bez), .6); N_ = normal(V_); BS.add(V_-N_*.034, F_, N_, bowl)
pad(BS, BUM, both(grown(HL, -.010), lambda p: np.maximum.reduce([.553-p[:, 0], p[:, 0]-.882, p[:, 2]-.660, .612-p[:, 2]])), tag(lwhite, 9), -.026, .25, .005, .036, 1)
for k in range(5):                                            # the amber corner, a lens of five ribs
    z = .610+k*.0504; pad(BS, BUM, both(grown(HL, -.010), lambda p, z=z: np.maximum.reduce([.890-p[:, 0], p[:, 0]-1.2, p[:, 2]-z-.0500, z-p[:, 2]])), AMB, -.020, .12, .005, .036, 1)
def cover(sk, src, fn, m, r=.25): V, F = thin(cut(src, grown(fn, -.003)), r); N = normal(V); sk.add(V-N*.002, F, N, m); line(BS, grown(fn, .001), seal, .006, .0025, .3, src=src)
cover(LG_, BUM, HL, clear)
for g in (1, -1): L.turn([(-.030, .034, chrome), (-.004, .033, chrome), (-.004, .030, tag(bowlw, 10)), (-.018, .026, tag(bowlw, 10)), (-.026, .014, tag(bowlw, 10)), (-.028, 0, tag(bowlw, 10))], (g*.845, -3.828, .497), V((g*.179, -.984, 0)), bowl, 20); L.turn([(-.030, .034, chrome), (-.004, .033, chrome), (-.004, .030, tag(bowlw, 10)), (-.018, .026, tag(bowlw, 10)), (-.026, .014, tag(bowlw, 10)), (-.028, 0, tag(bowlw, 10))], (g*.908, -3.817, .497), V((g*.179, -.984, 0)), bowl, 20)
V_, F_ = thin(cut(BUM, grown(FOG, -.003)), .5); N_ = normal(V_); LG_.add(V_-N_*.006, F_, N_, clear)
fb = lambda x, z: float(yb(np.float64(z))+bb(x)); BT = Part("bumper_trim")
for i in range(6): z = .686+i*.038; e = .428+.025*(z-.66)/.24; BT.rings([[V((x, fb(x, z)+a, z+b)) for a, b in ((.050, -.004), (.014, -.010), (.008, -.004), (.008, .004), (.014, .008), (.050, .006))] for x in [e*(-1+k/6) for k in range(13)]], black)
for g in (1, -1):
    for i in range(3): BT.rings([[V((g*x, fb(x, .49)+a, .470+i*.022+b)) for a, b in ((.03, -.004), (.006, -.005), (.004, .004), (.03, .005))] for x in (.312, .45, .59, .733)], black)
    for z in (.458, .738):                                    # chequered treads in the wells
        BT.box((g*.935, -3.612, z), (g*1.176, -3.285, z+.010), galv, .003, 1)
        for i in range(5):
            for k in range(9): BT.box((-.013, -.0025, 0), (.013, .0025, .0022), galv, 0, 1, Matrix.Translation((g*(.955+i*.048), -3.59+k*.036, z+.0098)) @ Matrix.Rotation(rad(45 if (i+k) % 2 else -45), 4, "Z"))
    BT.cyl((g*.50, fb(.5, .62)+.004, .62), (g*.50, fb(.5, .62)-.004, .62), .030, bump, 20)       # towing eye caps
BT.box((-.40, -3.925, 1.000), (.40, -3.86, 1.010), black, .003, 1)
for k in range(10): BT.box((-.38+k*.079, -3.918, 1.009), (-.33+k*.079, -3.870, 1.0125), black, .001, 1)
def plate(P, at, n, body="RKA-218"):
    n = V(n).normalized(); x = UP.cross(n).normalized(); X_ = frame(at, x, n.cross(x)); P.ext(rr(-.268, -.063, .268, .063, .010, 3), "z", -.012, .004, black, .002, 1, X_); P.ext(rr(-.26, -.055, .26, .055, .008, 3), "z", .002, .0065, whitep, .001, 1, X_); P.box((-.257, -.050, .003), (-.217, .050, .0070), pblue, .0005, 1, X_)
    P.text(body, .108, X_ @ Matrix.Translation((.020, 0, .0072)), ink, .0012, 0, .92, 1.05); P.text("FIN", .020, X_ @ Matrix.Translation((-.237, -.034, .0072)), whitep, 0, 0)
    for a in (-.20, .24): P.rivet(X_ @ V((a, .040, .0065)), n, .004, galv)
plate(BT, (0, fb(0, .49)-.008, .490), (0, -1, 0)); BS.done(); LG_.done(); L.done(); BT.done()

# ================================================= AIR DEFLECTOR on the roof, side fairings
ys = spline((2.62, -3.56), (2.75, -3.395), (2.94, -3.110), (3.16, -2.822), (3.34, -2.542), (3.46, -2.318), (3.56, -2.10)); xs = spline((-3.5, .930), (-3.2, .985), (-2.9, 1.030), (-2.6, 1.090), (-2.3, 1.170), (-2.09, 1.236))
def defl(x, y, z):
    q = (ys(z)+.115*x*x+.02*x**4-y)*.80; q = q+.010*(step(-.03, .02, .66-.12*(z-2.75)-x)*step(2.80, 2.85, z)*(1-step(3.36, 3.41, z)))      # a pressed field in the middle
    f = smax(q, x-xs(y), .11); f = smax(f, z-3.535, .03); f = smax(f, y+2.092, .012); return smax(f, 2.635-z, .01)
use(unit(defl), (1.25, -3.50, -2.08, 2.62, 3.55)); DEF = build(.025); print("DEFLECTOR", len(DEF[1])); DS = Skin("deflector"); r_ = Sheet(DEF)
bk = r_.split(lambda p: -2.099-p[:, 1], 0); bk.put(DS, dark, .05, thick=0); r_.split(lambda p: p[:, 2]-2.672, 0); rub = r_.split(lambda p: p[:, 2]-2.735, 0) if 0 else None
r_.put(DS, paint, .17, thick=0); line(DS, lambda p: p[:, 1]+2.106, seal, .009, .003, .4, src=DEF); DS.done(); F_ = Part("fairing")
for g in (1, -1):                                             # panels that close the gap behind the cab
    F_.ext([(1.092, -2.190), (1.112, -2.196), (1.243, -2.082), (1.240, -2.060), (1.226, -2.060)], "z", 1.52, 2.700, paint, .005, 2, Matrix.Scale(g, 4, (1, 0, 0)) if g < 0 else None)
    F_.box((g*1.222, -2.068, 1.52), (g*1.236, -2.052, 2.70), seal, .003, 1)
    for z in (1.62, 2.10, 2.60): F_.box((g*1.05, -2.165, z-.012), (g*1.20, -2.105, z+.012), black, .003, 1)
F_.done()
