# SPDX-License-Identifier: GPL-2.0-only

"""Layout and atlas of neulamaki_halli: the 50 x 30 m workshop with a
two-storey office end, the hall and a low corrugated side wing.

The family's atlas and geometry live in hall_atlas.py and hall_kit.py; this
file only describes this hall's plan.

    python3 facade_atlas.py [variant ...]
"""

from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "neulamaki_halli"))
from hall_atlas import *  # noqa: E402,F401,F403  (the family's regions and kit)
from hall_atlas import Block, Layout, export  # noqa: E402

NAME = "neulamaki_halli"
D = Z0                                    # door sills sit on the asphalt

LAYOUT = Layout(
    name=NAME,
    lot=(-24.75, 24.75, -14.75, 14.75),
    front=-5.0,
    blocks=[
        Block("office", "office", (-23.0, -14.6, -6.0, 12.6), {
            0: [(.6, .9, 3.1, 2.3, RIBBON), (3.5, D, 5.4, 3.02, OENTRY),
                (5.9, .9, 7.8, 2.3, RIBBON), (.6, 4.1, 7.8, 5.5, RIBBON)],
            2: [(.8, 4.1, 7.6, 5.5, RIBBON), (5.0, D, 6.1, 2.42, PDOOR_B),
                (.8, .9, 3.6, 2.3, RIBBON)],
            3: [(2.0, .9, 16.6, 2.3, RIBBON), (2.0, 4.1, 16.6, 5.5, RIBBON)]}),
        Block("hall", "hall", (-15.0, 15.0, -5.0, 12.0), {
            0: [(1.0, D, 2.1, 2.42, PDOOR_A), (6.0, D, 10.5, 4.62, SDOOR),
                (12.0, D, 16.5, 4.62, SDOOR), (19.0, D, 23.2, 4.52, DOCK),
                (25.0, D, 26.1, 2.42, PDOOR_B), (1.0, CLEAR_LO, 29.0, CLEAR_HI, RIBBON)],
            2: [(1.0, CLEAR_LO, 6.6, CLEAR_HI, RIBBON), (9.4, CLEAR_LO, 17.2, CLEAR_HI, RIBBON),
                (18.0, D, 22.5, 4.62, SDOOR), (23.3, CLEAR_LO, 29.0, CLEAR_HI, RIBBON)]}),
        Block("wing", "wing", (14.6, 23.0, -2.0, 11.6), {
            0: [(1.4, D, 2.5, 2.42, PDOOR_A), (3.8, 1.8, 4.8, 2.8, SWIN),
                (6.2, 1.8, 7.2, 2.8, SWIN)],
            1: [(1.5 + 2.6 * k, 1.8, 2.5 + 2.6 * k, 2.8, SWIN) for k in range(4)]
            + [(12.0, D, 13.1, 2.42, PDOOR_B)]}),
    ],
    entrance=(-18.55, -6.0),
    driveway_x=-2.0,
    loading=(6.1, -13.3, 0, 1),
    stalls=[(-23.0, 5)],
    ladder=((15, 12), (-15, 12), "hall", 8.0,
            [("clerestory", 1.0, 6.6), ("clerestory", 9.4, 17.2), ("rear door", 18.0, 22.5)]),
    canopies=[(-19.9, -17.2, -7.35, -5.9)],
    plant=[((-21.2, -18.4, 3.8, 6.0), "office"), ((1.6, 4.6, 5.0, 7.2), "hall")],
    rooflights=[(-10.0, 2.0, "hall"), (-4.0, 2.0, "hall"), (8.0, 8.5, "hall"), (12.0, .5, "hall")],
    vents=[(-7.0, 8.0, "hall"), (9.0, 3.0, "hall"), (11.5, 3.0, "hall")],
    skip=(19.3, 23.3, -13.4, -11.6),
    trailer=(17.4, -9.2),
    drums=[(12.6, -5.75), (13.25, -5.62), (12.9, -6.32)],
    pallets=[(20.4, 21.6, -3.2, -2.4, .98), (21.8, 23.0, -3.4, -2.6, .62)],
    weeds=[(-14.6, -13.9), (-12.6, -9.2), (1.8, 3.8), (8.4, 9.8), (11.4, 14.8)],
    patches=[(-6.5, -7.5, 3.0, 2.0), (6.1, -8.0, 3.4, 3.0), (17.0, -12.0, 4.0, 2.0)],
    oil=[-6.75, -0.75, 6.1],
)

if __name__ == "__main__":
    export(LAYOUT, HERE, sys.argv[1:] or VARIANTS)
