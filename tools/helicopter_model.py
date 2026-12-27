# SPDX-License-Identifier: GPL-3.0-or-later
"""Builds the helicopter of drive mode (docs/vehicles.md "Flying"), our own design.

    blender -b --factory-startup -P tools/helicopter_model.py -- OUT.glb [STILLS_DIR]

A light twin of the size used as a medical helicopter. Metres, Blender axes: +Y is the nose, +Z up,
the origin on the ground under the mast. The skin is one lofted surface; doors, seams and windows
are cut out of it, so they are gaps and panes, not paint. Nodes: `body_0..2` (near to far),
`rotor_0..1`, `tail_0..1`, `pilot`, `stretcher`, `lettering`, `clam_left/right`, `letters_left/right`,
`crew_door`, `letters_crew`. The rotors and doors turn about their own origins.
The lettering is a part of its own, for the medical paint only: change LETTERING.
"""

import math
import os
import sys

import bmesh
import bpy
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree

ROTOR_M = 5.2
TAIL_M = 0.92
HUB = Vector((0.0, 0.0, 3.28))
TAIL_HUB = Vector((-0.24, -6.3, 2.98))
# Each side's text: the words, their height, and the y and z of their middle.
LETTERING = [("MEDIHELI", 0.34, -2.86, 1.94), ("EL\u00c4", 0.13, 1.86, 1.07)]
FONT = "godot/assets/ui/fonts/OpenSans_SemiCondensed-Bold.ttf"
SKIN_M = 0.03

# Base colour, roughness, metallic, alpha, emission. The game sets the paints and the glass itself.
MATERIALS = {
    "paint": ((0.55, 0.04, 0.03), 0.3, 0.0, 1.0, 0.0),
    "paint_low": ((0.8, 0.8, 0.8), 0.3, 0.0, 1.0, 0.0),
    "paint_line": ((0.02, 0.02, 0.025), 0.3, 0.0, 1.0, 0.0),
    "glass": ((0.05, 0.07, 0.08), 0.04, 0.0, 0.3, 0.0),
    "glass_far": ((0.03, 0.04, 0.05), 0.08, 0.0, 1.0, 0.0),
    "lining": ((0.42, 0.42, 0.40), 0.85, 0.0, 1.0, 0.0),
    "rubber": ((0.015, 0.015, 0.017), 0.7, 0.0, 1.0, 0.0),
    "metal": ((0.40, 0.40, 0.39), 0.45, 0.15, 1.0, 0.0),
    "dark": ((0.035, 0.036, 0.04), 0.55, 0.0, 1.0, 0.0),
    "seat": ((0.05, 0.07, 0.11), 0.9, 0.0, 1.0, 0.0),
    "screen": ((0.03, 0.10, 0.14), 0.2, 0.0, 1.0, 0.6),
    "blade": ((0.05, 0.05, 0.055), 0.5, 0.0, 1.0, 0.0),
    "blade_tip": ((0.75, 0.55, 0.03), 0.5, 0.0, 1.0, 0.0),
    "lamp_white": ((0.95, 0.95, 0.9), 0.1, 0.0, 1.0, 1.0),
    "lamp_red": ((0.8, 0.02, 0.01), 0.1, 0.0, 1.0, 1.0),
    "lamp_green": ((0.01, 0.6, 0.12), 0.1, 0.0, 1.0, 1.0),
    "suit": ((0.10, 0.12, 0.10), 0.9, 0.0, 1.0, 0.0),
    "helmet": ((0.85, 0.85, 0.83), 0.3, 0.0, 1.0, 0.0),
    "lettering": ((0.02, 0.05, 0.12), 0.4, 0.0, 1.0, 0.0),
    "linen": ((0.85, 0.86, 0.84), 0.9, 0.0, 1.0, 0.0),
    "strap": ((0.75, 0.25, 0.02), 0.8, 0.0, 1.0, 0.0),
}

# The hull along the nose: y, its lowest and highest z, half width, how square it is (2 is an oval).
HULL = [
    (3.34, 1.03, 1.10, 0.03, 2.0),
    (3.27, 0.90, 1.24, 0.20, 2.1),
    (3.08, 0.76, 1.40, 0.42, 2.3),
    (2.72, 0.64, 1.60, 0.62, 2.6),
    (2.25, 0.57, 1.88, 0.755, 2.8),
    (1.75, 0.55, 2.08, 0.81, 3.0),
    (1.10, 0.55, 2.18, 0.83, 3.2),
    (-0.90, 0.55, 2.20, 0.83, 3.2),
    (-1.45, 0.62, 2.20, 0.82, 3.1),
    (-2.00, 0.88, 2.20, 0.74, 2.9),
    (-2.55, 1.30, 2.20, 0.55, 2.6),
    (-3.00, 1.58, 2.20, 0.38, 2.4),
    (-3.60, 1.72, 2.20, 0.27, 2.2),
    (-5.00, 1.84, 2.22, 0.20, 2.0),
    (-6.35, 1.96, 2.24, 0.14, 2.0),
    (-6.52, 2.06, 2.16, 0.04, 2.0),
]
# The engine cowling on its roof.
COWL = [
    (1.36, 2.08, 2.16, 0.10, 2.2),
    (1.18, 2.00, 2.32, 0.30, 2.4),
    (0.75, 1.96, 2.60, 0.47, 2.7),
    (0.10, 1.94, 2.74, 0.56, 3.0),
    (-1.20, 1.94, 2.74, 0.57, 3.0),
    (-2.00, 1.94, 2.64, 0.50, 2.8),
    (-2.70, 1.96, 2.42, 0.32, 2.5),
    (-3.15, 2.00, 2.24, 0.12, 2.2),
]

# Side openings as (y, z): the crew door and its window, the sliding door and its window, the rear one.
CREW_DOOR = [(2.52, 0.80), (2.56, 1.28), (2.02, 1.95), (1.72, 2.04), (1.12, 2.06), (1.12, 0.72), (2.2, 0.72)]
CREW_WINDOW = [(2.30, 1.18), (2.24, 1.40), (1.86, 1.86), (1.68, 1.95), (1.22, 1.97), (1.22, 1.14)]
SIDE_DOOR = [(1.05, 0.68), (1.05, 2.05), (-0.62, 2.05), (-0.62, 0.68)]
SIDE_WINDOW = [(0.90, 1.16), (0.90, 1.95), (-0.46, 1.95), (-0.46, 1.16)]
REAR_WINDOW = [(-0.82, 1.20), (-0.82, 1.94), (-1.36, 1.92), (-1.50, 1.62), (-1.44, 1.24)]
# From ahead, as (x, z): half the windscreen, and a window by the pilot's feet.
SCREEN = [(0.035, 1.36), (0.035, 2.04), (0.42, 1.99), (0.555, 1.74), (0.555, 1.50), (0.44, 1.36)]
CHIN = [(0.10, 0.86), (0.12, 1.08), (0.40, 1.10), (0.47, 1.00), (0.40, 0.84)]


