# SPDX-License-Identifier: GPL-3.0-or-later
"""Lamelli 8 textures, painted from scratch: 2048 atlas at 100 px/m (albedo, orm, normal, emission)."""
import json, os, sys
import numpy as np
from PIL import Image, ImageDraw, ImageFont
from scipy.ndimage import gaussian_filter as G, uniform_filter1d as U1
HERE = os.path.dirname(os.path.abspath(__file__)); N = 2048; PAD = 4
rng = np.random.default_rng(8)
A = np.zeros((N, N, 3)); O = np.zeros((N, N, 3)); H = np.zeros((N, N)); E = np.zeros((N, N, 3)); MASK = np.zeros((N, N)); FADE = np.ones((N, N))
R = {}; O[..., 0] = 1; O[..., 1] = .9
cur = dict(x=0, y=0, h=0)
def place(name, w, h):
    """Shelf packing; returns slices."""
    if cur["x"]+w+2*PAD > N: cur.update(x=0, y=cur["y"]+cur["h"], h=0)
    x, y = cur["x"]+PAD, cur["y"]+PAD; assert y+h+PAD <= N, ("atlas full", name)
    cur["x"] += w+2*PAD; cur["h"] = max(cur["h"], h+2*PAD); R[name] = (x, y, w, h)
def noise(h, w, s, sy=None):
    n = G(rng.standard_normal((h, w)), (sy or s, s), mode="wrap"); return (n-n.mean())/(n.std()+1e-9)
def clouds(h, w): return .5*noise(h, w, 45)+.3*noise(h, w, 16)+.2*noise(h, w, 5)
def streaks(h, w, start, length, density=1.0):
    """Rain runs falling from a line: strongest at the start, ragged ends."""
    a = G(rng.standard_normal(w), 1.6, mode="wrap"); a = np.clip(a/a.std()-.6+.5*(density-1), 0, 2.2)
    b = G(rng.standard_normal(w), 12, mode="wrap"); a = a*(.7+.5*np.clip(b/b.std(), -1, 1.6))
    L = length*(.45+.55*rng.random(w)); L = G(L, 1.5); y = np.arange(h)[:, None]-start
    f = np.where(y >= 0, np.clip(1-y/L, 0, 1)**1.3, 0); r = f*a; return G(r, (3, .6))*(1+.12*noise(h, w, 1, 9))
def put(name, rgb, rough=.9, metal=0., height=None, emit=None, mask=None, fade=None):
    x, y, w, h = R[name]; s = np.s_[y:y+h, x:x+w]; p = lambda q: np.pad(q, [(PAD, PAD), (PAD, PAD)]+[(0, 0)]*(q.ndim-2), mode="edge")
    S = np.s_[y-PAD:y+h+PAD, x-PAD:x+w+PAD]; full = lambda v: np.broadcast_to(np.asarray(v, float), (h, w)).copy()
    A[S] = p(np.clip(np.broadcast_to(rgb, (h, w, 3)), 0, 255)); O[S+(1,)] = p(full(rough)); O[S+(2,)] = p(full(metal))
    if height is not None: H[S] = p(full(height))
    if emit is not None: E[S] = p(np.broadcast_to(emit, (h, w, 3)).astype(float))
    if mask is not None: MASK[S] = p(full(mask)); FADE[S] = p(full(1 if fade is None else fade))
C = lambda *c: np.array(c, float)
def grime(rgb, k, col): return rgb*(1-k[..., None])+col*k[..., None]
def joints(h, w, rgb, ht, col, t=1.6):
    y, x = np.mgrid[:h, :w]; d = np.minimum(np.minimum(x+.5, w-x-.5), np.minimum(y+.5, h-y-.5)); j = np.clip(t+.5-d, 0, 1)
    soft = np.clip(1-(d-t)/5, 0, 1)*.10; return grime(rgb*(1-soft[..., None]), j, col), ht*.55-j*2.2
DIRT, MOSS, RUST = C(92, 87, 76), C(88, 96, 66), C(132, 74, 38)

