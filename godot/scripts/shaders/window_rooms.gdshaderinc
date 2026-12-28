// SPDX-License-Identifier: GPL-3.0-or-later

// What is seen in a building's windows (`RENDER-117`): behind each a room the view ray is traced
// into, with its own walls, furniture, curtains, lamp and hours, all picked by where the window is
// in the building and by the building's saved schedule. No room exists: each is a box worked out
// for the pixels of its glass. window_rooms.gd bakes the windows' rectangles into CUSTOM0; a mesh
// without them (the asset editor's preview) has windows of one size in a grid.

#ifndef WINDOW_ROOMS_INCLUDED
#define WINDOW_ROOMS_INCLUDED

#include "res://scripts/shaders/window_schedule.gdshaderinc"

// Homes whose window is wider than this, metres, have more rooms behind it. A business is one hall.
const float ROOM_MOST_M = 4.5;
const float STOREY_MOST_M = 4.0;
// The size of a pixel on the wall, metres, over which a room goes over into its mean colour.
const vec2 ROOM_DETAIL_M = vec2(0.05, 0.22);
// A lit room's mean light at the reference brightness.
const float ROOM_LIGHT = 1.0;
// How much of the daylight on the pane the room behind it gives back.
const float ROOM_DAYLIGHT = 0.8;

varying vec3 room_at;
varying vec3 room_eye;
varying vec3 room_facing;
varying flat vec4 room_window;
varying flat vec4 room_schedule;
varying flat vec2 room_clock;

vec4 room_hash(vec4 key) {
	vec4 p = fract(key * vec4(0.1031, 0.1030, 0.0973, 0.1099));
	p += dot(p, p.wzxy + 33.33);
	return fract((p.xxyz + p.yzzw) * p.zywx);
}

// What the asset says is behind its windows (`[windows] interior`, window_materials.gd's order).
uniform int window_interior = 0;
const int ROOM_HOME = 1;
const int ROOM_SHOP = 2;
const int ROOM_OFFICE = 3;
const int ROOM_HALL = 4;
const int ROOM_NONE = 5;

// One room, with x along the wall from its window's middle, y up and z inwards, in metres.
struct Room {
	int kind;
	// Its hashes, which pick everything in it.
	vec4 pick;
	vec4 look;
	vec4 more;
	vec3 wall;
	// Half its width, its floor, its ceiling and its far wall.
	float side;
	float ground;
	float top;
	float back;
};

// Where the ray `way` from `from` on the pane leaves the room's box, and in `face` through which
// side: 0 a side wall, 1 the floor or the ceiling, 2 the far wall.
vec3 room_trace(Room room, vec3 from, vec3 way, out int face) {
	vec3 far = vec3(way.x > 0.0 ? room.side : -room.side, way.y > 0.0 ? room.top : room.ground, room.back);
	vec3 reach = (far - from) / vec3(abs(way.x) < 1e-4 ? 1e-4 : way.x, abs(way.y) < 1e-4 ? 1e-4 : way.y, way.z);
	float away = min(min(abs(reach.x), abs(reach.y)), reach.z);
	face = away == abs(reach.y) ? 1 : away == reach.z ? 2 : 0;
	return from + way * away;
}

