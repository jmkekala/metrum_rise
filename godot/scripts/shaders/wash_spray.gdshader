// SPDX-License-Identifier: GPL-3.0-or-later
// The car wash's water: drops from the gantry's nozzles to the middle, and mist off the brushes. Each
// quad lives by its two random numbers (UV) and the clock. VERTEX is its nozzle, UV2 the corner, COLOR.r 1
// for mist.
shader_type spatial;
render_mode blend_mix, depth_draw_never, cull_disabled, specular_disabled, skip_vertex_transform;

uniform float clock = 0.0;
uniform float water = 0.0;

varying flat float is_mist;
varying float strength;
varying vec2 corner;

float random(float seed) {
	return fract(sin(seed * 127.1) * 43758.5453);
}

void vertex() {
	is_mist = COLOR.r;
	corner = UV2;
	bool mist = is_mist > 0.5;
	float life = mist ? mix(0.7, 1.2, UV.y) : mix(0.22, 0.38, UV.y);
	float turns = clock / life + UV.x * 13.0;
	float age = fract(turns);
	float born = floor(turns);
	float a = random(UV.x * 7.0 + born * 0.37) - 0.5;
	float b = random(UV.y * 11.0 + born * 0.61) - 0.5;
	float t = age * life;
	float inward = -sign(VERTEX.x);
	vec3 way = mist ? vec3(inward * 0.7, 0.5 * b + 0.25, 1.6 * a) : vec3(inward * mix(3.0, 4.6, UV.y), 1.6 * b, 2.2 * a);
	vec3 at = VERTEX + way * t - vec3(0.0, mist ? 0.0 : 4.9 * t * t, 0.0);
	vec3 eye = (MODELVIEW_MATRIX * vec4(at, 1.0)).xyz;
	vec3 flight = normalize((MODELVIEW_MATRIX * vec4(way - vec3(0.0, mist ? 0.0 : 9.8 * t, 0.0), 0.0)).xyz);
	vec2 along = normalize(flight.xy + vec2(1e-4, 0.0));
	vec2 size = mist ? vec2(mix(0.15, 0.55, age)) : vec2(0.06, 0.007);
	size.y = max(size.y, -eye.z * 0.0008);
	vec2 turned = mist ? corner * size : along * corner.x * size.x + vec2(-along.y, along.x) * corner.y * size.y;
	strength = water * (mist ? 0.34 * smoothstep(0.0, 0.2, age) * (1.0 - age) : 0.8 * (1.0 - age * 0.5));
	VERTEX = eye + vec3(turned, 0.0);
	NORMAL = vec3(0.0, 0.0, 1.0);
}

void fragment() {
	float round_off = 1.0 - smoothstep(0.1, 1.0, dot(corner, corner));
	ALBEDO = vec3(0.86, 0.91, 0.94);
	ROUGHNESS = 1.0;
	ALPHA = strength * round_off;
}
