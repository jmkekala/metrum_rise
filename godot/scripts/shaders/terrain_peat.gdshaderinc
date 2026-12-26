// SPDX-License-Identifier: GPL-3.0-or-later

// Milled peat fields (`ECON-51` round PT-4b, docs/terrain.md "Cliffs, coal pits, retaining
// walls"): 20 m strips between ditches, laid from the field's longest side, a haul track along
// that side, an edge ditch, and one of four states a strip and game day. Everything is painted on
// the ground as it lies. Callers supply noise2d. A line narrower than the pixel is its share of
// the pixel (a box filter over the footprint), so the pattern fades into its own mean with
// distance and never shimmers.

// R the coverage, read filtered; G the field's slot, read by texel.
uniform sampler2D peat_field_texture : hint_default_black, repeat_disable, filter_linear;
uniform vec4 peat_field_world_bounds = vec4(0.0);
#if CURRENT_RENDERER != RENDERER_COMPATIBILITY
// One texel a slot: the strips' unit normal, the offset of the longest side, its length.
uniform sampler2D peat_strip_table : hint_default_black, repeat_disable, filter_nearest;
// The peat ground's packed set (its folder's readme): normal x and y, brightness, roughness.
uniform sampler2D peat_ground_texture : filter_linear_mipmap_anisotropic, repeat_enable;
#endif
global uniform int peat_game_day;

const float PEAT_STRIP_M = 20.0;
const float PEAT_DITCH_HALF_M = 0.75;
const float PEAT_RIDGE_HALF_M = 0.9;
// The haul track, metres in from the longest side: 8 m wide, clear of the edge ditch.
const float PEAT_TRACK_FROM_M = 1.5;
const float PEAT_TRACK_TO_M = 9.5;
const float PEAT_GROUND_TILE_M = 4.0;
const float PEAT_GROUND_RELIEF = 0.7;
// A strip's rise from its ditches to its middle: 0.25 m, as the lean per metre from the middle.
const float PEAT_CAMBER_PER_M = 0.005;
const float PEAT_DITCH_LEAN = 0.8;
const float PEAT_RIDGE_LEAN = 0.45;
// Colours as the ground's light() reads them: it lights a dark ground twice as dark.
const vec3 PEAT_MILLED = vec3(0.064, 0.047, 0.037);
const vec3 PEAT_DRYING = vec3(0.128, 0.093, 0.068);
const vec3 PEAT_RIDGED = vec3(0.096, 0.070, 0.053);
const vec3 PEAT_RIDGE = vec3(0.172, 0.128, 0.094);
const vec3 PEAT_COLLECTED = vec3(0.082, 0.062, 0.049);
const vec3 PEAT_TRACK = vec3(0.205, 0.165, 0.128);
const vec3 PEAT_DITCH = vec3(0.028, 0.023, 0.020);
// Close by, a ditch shows its cut banks and the brown water that stands in it.
const vec3 PEAT_BANK = vec3(0.040, 0.030, 0.024);
const vec3 PEAT_WATER = vec3(0.066, 0.074, 0.082);
const float PEAT_WATER_HALF_M = 0.32;

struct PeatGround {
	vec3 albedo;
	float share; // 0 outside the fields
	vec2 tilt; // the normal's lean, world x and z
	float roughness;
};

// The field at `uv` of the mask, 0 for none: the own texel's slot, or the largest of its four
// neighbours' where only the filtered coverage reaches it.
int peat_slot(vec2 uv) {
	ivec2 size = textureSize(peat_field_texture, 0);
	ivec2 texel = clamp(ivec2(uv * vec2(size)), ivec2(0), size - 1);
	float slot = texelFetch(peat_field_texture, texel, 0).g;
	if (slot == 0.0) {
		ivec2 low = max(texel - 1, ivec2(0));
		ivec2 high = min(texel + 1, size - 1);
		slot = max(
			max(texelFetch(peat_field_texture, ivec2(low.x, texel.y), 0).g,
				texelFetch(peat_field_texture, ivec2(high.x, texel.y), 0).g),
			max(texelFetch(peat_field_texture, ivec2(texel.x, low.y), 0).g,
				texelFetch(peat_field_texture, ivec2(texel.x, high.y), 0).g));
	}
	return int(slot * 255.0 + 0.5);
}

// The share of the footprint `[from, to]` (metres across the strips) that lies within `half_width`
// of the lines at `phase` in every strip of `strip_m`.
float repeated_line_share(vec2 span, float strip_m, float phase, float half_width) {
	vec2 at = span - phase + half_width;
	vec2 strips = floor(at / strip_m);
	vec2 covered = strips * 2.0 * half_width + min(at - strips * strip_m, vec2(2.0 * half_width));
	return (covered.y - covered.x) / (span.y - span.x);
}

