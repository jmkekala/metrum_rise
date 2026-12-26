# SPDX-License-Identifier: GPL-2.0-only

"""The Neulamaki hall family's geometry kit, run inside Blender.

Each hall's build.py hands its facade_atlas module (which carries the
asset's Layout) to make(), and gets back the Asset and its build_all().
Every block is a closed parapeted box whose walls are triangulated round
their openings; an exact union joins the blocks, the yard slab and the small
solids (canopies, plant rooms, rooflights, vents and yard props).
"""

from pathlib import Path
import math
import sys

import bmesh
from mathutils import Vector, geometry

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "scripts"))
import asset_build  # noqa: E402
import hall_atlas as K  # noqa: E402
import parking_pack  # noqa: E402
import roof_safety  # noqa: E402

PARAPET = .45
STEEL = K.PATCH[K.STEEL]
DARK = K.PATCH[K.DARK]
EDGE = K.PATCH[K.FASCIA]
PAINT = roof_safety.Paint(K.SIZE, patch=STEEL)
SKIP_TAPER = .22
DRUM_RADIUS = .29
SKIP_TOP, TRAILER_TOP, DRUM_TOP = 1.55, .78, K.Z0 + .88


class HallAsset(asset_build.Asset):
    def __init__(self, lay, here):
        super().__init__(lay.name, str(here), K.VARIANTS, K.VARIANTS[0])
        self.layout = lay

    def export_all(self):
        written = super().export_all()
        lay = self.layout
        x0, x1, y0, y1 = lay.lot
        parking = [parking_pack.Bay((left + right) / 2, entry, 0, 1, right - left, end - entry, .1)
                   for left, right, entry, end in K.stalls(lay)]
        loading = [parking_pack.Bay(*lay.loading, *lay.loading_size)]
        surfaces = {"yard": [[x1, -y0], [x0, -y0], [x0, -y1], [x1, -y1]]}
        regions = prop_regions(lay) | end_block_regions(lay)
        parking_pack.export(Path(self.here), "neulamaki", self.name, written,
                            regions, parking, loading, surfaces)
        return written

    def material(self, variant=None):
        # A scheme's ORM and normal come from its wall family.
        mat = super().material(variant)
        suffix = K.pattern_suffix(K.FAMILY[variant or self.default_variant])
        if suffix:
            for node in mat.node_tree.nodes:
                if node.type == "TEX_IMAGE":
                    for kind in ("orm", "normal"):
                        if node.image.name == f"{self.name}_{kind}.png":
                            self._image(node, f"{self.name}_{kind}{suffix}.png", "Non-Color")
        return mat


class Solid:
    """Local vertex cache joins the wall, recesses, roof and closure by construction."""

    def __init__(self, name):
        self.name = name
        self.bm = bmesh.new()
        self.uv = self.bm.loops.layers.uv.new("UVMap")
        self.verts = {}

    def face(self, points, pixels):
        verts = []
        for p in points:
            key = tuple(round(float(v), 5) for v in p)
            if key not in self.verts:
                self.verts[key] = self.bm.verts.new(key)
            verts.append(self.verts[key])
        f = self.bm.faces.new(verts)
        if isinstance(pixels, tuple):
            # Keep tiny constant faces inside their patch.
            pixels = [(pixels[0] + 3 * math.cos(i * math.tau / len(verts)),
                       pixels[1] + 3 * math.sin(i * math.tau / len(verts))) for i in range(len(verts))]
        for loop, uv in zip(f.loops, pixels):
            loop[self.uv].uv = (uv[0] / K.SIZE, uv[1] / K.SIZE)
        return f

    def object(self):
        return asset_build.to_object(self, self.name)


def rect(x, y, r, t):
    return [(x, y), (r, y), (r, t), (x, t)]


def roof_uv(points):
    a, b = K.ROOF
    return [(p[0] * 40, (a + b) / 2 + (p[1] % 20 - 10) * .6) for p in points]


