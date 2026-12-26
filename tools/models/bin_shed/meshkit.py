# SPDX-License-Identifier: GPL-3.0-or-later
"""Small mesh kit shared by the hospital and ambulance drafts. Metres, Z up, front faces -Y."""
import bpy, math
from mathutils import Vector as V, Matrix
UP = V((0, 0, 1))

def mat(name, rgb, rough=0.7, metal=0.0, brick=False, noise=0.06, emit=0, alpha=1):
    """rgb is sRGB 0-255; optional course pattern; faint large-scale wear."""
    m = bpy.data.materials.get(name)
    if m: return m
    m = bpy.data.materials.new(name); m.use_nodes = True
    n, l = m.node_tree.nodes, m.node_tree.links; b = n["Principled BSDF"]
    lin = [(c/255/12.92 if c/255 <= .04045 else ((c/255+.055)/1.055)**2.4) for c in rgb] + [1]
    b.inputs["Base Color"].default_value = lin; b.inputs["Roughness"].default_value = rough
    b.inputs["Metallic"].default_value = metal
    m.diffuse_color = lin
    if emit: b.inputs["Emission Color"].default_value = lin; b.inputs["Emission Strength"].default_value = emit
    if alpha < 1:
        b.inputs["Transmission Weight"].default_value = 1 - alpha; b.inputs["IOR"].default_value = 1.1
    if noise:
        t = n.new("ShaderNodeTexCoord"); k = n.new("ShaderNodeTexNoise"); k.inputs["Scale"].default_value = .35; k.inputs["Detail"].default_value = 6
        l.new(t.outputs["Object"], k.inputs["Vector"])
        r = n.new("ShaderNodeMapRange"); r.inputs["To Min"].default_value = 1-noise*2; r.inputs["To Max"].default_value = 1+noise*2
        l.new(k.outputs["Fac"], r.inputs["Value"])
        x = n.new("ShaderNodeVectorMath"); x.operation = "SCALE"; x.inputs[0].default_value = lin[:3]
        if brick:
            # courses from height, bonds from x+y, so every wall direction works
            s = n.new("ShaderNodeSeparateXYZ"); l.new(t.outputs["Object"], s.inputs[0])
            a = n.new("ShaderNodeMath"); a.operation = "ADD"; l.new(s.outputs[0], a.inputs[0]); l.new(s.outputs[1], a.inputs[1])
            c = n.new("ShaderNodeCombineXYZ"); l.new(a.outputs[0], c.inputs[0]); l.new(s.outputs[2], c.inputs[1])
            br = n.new("ShaderNodeTexBrick"); l.new(c.outputs[0], br.inputs["Vector"]); br.inputs["Scale"].default_value = 1
            br.inputs["Brick Width"].default_value = .28; br.inputs["Row Height"].default_value = .075; br.inputs["Mortar Size"].default_value = .006
            br.inputs["Color1"].default_value = lin; br.inputs["Color2"].default_value = [q*.72 for q in lin[:3]]+[1]
            br.inputs["Mortar"].default_value = [q*.6+.12 for q in lin[:3]]+[1]
            l.new(br.outputs["Color"], x.inputs[0])
        l.new(r.outputs[0], x.inputs["Scale"]); l.new(x.outputs[0], b.inputs["Base Color"])
    return m

