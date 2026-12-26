// SPDX-License-Identifier: GPL-3.0-or-later

// The cosmetic grass (`VEG-23`, `VEG-38`): three crossed, alpha-tested cards a cell, each drawing
// a row of thin procedural blades. Meadow cards stand evenly, each on its own root; grain cards
// keep their cell's root on the field's rows. The blades take the ground's mean colour at their
// root and the ground's light, so they grow out of the turf the terrain draws under them
// (ground_grass.gdshaderinc) and fade into it with distance.
// Mesh contract (grass.gd `_card_mesh`): UV.x is the card's index in its cell, UV.y its height
// fraction; UV2.x is the vertex's offset across the card (-0.5 to 0.5 of its width) and UV2.y
// the same as 0 to 1.
shader_type spatial;
render_mode cull_disabled;

uniform vec2 window_cell;
uniform int window_columns = 1;
// One set of cards per cell of this size. The near layer (grass.gd) draws a finer grid of its
// own, with its own hash salt, between the far layer's, and fades out by `near_fade_m.y`.
uniform float cell_m = 0.8;
uniform uint layer_salt = 0u;
// Distances over which the near layer fades out; zero for the far layer, which fades by cover.
uniform vec2 near_fade_m = vec2(0.0);
uniform vec2 patch_origin;
uniform vec2 patch_world_size_m;
// PlaneMesh intervals.
uniform vec2 terrain_mesh_cells;
uniform sampler2D heightmap : repeat_disable, filter_linear;
uniform vec2 heightmap_texture_size;
uniform vec2 inner_sample_offset_texels;
uniform vec2 inner_sample_size_texels;
uniform float terrain_cell_m = 5.0;
uniform sampler2D watermap : repeat_disable, filter_linear;
uniform vec2 watermap_texture_size;
uniform vec2 watermap_inner_sample_offset_texels;
uniform vec2 watermap_inner_sample_size_texels;
uniform sampler2D land_cover_texture : repeat_disable, filter_linear;
uniform vec4 land_cover_world_bounds;
uniform sampler2D field_overlay_texture : repeat_disable, filter_linear;
uniform vec4 field_overlay_world_bounds;
uniform sampler2D coal_pit_texture : repeat_disable, filter_linear;
uniform vec4 coal_pit_overlay_world_bounds;
uniform sampler2D peat_field_texture : hint_default_black, repeat_disable, filter_linear;
uniform vec4 peat_field_world_bounds;
uniform sampler2D surface_mask : repeat_disable, filter_linear;
uniform vec4 mask_world_bounds;
uniform sampler2D terrain_grain_albedo : source_color, repeat_enable, filter_linear_mipmap;
uniform float terrain_grain_detail_scale;
uniform vec3 terrain_grain_tint : source_color;
uniform float terrain_grain_brightness;
uniform float terrain_grain_mix_strength;
uniform float terrain_grain_macro_strength;
uniform float ground_shadow_ambient = 0.5;
// The ground's sun model (terrain_surface.gdshaderinc light()), bound from the patch's terrain.
uniform float ground_shadow_sun_strength = 0.5;
uniform float ground_shadow_min_visibility = 0.02;
uniform float canopy_floor_sky_transmission = 0.4;
global uniform vec4 scene_ambient_light : source_color;
global uniform float scene_ambient_desaturation;
global uniform int peat_game_day;

#define GRASS_BAKED_WORLD_NOISE
#include "res://scripts/shaders/ground_grass.gdshaderinc"
#include "res://scripts/shaders/terrain_grain.gdshaderinc"
#include "res://scripts/shaders/terrain_felled_mask.gdshaderinc"
#include "res://scripts/shaders/weather_wind.gdshaderinc"
#include "res://scripts/shaders/weather_clouds.gdshaderinc"
#include "res://scripts/shaders/terrain_relief_light.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"

