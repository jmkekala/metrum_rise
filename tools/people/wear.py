# SPDX-License-Identifier: GPL-3.0-or-later
"""Clothes, hands, shoes and hair as clean loops drawn onto smooth shapes."""
from body import *
rng = np.random.RandomState
SLOTS = ["skin", "top", "layer", "trousers", "shoes", "sole", "hair", "white", "iris", "pupil", "band", "trim"]
SI = {s: i for i, s in enumerate(SLOTS)}
class Part:
    """verts, faces with a slot each, a tint per vert, a weight kind per vert."""
    def __init__(s, name, kind): s.name, s.kind = name, kind; s.V, s.F, s.S, s.C, s.K = [], [], [], [], []; s.UV = {}; s.charts = []; s.inn = []
    def v(s, P, tint=1., kind=None):
        i = len(s.V); P = np.atleast_2d(P); n = len(P); t = np.asarray(tint, float); t = t[:, None] if t.ndim == 1 and len(t) == n and n != 3 else t
        s.V += [A(p, float) for p in P]; s.C += [A(c) for c in np.broadcast_to(t, (n, 3))]; s.K += [kind or s.kind]*n; return list(range(i, i+n))
    def f(s, q, slot): 
        q = [a for i, a in enumerate(q) if a != q[i-1]]
        if len(q) > 2: s.F.append(tuple(q)); s.S.append(slot)
    def strip(s, a, b, slot, closed=True, chart=None, row=0):
        n = len(a)
        for i in range(n if closed else n-1):
            s.f((a[i], a[(i+1) % n], b[(i+1) % n], b[i]), slot)
            if chart is not None: s.uv(chart, {a[i]: (i, row), a[(i+1) % n]: (i+1, row), b[(i+1) % n]: (i+1, row+1), b[i]: (i, row+1)})
    def uv(s, chart, at):
        """The last face's place on its chart, by vertex."""
        s.UV[len(s.F)-1] = (chart, at)
    def P(s): return A(s.V)
    def put(s, P): s.V = [p for p in P]
    def orient(s, f, first=None):
        """Turn faces outward by the shape's slope, for those of the first `first`; the rest follow their neighbours."""
        P = s.P(); n = len(s.F); first = n if first is None else first; done = np.zeros(n, bool)
        c = A([P[list(q)].mean(0) for q in s.F]); g = grad(f, c)
        for i, q in enumerate(s.F):
            if i >= first: break
            nn = np.cross(P[q[1]]-P[q[0]], P[q[2]]-P[q[0]])+(np.cross(P[q[2]]-P[q[0]], P[q[3]]-P[q[0]]) if len(q) > 3 else 0)
            if nn@g[i] < 0: s.F[i] = q[::-1]
            done[i] = True
        s.follow(done)
    def follow(s, done):
        E = {}
        for i, q in enumerate(s.F):
            for a, b in zip(q, q[1:]+q[:1]): E.setdefault((min(a, b), max(a, b)), []).append(i)
        todo = [i for i in range(len(s.F)) if done[i]]
        while todo:
            i = todo.pop(); q = s.F[i]
            for a, b in zip(q, q[1:]+q[:1]):
                for j in E[(min(a, b), max(a, b))]:
                    if not done[j]:
                        r = s.F[j]; same = any((x, y) == (a, b) for x, y in zip(r, r[1:]+r[:1]))
                        if same: s.F[j] = r[::-1]
                        done[j] = True; todo.append(j)
    def normals(s):
        P = s.P(); N = np.zeros_like(P)
        for q in s.F:
            n = np.cross(P[q[2]]-P[q[0]], P[q[-1] if len(q) > 3 else q[2]]-P[q[1]]) if len(q) > 3 else np.cross(P[q[1]]-P[q[0]], P[q[2]]-P[q[0]])
            for a in q: N[a] += n
        return N/np.maximum(np.linalg.norm(N, axis=1), 1e-12)[:, None]
    def hem(s, loop, inner, slot, thick=.004, deep=.03, closed=True, tone=.62):
        """The cloth's edge: a thickness and a stretch turned inside. `inner` is the loop just inside the edge."""
        N = s.normals()[loop]; P = s.P(); d = P[inner]-P[loop]; d /= np.maximum(np.linalg.norm(d, axis=1), 1e-9)[:, None]
        a = s.v(P[loop]-N*thick, .8, None); b = s.v(P[loop]-N*thick*1.6+d*deep, tone*.6); 
        for i, l in enumerate(loop): s.K[a[i]] = s.K[b[i]] = s.K[l]
        s.strip(loop, a, slot, closed); s.strip(a, b, slot, closed)
        if not hasattr(s, "returns"): s.returns = {}
        s.returns[loop[0]] = b
