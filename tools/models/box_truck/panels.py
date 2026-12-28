# SPDX-License-Identifier: GPL-3.0-or-later
"""Panels cut out of a shape's surface, with thickness, bent rims, mouldings and pockets (from the estate's)."""
import sys, os
from kit import *
from surface import *
import numpy as np
from kit import V as Vec
from mathutils import Vector as Vec
dark = mat("seal_dark", (9, 9, 10), .9); seal = mat("seal", (16, 16, 17), .8)
COUNT = {}; DOOR_NAMES = dict(cab="cab_door_%s", glass="cab_door_glass_%s")
# ---------- objects from arrays, with the surface's own normals
class Skin:
    def __init__(s, name): s.name, s.V, s.F, s.N, s.M, s.mats, s.k, s.sides, s.D, s.stay, s.force, s.door = name, [], [], [], [], [], 0, (1, -1), [], False, None, None
    def add(s, V, F, N, m, both=True):
        if not len(F): return
        fr = sys._getframe(1); fr = fr.f_back if fr.f_code.co_name != '<module>' else fr; COUNT[fr.f_lineno] = COUNT.get(fr.f_lineno, 0)+len(F)*(len(s.sides) if both else 1)
        for sg in s.sides if both else (1,):               # a pair of materials: the driver's side, the other side
            q_ = m if not isinstance(m, tuple) else m[0 if sg > 0 else 1]
            if q_ not in s.mats: s.mats.append(q_)
            q = np.array([sg, 1, 1]); s.V.append(V*q); s.F.append((F if sg > 0 else F[:, ::-1])+s.k); s.N.append(N*q); s.M += [s.mats.index(q_)]*len(F); s.k += len(V); s.D.append(np.full(len(F), sg*s.force) if s.force is not None else np.where(s.door(V[F].mean(1)) < 0, sg, 0) if s.door and not s.stay else np.zeros(len(F), int))
    def done(s):
        V, F, N = map(np.vstack, (s.V, s.F, s.N)); M_, D = np.array(s.M), np.concatenate(s.D)
        for d, nm in ((0, s.name), (1, DOOR_NAMES.get(s.name, "%s") % "left"), (-1, DOOR_NAMES.get(s.name, "%s") % "right")):
            G = F[D == d]
            if not len(G): continue
            used, G = np.unique(G, return_inverse=True); G = G.reshape(-1, 3); me = bpy.data.meshes.new(nm); me.from_pydata(V[used].tolist(), [], G.tolist())
            for m in s.mats: me.materials.append(m)
            me.polygons.foreach_set("material_index", M_[D == d]); me.polygons.foreach_set("use_smooth", [True]*len(G)); me.update(); me.normals_split_custom_set_from_vertices(N[used].tolist())
            assert len(me.polygons) == len(G), nm
            o = bpy.data.objects.new(nm, me); bpy.context.scene.collection.objects.link(o); OBJ.append(o)
def flange(V, F, N, a, b, tuck=0.0):
    """Walls round the edge of a piece from depth `a` to `b` below the surface; `tuck` leans them under."""
    E = rims(F); E = E[~((np.abs(V[E]) [:, :, 0] < 1e-6).all(1))]
    if not len(E): return np.zeros((0, 3)), np.zeros((0, 3), int), np.zeros((0, 3))
    p, q = V[E[:, 0]], V[E[:, 1]]; n0, n1 = N[E[:, 0]], N[E[:, 1]]; out = np.cross(q-p, (n0+n1)/2); out /= np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-9)
    # one wall normal a corner of the outline, so that the edge shades as a bend
    acc = np.zeros_like(V); np.add.at(acc, E[:, 0], out); np.add.at(acc, E[:, 1], out); acc /= np.maximum(np.linalg.norm(acc, axis=1, keepdims=True), 1e-9)
    w0, w1 = acc[E[:, 0]], acc[E[:, 1]]; n = len(E); W = np.vstack([p-n0*a, q-n1*a, q-n1*b-w1*tuck, p-n0*b-w0*tuck]); i = np.arange(n); G = np.vstack([np.stack([i+n, i, i+3*n], 1), np.stack([i+n, i+3*n, i+2*n], 1)])
    return W, G, np.vstack([w0, w1, w1, w0])
