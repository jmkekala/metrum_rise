# SPDX-License-Identifier: GPL-3.0-or-later
"""The estate's outer surface as one smooth function, and the tools that cut panels out of it.
Metres, Blender frame: nose at -Y, Z up, origin on the ground. Everything here is the x >= 0 half."""
import bpy, numpy as np, math
import openvdb

# ---------- numbers
def spline(*kn):
    """Natural cubic spline through (t, value) knots, straight beyond the ends."""
    t, v = (np.array(q, float) for q in zip(*kn)); n = len(t); h = np.diff(t); A = np.eye(n); r = np.zeros(n)
    for i in range(1, n-1): A[i, i-1:i+2] = h[i-1], 2*(h[i-1]+h[i]), h[i]; r[i] = 6*((v[i+1]-v[i])/h[i]-(v[i]-v[i-1])/h[i-1])
    m = np.linalg.solve(A, r); s0 = (v[1]-v[0])/h[0]-h[0]*m[1]/6; s1 = (v[-1]-v[-2])/h[-1]+h[-1]*m[-2]/6
    def f(x):
        x = np.asarray(x, float); i = np.clip(np.searchsorted(t, x)-1, 0, n-2); a = t[i+1]-x; b = x-t[i]; k = h[i]
        y = (m[i]*a**3+m[i+1]*b**3)/(6*k)+(v[i]/k-m[i]*k/6)*a+(v[i+1]/k-m[i+1]*k/6)*b
        return np.where(x < t[0], v[0]+s0*(x-t[0]), np.where(x > t[-1], v[-1]+s1*(x-t[-1]), y))
    return f
def step(a, b, x): q = np.clip((x-a)/(b-a), 0, 1); return q*q*(3-2*q)
def smax(a, b, r): return np.minimum(-r, np.maximum(a, b))+np.hypot(np.maximum(a+r, 0), np.maximum(b+r, 0))
def smin(a, b, r): return -smax(-a, -b, r)
def unit(f):
    """`f` divided by its slope, so that it reads as metres from the surface."""
    def g(x, y, z):
        e = 1e-3; q = f(x, y, z); return q/np.maximum(np.sqrt(((f(x+e, y, z)-q)/e)**2+((f(x, y+e, z)-q)/e)**2+((f(x, y, z+e)-q)/e)**2), .3)
    return g

# ---------- the car, from the old model's measured sections
AX, WR, WX, WW, AR = (-1.38, 1.27), .32, .77, .1035, .388
wz = spline((.15,.812),(.28,.843),(.45,.858),(.62,.879),(.80,.8865),(.92,.886),(1.10,.878))
wy = spline((-2.3,-.018),(-1.7,-.005),(-1.0,0),(.2,0),(1.1,.004),(1.7,-.006),(2.3,-.028))
hc = spline((-2.3,.796),(-2.04,.833),(-1.9,.859),(-1.5,.927),(-1.1,.990),(-.7,1.040),(-.2,1.072),(.3,1.100),(.9,1.127),(1.4,1.124),(1.8,1.095),(2.05,1.05))
nz = spline((.15,-2.105),(.22,-2.160),(.32,-2.212),(.42,-2.233),(.52,-2.235),(.60,-2.214),(.66,-2.172),(.74,-2.140),(.82,-2.108),(.95,-2.05))
tz = spline((.15,2.110),(.25,2.180),(.35,2.222),(.50,2.237),(.60,2.214),(.70,2.174),(.80,2.134),(.90,2.087),(1.0,2.025),(1.1,1.955))
gx = spline((.70,.835),(.95,.832),(1.08,.802),(1.2,.756),(1.32,.701),(1.45,.632)); gy = spline((-.9,-.045),(-.5,-.022),(0,-.010),(.8,.002),(1.3,-.006),(1.7,-.022),(1.9,-.040))
rc = spline((-.4,1.383),(-.1,1.409),(.2,1.430),(.6,1.442),(1.0,1.445),(1.4,1.429),(1.8,1.392),(2.0,1.366))
ws = spline((.9,-1.17),(1.0,-.985),(1.1,-.800),(1.2,-.606),(1.3,-.400),(1.4,-.180),(1.5,.06))
rw = spline((.95,2.000),(1.05,1.950),(1.2,1.863),(1.30,1.805),(1.42,1.733))
zl = lambda y: .775+.022*y                                      # the light line along the doors
bowf = lambda x, z: .14*(np.abs(x)/.8)**3*(1+.35*step(.60, .70, z))
bowr = lambda x: .15*(np.abs(x)/.8)**3.3
def _side(x, y, z):
    w = wz(z)+wy(y)
    for a in AX: d = np.hypot(y-a, z-WR); w = w+.012*np.exp(-((d-AR-.004)/.042)**2)*(z > .15)
    w = w+.0075*np.exp(-np.sqrt(((z-zl(y))/.060)**2+.12))*step(-1.75, -.9, y)*(1-step(1.2, 1.75, y))
    return x-w