def rings_between(a, b, n): return [a+(b-a)*(i+1)/(n+1) for i in range(n)]
def limbrings(part, start, line, stops, radii, slot, chart=None):
    """Rings from a boundary loop down a two-part limb; `stops` metres along it, `radii` one each."""
    P = part.P(); A0, B0, C0 = line; L = np.linalg.norm(B0-A0); u, w = unit(B0-A0), unit(C0-B0); f0 = A([0, -1., 0])
    def frame(t):
        k = sst(L-.05, L+.05, A([t]))[0]; d = unit(u*(1-k)+w*k); c = A0+u*t if t < L else B0+w*(t-L); x = unit(f0-d*(f0@d)); return c, x, np.cross(d, x)
    c, x, y = frame(max(stops[0]*.2, 0)); q = P[start]-c; a = np.unwrap(np.arctan2(q@y, q@x)); n = len(start)
    if a[-1] < a[0]: sg = -1
    else: sg = 1
    ev = a.mean()+sg*2*np.pi*(np.arange(n)-(n-1)/2)/n; out = [start]
    for i, (t, r) in enumerate(zip(stops, radii)):
        k = min(1, (i+1)/3); th = a*(1-k)+ev*k; c, x, y = frame(t); ring = part.v(c+r*(np.cos(th)[:, None]*x+np.sin(th)[:, None]*y)); part.strip(out[-1], ring, slot, True, chart, i); out.append(ring)
    return out
def value(p, seed=0):
    """Smooth noise about 0 in -1..1, features about 1 unit."""
    r = rng(seed).rand(16, 16, 16)*2-1; i = np.floor(p).astype(int); t = p-i; t = t*t*(3-2*t); o = 0
    for a in (0, 1):
        for b in (0, 1):
            for c in (0, 1): o = o+r[(i[:, 0]+a) % 16, (i[:, 1]+b) % 16, (i[:, 2]+c) % 16]*(t[:, 0] if a else 1-t[:, 0])*(t[:, 1] if b else 1-t[:, 1])*(t[:, 2] if c else 1-t[:, 2])
    return o
