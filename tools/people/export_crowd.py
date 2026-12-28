# SPDX-License-Identifier: GPL-3.0-or-later
"""Bakes the crowd's figures (crowd.py) in the layout the walkers' shader reads (docs/traffic.md
"Walker drawing"): a rest mesh standing, the walk as a texture of offsets, the palette, and
`<name>_shapes.exr`, the offsets of the three body shapes, a row each: heavy, old, muscular. The ride,
`<name>_vat_ride.exr`, is one turn of the cranks from the right pedal up, on the places of
tools/bicycles.py RIDER, with `<name>_ride_shapes.exr` for the seated body. `<name>_vat_umbrella.exr` is the
walk with an umbrella in the right hand, which keeps still; printed is where it holds it (umbrella.gdshader).

    blender -b --factory-startup -P tools/people/export_crowd.py -- godot/assets/models/people/crowd [umbrella|scooter|react]

With `umbrella` that walk alone is baked, with `scooter` the stand on the e-scooter (tools/scooter_model.py):
`<name>_vat_scooter.exr` and `<name>_scooter_shapes.exr`, with `react` how they react to the player
(reactions.py), `<name>_vat_react.exr`.
"""
import sys, os; HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.dirname(HERE)]
import bpy, json; import numpy as np; import crowd; from people import SI; from pose import *; from clips import gait, leg; from bicycles import RIDER; from reactions import reactions
OUT = sys.argv[sys.argv.index("--")+1]; os.makedirs(OUT, exist_ok=True); FRAMES = 30; ONLY = sys.argv[-1] if sys.argv[-1] in ("umbrella", "scooter", "react") else ""
# sRGB: what the game does not recolour keeps these; the top, trousers and hair are each walker's own
PALETTE = dict(skin=(.86, .69, .60), top=(.36, .42, .52), layer=(.82, .82, .80), trousers=(.24, .28, .36), shoes=(.17, .16, .16), sole=(.72, .71, .68), hair=(.36, .27, .19), white=(.86, .85, .83), iris=(.34, .42, .48), pupil=(.06, .06, .06), band=(.8, .8, .8), trim=(.15, .15, .16))
def write(path, clip):
    """Offsets, a row a frame, the first on top."""
    high, wide, _ = clip.shape; image = bpy.data.images.new("clip", wide, high, float_buffer=True, is_data=True); image.colorspace_settings.name = "Non-Color"
    px = np.ones((high, wide, 4), "f4"); px[..., :3] = clip[::-1]; image.pixels = px.ravel(); image.filepath_raw = path; image.file_format = "OPEN_EXR"; image.save()
def between(a, c):
    """The shortest turn that takes direction a to c."""
    a, c = unit(a), unit(c); v = np.cross(a, c); K = A([[0, -v[2], v[1]], [v[2], 0, -v[0]], [-v[1], v[0], 0]]); return np.eye(3)+K+K@K/(1+a@c)
def arm(b, R, M, sd, s, wrist, pole):
    """Turns the arm in `R` so that the wrist is there, the elbow towards `pole`; returns by how much it is too short."""
    m = A([sd, 1, 1]); G = M["chest"][0]; sh = G@(b.SH*m)+M["chest"][1]; u, v = (b.EL-b.SH)*m, (b.WR-b.EL)*m; l1, l2 = np.linalg.norm(u), np.linalg.norm(v); d = wrist-sh; far = np.linalg.norm(d); D = min(far, (l1+l2)*.998); d = unit(d)
    al = np.arccos(np.clip((l1*l1+D*D-l2*l2)/(2*l1*D), -1, 1)); w = unit(A(pole)-d*(A(pole)@d)); e = l1*(d*np.cos(al)+w*np.sin(al)); U, L = between(u, e), between(v, d*D-e); R["arm"+s], R["fore"+s] = G.T@U, U.T@L; return far-l1-l2
