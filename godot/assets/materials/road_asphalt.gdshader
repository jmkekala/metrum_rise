shader_type spatial;
render_mode cull_back, depth_draw_opaque;

// Carriageway asphalt (`ROAD-56`). Road stretches carry road-space UVs and a packed road
// description in COLOR (road_space_color in rust/sim/src/simulation/network/render/road/mod.rs);
// junction asphalt carries world UVs and the condition alone (no lanes). Blue's bit 7 marks a gravel
// road, carriageway and walking room alike, and a junction where only gravel meets (`ROAD-148`).

#include "res://scripts/shaders/ground_paving.gdshaderinc"
#include "res://scripts/shaders/weather_clouds.gdshaderinc"
#include "res://scripts/shaders/road_surface_finnish.gdshaderinc"
#include "res://scripts/shaders/street_sweep.gdshaderinc"
#include "res://scripts/shaders/weather_rain.gdshaderinc"

uniform sampler2D grain_texture : filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D detail_texture : filter_linear_mipmap_anisotropic, repeat_enable;
uniform float wetness : hint_range(0.0, 1.0) = 0.0;
uniform float lane_width_m = 3.5;
// PARKING_LANE_WIDTH_M in rust/sim/src/simulation/network/graph/cross_section.rs (`PARK-05`).
const float PARKING_LANE_WIDTH_M = 2.5;

varying vec3 world_pos;
// Sample cloud transmission once per fragment for both direct-light terms.
varying float cloud_sun;
// CUSTOM0 is zero on ordinary asphalt; crossings carry metres across/along, age+1, kerb distance;
// gravel, never painted, its surface's own metres (fr_gravel).
varying vec4 crossing;
// The stones' colour in this district, -1 warm to 1 cool.
varying float stone_hue;

void vertex() {
	crossing = CUSTOM0;
	world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	stone_hue = 2.0 * fr_noise2(world_pos.xz / 700.0) - 1.0;
}

#include "res://scripts/shaders/street_lamp_light.gdshaderinc"

// drain.xy is relative to the bars. Keep the bank in sync with puddles.gd, which leaves out the
// noise of the shoreline. Returns how much of the ground is under water.
float gutter_water(vec4 drain, vec2 world, float inset, float pixel, inout vec3 base,
		inout float rough, inout float film, inout vec3 relief) {
	vec2 q = drain.xy;
	float along = abs(q.x);
	float fill = weather_rain.z;
	float bars = 1.0 - smoothstep(-0.02, 0.04, max(along - 0.25, abs(q.y) - 0.20));
	float pool = 0.0;
	if (drain.z <= 0.31 && fill > 0.0) {
		float span = (1.1 + 1.3 * drain.w) * (0.6 + 0.4 * fill);
		float u = q.x / span;
		float bank = (1.28 - 1.85 * drain.z) * (0.4 + 0.6 * fill)
			* (1.0 - u*u) + 0.42 * (fr_noise2(world * 1.7) - 0.5) + 0.13 * (fr_noise2(world * 6.1) - 0.5);
		pool = fill * smoothstep(0.0, 0.12, bank - inset);
	}
	float run = weather_rain.w * (1.0 - smoothstep(1.0, 2.95, along))
		* (1.0 - smoothstep(0.14, 0.46, abs(q.y)));
	float cover = max(smoothstep(0.0, 0.35, pool), run * 0.8);
	base = mix(base, vec3(0.016, 0.023, 0.029), cover * (1.0 - bars));
	rough = mix(rough, 0.055, cover);
	film = max(film, cover);
	relief = mix(relief, vec3(0.0, 0.0, 1.0), cover);
	// Constant phase travels inward. Turn the current where it meets the slots.
	float clock = weather_wind.x;
	float wave = sin(24.0 * along + 7.0 * clock + 4.0 * q.y)
		+ 0.45 * sin(39.0 * along + 10.0 * clock - 7.0 * q.y);
	float radius = length(q);
	float turn = 19.0 * radius + 4.0 * clock;
	vec2 curl = vec2(-q.y, q.x) * (1.0 - smoothstep(0.24, 0.61, radius))
		* dot(q, vec2(cos(turn), sin(turn))) / max(0.12, radius);
	// Broken crests, seen only close by: from further off the water lies flat.
	float crests = smoothstep(0.35, 0.75, fr_noise2(world * 5.0 + vec2(0.0, 0.6 * clock)));
	relief.xy -= (vec2(sign(q.x), 0.12) * wave * 0.3 * crests + 4.0 * curl) * run * 0.045
		* (1.0 - smoothstep(0.008, 0.03, pixel));
	return cover * (1.0 - bars);
}

