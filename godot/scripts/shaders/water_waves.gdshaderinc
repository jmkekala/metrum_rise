// SPDX-License-Identifier: GPL-3.0-or-later

// How rough the wind makes a lake, shared by the water and by the terrain backdrop's flat water so
// the two cannot drift apart. Needs weather_wind.gdshaderinc.
#ifndef WATER_WAVES_INCLUDED
#define WATER_WAVES_INCLUDED

// Mean square slope of open water a metre a second of wind raises (Cox and Munk's 0.00512), and
// the share of its deviation the lakes take: theirs is an ocean's, with a longer fetch.
const float WATER_SLOPE_VARIANCE_PER_WIND_MS = 0.00512;
const float WATER_SLOPE_SHARE = 0.48;
// The wind the weather's strength of 1 stands for, m/s: AUTHORED_WIND_MS in weather.rs.
const float WATER_AUTHORED_WIND_MS = 4.27;
// Trees cap their wind at WEATHER_WIND_MAX_STRENGTH because a crown swaying further reads as
// rubber; water has no such limit, so a storm's 3.5 times reaches the waves.
const float WATER_MAX_SEA_STATE = 4.0;
// Mean over the lake of the gust gate (water_ruffle()), for a far flat stand-in.
const float WATER_MEAN_RUFFLE = 0.72;

// Slope deviation (the tangent of the typical tilt) of fully exposed water in the mean wind.
float water_wave_sigma() {
	float wind_ms = clamp(weather_wind.y, 0.0, WATER_MAX_SEA_STATE) * WATER_AUTHORED_WIND_MS;
	return WATER_SLOPE_SHARE * sqrt(WATER_SLOPE_VARIANCE_PER_WIND_MS * wind_ms);
}

// Mean Fresnel reflectance of water whose slopes deviate by `sigma` under the pixel (Bruneton,
// Neyret and Holzschuch 2010), Schlick's at zero. Waves turn towards a low eye, so ruffled water
// far off reflects much less than a mirror and shows the lake's dark body: a gust reads dark.
float water_rough_fresnel(float cos_view, float power, float sigma) {
	return 0.02 + 0.98 * pow(1.0 - clamp(cos_view, 0.0, 1.0), power * exp(-2.69 * sigma))
		/ (1.0 + 22.7 * pow(sigma, 1.5));
}

// GGX roughness of an unresolved slope deviation: alpha = sqrt(2) sigma, roughness = sqrt(alpha).
float water_wave_roughness(float sigma) {
	return clamp(max(0.08, sqrt(1.414 * sigma)), 0.05, 0.55);
}

// A storm's swell (`RENDER-142`): waves of 13 to 26 m that lift the surface itself. Its tile
// (water_swell_tile.gdshader) has a height of unit deviation; this is that deviation in metres on open
// water in a full storm, so the highest waves stand near four times it from trough to crest.
const float WATER_SWELL_M = 0.21;
// Must match SWELL_TILE_M in water_waves.gd.
const float WATER_SWELL_TILE_M = 163.0;
// Wind strengths over which it rises: none in fair weather, all of it in a storm.
const vec2 WATER_SWELL_WIND = vec2(1.4, 3.1);
// Depths over which it dies towards the shore.
const vec2 WATER_SWELL_DEPTH_M = vec2(0.5, 3.0);
// Distances over which the surface flattens; from there on only the shading tells it.
const vec2 WATER_SWELL_FADE_M = vec2(180.0, 340.0);
const vec2 WATER_SWELL_FOOTPRINT_M = vec2(3.0, 9.0);

// Metres of swell for a unit of its tile, at an `exposure` to the wind and a depth.
float water_swell_strength(float exposure, float depth_m) {
	return WATER_SWELL_M * smoothstep(WATER_SWELL_WIND.x, WATER_SWELL_WIND.y, weather_wind.y)
		* smoothstep(0.05, 0.8, exposure) * smoothstep(WATER_SWELL_DEPTH_M.x, WATER_SWELL_DEPTH_M.y, depth_m);
}

// Needs weather_wind.gdshaderinc first.
// The gusts on the water, a gain on the wave slopes: near 0.2 in a calm lane and up to 1.3 where a
// gust ruffles it. `gust` is the weather_gust() field that bends the trees; two finer layers fray
// its patches into cat's paws. Each drifts a whole number of lattice periods per wrap of the air.
float water_ruffle(vec2 world_xz, float gust) {
	float paws = weather_gust_layer((world_xz - 0.5 * weather_wind.zw) / 64.0 + vec2(31.0, 87.0));
	float fine = weather_gust_layer((world_xz - 0.5 * weather_wind.zw) / 32.0 + vec2(153.0, 12.0));
	float field = 0.45 * gust + 0.35 * paws + 0.20 * fine;
	// A light air leaves most of the lake smooth; a fresh breeze leaves only lanes.
	float calm = mix(0.36, 0.18, smoothstep(0.3, 1.6, weather_wind.y));
	float ruffle = mix(0.2, 1.3, smoothstep(calm, calm + 0.46, field));
	float storminess = weather_storminess();
	return mix(ruffle, max(ruffle, 0.7) * weather_gust_factor(gust) / 1.1, storminess * 0.7);
}

// Share of its brightness a cloud keeps in rough water, which mixes it with the sky between the
// clouds: that comes from the engine's dimmed radiance map, and full clouds turned the lake grey.
const float WATER_ROUGH_CLOUD = 0.5;
// Share of the sky a unit of slope deviation scatters from water seen from above.
const float WATER_RUFFLE_SCATTER = 0.25;
// Angular spread of a reflection per unit of slope deviation. A mirror turning by an angle turns
// its ray by twice that; the shore and sky keep more of their shape, as calm water does.
const float REFLECTION_SPREAD = 1.3;
#endif
