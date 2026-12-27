# SPDX-License-Identifier: GPL-3.0-or-later

"""Build the glazed tiers, fittings and shared textures, then check their geometry.

Run in background with arguments after -- giving the original asset folder and output folder.
"""

import json
import os
import struct
import sys
from collections import defaultdict
from math import cos, sin, pi
from pathlib import Path

import bpy
import numpy as np

source, output = map(Path, sys.argv[sys.argv.index("--") + 1:])
(output / "tex").mkdir(parents=True, exist_ok=True)
root = str(output) + "/"
V = np.array
counts = {}


def read(f):
    b = open(f, 'rb').read()
    n = int.from_bytes(b[12:16], 'little')
    d = json.loads(b[20:20 + n])
    b = b[28 + n:]

    def get(i):
        a = d['accessors'][i]
        v = d['bufferViews'][a['bufferView']]
        return list(struct.iter_unpack(['3f', '3f', '2f', 'H'][i], b[v['byteOffset']:v['byteOffset'] + v['byteLength']]))
    return (d, b, get(0), get(1), get(2), [i[0] for i in get(3)])


def mat(name, fac=[1, 1, 1, 1], tex=None):
    m = dict(name=name, pbrMetallicRoughness=dict(baseColorFactor=fac, metallicFactor=0, roughnessFactor=0.55))
    if tex is not None:
        m['pbrMetallicRoughness']['baseColorTexture'] = dict(index=tex)
    return m
glass = mat('glass', [0.32, 0.49, 0.52, 0.13])
glass.update(alphaMode='BLEND', doubleSided=True)
glass['pbrMetallicRoughness']['roughnessFactor'] = 0.12


def save(name, materials, images, objects, empty={}):
    buf = bytearray()
    views = []
    acc = []
    meshes = []
    nodes = []
    imgs = []

    def view(raw):
        i = len(views)
        views.append(dict(buffer=0, byteOffset=len(buf), byteLength=len(raw)))
        buf.extend(raw)
        buf.extend(bytes(-len(buf) % 4))
        return i
    for f in images:
        if not name.startswith('lod'):
            imgs.append(dict(uri=os.path.relpath(f, root)))
            continue
        imgs.append(dict(name=os.path.basename(f)[:-4], bufferView=view(open(f, 'rb').read()), mimeType='image/png'))

    def add(a, k):
        a = np.asarray(a, 'H' if k == 1 else 'f')
        i = len(acc)
        acc.append(dict(bufferView=view(a.tobytes()), componentType=5123 if k == 1 else 5126, count=len(a), type={1: 'SCALAR', 2: 'VEC2', 3: 'VEC3'}[k]))
        if k == 3:
            acc[-1].update(min=a.min(0).tolist(), max=a.max(0).tolist())
        return i
    total = 0
    for obj, (origin, groups) in objects.items():
        prim = []
        for m, (p, n, t, I) in groups.items():
            total += len(I) // 3
            prim.append(dict(attributes=dict(POSITION=add(V(p) - origin, 3), NORMAL=add(n, 3), TEXCOORD_0=add(t, 2)), indices=add(I, 1), material=m))
        nodes.append(dict(name=obj, mesh=len(meshes), translation=origin))
        meshes.append(dict(name=obj, primitives=prim))
    for key, pos in empty.items():
        nodes.append(dict(name=key, translation=pos))
    d = dict(asset=dict(version='2.0'), scene=0, scenes=[dict(nodes=list(range(len(nodes))))], nodes=nodes, meshes=meshes, materials=materials, buffers=[dict(byteLength=len(buf))], bufferViews=views, accessors=acc)
    if imgs:
        d.update(images=imgs, textures=[dict(source=i) for i in range(len(imgs))])
    s = json.dumps(d).encode()
    s += b' ' * (-len(s) % 4)
    open(root + 'kiosk_' + name + '.glb', 'wb').write(struct.pack('<4sIII4s', b'glTF', 2, 28 + len(buf) + len(s), len(s), b'JSON') + s + struct.pack('<I4s', len(buf), b'BIN\x00') + buf)
    counts[name] = (total, list(objects))
    print(name, total, flush=True)


def group():
    return ([], [], [], [])


def poly(g, pts, uv, n=None):
    p, N, t, I = g
    a = len(p)
    p.extend(pts)
    t.extend(uv)
    if n is None:
        n = np.cross(V(pts[1]) - pts[0], V(pts[2]) - pts[0])
        n = n / np.linalg.norm(n)
    N.extend([n] * len(pts))
    for i in range(2, len(pts)):
        I.extend([a, a + i - 1, a + i])
