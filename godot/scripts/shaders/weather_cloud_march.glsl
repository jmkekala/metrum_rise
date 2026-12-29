#[compute]
#version 450

// SPDX-License-Identifier: GPL-3.0-or-later

// Volumetric cloud march, dispatched by weather_cloud_effect.gd in two modes.
//   View (mode 0): one texel per low-resolution screen pixel. Each frame marches with a fresh
//     jitter and blends into the reprojected history, so a few dozen steps converge to a smooth
//     cloud over a handful of frames.
//   Panorama (mode 1): the upper hemisphere around the camera in a disk that spends its texels
//     near the horizon (panorama_direction()), which the water samples for its cloud
//     reflections. Each invocation owns a 2x2 block and marches one texel of it a frame.
// Each texel stores the scattered light (rgb) and the transmittance (a).
//
// Where clouds stand comes from the same 2D weather map as their ground shadows
// (weather_clouds.gdshaderinc), so a shadow lies under its cloud. The 3D noise only shapes them.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

layout(set = 0, binding = 0, std140) uniform Params {
	mat4 inv_projection;
	// Camera-to-world rotation.
	mat4 camera_basis;
	// World direction to the previous frame's clip space, translation dropped: clouds are far
	// enough that the camera's own motion barely moves them on screen.
	mat4 previous_view_projection;
	// xyz: camera position. w: frame counter for the jitter sequence.
	vec4 camera_position;
	// xy: world X/Z offset (seeded origin minus drift). z: coverage. w: optical depth.
	vec4 clouds;
	// xyz: towards the sun. w: 1 by day, 0 by moonlight.
	vec4 sun;
	vec4 shade; // w: break around the sun after rain
	vec4 light;
	vec4 horizon; // w: low sun illumination of the high sheet
	// xy: target size. z: 1 if the history is usable. w: mode.
	vec4 target;
	// The high cloud layer. xy: world X/Z offset (its seeded origin minus its drift). z: cover.
	// w: rain intensity in [0, 1], which belongs to the main deck, packed here for room.
	vec4 high;
} params;

layout(set = 0, binding = 1) uniform sampler3D noise_texture;
layout(set = 0, binding = 2) uniform sampler2D shape_texture;
layout(set = 0, binding = 3) uniform sampler2D history_texture;
layout(rgba16f, set = 0, binding = 4) uniform restrict writeonly image2D output_image;

// Must match weather_clouds.gdshaderinc and weather_cloud_field.gdshaderinc.
const float CLOUD_BASE_M = 1500.0;
const float CLOUD_THICKNESS_M = 1400.0;
// One tile of the body noise: its coarsest Worley cells are 1 km across.
// The weather map shapes the broad domes and the detail tile
// erodes the edges into lobes of a few tens of metres. Both divide the 65536 m offset wrap.
const float BODY_TILE_M = 4096.0;
const float DETAIL_TILE_M = 512.0;
// Extinction per metre of a cloud at density 1 and optical depth 1. Real cumulus is around
// 0.05 per metre; this is lower so a cloud's edge reads soft rather than cut out.
const float EXTINCTION_PER_M = 0.03;
// Path through the layer that is marched at most, and the nearest base distance still marched.
// Further cloud is horizon haze only.
const float MAX_PATH_M = 14000.0;
const float MAX_BASE_DISTANCE_M = 45000.0;
const float HAZE_DISTANCE_M = 26000.0;
const float HISTORY_WEIGHT = 0.88;
// Must match WEATHER_CLOUD_PANORAMA_BIAS in weather_clouds.gdshaderinc.
const float PANORAMA_HORIZON_BIAS = 0.35;
// Mip of the weather map the march reads at least: 2^3.5 texels of 8 m, about 90 m.
const float PRESENCE_MIN_LOD = 3.5;

float remap(float value, float from_low, float from_high, float to_low, float to_high) {
	return to_low + (value - from_low) / (from_high - from_low) * (to_high - to_low);
}

