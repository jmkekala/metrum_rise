// SPDX-License-Identifier: GPL-3.0-or-later

// The cosmetic grass (`VEG-23`, `VEG-38`): three bent cards or six near tufts, each drawing
// a row of thin procedural blades. Meadow cards stand evenly, each on its own root; grain cards
// keep their cell's root on the field's rows. The blades take the ground's mean colour at their
// root and the ground's light, so they grow out of the turf the terrain draws under them
// (ground_grass.gdshaderinc) and fade into it with distance.
// Mesh contract (grass.gd `_card_mesh`): UV.x is the card's index in its cell, UV.y its height
// fraction; UV2.x is the vertex's offset across the card (-0.5 to 0.5 of its width) and UV2.y
// the same as 0 to 1.
shader_type spatial;
render_mode cull_disabled;

// The draw's first cell (x, z) and its columns. They follow the camera, so they are the instance's:
// set on the material they would have Godot fill its whole uniform block anew in every moving frame.
// Whole numbers in floats: the Compatibility renderer does not read an integer instance uniform.
instance uniform vec3 card_window = vec3(0.0, 0.0, 1.0);
// One set of cards per cell of this size. The near layer (grass.gd) draws a finer grid of its
// own, with its own hash salt, between the far layer's, and fades out by `near_fade_m.y`.
uniform float cell_m = 0.8;
uniform float far_radius_m = 0.0;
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
// The modelled forest floor's cover over its bounds (debug: understory_tiles.gd); the grass
// thins out where it stands. Zero bounds: none.
uniform sampler2D understory_mask : repeat_disable, filter_linear;
uniform vec4 understory_world_bounds = vec4(0.0);
// The floor's ring fade (understory_floor.gd FLOOR_FADE_M): the grass thins under the floor's share.
uniform vec2 understory_fade_m = vec2(1.0e9, 2.0e9);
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
// The ground's ambient floor for growing ground (terrain_surface.gdshaderinc).
global uniform vec4 scene_floor_ambient_light : source_color;
global uniform int peat_game_day;

#define GRASS_BAKED_WORLD_NOISE
#include "res://scripts/shaders/biome_class.gdshaderinc"
#include "res://scripts/shaders/understory_share.gdshaderinc"
#include "res://scripts/shaders/ground_grass.gdshaderinc"
#include "res://scripts/shaders/beach_edge.gdshaderinc"
#include "res://scripts/shaders/terrain_grain.gdshaderinc"
#include "res://scripts/shaders/water_contour.gdshaderinc"
#include "res://scripts/shaders/terrain_felled_mask.gdshaderinc"
#include "res://scripts/shaders/weather_wind.gdshaderinc"
#include "res://scripts/shaders/grass_wind.gdshaderinc"
#include "res://scripts/shaders/driven_press.gdshaderinc"
#include "res://scripts/shaders/weather_clouds.gdshaderinc"
#include "res://scripts/shaders/terrain_relief_light.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"
#include "res://scripts/shaders/grass_mask.gdshaderinc"
#include "res://scripts/shaders/road_surface_finnish.gdshaderinc"
#include "res://scripts/shaders/yard_edge.gdshaderinc"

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
varying flat float meadow;
varying flat float care;
varying flat vec3 root_color;
// Across the card in thin blades, and the card's seed.
varying vec3 card_blade;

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

// Reach of a card from its root in metres: the tallest stem with its lean, or the widest fan.
const float CARD_REACH_M = 3.0;
// How far roads and sites may cut or raise the ground from the height read for this test.
const float CARD_GRADE_M = 40.0;

