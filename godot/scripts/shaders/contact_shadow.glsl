#[versions]

distance = "#define PASS_DISTANCE";
shade = "#define PASS_SHADE";
soften = "#define PASS_SOFTEN";
lay = "#define PASS_LAY";

#[compute]
#version 450

#VERSION_DEFINES

// SPDX-License-Identifier: GPL-3.0-or-later

// Contact shadow where things meet (contact_shadow_effect.gd), from the depth buffer alone. Four
// passes: the distances at half the size, the share of each point's sky its surroundings shut off,
// that share softened over its 4 x 4 of turns, and the laying of it over the lit frame. Each point's
// brightness goes with it: by a pixel's own, the bright grains of a dark pavement stood out.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

// PASS_DISTANCE: the depth buffer. PASS_SHADE: the distances. After: the open
// share, the distance and the brightness.
layout(set = 0, binding = 0) uniform sampler2D source;
#if defined(PASS_DISTANCE)
layout(r32f, set = 0, binding = 1) uniform restrict writeonly image2D target;
#elif defined(PASS_LAY)
layout(rgba16f, set = 0, binding = 1) uniform restrict image2D target;
layout(set = 0, binding = 2) uniform sampler2D depth_texture;
#else
layout(rgba16f, set = 0, binding = 1) uniform restrict writeonly image2D target;
#endif
#if defined(PASS_SHADE)
layout(set = 0, binding = 2) uniform sampler2D color_texture;
#endif

layout(push_constant, std430) uniform Params {
	// View x and y at 1 m of depth: the pixel in [-1, 1] times xy, plus zw.
	vec4 ray;
	// xy: the target's size in pixels. zw: one over it.
	vec4 size;
	// 1 / distance = x * depth + y. zw: the distances over which the shadow fades out, metres.
	vec4 depth;
	// Reach in metres, strength, power, and the pixels of a metre at 1 m.
	vec4 shade;
	// The share a dark and a bright pixel take of it, and the brightness of either.
	vec4 share;
	// xyz: up in view space. w: the share a face that does not look up takes.
	vec4 up;
} params;

const int TAPS = 12;
// A turn between taps that never repeats: the golden angle.
const float TURN = 2.3999632;
// How far above its surface a point has to see something, as the sine of the angle: under it a
// flat surface shades itself.
const float LEVEL = 0.06;

vec3 view_at(vec2 pixel, float distance_m) {
	vec2 at = (pixel + 0.5) * params.size.zw * 2.0 - 1.0;
	return vec3(at * params.ray.xy + params.ray.zw, -1.0) * distance_m;
}

float distance_of(float depth) {
	return 1.0 / (params.depth.x * depth + params.depth.y);
}

#if defined(PASS_SHADE)
// The share of `pixel`'s sky left open.
float open_share(ivec2 pixel, float distance_m) {
	ivec2 last = ivec2(params.size.xy) - 1;
	vec2 middle = vec2(pixel);
	float left = texelFetch(source, max(pixel - ivec2(1, 0), ivec2(0)), 0).r;
	float right = texelFetch(source, min(pixel + ivec2(1, 0), last), 0).r;
	float above = texelFetch(source, max(pixel - ivec2(0, 1), ivec2(0)), 0).r;
	float below = texelFetch(source, min(pixel + ivec2(0, 1), last), 0).r;
	vec3 at = view_at(middle, distance_m);
	// The face's normal from the nearer neighbour of each side, so an edge keeps its own face.
	vec3 across = abs(left - distance_m) < abs(right - distance_m)
			? at - view_at(middle - vec2(1.0, 0.0), left)
			: view_at(middle + vec2(1.0, 0.0), right) - at;
	vec3 down = abs(above - distance_m) < abs(below - distance_m)
			? at - view_at(middle - vec2(0.0, 1.0), above)
			: view_at(middle + vec2(0.0, 1.0), below) - at;
	vec3 normal = cross(across, down);
	normal *= inversesqrt(max(dot(normal, normal), 1e-20));
	if (dot(normal, at) > 0.0) {
		normal = -normal;
	}
	at += normal * distance_m * 0.0015;

	// A 4 x 4 of turns and steps, which PASS_SOFTEN averages.
	int cell = (pixel.x & 3) + (pixel.y & 3) * 4;
	float turn = float((cell * 7 + (pixel.y & 3) * 2) & 15) / 16.0 * 6.2831853;
	float jitter = float((cell * 5 + 3) & 15) / 16.0;
	float reach_px = params.shade.x * params.shade.w / distance_m;
	float reach_sq = params.shade.x * params.shade.x;
	float shut = 0.0;
	for (int i = 0; i < TAPS; i++) {
		float part = (float(i) + 0.25 + 0.5 * jitter) / float(TAPS);
		float angle = turn + float(i) * TURN;
		vec2 away = vec2(cos(angle), sin(angle)) * max(part * reach_px, 1.0 + float(i) * 0.3);
		ivec2 tap = clamp(ivec2(round(middle + away)), ivec2(0), last);
		vec3 to = view_at(vec2(tap), texelFetch(source, tap, 0).r) - at;
		float away_sq = dot(to, to);
		shut += max(0.0, dot(normal, to) * inversesqrt(away_sq + 1e-8) - LEVEL)
				* max(0.0, 1.0 - away_sq / reach_sq);
	}
	shut = min(shut / float(TAPS) * params.shade.y, 0.98);
	shut *= 1.0 - smoothstep(params.depth.z, params.depth.w, distance_m);
	float share = mix(params.up.w, 1.0, clamp(dot(normal, params.up.xyz), 0.0, 1.0));
	return 1.0 - (1.0 - pow(1.0 - shut, params.shade.z)) * share;
}
#endif

