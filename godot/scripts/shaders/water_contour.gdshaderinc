// SPDX-License-Identifier: GPL-3.0-or-later

// The waterline as the water draws it, for the ground under and beside it: the terrain's lake bed
// and the grass's dry bank. Needs the watermap, heightmap, watermap_texture_size,
// inner_sample_offset_texels and watermap_inner_sample_offset_texels uniforms of a terrain patch.

// The water column over a ground point as the water draws it (water.gdshader contour_depth_m):
// the level of the wet corners of the point's water cell (ground plus depth, as the water's
// surface takes them) above the drawn ground `ground_y`, never more than the bilinear depth.
// Negative on the dry bank above the level; -1000 in a cell with no wet corner. The bilinear
// depth alone is above zero across the whole cell beside a wet sample, so the bed colour reached
// up to 8 m onto dry land and drew a near-black ring round every lake. O(1): eight texel reads.
// The water and height textures sample one lattice, offset by their borders.
float terrain_bed_depth(vec2 water_uv, float ground_y) {
	vec2 size = max(watermap_texture_size, vec2(1.0));
	ivec2 first = ivec2(floor(water_uv * size - 0.5));
	ivec2 to_height = ivec2(round(inner_sample_offset_texels - watermap_inner_sample_offset_texels));
	ivec2 water_last = ivec2(size) - ivec2(1);
	ivec2 height_last = textureSize(heightmap, 0) - ivec2(1);
	float level = 0.0;
	float wet = 0.0;
	for (int corner = 0; corner < 4; corner++) {
		ivec2 at = clamp(first + ivec2(corner % 2, corner / 2), ivec2(0), water_last);
		float depth = texelFetch(watermap, at, 0).r;
		if (depth > 0.001) {
			level += texelFetch(heightmap, clamp(at + to_height, ivec2(0), height_last), 0).r + depth;
			wet += 1.0;
		}
	}
	if (wet <= 0.0) {
		return -1000.0;
	}
	return min(level / wet - ground_y, texture(watermap, water_uv).r);
}
