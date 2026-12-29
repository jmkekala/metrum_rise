shader_type spatial;
render_mode cull_back, depth_draw_opaque, specular_disabled;

// Sidewalks and footpaths (`ROAD-56`). Roadside sidewalks keep the shared paving look
// (paving_surface.gdshaderinc's uniforms and sampling). Footpath stretches carry road-space
// UVs and COLOR.g = 1 (footpath_color in rust/sim/src/simulation/network/render/road/mod.rs). A
// paved walkway (surface kind 0) takes the sidewalk paving; the unpaved kinds draw as a Finnish
// light-traffic path instead. Over both the grass creeps raggedly in from the outer edge
// (`RENDER-106`, fr_walk_edge): every other UV of this layer is the metres in from it.

varying vec3 world_pos;
// Share of direct sunlight the clouds let through, from fragment() to light(), as the yards'
// paving receives it (paving_surface.gdshaderinc).
varying float cloud_sun;

#include "res://scripts/shaders/ground_paving.gdshaderinc"
#include "res://scripts/shaders/weather_clouds.gdshaderinc"
#include "res://scripts/shaders/road_surface_finnish.gdshaderinc"
#include "res://scripts/shaders/road_edge_grass.gdshaderinc"
#include "res://scripts/shaders/path_surface_finnish.gdshaderinc"
#include "res://scripts/shaders/street_sweep.gdshaderinc"
#include "res://scripts/shaders/cycle_path.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"

// After the includes: their function parameters may not shadow a uniform.
uniform sampler2D albedo_tex : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D normal_tex : hint_normal, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D roughness_tex : hint_roughness_r, filter_linear_mipmap_anisotropic, repeat_enable;
uniform vec4 tint : source_color = vec4(1.0);
uniform float uv_scale = 0.20;
uniform float macro_uv_scale = 0.035;
uniform float macro_influence = 0.15;
uniform float brightness = 1.0;
uniform vec3 albedo_floor = vec3(0.0);
uniform float floor_influence = 0.0;
uniform sampler2D detail_texture : filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D grain_texture : filter_linear_mipmap_anisotropic, repeat_enable;
uniform float wetness : hint_range(0.0, 1.0) = 0.0;

void vertex() {
	world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
}

#include "res://scripts/shaders/street_lamp_light.gdshaderinc"

