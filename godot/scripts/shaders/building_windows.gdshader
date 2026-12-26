shader_type spatial;
render_mode blend_mix, depth_draw_opaque, cull_back, diffuse_burley, specular_schlick_ggx;

#include "res://scripts/shaders/window_schedule.gdshaderinc"
global uniform vec2 scene_window_clock; // hour, true solar elevation (including moonlit hours)
uniform bool window_preview = false;
uniform vec2 window_preview_clock = vec2(12.0, 45.0);
uniform vec4 window_preview_schedule = vec4(4.0, 24.5, 6.0, 1.0);
uniform float window_strength = 3.0;
uniform vec3 window_tint = vec3(1.0, 0.76, 0.52);

uniform vec4 albedo : source_color = vec4(1.0);
uniform sampler2D texture_albedo : source_color, hint_default_white, filter_linear_mipmap;
uniform sampler2D texture_emission : source_color, hint_default_black, filter_linear_mipmap;
uniform sampler2D texture_normal : hint_normal, filter_linear_mipmap;
uniform sampler2D texture_roughness : hint_default_white, filter_linear_mipmap;
uniform sampler2D texture_metallic : hint_default_white, filter_linear_mipmap;
uniform sampler2D texture_ao : hint_default_white, filter_linear_mipmap;
uniform vec4 roughness_channel = vec4(1.0, 0.0, 0.0, 0.0);
uniform vec4 metallic_channel = vec4(1.0, 0.0, 0.0, 0.0);
uniform vec4 ao_channel = vec4(1.0, 0.0, 0.0, 0.0);
uniform float roughness = 1.0;
uniform float metallic = 0.0;
uniform float specular = 0.5;
uniform float normal_scale = 1.0;
uniform float ao_light_affect = 0.0;
uniform float alpha_scissor = 0.5;
uniform vec3 uv1_scale = vec3(1.0);
uniform vec3 uv1_offset = vec3(0.0);
uniform vec3 uv2_scale = vec3(1.0);
uniform vec3 uv2_offset = vec3(0.0);
uniform bool emission_uv2 = false;
uniform bool ao_uv2 = false;
varying vec3 window_radiance;
// After the material uniforms: its light() reads `specular`.
#define STANDARD_LIGHT_DIFFUSE_BURLEY
#include "res://scripts/shaders/standard_light.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"
#include "res://scripts/shaders/water_reflection.gdshaderinc"
// Set only on the water reflection's instances (water_reflection_sources.gd), so the main view
// and previews share the material unchanged.
instance uniform bool water_reflection_proxy = false;
#ifdef AGENT_DRAW_FADE
// Cars only, moving and parked (window_materials.gd `create`'s `draw_fade_m`): their draw
// distance fade band from the camera, metres.
#include "res://scripts/shaders/agent_draw_fade.gdshaderinc"
uniform vec2 draw_fade_m = vec2(1.0e9, 2.0e9);
varying flat float draw_fade;
#endif
// A fence piece's tier only (window_materials.gd `create`'s `tier_band_m`, `PARCEL-13` round
// P13w): the fence layer writes a chunk's pieces to every tier's batch, and each tier keeps the
// pieces whose own distance from the main camera lies in its band, `[x, y)`, as the parked cars'
// tiers do (`RENDER-69`).
#ifdef WINDOW_TIER_BAND
uniform vec2 tier_band_m = vec2(0.0, 1.0e30);
#endif
// The chain link's far coverage only (window_materials.gd `create`'s `screen_door`, `PARCEL-13`
// round P13w, from the manifest's `[prop.line.cutout]`): `x` the tile's coverage at mip 0, `y` the
// texels one diamond spans. The threshold is the agents' screen-space dither.
#ifdef WINDOW_SCREEN_DOOR
uniform vec2 cutout_facts = vec2(0.18, 32.0);
#ifndef AGENT_DRAW_FADE
#include "res://scripts/shaders/agent_draw_fade.gdshaderinc"
#endif
#endif
// Distant hedge runs only (window_materials.gd `create`'s `follows_ground`, `TERRAIN-74`).
#ifdef WINDOW_FOLLOWS_GROUND
#include "res://scripts/shaders/terrain_stroke_change.gdshaderinc"
#endif

