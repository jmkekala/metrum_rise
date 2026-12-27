# SPDX-License-Identifier: GPL-3.0-or-later
"""The clips for the game: the legs by two-bone reach from where the feet must stand, the rest by hand-set swings. A cycle starts as the left foot lands."""
from pose import *
def ease01(t): t = np.clip(t, 0, 1); return t*t*(3-2*t)
def cyc(ph, keys):
    """A smooth closed curve through (phase, value) keys."""
    k = sorted(keys); x = A([a for a, _ in k]); y = A([v for _, v in k]); n = len(x); X_ = np.concatenate([x-1, x, x+1]); Y_ = np.tile(y, 3); m = np.gradient(Y_, X_); i = np.searchsorted(X_, ph, "right")-1; h = X_[i+1]-X_[i]; t = (ph-X_[i])/h
    return (2*t**3-3*t**2+1)*Y_[i]+(t**3-2*t**2+t)*h*m[i]+(-2*t**3+3*t**2)*Y_[i+1]+(t**3-t**2)*h*m[i+1]
GAITS = dict(
    run=dict(stance=.30, fore=.44, land=6, off=52, lift=.20, tuck=.34, drop=.055, sink=.0, lean=11, twist=11, arm=(44, 26), elbow=(82, 100), out=11, bob=1.))
def foot(b, g, ph, stride, sd):
    """The ankle's place and the sole's pitch (toe up positive) at this foot's own phase; the ground under it goes back (+y) by `stride` a cycle."""
    S = g["stance"]; an = b.AN*A([sd, 1, 1]); xs = an[0]*.62; L = .285*b.size_shoe; heel = A([0, .060, -an[2]]); tip = A([0, -.190*b.size_shoe, -an[2]+.004]); c = stride*S; y0 = -c*g["fore"]
    def at(t, pitch, z=0.):                                                             # standing at share t of the stance
        p = np.radians(pitch); R = rot(X, -pitch); pv = heel if pitch > 0 else tip; r = R@pv; flat = A([0, y0+c*t, an[2]])
        return flat+pv-r+A([0, 0, z])
    def pitch(t): return g["land"]*(1-ease01(t/.16)) if t < .4 else -g["off"]*np.clip((t-.52)/.48, 0, 1)**1.7
    ph %= 1.
    if ph <= S: t = ph/S; p = at(t, pitch(t)); pt = pitch(t)
    else:
        t = (ph-S)/(1-S); d = .004; a, e = at(1, pitch(1.)), at(0, pitch(0.)); v0 = (a-at(1-d, pitch(1-d)))/(d*S)*(1-S); v1 = (at(d, pitch(d))-e)/(d*S)*(1-S); v0 = v0*A([1, .6, .8]); v1 = v1*A([1, .8, .6])
        p = (2*t**3-3*t**2+1)*a+(t**3-2*t**2+t)*v0+(-2*t**3+3*t**2)*e+(t**3-t**2)*v1; p[2] += g["lift"]*.35*np.sin(np.pi*t)**2+.040*np.exp(-((t-.13)/.10)**2)*ease01(t/.05)+g["tuck"]*np.exp(-((t-.38)/.20)**2)*np.sin(np.pi*t)
        pt = -g["off"]*(1-ease01(t/.62))*(1+.25*np.sin(np.pi*min(t/.5, 1)))+g["land"]*ease01((t-.45)/.5)
    p = A([xs, p[1], p[2]]); return p, pt
def leg(b, Rh, hip_at, ankle, pitch, sd):
    """Global turns of thigh, shin and foot that bring the ankle there, the knee forward."""
    m = A([sd, 1, 1]); hip, kn, an = b.HIP*m, b.KN*m, b.AN*m; u, v = kn-hip, an-kn; l1, l2 = np.linalg.norm(u), np.linalg.norm(v); d = ankle-hip_at; D = min(np.linalg.norm(d), (l1+l2)*.9985); d = unit(d); c = np.clip((l1*l1+D*D-l2*l2)/(2*l1*D), -1, 1); al = np.arccos(c)
    fw = unit(A([sd*.10, -1., 0])-d*(A([sd*.10, -1., 0])@d)); k = l1*(d*np.cos(al)+fw*np.sin(al)); s = d*D-k
    def turn(r, t, pole):
        f0 = unit(A([0, -1., 0])-unit(r)*(-unit(r)[1])); f1 = unit(pole-unit(t)*(pole@unit(t))); B0 = np.stack([unit(r), f0, np.cross(unit(r), f0)], 1); B1 = np.stack([unit(t), f1, np.cross(unit(t), f1)], 1); return B1@B0.T
    return turn(u, k, fw), turn(v, s, fw), rot(Z, sd*5)@rot(X, -pitch)
