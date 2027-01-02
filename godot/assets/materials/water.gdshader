shader_type spatial;
render_mode shadows_disabled, cull_disabled;

#include "res://scripts/shaders/weather_clouds.gdshaderinc"
#include "res://scripts/shaders/weather_cloud_soft.gdshaderinc"
#include "res://scripts/shaders/weather_wind.gdshaderinc"
#include "res://scripts/shaders/night_sky.gdshaderinc"
#include "res://scripts/shaders/sky_atmosphere.gdshaderinc"
#include "res://scripts/shaders/water_reflection.gdshaderinc"
#include "res://scripts/shaders/water_waves.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"
#include "res://scripts/shaders/rotor_wind.gdshaderinc"

uniform sampler2D heightmap : repeat_disable, filter_linear; // Heights in metres.
// Debug view 3 shades terrain height in grey over a ramp of this many metres.
const float DEBUG_HEIGHT_RAMP_M = 20.0;
uniform sampler2D watermap : repeat_disable, filter_linear;
uniform sampler2D screen_texture : hint_screen_texture, repeat_disable, filter_linear_mipmap;
uniform sampler2D depth_texture : hint_depth_texture, repeat_disable, filter_nearest;
uniform vec4 shallow_water_color : source_color = vec4(0.135, 0.125, 0.085, 0.40);
uniform vec4 deep_water_color : source_color = vec4(0.018, 0.09, 0.18, 0.90);
uniform vec4 foam_color : source_color = vec4(0.76, 0.91, 0.96, 0.82);
uniform vec4 sky_reflection_color : source_color = vec4(0.38, 0.56, 0.72, 1.0);
uniform float shore_softness_m = 0.26;
uniform float shore_foam_band_m = 0.18;
uniform float water_deep_color_depth_m = 3.5;
uniform float water_visibility_m = 1.2;
uniform float water_fresnel_strength = 0.46;
uniform float water_fresnel_power = 2.8;
uniform float water_ripple_strength = 1.0;
uniform float water_sun_glitter_strength = 0.38;
uniform float water_refraction_strength = 0.010;
uniform float water_refraction_mix = 0.13;
// How strongly the sun shines through the waves, 0 none.
uniform float water_crest_light = 0.0;
const vec3 WATER_CREST_COLOR = vec3(0.05, 0.22, 0.15);
uniform float water_surface_smoothing = 0.94;
uniform float water_surface_blend_radius_texels = 1.0;
// Shares the terrain view selector; the console switches both with one global.
global uniform int terrain_visual_debug_mode;
global uniform vec3 scene_sun_direction;
global uniform vec4 scene_sun_color : source_color;
global uniform vec4 scene_sky_color : source_color;
// The clear sky as the sky shader draws it (`_apply_water_sky` in scene_lighting.gd).
global uniform sampler2D scene_sky_view : filter_linear, repeat_disable;
// x: solar slice. y: saturation. z: haze. w: share of the low sun's correction, 0 by day and night.
global uniform vec4 scene_sky_state;
// xyz: gain. w: share of the visible sky the radiance map keeps.
global uniform vec4 scene_sky_gain;
global uniform vec3 scene_sky_twilight;
global uniform vec2 scene_water_sky_grey; // the colour lost, the weight
global uniform float scene_ambient_strength;
// Water is lit normally, so it darkens with the environment on its own. This is used only to
// scale the sun glitter, whose strength is otherwise a fixed constant: without it the moon lays
// down a noon-bright specular path across the lake.
global uniform vec4 scene_ambient_light : source_color;
// Where the sun's cascades split, as shares of their range: SHADOW_SPLIT_1 to 3 in scene_lighting.gd.
const vec3 SHADOW_SPLITS = vec3(0.10, 0.28, 0.58);
// y: the sun's shadow range (scene_lighting.gd publish_view_ranges).
global uniform vec4 ground_view_ranges;
uniform vec2 water_debug_patch_key = vec2(0.0);
uniform float water_debug_lod_step = 1.0;
uniform vec2 watermap_texture_size = vec2(1.0, 1.0);
uniform vec2 inner_sample_offset_texels = vec2(1.0, 1.0);
uniform vec2 inner_sample_size_texels = vec2(2.0, 2.0);

// Keeps the surface just above coincident terrain so the two never z-fight.
const float WATER_SURFACE_LIFT_M = 0.05;
// Opacity ceiling below the depth prepass's 0.99 alpha cut-off, so the water never writes the
// opaque depth that its own reflection and absorption read back.
const float WATER_MAX_ALPHA = 0.98;

varying vec2 var_centered_uv;
varying vec3 var_world_pos;
varying vec3 var_sun_direction_view;
varying vec3 var_view_direction;
varying float var_view_distance_m;
// How far the swell lifts the surface here.
varying float var_swell_m;

vec2 centered_uv(vec2 uv) {
	vec2 safe_inner_size = max(inner_sample_size_texels, vec2(1.0));
	return (inner_sample_offset_texels + uv * (safe_inner_size - 1.0) + 0.5)
		/ max(watermap_texture_size, vec2(1.0));
}

// `heightmap` is the terrain patch's own texture, which covers the same samples as the watermap
// but with the terrain's wider border ring. Map a watermap UV to the same sample there; reading
// it with the watermap layout shifts terrain height outward by up to three samples near patch
// edges, which drops the surface below shore terrain in a strip along the seam.
vec2 terrain_height_uv(vec2 water_uv) {
	vec2 sample_texel = water_uv * max(watermap_texture_size, vec2(1.0)) - inner_sample_offset_texels;
	vec2 height_size = vec2(textureSize(heightmap, 0));
	vec2 height_border = max((height_size - max(inner_sample_size_texels, vec2(1.0))) * 0.5, vec2(0.0));
	return (height_border + sample_texel) / height_size;
}

float sample_terrain_world_height(vec2 uv) {
	return texture(heightmap, terrain_height_uv(uv)).r;
}

float sample_raw_water_depth(vec2 uv) {
	return texture(watermap, uv).r;
}

// Smoothed water level at a vertex. A dry vertex takes the level of the wet samples beside it
// rather than its own terrain height, so the surface stays flat where a shoreline cell meets
// rising ground and the terrain hides the part below it. Lifting dry vertices to the terrain
// instead tilted the surface up steep banks. Without a wet sample nearby the vertex stays on the
// terrain.
float sample_display_water_surface(vec2 uv) {
	float center_terrain = sample_terrain_world_height(uv);
	float center_depth = sample_raw_water_depth(uv);
	float center_surface = center_terrain + center_depth;
	vec2 texel = vec2(1.0) / max(watermap_texture_size, vec2(1.0, 1.0));
	vec2 dx = vec2(texel.x * max(water_surface_blend_radius_texels, 0.5), 0.0);
	vec2 dz = vec2(0.0, texel.y * max(water_surface_blend_radius_texels, 0.5));
	float accum_surface = 0.0;
	float accum_weight = 0.0;

	if (center_depth > 0.001) {
		accum_surface += center_surface * 2.0;
		accum_weight += 2.0;
	}

	float left_depth = sample_raw_water_depth(uv - dx);
	if (left_depth > 0.001) {
		accum_surface += sample_terrain_world_height(uv - dx) + left_depth;
		accum_weight += 1.0;
	}

	float right_depth = sample_raw_water_depth(uv + dx);
	if (right_depth > 0.001) {
		accum_surface += sample_terrain_world_height(uv + dx) + right_depth;
		accum_weight += 1.0;
	}

	float top_depth = sample_raw_water_depth(uv - dz);
	if (top_depth > 0.001) {
		accum_surface += sample_terrain_world_height(uv - dz) + top_depth;
		accum_weight += 1.0;
	}

	float bottom_depth = sample_raw_water_depth(uv + dz);
	if (bottom_depth > 0.001) {
		accum_surface += sample_terrain_world_height(uv + dz) + bottom_depth;
		accum_weight += 1.0;
	}

	if (accum_weight <= 0.0) {
		// The corner of a shoreline cell opposite its only wet corner has no wet side neighbour;
		// its wet sample is diagonal.
		for (int corner = 0; corner < 4; corner++) {
			vec2 offset = vec2(corner % 2 == 0 ? -1.0 : 1.0, corner < 2 ? -1.0 : 1.0) * (dx + dz);
			float diagonal_depth = sample_raw_water_depth(uv + offset);
			if (diagonal_depth > 0.001) {
				accum_surface += sample_terrain_world_height(uv + offset) + diagonal_depth;
				accum_weight += 1.0;
			}
		}
		if (accum_weight <= 0.0) {
			return center_terrain;
		}
	}

	float average_surface = accum_surface / accum_weight;
	float display_surface = average_surface;
	if (center_depth > 0.001) {
		display_surface = mix(
			center_surface,
			average_surface,
			clamp(water_surface_smoothing, 0.0, 1.0)
		);
	}
	return display_surface;
}

