# SPDX-License-Identifier: GPL-3.0-or-later
"""The head, in its own metres: the eyes at z 0, the face to -y, their left +x."""
from field import *
R = np.radians
MAN = dict(jaw=1.0, brow=.72, nose=1.13, tip=.0025, lips=.95, neck=.98, chin=1.14, cheek=1., eye=1., round=.55, wide=1.02)
WOMAN = dict(jaw=.80, brow=.42, nose=.92, tip=.0045, lips=1.14, neck=.80, chin=.92, cheek=1., eye=1.07, round=.62, wide=.97)
CHILD = dict(jaw=.80, brow=.12, nose=.80, tip=.0100, lips=.95, neck=.74, chin=.80, cheek=1.08, eye=1.20, round=1.05, wide=1.0)
def skull(p, k):
    q = mir(p); x, y, z = q.T; J, C = k["jaw"], k["chin"]
    f = smin(ell(q, (0, .016, .034), (.0755, .0945, .0835)), ell(q, (0, .020, .052), (.0690, .0840, .0670)), .03)
    f = smin(f, ell(q, (0, -.022, .000), (.0675*k["wide"], .070, .088)), .03)
    f = smin(f, ell(q, (0, -.030, -.070), (.0505*J, .050, .042)), .030)                       # the jaw's mass
    f = smin(f, curve(q, [(.0575*J, .012, -.030), (.0535*J, .000, -.070), (.033*J, -.045, -.0945), (.010, -.071, -.103)], [.012, .0155, .0165, .0150]), .030)
    f = smin(f, ell(q, (0, -.0715, -.0990), (.021*C, .0155*C, .0155)), .022)
    f = smin(f, ell(q, (.0475*k["wide"], -.048, -.022), (.021, .024, .019)), .030)*1.                     # cheekbones
    f = smin(f, ell(q, (.031, -.058, -.052), (.022, .022, .022)), .030)                       # cheeks
    if k["round"]: f = smin(f, ell(q, (.034, -.050, -.050), (.030*k["cheek"], .029, .031)), .03)*k["round"]+f*(1-k["round"])
    f = smin(f, curve(q, [(.010, -.0835, .017), (.032, -.0790, .0235), (.052, -.060, .017)], [.0085*k["brow"], .0085*k["brow"], .007]), .022)
    f = smax(f, -ell(q, (.0315, -.0995, .0015), (.0185, .0175, .0120)), .017)                 # sockets
    f = smin(f, ell(q, (.0320, -.0685, -.0005), (.0162, .0148, .0138)), .006)                 # the lids over the balls
    f = smin(f, ell(q, (0, -.0715, -.0600), (.0270, .0200, .0215)), .020)                     # over the teeth
    N, t = k["nose"], k["tip"]                                                                # t: a shorter, flatter nose
    f = smin(f, curve(q, [(0, -.0795, .014), (0, -.0880+t*.3, -.002), (0, -.0965+t*.6, -.018), (0, -.1010+t, -.0285+t*.6)], [.0070, .0070, .0082, .0094]), .013)
    f = smin(f, ell(q, (0, -.1025+t, -.0320+t*.6), (.0104*N, .0102, .0090)), .008)
    f = smin(f, ell(q, (.0112*N, -.0915+t*.5, -.0358+t*.5), (.0068, .0098, .0070)), .007)
    f = smax(f, -ell(q, (.0062*N, -.0965+t, -.0432+t*.5), (.0032, .0052, .0032)), .004)       # nostrils
    L = k["lips"]
    f = smax(f, -ell(q, (0, -.0985, -.0470), (.0032, .0035, .0075)), .006)
    f = smin(f, curve(q, [(0, -.0880, -.0570), (.0060, -.0882, -.0560), (.0150, -.0825, -.0590), (.0225, -.0725, -.0624)], [.0043*L, .0047*L, .0034*L, .0014]), .006)
    f = smin(f, curve(q, [(0, -.0865, -.0688), (.0090, -.0848, -.0682), (.0180, -.0780, -.0655), (.0225, -.0722, -.0632)], [.0058*L, .0055*L, .0036*L, .0012]), .006)
    f = smax(f, -curve(q, [(0, -.0960, -.0628), (.0070, -.0945, -.0622), (.0135, -.0890, -.0629), (.0185, -.0870, -.0632)], [.0030, .0030, .0024, .0006]), .004)
    f = smax(f, -ell(q, (0, -.0945, -.0830), (.0170, .0085, .0055)), .010)                    # under the lower lip
    return f
