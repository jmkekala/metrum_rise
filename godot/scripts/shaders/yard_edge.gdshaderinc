// SPDX-License-Identifier: GPL-3.0-or-later

// The soft edge of a yard's paving (`RENDER-108`): the grass comes in over it in flecks, and along
// it the paving is worn by the soil and dust the grass holds. Both follow the exact distance to the
// drawn outline that cell_mask gives (`edge_m`, `soft_m`). A fleck is the ground itself, its class
// open ground, so it takes the lawn's colour, light, rain and snow. Arithmetic alone: no texture, no
// derivative. Include road_surface_finnish.gdshaderinc first, whose ragged edge this is, on the same
// world lattice, so a yard's flecks run on into a sidewalk's.

// The fringe's full width on paving, metres (outline.rs `PAVED_SOFT_M`): `soft_m` holds a gravel
// yard's wider one and every thinner stretch.
const float YARD_PAVED_THIN_M = 0.20;
// Which grain the flecks have: 3 the road edge's clumps, tufts and pebbles, 4 with single blades and
// more contrast.
const int YARD_FRINGE_LAYERS = 3;
// The flecks' farthest reach, fringe widths.
const float YARD_FRINGE_MOST = 1.9;
// Where fringe and band fade out: by a pixel's size on the ground, and by the distance from the
// camera, before the ground's coarser level starts, metres.
const vec2 YARD_FADE_PIXEL_M = vec2(0.06, 0.12);
const vec2 YARD_FADE_FAR_M = vec2(190.0, 230.0);
// The worn band: how far in it reaches at its narrowest and widest, its strength and its colour.
const vec2 YARD_WORN_REACH_M = vec2(0.25, 1.0);
const float YARD_WORN_STRENGTH = 0.75;
const vec3 YARD_WORN = vec3(0.105, 0.092, 0.058);

// How much of the soft edge is drawn, 1 near to 0, for a pixel of `pixel_m` metres on the ground.
float yard_fade(float pixel_m, float distance_m) {
	return (1.0 - smoothstep(YARD_FADE_PIXEL_M.x, YARD_FADE_PIXEL_M.y, pixel_m))
		* (1.0 - smoothstep(YARD_FADE_FAR_M.x, YARD_FADE_FAR_M.y, distance_m));
}

// The size of a pixel on the ground, metres, where there is no derivative to take it from (a blade's
// root, which fades with the flecks about it): on flat ground exactly the mean of the pixel's two
// sides that the ground takes. `depth_m` along the view, `over_m` the camera's height over the
// ground's plane there, `pixel_share` a pixel's width at a depth of one metre.
float yard_pixel_at(float depth_m, float over_m, float pixel_share) {
	return pixel_share * depth_m * sqrt(max(depth_m, 0.0) / max(over_m, 1e-3));
}

// How far in the grass has come at a point, fringe widths. `aa` is half a pixel's metres.
float yard_ragged(vec2 world_xz, float aa) {
	float tufts = fr_tufts(world_xz, aa);
	float pebble = fr_pebbles(world_xz, aa);
	if (YARD_FRINGE_LAYERS == 3) {
		return fr_ragged(world_xz, tufts, pebble);
	}
	float clump = fr_noise2(mod(world_xz, 256.0) * 1.9);
	float blade = mix(0.5, fr_noise2(mod(world_xz, 64.0) * 61.0 + 29.0), 1.0 - smoothstep(0.003, 0.010, aa));
	float even = 0.24 * clump + 0.26 * tufts + 0.26 * pebble + 0.24 * blade;
	return clamp((even - 0.5) * 2.6 + 0.5, 0.0, YARD_FRINGE_MOST);
}

// Whether grass covers the paving `edge_m` metres in from a bare edge whose fringe is `soft_m` wide.
bool yard_fleck(vec2 world_xz, float edge_m, float soft_m, float fade, float pixel_m) {
	float width = soft_m * fade;
	return edge_m < width * YARD_FRINGE_MOST && edge_m < width * yard_ragged(world_xz, pixel_m * 0.5);
}

// The worn band over a paving's own look, `share` of its full strength.
void yard_worn(vec2 world_xz, float edge_m, float share, inout vec3 albedo, inout vec3 normal_map) {
	if (share <= 0.0 || edge_m >= YARD_WORN_REACH_M.y) {
		return;
	}
	vec2 q = mod(world_xz, 256.0);
	float patchy = 0.55 * fr_noise2(q * 0.9 + 5.0) + 0.45 * fr_noise2(q * 4.5 + 17.0);
	float speck = fr_noise2(q * 31.0);
	float worn = 1.0 - smoothstep(0.0, mix(YARD_WORN_REACH_M.x, YARD_WORN_REACH_M.y, patchy), edge_m);
	worn *= share * YARD_WORN_STRENGTH * (0.62 + 0.38 * smoothstep(0.25, 0.75, speck));
	albedo = mix(albedo, YARD_WORN * (0.75 + 0.5 * speck), worn);
	normal_map = mix(normal_map, vec3(0.5, 0.5, 1.0), 0.5 * worn);
}
