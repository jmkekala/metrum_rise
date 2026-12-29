// SPDX-License-Identifier: GPL-3.0-or-later
shader_type spatial;
render_mode depth_draw_opaque, cull_back, diffuse_burley, specular_schlick_ggx;

// The water scooter from near (docs/vehicles.md "Water scooter"): what each face is made of, and what some
// summers on a brown lake have done to it. COLOR is a face's own colour and in alpha (kind + 1) / 16, the
// kinds as in its model's script. All of it is worked out at the pixel from the model's own metres, so it
// stays on the hull; the origin lies at the still waterline. Grain finer than a pixel fades out.

const int GELCOAT = 0;
const int VINYL = 1;
const int SOFT = 2;
const int STEEL = 3;
const int PLASTIC = 4;
const int CLEAR = 5;

uniform float specular = 0.5;
// How worn it is, 0 new to 1.
uniform float worn = 1.0;
// What a lake with peat round it leaves where it dries, linear.
uniform vec3 lake_film = vec3(0.150, 0.095, 0.042);

varying vec3 place;
varying vec3 up_of;
varying flat int made_of;

#define STANDARD_LIGHT_DIFFUSE_BURLEY
#include "res://scripts/shaders/standard_light.gdshaderinc"
#include "res://scripts/shaders/street_lamp_light.gdshaderinc"
#include "res://scripts/shaders/driven_stuff.gdshaderinc"
#include "res://scripts/shaders/water_reflection.gdshaderinc"

void vertex() {
	place = VERTEX;
	up_of = NORMAL;
	made_of = int(round(COLOR.a * 16.0)) - 1;
}

// Hairlines about `size` metres apart, drawn out along the hull; 1 on a line.
float hairlines(vec3 p, float size, float kept, float pixel) {
	float line = stuff_noise(vec3(p.x / size, p.y / size, p.z / (size * 45.0)));
	float broken = smoothstep(kept, kept + 0.12, stuff_noise(p * vec3(3.0, 5.0, 1.7) + 9.0));
	return smoothstep(0.78, 0.88, line) * broken * stuff_seen(size * 1.5, pixel);
}