def neck(p, k):
    n = k["neck"]; q = mir(p)
    f = column(p, [(-.30, 0, .030, .072*n, .062*n, .062*n), (-.20, 0, .022, .061*n, .058*n, .058*n), (-.14, 0, .016, .0575*n, .054*n, .062*n), (-.06, 0, .018, .056*n, .050, .064), (.0, 0, .02, .05, .04, .06)], 2.1)
    if n > .9: f = smin(f, curve(q, [(.054, .022, -.040), (.030*1.0, -.020, -.165), (.012, -.030, -.205)], [.012*n, .010*n, .008*n]), .02)
    if n > .95: f = smin(f, ell(q, (0, -.041, -.152), (.008, .010, .012)), .016)              # the throat
    return f
def head(k): return lambda p: smin(skull(p, k), neck(p, k), .022)

HALF = [0, 4, 8.5, 13.5, 18.5, 23, 27.5, 32, 38, 47, 58, 72, 88, 104, 121, 140, 160, 180]
ANG = R(HALF+[360-a for a in HALF[-2:0:-1]]); NC = len(ANG)
# front z, back z, cy, rx, front, back: a first guess that is then drawn onto the shape
ROWS = [(-.215, -.170, .022, .064, .060, .060), (-.180, -.145, .020, .062, .056, .060), (-.150, -.120, .017, .060, .054, .064), (-.134, -.098, .010, .062, .060, .074),
        (-.124, -.080, .000, .064, .072, .088), (-.1165, -.064, -.005, .062, .082, .098), (-.108, -.050, -.005, .062, .086, .104), (-.096, -.038, -.005, .064, .086, .108),
        (-.083, -.028, -.005, .066, .082, .110), (-.0720, -.019, -.005, .068, .086, .112), (-.0665, -.012, -.005, .069, .088, .114), (-.0628, -.006, -.005, .069, .085, .115), (-.0585, .000, -.005, .070, .090, .116),
        (-.0530, .006, -.005, .070, .088, .116), (-.0450, .012, -.005, .070, .090, .116), (-.0385, .017, -.005, .070, .104, .116), (-.0320, .022, -.005, .071, .114, .116), (-.0230, .028, -.005, .071, .104, .116),
        (-.0135, .034, -.005, .071, .094, .115), (-.0045, .040, -.005, .072, .088, .114), (.0045, .046, -.005, .073, .084, .113), (.0145, .054, -.005, .074, .086, .110), (.026, .062, -.005, .075, .088, .106),
        (.044, .072, .000, .075, .088, .098), (.066, .085, .004, .070, .078, .084), (.088, .099, .012, .056, .060, .062), (.106, .111, .020, .034, .036, .036)]
E0, E1 = 2, 8          # the eye's block: columns E0..E1 (and mirrored), rows B0..B1
B0, B1 = 18, 22
def lid(t):
    """The opening's edge at angle t (0 outer corner, 90 up): x out from the middle, z."""
    c, s = np.cos(t), np.sin(t); x = .0130*c; up = .0063*np.abs(s)**.80*(1-.06*c); dn = .0043*np.abs(s)**.85*(1+.12*c); return x, np.where(s > 0, up, -dn)+.0012*c
