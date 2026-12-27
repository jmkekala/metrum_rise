# SPDX-License-Identifier: GPL-3.0-or-later
"""Scooter and rotor contacts. Pass the world/drive bank directory as the argument."""
import sys
from pathlib import Path

import numpy as np

from drive_sounds import SR, bed, circle, freqs, high, low, noise, peak_at, slow, write


def band(rng, n, bottom, top):
    f = freqs(n)
    x = circle(noise(rng, n), high(f, bottom) * low(f, top, 3))
    return x / x.std()


def hub(regen):
    # Reference wheel speed 8 turns/s. Winding hum, case vibration and bearing noise.
    rng = np.random.default_rng(42 + regen)
    n = (11 if regen else 13) * SR
    wheel = 2 * np.pi * 8 * np.arange(n) / SR
    phase = 18 * wheel + .13 * np.sin(wheel) + .36 * slow(rng, n, 7)
    body = np.sin(phase) + .19 * np.sin(phase * 2 + .4)
    if regen:
        body = .46 * body + .72 * np.sin(phase * 2) + .10 * np.sin(phase * 3)
    return body * (1 + .035 * slow(rng, n, 4)) + .26 * band(rng, n, 96, 330)


def bell():
    t = np.arange(int(1.45 * SR)) / SR
    y = np.zeros_like(t)
    for at, force in [(0, 1), (.166, .81)]:
        u = np.maximum(0, t - at)
        for hz, level, ring in [(1120, 1, .24), (1125, .37, .21), (1851, .24, .12),
                                (2635, .135, .068), (3570, .05, .035)]:
            y += force * level * np.sin(2 * np.pi * hz * u) * np.exp(-u / ring) * (1 - np.exp(-u / .002))
    return y * np.minimum(1, (1.45 - t) / .04)


def main(out):
    for name, x, db in [
        ("hub", hub(False), -20), ("regen", hub(True), -24)
    ]:
        write(out, name, x, {"loop": "true", "volume_db": db}, rms=.18)
    write(out, "bell", bell(), {"volume_db": -16, "max_voices": 2}, peak=.55)
    rng = np.random.default_rng(741)
    for i in range(1, 4):
        t = np.arange(int(.24 * SR)) / SR
        tyre = band(rng, len(t), 250, 1220) * np.sin(np.pi * t / .24)**1.4
        knock = (.38 * band(rng, len(t), 130, 690) + np.sin(2 * np.pi * 145 * t))
        knock *= (1 - np.exp(-t / .001)) * np.exp(-t / .032)
        for name, x, db in [("small_scrub", tyre, -12), ("small_kerb", knock, -12)]:
            write(out, name, x, {"volume_db": db, "cooldown_ms": 120, "max_voices": 2},
                  peak=.48, name=f"{name}_{i}")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