# --- Surfaces -------------------------------------------------------------------------------------

def smooth_through(table, y):
    """The stations' values at `y`, monotone between them."""
    rows = sorted(table)
    xs = [r[0] for r in rows]
    y = min(max(y, xs[0]), xs[-1])
    k = max(i for i in range(len(xs) - 1) if xs[i] <= y)
    h = xs[k + 1] - xs[k]
    t = (y - xs[k]) / h
    out = []
    for c in range(1, len(rows[0])):
        slopes = [(rows[i + 1][c] - rows[i][c]) / (xs[i + 1] - xs[i]) for i in range(len(xs) - 1)]

        def tangent(i):
            if i == 0 or i == len(xs) - 1:
                return slopes[min(i, len(slopes) - 1)]
            a, b = slopes[i - 1], slopes[i]
            return 0.0 if a * b <= 0.0 else 2.0 * a * b / (a + b)

        m0, m1 = tangent(k), tangent(k + 1)
        p0, p1 = rows[k][c], rows[k + 1][c]
        out.append((2 * t**3 - 3 * t**2 + 1) * p0 + (t**3 - 2 * t**2 + t) * h * m0
                   + (3 * t**2 - 2 * t**3) * p1 + (t**3 - t**2) * h * m1)
    return out


def loft(table, along, around, inset=0.0):
    """A closed bmesh through `table`, moved `inset` metres inwards."""
    bm = bmesh.new()
    first, last = table[0][0], table[-1][0]
    rings = []
    for i in range(along + 1):
        # Denser at the nose, where it bends most.
        t = i / along
        y = first + (last - first) * (0.55 * t + 0.45 * t * t)
        low, high, half, power = smooth_through(table, y)
        ring = []
        for j in range(around):
            a = math.tau * j / around
            c, s = math.cos(a), math.sin(a)
            x = math.copysign(abs(c) ** (2.0 / power), c) * half
            z = math.copysign(abs(s) ** (2.0 / power), s) * (high - low) * 0.5 + (high + low) * 0.5
            ring.append(bm.verts.new((x, y, z)))
        rings.append(ring)
    for a, b in zip(rings, rings[1:]):
        for j in range(around):
            k = (j + 1) % around
            bm.faces.new((a[j], b[j], b[k], a[k]))
    bm.faces.new(rings[0])
    bm.faces.new(list(reversed(rings[-1])))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    if inset:
        bm.normal_update()
        moved = [(v, v.co - v.normal * inset) for v in bm.verts]
        for v, co in moved:
            v.co = co
    return bm


def rounded(points, radius, steps=5, grow=0.0):
    """`points` with rounded corners, `grow` metres larger all round."""
    n = len(points)
    area = sum(points[i][0] * points[(i + 1) % n][1] - points[(i + 1) % n][0] * points[i][1] for i in range(n))
    pts = [Vector(p) for p in (points if area > 0 else reversed(points))]
    if grow:
        moved = []
        for i in range(n):
            a, b, c = pts[i - 1], pts[i], pts[(i + 1) % n]
            u, w = (b - a).normalized(), (c - b).normalized()
            nu, nw = Vector((u.y, -u.x)), Vector((w.y, -w.x))
            mid = (nu + nw).normalized()
            moved.append(b + mid * grow / max(mid.dot(nu), 0.3))
        pts = moved
    out = []
    for i in range(n):
        a, b, c = pts[i - 1], pts[i], pts[(i + 1) % n]
        r = min(radius + grow, (a - b).length * 0.45, (c - b).length * 0.45)
        p, q = b + (a - b).normalized() * r, b + (c - b).normalized() * r
        for k in range(steps + 1):
            t = k / steps
            out.append(p * (1 - t) ** 2 + b * 2 * t * (1 - t) + q * t * t)
    return out


def prism(outline, hole, axis, near, far):
    """A closed bmesh of `outline` less `hole`, from `near` to `far` along the x or y axis."""
    bm = bmesh.new()

    def at(p, d):
        return (d, p[0], p[1]) if axis == "x" else (p[0], d, p[1])

    layers = []
    for d in (near, far):
        layers.append(([bm.verts.new(at(p, d)) for p in outline], [bm.verts.new(at(p, d)) for p in hole or []]))
    n = len(outline)
    for which in range(2 if hole else 1):
        a, b = layers[0][which], layers[1][which]
        for i in range(n):
            bm.faces.new((a[i], a[(i + 1) % n], b[(i + 1) % n], b[i]))
    for outer, inner in layers:
        if hole:
            for i in range(n):
                bm.faces.new((outer[i], outer[(i + 1) % n], inner[(i + 1) % n], inner[i]))
        else:
            bm.faces.new(outer)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    return bm


# --- Objects --------------------------------------------------------------------------------------

def material(name):
    found = bpy.data.materials.get(name)
    if found:
        return found
    colour, rough, metal, alpha, glow = MATERIALS[name]
    made = bpy.data.materials.new(name)
    made.use_nodes = True
    node = made.node_tree.nodes["Principled BSDF"]
    node.inputs["Base Color"].default_value = (*colour, 1.0)
    node.inputs["Roughness"].default_value = rough
    node.inputs["Metallic"].default_value = metal
    node.inputs["Alpha"].default_value = alpha
    if glow:
        node.inputs["Emission Color"].default_value = (*colour, 1.0)
        node.inputs["Emission Strength"].default_value = glow
    return made


def to_object(bm, name, colour):
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    mesh.materials.append(material(colour))
    made = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(made)
    return made


def cut(target, cutters, operation="DIFFERENCE"):
    for cutter in cutters:
        change = target.modifiers.new("cut", "BOOLEAN")
        change.operation = operation
        change.solver = "EXACT"
        change.material_mode = "TRANSFER"
        change.object = cutter
        bpy.context.view_layer.update()
        done = bpy.data.meshes.new_from_object(target.evaluated_get(bpy.context.evaluated_depsgraph_get()))
        target.modifiers.clear()
        target.data = done


def drop(*objects):
    for one in objects:
        bpy.data.objects.remove(one, do_unlink=True)


def keep_faces(target, names):
    """Deletes the faces of every other material."""
    slots = [s.name for s in target.data.materials]
    bm = bmesh.new()
    bm.from_mesh(target.data)
    bmesh.ops.delete(bm, geom=[f for f in bm.faces if slots[f.material_index] not in names], context="FACES")
    bm.to_mesh(target.data)
    bm.free()