// Whether any of a card at `root` can lie in the view: a test against the frustum's four sides.
bool card_in_view(vec3 root, mat4 view, mat4 projection) {
	vec4 eye = view * vec4(root, 1.0);
	mat4 rows = transpose(projection);
	vec3 up = view[1].xyz;
	for (int side = 0; side < 4; side++) {
		vec4 plane = rows[3] + (side % 2 == 0 ? rows[side / 2] : -rows[side / 2]);
		if (dot(plane, eye) < -CARD_REACH_M * length(plane.xyz) - CARD_GRADE_M * abs(dot(plane.xyz, up))) {
			return false;
		}
	}
	return true;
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
	int columns = int(card_window.z);
	ivec2 cell = ivec2(card_window.xy) + ivec2(INSTANCE_ID % columns, INSTANCE_ID / columns);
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
	// Stagger the main cards' retirement so the sward thins into the sparse layer.
	float end_m = even ? mix(47.0, 70.0, cell_random(cell, 607u + part_salt)) : 70.0;
	float density = 1.0 - smoothstep(mix(28.0, 45.0, field_cover), end_m, distance_m);
	bool sparse = far_radius_m > 0.0;
	if (sparse) {
		density = smoothstep(25.0, 46.0, distance_m)
			* (1.0 - smoothstep(68.0, far_radius_m, distance_m)) * (1.0 - field_cover);
	}
	if (near_fade_m.y > 0.0) {
		// Grain keeps the far layer's rows; a finer grid between them would break them.
		density = (1.0 - smoothstep(near_fade_m.x, near_fade_m.y, distance_m)) * (1.0 - field_cover);
	}
	// No meadow blade drops out with distance; each shrinks into the ground instead. Grain cells
	// thin out over their own range.
	// The window of cells runs all round the camera, so many cards stand beside or behind the view:
	// they end here, before the reads that place, thin and colour a card.
	bool keep = density > (even ? 0.0 : cell_random(cell, 113u))
		&& all(greaterThanEqual(patch_uv, vec2(0.0))) && all(lessThan(patch_uv, vec2(1.0)))
		&& card_in_view(root_position, VIEW_MATRIX, PROJECTION_MATRIX);
	blade_near = density;
	blade_tone = 0.5;
	meadow = 0.0;
	vec4 growth = vec4(0.0);
	care = 0.0;
	root_color = vec3(0.0);
	float maintained_height = 0.0;
	float drain = 0.0;
	float tall_shade = 0.0;
	vec3 state = vec3(1.0, 0.0, 0.0);
	float edge_growth = 0.0;
	forest_cover = 0.0;
	grass_sheen = 1.0;
	blade_height = UV.y;
	if (keep) {
		vec2 water_uv = (watermap_inner_sample_offset_texels
			+ patch_uv * (watermap_inner_sample_size_texels - 1.0) + 0.5) / watermap_texture_size;
		vec2 mask_uv = (xz - mask_world_bounds.xy) / mask_world_bounds.zw;
		// A footprint guard also keeps blade roots off narrow paths and mesh-cut site edges.
		vec2 guard = vec2(0.4) / mask_world_bounds.zw;
		vec3 pp = grass_mask_read(textureLod(surface_mask, mask_uv + guard, 0.0).rgb);
		vec3 mm = grass_mask_read(textureLod(surface_mask, mask_uv - guard, 0.0).rgb);
		vec3 pm = grass_mask_read(textureLod(surface_mask, mask_uv + vec2(guard.x, -guard.y), 0.0).rgb);
		vec3 mp = grass_mask_read(textureLod(surface_mask, mask_uv + vec2(-guard.x, guard.y), 0.0).rgb);
		float natural = min(min(pp.r, mm.r), min(pm.r, mp.r));
		drain = max(natural - 1.0, 0.0);
		// The graded ground's rise against the source heightmap, a cut's negative, as the terrain
		// draws it beside roads and building sites. The four taps, 0.8 m apart on each axis, give
		// its height at the root and its slope; blades on a cut or fill stand on it, not in the air.
		vec4 delta = vec4(pp.g, mm.g, pm.g, mp.g);
		surface.x += dot(delta, vec4(0.25));
		surface.yz += vec2(delta.x + delta.z - delta.y - delta.w,
			delta.x + delta.w - delta.y - delta.z) / 1.6;
		root_position.y = surface.x - 0.025;
		// Up to a yard's edge, though: there the mask is open on both sides, and the distance at the
		// root itself decides, with the flecks the ground draws, which draw back to the edge as a pixel
		// grows on the ground (`RENDER-108`).
		vec3 at_root = grass_mask_read(textureLod(surface_mask, mask_uv, 0.0).rgb);
		float soft_m = grass_mask_soft_m(at_root);
		float ragged = 0.0;
		if (soft_m > 0.0 && at_root.b <= GRASS_ROOT_SOFT_M) {
			vec3 to_camera = CAMERA_POSITION_WORLD - root_position;
			float pixel_m = yard_pixel_at(-(VIEW_MATRIX * vec4(root_position, 1.0)).z,
				to_camera.y - dot(surface.yz, to_camera.xz), 2.0 / (abs(PROJECTION_MATRIX[1][1]) * VIEWPORT_SIZE.y));
			ragged = yard_ragged(xz, 0.0) * yard_fade(pixel_m, length(to_camera));
		}
		bool clear_of_yard = grass_root_clear(at_root.b, soft_m, ragged);
		vec2 land_uv = (xz - land_cover_world_bounds.xy) / max(land_cover_world_bounds.zw, vec2(0.001));
		vec4 land = textureLod(land_cover_texture, land_uv, 0.0);
		float cover = land.r;
		if (even) {
			growth = grass_growth(xz, land_uv, land_cover_world_bounds.zw, weather_sun.xyz, tall_shade);
			care = growth.r;
			state = grass_states(care);
			maintained_height = mix(growth.g * 2.55, mix(0.10, 0.06, state.z), smoothstep(0.32, 0.62, care));
		}
		// Keep the crushed shoulder clear only where there is exposed rock.
		if (land.a > 0.16) {
			vec2 reach = vec2(1.32) / mask_world_bounds.zw;
			natural = min(natural, min(
				min(textureLod(surface_mask, mask_uv + reach, 0.0).r, textureLod(surface_mask, mask_uv - reach, 0.0).r),
				min(textureLod(surface_mask, mask_uv + vec2(reach.x, -reach.y), 0.0).r,
					textureLod(surface_mask, mask_uv + vec2(-reach.x, reach.y), 0.0).r)));
		}
		forest_cover = cover * smoothstep(0.35, 0.7, cover) * (1.0 - field_cover);
		// Where the terrain draws forest floor, no blade grows, whether or not the 3D floor has
		// loaded there yet: the floor's cover mask alone let a fast zoom into a forest show a sward
		// first. The share is the terrain's own (understory_share.gdshaderinc).
		// Draw one floor/open choice per clump, independent of blade rejection.
		vec3 floor_mix = floor_weights(xz);
		int floor_set = cell_random(cell, 443u + part_salt) < floor_mix.r ? 0 : -1;
		edge_growth = 4.0 * floor_mix.r * (1.0 - floor_mix.r);
		meadow = float(even && floor_set < 0 && cover < 0.35);
		float floor_ground = biome_world_bounds.z > 0.0 ? understory_share_at(xz, land, floor_set) : 0.0;
		// The resident mask can uncover a gap between shrubs even under a closed crown.
		// Keep only scattered, low blades in actual skylights, independent of floor streaming.
		float skylight = 1.0 - smoothstep(0.025, 0.18, cover);
		float root_share = mix(1.0, 0.24, forest_cover);
		if (even && floor_set >= 0) {
			root_share = 0.14 * skylight;
			forest_cover = 0.72 + 0.28 * (1.0 - skylight);
		}
		// The 3D floor's cover mask, where one is set, near the camera: in the game the floor's
		// share of the same field, never above floor_ground; a look-dev scene without the biome
		// field thins by it alone. One draw against the larger, so a blade is not rejected twice.
		if (understory_world_bounds.z > 0.0) {
			vec2 floor_uv = (xz - understory_world_bounds.xy) / understory_world_bounds.zw;
			if (all(greaterThanEqual(floor_uv, vec2(0.0))) && all(lessThan(floor_uv, vec2(1.0)))) {
				float near = 1.0 - smoothstep(understory_fade_m.x, understory_fade_m.y,
					distance(root_position, MAIN_CAM_INV_VIEW_MATRIX[3].xyz));
				// A resident lattice resolves the actual slab edge. The coarse
				// field above protects unstreamed patches during fast moves.
				ivec2 cell_uv = ivec2(floor_uv * vec2(textureSize(understory_mask, 0)) - 0.5);
				float local = texelFetch(understory_mask, cell_uv, 0).r;
				if (local > 0.0) {
					float soil = textureLod(understory_mask, floor_uv, 0.0).r;
					floor_ground = mix(floor_ground, local == 1.0 ? 1.0 : soil, near);
				}
			}
		}
		// Cutting the grass never opens a hole in the rock, water or paving masks.
		// Sparse low tufts in the feathered margin under roadside crowns.
		float mown = smoothstep(0.0, 0.53, care);
		float margin = smoothstep(0.02, 0.20, care) * (1.0 - mown) * forest_cover;
		root_share = mix(root_share, 0.72, margin);
		maintained_height = mix(maintained_height, 0.18, margin);
		// Mown blades stop where the terrain's turf detail ends (grass_turf_near); only rough
		// grass reaches on towards the sparse layer, so a lawn seen from above draws no more cards.
		density = mix(density, min(density, grass_turf_near(distance_m)), mown);
		blade_near = density;
		meadow *= 1.0 - mown;
		forest_cover *= 1.0 - mown;
		root_share *= mix(1.0, 0.43 + 0.57 * growth.b, meadow);
		root_share = mix(root_share, mix(0.76, 1.0, state.z), mown) * (1.0 - max(growth.a, 0.0) * 0.67);
		// No grass on a beach (VEG-58): it ends by the ground's own edge, the last tufts out on the
		// sand.
		float sand = 1.0 - textureLod(grass_care, land_uv, 0.0).a;
		if (sand > 0.0) {
			root_share *= 1.0 - beach_edge(sand - BEACH_TUFT_REACH, xz, 0.0);
		}
		if (land.a < 0.10) floor_ground *= 1.0 - max(mown, margin);
		keep = cell_random(cell, 347u + part_salt) >= floor_ground && natural > 0.99 && clear_of_yard
			// Dry where the water as drawn does not reach: the bilinear depth is above zero over
			// the whole cell beside a wet sample, which left a bare band up to 8 m wide inland.
			&& terrain_bed_depth(water_uv, surface.x) < 0.0
			&& dot(surface.yz, surface.yz) < 0.36
			&& overlay_at(coal_pit_texture, coal_pit_overlay_world_bounds, xz) < 0.01
			&& overlay_at(peat_field_texture, peat_field_world_bounds, xz) < 0.01
			&& (field_cover > 0.5 || uncut_or_regrown(xz))
			&& cell_random(cell, 197u + part_salt) < root_share
			// The sparse far tufts are rough grass; mown turf is the terrain's own (ground_grass).
			&& !(sparse && mown > 0.25)
			&& density > 0.0;
	}
	if (keep) {
		// Grain stands 0.8 to 1 m. Meadow height follows its patch (tall where the meadow is
		// drier), with shorter and taller stems interleaved; lower on the forest floor.
		float height = mix(0.8, 1.0, cell_random(cell, 257u));
		if (even) {
			blade_tone = grass_patch(xz);
			// Colour is constant over a tuft. Evaluate it at the vertices instead
			// of repeating the terrain material for every surviving blade pixel.
			float macro = macro_variation(root_position.xz);
			vec3 color = terrain_surface_color(root_position.y, macro, 0.0);
			color = apply_natural_land_variation(color, root_position.xz, 0.0, 0.0, 0.0, 0.0, 0.0);
			color = cared_turf(grass_ground_mean(color, root_position, blade_tone), growth,
				tall_shade, distance_m);
			color *= mown_pattern(root_position.xz, care, growth.b, max(log2(distance_m * 0.06), 0.0));
			vec3 floor_color = mix(vec3(0.26, 0.33, 0.20), vec3(0.25, 0.37, 0.24), macro);
			floor_color *= dot(color, vec3(0.2126, 0.7152, 0.0722)) / dot(floor_color, vec3(0.2126, 0.7152, 0.0722));
			root_color = mix(color, floor_color * 0.72, forest_cover);
			float stem = cell_random(cell, 229u + part_salt);
			float tall = mix(0.57, 1.06, blade_tone) * mix(0.64, 1.27, stem) * mix(0.62, 1.55, growth.b);
			// Longer unmown stems among the last shrubs. Care below still sets the cut.
			tall = min(tall * (1.0 + 0.42 * edge_growth), 1.9);
			height = mix(mix(0.27, 0.48, blade_tone) * mix(0.9, 1.1, stem), tall, meadow)
				* mix(1.0, 0.55, forest_cover) * smoothstep(0.0, 0.85, density);
			float cut = maintained_height * (1.0 - 0.38 * max(growth.a, 0.0))
				* (1.0 + (stem + growth.b - 1.0) * (1.0 - smoothstep(0.62, 0.95, care)));
			// A poor lawn's weeds stand up out of the cut.
			cut += state.y * smoothstep(0.48, 0.80, growth.b) * mix(0.05, 0.22, stem);
			cut *= smoothstep(0.0, 0.85, density);
			height = mix(height, cut, smoothstep(0.0, 0.60, care));
			if (drain > 0.0) {
				height *= 1.0 + 0.22 * smoothstep(0.0, 0.28, drain)
					- weather_rain.z * smoothstep(0.36, 0.47, drain);
			}
		}
		float angle = cell_random(cell, 293u + part_salt) * TAU;
		mat2 turn = mat2(vec2(cos(angle), sin(angle)), vec2(-sin(angle), cos(angle)));
		// A card spans most of its cell; its row of thin blades is drawn in fragment(). A meadow
		// card stands alone about its own root, on its own angle; grain's three cross at their
		// cell's root.
		float card_width = sparse ? mix(0.80, 1.15, meadow) : cell_m * CARD_WIDTH_CELLS;
		if (even) {
			float close = 1.0 - smoothstep(5.0, 19.0, distance_m);
			card_width *= near_fade_m.y > 0.0 ? 0.54 : mix(1.0, 0.57, close);
		}
		float blades = even ? mix(58.0, 98.0, care) : CARD_BLADES_PER_M;
		// Interpolate physical distance across the fan, then divide by its width
		// in fragment(). Linear UVs alone kink blades on the quad diagonal.
		float spread = mix(1.0, 0.34 + 0.89 * UV.y, (1.0 - field_cover) * blade_near);
		card_blade = vec3(UV2.y * card_width * blades * spread,
			cell_random(cell, 331u + part * 7919u) * 64.0, spread);
		vec2 blade_xz = even ? turn[0] * (UV2.x * card_width * spread) : turn * (VERTEX.xz * card_width);
		float root_slope_y = dot(surface.yz, blade_xz);
		// The blades bend downwind on the wind's travelling wave (grass_wind_lean).
		vec2 downwind = weather_wind_direction / max(length(weather_wind_direction), 0.0001);
		float storminess = weather_storminess();
		float wave;
		float lean = grass_wind_lean(xz, wave);
		lean *= mix(1.0, 0.35, forest_cover) * mix(1.0, 1.2, field_cover);
		lean = min(lean, 1.15);
		float pressed = 0.0;
		if (rotor_wind.w > 0.0) {
			vec2 wash = rotor_wind_at(root_position);
			// Soft blades lie flat where a puff passes, and their backs catch the sky.
			pressed = length(wash);
			vec2 pushed = rotor_wind_lean(downwind * lean, wash * 1.3, root_position);
			lean = length(pushed);
			downwind = pushed / max(lean, 0.0001);
		}
		float bend = lean * UV.y;
		// Each clump arches in its own plane even in still air. The two halves
		// splay apart towards the tip without moving the roots.
		float arch = (cell_random(cell, 503u + part_salt) - 0.5) * (1.0 - field_cover);
		blade_xz += turn[1] * arch * height * UV.y * UV.y * mix(0.65, 1.40, care);
		blade_xz += downwind * sin(bend) * height * UV.y;
		vec3 world = root_position + vec3(blade_xz.x, root_slope_y + cos(bend) * height * UV.y, blade_xz.y);
		world = driven_pressed(world, root_position.y + root_slope_y);
		VERTEX = world - MODEL_MATRIX[3].xyz;
		// The ground's own normal under a soft tip tilt that makes rolling light waves, so a
		// slope's blades take the light its ground takes and no card reads as a paper fin.
		NORMAL = normalize(vec3(-surface.y - downwind.x * sin(bend) * 0.65, 1.0,
			-surface.z - downwind.y * sin(bend) * 0.65));
		grass_sheen = 1.0 + storminess * (wave - 0.5) * 0.16
			+ pressed * (1.6 * pressed - 0.8);
	} else {
		// Degenerate triangles: nothing to rasterize, test or discard.
		VERTEX = root_position - MODEL_MATRIX[3].xyz;
		card_blade = vec3(0.0, 0.0, 1.0);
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
	float across = card_blade.x / card_blade.z;
	float blade_px = max(fwidth(across), 1e-4);
	float slot_w = exp2(ceil(log2(max(blade_px * 1.5, 1.0))));
	float slot_x = across / slot_w;
	float lawn_flowers = field_cover > 0.5 ? 0.0 : grass_states(care).y;
	float cover = 0.0;
	float blade_id = 0.0;
	float relative_tip = 0.0;
	vec2 head = vec2(0.0);
	vec2 on_head = vec2(0.0);
	for (float k = -1.0; k <= 1.0; k += 1.0) {
		float slot = floor(slot_x) + k;
		vec2 h = hash22(vec2(slot + card_blade.y * 17.0, slot_w * 3.0 + card_blade.y));
		float top = mix(mix(0.38, 0.91, smoothstep(0.0, 0.70, care)), 1.0, h.x);
		if (field_cover > 0.5) top = mix(0.55, 1.0, h.x);
		float t = blade_height / top;
		// Groups of four emerge from close roots and fan out. Keep the centre
		// within the neighbouring slots so the three taps cover every blade.
		float fan = fract((slot + 0.5) * 0.25 + card_blade.y) - 0.5;
		float curve = (h.y - 0.5) * (0.32 + t * (0.64 + 0.94 * t));
		float centre = slot + 0.5 + curve + fan * (1.28 * t - 0.84);
		float width = mix(0.21, 0.35, h.y) * mix(1.0 - 0.31 * forest_cover, 1.48, care);
		float half_width = width * max(0.0, 1.0 - t * t);
		if (field_cover > 0.5) {
			centre = slot + 0.5 + (h.y - 0.5) * (0.5 + 1.6 * t * t);
			half_width = mix(0.36, 0.05, t) * step(t, 1.0);
		}
		// An irregular broken panicle, with a different length on each stem.
		float tip = (1.0 - t) * mix(8.0, 14.0, h.y);
		float branch = abs(fract(tip * 3.0 + h.y) - 0.5);
		float spike = max(0.0, 1.0 - abs(tip - 0.5) * 2.0) * step(0.90 - 0.09 * blade_tone, h.x);
		// A round head about 3 cm across on a tall stem or a mown one.
		float petal = (t - 1.0) * mix(75.0, 9.0, lawn_flowers) + 1.0;
		float bloom = sqrt(max(0.0, 1.0 - petal * petal)) * step(0.995, h.x);
		half_width += meadow * ((0.09 + 0.33 * branch) * spike + 0.72 * bloom)
			+ lawn_flowers * 0.8 * bloom;
		float c = half_width - abs(slot_x - centre);
		if (c > cover) {
			cover = c;
			blade_id = h.x;
			relative_tip = t;
			head = vec2(spike, bloom);
			on_head = vec2((slot_x - centre) / 0.72, petal);
		}
	}
	if (cover <= 0.0) {
		discard;
	}
	vec3 color = root_color;
	if (field_cover > 0.5) {
		color = terrain_grain_field_color(root_position.xz);
		color *= mix(GRAIN_BASE_TINT, GRAIN_TIP_TINT, blade_height);
		color = mix(vec3(dot(color, vec3(0.2126, 0.7152, 0.0722))), color, GRAIN_BLADE_SATURATION);
	}
	// A card's thin blades differ a little among themselves.
	color *= mix(0.93 - 0.08 * care, 1.07 + 0.04 * care, blade_id);
	color *= mix(1.0, mix(mix(0.57, 0.72, grass_states(care).z), 1.12 - 0.20 * care, sqrt(relative_tip)), blade_near * (1.0 - field_cover));
	// Drier tips where the patch is tall; grain is its own colour.
	vec3 dry = color * vec3(1.18, 1.10, 0.72);
	color = mix(color, dry, (0.05 + 0.2 * blade_tone) * blade_height * (1.0 - field_cover) * blade_near);
	color = mix(color, vec3(0.45, 0.35, 0.19), meadow * blade_near * head.x);
	// Buttercup and dandelion yellow, or the white of cow parsley and oxeye, one kind a card.
	bool yellow = lawn_flowers > 0.0 || fract(card_blade.y * 7.31) < 0.42;
	float from_eye = length(on_head);
	// Up close a white head is a ring of petals, not a disc.
	if (!yellow && head.y > 0.0 && slot_w <= 1.0
			&& from_eye > 0.70 + 0.34 * abs(cos(atan(on_head.y, on_head.x) * 5.5 + blade_id * 40.0))) {
		discard;
	}
	vec3 petals = yellow
		? vec3(0.74, 0.55, 0.08) : vec3(0.84, 0.82, 0.70);
	color = mix(color, petals, max(meadow, lawn_flowers) * blade_near * min(1.0, head.y * 3.0));
	// The yellow eye of a daisy.
	color = mix(color, vec3(0.62, 0.46, 0.08), meadow * blade_near * step(0.001, head.y)
		* (1.0 - smoothstep(0.30, 0.40, from_eye)));
	// From the sward's shade at the base, the ground's own value under the blades, to a light tip,
	// toned by the patch; a blade that has shrunk with distance is the ground's mean colour.
	color *= mix(1.0, mix(GRASS_TURF_SHADE, BLADE_TIP_VALUE, blade_height) * mix(0.96, 1.04, blade_tone),
		blade_near) * grass_sheen;
	// No night desaturation, as on the ground it grows from (terrain_surface.gdshaderinc).
	// Darkened with the ground it grows from; blades carry no specular to turn glossy.
	float blade_roughness = 1.0;
	weather_wet_surface(weather_wetness(1.0), 1.0, color, blade_roughness);
	ALBEDO = color;
	ROUGHNESS = 1.0;
	SPECULAR = 0.0;
	// The ground's ambient floor, under the contact shadow as the ground's is.
	IRRADIANCE = vec4(ground_shadow_ambient * scene_floor_ambient_light.rgb
		* mix(1.0, canopy_floor_sky_transmission, 1.0 - pow(1.0 - forest_cover, 2.0)), 1.0);
	RADIANCE = vec4(0.0, 0.0, 0.0, 1.0);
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
