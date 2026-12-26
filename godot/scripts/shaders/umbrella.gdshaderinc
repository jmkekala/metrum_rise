// SPDX-License-Identifier: GPL-3.0-or-later

// Who on foot carries an umbrella in the rain, and how far it is open (docs/traffic.md "Walker
// drawing"). The walker's shader raises the arm by it and the umbrella's opens by it.
#ifndef UMBRELLA_INCLUDED
#define UMBRELLA_INCLUDED

#include "res://scripts/shaders/weather_rain.gdshaderinc"

// Share of the walkers with one. The others walk on in the rain.
const float UMBRELLA_SHARE = 0.72;
// The digits of a walker's look past those that pick clothes, hair and skin (pedestrian_walk.gdshader).
const float UMBRELLA_DIGITS = 1512.0;

// 0 is none, 1 open. Each opens at its own rain, from a drizzle on, and closes when that is over.
float umbrella_open(float walker_look) {
	if (weather_rain.x <= 0.0 || fract(walker_look * UMBRELLA_DIGITS) > UMBRELLA_SHARE) {
		return 0.0;
	}
	float from = 0.02 + 0.14 * fract(walker_look * UMBRELLA_DIGITS * 5.0);
	return smoothstep(from, from + 0.03, weather_rain.x);
}
#endif