// A card's width over its layer's cell, and thin blades across a card a metre wide.
const float CARD_WIDTH_CELLS = 0.95;
const float CARD_BLADES_PER_M = 30.0;
// A meadow blade runs from the sward's shade at its base (GRASS_TURF_SHADE, the ground under it)
// to this at its tip, about the ground's mean colour.
const float BLADE_TIP_VALUE = 1.14;
// A grain blade's base and tip against the field's colour, and its saturation. The ground's sun
// model lights by albedo squared (terrain_surface.gdshaderinc light()), which the blades' Lambert
// light before VEG-38 did not, so the tints are milder than their tip's (1.14, 1.04, 0.70), less
// red, and the blades a little less saturated than the ground, or the cards, which cover far
// more of a field than the clumps did, turn it orange (round G2 matched the 7 m field's mean
// hue and saturation to the clumps').
const vec3 GRAIN_BASE_TINT = vec3(0.965, 1.0, 1.0);
const vec3 GRAIN_TIP_TINT = vec3(1.035, 1.020, 0.837);
const float GRAIN_BLADE_SATURATION = 0.88;

varying vec3 root_position;
varying float forest_cover;
varying float field_cover;
varying float blade_height;
varying float grass_sheen;
// Share of the sun the clouds pass to this fragment, from fragment() to light().
varying float grass_cloud_sun;
// 1 near the camera, 0 where the blade has shrunk into the ground.
varying float blade_near;
// Tone and dryness of the blade in [0, 1], from the 38 m patch field (0.5 on grain).
varying float blade_tone;
// Across the card in thin blades, and the card's seed.
varying vec2 card_blade;

// Integer avalanche: world cells, including negative coordinates, have stable identities.
float cell_random(ivec2 cell, uint salt) {
	uint h = uint(cell.x) * 1597334677u ^ uint(cell.y) * 3812015801u ^ salt
		^ layer_salt * 2654435769u;
	h = (h ^ (h >> 16u)) * 2246822519u;
	h = (h ^ (h >> 13u)) * 3266489917u;
	return float((h ^ (h >> 16u)) >> 8u) / 16777216.0;
}

float overlay_at(sampler2D map, vec4 bounds, vec2 world_xz) {
	vec2 uv = (world_xz - bounds.xy) / max(bounds.zw, vec2(0.001));
	if (bounds.z <= 0.0 || bounds.w <= 0.0 || any(lessThan(uv, vec2(0.0)))
			|| any(greaterThan(uv, vec2(1.0)))) {
		return 0.0;
	}
	return textureLod(map, uv, 0.0).r;
}

float height_at(vec2 uv) {
	return textureLod(heightmap, uv, 0.0).r;
}

vec3 surface_at(vec2 patch_uv, vec2 height_uv) {
	if (terrain_mesh_cells.x > 0.0) {
		vec2 grid = patch_uv * terrain_mesh_cells;
		vec2 f = fract(grid);
		vec2 uv_step = (inner_sample_size_texels - 1.0) / terrain_mesh_cells / heightmap_texture_size;
		vec2 uv00 = height_uv - f * uv_step;
		float a = height_at(uv00);
		float b = height_at(uv00 + vec2(uv_step.x, 0.0));
		float c = height_at(uv00 + vec2(0.0, uv_step.y));
		float d = height_at(uv00 + uv_step);
		// Godot PlaneMesh joins (1,0) to (0,1). Bilinear interpolation is NOT that surface.
		vec2 gradient = f.x + f.y <= 1.0 ? vec2(b - a, c - a) : vec2(d - c, d - b);
		float y = f.x + f.y <= 1.0 ? a + dot(f, gradient) : d - dot(1.0 - f, gradient);
		return vec3(y, gradient / (patch_world_size_m / terrain_mesh_cells));
	}
	vec2 texel = 1.0 / heightmap_texture_size;
	return vec3(height_at(height_uv),
		vec2(height_at(height_uv + vec2(texel.x, 0.0)) - height_at(height_uv - vec2(texel.x, 0.0)),
			height_at(height_uv + vec2(0.0, texel.y)) - height_at(height_uv - vec2(0.0, texel.y))) / (2.0 * terrain_cell_m));
}

