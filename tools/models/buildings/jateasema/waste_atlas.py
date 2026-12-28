# SPDX-License-Identifier: GPL-2.0-only

"""Atlas layout and artwork for jateasema. 2048 px; bands wrap in U, each with its own metres per tile."""
import os, sys
import numpy as np
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, os.path.join(HERE, "..", "scripts"))
import atlas, signs
ASSET, SIZE = "jateasema", 2048
VARIANTS, DEFAULT_VARIANT = ("red",), "red"
# band: first row, rows, metres of height, metres per tile. The last ones lie on the ground and mirror in V.
BANDS = {"clad": (4, 300, 7.8, 8.0), "rib": (312, 100, 7.8, 8.0), "inner": (420, 160, 7.8, 8.0), "grass": (588, 320, 5.0, 32.0), "in_waste": (916, 172, 2.5, 32.0), "waste": (1096, 172, 2.5, 32.0), "soil": (1276, 160, 2.5, 32.0)}
R = {"conc": (4, 1444, 512, 300), "floor": (524, 1444, 300, 300), "roof": (832, 1444, 300, 300), "bitumen": (1140, 1444, 200, 300), "deck": (1348, 1444, 200, 300),
     "pane": (1556, 1444, 150, 150), "door": (1556, 1602, 100, 142), "apron": (1714, 1444, 330, 300), "round": (1664, 1602, 42, 42),
     "l_wood": (4, 1752, 384, 150), "l_metal": (396, 1752, 384, 150), "l_card": (788, 1752, 384, 150), "panel": (1180, 1752, 512, 64), "in_panel": (1180, 1824, 512, 50),
     "stripes": (1700, 1752, 344, 40), "grate": (1700, 1800, 344, 40), "speed": (1180, 1884, 120, 120), "s_puu": (4, 1912, 240, 64), "s_metalli": (252, 1912, 240, 64), "s_pahvi": (500, 1912, 240, 64),
     "s_lasi": (748, 1912, 240, 64), "s_risut": (4, 1980, 240, 64), "s_kivi": (252, 1980, 240, 64), "s_vaaka": (500, 1980, 240, 64), "s_tulo": (748, 1980, 240, 64)}
