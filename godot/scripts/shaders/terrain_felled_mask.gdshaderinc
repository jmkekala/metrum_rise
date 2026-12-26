// SPDX-License-Identifier: GPL-3.0-or-later

// Where a forest area's compartments stand bare and since when (`ECON-82` round F3b,
// docs/terrain.md "Cliffs, coal pits, retaining walls"), for the ground (terrain_felled.gdshaderinc)
// and the grass blades. Rust's felling calendar fills the mask; nothing here repeats its rule.
// Callers supply noise2d and the global peat_game_day, the day shown.
// Left out of the Compatibility renderer, whose terrain has no texture unit left (`TERRAIN-16`):
// a cut patch is plain grass there.
#if CURRENT_RENDERER != RENDERER_COMPATIBILITY

// 16 m texels. R: 1 where the forest stood and is cut. G, by texel: the day of the cut modulo 128,
// plus 128 where the area's strip roads run along world z.
uniform sampler2D felled_ground_texture : hint_default_black, repeat_disable, filter_linear;
uniform vec4 felled_ground_world_bounds = vec4(0.0);

const float FELLED_DAY_CYCLE = 128.0;
// A patch's edge wanders by up to so many metres out and in, in bays of about this length. Out it
// stays under half a texel (8 m), or the edge would leave the coverage's filter.
const float FELLED_EDGE_OUT_M = 6.0;
const float FELLED_EDGE_IN_M = 15.0;
const float FELLED_EDGE_BAY_M = 26.0;
// The mask's coverage over which the edge fades, about its middle: 0.1 is 1.6 m to either side.
const float FELLED_EDGE_SOFT = 0.10;
// The grass comes through between these ages, days; the last bare day is the 14th.
const float FELLED_GRASS_FROM_DAYS = 9.0;
const float FELLED_GRASS_TO_DAYS = 16.0;

struct FelledCut {
	float share; // 0 outside the cut patches
	float age; // days since the cut
	bool along_z; // the strip roads' direction
};

// The cut at `world_xz` for a pixel of `pixel_m` on the ground. Outside the forest areas'
// rectangle a bounds test and nothing read; in it one read; in and beside a cut patch two more.
FelledCut felled_cut(vec2 world_xz, float pixel_m) {
	FelledCut cut = FelledCut(0.0, 0.0, false);
	vec4 bounds = felled_ground_world_bounds;
	vec2 uv = (world_xz - bounds.xy) / max(bounds.zw, vec2(0.001));
	if (bounds.z <= 0.0 || any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) {
		return cut;
	}
	float reached = textureLod(felled_ground_texture, uv, 0.0).r;
	if (reached <= 0.0) {
		return cut;
	}
	vec2 size = vec2(textureSize(felled_ground_texture, 0));
	vec2 bay = world_xz / FELLED_EDGE_BAY_M;
	vec2 wander = vec2(noise2d(bay), noise2d(bay + vec2(31.0, 57.0))) * 0.7
		+ vec2(noise2d(bay * 3.7 + vec2(7.0, 3.0)), noise2d(bay * 3.7 + vec2(43.0, 11.0))) * 0.3;
	float reach_m = mix(FELLED_EDGE_OUT_M, FELLED_EDGE_IN_M, smoothstep(0.2, 0.9, reached));
	// The noise keeps to its middle: stretched, the edge uses its whole reach.
	vec2 sway = clamp((wander * 2.0 - 1.0) * 1.8, -1.0, 1.0);
	vec2 at = clamp(uv + sway * reach_m / bounds.zw, 0.0, 1.0) * size - 0.5;
	// The four texels round the point, read at their common corner so that the four are certain.
	vec2 corner = (floor(at) + 1.0) / size;
	vec2 f = at - floor(at);
	vec4 near = vec4((1.0 - f.x) * f.y, f.x * f.y, f.x * (1.0 - f.y), (1.0 - f.x) * (1.0 - f.y))
		* textureGather(felled_ground_texture, corner, 0);
	vec4 word = floor(textureGather(felled_ground_texture, corner, 1) * 255.0 + 0.5);
	float cover = near.x + near.y + near.z + near.w;
	float soft = max(FELLED_EDGE_SOFT, pixel_m / 32.0);
	cut.share = smoothstep(0.5 - soft, 0.5 + soft, cover);
	// Patches of two ages meet within a few metres: the nearer texel outweighs the others.
	vec4 pull = near * near * near;
	vec4 day = mod(word, FELLED_DAY_CYCLE);
	vec4 age = mod(float(peat_game_day % 128) - day + FELLED_DAY_CYCLE, FELLED_DAY_CYCLE);
	cut.age = dot(pull, age) / max(dot(pull, vec4(1.0)), 1e-9);
	cut.along_z = dot(pull, step(FELLED_DAY_CYCLE, word)) * 2.0 > dot(pull, vec4(1.0));
	return cut;
}

// How far the grass has come back at an age, 0 to 1.
float felled_regrowth(float age) {
	return clamp((age - FELLED_GRASS_FROM_DAYS) / (FELLED_GRASS_TO_DAYS - FELLED_GRASS_FROM_DAYS), 0.0, 1.0);
}

// The part of the ground at `world_xz` that grass has taken back: tufts first, then between them.
// The blades stand on it and the bare ground's drawing leaves it.
float felled_grass_share(vec2 world_xz, float age, float pixel_m) {
	float grown = felled_regrowth(age);
	float tufts = mix(noise2d(world_xz / 2.6) * 0.6 + noise2d(world_xz / 9.0) * 0.4, 0.5,
		smoothstep(1.0, 4.0, pixel_m));
	return (1.0 - smoothstep(0.55, 0.80, tufts + 0.35 - grown * 0.55)) * step(0.0001, grown);
}

#endif
