# SPDX-License-Identifier: GPL-3.0-or-later
"""Close-up of the hearse. Nose at -Y, origin on the ground at the plan centre. The coffin is its own model (coffin.py).
    Blender -b --factory-startup -P hearse.py"""
import sys, os
H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, H); sys.dont_write_bytecode = True
exec(compile(open(H+"/kit.py").read(), "kit.py", "exec"))
rim = mat("rim_silver", (150, 152, 154), .32, .5, **K); import functools, time; T0 = time.time()
curtain = mat("cloth_strap_curtain", (186, 180, 168), .9, **K); wood = mat("trim_black_wood", (74, 48, 32), .45, **K); steel = mat("alu_rail", (186, 188, 190), .28, .7, **K); drl = mat("lamp_white", (232, 236, 240), .1)
FW, RWH = AX
BODY = build(.02); full = Sheet(BODY); rest = Sheet(BODY)
arch = lambda p: np.minimum.reduce([np.where(p[:, 0] > .45, np.hypot(p[:, 1]-a, p[:, 2]-WR)-AR, 1.0) for a in AX]); rest.M = cut(rest.M, neg(arch))

# ---------- outlines
aft = lambda f: lambda p: np.maximum(f(p), 2.2-p[:, 1])
HL = uz([(.458, .692), (.80, .694), (1.335, .706), (1.262, .832), (.98, .812), (.462, .802)], uf, [.02, .03, .03, .03, .03, .025], False)
TL = aft(xz([(.730, 1.058), (.806, 1.066), (.700, 1.700), (.627, 1.708)], .014))
GR = xz([(-.5, .652), (.352, .652), (.412, .800), (-.5, .800)], .02, False); GRI = grown(GR, -.018)
LG = xz([(-.5, .302), (.395, .302), (.425, .436), (-.5, .436)], .018, False)
DR = uz([(.488, .470), (.792, .474), (.800, .524), (.478, .524)], uf, .012, False)
RL = uz([(.655, .498), (1.035, .498), (1.035, .560), (.665, .560)], ur, .012)
scr = lambda p: ws(p[:, 2])+SWG*p[:, 0]**2
SCR = lambda p: np.maximum.reduce([np.where(p[:, 1] < .3, 0, 1)+poly2(soft([(-.9, .90), (.770, .90), (.768, 1.00), (.688, 1.432), (-.9, 1.462)], [0, 0, 0, .05, 0]))(p[:, 0], p[:, 2]), -1.512+.155*p[:, 0]**2-p[:, 1]])
cw = lambda x: -1.512+.155*x**2
COWL = lambda p: np.maximum.reduce([p[:, 0]-.768, (cw(p[:, 0])-.080)-p[:, 1], p[:, 1]-cw(p[:, 0]), .8-p[:, 2]])
BON = lambda p: np.maximum.reduce([p[:, 0]-(.800+.055*(p[:, 1]+1.5)), nz(.822)+bowf(p[:, 0], .75)+.014-p[:, 1], p[:, 1]-(cw(p[:, 0])-.083), .72-p[:, 2]])
SG = yz([(-1.235, 1.012), (-.275, 1.034), (-.275, 1.412), (-.47, 1.394), (-.60, 1.340), (-1.120, 1.088)], [.03, .02, .05, .12, .12, .04])
SA = yz([(.10, 1.034), (2.375, 1.042), (2.205, 1.585), (2.09, 1.640), (.22, 1.632), (.10, 1.565)], [.03, .04, .05, .04, .05, .05])
RW = aft(xz([(-.8, 1.075), (.700, 1.075), (.604, 1.695), (-.8, 1.705)], [0, .05, .05, 0]))
TG = lambda p: np.maximum(2.2-p[:, 1], poly2(soft([(-.9, .662), (.735, .662), (.752, 1.030), (.718, 1.055), (.614, 1.715), (.590, 1.792), (-.9, 1.800)], [0, .05, .02, .02, .02, .04, 0]))(p[:, 0], p[:, 2]))
FD = yz([(-1.468, .318), (-.205, .318), (-.205, 1.468), (-.47, 1.446), (-.625, 1.392), (-1.225, 1.105), (-1.468, 1.012)], [.05, .02, .05, .12, .12, .10, .03])
LOW = lambda p: p[:, 2]-.292
FB = lambda p: np.maximum(p[:, 1]-FW, p[:, 2]-.690); RB = lambda p: np.maximum(RWH-p[:, 1], p[:, 2]-.645)
FEN = lambda p: np.maximum.reduce([p[:, 1]+1.468, .3-p[:, 2], p[:, 2]-1.10, p[:, 1]*0-1])
skinx = lambda p: gx(np.maximum(p[:, 2], 1.0))-.29*np.maximum(p[:, 2]-1.06, 0)*(1-step(-.46, .13, p[:, 1]))
FRONTR = lambda p: np.maximum(grown(FD, .003)(p), skinx(p)-.185-p[:, 0])
TAILR = lambda p: np.maximum(grown(TG, .003)(p), 2.36-p[:, 1])
regions(FRONTR, TAILR)

