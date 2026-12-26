// SPDX-License-Identifier: GPL-3.0-or-later

// The ground of a forest area's cut patches (`ECON-82` round F3b, docs/terrain.md "Cliffs, coal
// pits, retaining walls"), painted on the ground as it lies: slash-brown soil, a strip road each
// 20 m with its two ruts, brash between the roads and the stumps. It darkens with the days and the
// grass comes through at the end. Where the patches lie is terrain_felled_mask.gdshaderinc's; the
// callers include terrain_peat.gdshaderinc (repeated_line_share, the ground set) before it.
#include "res://scripts/shaders/terrain_felled_mask.gdshaderinc"

struct FelledGround {
	vec3 albedo;
	float share; // 0 outside the cut patches
	vec2 tilt; // the normal's lean, world x and z
	float roughness;
};

#if CURRENT_RENDERER != RENDERER_COMPATIBILITY

// The strip roads lie on the world's own grid, so they run on through neighbouring patches; they
// sway by up to so many metres to either side, over about this length.
const float FELLED_STRIP_M = 20.0;
const float FELLED_SWAY_M = 1.6;
const float FELLED_SWAY_LENGTH_M = 70.0;
// A strip road: the packed band under the machine, and its two ruts.
const float FELLED_ROAD_HALF_M = 1.9;
const float FELLED_RUT_FROM_MIDDLE_M = 1.15;
const float FELLED_RUT_HALF_M = 0.36;
const float FELLED_RUT_LEAN = 0.55;
// Brash: mats of branches drawn out across the strip, this long and wide in metres.
const vec2 FELLED_BRASH_M = vec2(4.6, 1.7);
// Stumps, at most one to a cell.
const float FELLED_STUMP_CELL_M = 3.4;
const float FELLED_STUMP_CHANCE = 0.80;
const vec2 FELLED_STUMP_RADIUS_M = vec2(0.14, 0.25);
// The ground set (the peat's, a forest floor's scan) repeats each so many metres.
const float FELLED_GROUND_TILE_M = 5.3;
const float FELLED_GROUND_RELIEF = 1.1;
// The fresh colours hold to this age and turn into the old ones by the next, days.
const float FELLED_FRESH_DAYS = 4.0;
const float FELLED_OLD_DAYS = 10.0;
// Colours as the ground's light() reads them: it lights a dark ground twice as dark.
const vec3 FELLED_SOIL = vec3(0.196, 0.172, 0.112);
const vec3 FELLED_SOIL_OLD = vec3(0.160, 0.156, 0.090);
const vec3 FELLED_BRASH = vec3(0.285, 0.258, 0.170);
const vec3 FELLED_BRASH_OLD = vec3(0.195, 0.190, 0.120);
const vec3 FELLED_ROAD = vec3(0.158, 0.132, 0.090);
// How far a strip road takes its own colour over the slash.
const float FELLED_ROAD_STRENGTH = 0.7;
// How much of a rut stays where the ground was hard or brash lay in it, 0 to 1.
const float FELLED_RUT_LEAST = 0.35;
const vec3 FELLED_RUT = vec3(0.100, 0.080, 0.057);
const vec3 FELLED_STUMP = vec3(0.560, 0.440, 0.270);
const vec3 FELLED_STUMP_OLD = vec3(0.330, 0.285, 0.215);

