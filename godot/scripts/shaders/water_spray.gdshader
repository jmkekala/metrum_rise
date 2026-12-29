// SPDX-License-Identifier: GPL-3.0-or-later

// Water thrown by the water scooter (water_spray.gd). Each quad is a handful of drops, each drawn out
// along its flight. INSTANCE_CUSTOM is its velocity and the time it was thrown; the basis' first two
// columns hold its size and how long it lives.
shader_type spatial;
render_mode cull_disabled, depth_draw_never, blend_mix, world_vertex_coords, shadows_disabled;

uniform float specular = 0.3;
uniform float age_s;
uniform float level;
#include "res://scripts/shaders/standard_light.gdshaderinc"

varying float strength;
varying float torn;
varying flat vec2 seed;
varying flat float drawn_out;

vec2 scattered(vec2 p) {
	return fract(sin(vec2(dot(p, vec2(127.1, 311.7)), dot(p, vec2(269.5, 183.3)))) * 43758.5453);
}

void vertex() {
	float t = max(age_s - INSTANCE_CUSTOM.w, 0.0);
	float size = length(MODEL_MATRIX[0].xyz);
	float life = length(MODEL_MATRIX[1].xyz);
	float phase = clamp(t / life, 0.0, 1.0);
	// The air slows it; it falls all the same.
	vec3 velocity = INSTANCE_CUSTOM.xyz;
	float slowed = (1.0 - exp(-1.3 * t)) / 1.3;
	vec3 middle = MODEL_MATRIX[3].xyz + velocity * slowed;
	middle.y -= 4.0 * t * t;
	vec3 flight = velocity * exp(-1.3 * t) - vec3(0.0, 8.0 * t, 0.0);
	vec3 to_eye = normalize(CAMERA_POSITION_WORLD - middle);
	vec3 along = flight - to_eye * dot(flight, to_eye);
	along = length(along) > 0.05 ? normalize(along) : vec3(0.0, 1.0, 0.0);
	vec3 aside = cross(along, to_eye);
	float wide = size * (0.55 + 1.5 * phase);
	drawn_out = 1.0 + 0.08 * min(length(flight), 10.0);
	float stretched = wide * drawn_out;
	VERTEX = middle + aside * (UV.x - 0.5) * wide + along * (0.5 - UV.y) * stretched;
	// Back in the lake it is gone.
	strength = step(0.0001, t) * step(t, life) * (1.0 - smoothstep(0.45, 1.0, phase))
		* smoothstep(level - 0.12, level + 0.10, middle.y);
	torn = phase;
	seed = fract(INSTANCE_CUSTOM.xz * 7.31 + INSTANCE_CUSTOM.w * 3.7);
}

void fragment() {
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	vec2 edge = UV * 2.0 - 1.0;
	float middle = max(1.0 - dot(edge, edge), 0.0);
	// Drops: small, many, of all sizes, each somewhere else in its cell and some missing.
	const float CELLS = 7.0;
	vec2 p = UV * vec2(CELLS, CELLS);
	vec2 cell = floor(p);
	vec2 random = scattered(cell + floor(seed * 91.0));
	vec2 other = scattered(cell.yx + 17.0 + floor(seed * 57.0));
	vec2 from = p - cell - mix(vec2(0.28), vec2(0.72), random);
	from.y /= mix(1.0, min(drawn_out, 2.2), 0.5);
	float radius = mix(0.04, 0.16, other.x * other.x) * mix(1.15, 0.6, torn);
	// Never finer than the pixel: it pales instead, so it does not sparkle.
	float pixel = max(fwidth(p.x), fwidth(p.y));
	float drawn = max(radius, pixel * 0.6);
	float drop = (1.0 - smoothstep(drawn * 0.55, drawn, length(from))) * (radius * radius) / (drawn * drawn);
	float here = smoothstep(0.0, 0.55, middle) * step(other.y, 0.35 + 0.6 * middle);
	ALPHA = strength * drop * here * 0.32;
	ALBEDO = vec3(0.74, 0.79, 0.81);
	ROUGHNESS = 0.6;
	NORMAL = normalize((VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz + VIEW * 0.45);
}
