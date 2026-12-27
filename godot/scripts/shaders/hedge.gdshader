// SPDX-License-Identifier: GPL-3.0-or-later

// One metre of the clipped hedge (tools/model_hedge.py): three levels in one mesh, each vertex
// carrying (level, begin_m, end_m) in CUSTOM0 as the scattered plants' (scatter_plant.gdshaderinc),
// each module dissolving between neighbours by its own distance. The instance's custom lane holds
// the crown cover around it (x) and whether its start (y) and its end (z) are free, where the
// hedge rounds off. UV2 is where on the module's ground, along and across it, a leaf is anchored,
// CORE_MARK further along for the core.

shader_type spatial;
render_mode world_vertex_coords, cull_disabled;

#include "res://scripts/shaders/vegetation_wind.gdshaderinc"
#include "res://scripts/shaders/terrain_stroke_change.gdshaderinc"
#include "res://scripts/shaders/hedge_form.gdshaderinc"
#include "res://scripts/shaders/hedge_light.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"
#include "res://scripts/shaders/terrain_brush.gdshaderinc"

const float SWITCH_FADE = 1.2;
// How far inside a free end the hedge starts to round off, metres.
const float END_ROUND_M = 0.49;
// How much longer a leaf is drawn there, where the way around is twice as long as the row's.
const float END_STRETCH = 1.4;
// What the model adds to the anchors of its dark core, and how far inside the leaves of an end it stays.
const float CORE_MARK = 4.0;
const float CORE_INSET_M = 0.06;
// Crown cover at which a hedge stops standing in the open, and at which the crowns have taken all
// of the open's extra sky (scatter_plant.gdshaderinc).
const float OPEN_COVER = 0.05;
const float FOREST_COVER = 0.20;

// A car run into the hedge (drive_mode.gd): where, and how far it leans right now, metres.
global uniform vec4 hedge_knock;
// How far from the knock the hedge still moves, metres.
const float KNOCK_REACH_M = 2.2;

// Where its shadow leaves the middle level (`TreeSpecies.HEDGE_SHADOW_SWITCH_M`), metres.
uniform float shadow_switch_m = 16.0;
uniform sampler2D leaves : source_color, filter_linear_mipmap_anisotropic, repeat_disable;

varying flat vec2 keeps;

