#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Synthesizes the helicopter's sound (docs/sound.md "The helicopter").

    python3 tools/sounds/helicopter_sounds.py godot/assets/sounds/world/drive

Needs numpy. Everything is computed here, no recordings, with the tools of drive_sounds.py beside it.
The loop holds the rotor at full speed; the game bends its pitch with the rotor's.
"""
import sys
from pathlib import Path

import numpy as np

from drive_sounds import SR, circle, freqs, high, low, noise, peak_at, write

TURNS_S = 6.5                   # helicopter_body.gd's ROTOR_RAD_S
BLADES = 4
SECONDS = 8.0                   # 52 turns: a whole number, so the loop has no seam


def passes(width, uneven, seed):
    """One soft pulse a blade, each blade a little unlike the others: 1 at its peak."""
    n = int(SR * SECONDS)
    turn = np.arange(n) / SR * TURNS_S * BLADES
    rng = np.random.default_rng(seed)
    size = 1 + uneven * rng.standard_normal(BLADES)
    late = 0.25 * uneven * rng.standard_normal(BLADES)
    out = np.zeros(n)
    which = np.floor(turn).astype(int) % BLADES
    for blade in range(BLADES):
        for shift in (-1, 0, 1):    # The pulse reaches into its neighbours' time.
            at = (turn % 1) - 0.5 - late[blade] + shift
            out += size[blade] * np.exp(-(at / width) ** 2) * ((which + shift) % BLADES == blade)
    return out


def even(x, n):
    """`x` as loud in every pulse as in any other: a grain that stands out would tick once a loop."""
    pulse = np.minimum((np.arange(n) / SR * TURNS_S * BLADES).astype(int), int(SECONDS * TURNS_S * BLADES) - 1)
    loud = np.sqrt(np.bincount(pulse, x * x) / np.bincount(pulse))
    width = SR / (TURNS_S * BLADES)
    middles = (np.arange(len(loud)) + 0.5) * width
    return x / np.interp(np.arange(n), middles, loud, period=n)


def rotor(seed):
    """The even beat of the blades: a low thump and the air each one pushes."""
    n = int(SR * SECONDS)
    f = freqs(n)
    rng = np.random.default_rng(seed)
    beat = passes(0.12, 0.06, seed)
    thump = circle(beat, high(f, 70, 3) * low(f, 190, 2) * peak_at(f, 104, 1.2, 2.2))
    air = np.tanh(even(circle(noise(rng, n), high(f, 90) * low(f, 420, 3)), n) * 0.8)
    air *= 0.30 + 0.8 * passes(0.24, 0.03, seed + 1)
    return circle(thump / thump.std() + 0.6 * air / air.std(), low(f, 900, 3))


if __name__ == "__main__":
    write(Path(sys.argv[1]), "heli_rotor", rotor(21), {"loop": "true", "volume_db": -10.0}, rms=0.2)