# A person's normal walk, by gait analysis: the hip's and the knee's bend and the foot's pitch (toe up) in degrees over a leg's cycle from its landing.
HIP = [(0, 26), (.10, 21), (.20, 11.5), (.30, 1.5), (.40, -8.5), (.51, -16), (.60, -10), (.70, 8), (.80, 21), (.90, 27), (.96, 27)]
KNEE = [(0, 4), (.07, 12), (.14, 17), (.22, 15), (.30, 9), (.40, 5), (.50, 11), (.60, 36), (.66, 52), (.72, 61), (.79, 55), (.87, 28), (.94, 6)]
PITCH = [(0, 20), (.05, 9), (.10, 0), (.20, 0), (.36, 0), (.43, -3), (.49, -12), (.55, -32), (.60, -53), (.67, -53), (.76, -27), (.84, 0), (.92, 17), (.97, 21)]
LEAVES, FORE, LIST, SWAY, CLEAR = .60, .405, 3.0, .014, .010
def walk(b, stride, n=32):
    """The normal walk's angles, with the standing foot held to the ground: it rolls over heel and toe, and the swing leads from where it left to where it lands."""
    l1, l2 = np.linalg.norm(b.KN-b.HIP), np.linalg.norm(b.AN-b.KN); base = joints(b)["hips"]; ph = np.arange(n)/n; S = LEAVES; big = stride/(1.78*(l1+l2))    # the angles' own stride
    reach = lambda q: (lambda h, k: A([-(l1*np.sin(h)+l2*np.sin(h-k)), -(l1*np.cos(h)+l2*np.cos(h-k))]))(np.radians(cyc(q % 1., HIP))*big, np.radians(cyc(q % 1., KNEE)))
    heel, tip = A([.060*b.size_shoe, -b.AN[2]]), A([-.183*b.size_shoe, -b.AN[2]+.004])
    def stands(q):                                                                        # the ankle over a foot that goes back with the ground
        pt = float(cyc(q, PITCH)); r = np.radians(pt); pv = heel if pt > 0 else tip; turned = A([pv[0]*np.cos(r)+pv[1]*-np.sin(-r), pv[0]*np.sin(-r)+pv[1]*np.cos(r)]); return A([-stride*S*FORE+stride*q, b.AN[2]+(.037*np.sin(r)**2 if pt < 0 else 0)])+pv-turned     # the toe cap is rounder than one point
    def load(q): return float(np.clip(min(q/(S-.5), (S-q)/(S-.5)), 0, 1)) if q < S else 0.
    knee = lambda q: np.sqrt(l1*l1+l2*l2+2*l1*l2*np.cos(np.radians(cyc(q % 1., KNEE)))); z = []; most = []
    def pelvis(f): tw = 5*np.cos(2*np.pi*f); up = np.sin(2*np.pi*(f-.03)); return tw, up, rot(Z, -tw)@rot(Y, -LIST*up)     # the left hip ahead at 0, and the swinging side lower
    for f in ph:                                                                          # as high as the loaded legs' knees say
        w = [(load(q), stands(q), knee(q), pelvis(f)[2]@(b.HIP*A([sd, 1, 1])-base)) for q, sd in ((f, 1), ((f+.5) % 1., -1)) if q < S]; z.append(sum(k*(p[1]-r[2]+np.sqrt(max(d*d-(p[0]-base[1]-r[1])**2, 0))) for k, p, d, r in w)/sum(k for k, *_ in w)-.003); most.append(min(p[1]-r[2]+np.sqrt(((l1+l2)*.998)**2-(p[0]-base[1]-r[1])**2) for _, p, _, r in w))
    hip = A(z)
    for _ in range(40): F = np.fft.rfft(np.minimum(hip, most)); F[7:] = 0; hip = np.fft.irfft(F, n)      # smooth, and never higher than a standing leg is long
    hip = hip-max((hip-most).max(), 0)-base[2]+b.HIP[2]; at = lambda q: np.interp(q % 1., np.append(ph, 1), np.append(hip, hip[0])); off = lambda q, o: stands(q)-A([0, at(q+o)])-reach(q); out = []
    for f, h in zip(ph, hip):
        tw, up, Rh = pelvis(f); mv = A([SWAY*up, 0, h-b.HIP[2]]); hips = base+mv; R = {"hips": Rh}
        for sd, o, s in ((1, 0., ".L"), (-1, .5, ".R")):
            q = (f+o) % 1.
            if q <= S: p = stands(q)
            else: u = (q-S)/(1-S); k = u*u*(3-2*u); p = reach(q)+A([0, h])+(1-k)*off(S, o)+k*off(0, o)+A([0, CLEAR*np.exp(-((u-.68)/.17)**2)])
            T, S_, Q = leg(b, Rh, hips+Rh@(b.HIP*A([sd, 1, 1])-base), A([sd*b.AN[0]*.70, p[0], p[1]]), float(cyc(q, PITCH)), sd); R["thigh"+s] = Rh.T@T; R["shin"+s] = T.T@S_; R["foot"+s] = S_.T@Q
            sw = -np.cos(2*np.pi*(f+o-.03)); late = .5-.5*np.cos(2*np.pi*(f+o-.09))
            R["clav"+s] = rot(Y, 6*sd)@rot(Z, -sd*2*sw); R["arm"+s] = rot(X, -(1+19*sw))@rot(Y, 22*sd); R["fore"+s] = rot(Z, -sd*8)@rot(X, -(13+20*late)); R["hand"+s] = rot(X, -4*late)
        R["spine"] = rot(Z, tw*.9)@rot(Y, LIST*.7*up)@rot(X, 1.5); R["chest"] = rot(Z, tw*.8)@rot(Y, LIST*.5*up)@rot(X, 1.5); R["neck"] = rot(X, -1)@rot(Z, -tw*.35); R["head"] = rot(X, -1)@rot(Z, -tw*.35)@rot(Y, -LIST*.2*up); out.append((R, mv))
    return out
