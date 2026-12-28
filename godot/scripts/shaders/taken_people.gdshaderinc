// SPDX-License-Identifier: GPL-3.0-or-later

// The people the player has met are drawn by city_people.gd instead of the crowd (docs/vehicles.md "People
// react"): their looks, which tell them apart, are here, and the crowd leaves them out.
#ifndef TAKEN_PEOPLE_INCLUDED
#define TAKEN_PEOPLE_INCLUDED

global uniform vec4 taken_people_a;
global uniform vec4 taken_people_b;
// On city_people.gd's own copies.
uniform bool met = false;

bool person_taken(float walker_look) {
#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
	// Its instances' data are half floats.
	const float SAME = 3.0e-4;
#else
	const float SAME = 1.0e-7;
#endif
	return !met && (any(lessThan(abs(taken_people_a - walker_look), vec4(SAME)))
		|| any(lessThan(abs(taken_people_b - walker_look), vec4(SAME))));
}
#endif
