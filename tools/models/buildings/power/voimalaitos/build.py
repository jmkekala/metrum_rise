# SPDX-License-Identifier: GPL-2.0-only

"""Rebuild the municipal CHP exterior inside Blender, after running facade_atlas.py."""

from pathlib import Path
import math
import sys

import bmesh
import bpy
from mathutils import Vector, geometry

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[2] / "scripts")]
import asset_build
import facade_atlas as L
import parking_pack
import roof_safety

BLENDER_MIN = asset_build.BLENDER_MIN
asset_build.check_toolchain()
NAME = "voimalaitos"


class PlantAsset(asset_build.Asset):
    def export_all(self):
        written = super().export_all()
        regions = {
            "machine_hall": parking_pack.PartRegion(HALL, 14.35),
            "fuel_shed": parking_pack.PartRegion(RECEPTION, 8.55),
            "stack": parking_pack.PartRegion((-19.2, -14.4, 17.6, 22.4), 68),
            "accumulator": parking_pack.PartRegion((5.9, 15.1, 11.3, 20.5), 13.25),
        }
        parking = [parking_pack.Bay((left + right) / 2, entry, 0, 1, right - left, end - entry, .1)
                   for left, right, entry, end in L.stalls()]
        x, entry, width, length = L.fuel_bay()
        loading = [parking_pack.Bay(x, entry, 0, 1, width, length)]
        w, d = L.YARD_HALF_WIDTH, L.YARD_HALF_DEPTH
        surfaces = {"plant yard": [[w, d], [-w, d], [-w, -d], [w, -d]],
                    "apron": [[-w, d], [w, d], [w, 25], [-w, 25]]}
        parking_pack.export(HERE, "voimalaitos", NAME, written, regions, parking, loading, surfaces)
        return written

    def preview_studio(self):
        camera = super().preview_studio()
        # The standard plane's far corners enter the frame of this 68 m landmark.
        bpy.data.objects["_studio_ground"].scale = (12, 12, 1)
        return camera

    def material(self, variant=None):
        mat = super().material(variant)
        if variant == "brown_brick":
            for node in mat.node_tree.nodes:
                if node.type == "TEX_IMAGE":
                    for kind in ("orm", "normal"):
                        if node.image.name == f"{NAME}_{kind}.png":
                            self._image(node, f"{NAME}_{kind}_brown_brick.png", "Non-Color")
        return mat


A = PlantAsset(NAME, str(HERE), L.VARIANTS, L.VARIANTS[0])
Z0 = .12
BOILER = (-23, -5, -1.8, 15.7)
HALL = (-26.5, 1.2, -15, -.9)
RECEPTION = (16.5, 28.4, -15, -2.7)
LADDER = roof_safety.WallLadder(roof_safety.Eave((-5, 15.7), (-23, 15.7), 34.4, 0, 34.4, 0),
                                3.4, foot=.64)
PAINT = roof_safety.Paint(1024, patch=L.PATCH[L.GALV])
STEEL = L.PATCH[L.GALV]
DARK = L.PATCH[L.SOOT]
EDGE = L.PATCH[L.EDGE]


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
            # Keep tiny closed metal faces inside their constant-colour patch.
            pixels = [(pixels[0]+math.cos(i*math.tau/len(verts)),
                       pixels[1]+math.sin(i*math.tau/len(verts))) for i in range(len(verts))]
        for loop, uv in zip(f.loops, pixels):
            loop[self.uv].uv = (uv[0]/1024, uv[1]/1024)
        return f

    def object(self):
        return asset_build.to_object(self, self.name)


def rect(x, y, r, t):
    return [(x, y), (r, y), (r, t), (x, t)]


def roof_uv(points, span=20):
    a, b = L.STRIPS[L.PLANT_ROOF]
    left = min(p[0] for p in points)
    width = max(p[0] for p in points) - left
    density = min(48, 580 / max(1, width))
    return [(8 + (p[0] - left) * density, (a+b)/2 + (p[1]/span)*(b-a)*.4) for p in points]