def _top(x, y, z): xl = .47+(y+2.1)*.10; return z-(hc(y)-.10*x*x+.005*(1-step(xl-.05, xl+.05, x))*step(-2.15, -1.8, y)*(1-step(-1.1, -.9, y)))
side, top = unit(_side), unit(_top)
nose = unit(lambda x, y, z: nz(z)+bowf(x, z)-y); tail = unit(lambda x, y, z: y-tz(z)+bowr(x))
gside = unit(lambda x, y, z: x-gx(z)-gy(y)); roof = unit(lambda x, y, z: z-rc(y)+.085*x*x)
screen = unit(lambda x, y, z: ws(z)+.24*x*x-y); back = unit(lambda x, y, z: y-rw(z)+.045*(np.abs(x)/.6)**2.5)
def dent(a, b, ca, cb, ra, rb): q = ((a-ca)/ra)**2+((b-cb)/rb)**2; return np.where(q < 1, (1-np.minimum(q, 1))**2, 0)
HANDLES = ((.055, .868), (.805, .900))
def solid(x, y, z):
    r = .115-.045*step(-1.2, -.6, y)
    low = smax(smax(smax(smax(side(x, y, z), top(x, y, z), r), nose(x, y, z), .05), tail(x, y, z), .045), .195-z, .02)
    g = smax(smax(smax(gside(x, y, z), roof(x, y, z), .06), screen(x, y, z), .035), back(x, y, z), .040); g = smax(g, .8-z, .01)
    f = smin(low, g, .018)
    for cy, cz in HANDLES: f = f+.019*dent(y, z, cy, cz, .090, .040)*(x > .6)
    return f
def field(p): return solid(p[:, 0], p[:, 1], p[:, 2])
def grad(p):
    e = 1.5e-3; g = np.stack([field(p+d)-field(p-d) for d in np.eye(3)*e], 1); return g/(2*e)
def normal(p): g = grad(p); return g/np.maximum(np.linalg.norm(g, axis=1, keepdims=True), 1e-9)
def onto(p, n=5):
    for _ in range(n): g = grad(p); p = p-np.clip(field(p)/np.maximum((g*g).sum(1), .05), -.02, .02)[:, None]*g
    return p

# ---------- meshes as (points, triangles)
def compact(V, F): u, i = np.unique(F, return_inverse=True); return V[u], i.reshape(-1, 3)
def cut(M, fn, h=.02):
    """The part of a mesh where fn(points) <= 0. Points that all but lie on the line move onto it."""
    V, F = M
    if not len(F): return M
    V = V.copy(); d = fn(V); near = np.abs(d) < .22*h
    if near.any():
        q = V[near]; e = 1e-3; g = np.stack([(fn(q+a)-fn(q-a))/(2*e) for a in np.eye(3)*e], 1); n = normal(q); g -= (g*n).sum(1, keepdims=True)*n
        L = (g*g).sum(1); ok = L > .2; mv = np.where(ok, d[near]/np.maximum(L, .2), 0)[:, None]*g; lock = np.abs(q[:, 0]) < 1e-7; mv[lock, 0] = 0; V[near] = q-mv; dn = d[near]; dn[ok] = 0; d[near] = dn
    s = np.where(d > 0, 1, np.where(d < 0, -1, 0)); fs = s[F]; keep = fs.max(1) <= 0; keep &= fs.min(1) < 0; cross = (fs.max(1) > 0) & (fs.min(1) < 0)
    out = [F[keep]]; new = []; base = len(V); C = F[cross]
    if len(C):
        E = np.vstack([C[:, [0, 1]], C[:, [1, 2]], C[:, [2, 0]]]); E = E[s[E[:, 0]]*s[E[:, 1]] < 0]; E = np.unique(np.sort(E, 1), axis=0)
        a, b = V[E[:, 0]], V[E[:, 1]]; lo, hi = np.zeros(len(E)), np.ones(len(E)); da = d[E[:, 0]]
        for _ in range(18): t = (lo+hi)/2; m = fn(a+(b-a)*t[:, None]); same = (m > 0) == (da > 0); lo = np.where(same, t, lo); hi = np.where(same, hi, t)
        P = a+(b-a)*((lo+hi)/2)[:, None]; V = np.vstack([V, P]); at = {(int(i), int(j)): base+k for k, (i, j) in enumerate(E)}
        for t in C:
            poly = []
            for k in range(3):
                i, j = int(t[k]), int(t[(k+1) % 3])
                if s[i] <= 0: poly.append(i)
                if s[i]*s[j] < 0: poly.append(at[(min(i, j), max(i, j))])
            new += [(poly[0], poly[k], poly[k+1]) for k in range(1, len(poly)-1)]
    if new: out.append(np.array(new))
    F = np.vstack(out); F = F[(F[:, 0] != F[:, 1]) & (F[:, 1] != F[:, 2]) & (F[:, 0] != F[:, 2])]
    return compact(V, F)
