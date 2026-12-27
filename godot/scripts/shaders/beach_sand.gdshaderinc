// SPDX-License-Identifier: GPL-3.0-or-later

// The sand of a painted beach (VEG-58): dry, damp and soaked bands by the height over the water
// beside it, sand under the shallows, dents that take the sun, and tone at several scales. All of
// it comes from world-space noise on lattices turned against each other, so nothing repeats.
// Needs ground_grass.gdshaderinc (noise2d, hash12, hash22) and water_contour.gdshaderinc.

struct BeachSand {
	vec3 albedo;
	// The slope of the dents, down the world x and z axes, for the caller's normal.
	vec2 tilt;
	float roughness;
	float specular;
	// How far the surface is a wet film that mirrors the sky.
	float film;
};

// Dry sand after Valkeinen beach in Kuopio: a muted, slightly pink grey-beige. The ground's sun
// term multiplies by the albedo twice (terrain_surface light()), so these lie above the measured
// reflectance.
const vec3 BEACH_DRY = vec3(0.520, 0.464, 0.418);
const vec3 BEACH_DRY_WARM = vec3(0.530, 0.460, 0.400);
// Wet sand is darker and a little warmer, by the photographs' wet to dry ratio of 0.5 to 0.8.
const vec3 BEACH_DAMP = vec3(0.74, 0.72, 0.69);
const vec3 BEACH_SOAKED = vec3(0.57, 0.55, 0.51);
// The bed darkens with depth and fades out to the lake's own bed.
const vec2 BEACH_BED_FADE_M = vec2(0.60, 3.20);
// The dents go as a pixel grows towards their size, before they can shimmer.
const vec2 BEACH_DENT_FADE_PIXEL_M = vec2(0.030, 0.100);
// The share of light the dents take from the sand once they are too small to draw.
const float BEACH_DENT_MEAN = 0.96;

// x: the water's depth over the ground, negative on dry ground, as terrain_bed_depth has it.
// y: how surely the water's level is known, 1 beside wet samples and fading to 0 two cells
// from the last, so a band above the waterline ends in no lattice edge.
vec2 beach_waterline(vec2 water_uv, float ground_y) {
	vec2 size = max(watermap_texture_size, vec2(1.0));
	vec2 at = water_uv * size - 0.5;
	vec2 f = fract(at);
	ivec2 first = ivec2(floor(at));
	ivec2 to_height = ivec2(round(inner_sample_offset_texels - watermap_inner_sample_offset_texels));
	ivec2 water_last = ivec2(size) - ivec2(1);
	ivec2 height_last = textureSize(heightmap, 0) - ivec2(1);
	float level = 0.0;
	float wet = 0.0;
	float near = 0.0;
	// The 4 x 4 samples about the point, each weighed by a round bump two cells wide: the sum over
	// the wet ones falls off along the shore's own line, not the lattice's.
	for (int tap = 0; tap < 16; tap++) {
		ivec2 step_to = ivec2(tap % 4, tap / 4) - ivec2(1);
		ivec2 texel = clamp(first + step_to, ivec2(0), water_last);
		float depth = texelFetch(watermap, texel, 0).r;
		if (depth > 0.001) {
			level += texelFetch(heightmap, clamp(texel + to_height, ivec2(0), height_last), 0).r + depth;
			wet += 1.0;
			vec2 away = vec2(step_to) - f;
			float bump = max(1.0 - 0.25 * dot(away, away), 0.0);
			near += bump * bump;
		}
	}
	if (wet <= 0.0) {
		return vec2(-1000.0, 0.0);
	}
	return vec2(min(level / wet - ground_y, textureLod(watermap, water_uv, 0.0).r), min(near * 0.25, 1.0));
}

// Value noise with its slope: xy the derivative over p, z the value less a half.
vec3 beach_noise_slope(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	float a = hash12(i);
	float b = hash12(i + vec2(1.0, 0.0));
	float c = hash12(i + vec2(0.0, 1.0));
	float d = hash12(i + vec2(1.0, 1.0));
	vec2 u = f * f * (3.0 - 2.0 * f);
	vec2 du = 6.0 * f * (1.0 - f);
	float cross_term = a - b - c + d;
	return vec3(du * (vec2(b - a, c - a) + cross_term * u.yx),
		a + (b - a) * u.x + (c - a) * u.y + cross_term * u.x * u.y - 0.5);
}

