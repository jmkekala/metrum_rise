// SPDX-License-Identifier: GPL-3.0-or-later

// The terrain surface shader (TERRAIN-04, -06, -07), shared by its two variants: terrain.gdshader
// (the base: PlaneMesh patches and base cells, no discard, so ungraded ground keeps early depth)
// and terrain_graded.gdshader (TERRAIN_GRADED: graded cells with height, normal, exact seam mask
// and material class). Both share the grass and paving includes, the baked world noise, the
// patch masks, the overlays, the shoreline sampling and the cloud shadow in light().
// Samplers: the graded variants hold 30 on the Compatibility renderer, global ones counted, and that
// is the limit: a driver of 32 texture units links no more, the engine taking the rest (16 units
// never link, `TERRAIN-16`). `graded_cells_shader_test` fails on one more. Forward+ has no such
// limit; a sampler for it alone is compiled out of Compatibility, as in terrain_peat.gdshaderinc.
#ifdef TERRAIN_GRADED
varying float ditch_depth;
#endif
#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
// What the shared includes do without there, a sampler each: the forest floor's far detail (its
// far colour stays), a lot's single stones and the street sweeper's trail on paving. The gust
// lattice and the world noise lose nothing: they are evaluated instead of read from their bakes.
#define UNDERSTORY_GROUND_FLAT
#define LOT_ASPHALT_NO_GRAIN
#define STREET_SWEEP_NO_MAP
#define WEATHER_GUST_LIVE
#endif
uniform sampler2D heightmap; // Heights in metres.
uniform bool terrain_brush_live_height = false;
// Debug view 3 shades terrain height in grey over a ramp of this many metres.
const float DEBUG_HEIGHT_RAMP_M = 20.0;
// Rust-baked per patch on the heightmap's texel grid (patch_masks.rs), one layer per patch slot:
// R is local relief encoded as sqrt(relief / TERRAIN_MASK_RELIEF_MAX_M); G is nonzero wherever a
// cliff face can be. A negative layer means no masks: flat ground, no cliff.
uniform sampler2DArray terrain_masks : hint_default_black, repeat_disable, filter_linear;
uniform float terrain_mask_layer = -1.0;
// Patch texture size over layer size; only world-edge patches are smaller than a layer.
uniform vec2 terrain_mask_uv_scale = vec2(1.0);
uniform sampler2D overlay_texture : repeat_disable, filter_linear;
uniform sampler2D coal_pit_texture : repeat_disable, filter_linear;
uniform sampler2D field_overlay_texture : repeat_disable, filter_linear;
uniform sampler2D watermap : repeat_disable, filter_linear;
uniform sampler2D land_cover_texture : hint_default_black, repeat_disable, filter_linear;
uniform vec4 land_cover_world_bounds = vec4(0.0);
#include "res://scripts/shaders/biome_class.gdshaderinc"
uniform sampler2D terrain_coal_albedo : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D terrain_grain_albedo : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D site_asphalt_albedo_tex : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D site_asphalt_normal_tex : hint_normal, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D site_asphalt_roughness_tex : hint_roughness_r, filter_linear_mipmap_anisotropic, repeat_enable;
#ifndef LOT_ASPHALT_NO_GRAIN
uniform sampler2D site_lot_grain_tex : filter_linear_mipmap_anisotropic, repeat_enable;
#endif
uniform sampler2D site_concrete_albedo_tex : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D site_concrete_normal_tex : hint_normal, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D site_concrete_roughness_tex : hint_roughness_r, filter_linear_mipmap_anisotropic, repeat_enable;
#ifdef TERRAIN_GRADED
#if CURRENT_RENDERER != RENDERER_COMPATIBILITY
// The road shader's aggregate (road_asphalt.gdshader's detail_texture), for yards on a gravel road.
// Compatibility has no sampler left for it: there such a yard is drawn as asphalt.
#define SITE_GRAVEL
uniform sampler2D site_gravel_detail_tex : filter_linear_mipmap_anisotropic, repeat_enable;
#endif
#endif
uniform float site_asphalt_uv_scale = 0.12;
uniform float site_asphalt_macro_uv_scale = 0.018;
uniform float site_asphalt_macro_influence = 0.25;
uniform float site_asphalt_brightness = 1.0;
uniform vec3 site_asphalt_albedo_floor = vec3(0.0);
uniform float site_asphalt_floor_influence = 0.0;
uniform float site_concrete_uv_scale = 0.18;
uniform float site_concrete_macro_uv_scale = 0.030;
uniform float site_concrete_macro_influence = 0.12;
uniform float site_concrete_brightness = 1.0;
uniform vec3 site_concrete_albedo_floor = vec3(0.0);
uniform float site_concrete_floor_influence = 0.0;
uniform int overlay_mode = 0;
uniform vec4 overlay_world_bounds = vec4(0.0, 0.0, 1.0, 1.0);
uniform vec2 world_size = vec2(256.0, 256.0);
uniform vec4 coal_pit_overlay_world_bounds = vec4(0.0, 0.0, 0.0, 0.0);
uniform vec4 field_overlay_world_bounds = vec4(0.0, 0.0, 0.0, 0.0);
global uniform int terrain_visual_debug_mode;
// Debug view 15 (`biome`, VEG-53): the world's biome map, one class id byte per terrain sample
// (R8, id / 255), and its world rectangle (min_x, min_z, size_x, size_z). terrain.gd uploads it
// only while the view is on. Compatibility reads the patch's own biome texture instead.
#if CURRENT_RENDERER != RENDERER_COMPATIBILITY
global uniform sampler2D terrain_biome_debug_map;
#endif
global uniform vec4 terrain_biome_debug_bounds;
uniform vec2 terrain_debug_patch_key = vec2(0.0);
uniform float terrain_debug_lod_step = 1.0;
global uniform int terrain_grass_visual_debug_mode;
global uniform vec3 scene_sun_direction;
global uniform vec4 scene_sun_color : source_color;
global uniform float scene_ambient_strength;
// Multiplier for the authored ambient floor. IRRADIANCE suppresses the environment's
// ambient term while keeping screen-space indirect light available to the ground.
global uniform vec4 scene_ambient_light : source_color;
// The ambient floor of growing ground, meadow and forest floor: the plants' ambient (day_cycle.gd
// floor_ambient_light), so the ground keeps the night of the trees and plants standing on it.
global uniform vec4 scene_floor_ambient_light : source_color;
// Where the sun's cascades split, as shares of their range: SHADOW_SPLIT_1 to 3 in scene_lighting.gd.
const vec3 SHADOW_SPLITS = vec3(0.10, 0.28, 0.58);
uniform float ground_shadow_ambient = 0.64;
uniform float ground_shadow_sun_strength = 0.36;
uniform float ground_shadow_min_visibility = 0.10;
// Forest-floor shading past the shadow cascades; the crown half of the same term lives in
// vegetation_wind.gdshaderinc.
// Where the sun's shadows begin to fade and end (x, y), and where the last trees do (z, w), metres
// (scene_lighting.gd publish_view_ranges): the graphics levels move them for the whole map at once.
global uniform vec4 ground_view_ranges;
uniform float canopy_floor_shade : hint_range(0.0, 2.0) = 1.0;
// Share of the sky light a floor under closed crowns still receives, through and off the
// crowns. See CANOPY_FLOOR_SKY_TRANSMISSION in scene_lighting.gd.
uniform float canopy_floor_sky_transmission : hint_range(0.0, 1.0) = 1.0;
// Matches RELIEF_ENCODE_MAX_M in patch_masks.rs.
const float TERRAIN_MASK_RELIEF_MAX_M = 32.0;
// Share of the sun the crowns of a closed stand still pass to its floor. See
// CANOPY_FLOOR_SUN_VISIBILITY in scene_lighting.gd.
uniform float canopy_floor_sun_visibility : hint_range(0.0, 1.0) = 0.0;
// Crown coverage of an 8 m texel below which the floor stays meadow, and at which it becomes
// full forest floor. A lone crown peaks near 0.45 and a closed stand near 1.
const float CANOPY_FLOOR_OPEN_COVER = 0.35;
const float CANOPY_FLOOR_CLOSED_COVER = 0.7;
// Height a stand's crown shadow is cast from: the middle of the foliage of a 20-25 m tree, from
// the authored forms' impostor bounds. The far floor shade samples the coverage this far up the
// sun's ray, so it falls where the cascades put it. Past CANOPY_SHADOW_MAX_OFFSET_M of offset a
// low sun would take it off the stand that casts it, so the offset stops there.
const float CANOPY_SHADOW_HEIGHT_M = 15.0;
const float CANOPY_SHADOW_MAX_OFFSET_M = 120.0;
// Past the distance the trees stop being drawn, the ground stands in for the crowns on it. Set
// from tree_species.gd; `ground_view_ranges` says where.
// Crown area seen from the side over crown area seen from above.
uniform float canopy_far_side_ratio = 1.0;
uniform vec3 canopy_far_albedo = vec3(0.12, 0.13, 0.05);
// Screen area of a far crown over its published cover: the drawn trees grow with distance
// (CROWN_GROWTH in tree_species.gd), so a stand hides more ground than its cover says.
uniform float canopy_far_crown_area = 1.0;
// Relative crown-to-crown albedo spread of the stand-in; see CANOPY_FAR_SPECKLE in
// tree_species.gd. Zero draws one flat albedo.
uniform float canopy_far_speckle = 0.0;
// World cell of the speckle, about one far crown across once CROWN_GROWTH has grown it.
const float CANOPY_FAR_SPECKLE_CELL_M = 8.0;
// Per-channel response of the speckle: a bright cell turns yellow like a sunlit birch and a dark
// one blue like a spruce in shade, while the stand's mean stays on canopy_far_albedo.
const vec3 CANOPY_FAR_SPECKLE_TILT = vec3(1.2, 1.0, 0.73);
uniform vec2 heightmap_texture_size = vec2(256.0, 256.0);
uniform vec2 inner_sample_offset_texels = vec2(1.0, 1.0);
uniform vec2 inner_sample_size_texels = vec2(2.0, 2.0);
uniform vec2 watermap_texture_size = vec2(2.0, 2.0);
uniform vec2 watermap_inner_sample_offset_texels = vec2(0.0, 0.0);
uniform vec2 watermap_inner_sample_size_texels = vec2(2.0, 2.0);
uniform vec2 patch_world_size_m = vec2(256.0, 256.0);
uniform float terrain_cell_m = 8.0;
uniform float terrain_coal_detail_scale = 0.22;
uniform float terrain_coal_pit_strength = 0.72;
uniform vec3 terrain_coal_lift_color : source_color = vec3(0.18, 0.16, 0.13);
uniform float terrain_coal_lift_strength = 0.45;
uniform float terrain_grain_detail_scale = 0.0833333333;
uniform float terrain_field_strength = 0.88;
uniform vec3 terrain_grain_tint : source_color = vec3(1.08, 1.01, 0.78);
uniform float terrain_grain_brightness = 1.10;
uniform float terrain_grain_mix_strength = 0.38;
uniform float terrain_grain_macro_strength = 0.12;
uniform float terrain_rock_slope_start = 0.15;
uniform float terrain_rock_slope_end = 0.34;
uniform float terrain_relief_start_m = 2.0;
uniform float terrain_relief_end_m = 16.0;
uniform float terrain_shore_blend_strength = 0.15;
uniform float terrain_shore_lookup_radius_texels = 0.55;
uniform float cliff_slope_start = 0.26;
uniform float cliff_slope_end = 0.44;
uniform float cliff_relief_start_m = 4.0;
uniform float cliff_relief_end_m = 14.0;
uniform float cliff_sample_radius_texels = 2.25;
uniform float cliff_lateral_smoothing_texels = 1.2;
uniform float cliff_face_strength = 0.34;
uniform float cliff_edge_strength = 0.46;
uniform float cliff_contour_fade = 0.78;
uniform vec3 cliff_face_color : source_color = vec3(0.35, 0.35, 0.32);
uniform vec3 cliff_top_edge_color : source_color = vec3(0.27, 0.28, 0.22);
uniform vec3 cliff_toe_edge_color : source_color = vec3(0.19, 0.20, 0.18);
uniform float contour_minor_interval_m = 2.5;
uniform float contour_major_interval_m = 10.0;
uniform float contour_minor_thickness = 0.95;
uniform float contour_major_thickness = 1.25;
uniform vec3 contour_minor_color : source_color = vec3(0.13, 0.19, 0.16);
uniform vec3 contour_major_color : source_color = vec3(0.10, 0.16, 0.14);
uniform float contour_minor_strength = 0.14;
uniform float contour_major_strength = 0.34;
uniform float contour_relief_minor_boost_strength = 0.10;
// Contour lines belong to the map views. Clear this to draw them in the plain world view.
uniform bool contour_map_view_only = true;
uniform float contour_zero_elevation_fade_m = 0.75;
uniform float contour_flat_relief_start_m = 0.10;
uniform float contour_flat_relief_end_m = 1.25;

#include "res://scripts/shaders/terrain_cells.gdshaderinc"
#include "res://scripts/shaders/foliage_colour.gdshaderinc"
#include "res://scripts/shaders/terrain_stroke_change.gdshaderinc"
#include "res://scripts/shaders/vegetation_brush.gdshaderinc"