// One period of the storm's swell (water_swell_tile.gdshader).
global uniform sampler2D water_swell_map : filter_linear, repeat_enable;
// Each water cell's shelter from this wind, 0 to 1, over water_exposure_bounds (x, z origin, x, z
// size): a pond among trees and a lake's lee side stay calm.
global uniform sampler2D water_exposure_map : filter_linear, repeat_disable;
global uniform vec4 water_exposure_bounds;

float water_exposure(vec2 world_xz) {
	if (water_exposure_bounds.z <= 0.0) {
		return 1.0;
	}
	return textureLod(water_exposure_map,
		(world_xz - water_exposure_bounds.xy) / water_exposure_bounds.zw, 0.0).r;
}

void vertex() {
	var_centered_uv = centered_uv(UV);
	float water_surface = sample_display_water_surface(var_centered_uv);
	VERTEX.y += water_surface + WATER_SURFACE_LIFT_M;
	var_world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	var_swell_m = 0.0;
	if (weather_wind.y > WATER_SWELL_WIND.x) {
		float near = 1.0 - smoothstep(WATER_SWELL_FADE_M.x, WATER_SWELL_FADE_M.y,
			distance(var_world_pos, MAIN_CAM_INV_VIEW_MATRIX[3].xyz));
		if (near > 0.0) {
			var_swell_m = textureLod(water_swell_map, var_world_pos.xz / WATER_SWELL_TILE_M, 0.0).r * near
				* water_swell_strength(water_exposure(var_world_pos.xz), sample_raw_water_depth(var_centered_uv));
			VERTEX.y += var_swell_m;
			var_world_pos.y += var_swell_m;
		}
	}
	var_sun_direction_view = normalize((MODELVIEW_MATRIX * vec4(normalize(scene_sun_direction), 0.0)).xyz);
	vec3 view_position = (MODELVIEW_MATRIX * vec4(VERTEX, 1.0)).xyz;
	var_view_direction = normalize(-view_position);
	var_view_distance_m = length(view_position);
}

float hash12(vec2 p) {
	return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453123);
}

// The wind's waves: two tiles of slopes, each tens of deep-water waves moving at their own speeds,
// drawn once a frame (water_waves.gd, `RENDER-94`). RG: waves of 2-12 m, BA: 0.3-2 m, each of unit
// variance.
global uniform sampler2D water_wave_map : filter_linear, repeat_enable;
// Must match TILE_M in water_waves.gd.
const float WATER_LONG_TILE_M = 57.0;
const float WATER_SHORT_TILE_M = 9.1;
// The long tile is read twice, turned and at another scale, so its period never shows as rows.
const vec2 WATER_LONG_TURN = vec2(0.9063, 0.4226);
const float WATER_LONG_SCALE = 0.71;
// Footprints over which a tile's waves hand over from shape to roughness, metres: they would only
// alias into shimmer past it.
const vec2 WATER_LONG_FADE_M = vec2(0.8, 4.0);
const vec2 WATER_SHORT_FADE_M = vec2(0.10, 0.55);
const vec2 WATER_FINE_FADE_M = vec2(0.015, 0.09);
// Shares of the slope variance: the long tile, the short one, and ripples finer than either, which
// are always roughness.
const vec3 WATER_VARIANCE_SHARES = vec3(0.34, 0.42, 0.24);

// The water scooter's waves (water_wake.gd): RG their slope, B beaten-in air. The map repeats
// over the world; it holds what lies in water_wake_bounds (x, z corner, size, 1), a size of zero none.
global uniform sampler2D water_wake_map : filter_linear, repeat_enable;
global uniform vec4 water_wake_bounds;

// The waves' slope at a point, and in `air` how much of it the jet has beaten into the water there. No foam
// is drawn: the waves are what a wake is.
vec2 water_wake(vec2 world_xz, out float air) {
	air = 0.0;
	vec2 uv = (world_xz - water_wake_bounds.xy) / water_wake_bounds.z;
	vec2 inside = min(uv, 1.0 - uv);
	if (min(inside.x, inside.y) <= 0.0) {
		return vec2(0.0);
	}
	// A cubic between the half-metre cells, in four reads: straight lines between them showed as facets
	// and rings in what the waves mirror.
	vec2 size = vec2(textureSize(water_wake_map, 0));
	vec2 at = world_xz / water_wake_bounds.z * size - 0.5;
	vec2 cell = floor(at);
	vec2 f = at - cell;
	vec2 w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
	vec2 w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
	vec2 w3 = f * f * f / 6.0;
	vec2 near = w0 + w1;
	vec2 far = 1.0 - near;
	vec2 a = (cell - 0.5 + w1 / near) / size;
	vec2 b = (cell + 1.5 + w3 / far) / size;
	vec4 wake = near.y * (near.x * textureLod(water_wake_map, a, 0.0) + far.x * textureLod(water_wake_map, vec2(b.x, a.y), 0.0))
		+ far.y * (near.x * textureLod(water_wake_map, vec2(a.x, b.y), 0.0) + far.x * textureLod(water_wake_map, b, 0.0));
	air = wake.b * 0.4;
	return wake.rg * smoothstep(0.0, 0.05, min(inside.x, inside.y));
}

// Slope of the ripples a helicopter's rotor drives outward (rotor_wind.gdshaderinc), and in `rough`
// the slope deviation of those too fine for the pixel. The short waves' tile, carried outward from
// two starts that take turns, so nothing stretches; and rings that run outward, whose broken crests
// carry a little `froth`, which shows pale on dark water from any side.
// Finer than the wind's own short waves.
const float ROTOR_TILE_M = 6.0;
vec2 rotor_ripples(vec3 world, float footprint_m, out float rough, out float froth) {
	vec2 wash = rotor_wind_at(world);
	float force = length(wash);
	rough = 0.0;
	froth = 0.0;
	if (force <= 0.0) {
		return vec2(0.0);
	}
	vec2 way = wash / force;
	float keep = 1.0 - smoothstep(0.10, 0.35, footprint_m);
	float first = fract(rotor_wind_clock * 0.7);
	float second = fract(first + 0.5);
	const float RUN_M = 3.6;
	vec2 slope = textureLod(water_wave_map, (world.xz - way * RUN_M * first) / ROTOR_TILE_M, 0.0).ba * (1.0 - abs(2.0 * first - 1.0))
		+ textureLod(water_wave_map, (world.xz - way * RUN_M * second) / ROTOR_TILE_M + vec2(0.37, 0.71), 0.0).ba
			* (1.0 - abs(2.0 * second - 1.0));
	// Waves across the wash stand out; along it they lie down.
	slope = way * dot(slope, way) * 1.25 + (slope - way * dot(slope, way)) * 0.55;
	float away = length(world.xz - rotor_wind.xz) + 0.8 * dot(slope, way);
	float patchy = clamp(0.5 + 0.35 * slope.x + 0.35 * slope.y, 0.0, 1.0);
	froth = force * (0.02 + 0.085 * smoothstep(-0.4, 1.0, sin(away * 2.5 - rotor_wind_clock * 9.0)) * patchy);
	slope += way * (0.8 * sin(away * 2.5 - rotor_wind_clock * 9.0) + 0.5 * sin(away * 5.3 - rotor_wind_clock * 14.0));
	rough = force * mix(0.24, 0.13, keep);
	return slope * 0.17 * force * keep;
}