void vertex() {
#ifdef WINDOW_FOLLOWS_GROUND
	// A distant hedge run stands on a held terrain stroke's live ground (`TERRAIN-74`).
	float stroke_lift = terrain_stroke_change_at(MODEL_MATRIX[3].xz);
	if (stroke_lift != 0.0) {
		VERTEX += inverse(mat3(MODEL_MATRIX)) * vec3(0.0, stroke_lift, 0.0);
	}
#endif
	// A reflection instance lifts whatever lies below its mirror's water plane onto the plane,
	// so a shore building's foundation never stands in the mirror under the water. Per vertex
	// and only for those instances: a fragment discard cost the main view's buildings 0.3-0.4 ms.
	if (water_reflection_proxy) {
		vec3 world = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
		float plane = water_reflection_mirror_plane(CAMERA_VISIBLE_LAYERS);
		if (world.y < plane) {
			world.y = plane;
			VERTEX = (inverse(MODEL_MATRIX) * vec4(world, 1.0)).xyz;
		}
	}
#ifdef WINDOW_TIER_BAND
	// Another tier's piece (the main camera's distance, so the shadow passes keep the tier the
	// main view draws): every triangle collapses to the origin and rasterizes nothing.
	float tier_eye = distance(MODEL_MATRIX[3].xyz, MAIN_CAM_INV_VIEW_MATRIX[3].xyz);
	if (tier_eye < tier_band_m.x || tier_eye >= tier_band_m.y) {
		VERTEX = vec3(0.0);
	}
#endif
#ifdef AGENT_DRAW_FADE
	draw_fade = agent_draw_fade(MODEL_MATRIX, MAIN_CAM_INV_VIEW_MATRIX, draw_fade_m);
	// Faded out: every triangle collapses to the origin and rasterizes nothing.
	if (draw_fade <= 0.0) {
		VERTEX = vec3(0.0);
	}
#endif
	UV = UV * uv1_scale.xy + uv1_offset.xy;
	UV2 = UV2 * uv2_scale.xy + uv2_offset.xy;
#ifdef WINDOW_LAMP_LENS
	// A lot lamp's lens (window_materials.gd `create`'s `lamp_lens`, `PARCEL-94`): the street
	// lamps' luminance and night factor (street_light.gdshader), the colour the mask's own.
	window_radiance = vec3(4.0 * smoothstep(4.0, -2.0, scene_window_clock.y));
#ifndef WINDOW_TIER_BAND
	// A building's lamp part (building_lods.gd, `PARCEL-101`): dark with its building's windows
	// while it is built (profile 0, window_lighting.rs), when no head lights the ground.
	window_radiance *= step(0.5, INSTANCE_CUSTOM.w);
#endif
#elif defined(WINDOW_EMISSION)
	vec4 schedule = window_preview ? window_preview_schedule : INSTANCE_CUSTOM;
	vec2 clock = window_preview ? window_preview_clock : scene_window_clock;
	// Saved identity already determines these schedule values. Reuse them for cosmetic
	// variation: no time/position dependence, extra instance data or material variants.
	float brightness = mix(0.85, 1.15, fract(schedule.x * 13.37 + schedule.y * 7.13));
	float warmth = fract(schedule.y * 5.17 + schedule.z * 11.73);
	vec3 tint = window_tint * mix(vec3(1.0, 0.90, 0.82), vec3(1.0, 1.10, 1.18), warmth);
	window_radiance = tint * window_strength * brightness * window_activity(schedule, clock.x, clock.y);
#endif
}

#define SCENE_WINDOW_CLOCK_DECLARED
#include "res://scripts/shaders/street_lamp_light.gdshaderinc"

void fragment() {
#ifdef AGENT_DRAW_FADE
	if (agent_draw_dropped(draw_fade, FRAGCOORD.xy)) {
		discard;
	}
#endif
	vec4 base = albedo * texture(texture_albedo, UV);
#ifdef WINDOW_VERTEX_COLOR
	base *= COLOR;
#endif
	ALBEDO = base.rgb;
	METALLIC = metallic * dot(texture(texture_metallic, UV), metallic_channel);
	ROUGHNESS = roughness * dot(texture(texture_roughness, UV), roughness_channel);
	SPECULAR = specular;
	// Rain wets roads, roofs and walls; metal sheds it rather than soaking it up.
	vec3 surface_albedo = ALBEDO;
	float surface_roughness = ROUGHNESS;
	weather_wet_surface(weather_wetness((INV_VIEW_MATRIX * vec4(NORMAL, 0.0)).y),
		0.8 * (1.0 - METALLIC), surface_albedo, surface_roughness);
	ALBEDO = surface_albedo;
	ROUGHNESS = surface_roughness;
#ifdef WINDOW_NORMAL
	NORMAL_MAP = texture(texture_normal, UV).rgb;
	NORMAL_MAP_DEPTH = normal_scale;
#endif
#ifdef WINDOW_AO
	AO = dot(texture(texture_ao, ao_uv2 ? UV2 : UV), ao_channel);
	AO_LIGHT_AFFECT = ao_light_affect;
#endif
#ifdef WINDOW_TWO_SIDED
	if (!FRONT_FACING) { NORMAL = -NORMAL; }
#endif
#ifdef WINDOW_ALPHA
	ALPHA = base.a;
#endif
#ifdef WINDOW_CUTOUT
	ALPHA_SCISSOR_THRESHOLD = alpha_scissor;
#endif
#ifdef WINDOW_SCREEN_DOOR
	// The chain link at every distance (`PARCEL-13` round P13w). Mip filtering averages a wire's
	// alpha with the holes round it, so beyond about 25 m the alpha test cut it all away. Where a
	// pixel spans more than a texel (`rho`, texels a pixel, in this pass's own pixels: the main
	// view's or a shadow map's), the pixel is kept where its filtered alpha exceeds a stable
	// screen-space threshold: the kept share is the mean alpha, the tile's coverage, at every mip.
	// Once a diamond spans under a pixel the threshold meets the tile's coverage itself, a steady
	// screen-door veil that no longer follows the texture under a moving camera. Nearer, the
	// alpha test as authored.
	vec2 cutout_texels = UV * vec2(textureSize(texture_albedo, 0));
	float rho = max(length(dFdx(cutout_texels)), length(dFdy(cutout_texels)));
	if (rho > 1.0) {
		float level = rho >= cutout_facts.y ? cutout_facts.x : base.a;
		ALPHA = agent_draw_dropped(level, FRAGCOORD.xy) ? 0.0 : 1.0;
	}
#endif
#ifdef WINDOW_HASH
	ALPHA_HASH_SCALE = 1.0;
#endif
#ifdef WINDOW_EMISSION
	EMISSION = texture(texture_emission, emission_uv2 ? UV2 : UV).rgb * window_radiance;
#endif
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	if (!window_preview) {
		EMISSION += ALBEDO * (1.0 - METALLIC) * mix(1.0, AO, AO_LIGHT_AFFECT) * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL,
			NORMAL_MAP, NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
	}
}
