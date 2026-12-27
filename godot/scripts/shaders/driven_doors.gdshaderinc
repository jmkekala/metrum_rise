// SPDX-License-Identifier: GPL-3.0-or-later
// What moves in a driven close-up beside its wheels: the rear doors and the stretcher in its bay
// (docs/vehicles.md "The medics"), a car's back doors or a lorry's right one for the passenger, the driver's door, a lorry's
// shutter, a tailgate, a garbage truck's with its lifter, and the driver, who can leave the seat.
// Parts as tools/driven_closeup.py numbers them.
const int DOOR_LEFT = 9;
const int DOOR_RIGHT = 10;
const int STRETCHER_INSIDE = 11;
const int BACK_DOOR_LEFT = 18;
const int BACK_DOOR_RIGHT = 19;
const int DRIVER = 20;
const int SHUTTER = 21;
const int TAILGATE = 22;
const int LIFTER = 23;
const int PACKER = 24;
const int DRIVER_DOOR = 25;
// Radians a door swings when it is wide open.
const float DOOR_SWING = 1.75;
const float BACK_DOOR_SWING = 1.1;

// The hinges' x and z, the left one first.
uniform vec4 rear_hinges = vec4(0.0);
uniform float rear_open = 0.0;
// The medics have the stretcher.
uniform bool bay_is_empty = false;

// The back doors' hinges, x and z, and how far each is open, the left one first.
uniform vec4 back_hinges = vec4(0.0);
uniform vec2 back_open = vec2(0.0);

// The driver's door: its hinge, x and z, and how far it is open.
uniform vec2 driver_hinge = vec2(0.0);
uniform float driver_open = 0.0;
uniform bool seat_is_empty = false;

// The shutter's lower and upper edge, and how far it is rolled up.
uniform vec2 shutter_edges = vec2(0.0);
uniform float shutter_open = 0.0;

// The axles across the car, y and z: the tailgate's hinge, a garbage truck's unless told, and the
// lifter's, which goes with its tailgate. How far each is turned up, radians.
uniform vec2 tailgate_axle = vec2(3.46, 2.36);
const vec2 LIFTER_AXLE = vec2(1.38, 3.80);
uniform float tailgate_turn = 0.0;
uniform float lifter_turn = 0.0;

// What hangs behind the axle goes out and up.
void swing_up(vec2 axle, float angle, inout vec3 vertex, inout vec3 normal) {
	mat2 swing = mat2(vec2(cos(angle), -sin(angle)), vec2(sin(angle), cos(angle)));
	vertex.yz = axle + swing * (vertex.yz - axle);
	normal.yz = swing * normal.yz;
}

void swing_door(vec2 hinge, float angle, inout vec3 vertex, inout vec3 normal) {
	mat2 swing = mat2(vec2(cos(angle), sin(angle)), vec2(-sin(angle), cos(angle)));
	vertex.xz = hinge + swing * (vertex.xz - hinge);
	normal.xz = swing * normal.xz;
}

void open_rear(int part, inout vec3 vertex, inout vec3 normal) {
	if ((part == STRETCHER_INSIDE && bay_is_empty) || (part == DRIVER && seat_is_empty)) {
		vertex = vec3(0.0);
	} else if (part == SHUTTER) {
		// What has gone up is on its roll, behind the lintel.
		vertex.y = min(vertex.y + shutter_open * (shutter_edges.y - shutter_edges.x), max(shutter_edges.y, vertex.y));
	} else if (part == DOOR_LEFT || part == DOOR_RIGHT) {
		bool left = part == DOOR_LEFT;
		vec2 hinge = left ? rear_hinges.xy : rear_hinges.zw;
		swing_door(hinge, rear_open * (left ? DOOR_SWING : -DOOR_SWING), vertex, normal);
	} else if (part >= TAILGATE && part <= PACKER) {
		if (part == LIFTER) {
			swing_up(LIFTER_AXLE, lifter_turn, vertex, normal);
		}
		swing_up(tailgate_axle, tailgate_turn, vertex, normal);
	} else if (part == BACK_DOOR_LEFT) {
		swing_door(back_hinges.xy, back_open.x * BACK_DOOR_SWING, vertex, normal);
	} else if (part == BACK_DOOR_RIGHT) {
		swing_door(back_hinges.zw, -back_open.y * BACK_DOOR_SWING, vertex, normal);
	} else if (part == DRIVER_DOOR) {
		swing_door(driver_hinge, driver_open * BACK_DOOR_SWING, vertex, normal);
	}
}
