// SPDX-License-Identifier: GPL-3.0-or-later

shader_type spatial;
render_mode unshaded, cull_disabled, fog_disabled;

// The mask draws the graded renderer's cell MultiMeshes into grass.gd's private top-down
// viewport. A base cell has slot -1 and is natural; a graded cell keeps grass only outside the
// road/portal SDF and outside authored paving classes. G and B carry the graded ground's rise and
// cut against the source heightmap (the target is RGBA16F), so blades stand on the graded ground.
// The cells move their vertices onto walled pad sides as the terrain does, and keep no grass
// within WALL_GRASS_CLEAR_M of such a wall (`TERRAIN-83`).
uniform float terrain_cell_m = 5.0;
uniform sampler2D heightmap : repeat_disable, filter_linear;
uniform vec2 heightmap_texture_size;
uniform vec2 inner_sample_offset_texels;

#define TERRAIN_GRADED
#include "res://scripts/shaders/terrain_cells.gdshaderinc"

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
		ALBEDO = vec3(1.0);
	} else {
		CellMask mask = cell_mask(
			cell_frame_from(mask_cell, int(round(terrain_cell_m * 2.0))), mask_cell_local_m
		);
		// Spare range above one in the floating-point grass mask.
		float open_ground = float(mask.sdf >= 0.0 && mask.class_id == 0 && !beside_wall);
		ALBEDO = vec3(open_ground * (1.0 + drain_depth),
			max(mask_delta_m, 0.0), max(-mask_delta_m, 0.0));
	}
}
