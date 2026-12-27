// SPDX-License-Identifier: GPL-3.0-or-later

shader_type spatial;
render_mode world_vertex_coords, cull_disabled;

#define SCATTER_CUTOUT
#include "res://scripts/shaders/scatter_plant.gdshaderinc"
#include "res://scripts/shaders/terrain_brush.gdshaderinc"

uniform sampler2D foliage_mask : source_color, filter_linear_mipmap, repeat_disable;
// The atlas's mean opaque colour and mean depth term (saplings.json).
uniform vec3 leaf_mean = vec3(0.6);
uniform float leaf_depth_mean = 0.675;

void fragment() {
	// The authored normals describe the crown, not the card: both faces keep them.
	NORMAL = FRONT_FACING ? NORMAL : -NORMAL;
	float depth = textureLod(foliage_mask, UV, log2(float(textureSize(foliage_mask, 0).x)) - 5.0).a;
	vec4 leaf = texture(foliage_mask, UV);
	ALBEDO = foliage_colour(COLOR.rgb * canopy_light * (1.0 + 0.55 * (leaf_depth_mean - depth)) * leaf.rgb
		/ leaf_mean);
	ROUGHNESS = 1.0;
	SPECULAR = 0.0;
	IRRADIANCE = open_sky;
	BACKLIGHT = vegetation_backlight(COLOR.rgb) * canopy_light;
	float threshold = vegetation_dither_threshold(
		vegetation_dither_pixel(FRAGCOORD.xy, PROJECTION_MATRIX, VIEWPORT_SIZE));
	ALPHA = threshold >= keeps.x && threshold < keeps.y ? leaf.a : 0.0;
	ALPHA_SCISSOR_THRESHOLD = 0.4;
	if (terrain_brush_enabled) {
		apply_terrain_brush((INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz, ALBEDO, EMISSION);
	}
}

void light() {
	float shadow = vegetation_shadow(ATTENUATION, LIGHT_IS_DIRECTIONAL, shadow_keep);
	if (LIGHT_IS_DIRECTIONAL) {
		shadow *= cloud_sun;
	}
	DIFFUSE_LIGHT += vegetation_diffuse_light(NORMAL, LIGHT, LIGHT_COLOR, shadow, BACKLIGHT, 0.0);
}
