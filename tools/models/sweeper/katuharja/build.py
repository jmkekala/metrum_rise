# SPDX-License-Identifier: GPL-3.0-or-later
"""Street sweeper, normal detail levels: LOD0-3, their maps and the facts file. The outlines are the close-up's own
(../sweeper.py) and the maps are pictures of it (bake.py). Run: Blender -b --factory-startup -P build.py"""
import bpy, bmesh, sys, os, math, json, struct, hashlib, subprocess
import numpy as np
from mathutils.bvhtree import BVHTree
HERE = os.path.dirname(os.path.abspath(__file__)); N = "katuharja"; EX = HERE+"/export/"; os.makedirs(EX, exist_ok=True); sys.path[:0] = [HERE, HERE+"/.."]
SRC = open(HERE+"/../sweeper.py").read().split('P = Part("cab")')[0]; exec(compile(SRC.replace("os.path.dirname(os.path.abspath(__file__))", repr(HERE+"/..")), "outlines", "exec"))
from atlas import AT, SW as SW0, KX, KF, Y0, Z0
DY = .0537; SZ = 1024
# ---------------------------------------------------------------- maps
M = {"trim": ((38, 36, 33), .6, 0, 0), "char": ((64, 60, 54), .45, 0, 0), "seal": ((13, 13, 14), .9, 0, 0), "tyre": ((36, 34, 32), .9, 0, 0), "steel": ((144, 137, 126), .5, .4, 0), "hose": ((26, 26, 27), .6, 0, 0),
     "mirror": ((120, 126, 132), .12, .5, 0), "glass": ((52, 58, 62), .08, 0, (30, 30, 29)), "l_red": ((150, 16, 14), .2, 0, (255, 28, 20)), "l_amber": ((214, 110, 20), .2, 0, (255, 150, 24)), "l_white": ((210, 214, 218), .15, 0, (255, 250, 238)),
     "bristle": ((140, 104, 34), .8, 0, 0), "orange": ((214, 102, 22), .45, 0, 0), "red": ((176, 28, 24), .45, 0, 0)}