#include "weather_cloud_map.glslinc"

// The 3D noise tiles every BODY_TILE_M along the world axes. Under a broken sky the weather map
// hides that, but a closed deck shows the noise everywhere, and its repeats lined up into rows
// that converge on the horizon. A smooth index field instead picks a random placement of the
// tile every few hundred metres, and each point blends the two placements it lies between
// (Quilez, "texture repetition", technique 3). The blend leans on the two reads' difference so
// the change follows the noise's own features instead of a straight seam.
const float SHUFFLE_CELL_M = 1100.0;
const float SHUFFLE_STEPS = 8.0;

float shuffle_hash(uint n) {
	n = (n ^ 61u) ^ (n >> 16u);
	n *= 9u;
	n ^= n >> 4u;
	n *= 0x27d4eb2du;
	n ^= n >> 15u;
	return float(n >> 8u) / 16777216.0;
}

// Smooth value noise in 0 to 1 with one lattice cell per SHUFFLE_CELL_M. Not periodic: its
// input is the drifting noise position, which the Rust drift wraps at 65536 m, and a jump
// there is one more placement change.
float shuffle_index(vec2 xz) {
	vec2 q = xz / SHUFFLE_CELL_M;
	uvec2 c = uvec2(ivec2(floor(q)) + ivec2(1 << 20));
	vec2 f = fract(q);
	f = f * f * (3.0 - 2.0 * f);
	float a = shuffle_hash(c.x * 0x8da6b343u ^ c.y * 0xd8163841u);
	float b = shuffle_hash((c.x + 1u) * 0x8da6b343u ^ c.y * 0xd8163841u);
	float d = shuffle_hash(c.x * 0x8da6b343u ^ (c.y + 1u) * 0xd8163841u);
	float e = shuffle_hash((c.x + 1u) * 0x8da6b343u ^ (c.y + 1u) * 0xd8163841u);
	return mix(mix(a, b, f.x), mix(d, e, f.x), f.y);
}

vec2 shuffle_offset(float index) {
	uint i = uint(index);
	return vec2(shuffle_hash(i * 2u + 1u), shuffle_hash(i * 2u + 2u));
}

// The 3D noise at `position / tile` with its xz placement shuffled. One read outside the blend
// bands. The difference term moves the blend by at most 0.1, so below 0.05 and above 0.95 the
// weight is exactly 0 or 1 and the other read is skipped.
vec4 shuffled_noise(vec3 position, float tile, float index) {
	float level = index * SHUFFLE_STEPS;
	float step_index = floor(level);
	float f = level - step_index;
	vec3 uvw = position / tile;
	if (f > 0.95) {
		return textureLod(noise_texture, uvw + vec3(shuffle_offset(step_index + 1.0), 0.0).xzy, 0.0);
	}
	vec4 a = textureLod(noise_texture, uvw + vec3(shuffle_offset(step_index), 0.0).xzy, 0.0);
	if (f < 0.05) {
		return a;
	}
	vec4 b = textureLod(noise_texture, uvw + vec3(shuffle_offset(step_index + 1.0), 0.0).xzy, 0.0);
	return mix(a, b, smoothstep(0.15, 0.85, f - 0.1 * (b.r - a.r)));
}

// The tallest fair cloud as a share of the slab: flat puffs in a nearly clear sky, about 700 m of
// cumulus in fair weather.
float fair_crown() {
	return mix(0.16, 0.52, smoothstep(0.0, 0.47, params.clouds.z));
}