// The share of the footprint within `[from, to]`.
float peat_band_share(vec2 span, float from, float to) {
	return max(min(span.y, to) - max(span.x, from), 0.0) / (span.y - span.x);
}

uint peat_hash(int strip, int slot) {
	uint mixed = uint(strip) * 374761393u + uint(slot) * 668265263u + uint(peat_game_day) * 2246822519u;
	mixed = (mixed ^ (mixed >> 13u)) * 3266489917u;
	return mixed ^ (mixed >> 16u);
}

// One strip's colour between its ditches (rgb) and the strength of its harrow lines (a);
// `ridge` is the share of the pixel its ridge covers.
vec4 peat_strip(int strip, int slot, float ridge, out float ridged) {
	uint state = peat_hash(strip, slot) & 3u;
	ridged = float(state == 2u);
	if (state == 0u) {
		return vec4(PEAT_MILLED, 0.45);
	} else if (state == 1u) {
		return vec4(PEAT_DRYING, 1.0);
	} else if (state == 2u) {
		return vec4(mix(PEAT_RIDGED, PEAT_RIDGE, ridge), 0.5);
	}
	return vec4(PEAT_COLLECTED, 0.3);
}

// The peat at `world_xz`; `across` and `along` are its screen derivatives. Outside the fields'
// rectangle a bounds test and nothing read; in it one read; in a field four reads more (four more
// on the texels of its rim).
PeatGround peat_ground(vec2 world_xz, vec2 across, vec2 along) {
	PeatGround ground = PeatGround(vec3(0.0), 0.0, vec2(0.0), 1.0);
	vec2 uv = (world_xz - peat_field_world_bounds.xy) / max(peat_field_world_bounds.zw, vec2(0.001));
	if (peat_field_world_bounds.z <= 0.0 || any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) {
		return ground;
	}
	float coverage = textureLod(peat_field_texture, uv, 0.0).r;
#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
	// One texture unit is left there (`TERRAIN-16`): the field in its mean colour, without strips.
	ground.albedo = (PEAT_MILLED + PEAT_DRYING + PEAT_RIDGED + PEAT_COLLECTED) * 0.25;
	ground.share = smoothstep(0.0, 0.25, coverage);
#else
	int slot = coverage > 0.001 ? peat_slot(uv) : 0;
	if (slot == 0) {
		return ground;
	}
	vec4 frame = texelFetch(peat_strip_table, ivec2(slot, 0), 0);
	vec2 normal = frame.xy;
	vec2 course = vec2(-normal.y, normal.x);
	float s = dot(world_xz, normal) - frame.z;
	// The pixel's reach across the strips, and its longer side on the ground.
	float footprint = abs(dot(across, normal)) + abs(dot(along, normal));
	float pixel_m = sqrt(max(dot(across, across), dot(along, along)));
	vec2 span = s + vec2(-0.5, 0.5) * max(footprint, 0.06);

	float ditch = repeated_line_share(span, PEAT_STRIP_M, 0.0, PEAT_DITCH_HALF_M);
	float ridge = repeated_line_share(span, PEAT_STRIP_M, PEAT_STRIP_M * 0.5, PEAT_RIDGE_HALF_M);
	// A pixel on a ditch lies in two strips: their colours by their shares, and past two strips a
	// pixel the mean of them all.
	vec2 strips = floor(span / PEAT_STRIP_M);
	float next_share = strips.x == strips.y ? 0.0
		: clamp((span.y - strips.y * PEAT_STRIP_M) / (span.y - span.x), 0.0, 1.0);
	float ridged;
	float next_ridged;
	vec4 strip = peat_strip(int(strips.x), slot, ridge, ridged);
	vec4 next_strip = peat_strip(int(strips.y), slot, ridge, next_ridged);
	strip = mix(strip, next_strip, next_share);
	ridged = mix(ridged, next_ridged, next_share);
	vec3 mean_colour = (PEAT_MILLED + PEAT_DRYING + PEAT_RIDGED + PEAT_COLLECTED) * 0.25;
	vec3 colour = mix(strip.rgb, mean_colour, smoothstep(PEAT_STRIP_M * 0.6, PEAT_STRIP_M * 2.0, footprint));

	// Harrow lines along the strip: fine tines and the harrow's passes, gone before a pixel
	// spans one.
	float wobble = noise2d(vec2(dot(world_xz, course) * 0.06, s * 0.4)) * 1.6;
	float tines = sin(TAU * s / 0.42 + wobble) * (1.0 - smoothstep(0.10, 0.28, footprint));
	float passes = sin(TAU * s / 2.5 + wobble * 1.3) * (1.0 - smoothstep(0.6, 1.6, footprint));
	colour *= 1.0 + strip.a * (0.20 * tines + 0.10 * passes);

	// Wet patches drawn out along the ditches, by slow noise.
	float from_ditch = s - round(s / PEAT_STRIP_M) * PEAT_STRIP_M;
	float beside = mix(1.0 - smoothstep(1.0, 7.0, abs(from_ditch)), 0.35, smoothstep(5.0, 20.0, footprint));
	float wet = beside * smoothstep(0.40, 0.85, noise2d(vec2(dot(world_xz, course) * 0.014, s * 0.05) + vec2(13.0, 41.0)));
	colour *= 1.0 - 0.40 * wet;

	// The haul track: packed and paler, with the ruts of its two lanes.
	float track = peat_band_share(span, PEAT_TRACK_FROM_M, PEAT_TRACK_TO_M);
	float from_track = s - 0.5 * (PEAT_TRACK_FROM_M + PEAT_TRACK_TO_M);
	float rut = 1.0 - smoothstep(0.15, 0.40, abs(abs(abs(from_track) - 1.9) - 0.9));
	rut *= 1.0 - smoothstep(0.3, 1.2, footprint);
	colour = mix(colour, PEAT_TRACK * (1.0 - 0.35 * rut), track);
	ditch *= 1.0 - track;

	// The set repeats every 4 m along the strip; each strip starts it elsewhere.
	vec2 set_uv = vec2(dot(world_xz, course), s) / PEAT_GROUND_TILE_M;
	set_uv.x += float(peat_hash(int(floor(s / PEAT_STRIP_M)), -1) & 255u) / 256.0;
	vec4 set = textureGrad(peat_ground_texture, set_uv,
		vec2(dot(across, course), dot(across, normal)) / PEAT_GROUND_TILE_M,
		vec2(dot(along, course), dot(along, normal)) / PEAT_GROUND_TILE_M);
	colour *= set.b * 2.0;

	// The edge ditch follows the mask's own fade; it goes before a pixel spans it.
	float edge = smoothstep(0.15, 0.30, coverage) * (1.0 - smoothstep(0.50, 0.70, coverage));
	edge *= 1.0 - smoothstep(1.5, 5.0, pixel_m);
	float close = 1.0 - smoothstep(0.15, 0.60, footprint);
	// The water's edge wanders by up to 12 cm along the straight ditch.
	float water_half = PEAT_WATER_HALF_M + 0.24 * (noise2d(vec2(dot(world_xz, course) * 0.9, s * 0.5)) - 0.5);
	float water = 1.0 - smoothstep(water_half - 0.03, water_half + 0.03, abs(from_ditch));
	vec3 ditch_colour = mix(PEAT_DITCH, mix(PEAT_BANK * set.b * 2.0, PEAT_WATER, water), close * (1.0 - edge));
	ditch = max(ditch, edge);
	colour = mix(colour, ditch_colour, ditch);

	// The lean: the set's relief, the strip's camber, the ditch's sides to its middle and the
	// ridge's sides away from it.
	float across_strip = s - (floor(s / PEAT_STRIP_M) + 0.5) * PEAT_STRIP_M;
	float lean = PEAT_CAMBER_PER_M * across_strip * (1.0 - track) * (1.0 - smoothstep(8.0, 24.0, footprint));
	float near = 1.0 - smoothstep(0.4, 1.6, footprint);
	lean -= PEAT_DITCH_LEAN * near * (1.0 - track) * clamp(from_ditch / PEAT_DITCH_HALF_M, -1.0, 1.0)
		* (1.0 - smoothstep(PEAT_DITCH_HALF_M * 0.8, PEAT_DITCH_HALF_M * 1.3, abs(from_ditch)))
		* (1.0 - water * close);
	lean += PEAT_RIDGE_LEAN * near * ridged * clamp(across_strip / PEAT_RIDGE_HALF_M, -1.0, 1.0)
		* (1.0 - smoothstep(PEAT_RIDGE_HALF_M * 0.8, PEAT_RIDGE_HALF_M * 1.3, abs(across_strip)));
	vec2 relief = (set.rg * 2.0 - 1.0) * PEAT_GROUND_RELIEF * (1.0 - 0.6 * track) * (1.0 - water * ditch);

	ground.albedo = colour;
	ground.share = smoothstep(0.0, 0.25, coverage);
	ground.tilt = course * relief.x + normal * (lean - relief.y);
	ground.roughness = mix(set.a, 0.35, max(ditch, 0.6 * wet));
#endif
	return ground;
}