swatch = {k: (SW0[0]+22*(i % 5), SW0[1]+22*(i//5), 18, 18) for i, k in enumerate(M)}
def picture(f):
    im = bpy.data.images.load(f); im.colorspace_settings.name = "Non-Color"; a = np.empty(im.size[0]*im.size[1]*4, np.float32); im.pixels.foreach_get(a); return a.reshape(im.size[1], im.size[0], 4)
def spread(a, n=24):
    """Colour carried out over the empty pixels, so smaller mips stay clean."""
    a = a.copy(); a[..., :3] *= (a[..., 3:] > 0)
    c, w = a[..., :3]*a[..., 3:], a[..., 3].copy(); out = np.where(a[..., 3:] > 0, c/np.maximum(a[..., 3:], 1e-6), 0); have = w > .3; out = np.where(have[..., None], a[..., :3], 0)
    for _ in range(n):
        s, k = np.zeros_like(out), np.zeros(have.shape)
        for ax, d in ((0, 1), (0, -1), (1, 1), (1, -1)): s += np.roll(out*have[..., None], d, ax); k += np.roll(have, d, ax)
        new = (~have) & (k > 0); out[new] = s[new]/k[new][:, None]; have |= new
    return np.where(have[..., None], out, np.float32(.12))
def save(name, a):
    im = bpy.data.images.new(name, SZ, SZ, alpha=False); im.colorspace_settings.name = "Non-Color"; im.pixels.foreach_set(np.concatenate([a, np.ones((SZ, SZ, 1))], 2).astype(np.float32).ravel()); im.filepath_raw = EX+name+".png"; im.file_format = "PNG"; im.save()
def textures():
    al, orm, em, nr = (np.zeros((SZ, SZ, 3), np.float32) for _ in range(4)); al[:] = .12; orm[:] = (1, .8, 0); nr[:] = (128/255, 128/255, 1); rng = np.random.default_rng(2)
    for k, (x, y, w, h) in AT.items():
        a, o = spread(picture(HERE+"/bake/%s_albedo.png" % k)), spread(picture(HERE+"/bake/%s_orm.png" % k))
        if k in ("left", "right", "front", "back"):                    # road dust low down, as the close-up's shader lays it
            z = Z0+(np.arange(h)+.5)/(KX if w > 400 else KF); d = np.clip((1.05-z)/.75, 0, 1)[:, None, None]**1.3*.38*(.75+.5*rng.random((h//8+1, w//8+1, 1)).repeat(8, 0).repeat(8, 1)[:h, :w]); a = a*(1-d)+np.array((116, 107, 95))/255*d; o[..., 1:2] = o[..., 1:2]*(1-d)+.85*d
        if k == "wheel": a = a*.72+np.array((116, 107, 95))/255*.28; o[..., 2] *= .4
        x0, y0 = max(x-3, 0), max(y-3, 0); al[y:y+h, x:x+w] = a; orm[y:y+h, x:x+w, 1:] = o[..., 1:]
    for k, (x, y, w, h) in swatch.items(): c, r, m, e = M[k]; q = np.s_[y-2:y+h+2, x-2:x+w+2]; al[q] = np.array(c)/255; orm[q] = (1, r, m); em[q] = np.array(e)/255 if e else 0
    save(N+"_albedo_orange", al); save(N+"_orm", orm); save(N+"_emission", em); save(N+"_normal", nr)
AMB = open(HERE+"/../../ambulance/ambulanssi_ela/build.py").read(); cut = lambda a, b: AMB[AMB.index(a):AMB.index(b)]
exec(cut("class Body:", "at = lambda d")); exec(cut("def export(", "sha = lambda").replace("_albedo_plain", "_albedo_orange").replace("metrum ambulance build", "metrum sweeper build"))
CX, CF = 1.35/2, 0
def uvr(reg, p):
    x, y, w, h = AT[reg]
    if reg == "left": u, v = (p.y-Y0)*KX, (p.z-Z0)*KX
    elif reg == "right": u, v = w-(p.y-Y0)*KX, (p.z-Z0)*KX
    elif reg == "front": u, v = w/2+p.x*KF, (p.z-Z0)*KF
    elif reg == "back": u, v = w/2-p.x*KF, (p.z-Z0)*KF
    elif reg == "top": u, v = (p.y-Y0)*KX, h/2-p.x*KX
    return (x+min(max(u, 1), w-1))/SZ, (y+min(max(v, 1), h-1))/SZ
def auto(n): return ("left" if n.x > 0 else "right") if abs(n.x) > max(abs(n.y), abs(n.z)) else ("back" if n.y > 0 else "front") if abs(n.y) > abs(n.z) else "top"
def poly(B, pts, reg=None, **k):
    pts = [V(p) for p in pts]; n = V((0, 0, 0))
    for a, b in zip(pts, pts[1:]+pts[:1]): n += a.cross(b)
    r = reg or auto(n)
    if k.get('paint') and r == 'front': return B.flat(pts, 'orange', **k)     # the front picture shows the cab, not the container behind it
    B.face(pts, [uvr(r, p) for p in pts], **k)
def prism(B, loop, x0, x1, caps=True, skip=(), **k):
    """Side outline (y, z) pushed from x0 to x1."""
    lp = ccw(list(loop)); n = len(lp)                                   # ccw in (y, z) faces +x
    if caps: poly(B, [(x1, a, b) for a, b in lp], **k); poly(B, [(x0, a, b) for a, b in lp[::-1]], **k)
    for i in range(n):
        if i in skip: continue
        a, b = lp[i], lp[(i+1) % n]; poly(B, [(x0, *a), (x0, *b), (x1, *b), (x1, *a)], **k)
def tub(B, path, r, n, sw, ends=True, **k):
    P = [V(p) for p in path]; R_ = []; side = None
    for i, p in enumerate(P):
        w = (P[min(i+1, len(P)-1)]-P[max(i-1, 0)]).normalized(); side = (w.cross(V((1, 0, 0)) if abs(w.x) < .8 else UP) if side is None else side-w*side.dot(w)).normalized(); u = side.cross(w); q = r[i] if isinstance(r, (list, tuple)) else r
        R_.append([p+(side*math.cos(2*pi*h/n)+u*math.sin(2*pi*h/n))*q for h in range(n)][::-1])
    for A, C_ in zip(R_, R_[1:]):
        for h in range(n): j = (h+1) % n; B.flat([A[h], A[j], C_[j], C_[h]], sw, **k)
    if ends: B.flat(R_[0][::-1], sw, **k); B.flat(R_[-1], sw, **k)
LENS = []
def lens(B, sid, grp, col, q, c, r, u, w, h, pos, sw, log):
    c, r, u = V(c), V(r).normalized(), V(u).normalized(); pts = [c-r*w/2-u*h/2, c+r*w/2-u*h/2, c+r*w/2+u*h/2, c-r*w/2+u*h/2]; B.new(); B.flat(pts, sw, surf=sid)
    if log: LENS.append((sid, grp, "left" if q > 0 else "right" if q < 0 else "centre", pos, col, pts))
BC = {1: V((.475, -1.90, .285)), -1: V((-.475, -1.90, .285))}; tb = F+C*.5
def tier(lod):
    B = Body(); near = lod < 2
    HW_ = HW
    if lod == 3:
        B.new(); prism(B, [(-1.50, .40), (2.256, .40), (2.12, 1.0), (2.02, 1.905), (-.05, 1.94), (-1.36, 1.94)], -.64, .64, paint=0)
        B.new(); z0, z1 = .0, .27
        for q in [((-.93, -2.364, z0), (.93, -2.364, z0), (.74, -2.17, z1), (-.74, -2.17, z1)), ((.93, -2.364, z0), (.93, -1.45, z0), (.74, -1.62, z1), (.74, -2.17, z1)), ((-.93, -1.45, z0), (-.93, -2.364, z0), (-.74, -2.17, z1), (-.74, -1.62, z1)), ((-.74, -2.17, z1), (.74, -2.17, z1), (.74, -1.62, z1), (-.74, -1.62, z1))]: B.flat([V(p) for p in q], "bristle")
        for cy in AX:
            for g in (1, -1): q = [V((g*.645, cy+d*.33, z)) for d, z in ((-1, 0), (1, 0), (1, .42), (-1, .42))]; B.flat(q if g > 0 else q[::-1], "tyre")
        return B
    # cab: front and corners in one sheet, a sheet for each side
    rd = (lambda lp, r=.06: rounded(lp, r, 3 if lod == 0 else 1)) if near else (lambda lp, r=0: lp)
    w0 = rd([(-.565, .89), (.565, .89), (.500, 1.745), (-.500, 1.745)]); w1 = rd([(-.50, .525), (.50, .525), (.53, .775), (-.53, .775)], .05)
    uw = rd([(-1.235, 1.13), (-.255, 1.13), (-.255, 1.70), (-1.075, 1.70)], .05); lw = rd([(-1.275, .53), (-1.06, .53), (-.83, .905), (-.42, .905), (-.36, 1.07), (-1.265, 1.07)], .045)
    cu = [(0, q) for q in ((-F, -.26, 0, .26, F) if lod == 0 else (-F, 0, F) if lod == 1 else (-F, F))]+[(1, z) for z in ((.50, .66, .86, 1.35) if lod == 0 else (.62, .86) if lod == 1 else (.80,))]
    fnf = lambda a, b, d=0: Sf(a, b, d); B.new(); hf = [fx_(w0), fx_(w1)] if near else []
    B.sheet([[(-tb, .40), (tb, .40), (tb, 1.81), (-tb, 1.81)]]+hf, fnf, lambda a, b: uvr("front", Sf(a, b)), cu)
    for lp in (fx_(w0), fx_(w1)): B.sheet([lp], (lambda a, b, d=0 if near else .025: Sf(a, b, d)), uvr, [q for q in cu if near or q == 9], sw="glass", surf=32)
    st = {0: 22, 1: 43, 2: 60}[lod]
    for g in (1, -1):
        s_ = lambda y, z: (ty(y, z, 1), z); arc = [s_(y, z) for y, z in arch(AX[0], WA+.02, 6, 178, st)[::-1] if z > .42 and y < -.12] if near else []
        lp = [(tb, .40), (F+C, .40)]+arc+[s_(-.12, .79), (E_, .80), (E_, 1.81), (tb, 1.81)] if near else [(tb, .40), (E_, .40), (E_, 1.81), (tb, 1.81)]
        fn = lambda a, b, d=0, g=g: Sf(g*a, b, d); hol = [[s_(y, z) for y, z in l] for l in (uw, lw)]; B.new(); cs = [(0, F+C)]+([(1, 1.10)] if lod == 0 else [])
        B.sheet([lp]+(hol if near else []), fn, lambda a, b, f=fn, g=g: uvr("left" if g > 0 else "right", f(a, b)), cs, g < 0)
        for l in hol[:None if near else 1]: B.sheet([l], (lambda a, b, f=fn, d=0 if near else .025: f(a, b, d)), uvr, (), g < 0, sw="glass", surf=33)
    # roof
    T_ = {0: [-E_, -F-C, -F-C*.5, -F, 0, F, F+C*.5, F+C, E_], 1: [-E_, -F-C, -F, F, F+C, E_], 2: [-E_, -F-C*.5, F+C*.5, E_]}[lod]
    def ring(z, d, brow):
        o = []
        for t in T_: p = Sf(t, 1.80); n = Sf(t, 1.80, 1)-p; n.z = 0; k = max(0, 1-max(0, abs(t)-F*.75)/(C+F*.25)); p = p+n.normalized()*d; p.y = min(p.y-brow*k, B_ if abs(t) < E_ else B_); p.z = z; o.append(p)
        return o
    B_ = -.06; rw = [ring(1.80, 0, 0), ring(1.82, .028, .06), ring(1.90, .028, .066), ring(1.956, -.03, .02)] if lod == 0 else [ring(1.80, .02, .05), ring(1.90, .024, .06), ring(1.956, -.03, .02)] if lod == 1 else [ring(1.80, .02, .05), ring(1.95, 0, .03)]
    B.new()
    for A, D in zip(rw, rw[1:]):
        for j in range(len(A)-1): poly(B, [A[j], A[j+1], D[j+1], D[j]])
    poly(B, rw[-1], "top")
    if near: B.box((-.27, -1.0, 1.95), (.27, -.42, 2.005), "char", "b")
    # container, its front module, the sheet between cab and container
    c = .035; HP = [(.440, .94), (2.045, .94), (2.128, .96), (2.128, 1.05), (2.064, 1.83), (2.03, 1.905), (.302, 1.905)] if near else [(-.03, .94), (2.128, .94), (2.128, 1.05), (2.05, 1.905), (-.03, 1.905)]
    def boxy(lp, hw, c):
        """The outline with its long edges along x broken by a chamfer c."""
        lp = ccw(lp); ins = grow(lp, -c); B.new()
        for s in (1, -1):
            q = [(s*hw, a, b) for a, b in ins]; poly(B, q if s > 0 else q[::-1], paint=255)
            for i in range(len(lp)): j = (i+1) % len(lp); q = [(s*hw, *ins[i]), (s*(hw-c), *lp[i]), (s*(hw-c), *lp[j]), (s*hw, *ins[j])]; poly(B, q if s > 0 else q[::-1], paint=255)
        for i in range(len(lp)): j = (i+1) % len(lp); poly(B, [(-hw+c, *lp[i]), (-hw+c, *lp[j]), (hw-c, *lp[j]), (hw-c, *lp[i])], paint=255)
    if near: boxy(HP, HW, c); boxy([(-.025, .94), (.405, .94), (.275, 1.865), (-.025, 1.865)], HW-.012, .028); B.new(); B.box((-.60, -.04, .95), (.60, .45, 1.80), "seal", "tb")
    else: B.new(); prism(B, HP, -HW, HW, paint=255)
    # skirts with the rear arch, tail, bumper
    for g in (1, -1):
        fn = lambda a, b, g=g: V((g*.634, a, b)); B.new()
        lp = [(-.03, .42), (.05, .345), (AX[1]-WA-.012, .345)]+[q for q in arch(AX[1], WA+.012, 0, 180, st)[::-1] if q[1] > .36]+[(AX[1]+WA+.012, .42), (2.115, .42), (2.115, .935), (-.03, .935)] if near else [(-.03, .37), (2.115, .37), (2.115, .95), (-.03, .95)]
        B.sheet([lp], fn, lambda a, b, f=fn, g=g: uvr("left" if g > 0 else "right", f(a, b)), (), g < 0)
        if near:
            for cy, xi, a0, a1 in ((AX[0], .20, 0, 180), (AX[1], .37, -6, 186)):
                n = 6 if lod == 0 else 4; A = np.linspace(rad(a0), rad(a1), n+1); r = WA+.02; xo = .632; P_ = lambda x, a: V((g*x, cy+r*math.cos(a), WR+r*math.sin(a)))
                for a, d in zip(A, A[1:]): q = [P_(xi, a), P_(xo, a), P_(xo, d), P_(xi, d)]; B.flat(q[::-1] if g > 0 else q, "seal")
                q = [P_(xi, a) for a in A]; B.flat(q if g > 0 else q[::-1], "seal")
    B.new(); poly(B, [(.634, 2.115, .46), (-.634, 2.115, .46), (-.634, 2.115, .935), (.634, 2.115, .935)], "back"); yb_ = 2.175 if near else 2.25; B.box((-.62, 2.09, .335), (.62, yb_, .465), "trim", "k" if near else "kb"); poly(B, [(.62, yb_, .335), (-.62, yb_, .335), (-.62, yb_, .465), (.62, yb_, .465)], "back")
    if near: B.new(); B.box((-.19, -1.44, .33), (.19, 2.02, .60), "seal", "t"); B.box((-.36, .02, .36), (.36, .86, .60), "seal", "t"); B.box((-.36, 1.80, .36), (.36, 2.10, .60), "seal", "t"); B.new(); B.box((-.42, .215, .010), (.42, .625, .10), "trim"); B.box((-.16, .28, .10), (.16, .56, .40), "seal", "tb")
    # head lamps in their pods, tail lamps
    for g in (1, -1):
        X = Matrix.Translation((g*.585, -1.505, .93)) @ Matrix.Rotation(g*rad(17), 4, "Z"); R3 = X.to_3x3(); r, u = R3 @ V((1, 0, 0)), UP; B.new()
        a, b = (-.085, -.085, -.165), (.085, .10, .175); p = [X @ V(q) for q in ((a[0],a[1],a[2]),(b[0],a[1],a[2]),(b[0],b[1],a[2]),(a[0],b[1],a[2]),(a[0],a[1],b[2]),(b[0],a[1],b[2]),(b[0],b[1],b[2]),(a[0],b[1],b[2]))]
        for nm, q in zip("btfrki", ((0,3,2,1),(4,5,6,7),(0,1,5,4),(1,2,6,5),(2,3,7,6),(3,0,4,7))):
            if nm not in ("k", "b" if lod == 2 else "k"): B.flat([p[i] for i in q], "trim")
        sd_, gi = (4, "indicator_left") if g > 0 else (5, "indicator_right"); L_ = lambda s, n_, col, z, w, h, sw: lens(B, s, n_, col, g, X @ V((0, -.095, z)), r, u, w, h, "front", sw, lod == 0)
        L_(7, "low_beam", "white", .085, .096, .096, "l_white"); L_(8, "high_beam", "white", -.035, .082, .082, "l_white"); L_(9, "daytime", "white", .158, .110, .012, "l_white"); L_(sd_, gi, "amber", -.121, .110, .042, "l_amber")
        for s, n_, col, z0, z1, sw in ((3, "tail_brake", "red", .775, .880, "l_red"), (sd_, gi, "amber", .690, .765, "l_amber"), (6, "reverse", "white", .620, .680, "l_white"), (11, "fog_rear", "red", .535, .610, "l_red")):
            if near or s != 11: lens(B, s, n_, col, g, (g*.485, 2.125, (z0+z1)/2), (-1, 0, 0), UP, .112, z1-z0, "rear", sw, lod == 0)
        # mirror
        cx = g*.775; B.new()
        if near:
            B.box((cx-.088, -1.45, 1.345), (cx+.088, -1.355, 1.655), "trim", "k"); B.flat([V((cx+a*.088, -1.355, z)) for a, z in ((1, 1.345), (-1, 1.345), (-1, 1.655), (1, 1.655))], "mirror")
            for z in (1.32, 1.665): a, d = sorted((g*.56, g*.79)); B.box((a, -1.415, z), (d, -1.395, z+.02), "trim", "" if lod == 0 else "bk")
        else: B.flat([V((cx-.088, -1.45, 1.345)), V((cx+.088, -1.45, 1.345)), V((cx+.088, -1.45, 1.655)), V((cx-.088, -1.45, 1.655))], "trim"); B.flat([V((cx+a*.088, -1.36, z)) for a, z in ((1, 1.345), (-1, 1.345), (-1, 1.655), (1, 1.655))], "mirror")
    # beacon
    B.new(); n = {0: 10, 1: 6, 2: 4}[lod]; bx, by = .40, -.30
    if near: tub(B, [(bx, by, 1.94), (bx, by, 1.988)], .062, n, "trim", False)
    rows = [(1.988, .062), (1.990, .057), (2.06, .055), (2.095, .03)] if lod == 0 else [(1.985, .057), (2.095, .045)]
    G_ = [[V((bx+r*math.cos(2*pi*k/n), by+r*math.sin(2*pi*k/n), z)) for k in range(n)] for z, r in rows]
    for A, D in zip(G_, G_[1:]):
        for k in range(n): j = (k+1) % n; B.flat([A[k], A[j], D[j], D[k]], "l_amber", surf=13)
    B.flat(G_[-1], "l_amber", surf=13)
    if lod == 0: LENS.append((13, "beacon", "centre", "roof", "amber", None))
    # hand hose
    if near:
        q_ = lambda v, o: V((-.455, 2.128-v*.082+o, 1.05+v*.9966)); H_ = [(-.47, .60, 1.90), (-.47, .62, 2.0), (-.475, .80, 2.025), (-.475, 1.10, 1.972), (-.46, 1.80, 1.985), (-.455, 2.02, 1.985), q_(.84, .10), q_(.72, .09), q_(.585, .085)] if lod == 0 else [(-.47, .62, 1.90), (-.475, .82, 1.995), (-.46, 1.95, 1.995), q_(.76, .10), q_(.585, .085)]
        B.new(); tub(B, H_, .056, 7 if lod == 0 else 4, "hose", False); B.new(); tub(B, [q_(.60, .083), q_(.12, .078)], [.056, .062], 7 if lod == 0 else 4, "steel")
    # brush gear: discs with skirts of bristles, their arms and the shield
    n = {0: 18, 1: 10, 2: 6}[lod]
    for g in (1, -1):
        c = BC[g]; B.new(); ax, ay, aw, ah = AT["brush_top"]; sx, sy, sw_, sh = AT["brush_side"]; ti = math.tan(rad(4)); an = lambda k: 2*pi*k/n-pi/2; top = lambda r, k, z: V((c.x+r*math.cos(an(k)), c.y+r*math.sin(an(k)), z+ti*r*math.sin(an(k))))
        tu = lambda p: ((ax+aw/2+(p.x-c.x)*g*aw/.94)/SZ, (ay+ah/2+(p.y-c.y)*ah/.94)/SZ)
        D = [top(.262, k, .300) for k in range(n)]; R1 = [top(.36, k, .165) for k in range(n)]; R0 = [V((c.x+.464*(1.14 if lod == 2 else 1)*math.cos(an(k)), c.y+.464*math.sin(an(k)), 0)) for k in range(n)]
        if lod < 2: B.face(D, [tu(p) for p in D])
        else: B.flat(D, "trim")
        rows = [(R0, 0, .464), (R1, .165/.28, .36), (D, 1, .262)] if lod == 0 else [(R0, 0, .464), (D, 1, .262)]
        for (A, va, ra), (E2, vb, rb) in zip(rows, rows[1:]):
            for k in range(n):
                j = (k+1) % n; w = 2*pi/n*.5; pu = lambda s, r: (sx+sw_/2+s*math.sin(w)*r*sw_/1.13*.96+(k % 3-1)*sw_*.09)/SZ; pv_ = lambda v: (sy+1+v*(sh-3))/SZ
                B.face([A[k], A[j], E2[j], E2[k]], [(pu(-1, ra), pv_(va)), (pu(1, ra), pv_(va)), (pu(1, rb), pv_(vb)), (pu(-1, rb), pv_(vb))])
        if near:
            m = c+V((0, 0, .015)); B.new(); tub(B, [m, m+V((g*-.008, .012, .17))], .062, 8 if lod == 0 else 4, "steel")
            d = V((g*.30, -1.505, .415)); e = V((c.x, c.y, .415)); s_ = (e-d).normalized().cross(UP)*.045; q = [d-s_, d+s_, e+s_, e-s_]; up_ = V((0, 0, .022)); B.new()
            for f in ([p+up_ for p in q], [p-up_ for p in q][::-1], [q[1]-up_, q[2]-up_, q[2]+up_, q[1]+up_], [q[3]-up_, q[0]-up_, q[0]+up_, q[3]+up_]):
                nn = (f[1]-f[0]).cross(f[2]-f[0]); mid_ = sum((p for p in q), V((0, 0, 0)))/4; cc = sum((p for p in f), V((0, 0, 0)))/4; B.flat(f if nn.dot(cc-mid_) > 0 else f[::-1], "trim")
            if lod == 0: B.new(); B.box((c.x+g*.02-.10, -2.21, .337), (c.x+g*.02+.10, -2.19, .353), "steel"); tub(B, [(g*.15, -1.60, .48), (g*.27, -1.72, .62), (c.x-g*.03, -1.86, .60)], .011, 4, "hose")
    if near: B.new(); B.box((-.21, -1.55, .34), (.21, -1.42, .50), "trim"); B.box((-.145, -1.70, .43), (.145, -1.688, .655), "red"); B.box((-.02, -1.69, .44), (.02, -1.54, .47), "trim")
    # wheels, as the ambulance has them
    t = .110
    for ax_, cy in enumerate(AX):
        for sg in (1, -1):
            part = 1+ax_*2+(sg < 0); c = V((sg*WX, cy, WR)); B.new(); x, y, w, h = AT["wheel"]; n = {0: 16, 1: 9, 2: 8}[lod]; n = 10 if n == 9 else n; a0 = -pi/2+(pi/8 if lod == 2 else 0); r0 = WR if near else WR/math.cos(pi/8)
            rows = {0: [(-t, 0), (-t, .325), (-t*.8, r0), (t*.8, r0), (t, .325), (t-.01, .222), (t-.05, .19), (t-.015, .06), (t-.015, 0)], 1: [(-t, 0), (-t, r0), (t, r0), (t-.02, .22), (t-.02, 0)], 2: [(-t, r0), (t+.02, r0), (t+.02, 0)]}[lod]
            pt = lambda o, r, k: c+V((sg*o, r*math.cos(a0+2*pi*k/n), r*math.sin(a0+2*pi*k/n)))
            for (o0, r_0), (o1, r_1) in zip(rows, rows[1:]):
                f_ = o0 > 0 and o1 > 0 and r_0 != r_1
                for k in range(n):
                    q = [(o0, r_0, k), (o1, r_1, k), (o1, r_1, k+1), (o0, r_0, k+1)]; q = [q[0], q[1], q[3]] if r_1 == 0 else [q[0], q[1], q[2]] if r_0 == 0 else q; q = q[::-1] if sg > 0 else q; p = [pt(*v) for v in q]; kw = dict(part=part) if near else {}
                    if f_: B.face(p, [((x+w/2+v[1]*math.cos(a0+2*pi*v[2]/n)/.36*w/2)/SZ, (y+h/2+v[1]*math.sin(a0+2*pi*v[2]/n)/.36*h/2)/SZ) for v in q], **kw)
                    else: B.flat(p, "tyre", **kw)
    return B
sha = lambda p: hashlib.sha256(open(p, "rb").read()).hexdigest(); r4 = lambda v: [round(float(c), 4)+0. for c in v]; gl_ = lambda p: V((p[0], p[2], -(p[1]+DY)))
WZ_ = [round(-(y+DY), 4) for y in AX]; L_M, W_M = 0, 0
def check(T_):
    out = []; ok = lambda c, m: out.append(("ok   " if c else "FAIL ")+m); B0 = None
    for lod, (me, P, C, I, small) in enumerate(T_):
        lim = (3500, 1000, 260, 40)[lod]; ok(len(I) <= lim, "LOD%d %d triangles, limit %d" % (lod, len(I), lim)); ok(small == 0, "LOD%d zero-area faces: %d" % (lod, small)); ok(abs(P[:, 1].min()) < 1e-3, "LOD%d lowest point %.4f" % (lod, P[:, 1].min()))
        b = P[~((np.abs(P[:, 0]) > .93) & (P[:, 1] > .35) & (P[:, 2] > 0))]; bb = (b[:, 2].min(), b[:, 2].max(), np.abs(b[:, 0]).max()); B0 = B0 or bb; ok(max(abs(p-q) for p, q in zip(bb, B0)) < .03 and abs(bb[0]+bb[1]) < .03, "LOD%d plan box z %.3f .. %.3f, half width %.3f, height %.3f" % (lod, *bb, P[:, 1].max()))
        ok(all((C[t] == C[t[0]]).all() for t in I), "LOD%d ids uniform per triangle" % lod); s = set(C[:, 1].tolist()); r = set(C[:, 0].tolist())
        if lod < 2: ok({3, 4, 5, 6, 7, 8, 9, 13, 32, 33} <= s and r == {0, 1, 2, 3, 4}, "LOD%d ids %s parts %s" % (lod, sorted(s), sorted(r)))
        elif lod == 2: ok(r == {0} and {3, 4, 5, 6, 7, 8, 9, 13, 32, 33} <= s, "LOD2 ids %s" % sorted(s))
        else: ok(s == {0} and r == {0}, "LOD3 no ids")
        if lod < 2:
            bt = [t for t in I.tolist() if C[t[0], 0] == 0]; tree = BVHTree.FromPolygons([V(p) for p in P.tolist()], bt); worst = (9,)
            for w in range(1, 5):
                q = P[C[:, 0] == w]; c = np.array([(WX if w % 2 else -WX), .35, WZ_[0 if w < 3 else 1]]); ra = np.hypot(q[:, 1]-c[1], q[:, 2]-c[2]).max(); ok(abs(ra-.35) < .001 and np.abs(q[:, 0]-c[0]).max() < .1125, "LOD%d wheel %d radius %.4f half width %.4f" % (lod, w, ra, np.abs(q[:, 0]-c[0]).max()))
                for an in ((0, 35, -35) if w < 3 else (0,)):
                    a = rad(an)
                    for p in q: d = p-c; v = V((c[0]+d[0]*math.cos(a)+d[2]*math.sin(a), p[1], c[2]-d[0]*math.sin(a)+d[2]*math.cos(a))); worst = min(worst, (tree.find_nearest(v)[3], w, an, [round(z, 3) for z in v]))
            ok(worst[0] >= .010, "LOD%d wheel clearance straight and at 35 degrees: %.1f mm %s" % (lod, worst[0]*1000, worst[1:]))
    return out, B0
def facts(T_, B0):
    P0, C0, I0 = T_[0][1:4]; lamps = []
    for sid, grp, sd, pos, col, pts in LENS:
        if sid == 13: lamps.append(dict(group=grp, lamp=sid, side=sd, position=pos, colour=col, centre=r4((.40, 2.04, .30-DY)), facing=[0.0, 1.0, 0.0], width_m=.114, height_m=.114)); continue
        q = [gl_(p) for p in pts]; n = (q[1]-q[0]).cross(q[3]-q[0]).normalized(); lamps.append(dict(group=grp, lamp=sid, side=sd, position=pos, colour=col, centre=r4(sum(q, V((0, 0, 0)))/4), facing=r4(n), width_m=round((q[1]-q[0]).length, 4), height_m=round((q[3]-q[0]).length, 4)))
    lamps.sort(key=lambda l: (l["lamp"], l["position"] != "front", l["side"] != "left")); area_ = lambda g: round(sum(float(np.linalg.norm(np.cross(P0[t[1]]-P0[t[0]], P0[t[2]]-P0[t[0]])))/2 for t in I0 if C0[t[0], 1] == g), 3)
    head = subprocess.run(["git", "-C", HERE, "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip(); f = lambda n: dict(file=n, sha256=sha(EX+n)); pv = HERE+"/preview.png"
    Ln, Wd = round(float(B0[1]-B0[0]), 3), round(float(2*B0[2]), 3); z1, z2 = WZ_
    d = dict(schema="metrum-model-facts", version=3, kind="vehicle", name=N, path="vehicles/van/"+N, source=dict(commit=head, dirty=True, blender=bpy.app.version_string.split()[0]), license="CC-BY-4.0", bounds=dict(min=r4(P0.min(0)), max=r4(P0.max(0))),
        body={"class": "van", "length_m": Ln, "width_m": Wd, "width_mirrors_m": round(float(P0[:, 0].max()-P0[:, 0].min()), 3), "height_m": round(float(P0[:, 1].max()), 3), "wheelbase_m": round(z1-z2, 3), "front_overhang_m": round(Ln/2-z1, 3), "rear_overhang_m": round(Ln/2+z2, 3), "ground_clearance_m": .01},
        axles=[dict(z=z1, track_m=2*WX, steer=True, twin=False), dict(z=z2, track_m=2*WX, steer=False, twin=False)],
        wheels=[dict(id="wheel_"+a+"_"+s, part=1+i*2+k, axle=i, side=s, centre=[WX*(1-2*k), .35, WZ_[i]], radius_m=.35, width_m=.22, steer=i == 0) for i, a in enumerate(("front", "rear")) for k, s in enumerate(("left", "right"))],
        attributes=dict(set="COLOR_0", r="part", g="surface", b="paint", version=1), lamps=lamps, glass=[dict(group=g, id=i, area_m2=area_(i)) for g, i in (("glass_windscreen", 32), ("glass_front_side", 33))],
        cargo=dict(min=r4((-.60, .96, -(2.0+DY))), max=r4((.60, 1.88, -(.45+DY))), door="rear"), doors=[dict(side=s, row="front", centre=r4((g*.645, 0, .76-DY)), width_m=1.13) for s, g in (("left", 1), ("right", -1))],
        coupling=None, interior=None, lods=[dict(file="%s_lod%d.glb" % (N, i), triangles=len(T_[i][3]), sha256=sha("%s%s_lod%d.glb" % (EX, N, i)), wheel_parts=i < 2, lamp_ids=i < 3, glass_ids=i < 3) for i in range(4)],
        textures=dict(orm=f(N+"_orm.png"), emission=f(N+"_emission.png"), normal=f(N+"_normal.png")), variants=[dict(name="orange", albedo=f(N+"_albedo_orange.png"), paint=False)], default_variant="orange", preview=dict(file="preview.png", sha256=sha(pv) if os.path.exists(pv) else "0"*64))
    json.dump(d, open(EX+N+".model.json", "w"), indent=2, ensure_ascii=False)
textures(); TI = []
for i in range(4):
    b = tier(i); [setattr(v, "co", v.co+V((0, DY, 0))) for v in b.bm.verts]; TI.append(export(b, i))
rep, B0 = check(TI); facts(TI, B0); open(HERE+"/checks.txt", "w").write("\n".join(rep)+"\n"); print("\n".join(rep))
