# SPDX-License-Identifier: GPL-3.0-or-later
"""Close-up of the rigid box truck the player drives.

Metres; nose at -Y, left at +X, origin on the ground at the plan centre.
Outline, wheels and lamps are those of the traffic's rigid_box_18t; the
design is our own. Every part has its own file and they share one namespace.

    Blender -b --factory-startup -P truck.py
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.dont_write_bytecode = True

PARTS = ("cab", "inside", "body", "chassis", "tail", "wheels", "finish")

for part in PARTS:
    path = os.path.join(HERE, part + ".py")
    with open(path) as source:
        exec(compile(source.read(), path, "exec"))