// The cut ground at `world_xz`; `across` and `along` are its screen derivatives. Beyond the
// mask's reads (felled_cut: one in the forest areas' rectangle, two more in a patch) one read.
FelledGround felled_ground(vec2 world_xz, vec2 across, vec2 along) {
	FelledGround ground = FelledGround(vec3(0.0), 0.0, vec2(0.0), 1.0);
	float pixel_m = sqrt(max(dot(across, across), dot(along, along)));
	FelledCut cut = felled_cut(world_xz, pixel_m);
	if (cut.share <= 0.0) {
		return ground;
	}
	float old = smoothstep(FELLED_FRESH_DAYS, FELLED_OLD_DAYS, cut.age);
	// `s` counts across the strips and `c` along them.
	vec2 normal = cut.along_z ? vec2(1.0, 0.0) : vec2(0.0, 1.0);
	float c = dot(world_xz, vec2(normal.y, normal.x));
	float s = dot(world_xz, normal);
	float strip = floor(s / FELLED_STRIP_M);
	s += (noise2d(vec2(c, s * 0.25) / FELLED_SWAY_LENGTH_M) - 0.5) * 2.0 * FELLED_SWAY_M;
	float footprint = abs(dot(across, normal)) + abs(dot(along, normal));
	vec2 span = s + vec2(-0.5, 0.5) * max(footprint, 0.06);

	// Every line is its share of the pixel, so the strips fade into their mean with distance.
	float road = repeated_line_share(span, FELLED_STRIP_M, 0.0, FELLED_ROAD_HALF_M);
	float rut = repeated_line_share(span, FELLED_STRIP_M, -FELLED_RUT_FROM_MIDDLE_M, FELLED_RUT_HALF_M)
		+ repeated_line_share(span, FELLED_STRIP_M, FELLED_RUT_FROM_MIDDLE_M, FELLED_RUT_HALF_M);

	// Brash in two sizes, gone into its mean before a pixel spans a mat.
	float brash_seen = 1.0 - smoothstep(0.6, 2.6, pixel_m);
	float mats = noise2d(vec2(c / FELLED_BRASH_M.y, s / FELLED_BRASH_M.x) + strip * 7.0);
	float twigs = noise2d(vec2(c * 2.9 + s * 1.3, s * 1.1 - c * 0.7));
	float brash = smoothstep(0.42, 0.78, mats * 0.72 + twigs * 0.28);
	brash = mix(0.38, brash, brash_seen) * (1.0 - road);
	// Slow patches of wetter and barer soil, so that one patch is no flat tone from above.
	float broad = noise2d(world_xz / 27.0 + vec2(5.0, 19.0)) * 0.6 + noise2d(world_xz / 9.5) * 0.4;

	vec3 colour = mix(FELLED_SOIL, FELLED_SOIL_OLD, old);
	colour = mix(colour, mix(FELLED_BRASH, FELLED_BRASH_OLD, old), brash);
	colour = mix(colour, FELLED_ROAD, road * FELLED_ROAD_STRENGTH);
	// Deep in soft ground, faint on hard: the slow patches along the road.
	rut = clamp(rut, 0.0, 1.0) * mix(FELLED_RUT_LEAST, 1.0,
		smoothstep(0.30, 0.65, noise2d(vec2(c / 17.0, strip * 3.7))));
	colour = mix(colour, FELLED_RUT, rut);
	colour *= mix(0.80, 1.20, broad);

	vec2 set_uv = vec2(c, s) / FELLED_GROUND_TILE_M;
	vec2 course = vec2(normal.y, normal.x);
	vec4 set = textureGrad(peat_ground_texture, set_uv,
		vec2(dot(across, course), dot(across, normal)) / FELLED_GROUND_TILE_M,
		vec2(dot(along, course), dot(along, normal)) / FELLED_GROUND_TILE_M);
	colour *= set.b * 2.0;

	// Stumps: pale discs off the strip roads, gone before a pixel spans one.
	float stump_seen = 1.0 - smoothstep(0.12, 0.40, pixel_m);
	float stump = 0.0;
	if (stump_seen > 0.0) {
		vec2 cell = floor(world_xz / FELLED_STUMP_CELL_M);
		float radius = mix(FELLED_STUMP_RADIUS_M.x, FELLED_STUMP_RADIUS_M.y, hash12(cell + 3.7));
		vec2 middle = (cell + mix(vec2(0.12), vec2(0.88), hash22(cell))) * FELLED_STUMP_CELL_M;
		float soft = max(pixel_m, 0.03);
		stump = (1.0 - smoothstep(radius - soft, radius + soft, distance(world_xz, middle)))
			* step(hash12(cell + 11.3), FELLED_STUMP_CHANCE) * stump_seen * (1.0 - road);
		colour = mix(colour, mix(FELLED_STUMP, FELLED_STUMP_OLD, old), stump);
	}

	// The lean: the set's relief and the ruts' sides to their middles.
	float from_road = s - round(s / FELLED_STRIP_M) * FELLED_STRIP_M;
	float from_rut = abs(from_road) - FELLED_RUT_FROM_MIDDLE_M;
	float lean = -FELLED_RUT_LEAN * sign(from_road) * clamp(from_rut / FELLED_RUT_HALF_M, -1.0, 1.0)
		* (1.0 - smoothstep(FELLED_RUT_HALF_M * 0.8, FELLED_RUT_HALF_M * 1.4, abs(from_rut)))
		* (1.0 - smoothstep(0.25, 0.9, footprint));
	vec2 relief = (set.rg * 2.0 - 1.0) * FELLED_GROUND_RELIEF * (1.0 - stump);

	ground.albedo = colour;
	ground.share = cut.share * (1.0 - felled_grass_share(world_xz, cut.age, pixel_m));
	ground.tilt = course * relief.x + normal * (lean - relief.y);
	ground.roughness = mix(set.a, 0.7, rut);
	return ground;
}

#endif