# First index of each framed quad in the source tiers. Distant tiers merge the panes.
near_frames = (39, 57, 75, 183, 201, 240, 252, 282, 294, 324, 336, 366, 378, 408, 426)
frames = (near_frames, near_frames, (111, 246, 291, 342, 1560), (120, 126, 240, 270))
binfaces = []
for l, windows in enumerate(frames):
    d, b, p, n, t, I = read(source / f'lippakioski_corner_glazed_lod{l}.glb')
    body = group()
    panes = group()
    for j in range(0, len(I), 3):
        ids = I[j:j + 3]
        if all((p[i][0] < -3.02 and p[i][1] < 0.48 for i in ids)) and any((p[i][0] < -3.04 for i in ids)):
            continue
        if all((-1.2 < p[i][0] < -0.75 and p[i][2] > 1.7 and (p[i][1] < 1.1) for i in ids)):
            if not l:
                binfaces.append(([p[i] for i in ids], t[ids[0]][0]))
            continue
        if j - 3 in windows:
            continue
        if j not in windows:
            a = len(body[0])
            for dest, L in zip(body, [p, n, t]):
                dest.extend((L[i] for i in ids))
            body[3].extend(range(a, a + 3))
            continue
        # Far quads start at the bottom right instead of the bottom left.
        i, k, h = ids if l < 2 else (I[j + 5], ids[0], ids[1])
        u, y = V(t[i]) * 1024
        v, x = V(t[h]) * 1024

        def point(A, B):
            return V(p[i]) + (V(p[k]) - p[i]) * ((A - u) / (v - u)) + (V(p[h]) - p[k]) * ((B - y) / (x - y))

        def rect(g, a, b, c, e):
            q = V([(a, e), (b, e), (b, c), (a, c)])
            poly(g, [point(*r) for r in q], q / 1024, n[i])
        if l >= 2:
            door = u > 910
            left, right = u + 2, v - 2
            top, bottom = (621, 783) if door else (687, 794)
            rect(body, u, left, x, y)
            rect(body, right, v, x, y)
            rect(body, left, right, x, top)
            rect(body, left, right, bottom, y)
            rect(panes, left, right, top, bottom)
            continue
        cuts = [(916, 974)] if j == 75 else [(921, 970)] if j < 100 else [(672, 701), (704, 735), (738, 769), (772, 784), (787, 799), (802, 814), (817, 829), (832, 867), (870, 903)]
        if j == 183:
            cuts[1:2] = [(706, 717), (721, 733)]
        a = u
        for r, s in cuts:
            if not u < r < s < v:
                continue
            rect(body, a, r, x, y)
            C, E = {39: (735, 783), 57: (668, y), 75: (621, y)}.get(j, (687, 727) if x < 700 else (731, 791 if r in [706, 721] else 794))
            E = min(E, y)
            if C > x:
                rect(body, r, s, x, C)
            if E < y:
                rect(body, r, s, E, y)
            if r == 721:
                rect(body, r, 723, 761, 769)
                rect(panes, r, 723, C, 761)
                rect(panes, r, 723, 769, E)
                rect(panes, 723, s, C, E)
            else:
                rect(panes, r, s, C, E)
            a = s
        rect(body, a, v, x, y)
    assert len(panes[3]) // 3 == (48, 48, 10, 8)[l]
    save('lod' + str(l), d['materials'] + [glass], [source / z['uri'] for z in d['images']], {d['nodes'][0]['name']: ([0] * 3, {0: body}), 'glass': ([0] * 3, {1: panes})})

# five columns, low bit at top
font = dict(zip('ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-.,:+/!?ÄÖ ', '7e0909097e 7f49494936 3e41414122 7f4141221c 7f49494941 7f09090901 3e4149497a 7f0808087f 00417f4100 2040413f01 7f08142241 7f40404040 7f020c027f 7f0408107f 3e4141413e 7f09090906 3e4151215e 7f09192946 2649494932 01017f0101 3f4040403f 1f2040201f 7f2018207f 6314081463 0304780403 6151494543 3e4549513e 00427f4000 6251494946 2241494936 1814127f10 2745454539 3e49494932 0171090503 3649494936 264949493e 0808080808 0060600000 0080600000 0036360000 08083e0808 6010080403 00005f0000 0201510906 7815141578 3845444538 0000000000'.split()))


def rgb(c):
    return V(list(bytes.fromhex(c)))
W = 'fff3cd'
D = '1c2936'
R = 'cf3428'
Y = 'ffbf21'
B = '15549b'
G = '007663'
P = '992852'


def box(x, y, w, h, c):
    A[y:y + h, x:x + w] = rgb(c)


def dot(x, y, w, h, c):
    yy, xx = np.ogrid[:len(A), :A.shape[1]]
    A[((xx - x) / w) ** 2 + ((yy - y) / h) ** 2 <= 1] = rgb(c)


