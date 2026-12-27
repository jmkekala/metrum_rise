// SPDX-License-Identifier: GPL-3.0-or-later

// Garden and yard plants (`VEG-41`, docs/terrain.md "Garden and yard plants"): the tiers of one
// member merged into one mesh, each vertex carrying its tier in CUSTOM0 as (tier, begin_m, end_m):
// the distances its tier takes over at and hands over at (tree_species.gd's garden catalogue).
// Each plant picks its tier by its own distance to the main camera and dissolves between
// neighbouring tiers by the canopy's dither, over GARDEN_FADE of each switch distance; a vertex of
// a tier the plant draws no pixel of collapses to the plant's origin and costs no pixels. Every
// tier's vertices are still submitted: a near patch's vertex cost is the sum of the member's tiers.
// The forest's shaders do not include this; it includes theirs for the shared wind.
//
// The includer defines GARDEN_CUTOUT for the leaf cards' material and declares nothing else.

// BaseMaterial3D's default dielectric specular, the one value of both terms: the fragment's
// SPECULAR (the sky's reflection) and standard_light.gdshaderinc's sun highlight, which reads it
// by this name (so it is declared before its light()). garden_plant_test.gd sets it to zero to draw
// a member with no specular term.
uniform float specular = 0.5;

// The share of the view-dependent terms a fragment keeps (see fragment()); light() reads it.
varying float garden_gloss;
#define STANDARD_LIGHT_BACKLIGHT
#define STANDARD_LIGHT_SPECULAR_SCALE garden_gloss
#include "res://scripts/shaders/standard_light.gdshaderinc"
#include "res://scripts/shaders/vegetation_wind.gdshaderinc"
#include "res://scripts/shaders/terrain_stroke_change.gdshaderinc"

// The family's maps: albedo (sRGB; the cutout's alpha is coverage with per-cell mips from the
// converter), normal (OpenGL tangent space) and ORM (occlusion, roughness, metallic).
uniform sampler2D garden_albedo : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D garden_normal : hint_normal, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D garden_orm : hint_default_white, filter_linear_mipmap_anisotropic, repeat_enable;
// The file's alphaCutoff (garden.json); the cards are cut there.
uniform float alpha_cutoff = 0.5;

// A switch dissolves from its distance to GARDEN_FADE times it, as the canopy's two near levels
// dissolve over 10 m from 45 m.
const float GARDEN_FADE = 1.2;
// Branch sway and leaf flutter on top of the shared sway, in metres at weight one and the
// fair-weather wind: the branch term at the shared sway's own frequency, shifted by the branch's
// phase (TEXCOORD_1.x), and the flutter at four times it, as the trees' own flutter term; whole
// multiples of one frequency cannot beat against it. Both ride the shared gate and gust.
const float GARDEN_BRANCH_SWAY_M = 0.06;
const float GARDEN_FLUTTER_M = 0.015;

// Dither thresholds [x, y) a vertex's tier keeps for a plant at `distance_m`: the share its
// successor has taken up to the share it has taken from its predecessor. Tier 0 has no begin.
vec2 garden_tier_keeps(vec2 begin_end, float distance_m) {
	float handed_on = smoothstep(begin_end.y, begin_end.y * GARDEN_FADE, distance_m);
	float taken = begin_end.x > 0.0
		? smoothstep(begin_end.x, begin_end.x * GARDEN_FADE, distance_m) : 2.0;
	return vec2(handed_on, taken);
}

varying flat vec2 garden_keeps;

void vertex() {
	vec3 origin = MODEL_MATRIX[3].xyz;
	vec3 main_camera = MAIN_CAM_INV_VIEW_MATRIX[3].xyz;
	float distance_m = distance(origin, main_camera);
	garden_keeps = garden_tier_keeps(CUSTOM0.yz, distance_m);
	// One tier casts whole, the one holding the middle threshold, and the opaque wood switches
	// there too: a discard would move it off the opaque fast path, as the canopy's wood.
	bool whole = vegetation_shadow_pass(CAMERA_POSITION_WORLD, main_camera);
#ifndef GARDEN_CUTOUT
	whole = true;
#endif
	if (whole) {
		garden_keeps = garden_keeps.x <= 0.5 && 0.5 < garden_keeps.y ? vec2(0.0, 2.0) : vec2(1.0);
	}
	if (garden_keeps.x >= min(garden_keeps.y, 1.0)) {
		VERTEX = origin;
	} else {
		float gust;
		VERTEX += vegetation_wind_offset(origin.xz, COLOR.a, weather_wind.x, distance_m, VIEWPORT_SIZE,
			gust);
		float gate = vegetation_wind_visibility(distance_m, VIEWPORT_SIZE, WIND_MAX_OFFSET_M)
			* wind_strength * weather_wind_strength() * gust;
		float phase = vegetation_wind_phase(origin.xz, weather_wind.x) + TAU * UV2.x;
		vec2 direction = vegetation_wind_direction();
		vec3 across = vec3(-direction.y, 0.0, direction.x);
		VERTEX += (across * GARDEN_BRANCH_SWAY_M * COLOR.a * sin(phase)
			+ NORMAL * GARDEN_FLUTTER_M * UV2.y * sin(phase * 4.0)) * gate;
		if (rotor_wind.w > 0.0) {
			VERTEX += rotor_wind_push(VERTEX, COLOR.a);
		}
	}
	VERTEX.y += terrain_stroke_change_at(origin.xz);
}

void fragment() {
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	vec4 albedo = texture(garden_albedo, UV);
	vec3 orm = texture(garden_orm, UV).rgb;
	// COLOR is the authored vertex rgb times the instance tint (Godot folds the MultiMesh colour in).
	ALBEDO = albedo.rgb * COLOR.rgb;
	AO = orm.r;
	ROUGHNESS = orm.g;
	METALLIC = orm.b;
	SPECULAR = specular;
	// A card's normal is its crown's outward normal (the models' contract), the same on both faces
	// of a pair, so a face turned to the viewer can carry a normal turned away from it. Its diffuse
	// and backlight are the crown's light as authored; its view-dependent terms are not: at a
	// grazing or reversed angle the sun's highlight and the sky's reflection take the engine's
	// grazing Fresnel and paint dark leaves blue-grey. Both fade out as the normal turns from the
	// viewer, below the 0.6 of N.V where Schlick's (1 - N.V)^5 passes 1%. Inside the crown the leaves
	// also see less of the sky than its diffuse occlusion says: the vertex grey (the crown occlusion,
	// already in ALBEDO) squared is their specular occlusion.
	float crown_occlusion = min(COLOR.g, 1.0);
	garden_gloss = smoothstep(0.0, 0.6, dot(NORMAL, VIEW)) * crown_occlusion * crown_occlusion;
	RADIANCE = vec4(vec3(0.0), 1.0 - garden_gloss);
	NORMAL_MAP = texture(garden_normal, UV).rgb;
	// Light through leaves, per texel by its green dominance: a red or yellow fruit cell takes
	// none, and does not switch it off for the leaves beside it.
	BACKLIGHT = vegetation_backlight(ALBEDO);
#ifdef GARDEN_CUTOUT
	float threshold = vegetation_dither_threshold(
		vegetation_dither_pixel(FRAGCOORD.xy, PROJECTION_MATRIX, VIEWPORT_SIZE));
	ALPHA = threshold >= garden_keeps.x && threshold < garden_keeps.y ? albedo.a : 0.0;
	ALPHA_SCISSOR_THRESHOLD = alpha_cutoff;
#endif
}
