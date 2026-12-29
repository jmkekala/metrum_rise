# SPDX-License-Identifier: GPL-2.0-only

"""Atlas layout and artwork for autopesu. 2048 px; bands wrap in U, each with its own metres per tile."""
import os, sys
import numpy as np
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, os.path.join(HERE, "..", "scripts"))
import atlas
ASSET, SIZE = "autopesu", 2048
VARIANTS, DEFAULT_VARIANT = ("plum",), "plum"
# band: first row, rows, metres of height from the ground, metres per tile
BANDS = {"clad": (4, 400, 5.0, 8.0), "rib": (412, 200, 3.4, 8.0), "inner": (620, 380, 4.6, 8.0)}
R = {"floor": (4, 1010, 700, 336), "apron": (712, 1010, 330, 336), "conc": (1050, 1010, 330, 336), "roof": (1388, 1010, 330, 336), "pane": (1726, 1010, 318, 336),
     "grate": (4, 1356, 700, 44), "in_strip": (4, 1408, 700, 120), "stripes": (4, 1536, 512, 50), "curtain": (4, 1594, 400, 200), "mat": (412, 1594, 200, 200),
     "pay": (712, 1356, 170, 340), "vac": (890, 1356, 170, 340), "board": (1068, 1356, 300, 340), "door": (1376, 1356, 160, 340), "in_panel": (1544, 1356, 500, 200), "lights": (1544, 1564, 100, 200)}