def merge(parts, name):
    """One object of `parts`, their transforms applied and equal materials shared."""
    bm = bmesh.new()
    slots = []
    normals = []
    for part in parts:
        mesh = part.data
        first = len(bm.faces)
        base = len(bm.verts)
        index = []
        for slot in mesh.materials:
            if slot.name not in slots:
                slots.append(slot.name)
            index.append(slots.index(slot.name))
        turn = part.matrix_world.to_3x3().inverted().transposed()
        normals.extend((turn @ Vector(c.vector)).normalized() for c in mesh.corner_normals)
        bm.from_mesh(mesh)
        bm.faces.ensure_lookup_table()
        bm.verts.ensure_lookup_table()
        bmesh.ops.transform(bm, matrix=part.matrix_world, verts=bm.verts[base:])
        for face in bm.faces[first:]:
            face.material_index = index[face.material_index]
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    for slot in slots:
        mesh.materials.append(material(slot))
    mesh.polygons.foreach_set("use_smooth", [True] * len(mesh.polygons))
    mesh.normals_split_custom_set(normals)
    made = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(made)
    drop(*parts)
    return made


def smooth(target, degrees=35.0):
    target.data.polygons.foreach_set("use_smooth", [True] * len(target.data.polygons))
    target.data.set_sharp_from_angle(angle=math.radians(degrees))
    return target


def round_as(target, table, names, along=140, around=96):
    """The faces of `names` take the uncut surface's normals, so the cuts leave no dents."""
    whole = loft(table, along, around)
    whole.normal_update()
    tree = BVHTree.FromBMesh(whole)
    whole.faces.ensure_lookup_table()
    mesh = target.data
    mesh.polygons.foreach_set("use_smooth", [True] * len(mesh.polygons))
    slots = [s.name for s in mesh.materials]
    normals = [Vector(c.vector) for c in mesh.corner_normals]
    for face in mesh.polygons:
        flat = face.normal
        for loop in face.loop_indices:
            normals[loop] = flat.copy()
            if slots[face.material_index] in names:
                at = mesh.vertices[mesh.loops[loop].vertex_index].co
                _, _, index, _ = tree.find_nearest(at)
                near = whole.faces[index]
                if len(near.verts) > 4:
                    continue
                weights = [1.0 / max((v.co - at).length_squared, 1e-8) for v in near.verts]
                sum_ = Vector()
                for v, w in zip(near.verts, weights):
                    sum_ += v.normal * w
                sum_.normalize()
                if sum_.dot(flat) > 0.5:
                    normals[loop] = sum_
    mesh.normals_split_custom_set(normals)
    whole.free()
    return target


# --- Plain parts ----------------------------------------------------------------------------------

def box(size, at, colour, bevel=0.0, turn=None):
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0, matrix=Matrix.Diagonal((*size, 1.0)))
    if bevel:
        bmesh.ops.bevel(bm, geom=bm.edges[:], offset=bevel, segments=2, profile=0.5, affect="EDGES")
    if turn:
        bmesh.ops.transform(bm, matrix=Matrix.Rotation(turn[0], 4, turn[1]), verts=bm.verts)
    bmesh.ops.translate(bm, vec=at, verts=bm.verts)
    return smooth(to_object(bm, "box", colour), 30.0)


def tube(path, radius, colour, sides=10):
    """A pipe along `path`; `radius` one for all or one a point."""
    bm = bmesh.new()
    path = [Vector(p) for p in path]
    radii = radius if isinstance(radius, list) else [radius] * len(path)
    rings = []
    for i, p in enumerate(path):
        way = (path[min(i + 1, len(path) - 1)] - path[max(i - 1, 0)]).normalized()
        side = way.cross(Vector((0, 0, 1)) if abs(way.z) < 0.9 else Vector((0, 1, 0))).normalized()
        up = side.cross(way)
        rings.append([bm.verts.new(p + (side * math.cos(math.tau * k / sides) + up * math.sin(math.tau * k / sides)) * radii[i])
                      for k in range(sides)])
    for a, b in zip(rings, rings[1:]):
        for k in range(sides):
            bm.faces.new((a[k], a[(k + 1) % sides], b[(k + 1) % sides], b[k]))
    bm.faces.new(rings[0])
    bm.faces.new(rings[-1])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    return smooth(to_object(bm, "tube", colour), 50.0)


def ball(radius, at, colour, scale=(1, 1, 1), sides=16):
    bm = bmesh.new()
    bmesh.ops.create_uvsphere(bm, u_segments=sides, v_segments=sides // 2, radius=radius,
                              matrix=Matrix.Translation(at) @ Matrix.Diagonal((*scale, 1.0)))
    return smooth(to_object(bm, "ball", colour), 80.0)


def wing(sections, colour, sides=9):
    """A solid through aerofoil `sections`: middle, chord direction, thickness direction, thickness."""
    bm = bmesh.new()
    rings = []
    for middle, chord, thick, depth in sections:
        middle, chord, thick = Vector(middle), Vector(chord), Vector(thick)
        ring = []
        for k in range(sides * 2):
            up = k < sides
            t = k / sides if up else 2.0 - k / sides
            shape = 2.6 * (0.2969 * math.sqrt(t) - 0.126 * t - 0.3516 * t**2 + 0.2843 * t**3 - 0.1036 * t**4)
            ring.append(bm.verts.new(middle + chord * (0.5 - t) + thick * depth * shape * (1 if up else -1) * 1.9))
        rings.append(ring)
    n = sides * 2
    for a, b in zip(rings, rings[1:]):
        for k in range(n):
            bm.faces.new((a[k], a[(k + 1) % n], b[(k + 1) % n], b[k]))
    bm.faces.new(rings[0])
    bm.faces.new(rings[-1])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=0.0005)
    return smooth(to_object(bm, "wing", colour), 40.0)


# --- The hull -------------------------------------------------------------------------------------

def livery(target):
    """Splits the paint along two slanted lines: the upper colour, a line and the lower one."""
    bm = bmesh.new()
    bm.from_mesh(target.data)
    for name in ("paint_line", "paint_low"):
        if name not in [s.name for s in target.data.materials]:
            target.data.materials.append(material(name))
    slots = [s.name for s in target.data.materials]
    tilt = Vector((0.0, 0.105, 1.0)).normalized()
    heights = (1.06, 1.00)
    for height in heights:
        paint = [f for f in bm.faces if slots[f.material_index] == "paint"]
        geom = paint + list({e for f in paint for e in f.edges}) + list({v for f in paint for v in f.verts})
        bmesh.ops.bisect_plane(bm, geom=geom, dist=0.0001, plane_co=(0.0, 0.0, height), plane_no=tilt)
    for face in bm.faces:
        if slots[face.material_index] == "paint":
            over = (face.calc_center_median() - Vector((0.0, 0.0, heights[0]))).dot(tilt)
            under = (face.calc_center_median() - Vector((0.0, 0.0, heights[1]))).dot(tilt)
            if under < 0.0:
                face.material_index = slots.index("paint_low")
            elif over < 0.0:
                face.material_index = slots.index("paint_line")
    bm.to_mesh(target.data)
    bm.free()


