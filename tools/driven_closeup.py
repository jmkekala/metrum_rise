#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Turns a close-up vehicle GLB with named parts and plain materials into the two-surface mesh and
the maps of `[vehicle.closeup]` (docs/vehicles.md "Close-up of the driven vehicle"). Needs numpy
and Pillow.

    tools/driven_closeup.py <closeup.glb> <asset folder> <name>

A material's colour, roughness and metal become one square of three small maps, and its lamp id is
the number its name ends in (`lamp_red_3`). Parts named `wheel_*` get the wheel ids 1 to 4,
the rear doors 9 and 10, and a stretcher that the medics can take out 11. A sweeper's disc brushes
get 12 and 13, the arms that carry them 14 and 15 and the arms' hoses 16 and 17, left first. A car's
back doors, with their glass and trim, get 18 and 19, and the passenger's door of a lorry gets 19 too.
A lorry's roller shutter gets 21. A garbage truck's tailgate
gets 22, the lifter on it 23 and the packer in it 24. The driver's own door gets 25. The driver gets 20: whatever is of the WORN materials and near the
skin, so that they can leave the seat.
A material named `paint_car` takes the colour the player picks, multiplied by its own, which is near
white.

A material whose colour is a picture keeps its own texture coordinates. All such materials share one
square picture, with its roughness and metal beside it, and the squares of the plain ones take its
lower right corner, which must be free (128 px)."""
import io
import json
import os
import re
import struct
import sys

import numpy as np
from PIL import Image

PARTS = {"wheel_front_left": 1, "wheel_front_right": 2, "wheel_rear_left": 3, "wheel_rear_right": 4,
         "door_rear_left": 9, "door_rear_right": 10, "stretcher_inside": 11,
         "brush_left": 12, "brush_bristles_left": 12, "brush_right": 13, "brush_bristles_right": 13,
         "door_back_left": 18, "door_back_glass_left": 18, "door_back_trim_left": 18,
         "door_back_right": 19, "door_back_glass_right": 19, "door_back_trim_right": 19,
         "door_cab_right": 19, "door_cab_glass_right": 19, "door_cab_trim_right": 19, "door_cab_lining_right": 19,
         "shutter": 21,
         "door_front_left": 25, "door_front_glass_left": 25, "door_front_trim_left": 25, "door_front_lining_left": 25,
         "tailgate": 22, "lifter": 23, "packer_slide": 24, "packer_blade": 24,
         "brush_arm_left": 14, "brush_arm_right": 15, "brush_hoses_left": 16, "brush_hoses_right": 17}
DRIVER = 20
# What a driver is made of, but no cloth of the cabin's; and how far to the side of their middle they reach.
WORN = re.compile(r"cloth_(?!head|carpet|strap)|skin_tone|trim_black_boot")
DRIVER_REACH_M = 0.55
CELL, SIDE = 16, 8
LIT = {"white": (255, 250, 238), "amber": (255, 150, 24), "red": (255, 28, 20), "blue": (20, 70, 255)}
# What a material is made of, by the first name its own begins with: driven_stuff.gdshaderinc gives
# each its grain.
STUFF = {"tyre": 1, "rim": 2, "alu": 2, "paint_": 3, "trim_black": 4, "seal": 4, "floor": 4, "lining": 4,
         "seat": 5, "blanket": 5, "cloth": 5, "lamp_bowl": 7, "lamp_": 6, "beacon": 6, "skin": 8,
         "work_": 9, "body_": 9, "reflect_": 6, "steel_": 10, "bristle": 11, "hose": 12}
# The car's own paint: the third id byte is then over 127, and its low bits are still the class.
PAINTED, PAINTED_FACE = "paint_car", 128
TYPES = {5121: np.uint8, 5123: np.uint16, 5125: np.uint32, 5126: np.float32}
WIDTH = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}


def srgb(c):
    c = min(max(c, 0.0), 1.0)
    return round(255 * (12.92 * c if c <= 0.0031308 else 1.055 * c ** (1 / 2.4) - 0.055))


def read(path):
    raw = open(path, "rb").read()
    size = struct.unpack_from("<I", raw, 12)[0]
    return json.loads(raw[20:20 + size]), raw[28 + size:]


def accessor(doc, data, index):
    a = doc["accessors"][index]
    view = doc["bufferViews"][a["bufferView"]]
    kind, width = np.dtype(TYPES[a["componentType"]]), WIDTH[a["type"]]
    start = view.get("byteOffset", 0) + a.get("byteOffset", 0)
    step = view.get("byteStride", kind.itemsize * width)
    return np.ndarray((a["count"], width), kind, data, start, (step, kind.itemsize)).copy()


def picture(doc, data, texture):
    """The picture of a material's texture slot, or None."""
    if texture is None:
        return None
    view = doc["bufferViews"][doc["images"][doc["textures"][texture["index"]]["source"]]["bufferView"]]
    start = view.get("byteOffset", 0)
    return np.asarray(Image.open(io.BytesIO(data[start:start + view["byteLength"]])).convert("RGB"))