def ridge(ph): return (np.cos(ph)*.5+.5)**1.6-.38
# ---------------------------------------------------------------- tops
def top(b, G, name="top", N=32, slot=SI["top"]):
    """G: T the garment's own torso rows, ra sleeve radii, hem, zip/open gap, sleeve (share of the arm), collar, k rows of the armhole ..."""
    T, ra = G["T"], G["ra"]; m = Part(name, "torso"); H = b.SH[2]/1.428; op = G.get("open"); half = G.get("w", 3)
    def f(p):
        q = mir(p); t = cap(q, A([.045, .020, 1.462])*H, b.SH+A([-.010, .002, .006])*H, G.get("trap", .046)*H, (ra[0]-.004)); return smin(smin(column(p, T, G.get("e", 2.3)), t, .05), b.arms(q, ra, .012), G.get("k", .06))
    if op: th = lambda z: np.interp(z/H, *zip(*op)); cols = N+1
    else: cols = N
    base = 2*np.pi*np.arange(cols)/N
    if G.get("dense"): base = base-.16*np.sin(2*base)                                       # more columns at the sides' sleeves than needed: even them
    ZA, ZT = G.get("pit", 1.315)*H, 1.425*H; hem = G["hem"]*H; nlow = G.get("rows", 13); k = 5
    low = [hem+(ZA-hem)*(i/nlow) for i in range(nlow)]; mid = [ZA+(ZT-ZA)*i/k for i in range(k+1)]
    def angles(z):
        if not op: return base
        g = th(z); t = base/(2*np.pi); return g+(2*np.pi-2*g)*t
    grid = []
    for z in low+mid:
        a = angles(z); v = table(T, np.full(len(a), z)); s, c = np.sin(a), np.cos(a); y = v[:, 1]-np.where(c > 0, c*v[:, 3], c*v[:, 4]); p = np.stack([v[:, 0]+v[:, 2]*s, y, np.full(len(a), z)], 1)
        if G.get("drop"): p[:, 2] += (G["drop"]*(.5-.5*c)*H)*max(0, 1-(z-hem)/(.25*H))
        grid.append(m.v(p))
    # over the shoulders to the neck
    nx, nf, nb, zf, zb = G.get("neck", (.070, .060, .058, 1.462, 1.512)); my = 5; cy = G.get("necky", .012)
    aT = angles(ZT); aE = angles(1.50*H); S0 = m.P()[grid[-1]]; s = np.abs(np.sin(aT)); S1 = S0.copy(); S1[:, 0] = np.sin(aT)*b.SH[0]*1.08*np.maximum(np.abs(np.sin(aT)), .55)**.4; S1[:, 2] += .052*H*s**2.5; S1[:, 1] = S0[:, 1]*(1-.25*s)
    m.V[grid[-1][0]:grid[-1][-1]+1] = [q for q in S1]; c = np.cos(aE); E = np.stack([np.sin(aE)*nx, cy-np.where(c > 0, c*nf, c*nb), (zf+(zb-zf)*(.5-.5*c)**.8)*H], 1)
    for i in range(1, my+1): t = i/my; grid.append(m.v(S1+(E-S1)*t))
    # sheets, with the sleeves' holes left out
    r0 = nlow; q = N//4; hc = range(q-half, q+half); hole = {(r, c) for r in range(r0, r0+k) for c in hc}|{(r, N-1-c) for r in range(r0, r0+k) for c in hc}
    for r in range(len(grid)-1):
        for c in range(cols-1 if op else cols):
            if (r, c) not in hole: d = (c+1) % cols; m.f((grid[r][c], grid[r][d], grid[r+1][d], grid[r+1][c]), slot); m.uv(0, {grid[r][c]: (c, r), grid[r][d]: (c+1, r), grid[r+1][d]: (c+1, r+1), grid[r+1][c]: (c, r+1)})
    P = project(f, m.P(), 10); m.put(P)
    a, e = q-half, q+half; loop = [grid[r0][c] for c in range(a, e)]+[grid[r][e] for r in range(r0, r0+k)]+[grid[r0+k][c] for c in range(e, a, -1)]+[grid[r][a] for r in range(r0+k, r0, -1)]
    mc = lambda i: N-i if op else (N-i) % N
    loopR = [grid[r0][mc(c)] for c in range(a, e)]+[grid[r][mc(e)] for r in range(r0, r0+k)]+[grid[r0+k][mc(c)] for c in range(e, a, -1)]+[grid[r][mc(a)] for r in range(r0+k, r0, -1)]
    L = b.la; full = b.la+b.lf; end = full*G.get("sleeve", 1.0); el = [L-.082, L-.060, L-.038, L-.018, L+.002, L+.022, L+.044]; st = [.050, .072, .095, .120, .148, .178]+[t for t in el if t < end-.02]
    if end > L+.08: n = 9; st += list(np.linspace(el[-1], end, n+1)[1:])
    else: st = [t for t in st if t < end-.015]+[end]
    rad = np.interp(st, [0, L/2, L, L+.07, full], ra)*1.05; mirr = A([-1, 1, 1]); n0 = len(m.V)
    sl = limbrings(m, loop, b.armline(), st, rad, slot, 1); sr = limbrings(m, loopR, [x*mirr for x in b.armline()], st, rad, slot, 2)
    P = m.P(); fix = np.zeros(len(P)); fix[grid[0]] = 1; fix[grid[-1]] = 1; fix[sl[-1]] = 1; fix[sr[-1]] = 1
    for r in range(len(sl)-1):
        for i in sl[r]+sr[r]: fix[i] = max(fix[i], .55 if r > 4 else 0)
    if op:
        for g in grid: fix[g[0]] = fix[g[-1]] = 1
    P = project(f, P, 8); P = relax(f, P, m.F, fix, 14, .5)
    # hem and cuffs stay in their planes
    for r in sl[1:]+sr[1:]:
        for i in r: m.K[i] = "sleeve"
    m.put(P); m.orient(f); m.grid, m.sl, m.sr, m.shape, m.op, m.st = grid, sl, sr, f, op, st; m.cols = cols
    return m
SIM = None                                                                      # Blender's cloth gave silky, tangled folds: modelled ones are used
def simmed(b, m, name):
    """Folds from sim.py (Blender's cloth): the garment's vertices before its hems, and the fine cloth for the normal map."""
    import os
    who = getattr(b, "who", "man"); p = os.path.join(os.path.dirname(os.path.abspath(__file__)), SIM, "%s_%s.npz" % (who, name)); GARMENTS[(who, name)] = (m.P(), list(m.F), m, b)
    if not os.path.exists(p): print("NO FOLDS", who, name); return False
    d = np.load(p)
    if len(d["P0"]) != len(m.V) or np.abs(d["P0"]-m.P()).max() > .02: print("OLD FOLDS", p); return False
    m.put(m.P()+d["D"]); m.fine = d["V"], d["I"], d["N"]; return True
