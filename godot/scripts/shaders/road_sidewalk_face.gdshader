shader_type spatial;
render_mode cull_disabled, depth_draw_opaque;

// Road skirts (TERRAIN-07-B, docs/terrain.md "Skirts"): the skirt material sets `skirt`, and its
// UV.y is 1 on a skirt's bottom vertex, 0.5 m below the outer chain, and 0 on the chain (in
// between at chunk-line clip points). Coarser terrain far away sags further below a road's edge,
// so the bottom deepens with the camera distance, measured as terrain.gd measures patch LOD:
// 0.5 m to 64 m, 1 m to 2 km, 7.5 m to 5 km, 15 m to 12 km and 30 m beyond (TERRAIN-07-D round
// 8, T34 (b): under the cut arm a fill's edge sags by up to k s / sqrt(2) for a lattice spacing s,
// across a cell's diagonal: GL0's and GL1's 0.5 and 1 m within 160 m, GL2's 2 m from 128 m, the GL3
// base lattice's 20, 40 and 80 m past 2 km; before it 0.5, 2.5, 5 and 10 m, a cut's k s / 4). A
// clip point moves in
// proportion, so within one distance band a deepened strip stays planar; a point two chunks
// share gets the same drop in both.
uniform bool skirt = false;
const float SKIRT_NEAR_DEPTH_M = 0.5;

// The kerb layer also carries the gravel shoulders of roads without a sidewalk (shoulder_color and
// ShoulderSlope in rust/sim/src/simulation/network/render/road): COLOR.a is 0 there and UV is the gravel's
// share and the place across the strip.
#define ROAD_SHOULDER
#include "res://scripts/shaders/kerb_stone.gdshaderinc"

float skirt_depth_m(float distance_m) {
	if (distance_m <= 64.0) {
		return SKIRT_NEAR_DEPTH_M;
	}
	if (distance_m <= 2000.0) {
		return 1.0;
	}
	if (distance_m <= 5000.0) {
		return 7.5;
	}
	if (distance_m <= 12000.0) {
		return 15.0;
	}
	return 30.0;
}

void vertex() {
	world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	if (skirt) {
		// Road chunks are translated, never rotated or scaled: a model-space drop is a world one.
		float camera_m = distance(world_pos, INV_VIEW_MATRIX[3].xyz);
		float drop_m = (skirt_depth_m(camera_m) - SKIRT_NEAR_DEPTH_M) * UV.y;
		VERTEX.y -= drop_m;
		world_pos.y -= drop_m;
	}
	shoulder = !skirt && COLOR.a < 0.5 ? UV : vec2(0.0);
	world_normal = normalize((MODEL_MATRIX * vec4(NORMAL, 0.0)).xyz);
}
