// SPDX-License-Identifier: GPL-3.0-or-later

shader_type spatial;
render_mode unshaded, blend_mul, cull_disabled, depth_draw_never, depth_test_disabled, shadows_disabled, fog_disabled;

// Darkens the view around the inspected building's land (`land_light.gd`). Drawn over the whole
// view: each pixel's place comes from the depth buffer, so what stands on the land, the building,
// its hedges and trees, belongs to it at any height.

const int MOST = 96;

uniform sampler2D depth_texture : hint_depth_texture, filter_nearest;
// The land's edges, x and z.
uniform vec4 edges[MOST];
uniform int count = 0;
// What holds them all: min x, min z, max x, max z.
uniform vec4 bounds;
// What the light of the land and of its surroundings is multiplied by.
uniform float land = 1.0;
uniform float around = 1.0;
// The metres between the two, outside the edge.
uniform float soft_m = 0.7;

void vertex() {
	POSITION = vec4(VERTEX.xy * 2.0, 1.0, 1.0);
}

void fragment() {
	vec4 view = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, texture(depth_texture, SCREEN_UV).r, 1.0);
	vec2 at = (INV_VIEW_MATRIX * vec4(view.xyz / view.w, 1.0)).xz;
	float nearest = soft_m;
	bool inside = false;
	if (all(greaterThan(at, bounds.xy - soft_m)) && all(lessThan(at, bounds.zw + soft_m))) {
		for (int i = 0; i < count; i++) {
			vec2 a = edges[i].xy;
			vec2 b = edges[i].zw;
			vec2 way = b - a;
			float t = clamp(dot(at - a, way) / max(dot(way, way), 1e-4), 0.0, 1.0);
			nearest = min(nearest, distance(at, a + way * t));
			if ((a.y > at.y) != (b.y > at.y) && at.x < a.x + way.x * (at.y - a.y) / way.y) {
				inside = !inside;
			}
		}
	}
	ALBEDO = vec3(mix(land, around, inside ? 0.0 : smoothstep(0.0, soft_m, nearest)));
}
