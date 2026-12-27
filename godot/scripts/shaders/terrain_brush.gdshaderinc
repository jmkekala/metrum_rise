// SPDX-License-Identifier: GPL-3.0-or-later

global uniform bool terrain_brush_enabled;
// Centre XZ, radius, and stroke state. Grade holds mode, level and the two anchor heights.
global uniform vec4 terrain_brush_cursor;
global uniform vec4 terrain_brush_grade;
global uniform vec4 terrain_brush_ramp;
global uniform int terrain_brush_ramp_count;
global uniform sampler2D terrain_brush_protection : filter_nearest, repeat_disable;
// First sample XZ, sample spacing and square texture width.
global uniform vec4 terrain_brush_protection_grid;

// How much of a tree rooted at `root` stays drawn: crowns over the brush thin out so the ground
// under them shows, whole trees at a time and eased over the rim.
float terrain_brush_tree_keep(vec2 root) {
	if (!terrain_brush_enabled) {
		return 1.0;
	}
	float radius = terrain_brush_cursor.z;
	return mix(0.14, 1.0, smoothstep(0.92 * radius, 1.08 * radius, distance(root, terrain_brush_cursor.xy)));
}

void apply_terrain_brush(vec3 world, inout vec3 brush_albedo, inout vec3 brush_emission) {
	float radius = terrain_brush_cursor.z;
	float distance_m = distance(world.xz, terrain_brush_cursor.xy);
	float edge_distance = distance_m - radius;
	float pixel_m = max(fwidth(edge_distance), 0.0001);
	// A broad white rim with a soft dark edge outside it reads on any ground at any zoom.
	float rim_m = min(max(0.05 * radius, 3.0 * pixel_m), 0.4 * radius);
	float halo_m = 1.5 * rim_m;
	if (edge_distance < halo_m) {
		float disc = 1.0 - smoothstep(-pixel_m, pixel_m, edge_distance);
		float edge = disc * smoothstep(-rim_m - pixel_m, -0.6 * rim_m, edge_distance);
		// Raise and Lower weigh by a bell; Flatten, Smooth and Ramp take full weight in the inner
		// 60 % of the radius and a shoulder to the rim (`TERRAIN-67` D1, the Rust kernels).
		float falloff = terrain_brush_grade.x >= 2.0
			? 1.0 - smoothstep(0.6 * radius, radius, distance_m)
			: 0.5 + 0.5 * cos(3.14159265 * min(distance_m / radius, 1.0));
		// Amber where the ground comes up, blue where it goes down.
		vec3 up = vec3(1.0, 0.50, 0.08);
		vec3 down = vec3(0.16, 0.46, 1.0);
		vec3 ink = terrain_brush_grade.x == 1.0 ? down : (terrain_brush_grade.x == 0.0 ? up : vec3(0.85));
		float opacity = 0.32 * falloff;
		bool ramp = terrain_brush_grade.x == 4.0 && terrain_brush_ramp_count == 2;
		if (ramp || terrain_brush_grade.x == 2.0) {
			float target = terrain_brush_grade.y;
			if (ramp) {
				vec2 a = terrain_brush_ramp.xy;
				vec2 ab = terrain_brush_ramp.zw - a;
				float t = clamp(dot(world.xz - a, ab) / max(dot(ab, ab), 1.0), 0.0, 1.0);
				target = mix(terrain_brush_grade.z, terrain_brush_grade.w, t);
			}
			float cut = world.y - target;
			ink = cut > 0.0 ? down : up;
			opacity *= smoothstep(0.025, 0.65, abs(cut));
		}
		ink = mix(ink, vec3(1.0), edge);
		opacity = disc * max(opacity, 0.88 * edge);
		if (terrain_brush_protection_grid.w > 0.0) {
			vec2 sample_pos = (world.xz - terrain_brush_protection_grid.xy) / terrain_brush_protection_grid.z;
			vec2 uv = (sample_pos + 0.5) / terrain_brush_protection_grid.w;
			if (texture(terrain_brush_protection, uv).r > 0.0) {
				ink = vec3(1.0, 0.12, 0.13);
				opacity = disc * max(0.57, opacity);
			}
		}
		float halo = (1.0 - disc) * (1.0 - smoothstep(0.0, halo_m, edge_distance));
		brush_albedo = mix(mix(brush_albedo, vec3(0.02), 0.5 * halo), ink, opacity);
		// By night the ground gives no light back: the ink carries a little of its own.
		brush_emission = mix(brush_emission, ink * 0.24, opacity);
	}
	if (terrain_brush_ramp_count > 0) {
		vec2 a = terrain_brush_ramp.xy;
		if (terrain_brush_ramp_count == 2) {
			vec2 b = terrain_brush_ramp.zw;
			vec2 ab = b - a;
			float t = clamp(dot(world.xz - a, ab) / max(dot(ab, ab), 1.0), 0.0, 1.0);
			float guide_m = distance(world.xz, mix(a, b, t));
			// Differentiate the signed distance: abs(distance) can cancel across a pixel quad
			// straddling the centreline, breaking the thin guide into dashes at far zoom.
			float signed_m = dot(world.xz - a, vec2(-ab.y, ab.x)) / max(length(ab), 0.001);
			float pixel_m = max(fwidth(signed_m), 0.0001);
			// The vegetation ring's 2.5 px stroke and the road line's one-pixel soft edge.
			float coverage = clamp(1.75 - guide_m / pixel_m, 0.0, 1.0);
			vec3 guide = vec3(0.55, 0.92, 1.0);
			brush_albedo = mix(brush_albedo, guide, 0.95 * coverage);
			brush_emission = mix(brush_emission, 0.6 * guide, 0.95 * coverage);
		}
	}
}