void fragment() {
	cloud_sun = weather_cloud_sun(world_pos);
	// 8-bit channels arrive as exact integers; alpha is 128 + 127 x the condition. Red: forward lanes
	// (bits 0-2), parking lanes on the left (bit 3) and right (bit 4) kerb, left-hand traffic
	// (bit 5), a shoulder without a kerb on the left (bit 6) and right (bit 7). Green: backward lanes (bits 0-2), the median's width in half metres (bits 3-7).
	vec4 road = COLOR * 255.0;
	float red = round(road.r);
	float green = round(road.g);
	float fwd = mod(red, 8.0);
	float bkw = mod(green, 8.0);
	float park_left = mod(floor(red / 8.0), 2.0);
	float park_right = mod(floor(red / 16.0), 2.0);
	float median_m = floor(green / 8.0) * 0.5;
	float lanes = fwd + bkw;
	// Blue: the speed limit in km/h (bits 0-6) and gravel (bit 7).
	float blue = round(road.b);
	bool gravel = blue > 127.5;
	bool lane_space = road.a >= 127.5 && lanes > 0.5;
	// Lanes, median and parking lanes fill the carriageway, centred on the road-space centreline.
	float half_width = lane_space
		? 0.5 * (lanes * lane_width_m + median_m + (park_left + park_right) * PARKING_LANE_WIDTH_M)
		: 0.5 * lane_width_m;
	// Across the traffic lanes from their left edge, with the median closed up.
	float left_lanes = mod(floor(red / 32.0), 2.0) > 0.5 ? fwd : bkw;
	float lane_l = UV.y + half_width - park_left * PARKING_LANE_WIDTH_M;
	lane_l -= step(left_lanes * lane_width_m, lane_l) * median_m;
	float condition = clamp((road.a - 128.0) / 127.0, 0.0, 1.0);
	vec2 road_m = lane_space ? UV : world_pos.xz;
	float bare_left = mod(floor(red / 64.0), 2.0);
	float bare_right = floor(red / 128.0);
	float bare = UV.y < 0.0 ? bare_left : bare_right;
	// Studded tyres wear tracks into multi-lane and fast roads; a small street wears evenly.
	float speed = mod(blue, 128.0);
	float traffic = max(clamp((lanes - 2.0) * 0.5, 0.0, 1.0), smoothstep(40.0, 80.0, speed));
	// Streets have pipes under them; a fast road or one without a single kerb has none.
	float town = (1.0 - smoothstep(50.0, 60.0, speed)) * (1.0 - bare_left * bare_right);

	vec3 albedo;
	float roughness;
	float height_m;
	vec2 micro_slope;
	float water;
	vec4 drain = vec4(0.0, 0.0, 1.0, 0.0);
	vec2 footprint = fwidth(road_m);
	if (gravel) {
		fr_gravel_surface(detail_texture, world_pos.xz, road_m, lane_space, lane_width_m,
			max(wetness, clamp(weather_rain.y, 0.0, 1.0)), length(footprint), crossing,
			albedo, roughness, height_m, micro_slope, water);
	} else {
		// Bristles leave a ragged edge.
		vec2 swept = street_swept(world_pos.xz + 0.16 * (vec2(fr_noise2(world_pos.xz * 9.0), fr_noise2(world_pos.zx * 9.0 + 7.0)) - 0.5));
		float sand = street_sand(world_pos.xz);
		fr_asphalt(grain_texture, world_pos.xz, road_m, lane_space, half_width,
			lane_space ? lane_l : 0.0, lanes, lane_width_m, traffic, town, bare, condition,
			stone_hue, max(max(wetness, swept.y), clamp(weather_rain.y, 0.0, 1.0)), street_dirt + sand, swept.x, footprint, crossing, albedo, roughness, height_m, micro_slope, water, drain);
		// Building sand is yellower than the winter's, and darker wet.
		albedo = mix(albedo, vec3(0.36, 0.27, 0.16) * (1.0 - 0.45 * clamp(weather_rain.y, 0.0, 1.0)), 0.55 * min(sand, 1.0) * (1.0 - swept.x) * (1.0 - water));
		// Washed asphalt is dark and neutral.
		albedo = mix(albedo, dot(albedo, vec3(0.3, 0.6, 0.1)) * vec3(1.03, 1.0, 0.95), 0.85 * swept.y);
	}
	float pooled = 0.0;
	vec3 relief = fr_relief_normal(road_m, height_m, micro_slope, water);
	if (weather_rain.z + weather_rain.x > 0.0 && drain.z <= 0.65 && half_width >= 2.5
			&& bare < 0.5 && crossing.z < 0.5 && abs(drain.x) < 3.0 && abs(drain.y) < 1.4
			&& abs(road_m.y) <= half_width) {
		pooled = gutter_water(drain, world_pos.xz, half_width - abs(road_m.y), length(footprint),
			albedo, roughness, water, relief);
	}
	if (weather_rain.x > 0.0) {
		float rings_keep = 1.0 - smoothstep(0.012, 0.05, length(footprint));
		if (rings_keep > 0.0) {
			// Whole rings on the puddles, their beginnings on the wet film elsewhere.
			float splash;
			vec2 rings = weather_rain_rings(road_m, weather_rain.x, splash) * rings_keep;
			relief = normalize(relief - vec3(rings * mix(0.10, 0.42, water), 0.0));
			albedo += splash * rings_keep * 0.22;
		}
	}

	// Tangent frame along road_m from screen derivatives, so relief follows the road's direction.
	vec3 dp1 = dFdx(VERTEX);
	vec3 dp2 = dFdy(VERTEX);
	vec2 duv1 = dFdx(road_m);
	vec2 duv2 = dFdy(road_m);
	vec3 dp2perp = cross(dp2, NORMAL);
	vec3 dp1perp = cross(NORMAL, dp1);
	vec3 t = dp2perp * duv1.x + dp1perp * duv2.x;
	vec3 b = dp2perp * duv1.y + dp1perp * duv2.y;
	float frame_scale = inversesqrt(max(max(dot(t, t), dot(b, b)), 1e-20));
	TANGENT = t * frame_scale;
	BINORMAL = b * frame_scale;
	NORMAL_MAP = relief * 0.5 + 0.5;

	ALBEDO = albedo;
	ROUGHNESS = roughness;
	METALLIC = 0.0;
	// Still water mirrors the sky more than wet stone does.
	SPECULAR = mix(PAVING_SPECULAR, 0.6, pooled);
	EMISSION += ALBEDO * (1.0 - METALLIC) * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL,
		NORMAL_MAP, NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
}

void light() {
	// Match terrain and paving: clouds dim direct sun; weather_sun.w exempts moonlight.
	float attenuation = ATTENUATION * (LIGHT_IS_DIRECTIONAL ? cloud_sun : 1.0);
	DIFFUSE_LIGHT += paving_diffuse(NORMAL, LIGHT, LIGHT_COLOR, attenuation);
	SPECULAR_LIGHT += fr_sun_specular(NORMAL, LIGHT, VIEW, ROUGHNESS, LIGHT_COLOR, attenuation)
		* SPECULAR_AMOUNT;
}
