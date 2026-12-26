# SPDX-License-Identifier: GPL-3.0-or-later
"""Outer surfaces as smooth functions, and the tools that cut panels out of them (from the estate's).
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

# ---------- the shape in hand: truck.py gives the function and its bounds
SHAPE = [None, None]
def use(fn, box): SHAPE[:] = [fn, box]
def solid(x, y, z): return SHAPE[0](x, y, z)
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
    x1, y0, y1, z0, z1 = SHAPE[1]; ax = [np.arange(-3*h, x1+3*h, h), np.arange(y0-3*h, y1+3*h, h), np.arange(z0-3*h, z1+3*h, h)]; X, Y, Z = np.meshgrid(*ax, indexing="ij")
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
