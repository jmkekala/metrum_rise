// SPDX-License-Identifier: GPL-3.0-or-later

// When a home's chimney smokes (CIV-07): `home_smokes` of rust/game/src/nodes/sim/render/chimney_smoke.rs
// again, with that file's numbers. chimney_smoke_test.gd compares the two.
#ifndef CHIMNEY_SMOKE_HOURS_INCLUDED
#define CHIMNEY_SMOKE_HOURS_INCLUDED

uniform int home_days;    // a home smokes one day in this many
uniform vec4 home_hours;  // from and to in the morning, from and to in the evening

bool home_smokes(float seed, int day, float hour) {
	bool morning = hour >= home_hours.x && hour < home_hours.y;
	bool evening = hour >= home_hours.z && hour < home_hours.w;
	return day % home_days == int(seed * float(home_days)) && (morning || evening);
}

// How far such a home's smoke has come up: the fires are lit and die down within six minutes.
float home_smoke_share(float seed, int day, float hour) {
	if (!home_smokes(seed, day, hour)) {
		return 0.0;
	}
	vec4 off = abs(vec4(hour) - home_hours);
	return min(min(min(off.x, off.y), min(off.z, off.w)) * 10.0, 1.0);
}
#endif
