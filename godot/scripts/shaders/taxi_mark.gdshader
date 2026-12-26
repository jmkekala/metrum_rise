shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, shadows_disabled;

// The taxi's way on the road (docs/vehicles.md "Jobs"): arrows flowing along it. UV.x runs across,
// -1 to 1; UV.y is metres along the way.

uniform vec3 colour : source_color = vec3(1.0);
// Metres along the way to the car, and to the end.
uniform float car_m = 0.0;
uniform float end_m = 1.0;

const float ARROW_M = 5.0;
const float SEEN_M = 170.0;

// Coverage of the band |d| < half_width, as smooth as the screen needs.
float band(float d, float half_width) {
	float soft = fwidth(d) + 0.001;
	return 1.0 - smoothstep(half_width - soft, half_width + soft, abs(d));
}

void fragment() {
	float side = abs(UV.x);
	float ahead = UV.y - car_m;
	// An arrow's place: it points on, its arms trailing.
	float at = (UV.y + side * 1.1 - TIME * 6.0) / ARROW_M;
	float arrow = band((fract(at) - 0.5) * ARROW_M, 0.42) * band(side, 0.92);
	// Far away the arrows are smaller than pixels: they settle into their mean.
	float mean = smoothstep(0.25, 0.7, fwidth(UV.y) / ARROW_M * 2.0);
	float alpha = mix(arrow, 0.3 * band(side, 0.92), mean) * 0.9 + 0.1 * band(side, 0.92);
	alpha *= smoothstep(3.0, 9.0, ahead) * (1.0 - smoothstep(SEEN_M * 0.5, SEEN_M, ahead));
	alpha *= smoothstep(2.5, 5.0, end_m - UV.y);
	ALBEDO = colour;
	ALPHA = clamp(alpha, 0.0, 1.0);
}
