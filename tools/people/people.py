# SPDX-License-Identifier: GPL-3.0-or-later
"""Puts a person together: body, outfit, hair, the shapes and the weights, as plain arrays."""
from hair import *
import police as PO
def ease(T, d, lo=-1., hi=9., front=None): return [(z, cx, cy, rx+d, rf+(d if front is None else front), rb+d) for z, cx, cy, rx, rf, rb in T if lo <= z <= hi]
MANB = dict(female=0., hand=1., hemfollow=.45)
def man(): b = Body(**MANB); b.k = HD.MAN; return b
JEANS = dict(rl=[.099, .083, .066, .065, .058], waist=1.03, long=.030, amp=.0085)
CHINO = dict(rl=[.099, .084, .068, .066, .054], waist=1.03, long=.022, amp=.0075)
def trT(b, d=.006): return ease(b.T, d*.8, .68, 1.2)
def jacket(b):
    """A light zip jacket worn open over a tee."""
    T = [(.80, 0, .008, .196, .136, .146), (.92, 0, .008, .194, .134, .146), (1.00, 0, .006, .190, .132, .138), (1.09, 0, .004, .184, .131, .126), (1.18, 0, .004, .183, .133, .122), (1.28, 0, .008, .186, .135, .126), (1.36, 0, .012, .184, .129, .132), (1.42, 0, .018, .158, .108, .120), (1.47, 0, .020, .108, .078, .090), (1.52, 0, .016, .074, .066, .066), (1.62, 0, .008, .070, .064, .066)]
    m = top(b, name="jacket", G=dict(T=T, ra=[.062, .059, .055, .052, .043], hem=.90, open=[(.85, .42), (1.0, .36), (1.2, .34), (1.40, .42), (1.5, .62)], neck=(.069, .064, .055, 1.462, 1.512), rows=12), slot=SI["top"])
    sleevefolds(b, m, .0100, 1); edge_in(m, .0055, .045, SI["top"])
    sp = lambda a, i: (1+.25*sst(1.4, .5, a)*(i > 1), np.where(np.arange(len(a)) >= 0, 1+.9*sst(1.6, .5, a)*(i > 4), 1))
    collar(m, [(-.002, .016), (-.003, .030), (.002, .036), (.008, .031), (.014, .010), (.021, -.018), (.017, -.020), (.006, -.004)], SI["top"], spread=sp, tone=[.8, .9, 1, 1, 1, .95, .7, .5]); lining(b, m, SI["top"]); return m
def suit(b):
    """A dark suit jacket, buttoned, over a white shirt and a black tie."""
    T = [(.72, 0, .010, .192, .134, .146), (.80, 0, .008, .192, .133, .146), (.92, 0, .008, .189, .130, .144), (1.00, 0, .006, .180, .126, .133), (1.09, 0, .004, .172, .124, .120), (1.18, 0, .004, .175, .127, .117), (1.28, 0, .008, .186, .132, .124), (1.36, 0, .012, .186, .127, .131), (1.42, 0, .018, .160, .106, .119), (1.47, 0, .020, .108, .078, .090), (1.52, 0, .016, .075, .068, .067), (1.62, 0, .008, .072, .066, .066)]
    m = top(b, name="suit", G=dict(T=T, ra=[.063, .058, .053, .049, .040], hem=.80, open=[(.78, .20), (.92, .055), (1.02, .012), (1.09, .012), (1.16, .10), (1.28, .27), (1.38, .42), (1.46, .56), (1.5, .62)], neck=(.069, .064, .055, 1.462, 1.512), rows=16), slot=SI["top"])
    sleevefolds(b, m, .0060, 3); edge_in(m, .0055, .045, SI["top"])
    lapels(b, m)
    collar(m, [(-.002, .010), (-.002, .017), (.003, .020), (.009, .014), (.014, -.002), (.016, -.012), (.011, -.012), (.004, -.002)], SI["top"], tone=[.8, .95, 1.1, 1.15, 1.15, 1, .7, .5]); lining(b, m, SI["top"]); return m
