// SPDX-License-Identifier: GPL-3.0-or-later

// Draws the lakes' moving waves, one period of two tiles, each frame (water_waves.gd): the slope
// dh/dx, dh/dz of the longer waves in RG and of the shorter ones in BA, each of unit variance.
// Every wave is a deep-water wave moving at its own speed, so the pattern keeps changing instead
// of sliding as one sheet.
shader_type canvas_item;
render_mode unshaded, blend_disabled;

#include "res://scripts/shaders/weather_wind.gdshaderinc"

const int WAVES_PER_TILE = 40;
// x, y: whole cycles across the tile. z: angular frequency, rad/s. w: steepness, 0 for none.
// The first WAVES_PER_TILE are the long tile's.
uniform vec4 waves[80];

vec2 tile_slope(vec2 uv, int first) {
	vec2 slope = vec2(0.0);
	for (int i = first; i < first + WAVES_PER_TILE; i++) {
		vec4 wave = waves[i];
		if (wave.w <= 0.0) {
			break;
		}
		float phase = TAU * dot(wave.xy, uv) - weather_wind_omega(wave.z) * weather_wind.x
			+ float(i) * 2.399;
		slope += normalize(wave.xy) * (wave.w * cos(phase));
	}
	return slope;
}

void fragment() {
	COLOR = vec4(tile_slope(UV, 0), tile_slope(UV, WAVES_PER_TILE));
}
