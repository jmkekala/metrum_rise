# SPDX-License-Identifier: GPL-2.0-only

"""Rebuild neulamaki_yrityshalli inside Blender, after running facade_atlas.py.

    blender --background source.blend --python-exit-code 1 --python build.py

The geometry is the family kit (hall_kit.py) applied to this hall's Layout in
facade_atlas.py.
"""

from pathlib import Path
import sys

import bpy

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "neulamaki_halli"), str(HERE.parents[2] / "scripts")]
import asset_build  # noqa: E402
import facade_atlas as L  # noqa: E402
import hall_kit  # noqa: E402

BLENDER_MIN = asset_build.BLENDER_MIN
asset_build.check_toolchain()
NAME = L.NAME
A, build_all = hall_kit.make(L, HERE)

if __name__ == "__main__":
    bpy.context.preferences.filepaths.save_version = 0
    A.main(build_all)
