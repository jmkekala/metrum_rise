shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled;

// Halo of a car lamp at night, one camera-facing quad per lamp (vehicle_lamps.gd). All four
// vertices sit at the lamp centre with the corner in UV; NORMAL is the way the lamp faces, so a
// headlight shows from ahead and a tail light from behind. CUSTOM0 holds the lamp's colour (rgb)
// and radius (a), not COLOR: the Compatibility renderer multiplies COLOR by an instance colour the
// cars' MultiMesh never writes (`RENDER-70`). Near, a halo of that radius in metres; far, at
// least `min_pixel_radius` pixels, so traffic stays visible out to the cars' draw distance, over
// whose fade band the halo fades with its car. By day the quad collapses in the vertex shader and
// draws nothing.

global uniform vec2 scene_window_clock;

uniform float min_pixel_radius = 1.6;
uniform float glow_energy = 3.0;
uniform vec2 lamps_on_elevation_deg = vec2(4.0, -2.0);
// The cars' draw distance fade band from the camera, metres (`RENDER-28`): the halo fades out with
// its car. Unset, the halo draws at every distance.
uniform vec2 draw_fade_m = vec2(1.0e9, 2.0e9);
// The driven car's softer halo (drive_mode.gd): how much wider than the lamp's own radius, a bright
// middle in a wide faint skirt that reaches zero inside the quad. 1 is the traffic's plain halo.
uniform float halo_scale = 1.0;
// Gain on the tail lamps alone, for the driven car's brakes.
uniform float tail_gain = 1.0;

#include "res://scripts/shaders/agent_draw_fade.gdshaderinc"

varying float intensity;
varying vec3 lamp_colour;

void vertex() {
	float night = smoothstep(lamps_on_elevation_deg.x, lamps_on_elevation_deg.y, scene_window_clock.y);
	vec3 center = (MODELVIEW_MATRIX * vec4(VERTEX, 1.0)).xyz;
	vec3 to_camera = normalize(-center);
	float facing = dot(normalize(mat3(MODELVIEW_MATRIX) * NORMAL), to_camera);
	float distance_m = max(-center.z, 0.01);
	// World size of one pixel at this depth.
	float pixel_m = distance_m * 2.0 / (PROJECTION_MATRIX[1][1] * VIEWPORT_SIZE.y);
	vec4 lamp = CUSTOM0;
	lamp_colour = lamp.rgb;
	float radius = max(lamp.a, min_pixel_radius * pixel_m) * halo_scale;
	// Near, a faint halo round a lens that already glows; far, the point carries the lamp alone.
	intensity = night * agent_draw_fade(MODEL_MATRIX, MAIN_CAM_INV_VIEW_MATRIX, draw_fade_m)
		* smoothstep(-0.15, 0.5, facing)
		* mix(0.4, 1.0, smoothstep(lamp.a, lamp.a * 6.0, radius / halo_scale));
	// Drawn just in front of the lens so the car body does not cut the halo.
	center += to_camera * max(0.2, halo_scale > 1.0 ? radius : 0.0);
	if (NORMAL.z > 0.0) {
		intensity *= tail_gain;
	}
	POSITION = intensity > 0.0
		? PROJECTION_MATRIX * vec4(center + vec3(UV * radius, 0.0), 1.0)
		: vec4(2.0, 2.0, 2.0, 1.0);
}

void fragment() {
	float r2 = dot(UV, UV);
	float halo = exp(-r2 * 4.0);
	if (halo_scale > 1.0) {
		float window = max(1.0 - r2, 0.0);
		halo = window * window * (0.7 * exp(-r2 * 30.0) + 0.2 * exp(-r2 * 4.0));
	}
	ALBEDO = lamp_colour * halo * intensity * glow_energy;
}