def side_openings():
    out = []
    for outline, radius in ((CREW_WINDOW, 0.10), (SIDE_WINDOW, 0.12), (REAR_WINDOW, 0.10)):
        for side in (-1, 1):
            out.append((outline, radius, "x", side * 0.35, side * 1.2))
    for outline, radius in ((SCREEN, 0.07), (CHIN, 0.07)):
        for side in (-1, 1):
            out.append(([(x * side, z) for x, z in outline], radius, "y", 1.0 if outline is SCREEN else 2.0, 3.6))
    return out


def seams():
    out = []
    for outline, radius in ((CREW_DOOR, 0.12), (SIDE_DOOR, 0.10)):
        for side in (-1, 1):
            out.append((outline, radius, "x", side * 0.35, side * 1.2))
    return out


# The rear doors under the boom, for the stretcher: from their hinges back along the hull to where it
# is only the boom, and up to its underside.
REAR_DOOR_Y = (-1.66, -3.06)
REAR_DOOR_Z = 1.98
HINGE_X = 0.80
CLAMS = {}


def block(low, high):
    size = Vector(b - a for a, b in zip(low, high))
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0, matrix=Matrix.Translation((Vector(low) + Vector(high)) / 2) @ Matrix.Diagonal((*size, 1.0)))
    return to_object(bm, "block", "rubber")


def clamshells(outer):
    """Cuts the rear doors out of the hull into CLAMS, 8 mm smaller all round than their opening."""
    gap = 0.008
    for name, side in (("left", -1), ("right", 1)):
        door = outer.copy()
        door.data = outer.data.copy()
        bpy.context.scene.collection.objects.link(door)
        xs = sorted((side * gap * 0.5, side * 1.2))
        shape = block((xs[0], REAR_DOOR_Y[1] + gap, 0.0), (xs[1], REAR_DOOR_Y[0] - gap, REAR_DOOR_Z - gap))
        cut(door, [shape], "INTERSECT")
        drop(shape)
        livery(door)
        parts = [round_as(door, HULL, ["paint", "paint_low", "paint_line"])]
        # A handle by the middle.
        parts.append(box((0.10, 0.03, 0.03), (side * 0.13, -2.32, smooth_through(HULL, -2.32)[0] - 0.008), "metal", 0.006, (-0.65, "X")))
        CLAMS[name] = merge(parts, "clam_" + name)
    shape = block((-1.2, REAR_DOOR_Y[1], 0.0), (1.2, REAR_DOOR_Y[0], REAR_DOOR_Z))
    cut(outer, [shape])
    drop(shape)


CREW_HINGE = (0.70, 2.565, 0.0)


def crew_door(outer, parts, frame):
    """Leave a post between the top of the door and the windscreen."""
    outline = CREW_DOOR[:2] + [(2.30, 1.60), (1.90, 1.95), (1.62, 2.04)] + CREW_DOOR[4:]
    door = outer.copy()
    door.data = outer.data.copy()
    bpy.context.scene.collection.objects.link(door)
    for target, grow, operation in ((door, -0.005, "INTERSECT"), (outer, 0.005, "DIFFERENCE")):
        shape = to_object(prism(rounded(outline, 0.12, grow=grow), None, "x", 0.22, 1.2), "door", "rubber")
        cut(target, [shape], operation)
        drop(shape)
    # The rubber lip sits just below the paint.
    lip = to_object(loft(HULL, 110, 72, 0.008), "lip", "rubber")
    inside = to_object(loft(HULL, 110, 72, 0.020), "inside", "rubber")
    ring = prism(rounded(outline, 0.12, grow=0.0048), rounded(outline, 0.12, grow=-0.009), "x", 0.22, 1.2)
    strip = to_object(ring, "strip", "rubber")
    cut(lip, [strip], "INTERSECT")
    cut(lip, [inside])
    drop(strip, inside)
    # The rear corners swing slightly aft as the door starts to open.
    for v in lip.data.vertices:
        if v.co.y < 1.24:
            v.co.y += max(0.0, 0.70 - v.co.x) * 0.035
    parts.append(smooth(lip))
    # A stop behind the seal on the rear post.
    stop = to_object(loft(HULL, 50, 40, 0.036), "stop", "rubber")
    shape = block((0.42, 1.10, 0.73), (0.90, 1.17, 2.045))
    shape.data.materials[0] = material("dark")
    cut(stop, [shape], "INTERSECT")
    keep_faces(stop, ["rubber"])
    drop(shape)
    frame.append(smooth(stop))
    livery(door)
    parts.append(round_as(door, HULL, ["paint", "paint_low", "paint_line"]))


def about(target, pivot):
    """Moves `target`'s origin to `pivot`."""
    target.data.transform(Matrix.Translation(-Vector(pivot)))
    target.location = pivot
    return target


def hull(level, crew):
    along, around = ((110, 72), (40, 28), (16, 12))[level]
    if level == 2:
        shell = to_object(loft(HULL, along, around), "hull", "paint")
        shell.data.materials.append(material("glass_far"))
        for face in shell.data.polygons:
            c = face.center
            if c.z > 1.3 and -1.4 < c.y < 2.9 and c.z < 2.05:
                face.material_index = 1
        cowl = smooth(to_object(loft(COWL, 8, 10), "cowl", "paint"), 50.0)
        return [smooth(shell, 60.0), cowl]
    parts = []
    outer = to_object(loft(HULL, along, around), "hull", "paint")
    if level == 0:
        inner = loft(HULL, 50, 40, SKIN_M)
        bmesh.ops.reverse_faces(inner, faces=inner.faces)
        lining = to_object(inner, "lining", "lining")
        # One solid with a hollow in it.
        bm = bmesh.new()
        bm.from_mesh(outer.data)
        count = len(bm.faces)
        bm.from_mesh(lining.data)
        bm.faces.ensure_lookup_table()
        for face in bm.faces[count:]:
            face.material_index = 1
        outer.data.materials.append(material("lining"))
        bm.to_mesh(outer.data)
        bm.free()
        drop(lining)
    for outline, radius, axis, near, far in side_openings():
        hole = to_object(prism(rounded(outline, radius), None, axis, near, far), "hole", "rubber")
        if level == 0:
            pane = to_object(loft(HULL, along, around, 0.010), "pane", "glass")
            cut(pane, [hole], "INTERSECT")
            keep_faces(pane, ["glass"])
            panes = crew if outline is CREW_WINDOW and near > 0 else parts
            panes.append(round_as(pane, HULL, ["glass"]))
            cut(outer, [hole])
        else:
            pane = to_object(loft(HULL, along, around, -0.004), "pane", "glass_far")
            cut(pane, [hole], "INTERSECT")
            keep_faces(pane, ["glass_far"])
            parts.append(round_as(pane, HULL, ["glass_far"]))
        drop(hole)
    if level == 0:
        for outline, radius, axis, near, far in seams():
            if outline is CREW_DOOR and near > 0:
                continue
            gap = to_object(prism(rounded(outline, radius, grow=0.005), rounded(outline, radius, grow=-0.005), axis, near, far), "gap", "rubber")
            wide = to_object(prism(rounded(outline, radius, grow=0.03), rounded(outline, radius, grow=-0.03), axis, near, far), "wide", "rubber")
            strip = to_object(loft(HULL, along, around, 0.014), "strip", "rubber")
            cut(strip, [wide], "INTERSECT")
            parts.append(smooth(strip))
            cut(outer, [gap])
            drop(gap, wide)
    if level == 0:
        clamshells(outer)
        crew_door(outer, crew, parts)
    livery(outer)
    parts.append(round_as(outer, HULL, ["paint", "paint_low", "paint_line"]))
    cowl = to_object(loft(COWL, 60 if level == 0 else 20, 48 if level == 0 else 20), "cowl", "paint")
    if level == 0:
        # Air intakes, and the louvres over the gearbox.
        for side in (-1, 1):
            hole = to_object(prism(rounded([(0.72, 2.24), (0.72, 2.50), (0.30, 2.60), (0.30, 2.24)], 0.05), None, "x", side * 0.34, side * 0.9), "hole", "dark")
            cut(cowl, [hole])
            drop(hole)
            for i in range(6):
                slot = to_object(prism([(-0.55 - i * 0.09, 2.28), (-0.55 - i * 0.09, 2.56), (-0.60 - i * 0.09, 2.56), (-0.60 - i * 0.09, 2.28)], None, "x", side * 0.50, side * 0.9), "slot", "dark")
                cut(cowl, [slot])
                drop(slot)
    parts.append(round_as(cowl, COWL, ["paint"]))
    return parts


