// SPDX-License-Identifier: GPL-3.0-or-later

shader_type spatial;
render_mode world_vertex_coords;

#include "res://scripts/shaders/scatter_plant.gdshaderinc"

uniform sampler2D bark_albedo : source_color, hint_default_white, filter_linear_mipmap, repeat_enable;
uniform vec3 bark_mean = vec3(1.0);

void fragment() {
	ALBEDO = foliage_colour(COLOR.rgb * texture(bark_albedo, UV).rgb / bark_mean) * canopy_light;
	ROUGHNESS = 1.0;
	SPECULAR = 0.0;
	IRRADIANCE = open_sky;
}

void light() {
	float shadow = vegetation_shadow(ATTENUATION, LIGHT_IS_DIRECTIONAL, shadow_keep);
	if (LIGHT_IS_DIRECTIONAL) {
		shadow *= cloud_sun;
	}
	DIFFUSE_LIGHT += vegetation_diffuse_light(NORMAL, LIGHT, LIGHT_COLOR, shadow, vec3(0.0), 0.0);
}
