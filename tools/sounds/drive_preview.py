"""python3 drive_preview.py: mixes a 14 s drive as the game does into
preview.wav in the current folder, from loops it renders beside it into out/.
"""
import configparser, subprocess, sys, wave
from pathlib import Path
import numpy as np
H = Path.cwd()
SR = 48000
subprocess.run([sys.executable, Path(__file__).with_name("drive_sounds.py"), H / "out"], check=True)
TOPS = [13, 20.5, 28.5, 37, 46, 56]                 # m/s at the red line in each gear
IDLE, RED = 950, 7200

def load(event):
    d = H / "out" / event
    c = configparser.ConfigParser(); c.read(d / "event.cfg")
    with wave.open(str(sorted(d.glob("*.wav"))[0])) as w:
        x = np.frombuffer(w.readframes(w.getnframes()), "<i2") / 32768
    return x * 10 ** (float(c["event"].get("volume_db", 0)) / 20)

# The drive: idle 1.5 s, full throttle, lift 1 s, throttle, a drift, braking.
F = 200
n = 14 * F
t = np.arange(n) / F
gas = ((t > 1.5) & (t < 7.5) | (t > 8.5) & (t < 11.5)).astype(float)
brake = (t > 12).astype(float)
skid = np.clip(np.minimum((t - 9.5) / .3, (11.7 - t) / .3), 0, 1)
v, gear, shift, rpm, thr, boost = 0., 1, 0., IDLE, 0., 0.
R, L, V, B, shots = [], [], [], [], []
was = 0
for i in range(n):
    shift = max(shift - 1 / F, 0)
    if gear < 6 and v > TOPS[gear - 1] * (.97 if gas[i] or skid[i] > .5 else .55) and not shift and (gas[i] or skid[i] < .5):
        gear += 1; shift = .17; shots.append(("shift/shift_1", i, 1))
        if boost > .55: shots.append(("blow_off/blow_off_1", i, boost * .45))
    elif gear > 1 and v < TOPS[gear - 2] * (.78 if gas[i] else .42) and not shift:
        gear -= 1; shift = .17
    if was and not gas[i] and boost > .4: shots.append(("blow_off/blow_off_1", i, boost))
    was = gas[i]
    want = v / TOPS[gear - 1] * RED * (1 + .22 * skid[i] * gas[i])
    if gear == 1: want = max(want, IDLE + (RED - IDLE) * .42 * gas[i])
    rpm += (np.clip(want, IDLE, RED) - rpm) * (1 - np.exp(-16 / F))
    thr += np.clip((0 if shift else gas[i]) - thr, -7 / F, 7 / F)
    boost += np.clip(thr * np.clip((rpm / RED - .3) / .4, 0, 1) - boost, -5 / F, 1.4 / F)
    v = max(v + (0 if shift else 8 * thr * (1.2 - .06 * gear) * (1 - (v / 50) ** 1.5) - 1.1 * (gas[i] == 0) - 18 * brake[i]) / F, 0)
    R.append(rpm); L.append(thr); V.append(v); B.append(boost)
up = lambda x: np.interp(np.arange(14 * SR) / SR, t, x)
R, L, V, B, skid, brake = map(up, (R, L, V, B, skid, brake))
mix = np.zeros(14 * SR)

def loop(event, level, rate):
    x = load(event)
    p = np.cumsum(np.broadcast_to(rate, mix.shape)) % len(x)
    i = p.astype(int); f = p - i
    mix[:] += level * (x[i] * (1 - f) + x[(i + 1) % len(x)] * f)

for kind, share in (("car_on", np.sin(L * np.pi / 2)), ("car_off", np.cos(L * np.pi / 2))):
    revs = sorted(int(p.name) for p in (H / "out" / kind).iterdir() if p.is_dir())
    for k, r in enumerate(revs):
        w = np.interp(R, revs, np.eye(len(revs))[k])
        loop(f"{kind}/{r}", (.55 + .45 * R / RED) * share * np.sin(w * np.pi / 2), np.clip(R / r, .4, 2.2))
S = lambda a, b, x: np.clip((x - a) / (b - a), 0, 1)
loop("screech", skid, .86 + .2 * np.clip(V / 30, 0, 1))
loop("scrub", brake * .8 * S(3, 14, V), .85 + V / 90)
loop("roll", S(1, 35, V), .75 + V / 60)
loop("wind", np.clip(V / 50, 0, 1) ** 1.6, .7 + V / 80)
loop("turbo", B * B, .45 + .65 * R / RED)
for name, i, g in shots:
    x = load(name.split("/")[0]) * g
    a = i * SR // F; mix[a:a + len(x)] += x[:len(mix) - a]
mix *= .7 / np.abs(mix).max()
with wave.open(str(H / "preview.wav"), "wb") as w:
    w.setparams((1, 2, SR, 0, "NONE", "")); w.writeframes((mix * 32767).astype("<i2").tobytes())
print("wrote", H / "preview.wav")
