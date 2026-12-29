// Shared terrain/site grass palette, world-space detail and authored hillshade.

uniform sampler2D terrain_grass_albedo : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D terrain_grass_height : hint_default_black, filter_linear_mipmap_anisotropic, repeat_enable;
uniform float hillshade_azimuth_deg = 315.0;
uniform float hillshade_altitude_deg = 38.0;
uniform float hillshade_strength = 0.22;
uniform float hillshade_ambient = 0.62;
uniform float hillshade_contrast = 1.10;
uniform vec3 hillshade_shadow_tint : source_color = vec3(0.82, 0.88, 0.90);
uniform vec3 hillshade_light_tint : source_color = vec3(1.00, 0.99, 0.94);
uniform float terrain_macro_variation_strength = 0.10;
uniform vec3 terrain_grass_tint : source_color = vec3(0.22, 0.42, 0.16);
uniform float terrain_grass_tint_strength = 0.0;
uniform float terrain_grass_albedo_strength = 0.90;
uniform float terrain_grass_macro_scale = 0.018;
uniform float terrain_grass_mid_scale = 0.065;
uniform float terrain_grass_macro_strength = 0.58;
uniform float terrain_grass_mid_strength = 0.80;
uniform float terrain_grass_micro_strength = 0.50;
// Preserve the photo's chroma; the old fixed 3.0 gain clipped it into fluorescent green.
uniform float terrain_grass_chroma_gain = 1.15;
uniform float terrain_natural_variation_strength = 0.18;
uniform float terrain_meadow_mottle_strength = 0.08;
uniform float terrain_grass_detail_scale = 0.34;
uniform float terrain_grass_detail_strength = 0.58;
uniform float terrain_grass_height_detail_strength = 0.24;
uniform float terrain_grass_detail_fade_start = 0.08;
uniform float terrain_grass_detail_fade_end = 0.90;

float hash12(vec2 p) {
	vec3 p3 = fract(vec3(p.xyx) * 0.1031);
	p3 += dot(p3, p3.yzx + 33.33);
	return fract((p3.x + p3.y) * p3.z);
}

