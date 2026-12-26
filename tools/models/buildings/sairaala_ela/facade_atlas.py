# SPDX-License-Identifier: GPL-2.0-only

"""Atlas layout and artwork for sairaala_ela. 1024 px = 14.4 m in U; bands wrap in U."""
import os, sys
import numpy as np
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "scripts"))
import atlas

ASSET, SIZE, TILE = "sairaala_ela", 1024, 14.4
PPM = SIZE / TILE                                   # 71.1 px/m
VARIANTS, DEFAULT_VARIANT = ("brick_pale",), "brick_pale"
# Bands: name -> (first row, rows, metres of height). Row 0 is the bottom.
# BRICK and WARD start under a window row: spandrel first, then the windows.
BANDS = {"brick": (2, 295, 4.2), "ward": (301, 254, 3.6), "larch": (559, 124, 3.6), "glaze": (687, 156, 3.6)}
B_SPAN, W_SPAN = 2.3, 1.7                          # spandrel height in each band
# Single regions: name -> x, y, w, h (px)
R = {"door_main": (4, 850, 164, 170), "door_amb": (174, 850, 186, 168), "door_staff": (366, 850, 64, 168),
     "door_store": (436, 850, 150, 168), "pad": (592, 850, 168, 168), "roof": (766, 850, 150, 168)}
SW = ("white", "sign", "red", "teal", "dark", "steel", "conc", "soffit", "deck", "net", "glass", "lamp", "green",
      "sock", "seam", "frost", "panel", "bitumen", "reveal", "larch", "mark", "teal_dark")