// Whether a blade may stand at `world_xz` of a forest area: on ground that is not cut, and on a cut
// patch where the terrain draws the grass come back.
bool uncut_or_regrown(vec2 world_xz) {
#if CURRENT_RENDERER != RENDERER_COMPATIBILITY
	FelledCut cut = felled_cut(world_xz, 0.0);
	return cut.share < 0.5 || felled_grass_share(world_xz, cut.age, 0.0) > 0.5;
#else
	return true;
#endif
}

void vertex() {
	ivec2 cell = ivec2(window_cell) + ivec2(INSTANCE_ID % window_columns, INSTANCE_ID / window_columns);
	vec2 jitter = vec2(cell_random(cell, 17u), cell_random(cell, 71u)) - 0.5;
	vec2 xz = (vec2(cell) + 0.5 + jitter * 0.72) * cell_m;
	field_cover = step(0.5, overlay_at(field_overlay_texture, field_overlay_world_bounds, xz));
	uint part = uint(UV.x + 0.5);
	// A meadow card stands on its own root, the cell's three on a low-discrepancy set (the R2
	// sequence from a per-cell start), so a cell is covered evenly and no two cells alike. Grain
	// keeps its cell's root on its row.
	bool even = field_cover < 0.5;
	if (even) {
		xz = (vec2(cell) + fract(jitter + 0.5 + vec2(0.7548776662, 0.5698402910) * float(part + 1u))) * cell_m;
	}
	uint part_salt = even ? part * 7919u : 0u;
	// Grain keeps straight world-Z rows; jitter only along them. No camera-relative pattern.
	xz.x = mix(xz.x, (float(cell.x) + 0.5) * cell_m, field_cover);
	vec2 patch_uv = (xz - patch_origin) / patch_world_size_m;
	vec2 height_uv = (inner_sample_offset_texels + patch_uv * (inner_sample_size_texels - 1.0) + 0.5)
		/ heightmap_texture_size;
	vec3 surface = surface_at(patch_uv, height_uv);
	float ground_y = surface.x;
	root_position = vec3(xz.x, ground_y - 0.025, xz.y);
	float distance_m = length(CAMERA_POSITION_WORLD - root_position);
	float density = 1.0 - smoothstep(mix(28.0, 45.0, field_cover), mix(60.0, 70.0, field_cover), distance_m);
	if (near_fade_m.y > 0.0) {
		// Grain keeps the far layer's rows; a finer grid between them would break them.
		density = (1.0 - smoothstep(near_fade_m.x, near_fade_m.y, distance_m)) * (1.0 - field_cover);
	}
	// No meadow blade drops out with distance; each shrinks into the ground instead. Grain cells
	// thin out over their own range.
	bool keep = density > (even ? 0.0 : cell_random(cell, 113u))
		&& all(greaterThanEqual(patch_uv, vec2(0.0))) && all(lessThan(patch_uv, vec2(1.0)));
	blade_near = density;
	blade_tone = 0.5;
	forest_cover = 0.0;
	grass_sheen = 1.0;
	blade_height = UV.y;
	if (keep) {
		vec2 water_uv = (watermap_inner_sample_offset_texels
			+ patch_uv * (watermap_inner_sample_size_texels - 1.0) + 0.5) / watermap_texture_size;
		vec2 mask_uv = (xz - mask_world_bounds.xy) / mask_world_bounds.zw;
		// A footprint guard also keeps blade roots off narrow paths and mesh-cut site edges.
		vec2 guard = vec2(0.4) / mask_world_bounds.zw;
		vec3 pp = textureLod(surface_mask, mask_uv + guard, 0.0).rgb;
		vec3 mm = textureLod(surface_mask, mask_uv - guard, 0.0).rgb;
		vec3 pm = textureLod(surface_mask, mask_uv + vec2(guard.x, -guard.y), 0.0).rgb;
		vec3 mp = textureLod(surface_mask, mask_uv + vec2(-guard.x, guard.y), 0.0).rgb;
		float natural = min(min(pp.r, mm.r), min(pm.r, mp.r));
		// The graded ground's rise (G) minus cut (B) against the source heightmap, as the terrain
		// draws it beside roads and building sites. The four taps, 0.8 m apart on each axis, give
		// its height at the root and its slope; blades on a cut or fill stand on it, not in the air.
		vec4 delta = vec4(pp.g - pp.b, mm.g - mm.b, pm.g - pm.b, mp.g - mp.b);
		surface.x += dot(delta, vec4(0.25));
		surface.yz += vec2(delta.x + delta.z - delta.y - delta.w,
			delta.x + delta.w - delta.y - delta.z) / 1.6;
		root_position.y = surface.x - 0.025;
		float cover = overlay_at(land_cover_texture, land_cover_world_bounds, xz);
		forest_cover = cover * smoothstep(0.35, 0.7, cover) * (1.0 - field_cover);
		keep = natural > 0.99 && textureLod(watermap, water_uv, 0.0).r < 0.001
			&& dot(surface.yz, surface.yz) < 0.36
			&& overlay_at(coal_pit_texture, coal_pit_overlay_world_bounds, xz) < 0.01
			&& overlay_at(peat_field_texture, peat_field_world_bounds, xz) < 0.01
			&& (field_cover > 0.5 || uncut_or_regrown(xz))
			&& cell_random(cell, 197u + part_salt) < mix(1.0, 0.24, forest_cover);
	}
	if (keep) {
		// Grain stands 0.8 to 1 m. Meadow height follows its patch (tall where the meadow is
		// drier), a tenth either way per card, 0.27 to 0.48 m; lower on the forest floor.
		float height = mix(0.8, 1.0, cell_random(cell, 257u));
		if (even) {
			blade_tone = grass_patch(xz);
			height = mix(0.27, 0.48, blade_tone) * mix(0.9, 1.1, cell_random(cell, 229u + part_salt))
				* mix(1.0, 0.55, forest_cover) * smoothstep(0.0, 0.85, density);
		}
		float angle = cell_random(cell, 293u + part_salt) * TAU;
		mat2 turn = mat2(vec2(cos(angle), sin(angle)), vec2(-sin(angle), cos(angle)));
		// A card spans most of its cell; its row of thin blades is drawn in fragment(). A meadow
		// card stands alone about its own root, on its own angle; grain's three cross at their
		// cell's root.
		float card_width = cell_m * CARD_WIDTH_CELLS;
		card_blade = vec2(UV2.y * card_width * CARD_BLADES_PER_M,
			cell_random(cell, 331u + part * 7919u) * 64.0);
		vec2 blade_xz = even ? turn[0] * (UV2.x * card_width) : turn * (VERTEX.xz * card_width);
		float root_slope_y = dot(surface.yz, blade_xz);
		// The wave runs along a fixed direction (see weather_wind_direction); the blades bend
		// downwind.
		const vec2 wave_along = vec2(0.94385836, 0.33035042);
		vec2 downwind = weather_wind_direction / max(length(weather_wind_direction), 0.0001);
		float gust_factor = weather_gust_factor(weather_gust(xz));
		float storminess = weather_storminess();
		// Quantize the fundamental before multiples: all phases close at the clock wrap.
		float phase = dot(xz, wave_along) * TAU / 14.0 - weather_wind.x * weather_wind_omega(2.4);
		float wave = sin(phase) * 0.5 + 0.5;
		float lean = min(weather_wind.y, 3.5) * gust_factor
			* (0.10 + storminess * 0.12 + wave * mix(0.10, 0.24, storminess));
		lean *= mix(1.0, 0.35, forest_cover) * mix(1.0, 1.2, field_cover);
		lean = min(lean, 1.15);
		float bend = lean * UV.y;
		blade_xz += downwind * sin(bend) * height * UV.y;
		vec3 world = root_position + vec3(blade_xz.x, root_slope_y + cos(bend) * height * UV.y, blade_xz.y);
		VERTEX = world - MODEL_MATRIX[3].xyz;
		// The ground's own normal under a soft tip tilt that makes rolling light waves, so a
		// slope's blades take the light its ground takes and no card reads as a paper fin.
		NORMAL = normalize(vec3(-surface.y - downwind.x * sin(bend) * 0.65, 1.0,
			-surface.z - downwind.y * sin(bend) * 0.65));
		grass_sheen = 1.0 + storminess * (wave - 0.5) * 0.16;
	} else {
		// Degenerate triangles: nothing to rasterize, test or discard.
		VERTEX = root_position - MODEL_MATRIX[3].xyz;
		card_blade = vec2(0.0);
	}
}