def wall(solid, p, q, z0, z1, band, items, level):
    """A constrained wall triangulation bounds each reveal and its single closing face."""
    start = Vector(p)
    along = Vector(q)-start
    width = along.length
    along.normalize()
    inside = Vector((-along.y, along.x))

    def place(s, z, depth=0):
        a = start+along*s+depth*inside
        return (a.x, a.y, z)

    def uv(s, z):
        return (s*64, band[0]+(z-z0)/(z1-z0)*(band[1]-band[0]))
    outline = rect(0, z0, width, z1)
    holes = [rect(*it[:4]) for it in items]
    if holes:
        points = outline+sum(holes, [])
        edges = [(j+i, j+(i+1) % 4) for j in range(0, len(points), 4) for i in range(4)]
        coords, _, faces, * \
            _ = geometry.delaunay_2d_cdt([Vector(v) for v in points], edges, [], 1, 1e-7)
        for face in faces:
            pts = [coords[i] for i in face]
            c = sum(pts, Vector((0, 0)))/len(pts)
            if any(a < c.x < b and lo < c.y < hi for a, lo, b, hi, _ in items):
                continue
            solid.face([place(*v) for v in pts], [uv(*v) for v in pts])
    else:
        solid.face([place(*v) for v in outline], [uv(*v) for v in outline])
    for h, (x, y, r, t, region) in zip(holes, items):
        depth = (.28 if region in (L.SHUTTER, L.FUEL)
                 else .20) if level < 2 and region != L.BADGE else 0
        close = [place(*v, depth) for v in h]
        if depth:
            outer = [place(*v) for v in h]
            for i in range(4):
                j = (i+1) % 4
                solid.face([outer[i], outer[j], close[j], close[i]], EDGE)
        if region == L.RIBBON:
            pixels = [(1+(s-x)*51, region[0]+(z-y)/(t-y)*(region[1]-region[0])) for s, z in h]
        elif region == L.STAIR:
            a, b, c, d = region
            pixels = rect(a, b+(y-1)/32*(d-b), c, b+(t-1)/32*(d-b))
        else:
            pixels = rect(*region)
        solid.face(close, pixels)


def block(name, plan, sections, openings, level, parapet=.38, base=.07):
    x, r, y, t = plan
    ring = rect(x, y, r, t)
    m = Solid(name)
    m.face([(a, b, base) for a, b in reversed(ring)], DARK)
    bottom = base
    for k, (top, band) in enumerate(sections):
        for i, p in enumerate(ring):
            wall(m, p, ring[(i+1) % 4], bottom, top, band, openings.get((k, i), []), level)
        bottom = top
    inner = rect(x+.20, y+.20, r-.20, t-.20)
    for i in range(4):
        j = (i+1) % 4
        if level == 3:
            m.face([(*ring[i], top), (*ring[j], top), (*inner[j],
                   top-parapet), (*inner[i], top-parapet)], EDGE)
        else:
            m.face([(*ring[i], top), (*ring[j], top), (*inner[j], top), (*inner[i], top)], STEEL)
            m.face([(*inner[i], top), (*inner[j], top),
                   (*inner[j], top-parapet), (*inner[i], top-parapet)], EDGE)
    deck = [(*v, top-parapet) for v in inner]
    if name == "boiler":
        m.face(deck, rect(*L.BOILER_DECK))
    else:
        m.face(deck, roof_uv(deck))
    return m.object()


def girder(name, p, q, width, height, patch=STEEL):
    """Rectangular hollow-section exterior between two centreline points."""
    p, q = Vector(p), Vector(q)
    axis = (q-p).normalized()
    side = axis.cross(Vector((0, 0, 1)))
    if side.length < .01:
        side = Vector((1, 0, 0))
    side.normalize()
    up = side.cross(axis).normalized()
    rings = [[end+side*s*width/2+up*z*height/2 for s, z in rect(-1, -1, 1, 1)] for end in (p, q)]
    m = Solid(name)
    for ring in rings:
        m.face(ring, patch)
    for i in range(4):
        j = (i+1) % 4
        m.face([rings[0][i], rings[0][j], rings[1][j], rings[1][i]], patch)
    return m.object()


