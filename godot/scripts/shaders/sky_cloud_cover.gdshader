shader_type sky;

#include "res://scripts/shaders/weather_clouds.gdshaderinc"
#include "res://scripts/shaders/night_sky.gdshaderinc"
#include "res://scripts/shaders/sky_atmosphere.gdshaderinc"

global uniform float weather_rainbow;
uniform sampler2D sky_view : filter_linear, repeat_disable;
uniform float solar_slice;
uniform vec3 sky_gain;
uniform float sky_saturation;
uniform float haze;
uniform vec3 twilight;
// Share of the visible sky the radiance cubemap keeps.
uniform float radiance_scale = 1.0;
// The day cycle's authored cloud colours: the shaded body and the sunlit side.
uniform vec4 cloud_shadow_color : source_color = vec4(0.52, 0.58, 0.64, 1.0);
uniform vec4 cloud_light_color : source_color = vec4(0.88, 0.91, 0.94, 1.0);
uniform float sun_curve = 0.12;
// The weather's coverage as SceneLighting last applied it. A material parameter rather than the
// weather_clouds global, because only a material change refreshes the radiance cubemap.
uniform float cloud_cover = 0.45;
uniform vec4 deck_air; // Linear horizon radiance and closed fraction.
// The disks are placed explicitly rather than read from LIGHT0 so that disk brightness and
// key-light energy can disagree. A sun on the horizon has to stay visible long after it has
// stopped being a useful key light, and the moon is not a Godot light at all.
global uniform vec2 scene_hdr_sky; // light and colour the drawn day sky keeps there
// AgX turns a bright blue towards violet; this turns the drawn day sky back.
const vec3 HDR_SKY_TINT = vec3(0.8, 1.15, 1.0);
global uniform float scene_hdr_sources; // light sources on an HDR screen, scene_lighting.gd
uniform vec3 sun_disk_direction = vec3(0.0, 1.0, 0.0);
uniform vec4 sun_disk_color : source_color = vec4(1.0, 0.97, 0.92, 1.0);
uniform float sun_disk_intensity = 1.45;
uniform float sun_disk_deg = 0.62;
uniform float sun_halo_deg = 7.5;
uniform float sun_halo_strength = 0.20;
uniform vec3 moon_disk_direction = vec3(0.0, -1.0, 0.0);
uniform vec4 moon_disk_color : source_color = vec4(0.92, 0.94, 1.0, 1.0);
uniform float moon_disk_intensity = 0.0;
uniform float moon_disk_deg = 0.62;
uniform float moon_halo_deg = 3.2;
uniform float moon_halo_strength = 0.06;
// Share of the night side the earth lights faintly: earthshine.
const float MOON_EARTHSHINE = 0.015;
// Fades a disk out as it passes below the dome's horizon. It starts below zero so a setting
// sun survives all the way down to the horizon line instead of vanishing several degrees up.
uniform float sun_horizon_fade_start = -0.060;
uniform float sun_horizon_fade_end = -0.010;

vec3 atmosphere(vec3 eye) {
	return sky_atmosphere(sky_view, eye, sun_disk_direction, solar_slice, sky_gain, sky_saturation,
		haze, twilight);
}

// The glare round the sun on an HDR screen: shares of the disk's extra light, and their reach.
const float GLARE_NEAR = 0.42;
const float GLARE_NEAR_DEG = 1.1;
const float GLARE_FAR = 0.07;
const float GLARE_FAR_DEG = 5.0;
const float GLARE_LOW_SUN = 0.4;

vec3 add_disk(
	vec3 color,
	vec3 eye,
	vec3 body_direction,
	vec3 tint,
	float intensity,
	float diameter_deg,
	float halo_deg,
	float halo_strength,
	vec3 lit_from,
	float disk_gain
) {
	if (intensity <= 0.0) {
		return color;
	}
	vec3 body = normalize(body_direction);
	float angle = acos(clamp(dot(body, eye), -1.0, 1.0));
	float radius = max(radians(diameter_deg) * 0.5, 0.0001);
	float disk = 1.0 - smoothstep(radius * 0.82, radius * 1.18, angle);
	// A body lit from `lit_from` shows its phase: the near hemisphere's normal under this pixel,
	// shaded by the light with a soft terminator; the halo follows the lit fraction. A zero
	// `lit_from` is a self-lit body.
	if (dot(lit_from, lit_from) > 0.0 && disk > 0.0) {
		vec3 across = (eye - body * dot(eye, body)) / sin(radius);
		vec3 normal = across - body * sqrt(max(1.0 - dot(across, across), 0.0));
		float lit = smoothstep(-0.08, 0.08, dot(normal, lit_from));
		float illumination = 0.5 * (1.0 - dot(body, lit_from));
		disk *= mix(MOON_EARTHSHINE, 1.0, lit);
		halo_strength *= illumination * illumination;
	}
	disk *= disk_gain;
	// On an HDR screen the light round the disk is as real as the disk: the air's glare, steep near
	// its edge and long towards the sky.
	float past = degrees(max(angle - radius, 0.0));
	// A low sun has a wide bright halo of its own.
	float glare = (disk_gain - 1.0) * mix(GLARE_LOW_SUN, 1.0, smoothstep(0.08, 0.3, body.y));
	disk += glare * (GLARE_NEAR * exp(-past / GLARE_NEAR_DEG) + GLARE_FAR * exp(-past / GLARE_FAR_DEG));
	float halo_range = radians(max(halo_deg, 0.01));
	float halo_base = clamp(1.0 - angle / halo_range, 0.0, 1.0);
	float halo = pow(halo_base, 1.0 / max(sun_curve, 0.02));
	// Masked by the sample direction, not by the body's own elevation, so a body sitting on
	// the horizon keeps the half of its disk that is still above the line.
	float horizon_mask = smoothstep(sun_horizon_fade_start, sun_horizon_fade_end, eye.y);
	return color + tint * intensity * (disk * 1.25 + halo * halo_strength) * horizon_mask;
}

