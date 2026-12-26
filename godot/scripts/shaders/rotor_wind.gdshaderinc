// SPDX-License-Identifier: GPL-3.0-or-later

// The wind under a flying helicopter (helicopter_body.gd, docs/vehicles.md "Flying"): the air the
// rotor throws down meets the ground and runs outward along it, strongest about a rotor's radius
// from its middle and gone a few rotor widths out and up. Plants, water and dry sand all read the
// one input here. Without a helicopter it is one test of a uniform.
#ifndef ROTOR_WIND_INCLUDED
#define ROTOR_WIND_INCLUDED

// The rotor's hub in the world, and how hard it blows, 0 to 1 (zero: none flies near the ground).
global uniform vec4 rotor_wind;
// Its own clock, seconds: it blows on over a paused city. Wraps at ROTOR_WIND_PERIOD of
// helicopter_body.gd, a whole number of turns of every frequency here in hundredths.
global uniform float rotor_wind_clock;

const float ROTOR_WIND_RADIUS_M = 5.2;
const float ROTOR_WIND_REACH_M = 27.0;
// Full until this far below the hub, which stands 3.2 m above the skids, and gone at the second.
const vec2 ROTOR_WIND_DEPTH_M = vec2(6.0, 36.0);

// The outward wind at a point: its way, and its strength as the length, 0 to 1. It runs out in
// uneven puffs. Callers test `rotor_wind.w > 0.0` round the whole of their use of it: one branch on
// a uniform. An early return in here instead measured slower with no helicopter about. O(1).
vec2 rotor_wind_at(vec3 point) {
	vec2 from = point.xz - rotor_wind.xz;
	float away = length(from);
	float below = rotor_wind.y - point.y;
	// Above the disc the air it draws in only stirs the crowns beside it.
	float near = (1.0 - smoothstep(ROTOR_WIND_DEPTH_M.x, ROTOR_WIND_DEPTH_M.y, below)) * smoothstep(-9.0, 1.5, below);
	float radii = away / ROTOR_WIND_RADIUS_M;
	// Calm under the hub, full to two rotor radii, then thinning as it spreads.
	float ring = smoothstep(0.0, 0.8, radii) * min(2.0 / max(radii, 0.01), 1.0)
		* (1.0 - smoothstep(0.55 * ROTOR_WIND_REACH_M, ROTOR_WIND_REACH_M, away));
	float puff = 0.62 + 0.38 * sin(away * 1.25 - rotor_wind_clock * 8.0
		+ 0.7 * sin(from.x * 0.53 - from.y * 0.37 + rotor_wind_clock * 1.9));
	return from / max(away, 0.01) * (rotor_wind.w * near * ring * puff);
}

// Quick shaking across the wind, -1 to 1, that neighbours take one after another.
float rotor_wind_flutter(vec3 point) {
	return sin(dot(point, vec3(2.1, 1.3, 1.7)) - rotor_wind_clock * 17.0)
		* (0.6 + 0.4 * sin(dot(point, vec3(-0.9, 0.4, 1.1)) + rotor_wind_clock * 11.0));
}

// A blade's or reed's lean, the way it tips times the angle, with the rotor's `wash` on it.
vec2 rotor_wind_lean(vec2 lean, vec2 wash, vec3 root) {
	vec2 pushed = lean * (1.0 - length(wash)) + wash * 1.15
		+ vec2(-wash.y, wash.x) * 0.22 * rotor_wind_flutter(root);
	return pushed * min(1.42 / max(length(pushed), 0.001), 1.0);
}

// How far the rotor pushes a point of a shrub, a hedge or a tree, by its sway weight: branch tips
// far, a clipped hedge a hand's width, wood near the trunk not at all.
vec3 rotor_wind_push(vec3 point, float weight) {
	vec2 wash = rotor_wind_at(point);
	weight = max(weight, 0.0);
	float give = 1.8 * weight / (weight + 0.45);
	vec2 aside = wash + vec2(-wash.y, wash.x) * 0.6 * rotor_wind_flutter(point);
	return vec3(aside.x, -0.3 * length(wash), aside.y) * give;
}

// How a pad floating at `point` moves in the wash, metres: out along the water, up over the ripples
// (water.gdshader rotor_ripples) and its edges lifting. Never under where it floats: the water's own
// surface is drawn flat.
vec3 rotor_wind_float(vec3 point) {
	vec2 wash = rotor_wind_at(point);
	float force = length(wash);
	float away = length(point.xz - rotor_wind.xz);
	float swell = 0.5 + 0.5 * sin(away * 2.5 - rotor_wind_clock * 9.0);
	float edge = max(sin(dot(point.xz, vec2(9.7, 7.3)) - rotor_wind_clock * 13.0), 0.0);
	vec2 aside = wash * 0.34 + vec2(-wash.y, wash.x) * 0.10 * rotor_wind_flutter(point);
	return vec3(aside.x, force * (0.05 * swell + 0.09 * edge * edge), aside.y);
}

#endif