def matrix(node):
    if "matrix" in node:
        return np.array(node["matrix"], float).reshape(4, 4).T
    x, y, z, w = node.get("rotation", (0, 0, 0, 1))
    turn = np.array([[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
                     [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                     [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]])
    out = np.eye(4)
    out[:3, :3] = turn * np.array(node.get("scale", (1, 1, 1)))
    out[:3, 3] = node.get("translation", (0, 0, 0))
    return out


def inside_out(chunks):
    """Which faces belong to a closed part whose faces look inward, for the (points, faces) `chunks`
    of one mesh. The game draws only the fronts; Blender shows both and hides the mistake."""
    points = np.vstack([p for p, _ in chunks])
    starts = np.cumsum([0] + [len(p) for p, _ in chunks])
    _, weld = np.unique(np.round(points, 4), axis=0, return_inverse=True)
    faces = np.vstack([f.astype(np.int64) + start for (_, f), start in zip(chunks, starts)])
    corners = weld.reshape(-1)[faces]
    root = np.arange(corners.max() + 1)
    while True:
        low = root[corners].min(1)
        after = root.copy()
        np.minimum.at(after, corners.reshape(-1), np.repeat(low, 3))
        if (after == root).all():
            break
        root = after
    part = root[corners[:, 0]]
    middle = points.mean(0)
    a, b, c = (points[faces[:, k]] - middle for k in range(3))
    volume = np.bincount(part, (np.cross(a, b) * c).sum(1), len(root))
    edges = np.sort(np.vstack([corners[:, [0, 1]], corners[:, [1, 2]], corners[:, [2, 0]]]), 1)
    _, index, uses = np.unique(edges, axis=0, return_inverse=True, return_counts=True)
    open_edges = np.bincount(np.tile(part, 3), uses[index.reshape(-1)] % 2, len(root))
    flip = ((volume < 0) & (open_edges == 0))[part]
    return np.split(flip, np.cumsum([len(f) for _, f in chunks])[:-1])


def seat_driver(surfaces):
    """Gives the driver's faces their part. Their hair marks where black is what they wear on their ears."""
    skin = [s[0][s[2].reshape(-1)] for s in surfaces[False] if s[-1] == "skin_tone"]
    if not skin:
        return
    middle = np.median(np.vstack(skin)[:, 0])
    hair = np.vstack([s[0][s[2].reshape(-1)] for s in surfaces[False] if s[-1] == "cloth_hair"])
    low, high = hair.min(0) - 0.03, hair.max(0) + 0.03
    count = 0
    for i, (points, normals, faces, cell, part, lamp, stuff, own_uv, base) in enumerate(list(surfaces[False])):
        centres = points[faces].mean(1)
        if WORN.match(base):
            theirs = np.abs(centres[:, 0] - middle) < DRIVER_REACH_M
        elif base == "trim_black":
            theirs = ((centres > low) & (centres < high)).all(1)
        else:
            continue
        if part == 0 and theirs.any():
            count += int(theirs.sum())
            for own, chosen in ((part, ~theirs), (DRIVER, theirs)):
                used, turned = np.unique(faces[chosen], return_inverse=True)
                surfaces[False].append((points[used], normals[used], turned.reshape(-1, 3).astype(np.uint32), cell, own,
                                        lamp, stuff, None if own_uv is None else own_uv[used], base))
            surfaces[False][i] = None
    surfaces[False] = [s for s in surfaces[False] if s is not None and len(s[2])]
    print("driver", count, "triangles")


def main():
    source, folder, name = sys.argv[1:4]
    doc, data = read(source)
    kinds = {}
    surfaces = {False: [], True: []}
    turned = {}
    pictures = {}

    def walk(index, parent, part):
        node = doc["nodes"][index]
        here = parent @ matrix(node)
        part = PARTS.get(node["name"], part)
        chunks = doc["meshes"][node["mesh"]]["primitives"] if "mesh" in node else []
        flips = inside_out([(accessor(doc, data, p["attributes"]["POSITION"]).astype(float),
                             accessor(doc, data, p["indices"]).reshape(-1, 3)) for p in chunks]) if chunks else []
        for primitive, flip in zip(chunks, flips):
            material = doc["materials"][primitive["material"]]
            base = re.sub(r"\.\d+$", "", material["name"])
            cell = kinds.setdefault(base, (len(kinds), material))[0]
            number = re.search(r"_(\d+)$", base)
            lamp = int(number[1]) if number and not base.startswith("glass") else 0
            at = primitive["attributes"]
            points = accessor(doc, data, at["POSITION"]).astype(float) @ here[:3, :3].T + here[:3, 3]
            normals = accessor(doc, data, at["NORMAL"]).astype(float) @ np.linalg.inv(here[:3, :3])
            normals /= np.maximum(np.linalg.norm(normals, axis=1, keepdims=True), 1e-9)
            faces = accessor(doc, data, primitive["indices"]).reshape(-1, 3).astype(np.uint32)
            # A turned face takes its own corners, for their normals turn with it.
            own = np.unique(faces[flip])
            swap = np.arange(len(points), dtype=np.uint32)
            swap[own] = len(points) + np.arange(len(own), dtype=np.uint32)
            points, normals = np.vstack([points, points[own]]), np.vstack([normals, -normals[own]])
            faces[flip] = swap[faces[flip]][:, ::-1]
            if flip.any():
                turned[node["name"]] = turned.get(node["name"], 0) + int(flip.sum())
            own_uv = None
            pbr = material.get("pbrMetallicRoughness", {})
            if "baseColorTexture" in pbr:
                own_uv = accessor(doc, data, at["TEXCOORD_0"]).astype(float)
                own_uv = np.vstack([own_uv, own_uv[own]])
                pictures["albedo"] = picture(doc, data, pbr["baseColorTexture"])
                pictures["orm"] = picture(doc, data, pbr["metallicRoughnessTexture"])
            glass = material.get("alphaMode") == "BLEND"
            stuff = next((v for k, v in STUFF.items() if base.startswith(k)), 0)
            if base.startswith(PAINTED):
                stuff += PAINTED_FACE
            surfaces[glass].append((points, normals, faces, cell, part, lamp, stuff, own_uv, base))
        for child in node.get("children", []):
            walk(child, here, part)

    for root in doc["scenes"][doc.get("scene", 0)]["nodes"]:
        walk(root, np.eye(4), 0)
    print("turned right side out:", turned or "nothing")
    seat_driver(surfaces)
    assert len(kinds) <= SIDE * SIDE, "too many materials"

    size = len(pictures["albedo"]) if pictures else SIDE * CELL
    corner = size - SIDE * CELL
    maps = {k: np.zeros((size, size, 4 if k == "albedo" else 3), np.uint8) for k in ("albedo", "orm", "emission")}
    for kind, pixels in pictures.items():
        maps[kind][:, :, :3] = pixels
        maps[kind][:, :, 3:] = 255
    for base, (cell, material) in kinds.items():
        pbr = material.get("pbrMetallicRoughness", {})
        colour = pbr.get("baseColorFactor", (1, 1, 1, 1))
        lit = next((v for k, v in LIT.items() if k in base.split("_")), (0, 0, 0))
        top, left = corner + cell // SIDE * CELL, corner + cell % SIDE * CELL
        square = np.s_[top:top + CELL, left:left + CELL]
        maps["albedo"][square] = [*map(srgb, colour[:3]), round(255 * colour[3])]
        maps["orm"][square] = [255, round(255 * pbr.get("roughnessFactor", 1)), round(255 * pbr.get("metallicFactor", 1))]
        maps["emission"][square] = lit if re.search(r"_\d+$", base) else (0, 0, 0)
    for kind, pixels in maps.items():
        Image.fromarray(pixels).save(os.path.join(folder, f"{name}_closeup_{kind}.png"), optimize=True)

    out, views, accessors, primitives = bytearray(), [], [], []

    def put(array, kind, normalized=False):
        array = np.ascontiguousarray(array)
        views.append({"buffer": 0, "byteOffset": len(out), "byteLength": array.nbytes})
        entry = {"bufferView": len(views) - 1, "type": kind, "count": len(array),
                 "componentType": next(k for k, v in TYPES.items() if v == array.dtype.type)}
        if normalized:
            entry["normalized"] = True
        if kind == "VEC3":
            entry["min"], entry["max"] = array.min(0).tolist(), array.max(0).tolist()
        accessors.append(entry)
        out.extend(array.tobytes())
        out.extend(b"\0" * (-len(out) % 4))
        return len(accessors) - 1

    for glass in (False, True):
        rows, faces, count = [], [], 0
        for points, normals, triangles, cell, part, lamp, stuff, own_uv, _ in surfaces[glass]:
            uv = own_uv
            if uv is None:
                uv = np.full((len(points), 2), ((corner + (cell % SIDE + 0.5) * CELL) / size,
                                                (corner + (cell // SIDE + 0.5) * CELL) / size))
            ids = np.full((len(points), 4), (part, lamp, stuff, 255))
            rows.append(np.hstack([points, normals, uv, ids]))
            faces.append(triangles + count)
            count += len(points)
        # Corners that are now alike are shared.
        rows, index = np.unique(np.round(np.vstack(rows), 5), axis=0, return_inverse=True)
        faces = index.reshape(-1)[np.vstack(faces)].astype(np.uint32)
        normals = rows[:, 3:6]
        side = np.where(np.abs(normals[:, 1:2]) < 0.9, [[0.0, 1.0, 0.0]], [[1.0, 0.0, 0.0]])
        tangents = np.cross(side, normals)
        tangents /= np.maximum(np.linalg.norm(tangents, axis=1, keepdims=True), 1e-9)
        primitives.append({
            "attributes": {
                "POSITION": put(rows[:, :3].astype(np.float32), "VEC3"),
                "NORMAL": put(normals.astype(np.float32), "VEC3"),
                "TANGENT": put(np.hstack([tangents, np.ones((len(rows), 1))]).astype(np.float32), "VEC4"),
                "TEXCOORD_0": put(rows[:, 6:8].astype(np.float32), "VEC2"),
                "COLOR_0": put(rows[:, 8:].astype(np.uint8), "VEC4", True),
            },
            "indices": put(faces.reshape(-1), "SCALAR"), "material": int(glass)})
        print("glass" if glass else "body", len(faces), "triangles", len(rows), "vertices")
    text = json.dumps({
        "asset": {"version": "2.0", "generator": "tools/driven_closeup.py"}, "scene": 0,
        "scenes": [{"nodes": [0]}], "nodes": [{"name": name, "mesh": 0}],
        "meshes": [{"name": name, "primitives": primitives}],
        "materials": [{"name": "body"}, {"name": "glass", "alphaMode": "BLEND"}],
        "buffers": [{"byteLength": len(out)}], "bufferViews": views, "accessors": accessors,
    }, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    with open(os.path.join(folder, f"{name}_closeup.glb"), "wb") as f:
        f.write(struct.pack("<III", 0x46546C67, 2, 28 + len(text) + len(out)))
        f.write(struct.pack("<II", len(text), 0x4E4F534A) + text)
        f.write(struct.pack("<II", len(out), 0x004E4942) + out)


main()
