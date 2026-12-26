shader_type spatial;
render_mode blend_mix, depth_draw_never, cull_disabled, diffuse_burley, specular_schlick_ggx, shadows_disabled;
// SPDX-License-Identifier: GPL-3.0-or-later
// The see-through glass of the driven vehicle's close-up (docs/vehicles.md "Close-up of the driven
// vehicle"). The albedo's alpha is the pane's opacity; what it mirrors is not dimmed with it.

uniform sampler2D albedo_texture : source_color, filter_linear_mipmap, repeat_disable;
uniform sampler2D orm_texture : hint_default_white, filter_linear_mipmap, repeat_disable;
uniform float specular = 0.6;

#define STANDARD_LIGHT_DIFFUSE_BURLEY
#include "res://scripts/shaders/standard_light.gdshaderinc"
#include "res://scripts/shaders/driven_body.gdshaderinc"
#include "res://scripts/shaders/driven_doors.gdshaderinc"

void vertex() {
	open_rear(int(CUSTOM0.x) & 255, VERTEX, NORMAL);
	mat3 turn = driven_body_turn();
	VERTEX = driven_body_place(VERTEX, turn);
	NORMAL = turn * NORMAL;
}

void fragment() {
	vec4 pane = texture(albedo_texture, UV);
	ALBEDO = pane.rgb;
	ROUGHNESS = texture(orm_texture, UV).g;
	METALLIC = 0.0;
	SPECULAR = specular;
	// More mirror and less view through it at a glancing angle.
	float edge = pow(1.0 - abs(dot(NORMAL, VIEW)), 4.0);
	ALPHA = mix(pane.a, 1.0, 0.7 * edge);
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
}