def paved_yard():
    m = Solid("paved apron")
    d, frontage = L.YARD_HALF_DEPTH, L.YARD_FRONTAGE_END
    for y, t, front in [(-d, frontage, True), (frontage, d, False)]:
        # The long edges split at the paint boundary; both roof panels use that edge.
        ring = rect(-L.YARD_HALF_WIDTH, y, L.YARD_HALF_WIDTH, t)
        upper = [(*v, Z0) for v in ring]
        m.face(upper, rect(*L.YARD) if front else L.YARD_BLANK)
        m.face([(*v, 0) for v in ring], DARK)
        for i in ([0, 1, 3] if front else [1, 2, 3]):
            j = (i+1) % 4
            m.face([(*ring[i], 0), (*ring[j], 0), upper[j], upper[i]], EDGE)
    return m.object()


def vessel(name, xy, profile, n):
    """Lathe the open flue, exposed lips and tapered tank shoulder from their sections."""
    m = Solid(name)
    rings = [[(xy[0]+r*math.cos(i*math.tau/n), xy[1]+r*math.sin(i*math.tau/n), z)
              for i in range(n)] for r, z, _ in profile]
    m.face(rings[0], DARK)
    for idx, (_, _, finish) in enumerate(profile[1:], 1):
        a, b = rings[idx-1], rings[idx]
        for i in range(n):
            j = (i+1) % n
            if isinstance(finish, int):
                lo, hi = L.STRIPS[finish]
                if finish == L.TANK:
                    # Insulate the tank's V range from the stack beacon at forced mip 4.
                    lo, hi = lo + 10, hi - 10
                if finish == L.STACK:
                    va = lo+(hi-lo)*a[i][2]/68
                    vb = lo+(hi-lo)*b[i][2]/68
                else:
                    va, vb = lo, hi
                pixels = rect(i*1024/n, va, (i+1)*1024/n, vb)
            else:
                pixels = finish
            f = m.face([a[i], a[j], b[j], b[i]], pixels)
            f.smooth = isinstance(finish, int)
    m.face(rings[-1], DARK if name == "chimney" else STEEL)
    return m.object()


def conveyor(level):
    high = Vector((-5.65, 5.6, 21.5))
    low = Vector((23.7, -5.35, 6.72))
    axis = high-low
    side = Vector((axis.y, -axis.x, 0)).normalized()

    def at(t, s, z):
        return low+axis*t+side*s+Vector((0, 0, z))
    m = Solid("inclined enclosed belt")
    rings = [[at(t, s, z) for s, z in rect(-1.46, 0, 1.46, 2.85)] for t in (0, 1)]
    for ring in rings:
        m.face(ring, EDGE)
    for i in range(4):
        j = (i+1) % 4
        quad = [rings[0][i], rings[1][i], rings[1][j], rings[0][j]]
        if i in (1, 3):
            a, b = L.BRIDGE
            if i == 3:
                a, b = b, a
            uv = rect(0, a, axis.length*56, b)
        else:
            uv = roof_uv(quad) if i == 2 else EDGE
        m.face(quad, uv)
    parts = [m.object()]
    for t in (.34, .73):
        z = at(t, 0, 0).z
        splay = .54
        for s in (-1, 1):
            foot = at(t, s*(1.20+splay), 0)
            foot.z = .08
            head = at(t, s*1.20, .16)
            parts.append(girder("trestle leg", foot, head, .34, .34))
        if level <= 1:
            # Front and back frames stand a full panel apart along the belt.
            run = Vector((axis.x, axis.y, 0)).normalized()
            run *= 1.65
            rise = 1.65*axis.z/math.hypot(axis.x, axis.y)
            for sign in (-1, 1):
                foot = at(t, sign*(1.20+splay), 0)
                foot.z = .08
                top = at(t, sign*1.20, .15)
                parts.append(girder("trestle trailing leg", foot+run,
                             top+run+Vector((0, 0, rise)), .32, .32))
                mid = foot.lerp(top, .52)
                mid2 = mid+run+Vector((0, 0, rise*.52))
                parts.append(girder("longitudinal diagonal", foot, mid2, .19, .19))
                parts.append(girder("longitudinal diagonal", mid2, top, .19, .19))
                parts.append(girder("trestle half-height tie", mid, mid2, .20, .20))
        if level <= 2:
            tiers = 2 if level < 2 else 1
            for k in range(tiers):
                def brace(sign, frac):
                    p = at(t, sign*(1.20+splay*(1-frac)), 0)
                    p.z = .35+(z-.45)*frac
                    return p
                sign = (-1)**k
                parts.append(girder("trestle diagonal", brace(-sign, k/tiers),
                             brace(sign, (k+1)/tiers), .17, .17))
                if k:
                    parts.append(girder("trestle tie", brace(-1, k/tiers),
                                 brace(1, k/tiers), .19, .22))
    return parts