# ---------- skin: each panel leaves the sheet it is cut from
S_ = Skin("skin"); sk = Skin("glass")
for f in (HL, TL): rest.split(f, .002)
for f in (GR, LG, DR, RL): rest.split(f, 0)
rest.split(LOW, .002).put(S_, black, .055)
screen_ = rest.split(SCR, .002); cowl = rest.split(COWL, .002); bon = rest.split(BON); sg_ = rest.split(SG, .002); sa_ = rest.split(SA, .002)
bon.put(S_, paint, .16); cowl.put(S_, black, .25, lift=-.010)
tg = rest.split(TG); rwin = tg.split(RW, .001)
PLATE = aft(xz([(-.4, .700), (.292, .700), (.292, .836), (-.4, .836)], .018)); tg.split(PLATE, 0); pocket(S_, BODY, PLATE, .022, paint, paint, .5)
HB = aft(xz([(-.4, 1.727), (.205, 1.727), (.198, 1.781), (-.4, 1.781)], .012)); tg.split(HB, 0); pocket(S_, BODY, HB, .012, black, None, .5)
tg.put(S_, paint, .18, back=lining)
rest.split(FB).put(S_, paint, .17); rest.split(RB).put(S_, paint, .17); rest.split(FD).put(S_, paint, .15); rest.split(FEN).put(S_, paint, .2)
FUEL = lambda p: np.where((p[:, 0] > .6), poly2(soft([(2.50, .775), (2.655, .775), (2.655, .875), (2.50, .875)], .025))(p[:, 1], p[:, 2]), 1.0)
rest.put(S_, paint, .11)
JOINTS = either(*[(lambda f: lambda p: np.abs(f(p))-.016)(f) for f in (BON, TG, FB, RB, FD, LOW, FEN, TL, HL, SCR, COWL)])
j = Sheet(cut(cut(BODY, neg(arch)), JOINTS)); j = j.inside(neg(either(grown(HL, -.002), grown(TL, -.002), GR, LG, DR, RL, grown(SG, -.002), grown(SA, -.002), grown(SCR, -.03), grown(RW, -.02))))
inner = either(grown(FRONTR, -.016), grown(TAILR, -.016))
for fn, force in ((neg(inner), 0), (grown(FRONTR, -.016), 1), (grown(TAILR, -.016), 2)): V, F = thin(cut(j.M, fn), .11); S_.force = force; S_.add(V-normal(V)*.012, F, normal(V), seal)
S_.force = None
pane(screen_, SCR, .034, glf); pane(rwin, RW, .040, glr)
for sheet, w, g, band in ((sg_, SG, glf, .016), (sa_, SA, glr, .030)):
    w = grown(w, -band); a = sheet.split(w, 0); V, F = thin(a.M, .10); N = normal(V); sk.add(V-N*.009, F, N, g); pocket(S_, BODY, w, .010, seal, None, .4); sheet.put(S_, gloss, .25, lift=-.003, thick=.02)
line(S_, grown(SG, -.003), chrome, .006, .004, .25); line(S_, grown(SA, -.003), chrome, .007, .005, .25)          # a bright frame round the side windows

# ---------- mouldings
DS = cut(BODY, neg(arch))
line(S_, lambda p: np.where((p[:, 2] < 1.02) & (p[:, 0] > .5), p[:, 2]-.952, 1.0), chrome, .0045, .003, .25, lambda p: np.where((p[:, 1] > -1.45) & (p[:, 1] < 2.42) & (np.abs(p[:, 1]+.205) > .006), -1, 1))
pad(S_, cut(BODY, lambda p: 2.2-p[:, 1]), xz([(-.4, .856), (.300, .856), (.300, .884), (-.4, .884)], .01), chrome, .018, .2, .006, .004, 2)                          # the grip over the plate
print("skin", round(time.time()-T0, 1))