void fragment() {
	cloud_sun = weather_cloud_sun(world_pos);
	// 8-bit channels of a footpath: R half-width in steps of 5 cm, G footpath marker, B surface kind
	// and, in bit 6, no grass beside it, A 128 + age.
	vec4 path = COLOR * 255.0;
	bool footpath = path.g > 127.5;
	// Blue from 128 marks a path split between walking and cycling (`split_color`), always paved: UV
	// is metres along and from the line between the halves, R the walking half's width in steps of
	// 5 cm.
	bool split = path.b > 127.5;
	// A zero half-width marks footpath junction and end pieces, which have no road space.
	bool road_space = footpath && !split && path.r > 0.5;
	vec2 road_m = road_space ? UV : world_pos.xz;
	float half_width_m = road_space ? max(round(path.r) * 0.05, 0.5) : 1.0e4;
	float age = clamp((path.a - 128.0) / 127.0, 0.0, 1.0);
	float cycling_m = split ? (round(path.b) - 128.0) * 0.1 : 0.0;
	float kind = split ? 0.0 : round(path.b);
	bool bare_edge = kind > 63.5;
	kind -= bare_edge ? 64.0 : 0.0;
	// A split walkway has an outer edge beside its cycling half too, a sidewalk its kerb there.
	float split_inset_m = round(path.r) * 0.05 + UV.y;
	split_inset_m = footpath ? min(split_inset_m, cycling_m - UV.y) : split_inset_m;
	// Metres in from the outer edge. Everywhere but on a footpath stretch and a split sidewalk the
	// vertices carry them in UV, to the two sides nearest the triangle (`outer_edge.rs`).
	float inset_m = road_space ? (bare_edge ? 1.0e3 : half_width_m - abs(UV.y))
		: (split ? (path.r > 0.5 ? split_inset_m : 1.0e3) : min(UV.x, UV.y));
	float across_px = fwidth(UV.y);
	vec2 ground_dx = dFdx(world_pos.xz);
	vec2 ground_dy = dFdy(world_pos.xz);

	// Both looks are evaluated in uniform control flow: the path functions take derivatives.
	vec3 path_albedo;
	float path_roughness;
	float height_m;
	vec2 micro_slope;
	float water;
	float grain;
	fp_surface(detail_texture, world_pos.xz, road_m, half_width_m, age, max(wetness, clamp(weather_rain.y, 0.0, 1.0)),
		length(fwidth(road_m)), kind, path_albedo, path_roughness, height_m, micro_slope, water, grain);
	vec3 relief = fr_relief_normal(road_m, height_m, micro_slope, water);
	vec3 dp1 = dFdx(VERTEX);
	vec3 dp2 = dFdy(VERTEX);
	vec2 duv1 = dFdx(road_m);
	vec2 duv2 = dFdy(road_m);
	vec3 dp2perp = cross(dp2, NORMAL);
	vec3 dp1perp = cross(NORMAL, dp1);
	vec3 t = dp2perp * duv1.x + dp1perp * duv2.x;
	vec3 b = dp2perp * duv1.y + dp1perp * duv2.y;
	float frame_scale = inversesqrt(max(max(dot(t, t), dot(b, b)), 1e-20));

	PavingSample paving = sample_paving(
		albedo_tex, normal_tex, roughness_tex, world_pos.xz,
		uv_scale, macro_uv_scale, macro_influence, brightness, albedo_floor, floor_influence
	);
	if (split) {
		cycle_path_paint(UV, cycling_m, across_px,
			fp_noise(world_pos.xz * 5.0),
			cycle_asphalt(grain_texture, world_pos.xz, ground_dx, ground_dy), paving);
	}
	sweep_paving(world_pos.xz, 0.30, paving.albedo, paving.roughness);
	vec3 paving_t = paving_tangent(NORMAL, VIEW_MATRIX);

	// A paved walkway (kind 0) is a sidewalk away from a road: it takes the sidewalk paving so
	// the two meet without a seam. Only the unpaved kinds draw the path look.
	bool path_look = footpath && kind > 0.5;
	TANGENT = path_look ? t * frame_scale : paving_t;
	BINORMAL = path_look ? b * frame_scale : normalize(cross(paving_t, NORMAL));
	vec3 normal_map = path_look ? relief * 0.5 + 0.5 : paving.normal_map;
	vec3 albedo = path_look ? path_albedo : paving.albedo * tint.rgb;
	float roughness = path_look ? path_roughness : paving.roughness;
	road_edge_turf = fr_walk_edge(world_pos, length(VERTEX), inset_m, footpath ? FR_PATH_THIN_M : FR_SIDEWALK_THIN_M,
		grain, length(fwidth(world_pos.xz)), albedo, normal_map, roughness);
	if (road_edge_turf.a > 0.0) {
		IRRADIANCE = fr_edge_irradiance(road_edge_turf.a);
		RADIANCE = vec4(vec3(0.0), road_edge_turf.a);
	}
	NORMAL_MAP = normal_map;
	ALBEDO = albedo;
	ROUGHNESS = roughness;
	METALLIC = 0.0;
	SPECULAR = PAVING_SPECULAR;
	EMISSION += ALBEDO * (1.0 - METALLIC) * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL,
		NORMAL_MAP, NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
}

void light() {
	vec3 diffuse = paving_diffuse(NORMAL, LIGHT, LIGHT_COLOR, ATTENUATION)
		* (LIGHT_IS_DIRECTIONAL ? cloud_sun : 1.0);
	if (LIGHT_IS_DIRECTIONAL && road_edge_turf.a > 0.0) {
		diffuse = fr_edge_sun_diffuse(diffuse, ALBEDO, NORMAL, LIGHT, LIGHT_COLOR, ATTENUATION, cloud_sun,
			INV_VIEW_MATRIX);
	}
	DIFFUSE_LIGHT += diffuse;
}