def intake_hood(y):
    """Folded projecting rain hood with a sloping lid and sheltered grille."""
    m = Solid("boiler intake")
    yz = [(-5.08, 25.5), (-3.82, 25.5), (-3.82, 26.73), (-4.79, 27.45), (-5.08, 27.45)]
    rings = [[(x, yy, z) for x, z in yz] for yy in (y, y+2.35)]
    for ring in rings:
        m.face(ring, STEEL)
    for i in range(5):
        j = (i+1) % 5
        pts = [rings[0][i], rings[1][i], rings[1][j], rings[0][j]]
        m.face(pts, rect(*L.LOUVRE) if i == 1 else STEEL)
    return m.object()


def roof_plant(level):
    parts = [intake_hood(8.5), intake_hood(12.1)]
    for x, y in [(-18, 4), (-12.4, 9.4)]:
        # Hood walls have a bank of slats below a folded weather cap.
        plan = (x-1.45, x+1.45, y-1.05, y+1.05)
        m = Solid("extract hood")
        ring = rect(plan[0], plan[2], plan[1], plan[3])
        for i in range(4):
            j = (i+1) % 4
            quad = [(*ring[i], 33.84), (*ring[j], 33.84), (*ring[j], 35.62), (*ring[i], 35.62)]
            m.face(quad, rect(*L.LOUVRE))
        m.face([(*p, 33.84) for p in ring], DARK)
        m.face([(*p, 35.62) for p in ring], STEEL)
        parts.append(m.object())
    if level < 2:
        # Rear ladder accesses the flat service deck. Split the guardrail at the ladder.
        corners = rect(-22.84, -1.64, -5.16, 15.54)
        runs = [(p, corners[(i+1) % 4]) for i, p in enumerate(corners) if i != 2]
        runs.extend([((corners[2][0], 15.54), (-7.9, 15.54)), ((-8.9, 15.54), corners[3])])
        for start, end in runs:
            p, q = Vector(start), Vector(end)
            d = (q-p).normalized()
            for z in ([34.75, 35.24] if level == 0 else [35.24]):
                a, b = p-d*.045, q+d*.045
                parts.append(girder("guardrail", (a.x, a.y, z), (b.x, b.y, z), .08, .08))
            count = math.ceil((q-p).length/(2.3 if level == 0 else 3.7))
            for k in range(count):
                a = p+(q-p)*((k+.45)/count)
                parts.append(girder("stanchion", (a.x, a.y, 34.35), (a.x, a.y, 35.265), .084, .084))
    ladder = LADDER
    if level == 1:
        ladder = roof_safety.WallLadder(LADDER.eave, LADDER.s, LADDER.foot,
                                        brackets=[LADDER.brackets[0], LADDER.brackets[-1]])
    modes = ((1, True), (4, True), (None, False), (None, False))
    for mesh, name in roof_safety.solids([ladder], level, PAINT, modes=modes):
        parts.append(asset_build.to_object(mesh, name))
    return parts


