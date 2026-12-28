# SPDX-License-Identifier: GPL-3.0-or-later
"""Hair as a shaped cap with locks laid over it; everything in the head's own metres."""
from wear import *
import head as HD
C0 = A([0, .040, .118])
def on_skull(f, az, z, off=0.):
    d = np.stack([np.sin(az), -np.cos(az), 0*az], 1); p = d*.02; p[:, 2] = z; r = np.full(len(az), .02)
    lo, hi = np.full(len(az), .0), np.full(len(az), .16)
    for _ in range(26): r = (lo+hi)/2; p[:, :2] = d[:, :2]*r[:, None]+A([0, .0]); v = f(p)-off; lo = np.where(v < 0, r, lo); hi = np.where(v < 0, hi, r)
    return p
def slot(): return SI["hair"]
LINES = dict(
    mop=[(0, .046), (22, .050), (38, .044), (50, .028), (60, .004), (70, -.022), (84, -.030), (100, -.030), (122, -.046), (140, -.068), (160, -.080), (180, -.084)],
    short=[(0, .072), (22, .076), (38, .069), (50, .050), (60, .028), (70, .004), (77, -.020), (84, -.006), (92, .018), (108, .016), (122, -.012), (140, -.052), (160, -.066), (180, -.070)],
    full=[(0, .064), (22, .070), (38, .064), (50, .046), (60, .026), (70, .004), (77, -.016), (84, -.004), (92, .016), (108, .014), (122, -.016), (140, -.066), (160, -.082), (180, -.086)],
    back=[(0, .074), (22, .076), (38, .068), (50, .050), (60, .030), (70, .010), (77, -.010), (84, .004), (92, .018), (108, .012), (122, -.018), (140, -.066), (160, -.080), (180, -.082)],
    bald=[(0, .030), (22, .030), (38, .030), (50, .030), (60, .026), (70, .010), (77, -.018), (84, -.006), (92, .018), (108, .016), (122, -.012), (140, -.054), (160, -.068), (180, -.072)])
def cap(m, f, line, thick, N=32, rows=8, groove=.0015, seed=2, crown=C0, jag=.004, tone=.86, zig=0.):
    az = 2*np.pi*np.arange(N)/N; deg = np.degrees(np.where(az > np.pi, 2*np.pi-az, az)); z = np.interp(deg, *zip(*LINES[line])); r = rng(seed); z = z+r.uniform(-jag, jag*.4, N)+zig*np.where(np.arange(N) % 2, -1., .6)*(np.abs(deg-80) > 14)
    h = on_skull(f, az, z); us = np.linspace(0, 1, rows+1)[1:]**.92; pr = None; cen = A([0, .012, .030]); out = []
    e0 = crown-cen; l0 = np.linalg.norm(e0)
    pole = None; grid = []
    for u in us:
        e1 = h-cen; l1 = np.linalg.norm(e1, axis=1); om = np.arccos(np.clip((e1/l1[:, None])@(e0/l0), -1, 1))[:, None]; d = (e0/l0*np.sin((1-u)*om)+e1/l1[:, None]*np.sin(u*om))/np.sin(om); d /= np.linalg.norm(d, axis=1)[:, None]; p = cen+d*(l0*(1-u)+l1*u)[:, None]; th = thick(p, u, deg)*sst(1.02, .72, A([u]))[0]+.0006; th = th*(1+0*u)+groove*np.where(np.arange(N) % 2, 1., -1.)*sst(0, .35, A([u]))[0]*sst(1.1, .8, A([u]))[0]; p = proj_off(f, p, np.maximum(th, .0012) if groove else th); grid.append(p)
    pole = proj_off(f, (cen+e0)[None], thick(crown[None], 0., A([90.]))+.0006)
    i0 = m.v(pole, 1.)[0]
    for j, p in enumerate(grid):
        u = us[j]; k = 1-.16*sst(.75, 1., A([u]))[0]; r_ = m.v(p, k*tone*np.where(np.arange(N) % 2, 1.03, .90 if groove else 1.03)); grid[j] = r_
        if j == 0: [m.f((i0, r_[i], r_[(i+1) % N]), slot()) for i in range(N)]
        else: m.strip(grid[j-1], r_, slot())
    edge = proj_off(f, m.P()[grid[-1]], np.full(N, -.003)); e = m.v(edge, .7*tone); m.strip(grid[-1], e, slot()); return grid