# --- What stands on it ----------------------------------------------------------------------------

def landing_gear(level):
    sides = (12, 6, 4)[level]
    parts = []
    for side in (-1, 1):
        x = side * 1.02
        rail = [(x, 1.95, 0.20), (x, 1.80, 0.09), (x, 1.62, 0.045), (x, 0.6, 0.045), (x, -1.45, 0.045)]
        parts.append(tube(rail if level < 2 else rail[2:], 0.042, "dark", sides))
        if level == 0:
            for y in (1.2, 0.2, -1.1):
                parts.append(box((0.07, 0.34, 0.02), (x, y, 0.010), "metal", 0.004))
            # The step under the doors, on its brackets.
            parts.append(box((0.17, 2.7, 0.025), (side * 0.99, 0.75, 0.40), "dark", 0.008))
            for y in (1.7, 0.75, -0.2):
                parts.append(tube([(side * 0.93, y, 0.39), (side * 0.70, y, 0.60)], 0.022, "metal", 8))
    for y in (1.15, -0.95):
        arch = []
        for k in range(13 if level == 0 else 7):
            t = k / (12 if level == 0 else 6) * 2.0 - 1.0
            arch.append((t * 1.02, y, 0.045 + 0.50 * (1.0 - abs(t) ** 3.2)))
        parts.append(tube(arch, 0.034, "dark", sides))
    return parts


def tail_surfaces(level):
    n = (9, 5, 3)[level]
    up, back = (0, 0, 1), (0, 1, 0)
    parts = [
        # The fin, swept back over the boom's end.
        wing([((0, -5.95, 2.05), (0, 0.95, 0), (1, 0, 0), 0.10), ((0, -6.28, 2.95), (0, 0.66, 0), (1, 0, 0), 0.085),
              ((0, -6.52, 3.42), (0, 0.46, 0), (1, 0, 0), 0.05)], "paint", n),
        wing([((0, -5.98, 2.05), (0, 0.60, 0), (1, 0, 0), 0.06), ((0, -6.16, 1.62), (0, 0.34, 0), (1, 0, 0), 0.04)], "paint_low", n),
        wing([((-1.12, -4.95, 2.05), (0, 0.42, 0), up, 0.045), ((1.12, -4.95, 2.05), (0, 0.42, 0), up, 0.045)], "paint", n),
    ]
    for side in (-1, 1):
        parts.append(wing([((side * 1.13, -5.08, 1.72), (0, 0.44, 0), (1, 0, 0), 0.03), ((side * 1.13, -4.98, 2.06), (0, 0.60, 0), (1, 0, 0), 0.035),
                           ((side * 1.13, -5.12, 2.46), (0, 0.36, 0), (1, 0, 0), 0.025)], "paint_low", n))
    if level == 0:
        # The tail rotor's shaft cover along the boom, its gearbox, and the guard under the fin.
        parts.append(tube([(0, -3.0, 2.24), (0, -3.4, 2.27), (0, -5.6, 2.27), (0, -5.75, 2.24)], [0.05, 0.075, 0.065, 0.04], "paint", 12))
        parts.append(tube([(0, -6.16, 1.64), (0, -6.42, 1.50), (0, -6.75, 1.52)], 0.016, "metal", 8))
    parts.append(tube([(0.03, TAIL_HUB.y, TAIL_HUB.z), (TAIL_HUB.x, TAIL_HUB.y, TAIL_HUB.z)], [0.10, 0.045], "metal", (14, 8, 5)[level]))
    return parts


def engines(level):
    parts = []
    sides = (18, 8, 5)[level]
    for side in (-1, 1):
        x = side * 0.30
        out = Vector((side * 0.26, -0.96, 0.10)).normalized()
        start = Vector((x, -1.95, 2.44))
        parts.append(tube([start, start + out * 0.30, start + out * 0.62], [0.125, 0.13, 0.145], "metal", sides))
        if level < 2:
            end = start + out * 0.623
            parts.append(tube([end - out * 0.004, end + out * 0.001], 0.125, "rubber", sides))
    # The mast and what turns the blades' pitch.
    parts.append(tube([(0, 0, 2.62), (0, 0, 2.84), (0, 0, 2.86), (0, 0, 3.2)], [0.20, 0.13, 0.062, 0.055], "metal", sides))
    if level == 0:
        parts.append(tube([(0, 0, 2.90), (0, 0, 2.95)], 0.19, "dark", 24))
        parts.append(tube([(0, 0, 2.96), (0, 0, 2.99)], 0.17, "metal", 24))
        for k in range(3):
            a = math.tau * k / 3 + 0.4
            parts.append(tube([(math.cos(a) * 0.16, math.sin(a) * 0.16, 2.70), (math.cos(a) * 0.17, math.sin(a) * 0.17, 2.92)], 0.012, "metal", 6))
    return parts


