#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Turn the models repository's garden and yard plants into the game's assets (`VEG-41`).

Usage: python3 tools/prepare_garden_models.py <models root> [member ...] [--output DIR]

Reads each member's `export/` folder under `<root>/vegetation/{shrubs,trees}/<member>/` and its
facts sidecar (version 4 with the `vegetation` block; the models repository's CLAUDE.md,
"Vegetation"), refuses a member that breaks the contract with the clause it breaks, and writes
into godot/assets/models/vegetation/garden/ (or DIR):

  <member>_lod<n>.glb          every tier, image, texture and sampler references removed as
                               prepare_tree_models.strip_glb does; the game binds its own
                               garden materials by the glTF material names.
  <family>_cutout_albedo.dds   the cutout albedo as RGBA8 with a complete mip chain made per
                               cell (cell_levels): no texel of one cell feeds another's.
  <family>_cutout_normal.png, <family>_cutout_orm.png, <family>_albedo.png,
  <family>_normal.png, <family>_orm.png
                               byte copies; the engine imports them with its own compression and
                               mips (the .import files written beside them: normal maps as normal
                               maps, sRGB only through the albedo's shader hint).
  garden.json                  what the game reads: the members in FAMILIES' fixed order up to the
                               last one imported, their families, tiers, sizes, cells and cutoff;
                               a member of that order not imported yet holds its slot as
                               {"name", "family", "reserved": true} (no files: the game draws and
                               plants nothing for it). A member's slot is its place in FAMILIES, so
                               its bush variant is GARDEN_FIRST_VARIANT plus that place whatever
                               is imported when, and no stored brush pin or saved plant moves.

The members of a family share one texture set (each member's export carries a copy under its own
name; the copies must be equal). Deterministic: NumPy only, sorted keys, no timestamps; the same
input twice gives the same bytes.
"""

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import struct

import numpy as np

from bake_foliage_atlas import write_dds
from bake_tree_impostors import correct_filtered, filtered_coverage
from prepare_tree_models import MODELS, flood, linear, read_png, srgb_bytes, strip_glb

OUTPUT = MODELS / "garden"
# The garden families: member -> family, in the fixed order of the members' slots (`VEG-41`,
# round V41c: garden.json's members, the game's bush variants from GARDEN_FIRST_VARIANT, and
# saves record a slot). Never reorder or drop an entry; a new member is appended. A member not
# listed here is refused; one listed is imported only when named or already imported.
FAMILIES = {
    "punaherukka": "punaherukka",
    "punaherukka_nuori": "punaherukka",
    "omenapuu_vanha": "omenapuu",
    "omenapuu_kalteva": "omenapuu",
    "omenapuu_nuori": "omenapuu",
}
# Triangle ceilings per tier, both card faces counted (contract, "Frame, pivot and tiers").
CEILINGS = {"shrub": (1500, 400, 60), "tree": (4000, 1200, 250, 24)}
# Attributes every primitive carries (wind version 1) and those the contract forbids.
REQUIRED_ATTRIBUTES = ("POSITION", "NORMAL", "TEXCOORD_0", "TEXCOORD_1", "COLOR_0")
ALLOWED_ATTRIBUTES = set(REQUIRED_ATTRIBUTES) | {"TANGENT"}
# How far a tier's plan bounds may reach past LOD0's, as a share of LOD0's half extent.
PLAN_GROWTH = 1.10
CUTOUT_SIZE = 1024
WIND_VERSION = 1
TEXTURE_ROLES = ("albedo", "normal", "orm", "cutout_normal", "cutout_orm")
CREDITS = """Garden and yard plants (punaherukka, omenapuu and their younger forms): original work from
the Metrum Rise models repository (vegetation/), prepared by tools/prepare_garden_models.py.
No third-party images or meshes are used.
Licensed under CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/); credit as
"<asset name>" from Metrum Rise. The build scripts are code, GPL-3.0-or-later.
"""


class Refused(Exception):
    """A member that breaks the contract; the message names the clause."""


def refuse(member, clause, detail):
    raise Refused(f"{member}: {clause}: {detail}")


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


# --- glTF -------------------------------------------------------------------------------------

COMPONENTS = {5120: np.int8, 5121: np.uint8, 5122: np.int16, 5123: np.uint16, 5125: np.uint32,
              5126: np.float32}
WIDTHS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}


def read_glb(path):
    """The JSON document and binary chunk of a GLB."""
    data = path.read_bytes()
    magic, version, _ = struct.unpack_from("<4sII", data, 0)
    if magic != b"glTF" or version != 2:
        raise ValueError(f"{path}: not a glTF 2 binary")
    json_length, _ = struct.unpack_from("<I4s", data, 12)
    document = json.loads(data[20:20 + json_length])
    rest = data[20 + json_length:]
    binary = rest[8:8 + struct.unpack_from("<I", rest, 0)[0]] if len(rest) >= 8 else b""
    return document, binary


def accessor(document, binary, index):
    """One accessor's elements as a count x width array (tightly packed or strided)."""
    acc = document["accessors"][index]
    view = document["bufferViews"][acc["bufferView"]]
    dtype = np.dtype(COMPONENTS[acc["componentType"]])
    width = WIDTHS[acc["type"]]
    stride = view.get("byteStride") or dtype.itemsize * width
    start = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
    raw = np.frombuffer(binary, np.uint8, count=stride * (acc["count"] - 1) + dtype.itemsize * width,
                        offset=start)
    rows = np.lib.stride_tricks.as_strided(raw, (acc["count"], dtype.itemsize * width), (stride, 1))
    return np.ascontiguousarray(rows).view(dtype).reshape(acc["count"], width)


