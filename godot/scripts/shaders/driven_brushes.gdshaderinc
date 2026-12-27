// SPDX-License-Identifier: GPL-3.0-or-later
// The disc brushes of a driven sweeper's close-up and the arms that carry them (docs/vehicles.md
// "Street sweeper"). Parts as tools/driven_closeup.py numbers them; the drawn frame, nose at -Z.
const int BRUSH_LEFT = 12;
const int BRUSH_RIGHT = 13;
const int ARM_LEFT = 14;
const int ARM_RIGHT = 15;
const int HOSES_LEFT = 16;
const int HOSES_RIGHT = 17;
// How far a bristle's tip may sink before it bends out along the ground, metres above the ground.
const float BRISTLE_GROUND_M = 0.004;
// Height lifted at which the bristles hang free of the ground.
const float BRISTLE_FREE_M = 0.07;

// Each disc's middle and the axis it turns about, pointing up.
uniform vec3 brush_centre_left = vec3(0.0);
uniform vec3 brush_centre_right = vec3(0.0);
uniform vec3 brush_axis_left = vec3(0.0, 1.0, 0.0);
uniform vec3 brush_axis_right = vec3(0.0, 1.0, 0.0);
// Where along Z the arms and the hoses leave the car: these ends stay when the brushes lift.
uniform vec2 brush_roots = vec2(0.0);
// Radians turned: the right brush turns left seen from above and the left one the other way, so both
// carry the dirt in front of the car to its middle.
uniform float brush_angle = 0.0;
uniform float brush_lift_m = 0.0;

mat3 brush_turn(vec3 axis, float angle) {
	float s = sin(angle);
	vec3 v = axis * (1.0 - cos(angle));
	return mat3(v.x * axis + vec3(cos(angle), s * axis.z, -s * axis.y),
		v.y * axis + vec3(-s * axis.z, cos(angle), s * axis.x),
		v.z * axis + vec3(s * axis.y, -s * axis.x, cos(angle)));
}

void sweep(int part, bool is_bristle, inout vec3 vertex, inout vec3 normal, inout vec3 tangent, inout vec3 binormal) {
	if (part < BRUSH_LEFT || part > HOSES_RIGHT) {
		return;
	}
	bool left = (part & 1) == 0;
	vec3 centre = left ? brush_centre_left : brush_centre_right;
	if (part > BRUSH_RIGHT) {
		// The arm's links swing up about their root and keep what they carry level.
		float root = part < HOSES_LEFT ? brush_roots.x : brush_roots.y;
		vertex.y += brush_lift_m * clamp((root - vertex.z) / max(root - centre.z, 0.01), 0.0, 1.0);
		return;
	}
	vec3 axis = left ? brush_axis_left : brush_axis_right;
	mat3 turn = brush_turn(axis, left ? -brush_angle : brush_angle);
	vec3 arm = turn * (vertex - centre);
	if (is_bristle) {
		// The model has them pressed. Free of the ground they hang straighter and a little longer.
		float along = dot(arm, axis);
		float down = clamp(-along / max(centre.y, 0.01), 0.0, 1.2) * smoothstep(0.0, BRISTLE_FREE_M, brush_lift_m);
		arm = (arm - along * axis) * (1.0 - 0.26 * down * down) + along * (1.0 + 0.06 * down) * axis;
	}
	vertex = centre + arm + vec3(0.0, brush_lift_m, 0.0);
	normal = turn * normal;
	tangent = turn * tangent;
	binormal = turn * binormal;
}

// Bends a bristle that would reach through the ground out along it, once the body has moved.
void press_bristles(int part, inout vec3 vertex) {
	float under = BRISTLE_GROUND_M - vertex.y;
	if (under > 0.0) {
		vec2 out_from = vertex.xz - (part == BRUSH_LEFT ? brush_centre_left : brush_centre_right).xz;
		vertex.xz += out_from / max(length(out_from), 0.01) * under * 0.9;
		vertex.y = BRISTLE_GROUND_M;
	}
}
