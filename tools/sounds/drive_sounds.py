#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Synthesizes the driven vehicle's sounds (docs/sound.md "The driven vehicle").

    python3 tools/sounds/drive_sounds.py godot/assets/sounds/world/drive

Needs numpy. Everything is computed here, no recordings. Loops are made and filtered on a circle
(FFT over the whole loop), so the end runs into the start without a seam.
"""
import sys
import wave
from pathlib import Path

import numpy as np

SR = 48000


def write(out, event, x, settings, peak=None, rms=None, name=None):
    x = np.asarray(x, float)
    x = x - x.mean()
    if rms:
        x = x * rms / np.sqrt(np.mean(x * x))
        x = np.tanh(x * 1.05) / 1.05          # rounds the odd peak
    if peak:
        x = x * peak / np.abs(x).max()
    folder = out / event
    folder.mkdir(parents=True, exist_ok=True)
    with wave.open(str(folder / f"{name or folder.name}.wav"), "wb") as f:
        f.setparams((1, 2, SR, 0, "NONE", "not compressed"))
        f.writeframes((np.clip(x, -0.98, 0.98) * 32767).astype("<i2").tobytes())
    lines = ["[event]", ""] + [f"{k}={v}" for k, v in settings.items()]
    (folder / "event.cfg").write_text("\n".join(lines) + "\n")


def freqs(n):
    return np.fft.rfftfreq(n, 1 / SR)


def circle(x, gain):
    return np.fft.irfft(np.fft.rfft(x) * gain, len(x))


def peak_at(f, centre, q, gain):
    """A resonance as a real gain curve, 1 far from `centre`."""
    r = np.maximum(f, 1.0) / centre
    return 1 + (gain - 1) / (1 + (q * (r - 1 / r)) ** 2)


def low(f, cut, order=2):
    return 1 / np.sqrt(1 + (f / cut) ** (2 * order))


def high(f, cut, order=2):
    return 1 / np.sqrt(1 + (cut / np.maximum(f, 0.1)) ** (2 * order))


def pipe(f, metres, back, dull):
    """A pipe's comb: waves run its length and come back, duller each time."""
    delay = 2 * metres / 440.0                # hot gas: sound is faster in it
    return 1 / (1 + back * low(f, dull, 1) * np.exp(-2j * np.pi * f * delay))


def noise(rng, n):
    return rng.standard_normal(n)


def slow(rng, n, top_hz):
    """A smooth random curve on the circle, spread 1."""
    x = circle(noise(rng, n), low(freqs(n), top_hz, 4))
    return x / x.std()