def node_transform(node):
    if "matrix" in node:
        return tuple(round(float(v), 6) for v in node["matrix"])
    keys = (("translation", (0, 0, 0)), ("rotation", (0, 0, 0, 1)), ("scale", (1, 1, 1)))
    return tuple(round(float(v), 6) for key, default in keys for v in node.get(key, default))


def tier_facts(member, path, materials_named, cutoff):
    """Triangles, plan bounds and the mesh nodes' transforms of one tier, checked against the
    contract's materials and attributes."""
    document, binary = read_glb(path)
    materials = document.get("materials", [])
    names = [m.get("name") for m in materials]
    if sorted(names) != sorted(materials_named):
        refuse(member, "Materials and textures: two material slots", f"{path.name} has {names}")
    for material in materials:
        if material.get("doubleSided"):
            refuse(member, "Materials and textures: cards are never doubleSided",
                   f"{material['name']} in {path.name}")
        mode = material.get("alphaMode", "OPAQUE")
        if material["name"].endswith("_cutout"):
            if mode != "MASK":
                refuse(member, "Texture Requirements, Cutouts: MASK, never BLEND",
                       f"{material['name']} is {mode} in {path.name}")
            if abs(material.get("alphaCutoff", 0.5) - cutoff) > 1e-6:
                refuse(member, "Materials and textures: the consumer draws at the file's cutoff",
                       f"{path.name} cuts at {material.get('alphaCutoff', 0.5)}, the sidecar at {cutoff}")
        elif mode != "OPAQUE":
            refuse(member, "Materials and textures: the opaque slot", f"{material['name']} is {mode}")
    triangles, low, high = 0, np.full(3, np.inf), np.full(3, -np.inf)
    for mesh in document.get("meshes", []):
        for primitive in mesh["primitives"]:
            attributes = primitive["attributes"]
            missing = [a for a in REQUIRED_ATTRIBUTES if a not in attributes]
            extra = sorted(set(attributes) - ALLOWED_ATTRIBUTES)
            if missing or extra:
                refuse(member, "Vertex data (wind version 1): attributes",
                       f"{path.name} lacks {missing}, carries {extra}")
            if primitive.get("mode", 4) != 4:
                refuse(member, "Vertex data: triangles", f"{path.name} primitive mode {primitive['mode']}")
            positions = accessor(document, binary, attributes["POSITION"]).astype(np.float64)
            low, high = np.minimum(low, positions.min(axis=0)), np.maximum(high, positions.max(axis=0))
            count = (document["accessors"][primitive["indices"]]["count"] if "indices" in primitive
                     else len(positions))
            triangles += count // 3
    transforms = sorted({node_transform(n) for n in document.get("nodes", []) if "mesh" in n})
    return triangles, (low, high), transforms


# --- the per-cell mip chain -------------------------------------------------------------------

