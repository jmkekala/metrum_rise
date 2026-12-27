// SPDX-License-Identifier: GPL-3.0-or-later
// A parking lot's asphalt (docs/buildings.md "Parking lot paving"): the carriageway's stones, years
// old and never resurfaced. Frost cracks along uneven plates, some sealed with bitumen, square
// patches with sealed edges, oil under the cars and a little blown sand.
//
// grain_map is the road's asphalt_grain.png (road_surface_finnish.gdshaderinc). Everything is laid
// out in world XZ, so a lot needs no coordinates of its own. Two texture reads; the plates' nine
// cells are visited only where a pixel is small enough to show a crack: O(1) per fragment.
#ifndef LOT_ASPHALT_INCLUDED
#define LOT_ASPHALT_INCLUDED

// 0..1 per whole-numbered cell and `salt`, repeating after 512 cells: large world coordinates
// keep their precision.
float lot_hash(vec2 cell, float salt) {
	cell = mod(cell, 512.0);
	float p = fract((cell.x * 57.0 + cell.y * 113.0 + salt) * 0.1031);
	p *= p + 33.33;
	return fract(p * (p + p));
}

float lot_noise(vec2 p, float salt) {
	vec2 i = floor(p);
	vec2 f = p - i;
	f = f * f * (3.0 - 2.0 * f);
	return mix(mix(lot_hash(i, salt), lot_hash(i + vec2(1.0, 0.0), salt), f.x),
		mix(lot_hash(i + vec2(0.0, 1.0), salt), lot_hash(i + 1.0, salt), f.x), f.y);
}

// How much of a pixel `footprint_m` wide a line `radius_m` to each side of distance 0 covers.
float lot_line(float d, float radius_m, float footprint_m) {
	return clamp((min(d + footprint_m * 0.5, radius_m) - max(d - footprint_m * 0.5, -radius_m))
		/ footprint_m, 0.0, 1.0);
}

// The share of oil on the ground: one possible drip a cell, thicker where cars often stand.
float lot_oil(vec2 p, float cell_m, float salt, float often) {
	vec2 cell = floor(p / cell_m);
	float size = lot_hash(cell, salt + 29.0);
	float dark = lot_hash(cell, salt + 61.0);
	vec2 off = p - (cell + 0.25 + 0.5 * vec2(size, dark)) * cell_m;
	off.y *= 1.0 + 0.5 * dark;
	float radius = (0.026 + 0.074 * size) * cell_m;
	float d = length(off) + (lot_noise(p * 6.0, 3.0) - 0.5) * 0.13;
	return step(lot_hash(cell, salt + 3.0), 0.42 * often) * (0.25 + 0.45 * dark)
		* (1.0 - smoothstep(radius * 0.25, radius * 1.5, d));
}

