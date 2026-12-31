// SPDX-License-Identifier: GPL-3.0-or-later

// The smoke over the chimneys (CIV-07, docs/economy.md "Chimney smoke"). One MultiMesh instance is one
// chimney: a strip of puffs, each placed on the plume's path from the wind clock, so nothing is moved
// from outside and a paused game holds it still. The instance (rust/game/src/nodes/sim/render/
// chimney_smoke.rs): its origin the middle of the opening, its scale the opening's width in metres;
// INSTANCE_CUSTOM x strength 0-1, y tone 0 (white steam) to 1 (black), z seed 0-1, w kind.
// The mesh (chimney_smoke.gd), VERTEX: x side -1/1, y end 0 (behind) or 1 (ahead), z the puff's number.
shader_type spatial;
render_mode unshaded, blend_mix, depth_draw_never, cull_disabled, shadows_disabled, skip_vertex_transform;

#include "res://scripts/shaders/weather_wind.gdshaderinc"
#include "res://scripts/shaders/weather_clouds.gdshaderinc"
#include "res://scripts/shaders/chimney_smoke_hours.gdshaderinc"

global uniform vec4 scene_sky_color : source_color;
global uniform vec2 scene_window_clock;
// The sun's light on a cloud (scene_lighting.gd), linear.
global uniform vec3 scene_cloud_sunlight;
// The day shown (terrain.gd).
global uniform int peat_game_day;

uniform float puffs;       // of the mesh
uniform vec2 far_fade_m;   // the distance at which the smoke begins to fade out, and is gone

const float HOME = 1.0;
const float GREAT = 3.0;

// The looks: a works', a thin one (homes and small workplaces) and the great plume.
// Height gained and way downwind of the plume's end in a fair wind, its width there, and the opening
// these three are for, metres.
const vec4 SIZE[3] = {vec4(54.0, 130.0, 26.0, 1.9), vec4(6.0, 4.5, 2.6, 0.36), vec4(115.0, 330.0, 60.0, 2.37)};
// A puff's life in seconds, how thick the plume is, how early it thins out.
const vec3 BODY[3] = {vec3(44.0, 1.3, 0.8), vec3(7.0, 0.7, 1.2), vec3(130.0, 2.0, 0.75)};
const float ROUGH = 0.9;      // how torn the edge is
const float MEANDER = 0.25;   // sideways wander, in widths
const float SKY_SHARE = 0.46; // of the horizon's light that lights the smoke
const float SUN_SHARE = 0.27; // of the light on a cloud

varying vec3 plume;           // across, along (both times the end's width), and that width
varying flat vec4 puff;       // width and half length at its middle, its hash, its age 0-1
varying flat vec3 sun_across; // the sun along the quad's across and along axes, and towards us
varying flat vec3 sunlight;
varying flat vec3 body;       // tone, thickness, how early it thins out
varying float near_fade;

float hash(float n) {
	return fract(sin(n * 91.3458) * 47453.5453);
}

// The plume's middle line at age u, from the opening: it leaves upright and bends downwind.
vec3 path(float u, vec4 size, float scale, float wander) {
	float wind = weather_wind_strength();
	float t = max(u, 0.0);
	float up = size.x * scale / (0.7 + 0.3 * wind) * t * (1.15 - 0.15 * t);
	float along = size.y * scale * wind * pow(t, 1.7);
	vec2 dir = weather_wind_direction;
	vec2 across = vec2(-dir.y, dir.x) * wander * t;
	return vec3(dir.x * along + across.x, up + wander * 0.5 * t, dir.y * along + across.y);
}

float breadth(float u, float width, float end_width) {
	return mix(width * 1.15, end_width, pow(clamp(u, 0.0, 1.0), 0.85));
}

