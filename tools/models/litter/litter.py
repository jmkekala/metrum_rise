# SPDX-License-Identifier: GPL-3.0-or-later
"""Garbage sacks and litter. ./go.sh builds all of it, each sack in a process of its own.

Metres, Z up here, Y up in the GLBs. Every piece lies as it would on the ground, its origin on the
ground under its middle. One mesh, one surface, colours at the corners (COLOR_0, linear): fit for a MultiMesh.
"""
import bpy, bmesh, math, os, random, sys
import numpy as np
from mathutils import Vector as V, Matrix, noise
HERE = os.path.dirname(os.path.abspath(__file__))
bpy.ops.wm.read_factory_settings(use_empty=True)
S = bpy.context.scene
TAU = math.tau
lin = lambda c: tuple((x/255/12.92 if x/255 <= .04045 else ((x/255+.055)/1.055)**2.4) for x in c)
ROUGH = {}
WHAT = sys.argv[sys.argv.index("--")+1]


def material(name, rough):
    m = bpy.data.materials.get(name) or bpy.data.materials.new(name)
    m.use_nodes = True; m.use_backface_culling = False
    n = m.node_tree.nodes; b = n["Principled BSDF"]; b.inputs["Roughness"].default_value = rough
    a = n.new("ShaderNodeVertexColor"); a.layer_name = "Col"
    m.node_tree.links.new(a.outputs[0], b.inputs["Base Color"]); return m


class Piece:
    def __init__(s): s.v = []; s.f = []; s.c = []; s.sm = []
    def face(s, idx, col, smooth=True): s.f.append(tuple(idx)); s.c.append(col); s.sm.append(smooth)
    def verts(s, vs): i = len(s.v); s.v += [V(p) for p in vs]; return i
    def revolve(s, prof, n, col, smooth=True):
        """prof: (radius, height, colour from here on) from bottom to top."""
        i = s.verts([(r*math.cos(TAU*k/n), r*math.sin(TAU*k/n), z) for r, z, _ in prof for k in range(n)])
        for j in range(len(prof)-1):
            for k in range(n):
                a, b = i+j*n+k, i+j*n+(k+1) % n
                s.face((a, b, b+n, a+n), prof[j][2] or col, smooth)
        s.face([i+k for k in reversed(range(n))], prof[0][2] or col, False)
        s.face([i+(len(prof)-1)*n+k for k in range(n)], prof[-1][2] or col, False)
    def grid(s, nu, nv, at, col, smooth=False):
        i = s.verts([at(u/nu, v/nv) for v in range(nv+1) for u in range(nu+1)])
        for v in range(nv):
            for u in range(nu):
                a = i+v*(nu+1)+u
                s.face((a, a+1, a+nu+2, a+nu+1), col((u+.5)/nu, (v+.5)/nv) if callable(col) else col, smooth)
    def box(s, lo, hi, col):
        (x, y, z), (X, Y, Z) = lo, hi
        i = s.verts([(x, y, z), (X, y, z), (X, Y, z), (x, Y, z), (x, y, Z), (X, y, Z), (X, Y, Z), (x, Y, Z)])
        for q in ((3, 2, 1, 0), (4, 5, 6, 7), (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)): s.face([i+k for k in q], col, False)
    def move(s, f): s.v = [V(f(p)) for p in s.v]; return s
    def lie(s): return s.move(lambda p: (p.z, p.y, -p.x))
    def build(s, name, rough):
        me = bpy.data.meshes.new(name); me.from_pydata(s.v, [], s.f); me.update()
        finish(me, name, rough, s.c); me.polygons.foreach_set("use_smooth", s.sm); me.set_sharp_from_angle(angle=math.radians(50))
        o = bpy.data.objects.new(name, me); S.collection.objects.link(o); return ground(o)


def finish(me, name, rough, cols):
    a = me.color_attributes.new("Col", "FLOAT_COLOR", "CORNER")
    for p, c in zip(me.polygons, cols):
        for l in p.loop_indices: a.data[l].color = (*lin(c), 1)
    me.color_attributes.active_color = a; me.materials.clear(); me.materials.append(material("litter_%d" % round(rough*100), rough)); ROUGH[name] = rough


def ground(o):
    vs = o.data.vertices; x = [v.co.x for v in vs]; y = [v.co.y for v in vs]; z = min(v.co.z for v in vs)
    o.data.transform(Matrix.Translation((-(min(x)+max(x))/2, -(min(y)+max(y))/2, -z))); return o


