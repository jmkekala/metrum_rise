# SPDX-License-Identifier: GPL-3.0-or-later
"""Stills of the bins: Blender -b bins.blend -P show.py"""
import math, os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE); sys.dont_write_bytecode = True
import bpy
from meshkit import *
from mathutils import Matrix
P = {"bin_240_green": (-1.35, 0, -28, 0), "bin_240_brown": (-.55, .05, -12, 0), "bin_240_grey": (.25, .1, 150, 0), "bin_660_green": (1.55, .15, -24, 0), "bin_240_low": (-.6, 3, -28, 0), "bin_660_low": (.8, 3, -24, 0)}
H = {"bin_240": (.374, 1.0), "bin_660": (.385, 1.105)}
def place(open_=()):
    for n, (x, y, a, _) in P.items():
        M = Matrix.Translation((x, y, 0)) @ Matrix.Rotation(math.radians(a), 4, "Z")
        bpy.data.objects[n+"_body"].matrix_world = M
        h = V((0, *H[n[:7]])); t = Matrix.Translation(h) @ Matrix.Rotation(math.radians(-105 if n in open_ else 0), 4, "X") @ Matrix.Translation(-h)
        bpy.data.objects[n+"_lid"].matrix_world = M @ t
g = Mesh("ground"); g.face([(-60, -60, 0), (60, -60, 0), (60, 60, 0), (-60, 60, 0)], mat("asphalt", (92, 93, 95), .9)); g.build()
setup(1100, 700, 32, sun=(math.radians(48), 0, math.radians(35)))
place(); shot(HERE+"/look/set.jpg", (.6, -5.2, 1.9), (.25, 0, .5), 42)
place(("bin_240_green", "bin_660_green")); shot(HERE+"/look/open.jpg", (.6, -5.0, 2.7), (.25, .1, .65), 42)
place(); shot(HERE+"/look/far.jpg", (.2, -3.2, 2.0), (.1, 3, .5), 60)
shot(HERE+"/look/back.jpg", (1.9, 3.0, 1.3), (.9, .1, .55), 40)
