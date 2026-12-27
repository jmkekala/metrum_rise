// SPDX-License-Identifier: GPL-3.0-or-later

// What the hedge's modules (hedge.gdshader) and its distant runs (hedge_run.gdshader) share: how
// one clipped hedge varies along the ground, so a run stands where its modules stood.
// vegetation_wind.gdshaderinc comes first.

// Noise in [-1, 1] over the ground, `cell_m` metres a cell: level round each cell's corner, and
// rising to the next one's level within `ramp` cells either side of the middle.
float hedge_steps(vec2 xz, float cell_m, float ramp) {
	vec2 p = xz / cell_m;
	vec2 cell = floor(p);
	vec2 f = smoothstep(0.5 - ramp, 0.5 + ramp, p - cell);
	return mix(mix(canopy_shade_cell(cell), canopy_shade_cell(cell + vec2(1.0, 0.0)), f.x),
		mix(canopy_shade_cell(cell + vec2(0.0, 1.0)), canopy_shade_cell(cell + vec2(1.0, 1.0)), f.x), f.y) * 2.0 - 1.0;
}

// Smooth noise in [-1, 1] over the ground, `cell_m` metres a cell.
float hedge_noise(vec2 xz, float cell_m) {
	return hedge_steps(xz, cell_m, 0.5);
}

// Share of its authored width (x), height (y) and brightness (z) the hedge has at a point of its
// centre line. Plants stand a third of a metre apart and none grows as its neighbour does, and
// the clipping follows them: long swells with a bulge a plant on top. Each household also clips to
// its own height, from chest height to above a head, level along its plot and changing over a few
// metres to the next one's; continuous, so hedges that meet still meet.
vec3 hedge_form(vec2 xz) {
	float swell = hedge_noise(xz + 17.3, 2.7);
	float bulge = hedge_noise(xz - 41.9, 0.9);
	float level = hedge_noise(xz + 83.1, 3.4);
	float household = hedge_steps(xz + 211.7, 21.0, 0.14);
	// Drawn out from the middle, or most neighbours would clip much alike.
	household *= 1.5 - 0.5 * household * household;
	return vec3(1.0 + 0.07 * swell + 0.05 * bulge, 1.12 + 0.32 * household + 0.05 * level + 0.035 * bulge, 1.0 + 0.07 * swell);
}