varying float var_height;
varying vec2 var_centered_uv;
varying vec2 var_water_uv;
varying vec3 var_world_pos;
varying float var_view_distance_m;
#ifdef TERRAIN_BACKDROP
// The backdrop (`TERRAIN-41` D2, terrain_backdrop.gdshader): 1 where the vertex's lattice point is
// under water (its water surface above its ground), interpolated across the cell; and the water
// surface where it is (0 where dry), interpolated alike, so their ratio is the level of the wet
// points about a fragment (`TERRAIN-60`).
varying float var_backdrop_wet;
varying float var_backdrop_level;
// The skirt's drop below a cell's edge, metres: it hides the seam against a finer neighbour.
const float BACKDROP_SKIRT_M = 48.0;
// The backdrop's flat water (`TERRAIN-41` D3): no reflection, waves or second pass, but the real
// water's own inputs, so the two cannot drift apart: its deep colour and its Fresnel power and
// strength (terrain_backdrop.gd sets them from water.gd's DEEP_WATER_COLOR, WATER_FRESNEL_POWER and
// WATER_FRESNEL_STRENGTH, the constants the water's materials take).
uniform vec4 backdrop_water_color : source_color = vec4(0.018, 0.066, 0.092, 0.97);
uniform vec2 backdrop_water_fresnel = vec2(5.0, 1.0);
// water.gdshader's WATER_MAX_ALPHA: deep water's opacity once its absorption saturates.
const float BACKDROP_WATER_MAX_ALPHA = 0.98;
// 1 where the fragment is backdrop water: light() lights it as the water is lit.
varying float backdrop_water;
#endif
// Share of direct sunlight the clouds let through, from fragment() to light().
varying float var_cloud_sun;

// Position-only noise comes from the per-world bake (see terrain_world_noise.gd).
#if CURRENT_RENDERER != RENDERER_COMPATIBILITY
#define GRASS_BAKED_WORLD_NOISE
#endif
#include "res://scripts/shaders/ground_grass.gdshaderinc"
#include "res://scripts/shaders/weather_clouds.gdshaderinc"
#ifdef TERRAIN_BACKDROP
#include "res://scripts/shaders/weather_cloud_soft.gdshaderinc"
#include "res://scripts/shaders/sky_atmosphere.gdshaderinc"
global uniform vec4 scene_sky_color : source_color;
global uniform sampler2D scene_sky_view : filter_linear, repeat_disable;
global uniform vec4 scene_sky_state;
global uniform vec4 scene_sky_gain;
global uniform vec3 scene_sky_twilight;
global uniform vec2 scene_water_sky_grey;
// water.gd's SKY_REFLECTION_COLOR, as the water's materials take it.
uniform vec4 backdrop_sky_reflection : source_color = vec4(0.38, 0.56, 0.72, 1.0);
#endif
#include "res://scripts/shaders/weather_wind.gdshaderinc"
#include "res://scripts/shaders/water_waves.gdshaderinc"
#include "res://scripts/shaders/grass_wind.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"
#include "res://scripts/shaders/water_reflection.gdshaderinc"
#include "res://scripts/shaders/terrain_relief_light.gdshaderinc"
#ifdef WATER_REFLECTION_PROXY
const bool WATER_REFLECTION_UNDERSIDE = true;
#else
const bool WATER_REFLECTION_UNDERSIDE = false;
#endif

vec2 watermap_centered_uv(vec2 patch_uv) {
	vec2 safe_inner_size = max(watermap_inner_sample_size_texels, vec2(1.0));
	return (watermap_inner_sample_offset_texels + patch_uv * (safe_inner_size - 1.0) + 0.5)
		/ max(watermap_texture_size, vec2(1.0));
}

#include "res://scripts/shaders/terrain_grain.gdshaderinc"
#include "res://scripts/shaders/water_contour.gdshaderinc"
#include "res://scripts/shaders/terrain_peat.gdshaderinc"
#include "res://scripts/shaders/terrain_felled.gdshaderinc"

float sample_world_height(vec2 uv) {
	vec2 clamped_uv = clamp(uv, vec2(0.0), vec2(1.0));
	return texture(heightmap, clamped_uv).r;
}

vec2 sample_height_gradient(vec2 uv) {
	vec2 texel = 1.0 / max(heightmap_texture_size, vec2(1.0));
	float h_left = sample_world_height(uv - vec2(texel.x, 0.0));
	float h_right = sample_world_height(uv + vec2(texel.x, 0.0));
	float h_up = sample_world_height(uv - vec2(0.0, texel.y));
	float h_down = sample_world_height(uv + vec2(0.0, texel.y));
	float safe_cell = max(terrain_cell_m, 0.001);
	return vec2(
		(h_right - h_left) / (2.0 * safe_cell),
		(h_down - h_up) / (2.0 * safe_cell)
	);
}

vec3 sample_world_normal(vec2 uv) {
	vec2 gradient = sample_height_gradient(uv);
	return normalize(vec3(-gradient.x, 1.0, -gradient.y));
}

vec3 terrain_grass_debug_color(vec3 base_color, vec3 world_pos, float grass_mask) {
	vec2 micro_uv = world_pos.xz * terrain_grass_detail_scale;
	vec2 micro_cross_uv = mat2(vec2(0.80, 0.60), vec2(-0.60, 0.80))
		* world_pos.xz
		* (terrain_grass_detail_scale * 0.71)
		+ vec2(31.7, 11.3);
	vec3 raw_albedo = texture(terrain_grass_albedo, micro_uv).rgb;
	vec3 macro_grass = sample_grass_albedo_stochastic(world_pos.xz * terrain_grass_macro_scale, 11.0);
	vec3 mid_grass = sample_grass_albedo_stochastic(world_pos.xz * terrain_grass_mid_scale, 29.0);
	vec3 micro_grass = sample_grass_albedo_cross(world_pos.xz, terrain_grass_detail_scale);
	float footprint = grass_texture_footprint(micro_uv, micro_cross_uv);
	float fade_end = max(terrain_grass_detail_fade_end, terrain_grass_detail_fade_start + 0.001);
	float micro_visibility = grass_micro_visibility_from_footprint(footprint);
	float height_detail = sample_grass_height_cross(world_pos.xz, terrain_grass_detail_scale);
	if (terrain_grass_visual_debug_mode == 1) {
		return raw_albedo;
	}
	if (terrain_grass_visual_debug_mode == 2) {
		return macro_grass;
	}
	if (terrain_grass_visual_debug_mode == 3) {
		return mid_grass;
	}
	if (terrain_grass_visual_debug_mode == 4) {
		return micro_grass;
	}
	if (terrain_grass_visual_debug_mode == 5) {
		return vec3(1.0, 1.0, micro_visibility) * grass_mask;
	}
	if (terrain_grass_visual_debug_mode == 6) {
		vec3 meadow = grass_meadow_variation(world_pos.xz, meadow_mid(world_pos.xz));
		vec3 debug_color = base_color;
		float master_strength = grass_mask * clamp(terrain_grass_albedo_strength, 0.0, 1.0);
		debug_color = mix(
			debug_color,
			grass_material_layer(debug_color, macro_grass, meadow, 0.90, 0.50),
			master_strength * clamp(terrain_grass_macro_strength, 0.0, 1.0)
		);
		debug_color = mix(
			debug_color,
			grass_material_layer(debug_color, mid_grass, meadow, 1.10, 0.58),
			master_strength * clamp(terrain_grass_mid_strength, 0.0, 1.0)
		);
		debug_color = mix(
			debug_color,
			grass_material_layer(debug_color, micro_grass, meadow, 1.35, 0.42),
			master_strength * clamp(terrain_grass_micro_strength, 0.0, 1.0) * micro_visibility
		);
		float detail_debug_mask = grass_mask * micro_visibility;
		return debug_color * mix(
			1.0,
			grass_detail_brightness(micro_grass, mid_grass, height_detail, world_pos.xz),
			detail_debug_mask
		);
	}
	if (terrain_grass_visual_debug_mode == 7) {
		return vec3(height_detail);
	}
	if (terrain_grass_visual_debug_mode == 8) {
		return vec3(grass_mask);
	}
	if (terrain_grass_visual_debug_mode == 9 || terrain_grass_visual_debug_mode == 10) {
		float master_strength = grass_mask * clamp(terrain_grass_albedo_strength, 0.0, 1.0);
		vec3 meadow = grass_meadow_variation(world_pos.xz, meadow_mid(world_pos.xz));
		vec3 macro_color = mix(
			base_color,
			grass_material_layer(base_color, macro_grass, meadow, 0.90, 0.50),
			master_strength * clamp(terrain_grass_macro_strength, 0.0, 1.0)
		);
		vec3 mid_color = mix(
			macro_color,
			grass_material_layer(macro_color, mid_grass, meadow, 1.10, 0.58),
			master_strength * clamp(terrain_grass_mid_strength, 0.0, 1.0)
		);
		vec3 micro_color = mix(
			mid_color,
			grass_material_layer(mid_color, micro_grass, meadow, 1.35, 0.42),
			master_strength
				* clamp(terrain_grass_micro_strength, 0.0, 1.0)
				* micro_visibility
		);
		float detail_strength = grass_mask * micro_visibility;
		vec3 final_color = micro_color * (
			1.0
			+ (grass_detail_brightness(micro_grass, mid_grass, height_detail, world_pos.xz) - 1.0)
				* detail_strength
		);
		if (terrain_grass_visual_debug_mode == 10) {
			return vec3(
				clamp(footprint / fade_end, 0.0, 1.0),
				micro_visibility,
				grass_mask
			);
		}
		float lane = floor(fract(world_pos.x * 0.018) * 5.0);
		float luma = color_luminance(base_color);
		vec3 tint = vec3(1.00, 0.28, 0.24);
		if (lane < 0.5) {
			luma = color_luminance(base_color);
			tint = vec3(1.00, 0.28, 0.24);
		} else if (lane < 1.5) {
			luma = color_luminance(macro_color);
			tint = vec3(1.00, 0.78, 0.18);
		} else if (lane < 2.5) {
			luma = color_luminance(mid_color);
			tint = vec3(0.26, 0.95, 0.30);
		} else if (lane < 3.5) {
			luma = color_luminance(micro_color);
			tint = vec3(0.24, 0.62, 1.00);
		} else {
			luma = color_luminance(final_color);
			tint = vec3(1.00);
		}
		return clamp(vec3(luma * 1.45) * tint, vec3(0.0), vec3(1.0));
	}
	return base_color;
}

float shoreline_mask(vec2 uv) {
	vec2 texel = terrain_shore_lookup_radius_texels / max(watermap_texture_size, vec2(1.0));
	float center = texture(watermap, uv).r;
	float ring = 0.0;
	ring += texture(watermap, uv + vec2(texel.x, 0.0)).r;
	ring += texture(watermap, uv - vec2(texel.x, 0.0)).r;
	ring += texture(watermap, uv + vec2(0.0, texel.y)).r;
	ring += texture(watermap, uv - vec2(0.0, texel.y)).r;
	ring += texture(watermap, uv + texel).r;
	ring += texture(watermap, uv - texel).r;
	ring += texture(watermap, uv + vec2(texel.x, -texel.y)).r;
	ring += texture(watermap, uv + vec2(-texel.x, texel.y)).r;
	float nearby = max(center, ring / 8.0);
	return smoothstep(0.02, 0.22, nearby);
}

float terrain_debug_patch_border(vec2 patch_uv) {
	vec2 edge_distance = min(patch_uv, vec2(1.0) - patch_uv);
	float nearest_edge = min(edge_distance.x, edge_distance.y);
	return 1.0 - smoothstep(0.006, 0.018, nearest_edge);
}

vec3 terrain_debug_patch_color(vec2 key) {
	return vec3(
		0.25 + hash12(key + vec2(13.1, 7.7)) * 0.70,
		0.25 + hash12(key + vec2(41.9, 23.3)) * 0.70,
		0.25 + hash12(key + vec2(5.2, 97.4)) * 0.70
	);
}

vec3 terrain_debug_lod_color(float lod_step) {
	if (lod_step <= 1.5) {
		return vec3(0.10, 0.85, 0.22);
	}
	if (lod_step <= 2.5) {
		return vec3(0.05, 0.70, 1.00);
	}
	if (lod_step <= 4.5) {
		return vec3(1.00, 0.78, 0.08);
	}
	return vec3(1.00, 0.12, 0.08);
}

#include "res://scripts/shaders/understory_share.gdshaderinc"
// The forest floor's far colour (linear albedo) per set in SET_NAMES order: the DUFF far colours
// in understory_floor.gd.
const vec3 UNDERSTORY_FAR_COLORS[7] = vec3[7](vec3(0.05, 0.07, 0.025), vec3(0.165, 0.165, 0.122),
	vec3(0.125, 0.134, 0.122), vec3(0.10, 0.15, 0.028), vec3(0.122, 0.168, 0.044),
	vec3(0.044, 0.073, 0.016), vec3(0.108, 0.140, 0.036));
#include "res://scripts/shaders/understory_ground.gdshaderinc"
vec3 floor_material(int layer, vec2 xz, vec2 dx, vec2 dy) {
	return foliage_colour(UNDERSTORY_FAR_COLORS[layer])
		* understory_ground_layer_detail(layer, xz, dx, dy);
}
// The far floor's light against the near floor's plants, per term (RENDER-88). Its colour is lifted
// so the sun and moon it takes match theirs; its ambient is scaled back by the share the plants
// keep under screen-space ambient occlusion, which darkens the engine ambient they take and never
// the terrain's own emitted floor. One lift on both matched noon only: measured on closed mesic
// stands from 120 m and 1200 m, it drew the far floor 2.2-2.9x the near one at dusk and dawn.
const float UNDERSTORY_FAR_LIFT = 2.07;
// The lakeshore set in understory_floor.gd SET_NAMES order.
const int UNDERSTORY_LAKESHORE_SET = 6;
const float UNDERSTORY_FAR_AMBIENT = 0.348;
// A shore's bed under shallow water: dark brownish-olive humus silt, low in saturation (a
// redder brown read as a rust ring round the lake), linear albedo, reached at LAKE_BED_DEPTH_M.
const vec3 LAKE_BED_COLOR = vec3(0.040, 0.041, 0.029);
const float GRANITE_DRY_ROUGHNESS = 0.69;
const float LAKE_BED_DEPTH_M = 0.25;
// Below this the water lets through no more of its bed than its greatest opacity does.
const float DEEP_BED_M = 2.0;
#include "res://scripts/shaders/beach_edge.gdshaderinc"
#include "res://scripts/shaders/beach_sand.gdshaderinc"