// Slope of the water at a point (dh/dx, dh/dz) for a slope deviation `sigma`; `unresolved` returns
// the variance of the waves too fine for the pixel, `total` that of all of them.
vec2 water_wave_slope(vec2 world_xz, float footprint_m, float sigma, float long_waves,
		out float unresolved, out float total) {
	float variance = sigma * sigma;
	vec3 share = variance * WATER_VARIANCE_SHARES * vec3(long_waves, 1.0, 1.0);
	float long_keep = 1.0 - smoothstep(WATER_LONG_FADE_M.x, WATER_LONG_FADE_M.y, footprint_m);
	float short_keep = 1.0 - smoothstep(WATER_SHORT_FADE_M.x, WATER_SHORT_FADE_M.y, footprint_m);
	vec2 slope = vec2(0.0);
	if (long_keep > 0.0) {
		vec2 t = WATER_LONG_TURN;
		vec2 turned = vec2(t.x * world_xz.x + t.y * world_xz.y, t.x * world_xz.y - t.y * world_xz.x);
		vec2 a = textureLod(water_wave_map, world_xz / WATER_LONG_TILE_M, 0.0).rg;
		vec2 b = textureLod(water_wave_map,
			turned / (WATER_LONG_TILE_M * WATER_LONG_SCALE) + 0.37, 0.0).rg;
		b = vec2(t.x * b.x - t.y * b.y, t.x * b.y + t.y * b.x);
		slope += (a + b) * 0.7071 * sqrt(share.x) * long_keep;
	}
	if (short_keep > 0.0) {
		slope += textureLod(water_wave_map, world_xz / WATER_SHORT_TILE_M, 0.0).ba
			* sqrt(share.y) * short_keep;
	}
	// Close to the eye the finest ripples show one by one: two readings of the short waves, smaller,
	// across each other.
	float fine_keep = 1.0 - smoothstep(WATER_FINE_FADE_M.x, WATER_FINE_FADE_M.y, footprint_m);
	if (fine_keep > 0.0) {
		vec2 t = WATER_LONG_TURN;
		vec2 turned = vec2(t.x * world_xz.x - t.y * world_xz.y, t.x * world_xz.y + t.y * world_xz.x);
		vec2 a = textureLod(water_wave_map, world_xz / (WATER_SHORT_TILE_M * 0.29) + 0.19, 0.0).ba;
		vec2 b = textureLod(water_wave_map, turned / (WATER_SHORT_TILE_M * 0.137) + 0.53, 0.0).ba;
		b = vec2(t.x * b.x + t.y * b.y, t.x * b.y - t.y * b.x);
		slope += (a + b) * 0.7071 * sqrt(share.z) * fine_keep;
	}
	total = share.x + share.y + share.z;
	unresolved = share.x * (1.0 - long_keep * long_keep)
		+ share.y * (1.0 - short_keep * short_keep) + share.z * (1.0 - 0.85 * fine_keep * fine_keep);
	return slope;
}

// View-space normal of the surface tilted by a world-space slope (dh/dx, dh/dz).
vec3 water_view_normal(vec2 slope, mat4 view_matrix) {
	return normalize((view_matrix * vec4(normalize(vec3(-slope.x, 1.0, -slope.y)), 0.0)).xyz);
}

float water_sun_glitter(vec3 view_normal, float breakup) {
	vec3 sun_dir = normalize(var_sun_direction_view);
	vec3 normal = normalize(view_normal);
	vec3 view_dir = normalize(var_view_direction);
	vec3 reflected_sun = reflect(-sun_dir, normal);
	float alignment = clamp(dot(reflected_sun, view_dir), 0.0, 1.0);
	float broad_path = pow(alignment, 30.0);
	float bright_core = pow(alignment, 72.0);
	float broken_surface = mix(0.72, 1.0, smoothstep(0.38, 0.78, breakup));
	return clamp(
		broad_path * broken_surface * 0.55
			+ bright_core * mix(0.55, 0.85, broken_surface),
		0.0,
		1.0
	);
}

// Metres of water the view ray crosses between the surface and the opaque scene behind it.
// The straight-down depth leaves the bed, and the shadows cast onto it, showing through deep
// water at low view angles, where the ray actually crosses far more water than that.
float water_view_thickness(vec2 screen_uv, vec3 view_pos, mat4 inv_projection) {
	float scene_depth = texture(depth_texture, screen_uv).r;
	vec4 scene = inv_projection * vec4(screen_uv * 2.0 - 1.0, scene_depth, 1.0);
	return max(length(scene.xyz / scene.w) - length(view_pos), 0.0);
}

// Screen-space reflection of the opaque scene in the water. Godot's own SSR skips transparent
// materials, so the water reflected only a flat sky colour: no shore, no trees, no buildings.
// The reflected view ray is marched through the opaque depth buffer in geometrically growing
// steps. A step that ends behind a drawn surface is bisected to the crossing, which is a hit
// only if the ray there is just behind that surface; a ray that only passed behind a nearer
// object, such as a trunk in front of the shore, keeps marching. Accepting a step only when it
// landed within a fixed depth behind the surface lost every ray whose step overshot a hillside,
// which cut reflected slopes into bands and left a sky-coloured gap following each near trunk.
// O(REFLECTION_STEPS + crossings * REFLECTION_REFINE) texture reads per water pixel. `weight`
// is zero where the ray meets no scene on screen; the sky there stays the engine's own specular
// sky reflection. Reflecting the sky from the screen instead stretched its edge row into streaks
// off screen, and any fallback colour framed the screen edge where it met the on-screen sky.
// Twelve steps growing 1.8x reach as far as 24 growing 1.38x, for half the reads, with the
// same reflections on the benchmark views.
const int REFLECTION_STEPS = 12;
const float REFLECTION_STEP_GROWTH = 1.8;
const int REFLECTION_REFINE = 6;
// Depth behind the surface at the refined crossing that still counts as the ray meeting it, as
// a multiple of the refined bracket plus a share of the view depth for the depth buffer's own
// precision. A ray behind a nearer object stays tens of metres behind it however far it is
// refined.
const float REFLECTION_HIT_BRACKETS = 4.0;
const float REFLECTION_HIT_DEPTH_SHARE = 0.01;
// Blur of the reflection: its width grows with the reflected ray's length, as the ripples
// scatter it, and is read from the screen-texture mip of that width in pixels. Sizing it in
// metres alone blurred a far island's thin reflection into a mip that is mostly sky, so it read
// pale and white beneath an island that is not.
const float REFLECTION_BLUR_PER_M = 0.02;
const float REFLECTION_MAX_LOD = 4.0;

vec3 water_view_at(vec2 uv, mat4 inv_projection) {
	float depth = texture(depth_texture, uv).r;
	vec4 view = inv_projection * vec4(uv * 2.0 - 1.0, depth, 1.0);
	return view.xyz / view.w;
}

vec2 water_screen_at(vec3 view, mat4 projection) {
	vec4 clip = projection * vec4(view, 1.0);
	return clip.xy / clip.w * 0.5 + 0.5;
}

// Mip whose texel spans the blur of a ray `ray_m` long meeting the scene at `hit_view`.
// `spread` adds the angular blur of unresolved chop, in radians.
float water_reflection_lod(float ray_m, vec3 hit_view, mat4 projection, float spread) {
	float pixels_per_m = projection[1][1] * 0.5 * float(textureSize(screen_texture, 0).y)
		/ max(-hit_view.z, 1.0);
	return clamp(log2(1.0 + ray_m * (REFLECTION_BLUR_PER_M + spread) * pixels_per_m), 0.0,
		REFLECTION_MAX_LOD);
}

// True where the view-space point is behind the opaque scene drawn at its pixel. The sky is
// never in front of anything.
bool water_ray_behind_scene(vec3 sample_view, mat4 projection, mat4 inv_projection,
		out float gap_m) {
	vec2 uv = water_screen_at(sample_view, projection);
	float scene_depth = texture(depth_texture, uv).r;
	vec4 scene = inv_projection * vec4(uv * 2.0 - 1.0, scene_depth, 1.0);
	gap_m = scene.z / scene.w - sample_view.z;
	return scene_depth > 0.0 && scene_depth < 1.0 && gap_m > 0.0;
}