# ---- wall panels, 3 x 3 m. Window band 0.85-2.25 m above the floor: sill at row 215
def white(i):
    h = w = 300; c = clouds(h, w); grit = noise(h, w, .7); b = C(206, 201, 188)*(1+.035*c+.030*grit)[..., None]
    b = b*(1-.05*np.clip(noise(h, w, 1.1)-1.5, 0, 1))[..., None]
    sill = streaks(h, w, 215, 86, 1.7)+.5*G(streaks(h, w, 213, 70, 1.6), (4, 7)); top = streaks(h, w, 2, 80, 1.3); b = grime(b, np.clip(.16*noise(h, w, 34)+.09, 0, .34), C(168, 160, 142)); foot = np.clip((np.arange(h)[:, None]-262)/38, 0, 1)*(.5+.3*noise(h, w, 9))
    b = grime(b, np.clip(.48*sill+.32*top+.16*foot, 0, .72), DIRT); ht = .5*grit+.3*c
    if i in (1, 4): b = grime(b, np.clip(.55*streaks(h, w, 215, 80, .5), 0, .7), RUST)
    if i == 2:                                                    # a repair: newer coat, visible edge
        m = np.zeros((h, w)); m[226:292, 26:138] = 1; m = G(m, 1.2); b = b*(1-m[..., None])+C(203, 204, 200)*(1+.012*grit)[..., None]*m[..., None]; ht = ht*(1-m*.7)
    if i in (3, 5):                                               # hairline crack, filled
        x = 40+150*(i == 3)+np.cumsum(rng.standard_normal(85)*.9); k = np.zeros((h, w))
        for q, v in enumerate(x): k[214+q if 214+q < h else h-1, int(np.clip(v, 1, w-2))] = 1
        b = grime(b, np.clip(G(k, .8)*2.4, 0, .55), C(120, 116, 106))
    b, ht = joints(h, w, b, ht, C(104, 100, 92)); put("white%d" % i, b, .88+.03*c, height=ht)
def raw(i):
    h = w = 300; c = clouds(h, w); g = noise(h, w, .8); big = noise(h, w, 60)
    b = C(163, 158, 147)*(1+.055*c+.022*g+.03*big)[..., None]
    b = grime(b, np.clip(.46*streaks(h, w, 1, 290, 1.5)+.17*np.clip(noise(h, w, 24, 60), 0, 2), 0, .7), C(98, 95, 86))
    pale = np.clip(streaks(h, w, 1, 200, .5)*.36, 0, .45); b = grime(b, pale, C(198, 195, 186))      # lime runs
    holes = np.clip(noise(h, w, .9)-2.5, 0, 1); b = grime(b, holes*.7, C(84, 81, 74)); ht = .3*g+.4*c-holes*2
    y, x = np.mgrid[:h, :w]
    for px, py in ((48, 60), (252, 60)):                          # plugged lifting anchors
        d = np.hypot(x-px, y-py); m = np.clip(6.5-d, 0, 1); b = grime(b, m*.8, C(140, 137, 130)); b = grime(b, np.clip(1.4-abs(d-6.5), 0, 1)*.4, C(80, 78, 72))
    if i in (1, 4): b = grime(b, np.clip(.45*streaks(h, w, 66, 90, .2)*(abs(x-(48 if i == 1 else 252)) < 9), 0, .6), RUST)
    if i == 3: m = np.zeros((h, w)); m[150:236, 170:262] = 1; m = G(m, 1); b = b*(1-m[..., None])+C(172, 170, 163)*(1+.02*c)[..., None]*m[..., None]
    b, ht = joints(h, w, b, ht, C(92, 89, 82)); put("raw%d" % i, b, .93, height=ht)
for i in range(6): place("white%d" % i, 300, 300)
for i in range(6): place("raw%d" % i, 300, 300)
for i in range(6): white(i)
for i in range(6): raw(i)