// One colour per biome class id, in id order (rust/sim/src/simulation/biome.rs).
const vec3 BIOME_DEBUG_COLORS[15] = vec3[15](
	vec3(0.18, 0.48, 0.18), // mesic forest
	vec3(0.48, 0.80, 0.22), // herb-rich forest
	vec3(0.66, 0.46, 0.22), // dry heath forest
	vec3(0.56, 0.56, 0.60), // rocky forest
	vec3(0.08, 0.34, 0.34), // spruce mire
	vec3(0.48, 0.34, 0.62), // pine mire
	vec3(0.88, 0.55, 0.80), // open mire
	vec3(0.40, 0.88, 0.92), // lakeshore
	vec3(1.00, 0.86, 0.25), // meadow
	vec3(0.98, 0.46, 0.12), // esker
	vec3(0.88, 0.16, 0.16), // clearcut
	vec3(0.08, 0.22, 0.70), // water
	vec3(0.37, 0.74, 0.46), // lawn
	vec3(0.10, 0.63, 0.45), // kept lawn
	vec3(0.91, 0.82, 0.69)  // beach
);

// The biome class colour of the sample nearest a world point, shaded by the surface normal so
// relief stays readable under the flat classes.
vec3 terrain_biome_debug_color(vec2 world_xz, vec3 normal) {
#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
	ivec2 size = textureSize(biome_texture, 0);
	if (size.x < 2 || biome_world_bounds.z <= 0.0) {
		return vec3(1.0, 0.0, 1.0);
	}
	vec2 uv = (world_xz - biome_world_bounds.xy) / biome_world_bounds.zw;
	ivec2 texel = clamp(ivec2(floor(uv * vec2(size))), ivec2(0), size - 1);
	int id = int(round(texelFetch(biome_texture, texel, 0).a * 255.0));
#else
	ivec2 size = textureSize(terrain_biome_debug_map, 0);
	if (size.x < 2 || terrain_biome_debug_bounds.z <= 0.0) {
		return vec3(1.0, 0.0, 1.0);
	}
	vec2 uv = (world_xz - terrain_biome_debug_bounds.xy) / terrain_biome_debug_bounds.zw;
	ivec2 texel = clamp(ivec2(floor(uv * vec2(size))), ivec2(0), size - 1);
	int id = int(round(texelFetch(terrain_biome_debug_map, texel, 0).r * 255.0));
#endif
	vec3 color = id >= 0 && id < 15 ? BIOME_DEBUG_COLORS[id] : vec3(1.0, 0.0, 1.0);
	float shade = clamp(dot(normalize(normal), normalize(vec3(-0.5, 0.8, -0.3))), 0.0, 1.0);
	return color * mix(0.55, 1.05, shade);
}

vec3 terrain_visual_debug_color(
	vec2 patch_uv,
	float height_sample,
	float world_elevation,
	float local_relief,
	float slope,
	float shore_mask,
	float grass_detail_mask,
	vec3 normal,
	vec4 graded_debug
) {
	vec3 debug_color = vec3(0.0);
	float water_depth_m = texture(watermap, var_water_uv).r;
	if (terrain_visual_debug_mode >= 11 && terrain_visual_debug_mode <= 14) {
		// Graded views (TERRAIN-07-D): delta raised orange and lowered blue over grey; sdf
		// (inside red, outside green fading over the band); the cell's code; its slot.
		float delta = graded_debug.x;
		if (terrain_visual_debug_mode == 11) {
			debug_color = vec3(0.35);
			if (abs(delta) > 0.005) {
				float strength = clamp(abs(delta) / 4.0, 0.25, 1.0);
				debug_color = mix(debug_color, delta > 0.0 ? vec3(0.95, 0.45, 0.10) : vec3(0.15, 0.40, 0.95), strength);
			}
		} else if (terrain_visual_debug_mode == 12) {
			float sdf = graded_debug.y;
			debug_color = sdf > 1e29 ? vec3(0.2) : (sdf < 0.0 ? vec3(0.9, 0.1, 0.1)
				: mix(vec3(0.1, 0.9, 0.2), vec3(0.2), clamp(sdf / 4.0, 0.0, 1.0)));
		} else if (terrain_visual_debug_mode == 13) {
			float code = graded_debug.z;
			debug_color = code < 0.0 ? vec3(0.25) : terrain_debug_lod_color(code < 3.0 ? 1.0 : pow(2.0, code - 2.0));
			debug_color *= graded_debug.w < 0.0 ? 0.5 : 1.0;
		} else {
			debug_color = graded_debug.w < 0.0 ? vec3(0.2)
				: terrain_debug_patch_color(vec2(graded_debug.w, 17.0));
		}
	} else if (terrain_visual_debug_mode == 15) {
		// No patch border: the map is checked against the real one, not the patch grid.
		return terrain_biome_debug_color(var_world_pos.xz, normal);
	} else if (terrain_visual_debug_mode == 1) {
		debug_color = terrain_debug_patch_color(terrain_debug_patch_key);
	} else if (terrain_visual_debug_mode == 2) {
		debug_color = terrain_debug_lod_color(terrain_debug_lod_step);
	} else if (terrain_visual_debug_mode == 3) {
		float elevation_band = fract(world_elevation / 25.0);
		debug_color = mix(vec3(height_sample / DEBUG_HEIGHT_RAMP_M), vec3(elevation_band), 0.20);
	} else if (terrain_visual_debug_mode == 4) {
		debug_color = vec3(smoothstep(0.0, 20.0, local_relief));
	} else if (terrain_visual_debug_mode == 5) {
		debug_color = vec3(shore_mask, water_depth_m > 0.001 ? 0.45 : 0.0, 1.0 - shore_mask);
	} else if (
		terrain_visual_debug_mode == 6
		|| terrain_visual_debug_mode == 7
		|| terrain_visual_debug_mode == 8
		|| terrain_visual_debug_mode == 9
	) {
		float depth_visibility = smoothstep(0.0, 6.0, water_depth_m);
		debug_color = mix(vec3(0.03, 0.07, 0.08), vec3(0.02, 0.55, 1.00), depth_visibility);
		debug_color = mix(debug_color, vec3(0.05, 0.40, 0.18), grass_detail_mask * 0.25);
	} else if (terrain_visual_debug_mode == 10) {
		vec3 sun_dir = normalize(scene_sun_direction);
		float sun_facing = clamp(dot(normalize(normal), sun_dir), 0.0, 1.0);
		float camera_distance_m = var_view_distance_m;
		float split0 = ground_view_ranges.y * SHADOW_SPLITS.x;
		float split1 = ground_view_ranges.y * SHADOW_SPLITS.y;
		float split2 = ground_view_ranges.y * SHADOW_SPLITS.z;
		float cascade_index = 3.0;
		if (camera_distance_m < split0) {
			cascade_index = 0.0;
		} else if (camera_distance_m < split1) {
			cascade_index = 1.0;
		} else if (camera_distance_m < split2) {
			cascade_index = 2.0;
		}
		vec3 cascade_color = vec3(0.20, 0.82, 0.28);
		if (cascade_index < 0.5) {
			cascade_color = vec3(0.20, 0.82, 0.28);
		} else if (cascade_index < 1.5) {
			cascade_color = vec3(0.12, 0.58, 1.00);
		} else if (cascade_index < 2.5) {
			cascade_color = vec3(1.00, 0.78, 0.16);
		} else {
			cascade_color = vec3(1.00, 0.20, 0.14);
		}
		vec3 facing_color = mix(vec3(0.04, 0.05, 0.08), scene_sun_color.rgb, sun_facing);
		debug_color = mix(facing_color, cascade_color, 0.38);
		debug_color *= mix(0.68, 1.12, clamp(scene_ambient_strength, 0.0, 1.0));
	} else {
		debug_color = vec3(slope);
	}
	float border = terrain_debug_patch_border(patch_uv);
	return mix(debug_color, vec3(1.0), border);
}

float contour_mask(float world_elevation, float interval_m, float thickness) {
	float safe_interval = max(interval_m, 0.001);
	float scaled = world_elevation / safe_interval;
	float dist_to_line = abs(fract(scaled + 0.5) - 0.5);
	float aa_width = max(fwidth(scaled) * thickness, 0.0001);
	return 1.0 - smoothstep(0.0, aa_width, dist_to_line);
}

float slope_metric(vec2 uv) {
	return 1.0 - clamp(sample_world_normal(uv).y, 0.0, 1.0);
}

float cliff_candidate(vec2 uv, vec2 along_uv) {
	float slope_mask = smoothstep(cliff_slope_start, cliff_slope_end, slope_metric(uv));
	float relief_m = abs(sample_world_height(uv + along_uv) - sample_world_height(uv - along_uv));
	float relief_mask = smoothstep(cliff_relief_start_m, cliff_relief_end_m, relief_m);
	return slope_mask * relief_mask;
}

// The cliff face and its top and toe edges. Kept per pixel because the edge bands are narrower than
// a heightmap texel; the fragment calls it only where the baked cliff reach is set. These
// thresholds and radii are mirrored in patch_masks.rs, which bakes that reach.
vec3 cliff_masks(vec2 uv) {
	vec2 gradient = sample_height_gradient(uv);
	float gradient_length = length(gradient);
	if (gradient_length <= 0.0001) {
		return vec3(0.0);
	}

	vec2 texel = 1.0 / max(heightmap_texture_size, vec2(1.0));
	vec2 upslope_dir = gradient / gradient_length;
	vec2 along_uv = upslope_dir * texel * cliff_sample_radius_texels;
	vec2 lateral_dir = vec2(-upslope_dir.y, upslope_dir.x);
	vec2 lateral_uv = lateral_dir * texel * cliff_lateral_smoothing_texels;
	float center = cliff_candidate(uv, along_uv);
	float left = cliff_candidate(uv + lateral_uv, along_uv);
	float right = cliff_candidate(uv - lateral_uv, along_uv);
	float face = center * 0.5 + left * 0.25 + right * 0.25;
	face = smoothstep(0.10, 0.82, face);
	// Both edges are clamp(face - neighbours) >= 0, so they vanish with the face. Most ground is
	// not cliff, and this skips the six neighbour candidates (36 height taps) there; exact.
	if (face <= 0.0) {
		return vec3(0.0);
	}
	float uphill = cliff_candidate(uv + along_uv, along_uv);
	float uphill_left = cliff_candidate(uv + along_uv + lateral_uv, along_uv);
	float uphill_right = cliff_candidate(uv + along_uv - lateral_uv, along_uv);
	float downhill = cliff_candidate(uv - along_uv, along_uv);
	float downhill_left = cliff_candidate(uv - along_uv + lateral_uv, along_uv);
	float downhill_right = cliff_candidate(uv - along_uv - lateral_uv, along_uv);
	float uphill_avg = (uphill + uphill_left + uphill_right) / 3.0;
	float downhill_avg = (downhill + downhill_left + downhill_right) / 3.0;
	float top_edge = clamp(face - uphill_avg, 0.0, 1.0);
	float toe_edge = clamp(face - downhill_avg, 0.0, 1.0);
	return vec3(face, top_edge, toe_edge);
}

#include "res://scripts/shaders/ground_paving.gdshaderinc"
#ifdef TERRAIN_GRADED
#include "res://scripts/shaders/road_surface_finnish.gdshaderinc"
#include "res://scripts/shaders/lot_asphalt.gdshaderinc"
#include "res://scripts/shaders/street_sweep.gdshaderinc"
#include "res://scripts/shaders/yard_edge.gdshaderinc"
#endif