def lapels(b, m):
    """The fronts folded back: a leaf along each edge from the button up to the notch under the collar, and the button."""
    H = b.SH[2]/1.404; P = m.P(); L = Part("lapel", "torso")
    for col in (0, -1):
        e = A([P[r[col]] for r in m.grid]); e = e[np.argsort(e[:, 2])]; rows = []; g = np.sign(e[len(e)//2, 0])
        for t in np.linspace(0, 1, 12):
            z = (1.10+.345*t)*H; x = np.interp(z, e[:, 2], e[:, 0]); w = .058*sst(0, .62, t)*(1 if t < .80 else .72)*H; q = np.stack([x+g*w*A([-.06, .5, 1.]), np.full(3, -.3), z+w*A([0, .05, .16])], 1); rows.append(L.v(project_dir(m, q, A([.0045, .0085, .0040])), 1.3))
        for x, y in zip(rows, rows[1:]): L.strip(x, y, SI["top"], False)
    L.orient(m.shape); q = project_dir(m, A([[.012, -.3, 1.075*H]]), .003)[0]; join(m, L); join(m, PO.lump(q, A([0, -1., 0]), A([0, 0, 1.]), .016, .016, .005, SI["trim"]))
def shirt(b):
    """What shows of the shirt, its collar's two points and the tie on it."""
    m = innertop(b, .0135, crew=False) if 0 else innertop(b, .0135); H = b.SH[2]/1.404
    for z0, z1, w, o in ((1.02, 1.425, .019, .0065), (1.418, 1.452, .015, .0125)): zipline(m, z0, z1, H, w=w, off=o, n=16)
    for g in (1, -1):
        p = Part("point", "torso"); q = project_dir(m, A([[g*.010, -.3, 1.462], [g*.050, -.3, 1.480], [g*.060, -.3, 1.440], [g*.034, -.3, 1.420]])*A([H, 1, H]), .0145); r = p.v(q); p.f(tuple(r) if g < 0 else tuple(r[::-1]), SI["layer"]); p.orient(m.shape) if hasattr(m, "shape") else None; join(m, p)
    return m
def lining(b, m, slot):
    """A collar that folds over shows its inside at the neck and that same side again on the fall: turn it, and add the other side as a copy."""
    fs = m.collar; P = m.P()
    for j in fs: m.F[j] = m.F[j][::-1]
    N = m.normals(); use = sorted({i for j in fs for i in m.F[j]}); at = dict(zip(use, m.v(P[use]-N[use]*.0016, .7)))
    for j in fs: m.f(tuple(at[i] for i in m.F[j][::-1]), slot); m.inn.append(len(m.F)-1)
def innertop(b, d=.0145, slot=SI["layer"], crew=True, open_=.62, lo=.912):
    """Only the front that shows under an open jacket, with its neckband all the way round."""
    m = Part("inner", "inner"); H = b.SH[2]/1.404; T = ease(b.T, d); f = lambda p: column(p, T, 2.3); n = 13; an = np.linspace(-open_, open_, n); grid = []
    for z in np.linspace(lo, 1.425, 14)*H: v = table(T, np.full(n, z)); grid.append(m.v(np.stack([v[:, 2]*np.sin(an), v[:, 1]-v[:, 3]*np.cos(an), np.full(n, z)], 1)))
    N = 18; a = np.linspace(-1.75, 1.75, N); c = np.cos(a); E = np.stack([np.sin(a)*.066*H, .004-np.where(c > 0, c*.074, c*.054)*H, (1.452+(1.512-1.452)*(.5-.5*c)**.8)*H], 1); ro = E*A([1, 1, 1])+0; ro[:, :2] = (E[:, :2]-A([0, .01]))*1.35+A([0, .01]); ro[:, 2] -= .020*H
    e2 = E.copy(); w = m.v(project(f, ro, 6)); r1 = m.v(E); r2 = m.v(E+A([0, 0, .012])*H); r3 = m.v((E-A([0, .01, 0]))*A([.95, .95, 1])+A([0, .01, .013*H])); r4 = m.v((E-A([0, .01, 0]))*A([.93, .93, 1])+A([0, .01, -.006]), .6)
    for x, y in ((w, r1), (r1, r2), (r2, r3), (r3, r4)): m.strip(x, y, slot, False)
    # the front panel up to the band
    top_ = grid[-1]; k = m.v(project(f, A([m.V[i]*0+A([np.sin(t)*.085*H, .010-np.cos(t)*.082*H, 1.440*H]) for i, t in zip(top_, an)]), 6)); grid.append(k)
    for r in range(len(grid)-1): m.strip(grid[r], grid[r+1], slot, False)
    P = m.P(); N_ = grad(f, P); N_ /= np.linalg.norm(N_, axis=1)[:, None]; z = P[:, 2]/H; body = (z < 1.42)
    d_ = .0045*value(np.stack([P[:, 0]*10, P[:, 1]*10, P[:, 2]*8], 1), 4)+.003*np.exp(-((z-1.02)/.07)**2)*ridge((z+.2*P[:, 0])/.05*2*np.pi*.7+value(P*14, 2)); m.put(P+N_*(d_*body-.030*sst(.048, .085, np.abs(P[:, 0]))*(z < 1.41))[:, None]); m.orient(f); m.shape = f; return m
def hoodie(b):
    T = [(.80, 0, .008, .184, .124, .138), (.90, 0, .008, .186, .126, .140), (.96, 0, .006, .194, .136, .142), (1.04, 0, .004, .190, .136, .130), (1.12, 0, .002, .180, .132, .118), (1.20, 0, .003, .178, .132, .116), (1.28, 0, .008, .183, .134, .124), (1.36, 0, .012, .182, .127, .130), (1.42, 0, .018, .156, .106, .118), (1.47, 0, .020, .108, .078, .090), (1.52, 0, .016, .076, .070, .068), (1.62, 0, .008, .074, .068, .068)]
    m = top(b, name="hoodie", G=dict(T=T, ra=[.063, .061, .057, .053, .040], hem=.895, neck=(.073, .066, .062, 1.452, 1.515), rows=12)); sleevefolds(b, m, .0100, 11, .9); rib(b, m, 1.0); edge_in(m, .005, .04, SI["top"])
    collar(m, [(-.004, .006), (-.012, .004), (-.016, -.02)], SI["top"], tone=[.95, .7, .5]); hood(b, m); pocket(b, m); return m
def rib(b, m, H, tone=.86):
    """Knitted bands at the hem and the cuffs: drawn in, a shade darker."""
    P = m.P(); N = m.normals()
    for r, d in ((m.grid[0], -.006), (m.grid[1], -.004)):
        for i in r: P[i] += N[i]*d; m.C[i] = m.C[i]*tone
    for s in (m.sl, m.sr):
        for r, d in ((s[-1], -.004), (s[-2], -.003)):
            for i in r: P[i] += N[i]*d; m.C[i] = m.C[i]*tone
    m.put(P)
def hood(b, m, size=1.):
    """Lying on the back: a deep fold round the neck that hangs behind as a soft bag."""
    H = b.SH[2]/1.404; h = Part("hood", "torso"); N = 26; a = np.radians(np.linspace(-158, 158, N)); u = np.abs(a)/np.pi; c = np.cos(a); s = np.sin(a); grid = []       # a from the back (0) to the throat
    bk = sst(1.75, .2, np.abs(a)); base = np.stack([s*.086, .014+c*np.where(c > 0, .078, .080), 1.452+.058*(.5+.5*c)], 1); out = np.stack([s, c, 0*c], 1)
    prof = [(-.004, -.016, 0, 0), (.012, .000, .008, -.030), (.024, .018, .022, -.030), (.022, .038, .030, -.004), (.006, .050, .020, .010), (-.012, .046, .006, .006), (-.022, .026, -.006, -.010), (-.024, .000, -.012, -.040)]
    for i, (o, z, bo, bz) in enumerate(prof): w = .55+.45*sst(2.7, 1.6, np.abs(a)); p = base+out*((o*w+bo*bk)*size)[:, None]+np.outer((z*w+bz*bk)*size, (0, 0, 1.)); grid.append(h.v(p*H, [1, 1, 1, 1, .95, .8, .6, .42][i]))
    # the bag: the back's outside hangs lower
    for r in range(len(grid)-1): h.strip(grid[r], grid[r+1], SI["top"], False)
    P = h.P(); bag = np.exp(-(P[:, 0]/.075/H)**2)*(P[:, 1] > .05*H); low = A([i for r in grid[:3] for i in r]); mk = np.zeros(len(P)); mk[grid[0]] = 1.; mk[grid[1]] = .8; mk[grid[2]] = .35; P[:, 2] -= bag*mk*.085*H*size; P[:, 1] += bag*mk*.010
    P += h.normals()*0; P += (value(P*26, 5)*.004)[:, None]*A([.6, .8, .3]); h.put(P); cen = lambda p: np.sqrt((np.hypot(p[:, 0], p[:, 1]-.014*H)-.092*H)**2+((p[:, 2]-1.468*H-.03*H*(p[:, 1] > 0)))**2)-.02; h.orient(cen); join(m, h)
    for g in (1, -1):                                                                     # drawstrings
        q = [(.018*g, -.076, 1.450), (.021*g, -.108, 1.425), (.023*g, -.132, 1.390), (.024*g, -.143, 1.345), (.024*g, -.146, 1.305)]; cord(m, project(m.shape, A(q)*H, 5, .003), .0028, SI["layer"], "torso")
def cord(m, pts, r, slot, kind, n=5):
    c = Part("cord", kind); prev = None
    for i, p in enumerate(pts): d = unit(pts[min(i+1, len(pts)-1)]-pts[max(i-1, 0)]); x = unit(np.cross(d, (.3, 1, .2))); y = np.cross(d, x); t = 2*np.pi*np.arange(n)/n; q = c.v(p+r*(np.cos(t)[:, None]*x+np.sin(t)[:, None]*y)); (c.strip(prev, q, slot) if prev else None); prev = q
    c.f(prev, slot); ln = pts; c.orient(lambda p: curve(p, list(ln), [r*.5]*len(ln))); join(m, c)
def pocket(b, m):
    H = b.SH[2]/1.404; p = Part("pocket", "torso"); n, k = 9, 5; g = []
    for j in range(k):
        v = j/(k-1); z = .955+.135*v; w = np.interp(v, [0, .35, 1], [.105, .105, .062]); x = np.linspace(-w, w, n); q = np.stack([x, np.full(n, -.2), np.full(n, z)], 1)*H; ed = (np.abs(np.linspace(-1, 1, n)) > .99)|(j in (0, k-1)); g.append(p.v(project_dir(m, q, np.where(ed, .001, .0065)), np.where(ed, .80, 1.)))
    for r in range(k-1): p.strip(g[r], g[r+1], SI["top"], False)
    p.orient(m.shape); join(m, p)
def ray(m, q):
    """Where rays along +y meet the part's own faces (nearest)."""
    P = m.P(); T = A([(f[0], f[i], f[i+1]) for f in m.F for i in range(1, len(f)-1)]); a, b, c = P[T[:, 0]], P[T[:, 1]], P[T[:, 2]]; out = np.full(len(q), 1e9)
    for i, p in enumerate(q):
        d = (b[:, 0]-a[:, 0])*(c[:, 2]-a[:, 2])-(c[:, 0]-a[:, 0])*(b[:, 2]-a[:, 2]); d = np.where(np.abs(d) < 1e-12, 1e-12, d); u = ((p[0]-a[:, 0])*(c[:, 2]-a[:, 2])-(c[:, 0]-a[:, 0])*(p[2]-a[:, 2]))/d; v = ((b[:, 0]-a[:, 0])*(p[2]-a[:, 2])-(p[0]-a[:, 0])*(b[:, 2]-a[:, 2]))/d; ok = (u >= -1e-6) & (v >= -1e-6) & (u+v <= 1+1e-6); y = a[:, 1]+u*(b[:, 1]-a[:, 1])+v*(c[:, 1]-a[:, 1]); y = y[ok & (y > p[1])]; out[i] = y.min() if len(y) else 1e9
    return out
def project_dir(m, q, off): y = ray(m, q); q = q.copy(); q[:, 1] = np.where(y < 1e8, y, q[:, 1])-off; return q
def join(m, h):
    n = len(m.V); m.txt = getattr(m, "txt", [])+[len(m.F)+j for j in getattr(h, "txt", [])]; m.V += h.V; m.C += h.C; m.K += h.K; m.F += [tuple(i+n for i in q) for q in h.F]; m.S += h.S
def zipline(m, z0, z1, H, w=.007, slot=SI["trim"], x0=0., n=22, off=.0055):
    p = Part("zip", "torso"); g = []
    for z in np.linspace(z0, z1, n): q = np.stack([x0+A([-w, 0, w]), np.full(3, -.3), np.full(3, z)], 1)*A([H, 1, H]); g.append(p.v(project_dir(m, q, A([.0005, off, .0005]))))
    for a, b_ in zip(g, g[1:]): p.strip(a, b_, slot, False)
    p.orient(m.shape); join(m, p)
def bands(m, b, zs=(1.02, 1.17), sleeve=True, slot=SI["band"], h=.022):
    """Reflective bands: the garment's own faces cannot carry crisp edges, so thin loops lie on it."""
    H = b.SH[2]/1.404; p = Part("bands", "torso")
    def loop(ring_pts, up):
        n = len(ring_pts); c = ring_pts.mean(0); q = ring_pts
        rows = [p.v(q+up*s*h*H) for s in (-1, 1)]; return rows
    for z in zs:
        N = 32; t = 2*np.pi*np.arange(N)/N; rows = []
        for dz in (-h, h): q = np.stack([np.sin(t)*.15, -np.cos(t)*.10+.005, np.full(N, (z+dz)*H)], 1); rows.append(p.v(radial(m, q, A([0, .005*H, 0]), .0065)))
        p.strip(rows[0], rows[1], slot)
    base = len(p.F)
    if sleeve:
        for side in (1, -1):
            u = b.d1*A([side, 1, 1]); s0 = b.SH*A([side, 1, 1]); x = unit(A([0, -1., 0])-u*(-u[1])); y = np.cross(u, x); N = 16; t = 2*np.pi*np.arange(N)/N; rows = []
            for d in (.165-h, .165+h): c = s0+u*d*H; rows.append(p.v(radial_axis(m, c, (np.cos(t)[:, None]*x+np.sin(t)[:, None]*y), .0060), 1., "sleeve"))
            p.strip(rows[0], rows[1], slot)
    p.orient(m.shape); join(m, p)
def tri(m): P = m.P(); T = A([(f[0], f[i], f[i+1]) for f in m.F for i in range(1, len(f)-1)]); return P[T[:, 0]], P[T[:, 1]], P[T[:, 2]]
def hit(o, d, tr, far=.4, most=False):
    a, b, c = tr; e1, e2 = b-a, c-a; h = np.cross(d, e2); det = (e1*h).sum(1); det = np.where(np.abs(det) < 1e-14, 1e-14, det); s = o-a; u = (s*h).sum(1)/det; q = np.cross(s, e1); v = (q@d)/det; t = (e2*q).sum(1)/det; ok = (u >= -1e-5) & (v >= -1e-5) & (u+v <= 1+1e-5) & (t > 0) & (t < far); return (t[ok].max() if most else t[ok].min()) if ok.any() else None
def radial(m, q, cen, off):
    tr = tri(m); out = []
    for p in q: o = A([cen[0], cen[1], p[2]]); d = unit(p-o); t = hit(o, d, tr, .24, False); out.append(o+d*((t or .15)+off))
    # nearest hit from inside may be a turned-in edge; the outer wall is what we want
    return A(out)
def radial_axis(m, c, D, off):
    tr = tri(m); return A([c+d*((hit(c, d, tr, .12) or .06)+off) for d in D])
def badge(m, b):
    """POLIISI on the back and the chest, a belt with its radio and two pouches."""
    H = b.SH[2]/1.404; tr = tri(m); wd = m.shape and b.SH[0]/.17; SB = SI["band"]; tm = SI["trim"]
    k = PO.letters(hit, tr, "POLIISI", 0, 1.295*H, .064*min(1, b.SH[0]/.165), True, SB); k.txt = list(range(len(k.F))); c = PO.letters(hit, tr, "POLIISI", .070*b.SH[0]/.165, 1.285*H, .0175, False, SB); c.txt = []
    p = Part("belt", "torso"); N = 32; t = 2*np.pi*np.arange(N)/N; rows = []; cen = A([0, .005*H, 0])
    for dz, o in ((-.021, .004), (-.019, .011), (.019, .011), (.021, .004)): q = np.stack([np.sin(t)*.15, -np.cos(t)*.10+.005, np.full(N, (.955+dz)*H)], 1); rows.append(p.v(radial(m, q, cen, o), .8))
    for x, y in zip(rows, rows[1:]): p.strip(x, y, tm)
    p.orient(m.shape); up = A([0, 0, 1.])
    for deg, dz, w, h, d_, sl, tn in ((0, 0, .046, .034, .006, SB, .75), (52, .004, .046, .080, .030, tm, 1.), (-48, -.004, .052, .062, .026, tm, .9), (150, -.002, .060, .060, .024, tm, .9)):
        a = np.radians(deg); o = A([np.sin(a), -np.cos(a), 0]); q = radial(m, (cen+o*.1+up*(.955+dz)*H)[None], cen, .010)[0]; join(p, PO.lump(q, o, up, w*H, h*H, d_*H, sl, tn))
        if deg == 52: join(p, PO.lump(q+o*.014+up*.072*H+np.cross(up, o)*.012, o, up, .009, .065, .009, tm, 1.2))
    for x in (p, k, c): join(m, x)
def workjacket(b, police=False):
    T = [(.80, 0, .008, .194, .134, .148), (.92, 0, .008, .193, .134, .148), (1.00, 0, .006, .188, .132, .138), (1.09, 0, .004, .182, .130, .126), (1.18, 0, .004, .181, .132, .122), (1.28, 0, .008, .186, .134, .126), (1.36, 0, .012, .184, .128, .132), (1.42, 0, .018, .158, .107, .120), (1.47, 0, .020, .108, .078, .090), (1.52, 0, .016, .075, .068, .067), (1.62, 0, .008, .072, .066, .066)]
    m = top(b, name="workjacket", G=dict(T=T, ra=[.063, .060, .056, .053, .044], hem=.885, neck=(.073, .066, .060, 1.462, 1.515), rows=12)); sleevefolds(b, m, .0090, 21); edge_in(m, .005, .045, SI["top"]); H = b.SH[2]/1.404
    zipline(m, .892, 1.46, H); (bands(m, b, (1.135,), False), badge(m, b)) if police else bands(m, b)
    collar(m, [(.000, .020), (-.001, .040), (-.005, .046), (-.011, .040), (-.013, .0)], SI["top"], tone=[1, 1, .95, .7, .5]); return m
# ---------------------------------------------------------------- everything together
def bare(P, F, style):
    ln = dict(swept="short", short="short", messy="full", mop="mop", thin=None, bob="full", long="full", tail="back", bun="back").get(style)
    if not ln: return F
    az = np.degrees(np.abs(np.arctan2(P[:, 0], -P[:, 1]))); under = P[:, 2] > np.interp(az, *zip(*LINES[ln]))+.030; under &= ~((np.abs(P[:, 0]) > .05) & (P[:, 2] < .03) & (az < 110)); return [q for q in F if not all(under[i] for i in q)]
def eased(m, P, W, it=10):
    """Weights smoothed over the cloth, so an armpit folds softly; loose trims take the weights of the cloth beneath them."""
    n = len(P); E = {(min(a, b), max(a, b)) for q in m.F for a, b in zip(q, q[1:]+q[:1])}; E = A(sorted(E), int); lab = np.arange(n)
    while True:
        k = lab.copy(); np.minimum.at(k, E[:, 0], lab[E[:, 1]]); np.minimum.at(k, E[:, 1], lab[E[:, 0]])
        if (k == lab).all(): break
        lab = k
    main = lab == np.bincount(lab).argmax(); cn = np.zeros(n); np.add.at(cn, E.ravel(), 1); W = W.copy()
    for _ in range(it): a = np.zeros_like(W); np.add.at(a, E[:, 0], W[E[:, 1]]); np.add.at(a, E[:, 1], W[E[:, 0]]); W = np.where((cn > 0)[:, None], W*.5+a/np.maximum(cn, 1)[:, None]*.5, W)
    mi = np.where(main)[0]
    for i in np.where(~main)[0]:
        d = ((P[mi]-P[i])**2).sum(1); j = np.argpartition(d, 4)[:4]; w = 1/(d[j]+1e-8); W[i] = w@W[mi[j]]/w.sum()
    return W/W.sum(1, keepdims=True)
class Person:
    def __init__(s, b, parts, hair, brow=1., hat=False):
        s.b = b; s.inn = []; s.txt = []; SH = []; nf = len; V, F, S, C, W = [], [], [], [], []
        def add(P, Fs, Ss, Cs, w): n = sum(len(v) for v in V); V.append(P); F.extend([tuple(int(i)+n for i in q) for q in Fs]); S.extend(Ss); C.append(np.asarray(Cs, float)); W.append(w); SH.append(np.zeros_like(P))
        for p in parts:
            P = p.P(); w = np.zeros((len(P), len(BONES))); K = A(p.K)
            for kd in set(p.K): i = K == kd; w[i] = weights(b, P[i], kd)
            if p.kind == "foam": w[:] = 0; w[:, BI["chest"]] = 1
            if p.kind == "torso": w = eased(p, P, w)
            if hasattr(p,"fit"): p.fit(b,P,w)
            if getattr(p,"rider",False):
                a=(sst(.945,1.055,P[:,2])*(1-sst(1.24,1.34,P[:,2]))*(1-sst(.175,.21,abs(P[:,0]))))
                w*=1-a[:,None]; w[:,BI["chest"]]+=a
            s.inn += [nf(F)+j for j in p.inn]; s.txt += [nf(F)+j for j in getattr(p, "txt", [])]; add(P, p.F, p.S, A(p.C), w)
        put = lambda P: P*b.hs+b.eye
        P, Fs, T, f, e = HD.build(b.k); Fs = bare(P, Fs, hair); add(put(P), Fs, [SI["skin"]]*len(Fs), T, weights(b, put(P), "head")); SH[-1] = PO.shout(P)*b.hs; P, Fs, D = PO.dark(b.k); add(put(P), Fs, [SI["pupil"]]*len(Fs), np.full((len(P), 3), 1.), weights(b, put(P)*0+put(P[:1]), "head")); SH[-1] = D*b.hs
        P, Fs, Sl = HD.eyeballs(b.k, e); z = P[:, 2]; T = np.ones((len(P), 3))*(1-.42*sst(.0010, .0052, z))[:, None]*(1-.25*sst(.008, .013, np.abs(np.abs(P[:, 0])-e[0])))[:, None]; add(put(P), Fs, [[SI["pupil"], SI["iris"], SI["white"]][i] for i in Sl], T, weights(b, put(P), "head"))
        P, Fs = HD.brows(b.k, f, 0, brow*dict(man=1., woman=.72, child=.62)[b.who]); add(put(P), Fs, [SI["hair"]]*len(Fs), np.full((len(P), 3), 1.12), weights(b, put(P), "head")); SH[-1] = np.tile(A([0, 0, .0035])*b.hs, (len(P), 1))
        P, Fs, T = HD.ears(b.k)
        if hair not in ("bob", "long", "mop"): add(put(P), Fs, [SI["skin"]]*len(Fs), T, weights(b, put(P), "head"))
        if hair:
            h = build_hair(hair, b.k); h = PO.under_hat(h, b.k) if hat else h; s.inn += [nf(F)+j for j in h.inn]; P = put(h.P()); w = weights(b, P, "head"); K = A(h.K) == "tail"; add(P, h.F, h.S, A(h.C), w)
        if hat: h = PO.hat(b.k); P = put(h.P()); add(P, h.F, h.S, A(h.C), weights(b, P, "head"))
        s.shout = np.concatenate(SH); s.P, s.F, s.S, s.C, s.W = np.concatenate(V), F, A(S), np.clip(np.concatenate(C), 0, 1.15), np.concatenate(W)
        s.heavy, s.old = b.heavy(s.P), b.old(s.P)
    def tris(s): return sum(len(q)-2 for q in s.F)
build_hair = build
def man_outfit(b, o):
    h = hands(b, b.hand)
    if o == "rider":
        from rider import outfit
        return outfit(b, h)
    if o == "jacket": return [jacket(b), innertop(b), trousers(b, name="jeans", G=dict(JEANS, T=trT(b, .006), waist=.952, up=5, under=(.90, .010, True))), h, shoes(b)]
    if o == "suit": return [suit(b), shirt(b), trousers(b, name="chinos", G=dict(CHINO, T=trT(b, .006), waist=.95, up=5, under=(.84, .014, False))), h, shoes(b, dict(toe=.055, high=.084, sole=.020, wide=.95, laces=False), .290)]
    if o == "hoodie": return [hoodie(b), trousers(b, name="chinos", G=dict(CHINO, T=trT(b, .006), waist=.95, up=5, under=(.895, .016, False))), h, shoes(b)]
    if o in ("work", "police"): return [workjacket(b, o == "police"), trousers(b, name="worktrousers", G=dict(JEANS, rl=[.102, .092, .078, .076, .068], T=trT(b, .008), waist=.95, up=5, under=(.885, .018, False))), h, shoes(b, dict(toe=.062, high=.092, sole=.028, wide=1.06, laces=o == "work"), .295)]
def hangs(b, d, straight=.6, hem=.8, flare=0., front=0.):
    """A top's torso rows from the body's: `d` of ease, hanging from the widest part above by `straight`."""
    H = b.SH[2]/1.404; zs = A([hem-.10, hem-.04, .70, .78, .86, .92, 1.0, 1.06, 1.12, 1.18, 1.24, 1.30, 1.36, 1.42, 1.47, 1.52, 1.62]); zs = np.unique(zs[zs >= hem-.101]); v = table(b.T, zs*H); out = []; best = np.zeros(3)
    for z, r_ in sorted(zip(zs, v), key=lambda t: -t[0]):
        b_ = r_[2:5]; best = np.maximum(best, b_) if z < 1.37 else b_; g = b_*(1-straight)+best*straight if z < 1.37 else b_; k = flare*max(0, 1.0-z)/.3; e = d if z < 1.44 else d*.62; out.append((z*H, 0, r_[1], g[0]+e+k, g[1]+e+k*.8+front*(z < 1.37), g[2]+e+k*.8))
    return out[::-1]
def tight(b, d, H=1): return [r_+d for r_ in b.rl]
def woman():
    T = [(.70, 0, .010, .146, .090, .114), (.83, 0, .006, .168, .094, .124), (.92, 0, .004, .175, .098, .128), (1.00, 0, .004, .159, .098, .110), (1.09, 0, .002, .131, .090, .085), (1.15, 0, .002, .126, .090, .081), (1.20, 0, .003, .131, .096, .084), (1.27, 0, .006, .143, .119, .092), (1.34, 0, .012, .146, .106, .101), (1.42, 0, .018, .124, .080, .095), (1.47, 0, .020, .084, .058, .072), (1.52, 0, .016, .055, .050, .053), (1.60, 0, .008, .050, .047, .051)]
    b = Body(who="woman", female=1., hand=.93, hemfollow=.45, T=T, SH=(.150, .014, 1.404), la=.272, lf=.243, arm=np.radians(31), ra=[.043, .040, .037, .035, .026], rl=[.086, .073, .055, .052, .034], HIP=(.088, .002, .925), KN=(.092, -.010, .495), AN=(.092, .016, .088), hs=.985, eye=(0, -.022, 1.655), size=1.67/1.80); b.k = HD.WOMAN; return b
def child():
    T = [(.66, 0, .010, .132, .088, .100), (.80, 0, .006, .143, .092, .108), (.88, 0, .004, .146, .098, .108), (.96, 0, .002, .141, .104, .096), (1.05, 0, .000, .137, .108, .088), (1.14, 0, .002, .138, .106, .090), (1.24, 0, .008, .141, .102, .098), (1.30, 0, .012, .138, .094, .102), (1.36, 0, .016, .116, .078, .092), (1.41, 0, .018, .080, .060, .070), (1.455, 0, .014, .056, .052, .052), (1.55, 0, .008, .052, .049, .050)]
    b = Body(who="child", female=.3, hand=1.0, hemfollow=.45, T=T, SH=(.138, .012, 1.345), la=.262, lf=.232, arm=np.radians(31), ra=[.047, .044, .042, .040, .031], rl=[.080, .070, .057, .054, .039], HIP=(.078, .002, .872), KN=(.086, -.010, .470), AN=(.086, .014, .088), hs=1.30, eye=(0, -.034, 1.600), size=1.25/1.80); b.k = HD.CHILD; return b
def closed(b, name, d, hem, G=None, straight=.6, flare=0., ra=None, slot=SI["top"], cuff=True, front=0.):
    H = b.SH[2]/1.404; g = dict(T=hangs(b, d, straight, hem, flare, front), ra=ra or [b.ra[0]+d*.55, b.ra[1]+d*.85, b.ra[2]+d*.95, b.ra[3]+d*1.0, b.ra[4]+d*.72], hem=hem, neck=(.062, .060, .054, 1.456, 1.510), rows=12, trap=.040, necky=.000); g.update(G or {}); g["neck"] = (g["neck"][0], g["neck"][1]+.006, g["neck"][2]-.004, *g["neck"][3:]); m = top(b, name=name, G=g, slot=slot); sleevefolds(b, m, .0088, 31); return m
def sweater(b):
    m = closed(b, "sweater", .015, .915, straight=.45); rib(b, m, 1.); edge_in(m, .005, .03, SI["top"]); collar(m, [(-.002, .014), (-.004, .030), (-.009, .033), (-.014, .024), (-.014, -.01)], SI["top"], tone=[.9, .95, .9, .7, .5]); return m
def coat(b):
    m = closed(b, "coat", .026, .60, dict(rows=17, open=[(.5, .50), (.9, .36), (1.1, .30), (1.3, .34), (1.40, .46), (1.5, .72)], neck=(.066, .063, .056, 1.452, 1.512)), straight=.35, flare=.016); edge_in(m, .006, .05, SI["top"])
    sp = lambda a, i: (1+.3*sst(1.4, .5, a)*(i > 1), np.where(np.arange(len(a)) >= 0, 1+1.0*sst(1.7, .6, a)*(i > 4), 1)); collar(m, [(-.002, .016), (-.003, .030), (.002, .036), (.009, .031), (.017, .008), (.027, -.022), (.022, -.025), (.008, -.005)], SI["top"], spread=sp, tone=[.8, .9, 1, 1, 1, .95, .7, .5]); lining(b, m, SI["top"]); return m
def woman_outfit(b, o):
    h = hands(b, b.hand, .93); slim = dict(rl=[.099, .082, .063, .059, .048], waist=.952, up=5, long=.012, T=trT(b, .005), under=(.62, .010, True)); b.hemfollow = .88 if o == "coat" else .45
    if o == "coat": return [coat(b), innertop(b, .0145), trousers(b, name="slim", G=slim), h, shoes(b, dict(toe=.05, high=.092, sole=.020, wide=.90, laces=False), .262)]
    if o == "skirt": return [sweater(b), skirt(b, dict(T=[(z, cx, cy, max(rx+.007, .180 if z < .93 else 0)+max(0, .9-z)*.05, rf+.008+max(0, .9-z)*.10, rb+.008+max(0, .9-z)*.04) for z, cx, cy, rx, rf, rb in b.T if z > .69 and z < 1.2]+[(.45, 0, .006, .205, .145, .140)], hem=.505)), stockings(b, tight(b, .002), .26, slot=SI["trousers"]), h, shoes(b, dict(toe=.05, high=.088, sole=.018, wide=.88, laces=False), .260)]
    if o in ("work", "police"):
        m = closed(b, "workjacket", .024, .885, dict(neck=(.066, .062, .056, 1.456, 1.512)), straight=.8); edge_in(m, .005, .045, SI["top"]); zipline(m, .892, 1.45, 1.); (bands(m, b, (1.135,), False), badge(m, b)) if o == "police" else bands(m, b); collar(m, [(.000, .020), (-.001, .040), (-.005, .046), (-.011, .040), (-.013, .0)], SI["top"], tone=[1, 1, .95, .7, .5])
        return [m, trousers(b, name="worktrousers", G=dict(rl=[.097, .086, .072, .070, .062], waist=.95, up=5, long=.028, T=trT(b, .008), under=(.885, .016, False))), h, shoes(b, dict(toe=.06, high=.092, sole=.026, wide=.98, laces=o == "work"), .272)]
def child_outfit(b, o):
    h = hands(b, b.hand); H = b.SH[2]/1.404; tr = dict(rl=[.089, .080, .068, .065, .054], waist=.95, up=5, long=.024, T=ease(b.T, .006, .6, 1.15), under=(.875 if o == "jacket" else .895, .016, False)); sh = shoes(b, dict(toe=.06, high=.090, sole=.028, wide=1.0), .288)
    if o == "hoodie": m = closed(b, "hoodie", .024, .895, dict(neck=(.064, .060, .056, 1.448, 1.512)), straight=.9); rib(b, m, 1.); edge_in(m, .005, .04, SI["top"]); collar(m, [(-.004, .006), (-.012, .004), (-.016, -.02)], SI["top"], tone=[.95, .7, .5]); hood(b, m, .88); pocket(b, m); return [m, trousers(b, name="joggers", G=tr), h, sh]
    if o == "jacket": m = closed(b, "jacket", .028, .875, dict(neck=(.066, .062, .058, 1.452, 1.512)), straight=1.); edge_in(m, .005, .04, SI["top"]); zipline(m, .885*H, 1.44*H, 1.); collar(m, [(.000, .016), (-.002, .032), (-.007, .036), (-.013, .028), (-.015, .0)], SI["top"], tone=[1, 1, .95, .7, .5]); hood(b, m, .88); return [m, trousers(b, name="joggers", G=tr), h, sh]
BODIES = dict(man=man, woman=woman, child=child); OUTFIT = dict(man=man_outfit, woman=woman_outfit, child=child_outfit)