EYE = (.0316, -.0690, 0.0); BALL = .0136
def build(k):
    """verts, faces, tint per vertex, slot per face; the same for the balls and brows."""
    f = head(k); V, F, T, S = [], [], [], []
    for zf, zb, cy, rx, ff, bb in ROWS:
        for a in ANG:
            c = np.cos(a); w = .5-.5*c; w = w*w*(3-2*w); V.append((np.sin(a)*rx, cy-(c*ff if c > 0 else c*bb), zf+(zb-zf)*w))
    top = len(V); V.append((0, .02, .1195)); nr = len(ROWS); mc = lambda i: (NC-i) % NC
    holes = {(r, c) for r in range(B0, B1) for c in range(E0, E1)}; holes |= {(r, (NC-1-c) % NC) for r, c in holes}
    for r in range(nr-1):
        for c in range(NC):
            if (r, c) not in holes: d = (c+1) % NC; F.append((r*NC+c, r*NC+d, (r+1)*NC+d, (r+1)*NC+c))
    for c in range(NC): F.append(((nr-1)*NC+c, (nr-1)*NC+(c+1) % NC, top))
    rim = [(B0, c) for c in range(E0, E1)]+[(r, E1) for r in range(B0, B1)]+[(B1, c) for c in range(E1, E0, -1)]+[(r, E0) for r in range(B1, B0, -1)]
    P = A(V, float); fixed = np.zeros(len(P)); fixed[:NC] = 1; P = project(f, P, 12)
    # keep the rows of the mouth and the eyes' height where they were put
    for _ in range(3):
        P = relax(f, P, F, fixed, 2, .35)
        for r in range(8, 23):
            for c in list(range(0, 8))+list(range(NC-7, NC)): P[r*NC+c, 2] += (ROWS[r][0]-P[r*NC+c, 2])*.8*(1 if r < 16 or c in (0, 1, NC-1) or c else 1)
        P = project(f, P, 4)
    V = list(map(tuple, P)); balls = []
    e = A(EYE)*A([k["eye"]**.3, 1, 1])
    for sgn in (1, -1):
        L = [r*NC+(c if sgn > 0 else mc(c)) for r, c in rim]; Q = P[L]*A([sgn, 1, 1]); ang = np.arctan2((Q[:, 2]-e[2])*1.5, Q[:, 0]-e[0]); n = len(L); prev = L
        lx, lz = lid(ang); lx, lz = lx*k["eye"], lz*k["eye"]
        def ball(x, z, r): d = np.maximum(r*r-x*x-z*z, 1e-9); return e[1]-np.sqrt(d)
        rings = []
        mid = np.stack([e[0]+lx*1.24, 0*lx, e[2]+lz*1.75+np.where(lz > 0, .0010, -.0010)], 1); mid[:, 1] = -.09; mid = project_y(f, mid); rings.append((mid, (1, .97, .95)))
        fold = np.stack([e[0]+lx*1.07, ball(lx*1.07, lz*1.25, BALL+.0018), e[2]+lz*1.30], 1); rings.append((fold, (.95, .89, .86)))
        edge = np.stack([e[0]+lx, ball(lx, lz, BALL+.0013), e[2]+lz], 1); rings.append((edge, (.62, .50, .46)))
        inn = np.stack([e[0]+lx*.97, ball(lx*.97, lz*.93, BALL-.0006), e[2]+lz*.93], 1); rings.append((inn, (.50, .36, .34)))
        for q, t in rings:
            i0 = len(V); V += [tuple(v*A([sgn, 1, 1])) for v in q]; cur = list(range(i0, i0+n)); balls.append((cur, t))
            for j in range(n):
                a = (prev[j], prev[(j+1) % n], cur[(j+1) % n], cur[j]); F.append(a if sgn > 0 else a[::-1])
            prev = cur
    P = A(V); hold = np.ones(len(P)); hold[:len(ROWS)*NC+1] = 0; hold[:NC] = 1; n0 = len(ROWS)*NC+1; k_ = 0
    for c, t in balls: hold[c] = 0. if t[0] == 1 else 1.
    for r_ in range(8, 14): hold[[r_*NC+c for c in list(range(0, 7))+list(range(NC-6, NC))]] = .85
    P = relax(f, P, F, hold, 8, .35); T = np.ones((len(P), 3))
    x, y, z = np.abs(P[:, 0]), P[:, 1], P[:, 2]; front = y < -.055
    # lips, cheeks and nostrils in the skin's own tone
    lip = front*np.exp(-((z+.0632)/.0085)**4)*(1-sst(.017, .026, x)); T *= 1-lip[:, None]*A([.07, .25, .23])*k["lips"]
    line = front*np.exp(-((z+.0628)/.0018)**2)*(1-sst(.016, .023, x)); T *= 1-line[:, None]*A([.38, .46, .46])
    ch = front*np.exp(-((x-.040)/.020)**2-((z+.034)/.020)**2); T *= 1-ch[:, None]*A([.00, .15, .13])
    ns = front*np.exp(-((x)/.014)**2-((z+.034)/.012)**2); T *= 1-ns[:, None]*A([.00, .13, .12])
    no = np.exp(-((x-.0060)/.0035)**2-((z+.0425)/.0030)**2-((y+.098)/.010)**2); T *= 1-no[:, None]*A([.55, .62, .62])
    for c, t in balls: T[c] = T[c]*A(t)
    return P, F, T, f, e