void vertex() {
#ifdef TERRAIN_BACKDROP
	// A backdrop cell's vertex. The cell is one patch on the backdrop's lattice, instanced by block:
	// VERTEX.xz is the vertex's lattice index in the patch (0..n), VERTEX.y 0 on the surface and -1
	// on the skirt; INSTANCE_CUSTOM holds the patch's column and row in its block and its size in
	// metres; the instance transform moves it to the patch's corner. The block's textures are bound
	// as heightmap (ground, R32F), watermap (water surface, R32F) and land_cover_texture, one texel a
	// lattice point shared with the neighbour block; terrain_cell_m is the lattice spacing (32 m) and
	// patch_world_size_m the patch's full size. Heights are fetched exactly: the lattice samples a
	// detail step 8 patch draws at the same vertices.
	float lattice_m = max(terrain_cell_m, 0.001);
	int per_patch = int(round(patch_world_size_m.x / lattice_m));
	ivec2 k = ivec2(round(VERTEX.xz));
	ivec2 last = textureSize(heightmap, 0) - ivec2(1);
	ivec2 at = clamp(ivec2(round(INSTANCE_CUSTOM.xy)) * per_patch + k, ivec2(0), last);
	float ground = texelFetch(heightmap, at, 0).r;
	float surface = texelFetch(watermap, at, 0).r;
	// Central differences inside the block, one-sided on its edge.
	ivec2 low = max(at - ivec2(1), ivec2(0));
	ivec2 high = min(at + ivec2(1), last);
	float dx = texelFetch(heightmap, ivec2(high.x, at.y), 0).r
		- texelFetch(heightmap, ivec2(low.x, at.y), 0).r;
	float dz = texelFetch(heightmap, ivec2(at.x, high.y), 0).r
		- texelFetch(heightmap, ivec2(at.x, low.y), 0).r;
	vec2 gradient = vec2(dx / (float(max(high.x - low.x, 1)) * lattice_m),
		dz / (float(max(high.y - low.y, 1)) * lattice_m));
	NORMAL = normalize(vec3(-gradient.x, 1.0, -gradient.y));
	bool wet = surface > ground;
	var_backdrop_wet = wet ? 1.0 : 0.0;
	var_backdrop_level = wet ? surface : 0.0;
	// A patch shorter than its full size (the map's last) ends at its own edge: the lattice
	// points past it hold the edge sample.
	vec2 local_m = min(vec2(k) * lattice_m, INSTANCE_CUSTOM.zw);
	float skirt = VERTEX.y < -0.5 ? BACKDROP_SKIRT_M : 0.0;
	VERTEX = vec3(local_m.x, (wet ? surface : ground) - skirt, local_m.y);
	var_height = ground;
	var_centered_uv = (vec2(at) + 0.5) / vec2(last + ivec2(1));
	var_water_uv = var_centered_uv;
	UV = vec2(k) / float(max(per_patch, 1));
	var_cell = ivec2(-1, -1);
	var_cell_delta = 0.0;
	var_cell_local_m = vec2(0.0);
	var_cell_normal = NORMAL;
	var_world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	var_view_distance_m = length((MODELVIEW_MATRIX * vec4(VERTEX, 1.0)).xyz);
#else
#ifdef TERRAIN_GRADED
	bool cells = true;
#else
	// A float: the Compatibility renderer drew no base cell with an int instance uniform.
	bool cells = cell_mode > 1.5;
	if (cell_mode > 0.5 && !cells) {
		// This patch's cells draw it: the PlaneMesh collapses to one point and draws nothing.
		VERTEX = vec3(0.0);
	}
#endif
	int cell_hm = int(round(terrain_cell_m * 2.0));
	CellFrame cell;
	ivec2 cell_p = ivec2(0);
#ifdef TERRAIN_GRADED
	// The vertex's own texel: its delta and its material word with any pad mark.
	vec4 cell_texel_here = vec4(0.0);
	ditch_depth = 0.0;
#endif
	var_cell = ivec2(-1, -1);
	var_cell_delta = 0.0;
#ifdef TERRAIN_GRADED_BEHIND
	var_cell_backstop = 0;
#endif
	if (cells) {
		cell = cell_frame(INSTANCE_CUSTOM, cell_hm);
		// VERTEX.xz holds the mesh vertex's lattice index; the instance transform is identity.
		ivec2 k = ivec2(round(VERTEX.xz));
		cell_p = cell_vertex_position_hm(cell, k, cell_codes(INSTANCE_CUSTOM), cell_hm);
		ivec2 patch_centre_hm = (cell_patch_rect_hm.xy + cell_patch_rect_hm.zw) / 2;
		vec2 drawn_m = vec2(cell_p) * 0.5;
#ifdef TERRAIN_GRADED
		// A point moved onto a walled pad side (`TERRAIN-83`) is drawn there, and the fragment's
		// lookups (paving, lawn, the road mask) take that true position. An unmoved vertex keeps
		// its exact half-metre sum below.
		cell_texel_here = cell_vertex_texel(cell, cell_p);
		drawn_m = cell_drawn_m(cell, cell_p, cell_texel_here.a);
#endif
		VERTEX = vec3(vec2(cell.origin_hm - patch_centre_hm) * 0.5 + drawn_m, 0.0).xzy;
		var_cell_local_m = drawn_m;
		var_cell = ivec2(cell.slot, cell.code);
#ifdef TERRAIN_GRADED_BEHIND
		var_cell_backstop = (cell_codes(INSTANCE_CUSTOM) >> 15) & 1;
#endif
	}
	vec2 safe_inner_size = max(inner_sample_size_texels, vec2(1.0));
	vec2 patch_uv = clamp(
		vec2(
			VERTEX.x / max(patch_world_size_m.x, 0.001) + 0.5,
			VERTEX.z / max(patch_world_size_m.y, 0.001) + 0.5
		),
		vec2(0.0),
		vec2(1.0)
	);
	vec2 centered_uv = (inner_sample_offset_texels + patch_uv * (safe_inner_size - 1.0) + 0.5)
		/ max(heightmap_texture_size, vec2(1.0));
	var_centered_uv = centered_uv;
	if (cells) {
		// Cell meshes carry lattice indices, not UVs; the debug views' patch border reads UV.
		UV = patch_uv;
	}
	var_water_uv = watermap_centered_uv(patch_uv);
	var_height = texture(heightmap, centered_uv).r;
	vec2 cell_delta_gradient_m = vec2(0.0);
	if (cells) {
		float base_m = terrain_brush_live_height
			? var_height : cell_base_height_m(cell.origin_hm + cell_p, cell_hm);
#ifdef TERRAIN_GRADED
		var_cell_delta = cell_texel_here.r;
		ditch_depth = fract(cell_texel_here.a);
		// The point between a ditch and its road is no deeper than the bank; a trace of depth there
		// lets the road's spilled stones reach the road's edge.
		if (ditch_depth == 0.0 && cell_beside_ditch(cell, cell_p)) {
			ditch_depth = 0.01;
		}
		vec2 away = vec2(cell_p) * 0.5 - var_cell_local_m;
		cell_delta_gradient_m = (cell_texel_here.a >= 8192.0)
			? cell_delta_gradient_moved(cell, cell_p, away) : cell_delta_gradient(cell, cell_p);
		// A held stroke's live base under a pre-stroke delta: a pad vertex takes its pre-stroke
		// base (the live samples less the stroke's change), so the pad keeps its height while
		// the yard beside it follows the live ground (`TERRAIN-74`).
		if (terrain_brush_live_height && terrain_stroke_change_grid.w > 0.0
				&& cell_pad_vertex(cell, cell_p)) {
			ivec2 world_hm = cell.origin_hm + cell_p;
			base_m = cell_base_height_m(world_hm, cell_hm)
				- terrain_stroke_change_at(vec2(world_hm) * 0.5);
		}
#endif
		// base + delta in f32, the same expression on both sides of a shared vertex.
		VERTEX.y = base_m + var_cell_delta;
		var_height = VERTEX.y;
	} else {
		VERTEX.y += var_height;
	}
	// Today's base gradient plus the central difference of delta over the apron.
	vec2 base_gradient = sample_height_gradient(centered_uv);
	vec3 terrain_normal = normalize(vec3(
		-(base_gradient.x + cell_delta_gradient_m.x),
		1.0,
		-(base_gradient.y + cell_delta_gradient_m.y)
	));
	var_cell_normal = terrain_normal;
	NORMAL = terrain_normal;
	var_world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	var_view_distance_m = length((MODELVIEW_MATRIX * vec4(VERTEX, 1.0)).xyz);
#ifdef TERRAIN_GRADED_BEHIND
	// Twice a pixel's reach along this ground, for the change of the view over a triangle; without
	// bound in the shadow pass, whose pixels are others.
	vec3 to_camera = CAMERA_POSITION_WORLD - var_world_pos;
	float seam_pixel_m = PROJECTION_MATRIX[3][3] != 0.0 ? 1e30
		: 4.0 * dot(to_camera, to_camera) / (abs(PROJECTION_MATRIX[1][1]) * VIEWPORT_SIZE.y
			* max(abs(dot(to_camera, NORMAL)), 1e-3));
	if (cell_far_from_seam(cell, cell_p, cell_texel_here, seam_pixel_m) && var_cell_backstop == 0) {
		// No early depth test spares this variant's fragments, and it keeps none here: a vertex
		// that is not a number drops its triangles.
		VERTEX = vec3(uintBitsToFloat(0x7fc00000u));
	}
#endif
#endif
}

// 1 on asphalt and concrete, 2 on gravel (`RENDER-107`), 0 elsewhere.
varying float paved_surface;
// The share of the ground standing in for the forest floor's plants (understory_share), for
// light(): that share takes the plants' Lambert facing (RENDER-88).
varying float var_understory_share;
// A beach's sand (VEG-58) for light(): the slope of its dents and its share.
varying vec3 var_sand;

#include "res://scripts/shaders/street_lamp_light.gdshaderinc"

// Screen-space derivatives (implicit-LOD texture reads, fwidth, dFdx) are formed from the four
// lanes of a 2 x 2 pixel quad, so they are defined only where all four lanes run them. The
// fragment below branches per pixel (the graded paving/grass split, the coal pit, the field) and
// ends lanes at the road seams; inside such a branch a quad straddling its condition took
// derivatives from lanes that never ran it, and its edge pixels sampled another mip level every
// frame (`RENDER-38`). So a block with derivatives runs in every lane of a quad where any lane
// needs it (each lane then keeps its own result), and the seam discard comes at the end.
// quad_mixed(v) is nonzero in every lane of a quad whose lanes do not all hold the same v: fine
// derivatives compare a lane with its row and column neighbour, and the second pass reaches the
// diagonal one (a lane equal to both neighbours has a neighbour that differs from the diagonal).
// Call it in uniform control flow. The Compatibility renderer has no fine derivatives; its
// dFdx may be coarse, which misses a quad whose odd lane is the diagonal one.
float quad_mixed(float v) {
#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
	float edge = abs(dFdx(v)) + abs(dFdy(v));
	return edge + abs(dFdx(edge)) + abs(dFdy(edge));
#else
	float edge = abs(dFdxFine(v)) + abs(dFdyFine(v));
	return edge + abs(dFdxFine(edge)) + abs(dFdyFine(edge));
#endif
}

#include "res://scripts/shaders/terrain_brush.gdshaderinc"