def proj_off(f, p, th, it=8):
    p = p.copy()
    for _ in range(it): g = grad(f, p, 2e-3); g /= np.linalg.norm(g, axis=1)[:, None]; p -= g*np.clip(f(p)-th, -.02, .02)[:, None]
    return p
def lock(m, f, p, way, ln, wd, th, lift=.004, seg=5, tone=1., tip=.25, sag=0., rise=0., kind=None):
    """One tapered clump that follows the head: `way(p)` the direction it is combed; th the height of the hair under it."""
    pts = [A(p, float)]
    for i in range(seg):
        q = pts[-1]; g = grad(f, q[None], 2e-3)[0]; g /= np.linalg.norm(g); d = way(q); d = d-g*(d@g); d = d/(np.linalg.norm(d)+1e-9); q = q+d*ln/seg+A([0, 0, -sag*ln/seg]); q = proj_off(f, q[None], np.array([th(q)+rise*((i+1)/seg)**2]), 3)[0]; pts.append(q)
    prev = None; pts = A(pts)
    for i, q in enumerate(pts):
        u = i/seg; g = grad(f, q[None], 2e-3)[0]; g /= np.linalg.norm(g); d = pts[min(i+1, seg)]-pts[max(i-1, 0)]; s = np.cross(g, d); s /= np.linalg.norm(s)+1e-9; w = wd*(np.interp(u, [0, .15, .5, .8, 1], [.80, .95, 1, .80, tip*.6])); h = lift*np.interp(u, [0, .25, .6, .85, 1], [-.9, .4, 1, .85, .15]); t = tone*np.interp(u, [0, .35, 1], [.80, .97, 1.03])
        r = [m.v(q-s*w-g*lift*1.0, t*.80, kind)[0], m.v(q-s*w*.38+g*h, t, kind)[0], m.v(q+s*w*.38+g*h*.92, t*.97, kind)[0], m.v(q+s*w-g*lift*1.0, t*.80, kind)[0]]
        if prev: [m.f((prev[k], prev[k+1], r[k+1], r[k]), slot()) for k in range(3)]
        else: root = r
        prev = r
    m.locks = getattr(m, "locks", [])
def layers(m, sk, th, rings, crown, comb=(0, 0, 0), seg=3, seed=5, lift=.0045, keep=lambda p: True, wide=.62):
    """Locks in rings from the crown out, each over the next like shingles. rings: (how far 0..1, how many, length)."""
    r = rng(seed); cen = A([0, .012, .030])
    for k, (u, n, ln) in reversed(list(enumerate(rings))):
        for i in range(n):
            a = 2*np.pi*(i+.5*(k % 2)+r.uniform(-.18, .18))/n; e = (crown-cen)*(1-u)+A([np.sin(a)*.085, -np.cos(a)*.10, .0])*u; p = proj_off(sk, (cen+e*1.25)[None], A([.012]), 14)[0]
            if not keep(p): continue
            rr = np.hypot(*(p-crown)[:2])+.01; w = min(2*np.pi*rr/n*wide, .017); lock(m, sk, p, lambda q: unit(q-crown+A([0, 0, -.03]))+A(comb), ln*r.uniform(.88, 1.15), w*r.uniform(.9, 1.1), th, lift, seg, r.uniform(.93, 1.05), rise=.0015, tip=.35)
