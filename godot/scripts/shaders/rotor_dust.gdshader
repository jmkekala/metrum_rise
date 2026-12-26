// SPDX-License-Identifier: GPL-3.0-or-later
// Dry sand a helicopter's rotor blows along the ground (scripts/tools/rotor_dust.gd): soft puffs in
// one mesh that run outward from the rotor's rim, low, and settle. Each lives by its number and the
// rotor's clock alone, so nothing is simulated.
// VERTEX.xy: the puff's corner, -1 to 1. UV: two random numbers of the puff.
shader_type spatial;
render_mode blend_mix, depth_draw_never, cull_disabled, shadows_disabled, skip_vertex_transform, specular_disabled;

#include "res://scripts/shaders/rotor_wind.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"

const int WAYS = 12;
// Round the hub: how much dry sand lies that way (x) and the ground's height (y), at the ring's
// rim, then farther out.
uniform vec2 ground_near[WAYS];
uniform vec2 ground_far[WAYS];
uniform vec3 sand : source_color = vec3(0.69, 0.60, 0.49);
uniform float most = 0.6;

const float LIFE_S = 1.7;
const float FROM_M = 4.5;
const float RUN_M = 14.0;

varying vec2 corner;
varying flat float strength;
varying flat float turn_uv;

void vertex() {
	float age = fract(rotor_wind_clock / LIFE_S + UV.x * 7.0);
	float born = floor(rotor_wind_clock / LIFE_S + UV.x * 7.0);
	float turn = fract(UV.y + born * 0.381966);
	vec2 way = vec2(cos(turn * TAU), sin(turn * TAU));
	float slot = turn * float(WAYS);
	int first = int(slot) % WAYS;
	int second = (first + 1) % WAYS;
	float out_share = 1.0 - (1.0 - age) * (1.0 - age);
	vec2 ground = mix(mix(ground_near[first], ground_near[second], fract(slot)),
		mix(ground_far[first], ground_far[second], fract(slot)), out_share);
	float size = mix(0.8, 2.5, out_share);
	vec3 at = vec3(rotor_wind.x + way.x * (FROM_M + RUN_M * out_share), ground.y + size * 0.3,
		rotor_wind.z + way.y * (FROM_M + RUN_M * out_share));
	float below = 1.0 - smoothstep(4.0, 13.0, rotor_wind.y - ground.y);
	strength = most * rotor_wind.w * below * ground.x * smoothstep(0.0, 0.12, age) * (1.0 - age) * mix(0.6, 1.0, fract(UV.x * 31.0));
	// Rain wets it all.
	strength *= 1.0 - smoothstep(0.0, 0.05, weather_rain.x);
	corner = VERTEX.xy;
	turn_uv = UV.x * TAU;
	if (strength <= 0.002) {
		size = 0.0;
	}
	// Turned to the eye, wide and low.
	VERTEX = (VIEW_MATRIX * vec4(at, 1.0)).xyz + vec3(corner.x * size, corner.y * size * 0.55, 0.0);
	NORMAL = normalize((VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
}

void fragment() {
	vec2 p = corner;
	float lumps = 0.5 + 0.25 * sin(p.x * 4.1 + turn_uv) + 0.25 * sin(p.y * 5.3 - p.x * 2.7 + 2.0 * turn_uv);
	float soft = max(1.0 - dot(p, p), 0.0);
	ALBEDO = sand;
	ROUGHNESS = 1.0;
	ALPHA = strength * soft * soft * mix(0.75, 1.15, lumps);
}
