// SPDX-License-Identifier: GPL-3.0-or-later
shader_type spatial;
render_mode cull_disabled;

// The umbrellas of the people on foot, drawn from the walkers' own rows (umbrellas.gd makes the mesh):
// it stands on the origin where the hand holds it, its shaft along +Y. UV.x is 1 on the cloth, UV.y how
// far out from the shaft a point of it is.

#include "res://scripts/shaders/umbrella.gdshaderinc"
#include "res://scripts/shaders/taken_people.gdshaderinc"

// Where the figure's hand holds it (tools/people/export_crowd.py GRIP), and its lean over the head.
uniform vec3 grip = vec3(-0.15, 1.10, 0.32);
uniform vec2 lean = vec2(0.10, -0.24);
// The walkers' draw distance fade band from the camera, metres (agents.gd sets it from Rust).
uniform vec2 draw_fade_m = vec2(1.0e9, 2.0e9);
uniform float specular = 0.4;

// Linear. Dark ones are the most common.
const int CLOTH_COUNT = 10;
const vec3 CLOTHS[CLOTH_COUNT] = vec3[](
	vec3(0.012, 0.012, 0.014), vec3(0.014, 0.014, 0.016), vec3(0.018, 0.018, 0.020), vec3(0.015, 0.028, 0.080),
	vec3(0.015, 0.028, 0.080), vec3(0.28, 0.018, 0.020), vec3(0.03, 0.11, 0.085), vec3(0.50, 0.29, 0.03),
	vec3(0.20, 0.21, 0.22), vec3(0.16, 0.05, 0.11));

varying flat float draw_fade;
varying flat vec3 cloth;

#include "res://scripts/shaders/standard_light.gdshaderinc"
#include "res://scripts/shaders/agent_draw_fade.gdshaderinc"
#include "res://scripts/shaders/street_lamp_light.gdshaderinc"

void vertex() {
	float look = INSTANCE_CUSTOM.y;
	float open = umbrella_open(look);
	draw_fade = agent_draw_fade(MODEL_MATRIX, MAIN_CAM_INV_VIEW_MATRIX, draw_fade_m);
	cloth = CLOTHS[min(int(fract(look * UMBRELLA_DIGITS * 40.0) * float(CLOTH_COUNT)), CLOTH_COUNT - 1)];
	if (open <= 0.0 || draw_fade <= 0.0 || person_taken(look)) {
		VERTEX = vec3(0.0);
	} else {
		// Folded, the cloth hangs along the shaft from its top.
		float folded = UV.x * (1.0 - open);
		VERTEX.xz *= 1.0 - 0.93 * folded;
		VERTEX.y -= 0.42 * UV.y * folded;
		vec3 up = normalize(vec3(lean.x, 1.0, lean.y));
		vec3 right = normalize(vec3(up.y, -up.x, 0.0));
		mat3 stand = mat3(right, up, cross(right, up));
		VERTEX = grip + stand * VERTEX * smoothstep(0.0, 0.2, open);
		NORMAL = stand * NORMAL;
	}
}

void fragment() {
	if (agent_draw_dropped(draw_fade, FRAGCOORD.xy)) {
		discard;
	}
	if (!FRONT_FACING) {
		NORMAL = -NORMAL;
	}
	// The ribs, and the cloth from below, where the sky shines through a little.
	ALBEDO = mix(vec3(0.05), cloth * COLOR.r * (FRONT_FACING ? 1.0 : 0.6), UV.x);
	ROUGHNESS = 0.42;
	METALLIC = 0.0;
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	EMISSION += ALBEDO * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL,
		NORMAL_MAP, NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
}