def wall(solid, p, q, z0, z1, band, items, level):
    """One wall, triangulated round its openings; each opening gets a reveal
    and a closing face on LOD0/LOD1 and lies flush below."""
    start = Vector(p)
    along = Vector(q) - start
    width = along.length
    along.normalize()
    inside = Vector((-along.y, along.x))

    def place(s, z, depth=0):
        a = start + along * s + depth * inside
        return (a.x, a.y, z)

    def uv(s, z):
        return (s * K.PPM, K.row(band, z))
    outline = rect(0, z0, width, z1)
    holes = [rect(*it[:4]) for it in items]
    if holes:
        points = outline + sum(holes, [])
        edges = [(j + i, j + (i + 1) % 4) for j in range(0, len(points), 4) for i in range(4)]
        coords, _, faces, *_ = geometry.delaunay_2d_cdt([Vector(v) for v in points], edges, [], 1, 1e-7)
        for face in faces:
            pts = [coords[i] for i in face]
            c = sum(pts, Vector((0, 0))) / len(pts)
            if any(a < c.x < b and lo < c.y < hi for a, lo, b, hi, _ in items):
                continue
            solid.face([place(*v) for v in pts], [uv(*v) for v in pts])
    else:
        solid.face([place(*v) for v in outline], [uv(*v) for v in outline])
    for h, (x, y, r, t, region) in zip(holes, items):
        depth = 0
        if level < 2:
            depth = {K.DOCK: .55, K.SDOOR: .30}.get(region, .18)
        close = [place(*v, depth) for v in h]
        if depth:
            outer = [place(*v) for v in h]
            for i in range(4):
                j = (i + 1) % 4
                solid.face([outer[i], outer[j], close[j], close[i]], EDGE)
        if region == K.RIBBON:
            a, b = K.RIBBON
            pixels = [(s * K.PPM, a + (z - y) / (t - y) * (b - a)) for s, z in h]
        else:
            pixels = rect(*region)
        solid.face(close, pixels)


def block(b, level, base=.07):
    top, band = K.TOP[b.kind], K.BAND[b.kind]
    x, r, y, t = b.plan
    ring = rect(x, y, r, t)
    m = Solid(b.name)
    m.face([(a, c, base) for a, c in reversed(ring)], DARK)
    for i, p in enumerate(ring):
        wall(m, p, ring[(i + 1) % 4], base, top, band, b.openings.get(i, []), level)
    inner = rect(x + .25, y + .25, r - .25, t - .25)
    for i in range(4):
        j = (i + 1) % 4
        if level == 3:
            m.face([(*ring[i], top), (*ring[j], top), (*inner[j], top - PARAPET),
                    (*inner[i], top - PARAPET)], EDGE)
        else:
            m.face([(*ring[i], top), (*ring[j], top), (*inner[j], top), (*inner[i], top)], EDGE)
            m.face([(*inner[i], top), (*inner[j], top), (*inner[j], top - PARAPET),
                    (*inner[i], top - PARAPET)], EDGE)
    deck = [(*v, top - PARAPET) for v in inner]
    m.face(deck, roof_uv(deck))
    return m.object()


def box(name, x0, x1, y0, y1, z0, z1, sides, top=None, bottom=DARK, taper=0.0):
    """A closed box, its top optionally grown by *taper* on every side."""
    m = Solid(name)
    lo = rect(x0, y0, x1, y1)
    hi = rect(x0 - taper, y0 - taper, x1 + taper, y1 + taper)
    m.face([(*v, z0) for v in reversed(lo)], bottom)
    m.face([(*v, z1) for v in hi], top or sides)
    for i in range(4):
        j = (i + 1) % 4
        quad = [(*lo[i], z0), (*lo[j], z0), (*hi[j], z1), (*hi[i], z1)]
        if isinstance(sides, tuple) and len(sides) == 4 and isinstance(sides[0], (int, float)):
            # A region: map the face's own width across it.
            a, b, c, d = sides
            m.face(quad, [(a, b), (c, b), (c, d), (a, d)])
        else:
            m.face(quad, sides)
    return m.object()


def drum(name, x, y, z0, z1, r=DRUM_RADIUS, n=8, patch=K.PATCH[K.DRUM]):
    m = Solid(name)
    ring = [(x + r * math.cos(i * math.tau / n), y + r * math.sin(i * math.tau / n)) for i in range(n)]
    m.face([(*p, z0) for p in reversed(ring)], DARK)
    m.face([(*p, z1) for p in ring], DARK if patch == STEEL else patch)
    for i in range(n):
        j = (i + 1) % n
        m.face([(*ring[i], z0), (*ring[j], z0), (*ring[j], z1), (*ring[i], z1)], patch)
    return m.object()