# ---- small pieces
def bottle(name, glass, label, cap, r=.031, h=.225, neck=.0135):
    p = Piece(); w = lambda f: f*h
    p.revolve([(r*.86, 0, glass), (r, w(.03), glass), (r, w(.20), label), (r, w(.50), glass), (r, w(.56), glass), (r*.93, w(.63), glass),
               (neck*1.25, w(.80), glass), (neck, w(.88), glass), (neck, w(.945), cap), (neck*1.14, w(.95), cap), (neck*1.1, w(1), cap)], 14, glass)
    return p.lie().build(name, .16)


def can(name, a, b, crush=0):
    p = Piece(); al = (176, 180, 182)
    hs = np.linspace(.008, .107, 9)
    p.revolve([(.024, 0, al), (.033, .008, a)]+[(.033, z, b if .3 < k/8 < .62 else a) for k, z in enumerate(hs[1:-1], 1)]+[(.033, .107, al), (.0275, .115, al), (.026, .113, al)], 16, a)
    if crush:
        def f(q):
            t = math.sin(math.pi*min(max(q.z/.115, 0), 1)); n = noise.noise(q*38+V((crush, 0, 0)))
            return (q.x*(1-.62*t)+.010*t*math.sin(q.z*70), q.y*(1+.22*t)+n*.006*t, q.z*.86+n*.006)
        p.move(f)
    return p.lie().build(name, .34)


CARD, CARDD, RED = (166, 138, 104), (136, 110, 80), (128, 54, 44)
def blob(p, at, r, col, n=24, wob=0, inner=0):
    """A flat round stain or ring; at(x, y) puts it on the board."""
    i = p.verts([at(math.cos(TAU*k/n)*q*(1+wob*math.sin(k*2.1)+wob*math.sin(k*.9+1)), math.sin(TAU*k/n)*q*(1+wob*math.sin(k*2.1)+wob*math.sin(k*.9+1))) for q in ((r, inner) if inner else (r,)) for k in range(n)])
    if inner: [p.face((i+k, i+(k+1) % n, i+n+(k+1) % n, i+n+k), col, False) for k in range(n)]
    else: p.face(range(i, i+n), col, False)
def poly(p, at, pts, col): i = p.verts([at(x, y) for x, y in pts]); p.face(range(i, i+len(pts)), col, False)
def pizza(open_):
    p = Piece(); w = .165; h = .038
    p.box((-w, -w, 0), (w, w, .004), CARD)
    for a in range(4):
        R = Matrix.Rotation(a*math.pi/2, 3, "Z"); i = p.verts([R @ V(q) for q in ((-w, -w, 0), (w, -w, 0), (w, -w, h), (-w, -w, h))]); p.face((i, i+1, i+2, i+3), CARD if a % 2 else CARDD, False)
    if not open_:
        dent = lambda x, y: h+.0015-.010*math.exp(-((x/w/2-.12)**2+(y/w/2+.1)**2)*22)
        p.grid(8, 8, lambda u, v: ((u-.5)*2*w, (v-.5)*2*w, dent((u-.5)*2*w, (v-.5)*2*w)), CARD)
        up = lambda x, y: (x, y, dent(x, y)+.0022)
        blob(p, up, .088, RED, 28, 0, .076)
        poly(p, up, [(-.040, .036), (.040, .036), (.046, .046), (.036, .054), (-.036, .054), (-.046, .046)], RED); poly(p, up, [(-.036, .029), (0, -.058), (.036, .029)], RED)
        for y in (-.150, .150): poly(p, up, [(-.150, y-.003), (.150, y-.003), (.150, y+.003), (-.150, y+.003)], RED)
    else:
        a = math.radians(152); at = lambda u, v, t=0: ((u-.5)*2*w, w-math.cos(a)*v*2*w, h+math.sin(a)*v*2*w*.98-.055*v*v+.006*math.sin(u*5)*v+t)
        p.grid(6, 6, lambda u, v: at(u, v), CARD); blob(p, lambda x, y: at(.5+x/w/2, .5+y/w/2, .003), .098, (158, 122, 80), 26, .06)
        blob(p, lambda x, y: (x, y, .0062), .118, (150, 114, 76), 26, .05); blob(p, lambda x, y: (x*1.1+.02, y-.02, .0078), .066, (122, 86, 54), 20, .10)
        for t0, r0 in ((.5, .118), (2.3, .125), (4.4, .112)):    # crusts left over
            k = 8; i = p.verts([(math.cos(t0+j*.085)*(r0+math.cos(q)*.011), math.sin(t0+j*.085)*(r0+math.cos(q)*.011), .013+math.sin(q)*.009*(1 if 0 < j < k else .5)) for j in range(k+1) for q in (0, 1.3, 2.6, 3.9, 5.1)])
            for j in range(k):
                for q in range(5): p.face((i+j*5+q, i+j*5+(q+1) % 5, i+j*5+5+(q+1) % 5, i+j*5+5+q), (134, 92, 54) if q < 3 else (178, 146, 104))
            p.face([i+q for q in range(5)], (188, 162, 122), False); p.face([i+k*5+q for q in reversed(range(5))], (188, 162, 122), False)
    return p.build("pizza_box_open" if open_ else "pizza_box", .85)