void vertex() {
	vec3 top = MODEL_MATRIX[3].xyz;
	float width = length(MODEL_MATRIX[1].xyz);
	float seed = INSTANCE_CUSTOM.z;
	float kind = INSTANCE_CUSTOM.w;
	float strength = INSTANCE_CUSTOM.x
		* (1.0 - smoothstep(far_fade_m.x, far_fade_m.y, distance(top, CAMERA_POSITION_WORLD)));
	if (abs(kind - HOME) < 0.5) {
		strength *= home_smoke_share(seed, peat_game_day, scene_window_clock.x);
	}
	int look = kind < HOME - 0.5 ? 0 : (kind > GREAT - 0.5 ? 2 : 1);
	vec4 size = SIZE[look];
	float scale = clamp(sqrt(width / size.w), 0.5, 1.3);
	float end_width = size.z * scale;
	// A whole number of lives in one wrap of the wind clock.
	float lives = round(WEATHER_WIND_PERIOD_S / BODY[look].x);
	float turn = weather_wind.x / WEATHER_WIND_PERIOD_S * lives + VERTEX.z / puffs + seed;
	float u = fract(turn);
	float born = floor(turn) + VERTEX.z * 0.618 + seed * 57.0;
	float own = hash(born);
	float half_u = 1.0 / puffs;
	float at = VERTEX.y * 2.0 - 1.0;
	float u_end = max(u + at * half_u, 0.0);
	float wander = (own - 0.5) * 2.0 * MEANDER * end_width;
	vec3 middle = top + path(u, size, scale, wander);
	vec3 behind = top + path(max(u - half_u, 0.0), size, scale, wander);
	vec3 ahead = top + path(u + half_u, size, scale, wander);
	vec3 point = VERTEX.y > 0.5 ? ahead : behind;
	vec3 tangent = normalize(ahead - behind);
	vec3 view = normalize(CAMERA_POSITION_WORLD - middle);
	vec3 across = cross(tangent, view);
	float bare = length(across);
	across = normalize(across + INV_VIEW_MATRIX[0].xyz * 0.02);
	float w_mid = breadth(u, width, end_width);
	float w_end = breadth(u_end, width, end_width);
	// Seen along its own way a piece would fold to a line: it keeps its breadth on the screen.
	vec3 along = normalize(cross(view, across));
	point += along * at * 0.5 * w_mid * (1.0 - bare) * smoothstep(0.0, half_u, u);
	vec3 world = point + across * VERTEX.x * 0.5 * w_end;

	// The window of a piece that starts behind the opening is cut there, not squeezed.
	plume = vec3(VERTEX.x, (u_end - u) / half_u, 1.0) * w_end;
	puff = vec4(w_mid, 0.5 * length(ahead - behind) + 0.5 * w_mid * (1.0 - bare), own, u);
	vec3 sun = normalize(weather_sun.xyz);
	sun_across = vec3(dot(sun, across), dot(sun, along), dot(sun, view));
	sunlight = scene_cloud_sunlight * SUN_SHARE * weather_cloud_shadow(middle, 40.0);
	body = vec3(INSTANCE_CUSTOM.y, BODY[look].y * strength, BODY[look].z);
	near_fade = smoothstep(0.5, 3.0, distance(world, CAMERA_POSITION_WORLD));
	// A chimney without smoke folds to one point behind the camera: no pixel is drawn.
	VERTEX = strength > 0.0 ? (VIEW_MATRIX * vec4(world, 1.0)).xyz : vec3(0.0, 0.0, 1.0);
	NORMAL = vec3(0.0, 0.0, 1.0);
}

float cloudy(vec2 p) {
	return 0.55 * weather_gust_layer(p) + 0.29 * weather_gust_layer(p * 2.13 + 17.3)
		+ 0.16 * weather_gust_layer(p * 4.41 + 41.9);
}

void fragment() {
	vec2 q = plume.xy / plume.z;
	// Metres over the puff's own width, so its eddies grow with it; each puff has its own.
	vec2 p = vec2(q.x * 0.5 * plume.z, q.y * puff.y) / puff.x * 2.3 + vec2(puff.z * 211.0, puff.z * 97.0);
	float n = cloudy(p);
	float age = clamp(puff.w + q.y / puffs, 0.0, 1.0);
	float torn = ROUGH * smoothstep(0.02, 0.3, age);
	float middle = 1.0 - q.x * q.x;
	float d = middle + (n - 0.5) * 2.0 * torn - 0.35 * torn * (1.0 - middle);
	float cover = smoothstep(0.05, 1.0, d) * smoothstep(0.0, 0.25, middle);
	// Neighbours' windows add up to one: the strip has no gaps and no beads.
	float window = cos(clamp(q.y, -1.0, 1.0) * PI * 0.5);
	window *= window;
	float thins = pow(1.0 - age, body.z) * (1.0 - smoothstep(0.8, 1.0, age));
	// Laid over each other, two pieces cover what one would: (1 - a)^w1 (1 - a)^w2 = 1 - a.
	float whole = clamp(body.y * cover * thins * near_fade, 0.0, 0.97);
	ALPHA = 1.0 - pow(1.0 - whole, window);

	// Light: the sky's from all round, the sun's on the side turned to it and through the thin parts.
	float relief = cloudy(p + sun_across.xy * 0.35) - n;
	float lit = clamp(0.55 + 0.45 * dot(vec2(q.x, 0.35), sun_across.xy) + 0.15 * sun_across.z - relief * 1.6, 0.05, 1.3);
	float glow = 1.0 + 0.8 * pow(max(-sun_across.z, 0.0), 6.0);
	// Below the horizon the ground gives nothing back and the sky's blue goes over the horizon's grey.
	// No published light says this: the ground's and the clouds' own are both too bright by night.
	vec3 night = mix(vec3(0.56, 0.60, 0.80), vec3(1.0), smoothstep(-8.0, 4.0, scene_window_clock.y));
	vec3 albedo = mix(vec3(0.94, 0.95, 0.96), vec3(0.075, 0.07, 0.068), pow(body.x, 0.6));
	// Dark smoke greys as it thins, or its end would only deepen the sky's blue.
	albedo = max(albedo, vec3(0.5 * smoothstep(0.25, 0.9, age)));
	// Light from the whole sky and the ground: greyer than the horizon.
	vec3 horizon = mix(scene_sky_color.rgb, vec3(dot(scene_sky_color.rgb, vec3(0.2126, 0.7152, 0.0722))), 0.6);
	vec3 sky = horizon * night * SKY_SHARE * (0.86 + 0.14 * middle - relief * 0.35);
	ALBEDO = albedo * (sky + sunlight * lit * glow);
}
