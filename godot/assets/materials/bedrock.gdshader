// SPDX-License-Identifier: GPL-3.0-or-later

shader_type spatial;
#ifdef WATER_REFLECTION_PROXY
render_mode cull_disabled;
#include "res://scripts/shaders/water_reflection.gdshaderinc"
#else
#include "res://scripts/shaders/vegetation_brush.gdshaderinc"
#include "res://scripts/shaders/terrain_brush.gdshaderinc"
#endif

uniform float specular = 0.22;
uniform vec3 stone = vec3(0.118, 0.125, 0.137);
#include "res://scripts/shaders/standard_light.gdshaderinc"

varying vec3 rock_world;
varying flat float cut_axis;

void vertex() {
	rock_world = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	// Cut risers carry a separate UV tag from their shelves. Project
	// along the dominant axis so a vertical face gets real mineral grain.
	cut_axis = UV.x < -11.5 ? (abs(NORMAL.x) > abs(NORMAL.z) ? 1.0 : -1.0) : 0.0;
}

// Hash integer cells before conversion to float. At map scale small mineral
// cells lose most of their low bits in a floating-point hash.
float grain_hash(vec2 p) {
	uvec2 cell = uvec2(ivec2(p));
	uint h = cell.x * 0x27d4eb2du ^ cell.y * 0x165667b1u;
	h ^= h >> 15u;
	h *= 0x2c1b3c6du;
	h ^= h >> 12u;
	return float(h & 65535u) / 65535.0;
}

float grain(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	return mix(mix(grain_hash(i), grain_hash(i + vec2(1, 0)), f.x),
		mix(grain_hash(i + vec2(0, 1)), grain_hash(i + 1.0), f.x), f.y);
}

// Compact radial kernels on a triangular lattice avoid square value-noise
// plateaus in the stains. Hash to a unit gradient around a diamond.
float stain_corner(vec2 cell, vec2 d) {
	float x = grain_hash(cell) * 2.0 - 1.0;
	vec2 slope = normalize(vec2(x - floor(x + 0.5), abs(x) - 0.5));
	float w = max(0.5 - dot(d, d), 0.0);
	w *= w;
	return w * w * dot(d, slope);
}

float stain(vec2 p) {
	vec2 cell = floor(p + (p.x + p.y) * 0.3660254);
	vec2 d = p - cell + (cell.x + cell.y) * 0.21132487;
	vec2 side = d.x > d.y ? vec2(1, 0) : vec2(0, 1);
	return 0.5 + 44.0 * (stain_corner(cell, d)
		+ stain_corner(cell + side, d - side + 0.21132487)
		+ stain_corner(cell + 1.0, d - 0.57735027));
}

// Metres to the nearest joint of one set: cracks a few metres apart that wander, stand unevenly and
// die out along their run (the distance grows past what a crack or its moss reads).
float joint(float across, float along, float spacing, float bend, float set) {
	float t = (across + bend) / spacing;
	float n = floor(t + 0.5);
	float d = abs(t - n - 0.56 * (grain_hash(vec2(n, set)) - 0.5)) * spacing;
	float open = grain(vec2(along * 0.10 + 7.3 * n, 3.1 * n + set));
	return d + 1.4 * smoothstep(0.56, 0.30, open);
}

