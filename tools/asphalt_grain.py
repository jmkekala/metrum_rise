# SPDX-License-Identifier: GPL-3.0-or-later
"""Procedural tiling asphalt map (no photographs): python asphalt_grain.py OUT.png

1024 px RGBA, linear. R: albedo factor / 2 of packed 4-16 mm stones in dark binder, on a 1.6 m tile
(mean 0.5). GB: slopes of the same stones (0.5 flat). A: a soft tone field with wavelengths from the
whole tile down to a few pixels (mean 0.5), read on a much larger tile.
"""
import sys
import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter
from scipy.spatial import cKDTree

N, TILE_MM = 1024, 1600.0
rng = np.random.default_rng(56)


def stones():
    # Coarse stones first, each kept clear of the earlier ones, then finer ones in what is left.
    points, radii = np.empty((0, 2)), np.empty(0)
    for radius, tries in ((7.0, 9000), (5.2, 16000), (3.6, 42000), (2.3, 90000)):
        new = rng.random((tries, 2)) * TILE_MM
        if len(points):
            dist, near = cKDTree(points, boxsize=TILE_MM).query(new, k=6)
            new = new[(dist > radii[near] + radius * 0.85).all(axis=1)]
        keep = np.ones(len(new), bool)
        for a, b in sorted(cKDTree(new, boxsize=TILE_MM).query_pairs(radius * 1.85)):
            if keep[a]:
                keep[b] = False
        points = np.vstack([points, new[keep]])
        radii = np.concatenate([radii, radius * rng.uniform(0.85, 1.15, keep.sum())])
    return points, radii


def main(out):
    points, radii = stones()
    axis = (np.arange(N) + 0.5) * TILE_MM / N
    x, y = np.meshgrid(axis, axis)
    warp = [gaussian_filter(rng.standard_normal((N, N)), 1.6, mode="wrap") for _ in range(2)]
    q = np.stack([x + warp[0] * 5.0, y + warp[1] * 5.0], -1).reshape(-1, 2) % TILE_MM
    dist, near = cKDTree(points, boxsize=TILE_MM).query(q, k=5)
    signed = dist - radii[near]
    order = np.argsort(signed, axis=1)[:, :2]
    first = np.take_along_axis(signed, order[:, :1], 1)[:, 0]
    second = np.take_along_axis(signed, order[:, 1:], 1)[:, 0]
    owner = np.take_along_axis(near, order[:, :1], 1)[:, 0]
    # Inside a stone: away from its rim and from the next stone.
    inside = np.clip((np.minimum(-first + 0.9, (second - first) * 0.5) + 0.1) / 1.3, 0.0, 1.0)
    inside = inside.reshape(N, N)
    # Granite and gneiss: mostly mid grey, a share of pale quartz and feldspar, some dark stones.
    kind = rng.random(len(points))
    tone = np.where(kind < 0.52, rng.normal(1.05, 0.14, len(points)),
                    np.where(kind < 0.80, rng.normal(1.65, 0.22, len(points)),
                             rng.normal(0.62, 0.10, len(points))))
    stone = tone[owner].reshape(N, N)
    grit = gaussian_filter(rng.standard_normal((N, N)), 0.7, mode="wrap")
    grit /= grit.std()
    albedo = 0.46 + (stone - 0.46) * inside + 0.07 * grit
    albedo = np.clip(albedo / albedo.mean(), 0.05, 1.98)

    height = gaussian_filter(inside + 0.05 * grit, 0.8, mode="wrap")
    slope = [(np.roll(height, -1, ax) - np.roll(height, 1, ax)) * 0.5 for ax in (1, 0)]
    slope = [np.clip(0.5 - 0.95 * s, 0.0, 1.0) for s in slope]

    f = np.hypot(np.fft.fftfreq(N)[:, None], np.fft.fftfreq(N)[None, :]) * N
    band = np.where(f >= 1.5, 1.0 / np.maximum(f, 1.5) ** 1.25, 0.0) * np.exp(-(f / 300.0) ** 2)
    field = np.fft.ifft2(np.fft.fft2(rng.standard_normal((N, N))) * band).real
    field = np.clip(0.5 + 0.17 * field / field.std(), 0.0, 1.0)

    rgba = np.stack([albedo * 0.5, slope[0], slope[1], field], -1)
    Image.fromarray((rgba * 255.0 + 0.5).astype(np.uint8), "RGBA").save(out, optimize=True)
    print("stones", len(points), "mean", rgba.mean((0, 1)).round(3), "std", rgba.std((0, 1)).round(3))


main(sys.argv[1])
