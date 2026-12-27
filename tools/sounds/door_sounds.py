#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Synthesizes the vehicle doors and the lorry's shutter (docs/sound.md "The driven vehicle").

    python3 tools/sounds/door_sounds.py [OUT]

Writes every event with three takes and its event.cfg, and preview.wav with all of them. Needs numpy.
"""
import sys
import wave
from pathlib import Path

import numpy as np

from drive_sounds import SR, circle, freqs, high, low, noise, write

# Duration in ms, panel centre and upper band in Hz, decay and catch gap
# in ms, latch colour in Hz, seal duration in ms, open and close gains.
DOORS = {
    "car":     (360, 112, 290, 40, 23, 1480, 94, -10, -8),
    "van":     (470,  86, 380, 54, 31, 1300, 134, -10, -8),
    "rear":    (790, 105, 440, 46, 26, 1640, 104, -10, -8),
    "truck":   (430,  70, 215, 48, 36, 1120, 112, -9, -8),
    "sweeper": (340, 178, 520, 31, 19, 1780, 122, -11, -10),
    "heli":    (260, 231, 650, 20, 13, 1940, 54, -9, -9),
    "shutter": (860, 119, 420, 33, 22, 1260, 0, -9, -9),
}


class Door:
    def __init__(self, kind, closing, v):
        length, base, top, decay, gap, latch, seal, *_ = DOORS[kind]
        self.kind = kind
        self.rng = np.random.default_rng(7200 + 100 * list(DOORS).index(kind) + 10 * closing + v)
        self.rate = (1, .95, 1.055)[v-1]
        self.size = (1, 1.045, .95)[v-1]
        self.base = base * self.size
        self.top = top * self.size
        self.decay = decay / self.size
        self.gap = gap * self.rate
        self.latch = latch * self.rng.uniform(.91, 1.09)
        self.seal = seal * self.rate
        self.x = np.zeros(round(length * SR / 1000))

    def rub(self, at, level, bottom, top, rise, decay):
        """A contact or friction burst. Times are milliseconds."""
        i = round(at * SR / 1000)
        n = min(len(self.x)-i, round((rise + 7*decay) * SR / 1000))
        t = np.arange(n) * 1000 / SR
        env = (1 - np.exp(-t/rise)) * np.exp(-t/decay)
        f = freqs(n)
        x = circle(noise(self.rng, n), high(f, bottom, 3) * low(f, top, 4))
        # Stabilise the energy of short, low-frequency bursts.
        x *= env
        self.x[i:i+n] += level * x * np.linalg.norm(env) / np.linalg.norm(x)

    def panel(self, at, level, size=1):
        """Brief flex under compression, then diffuse panel motion."""
        i = round(at * SR / 1000)
        t = np.arange(len(self.x)-i) / SR
        b = self.base * size
        d = self.decay / size
        hollow = self.kind in ("van", "rear")
        for ratio, amp, life in ((.8, .83, .78), (1.29, .57, .51), (2.12, .28, .32)):
            hz = b * ratio * self.rng.uniform(.97, 1.03)
            phase = hz * (t + .0028 * (1 - np.exp(-t/.014)))
            env = (1 - np.exp(-t/.0025)) * np.exp(-t*1000/(life*d))
            self.x[i:] += level * amp * np.sin(2*np.pi*phase) * env
        self.rub(at, .49*level, .66*b, 1.7*b, 4, d)
        self.rub(at+2, (.56 if hollow else .26)*level, 1.7*b, self.top, 2, .65*d)
        if hollow:
            self.rub(at+19, .40*level, 2.45*b, self.top, 7, .77*d)

    def catch(self, at, level):
        for delay, amp in ((0, 1), (self.gap, .67)):
            a = at + delay
            self.rub(a, level*amp, self.top*.76, self.latch*.52, .9, 9)
            self.rub(a, .47*level*amp, self.latch*.55, self.latch, .5, 5)

    def leaf(self, at, closing, level=1, size=1):
        gap = self.gap
        if self.kind == "truck":
            # Broad striker and the short recoil of a heavy check strap.
            self.rub(at+gap+14, .23, 100, 265, 3, 21)
        elif self.kind == "sweeper":
            # Rubber dragging on the edge of the pane.
            self.rub(at+(6 if closing else 61), .17, 290, 760, 14, 33)
        if closing:
            self.rub(at, .15*level, 110, self.top, 8, 18)
            self.panel(at+12, level, size)
            self.catch(at+15, .31*level)
        else:
            self.catch(at, (.39 if self.kind == "heli" else .48)*level)
            self.panel(at+gap, .56*level, size)
            self.rub(at+gap+4, .26*level, 180, self.latch*.64, .22*self.seal, .48*self.seal)
            self.rub(at+self.seal, .085*level, 120, self.top, 11, 26)

    def rear(self, closing):
        # The rod slides and seats in two guides.
        start = 369*self.rate if closing else 0
        self.rub(start, .24, 286, 880, 9, 36)
        for offset in (3, 54):
            self.catch(start+offset*self.rate, .29)
        self.leaf(0 if closing else 92*self.rate, closing, .84, 1.13)
        self.leaf((340 if closing else 410)*self.rate, closing, 1, .92)

    def roll(self, closing):
        end = 695*self.rate
        self.catch(0, .23 if closing else .4)
        self.panel(5, .28)
        # Overlapping roller friction and irregular slat passes, slowing at the stop.
        for j in range(25):
            u = j/25
            at = 23 + (end-23)*(u + .047*np.sin(2*np.pi*u)) + self.rng.uniform(-5, 5)
            level = (.51+.49*np.sin(np.pi*u)) * self.rng.uniform(.72, 1.18)
            colour = 1.16-u*.38 if closing else .78+u*.38
            self.rub(at, .24*level, 85, 335*colour, 9, 32)
            self.rub(at, .13*level, 340, 990*colour, 7, 24)
            self.rub(at, .19*level, 190, 615, 1.4, 10)
        self.panel(end, .75 if closing else .55, .91 if closing else 1.22)
        if closing:
            self.catch(end+8, .19)

    def render(self, closing):
        if self.kind == "shutter":
            self.roll(closing)
        elif self.kind == "rear":
            self.rear(closing)
        else:
            self.leaf(0, closing)
        # Ground reflection, with a longer path from the raised cab.
        delay = round(SR * (.0023 if self.kind == "truck" else .0011))
        self.x[delay:] += .18*self.x[:-delay]
        pad = SR//20
        x = np.pad(self.x, pad)
        f = freqs(len(x))
        x = circle(x, high(f, 43, 4)*low(f, 2650, 5))[pad:-pad]
        t = np.arange(len(x))/SR
        edge = np.minimum(t/.001, (t[-1]-t-.004)/.035).clip(0, 1)
        return (x - np.average(x, weights=edge))*edge


def level_take(x, db, closing):
    # Limit the loudest 100 ms after event gain, allowing for bass roll-off.
    # Retain headroom for a particularly short or peaky catch.
    x = x * (.75 / np.max(np.abs(x)))
    y = circle(x, high(freqs(len(x)), 85, 2))
    n = SR//10
    energy = np.cumsum(np.r_[0., y*y])
    loudest = np.sqrt(np.max(energy[n:] - energy[:-n])/n)
    target = -24.8 if closing else -26.3
    return x * min(1., 10**((target-db)/20) / loudest)


def main(out):
    with wave.open(str(out / "preview.wav"), "wb") as preview:
        preview.setparams((1, 2, SR, 0, "NONE", "not compressed"))
        for kind, spec in DOORS.items():
            for closing, action in enumerate(("open", "close")):
                event = ("" if kind == "shutter" else "door_") + kind + "_" + action
                db = spec[-2+closing]
                cfg = dict(pitch_semitones=.35, max_voices=2, volume_db=float(db))
                for v in range(1, 4):
                    x = Door(kind, closing, v).render(closing)
                    x = level_take(x, db, closing and kind != "shutter")
                    write(out, event, x, cfg, name=f"{event}_{v}")
                    if v == 1:
                        pcm = (x*32767).astype("<i2")
                        preview.writeframes((pcm*10**(db/20)).astype("<i2").tobytes())
                        preview.writeframes(bytes(2*round(SR*(1.2 if closing else .8))))


if __name__ == "__main__":
    folder = Path(sys.argv[1] if len(sys.argv)>1 else "out")
    folder.mkdir(parents=True, exist_ok=True)
    main(folder)