GARMENTS = {}
def sleevefolds(b, m, amp=.006, seed=1, stack=.5, soft=1.):
    """Cloth gathers at the inside of the elbow, over the cuff and under the arm; the body hangs in long soft folds."""
    P = m.P(); N = m.normals(); q = mir(P); t, o = b.along(q, b.armline()); r = np.linalg.norm(o, axis=1)+1e-6; a = b.armness(q); side = np.where(P[:, 0] > 0, 0, 3.7); L, E = b.la, b.la+b.lf
    if SIM is not None and simmed(b, m, m.name): return m
    front = -o[:, 1]/r; inside = np.clip(front*.75-(o[:, 0]/r)*.35, -1, 1); nz = value(np.stack([q[:, 0]*22+side, q[:, 1]*22, q[:, 2]*22], 1), seed); n2 = value(np.stack([q[:, 0]*9+side, q[:, 1]*9, q[:, 2]*7], 1), seed+5)
    d = a*amp*(1.25*np.exp(-((t-L)/.050)**2)*sst(-.25, .8, inside)*ridge((t-L)/.030*2*np.pi*.80+nz*1.4+front*1.0)
             + .9*np.exp(-((t-L+.02)/.09)**2)*sst(.2, -.8, inside)*ridge((t-L)/.055*2*np.pi*.7+nz*1.8+side)*.55
             + stack*1.1*np.exp(-((t-E+.045)/.045)**2)*ridge((t-E)/.036*2*np.pi+nz*1.6+front*1.4+side)
             + .55*np.exp(-((t-.10)/.09)**2)*ridge((t*.6+o[:, 1]*.9)/.050*2*np.pi*.7+nz*1.4)*sst(.4, -.6, o[:, 0]/r))
    d += a*amp*.30*n2
    x, y, z = q.T; H = b.SH[2]/1.428; zz = z/H; tor = 1-a
    d += tor*amp*soft*(.95*np.exp(-((zz-1.27)/.10)**2)*sst(.07, .15, x)*ridge((zz*.75-x*.95+np.where(y > 0, .3, 0))/.055*2*np.pi*.62+nz*1.1+side)
             + .75*np.exp(-((zz-1.05)/.12)**2)*ridge((zz+.35*x*np.where(P[:, 0] > 0, 1, -1)+.25*y)/.075*2*np.pi*.7+n2*3+nz*.8)*sst(.03, .13, x+np.where(y > 0, .04, 0))
             + .9*n2*np.exp(-((zz-1.12)/.22)**2))
    m.put(P+N*d[:, None]); shade(m, d, amp); return m
def edge_in(m, thick, deep, slot):
    """Hem, cuffs and the open front turned in."""
    g = m.grid; closed = not m.op
    m.hem(g[0], g[1], slot, thick, deep, closed)
    for s in (m.sl, m.sr): m.hem(s[-1], s[-2], slot, thick, deep)
    if m.op: m.hem([r[0] for r in g], [r[1] for r in g], slot, thick, .035, False); m.hem([r[-1] for r in g], [r[-2] for r in g], slot, thick, .035, False)
def collar(m, prof, slot, cy=.012, tone=1., spread=None, lean=.0):
    """From the neck ring: (outward, up) steps, one ring each; `spread(c)` scales the outward and drop by the column's angle."""
    loop = m.grid[-1]; P = m.P()[loop]; o = P-A([0, cy, 0]); o[:, 2] = 0; o /= np.linalg.norm(o, axis=1)[:, None]; ang = np.arctan2(o[:, 0], -o[:, 1]); prev = loop; out = []; n0 = len(m.F)
    for i, (x, z) in enumerate(prof):
        k = spread(np.abs(ang), i) if spread else (1., 1.); q = P+o*(np.ones(len(P))*x*k[0])[:, None]+np.outer(z*k[1] if np.ndim(k[1]) else np.full(len(P), z*k[1]), (0, 0, 1.))
        r = m.v(q, tone if np.ndim(tone) == 0 else tone[i]); m.strip(prev, r, slot, not m.op); prev = r; out.append(r)
    m.collar = list(range(n0, len(m.F))); return out
# ---------------------------------------------------------------- trousers, skirt
def shade(m, d, amp, k=.17):
    """Folds are shaded a little in their own colour, so they read without a normal map."""
    m.C = [np.asarray(c, float)*(1+np.clip(x/max(amp, 1e-6), -1.1, .7)*k) for c, x in zip(m.C, d)]