// Cloud density at a point, 0 to 1. `detail` adds the erosion read; `gain` steepens the edge.
float cloud_density(vec3 p, float lod, bool detail, vec3 regional, float ceiling, float gain) {
	float height = (p.y - CLOUD_BASE_M) / CLOUD_THICKNESS_M;
	if (height <= 0.0 || height >= ceiling) {
		return 0.0;
	}
	// Blurred to a few hundred metres: the map's own fine lobes, extruded upwards, fluted every
	// flank into vertical streaks. The 3D noise supplies the detail instead.
	float presence = weather_presence(p.xz, max(lod, PRESENCE_MIN_LOD), regional);
	if (presence <= 0.01) {
		return 0.0;
	}
	// Low fair domes, a continuous stratiform core and deeper convective columns.
	// Keep the shadow map's horizontal support and the same vertical slab.
	float closed = smoothstep(0.8, 1.0, params.clouds.z);
	float storm = smoothstep(2.5, 4.0, params.clouds.w);
	// Round-shouldered, so a small cloud is a low dome rather than a spike.
	float crown = mix(0.08, fair_crown(), presence * (2.0 - presence));
	float top = mix(crown, mix(0.54, 1.0, storm) * (0.65 + 0.35 * presence), closed);
	if (height >= top) {
		return 0.0;
	}
	float dome = sqrt(max(0.0, 1.0 - height * height / (top * top)));
	float local = presence * dome;
	// Fair cloud condenses at one height: near the base the weather map alone nearly fills the
	// column, so its floor is flat and as wide as its ground shadow, and higher up only the
	// noise's peaks stand. Asking the noise for all of it left upright scraps with no base.
	float carve = 0.7 + 0.65 * smoothstep(0.0, 0.42, height);
	// The noise adds at most 0.9, so a point it cannot fill skips its reads.
	if (closed <= 0.0 && 0.9 + local <= carve) {
		return 0.0;
	}
	vec3 noise_position = vec3(p.x + params.clouds.x, p.y, p.z + params.clouds.y);
	float index = shuffle_index(noise_position.xz);
	vec4 body = shuffled_noise(noise_position, BODY_TILE_M, index);
	float worley = body.g * 0.625 + body.b * 0.25 + body.a * 0.125;
	// Stretched to the full range: the raw remap spans only 0.70 to 0.96 (5th to 95th
	// percentile of the baked texture), which the coverage threshold never carved.
	float shape = clamp(remap(remap(body.r, worley - 1.0, 1.0, 0.0, 1.0), 0.70, 0.96, 0.0, 1.0),
		0.0, 1.0);
	// Lift thin regions of the base. Broad folds expose brighter upper layers,
	// with hanging lobes below the storm shelf. Erosion cannot pierce the core.
	float fold = smoothstep(0.24, 0.76, 0.6 * index + 0.4 * regional.x);
	float base = (1.0 - shape) * mix(0.02, 0.17, closed)
		+ closed * (1.0 - fold) * mix(0.15, 0.32, storm);
	float rise = smoothstep(base, base + mix(0.045, 0.13, closed), height);
	float broken = max(0.9 * shape + local - carve, 0.0);
	float layer = local * (0.32 + 0.68 * shape);
	// Where the map barely holds cloud, a lone noise peak is a thin wisp, not a solid white scrap,
	// and so are the few small clouds of a nearly clear sky.
	broken *= smoothstep(0.0, 0.5, presence)
		* mix(0.1, 1.0, smoothstep(0.05, 0.35, params.clouds.z));
	float density = mix(broken, layer, closed);
	// The steepening comes after the erosion, which needs the soft edge to bite into.
	if (density <= 0.0 || !detail || closed >= 1.0) {
		return min(density * gain, 1.0) * rise;
	}
	vec4 fine = shuffled_noise(noise_position, DETAIL_TILE_M, index);
	float erosion = clamp(remap(fine.g * 0.625 + fine.b * 0.25 + fine.a * 0.125, 0.50, 0.88,
		0.0, 1.0), 0.0, 1.0);
	// Wispy at the base, billowy at the top.
	erosion = mix(erosion, 1.0 - erosion, clamp(height * 8.0, 0.0, 1.0));
	density = max(remap(density, erosion * 0.6 * (1.0 - closed), 1.0, 0.0, 1.0), 0.0);
	return min(density * gain, 1.0) * rise;
}

