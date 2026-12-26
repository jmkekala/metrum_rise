// SPDX-License-Identifier: GPL-3.0-or-later
shader_type spatial;
// Mudguards, basket and guards are single sheets, seen from both sides.
render_mode cull_disabled;

// The bicycles and e-scooters under the cyclists (docs/vehicles.md "Bicycles"), drawn from the cyclists' own rows:
// INSTANCE_CUSTOM.x is the turn of the cranks, 0 to 1 with the right pedal up at 0, the same phase
// that picks the rider's pose; .y the rider's look, which picks the paint.
// The mesh (tools/bicycles.py): CUSTOM0.rgb a part's colour, CUSTOM0.a what moves it (0 nothing, 1/3
// a wheel, 2/3 the cranks, 1 a pedal), UV2 the pivot (z, y), UV.x 1 on paint, UV.y the roughness. In
// CUSTOM0 because Compatibility multiplies COLOR by an instance colour nobody writes (`RENDER-70`).

// Wheel turns to one of the cranks: whole, so the wheels meet where the phase wraps. An e-scooter
// has none, but its small wheels turn by the same phase.
uniform float gear = 3.0;
uniform float crank_length = 0.165;
// The walkers' draw distance fade band from the camera, metres (agents.gd sets it from Rust).
uniform vec2 draw_fade_m = vec2(1.0e9, 2.0e9);
uniform float specular = 0.5;

const int PAINT_COUNT = 8;
const vec3 PAINTS[PAINT_COUNT] = vec3[](
	vec3(0.02, 0.02, 0.022), vec3(0.36, 0.025, 0.03), vec3(0.02, 0.09, 0.22),
	vec3(0.05, 0.20, 0.12), vec3(0.62, 0.60, 0.52), vec3(0.10, 0.33, 0.36),
	vec3(0.65, 0.33, 0.03), vec3(0.16, 0.17, 0.19));

varying flat float draw_fade;
varying flat vec3 paint;
varying vec3 part_colour;

// Godot's lighting with the cloud shadow on the sun; reads `specular`.
#include "res://scripts/shaders/standard_light.gdshaderinc"
#include "res://scripts/shaders/agent_draw_fade.gdshaderinc"
#include "res://scripts/shaders/street_lamp_light.gdshaderinc"
#include "res://scripts/shaders/taken_people.gdshaderinc"

void vertex() {
	int moved_by = int(round(CUSTOM0.a * 3.0));
	float angle = INSTANCE_CUSTOM.x * TAU * (moved_by == 1 ? gear : 1.0);
	// Rolling forwards takes the top of a wheel towards +Z: in (y, z).
	mat2 roll = mat2(vec2(cos(angle), sin(angle)), vec2(-sin(angle), cos(angle)));
	if (moved_by == 3) {
		// Carried round by its crank, level: the right pedal (-X) is up at 0, the left down.
		vec2 crank = vec2(VERTEX.x < 0.0 ? crank_length : -crank_length, 0.0);
		VERTEX.yz += roll * crank - crank;
	} else if (moved_by > 0) {
		VERTEX.yz = UV2.yx + roll * (VERTEX.yz - UV2.yx);
		NORMAL.yz = roll * NORMAL.yz;
	}
	paint = PAINTS[min(int(fract(INSTANCE_CUSTOM.y * 37.0) * float(PAINT_COUNT)), PAINT_COUNT - 1)];
	part_colour = CUSTOM0.rgb;
	draw_fade = agent_draw_fade(MODEL_MATRIX, MAIN_CAM_INV_VIEW_MATRIX, draw_fade_m);
	// Faded out, or met by the player: every triangle collapses to the origin and rasterizes nothing.
	if (draw_fade <= 0.0 || person_taken(INSTANCE_CUSTOM.y)) {
		VERTEX = vec3(0.0);
	}
}

void fragment() {
	if (agent_draw_dropped(draw_fade, FRAGCOORD.xy)) {
		discard;
	}
	if (!FRONT_FACING) {
		NORMAL = -NORMAL;
	}
	ALBEDO = mix(part_colour, paint, step(0.5, UV.x));
	ROUGHNESS = UV.y;
	METALLIC = 0.0;
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	EMISSION += ALBEDO * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL,
		NORMAL_MAP, NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
}