// The visible clouds are laid over the sky by weather_cloud_effect.gd. Radiance sees the deck
// only as its mean cover. It reads no texture and no drift, so moving clouds never dirty the
// radiance map; it changes only with the gated palette and coverage (`cloud_cover`).
// The air under a deck is brighter along the horizon than the clouds over it that wet roads mirror.
const float DECK_MIRRORED = 0.6;

vec4 cloud_mean_cover(vec3 eye) {
	// A closed deck (deck_air.w) leaves no blue, down to the horizon.
	float above = mix(smoothstep(0.02, 0.25, eye.y), 1.0, deck_air.w);
	float coverage = cloud_cover;
	vec3 colour = mix(cloud_shadow_color.rgb, cloud_light_color.rgb, mix(0.45, 0.2, deck_air.w));
	return vec4(colour, mix(coverage * mix(0.35, 0.85, coverage), 1.0, deck_air.w) * above);
}

// Overlapping lobes soften the spectral edges. Positive offset points towards red.
vec3 bow_spectrum(float offset) {
	vec3 d = (vec3(offset) - vec3(0.78, 0.0, -0.75)) / vec3(0.68, 0.62, 0.69);
	vec3 rgb = exp(-d * d);
	rgb.r += 0.32 * exp(-4.0 * (offset + 1.05) * (offset + 1.05));
	return rgb;
}

vec3 shower_bows(vec3 sky, vec3 eye) {
	float radius = degrees(acos(clamp(dot(eye, -weather_sun.xyz), -1.0, 1.0)));
	// Uneven curtains of droplets across the antisolar sky, fixed in world directions.
	float side = dot(eye.xz, vec2(weather_sun.z, -weather_sun.x));
	float drops = 0.55 + 0.29 * sin(13.0 * side + 5.0 * eye.y)
		+ 0.20 * sin(28.0 * side - 9.0 * eye.y) + 0.09 * sin(61.0 * side + 1.7);
	float strength = weather_rainbow * smoothstep(0.0, 0.035, eye.y) * smoothstep(0.09, 0.86, drops);
	float inside = 1.0 - smoothstep(39.0, 42.0, radius);
	float band = smoothstep(41.8, 43.5, radius) * (1.0 - smoothstep(49.0, 51.4, radius));
	vec3 spectrum = bow_spectrum(radius - 41.2) + 0.21 * bow_spectrum((52.2 - radius) * 0.67);
	float light = dot(sky, vec3(0.2126, 0.7152, 0.0722));
	return sky + strength * (sky * (0.055 * inside - 0.085 * band) + light * 0.33 * spectrum);
}

void sky() {
	vec3 base_color = atmosphere(EYEDIR);
	if (!AT_CUBEMAP_PASS) {
		base_color = mix(vec3(dot(base_color, vec3(0.2126, 0.7152, 0.0722))), base_color,
			scene_hdr_sky.y) * scene_hdr_sky.x;
		base_color *= mix(HDR_SKY_TINT, vec3(1.0), scene_hdr_sky.y);
		base_color += night_sky(EYEDIR, length(fwidth(EYEDIR)));
		if (weather_rainbow > 0.0) {
			base_color = shower_bows(base_color, EYEDIR);
		}
	}
	base_color = add_disk(
		base_color,
		EYEDIR,
		sun_disk_direction,
		sun_disk_color.rgb,
		sun_disk_intensity,
		sun_disk_deg,
		sun_halo_deg,
		sun_halo_strength,
		vec3(0.0),
		AT_CUBEMAP_PASS ? 1.0 : scene_hdr_sources
	);
	base_color = add_disk(
		base_color,
		EYEDIR,
		moon_disk_direction,
		moon_disk_color.rgb,
		moon_disk_intensity,
		moon_disk_deg,
		moon_halo_deg,
		moon_halo_strength,
		normalize(sun_disk_direction),
		1.0
	);
	if (AT_CUBEMAP_PASS) {
		vec4 clouds = cloud_mean_cover(EYEDIR);
		base_color = mix(base_color, clouds.rgb, clouds.a) * radiance_scale;
	}
	// The compositor loses optical depth at grazing angles. Keep the
	// same diffuse air behind the horizon, including in the water sky.
	COLOR = mix(base_color, deck_air.rgb * (AT_CUBEMAP_PASS ? radiance_scale * DECK_MIRRORED : 1.0),
		deck_air.w * (1.0 - smoothstep(0.0, 0.16, EYEDIR.y)));
}
