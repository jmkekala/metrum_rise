// SPDX-License-Identifier: GPL-3.0-or-later

// The kerb stone (`RENDER-83`): the granite of the road kerb's faces (`road_sidewalk_face.gdshader`)
// and of the lots' generated kerbs and stone rows (`lot_edge.gdshader`), one fragment so the two
// never drift. The including shader's vertex() sets `world_pos` and `world_normal`. Cloud shadow,
// rain and street lamps come with it.
uniform sampler2D albedo_tex : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D normal_tex : hint_normal, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D roughness_tex : hint_roughness_r, filter_linear_mipmap_anisotropic, repeat_enable;

uniform vec2 uv_scale = vec2(0.12, 0.12);
uniform vec2 vertical_uv_scale = vec2(0.12, 0.12);
uniform vec4 tint : source_color = vec4(1.0);
uniform float vertical_normal_strength = 0.25;
// Granite kerbstones: light grey with dark mica and feldspar specks from the aggregate texture
// (R channel, linear), sampled per metre of kerb.
uniform sampler2D detail_texture : filter_linear_mipmap_anisotropic, repeat_enable;
uniform vec3 granite_albedo = vec3(0.40, 0.395, 0.38);

varying vec3 world_pos;
varying vec3 world_normal;
uniform float specular = 0.5;

// Godot's lighting with the cloud shadow on the sun; reads `specular`.
#include "res://scripts/shaders/standard_light.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"

vec2 vertical_face_uv(vec3 pos, vec3 normal) {
	vec2 tangent = vec2(-normal.z, normal.x);
	float tangent_len = length(tangent);
	if (tangent_len <= 0.001) {
		tangent = vec2(1.0, 0.0);
	} else {
		tangent /= tangent_len;
	}
	return vec2(dot(pos.xz, tangent), pos.y) * vertical_uv_scale;
}

#include "res://scripts/shaders/street_lamp_light.gdshaderinc"

void fragment() {
	vec3 face_normal = normalize(world_normal);
	float horizontal_mask = smoothstep(0.45, 0.80, abs(face_normal.y));
	vec2 top_uv = world_pos.xz * uv_scale;
	vec2 wall_uv = vertical_face_uv(world_pos, face_normal);
	vec2 detail_uv = mix(wall_uv, top_uv, horizontal_mask);

	vec2 metres = detail_uv / max(uv_scale, vec2(1.0e-4));
	float speck = texture(detail_texture, metres / 0.35).r;
	vec3 albedo = granite_albedo * (0.72 + 0.85 * (speck - 0.34)) * tint.rgb;
	vec3 normal = texture(normal_tex, detail_uv).rgb;
	float normal_strength = mix(vertical_normal_strength, 1.0, horizontal_mask);
	normal = mix(vec3(0.5, 0.5, 1.0), normal, normal_strength);
	float roughness = texture(roughness_tex, detail_uv).r;

	weather_wet_surface(weather_wetness((INV_VIEW_MATRIX * vec4(NORMAL, 0.0)).y), 0.9, albedo,
		roughness);
	ALBEDO = albedo;
	NORMAL_MAP = normal;
	ROUGHNESS = roughness;
	METALLIC = 0.0;
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	EMISSION += ALBEDO * (1.0 - METALLIC) * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL,
		NORMAL_MAP, NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
}