class Mesh:
    def __init__(s, name): s.name, s.v, s.f, s.m, s.mats = name, [], [], [], []
    def _mi(s, m):
        if m not in s.mats: s.mats.append(m)
        return s.mats.index(m)
    def face(s, pts, m):
        i = len(s.v); s.v += [tuple(p) for p in pts]; s.f.append(tuple(range(i, i+len(pts)))); s.m.append(s._mi(m))
    def box(s, a, b, m, M=None):
        (x0, y0, z0), (x1, y1, z1) = a, b
        p = [V(q) for q in ((x0,y0,z0),(x1,y0,z0),(x1,y1,z0),(x0,y1,z0),(x0,y0,z1),(x1,y0,z1),(x1,y1,z1),(x0,y1,z1))]
        if M: p = [M @ q for q in p]
        for q in ((0,3,2,1),(4,5,6,7),(0,1,5,4),(1,2,6,5),(2,3,7,6),(3,0,4,7)): s.face([p[i] for i in q], m)
    def bar(s, a, b, w, m):
        """Square bar from a to b."""
        a, b = V(a), V(b); d = b-a; q = d.to_track_quat("Z", "Y").to_matrix().to_4x4()
        s.box((-w/2, -w/2, 0), (w/2, w/2, d.length), m, Matrix.Translation(a) @ q)
    def prism(s, pts, z0, z1, m, side=None):
        """Plan polygon, counter-clockwise."""
        s.face([(x, y, z1) for x, y in pts], m); s.face([(x, y, z0) for x, y in reversed(pts)], side or m)
        for (ax, ay), (bx, by) in zip(pts, pts[1:]+pts[:1]): s.face([(ax,ay,z0),(bx,by,z0),(bx,by,z1),(ax,ay,z1)], side or m)
    def wall(s, o, u, w, h, holes, m, frame, glass, depth=.22, mull=None):
        """Wall with real openings. holes: (u0,u1,v0,v1,panes) ; outward normal = u x Z."""
        o, u = V(o), V(u); n = u.cross(UP); P = lambda a, b, d=0: o+u*a+UP*b-n*d
        us = sorted({0, w, *[q for t in holes for q in t[:2]]}); vs = sorted({0, h, *[q for t in holes for q in t[2:4]]})
        for a, b in zip(us, us[1:]):
            run = None
            for c, d in zip(vs, vs[1:]):
                if any(t[0] <= a and b <= t[1] and t[2] <= c and d <= t[3] for t in holes): continue
                s.face([P(a,c), P(b,c), P(b,d), P(a,d)], m)
        for k, (a, b, c, d, panes) in enumerate(holes):
            for q in ((P(a,c),P(b,c),P(b,c,depth),P(a,c,depth)),(P(b,c),P(b,d),P(b,d,depth),P(b,c,depth)),(P(b,d),P(a,d),P(a,d,depth),P(b,d,depth)),(P(a,d),P(a,c),P(a,c,depth),P(a,d,depth))): s.face(q, frame)
            g = glass[(k*7+int(o.z)*3) % len(glass)] if isinstance(glass, list) else glass
            s.face([P(a,c,depth), P(b,c,depth), P(b,d,depth), P(a,d,depth)], g)
            for i in range(panes+1):
                x = a+(b-a)*i/panes; t = .05
                x0, x1 = max(a, x-t), min(b, x+t); e = depth-.05
                s.face([P(x0,c,e), P(x1,c,e), P(x1,d,e), P(x0,d,e)], frame)
            for y0, y1 in ((c, c+.07), (d-.07, d)): s.face([P(a,y0,depth-.05), P(b,y0,depth-.05), P(b,y1,depth-.05), P(a,y1,depth-.05)], frame)
    def build(s, col=None):
        me = bpy.data.meshes.new(s.name); me.from_pydata(s.v, [], s.f)
        for m in s.mats: me.materials.append(m)
        me.polygons.foreach_set("material_index", s.m); me.update()
        o = bpy.data.objects.new(s.name, me); (col or bpy.context.scene.collection).objects.link(o); return o
    @property
    def tris(s): return sum(len(f)-2 for f in s.f)

def text(body, size, loc, rot, m, depth=.06):
    c = bpy.data.curves.new(body, "FONT"); c.body = body; c.size = size; c.extrude = depth; c.align_x = "CENTER"; c.materials.append(m)
    o = bpy.data.objects.new(body, c); o.location = loc; o.rotation_euler = rot; bpy.context.scene.collection.objects.link(o); return o

def setup(w=1600, h=1000, samples=64, sun=(math.radians(50), 0, math.radians(35))):
    sc = bpy.context.scene; sc.render.engine = "CYCLES"; sc.cycles.samples = samples; sc.cycles.use_denoising = True
    try:
        p = bpy.context.preferences.addons["cycles"].preferences; p.compute_device_type = "METAL"; p.get_devices()
        for d in p.devices: d.use = True
        sc.cycles.device = "GPU"
    except Exception as e: print("cpu render", e)
    sc.render.resolution_x, sc.render.resolution_y = w, h; sc.view_settings.view_transform = "AgX"; sc.view_settings.look = "AgX - Medium High Contrast"
    sc.world = sc.world or bpy.data.worlds.new("w"); sc.world.use_nodes = True
    bg = sc.world.node_tree.nodes["Background"]; bg.inputs[0].default_value = (.42, .58, .85, 1); bg.inputs[1].default_value = .9
    l = bpy.data.lights.new("sun", "SUN"); l.energy = 4.2; l.angle = .01; l.color = (1, .95, .86)
    o = bpy.data.objects.new("sun", l); o.rotation_euler = sun; sc.collection.objects.link(o)

def shot(path, eye, at, lens=35):
    sc = bpy.context.scene; c = bpy.data.cameras.new("c"); c.lens = lens; c.clip_end = 2000
    o = bpy.data.objects.new("c", c); o.location = eye; o.rotation_euler = (V(at)-V(eye)).to_track_quat("-Z", "Y").to_euler()
    sc.collection.objects.link(o); sc.camera = o; sc.render.image_settings.file_format = "JPEG"; sc.render.image_settings.quality = 92
    sc.render.filepath = path; bpy.ops.render.render(write_still=True)

def load(path, loc=(0, 0, 0), yaw=0):
    """Import a game model beside ours, for scale only."""
    old = set(bpy.data.objects); bpy.ops.import_scene.gltf(filepath=path)
    new = [o for o in bpy.data.objects if o not in old]; e = bpy.data.objects.new("holder", None); bpy.context.scene.collection.objects.link(e)
    for o in new:
        if o.parent is None: o.parent = e
    e.location = loc; e.rotation_euler = (0, 0, yaw); return e