def whole(M, least=.0080):
    """`M` without its islands smaller than `least` square metres."""
    V, F = M[0], M[1]; key = np.unique(np.round(V, 5), axis=0, return_inverse=True)[1].ravel(); c = np.arange(key.max()+1); T = key[F]
    while True:
        low = c[T].min(1); n = c.copy(); [np.minimum.at(n, T[:, k], low) for k in range(3)]
        if (n == c).all(): break
        c = n
    a = np.linalg.norm(np.cross(V[F[:, 1]]-V[F[:, 0]], V[F[:, 2]]-V[F[:, 0]]), axis=1)/2; area = np.bincount(c[T[:, 0]], a, len(c)); keep = area[c[T[:, 0]]] >= least
    if keep.all(): return M
    print("ISLANDS dropped", len(set(c[T[:, 0]][~keep])), "area cm2", round(1e4*a[~keep].sum(), 1)); used, G = np.unique(F[keep], return_inverse=True); return (V[used], G.reshape(-1, 3))+tuple(M[2:])
class Sheet:
    """A piece of the body's surface."""
    def __init__(s, M): s.M = M
    def split(s, fn, gap=.0042):
        a = Sheet(cut(s.M, lambda p: fn(p)+gap)); s.M = cut(s.M, lambda p: gap-fn(p)); return a
    def inside(s, fn): return Sheet(cut(s.M, fn))
    def put(s, obj, m, ratio=.3, lift=0.0, thick=.018, wall=None, back=None, round_=.0025):
        V, F = thin(s.M, ratio); N = normal(V); V = V+N*lift
        if round_ and thick:                                # the rim folds in: a bright line along each joint
            E = rims(F); E = E[~((np.abs(V[E])[:, :, 0] < 1e-6).all(1))]; w = np.unique(E); W, G, Q = flange(V, F, N, 0, round_, -round_*.8)
            if len(G): h = len(Q)//4; mid = .55; ns = np.vstack([N[E[:, 0]], N[E[:, 1]]]); Q = np.vstack([ns, Q[2*h:]*.8+np.vstack([N[E[:, 1]], N[E[:, 0]]])*.35]); Q /= np.linalg.norm(Q, axis=1, keepdims=True); obj.add(W, G, Q, m)
        obj.add(V, F, N, m)
        if thick: W, G, Q = flange(V, F, N, round_, thick); W, G, Q = (shiftrim(V, F, N, round_, thick)) if round_ else (W, G, Q); obj.add(W, G, Q, wall or (dark if m.name == 'paint_car' else m))
        if back: obj.add(V-N*thick, F[:, ::-1], -N, back)
        return s
def shiftrim(V, F, N, r, t):
    W, G, Q = flange(V, F, N, r, t); return W+Q*r*.8, G, Q
def finer(M, fn, n=1, margin=.03):
    V, F = cut(M, grown(fn, margin))
    for _ in range(n):
        E = np.sort(np.vstack([F[:, [0, 1]], F[:, [1, 2]], F[:, [2, 0]]]), 1); E, i = np.unique(E, axis=0, return_inverse=True); i = i.reshape(-1); k = len(F); a, b, c = len(V)+i[:k], len(V)+i[k:2*k], len(V)+i[2*k:]
        mid = (V[E[:, 0]]+V[E[:, 1]])/2; c0 = np.abs(mid[:, 0]) < 1e-7; mid = onto(mid, 2); mid[c0, 0] = 0; V = np.vstack([V, mid]); F = np.vstack([np.stack(q, 1) for q in ((F[:, 0], a, c), (F[:, 1], b, a), (F[:, 2], c, b), (a, b, c))])
    return V, F
def pad(obj, src, fn, m, up=.012, ratio=.35, bev=.006, below=.004, fine=0):
    """A moulding that stands on the surface inside fn <= 0, its edge rounded."""
    if fine: src = finer(src, fn, fine)
    """A moulding that stands on the surface inside fn <= 0, its edge rounded."""
    V, F = thin(cut(src, lambda p: fn(p)+bev), ratio)
    if not len(F): return
    N = normal(V); E = rims(F); obj.add(V+N*up, F, N, m); rows = [(up, 0, 0), (up-.3*bev, .7*bev, .75), (up-bev, bev, 1.45), (-below, bev, 1.57)]
    E = E[~((np.abs(V[E])[:, :, 0] < 1e-6).all(1))]; p, q = V[E[:, 0]], V[E[:, 1]]; n0, n1 = N[E[:, 0]], N[E[:, 1]]; out = np.cross(q-p, n0+n1); out /= np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-9)
    acc = np.zeros_like(V); np.add.at(acc, E[:, 0], out); np.add.at(acc, E[:, 1], out); acc /= np.maximum(np.linalg.norm(acc, axis=1, keepdims=True), 1e-9); w0, w1 = acc[E[:, 0]], acc[E[:, 1]]; k = len(E); i = np.arange(k)
    for (h0, o0, a0), (h1, o1, a1) in zip(rows, rows[1:]):
        W = np.vstack([p+n0*h0+w0*o0, q+n1*h0+w1*o0, q+n1*h1+w1*o1, p+n0*h1+w0*o1]); Q = np.vstack([n0*math.cos(a0)+w0*math.sin(a0), n1*math.cos(a0)+w1*math.sin(a0), n1*math.cos(a1)+w1*math.sin(a1), n0*math.cos(a1)+w0*math.sin(a1)])
        obj.add(W, np.vstack([np.stack([i+k, i, i+3*k], 1), np.stack([i+k, i+3*k, i+2*k], 1)]), Q, m)