# ---------- grille, intake, lamps
pocket(S_, BODY, GR, .055, black, dark, .4); line(S_, grown(GR, -.006), chrome, .010, .006, .25); pocket(S_, BODY, LG, .06, black, dark, .4)
BARS = [(GRI, .672+i*.0215, .0050, .004, chrome) for i in range(6)]+[(LG, .322+i*.0245, .0045, .010, black) for i in range(5)]
pocket(S_, BODY, TL, .050, black, dark, .5); pocket(S_, BODY, HL, .10, black, dark, .5); pocket(S_, BODY, DR, .03, black, black, .5); pocket(S_, BODY, RL, .035, black, black, .5)
def cell(fn, m, deep=.016, wall=.030, within=TL):
    s = Sheet(cut(finer(BODY, both(fn, within)), both(fn, grown(within, -.010)))); V, F = thin(s.M, .22)
    if not len(F): return print("EMPTY CELL", m)
    N = normal(V); S_.add(V-N*deep, F, N, m); W, G, Q = flange(V, F, N, deep, wall); S_.add(W, G, Q, black)
AMB = (tag(amber, 4), tag(amber, 5)); RED = tag(lred, 3)
for i in range(8): z0 = 1.062+i*.0810; cell(lambda p, z0=z0: np.maximum(z0-p[:, 2], p[:, 2]-z0-.0745), RED)
cell(lambda p: .845-ur(p), AMB, .010, .024, RL); cell(lambda p: ur(p)-.836, tag(lwhite, 6), .010, .024, RL)
cell(lambda p: p[:, 0]*0-1, tag(drl, 9), .006, .02, DR)
cell(lambda p: 1.075-uf(p), AMB, .014, .05, HL)
def cover(fn, m): V, F = thin(cut(BODY, grown(fn, -.003)), .5); N = normal(V); sk.add(V-N*.002, F, N, m); line(S_, grown(fn, -.0025), seal, .005, .0012, .25)
cover(TL, redc); cover(HL, clear); cover(RL, clear)
LAMPS = Kit("lamps"); holes = []
def lampat(x, z): return on(x, float(nz(z)+bowf(x, z)), z)
for x, z, R, m in ((.752, .752, .052, 7), (.572, .747, .049, 8)):
    c, n = lampat(x, z); c0, n0 = np.array(c), np.array(n); holes.append(lambda p, c0=c0, n0=n0, R=R: R*1.02-np.linalg.norm((p-c0)-((p-c0)@n0)[:, None]*n0, axis=1)); w = tag(bowlw, m)
    for sg in (1, -1):
        c, n = lampat(sg*x, z); lathe(LAMPS, [(-.026, R*1.12, refl), (-.018, R*1.09, refl), (-.018, R*1.0, w), (-.034, R*.93, w), (-.048, R*.76, w), (-.057, R*.50, w), (-.060, R*.27, refl), (-.038, R*.25, refl), (-.031, R*.16, refl), (-.029, 0, refl)], c, n)
LAMPS.done(recalc=False)
V, F = thin(cut(BODY, both(grown(HL, -.001), lambda p: uf(p)-1.066, *holes)), .6); N = normal(V); S_.add(V-N*.026, F, N, refl)
S_.sides = (-1,); line(S_, FUEL, seal, .0024, .0005, .3); S_.sides = (1, -1)

# ---------- lining
hi = lambda p: 1.33+.36*step(-.35, .15, p[:, 1])
IN = lambda p: np.maximum.reduce([-1.44-p[:, 1], p[:, 1]-2.42, .03-TAILR(p), .28-p[:, 2], .010-SG(p), .010-SA(p), .004-SCR(p), np.where(p[:, 2] < .9, .5-p[:, 0], -1)])
outside = neg(grown(FRONTR, .004)); was_ = S_.force
for fn, m in ((lambda p: p[:, 2]-.96, dash), (lambda p: np.maximum(.945-p[:, 2], p[:, 2]-hi(p)), lining), (lambda p: hi(p)-.012-p[:, 2], head)):
    for part_ in (grown(FRONTR, -.004), outside):
        V, F = thin(cut(BODY, both(IN, fn, part_)), .09); N = normal(V); S_.force = None if part_ is not outside else 0; S_.add(V-N*(.036 if m is dash else .040 if m is lining else .044), F[:, ::-1], -N, m)