// The colour of what the ray meets, and in `hit` where: the box's `face`, or something that stands
// in the room. The one step that knows what a room contains; a room drawn from an asset's own
// picture would take its place.
vec3 room_colour(Room room, vec3 from, vec3 way, int face, inout vec3 hit) {
	bool home = room.kind == ROOM_HOME;
	vec3 surface = room.wall;
	if (face == 1) {
		surface = way.y > 0.0 ? vec3(0.72, 0.70, 0.66) : home ? vec3(0.27, 0.17, 0.10) : vec3(0.30, 0.29, 0.27);
	} else if (face == 0) {
		surface *= 0.85;
	} else {
		// A door or a picture on the far wall.
		vec2 thing = vec2(hit.x - (room.more.z - 0.5) * room.side * 1.3, hit.y - room.ground);
		if (room.more.w < 0.45 ? abs(thing.x) < 0.45 && thing.y < 2.05
				: abs(thing.x) < 0.5 && abs(thing.y - 1.6) < 0.32) {
			surface = room.more.w < 0.45 ? room.wall * 0.55 + 0.1
				: mix(vec3(0.16, 0.2, 0.22), vec3(0.4, 0.25, 0.14), room.look.x);
		}
	}
	if (room.kind == ROOM_HALL) {
		return surface;
	}
	// What stands halfway in: a sofa or a shelf, a shop's shelves and machines, desks with screens.
	vec3 piece = from + way * (room.back * 0.55 / way.z);
	if (piece.z >= hit.z) {
		return surface;
	}
	float height = piece.y - room.ground;
	if (home) {
		if (height < (room.look.y < 0.6 ? 0.85 : 1.7)
				&& abs(piece.x - (room.pick.y - 0.5) * room.side) < 0.55 + 0.5 * room.pick.w) {
			hit = piece;
			surface = mix(vec3(0.12, 0.13, 0.15), vec3(0.32, 0.20, 0.13), room.pick.z);
		}
	} else if (room.kind == ROOM_OFFICE) {
		float place = abs(fract(piece.x / 1.7 + room.look.w) - 0.5) * 1.7;
		if (height < 0.74 && place < 0.7) {
			hit = piece;
			surface = height > 0.69 ? vec3(0.50, 0.44, 0.36) : vec3(0.24, 0.24, 0.25);
		} else if (height > 0.84 && height < 1.2 && place < 0.29) {
			hit = piece;
			surface = vec3(0.07, 0.08, 0.09);
		}
	} else {
		// Each a height and a grey of its own, with boards across.
		float unit = floor(piece.x / 0.9);
		if (height < mix(0.8, 1.7, fract(sin(unit * 7.3 + room.look.w * 30.0) * 91.7)) && abs(piece.x) < room.side) {
			hit = piece;
			surface = mix(vec3(0.13, 0.14, 0.15), vec3(0.42, 0.40, 0.36), fract(sin(unit * 12.99 + room.look.w * 40.0) * 43.7))
				* mix(1.0, 0.55, step(0.82, fract(height / 0.45)));
		}
	}
	return surface;
}

