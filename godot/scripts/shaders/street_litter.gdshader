// SPDX-License-Identifier: GPL-3.0-or-later
// Leaves and grit lying on the streets (scripts/tools/street_litter.gd). A piece lies still until the
// ground under it is swept, then the brush throws it up and in, and the machine's mouth takes it.
// All of it follows from when the ground was swept (street_sweep.gdshaderinc), so nothing is simulated.
// INSTANCE_CUSTOM: three random numbers, and 1 for a leaf or 0 for a stone.
shader_type spatial;
render_mode cull_disabled;

#include "res://scripts/shaders/street_sweep.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"

// The suction mouth in the world.
global uniform vec4 street_sweeper_mouth;
// The driven vehicle, the scooter or the person: where (xy = world x, z), how far round it the air
// is stirred (z, metres) and how much (w, 0 to 1; zero: nobody passes).
global uniform vec4 street_stir;
// Its clock, seconds: leaves settle over a paused city too.
global uniform float street_stir_clock;
uniform float specular = 0.35;
#include "res://scripts/shaders/standard_light.gdshaderinc"

varying float is_leaf;

mat3 turned(vec3 axis, float angle) {
	float s = sin(angle);
	float c = cos(angle);
	float o = 1.0 - c;
	return mat3(
		vec3(o * axis.x * axis.x + c, o * axis.x * axis.y + axis.z * s, o * axis.z * axis.x - axis.y * s),
		vec3(o * axis.x * axis.y - axis.z * s, o * axis.y * axis.y + c, o * axis.y * axis.z + axis.x * s),
		vec3(o * axis.z * axis.x + axis.y * s, o * axis.y * axis.z - axis.x * s, o * axis.z * axis.z + c));
}

void vertex() {
	is_leaf = INSTANCE_CUSTOM.w;
	vec3 lies = MODEL_MATRIX[3].xyz;
	float first = swept_at(lies.xz);
	if (street_stir.w > 0.0 && is_leaf > 0.5) {
		// A leaf by the passing player lifts at one edge, shivers and slides a hand's width, and
		// lies as it lay once they are past.
		vec2 from = lies.xz - street_stir.xy;
		float away = length(from) / street_stir.z;
		float near = 1.0 - smoothstep(0.25, 1.0, away);
		float force = street_stir.w * near * mix(0.35, 1.0, INSTANCE_CUSTOM.x);
		if (force > 0.0) {
			float beat = street_stir_clock * mix(7.0, 12.0, INSTANCE_CUSTOM.y) + INSTANCE_CUSTOM.z * 6.283;
			vec2 way = from / max(length(from), 0.05);
			vec2 slide = (way * 0.22 + vec2(-way.y, way.x) * 0.09 * sin(beat * 0.6)) * force;
			vec3 hinge = normalize(vec3(-way.y, 0.0, way.x) + vec3(0.0, 0.3 * (INSTANCE_CUSTOM.z - 0.5), 0.0));
			mat3 tip = turned(hinge, -force * (0.42 + 0.3 * sin(beat)));
			mat3 rests = mat3(MODEL_MATRIX);
			mat3 back = inverse(rests);
			float lift = force * (0.05 + 0.035 * sin(beat + 1.0));
			VERTEX = back * (tip * rests * VERTEX + vec3(slide.x, lift, slide.y));
			NORMAL = normalize(back * (tip * rests * NORMAL));
		}
	}
	if (first > 0.0) {
		float life = mix(0.45, 0.95, INSTANCE_CUSTOM.x);
		float age = (street_sweep.y - first) / life;
		if (age >= 1.0) {
			VERTEX = vec3(0.0);
		} else {
			float ease = age * age * (3.0 - 2.0 * age);
			float hop = 4.0 * age * (1.0 - age) * mix(0.10, 0.42, INSTANCE_CUSTOM.y * INSTANCE_CUSTOM.y) * mix(0.6, 1.0, is_leaf);
			// Thrown sideways first, round with the brush, then drawn in.
			vec2 to_mouth = street_sweeper_mouth.xz - lies.xz;
			vec2 beside = vec2(-to_mouth.y, to_mouth.x) * (INSTANCE_CUSTOM.z - 0.5) * 0.7 * age * (1.0 - age);
			vec3 moved = vec3(to_mouth * ease + beside, (street_sweeper_mouth.y - lies.y) * ease * ease + hop).xzy;
			vec3 axis = normalize(INSTANCE_CUSTOM.xyz - 0.5 + vec3(0.01));
			mat3 tumble = turned(axis, age * mix(6.0, 17.0, INSTANCE_CUSTOM.z));
			mat3 back = inverse(mat3(MODEL_MATRIX));
			VERTEX = back * (tumble * mat3(MODEL_MATRIX) * VERTEX * (1.0 - 0.6 * ease) + moved);
			NORMAL = normalize(back * (tumble * mat3(MODEL_MATRIX) * NORMAL));
		}
	}
}

void fragment() {
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	vec3 albedo = COLOR.rgb;
	float rough = mix(0.95, 0.72, is_leaf);
	weather_wet_surface(weather_wetness(1.0), 0.6, albedo, rough);
	ALBEDO = albedo;
	ROUGHNESS = rough;
	if (!FRONT_FACING) {
		NORMAL = -NORMAL;
	}
}