BASE = ("white", "plum", "apricot", "dark", "steel", "conc_", "black", "clad_", "soffit", "lamp", "roof_", "glow", "red", "green")
INN = ("white", "plum", "apricot", "dark", "steel", "conc_", "black", "ceil", "tube", "clad_", "red", "green", "hose")
SW = BASE + tuple("in_" + n for n in INN)
SWATCH = {n: (4 + 50 * (i % 14), 1810 + 32 * (i // 14), 44, 26) for i, n in enumerate(SW)}
EXTRA = ("clad", "joint", "rib", "plinth", "inner", "in_joint", "floor", "wet", "conc", "damp", "crack", "roof", "pane", "grate", "gap", "strip_a", "strip_b", "in_curtain", "mat", "screen", "slot", "paper")
ID = {n: i for i, n in enumerate(SW + EXTRA)}
PLUM, APR = (112, 40, 80), (236, 158, 62)
C0 = dict(white=(224, 223, 217), plum=PLUM, apricot=APR, dark=(58, 56, 60), steel=(156, 158, 158), conc_=(158, 155, 148), black=(32, 32, 34), clad_=(206, 205, 198), soffit=(204, 203, 197), lamp=(250, 240, 215),
          roof_=(84, 84, 86), glow=(244, 238, 226), red=(176, 40, 34), green=(52, 140, 78), ceil=(214, 216, 212), tube=(244, 250, 252), hose=(40, 42, 46),
          clad=(206, 205, 198), joint=(120, 119, 116), rib=(82, 80, 86), plinth=(146, 143, 136), inner=(226, 229, 227), in_joint=(150, 156, 156), floor=(134, 136, 133), wet=(134, 136, 133), conc=(162, 159, 151), damp=(162, 159, 151),
          crack=(104, 102, 98), roof=(88, 88, 88), pane=(52, 58, 60), grate=(112, 116, 116), gap=(18, 19, 20), strip_a=(132, 44, 92), strip_b=(236, 164, 74), in_curtain=(206, 214, 210), mat=(38, 38, 40), screen=(30, 52, 60), slot=(24, 24, 26), paper=(232, 230, 222))
COL = {n: C0.get(n, C0.get(n.replace("in_", ""))) for n in ID}
ROUGH = dict(pane=.08, dark=.5, steel=.42, clad=.5, clad_=.5, rib=.55, plum=.42, apricot=.45, joint=.7, conc=.88, damp=.5, crack=.9, plinth=.88, roof=.95, roof_=.5, lamp=.4, glow=.4, black=.7, grate=.45, mat=.9, screen=.12, slot=.6, paper=.6,
             floor=.88, wet=.62, inner=.42, in_joint=.6, strip_a=.85, strip_b=.85, in_curtain=.45)
METAL = dict(steel=.15, grate=.3)
INNER = ("in_panel", "inner", "in_joint", "floor", "wet", "strip_a", "strip_b", "in_curtain") + tuple("in_" + n for n in INN)
INNER = tuple(n for n in INNER if n in ID)


def paint():
    c = atlas.Canvas(SIZE, 2, 256.0); h_ = atlas.hash_unit; I = ID; W = SIZE
    g1, g2, g3 = atlas.noise(c, 5, 1.2), atlas.noise(c, 6, 30.0), atlas.noise(c, 7, 7.0)
    # ---- smooth sandwich panels: a joint every metre of height and every four metres along; screws beside the uprights
    y0, n, h, t = BANDS["clad"]; k = n / h; m = W / t
    c.paint(0, W, y0 - 4, y0 + n + 4, mid=I["clad"])
    for r in range(5):
        for i in range(2): c.paint(i * 4 * m, (i + 1) * 4 * m, y0 + r * k, y0 + (r + 1) * k, shade=.965 + .06 * float(h_(i, r, 3)))
        for q in (.25, .5, .75): c.paint(0, W, y0 + (r + q) * k - .6, y0 + (r + q) * k + .6, shade=.955, height=-.002)
        c.paint(0, W, y0 + r * k - 1.2, y0 + r * k + 1.2, mid=I["joint"], height=-.012)
    for i in range(2):
        c.paint(i * 4 * m, i * 4 * m + 3, y0 - 4, y0 + n + 4, mid=I["joint"], height=-.012); c.paint(i * 4 * m + 3, i * 4 * m + 9, y0 - 4, y0 + n + 4, shade=1.03, height=.004)
        for z in range(10): c.disc(i * 4 * m + 6, y0 + (z * .5 + .25) * k, 1.5, mid=I["steel"], shade=.7)
    c.paint(0, W, y0 - 4, y0 + .3 * k, mid=I["plinth"], shade=1, height=0)
    for i in range(4): c.paint(i * 2 * m, i * 2 * m + 2, y0 - 4, y0 + .3 * k, mid=I["joint"], height=-.006)
    # ---- dark corrugated sheet of the machine room
    y0, n, h, t = BANDS["rib"]; k = n / h; c.paint(0, W, y0 - 4, y0 + n + 4, mid=I["rib"])
    sy, sx, Y, X = c.field(0, W, y0 + .3 * k, y0 + n + 4); p = (X / m / .125 + .5) % 1.0; d = np.abs(p - .5) * .125
    c.height[sy, sx] = np.clip((.036 - d) / .016, 0, 1) * .025; c.shade[sy, sx] *= 1.05 - .30 * np.exp(-((d - .038) / .010) ** 2)
    c.paint(0, W, y0 - 4, y0 + .3 * k, mid=I["plinth"], shade=1)
    # ---- inside: white wet-room panels, a joint every metre, a grey rail at hip height, damp grime along the foot
    y0, n, h, t = BANDS["inner"]; k = n / h
    c.paint(0, W, y0 - 4, y0 + n + 4, mid=I["inner"], ao=.95)
    for i in range(8): c.paint(i * m, (i + 1) * m, y0 - 4, y0 + n + 4, shade=.97 + .05 * float(h_(i, 21))); c.paint(i * m, i * m + 2, y0 - 4, y0 + n + 4, mid=I["in_joint"], height=-.004)
    c.paint(0, W, y0 + 2.4 * k, y0 + 2.4 * k + 1.6, mid=I["in_joint"], height=-.004)
    c.paint(0, W, y0 + .92 * k, y0 + 1.0 * k, mid=I["in_plum"], height=.01)
    sy, sx, Y, X = c.field(0, W, y0 - 4, y0 + n + 4); z = (Y - y0) / k
    c.shade[sy, sx] *= 1 - np.clip(.30 * np.exp(-z / .35) + .10 * np.exp(-z / 1.3) * np.clip(.6 + .7 * g3[sy, sx], 0, 1.6), 0, .5)
    # ---- regions
    def fill(name, mid=None, ao=1.0): x, y, w, hh = R[name]; c.paint(x - 3, x + w + 3, y - 3, y + hh + 3, mid=I[mid or name], ao=ao); return x, y, w, hh
    x, y, w, hh = fill("floor", ao=.95); sy, sx, Y, X = c.field(x - 3, x + w + 3, y - 3, y + hh + 3)     # V from the west wall to the east, U from the door inwards
    v = (Y - y) / hh; pool = .75 * g2[sy, sx] + .45 * g3[sy, sx] + 1.3 * np.exp(-((v - .5) / .20) ** 2) - .35                 # it runs to the drain
    c.mid[sy, sx] = np.where(pool > .15, I["wet"], I["floor"]); c.shade[sy, sx] = 1.04 - .26 * atlas.smoothstep(-.45, .75, pool)
    for i in range(1, 4): c.paint(x + i * w / 4 - .8, x + i * w / 4 + .8, y, y + hh, shade=.7, height=-.004)
    for q in (.33, .67): sy, sx, Y, X = c.field(x, x + w, y + (q - .05) * hh, y + (q + .05) * hh); c.shade[sy, sx] *= .90 + .05 * np.sin(X / 9)      # tyre lanes
    x, y, w, hh = fill("apron", "conc"); sy, sx, Y, X = c.field(x, x + w, y, y + hh)                   # V to the door, wet lanes carried out by the wheels
    u, v = (X - x) / w, (Y - y) / hh; a = np.minimum(np.abs(u - .30), np.abs(u - .70)) / .10
    lane = np.clip(1.15 - a, 0, 1) * np.clip(v * 1.4 - .15, 0, 1) + np.clip((v - .78) / .2, 0, 1) + .28 * g3[sy, sx] + .18 * g2[sy, sx]
    c.mid[sy, sx] = np.where(lane > .55, I["damp"], I["conc"]); c.shade[sy, sx] *= 1 - .27 * atlas.smoothstep(.15, .95, lane)
    for q in ((x + w / 2 - 1, x + w / 2 + 1, y, y + hh), (x, x + w, y + hh / 2 - 1, y + hh / 2 + 1)): c.paint(*q, mid=I["crack"], height=-.006)
    fill("conc"); x, y, w, hh = fill("roof")
    for i in range(1, 5): c.paint(x + i * w / 5, x + i * w / 5 + 1.5, y, y + hh, shade=.8, height=.004)
    fill("pane")
    x, y, w, hh = fill("grate")
    for i in range(50): c.paint(x + 3 + i * 14, x + 11 + i * 14, y + 6, y + hh - 6, mid=I["gap"], height=-.02)
    x, y, w, hh = R["in_strip"]                                                                               # brush: hanging strips, two plum to one apricot
    for i in range(-1, w // 5 + 2):
        c.paint(max(x - 3, x + i * 5), min(x + w + 3, x + i * 5 + 5), y - 3, y + hh + 3, mid=I["strip_b" if i % 6 == 2 else "strip_a"], shade=.62 + .6 * float(h_(i, 31)), ao=.85)
        c.paint(max(x - 3, x + i * 5), min(x + w + 3, x + i * 5 + 1), y - 3, y + hh + 3, shade=.5, height=-.01)
    x, y, w, hh = fill("stripes", "dark"); sy, sx, Y, X = c.field(x - 3, x + w + 3, y - 3, y + hh + 3); c.mid[sy, sx] = np.where(((X + Y - x - y) // 64) % 2 < 1, I["apricot"], I["dark"])
    x, y, w, hh = fill("curtain", "in_curtain", .95)
    for i in range(1, 8): c.paint(x + i * w / 8 - .5, x + i * w / 8 + .5, y, y + hh, shade=.95)
    c.paint(x - 3, x + 12, y - 3, y + hh + 3, mid=I["in_plum"]); c.paint(x + w - 12, x + w + 3, y - 3, y + hh + 3, mid=I["in_plum"])
    x, y, w, hh = fill("mat")
    for i in range(14): c.paint(x + 6 + i * 14, x + 14 + i * 14, y + 6, y + hh - 6, shade=1.35, height=.004)
    x, y, w, hh = fill("pay", "steel"); c.paint(x + 12, x + w - 12, y + 200, y + 316, mid=I["dark"], height=.004); c.paint(x + 22, x + w - 22, y + 222, y + 306, mid=I["screen"])     # screen, keys, card and paper slots
    for i, f in enumerate((.85, .6, .72)): c.paint(x + 32, x + 32 + f * 100, y + 286 - i * 20, y + 294 - i * 20, mid=I["paper"], shade=.8)
    for i in range(3):
        for j in range(4): c.paint(x + 24 + i * 19, x + 38 + i * 19, y + 120 + j * 17, y + 132 + j * 17, mid=I["paper"], height=.006)
    c.paint(x + 96, x + w - 18, y + 168, y + 178, mid=I["slot"], height=-.02); c.paint(x + 96, x + w - 18, y + 124, y + 150, mid=I["dark"]); c.paint(x + 100, x + w - 22, y + 134, y + 138, mid=I["slot"], height=-.02)
    c.paint(x + 12, x + w - 12, y + 30, y + 34, shade=.7); c.disc(x + w - 24, y + 60, 5, mid=I["dark"])
    x, y, w, hh = fill("vac", "steel"); c.paint(x + 14, x + w - 14, y + 210, y + 320, mid=I["plum"]); c.disc(x + 60, y + 265, 32, mid=I["paper"]); c.disc(x + 60, y + 265, 27, mid=I["dark"]); c.disc(x + 60, y + 265, 22, mid=I["paper"])
    for i in range(3): c.disc(x + 128, y + 245 + i * 22, 7, mid=I["apricot" if i == 1 else "paper"])
    c.paint(x + 30, x + 100, y + 150, y + 158, mid=I["slot"], height=-.02); c.paint(x + 14, x + w - 14, y + 16, y + 130, shade=.93, height=-.004); c.disc(x + w - 30, y + 76, 5, mid=I["dark"])
    x, y, w, hh = fill("board", "paper"); c.paint(x, x + w, y + hh - 62, y + hh + 3, mid=I["plum"])                        # the wash programmes: a car under one, two or three drops
    for r in range(3):
        yy = y + 14 + r * 86; c.paint(x + 12, x + w - 12, yy, yy + 74, mid=I["apricot" if r == 2 else "clad_"]); c.disc(x + 48, yy + 37, 24, mid=I["plum"])
        for q in range(3 - r): c.paint(x + 40 - 7 * (2 - r) + q * 14, x + 46 - 7 * (2 - r) + q * 14, yy + 25, yy + 49, mid=I["paper"])
        for q, f in enumerate((.9, .65)): c.paint(x + 88, x + 88 + f * 130, yy + 44 - q * 22, yy + 54 - q * 22, mid=I["dark"])
        c.paint(x + 240, x + 276, yy + 24, yy + 50, mid=I["dark"])
    for q in range(3): c.disc(x + 60 + q * 90, y + hh - 32, 13, mid=I["apricot"]); 
    x, y, w, hh = fill("door", "rib"); px, py = w / .95, hh / 2.1; c.paint(x + 10, x + w - 10, y + 12, y + hh - 12, shade=1.12); c.paint(x + w - 24, x + w - 14, y + .98 * py, y + 1.06 * py, mid=I["steel"], height=.03)
    c.paint(x + 20, x + 62, y + 1.45 * py, y + 1.7 * py, mid=I["apricot"]); c.paint(x + 10, x + w - 10, y + 12, y + .2 * py, mid=I["steel"], shade=.8)
    x, y, w, hh = fill("in_panel", "in_white", .95); c.paint(x, x + w, y + hh * .30, y + hh * .70, mid=I["in_plum"]); c.paint(x, x + w, y + hh * .22, y + hh * .27, mid=I["in_apricot"])   # the gantry's cover
    x, y, w, hh = fill("lights", "in_black", .95); c.disc(x + 50, y + 150, 34, mid=I["in_red"]); c.disc(x + 50, y + 50, 34, mid=I["in_green"])
    for n_, (x, y, w, hh) in SWATCH.items(): c.paint(x - 2, x + w + 2, y - 2, y + hh + 2, mid=I[n_], ao=.95 if n_.startswith("in_") else 1)
    # ---- grain and weather
    def grain(ids, a, b, d=0):
        q = np.isin(c.mid, [I[i] for i in ids]); c.shade[q] *= np.clip(1 + a * g1[q] + b * g2[q] + d * g3[q], .5, 1.5)
    grain(("conc", "damp", "plinth", "conc_"), .035, .05, .035); grain(("floor", "wet"), .025, .05, .04); grain(("roof",), .06, .07); grain(("clad", "rib", "inner"), .006, .015, .006); grain(("strip_a", "strip_b"), .05, .05)
    pit = atlas.noise(c, 12, 2.0); q = np.isin(c.mid, (I["conc"], I["plinth"])) & (pit > 2.3); c.shade[q] *= .72; c.height[q] -= .003
    import weathering
    w = weathering.Weather(c, clean=[I[i] for i in ("pane", "lamp", "glow", "screen", "paper") + INNER], steel=(I["dark"], I["steel"], I["roof"], I["roof_"], I["rib"]))
    w.grime(.03); w.fade((I["clad"], I["plum"], I["apricot"])); w.wash((I["clad"],))
    for name, body in (("clad", "clad"), ("rib", "rib")):
        y0, n, h, t = BANDS[name]; k = n / h; w.plinth(0, W, y0, y0 + .3 * k, (I["plinth"],), ppm=k); w.splash(0, W, y0 + .3 * k, y0 + 1.3 * k, (I[body],), amount=.22, fall=.22, specks=.14, ppm=k)
    c.pad(); return c


COOL = np.array((.74, .92, 1.0))                                             # tubes light cool white; never neutral, which would read as glass


def shaped(c, e):
    """Night light with a shape: scallops down the walls, pools on the floor, the doorway's light on the apron."""
    def px(x0, x1, y0, y1): Y, X = np.mgrid[y0:y1, x0:x1] + .5; return slice(y0, y1), slice(x0, x1), Y, X
    y0, n, h, t = BANDS["inner"]; sy, sx, Y, X = px(0, SIZE, y0 - 4, y0 + n + 4); z = (Y - y0) / n * h; u = X / SIZE * t
    e[sy, sx] *= (.45 + .85 * np.exp(-((z - 3.4) / 1.6) ** 2) * (.78 + .22 * np.cos(2 * np.pi * u / 4)))[..., None]
    x, y, w, hh = R["floor"]; sy, sx, Y, X = px(x - 3, x + w + 3, y - 3, y + hh + 3); u, v = (X - x) / w, (Y - y) / hh
    e[sy, sx] *= (.45 + .5 * np.cos(2 * np.pi * (u - .17) * 3) ** 2 * np.exp(-((np.abs(v - .5) - .27) / .16) ** 2))[..., None]
    x, y, w, hh = R["apron"]; sy, sx, Y, X = px(x - 3, x + w + 3, y - 3, y + hh + 3); d = np.clip((y + hh - Y) / hh, 0, 1); a = np.abs((X - x) / w - .5) * 2
    side = np.clip((.62 + .36 * d - a) / (.06 + .34 * d), 0, 1); side = side * side * (3 - 2 * side); g = side * (1 - d) ** 1.6 * 100
    e[sy, sx] = np.where(g > 8, g, 0)[..., None] * COOL
    return e


def export(out):
    import glazing
    c = paint(); path = os.path.join(out, ASSET); cav = atlas.cavity(c, 1.5, .012)
    rough = {i: (max(.6, ROUGH.get(n[3:], .7)) if n.startswith("in_") and n not in ROUGH else ROUGH.get(n, .7), METAL.get(n, 0)) for n, i in ID.items()}
    atlas.save(atlas.orm(c, rough, .03 * atlas.noise(c, 13, 20), .5 * cav), path + "_orm.png")
    gl = (ID["pane"],); atlas.save(atlas.normal_map(c, flat_ids=gl), path + "_normal.png")
    lut = np.zeros((256, 3), np.float32)
    for n, i in ID.items(): lut[i] = COL[n]
    mask = atlas.coverage(c, gl); alb = atlas.albedo(c, lut, .25 * cav)
    atlas.save(glazing.rooms(mask >= .5, alb), path + "_albedo_%s.png" % DEFAULT_VARIANT)
    e = glazing.night_rooms(mask > 0, atlas.emission(c, gl))
    tab = {ID["glow"]: (238, 214, 170), ID["lamp"]: (255, 232, 188), ID["in_tube"]: (190, 232, 255), ID["screen"]: (30, 110, 140), ID["in_green"]: (40, 220, 90), ID["in_red"]: (60, 12, 10)}
    for n in INNER:
        if ID[n] not in tab: tab[ID[n]] = tuple(np.array(COL[n], float) * COOL * .46)
    e = e + shaped(c, atlas.emission_colours(c, tab))
    atlas.save(np.clip(e, 0, 255), path + "_emission.png")


if __name__ == "__main__": export(os.path.join(HERE, "export"))
