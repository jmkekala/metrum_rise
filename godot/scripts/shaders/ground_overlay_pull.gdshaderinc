// SPDX-License-Identifier: GPL-3.0-or-later

// A translucent annotation laid on the ground (the road tool's hue, the parcels' fills and lines,
// a building tool's footprint) is drawn with the normal depth test, so hills, trees and buildings
// in front hide it. Its vertex is pulled towards the camera by a constant and a share of its
// distance (a guard against depth-buffer z-fighting at range) and past the forest floor's plants
// and the grass standing on the ground it lies on (VEG-51), which hid it otherwise: a plant
// GROUND_OVERLAY_PLANT_M tall in front of a point hides it by up to that height over the sine of
// the view's angle down to the ground, capped at GROUND_OVERLAY_PULL_MAX_M for grazing views.
// Trees, buildings and hills nearer than that still hide it.
#ifndef GROUND_OVERLAY_PULL_INCLUDED
#define GROUND_OVERLAY_PULL_INCLUDED

// The tallest floor plant or grass blade, metres, and the most the pull past them may take.
const float GROUND_OVERLAY_PLANT_M = 0.7;
const float GROUND_OVERLAY_PULL_MAX_M = 6.0;

// The clip position of a view-space point `view` pulled towards the camera by `pull_m` plus
// `share` of its distance and past the floor's plants. `inv_view` is INV_VIEW_MATRIX.
vec4 ground_overlay_position(vec3 view, mat4 inv_view, mat4 projection, float pull_m, float share) {
	float distance_m = length(view);
	// The view ray's downward slope in world space: the sine of its angle below the horizon.
	float down = max(-(inv_view * vec4(view / max(distance_m, 1e-4), 0.0)).y, 1e-3);
	float floor_pull = min(GROUND_OVERLAY_PLANT_M / down, GROUND_OVERLAY_PULL_MAX_M);
	view *= max(distance_m - pull_m - share * distance_m - floor_pull, 0.0) / max(distance_m, 1e-4);
	return projection * vec4(view, 1.0);
}

#endif
