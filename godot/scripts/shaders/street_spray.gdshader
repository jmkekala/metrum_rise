// SPDX-License-Identifier: GPL-3.0-or-later
// What a street sweeper's two brushes throw about (scripts/tools/street_spray.gd): grit flung ahead
// off the bristles, a low haze of dust, and the water sprayed on them. Every piece lives by its
// numbers and the sweeper's clock alone, so nothing is simulated. The machine's frame has its nose
// at -Z; its right brush turns so that the front runs inward, and the left one mirrors it.
// VERTEX.xy: the piece's corner, -1 to 1. UV: two random numbers. COLOR.r: 0 grit, 0.5 dust, 1 water.
shader_type spatial;
render_mode blend_mix, depth_draw_never, cull_disabled, skip_vertex_transform, specular_disabled;

#include "res://scripts/shaders/street_sweep.gdshaderinc"

uniform mat4 machine;
uniform vec3 velocity;
// How much dirt the brushes are meeting now, and whether they are wetted, 0 to 1.
uniform float dirt = 0.0;
uniform float water = 0.0;
// The right brush: its middle (x, z), how far the bristles reach.
uniform vec3 brush = vec3(0.475, -1.846, 0.45);
uniform vec3 nozzle = vec3(0.495, 0.345, -2.146);

const vec3 SAND = vec3(0.30, 0.262, 0.205);

varying vec2 corner;
varying flat float kind;
varying flat float strength;
varying flat float shade;

float random(float seed) {
	return fract(sin(seed * 127.1) * 43758.5453);
}

void vertex() {
	kind = COLOR.r;
	bool is_grit = kind < 0.25;
	bool is_dust = !is_grit && kind < 0.75;
	float life = is_grit ? mix(0.35, 0.75, UV.y) : (is_dust ? mix(0.9, 1.7, UV.y) : mix(0.10, 0.17, UV.y));
	float turns = street_sweep.y / life + UV.x * 13.0;
	float age = fract(turns);
	float t = age * life;
	float born = floor(turns);
	float a = random(UV.x * 7.0 + born * 0.37);
	float b = random(UV.y * 11.0 + born * 0.61);
	float c = random((UV.x + UV.y) * 5.0 + born * 0.83);
	float side = fract(UV.x * 16.0) < 0.5 ? -1.0 : 1.0;
	float round_it = mix(-0.35, 2.0, a);
	vec3 from = vec3(brush.x + brush.z * cos(round_it), 0.03, brush.y - brush.z * sin(round_it));
	vec3 way = vec3(-sin(round_it), 0.0, -cos(round_it));
	vec3 outward = vec3(cos(round_it), 0.0, -sin(round_it));
	vec3 moved;
	vec2 size;
	float carried = 0.0;
	// Grit is drawn out along its flight, as the eye sees it.
	vec3 flight = vec3(0.0);
	if (is_grit) {
		vec3 thrown = (way * mix(0.9, 3.4, b) + outward * mix(0.1, 1.9, c)) + vec3(0.0, mix(0.5, 2.7, a * c), 0.0);
		moved = thrown * t - vec3(0.0, 4.9 * t * t, 0.0);
		flight = moved.y > 0.0 ? thrown - vec3(0.0, 9.8 * t, 0.0) : vec3(0.0);
		flight.x *= side;
		moved.y = max(moved.y, 0.0);
		size = vec2(mix(0.0028, 0.0075, b * b));
		strength = step(0.02, dirt) * step(random(UV.y * 3.0 + born), dirt) * (1.0 - smoothstep(0.9, 1.0, age));
		carried = 0.8;
	} else if (is_dust) {
		float slowed = 1.0 - exp(-2.2 * t);
		moved = (way * 0.55 + outward * 0.35) * slowed + vec3(0.0, 0.05 + 0.38 * slowed * b + 0.10 * t, 0.0);
		size = vec2(1.0, 0.7) * mix(0.13, 0.70, slowed) * mix(0.7, 1.2, c);
		strength = 0.65 * dirt * smoothstep(0.0, 0.15, age) * (1.0 - age) * mix(0.5, 1.0, c);
		carried = 0.25 * slowed / max(t, 0.01);
	} else {
		from = nozzle;
		vec3 aim = vec3(brush.x + mix(-0.42, 0.42, a), 0.0, brush.y - 0.45 + mix(-0.16, 0.10, b)) - nozzle;
		moved = aim * age;
		size = vec2(0.0022, mix(0.012, 0.03, c));
		strength = 0.5 * water;
		carried = 1.0;
	}
	from.x *= side;
	moved.x *= side;
	vec3 at = (machine * vec4(from + moved, 1.0)).xyz - velocity * t * (1.0 - carried);
	corner = VERTEX.xy;
	shade = mix(0.55, 1.35, c);
	if (strength <= 0.003) {
		size = vec2(0.0);
	}
	vec3 eye = (VIEW_MATRIX * vec4(at, 1.0)).xyz;
	// Never thinner than a pixel or so: it fades instead.
	if (!is_dust) {
		float least = -eye.z * 0.0009;
		strength *= clamp(size.x / least, 0.15, 1.0);
		size = max(size, vec2(least)) * step(0.0031, strength);
	}
	vec2 along = (VIEW_MATRIX * vec4(mat3(machine) * flight, 0.0)).xy;
	float pace = length(along);
	along = pace > 0.05 ? along / pace : vec2(0.0, 1.0);
	size.y += 0.008 * pace;
	VERTEX = eye + vec3((is_grit ? vec2(-along.y, along.x) * corner.x * size.x + along * corner.y * size.y : corner * size), 0.0);
	NORMAL = normalize((VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
}

void fragment() {
	float soft = max(1.0 - dot(corner, corner), 0.0);
	ROUGHNESS = 1.0;
	if (kind < 0.25) {
		// A chip with corners.
		vec2 chip = abs(corner);
		ALBEDO = vec3(0.27, 0.215, 0.145) * shade * shade;
		ALPHA = strength * step(chip.x * 0.7 + chip.y, 0.8);
	} else if (kind < 0.75) {
		float lumps = 0.6 + 0.25 * sin(corner.x * 4.1 + shade * 40.0) + 0.25 * sin(corner.y * 5.3 - corner.x * 2.7 + shade * 71.0);
		ALBEDO = SAND * 1.6;
		ALPHA = strength * soft * soft * lumps;
	} else {
		ALBEDO = vec3(0.75, 0.80, 0.84);
		ALPHA = strength * soft;
	}
}
