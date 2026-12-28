# SPDX-License-Identifier: GPL-3.0-or-later
"""Kuntosali textures, painted from scratch: 2048 atlas, about 100 px/m (albedo, orm, normal, emission)."""
import json, os, sys
import numpy as np
from PIL import Image, ImageDraw, ImageFont
from scipy.ndimage import gaussian_filter as G, uniform_filter1d as U1
HERE = os.path.dirname(os.path.abspath(__file__)); N = 2048; PAD = 4
rng = np.random.default_rng(21)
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

FONT = os.path.join(HERE, "../../../../godot/assets/ui/fonts/OpenSans_SemiCondensed-Bold.ttf")
WARM = C(1.0, .90, .74)                        # the hall's light; never neutral, which would read as a traced room
def lit(rgb, k=.42): return np.clip(rgb, 0, 255)*WARM*k
def text(w, h, s, size, xy, anchor="mm"):
    im = Image.new("L", (w*4, h*4)); ImageDraw.Draw(im).text((xy[0]*4, xy[1]*4), s, 255, ImageFont.truetype(FONT, size*4), anchor=anchor); return np.asarray(im.resize((w, h), Image.LANCZOS))/255.
# ---- brick, 3 x 4.2 m at 140 px/m: 10 bricks by 49 courses, half bond
for i in range(2): place("brick%d" % i, 420, 588)
def brick(i):
    w, h = 420, 588; y, x = np.mgrid[:h, :w]; row = y//12; xx = (x+(row % 2)*21) % w; col = xx//42; dx, dy = xx % 42, y % 12; m = (dx < 2) | (dy < 2)
    t = rng.random((49, 10))[row, col]; q = rng.random((49, 10))[row, col]; c = clouds(h, w); g = noise(h, w, .8)
    b = C(120, 70, 55)*(.84+.28*t)[..., None]; b = np.where((q > .86)[..., None], C(84, 58, 52)*(.9+.2*t)[..., None], b); b = np.where((q < .10)[..., None], C(142, 92, 68)*(.92+.16*t)[..., None], b)
    b = b*(1+.05*g+.035*c)[..., None]; b = np.where(m[..., None], C(142, 132, 118)*(1+.05*g)[..., None], b)
    b = grime(b, np.clip(.30*streaks(h, w, 0, 150, 1.1)+np.clip((y-520)/68, 0, 1)*(.28+.16*noise(h, w, 9)), 0, .5), DIRT*.8)
    lime = np.clip(noise(h, w, 34)-1.35, 0, 1)*.22; b = grime(b, lime, C(196, 186, 172)); put("brick%d" % i, b, .92, height=np.where(m, -2.2, .5*g+.6*t))
for i in range(2): brick(i)
# ---- dark standing-seam band, 4 x 1.2 m
place("band", 400, 120); w, h = 400, 120; x = np.arange(w) % 40; p = np.broadcast_to(((x < 2)*1.)[None], (h, w)); b = C(52, 55, 58)*(1+.04*clouds(h, w)+.35*p)[..., None]; b = grime(b, np.clip(.26*streaks(h, w, 0, 90, .8), 0, .4), C(96, 92, 84)); put("band", b, .5, .2, height=p*3)
# ---- larch battens at the entrance, 3 x 4.1 m
place("wood", 300, 410); w, h = 300, 410; y, x = np.mgrid[:h, :w]; k = x//10; gap = x % 10 < 2; t = rng.random(30)[k]; n = noise(h, w, .9, 30)
b = C(150, 98, 58)*(.84+.30*t+.09*n)[..., None]; b = grime(b, np.clip((y-350)/60, 0, 1)*.35, C(104, 92, 80)); b = np.where(gap[..., None], C(34, 26, 20), b); put("wood", b, .72, height=np.where(gap, -4, .5*n))
# ---- outside glass for a distance: one grey pane between dark frames
def glass(name, w, h, splits, cross=None):
    place(name, w, h); y, x = np.mgrid[:h, :w]; f = np.minimum(np.minimum(x, w-1-x), np.minimum(y, h-1-y)) < 6
    for s in splits: f |= abs(x-s) < 4
    if cross: f |= abs(y-cross) < 4
    b = C(66, 72, 74)*(1.2-.4*y/h)[..., None]; b = np.where((y > h*.62)[..., None] & ~f[..., None], b*.72, b); put(name, np.where(f[..., None], C(40, 42, 44), b), np.where(f, .5, .08), emit=np.where(f[..., None], 0, C(205, 205, 205)))
