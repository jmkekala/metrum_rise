# SPDX-License-Identifier: GPL-2.0-only

"""Atlas layout and artwork for katuvarikko. 2048 px; bands wrap in U, each with its own metres per tile."""
import os, sys
import numpy as np
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, os.path.join(HERE, "..", "scripts"))
import atlas
ASSET, SIZE = "katuvarikko", 2048
VARIANTS, DEFAULT_VARIANT = ("grey",), "grey"
# band: first row, rows, metres of height from the ground, metres per tile
BANDS = {"clad": (4, 420, 6.4, 8.0), "rib": (432, 200, 6.4, 8.0), "brick": (640, 480, 3.4, 5.7), "inner": (1128, 264, 6.4, 8.0)}
R = {"conc": (4, 1404, 620, 310), "sand": (632, 1404, 310, 310), "floor": (950, 1404, 310, 310), "roof": (1268, 1404, 310, 310), "bitumen": (1586, 1404, 200, 310),
     "ply": (1794, 1404, 250, 310),
     "panel": (4, 1726, 1024, 128), "in_panel": (4, 1862, 1024, 60), "stripes": (4, 1930, 512, 50), "grate": (524, 1930, 504, 50), "bristle": (4, 1988, 512, 56), "in_bristle": (524, 1988, 504, 56),
     "door": (1036, 1726, 150, 318), "pane": (1194, 1726, 200, 200), "pegboard": (1402, 1726, 330, 200), "round": (1194, 1934, 110, 110), "apron": (1740, 1726, 300, 310)}
