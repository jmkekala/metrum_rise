# SPDX-License-Identifier: GPL-3.0-or-later
"""The shared body: joints, the shape under the clothes, the weights, and the three body shapes (heavy, old, muscular)."""
from field import *
def unit(v): v = A(v, float); return v/np.linalg.norm(v)
class Body:
    """All in metres, 1.80 tall with hair. Woman and child are the same table with other numbers."""
    def __init__(s, **k):
        s.eye = A([0, -.024, 1.657]); s.hs = 1.0                                   # the head's origin and size
        s.SH = A([.170, .014, 1.404]); s.la, s.lf = .280, .250; s.arm = np.radians(33)
        s.HIP = A([.090, .002, .925]); s.KN = A([.101, -.010, .495]); s.AN = A([.102, .016, .088])
        s.T = [(.70, 0, .010, .150, .095, .110), (.83, 0, .006, .164, .096, .118), (.92, 0, .004, .172, .100, .124), (1.00, 0, .004, .163, .102, .110), (1.09, 0, .000, .147, .101, .090), (1.18, 0, .000, .150, .105, .092),
               (1.28, 0, .006, .163, .116, .106), (1.36, 0, .012, .166, .112, .116), (1.42, 0, .018, .146, .094, .108), (1.47, 0, .020, .098, .066, .080), (1.52, 0, .016, .064, .058, .060), (1.60, 0, .008, .058, .054, .058)]
        s.who = "man"; s.size = 1.; s.ra = [.053, .048, .045, .043, .031]; s.rl = [.088, .078, .060, .057, .040]; s.female = 0.; s.e = 2.25
        for a, b in k.items(): setattr(s, a, A(b, float) if a in ("eye", "SH", "HIP", "KN", "AN") else b)
        d = A([np.sin(s.arm), 0, -np.cos(s.arm)]); s.d1 = d; s.EL = s.SH+d*s.la
        d2 = unit([np.sin(s.arm-.10), -.20, -np.cos(s.arm-.10)]); s.d2 = d2; s.WR = s.EL+d2*s.lf
    def armline(s): return [s.SH, s.EL, s.WR]
    def arms(s, q, r, k=.03):
        """Upper arm, forearm: radii at shoulder, mid, elbow, below, wrist."""
        a, e, w = s.SH, s.EL, s.WR
        return curve(q, [a, (a+e)/2, e, e+(w-e)*.28, w, w+s.d2*.25], [*r, r[-1]], k)
    def legs(s, q, r, k=.03):
        h, n, a = s.HIP, s.KN, s.AN
        return curve(q, [h+(n-h)*.10, (h+n)/2, n, n+(a-n)*.30, a, a+(a-n)/np.linalg.norm(a-n)*.15], [*r, r[-1]], k)
    def along(s, p, line):
        """Metres down a two-part limb and the offset from its line."""
        a, b, c = line; u, v = unit(b-a), unit(c-b); L = np.linalg.norm(b-a); m = unit(u+v); below = (p-b)@m > 0
        t = np.where(below, L+(p-b)@v, (p-a)@u); o = np.where(below[:, None], b+((p-b)@v)[:, None]*v, a+((p-a)@u)[:, None]*u); return t, p-o
    def armness(s, q):
        t = (q-s.SH)@s.d1; off = (q-s.SH)@A([np.cos(s.arm), 0, np.sin(s.arm)]); far = sst(.05, .13, t); return sst(-.055, .075, t)*(1-far*(1-sst(-.082, -.050, off)))*sst(s.SH[0]*.62, s.SH[0]*.98, q[:, 0]+.35*np.maximum(t, 0))
    # --- the three body shapes: smooth fields over space, so whatever lies outside stays outside
    def heavy(s, P, legs=True):
        q = mir(P); sg = np.where(P[:, 0] < 0, -1., 1.); x, y, z = q.T; H = s.SH[2]/1.404; zz = z/H; g = lambda c, w: np.exp(-((zz-c)/w)**2)
        a = s.armness(q); f = s.female; hd = sst(1.48, 1.53, zz); D = np.zeros_like(q); tor = (1-a)*(1-hd)
        lo = 1-sst(.80, .93, zz); torso = tor*sst(.62, .90, zz)
        wide = (.034*g(1.05, .17)+.026*g(.92, .14)*(1+.2*f)+.020*g(1.30, .13))*H; frontness = sst(.05, -.09, y); back = 1-frontness
        D[:, 0] += torso*wide*np.tanh(x/.10)
        belly = (.088*g(1.055, .125)*(1-.25*f)+.030*g(1.29, .09)*(1+.6*f))*H; D[:, 1] -= torso*belly*frontness*np.exp(-(x/(.155*H))**2)
        D[:, 1] += torso*back*(.022*g(1.10, .16)+.030*g(.92, .09)+.018*g(1.33, .09))*H
        D[:, 2] -= torso*frontness*.018*g(.98, .07)*np.exp(-(x/.13)**2)
        # legs: thicker round their own line, less so between them
        t, o = s.along(q, [s.HIP, s.KN, s.AN]); r = np.linalg.norm(o, axis=1)+1e-6; n = o/r[:, None]; Lh = np.linalg.norm(s.KN-s.HIP); LL = Lh+np.linalg.norm(s.AN-s.KN)
        th = np.interp(t/Lh, [-.2, .1, .6, 1., 1.35, 1.8, 2.1], [.026, .027, .024, .013, .014, .004, .0])*H; dn = n*th[:, None]; dn[:, 0] = np.where(dn[:, 0] < 0, dn[:, 0]*.35, dn[:, 0]); D += dn*(1-a)[:, None]*(1-sst(.80, .96, zz))[:, None]
        # arms: out of the way and thicker
        t, o = s.along(q, s.armline()); r = np.linalg.norm(o, axis=1)+1e-6; th = np.interp(t/s.la, [-.2, .3, .8, 1.2, 1.75, 2.], [.010, .017, .014, .012, .003, .001])*H
        D += a[:, None]*(A([.030*H, 0, 0])+o/r[:, None]*np.minimum(th, r)[:, None])
        # the face, chin and neck
        h = (q-s.eye)/s.hs; X, Y, Z = h.T; ne = sst(1.44, 1.50, zz)*(1-sst(-.13, -.10, Z)); rr = np.hypot(x, y-.012)+1e-6
        D[:, 0] += ne*.010*x/rr; D[:, 1] += ne*.010*(y-.012)/rr
        face = np.where(Z > -.16, 1., 0.)*sst(1.47, 1.53, zz); cheek = np.exp(-((Z+.062)/.040)**2)*np.exp(-((Y+.030)/.060)**2)*face
        D[:, 0] += s.hs*cheek*.0125*np.tanh(X/.030); D[:, 2] -= s.hs*face*.0035*np.exp(-((Z+.10)/.03)**2)*np.exp(-((Y+.06)/.04)**2)
        ch = np.exp(-((Z+.128)/.018)**2)*np.exp(-((Y+.040)/.030)**2)*np.exp(-(X/.045)**2)*face; D[:, 2] -= s.hs*ch*.012; D[:, 1] -= s.hs*ch*.007
        D[:, 0] *= sg; return D
    def old(s, P):
        q = mir(P); sg = np.where(P[:, 0] < 0, -1., 1.); H = s.SH[2]/1.404; a = s.armness(q); zz = q[:, 2]/H; D = np.zeros_like(q)
        # the back's curve: turned forward bit by bit up to the neck, the head turned back up to look ahead
        lev = np.linspace(.95, 1.62, 68); ang = np.radians(17)*sst(1.04, 1.47, lev)+np.radians(13)*sst(1.44, 1.50, lev); dz = (lev[1]-lev[0])*H
        cy = -np.concatenate([[0], np.cumsum(np.sin((ang[1:]+ang[:-1])/2)*dz)]); cz = lev[0]*H+np.concatenate([[0], np.cumsum(np.cos((ang[1:]+ang[:-1])/2)*dz)])
        at = np.where(True, zz*(1-a)+1.40*a, 0); hd = sst(1.490, 1.520, zz)*(1-a); at = np.minimum(at, 1.515); at = at*(1-hd)+1.515*hd
        th = np.interp(at, lev, ang)*(1-a)*(1-hd*.88); by, bz = np.interp(at, lev, cy), np.interp(at, lev, cz); base = .012
        oy, oz = q[:, 1]-base, q[:, 2]-at*H; ny, nz = base+by+oy*np.cos(th)-oz*np.sin(th), bz+oy*np.sin(th)+oz*np.cos(th)
        # forward is -y: a turn forward takes the top (+z) to -y, and the front (-y) down
        D[:, 1] = ny-q[:, 1]; D[:, 2] = nz-q[:, 2]
        low = zz < .95; D[low] = 0
        x, y, z = q.T; g = lambda c, w: np.exp(-((zz-c)/w)**2)
        D[:, 1] -= (1-a)*.026*g(1.05, .10)*sst(.05, -.09, y)*np.exp(-(x/.14)**2)*H                                   # a little belly
        D[:, 0] -= (a*.014+(1-a)*.014*sst(1.25, 1.42, zz)*(1-sst(1.47, 1.52, zz))*np.tanh(x/.10))*H; D[:, 2] -= (a*.010+(1-a)*.010*sst(.10, .18, x)*sst(1.30, 1.42, zz))*H
        for line, th, w in ((s.armline(), [.004, .008, .006, .006, .002, 0], a), ([s.HIP, s.KN, s.AN], [.003, .009, .007, .006, .002, 0], (1-a)*(1-sst(.78, .92, zz)))):
            t, o = s.along(q, line); r = np.linalg.norm(o, axis=1)+1e-6; L = np.linalg.norm(line[1]-line[0]); D -= w[:, None]*o/r[:, None]*np.minimum(np.interp(t/L, [0, .4, .9, 1.2, 1.7, 2.], th)*H, r*.3)[:, None]
        h = (q-s.eye)/s.hs; X, Y, Z = h.T; face = sst(-.15, -.13, Z)*(1-a)
        D[:, 0] += s.hs*face*(-.0045*np.exp(-((Z+.045)/.020)**2)+.0040*np.exp(-((Z+.090)/.016)**2))*np.exp(-((Y+.045)/.035)**2)*np.tanh(X/.02)
        D[:, 2] -= s.hs*face*.0025*np.exp(-((X-.045)/.014)**2-((Z-.012)/.016)**2)*(Y < -.04)
        D[:, 0] *= sg; return D
    def muscular(s, P):
        """Regular training; about twice the shift is a competing bodybuilder."""
        q = mir(P); sg = np.where(P[:, 0] < 0, -1., 1.); x, y, z = q.T; H = s.SH[2]/1.404; zz = z/H; g = lambda c, w: np.exp(-((zz-c)/w)**2)
        a = s.armness(q); hd = sst(1.47, 1.53, zz); tor = (1-a)*(1-hd)*sst(.62, .90, zz); front = sst(.05, -.09, y); D = np.zeros_like(q)
        D[:, 0] += tor*(.030*g(1.31, .11)+.012*g(1.20, .08)-.004*g(1.04, .07))*H*np.tanh(x/.09)                              # the back's width; the waist stays
        D[:, 1] -= tor*front*(.026*g(1.325, .075)*np.exp(-((x-.075*H)/(.075*H))**2)+.004*g(1.30, .09))*H                     # the chest, two halves
        D[:, 1] += tor*(1-front)*(.024*g(1.33, .11)+.016*g(.91, .07))*H
        D[:, 2] += (1-hd)*(1-a*.6)*.018*g(1.455, .045)*np.exp(-((x-.085*H)/(.055*H))**2)*sst(-.09, .0, y)*H                  # from the neck to the shoulders
        rr = np.hypot(x, y-.012)+1e-6; ne = sst(1.43, 1.49, zz)*(1-sst(-.13, -.10, (z-s.eye[2])/s.hs)); D[:, 0] += ne*.012*x/rr; D[:, 1] += ne*.010*(y-.012)/rr
        t, o = s.along(q, s.armline()); r = np.linalg.norm(o, axis=1)+1e-6; th = np.interp(t/s.la, [-.25, .05, .28, .55, .92, 1.22, 1.7, 1.95], [.012, .024, .016, .021, .008, .014, .003, .0])*H
        D += a[:, None]*(A([.034*H, 0, 0])+o/r[:, None]*np.minimum(th, r)[:, None])                                         # carried away from the wider back
        t, o = s.along(q, [s.HIP, s.KN, s.AN]); r = np.linalg.norm(o, axis=1)+1e-6; Lh = np.linalg.norm(s.KN-s.HIP); dn = o/r[:, None]*(np.interp(t/Lh, [-.2, .15, .5, .92, 1.32, 1.8, 2.1], [.012, .018, .020, .005, .012, .002, 0])*H)[:, None]
        dn[:, 0] = np.where(dn[:, 0] < 0, dn[:, 0]*.35, dn[:, 0]); D += dn*((1-a)*(1-sst(.80, .96, zz)))[:, None]
        D[:, 0] *= sg; return D
