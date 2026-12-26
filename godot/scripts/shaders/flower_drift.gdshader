// SPDX-License-Identifier: GPL-3.0-or-later

// Planted flowers and shrubs (flower_drift.gd): a flower placement draws a small drift of plants
// with leaves and grass between them, so neighbouring placements grow together. Each vertex
// carries (level, begin_m, end_m, kind * 2 + rank) in CUSTOM0 and its own plant's foot in UV2.
// A smooth world noise thins the drift by rank: dense cores, a thin leafy edge, and no ring where
// the brush stopped. Leaves take the lawn's ambient, as the hedge does.

shader_type spatial;
render_mode world_vertex_coords, cull_disabled;

#include "res://scripts/shaders/vegetation_wind.gdshaderinc"
#include "res://scripts/shaders/terrain_stroke_change.gdshaderinc"
#include "res://scripts/shaders/driven_press.gdshaderinc"
#include "res://scripts/shaders/terrain_brush.gdshaderinc"

const float SWITCH_FADE = 1.2;
// The atlases paint petals for the engine's weak ambient; the lawn's ambient is stronger.
const float BLOOM_GAIN = 0.85;
const float KIND_LEAF = 0.0;
const float KIND_BLOOM = 1.0;
const float KIND_BLADE = 2.0;
// Metres a noise cell of the drift's density spans, about the width of one clump.
const float DRIFT_CELL_M = 2.6;
// Where the grass blades between the plants shrink into the ground: with the meadow's own.
const vec2 BLADE_END_M = vec2(28.0, 60.0);
// The mean albedo of the lawn and meadow the drift stands in, which blades take, and which every
// card leans to with distance, as the grass seen between petals mixes with them.
const vec3 SWARD = vec3(0.150, 0.205, 0.080);

uniform sampler2D leaves : source_color, filter_linear_mipmap_anisotropic, repeat_disable;
uniform vec3 leaf_mean = vec3(0.6);
uniform float height_m = 1.0;
// Share of the plants the noise may thin away; zero for a shrub.
uniform float thinning = 0.0;
// Brightness of the leaves against the atlas.
uniform float leaf_gain = 1.0;
uniform float ground_shadow_ambient = 0.5;
uniform float ground_shadow_sun_strength = 0.5;
global uniform vec4 scene_floor_ambient_light : source_color;

varying flat vec2 keeps;
varying flat float kind;
varying flat float cloud_sun;
varying float shadow_keep;
varying float up_plant;
varying float ground_mix;
varying float shade;

float drift_hash(vec2 cell) {
	uvec2 c = uvec2(ivec2(cell));
	uint h = c.x * 1597334677u ^ c.y * 3812015801u;
	h = (h ^ (h >> 16u)) * 2246822519u;
	return float((h ^ (h >> 13u)) >> 8u & 0xFFFFu) / 65535.0;
}

float drift_density(vec2 xz) {
	vec2 at = xz / DRIFT_CELL_M;
	vec2 cell = floor(at);
	vec2 f = smoothstep(0.0, 1.0, at - cell);
	return mix(mix(drift_hash(cell), drift_hash(cell + vec2(1.0, 0.0)), f.x),
		mix(drift_hash(cell + vec2(0.0, 1.0)), drift_hash(cell + vec2(1.0)), f.x), f.y);
}

