// SPDX-License-Identifier: GPL-3.0-or-later

shader_type spatial;
render_mode unshaded, cull_disabled, world_vertex_coords, fog_disabled;

#include "res://scripts/shaders/grass_mask.gdshaderinc"

void vertex() {
	// Flatten this private mask draw; graded cell masks cover roads and paved sites separately.
	VERTEX.y = 0.0;
}

void fragment() {
	// Natural ground at the source height, far from any yard.
	ALBEDO = grass_mask_texel(1.0, 0.0, GRASS_MASK_CLEAR_M);
}