WORDS = {"s_puu": "PUU", "s_metalli": "METALLI", "s_pahvi": "PAHVI", "s_lasi": "LASI", "s_risut": "RISUT", "s_kivi": "KIVIAINES", "s_vaaka": "VAAKA", "s_tulo": "TULO"}
BASE = ("white", "sign", "yellow", "dark", "steel", "conc_", "wood", "black", "seam", "clad_", "soffit", "lamp", "green", "roof_", "brown", "grey", "blue", "rust", "tank", "mast", "bagw", "bagk", "card", "gull")
INN = ("white", "yellow", "dark", "steel", "conc_", "wood", "black", "ceil", "tube", "clad_", "bagw", "bagk", "card", "blue")
SW = BASE + tuple("in_" + n for n in INN)
SWATCH = {n: (1316 + 46 * (i % 15), 1888 + 28 * (i // 15), 42, 24) for i, n in enumerate(SW)}
GRASS = {"g0": (96, 106, 66), "g1": (106, 115, 74), "g2": (116, 123, 82), "g3": (128, 131, 91), "g4": (143, 140, 104), "g5": (90, 98, 60)}
BITS = {"b0": (206, 206, 200), "b1": (40, 41, 43), "b2": (150, 122, 86), "b3": (70, 96, 128), "b4": (146, 62, 50), "b5": (78, 108, 74), "b6": (188, 160, 84), "b7": (128, 128, 124), "b8": (172, 180, 184), "b9": (92, 76, 60)}
EXTRA = ("clad", "conc", "joint", "floor", "roof", "bitumen", "deck", "pane", "panel", "in_panel", "inner", "board", "grate", "gap", "plinth", "dirt", "earth", "stone", "apron", "l_wood", "red", *GRASS, *BITS)
ID = {n: i for i, n in enumerate(SW + EXTRA)}
C0 = dict(white=(222, 222, 216), sign=(236, 235, 228), yellow=(206, 150, 44), dark=(56, 60, 63), steel=(150, 154, 156), conc_=(158, 155, 148), wood=(150, 122, 88), black=(34, 35, 36), seam=(128, 132, 133), clad_=(120, 71, 53), soffit=(204, 204, 198),
          lamp=(250, 240, 215), green=(44, 82, 58), roof_=(138, 142, 143), brown=(66, 50, 40), grey=(58, 62, 65), blue=(62, 88, 118), rust=(134, 74, 50), tank=(46, 78, 66), mast=(142, 147, 149), bagw=(208, 208, 202), bagk=(54, 56, 58), card=(158, 128, 90), gull=(232, 232, 228),
          ceil=(200, 201, 197), tube=(250, 246, 232), clad=(120, 71, 53), conc=(160, 157, 150), joint=(112, 110, 105), floor=(150, 147, 140), roof=(138, 142, 143), bitumen=(84, 85, 85), deck=(136, 135, 130), pane=(54, 58, 61), panel=(176, 180, 179), in_panel=(190, 192, 188),
          inner=(206, 207, 201), board=(150, 147, 138), grate=(110, 113, 114), gap=(20, 21, 22), plinth=(146, 143, 136), dirt=(98, 88, 74), earth=(128, 112, 90), stone=(150, 143, 131), apron=(156, 153, 146), l_wood=(150, 122, 88), red=(178, 38, 34), **GRASS, **BITS)
COL = {n: C0.get(n, C0.get(n.replace("in_", ""))) for n in ID}
ROUGH = dict(pane=.08, dark=.5, steel=.45, clad=.5, clad_=.5, yellow=.5, panel=.5, conc=.88, plinth=.88, floor=.85, bitumen=.95, roof=.5, roof_=.5, seam=.5, lamp=.4, sign=.5, black=.7, wood=.8, grate=.5, green=.5, brown=.52, grey=.5, blue=.5, rust=.6, tank=.4, mast=.45,
             bagw=.45, bagk=.4, dirt=.95, earth=.96, stone=.93, b0=.5, b1=.42, b3=.5, b8=.5, **{g: .95 for g in GRASS})
METAL = dict(steel=.15, grate=.3, mast=.15)
INNER = ("in_panel", "inner", "board", "floor") + tuple("in_" + n for n in INN)


def lettering(c, box, word, mid, fill=.62):
    """Our own capitals, as the hall's sign has them, painted centred in a region."""
    from PIL import Image, ImageDraw
    x, y, w, h = box; W, shapes = signs.word(word, 6); s = min(h * fill / (1.25 if "Ä" in word else 1), w * .86 / W); k = c.ss * 2; im = Image.new("L", (w * k, h * k)); d = ImageDraw.Draw(im)
    for loops in shapes:
        for i, lp in enumerate(loops): d.polygon([(((w - W * s) / 2 + p[0] * s) * k, ((h - s) / 2 + p[1] * s) * k) for p in lp], fill=0 if i else 255)
    m = np.asarray(im.resize((w * c.ss, h * c.ss))) > 127; c.mid[c.sl(x, x + w, y, y + h)][m] = I_(mid)
def I_(n): return ID[n]


def paint():
    c = atlas.Canvas(SIZE, 2, 256.0); h_ = atlas.hash_unit; I = ID; W = SIZE; rng = np.random.RandomState(11)
    # ---- red-brown sheet on a concrete plinth; ribs are geometry near by, painted for the far tiers
    for name in ("clad", "rib"):
        y0, n, h, t = BANDS[name]; k = n / h; m = W / t
        c.paint(0, W, y0 - 4, y0 + n + 4, mid=I["clad"])
        for i in range(8): c.paint(i * m, (i + 1) * m, y0 - 4, y0 + n + 4, shade=.965 + .07 * float(h_(i, 3)))
        c.paint(0, W, y0 - 4, y0 + .5 * k, mid=I["plinth"], shade=1)
        for i in range(4): c.paint(i * 2 * m, i * 2 * m + 2.5, y0 - 4, y0 + .5 * k, mid=I["joint"], height=-.006)
        if name == "rib":
            sy, sx, Y, X = c.field(0, W, y0 + .5 * k, y0 + n + 4); p = (X / m / .4 + .5) % 1.0; d = np.abs(p - .5) * .4
            c.height[sy, sx] = np.clip((.10 - d) / .03, 0, 1) * .03; c.shade[sy, sx] *= 1 - .22 * np.exp(-((d - .10) / .02) ** 2)
        else:
            for z in (.7, 2.4, 4.1, 5.8):
                for i in range(20): c.disc((i * .4 + .2) * m, y0 + z * k, 1.5, mid=I["steel"], shade=.6)
    # ---- inside: scuffed concrete boarding to 3 m, white sheet above
    y0, n, h, t = BANDS["inner"]; k = n / h; m = W / t
    c.paint(0, W, y0 - 4, y0 + n + 4, mid=I["inner"]); c.paint(0, W, y0 - 4, y0 + 3 * k, mid=I["board"], shade=1)
    for i in range(8): c.paint(i * m, i * m + 2, y0 - 4, y0 + n + 4, shade=.75, height=-.004)
    for i in range(4): c.paint(i * 2 * m + 2, (i + 1) * 2 * m, y0 - 4, y0 + 3 * k, shade=.92 + .12 * float(h_(i, 21)))
    c.ao[c.sl(0, W, y0 - 4, y0 + n + 4)] = .95
    # ---- meadow of a covered landfill: greens and straw in drifts, mixed blade by blade
    y0, n, h, t = BANDS["grass"]; s_ = c.sl(0, W, y0 - 4, y0 + n + 4); a, b, d = (atlas.noise(c, q, r)[s_] for q, r in ((31, 26.0), (32, 6.0), (33, .8)))
    q = np.clip(np.round(1.55 + .55 * a + .55 * b + .85 * d), 0, 4).astype(int); c.mid[s_] = np.array([I["g%d" % i] for i in range(5)])[q]; c.mid[s_][(d < -1.7)] = I["g5"]; c.height[s_] = .0008 * d + .001 * b
    for i in range(420): x, y = rng.randint(4, W - 4), y0 + rng.randint(4, n - 4); c.disc(x, y, .9, mid=I["b6"] if i % 3 else I["white"])
    # ---- cover soil: gravelly till with stones and wheel dirt
    y0, n, h, t = BANDS["soil"]; s_ = c.sl(0, W, y0 - 4, y0 + n + 4); a, b, d = (atlas.noise(c, q, r)[s_] for q, r in ((34, 30.0), (35, 5.0), (36, 1.2)))
    c.mid[s_] = np.where(.35 * b + d > 1.25, I["stone"], np.where(.8 * a + .7 * d + .3 * b < -1.1, I["dirt"], I["earth"])); c.height[s_] = .003 * d + .004 * b; c.shade[s_] = np.clip(1 + .10 * a + .07 * d, .6, 1.4)
    # ---- compacted mixed waste: thousands of torn bits pressed into dark dirt
    y0, n = BANDS["in_waste"][0], 352; s_ = c.sl(0, W, y0 - 4, y0 + n + 4); a, d = atlas.noise(c, 37, 14.0)[s_], atlas.noise(c, 38, 1.0)[s_]
    c.mid[s_] = I["dirt"]; c.shade[s_] = np.clip(1 + .14 * a + .16 * d, .4, 1.6); c.height[s_] = .005 * d
    share = np.array([.17, .15, .16, .07, .035, .05, .035, .13, .10, .10]); share /= share.sum(); ss = c.ss; lo, hi = (y0 - 4) * ss, (y0 + n + 4) * ss
    for i in range(11500):
        big = i < 900; w, l = (rng.uniform(7, 15), rng.uniform(10, 26)) if big else (rng.uniform(1.6, 6), rng.uniform(3, 11)); x, y, t_ = rng.uniform(0, W), rng.uniform(y0 - 2, y0 + n + 2), rng.uniform(0, np.pi); r = (w + l) / 2 + 1
        ya, yb = int(max(lo, (y - r) * ss)), int(min(hi, (y + r) * ss)); xs = np.arange(int((x - r) * ss), int((x + r) * ss)); Y, X = np.mgrid[ya:yb, 0:len(xs)]; X = (X + xs[0]) / ss - x; Y = Y / ss - y
        u, v = X * np.cos(t_) + Y * np.sin(t_), -X * np.sin(t_) + Y * np.cos(t_); f = rng.uniform(0, 6.28); e = 1 + .22 * np.sin(3 * np.arctan2(v, u) + f) + .12 * np.sin(7 * np.arctan2(v, u) + 2 * f)
        m_ = np.maximum(np.abs(u) / (l / 2), np.abs(v) / (w / 2)) < e * .85; ix = (np.nonzero(m_)[0] + ya, xs[np.nonzero(m_)[1]] % (W * ss)); g = rng.uniform(.012, .035)
        c.mid[ix] = I["b%d" % rng.choice(10, p=share)]; c.shade[ix] = rng.uniform(.62, 1.08) * (1 + .13 * np.sin(u[m_] * rng.uniform(.5, 1.6) + f)); c.height[ix] = g * (1 - .5 * (np.abs(v[m_]) / w)) + .003 * np.sin(u[m_] * 1.3 + f)
    # ---- regions
    def fill(name, mid=None, ao=1.0): x, y, w, hh = R[name]; c.paint(x - 3, x + w + 3, y - 3, y + hh + 3, mid=I[mid or name], ao=ao); return x, y, w, hh
    fill("conc"); fill("floor", ao=.95); x, y, w, hh = fill("bitumen")
    for i in range(5): c.paint(x + i * w / 5, x + i * w / 5 + 1.5, y, y + hh, shade=.78, height=.004)
    x, y, w, hh = fill("roof")
    for i in range(5): c.paint(x + i * w / 5 + 2, x + i * w / 5 + 9, y, y + hh, shade=.80, height=.02)
    x, y, w, hh = fill("deck")                                                                  # weighbridge: concrete panels in a steel frame, wheel tracks
    for q in (0, 1): c.paint(x + (.10 + q * .55) * w, x + (.35 + q * .55) * w, y - 3, y + hh + 3, shade=.80)
    c.paint(x - 3, x + w + 3, y - 3, y + 5, mid=I["steel"], shade=.7, height=.004); c.paint(x - 3, x + 6, y - 3, y + hh + 3, mid=I["steel"], shade=.7, height=.004); c.paint(x + w - 6, x + w + 3, y - 3, y + hh + 3, mid=I["steel"], shade=.7, height=.004); c.paint(x, x + w, y + 5, y + 7, mid=I["gap"], height=-.01)
    x, y, w, hh = fill("apron"); [c.paint(*q, mid=I["joint"], height=-.006) for q in ((x + w / 2 - 1, x + w / 2 + 1, y, y + hh), (x, x + w, y + hh / 2 - 1, y + hh / 2 + 1))]
    x, y, w, hh = fill("panel")                                                                 # one 6.0 x 0.55 m door section
    for i in range(1, 6): c.paint(x, x + w, y + i * hh / 6 - .7, y + i * hh / 6 + .7, shade=.86, height=-.004)
    c.paint(x - 3, x + w + 3, y - 3, y + 2, shade=.42, height=-.01)
    x, y, w, hh = fill("in_panel", ao=.95); c.paint(x, x + w, y - 3, y + 2, shade=.5)
    for i in range(6): a_ = x + i * (w - 12) / 5; c.paint(a_, a_ + 12, y, y + hh, mid=I["in_steel"])
    x, y, w, hh = fill("stripes", "white"); sy, sx, Y, X = c.field(x - 3, x + w + 3, y - 3, y + hh + 3); c.mid[sy, sx] = np.where(((X + Y - x - y) // 43) % 2 < 1, I["red"], I["white"])
    x, y, w, hh = fill("grate")
    for i in range(48): c.paint(x + 3 + i * 7, x + 7 + i * 7, y + 6, y + hh - 6, mid=I["gap"], height=-.02)
    x, y, w, hh = fill("door", "dark"); px, py = w / 1.0, hh / 2.12
    c.paint(x + 12, x + w - 12, y + 1.0 * py, y + hh - 12, mid=I["pane"], height=-.01); c.paint(x + 12, x + w - 12, y + 9, y + .88 * py, shade=1.15); c.paint(x + w - 10, x + w - 5, y + .92 * py, y + 1.12 * py, mid=I["steel"], height=.03)
    fill("pane"); x, y, w, hh = fill("round", "steel"); c.disc(x + 21, y + 21, 19, mid=I["dark"]); c.disc(x + 21, y + 21, 6, mid=I["steel"])
    # loads of the open containers, seen from above
    def pieces(name, base, kinds, count, wl, sh=(.65, 1.15)):
        x, y, w, hh = fill(name, base); c.mul(x - 3, x + w + 3, y - 3, y + hh + 3, .45)
        for i in range(count):
            a_, b_ = rng.uniform(*wl[0]), rng.uniform(*wl[1]); cx, cy, t_ = x + rng.uniform(0, w), y + rng.uniform(0, hh), rng.uniform(0, np.pi); dx, dy = np.cos(t_) * b_ / 2, np.sin(t_) * b_ / 2
            if name == "l_card":                                                                # flattened boxes, not sticks
                sh_ = lambda X, Y, cx=cx, cy=cy, t_=t_, a_=a_, b_=b_: (np.abs((X - cx) * np.cos(t_) + (Y - cy) * np.sin(t_)) < b_ / 2) & (np.abs(-(X - cx) * np.sin(t_) + (Y - cy) * np.cos(t_)) < a_ / 2)
                c.shape(max(x - 3, cx - 40), min(x + w + 3, cx + 40), max(y - 3, cy - 40), min(y + hh + 3, cy + 40), sh_, mid=I[kinds[i % len(kinds)]], shade=rng.uniform(*sh), height=rng.uniform(.02, .09)); continue
            c.stroke((cx - dx, cy - dy), (cx + dx, cy + dy), a_, mid=I[kinds[i % len(kinds)]], shade=rng.uniform(*sh), clip=(x - 3, y - 3, w + 6, hh + 6), height=rng.uniform(.02, .09))
    pieces("l_wood", "l_wood", ("l_wood", "b2", "wood", "b9", "b7"), 420, ((3, 11), (30, 110))); pieces("l_metal", "grey", ("steel", "b7", "rust", "b8", "dark", "blue", "white"), 520, ((3, 14), (14, 80)), (.55, 1.1)); pieces("l_card", "card", ("card", "b2", "card", "b7"), 420, ((14, 34), (24, 52)), (.75, 1.2))
    # ---- signs
    for name, word in WORDS.items():
        x, y, w, hh = fill(name, "sign"); [c.paint(*q, mid=I["dark"]) for q in ((x - 3, x + w + 3, y - 3, y + 3), (x - 3, x + w + 3, y + hh - 3, y + hh + 3), (x - 3, x + 3, y, y + hh), (x + w - 3, x + w + 3, y, y + hh))]; lettering(c, R[name], word, "dark")
    x, y, w, hh = fill("speed", "white"); c.disc(x + 60, y + 60, 57, mid=I["red"]); c.disc(x + 60, y + 60, 45, mid=I["yellow"])
    for ox, seq in ((36, "1101101"), (68, "1111110")):                                          # "20" in seven bars: 2 = top, upper right, middle, lower left, bottom; 0 = all but the middle
        S = dict(t=(0, 22, 44, 50), ur=(16, 22, 25, 50), m=(0, 22, 22, 28), ll=(0, 6, 0, 25), b=(0, 22, 0, 6), ul=(0, 6, 25, 50), lr=(16, 22, 0, 25))
        for k_ in (("t", "ur", "m", "ll", "b") if ox == 36 else ("t", "ur", "ul", "ll", "lr", "b")): q = S[k_]; c.paint(x + ox + q[0], x + ox + q[1], y + 35 + q[2], y + 35 + q[3], mid=I["black"])
    for n_, (x, y, w, hh) in SWATCH.items(): c.paint(x - 2, x + w + 2, y - 2, y + hh + 2, mid=I[n_], ao=.95 if n_.startswith("in_") else 1)
    # ---- grain and weather
    g1, g2, g3 = atlas.noise(c, 5, 1.2), atlas.noise(c, 6, 30.0), atlas.noise(c, 7, 7.0)
    def grain(ids, a, b, d=0): q = np.isin(c.mid, [I[i] for i in ids]); c.shade[q] *= np.clip(1 + a * g1[q] + b * g2[q] + d * g3[q], .5, 1.5)
    grain(("conc", "plinth", "conc_", "apron", "deck"), .035, .05, .04); grain(("floor", "board", "in_conc_"), .03, .09, .07); grain(("bitumen",), .06, .07); grain(("clad", "roof", "panel"), .006, .02, .008); grain(("green", "blue", "rust", "yellow", "tank", "wood"), .02, .03, .05)
    pit = atlas.noise(c, 12, 2.0); q = np.isin(c.mid, (I["conc"], I["plinth"], I["apron"])) & (pit > 2.3); c.shade[q] *= .72; c.height[q] -= .003
    st = atlas.noise(c, 14, 3.0, 40.0); q = c.mid == I["board"]; c.shade[q] *= np.clip(1 - .13 * np.clip(st[q], 0, 3), .55, 1)
    import weathering
    keep = ("pane", "lamp", "sign", "dirt", "earth", "stone") + tuple(GRASS) + tuple(BITS) + tuple("in_" + n for n in INN)
    w = weathering.Weather(c, clean=[I[i] for i in keep], steel=(I["dark"], I["steel"], I["roof"], I["roof_"], I["seam"], I["bitumen"]))
    w.grime(.04); w.fade((I["clad"], I["yellow"], I["green"])); w.wash((I["clad"],))
    for name in ("clad", "rib"):
        y0, n, h, t = BANDS[name]; k = n / h; w.plinth(0, W, y0, y0 + .5 * k, (I["plinth"],), ppm=k); w.splash(0, W, y0 + .5 * k, y0 + 1.8 * k, (I["clad"],), amount=.20, fall=.22, specks=.14, ppm=k)
    x, y, ww, hh = R["conc"]; w.runs(x, x + ww, y, y + hh, (I["conc"],), .35, fall=170, lo=-.2, hi=1.4)
    c.pad(); return c


def shaped(c, e):
    """Night light with a shape: scallops down the hall's walls, pools on its floor, the doorway's light on the apron."""
    def px(x0, x1, y0, y1): Y, X = np.mgrid[y0:y1, x0:x1] + .5; return slice(y0, y1), slice(x0, x1), Y, X
    y0, n, h, t = BANDS["inner"]; sy, sx, Y, X = px(0, SIZE, y0 - 4, y0 + n + 4); z = (Y - y0) / n * h; u = X / SIZE * t
    e[sy, sx] *= (.38 + .85 * np.exp(-((z - 4.6) / 2.2) ** 2) * (.72 + .28 * np.cos(2 * np.pi * u / 4)))[..., None]
    x, y, w, hh = R["floor"]; sy, sx, Y, X = px(x - 3, x + w + 3, y - 3, y + hh + 3); e[sy, sx] *= (.42 + .8 * np.exp(-(((x + w - X) / w) ** 2 + ((y + hh - Y) / hh) ** 2) / .42))[..., None]
    x, y, w, hh = R["apron"]; sy, sx, Y, X = px(x - 3, x + w + 3, y - 3, y + hh + 3); d = np.clip((y + hh - Y) / hh, 0, 1); a = np.abs((X - x) / w - .5) * 2
    side = np.clip((.70 + .28 * d - a) / (.06 + .34 * d), 0, 1); side = side * side * (3 - 2 * side); g = side * (1 - d) ** 1.6 * 96
    e[sy, sx] = np.where(g > 8, g, 0)[..., None] * np.array((1, .84, .58)); return e


def export(out):
    import glazing
    c = paint(); path = os.path.join(out, ASSET); cav = atlas.cavity(c, 1.5, .012)
    rough = {i: (max(.8, ROUGH.get(n[3:], .8)) if n.startswith("in_") else ROUGH.get(n, .75), METAL.get(n, 0)) for n, i in ID.items()}
    atlas.save(atlas.orm(c, rough, .03 * atlas.noise(c, 13, 20), .5 * cav), path + "_orm.png")
    gl = (ID["pane"],); atlas.save(atlas.normal_map(c, flat_ids=gl), path + "_normal.png")
    lut = np.zeros((256, 3), np.float32)
    for n, i in ID.items(): lut[i] = COL[n]
    mask = atlas.coverage(c, gl); alb = atlas.albedo(c, lut, .25 * cav); atlas.save(glazing.rooms(mask >= .5, alb), path + "_albedo_%s.png" % DEFAULT_VARIANT)
    e = glazing.night_rooms(mask > 0, atlas.emission(c, gl)); tab = {ID["sign"]: (120, 110, 90), ID["lamp"]: (255, 232, 188), ID["in_tube"]: (255, 240, 205)}
    for n in INNER:
        if n != "in_tube": tab[ID[n]] = tuple(np.array(COL[n], float) * np.array((.44, .42, .36)))
    e = np.asarray(e + shaped(c, atlas.emission_colours(c, tab)), np.float32).copy(); y0, n = BANDS["in_waste"][:2]; e[y0 - 4:y0 + n + 4] = np.asarray(alb, np.float32)[y0 - 4:y0 + n + 4] * np.array((.40, .38, .32), np.float32)      # the heap under the hall's lamps; the same waste outdoors stays dark
    atlas.save(np.clip(e, 0, 255), path + "_emission.png")


if __name__ == "__main__": export(os.path.join(HERE, "export"))
