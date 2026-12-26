# SPDX-License-Identifier: GPL-3.0-or-later
"""The lot, shared by the build, the stills and asset.toml. 90 x 90 m, x east, y north, origin at the centre, street at y = -45."""
LANE_IN, LANE_OUT, GATE_Y = 5.1, -2.3, -40.4                       # lane centres, gate line
BRIDGE = (3.5, 6.7, -33.5, -17.5)                                  # weighbridge deck x0 x1 y0 y1
DOOR_X, DOOR_Y, DOOR_W, DOOR_H = -14.0, -7.0, 6.0, 5.5             # hall door: wall plane, centre, clear opening; faces +x
TIP = (-20.2, -7.0)                                                # the truck's plan centre while it tips, nose to +x
OFFICE_DOOR = (-22.0, -22.5)
BAYS = [("bay %d" % (i+1), -31.5+2.5*i, -26.5) for i in range(5)]  # nose to the office
MOUND = (-41.5, 41.5, 7.5, 42.5)
FX, FY = 43.2, 43.2                                                # fence line
SURF = [  # material, name, setback, polygon
    ("asphalt", "yard", False, [(-35.5, -40), (9, -40), (9, -31.5), (42, -31.5), (42, 6.5), (-14, 6.5), (-14, -17), (-19, -17), (-19, -24), (-35.5, -24)]),
    ("concrete", "container pad", False, [(9, -40), (42, -40), (42, -31.5), (9, -31.5)]),
    ("concrete", "office walk", False, [(-33, -24), (-19, -24), (-19, -22.4), (-33, -22.4)]),
    ("concrete", "hall floor", False, [(-32.8, -16.8), (-14, -16.8), (-14, 2.8), (-32.8, 2.8)]),
    ("concrete", "gas station slab", False, [(-41.8, -16), (-35.2, -16), (-35.2, -7), (-41.8, -7)]),
    ("asphalt", "drive", True, [(-5.1, -45), (7.9, -45), (7.9, -40), (-5.1, -40)]),
]