def project_y(f, p, it=14):
    p = p.copy()
    for _ in range(it): p[:, 1] += np.clip(f(p), -.01, .01)*.9
    return p
def eyeballs(k, e, rows=((0, 0), (.0021, 0), (.0024, 1), (.0056, 1), (.0060, 2), (.0098, 2), (.0128, 2)), n=14):
    """Rings round the look: slot 0 pupil, 1 iris, 2 white. The iris lies flat behind a clear front."""
    V, F, S = [], [], []
    for sgn in (1, -1):
        c = A([sgn*e[0], e[1], e[2]]); way = A([-.02*sgn, -1, .02]); way /= np.linalg.norm(way); u = np.cross(way, (0, 0, 1)); u /= np.linalg.norm(u); w = np.cross(u, way); base = len(V)
        for j, (r, s) in enumerate(rows):
            if j == 0: V.append(c+way*BALL); continue
            for i in range(n): a = 2*np.pi*i/n; V.append(c+way*np.sqrt(max(BALL**2-r*r, 0))+(u*np.cos(a)+w*np.sin(a))*r)
        for i in range(n): F.append((base, base+1+(i+1) % n, base+1+i)); S.append(0)
        for j in range(1, len(rows)-1):
            for i in range(n):
                a, b = base+1+(j-1)*n, base+1+j*n; F.append((a+i, a+(i+1) % n, b+(i+1) % n, b+i)); S.append(rows[j+1][1] if rows[j][1] != rows[j+1][1] else rows[j][1])
    return A(V), F, S
def brows(k, f, lift=0., thick=1.):
    """Two low ridges in the hair's colour."""
    V, F = [], []; pts = A([(.0130, .0195), (.021, .0220), (.031, .0238), (.041, .0232), (.0500, .0185)]); wid = A([.0022, .0030, .0029, .0024, .0013])*thick
    for sgn in (1, -1):
        b = len(V)
        for (x, z), w in zip(pts, wid):
            for dz, o in ((-w, .0006), (0., .0020), (w, .0006)): q = project_y(f, A([[x*k["eye"]**.4, -.095, z+dz+lift]])); g = grad(f, q)[0]; q = q[0]+g/np.linalg.norm(g)*o; V.append(q*A([sgn, 1, 1]))
        for i in range(len(pts)-1):
            for j in range(2): a = b+i*3+j; q = (a, a+3, a+4, a+1); F.append(q if sgn > 0 else q[::-1])
    return A(V), F
def ears(k, size=1.):
    """A dished shell with a rolled rim and a lobe."""
    V, F, T = [], [], []; n = 16
    out = [(0, .0150, .0), (30, .0170, 0), (60, .0170, 0)]
    for sgn in (1, -1):
        b = len(V)
        def ring(sx, sz, x, tone, droop=0.):
            for i in range(n):
                a = 2*np.pi*i/n; c, s = np.cos(a), np.sin(a); w = 1-.30*sst(.1, 1., -s)-.0*c
                y = c*sx*w+.004*s; z = s*sz; back = sst(-.7, .8, c)                       # stands out more towards the back
                p = A([x*(.18+.82*back) if x > 0 else x*.5, y, z])*size; t = R(10); p[1], p[2] = p[1]*np.cos(t)+p[2]*np.sin(t), -p[1]*np.sin(t)+p[2]*np.cos(t)
                V.append((A([.0705, .0170, -.0160])*A([.5+.5*k["wide"], 1, 1])*A([1.01, 1, 1])+p)*A([sgn, 1, 1])); T.append(tone)
        ring(.0110, .0230, -.006, (.9, .82, .8)); ring(.0165, .0305, .0100, (1, .9, .87)); ring(.0172, .0315, .0165, (1, .90, .87)); ring(.0140, .0275, .0175, (1, .88, .85)); ring(.0105, .0215, .0105, (.80, .66, .62)); ring(.0050, .0110, .0050, (.62, .48, .45))
        V.append(A([sgn, 1, 1])*(A([.0725, .0150, -.0170]))); T.append((.5, .38, .35)); m = len(V)-1
        for r in range(5):
            for i in range(n): a = (b+r*n+i, b+r*n+(i+1) % n, b+(r+1)*n+(i+1) % n, b+(r+1)*n+i); F.append(a if sgn > 0 else a[::-1])
        for i in range(n): a = (b+5*n+i, b+5*n+(i+1) % n, m); F.append(a if sgn > 0 else a[::-1])
    return A(V), F, A(T)