def gait(b, name, stride, n=32):
    if name == "walk": return walk(b, stride, n)
    g = GAITS[name]; out = []; m = A([1, 1, 1]); L = np.linalg.norm(b.KN-b.HIP)+np.linalg.norm(b.AN-b.KN); J = joints(b); base = J["hips"]; top = []
    ph = np.arange(n)/n
    def body(f): tw = g["twist"]*np.cos(2*np.pi*f); return tw, rot(Z, -tw*.75)@rot(X, g["lean"]*.35)     # left foot ahead at 0: the left hip goes forward
    for f in ph:                                                                          # as high as both standing legs allow
        tw, Rh = body(f); z = 9.
        for sd, o in ((1, 0.), (-1, .5)):
            q = (f+o) % 1.
            if q <= g["stance"]+.02:
                p, _ = foot(b, g, q, stride, sd); r = Rh@(b.HIP*A([sd, 1, 1])-base); h = base+r; z = min(z, p[2]+np.sqrt(max((L*.992)**2-(p[0]-h[0])**2-(p[1]-h[1])**2, 0))-r[2]-base[2])
        top.append(z)
    top = A(top); rest = -g["drop"]
    mid = g["stance"]/2; dz = rest+.034*(1-np.cos(4*np.pi*(ph-mid)))/1.-.012; dz = np.minimum(dz, np.where(top < 5, top, 9)); k = np.exp(-(np.minimum(ph, 1-ph)/.045)**2); k /= k.sum(); dz = np.real(np.fft.ifft(np.fft.fft(dz)*np.fft.fft(k)))
    for f, z in zip(ph, dz):
        tw, Rh = body(f); hips = base+A([0, 0, z]); R = {"hips": Rh}; G = {}
        for sd, o, s in ((1, 0., ".L"), (-1, .5, ".R")):
            p, pt = foot(b, g, f+o, stride, sd); T, S_, F = leg(b, Rh, hips+Rh@(b.HIP*A([sd, 1, 1])-base), p, pt, sd); R["thigh"+s] = Rh.T@T; R["shin"+s] = T.T@S_; R["foot"+s] = S_.T@F
            sw = -np.cos(2*np.pi*(f+o-.02)); fw = g["arm"][0] if sw > 0 else g["arm"][1]; el = g["elbow"][0]+(g["elbow"][1]-g["elbow"][0])*(.5+.5*sw)     # opposite to its own leg
            R["clav"+s] = rot(Y, 6*sd)@rot(Z, -sd*3*sw); R["arm"+s] = rot(X, -(sw*g["arm"][0] if sw < 0 else sw*g["arm"][1])+8)@rot(Y, (33-g["out"])*sd); R["fore"+s] = rot(Z, -sd*24)@rot(X, -el); R["fing"+s] = rot(Y, sd*0)
        ln = g["lean"]*.65; R["spine"] = rot(Z, tw*.75)@rot(X, ln*.6); R["chest"] = rot(Z, tw*.85)@rot(X, ln*.4); R["neck"] = rot(X, -ln*.5)@rot(Z, -tw*.4); R["head"] = rot(X, -ln*.5)@rot(Z, -tw*.45); out.append((R, A([0, 0, z])))
    return out
