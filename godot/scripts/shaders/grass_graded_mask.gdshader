// SPDX-License-Identifier: GPL-3.0-or-later

shader_type spatial;
render_mode unshaded, cull_disabled, fog_disabled;

// The mask draws the graded renderer's cell MultiMeshes into grass.gd's private top-down
// viewport. A base cell has slot -1 and is natural; a graded cell keeps grass only outside the
// road/portal SDF and outside authored paving classes. The graded ground's rise against the source
// heightmap goes with it, so blades stand on the graded ground, and the distance to a yard's edge,
// so they stand up to it (grass_mask.gdshaderinc has the channels).
// The cells move their vertices onto walled pad sides as the terrain does, and keep no grass
// within WALL_GRASS_CLEAR_M of such a wall (`TERRAIN-83`).
uniform float terrain_cell_m = 5.0;
uniform sampler2D heightmap : repeat_disable, filter_linear;
uniform vec2 heightmap_texture_size;
uniform vec2 inner_sample_offset_texels;

#define TERRAIN_GRADED
// The clearance is wanted on the lawn beside an edge too.
#define CELL_LAWN_EDGE true
#include "res://scripts/shaders/terrain_cells.gdshaderinc"
#include "res://scripts/shaders/grass_mask.gdshaderinc"

varying vec2 mask_cell_local_m;
varying flat ivec2 mask_cell;
// Linear over each cell triangle, as the terrain surface interpolates its delta.
varying float mask_delta_m;
varying float drain_depth;
// 1 at a vertex moved onto a walled pad side (`TERRAIN-83`), 0 elsewhere: linear over a triangle,
// it falls from the wall's line to 0 at the triangle's unmoved vertex.
varying float mask_wall;

// How far from a walled pad side's line the mask clears the grass, metres: at least half the
// mask's 0.5 m texel, so a texel row along the wall is always cleared, and the four 0.8 m root
// taps (grass.gdshader) then keep every root whose taps would straddle the wall, which would
// stand it on the face at their mean height, off it.
const float WALL_GRASS_CLEAR_M = 0.3;

// The mask's texel, metres (grass.gd: MASK_SIZE over a patch).
const float MASK_TEXEL_M = 0.5;

bool beside_yard(CellPaving mask) {
	return abs(mask.edge_m) < 1e29;
}

float capped_m(float clearance_m) {
	return clamp(clearance_m, -GRASS_MASK_CLEAR_M, GRASS_MASK_CLEAR_M);
}

void vertex() {
	int cell_hm = int(round(terrain_cell_m * 2.0));
	CellFrame cell = cell_frame(INSTANCE_CUSTOM, cell_hm);
	ivec2 k = ivec2(round(VERTEX.xz));
	ivec2 p = cell_vertex_position_hm(cell, k, cell_codes(INSTANCE_CUSTOM), cell_hm);
	ivec2 patch_centre_hm = (cell_patch_rect_hm.xy + cell_patch_rect_hm.zw) / 2;
	// The terrain surface's vertex as drawn: a point moved onto a walled pad side moves here too,
	// so the mask's pad and bank end on the wall's line as the terrain's do.
	vec4 texel = cell.slot < 0 ? vec4(0.0) : cell_vertex_texel(cell, p);
	vec2 drawn_m = cell_drawn_m(cell, p, texel.a);
	VERTEX = vec3(vec2(cell.origin_hm - patch_centre_hm) * 0.5 + drawn_m, 0.0).xzy;
	mask_cell_local_m = drawn_m;
	mask_cell = ivec2(cell.slot, cell.code);
	mask_delta_m = texel.r;
	drain_depth = fract(texel.a);
	mask_wall = texel.a >= 8192.0 ? 1.0 : 0.0;
}

void fragment() {
	// The distance to a walled pad side's line where a triangle has a moved vertex: mask_wall is
	// linear in the triangle and 1 on that line, so the distance is (1 - w) over its gradient,
	// metres (the mask's orthographic top-down pixels are square: one pixel step's length in the
	// tile frame is the pixel's size). Taken in every lane, before any branch.
	vec2 wall_step = vec2(dFdx(mask_wall), dFdy(mask_wall));
	float pixel_m = length(dFdx(mask_cell_local_m));
	float wall_slope = length(wall_step) / max(pixel_m, 1e-6);
	bool beside_wall = mask_wall > 0.0
		&& (1.0 - mask_wall) < WALL_GRASS_CLEAR_M * max(wall_slope, 1e-6);
	if (mask_cell.x < 0) {
		ALBEDO = grass_mask_texel(1.0, 0.0, GRASS_MASK_CLEAR_M);
	} else {
		CellFrame frame = cell_frame_from(mask_cell, int(round(terrain_cell_m * 2.0)));
		CellMask here = cell_mask(frame, mask_cell_local_m, true);
		CellPaving mask = here.paving;
		// Where a bare edge is named the clearance alone says which side of it a root may stand on;
		// closed paving there would hold the blades off by the root taps' reach.
		bool yard = beside_yard(mask);
		float open_ground = float(here.sdf >= 0.0 && (mask.class_id == 0 || yard) && !beside_wall);
		float clearance = capped_m(-mask.edge_m);
		// Spare range above one in the floating-point grass mask.
		float spare = drain_depth;
		if (yard) {
			// Half way to each neighbour the filter reads the two texels' mean: this one gives up what
			// that lies over the distance there, twice, as a point of paving may end nearer to one of
			// them, and takes the narrowest fringe about it, so none reaches over a hard edge's end.
			// Along one straight edge the distances follow from this one; about a corner, an end or two
			// edges it takes 16 more masks. Farther off no root is near enough to read the texel, and
			// only the finest level's cells lie within the blades' reach.
			float over_m = 0.0;
			float soft_m = mask.soft_m;
			bool even = mask.slope != vec2(0.0);
			bool far = !even && (frame.code != 0 || abs(mask.edge_m) >= GRASS_MASK_FAR_M);
			for (int k = 0; k < 9 && !far; k++) {
				vec2 way = vec2(float(k % 3 - 1), float(k / 3 - 1)) * MASK_TEXEL_M;
				if (even) {
					float rise_m = dot(mask.slope, way);
					over_m = max(over_m, 0.5 * (clearance + capped_m(rise_m - mask.edge_m))
						- capped_m(0.5 * rise_m - mask.edge_m));
					continue;
				}
				if (k == 4) {
					continue;
				}
				CellPaving half_way = cell_mask(frame, mask_cell_local_m + 0.5 * way, true).paving;
				CellPaving next = cell_mask(frame, mask_cell_local_m + way, true).paving;
				over_m = max(over_m, 0.5 * (clearance + capped_m(-next.edge_m)) - capped_m(-half_way.edge_m));
				soft_m = beside_yard(half_way) ? min(soft_m, half_way.soft_m) : soft_m;
				soft_m = beside_yard(next) ? min(soft_m, next.soft_m) : soft_m;
			}
			clearance -= 2.0 * over_m;
			spare = GRASS_MASK_SOFT_SCALE * soft_m;
		}
		ALBEDO = grass_mask_texel(open_ground * (1.0 + spare), mask_delta_m, clearance);
	}
}
