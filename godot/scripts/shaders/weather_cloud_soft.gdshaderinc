// SPDX-License-Identifier: GPL-3.0-or-later

// The clouds as ruffled water reflects them. Apart from weather_clouds.gdshaderinc because only
// the water needs the texture. Needs that include first.
#ifndef WEATHER_CLOUD_SOFT_INCLUDED
#define WEATHER_CLOUD_SOFT_INCLUDED

// The same panorama at a quarter of its side, blurred by WEATHER_CLOUD_SOFT_RAD, for rough water.
global uniform sampler2D weather_cloud_reflection_soft : filter_linear, repeat_disable;

// Angular deviation of the soft panorama's blur, radians (weather_cloud_soften.glsl).
const float WEATHER_CLOUD_SOFT_RAD = 0.06;

vec4 weather_cloud_soft_read(vec3 direction) {
	float t = asin(clamp(direction.y, 0.0, 1.0)) * 0.63661977;
	float r = (1.0 - t) * (1.0 - WEATHER_CLOUD_PANORAMA_BIAS * t);
	float across = length(direction.xz);
	vec2 uv = 0.5 + 0.5 * r * (across > 1e-6 ? direction.xz / across : vec2(0.0));
	vec4 cloud = textureLod(weather_cloud_reflection_soft, uv, 0.0);
	return vec4(cloud.rgb, 1.0 - cloud.a);
}

// The clouds along `direction` as water reflects them whose waves spread the ray by `spread`
// radians: the sharp panorama from a mirror, the soft one, read at three heights as waves smear a
// reflection up and down, from ruffled water.
vec4 weather_cloud_reflected_spread(vec3 direction, float spread) {
	float soft = smoothstep(0.15, 1.5, spread / WEATHER_CLOUD_SOFT_RAD);
	vec4 cloud = vec4(0.0);
	if (soft < 1.0) {
		cloud = weather_cloud_reflected(direction) * (1.0 - soft);
	}
	if (soft > 0.0) {
		vec3 rise = vec3(0.0, 0.9 * spread, 0.0);
		vec4 smear = 0.4 * weather_cloud_soft_read(direction)
			+ 0.3 * weather_cloud_soft_read(normalize(direction + rise))
			+ 0.3 * weather_cloud_soft_read(normalize(vec3(direction.x,
				abs(direction.y - rise.y), direction.z)));
		cloud += smear * soft;
	}
	return cloud;
}
#endif