def through(t, keys):
    """A smooth curve through (time, value) keys that never overshoots them and rests at both ends."""
    x = A([k[0] for k in keys], float); y = A([np.atleast_1d(k[1]) for k in keys], float); h = np.diff(x)[:, None]; d = np.diff(y, axis=0)/h; m = np.zeros_like(y)
    m[1:-1] = np.where(d[:-1]*d[1:] > 0, 2*d[:-1]*d[1:]/np.where(d[:-1]+d[1:] == 0, 1, d[:-1]+d[1:]), 0); i = min(max(np.searchsorted(x, t, "right")-1, 0), len(h)-1); u = np.clip((t-x[i])/h[i, 0], 0, 1)
    o = (2*u**3-3*u*u+1)*y[i]+(u**3-2*u*u+u)*h[i]*m[i]+(-2*u**3+3*u*u)*y[i+1]+(u**3-u*u)*h[i]*m[i+1]; return o if len(o) > 1 else float(o[0])
def staged(b, K, n, pose):
    """A movement from keys in metres: `hips` the middle between the hip joints, `yaw` and `lean` of the hips (forward and to its left positive),
    `left` and `right` the ankles, `toe` their pitch, `pole` how far the knees' forward is turned back to face up. `pose(t)` gives the bones above the hips."""
    out = []; z = b.size; base = joints(b)["hips"]; mid = b.HIP*A([0, 1, 1])
    for i in range(n+1):
        t = i/n; at = lambda k, e=0.: through(t, K[k]) if k in K else e; F = rot(Z, at("yaw"))@rot(X, -at("pole")); Rh = rot(Z, at("yaw"))@rot(X, at("lean")); R = {"hips": Rh, **pose(t)}
        hips = np.minimum(at("hips")/z, [9, 9, K.get("top", b.HIP[2])])+Rh@(base-mid)
        for sd, s, k in ((1, ".L", "left"), (-1, ".R", "right")):
            h = hips+Rh@(b.HIP*A([sd, 1, 1])-base); T, S_, Q = (F@q for q in leg(b, None, F.T@h, F.T@(at(k)/z), at("toe"), sd)); R["thigh"+s] = Rh.T@T; R["shin"+s] = T.T@S_; R["foot"+s] = S_.T@Q
        out.append((R, hips-base))
    return out
def mirrored(L):
    """The same movement to the other side."""
    m = np.diag([-1., 1., 1.]); o = lambda n: n[:-1]+{"L": "R", "R": "L"}[n[-1]] if n[-2:] in (".L", ".R") else n
    return [({o(n): m@r@m for n, r in full(R).items()}, A(v)*A([-1, 1, 1])) for R, v in L]
