# SPDX-License-Identifier: GPL-3.0-or-later
"""Checks the exported GLBs themselves (numpy only): python check_solar.py"""
import json, os, struct, sys
import numpy as np
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "export")
TYPE = {5121: "u1", 5123: "u2", 5125: "u4", 5126: "f4"}
WIDE = {"SCALAR": 1, "VEC2": 2, "VEC3": 3}

def load(name):
    b = open(os.path.join(OUT, name), "rb").read()
    n = struct.unpack("<I", b[12:16])[0]
    j, data = json.loads(b[20:20 + n]), b[28 + n:]
    assert len(j["nodes"]) == 1 and not {"translation", "rotation", "scale", "matrix"} & set(j["nodes"][0]), "node has a transform"
    assert all("uri" in i and "bufferView" not in i and os.path.exists(os.path.join(OUT, i["uri"])) for i in j["images"])
    prims = j["meshes"][0]["primitives"]
    assert len(prims) == 1 and len(j["materials"]) == 1
    def acc(i):
        a = j["accessors"][i]; v = j["bufferViews"][a["bufferView"]]
        k = WIDE[a["type"]]
        return np.frombuffer(data, "<" + TYPE[a["componentType"]], a["count"] * k, v.get("byteOffset", 0) + a.get("byteOffset", 0)).reshape(-1, k)
    p, at = prims[0], prims[0]["attributes"]
    f = acc(p["indices"]).reshape(-1, 3).astype(int)
    return acc(at["POSITION"]).astype(float), acc(at["NORMAL"]).astype(float), acc(at["TEXCOORD_0"]), f

def parts(v, f):
    """Connected pieces, by corners within 0.01 mm."""
    _, w = np.unique(np.round(v, 5), axis=0, return_inverse=True); w = w.ravel()
    root = np.arange(w.max() + 1)
    def find(i):
        while root[i] != i: root[i] = root[root[i]]; i = root[i]
        return i
    for t in w[f]:
        a = find(t[0]); root[find(t[1])] = a; root[find(t[2])] = find(t[0])
    lab = np.array([find(t[0]) for t in w[f]])
    for q in np.unique(lab): yield np.where(lab == q)[0], w

bad = 0
for name in sorted(q for q in os.listdir(OUT) if q.endswith(".glb")):
    v, n, uv, f = load(name)
    t = v[f]; c = np.cross(t[:, 1] - t[:, 0], t[:, 2] - t[:, 0]); area = np.linalg.norm(c, axis=1) / 2
    flat = (np.einsum("ij,ij->i", c / (2 * area[:, None]), n[f].mean(1)) < .99).sum()
    inward = closed = 0
    for idx, w in parts(v, f):
        e = {}
        for a, b, d in w[f[idx]]:
            for q in ((a, b), (b, d), (d, a)): e[q] = e.get(q, 0) + 1
        shut = all(e.get((b, a), 0) == k for (a, b), k in e.items())
        mid = v[np.unique(f[idx])].mean(0)
        if shut and not name.endswith("lod3.glb"):
            closed += 1
            if np.einsum("ij,ij->", t[idx][:, 0] - mid, c[idx]) <= 0: inward += 1
        else:  # Open pieces are boxes without some sides, or prisms: convex, so every face looks away from the middle.
            inward += (np.einsum("ij,ij->i", t[idx].mean(1) - mid, c[idx]) < -1e-9).sum()
    lo, hi = v.min(0), v.max(0)
    fault = flat + inward + (area < 1e-8).sum() + (uv < 0).sum() + (uv > 1).sum()
    bad += fault
    print(f"{name:32} tris {len(f):4} verts {len(v):5} size {np.round(hi - lo, 3)} x {lo[0]:.3f}..{hi[0]:.3f} y {lo[1]:.3f}..{hi[1]:.3f} z {lo[2]:.3f}..{hi[2]:.3f} closed {closed} inward {inward} normals_off {flat} thin {(area < 1e-8).sum()}")
step = 8 * 1.154
for k in range(4):
    v, *_ = load(f"solar_table_lod{k}.glb")
    print(f"table LOD{k}: at a step of {step:.3f} the next one starts {step + v[:, 0].min() - v[:, 0].max():+.4f} m after this one ends")
v, _, _, f = load("solar_table_lod0.glb")
glass = [v[np.unique(f[i])] for i, _ in parts(v, f)]
glass = [g for g in glass if abs(np.ptp(g[:, 0]) - 1.134) < .001]
x = np.array(sorted({(round(g[:, 0].min(), 4), round(g[:, 0].max(), 4)) for g in glass}))
two = np.vstack([x, x + step])
print("modules", len(glass), "gaps between modules over two tables:", np.unique(np.round(two[1:, 0] - two[:-1, 1], 4)))
purlin = [v[np.unique(f[i])] for i, _ in parts(v, f)]
purlin = [g for g in purlin if np.ptp(g[:, 0]) > 9]
print("purlins", len(purlin), "end at", sorted({(round(g[:, 0].min(), 4), round(g[:, 0].max(), 4)) for g in purlin}))
brace = [g for g in (v[np.unique(f[i])] for i, _ in parts(v, f)) if abs(np.ptp(g[:, 0]) - .04) < .001 and np.ptp(g[:, 1]) > .3]
print("braces", len(brace), "from", round(brace[0][:, 1].min(), 2), "up to", round(brace[0][:, 1].max(), 2), "m above ground")
bad += len(brace) != 3 or brace[0][:, 1].min() < .5
v, _, _, f = load("solar_roof_module_lod0.glb")
print("roof module rail reach", v[:, 0].min(), v[:, 0].max(), "= half a pitch of 1.154")
print("FAULTS", bad); sys.exit(bool(bad))
