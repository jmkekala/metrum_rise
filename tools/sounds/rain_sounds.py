# SPDX-License-Identifier: GPL-3.0-or-later

"""Render stereo rain into the supplied sounds/weather/rain folder using NumPy."""
import sys
import wave
from pathlib import Path

import numpy as np

from drive_sounds import circle, high, low

RATE = 16000
# Seconds, impacts/s, impact centre, splash cutoff, decay in ms.
SURFACES = {
    "far": (37, 940, 560, 1450, 19),
    "ground": (41, 126, 1240, 3600, 7),
    "leaves": (43, 48, 810, 2850, 12),
    "roof": (47, 74, 340, 1520, 15),
}


def drop(rng, surface):
    _, _, centre, cutoff, decay = SURFACES[surface]
    size = rng.uniform(.72, 1.36)
    # Some hits land on the stiffer glass.
    if surface == "roof" and rng.random() < .36:
        centre *= 2.45
        cutoff *= 1.45
        decay *= .56
    t = np.arange(2048) / RATE
    hz = centre * rng.uniform(.76, 1.26) / size
    u = t * 1000 / (decay * size)
    # Short, inharmonic panel or leaf vibrations under the splash.
    body = np.zeros_like(t)
    for ratio, level in [(1, 1), (1.63, .67), (2.31, .42), (3.77, .23)]:
        phase = 2 * np.pi * hz * ratio * rng.uniform(.92, 1.08) * t
        body += level * np.sin(phase + rng.uniform(0, 6.28)) * np.exp(-u * ratio)
    f = np.fft.rfftfreq(len(t), 1 / RATE)
    spray = circle(rng.standard_normal(len(t)), high(f, hz * .55) * low(f, cutoff / size, 4))
    spray /= spray.std()
    strength = {"roof": 1.3, "leaves": .72, "ground": .47, "far": .24}[surface]
    x = (strength * body + spray * np.exp(-u)) * (1 - np.exp(-t * 4200))
    # Secondary splashes, clustered around the first hit.
    for _ in range(rng.integers(1, 5)):
        k = rng.integers(35, 510 if surface == "leaves" else 260)
        x[k:] += rng.uniform(.09, .42) * spray[:-k] * np.exp(-u[:-k] * 1.8) * (1 - np.exp(-t[:-k] * 3000))
    x *= np.minimum(1, (t[-1] - t) * 70)
    pan = rng.uniform(.12, 1.45)
    return x[:, None] * [np.cos(pan), np.sin(pan)] * size


def bed(rng, surface):
    seconds, density, _, cutoff, _ = SURFACES[surface]
    n = RATE * seconds
    pool = [drop(rng, surface) for _ in range(384)]
    tail = len(pool[0])
    x = np.zeros((n + tail, 2))
    for k in rng.integers(n, size=seconds * density):
        x[k:k + tail] += pool[rng.integers(len(pool))] * rng.uniform(.17, 1)**2
    x[:tail] += x[n:]
    x = x[:n]
    f = np.fft.rfftfreq(n, 1 / RATE)
    gain = high(f, 140) * low(f, cutoff * .81, 4)
    for channel in x.T:
        channel[:] = circle(channel, gain)
    return x * (.09 / x.std())


def save(folder, name, x, settings):
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "event.cfg").write_text('[event]\nbus="Ambience"\nvolume_db=-20.0\n' + settings)
    with wave.open(str(folder / (name + ".wav")), "wb") as w:
        w.setparams((2, 2, RATE, 0, "NONE", "not compressed"))
        w.writeframes((np.tanh(x) * 32767).round().astype("<i2").tobytes())


def render(out):
    rng = np.random.default_rng(62523)
    for surface in SURFACES:
        save(out / surface, surface, bed(rng, surface), "loop=true\n")
        if surface == "far":
            continue
        for i in range(12):
            x = drop(rng, surface)
            # Equal energy per isolated drop, independent of its length.
            x *= .055 / x.std()
            save(out / (surface + "_drop"), f"drop_{i:02}", x, "pitch_semitones=3.0\n")


if __name__ == "__main__":
    render(Path(sys.argv[1]))