def upper(b, keys):
    """The bones above the hips from keys of (time, spine lean, neck lean, side lean, pose name): poses mixed by angle."""
    P = {k: full(v[0]) for k, v in poses(b).items()}; names = [k[4] for k in keys]
    def mix(a, c, u):
        q = a.T@c; w = np.arccos(np.clip((np.trace(q)-1)/2, -1, 1)); v = A([q[2, 1]-q[1, 2], q[0, 2]-q[2, 0], q[1, 0]-q[0, 1]]); return a if w < 1e-6 or np.linalg.norm(v) < 1e-9 else a@rot(v, np.degrees(w)*u)
    def pose(t):
        i = max(k for k in range(len(keys)-1) if keys[k][0] <= t or k == 0); u = float(ease01((t-keys[i][0])/(keys[i+1][0]-keys[i][0]))); a, c = P[names[i]], P[names[i+1]]; g = lambda j: through(t, [(k[0], k[j]) for k in keys]); sp, nk, sd = g(1), g(2), g(3)
        R = {n: mix(a.get(n, np.eye(3)), c.get(n, np.eye(3)), u) for n in BONES if n.split(".")[0] in ("clav", "arm", "fore", "hand", "fing")}
        return R | {"spine": rot(X, sp*.55)@rot(Y, sd*.6), "chest": rot(X, sp*.45)@rot(Y, sd*.4), "neck": rot(X, nk*.5), "head": rot(X, nk*.5)@rot(Y, -sd*.5)}
    return pose
# In a car's own frame at the seat: ahead is -y, the ground is 0 and the seat's middle x = 0, y = 0; the door is on the right (-x).
def board(b, n=57):
    K = dict(hips=[(0, (-.80, .12, .925)), (.16, (-.77, .10, .905)), (.36, (-.62, .08, .80)), (.56, (-.22, .06, .57)), (.70, (-.03, .03, .54)), (1, (0, .02, .535))],
        lean=[(0, 0), (.18, 8), (.38, 20), (.56, 16), (.74, -8), (1, -23)], yaw=[(0, 0), (.36, -6), (.62, -14), (1, 0)],
        left=[(0, (-.71, .12, .088)), (.06, (-.71, .12, .088)), (.17, (-.52, -.08, .52)), (.30, (-.18, -.30, .395)), (.74, (-.18, -.30, .395)), (.84, (.0, -.34, .43)), (.92, (.10, -.36, .39)), (1, (.10, -.36, .39))],
        right=[(0, (-.89, .12, .088)), (.60, (-.84, .06, .088)), (.68, (-.80, .0, .20)), (.78, (-.52, -.14, .50)), (.88, (-.20, -.32, .46)), (.95, (-.10, -.36, .39)), (1, (-.10, -.36, .39))], toe=[(0, 0), (1, 0)])
    return staged(b, K, n, upper(b, [(0, 0, 0, 0, "stand"), (.20, 10, 6, 4, "reach"), (.40, 22, 16, 10, "reach"), (.58, 22, 14, 8, "reach"), (.78, 8, 8, 0, "sit"), (1, 5, 15, 0, "sit")]))
# Into a lorry's cab, in the same frame: the steps are .46 and .74 m up, the floor 1.18 and the seat 1.56; they climb facing the cab.
def climb(b, n=78):
    F = 1.271; K = dict(top=9, hips=[(0, (-1.15, .0, .925)), (.10, (-1.08, -.12, .90)), (.20, (-.92, -.28, 1.02)), (.32, (-.76, -.38, 1.33)), (.44, (-.60, -.38, 1.56)), (.56, (-.34, -.34, 1.80)), (.68, (-.12, -.20, 1.80)), (.82, (0, .0, 1.66)), (1, (0, .02, 1.635))],
        lean=[(0, 0), (.14, 14), (.34, 20), (.52, 34), (.66, 38), (.82, 8), (1, -9)], yaw=[(0, 0), (.13, 70), (.24, 84), (.52, 78), (.80, 0), (1, 0)],
        right=[(0, (-1.24, .0, .088)), (.04, (-1.24, .0, .088)), (.11, (-.86, -.42, .52)), (.17, (-.50, -.62, .556)), (.31, (-.50, -.62, .556)), (.38, (-.42, -.62, 1.16)), (.45, (-.20, -.58, F)), (.68, (-.20, -.58, F)), (.76, (-.12, -.54, F+.05)), (.84, (-.10, -.54, F)), (1, (-.10, -.54, F))],
        left=[(0, (-1.06, .0, .088)), (.17, (-1.02, -.08, .088)), (.25, (-.74, -.40, .70)), (.31, (-.50, -.48, .836)), (.44, (-.50, -.48, .836)), (.51, (-.36, -.40, 1.32)), (.58, (.02, -.38, F)), (.72, (.02, -.38, F)), (.80, (.10, -.50, F+.05)), (.88, (.10, -.54, F)), (1, (.10, -.54, F))], toe=[(0, 0), (1, 0)])
    return staged(b, K, n, upper(b, [(0, 0, 0, 0, "stand"), (.14, 8, -10, 0, "reach"), (.36, 8, -12, 0, "reach"), (.54, 20, 0, 0, "reach"), (.70, 16, 4, 0, "reach"), (.86, 2, 0, 0, "sit"), (1, 5, 4, 0, "sit")]))