void main() {
	ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
	if (any(greaterThanEqual(pixel, ivec2(params.size.xy)))) {
		return;
	}
#if defined(PASS_DISTANCE)
	// Reversed Z: 0 is the sky.
	float depth = texelFetch(source, pixel * 2, 0).r;
	imageStore(target, pixel, vec4(depth > 0.0 ? distance_of(depth) : 1e6));
#elif defined(PASS_SHADE)
	float distance_m = texelFetch(source, pixel, 0).r;
	float open = distance_m < params.depth.w ? open_share(pixel, distance_m) : 1.0;
	// Held at a lamp's white, which would light the dark about it in the softening.
	float brightness = min(dot(texelFetch(color_texture, pixel * 2, 0).rgb, vec3(0.2126, 0.7152, 0.0722)), 1.0);
	imageStore(target, pixel, vec4(open, distance_m, brightness, 0.0));
#elif defined(PASS_SOFTEN)
	vec3 middle = texelFetch(source, pixel, 0).rgb;
	vec2 sum = vec2(0.0);
	float weights = 0.0;
	for (int i = 0; i < 4; i++) {
		vec2 uv = (vec2(pixel) + 2.0 * vec2(i & 1, i >> 1)) * params.size.zw;
		vec4 near = max(vec4(0.0), 1.0 - abs(textureGather(source, uv, 1) - middle.y)
				/ (middle.y * 0.03 + 0.05));
		sum += vec2(dot(textureGather(source, uv, 0), near), dot(textureGather(source, uv, 2), near));
		weights += dot(near, vec4(1.0));
	}
	vec2 soft = weights > 0.0 ? sum / weights : middle.xz;
	imageStore(target, pixel, vec4(soft.x, middle.y, soft.y, 0.0));
#else
	float depth = texelFetch(depth_texture, pixel, 0).r;
	if (depth <= 0.0) {
		return;
	}
	float distance_m = distance_of(depth);
	if (distance_m >= params.depth.w) {
		return;
	}
	// The four half-size points about the pixel, those at its own distance before the others.
	vec2 at = vec2(pixel) * 0.5;
	vec2 part = fract(at);
	vec2 uv = (floor(at) + 1.0) / vec2(textureSize(source, 0));
	vec4 weights = vec4((1.0 - part.x) * part.y, part.x * part.y,
			part.x * (1.0 - part.y), (1.0 - part.x) * (1.0 - part.y));
	weights /= 1e-3 + abs(textureGather(source, uv, 1) - distance_m) / distance_m;
	weights /= max(dot(weights, vec4(1.0)), 1e-6);
	float open = dot(textureGather(source, uv, 0), weights);
	float brightness = dot(textureGather(source, uv, 2), weights);
	vec4 color = imageLoad(target, pixel);
	float share = mix(params.share.x, params.share.y,
			smoothstep(params.share.z, params.share.w, brightness));
	color.rgb *= mix(1.0, open, share);
	imageStore(target, pixel, color);
#endif
}
