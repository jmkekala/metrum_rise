// SPDX-License-Identifier: GPL-3.0-or-later

// Plants the driven car lies on or has rolled over (grass_tracks.gd, docs/vehicles.md "Drive mode"):
// under it nothing stands higher than its floor, and behind it they lie the way it went and rise
// again. One distance test for a plant away from the car.
#ifndef DRIVEN_PRESS_INCLUDED
#define DRIVEN_PRESS_INCLUDED

// The car's middle and the way it points, on the ground; and its half width, half length (zero:
// nobody drives) and the tracks' clock.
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
#endif