void fragment() {
	var_understory_share = 0.0;
	var_sand = vec3(0.0);
#ifdef TERRAIN_BACKDROP
	backdrop_water = 0.0;
#endif
#ifdef TERRAIN_GRADED
	// The seam test only flags the fragment; it is discarded at the end, after every lane of its
	// quad has run the shading the others take derivatives from (its own result is never drawn).
	bool cut = false;
	// Terrain is discarded exactly inside the road footprint, in every pass that runs this shader
	// (the depth prepass and shadows included), so cut-away ground casts no shadow on the road.
	// Within one pixel inside a road seam it is kept where it lies at or below the road top,
	// hidden by the road's depth (T24 (a)): the road and the terrain reach the screen through
	// different f32 frames, so their shared edge rounds apart by about 1e-4 m at 1 km offsets and
	// showed the sky through single pixels. Under the cut arm (T34 (b)) that ground lies below the
	// road top but at a conflict; ground above it stays discarded. The shader writes no DEPTH, so
	// the graded cells keep the early depth test (T24 (a2)'s pushed depth cost 0.4-0.7 ms of GPU
	// on the populated town, TERRAIN-07-D round 8), except in the behind-the-road variant below.
	float cell_pixel_m = max(fwidth(var_cell_local_m.x), fwidth(var_cell_local_m.y));
	// A yard's soft edge: a fleck of grass on the paving is the lawn from here on. The pixel's size is
	// its two sides' mean, so a flat view does not lose the flecks across it.
	vec2 yard_dx = dFdx(var_cell_local_m);
	vec2 yard_dy = dFdy(var_cell_local_m);
	float yard_pixel_m = sqrt(abs(yard_dx.x * yard_dy.y - yard_dx.y * yard_dy.x));
	float yard_soft = yard_fade(yard_pixel_m, length(VERTEX));
	CellMask cell_mask_here = cell_mask(
		cell_frame_from(var_cell, int(round(terrain_cell_m * 2.0))), var_cell_local_m, yard_soft > 0.0);
	if (cell_mask_here.paving.class_id > 0 && cell_mask_here.paving.soft_m > 0.0 && yard_fleck(var_world_pos.xz,
			cell_mask_here.paving.edge_m, cell_mask_here.paving.soft_m, yard_soft, yard_pixel_m)) {
		cell_mask_here.paving.class_id = 0;
	}
#ifdef TERRAIN_GRADED_BEHIND
	// The behind-the-road variant (T49 (c)), drawn only by the cells of tiles whose bake finds the
	// drawn terrain above the road top along a seam: there ground above the road top within one
	// pixel inside the seam is kept too, taking the depth of its view ray where the ray has
	// fallen below the road top by more than the ground's rise plus the pixel, so any road
	// fragment of the pixel hides it and it shows only where none is drawn (T24 (a2), a drawing
	// rule only; the geometry and queries stay exact). Pushed along the pass's own ray, the
	// shadow and depth passes keep it behind the road too.
	// The cells draw the plain variant as well, so this one keeps only that ground and the backstop
	// below: everywhere else it would shade what the early depth test hides from the plain one.
	DEPTH = FRAGCOORD.z;
	cut = true;
	if (cell_mask_here.sdf < 0.0) {
		cut = cell_mask_here.sdf <= -cell_pixel_m || cell_mask_here.road_top < -1e29;
		float rise = var_world_pos.y - cell_mask_here.road_top;
		cut = cut || rise <= 0.0;
		if (!cut) {
			// The push: `push_fall` metres of fall along the ray away from the camera, which the
			// ray covers in `push_fall / ray_fall` metres (`ray_fall`, the sine of its
			// depression, in [-1, 1]).
			float ray_fall = -(INV_VIEW_MATRIX * vec4(-VIEW, 0.0)).y;
			float push_fall = 2.0 * rise + cell_pixel_m;
			// The pushed point must stay within the depth range, at or before the far plane:
			// a written depth outside it is undefined in Vulkan (no depth clamp in Godot's scene
			// pipelines) and clamped onto the far plane in GLES3 (docs/terrain.md, "Behind the
			// road"). `far_plane` is the far plane as a linear function of the homogeneous view
			// position, from the projection's rows, >= 0 on the camera's side: clip z (reversed z,
			// Forward+ and Mobile) or clip w - z (Compatibility). Away from the camera it drops by
			// `far_view` (> 0) per metre of the ray, so the pushed point stays inside iff
			// push_fall / ray_fall * far_view <= far_plane(VERTEX), multiplied out below with no
			// division: a ray that does not fall (ray_fall <= 0) fails it, as does one falling so
			// slowly that the pushed point would pass the far plane, and the division after it is
			// bounded. That ground stays discarded.
			mat4 projection_rows = transpose(PROJECTION_MATRIX);
#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
			vec4 far_plane = projection_rows[3] - projection_rows[2];
#else
			vec4 far_plane = projection_rows[2];
#endif
			float far_view = dot(far_plane.xyz, VIEW);
			cut = push_fall * far_view > ray_fall * dot(far_plane, vec4(VERTEX, 1.0));
			if (!cut) {
				vec3 behind = VERTEX - VIEW * (push_fall / ray_fall);
				vec4 behind_clip = PROJECTION_MATRIX * vec4(behind, 1.0);
#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
				DEPTH = behind_clip.z / behind_clip.w * 0.5 + 0.5;
#else
				DEPTH = behind_clip.z / behind_clip.w;
#endif
			}
		}
	}
	if (cut && var_cell_backstop != 0 && cell_mask_here.sdf < 0.0) {
		// The backstop (T65 option (c), `ROAD-112` round G2): a road preview's pose replaced the
		// published pieces whose cut this installed tile's bake holds, and the road draws the
		// pose's pieces instead, whose edges may lie lower or higher than the cut's edge or leave
		// it uncovered. The cut ground is drawn instead of discarded, at the depth of its own
		// ray's point a hundredth of the way short of the far plane (`far_plane`, `far_view` as
		// above), so every surface drawn in front of it hides it and it shows only where nothing
		// is drawn: where the background showed through the published cut. In the shadow pass
		// it lies at the far end of the light's range and shadows nothing.
		mat4 backstop_rows = transpose(PROJECTION_MATRIX);
#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
		vec4 backstop_far = backstop_rows[3] - backstop_rows[2];
#else
		vec4 backstop_far = backstop_rows[2];
#endif
		float backstop_view = dot(backstop_far.xyz, VIEW);
		float backstop_to_far = dot(backstop_far, vec4(VERTEX, 1.0));
		if (backstop_view > 0.0 && backstop_to_far > 0.0) {
			cut = false;
			vec3 backstop = VERTEX - VIEW * (0.99 * backstop_to_far / backstop_view);
			vec4 backstop_clip = PROJECTION_MATRIX * vec4(backstop, 1.0);
#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
			DEPTH = backstop_clip.z / backstop_clip.w * 0.5 + 0.5;
#else
			DEPTH = backstop_clip.z / backstop_clip.w;
#endif
		}
	}
#else
	// "At or below the road top" within the bake's behind-flag tolerance (`TERRAIN-79`, 1 mm,
	// `AT_ROAD_TOP_M` in graded/behind.rs): where hidden samples continue the ground through the
	// edge, the drawn ground meets the road top within rounding, which a zero test would discard.
	cut = cell_mask_here.sdf < 0.0
		&& (cell_mask_here.sdf <= -cell_pixel_m
			|| var_world_pos.y > cell_mask_here.road_top + 0.001);
#endif
	vec4 graded_debug = vec4(var_cell_delta, cell_mask_here.sdf, float(var_cell.y), float(var_cell.x));
	// The material class paints the site paving, with the yards' texture and lighting. The base
	// variant (PlaneMesh patches and base cells) has no material class and draws no paving.
#ifdef SITE_GRAVEL
	bool asphalt = cell_mask_here.paving.class_id == 1;
	bool gravel = cell_mask_here.paving.class_id == 3;
#else
	bool asphalt = cell_mask_here.paving.class_id == 1 || cell_mask_here.paving.class_id == 3;
	const bool gravel = false;
#endif
	bool lot = cell_mask_here.paving.class_id == 4;
	float paving_class = float(cell_mask_here.paving.class_id > 0 && terrain_visual_debug_mode == 0
		&& terrain_grass_visual_debug_mode == 0);
	// A quad on a material edge (grass, asphalt, concrete, gravel, a lot's asphalt) runs the grass
	// block and every paving read, and gravel's where it touches gravel, in all four lanes
	// (quad_mixed, above); each lane then keeps its own material.
	bool material_edge = quad_mixed(paving_class * float(cell_mask_here.paving.class_id)) > 0.0;
#else
	// Base cells name their lattice code (PlaneMesh patches -1) and no slot.
	vec4 graded_debug = vec4(0.0, 1e30, float(var_cell.y), -1.0);
#endif
#ifdef WATER_REFLECTION_PROXY
	// Compiled only into the water reflection's copy of this shader (water_reflection.gd), so
	// the main pass keeps a shader with no mirror clip or coverage path.
	// A binary discard at half resolution made a stair-stepped shoreline mask. The signed
	// plane distance gives alpha antialiasing its pixel derivative; MSAA resolves coverage
	// into the transparent reflection map without shifting the geometric waterline.
	// Keep the input unclamped so its derivative spans steep subpixel banks too. Godot
	// scissors before edge AA, so a scissor threshold here would truncate that coverage.
	float clip_distance = var_world_pos.y - water_reflection_mirror_plane(CAMERA_VISIBLE_LAYERS);
	float clip_span = max(fwidth(clip_distance), 0.0001);
	// Only reject zero-coverage fragments, saving all lake-bed shading outside the AA band.
	if (clip_distance <= -0.5 * clip_span) {
		discard;
	}
	ALPHA = 0.5 + clip_distance;
	ALPHA_ANTIALIASING_EDGE = 0.5;
	// Screen coordinates have unit derivatives: the engine's texture mip boost stays zero.
	ALPHA_TEXTURE_COORDINATE = FRAGCOORD.xy;
#endif
	// The reflection camera sees most land from below. Its underside only has to hide what lies
	// behind a bank, so it skips the ground's shading.
#ifdef TERRAIN_GRADED_BEHIND
	bool unshaded = !cut;
	unshaded = !(unshaded || quad_mixed(float(unshaded)) > 0.0);
	const bool deep_bed = false;
#elif defined(TERRAIN_BACKDROP)
	const bool unshaded = false;
	const bool deep_bed = false;
#else
	// The water hides a deep bed, which is all silt but at a painted beach's clearer water: it skips
	// the ground's layers. A quad on the limit runs them in all four lanes (quad_mixed, above).
	bool unshaded = terrain_visual_debug_mode == 0 && terrain_grass_visual_debug_mode == 0
		&& textureLod(watermap, var_water_uv, 0.0).r > DEEP_BED_M
		&& textureLod(grass_care, (var_world_pos.xz - land_cover_world_bounds.xy)
			/ max(land_cover_world_bounds.zw, vec2(0.001)), 0.0).a > 0.999;
	bool deep_bed = unshaded;
	unshaded = unshaded && !(quad_mixed(float(unshaded)) > 0.0);
#endif
	if (unshaded || (WATER_REFLECTION_UNDERSIDE && !FRONT_FACING)) {
		// A shaded bank's mean colour, or the silt; light() reads the cloud term, so it is set as well.
		var_cloud_sun = 1.0;
		paved_surface = 0.0;
		ALBEDO = deep_bed ? LAKE_BED_COLOR : vec3(0.10, 0.13, 0.05);
		ROUGHNESS = 1.0;
		SPECULAR = 0.0;
	} else {
	var_cloud_sun = weather_cloud_sun(var_world_pos);
#ifdef TERRAIN_GRADED
	paved_surface = paving_class * (gravel ? 2.0 : 1.0);
	if (paved_surface < 0.5 || material_edge)
#else
	paved_surface = 0.0;
#endif
	{
		// Preserve the authored sky floor without disabling window light spill (SSIL).
		IRRADIANCE = vec4(0.0, 0.0, 0.0, 1.0);
		RADIANCE = vec4(0.0, 0.0, 0.0, 1.0);
		// Rust publishes accepted crown coverage (R) with the forest floor's channels (G, B, read
		// below). One bilinear fetch; no stand-field mirror.
		vec2 cover_uv = (var_world_pos.xz - land_cover_world_bounds.xy)
			/ max(land_cover_world_bounds.zw, vec2(0.001));
		vec4 land_cover_texel = texture(land_cover_texture, cover_uv);
		float land_cover = land_cover_texel.r;
		// The exposed bedrock's share (VEG-48): it takes no grass detail, turf or shore green below
		// and is composited over the finished soil ground.
		float granite = understory_rock_share(var_world_pos.xz, land_cover_texel);
		vec4 care_texel = textureLod(grass_care, cover_uv, 0.0);
		// A painted beach's sand (VEG-58): it takes no turf, floor or rock below and is composited
		// over the finished soil ground. Nothing more is read where there is none.
#ifdef TERRAIN_BACKDROP
		ivec2 biome_texel = ivec2((var_world_pos.xz - biome_world_bounds.xy)
			/ max(biome_world_bounds.zw, vec2(0.001)) * vec2(textureSize(biome_texture, 0)));
		float beach = float(int(texelFetch(biome_texture, biome_texel, 0).a * 255.0 + 0.5) == BEACH_CLASS);
#else
		float beach = 1.0 - care_texel.a;
		if (beach > 0.0) {
			beach = beach_edge(beach, var_world_pos.xz,
				smoothstep(0.0, 0.5, textureLod(watermap, var_water_uv, 0.0).r));
		}
#endif
		granite *= 1.0 - beach;
		// A lone crown fills at most about 0.45 of its 8 m texel, and bilinear filtering spreads it
		// over 16 m. Its own shadow is smaller than that and lies off to one side, so as floor it
		// drew a blurred brown disc larger than the tree. Litter and shade therefore follow only
		// ground where crowns close up; a closed stand saturates near 1 and keeps its full floor.
		// The occupied footprint is sampled without the cosmetic turf jitter.
		// Keep crown lighting independent from the litter and duff layers.
		float wild_ground = (1.0 - care_texel.b) * (1.0 - beach);
		float floor_cover = wild_ground * land_cover * smoothstep(CANOPY_FLOOR_OPEN_COVER, CANOPY_FLOOR_CLOSED_COVER, land_cover);
		// Sky light that reaches the ground under the published crown coverage. A crown blocks a
		// sight line to the sky as it blocks one from a far camera (see the far canopy term below),
		// and averaging that gap over the cosine-weighted sky gives (1 - cover) squared to within
		// 0.3 of the exponent for any coverage. Crowns are not opaque to sky light, so a closed
		// canopy still passes its transmission share.
		float sky_gap = (1.0 - land_cover) * (1.0 - land_cover);
		float floor_sky = mix(canopy_floor_sky_transmission, 1.0, sky_gap);
		float world_elevation = var_height;
		float macro_mask = macro_variation(var_world_pos.xz);
		vec4 terrain_mask = terrain_mask_layer >= 0.0
			? texture(terrain_masks, vec3(var_centered_uv * terrain_mask_uv_scale, terrain_mask_layer))
			: vec4(0.0);
		float local_relief = terrain_mask.r * terrain_mask.r * TERRAIN_MASK_RELIEF_MAX_M;
		vec3 normal = sample_world_normal(var_centered_uv);
#ifdef TERRAIN_GRADED
		// The slope-aware weighting reads the rendered normal, grading included.
		normal = normalize(var_cell_normal);
#endif
#ifdef TERRAIN_BACKDROP
		// The backdrop's lattice normal (its block texture's edge would halve a texture gradient).
		normal = normalize(var_cell_normal);
#endif
		float slope = 1.0 - clamp(normal.y, 0.0, 1.0);
		float ruggedness = smoothstep(terrain_relief_start_m, terrain_relief_end_m, local_relief);
		ruggedness = clamp(max(ruggedness, slope * 0.72), 0.0, 1.0);
		vec3 color = terrain_surface_color(world_elevation, macro_mask, ruggedness);
		// Most ground is not near a cliff; there the face test and its edges are all zero.
		vec3 cliff = terrain_mask.g > 0.0 ? cliff_masks(var_centered_uv) : vec3(0.0);
		float cliff_face = cliff.x;
		float cliff_top = cliff.y;
		float cliff_toe = cliff.z;
		// Only a real face paints rock here. Exposed bedrock is the granite share, composited after
		// the floor: a slope blend at this point was overwritten by the litter and floor colour
		// that followed, and steepness alone drew grassy hillsides as grey smears (`VEG-48`).
		float rock_mask = cliff_face * 0.92;
		vec3 rock_color = mix(vec3(0.31, 0.29, 0.25), vec3(0.46, 0.45, 0.43), macro_mask);
		color = mix(color, rock_color, rock_mask);
#ifdef TERRAIN_BACKDROP
		// The backdrop's watermap holds the water surface, not wetness: its shore is the wet
		// lattice points' reach, as the patches' shore is their wet texels'.
		float shore_mask = smoothstep(0.02, 0.22, var_backdrop_wet);
#else
		float shore_mask = shoreline_mask(var_water_uv);
#endif
		float shore_flatness = 1.0 - smoothstep(terrain_rock_slope_start, terrain_rock_slope_end + 0.10, slope);
		vec3 shore_color = mix(vec3(0.28, 0.39, 0.23), vec3(0.18, 0.32, 0.18), ruggedness);
		color = mix(color, shore_color,
			shore_mask * shore_flatness * terrain_shore_blend_strength * (1.0 - granite));
		color = apply_natural_land_variation(
			color,
			var_world_pos.xz,
			slope,
			ruggedness,
			rock_mask,
			cliff_face,
			shore_mask * shore_flatness
		);
		float grass_detail_mask = (1.0 - rock_mask) * (1.0 - cliff_face * 0.80) * (1.0 - granite) * (1.0 - beach);
		grass_detail_mask *= 1.0 - shore_mask * shore_flatness * terrain_shore_blend_strength;
		if (terrain_visual_debug_mode > 0) {
			vec3 debug_color = terrain_visual_debug_color(
				UV,
				var_height,
				world_elevation,
				local_relief,
				slope,
				shore_mask,
				clamp(grass_detail_mask, 0.0, 1.0),
				normal,
				graded_debug
			);
			if (terrain_visual_debug_mode == 10) {
				ALBEDO = debug_color;
			} else {
				ALBEDO = vec3(0.0);
				EMISSION = debug_color;
			}
			ROUGHNESS = 1.0;
			SPECULAR = PAVING_SPECULAR;
		} else if (terrain_grass_visual_debug_mode > 0) {
			ALBEDO = vec3(0.0);
			EMISSION = terrain_grass_debug_color(
				color,
				var_world_pos,
				clamp(grass_detail_mask, 0.0, 1.0)
			);
			ROUGHNESS = 1.0;
			SPECULAR = PAVING_SPECULAR;
		} else {
			float tall_shade;
			vec4 growth = grass_growth(var_world_pos.xz, cover_uv, land_cover_world_bounds.zw,
				weather_sun.xyz, tall_shade);
			float care = growth.r * grass_detail_mask;
			// Follow the feathered cut where the hard forest exclusion ends.
			float clearing = smoothstep(0.02, 0.32, care);
			floor_cover *= 1.0 - clearing;
			// The 3D forest floor (understory_floor.gd) grows where the biome map has forest floor
			// and the stand, crown cover averaged over about 40 m, is closed enough. Past its rings
			// the ground carries the floor's mean colour, so the floor ends in no edge.
			// The share of the colour that is that floor: it takes the floor plants' ambient and
			// sun facing below and in light() (RENDER-88).
			float understory_share = 0.0;
			vec2 understory_uv = var_world_pos.xz / UNDERSTORY_TILE_M;
			vec2 understory_dx = dFdx(understory_uv);
			vec2 understory_dy = dFdy(understory_uv);
			vec3 weights = floor_weights(var_world_pos.xz);
#ifdef TERRAIN_BACKDROP
			// Backdrop cover has only the crown channel.
			float crowns = land_cover;
			float open_share = max(weights.g, weights.b);
#else
			float crowns = understory_stand(land_cover_texel);
			// The bank stands in the open: no crowns gate it (floor_layout/near.rs).
			float open_share = max(understory_open_share(land_cover_texel), weights.b);
#endif
			if (weights.r > 0.0) {
				understory_share = understory_ground_share(var_world_pos.xz, crowns, open_share);
#ifndef TERRAIN_BACKDROP
				// Match the floor lattice on soil between exposed backs.
				understory_share = max(understory_share, 0.88 * smoothstep(0.035, 0.23, land_cover_texel.a));
#endif
				understory_share *= wild_ground * weights.r * (1.0 - clearing);
			}
			vec2 ground_dx = dFdx(var_world_pos.xz);
			vec2 ground_dy = dFdy(var_world_pos.xz);
			vec2 sand_tilt = vec2(0.0);
			float sand_film = 0.0;
			float sand_specular = 0.08;
			float sand_roughness = 0.96;
			// Granite, sand, or the lake bed under LAKE_BED_DEPTH_M of water, replaces every colour below;
			// a fully opaque floor replaces the turf's. Keep the normal tilt and all partial
			// blends, including the last tufts at the forest edge.
			float bed = 0.0;
#ifndef TERRAIN_BACKDROP
			bed = smoothstep(-0.05, LAKE_BED_DEPTH_M, terrain_bed_depth(var_water_uv, var_world_pos.y));
#endif
			bool covered = max(max(granite, bed), beach) >= 1.0;
			bool turf_hidden = covered || understory_share >= 0.999;
			// The turf's twelve reads run in every lane of a quad where any lane shows it.
			float turf_edge = quad_mixed(float(turf_hidden));
			if (!turf_hidden || turf_edge > 0.0) {
				color = apply_grass_detail(color, var_world_pos,
					turf_hidden ? 0.0 : clamp(grass_detail_mask, 0.0, 1.0));
			}
			// The turf under and between the blades (`VEG-38`). The forest floor keeps a quarter of
			// the meadow's blades (grass.gdshader), so a quarter of their shade.
			vec2 turf_tilt;
			color = apply_grass_turf(color, var_world_pos, clamp(grass_detail_mask, 0.0, 1.0),
				var_view_distance_m, 1.0 - 0.76 * floor_cover, turf_tilt);
			// Litter, moss and duff replace grass hue at the same albedo luminance. The floor is
			// darker than a meadow because of the light that reaches it, not because of its albedo:
			// the tree shadows remove the sun, and the sky term below removes the sky the crowns hide.
			vec3 forest_floor = mix(vec3(0.46, 0.40, 0.28), vec3(0.38, 0.45, 0.30), macro_mask);
			vec3 luminance_weights = vec3(0.2126, 0.7152, 0.0722);
			forest_floor *= dot(color, luminance_weights) / dot(forest_floor, luminance_weights);
			color = mix(color, forest_floor, floor_cover);
			color = mix(color, cared_turf(color, growth, tall_shade, var_view_distance_m), grass_detail_mask * (1.0 - floor_cover));
			// The mown pattern (ground_grass) carries a lawn from above; it fades with the turf.
			float lawn_fade = 1.0 - smoothstep(260.0, 420.0, var_view_distance_m);
			float lawn_lod = log2(max(var_view_distance_m, 1.0) * 0.06);
			color *= mix(1.0, mown_pattern(var_world_pos.xz, care, growth.b, max(lawn_lod, 0.0)), lawn_fade);
			if (understory_share > 0.0 && !covered) {
				int layer = weights.b > 0.0 ? UNDERSTORY_LAKESHORE_SET : (weights.g >= 1.0 ? 1 : 0);
				vec3 understory_far = floor_material(layer, var_world_pos.xz, understory_dx, understory_dy);
				if (weights.g > 0.0 && weights.g < 1.0) {
					understory_far = mix(understory_far,
						floor_material(1, var_world_pos.xz, understory_dx, understory_dy), weights.g);
				}
				float closed = smoothstep(UNDERSTORY_STAND_RAMP.x, UNDERSTORY_STAND_RAMP.y, crowns);
				// The terrain's own canopy shade darkens it further than the floor's duff, which
				// the plants' light reaches; UNDERSTORY_FAR_LIFT matches the two at the ring edge.
				// The heath bake keeps its brightness in clearings. Use the same
				// lift as under trees for its share, including mixed stand edges.
				// The open lakeshore bake already includes its own illumination.
				float unshaded = open_share * (1.0 - closed) * (1.0 - weights.g);
				float lift = layer == UNDERSTORY_LAKESHORE_SET ? 1.0
					: mix(UNDERSTORY_FAR_LIFT, 1.0, unshaded);
				color = mix(color, understory_far * lift, understory_share);
			}
			// The patch's coarse slab still owns the distant backs. Only
			// the humus between them is visible on the terrain.
			color = mix(color, vec3(0.056, 0.057, 0.029), granite);
			understory_share *= 1.0 - granite;
#ifdef TERRAIN_GRADED
			// Crushed granite along the road cut, measured from the baked
			// road footprint. Site paving still takes precedence below.
			if (granite > 0.0 && cell_mask_here.sdf < 2.25) {
				// Fine aggregate resolves only near the ground. Keep the mean
				// value stable as individual chips fall below a pixel.
				vec2 stones = var_world_pos.xz * 29.0;
				float span = max(length(dFdx(stones)), length(dFdy(stones)));
				float grit = noise2d(stones) - 0.5;
				float wash = noise2d(stones * 0.065) - 0.5;
				vec3 gravel = vec3(0.188, 0.184, 0.176)
					* (1.0 + 0.14 * wash + 0.55 * grit * (1.0 - smoothstep(0.42, 1.4, span)));
				color = mix(color, gravel, smoothstep(0.08, 0.44, granite) * (1.0 - smoothstep(1.55, 2.25, cell_mask_here.sdf)));
			}
			// Beside a road with a ditch its stones have spilled onto the bank and thin out over 0.8 m,
			// so the gravel's end is ragged and not the road's own straight edge.
			if (ditch_depth > 0.0 && cell_mask_here.sdf < 0.9) {
				vec2 stones = var_world_pos.xz * 23.0;
				float span = max(length(dFdx(stones)), length(dFdy(stones)));
				float close = 1.0 - smoothstep(0.42, 1.4, span);
				float grit = mix(0.5, noise2d(stones), close);
				float clump = noise2d(var_world_pos.xz * 1.7 + 5.0);
				float reach = max(cell_mask_here.sdf, 0.0) / 0.8;
				float spilled = (1.0 - smoothstep(-0.12, 0.12, reach - clump * 0.55 - grit * 0.45))
					* smoothstep(0.0, 0.006, ditch_depth);
				color = mix(color, vec3(0.228, 0.213, 0.174) * (1.0 + 0.55 * (grit - 0.5)), spilled);
			}
#endif
#ifndef TERRAIN_BACKDROP
			// Under water the ground is a lake bed, not the grass or the floor colour of the bank:
			// the shallows' alpha fades to nothing at the waterline (water.gdshader shore_mask),
			// and the bank's lit colour showed through as a flat lime sheet on the water. The bed
			// comes in over the first LAKE_BED_DEPTH_M of the water as drawn, the bank a damp
			// margin 5 cm above the level (terrain_bed_depth).
			color = mix(color, LAKE_BED_COLOR, bed);
#endif
			if (beach > 0.0) {
#ifdef TERRAIN_BACKDROP
				vec2 waterline = vec2(-1000.0, 0.0);
#else
				vec2 waterline = beach_waterline(var_water_uv, var_world_pos.y);
#endif
				BeachSand sand = beach_sand(var_world_pos.xz, waterline,
					sqrt(length(ground_dx) * length(ground_dy)));
				color = mix(color, sand.albedo, beach);
				turf_tilt = mix(turf_tilt, sand.tilt, beach);
				sand_tilt = sand.tilt * beach;
				sand_film = sand.film * beach;
				sand_specular = mix(0.08, sand.specular, beach);
				sand_roughness = mix(0.96, sand.roughness, beach);
			}
			// Taken before every branch on a fragment's own values: a quad on such a branch's edge has
			// lanes outside it.
			vec2 across = dFdx(var_world_pos.xz);
			vec2 along = dFdy(var_world_pos.xz);
			// A forest area's cut patches: a bounds test outside the areas' rectangle, one mask read
			// inside it. Under the crowns' shade and haze below, which the stand beside a patch throws.
			FelledGround felled = FelledGround(vec3(0.0), 0.0, vec2(0.0), 1.0);
#if CURRENT_RENDERER != RENDERER_COMPATIBILITY
			felled = felled_ground(var_world_pos.xz, across, along);
			color = mix(color, felled.albedo, felled.share);
#endif
			// Past the cascades there are no tree shadows left to supply it, and the floor of a
			// closed stand returned to open-meadow brightness while the crowns standing on it kept
			// their own replacement term. That is the pale far field: lit field with dark specks,
			// where the near side of the same stand is closed and dark. The ramp fades in exactly
			// where the cascades fade out, so nothing inside shadow range changes, and it scales
			// with accepted crown coverage, so a lone tree on a meadow darkens nearly nothing and
			// only ground a crown actually stands over goes dark. Coverage comes from the accepted
			// population and never from the stand field.
			float floor_shade_ramp = smoothstep(
				ground_view_ranges.x,
				ground_view_ranges.y,
				var_view_distance_m
			) * canopy_floor_shade;
			if (floor_shade_ramp > 0.0) {
				// A crown shades the ground down its sun ray, not the ground under it. Taking the
				// coverage overhead left the sunward edge of a stand dark and the meadow in its
				// shadow lit, where the cascades draw the reverse, so the edge facing the camera
				// went dark the moment it left them. One more fetch, past the cascades only.
				vec3 to_sun = scene_sun_direction;
				float sun_across = length(to_sun.xz);
				float sun_reach = min(CANOPY_SHADOW_HEIGHT_M * sun_across / max(to_sun.y, 0.001),
					CANOPY_SHADOW_MAX_OFFSET_M);
				vec2 sun_offset = to_sun.xz / max(sun_across, 0.001) * sun_reach;
				float caster_cover = texture(land_cover_texture,
					cover_uv + sun_offset / max(land_cover_world_bounds.zw, vec2(0.001))).r;
				float overhead_cover = caster_cover
					* smoothstep(CANOPY_FLOOR_OPEN_COVER, CANOPY_FLOOR_CLOSED_COVER, caster_cover);
				// A low sun or moon throws each crown's shadow long, so a stand shades more of its
				// floor than its crowns cover: the far canopy's sight-line law below, along the
				// light's ray, normalised to the 42 degree noon stop the term was fitted at. Only
				// the elongation past the overhead share is added, from the ungated cover: a lone
				// crown's blurred disc stays off the ground overhead, but the long shadows of an
				// open stand cover most of it, as the cascades draw them. Without it the far floor
				// stayed lit at dusk and at night: 2.4-6.8x the near floor (RENDER-88).
				float light_cot = sun_across / max(to_sun.y, sin(radians(2.0)));
				float cover_seen = min(caster_cover, 0.999);
				float elongation = max(1.0 - pow(1.0 - cover_seen,
					(1.0 + canopy_far_side_ratio * light_cot)
					/ (1.0 + canopy_far_side_ratio / tan(radians(42.0)))) - cover_seen, 0.0);
				float shadow_cover = min(overhead_cover + elongation, 1.0);
				// Ground lit by sky s and sun keeps A * s + S of its light. A share of it equal to
				// the shadowing coverage lies in crown shadow and keeps the share m of the sun the
				// crowns pass, so the floor keeps (A * s + S * (1 - cover * (1 - m))) of it; the
				// shade is that ratio.
				float sun_lost = ground_shadow_sun_strength * shadow_cover
					* (1.0 - clamp(canopy_floor_sun_visibility, 0.0, 1.0));
				float floor_shade = 1.0 - sun_lost / max(
					ground_shadow_ambient * floor_sky + ground_shadow_sun_strength, 0.001);
				color *= clamp(mix(1.0, floor_shade, floor_shade_ramp), 0.0, 1.0);
			}
			// Past the trees the ground stands in for them, and what a viewer sees of a stand there
			// is not the ground its crowns cover from above. A sight line at elevation angle a
			// crosses the side of every crown in a strip cot(a) times longer than the crown is wide,
			// so for a random stand the chance it reaches the ground falls from (1 - cover) to
			// (1 - cover) ^ (1 + side_ratio * cot(a)). At a few degrees a stand that covers a tenth
			// of the ground from above hides most of it. O(1): one pow, on a fetch already made.
			float far_ramp = smoothstep(ground_view_ranges.z, ground_view_ranges.w, var_view_distance_m);
			float crowns_seen = 0.0;
			if (far_ramp > 0.0) {
				vec3 to_camera = CAMERA_POSITION_WORLD - var_world_pos;
				float cot_elevation = length(to_camera.xz) / max(to_camera.y, 0.001);
				float gap = pow(1.0 - min(land_cover, 0.999),
					canopy_far_crown_area * (1.0 + canopy_far_side_ratio * cot_elevation));
				crowns_seen = (1.0 - gap) * far_ramp;
				// Crown-to-crown light and hue. A drawn crown stands upright, so every pixel of a far
				// stand shows about one crown and the grain keeps one strength at any distance. The
				// ground under it is foreshortened: along the view one pixel covers many crown cells,
				// and a single tap there would shimmer, while cells grown to the pixel drew blotches.
				// So the pixel sums the cells along its longer footprint axis and divides by the root
				// of their count, which keeps one tap's variance and zero mean. At most eight taps,
				// and only past ground_view_ranges.z.
				vec2 xz = var_world_pos.xz;
				vec2 axis = dot(across, across) > dot(along, along) ? across : along;
				float taps = clamp(ceil(length(axis) / CANOPY_FAR_SPECKLE_CELL_M), 1.0, 8.0);
				float speckle = 0.0;
				for (float t = 0.5; t < taps; t += 1.0) {
					speckle += noise2d((xz + axis * (t / taps - 0.5)) / CANOPY_FAR_SPECKLE_CELL_M) * 2.0 - 1.0;
				}
				speckle *= inversesqrt(taps);
				speckle *= canopy_far_speckle;
				vec3 crown_albedo = canopy_far_albedo * max(vec3(1.0) + speckle * CANOPY_FAR_SPECKLE_TILT, vec3(0.0));
				color = mix(color, crown_albedo, crowns_seen);
			}
			// The crowns this stands in for see the open sky; only the floor seen between them
			// lies under the canopy. Taking the floor's sky share for the crowns too left a closed
			// stand at 40% of the sky past the far range, which turned a dense stand nearly black.
			floor_sky = mix(floor_sky, 1.0, crowns_seen);
			vec2 world_uv = clamp(
				vec2(
					var_world_pos.x / max(world_size.x, 0.001),
					var_world_pos.z / max(world_size.y, 0.001)
				) + vec2(0.5),
				vec2(0.0),
				vec2(1.0)
			);
			float coal_pit_mask = 0.0;
			if (coal_pit_overlay_world_bounds.z > 0.001 && coal_pit_overlay_world_bounds.w > 0.001) {
				vec2 coal_pit_uv = (var_world_pos.xz - coal_pit_overlay_world_bounds.xy) / coal_pit_overlay_world_bounds.zw;
				if (
					coal_pit_uv.x >= 0.0
					&& coal_pit_uv.x <= 1.0
					&& coal_pit_uv.y >= 0.0
					&& coal_pit_uv.y <= 1.0
				) {
					coal_pit_mask = texture(coal_pit_texture, coal_pit_uv).r;
				}
			}
			// Read in every lane of a quad on the pit's edge (quad_mixed), drawn where the pit is.
			bool coal_here = coal_pit_mask > 0.001;
			if (coal_here || quad_mixed(float(coal_here)) > 0.0) {
				vec3 coal_albedo = texture(terrain_coal_albedo, var_world_pos.xz * terrain_coal_detail_scale).rgb;
				coal_albedo = mix(coal_albedo, max(coal_albedo, terrain_coal_lift_color), terrain_coal_lift_strength);
				coal_albedo = mix(coal_albedo, coal_albedo * vec3(0.82, 0.80, 0.76), macro_mask * 0.18);
				if (coal_here) {
					color = mix(color, coal_albedo, coal_pit_mask * terrain_coal_pit_strength);
				}
			}
			float field_mask = 0.0;
			if (field_overlay_world_bounds.z > 0.001 && field_overlay_world_bounds.w > 0.001) {
				vec2 field_uv = (var_world_pos.xz - field_overlay_world_bounds.xy) / field_overlay_world_bounds.zw;
				if (
					field_uv.x >= 0.0
					&& field_uv.x <= 1.0
					&& field_uv.y >= 0.0
					&& field_uv.y <= 1.0
				) {
					field_mask = texture(field_overlay_texture, field_uv).r;
				}
			}
			// Read in every lane of a quad on the field's edge, drawn where the field is.
			bool field_here = field_mask > 0.001;
			if (field_here || quad_mixed(float(field_here)) > 0.0) {
				vec3 grain_albedo = terrain_grain_field_color(var_world_pos.xz);
				if (field_here) {
					color = mix(color, grain_albedo, field_mask * terrain_field_strength);
				}
			}
			// A bounds test outside the peat fields' rectangle, one mask read inside it. The peat's
			// own reads take the gradients formed above, so no other lane of the quad needs it.
			PeatGround peat = peat_ground(var_world_pos.xz, across, along);
			color = mix(color, peat.albedo, peat.share);
			// Wind waves rolling over the grass and grain; the forest floor is sheltered and the
			// coal pit, the peat field and the cut forest's ground bare.
			color *= mix(grass_wind_sheen(var_world_pos.xz, length(fwidth(var_world_pos.xz)),
				field_mask, floor_cover), 1.0, max(max(max(coal_pit_mask, granite), beach), max(peat.share, felled.share)));
			float hillshade = hillshade_mask(normal);
			color = mix(color, cliff_face_color, cliff_face * cliff_face_strength * (1.0 - granite));
			vec3 hillshade_tint = mix(hillshade_shadow_tint, hillshade_light_tint, hillshade);
			color *= mix(vec3(1.0), hillshade_tint, hillshade_strength);

			// The map views: authored resource deposits, smoke and noise.
			if (overlay_mode == 4) {
				vec4 heatmap_col = texture(overlay_texture, world_uv);
				if (heatmap_col.a > 0.0) {
					float richness = clamp(heatmap_col.a, 0.0, 1.0);
					vec3 coal_color = mix(vec3(0.16, 0.135, 0.105), vec3(0.025, 0.023, 0.021), richness);
					// Alpha is the shown deposit's richness, red the coal's: red below alpha is peat.
					vec3 peat_color = mix(vec3(0.36, 0.22, 0.12), vec3(0.20, 0.105, 0.045), richness);
					float peat_share = clamp((heatmap_col.a - heatmap_col.r) / heatmap_col.a, 0.0, 1.0);
					color = mix(color, mix(coal_color, peat_color, peat_share), richness * 0.78);
				}
			} else if (overlay_mode > 0) {
				// Smoke and noise (get_environment_image): the level between the cells first, then
				// its colour, so that a limit is a sharp line. The colours are the image's row 0, as
				// one more sampler does not link in Compatibility; no cell is read above row 1.
				vec2 texels = vec2(textureSize(overlay_texture, 0));
				vec2 cell_uv = (var_world_pos.xz - overlay_world_bounds.xy) / overlay_world_bounds.zw;
				cell_uv.y = max(cell_uv.y, 1.5 / texels.y);
				float level = textureLod(overlay_texture, cell_uv, 0.0).r * 255.0;
				vec4 level_color = textureLod(overlay_texture, vec2(level + 0.5, 0.5) / texels, 0.0);
				vec3 level_linear = mix(level_color.rgb / 12.92,
					pow((level_color.rgb + 0.055) / 1.055, vec3(2.4)), step(0.04045, level_color.rgb));
				color = mix(color, level_linear, level_color.a);
			}

			float major_contour = contour_mask(
				world_elevation,
				contour_major_interval_m,
				contour_major_thickness
			);
			float minor_contour = contour_mask(
				world_elevation,
				contour_minor_interval_m,
				contour_minor_thickness
			) * (1.0 - major_contour);
			float zero_elevation_mask = 1.0 - smoothstep(
				0.0,
				max(contour_zero_elevation_fade_m, 0.001),
				abs(world_elevation)
			);
			float flat_relief_mask = smoothstep(
				contour_flat_relief_start_m,
				max(contour_flat_relief_end_m, contour_flat_relief_start_m + 0.001),
				local_relief
			);
			float flat_zero_contour_visibility = mix(1.0, flat_relief_mask, zero_elevation_mask);
			float contour_visibility = (1.0 - (cliff_face * cliff_contour_fade)) * flat_zero_contour_visibility;
			// Contours are a map affordance for reading slope while planning, not a property of
			// ground. Drawn in the plain world view they put survey lines across every hillside,
			// which is the single strongest "this is a topographic map" cue in an aerial shot.
			// The analysis overlays are read as a map and keep them. Anything else that wants
			// them - terrain sculpting, say - clears contour_map_view_only rather than editing
			// this; every interval and colour uniform is unchanged.
			if (contour_map_view_only && overlay_mode <= 0) {
				contour_visibility = 0.0;
			}
			float contour_relief_boost = max(
				smoothstep(0.30, 2.80, local_relief),
				smoothstep(0.010, 0.075, slope) * 0.70
			);
			float minor_strength = contour_minor_strength + contour_relief_minor_boost_strength * contour_relief_boost;
			color = mix(color, contour_minor_color, minor_contour * minor_strength * contour_visibility);
			color = mix(color, contour_major_color, major_contour * contour_major_strength * contour_visibility);
			color = mix(color, cliff_top_edge_color, cliff_top * cliff_edge_strength);
			color = mix(color, cliff_toe_edge_color, cliff_toe * cliff_edge_strength);
			// No night desaturation: the ground takes the plants' ambient, whose night tint turns
			// its green blue as it does theirs. Washed grey it drew the bright meadow grass
			// near-white beside green trees (RENDER-88).
			// Wet before the ambient floor is emitted from it, so rain darkens both.
			float ground_roughness = mix(mix(mix(sand_roughness, 0.76, rock_mask), 0.90, cliff_face * 0.70),
				GRANITE_DRY_ROUGHNESS, granite);
			// A drawn field or pit beside the forest lies over the cut ground.
			felled.share *= (1.0 - field_mask) * (1.0 - coal_pit_mask);
			ground_roughness = mix(ground_roughness, felled.roughness, felled.share);
			ground_roughness = mix(ground_roughness, peat.roughness, peat.share);
			weather_wet_surface(weather_wetness((INV_VIEW_MATRIX * vec4(NORMAL, 0.0)).y), 1.0 - sand_film,
				color, ground_roughness);
			// The strip the waves reach mirrors the sky a little.
			RADIANCE.a = 1.0 - sand_film;
#ifdef TERRAIN_GRADED
			if (ditch_depth > 0.25) {
				float damp = smoothstep(0.25, 0.53, ditch_depth);
				float pool = weather_rain.z * smoothstep(0.56 - 0.09 * weather_rain.z, 0.575, ditch_depth);
				color = mix(color * (1.0 - 0.29 * damp), vec3(0.022, 0.037, 0.039), pool);
				ground_roughness = mix(ground_roughness, 0.065, pool);
				RADIANCE.a = (1.0 - sand_film) * (1.0 - pool);
				NORMAL = normalize(mix(NORMAL, VIEW_MATRIX[1].xyz, pool));
			}
#endif
			ALBEDO = color;
			// The ambient floor goes in as the engine's ambient, which multiplies it by ALBEDO and by
			// the contact shadow; emitted, no contact shadow reached the ground.
			IRRADIANCE = vec4(clamp(ground_shadow_ambient, 0.0, 1.0) * floor_sky
				* scene_floor_ambient_light.rgb * mix(1.0, UNDERSTORY_FAR_AMBIENT, understory_share), 1.0);
			var_understory_share = understory_share;
			var_sand = vec3(sand_tilt, beach);
			ROUGHNESS = ground_roughness;
			SPECULAR = sand_specular;
			turf_tilt = mix(turf_tilt, felled.tilt, felled.share);
			turf_tilt = mix(turf_tilt, peat.tilt, peat.share);
			// light() reads the turf's lean, so the sun rakes it.
			NORMAL = normalize(NORMAL + (VIEW_MATRIX * vec4(turf_tilt.x, 0.0, turf_tilt.y, 0.0)).xyz);
#ifdef TERRAIN_BACKDROP
			// Flat water where the cell's ground lies under it: the wet lattice points' level about
			// the fragment above its interpolated ground (`TERRAIN-60`: the water's own rule, surface
			// above ground, so the line falls where the cell's ground meets the lake's level rather
			// than half way between a wet and a dry point; one varying and one division a fragment).
			// The real water's opaque terms as a far pixel draws them (water.gdshader), its deep
			// colour darkened by its Schlick Fresnel against the level surface; the engine's
			// sky ambient and sky reflection (IRRADIANCE and RADIANCE with alpha 0: the engine's
			// own, as the water leaves them) at water's reflectance (0.25 in Godot's encoding); the
			// roughness of its unresolved ripples at the sea state and gusts; the sky a ruffled patch
			// scatters; the moving clouds and dusk sky it reflects (`RENDER-130`, seen from far above, where the
			// whole map is cells). Left out: its screen and planar reflections, the sun glitter and
			// the waves' shading (`TERRAIN-41` D3); the bed through its last 2 % of opacity is the ground's albedo.
			float backdrop_level = var_backdrop_level / max(var_backdrop_wet, 1e-6);
			if (var_backdrop_wet > 0.0 && backdrop_level > var_height) {
				vec3 up_view = normalize((VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
				// The waves of open water, all finer than a far pixel.
				float sigma = water_wave_sigma()
					* water_ruffle(var_world_pos.xz, weather_gust(var_world_pos.xz));
				float fresnel = water_rough_fresnel(dot(up_view, normalize(-VERTEX)),
					backdrop_water_fresnel.x, sigma);
				NORMAL = up_view;
				float fresnel_mix = clamp(fresnel * backdrop_water_fresnel.y, 0.0, 1.0);
				// The bed shows through the water's last share of opacity: deep water's absorption
				// saturates, so its opacity is water.gdshader's ceiling (WATER_MAX_ALPHA).
				vec3 lake = mix(backdrop_water_color.rgb * (1.0 - fresnel_mix),
					mix(backdrop_sky_reflection.rgb, scene_sky_color.rgb, 0.65),
					clamp(sigma * WATER_RUFFLE_SCATTER, 0.0, 0.12) * (1.0 - fresnel_mix));
				ALBEDO = mix(color, lake, BACKDROP_WATER_MAX_ALPHA);
				vec3 reflected_world = normalize(
					(INV_VIEW_MATRIX * vec4(reflect(normalize(VERTEX), up_view), 0.0)).xyz);
				reflected_world.y = max(abs(reflected_world.y), 0.004);
				vec4 reflected_cloud = weather_cloud_reflected_spread(normalize(reflected_world),
					REFLECTION_SPREAD * sigma)
					* mix(1.0, WATER_ROUGH_CLOUD, smoothstep(0.01, 0.08, sigma));
				EMISSION = reflected_cloud.rgb * fresnel_mix;
				vec4 day_sky = vec4(0.0);
				// The clear sky the engine's dimmed radiance map lacks at dusk, and the blue it has too
				// much of by day (water.gdshader).
				if (max(scene_sky_state.w, scene_water_sky_grey.y) > 0.0) {
					float engine = scene_sky_gain.w
						* (0.02 + 0.98 * pow(1.0 - clamp(dot(up_view, normalize(-VERTEX)), 0.02, 1.0), 5.0));
					vec3 clear_sky = sky_atmosphere(scene_sky_view, normalize(reflected_world), weather_sun.xyz,
						scene_sky_state.x, scene_sky_gain.xyz, scene_sky_state.y, scene_sky_state.z,
						scene_sky_twilight);
					day_sky = vec4(water_day_sky(clear_sky, scene_water_sky_grey.x),
						scene_water_sky_grey.y);
					EMISSION += clear_sky * scene_sky_state.w * max(fresnel_mix - engine, 0.0)
						* (1.0 - reflected_cloud.a);
				}
				IRRADIANCE = vec4(0.0);
				RADIANCE = day_sky;
				ROUGHNESS = water_wave_roughness(sigma);
				SPECULAR = 0.25 * (1.0 - reflected_cloud.a);
				backdrop_water = 1.0;
			}
#endif
		}
	}
#ifdef TERRAIN_GRADED
	// After the grass block, so no paving value is held across it.
	PavingSample paving;
	if ((paved_surface > 0.5 && asphalt) || material_edge) {
		paving = sample_paving(
			site_asphalt_albedo_tex, site_asphalt_normal_tex, site_asphalt_roughness_tex,
			var_world_pos.xz, site_asphalt_uv_scale, site_asphalt_macro_uv_scale,
			site_asphalt_macro_influence, site_asphalt_brightness,
			site_asphalt_albedo_floor, site_asphalt_floor_influence
		);
	}
	if ((paved_surface > 0.5 && lot) || material_edge) {
#ifdef LOT_ASPHALT_NO_GRAIN
		PavingSample worn = sample_lot_asphalt(var_world_pos.xz);
#else
		PavingSample worn = sample_lot_asphalt(site_lot_grain_tex, var_world_pos.xz);
#endif
		if (lot) {
			paving = worn;
		}
	}
	if ((paved_surface > 0.5 && !asphalt && !lot && !gravel) || material_edge) {
		PavingSample concrete = sample_paving(
			site_concrete_albedo_tex, site_concrete_normal_tex, site_concrete_roughness_tex,
			var_world_pos.xz, site_concrete_uv_scale, site_concrete_macro_uv_scale,
			site_concrete_macro_influence, site_concrete_brightness,
			site_concrete_albedo_floor, site_concrete_floor_influence
		);
		if (!asphalt && !lot) {
			paving = concrete;
		}
	}
#ifdef SITE_GRAVEL
	bool gravel_read = paved_surface > 1.5;
	if (material_edge) {
		// Defined here: every lane of the quad runs this block.
		float gravel_mixed = quad_mixed(paved_surface * float(gravel));
		gravel_read = gravel_read || gravel_mixed > 0.0;
	}
	if (gravel_read) {
		// A yard on a gravel road (`RENDER-107`): the road's own gravel, the same call at the same
		// world point as road_asphalt.gdshader makes at an all-gravel junction, so no seam shows
		// between them: no wheel track, the rain's wetness, and past the grass its outer edge thins
		// into.
		vec3 gravel_albedo;
		float gravel_roughness;
		float height_m;
		vec2 micro_slope;
		float water;
		fr_gravel_surface(site_gravel_detail_tex, var_world_pos.xz, var_world_pos.xz, false, 3.5,
			clamp(weather_rain.y, 0.0, 1.0), length(fwidth(var_world_pos.xz)),
			vec4(0.0, 0.0, 0.0, FR_GRAVEL_FILL_M),
			gravel_albedo, gravel_roughness, height_m, micro_slope, water);
		vec3 relief = fr_relief_normal(var_world_pos.xz, height_m, micro_slope, water);
		if (gravel) {
			paving = PavingSample(gravel_albedo, relief * 0.5 + 0.5, gravel_roughness);
		}
	}
#endif
	if (paved_surface > 0.5) {
		// Graded frontage is paving: use the same texture, normal basis and lighting as yards.
		// On a material edge the grass block ran too: every output it wrote is set again here.
		// Gravel stays as unswept as the road's, and its wetness is its surface's own.
		if (cell_mask_here.paving.class_id != 3) {
			yard_worn(var_world_pos.xz, cell_mask_here.paving.edge_m,
				yard_soft * cell_mask_here.paving.soft_m / YARD_PAVED_THIN_M, paving.albedo, paving.normal_map);
		}
		if (!gravel) {
			sweep_paving(var_world_pos.xz, 0.45, paving.albedo, paving.roughness);
		}
		float paving_wet = gravel ? 0.0 : weather_wetness((INV_VIEW_MATRIX * vec4(NORMAL, 0.0)).y);
		weather_wet_surface(paving_wet, 0.9, paving.albedo, paving.roughness);
		IRRADIANCE = vec4(0.0);
		RADIANCE = vec4(0.0);
		EMISSION = vec3(0.0);
		TANGENT = paving_tangent(NORMAL, VIEW_MATRIX);
		BINORMAL = normalize(cross(TANGENT, NORMAL));
		ALBEDO = paving.albedo;
		NORMAL_MAP = paving.normal_map;
		ROUGHNESS = paving.roughness;
		METALLIC = 0.0;
		SPECULAR = PAVING_SPECULAR;
	}
#endif
	}
	if (vegetation_brush_enabled && (terrain_visual_debug_mode == 0 || terrain_visual_debug_mode == 15)
			&& !WATER_REFLECTION_UNDERSIDE) {
		float rim = apply_vegetation_brush(var_world_pos.xz, ALBEDO, EMISSION);
		if (terrain_visual_debug_mode == 15) {
			EMISSION = mix(EMISSION, vec3(1.6), rim);
		}
	}
	if (terrain_visual_debug_mode == 0) {
#ifdef TERRAIN_GRADED
		EMISSION += ALBEDO * (1.0 - METALLIC) * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL,
			NORMAL_MAP, NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
#else
		// The base variant writes no normal map (only the graded paving does): with the default map
		// the lamp light reads the surface normal alone and the tangent basis drops out, so passing
		// the defaults gives the same light. Reading TANGENT made Godot warn each time it bound one
		// of the base cells' tangent-less lattices (`ROAD-68-H` round 3).
		EMISSION += ALBEDO * (1.0 - METALLIC) * street_lamp_surface(VERTEX, NORMAL, vec3(0.0), vec3(0.0),
			vec3(0.5, 0.5, 1.0), 1.0, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
#endif
	}
	if (terrain_brush_enabled && terrain_visual_debug_mode == 0 && !WATER_REFLECTION_UNDERSIDE) {
		apply_terrain_brush(var_world_pos, ALBEDO, EMISSION);
	}
#ifdef TERRAIN_GRADED
	if (cut) {
		discard;
	}
#endif
}

void light() {
#ifdef TERRAIN_BACKDROP
	if (backdrop_water > 0.5) {
		// Backdrop water is lit as the real water is (`TERRAIN-41` D3): water.gdshader has no
		// light(), so the engine's own Lambert diffuse and Schlick-GGX specular at the water's
		// reflectance (standard_light.gdshaderinc's light_compute() of Godot 4.7.2 with specular
		// 0.25; the engine multiplies the diffuse by ALBEDO after light()), unshadowed
		// (shadows_disabled) and without the clouds' dimming.
		float attenuation = LIGHT_IS_DIRECTIONAL ? 1.0 : ATTENUATION;
		float n_dot_l = clamp(dot(NORMAL, LIGHT), 0.0, 1.0);
		float n_dot_v = max(dot(NORMAL, VIEW), 1e-4);
		DIFFUSE_LIGHT += LIGHT_COLOR * (n_dot_l / PI) * attenuation;
		vec3 half_vector = normalize(VIEW + LIGHT);
		float n_dot_h = clamp(dot(NORMAL, half_vector), 0.0, 1.0);
		float l_dot_h = clamp(dot(LIGHT, half_vector), 0.0, 1.0);
		float alpha_ggx = ROUGHNESS * ROUGHNESS;
		float a = n_dot_h * alpha_ggx;
		float k = alpha_ggx / (1.0 - n_dot_h * n_dot_h + a * a);
		float d = clamp(k * k / PI, 0.0, 65504.0);
		float g = clamp(0.5 / mix(2.0 * n_dot_l * n_dot_v, n_dot_l + n_dot_v, alpha_ggx), 0.0, 65504.0);
		float f0 = 0.16 * 0.25 * 0.25;
		float f90 = clamp(f0 * 50.0, 0.0, 1.0);
		float m = 1.0 - l_dot_h;
		float fresnel = f0 + (f90 - f0) * (m * m * m * m * m);
		SPECULAR_LIGHT += n_dot_l * d * fresnel * g * LIGHT_COLOR * attenuation * SPECULAR_AMOUNT;
	} else {
#endif
	// Clouds dim the sun only; the moon and every other light pass untouched.
	float cloud = LIGHT_IS_DIRECTIONAL ? var_cloud_sun : 1.0;
	// Local lights (street lamps) light the ground physically: Lambert with their own distance and
	// cone falloff. The ground-shadow model below is for the sun and moon only: its visibility
	// floor would add a share of every local light to each cluster cell the light touches, which
	// drew the clustered-lighting grid as blocks on the grass.
	if (paved_surface > 0.5 || !LIGHT_IS_DIRECTIONAL) {
		DIFFUSE_LIGHT += paving_diffuse(NORMAL, LIGHT, LIGHT_COLOR, ATTENUATION) * cloud;
#ifdef TERRAIN_GRADED
		if (paved_surface > 1.5) {
			// The road materials' sheen, on the gravel beside them.
			SPECULAR_LIGHT += fr_sun_specular(NORMAL, LIGHT, VIEW, ROUGHNESS, LIGHT_COLOR,
				ATTENUATION * cloud) * SPECULAR_AMOUNT;
		}
#endif
	} else if (terrain_visual_debug_mode == 0 || terrain_visual_debug_mode == 10) {
		float sun_strength = ground_shadow_sun_strength;
		if (terrain_visual_debug_mode == 10) {
			sun_strength = 1.0;
		}
		float facing = clamp(dot(NORMAL, LIGHT), 0.0, 1.0);
		float soft_facing = ground_sun_facing(facing, LIGHT, INV_VIEW_MATRIX);
		// The ground's soft facing keeps 0.82 of the light at any height, which reads the board
		// at dusk. The floor's plants take Lambert's, so a low sun or moon all but leaves them,
		// and the far floor drew a closed stand 1.9-2.7x the near one at dusk and dawn. Its
		// share takes Lambert, matched to the soft facing at the 42 degree stop the far floor's
		// lift was fitted at (RENDER-88).
		soft_facing = mix(soft_facing, facing * (mix(0.82, 1.0, sin(radians(42.0))) / sin(radians(42.0))),
			var_understory_share);
		// Sand is bare, so its dents (VEG-58) take the sun as they face it, about the flat sand's
		// own light: soft at noon, raking when the sun is low.
		float sand_lean = dot(var_sand.xy, (INV_VIEW_MATRIX * vec4(LIGHT, 0.0)).xz);
		soft_facing *= clamp(1.0 + 1.4 * sand_lean / max(facing - sand_lean, 0.30), 0.0, 2.2);
		// The ground's own albedo is counted twice, here and by the engine, which doubles its hue:
		// sand turned orange in a low sun. It takes its brightness here and its hue once.
		vec3 ground_tone = mix(ALBEDO, vec3(dot(ALBEDO, vec3(0.2126, 0.7152, 0.0722))), var_sand.z);
		DIFFUSE_LIGHT += ground_sun_diffuse(ground_tone, LIGHT_COLOR, sun_strength,
			ground_shadow_min_visibility, ATTENUATION, soft_facing, cloud);
	}
#ifdef TERRAIN_BACKDROP
	}
#endif
}