void fragment() {
#ifdef WATER_REFLECTION_PROXY
	// Same signed coverage as the terrain at the active mirror plane.
	float clip_distance = rock_world.y - water_reflection_mirror_plane(CAMERA_VISIBLE_LAYERS);
	if (clip_distance <= -0.5 * max(fwidth(clip_distance), 0.0001)) {
		discard;
	}
	ALPHA = 0.5 + clip_distance;
	ALPHA_ANTIALIASING_EDGE = 0.5;
	ALPHA_TEXTURE_COORDINATE = FRAGCOORD.xy;
#endif
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	vec3 across_x = dFdx(VERTEX);
	vec3 across_y = dFdy(VERTEX);
	vec3 face = normalize(cross(across_y, across_x));
	float crown = smoothstep(1.48, 2.60, UV.x);
	// Retain the facets of shore toes without hardening inland backs.
	float shore = 1.0 - smoothstep(0.7, 3.2, abs(UV.y));
	NORMAL = normalize(mix(NORMAL, face, 0.26 + max(0.58 * crown, 0.43 * shore)));
	vec2 p = cut_axis == 0.0 ? rock_world.xz
		: vec2(cut_axis > 0.0 ? rock_world.z : rock_world.x, rock_world.y);
	vec2 g = vec2(dot(p, vec2(0.868, 0.497)), dot(p, vec2(-0.497, 0.868)));
	float footprint = max(length(dFdx(p)), length(dFdy(p)));
	vec2 q = vec2(dot(p, vec2(0.6, 0.8)), dot(p, vec2(-0.8, 0.6)));
	float weathering = stain(g * vec2(0.052, 0.11));
	float broad = stain(g * vec2(0.13, 0.29) + weathering * 0.57);
	// Stop evaluating octaves once their contribution reaches zero.
	float streak = 0.5;
	float flakes = 0.5;
	float fleck = 0.5;
	float grit = 0.5;
	if (footprint < 0.49) {
		streak = mix(stain(g * vec2(0.23, 1.32) + broad * 0.51), 0.5, smoothstep(0.16, 0.49, footprint));
	}
	if (footprint < 0.38) {
		flakes = mix(stain(p * 1.74 + streak * 0.34), 0.5, smoothstep(0.11, 0.38, footprint));
	}
	if (footprint < 0.14) {
		fleck = mix(stain(q * 4.8 + flakes * 0.36), 0.5, smoothstep(0.05, 0.14, footprint));
	}
	if (footprint < 0.064) {
		grit = mix(stain(g * 11.7 + fleck * 0.31), 0.5, smoothstep(0.018, 0.064, footprint));
	}
	// The rock splits along two sets of joints. Water, needles and moss gather in them.
	float gap = 9.0;
	if (cut_axis == 0.0 && footprint < 0.6) {
		float bend = 2.6 * (weathering - 0.5) + 1.1 * (broad - 0.5) + 0.22 * (flakes - 0.5);
		gap = min(joint(g.y, g.x, 8.5, 1.8 * bend, 11.0), joint(g.x + 0.34 * g.y, g.y, 13.0, 2.2 * bend, 57.0));
	}
	float crack_width = max(0.022 + 0.030 * streak, 0.75 * footprint);
	float crack = (1.0 - smoothstep(0.45, 1.25, gap / crack_width)) * min(1.0, 0.055 / crack_width);
	float crystals = 0.0;
	float spots = 0.0;
	if (footprint < 0.04) {
		float chips = grain(p * 47.0 + grit * 0.58);
		float dust = footprint < 0.015 ? grain(q * 127.0 + chips * 0.42) : 0.5;
		float fines = footprint < 0.006 ? grain(p * 289.0 + dust * 0.31) : 0.5;
		float chip_weight = 1.0 - smoothstep(0.009, 0.04, footprint);
		float dust_weight = 1.0 - smoothstep(0.003, 0.015, footprint);
		float fine_weight = 1.0 - smoothstep(0.0015, 0.006, footprint);
		crystals = (chips - 0.5) * chip_weight * 0.56
			+ (dust - 0.5) * dust_weight * 1.40 + (fines - 0.5) * fine_weight * 1.45;
		spots = smoothstep(0.65, 0.76, 0.52 * grit + 0.33 * chips + 0.15 * mix(0.5, dust, dust_weight)) * chip_weight;
	}
	float lichen = smoothstep(0.52, 0.74, 0.28 * broad + 0.29 * flakes + 0.24 * fleck + 0.19 * grit + 0.06 * crystals);
	// UV.x is actual relief above soil. Break the margin into tongues
	// at several scales and leave the submerged toe free of litter.
	float margin = (UV.x < -10.0 ? 0.07 : UV.x) + (weathering - 0.5) * 0.47 + (broad - 0.5) * 0.28
		+ (flakes - 0.5) * 0.24 + (fleck - 0.5) * 0.16 + (grit - 0.5) * 0.08;
	float seams = 1.0 - smoothstep(0.04, 0.53, margin);
	// Moss creeps out of a joint in tongues, wide where the rock lies low.
	float tongue = 0.08 + 0.55 * smoothstep(0.46, 0.74, 0.6 * broad + 0.4 * streak) * (1.0 - 0.6 * crown);
	float joint_moss = 1.0 - smoothstep(0.55, 1.0, (gap + 0.34 * (flakes - 0.5) + 0.20 * (fleck - 0.5)) / tongue);
	// UV.y is signed elevation relative to the local lake. Darken the
	// damp rock gradually, then let the water pass absorb the view ray.
	float dry = smoothstep(-0.15, 0.66, UV.y + 0.12 * (flakes - 0.5));
	float submerged = 1.0 - exp(-max(-UV.y, 0.0) * 1.15);
	float washed = 1.0 - smoothstep(0.12, 1.02, UV.y + 0.17 * (broad - 0.5));
	// Granite in broad grey and red-grey bodies, not one paint.
	vec3 body = mix(stone, vec3(0.158, 0.146, 0.139), 0.70 * smoothstep(0.42, 0.66, 0.7 * weathering + 0.3 * streak));
	vec3 base = body * (0.66 + 0.34 * broad + 0.30 * flakes + 0.34 * streak
		+ 0.31 * (grit - 0.5) + 0.27 * (fleck - 0.5));
	// Newly split stone carries less lichen and staining than its back.
	float age = UV.x < -10.0 ? 0.28 : 1.0;
	base = mix(base, vec3(0.057, 0.062, 0.051), lichen * 0.72 * age);
	float dark = 1.0 - smoothstep(0.24, 0.49, weathering * 0.65 + 0.21 * flakes + 0.14 * broad);
	base *= 1.0 - 0.36 * dark * age;
	// Pale crusts, a hand to an arm across, that still read some way off.
	float crust = smoothstep(0.57, 0.71, 0.55 * fleck + 0.30 * flakes + 0.15 * grit) * smoothstep(0.38, 0.62, broad);
	base = mix(base, vec3(0.235, 0.245, 0.205), 0.55 * crust * age);
	vec3 litter = mix(vec3(0.058, 0.044, 0.026), vec3(0.104, 0.082, 0.048), grit);
	vec3 moss = mix(vec3(0.052, 0.058, 0.021), vec3(0.128, 0.122, 0.043), 0.6 * fleck + 0.4 * grit);
	vec3 soil = mix(litter, moss, smoothstep(0.34, 0.62, 0.55 * broad + 0.30 * streak + 0.15 * flakes));
	float creep = 1.0 - smoothstep(0.08, 0.28, margin - 0.09 * lichen);
	if (cut_axis != 0.0) {
		base = mix(base, stone, 0.22) * 1.23;
	} else {
		// A bench inherits only a fraction of the uncut margin's cover.
		// Rust packs the dry pocket strength into the shelf tag.
		float pocket = clamp((UV.x + 11.0) * 1.25, 0.0, 1.0);
		float turf = smoothstep(0.45, 0.68, broad * 0.60 + flakes * 0.40);
		float cover = UV.x < -10.0 ? 0.48 * pocket * turf : 1.0;
		float cloth = max(max(creep, seams * 0.78) * cover, 0.92 * joint_moss) * dry;
		base = mix(base, soil, cloth);
		base *= 1.0 - 0.62 * crack * (1.0 - 0.5 * cloth);
		// The surface itself: flakes and moss cushions as a height in metres that tilts the lit normal.
		float height = 0.050 * flakes + 0.018 * fleck + 0.005 * grit
			+ cloth * (0.030 + 0.045 * fleck + 0.012 * grit);
		float det = dot(across_x, cross(across_y, NORMAL));
		vec3 tilt = sign(det) * (dFdx(height) * cross(across_y, NORMAL) + dFdy(height) * cross(NORMAL, across_x));
		NORMAL = normalize(abs(det) * NORMAL - (1.0 - smoothstep(0.03, 0.12, footprint)) * tilt);
	}
	base = mix(base, stone * 1.08, washed * 0.34);
	// A broad lichen value survives the loss of fine detail on distant backs.
	base *= 1.0 - smoothstep(90.0, 340.0, length(VERTEX)) * (0.20 - 0.12 * broad);
	base = mix(base, vec3(0.24, 0.26, 0.19), spots * 0.64);
	base *= clamp(1.0 + crystals, 0.24, 2.1) * mix(0.64, 1.0, dry);
	ALBEDO = mix(base, vec3(0.034, 0.039, 0.023), submerged);
	ROUGHNESS = mix(0.56, 0.91, dry);
	SPECULAR = specular;
#ifndef WATER_REFLECTION_PROXY
	if (vegetation_brush_enabled) {
		apply_vegetation_brush(rock_world.xz, ALBEDO, EMISSION);
	}
	if (terrain_brush_enabled) {
		apply_terrain_brush(rock_world, ALBEDO, EMISSION);
	}
#endif
}
