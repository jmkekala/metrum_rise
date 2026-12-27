"""A drive's metal fence, meadow and forest floor. ground_sounds.py SOUNDS_FOLDER"""
import sys
from pathlib import Path

import numpy as np

from drive_sounds import SR, circle, freqs, high, low, noise, slow, write

def _band(rng, n, bottom, top, order=3):
    f = freqs(n)
    return circle(noise(rng, n), high(f, bottom, order) * low(f, top, order)) * (SR / (2 * (top - bottom))) ** .5

def _mesh(v):
    rng = np.random.default_rng(8640 + v)
    n = int(.68 * SR)
    t = np.arange(n) / SR
    f = freqs(n)
    scale = rng.uniform(.91, 1.09)
    # Coincident pairs of loose metal discs with unequal partials.
    ring = np.zeros(n)
    for base in rng.uniform(1550, 4950, 46) * scale:
        for ratio in (1, rng.uniform(1.32, 1.68), rng.uniform(1.8, 2.25)):
            centre = base * ratio
            if centre > 9800:
                continue
            life = rng.uniform(.105, .205) * (3500 / centre) ** .42
            for hz in (centre, centre + rng.uniform(27, 128)):
                ring += np.cos(2 * np.pi * hz * t + rng.uniform(0, 2*np.pi)) * np.exp(-t / life)
    body = _band(rng, n, 58, 174 * scale, 4)
    x = (.86 * body * np.exp(-t / .061)
         + .095 * ring * (1 - np.exp(-t / .005))
         + .14 * _band(rng, n, 2900, 10300) * np.exp(-t / .055))
    x *= np.minimum(1, (n - 1 - np.arange(n)) / (.11 * SR))
    return x * (1 - np.exp(-t / .0011)) * np.minimum(1, (n - 1 - np.arange(n)) / (.045 * SR))

def _brush(rng, n, dark=False):
    drift = .17 * np.tanh(slow(rng, n, .85))
    soft = _band(rng, n, 1050 if dark else 1850, 3450 if dark else 4850)
    air = _band(rng, n, 2900 if dark else 4100, 5200 if dark else 7150)
    return soft * (1 + drift + .11 * np.tanh(slow(rng, n, 1.65))) + air * (
        .54 + .6 * drift + .09 * np.tanh(slow(rng, n, 2.35)))

def _ground(forest):
    rng = np.random.default_rng(739 if forest else 293)
    n = 5 * SR
    brush = _brush(rng, n, forest)
    roll = _band(rng, n, 48, 158, 4) * (1 + .15 * np.tanh(slow(rng, n, 1.2)))
    if not forest:
        # Overlapping broad swishes shift the noise colour as grass passes.
        sweep = .69 + .16 * np.tanh(slow(rng, n, .85))
        fringe = .43 + .095 * np.tanh(slow(rng, n, 1.45))
        leaves = _band(rng, n, 1350, 3350, 4)
        return (.43 * roll + sweep * leaves + fringe * brush
                + .31 * _band(rng, n, 460, 1620) * (1.3 - fringe))
    pressure = .52 + .13 * np.tanh(slow(rng, n, 2.1))
    for centre in rng.integers(n, size=23):
        radius = int(SR * rng.uniform(.065, .19))
        offsets = np.arange(-radius, radius + 1)
        pressure[(centre + offsets) % n] += rng.uniform(.18, .46) * np.hanning(2 * radius + 1)
    return roll * (.62 + .42 * pressure) + _band(rng, n, 105, 315, 5) * pressure + .32 * brush

def main(out):
    fence = {"volume_db": -5.0, "pitch_semitones": 0.8, "max_voices": 1, "cooldown_ms": 350}
    for v in range(1, 6):
        write(out, "world/drive/fence", _mesh(v), fence, peak=.7, name=f"fence_{v}")
    for surface in ("grass", "forest"):
        write(out, "world/drive/" + surface, _ground(surface == "forest"),
              {"loop": "true", "volume_db": -7.0}, rms=.2)

if __name__ == "__main__":
    main(Path(sys.argv[1]))
