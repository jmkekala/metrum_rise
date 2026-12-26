// SPDX-License-Identifier: GPL-3.0-or-later

// A path split between walking and cycling (`ROAD-150`, docs/roads.md): red asphalt on the cycling
// half, a white line beside it and a painted bicycle now and then in each direction.
// path_m = (metres along, metres into the cycling half from the line), riders keeping right, so
// those going along +x ride at the larger y. Rust writes it (`Uvs::Split`, top_surface.rs).
// The red half is a surface of its own: the road's stones (asphalt_grain.png, laid out in
// road_surface_finnish.gdshaderinc) in a binder coloured through, so worn stones show grey in it.
// Two texture reads on the red half; a painted bicycle is only worked out inside its own box.
#ifndef CYCLE_PATH_INCLUDED
#define CYCLE_PATH_INCLUDED

const float CYCLE_LINE_HALF_M = 0.05;
const float CYCLE_SYMBOL_SPACING_M = 24.0;
// The symbol's half length along the path, stretched as road paint is, and half width across.
const vec2 CYCLE_SYMBOL_HALF_M = vec2(0.70, 0.46);
const vec3 CYCLE_PAINT = vec3(0.72, 0.72, 0.70);
// Dark asphalt with a brownish red in it, no brighter than the grey beside it, as real ones wear.
const vec3 CYCLE_RED = vec3(0.158, 0.114, 0.102);
const vec3 CYCLE_STONE = vec3(0.195, 0.175, 0.162);

float cycle_segment(vec2 p, vec2 a, vec2 b) {
	vec2 ab = b - a;
	return length(p - a - ab * clamp(dot(p - a, ab) / dot(ab, ab), 0.0, 1.0));
}

// Distance to the strokes of a bicycle seen from its right side: x forward, y up, wheels 1 apart.
float cycle_bicycle(vec2 p) {
	const vec2 REAR = vec2(-0.5, -0.22);
	const vec2 FRONT = vec2(0.5, -0.22);
	const vec2 CRANK = vec2(-0.08, -0.22);
	const vec2 SEAT = vec2(-0.21, 0.22);
	const vec2 HEAD = vec2(0.32, 0.22);
	float d = min(abs(length(p - REAR) - 0.29), abs(length(p - FRONT) - 0.29));
	d = min(d, cycle_segment(p, REAR, CRANK));
	d = min(d, cycle_segment(p, REAR, SEAT));
	d = min(d, cycle_segment(p, CRANK, vec2(-0.25, 0.36)));
	d = min(d, cycle_segment(p, CRANK, HEAD));
	d = min(d, cycle_segment(p, SEAT, HEAD));
	d = min(d, cycle_segment(p, FRONT, vec2(0.27, 0.44)));
	d = min(d, cycle_segment(p, vec2(0.27, 0.44), vec2(0.42, 0.46)));
	return min(d, cycle_segment(p, vec2(-0.36, 0.37), vec2(-0.15, 0.37)));
}

// The red asphalt at world_xz, whose screen derivatives are across and down.
PavingSample cycle_asphalt(sampler2D grain_map, vec2 world_xz, vec2 across, vec2 down) {
	const mat2 TURN = mat2(vec2(0.883, 0.469), vec2(-0.469, 0.883));
	vec4 grain = textureGrad(grain_map, world_xz / 1.1, across / 1.1, down / 1.1);
	// Single stones melt into the red with distance, as on the road.
	float finer = min(length(across), length(down));
	grain.rgb = mix(grain.rgb, vec3(0.5), smoothstep(0.006, 0.024, finer));
	float tone = textureGrad(grain_map, TURN * world_xz / 17.0, TURN * across / 17.0,
		TURN * down / 17.0).a - 0.5;
	float bare = 0.40 * smoothstep(0.68, 0.92, grain.r + 0.12 * tone);
	vec3 albedo = mix(CYCLE_RED, CYCLE_STONE, bare) * (1.0 + 0.85 * (grain.r - 0.5)) * (1.0 + 0.30 * tone);
	vec2 slope = (grain.gb - 0.5) * 0.9;
	return PavingSample(albedo, normalize(vec3(-slope, 1.0)) * 0.5 + 0.5, 0.88);
}

// Lays the split onto a sidewalk's paving. red is cycle_asphalt here, footprint_m the metres a
// pixel covers across and noise a 0..1 value that wears the paint.
void cycle_path_paint(vec2 path_m, float width_m, float footprint_m, float noise,
		PavingSample red, inout PavingSample paving) {
	float px = max(footprint_m, 0.002);
	float riding = smoothstep(-0.5 * px, 0.5 * px, path_m.y);
	paving.albedo = mix(paving.albedo, red.albedo, riding);
	paving.normal_map = mix(paving.normal_map, red.normal_map, riding);
	paving.roughness = mix(paving.roughness, red.roughness, riding);
	float paint = clamp((min(path_m.y + px * 0.5, CYCLE_LINE_HALF_M)
		- max(path_m.y - px * 0.5, -CYCLE_LINE_HALF_M)) / px, 0.0, 1.0);

	// One bicycle each way in every stretch, half a stretch apart.
	bool along = path_m.y > width_m * 0.5;
	float station = path_m.x / CYCLE_SYMBOL_SPACING_M + (along ? 0.0 : 0.5);
	vec2 off = vec2((fract(station) - 0.5) * CYCLE_SYMBOL_SPACING_M,
		path_m.y - width_m * (along ? 0.75 : 0.25));
	if (riding > 0.0 && all(lessThan(abs(off), CYCLE_SYMBOL_HALF_M)) && px < 0.25) {
		// Upright to the rider: up is ahead, and the bicycle's front to the rider's right.
		vec2 facing = along ? off : -off;
		vec2 p = vec2(facing.y / 0.52, facing.x / 1.20);
		float blur = max(px / 0.52, 0.01);
		paint = max(paint, 1.0 - smoothstep(0.045 - 0.5 * blur, 0.045 + 0.5 * blur, cycle_bicycle(p)));
	}
	paint *= 0.70 + 0.30 * smoothstep(0.15, 0.55, noise);
	paving.albedo = mix(paving.albedo, CYCLE_PAINT, paint);
	paving.normal_map = mix(paving.normal_map, vec3(0.5, 0.5, 1.0), 0.6 * paint);
	paving.roughness = mix(paving.roughness, 0.62, paint);
}
#endif
