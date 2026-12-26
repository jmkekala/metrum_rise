# SPDX-License-Identifier: GPL-2.0-only

"""Layout and atlas of neulamaki_siipihalli: the 40 x 30 m hall with a low side building:
no two-storey office; the corrugated wing on the left holds the office.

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

NAME = "neulamaki_siipihalli"
D = Z0                                    # door sills sit on the asphalt

LAYOUT = Layout(
    name=NAME,
    lot=(-19.75, 19.75, -14.75, 14.75),
    front=-5.0,
    blocks=[
        Block("wing", "wing", (-18.5, -7.6, -2.0, 11.6), {
            0: [(1.2, D, 2.3, 2.42, PDOOR_A), (3.6, 1.8, 4.6, 2.8, SWIN),
                (5.8, 1.8, 6.8, 2.8, SWIN), (8.0, 1.8, 9.0, 2.8, SWIN)],
            2: [(4.0, 1.8, 5.0, 2.8, SWIN), (7.0, 1.8, 8.0, 2.8, SWIN)],
            3: [(1.5 + 2.6 * k, 1.8, 2.5 + 2.6 * k, 2.8, SWIN) for k in range(4)]
            + [(11.5, D, 12.6, 2.42, PDOOR_B)]}),
        Block("hall", "hall", (-8.0, 19.0, -5.0, 12.0), {
            0: [(1.0, D, 2.1, 2.42, PDOOR_A), (4.0, D, 8.5, 4.62, SDOOR),
                (11.0, D, 15.2, 4.52, DOCK), (17.0, D, 18.1, 2.42, PDOOR_B),
                (20.0, D, 24.5, 4.62, SDOOR), (1.0, CLEAR_LO, 26.0, CLEAR_HI, RIBBON)],
            1: [(1.5, CLEAR_LO, 15.5, CLEAR_HI, RIBBON)],
            2: [(1.0, CLEAR_LO, 6.6, CLEAR_HI, RIBBON), (9.4, CLEAR_LO, 15.0, CLEAR_HI, RIBBON),
                (16.0, D, 20.5, 4.62, SDOOR), (21.3, CLEAR_LO, 26.0, CLEAR_HI, RIBBON)]}),
    ],
    entrance=(-16.75, -2.0),
    driveway_x=0.0,
    loading=(5.1, -13.3, 0, 1),
    stalls=[(-18.4, 4)],
    ladder=((19.0, 12.0), (-8.0, 12.0), "hall", 8.0,
            [("clerestory", 1.0, 6.6), ("clerestory", 9.4, 15.0)]),
    canopies=[(-17.95, -15.55, -3.35, -1.9)],
    plant=[((0.0, 3.0, 5.0, 7.2), "hall"), ((-15.0, -12.6, 5.0, 7.0), "wing")],
    rooflights=[(-4.0, 2.0, "hall"), (2.0, 9.0, "hall"), (8.0, 2.0, "hall"), (14.0, 6.0, "hall")],
    vents=[(-2.0, 8.0, "hall"), (14.5, 2.0, "hall"), (16.0, 9.0, "hall")],
    skip=(14.5, 18.5, -13.4, -11.6),
    trailer=(16.9, -9.2),
    drums=[(-5.4, -5.8), (-4.85, -5.65), (-5.1, -6.35)],
    pallets=[(7.5, 8.7, -6.4, -5.6, .98)],
    weeds=[(-5.6, -4.4), (.9, 2.6), (10.4, 11.6)],
    patches=[(-2.0, -8.0, 3.0, 2.0), (5.1, -8.5, 3.4, 3.0), (11.0, -12.0, 4.0, 2.0)],
    oil=[-1.75, 5.1, 14.25],
    seed=1988,
)

if __name__ == "__main__":
    export(LAYOUT, HERE, sys.argv[1:] or VARIANTS)
