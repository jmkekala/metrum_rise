# SPDX-License-Identifier: GPL-3.0-or-later
"""Implicit shapes on numpy arrays of points (n,3): negative inside. Smooth unions, projection, relaxing."""
import numpy as np
A = np.array
def smin(a, b, k):
    h = np.maximum(k-np.abs(a-b), 0)/k; return np.minimum(a, b)-h*h*k*.25
def smax(a, b, k): return -smin(-a, -b, k)
def ell(p, c, r, turn=None):
    q = p-A(c, float)
    if turn is not None: q = q@turn
    r = A(r, float); k0 = np.linalg.norm(q/r, axis=1); k1 = np.linalg.norm(q/(r*r), axis=1)+1e-9
    return k0*(k0-1)/k1
def cap(p, a, b, ra, rb=None):
    rb = ra if rb is None else rb; a, b = A(a, float), A(b, float); d = b-a
    t = np.clip(((p-a)@d)/(d@d), 0, 1); return np.linalg.norm(p-a-t[:, None]*d, axis=1)-(ra+(rb-ra)*t)
def curve(p, pts, rs, k=None):
    f = None
    for i in range(len(pts)-1):
        g = cap(p, pts[i], pts[i+1], rs[i], rs[i+1]); f = g if f is None else (np.minimum(f, g) if k is None else smin(f, g, k))
    return f
def mir(p): q = p.copy(); q[:, 0] = np.abs(q[:, 0]); return q
def sst(a, b, x): t = np.clip((x-a)/(b-a), 0, 1); return t*t*(3-2*t)
def table(T, z):
    """Smooth (monotone-ish Catmull) interpolation of rows (z, v1, v2, ...) at heights z."""
    T = A(sorted(T), float); Z = T[:, 0]; V = T[:, 1:]; z = np.clip(z, Z[0], Z[-1]); i = np.clip(np.searchsorted(Z, z)-1, 0, len(Z)-2)
    h = (Z[i+1]-Z[i]); t = (z-Z[i])/h
    s = np.zeros_like(V); d = np.diff(V, axis=0)/np.diff(Z)[:, None]
    s[1:-1] = np.where(d[1:]*d[:-1] > 0, 2*d[1:]*d[:-1]/np.where(np.abs(d[1:]+d[:-1]) < 1e-12, 1, d[1:]+d[:-1]), 0); s[0] = d[0]; s[-1] = d[-1]
    t = t[:, None]; h = h[:, None]
    return (V[i]*(2*t**3-3*t*t+1)+s[i]*h*(t**3-2*t*t+t)+V[i+1]*(-2*t**3+3*t*t)+s[i+1]*h*(t**3-t*t))
def column(p, T, e=2.0):
    """Upright loft: rows (z, cx, cy, rx, r front, r back); e the roundness of the section (2 ellipse, more: squarer)."""
    v = table(T, p[:, 2]); x = p[:, 0]-v[:, 0]; y = p[:, 1]-v[:, 1]; ry = np.where(y < 0, v[:, 3], v[:, 4]); rx = v[:, 2]
    k = (np.abs(x/rx)**e+np.abs(y/ry)**e)**(1/e); f = (k-1)*np.minimum(rx, ry)
    z = p[:, 2]; Z = [r[0] for r in T]; out = np.maximum(np.maximum(min(Z)-z, z-max(Z)), 0); return np.where(out > 0, np.sqrt(np.maximum(f, 0)**2+out**2), f)
def grad(f, p, h=4e-4):
    g = np.stack([f(p+A(d)*h)-f(p-A(d)*h) for d in ((1, 0, 0), (0, 1, 0), (0, 0, 1))], 1)/(2*h); return g
def project(f, p, it=6, off=0., most=.02):
    p = p.copy()
    for _ in range(it):
        g = grad(f, p); s = (f(p)-off)/np.maximum((g*g).sum(1), .05); s = np.clip(s, -most, most); p -= g*s[:, None]
    return p
def neighbours(n, faces):
    e = set()
    for q in faces:
        for a, b in zip(q, q[1:]+q[:1]): e.add((min(a, b), max(a, b)))
    return A(sorted(e))
def relax(f, p, faces, fixed, it=12, w=.5, slide=None, off=0.):
    """Even the grid out along the surface; `fixed` 1 stays, 0 moves freely."""
    E = neighbours(len(p), faces); n = np.bincount(E.ravel(), minlength=len(p)); m = (1-A(fixed, float))[:, None]*w
    for _ in range(it):
        s = np.zeros_like(p)
        for a, b in ((0, 1), (1, 0)): np.add.at(s, E[:, a], p[E[:, b]])
        d = s/np.maximum(n, 1)[:, None]-p; g = grad(f, p); g /= np.maximum(np.linalg.norm(g, axis=1), 1e-6)[:, None]
        q = p+(d-g*(d*g).sum(1)[:, None])*m; r = project(f, q, 2, off); p = np.where(m > 0, r, p)
    return p
