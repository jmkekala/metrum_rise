# SPDX-License-Identifier: GPL-3.0-or-later
"""The people as the city's crowd draws them: the same bodies and clothes thinned to about 900 points,
each piece by itself so that a face or a hand keeps its share. Used by export_crowd.py."""
import bpy, numpy as np
import people as PP; from people import SI, BONES
A = np.array
# metres a walk cycle covers (movement.rs WALK_PHASE_CYCLES_PER_METER)
STRIDE = 1.5
WHO = [("man", "jacket", "short", STRIDE), ("man", "hoodie", "messy", STRIDE), ("woman", "coat", "tail", STRIDE), ("woman", "skirt", "bob", STRIDE)]
SHOE = dict(man=1., woman=.93, child=.8)
def pieces(p):
    """The figure's connected pieces: a label for each face."""
    n = len(p.P); E = A([(a, c) for q in p.F for a, c in zip(q, list(q[1:])+[q[0]])]); lab = np.arange(n)
    while True:
        k = lab.copy(); np.minimum.at(k, E[:, 0], lab[E[:, 1]]); np.minimum.at(k, E[:, 1], lab[E[:, 0]])
        if (k == lab).all(): return lab, lab[[q[0] for q in p.F]]
        lab = k
def budget(p, slots, P, count):
    """Triangles for one piece; 0 leaves it out."""
    s = np.bincount(slots, minlength=16).argmax(); z, x = P[:, 2], np.abs(P[:, 0])
    if s == SI["skin"]: return 300 if len(P) > 500 else 38 if x.min() > .30 and count > 100 else 0 if x.min() > .30 else 12
    if s in (SI["white"], SI["iris"], SI["pupil"]): return 10
    if s == SI["hair"]: return 0 if count < 60 else 110 if count > 250 else 30
    if s == SI["shoes"] or s == SI["sole"]: return 42
    if s == SI["trousers"]: return 230 if count > 900 else 170 if count > 400 else 60
    if s == SI["layer"]: return 20
    return 500 if count > 1500 else 48 if count > 150 else 0
def figure(who, outfit, hair):
    b = PP.BODIES[who](); b.size_shoe = SHOE[who]; p = PP.Person(b, PP.OUTFIT[who](b, outfit), hair); lab, fl = pieces(p); inner = set(p.inn); V, F, S, C, W = [], [], [], [], []; n = 0
    for l in np.unique(fl):
        fi = [i for i in np.where(fl == l)[0]]
        if all(i in inner for i in fi): continue
        vi = np.where(lab == l)[0]; at = {int(v): k for k, v in enumerate(vi)}; P = p.P[vi]; sl = p.S[fi]; want = budget(p, sl, P, len(fi))
        if not want: continue
        me = bpy.data.meshes.new("piece"); me.from_pydata([tuple(map(float, v)) for v in P], [], [tuple(at[int(v)] for v in p.F[i]) for i in fi]); me.update(); ob = bpy.data.objects.new("piece", me); bpy.context.scene.collection.objects.link(ob)
        m = ob.modifiers.new("t", "TRIANGULATE"); d = ob.modifiers.new("d", "DECIMATE"); have = sum(len(p.F[i])-2 for i in fi); d.ratio = min(1., want/have); d.use_symmetry = bool(abs(P[:, 0].mean()) < .01); d.symmetry_axis = "X"
        ev = ob.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh(); Q = A([v.co[:] for v in ev.vertices]); T = [tuple(t.vertices) for t in ev.polygons]
        if np.bincount(sl).argmax() == SI["trousers"]:                     # the waist well inside the top: thinned cloth no longer nests closely
            k = np.clip((Q[:, 2]/b.SH[2]*1.404-.885)/.03, 0, 1)[:, None]; Q[:, :2] *= 1-.09*k
        # slot, tint and weights from the nearest places of the full figure
        near = lambda q, k: np.argpartition(((P-q)**2).sum(1), k)[:k]
        cen = A([P[[at[int(v)] for v in p.F[i]]].mean(0) for i in fi]); ts = [int(sl[((cen-Q[list(t)].mean(0))**2).sum(1).argmin()]) for t in T]; w = np.zeros((len(Q), len(BONES))); c = np.zeros((len(Q), 3))
        for k, q in enumerate(Q): j = near(q, 4); g = 1/(((P[j]-q)**2).sum(1)+1e-6); g /= g.sum(); w[k] = g@p.W[vi[j]]; c[k] = g@p.C[vi[j]]
        V.append(Q); F += [tuple(i+n for i in t) for t in T]; S += ts; C.append(c); W.append(w); n += len(Q); bpy.data.objects.remove(ob)
    V, W = np.concatenate(V), np.concatenate(W); return b, V, F, A(S), np.concatenate(C), W/W.sum(1, keepdims=True)
