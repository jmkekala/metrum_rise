#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Bake deterministic hemi-octahedral tree albedo/normal atlases on the CPU.

Usage: METRUM_VEGETATION_PACK=<pack> python3 tools/bake_tree_impostors.py <export.json>
Export with Godot's tests/vegetation_lod_measure.gd first, from the same pack. It writes the
pack's vegetation/impostors, or --output. NumPy is the only
non-stdlib dependency. One form per near variant, baked from the reduced tree that the
impostor replaces; forms run in separate worker processes.
No lighting is baked. A card's colour varies by its atlas and by the card shader's depth term.
Colours are filtered in linear space and stored as sRGB;
normals retain the authored object-space direction on both sides of a card.
"""

import argparse
from concurrent.futures import ProcessPoolExecutor
import hashlib
import json
from multiprocessing import get_context
import os
from pathlib import Path
import struct

import numpy as np

from bake_foliage_atlas import THRESHOLD, correct, coverage
from vegetation_lod_measure import atlas_mips, bilinear, mask_path, prepare, sample_alpha

SPECIES_NAMES = ("conifer", "broadleaf")
FRAMES = 8
FRAME_PX = 128
# The depth term of vegetation_wind_cards.gdshader, which reads the 32-texel level of the mask.
LEAF_DEPTH_WEIGHT = .55
LEAF_DEPTH_PX = 32
# Texels past the crop that vegetation_impostor.gdshaderinc (impostor_crop_pad) still draws, and
# how far a bilinear sample reaches past a texel's own edge.
CROP_MARGIN_TEXELS = 1.5
FILTER_REACH_TEXELS = .5


def hemi_decode(uv):
    uv = np.asarray(uv)
    x, z = (uv[..., 0] + uv[..., 1]) * .5, (uv[..., 0] - uv[..., 1]) * .5
    d = np.stack((x, 1 - np.abs(x) - np.abs(z), z), axis=-1)
    return d / np.linalg.norm(d, axis=-1, keepdims=True)


def hemi_encode(d):
    d = np.array(d, dtype=float, copy=True)
    d[..., 1] = np.maximum(d[..., 1], 0)
    d /= np.abs(d).sum(axis=-1, keepdims=True)
    return np.stack((d[..., 0] + d[..., 2], d[..., 0] - d[..., 2]), axis=-1)


def normalized(n):
    lengths = np.linalg.norm(n, axis=-1, keepdims=True)
    return np.where(lengths > 1e-12, n / np.maximum(lengths, 1e-12), [0., 1., 0.])


def srgb(linear):
    return np.where(linear <= .0031308, linear * 12.92,
                    1.055 * np.maximum(linear, 0) ** (1 / 2.4) - .055)


def linear(encoded):
    return np.where(encoded <= .04045, encoded / 12.92, ((encoded + .055) / 1.055) ** 2.4)


def colour_mips(path):
    """Linear RGB of every level of an uncompressed RGBA8 mask, beside atlas_mips' alpha."""
    data = mask_path(path).read_bytes()
    header = struct.unpack_from("<31I", data, 4)
    height, width, count = header[2], header[3], header[6]
    levels, offset = [], 128
    for _ in range(count):
        texels = np.frombuffer(data, np.uint8, width * height * 4, offset).reshape(height, width, 4)
        levels.append(linear(texels[:, :, :3] / 255.))
        offset += width * height * 4
        height, width = max(1, height // 2), max(1, width // 2)
    return levels


def load_card(path):
    """What one foliage mask gives the bake: alpha levels, colour levels over the mask's own mean
    (the shader's `leaf_mean`, from the form's row in trees.json) and the depth level."""
    alpha = atlas_mips(path)
    form = Path(path).name.removesuffix("_foliage.dds")
    mean = json.loads((mask_path(path).parent / "trees.json").read_text())[form]["leaf_mean"]
    depth = next(level for level in alpha if level.shape[0] == LEAF_DEPTH_PX)
    return alpha, [level / mean for level in colour_mips(path)], depth


def card_colour(card, uv, derivatives, depth_mean):
    """The card shader's colour over the vertex colour: the atlas colour over its mean, filtered
    at the level `sample_alpha` reads, and the depth term."""
    _, colours, depth = card
    sample = lambda level: np.stack([bilinear(level[:, :, c], uv) for c in range(3)], axis=-1)
    footprint = max(np.linalg.norm(derivatives[:, 0]), np.linalg.norm(derivatives[:, 1]))
    level = float(np.clip(np.log2(max(footprint * colours[0].shape[0], 1)), 0, len(colours) - 1))
    low = int(level)
    leaf = sample(colours[low]) * (1 - level + low) \
        + sample(colours[min(low + 1, len(colours) - 1)]) * (level - low)
    return leaf * (1 + LEAF_DEPTH_WEIGHT * (depth_mean - bilinear(depth, uv)))[:, None]


def raster_frame(mesh, direction, atlases, frame_px, samples):
    """Orthographic z buffer at samples x samples subpixels per output pixel."""
    size, centre = mesh["size"], np.asarray(mesh["centre"])
    right = normalized(np.cross([0., 1., 0.], direction))
    up = np.cross(direction, right)
    basis = np.array([right, -up, direction]).T  # Image Y increases downward.
    resolution = frame_px * samples
    depth = np.full(resolution * resolution, -np.inf)
    color = np.zeros((resolution * resolution, 3))
    normal = np.zeros_like(color)
    for surface in mesh["surfaces"]:
        projected = (surface["vertices"] - centre) @ basis
        projected[:, :2] = (projected[:, :2] / size + .5) * resolution
        cards = surface["shader"] == "vegetation_wind_cards.gdshader"
        if cards:
            card = atlases[surface["parameters"]["foliage_mask"]]
            depth_mean = surface["parameters"]["leaf_depth_mean"]
        for tri in surface["indices"]:
            p = projected[tri]
            edges = (p[1:, :2] - p[0, :2]).T
            determinant = np.linalg.det(edges)
            # Godot uses clockwise front faces; the image Y inversion reverses the sign.
            if abs(determinant) < 1e-10 or (not cards and determinant <= 0):
                continue
            lo = np.maximum(np.ceil(p[:, :2].min(axis=0) - .5).astype(int), 0)
            hi = np.minimum(np.floor(p[:, :2].max(axis=0) - .5).astype(int), resolution - 1)
            if np.any(lo > hi):
                continue
            ys, xs = np.mgrid[lo[1]:hi[1]+1, lo[0]:hi[0]+1]
            ids = (ys * resolution + xs).ravel()
            inv = np.linalg.inv(edges)
            bc = (np.column_stack((xs.ravel()+.5, ys.ravel()+.5)) - p[0, :2]) @ inv.T
            bary = np.column_stack((1-bc.sum(axis=1), bc))
            z = bary @ p[:, 2]
            keep = np.all(bary >= -1e-9, axis=1) & (z > depth[ids])
            if cards:
                uv = surface["uv"][tri]
                derivatives = (uv[1:] - uv[0]).T @ inv
                keep &= sample_alpha(card[0], bary @ uv, derivatives) >= .4
            if not np.any(keep):
                continue
            ids, bary = ids[keep], bary[keep]
            depth[ids] = z[keep]
            color[ids] = bary @ surface["colors"][tri, :3]
            if cards:
                color[ids] *= card_colour(card, bary @ uv, derivatives, depth_mean)
            normal[ids] = normalized(bary @ surface["normals"][tri])
    visible = np.isfinite(depth)
    mean = color[visible].mean(axis=0) if visible.any() else np.zeros(3)
    # Average visible samples only, keeping edge albedo independent of alpha.
    shape = (frame_px, samples, frame_px, samples)
    alpha = visible.reshape(shape).mean(axis=(1, 3))
    rgb = color.reshape(*shape, 3).mean(axis=(1, 3)) / np.maximum(alpha[..., None], 1e-12)
    n = normalized(normal.reshape(*shape, 3).mean(axis=(1, 3)))
    rgb[alpha == 0] = mean
    n[alpha == 0] = [0., 1., 0.]
    return rgb, n, np.rint(alpha * 255).astype(np.uint8)


def box(image):
    h, w = image.shape[:2]
    return image.reshape(h//2, 2, w//2, 2, *image.shape[2:]).mean(axis=(1, 3))


def covered_box(value, weight):
    """Coverage-weighted 2x2 mean. Empty texels hold only fill values; an unweighted mean mixed
    the fill "up" normal into every crown edge and turned distant impostor normals toward the sky."""
    total = box(weight)[..., None]
    mean = box(value * weight[..., None]) / np.maximum(total, 1e-12)
    return np.where(total > 0, mean, box(value))


def bilinear_rows(n, k):
    """Weights that reconstruct n texels at k points each, as the sampler filters them:
    linear between texel centres, clamped to the edge texel. The shader's frame inset
    clamps sampling to the edge texel's centre, so a frame never reads its neighbour."""
    p = (np.arange(n * k) + .5) / k - .5
    low = np.floor(p).astype(int)
    t = p - low
    weights = np.zeros((n * k, n))
    rows = np.arange(n * k)
    np.add.at(weights, (rows, np.clip(low, 0, n - 1)), 1 - t)
    np.add.at(weights, (rows, np.clip(low + 1, 0, n - 1)), t)
    return weights


def filtered_coverage(alpha, k=8, cutoff=THRESHOLD):
    """Share of a frame (or of a garden plant's atlas cell, tools/prepare_garden_models.py: any
    rectangle, at its own `cutoff`) the alpha test keeps once the sampler filters it bilinearly."""
    rows = bilinear_rows(alpha.shape[0], k)
    columns = rows if alpha.shape[1] == alpha.shape[0] else bilinear_rows(alpha.shape[1], k)
    return float(np.mean(rows @ alpha.astype(float) @ columns.T >= cutoff * 255))


def correct_filtered(alpha, target, cutoff=THRESHOLD):
    """Scale alpha until the filtered frame keeps its target coverage.

    `correct` counts texels over the threshold, which is the coverage a nearest
    sampler draws. The impostor samples bilinearly, and a crown one or two texels
    wide that `correct` sets just over the threshold filters below it almost
    everywhere: seen from above the small pine crowns vanished at 900 m while the
    larger spruce crowns stayed, and the stand drew 0.79 of its near level's colour
    against 0.90 from the side.
    Coverage only grows with the scale, so a bisection finds the smallest one.
    """
    nonzero = alpha[alpha > 0]
    if not nonzero.size or target <= 0:
        return np.zeros_like(alpha, dtype=np.uint8)
    scaled = lambda scale: np.clip(np.rint(alpha * scale), 0, 255).astype(np.uint8)
    low, high = 0., 255. / nonzero.min()
    if filtered_coverage(scaled(high), cutoff=cutoff) < target:
        return scaled(high)
    for _ in range(32):
        middle = (low + high) * .5
        low, high = (low, middle) if filtered_coverage(scaled(middle), cutoff=cutoff) >= target else (middle, high)
    return scaled(high)


def mip_chain(rgb, normal, alpha, frames):
    """Correct each frame independently until one texel; tail mips use mean coverage.

    Coverage is quantized: the correction chooses the smallest reachable coverage
    at or above the target. Above one texel per frame it is the coverage the
    bilinear sampler draws; at one texel per frame every nonempty frame must become
    opaque. The report records these unavoidable coarse-mip errors rather than
    claiming exact coverage.
    """
    size = alpha.shape[0]
    frame_px = size // frames
    targets = [coverage(alpha[y:y+frame_px, x:x+frame_px])
               for y in range(0, size, frame_px) for x in range(0, size, frame_px)]
    albedos, normals, report = [], [], []
    raw = alpha.astype(float)
    while True:
        size = raw.shape[0]
        corrected = np.rint(raw).astype(np.uint8)
        cells = []
        if size >= frames:
            step = size // frames
            for index, (y, x) in enumerate(( (y, x) for y in range(0, size, step)
                                            for x in range(0, size, step) )):
                cell = raw[y:y+step, x:x+step]
                if not albedos:
                    result = corrected[y:y+step, x:x+step]
                elif step > 1:
                    result = correct_filtered(cell, targets[index])
                else:
                    result = correct(cell, targets[index])
                corrected[y:y+step, x:x+step] = result
                drawn = filtered_coverage if step > 1 else coverage
                cells.append(dict(target=targets[index], raw=drawn(np.rint(cell)),
                                  corrected=drawn(result)))
        else:
            corrected = correct(raw, float(np.mean(targets)))
        albedos.append(np.dstack((np.rint(np.clip(srgb(rgb), 0, 1)*255).astype(np.uint8), corrected)))
        # Mips keep the averaged normal unnormalized: its length records how far the normals
        # under one texel disagreed, which the shader turns into a volume response.
        encoded = np.rint((np.clip(normal, -1, 1)*.5+.5)*255).astype(np.uint8)
        encoded[corrected == 0] = [128, 255, 128]
        normals.append(np.dstack((encoded, corrected)))
        report.append(dict(level=len(report), size=size, raw=coverage(np.rint(raw)),
                           corrected=coverage(corrected), cells=cells))
        if size == 1:
            break
        # Always reduce the uncorrected source, as in the foliage atlas tool.
        raw, rgb, normal = box(raw), covered_box(rgb, raw), covered_box(normal, raw)
    return albedos, normals, report


def frame_bounds(levels, frames):
    """Per view, the frame UV rectangle the impostor crops its quad to, as [u0, v0, u1, v1].

    `levels` are the corrected alpha levels down to one texel per frame. A filtered sample can
    reach the cutoff only where a texel it reads does, so the quad must hold every such texel with
    the bilinear filter's reach around it, at every level. The shaders add CROP_MARGIN_TEXELS of
    the level they sample, which the rectangle leaves out. An empty view is a point."""
    inset = CROP_MARGIN_TEXELS - FILTER_REACH_TEXELS
    bounds = []
    for cy in range(frames):
        for cx in range(frames):
            view = [np.inf, np.inf, -np.inf, -np.inf]
            for alpha in levels:
                step = alpha.shape[0] // frames
                rows, cols = np.nonzero(
                    alpha[cy*step:(cy+1)*step, cx*step:(cx+1)*step] >= THRESHOLD * 255)
                if rows.size:
                    view = [min(view[0], (cols.min() + inset) / step),
                            min(view[1], (rows.min() + inset) / step),
                            max(view[2], (cols.max() + 1 - inset) / step),
                            max(view[3], (rows.max() + 1 - inset) / step)]
            bounds.append([float(v) for v in view] if view[0] < np.inf else [.5, .5, .5, .5])
    return bounds


def write_bc3(path, levels):
    """RGBA8 levels as a BC3 (DXT5) DDS: 128 px views take the memory of uncompressed 64 px ones."""
    height, width = levels[0].shape[:2]
    header = [124, 0xA1007, height, width, width * height, 0, len(levels)] + [0] * 11
    header += [32, 0x4, int.from_bytes(b"DXT5", "little"), 0, 0, 0, 0, 0]
    header += [0x401008, 0, 0, 0, 0]
    path.write_bytes(b"DDS " + struct.pack("<31I", *header) + b"".join(map(bc3_level, levels)))


def bc3_level(image):
    """The BC3 blocks of one level, each encoded by itself. O(texels)."""
    image = np.pad(image, [(0, -image.shape[0] % 4), (0, -image.shape[1] % 4), (0, 0)], "edge")
    height, width = image.shape[:2]
    texels = image.reshape(height // 4, 4, width // 4, 4, 4).transpose(0, 2, 1, 3, 4).reshape(-1, 16, 4)
    colours, alpha = texels[:, :, :3].astype(float), texels[:, :, 3].astype(int)
    blocks = np.zeros((len(texels), 16), dtype=np.uint8)

    # Alpha: the block's extremes and the six values between them.
    high, low = alpha.max(axis=1), alpha.min(axis=1)
    span = np.maximum(high - low, 1)[:, None]
    step = np.rint((alpha - low[:, None]) / span * 7).astype(int)
    index = np.where(high[:, None] == low[:, None], 0, np.where(step == 7, 0, np.where(step == 0, 1, 8 - step)))
    bits = np.bitwise_or.reduce(index.astype(np.uint64) << (3 * np.arange(16, dtype=np.uint64)), axis=1)
    blocks[:, 0], blocks[:, 1] = high, low
    blocks[:, 2:8] = bits.astype("<u8")[:, None].view(np.uint8).reshape(-1, 8)[:, :6]

    # Colour: the visible texels' box, drawn in by a sixteenth, along whichever of its four
    # diagonals leaves the least error. Invisible texels hold fill and do not widen the box.
    visible = alpha > 0
    visible[~visible.any(axis=1)] = True
    top = np.where(visible[..., None], colours, -np.inf).max(axis=1)
    bottom = np.where(visible[..., None], colours, np.inf).min(axis=1)
    top, bottom = top - (top - bottom) / 16, bottom + (top - bottom) / 16
    best = None
    for diagonal in ([1, 1, 1], [1, 1, 0], [1, 0, 1], [1, 0, 0]):
        along = np.array(diagonal, dtype=bool)
        ends = [pack_565(np.where(along, top, bottom)), pack_565(np.where(along, bottom, top))]
        # Four-colour blocks keep the larger endpoint first.
        ends = np.maximum(*ends), np.minimum(*ends)
        first, last = map(unpack_565, ends)
        palette = np.stack([first, last, (2 * first + last) / 3, (first + 2 * last) / 3], axis=1)
        distance = ((colours[:, :, None] - palette[:, None]) ** 2).sum(axis=-1)
        choice = distance.argmin(axis=-1)
        error = (distance.min(axis=-1) * visible).sum(axis=1)
        if best is None:
            best = [error, *ends, choice]
            continue
        better = error < best[0]
        for slot, value in enumerate((error, *ends, choice)):
            best[slot] = np.where(better.reshape(-1, *[1] * (value.ndim - 1)), value, best[slot])
    _, first, last, choice = best
    blocks[:, 8:12] = np.column_stack((first, last)).astype("<u2").view(np.uint8).reshape(-1, 4)
    bits = np.bitwise_or.reduce(choice.astype(np.uint32) << (2 * np.arange(16, dtype=np.uint32)), axis=1)
    blocks[:, 12:16] = bits.astype("<u4")[:, None].view(np.uint8).reshape(-1, 4)
    return blocks.tobytes()


def pack_565(colour):
    r, g, b = np.rint(colour / 255 * [31, 63, 31]).astype(int).T
    return r << 11 | g << 5 | b


def unpack_565(packed):
    r, g, b = packed >> 11, packed >> 5 & 63, packed & 31
    return np.stack((r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2), axis=-1).astype(float)


def bake(mesh, frames=FRAMES, frame_px=FRAME_PX, samples=4, load=load_card):
    mesh = prepare(mesh)
    # Each card surface names its own foliage atlas; read each file once per form.
    atlases = {s["parameters"]["foliage_mask"]: None for s in mesh["surfaces"]
               if s["shader"] == "vegetation_wind_cards.gdshader"}
    atlases = {path: load(path) for path in atlases}
    size = frames * frame_px
    rgb, normal = np.zeros((size, size, 3)), np.zeros((size, size, 3))
    alpha = np.zeros((size, size), dtype=np.uint8)
    for cy in range(frames):
        for cx in range(frames):
            direction = hemi_decode((np.array([cx, cy])+.5) / frames * 2 - 1)
            color, n, a = raster_frame(mesh, direction, atlases, frame_px, samples)
            region = np.s_[cy*frame_px:(cy+1)*frame_px, cx*frame_px:(cx+1)*frame_px]
            rgb[region], normal[region], alpha[region] = color, n, a
    albedos, normals, report = mip_chain(rgb, normal, alpha, frames)
    bounds = frame_bounds([level[:, :, 3] for level in albedos if level.shape[0] >= frames], frames)
    return albedos, normals, report, bounds


def bake_form(form, mesh, output):
    albedo, normal, report, bounds = bake(mesh)
    write_bc3(output / f"tree_impostor_{form}_albedo.dds", albedo)
    write_bc3(output / f"tree_impostor_{form}_normal.dds", normal)
    return dict(centre=mesh["centre"], size=mesh["size"], frame_bounds=bounds, coverage=report)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("export", type=Path)
    parser.add_argument("--output", type=Path, help="default: the pack's own impostors")
    args = parser.parse_args()
    if args.output is None:
        args.output = Path(os.environ["METRUM_VEGETATION_PACK"]) / "vegetation/impostors"
    data = json.loads(args.export.read_text())
    source = data["impostor_source_json"]
    meshes = json.loads(source)
    # Form names match tree_species.gd impostor_form().
    names = [f"{SPECIES_NAMES[m['species']]}_{m['variant']:02d}" for m in meshes]
    assert all(m["lod"] == 1 for m in meshes) and len(set(names)) == len(names)
    args.output.mkdir(parents=True, exist_ok=True)
    with ProcessPoolExecutor(max_workers=4, mp_context=get_context("spawn")) as pool:
        pending = [pool.submit(bake_form, form, mesh, args.output) for form, mesh in zip(names, meshes)]
        forms = {form: future.result() for form, future in zip(names, pending)}
    metadata = dict(frames=FRAMES, frame_px=FRAME_PX, supersample=4,
                    source_sha256=hashlib.sha256(source.encode()).hexdigest(), forms=forms)
    (args.output / "tree_impostors.json").write_text(json.dumps(metadata, separators=(",", ":")) + "\n")


if __name__ == "__main__":
    main()
