// SPDX-License-Identifier: GPL-3.0-or-later

// Plants the driven car lies on or has rolled over (grass_tracks.gd, docs/vehicles.md "Drive mode"):
// under it nothing stands higher than its floor, and behind it they lie the way it went and rise
// again. One distance test for a plant away from the car.
#ifndef DRIVEN_PRESS_INCLUDED
#define DRIVEN_PRESS_INCLUDED

// The car's middle and the way it points, on the ground; and its half width, half length (zero:
// nobody drives), the tracks' clock, and the height the plants of the water go down to under a hull.
global uniform vec4 driven_place;
global uniform vec4 driven_reach;
// Squares of TRACK_CELL_M that repeat every texture width: x when a wheel last rolled there, y how
// flat it left it (its fraction) and which way (a 64th of a turn a whole).
global uniform sampler2D driven_tracks : filter_nearest, repeat_enable;

// Must match grass_tracks.gd.
const float TRACK_CELL_M = 0.25;
const float TRACK_SEEN_M = 30.0;
const float TRACK_LIES_S = 25.0;
const float TRACK_RISES_S = 20.0;
const float UNDER_CAR_M = 0.11;

vec3 driven_pressed(vec3 point, float ground_y) {
	vec2 from = point.xz - driven_place.xy;
	float tall = point.y - ground_y;
	if (driven_reach.y <= 0.0 || tall <= 0.0 || dot(from, from) > TRACK_SEEN_M * TRACK_SEEN_M) {
		return point;
	}
	ivec2 size = textureSize(driven_tracks, 0);
	ivec2 cell = ivec2(floor(point.xz / TRACK_CELL_M));
	vec2 track = texelFetch(driven_tracks, ((cell % size) + size) % size, 0).xy;
	float lies = fract(track.y) * (1.0 - smoothstep(TRACK_LIES_S, TRACK_LIES_S + TRACK_RISES_S,
		driven_reach.z - track.x));
	float turn = floor(track.y) * TAU / 64.0;
	point.xz += vec2(cos(turn), sin(turn)) * min(tall, 1.0) * 0.45 * lies;
	point.y = ground_y + tall * (1.0 - 0.9 * lies);
	// Beside the car plants lean away from it, and bend down a hand's width before its side.
	vec2 along = driven_place.zw;
	vec2 across = vec2(-along.y, along.x);
	float side = dot(from, across);
	vec2 past = abs(vec2(side, dot(from, along))) - driven_reach.xy;
	float under = 1.0 - smoothstep(0.0, 0.3, max(past.x, past.y));
	float beside = (1.0 - smoothstep(0.1, 0.8, max(past.x, past.y))) * (1.0 - under);
	point.xz += across * sign(side) * min(tall, 1.0) * 0.45 * beside;
	point.y -= 0.2 * tall * beside;
	point.y = mix(point.y, min(point.y, ground_y + UNDER_CAR_M * min(tall, 1.0)), under);
	return point;
}

// The plants of the lake's beds, which the water scooter runs through as well as a car. Their stems
// are tall and their clumps wide, so each point takes the track at its own place, read smoothly.
// Must match water_wake.gd: the slope of the hull's waves, and the square of the world it holds.
global uniform sampler2D water_wake_map : filter_linear, repeat_enable;
global uniform vec4 water_wake_bounds;

// How far down a stem lies when it is run over, radians, and how far one beside the hull gives way.
const float REED_LIES = 1.4;
const float REED_ASIDE = 0.85;
const float REED_ASIDE_M = 1.1;
// A share of a bed stays bent, more in some stems than in others, until these seconds.
const vec2 REED_BENT = vec2(0.1, 0.35);
const vec2 REED_BENT_S = vec2(12.0, 32.0);
// A pad stays under this long, and is back up at the second.
const vec2 PAD_UNDER_S = vec2(0.5, 2.6);
const float PAD_SINKS_M = 0.28;

float driven_grain(vec2 place) {
	return fract(sin(dot(floor(place * 4.0), vec2(12.9898, 78.233))) * 43758.5453);
}

// What is left of the push at a cell, `age` seconds after the hull: a stem swings back past upright
// and settles, a pad comes up slowly.
float driven_left(float age, float grain, bool floats) {
	if (floats) {
		return 1.0 - smoothstep(PAD_UNDER_S.x, PAD_UNDER_S.y + grain, age);
	}
	float bent = mix(REED_BENT.x, REED_BENT.y, grain);
	return (1.0 - bent) * exp(-age * 0.9) * cos(age * 2.3)
		+ bent * (1.0 - smoothstep(REED_BENT_S.x, REED_BENT_S.y, age));
}

