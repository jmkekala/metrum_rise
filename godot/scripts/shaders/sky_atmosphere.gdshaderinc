// SPDX-License-Identifier: GPL-3.0-or-later

// The clear sky's light along a direction, without disks, clouds or stars. The sky shader draws it
// from material parameters, whose changes refresh the radiance map; the water reads the same
// function from globals (`scene_sky_*`, scene_lighting.gd).
#ifndef SKY_ATMOSPHERE_INCLUDED
#define SKY_ATMOSPHERE_INCLUDED

// `sky_view` is the atmosphere atlas (32 x 24 texels a solar slice, no mips), read twice.
vec3 sky_atmosphere(sampler2D sky_view, vec3 eye, vec3 sun_disk_direction, float solar_slice,
		vec3 sky_gain, float sky_saturation, float haze, vec3 twilight) {
	// Mirror about the solar meridian. The table samples squared vertical cosine.
	vec2 horizontal = eye.xz / max(length(eye.xz), 0.00001);
	float az = acos(clamp(dot(horizontal, normalize(sun_disk_direction.xz)), -1.0, 1.0));
	vec2 uv = vec2(az / PI, sqrt(max(eye.y, 0.0)));
	vec2 size = vec2(textureSize(sky_view, 0));
	// Half-texel inset keeps bilinear filtering within a 32 x 24 slice.
	vec2 pixel = uv * vec2(size.x - 1.0, 23.0) + 0.5;
	pixel.y += 24.0 * floor(solar_slice);
	vec3 lower = textureLod(sky_view, pixel / size, 0.0).rgb;
	vec3 upper = textureLod(sky_view, (pixel + vec2(0.0, 24.0)) / size, 0.0).rgb;
	vec3 light = mix(lower, upper, fract(solar_slice)) * sky_gain;
	float grey = dot(light, vec3(0.2126, 0.7152, 0.0722));
	vec3 sky_light = max(mix(vec3(grey), light, sky_saturation), light * 0.2);
	vec3 sky = sky_light + twilight * (1.0 - 0.55 * uv.y);
	if (haze == 0.0) {
		return sky * (1.0 + min(eye.y, 0.0) * 0.65);
	}
	// The longer path at grazing angles reddens the solar aureole. Keep
	// violet diffuse light off axis and the atlas blue at the zenith.
	float forward = max(dot(eye, sun_disk_direction), 0.0);
	float sunset = 1.0 - smoothstep(0.035, 0.125, sun_disk_direction.y);
	// At sunset the colour belongs to the sun: the band is tall below it, thin and faint across
	// the sky from it, and leaves the atlas blue above both.
	float toward = pow(forward, 4.0);
	float belt = haze * (1.0 - smoothstep(0.0, mix(0.24, mix(0.13, 0.34, toward), sunset), eye.y));
	belt *= mix(1.0, mix(0.40, 1.0, toward), sunset);
	float core = smoothstep(0.982, 1.0, forward);
	float reach = forward * forward * (1.0 - smoothstep(0.02, 0.22, eye.y));
	vec3 scatter = mix(mix(vec3(0.25, 0.038, 0.13), vec3(0.34, 0.17, 0.17), sunset),
		mix(vec3(1.35, 0.085, 0.009), vec3(1.35, 0.23, 0.035), sunset), reach);
	scatter += vec3(3.2, 0.83, 0.08) * core * core;
	// Keep the narrow aureole distinct from the darker copper sky around it.
	vec3 extinction = mix(vec3(0.72, 0.83, 1.0), mix(vec3(1.05, 1.15, 1.15), vec3(0.95, 1.40, 1.55), toward), sunset);
	sky = sky * max(vec3(0.025), 1.0 - belt * extinction) + scatter * belt;
	return sky * (1.0 + min(eye.y, 0.0) * 0.65);
}

// The clear sky as a lake mirrors it by day, in place of the engine's radiance map (RADIANCE):
// `grey` of its colour gone, and more of its light than the map keeps, which is dimmed for leaves
// and roofs and left the lake near black. A pure grey turned the dark lake violet, so what the
// colour goes to leans a little to green, as lakes do.
const vec3 WATER_DAY_GREY = vec3(0.88, 1.04, 0.96);
const float WATER_DAY_MIRROR = 0.7;
vec3 water_day_sky(vec3 clear_sky, float grey) {
	float light = dot(clear_sky, vec3(0.2126, 0.7152, 0.0722));
	return mix(clear_sky, light * WATER_DAY_GREY, grey) * WATER_DAY_MIRROR;
}
#endif