def crumple(name, r, col, seed):
    bm = bmesh.new(); bmesh.ops.create_icosphere(bm, subdivisions=3, radius=1); p = Piece()
    for v in bm.verts:
        d = v.co.normalized(); k = 1
        for a in range(9):
            q = V((math.sin(a*2.4+seed), math.cos(a*3.7+seed), math.sin(a*5.1+seed*2))).normalized(); k = min(k, (.80+.16*math.sin(a*7+seed))/max(d.dot(q), .01))
        v.co = d*r*(k*.72+.20+.20*noise.noise(d*3.1+V((seed, 0, 0))))
    p.v = [v.co*1 for v in bm.verts]
    for f in bm.faces: p.face([v.index for v in f.verts], tuple(c*(.92+.08*noise.noise(f.calc_center_median()*60)) for c in col), False)
    p.move(lambda q: (q.x*1.15, q.y, max(q.z, -r*.6))); return p.build(name, .9)


def newspaper():
    p = Piece(); w, h = .29, .40
    def at(u, v):
        x, y = (u-.5)*w*2, (v-.5)*h; f = abs(u-.5)
        return x, y+.02*math.sin(u*4), .004+.030*math.exp(-(f/.09)**2)+.05*max(0, u-.72)*max(0, v-.35)*4+.010*(1+math.sin(u*9+v*5))
    def ink(u, v):
        side = int(u > .5); x = (u*2) % 1; paper = (196, 192, 180)
        if not .07 < x < .93 or not .05 < v < .95: return paper
        if side and v > .82: return (52, 52, 54)
        if side and .45 < v < .76 and x < .62: return (118, 118, 116) if v < .62 else (92, 93, 94)
        if not side and .60 < v < .72: return (70, 70, 72)
        return paper if int(v*28) % 2 or not .1 < (x*3) % 1 < .9 else (150, 148, 142)
    p.grid(20, 28, at, ink, True); return p.build("newspaper", .92)


def carton():
    p = Piece(); w = .035; h = .195; white, blue = (208, 208, 202), (74, 94, 116)
    def side(u, v):
        return blue if v < .30 or .62 < v < .68 else white
    for a in range(4):
        R = Matrix.Rotation(a*math.pi/2, 3, "Z"); p.grid(4, 12, lambda u, v: R @ V(((u-.5)*2*w, -w, v*h)), side)
    p.box((-w, -w, 0), (w, w, .001), white)
    i = p.verts([(-w, -w, h), (w, -w, h), (w, w, h), (-w, w, h), (-w, 0, h+.033), (w, 0, h+.033), (-w, 0, h+.050), (w, 0, h+.050)])
    p.face((i, i+1, i+5, i+4), white, False); p.face((i+2, i+3, i+4, i+5), white, False); p.face((i+4, i+5, i+7, i+6), blue, False)
    p.face((i+1, i+2, i+5), white, False); p.face((i+3, i, i+4), white, False)
    p.move(lambda q: (q.x*(1-.22*math.exp(-((q.z-.11)/.05)**2)), q.y, q.z)); return p.lie().build("milk_carton", .6)


