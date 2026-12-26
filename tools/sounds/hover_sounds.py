"""The hover sounds of the menus. hover_sounds.py SOUNDS_FOLDER"""
import sys
from pathlib import Path

import numpy as np

from drive_sounds import SR, circle, freqs, noise, write

TAU = 2*np.pi


def times(seconds):
    return np.arange(round(seconds*SR))/SR


def band(r, n, centre, width=.85):
    f = freqs(n)
    gain = np.exp(-.5*(np.log2(np.maximum(f, 1)/centre)/width)**2)
    a = circle(noise(r, n), gain)
    return a / (np.std(a)+1e-10)


def add(x, start, y):
    x[(round(start*SR)+np.arange(len(y))) % len(x)] += y


def tap(r, hz, decay, grit=.22):
    t = times(6*decay)
    a = (1-np.exp(-t/min(.00075, decay*.15)))*np.exp(-t/decay)
    p = TAU*hz*(t+.0014*(1-np.exp(-t/.004)))
    return a*(np.sin(p)+.37*np.sin(1.69*p)*np.exp(-t/decay)
              + grit*band(r,len(t),hz*1.6)*np.exp(-2*t/decay))


def leaves(r, length, hz):
    t = times(length)
    a = np.sin(np.pi*t/length)**1.65
    y = band(r,len(t),hz,.68)*a
    for _ in range(13):
        pos = r.uniform(.14,.86)
        w = r.uniform(.023,.1)
        y += r.uniform(.25,.95)*band(r,len(t),hz*r.uniform(1.3,3),.46)*a*np.exp(-.5*((t/length-pos)/w)**2)
    return y


def hover(r, kind):
    u = r.uniform
    if kind == 'hover':
        return tap(r,u(620,710),.007,.085)
    if kind == 'hover_rock':
        x = tap(r,u(740,945),.024,.36)
        add(x,.002,.48*tap(r,u(1540,1930),.011,.32))
        add(x,u(.029,.049),.43*tap(r,u(510,690),.015,.44))
        return x
    if kind == 'hover_tree':
        return leaves(r,u(.29,.39),u(850,1220))
    return leaves(r,u(.16,.23),u(1380,1750))


def main(out):
    out = Path(out)
    r = np.random.default_rng(94262)
    for kind in ('hover','hover_tree','hover_shrub','hover_rock'):
        for v in range(1,5):
            write(out,'ui/'+kind,hover(r,kind),
                  dict(volume_db=-17.0,pitch_semitones=.45,max_voices=2,cooldown_ms=40),
                  peak=.55,name=f'{kind}_{v}')


if __name__ == '__main__':
    main(sys.argv[1])