S_.force = was_
for f, part_ in ((SG, grown(FRONTR, -.004)), (SA, lambda p: p[:, 0]*0-1), (SCR, lambda p: p[:, 0]*0-1), (RW, lambda p: p[:, 0]*0-1)): V, F = thin(cut(BODY, both(part_, lambda p, f=f: np.abs(f(p)+.002)-.026)), .18); N = normal(V); S_.add(V-N*.030, F[:, ::-1], -N, lining)
for f in (FRONTR, TAILR):                                       # the edge of what opens, and the painted frame it closes on
    V, F = thin(cut(BODY, both(grown(f, -.004), neg(arch))), .2); N = normal(V); W, G, Q = flange(V, F, N, .012, .046); S_.add(W, G, Q, dark)
    V, F = thin(cut(BODY, grown(f, .0045)), .2); N = normal(V); W, G, Q = flange(V, F, N, .002, .060); S_.stay = True; S_.add(W, G[:, ::-1], -Q, paint); S_.stay = False
S_.done(); sk.done(); print("surface parts", sum(len(q) for q in S_.F), sum(len(q) for q in sk.F), sorted(((n, k) for k, n in COUNT.items()), reverse=True)[:12], round(time.time()-T0, 1))

# ---------- solids outside
T = Kit("trim"); nosey = lambda x, z: float(nz(z)+bowf(x, z))
def reach(fn, z): x = np.linspace(0, .8, 400); f = fn(np.stack([x, x*0-2.7, x*0+z], 1)); return float(x[f <= 0].max())
for fn, z, h, d, m in BARS:
    e = reach(fn, z)+.004; loft(T, [[Vec((x, nosey(x, z)+d+a, z+b)) for a, b in ((.030, -h), (.004, -h), (0, -h*.5), (0, h*.5), (.004, h), (.030, h))] for x in [e*(-1+k/8) for k in range(17)]], m)
slab(T, -.016, .016, float(nz(.73))-.004, float(nz(.73))+.03, .660, .796, chrome, .008)
for a, b, h, d, m in ((-.184, .184, .017, -.004, tag(lred, 2)),):      # the high brake lamp in its slot
    zc = 1.754; loft(T, [[Vec((x, float(rw(zc+t))-float(bowr(x))+d+k, zc+t)) for t, k in ((-h, -.02), (-h, 0), (h, 0), (h, -.02))] for x in [a+(b-a)*k/12 for k in range(13)]], m)
for sg in (1, -1):
    for cy, cz in HANDLES:
        cy += .012; ys = [cy-.098, cy-.090, cy-.075, cy-.04, cy, cy+.04, cy+.070, cy+.082, cy+.088]; off = [-.010, .006, .020, .027, .029, .027, .021, .008, -.010]; w = [float(wz(cz)+wy(y)) for y in ys]
        tubes(T, [(sg*(a+o), y, cz+.004) for y, a, o in zip(ys, w, off)], [.010, .0125, .0135, .014, .014, .014, .0135, .0125, .010], chrome, 12, .95)
loft(T, [[Vec((x*w, y0+k*.05, float(rc(2.2))-.004+h)) for x, k in ((1, 0), (.8, .5), (.4, 1), (-.4, 1), (-.8, .5), (-1, 0), (-.6, -.6), (.6, -.6))] for h, w, y0 in ((0, .026, 2.20), (.012, .020, 2.21), (.028, .011, 2.225), (.040, .005, 2.24), (.045, .002, 2.245))], black)
for sg in (1, -1):                                              # mirrors
    cx, cz, y1 = sg*.978, 1.062, -1.225; ring = lambda k, y, r, kz=1: [Vec((cx+a*k, y, cz+c*kz)) for a, c in rr(-.096, -.060, .096, .060, r, 6)]
    rows = [ring(.42+.58*math.sin(t*math.pi/2), y1-.012-.105*math.cos(t*math.pi/2), .040, .36+.64*math.sin(t*math.pi/2)) for t in (0, .12, .27, .42, .57, .72, .86, 1)]
    loft(T, rows, paint, False); T.face(rows[0][::-1], paint); r2 = [rows[-1], ring(1, y1, .040), ring(.95, y1+.002, .038, .93)]; loft(T, r2, black, False); r3 = [r2[-1], ring(.92, y1-.010, .036, .90)]; loft(T, r3, black, False); T.face(r3[-1], mirror)
    tubes(T, [(sg*.848, -1.270, 1.005), (sg*.885, -1.272, 1.014), (sg*.925, -1.275, 1.026)], [.040, .032, .030], black, 14, .6)
    loft(T, [[Vec((sg*(.9785+x), y1-.118+dy+.018*(1-(1-abs((x-.045)/.05))), 1.0555+z)) for dy, z in ((-.0045, -.010), (-.0045, .010), (.03, .010), (.03, -.010))] for x in (0, .02, .045, .07)], AMB[0 if sg > 0 else 1])
