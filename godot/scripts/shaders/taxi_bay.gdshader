// SPDX-License-Identifier: GPL-3.0-or-later

shader_type spatial;
render_mode unshaded, cull_front, depth_draw_never, depth_test_disabled, shadows_disabled;

// Where the taxi is to stop (docs/vehicles.md "Jobs"): the kerb and the lane beside it light up. A box
// round it whose back faces cover every pixel it could light; each pixel finds its surface in the
// depth buffer, so the light lies on road, markings and kerb as they are, never above or below them.

uniform sampler2D depth_texture : hint_depth_texture, filter_nearest;
uniform sampler2D screen_texture : hint_screen_texture, filter_nearest;
uniform vec3 colour : source_color = vec3(1.0);
// Half the stretch's width and length, metres. In the box's space x points to the kerb and -z ahead.
uniform vec2 half_m = vec2(1.6, 4.5);
// A chequered finish line across the lane, white and black.
uniform bool finish = false;

// The light over the surface's own, and the least it gives in the dark.
const float GAIN = 2.6;
const float NIGHT = 0.06;
const float REACH_UP_M = 0.35;
// The finish line's checks, across the lane and along it: long, as a driver sees them flattened.
const vec2 CHECK_M = vec2(0.5, 1.1);
const float ROWS = 3.0;
const float FINISH_GAIN = 1.5;

varying flat mat4 to_bay;

void vertex() {
	to_bay = inverse(MODELVIEW_MATRIX);
}

void fragment() {
	vec4 view = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, texture(depth_texture, SCREEN_UV).r, 1.0);
	vec3 at = (to_bay * vec4(view.xyz / view.w, 1.0)).xyz;
	// A line of light along the kerb that spills over the lane and dies away towards both ends.
	float from_kerb = half_m.x - at.x;
	float ahead = (half_m.y - at.z) / (2.0 * half_m.y);
	float ends = smoothstep(0.0, 0.3, ahead) * (1.0 - smoothstep(0.7, 1.0, ahead));
	float line = exp(-pow(from_kerb / 0.13, 2.0));
	float spill = exp(-max(from_kerb, 0.0) / (half_m.x * 1.1)) * (1.0 - smoothstep(half_m.x * 1.4, half_m.x * 2.0, from_kerb))
		* smoothstep(-0.7, 0.0, from_kerb);
	// Slow swells run along it the way one drives.
	float swell = pow(0.5 + 0.5 * cos(TAU * (ahead * 1.5 - TIME * 0.55)), 3.0);
	float glow = ends * (line * (0.65 + 0.35 * swell) + spill * (0.55 + 0.40 * swell));
	glow *= 1.0 - smoothstep(REACH_UP_M * 0.6, REACH_UP_M, abs(at.y));
	vec3 under = texture(screen_texture, SCREEN_UV).rgb;
	float bright = dot(under, vec3(0.2126, 0.7152, 0.0722));
	float gain = finish ? FINISH_GAIN : 1.0;
	ALBEDO = mix(under, colour * max(bright * GAIN, NIGHT) * gain, clamp(glow * gain, 0.0, 0.95));
	if (finish) {
		// A pixel's size on the ground, wider along the view; past a square's size the checks go grey.
		float pixel = length(view.xyz / view.w) * 2.0 / (abs(PROJECTION_MATRIX[1][1]) * VIEWPORT_SIZE.y);
		vec2 soft = vec2(pixel, pixel * 4.0) / CHECK_M;
		vec2 square = vec2(at.x + half_m.x, at.z) / CHECK_M;
		vec2 wave = clamp((abs(fract(square * 0.5) - 0.5) - 0.25) * 2.0 / max(soft, vec2(0.001)), -0.5, 0.5) * 2.0;
		float check = 0.5 + 0.5 * wave.x * wave.y;
		vec2 inside = clamp((vec2(half_m.x, ROWS * 0.5 * CHECK_M.y) - abs(at.xz)) / (soft * CHECK_M) + 0.5, 0.0, 1.0);
		float line_on = inside.x * inside.y * (1.0 - smoothstep(REACH_UP_M * 0.6, REACH_UP_M, abs(at.y)));
		vec3 white = vec3(max(bright * 4.5, 0.22));
		ALBEDO = mix(ALBEDO, mix(under * 0.12, white, check), line_on * 0.92);
	}
}
