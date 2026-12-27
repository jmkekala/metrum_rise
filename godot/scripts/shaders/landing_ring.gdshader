// SPDX-License-Identifier: GPL-3.0-or-later

shader_type spatial;
render_mode unshaded, cull_front, depth_draw_never, depth_test_disabled, shadows_disabled;

// Where the helicopter is wanted (docs/vehicles.md "Medical flights"): a circle of light on the ground,
// as taxi_bay.gdshader lights the kerb. A box round it whose back faces cover every pixel it could
// light; each pixel finds its surface in the depth buffer.

uniform sampler2D depth_texture : hint_depth_texture, filter_nearest;
uniform sampler2D screen_texture : hint_screen_texture, filter_nearest;
uniform vec3 colour : source_color = vec3(1.0);
uniform float radius_m = 2.5;
// How far above and below its middle a surface is lit.
uniform float reach_up_m = 1.2;
// How far inwards its light reaches; 0 for a share of the circle.
uniform float spill_m = 0.0;
// A chequered finish line round it.
uniform bool finish = false;

const float GAIN = 2.6;
const float NIGHT = 0.06;
const float CHECK_M = 0.8;

varying flat mat4 to_ring;

void vertex() {
	to_ring = inverse(MODELVIEW_MATRIX);
}

void fragment() {
	vec4 view = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, texture(depth_texture, SCREEN_UV).r, 1.0);
	vec3 at = (to_ring * vec4(view.xyz / view.w, 1.0)).xyz;
	float inside = radius_m - length(at.xz);
	// From far up the line keeps the width of a pixel or two.
	float pixel = length(view.xyz / view.w) * 2.0 / (abs(PROJECTION_MATRIX[1][1]) * VIEWPORT_SIZE.y);
	float line = exp(-pow(inside / max(0.16, pixel * 1.4), 2.0));
	float deep_m = spill_m > 0.0 ? spill_m : radius_m * 0.35;
	float spill = exp(-max(inside, 0.0) / deep_m) * smoothstep(-0.5, 0.0, inside);
	// Slow swells run inwards.
	float swell = pow(0.5 + 0.5 * cos(TAU * (inside * 0.525 / deep_m - TIME * 0.55)), 3.0);
	float glow = line * (0.65 + 0.35 * swell) + spill * (0.45 + 0.40 * swell);
	float level = 1.0 - smoothstep(reach_up_m * 0.6, reach_up_m, abs(at.y));
	glow *= level;
	vec3 under = texture(screen_texture, SCREEN_UV).rgb;
	float bright = dot(under, vec3(0.2126, 0.7152, 0.0722));
	ALBEDO = mix(under, colour * max(bright * GAIN, NIGHT), clamp(glow, 0.0, 0.95));
	if (finish) {
		// Two rows of checks inside the line; past a check's size they go grey.
		float round_it = floor(TAU * radius_m / (2.0 * CHECK_M)) * 2.0;
		vec2 square = vec2(atan(at.z, at.x) / TAU * round_it, inside / CHECK_M);
		vec2 soft = vec2(pixel * 2.0 / CHECK_M);
		vec2 wave = clamp((abs(fract(square * 0.5) - 0.5) - 0.25) * 2.0 / max(soft, vec2(0.001)), -0.5, 0.5) * 2.0;
		float check = 0.5 + 0.5 * wave.x * wave.y;
		float row = clamp((CHECK_M - abs(inside - CHECK_M)) / max(pixel * 2.0, 0.001) + 0.5, 0.0, 1.0);
		vec3 white = vec3(max(bright * 4.5, 0.22));
		ALBEDO = mix(ALBEDO, mix(under * 0.12, white, check), row * level * 0.92);
	}
}
