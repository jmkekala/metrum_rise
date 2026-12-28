# SPDX-License-Identifier: GPL-3.0-or-later
"""A locked bin shed for blocks of flats: red boards, tiled gable roof, steel mesh door.

Metres; door at -Y, origin on the ground at the plan centre. Room for three 660 l bins along the
left wall (+X) and three 240 l along the right. `shed_door` turns about Z at DOOR.

    Blender -b --factory-startup -P shed.py
"""
import math
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.dont_write_bytecode = True
import bpy
bpy.ops.wm.read_factory_settings(use_empty=True)
from kit import *

wall = mat("shed_wall", (142, 62, 44), .85)
trim = mat("shed_trim", (52, 42, 37), .75)
inside = mat("shed_inside", (120, 104, 82), .9)
conc = mat("concrete", (140, 138, 132), .95)
tiles = mat("roof_tile", (78, 60, 50), .85), mat("roof_moss", (82, 77, 52), .95)
steel = mat("alu_galv", (156, 160, 163), .4, .7)
black = mat("dark", (24, 25, 26), .6)
paper = mat("white", (222, 222, 216), .5)
glow = mat("lamp_white", (240, 236, 220), .4)

HX, HY, T = 1.80, 2.60, .09
SILL, EAVE, SLOPE = .16, 2.22, math.tan(math.radians(23))
OVER, ENDS = .42, .45
DW, DH = .56, 2.10                                       # half the doorway, its top
DOOR = (-DW, -HY + .03)
HOLES = [(-2.05, -.35, 1.42, 1.94), (.35, .85, 1.46, 1.94), (1.45, 1.95, 1.46, 1.94)]
ridge = lambda x: EAVE + (HX - abs(x)) * SLOPE