def fittings(crew):
    """What one sees only from close by."""
    parts = []
    for side in (-1, 1):
        # Handles in dark dishes, hinges, the sliding door's rail and its carriage.
        handle = crew if side > 0 else parts
        handle.append(box((0.025, 0.17, 0.065), (side * 0.818, 1.27, 0.98), "rubber", 0.01))
        handle.append(box((0.02, 0.13, 0.022), (side * 0.838, 1.27, 0.985), "metal", 0.006))
        parts.append(box((0.025, 0.17, 0.065), (side * 0.826, -0.44, 0.98), "rubber", 0.01))
        parts.append(box((0.02, 0.13, 0.022), (side * 0.846, -0.44, 0.985), "metal", 0.006))
        parts.append(tube([(side * 0.837, -0.60, 1.09), (side * 0.835, -1.20, 1.09), (side * 0.828, -1.50, 1.09)], 0.014, "metal", 8))
        parts.append(box((0.035, 0.10, 0.05), (side * 0.835, -0.64, 1.09), "metal", 0.008))
        if side > 0:
            # Hinge leaves and the inside pull.
            for z in (0.95, 1.23):
                crew.append(box((0.055, 0.04, 0.036), (0.674, 2.48, z), "metal", 0.005))
                crew.append(box((0.019, 0.09, 0.036), (0.70, 2.518, z), "metal", 0.004))
                x, y, _ = CREW_HINGE
                crew.append(tube([(x, y, z - 0.025), (x, y, z + 0.025)], 0.013, "metal", 10))
                parts.append(box((0.095, 0.035, 0.022), (0.66, 2.58, z + 0.037), "metal", 0.004))
            crew.append(tube([(0.78, 1.32, 1.01), (0.73, 1.35, 1.01), (0.72, 1.54, 1.01),
                              (0.77, 1.57, 1.01)], 0.014, "dark", 8))
        else:
            for z in (0.95, 1.55):
                at = (-0.690, 2.50, z) if z < 1.2 else (-0.641, 2.37, z)
                parts.append(box((0.03, 0.045, 0.09), at, "metal", 0.008))
        # The mirror by the pilot's feet and the wire cutters' blade come from the nose.
        parts.append(tube([(side * 0.30, 2.98, 1.42), (side * 0.36, 2.52, 1.70)], 0.010, "dark", 6))
        parts.append(box((0.022, 0.46, 0.03), (side * 0.36, 2.40, 1.77), "rubber", 0.004, (0.62, "X")))
    # Wipers' feet, the pitot tubes, a fuel cap, aerials, the winch-side hook and the roof's cutter.
    parts.append(tube([(0.13, 3.20, 1.02), (0.13, 3.46, 1.02)], 0.012, "metal", 8))
    parts.append(tube([(-0.13, 3.20, 1.02), (-0.13, 3.46, 1.02)], 0.012, "metal", 8))
    parts.append(tube([(0.80, -1.62, 1.55), (0.815, -1.62, 1.55)], 0.055, "metal", 16))
    parts.append(wing([((0, 1.62, 2.10), (0, 0.16, 0), (1, 0, 0), 0.02), ((0, 1.50, 2.42), (0, 0.07, 0), (1, 0, 0), 0.012)], "dark"))
    parts.append(wing([((0, -3.9, 1.75), (0, 0.18, 0), (1, 0, 0), 0.02), ((0, -4.05, 1.50), (0, 0.08, 0), (1, 0, 0), 0.012)], "dark"))
    parts.append(tube([(0, -4.4, 2.28), (0, -4.5, 2.62)], [0.010, 0.004], "dark", 6))
    # Lamps: landing light, sides, tail, and the red beacon on the fin.
    parts.append(tube([(0, 2.55, 0.62), (0, 2.60, 0.52)], [0.10, 0.11], "dark", 18))
    parts.append(ball(0.095, (0, 2.602, 0.518), "lamp_white", (1, 0.5, 0.5)))
    parts.append(ball(0.035, (-1.16, -4.86, 2.06), "lamp_red", (0.7, 1.4, 0.8)))
    parts.append(ball(0.035, (1.16, -4.86, 2.06), "lamp_green", (0.7, 1.4, 0.8)))
    parts.append(ball(0.03, (0, -6.74, 3.20), "lamp_white"))
    parts.append(ball(0.05, (0, -6.50, 3.46), "lamp_red", (0.8, 1.0, 1.0)))
    parts.append(ball(0.045, (0, 0.3, 0.545), "lamp_red", (1, 1, 0.8)))
    return parts


def seat(x, y, facing=1):
    parts = [
        box((0.46, 0.46, 0.11), (x, y, 1.03), "seat", 0.035),
        box((0.46, 0.11, 0.62), (x, y - facing * 0.25, 1.38), "seat", 0.035, None),
        box((0.26, 0.09, 0.17), (x, y - facing * 0.27, 1.78), "seat", 0.03),
        box((0.36, 0.36, 0.18), (x, y, 0.88), "dark", 0.01),
    ]
    for s in (-1, 1):
        parts.append(box((0.045, 0.012, 0.52), (x + s * 0.10, y - facing * 0.188, 1.42), "strap", 0.003))
    return parts


def cabin():
    floor = box((1.50, 4.00, 0.05), (0, 0.345, 0.765), "dark")
    inside = to_object(loft(HULL, 50, 40, SKIN_M + 0.012), "inside", "dark")
    cut(floor, [inside], "INTERSECT")
    drop(inside)
    parts = [floor]
    # Scuff plate along the edge of the floor.
    parts.append(box((0.07, 0.74, 0.014), (0.578, 1.56, 0.794), "metal", 0.004, (0.10, "Z")))
    parts.append(box((0.36, 0.15, 0.34), (0, 2.36, 0.95), "dark", 0.015))
    for x in (-0.38, 0.38):
        parts += seat(x, 1.55)
        parts.append(box((0.38, 0.39, 0.02), (x, 1.55, 0.972), "metal"))
        parts.append(box((0.19, 0.04, 0.06), (x, 1.29, 1.69), "dark"))
        # A stick between the knees, the lever beside the seat and the pedals.
        parts.append(tube([(x, 1.98, 0.79), (x, 1.96, 1.05), (x, 1.88, 1.22)], [0.014, 0.014, 0.022], "dark", 8))
        parts.append(tube([(x - 0.28, 1.45, 0.92), (x - 0.28, 1.78, 1.08)], [0.014, 0.022], "dark", 8))
        for s in (-1, 1):
            foot = x + s * 0.10
            parts.append(tube([(foot, 2.29, 0.78), (foot, 2.48, 0.87)], 0.016, "dark", 8))
            parts.append(box((0.09, 0.03, 0.14), (x + s * 0.10, 2.48, 0.92), "metal", 0.008, None))
    # The instrument panel with its hood and four screens, and the console between the seats.
    parts.append(box((1.02, 0.16, 0.34), (0, 2.42, 1.27), "dark", 0.03))
    parts.append(box((1.10, 0.30, 0.035), (0, 2.38, 1.455), "dark", 0.012))
    for x in (-0.37, -0.125, 0.125, 0.37):
        parts.append(box((0.21, 0.012, 0.20), (x, 2.334, 1.30), "screen", 0.004))
        for key in range(5):
            parts.append(box((0.021, 0.012, 0.014), (x + (key - 2) * 0.04, 2.336, 1.17), "metal"))
    parts.append(box((0.24, 0.85, 0.28), (0, 1.90, 0.92), "dark", 0.02))
    parts.append(box((0.17, 0.42, 0.012), (0, 2.02, 1.066), "screen", 0.004))
    # Behind: the attendants' seats facing back and forward by the right door, the stretcher's rails
    # on the left before the rear doors, and a wall with kit beside them.
    parts += seat(0.42, 0.72, -1)
    parts += seat(0.42, -0.55, 1)
    for x in (-0.60, -0.22):
        parts.append(box((0.045, 2.15, 0.05), (x, -0.15, 0.815), "metal", 0.006))
    parts.append(box((0.66, 0.05, 1.32), (0.40, -1.52, 1.45), "lining", 0.01))
    parts.append(box((0.46, 0.20, 0.36), (0.42, -1.40, 1.72), "linen", 0.02))
    parts.append(box((0.30, 0.018, 0.20), (0.42, -1.294, 1.74), "screen", 0.004))
    parts.append(tube([(-0.40, 0.55, 2.10), (-0.40, -1.2, 2.10)], 0.014, "metal", 8))
    return parts


