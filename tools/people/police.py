# SPDX-License-Identifier: GPL-3.0-or-later
"""The officer: small pieces laid on the work jacket (letters, belt, radio) and a plain cap. No emblem, no weapon."""
from hair import *
T_ = .19
GLYPH = dict(P=(.62, [(0, 0, T_, 1), (T_, 1-T_, .62, 1), (T_, .40, .62, .40+T_), (.62-T_, .40+T_, .62, 1-T_)]), O=(.66, [(0, 0, T_, 1), (.66-T_, 0, .66, 1), (T_, 0, .66-T_, T_), (T_, 1-T_, .66-T_, 1)]),
    L=(.55, [(0, 0, T_, 1), (T_, 0, .55, T_)]), I=(T_, [(0, 0, T_, 1)]), S=(.62, [(0, 1-T_, .62, 1), (0, .5-T_/2, .62, .5+T_/2), (0, 0, .62, T_), (0, .5+T_/2, T_, 1-T_), (.62-T_, T_, .62, .5-T_/2)]))
def letters(hit, tr, word, x, z, h, back, slot, off=.0045, gap=.15):
    """Each stroke one or two flat quads drawn onto the cloth; read from behind when `back`."""
    p = Part("letters", "torso"); wide = sum(GLYPH[c][0] for c in word)+gap*(len(word)-1); u = -wide/2; g = -1 if back else 1; d = A([0, -g, 0.])*-1
    for c in word:
        for x0, y0, x1, y1 in GLYPH[c][1]:
            n = 2 if back and y1-y0 > .9 else 1; prev = None
            for k in range(n+1):
                y = y0+(y1-y0)*k/n; row = []
                for a in (x0, x1): o = A([x+g*(u+a)*h, -.6*g, z+(y-.5)*h]); row.append(o+d*(hit(o, d, tr, 1.) or .5)-d*off)
                r = p.v(A(row)); (p.f((prev[0], prev[1], r[1], r[0]), slot) if prev else None); prev = r
        u += GLYPH[c][0]+gap
    return p                                                                             # right way out by its order
def lump(c, out, up, w, h, t, slot, tone=1.):
    """A small box standing on the cloth at c."""
    s = np.cross(up, out); p = Part("lump", "torso"); q = [p.v(A([c+s*x*w*k+up*y*h*k+out*t*j for x, y in ((-.5, -.5), (.5, -.5), (.5, .5), (-.5, .5))]), tone) for j, k in ((-.4, 1), (.8, 1), (1, .8))]
    for a, b in zip(q, q[1:]): p.strip(a, b, slot)
    p.f(q[-1], slot); return p
HATLINE = [(0, .050), (40, .048), (75, .040), (110, .030), (145, .012), (180, .004)]; LINES["hat"] = HATLINE
def hat(k):
    """A plain peaked cap, in the head's own metres."""
    f = lambda p: HD.skull(p, k); m = Part("hat", "head"); th = lambda p, u, deg: .0125+.012*sst(.05, .11, p[:, 2])+.008*sst(.0, -.07, p[:, 1])*sst(.05, .09, p[:, 2])
    r_ = rng(1); g = cap(m, f, "hat", th, N=28, rows=6, groove=0., jag=0., tone=1.); m.S = [SI["trim"]]*len(m.F); P = m.P(); low = g[-1]; m.orient(f)
    for i in g[-1]: m.C[i] = A([1.]*3)
    n0 = len(m.F); az = np.radians(np.linspace(-66, 66, 13)); z = np.full(13, .0515); e = proj_off(f, on_skull(f, az, z), np.full(13, .0115)); ln = np.cos(az*90/66)**.55; rows = []
    for t, dz, sh in ((0, .0, 1.), (.5, .001, 1.05), (1., 0, 1.1), (1., -.0045, .8), (.5, -.004, .5), (0, -.006, .4)):
        q = e.copy(); q[:, 1] -= t*.066*ln; q[:, 0] *= 1+.05*t; q[:, 2] += dz-t*.016*ln-t*.012*(np.sin(az)/np.sin(az[-1]))**2; rows.append(m.v(q, sh))
    for a, b in zip(rows, rows[1:]): m.strip(a, b, SI["trim"], False)
    P = m.P(); q = m.F[n0+6]; up = np.cross(P[q[1]]-P[q[0]], P[q[2]]-P[q[0]])[2]
    if up < 0:
        for i in range(n0, len(m.F)): m.F[i] = m.F[i][::-1]
    return m