float henyey_greenstein(float cos_angle, float g) {
	float g2 = g * g;
	return (1.0 - g2) / (4.0 * 3.14159265 * pow(1.0 + g2 - 2.0 * g * cos_angle, 1.5));
}

// Phase relative to isotropic. Each successive scatter broadens both lobes.
float cloud_phase(float mu, float scale) {
	return 12.5663706 * mix(henyey_greenstein(mu, -0.24 * scale),
		henyey_greenstein(mu, 0.72 * scale), 0.78);
}

// Optical depth from `p` towards the sun, read from the body noise only. Its `gain`
// is lower than the view's: a low sun's path runs along the flat base, and at full density that
// was opaque to every scattering order, which left the undersides a flat grey.
float sun_optical_depth(vec3 p, vec3 sun, float lod, vec3 regional, float ceiling,
		float gain) {
	float depth = 0.0;
	float previous = 0.0;
	const float DISTANCES[6] = float[](40.0, 110.0, 220.0, 380.0, 620.0, 1000.0);
	for (int i = 0; i < 6; i++) {
		float d = DISTANCES[i];
		depth += cloud_density(p + sun * d, lod, false, regional, ceiling, gain) * (d - previous);
		previous = d;
	}
	return depth;
}

float interleaved_gradient_noise(vec2 pixel, float frame) {
	pixel += 5.588238 * mod(frame, 64.0);
	return fract(52.9829189 * fract(dot(pixel, vec2(0.06711056, 0.00583715))));
}

