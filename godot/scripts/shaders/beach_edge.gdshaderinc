// SPDX-License-Identifier: GPL-3.0-or-later

// Where a painted beach's sand (VEG-58) ends, one rule for the ground and the grass on it, so the
// turf and its tufts break up into the sand together. Needs ground_grass.gdshaderinc (noise2d_hashed).

// How much farther onto the sand the tufts stand than the turf below them.
const float BEACH_TUFT_REACH = 0.07;

// The painted share sharpened to an uneven edge, frayed from metres down to a finger's width.
// Under the water (`wet` 1) it thins out over metres instead, so no beach ends in a line there.
// Five noise reads along the edge and under water, none on the open sand or the meadow.
float beach_edge(float share, vec2 xz, float wet) {
	if (wet <= 0.0 && abs(share - 0.48) > 0.27) {
		return step(0.48, share);
	}
	float ragged = 0.40 * noise2d_hashed(xz * 0.47 + vec2(5.0, 13.0))
		+ 0.20 * noise2d_hashed(mat2(vec2(0.6, 0.8), vec2(-0.8, 0.6)) * xz * 2.1)
		+ 0.16 * noise2d_hashed(xz * 6.7)
		+ 0.13 * noise2d_hashed(mat2(vec2(0.28, 0.96), vec2(-0.96, 0.28)) * xz * 17.0)
		+ 0.11 * noise2d_hashed(mat2(vec2(0.8, 0.6), vec2(-0.6, 0.8)) * xz * 43.0);
	return smoothstep(mix(0.470, 0.12, wet), mix(0.490, 0.92, wet), share + (ragged - 0.5) * 0.50);
}
