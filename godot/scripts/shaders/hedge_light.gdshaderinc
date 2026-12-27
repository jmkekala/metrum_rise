// SPDX-License-Identifier: GPL-3.0-or-later

// The hedge's light: the sun through the cloud shadow, and the ambient the lawn around it takes,
// in sunlight too: with the engine's weaker one its shaded side stood near black on a lit lawn.

// What rain leaves of the leaves' brightness.
const float WET_LEAVES = 0.72;

// The ambient of the ground around the plant (SceneLighting.GROUND_SHADOW_AMBIENT).
uniform float ground_shadow_ambient = 0.5;
global uniform vec4 scene_floor_ambient_light : source_color;

varying float shadow_keep;
varying flat float cloud_sun;
varying vec4 open_sky;

// Share of the open sky's light a face of the hedge takes by its normal's world height: the
// clipped top sees the whole sky and a side half of it.
float hedge_open_sky(float up) {
	return mix(0.58, 1.12, smoothstep(0.1, 0.95, up));
}

void light() {
	float shadow = vegetation_shadow(ATTENUATION, LIGHT_IS_DIRECTIONAL, shadow_keep);
	if (LIGHT_IS_DIRECTIONAL) {
		shadow *= cloud_sun;
	}
	DIFFUSE_LIGHT += vegetation_diffuse_light(NORMAL, LIGHT, LIGHT_COLOR, shadow, BACKLIGHT, 0.0);
}