# Up into a cab with a floor `floor` above the ground and a seat for hips at `seat`, from `out` beside it: one step, then the other foot.
def step_in(b, out, floor, seat, n=60):
    F = floor+.088; m = -out; K = dict(top=9, hips=[(0, (m, .10, .925)), (.14, (m+.03, .06, .91)), (.32, (m+.20, .0, max(.98, F+.42))), (.50, (m*.52, -.03, F+.56)), (.66, (m*.18, .0, F+.50)), (.80, (0, .02, seat+.03)), (1, (0, .02, seat))],
        lean=[(0, 0), (.18, 10), (.40, 26), (.58, 24), (.76, 4), (1, -14)], yaw=[(0, 0), (.34, 18), (.60, 10), (.86, 0), (1, 0)],
        left=[(0, (m+.09, .10, .088)), (.06, (m+.09, .10, .088)), (.17, (m+.26, -.12, F+.10)), (.27, (m*.38, -.30, F)), (.72, (m*.38, -.30, F)), (.82, (.02, -.38, F+.05)), (.91, (.10, -.42, F)), (1, (.10, -.42, F))],
        right=[(0, (m-.09, .10, .088)), (.33, (m-.09, .08, .088)), (.46, (m+.02, -.02, F*.72)), (.58, (m*.62, -.18, F+.10)), (.70, (m*.24, -.36, F+.04)), (.78, (-.10, -.42, F)), (1, (-.10, -.42, F))], toe=[(0, 0), (1, 0)])
    return staged(b, K, n, upper(b, [(0, 0, 0, 0, "stand"), (.18, 8, 0, 3, "reach"), (.40, 18, 6, 6, "reach"), (.60, 18, 6, 4, "reach"), (.80, 6, 4, 0, "sit"), (1, 5, 8, 0, "sit")]))
# At a lowered stretcher: its head is +y, the ground 0, its top .39 m; who lies down stands on its right (-x) with their back to it.
def lie(b, n=84):
    K = dict(hips=[(0, (-.60, .05, .925)), (.10, (-.58, .05, .90)), (.30, (-.24, .05, .50)), (.40, (-.22, .05, .49)), (.62, (-.06, .02, .50)), (.76, (0, .0, .52)), (1, (0, .0, .535))],
        lean=[(0, 6), (.18, 24), (.32, 2), (.44, -10), (.64, -28), (.88, -86), (1, -90)], yaw=[(0, -90), (.36, -90), (.64, 0), (1, 0)], pole=[(0, 0), (.42, 0), (.66, 40), (.90, 90), (1, 90)],
        left=[(0, (-.66, -.04, .088)), (.36, (-.66, -.04, .088)), (.48, (-.62, -.34, .36)), (.62, (-.10, -.62, .60)), (.76, (.09, -.72, .52)), (1, (.09, -.83, .485))],
        right=[(0, (-.66, .14, .088)), (.40, (-.66, .14, .088)), (.54, (-.66, -.30, .38)), (.68, (-.22, -.66, .62)), (.82, (-.09, -.72, .52)), (1, (-.09, -.83, .485))], toe=[(0, 0), (.6, 0), (1, -14)])
    return staged(b, K, n, upper(b, [(0, 14, 10, 0, "ache"), (.16, 26, 0, 0, "ache"), (.34, 14, 10, 0, "ache"), (.50, 8, 14, 0, "prop"), (.68, 10, 22, 0, "prop"), (.90, 0, 6, 0, "rest"), (1, 0, 4, 0, "rest")]))