def onscreen(x, z, d): s = 1e-3; y = float(ws(z))+SWG*x*x; t = (float(ws(z+s))-float(ws(z)))/s; n = Vec((2*SWG*x, -1, t)).normalized(); return Vec((x, y, z))+n*d
def onback(x, z, d): s = 1e-3; y = float(rw(z))-float(bowr(x)); t = (float(rw(z+s))-float(rw(z)))/s; n = Vec((0, 1, -t)).normalized(); return Vec((x, y, z))+n*d
for px, x0, x1, z1 in ((.56, .62, -.02, 1.090), (-.10, -.05, -.67, 1.094)):
    q = lambda t: onscreen(x0+(x1-x0)*t, 1.044+(z1-1.044)*t-.012*math.sin(t*math.pi), .012); piv = Vec((px+.03, cw(px)-.035, float(hc(cw(px)-.035))-.075*px*px-.004)); mid = q(.48)+Vec((0, -.004, .012))
    tubes(T, [piv+Vec((0, 0, -.02)), piv+Vec((0, 0, .014))], [.016, .013], black, 12); tubes(T, [piv+Vec((0, 0, .010)), piv*.6+mid*.4+Vec((0, -.006, .012)), mid], [.0095, .008, .005], black, 8, .6); tubes(T, [q(k/10) for k in range(11)], [.0055]*11, seal, 6, 1.3); tubes(T, [q(k/10)+Vec((0, -.004, .008)) for k in range(1, 10)], [.0045]*9, black, 6)
P0, P1 = onback(.02, 1.098, .016), onback(-.34, 1.122, .016); tubes(T, [onback(.02, 1.098, -.01), onback(.02, 1.098, .026)], [.022, .017], black, 14); tubes(T, [P0, (P0+P1)/2+Vec((0, .008, .004)), P1], [.011, .009, .006], black, 8, .6); tubes(T, [onback(.05-.50*k/8, 1.106+.022*k/8, .007) for k in range(9)], [.006]*9, seal, 6, 1.3)
for sg in (1, -1): lathe(T, [(-.40, .020, disc), (-.10, .024, chrome), (0, .030, chrome), (.002, .029, chrome), (-.002, .027, dark), (-.08, .025, dark), (-.08, 0, dark)], (sg*.60, 2.865, .205), (0, 1, 0), 24)
for q in (1, -1): slab(T, *sorted((q*.815, q*.862)), -.85, -.40, .690, .735, dash); slab(T, *sorted((q*.838, q*.862)), -1.0, -.85, .800, .820, chrome); slab(T, *sorted((q*.822, q*.862)), -1.30, -.45, .37, .50, dash)
T.done(recalc=True)

# ---------- wheels: twelve plain spokes, as the traffic model's
t = WW
for ax, cy in enumerate(AX):
    for sg, nm in ((1, "left"), (-1, "right")):
        c = (sg*WX, cy, WR); M = Kit("wheel_%s_%s" % (("front", "rear")[ax], nm)); r_ = lambda k: k+.015
        lathe(M, [(-t, 0, dark), (-t, .222, tyre), (-t*1.03, .277, tyre), (-t*1.01, .303, tyre), (-t*.95, .321, tyre), (-t*.86, .3305, tyre), (-t*.74, .335, tyre), (-.046, .335, seal), (-.042, .328, seal), (-.032, .328, seal), (-.028, .335, tyre), (.028, .335, seal), (.032, .328, seal), (.042, .328, seal), (.046, .335, tyre), (t*.74, .335, tyre), (t*.86, .3305, tyre), (t*.95, .321, tyre), (t*1.01, .303, tyre), (t*1.03, .277, tyre), (t*.99, .247, tyre), (t*.94, .240, rim), (t*.93, .234, rim), (t*.88, .226, rim), (t*.70, .219, rim), (0, .212, rim), (-.03, .210, dark), (-.03, .15, dark), (-.03, 0, dark)], c, (sg, 0, 0), 52)
        lathe(M, [(-.012, .152, disc), (.004, .150, disc), (.004, .084, dark), (.02, .076, dark), (.02, 0, dark)], c, (sg, 0, 0), 28); X = lambda a: Matrix.Translation(c) @ Matrix.Rotation(a, 4, "X")
        for k in range(12):
            rings = [[X(2*math.pi*k/12) @ Vec((sg*a, b, r)) for a, b in ((f-.030, -wd), (f-.030, wd), (f-.007, wd), (f, wd*.55), (f, -wd*.55), (f-.007, -wd))] for r, wd, f in ((.045, .010, t*.72), (.095, .0135, t*.76), (.160, .0165, t*.82), (.226, .0205, t*.87))]; loft(M, rings, rim)
        lathe(M, [(t*.50, .066, rim), (t*.74, .066, rim), (t*.78, .060, rim), (t*.78, .036, rim), (t*.72, .033, black), (t*.83, .031, chrome), (t*.85, .025, chrome), (t*.855, 0, chrome)], c, (sg, 0, 0), 28)
        for k in range(5): a = 2*math.pi*(k+.5)/5; lathe(M, [(t*.72, .0075, chrome), (t*.82, .0070, chrome), (t*.82, 0, chrome)], (c[0], c[1]+.048*math.cos(a), c[2]+.048*math.sin(a)), (sg, 0, 0), 8)
        M.done(c, 32, True)

