# SPDX-License-Identifier: GPL-2.0-only

"""Layout and atlas of neulamaki_yrityshalli: the 50 x 20 m tenant row: one long hall split
into five 9 m units, each with its own goods door, door and window.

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

NAME = "neulamaki_yrityshalli"
D = Z0                                    # door sills sit on the asphalt

UNIT = 9.0


def unit_front(u):
    s = UNIT * u
    return [(s + 1.0, D, s + 5.5, 4.62, SDOOR),
            (s + 6.2, D, s + 7.3, 2.42, PDOOR_A if u % 2 == 0 else PDOOR_B),
            (s + 7.7, 1.8, s + 8.7, 2.8, SWIN),
            (s + 1.0, CLEAR_LO, s + 8.0, CLEAR_HI, RIBBON)]


REAR = [(UNIT * u + 1.5, CLEAR_LO, UNIT * u + 7.5, CLEAR_HI, RIBBON) for u in range(5)]

LAYOUT = Layout(
    name=NAME,
    lot=(-24.75, 24.75, -9.75, 9.75),
    front=-2.5,
    blocks=[
        Block("hall", "hall", (-22.5, 22.5, -2.5, 9.0), {
            0: sum((unit_front(u) for u in range(5)), []),
            1: [(2.0, 1.8, 3.0, 2.8, SWIN), (4.5, 1.8, 5.5, 2.8, SWIN),
                (9.0, D, 10.1, 2.42, PDOOR_B)],
            2: REAR,
            3: [(2.0, 1.8, 3.0, 2.8, SWIN), (8.5, 1.8, 9.5, 2.8, SWIN)]}),
    ],
    entrance=(-15.75, -2.5),
    driveway_x=-1.25,
    loading=(13.5, -4.55, 1, 0),
    stalls=[(-22.5 + UNIT * u + 6.2, 1) for u in range(4)],
    ladder=((22.5, 9.0), (-22.5, 9.0), "hall", 18.0,
            [("clerestory", s0, s1) for s0, _, s1, _, _ in REAR]),
    plant=[((-1.5, 1.5, 4.0, 6.2), "hall")],
    rooflights=[(-18.0 + UNIT * u, 2.5, "hall") for u in range(5)],
    vents=[(-13.5, 6.5, "hall"), (8.0, 6.5, "hall"), (13.5, 1.5, "hall")],
    skip=(19.6, 23.6, -9.4, -7.6),
    drums=[(23.2, 3.0), (23.8, 3.2), (23.5, 2.45)],
    pallets=[(23.0, 24.2, 5.0, 6.2, .98), (23.1, 24.3, 6.6, 7.8, .62)],
    weeds=[(-22.4, -21.6)] + [(-13.7 + UNIT * u, -12.6 + UNIT * u) for u in range(4)],
    patches=[(-10.0, -6.0, 3.0, 2.0), (12.0, -7.5, 4.0, 2.0)],
    oil=[-19.25, -1.25, 7.75],
    seed=1983,
)

if __name__ == "__main__":
    export(LAYOUT, HERE, sys.argv[1:] or VARIANTS)
