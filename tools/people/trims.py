# SPDX-License-Identifier: GPL-3.0-or-later
"""Lets what is laid on a jacket (bands, letters, badge, zip) fly with the cloth under it.

The wind moves a vertex along its normal by how loose it hangs (person_near.gdshader), so a trim with
values of its own sinks into the cloth. export.py runs this on every glb; alone, numpy is enough:

    python3 tools/people/trims.py godot/assets/models/people/*.glb
"""
import json, struct, sys
import numpy as np
CLOTH, TRIMS, NEAR = 1, (10, 11), .025
TYPES = {5126: "<f4", 5123: "<u2", 5125: "<u4"}; WIDE = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}


def nearest(p, A, B, C):
    """The barycentric weights of the point nearest `p` on each triangle, and its distance."""
    ab, ac, ap = B-A, C-A, p-A
    d00, d01, d11 = (ab*ab).sum(1), (ab*ac).sum(1), (ac*ac).sum(1); d20, d21 = (ap*ab).sum(1), (ap*ac).sum(1)
    den = np.maximum(d00*d11-d01*d01, 1e-18); v, w = (d11*d20-d01*d21)/den, (d00*d21-d01*d20)/den
    best = np.stack([1-v-w, v, w], 1); far = np.where((best >= 0).all(1), np.linalg.norm(p-(A+ab*v[:, None]+ac*w[:, None]), axis=1), np.inf)
    for i, (P, Q) in enumerate(((A, B), (B, C), (C, A))):
        e = Q-P; t = np.clip(((p-P)*e).sum(1)/np.maximum((e*e).sum(1), 1e-18), 0, 1); d = np.linalg.norm(p-(P+e*t[:, None]), axis=1)
        k = d < far; far = np.where(k, d, far); b = np.zeros_like(best); b[:, i] = 1-t; b[:, (i+1) % 3] = t; best[k] = b[k]
    return best, far


def lay(path):
    """Gives the trims of the glb at `path` the looseness and the normals of the cloth. Returns how many vertices."""
    raw = bytearray(open(path, "rb").read()); n = struct.unpack_from("<I", raw, 12)[0]; doc = json.loads(raw[20:20+n]); start = 28+n
    def view(i):
        a = doc["accessors"][i]; v = doc["bufferViews"][a["bufferView"]]; t = np.dtype(TYPES[a["componentType"]]); c = WIDE[a["type"]]
        return np.ndarray((a["count"], c), t, raw, start+v.get("byteOffset", 0)+a.get("byteOffset", 0), (v.get("byteStride", t.itemsize*c), t.itemsize))
    prim, = doc["meshes"][0]["primitives"]; at = prim["attributes"]; P, N, U = (view(at[k]) for k in ("POSITION", "NORMAL", "TEXCOORD_0"))
    slot = (U[:, 0]*16).astype(int); T = view(prim["indices"]).reshape(-1, 3); T = T[(slot[T] == CLOTH).all(1)]
    # Not the hem's underside.
    T = T[(np.abs(N[T][:, :, 1]) < .9).all(1)]; A, B, C = (P[T[:, k]].astype(float) for k in range(3)); done = 0
    for i in np.where(np.isin(slot, TRIMS))[0]:
        w, far = nearest(P[i].astype(float), A, B, C); k = int(far.argmin())
        if far[k] > NEAR: continue
        m = w[k]@N[T[k]]; U[i, 1] = w[k]@U[T[k], 1]; N[i] = m/np.linalg.norm(m); done += 1
    open(path, "wb").write(raw); return done


if __name__ == "__main__":
    for path in sys.argv[1:]: print(path, lay(path))
