# SPDX-License-Identifier: GPL-2.0-only

"""ELÄ hospital, LOD0-3: Blender -b --python build.py [-- norender]. Front faces -Y."""
import math, os, sys
import bmesh, bpy
from mathutils import Vector as V, Matrix
from mathutils.geometry import tessellate_polygon
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [HERE, os.path.join(HERE, "..", "scripts")]
sys.dont_write_bytecode = True
import asset_build, facade_atlas as L, signs
NAME, KIND, EMERGENCY = "ELÄ", "SAIRAALA", "PÄIVYSTYS"          # the signs
asset_build.check_toolchain()
A = asset_build.Asset(L.ASSET, HERE, L.VARIANTS, L.DEFAULT_VARIANT)

G, F, POD, N = 4.2, 3.6, 8.4, 4
PX, PY, WX, WY = (-41.0, 17.0), (-8.0, 22.0), (-36.2, 14.2), (3.0, 19.0)
TOP = POD + N * F; DECK = TOP + 4.2; C = (-25.0, 11.0); RD, RN = 11.0, 12.5
STAIR = (-7.4, -.2); BALC = (-25.4, 3.4)                        # stair volume; left edges of the balcony stacks
MAIN_X, AMB_Y, STORE_Y, STAFF_Y = -14.0, 4.6, 19.0, 14.2        # door centres


