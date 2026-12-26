#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Synthesizes the driven street sweeper's brushes and its motor and fan (docs/sound.md "The driven
vehicle").

    python3 tools/sounds/sweeper_sounds.py godot/assets/sounds/world/drive

Needs numpy. Each function returns one loop whose end runs into its start: whole cycles, filtered on
a circle.
"""
import sys
from pathlib import Path

import numpy as np

from drive_sounds import SR, write

TURN_S = 0.6


def freqs(n):
    return np.fft.rfftfreq(n, 1 / SR)


def circle(x, gain):
    return np.fft.irfft(np.fft.rfft(x) * gain, len(x))


def low(f, cut, order=2):
    return 1 / np.sqrt(1 + (f / cut) ** (2 * order))


def high(f, cut, order=2):
    return 1 / np.sqrt(1 + (cut / np.maximum(f, 0.1)) ** (2 * order))


def bell(f, centre, q, gain):
    r = np.maximum(f, 1.0) / centre
    return 1 + (gain - 1) / (1 + (q * (r - 1 / r)) ** 2)


def noise(rng, n, lo, hi, order=2):
    x = circle(rng.standard_normal(n), high(freqs(n), lo, order) * low(freqs(n), hi, order))
    return x / x.std()


def brushes():
    """Overlapping sweeps with a fine, dry flick through each stroke."""
    turns = 30
    n = round(turns * TURN_S * SR)
    u = np.arange(n) / n
    rng = np.random.default_rng(4)
    x = np.zeros(n)
    for offset, colour in ((0, 1550), (0.46, 1350)):
        wander = np.tanh(noise(rng, n, 0.1, 0.48, 4))
        angle = 2 * np.pi * (turns * u + offset + 0.055 * wander)
        sweep = (0.5 + 0.5 * np.cos(angle)) ** 2
        touch = 1 + 0.16 * np.tanh(noise(rng, n, 0.3, 1.6, 3))
        # Keep the lower fibres sliding as the finer tips come and go.
        silk = noise(rng, n, 330, 850, 1)
        tips = noise(rng, n, 1050, colour, 3)
        x += (0.60 + 0.12 * sweep * touch) * silk
        x += (0.05 + 0.16 * sweep * touch) * tips
    f = freqs(n)
    return circle(x, high(f, 280, 2) * low(f, 1500, 3))


def fan():
    """A soft motor note cushioned by the air in the hose."""
    n = 12 * SR
    u = np.arange(n) / n
    rng = np.random.default_rng(9)
    phase = 2 * np.pi * 96 * 12 * u + 0.24 * noise(rng, n, 0.15, 0.65, 4)
    hum = np.sin(phase) + 0.33 * np.sin(2 * phase + 0.8) + 0.08 * np.sin(3 * phase)
    breath = 1 + 0.04 * noise(rng, n, 0.16, 0.8, 3)
    return 0.44 * hum * breath + 0.17 * noise(rng, n, 130, 380, 3)


if __name__ == "__main__":
    out = Path(sys.argv[1])
    for name, loop, level in (("sweeper_brush", brushes(), -23.0), ("sweeper_fan", fan(), -18.0)):
        write(out, name, loop, {"loop": "true", "volume_db": level}, rms=0.2)
