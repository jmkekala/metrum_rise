// SPDX-License-Identifier: GPL-3.0-or-later

// How open every water cell of the world lies to the wind, 0 in the lee of a near shore to 1 far
// out (water_waves.gd). The wind raises waves over the open water it crosses, its fetch, so a pond
// and the lee side of a lake lie calm while the far side is rough. The fetch is the distance to
// land upwind, over a fan of directions, as the Shore Protection Manual averages it.
shader_type canvas_item;
render_mode unshaded, blend_disabled;

// The mist map (rust mist.rs): red is 1 over open water and falls off over the shore.
uniform sampler2D water_cells : filter_nearest, repeat_disable;
uniform float cell_m = 32.0;
// The way the wind blows towards.
uniform vec2 wind_direction = vec2(1.0, 0.0);

const int FAN = 5;
const float FAN_STEP_RAD = 0.32;
const int STEPS = 14;
const float STEP_GROWTH = 1.25;
// Fetch over which the exposure rises to 1 - 1/e. A forested shore shelters about twenty tree
// heights of water, and the waves then need as much again to build.
const float EXPOSURE_FETCH_M = 650.0;

bool is_water(ivec2 cell, ivec2 size) {
	// Water runs on past the world's edge.
	return any(lessThan(cell, ivec2(0))) || any(greaterThanEqual(cell, size))
		|| texelFetch(water_cells, cell, 0).r > 0.99;
}

void fragment() {
	ivec2 size = textureSize(water_cells, 0);
	vec2 here = floor(UV * vec2(size)) + 0.5;
	float fetch_m = 0.0;
	float weights = 0.0;
	for (int f = 0; f < FAN; f++) {
		float turn = float(f - FAN / 2) * FAN_STEP_RAD;
		vec2 upwind = -vec2(wind_direction.x * cos(turn) - wind_direction.y * sin(turn),
			wind_direction.x * sin(turn) + wind_direction.y * cos(turn));
		float open_m = 0.0;
		float step_m = cell_m;
		for (int s = 0; s < STEPS; s++) {
			if (!is_water(ivec2(floor(here + upwind * (open_m + step_m) / cell_m)), size)) {
				break;
			}
			open_m += step_m;
			step_m *= STEP_GROWTH;
		}
		fetch_m += open_m * cos(turn);
		weights += cos(turn);
	}
	COLOR = vec4(vec3(1.0 - exp(-fetch_m / weights / EXPOSURE_FETCH_M)), 1.0);
}
