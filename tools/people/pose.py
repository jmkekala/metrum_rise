# SPDX-License-Identifier: GPL-3.0-or-later
"""Poses by plain linear skinning, and the game's way of adding the body shapes on top."""
from body import *
def rot(ax, deg):
    a = unit(ax); t = np.radians(deg); K = A([[0, -a[2], a[1]], [a[2], 0, -a[0]], [-a[1], a[0], 0]]); return np.eye(3)+np.sin(t)*K+(1-np.cos(t))*K@K
X, Y, Z = (1, 0, 0), (0, 1, 0), (0, 0, 1)
def matrices(b, R, move=(0, 0, 0)):
    J = joints(b); M = {}
    for n in BONES:
        r = R.get(n, np.eye(3)); r = r if isinstance(r, np.ndarray) else chain(r); p = PARENT.get(n)
        if p is None: M[n] = (r, J[n]+A(move)-r@J[n])
        else: Rp, tp = M[p]; Q = Rp@r; M[n] = (Q, Rp@J[n]+tp-Q@J[n])
    return M
def chain(l):
    r = np.eye(3)
    for ax, d in l: r = rot(ax, d)@r
    return r
def skin(b, P, W, R, move=(0, 0, 0)):
    M = matrices(b, R, move); o = np.zeros_like(P)
    for i, n in enumerate(BONES):
        w = W[:, i]
        if w.any(): o += w[:, None]*(P@M[n][0].T+M[n][1])
    return o
def side(d, n, l): return {n+".L": l, n+".R": [(ax, -g if ax in (Y, Z) else g) for ax, g in l]}
def hang(b, down=24, fwd=0, bend=8):
    """Arms from the rest's spread to hanging. A turn about +y takes the left arm (+x, down) inward; about x negative: forward."""
    return side(b, "arm", [(Y, down), (X, -fwd)]) | side(b, "fore", [(X, -bend)])
# forward is -y; a leg's or arm's swing forward is a turn about x by a negative angle
def poses(b):
    P = {}
    st = hang(b, 19, -2, 10); P["stand"] = (st | side(b, "clav", [(Y, 7)]) | {"head": [(Z, 8)], "hips": [(Y, 0)], "arm.R": [(Y, -19), (X, -4)], "fore.R": [(X, -16)]} | {"thigh.L": [(Y, 3)], "thigh.R": [(Y, -3)], "foot.L": [(Y, -3)], "foot.R": [(Y, 3)]}, (0, 0, 0))
    P["contact"] = ({**side(b, "clav", [(Y, 6)]), "hips": [(Z, -5)], "chest": [(Z, 9)], "head": [(Z, -4)], "spine": [(X, 2.)], "arm.L": [(Y, 20), (X, 26)], "fore.L": [(X, -10)], "arm.R": [(Y, -19), (X, -24)], "fore.R": [(X, -26)],
        "thigh.L": [(Y, 4), (X, -25)], "shin.L": [(X, 4)], "foot.L": [(X, -4)], "thigh.R": [(Y, -4), (X, 17)], "shin.R": [(X, 13)], "foot.R": [(X, 12)]}, (0, 0, -.052))
    P["passing"] = ({**side(b, "clav", [(Y, 6)]), "arm.L": [(Y, 20), (X, 2)], "fore.L": [(X, -10)], "arm.R": [(Y, -19), (X, -3)], "fore.R": [(X, -16)], "hips": [(Y, -2)], "spine": [(X, 2)], "thigh.L": [(Y, 4), (X, -2)], "shin.L": [(X, 4)], "foot.L": [(X, -2)], "thigh.R": [(Y, -4), (X, -24)], "shin.R": [(X, 52)], "foot.R": [(X, 8)]}, (0, 0, -.004))
    P["wave"] = (st | {"clav.R": [(Y, 9)], "arm.R": [(Y, 62), (X, -14)], "fore.R": [(Y, 68), (X, -14)], "hand.R": [(Z, -60), (Y, 6)], "fing.R": [(Y, 0)], "head": [(Y, -3), (Z, -6)], "thigh.L": [(Y, 3)], "thigh.R": [(Y, -3)], "foot.L": [(Y, -3)], "foot.R": [(Y, 3)]}, (0, 0, 0))
    s = b.HIP[2]-.46*b.SH[2]/1.404; P["sit"] = ({**side(b, "clav", [(Y, 6)]), "hips": [(X, -6)], "spine": [(X, 6)], "chest": [(X, 5)], "neck": [(X, -3)], "arm.L": [(Y, 22), (X, -24)], "fore.L": [(X, -46), (Z, -14)], "arm.R": [(Y, -22), (X, -24)], "fore.R": [(X, -46), (Z, 14)],
        "thigh.L": [(Y, 1), (X, -78)], "shin.L": [(X, 84)], "foot.L": [(X, 0)], "thigh.R": [(Y, -1), (X, -80)], "shin.R": [(X, 84)], "foot.R": [(X, 2)]}, (0, .0, -s))
    P["reach"] = (P["sit"][0] | {"arm.R": [(Y, -4), (X, -52)], "fore.R": [(X, -28)], "arm.L": [(Y, 20), (X, -30)], "fore.L": [(X, -40)]}, (0, 0, 0))
    P["ache"] = (st | {"arm.L": [(Y, 24), (X, -16)], "fore.L": [(X, -62), (Z, -58)], "arm.R": [(Y, -24), (X, -16)], "fore.R": [(X, -66), (Z, 58)]}, (0, 0, 0))
    P["prop"] = (st | {"arm.L": [(Y, 12), (X, 22)], "fore.L": [(X, -14)], "arm.R": [(Y, -12), (X, 22)], "fore.R": [(X, -14)]}, (0, 0, 0))
    P["rest"] = (st | {"arm.L": [(Y, 24), (X, 2)], "fore.L": [(X, -30), (Z, -50)], "arm.R": [(Y, -26), (X, 4)], "fore.R": [(X, -14)]}, (0, 0, 0))
    return P
