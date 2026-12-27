// SPDX-License-Identifier: GPL-3.0-or-later

// The live change of a held gameplay terrain stroke (`TERRAIN-74`, docs/terrain.md "Gameplay
// terrain shaping"): per source sample, the live height minus the pre-stroke height, over the
// stroke's changed samples and one sample of zeros around them (R32F, Rust's
// `game_terrain_stroke_change`). While a stroke's live heights are drawn, the graded terrain
// holds its pad vertices with it and what stands in a yard (vegetation, hedges, parked cars, bay
// paint) adds it at its origin, so the yard's items follow the live ground; release, undo and
// redo commit their own products. Without a stroke `terrain_stroke_change_grid.w` is 0 and the
// lookup is one branch on a global; outside the stroke's rectangle it is the rectangle test.
// Each layer holds one stroke, the last four in turn. A layer outlives its stroke's live drawing
// for the forest floor's draws, which are rebuilt chunk by chunk after the release (`TERRAIN-105`,
// terrain_stroke_change_since).
global uniform sampler2DArray terrain_stroke_change : filter_nearest, repeat_disable;
// First sample XZ (world metres), sample spacing (metres), and one more than the live stroke's
// layer while its change is drawn, else 0.
global uniform vec4 terrain_stroke_change_grid;
// Per layer, a column: first sample XZ, spacing, and the stroke's number, 0 once every floor draw
// stands on ground that has it.
global uniform mat4 terrain_stroke_change_strokes;

// One layer's change at a world point, bilinear over the samples (exact texel reads); 0 off the
// rectangle.
float terrain_stroke_layer_at(vec2 world_xz, vec3 grid, int layer) {
	vec2 s = (world_xz - grid.xy) / grid.z;
	ivec2 size = textureSize(terrain_stroke_change, 0).xy;
	vec2 last = vec2(size - ivec2(1));
	if (s.x < 0.0 || s.y < 0.0 || s.x > last.x || s.y > last.y) {
		return 0.0;
	}
	ivec2 t0 = min(ivec2(floor(s)), max(size - ivec2(2), ivec2(0)));
	ivec2 t1 = min(t0 + ivec2(1), size - ivec2(1));
	vec2 f = clamp(s - vec2(t0), vec2(0.0), vec2(1.0));
	float h00 = texelFetch(terrain_stroke_change, ivec3(t0, layer), 0).r;
	float h10 = texelFetch(terrain_stroke_change, ivec3(t1.x, t0.y, layer), 0).r;
	float h01 = texelFetch(terrain_stroke_change, ivec3(t0.x, t1.y, layer), 0).r;
	float h11 = texelFetch(terrain_stroke_change, ivec3(t1, layer), 0).r;
	return mix(mix(h00, h10, f.x), mix(h01, h11, f.x), f.y);
}

// The live change at a world point; 0 off the rectangle and without a stroke.
float terrain_stroke_change_at(vec2 world_xz) {
	if (terrain_stroke_change_grid.w <= 0.0) {
		return 0.0;
	}
	return terrain_stroke_layer_at(world_xz, terrain_stroke_change_grid.xyz,
		int(terrain_stroke_change_grid.w) - 1);
}

// The change at a world point since ground read when `strokes` strokes had been released (terrain.gd
// released_strokes): the sum of the later ones. Below 0, the live change alone.
float terrain_stroke_change_since(vec2 world_xz, int strokes) {
	if (strokes < 0) {
		return terrain_stroke_change_at(world_xz);
	}
	float change = 0.0;
	for (int layer = 0; layer < 4; layer++) {
		vec4 stroke = terrain_stroke_change_strokes[layer];
		if (stroke.w > float(strokes)) {
			change += terrain_stroke_layer_at(world_xz, stroke.xyz, layer);
		}
	}
	return change;
}