def cell_owners(size, cells):
    """Which cell owns each texel of mip 0 (-1: none). Cells must be disjoint and inside."""
    owner = np.full((size, size), -1, np.int32)
    for index, (x, y, w, h) in enumerate(cells):
        if x < 0 or y < 0 or w <= 0 or h <= 0 or x + w > size or y + h > size:
            raise ValueError(f"cell {index} {x, y, w, h} outside the {size} px atlas")
        if np.any(owner[y:y + h, x:x + w] >= 0):
            raise ValueError(f"cell {index} {x, y, w, h} overlaps another cell")
        owner[y:y + h, x:x + w] = index
    return owner


def owned_block(owner, index):
    """The rectangle of texels a cell owns at one level (rows, columns), or None."""
    rows, columns = np.nonzero((owner == index).any(axis=1))[0], np.nonzero((owner == index).any(axis=0))[0]
    if not len(rows):
        return None
    return slice(rows[0], rows[-1] + 1), slice(columns[0], columns[-1] + 1)


def cell_coverage_of(alpha, cutoff):
    """A cell's coverage as the sampler draws it: the share the alpha test keeps of the cell's
    texels filtered bilinearly (bake_tree_impostors.filtered_coverage, clamped at the cell's edge)."""
    return filtered_coverage(alpha, cutoff=cutoff)


# Blocks of at most this many texels are refined texel by texel after the scale: below it one
# scale step moves a symmetric cell's coverage by a ring of texels at once.
REFINE_TEXELS = 256


def correct_cell(raw, target, cutoff):
    """A cell's alpha at one mip: the smallest scale whose filtered coverage reaches `target`
    (bake_tree_impostors.correct_filtered); then, in a small block, kept texels are dropped just
    under the cutoff one at a time, faintest first, while that brings the coverage nearer."""
    alpha = correct_filtered(raw, target, cutoff=cutoff)
    if alpha.size > REFINE_TEXELS:
        return alpha
    below = int(np.ceil(cutoff * 255 - 1e-9)) - 1
    error = abs(cell_coverage_of(alpha, cutoff) - target)
    # Faintest kept texel first, ties in row-major order.
    for flat in np.lexsort((np.arange(alpha.size), alpha.reshape(-1))):
        y, x = divmod(int(flat), alpha.shape[1])
        if alpha[y, x] <= below:
            continue
        trial = alpha.copy()
        trial[y, x] = below
        trial_error = abs(cell_coverage_of(trial, cutoff) - target)
        if trial_error < error:
            alpha, error = trial, trial_error
    return alpha


