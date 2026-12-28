# SPDX-License-Identifier: GPL-3.0-or-later
"""Compact street sweeper, close-up. Blender -b --factory-startup -P sweeper.py -- [stills]. Nose at -Y."""
import sys, os; H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, H); sys.dont_write_bytecode = True
from kit import *
import random
bpy.ops.wm.read_factory_settings(use_empty=True); R = random.Random(7); pi = math.pi; rad = math.radians
orange = mat("work_orange", (230, 108, 14), .36); char = mat("work_charcoal", (64, 60, 54), .5); white = mat("work_white", (218, 217, 208), .5); red = mat("work_red", (176, 26, 22), .45)
black = mat("trim_black", (36, 34, 31), .62); rubber = mat("trim_black_rubber", (17, 17, 18), .85); hosem = mat("hose_black", (20, 20, 21), .6); seal = mat("seal", (14, 14, 15), .85); tyre = mat("tyre", (26, 26, 27), .9)
rim = mat("rim", (160, 153, 142), .45, .5); steel = mat("alu_steel", (154, 146, 134), .45, .5); dark = mat("dark_inside", (13, 13, 14), .95); chrome = mat("alu_rod", (212, 214, 217), .16, 1); iron = mat("steel_black", (44, 41, 37), .5); motor = mat("alu_motor", (122, 115, 105), .6, .25); worn = mat("alu_worn", (154, 146, 134), .45, .5)
gl = mat("glass_clear", (150, 170, 168), .03, alpha=.14); cover = mat("glass_cover", (235, 240, 242), .03, alpha=.06); mirror = mat("mirror", (200, 205, 210), .03, 1)
lred, lamb4, lamb5, lwh6, low7, high8, day9, fog11, plate12, beac = mat("lamp_red_3", (160, 14, 12), .15), mat("lamp_amber_4", (228, 116, 16), .15), mat("lamp_amber_5", (228, 116, 16), .15), mat("lamp_white_6", (226, 230, 232), .12), mat("lamp_bowl_white_7", (226, 230, 234), .2, .3), mat("lamp_bowl_white_8", (222, 226, 230), .2, .3), mat("lamp_white_9", (236, 240, 244), .1), mat("lamp_red_11", (120, 10, 10), .15), mat("lamp_white_12", (230, 232, 232), .15), mat("beacon_amber_13", (240, 128, 12), .1)
bowl = mat("lamp_bowl", (160, 164, 170), .25, .4); reflr = mat("lamp_red", (170, 16, 14), .2); refla = mat("lamp_amber", (226, 116, 18), .2); platey = mat("plate_yellow", (236, 176, 18), .45); ink = mat("plate_ink", (14, 14, 16), .5)
redcap = mat("cap_red", (190, 26, 22), .5); bluecap = mat("cap_blue", (24, 70, 160), .5); bluehose = mat("cap_blue_hose", (34, 96, 176), .4)
YEL = [mat("bristle_yellow", (206, 158, 34), .6), mat("bristle_ochre", (158, 116, 30), .7), mat("bristle_dark", (44, 40, 34), .75)]; core = mat("bristle_core", (40, 33, 20), .95)
lining = mat("lining", (176, 179, 180), .7); floorm = mat("floor", (92, 95, 98), .8); seatm = mat("seat", (62, 68, 78), .85); seatp = mat("seat_panel", (104, 112, 122), .85); desk = mat("seat_desk", (70, 74, 79), .7); screen = mat("screen", (20, 28, 36), .1)
AX, WR, WX, WA = (-.50, 1.32), .35, .53, .425; HW = .645
def arch(cy, r=WA, a0=0, a1=180, st=6): return [(cy+r*math.cos(rad(a)), WR+r*math.sin(rad(a))) for a in range(a0, a1+1, st)]

# ---------- cab: one surface round the front, given by distance along the plan and height
def lerp(T, z):
    for (a, p), (b, q) in zip(T, T[1:]):
        if z <= b or b == T[-1][0]: t = max(0, min(1, (z-a)/(b-a))); return p+(q-p)*t
def smoothed(T): return lambda z: sum(lerp(T, z+d) for d in (-.05, -.025, 0, .025, .05))/5
FR = smoothed([(.36, -1.47), (.50, -1.53), (.66, -1.555), (.86, -1.550), (1.80, -1.345), (2.0, -1.30)]); WZ = smoothed([(.36, .635), (1.05, .640), (1.80, .580), (2.0, .56)])
F, C, L, B, BOW, RC = .52, .17, 1.30, -.06, .085, .115
def cols(z):
    w = WZ(z); fx = w-RC*.7
    for _ in range(3): a0 = math.atan(2*BOW*fx/w/w); fx = w-RC+RC*math.sin(a0)
    y0 = FR(z)+BOW*(fx/w)**2; return w, fx, a0, y0, y0+RC*math.cos(a0)
def S0(t, z):
    w, fx, a0, y0, ys = cols(z); a, g = abs(t), math.copysign(1, t)
    if a <= F: x = a/F*fx; return V((g*x, FR(z)+BOW*(x/w)**2, z))
    if a <= F+C: p = a0+(pi/2-a0)*(a-F)/C; return V((g*(fx-RC*math.sin(a0)+RC*math.sin(p)), ys-RC*math.cos(p), z))
    return V((g*w, ys+(B-ys)*(a-F-C)/L, z))
def Sf(t, z, d=0):
    e = 1e-3; p = S0(t, z); n = (S0(t+e, z)-S0(t-e, z)).cross(S0(t, z+e)-S0(t, z-e)).normalized(); return p+n*d
tx = lambda x, z: x/cols(z)[1]*F
def ty(y, z, g=1): c = cols(z); return g*(F+C+(y-c[4])/(B-c[4])*L)
off = lambda o: (lambda a, b, d: Sf(a, b, d+o))
CUT = [(0, g*(F+C*k/4)) for g in (1, -1) for k in range(5)]+[(0, g*x) for g in (1, -1) for x in (.18, .36)]+[(1, z) for z in (.55, .72, .90, 1.1, 1.4, 1.65)]
fx_ = lambda lp: [(tx(x, z), z) for x, z in lp]
def fy_(lp, g): return ccw([(ty(y, z, g), z) for y, z in lp])
def fine(lp, st=.09):
    o = []
    for a, b in zip(lp, lp[1:]+lp[:1]): n = max(1, int(math.dist(a, b)/st)); o += [(a[0]+(b[0]-a[0])*i/n, a[1]+(b[1]-a[1])*i/n) for i in range(n)]
    return o
E_ = F+C+L
WS = fine(rounded([(-.565, .89), (.565, .89), (.500, 1.745), (-.500, 1.745)], .06)); LS = fine(rounded([(-.50, .525), (.50, .525), (.53, .775), (-.53, .775)], .05))
DR = fine(rounded([(-1.325, .47), (-1.035, .47), (-.80, .855), (-.195, .855), (-.195, 1.755), (-1.085, 1.755), (-1.315, .95)], .05))
UW = fine(rounded([(-1.235, 1.13), (-.255, 1.13), (-.255, 1.70), (-1.075, 1.70)], .05)); LW = fine(rounded([(-1.275, .53), (-1.06, .53), (-.83, .905), (-.42, .905), (-.36, 1.07), (-1.265, 1.07)], .045))
bot = [(ty(B, .80, -1), .80), (ty(-.12, .79, -1), .79)]+[(ty(y, max(z, .40), -1), max(z, .40)) for y, z in arch(AX[0], WA+.02, 6, 178, 8) if z > .42 and y < -.12]+[(-F-C, .40), (F+C, .40)]
bot = bot+[(-t, z) for t, z in bot[::-1][2:]] if 0 else bot
half = [(ty(y, z, 1), z) for y, z in arch(AX[0], WA+.02, 6, 178, 8)[::-1] if z > .42 and y < -.12]+[(ty(-.12, .79), .79), (E_, .80)]
shell = [(-t, z) for t, z in half[::-1]]+[(-F-C, .40)]+[(F*k/4, .40) for k in range(-4, 5)]+[(F+C, .40)]+half+[(E_, 1.80)]+[(E_*k/12, 1.80) for k in range(11, -12, -1)]+[(-E_, 1.80)]
P = Part("cab"); P.panel([shell, fx_(WS), fx_(LS), fy_(grow(DR, .006), 1), fy_(grow(DR, .006), -1)], off(0), char, .04, CUT, back=lining)
for lp, nm in ((WS, "w"), (LS, "l")):
    P.panel([fx_(lp)], off(-.010), gl, .005, CUT); P.panel([fx_(grow(lp, .012)), fx_(grow(lp, -.022))], off(.004), rubber, .02, CUT)