void fragment() {
	// In a lake's mirror nothing under the water is seen.
	if (water_reflection_clipped((INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz, CAMERA_VISIBLE_LAYERS)) {
		discard;
	}
	vec3 p = place;
	vec3 n = normalize(up_of);
	float pixel = max(length(dFdx(VERTEX)), length(dFdy(VERTEX)));
	float broad = stuff_noise(p * 3.3);
	float mid = stuff_noise(p * 15.0);
	float fine = stuff_noise(p * 70.0);
	float upright = 1.0 - smoothstep(0.35, 0.75, abs(n.y));
	vec3 albedo = COLOR.rgb;
	float roughness = 0.5;
	float metallic = 0.0;
	float height = 0.0;
	// The lake's film: a tide line round the hull, thinner below it where the water rubs, and runs from
	// above that dried on their way down.
	float line_y = 0.075 + 0.05 * (broad - 0.5) + 0.018 * (mid - 0.5);
	float tide = smoothstep(line_y + 0.055, line_y - 0.01, p.y) * mix(0.55, 1.0, smoothstep(-0.16, line_y, p.y));
	float run = stuff_noise(vec3(p.x * 46.0, p.y * 2.6, p.z * 46.0));
	float runs = upright * smoothstep(0.60, 0.88, run) * smoothstep(0.35, 0.7, broad) * stuff_seen(0.02, pixel);
	float film = worn * clamp(0.42 * tide * (0.7 + 0.6 * mid) + 0.34 * runs, 0.0, 0.7);
	// Where spray dried on what faces up: rings of single drops.
	float drops = smoothstep(0.70, 0.80, stuff_noise(p * 58.0)) - 0.7 * smoothstep(0.80, 0.90, stuff_noise(p * 58.0));
	drops *= smoothstep(0.3, 0.8, n.y) * smoothstep(0.38, 0.62, broad) * stuff_seen(0.018, pixel) * worn;
	if (made_of == GELCOAT) {
		// Lacquer over glass fibre: it gleams where it is whole, and is chalky where the sun lies on it.
		float light_paint = smoothstep(0.2, 0.5, albedo.g);
		float chalk = worn * smoothstep(0.2, 0.95, n.y) * (0.35 + 0.65 * broad);
		albedo *= mix(1.0, 0.90 + 0.10 * broad, worn);
		albedo = mix(albedo, albedo * vec3(1.0, 0.955, 0.84), chalk * light_paint);
		float grime = smoothstep(0.78, 0.22, p.y) * (0.45 + 0.55 * smoothstep(0.35, 0.75, broad + 0.3 * (mid - 0.5)));
		albedo = mix(albedo, albedo * vec3(0.66, 0.57, 0.42), worn * light_paint * (0.20 + 0.66 * grime));
		albedo = mix(albedo, vec3(dot(albedo, vec3(0.3, 0.6, 0.1))) * 1.25, 0.22 * chalk * (1.0 - light_paint));
		// Jetties and beaches have been at the sides and at the bow.
		float scuffed = smoothstep(0.42, 0.10, p.y) * (0.5 + 0.5 * smoothstep(0.9, 1.5, p.z));
		float scratch = worn * hairlines(p, 0.0035, 0.60 - 0.18 * scuffed, pixel);
		float rubbed = worn * scuffed * smoothstep(0.60, 0.78, stuff_noise(p * vec3(9.0, 16.0, 3.5) + 4.0));
		albedo = mix(albedo, mix(vec3(0.27, 0.28, 0.28), vec3(0.36, 0.33, 0.28), light_paint), 0.5 * scratch + 0.20 * rubbed);
		roughness = 0.17 + 0.05 * mid + 0.26 * chalk + 0.25 * scratch + 0.22 * rubbed;
		height = 0.0007 * stuff_noise(p * 2.6) - 0.00005 * scratch;
	} else if (made_of == VINYL) {
		// The saddle: sat smooth and pale on top, creased where it bends, its grain left at the sides.
		float sat = worn * smoothstep(0.45, 0.95, n.y) * smoothstep(0.15, 0.95, broad + 0.12 * (mid - 0.5));
		float pores = stuff_noise(p * 480.0) * stuff_seen(0.0021, pixel);
		vec3 bent = p * vec3(5.0, 9.0, 34.0) + 1.6 * vec3(broad, mid, broad);
		float crease = 1.0 - smoothstep(0.0, 0.30, abs(stuff_noise(bent) - 0.5));
		crease *= worn * smoothstep(0.45, 0.70, stuff_noise(p * 5.0 + 3.0)) * stuff_seen(0.012, pixel);
		albedo *= 0.82 + 0.30 * broad;
		albedo = mix(albedo, albedo * 1.7 + vec3(0.024, 0.018, 0.011), 0.75 * sat);
		albedo *= 1.0 - 0.14 * crease;
		roughness = 0.66 - 0.20 * sat + 0.10 * mid;
		height = 0.00011 * pores * (1.0 - 0.6 * sat) - 0.0005 * crease;
		film *= 0.5;
	} else if (made_of == SOFT) {
		// Foam mats and the rubber round the edge, grey with sun and with dust in their pores.
		float pores = stuff_noise(p * 300.0) * stuff_seen(0.0033, pixel);
		albedo *= 0.85 + 0.35 * broad;
		albedo = mix(albedo, vec3(0.105, 0.098, 0.084), worn * (0.16 + 0.30 * smoothstep(0.4, 0.9, mid) * max(n.y, 0.0)));
		roughness = 0.88 + 0.08 * mid;
		height = 0.00025 * pores;
	} else if (made_of == STEEL) {
		float streak = mix(0.5, stuff_noise(p * vec3(650.0, 650.0, 20.0)), stuff_seen(0.0022, pixel));
		albedo = vec3(0.46, 0.45, 0.43) * (1.1 - 0.18 * streak - 0.22 * worn * mid);
		metallic = 0.55;
		roughness = 0.36 + 0.12 * streak + 0.18 * worn * mid;
		film *= 0.6;
	} else if (made_of == PLASTIC) {
		// Moulded black: a leathery grain that greys in the sun.
		float grain = stuff_noise(p * 520.0) * stuff_seen(0.0019, pixel);
		albedo = albedo * (0.9 + 0.3 * broad) + 0.014 * worn * max(n.y, 0.0) * (0.5 + mid);
		roughness = 0.52 + 0.14 * mid;
		height = 0.00014 * grain;
	} else if (made_of == CLEAR) {
		roughness = 0.07 + 0.10 * worn * mid;
		film *= 0.4;
	}
	albedo = mix(albedo, lake_film, film);
	albedo = mix(albedo, vec3(0.42, 0.40, 0.35), 0.05 * drops);
	roughness = mix(roughness, 0.72, clamp(film * 1.1, 0.0, 1.0));
	roughness = clamp(roughness + 0.18 * drops, 0.05, 1.0);
	metallic *= 1.0 - film;
	// Under the tide line it is wet and gleams.
	float wet = smoothstep(0.05, -0.01, p.y + 0.02 * (mid - 0.5));
	albedo *= 1.0 - 0.22 * wet;
	roughness = mix(roughness, 0.24, 0.75 * wet);
	ALBEDO = albedo;
	ROUGHNESS = roughness;
	METALLIC = metallic;
	NORMAL = stuff_bend(NORMAL, VERTEX, height);
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	EMISSION += ALBEDO * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL, NORMAL_MAP,
		NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
}
