// SPDX-License-Identifier: GPL-3.0-or-later

// Rain from the Rust weather state (weather.rs): derived from the cloud deck, so it arrives and
// leaves with it, and holds still while the game is paused like the rest of the weather.
#ifndef WEATHER_RAIN_INCLUDED
#define WEATHER_RAIN_INCLUDED

#include "res://scripts/shaders/weather_wind.gdshaderinc"

// x: rain intensity in [0, 1], from dry to downpour. y: how wet the ground is, in [0, 1]: it soaks in
// the first half minute of rain and dries for minutes after it (scene_lighting.gd). z: gutter fill. w: runoff at grates.
global uniform vec4 weather_rain;

// How wet the rain has made a surface facing `world_up` (its world normal's y), in [0, 1]. Upward
// faces take the rain; walls only run with it, so they darken about a third as much.
float weather_wetness(float world_up) {
	return clamp(weather_rain.y, 0.0, 1.0) * mix(0.35, 1.0, smoothstep(0.2, 0.8, world_up));
}

// Darkens and smooths a lit surface by `wetness`. Water fills the pores, so a rough, porous
// surface (soil, grass, asphalt) darkens most and turns glossy, while one already smooth barely
// changes. Strength by porosity, 0 for glass or metal and 1 for soil.
void weather_wet_surface(float wetness, float porosity, inout vec3 wet_albedo, inout float wet_roughness) {
	if (wetness <= 0.0) {
		return;
	}
	float soaked = wetness * porosity;
	wet_albedo *= mix(1.0, 0.55, soaked);
	wet_roughness = mix(wet_roughness, min(wet_roughness, 0.3), soaked);
}

float weather_rain_hash(vec2 p) {
	vec3 q = fract(vec3(p.xyx) * 0.1031);
	q += dot(q, q.yzx + 33.33);
	return fract((q.x + q.y) * q.z);
}

// Rings raindrops make on water, as a slope: one drop at a time in each cell of a lattice, its ring
// growing and dying over its cell's own second, never past the cell's edge. Runs on the wind clock, so it
// stops while paused. `splash`: the white of drops striking just now.
vec2 weather_rain_rings(vec2 on_plane, float rain, out float splash) {
	vec2 slope = vec2(0.0);
	splash = 0.0;
	for (int layer = 0; layer < 2; layer++) {
		vec2 p = on_plane / 0.30 + float(layer) * vec2(0.5, 13.5);
		vec2 cell = floor(p);
		float clock = weather_wind.x * 1.25 + weather_rain_hash(mod(cell, 512.0)) * 64.0;
		float age = fract(clock);
		vec2 seed = mod(cell + floor(mod(clock, 512.0)) * vec2(7.0, 3.0), 512.0);
		if (weather_rain_hash(seed + 3.1) > 0.7 * rain) {
			continue;
		}
		vec2 centre = 0.3 + 0.4 * vec2(weather_rain_hash(seed + 11.7), weather_rain_hash(seed + 29.3));
		vec2 away = fract(p) - centre;
		float reach = length(away);
		float from_ring = (reach - age * 0.25) / 0.022;
		slope += away / max(reach, 0.001) * from_ring * exp(-from_ring * from_ring)
			* (1.0 - age) * (1.0 - age);
		splash = max(splash, (1.0 - smoothstep(0.0, 0.12, age)) * (1.0 - smoothstep(0.02, 0.05, reach)));
	}
	return slope;
}
#endif