vec3 water_reflection(vec3 view_pos, vec3 view_normal, mat4 projection, mat4 inv_projection,
		float spread, out float weight) {
	weight = 0.0;
	vec3 direction = reflect(normalize(view_pos), view_normal);
	// A ray turning back toward the camera leaves the screen at once. Fading out toward that
	// direction, rather than cutting at it, keeps reflected shores from ending at an edge where
	// the view looks steeply down.
	float facing = 1.0 - smoothstep(-0.30, -0.02, direction.z);
	if (facing <= 0.0) {
		return vec3(0.0);
	}
	float near_t = 0.0;
	float far_t = max(length(view_pos) * 0.02, 0.5);
	float gap_m;
	for (int i = 0; i < REFLECTION_STEPS; i++) {
		vec3 sample_view = view_pos + direction * far_t;
		vec2 uv = water_screen_at(sample_view, projection);
		if (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) {
			break;
		}
		if (water_ray_behind_scene(sample_view, projection, inv_projection, gap_m)) {
			float in_front_t = near_t;
			float behind_t = far_t;
			for (int r = 0; r < REFLECTION_REFINE; r++) {
				float mid_t = (in_front_t + behind_t) * 0.5;
				if (water_ray_behind_scene(view_pos + direction * mid_t, projection, inv_projection,
						gap_m)) {
					behind_t = mid_t;
				} else {
					in_front_t = mid_t;
				}
			}
			vec3 hit_view = view_pos + direction * behind_t;
			water_ray_behind_scene(hit_view, projection, inv_projection, gap_m);
			if (gap_m < (behind_t - in_front_t) * REFLECTION_HIT_BRACKETS
					- hit_view.z * REFLECTION_HIT_DEPTH_SHARE) {
				uv = water_screen_at(hit_view, projection);
				// The side fade is a known limitation, not a bug: near a side edge the reflected
				// shore is off screen. Narrowing it, or clamping or mirroring rays past the edge,
				// was tried and reverted; see "known limitation" under water in docs/terrain.md.
				vec2 edge = min(uv, vec2(1.0) - uv);
				weight = smoothstep(0.0, 0.15, min(edge.x, edge.y)) * facing;
				// Two reads half a blur width above and below: water stretches a reflection
				// vertically, and one coarse mip read showed its texels as blocks.
				float lod = water_reflection_lod(behind_t, hit_view, projection, spread);
				vec2 tap = vec2(0.0, 0.5 * exp2(lod) / float(textureSize(screen_texture, 0).y));
				return 0.5 * (textureLod(screen_texture, clamp(uv + tap, 0.0, 1.0), lod).rgb
					+ textureLod(screen_texture, clamp(uv - tap, 0.0, 1.0), lod).rgb);
			}
		}
		near_t = far_t;
		far_t *= REFLECTION_STEP_GROWTH;
	}
	return vec3(0.0);
}

global uniform sampler2D water_reflection_map : filter_linear, repeat_disable;
global uniform mat4 water_reflection_view_projection;
global uniform sampler2D water_reflection_map_2 : filter_linear, repeat_disable;
global uniform mat4 water_reflection_view_projection_2;
// Each mirror's crop, a block of its fixed-size map: origin and size in the map's UV
// (water_reflection.gd `_place_camera`, `RENDER-27`).
global uniform vec4 water_reflection_rect;
global uniform vec4 water_reflection_rect_2;

// Water this far above or below both mirror planes is another lake and keeps the screen march.
const float REFLECTION_PLANE_TOLERANCE_M = 0.5;
// The planar map has no depth, so the ripples bend it as if the reflected scene stood this
// share of the view distance beyond the water, which keeps the bend a constant share of the
// screen: a fixed 40 m bent the reflections of trees by the camera into zigzags.
const float REFLECTION_BEND_VIEW_SHARE = 0.5;

// Heights above the mirrored ray, in units of the reflection's angular spread, that ruffled water
// gathers a reflection from, and their weights. Waves stretch a reflection up and down far more
// than sideways, and mostly towards what stands higher: a low eye sees the wave faces turned
// towards it.
const float REFLECTION_SMEAR_AT[5] = {-0.4, 0.3, 1.0, 1.8, 2.8};
const float REFLECTION_SMEAR_WEIGHT[5] = {0.17, 0.27, 0.26, 0.18, 0.12};
// Spread below which one read is enough, radians.
const float REFLECTION_SMEAR_MIN = 0.012;

// Scene reflected at `world_pos` from the first or `second` mirror's pass, along `reflected`
// (with ripples) rather than `reflected_flat` (the mirror's own). Alpha is the scene's coverage:
// zero where the pass drew no scene (the sky), and less than one where the distance fade takes
// the scene out (water_reflection_fog.glsl). The map is premultiplied by it; the colour comes
// back straight, as the screen march returns it.
vec4 water_planar_read(vec3 world_pos, vec3 reflected, vec3 reflected_flat,
		float view_distance_m, bool second) {
	vec3 bent = world_pos
		+ (reflected - reflected_flat) * view_distance_m * REFLECTION_BEND_VIEW_SHARE;
	vec4 clip = (second ? water_reflection_view_projection_2 : water_reflection_view_projection)
		* vec4(bent, 1.0);
	if (clip.w <= 0.0) {
		return vec4(0.0);
	}
	vec2 uv = vec2(0.5, 0.5) + vec2(0.5, -0.5) * clip.xy / clip.w;
	// The fade and the clamp keep to the crop's block, as when the map was the crop alone: the
	// clamp stops at its edge texels' centres, where clamping to the edge of a map that size read.
	vec4 rect = second ? water_reflection_rect_2 : water_reflection_rect;
	uv = (uv - rect.xy) / rect.zw;
	vec2 edge = min(uv, vec2(1.0) - uv);
	vec2 half_texel = 0.5 / (rect.zw * vec2(second
		? textureSize(water_reflection_map_2, 0) : textureSize(water_reflection_map, 0)));
	uv = rect.xy + clamp(uv, half_texel, vec2(1.0) - half_texel) * rect.zw;
	vec4 scene = second ? texture(water_reflection_map_2, uv) : texture(water_reflection_map, uv);
	return vec4(scene.rgb / max(scene.a, 1.0e-4), scene.a * smoothstep(0.0, 0.02, min(edge.x, edge.y)));
}

// The planar reflection spread up and down by `spread` radians: the waves too fine to bend it.
vec4 water_planar_reflection(vec3 world_pos, vec3 reflected, vec3 reflected_flat,
		float view_distance_m, bool second, float spread) {
	if (spread < REFLECTION_SMEAR_MIN) {
		return water_planar_read(world_pos, reflected, reflected_flat, view_distance_m, second);
	}
	vec4 sum = vec4(0.0);
	for (int i = 0; i < 5; i++) {
		vec3 ray = reflected;
		// A ray sent into the lake bounces up from the next wave.
		ray.y = abs(ray.y + REFLECTION_SMEAR_AT[i] * spread);
		vec4 tap = water_planar_read(world_pos, ray, reflected_flat, view_distance_m, second);
		sum += vec4(tap.rgb * tap.a, tap.a) * REFLECTION_SMEAR_WEIGHT[i];
	}
	return vec4(sum.rgb / max(sum.a, 1.0e-4), sum.a);
}

float water_debug_patch_border(vec2 patch_uv) {
	vec2 edge_distance = min(patch_uv, vec2(1.0) - patch_uv);
	float nearest_edge = min(edge_distance.x, edge_distance.y);
	return 1.0 - smoothstep(0.006, 0.018, nearest_edge);
}

vec3 water_debug_patch_color(vec2 key) {
	return vec3(
		0.25 + hash12(key + vec2(17.3, 3.9)) * 0.70,
		0.25 + hash12(key + vec2(61.1, 29.4)) * 0.70,
		0.25 + hash12(key + vec2(8.8, 83.7)) * 0.70
	);
}

