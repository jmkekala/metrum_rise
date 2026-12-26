# SPDX-License-Identifier: GPL-2.0-only

"""Layout and atlas of neulamaki_pienhalli: the 30 x 20 m small workshop: a hall with two
doors and a two-storey office at its right end.

The family's atlas and geometry live in ../neulamaki_halli (hall_atlas.py and
hall_kit.py); this file only describes this hall's plan.

    python3 facade_atlas.py [variant ...]
"""

from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "neulamaki_halli"))
from hall_atlas import *  # noqa: E402,F401,F403  (the family's regions and kit)
from hall_atlas import Block, Layout, export  # noqa: E402

NAME = "neulamaki_pienhalli"
D = Z0                                    # door sills sit on the asphalt

LAYOUT = Layout(
    name=NAME,
    lot=(-14.75, 14.75, -10.0, 10.0),
    front=-2.5,
    blocks=[
        Block("hall", "hall", (-9.5, 6.6, -2.5, 9.0), {
            0: [(1.5, D, 6.0, 4.62, SDOOR), (8.0, D, 12.5, 4.62, SDOOR),
                (13.6, D, 14.7, 2.42, PDOOR_A), (1.0, CLEAR_LO, 15.1, CLEAR_HI, RIBBON)],
            2: [(1.0, CLEAR_LO, 4.6, CLEAR_HI, RIBBON), (7.4, CLEAR_LO, 15.1, CLEAR_HI, RIBBON)],
            3: [(2.0, CLEAR_LO, 9.0, CLEAR_HI, RIBBON), (9.6, D, 10.7, 2.42, PDOOR_B)]}),
        Block("office", "office", (6.2, 14.2, -3.5, 9.0), {
            0: [(.6, .9, 3.0, 2.3, RIBBON), (3.3, D, 5.2, 3.02, OENTRY),
                (5.6, .9, 7.4, 2.3, RIBBON), (.6, 4.1, 7.4, 5.5, RIBBON)],
            1: [(2.0, .9, 10.5, 2.3, RIBBON), (2.0, 4.1, 10.5, 5.5, RIBBON)],
            2: [(.8, 4.1, 7.2, 5.5, RIBBON), (1.9, D, 3.0, 2.42, PDOOR_B),
                (4.0, .9, 7.2, 2.3, RIBBON)]}),
    ],
    entrance=(10.45, -3.5),
    driveway_x=-3.0,
    loading=(-3.25, -4.55, 1, 0),
    stalls=[(6.4, 3)],
    ladder=((6.6, 9.0), (-9.5, 9.0), "hall", 6.0,
            [("clerestory", 1.0, 4.6), ("clerestory", 7.4, 15.1)]),
    canopies=[(9.1, 11.8, -4.85, -3.4)],
    plant=[((9.0, 11.6, 4.0, 6.2), "office")],
    rooflights=[(-6.0, 1.5, "hall"), (.5, 4.5, "hall")],
    vents=[(-3.0, 6.5, "hall"), (3.5, 1.0, "hall")],
    skip=(-13.6, -11.8, 2.0, 6.0),
    drums=[(-12.5, -.9), (-11.9, -.75), (-12.2, -1.45)],
    pallets=[(-14.3, -13.1, 7.2, 8.4, .98)],
    weeds=[(-9.4, -8.4), (-3.1, -1.9), (3.4, 3.9)],
    patches=[(-1.0, -6.0, 3.0, 2.0), (9.5, -7.0, 2.0, 1.5)],
    oil=[-5.75, .75],
    seed=1979,
    parking_in=.05,
)

if __name__ == "__main__":
    export(LAYOUT, HERE, sys.argv[1:] or VARIANTS)