def curtain(m, f, H, az0, zlen, thick, N=26, rows=9, seed=4, kind=None, inner=.010, wave=.0035, spread=None):
    """Hair that hangs from the head: a sheet from the crown over the hairline to its ends, open at the face."""
    az = np.radians(np.linspace(az0, 360-az0, N)); deg = np.degrees(np.where(az > np.pi, 2*np.pi-az, az)); r = rng(seed); ends = np.interp(deg, *zip(*zlen))+r.uniform(-.006, .004, N); grid = []; lane = np.cos(np.arange(N)*2.1)*.6+np.cos(np.arange(N)*1.13+1)*.5
    d = np.stack([np.sin(az), -np.cos(az), 0*az], 1)
    for j in range(rows+1):
        u = j/rows; z = .100*(1-u)+ends*u; over = proj_off(f, on_skull(f, az, np.maximum(z, -.045)), A([thick(g_, u) for g_ in deg])*(.55+.45*sst(az0-2, az0+28, deg))); over[:, 2] = z; low = sst(-.02, -.09, z); s = spread(u) if spread else 1.
        over[:, :2] = over[:, :2]*(1+low*(s-1))[:, None]; over += d*(lane*wave*(.3+.7*u)*sst(az0, az0+30, deg))[:, None]; grid.append(over)
    for p in grid:                                                                       # round the nape, not through it
        x, y = p[:, 0], p[:, 1]-.034; h = np.hypot(x, y)+1e-6; k = np.where(y > -.03, np.maximum(1, (.080*np.ones(len(p)))/h), 1); k = 1+(k-1)*sst(-.02, -.05, p[:, 2]); p[:, 0] = x*k; p[:, 1] = y*k+.034
    ids = []
    for j, p in enumerate(grid): ids.append(m.v(p, .80+.20*sst(0, .5, A([j/rows]))[0]*1.0-.10*(j == rows)+.06*lane*(j > 1), kind)); (m.strip(ids[-2], ids[-1], slot(), False) if j else None)
    P = m.P(); inn = P[ids[-1]]-d*inner+A([0, 0, .006]); a = m.v(inn, .70, kind); up = P[ids[-3]]-d*inner*1.2; bb = m.v(up, .40, kind); m.strip(ids[-1], a, slot(), False); m.strip(a, bb, slot(), False); m.cur = {*a, *bb}
    for e, s in ((0, 1), (-1, -1)):                                                      # the front edges' thickness
        ed = [r_[e] for r_ in ids]; q = P[ed]-d[e]*inner*.9+A([0, .004, 0]); r2 = m.v(q, .70, kind); m.strip(ed, r2, slot(), False); m.cur |= {*r2}
    return ids
def both(m, ids, a):
    for j in range(a, len(ids)-1): m.back = getattr(m, "back", [])+[(p, q, s, r) for p, q, r, s in zip(ids[j], ids[j][1:], ids[j+1], ids[j+1][1:])]
def finish(m, f, n0=0):
    m.orient(lambda p: f(p), None); return m