def ride(b, n):
    """Seated, a foot on each pedal and the hands on the grips; in the body's own metres, forward -y."""
    k = 1/b.size; at = lambda side, y, z: A([side, -z, y])*k; mid = b.HIP*A([0, 1, 1]); base = joints(b)["hips"]; out = []; short = [0, 0]
    seat = at(0, RIDER["saddle"][0]+.085, RIDER["saddle"][1]); ball = A([0, -.115*b.size_shoe, -b.AN[2]])
    for i in range(n):
        a = 2*np.pi*i/(n-1); Rh = rot(Z, 1.4*np.sin(a))@rot(X, 9); hips = seat+Rh@(base-mid); R = {"hips": Rh, "spine": rot(X, 5), "chest": rot(X, 6), "neck": rot(X, -9), "head": rot(X, -9)}
        for sd, s, up in ((-1, ".R", 1), (1, ".L", -1)):
            c, r = RIDER["crank"], RIDER["crank_length"]; pitch = -9+6*up*np.sin(a)-6*(1-up*np.cos(a))/2; pedal = at(sd*RIDER["pedal_side"], c[0]+up*r*np.cos(a)+.012, c[1]+up*r*np.sin(a))
            h = hips+Rh@(b.HIP*A([sd, 1, 1])-base); ankle = pedal-rot(X, -pitch)@ball; T, Q, F = leg(b, Rh, h, ankle, pitch, sd); R["thigh"+s], R["shin"+s], R["foot"+s] = Rh.T@T, T.T@Q, Q.T@F
            m = A([sd, 1, 1]); short[0] = max(short[0], np.linalg.norm(ankle-h)-np.linalg.norm(b.KN-b.HIP)-np.linalg.norm(b.AN-b.KN))
            M = matrices(b, R, hips-base); short[1] = max(short[1], arm(b, R, M, sd, s, at(sd*RIDER["grip_side"], RIDER["grip"][0]+.035, RIDER["grip"][1]-.075), (sd*.55, .35, -1.)))
        out.append((R, hips-base))
    print("RIDE short of the pedals by %.0f mm, of the grips by %.0f mm" % tuple(1000*b.size*max(q, 0) for q in short)); return out
DECK = .1625
def scooter(b, n):
    """Standing on the e-scooter, the left foot ahead and the hands on its grips, giving a little with the road."""
    k = 1/b.size; at = lambda side, y, z: A([side, -z, y])*k; mid = b.HIP*A([0, 1, 1]); base = joints(b)["hips"]; out = []; short = [0, 0]
    for i in range(n):
        a = 2*np.pi*i/(n-1); Rh = rot(Z, -7+1.2*np.sin(a))@rot(X, 3); hips = A([.006*k*np.sin(a), .10*k, DECK*k+base[2]*.957+.006*k*np.cos(a)]); R = {"hips": Rh, "spine": rot(X, 5), "chest": rot(Z, 5)@rot(X, 4), "neck": rot(X, -6), "head": rot(X, -5)}
        for sd, s, z in ((-1, ".R", -.235), (1, ".L", .065)):
            m = A([sd, 1, 1]); ankle = at(sd*.045, DECK+b.AN[2]*b.size, z); h = hips+Rh@(b.HIP*m-base); T, Q, F = leg(b, Rh, h, ankle, 0, sd); R["thigh"+s], R["shin"+s], R["foot"+s] = Rh.T@T, T.T@Q, Q.T@F
            short[0] = max(short[0], np.linalg.norm(ankle-h)-np.linalg.norm(b.KN-b.HIP)-np.linalg.norm(b.AN-b.KN))
            M = matrices(b, R, hips-base); short[1] = max(short[1], arm(b, R, M, sd, s, at(sd*.216, 1.150, .104), (sd*.75, .5, -1.)))
        out.append((R, hips-base))
    print("SCOOTER short of the deck by %.0f mm, of the grips by %.0f mm" % tuple(1000*b.size*max(q, 0) for q in short)); return out
def umbrella(b, G):
    """The walk `G` with the right hand held before the shoulder; also the middle of its grip, in metres."""
    k = b.SH[2]/1.404; wrist = A([-.17, -.235, 1.10])*k; m = A([-1, 1, 1]); out = []; grips = []
    for R, mv in G:
        R = dict(R); R["clav.R"] = rot(Y, -6); M = matrices(b, R, mv); sh = M["clav.R"][0]@(b.SH*m)+M["clav.R"][1]; u, v = (b.EL-b.SH)*m, (b.WR-b.EL)*m; l1, l2 = np.linalg.norm(u), np.linalg.norm(v)
        d = wrist-sh; D = min(np.linalg.norm(d), (l1+l2)*.998); d = unit(d); al = np.arccos(np.clip((l1*l1+D*D-l2*l2)/(2*l1*D), -1, 1)); w = A([-.35, .5, -1.]); w = unit(w-d*(w@d)); e = l1*(d*np.cos(al)+w*np.sin(al))
        U, L = between(u, e), between(v, d*D-e); C = M["clav.R"][0]; R["arm.R"], R["fore.R"] = C.T@U, U.T@L; out.append((R, mv)); grips.append(wrist+unit(d*D-e)*.085*k)
    g = np.mean(grips, 0)*b.size; print("GRIP right %.3f up %.3f forward %.3f, strays %.0f mm" % (-g[0], g[2], -g[1], 1000*np.ptp(grips, 0).max())); return out
