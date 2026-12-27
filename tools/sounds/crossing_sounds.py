#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Synthesizes what an axle hits on the road.

    python3 tools/sounds/crossing_sounds.py godot/assets/sounds/world/drive

Needs numpy. Everything is computed here, no recordings, with the tools of drive_sounds.py beside it.
Each sound is one axle's; the game plays it again as the rear one follows.
"""
import sys
from pathlib import Path

import numpy as np

from drive_sounds import SR, circle, freqs, high, low, noise, write

CAVITY_HZ = 226.0       # The air ringing in a car's tyre, 200-250 Hz.


def _rush(rng, n, bottom, top):
    f = freqs(n)
    x = circle(noise(rng, n), high(f, bottom, 2) * low(f, top, 2))
    return x / x.std()


def kerb(v, firm):
    """The body's low boom, the tyre's air and the tread's soft slap; `firm` adds the suspension's knock."""
    rng = np.random.default_rng(4100 + v)
    n = int(0.42 * SR)
    t = np.arange(n) / SR
    size = rng.uniform(0.95, 1.06)
    fall = 47 + 34 * np.exp(-t / 0.028)
    x = np.sin(2 * np.pi * np.cumsum(fall * size) / SR) * np.exp(-t / 0.075)
    for k, level in ((1.0, 0.20), (1.035, 0.13)):       # The loaded tyre's cavity rings at two near pitches.
        x += level * np.sin(2 * np.pi * CAVITY_HZ * k * size * t) * np.exp(-t / 0.055)
    x += 0.30 * _rush(rng, n, 90, 420) * np.exp(-t / 0.030)
    x += (0.13 if firm else 0.05) * _rush(rng, n, 400, 1500) * np.exp(-t / 0.014)
    if firm:
        late = np.clip(t - 0.018, 0, None)
        x += 0.32 * np.sin(2 * np.pi * 128 * size * late) * np.exp(-late / 0.032) * (t > 0.018)
    return _edges(x, t, 0.004 if firm else 0.007)


def paint(v):
    """A tyre over a painted line, a few millimetres high."""
    rng = np.random.default_rng(4200 + v)
    n = int(0.14 * SR)
    t = np.arange(n) / SR
    size = rng.uniform(0.94, 1.07)
    x = 0.55 * np.sin(2 * np.pi * 92 * size * t) * np.exp(-t / 0.022)
    x += 0.25 * np.sin(2 * np.pi * CAVITY_HZ * size * t) * np.exp(-t / 0.026)
    x += 0.35 * _rush(rng, n, 160, 800) * np.exp(-t / 0.012)
    return _edges(x, t, 0.005)


def _edges(x, t, rise):
    return x * (1 - np.exp(-t / rise)) * np.clip((t[-1] - t) / 0.03, 0, 1)


def main(out):
    once = {"pitch_semitones": 0.7, "max_voices": 4}
    for v in range(1, 5):
        write(out, "kerb_soft", kerb(v, False), {**once, "volume_db": -6.0}, peak=0.75, name=f"kerb_soft_{v}")
        write(out, "kerb_firm", kerb(v, True), {**once, "volume_db": -6.0}, peak=0.75, name=f"kerb_firm_{v}")
        write(out, "paint", paint(v), {**once, "volume_db": -19.0}, peak=0.6, name=f"paint_{v}")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