def yard(lay):
    """Asphalt slab over the lot: the marked front strip on the atlas, the
    rest on a plain asphalt patch."""
    m = Solid("yard")
    x, r, y, t = lay.lot
    for lo, hi, front in [(y, lay.front, True), (lay.front, t, False)]:
        ring = rect(x, lo, r, hi)
        upper = [(*v, K.Z0) for v in ring]
        m.face(upper, rect(*K.YARD) if front else K.PATCH[K.ROAD])
        m.face([(*v, 0) for v in reversed(ring)], DARK)
        for i in ([0, 1, 3] if front else [1, 2, 3]):
            j = (i + 1) % 4
            m.face([(*ring[i], 0), (*ring[j], 0), upper[j], upper[i]], K.PATCH[K.ROAD])
    return m.object()


def roof_plant(lay, level):
    parts = []
    for (x0, x1, y0, y1), kind in lay.plant:
        z = K.TOP[kind] - PARAPET
        parts.append(box("plant room", x0, x1, y0, y1, z - .1, z + 1.35, K.LOUVRE, top=STEEL))
    for x, y, kind in lay.rooflights:
        # Opaque domed rooflights on low curbs: flush lit regions on the deck.
        z = K.TOP[kind] - PARAPET
        parts.append(box("rooflight", x - .7, x + .7, y - .7, y + .7, z - .1, z + .38, EDGE,
                         top=K.PATCH[K.ROOFLIGHT], taper=-.12))
    if level < 2:
        for x, y, kind in lay.vents:
            parts.append(drum("vent stack", x, y, K.TOP[kind] - PARAPET - .1, K.TOP[kind] + .55,
                              r=.22, n=8, patch=STEEL))
    return parts


def props(lay, level):
    """Yard clutter: a skip, a flatbed trailer, drums and pallets."""
    if level == 3:
        return []
    parts = []
    if lay.skip:
        # Open-topped: the dark top face reads as the load inside the rim.
        parts.append(box("skip", *lay.skip, K.Z0, SKIP_TOP, K.PATCH[K.SKIP], top=DARK, taper=SKIP_TAPER))
    if level == 2:
        return parts
    if lay.trailer:
        x, y = lay.trailer
        trailer = K.PATCH[K.TRAILER]
        parts += [box("trailer bed", x, x + 2.1, y, y + 4.2, .62, TRAILER_TOP, trailer),
                  box("trailer drawbar", x + .9, x + 1.2, y - 1.4, y + .1, .55, .66, trailer)]
        for dy in (1.6, 2.6):
            for dx in (-.1, 1.96):
                parts.append(box("trailer wheel", x + dx, x + dx + .24, y + dy, y + dy + .62,
                                 K.Z0 - .02, .62, K.PATCH[K.RUBBER]))
    for x, y in lay.drums:
        parts.append(drum("drum", x, y, K.Z0 - .02, DRUM_TOP))
    for x0, x1, y0, y1, h in lay.pallets:
        parts.append(box("pallets", x0, x1, y0, y1, K.Z0 - .02, h, K.PATCH[K.WOOD]))
    return parts


def prop_regions(lay):
    """Plan bounds of the skip, trailer and local groups of drums and pallets."""
    regions = {}
    if lay.skip:
        left, right, front, back = lay.skip
        plan = (left - SKIP_TAPER, right + SKIP_TAPER, front - SKIP_TAPER, back + SKIP_TAPER)
        regions["skip"] = parking_pack.PartRegion(plan, SKIP_TOP, last_lod=2)
    if lay.trailer:
        x, y = lay.trailer
        plan = (x - .1, x + 2.2, y - 1.4, y + 4.2)
        regions["trailer"] = parking_pack.PartRegion(plan, TRAILER_TOP, last_lod=1)
    if lay.drums:
        xs, ys = zip(*lay.drums)
        plan = (min(xs) - DRUM_RADIUS, max(xs) + DRUM_RADIUS,
                min(ys) - DRUM_RADIUS, max(ys) + DRUM_RADIUS)
        regions["drums"] = parking_pack.PartRegion(plan, DRUM_TOP, last_lod=1)
    if lay.pallets:
        left, right, front, back, top = zip(*lay.pallets)
        plan = (min(left), max(right), min(front), max(back))
        regions["pallets"] = parking_pack.PartRegion(plan, max(top), last_lod=1)
    return regions


