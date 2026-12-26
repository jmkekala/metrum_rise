// SPDX-License-Identifier: GPL-3.0-or-later

// Where a street sweeper has been (docs/vehicles.md "Street sweeper", scripts/tools/street_sweeper.gd).
// The map is a square of tiles round the machine, each one layer, laid out so that a tile keeps its
// layer while it is near. A texel says when its ground was first swept (x) and last (y), on the
// sweeper's clock; 0 is never.
#ifndef STREET_SWEEP_INCLUDED
#define STREET_SWEEP_INCLUDED

// A shader that defines STREET_SWEEP_NO_MAP has no sampler for the map: nothing is swept there, the
// dirt and the sand lie as elsewhere.
#ifndef STREET_SWEEP_NO_MAP
global uniform sampler2DArray street_sweep_map : filter_nearest, repeat_disable;
#endif
// xz: the middle of the square; y: the clock now, s; w: how far the map reaches, m, 0 without one.
global uniform vec4 street_sweep;
// How dirty the city's streets are, 0 to 1.
global uniform float street_dirt;

// Sand before a construction site's gate (scripts/tools/street_sand.gd), the nearest first: the gate's x
// and z, the way out of it as an angle, and how much, 0 without one.
global uniform vec4 street_sand_a;
global uniform vec4 street_sand_b;
global uniform vec4 street_sand_c;
global uniform vec4 street_sand_d;

const float SWEEP_TEXEL_M = 0.25;
// The water dries over this long.
const float SWEEP_DRY_S = 75.0;
// Swept ground is getting dirty from here on (FADE_S in street_sweeper.gd), and is so after twice as long.
const float SWEEP_FADE_S = 1400.0;

vec2 sweep_texel(ivec2 cell) {
#ifdef STREET_SWEEP_NO_MAP
	return vec2(0.0);
#else
	ivec2 slot = (cell >> ivec2(7)) & ivec2(7);
	return texelFetch(street_sweep_map, ivec3(cell & ivec2(127), slot.y * 8 + slot.x), 0).rg;
#endif
}

bool sweep_reaches(vec2 world_xz) {
	vec2 off = abs(world_xz - street_sweep.xz);
	return max(off.x, off.y) < street_sweep.w;
}

// When the ground here was first swept, or 0.
float swept_at(vec2 world_xz) {
	if (!sweep_reaches(world_xz)) {
		return 0.0;
	}
	vec2 texel = sweep_texel(ivec2(floor(world_xz / SWEEP_TEXEL_M)));
	return street_sweep.y - texel.y < SWEEP_FADE_S ? texel.x : 0.0;
}

// x: how clean it is swept, y: how wet that left it, both 0 to 1 and smooth between texels.
vec2 street_swept(vec2 world_xz) {
	if (!sweep_reaches(world_xz)) {
		return vec2(0.0);
	}
	vec2 p = world_xz / SWEEP_TEXEL_M - 0.5;
	ivec2 i = ivec2(floor(p));
	vec2 f = fract(p);
	vec2 sum = vec2(0.0);
	for (int k = 0; k < 4; k++) {
		ivec2 o = ivec2(k & 1, k >> 1);
		vec2 texel = sweep_texel(i + o);
		float share = (o.x == 1 ? f.x : 1.0 - f.x) * (o.y == 1 ? f.y : 1.0 - f.y);
		if (texel.x > 0.0) {
			float age = street_sweep.y - texel.y;
			sum += share * vec2(1.0 - smoothstep(SWEEP_FADE_S, 2.0 * SWEEP_FADE_S, age), 1.0 - smoothstep(0.15, 1.0, age / SWEEP_DRY_S));
		}
	}
	return sum;
}

float sweep_noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = p - i;
	f = f * f * (3.0 - 2.0 * f);
	vec4 at_corner = fract(sin(vec4(dot(i, vec2(127.1, 311.7)), dot(i + vec2(1.0, 0.0), vec2(127.1, 311.7)),
		dot(i + vec2(0.0, 1.0), vec2(127.1, 311.7)), dot(i + 1.0, vec2(127.1, 311.7)))) * 43758.5);
	return mix(mix(at_corner.x, at_corner.y, f.x), mix(at_corner.z, at_corner.w, f.x), f.y);
}

float sand_before(vec4 site, vec2 world_xz) {
	vec2 way = vec2(sin(site.z), cos(site.z));
	vec2 off = world_xz - site.xy;
	float across = dot(off, way);
	float along = dot(off, vec2(way.y, -way.x));
	// Wheels draw it out along the street.
	float drawn = 0.6 * sweep_noise(vec2(along * 0.10, across * 1.7) + site.xy) + 0.4 * sweep_noise(vec2(along * 0.45, across * 0.9));
	return site.w * (1.0 - smoothstep(3.0, 22.0, abs(along))) * (1.0 - smoothstep(2.5, 9.0, across))
		* smoothstep(-3.0, -1.0, across) * (0.10 + 0.85 * smoothstep(0.30, 0.75, drawn));
}

// How much sand from building sites lies here, 0 to 0.95. O(1), nothing without a site.
float street_sand(vec2 world_xz) {
	if (street_sand_a.w <= 0.0) {
		return 0.0;
	}
	return max(max(sand_before(street_sand_a, world_xz), sand_before(street_sand_b, world_xz)),
		max(sand_before(street_sand_c, world_xz), sand_before(street_sand_d, world_xz)));
}

// Dust on a sidewalk or a yard's paving, at most `most` of it, thinner than on the carriageway, and
// the clean wet trail where it is swept. O(1), nothing without a sweeper.
void sweep_paving(vec2 world_xz, float most, inout vec3 albedo, inout float roughness) {
	float sand = street_sand(world_xz);
	if (street_dirt <= 0.0 && sand <= 0.0) {
		return;
	}
	vec2 swept = street_swept(world_xz + 0.16 * (vec2(sweep_noise(world_xz * 9.0), sweep_noise(world_xz.yx * 9.0 + 7.0)) - 0.5));
	float drift = 0.6 * sweep_noise(world_xz * 0.45) + 0.4 * sweep_noise(world_xz * 2.3 + 19.0);
	float cover = min(street_dirt * most * smoothstep(0.25, 0.85, drift) + 0.8 * sand * smoothstep(0.15, 0.65, drift), 0.95) * (1.0 - swept.x);
	albedo = mix(albedo, mix(vec3(0.255, 0.215, 0.158), vec3(0.36, 0.27, 0.16), min(sand, 1.0)), cover);
	albedo = mix(albedo, dot(albedo, vec3(0.3, 0.6, 0.1)) * vec3(0.67, 0.65, 0.62), 0.85 * swept.y);
	roughness = mix(mix(roughness, 0.98, cover), 0.42, 0.65 * swept.y);
}
#endif