void vertex() {
	vec3 origin = MODEL_MATRIX[3].xyz;
	vec3 main_camera = MAIN_CAM_INV_VIEW_MATRIX[3].xyz;
	float distance_m = distance(origin, main_camera);
	keeps = vec2(smoothstep(CUSTOM0.z, CUSTOM0.z * SWITCH_FADE, distance_m), CUSTOM0.y > 0.0
		? smoothstep(CUSTOM0.y, CUSTOM0.y * SWITCH_FADE, distance_m) : 2.0);
	// One level casts whole: the middle one near the camera, else the last. The stream node draws
	// the casters apart (`InstalledBatch::stand_in`).
	if (vegetation_shadow_pass(CAMERA_POSITION_WORLD, main_camera)) {
		bool near = distance_m < shadow_switch_m;
		keeps = CUSTOM0.x == (near ? 1.0 : 2.0) ? vec2(0.0, 2.0) : vec2(1.0);
	}
	cloud_sun = vegetation_cloud_sun(origin);
	open_sky = vec4(ground_shadow_ambient * scene_floor_ambient_light.rgb,
		1.0 - smoothstep(OPEN_COVER, FOREST_COVER, INSTANCE_CUSTOM.x));
	shadow_keep = vegetation_shadow_keep(distance_m);
	if (keeps.x >= min(keeps.y, 1.0)) {
		// A level the module draws no pixel of collapses and is never rasterised.
		VERTEX = origin;
	} else {
		// The module's own frame: along the row, across it and up from the sloping ground.
		vec3 row = MODEL_MATRIX[0].xyz;
		vec2 side = MODEL_MATRIX[2].xz;
		vec3 at = VERTEX - origin;
		float along = dot(at.xz, row.xz);
		float across = dot(at.xz, side);
		float height = at.y - along * row.y;
		bool core = UV2.x > 0.5 * CORE_MARK;
		vec2 anchor = core ? UV2 - vec2(CORE_MARK, 0.0) : UV2;
		vec3 form = hedge_form(origin.xz + row.xz * along);
		// The last stretch before a free end wraps around it: both sides turn in along a squarish
		// quarter circle and meet at the end's middle, a little past it so that no seam opens. A
		// leaf turns as a whole about its anchor, drawn out a little along the longer way round.
		// A module's joined ends stay out of it by the flag itself: any rounding there would tear
		// the hedge open.
		float way = anchor.x < 0.0 ? -1.0 : 1.0;
		float hand = anchor.y < 0.0 ? -1.0 : 1.0;
		float from_end = 0.5 - abs(anchor.x);
		vec3 row_way = normalize(vec3(row.x, 0.0, row.z)) * way;
		vec3 side_way = vec3(side.x, 0.0, side.y) * hand;
		if ((way < 0.0 ? INSTANCE_CUSTOM.y : INSTANCE_CUSTOM.z) > 0.5 && from_end < END_ROUND_M) {
			float turned = min(1.0 - from_end / END_ROUND_M, 1.1) * 0.5 * PI;
			vec2 turn = vec2(cos(turned), sin(turned));
			vec2 cubes = turn * turn * abs(turn);
			vec2 plan = turn / pow(cubes.x + cubes.y, 1.0 / 3.0);
			float ahead = (along - anchor.x) * way * mix(1.0, END_STRETCH, turn.y);
			float out_m = (across - anchor.y) * hand;
			along = way * (0.5 - END_ROUND_M + (END_ROUND_M - (core ? CORE_INSET_M : 0.0)) * plan.y + out_m * turn.y + ahead * turn.x);
			across = hand * (abs(anchor.y) * plan.x + out_m * turn.x - ahead * turn.y);
			height *= mix(0.90, 1.0, max(turn.x, 0.0));
			float facing_out = dot(NORMAL, side_way);
			float facing_on = dot(NORMAL, row_way);
			NORMAL = row_way * (facing_out * turn.y + facing_on * turn.x)
				+ side_way * (facing_out * turn.x - facing_on * turn.y) + vec3(0.0, NORMAL.y, 0.0);
		}
		across *= form.x;
		height *= form.y;
		VERTEX = origin + row * along + vec3(side.x, 0.0, side.y) * across + vec3(0.0, height, 0.0);
		float gust;
		VERTEX += vegetation_wind_offset(origin.xz, COLOR.a, weather_wind.x, distance_m, VIEWPORT_SIZE, gust);
		if (rotor_wind.w > 0.0) {
			VERTEX += rotor_wind_push(VERTEX, 1.4 * COLOR.a);
		}
		vec2 from_knock = (VERTEX.xz - hedge_knock.xy) / KNOCK_REACH_M;
		float shaken = exp(-dot(from_knock, from_knock)) * min(height, 2.0);
		// Each leaf cluster a little behind the next, so the hedge shivers and does not just tilt.
		VERTEX.xz += hedge_knock.zw * shaken * (0.75 + 0.5 * fract(anchor.x * 7.3 + anchor.y * 3.1 + height * 2.7));
		VERTEX.y -= length(hedge_knock.zw) * shaken * 0.25;
		open_sky.rgb *= hedge_open_sky(NORMAL.y);
		COLOR.rgb *= form.z * vegetation_canopy_shade(origin.xz, distance_m, CANOPY_BASE_TOP_M);
	}
	VERTEX.y += terrain_stroke_change_at(origin.xz);
}

void fragment() {
	// The authored normals describe the hedge, not the card: both faces keep them.
	NORMAL = FRONT_FACING ? NORMAL : -NORMAL;
	vec4 leaf = texture(leaves, UV);
	ALBEDO = foliage_colour(COLOR.rgb * leaf.rgb) * mix(1.0, WET_LEAVES, weather_rain.y);
	ROUGHNESS = 1.0;
	SPECULAR = 0.0;
	IRRADIANCE = open_sky;
	// Leaves deep between the clusters pass no light on: only the lit skin glows against the sun.
	BACKLIGHT = vegetation_backlight(ALBEDO) * COLOR.g;
	float threshold = vegetation_dither_threshold(
		vegetation_dither_pixel(FRAGCOORD.xy, PROJECTION_MATRIX, VIEWPORT_SIZE));
	ALPHA = threshold >= keeps.x && threshold < keeps.y ? leaf.a : 0.0;
	ALPHA_SCISSOR_THRESHOLD = 0.4;
	if (terrain_brush_enabled) {
		apply_terrain_brush((INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz, ALBEDO, EMISSION);
	}
}