class Build:
    def __init__(s): s.bm = bmesh.new(); s.uv = s.bm.loops.layers.uv.new("UVMap"); s.new()
    def new(s): s.d = {}
    def vert(s, p):
        k = tuple(round(c, 5) for c in p)
        if k not in s.d: s.d[k] = s.bm.verts.new(p)
        return s.d[k]
    def face(s, pts, uvs):
        vs = [s.vert(p) for p in pts]
        f = s.bm.faces.new(vs)
        for l, u in zip(f.loops, uvs): l[s.uv].uv = u
        return f
    def flat(s, pts, sw):
        """Any face in one plain colour, spread over the middle of its swatch."""
        x, y, w, h = L.SWATCH[sw]; n = len(pts)
        if n > 4:                                              # large outline: real proportions, or the normal map's tangents break
            ex = [max(p[i] for p in pts)-min(p[i] for p in pts) for i in range(3)]; i, j = sorted(sorted(range(3), key=lambda k: -ex[k])[:2]); lo = [min(p[k] for p in pts) for k in range(3)]; m = max(ex)
            return s.face(pts, [((x+w*(.2+.6*(p[i]-lo[i])/m))/L.SIZE, (y+h*(.2+.6*(p[j]-lo[j])/m))/L.SIZE) for p in pts])
        q = [(x + w * (.5 + .3 * math.cos(6.283 * (i + .5) / n)), y + h * (.5 + .3 * math.sin(6.283 * (i + .5) / n))) for i in range(n)]
        s.face(pts, [(a / L.SIZE, b / L.SIZE) for a, b in q])
    def region(s, pts, name, fu, fv):
        """fu, fv: 0-1 inside region *name*, given a point."""
        x, y, w, h = L.R[name]; e = 1.5
        s.face(pts, [((x + e + (w - 2 * e) * fu(p)) / L.SIZE, (y + e + (h - 2 * e) * fv(p)) / L.SIZE) for p in pts])
    def box(s, a, b, sw, M=None, sides=None):
        """Closed box; sides maps -z +z -y +x +y -x to another swatch."""
        s.new(); (x0, y0, z0), (x1, y1, z1) = a, b
        p = [V(q) for q in ((x0,y0,z0),(x1,y0,z0),(x1,y1,z0),(x0,y1,z0),(x0,y0,z1),(x1,y0,z1),(x1,y1,z1),(x0,y1,z1))]
        if M: p = [M @ q for q in p]
        for k, q in zip(("-z", "+z", "-y", "+x", "+y", "-x"), ((0,3,2,1),(4,5,6,7),(0,1,5,4),(1,2,6,5),(2,3,7,6),(3,0,4,7))):
            s.flat([p[i] for i in q], (sides or {}).get(k, sw))
    def bar(s, a, b, w, sw):
        a, b = V(a), V(b); d = b - a
        s.box((-w/2, -w/2, 0), (w/2, w/2, d.length), sw, Matrix.Translation(a) @ d.to_track_quat("Z", "Y").to_matrix().to_4x4())
    def ring(s, x0, x1, y0, y1, z0, z1, out, inn, sw):
        """Parapet: a closed rectangular ring."""
        s.new(); o = [(x0-out,y0-out),(x1+out,y0-out),(x1+out,y1+out),(x0-out,y1+out)]; i = [(x0+inn,y0+inn),(x1-inn,y0+inn),(x1-inn,y1-inn),(x0+inn,y1-inn)]
        for k in range(4):
            j = (k + 1) % 4
            for q in (((*o[k],z0),(*o[j],z0),(*o[j],z1),(*o[k],z1)), ((*i[j],z0),(*i[k],z0),(*i[k],z1),(*i[j],z1)), ((*o[k],z1),(*o[j],z1),(*i[j],z1),(*i[k],z1)), ((*o[j],z0),(*o[k],z0),(*i[k],z0),(*i[j],z0))): s.flat(q, sw)
    def disc(s, r, z0, z1, n, top, side, r0=None, z0b=None):
        """Closed disc, or a ring from r0 to r whose outer edge may sit higher (z0b)."""
        s.new(); P = lambda rr, z: [(C[0]+rr*math.cos(2*math.pi*i/n), C[1]+rr*math.sin(2*math.pi*i/n), z) for i in range(n)]
        if r0 is None:
            a, b = P(r, z0), P(r, z1); f = lambda c: (lambda p: .5 + (p[c] - C[c]) / 25.0)
            s.region(b, "pad", f(0), f(1)) if top == "pad" else s.flat(b, top); s.flat(a[::-1], side)
            for i in range(n): s.flat((a[i], a[(i+1)%n], b[(i+1)%n], b[i]), side)
        else:
            dz = z0b or 0; o0, o1, i0, i1 = P(r, z0+dz), P(r, z1+dz), P(r0, z0), P(r0, z1)
            for i in range(n):
                j = (i+1) % n
                for q in ((i1[i],o1[i],o1[j],i1[j]), (i0[j],o0[j],o0[i],i0[i]), (o0[i],o0[j],o1[j],o1[i]), (i0[j],i0[i],i1[i],i1[j])): s.flat(q, top)
    def word(s, text, size, x, y, z, depth, n, sw="sign", axis="x"):
        """Upright solid letters centred on x, back at y, reading toward -Y."""
        w, shapes = signs.word(text, n); x0 = x - w * size / 2
        for loops in shapes:
            s.new(); P = lambda p, d: (x0 + p[0]*size, y - d, z + p[1]*size)
            pts = [p for l in loops for p in l]
            for t in tessellate_polygon([[V((*p, 0)) for p in l] for l in loops]):
                a, b, c = (pts[i] for i in t)
                if (b[0]-a[0])*(c[1]-a[1]) - (b[1]-a[1])*(c[0]-a[0]) < 0: b, c = c, b
                s.flat([P(a, depth), P(b, depth), P(c, depth)], sw); s.flat([P(c, 0), P(b, 0), P(a, 0)], sw)
            for l in loops:
                area = sum(l[i-1][0]*l[i][1] - l[i][0]*l[i-1][1] for i in range(len(l)))
                if (area < 0) == (l is loops[0]): l = l[::-1]
                for i in range(len(l)): a, b = l[i-1], l[i]; s.flat([P(a, 0), P(b, 0), P(b, depth), P(a, depth)], sw)

    # ---------------------------------------------------------------- walls
    def shell(s, X, Y, zs, bands, walls, top, bottom="conc"):
        """Closed block. zs: horizontal lines; bands[wall][row] = (band, z of the band's foot, u of bay 0) or a swatch;
        walls[wall] = cells (row, u0, u1, depth, uv) where uv is None (the band itself), 'blank' or a function."""
        s.new(); cor = [(X[0],Y[0]), (X[1],Y[0]), (X[1],Y[1]), (X[0],Y[1])]; rows = len(zs) - 1; lines = {0: [], rows: []}
        for w in range(4):
            o, e = V((*cor[w], 0)), V((*cor[(w+1)%4], 0)); W = (e-o).length; U = (e-o)/W; n = V((U.y, -U.x, 0))
            P = lambda u, z, d=0.0: tuple(o + U*u - n*d + V((0, 0, z)))
            cells = sorted(walls[w], key=lambda c: (c[0], c[1])); full = []
            for r in range(rows):
                u = 0.0
                for c in [c for c in cells if c[0] == r]:
                    if c[1] > u + 1e-6: full.append((r, u, c[1], 0, None))
                    full.append(c); u = c[2]
                if u < W - 1e-6: full.append((r, u, W, 0, None))
            need = {j: sorted({round(q, 5) for c in full if c[0] in (j-1, j) for q in (c[1], c[2])}) for j in range(rows+1)}
            for j in (0, rows): lines[j] += [P(u, zs[j]) for u in need[j][:-1]]
            deep = {(c[0], round(q, 5), k): c[3] for c in full for k, q in ((0, c[1]), (1, c[2]))}
            span = {(c[0], round(c[1], 5), round(c[2], 5)): c[3] for c in full}
            for r, u0, u1, d, uvk in full:
                z0, z1 = zs[r], zs[r+1]; b = bands[w][r]
                if callable(uvk): f = uvk
                elif isinstance(b, str): f = b
                else:
                    y0, nn, h = L.BANDS[b[0]]; fv = lambda z: (y0 + (z-b[1])/h*nn)/L.SIZE
                    if uvk == "blank":      # the plain wall between two bays, centred where the band wraps
                        k = min(1.0, (2.1 if b[0] == "brick" else .84)/(u1-u0)); m = 0 if b[0] == "brick" else .37
                        f = lambda u, z: ((m+(u-(u0+u1)/2)*k)/L.TILE, fv(z))
                    else: f = lambda u, z: ((u-b[2])/L.TILE, fv(z))
                lo = [u for u in need[r] if u0-1e-6 <= u <= u1+1e-6] if d == 0 else [u0, u1]
                hi = [u for u in need[r+1] if u0-1e-6 <= u <= u1+1e-6] if d == 0 else [u0, u1]
                def put(q):
                    pts = [P(u, z, d) for u, z in q]
                    s.flat(pts, f) if isinstance(f, str) else s.face(pts, [f(u, z) for u, z in q])
                i = j = 0
                if len(lo) == len(hi) == 2: put([(u0, z0), (u1, z0), (u1, z1), (u0, z1)]); i, j = 1, 1
                while i < len(lo)-1 or j < len(hi)-1:
                    if j == len(hi)-1 or (i < len(lo)-1 and lo[i+1] <= hi[j+1]): put([(lo[i], z0), (lo[i+1], z0), (hi[j], z1)]); i += 1
                    else: put([(lo[i], z0), (hi[j+1], z1), (hi[j], z1)]); j += 1
                if d:
                    a, e_ = round(u0, 5), round(u1, 5)
                    if deep.get((r, a, 1), 0) != d: s.flat([P(u0,z0), P(u0,z0,d), P(u0,z1,d), P(u0,z1)], "reveal")
                    if deep.get((r, e_, 0), 0) != d: s.flat([P(u1,z0,d), P(u1,z0), P(u1,z1), P(u1,z1,d)], "reveal")
                    if span.get((r-1, a, e_), 0) != d:
                        s.flat([P(u0,z0), P(u1,z0), P(u1,z0,d), P(u0,z0,d)], "reveal" if r else "conc")
                    if span.get((r+1, a, e_), 0) != d: s.flat([P(u0,z1,d), P(u1,z1,d), P(u1,z1), P(u0,z1)], "reveal")
        x, y, w, h = L.R["roof"]
        def cap(ps, flip):
            ps = [p for i, p in enumerate(ps) if (V(p)-V(ps[i-1])).length > 1e-5]
            if flip: s.flat(ps[::-1], bottom)
            elif top == "roof": s.region(ps, "roof", lambda p: (p[0]-X[0])/(X[1]-X[0]), lambda p: (p[1]-Y[0])/(Y[1]-Y[0]))
            else: s.flat(ps, top)
        cap(lines[rows], False); cap(lines[0], True)

    def done(s, name):
        s.bm.verts.index_update(); bmesh.ops.triangulate(s.bm, faces=[f for f in s.bm.faces if len(f.verts) > 4])
        bad = [e for e in s.bm.edges if len(e.link_faces) != 2]
        if bad: raise ValueError("%s open at %s" % (name, [tuple(round(c, 2) for c in e.verts[0].co) for e in bad[:6]]))
        zero = [f for f in s.bm.faces if f.calc_area() < 1e-7]
        if zero: print(name, "ZERO-AREA", [tuple(round(c, 3) for c in f.calc_center_median()) for f in zero])
        me = bpy.data.meshes.new(name); s.bm.to_mesh(me); s.bm.free(); return bpy.data.objects.new(name, me)