// Trodden sand: overlapping shallow hollows, one a cell of `cell_m`, each pressed out its own way
// and up to `depth_m` deep. The slope in xy and the height in z, metres. Two hashes for each of
// the four cells in reach, as much as two noise reads.
vec3 beach_hollows(vec2 xz, float cell_m, float depth_m) {
	vec2 p = xz / cell_m;
	vec2 first = floor(p - 0.5);
	vec3 hollows = vec3(0.0);
	for (int corner = 0; corner < 4; corner++) {
		vec2 cell = first + vec2(float(corner % 2), float(corner / 2));
		vec2 place = hash22(cell);
		float odd = fract(place.x * 7.31 + place.y * 3.7);
		vec2 to = p - (cell + 0.5 + (place - 0.5) * 0.5);
		vec2 along = normalize(vec2(odd * 2.0 - 1.0, 1.0 - abs(odd * 2.0 - 1.0)));
		vec2 squeezed = to + 0.6 * dot(to, along) * along;
		// 0.74 cells is as far as a hollow outside the four can reach.
		float inside = max(1.0 - dot(squeezed, squeezed) / (0.74 * 0.74), 0.0);
		float depth = depth_m * mix(0.35, 1.0, odd);
		// A bowl with a low rim pushed up round it.
		hollows.z -= depth * inside * inside * (1.5 * inside - 0.5);
		hollows.xy += depth * inside * (4.5 * inside - 1.0) * 2.0 / (0.74 * 0.74 * cell_m)
			* (squeezed + 0.6 * dot(squeezed, along) * along);
	}
	return hollows;
}