glass("front", 930, 325, [186*i for i in range(1, 5)]); glass("side", 480, 325, (160, 320)); glass("doors", 350, 295, (70, 175, 280), 60); glass("small", 120, 60, (60,)); glass("lobby", 260, 325, (130,))
# ---- inside
def inside(name, w, h, rgb, rough=.8, height=None, k=.42, fall=None): place(name, w, h); put(name, rgb, rough, height=height, emit=lit(rgb*(1 if fall is None else fall[..., None]), k))
w, h = 300, 380; y, x = np.mgrid[:h, :w]; b = C(212, 208, 198)*(1+.012*clouds(h, w))[..., None]; b = np.where((y > 250)[..., None], C(66, 70, 72)*(1+.02*clouds(h, w))[..., None], b); b = np.where(((y > 238) & (y < 250))[..., None], C(204, 142, 46), b); b = grime(b, np.clip(noise(h, w, 12)-1.2, 0, 1)*.14*(y > 250), C(150, 146, 138))
inside("inwall", w, h, b, .85, fall=.72+.45*np.exp(-((y/100.-.7)/.9)**2))
rng.standard_normal((200, 760))  # Keep the grain of the later regions.
inside("blank", 760, 200, C(212, 208, 198), .85)
w = h = 400; y, x = np.mgrid[:h, :w]; sp = rng.random((h, w)); b = C(46, 47, 49)*(1+.06*clouds(h, w))[..., None]; b = np.where((sp > .985)[..., None], C(150, 152, 150), b); b = np.where((sp < .008)[..., None], C(176, 128, 54), b); j = (x % 100 < 1.5) | (y % 100 < 1.5); b = np.where(j[..., None], b*.6, b); inside("rubber", w, h, b, .9, height=np.where(j, -1.5, 0.), k=.6)
w, h = 300, 100; y, x = np.mgrid[:h, :w]; b = C(58, 92, 50)*(1+.13*noise(h, w, .7, 2)+.05*clouds(h, w))[..., None]; b = np.where(((y < 5) | (y > 94) | (x % 100 < 4))[..., None], C(214, 212, 204), b); inside("turf", w, h, b, .97, k=.5)
w = h = 240; y, x = np.mgrid[:h, :w]; g = (x % 60 < 2) | (y % 60 < 2); b = np.where(g[..., None], C(150, 148, 142), C(204, 201, 192)*(1+.015*noise(h, w, 1))[..., None]); inside("ceil", w, h, b, .9, k=.3)
w, h = 200, 100; y, x = np.mgrid[:h, :w]; place("tube", 120, 24); put("tube", C(250, 246, 236), .4, emit=C(255, 236, 200)); place("mirror", w, h); b = C(120, 126, 126)*(1.15-.35*y/h)[..., None]; b = np.where((x < 2)[..., None], C(70, 72, 72), b); put("mirror", b, .06, .7, emit=lit(b, .5))
w, h = 60, 40; b = np.zeros((h, w, 3))+C(16, 22, 26); y, x = np.mgrid[:h, :w]; b = np.where(((y > 32-10*np.abs(np.sin(x/7.))) & (y < 36) & (x > 5) & (x < 55))[..., None], C(70, 170, 120), b); b[5:12, 6:24] = C(200, 206, 200); place("screen", w, h); put("screen", b, .2, emit=b*C(.8, 1, .95))
POST = ((C(44, 46, 48), C(204, 142, 46), (("LEPOSYKE-", 27, 30), ("PASSI", 27, 56), ("-50 %", 52, 104), ("OPISKELIJALLE", 19, 144), ("sohva sisältyy", 18, 172), ("hintaan", 18, 191))),)
for i, (bg, fg, lines) in enumerate(POST):
    w, h = 150, 210; t = sum(text(w, h, q, sz, (w/2, yy)) for q, sz, yy in lines); b = bg*np.ones((h, w, 1)); b = grime(b, np.clip(t, 0, 1), fg); place("poster%d" % i, w, h); put("poster%d" % i, b, .7, emit=lit(b, .5))
