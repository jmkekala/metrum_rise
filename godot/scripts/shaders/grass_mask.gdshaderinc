// SPDX-License-Identifier: GPL-3.0-or-later

// What the blades' private top-down mask holds (`RENDER-108`, docs/terrain.md "GPU grass
// prototype"), written by grass_graded_mask.gdshader and grass_surface_mask.gdshader and read by
// grass.gdshader. Each part is linear over the ground, so it survives the mask's 0.5 m texels:
// R: 0 where no grass grows; else 1, plus a ditch's depth share, or beside a yard's bare edge
//    GRASS_MASK_SOFT_SCALE of its fringe's width in metres. Open on both sides of such an edge.
// G: how far the graded ground lies over (or under, negative) the source heightmap, metres.
// B: the clearance, metres out from the paving's nearest edge, negative in from its nearest bare one,
//    at most GRASS_MASK_CLEAR_M either way: that much on lawn far from any, the negative on plain
//    paving. Round a corner, whose distance is curved, a texel holds less, so that a point between
//    two texels does not read more than its own.
// A port of both rules: grass_mask_fixtures.rs. Change them together.

const float GRASS_MASK_CLEAR_M = 0.75;
// Farther from every edge no texel lies beside a root that the clearance decides, metres: the widest
// reach of a root into the paving and the texels' diagonal, and a little.
const float GRASS_MASK_FAR_M = 0.95;
// Small, so that a fringe read as a ditch's depth changes no blade one can see.
const float GRASS_MASK_SOFT_SCALE = 0.1;
// The widest fringe (outline.rs `GRAVEL_SOFT_M`), metres; under the least the edge is hard.
const float GRASS_MASK_SOFT_MOST_M = 0.30;
const float GRASS_MASK_SOFT_LEAST_M = 0.01;
// How far out from a hard edge a root stands (7 cm, and the filter's rounding), and out from the line
// the flecks reach on a soft one, metres.
const float GRASS_ROOT_HARD_M = 0.075;
const float GRASS_ROOT_SOFT_M = 0.03;
// How much of the flecks' reach the roots take, so each stands in a fleck and not at its rim.
const float GRASS_ROOT_FLECK_SHARE = 0.55;

// The Compatibility renderer's targets hold no negative value: there G and B are stored this much
// higher (G to 32 m of cut, in steps of 1 to 3 cm).
#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
const vec2 GRASS_MASK_BIAS = vec2(32.0, 1.0);
#else
const vec2 GRASS_MASK_BIAS = vec2(0.0);
#endif

vec3 grass_mask_texel(float open_ground, float rise_m, float clearance_m) {
	return vec3(open_ground, vec2(rise_m, clamp(clearance_m, -GRASS_MASK_CLEAR_M, GRASS_MASK_CLEAR_M))
		+ GRASS_MASK_BIAS);
}

// The mask as grass.gdshader reads it at any point, filtered.
vec3 grass_mask_read(vec3 texel) {
	return vec3(texel.r, texel.gb - GRASS_MASK_BIAS);
}

// The width of the fringe at a root from the mask read there, metres, 0 at a hard edge.
float grass_mask_soft_m(vec3 mask) {
	float soft_m = clamp((mask.r - 1.0) / GRASS_MASK_SOFT_SCALE, 0.0, GRASS_MASK_SOFT_MOST_M);
	return soft_m > GRASS_MASK_SOFT_LEAST_M ? soft_m : 0.0;
}

// Whether a blade may root at this clearance: `ragged` is how far in the flecks have come there
// (yard_edge.gdshaderinc `yard_ragged`), fringe widths.
bool grass_root_clear(float clearance_m, float soft_m, float ragged) {
	return clearance_m > (soft_m > 0.0
		? GRASS_ROOT_SOFT_M - GRASS_ROOT_FLECK_SHARE * soft_m * ragged
		: GRASS_ROOT_HARD_M);
}
