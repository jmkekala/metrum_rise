# Blender script: builds the parking pack's lot meshes as glTF binaries (the kerbs are generated
# in game, `RENDER-83`).
# Usage: blender -b -P tools/parking_lot_meshes.py -- <out_dir>
# Game axes: +Y up, lot front (street) at +Z. Blender exports (x, y, z) as glTF (x, z, -y),
# so a game point (gx, gy, gz) is built at Blender (gx, -gz, gy).
import math
import os
import sys

import bmesh
import bpy
import numpy as np

OUT = sys.argv[sys.argv.index("--") + 1]

# Blender colours are linear. The sign takes the road-sign atlas's values (godot/assets/models/
# road_signs): Väylä's sign blue #005EB8 and its finish.
SIGN_BLUE = (0.0, 0.112, 0.479, 1.0)
SIGN_ROUGHNESS = 0.46
SIGN_METALLIC = 0.18
WHITE = (1.0, 1.0, 1.0, 1.0)


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def material(name, colour, rough=0.85, metal=0.0):
    mat = bpy.data.materials.get(name) or bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = colour
    bsdf.inputs["Roughness"].default_value = rough
    bsdf.inputs["Metallic"].default_value = metal
    return mat


def export(path):
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.join()
    bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", use_selection=True,
                              export_apply=True)


# ---- One 512 px picture for the posts and the sign's pole: painted here, no outside pictures.
SIZE = 512
REGIONS = {                       # x, y, width, height from the top left
    "door": (4, 4, 208, 336), "side": (220, 4, 128, 336), "steel": (356, 4, 64, 500),
    "concrete": (4, 348, 200, 120), "lid": (220, 348, 128, 60), "rubber": (428, 4, 40, 40),
    "sticker": (428, 52, 72, 72), "rim": (428, 132, 40, 40),
}
rng = np.random.default_rng(30)