P.panel([fx_(rr(-.50, 1.665, .50, 1.735, .02))], off(-.016), black, .003, CUT)                       # sunshade band behind the glass
for g in (1, -1):
    P.panel([fy_(grow(DR, .02), g), fy_(grow(DR, -.02), g)], off(-.03), seal, .008, CUT)
    P.panel([fy_(rounded([(-.165, .90), (-.085, .90), (-.085, 1.70), (-.165, 1.70)], .012), g)], off(.004), black, .01, CUT)
    for k in range(18): z = .93+k*.042; P.panel([fy_([(-.158, z), (-.092, z), (-.092, z+.020), (-.158, z+.020)], g)], off(.012), black, .012)
    lip = [q for q in arch(AX[0], WA+.045, 10, 176, 6)]+[q for q in arch(AX[0], WA, 10, 176, 6)][::-1]
    lip = [q for q in lip if q[0] < -.075]; P.panel([fy_(lip, g)], off(.022), rubber, .05, r=.005)
    for z in (.62, 1.56): p = Sf(ty(-1.345+max(0, z-1)*.40, z, g), z, .004); P.cyl(p-V((0, 0, .045)), p+V((0, 0, .045)), .013, black, 12)     # hinges
P.done()
for g, nm in ((1, "left"), (-1, "right")):
    P = Part("cab_door_"+nm); P.panel([fy_(DR, g), fy_(UW, g), fy_(LW, g)], off(0), char, .04, CUT, back=lining, r=0)
    for lp in (UW, LW): P.panel([fy_(lp, g)], off(-.010), gl, .005, CUT); P.panel([fy_(grow(lp, .011), g), fy_(grow(lp, -.018), g)], off(.004), rubber, .02, CUT)
    m = [(-.70, 1.13), (-.675, 1.13), (-.675, 1.70), (-.70, 1.70)]; P.panel([fy_(m, g)], off(.002), rubber, .012, CUT)      # sliding pane's upright
    P.panel([fy_(rr(-.345, .93, -.225, 1.055, .02), g)], off(.003), black, .008, r=.002)
    a, b = Sf(ty(-.325, 1.02, g), 1.02, .026), Sf(ty(-.235, 1.02, g), 1.02, .026); P.bar(a, b, .014, .026, black, .006); P.bar(Sf(ty(-.25, 1.02, g), 1.02, 0), Sf(ty(-.25, 1.02, g), 1.02, .026), .03, .02, black, .004)
    P.cyl(Sf(ty(-.30, .965, g), .965, .002), Sf(ty(-.30, .965, g), .965, .009), .011, steel, 14); P.done()
# roof: a soft cap over the frame, a brow in front that holds the work lamps
P = Part("roof"); T_ = [E_*k/14 for k in range(-14, -7)]+[-F-C*k/5 for k in range(5, -1, -1)]+[F*k/5 for k in range(-4, 5)]+[F+C*k/5 for k in range(6)]+[E_*k/14 for k in range(8, 15)]
def ring(z, d, brow=0, back=0):
    o = []
    for t in T_: p = Sf(t, 1.80, 0); n = Sf(t, 1.80, 1)-p; n.z = 0; k = max(0, 1-max(0, abs(t)-F*.75)/(C+F*.25)); p = p+n.normalized()*d; p.y -= brow*k; p.y = min(p.y, B+back); p.z = z; o.append(p)
    return o
P.rings([ring(1.797, -.035), ring(1.800, .012, .02), ring(1.810, .024, .050, .008), ring(1.835, .030, .068, .012), ring(1.885, .030, .070, .012), ring(1.920, .018, .056, .006), ring(1.943, -.012, .026, -.02), ring(1.956, -.05, -.01, -.05)]+[[V((p.x*k, -.70+(p.y+.70)*k, z)) for p in ring(z, -.05, -.01, -.05)] for k, z in ((.90, 1.963), (.70, 1.967), (.35, 1.968))], char)
P.box((-.27, -1.00, 1.955), (.27, -.42, 2.005), char, .018, 3)                                        # ventilation box
for k in range(9): P.box((-.21, -.95+k*.055, 2.000), (.21, -.925+k*.055, 2.010), black, .003)
bx, by = .40, -.30; P.turn([(0, 0), (0, .062, black), (.012, .066, black), (.030, .060, black), (.032, .054, beac), (.036, .058, beac), (.105, .055, beac), (.125, .046, beac), (.138, .026, beac), (.142, 0)], (bx, by, 1.955), UP, black, 28)
P.tube([(-.42, -.30, 1.95), (-.42, -.27, 2.06), (-.42, -.20, 2.22)], lambda t: .004-.0025*t, black, 6); P.cyl((-.42, -.30, 1.945), (-.42, -.30, 1.985), .012, black, 12)
def lamp(P, at, ax, r, m, housing=black, deep=.05, ear=False):
    """Round lamp: pot, chrome bowl with a bulb shield, clear cover."""
    P.turn([(-deep, 0), (-deep, r*.55), (-deep*.7, r*.92), (-.006, r*1.14), (.006, r*1.14), (.008, r*1.04), (.002, r*1.01)], at, ax, housing, 20)
    P.turn([(.002, r*1.01), (-.010, r*.96, m), (-.022, r*.80, m), (-.032, r*.52, m), (-.036, r*.26, bowl), (-.014, r*.24, bowl), (-.008, r*.16, bowl), (-.008, 0)], at, ax, bowl, 20)
    P.turn([(-.001, r*1.02), (.004, r*.75), (.007, r*.35), (.008, 0)], at, ax, cover, 20)
for x in (-.42, -.30, .30, .42):
    y = S0(tx(x, 1.80), 1.80).y-.098+(-.006 if abs(x) > .4 else 0); lamp(P, (x, y-.012, 1.862), (x*.25 if abs(x) < .4 else x*.75, -1, -.10), .043, low7 if 0 else bowl)
# number plate on the brow
def plate(P, M):
    P.panel([rr(-.20, -.055, .20, .055, .012)], lambda a, b, d: V((a, b, d+.006)), platey, .005, M=M); P.panel([rr(-.193, -.048, .193, .048, .008), rr(-.188, -.043, .188, .043, .006)], lambda a, b, d: V((a, b, d+.0072)), ink, .001, M=M)
    P.text("HRJ-204", .088, M @ Matrix.Translation((0, 0, .0062)), ink, .0012, .001, 1.02)
y = FR(1.80)-.108; P.box((-.215, y+.005, 1.80), (.215, y+.05, 1.925), black, .01); plate(P, frame((0, y+.004, 1.863), (1, 0, 0), (0, -.02, 1)))
P.done()