def stretcher():
    """At its own origin between the bearers' hands, 1.95 m long, head towards the nose."""
    parts = [box((0.46, 1.86, 0.07), (0, 0, 0.0), "linen", 0.03), box((0.36, 0.28, 0.07), (0, 0.74, 0.06), "linen", 0.03)]
    for s in (-1, 1):
        parts.append(tube([(s * 0.25, 1.05, -0.03), (s * 0.25, -1.05, -0.03)], 0.016, "metal", 8))
    for y in (0.35, -0.10, -0.55):
        parts.append(box((0.50, 0.05, 0.012), (0, y, 0.040), "strap", 0.003))
    for y in (0.7, -0.7):
        parts.append(tube([(-0.25, y, -0.03), (0.25, y, -0.03)], 0.012, "metal", 8))
    return parts


def pilot():
    x, y = 0.38, 1.55
    parts = [
        ball(0.20, (x, y - 0.06, 1.38), "suit", (0.95, 0.62, 1.45)),
        ball(0.17, (x, y - 0.02, 1.15), "suit", (1.1, 0.95, 0.7)),
        tube([(x, y - 0.05, 1.60), (x, y - 0.03, 1.70)], 0.055, "suit", 10),
        ball(0.135, (x, y - 0.01, 1.80), "helmet", (0.95, 1.08, 1.0), 20),
        ball(0.128, (x, y + 0.022, 1.79), "rubber", (0.93, 1.03, 0.60), 24),
    ]
    for s in (-1, 1):
        parts.append(tube([(x + s * 0.09, y + 0.05, 1.13), (x + s * 0.12, y + 0.46, 1.15), (x + s * 0.10, y + 0.72, 0.86)], [0.085, 0.07, 0.05], "suit", 10))
        parts.append(ball(0.075, (x + s * 0.10, y + 0.80, 0.84), "rubber", (0.7, 1.5, 0.6), 10))
    parts.append(tube([(x + 0.19, y - 0.05, 1.55), (x + 0.25, y + 0.10, 1.30), (x + 0.03, y + 0.33, 1.24)], [0.06, 0.05, 0.04], "suit", 10))
    parts.append(tube([(x - 0.19, y - 0.05, 1.55), (x - 0.27, y + 0.02, 1.28), (x - 0.27, y + 0.22, 1.08)], [0.06, 0.05, 0.04], "suit", 10))
    return parts