# ---------- the cab
DY = -.42; I = Kit("cabin"); slab(I, -.87, .87, -1.46, .03, .24, .30, carpet); slab(I, -.82, .82, -1.48, -1.43, .24, .90, dark)
def dash_at(x):
    h = .060*math.exp(-((x-.36)/.19)**4); e = max(0, (abs(x)-.70)/.09); pr = [(-1.10, .60), (-1.10, .880), (-1.04, .925), (-.93, .950+h*.5), (-.78, .940+h), (-.715, .925+h), (-.690, .890+h), (-.705, .860+h*.2), (-.725, .80), (-.705, .74), (-.725, .66), (-.80, .60)]
    return [Vec((x, y+DY, z-.03*e*e)) for y, z in pr]
loft(I, [dash_at(-.795+1.59*i/32) for i in range(33)], dash)
def sl(x0, x1, y0, y1, *a): slab(I, x0, x1, y0+DY, y1+DY, *a)
sl(-.13, .13, -.76, -.62, .30, .84, dash, .03); sl(-.11, .11, -.70, .22, .30, .50, dash, .04); sl(-.10, .10, -.624, -.612, .70, .81, screen_m, .01); sl(.20, .52, -.700, -.682, .855, .935, screen_m, .008)
for x in (-.70, -.20, .20, .70): sl(x-.055, x+.055, -.722, -.696, .785, .840, seal, .012)
W_ = lambda *p: Vec(p)+Vec((0, DY, 0))
tubes(I, [W_(0, -.42, .48), W_(0, -.43, .60)], [.010, .010], black, 10); egg(I, W_(0, -.43, .62), .024, .024, .030, black, 14)
hub = W_(.36, -.565, .735); ax1 = Vec((1, 0, 0)); ax2 = Vec((0, -.40, .917)).normalized(); axn = ax1.cross(ax2); tubes(I, [W_(.36, -.72, .665), hub], [.034, .030], black, 14)
for a in (0, 180, 270): r = math.radians(a); d = ax1*math.cos(r)+ax2*math.sin(r); tubes(I, [hub+d*.03, hub+d*.11, hub+d*.18], [.022, .016, .014], black, 10, .5)
egg(I, hub, .070, .030, .060, black, 20)
loft(I, [[hub+(ax1*math.cos(j)+ax2*math.sin(j))*(.185+.0145*math.cos(2*math.pi*k/10))+axn*.0145*math.sin(2*math.pi*k/10) for k in range(10)] for j in [2*math.pi*i/40 for i in range(41)]], black, False)
slab(I, -.10, .10, -.80, -.78, 1.315, 1.371, black, .02); slab(I, -.092, .092, -.782, -.778, 1.321, 1.365, mirror, .016); tubes(I, [(0, -.80, 1.35), (0, -.77, 1.43)], [.008, .008], black, 8)

# ---------- the room behind: a deck between two low side boxes, rollers and stops for the coffin, a wall to the cab
DECK, Y0, Y1, HW = .660, .045, 2.775, .470
@functools.lru_cache(None)
def halfwidth(y, z, d=.045):
    x = np.linspace(.45, 1.0, 111); f = solid(x, x*0+y, x*0+z); k = np.where(f < -d)[0]; return float(x[k.max()]) if len(k) else 0.0