def txt(x, y, s, w, h, c):
    a = V([[v >> i & 1 for ch in s for v in bytes.fromhex(font[ch] + '00')] for i in range(7)])
    mask = a[np.arange(h) * 7 // h][:, np.arange(w) * (len(s) * 6 - 1) // w].astype(bool)
    A[y:y + h, x:x + w][mask] = rgb(c)


def png(f, a):
    h, w = a.shape[:2]
    im = bpy.data.images.new(f, width=w, height=h, alpha=False)
    q = np.ones((h, w, 4), 'f')
    q[:, :, :3] = np.clip(a[::-1], 0, 255) / 255
    im.pixels.foreach_set(q.ravel())
    im.filepath_raw = os.path.abspath(root + 'tex/' + f + '.png')
    im.file_format = 'PNG'
    im.save()
    bpy.data.images.remove(im)
for i, (title, lines) in enumerate([('UUTISET', ['TORI SAA UUDEN KELLON', 'JÄÄT LÄHTIVÄT YÖLLÄ', 'LINJA 7 PALAA KESÄKSI']), ('SÄÄ', ['HELSINKI     +14  PILVISTÄ', 'TURKU        +16  SELKEÄÄ', 'OULU          +8  SADETTA']), ('TULOKSET', ['KETUT - KARHUT    2-1', 'LOKIT - SIIAT     3-3', 'SARJA JATKUU MAANANTAINA']), ('MENOT', ['KESÄTORI     KLO  9.00', 'TANSSIT      KLO 19.00', 'YÖBUSSI EI KULJE'])]):
    A = np.zeros((256, 320, 3))
    txt(8, 6, str(101 + i) + '   TEKSTI    18.05.03   19:42:0' + str(i), 297, 10, 'ffffff')
    box(6, 25, 308, 46, '102aca')
    txt(16, 33, title, len(title) * 25, 30, 'ffff00')
    for j, s in enumerate(lines):
        txt(12, 89 + 40 * j, s, len(s) * 9, 16, ['00ffff', 'ffffff', '00ff60'][j])
    for j, c in enumerate(['ff3333', '12ff55', 'ffff00', '00ffff']):
        txt(10 + j * 80, 230, str(101 + j), 42, 14, c)
    png('teletext_' + str(i + 1), A)
atlas = np.zeros((1024, 1024, 3))
rough = np.ones_like(atlas) * 154
tiles = {}


def tile(k, c, r=154):
    global A
    i = len(tiles)
    x = i % 8 * 128
    y = i // 8 * 128
    tiles[k] = (x + 4, y + 4, 120, 120)
    A = atlas[y:y + 128, x:x + 128]
    A[:] = rgb(c)
    rough[y:y + 128, x:x + 128] = r


def label(s, y, h, c=W):
    txt(10, y, s, 108, h, c)
for i, (c, s, p) in enumerate([(R, 'KAHVI', '1,20'), (Y, 'PÄIVÄ', 'UUTISET'), (G, 'PULLA', '2,50'), (B, 'KESÄ', 'JÄÄTELÖ'), (P, 'ARPA', 'VOITTO?'), (D, 'YÖPALA', '3,00')]):
    tile('ad' + str(i), c)
    ink = D if i == 1 else W
    label(s, 11, 19, ink)
    dot(64, 65, 47, 30, [Y, R, Y, '70cfe7', Y, R][i])
    if i == 0:
        dot(89, 66, 15, 11, W)
        dot(89, 66, 10, 7, Y)
        dot(59, 76, 23, 9, W)
        box(36, 58, 47, 18, W)
        dot(59, 58, 23, 7, W)
        dot(59, 58, 20, 5, '542820')
        for x in [50, 61, 72]:
            box(x, 40, 2, 10, W)
    if i == 1:
        label('KUKA', 44, 15)
        label('VOITTI?', 68, 14)
    if i == 2:
        for a in range(125):
            t = a * 0.14
            dot(int(64 + 0.29 * a * cos(t)), int(64 + 0.18 * a * sin(t)), 3, 2, 'a44c22')
    if i == 3:
        for a in range(28):
            box(46 + a // 2, 61 + a, 36 - a, 1, Y)
        dot(64, 56, 22, 14, 'ffafac')
        dot(64, 47, 17, 11, W)
    if i == 4:
        txt(34, 48, '7', 60, 35, D)
    if i == 5:
        dot(64, 65, 40, 12, Y)
        dot(64, 63, 44, 6, '88341a')
        box(24, 62, 80, 2, Y)
    label(p, 99, 19, ink)
tile('hours', W)
box(6, 6, 116, 29, R)
label('AVOINNA', 11, 18)
for i, s in enumerate(['MA-PE 7-21', 'LA    8-21', 'SU    9-21']):
    label(s, 43 + 27 * i, 17, D)
tile('closed', R)
box(6, 6, 116, 116, W)
box(10, 10, 108, 108, R)
label('SULJETTU', 39, 50)
tile('clock', W)
for i in range(60):
    a = i * pi / 30
    for j in range(52 - (7 if i % 5 == 0 else 1), 54):
        dot(int(64 + j * sin(a)), int(64 - j * cos(a)), 1, 1, D)
for a, h in [(-2.25, 29), (-1.88, 41)]:
    for j in range(h):
        dot(int(64 + j * sin(a)), int(64 - j * cos(a)), 2, 2, D)
dot(64, 64, 4, 4, R)
tile('cal', W)
box(4, 4, 120, 31, R)
label('TOUKOKUU', 10, 16)
for i in range(31):
    txt(9 + i % 7 * 16, 42 + i // 7 * 16, str(i + 1), 12, 9, R if i % 7 == 6 else D)
tile('news', 'ded7bd')
label('AAMU', 10, 18, D)
box(8, 32, 112, 3, D)
box(10, 39, 62, 42, '687277')
dot(44, 55, 14, 12, 'c5beb1')
dot(44, 78, 23, 8, D)
for x in range(10, 120, 23):
    for y in range(40 if x > 74 else 85, 120, 4):
        box(x, y, 19, 1, D)
png('paper', A)
tile('blind', 'a59f89')
for y in range(0, 128, 12):
    box(0, y, 128, 2, '514f49')
    box(0, y + 2, 128, 2, 'd6d1bc')
for x in (13, 114):
    box(x, 0, 2, 128, '716a58')
tile('till', D)
box(10, 10, 108, 27, '224c43')
txt(45, 15, '3,20', 65, 15, '94ffc1')
for y in range(45, 115, 16):
    for x in range(10, 116, 14):
        box(x, y, 11, 12, R if x > 100 else W)
tile('slip', W)
label('RASTI', 8, 14, R)
for x in range(10, 118, 11):
    for y in range(28, 114, 11):
        box(x, y, 9, 9, R)
        box(x + 1, y + 1, 7, 7, W)
for i, s in enumerate(['LIMU', 'KOLA', 'SIMA', 'SIPSI', 'SUOLA', 'KARKKI', 'SALMIAK', 'MINTTU', 'PURO', 'SAVU', 'HILE', 'POMMI']):
    c = [G, R, 'e78919', B, R, P, D, G, B, R, '39aacf', 'e55523'][i]
    tile(i, c, 106)
    box(1, 8, 126, 3, Y)
    box(1, 116, 126, 3, Y)
    dot(64, 61, 54, 38, W if i >= 8 else Y)
    txt(14, 48, s, 100, 21, D)
    txt(40, 78, '100', 48, 10, R)
    for y in (16, 100):
        box(25, y, 78, 3, W)
    A[:] *= (0.78 + 0.22 * np.sin(np.arange(128) * pi / 128))[None, :, None]
for i, s in enumerate(['KYLMÄÄ', 'MAKEISET', 'LEHDET', 'KAHVI', 'KIRJEET', '1,50', '0,90', 'NAKIT']):
    tile(s, [B, R, G, D, 'e69316', Y, Y, R][i])
    label(s, 31, 66, D if i in (4, 5, 6) else W)
tile('packs', D)
for j in range(3):
    for i in range(7):
        x = 5 + i * 17
        y = 5 + j * 40
        box(x, y, 16, 34, W)
        c = [R, G, D, B][(i // 2 + j) % 4]
        box(x, y, 16, 15, c)
        dot(x + 8, y + 15, 5, 4, Y)
        box(x + 2, y + 22, 12, 2, c)
        box(x, y + 30, 16, 4, 'c5b99d')
tile('vents', D)
for y in range(10, 120, 9):
    box(8, y, 112, 3, '868e89')
tile('floor', 'beb9a8')
for y in range(0, 128, 16):
    for x in range(0, 128, 16):
        box(x, y, 15, 15, ['dbd1bb', 'c5bca3'][(x // 16 + y // 16) % 2])
tile('wood', 'ad6436')
for y in range(128):
    A[y] += 8 * sin(y * 0.6) + 5 * cos(y)
tile('bun', 'd8953b')
for i in range(120):
    dot(int(64 + i * 0.44 * cos(i * 0.17)), int(64 + i * 0.44 * sin(i * 0.17)), 5, 5, '883917')
tile('strip', W)
for x in range(7, 115, 28):
    box(x, 22, 23, 84, Y)
    txt(x + 1, 43, '1,2', 21, 36, D)
for k, c in dict(cream='efe0be', milk='fff7de', blue='347191', teal='196461', red='b32920', metal='a2aaa4', ink='242931', rubber='14191d', gold='ffa712', brown='633727', bread='e5a450', green='315648', wall='dacdb1', silver='d4d7cc', rust='ac4323', grey='646663', pink='ec8070', sky='94c7c7').items():
    tile(k, c, 72 if k in ['metal', 'silver'] else 179)
    A[:] *= np.linspace(0.995, 0.86, 128)[:, None, None]
tile('price', D)
label('3,20', 32, 62, '79efa6')
tile('sweets', D)
for j in range(2):
    for i in range(5):
        x = 5 + i * 24
        y = 5 + j * 60
        box(x, y, 22, 57, [R, B, G, P][(i + j) % 4])
        dot(x + 11, y + 25, 10, 15, Y)
        box(x + 3, y + 22, 16, 6, W)
        box(x + 3, y + 46, 16, 3, W)
rng = np.random.default_rng(42)
noise = rng.normal(0, 4, (1024, 1024, 1))
png('kioski', atlas + noise)
png('roughness', rough + noise * 2)
opaque = mat('kioski', tex=0)
opaque['pbrMetallicRoughness'].update(metallicRoughnessTexture=dict(index=1), roughnessFactor=1)
textures = [root + 'tex/' + i + '.png' for i in ['kioski', 'roughness']]
tv = mat('tv_screen', tex=2)
tv.update(emissiveTexture=dict(index=2), emissiveFactor=[1] * 3)
light = mat('tubes')
light.update(emissiveFactor=[1, 0.94, 0.8])
objects = {}


def obj(key, x=0, z=0, m=0):
    global g, offset, T
    g = group()
    offset = [x, 0, z]
    T = lambda a: a
    objects[key] = (offset, {m: g})


def transform(x, y, z, a=0, b=0):
    global T
    C, S = (cos(a), sin(a))
    c, s = (cos(b), sin(b))
    T = lambda q: V([x, y, z]) + V([[C, S * s, S * c], [0, c, -s], [-S, C * s, C * c]]) @ q


def face(q, k, m=None):
    dest = g if m is None else list(objects.values())[-1][1].setdefault(m, group())
    x, y, w, h = tiles.get(k, (0, 0, 1024, 1024))
    uv = V([[x, y + h], [x + w, y + h], [x + w, y], [x, y]]) / 1024 if len(q) == 4 else [[(x + w * (0.5 + 0.49 * cos(i * 2 * pi / len(q)))) / 1024, (y + h * (0.5 - 0.49 * sin(i * 2 * pi / len(q)))) / 1024] for i in range(len(q))]
    poly(dest, [T(V(a)) for a in q], uv)


def F(x, y, z, w, h, k, m=None):
    face([(x - w / 2, y - h / 2, z), (x + w / 2, y - h / 2, z), (x + w / 2, y + h / 2, z), (x - w / 2, y + h / 2, z)], k, m)


def Bx(x, y, z, w, h, d, k, f=None, top=None):
    p = [(x + i * w / 2, y + j * h / 2, z + l * d / 2) for l in [-1, 1] for i, j in [(-1, -1), (1, -1), (1, 1), (-1, 1)]]
    for ids, col in zip(['4567', '1032', '5126', '0473', '7623', '0154'], [k if f is None else f, k, k, k, top or k, k]):
        face([p[int(i)] for i in ids], col)


def cyl(x, y, z, r, h, k, N=10, axis=1, top=None, r2=None, cap=True):

    def ring(t, R):
        return [V([x, y, z]) + np.roll([R * cos(a), R * sin(a), t], axis - 2) for a in np.arange(N) * 2 * pi / N]
    a = ring(-h / 2, r)
    b = ring(h / 2, r if r2 is None else r2)
    for i in range(N):
        face([a[i - 1], a[i], b[i], b[i - 1]], k)
    if cap:
        face(a[::-1], k)
        face(b, top or k)


def clock(x, y, z, r):
    cyl(x, y, z, r, 0.07, 'ink', 32, 2)
    cyl(x, y, z + 0.04, r * 0.91, 0.012, 'milk', 32, 2, 'clock')


def reset():
    transform(0, 0, 0)
stands = {'stand_keeper': [0.38, 0.035, -0.105], 'stand_guest': [1.31, 0.035, -0.17]}
obj('room')
outline = [(-2.992, 1.043), (-2.81, 1.043), (-2.81, 0.95), (-1.74, 0.95), (-1.74, 1.043), (-0.425, 1.043), (-0.425, 0.998), (1.165, 0.998), (1.375, 0.956), (1.543, 0.844), (1.656, 0.675), (1.698, 0.466), (1.698, -0.725), (1.74, -0.725), (1.74, -2.255), (-2.992, -2.255)]

# clockwise in plan gives +Y. triangulate concave floor via strips
for h, k in [(0.035, 'floor'), (2.812, 'cream')]:
    for (x, z), (X, Z) in zip(outline, outline[1:]):
        if X <= x:
            continue
        q = [(x, h, z), (X, h, Z), (X, h, -2.255), (x, h, -2.255)]
        if h > 2:
            q = q[::-1]
        poly(g, q, [[((a + 3) * 25 + tiles[k][0] + 1) / 1024, ((b + 2.3) * 34 + tiles[k][1] + 1) / 1024] for a, _, b in q])
for i, ((x, z), (X, Z)) in enumerate(zip(outline, outline[1:] + outline[:1])):
    if i == 2:
        continue
    h = 1.054 if 6 <= i <= 11 else 2.812
    face([(X, 0.035, Z), (x, 0.035, z), (x, h, z), (X, h, Z)], 'wall' if h > 2 else 'teal')

# rear door, trim
Bx(0.275, 1.107, -2.235, 1.03, 2.15, 0.032, 'brown')
Bx(0.275, 1.1, -2.21, 0.93, 2.08, 0.04, 'teal')
Bx(0.61, 1.06, -2.17, 0.145, 0.035, 0.05, 'silver')
Bx(-0.62, 0.92, -2.241, 4.7, 0.1, 0.023, 'teal')
Bx(-0.62, 2.59, -2.23, 4.7, 0.12, 0.042, 'red')
for x in [-2.1, -0.62, 0.9]:
    Bx(x, 2.791, -0.65, 0.026, 0.032, 3.18, 'metal')
for z in [-1.52, -0.55, 0.42]:
    Bx(-0.64, 2.787, z, 4.66, 0.018, 0.024, 'metal')
for x in [-1.88, 0.48]:
    for z in [-1.14, 0.35]:
        Bx(x, 2.717, z, 1.36, 0.102, 0.27, 'silver', 'cream')
obj('tubes', m=2)
for x in [-1.88, 0.48]:
    for z in [-1.14, 0.35]:
        for s in [-0.065, 0.065]:
            cyl(x, 2.642, z + s, 0.027, 1.24, 'full', 6, 0)
obj('backbar')
Bx(-0.9, 1.126, -1.69, 1.45, 2.19, 0.28, 'brown', 'ink')
for x in [-1.61, -0.19]:
    Bx(x, 1.158, -1.48, 0.04, 2.25, 0.25, 'cream')
for i in range(7):
    y = 0.56 + i * 0.24
    Bx(-0.9, y, -1.43, 1.39, 0.036, 0.3, 'cream', 'strip')
    if i >= 3:
        for j in range(4):
            Bx(-1.41 + j * 0.34, y + 0.115, -1.43, 0.33, 0.193, 0.18, 'red', 'packs' if i > 3 else 'sweets')
    else:
        for j in range(10):
            Bx(-1.51 + j * 0.136, y + 0.115, -1.416, 0.13, 0.193, 0.195, 'red', 4 + (j // 2 + i) % 8)
Bx(-0.9, 2.192, -1.41, 1.4, 0.15, 0.23, 'red', 'MAKEISET')
Bx(-0.91, 0.29, -1.4, 1.35, 0.49, 0.33, 'teal')
clock(-0.91, 2.49, -1.59, 0.195)
Bx(-0.91, 2.32, -1.64, 0.05, 0.22, 0.05, 'ink')
Bx(1.25, 1.45, -2.229, 0.48, 0.68, 0.04, 'cream', 'cal')
for x, k in [(-2.64, 'ad2'), (-1.98, 'ad4')]:
    Bx(x, 2.335, -2.216, 0.52, 0.472, 0.05, 'cream', k)
obj('cooler')
Bx(-2.18, 1.06, -1.91, 0.91, 2.04, 0.67, 'cream', 'sky')
for x in [-2.61, -1.75]:
    Bx(x, 1.063, -1.47, 0.065, 2.06, 0.32, 'silver')
Bx(-2.18, 2.01, -1.46, 0.86, 0.24, 0.31, 'blue', 'KYLMÄÄ')
Bx(-2.18, 0.18, -1.46, 0.86, 0.25, 0.31, 'metal', 'vents')
for i in range(5):
    y = 0.326 + i * 0.308
    Bx(-2.18, y, -1.45, 0.8, 0.024, 0.24, 'milk', 'strip')
    for j in range(7):
        x = -2.51 + j * 0.11
        Bx(x, y + 0.112, -1.41, 0.092, 0.194, 0.115, ['green', 'brown', 'gold'][j % 3], (i + j // 3) % 3)
        Bx(x, y + 0.235, -1.41, 0.054, 0.056, 0.055, ['red', 'gold', 'teal'][j % 3])
F(-2.18, 1.096, -1.295, 0.795, 1.58, 'full', 3)
Bx(-1.804, 1.08, -1.25, 0.035, 0.64, 0.06, 'ink')
obj('press')

# freestanding newsstand faces entry
transform(-2.73, 0, -0.495, 1.327)
Bx(0, 0.84, 0, 1.04, 1.6, 0.15, 'teal', 'brown')
for j in range(4):
    y = 0.32 + j * 0.312
    z = 0.36 - j * 0.071
    Bx(0, y, z - 0.126, 1.07, 0.05, 0.31, 'metal', 'red')
    for i in range(4):
        Bx(-0.39 + i * 0.26, y + 0.186, z, 0.244, 0.315, 0.05, 'cream', ['news', 'ad1', 'ad3', 'news', 'ad4', 'ad5', 'ad2'][(i + j * 2) % 7])
    Bx(0, y + 0.091, z + 0.04, 1.055, 0.019, 0.016, 'silver')
Bx(0, 1.65, 0.064, 1.07, 0.15, 0.17, 'teal', 'LEHDET')
obj('snacks')
transform(-1.115, 0, -0.63, 0.32)
Bx(0, 0.82, 0, 0.68, 1.54, 0.18, 'red', 'ink')
for j in range(5):
    y = 0.174 + 0.287 * j
    Bx(0, y, 0.163, 0.73, 0.041, 0.31, 'cream', 'strip')
    for i in range(4):
        x = (i - 1.5) * 0.167
        k = (i + j) % 5 + 3

        # gusseted packets
        for a, h, w in [(0.026, 0.034, 0.152), (0.091, 0.138, 0.161), (0.187, 0.133, 0.155), (0.265, 0.029, 0.151)]:
            ring = [(x + X * w / 2, y + a, 0.21 + Z * h / 2) for X, Z in [(-1, 1), (1, 1), (1, -1), (-1, -1)]]
            if a == 0.026:
                face(ring[::-1], 'gold')
            else:
                for u in range(4):
                    v = (u + 1) % 4
                    face([prev[u], prev[v], ring[v], ring[u]], k if u == 0 and a == 0.187 else ['gold', 'blue', 'red'][i % 3])
            prev = ring
        face(ring, 'gold')
        Bx(x, y + 0.27, 0.21, 0.148, 0.014, 0.042, 'gold')
Bx(0, 1.68, 0.06, 0.71, 0.166, 0.22, 'gold', 'MAKEISET')
obj('service')
Bx(-0.06, 0.53, 0.663, 2.04, 0.989, 0.57, 'teal')
Bx(-0.06, 1.026, 0.652, 2.09, 0.068, 0.657, 'wood', top='cream')
Bx(-0.06, 0.963, 0.955, 2.03, 0.026, 0.022, 'red')

# register
Bx(0.71, 1.121, 0.548, 0.384, 0.118, 0.368, 'ink', 'grey')
Bx(0.71, 1.24, 0.545, 0.33, 0.135, 0.28, 'cream')
transform(0.71, 1.338, 0.535, 0, -0.32)
Bx(0, 0, 0, 0.32, 0.11, 0.21, 'cream', top='till')
reset()
Bx(0.787, 1.425, 0.61, 0.039, 0.22, 0.04, 'ink')
Bx(0.787, 1.54, 0.61, 0.234, 0.096, 0.07, 'grey', 'price')
Bx(0.433, 1.081, 0.865, 0.21, 0.04, 0.18, 'gold', top='slip')
Bx(0.414, 1.116, 0.907, 0.014, 0.012, 0.14, 'blue')

# coffee station
for x in [-0.85, -0.62]:
    cyl(x, 1.303, 0.59, 0.096, 0.438, 'metal', 12)
    for y in [1.093, 1.497]:
        cyl(x, y, 0.59, 0.103, 0.057, 'ink')
    Bx(x, 1.564, 0.59, 0.138, 0.079, 0.102, 'rubber')
    Bx(x, 1.47, 0.704, 0.052, 0.045, 0.099, 'ink')
    Bx(x, 1.433, 0.746, 0.028, 0.054, 0.031, 'ink')
    F(x, 1.31, 0.689, 0.111, 0.075, 'KAHVI')
for x in [-0.81, -0.65]:
    cyl(x, 1.17, 0.857, 0.042, 0.215, 'red', 8, r2=0.061)
    for i in range(5):
        cyl(x, 1.2 + i * 0.02, 0.857, 0.062, 0.009, 'milk', 8, cap=False)

# pastry case
for y in [1.08, 1.242, 1.419]:
    Bx(-0.278, y, 0.765, 0.437, 0.028, 0.36, 'silver', 'gold')
for x in [-0.481, -0.075]:
    Bx(x, 1.25, 0.931, 0.022, 0.34, 0.02, 'metal')
F(-0.275, 1.25, 0.949, 0.43, 0.331, 'full', 3)
for j in range(2):
    for i in range(3):
        cyl(-0.411 + i * 0.133, 1.128 + j * 0.162, 0.825, 0.056, 0.064, 'bread', 8, top='bun', r2=0.062)
for j in range(2):
    for i in range(3):
        cyl(-0.411 + i * 0.133, 1.171 + j * 0.162, 0.825, 0.061, 0.025, 'bread', 8, top='bun', r2=0.046)
F(-0.28, 1.257, 0.956, 0.106, 0.052, '1,50')

# roller
Bx(-0.269, 1.115, 0.471, 0.42, 0.108, 0.211, 'metal', 'NAKIT')
for i in range(5):
    cyl(-0.27, 1.19, 0.386 + i * 0.043, 0.019, 0.371, 'silver', 6, 0)
for i in range(3):
    cyl(-0.29, 1.225, 0.408 + i * 0.062, 0.021, 0.23, 'rust', 7, 0)
obj('table')
cyl(1.31, 0.067, 0.494, 0.249, 0.061, 'ink', 14)
cyl(1.31, 0.54, 0.494, 0.049, 0.89, 'metal')
cyl(1.31, 1.01, 0.494, 0.345, 0.077, 'wood', 20, top='cream')
cyl(1.35, 1.112, 0.59, 0.039, 0.123, 'red', 10, top='brown', r2=0.052)
transform(1.29, 1.059, 0.373, 0.28)
Bx(0, 0, 0, 0.32, 0.016, 0.217, 'cream', top='news')
obj('crt')
transform(0.892, 2.192, -1.688, -0.307, 0.188)
Bx(0, 0, -0.13, 0.577, 0.462, 0.29, 'grey', 'vents')
Bx(0, 0, 0.083, 0.712, 0.549, 0.206, 'ink', 'grey')
Bx(-0.047, 0.015, 0.19, 0.573, 0.453, 0.02, 'rubber')
Bx(0.303, 0.039, 0.19, 0.077, 0.336, 0.014, 'ink', 'vents')
for i in range(4):
    Bx(0.135 + i * 0.047, -0.236, 0.195, 0.024, 0.018, 0.021, 'red' if i == 3 else 'silver')
obj('tv_screen', m=1)
transform(0.892, 2.192, -1.688, -0.307, 0.188)
F(-0.047, 0.015, 0.202, 0.539, 0.413, 'full')
reset()
obj('bracket')
Bx(0.892, 1.842, -1.72, 0.808, 0.047, 0.79, 'ink')
Bx(0.892, 1.84, -2.168, 0.12, 0.215, 0.165, 'grey')
obj('notices')
transform(-2.952, 0, 0.06, pi / 2)
for i in range(3):
    Bx((i - 1) * 0.58, 1.76, 0, 0.553, 0.809, 0.034, 'wood', 'ad' + str([2, 0, 3][i]))
Bx(0, 1.2, 0, 1.81, 0.102, 0.026, 'teal')
reset()
Bx(-2.268, 0.038, 0.398, 0.922, 0.011, 0.833, 'rubber', top='vents')
Bx(0.234, 1.626, -2.179, 0.485, 0.645, 0.017, 'cream', 'ad4')

# gum, small tickets and change
for j in range(3):
    Bx(0.939, 1.11 + j * 0.077, 0.856, 0.155, 0.068, 0.123, 'blue', 6 + j)
cyl(0.253, 1.081, 0.827, 0.093, 0.037, 'teal', 12, top='green')
for x in [0.23, 0.278]:
    cyl(x, 1.105, 0.827, 0.015, 0.007, 'gold', 8)

# newspapers and napkins near coffee
Bx(-0.965, 1.18, 0.859, 0.125, 0.23, 0.139, 'metal', 'vents')
Bx(-0.965, 1.317, 0.859, 0.087, 0.05, 0.024, 'milk')
save('inside', [opaque, tv, light, glass], textures + [root + 'tex/teletext_1.png'], objects, stands)
objects = {}
obj('blind')
for i in range(6, 12):
    x, z = outline[i]
    X, Z = outline[i + 1]
    for y, h in [(1.041, 2.17), (2.17, 2.827)]:
        face([(x - 0.009, y, z - 0.009), (X - 0.009, y, Z - 0.009), (X - 0.009, h, Z - 0.009), (x - 0.009, h, z - 0.009)], 'blind')
for y, h in [(0.02, 1.15), (1.15, 2.17), (2.17, 2.83)]:
    F(-2.275, (y + h) / 2, 0.925, 1.05, h - y, 'blind')
Bx(0.37, 1.068, 0.995, 1.598, 0.042, 0.019, 'grey')
obj('closed_sign')
transform(-2.266, 1.546, 0.956, -0.01)
Bx(0, 0, 0, 0.676, 0.213, 0.019, 'cream', 'closed')
for s in [-1, 1]:
    face([(s * 0.254, 0.106, 0), (s * 0.246, 0.106, 0), (0, 0.31, 0), (0.007 * s, 0.31, 0)][::s], 'ink')
cyl(0, 0.31, 0, 0.017, 0.024, 'metal', 8, 2)
save('closed', [opaque], textures, objects)
objects = {}
obj('litter_bin', -0.975, 1.925)
for q, u in binfaces:
    x, y, *_ = tiles['green' if u < 0.1 else 'grey']
    poly(g, q, [(x / 1024, y / 1024)] * 3)
cyl(-0.975, 1.009, 1.925, 0.154, 0.022, 'grey', 10, top='rubber')
cyl(-0.975, 1.022, 1.925, 0.129, 0.006, 'ink', 10, top='rubber')
obj('bench', -3.1875, -0.525)
for i in range(3):
    Bx(-3.083 - i * 0.108, 0.445, -0.525, 0.101, 0.05, 2, 'wood')
    for z in [-1.375, 0.325]:
        cyl(-3.083 - i * 0.108, 0.473, z, 0.007, 0.004, 'grey', 6)
for z in [-1.375, 0.325]:
    Bx(-3.29, 0.2, z, 0.05, 0.4, 0.05, 'grey')
    Bx(-3.19, 0.411, z, 0.31, 0.023, 0.052, 'grey')
obj('hours', -2.275, 0.999)
Bx(-2.275, 1.933, 0.999, 0.416, 0.358, 0.023, 'ink', 'hours')
obj('street_clock', -1.356, 1.115)
clock(-1.356, 2.421, 1.115, 0.273)
obj('poster', -1.356, 1.105)
Bx(-1.356, 1.612, 1.105, 0.605, 0.83, 0.052, 'ink')
Bx(-1.356, 1.612, 1.139, 0.56, 0.787, 0.013, 'cream', 'ad0')
for s in [-1, 1]:
    for t in [-1, 1]:
        cyl(-1.356 + 0.281 * s, 1.612 + t * 0.392, 1.135, 0.009, 0.006, 'metal', 6, 2)
obj('letter_box', 3.65, 1.135)
transform(3.65, 0, 1.135, -0.31)
cyl(0, 0.449, 0, 0.056, 0.806, 'grey', 12)
cyl(0, 0.041, 0, 0.171, 0.082, 'ink', 12)
Bx(0, 1.093, 0, 0.537, 0.642, 0.403, 'gold')
Bx(0, 1.435, 0, 0.563, 0.052, 0.429, 'gold')
Bx(0, 1.3, 0.204, 0.432, 0.072, 0.016, 'ink')
Bx(0, 1.345, 0.233, 0.46, 0.028, 0.096, 'gold')
Bx(0, 1.032, 0.207, 0.456, 0.34, 0.018, 'brown')
Bx(0, 1.032, 0.222, 0.442, 0.329, 0.017, 'gold')
F(0, 1.128, 0.232, 0.361, 0.083, 'KIRJEET')
Bx(-0.036, 0.984, 0.235, 0.201, 0.114, 0.01, 'cream', 'news')
cyl(0.17, 0.976, 0.243, 0.023, 0.024, 'grey', 10, 2)
for i, (x, z, a) in enumerate([(-3.626, 1.442, 0.225), (2.355, 1.464, -0.398)]):
    obj('board_' + str(i + 1), x, z)
    for side in [0, pi]:
        transform(x, 0, z, a + side, 0.23)

        # local +y points toward positive z, reverse lean around hinge
        transform(x, 1.057, z, a + side, -0.23)
        for t in [-1, 1]:
            Bx(0.286 * t, -0.535, 0.018, 0.041 if side == 0 else 0.039, 1.091, 0.045, 'ink')
            Bx(0.286 * t, -1.061, 0.018, 0.056, 0.037, 0.057, 'rubber')
        Bx(0, -0.478, 0.026, 0.55, 0.872, 0.034, 'ink')
        Bx(0, -0.478, 0.049, 0.514, 0.825, 0.021, 'cream', 'ad' + str([1, 3][i] if side == 0 else [5, 2][i]))
    transform(x, 1.061, z, a)
    cyl(0, 0, 0, 0.041, 0.65, 'metal', 10, 0)
obj('bike_rack', 3.361, -1.67)
transform(3.361, 0, -1.67)
for z in [-0.315, 0.315]:
    Bx(0, 0.062, z, 1.937, 0.065, 0.067, 'metal')
    for s in [-1, 1]:
        Bx(0.88 * s, 0.015, z, 0.157, 0.03, 0.127, 'grey')
for x in [-0.675, 0, 0.675]:
    for s in [-1, 1]:
        X = x + 0.053 * s
        for z in [-0.315, 0.315]:
            cyl(X, 0.247, z, 0.02, 0.326, 'metal', 8)
        cyl(X, 0.403, 0, 0.02, 0.66, 'metal', 8, 2)
save('outside', [opaque], textures, objects)

# inspect final GLB buffers, including node translations


def exported(name):
    f = root + 'kiosk_' + name + '.glb'
    data = open(f, 'rb').read()
    length = int.from_bytes(data[12:16], 'little')
    d = json.loads(data[20:20 + length])
    b = data[28 + length:]

    def get(i):
        a = d['accessors'][i]
        v = d['bufferViews'][a['bufferView']]
        return np.frombuffer(b, dtype='H' if a['componentType'] == 5123 else 'f', offset=v['byteOffset'], count=a['count'] * dict(SCALAR=1, VEC2=2, VEC3=3)[a['type']]).reshape(a['count'], -1)
    tri = []
    names = []
    for node in d['nodes']:
        if 'mesh' not in node:
            continue
        for pr in d['meshes'][node['mesh']]['primitives']:
            idx = get(pr['indices']).reshape(-1, 3)
            q = get(pr['attributes']['POSITION'])[idx] + V(node['translation'])
            normals = get(pr['attributes']['NORMAL'])[idx]
            cross = np.cross(q[:, 1] - q[:, 0], q[:, 2] - q[:, 0])
            assert (np.sum(cross * normals[:, 0], axis=1) > 0).all()
            tri.extend(q)
            names.extend([node['name']] * len(q))
    return (V(tri), V(names))


def testplanes(q, names):
    norm = np.cross(q[:, 1] - q[:, 0], q[:, 2] - q[:, 0])
    norm /= np.linalg.norm(norm, axis=1)[:, None]
    planes = defaultdict(list)
    for i, (t, n) in enumerate(zip(q, norm)):
        a = np.argmax(abs(n))
        n = n * np.sign(n[a])
        planes[tuple(np.round([*n, t[0] @ n], 5))].append(i)
    bad = set()
    for key, L in planes.items():
        if len(L) < 2:
            continue
        pts = np.delete(q[L], np.argmax(abs(V(key[:3]))), 2)
        mn = pts.min(1)
        mx = pts.max(1)
        pairs = np.argwhere(np.triu(((mx[:, None, :] - mn > 1e-06) & (mx - mn[:, None, :] > 1e-06)).all(-1), 1))
        if not len(pairs):
            continue
        a, b = (pts[pairs[:, 0]], pts[pairs[:, 1]])
        e = np.concatenate([a - np.roll(a, 1, 1), b - np.roll(b, 1, 1)], axis=1)[:, :, ::-1] * [1, -1]
        A = e @ a.transpose(0, 2, 1)
        B = e @ b.transpose(0, 2, 1)
        for i, j in pairs[(np.minimum(A.max(2), B.max(2)) - np.maximum(A.min(2), B.min(2)) > 1e-07).all(1)]:
            bad.add((str(names[L[i]]), str(names[L[j]]), str(np.round(key, 4))))
    assert not bad, sorted(bad)
for name in counts:
    q, names = exported(name)
    p = q.reshape(-1, 3)
    assert len(q) == counts[name][0]
    if name.startswith('lod'):
        testplanes(q, names)
        continue
    assert len(q) <= dict(outside=3000, inside=6000, closed=200)[name]
    testplanes(q, names)
    if name == 'outside':
        assert (p.min(0) >= [-4.4, -1e-05, -6.7]).all() and (p.max(0) <= [4.4, 6, 2.1]).all()
        for a, h in [(-2.795, -1.755), (-0.425, 1.175)]:
            mask = (q[:, :, 0].min(1) < h) & (q[:, :, 0].max(1) > a) & (q[:, :, 2].max(1) > 1.075)
            assert not mask.any(), names[mask]
    else:
        assert p[:, 1].min() >= 0 and p[:, 1].max() <= 2.84
        assert p[:, 2].min() > -2.265
        assert not ((p[:, 0] > -2.795) & (p[:, 0] < -1.755) & (p[:, 2] > 0.975)).any()
        bounds = [(-3.025, 1.075), (1.175, 1.075), (1.4046, 1.0293), (1.5993, 0.8993), (1.7293, 0.7046), (1.775, 0.475), (1.775, -2.325), (-3.025, -2.325)]
        for (x, z), (X, Z) in zip(bounds, bounds[1:] + bounds[:1]):
            assert np.max((X - x) * (p[:, 2] - z) - (Z - z) * (p[:, 0] - x)) <= 0
        if name == 'inside':
            for key, pos in stands.items():
                mask = ((q.max(1) > V(pos) - [0.3, -1e-05, 0.3]) & (q.min(1) < V(pos) + [0.3, 1.75, 0.3])).all(1)
                assert not mask.any(), (key, names[mask])
    print(name, 'passed geometry bounds', flush=True)