def build_lod(level):
    hall = {(0, 0): [(1.25, 7.15, 26.25, 10.5, L.RIBBON), (7.9, .14, 9.05, 2.34, L.STAFF),
                     (18.0, .16, 23.2, 5.35, L.SHUTTER)],
            (0, 1): [(1.1, 7.15, 12.6, 10.5, L.RIBBON)], (0, 3): [(1.1, 7.15, 12.5, 10.5, L.RIBBON)]}
    boiler = {(1, 1): [(6, 16, 10.5, 18.2, L.LOUVRE)], (2, 0): [(2.0, 27.0, 6.5, 29.3, L.LOUVRE), (11.1, 29.4, 15.8, 32.5, L.BADGE)],
              (2, 2): [(2.2, 28.3, 12.3, 30.1, L.RIBBON)]}
    parts = [block("machine hall", HALL, [(12.8, L.LOW)], hall, level),
             block("boiler", BOILER, [(12.8, L.LOW),
                   (23.6, L.HIGH), (34.4, L.HIGH)], boiler, level),
             block("fuel receiving", RECEPTION, [(8.55, L.LOW)],
                   {(0, 0): [(2.65, .16, 9.35, 6.1, L.FUEL)], (0, 1): [(2.3, 5.85, 9.6, 7.5, L.RIBBON)]}, level),
             block("stair core", (-6.2, -2.1, -3.3, 1.4), [(33.6, L.LOW)],
                   {(0, 0): [(.52, 13.8, 3.55, 33.0, L.STAIR)], (0, 1): [(.77, 1.0, 3.91, 33.0, L.STAIR)]}, level)]
    profile = [(2.4, .08, None), (2.4, 2.6, L.STACK), (2.18, 3.05, EDGE),
               (1.57, 63.9, L.STACK), (1.55, 65.0, EDGE), (1.52, 67.6, L.STACK),
               (1.65, 67.72, STEEL), (1.65, 68, EDGE), (1.19, 68, STEEL), (1.19, 66.85, DARK)]
    if level >= 2:
        profile = [profile[i] for i in (0, 3, 4, 5, 7, 8, 9)]
    n = (32, 24, 16, 8)[level]
    parts.append(vessel("chimney", (-16.8, 20), profile, n))
    tank = [(4.6, .08, None), (4.6, 12.2, L.TANK), (4.36, 12.55, STEEL), (1.25, 13.25, L.TANK)]
    if level == 3:
        tank.pop(2)
    parts.append(vessel("accumulator", (10.5, 15.9), tank, (32, 24, 16, 8)[level]))
    if level <= 1:
        # Two opposed red obstruction lamps on each service band.
        for z, r in [(34, 1.87), (65.15, 1.55)]:
            for sign in (-1, 1):
                parts.append(girder("obstruction lamp", (-16.8, 20+sign*(r-.12), z),
                                    (-16.8, 20+sign*(r+.22), z), .31, .29, L.PATCH[L.LAMP]))
    parts += conveyor(level)
    if level < 3:
        parts += roof_plant(level)
    # A raised extraction monitor vents the crane hall above the ribbon windows.
    parts.append(block("machine hall roof monitor", (-21, -8, -10.4, -7.4),
                       [(14.35, L.BRIDGE)], {(0, 0): [(.55, 12.99, 12.45, 14.02, L.LOUVRE)]}
                       if level < 3 else {}, level, parapet=.15, base=12.31))
    # Rectangular insulated flue crossing the gap behind the boiler.
    parts.append(girder("flue connector", (-16.8, 15.5, 6.3), (-16.8, 19.4, 6.3), 1.55, 1.65))
    obj = asset_build.union(paved_yard(), parts)
    obj.name = f"{NAME}_LOD{level}"
    obj.data.name = obj.name+"_mesh"
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bmesh.ops.remove_doubles(bm, verts=bm.verts[:], dist=.0001)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    if level >= 1:
        bmesh.ops.dissolve_limit(bm, angle_limit=.0001, verts=bm.verts[:], edges=bm.edges[:],
                                 delimit={'UV', 'MATERIAL'})
    bm.to_mesh(obj.data)
    bm.free()
    return obj


def check_layout():
    problems = roof_safety.problems(LADDER, "rear deck access", [("flue", 10.9, 12.7)])
    for x, r, y, t in (HALL, BOILER, RECEPTION):
        if x < -29.5 or r > 29.5 or y < -15 or t > 24:
            problems.append("building outside clear service envelope")
    return problems


def build_all():
    return A.build_all(check_layout, build_lod)


if __name__ == "__main__":
    bpy.context.preferences.filepaths.save_version = 0
    A.main(build_all)
