# SPDX-License-Identifier: GPL-3.0-or-later
"""The taxi's sounds: a passenger gets in, and pays. Low, soft and short. taxi_sounds.py SOUNDS_FOLDER"""
import sys
import wave
from pathlib import Path

import numpy as np

RATE = 48000
TAU = 2 * np.pi


def seconds(length):
    return np.arange(round(length * RATE)) / RATE


def swell(t, rise, decay):
    return (1 - np.exp(-t / rise)) ** 2 * np.exp(-t / decay)


def bar(t, start, hz, decay, partials, rise=.006):
    """A struck bar: `partials` are (ratio, level, share of the decay)."""
    s = np.maximum(t - start, 0)
    return sum(level * swell(s, rise, decay * share) * np.sin(TAU * hz * ratio * s)
               for ratio, level, share in partials)


def room(y, wet):
    """A small, dull room around the sound."""
    t = seconds(.35)
    echo = np.random.default_rng(5).standard_normal((2, len(t)))[1] * np.exp(-t / .0875)
    spectrum = np.fft.rfft(echo)
    spectrum *= np.exp(-(np.fft.rfftfreq(len(t), 1 / RATE) / 1800) ** 2)
    echo = np.fft.irfft(spectrum, n=len(t))
    return y + wet * np.convolve(y, echo / np.sqrt((echo ** 2).sum()))[:len(y)]


def money(t):
    """Money put in a hand: a pat, a dull rustle of coins and one small muted bell."""
    pat = (1 - np.exp(-t / .003)) * np.exp(-t / .03) * np.sin(TAU * 120 * t)
    coins = sum(bar(t, start, hz, .035, [(1, 1, 1), (1.47, .6, .8)], .002)
                for start, hz in [(.03, 1730), (.062, 2110), (.081, 1890), (.12, 2240)])
    bell = [(1, 1, 1), (2.76, .1, .45), (5.4, .02, .2)]
    return room(.7 * pat + .1 * coins + .75 * bar(t, .13, 523, .26, bell)
                + .3 * bar(t, .13, 262, .2, bell), .3)


def door(t):
    """A car door closing, heard from inside."""
    thump = swell(t, .003, .045) * np.sin(TAU * 82 * t) + .5 * swell(t, .003, .03) * np.sin(TAU * 137 * t)
    noise = np.random.default_rng(11).standard_normal(len(t))
    spectrum = np.fft.rfft(noise)
    spectrum *= np.exp(-(np.fft.rfftfreq(len(t), 1 / RATE) / 420) ** 2)
    noise = np.fft.irfft(spectrum, n=len(t))
    return thump + .35 * noise / np.abs(noise).max() * swell(t, .002, .03)


def save(path, y):
    fade = round(.12 * len(y))
    y[-fade:] *= np.linspace(1, 0, fade) ** 2
    pcm = np.rint(y / np.abs(y).max() * .5 * 32767).astype("<i2")
    path.parent.mkdir(parents=True, exist_ok=True)
    with wave.open(str(path), "wb") as out:
        out.setparams((1, 2, RATE, 0, "NONE", "NONE"))
        out.writeframes(pcm.tobytes())


if __name__ == "__main__":
    root = Path(sys.argv[1])
    t = seconds(.34)
    save(root / "pickup/pickup_1.wav", door(t) + .4 * bar(t, .1, 262, .07, [(1, 1, 1), (2, .1, 1)], .009))
    save(root / "paid/paid_1.wav", money(seconds(1.0)))