def lettering():
    """LETTERING laid on both sides of the hull, reading from the left on each."""
    tree = BVHTree.FromBMesh(loft(HULL, 140, 96))
    font = bpy.data.fonts.load(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", FONT))
    parts = []
    on_doors = {"left": [], "right": [], "crew": []}
    for words, height, y, z in LETTERING:
        for side in (-1, 1):
            curve = bpy.data.curves.new("words", "FONT")
            curve.body = words
            curve.font = font
            curve.size = height / 0.714  # The font's capitals.
            curve.align_x = "CENTER"
            text = bpy.data.objects.new("words", curve)
            bpy.context.scene.collection.objects.link(text)
            bpy.context.view_layer.update()
            bm = bmesh.new()
            flat = bpy.data.meshes.new_from_object(text.evaluated_get(bpy.context.evaluated_depsgraph_get()))
            bm.from_mesh(flat)
            drop(text)
            # Fine enough to follow the hull's curve.
            for k in range(1, 12):
                bmesh.ops.bisect_plane(bm, geom=bm.verts[:] + bm.edges[:] + bm.faces[:], plane_co=(0, height * k / 12, 0), plane_no=(0, 1, 0))
            for v in bm.verts:
                at = Vector((side * 2.0, y + side * v.co.x, z - height * 0.5 + v.co.y))
                hit, normal, _, _ = tree.ray_cast(at, Vector((-side, 0, 0)))
                if hit is None:
                    raise ValueError("%s does not fit on the hull" % words)
                v.co = hit + normal * 0.009
            group = on_doors["crew"] if side > 0 and 1.12 < y < 2.52 and 0.72 < z < 1.14 else parts
            group.append(smooth(to_object(bm, "words", "lettering"), 60.0))
    # What lies on a rear door is a part of its own.
    for part in parts:
        bm = bmesh.new()
        bm.from_mesh(part.data)
        for co, no in (((0, REAR_DOOR_Y[0], 0), (0, 1, 0)), ((0, 0, REAR_DOOR_Z), (0, 0, 1))):
            bmesh.ops.bisect_plane(bm, geom=bm.verts[:] + bm.edges[:] + bm.faces[:], plane_co=co, plane_no=no)

        def on_door(face):
            at = face.calc_center_median()
            return REAR_DOOR_Y[1] < at.y < REAR_DOOR_Y[0] and at.z < REAR_DOOR_Z

        door = bm.copy()
        bmesh.ops.delete(door, geom=[f for f in door.faces if not on_door(f)], context="FACES")
        bmesh.ops.delete(bm, geom=[f for f in bm.faces if on_door(f)], context="FACES")
        if door.faces:
            side = "left" if door.faces[:][0].calc_center_median().x < 0.0 else "right"
            on_doors[side].append(smooth(to_object(door, "words", "lettering"), 60.0))
        else:
            door.free()
        bm.to_mesh(part.data)
        bm.free()
    return parts, on_doors


# --- Rotors ---------------------------------------------------------------------------------------

def main_rotor(level):
    parts = []
    n = (9, 4)[level]
    if level == 0:
        parts.append(tube([(0, 0, -0.12), (0, 0, -0.05), (0, 0, 0.05), (0, 0, 0.13)], [0.12, 0.17, 0.17, 0.09], "metal", 24))
        parts.append(ball(0.09, (0, 0, 0.13), "dark", (1, 1, 0.5)))
    for k in range(4):
        turn = Matrix.Rotation(math.tau * k / 4 + math.pi / 4, 4, "Z")
        blade = []
        sections = []
        for t in ((0.0, 0.08, 0.35, 0.7, 0.93), (0.0, 0.93))[level]:
            r = 0.72 + (ROTOR_M - 0.72) * t
            twist = math.radians(9.0 - 9.0 * t)
            chord = 0.20 if t == 0.0 else 0.30
            # They droop a little towards the tips.
            sections.append(((r, 0, 0.02 - 0.10 * t * t), (0, chord * math.cos(twist), chord * math.sin(twist)), (0, 0, 1), 0.036 - 0.012 * t))
        blade.append(wing(sections, "blade", n))
        end = sections[-1]
        tip = ((ROTOR_M, -0.05, -0.085), (0, 0.16, 0), (0, 0, 1), 0.016)
        blade.append(wing([end, tip], "blade_tip", n))
        if level == 0:
            # The arm, its damper and the link that sets the blade's pitch.
            blade.append(box((0.62, 0.15, 0.075), (0.42, 0, 0.0), "metal", 0.02))
            blade.append(tube([(0.24, 0.13, 0.03), (0.62, 0.12, 0.03)], 0.026, "dark", 10))
            blade.append(tube([(0.19, -0.13, -0.30), (0.36, -0.15, -0.03)], 0.013, "metal", 8))
            for x in (0.66, 0.74):
                blade.append(tube([(x, 0, -0.055), (x, 0, 0.060)], 0.02, "dark", 8))
        for part in blade:
            part.matrix_world = turn
        parts += blade
    bpy.context.view_layer.update()
    return parts


def tail_rotor(level):
    parts = [tube([(-0.07, 0, 0), (0.07, 0, 0)], [0.05, 0.075], "metal", (14, 6)[level])]
    for k in range(4):
        turn = Matrix.Rotation(math.tau * k / 4, 4, "X")
        made = [
            wing([((0, 0, 0.16), (0.02, 0.13, 0), (1, 0, 0), 0.02), ((0, 0, 0.72), (0.0, 0.16, 0), (1, 0, 0), 0.014)], "blade", (6, 3)[level]),
            wing([((0, 0, 0.72), (0.0, 0.16, 0), (1, 0, 0), 0.014), ((0, 0, TAIL_M), (0.0, 0.15, 0), (1, 0, 0), 0.010)], "blade_tip", (6, 3)[level]),
        ]
        if level == 0:
            made.append(tube([(0, 0, 0.04), (0, 0, 0.18)], 0.022, "metal", 8))
        for part in made:
            part.matrix_world = turn
        parts += made
    bpy.context.view_layer.update()
    return parts


# --- Out ------------------------------------------------------------------------------------------

def build():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    made = {}
    crew = []
    for level in range(3):
        parts = hull(level, crew) + landing_gear(level) + tail_surfaces(level) + engines(level)
        if level == 0:
            parts += fittings(crew) + cabin()
        made["body_%d" % level] = merge(parts, "body_%d" % level)
    for level in range(2):
        made["rotor_%d" % level] = merge(main_rotor(level), "rotor_%d" % level)
        made["rotor_%d" % level].location = HUB
        made["tail_%d" % level] = merge(tail_rotor(level), "tail_%d" % level)
        made["tail_%d" % level].location = TAIL_HUB
    made["pilot"] = merge(pilot(), "pilot")
    words, on_doors = lettering()
    made["lettering"] = merge(words, "lettering")
    for side, sign in (("left", -1), ("right", 1)):
        hinge = (sign * HINGE_X, REAR_DOOR_Y[0], 0.0)
        made["clam_" + side] = about(CLAMS[side], hinge)
        made["letters_" + side] = about(merge(on_doors[side], "letters_" + side), hinge)
    made["crew_door"] = about(merge(crew, "crew_door"), CREW_HINGE)
    if on_doors["crew"]:
        made["letters_crew"] = about(merge(on_doors["crew"], "letters_crew"), CREW_HINGE)
    made["stretcher"] = merge(stretcher(), "stretcher")
    made["stretcher"].location = (-0.41, -0.15, 0.90)
    for name, one in made.items():
        one.data.calc_loop_triangles()
        print("HELICOPTER %s: %d triangles" % (name, len(one.data.loop_triangles)))
    return made


def stills(made, folder):
    """Plain renders to judge the shape by."""
    scene = bpy.context.scene
    for name, one in made.items():
        one.hide_render = name[-1] in "12"
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 24
    scene.cycles.use_denoising = True
    scene.render.resolution_x, scene.render.resolution_y = 1500, 900
    world = bpy.data.worlds.new("sky")
    scene.world = world
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs[0].default_value = (0.62, 0.72, 0.85, 1)
    sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN"))
    sun.data.energy = 3.5
    sun.rotation_euler = (0.8, 0.25, 0.7)
    scene.collection.objects.link(sun)
    bm = bmesh.new()
    bmesh.ops.create_grid(bm, x_segments=1, y_segments=1, size=60)
    ground = to_object(bm, "ground", "lining")
    camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
    scene.collection.objects.link(camera)
    scene.camera = camera
    views = {
        "side": ((22, -1.3, 1.9), (0, -1.3, 1.9), 34),
        "letters": ((8, -4.6, 2.2), (0, -2.4, 1.7), 50),
        "front": ((0, 20, 1.9), (0, 0, 1.9), 40),
        "three-quarter": ((7.5, 9.0, 3.2), (0, -0.6, 1.5), 42),
        "rear": ((-7.5, -10.5, 4.0), (0, -2.0, 1.6), 42),
        "doors": ((4.2, 2.6, 1.75), (0, 0.9, 1.4), 45),
        "open": ((-2.6, -6.6, 1.7), (-0.2, -1.4, 1.35), 40),
        "hub": ((2.2, 2.6, 4.1), (0, -0.1, 3.0), 45),
        "cockpit": ((0.0, 0.55, 1.75), (0.0, 3.0, 1.35), 18),
    }
    for name, (eye, target, lens) in views.items():
        camera.location = eye
        camera.data.lens = lens
        camera.rotation_euler = (Vector(target) - Vector(eye)).to_track_quat("-Z", "Y").to_euler()
        scene.render.filepath = "%s/%s.png" % (folder, name)
        if name == "open":
            made["clam_left"].rotation_euler.z = -1.9
            made["clam_right"].rotation_euler.z = 1.9
            for side in ("left", "right"):
                made["letters_" + side].rotation_euler.z = made["clam_" + side].rotation_euler.z
        bpy.ops.render.render(write_still=True)
        if name == "open":
            for part in ("clam_left", "clam_right", "letters_left", "letters_right"):
                made[part].rotation_euler.z = 0.0
    drop(ground, sun, camera)


def main():
    args = sys.argv[sys.argv.index("--") + 1:]
    made = build()
    if len(args) > 1:
        stills(made, args[1])
        for one in made.values():
            one.hide_render = False
    bpy.ops.export_scene.gltf(filepath=args[0], export_format="GLB", export_yup=True, export_apply=True,
                              export_texcoords=False, export_animations=False)


main()
