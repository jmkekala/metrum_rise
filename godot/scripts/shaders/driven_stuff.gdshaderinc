// SPDX-License-Identifier: GPL-3.0-or-later
// What the driven close-up is made of. The third id byte of each face (tools/driven_closeup.py,
// STUFF) names it. The points are the model's own in metres, before wheels turn or springs move,
// so the grain stays on the car. Detail finer than a pixel fades out.

const int STUFF_RUBBER = 1;
const int STUFF_METAL = 2;
const int STUFF_PAINT = 3;
const int STUFF_PLASTIC = 4;
const int STUFF_CLOTH = 5;
const int STUFF_LENS = 6;
const int STUFF_REFLECTOR = 7;
const int STUFF_SKIN = 8;
// A working machine's: paint whose dirt is in its picture, black painted steel, brush bristles, hoses.
const int STUFF_WORK_PAINT = 9;
const int STUFF_BLACK_STEEL = 10;
const int STUFF_BRISTLE = 11;
const int STUFF_HOSE = 12;

// How dirty the car is, 0 to 1, and with what, linear (car_dirt.gd).
uniform float car_dirt = 0.35;
uniform vec3 car_dirt_tint = vec3(0.17, 0.145, 0.115);
// While it is washed: the model's Z that the brushes have cleaned it up to.
uniform float car_washed_to = -100.0;

float stuff_hash(vec3 p) {
	p = fract(p * 0.1031);
	p += dot(p, p.zyx + 31.32);
	return fract((p.x + p.y) * p.z);
}

float stuff_noise(vec3 p) {
	vec3 i = floor(p);
	vec3 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	vec4 low = vec4(stuff_hash(i), stuff_hash(i + vec3(1.0, 0.0, 0.0)), stuff_hash(i + vec3(0.0, 1.0, 0.0)),
		stuff_hash(i + vec3(1.0, 1.0, 0.0)));
	vec4 high = vec4(stuff_hash(i + vec3(0.0, 0.0, 1.0)), stuff_hash(i + vec3(1.0, 0.0, 1.0)),
		stuff_hash(i + vec3(0.0, 1.0, 1.0)), stuff_hash(i + vec3(1.0, 1.0, 1.0)));
	vec4 z = mix(low, high, f.z);
	vec2 y = mix(z.xz, z.yw, f.x);
	return mix(y.x, y.y, f.y);
}

// 1 while a pattern `size` metres across is drawn over at least two pixels, 0 under one.
float stuff_seen(float size, float pixel) {
	return smoothstep(1.0, 2.5, size / max(pixel, 1e-6));
}

// `normal` bent by a height in metres that varies over the surface.
vec3 stuff_bend(vec3 normal, vec3 view, float height) {
	vec3 dx = dFdx(view);
	vec3 dy = dFdy(view);
	vec3 a = cross(dy, normal);
	vec3 b = cross(normal, dx);
	float area = dot(dx, a);
	vec3 slope = sign(area) * (dFdx(height) * a + dFdy(height) * b);
	return normalize(max(abs(area), 1e-12) * normal - slope);
}