// Scattered light and transmittance along `eye` from `origin`.
vec4 march(vec3 origin, vec3 eye, int steps, float jitter, bool detail) {
	vec3 haze_colour = params.horizon.rgb;
	float coverage = params.clouds.z;
	float deck = smoothstep(0.8, 1.0, coverage);
	if (eye.y <= 0.002 || coverage <= 0.0 || origin.y >= CLOUD_BASE_M) {
		return vec4(0.0, 0.0, 0.0, 1.0);
	}
	float enter_m = max((CLOUD_BASE_M - origin.y) / eye.y, 0.0);
	float exit_m = (CLOUD_BASE_M + CLOUD_THICKNESS_M - origin.y) / eye.y;
	// Below the resolved slab, project its distant edge on the same
	// drifting regional field. Blend out before the actual march takes over.
	vec4 distant = vec4(0.0, 0.0, 0.0, 1.0);
	if (deck > 0.0 && eye.y < 0.25) {
		float field = weather_region(origin.xz + eye.xz * 21000.0).x;
		float fold = smoothstep(0.33, 0.67, field);
		float edge = mix(0.115, 0.032, fold);
		float shelf = smoothstep(0.0, edge, eye.y);
		float value = mix(1.0, mix(0.90, 0.24, params.high.w), shelf);
		value *= 1.0 - shelf * fold * 0.36;
		float veil = deck * smoothstep(0.002, 0.025, eye.y);
		distant = vec4(haze_colour * value * veil, 1.0 - veil);
	}
	float fade = smoothstep(0.0, mix(0.22, 0.25, deck), eye.y)
		* (1.0 - smoothstep(12000.0, MAX_BASE_DISTANCE_M, enter_m));
	if (fade <= 0.0) {
		return distant;
	}
	exit_m = min(exit_m, enter_m + MAX_PATH_M);
	// As the fine erosion fades out, the broad closed volumes need fewer
	// samples. Vary the spacing continuously so a transition never snaps
	// the entire ray to a different grid. Keep all six light samples.
	float sample_count = float(steps) * (1.0 - 0.25 * deck);
	float step_m = (exit_m - enter_m) / sample_count;
	float lod = log2(max(step_m / SHAPE_TEXEL_M, 1.0));
	bool fine = detail && enter_m < 18000.0;

	vec3 sun = normalize(params.sun.xyz);
	float cos_angle = dot(eye, sun);
	vec3 phase = vec3(cloud_phase(cos_angle, 1.0), 0.5 * cloud_phase(cos_angle, 0.5),
		0.25 * cloud_phase(cos_angle, 0.25));
	// Both top profiles are monotone in presence. At presence one they
	// bound all columns, so no higher sample can contribute. Retain the
	// original step spacing, jitter and LOD below this bound.
	float ceiling = mix(fair_crown(), mix(0.54, 1.0, smoothstep(2.5, 4.0, params.clouds.w)), deck);
	float gain = mix(2.6, 1.0, deck);
	float sun_gain = mix(1.4, 1.0, deck);
	float sigma_scale = EXTINCTION_PER_M * params.clouds.w;
	// A closed deck is lit from above, so it greys and a storm darkens.
	vec3 neutral = vec3(dot(params.shade.rgb, vec3(0.2126, 0.7152, 0.0722)));
	// Rain clouds are darker still: water-laden, they absorb as well as scatter.
	vec3 ambient = mix(params.shade.rgb, neutral, deck * 0.6)
		* mix(1.0, 0.24, smoothstep(2.5, 4.0, params.clouds.w))
		* mix(1.0, 0.65, params.high.w);
	vec3 sun_light = max(params.light.rgb - params.shade.rgb, vec3(0.0)) * 1.65
		* mix(1.0, 0.08, deck) * params.sun.w;
	// At grazing angles a wet column screens the direct beam even in
	// shallow folds where the finite light march can miss the next roll.
	sun_light *= 1.0 - 0.88 * params.high.w * (1.0 - smoothstep(0.20, 0.55, sun.y));

	// Lambertian ground return under the column, screened by the deck.
	vec3 ground = (ambient + sun_light * max(sun.y, 0.0) * (1.0 - coverage))
		* vec3(0.13, 0.15, 0.10);
	float transmittance = 1.0;
	vec3 scattered = vec3(0.0);
	float weighted_distance = 0.0;
	float weight = 0.0;
	for (int i = 0; i < int(ceil(sample_count)); i++) {
		float span = min(1.0, sample_count - float(i));
		float t = enter_m + (float(i) + jitter * span) * step_m;
		vec3 p = origin + eye * t;
		if (p.y >= CLOUD_BASE_M + CLOUD_THICKNESS_M * ceiling) {
			break;
		}
		vec3 regional = weather_region(p.xz);
		float density = cloud_density(p, lod, fine, regional, ceiling, gain);
		if (density <= 0.0) {
			continue;
		}
		float sigma = density * sigma_scale;
		float height = (p.y - CLOUD_BASE_M) / CLOUD_THICKNESS_M;
		float sky_weight = smoothstep(0.0, 0.75 - 0.23 * deck, height);
		vec3 luminance = mix(ground + ambient * mix(0.29, 0.04, params.high.w), ambient, sky_weight);
		// By moonlight sun_light is zero, so its six density samples are skipped; the branch is
		// the same for every texel.
		if (params.sun.w > 0.0) {
			float light_depth = sun_optical_depth(p, sun, lod, regional, ceiling, sun_gain)
				* sigma_scale;
			// Three scattering orders reuse one optical path, halving extinction per order.
			vec3 transmission = exp(-light_depth * vec3(1.0, 0.5, 0.25));
			// Light scattered many times diffuses through, falling with depth rather than
			// exponentially, and has lost its direction. It fills the shaded side with the sun's
			// colour; a closed deck has its own balance.
			float diffused = 0.6 * (1.0 - deck) * (1.0 - transmission.z) / (1.0 + 0.3 * light_depth);
			luminance += sun_light * (dot(phase, transmission) + diffused);
		}
		float step_transmittance = exp(-sigma * step_m * span);
		// Energy-conserving integration of the luminance over the step.
		scattered += transmittance * luminance * (1.0 - step_transmittance);
		weighted_distance += transmittance * (1.0 - step_transmittance) * t;
		weight += transmittance * (1.0 - step_transmittance);
		transmittance *= step_transmittance;
		if (transmittance < 0.01) {
			break;
		}
	}
	float opacity = 1.0 - transmittance;
	float distance_m = weight > 0.0 ? weighted_distance / weight : enter_m;
	float haze = 1.0 - exp(-distance_m / HAZE_DISTANCE_M);
	scattered = mix(scattered, haze_colour * opacity, haze * mix(1.0, 0.22, params.high.w));
	// Fade premultiplied scatter and opacity together for the view and panorama.
	return mix(distant, vec4(scattered, transmittance), fade);
}