BONES = ["hips", "spine", "chest", "neck", "head", "clav.L", "arm.L", "fore.L", "hand.L", "fing.L", "clav.R", "arm.R", "fore.R", "hand.R", "fing.R", "thigh.L", "shin.L", "foot.L", "thigh.R", "shin.R", "foot.R"]
BI = {b: i for i, b in enumerate(BONES)}
PARENT = dict(spine="hips", chest="spine", neck="chest", head="neck", **{f"{a}.{d}": (f"{b}.{d}" if b in ("clav", "arm", "fore", "hand", "thigh", "shin") else b) for d in "LR" for a, b in (("clav", "chest"), ("arm", "clav"), ("fore", "arm"), ("hand", "fore"), ("fing", "hand"), ("thigh", "hips"), ("shin", "thigh"), ("foot", "shin"))})
def joints(b):
    H = b.SH[2]/1.404; J = dict(hips=(0, .005, .96*H), spine=(0, .012, 1.07*H), chest=(0, .018, 1.23*H), neck=(0, .020, 1.485*H), head=tuple(b.eye+A([0, .026, -.075])*b.hs))
    for d, g in (("L", 1), ("R", -1)):
        m = lambda v: tuple(A(v)*A([g, 1, 1]))
        J |= {f"clav.{d}": m((.025, .01, b.SH[2]+.02)), f"arm.{d}": m(b.SH), f"fore.{d}": m(b.EL), f"hand.{d}": m(b.WR), f"fing.{d}": m(b.WR+b.d2*.088*b.hand), f"thigh.{d}": m(b.HIP), f"shin.{d}": m(b.KN), f"foot.{d}": m(b.AN)}
    return {k: A(v) for k, v in J.items()}
