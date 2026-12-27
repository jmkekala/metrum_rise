// SPDX-License-Identifier: GPL-3.0-or-later
// Falling rain round the camera (scripts/renderers/rain_fall.gd): each drop hangs at its own place in
// the world, falls through it and comes back in at the other side of a box about the eye, so moving
// through rain shows it standing still in the air. A drop is drawn as the line it falls in one
// exposure in the world, however the eye moves: the rain must not swing with the camera.
// VERTEX.xy: the streak's corner (side -1 to 1, tail 0 to head 1). UV, UV2.x: the drop's place in the
// box. UV2.y: the rain from which it falls.
shader_type spatial;
render_mode blend_mix, depth_draw_never, cull_disabled, shadows_disabled, skip_vertex_transform, specular_disabled, ambient_light_disabled, fog_disabled, vertex_lighting;

#include "res://scripts/shaders/weather_rain.gdshaderinc"

uniform vec3 box = vec3(10.0);
// How far this layer's drops have fallen, wrapped at the box, and how fast they fall.
uniform vec3 fallen;
uniform vec3 velocity = vec3(0.0, -8.0, 0.0);
// The light of the sky a drop bends towards the eye, linear.
uniform vec3 sky_light;
uniform float width_m = 0.0022;
uniform float most = 0.4;
// 0 high over the city and under ground.
uniform float shown = 1.0;

const float EXPOSURE_S = 0.028;
// No drop is drawn nearer than the first, which would hang on the glass, and all are from the second.
const vec2 NEAR_M = vec2(1.8, 4.5);

varying flat float strength;
varying vec2 corner;

void vertex() {
	vec3 eye = CAMERA_POSITION_WORLD;
	vec3 at = eye + mod(vec3(UV, UV2.x) * box + fallen - eye, box) - 0.5 * box;
	vec3 half_line = velocity * (0.5 * EXPOSURE_S);
	vec3 head = (VIEW_MATRIX * vec4(at + half_line, 1.0)).xyz;
	vec3 tail = (VIEW_MATRIX * vec4(at - half_line, 1.0)).xyz;
	vec3 middle = 0.5 * (head + tail);
	float away = length(middle);
	vec3 out_share = abs(at - eye) / box;
	// The drops at the box's sides fade in and out.
	float inside = 1.0 - smoothstep(0.36, 0.5, max(out_share.x, max(out_share.y, out_share.z)));
	// Never thinner than a pixel: fainter instead.
	float pixel_m = 2.0 * away / (abs(PROJECTION_MATRIX[1][1]) * VIEWPORT_SIZE.y);
	float wide = max(width_m, pixel_m);
	strength = most * shown * inside * smoothstep(NEAR_M.x, NEAR_M.y, away) * min(width_m / pixel_m, 1.0)
		* smoothstep(UV2.y, UV2.y + 0.08, weather_rain.x);
	corner = VERTEX.xy;
	vec3 side = cross(head - tail, middle);
	if (strength < 0.004 || max(head.z, tail.z) > -0.3 || dot(side, side) < 1.0e-10) {
		VERTEX = vec3(0.0, 0.0, 10.0);
		strength = 0.0;
	} else {
		VERTEX = mix(tail, head, corner.y) + normalize(side) * (corner.x * 0.5 * wide);
	}
	// Lit from above by lamps and from behind the eye by headlights.
	NORMAL = normalize((VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz - middle / max(away, 0.1));
}

void fragment() {
	// A little of the sky and of the lamps near it: a drop is hardly lighter than what is behind it.
	ALBEDO = vec3(0.35);
	EMISSION = sky_light * 0.8;
	ROUGHNESS = 1.0;
	ALPHA = strength * (1.0 - 0.7 * corner.x * corner.x) * smoothstep(0.0, 0.25, corner.y) * (1.0 - smoothstep(0.85, 1.0, corner.y));
}
