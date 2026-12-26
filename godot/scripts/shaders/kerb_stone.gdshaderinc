// SPDX-License-Identifier: GPL-3.0-or-later

// The kerb stone (`RENDER-83`): the granite of the road kerb's faces (`road_sidewalk_face.gdshader`)
// and of the lots' generated kerbs and stone rows (`lot_edge.gdshader`), one fragment so the two
// never drift. The including shader's vertex() sets `world_pos` and `world_normal`. Cloud shadow,
// rain and street lamps come with it. With KERB_STONE_GRAVEL defined, a piece whose `mouth.w` is 1
// is a gravel road's surface instead (`ROAD-148`).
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

#ifdef ROAD_SHOULDER
// Gravel share, place across the strip (0 at the asphalt, 1 at the ground).
varying vec2 shoulder;

float shoulder_hash(vec2 cell) {
	vec3 p = fract(vec3(cell.xyx) * 0.1031);
	p += dot(p, p.yzx + 33.33);
	return fract((p.x + p.y) * p.z);
}

float shoulder_noise(vec2 at) {
	vec2 cell = floor(at);
	vec2 f = at - cell;
	f = f * f * (3.0 - 2.0 * f);
	return mix(mix(shoulder_hash(cell), shoulder_hash(cell + vec2(1.0, 0.0)), f.x),
		mix(shoulder_hash(cell + vec2(0.0, 1.0)), shoulder_hash(cell + vec2(1.0, 1.0)), f.x), f.y);
}

// Crushed stone and sand beside the asphalt, darkening into soil where the ground takes over: over
// the same stone texture, so it costs no read. Returns the gravel's share.
float road_shoulder_albedo(float speck, inout vec3 albedo) {
	vec2 footprint = fwidth(world_pos.xz);
	if (shoulder.x <= 0.0) {
		return 0.0;
	}
	// Turned off the axes, as roads often follow them and the noise's lattice would show.
	vec2 at = vec2(0.83 * world_pos.x - 0.56 * world_pos.z, 0.56 * world_pos.x + 0.83 * world_pos.z);
	// Stones of 1-2 cm, gone before they are smaller than a pixel.
	float stones = (shoulder_hash(floor(at * 75.0)) - 0.5)
		* (1.0 - smoothstep(0.005, 0.016, max(footprint.x, footprint.y)));
	float broad = shoulder_noise(at * 0.9);
	float fine = shoulder_noise(at * 3.1 + 17.0);
	vec3 stone = vec3(0.195, 0.186, 0.166)
		* (0.85 + 0.20 * broad + 0.10 * fine + 0.55 * stones + 2.2 * (speck - 0.34));
	// The ground beside the road is mown grass seen from above: olive, not bare soil.
	vec3 soil = vec3(0.092, 0.112, 0.029) * (0.78 + 0.4 * fine + 0.5 * stones);
	// Wide and uneven, but always all ground at the strip's outer end, where the terrain takes over.
	float uneven = 0.75 * (broad - 0.5) + 0.75 * (fine - 0.5) + 0.4 * stones;
	float ground = smoothstep(0.40, 0.95, shoulder.y + 4.0 * shoulder.y * (1.0 - shoulder.y) * uneven);
	albedo = mix(albedo, mix(stone, soil, ground), shoulder.x);
	return shoulder.x;
}
#endif

#ifdef KERB_STONE_GRAVEL
#include "res://scripts/shaders/road_surface_finnish.gdshaderinc"

// Metres in the road's axes (on a junction the world's), metres in from the gravel's outer edge
// as fr_gravel thins it, and 1 on gravel, 0 on stone; w is one value over a triangle.
varying vec4 mouth;
#endif

void fragment() {
#ifdef KERB_STONE_GRAVEL
	// Every lane of a quad takes the same branch (mouth.w), so both may take derivatives.
	if (mouth.w > 0.5) {
		// What road_asphalt.gdshader draws beside it: the same call at the same world point. No
		// wheel track reaches the walking room, so the lanes' place is left out.
		vec3 gravel;
		float gravel_roughness;
		float height_m;
		vec2 micro_slope;
		float water;
		fr_gravel_surface(detail_texture, world_pos.xz, mouth.xy, false, 3.5,
			clamp(weather_rain.y, 0.0, 1.0), length(fwidth(mouth.xy)), vec4(0.0, 0.0, 0.0, mouth.z),
			gravel, gravel_roughness, height_m, micro_slope, water);
		vec3 relief = fr_relief_normal(mouth.xy, height_m, micro_slope, water);
		// The tangent frame along mouth.xy, as road_asphalt.gdshader takes it along the road.
		vec3 across_x = cross(dFdy(VERTEX), NORMAL);
		vec3 across_y = cross(NORMAL, dFdx(VERTEX));
		vec2 step_x = dFdx(mouth.xy);
		vec2 step_y = dFdy(mouth.xy);
		vec3 t = across_x * step_x.x + across_y * step_y.x;
		vec3 b = across_x * step_x.y + across_y * step_y.y;
		float frame_scale = inversesqrt(max(max(dot(t, t), dot(b, b)), 1e-20));
		TANGENT = t * frame_scale;
		BINORMAL = b * frame_scale;
		ALBEDO = gravel;
		NORMAL_MAP = relief * 0.5 + 0.5;
		ROUGHNESS = gravel_roughness;
	} else {
#endif
	vec3 face_normal = normalize(world_normal);
	float horizontal_mask = smoothstep(0.45, 0.80, abs(face_normal.y));
	vec2 top_uv = world_pos.xz * uv_scale;
	vec2 wall_uv = vertical_face_uv(world_pos, face_normal);
	vec2 detail_uv = mix(wall_uv, top_uv, horizontal_mask);

	vec2 metres = detail_uv / max(uv_scale, vec2(1.0e-4));
	float speck = texture(detail_texture, metres / 0.35).r;
	vec3 albedo = granite_albedo * (0.72 + 0.85 * (speck - 0.34)) * tint.rgb;
#ifdef ROAD_SHOULDER
	float gravel = road_shoulder_albedo(speck, albedo);
#endif
	vec3 normal = texture(normal_tex, detail_uv).rgb;
	float normal_strength = mix(vertical_normal_strength, 1.0, horizontal_mask);
	normal = mix(vec3(0.5, 0.5, 1.0), normal, normal_strength);
	float roughness = texture(roughness_tex, detail_uv).r;
#ifdef ROAD_SHOULDER
	roughness = mix(roughness, 0.97, gravel);
#endif

	weather_wet_surface(weather_wetness((INV_VIEW_MATRIX * vec4(NORMAL, 0.0)).y), 0.9, albedo,
		roughness);
	ALBEDO = albedo;
	NORMAL_MAP = normal;
	ROUGHNESS = roughness;
#ifdef KERB_STONE_GRAVEL
	}
#endif
	METALLIC = 0.0;
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	EMISSION += ALBEDO * (1.0 - METALLIC) * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL,
		NORMAL_MAP, NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
}