# ---- plinth, 3 x 1 m
for i in range(4): place("plinth%d" % i, 300, 100)
for i in range(4):
    h, w = 100, 300; c = clouds(h, w); g = noise(h, w, .8); b = C(122, 118, 109)*(1+.06*c+.03*g)[..., None]
    up = np.clip((np.arange(h)[:, None]-48)/52, 0, 1)*(.55+.35*noise(h, w, 7)); b = grime(b, np.clip(up*.5, 0, .6), MOSS*.75); b = grime(b, np.clip(.3*streaks(h, w, 0, 70), 0, .5), C(70, 67, 60))
    if i in (1, 3):                                               # tag, half painted over
        im = Image.new("L", (w*4, h*4)); ImageDraw.Draw(im).text((640, 210), "KUKA?" if i == 1 else "MOI", 255, ImageFont.truetype("/System/Library/Fonts/Supplemental/Brush Script.ttf" if i == 3 else "/System/Library/Fonts/MarkerFelt.ttc", 230), anchor="mm", stroke_width=5); im = im.rotate(5 if i == 3 else -3, Image.BICUBIC)
        t = np.asarray(im.resize((w, h), Image.LANCZOS))/255.; b = grime(b, t*.75, C(38, 48, 92) if i == 1 else C(40, 40, 42))
        if i == 1: m = np.zeros((h, w)); m[14:84, 96:182] = 1; m = G(m, 1.5)*(.86+.05*noise(h, w, 6)); b = grime(b, np.clip(m, 0, 1), C(142, 140, 133))
    put("plinth%d" % i, b, .94, height=.4*g+.4*c)

# ---- coloured sheet: tinted per scheme through MASK (value) and FADE (sun-bleached share)
def sheet(name, w, h, pitch, vertical=True, rust=.5):
    x = np.arange(w if vertical else h); prof = np.clip(np.sin(2*np.pi*x/pitch)*1.7, -1, 1); prof = np.broadcast_to(prof[None, :] if vertical else prof[:, None], (h, w))
    c = clouds(h, w); v = 1+.05*c+.02*noise(h, w, 2, 14)+.045*prof
    dirt = np.clip(.5*streaks(h, w, 0, h*.9, 1.)+np.clip((np.arange(h)[:, None]-h+10)/10, 0, 1)*.22, 0, .55); ru = np.clip(streaks(h, w, h-26, 60, .1)*rust, 0, .75)
    ed = np.zeros((h, w)); ed[-3:] = 1; ru = np.clip(ru+G(ed, 1)*np.clip(noise(h, w, 5), 0, 1)*rust*1.4, 0, .8)
    base = np.full((h, w, 3), 200.)*v[..., None]; x0, y0, _, _ = R[name]
    put(name, base, .62+.1*dirt, .0, height=prof*1.5, mask=1, fade=np.clip(.5+.35*noise(h, w, 30), 0, 1)); SHEETS.append((name, dirt, ru))
SHEETS = []
for i in range(4): place("front%d" % i, 280, 104)
for i in range(4): place("infill%d" % i, 110, 140)
for i in range(4): sheet("front%d" % i, 280, 104, 9)
for i in range(4): sheet("infill%d" % i, 110, 140, 11, rust=.3)

# ---- windows with painted frames; emission grey marks glass
def window(name, w, h, splits, frame=(58, 50, 45), t=5, glow=(205, 205, 205), sash=None, look=0):
    y, x = np.mgrid[:h, :w]; f = np.minimum(np.minimum(x, w-1-x), np.minimum(y, h-1-y)) < t
    for s in splits: f |= abs(x-s) < t*.55
    inner = G((~f).astype(float), 1.0); b = np.zeros((h, w, 3))+C(50, 55, 60)*(1.12-.35*(y/h))[..., None]
    if look == 1: b[:, :int(w*.34)] = C(150, 146, 134)*(1+.07*np.sin(np.arange(int(w*.34))/2.1))[None, :, None]*.62     # curtain
    if look == 2: b[:int(h*.55)] = (C(158, 156, 148)*.62)*(1-.16*(np.arange(int(h*.55)) % 4 == 0))[:, None, None]          # blind
    fr = C(*frame)*(1+.05*noise(h, w, 2))[..., None]; e = (~f).astype(float)[..., None]*C(*glow)
    if sash is not None: m = (x > sash) & ~f; b[m] = 0; e[m] = 0; fr = np.where(m[..., None], C(74, 64, 56)*(1+.05*noise(h, w, 3))[..., None], fr); f = f | m
    b = np.where(f[..., None], fr, b); b = grime(b, np.clip(f*(y > h-t-2)*.35, 0, 1).astype(float), C(120, 112, 98))
    put(name, b, np.where(f, .6, .08), height=np.where(f, 2.5, 0)+0*inner, emit=e)
