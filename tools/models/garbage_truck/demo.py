# SPDX-License-Identifier: GPL-3.0-or-later
# Bins behind the truck, one on the lift (run by look.py when a view's name starts with "tip" or "wait")
from mathutils import Matrix, Vector
LIFT = 132 if any(a.startswith("tip") for a in args) else 0
with bpy.data.libraries.load(HERE + "/../bins/bins.blend") as (src, dst):
    dst.objects = [n for n in src.objects if "low" not in n]
got = {o.name: o for o in dst.objects}
swing = lambda p, a: Matrix.Translation(p) @ Matrix.Rotation(math.radians(a), 4, "X") @ Matrix.Translation(-Vector(p))
LINES = {"bin_240": (0, .374, 1.0), "bin_660": (0, .385, 1.105)}


def stand(name, M, lid=0):
    for part in ("body", "lid"):
        o = got[name + "_" + part].copy()
        bpy.context.scene.collection.objects.link(o)
        o.matrix_world = M @ swing(LINES[name[:7]], -lid) if part == "lid" else M


turned = swing((0, 3.80, 1.38), LIFT)
bpy.data.objects["lifter"].matrix_world = turned
BIG = any(a.endswith("big") for a in args)
stand("bin_660_green" if BIG else "bin_240_green", turned @ Matrix.Translation((0, 4.358, 0) if BIG else (.45, 4.312, .077)), 35 if LIFT else 0)
stand("bin_240_brown", Matrix.Translation((1.75, 4.9, 0)) @ Matrix.Rotation(math.radians(200), 4, "Z"))
stand("bin_240_grey" if BIG else "bin_660_green", Matrix.Translation((-2.35, 5.2, 0)) @ Matrix.Rotation(math.radians(205), 4, "Z"))