vec3 water_debug_lod_color(float lod_step) {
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

vec3 water_material_debug_color(
	vec2 patch_uv,
	vec3 depth_tint,
	float alpha_value,
	float fresnel_value,
	float foam_value,
	float normal_value
) {
	float column = floor(clamp(patch_uv.x, 0.0, 0.999) * 5.0);
	vec3 color = depth_tint;
	if (column < 1.0) {
		color = depth_tint;
	} else if (column < 2.0) {
		color = vec3(alpha_value);
	} else if (column < 3.0) {
		color = mix(vec3(0.03, 0.07, 0.12), sky_reflection_color.rgb, fresnel_value);
	} else if (column < 4.0) {
		color = mix(vec3(0.02, 0.05, 0.08), foam_color.rgb, foam_value);
	} else {
		color = vec3(normal_value, normal_value * 0.65, 1.0 - normal_value * 0.55);
	}
	float separator = step(fract(patch_uv.x * 5.0), 0.018);
	return mix(color, vec3(1.0), separator * 0.65);
}

vec3 water_lighting_debug_color(
	vec2 patch_uv,
	vec3 world_normal,
	float fresnel_value,
	float specular_value,
	float normal_value
) {
	float column = floor(clamp(patch_uv.x, 0.0, 0.999) * 5.0);
	vec3 sun_dir = normalize(scene_sun_direction);
	float sun_facing = clamp(dot(world_normal, sun_dir), 0.0, 1.0);
	float camera_distance_m = var_view_distance_m;
	vec3 cascade_color = vec3(1.00, 0.20, 0.14);
	vec3 splits_m = ground_view_ranges.y * SHADOW_SPLITS;
	if (camera_distance_m < splits_m.x) {
		cascade_color = vec3(0.20, 0.82, 0.28);
	} else if (camera_distance_m < splits_m.y) {
		cascade_color = vec3(0.12, 0.58, 1.00);
	} else if (camera_distance_m < splits_m.z) {
		cascade_color = vec3(1.00, 0.78, 0.16);
	}
	vec3 color = mix(vec3(0.02, 0.04, 0.08), scene_sun_color.rgb, sun_facing);
	if (column < 1.0) {
		color = mix(vec3(0.02, 0.04, 0.08), scene_sun_color.rgb, sun_facing);
	} else if (column < 2.0) {
		color = mix(vec3(0.02, 0.03, 0.05), vec3(1.0, 0.94, 0.72), specular_value);
	} else if (column < 3.0) {
		color = mix(vec3(0.03, 0.07, 0.12), scene_sky_color.rgb, fresnel_value);
	} else if (column < 4.0) {
		color = cascade_color;
	} else {
		color = vec3(normal_value, normal_value * 0.65, 1.0 - normal_value * 0.55);
	}
	float separator = step(fract(patch_uv.x * 5.0), 0.018);
	return mix(color, vec3(1.0), separator * 0.65);
}

vec3 water_visual_debug_color(vec2 patch_uv, float depth_m, float shore_mask) {
	vec3 debug_color = vec3(0.0);
	if (terrain_visual_debug_mode == 1 || terrain_visual_debug_mode == 8) {
		debug_color = water_debug_patch_color(water_debug_patch_key);
	} else if (terrain_visual_debug_mode == 2 || terrain_visual_debug_mode == 7) {
		debug_color = water_debug_lod_color(water_debug_lod_step);
	} else if (terrain_visual_debug_mode == 3) {
		float terrain_height = sample_terrain_world_height(var_centered_uv);
		debug_color = vec3(clamp(terrain_height / DEBUG_HEIGHT_RAMP_M, 0.0, 1.0));
	} else if (terrain_visual_debug_mode == 5) {
		debug_color = vec3(shore_mask, depth_m > 0.001 ? 0.45 : 0.0, 1.0 - shore_mask);
	} else {
		float depth_visibility = smoothstep(0.0, 6.0, depth_m);
		debug_color = mix(vec3(0.02, 0.04, 0.08), vec3(0.02, 0.60, 1.00), depth_visibility);
	}
	float border = water_debug_patch_border(patch_uv);
	return mix(debug_color, vec3(1.0), border);
}

// The shore's reed beds and lily pads as the water's colour (`VEG-47`; water_plant_tint.gd): the
// field's reed and lily densities, 0 to 1, over water_plant_bounds (x, z origin, x, z size).
global uniform sampler2D water_reed_map : filter_linear, repeat_disable;
global uniform sampler2D water_lily_map : filter_linear, repeat_disable;
global uniform vec4 water_plant_bounds;
// The painted beaches' sand under the water, 0 to 1 (VEG-58), over the same bounds.
global uniform sampler2D water_sand_map : filter_linear, repeat_disable;
// Over sand the brown lake water is seen into further, and its body is the colour of weak tea
// before the depth takes it.
const float BEACH_VISIBILITY_M = 3.2;
const vec3 BEACH_WATER_COLOR = vec3(0.074, 0.060, 0.026);
const vec2 BEACH_WATER_DEEP_M = vec2(0.7, 3.4);
const float BEACH_WATER_ALPHA = 0.16;

// The sand's share under a point of the water; read in the shallows only.
float water_beach_share(vec2 world_xz, float depth_m) {
	if (water_plant_bounds.z <= 0.0 || depth_m >= BEACH_WATER_DEEP_M.y) {
		return 0.0;
	}
	vec2 uv = (world_xz - water_plant_bounds.xy) / water_plant_bounds.zw;
	if (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) {
		return 0.0;
	}
	return textureLod(water_sand_map, uv, 0.0).r
		* (1.0 - smoothstep(BEACH_WATER_DEEP_M.x, BEACH_WATER_DEEP_M.y, depth_m));
}
// The floor draws the plants themselves out to the detail level's end (understory_floor.gd); the water draws
// the same plants as its own colour from there on, coming in over the band they dissolve over.
global uniform vec2 floor_view_end_m;
// Per kind (floor_layout/rules.rs Bed: reed, lily, club-rush, sedge) the models' mean linear
// colour from above, with the radius of one plant in metres, and the share of the water under it
// that it hides: a lily's pads leave gaps between them, a club-rush is mostly open water.
const vec4 WATER_BED_PLANT[4] = {vec4(0.060, 0.094, 0.022, 0.78), vec4(0.039, 0.053, 0.013, 0.58),
	vec4(0.031, 0.060, 0.016, 0.68), vec4(0.056, 0.086, 0.021, 0.66)};
const vec4 WATER_BED_HIDES = vec4(0.85, 0.58, 0.28, 0.65);
// understory_floor.gd's constants of the same names: the lattice and the rule that fills it.
const float BED_STEP_M = 1.2;
const float BED_JITTER = 0.4;
const vec2 BED_NOISE_M = vec2(9.0, 3.2);
const vec2 BED_NOISE_WEIGHTS = vec2(0.62, 0.38);
const float BED_CONTRAST = 1.5;
const float BED_GRAIN = 0.3;
const vec2 BED_FILL = vec2(0.98, 0.56);
const float BED_RUSH_M = 26.0;
const float BED_RUSH = 0.66;
const float BED_SEDGE = 0.42;
// The window's last metres fade the tint out, so its edge never shows as a line.
const float WATER_PLANT_EDGE_M = 256.0;

// An integer lattice hash, 0 to 1 (a float sine hash loses its bits at kilometres).
float water_plant_hash(ivec2 p) {
	uvec2 q = uvec2(p);
	uint h = q.x * 1664525u ^ (q.y * 1013904223u + 0x9e3779b9u);
	h ^= h >> 16u;
	h *= 0x7feb352du;
	h ^= h >> 15u;
	return float(h & 0xffffu) / 65535.0;
}

// Smooth value noise on the unit lattice, 0 to 1.
float water_plant_noise(vec2 p) {
	ivec2 c = ivec2(floor(p));
	vec2 f = fract(p);
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(water_plant_hash(c), water_plant_hash(c + ivec2(1, 0)), u.x),
		mix(water_plant_hash(c + ivec2(0, 1)), water_plant_hash(c + ivec2(1, 1)), u.x), u.y);
}

