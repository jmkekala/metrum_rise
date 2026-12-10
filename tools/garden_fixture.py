#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""A synthetic garden family for the tests of `VEG-41` (never a plant the game offers).

Usage: python3 tools/garden_fixture.py <models root>   # writes the family's export folders
       python3 tools/garden_fixture.py <models root> --godot godot/tests/fixtures/garden
                                                       # and converts it for the Godot tests

Two members of one family in the models repository's layout and contract (CLAUDE.md,
"Vegetation"): `testi_pensas`, a 1.2 m shrub of three tiers, and `testi_puu`, a 5 m tree of four.
Each tier's cards sample a cell of its own flat colour (TIER_COLOURS), so a still or a pixel
probe tells the tiers apart, and the cells' alpha is a soft-edged disc with a fine ring, which the
per-cell mips have to keep. The PNGs cycle through all five PNG filters row by row. The sidecars
state every hash and the vegetation block as the consumer reads it (`rect_px` is x, y, width,
height in mip-0 pixels from the top left; `switch_px` of tier n is the screen height LOD n takes
over at, none for LOD0). Deterministic: the same call writes the same bytes.
"""

import argparse
import hashlib
import json
from pathlib import Path
import struct
import zlib

import numpy as np

FAMILY = "testi"
MEMBERS = {"testi_pensas": "shrub", "testi_puu": "tree"}
# Flat sRGB colours of the tier cells: LOD0 red, LOD1 green, LOD2 blue, LOD3 yellow.
TIER_COLOURS = ((200, 40, 40), (40, 200, 40), (40, 60, 220), (220, 200, 30))
# Cell rectangles (x, y, width, height) in the cutout atlas, one per tier, deliberately not
# aligned to every mip and of different sizes; the gaps between them are clear. The atlas is a
# quarter of the contract's 1024 so the Godot tests' copy stays small (CUTOUT_SIZE).
CELLS = ((0, 0, 100, 100), (112, 0, 80, 80), (0, 112, 64, 64), (130, 130, 75, 75))
CUTOFF = 0.5
SIZE = 256
OPAQUE_SIZE = 64
SWITCH_PX = (None, 150, 50, 12)
# Card pairs per tier: back-to-back crossed pairs on the tier's own cell.
PAIRS = {"shrub": (40, 12, 3), "tree": (120, 40, 12, 3)}
HEIGHTS = {"shrub": 1.2, "tree": 5.0}


def write_png(path, pixels):
    """RGB or RGBA PNG whose rows cycle through filters 0 to 4."""
    height, width, channels = pixels.shape
    raw = pixels.reshape(height, width * channels).astype(np.int64)
    lines = []
    for y in range(height):
        kind, row = y % 5, raw[y]
        prior = raw[y - 1] if y else np.zeros_like(row)
        left = np.concatenate((np.zeros(channels, np.int64), row[:-channels]))
        upper_left = np.concatenate((np.zeros(channels, np.int64), prior[:-channels]))
        if kind == 0:
            predicted = np.zeros_like(row)
        elif kind == 1:
            predicted = left
        elif kind == 2:
            predicted = prior
        elif kind == 3:
            predicted = (left + prior) // 2
        else:
            p = left + prior - upper_left
            pa, pb, pc = np.abs(p - left), np.abs(p - prior), np.abs(p - upper_left)
            predicted = np.where((pa <= pb) & (pa <= pc), left, np.where(pb <= pc, prior, upper_left))
        lines.append(bytes([kind]) + ((row - predicted) % 256).astype(np.uint8).tobytes())

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))
    colour = {3: 2, 4: 6}[channels]
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">2I5B", width, height, 8, colour, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(b"".join(lines), 9)) + chunk(b"IEND", b""))


def cutout_atlas():
    """The cells' flat colours over a clear atlas whose colour under the holes is the cell's."""
    atlas = np.zeros((SIZE, SIZE, 4), np.uint8)
    for (x, y, w, h), colour in zip(CELLS, TIER_COLOURS):
        yy, xx = np.mgrid[0:h, 0:w]
        r = np.hypot((xx + 0.5) / w - 0.5, (yy + 0.5) / h - 0.5) * 2.0
        # A disc fading out over its rim, and a fine ring of four texels inside it.
        alpha = np.clip((0.85 - r) / 0.15, 0.0, 1.0)
        alpha = np.where((r > 0.55) & (r < 0.55 + 4.0 / w), 0.0, alpha)
        atlas[y:y + h, x:x + w, :3] = colour
        atlas[y:y + h, x:x + w, 3] = np.rint(alpha * 255).astype(np.uint8)
    return atlas


def opaque(colour, channels=3):
    image = np.zeros((OPAQUE_SIZE, OPAQUE_SIZE, channels), np.uint8)
    image[...] = colour[:channels]
    return image


def glb(document, binary):
    encoded = json.dumps(document, separators=(",", ":"), sort_keys=True).encode()
    encoded += b" " * (-len(encoded) % 4)
    binary += b"\0" * (-len(binary) % 4)
    body = struct.pack("<I4s", len(encoded), b"JSON") + encoded + struct.pack("<I4s", len(binary), b"BIN\0") + binary
    return struct.pack("<4sII", b"glTF", 2, 12 + len(body)) + body


def cards(pairs, height, radius, cell):
    """Back-to-back crossed card pairs on one cell: positions, normals, uv, uv2, colours, indices."""
    x, y, w, h = cell
    u0, v0, u1, v1 = x / SIZE, y / SIZE, (x + w) / SIZE, (y + h) / SIZE
    out = {k: [] for k in ("p", "n", "uv", "uv2", "c", "i")}
    for k in range(pairs):
        angle = k * 2.39996323
        cx, cz = np.cos(angle) * radius * 0.5 * (k % 3) / 2, np.sin(angle) * radius * 0.5 * (k % 3) / 2
        size = radius * 0.8
        base = height * (0.25 + 0.5 * ((k * 7) % 5) / 4)
        d = np.array([np.cos(angle * 1.7), 0.0, np.sin(angle * 1.7)])
        outward = np.array([cx, 0.6, cz])
        outward /= np.linalg.norm(outward)
        for face in (1.0, -1.0):
            start = len(out["p"])
            offset = np.array([-d[2], 0.0, d[0]]) * 0.00025 * face
            for (a, b), (u, v) in zip(((-1, 0), (1, 0), (1, 1), (-1, 1)), ((u0, v1), (u1, v1), (u1, v0), (u0, v0))):
                p = np.array([cx, base - size * 0.5, cz]) + d * a * size * 0.5 + np.array([0, b * size, 0]) + offset
                out["p"].append(p)
                out["n"].append(outward)
                out["uv"].append((u, v))
                out["uv2"].append(((k * 0.137) % 1.0, 0.0 if b == 0 else 1.0))
                weight = 0.25 * min(max(p[1] / height, 0.0), 1.0)
                out["c"].append((0.8, 0.8, 0.8, weight))
            quad = (0, 1, 2, 0, 2, 3) if face > 0 else (0, 2, 1, 0, 3, 2)
            out["i"].extend(start + q for q in quad)
    return out


def stem(height, radius):
    """A square stem on the opaque atlas, its foot on the pivot."""
    out = {k: [] for k in ("p", "n", "uv", "uv2", "c", "i")}
    corners = [(-radius, -radius), (radius, -radius), (radius, radius), (-radius, radius)]
    for side in range(4):
        (ax, az), (bx, bz) = corners[side], corners[(side + 1) % 4]
        normal = np.array([(ax + bx) * 0.5, 0.0, (az + bz) * 0.5])
        normal /= np.linalg.norm(normal)
        start = len(out["p"])
        for (x, z), y, uv in (((ax, az), 0, (0, 1)), ((bx, bz), 0, (1, 1)), ((bx, bz), height, (1, 0)),
                              ((ax, az), height, (0, 0))):
            out["p"].append(np.array([x, y, z]))
            out["n"].append(normal)
            out["uv"].append(uv)
            out["uv2"].append((0.0, 0.0))
            out["c"].append((1.0, 1.0, 1.0, 0.0))
        out["i"].extend(start + q for q in (0, 2, 1, 0, 3, 2))
    return out


def tier_glb(member, kind, tier):
    height = HEIGHTS[kind]
    radius = height * 0.4 if kind == "shrub" else height * 0.35
    parts = [(member, stem(height * (0.4 if tier < 2 else 0.2), 0.02 * height)),
             (f"{member}_cutout", cards(PAIRS[kind][tier], height, radius, CELLS[tier]))]
    if tier == len(PAIRS[kind]) - 1:
        parts = parts[1:2]
        parts.insert(0, (member, stem(0.0001, 0.0001)))
    binary, views, accessors, primitives = b"", [], [], []

    def add(values, component, kind_):
        nonlocal binary
        data = np.asarray(values, {5126: np.float32, 5123: np.uint16}[component])
        views.append({"buffer": 0, "byteOffset": len(binary), "byteLength": data.nbytes})
        acc = {"bufferView": len(views) - 1, "componentType": component, "count": len(data), "type": kind_}
        if kind_ == "VEC3" and component == 5126 and len(data) and data.ndim == 2:
            acc["min"], acc["max"] = data.min(axis=0).tolist(), data.max(axis=0).tolist()
        accessors.append(acc)
        binary += data.tobytes() + b"\0" * (-data.nbytes % 4)
        return len(accessors) - 1

    for material, (_, part) in enumerate(parts):
        primitives.append({"attributes": {
            "POSITION": add(part["p"], 5126, "VEC3"), "NORMAL": add(part["n"], 5126, "VEC3"),
            "TEXCOORD_0": add(part["uv"], 5126, "VEC2"), "TEXCOORD_1": add(part["uv2"], 5126, "VEC2"),
            "COLOR_0": add(part["c"], 5126, "VEC4")}, "indices": add(part["i"], 5123, "SCALAR"),
            "material": material, "mode": 4})
    document = {
        "asset": {"version": "2.0", "generator": "tools/garden_fixture.py"},
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"name": member, "mesh": 0}],
        "meshes": [{"name": member, "primitives": primitives}],
        "materials": [{"name": member, "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}},
                      {"name": f"{member}_cutout", "alphaMode": "MASK", "alphaCutoff": CUTOFF,
                       "pbrMetallicRoughness": {"baseColorTexture": {"index": 1},
                                                "metallicRoughnessTexture": {"index": 2}}}],
        "images": [{"uri": f"{member}_albedo_kesa.png"}, {"uri": f"{member}_cutout_albedo_kesa.png"},
                   {"uri": f"{member}_cutout_orm.png"}],
        "textures": [{"source": 0}, {"source": 1}, {"source": 2}],
        "buffers": [{"byteLength": len(binary) + (-len(binary) % 4)}],
        "bufferViews": views, "accessors": accessors,
    }
    triangles = sum(len(part["i"]) // 3 for _, part in parts)
    return glb(document, binary), triangles


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def build(root):
    """Writes both members' export folders under `root/vegetation/`; returns their paths."""
    atlas = cutout_atlas()
    textures = {
        "albedo_kesa": opaque((120, 90, 60)), "normal": opaque((128, 128, 255)),
        "orm": opaque((255, 230, 0)), "cutout_normal": opaque((128, 128, 255)),
        "cutout_orm": opaque((255, 165, 0)),
    }
    exports = {}
    for member, kind in MEMBERS.items():
        export = root / "vegetation" / ("shrubs" if kind == "shrub" else "trees") / member / "export"
        export.mkdir(parents=True, exist_ok=True)
        write_png(export / f"{member}_cutout_albedo_kesa.png", atlas)
        for name, image in textures.items():
            write_png(export / f"{member}_{name}.png", image)
        lods = []
        for tier in range(len(PAIRS[kind])):
            data, triangles = tier_glb(member, kind, tier)
            path = export / f"{member}_lod{tier}.glb"
            path.write_bytes(data)
            lods.append({"file": path.name, "triangles": triangles, "sha256": digest(path)})
        height = HEIGHTS[kind]
        cells = [{"id": f"tier{n}", "role": "far" if n == len(PAIRS[kind]) - 1 else "leaf",
                  "material": "cutout", "rect_px": list(rect),
                  "coverage": round(float(np.mean(atlas[rect[1]:rect[1] + rect[3], rect[0]:rect[0] + rect[2], 3]
                                                  >= 128)), 4),
                  "mean_rgb": [round(((c / 255 + 0.055) / 1.055) ** 2.4, 4) for c in colour]}
                 for n, (rect, colour) in enumerate(zip(CELLS[:len(PAIRS[kind])], TIER_COLOURS))]
        facts = {
            "schema": "metrum-model-facts", "version": 4, "name": member,
            "path": str(export.parent.relative_to(root)),
            "source": {"commit": "0" * 40, "dirty": False, "blender": "fixture"},
            "license": "CC-BY-4.0",
            "bounds": {"min": [-height * 0.4, 0.0, -height * 0.4], "max": [height * 0.4, height, height * 0.4]},
            "footprint": [], "storeys": [], "dwellings": 0, "doors": [], "lods": lods,
            "textures": {role: {"file": f"{member}_{role}.png", "sha256": digest(export / f"{member}_{role}.png")}
                         for role in ("normal", "orm", "cutout_normal", "cutout_orm")},
            "cutout": {"file": f"{member}_cutout_albedo_kesa.png", "alpha_cutoff": CUTOFF, "coverage": 0.0,
                       "texels_per_m": [512.0, 512.0], "cell_px": None, "cell_m": None},
            "variants": [{"id": "kesa", "albedo": f"{member}_albedo_kesa.png",
                          "sha256": digest(export / f"{member}_albedo_kesa.png"),
                          "cutout": {"file": f"{member}_cutout_albedo_kesa.png",
                                     "sha256": digest(export / f"{member}_cutout_albedo_kesa.png")}}],
            "default_variant": "kesa", "hero": False,
            "vegetation": {
                "kind": kind, "height_m": height,
                "crown": {"width_x_m": height * 0.8, "width_z_m": height * 0.8, "base_y_m": height * 0.2,
                          "centre": [0.0, height * 0.6, 0.0]},
                "stem": {"count": 1, "radius_m": round(0.02 * height, 4), "spread_radius_m": round(0.02 * height, 4)},
                "cells": cells, "fruit": {}, "cards": [{"pairs": p, "area_m2": 0.0} for p in PAIRS[kind]],
                "alpha_cutoff": CUTOFF,
                "wind": {"version": 1, "channels": {"COLOR_0.a": "sway_weight", "TEXCOORD_1.x": "branch_phase",
                                                    "TEXCOORD_1.y": "flutter"}},
                "tiers": [{"keeps": f"tier {n}", "switch_px": SWITCH_PX[n]} for n in range(len(PAIRS[kind]))],
            },
        }
        (export / f"{member}.model.json").write_text(json.dumps(facts, indent=1, sort_keys=True) + "\n")
        exports[member] = export
    return exports


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("root", type=Path)
    parser.add_argument("--godot", type=Path, help="also convert the family into this folder")
    args = parser.parse_args()
    build(args.root)
    if args.godot:
        from prepare_garden_models import prepare
        families = {member: FAMILY for member in MEMBERS}
        prepare(args.root, list(MEMBERS), args.godot, families=families, cutout_size=SIZE)


if __name__ == "__main__":
    main()
