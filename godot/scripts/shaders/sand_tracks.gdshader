// SPDX-License-Identifier: GPL-3.0-or-later
// Grooves the driven car's wheels press into sand or sweep in a gravel road (scripts/tools/tyre_marks.gd): flat quads that
// multiply what is under them by the light a pressed groove would take, so dry and wet sand keep
// their own colour. In gravel they are shallow and ragged, without the tread: loose stones lie
// pushed up beside darker packed earth.
// INSTANCE_CUSTOM: x when it was laid (s, on `now`'s clock), y how deep it starts, zw its ends' slant.
// COLOR: x the way rolled at its start (m), y its length (m), z its width (m),
// w how deep it ends.
shader_type spatial;
render_mode unshaded, blend_mul, skip_vertex_transform, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled;

global uniform vec3 scene_sun_direction;

uniform float now = 0.0;
uniform float hold_s = 60.0;
uniform float fade_s = 30.0;
// The tread's bars: their distance (m) and slope.
uniform float bar_m = 0.085;
uniform float bar_slope = 0.32;
// 1 on gravel, 0 on sand.
uniform float gravel = 0.0;
// Light a groove's walls and floor take from the sky, over the sun's on flat ground.
const float SKY = 0.55;

varying float strength;
varying flat vec3 across_world;
varying flat vec3 along_world;
varying flat vec2 size;
varying float way;
varying vec3 at;

void vertex() {
	strength = mix(INSTANCE_CUSTOM.y, COLOR.w, step(0.0, VERTEX.z)) * (1.0 - smoothstep(hold_s, hold_s + fade_s, now - INSTANCE_CUSTOM.x));
	size = COLOR.yz;
	across_world = normalize(MODEL_MATRIX[0].xyz);
	along_world = normalize(MODEL_MATRIX[2].xyz);
	VERTEX.z += VERTEX.x * (VERTEX.z < 0.0 ? INSTANCE_CUSTOM.z : INSTANCE_CUSTOM.w);
	way = COLOR.x + (VERTEX.z + 0.5) * size.x;
	at = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	VERTEX = (VIEW_MATRIX * vec4(at, 1.0)).xyz * 0.996;
	NORMAL = normalize((VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
}

float hash(vec2 p) {
	return fract(sin(dot(p, vec2(41.3, 289.1))) * 4375.85);
}

float noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = smoothstep(0.0, 1.0, p - i);
	return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + 1.0), f.x), f.y);
}

// Height across the groove (m), `u` metres from its middle: a pressed floor and a pushed-up rim.
float profile(float u, float half_width) {
	float x = abs(u) / half_width;
	return 0.022 * exp(-pow((x - 0.72) / 0.15, 2.0)) - 0.045 * (1.0 - smoothstep(0.42, 0.68, x));
}

void fragment() {
	float half_width = size.y * 0.5;
	// Sand crumbles: the walls wander a little.
	float crumble = noise(at.xz * 9.0) * 0.6 + noise(at.xz * 27.0) * 0.4 - 0.5;
	float stones = noise(at.xz * 38.0);
	float u = (UV.x - 0.5) * size.y + crumble * mix(0.035, 0.07, gravel) + (stones - 0.5) * 0.03 * gravel;
	float slope = (profile(u + 0.004, half_width) - profile(u - 0.004, half_width)) / 0.008 * mix(1.0, 0.45, gravel);
	float x = abs(u) / half_width;
	float floor_part = 1.0 - smoothstep(0.38, 0.55, x);
	// Bars finer than a pixel would shimmer.
	float detail = 1.0 - smoothstep(0.25, 0.6, fwidth(way) / bar_m);
	// A wheel that slides sideways ploughs its own bars away.
	float rolls = 1.0 - smoothstep(0.46, 0.6, size.y);
	float bar = sin((way + abs(u) * 0.35) / bar_m * TAU) * bar_slope * floor_part * detail * rolls * (1.0 - gravel);
	float grit = (noise(at.xz * 60.0) - 0.5) * mix(0.25, 0.5, gravel) * (1.0 - smoothstep(0.7, 1.0, x)) * detail;
	vec3 normal = normalize(vec3(0.0, 1.0, 0.0) - across_world * (slope + grit) - along_world * bar);
	vec3 sun = normalize(scene_sun_direction);
	float flat_light = max(sun.y, 0.08);
	float light = (SKY + max(dot(normal, sun), 0.0) / max(flat_light, 0.35)) / (SKY + flat_light / max(flat_light, 0.35));
	// The earth shows in patches between the stones that stayed, and pale loose ones lie on the rim.
	float bare = 0.52 * smoothstep(0.2, 0.7, noise(at.xz * 5.0) * 0.6 + stones * 0.4);
	light *= 1.0 - mix(0.16, bare, gravel) * floor_part;
	float rim = exp(-pow((x - 0.72) / 0.17, 2.0));
	light += 0.30 * gravel * rim * smoothstep(0.5, 0.75, stones) * detail;
	float fade = strength * (1.0 - smoothstep(0.85, 1.0, abs(UV.x * 2.0 - 1.0)));
	ALBEDO = vec3(mix(1.0, clamp(light, 0.45, 1.35), fade));
}