SWATCH = {n: (922 + 25 * (i % 4), 850 + 28 * (i // 4), 23, 26) for i, n in enumerate(SW)}
ID = {n: i for i, n in enumerate(("brick", "mortar", "ward", "joint", "frame", "pane", "stairlit", "stairs") + SW)}
COL = dict(brick=(133, 80, 61), mortar=(146, 132, 118), ward=(208, 206, 198), joint=(150, 149, 144), frame=(50, 53, 56),
           pane=(54, 58, 61), stairlit=(86, 88, 86), stairs=(120, 121, 117), white=(224, 224, 218), sign=(236, 236, 230), red=(172, 38, 34),
           teal=(62, 104, 112), dark=(54, 57, 60), steel=(150, 154, 156), conc=(165, 162, 154), soffit=(164, 124, 84),
           deck=(98, 106, 104), net=(122, 126, 124), glass=(54, 58, 61), lamp=(250, 240, 215), green=(70, 200, 110),
           sock=(210, 98, 42), seam=(150, 150, 146), frost=(150, 171, 170), panel=(206, 204, 196), bitumen=(92, 93, 93),
           reveal=(62, 64, 66), larch=(158, 118, 78), mark=(226, 226, 220), teal_dark=(44, 76, 83))
ROUGH = dict(pane=.08, glass=.08, frame=.45, dark=.5, steel=.45, brick=.88, mortar=.92, ward=.62, larch=.78, soffit=.7,
             deck=.82, bitumen=.95, sign=.5, frost=.3, stairlit=.5, stairs=.7, teal=.5, red=.5)
METAL = dict(steel=.6, dark=.25, net=.4)


def paint():
    c = atlas.Canvas(SIZE, atlas.SS, PPM)
    m = PPM
    # ------------------------------------------------ brick: 3 bays of 4.8 m, 4.2 m high
    y0, n, h = BANDS["brick"]; k = n / h
    c.paint(0, 1024, y0 - 2, y0 + n + 2, mid=ID["mortar"], height=-.004)
    bw = 1024 / 48; rows = 56; bh = n / rows
    for r in range(-1, rows + 1):
        for i in range(-1, 49):
            x = i * bw + (bw / 2 if r % 2 else 0); t = float(atlas.hash_unit(r % rows, i % 48, 7))
            a, b = max(0, x + .35), min(1024, x + bw - .35)
            y = y0 + r * bh
            if b > a and y > y0 - 6:
                c.paint(a, b, max(y0 - 2, y + .4), min(y0 + n + 2, y + bh - .4), mid=ID["brick"], shade=.80 + .36 * t, height=0)
    for b in range(3):
        x = (b * 4.8 + 1.1) * m; y = y0 + B_SPAN * k
        window(c, x, y, 2.6 * m, 1.9 * k, 2)
        c.paint(x - 3, x + 2.6 * m + 3, y - 4, y, mid=ID["dark"], height=.03)            # sill flashing
        c.mul(x, x + 2.6 * m, y - 16, y - 4, .90)
    # ------------------------------------------------ ward: 4 bays of 3.6 m, 3.6 m high
    y0, n, h = BANDS["ward"]; k = n / h
    c.paint(0, 1024, y0 - 2, y0 + n + 2, mid=ID["ward"], height=0)
    c.paint(0, 1024, y0 + .85 * k - 1.5, y0 + .85 * k + 1.5, mid=ID["joint"], shade=.8, height=-.012)    # floor joint
    for b in range(4):
        x = b * 3.6 * m; y = y0 + W_SPAN * k
        c.paint(x - .8, x + .8, y0 - 2, y0 + n + 2, mid=ID["joint"], shade=.85, height=-.01)
        window(c, x + .8 * m, y, 2.0 * m, 1.9 * k, 2, blind=(b in (1, 2)))
        a = x + 2.86 * m; e = x + 3.5 * m                                                  # larch infill
        for i in range(5):
            u0, u1 = a + (e - a) * i / 5, a + (e - a) * (i + 1) / 5
            c.paint(u0 + .5, u1 - .5, y, y + 1.9 * k, mid=ID["larch"], shade=.88 + .24 * float(atlas.hash_unit(b, i, 3)), height=.02)
        c.paint(x + .76 * m, x + 2.84 * m, y - 3, y, mid=ID["steel"], height=.03)
        c.mul(x + .8 * m, x + 2.8 * m, y - 14, y - 3, .94)
    # ------------------------------------------------ larch gable: vertical boards, a tall window mid-band
    y0, n, h = BANDS["larch"]; k = n / h
    c.paint(0, 1024, y0 - 2, y0 + n + 2, mid=ID["larch"], height=0)
    N = 96
    for i in range(N):
        x = 1024 * i / N
        c.paint(x, x + 1024 / N, y0 - 2, y0 + n + 2, shade=.84 + .3 * float(atlas.hash_unit(i, 11)))
        c.paint(x, x + 1.3, y0 - 2, y0 + n + 2, shade=.42, height=-.02, ao=.6)
    c.paint(0, 1024, y0 - 1, y0 + 1.5, mid=ID["dark"], height=.02)
    window(c, 512 - 1.3 * m, y0 + .3 * k, 2.6 * m, 2.7 * k, 2)
    # ------------------------------------------------ glazing: 0-7.2 m stairwell, 7.2-14.4 m entrance hall
    y0, n, h = BANDS["glaze"]; k = n / h
    c.paint(0, 1024, y0 - 2, y0 + n + 2, mid=ID["pane"], height=0)
    # stairs seen through the glass: two flights and a landing, lighter than the room
    c.paint(2, 510, y0 + .1 * k, y0 + .34 * k, mid=ID["stairs"], shade=.75)
    for s in range(12):
        for x, y in ((1.2 + s * .22, .34 + s * .13), (4.0 + (11 - s) * .13, 1.9 + s * .13)):
            c.paint(x * m, (x + .30) * m, y0 + y * k, y0 + (y + .22) * k, mid=ID["stairs"], shade=.62)
    c.paint(3.8 * m, 6.4 * m, y0 + 1.78 * k, y0 + 1.95 * k, mid=ID["stairs"], shade=.7)
    for i in range(6):
        c.paint(5.95 * m, 6.7 * m, y0 + (.6 + i * .45) * k, y0 + (.63 + i * .45) * k, mid=ID["stairlit"])
    for i in range(12):
        x = i * 1.2 * m; w = 3.2
        c.paint(max(0, x - w), x + w, y0 - 2, y0 + n + 2, mid=ID["frame"], height=.04)
    c.paint(1024 - 3.2, 1024, y0 - 2, y0 + n + 2, mid=ID["frame"], height=.04)
    c.paint(0, 512, y0 - 2, y0 + .16 * k, mid=ID["teal"], height=.03); c.paint(512, 1024, y0 - 2, y0 + .10 * k, mid=ID["frame"], height=.04)
    c.paint(0, 512, y0 + 1.22 * k, y0 + 1.30 * k, mid=ID["frame"], height=.03)
    # ------------------------------------------------ doors
    def door(name, leaves, wm, hm, slide=False, solid=None):
        x, y, w, hh = R[name]; px, py = w / wm, hh / hm
        c.paint(x, x + w, y, y + hh, mid=ID["frame"], height=.02)
        lh = 2.4 if name != "door_store" else 2.8
        for i in range(leaves):
            a = x + w * i / leaves; b = x + w * (i + 1) / leaves
            if solid:
                c.paint(a + 2, b - 2, y + 1, y + lh * py - 2, mid=ID[solid], height=0)
                if name == "door_store":
                    for q in range(1, 7): c.paint(a + 2, b - 2, y + q * .4 * py - .7, y + q * .4 * py + .7, shade=.7, height=-.01)
                else: c.paint(b - 9, b - 5, y + 1.0 * py, y + 1.12 * py, mid=ID["steel"], height=.04)
            else:
                c.paint(a + 4, b - 4, y + 6, y + lh * py - 4, mid=ID["pane"], height=0)
                c.paint(a + 4, b - 4, y + 1.35 * py, y + 1.42 * py, mid=ID["frost"])          # safety band
                c.paint(b - 9 if i % 2 == 0 else a + 6, b - 6 if i % 2 == 0 else a + 9, y + .85 * py, y + 1.2 * py, mid=ID["steel"], height=.05)
        c.paint(x + 4, x + w - 4, y + lh * py + 3, y + hh - 3, mid=ID["pane"] if not solid else ID["frame"], height=0)
    door("door_main", 2, 2.8, 2.9); door("door_amb", 2, 3.2, 2.9); door("door_staff", 1, 1.1, 2.9, solid="teal_dark"); door("door_store", 1, 3.2, 2.9, solid="steel")
    # ------------------------------------------------ pad seen from afar: 25 m square including the net
    x, y, w, hh = R["pad"]; s = w / 25.0; cx, cy = x + w / 2, y + hh / 2
    c.paint(x, x + w, y, y + hh, mid=ID["net"]); c.disc(cx, cy, 11 * s, mid=ID["deck"]); c.disc(cx, cy, 10.65 * s, mid=ID["mark"], inner=10.05 * s)
    for a, b, d, e in ((-1.5, -4.5, 1.5, 4.5), (-4.5, -1.5, 4.5, 1.5)): c.paint(cx + a * s, cx + d * s, cy + b * s, cy + e * s, mid=ID["mark"])
    for a, b, d, e in ((-.95, -1.5, -.4, 1.5), (.4, -1.5, .95, 1.5), (-.4, -.28, .4, .28)): c.paint(cx + a * s, cx + d * s, cy + b * s, cy + e * s, mid=ID["red"])
    # ------------------------------------------------ roof: felt sheets with laps
    x, y, w, hh = R["roof"]
    c.paint(x, x + w, y, y + hh, mid=ID["bitumen"])
    for i in range(16):
        a = x + w * i / 16; c.paint(a, a + w / 16, y, y + hh, shade=.93 + .12 * float(atlas.hash_unit(i, 5))); c.paint(a, a + .8, y, y + hh, shade=.8, height=.006)
    for nme, (x, y, w, hh) in SWATCH.items(): c.paint(x, x + w, y, y + hh, mid=ID[nme])
    # ------------------------------------------------ grain and weather
    g1, g2 = atlas.noise(c, 5, 1.0), atlas.noise(c, 6, 30.0)
    for ids, a, b in (((ID["brick"], ID["mortar"]), .05, .045), ((ID["ward"], ID["panel"]), .012, .02), ((ID["bitumen"],), .06, .10), ((ID["deck"], ID["conc"]), .04, .03)):
        q = np.isin(c.mid, ids); c.shade[q] *= np.clip(1 + a * g1[q] + b * g2[q], .6, 1.4)
    st = atlas.noise(c, 8, .7, 16.0); q = np.isin(c.mid, (ID["larch"], ID["soffit"])); c.shade[q] *= np.clip(1 + .07 * st[q], .7, 1.3)
    import weathering
    w = weathering.Weather(c, clean=tuple(ID[i] for i in ("pane", "glass", "lamp", "green", "sign", "stairlit", "stairs")), steel=(ID["dark"], ID["steel"], ID["frame"], ID["bitumen"]))
    w.grime(.03); w.fade((ID["ward"], ID["brick"], ID["larch"])); w.wash((ID["ward"],))
    y0, n, h = BANDS["ward"]; k = n / h
    for b in range(4):
        a = (b * 3.6 + .8) * m; w.runs(a, a + 2.0 * m, y0 + .95 * k, y0 + W_SPAN * k - 3, (ID["ward"],), .22, fall=.4 * k, lo=-.5, hi=1)
    c.pad()
    return c


def window(c, x, y, w, h, panes, blind=False):
    c.paint(x, x + w, y, y + h, mid=ID["frame"], height=.0, ao=.85)
    f = 4.0
    for i in range(panes):
        a, b = x + w * i / panes, x + w * (i + 1) / panes
        a += f if i == 0 else f * .55; b -= f if i == panes - 1 else f * .55
        c.paint(a, b, y + f, y + h - f, mid=ID["pane"], height=-.01)
        if blind and i == 0:                                              # a curtain drawn part way
            c.paint(a, a + (b - a) * .42, y + f, y + h - f, mid=ID["stairlit"], height=-.01)


def export(out):
    import glazing
    c = paint(); path = os.path.join(out, ASSET); cav = atlas.cavity(c, 1.5, .012)
    atlas.save(atlas.orm(c, {i: (ROUGH.get(n, .7), METAL.get(n, 0)) for n, i in ID.items()}, .03 * atlas.noise(c, 13, 20), .5 * cav), path + "_orm.png")
    gl = (ID["pane"], ID["glass"])
    atlas.save(atlas.normal_map(c, flat_ids=gl), path + "_normal.png")
    lut = np.zeros((256, 3), np.float32)
    for n, i in ID.items(): lut[i] = COL[n]
    mask = atlas.coverage(c, gl)
    atlas.save(glazing.rooms(mask >= .5, atlas.albedo(c, lut, .25 * cav)), path + "_albedo_%s.png" % DEFAULT_VARIANT)
    e = glazing.night_rooms(mask > 0, atlas.emission(c, gl))
    # one ward bay in four and one office bay in three stay dark
    y0, n, _ = BANDS["ward"]; e[y0:y0 + n, 768:1024] = 0
    y0, n, _ = BANDS["brick"]; e[y0:y0 + n, 683:1024] = 0
    x, y, w, h = SWATCH["glass"]; e[y - 2:y + h + 2, x - 2:x + w + 2] = 0
    e = e + atlas.emission_colours(c, {ID["sign"]: (255, 244, 214), ID["lamp"]: (255, 236, 196), ID["green"]: (50, 255, 120)})
    atlas.save(np.clip(e, 0, 255), path + "_emission.png")


if __name__ == "__main__":
    export(os.path.join(HERE, "export"))