// The bed at a world point: its colour in rgb, the share of the water it hides in a. While a
// plant is wider than a pixel (`footprint_m`, the pixel's width on the water) each is drawn where
// the floor would stand it, by the floor's own rule, with open water between; finer than that
// they hand over to their mean cover, stand by stand, so a far bed thins out as the near one does
// and never turns into a solid fill.
vec4 water_plant_bed(vec2 world_xz, float view_distance_m, float footprint_m) {
	if (water_plant_bounds.z <= 0.0) {
		return vec4(0.0);
	}
	vec2 uv = (world_xz - water_plant_bounds.xy) / water_plant_bounds.zw;
	vec2 inside = min(uv, 1.0 - uv) * water_plant_bounds.zw;
	float keep = smoothstep(0.0, WATER_PLANT_EDGE_M, min(inside.x, inside.y))
		* smoothstep(floor_view_end_m.x, floor_view_end_m.y, view_distance_m);
	if (keep <= 0.0) {
		return vec4(0.0);
	}
	vec2 density = vec2(texture(water_reed_map, uv).r, texture(water_lily_map, uv).r) * BED_FILL;
	if (density.x + density.y <= 0.0) {
		return vec4(0.0);
	}
	float stand = water_plant_noise(world_xz / BED_NOISE_M.x) * BED_NOISE_WEIGHTS.x
		+ water_plant_noise(world_xz / BED_NOISE_M.y + 37.0) * BED_NOISE_WEIGHTS.y;
	float bar = 0.5 + (stand - 0.5) * BED_CONTRAST;
	float stock = water_plant_noise(world_xz / BED_RUSH_M + 11.0);
	int rooted = stock < BED_SEDGE ? 3 : 0;
	int floating = stock > BED_RUSH ? 2 : 1;
	float single = 1.0 - smoothstep(0.35, 1.1, footprint_m);
	vec4 bed = vec4(0.0);
	if (single < 1.0) {
		// The share of the lattice filled here, over the plants' own grain, times what a plant
		// covers of its square; softer as the pixel spans whole stands.
		float soft = 0.5 * BED_GRAIN + 0.25 * smoothstep(2.0, 10.0, footprint_m);
		vec2 filled = clamp((density - bar) / (2.0 * soft) + 0.5, 0.0, 1.0);
		filled.y *= 1.0 - filled.x;
		vec2 radius = vec2(WATER_BED_PLANT[rooted].a, WATER_BED_PLANT[floating].a);
		vec2 share = filled * vec2(WATER_BED_HIDES[rooted], WATER_BED_HIDES[floating])
			* min(3.14159 * radius * radius / (BED_STEP_M * BED_STEP_M), vec2(0.92));
		bed = vec4(WATER_BED_PLANT[rooted].rgb * share.x + WATER_BED_PLANT[floating].rgb * share.y,
			share.x + share.y);
	}
	if (single > 0.0) {
		// The four lattice points whose plants can reach this one; the nearest edge wins.
		ivec2 first = ivec2(floor(world_xz / BED_STEP_M));
		vec4 plants = vec4(0.0);
		for (int i = 0; i < 4; i++) {
			ivec2 point = first + ivec2(i & 1, i >> 1);
			vec2 shift = vec2(water_plant_hash(point), water_plant_hash(point + ivec2(7919, 0))) - 0.5;
			float grain = water_plant_hash(point + ivec2(0, 7919));
			float need = bar + (grain - 0.5) * BED_GRAIN;
			int kind = density.x > need ? rooted : (density.y > need ? floating : -1);
			if (kind < 0) {
				continue;
			}
			float reach = distance(world_xz, (vec2(point) + shift * 2.0 * BED_JITTER) * BED_STEP_M);
			float radius = WATER_BED_PLANT[kind].a;
			float cover = WATER_BED_HIDES[kind]
				* (1.0 - smoothstep(radius - 0.5 * footprint_m - 0.1, radius + 0.5 * footprint_m, reach));
			if (cover > plants.a) {
				plants = vec4(WATER_BED_PLANT[kind].rgb * (0.8 + 0.4 * grain) * cover, cover);
			}
		}
		bed = mix(bed, plants, single);
	}
	return bed.a > 0.0 ? vec4(bed.rgb / bed.a, bed.a * keep) : vec4(0.0);
}

#include "res://scripts/shaders/street_lamp_light.gdshaderinc"

// Depth of water the lapping drains off the bank: in a calm, a unit of slope deviation more, and
// at most, metres.
const float WATER_LAP_CALM_M = 0.02;
const float WATER_LAP_PER_SIGMA = 0.45;
const float WATER_LAP_MAX_M = 0.10;
// Share of the resolved waves' slope that bends the reflected ray. The mirror has no depth to
// march, and the full bend chopped the reflected trees into columns.
// How much of the sky the far side of a boat's wave takes, looked down on.
const float WATER_WAKE_LIGHT = 0.025;
const float WATER_BEND_SHARE = 0.6;
// Slope deviation of a pond in the lee of its trees, of the open lake's.
const float WATER_SHELTERED_SHARE = 0.3;
// Brown lake water beaten full of air behind a boat: a shade lighter than the water around it.
const vec3 WATER_AERATED_COLOR = vec3(0.105, 0.10, 0.085);
// Share of the sky a raindrop's ring glints with, per unit of its slope.
const float WATER_RING_LIGHT = 0.4;
// How much darker a wave's face turned to the eye reflects, and its back lighter, per unit of
// slope: in fair weather, and in a storm, whose even sky otherwise reflects as a flat sheet.
const float WATER_FACE_CONTRAST = 1.0;
const float WATER_FACE_CONTRAST_STORM = 4.5;