// Cirrus: a thin sheet of ice cloud far above the main layer, drawn as one translucent surface
// rather than marched. A broad veil, isotropic and blurred so it has no edge of its own, says
// where the ice is; fibres a few kilometres long and a couple of hundred metres apart texture it.
// Only the fibres are stretched: a stretched patch cut by a threshold is a bright head with a
// tail, and perspective fans a sky of them out like comets. The fibres run along the world
// diagonal (x + z), near the prevailing high wind; a diagonal keeps every lookup period a divisor
// of the 65536 m offset wrap, so the drift wraps seamlessly, where turning them with the wind
// would sweep the far sky faster than any wind. The veil read's regional field bends them.
const float HIGH_CLOUD_ALTITUDE_M = 8000.0;
const float HIGH_CLOUD_MAX_OPACITY = 0.55;
const float HIGH_VEIL_PERIOD_M = 65536.0;
// Mip of the veil read at least: 2^5 texels of 64 m, about 2 km.
const float HIGH_VEIL_MIN_LOD = 5.0;
const vec2 HIGH_FIBRE_PERIOD_M = vec2(32768.0, 4096.0);
// How far across themselves the fibres swing.
const float HIGH_FIBRE_BEND_M = 3000.0;

// Light from the high sheet along `eye` in rgb and its opacity in a.
vec4 high_clouds(vec3 origin, vec3 eye, bool panorama) {
	float cover = params.high.z;
	float fade = smoothstep(0.01, 0.12, eye.y)
		* (1.0 - smoothstep(6500.0, HIGH_CLOUD_ALTITUDE_M, params.camera_position.y));
	if (cover <= 0.0 || fade <= 0.0 || origin.y >= HIGH_CLOUD_ALTITUDE_M) {
		return vec4(0.0);
	}
	float t = (HIGH_CLOUD_ALTITUDE_M - origin.y) / eye.y;
	vec2 p = origin.xz + eye.xz * t + params.high.xy;
	// Along and across the diagonal, unnormalized so both stay whole multiples of the wrap.
	vec2 q = vec2(p.x + p.y, p.y - p.x);
	// A quarter-resolution texel spans about 0.2 degrees, a panorama texel 0.26 at the horizon to
	// 0.55 overhead; both widen along a grazing ray.
	float footprint_m = t * (panorama ? 0.007 : 0.0035) / max(eye.y, 0.05);
	float veil_lod = max(log2(max(footprint_m / (HIGH_VEIL_PERIOD_M / 1024.0), 1.0)), HIGH_VEIL_MIN_LOD);
	float fibre_lod = log2(max(footprint_m / (HIGH_FIBRE_PERIOD_M.y / 1024.0), 1.0));
	vec4 broad = textureLod(shape_texture, q / HIGH_VEIL_PERIOD_M + vec2(0.17, 0.43), veil_lod);
	q.y += (broad.b - 0.5) * HIGH_FIBRE_BEND_M;
	vec2 fine = textureLod(shape_texture, q / HIGH_FIBRE_PERIOD_M + vec2(0.61, 0.29), fibre_lod).rg;
	// Fibres the pixel cannot resolve fade to their mean rather than to noise.
	float fibre = mix(fine.x * 0.6 + fine.y * 0.4, 0.52, smoothstep(5.0, 8.0, fibre_lod));
	fibre = smoothstep(0.36, 0.72, fibre);
	// A wide ramp, so the veil thins out over kilometres instead of ending at a front.
	float threshold = mix(0.64, 0.22, cover);
	float veil = smoothstep(threshold, threshold + 0.42, broad.r);
	// Thin ice shows only as fibres; where it thickens, a haze joins them.
	float density = veil * mix(fibre, 1.0, 0.35 * veil);
	float opacity = density * HIGH_CLOUD_MAX_OPACITY * fade;
	if (opacity <= 0.0) {
		return vec4(0.0);
	}
	// Thin ice cloud is mostly sunlit, with a strong forward glow near the sun; by moonlight
	// it takes the dim night palette.
	vec3 sun = normalize(params.sun.xyz);
	float forward = henyey_greenstein(dot(eye, sun), 0.7) * 4.0 * 3.14159265;
	vec3 colour = mix(params.shade.rgb, params.light.rgb, 0.75)
		* (1.0 + 0.25 * min(forward, 6.0) * params.sun.w);
	float haze = 1.0 - exp(-t / (HAZE_DISTANCE_M * 2.0));
	colour = mix(colour, params.horizon.rgb, haze);
	// Sunlight reaching the ice above the aerosol layer survives longer
	// than the surface beam. The same fibres and lighting enter the lake.
	// Only the ice near the sun burns; across the sky it is a muted rose, and the thin parts
	// keep the sky's own light rather than tinting it.
	float near_sun = smoothstep(0.70, 1.0, dot(eye, sun));
	vec3 ice = mix(vec3(0.40, 0.23, 0.25), vec3(2.2, 0.62, 0.14), near_sun);
	colour = mix(colour, ice * mix(1.1, 0.45, density), params.horizon.w * 0.8);
	return vec4(colour, opacity);
}

