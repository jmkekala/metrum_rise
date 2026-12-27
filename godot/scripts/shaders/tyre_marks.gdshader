// SPDX-License-Identifier: GPL-3.0-or-later
// Rubber left by the driven car's sliding tyres (scripts/tools/tyre_marks.gd): flat quads on the
// surface, each fading with its own age.
// INSTANCE_CUSTOM: x when it was laid (s, on `now`'s clock), y how dark it starts, zw its ends' slant. COLOR: w how dark it ends.
shader_type spatial;
render_mode skip_vertex_transform, depth_draw_never, cull_disabled, shadows_disabled;

uniform float now = 0.0;
uniform float hold_s = 60.0;
uniform float fade_s = 30.0;

varying float strength;

void vertex() {
	strength = mix(INSTANCE_CUSTOM.y, COLOR.w, step(0.0, VERTEX.z)) * (1.0 - smoothstep(hold_s, hold_s + fade_s, now - INSTANCE_CUSTOM.x));
	VERTEX.z += VERTEX.x * (VERTEX.z < 0.0 ? INSTANCE_CUSTOM.z : INSTANCE_CUSTOM.w);
	// Pulled towards the eye, which moves nothing on screen: the road never covers it in the distance.
	VERTEX = (MODELVIEW_MATRIX * vec4(VERTEX, 1.0)).xyz * 0.996;
	NORMAL = normalize((VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
}

void fragment() {
	// Darker at the tread's edges, where a sliding tyre presses, and soft outside them.
	float across = abs(UV.x * 2.0 - 1.0);
	float edge = 1.0 - smoothstep(0.75, 1.0, across);
	ALBEDO = vec3(0.012);
	ROUGHNESS = 0.75;
	SPECULAR = 0.3;
	ALPHA = strength * edge * mix(0.65, 1.0, smoothstep(0.2, 0.7, across));
}