slab(I, -HW, HW, Y0, Y1, DECK-.04, DECK, wood, .010)
for sg in (1, -1):
    ys = [Y0+.02+(2.70-Y0-.02)*k/14 for k in range(15)]; loft(I, [[Vec((sg*a, y, z)) for a, z in ((HW, DECK-.03), (HW, .872), (HW+.012, .884), (max(HW+.04, halfwidth(y, .884)), .884), (max(HW+.04, halfwidth(y, .70)), DECK-.03))] for y in ys], carpet)
    slab(I, *sorted((sg*(HW-.004), sg*(HW+.018))), Y0+.03, 2.70, .876, .894, steel, .006)
    slab(I, *sorted((sg*.255, sg*.285)), Y0+.10, 2.74, DECK, DECK+.010, steel, .004)
for y in (.35, .75, 1.15, 1.55, 1.95, 2.35, 2.70):
    for sg in (1, -1): lathe(I, [(-.085, .0, steel), (-.085, .011, seal), (.085, .011, steel), (.085, 0, steel)], (sg*.16, y, DECK+.007), (1, 0, 0), 12)
for x in (-.20, .20): slab(I, x-.03, x+.03, Y0+.20, Y0+.235, DECK, DECK+.10, steel, .008)
slab(I, -.66, .66, 2.735, 2.775, DECK-.05, DECK+.004, steel, .008)
slab(I, -.80, .80, Y0+.02, 2.74, .24, .262, dark)
def section(y, d, n=40):
    """The body's inside at y, as a ring from the floor up and over; d within the skin."""
    c = np.array([0, y, 1.05]); o = []
    for a in np.linspace(-math.pi/2, math.pi*1.5, n, endpoint=False):
        r = np.linspace(.2, 1.3, 441); p = np.stack([np.abs(np.cos(a)*r), r*0+y, 1.05+np.sin(a)*r]); f = solid(*p); k = np.where(f < -d)[0].max(); o.append((math.cos(a)*r[k], y, max(1.05+math.sin(a)*r[k], .27)))
    return o
sec = section(.0, .047); wn = [(min(max(x*.80, -.60), .60), y, min(max(1.05+(z-1.05)*.80, 1.10), 1.58)) for x, y, z in sec]
for a, b in ((.0, .024), (.024, .0)):
    A_, B_ = [Vec((x, a, z)) for x, _, z in sec], [Vec((x, a, z)) for x, _, z in wn]
    for k in range(len(sec)):
        n = (k+1) % len(sec); f = [A_[k], A_[n], B_[n], B_[k]]
        if (f[0]-f[2]).length > 1e-4: I.face(f if a == 0 else f[::-1], lining)
G_ = Kit("glass_wall"); G_.face([Vec((x, .012, z)) for x, _, z in wn], glr); G_.face([Vec((x, .013, z)) for x, _, z in wn][::-1], glr); G_.done()
tubes(I, [Vec((x, .012, z)) for x, _, z in wn+wn[:1]], [.010]*(len(wn)+1), chrome, 6)
# pleated curtains at both ends of the side windows and a short one along their top
CU = Kit("curtains")
def pleats(at, us, vs, amp, k, m=curtain):
    P = [[at(u, v, amp*math.sin(2*math.pi*k*u)) for u in us] for v in vs]
    for a, b in zip(P, P[1:]):
        for i in range(len(us)-1): CU.face([a[i], a[i+1], b[i+1], b[i]], m); CU.face([Vec(q)+Vec((-.003 if q[0] > 0 else .003, 0, 0)) for q in (a[i+1], a[i], b[i], b[i+1])], m)
for sg in (1, -1):
    for ya, way in ((.075, 1), (2.36, -1)):
        def at(u, v, w): z = 1.655-.70*v; wide = .30-.17*math.exp(-((v-.62)/.22)**2)-.02*v; y = ya+way*wide*u-(.20*max(0, v*-1+1)*.62 if way < 0 else 0); y = min(max(y, .07), 2.42); return Vec((sg*(halfwidth(min(y, 2.35), z, .062)-.012+w), y, z))
        pleats(at, [i/30 for i in range(31)], [i/9 for i in range(10)], .011, 7)
        q = at(.5, .62, 0); slab(I, *sorted((q.x-.022, q.x+.018)), q.y-.075, q.y+.075, q.z-.016, q.z+.016, steel, .006)
    pleats(lambda u, v, w: (lambda y, z: Vec((sg*(halfwidth(y, z, .055)-.006+w), y, z)))(.10+2.08*u, 1.672-(.085+.03*abs(math.sin(math.pi*4*u)))*v), [i/120 for i in range(121)], [0, .5, 1], .008, 30)
    tubes(I, [Vec((sg*(halfwidth(y, 1.672, .055)-.004), y, 1.674)) for y in [.08+2.14*k/12 for k in range(13)]], [.008]*13, steel, 8)
