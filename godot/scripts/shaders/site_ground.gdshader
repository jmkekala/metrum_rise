shader_type spatial;
render_mode cull_disabled;

// As in terrain, the day cycle scales the authored ambient floor, here the growing ground's: a
// lawn keeps the night of the meadow around it. IRRADIANCE suppresses the environment's ambient
// term without preventing window light spill (SSIL).
global uniform vec4 scene_floor_ambient_light : source_color;
uniform float ground_shadow_ambient = 0.64;
uniform float ground_shadow_sun_strength = 0.36;
uniform float ground_shadow_min_visibility = 0.10;

varying vec3 world_pos;
varying vec3 world_normal;
// Share of direct sunlight the clouds let through, from fragment() to light().
varying float cloud_sun;

#include "res://scripts/shaders/ground_grass.gdshaderinc"
#include "res://scripts/shaders/weather_clouds.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"
#include "res://scripts/shaders/terrain_relief_light.gdshaderinc"
#include "res://scripts/shaders/ground_paving.gdshaderinc"

void vertex() {
	world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	world_normal = normalize((MODEL_MATRIX * vec4(NORMAL, 0.0)).xyz);
}

#include "res://scripts/shaders/street_lamp_light.gdshaderinc"
#include "res://scripts/shaders/vegetation_brush.gdshaderinc"
#include "res://scripts/shaders/terrain_brush.gdshaderinc"

void fragment() {
	cloud_sun = weather_cloud_sun(world_pos);
	IRRADIANCE = vec4(clamp(ground_shadow_ambient, 0.0, 1.0) * scene_floor_ambient_light.rgb, 1.0);
	RADIANCE = vec4(0.0, 0.0, 0.0, 1.0);
	float macro_mask = macro_variation(world_pos.xz);
	vec3 color = terrain_surface_color(world_pos.y, macro_mask, 0.0);
	color = apply_natural_land_variation(color, world_pos.xz, 0.0, 0.0, 0.0, 0.0, 0.0);
	color = apply_grass_detail(color, world_pos, 1.0);
	// The terrain's turf (`VEG-38`), its sward's shade included, so the lawn matches open ground.
	vec2 turf_tilt;
	color = apply_grass_turf(color, world_pos, 1.0, length(CAMERA_POSITION_WORLD - world_pos), 1.0,
		turf_tilt);
	// The uncut meadow's tussocks: no care field is bound here (grass_growth's one-texel case).
	float tall_shade;
	vec4 growth = grass_growth(world_pos.xz, vec2(0.0), vec2(1.0), weather_sun.xyz, tall_shade);
	color = cared_turf(color, growth, tall_shade, length(CAMERA_POSITION_WORLD - world_pos));

	float shade = hillshade_mask(normalize(world_normal));
	vec3 hillshade_tint = mix(hillshade_shadow_tint, hillshade_light_tint, shade);
	color *= mix(vec3(1.0), hillshade_tint, hillshade_strength);

	// No night desaturation, as on the ground around it (terrain_surface.gdshaderinc).
	// Wet as the terrain around it is, before the ambient floor is emitted from it.
	float site_roughness = 0.96;
	weather_wet_surface(weather_wetness(normalize(world_normal).y), 1.0, color, site_roughness);
	ALBEDO = color;
	ROUGHNESS = site_roughness;
	SPECULAR = 0.08;
	NORMAL = normalize(NORMAL + (VIEW_MATRIX * vec4(turf_tilt.x, 0.0, turf_tilt.y, 0.0)).xyz);
	if (vegetation_brush_enabled) {
		apply_vegetation_brush(world_pos.xz, ALBEDO, EMISSION);
	}

	if (terrain_brush_enabled) {
		apply_terrain_brush(world_pos, ALBEDO, EMISSION);
	}
	EMISSION += ALBEDO * (1.0 - METALLIC) * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL,
		NORMAL_MAP, NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
}

void light() {
	// The shadow visibility floor belongs to sun/moon light only. Local lights must retain
	// their distance/cone/projector attenuation, including zero outside a headlight beam.
	if (!LIGHT_IS_DIRECTIONAL) {
		DIFFUSE_LIGHT += paving_diffuse(NORMAL, LIGHT, LIGHT_COLOR, ATTENUATION);
	} else {
		float shadow_visibility = mix(
			clamp(ground_shadow_min_visibility, 0.0, 1.0),
			1.0,
			clamp(ATTENUATION, 0.0, 1.0)
		);
		float facing = clamp(dot(NORMAL, LIGHT), 0.0, 1.0);
		float soft_facing = terrain_relief_facing(mix(0.82, 1.0, facing), facing, LIGHT, INV_VIEW_MATRIX);
		// Clouds dim the sun only.
		DIFFUSE_LIGHT += ALBEDO
			* LIGHT_COLOR
			* ground_shadow_sun_strength
			* shadow_visibility
			* soft_facing
			* cloud_sun;
	}
}