def cup():
    p = Piece(); brown, white, lid = (112, 78, 52), (206, 200, 188), (38, 38, 40)
    p.revolve([(.027, 0, white), (.030, .022, brown), (.036, .072, white), (.040, .100, lid), (.0425, .101, lid), (.0425, .107, lid), (.037, .110, lid), (.036, .117, lid), (.033, .117, lid)], 18, white)
    p.lie().move(lambda q: (q.x, q.y*(1.1), q.z*(.88 if q.z > 0 else 1))); return p.build("coffee_cup", .7)


# ---- sacks: cloth let down over what is in them
def collider(o):
    o.modifiers.new("c", "COLLISION"); o.collision.thickness_outer = .006; o.collision.cloth_friction = 12


def sack(name, r, h, col, seed, fill, tris, low, tilt=0, ears=False, torn=False, grow=.10, press=.6, size=1):
    rnd = random.Random(seed); n, m = 88, 60; me = bpy.data.meshes.new(name); bm = bmesh.new(); rows = []
    neck = .80; pin = []
    for j in range(m+1):
        t = j/m; row = []
        for k in range(n):
            a = TAU*k/n; pleat = math.sin(a*11+seed)*.5+math.sin(a*17+seed*2)*.5
            if t < neck:
                s = t/neck; rr = r*max(.04, math.sin(math.pi*min(s*1.02+.0, 1))**.55 if s > .5 else math.sin(math.pi*s)**.42); z = h*(.02+.90*s**1.05)
                g = max(0, (s-.55)/.45); rr = max(rr*(1+.10*g*pleat), r*.085)
            else:
                s = (t-neck)/(1-neck); e = abs(math.cos(a))**3 if ears else 1; rr = r*(.085+(.34 if ears else .26)*s*e)*(1+.12*pleat*s); z = h*(.92+(.24*e if ears else .19)*s*(1+.05*math.sin(a*3+seed)))
            row.append(bm.verts.new((rr*math.cos(a)*1, rr*math.sin(a)*(.45 if ears and t > neck else 1), z+.012)))
        rows.append(row)
        if neck-.02 <= t <= neck+.03: pin += row
    for j in range(m):
        for k in range(n): bm.faces.new((rows[j][k], rows[j][(k+1) % n], rows[j+1][(k+1) % n], rows[j+1][k]))
    bm.faces.new(list(reversed(rows[0]))); bm.verts.index_update(); pins = [v.index for v in pin]
    if torn:
        dead = [f for f in bm.faces if (lambda c: c.y < 0 and abs(c.x+.10*r*math.sin(c.z*60)) < r*.34*(1+.35*math.sin(c.z*85)) and h*.10 < c.z < h*.62)(f.calc_center_median())]
        bmesh.ops.delete(bm, geom=dead, context="FACES"); bm.verts.index_update(); pins = [v.index for v in pin if v.is_valid]
    bm.to_mesh(me); bm.free(); o = bpy.data.objects.new(name, me); S.collection.objects.link(o)
    inside = []
    for i in range(fill):
        a = i*2.4+seed; q = rnd.uniform(.0, .42)*r; s = r*rnd.uniform(.38, .54); z = s*.8+(h*.62-s)*(i/max(fill-1, 1))*rnd.uniform(.8, 1.0)
        (bpy.ops.mesh.primitive_cube_add if i % 3 == 0 else bpy.ops.mesh.primitive_uv_sphere_add)(location=(q*math.cos(a), q*math.sin(a)+(r*.1 if torn else 0), max(z, s*.75)), rotation=(rnd.random()*3, rnd.random()*3, 0))
        c = bpy.context.object; c.scale = (s*.72,)*3 if i % 3 == 0 else (s, s*.85, s*.9)
        if i % 3 == 0: b = c.modifiers.new("b", "BEVEL"); b.width = .3; b.segments = 3
        collider(c); inside.append(c)
    bpy.ops.mesh.primitive_plane_add(size=6); g = bpy.context.object; collider(g); inside.append(g)
    vg = o.vertex_groups.new(name="pin"); vg.add(pins, 1, "REPLACE")
    # The gathered neck sinks as the sack settles, and leans over.
    hook = bpy.data.objects.new("hook", None); S.collection.objects.link(hook); hook.location = (0, 0, h*.9)
    hm = o.modifiers.new("h", "HOOK"); hm.object = hook; hm.vertex_group = "pin"; hm.matrix_inverse = hook.matrix_basis.inverted()
    hook.keyframe_insert("location", frame=1); hook.keyframe_insert("rotation_euler", frame=1)
    hook.location = (tilt*r, tilt*r*.4, h*(.80 if not torn else .60)); hook.rotation_euler = (-tilt*.5, tilt*1.0, .5); hook.keyframe_insert("location", frame=30); hook.keyframe_insert("rotation_euler", frame=30)
    cm = o.modifiers.new("cloth", "CLOTH"); c = cm.settings; c.quality = 10; c.mass = .12; c.tension_stiffness = 25; c.compression_stiffness = 12; c.shear_stiffness = 8; c.bending_stiffness = .12
    c.vertex_group_mass = "pin"; c.shrink_min = -grow; c.use_pressure = True; c.uniform_pressure_force = press; c.air_damping = 4
    cm.collision_settings.collision_quality = 4; cm.collision_settings.distance_min = .005; cm.collision_settings.use_self_collision = True; cm.collision_settings.self_distance_min = .004
    cm.point_cache.frame_start = 1; cm.point_cache.frame_end = 60; S.frame_end = 60
    for f in range(1, 56): S.frame_set(f)
    dg = bpy.context.evaluated_depsgraph_get(); out = bpy.data.meshes.new_from_object(o.evaluated_get(dg)); S.frame_set(1)
    for x in inside+[o, hook]: bpy.data.objects.remove(x)
    me = out; made = []
    for nm, want in ((name, tris), (name+"_low", low)):
        mm = me.copy(); q = bpy.data.objects.new(nm, mm); S.collection.objects.link(q)
        d = q.modifiers.new("d", "DECIMATE"); d.ratio = min(1, want/(n*m*2)); dg = bpy.context.evaluated_depsgraph_get()
        mm = bpy.data.meshes.new_from_object(q.evaluated_get(dg)); q.modifiers.clear(); q.data = mm; mm.name = nm
        lo_z = min(v.co.z for v in mm.vertices)
        for v in mm.vertices: v.co.z = max(v.co.z-lo_z-.006, 0); v.co *= size
        cols = [tuple(c*(.94+.10*noise.noise(p.center*7+V((seed, 0, 0)))) for c in col) for p in mm.polygons]
        finish(mm, nm, .36 if sum(col) < 200 else .5, cols); mm.polygons.foreach_set("use_smooth", [True]*len(mm.polygons)); ground(q); made.append(q)
    return made


