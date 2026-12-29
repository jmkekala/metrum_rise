# SPDX-License-Identifier: GPL-3.0-or-later
"""Stills of the shed with bins: Blender -b shed.blend -P show.py -- VIEW..."""
import math, os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE); sys.dont_write_bytecode = True
import bpy
from meshkit import *
from mathutils import Matrix
with bpy.data.libraries.load(HERE + "/../bins/bins.blend") as (src, dst):
    dst.objects = [n for n in src.objects if "low" not in n]
got = {o.name: o for o in dst.objects}
def stand(n, x, y, a):
    for p in ("body", "lid"):
        o = got[n+"_"+p].copy(); bpy.context.scene.collection.objects.link(o)
        o.matrix_world = Matrix.Translation((x, y, .03)) @ Matrix.Rotation(math.radians(a), 4, "Z")
for y in (-1.45, .1, 1.65): stand("bin_660_green", 1.27, y, -90)
for y, c in ((-.9, "brown"), (0, "brown"), (.9, "grey")): stand("bin_240_"+c, -1.28, y, 90)
g = Mesh("ground"); g.face([(-60, -60, 0), (60, -60, 0), (60, 60, 0), (-60, 60, 0)], mat("asphalt", (92, 93, 95), .9)); g.build()
low = bpy.data.objects["shed_low"]; low.location = (8, 3, 0)
setup(1100, 700, 32, sun=(math.radians(50), 0, math.radians(-30)))
V_ = dict(front=((-4.6, -8.2, 2.0), (0, -.3, 1.4), 36, 0), side=((8.0, -6.5, 2.3), (.4, 0, 1.3), 38, 0), open=((-2.2, -7.4, 1.75), (.15, -.5, 1.25), 40, 105), far=((-6, -13, 7), (3, 1, 1), 40, 0))
for v in sys.argv[sys.argv.index("--")+1:]:
    a, b, lens, turn = V_[v]
    h = Matrix.Translation((-.56, -2.57, 0))
    bpy.data.objects["shed_door"].matrix_world = h @ Matrix.Rotation(math.radians(-turn), 4, "Z") @ h.inverted()
    shot(HERE+"/look/"+v+".jpg", a, b, lens)
