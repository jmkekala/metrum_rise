# SPDX-License-Identifier: GPL-3.0-or-later

"""Synthesize gutter water and render eight-second listening copies from the shipped PCM."""

import wave
from pathlib import Path

import numpy as np

from drive_sounds import SR, circle, freqs, high, low, noise, peak_at, slow, write

ROOT = Path(__file__).resolve().parents[2]
SOUNDS = ROOT / "godot/assets/sounds"
LISTEN = ROOT / "rust/target/listen"


def bubbles(rng, n, starts, pitch):
    # Air pockets contract as they rise. Wrap tails across the loop seam.
    out = np.zeros(n)
    for start in starts:
        hz = pitch * rng.lognormal(0, .48)
        decay = rng.uniform(4, 12) / hz
        t = np.arange(int(5 * decay * SR)) / SR
        env = np.exp(-t / decay) * (1 - np.exp(-t * hz * 2))
        out[(start + np.arange(len(t))) % n] += env * rng.uniform(.1, 1) * np.sin(
            2 * np.pi * hz * t * (1 + .033 * t / decay))
    return out


def drain(rng):
    n = 24 * SR
    f = freqs(n)
    flow = np.exp(.22 * slow(rng, n, 1.4))
    hiss = circle(noise(rng, n), high(f, 290) * low(f, 2650))
    water = hiss * flow + .42 * bubbles(rng, n, rng.integers(n, size=1650), 1020)
    # Clusters of larger bubbles in the throat, with a damped return from below.
    for start in rng.integers(n, size=62):
        times = start + np.cumsum(rng.integers(800, 3600, size=rng.integers(3, 10)))
        water += .57 * bubbles(rng, n, times, rng.uniform(175, 450))
    pipe = peak_at(f, 246, 2.7, 2.0) * peak_at(f, 691, 3.2, 1.45)
    return circle(water + .29 * np.roll(water, 381), pipe * high(f, 100))


def splash(rng, small):
    n = int(SR * (1.05 if small else 1.5))
    t = np.arange(n) / SR
    f = freqs(n)
    body = circle(noise(rng, n), high(f, 155 if small else 75) * low(f, 840))
    spray = circle(noise(rng, n), high(f, 690) * low(f, 5100))
    drops = bubbles(rng, n, rng.integers(0, int(n * .52), size=135), 1800)
    out = np.zeros(n)
    for delay, gain in [(0, 1), (.095 if small else .215, .64)]:
        age = np.maximum(0, t - delay) / rng.uniform(.86, 1.13) * (1.5 if small else 1)
        fan = (1 - np.exp(-age * 53)) * np.exp(-age * 6.3)
        out += gain * fan * (body * np.exp(-age * 6) * 2.6
                             + spray * (.75 + .13 * slow(rng, n, 36)) + drops * 1.35)
    return out * np.minimum(1, (t[-1] - t) * 20)


def preview(folder):
    samples = np.zeros(8 * SR, dtype="<i2")
    files = sorted(folder.glob("*.wav"))
    for i, path in enumerate(files):
        with wave.open(str(path), "rb") as wav:
            data = np.frombuffer(wav.readframes(8 * SR), dtype="<i2")
        start = i * 5 * SR // 2
        samples[start:start + len(data)] = data
    with wave.open(str(LISTEN / (folder.name + ".wav")), "wb") as wav:
        wav.setparams((1, 2, SR, 0, "NONE", "not compressed"))
        wav.writeframes(samples.tobytes())


def main():
    LISTEN.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(7634)
    for event in ("puddle_car", "puddle_scooter"):
        small = event == "puddle_scooter"
        settings = dict(volume_db=-10 if small else -7, pitch_semitones=.65, max_voices=2)
        for i in range(3):
            write(SOUNDS / "world/drive", event, splash(rng, small), settings,
                  peak=.76, name=f"{event}_{i + 1}")
        preview(SOUNDS / "world/drive" / event)
    write(SOUNDS / "weather/rain", "storm_drain", drain(rng),
          dict(bus='"Ambience"', volume_db=-15, loop="true"), rms=.095)
    preview(SOUNDS / "weather/rain/storm_drain")


if __name__ == "__main__":
    main()