def smooth(a, s):
    k = np.exp(-0.5 * (np.arange(-int(3 * s) - 1, int(3 * s) + 2) / s) ** 2)
    k /= k.sum()
    for axis in (0, 1):
        a = np.apply_along_axis(lambda v: np.convolve(np.pad(v, len(k) // 2, mode="wrap"), k, "valid"), axis, a)
    return a


def noise(h, w, s):
    n = smooth(rng.standard_normal((h, w)), s)
    return (n - n.mean()) / (n.std() + 1e-9)


def mix(rgb, share, colour):
    share = np.clip(share, 0, 1)[..., None]
    return rgb * (1 - share) + np.array(colour, float) * share


def paint_picture():
    rgb = np.full((SIZE, SIZE, 3), 120.0)
    rough = np.full((SIZE, SIZE), 0.8)
    metal = np.zeros((SIZE, SIZE))

    def put(name, colour, r, m=0.0):
        x, y, w, h = REGIONS[name]
        rgb[y - 3:y + h + 3, x - 3:x + w + 3] = np.pad(colour, ((3, 3), (3, 3), (0, 0)), mode="edge")
        rough[y - 3:y + h + 3, x - 3:x + w + 3] = r
        metal[y - 3:y + h + 3, x - 3:x + w + 3] = m

    def coat(h, w):
        # Grey-green powder coat: chalky from the sun, splashed at the foot, rust where it chipped.
        c = np.zeros((h, w, 3)) + (86, 98, 90)
        c *= (1 + 0.05 * noise(h, w, 14) + 0.015 * noise(h, w, 0.8))[..., None]
        y, x = np.mgrid[:h, :w]
        c = mix(c, 0.22 * (1 - y / h), (150, 156, 148))
        c = mix(c, np.clip((y - h * 0.72) / (h * 0.28), 0, 1) * (0.32 + 0.16 * noise(h, w, 6)), (96, 86, 70))
        edge = np.minimum(np.minimum(x, w - 1 - x), np.minimum(y, h - 1 - y))
        c = mix(c, (edge < 4) * np.clip(noise(h, w, 4) - 0.5, 0, 1) * 0.9, (122, 70, 38))
        chips = np.clip(noise(h, w, 2.2) - 2.5, 0, 1) * 2
        return mix(c, chips, (126, 74, 42)), y, x

    c, y, x = coat(336, 208)
    # The door: a gap round it, a lock, a data plate and two sockets under spring lids.
    d = np.minimum(np.minimum(x - 12, 195 - x), np.minimum(y - 14, 321 - y))
    c = mix(c, (abs(d) < 1.6) * 0.85, (24, 27, 25))
    c = mix(c, ((d > 1.6) & (d < 3.5)) * 0.3, (170, 176, 168))
    lock = np.hypot(x - 178, y - 168)
    c = mix(c, np.clip(9 - lock, 0, 1), (168, 170, 170))
    c = mix(c, ((abs(x - 178) < 1.5) & (abs(y - 168) < 5)) * 1.0, (30, 30, 30))
    c = mix(c, ((x > 62) & (x < 146) & (y > 34) & (y < 62)) * 1.0, (196, 196, 188))
    for row in (41, 47, 53):
        c = mix(c, ((x > 68) & (x < 96 + 13 * (row % 5)) & (abs(y - row) < 1.4)) * 0.8, (50, 50, 52))
    for cy in (128, 232):
        streak = np.exp(-((x - 104) / 24.0) ** 2) * np.clip((y - cy - 30) / 14, 0, 1) * np.clip(1 - (y - cy - 30) / 62, 0, 1)
        c = mix(c, 0.45 * streak * np.clip(0.8 + 0.5 * noise(336, 208, 3), 0, 1.5), (58, 54, 46))
    put("door", c, 0.55)
    c, y, x = coat(336, 128)
    for row in range(5):                                   # louvres
        yy = y - (56 + row * 15)
        inside = (x > 30) & (x < 98)
        c = mix(c, (inside & (abs(yy) < 2.4)) * 0.85, (22, 25, 23))
        c = mix(c, (inside & (yy > 2.4) & (yy < 5)) * 0.35, (176, 182, 172))
    put("side", c, 0.55)
    lid = np.zeros((60, 128, 3)) + (104, 114, 106)
    lid = mix(lid * (1 + 0.05 * noise(60, 128, 8))[..., None], np.clip(noise(60, 128, 5) - 1, 0, 1) * 0.6, (188, 188, 178))
    put("lid", mix(lid, np.clip(noise(60, 128, 7) - 1.1, 0, 1) * 0.5, (92, 100, 62)), 0.65)
    spangle = noise(500, 64, 3.0)
    steel = np.zeros((500, 64, 3)) + (150, 154, 155)
    steel *= (1 + 0.06 * np.round(spangle) + 0.03 * noise(500, 64, 20))[..., None]
    foot = np.clip((np.arange(500)[:, None] - 420) / 80, 0, 1) * np.ones((1, 64))
    put("steel", mix(steel, foot * (0.45 + 0.25 * noise(500, 64, 5)), (104, 82, 60)), 0.48, 0.55)
    stone = np.zeros((120, 200, 3)) + (146, 142, 133)
    stone *= (1 + 0.06 * noise(120, 200, 9) + 0.05 * noise(120, 200, 0.8))[..., None]
    put("concrete", mix(stone, np.clip(noise(120, 200, 7) - 0.6, 0, 1) * 0.5, (92, 98, 70)), 0.95)
    put("rubber", np.zeros((40, 40, 3)) + (30, 30, 32), 0.75)
    put("rim", np.zeros((40, 40, 3)) + (60, 62, 62), 0.5)
    y, x = np.mgrid[:72, :72]
    s = np.zeros((72, 72, 3)) + (212, 174, 40)             # a warning triangle on its yellow label
    tri = np.minimum(y - 10, 60 - y) > 0
    tri &= abs(x - 36) < (y - 8) * 0.58
    inner = (y > 20) & (y < 55) & (abs(x - 36) < (y - 18) * 0.58)
    s = mix(s, (tri & ~inner) * 1.0, (24, 24, 24))
    bolt = (abs(x - 38 + (y - 30) * 0.35) < 2.6) & (y > 27) & (y < 40) | (abs(x - 39 + (y - 44) * 0.35) < 2.6) & (y > 38) & (y < 53)
    put("sticker", mix(s, bolt * 1.0, (24, 24, 24)), 0.5)
    return rgb, rough, metal


def picture(name, pixels, colour):
    image = bpy.data.images.new(name, SIZE, SIZE, alpha=False)
    image.colorspace_settings.name = "sRGB" if colour else "Non-Color"
    full = np.ones((SIZE, SIZE, 4), np.float32)
    full[..., :3] = np.clip(pixels, 0, 1)
    image.pixels.foreach_set(full[::-1].ravel())
    image.pack()
    return image


PAINTED = None


def worn_metal():
    global PAINTED
    PAINTED = PAINTED or paint_picture()
    rgb, rough, metal = PAINTED
    mat = bpy.data.materials.new("post_painted")
    mat.use_nodes = True
    nodes, links = mat.node_tree.nodes, mat.node_tree.links
    bsdf = nodes["Principled BSDF"]
    a = nodes.new("ShaderNodeTexImage")
    a.image = picture("post_albedo", rgb / 255.0, True)
    links.new(a.outputs[0], bsdf.inputs["Base Color"])
    o = nodes.new("ShaderNodeTexImage")
    o.image = picture("post_orm", np.dstack([np.ones_like(rough), rough, metal]), False)
    split = nodes.new("ShaderNodeSeparateColor")
    links.new(o.outputs[0], split.inputs[0])
    links.new(split.outputs[1], bsdf.inputs["Roughness"])
    links.new(split.outputs[2], bsdf.inputs["Metallic"])
    mat.use_backface_culling = True
    return mat


class Build:
    """Quads in game axes (x across, y up, z along the lot), each on a region of the picture."""

    def __init__(self):
        self.points, self.faces, self.uvs = [], [], []

    def quad(self, points, region, uv=(0.0, 0.0, 1.0, 1.0)):
        # points: lower left, lower right, upper right, upper left seen from outside.
        x, y, w, h = REGIONS[region]
        first = len(self.points)
        self.points += [(p[0], -p[2], p[1]) for p in points]
        self.faces.append(tuple(range(first, first + len(points))))
        for u, v in ((uv[0], uv[1]), (uv[2], uv[1]), (uv[2], uv[3]), (uv[0], uv[3])):
            self.uvs.append(((x + 0.5 + u * (w - 1)) / SIZE, 1 - (y + 0.5 + (1 - v) * (h - 1)) / SIZE))

    def ring(self, a, b, region, sides, ra, rb, uv=(0.0, 0.0, 1.0, 1.0), cap=True):
        # A round bar from a to b, wider or narrower at its end.
        a, b = np.array(a, float), np.array(b, float)
        d = (b - a) / np.linalg.norm(b - a)
        side = np.cross(d, (0, 0, 1.0) if abs(d[2]) < 0.9 else (1.0, 0, 0))
        side /= np.linalg.norm(side)
        up = np.cross(d, side)
        spokes = [side * math.cos(2 * math.pi * k / sides) + up * math.sin(2 * math.pi * k / sides) for k in range(sides)]
        for k in range(sides):
            p, q = spokes[k], spokes[(k + 1) % sides]
            u0, u1 = uv[0] + (uv[2] - uv[0]) * k / sides, uv[0] + (uv[2] - uv[0]) * (k + 1) / sides
            self.quad([a + p * ra, a + q * ra, b + q * rb, b + p * rb], region, (u0, uv[1], u1, uv[3]))
        if cap:
            for k in range(0, sides, 2):
                self.quad([b, b + spokes[k] * rb, b + spokes[(k + 1) % sides] * rb, b + spokes[(k + 2) % sides] * rb], region, uv)

    def done(self, name, mat):
        mesh = bpy.data.meshes.new(name)
        mesh.from_pydata([tuple(map(float, p)) for p in self.points], [], self.faces)
        layer = mesh.uv_layers.new(name="UVMap")
        layer.data.foreach_set("uv", [c for uv in self.uvs for c in uv])
        mesh.materials.append(mat)
        ob = bpy.data.objects.new(name, mesh)
        bpy.context.scene.collection.objects.link(ob)
        bpy.context.view_layer.objects.active = ob
        return ob


def foot(b, half, height):
    # A cast concrete foot, narrower at the top, standing a little out of the ground.
    low = [(-half, -0.05, half), (half, -0.05, half), (half, -0.05, -half), (-half, -0.05, -half)]
    top = [(x * 0.82, height, z * 0.82) for x, _, z in low]
    for k in range(4):
        n = (k + 1) % 4
        b.quad([low[k], low[n], top[n], top[k]], "concrete", (0.25 * k, 0, 0.25 * k + 0.25, 0.4))
    b.quad(top, "concrete", (0, 0.4, 0.5, 1))


def heating_post(path, cable):
    # An engine-heater post (lammitystolppa) for two cars: a galvanised tube in a concrete foot, a
    # powder-coated cabinet with a sloped lid, on each of its two faces two sockets under lids.
    # `cable`: one driver has left the lead hanging.
    reset()
    b = Build()
    foot(b, 0.15, 0.07)
    b.ring((0, 0.05, 0), (0, 0.80, 0), "steel", 10, 0.038, 0.038, cap=False)
    b.ring((0, 0.07, 0), (0, 0.085, 0), "steel", 10, 0.075, 0.072)
    w, d, y0, y1 = 0.135, 0.085, 0.78, 1.20               # half depth faces the cars (x)
    # doors towards -x and +x, louvred sides towards -z and +z
    b.quad([(d, y0, w), (d, y0, -w), (d, y1, -w), (d, y1, w)], "door")
    b.quad([(-d, y0, -w), (-d, y0, w), (-d, y1, w), (-d, y1, -w)], "door")
    b.quad([(-d, y0, w), (d, y0, w), (d, y1, w), (-d, y1, w)], "side")
    b.quad([(d, y0, -w), (-d, y0, -w), (-d, y1, -w), (d, y1, -w)], "side")
    b.quad([(-d, y0, -w), (d, y0, -w), (d, y0, w), (-d, y0, w)], "rim")
    # the lid: a ridge along z, eaves all round
    e, f, r = d + 0.022, w + 0.022, y1 + 0.062
    for sx in (1, -1):
        b.quad([(sx * e, y1, sx * f), (sx * e, y1, -sx * f), (0, r, -sx * f), (0, r, sx * f)], "lid")
        b.quad([(sx * e, y1 - 0.02, sx * f), (sx * e, y1 - 0.02, -sx * f), (sx * e, y1, -sx * f), (sx * e, y1, sx * f)], "lid", (0, 0, 1, 0.2))
        b.quad([(-sx * e, y1 - 0.02, sx * f), (sx * e, y1 - 0.02, sx * f), (sx * e, y1, sx * f), (-sx * e, y1, sx * f)], "lid", (0, 0, 1, 0.2))
        b.quad([(-sx * e, y1, sx * f), (sx * e, y1, sx * f), (0, r, sx * f), (0, r, sx * f)], "lid")
        # sockets under their spring lids, and the warning label
        for up in (y1 - 0.16, y1 - 0.29):
            b.ring((sx * d, up, 0), (sx * (d + 0.022), up, 0), "rim", 10, 0.041, 0.039)
            b.ring((sx * (d + 0.022), up, 0), (sx * (d + 0.034), up + 0.004, 0), "rubber", 10, 0.034, 0.030)
            b.quad([(sx * (d + 0.03), up + 0.030, sx * 0.02), (sx * (d + 0.03), up + 0.030, -sx * 0.02),
                    (sx * (d + 0.004), up + 0.048, -sx * 0.02), (sx * (d + 0.004), up + 0.048, sx * 0.02)], "rubber")
        x = sx * (d + 0.001)
        b.quad([(x, y0 + 0.03, sx * 0.115), (x, y0 + 0.03, sx * 0.055), (x, y0 + 0.09, sx * 0.055), (x, y0 + 0.09, sx * 0.115)], "sticker")
    # a hook for the lead on one side
    b.ring((0, y0 + 0.12, w), (0, y0 + 0.12, w + 0.07), "steel", 6, 0.007, 0.007)
    b.ring((0, y0 + 0.12, w + 0.066), (0, y0 + 0.16, w + 0.074), "steel", 6, 0.007, 0.006)
    if cable:
        start = np.array((d + 0.034, y1 - 0.29, 0.0))
        points = [start, start + (0.05, -0.01, 0.01), start + (0.07, -0.10, 0.05), (0.09, y0 - 0.10, w + 0.02),
                  (0.05, y0 - 0.02, w + 0.05), (0.0, y0 + 0.132, w + 0.05)]
        for turn in range(2):                              # two loops over the hook
            for k in range(1, 9):
                t = 2 * math.pi * k / 8
                points.append((0.075 * math.sin(t) * (1 + 0.15 * turn), y0 + 0.132 - 0.17 * (1 - math.cos(t)) * (1 + 0.12 * turn), w + 0.045 - 0.014 * turn))
        points += [(-0.02, y0 - 0.12, w + 0.03), (-0.03, y0 - 0.36, w + 0.02)]
        for p, q in zip(points, points[1:]):
            b.ring(p, q, "rubber", 5, 0.0065, 0.0065, cap=False)
        b.ring(points[-1], np.array(points[-1]) + (0, -0.075, 0), "rubber", 8, 0.017, 0.021)
    b.done("heating_post", worn_metal())
    export(path)


# DIN-style face like Finnish road signs; any bold sans works if this one is missing.
SIGN_FONT = "/System/Library/Fonts/Supplemental/DIN Alternate Bold.ttf"


def rounded_panel(name, mat, width, height, radius, y_front, depth, centre_up):
    # A rounded-corner panel facing game +Z, its front face at game z = y_front.
    bpy.ops.mesh.primitive_plane_add(size=1.0)
    ob = bpy.context.active_object
    ob.name = name
    ob.scale = (width, height, 1.0)
    bpy.ops.object.transform_apply(scale=True)
    bm = bmesh.new()
    bm.from_mesh(ob.data)
    # bmesh's bevel profile defaults to 0, a square notch; 0.5 is a round corner.
    bmesh.ops.bevel(bm, geom=list(bm.verts), offset=radius, segments=6, profile=0.5,
                    affect="VERTICES")
    bm.to_mesh(ob.data)
    bm.free()
    # The plane lies in Blender XY; stand it up to face Blender -Y (game +Z), then give it depth.
    ob.rotation_euler = (math.pi / 2, 0.0, 0.0)
    ob.location = (0.0, -y_front, centre_up)
    bpy.ops.object.transform_apply(location=True, rotation=True)
    solid = ob.modifiers.new("depth", "SOLIDIFY")
    solid.thickness = depth
    solid.offset = -1.0
    bpy.ops.object.modifier_apply(modifier=solid.name)
    ob.data.materials.append(mat)
    return ob


def p_sign(path):
    # Finnish parking sign (E1): white-bordered rounded blue square with a white P, on a pole.
    reset()
    blue = material("sign_blue", SIGN_BLUE, SIGN_ROUGHNESS, SIGN_METALLIC)
    white = material("sign_white", WHITE, SIGN_ROUGHNESS, SIGN_METALLIC)
    b = Build()
    foot(b, 0.17, 0.08)
    b.ring((0, 0.05, 0), (0, 2.66, 0), "steel", 12, 0.03, 0.03)
    b.ring((0, 2.66, 0), (0, 2.68, 0), "rubber", 12, 0.033, 0.026)
    for clamp in (2.13, 2.47):                             # the plate's clamps round the pole
        b.ring((0, clamp - 0.018, 0), (0, clamp + 0.018, 0), "steel", 12, 0.037, 0.037)
        b.quad([(-0.16, clamp - 0.018, 0.036), (0.16, clamp - 0.018, 0.036), (0.16, clamp + 0.018, 0.036), (-0.16, clamp + 0.018, 0.036)][::-1], "steel", (0, 0.5, 1, 0.55))
    b.done("pole", worn_metal())
    up = 2.3
    rounded_panel("plate", white, 0.62, 0.62, 0.05, 0.06, 0.02, up)
    rounded_panel("face", blue, 0.57, 0.57, 0.035, 0.065, 0.004, up)
    bpy.ops.object.text_add()
    text = bpy.context.active_object
    if os.path.exists(SIGN_FONT):
        text.data.font = bpy.data.fonts.load(SIGN_FONT)
    text.data.body = "P"
    text.data.size = 0.66
    text.data.align_x = "CENTER"
    text.data.align_y = "CENTER"
    text.data.extrude = 0.002
    # Finnish sign lettering is heavier than the font; grow the outline.
    text.data.offset = 0.012
    text.data.resolution_u = 8
    text.rotation_euler = (math.pi / 2, 0.0, 0.0)
    text.location = (0.015, -0.071, up - 0.005)
    bpy.ops.object.convert(target="MESH")
    text.data.materials.clear()
    text.data.materials.append(white)
    export(path)


heating_post(f"{OUT}/heating_post.glb", False)
heating_post(f"{OUT}/heating_post_cable.glb", True)
p_sign(f"{OUT}/p_sign.glb")