// `line` is beach_waterline's; `pixel_m` the ground a pixel covers, taken by the caller outside
// any branch. The work of twelve noise reads near the camera, four past the grains and dents.
BeachSand beach_sand(vec2 xz, vec2 line, float pixel_m) {
	BeachSand sand;
	const mat2 TURN_A = mat2(vec2(0.80, 0.60), vec2(-0.60, 0.80));
	const mat2 TURN_B = mat2(vec2(0.28, 0.96), vec2(-0.96, 0.28));
	float broad = noise2d(TURN_B * xz * 0.043 + vec2(11.0, 3.0));
	float mid = noise2d(TURN_A * xz * 0.24 + vec2(7.0, 31.0));
	float fine = noise2d(TURN_B * xz * 1.7);
	float patches = noise2d(TURN_A * xz * 0.105 + vec2(19.0, 47.0));
	vec3 color = mix(BEACH_DRY, BEACH_DRY_WARM, 0.5 * broad + 0.5 * mid);
	color *= 1.0 + 0.15 * (broad - 0.5) + 0.17 * (mid - 0.5) + 0.11 * (fine - 0.5);

	// Moisture stands in broad patches, and what dried longest is bleached.
	float moist = smoothstep(0.44, 0.66, 0.6 * patches + 0.3 * mid + 0.1 * fine);
	float bleached = smoothstep(0.46, 0.70, 0.6 * (1.0 - patches) + 0.4 * broad);
	color *= mix(vec3(1.0), vec3(0.78, 0.77, 0.75), moist) * (1.0 + 0.07 * bleached);

	// The bands' edges wander as the last waves left them.
	float above = -line.x + 0.30 * (mid - 0.5) + 0.10 * (fine - 0.5);
	float known = smoothstep(0.0, 0.40, line.y + 0.16 * (mid - 0.5));
	float damp = known * (1.0 - smoothstep(0.30, 0.90, above));
	float soaked = known * (1.0 - smoothstep(0.08, 0.38, above));
	// Two faint broken lines where higher water stood.
	vec2 stood = (vec2(above) - vec2(0.50, 0.86)) / vec2(0.022, 0.030);
	vec2 lines = exp(-stood * stood) * smoothstep(vec2(0.35), vec2(0.62), vec2(fine, mid));
	color *= 1.0 - 0.16 * known * max(lines.x, lines.y) * (1.0 - smoothstep(0.05, 0.25, pixel_m));

	// Grains at the pixel's own size: two octaves handed over as the camera moves, so they stay
	// sharp close by, down to 6 mm, and never fall below a pixel.
	float grains_near = 1.0 - smoothstep(0.012, 0.050, pixel_m);
	if (grains_near > 0.0) {
		float octave = clamp(-log2(max(pixel_m, 0.0001) * 1.2), 4.5, 7.4);
		float finer = fract(octave);
		float per_m = exp2(floor(octave));
		float grain = mix(noise2d(TURN_A * xz * per_m) - 0.5, noise2d(TURN_B * xz * per_m * 2.0) - 0.5, finer)
			/ sqrt(1.0 - 2.0 * finer * (1.0 - finer));
		color *= 1.0 + grains_near * (1.0 - 0.6 * soaked)
			* (0.16 * grain - 0.05 * smoothstep(0.22, 0.36, -grain));
	}

	// Feet, wind and rain leave dry sand uneven, more in some parts than others; the waves
	// smooth the wet strip.
	sand.tilt = vec2(0.0);
	float trodden = smoothstep(0.30, 0.62, mix(mid, broad, 0.35));
	float worn = (1.0 - damp) * (1.0 - 0.20 * moist) * mix(0.40, 1.0, trodden);
	float dents_near = 1.0 - smoothstep(BEACH_DENT_FADE_PIXEL_M.x, BEACH_DENT_FADE_PIXEL_M.y, pixel_m);
	color *= mix(1.0, BEACH_DENT_MEAN, worn * (1.0 - dents_near));
	if (worn * dents_near > 0.0) {
		// Bent by the broader tones, so the hollows keep no lattice direction.
		vec2 bent = xz + 0.5 * vec2(mid, broad) + vec2(0.10, -0.10) * fine;
		vec3 steps = beach_hollows(TURN_A * bent, 0.62, 0.050);
		vec3 scuffs = beach_hollows(TURN_B * bent, 0.31, 0.028);
		vec3 crumbs = beach_noise_slope(TURN_B * bent / 0.13) * vec3(vec2(0.018 / 0.13), 0.018);
		// Clods a few centimetres wide, for the eye close by.
		if (grains_near > 0.0) {
			crumbs += beach_noise_slope(TURN_B * bent / 0.045 + vec2(3.0, 17.0))
				* vec3(vec2(0.0085 / 0.045), 0.0085) * grains_near;
		}
		// Low wind ripples where fewer feet go, their crests bent and broken.
		float crest = TAU / 0.16 * ((TURN_B * bent).x + 2.2 * mid + 0.25 * fine);
		float blown = 0.006 * (1.0 - smoothstep(0.20, 0.75, trodden));
		float ripple = cos(crest) * TAU / 0.16 * blown;
		// Slopes turned back from each lattice to the world.
		vec2 slope = steps.xy * TURN_A + (scuffs.xy + crumbs.xy + vec2(ripple, 0.0)) * TURN_B;
		float strength = worn * dents_near;
		sand.tilt = -slope * strength;
		// A hollow sees less sky than a rim, the less the deeper it is for its width; all the relief
		// there is under a cloud.
		float open = 3.4 * steps.z + 5.5 * scuffs.z + 6.0 * crumbs.z + 9.0 * blown * sin(crest);
		color *= clamp(1.0 + open * strength, 0.68, 1.10);
	}

	color *= mix(vec3(1.0), BEACH_DAMP, damp);
	color *= mix(vec3(1.0), BEACH_SOAKED / BEACH_DAMP, soaked);
	// Silt gathers in patches on the bed, more of it deeper.
	float bed = smoothstep(BEACH_BED_FADE_M.x, BEACH_BED_FADE_M.y, line.x + 0.5 * (mid - 0.5) * smoothstep(0.1, 0.5, line.x));
	sand.albedo = mix(color, LAKE_BED_COLOR, bed);
	sand.film = 0.18 * soaked * step(line.x, 0.0);
	sand.roughness = mix(mix(0.97, 0.86, damp), 0.38, soaked);
	sand.specular = mix(0.08, 0.35, soaked);
	return sand;
}