def end_block_regions(lay):
    """Keep a projecting office or wing from enlarging the central hall's box."""
    regions = {}
    for block in lay.blocks:
        if block.kind == "hall":
            continue
        left, right, front, back = block.plan
        for x0, x1, y0, y1 in lay.canopies:
            if left <= x0 and x1 <= right and y0 <= front <= y1:
                front = y0
        top = K.TOP[block.kind]
        if any(kind == block.kind for _, kind in lay.plant):
            top += 1.35 - PARAPET
        regions[block.name] = parking_pack.PartRegion((left, right, front, back), top)
    return regions


def ladder_of(lay):
    p, q, kind, s, _ = lay.ladder
    top = K.TOP[kind]
    return roof_safety.WallLadder(roof_safety.Eave(p, q, top, 0, top, 0), s, foot=K.Z0)


def build_lod(lay, level):
    parts = [block(b, level) for b in lay.blocks]
    if level < 3:
        for x0, x1, y0, y1 in lay.canopies:
            parts.append(box("entrance canopy", x0, x1, y0, y1, 3.12, 3.32, EDGE))
        parts += roof_plant(lay, level)
    parts += props(lay, level)
    obj = asset_build.union(yard(lay), parts)
    obj.name = f"{lay.name}_LOD{level}"
    obj.data.name = obj.name + "_mesh"
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bmesh.ops.remove_doubles(bm, verts=bm.verts[:], dist=.0001)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    if level >= 1:
        bmesh.ops.dissolve_limit(bm, angle_limit=.0001, verts=bm.verts[:], edges=bm.edges[:],
                                 delimit={'UV', 'MATERIAL'})
    bm.to_mesh(obj.data)
    bm.free()
    if level < 2:
        ladder = ladder_of(lay)
        if level == 1:
            ladder = roof_safety.WallLadder(ladder.eave, ladder.s, ladder.foot,
                                            brackets=[ladder.brackets[0], ladder.brackets[-1]])
        roof_safety.append(obj, roof_safety.solids([ladder], level, PAINT))
    return obj


def check_layout(lay):
    problems = roof_safety.problems(ladder_of(lay), "rear wall ladder", lay.ladder[4])
    x0, x1, y0, y1 = lay.lot
    for b in lay.blocks:
        x, r, y, t = b.plan
        if x < x0 or r > x1 or y < y0 or t > y1:
            problems.append(f"{b.name} outside the lot")
        if y < lay.front - 1.01:
            problems.append(f"{b.name} front reaches into the marked yard strip")
        length = {0: r - x, 2: r - x, 1: t - y, 3: t - y}
        for wall_index, items in b.openings.items():
            for s0, z0, s1, z1, _ in items:
                if s0 < .3 or s1 > length[wall_index] - .3 or z1 > K.TOP[b.kind] - K.FASCIA_H:
                    problems.append(f"{b.name} wall {wall_index} opening {s0}-{s1} off the wall")
        for sx0, sx1, _, sy1 in K.stalls(lay):
            if sx0 < r and sx1 > x and sy1 > y:
                problems.append(f"parking stall at x {sx0} runs into the {b.name}")
    for sx0, sx1, _, _ in K.stalls(lay):
        if sx0 < x0 or sx1 > x1:
            problems.append(f"parking stall at x {sx0} outside the lot")
    for cx, cy in K.loading_corners(lay):
        if not (x0 <= cx <= x1 and y0 <= cy <= lay.front):
            problems.append(f"truck stop corner ({cx:.2f}, {cy:.2f}) off the front yard")
    if lay.skip:
        sx0, sx1, sy0, sy1 = lay.skip
        for bx0, bx1, by0, by1 in K.stalls(lay):
            if sx0 < bx1 and sx1 > bx0 and sy0 < by1 and sy1 > by0:
                problems.append("skip stands in a parking stall")
    return problems


def make(L, here):
    """The Asset and build_all() for the hall described by L.LAYOUT."""
    lay = L.LAYOUT
    A = HallAsset(lay, here)
    return A, lambda: A.build_all(lambda: check_layout(lay), lambda level: build_lod(lay, level))
