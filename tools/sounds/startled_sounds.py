#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Synthesizes what people call out when the player nearly runs into them, with the officer's voice (police_sounds.py).

    python3 tools/sounds/startled_sounds.py godot/assets/sounds/world

Needs numpy and scipy. No recording is read.
"""
import sys
from pathlib import Path
from police_sounds import render

MAN={
 'oho_1':'112/o95/h60 128/o170',
 'hei_1':'118/h80/e130 104/i140',
 'hups_1':'122/h70/u95/p80/s120',
 'varo_1':'114/v60/a120/r70 100/o170',
}
WOMAN={
 'oho_1':'205/o90/h60 232/o160',
 'hei_1':'222/h80/e125 192/i135',
 'hups_1':'226/h70/u90/p80/s115',
 'iik_1':'238/i70/h40 214/o140',
}
for who,lines,higher in (('man',MAN,1.03),('woman',WOMAN,1.17)):
    out=Path(sys.argv[1])/('startled_'+who)
    out.mkdir(exist_ok=True)
    render(lines,out,higher)
    (out/'event.cfg').write_text('[event]\nvolume_db=-11.0\nmax_voices=2\n')