void vertex() {
	vec3 origin = MODEL_MATRIX[3].xyz;
	vec3 main_camera = MAIN_CAM_INV_VIEW_MATRIX[3].xyz;
	float distance_m = distance(origin, main_camera);
	keeps = vec2(smoothstep(CUSTOM0.z, CUSTOM0.z * SWITCH_FADE, distance_m), CUSTOM0.y > 0.0
		? smoothstep(CUSTOM0.y, CUSTOM0.y * SWITCH_FADE, distance_m) : 2.0);
	if (vegetation_shadow_pass(CAMERA_POSITION_WORLD, main_camera)) {
		keeps = keeps.x <= 0.5 && 0.5 < keeps.y ? vec2(0.0, 2.0) : vec2(1.0);
	}
	kind = floor(CUSTOM0.w * 0.5);
	float rank = CUSTOM0.w - 2.0 * kind;
	cloud_sun = vegetation_cloud_sun(origin);
	shadow_keep = vegetation_shadow_keep(distance_m);
	vec3 foot = (MODEL_MATRIX * vec4(UV2.x, 0.0, UV2.y, 1.0)).xyz;
	// Blooms go first, then the leaves, so a thin edge is mostly leaves.
	float density = 1.0 - thinning * (1.0 - smoothstep(0.22, 0.68, drift_density(foot.xz)));
	float grown = kind == KIND_BLADE ? 1.0 - smoothstep(BLADE_END_M.x, BLADE_END_M.y, distance_m)
		: smoothstep(rank - 0.12, rank + 0.02, density * (kind == KIND_LEAF ? 1.35 : 1.0));
	if (keeps.x >= min(keeps.y, 1.0) || grown <= 0.02) {
		VERTEX = origin;
	} else {
		up_plant = clamp((VERTEX.y - foot.y) / (height_m * length(MODEL_MATRIX[1].xyz)), 0.0, 1.0);
		VERTEX = foot + (VERTEX - foot) * mix(0.55, 1.0, grown);
		if (kind == KIND_BLADE) VERTEX.y = foot.y + (VERTEX.y - foot.y) * grown;
		float gust;
		VERTEX += vegetation_wind_offset(origin.xz, COLOR.a, weather_wind.x, distance_m, VIEWPORT_SIZE, gust);
		if (rotor_wind.w > 0.0) {
			VERTEX += rotor_wind_push(VERTEX, COLOR.a);
		}
		VERTEX = driven_pressed(VERTEX, foot.y);
	}
	ground_mix = smoothstep(30.0, 220.0, distance_m);
	shade = vegetation_canopy_shade(origin.xz, distance_m, CANOPY_BASE_TOP_M);
	VERTEX.y += terrain_stroke_change_at(origin.xz);
}

void fragment() {
	// The authored normals describe the plant, not the card: both faces keep them.
	NORMAL = FRONT_FACING ? NORMAL : -NORMAL;
	vec4 leaf = vec4(1.0);
	vec3 colour = SWARD * mix(0.62, 1.12, up_plant);
	if (kind != KIND_BLADE) {
		leaf = texture(leaves, UV);
		colour = COLOR.rgb * leaf.rgb / leaf_mean;
		if (kind == KIND_LEAF) {
			colour = mix(foliage_colour(colour) * leaf_gain, SWARD * leaf.rgb / leaf_mean, 0.35);
		} else {
			colour *= BLOOM_GAIN;
		}
		// The foot stands in the shade of its own leaves.
		colour *= mix(0.62, 1.0, smoothstep(0.0, 0.45, up_plant));
		colour = mix(colour, SWARD, ground_mix * (kind == KIND_BLOOM ? 0.15 : 0.50));
	}
	ALBEDO = colour * shade;
	ROUGHNESS = 1.0;
	SPECULAR = 0.0;
	IRRADIANCE = vec4(ground_shadow_ambient * scene_floor_ambient_light.rgb
		* mix(0.62, 1.05, up_plant), 1.0);
	BACKLIGHT = kind == KIND_BLOOM ? ALBEDO * 0.3 : vegetation_backlight(ALBEDO);
	float threshold = vegetation_dither_threshold(
		vegetation_dither_pixel(FRAGCOORD.xy, PROJECTION_MATRIX, VIEWPORT_SIZE));
	ALPHA = threshold >= keeps.x && threshold < keeps.y ? leaf.a : 0.0;
	ALPHA_SCISSOR_THRESHOLD = 0.4;
	if (terrain_brush_enabled) {
		apply_terrain_brush((INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz, ALBEDO, EMISSION);
	}
}

void light() {
	float shadow = vegetation_shadow(ATTENUATION, LIGHT_IS_DIRECTIONAL, shadow_keep);
	if (LIGHT_IS_DIRECTIONAL) {
		shadow *= cloud_sun;
	}
	if (LIGHT_IS_DIRECTIONAL && kind == KIND_BLADE) {
		// The ground's sun model, so a blade is the colour of the turf it stands in.
		DIFFUSE_LIGHT += ALBEDO * LIGHT_COLOR * ground_shadow_sun_strength * shadow;
	} else {
		DIFFUSE_LIGHT += vegetation_diffuse_light(NORMAL, LIGHT, LIGHT_COLOR, shadow, BACKLIGHT, 0.0);
	}
}
