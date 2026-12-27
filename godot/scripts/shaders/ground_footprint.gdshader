// SPDX-License-Identifier: GPL-3.0-or-later

shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, shadows_disabled, fog_disabled;

// A building tool's footprint preview: its vertex colours, translucent and unlit, pulled past the
// ground and the floor's plants on it (`ground_overlay_pull.gdshaderinc`) as the road tool's hue
// is, so a forest floor does not hide it while a hill in front still does.
#include "res://scripts/shaders/ground_overlay_pull.gdshaderinc"

void vertex() {
	POSITION = ground_overlay_position((MODELVIEW_MATRIX * vec4(VERTEX, 1.0)).xyz, INV_VIEW_MATRIX,
		PROJECTION_MATRIX, 0.05, 0.002);
}

void fragment() {
	ALBEDO = COLOR.rgb;
	ALPHA = COLOR.a;
}