for i in range(2): inside("spare%d" % i, 150, 210, C(212, 208, 198), .7, k=.5)
# the way down: a shelter's blast door and the sign over it
w, h = 150, 220; y, x = np.mgrid[:h, :w]; b = C(112, 124, 108)*(1+.03*clouds(h, w))[..., None]; e = np.minimum(np.minimum(x, w-1-x), y) < 13; b = np.where(e[..., None], np.where(((x+y) % 28 < 14)[..., None], C(206, 158, 40), C(34, 34, 36)), b); r = (np.minimum(np.minimum(x, w-1-x), np.minimum(y, h-1-y)) == 16); b = np.where(r[..., None], b*.6, b)
place("blast", w, h); put("blast", b, .6, emit=lit(b, .42))
w, h = 300, 66; t = text(w, h, "LUOLA", 43, (105, 33))+text(w, h, "30 M", 25, (266, 33)); ar = Image.new("L", (w*4, h*4)); dr = ImageDraw.Draw(ar); dr.rectangle((878, 60, 902, 150), fill=255); dr.polygon(((850, 146), (930, 146), (890, 208)), fill=255); t = t+np.asarray(ar.resize((w, h), Image.LANCZOS))/255.; b = grime(C(36, 74, 128)*np.ones((h, w, 1)), np.clip(t, 0, 1), C(238, 234, 222)); place("down", w, h); put("down", b, .5, emit=lit(b, .8))
w, h = 200, 60; y, x = np.mgrid[:h, :w]; b = C(156, 104, 62)*(1+.10*noise(h, w, 24, 1.2))[..., None]; inside("desk", w, h, b, .5)
# ---- roof, paving, doors
place("roof", 400, 400); w = h = 400; y, x = np.mgrid[:h, :w]; c = clouds(h, w); pond = np.clip(noise(h, w, 34)-.5, 0, 1.4); b = C(74, 75, 77)*(1+.05*c+.05*noise(h, w, .7))[..., None]; b = grime(b, np.clip(pond*.35, 0, .4), C(54, 54, 55)); b = grime(b, np.exp(-((pond-.25)/.09)**2)*(pond > 0)*.26, C(126, 122, 110)); s = x % 100 < 2; b = grime(b, s*.5, C(36, 36, 38)); b = grime(b, np.clip(noise(h, w, 9)-1.7, 0, 1)*.4, MOSS); put("roof", b, .95, height=-1.5*s)
place("conc", 200, 200); c = clouds(200, 200); b = C(168, 164, 154)*(1+.04*c+.03*noise(200, 200, .8))[..., None]; put("conc", grime(b, np.clip(.3*streaks(200, 200, 0, 120), 0, .4), DIRT), .92)
place("tiles", 300, 200); y, x = np.mgrid[:200, :300]; j = (x % 50 < 1.5) | (y % 50 < 1.5); b = C(112, 60, 46)*(1+.05*clouds(200, 300)+.16*(noise(200, 300, .8) > 1.2))[..., None]; put("tiles", np.where(j[..., None], b*.55, b), .97, height=np.where(j, -2., 0))
place("sdoor", 100, 210); y, x = np.mgrid[:210, :100]; b = C(74, 78, 80)*(1+.03*clouds(210, 100))[..., None]; b[96:102, 78:92] = C(170, 170, 166); b = np.where((np.minimum(np.minimum(x, 99-x), y) < 5)[..., None], C(48, 50, 52), b); b = grime(b, np.clip((y-170)/40, 0, 1)*.4, DIRT); put("sdoor", b, .55, .1)
place("grille", 120, 80); y, x = np.mgrid[:80, :120]; b = C(150, 153, 152)*(np.where(y % 8 < 3, .45, 1))[..., None]; put("grille", b, .5, .3, height=np.where(y % 8 < 3, -3., 0))
SW = dict(steel=((156, 159, 160), .4, .6), dark=((44, 46, 48), .5, .3), black=((27, 27, 28), .75, 0), wht=((222, 220, 212), .6, 0), flash=((126, 130, 132), .5, .5), frame=((40, 42, 44), .45, .3), paint=((226, 226, 220), .7, 0), green=((66, 88, 42), .95, 0))
for k, (c, r, m) in SW.items(): place(k, 24, 24); put(k, C(*c)*(1+.02*noise(24, 24, 3))[..., None], r, m)
SI = dict(iblack=((32, 32, 34), .7, 0), idark=((58, 60, 62), .5, .2), isteel=((172, 174, 172), .35, .4), iochre=((204, 142, 46), .5, 0), ired=((158, 46, 38), .6, 0), iblue=((52, 78, 112), .6, 0), iwht=((220, 216, 206), .7, 0), igrey=((132, 134, 132), .7, 0), iwood=((156, 104, 62), .5, 0), igreen=((56, 100, 50), .9, 0))
for k, (c, r, m) in SI.items(): place(k, 24, 24); b = C(*c)*(1+.02*noise(24, 24, 3))[..., None]; put(k, b, r, m, emit=lit(b, .5))
place("letter", 24, 24); put("letter", C(238, 234, 222), .45, emit=C(255, 238, 208)); place("pulse", 24, 24); put("pulse", C(204, 62, 48), .45, emit=C(255, 84, 60)); place("lamp", 24, 24); put("lamp", C(244, 236, 214), .5, emit=C(255, 214, 150))
print("used rows", cur["y"]+cur["h"])
from scipy.ndimage import distance_transform_edt
used = np.zeros((N, N), bool)
for x, y, w, h in R.values(): used[y-PAD:y+h+PAD, x-PAD:x+w+PAD] = 1
near = tuple(distance_transform_edt(~used, return_distances=False, return_indices=True)); O[...] = O[near]; A[...] = A[near]; H[~used] = 0
out = HERE+"/tex/kuntosali"; Image.fromarray(np.clip(A, 0, 255).astype("uint8")).save(out+"_albedo_brick.png"); Image.fromarray((np.clip(O, 0, 1)*255).astype("uint8")).save(out+"_orm.png")
gy, gx = np.gradient(H); n = np.dstack([-gx*.28, gy*.28, np.ones_like(H)]); n /= np.linalg.norm(n, axis=2, keepdims=True); Image.fromarray(((n*.5+.5)*255).round().astype("uint8")).save(out+"_normal.png")
Image.fromarray(np.clip(E, 0, 255).astype("uint8")).save(out+"_emission.png"); json.dump(R, open(HERE+"/tex/regions.json", "w"))
