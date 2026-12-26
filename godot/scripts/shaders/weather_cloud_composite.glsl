#[compute]
#version 450

// SPDX-License-Identifier: GPL-3.0-or-later

// Lays the low-resolution cloud buffer over the sky, after the sky is drawn and before the
// transparent pass, so the water's screen reads see it. Clouds stand behind every surface, so
// only pixels where no geometry was drawn take them.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

layout(rgba16f, set = 0, binding = 0) uniform restrict image2D color_image;
layout(set = 0, binding = 1) uniform sampler2D depth_texture;
layout(set = 0, binding = 2) uniform sampler2D cloud_texture;

layout(push_constant, std430) uniform Params {
	vec2 size;
	// On an HDR screen, the brightness a cloud levels off at; 0 on others.
	float ceiling;
	// Pixels per unit of tangent, for the direction through a pixel.
	float focal;
	// Towards the sun, in view space.
	vec4 sun;
	// The light of the sun's disk that a cloud before it spreads; black where nothing does.
	vec4 sun_glow;
} params;

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);
// A cloud scatters most sunlight a little off its way: a bright patch, and a wide fall from it.
const float GLOW_NEAR_DEG = 2.6;
const float GLOW_FAR_DEG = 7.0;
// About the light of the halo beside the disk.
const float HALO = 3.5;

void main() {
	ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
	if (any(greaterThanEqual(pixel, ivec2(params.size)))) {
		return;
	}
	// Reversed Z: the cleared far plane is 0, and the sky writes no depth.
	if (texelFetch(depth_texture, pixel, 0).r > 0.0) {
		return;
	}
	vec4 cloud = textureLod(cloud_texture, (vec2(pixel) + 0.5) / params.size, 0.0);
	// A sunlit cloud is many times white, and only the curve of a plain screen hides that. An HDR one
	// shows it all: the march's jitter flickers and every cloud is one flat glare.
	float alpha = 1.0 - cloud.a;
	if (params.ceiling > 0.0 && alpha > 0.0) {
		float bright = dot(cloud.rgb, LUMA) / alpha;
		cloud.rgb *= pow(1.0 + pow(bright / params.ceiling, 1.5), -1.0 / 1.5);
	}
	vec4 color = imageLoad(color_image, pixel);
	if (params.sun_glow.a > 0.0 && alpha > 0.0) {
		// The disk reaches the eye only on the straight way through, which even a thin cloud closes:
		// behind one it is no brighter than its halo, and its light comes out of the cloud around it.
		float light = max(dot(color.rgb, LUMA), 1e-4);
		color.rgb *= mix(1.0, min(HALO / light, 1.0), smoothstep(0.0, 0.2, alpha));
		vec2 off = (vec2(pixel) + 0.5 - params.size * 0.5) / params.focal;
		float along = dot(normalize(vec3(off.x, -off.y, -1.0)), params.sun.xyz);
		if (along > 0.9) {
			float past = degrees(acos(min(along, 1.0)));
			float glow = 0.75 * exp(-past * past / (GLOW_NEAR_DEG * GLOW_NEAR_DEG)) + 0.25 * exp(-past / GLOW_FAR_DEG);
			cloud.rgb += params.sun_glow.rgb * glow * alpha * sqrt(cloud.a);
		}
	}
	color.rgb = color.rgb * cloud.a + cloud.rgb;
	imageStore(color_image, pixel, color);
}