def line(obj, fn, m, w=.004, up=.002, ratio=.3, only=None, src=None):
    """A thin bead that follows the edge fn = 0."""
    M = src; V, F = thin(cut(M, fn), ratio); N = normal(V); E = rims(F); E = E[~((np.abs(V[E])[:, :, 0] < 1e-6).all(1))]
    p, q = V[E[:, 0]], V[E[:, 1]]; out = np.cross(q-p, N[E[:, 0]]+N[E[:, 1]]); out /= np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-9); acc = np.zeros_like(V); np.add.at(acc, E[:, 0], out); np.add.at(acc, E[:, 1], out); acc /= np.maximum(np.linalg.norm(acc, axis=1, keepdims=True), 1e-9)
    if only: k = (only(p) <= 0) & (only(q) <= 0); E = E[k]; p, q = p[k], q[k]
    n0, n1, w0, w1 = N[E[:, 0]], N[E[:, 1]], acc[E[:, 0]], acc[E[:, 1]]; k = len(E); i = np.arange(k); rows = [(-w, -.003, -1.3), (-w*.55, up, -.4), (w*.55, up, .4), (w, -.003, 1.3)]
    for (o0, h0, a0), (o1, h1, a1) in zip(rows, rows[1:]):
        W = np.vstack([p+n0*h0+w0*o0, q+n1*h0+w1*o0, q+n1*h1+w1*o1, p+n0*h1+w0*o1]); Q = np.vstack([n0*math.cos(a0)+w0*math.sin(a0), n1*math.cos(a0)+w1*math.sin(a0), n1*math.cos(a1)+w1*math.sin(a1), n0*math.cos(a1)+w0*math.sin(a1)]); obj.add(W, np.vstack([np.stack([i+k, i, i+3*k], 1), np.stack([i+k, i+3*k, i+2*k], 1)]), Q, m)
def strip(obj, V, F, N, o0, o1, depth, m, outward=False):
    """A flat strip along the edge of a piece, `depth` below the surface; it faces inward unless told otherwise."""
    E = rims(F); E = E[~((np.abs(V[E])[:, :, 0] < 1e-6).all(1))]; p, q = V[E[:, 0]], V[E[:, 1]]; n0, n1 = N[E[:, 0]], N[E[:, 1]]
    out = np.cross(q-p, n0+n1); out /= np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-9)
    acc = np.zeros_like(V); np.add.at(acc, E[:, 0], out); np.add.at(acc, E[:, 1], out); acc /= np.maximum(np.linalg.norm(acc, axis=1, keepdims=True), 1e-9)
    w0, w1 = acc[E[:, 0]], acc[E[:, 1]]; n = len(E); i = np.arange(n)
    W = np.vstack([p-n0*depth+w0*o0, q-n1*depth+w1*o0, q-n1*depth+w1*o1, p-n0*depth+w0*o1])
    G = np.vstack([np.stack([i, i+n, i+2*n], 1), np.stack([i, i+2*n, i+3*n], 1)]); Q = np.vstack([n0, n1, n1, n0]); obj.add(W, G[:, ::-1] if outward else G, Q if outward else -Q, m)
def pocket(obj, src, fn, depth, wall, floor, ratio=.4, lean=0.0):
    """A recess: walls that look into it and a floor `depth` below the surface."""
    V, F = thin(cut(src, fn), ratio); N = normal(V); W, G, Q = flange(V, F, N, 0, depth, lean); obj.add(W, G[:, ::-1], -Q, wall)
    if floor: obj.add(V-N*depth, F, N, floor)
X, Y, Z = 0, 1, 2
def yz(pts, r=.02): f = poly2(soft(pts, r)); return lambda p: np.where(p[:, 0] > .30, f(p[:, 1], p[:, 2]), 1.0)
def xz(pts, r=.02): f = poly2(soft(pts, r)); return lambda p: np.where(p[:, 1] < -3.0, f(np.abs(p[:, 0]), p[:, 2]), 1.0)          # on the front
def both(*fs): return lambda p: np.maximum.reduce([f(p) for f in fs])
def either(*fs): return lambda p: np.minimum.reduce([f(p) for f in fs])
def neg(f): return lambda p: -f(p)
def grown(f, d): return lambda p: f(p)-d

