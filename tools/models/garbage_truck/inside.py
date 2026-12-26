# SPDX-License-Identifier: GPL-3.0-or-later
# ================================================= INSIDE THE CAB (run by truck.py)
use(cabfn, (1.18, -3.87, -2.14, 1.0, 2.74))
FZ = 1.175; I = Part("cab_inside"); I.box((-1.10, -3.76, 1.115), (1.10, -2.19, FZ), carpet, .004)
for g in (1, -1): I.box((g*.24, -3.60, FZ), (g*1.04, -2.75, FZ+.008), dash, .004, 1)                    # rubber mats
I.ext([(-3.70, FZ), (-2.62, FZ), (-2.62, 1.40), (-2.75, 1.43), (-3.70, 1.43)], "x", -.23, .23, dash2, .03, 3)      # engine tunnel, low
# dash: a section swept across, higher over the instruments, turning toward the driver at the middle
DX = .56
def dash_at(x):
    h = .085*math.exp(-((x-DX)/.27)**4); e = max(0, (abs(x)-.90)/.13); c = .10*math.exp(-((x-.12)/.16)**2)
    pr = [(-3.79, 1.18), (-3.79, 1.655), (-3.72, 1.690), (-3.62, 1.695+h*.55), (-3.50, 1.690+h), (-3.445, 1.675+h), (-3.425, 1.650+h), (-3.435, 1.615+h*.3), (-3.465, 1.560), (-3.440, 1.500), (-3.440, 1.430), (-3.50, 1.340), (-3.60, 1.300), (-3.63, 1.18)]
    return [V((x, max(y, front(x, z)+.060)+(c if y > -3.52 and z > 1.40 else 0), z-.03*e*e)) for y, z in pr]