#include "res://scripts/shaders/street_lamp_light.gdshaderinc"
#include "res://scripts/shaders/vegetation_brush.gdshaderinc"
#include "res://scripts/shaders/terrain_brush.gdshaderinc"

void fragment() {
	// cull_disabled flips back-face normals before fragment(); keep the authored soft-up basis.
	if (!FRONT_FACING) {
		NORMAL = -NORMAL;
	}
	// A row of thin tapered blades across the card: each slot's blade has its own height, lean
	// and width; a blade leans into its neighbours' slots, so the three nearest are tested. The
	// slots double in width until one covers a pixel and a half, so far cards neither shimmer
	// nor vanish. O(1): three hashes of card-local values (no world coordinate's precision).
	float blade_px = max(fwidth(card_blade.x), 1e-4);
	float slot_w = exp2(ceil(log2(max(blade_px * 1.5, 1.0))));
	float slot_x = card_blade.x / slot_w;
	float cover = 0.0;
	float blade_id = 0.0;
	for (float k = -1.0; k <= 1.0; k += 1.0) {
		float slot = floor(slot_x) + k;
		vec2 h = hash22(vec2(slot + card_blade.y * 17.0, slot_w * 3.0 + card_blade.y));
		float top = mix(0.55, 1.0, h.x);
		float t = blade_height / top;
		float centre = slot + 0.5 + (h.y - 0.5) * 0.5 + (h.y - 0.5) * 1.6 * t * t;
		float half_width = mix(0.36, 0.05, t) * step(t, 1.0);
		float c = half_width - abs(slot_x - centre);
		if (c > cover) {
			cover = c;
			blade_id = h.x;
		}
	}
	if (cover <= 0.0) {
		discard;
	}
	float macro = macro_variation(root_position.xz);
	vec3 color = terrain_surface_color(root_position.y, macro, 0.0);
	color = apply_natural_land_variation(color, root_position.xz, 0.0, 0.0, 0.0, 0.0, 0.0);
	color = grass_ground_mean(color, root_position);
	vec3 floor_color = mix(vec3(0.46, 0.40, 0.28), vec3(0.38, 0.45, 0.30), macro);
	floor_color *= dot(color, vec3(0.2126, 0.7152, 0.0722)) / dot(floor_color, vec3(0.2126, 0.7152, 0.0722));
	color = mix(color, floor_color, forest_cover);
	if (field_cover > 0.5) {
		color = terrain_grain_field_color(root_position.xz);
		color *= mix(GRAIN_BASE_TINT, GRAIN_TIP_TINT, blade_height);
		color = mix(vec3(dot(color, vec3(0.2126, 0.7152, 0.0722))), color, GRAIN_BLADE_SATURATION);
	}
	// A card's thin blades differ a little among themselves.
	color *= mix(0.93, 1.07, blade_id);
	// Drier tips where the patch is tall; grain is its own colour.
	vec3 dry = color * vec3(1.18, 1.10, 0.72);
	color = mix(color, dry, (0.05 + 0.2 * blade_tone) * blade_height * (1.0 - field_cover) * blade_near);
	// From the sward's shade at the base, the ground's own value under the blades, to a light tip,
	// toned by the patch; a blade that has shrunk with distance is the ground's mean colour.
	color *= mix(1.0, mix(GRASS_TURF_SHADE, BLADE_TIP_VALUE, blade_height) * mix(0.96, 1.04, blade_tone),
		blade_near) * grass_sheen;
	color = mix(color, vec3(dot(color, vec3(0.2126, 0.7152, 0.0722))), scene_ambient_desaturation);
	// Darkened with the ground it grows from; blades carry no specular to turn glossy.
	float blade_roughness = 1.0;
	weather_wet_surface(weather_wetness(1.0), 1.0, color, blade_roughness);
	ALBEDO = color;
	ROUGHNESS = 1.0;
	SPECULAR = 0.0;
	IRRADIANCE = vec4(0.0, 0.0, 0.0, 1.0);
	RADIANCE = vec4(0.0, 0.0, 0.0, 1.0);
	EMISSION = color * ground_shadow_ambient * scene_ambient_light.rgb
		* mix(1.0, canopy_floor_sky_transmission, 1.0 - pow(1.0 - forest_cover, 2.0));
	grass_cloud_sun = weather_cloud_sun((INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz);
	if (vegetation_brush_enabled) {
		// The root is constant along each blade. Fragment position gives the edge a derivative.
		vec2 world_xz = (INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xz;
		apply_vegetation_brush(world_xz, ALBEDO, EMISSION);
	}

	if (terrain_brush_enabled) {
		// Use fragment XZ for the edge derivative and the blade's root for cut/fill.
		vec3 world = (INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz;
		world.y = root_position.y + 0.025;
		apply_terrain_brush(world, ALBEDO, EMISSION);
	}
	EMISSION += ALBEDO * (1.0 - METALLIC) * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL,
		NORMAL_MAP, NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
}

// The ground's light, not standard_light.gdshaderinc's: a blade of the ground's albedo must be
// the ground's colour under any sun, shadow and cloud, or the field reads as pale specks on a
// darker ground. The cloud shadow enters as in terrain_surface.gdshaderinc's light(), through
// weather_cloud_sun() on the directional term (`docs/terrain.md`, lighting rules).
void light() {
	float n_dot_l = min(dot(NORMAL, LIGHT), 1.0);
	if (LIGHT_IS_DIRECTIONAL) {
		// Clouds dim the sun only; weather_sun.w lets the moon pass untouched.
		float shadow_visibility = mix(clamp(ground_shadow_min_visibility, 0.0, 1.0), 1.0,
			clamp(ATTENUATION, 0.0, 1.0));
		float facing = clamp(n_dot_l, 0.0, 1.0);
		float soft_facing = terrain_relief_facing(mix(0.82, 1.0, facing), facing, LIGHT, INV_VIEW_MATRIX);
		DIFFUSE_LIGHT += ALBEDO * LIGHT_COLOR * ground_shadow_sun_strength * shadow_visibility
			* soft_facing * grass_cloud_sun;
	} else {
		// Local lights: Lambert diffuse at specular 0, with the grass's transmission: thin blades
		// pass a little back-facing light.
		DIFFUSE_LIGHT += LIGHT_COLOR * vec3(0.12, 0.16, 0.07) * max(-n_dot_l, 0.0) / PI * ATTENUATION;
		DIFFUSE_LIGHT += LIGHT_COLOR * (max(n_dot_l, 0.0) / PI) * ATTENUATION;
	}
}