def engine(rpm, load, cylinders, diesel=False, seconds=3.0, seed=1):
    """An engine held at `rpm`; `load` 1 is full throttle, 0 rolling on a closed one."""
    rng = np.random.default_rng(seed + int(rpm) + int(load * 100000))
    cycles = round(rpm / 120 * seconds)       # a cylinder fires every second turn
    if not diesel:
        # A pair of cycles closes both banks at the exact firing rate.
        cycles += cycles % 2
    n = round(cycles * 120 / rpm * SR)
    fires = cycles * cylinders
    gap = n / fires
    if not diesel:
        f = freqs(n)
        rev = np.clip((rpm - 950) / 5850, 0, 1)
        def unit(v):
            return v / v.std()

        fires = 3 * cycles
        gap = n / fires
        idle = np.clip((1900-rpm)/950, 0, 1)
        surge = slow(rng,n,4)
        phase = 2*np.pi*np.arange(n)/n
        lope = np.sin(round(cycles/3)*phase + 0.4*surge)
        drift = slow(rng,n,7)
        exhaust = np.zeros(n)
        k = np.arange(int(2*gap))
        for i in range(fires):
            t = int(i*gap)
            bank = (-1)**i
            at = gap*(i + 0.056*bank + 0.018*drift[t] + idle*0.085*lope[t]
                      + rng.normal(0,0.026-0.014*load))
            start = int(np.floor(at))
            u = np.maximum(0,k-(at-start))/SR
            strength = (1 + 0.54*bank)*rng.uniform(0.85,1.15)
            strength *= np.clip(1 + 0.32*idle*lope[t] + (0.22-0.14*load)*surge[t],0.2,1.6)
            width = min(0.003,0.21*gap/SR)*rng.uniform(0.85,1.15)
            front = (1-np.exp(-u/0.00023))*np.exp(-u/width)
            exhaust[(start+k)%n] += strength*(front-0.38*u/width*np.exp(-u/(1.45*width)))

        bass = unit(circle(exhaust, high(f,43)*low(f,190,3)*peak_at(f,89,1,1.8)))
        chest = unit(circle(exhaust, high(f,95)*low(f,340,3)
                            *np.abs(pipe(f,1.85,0.36,550))*peak_at(f,176,1.1,2)))
        throat = unit(circle(exhaust, high(f,225)*low(f,720,3)
                             *peak_at(f,355+65*rev,1.3,2.4)))
        flow = np.clip(0.8 + 0.52*unit(exhaust) + 0.16*surge,0.1,2.4)
        roar = unit(circle(noise(rng,n),high(f,115)*low(f,680,2)
                           *peak_at(f,270,1.1,2.2)))
        rasp = unit(circle(noise(rng,n),high(f,560)*low(f,1550,3)))
        # Phase-lock the collector thump to each pair of firings.
        crank = (fires//2)*phase - np.pi*(0.018*drift + idle*0.085*lope)
        beat = np.sin(crank+0.12) + 0.56*np.sin(2*crank-0.38)
        thump = circle(beat,high(f,37)*low(f,200,3))
        body = 0.85*bass + 0.85*chest + 0.92*thump
        snarl = unit(circle(exhaust, high(f,390)*low(f,950,3)
                            *peak_at(f,570,1.4,2)))
        bark = np.tanh((1.1+0.85*load)*(0.55*body + 0.88*throat
                       + (0.13+0.32*load)*snarl + 0.14*flow*roar))
        y = 0.63*body + (0.52+0.74*load)*bark + (0.16+0.24*load)*throat
        y += flow*((0.07+0.13*load)*roar + (0.018+0.035*load)*rasp)
        if not load:
            pops = np.zeros(n)
            r = np.arange(int(SR*0.065))
            for _ in range(round(seconds*(2+5*rev))):
                t = rng.integers(n)
                for offset in (0, rng.integers(1200, 4200)):
                    pops[(t+offset+r)%n] += rng.uniform(0.4, 2.4)*np.exp(-r/(0.012*SR))*(
                        np.sin(2*np.pi*(105*r/SR+1.4*(1-np.exp(-r/310)))) + rng.standard_normal(len(r)))
            y += (0.23+1.15*rev)*circle(pops, high(f, 65)*low(f, 1350, 2)*pipe(f, 1.5, 0.43, 950))
        y *= 1 + idle*(0.21*lope + 0.08*np.tanh(surge))
        return circle(y, high(f, 38)*low(f, 850+330*load, 3))

    # Pressure at the manifold, followed by the slower exhaust discharge.
    f = freqs(n)
    rev = np.clip((rpm - 600) / 1700, 0, 1)
    brake = rev * (1 - load)

    def unit(v):
        return (v - v.mean()) / (v.std() + 1e-10)

    def band(lo, hi):
        return unit(circle(noise(rng, n), high(f, lo) * low(f, hi, 3)))

    swing = unit(slow(rng, n, 5))
    swell = unit(slow(rng, n, 3))
    pressure = np.zeros(n)
    case = np.zeros(n)
    jet = np.zeros(n)
    j = np.arange(int(.065 * SR))
    for i in range(fires):
        c = i % cylinders
        k = int(i * gap) % n
        lag = (0, .018, -.012, .012, -.018, .008)[c]
        at = gap * (i + lag + .055 * swing[k] + rng.normal(0, .014))
        start = int(np.floor(at))
        idx = (start + j) % n
        t = np.maximum(0, (j - (at - start)) / SR)
        size = (1.22, .86, .97, 1.14, .92, .89)[c]
        size *= 1 + rng.normal(0, .085 + .07 * brake) + .065 * swell[k]
        size *= 1 + (-1)**i * (.13 + .16 * rev + .12 * brake)
        u = t / ((.00265 - .00135 * rev) * rng.uniform(.91, 1.09))
        pressure[idx] += size * u**1.6 * np.exp(-u)
        jet[idx] += size * u * np.exp(-1.35 * u)
        # Warm impact of combustion through the casting.
        w = 2 * np.pi * t * rng.uniform(.94, 1.06)
        case[idx] += size * (1 - np.exp(-t / .0008)) * np.exp(-t / .006) * (
            np.sin(222 * w) + .52 * np.sin(362 * w) + .22 * np.sin(553 * w))

    bass = unit(circle(pressure, high(f, 26) * low(f, 123, 2)
                       * peak_at(f, 73, 1.2, 1.85)))
    manifold = unit(circle(pressure, high(f, 108) * low(f, 465, 2)
                           * peak_at(f, 195, 1.1, 1.65)))
    y = .78 * bass + (.43 + .19 * load) * manifold
    y += (.25 - .09 * rev) * unit(case)
    y = .68 * y + .42 * np.tanh(.95 * y)
    puff = jet / np.sqrt(np.mean(jet**2))
    y += (.17 + .085 * load) * band(95, 335) * (.36 + .64 * puff)
    y += (.108 + .05 * load + .035 * brake) * band(265, 735) * puff
    y += (.022 + .029 * load) * band(600, 1500) * (1 + .11 * swell)
    if load:
        sigh = unit(circle(noise(rng, n), np.exp(-.5 * ((f - 720 - 270 * rev) / 56)**2)))
        y += (.006 + .012 * rev) * sigh * (1 + .16 * swing)
    return circle(y, high(f, 25) * low(f, 1650, 3))



def screech(seed, seconds=5.0):
    """Sliding tread with coupled, wavering rubber resonances."""
    rng = np.random.default_rng(seed)
    n = int(seconds * SR)
    f = freqs(n)
    strain = np.tanh(slow(rng, n, 3))
    chatter = slow(rng, n, 28)
    slip = 1 + 0.115*strain + 0.022*chatter
    y = np.zeros(n)
    for hz, level in ((465, 0.48), (610, 1), (663, 0.85), (785, 0.46)):
        bend = slip + 0.039*slow(rng,n,13) + 0.033*slow(rng,n,95)
        phase = np.cumsum(hz*bend/SR)
        phase *= 2*np.pi*round(phase[-1])/phase[-1]
        voice = np.sin(phase) + 0.18*np.sin(2*phase+0.5)
        y += level*voice*np.clip(0.72+0.41*slow(rng,n,10), 0.12, 1.45)
    scrub = circle(noise(rng,n), high(f,240)*low(f,1750,2)*peak_at(f,730,1.7,3))
    rumble = circle(noise(rng,n), high(f,75)*low(f,285,2))
    grip = np.clip(0.94+0.26*chatter+0.18*strain, 0.25, 1.65)
    y = grip*y/y.std() + 0.85*scrub/scrub.std() + 0.56*rumble/rumble.std()
    return circle(np.tanh(0.59*y), high(f,85)*low(f,1450,3))


def bed(seed, seconds, shape, wobble=0.12, wobble_hz=3):
    rng = np.random.default_rng(seed)
    n = int(seconds * SR)
    x = circle(noise(rng, n), shape(freqs(n)))
    return x / x.std() * (1 + wobble * slow(rng, n, wobble_hz))


def dirt(seed):
    rng = np.random.default_rng(seed)
    n = int(4 * SR)
    f = freqs(n)
    stones = np.zeros(n)
    stones[rng.integers(0, n, 1400)] = rng.exponential(1, 1400)
    stones = circle(stones, peak_at(f, 1400, 1.0, 4) * high(f, 400) * low(f, 3200, 2))
    base = circle(noise(rng, n), high(f, 70) * low(f, 420, 1))
    return stones / stones.std() * 0.7 + base / base.std()


def hit(rng, seconds, tones, crunch, dull, thump):
    """A one-shot: ringing sheet metal, a crunch and a thump."""
    n = int(seconds * SR)
    t = np.arange(n) / SR
    f = freqs(n * 2)
    y = np.zeros(n)
    for hz, level, ring in tones:
        hz *= rng.uniform(0.93, 1.07)
        y += level * np.sin(2 * np.pi * hz * t + rng.uniform(0, 6)) * np.exp(-t / (ring * rng.uniform(0.8, 1.2)))
    rough = np.zeros(n * 2)
    grains = rng.exponential(crunch / 4, 60)
    for at in np.cumsum(grains)[np.cumsum(grains) < seconds * 0.7]:
        k = np.arange(int(0.012 * SR))
        start = int(at * SR)
        rough[start:start + len(k)] += np.exp(-at / crunch) * rng.standard_normal(len(k)) * np.exp(-k / (0.004 * SR))
    burst = np.zeros(n * 2)
    burst[:n] = noise(rng, n) * np.exp(-t / (crunch * 0.35))
    rough = circle(rough * 1.2 + burst, low(f, dull, 2) * high(f, 140))[:n]
    y += rough / np.abs(rough).max()
    y += thump * np.sin(2 * np.pi * (52 * t + 1.1 * (1 - np.exp(-t / 0.018)))) * np.exp(-t / 0.10)
    ramp = np.minimum(1, np.arange(n) / 24) * np.minimum(1, (n - np.arange(n)) / (0.06 * SR))
    return np.tanh(y * 1.3) * ramp


def blow_off(rng):
    n = int(0.72*SR)
    t = np.arange(n)/SR
    f = freqs(n)
    scale = rng.uniform(0.88,1.12)
    def band(hz,q):
        x = circle(noise(rng,n),high(f,hz*0.55)*low(f,hz*1.65,3)*peak_at(f,hz*scale,q,5))
        return x/x.std()
    y = 0.62*band(3650,1.4)*np.exp(-t/0.115) + 0.52*band(1750,2)*np.exp(-t/0.17)
    at = rng.uniform(0.054,0.074)
    for i in range(4):
        u = np.maximum(t-at,0)
        env = (1-np.exp(-u/0.006))*np.exp(-u/0.026)
        hz = scale*(1380-155*i)
        chirp = np.sin(2*np.pi*hz*(u+0.012*(1-np.exp(-u/0.022))))
        y += 2.65*0.79**i*env*(band(hz,4)+0.58*chirp)
        at += scale*(0.078+0.017*i)
    return y*np.minimum(1,t/0.016)*np.minimum(1,(0.72-t)/0.06)


def gust(rng, seconds, start_hz, end_hz, width, flutter):
    """Air let out: a band of noise falling from `start_hz` to `end_hz`."""
    n = int(seconds * SR)
    t = np.arange(n) / SR
    hz = end_hz + (start_hz - end_hz) * np.exp(-t / (seconds * 0.3))
    x = noise(rng, n)
    a = b = 0.0
    y = np.empty(n)
    for i in range(n):                        # a state variable filter with a moving centre
        g = 2 * np.sin(np.pi * hz[i] / SR)
        a += g * b
        b += g * (x[i] - a - width * b)
        y[i] = b
    env = np.minimum(1, t / 0.012) * np.exp(-t / (seconds * 0.32)) * np.minimum(1, (seconds - t) / 0.04)
    return y * env * (1 + flutter * np.sin(2 * np.pi * 27 * t) * np.exp(-t / 0.15))


def main():
    out = Path(sys.argv[1])
    loop = {"loop": "true"}
    for rpm in (950, 2000, 3300, 4900, 6800):
        write(out, f"car_on/{rpm}", engine(rpm, 1.0, 4, seconds=8), {**loop, "volume_db": -9.0}, rms=0.2)
        write(out, f"car_off/{rpm}", engine(rpm, 0.0, 4, seconds=8), {**loop, "volume_db": -13.0}, rms=0.2)
    for rpm in (600, 1050, 1600, 2300):
        write(out, f"truck_on/{rpm}", engine(rpm, 1.0, 6, True), {**loop, "volume_db": -8.0}, rms=0.2)
        write(out, f"truck_off/{rpm}", engine(rpm, 0.0, 6, True), {**loop, "volume_db": -12.0}, rms=0.2)
    write(out, "screech", screech(5), {**loop, "volume_db": -9.0}, rms=0.2)
    write(out, "scrub", bed(6, 9, lambda f: peak_at(f, 380, 1.3, 4) * high(f, 130) * low(f, 1100, 2), 0.13, 14),
          {**loop, "volume_db": -14.0}, rms=0.2)
    write(out, "dirt", dirt(7), {**loop, "volume_db": -9.0}, rms=0.2)
    write(out, "roll", bed(8, 13, lambda f: peak_at(f, 150, 1, 1.65) * high(f, 55) * low(f, 405, 3), 0.025, 2),
          {**loop, "volume_db": -18.0}, rms=0.2)
    write(out, "wind", bed(9, 17, lambda f: high(f, 76) * low(f, 360, 4), 0),
          {**loop, "volume_db": -14.0}, rms=0.2)
    write(out, "scrape", bed(10, 4, lambda f: peak_at(f, 870, 5, 5) * peak_at(f, 1630, 7, 4) * high(f, 250) * low(f, 3000, 2), 0.5, 18),
          {**loop, "volume_db": -12.0}, rms=0.2)
    n = 11 * SR
    t = np.arange(n) / SR
    rng_air = np.random.default_rng(11)
    phase = 2*np.pi*1450*t + 1.7*slow(rng_air,n,12)
    whistle = np.sin(phase)*(0.85+0.15*slow(rng_air,n,6))
    f = freqs(n)
    air = circle(noise(rng_air,n), high(f,860)*low(f,2450,3)
                 *peak_at(f,1450,3,2)*peak_at(f,2700,2,1.7))
    write(out, "turbo", 0.22*whistle + air/air.std(), {**loop, "volume_db": -32.0}, rms=0.2)
    once = {"pitch_semitones": 0.8, "max_voices": 2}
    for v in range(1, 5):
        rng = np.random.default_rng(100 + v)
        write(out, "crash", hit(rng, 0.9, [(310, .3, .16), (545, .22, .12), (910, .14, .08), (1480, .07, .05)], 0.16, 2600, 1.1),
              {**once, "volume_db": -3.0, "cooldown_ms": 180}, peak=0.8, name=f"crash_{v}")
        write(out, "bump", hit(rng, 0.35, [(240, .25, .05), (430, .12, .03)], 0.045, 1300, 0.9),
              {**once, "volume_db": -5.0, "cooldown_ms": 160}, peak=0.7, name=f"bump_{v}")
        write(out, "sign", hit(rng, 0.8, [(620, .35, .2), (1013, .3, .15), (1690, .2, .1), (2480, .08, .06)], 0.05, 3000, 0.35),
              {**once, "volume_db": -5.0}, peak=0.7, name=f"sign_{v}")
        write(out, "shift", hit(rng, 0.16, [(190, .5, .025), (720, .15, .012)], 0.02, 1500, 0.5),
              {**once, "volume_db": -15.0}, peak=0.7, name=f"shift_{v}")
        write(out, "blow_off", blow_off(rng),
              {**once, "volume_db": -14.0, "cooldown_ms": 250}, peak=0.7, name=f"blow_off_{v}")
        # Leaves and twigs pushed aside: a soft rush with small dry ticks in it.
        n = int(0.9 * SR)
        t = np.arange(n) / SR
        rush = bed(200 + v, 0.9, lambda f: peak_at(f, 2100, 0.8, 3) * high(f, 500) * low(f, 5200, 2), 0.6, 22)[:n]
        rush = rush * np.minimum(t / 0.015, 1) * np.exp(-t / 0.22)
        ticks = np.zeros(n)
        for at in rng.exponential(0.16, 26):
            i = int(at * SR)
            if i < n - 600:
                ticks[i:i + 600] += rng.uniform(0.2, 0.7) * noise(rng, 600) * np.exp(-np.arange(600) / 90)
        write(out, "hedge", rush / np.abs(rush).max() + 0.35 * ticks / np.abs(ticks).max(),
              {**once, "volume_db": -4.0, "cooldown_ms": 220}, peak=0.7, name=f"hedge_{v}")


if __name__ == "__main__":
    main()