// The noise that repeats nowhere, for what Rust computes too (beach_litter.rs).
float noise2d_hashed(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	float a = hash12(i);
	float b = hash12(i + vec2(1.0, 0.0));
	float c = hash12(i + vec2(0.0, 1.0));
	float d = hash12(i + vec2(1.0, 1.0));
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

#if CURRENT_RENDERER != RENDERER_COMPATIBILITY
// hash12 of the lattice points -256 to 255 on both axes, 8 bits, repeating past them: noise2d's
// four corners in one read instead of four hashes, which over the ground cost more than its photos
// (`RENDER-124`). The blend between them stays in full precision, as a filtered read's would not.
global uniform sampler2D lattice_hash : filter_nearest, repeat_enable;
#endif

float noise2d(vec2 p) {
#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
	return noise2d_hashed(p);
#else
	vec2 i = floor(p);
	vec2 f = fract(p);
	// Gathered counter-clockwise from the upper left: (0, 1), (1, 1), (1, 0), (0, 0).
	vec4 corners = textureGather(lattice_hash, (i + 1.0) / 512.0);
	float a = corners.w;
	float b = corners.z;
	float c = corners.x;
	float d = corners.y;
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
#endif
}

vec2 hash22(vec2 p) {
	return vec2(
		hash12(p),
		hash12(p + vec2(19.19, 73.31))
	);
}

float warped_noise(vec2 world_xz, float scale, vec2 offset) {
	vec2 warp = vec2(
		noise2d(world_xz * 0.0007 + offset),
		noise2d(world_xz * 0.0007 + offset + vec2(37.0, 19.0))
	) - vec2(0.5);
	return noise2d((world_xz + warp * 180.0) * scale + offset * 0.37);
}

// Position-only noise fields. Their lattices are 167 m or coarser, so a shader that defines
// GRASS_BAKED_WORLD_NOISE reads all four from one world texture that terrain_world_noise.gd bakes
// with these *_live functions once per world, instead of 13 noise evaluations per pixel.
float macro_variation_live(vec2 world_xz) {
	float a = noise2d(world_xz * 0.0014 + vec2(17.0, 3.0));
	float b = noise2d(world_xz * 0.0045 + vec2(41.0, 29.0));
	return clamp(a * 0.7 + b * 0.3, 0.0, 1.0);
}

float land_variation_broad_live(vec2 world_xz) {
	return warped_noise(world_xz, 0.0010, vec2(5.0, 71.0));
}

float land_variation_mid_live(vec2 world_xz) {
	return warped_noise(world_xz, 0.0036, vec2(23.0, 11.0));
}

float meadow_broad_live(vec2 world_xz) {
	return warped_noise(world_xz, 0.006, vec2(83.0, 17.0));
}

#ifdef GRASS_BAKED_WORLD_NOISE
// RGBA = macro, land broad, land mid, meadow broad; bounds = world min XZ, world size.
global uniform sampler2D grass_world_noise : filter_linear;
global uniform vec4 grass_world_noise_bounds;

vec4 grass_world_noise_at(vec2 world_xz) {
	return texture(grass_world_noise, (world_xz - grass_world_noise_bounds.xy) / grass_world_noise_bounds.zw);
}

float macro_variation(vec2 world_xz) {
	return grass_world_noise_at(world_xz).r;
}

float land_variation_broad(vec2 world_xz) {
	return grass_world_noise_at(world_xz).g;
}

float land_variation_mid(vec2 world_xz) {
	return grass_world_noise_at(world_xz).b;
}

float meadow_broad(vec2 world_xz) {
	return grass_world_noise_at(world_xz).a;
}
#else
float macro_variation(vec2 world_xz) {
	return macro_variation_live(world_xz);
}

float land_variation_broad(vec2 world_xz) {
	return land_variation_broad_live(world_xz);
}

float land_variation_mid(vec2 world_xz) {
	return land_variation_mid_live(world_xz);
}

float meadow_broad(vec2 world_xz) {
	return meadow_broad_live(world_xz);
}
#endif

vec3 apply_natural_land_variation(
	vec3 color,
	vec2 world_xz,
	float slope,
	float ruggedness,
	float rock_mask,
	float cliff_face,
	float shore_mask
) {
	float broad = land_variation_broad(world_xz);
	float mid = land_variation_mid(world_xz);
	float mottle = noise2d(world_xz * 0.018 + vec2(59.0, 7.0));
	float land_mask = clamp((1.0 - rock_mask) * (1.0 - cliff_face) * (1.0 - shore_mask * 0.65), 0.0, 1.0);
	float open_mask = smoothstep(0.54, 0.86, broad) * (1.0 - ruggedness * 0.45);
	float cool_mask = smoothstep(0.18, 0.72, 1.0 - broad) * smoothstep(0.32, 0.78, mid);
	float scrub_mask = smoothstep(0.45, 0.90, mid) * smoothstep(0.02, 0.22, slope + ruggedness * 0.25);
	vec3 dry_open_tint = vec3(1.08, 1.05, 0.90);
	vec3 cool_meadow_tint = vec3(0.84, 1.04, 0.86);
	vec3 scrub_tint = vec3(0.88, 0.96, 0.78);
	float strength = clamp(terrain_natural_variation_strength, 0.0, 1.0) * land_mask;
	color = mix(color, color * dry_open_tint, open_mask * strength);
	color = mix(color, color * cool_meadow_tint, cool_mask * strength * 0.85);
	color = mix(color, color * scrub_tint, scrub_mask * strength * 0.70);
	color *= mix(1.0, mix(0.94, 1.06, mottle), clamp(terrain_meadow_mottle_strength, 0.0, 1.0) * land_mask);
	return color;
}

vec3 terrain_surface_color(float world_elevation, float macro_mask, float ruggedness) {
	// Rotated into the hue band measured from the reference photographs, luminance and
	// saturation preserved; see grass_meadow_variation for the measurement. dry_open was
	// already at hue 60 and is unchanged.
	vec3 dry_lowland = mix(vec3(0.442, 0.467, 0.276), vec3(0.365, 0.386, 0.226), macro_mask);
	vec3 inland_base = mix(vec3(0.318, 0.355, 0.168), vec3(0.265, 0.296, 0.139), macro_mask);
	vec3 dry_open = mix(vec3(0.38, 0.38, 0.25), vec3(0.32, 0.34, 0.22), macro_mask);
	vec3 conifer_dark = mix(vec3(0.164, 0.195, 0.093), vec3(0.213, 0.252, 0.121), macro_mask);
	vec3 upland = mix(vec3(0.30, 0.31, 0.23), vec3(0.36, 0.34, 0.25), macro_mask);
	vec3 snow = vec3(0.93, 0.94, 0.96);

	float lowland_bias = 1.0 - smoothstep(-60.0, 120.0, world_elevation);
	float upland_bias = smoothstep(260.0, 900.0, world_elevation);
	float alpine_bias = smoothstep(1500.0, 2200.0, world_elevation);

	// Dry terrain at elevation 0 is still land. Water color only comes from the
	// water renderer, so blank/test maps must not look like a flooded slab.
	vec3 color = mix(inland_base, dry_lowland, lowland_bias * 0.82);
	color = mix(color, dry_open, lowland_bias * 0.10);
	color = mix(color, conifer_dark, ruggedness * 0.34);
	color = mix(color, upland, upland_bias * 0.46);
	color = mix(color, snow, alpine_bias);
	vec3 macro_tint = mix(vec3(1.03, 1.01, 0.97), vec3(0.92, 1.01, 0.95), macro_mask);
	color *= mix(vec3(1.0), macro_tint, terrain_macro_variation_strength);
	float grass_tint_mask = 1.0 - alpine_bias;
	color = mix(
		color,
		terrain_grass_tint,
		clamp(terrain_grass_tint_strength, 0.0, 1.0) * grass_tint_mask
	);
	return color;
}

vec2 stochastic_grass_offset(vec2 cell, float salt) {
	return hash22(cell + vec2(salt, salt * 1.61803398875)) * 43.0;
}

// The layers' photo read. `footprint` is how much of the texture a pixel spans, for a read in a
// branch, where screen derivatives are undefined (road_edge_grass.gdshaderinc); 0 takes the mip
// from the derivatives.
vec4 grass_photo(sampler2D photo, vec2 uv, float footprint) {
	if (footprint > 0.0) {
		return textureLod(photo, uv, max(log2(float(textureSize(photo, 0).x) * footprint), 0.0));
	}
	return texture(photo, uv);
}

vec3 sample_grass_albedo_stochastic(vec2 uv, float salt, float footprint) {
	vec2 cell = floor(uv);
	vec2 local = fract(uv);
	vec2 blend = local * local * (3.0 - 2.0 * local);
	vec2 offset_00 = stochastic_grass_offset(cell, salt);
	vec2 offset_10 = stochastic_grass_offset(cell + vec2(1.0, 0.0), salt);
	vec2 offset_01 = stochastic_grass_offset(cell + vec2(0.0, 1.0), salt);
	vec2 offset_11 = stochastic_grass_offset(cell + vec2(1.0, 1.0), salt);
	vec3 sample_00 = grass_photo(terrain_grass_albedo, uv + offset_00, footprint).rgb;
	vec3 sample_10 = grass_photo(terrain_grass_albedo, uv + offset_10, footprint).rgb;
	vec3 sample_01 = grass_photo(terrain_grass_albedo, uv + offset_01, footprint).rgb;
	vec3 sample_11 = grass_photo(terrain_grass_albedo, uv + offset_11, footprint).rgb;
	return mix(
		mix(sample_00, sample_10, blend.x),
		mix(sample_01, sample_11, blend.x),
		blend.y
	);
}

vec3 sample_grass_albedo_stochastic(vec2 uv, float salt) {
	return sample_grass_albedo_stochastic(uv, salt, 0.0);
}

vec3 sample_grass_albedo_cross(vec2 world_xz, float scale) {
	vec2 detail_uv = world_xz * scale;
	vec2 cross_uv = mat2(vec2(0.80, 0.60), vec2(-0.60, 0.80))
		* world_xz
		* (scale * 0.71)
		+ vec2(31.7, 11.3);
	vec3 detail = texture(terrain_grass_albedo, detail_uv).rgb;
	vec3 cross = texture(terrain_grass_albedo, cross_uv).rgb;
	return mix(detail, cross, 0.35);
}

float sample_grass_height_cross(vec2 world_xz, float scale, float footprint_m) {
	vec2 detail_uv = world_xz * scale;
	vec2 cross_uv = mat2(vec2(0.80, 0.60), vec2(-0.60, 0.80))
		* world_xz
		* (scale * 0.71)
		+ vec2(31.7, 11.3);
	float detail = grass_photo(terrain_grass_height, detail_uv, footprint_m * scale).r;
	float cross = grass_photo(terrain_grass_height, cross_uv, footprint_m * scale).r;
	return mix(detail, cross, 0.35);
}

float sample_grass_height_cross(vec2 world_xz, float scale) {
	return sample_grass_height_cross(world_xz, scale, 0.0);
}

// Shared by the ground and the standing blades. The patch worker omits wild fields.
uniform sampler2D grass_care : hint_default_black, repeat_disable, filter_linear;

// The three looks on the one care scale (grass.rs): meadow at 0, a poor lawn about 0.65, a kept
// lawn at 1. A road verge (0.42) lies between the first two. x: meadow, y: poor, z: kept.
vec3 grass_states(float care) {
	float kept = smoothstep(0.70, 0.95, care);
	return vec3(1.0 - smoothstep(0.02, 0.34, care), smoothstep(0.36, 0.60, care) * (1.0 - kept), kept);
}

// How full the turf stands at a point, 0..1: tussocks a couple of metres across (`tuft`) on broader
// swells (`bank`).
float grass_fullness(vec2 xz, out float tuft, out float bank) {
	vec2 local = mat2(vec2(0.8, 0.6), vec2(-0.6, 0.8)) * xz;
	tuft = noise2d(local * 1.73);
	bank = noise2d(xz * 0.43 + vec2(3.0, 7.0));
	return smoothstep(0.16, 0.84, mix(tuft, bank, 0.56));
}

// A shared world-space sample for blades and ground. RG are care and height, B is local
// fullness (tussocks of a meadow, weeds of a poor lawn, nearly even on a kept one), A is
// thinning where a poor lawn is worn, or below zero the share of a kept lawn's own edge, which
// takes the kept lawn's colour at any care. `sun` is the unit direction to the sun; `shade` is how far
// taller grass on that side shades this point, which draws the foot of a meadow's edge.
vec4 grass_growth(vec2 xz, vec2 uv, vec2 span, vec3 sun, out float shade) {
	shade = 0.0;
	float tuft;
	float bank;
	float fullness = grass_fullness(xz, tuft, bank);
	if (textureSize(grass_care, 0).x <= 1) return vec4(0.0, 0.0, fullness, 0.0);
	// Offset the cut within the padded care field. Actual paving, slab and water
	// tests always use the undisplaced position.
	float drift = noise2d(xz * 0.19 + vec2(17.0, 9.0));
	vec2 edge = (vec2(bank, drift) - 0.5) * 1.5 + (tuft - 0.5) * 0.9;
	vec2 at = uv + edge / max(span, vec2(1.0));
	vec2 cut = textureLod(grass_care, at, 0.0).rg;
	if (cut.r <= 0.0) return vec4(0.0, cut.g, fullness, 0.0);
	// The field ramps over metres; the mown edge does not. Straight from meadow to kept lawn the
	// ramp would cross the poor lawn's care: there the grass is taller than a poor lawn's for the
	// same care (the anchors of `Biome::grass_care`), so that edge steps over it.
	float poor_height = cut.r < 0.647 ? 0.2353 - 0.2909 * cut.r : 0.0471 - 0.0555 * (cut.r - 0.647);
	float kept_height = 0.2353 - 0.2078 * cut.r;
	float to_kept = clamp((cut.g - poor_height) / max(kept_height - poor_height, 0.004), 0.0, 1.0);
	to_kept = smoothstep(0.3, 0.6, to_kept) * step(cut.r, 0.96);
	cut.r = mix(cut.r * smoothstep(0.08, 0.32, cut.r), smoothstep(0.28, 0.50, cut.r), to_kept);
	vec3 state = grass_states(cut.r);
	if (state.x < 1.0 && sun.y > 0.05) {
		vec2 reach = sun.xz / max(length(sun.xz), 0.001) * 1.7;
		float taller = textureLod(grass_care, at + reach / max(span, vec2(1.0)), 0.0).g - cut.g;
		shade = smoothstep(0.03, 0.14, taller) * (1.0 - state.x) * smoothstep(0.05, 0.2, sun.y);
	}
	// A broken trail and bare spots a few metres across, soft-edged and patchy.
	float track = 1.0 - smoothstep(0.004, 0.052, abs(drift + 0.09 * (tuft - 0.5) - 0.51));
	float trail = track * smoothstep(0.34, 0.75, bank) * (0.32 + 0.68 * tuft);
	float bare = smoothstep(0.62, 0.78, drift * 0.50 + (1.0 - bank) * 0.34 + tuft * 0.16);
	float wear = max(trail, bare) * state.y * (1.0 - to_kept) - to_kept;
	fullness = mix(fullness, 0.60 + 0.12 * (tuft - 0.5), state.z);
	return vec4(cut, clamp(fullness, 0.0, 1.0), wear);
}

float color_luminance(vec3 color) {
	return dot(color, vec3(0.299, 0.587, 0.114));
}

const vec3 POOR_LAWN_COLOR = vec3(0.212, 0.250, 0.122);
const vec3 KEPT_LAWN_COLOR = vec3(0.115, 0.198, 0.071);
const vec3 WORN_SOIL_COLOR = vec3(0.262, 0.232, 0.172);

// The ground's and the blades' colour in each state, so the end of the blades leaves no ring.
vec3 cared_turf(vec3 color, vec4 growth, float shade, float distance_m) {
	vec3 state = grass_states(growth.r);
	// Tussocks a couple of metres across end before a pixel covers them.
	float tussock = mix(0.5, growth.b, 1.0 - smoothstep(260.0, 700.0, distance_m));
	// Tall grass: deep shade between tussocks, ripe straw on their crowns.
	vec3 wild = color * mix(0.72, 1.08, tussock);
	wild *= mix(vec3(1.0), vec3(1.11, 1.03, 0.90), 0.7 * smoothstep(0.48, 0.92, tussock));
	if (state.x >= 1.0) return wild;
	// A lawn hides the land's broad colour patches: the better kept, the more even.
	vec3 poor = mix(color, POOR_LAWN_COLOR, 0.84) * mix(1.06, 0.95, tussock);
	// Moss and thin yellowing turf in the hollows, clover and plantain where it is full.
	poor *= mix(vec3(1.05, 1.02, 0.84), vec3(1.0), smoothstep(0.16, 0.46, tussock));
	poor *= mix(vec3(1.0), vec3(0.68, 0.86, 0.64), smoothstep(0.55, 0.90, tussock));
	// Even, never flat: the turf's own light and dark stays, with a little of the land's colour.
	vec3 kept = mix(color, KEPT_LAWN_COLOR * clamp(color_luminance(color) / 0.205, 0.80, 1.22), 0.81);
	vec3 lawn = mix(wild, mix(poor, kept, max(state.z, -growth.a)), smoothstep(0.30, 0.60, growth.r));
	// Worn turf is thinner and drier, with soil between, never a flat brown fill.
	lawn = mix(lawn, mix(lawn * vec3(1.08, 1.03, 0.92), WORN_SOIL_COLOR, 0.36), max(growth.a, 0.0));
	return lawn * (1.0 - 0.38 * shade);
}

// The meadow's patches tens of metres across, for its colour and its ripe stands.
float meadow_mid(vec2 xz) {
	return warped_noise(xz, 0.026, vec2(11.0, 131.0));
}

// Warm stands of ripe seed seen collectively from above. Stem heights use this
// same field on the cards, including the small groups within each broad stand.
float summer_stand_of(vec2 xz, float mid) {
	return 0.63 * mid + 0.37 * noise2d(xz * 0.23 + vec2(47.0, 5.0));
}

float summer_stand(vec2 xz) {
	return summer_stand_of(xz, meadow_mid(xz));
}

// The albedo detail is strongly yellow. Cool both its ground and the blade roots
// after luminance matching, leaving the dry end of the patch field warmer.
vec3 summer_grass(vec3 color, float stand) {
	float dry = smoothstep(0.37, 0.71, stand);
	return color * mix(vec3(0.74, 0.83, 1.02), vec3(1.02, 0.95, 1.10), dry);
}

vec3 grass_meadow_variation(vec2 world_xz, float mid) {
	float broad = meadow_broad(world_xz);
	float fine = noise2d(world_xz * 0.085 + vec2(47.0, 5.0));
	// Hue matters more than value here. Sunlit vegetation in the Kuopio reference photographs
	// measures hue 59-79 degrees - yellow-green and olive - at luminance 0.36-0.43, and the
	// game's open ground already sat inside that luminance range. The authored greens sat at
	// hue 98-115, which is blue-green, and at that luminance blue-green reads as fluorescent
	// rather than bright. The 30-degree hue error, not the value, is what made open ground
	// look like a sports pitch. Each colour below keeps its original luminance and saturation
	// and is rotated into the measured band; dry_grass was already at 71 and is unchanged.
	vec3 damp_green = vec3(0.219, 0.250, 0.093);
	vec3 lush_green = vec3(0.399, 0.442, 0.188);
	vec3 dry_grass = vec3(0.39, 0.43, 0.22);
	vec3 meadow = mix(damp_green, lush_green, smoothstep(0.20, 0.86, broad));
	meadow = mix(meadow, dry_grass, smoothstep(0.64, 0.94, mid) * 0.35);
	meadow *= mix(0.88, 1.16, mid) * mix(0.94, 1.06, fine);
	return clamp(meadow, vec3(0.035), vec3(0.52, 0.70, 0.42));
}

vec3 match_luminance(vec3 color, float target_luma) {
	float current_luma = max(color_luminance(color), 0.001);
	float scale = clamp(max(target_luma, 0.001) / current_luma, 0.45, 2.20);
	return clamp(color * scale, vec3(0.020), vec3(0.82));
}

float grass_texture_footprint(vec2 micro_uv, vec2 micro_cross_uv) {
	return max(length(fwidth(micro_uv)), length(fwidth(micro_cross_uv)));
}

float grass_micro_visibility_from_footprint(float footprint) {
	float fade_start = max(terrain_grass_detail_fade_start, 0.0);
	float fade_end = max(terrain_grass_detail_fade_end, fade_start + 0.001);
	return 1.0 - smoothstep(fade_start, fade_end, footprint);
}

vec3 grass_material_layer(vec3 base_color, vec3 grass_color, vec3 meadow_color, float contrast, float green_anchor) {
	float target_luma = color_luminance(base_color);
	float grass_luma = max(color_luminance(grass_color), 0.001);
	float detail = clamp((grass_luma - 0.28) * contrast, -0.32, 0.30);
	vec3 grass_contrast = clamp(
		(grass_color - vec3(grass_luma)) * max(terrain_grass_chroma_gain, 0.0) + vec3(grass_luma),
		vec3(0.0),
		vec3(1.0)
	);
	vec3 anchored_color = mix(base_color, meadow_color, clamp(green_anchor, 0.0, 1.0));
	float texture_weight = clamp(0.50 + contrast * 0.20, 0.58, 0.82);
	vec3 textured_color = mix(anchored_color, grass_contrast, texture_weight);
	return match_luminance(textured_color * (1.0 + detail), target_luma);
}

float grass_detail_brightness(vec3 micro_grass, vec3 mid_grass, float height_detail, vec2 world_xz) {
	float albedo_detail = clamp(
		(color_luminance(micro_grass) - color_luminance(mid_grass)) * 3.25,
		-0.34,
		0.34
	);
	float height_relief = clamp((height_detail - 0.50) * 1.10, -0.32, 0.32);
	float fiber = noise2d(world_xz * 0.92 + vec2(5.0, 97.0)) - 0.5;
	float tuft = warped_noise(world_xz, 0.22, vec2(191.0, 41.0)) - 0.5;
	float factor = 1.0;
	factor += albedo_detail * terrain_grass_detail_strength;
	factor += height_relief * terrain_grass_height_detail_strength;
	factor += fiber * 0.08 + tuft * 0.10;
	return clamp(factor, 0.78, 1.24);
}

// `footprint_m`: the metres a pixel spans, for a call in a branch, or 0 (grass_photo).
vec3 apply_grass_detail(vec3 color, vec3 grass_position, float grass_mask, float footprint_m) {
	vec2 micro_uv = grass_position.xz * terrain_grass_detail_scale;
	vec2 micro_cross_uv = mat2(vec2(0.80, 0.60), vec2(-0.60, 0.80))
		* grass_position.xz
		* (terrain_grass_detail_scale * 0.71)
		+ vec2(31.7, 11.3);
	vec3 macro_grass = sample_grass_albedo_stochastic(grass_position.xz * terrain_grass_macro_scale, 11.0,
		footprint_m * terrain_grass_macro_scale);
	vec3 mid_grass = sample_grass_albedo_stochastic(grass_position.xz * terrain_grass_mid_scale, 29.0,
		footprint_m * terrain_grass_mid_scale);
	float footprint = footprint_m * terrain_grass_detail_scale;
	vec2 micro_dx = vec2(footprint * 0.70710678, 0.0);
	vec2 micro_dy = micro_dx.yx;
	vec2 cross_dx = micro_dx * 0.71;
	vec2 cross_dy = micro_dy * 0.71;
	if (footprint_m <= 0.0) {
		footprint = grass_texture_footprint(micro_uv, micro_cross_uv);
		micro_dx = dFdx(micro_uv);
		micro_dy = dFdy(micro_uv);
		cross_dx = dFdx(micro_cross_uv);
		cross_dy = dFdy(micro_cross_uv);
	}
	// Keep the implicit gradients above in uniform flow across a biome edge.
	// Skip colour and noise work hidden under solid duff.
	if (grass_mask <= 0.0) return color;
	float micro_visibility = grass_micro_visibility_from_footprint(footprint);
	float mid = meadow_mid(grass_position.xz);
	vec3 meadow = grass_meadow_variation(grass_position.xz, mid);
	float stand = summer_stand_of(grass_position.xz, mid);
	float master_strength = grass_mask * clamp(terrain_grass_albedo_strength, 0.0, 1.0);
	color = mix(
		color,
		grass_material_layer(color, macro_grass, meadow, 0.90, 0.50),
		master_strength * clamp(terrain_grass_macro_strength, 0.0, 1.0)
	);
	color = mix(
		color,
		grass_material_layer(color, mid_grass, meadow, 1.10, 0.58),
		master_strength * clamp(terrain_grass_mid_strength, 0.0, 1.0)
	);
	if (micro_visibility <= 0.0) {
		return mix(color, summer_grass(color, stand), grass_mask);
	}
	// Read only where they show, near the camera (`RENDER-122`), so with their own gradients.
	vec3 micro_grass = mix(
		textureGrad(terrain_grass_albedo, micro_uv, micro_dx, micro_dy).rgb,
		textureGrad(terrain_grass_albedo, micro_cross_uv, cross_dx, cross_dy).rgb,
		0.35
	);
	float height_detail = mix(
		textureGrad(terrain_grass_height, micro_uv, micro_dx, micro_dy).r,
		textureGrad(terrain_grass_height, micro_cross_uv, cross_dx, cross_dy).r,
		0.35
	);
	color = mix(
		color,
		grass_material_layer(color, micro_grass, meadow, 1.35, 0.42),
		master_strength
			* clamp(terrain_grass_micro_strength, 0.0, 1.0)
			* micro_visibility
	);
	float detail_mask = grass_mask * micro_visibility;
	return mix(color, summer_grass(color, stand), grass_mask) * mix(
		1.0,
		grass_detail_brightness(micro_grass, mid_grass, height_detail, grass_position.xz),
		detail_mask
	);
}

vec3 apply_grass_detail(vec3 color, vec3 grass_position, float grass_mask) {
	return apply_grass_detail(color, grass_position, grass_mask, 0.0);
}

// --- The ground carries the lawn (`VEG-38`) -----------------------------------------------------
// A turf layer under and between the blades, a magnified nap that tells a meadow from paint from
// gameplay height, and the ground's mean colour, which the blades (grass.gdshader) take at their
// roots, with the ground's light, so a blade that has faded with distance is the ground's colour.

// The turf layer's tile on the ground (1 / metres): the lawn photo at about life size, under the
// micro layer's 2.9 m tile, which draws its leaves two to three times too large to pass for the
// ground between blades.
const float GRASS_TURF_SCALE = 1.25;
// Distances over which the turf layer and the sward's shade fade out; the blades thin over the
// same range (grass.gdshader), so the ground returns to its far colour where they end.
const vec2 GRASS_TURF_FADE_M = vec2(28.0, 52.0);
// Value swing of the turf layer about its mean: blade tips light, the gaps between them dark.
const float GRASS_TURF_CONTRAST = 1.1;
// The ground between standing blades is their shaded depth; blade bases start from this value.
const float GRASS_TURF_SHADE = 0.95;
// Lean of the ground's normal per unit of height difference between neighbouring texels.
const float GRASS_TURF_TILT = 4.0;
// The height photo's mean, which the layers below swing about.
const float GRASS_HEIGHT_MEAN = 0.34;

// Mown lawn seen from city zoom: groups of cut tips, and on a kept lawn the mower's lanes, which
// survive where life-size blades average into one pixel. The terrain and the blades standing on
// it (grass.gdshader) apply the same factor, so the blades' window leaves no ring. `lod` is the
// height photo's mip.
float mown_pattern(vec2 xz, float care, float fullness, float lod) {
	if (care <= 0.34) {
		return 1.0;
	}
	vec2 rows = mat2(vec2(0.8, 0.6), vec2(-0.6, 0.8)) * xz;
	// The tile keeps the photo's leaves to a few centimetres and a little soft: at 20 cm they
	// showed as squiggles underfoot.
	float tips = textureLod(terrain_grass_height, rows * vec2(0.46, 0.31), lod + 2.2).r;
	float nap = clamp((tips - GRASS_HEIGHT_MEAN) * 1.5, -0.15, 0.17);
	float kept = grass_states(care).z;
	float lane = 0.0;
	// A hint of lanes, wavering and uneven, gone by 170 m (`lod` counts doublings of distance).
	float lane_near = kept * (1.0 - smoothstep(2.0, 3.4, lod));
	if (lane_near > 0.0) {
		float waver = noise2d(rows * vec2(0.21, 0.09) + vec2(13.0, 3.0));
		lane = sin(rows.x * 1.85 + 2.2 * waver) * (0.25 + 0.75 * waver) * lane_near;
	}
	return 1.0 + smoothstep(0.34, 0.62, care) * nap * (1.0 - 0.30 * kept) + 0.026 * lane;
}
// The nap: the same height photo magnified to a 50 m tile, so its leaves and gaps become tufts
// and hollows 0.2 to 1 m across. From 20 to 80 m up, where the life-size layers have averaged to
// one flat green, this is what still tells a meadow from paint.
const float GRASS_NAP_SCALE = 0.02;
const float GRASS_NAP_CONTRAST = 0.9;
const vec2 GRASS_NAP_FADE_M = vec2(260.0, 420.0);
// Span on the ground over which a blade's colour averages the lawn photo (metres).
const float GRASS_MEAN_SPAN_M = 1.6;

// Patches of taller, drier grass and shorter, greener grass tens of metres across, in [0, 1]:
// the meadow variation's own mid field, so the tall patches are the ones it already draws drier.
float grass_patch(vec2 world_xz) {
	return summer_stand(world_xz);
}

// Average the same fine grass layer as the ground over a clump at its root.
// Broad colour comes from the shared terrain and summer fields.
vec3 grass_ground_mean(vec3 color, vec3 grass_position, float tone) {
	float texels = float(textureSize(terrain_grass_albedo, 0).x) * GRASS_MEAN_SPAN_M;
	vec3 micro_grass = textureLod(terrain_grass_albedo, grass_position.xz * terrain_grass_detail_scale,
		max(log2(texels * terrain_grass_detail_scale), 0.0)).rgb;
	float master_strength = clamp(terrain_grass_albedo_strength, 0.0, 1.0);
	color = mix(color, grass_material_layer(color, micro_grass,
		grass_meadow_variation(grass_position.xz, meadow_mid(grass_position.xz)), 1.35, 0.42),
		master_strength * clamp(terrain_grass_micro_strength + terrain_grass_mid_strength, 0.0, 1.0));
	return summer_grass(color, tone);
}

// Share of the turf layer at a distance from the camera.
float grass_turf_near(float distance_m) {
	return 1.0 - smoothstep(GRASS_TURF_FADE_M.x, GRASS_TURF_FADE_M.y, distance_m);
}

// The lawn photo's height map at life size as light blade tips over dark
// gaps, the sward's shade where blades stand (`sward`, 0 to 1), and in `tilt` the world XZ lean
// of the ground's normal from the same map, so the sun rakes the turf instead of lighting flat
// paint. Three texture reads within GRASS_TURF_FADE_M of the camera and the nap's two within
// GRASS_NAP_FADE_M, none beyond; the map's mips fade each layer where a pixel covers more than its
// detail. `footprint_m` as in apply_grass_detail.
vec3 apply_grass_turf(vec3 color, vec3 grass_position, float grass_mask, float distance_m,
		float sward, float footprint_m, out vec2 tilt) {
	tilt = vec2(0.0);
	float nap = grass_mask * (1.0 - smoothstep(GRASS_NAP_FADE_M.x, GRASS_NAP_FADE_M.y, distance_m));
	if (nap > 0.0) {
		float nap_height = sample_grass_height_cross(grass_position.xz, GRASS_NAP_SCALE, footprint_m);
		color *= 1.0 + clamp((nap_height - GRASS_HEIGHT_MEAN) * GRASS_NAP_CONTRAST, -0.22, 0.22) * nap;
	}
	float near = grass_mask * grass_turf_near(distance_m);
	if (near <= 0.0) {
		return color;
	}
	vec2 uv = grass_position.xz * GRASS_TURF_SCALE;
	float texel = 1.5 / float(textureSize(terrain_grass_height, 0).x);
	float footprint = footprint_m * GRASS_TURF_SCALE;
	float height = grass_photo(terrain_grass_height, uv, footprint).r;
	vec2 slope = vec2(grass_photo(terrain_grass_height, uv + vec2(texel, 0.0), footprint).r,
		grass_photo(terrain_grass_height, uv + vec2(0.0, texel), footprint).r) - height;
	tilt = -slope * GRASS_TURF_TILT * near;
	float relief = clamp((height - GRASS_HEIGHT_MEAN) * GRASS_TURF_CONTRAST, -0.30, 0.35);
	return color * (1.0 + relief * near) * mix(1.0, GRASS_TURF_SHADE, near * sward);
}

vec3 apply_grass_turf(vec3 color, vec3 grass_position, float grass_mask, float distance_m, float sward, out vec2 tilt) {
	return apply_grass_turf(color, grass_position, grass_mask, distance_m, sward, 0.0, tilt);
}

float hillshade_mask(vec3 normal) {
	// Held at the authored cartographic angle rather than following the live sun. This mask is
	// a readability device baked into albedo, so swinging it with the day cycle would double
	// the directional light's own shading, and it would snap 180 degrees at the moment the key
	// light swaps from the sun to the moon. The moving light does the time-of-day work.
	float azimuth = radians(hillshade_azimuth_deg);
	float altitude = radians(hillshade_altitude_deg);
	vec3 light_dir = normalize(vec3(
		sin(azimuth) * cos(altitude),
		sin(altitude),
		-cos(azimuth) * cos(altitude)
	));

	float diffuse = clamp(dot(normal, light_dir), 0.0, 1.0);
	float shaped = pow(diffuse, hillshade_contrast);
	return clamp(mix(hillshade_ambient, 1.0, shaped), 0.0, 1.0);
}