vec2 driven_cell_push(ivec2 cell, ivec2 size, float grain, bool floats) {
	vec2 track = texelFetch(driven_tracks, ((cell % size) + size) % size, 0).xy;
	float turn = floor(track.y) * TAU / 64.0;
	return vec2(cos(turn), sin(turn)) * fract(track.y) * driven_left(max(driven_reach.z - track.x, 0.0), grain, floats);
}

// The way and how hard a plant of the water at `place` is pushed, 0 to 1 (a stem swinging back the other
// way round); `under` is how far the hull itself is over it. Four reads within TRACK_SEEN_M of the hull.
vec2 driven_push(vec2 place, float grain, bool floats, out float under) {
	under = 0.0;
	vec2 from = place - driven_place.xy;
	if (driven_reach.y <= 0.0 || dot(from, from) > TRACK_SEEN_M * TRACK_SEEN_M) {
		return vec2(0.0);
	}
	ivec2 size = textureSize(driven_tracks, 0);
	vec2 at = place / TRACK_CELL_M - 0.5;
	ivec2 cell = ivec2(floor(at));
	vec2 f = fract(at);
	vec2 push = mix(
		mix(driven_cell_push(cell, size, grain, floats), driven_cell_push(cell + ivec2(1, 0), size, grain, floats), f.x),
		mix(driven_cell_push(cell + ivec2(0, 1), size, grain, floats), driven_cell_push(cell + ivec2(1, 1), size, grain, floats), f.x),
		f.y);
	vec2 along = driven_place.zw;
	vec2 across = vec2(-along.y, along.x);
	vec2 local = vec2(dot(from, across), dot(from, along));
	vec2 past = abs(local) - driven_reach.xy;
	float gap = max(past.x, past.y);
	under = 1.0 - smoothstep(-0.05, 0.3, gap);
	// Beside the hull they give way outward, before the bow ahead of it, and behind the stern they are
	// already rising.
	vec2 out_way = local / (driven_reach.xy * driven_reach.xy);
	vec2 aside = (across * out_way.x + along * out_way.y) / max(length(out_way), 0.001);
	float beside = (1.0 - smoothstep(0.0, REED_ASIDE_M, gap)) * (1.0 - under)
		* smoothstep(-1.15, -0.7, local.y / driven_reach.y);
	push = mix(push, aside * (REED_ASIDE / REED_LIES), beside);
	return mix(push, along, under);
}

vec2 driven_wake_slope(vec2 place) {
	if (water_wake_bounds.z <= 0.0) {
		return vec2(0.0);
	}
	vec2 uv = (place - water_wake_bounds.xy) / water_wake_bounds.z;
	vec2 inside = min(uv, 1.0 - uv);
	return textureLod(water_wake_map, place / water_wake_bounds.z, 0.0).rg * smoothstep(0.0, 0.05, min(inside.x, inside.y));
}

// How far a stem's `point`, `tall` m over its root in a plant `height_m` high, moves in the world. The
// caller's wind takes `still` of its own sway.
vec3 driven_reed(vec3 point, float tall, float height_m, out float still) {
	still = 1.0;
	if (driven_reach.y <= 0.0 && water_wake_bounds.z <= 0.0 || tall <= 0.0) {
		return vec3(0.0);
	}
	float under;
	vec2 push = driven_push(point.xz, driven_grain(point.xz), false, under) * REED_LIES;
	// The hull's waves rock the stems they pass.
	push += clamp(driven_wake_slope(point.xz) * 0.8, vec2(-0.25), vec2(0.25));
	float lean = length(push);
	if (lean < 0.0001) {
		return vec3(0.0);
	}
	still = 1.0 - min(lean / REED_LIES, 1.0);
	float bend = min(lean, 1.5) * min(tall / height_m, 1.0);
	vec2 way = push / lean * sin(bend) * tall;
	float down = (cos(bend) - 1.0) * tall;
	// Nothing stands up through the hull.
	float most = max(driven_reach.w, point.y - tall + 0.1) - point.y;
	return vec3(way.x, mix(down, min(down, most), under), way.y);
}

// How far a `point` of the pads floating about `middle` moves in the world: under the hull and back up
// behind it, aside from its bow, and rocking on its waves. The water is drawn flat, so a pad afloat rocks
// only upward.
vec3 driven_pad(vec3 point, vec2 middle) {
	float under;
	vec2 push = driven_push(point.xz, driven_grain(middle), true, under);
	float force = min(length(push), 1.0);
	vec2 slope = driven_wake_slope(middle);
	float rocks = clamp(dot(slope, point.xz - middle) + length(slope) * 0.6, 0.0, 0.12);
	float deep = max(point.y - driven_reach.w, 0.0) * under;
	return vec3(push.x * 0.3, max(rocks * (1.0 - force) - PAD_SINKS_M * smoothstep(0.25, 1.0, force), -0.5) - deep, push.y * 0.3);
}
#endif