// Call where all four lanes of a quad do: it takes screen derivatives.
#ifdef LOT_ASPHALT_NO_GRAIN
// Without a sampler for the grain map: its mean, so the lot has no single stones.
PavingSample sample_lot_asphalt(vec2 p) {
#else
PavingSample sample_lot_asphalt(sampler2D grain_map, vec2 p) {
#endif
	vec2 across = dFdx(p);
	vec2 down = dFdy(p);
	float longer = max(max(length(across), length(down)), 1.0e-6);
	float finer = abs(across.x * down.y - across.y * down.x) / longer;
	float px = max(sqrt(finer * longer), 0.0005);
#ifdef LOT_ASPHALT_NO_GRAIN
	vec4 grain = vec4(0.5);
	float tone = 0.0;
#else
	vec4 grain = texture(grain_map, p / 1.6);
	// Single stones melt into the lot's own grey with distance, as on the road.
	grain.rgb = mix(grain.rgb, vec3(0.5), smoothstep(0.006, 0.024, finer));
	float tone = texture(grain_map, vec2(0.883 * p.x - 0.469 * p.y, 0.469 * p.x + 0.883 * p.y) / 23.0).a - 0.5;
#endif
	float level = 0.125 * (1.0 + 0.32 * tone) * (0.90 + 0.20 * lot_noise(p * 0.21, 1.0));
	float stones = (grain.r - 0.5) * 1.35;

	// Patches: at most one in each cell of a turned 8.5 m grid, cut square and filled darker.
	vec2 turned = vec2(0.941 * p.x - 0.338 * p.y, 0.338 * p.x + 0.941 * p.y);
	vec2 cell = floor(turned / 8.5);
	float h1 = lot_hash(cell, 47.0);
	float h2 = lot_hash(cell, 83.0);
	vec2 half_size = vec2(0.5 + 1.1 * h1, 0.4 + 0.8 * h2);
	vec2 q = abs(turned - (cell + 0.5) * 8.5 - (vec2(h2, h1) - 0.5) * (7.9 - 2.0 * half_size))
		- half_size + 0.12;
	float cut = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - 0.12 + 0.035 * (grain.a - 0.5);
	float has_patch = step(lot_hash(cell, 11.0), 0.30);
	float patched = has_patch * clamp(0.5 - cut / max(px, 0.01), 0.0, 1.0);
	level *= 1.0 - patched * mix(0.12, 0.38, h1);
	stones *= 1.0 - 0.35 * patched;
	float seal = has_patch * step(0.4, h2) * 0.9 * lot_line(cut, 0.018, px);

	// Frost breaks the asphalt into uneven plates. Each border between two of them is open, sealed
	// or still whole; whole parts of a lot have none open.
	float crack = 0.0;
	if (px < 0.15) {
		vec2 bent = p + (vec2(lot_noise(p * 2.3, 7.0), lot_noise(p * 2.3, 57.0)) - 0.5) * 0.34
			+ (vec2(lot_noise(p * 9.0, 7.0), lot_noise(p * 9.0, 57.0)) - 0.5) * 0.07;
		vec2 at = bent / 2.6;
		vec2 home = floor(at);
		vec3 first = vec3(0.0, 0.0, 9.0);
		vec3 second = first;
		float first_id = 0.0;
		float second_id = 0.0;
		for (int i = 0; i < 9; i++) {
			vec2 plate = home + vec2(float(i % 3 - 1), float(i / 3 - 1));
			vec2 to = plate + 0.1 + 0.8 * vec2(lot_hash(plate, 7.0), lot_hash(plate, 37.0)) - at;
			float d = dot(to, to);
			if (d < first.z) {
				second = first;
				second_id = first_id;
				first = vec3(to, d);
				first_id = lot_hash(plate, 71.0);
			} else if (d < second.z) {
				second = vec3(to, d);
				second_id = lot_hash(plate, 71.0);
			}
		}
		float border = 1.3 * (second.z - first.z) / max(length(second.xy - first.xy), 0.001);
		float kind = fract((first_id + second_id) * 7.31);
		float worn = lot_noise(p * 0.13, 71.0);
		crack = lot_line(border, 0.002 + 0.005 * worn, px)
			* step(kind, 0.75 * smoothstep(0.25, 0.70, worn)) * (1.0 - patched);
		seal = max(seal, lot_line(border, 0.026, px) * step(0.88, kind) * (1.0 - patched));
	}

	float often = smoothstep(0.45, 0.70, lot_noise(p * 0.31, 40.0));
	float oil = max(lot_oil(p, 2.3, 0.0, often), lot_oil(p, 1.1, 300.0, often));
	float sand = 0.22 * (1.0 - 0.8 * patched)
		* smoothstep(0.52, 0.85, 0.6 * lot_noise(p * 0.45, 17.0) + 0.4 * lot_noise(p * 2.1, 9.0));

	vec3 albedo = level * (1.0 + stones) * vec3(0.960, 1.008, 1.036);
	albedo = mix(albedo, vec3(0.205, 0.188, 0.158) * (0.55 + 0.9 * grain.r), sand);
	albedo = mix(albedo, vec3(0.034), seal * 0.85);
	albedo = mix(albedo, vec3(0.030, 0.028, 0.027), oil * 0.75);
	albedo = mix(albedo, vec3(0.016), crack * 0.9);
	float roughness = mix(mix(0.87, 0.62, seal), 0.55, oil * 0.6);
	vec2 slope = (grain.gb - 0.5) * 0.8 * (1.0 - 0.7 * max(seal, sand));
	return PavingSample(albedo, normalize(vec3(-slope, 1.0)) * 0.5 + 0.5, roughness);
}
#endif