# head lamps in pods on the front corners, mirrors, wiper
P = Part("cab_fittings")
for g in (1, -1):
    X = Matrix.Translation((g*.585, -1.505, .93)) @ Matrix.Rotation(g*rad(17), 4, "Z"); P.M = X
    P.ext(rounded([(-.085, -.165), (.085, -.165), (.085, .135), (.06, .175), (-.06, .175), (-.085, .135)], .035), "y", -.085, .10, black, .016, 3)
    P.M = None; fwd = X.to_3x3() @ V((0, -1, 0))
    lamp(P, X @ V((0, -.090, .085)), fwd, .052, low7); lamp(P, X @ V((0, -.090, -.035)), fwd, .044, high8)
    P.M = X; P.box((-.055, -.094, .152), (.055, -.080, .164), day9, .003); P.box((-.055, -.096, -.142), (.055, -.080, -.100), lamb4 if g > 0 else lamb5, .006); P.M = None
    # mirror
    a = Sf(g*(F+C*.75), 1.66, -.01); cx, cy, cz = g*.775, -1.375, 1.50; P.box((a.x-.03, a.y-.02, 1.62), (a.x+.03, a.y+.03, 1.70), black, .008)
    P.tube([a, V((g*.70, -1.40, 1.70)), V((g*.775, -1.385, 1.69)), V((cx, cy, 1.62))], .012, black, 10, 7); b = Sf(g*(F+C*.75), 1.34, -.01)
    P.tube([b, V((g*.70, -1.42, 1.325)), V((g*.775, -1.39, 1.335)), V((cx, cy, 1.40))], .010, black, 10, 7)
    rg = lambda k, y, q: [V((cx+u*k, y, cz+v*(1-(1-k)*.55))) for u, v in rr(-.088, -.155, .088, .155, q, 6)]
    Q = [rg(.30+.70*math.sin(t*pi/2), cy-.02-.065*math.cos(t*pi/2), .03+.028*t) for t in (0, .15, .3, .5, .7, .85, 1)]+[rg(1, cy+.022, .058), rg(.93, cy+.028, .05), rg(.91, cy+.016, .05)]
    P.rings([q[::-1] for q in Q], black, caps=False); P.rings([[p+V((0, .001, 0)) for p in Q[0]], [p for p in Q[0]]], black)
    for z0, z1 in ((-.133, .045), (.058, .133)): P.panel([rr(-.072, z0, .072, z1, .025)], lambda u, v, d: V((cx-u, cy+.0165+d, cz+v)), mirror, .003, flip=False)
    # steps under the door and a grab handle on the pillar
    p, q = Sf(ty(-.215, 1.24, g), 1.24, .035), Sf(ty(-.215, 1.62, g), 1.62, .035); P.tube([Sf(ty(-.215, 1.23, g), 1.23, 0), p, q, Sf(ty(-.215, 1.63, g), 1.63, 0)], .009, black, 8)
    P.box((g*.44, -1.32, .335), (g*.655, -1.05, .355), black, .006); P.box((g*.46, -1.30, .354), (g*.645, -1.07, .359), steel, .002)
    for y in (-1.29, -1.08): P.box((g*.50, y-.012, .35), (g*.53, y+.012, .43), black, .004)
# one long wiper on a parallel pair of arms
pv = lambda x, z, d: Sf(tx(x, z), z, d)
P.box(pv(.06, .835, 0)-V((.075, .012, .028)), pv(.06, .835, 0)+V((.075, .02, .028)), black, .008)
for x0, x1, dd in ((.03, -.235, 0), (.10, -.175, .012)):
    P.cyl(pv(x0, .835, 0), pv(x0, .835, .034+dd), .015, black, 14); P.tube([pv(x0+(x1-x0)*k/8, .835+.42*k/8, .028+dd*.5+.018*math.sin(pi*k/8)) for k in range(9)], lambda t: .0085-.003*t, black, 8)
