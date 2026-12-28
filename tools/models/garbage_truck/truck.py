# SPDX-License-Identifier: GPL-3.0-or-later
"""A rear-loading garbage truck: the box truck's cab, driver, wheels and frame with a
compactor body, a hopper with its packer, and a bin lift. Metres; nose at -Y, left at +X.

    Blender -b --factory-startup -P truck.py
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.dont_write_bytecode = True

PARTS = ("cab", "inside", "chassis", "refuse", "loader", "tail", "wheels", "finish")

for part in PARTS:
    path = os.path.join(HERE, part + ".py")
    with open(path) as source:
        exec(compile(source.read(), path, "exec"))