def weights(b, P, kind):
    """kind: torso (tops, sleeves), legs, skirt, head, hand, fing, foot, tail (hair on the back)."""
    n = len(P); W = np.zeros((n, len(BONES))); q = mir(P); left = P[:, 0] >= 0; H = b.SH[2]/1.404; z = P[:, 2]/H
    def put(name, w, m=None): W[:, BI[name]] += w if m is None else np.where(m, w, 0)
    def side(name, w):
        put(name+".L", w, left); put(name+".R", w, ~left)
    if kind in ("head", "hand", "fing", "foot"):
        if kind == "head": nk = sst(1.475, 1.50, z)*0+1; hd = sst(-.150, -.095, (P[:, 2]-b.eye[2])/b.hs+.35*np.minimum(0, -(P[:, 1]-b.eye[1])/b.hs+.0)*0); put("head", hd); put("neck", 1-hd)
        else: side(kind, 1.)
        return W
    if kind == "wrist": side("hand", 1.); return W
    # legs
    def leg(share, wide, kneeshare=1.):
        lr = sst(-wide, wide, P[:, 0]); th = (1-sst(.80, .975, z+.10*(P[:, 1] < 0)*0))*share; kn = sst(-.06, .06, (q-b.KN)@A([0, 0, -1.])/H)*kneeshare
        for d, w in (("L", lr), ("R", 1-lr)): W[:, BI["thigh."+d]] += th*w*(1-kn); W[:, BI["shin."+d]] += th*w*kn
        return 1-th
    if kind == "legs": put("hips", leg(1., .02)*(1-sst(1.03, 1.13, z))); put("spine", sst(1.03, 1.13, z)*1.); return W/W.sum(1, keepdims=True)
    if kind == "skirt": put("hips", leg(.92, .13, .55)); return W/W.sum(1, keepdims=True)
    rest = leg(b.hemfollow, .11, .35)
    a = b.armness(q)
    if kind == "sleeve": a = sst(-.03, .085, (q-b.SH)@b.d1)
    if kind == "inner": a = a*0
    sp, chs, nk = sst(.99, 1.12, z), sst(1.14, 1.30, z), sst(1.475, 1.56, z)*.55
    W *= (1-a)[:, None]; T = rest*(1-a); c = sst(.045, .135, q[:, 0])*sst(1.30, 1.43, z)*.85
    put("hips", T*(1-sp)); put("spine", T*sp*(1-chs)); up = T*sp*chs; put("neck", up*nk); side("clav", up*(1-nk)*c); put("chest", up*(1-nk)*(1-c))
    t, _ = b.along(q, b.armline()); el = sst(b.la-.05, b.la+.05, t); side("arm", a*(1-el)); side("fore", a*el)
    return W/W.sum(1, keepdims=True)