N_D = 44; I.rings([dash_at(-1.045+2.09*i/N_D) for i in range(N_D+1)], dash)
dy = lambda x: .10*math.exp(-((x-.12)/.16)**2)
I.M = None
IC = Matrix.Translation((DX, -3.4275, 1.698)) @ Matrix.Rotation(rad(-14), 4, "X")                       # instruments in the binnacle
I.box((-.215, -.012, -.052), (.215, .004, .050), black, .008, 2, IC)
for x, r in ((-.135, .042), (.135, .042)): I.cyl(IC @ V((x, .002, 0)), IC @ V((x, .008, 0)), r, screen_m, 24, .002); I.turn([(.006, r), (.012, r+.002), (.012, r+.006), (.002, r+.007)], IC @ V((x, 0, 0)), IC.to_3x3() @ V((0, 1, 0)), chrome, 24)
I.box((-.075, .002, -.036), (.075, .008, .036), screen_m, .003, 1, IC)
for x, z, w, h in ((.13, 1.600, .20, .105), (.13, 1.480, .17, .050)): I.box((x-w/2, -3.352, z-h/2), (x+w/2, -3.336, z+h/2), black, .006); I.box((x-w/2+.012, -3.338, z-h/2+.012), (x+w/2-.012, -3.333, z+h/2-.012), screen_m, .002, 1)
for x in (-.02+.13, .05+.13, -.09+.13): I.cyl((x, -3.36, 1.425), (x, -3.322, 1.425), .015, black, 14)
for x in (-.92, -.42, .92): I.box((x-.075, -3.447, 1.600), (x+.075, -3.418, 1.665), black, .010); [I.box((x-.066, -3.420, 1.612+i*.013), (x+.066, -3.413, 1.617+i*.013), seal, .001, 1) for i in range(4)]
I.box((-.86, -3.448, 1.46), (-.34, -3.428, 1.565), dash2, .010); I.box((-.64, -3.430, 1.545), (-.56, -3.418, 1.557), black, .003)                               # glove box
for i in range(6): I.box((.90+(i%3)*.032-.03, -3.437, 1.50+(i//3)*.034), (.926+(i%3)*.032-.03, -3.428, 1.528+(i//3)*.034), black, .003, 1)
# things a driver has: papers on the dash, a cup, a phone in its holder
I.box((-.15, -.11, 0), (.15, .11, .006), whitep, 0, 1, Matrix.Translation((-.55, -3.60, 1.704)) @ Matrix.Rotation(.2, 4, "Z")); I.box((-.10, -.14, 0), (.10, .14, .022), hoseb, .003, 1, Matrix.Translation((-.80, -3.60, 1.698)) @ Matrix.Rotation(-.3, 4, "Z"))
I.turn([(0, 0), (0, .030), (.095, .040), (.100, .042), (.104, .038), (.100, 0)], (-.05, -3.25, 1.43), (0, 0, 1), whitep, 20)
I.box((-.04, -.006, -.075), (.04, .006, .075), black, .006, 2, Matrix.Translation((.27, -3.47, 1.80)) @ Matrix.Rotation(-.25, 4, "X")); I.box((-.035, .0055, -.068), (.035, .0075, .068), screen_m, .001, 1, Matrix.Translation((.27, -3.47, 1.80)) @ Matrix.Rotation(-.25, 4, "X")); I.tube([(.27, -3.56, 1.70), (.27, -3.50, 1.77)], .010, black, 8)
# steering column and wheel
hub = V((DX, -3.345, 1.855)); a1 = V((1, 0, 0)); a2 = V((0, -.60, .80)).normalized(); an_ = a1.cross(a2); SR = .218
I.tube([(DX, -3.52, 1.50), (DX, -3.44, 1.63), hub-V((0, .03, .040))], lambda t: .055-.012*t, black, 14, 3)
I.rings([[hub+(a1*math.cos(j)+a2*math.sin(j))*(SR+.0155*math.cos(2*pi*k/12))+an_*.0155*math.sin(2*pi*k/12) for k in range(12)] for j in [-2*pi*i/48 for i in range(49)]], black, False)
HM = frame(hub, a1, a2) if a1.cross(a2).z > 0 else frame(hub, a1, a2)
for a in (20, 160, 270): d = a1*math.cos(rad(a))+a2*math.sin(rad(a)); I.tube([hub+d*.04, hub+d*.12-an_*.004, hub+d*SR], lambda t: .024-.010*t, black, 10, 3, .5)
I.rings([[hub+a1*x*k+a2*y*k+an_*h for x, y in rr(-.085, -.065, .085, .062, .035, 5)] for h, k in ((-.035, .8), (-.012, 1), (.010, 1), (.022, .85), (.026, .5))], black)
for g, z in ((1, .0), (-1, .0)): I.tube([hub-an_*.055+a1*g*.04, hub-an_*.050+a1*g*.10+a2*.01, hub-an_*.045+a1*g*.145+a2*.02], .0085, black, 8, 3)                                     # stalks
I.tube([(.20, -3.02, FZ+.24), (.21, -3.05, 1.62)], .012, black, 10); I.ext(rr(-.024, -.036, .024, .036, .015, 4), "z", 0, .055, black, .012, 3, Matrix.Translation((.21, -3.05, 1.60)))   # gear lever on the tunnel
for x, w in ((DX+.06, .05), (DX-.10, .07), (DX-.24, .07)): I.box((-w/2, -.008, -.075), (w/2, .008, .075), black, .005, 2, Matrix.Translation((x, -3.625, FZ+.13)) @ Matrix.Rotation(-.6, 4, "X"))
# rear wall: a quilted panel, coat hooks, a net; the shelf over the windscreen with radio and tachograph
yr = -2.150-.048
for i in range(5): I.box((-1.01+i*.405, yr-.002, 1.30), (-1.01+i*.405+.395, yr-.040, 2.30), seatp, .016, 2)
for x in (-.75, .75): I.cyl((x, yr-.03, 2.40), (x, yr-.065, 2.41), .010, black, 10)
def shelf(x): e = .02*(abs(x)/1.0)**4; y0 = front(x, 2.50); return [V((x, y0+a, z)) for a, z in ((.055, 2.515-e), (.055, 2.60-e), (.10, 2.635-e), (.33, 2.650-e), (.345, 2.64-e), (.350, 2.53-e), (.335, 2.505-e), (.20, 2.495-e))]
I.rings([shelf(x) for x in [-.99+1.98*i/20 for i in range(21)]], dash2)
for x, w, m in ((.62, .18, black), (.36, .18, black), (.10, .18, screen_m)): y = front(x, 2.5)+.350; I.box((x-w/2, y-.01, 2.545), (x+w/2, y+.006, 2.603), m, .004); [I.cyl((x+s*w*.38, y, 2.574), (x+s*w*.38, y+.016, 2.574), .010, dash2, 10) for s in (1, -1) if m is black]
for x in (-.75, -.35): y = front(x, 2.5)+.348; I.panel([rr(x-.16, 2.530, x+.16, 2.622, .02), rr(x-.145, 2.542, x+.145, 2.610, .015)], lambda a, b, d, y=y: V((a, y+.004+d, b)), dash, .006, flip=True)
for x in (-.52, .52): I.bar((x-.20, front(x, 2.45)+.12, 2.470), (x+.20, front(x, 2.45)+.12, 2.470), .17, .012, head, .005, 2, up=V((0, .5, 1)))            # folded sun blinds
I.box((-.09, -2.62, 2.625), (.09, -2.44, 2.650), whitep, .008)                                          # ceiling light
# door linings: armrest, pocket, pull handle, switches
for g in (1, -1):
    P_ = Part("cab_door_lining_%s" % ("left" if g > 0 else "right")); xi = lambda y, z: g*(sideX(y, z)-.050)
    P_.rings([[V((xi(y, 1.52)-g*w*k, y, z)) for w, z in ((-.01, 1.485), (.035, 1.480), (.062, 1.500), (.066, 1.530), (.050, 1.548), (-.01, 1.552))] for y, k in ((-3.34, .35), (-3.30, .8), (-3.22, 1), (-2.80, 1), (-2.72, .8), (-2.68, .35))], dash2)
    P_.ext(rounded([(-3.36, 1.245), (-2.92, 1.245), (-2.92, 1.36), (-3.36, 1.40)], .03), "x", xi(-3.2, 1.3)+g*.01, xi(-3.2, 1.3)-g*.055, dash2, .012, 2); P_.ext(rounded([(-3.335, 1.27), (-2.945, 1.27), (-2.945, 1.340), (-3.335, 1.375)], .02), "x", xi(-3.2, 1.3)-g*.05, xi(-3.2, 1.3)-g*.0565, black, .001, 1)
    P_.tube([(xi(-3.0, 1.6)+g*.01, -3.24, 1.585), (xi(-3.0, 1.6)-g*.035, -3.225, 1.590), (xi(-3.0, 1.6)-g*.035, -3.10, 1.592), (xi(-3.0, 1.6)+g*.01, -3.085, 1.592)], .009, black, 8, 3); P_.box((xi(-3.0, 1.55)-g*.02, -3.17, 1.547), (xi(-3.0, 1.55)-g*.055, -3.02, 1.556), black, .003, 1); P_.done()
I.done()

# soft things
C = Part("cab_soft")
def cushion(w, d, h, m, A, r=.05, top=1.0, crown=0):
    rows = [(0, .86), (.012, .95), (.035, 1)]+[(h*f, 1) for f in (.33, .66)]+[(h-.035, 1), (h-.012, .95), (h, .84)]
    C.rings([[A @ V((x*k*(1+(top-1)*z/h), y*k-crown*math.sin(pi*z/h)*(y < 0), z)) for x, y in rr(-w/2, -d/2, w/2, d/2, r, 3)] for z, k in rows], m)
def egg(at, rx, ry, rz, m, n=16, lo=-1.0, shape=lambda x, y, z: (x, y, z), rows=11):
    at = V(at); C.rings([[at+V(shape(rx*math.sqrt(max(1-t*t, .002))*math.cos(2*pi*k/n), ry*math.sqrt(max(1-t*t, .002))*math.sin(2*pi*k/n), rz*t)) for k in range(n)] for t in [math.sin((lo+(1-lo)*i/rows)*pi/2) for i in range(rows+1)]], m)
def limb(p, r, m, n=12, sq=1.0):
    q = lambda t: float(np.interp(t, np.linspace(0, 1, len(r)), r)); C.tube(p, q, m, n, 0, sq)
def chair(x, y, z):
    B = Matrix.Translation((x, y, z)); cushion(.42, .50, .15, seatp, B @ Matrix.Translation((0, -.01, .005)), .07)
    for q in (1, -1): cushion(.09, .49, .18, seatm, B @ Matrix.Translation((q*.225, -.005, 0)) @ Matrix.Rotation(q*.10, 4, "Y"), .04)
    A = B @ Matrix.Translation((0, .25, .10)) @ Matrix.Rotation(-.17, 4, "X"); cushion(.38, .11, .62, seatp, A, .045, .88, .02)
    for q in (1, -1): cushion(.09, .16, .58, seatm, A @ Matrix.Translation((q*.21, -.015, 0)) @ Matrix.Rotation(-q*.045, 4, "Y"), .04, .9)
    cushion(.44, .06, .61, seatm, A @ Matrix.Translation((0, .045, 0)), .028, .9)
    for q in (1, -1): limb([A @ V((q*.06, .01, .60)), A @ V((q*.06, .005, .70))], [.007, .007], chrome, 8)
    cushion(.27, .10, .19, seatm, A @ Matrix.Translation((0, -.005, .650)), .045, .86)
    n = 5; lo, hi = FZ, z-.02                                                       # air-sprung foot: a rubber bellows on a base
    C.rings([[V((x+a, y+b, h)) for a, b in rr(-.19*k, -.21*k, .19*k, .21*k, .05*k, 2)] for h, k in [(lo+.02+(hi-lo-.03)*i/(2*n), 1 if i % 2 else .90) for i in range(2*n+1)]], seal)
    C.box((x-.22, y-.25, lo), (x+.22, y+.25, lo+.03), black, .006, 1); C.box((x-.23, y-.24, hi-.02), (x+.23, y+.24, hi+.025), black, .008, 1)
    limb([A @ V((-.26, .02, -.02)), A @ V((-.27, -.03, .06))], [.016, .02], black, 8)
SY, SZ = -2.86, 1.410; chair(DX, SY, SZ); chair(-DX, SY+.02, SZ)
def driver(x, y, z):
    """A driver in a grey sweatshirt and a hi-vis vest, facing -Y, both hands on the rim."""
    vest = mat("cloth_vest", (226, 104, 26), .8); shirt = mat("cloth_shirt", (92, 98, 106), .92); jeans = mat("cloth_navy", (36, 44, 62), .9); band = mat("cloth_band", (206, 208, 202), .5); skinm = mat("skin_tone", (206, 158, 130), .6); hair = mat("cloth_hair", (88, 66, 46), .85); boot = mat("trim_black_boot", (30, 27, 25), .7)
    L_ = .14                                                                      # leans back with the seat
    T_ = lambda a, b, c: V((x+a, y+b+L_*max(0, min(c, .62)), z+c))
    torso = [(.02, .115, .165, .125), (.07, .112, .172, .130), (.16, .105, .160, .121), (.28, .105, .168, .119), (.38, .108, .192, .123), (.46, .110, .200, .113), (.52, .110, .165, .090), (.555, .108, .100, .070), (.575, .104, .064, .058)]
    ov = lambda oy, rx, ry, h: [T_(rx*math.copysign(abs(math.cos(a))**.8, math.cos(a)), oy+ry*math.sin(a), h) for a in [2*pi*k/24 for k in range(24)]]
    C.rings([ov(oy, rx, ry, h) for h, oy, rx, ry in torso], shirt)
    C.rings([ov(oy, rx+.007, ry+.007, h) for h, oy, rx, ry in ((.045, .114, .170, .128), (.09, .111, .172, .130), (.16, .105, .160, .121), (.28, .105, .168, .119), (.38, .108, .190, .123), (.46, .110, .180, .113), (.525, .110, .128, .090))], vest)
    for h, oy, rx, ry in ((.17, .105, .161, .121), (.32, .106, .176, .120)): C.rings([ov(oy, rx+q, ry+q, h+d) for d, q in ((0, .006), (.004, .011), (.044, .012), (.048, .006))], band)
    limb([T_(0, .108, .55), T_(0, .100, .65)], [.056, .052], skinm); HY = .070
    jaw = lambda a, b, c: (a*(1-.30*max(0, -c/.12)), b*(1-.18*max(0, -c/.12))-(.012*max(0, -c/.12) if b < 0 else 0), c)
    egg(T_(0, HY, .735), .075, .096, .117, skinm, 24, shape=jaw, rows=16)
    egg(T_(0, HY+.009, .757), .082, .102, .108, hair, 22, .02, lambda a, b, c: (a, b+(.026 if b < 0 else 0), c)); egg(T_(0, HY+.045, .733), .077, .068, .083, hair, 18)
    limb([T_(0, HY-.089, .752), T_(0, HY-.102, .724), T_(0, HY-.091, .712)], [.006, .011, .008], skinm, 8); limb([T_(-.024, HY-.088, .681), T_(0, HY-.092, .680), T_(.024, HY-.088, .681)], [.003, .005, .003], boot, 6)
    egg(T_(0, HY+.004, .775), .088, .110, .093, jeans, 24, .0)                      # knitted cap with a turned-up edge
    C.rings([[T_((.0885+q)*math.cos(a), HY+.004+(.1105+q)*math.sin(a), h-.008*math.sin(a)) for a in [2*pi*k/26 for k in range(26)]] for h, q in ((.770, .001), (.772, .006), (.805, .005), (.808, -.004))], shirt)
    for g in (1, -1):
        egg(T_(g*.077, HY+.012, .728), .010, .020, .030, skinm, 12, rows=7); egg(T_(g*.030, HY-.086, .745), .010, .006, .0050, boot, 8, rows=5); limb([T_(g*.015, HY-.091, .764), T_(g*.046, HY-.081, .764)], [.0035, .0025], hair, 6)
        sh = T_(g*.183, .110, .448); el = T_(g*.265, -.135, .250); ha = rad(28); w = hub+a1*g*(SR*math.cos(ha))+a2*(SR*math.sin(ha)); w0 = w+an_*.018+V((g*.004, .018, 0))
        egg(sh, .066, .066, .067, shirt, 14); limb([sh, (sh+el)/2+V((g*.018, 0, 0)), el, el+(w0-el)*.45, el+(w0-el)*.82], [.063, .056, .050, .043, .036], shirt, 14); limb([el+(w0-el)*.80, el+(w0-el)*.93], [.030, .029], skinm, 10)
        egg(el+(w0-el)*.96+an_*.012, .032, .040, .034, skinm, 14, rows=8)
        tn = (a2*math.cos(ha)*1-a1*g*math.sin(ha)).normalized(); rd = (a1*g*math.cos(ha)+a2*math.sin(ha)).normalized()             # four fingers over the rim, a thumb along it
        for i in range(4): c = w+tn*(.030-.020*i); limb([c+an_*.026-rd*.018, c+an_*.024+rd*.012, c+rd*.026, c-an_*.022+rd*.012], [.0095, .0098, .0092, .0075], skinm, 8)
        limb([w+an_*.026-rd*.012-tn*.006, w+an_*.027-rd*.004+tn*.030, w+an_*.022+tn*.052], [.0115, .0105, .0085], skinm, 8)
        kn = T_(g*.140, -.375, .015); hp = T_(g*.092, .06, .075); ak = T_(g*.130, -.560, -.300); 
        limb([hp, (hp+kn)/2+V((0, 0, .012)), kn], [.088, .080, .064], jeans, 14); egg(kn, .064, .062, .064, jeans, 12); limb([kn, (kn+ak)/2, ak], [.060, .054, .044], jeans, 12)
        limb([ak+V((0, .045, -.03)), ak+V((0, -.02, -.035)), ak+V((0, -.11, -.042)), ak+V((0, -.17, -.046))], [.038, .044, .040, .026], boot, 12, .75)
    limb([T_(.17, .20, .56), T_(.150, .085, .555), T_(.125, .000, .515), T_(.085, -.030, .42), T_(.02, -.038, .32), T_(-.07, -.030, .20), T_(-.145, -.005, .11), T_(-.205, .07, .03)], [.024]*8, belt, 8, .28)
driver(DX, SY, SZ+.150)
# a jacket hung behind the passenger seat
C.rings([[V((-.75+a*k, yr-.075-b*k2, h)) for a, b in rr(-.17, -.045, .17, .045, .04, 3)] for h, k, k2 in ((2.36, .20, .5), (2.32, .75, .8), (2.24, 1.0, 1), (2.0, .95, 1.1), (1.72, 1.02, 1.15), (1.64, 1.0, .9))], mat("cloth_vest", (226, 104, 26), .8))
C.done(60, wn=False)