def inside(name, u0, w, h):
    """UV function placing a wall cell inside an atlas region."""
    x, y, ww, hh = L.R[name]
    return lambda u, z: ((x + 1.5 + (ww-3)*(u-u0)/w)/L.SIZE, (y + 1.5 + (hh-3)*z/h)/L.SIZE)


def glaze(shift, foot):
    y0, n, h = L.BANDS["glaze"]
    return lambda u, z: ((u - shift)/L.TILE, (y0 + max(0, min(1, (z-foot)/h))*n)/L.SIZE)


def build_lod(lod):
    B = Build(); near = lod < 2; D = .2 if near else 0
    # ------------------------------------------------ base, two storeys of brick
    zs = [0, 1.0, 2.9, 5.2, 7.1, 8.4] if near else [0, 2.9, 7.1, 8.4]
    foot = [-1.3, -1.3, 2.9, 2.9, 7.1] if near else [-1.3, 2.9, 7.1]; r1, r2 = (1, 3) if near else (0, 1)
    def bays(n, m, skip1=(), skip2=()):
        if not near: return []
        return [(r, m+k*4.8+1.1, m+k*4.8+3.7, D, None) for r, sk in ((r1, skip1), (r2, skip2)) for k in range(n) if k not in sk]
    lob = []                                                   # glazed entrance hall, u 17.4-36.6
    for r in range(len(zs)-2):
        for a, b, sh in ((17.4, 24.6, 10.2), (24.6, 25.6, 16.2), (25.6, 28.4, 17.2), (28.4, 29.4, 21.2), (29.4, 36.6, 22.2)):
            if a == 25.6 and zs[r+1] <= 2.9: lob.append((r, a, b, D, inside("door_main", a, 2.8, 2.9)))
            else: lob.append((r, a, b, D, glaze(sh, zs[r] if near else (0 if r == 0 else 3.3))))
    if near:                                                   # plain brick beside the hall
        for r in range(4): lob += [(r, 14.9, 16.15, 0, "blank"), (r, 16.15, 17.4, 0, "blank"), (r, 36.6, 38.6, 0, "blank")]
    else:
        for r in (0, 1): lob += [(r, 14.6, 17.4, 0, "blank"), (r, 36.6, 38.6, 0, "blank")]
    front = bays(12, .2, range(3, 8), range(3, 8)) + lob
    def sidedoor(name, c, w, k, m):
        out = []; lo = m+k*4.8+.9; hi = m+k*4.8+3.9
        a, b = c-w/2, c+w/2; lo, hi = min(lo, a), max(hi, b)
        for r in range(2 if near else 1):
            if near and r == 0: out.append((r, a, b, D, inside(name, a, w, 2.9))); continue
            if a > lo+.01: out.append((r, lo, a, 0, "blank"))
            out.append((r, a, b, D, inside(name, a, w, 2.9)))
            if hi > b+.01: out.append((r, b, hi, 0, "blank"))
        return out
    y = PY[0]
    if lod == 3: sidedoor = lambda *a: []                      # too far to tell a door from a window
    east = bays(6, .6, (2, 4, 5)) + sidedoor("door_amb", AMB_Y-y, 3.2, 2, .6) + sidedoor("door_staff", STAFF_Y-y, 1.1, 4, .6) + sidedoor("door_store", STORE_Y-y, 3.2, 5, .6)
    bands = [[("brick", f, m) for f in foot] for m in (.2, .6, .2, .6)]
    B.shell(PX, PY, zs, bands, [front, east, bays(12, .2) if lod == 0 else [], bays(6, .6) if lod == 0 else []], "roof")
    def parapet(X, Y, z, sw):                                  # a plain lid far away
        if lod < 3: B.ring(*X, *Y, z-.1, z+.96, .06, .35, sw)
        else: B.box((X[0]-.06, Y[0]-.06, z-.1), (X[1]+.06, Y[1]+.06, z+.96), sw, sides={"+z": "bitumen"})
    parapet(PX, PY, POD, "dark")
    if near:                                                   # floor in each recessed doorway
        B.box((MAIN_X-1.39, PY[0]+.005, 0), (MAIN_X+1.39, PY[0]+.3, .02), "conc")
        for c, w in ((AMB_Y, 3.2), (STAFF_Y, 1.1), (STORE_Y, 3.2)): B.box((PX[1]-.3, c-w/2+.01, 0), (PX[1]-.005, c+w/2-.01, .02), "conc")
    if lod < 3:
        for x in (-30, -22, -14, -6, 2, 10):
            B.box((x-1.2, -5.2, POD-.05), (x+1.2, -2.8, POD+.5), "seam", sides={"+z": "glass"} if lod else None)
            if lod == 0: B.box((x-1.05, -5.05, POD+.4), (x+1.05, -2.95, POD+.62), "glass")
    # ------------------------------------------------ ward block
    if near:
        zs = [POD-.2]; ft = []
        for k in range(N): zs += [POD+k*F+.85, POD+k*F+2.75]; ft += [POD+k*F-.85]*2
        zs.append(TOP); ft.append(TOP-.85)
    else: zs = [POD-.2] + [POD+k*F+2.75 for k in range(N)] + [TOP]; ft = [POD+k*F-.85 for k in range(N+1)]
    hid = (8, 9)
    win = lambda skip: [(2*k+1, i*3.6+.8, i*3.6+2.8, D, None) for k in range(N) for i in range(14) if i not in skip] if near else []
    lb = L.BANDS["larch"]
    gc = []
    y0, n, h = lb
    def boards(r, a, b, shift):
        z0, z1 = zs[r], zs[r+1]
        return (r, a, b, 0, lambda u, z: ((u+shift)/L.TILE, (y0+n*(.03+.94*(z-z0)/(z1-z0)))/L.SIZE))
    x0, w0 = 512/L.SIZE - 1.3/L.TILE, 2.6/L.TILE
    for r in range(len(zs)-1):
        isw = near and r % 2 == 1
        if isw or (not near and r < N):
            z0, z1 = (zs[r], zs[r+1]) if near else (zs[r+1]-1.9, zs[r+1])
            v = lambda z, z0=z0, z1=z1: (y0 + n*(.3+2.7*(z-z0)/(z1-z0))/h)/L.SIZE
            gc += [boards(r, 0, 5.5, .2), boards(r, 5.5, 6.7, -5.3), boards(r, 9.3, 10.5, -8.9), boards(r, 10.5, 16, -10.4)]
            if near: gc.append((r, 6.7, 9.3, D, lambda u, z, v=v: (x0+w0*(u-6.7)/2.6, v(z))))
            else: gc.append((r, 6.7, 9.3, 0, lambda u, z, a=zs[r], b=zs[r+1]: (x0+w0*(u-6.7)/2.6, (y0+n*(.02+.80*(z-a)/(b-a)))/L.SIZE)))
        else: gc += [boards(r, 0, 5.5, .2), boards(r, 5.5, 10.5, -5.3), boards(r, 10.5, 16, -10.4)]
    wb = [("ward", f, 0) for f in ft]
    lbw = wb
    if not near: lbw = [("larch", zs[r+1]-3.6 if r < N else TOP-3.63, .8) for r in range(N+1)]; gc = []
    B.shell(WX, WY, zs, [wb, lbw, wb, lbw], [win(hid), gc, win(()) if lod == 0 else [], gc], "roof")
    parapet(WX, WY, TOP, "seam")
    if lod == 0:                                               # slatted gables
        for x, sg in ((WX[1], 1), (WX[0], -1)):
            for i in range(29):
                yy = WY[0]+.25+i*.55
                if abs(yy-11) > 1.5: B.box((min(x-.04*sg, x+.12*sg), yy-.05, POD-.05), (max(x-.04*sg, x+.12*sg), yy+.05, TOP-.02), "larch")
    # ------------------------------------------------ glazed stairwell in front of the ward block
    a, b = STAIR; zz = [POD-.2, POD] + [POD+k*F for k in range(1, N+1)] + [TOP+1.6]
    rows = ["teal"] + [("glaze", POD+k*F, 0) for k in range(N)] + ["teal"]
    B.shell((a, b), (1.4, 3.3), zz, [rows]+[["teal"]*6]*3, [[], [], [], []], "teal", "teal")
    if lod < 3:
        for x in (a-.2, b-.1): B.box((x, 1.0, POD-.05), (x+.3, 3.15, TOP+1.7), "teal")
        B.box((a-.3, .9, TOP+1.6), (b+.3, 3.5, TOP+1.95), "teal_dark")
    # ------------------------------------------------ balconies, two stacks of two wards each
    for x in BALC:
        for k in range(N):
            z = POD+k*F
            if k and near: B.box((x-.05, 1.35, z-.16), (x+7.25, 3.05, z+.04), "panel", sides={"-z": "soffit"})
            if near: B.box((x-.02, 1.38, z+.10), (x+7.22, 1.44, z+1.06), "frost")
            elif lod == 2 or k: B.box((x-.02, 1.38, z-.16), (x+7.22, 3.05, z+.9), "frost", sides={"+z": "seam", "-z": "soffit"})
            if lod == 0:
                B.bar((x, 1.40, z+1.12), (x+7.2, 1.40, z+1.12), .07, "steel")
                for q in (1.8, 5.4): B.box((x+q-.03, 1.36, z+.02), (x+q+.03, 1.46, z+1.08), "steel")
        if lod < 3:
            B.box((x-.15, 1.2, TOP-.35), (x+7.35, 3.05, TOP-.12), "panel", sides={"-z": "soffit"})
            for q in (-.1, 3.52, 7.14) if near else (-.1, 7.14): B.box((x+q, 1.3, POD-.05), (x+q+.16, 3.04, TOP-.2), "panel")
    # ------------------------------------------------ plant room, lift tower, bridge
    B.box((3, 6, TOP-.05), (13, 16, TOP+3.5), "dark")
    if lod == 0:
        for i in range(7): B.box((2.9, 5.9, TOP+.35+.44*i), (13.1, 16.1, TOP+.47+.44*i), "dark")
    if lod < 3:
        for x in (5, 8, 11): B.box((x-.8, 9, TOP+3.45), (x+.8, 12, TOP+4.0), "steel")
    B.box((-7, 8, TOP-.05), (-1, 14, DECK+3.4), "teal")
    B.box((-7.15, 7.85, DECK+3.3), (-.85, 14.15, DECK+3.6), "teal_dark")
    if lod < 3:
        for k in range(3): B.box((-5.2, 7.94, DECK-3+k*2), (-2.8, 8.1, DECK-1.6+k*2), "glass")
        B.box((-14.3, 9.4, DECK-.25), (-6.9, 12.6, DECK+.004), "deck")
    if near: B.box((-7.06, 9.6, DECK), (-6.9, 12.4, DECK+2.5), "glass")
    if lod == 0:
        B.box((-7.09, 10.96, DECK), (-6.9, 11.04, DECK+2.5), "steel")
        for yy in (9.45, 12.55):
            for x in (-14, -11.7, -9.4, -7.2): B.bar((x, yy, DECK-.02), (x, yy, DECK+1.05), .06, "steel")
            for z in (.55, 1.08): B.bar((-14.05, yy, DECK+z), (-7.05, yy, DECK+z), .05, "steel")
    # ------------------------------------------------ helipad
    if near:
        nn = 48 if lod == 0 else 24
        B.disc(RD, DECK-.45, DECK, nn, "pad", "steel")
        B.disc(RN, DECK-.26, DECK-.18, nn, "net", "net", r0=RD-.05, z0b=.13)
        B.disc(10.7, DECK-.02, DECK+.02, nn, "mark", "mark", r0=10.0)
        for x0_, y0_, x1_, y1_ in ((-1.55, -4.55, 1.55, 4.55), (-4.55, -1.55, -1.55, 1.55), (1.55, -1.55, 4.55, 1.55)):  # blocks: a cross-shaped outline triangulates wrongly
            B.box((C[0]+x0_, C[1]+y0_, DECK-.02), (C[0]+x1_, C[1]+y1_, DECK+.02), "mark")
        for x0_, y0_, x1_, y1_ in ((-.95,-1.5,-.4,1.5), (.4,-1.5,.95,1.5), (-.45,-.28,.45,.28)):
            B.box((C[0]+x0_, C[1]+y0_, DECK), (C[0]+x1_, C[1]+y1_, DECK+(.034 if x0_ != -.45 else .032)), "red")
    else: B.disc(RN, DECK-.5, DECK, 24 if lod == 2 else 8, "pad", "steel")
    if lod == 0:
        for i in range(24):
            a_ = 2*math.pi*i/24; P = lambda r, z: (C[0]+r*math.cos(a_), C[1]+r*math.sin(a_), z)
            B.bar(P(RD-.1, DECK-.4), P(RN-.02, DECK-.13), .07, "steel")
        for i in range(12):
            a_ = 2*math.pi*(i+.5)/12; x, y_ = C[0]+(RD-.17)*math.cos(a_), C[1]+(RD-.17)*math.sin(a_); B.box((x-.09, y_-.09, DECK-.02), (x+.09, y_+.09, DECK+.06), "green")
    xs = (-34, -28, -22, -16) if near else (-34, -16)
    if lod == 3: xs = (); B.box((-33, 5, TOP), (-17, 17, DECK-.45), "steel")
    for x in xs:
        for yy in (4.6, 17.4): B.box((x-.17, yy-.17, TOP-.05), (x+.17, yy+.17, DECK-.42), "steel")
        if near:
            e = math.sqrt(RD*RD-(x-C[0])**2)-.3; B.box((x-.15, C[1]-e, DECK-.85), (x+.15, C[1]+e, DECK-.44), "steel")
    if near:
        for yy in (4.6, 17.4): B.box((-34.2, yy-.13, DECK-.86), (-15.8, yy+.13, DECK-.46), "steel")
    if lod == 0:
        for yy in (4.6, 17.4):
            for x in (-34, -28, -22): B.bar((x, yy, TOP+.2), (x+6, yy, DECK-.8), .14, "steel")
        for k in range(14): B.box((-15.4+k*.29, 17.6, DECK-.3*(k+1)), (-15.05+k*.29, 18.6, DECK-.3*(k+1)+.05), "steel")
        for yy in (17.62, 18.58): B.bar((-15.4, yy, DECK-.32), (-11.3, yy, DECK-4.2), .1, "steel")
        B.bar((12.4, 15.4, TOP+3.4), (12.4, 15.4, TOP+6), .07, "white"); B.bar((12.4, 15.4, TOP+5.9), (13.6, 15.7, TOP+5.6), .28, "sock")
    # ------------------------------------------------ canopies
    B.box((-21, -15, 3.7), (-7, -7.9, 4.15), "dark", sides={"-z": "soffit"})
    for x in (-20, -8) if lod < 3 else (): B.box((x-.18, -14.4, 0), (x+.18, -14.04, 3.75), "conc")
    B.box((16.9, -3, 4.2), (27.6, 13, 5.0), "panel", sides={"-y": "red", "+x": "red", "+z": "bitumen"})
    for yy in (-2.4, 5, 12.4) if lod < 3 else (): B.box((26.9, yy-.3, 0), (27.5, yy+.3, 4.25), "conc")
    if lod == 0:
        for yy in (-1, 5, 11):
            for x in (20, 24.5): B.box((x-.6, yy-.12, 4.14), (x+.6, yy+.12, 4.22), "lamp")
    # ------------------------------------------------ the name: on brackets clear of the parapet, and over the door
    q = {0: 6, 1: 3, 2: 2, 3: 2}[lod]
    B.word(NAME, 4.2, 7.0, 3.02, TOP+1.5, .34, q)
    if near:
        for z in (TOP+2.0, TOP+5.0): B.box((2.0, 3.0, z), (12.0, 3.12, z+.12), "dark")
        for x in (2.6, 5.6, 8.6, 11.4): B.box((x-.06, 3.1, TOP-.05), (x+.06, 3.24, TOP+5.1), "dark")
        if lod == 0:
            for x in (2.6, 5.6, 8.6, 11.4): B.bar((x, 3.2, TOP+4.9), (x, 5.6, TOP), .09, "dark")
        B.word(KIND, 1.0, MAIN_X, PY[0]+.02, 7.2, .14, 5 if lod == 0 else 2)
        B.word(NAME, 1.5, MAIN_X, -14.7, 4.13, .16, 5 if lod == 0 else 3)
        if lod == 0: B.word(EMERGENCY, .58, 22.3, -2.98, 4.32, .10, 5)
    return B.done("%s_LOD%d" % (L.ASSET, lod))


if __name__ == "__main__":
    if "norender" in sys.argv:
        for o in list(bpy.data.objects): bpy.data.objects.remove(o, do_unlink=True)
        bpy.ops.wm.save_as_mainfile(filepath=os.path.join(HERE, "source.blend"))
        print("STATS", A.build_all(lambda: [], build_lod)); print(A.export_all()); bpy.ops.wm.save_mainfile()
    else: A.main(lambda: print("STATS", A.build_all(lambda: [], build_lod)))