BASE = ("white", "sign", "orange", "dark", "steel", "conc_", "wood", "black", "seam", "clad_", "soffit", "lamp", "drum", "roof_")
INN = ("white", "orange", "dark", "steel", "conc_", "wood", "black", "drum", "ceil", "tube", "clad_")
SW = BASE + tuple("in_" + n for n in INN)
SWATCH = {n: (1402 + 46 * (i % 7), 1934 + 28 * (i // 7), 42, 24) for i, n in enumerate(SW)}
EXTRA = ("clad", "brick", "mortar", "conc", "joint", "sand", "floor", "roof", "bitumen", "pane", "panel", "in_panel", "inner", "ply", "peg", "grate", "gap", "bristle", "in_bristle", "plinth", "teal")
ID = {n: i for i, n in enumerate(SW + EXTRA)}
C0 = dict(white=(222, 222, 216), sign=(236, 235, 228), orange=(212, 92, 28), dark=(56, 60, 63), steel=(152, 156, 158), conc_=(158, 155, 148), wood=(150, 116, 78), black=(34, 35, 36),
          seam=(74, 79, 83), clad_=(196, 199, 196), soffit=(204, 204, 198), lamp=(250, 240, 215), drum=(70, 88, 104), roof_=(80, 85, 89), ceil=(208, 208, 202), tube=(250, 246, 232),
          clad=(196, 199, 196), brick=(124, 70, 53), mortar=(150, 140, 128), conc=(160, 157, 150), joint=(112, 110, 105), sand=(150, 130, 101), floor=(172, 169, 162), roof=(80, 85, 89),
          bitumen=(84, 85, 85), pane=(54, 58, 61), panel=(182, 186, 185), in_panel=(196, 198, 194), inner=(232, 231, 225), ply=(196, 170, 130), peg=(168, 138, 98), grate=(120, 123, 124), gap=(20, 21, 22),
          bristle=(168, 132, 58), in_bristle=(168, 132, 58), plinth=(146, 143, 136), teal=(60, 70, 74))
COL = {n: C0.get(n, C0.get(n.replace("in_", ""))) for n in ID}
ROUGH = dict(pane=.08, dark=.5, steel=.45, clad=.5, clad_=.5, orange=.5, brick=.88, mortar=.94, panel=.5, conc=.88, plinth=.88, sand=.97, floor=.9, bitumen=.95, roof=.5, roof_=.5, seam=.5, lamp=.4, sign=.5, black=.7, wood=.8, grate=.5)
METAL = dict(steel=.15, grate=.3)                                   # mostly painted or dull: more would mirror the sky blue
INNER = ("in_panel", "inner", "ply", "peg", "in_bristle", "floor") + tuple("in_" + n for n in INN)


def paint():
    c = atlas.Canvas(SIZE, 2, 256.0); h_ = atlas.hash_unit; I = ID; W = SIZE
    # ---- plain sheet; its ribs are real geometry near by. Concrete plinth at the foot, a row of screws at each rail
    for name in ("clad", "rib"):
        y0, n, h, t = BANDS[name]; k = n / h; m = W / t
        c.paint(0, W, y0 - 4, y0 + n + 4, mid=I["clad"])
        for i in range(8): c.paint(i * m, (i + 1) * m, y0 - 4, y0 + n + 4, shade=.975 + .05 * float(h_(i, 3)))
        c.paint(0, W, y0 - 4, y0 + .36 * k, mid=I["plinth"], shade=1)
        for i in range(4): c.paint(i * 2 * m, i * 2 * m + 2.5, y0 - 4, y0 + .36 * k, mid=I["joint"], height=-.006)
        if name == "rib":
            sy, sx, Y, X = c.field(0, W, y0 + .36 * k, y0 + n + 4); p = (X / m / .2 + .5) % 1.0; d = np.abs(p - .5) * .2
            c.height[sy, sx] = np.clip((.05 - d) / .02, 0, 1) * .03
            c.shade[sy, sx] *= 1 - .20 * np.exp(-((d - .055) / .012) ** 2)
        else:
            for z in (.55, 2.0, 3.5, 5.0):
                for i in range(40): c.disc((i * .2 + .1) * m, y0 + z * k, 1.6, mid=I["steel"], shade=.7)
    # ---- brick
    y0, n, h, t = BANDS["brick"]; bw = W / 20; rows = 40; bh = n / rows
    c.paint(0, W, y0 - 4, y0 + n + 4, mid=I["mortar"], height=-.006)
    for r in range(rows):
        for i in range(-1, 21):
            x = i * bw + (bw / 2 if r % 2 else 0); u = float(h_(r, i % 20, 7)); v = float(h_(r, i % 20, 9)); a, b = max(0, x + 2), min(W, x + bw - 2); y = y0 + r * bh
            if b > a: c.paint(a, b, y + .9, y + bh - .9, mid=I["brick"], shade=(.80 + .34 * u) * (.72 if v > .93 else 1), height=0)
    c.paint(0, W, y0 - 4, y0 + 3.5 * bh, mid=I["plinth"], shade=1, height=.004)
    # ---- inside: painted boarding to 2.4 m, white sheet above with a joint every 1.2 m
    y0, n, h, t = BANDS["inner"]; k = n / h; m = W / t
    c.paint(0, W, y0 - 4, y0 + n + 4, mid=I["inner"]); c.paint(0, W, y0 - 4, y0 + 2.4 * k, mid=I["ply"], shade=1)
    for i in range(8): c.paint(i * m, i * m + 2, y0 - 4, y0 + n + 4, shade=.72, height=-.004); c.paint(i * m + 2, (i + 1) * m, y0 - 4, y0 + 2.4 * k, shade=.94 + .1 * float(h_(i, 21)))
    c.paint(0, W, y0 + 2.36 * k, y0 + 2.42 * k, mid=I["in_wood"], shade=.8, height=.02); c.paint(0, W, y0 - 4, y0 + .22 * k, mid=I["in_conc_"], shade=.8)
    c.ao[c.sl(0, W, y0 - 4, y0 + n + 4)] = .95
    # ---- regions
    def fill(name, mid=None, ao=1.0): x, y, w, hh = R[name]; c.paint(x - 3, x + w + 3, y - 3, y + hh + 3, mid=I[mid or name], ao=ao); return x, y, w, hh
    fill("conc"); fill("sand"); fill("floor", ao=.95); x, y, w, hh = fill("bitumen")
    for i in range(5): c.paint(x + i * w / 5, x + i * w / 5 + 1.5, y, y + hh, shade=.78, height=.004)
    x, y, w, hh = fill("roof")
    for i in range(5): c.paint(x + i * w / 5 + 2, x + i * w / 5 + 9, y, y + hh, shade=.80, height=.02)          # seams, for the far tiers
    fill("ply", ao=.95)
    x, y, w, hh = fill("panel")                                                                              # one 4.0 x 0.5 m door section
    for i in range(1, 8): c.paint(x, x + w, y + i * hh / 8 - 1, y + i * hh / 8 + 1, shade=.86, height=-.004)
    c.paint(x - 3, x + w + 3, y - 3, y + 3, shade=.42, height=-.01); c.paint(x - 3, x + w + 3, y + hh - 1.5, y + hh + 3, shade=1.08)
    for i in range(5): a = x + i * (w - 16) / 4; c.paint(a, a + 1.5, y, y + hh, shade=.88); c.paint(a + 14.5, a + 16, y, y + hh, shade=.88)
    x, y, w, hh = fill("in_panel", ao=.95); c.paint(x, x + w, y - 3, y + 2, shade=.5)
    for i in range(5): a = x + i * (w - 22) / 4; c.paint(a, a + 22, y, y + hh, mid=I["in_steel"])
    x, y, w, hh = fill("stripes", "white")
    sy, sx, Y, X = c.field(x - 3, x + w + 3, y - 3, y + hh + 3); c.mid[sy, sx] = np.where(((X + Y - x - y) // 64) % 2 < 1, I["orange"], I["white"])
    x, y, w, hh = fill("grate")
    for i in range(72): c.paint(x + 3 + i * 7, x + 7 + i * 7, y + 7, y + hh - 7, mid=I["gap"], height=-.02)
    for nme in ("bristle", "in_bristle"):
        x, y, w, hh = fill(nme, ao=.7 if nme != "bristle" else .85)
        for i in range(w // 2): c.paint(x + i * 2, x + i * 2 + 2, y - 3, y + hh + 3, shade=.55 + .75 * float(h_(i, 31)))
        c.mul(x, x + w, y + hh * .7, y + hh + 3, .7)
    x, y, w, hh = fill("door", "dark"); px, py = w / 1.0, hh / 2.12                                             # office door: glass over a solid foot
    c.paint(x + 12, x + w - 12, y + .72 * py, y + hh - 14, mid=I["pane"], height=-.01); c.paint(x + 12, x + w - 12, y + 10, y + .62 * py, shade=1.15)
    c.paint(x + w - 11, x + w - 5, y + .95 * py, y + 1.2 * py, mid=I["steel"], height=.03); c.paint(x + 4, x + w - 4, y + 2, y + .12 * py, mid=I["steel"], shade=.8)
    x, y, w, hh = fill("apron", "conc"); [c.paint(*q, mid=I["joint"], height=-.006) for q in ((x + w / 2 - 1, x + w / 2 + 1, y, y + hh), (x, x + w, y + hh / 2 - 1, y + hh / 2 + 1))]
    fill("pane"); x, y, w, hh = fill("pegboard", "peg", .95)
    for i in range(33):
        for j in range(20): c.paint(x + 4 + i * 10, x + 6 + i * 10, y + 4 + j * 10, y + 6 + j * 10, shade=.45)
    x, y, w, hh = fill("round", "steel"); c.disc(x + 55, y + 55, 52, mid=I["dark"]); c.disc(x + 55, y + 55, 14, mid=I["steel"])
    for i in range(5): c.disc(x + 55, y + 55, 22 + i * 7, mid=I["steel"], shade=.7, inner=20 + i * 7)
    for n_, (x, y, w, hh) in SWATCH.items(): c.paint(x - 2, x + w + 2, y - 2, y + hh + 2, mid=I[n_], ao=.95 if n_.startswith("in_") else 1)
    # ---- grain and weather
    g1, g2, g3 = atlas.noise(c, 5, 1.2), atlas.noise(c, 6, 30.0), atlas.noise(c, 7, 7.0)
    def grain(ids, a, b, d=0):
        q = np.isin(c.mid, [I[i] for i in ids]); c.shade[q] *= np.clip(1 + a * g1[q] + b * g2[q] + d * g3[q], .5, 1.5)
    grain(("brick", "mortar"), .05, .04, .03); grain(("conc", "plinth", "conc_"), .035, .05, .035); grain(("sand",), .13, .05, .05); grain(("floor",), .02, .07, .04); grain(("bitumen",), .06, .07); grain(("clad", "roof", "panel"), .006, .015, .006)
    q = c.mid == I["sand"]; c.height[q] += .004 * g1[q]
    pit = atlas.noise(c, 12, 2.0); q = np.isin(c.mid, (I["conc"], I["plinth"])) & (pit > 2.3); c.shade[q] *= .72; c.height[q] -= .003
    st = atlas.noise(c, 8, 14.0, .8); q = np.isin(c.mid, (I["ply"], I["wood"], I["in_wood"], I["peg"])); c.shade[q] *= np.clip(1 + .06 * st[q], .7, 1.3)
    import weathering
    w = weathering.Weather(c, clean=[I[i] for i in ("pane", "lamp", "sign") + tuple("in_" + n for n in INN)], steel=(I["dark"], I["steel"], I["roof"], I["roof_"], I["seam"], I["bitumen"]))
    w.grime(.035); w.fade((I["clad"], I["brick"], I["orange"])); w.wash((I["clad"],))
    for name in ("clad", "rib"):
        y0, n, h, t = BANDS[name]; k = n / h
        w.plinth(0, W, y0, y0 + .36 * k, (I["plinth"],), ppm=k); w.splash(0, W, y0 + .36 * k, y0 + 1.5 * k, (I["clad"],), amount=.20, fall=.22, specks=.14, ppm=k)
    y0, n, h, t = BANDS["brick"]; w.plinth(0, W, y0, y0 + 3.5 * n / rows, (I["plinth"],), ppm=n / h); w.splash(0, W, y0 + 3.5 * n / rows, y0 + 1.2 * n / h, (I["brick"], I["mortar"]), ppm=n / h)
    x, y, ww, hh = R["conc"]; w.runs(x, x + ww, y, y + hh, (I["conc"],), .35, fall=170, lo=-.2, hi=1.4)
    c.pad(); return c


def shaped(c, e):
    """Night light with a shape: scallops down the walls, pools on the floor, the doorway's light on the apron."""
    def px(x0, x1, y0, y1): Y, X = np.mgrid[y0:y1, x0:x1] + .5; return slice(y0, y1), slice(x0, x1), Y, X
    y0, n, h, t = BANDS["inner"]; sy, sx, Y, X = px(0, SIZE, y0 - 4, y0 + n + 4); z = (Y - y0) / n * h; u = X / SIZE * t
    e[sy, sx] *= (.42 + .85 * np.exp(-((z - 3.3) / 1.7) ** 2) * (.72 + .28 * np.cos(2 * np.pi * u / 4)))[..., None]
    x, y, w, hh = R["floor"]; sy, sx, Y, X = px(x - 3, x + w + 3, y - 3, y + hh + 3)              # mirrored on the floor: a pool where u = v = 1
    e[sy, sx] *= (.42 + .85 * np.exp(-(((x + w - X) / w) ** 2 + ((y + hh - Y) / hh) ** 2) / .42))[..., None]
    x, y, w, hh = R["apron"]; sy, sx, Y, X = px(x - 3, x + w + 3, y - 3, y + hh + 3); d = np.clip((y + hh - Y) / hh, 0, 1); a = np.abs((X - x) / w - .5) * 2
    side = np.clip((.70 + .28 * d - a) / (.06 + .34 * d), 0, 1); side = side * side * (3 - 2 * side); g = side * (1 - d) ** 1.6 * 96
    e[sy, sx] = np.where(g > 8, g, 0)[..., None] * np.array((1, .84, .58))                              # never a dim grey: that would read as glass
    return e


def export(out):
    import glazing
    c = paint(); path = os.path.join(out, ASSET); cav = atlas.cavity(c, 1.5, .012)
    rough = {i: (max(.8, ROUGH.get(n[3:], .8)) if n.startswith("in_") else ROUGH.get(n, .7), METAL.get(n, 0)) for n, i in ID.items()}
    atlas.save(atlas.orm(c, rough, .03 * atlas.noise(c, 13, 20), .5 * cav), path + "_orm.png")
    gl = (ID["pane"],); atlas.save(atlas.normal_map(c, flat_ids=gl), path + "_normal.png")
    lut = np.zeros((256, 3), np.float32)
    for n, i in ID.items(): lut[i] = COL[n]
    mask = atlas.coverage(c, gl); alb = atlas.albedo(c, lut, .25 * cav)
    atlas.save(glazing.rooms(mask >= .5, alb), path + "_albedo_%s.png" % DEFAULT_VARIANT)
    e = glazing.night_rooms(mask > 0, atlas.emission(c, gl)); tab = {ID["sign"]: (150, 138, 112), ID["lamp"]: (255, 232, 188), ID["in_tube"]: (255, 240, 205)}
    for n in INNER:
        if n != "in_tube": q = np.array(COL[n], float); q = (q + .45 * (q.mean() - q) * (n in ("ply", "peg", "in_wood"))) * np.array((.44, .42, .36)); tab[ID[n]] = tuple(q)
    e = e + shaped(c, atlas.emission_colours(c, tab))
    atlas.save(np.clip(e, 0, 255), path + "_emission.png")


if __name__ == "__main__": export(os.path.join(HERE, "export"))