for i in range(4): place("win%d" % i, 190, 140)
place("bwin0", 140, 130); place("bwin1", 140, 130); place("bdoor0", 85, 210); place("bdoor1", 85, 210)
place("stairwin", 130, 120); place("smallwin", 100, 55); place("cellar", 90, 42)
for i in range(4): window("win%d" % i, 190, 140, (138,), sash=None if i != 2 else 141, look=i)
for i in range(2): window("bwin%d" % i, 140, 130, (96,), (206, 203, 194), look=i*2); window("bdoor%d" % i, 85, 210, (), (206, 203, 194), 9, look=i)
window("stairwin", 130, 120, (65,), (58, 50, 45), glow=(214, 178, 122)); window("smallwin", 100, 55, (), glow=(205, 205, 205)); window("cellar", 90, 42, (45,), (110, 104, 94), 4, glow=(0, 0, 0))

# ---- entrance
place("tile", 240, 250); place("wood", 60, 210); place("woodh", 210, 60); place("terrazzo", 200, 200); place("board", 90, 120); place("notice", 100, 70); place("post", 160, 100); place("flatdoor", 95, 205)
h, w = 250, 240; y, x = np.mgrid[:h, :w]; off = (y//8 % 2)*12; g = ((y % 8 < 1) | ((x+off) % 24 < 1)); tone = rng.random((40, 24))[y//8, (x+off)//24]
b = C(112, 58, 40)*(.82+.36*tone)[..., None]; b = np.where(g[..., None], C(120, 112, 100), b); b = grime(b, np.clip((y-205)/45, 0, 1)*.35*(1+.4*noise(h, w, 8)).clip(0, 2), DIRT); put("tile", b, np.where(g, .9, .5), height=np.where(g, -2, 0.))
for nm, (w, h), ax in (("wood", (60, 210), 0), ("woodh", (210, 60), 1)):
    n = noise(h, w, 1.3, 38) if ax == 0 else noise(h, w, 38, 1.3); put(nm, C(138, 84, 44)*(1+.11*n+.05*noise(h, w, 9))[..., None], .42)
h = w = 200; t = noise(h, w, 1.1); put("terrazzo", np.where(t[..., None] > 1, C(166, 156, 140), np.where(t[..., None] < -1.1, C(120, 110, 98), C(148, 139, 124)))*(1+.03*clouds(h, w))[..., None], .35)
h, w = 120, 90; b = np.zeros((h, w, 3))+C(34, 34, 36); b[:4] = b[-4:] = C(150, 152, 150); b[:, :4] = b[:, -4:] = C(150, 152, 150)
for r in range(8):
    for c0 in (10, 50): L = int(rng.integers(14, 28)); b[14+r*12:17+r*12, c0+4:c0+4+L] = C(222, 220, 210)
put("board", b, .3)
h, w = 70, 100; b = np.zeros((h, w, 3))+C(158, 122, 78)*(1+.06*noise(h, w, 1))[..., None]
for (x0, y0, ww, hh, c) in ((8, 8, 21, 29, (236, 234, 226)), (36, 14, 21, 29, (242, 222, 120)), (64, 6, 28, 20, (232, 236, 240)), (66, 34, 21, 29, (236, 234, 226)), (14, 44, 18, 14, (236, 150, 140))): b[y0:y0+hh, x0:x0+ww] = C(*c); b[y0+5:y0+hh-3:4, x0+3:x0+ww-4] *= .62
put("notice", b, .8)
h, w = 100, 160; y, x = np.mgrid[:h, :w]; e = (y % 25 < 1.5) | (x % 40 < 1.5); s = (abs(y % 25-7) < 1.5) & (abs(x % 40-20) < 13); b = np.where(e[..., None], C(70, 72, 74), C(164, 166, 164)); b = np.where(s[..., None], C(30, 30, 32), b); put("post", b*(1+.02*noise(h, w, 3))[..., None], .4, .5, height=np.where(e, -2., 0))
h, w = 205, 95; n = noise(h, w, 1.3, 30); b = C(118, 76, 44)*(1+.09*n)[..., None]; b[86:94, 28:68] = C(150, 146, 130); b[104:112, 78:86] = C(170, 166, 150); b[50:58, 40:56] = C(196, 188, 160); put("flatdoor", b, .5)

# ---- letters on a lit lantern box, and flat house letter
font = os.environ.get("FONT", "Inter.ttf")
def fnt(s):
    for f in (os.environ.get("FONT", ""), "/System/Library/Fonts/Supplemental/DIN Alternate Bold.ttf", "/System/Library/Fonts/HelveticaNeue.ttc"):
        try: return ImageFont.truetype(f, s)
        except Exception: pass
for ch in "ABC":
    place("sign"+ch, 90, 90); im = Image.new("L", (360, 360)); ImageDraw.Draw(im).text((180, 180), ch, 255, fnt(300), anchor="mm"); t = np.asarray(im.resize((90, 90), Image.LANCZOS))[..., None]/255.
    y, x = np.mgrid[:90, :90]; edge = (np.minimum(np.minimum(x, 89-x), np.minimum(y, 89-y)) < 4)[..., None]
    b = C(232, 228, 214)*(1-t)+C(28, 28, 30)*t; b = np.where(edge, C(46, 46, 48), b); put("sign"+ch, b, .4, emit=np.where(edge, 0, C(255, 214, 150)*(1-t)*.8))

# ---- roof: bitumen felt in 1 m strips, ponding marks
place("roof", 500, 500); h = w = 500; y, x = np.mgrid[:h, :w]; c = clouds(h, w); pond = np.clip(noise(h, w, 38)-.5, 0, 1.4); rim = np.exp(-((pond-.25)/.09)**2)*(pond > 0)
b = C(70, 71, 74)*(1+.05*c+.05*noise(h, w, .7))[..., None]; b = grime(b, np.clip(pond*.35, 0, .4), C(52, 52, 53)); b = grime(b, rim*.28, C(126, 122, 110))
s = (x % 100 < 2) | ((y+(x//100 % 2)*250) % 500 < 2); tar = np.clip(1.8-abs(x % 100-3+1.2*noise(h, w, 12)), 0, 1); b = grime(b, np.clip(tar*.5+s*.3, 0, .7), C(34, 34, 36)); b = grime(b, np.clip(noise(h, w, 9)-1.7, 0, 1)*.45, MOSS); put("roof", b, .95, height=.5*noise(h, w, .7)-s*1.5)

# ---- plain swatches with a little life
place("dsheet", 200, 200); h = w = 200; p = np.clip(np.sin(2*np.pi*np.arange(w)/11)*1.8, -1, 1)[None, :]; b = C(74, 78, 82)*(1+.07*p+.05*clouds(h, w))[..., None]; b = grime(b, np.clip(.3*streaks(h, w, 0, 150, .8), 0, .5), C(110, 104, 92)); put("dsheet", b, .6, .2, height=np.broadcast_to(p*1.5, (h, w)))
place("conc", 200, 200); c = clouds(200, 200); b = C(176, 172, 162)*(1+.04*c+.02*noise(200, 200, .8))[..., None]; put("conc", grime(b, np.clip(.25*streaks(200, 200, 0, 90), 0, .4), DIRT), .9)
place("slab", 300, 18); b = C(170, 166, 156)*(1+.04*clouds(18, 300))[..., None]; put("slab", grime(b, np.clip(.8*streaks(18, 300, 0, 24, 1.3), 0, .6), C(84, 80, 70)), .9)
place("pattern", 80, 120); y, x = np.mgrid[:120, :80]; k = (y//10) % 5; pal = np.array([(150, 40, 36), (222, 206, 170), (44, 62, 92), (200, 142, 52), (222, 206, 170)], float); put("pattern", pal[k]*(1+.05*noise(120, 80, .8))[..., None], .95)
place("curtain", 120, 90); put("curtain", C(206, 200, 186)*(1+.10*np.sin(np.arange(120)/2.4))[None, :, None]*np.ones((90, 1, 1)), .9)
SW = dict(steel=((150, 153, 154), .45, .6), dark=((44, 45, 47), .5, .3), black=((26, 26, 27), .7, 0), wht=((226, 225, 219), .6, 0), flash=((128, 132, 134), .5, .5), green=((62, 88, 38), .95, 0), soil=((74, 54, 38), .95, 0), red=((168, 40, 34), .5, 0), blue=((40, 82, 140), .5, 0), teal=((50, 112, 108), .6, 0),
          yellow=((214, 166, 40), .6, 0), wicker=((166, 128, 82), .8, 0), cream=((206, 196, 168), .85, 0), petal=((206, 70, 96), .9, 0), rubber=((36, 36, 37), .95, 0), inwall=((214, 206, 180), .8, 0), inceil=((226, 224, 214), .85, 0), rail=((120, 70, 38), .5, 0), acc=((200, 200, 200), .7, 0))
for k, (c, r, m) in SW.items():
    place(k, 24, 24); put(k, C(*c)*(1+.02*noise(24, 24, 3))[..., None], r, m, mask=1 if k == "acc" else None)
place("fascia", 300, 34); sheet("fascia", 300, 34, 1e9, rust=.9); place("leaf", 40, 24); put("leaf", np.where(noise(24, 40, 1.4)[..., None] > .2, C(74, 104, 46), C(44, 66, 30))*(1+.1*noise(24, 40, 1))[..., None], .95)
for nm, c in (("bloomr", (204, 62, 84)), ("bloomy", (222, 170, 52))): place(nm, 40, 24); q = noise(24, 40, 1.5)[..., None]; put(nm, np.where(q > .1, C(*c), np.where(q > -.7, C(70, 100, 44), C(44, 66, 30)))*(1+.08*noise(24, 40, 1))[..., None], .95)
place("lamp", 24, 24); put("lamp", C(244, 236, 214), .5, emit=C(255, 206, 140))
print("used rows", cur["y"]+cur["h"])

# ---- schemes; the unused space takes its nearest colour, so no black creeps in at a distance
from scipy.ndimage import distance_transform_edt
used = np.zeros((N, N), bool)
for x, y, w, h in R.values(): used[y-PAD:y+h+PAD, x-PAD:x+w+PAD] = 1
near = tuple(distance_transform_edt(~used, return_distances=False, return_indices=True)); O[...] = O[near]; H[~used] = 0
SCH = {"faded_yellow": (190, 142, 58), "rust_orange": (146, 82, 54), "pale_green": (124, 142, 104), "light_blue": (108, 138, 156), "plain_grey": (112, 112, 108), "signal_red": (146, 52, 42), "strong_blue": (46, 86, 130), "grass_green": (72, 106, 62)}
out = os.path.join(HERE, "tex"); base = A.copy()
for nm, c in SCH.items():
    v = base/200.; col = C(*c); pale = col*.72+C(196, 192, 180)*.28; t = v*(col*(1-.55*FADE[..., None])+pale*.55*FADE[..., None]); a = np.where(MASK[..., None] > .5, t, base)
    for s, dirt, ru in SHEETS:
        x, y, w, h = R[s]; q = np.s_[y:y+h, x:x+w]; a[q] = grime(grime(a[q], dirt, DIRT), ru, RUST)
        S = np.s_[y-PAD:y+h+PAD, x-PAD:x+w+PAD]; a[S] = np.pad(a[q], [(PAD, PAD), (PAD, PAD), (0, 0)], mode="edge")
    a = a[near]
    Image.fromarray(np.clip(a, 0, 255).astype("uint8")).save(f"{out}/lamelli_8_albedo_{nm}.png")
Image.fromarray((np.clip(O, 0, 1)*255).astype("uint8")).save(out+"/lamelli_8_orm.png")
gy, gx = np.gradient(H); n = np.dstack([-gx*.28, gy*.28, np.ones_like(H)]); n /= np.linalg.norm(n, axis=2, keepdims=True); Image.fromarray(((n*.5+.5)*255).round().astype("uint8")).save(out+"/lamelli_8_normal.png")
Image.fromarray(np.clip(E, 0, 255).astype("uint8")).save(out+"/lamelli_8_emission.png")
json.dump(R, open(out+"/regions.json", "w"))