P.bar(pv(-.24, 1.25, .030), pv(-.17, 1.262, .034), .02, .012, black, .004)
BL = [(-.075-.27*k/12, .915+.70*k/12) for k in range(13)]
P.tube([pv(x, z, .010) for x, z in BL], .0055, rubber, 6); P.tube([pv(x, z, .018) for x, z in BL[1:-1]], .0045, black, 6)
for k0, k1 in ((1, 4), (8, 11)): P.tube([pv(*BL[k0], .016), pv(*BL[(k0+k1)//2], .030), pv(*BL[k1], .016)], .005, black, 6, 4)
P.tube([pv(*BL[2], .028), pv(*BL[6], .036), pv(*BL[10], .028)], .006, black, 6, 5)
P.done()

# ---------- cab inside
P = Part("cab_inside"); P.box((-.60, -1.40, .42), (.60, -.95, .455), floorm, .004); P.box((-.25, -.95, .42), (.25, -.09, .62), floorm, .01); [(P.box((g*.236, -.955, .42), (g*.247, -.09, .81), floorm, .003), P.box((g*.25, -.955, .797), (g*.60, -.09, .812), floorm, .004)) for g in (1, -1)]
P.box((-.565, -.095, .80), (.565, -.07, 1.80), lining, .004); P.box((-.25, -.095, .60), (.25, -.07, .81), lining, .004); P.box((-.53, -1.19, 1.785), (.53, -.08, 1.80), lining, .003)
P.box((-.232, -.80, .60), (.232, -.10, .70), desk, .02); P.ext(rounded([(-1.33, .455), (-1.16, .455), (-1.12, .90), (-1.16, 1.00), (-1.24, 1.01), (-1.30, .93)], .03), "x", -.11, .11, desk, .015, 2)     # column
P.box((-.16, -1.245, .99), (.16, -1.20, 1.10), desk, .015, 3, Matrix.Translation((0, 0, 0))); P.box((-.135, -1.199, 1.005), (.135, -1.197, 1.085), screen, .001)
hub = V((0, -1.075, 1.095)); a1, a2 = V((1, 0, 0)), V((0, .42, .91)).normalized(); an = a1.cross(a2); P.cyl((0, -1.17, .94), hub, .026, black, 14)
P.rings([[hub+(a1*math.cos(2*pi*j/28)+a2*math.sin(2*pi*j/28))*(.185+.0145*math.cos(2*pi*k/8))+an*.0145*math.sin(2*pi*k/8) for k in range(8)] for j in range(29)], black, caps=False)
for a in (0, 180, 270): v = a1*math.cos(rad(a))+a2*math.sin(rad(a)); P.bar(hub, hub+v*.18, .03, .012, black, .004, up=an)
P.cyl(hub-an*.012, hub+an*.022, .045, black, 18, .008)
for x in (-.10, .10): P.box((x-.035, -1.36, .46), (x+.035, -1.33, .56), black, .008, M=Matrix.Translation((0, -.0, 0)))
for g in (1, -1): P.box((g*.285-.045, -.78, .915), (g*.285+.045, -.42, .955), seatm, .018, 3); P.box((g*.285-.015, -.55, .72), (g*.285+.015, -.50, .92), black, .005)      # arm rests
P.box((-.345, -.90, .925), (-.225, -.72, .965), black, .012); P.cyl((-.285, -.83, .96), (-.285, -.845, 1.045), .010, black, 12); P.turn([(0, 0), (0, .014), (.02, .021), (.045, .019), (.055, 0)], (-.285, -.843, 1.035), (0, -.1, 1), black, 16)
P.box((-.43, -1.02, 1.02), (-.27, -1.00, 1.14), black, .008, M=Matrix.Translation((0, 0, 0))); P.box((-.42, -.9995, 1.03), (-.28, -.998, 1.13), screen, .001); P.bar((-.35, -1.012, .93), (-.35, -1.012, 1.03), .02, .02, black, .004); P.bar((-.35, -1.012, .93), (-.30, -.86, .945), .02, .014, black, .004)
P.cyl((.45, -.20, .81), (.45, -.20, 1.10), .055, red, 20, .02); P.cyl((.45, -.20, 1.10), (.45, -.20, 1.15), .02, black, 12)
P.done()
C_ = Part("seat_and_driver")
def cushion(w, d, h, m, A, r=.05, top=1.0, crown=0):
    rows = [(0, .86), (.012, .95), (.035, 1)]+[(h*f, 1) for f in (.25, .5, .75)]+[(h-.035, 1), (h-.012, .95), (h, .84)]
    C_.rings([[A @ V((x*k*(1+(top-1)*z/h), y*k-crown*math.sin(pi*z/h)*(y < 0), z)) for x, y in rr(-w/2, -d/2, w/2, d/2, r, 4)] for z, k in rows], m)
def egg(at, rx, ry, rz, m, n=14, lo=-1.0, shape=lambda x, y, z: (x, y, z)):
    at = V(at); C_.rings([[at+V(shape(rx*math.sqrt(max(1-t*t, .002))*math.cos(2*pi*k/n), ry*math.sqrt(max(1-t*t, .002))*math.sin(2*pi*k/n), rz*t)) for k in range(n)] for t in [lo+(1-lo)*i/11 for i in range(12)]], m)
def limb(p, r, m, n=12, sq=1.0):
    q = lambda t: r[min(int(t*(len(r)-1)), len(r)-2)]+(r[min(int(t*(len(r)-1))+1, len(r)-1)]-r[min(int(t*(len(r)-1)), len(r)-2)])*(t*(len(r)-1)-min(int(t*(len(r)-1)), len(r)-2)); C_.tube(p, q, m, n, 0, sq)
SX, SY, SZ = 0, -.52, .885
A = Matrix.Translation((SX, SY, SZ-.155)); cushion(.40, .48, .15, seatp, A @ Matrix.Translation((0, -.01, .005)), .07)
for g in (1, -1): cushion(.09, .47, .175, seatm, A @ Matrix.Translation((g*.205, 0, 0)) @ Matrix.Rotation(g*.10, 4, "Y"), .04)
A = A @ Matrix.Translation((0, .23, .10)) @ Matrix.Rotation(-.16, 4, "X"); cushion(.36, .10, .58, seatp, A, .045, .88, .02); cushion(.40, .06, .57, seatm, A @ Matrix.Translation((0, .04, 0)), .028, .9)
for g in (1, -1): cushion(.08, .14, .54, seatm, A @ Matrix.Translation((g*.195, -.012, 0)), .04, .9)
cushion(.25, .09, .17, seatm, A @ Matrix.Translation((0, 0, .60)), .04, .86)
def driver(x, y, z):
    hv = mat("cloth_hiviz", (206, 214, 30), .85); navy = mat("cloth_navy", (30, 38, 56), .9); band = mat("cloth_band", (204, 206, 200), .5); skinm = mat("skin_tone", (206, 158, 130), .6); hair = mat("cloth_hair", (92, 70, 48), .85); boot = mat("trim_black_boot", (26, 26, 28), .7); T = lambda a, b, c: V((x+a*.96, y+b*.96, z+c*.94))
    torso = [(.02, .12, .165, .125), (.07, .12, .172, .130), (.16, .12, .160, .120), (.28, .135, .168, .120), (.38, .150, .192, .124), (.46, .160, .202, .114), (.52, .165, .165, .090), (.555, .165, .095, .068), (.575, .160, .062, .058)]
    ov = lambda oy, rx, ry, h: [T(rx*math.copysign(abs(math.cos(a))**.8, math.cos(a)), oy+ry*math.sin(a), h) for a in [2*pi*k/24 for k in range(24)]]
    C_.rings([ov(oy, rx, ry, h) for h, oy, rx, ry in torso], hv)
    for h, oy, rx, ry in ((.18, .122, .163, .122), (.33, .143, .183, .124)): C_.rings([ov(oy, rx+q, ry+q, h+d) for d, q in ((0, .001), (.004, .005), (.041, .006), (.045, .001))], band)
    limb([T(0, .160, .55), T(0, .145, .64)], [.056, .052], skinm)
    jaw = lambda a, b, c: (a*(1-.30*max(0, -c/.12)), b*(1-.18*max(0, -c/.12))-(.012*max(0, -c/.12) if b < 0 else 0), c)
    egg(T(0, .115, .735), .073, .094, .113, skinm, 22, shape=jaw); egg(T(0, .124, .757), .080, .100, .104, hair, 22, .02, lambda a, b, c: (a, b+(.026 if b < 0 else 0), c)); egg(T(0, .160, .735), .075, .067, .080, hair, 18)
    limb([T(0, .026, .752), T(0, .013, .724), T(0, .024, .712)], [.006, .011, .008], skinm, 8)
    for g in (1, -1):                                                  # ear muffs, eyes, limbs
        egg(T(g*.084, .118, .735), .022, .036, .044, black, 14); egg(T(g*.030, .029, .745), .010, .006, .0045, boot, 8)
        sh = T(g*.185, .160, .455); el = T(g*.255, -.075, .255) if g > 0 else T(g*.270, -.02, .215); w = hub+a1*g*.165+a2*.08+V((0, .015, 0)) if g > 0 else V((-.285, -.838, 1.068))
        egg(sh, .067, .067, .068, hv, 14); limb([sh, (sh+el)/2+V((g*.018, 0, 0)), el, el+(w-el)*.45, el+(w-el)*.86], [.064, .056, .050, .044, .036], hv); limb([el+(w-el)*.52, el+(w-el)*.66], [.0475, .044], band); egg(el+(w-el)*.97, .034, .042, .034, skinm, 12)
        kn = T(g*.135, -.375, .045); hp = T(g*.092, .06, .075); ak = T(g*.115, -.500, -.365); limb([hp, (hp+kn)/2+V((0, 0, .012)), kn], [.088, .080, .064], navy, 12); egg(kn, .064, .062, .064, navy, 12); limb([kn, (kn+ak)/2, ak], [.060, .054, .044], navy)
        limb([ak+V((0, .05, -.02)), ak+V((0, -.02, -.025)), ak+V((0, -.12, -.040)), ak+V((0, -.18, -.045))], [.038, .044, .040, .026], boot, 12, .75)
    C_.tube([T(.092*math.cos(rad(a)), .118, .745+.095*math.sin(rad(a))) for a in range(0, 181, 15)], .008, black, 8)
driver(SX, SY, SZ); C_.done()

# ---------- chassis, wheel wells, tanks between the wheels
P = Part("chassis"); P.box((-.615, -.062, .40), (.615, -.02, .93), dark, 0); P.box((-.215, -1.44, .33), (.215, .0, .47), iron, .01); P.box((-.36, -.05, .36), (.36, 2.02, .93), dark, 0)
def well(cy, x0, x1, a0=-8, a1=188):
    A = [rad(a) for a in range(a0, a1+1, 14)]; r = WA+.012
    for g in (1, -1): P.rings([[(g*x, cy+r*math.cos(a), WR+r*math.sin(a)) for x, r in ((x0, r), (x1, r), (x1, r+.012), (x0, r+.012))] for a in A], dark); P.panel([[(cy+r*math.cos(a), WR+r*math.sin(a)) for a in A]], lambda u, v, d: V((g*(x0+d), u, v)), dark, .01, flip=g < 0)
well(AX[0], .262, .60, 0, 180); well(AX[1], .37, .625)
SK = rounded([(-.045, .33), (.885, .33)], .0) if 0 else [(-.045, .345), (AX[1]-WA-.012, .345)]+[q for q in arch(AX[1], WA+.012)[::-1] if q[1] > .36]+[(AX[1]+WA+.012, .42), (1.99, .42), (1.99, .905), (-.045, .905)]
SK = [(-.03, .42)]+SK[1:]; SK = SK[:1]+[(.05, .345)]+SK[1:]
for g, nm in ((1, "left"), (-1, "right")):
    P.ext(SK, "x", g*.40, g*.628, char, .014, 3)
    lip = arch(AX[1], WA+.045, 6, 174, 6)+arch(AX[1], WA+.002, 6, 174, 6)[::-1]; P.panel([lip], lambda a, b, d: V((g*(.648+d), a, b)), rubber, .05, r=.005, flip=g < 0)
    # the tank's pressings: raised ribs, straps, filler, level tube
    for y0, y1 in ((.03, .25), (.285, .505), (.54, .76)):
        s_ = .0; P.panel([rounded([(y0+.02, .43), (y1+.02, .43), (y1+.045 if y1 > .7 else y1+.02, .66), (y0+.02, .66)], .03), grow(rounded([(y0+.02, .43), (y1+.02, .43), (y1+.045 if y1 > .7 else y1+.02, .66), (y0+.02, .66)], .03), -.016)], lambda a, b, d: V((g*(.634+d), a, b)), char, .012, r=.003, flip=g < 0)
        P.cyl((g*.62, (y0+y1)/2+.02, .545), (g*.632, (y0+y1)/2+.02, .545), .030, black, 20, .004)
    P.box((g*.60, -.03, .70), (g*.640, .87, .735), black, .008, 3); P.box((g*.60, -.03, .775), (g*.636, .87, .795), black, .006)
    P.box((g*.55, -.05, .912), (g*.652, 2.0, .936), steel, .005)                                 # rail between tank and container
    for y in (.10, .75, 1.90): P.bolt((g*.652, y, .924), (g, 0, 0), .010, iron)
    P.box((g*.632, .40, .845), (g*.640, .52, .885), refla, .004); P.box((g*.632, 1.86, .845), (g*.640, 1.96, .885), refla, .004)
    P.box((g*.50, 1.785, .43), (g*.645, 1.965, .60), rubber, .01)
    if g > 0: P.cyl((.60, .70, .83), (.665, .70, .83), .045, black, 24, .008); [P.box((.64, .70-.006+.043*math.cos(a), .83-.006+.043*math.sin(a)), (.664, .70+.006+.043*math.cos(a), .83+.006+.043*math.sin(a)), black, .003) for a in [2*pi*k/8 for k in range(8)]]
    else: P.tube([(-.640, .66, .76), (-.655, .66, .775), (-.655, .66, .885), (-.640, .66, .90)], .007, bluehose, 8, 4)
    P.panel([[(.855, .06), (.87, .06), (.87, .34), (.855, .34)]], lambda a, b, d: V((g*(.52+a-.855), .845+d, b)), rubber, .006) if 0 else P.box((g*.42, 1.775, .20), (g*.635, 1.783, .43), rubber, .002)   # mud flap
P.done()

# ---------- suction mouth between the axles
P = Part("suction_mouth"); my = .42
P.ext(rounded([(my-.20, .055), (my+.20, .055), (my+.20, .10), (my+.10, .19), (my-.10, .19), (my-.20, .10)], .015), "x", -.40, .40, iron, .008); P.ext(rounded([(-.40, .05), (.40, .05), (.40, .12), (.16, .27), (-.16, .27), (-.40, .12)], .02), "y", my-.14, my+.14, iron, .008)
for y in (my-.205, my+.205): P.box((-.42, y-.006, .008), (.42, y+.006, .075), rubber, .002); P.box((-.42, y-.009, .070), (.42, y+.009, .095), steel, .002)
for g in (1, -1):
    P.box((g*.408-.006, my-.20, .008), (g*.408+.006, my+.20, .075), rubber, .002); P.box((g*.43, my-.10, .12), (g*.445, my+.10, .15), steel, .003); P.box((g*.39, my-.02, .12), (g*.44, my+.02, .15), steel, .003)
    for y in (my-.09, my+.09): P.cyl((g*.425, y, .062), (g*.475, y, .062), .060, tyre, 22, .008); P.cyl((g*.473, y, .062), (g*.48, y, .062), .026, steel, 14)
    P.bar((g*.33, my-.12, .17), (g*.33, my-.42, .36), .03, .045, iron, .006); P.tube([(g*.22, my+.12, .20), (g*.22, my+.14, .40)], .007, steel, 6)
P.corrugated([(0, my, .24), (0, my+.03, .32), (0, my+.06, .40)], .105, hosem, .03, 20); P.done()

# ---------- container
P = Part("container"); gp = .94
FM = [(-.025, gp), (.405, gp), (.275, 1.865), (-.025, 1.865)]; HP = [(.440, gp), (2.045, gp), (2.045, 1.05), (1.975, 1.905), (.302, 1.905)]
P.ext(rounded(FM, .02, 3), "x", -HW+.012, HW-.012, orange, .028, 4); P.ext(rounded(HP, .03, 4), "x", -HW, HW, orange, .034, 5)
P.box((-.60, -.01, .95), (.60, 2.0, 1.80), dark, 0); P.box((-.63, -.055, .93), (.63, -.03, 1.80), rubber, .006)
sd = lambda g, x=HW: (lambda a, b, d: V((g*(x+d), a, b)))
for g in (1, -1):
    fl = g < 0; fm = HW-.012
    # front module: a door with louvres, two latches and a hinge rod
    dl = [(.03, .985), (.345, .985), (.235, 1.80), (.03, 1.80)]; P.panel([rounded(dl, .025)], sd(g, fm+.005), orange, .006, r=.002, flip=fl); P.panel([grow(rounded(dl, .025), .007), rounded(dl, .025)], sd(g, fm+.0012), seal, .002, flip=fl)
    P.panel([rr(.065, 1.12, .225, 1.60, .02)], sd(g, fm+.007), black, .004, flip=fl)
    for k in range(15): z = 1.135+k*.030; P.ext([(fm+.004, z), (fm+.004, z+.022), (fm+.016, z+.004), (fm+.016, z)] if g > 0 else [(-fm-.004, z), (-fm-.004, z+.022), (-fm-.016, z+.004), (-fm-.016, z)], "y", .072, .218, black, 0)
    P.cyl((g*(fm+.012), .018, 1.02), (g*(fm+.012), .018, 1.77), .007, steel, 10)
    for z in (1.05, 1.40, 1.74): P.box((g*fm, -.004, z-.022), (g*(fm+.022), .042, z+.022), black, .005)
    for z in (1.05, 1.70): c = .300-(z-1.05)*.12; P.box((g*(fm+.004), c-.035, z-.016), (g*(fm+.020), c+.028, z+.016), black, .006); P.box((g*(fm+.016), c-.03, z-.008), (g*(fm+.030), c+.004, z+.008), steel, .003)
    # hopper: pressed stiffeners, white line, inspection glass, lifting lugs
    for lp in (rounded([(.475, 1.00), (1.985, 1.00), (1.93, 1.84), (.372, 1.84)], .05),): P.panel([lp, grow(lp, -.016)], sd(g, HW+.005), orange, .010, r=.0025, flip=fl)
    P.panel([rounded([(.505, 1.055), (1.93, 1.055), (1.927, 1.105), (.498, 1.105)], .006)], sd(g, HW+.0015), white, .003, flip=fl)
    M = frame((g*HW, 1.195, 1.445), (0, g, 0), (0, 0, 1)); P.text("PUHTAANAPITO", .168, M, white, .0035, .0022, .98, 1.02)
    P.turn([(-.002, .050), (.010, .050), (.013, .045), (.013, .036), (.006, .034), (.006, 0)], (g*HW, 1.79, 1.24), (g, 0, 0), black, 26); P.turn([(.0062, .034), (.0075, 0)], (g*HW, 1.79, 1.24), (g, 0, 0), screen, 26)
    P.cyl((g*(HW-.01), 1.86, .975), (g*(HW+.028), 1.86, .975), .024, steel, 18); P.box((g*HW, 1.81, .945), (g*(HW+.014), 1.91, 1.01), black, .006)   # tipping pivot
    if g > 0: P.tube([(g*.585, .62, 1.90), (g*.585, .62, 1.945), (g*.585, 1.72, 1.945), (g*.585, 1.72, 1.90)], .010, black, 8)                                # rail on the roof
    if g > 0: P.cyl((g*.585, 1.17, 1.90), (g*.585, 1.17, 1.94), .009, black, 8)
# roof of the hopper: air outlet with slats, lid, port of the hand hose
P.panel([rr(-.36, .52, .30, 1.02, .03), rr(-.33, .55, .27, .99, .02)], lambda a, b, d: V((a, b, 1.922+d)), black, .022, r=.004); P.box((-.34, .54, 1.90), (.28, 1.0, 1.909), dark, 0)
for k in range(11): y = .565+k*.039; P.box((-.33, y, 1.912), (.27, y+.018, 1.918), black, .002, M=None)
P.panel([rr(-.20, 1.16, .30, 1.60, .05)], lambda a, b, d: V((a, b, 1.920+d)), orange, .02, r=.006)
for x in (-.08, .18): P.box((x-.03, 1.135, 1.90), (x+.03, 1.20, 1.930), black, .006)
P.box((.02, 1.57, 1.905), (.09, 1.63, 1.935), black, .006); P.done()

# ---------- rear hatch and what hangs on it
P = Part("hatch"); HT = [(2.060, .955), (2.125, .965), (2.128, 1.05), (2.064, 1.83), (2.035, 1.905), (1.990, 1.905)]
P.ext(rounded(HT, .02, 4), "x", -HW+.004, HW-.004, orange, .022, 4); P.ext([(2.040, .955), (2.062, .955), (1.994, 1.898), (1.972, 1.898)], "x", -HW+.010, HW-.010, rubber, .004)
U = V((0, 2.064-2.128, 1.83-1.05)).normalized(); O = V((0, 2.128, 1.05)); Q = frame(O, (-1, 0, 0), U)       # u to the viewer's right, v up, n outward
P.M = Q; hv = 1.83-1.05
flat = lambda o: (lambda a, b, d: V((a, b, d+o)))
fr = rr(-.555, .115, .555, .735, .05); P.panel([fr, grow(fr, -.030)], flat(.012), orange, .016, r=.004)
P.text("PUHTAANAPITO", .088, Matrix.Translation((-.055, .53, 0)), white, .0018, .0015, .98, 1.02)
def stripe(c):                                                       # red and white, falling to both sides
    return red if math.floor((abs(c.x)-c.y)/.075) % 2 else white
xs = [k*.075/4 for k in range(-31, 32)]
P.panel([rr(-.60, -.065, .60, .055, .008)], flat(.004), white, .006); 
for g in (1, -1):
    for k in range(8):
        a = .012+k*.150-.12; w = .075; q = [(a, -.060), (a+w, -.060), (a+w+.11, .050), (a+.11, .050)]; lo, hi = .004, .595
        o = []
        for e0, e1 in zip(q, q[1:]+q[:1]):                            # clip to the board
            for lim, s_ in ((None, 0),): o.append(e0)
        def clip(pl, c, keep):
            r_ = []
            for p0, p1 in zip(pl, pl[1:]+pl[:1]):
                i0, i1 = keep(p0[0]), keep(p1[0])
                if i0: r_.append(p0)
                if i0 != i1: t = (c-p0[0])/(p1[0]-p0[0]); r_.append((c, p0[1]+(p1[1]-p0[1])*t))
            return r_
        o = clip(o, lo, lambda x: x >= lo); o = clip(o, hi, lambda x: x <= hi) if o else o
        if len(o) > 2 and abs(area(o)) > 1e-5: P.panel([[(g*x, y) for x, y in o]], flat(.0055), red, .001)
for u in (-.40, .40):                                               # hinges over the top edge
    P.box((u-.035, .60, .0), (u+.035, .80, .016), black, .005); P.box((u-.028, .79, -.05), (u+.028, .835, .010), black, .006); P.cyl((u-.05, .825, -.045), (u+.05, .825, -.045), .016, steel, 14)
    for v in (.64, .70, .75): P.bolt((u, v, .016), (0, 0, 1), .010, steel)
for u in (-.50, .36):                                               # toggle latches at the foot
    P.box((u-.035, .070, .0), (u+.035, .110, .020), black, .005); P.box((u-.012, .062, .016), (u+.012, .185, .032), steel, .005, 3); P.cyl((u-.030, .090, .026), (u+.030, .090, .026), .008, steel, 12); P.box((u-.022, .170, .012), (u+.022, .200, .036), redcap, .007, 3)
P.tube([(-.16, .235, 0), (-.16, .235, .045), (.16, .235, .045), (.16, .235, 0)], .010, black, 10)           # grab handle
P.M = None; P.done()

# hand suction hose: from its port on the roof, over the edge, down to its nozzle in a holder on the right
P = Part("hand_hose"); q = lambda u, v, n: Q @ V((u, v, n)); hr = .058; hu = .455
P.turn([(0, 0), (0, .085), (.02, .085), (.024, .070), (.075, .068)], (-.47, .60, 1.903), UP, black, 26)
P.corrugated([(-.47, .60, 1.965), (-.47, .65, 2.03), (-.475, .80, 2.025), (-.475, 1.10, 1.972), (-.465, 1.45, 1.970), (-.46, 1.80, 1.985), (-.455, 2.03, 1.985), q(hu, .82, .105), q(hu, .72, .088), q(hu, .585, .082)], hr, hosem, .026, 14)
a, b = q(hu, .60, .082), q(hu, .10, .078); w = (b-a).normalized()
P.turn([(0, 0), (0, .066), (.010, .068), (.050, .068), (.058, .058), (.066, .052, steel), (.30, .052, steel), (.302, .056), (.33, .056), (.335, .052, steel), (.40, .056, steel), (.415, .064), (.455, .068), (.462, .060), (.440, .050), (.30, .046)], a, w, black, 26)
P.tube([a+w*.12+V((-.0, .05, 0)), a+w*.13+V((0, .095, 0)), a+w*.25+V((0, .095, 0)), a+w*.26+V((0, .05, 0))], .009, black, 8)
P.M = Q
for v in (.46, .245): P.box((hu-.075, v-.016, .0), (hu+.075, v+.016, .022), black, .006); P.panel([[(hu+.066*math.cos(rad(t)), .080+.066*math.sin(rad(t))) for t in range(-90-55, 180+45, 12)]+[(hu+.058*math.cos(rad(t)), .080+.058*math.sin(rad(t))) for t in range(180+44, -90-56, -12)]], lambda a, b, d: V((a, v+.012+d, b)), rubber, .024) if 0 else P.turn([(-.014, .0535), (-.014, .064), (.014, .064), (.014, .0535)], (hu, v, .0795), (0, 1, 0), rubber, 26)
P.M = None
for y in (1.10, 1.62): P.box((-.545, y-.016, 1.90), (-.395, y+.016, 1.926), black, .005); P.turn([(-.012, .056), (-.012, .068), (.012, .068), (.012, .056)], (-.473, y, 1.972), (0, 1, 0), rubber, 24)
P.done()

# ---------- tail: engine cover, lamps, bumper, plate
P = Part("tail"); P.box((-.36, 1.90, .44), (.36, 2.03, .92), dark, 0)
ty_ = 2.115; back = lambda o: (lambda a, b, d: V((-a, ty_+d+o, b))); GR = rr(-.335, .545, .335, .855, .035)
P.panel([rounded([(-.632, .50), (.632, .50), (.632, .915), (-.632, .915)], .035), GR], back(0), char, .06, r=.012); P.box((-.632, 1.95, .50), (.632, 2.065, .915), char, .02, 3) if 0 else None
for g in (1, -1): P.box((g*.42, 1.98, .495), (g*.628, 2.07, .912), char, .012)
P.box((-.44, 1.98, .895), (.44, 2.07, .914), char, .004); P.box((-.44, 1.98, .495), (.44, 2.07, .515), char, .004); P.box((-.36, 2.035, .52), (.36, 2.045, .88), dark, 0)
P.panel([grow(GR, .012), grow(GR, -.012)], back(.008), black, .03, r=.004)
for k in range(9): z = .565+k*.0315; P.ext([(ty_-.050, z+.024), (ty_-.044, z+.030), (ty_-.002, z+.006), (ty_-.004, z)], "x", -.33, .33, black, .0015, 1)
for x in (-.11, .11): P.box((x-.006, ty_-.012, .55), (x+.006, ty_+.002, .85), black, .003)
for g in (1, -1):
    cx = g*.485; P.panel([rr(-g*.485-.072, .520, -g*.485+.072, .895, .03)], back(.024), black, .03, r=.008)
    for z0, z1, m in ((.775, .880, lred), (.690, .765, lamb4 if g > 0 else lamb5), (.620, .680, lwh6), (.535, .610, fog11)): P.panel([rr(-cx-.056, z0, -cx+.056, z1, .014)], back(.032), m, .012, r=.004)
P.box((-.62, 2.09, .335), (.62, 2.175, .465), black, .018, 3); P.box((-.30, 2.02, .36), (.30, 2.10, .44), iron, .006)
for g in (1, -1): P.panel([rr(-g*.52-.055, .375, -g*.52+.055, .425, .01)], back(.066), reflr, .006, r=.002); P.box((g*.30, 1.70, .37), (g*.36, 2.10, .43), iron, .006)
plate(P, frame((.12, 2.174, .400), (-1, 0, 0), UP)); P.box((.05, 2.165, .462), (.19, 2.192, .478), black, .004); P.box((.07, 2.176, .457), (.17, 2.190, .463), plate12, .001)
P.tube([(-.24, 2.12, .345), (-.24, 2.165, .30), (-.20, 2.18, .275), (-.16, 2.165, .30), (-.16, 2.12, .345)], .013, iron, 10, 5)                       # towing eye
P.tube([(-.40, 1.80, .30), (-.40, 2.05, .30), (-.40, 2.13, .285), (-.40, 2.165, .262)], .026, steel, 16, 5); P.cyl((-.40, 1.60, .30), (-.40, 1.88, .30), .055, iron, 20, .015)
P.done()

# ---------- wheels
part = 0
for ai, cy in enumerate(AX):
    for g, nm in ((1, "left"), (-1, "right")):
        P = Part("wheel_%s_%s" % (("front", "rear")[ai], nm)); t = .110; c = (g*WX, cy, WR)
        P.turn([(-t, 0, dark), (-t, .20, tyre), (-t*1.03, .285, tyre), (-t*1.0, .318, tyre), (-t*.94, .337, tyre), (-t*.82, .347, tyre), (-t*.70, .35, tyre), (-.042, .35, seal), (-.037, .342, seal), (-.027, .342, seal), (-.022, .35, tyre), (.022, .35, seal), (.027, .342, seal), (.037, .342, seal), (.042, .35, tyre), (t*.70, .35, tyre), (t*.82, .347, tyre), (t*.94, .337, tyre), (t*1.0, .318, tyre), (t*1.03, .285, tyre), (t+.001, .240, tyre), (t-.006, .222, rim), (t+.002, .219, rim), (t+.001, .210, rim), (t-.012, .203, rim), (t-.050, .195, rim), (t-.066, .182, rim), (t-.060, .168, rim), (t-.022, .128, rim), (t-.014, .112, rim), (t-.014, .100, rim), (t-.028, .088, rim), (t-.030, .060, black), (t+.004, .056, black), (t+.010, .048, black), (t+.010, 0, black)], c, (g, 0, 0), tyre, 56)
        for k in range(8):
            a = 2*pi*(k+.5)/8; sl = [(.022*math.cos(rad(q)), .013*math.sin(rad(q))) for q in range(0, 360, 30)]      # slots in the steel disc
            n = V((g*.72, math.cos(a)*.69, math.sin(a)*.69)).normalized(); o = V((c[0]+g*(t-.040), cy+.149*math.cos(a), WR+.149*math.sin(a))); P.panel([sl], lambda u, v, d: V((u, v, d)), dark, .002, M=frame(o+n*.0015, V((1, 0, 0)).cross(n), n.cross(V((1, 0, 0)).cross(n)).normalized()))
            a = 2*pi*k/8
            if k % 1 == 0 and k < 8: o = V((c[0]+g*(t-.030), cy+.076*math.cos(a), WR+.076*math.sin(a))); P.turn([(0, 0), (0, .012), (.014, .012), (.018, .008), (.024, .007), (.024, 0)], o, (g, 0, 0), steel, 6)
        P.done()

# ---------- brush gear: cross-beam, two arms with links, cylinder, spring, motor and hoses
BC = {1: V((.475, -1.90, .285)), -1: V((-.475, -1.90, .285))}; TILT = rad(4); BR = .455
P = Part("brush_beam"); P.box((-.36, -1.50, .335), (.36, -1.42, .425), iron, .008); P.box((-.21, -1.555, .35), (.21, -1.49, .50), iron, .010)
CH = rounded([(-.155, .43), (.155, .43), (.115, .655), (-.115, .655)], .02); yb = -1.70
P.ext(CH, "y", yb, yb+.012, white, .002)
for x0, x1 in ((0, .055), (.11, .165)):                              # chevrons on the shield
    for g in (1, -1): lp = [(g*x0, .436), (g*x1, .436), (g*max(x1-.10, 0) if x1-.10 > 0 else 0, .650), (g*max(x0-.10, 0), .650)]; lp = [(max(-.145+(z-.43)*.18, min(.145-(z-.43)*.18, x)), z) for x, z in lp]; lp = [p for i, p in enumerate(lp) if p not in lp[:i]]; abs(area(lp)) > 1e-5 and P.panel([lp], lambda a, b, d: V((a, yb-.001-d, b)), red, .001)
for x in (-.08, .08): P.bar((x, -1.54, .46), (x, yb+.01, .52), .02, .03, iron, .004)
for g in (1, -1): P.cyl((g*.30, -1.505, .335), (g*.30, -1.505, .50), .024, steel, 16); P.box((g*.30-.045, -1.545, .355), (g*.30+.045, -1.475, .475), iron, .012)
for i, x in enumerate((-.19, -.15, -.11, .11, .15, .19)): P.cyl((x, -1.555, .47), (x, -1.59, .478), .011, steel, 10); P.cyl((x, -1.59, .478), (x, -1.612, .483), .014, (redcap, bluecap)[i % 2], 12)
P.done()
for g, nm in ((1, "left"), (-1, "right")):
    bc = BC[g]; P = Part("brush_arm_"+nm); pz = .415; pv0 = V((g*.30, -1.505, pz)); hd = V((bc.x, bc.y+.005, pz)); d = (hd-pv0).normalized(); sdv = d.cross(UP)
    for o_, z in ((.042, 0), (-.042, 0)): P.bar(pv0+sdv*o_+d*.03, hd+sdv*o_-d*.02, .016, .042, iron, .004)                          # the pair of links
    for t in (.03, .30): c = pv0+d*t+UP*0; P.cyl(c-sdv*.062, c+sdv*.062, .012, steel, 14); 
    P.box((hd.x-.075, hd.y-.065, pz-.030), (hd.x+.075, hd.y+.065, pz-.012), iron, .006)
    ax = V((g*math.sin(TILT)*.6, -math.sin(TILT), 0)); axis = (UP-ax*1.0).normalized()                 # the disc leans forward and out
    ax_up = V((-ax.x, -ax.y, 1)).normalized(); mo = bc+ax_up*.030
    P.turn([(0, 0), (0, .078), (.014, .078), (.018, .052), (.088, .052), (.094, .058), (.112, .058), (.118, .044), (.160, .040), (.166, .030), (.166, 0)], mo, ax_up, motor, 24)
    for k in range(4): a = pi/4+k*pi/2; P.bolt(mo+V((.064*math.cos(a), .064*math.sin(a), .013)), ax_up, .009, steel)
    # lift cylinder with a bright rod, and a coil spring beside it
    a, b = V((g*.17, -1.545, .505)), pv0+d*.25+UP*.075; m_ = a.lerp(b, .58); P.cyl(a, m_, .021, iron, 18); P.cyl(m_, m_+(b-a).normalized()*.012, .024, steel, 18); P.cyl(m_, b, .009, chrome, 12); P.cyl(b-sdv*.03, b+sdv*.03, .011, steel, 12); P.bar(b-UP*.07, b+UP*.012, .022, .022, iron, .004, up=(0, 1, 0)); P.box(a-V((.02, .02, .03)), a+V((.02, .025, .02)), iron, .005)
    s0, s1 = pv0+sdv*.075*1+UP*.050+d*.02, pv0+d*.30+sdv*.075+UP*.012; ln = (s1-s0).normalized(); e1 = ln.cross(UP).normalized(); e2 = ln.cross(e1); N = 11*8
    P.tube([s0.lerp(s1, .12+.76*i/N)+(e1*math.cos(2*pi*i/8)+e2*math.sin(2*pi*i/8))*.0135 for i in range(N+1)], .0032, steel, 5); P.cyl(s0, s0.lerp(s1, .14), .006, steel, 8); P.cyl(s0.lerp(s1, .86), s1, .006, steel, 8); P.cyl(s0-sdv*.05, s0+sdv*.008, .008, steel, 8); P.cyl(s1-sdv*.05, s1+sdv*.008, .008, steel, 8)
    arm = P; P = Part("brush_hoses_"+nm)
    # hoses from the bulkhead to the motor, in two loops of their own
    top = mo+ax_up*.135
    for i, (x0, dz, sw, r_) in enumerate(((.19, .23, .045, .0095), (.15, .18, -.02, .0095), (.11, .13, .01, .0065))):
        s = V((g*x0, -1.605, .482)); e = top+V((g*(-.03), .05-.05*i, 0)); mid = (s+e)/2+UP*dz*.62+sdv*sw
        P.tube([s, s+V((g*.012, -.03, .010)), mid, e+V((-g*.04, .02, .055)), e+V((0, 0, .010))], r_, hosem if i < 2 else bluehose, 9, 8); P.cyl(e-UP*.012, e+UP*.022, r_+.0055, steel, 10)
    P.done(); P = arm
    # spray pipe with two nozzles ahead of the brush
    n0 = hd+V((g*.02, -.055, .0)); npt = V((bc.x+g*.02, bc.y-.30, .345)); P.tube([n0, n0+V((0, -.09, .012)), npt+V((0, .06, .012)), npt], .007, steel, 8, 5); P.cyl(npt-V((.10, 0, 0)), npt+V((.10, 0, 0)), .009, steel, 10)
    for x in (-.075, .075): c = npt+V((x, 0, 0)); P.turn([(0, 0), (0, .012), (.018, .012), (.022, .008), (.032, .006), (.032, 0)], c, (0, -.5, -1), bluecap, 12)
    P.done()
    # the brush itself: disc, hub, bristles. Turned about ax_up through bc
    X = Matrix.Translation(bc) @ V((0, 0, 1)).rotation_difference(ax_up).to_matrix().to_4x4(); P = Part("brush_"+nm); P.M = X
    P.turn([(-.022, 0), (-.020, .260, worn), (-.012, .268, worn), (.006, .268, worn), (.014, .262), (.020, .225), (.022, .076, motor), (.030, .070, motor), (.030, 0)], (0, 0, 0), UP, iron, 48)
    for k in range(6): a = k*pi/3; P.box((-.008, .075, .016), (.008, .245, .032), iron, .004, M=Matrix.Rotation(a, 4, "Z")); P.bolt((.15*math.cos(a+pi/6), .15*math.sin(a+pi/6), .021), UP, .012, steel)
    P.turn([(-.228, 0), (-.228, .350), (-.18, .325), (-.10, .278), (-.018, .240), (-.018, 0)], (0, 0, 0), UP, core, 40); P.M = None; P.done()
    P = Part("brush_bristles_"+nm); P.M = X; h = bc.z; bm = bmesh.new(); mi = [P.mi(m) for m in YEL]
    for rr_, cnt, tip in ((.252, 52, .448), (.226, 44, .418), (.196, 34, .380)):
        for k in range(cnt):
            a = 2*pi*(k+R.random()*.35)/cnt; kind = R.choices((0, 1, 2), (5, 3, 2))[0]
            for j in range(10):
                da = R.gauss(0, .042); q0 = rr_+R.uniform(-.010, .010); a_ = a+da*.35; spread = a+da+R.gauss(0, .028)+g*.10; tr = tip+R.gauss(0, .014); ln = h+R.uniform(-.018, .010); w0 = R.uniform(.0026, .0036); mk = mi[kind if R.random() < .75 else R.randrange(3)]
                p0 = V((q0*math.cos(a_), q0*math.sin(a_), -.016)); p3 = V((tr*math.cos(spread), tr*math.sin(spread), -ln)); od = V((math.cos(a), math.sin(a), 0)); sd_ = V((-od.y, od.x, 0)); pts = []
                for u in (0, .36, .72, 1): f = u*(.72+.10*u)+.18*u**4; p = V((p0.x+(p3.x-p0.x)*f, p0.y+(p3.y-p0.y)*f, p0.z+(p3.z-p0.z)*(u*1.08-.08*u**3))); pts.append(p)
                Rn = [[bm.verts.new(p+(od*math.cos(2*pi*i/3)+sd_*math.sin(2*pi*i/3))*w0*w) for i in range(3)] for p, w in zip(pts[:3], (1, .95, .8))]; tipv = bm.verts.new(pts[3])
                for A_, B_ in zip(Rn, Rn[1:]):
                    for i in range(3): bm.faces.new([A_[(i+1) % 3], A_[i], B_[i], B_[(i+1) % 3]]).material_index = mk
                for i in range(3): bm.faces.new([Rn[-1][(i+1) % 3], Rn[-1][i], tipv]).material_index = mk
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces); P.take(bm); P.M = None; P.done(80, False)
    print("BRUSH", nm, "centre", [round(v, 4) for v in bc], "axis", [round(v, 4) for v in ax_up], "nozzle", [round(v, 3) for v in npt])

exec(open(H+"/finish.py").read())
