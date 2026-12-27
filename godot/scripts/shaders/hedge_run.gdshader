// SPDX-License-Identifier: GPL-3.0-or-later

// A straight run of the hedge past its modules (tree_species.gd's hedge_run_mesh): one rounded
// body in the colour the modules' last level averages to, varying along the ground as they do.

shader_type spatial;
render_mode world_vertex_coords;

#include "res://scripts/shaders/vegetation_wind.gdshaderinc"
#include "res://scripts/shaders/terrain_stroke_change.gdshaderinc"
#include "res://scripts/shaders/hedge_form.gdshaderinc"
#include "res://scripts/shaders/hedge_light.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"
#include "res://scripts/shaders/terrain_brush.gdshaderinc"

// Length of a run's drawn-in ends, metres. Slight, since a run also ends where the next begins.
const float TAPER_M = 0.3;

// Linear albedo on top of the hedge; the vertex colour is the share of it each height keeps.
uniform vec3 run_color = vec3(0.1);

void vertex() {
	vec3 origin = MODEL_MATRIX[3].xyz;
	float distance_m = distance(origin, MAIN_CAM_INV_VIEW_MATRIX[3].xyz);
	vec3 row = MODEL_MATRIX[0].xyz;
	vec2 side = MODEL_MATRIX[2].xz;
	float length_m = length(row.xz);
	vec3 at = VERTEX - origin;
	float along = dot(at.xz, row.xz) / (length_m * length_m);
	float across = dot(at.xz, side);
	float height = at.y - along * row.y;
	bool end = abs(along) > 0.495;
	if (!end && abs(along) > 0.25) {
		along = sign(along) * (0.5 - min(TAPER_M / length_m, 0.25));
	}
	vec3 form = hedge_form(origin.xz + row.xz * along);
	across *= form.x * (end ? 0.75 : 1.0);
	height *= form.y * (end ? 0.94 : 1.0);
	VERTEX = origin + row * along + vec3(side.x, 0.0, side.y) * across + vec3(0.0, height, 0.0);
	if (end) {
		NORMAL = normalize(NORMAL + row / length_m * sign(along) * 0.8);
	}
	cloud_sun = vegetation_cloud_sun(origin);
	open_sky = vec4(hedge_open_sky(NORMAL.y) * ground_shadow_ambient * scene_floor_ambient_light.rgb, 1.0);
	shadow_keep = vegetation_shadow_keep(distance_m);
	COLOR.rgb *= form.z * vegetation_canopy_shade(origin.xz, distance_m, CANOPY_BASE_TOP_M);
	VERTEX.y += terrain_stroke_change_at(origin.xz);
}

void fragment() {
	ALBEDO = foliage_colour(COLOR.rgb * run_color) * mix(1.0, WET_LEAVES, weather_rain.y);
	ROUGHNESS = 1.0;
	SPECULAR = 0.0;
	IRRADIANCE = open_sky;
	BACKLIGHT = vegetation_backlight(ALBEDO);
	if (terrain_brush_enabled) {
		apply_terrain_brush((INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz, ALBEDO, EMISSION);
	}
}