def full(R): return {n: (r if isinstance(r, np.ndarray) else chain(r)) for n, r in R.items()}
def browsing(stand, paper):
    """Keep the standing weight shift, with one hand round a cup or both holding the paper."""
    frames = []
    for i, (pose, offset) in enumerate(stand):
        r = dict(pose)
        sway = np.sin(2*np.pi*i/len(stand))
        if paper:
            r["head"] = rot(X, 26) @ rot(Z, 6*sway)
        for side, sign in ((".R", -1), (".L", 1)):
            if not paper and sign == 1:
                continue
            r["arm"+side] = rot(X, -16) @ rot(Y, sign*25)
            r["fore"+side] = rot(Z, -sign*(10 if paper else 16)) @ rot(X, -78-3*sway)
            r["fing"+side] = rot(Y, sign*(18 if paper else 48))
        frames.append((r, offset))
    return frames, 5.


def clips(b, stride, run, civilian=False):
    P = poses(b); C = dict(walk=(gait(b, "walk", stride/b.size), None), run=(gait(b, "run", run/b.size), None)); st = full(P["stand"][0]); n = 48; L = []
    for i in range(n):                                                                    # breath and a little weight from foot to foot
        a = 2*np.pi*i/n; r = dict(st); br = np.sin(2*a); r["chest"] = rot(X, -.9*br); r["neck"] = rot(X, .7*br); r["head"] = st["head"]@rot(Z, 5*np.sin(a+.6)-4)@rot(X, -.8*np.sin(a)); r["hips"] = rot(Y, .5*np.sin(a))
        for s, g in ((".L", 1), (".R", -1)): r["thigh"+s] = st["thigh"+s]@rot(Y, -.5*np.sin(a)); r["clav"+s] = st["clav"+s]@rot(Y, -g*.8*br)
        L.append((r, A([0, 0, 0])))
    if civilian:
        C["coffee"] = browsing(L, False)
        C["paper"] = browsing(L, True)
    C["stand"] = (L, 5.); w = full(P["wave"][0]); L = []
    for i in range(16): a = 2*np.pi*i/16; r = dict(w); r["fore.R"] = rot(Y, 12*np.sin(a))@w["fore.R"]; r["arm.R"] = rot(Y, 4*np.sin(a))@w["arm.R"]; L.append((r, A([0, 0, 0])))
    C["wave"] = (L, .45)
    for nm, deg in (("push", 41), ("pull", -24), ("carry", 25)):
        r = dict(st)
        for s, g in ((".L", 1), (".R", -1)): r["clav"+s] = rot(Y, 5*g); r["arm"+s] = rot(X, -deg)@rot(Y, 21*g); r["fore"+s] = rot(X, 0 if nm == "carry" else -8 if deg > 0 else 0); r["hand"+s] = rot(X, 0 if nm == "carry" else 10 if deg > 0 else 0); r["fing"+s] = rot(Y, 40*g)
        C[nm] = ([(r, A([0, 0, 0]))], None)
    B, D, U = board(b), lie(b), climb(b); C |= {"board": (B, 1.9, True), "board_left": (mirrored(B), 1.9, True), "climb": (U, 2.6, True), "climb_left": (mirrored(U), 2.6, True), "lie": (D, 2.8, True), "lie_left": (mirrored(D), 2.8, True)}
    C |= {"van_left": (mirrored(step_in(b, .85, .53, .93)), 2.0, True), "sweeper_left": (mirrored(step_in(b, 1.05, .47, .87)), 2.0, True), "helicopter": (step_in(b, .87, .79, 1.17), 2.0, True)}
    a = full(P["ache"][0]); a = dict(st) | {k: v for k, v in a.items() if k.split(".")[0] in ("clav", "arm", "fore", "hand", "fing")}; C["ache"] = ([(a, A([0, 0, 0]))], None)
    return C
