// SPDX-License-Identifier: GPL-3.0-or-later

// Draws one period of a storm's swell each frame the wind can raise it (water_waves.gd): the height in
// R, of unit deviation, and its slope a metre, dh/dx and dh/dz, in GB.
shader_type canvas_item;
render_mode unshaded, blend_disabled;

#include "res://scripts/shaders/weather_wind.gdshaderinc"

const int WAVES = 16;
uniform float tile_m = 163.0;
// x, y: whole cycles across the tile. z: angular frequency, rad/s. w: height, 0 for none.
uniform vec4 waves[16];

void fragment() {
	vec3 sum = vec3(0.0);
	for (int i = 0; i < WAVES; i++) {
		vec4 wave = waves[i];
		if (wave.w <= 0.0) {
			break;
		}
		float phase = TAU * dot(wave.xy, UV) - weather_wind_omega(wave.z) * weather_wind.x + float(i) * 2.399;
		sum += wave.w * vec3(sin(phase), wave.xy * (cos(phase) * TAU / tile_m));
	}
	COLOR = vec4(sum, 1.0);
}