void fragment() {
	// Water column under this pixel: the flat surface minus the terrain below it. Shoreline cells
	// are drawn whole at the water level, so this reaches zero exactly where the terrain meets the
	// surface, unlike the depth texture, which interpolates across the cell to its dry corner.
	float contour_depth_m = max(
		var_world_pos.y - var_swell_m - WATER_SURFACE_LIFT_M - sample_terrain_world_height(var_centered_uv),
		0.0
	);
	// Never deeper than the interpolated water depth, which is zero along any cell edge between
	// two dry samples. A dry sample can lie below the water level, in a hollow the lake fill does
	// not reach; the surface still takes the level of its wet neighbours, so the two cells holding
	// a wet corner drew water over the hollow and the two without one did not, which left a dark
	// cross of water on dry land. On an ordinary shore the rising terrain meets the surface first.
	contour_depth_m = min(contour_depth_m, sample_raw_water_depth(var_centered_uv));
	// The heightmap misses raised slabs. Where the opaque scene is nearer
	// than the bed, limit the tint and its opacity by the actual ray length.
	// Keep the water footprint, foam and mirror coverage on the lake contour.
	float thickness = water_view_thickness(SCREEN_UV, VERTEX, INV_PROJECTION_MATRIX);
	float depth_m = min(contour_depth_m, thickness);
	// Small waves lap at the shore: the last centimetres of water drain off the bank and come back,
	// leaving it wet. The phase wanders along the shore, so it never breathes as one.
	vec2 world_xz = var_world_pos.xz;
	float exposure = water_exposure(world_xz);
	float sea_sigma = water_wave_sigma() * mix(WATER_SHELTERED_SHARE, 1.0, exposure);
	float lap = 0.0;
	if (contour_depth_m < WATER_LAP_MAX_M) {
		float wander = weather_gust_layer(world_xz / 9.0 + vec2(7.0, 211.0)) * TAU * 3.0;
		lap = min(WATER_LAP_CALM_M + sea_sigma * WATER_LAP_PER_SIGMA, WATER_LAP_MAX_M)
			* (0.5 + 0.5 * sin(weather_wind_omega(1.9) * weather_wind.x + wander));
	}
	float lapped = smoothstep(0.0, 0.03, contour_depth_m - lap);
	float shore_mask = smoothstep(0.0, max(shore_softness_m, 0.001), contour_depth_m)
		* mix(0.45, 1.0, lapped);
	float depth_factor = smoothstep(0.12, max(water_deep_color_depth_m, 0.121), depth_m);
	float footprint_m = length(fwidth(world_xz));
	float gust = weather_gust(world_xz);
	float ruffle = water_ruffle(world_xz, gust);
	// Waves die in the shallows along a shore.
	float shoaling = mix(0.35, 1.0, smoothstep(0.0, 0.9, contour_depth_m));
	// A sheltered pond only ripples; long waves need the longer fetch.
	float wave_sigma = sea_sigma * ruffle * shoaling * water_ripple_strength;
	float chop_variance;
	float ripple_variance;
	vec2 ripple_slope = water_wave_slope(world_xz, footprint_m, wave_sigma,
		smoothstep(0.05, 0.8, exposure), chop_variance, ripple_variance);
	float swell = weather_wind.y > WATER_SWELL_WIND.x
		? water_swell_strength(exposure, contour_depth_m)
			* (1.0 - smoothstep(WATER_SWELL_FOOTPRINT_M.x, WATER_SWELL_FOOTPRINT_M.y, footprint_m)) : 0.0;
	if (swell > 0.0) {
		ripple_slope += textureLod(water_swell_map, world_xz / WATER_SWELL_TILE_M, 0.0).gb * swell;
	}
	vec2 rings = vec2(0.0);
	if (weather_rain.x > 0.0) {
		float rings_keep = 1.0 - smoothstep(0.03, 0.12, footprint_m);
		if (rings_keep > 0.0) {
			float struck;
			rings = weather_rain_rings(world_xz, weather_rain.x, struck) * rings_keep;
			ripple_slope += rings * 0.35;
		}
		// Past the rings a downpour still dulls the mirror.
		float pocked = 0.055 * weather_rain.x;
		chop_variance += pocked * pocked * (1.0 - rings_keep);
		ripple_variance += pocked * pocked;
	}
	float rotor_froth = 0.0;
	if (rotor_wind.w > 0.0) {
		float rotor_rough;
		ripple_slope += rotor_ripples(var_world_pos, footprint_m, rotor_rough, rotor_froth);
		chop_variance += rotor_rough * rotor_rough;
		ripple_variance += rotor_rough * rotor_rough;
	}
	float wake_air = 0.0;
	vec2 wake_slope = vec2(0.0);
	if (water_wake_bounds.z > 0.0) {
		wake_slope = water_wake(world_xz, wake_air) * shoaling;
		ripple_slope += wake_slope;
	}
	float chop_sigma = sqrt(chop_variance);
	// A ripple a pixel still resolves for shading bends the reflection ray, but once the pixel
	// spans a good part of its wavelength that bend lands on a different hit every few pixels
	// and every frame: distant reflections broke into tears that flickered as the ripples moved,
	// as far trees once boiled with sway. Past a 0.25 m footprint the bend hands over to blur
	// of the same slope variance, which is how many ripples inside one pixel look.
	float bend_keep = 1.0 - smoothstep(0.25, 1.2, footprint_m);
	// A boat's waves are metres long: they bend what the lake mirrors in full, and much further off.
	float wake_keep = 1.0 - smoothstep(1.0, 4.0, footprint_m);
	float reflection_sigma = sqrt(chop_variance
		+ max(ripple_variance - chop_variance, 0.0) * (1.0 - bend_keep * bend_keep));
	// Stirred water and steep fresh waves carry small ripples of their own.
	reflection_sigma += 0.03 * wake_air + 0.012 * min(length(wake_slope), 0.5);
	vec3 world_normal = normalize(vec3(-ripple_slope.x, 1.0, -ripple_slope.y));
	float normal_debug_strength = clamp(length(ripple_slope) * 5.0, 0.0, 1.0);
	float beach = water_beach_share(world_xz, contour_depth_m);
	vec3 depth_tint = mix(mix(shallow_water_color.rgb, deep_water_color.rgb, depth_factor),
		BEACH_WATER_COLOR, beach);
	// Froth along the lapping edge, only where the wind drives waves onto the shore.
	float edge_m = contour_depth_m - lap;
	float shore_foam = smoothstep(0.0, 0.02, edge_m)
		* (1.0 - smoothstep(0.02, max(shore_foam_band_m, 0.021), edge_m))
		* smoothstep(0.07, 0.2, sea_sigma);
	float foam_amount = clamp(shore_foam * 0.30 + rotor_froth, 0.0, 0.34);
	// Light from the bed decays with the water it crosses; the colour ramp alone capped opacity
	// below one, so tree shadows on the bed showed through even deep water.
	float absorbed = 1.0 - exp(-thickness / max(mix(water_visibility_m, BEACH_VISIBILITY_M, beach), 0.01));
	float tint_alpha = mix(mix(shallow_water_color.a, deep_water_color.a, depth_factor),
		BEACH_WATER_ALPHA, beach);
	// A shore fades in over half a metre. What stands in open water, a hull or a swimmer, meets it at a line.
	float contact = smoothstep(0.0, mix(max(0.55, shore_softness_m), 0.10,
		smoothstep(0.6, 1.4, contour_depth_m)), thickness);
	float final_alpha = max(tint_alpha * contact, absorbed) * shore_mask;
	final_alpha = clamp(max(final_alpha, 0.7 * wake_air * shore_mask), 0.0, WATER_MAX_ALPHA);

	// The level surface's normal is world up. NORMAL is not: the patch triangles face away from a
	// camera above them, and with culling disabled Godot flips NORMAL on back faces, so the lake
	// was lit as a surface facing down, with no sun and Fresnel pinned at its grazing maximum.
	vec3 base_view_normal = normalize((VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
	vec3 to_eye = normalize(var_view_direction);
	float eye_sine = clamp(dot(base_view_normal, to_eye), 0.02, 1.0);
	// The waves too fine for the pixel are seen mostly by the faces turned to the eye: their mean
	// tilt towards it, up to about their deviation at a grazing view.
	float facing_tilt = min(reflection_sigma * reflection_sigma / eye_sine, 0.8 * reflection_sigma);
	vec3 eye_world = (INV_VIEW_MATRIX * vec4(to_eye, 0.0)).xyz;
	vec2 eye_flat = eye_world.xz / max(length(eye_world.xz), 0.001);
	NORMAL = water_view_normal(ripple_slope - eye_flat * facing_tilt * 0.5, VIEW_MATRIX);
	// The resolved waves catch the sky or show the lake's body by the way each face turns; the
	// finer ones by their mean.
	float fresnel = water_rough_fresnel(
		max(dot(water_view_normal(ripple_slope, VIEW_MATRIX), to_eye), 0.02),
		water_fresnel_power, chop_sigma);
	float fresnel_mix = clamp(fresnel * water_fresnel_strength, 0.0, 1.0);
	// The glitter is the sun's own reflection, so a cloud over the water puts it out.
	float sun_specular = water_sun_glitter(NORMAL, ruffle)
		* shore_mask
		* (0.40 + depth_factor * 0.60)
		* weather_cloud_sun(var_world_pos);
	vec3 sky_reflection = mix(sky_reflection_color.rgb, scene_sky_color.rgb, 0.65);

	if (terrain_visual_debug_mode > 0) {
		if (terrain_visual_debug_mode == 9) {
			ALBEDO = water_material_debug_color(
				UV,
				depth_tint,
				final_alpha,
				fresnel_mix,
				foam_amount,
				normal_debug_strength
			);
		} else if (terrain_visual_debug_mode == 10) {
			ALBEDO = water_lighting_debug_color(
				UV,
				world_normal,
				fresnel_mix,
				sun_specular,
				normal_debug_strength
			);
		} else {
			ALBEDO = water_visual_debug_color(UV, depth_m, shore_mask);
		}
		ALPHA = 0.92;
		ROUGHNESS = 1.0;
		SPECULAR = 0.0;
	} else {
		if (shore_mask < 0.001 && contour_depth_m <= 0.001) {
			discard;
		}

		// Air beaten into the water turns it pale green.
		vec3 body = mix(depth_tint, WATER_AERATED_COLOR, 0.6 * wake_air);
		vec3 final_color = mix(body, foam_color.rgb, foam_amount);
		float shallow_refraction = (1.0 - depth_factor) * shore_mask * (1.0 - absorbed);
		vec2 refraction_offset = ripple_slope * water_refraction_strength * shallow_refraction;
		vec3 refracted_scene = texture(screen_texture, clamp(SCREEN_UV + refraction_offset, vec2(0.001), vec2(0.999))).rgb;
		final_color = mix(
			final_color,
			refracted_scene,
			clamp(shallow_refraction * water_refraction_mix, 0.0, 0.35)
		);
		// Reflected scene where the ray finds one, the sky where it does not. The scene is
		// already lit, so it is emitted rather than lit again as albedo. The ripples, and a small
		// share of the broad wave slope, bend the reflected ray.
		float reflection_weight = 0.0;
		vec3 reflected_scene = vec3(0.0);
		vec4 reflected_cloud = vec4(0.0);
		vec3 ripple_normal = water_view_normal((ripple_slope - wake_slope) * bend_keep * WATER_BEND_SHARE + wake_slope * wake_keep, VIEW_MATRIX);
		// Steep views skip the scene march, fading it out rather than cutting it: a hard cut drew
		// a circle around the camera inside which nothing was reflected.
		float scene_reflection_fade = smoothstep(0.03, 0.06, fresnel_mix);
		// The nearer of the active mirror planes, if either lies within the tolerance.
		float first_offset = water_reflection_plane.y > 0.5
			? abs(var_world_pos.y - var_swell_m - water_reflection_plane.x) : 1.0e9;
		float second_offset = water_reflection_plane.w > 0.5
			? abs(var_world_pos.y - var_swell_m - water_reflection_plane.z) : 1.0e9;
		bool on_mirror = min(first_offset, second_offset) < REFLECTION_PLANE_TOLERANCE_M;
		if (on_mirror) {
			vec3 to_surface = normalize(var_world_pos - CAMERA_POSITION_WORLD);
			vec4 planar = water_planar_reflection(var_world_pos,
				normalize((INV_VIEW_MATRIX * vec4(reflect(normalize(VERTEX), ripple_normal), 0.0)).xyz),
				reflect(to_surface, vec3(0.0, 1.0, 0.0)), var_view_distance_m,
				second_offset < first_offset, REFLECTION_SPREAD * reflection_sigma);
			reflected_scene = planar.rgb;
			reflection_weight = planar.a * clamp((second_offset < first_offset
				? water_reflection_plane.w : water_reflection_plane.y) - 1.0, 0.0, 1.0);
		} else if (scene_reflection_fade > 0.0) {
			reflected_scene = water_reflection(VERTEX, ripple_normal, PROJECTION_MATRIX,
				INV_PROJECTION_MATRIX, 2.0 * reflection_sigma, reflection_weight);
			reflection_weight *= scene_reflection_fade;
		}
		// Where no scene is reflected the engine reflects the sky's radiance map, which holds
		// only the mean cloud cover, so the moving clouds are read from the cloud panorama
		// instead, at every view angle, since the engine's sky reflection does not fade with it.
		// Stars and the Milky Way stay out of that radiance map (night_sky.gdshaderinc). Their
		// celestial bake is sampled along the same ray, behind the reflected clouds. The ray's
		// derivative selects the mip, spreading starlight through the ripples; it is taken
		// outside the branch, where it is defined.
		vec3 reflected_world = normalize(
			(INV_VIEW_MATRIX * vec4(reflect(normalize(VERTEX), ripple_normal), 0.0)).xyz);
		float star_pixel = length(fwidth(reflected_world)) + 2.0 * reflection_sigma;
		reflected_world.y = max(abs(reflected_world.y), 0.004) + facing_tilt;
		reflected_world = normalize(reflected_world);
		vec3 reflected_stars = vec3(0.0);
		if (reflection_weight < 0.99) {
			reflected_cloud = weather_cloud_reflected_spread(reflected_world,
				REFLECTION_SPREAD * reflection_sigma);
			reflected_cloud *= mix(1.0, WATER_ROUGH_CLOUD, smoothstep(0.01, 0.08, reflection_sigma));
			reflected_stars = night_sky_baked(reflected_world, star_pixel)
				* (1.0 - reflected_cloud.a);
		}
		// The sky itself is the engine's specular reflection below; mixing a sky tint into the
		// albedo as well counted it twice once the surface faced up.
		final_color *= 1.0 - fresnel_mix;
		// The stars are sky, which the engine reflects at water's physical Fresnel; the scene and
		// clouds take the authored water_fresnel_strength on top of it.
		EMISSION = (reflected_scene * reflection_weight
			+ reflected_cloud.rgb * (1.0 - reflection_weight)) * fresnel_mix
			+ reflected_stars * (1.0 - reflection_weight) * fresnel;
		EMISSION *= 1.0 + clamp(dot(ripple_slope, eye_flat)
			* mix(WATER_FACE_CONTRAST, WATER_FACE_CONTRAST_STORM, smoothstep(1.0, 2.0, weather_wind.y)),
			-0.65, 0.9);
		// The engine reflects a radiance map dimmed for leaves and roofs, while the clouds above come
		// at full strength. At sunset that left the clear sky near black between glowing clouds, so
		// the sky there is topped up to the weight the clouds take.
		if (max(scene_sky_state.w, scene_water_sky_grey.y) > 0.0) {
			float grazing = 1.0 - eye_sine;
			float engine = scene_sky_gain.w * (0.02 + 0.98 * pow(grazing, 5.0));
			vec3 clear_sky = sky_atmosphere(scene_sky_view, reflected_world, weather_sun.xyz,
				scene_sky_state.x, scene_sky_gain.xyz, scene_sky_state.y, scene_sky_state.z,
				scene_sky_twilight);
			vec3 day_sky = water_day_sky(clear_sky, scene_water_sky_grey.x);
			RADIANCE = vec4(day_sky, scene_water_sky_grey.y);
			EMISSION += mix(clear_sky, day_sky, scene_water_sky_grey.y) * scene_sky_state.w * max(fresnel_mix - engine, 0.0)
				* (1.0 - reflection_weight) * (1.0 - reflected_cloud.a);
		}
		// Near the horizon the reflected disk remains bright even as the
		// ambient term fades. Keep breakup and cloud occlusion on the path.
		float low_sun = smoothstep(0.0, 0.025, weather_sun.y)
			* (1.0 - smoothstep(0.08, 0.22, weather_sun.y));
		// Glancing rays tolerate much less crosswind slope than vertical
		// spread. Measure lateral error on the actual reflected ripple ray.
		float lateral = dot(reflected_world.xz, vec2(weather_sun.z, -weather_sun.x));
		float path = 1.0 - smoothstep(0.0, 0.055 + reflection_sigma, abs(lateral));
		EMISSION += vec3(4.5, 1.85, 0.38) * low_sun * sun_specular * path;
		final_color += scene_sun_color.rgb
			* scene_ambient_light.rgb
			* sun_specular
			* water_sun_glitter_strength;
		// From above, where little is reflected, a ruffled patch still scatters more of the sky than
		// a calm lane.
		final_color = mix(final_color, sky_reflection,
			clamp(wave_sigma * WATER_RUFFLE_SCATTER, 0.0, 0.12) * (1.0 - fresnel_mix));
		// The far side of a ring glints; its slope alone vanished looking down.
		EMISSION += sky_reflection * scene_ambient_light.rgb * shore_mask
			* max(dot(rings, eye_flat), 0.0) * WATER_RING_LIGHT;
		// So do a boat's waves, and the side towards the eye is darker for it.
		float wake_face = dot(wake_slope, eye_flat) * wake_keep;
		EMISSION += sky_reflection * scene_ambient_light.rgb * shore_mask * (1.0 - fresnel_mix)
			* WATER_WAKE_LIGHT * smoothstep(0.0, 0.35, wake_face);
		final_color *= 1.0 - 0.12 * smoothstep(0.0, 0.35, -wake_face);
		// Low sun shines through a wave between it and the eye: the face turned to the eye glows in the
		// water's own green.
		if (water_crest_light > 0.0) {
			float through = max(-dot(weather_sun.xz, eye_flat), 0.0) * smoothstep(0.02, 0.15, weather_sun.y)
				* (1.0 - smoothstep(0.35, 0.8, weather_sun.y));
			float face = max(dot(ripple_slope, -eye_flat), 0.0);
			EMISSION += WATER_CREST_COLOR * scene_sun_color.rgb * water_crest_light * through
				* smoothstep(0.03, 0.30, face) * (1.0 - fresnel_mix) * shore_mask
				* weather_cloud_sun(var_world_pos);
		}
		ALBEDO = final_color;
		// A reflection is light leaving the surface, not the lake bed seen through it.
		ALPHA = min(mix(final_alpha, 1.0, fresnel_mix * shore_mask), WATER_MAX_ALPHA);
		ROUGHNESS = water_wave_roughness(chop_sigma);
		// The engine's own specular reflects the sky; where the scene is reflected instead, it
		// would lay that sky over the reflected shore and wash it out.
		// 0.25 is Godot's encoding of water's 0.02 reflectance; the engine applies its own
		// Fresnel on top, matching the one above.
		SPECULAR = 0.25 * (1.0 - reflection_weight) * (1.0 - reflected_cloud.a);
		// A bed's plants are matte and reflect nothing; the water between them stays water.
		vec4 bed = water_plant_bed(var_world_pos.xz, var_view_distance_m, footprint_m);
		bed.a *= shore_mask;
		if (bed.a > 0.0) {
			ALBEDO = mix(ALBEDO, bed.rgb, bed.a);
			EMISSION *= 1.0 - bed.a;
			SPECULAR *= 1.0 - bed.a;
			ROUGHNESS = mix(ROUGHNESS, 0.9, bed.a);
			ALPHA = mix(ALPHA, WATER_MAX_ALPHA, bed.a);
		}
	}
	if (terrain_visual_debug_mode == 0) {
		EMISSION += ALBEDO * (1.0 - METALLIC) * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL,
			NORMAL_MAP, NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
	}
}
