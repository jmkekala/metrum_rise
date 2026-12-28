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
#ifdef WINDOW_ROOMS
#include "res://scripts/shaders/window_rooms.gdshaderinc"
// Linear light of the mask that is glass all over: the masks paint it unevenly, grey on black.
const float GLASS_MASK = 0.05;
const float GLASS_ROUGHNESS = 0.08;
#endif
// After the material uniforms: its light() reads `specular`.
#define STANDARD_LIGHT_DIFFUSE_BURLEY
#ifdef WINDOW_FLOOR_FADE
#define STANDARD_LIGHT_BACKLIGHT
#endif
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
#ifdef WINDOW_FLOOR_FADE
// The forest floor's opaque plants (window_materials.gd `create`'s `floor_fade`), which also
// carry the brush footprint the ground under them draws.
#include "res://scripts/shaders/floor_fade.gdshaderinc"
#include "res://scripts/shaders/terrain_brush.gdshaderinc"
#include "res://scripts/shaders/vegetation_brush.gdshaderinc"
#include "res://scripts/shaders/vegetation_wind.gdshaderinc"
#include "res://scripts/shaders/driven_press.gdshaderinc"
// An upright floor plant's height in its model's metres, set per draw (understory_floor.gd
// _finish): above 0 it bends in the wind as the grass does (floor_wind_bend); rocks, mats and
// the floating lilies keep 0 and hold still.
instance uniform float floor_sway_height_m = 0.0;
// A plant of the lake's beds, which no crown shades: under a cloud it takes the ground's ambient,
// as the grass does (scatter_plant.gdshaderinc open_sky).
instance uniform bool floor_open_sky = false;
uniform float ground_shadow_ambient = 0.5;
// How much of a tree leaf's transmission (vegetation_backlight) a water plant's blade has.
const float WATER_PLANT_TRANSMISSION = 3.0;
global uniform vec4 scene_floor_ambient_light : source_color;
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
// Distant hedge runs (window_materials.gd `create`'s `follows_ground`, `TERRAIN-74`) and the
// forest floor's models and duff sheets (`TERRAIN-105`).
#if defined(WINDOW_FOLLOWS_GROUND) || defined(WINDOW_FLOOR_FADE)
#include "res://scripts/shaders/terrain_stroke_change.gdshaderinc"
#endif

#ifdef SITE_WALL
varying float above_cut;
#endif
#ifdef SITE_SAND
varying vec2 yard;
varying flat float progress;
float sand_noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = smoothstep(vec2(0.0), vec2(1.0), fract(p));
	vec4 n = dot(i, vec2(1.0, 157.0)) + vec4(0.0, 1.0, 157.0, 158.0);
	vec4 r = fract(sin(n) * 43758.5453);
	return mix(mix(r.x, r.y, f.x), mix(r.z, r.w, f.x), f.y);
}
#endif