// `rgb` the light the room sends out, and in `day` what it and its curtains look like by daylight.
// `tilt` leans the pane a little, as no two panes hang alike.
vec3 window_room(vec3 tint, float strength, out vec3 day, out vec2 tilt) {
	vec3 facing = normalize(room_facing);
	vec3 along = normalize(cross(vec3(0.0, 1.0, 0.0), facing));
	vec2 at = vec2(dot(room_at, along), room_at.y);
	vec2 pane = fwidth(at);
	// The building's use decides the hours, and the look too where the asset does not say.
	bool business = room_schedule.w > 2.5;
	Room room;
	room.kind = window_interior > 0 ? window_interior : business ? ROOM_SHOP : ROOM_HOME;
	bool home = room.kind == ROOM_HOME;
	vec4 window = room_window;
	if (window.z <= 0.0) {
		window.zw = vec2(2.4, 2.8);
		window.xy = (floor(at / window.zw) + 0.5) * window.zw;
	}
	vec2 rooms = max(round(window.zw / vec2(3.0, 2.8)), vec2(1.0));
	vec2 most = vec2(home || room.kind == ROOM_OFFICE ? ROOM_MOST_M : 1.0e3, room.kind == ROOM_HALL ? 1.0e3 : STOREY_MOST_M);
	rooms = mix(vec2(1.0), rooms, greaterThan(window.zw, most));
	vec2 low = window.xy - window.zw * 0.5;
	window.zw /= rooms;
	window.xy = low + (clamp(floor((at - low) / window.zw), vec2(0.0), rooms - 1.0) + 0.5) * window.zw;

	// Whole numbers that no tier's few centimetres of difference tip over.
	vec4 key = vec4(floor(window.xy * vec2(2.0, 1.0) + vec2(0.63, 0.0)), round(facing.xz * 2.0) * vec2(3.0, 9.0) + 40.0)
		+ vec4(room_schedule.xyz * vec3(37.0, 53.0, 71.0), 11.0);
	room.pick = room_hash(key);
	room.look = room_hash(key.wxyz + 17.0);
	room.more = room_hash(key.zwxy + 41.0);
	vec4 pick = room.pick;
	vec4 look = room.look;
	vec4 more = room.more;
	tilt = more.xy - 0.5;

	// Its hours: a home's rooms go on and off one by one, some stay dark; of a home awake all night
	// one in four stays lit. A business is lit as a whole but for a few back rooms; one that closes
	// goes dark room by room after its closing hour, and one room in twenty stays lit for the cleaners.
	vec4 hours = room_schedule;
	float used = 1.0;
	if (business) {
		used = step(pick.x, 0.93);
		if (room_schedule.w > 3.5) {
			hours.y += 2.5 * pick.y;
			hours.z += 0.9 * pick.w;
			hours.w = pick.x < 0.05 ? 3.0 : 4.0;
		}
	} else {
		hours.x -= 2.5 * pick.y;
		// One household's rooms go dark in four steps, which window_lighting.rs's `dark_hours` gives the sound.
		float family = fract(hours.w) > 0.1 ? 0.25 : 0.0;
		float early = 1.6 * pick.z * pick.z;
		hours.y = max(hours.y - (family > 0.0 ? min(floor(early / 0.4), 3.0) * 0.4 : early), 21.5);
		hours.z += 0.9 * pick.w;
		hours.w = (room_schedule.w > 1.5 && pick.x < 0.25 ? 2.0 : min(room_schedule.w, 1.0)) + family;
		used = step(pick.x, 0.88);
	}
	float on = used * window_activity(hours, room_clock.x, room_clock.y);
	float cool = home ? look.x * look.x : room.kind == ROOM_OFFICE ? 0.9 : room.kind == ROOM_NONE ? 0.4 : 0.35 + 0.4 * look.x;
	vec3 lamp = tint * mix(vec3(1.0, 0.86, 0.68), vec3(1.0, 1.16, 1.42), cool);
	lamp *= strength * on * ROOM_LIGHT * (home ? mix(0.8, 2.0, look.y) : room.kind == ROOM_NONE ? 1.0 : mix(0.9, 1.15, look.y));
	if (room.kind == ROOM_NONE) {
		// Frosted glass, a stairwell, a plant room: an even pane, dark by day.
		day = vec3(0.02);
		return vec3(0.42) * lamp;
	}

	// Wallpaper and paint: warm white, straw, grey blue, sage, dusty red.
	room.wall = !home ? vec3(0.60, 0.59, 0.56) : look.z < 0.4 ? vec3(0.62, 0.57, 0.49)
		: look.z < 0.6 ? vec3(0.60, 0.50, 0.32) : look.z < 0.75 ? vec3(0.36, 0.43, 0.50)
		: look.z < 0.9 ? vec3(0.40, 0.46, 0.35) : vec3(0.52, 0.38, 0.26);
	vec3 mean_light = room.wall * 0.7;
	vec3 mean_day = room.wall * 0.5;

	vec3 light = mean_light;
	day = mean_day;
	float detail = 1.0 - smoothstep(ROOM_DETAIL_M.x, ROOM_DETAIL_M.y, max(pane.x, pane.y));
	if (detail > 0.0) {
		vec3 way = normalize(room_at - room_eye);
		way = vec3(dot(way, along), way.y, max(-dot(way, facing), 0.02));
		vec3 from = vec3(at.x - window.x, at.y, 0.0);
		room.side = max(window.z * 0.5 + 0.5, 1.8);
		room.ground = min(window.y - window.w * 0.5, window.y - 1.35);
		room.top = max(window.y + window.w * 0.5 + 0.2, window.y + 1.2);
		room.back = home ? mix(2.8, 4.4, look.w) : 6.0;
		if (room.kind == ROOM_HALL) {
			room.side += 5.0;
			room.top += 3.0;
			room.back = 14.0;
		}
		int face;
		vec3 hit = room_trace(room, from, way, face);
		vec3 surface = room_colour(room, from, way, face, hit);
		vec3 bulb = vec3((pick.z - 0.5) * room.side * 0.8, room.top - 0.45, room.back * 0.45);
		vec3 off = hit - bulb;
		light = surface * (home ? 0.22 + 1.9 / (1.0 + 1.3 * dot(off, off)) : 0.75 + 0.5 / (1.0 + 0.3 * dot(off, off)));
		// The shade of the lamp itself.
		vec3 towards = bulb - from;
		float past = dot(towards, way);
		if (home && past < length(hit - from)) {
			light = mix(vec3(1.7), light, smoothstep(0.13, 0.17, length(towards - way * past)));
		}
		day = surface * exp(-0.3 * hit.z);

		// Curtains at the sides, or a blind some way down, thin enough to glow.
		vec2 in_window = (at - window.xy) / window.zw;
		float cloth = 0.0;
		if (home) {
			float drawn = pick.w < 0.12 ? 0.5 : pick.w < 0.7 ? 0.10 + 0.14 * look.w : 0.0;
			cloth = step(0.5 - abs(in_window.x), drawn);
			if (pick.w >= 0.7 && more.z < 0.6) {
				cloth = step(0.5 - 0.55 * more.z, in_window.y);
			}
		}
		if (cloth > 0.0) {
			vec3 weave = mix(vec3(0.62, 0.58, 0.50), more.x < 0.5 ? vec3(0.50, 0.34, 0.24) : vec3(0.34, 0.40, 0.42), step(0.6, more.y));
			float folds = 0.86 + 0.14 * sin(at.x * 38.0 + sin(at.x * 11.0) * 2.0);
			light = weave * folds * 0.55;
			day = weave * folds;
		}
		light = mix(mean_light, light, detail);
		day = mix(mean_day, day, detail);
	}
	day *= ROOM_DAYLIGHT;
	return light * lamp;
}

#endif