slab(I, -.05, .05, .5, 1.9, 1.80, 1.812, tag(lwhite, 0) if 0 else whitep, .01)

CU.done(angle=80); C = Kit("soft"); belt_ = mat("cloth_belt", (24, 25, 27), .9, **K)
def chair(x, y, z, front=True):
    B = Matrix.Translation((x, y, z)); cushion(C, .40, .50, .15, panelc, B @ Matrix.Translation((0, -.01, .005)), .07)
    for q in (1, -1): cushion(C, .09, .49, .18 if front else .155, seat, B @ Matrix.Translation((q*.215, -.005, 0)) @ Matrix.Rotation(q*.10, 4, "Y"), .04)
    A = B @ Matrix.Translation((0, .25, .10)) @ Matrix.Rotation(-.24, 4, "X"); cushion(C, .37, .11, .58, panelc, A, .045, .88, .02)
    for q in (1, -1): cushion(C, .09, .16 if front else .12, .54, seat, A @ Matrix.Translation((q*.205, -.015 if front else 0, 0)) @ Matrix.Rotation(-q*.045, 4, "Y"), .04, .9)
    cushion(C, .42, .06, .57, seat, A @ Matrix.Translation((0, .045, 0)), .028, .9)
    for q in (1, -1): tubes(C, [A @ Vec((q*.06, .01, .56)), A @ Vec((q*.06, .005, .66))], [.007, .007], chrome, 8)
    cushion(C, .26, .10, .17, seat, A @ Matrix.Translation((0, -.005, .605)), .045, .86)
def driver(x, y, z):
    """A dark suit, white shirt and black tie. Faces -Y, both hands on the wheel."""
    top = mat("cloth_suit", (30, 31, 35), .85, **K); shirt = mat("cloth_collar", (232, 232, 228), .85, **K); jeans = mat("cloth_trousers", (28, 29, 33), .88, **K); skinm = mat("skin_tone", (206, 158, 130), .6, **K); hair = mat("cloth_hair", (92, 82, 72), .85, **K); boot = mat("trim_black_boot", (18, 17, 17), .7, **K)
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
CZ = .315
chair(.36, -.10+DY, CZ); chair(-.36, -.10+DY, CZ)
driver(.36, -.10+DY, CZ+.155)
C.done(angle=60, recalc=True); I.done(recalc=True)

# ---------- arches, closed on every side
U = Kit("arches"); A = [math.radians(a) for a in range(-20, 201, 10)]
for cy in AX:
    for sg in (1, -1):
        xi, xo, R = sg*.455, None, AR+.006; pt = lambda x, a, r=R: Vec((x if x is not None else sg*(on(.93, cy+r*math.cos(a), max(.21, WR+r*math.sin(a)))[0].x-.010), cy+r*math.cos(a), WR+r*math.sin(a)))
        for a, b in zip(A, A[1:]): q = [pt(xi, a), pt(xo, a), pt(xo, b), pt(xi, b)]; U.face(q if sg > 0 else q[::-1], dark); q = [Vec((xi, cy, WR)), pt(xi, a), pt(xi, b)]; U.face(q if sg > 0 else q[::-1], dark)
U.done()
plate("plate_front", (0, -2.914, .508), (0, -1, 0)); zc = .768; sl_ = float(tz(zc+.05)-tz(zc-.05))/.1; n = Vec((0, 1, -sl_)).normalized(); plate("tailgate_plate", Vec((0, float(tz(zc)), zc))-n*.012, n)

# ---------- one object a part that moves
def join(name, obs):
    bpy.ops.object.select_all(action="DESELECT"); [o.select_set(True) for o in obs]; bpy.context.view_layer.objects.active = obs[0]; bpy.ops.object.join(); o = bpy.context.active_object; o.name = o.data.name = name; return o
bpy.context.view_layer.update(); gate = [o for o in OBJ if o.name.startswith("tailgate")]; print("GATE", [o.name for o in gate]); OBJ[:] = [o for o in OBJ if o not in gate]; OBJ.append(join("tailgate", gate))
tot = {o.name: sum(len(p.vertices)-2 for p in o.data.polygons) for o in OBJ}; print("TRIS", sum(tot.values()), tot)
P = [o.matrix_world @ Vec(c) for o in OBJ for c in o.bound_box]; print("BOUNDS", [[round(f(p[i] for p in P), 3) for i in range(3)] for f in (min, max)]); print("time", round(time.time()-T0, 1))
bpy.ops.wm.save_as_mainfile(filepath=H+"/hearse_closeup.blend")