flip = lambda P: np.stack([P[:, 0], P[:, 2], -P[:, 1]], 1).astype("f4")
for who, outfit, hair, stride in crowd.WHO:
    name = f"{who}_{outfit}"; bpy.ops.wm.read_factory_settings(use_empty=True); b, P, F, S, C, W = crowd.figure(who, outfit, hair); z = b.size; R, mv = poses(b)["stand"]
    at = lambda Q, R, mv: skin(b, Q, W, R, mv)*z
    rest = at(P, R, mv); n = len(P); me = bpy.data.meshes.new(name); me.from_pydata([tuple(map(float, v)) for v in rest], [], F); me.polygons.foreach_set("use_smooth", [True]*len(F))
    u0, u1 = me.uv_layers.new(name="UVMap"), me.uv_layers.new(name="UVMap_VertexID"); c = me.color_attributes.new("tint", "FLOAT_COLOR", "POINT"); t = np.ones((n, 4)); t[:, :3] = np.clip(C, 0, 1); c.data.foreach_set("color", t.ravel()); me.color_attributes.active_color = c; me.color_attributes.render_color_index = 0
    for f, s in zip(me.polygons, S):
        for l, v in zip(f.loop_indices, f.vertices): u0.data[l].uv = ((s+.5)/16, .5); u1.data[l].uv = ((v+.5)/n, .5)
    me.materials.append(bpy.data.materials.new("cloth")); ob = bpy.data.objects.new(name, me); bpy.context.scene.collection.objects.link(ob); ob.select_set(True)
    if not ONLY: bpy.ops.export_scene.gltf(filepath=f"{OUT}/{name}_walk_rest.gltf", export_format="GLTF_SEPARATE", export_yup=True, use_selection=True, export_animations=False, export_vertex_color="ACTIVE", export_all_vertex_colors=False)
    def riding(G, name_of):
        write(f"{OUT}/{name}_vat_{name_of}.exr", np.stack([flip(at(P, r, m)-rest) for r, m in G]))
        write(f"{OUT}/{name}_{name_of}_shapes.exr", np.stack([np.mean([flip(at(P+d, r, m)-at(P, r, m)) for r, m in G[:-1:4]], 0) for d in (b.heavy(P), b.old(P), b.muscular(P))]))
    if ONLY in ("", "react"): write(f"{OUT}/{name}_vat_react.exr", np.stack([flip(V-(0, 0, min(V[:, 2].min(), 0))-rest) for V in (at(P, r, m) for r, m in reactions(b, arm))]))     # nothing of them in the ground
    if ONLY == "react": continue
    if ONLY != "umbrella": riding(scooter(b, FRAMES), "scooter")
    if ONLY == "scooter": continue
    # the walk begins as the left foot lands, one row more than the cycle so that the last is the first again
    G = gait(b, "walk", stride/z, FRAMES-1); G.append(G[0]); H = umbrella(b, G); write(f"{OUT}/{name}_vat_umbrella.exr", np.stack([flip(at(P, r, m)-rest) for r, m in H]))
    if ONLY: continue
    write(f"{OUT}/{name}_vat_walk.exr", np.stack([flip(at(P, r, m)-rest) for r, m in G]))
    write(f"{OUT}/{name}_shapes.exr", np.stack([flip(at(P+d, R, mv)-rest) for d in (b.heavy(P), b.old(P), b.muscular(P))]))
    riding(ride(b, FRAMES), "ride")
    im = bpy.data.images.new("palette", 16, 1, alpha=True); px = np.ones((16, 4), "f4")
    for k, i in SI.items(): px[i, :3] = PALETTE[k]
    im.pixels = px.ravel(); im.filepath_raw = f"{OUT}/{name}_palette.png"; im.file_format = "PNG"; im.save()
    g = json.load(open(f"{OUT}/{name}_walk_rest.gltf")); print("CROWD", name, "points", n, "drawn points", g["accessors"][0]["count"], "triangles", len(F), "tall", rest[:, 2].max().round(3), "lowest", rest[:, 2].min().round(3), list(g["meshes"][0]["primitives"][0]["attributes"]))