// The panorama disk: azimuth around the centre, and radius r = (1 - t)(1 - b t) for the elevation
// t in quarter turns (1 at the zenith) and b = PANORAMA_HORIZON_BIAS. Water seen from a city
// camera mirrors low skies, where clouds stand far off and squashed, so the radius changes
// 1 + b times as fast per degree at the horizon as a linear disk and 1 - b times overhead. At
// 512 texels that is about 3.8 texels per degree of elevation at the horizon and 1.9 overhead.
// The water inverts this in weather_cloud_reflected(). Texels beyond the rim take the horizon,
// so filtering across the rim blends into it rather than into empty sky.
vec3 panorama_direction(vec2 uv) {
	vec2 d = uv * 2.0 - 1.0;
	float len = length(d);
	float r = min(len, 1.0);
	float b = PANORAMA_HORIZON_BIAS;
	float t = ((1.0 + b) - sqrt((1.0 + b) * (1.0 + b) - 4.0 * b * (1.0 - r))) / (2.0 * b);
	float elevation = t * 1.5707963;
	vec2 azimuth = len > 1e-6 ? d / len : vec2(1.0, 0.0);
	return vec3(azimuth * cos(elevation), sin(elevation)).xzy;
}

// The cloud light and transmittance of one texel, blended into its history.
vec4 cloud_texel(ivec2 pixel, ivec2 size, bool panorama) {
	vec2 uv = (vec2(pixel) + 0.5) / vec2(size);
	// The water's filter reads at most two texels past the rim; further corners are never seen.
	if (panorama && length(uv * 2.0 - 1.0) > 1.0 + 6.0 / float(size.x)) {
		return vec4(0.0, 0.0, 0.0, 1.0);
	}
	float jitter = interleaved_gradient_noise(vec2(pixel), params.camera_position.w);
	vec3 eye;
	vec3 origin = params.camera_position.xyz;
	// An orthographic projection is affine: its inverse leaves w alone.
	bool orthographic = abs(params.inv_projection[2][3]) < 1e-9;
	if (panorama) {
		eye = panorama_direction(uv);
	} else {
		// The camera projection the compositor hands over already flips y for the render target,
		// so image rows map straight onto clip-space y. The ray runs from the near plane
		// (reversed Z: 1) through a deeper point, so an orthographic camera's rays stay parallel,
		// each from its own pixel; a perspective camera's all start at the camera.
		vec4 near = params.inv_projection * vec4(uv * 2.0 - 1.0, 1.0, 1.0);
		vec4 deeper = params.inv_projection * vec4(uv * 2.0 - 1.0, 0.5, 1.0);
		vec3 near_view = near.xyz / near.w;
		eye = normalize(mat3(params.camera_basis) * (deeper.xyz / deeper.w - near_view));
		origin += mat3(params.camera_basis) * near_view;
	}
	vec4 current = march(origin, eye, panorama ? 24 : 48, jitter, !panorama);
	// Fade each sky-only layer before crossing it. Use camera altitude, not the
	// per-pixel orthographic ray origin, to keep visibility uniform across the view.
	float low_visibility = 1.0 - smoothstep(1200.0, CLOUD_BASE_M, params.camera_position.y);
	current = mix(vec4(0.0, 0.0, 0.0, 1.0), current, low_visibility);
	// The main layer lies in front of the high one.
	vec4 high = high_clouds(origin, eye, panorama);
	current.rgb += current.a * high.rgb * high.a;
	current.a *= 1.0 - high.a;
	// Thin both layers towards the disk in the view and the water panorama.
	float gap = params.shade.w * params.sun.w * smoothstep(0.965, 0.999, dot(eye, params.sun.xyz));
	current = mix(current, vec4(0.0, 0.0, 0.0, 1.0), gap);

	vec2 history_uv = uv;
	bool history_valid = params.target.z > 0.5;
	// Rotation-only reprojection projects a direction, which an orthographic camera cannot: its
	// history is read at the same pixel, as the clouds are far enough to barely move under it.
	if (!panorama && history_valid && !orthographic) {
		vec4 clip = params.previous_view_projection * vec4(eye, 0.0);
		history_valid = clip.w > 0.0;
		history_uv = clip.xy / clip.w * 0.5 + 0.5;
		history_valid = history_valid && all(greaterThanEqual(history_uv, vec2(0.0)))
			&& all(lessThanEqual(history_uv, vec2(1.0)));
	}
	if (history_valid) {
		vec4 history = textureLod(history_texture, history_uv, 0.0);
		current = mix(current, history, HISTORY_WEIGHT);
	}
	return current;
}