BLACK, GREY, WHITE = (30, 31, 33), (112, 116, 116), (196, 197, 192)
SACKS = {
    "sack_black": dict(a=(.27, .74, BLACK, 1, 9, 1800, 160), tilt=.25),
    "sack_black_b": dict(a=(.29, .62, BLACK, 5, 8, 1800, 160), tilt=-.55),
    "sack_grey": dict(a=(.24, .66, GREY, 9, 8, 1600, 140), tilt=.35),
    "bag_white": dict(a=(.29, .72, WHITE, 3, 6, 1100, 100), tilt=.3, ears=True, size=.5),
    "sack_torn": dict(a=(.28, .66, BLACK, 7, 5, 1900, 180), tilt=.7, torn=True, grow=.14, press=.0),
}
if WHAT in SACKS:
    k = SACKS[WHAT]; sack(WHAT, *k.pop("a"), **k)
else:
    bottle("bottle_brown", (62, 34, 14), (188, 170, 122), (138, 122, 78))
    bottle("bottle_green", (30, 62, 34), (182, 184, 172), (104, 48, 42), .036, .29)
    bottle("bottle_plastic", (158, 170, 172), (74, 96, 112), (188, 188, 184), .043, .30, .014)
    can("can", (152, 156, 158), (58, 74, 96)); can("can_crushed", (112, 52, 46), (198, 194, 184), 3.1)
    pizza(False); pizza(True); crumple("paper_ball", .045, (204, 201, 190), 2.); newspaper(); carton(); cup()

for o in list(S.objects):
    for q in S.objects: q.select_set(q == o)
    bpy.context.view_layer.objects.active = o
    bpy.ops.export_scene.gltf(filepath=f"{HERE}/glb/{o.name}.glb", export_format="GLB", use_selection=True, export_yup=True, export_vertex_color="MATERIAL", export_animations=False)
    o.data.calc_loop_triangles(); print("PIECE", o.name, len(o.data.loop_triangles), "tris", [round(x, 3) for x in o.dimensions], "rough", ROUGH[o.name])
