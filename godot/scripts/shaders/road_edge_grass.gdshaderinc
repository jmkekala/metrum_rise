// SPDX-License-Identifier: GPL-3.0-or-later

// The grass that creeps over the outer edge of a walkway's or sidewalk's paving (`RENDER-106`), in the
// colour and the light of the verge beside it (`RENDER-147`): the ground's own turf code
// (ground_grass.gdshaderinc) and its sun and sky (terrain_relief_light.gdshaderinc). Include
// road_surface_finnish.gdshaderinc first. Used by road_path.gdshader and, at the lots' mouths,
// kerb_stone.gdshaderinc; fragment() sets `road_edge_turf`, light() reads it.
#if CURRENT_RENDERER != RENDERER_COMPATIBILITY
#define GRASS_BAKED_WORLD_NOISE
#endif
#include "res://scripts/shaders/ground_grass.gdshaderinc"
#include "res://scripts/shaders/terrain_relief_light.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"

global uniform vec4 scene_floor_ambient_light : source_color;
uniform float ground_shadow_ambient = 0.64;
uniform float ground_shadow_sun_strength = 0.36;
uniform float ground_shadow_min_visibility = 0.10;

// The care every road's verge has unless the player painted a lawn over it: VERGE in grass.rs, 106 of
// 255. The painted care lies in each terrain patch's own texture, which these materials do not read.
const float FR_VERGE_CARE = 0.42;

// The grass's colour and its share of the fragment, for light().
varying vec4 road_edge_turf;

// The verge's turf at a point, as terrain_surface.gdshaderinc makes it on flat open ground, with the
// tufts and pebbles that ragged the edge. No derivative, so a branch may call it.
vec3 fr_edge_turf(vec3 position, float distance_m, float footprint_m, float tufts, float pebble, float grain) {
	float tuft;
	float bank;
	float fullness = grass_fullness(position.xz, tuft, bank);
	vec3 color = terrain_surface_color(position.y, macro_variation(position.xz), 0.0);
	color = apply_natural_land_variation(color, position.xz, 0.0, 0.0, 0.0, 0.0, 0.0);
	color = apply_grass_detail(color, position, 1.0, footprint_m);
	vec2 tilt;
	color = apply_grass_turf(color, position, 1.0, distance_m, 1.0, footprint_m, tilt);
	color = cared_turf(color, vec4(FR_VERGE_CARE, 0.0, fullness, 0.0), 0.0, distance_m);
	color *= mix(1.0, mown_pattern(position.xz, FR_VERGE_CARE, fullness, max(log2(max(distance_m, 1.0) * 0.06), 0.0)),
		1.0 - smoothstep(260.0, 420.0, distance_m));
	color *= mix(vec3(1.0), mix(hillshade_shadow_tint, hillshade_light_tint, hillshade_mask(vec3(0.0, 1.0, 0.0))),
		hillshade_strength);
	return color * fr_turf_mottle(tufts, pebble, grain);
}

// The grass over the outer `thin_m` of a walkway's or sidewalk's own look, `inset_m` in from its
// outer edge. Returns road_edge_turf's value. Paving without grass costs no texture read, and past the
// last fleck one comparison; no derivative anywhere.
vec4 fr_walk_edge(vec3 position, float distance_m, float inset_m, float thin_m, float grain, float footprint_m,
		inout vec3 albedo, inout vec3 normal_map, inout float roughness) {
	float aa = max(0.002, min(footprint_m * 0.5, 0.10));
	float soft = aa / thin_m;
	float cover = inset_m / thin_m;
	if (cover >= 1.07 + soft) {
		return vec4(0.0);
	}
	float pebble = fr_pebbles(position.xz, aa);
	float tufts = fr_tufts(position.xz, aa);
	float grass = fr_edge_grass(position.xz, tufts, pebble, cover, soft);
	if (grass <= 0.0) {
		return vec4(0.0);
	}
	vec3 turf = fr_edge_turf(position, distance_m, footprint_m, tufts, pebble, grain);
	float turf_roughness = 1.0;
	weather_wet_surface(weather_wetness(1.0), 1.0, turf, turf_roughness);
	albedo = mix(albedo, turf, grass);
	normal_map = mix(normal_map, vec3(0.5, 0.5, 1.0), 0.6 * grass);
	roughness = mix(roughness, turf_roughness, grass);
	return vec4(turf, grass);
}

// The grass share's sky light in place of the engine's, as the ground takes it: fragment() sets
// IRRADIANCE to this and RADIANCE to black at the same share.
vec4 fr_edge_irradiance(float grass) {
	return vec4(clamp(ground_shadow_ambient, 0.0, 1.0) * scene_floor_ambient_light.rgb, grass);
}

// The sun or moon on the fragment, from `paving`, the light its paving takes. The engine multiplies the
// result by ALBEDO, so each part of the mix is weighed by its share of that colour: light on grass and
// on paving then add up as they would side by side.
vec3 fr_edge_sun_diffuse(vec3 paving, vec3 albedo, vec3 normal, vec3 light_view, vec3 light_color,
		float attenuation, float cloud, mat4 inv_view) {
	float facing = clamp(dot(normal, light_view), 0.0, 1.0);
	vec3 ground = ground_sun_diffuse(road_edge_turf.rgb, light_color, ground_shadow_sun_strength,
		ground_shadow_min_visibility, attenuation, ground_sun_facing(facing, light_view, inv_view), cloud);
	return mix(paving, ground, road_edge_turf.a * road_edge_turf.rgb / max(albedo, vec3(1e-5)));
}
