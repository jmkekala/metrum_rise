#[compute]
#version 450

// SPDX-License-Identifier: GPL-3.0-or-later

// Blurs the cloud panorama into a quarter of its side for the reflections of ruffled water
// (weather_cloud_soft.gdshaderinc). A Gaussian of WEATHER_CLOUD_SOFT_RAD: near the horizon, where
// a lake reflects, the panorama holds about 230 texels a radian either way.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

layout(set = 0, binding = 0) uniform sampler2D panorama;
layout(rgba16f, set = 0, binding = 1) uniform restrict writeonly image2D output_image;

const float SOFT_RAD = 0.06;
const float TEXELS_PER_RAD = 230.0;
const int REACH = 5;
// Deviations between taps; the bilinear filter covers part of the gap.
const float TAP_SIGMAS = 0.44;

void main() {
	ivec2 texel = ivec2(gl_GlobalInvocationID.xy);
	ivec2 size = imageSize(output_image);
	if (any(greaterThanEqual(texel, size))) {
		return;
	}
	vec2 uv = (vec2(texel) + 0.5) / vec2(size);
	vec2 tap = vec2(TAP_SIGMAS * SOFT_RAD * TEXELS_PER_RAD) / vec2(textureSize(panorama, 0));
	vec4 sum = vec4(0.0);
	float weights = 0.0;
	for (int y = -REACH; y <= REACH; y++) {
		for (int x = -REACH; x <= REACH; x++) {
			vec2 at = uv + vec2(x, y) * tap;
			// Past the disk's rim lies nothing: the horizon ends it.
			if (length(at - 0.5) > 0.498) {
				continue;
			}
			float weight = exp(-0.5 * float(x * x + y * y) * TAP_SIGMAS * TAP_SIGMAS);
			sum += textureLod(panorama, at, 0.0) * weight;
			weights += weight;
		}
	}
	imageStore(output_image, texel, weights > 0.0 ? sum / weights : textureLod(panorama, uv, 0.0));
}
