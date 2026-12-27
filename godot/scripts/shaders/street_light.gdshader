shader_type spatial;
render_mode cull_back, depth_draw_opaque;

// Street lights (`ROAD-59`), one merged surface per model built by street_lights.gd. COLOR.rgb is
// the part's sRGB base colour, or for the lamp lens its emission colour; COLOR.a is the part
// (0 pole, 0.5 housing, 1 lamp lens). UV holds (roughness, metallic).

global uniform vec2 scene_window_clock;

// Lens luminance at night, in the scene's emission units.
global uniform float scene_hdr_sources; // light sources on an HDR screen, scene_lighting.gd
uniform float lamp_energy = 4.0;
// Sun elevations in degrees over which the lamps come on as it sets.
uniform vec2 lamps_on_elevation_deg = vec2(4.0, -2.0);
uniform float specular = 0.5;
#include "res://scripts/shaders/standard_light.gdshaderinc"

uniform vec3 lens_albedo : source_color = vec3(0.78, 0.78, 0.76);

vec3 srgb_to_linear(vec3 c) {
	return mix(c / 12.92, pow((c + 0.055) / 1.055, vec3(2.4)), step(vec3(0.04045), c));
}

#define SCENE_WINDOW_CLOCK_DECLARED
#include "res://scripts/shaders/street_lamp_light.gdshaderinc"

void fragment() {
	float lens = step(0.75, COLOR.a);
	vec3 part = srgb_to_linear(COLOR.rgb);
	float night = smoothstep(lamps_on_elevation_deg.x, lamps_on_elevation_deg.y, scene_window_clock.y);
	ALBEDO = mix(part, lens_albedo, lens);
	// Zinc on an outdoor pole weathers to a dull neutral grey in a season. As bare metal it mirrored
	// the clear sky and stood blue in the street.
	float zinc = UV.y;
	float grey = dot(ALBEDO, vec3(0.2126, 0.7152, 0.0722));
	ALBEDO = mix(ALBEDO, vec3(grey), min(zinc * 1.4, 1.0));
	// A tarred wooden pole greys too; its model's red brown glowed like brick in the evening sun.
	float wood = (1.0 - step(0.25, COLOR.a)) * (1.0 - step(0.01, UV.y));
	ALBEDO = mix(ALBEDO, grey * vec3(1.75, 1.55, 1.35), wood);
	ROUGHNESS = mix(UV.x, 0.75, zinc);
	METALLIC = zinc * 0.15;
	EMISSION = part * lens * night * lamp_energy * scene_hdr_sources;
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	EMISSION += ALBEDO * (1.0 - METALLIC) * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL,
		NORMAL_MAP, NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
}
