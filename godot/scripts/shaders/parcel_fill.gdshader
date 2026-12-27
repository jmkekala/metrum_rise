// SPDX-License-Identifier: GPL-3.0-or-later

shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, shadows_disabled, fog_disabled;

// The zoned free parcels filled exactly (`PARCEL-09` round V1, `docs/parcels.md` 20.19): Rust's
// triangles of each parcel's polygon laid on the graded ground (`paint_mask/fill.rs`), CUSTOM0.x
// the land use id, coloured from `colors` (the values' colours, as the lines' are) at an opacity
// that follows the light: `alpha_day` in sunlight, `alpha_night` once the sun is down, so the
// annotation reads on dark ground without glowing. Unlit, like the lines: map annotation, not a
// lit surface (no cloud shadow). Pulled towards the camera as the lines are, past the ground and
// the floor's plants on it, while a hill in front still covers it.

#include "res://scripts/shaders/ground_overlay_pull.gdshaderinc"

uniform vec4 colors[16] : source_color;
uniform float alpha_day = 0.3;
uniform float alpha_night = 0.22;
// A parcel of the hover's preview (round F8, `docs/parcels.md` 20.23) carries 16 more in
// CUSTOM0.x and is drawn at this share of its opacity: not yet zoned.
uniform float preview_dim = 1.0;
// The hour and the sun's elevation in degrees (`scene_lighting.gd`): the key light's direction
// follows the moon at night, the elevation is the sun's.
global uniform vec2 scene_window_clock;

varying vec3 tint;
varying float opacity;

void vertex() {
	int raw = int(CUSTOM0.x + 0.5);
	bool previewed = raw >= 16;
	int code = clamp(previewed ? raw - 16 : raw, 0, 15);
	tint = colors[code].rgb;
	// the sun from 3 degrees below the horizon to 15 degrees up: night to day
	float day = smoothstep(-3.0, 15.0, scene_window_clock.y);
	opacity = colors[code].a * mix(alpha_night, alpha_day, day) * (previewed ? preview_dim : 1.0);
	POSITION = ground_overlay_position((MODELVIEW_MATRIX * vec4(VERTEX, 1.0)).xyz, INV_VIEW_MATRIX,
		PROJECTION_MATRIX, 0.05, 0.002);
}

void fragment() {
	ALBEDO = tint;
	ALPHA = opacity;
}