def under_hat(h, k):
    """Hair inside the cap goes; what is left at its edge is pressed flat."""
    f = lambda p: HD.skull(p, k); P = h.P(); deg = np.degrees(np.abs(np.arctan2(P[:, 0], -P[:, 1]))); line = np.interp(deg, *zip(*HATLINE)); free = A([x == "tail" for x in h.K]); up = (P[:, 2] > line+.010) & ~free
    near = (P[:, 2] > line-.012) & ~free; v = f(P); i = np.where(near & (v > .0085))[0]
    if len(i): P[i] = proj_off(f, P[i], np.full(len(i), .0085))
    P[free] += A([0, -.016, -.014]); h.put(P); keep = [j for j, q in enumerate(h.F) if not all(up[a] for a in q)]; inn = set(h.inn); h.inn = [n for n, j in enumerate(keep) if j in inn]; h.F = [h.F[j] for j in keep]; h.S = [h.S[j] for j in keep]
    use = sorted({a for q in h.F for a in q}); at = {a: n for n, a in enumerate(use)}; h.V = [h.V[a] for a in use]; h.C = [h.C[a] for a in use]; h.K = [h.K[a] for a in use]; h.F = [tuple(at[a] for a in q) for q in h.F]; return h
# ---------------------------------------------------------------- the open mouth: one more offset per vertex, near level only
def shout(P):
    """How the head's vertices move for a shout, in its own metres."""
    x, y, z = np.abs(P[:, 0]), P[:, 1], P[:, 2]; D = np.zeros_like(P); mid = 1-sst(.012, .025, x); fr = sst(.02, -.035, y)
    w = (sst(-.0630, -.0640, z)*mid+sst(-.045, -.088, z)*(1-mid))*fr*(1-sst(-.106, -.150, z)); a = np.radians(13); c = A([.012, -.018]); dy, dz = y-c[0], z-c[1]
    D[:, 1] += w*(dy*np.cos(a)-dz*np.sin(a)-dy); D[:, 2] += w*(dy*np.sin(a)+dz*np.cos(a)-dz)
    D[:, 0] -= np.sign(P[:, 0])*mid*0+np.sign(P[:, 0])*.10*x*np.exp(-((z+.063)/.016)**2)*(y < -.05)*sst(.004, .018, x)
    D[:, 2] += .0022*np.exp(-((z+.057)/.005)**2)*mid*(z > -.0622)*(y < -.05)
    g = (np.abs(z+.0628) < .0011)*(y < -.05)*(1-sst(.015, .021, x)); D[:, 1] += g*.022; D[:, 2] -= g*.008; return D
def dark(k, n=12):
    """The inside of the mouth: a dark oval waiting inside the head, brought up behind the lips by the same offset."""
    f = HD.head(k); t = 2*np.pi*np.arange(n)/n; q = np.stack([.0165*np.cos(t), np.full(n, -.095), -.0735+.0135*np.sin(t)], 1); q = np.concatenate([[[0, -.095, -.0735]], q]); s = HD.project_y(f, q); s[:, 1] = np.maximum(s[:, 1], s[0, 1])+.0075+.10*np.abs(s[:, 0])
    rest = s*A([.3, 1, .3])+A([0, .035, -.0735*.7]); F = [(0, 1+(i+1) % n, 1+i) for i in range(n)]; nn = np.cross(s[F[0][1]]-s[0], s[F[0][2]]-s[0]); F = F if nn[1] < 0 else [a[::-1] for a in F]; return rest, F, s-rest