def apart(P, A_, B_):
    for g, rs in ((1, A_), (-1, B_)):
        for j, i in enumerate(rs[1:]): P[i, 0] = g*np.maximum(g*P[i, 0], .002+.0015*min(j, 5))
def trousers(b, G, name="trousers", N=24):
    m = Part(name, "legs"); T, rl = G["T"], G["rl"]; H = b.SH[2]/1.428; sl = SI["trousers"]; zc = b.HIP[2]-.095*H
    def f(p): q = mir(p); return smin(column(p, T, 2.3), b.legs(q, rl, .014), .06)
    zs = np.linspace(G.get("waist", 1.03)*H, zc+.004, G.get("up", 8)); th = 2*np.pi*np.arange(N)/N; grid = []
    for z in zs: v = table(T, np.full(N, z)); c = np.cos(th); grid.append(m.v(np.stack([v[:, 2]*np.sin(th), v[:, 1]-np.where(c > 0, c*v[:, 3], c*v[:, 4]), np.full(N, z)], 1)))
    for r in range(len(grid)-1): m.strip(grid[r], grid[r+1], sl, True, 0, r)
    nb = 4; P = m.P(); a, e = P[grid[-1][0]], P[grid[-1][N//2]]; br = m.v([a+(e-a)*(i+1)/(nb+1)-A([0, 0, .012]) for i in range(nb)])
    loop = [grid[-1][c] for c in range(N//2+1)]+br[::-1]; loopR = [grid[-1][(N-c) % N] for c in range(N//2+1)]+br[::-1]
    A0, K0, C0 = b.HIP, b.KN, b.AN; L = np.linalg.norm(K0-A0); full = L+np.linalg.norm(C0-K0)+G.get("long", .03)*H
    st = [.130*H, .160*H, .195*H, .235*H, .275*H, .315*H]+[L+d for d in (-.080, -.052, -.026, .0, .026, .052, .080)]+list(np.linspace(L+.115*H, full, 11)); rad = np.interp(st, [0, L/2, L, L*1.3, full], rl)*1.03; mirr = A([-1, 1, 1])
    if G.get("shorts"):
        st = [.13,.16,.20,.245,.29,.327,.352,.357,.367]
        rad = [.096,.095,.092,.09,.089,.089,.09,.091,.091]
    A_, B_ = limbrings(m, loop, [A0, K0, C0], st, rad, sl, 1), limbrings(m, loopR, [A0*mirr, K0*mirr, C0*mirr], st, rad, sl, 2)
    P = project(f, m.P(), 8); fix = np.zeros(len(P)); fix[grid[0]] = 1; fix[A_[-1]] = 1; fix[B_[-1]] = 1
    for r in range(1, len(A_)-1):
        for i in A_[r]+B_[r]: fix[i] = .5 if r > 2 else 0
    P = relax(f, P, m.F, fix, 12, .5); apart(P, A_, B_); m.put(P); m.orient(f, N); m.grid, m.sl, m.sr, m.shape, m.op = grid, A_, B_, f, None
    if SIM is not None and simmed(b, m, name): N_ = m.normals(); G = dict(G, amp=0.)
    P = m.P(); N_ = m.normals(); q = mir(P); t, o = b.along(q, [A0, K0, C0]); r = np.linalg.norm(o, axis=1)+1e-6; fr = -o[:, 1]/r; ins = -o[:, 0]/r; side = np.where(P[:, 0] > 0, 0, 5.3); amp = G.get("amp", .006); lg = 1-sst(.86*H, .95*H, P[:, 2])
    nz = value(np.stack([q[:, 0]*18+side, q[:, 1]*18, q[:, 2]*16], 1), 3); n2 = value(np.stack([q[:, 0]*8+side, q[:, 1]*8, q[:, 2]*4], 1), 9); st_ = G.get("stack", 1.)
    d = amp*lg*(.95*np.exp(-((t-L-.01)/.055)**2)*sst(.2, -.8, fr)*ridge((t-L)/.034*2*np.pi*.8+nz*1.5) + .45*np.exp(-((t-L-.05)/.05)**2)*sst(.1, .9, fr)*ridge((t-L)/.045*2*np.pi*.8+nz*1.6)
             + 1.35*st_*np.exp(-((t-full+.055)/.060)**2)*ridge((t-full)/.044*2*np.pi+nz*1.5+fr*1.0+side) + .40*st_*np.exp(-((t-full+.16)/.06)**2)*ridge((t-full)/.055*2*np.pi+nz*2) + .8*n2)
    d += amp*.95*np.exp(-((q[:, 2]/H-.855)/.05)**2)*ridge((q[:, 2]/H-.95*q[:, 0])/.045*2*np.pi*.66+nz*.9)*sst(.02, -.05, q[:, 1])*sst(.012, .05, q[:, 0])
    d += amp*.8*np.exp(-((q[:, 2]/H-.845)/.05)**2)*ridge((q[:, 2]/H+.8*q[:, 0])/.05*2*np.pi*.66+nz*.9)*sst(.0, .06, q[:, 1])*sst(.012, .05, q[:, 0])
    P = P+N_*d[:, None]
    apart(P, A_, B_); shade(m, d, amp)
    if "under" in G:                                                                     # what a top covers is drawn in, so it can never come through
        lo, dp, op = G["under"]; w = sst(lo-.015, lo+.035, P[:, 2]/H)
        if op: w = w*sst(.045, .11, np.abs(P[:, 0])+np.maximum(P[:, 1]+.02, 0))
        P = P-N_*(dp*w)[:, None]
    # the hem sits on the shoe: longer behind
    if G.get("shorts"):
        for s in (A_, B_):
            for j, r in enumerate(s[-4:]):
                P[r,2] = A0[2]-st[j-4]+.004*np.sin(32*P[r,0]+17*P[r,1])
                for i in r: m.C[i] *= [1,.52,1,.86][j]
    else:
        for s in (A_, B_): i = s[-1]; P[i, 2] += -.010*H*np.clip((P[i, 1]-b.AN[1])/.06, -1, 1)
    m.put(P)
    for s in (A_, B_): m.hem(s[-1], s[-2], sl, .004, .04)
    return m
def skirt(b, G, N=32):
    m = Part("skirt", "skirt"); H = b.SH[2]/1.428; T = G["T"]; sl = SI["trousers"]; f = lambda p: column(p, T, 2.05); th = 2*np.pi*np.arange(N)/N; grid = []; zs = np.linspace(G.get("waist", 1.05), G["hem"], 13)*H
    for z in zs:
        v = table(T, np.full(N, z)); c = np.cos(th); fl = sst(.98, G["hem"], z/H)*G.get("flare", .010)*(np.cos(th*7+.6)*.7+np.cos(th*4+2.)*.6); k = 1+fl/.2
        grid.append(m.v(np.stack([v[:, 2]*np.sin(th)*k, v[:, 1]-np.where(c > 0, c*v[:, 3], c*v[:, 4])*k, np.full(N, z)], 1)))
    for r in range(len(grid)-1): m.strip(grid[r], grid[r+1], sl, True, 0, r)
    m.orient(f); m.shape = f; m.sl = m.sr = []; m.op = None; m.grid = grid
    if SIM is not None: simmed(b, m, "skirt")
    m.hem(grid[-1], grid[-2], sl, .004, .05); m.grid = grid; return m
def stockings(b, rl, up, N=14, slot=SI["trousers"]):
    """Lower legs seen under a skirt."""
    m = Part("legs", "legs"); H = b.SH[2]/1.428; L = np.linalg.norm(b.KN-b.HIP); full = L+np.linalg.norm(b.AN-b.KN)+.02
    f = lambda p: smin(b.legs(mir(p), rl, .04), ell(mir(p), b.AN+A([.004, .012, .255*H]), (.040*H, .038*H, .085*H)), .035)
    for g in (1, -1):
        M = A([g, 1, 1]); line = [x*M for x in (b.HIP, b.KN, b.AN)]; u = unit(line[1]-line[0]); c = line[0]+u*up; a = 2*np.pi*np.arange(N)/N; r0 = m.v(c+.08*np.stack([np.cos(a), np.sin(a), 0*a], 1)); st = [L-.10, L-.05, L-.02, L+.02, L+.06, L+.10, L+.15, L+.20, L+.25, L+.31, full]; limbrings(m, r0, line, st, np.interp(st, [0, L/2, L, L*1.3, full], rl), slot)
    P = project(f, m.P(), 12); m.put(P); m.orient(f); return m
# ---------------------------------------------------------------- hands
def hands(b, size=1., slim=1.):
    """Palm of 20 round, four fingers and a thumb of 8 round, loosely curled."""
    m = Part("hands", "hand"); sk = SI["skin"]
    for g in (1, -1):
        w = b.WR*A([g, 1, 1]); d = b.d2*A([g, 1, 1]); out = A([g*1., 0, 0]); out = unit(out-d*(out@d)); fwd = np.cross(d, out)*(-g); fwd = fwd if fwd[1] < 0 else -fwd
        # palm turned towards the thigh: its back faces out; fingers side by side front to back (index in front)
        bk = unit(out*.93+fwd*.36); sd = unit(np.cross(d, bk)); sd = sd if sd@fwd > 0 else -sd                           # sd towards the thumb
        def at(l, s, h): return w+(d*l+sd*s*slim+bk*h)*size
        ring = [(i, 1) for i in range(9)]+[(8, 0)]+[(i, -1) for i in range(8, -1, -1)]+[(0, 0)]                        # across 8 steps, back (+1) and palm (-1)
        def palm(l, wide, th, sh=0, arch=0):
            q = []
            for i, h in ring: s = 1-i/4; x = s*wide+sh; e = (1-abs(s)**2.6*.55); q.append(at(l, x+(0 if h else .0035*np.sign(s)), h*th*e+arch*(1-s*s)*(1 if h > 0 else .4)))
            return q
        cs = [palm(-.035, .0245, .0185), palm(.0, .0265, .0175), palm(.028, .033, .0165, .003), palm(.058, .0400, .0155, .001, .001), palm(.088, .0415, .0125, -.001, .003)]
        R_ = []
        for i, c in enumerate(cs): r = m.v(c, 1. if i > 0 else .8, "wrist" if i < 1 else None); (m.strip(R_[-1], r, sk) if R_ else None); R_.append(r)
        last = R_[-1]; idx = {k: last[j] for j, k in enumerate(ring)}
        web = {}
        for k in range(1, 4): web[k] = m.v([at(.0885, (1-k*2/4)*.0415-.001, .001)], (.80, .70, .68))[0]
        lens = [(.026+.044, .0088), (.026+.050, .0091), (.026+.046, .0086), (.026+.032, .0076)]
        for k in range(4):
            a = 2*k; mid0 = idx[(0, 0)] if k == 0 else web[k]; mid1 = idx[(8, 0)] if k == 3 else web[k+1]
            loop = [idx[(a, 1)], idx[(a+1, 1)], idx[(a+2, 1)], mid1, idx[(a+2, -1)], idx[(a+1, -1)], idx[(a, -1)], mid0]; ln, rd = lens[k]; s0 = 1-(a+1)/4; c = at(.088, s0*.0405-.001, .0015); prev = loop
            cur = np.radians([14, 34, 58, 66][0]+k*4); way = d; pos = c; total = 0; ang = np.radians(10+k*4)
            steps = [(.25, 6), (.42, 20), (.55, 10), (.80, 16), (1., 8)]; lastf = 0
            for j, (fr, turn) in enumerate(steps):
                ang += np.radians(turn); way = d*np.cos(ang)-bk*np.sin(ang); pos = pos+way*(fr-lastf)*ln*1.12*size; lastf = fr; up = bk*np.cos(ang)+d*np.sin(ang); r = rd*[1.0, .98, .97, .90, .62][j]*size; sp = sd*slim
                q = [pos+sp*r*x+up*r*y for x, y in ((.72, .72), (0, 1.), (-.72, .72), (-1., 0), (-.72, -.72), (0, -.95), (.72, -.72), (1., 0))]; rr = m.v(q, (1, .93, .91) if j > 2 else 1., "fing"); m.strip(prev, rr, sk); prev = rr
            tip = m.v([pos+way*.0045*size], (1, .88, .86), "fing")[0]; [m.f((prev[i], prev[(i+1) % 8], tip), sk) for i in range(8)]
        # thumb: closed, set into the palm's front edge
        prev = None; p0 = at(.016, .022, -.004); w1 = unit(d*.72+sd*.62*1.-bk*.30); w2 = unit(d*.93+sd*.22-bk*.30); w3 = unit(d*.98-sd*.02-bk*.20)
        for j, (l, way, r) in enumerate(((0, w1, .0120), (.024, w1, .0130), (.040, w1, .0104), (.056, w2, .0090), (.071, w2, .0092), (.084, w3, .0078), (.091, w3, .0046))):
            pos = p0 if j == 0 else pos+way*(l-lp)*size; lp = l; x = unit(np.cross(way, bk)); y = np.cross(x, way); q = [pos+(x*np.cos(t)*1.08+y*np.sin(t)*.92)*r*size for t in 2*np.pi*np.arange(8)/8]; rr = m.v(q, (1, .93, .91) if j > 4 else 1.); (m.strip(prev, rr, sk) if prev else None); prev = rr
        tip = m.v([pos+way*.0035*size], (1, .9, .88))[0]; [m.f((prev[i], prev[(i+1) % 8], tip), sk) for i in range(8)]
    # outward: by each connected piece's volume
    P = m.P(); comp = {}; par = list(range(len(P)))
    def root(i):
        while par[i] != i: par[i] = par[par[i]]; i = par[i]
        return i
    for q in m.F:
        for a in q[1:]: par[root(a)] = root(q[0])
    done = np.zeros(len(m.F), bool); seen = {}
    for i, q in enumerate(m.F):
        r = root(q[0])
        if r not in seen: seen[r] = i; done[i] = True
    m.follow(done); vol = {}
    for q in m.F:
        c = P[[i for i in range(len(P)) if root(i) == root(q[0])]].mean(0) if root(q[0]) not in vol else vol[root(q[0])][1]; v = sum((P[q[0]]-c)@np.cross(P[q[i]]-c, P[q[i+1]]-c) for i in range(1, len(q)-1)); vol[root(q[0])] = (vol.get(root(q[0]), (0, c))[0]+v, c)
    m.F = [q if vol[root(q[0])][0] > 0 else q[::-1] for q in m.F]; return m
# ---------------------------------------------------------------- shoes
SNEAKER = dict(toe=.062, high=.088, sole=.026, wide=1.)
def shoes(b, G=SNEAKER, length=.285, N=20):
    m = Part("shoes", "foot"); W = G["wide"]; Lh = length
    # stations heel to toe: share of the length, half width, top height
    st = [(0, .022, .070), (.035, .031, .088), (.12, .036, .100), (.25, .0365, .100), (.38, .038, .098), (.50, .042, .080), (.62, .0475, .066), (.74, .0485, .058), (.86, .043, .050), (.95, .030, .040), (1., .014, .030)]
    for g in (1, -1):
        A0 = b.AN*A([g, 1, 1]); toe = unit(A([g*.13, -1, 0])); sd = A([-toe[1]*g, toe[0]*g, 0])*1.                       # sd outward
        heel = A0-toe*.062*(Lh/.285); heel[2] = 0; so = G["sole"]; rows = []
        up = 9; hs = Lh/.285
        for fr, w, h in st:
            w *= W*hs; h = so+(h-.010)*G["high"]/.088*hs*1.0; c = heel+toe*fr*Lh+sd*(.010*sst(.45, .95, fr)*(1-fr)*2-.004*sst(.6, 1, fr)); sp = .010*sst(.80, 1., fr); q = []; ln = []
            q += [(0, sp), (w*.92, sp)]; q += [(w*1.04, sp+so*.5), (w*1.02, sp+so)]; hh = max(h-so-sp, .006)
            for a in (18, 42, 66, 90): r = np.radians(a); q.append((w*np.cos(r)**.75*.97, sp+so+hh*np.sin(r)**.9))
            both = [(x, z) for x, z in q]+[(-x*.96, z) for x, z in q[-2:0:-1]]; rows.append(m.v([c+sd*x+A([0, 0, z]) for x, z in both]))
        n = len(rows[0]); half = n//2; at = lambda i: min(i % n, n-i % n)                 # 0 under the middle, 3 the welt, more: upper
        for a, c in zip(rows, rows[1:]):
            for i in range(n): j = (i+1) % n; m.f((a[i], a[j], c[j], c[i]), SI["sole"] if max(at(i), at(j)) <= 3 else SI["shoes"])
        for r in (rows[0], rows[-1]):
            for i in range(half):
                a_, b_, c_, d_ = r[i], r[i+1], r[(n-i-1) % n], r[(n-i) % n]; m.f((a_, b_, c_, d_), SI["sole"] if i < 3 else SI["shoes"])
        for i in [r[k] for r in rows for k in (1, 2, n-1, n-2)]: m.C[i] = A([.80]*3)
        if G.get("laces", True):
            for fr in (.44, .50, .56, .62):
                i = [k for k in range(len(st)-1) if st[k][0] <= fr <= st[k+1][0]][0]; t = (fr-st[i][0])/(st[i+1][0]-st[i][0]); P_ = m.P(); line = [P_[rows[i][k]]*(1-t)+P_[rows[i+1][k]]*t for k in (half-2, half-1, half, half+1, half+2)]; up_ = A([0, 0, .0022]); w_ = toe*.0032; ab = [m.v(A(line)+up_*A([0, 1, 1, 1, 0])[:, None]+w_*q, .95) for q in (-1, 1)]; m.strip(ab[0], ab[1], SI["layer"], False)
    P = m.P(); ctr = lambda p: ell(mir(p), A([b.AN[0], b.AN[1]-.07, .035]), (.05, .14, .05)); m.orient(ctr); return m