void stuff_surface(int kind, vec3 p, vec3 n, vec3 w, vec3 view, inout vec3 albedo, inout float roughness,
		inout float metallic, inout float ao, inout vec3 normal) {
	float pixel = max(length(dFdx(view)), length(dFdy(view)));
	float broad = stuff_noise(p * 3.1);
	float mid = stuff_noise(p * 17.0);
	// Road dirt: thrown up from below, more behind the wheels than elsewhere.
	float dirt = smoothstep(1.05, 0.30, p.y + 0.45 * (broad - 0.5)) * (0.55 + 0.45 * mid);
	float left = smoothstep(-0.12, 0.12, p.z - car_washed_to + 0.3 * (mid - 0.5));
	dirt *= smoothstep(0.0, 0.35, car_dirt) * left;
	vec3 DUST = car_dirt_tint;
	float height = 0.0;
	if (kind == STUFF_RUBBER) {
		float r = length(w.yz);
		float across = abs(w.x);
		float turn = atan(w.y, w.z);
		float tread = smoothstep(0.335, 0.342, r);
		// Blocks between slanted cuts, staggered from rib to rib.
		float rib = floor(across / 0.036);
		float cut = abs(fract(turn * 60.0 / TAU + 0.5 * rib + across * 9.0) - 0.5);
		float groove = 1.0 - smoothstep(0.05, 0.11, cut);
		groove *= tread * stuff_seen(0.009, pixel);
		// The wall: rings by the bead and the shoulder, and a band of raised marks between them.
		float wall = 1.0 - tread;
		float rings = smoothstep(0.6, 1.0, cos((r - 0.24) * TAU / 0.021)) * (1.0 - smoothstep(0.004, 0.02, min(abs(r - 0.243), abs(r - 0.318))));
		float marks = step(0.45, stuff_hash(vec3(floor(turn * 90.0 / TAU), 3.0, 7.0))) * step(0.28, fract(turn * 90.0 / TAU))
			* step(0.272, r) * step(r, 0.292) * step(0.35, fract(turn * 3.0 / TAU + 0.1));
		height = -0.004 * groove + wall * stuff_seen(0.006, pixel) * (0.0012 * rings + 0.0007 * marks);
		albedo = mix(vec3(0.030, 0.030, 0.031), vec3(0.052, 0.050, 0.047), mid);
		albedo *= 1.0 - 0.65 * groove;
		albedo += wall * 0.012 * marks * stuff_seen(0.006, pixel);
		float dusty = mix(0.14 + 0.32 * broad, 0.30, tread) * (0.6 + 0.4 * mid);
		albedo = mix(albedo, DUST, dusty * (1.0 - groove));
		roughness = 0.80 + 0.14 * mid;
		ao *= 1.0 - 0.5 * groove;
	} else if (kind == STUFF_METAL) {
		// Drawn along the car, or round the wheel.
		float r = length(w.yz);
		bool on_wheel = r > 0.0001;
		vec3 along = on_wheel ? vec3(r * 900.0, atan(w.y, w.z) * 6.0, w.x * 60.0) : p * vec3(700.0, 700.0, 14.0);
		float streak = mix(0.5, stuff_noise(along), stuff_seen(0.0022, pixel));
		roughness = clamp(0.30 + 0.16 * streak + 0.14 * mid, 0.05, 1.0);
		albedo *= 0.80 + 0.14 * streak + 0.10 * broad;
		height = 0.00006 * streak;
		if (on_wheel) {
			// Brake dust gathers in the hollows.
			float dust = clamp(0.20 + 0.55 * smoothstep(0.112, 0.062, abs(w.x)) + 0.25 * (broad - 0.5), 0.0, 0.85);
			albedo = mix(albedo, vec3(0.055, 0.048, 0.042), dust);
			metallic *= 1.0 - 0.75 * dust;
			roughness = mix(roughness, 0.85, dust);
		}
	} else if (kind == STUFF_PAINT) {
		// The sheet is not dead flat, and lacquer has a fine skin.
		height = 0.0009 * stuff_noise(p * 2.3) + 0.000010 * stuff_noise(p * 420.0) * stuff_seen(0.0024, pixel);
		albedo *= 0.94 + 0.10 * broad;
		float film = 0.62 * dirt * smoothstep(0.95, 0.35, p.y) + 0.05 * mid;
		albedo = mix(albedo, DUST, film);
		roughness = mix(roughness - 0.06 + 0.10 * mid, 0.82, clamp(film * 1.3, 0.0, 1.0));
	} else if (kind == STUFF_PLASTIC) {
		float grain = stuff_noise(p * 620.0) * stuff_seen(0.0016, pixel);
		height = 0.00016 * grain;
		// Black trim greys in the sun.
		albedo = albedo * (0.9 + 0.35 * broad) + 0.010 * max(n.y, 0.0);
		albedo = mix(albedo, DUST, 0.45 * dirt);
		roughness = 0.58 + 0.18 * mid + 0.12 * dirt;
	} else if (kind == STUFF_CLOTH) {
		vec3 thread = p * 420.0;
		float weave = (sin(thread.x + thread.y) * sin(thread.z - thread.y)) * stuff_seen(0.012, pixel);
		height = 0.00025 * weave;
		albedo *= 0.82 + 0.30 * broad + 0.12 * (mid - 0.5) + 0.10 * weave;
		roughness = 0.92;
	} else if (kind == STUFF_LENS) {
		// Moulded flutes, with a darker square grid behind them.
		float flutes = cos(p.x * TAU / 0.014);
		float rows = cos(p.y * TAU / 0.024);
		float seen = stuff_seen(0.010, pixel);
		height = seen * (0.0009 * flutes + 0.0006 * rows);
		albedo *= mix(0.72, 0.50 + 0.30 * smoothstep(-0.9, 0.2, flutes) * smoothstep(-0.95, 0.0, rows) + 0.14 * flutes, seen);
		roughness = 0.12;
	} else if (kind == STUFF_REFLECTOR) {
		// The soft ribs of a pressed reflector.
		height = 0.0006 * stuff_seen(0.018, pixel) * cos(p.x * TAU / 0.018);
		albedo *= 0.92;
		roughness = 0.22;
	} else if (kind == STUFF_SKIN) {
		albedo *= 0.92 + 0.14 * mid;
		roughness = 0.62;
	} else if (kind == STUFF_WORK_PAINT) {
		// Scoured dull, with fine lines where water ran down the upright sheets.
		float upright = 1.0 - smoothstep(0.3, 0.7, abs(n.y));
		float line = stuff_noise(vec3(p.x * 150.0, p.y * 5.0, p.z * 150.0));
		float drip = upright * smoothstep(0.66, 0.92, line) * smoothstep(0.35, 0.75, stuff_noise(p * vec3(7.0, 2.0, 7.0)))
			* stuff_seen(0.007, pixel);
		float speck = smoothstep(0.76, 0.90, stuff_noise(p * 95.0)) * smoothstep(1.6, 0.9, p.y) * stuff_seen(0.010, pixel);
		float film = clamp(0.30 * drip + 0.45 * speck + 0.07 * mid + 0.55 * dirt * smoothstep(1.0, 0.45, p.y), 0.0, 0.7);
		albedo = mix(albedo * (0.95 + 0.08 * broad), DUST * 0.8, film);
		roughness = clamp(roughness + 0.08 * mid + 0.4 * film, 0.0, 1.0);
		height = 0.0009 * stuff_noise(p * 2.3) + 0.00005 * stuff_noise(p * 260.0) * stuff_seen(0.0038, pixel);
	} else if (kind == STUFF_BLACK_STEEL) {
		// Dust lies on what faces up, and stones have chipped the paint.
		float dust = (0.05 + 0.30 * smoothstep(0.5, 1.0, n.y) * (0.4 + 0.8 * broad)) * (0.6 + 0.6 * mid);
		float chip = smoothstep(0.80, 0.84, stuff_noise(p * 130.0)) * smoothstep(0.45, 0.62, broad) * stuff_seen(0.006, pixel);
		albedo = mix(albedo, DUST * 1.15, dust);
		albedo = mix(albedo, vec3(0.20, 0.16, 0.13), 0.8 * chip);
		roughness = clamp(0.48 + 0.10 * mid + 1.2 * dust, 0.0, 1.0);
		height = 0.00010 * stuff_noise(p * 190.0) * stuff_seen(0.0050, pixel);
	} else if (kind == STUFF_BRISTLE) {
		// Dark in the thick of the brush, dusty at the tips.
		albedo *= 0.62 + 0.45 * smoothstep(0.27, 0.12, p.y);
		albedo = mix(albedo, DUST * 1.3, 0.45 * smoothstep(0.10, 0.0, p.y));
		roughness = 0.75;
	} else if (kind == STUFF_HOSE) {
		albedo = mix(albedo * (0.8 + 0.4 * broad), DUST, 0.05 + 0.13 * mid * smoothstep(0.2, 0.9, n.y));
		roughness = 0.55 + 0.2 * mid;
	}
	// What soft ground throws up: caked low down, climbing with the amount, spatter above that.
	float thrown = smoothstep(0.25, 1.0, car_dirt);
	bool inside = kind == STUFF_CLOTH || kind == STUFF_SKIN || (kind == STUFF_PLASTIC && p.y > 0.75);
	if (thrown > 0.0 && !inside) {
		// Ragged at every size, and drawn out along the car, the way it flew.
		vec3 flown = p * vec3(1.0, 1.0, 0.45);
		float fine = stuff_noise(flown * 62.0);
		float finest = mix(0.5, stuff_noise(flown * 170.0), stuff_seen(0.006, pixel));
		float edge = p.y + 0.34 * (broad - 0.5) + 0.22 * (stuff_noise(flown * 9.0) - 0.5)
			+ 0.16 * (mid - 0.5) + 0.14 * (fine - 0.5) + 0.10 * (finest - 0.5);
		float line = mix(0.18, 0.92, thrown);
		float caked = smoothstep(line + 0.03, line - 0.05, edge);
		// Spatter thins out upwards, and a thin film of the same lies under it.
		float reach = smoothstep(line + 0.75, line - 0.05, p.y + 0.3 * (broad - 0.5)) * smoothstep(0.0, 0.5, thrown);
		float drops = smoothstep(0.0, 0.05, fine * 0.45 + finest * 0.55 - mix(0.86, 0.56, reach)) * step(0.01, reach);
		float haze = 0.35 * reach * reach * (0.6 + 0.4 * mid);
		float mud = max(max(caked * (0.90 + 0.10 * finest), 0.9 * drops), haze) * smoothstep(0.0, 0.2, thrown) * left;
		// Glass and lamps are wiped, more or less.
		mud *= kind == 0 || kind == STUFF_LENS || kind == STUFF_REFLECTOR ? 0.45 : 0.94;
		albedo = mix(albedo, DUST * (0.72 + 0.28 * mid + 0.28 * finest), mud);
		roughness = mix(roughness, 0.92, mud);
		metallic *= 1.0 - mud;
		height += 0.0016 * mud * (0.6 * fine + 0.4 * finest) * stuff_seen(0.016, pixel);
	}
	normal = stuff_bend(normal, view, height);
}
