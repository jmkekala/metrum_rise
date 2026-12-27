// SPDX-License-Identifier: GPL-3.0-or-later
// The driven car's body on its springs (drive_mode.gd): metres up, radians nose up, radians of lean.
global uniform vec3 driven_body;

// The one car the player drives, whose body moves over its wheels (a bit of INSTANCE_CUSTOM.z).
const int DRIVEN = 512;
// The height the body tilts about, metres.
const float BODY_AXIS_M = 0.35;

mat3 driven_body_turn() {
	float nose = driven_body.y;
	float lean = -driven_body.z;
	mat3 tip = mat3(vec3(1.0, 0.0, 0.0), vec3(0.0, cos(nose), sin(nose)), vec3(0.0, -sin(nose), cos(nose)));
	mat3 roll = mat3(vec3(cos(lean), sin(lean), 0.0), vec3(-sin(lean), cos(lean), 0.0), vec3(0.0, 0.0, 1.0));
	return tip * roll;
}

vec3 driven_body_place(vec3 vertex, mat3 turn) {
	vec3 axis = vec3(0.0, BODY_AXIS_M, 0.0);
	return axis + vec3(0.0, driven_body.x, 0.0) + turn * (vertex - axis);
}