void vertex() {
#ifdef SITE_WALL
	above_cut = (MODEL_MATRIX * vec4(VERTEX, 1.0)).y - INSTANCE_CUSTOM.w;
#endif
#ifdef SITE_SAND
	yard = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xz;
	progress = INSTANCE_CUSTOM.x;
#endif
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
#ifdef WINDOW_FLOOR_FADE
	if (floor_sway_height_m > 0.0) {
		// The bend in world metres, back to the plant's frame: its basis is a turn and a uniform
		// scale `s`, whose inverse is its transpose over s squared. The gate measures to the main
		// camera, so a shadow pass bends the plant as the view does.
		float scale = length(MODEL_MATRIX[1].xyz);
		vec3 bend = floor_wind_bend(MODEL_MATRIX[3].xyz, VERTEX.y * scale, floor_sway_height_m * scale,
			distance(MODEL_MATRIX[3].xyz, MAIN_CAM_INV_VIEW_MATRIX[3].xyz), VIEWPORT_SIZE);
		if (floor_open_sky) {
			// Reeds and their like give way to whoever is driven through them.
			float still;
			vec3 pushed = driven_reed((MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz, VERTEX.y * scale,
				floor_sway_height_m * scale, still);
			bend = bend * still + pushed;
		}
		VERTEX += transpose(mat3(MODEL_MATRIX)) * bend / (scale * scale);
	} else if (floor_open_sky) {
		// The floating lilies.
		vec3 pad = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
		vec3 moved = vec3(0.0);
		if (rotor_wind.w > 0.0) {
			moved = rotor_wind_float(pad);
		}
		if (driven_reach.y > 0.0 || water_wake_bounds.z > 0.0) {
			moved += driven_pad(pad, MODEL_MATRIX[3].xz);
		}
		VERTEX += inverse(mat3(MODEL_MATRIX)) * moved;
	}
	// The floor stands on the ground as terrain strokes leave it (`TERRAIN-105`): a sheet left at
	// its built height hangs over lowered ground and hides the plants that went down with it. Water
	// level does not follow the bed, so the floating lilies stay (open sky, no sway).
#ifdef FLOOR_DUFF
	// The sheet's vertices are in world metres.
	VERTEX.y += terrain_stroke_change_since(VERTEX.xz, floor_strokes);
#else
	if (!floor_open_sky || floor_sway_height_m > 0.0) {
		float floor_lift = terrain_stroke_change_since(MODEL_MATRIX[3].xz, floor_strokes);
		if (floor_lift != 0.0) {
			VERTEX += inverse(mat3(MODEL_MATRIX)) * vec3(0.0, floor_lift, 0.0);
		}
	}
#endif
	// Past the floor's ring: every triangle collapses to the origin and rasterizes nothing.
	if (!floor_fade_keeps(MODEL_MATRIX[3].xyz, MAIN_CAM_INV_VIEW_MATRIX[3].xyz)) {
		VERTEX = vec3(0.0);
	}
#endif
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
#ifdef SITE_WALL
	// A lamp part on a construction site, whose instance data is its cut: dark, as no head lights
	// the ground.
	window_radiance = vec3(0.0);
#elif !defined(WINDOW_TIER_BAND)
	// A building's lamp part (building_lods.gd, `PARCEL-101`): dark with its building's windows
	// while it is built (profile 0, window_lighting.rs), when no head lights the ground.
	window_radiance *= step(0.5, INSTANCE_CUSTOM.w);
#endif
#elif defined(WINDOW_EMISSION)
	vec4 schedule = window_preview ? window_preview_schedule : INSTANCE_CUSTOM;
#ifdef SITE_WALL
	schedule.w = schedule.y < 0.0 ? 3.0 : (schedule.x < 0.0 ? 2.0 : 1.0);
	schedule.xy = abs(schedule.xy);
#endif
	vec2 clock = window_preview ? window_preview_clock : scene_window_clock;
	// Saved identity already determines these schedule values. Reuse them for cosmetic
	// variation: no time/position dependence, extra instance data or material variants.
	float brightness = mix(0.85, 1.15, fract(schedule.x * 13.37 + schedule.y * 7.13));
	float warmth = fract(schedule.y * 5.17 + schedule.z * 11.73);
	vec3 tint = window_tint * mix(vec3(1.0, 0.90, 0.82), vec3(1.0, 1.10, 1.18), warmth);
#ifdef WINDOW_ROOMS
	room_at = VERTEX;
	room_eye = (inverse(MODEL_MATRIX) * vec4(CAMERA_POSITION_WORLD, 1.0)).xyz;
	room_facing = NORMAL;
	room_window = CUSTOM0;
	room_schedule = schedule;
	room_clock = clock;
	// What is no window, a sign or a lamp at the door, keeps a workplace that closes lit as a business.
	schedule.w = min(schedule.w, 3.0);
#endif
	window_radiance = tint * window_strength * brightness * window_activity(schedule, clock.x, clock.y);
#endif
}

#define SCENE_WINDOW_CLOCK_DECLARED
#include "res://scripts/shaders/street_lamp_light.gdshaderinc"

void fragment() {
#ifdef SITE_WALL
	if (above_cut > 0.0) { discard; }
#endif
#ifdef SITE_SAND
	float patches = 0.55 * sand_noise(yard * 0.32) + 0.3 * sand_noise(yard * 1.35)
		+ 0.15 * sand_noise(yard * 11.0);
	if (patches < (progress - 0.90) * 10.0) { discard; }
#endif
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
#ifdef SITE_SAND
	ALBEDO *= 0.52 + patches * 0.6 + sand_noise(yard * 5.0) * 0.42;
#endif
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
	vec3 mask = texture(texture_emission, emission_uv2 ? UV2 : UV).rgb;
	EMISSION = mask * window_radiance;
#ifdef WINDOW_ROOMS
	// Glass is grey in the mask. A sign or a lamp has a colour and shines as it is painted, and so
	// does a skylight, which has no room behind it.
	float most = max(mask.r, max(mask.g, mask.b));
	float glass = clamp(most / GLASS_MASK, 0.0, 1.0)
		* step(most - min(mask.r, min(mask.g, mask.b)), most * 0.12) * step(abs(room_facing.y), 0.5);
	if (glass > 0.01) {
		vec3 day;
		vec2 tilt;
		vec3 room = window_room(window_tint, window_strength / 3.0, day, tilt);
		EMISSION = mix(EMISSION, room, glass);
		ALBEDO = mix(ALBEDO, day, glass);
		ROUGHNESS = mix(ROUGHNESS, GLASS_ROUGHNESS, glass);
		METALLIC *= 1.0 - glass;
		// Two panes reflect twice what one surface does.
		SPECULAR = mix(SPECULAR, 0.65, glass);
		NORMAL = normalize(NORMAL + (TANGENT * tilt.x + BINORMAL * tilt.y) * 0.03 * glass);
	}
#endif
#endif
#ifdef SITE_WALL
	if (!FRONT_FACING) {
#ifndef WINDOW_TWO_SIDED
		NORMAL = -NORMAL;
#endif
		ALBEDO = vec3(0.36, 0.35, 0.33);
		METALLIC = 0.0;
		ROUGHNESS = 0.92;
		EMISSION = vec3(0.0);
#ifdef WINDOW_NORMAL
		NORMAL_MAP_DEPTH = 0.0;
#endif
#ifdef WINDOW_ALPHA
		ALPHA = 1.0;
#endif
	}
#endif
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
#ifdef WINDOW_FLOOR_FADE
	BACKLIGHT = vec3(0.0);
	if (floor_open_sky) {
		// Blades standing in open water let the sun through; the opaque floor under crowns does not.
		BACKLIGHT = vegetation_backlight(base.rgb) * WATER_PLANT_TRANSMISSION;
		IRRADIANCE = vec4(ground_shadow_ambient * scene_floor_ambient_light.rgb, 1.0 - standard_light_cloud_sun);
	}
#endif
	if (!window_preview) {
		EMISSION += ALBEDO * (1.0 - METALLIC) * mix(1.0, AO, AO_LIGHT_AFFECT) * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL,
			NORMAL_MAP, NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
	}
#ifdef WINDOW_FLOOR_FADE
	if (vegetation_brush_enabled) {
		apply_vegetation_brush((INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xz, ALBEDO, EMISSION);
	}
	if (terrain_brush_enabled) {
		apply_terrain_brush((INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz, ALBEDO, EMISSION);
	}
#endif
}
