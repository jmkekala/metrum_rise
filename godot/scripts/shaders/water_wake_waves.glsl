#[compute]
#version 450
// SPDX-License-Identifier: GPL-3.0-or-later

// The waves a boat leaves on a lake (water_wake.gd): deep water, where a wave's frequency squared is
// g times its wave number, so long waves outrun short ones and a V opens behind a hull by itself.
// That needs |k| of the height, a filter 17 cells wide done here as three separable ones. The grid
// lies fixed on the world and repeats; what the window has moved onto is cleared first.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

// Height, its speed and froth.
layout(set = 0, binding = 0, rgba32f) uniform restrict image2D state;
layout(set = 0, binding = 1, rgba16f) uniform restrict image2D across;
// Slope along x and z and froth, for water.gdshader.
layout(set = 0, binding = 2, rgba16f) uniform restrict writeonly image2D drawn;
// The mist map: red is 1 over open water and falls off over the shore.
layout(set = 0, binding = 3) uniform sampler2D open_water;
layout(set = 0, binding = 4, rgba32f) uniform restrict writeonly image2D stepped;

layout(push_constant, std430) uniform Push {
	vec4 hull; // where it is, and the way it points
	vec4 power; // how hard it presses, how much white water the jet makes, the step, the mode
	vec4 track; // where the jet went this step, from and to
	vec4 splash; // where something fell in, how hard, how wide
	ivec4 corner; // the window's first cell now, and before
	vec4 shore; // the mist map's corner and size
} push;

const float CELL_M = 0.5;
const float GRAVITY = 9.81;
// The filter: three passes, each from its middle outward, and what the middle needs so that level
// water stays level. Positive for every wave, so nothing can grow.
const int REACH = 8;
const vec3 TAPS[9] = vec3[](
	vec3(-1.985550, 0.105511, -0.005320), vec3(0.184205, 0.572615, 0.001771),
	vec3(0.042093, -0.007077, -0.135736), vec3(-0.009346, 0.038758, -0.042440),
	vec3(0.009421, -0.002245, -0.032332), vec3(-0.003746, 0.009892, -0.012790),
	vec3(0.003381, -0.001561, -0.010768), vec3(-0.001637, 0.003565, -0.004254),
	vec3(0.001270, -0.000780, -0.003604));
const vec3 SIGNS = vec3(1.0, -1.0, -1.0);
const float MIDDLE = -0.344342;
// Long waves run for minutes; the shortest are gone in some tens of seconds.
const float LOSS = 0.010;
const float VISCOSITY = 0.0032;
// How fast froth bursts, per second: a few boat lengths behind the jet none is left. Lake water has
// no salt to keep it, and the waves are what a boat is seen by.
const float FROTH_GOES = 1.7;
// How far from its track the jet beats the water, in metres.
const float JET_WIDE_M = 0.36;

ivec2 wrapped(ivec2 cell, ivec2 size) {
	return cell & (size - 1);
}

float segment_distance(vec2 p, vec2 a, vec2 b) {
	vec2 way = b - a;
	return distance(p, a + way * clamp(dot(p - a, way) / max(dot(way, way), 1e-6), 0.0, 1.0));
}

void main() {
	ivec2 size = imageSize(state);
	ivec2 texel = ivec2(gl_GlobalInvocationID.xy);
	int mode = int(push.power.w);
	if (mode == 0) {
		vec3 sum = vec3(imageLoad(state, texel).r) * TAPS[0];
		for (int i = 1; i <= REACH; i++) {
			sum += (imageLoad(state, wrapped(texel + ivec2(i, 0), size)).r
				+ imageLoad(state, wrapped(texel - ivec2(i, 0), size)).r) * TAPS[i];
		}
		imageStore(across, texel, vec4(sum, 0.0));
		return;
	}
	// The cell of the world this texel holds.
	ivec2 cell = push.corner.xy + wrapped(texel - push.corner.xy, size);
	if (mode == 3) {
		ivec2 before = cell - push.corner.zw;
		if (any(lessThan(before, ivec2(0))) || any(greaterThanEqual(before, size))) {
			imageStore(state, texel, vec4(0.0));
		}
		return;
	}
	vec4 here = imageLoad(state, texel);
	vec4 east = imageLoad(state, wrapped(texel + ivec2(1, 0), size));
	vec4 west = imageLoad(state, wrapped(texel - ivec2(1, 0), size));
	vec4 south = imageLoad(state, wrapped(texel + ivec2(0, 1), size));
	vec4 north = imageLoad(state, wrapped(texel - ivec2(0, 1), size));
	vec2 slope = vec2(east.r - west.r, south.r - north.r) / (2.0 * CELL_M);
	if (mode == 2) {
		imageStore(drawn, texel, vec4(slope, here.b, 0.0));
		return;
	}
	float dt = push.power.z;
	vec2 world = (vec2(cell) + 0.5) * CELL_M;
	// |k| of the height.
	vec3 sum = imageLoad(across, texel).rgb * TAPS[0];
	for (int i = 1; i <= REACH; i++) {
		sum += (imageLoad(across, wrapped(texel + ivec2(0, i), size)).rgb
			+ imageLoad(across, wrapped(texel - ivec2(0, i), size)).rgb) * TAPS[i];
	}
	float pull = GRAVITY * (dot(sum, SIGNS) + MIDDLE * here.r);
	// The hull presses the water down and as much comes up round it, so none is lost.
	vec2 from_hull = world - push.hull.xy;
	vec2 in_hull = vec2(dot(from_hull, push.hull.zw), dot(from_hull, vec2(-push.hull.w, push.hull.z))) / vec2(1.35, 0.72);
	float q = dot(in_hull, in_hull);
	float pressed = push.power.x * exp(-q) * (1.0 - q);
	vec2 from_splash = (world - push.splash.xy) / push.splash.w;
	float r = dot(from_splash, from_splash);
	float rising = here.g - dt * (pull + pressed)
		- push.splash.z * exp(-r) * (1.0 - r)
		+ dt * VISCOSITY * (east.g + west.g + south.g + north.g - 4.0 * here.g) / (CELL_M * CELL_M);
	// The window's edge and the land take the waves in.
	vec2 inside = min(vec2(cell - push.corner.xy), vec2(push.corner.xy + size - 1 - cell));
	float edge = 1.0 - smoothstep(0.0, 40.0, min(inside.x, inside.y));
	float open = push.shore.z > 0.0 ? textureLod(open_water, (world - push.shore.xy) / push.shore.zw, 0.0).r : 1.0;
	float held = exp(-dt * (LOSS + 3.0 * edge * edge + 2.5 * (1.0 - smoothstep(0.35, 0.9, open))));
	rising *= held;
	float height = (here.r + dt * rising) * mix(1.0, held, step(held, 0.99));
	// Froth: the jet's track and a splash.
	float jet = push.power.y * exp(-pow(segment_distance(world, push.track.xy, push.track.zw) / JET_WIDE_M, 2.0));
	float fallen = clamp(push.splash.z * 0.5, 0.0, 1.0) * exp(-0.6 * r);
	float froth = max(here.b * exp(-dt * FROTH_GOES), max(jet, fallen));
	imageStore(stepped, texel, vec4(height, rising, froth < 0.01 ? 0.0 : min(froth, 1.0), 0.0));
}