def build(h=.02):
    ax = [np.arange(-3*h, 1.02, h), np.arange(-2.34, 2.35, h), np.arange(.10, 1.56, h)]; X, Y, Z = np.meshgrid(*ax, indexing="ij")
    A = np.clip(solid(X, Y, Z), -4*h, 4*h).astype(np.float32); g = openvdb.FloatGrid(4*h); g.copyFromArray(A)
    P, T, Q = g.convertToPolygons(0.0, 0.0); P = np.array(P, float)*h+[a[0] for a in ax]; Q = np.array(Q, int); F = np.vstack([np.array(T, int).reshape(-1, 3), Q[:, [0, 1, 2]], Q[:, [0, 2, 3]]])
    n = np.cross(P[F[:, 1]]-P[F[:, 0]], P[F[:, 2]]-P[F[:, 0]]); c = P[F].mean(1)
    if (n*normal(c)).sum() < 0: F = F[:, ::-1]
    P = onto(P); M = cut((P, F), lambda p: -p[:, 0], h); V = M[0]; V[np.abs(V[:, 0]) < 2e-3, 0] = 0; return V, M[1]
def rims(F):
    """Edges used once, in the direction of their face."""
    E = np.vstack([F[:, [0, 1]], F[:, [1, 2]], F[:, [2, 0]]]); k = np.sort(E, 1); _, i, c = np.unique(k, axis=0, return_inverse=True, return_counts=True); return E[c[i.reshape(-1)] == 1]
def thin(M, ratio):
    if ratio >= 1 or len(M[1]) < 40: return M
    me = bpy.data.meshes.new("t"); me.from_pydata(M[0].tolist(), [], M[1].tolist()); o = bpy.data.objects.new("t", me); bpy.context.scene.collection.objects.link(o)
    m = o.modifiers.new("d", "DECIMATE"); m.ratio = ratio; m.use_collapse_triangulate = True; e = o.evaluated_get(bpy.context.evaluated_depsgraph_get()).data
    V = np.empty(len(e.vertices)*3); e.vertices.foreach_get("co", V); F = np.array([tuple(p.vertices) for p in e.polygons]); V = V.reshape(-1, 3)
    bpy.data.objects.remove(o); bpy.data.meshes.remove(me); V[np.abs(V[:, 0]) < 3e-3, 0] = 0; return compact(V, F)
def poly2(pts):
    """Signed distance to a closed outline in a plane, negative inside."""
    P = np.array(pts, float); Q = np.roll(P, -1, 0)
    def f(a, b):
        a, b = np.asarray(a, float), np.asarray(b, float); d = np.full(a.shape, 1e9); w = np.zeros(a.shape, bool)
        for (px, py), (qx, qy) in zip(P, Q):
            ex, ey = qx-px, qy-py; t = np.clip(((a-px)*ex+(b-py)*ey)/(ex*ex+ey*ey), 0, 1); d = np.minimum(d, np.hypot(a-px-ex*t, b-py-ey*t))
            if qy != py: w ^= ((py > b) != (qy > b)) & (a < ex*(b-py)/(qy-py)+px)
        return np.where(w, -d, d)
    return f
def soft(pts, r=.03, n=5):
    """The outline with its corners rounded; `r` may be a list, one a corner."""
    out = []; P = [np.array(p, float) for p in pts]
    for i, b in enumerate(P):
        k = r[i] if isinstance(r, (list, tuple)) else r; a, c = P[i-1], P[(i+1) % len(P)]; u, w = a-b, c-b; U, W_ = np.linalg.norm(u), np.linalg.norm(w); k = min(k, U*.45, W_*.45)
        if k < 1e-4: out.append(tuple(b)); continue
        A, B = b+u/U*k, b+w/W_*k
        for j in range(n+1): t = j/n; out.append(tuple(A*(1-t)**2+b*2*t*(1-t)+B*t*t))
    return out