void main() {
	ivec2 size = ivec2(params.target.xy);
	if (params.target.w < 0.5) {
		ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
		if (all(lessThan(pixel, size))) {
			imageStore(output_image, pixel, cloud_texel(pixel, size, false));
		}
		return;
	}
	// The reflected clouds change slowly and the water's ripples hide fine detail, so each
	// invocation owns a 2x2 block, marches one texel of it a frame in a four-frame cycle and
	// carries the other three from its history. Every block marches the same corner, so the
	// marched texels interleave evenly and no block edge shows when the clouds drift.
	ivec2 base = ivec2(gl_GlobalInvocationID.xy) * 2;
	if (any(greaterThanEqual(base, size))) {
		return;
	}
	if (params.target.z < 0.5) {
		for (int i = 0; i < 4; i++) {
			ivec2 pixel = base + ivec2(i & 1, i >> 1);
			imageStore(output_image, pixel, cloud_texel(pixel, size, true));
		}
		return;
	}
	int phase = int(mod(params.camera_position.w, 4.0));
	for (int i = 0; i < 4; i++) {
		ivec2 pixel = base + ivec2(i & 1, i >> 1);
		if (i != phase) {
			imageStore(output_image, pixel, texelFetch(history_texture, pixel, 0));
		}
	}
	ivec2 marched = base + ivec2(phase & 1, phase >> 1);
	imageStore(output_image, marched, cloud_texel(marched, size, true));
}