def build(low=False):
    name = "shed_low" if low else "shed"
    B = Part(name)
    # slab and plinth
    B.box((-HX + .05, -HY + .05, -.25), (HX - .05, HY - .05, .03), conc, 0)
    B.box((-DW, -HY - .02, -.25), (DW, -HY + .06, .029), conc, 0)
    for g in (1, -1):
        B.box((g * (HX - T), -HY - .02, -.25), (g * (HX + .02), HY + .02, SILL), conc, 0)
        B.box((-HX + T, g * (HY - T), -.25), (HX - T, g * (HY + .02), SILL), conc, 0) if g > 0 else None
        B.box((g * DW, -HY - .02, -.25), (g * (HX - T), -HY + T, SILL), conc, 0)
    # long walls round their openings
    for g in (1, -1):
        def piece(y0, y1, z0, z1):
            B.box((g * (HX - T), y0, z0), (g * HX, y1, z1), wall, 0)
        if low:
            piece(-HY, HY, SILL, EAVE)
            for y0, y1, z0, z1 in HOLES:
                B.box((g * HX, y0, z0), (g * (HX + .01), y1, z1), trim, 0)
        else:
            piece(-HY, HY, SILL, 1.42)
            piece(-HY, HY, 1.94, EAVE)
            at = -HY
            for y0, y1, z0, z1 in HOLES:
                piece(at, y0, 1.42, 1.94)
                if z0 > 1.42:
                    piece(y0, y1, 1.42, z0)
                at = y1
                for a, b in (((y0 - .07, z0 - .07), (y1 + .07, z0)), ((y0 - .07, z1), (y1 + .07, z1 + .07)),
                             ((y0 - .07, z0), (y0, z1)), ((y1, z0), (y1 + .07, z1))):
                    B.box((g * (HX - .02), a[0], a[1]), (g * (HX + .035), b[0], b[1]), trim, .004, 1)
                n = 5
                for k in range(n):                       # slats
                    z = z0 + (k + .5) * (z1 - z0) / n
                    B.bar((g * (HX - .035), y0, z), (g * (HX - .035), y1, z), .014, .075, trim, 0, 1, up=(g * .75, 0, 1))
                if y1 - y0 > 1:
                    B.box((g * (HX - .04), (y0 + y1) / 2 - .035, z0), (g * (HX + .03), (y0 + y1) / 2 + .035, z1), trim, .004, 1)
            piece(at, HY, 1.42, 1.94)
    # gable ends
    back = [(-HX, SILL), (HX, SILL), (HX, EAVE), (0, ridge(0)), (-HX, EAVE)]
    B.ext(back, "y", HY - T, HY, wall, 0)
    if low:
        B.ext(back, "y", -HY, -HY + T, wall, 0)
        B.box((-DW, -HY - .012, .03), (DW, -HY, DH), black, 0)
    else:
        for g in (1, -1):
            B.ext([(g * DW, SILL), (g * HX, SILL), (g * HX, EAVE), (g * DW, ridge(DW))], "y", -HY, -HY + T, wall, 0)
        B.ext([(-DW, DH), (DW, DH), (DW, ridge(DW)), (0, ridge(0)), (-DW, ridge(DW))], "y", -HY, -HY + T, wall, 0)
        # upright cover boards
        step = .165
        for g in (1, -1):
            k = -HY + .16
            while k < HY - .10:
                cuts = [(z0 - .07, z1 + .07) for y0, y1, z0, z1 in HOLES if y0 - .09 < k < y1 + .09]
                for z0, z1 in ([(SILL + .02, cuts[0][0]), (cuts[0][1], EAVE)] if cuts else [(SILL + .02, EAVE)]):
                    B.box((g * HX, k - .024, z0), (g * (HX + .020), k + .024, z1), wall, 0)
                k += step
        for y, s in ((-HY, -1), (HY, 1)):
            for k in range(-10, 11):
                x = k * step
                z0 = SILL + .02 if s > 0 or abs(x) > DW + .11 else DH + .10
                B.box((x - .024, y, z0), (x + .024, y + s * .020, ridge(abs(x) + .024) - .01), wall, 0)
        for gx in (1, -1):                               # corners
            for gy in (1, -1):
                B.box((gx * (HX - .09), gy * HY, SILL), (gx * (HX + .035), gy * (HY + .035), EAVE), trim, .005, 1)
                B.box((gx * HX, gy * (HY - .09), SILL), (gx * (HX + .035), gy * (HY + .034), EAVE), trim, .005, 1)
        # door case
        for g in (1, -1):
            B.box((g * DW, -HY - .035, .03), (g * (DW + .10), -HY + T, DH + .10), trim, .005, 1)
        B.box((-DW - .10, -HY - .036, DH), (DW + .10, -HY + T, DH + .10), trim, .005, 1)
        # notice board, a sticker, a lamp
        B.box((.80, -HY - .050, 1.22), (1.28, -HY - .015, 1.86), steel, .006, 1)
        B.box((.825, -HY - .053, 1.245), (1.255, -HY - .045, 1.835), black, 0)
        for x, z, w, h in ((.86, 1.52, .17, .24), (1.06, 1.56, .15, .21), (.90, 1.28, .21, .15)):
            B.box((x, -HY - .056, z), (x + w, -HY - .052, z + h), paper, 0)
        B.box((-1.36, -HY - .028, 1.60), (-.82, -HY - .018, 1.78), paper, .003, 1)
        B.text("JÄTTEET", .105, frame((-1.09, -HY - .028, 1.69), (1, 0, 0), UP), black, .0015, .0006)
        B.box((-.10, -HY - .13, 2.36), (.10, -HY - .015, 2.47), black, .012, 2)
        B.box((-.085, -HY - .12, 2.345), (.085, -HY - .03, 2.365), glow, .004, 1)
    # roof: boards under, tiles over
    out = HX + OVER
    z_out = EAVE - OVER * SLOPE
    y0, y1 = -HY - ENDS, HY + ENDS
    for g in (1, -1):
        B.ext([(0, ridge(0) + .01), (g * out, z_out + .01), (g * out, z_out + .07), (0, ridge(0) + .07)], "y", y0 + .02, y1 - .02,
              tiles[0] if low else inside, 0)
        for y in (y0, y1 - .03):                         # barge boards
            B.ext([(0, ridge(0) - .09), (g * out, z_out - .09), (g * out, z_out + .11), (0, ridge(0) + .11)], "y", y, y + .03, trim, 0)
        B.box((g * out, y0, z_out - .08), (g * (out + .025), y1, z_out + .06), trim, 0)
    if not low:
        rnd = random.Random(7)
        run = math.hypot(out, ridge(0) - z_out)
        rows, wave, per = 7, .30, 4
        cols = round((y1 - y0 - .06) / wave)
        for g in (1, -1):
            down = V((g * out, 0, z_out - ridge(0))) / run
            up = V((g * (ridge(0) - z_out), 0, out)) / run
            sheets = [bmesh.new(), bmesh.new()]
            for r in range(rows):
                a, b = r * (run + .04) / rows, (r + 1) * (run + .04) / rows
                for c in range(cols):
                    bm = sheets[rnd.random() < .06 + .30 * (r / rows) * (math.sin(c * .7 + g) > -.1)]
                    top, low_, lip = [], [], []
                    for s in range(per + 1):
                        y = y0 + .03 + (c + s / per) * (y1 - y0 - .06) / cols
                        w = .022 * math.cos(2 * math.pi * s / per)
                        base = V((0, y, ridge(0) + .075))
                        top.append(bm.verts.new(base + down * a + up * (.022 + w)))
                        low_.append(bm.verts.new(base + down * b + up * (.050 + w)))
                        lip.append(bm.verts.new(base + down * b + up * (.018 + w)))
                    for s in range(per):
                        for p, q in ((top, low_), (low_, lip)):
                            f = [p[s], p[s + 1], q[s + 1], q[s]]
                            bm.faces.new(f if g < 0 else f[::-1])
            for bm, m in zip(sheets, tiles):
                B.take(bm, m)
        B.cyl((0, y0 + .02, ridge(0) + .10), (0, y1 - .02, ridge(0) + .10), .085, tiles[0], 10)
    B.done(35)
    if low:
        return
    D = Part("shed_door")
    y, z0, z1 = -HY + .03, .05, DH - .015
    w = DW - .012
    for g in (1, -1):
        D.box((g * w, y - .02, z0), (g * (w - .055), y + .02, z1), steel, .004, 1)
    for z in (z0, 1.02, z1 - .055):
        D.box((-w, y - .02, z), (w, y + .02, z + .055), steel, .004, 1)
    for k in range(1, 22):                               # mesh
        x = -w + k * 2 * w / 22
        D.box((x - .0025, y - .003, z0), (x + .0025, y + .003, z1), steel, 0)
    for k in range(1, 41):
        z = z0 + k * (z1 - z0) / 41
        D.box((-w, y - .003, z - .0025), (w, y + .003, z + .0025), steel, 0)
    D.box((w - .15, y - .035, .98), (w - .01, y + .035, 1.20), steel, .006, 1)
    D.cyl((w - .08, y - .035, 1.14), (w - .08, y - .045, 1.14), .016, black, 12)
    D.tube([(w - .08, y - .03, 1.06), (w - .08, y - .085, 1.06), (w - .19, y - .085, 1.06)], .009, black, 8, 3)
    for z in (.35, 1.75):
        D.cyl((-DW + .004, y - .028, z - .05), (-DW + .004, y - .028, z + .05), .012, steel, 10)
    D.done(35)


build()
build(True)
view = bpy.context.evaluated_depsgraph_get()
for o in bpy.data.objects:
    if o.type == "MESH":
        e = o.evaluated_get(view).data
        e.calc_loop_triangles()
        P = [o.matrix_world @ v.co for v in e.vertices]
        print("SHED", o.name, len(e.loop_triangles), [round(f(p[i] for p in P), 2) for i in range(3) for f in (min, max)])
bpy.ops.wm.save_as_mainfile(filepath=HERE + "/shed.blend")
for name, parts in (("shed", ("shed", "shed_door")), ("shed_low", ("shed_low",))):
    for o in bpy.data.objects:
        o.select_set(o.name in parts)
    bpy.ops.export_scene.gltf(filepath=HERE + "/glb/" + name + ".glb", export_format="GLB", use_selection=True, export_apply=True, export_yup=True)