def cell_levels(rgba, cells, cutoff):
    """Mip 0 unchanged, then every level from mip 0 directly, per cell.

    The padding rule: a texel of mip L belongs to the cell its centre lies in, and is made only
    from that cell's mip-0 texels inside its 2^L block (colour alpha-weighted in linear light,
    the plain mean where the block is clear; alpha the mean, then scaled so the cell keeps its
    mip-0 coverage at `cutoff` as the sampler filters it: correct_cell). A texel whose
    centre lies in no cell is clear, its colour flooded from the cells' texels around it. So no
    texel of one cell feeds another's at any mip; a cell narrower than a texel owns none there.
    """
    size = rgba.shape[0]
    owner0 = cell_owners(size, cells)
    alpha0 = rgba[..., 3].astype(np.float64)
    colour0 = linear(rgba[..., :3].astype(np.float64))
    targets = [cell_coverage_of(rgba[y:y + h, x:x + w, 3], cutoff) for x, y, w, h in cells]
    levels, step = [np.ascontiguousarray(rgba, dtype=np.uint8)], 2
    while step <= size:
        n = size // step
        owner = owner0[step // 2::step, step // 2::step]
        spread = np.repeat(np.repeat(owner, step, 0), step, 1)
        inside = ((owner0 == spread) & (spread >= 0)).astype(np.float64)

        def block(values):
            return values.reshape(n, step, n, step, *values.shape[2:]).sum(axis=(1, 3))

        weight = alpha0 / 255.0 * inside
        count = block(inside)
        weighted, plain = block(colour0 * weight[..., None]), block(colour0 * inside[..., None])
        total = block(weight)[..., None]
        colour = np.where(total > 0, weighted / np.maximum(total, 1e-12),
                          plain / np.maximum(count, 1)[..., None])
        raw = block(alpha0 * inside) / np.maximum(count, 1)
        alpha = np.zeros((n, n), np.uint8)
        for index, target in enumerate(targets):
            block = owned_block(owner, index)
            if block is not None:
                alpha[block] = correct_cell(raw[block], target, cutoff)
        if not (owner >= 0).any():
            # No cell holds a texel's centre any more: the level is clear, in the cells' mean.
            colour = np.broadcast_to(colour0[owner0 >= 0].mean(axis=0), colour.shape)
        elif (owner < 0).any():
            colour = flood(colour, owner >= 0)
        levels.append(np.dstack((srgb_bytes(colour), alpha)))
        step *= 2
    return levels


def cell_coverage(levels, cells, cutoff):
    """Per cell, per mip: (owned texels, coverage at `cutoff` as the sampler filters it)."""
    size = levels[0].shape[0]
    owner0 = cell_owners(size, cells)
    out = []
    for index in range(len(cells)):
        rows = []
        for level, image in enumerate(levels):
            step = size // image.shape[0]
            owner = owner0 if step == 1 else owner0[step // 2::step, step // 2::step]
            block = owned_block(owner, index)
            mine = image[..., 3][block] if block is not None else np.zeros((0, 0))
            rows.append((int(mine.size), cell_coverage_of(mine, cutoff) if mine.size else 0.0))
        out.append(rows)
    return out


# --- members ----------------------------------------------------------------------------------

def find_export(root, member):
    for kind in ("shrubs", "trees"):
        folder = root / "vegetation" / kind / member / "export"
        if folder.is_dir():
            return folder
    return None


def check_member(member, export):
    """The member's sidecar, checked against its files and the contract. Returns (facts, the
    family's texture paths by role, the cutout albedo path)."""
    facts_path = export / f"{member}.model.json"
    if not facts_path.exists():
        refuse(member, "Facts sidecar", f"{facts_path.name} missing")
    facts = json.loads(facts_path.read_text())
    if facts.get("schema") != "metrum-model-facts" or facts.get("version") != 4:
        refuse(member, "Facts sidecar: version 4", f"schema {facts.get('schema')} version {facts.get('version')}")
    vegetation = facts.get("vegetation")
    if not isinstance(vegetation, dict):
        refuse(member, "Facts sidecar: the vegetation block", "missing")
    kind = vegetation.get("kind")
    if kind not in CEILINGS:
        refuse(member, "Facts sidecar: kind is shrub or tree", repr(kind))
    if vegetation.get("wind", {}).get("version") != WIND_VERSION:
        refuse(member, "Vertex data (wind version 1)", f"wind {vegetation.get('wind')}")
    lods, tiers = facts.get("lods", []), vegetation.get("tiers", [])
    if len(lods) != len(CEILINGS[kind]) or len(tiers) != len(lods):
        refuse(member, "Frame, pivot and tiers: a shrub's three tiers or a tree's four",
               f"{len(lods)} files, {len(tiers)} tiers for a {kind}")
    # Every hash the sidecar states.
    hashed = [(lod["file"], lod["sha256"]) for lod in lods]
    hashed += [(t["file"], t["sha256"]) for t in facts.get("textures", {}).values()]
    for variant in facts.get("variants", []):
        hashed.append((variant["albedo"], variant["sha256"]))
        hashed.append((variant["cutout"]["file"], variant["cutout"]["sha256"]))
    for file, digest in hashed:
        path = export / file
        if not path.exists() or sha256(path) != digest:
            refuse(member, "Facts sidecar: every file's hash", f"{file} does not match")
    variant = next((v for v in facts.get("variants", []) if v["id"] == facts.get("default_variant")), None)
    if variant is None:
        refuse(member, "Materials and textures: one named variant", "no default variant")
    textures = facts.get("textures", {})
    for role in ("normal", "orm", "cutout_normal", "cutout_orm"):
        if role not in textures:
            refuse(member, "Materials and textures: both carry albedo, ORM and a normal map",
                   f"no {role} texture")
    paths = {role: export / textures[role]["file"] for role in ("normal", "orm", "cutout_normal", "cutout_orm")}
    paths["albedo"] = export / variant["albedo"]
    cutout = export / variant["cutout"]["file"]
    cutoff = float(vegetation.get("alpha_cutoff", 0.5))
    if facts.get("cutout", {}).get("alpha_cutoff", cutoff) != cutoff:
        refuse(member, "Texture Requirements, Cutouts: one cutoff", "cutout and vegetation blocks differ")
    named = [member, f"{member}_cutout"]
    first_plan, first_transforms = None, None
    for tier, (lod, ceiling) in enumerate(zip(lods, CEILINGS[kind])):
        triangles, (low, high), transforms = tier_facts(member, export / lod["file"], named, cutoff)
        if triangles != lod["triangles"]:
            refuse(member, "Facts sidecar: every tier's triangle count",
                   f"{lod['file']} has {triangles}, the sidecar says {lod['triangles']}")
        if triangles > ceiling:
            refuse(member, "Frame, pivot and tiers: ceilings", f"LOD{tier} {triangles} over {ceiling}")
        if tier == 0:
            first_plan, first_transforms = (low, high), transforms
            continue
        if transforms != first_transforms:
            refuse(member, "Frame, pivot and tiers: one pivot for every tier",
                   f"LOD{tier} nodes {transforms} against LOD0's {first_transforms}")
        centre = (first_plan[0] + first_plan[1]) * 0.5
        half = (first_plan[1] - first_plan[0]) * 0.5 * PLAN_GROWTH + 1e-6
        for axis in (0, 2):
            if low[axis] < centre[axis] - half[axis] or high[axis] > centre[axis] + half[axis]:
                refuse(member, "Frame, pivot and tiers: within LOD0's plan bounds grown 10 %",
                       f"LOD{tier} reaches {low[axis]:.3f}..{high[axis]:.3f} on axis {axis}")
        if tier > 0 and not tiers[tier].get("switch_px"):
            refuse(member, "Frame, pivot and tiers: switches by screen height", f"LOD{tier} has none")
    return facts, paths, cutout


def member_entry(member, family, facts, coverage):
    vegetation = facts["vegetation"]
    tiers = [{"file": f"{member}_lod{n}.glb", "triangles": lod["triangles"],
              "switch_px": tier.get("switch_px") if n else None}
             for n, (lod, tier) in enumerate(zip(facts["lods"], vegetation["tiers"]))]
    cells = []
    for cell, levels in zip(vegetation["cells"], coverage):
        entry = {key: cell[key] for key in ("id", "role", "material", "rect_px", "coverage", "mean_rgb")}
        entry["mip_coverage"] = [round(c, 4) for _, c in levels]
        cells.append(entry)
    return {"name": member, "family": family, "kind": vegetation["kind"],
            "height_m": vegetation["height_m"], "crown": vegetation["crown"], "stem": vegetation["stem"],
            "alpha_cutoff": float(vegetation.get("alpha_cutoff", 0.5)), "tiers": tiers, "cells": cells}


def import_texture_settings(role, uid=None):
    """The .import parameters the repository needs for one of the family's PNGs. `uid` is the
    `uid="uid://..."` line of the .import file already there: Godot keeps a texture's uid in it,
    and a re-conversion that dropped it would have the import give the texture a new one."""
    normal = role.endswith("normal")
    return "\n".join([
        "[remap]", "", 'importer="texture"', 'type="CompressedTexture2D"', *([uid] if uid else []), "",
        "[params]", "",
        "compress/mode=2", "compress/high_quality=false", "compress/lossy_quality=0.7",
        f"compress/normal_map={1 if normal else 2}", "compress/channel_pack=0",
        "mipmaps/generate=true", "mipmaps/limit=-1", "roughness/mode=0",
        "process/fix_alpha_border=true", "process/premult_alpha=false",
        "process/normal_map_invert_y=false", "process/size_limit=0", "detect_3d/compress_to=0", ""])


def prepare(root, members, output, families=FAMILIES, cutout_size=CUTOUT_SIZE):
    """Converts `members` (with every member garden.json already holds imported) into `output`;
    returns garden.json's document, every slot of `families`' order up to the last member
    imported, a slot not imported reserved. `families` maps member to family in slot order and
    `cutout_size` is the cutout atlas's side (the tests' fixture has its own of both)."""
    info_path = output / "garden.json"
    existing = json.loads(info_path.read_text())["members"] if info_path.exists() else []
    slots = list(families)
    if [m["name"] for m in existing] != slots[:len(existing)]:
        raise Refused(f"garden.json: Scope and layout: members {[m['name'] for m in existing]} "
                      f"out of the fixed order {slots}")
    imported = {m["name"] for m in existing if not m.get("reserved")}
    for member in members:
        if member not in families:
            raise Refused(f"{member}: Scope and layout: not a garden member ({', '.join(families)})")
        imported.add(member)
    # Every slot up to the last member imported; the members in slot order.
    slots = slots[:max((slots.index(m) + 1 for m in imported), default=0)]
    order = [m for m in slots if m in imported]
    output.mkdir(parents=True, exist_ok=True)
    # First every member is checked and each family's cells gathered: the members of a family
    # share one atlas, and each lists the cells its own cards use.
    checked, done = [], {}
    for member in order:
        export = find_export(root, member)
        if export is None:
            raise Refused(f"{member}: Scope and layout: no export folder under {root / 'vegetation'}")
        facts, paths, cutout = check_member(member, export)
        family = families[member]
        digests = {role: sha256(path) for role, path in paths.items()}
        digests["cutout_albedo"] = sha256(cutout)
        cutoff = float(facts["vegetation"].get("alpha_cutoff", 0.5))
        entry = done.setdefault(family, {"digests": digests, "cutoff": cutoff, "cells": {},
                                         "paths": paths, "cutout": cutout})
        if entry["digests"] != digests or entry["cutoff"] != cutoff:
            refuse(member, "Scope and layout: one texture set a family", f"differs from {family}'s")
        for cell in facts["vegetation"]["cells"]:
            if cell["material"] == "cutout":
                rect = tuple(cell["rect_px"])
                if entry["cells"].setdefault(cell["id"], rect) != rect:
                    refuse(member, "Facts sidecar: cells", f"{cell['id']} moved within {family}")
        checked.append((member, family, export, facts))
    for family, entry in done.items():
        rgba = read_png(entry["cutout"])
        if rgba.shape != (cutout_size, cutout_size, 4):
            raise Refused(f"{family}: Materials and textures: cutout atlas {cutout_size} RGBA: {rgba.shape}")
        rects = sorted(set(entry["cells"].values()))
        try:
            levels = cell_levels(rgba, rects, entry["cutoff"])
        except ValueError as error:
            raise Refused(f"{family}: Materials and textures: cutout atlas of cells: {error}")
        write_dds(output / f"{family}_cutout_albedo.dds", levels)
        for role, path in entry["paths"].items():
            target = output / f"{family}_{role}.png"
            shutil.copyfile(path, target)
            settings = target.with_name(target.name + ".import")
            uid = None
            if settings.exists():
                uid = next((line for line in settings.read_text().splitlines() if line.startswith("uid=")), None)
            settings.write_text(import_texture_settings(role, uid))
        entry["coverage"] = dict(zip(rects, cell_coverage(levels, rects, entry["cutoff"])))
    converted = {}
    for member, family, export, facts in checked:
        for n, lod in enumerate(facts["lods"]):
            strip_glb(export / lod["file"], output / f"{member}_lod{n}.glb")
        coverage = done[family]["coverage"]
        cell_rows = [coverage.get(tuple(c["rect_px"]), []) for c in facts["vegetation"]["cells"]]
        converted[member] = member_entry(member, family, facts, cell_rows)
    entries = [converted.get(m, {"name": m, "family": families[m], "reserved": True}) for m in slots]
    document = {"wind_version": WIND_VERSION, "members": entries,
                "families": {name: {"alpha_cutoff": f["cutoff"]} for name, f in sorted(done.items())}}
    info_path.write_text(json.dumps(document, indent=1, sort_keys=True) + "\n")
    (output / "credits.txt").write_text(CREDITS)
    return document


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("root", type=Path, help="the models repository")
    parser.add_argument("members", nargs="*", help="members to add (any order: each takes its slot in FAMILIES)")
    parser.add_argument("--output", type=Path, default=OUTPUT)
    args = parser.parse_args()
    try:
        document = prepare(args.root, args.members, args.output)
    except Refused as error:
        raise SystemExit(f"refused: {error}")
    print(json.dumps([m["name"] for m in document["members"]]))


if __name__ == "__main__":
    main()