def build(style, k):
    f = HD.head(k); k_ = k; sk = lambda p: HD.skull(p, k_); m = Part("hair_"+style, "head"); r = rng(7)
    top = lambda p: sst(.040, .095, p[:, 2])
    if style == "swept":
        def th(p,u,deg): return .005+.013*top(p)
        cap(m,sk,"short",th,N=36,rows=8,jag=.005,groove=.0016)
        for y in (.043,.007,-.028,-.057):
            for x in np.linspace(-.051,.051,7):
                p=proj_off(sk,A([[x+r.uniform(-.005,.005),y,.128-.65*abs(x)]]),A([.014]),14)[0]
                way=A([r.uniform(-.4,.15),1,r.uniform(-.2,.25)])
                lock(m,sk,p,lambda q:way,r.uniform(.068,.088),r.uniform(.009,.015),lambda q:th(q[None],0,0)[0],.007,4,r.uniform(.78,1.04),rise=r.uniform(.004,.014))
        P=m.P()
        P[:,1]+=.035*sst(.073,.146,P[:,2])*sst(-.061,.012,P[:,1])
        P[:,2]-=.004*sst(.08,.14,P[:,2])
        m.put(P)
    if style == "short":
        def th(p, u, deg): return .0048+.013*top(p)+.005*sst(.01, -.07, p[:, 1])*top(p)
        cap(m, sk, "short", th, N=44, rows=9, jag=.0025, groove=.0009); T1 = lambda q: float(th(q[None], 0, 0)[0]); r = rng(3)
        for j, y in enumerate(np.linspace(.055, -.050, 5)):                               # combed across, the front rows lifted
            for i, x in enumerate(np.linspace(-.043, .030, 5)):
                p = proj_off(sk, A([[x+r.uniform(-.004, .004), y+r.uniform(-.004, .004), .15]]), A([.012]), 14)[0]; lock(m, sk, p, lambda q: A([.8, -.35 if y < 0 else .15, -.12]), .044*r.uniform(.9, 1.1), .0125, lambda q: T1(q)*.98, .0042, 3, r.uniform(.94, 1.05), rise=.002)
        for i, x in enumerate(np.linspace(-.050, .040, 8)): p = proj_off(sk, A([[x, -.050+.25*abs(x)**1.2, .13]]), A([.014]), 14)[0]; lock(m, sk, p, lambda q: A([.42, -1., .05]), .036*r.uniform(.9, 1.1), .0095, lambda q: T1(q), .0055, 4, r.uniform(.95, 1.06), rise=.007, tip=.4)
    if style == "mop":
        def th(p, u, deg): return .0135+.010*top(p)
        cap(m, sk, "mop", th, N=44, rows=9, jag=.006, groove=.0022, zig=.0050); T1 = lambda q: float(th(q[None], 0, 0)[0]); r = rng(5); c = A([0, .046, .118])
        for i, x in enumerate(np.linspace(-.050, .050, 9)): p = proj_off(sk, A([[x*.8, -.045+.3*abs(x), .13]]), A([.018]), 14)[0]; lock(m, sk, p, lambda q: A([.25+6*x, -.6, -.75]), r.uniform(.060, .072), .0115, lambda q: .0135+.07*max(q[2]-.045, 0), .0050, 4, r.uniform(.95, 1.06), rise=.001, tip=.4)
    if style == "messy":
        def th(p, u, deg): return .0095+.013*top(p)
        cap(m, sk, "full", th, N=44, rows=9, jag=.006, groove=.0019, zig=.0045); T1 = lambda q: float(th(q[None], 0, 0)[0]); r = rng(12); c = A([.012, .046, .118])
        for i, (x, y) in enumerate([(x, y) for y in (.045, .015, -.012, -.036) for x in (-.040, -.022, -.003, .016, .034)]):
            p = proj_off(sk, A([[x+r.uniform(-.006, .006), y+r.uniform(-.006, .006), .15]]), A([.014]), 14)[0]; lock(m, sk, p, lambda q: unit(q-c+A([0, 0, -.02]))+A([.45, -.35, 0]), .052*r.uniform(.85, 1.15), .0115, lambda q: T1(q)*.98, .0050, 4, r.uniform(.94, 1.05), rise=.003, tip=.4)
        for i, x in enumerate(np.linspace(-.048, .046, 9)):
            p = proj_off(sk, A([[x*.85, -.052+.25*abs(x), .13]]), A([.018]), 14)[0]; lock(m, sk, p, lambda q: A([.50+3*x, -.55, -.80]), r.uniform(.050, .064), .0100, lambda q: .010+.10*max(q[2]-.045, 0), .0050, 4, r.uniform(.95, 1.06), rise=.001, tip=.4)
    if style == "thin":                                                                  # an older man's: the sides and back only
        def th(p, u, deg): g = sst(48, 82, deg)*sst(.088, .052, p[:, 2]); return .0062*g-.0045*(1-g)
        cap(m, sk, "bald", th, jag=.002, rows=9, groove=0., N=40)
        P = m.P(); ok = [abs(np.degrees(np.arctan2(*(P[list(q)].mean(0)[[0, 1]]*A([1, -1]))))) > 56 and P[list(q)].mean(0)[2] < .080 for q in m.F]; m.F = [q for q, k_o in zip(m.F, ok) if k_o]; m.S = [q for q, k_o in zip(m.S, ok) if k_o]
    if style == "bob":
        th = lambda deg, u: .009+.006*np.sin(np.pi*min(u*1.3, 1))+.013*(1-u)
        def tc(p, u, deg): return .011+.012*top(p)
        cap(m, sk, "full", tc, jag=.001); ids = curtain(m, sk, None, 47, [(47, -.074), (60, -.086), (80, -.092), (120, -.100), (180, -.104)], th, 26, 9, inner=.012, spread=lambda u: 1.0+.03*np.sin(u*2.6)); bang(m, sk, r, .55)
    if style == "long":
        th = lambda deg, u: .009+.008*np.sin(np.pi*min(u*1.3, 1))+.009*(1-u)
        cap(m, sk, "full", lambda p, u, deg: .010+.012*top(p), jag=.001); ids = curtain(m, sk, None, 50, [(50, -.150), (60, -.165), (80, -.205), (120, -.240), (180, -.250)], th, 26, 12, inner=.012, wave=.0045, spread=lambda u: 1.0-.12*sst(.5, .8, A([u]))[0]+.10*sst(.7, 1, A([u]))[0]); bang(m, sk, r, .3)
    if style in ("tail", "bun"):
        def th(p, u, deg): return .0060+.006*top(p)
        cap(m, sk, "back", th, jag=.002, N=36, groove=.002); T1 = lambda q: float(th(q[None], 0, 0)[0]); knot = A([0, .118, .060])
        for i in range(26):
            a = np.radians(r.uniform(18, 150)*(1 if i % 2 else -1)); z = np.interp(abs(np.degrees(a)), [18, 60, 90, 150], [.078, .040, .036, -.04])+r.uniform(0, .035); p = proj_off(sk, on_skull(sk, A([a]), A([z])), A([.007]))[0]; lock(m, sk, p, lambda q: knot-q, min(np.linalg.norm(knot-p)*.95, .13), .0095, T1, .0028, 6, r.uniform(.88, 1.06), tip=.8)
        nb = len(m.F)
        if style == "tail":
            n = 10; prev = None; path = [(.108, .060), (.126, .058), (.146, .046), (.156, .015), (.154, -.030), (.148, -.080), (.140, -.125), (.135, -.150)]; rad = [.012, .013, .019, .023, .023, .019, .012, .002]
            for j, ((y, z), q) in enumerate(zip(path, rad)):
                a = path[max(j-1, 0)]; e = path[min(j+1, len(path)-1)]; d = unit([0, e[0]-a[0], e[1]-a[1]]); s = A([1., 0, 0]); w = np.cross(s, d); t = 2*np.pi*np.arange(n)/n; k = 1+.13*np.cos(t*5+j*.35)*(j > 1); ring = m.v(A([0, y, z])+(np.cos(t)*q*1.25*k)[:, None]*s+(np.sin(t)*q*.85*k)[:, None]*w, 1.*(.9+.12*np.cos(t*5+j*.35)) if j != 1 else .35, "tail" if j > 3 else None)
                if prev: m.strip(prev, ring, slot())
                prev = ring
        else:
            n = 12; c = A([0, .112, .066]); prev = None
            for j, v in enumerate(np.linspace(-1, .98, 7)): q = np.sqrt(1-v*v); t = 2*np.pi*np.arange(n)/n; k = 1+.07*np.cos(t*4+j*1.0); ring = m.v(c+np.stack([np.cos(t)*q*.031*k, np.full(n, v*.024)+.012, np.sin(t)*q*.030*k], 1), .85+.15*np.cos(t*4+j)); (m.strip(prev, ring, slot()) if prev else None); prev = ring
    if style in ("tail", "bun"):
        whole = m.F; m.F = whole[:nb]; m.orient(sk); a_ = m.F; m.F = whole[nb:]; m.orient(lambda p: curve(p, [(0, *q) for q in path], rad, .003) if style == "tail" else ell(p, (0, .124, .066), (.031, .024, .03))); m.F = a_+m.F; return m
    fall = lambda p: smin(sk(p), curve(p, [(0, .012, -.02), (0, .020, -.30)], [.05, .05], .01), .02)
    m.f0 = sk; m.orient(fall if style in ("bob", "long") else lambda p: smin(sk(p), curve(p, [(0, *q) for q in path], rad, .003), .003) if style == "tail" else (smin(sk(p), ell(p, (0, .124, .066), (.031, .024, .03)), .004) if style == "bun" else sk(p)), None)
    if style in ("bob", "long"):                                                         # the sheet's inside, a copy of its outside
        inn = {}; low = {i for r_ in ids[2:] for i in r_}|m.cur; P = m.P(); N = m.normals()
        for q in [q for q in m.F if all(i in low for i in q)]:
            for i in q:
                if i not in inn: inn[i] = int(m.v((P[i]-N[i]*.002)[None], .72, "tail" if m.K[i] == "tail" else None)[0])
            m.f(tuple(inn[i] for i in q[::-1]), slot()); m.inn.append(len(m.F)-1)
    return m
def bang(m, sk, r, part):
    """Swept from a parting to both sides over the forehead."""
    px = -.022
    for s, n in ((1, 7), (-1, 4)):
        for i in range(n):
            y = -.055+i*.012; p = proj_off(sk, A([[px+s*.004, y, .13]]), A([.020]), 14)[0]; lock(m, sk, p, lambda q: A([s*1., .35*part, -.75+.9*(q[2]-.07)*0-.6*(abs(q[0]) > .045)]), .090 if s > 0 else .070, .0125, lambda q: .0135+.012*float(sst(.040, .095, A([q[2]]))[0]), .0045, 6, r.uniform(.88, 1.06), rise=-.003, tip=.5)
