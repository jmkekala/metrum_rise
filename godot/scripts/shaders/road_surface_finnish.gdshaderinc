// SPDX-License-Identifier: GPL-3.0-or-later
// Finnish road surface (`ROAD-56`, docs/roads.md): stone-mastic asphalt whose whole look follows one
// condition value per stretch, and the gravel roads' crushed rock (`ROAD-148`).
//
// road_m is (metres along the road, signed metres across it from the centreline) on road
// stretches. Junction asphalt has no such coordinates (road_space false): it keeps the stone and
// tone and drops everything laid out along lanes. Stone and tone are anchored in world XZ on both,
// so a stretch and its junction share them without a seam.
//
// fr_asphalt's map is asphalt_grain.png (linear RGBA8, repeating): R stone tone / 2 (mean 0.5), GB
// micro slopes, A a soft tone field for a larger tile. fr_gravel_surface's is aggregate_packed.png.
// Two texture reads, no loops: O(1) per fragment.

float fr_hash(float x) {
	float p = fract(x * 0.1031);
	p *= p + 33.33;
	return fract(p * (p + p));
}

float fr_noise(float x) {
	float i = floor(x);
	float f = fract(x);
	return mix(fr_hash(i), fr_hash(i + 1.0), f * f * (3.0 - 2.0 * f));
}

// 2D value noise in 0..1 for blotches anchored in the world.
float fr_noise2(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	vec2 u = f * f * (3.0 - 2.0 * f);
	float h00 = fr_hash(i.x * 57.0 + i.y * 113.0);
	float h10 = fr_hash(i.x * 57.0 + 57.0 + i.y * 113.0);
	float h01 = fr_hash(i.x * 57.0 + i.y * 113.0 + 113.0);
	float h11 = fr_hash(i.x * 57.0 + 57.0 + i.y * 113.0 + 113.0);
	return mix(mix(h00, h10, u.x), mix(h01, h11, u.x), u.y);
}

// GGX sun specular for the road materials' light(): their diffuse is paving_diffuse, and without
// this asphalt has no sheen toward a low sun.
vec3 fr_sun_specular(vec3 n, vec3 l, vec3 v, float roughness, vec3 light_color, float attenuation) {
	vec3 h = normalize(l + v);
	float nl = max(dot(n, l), 0.0);
	float nv = max(dot(n, v), 1.0e-4);
	float nh = max(dot(n, h), 0.0);
	float lh = max(dot(l, h), 0.0);
	float alpha = max(roughness * roughness, 0.002);
	float a2 = alpha * alpha;
	float denom = nh * nh * (a2 - 1.0) + 1.0;
	float k = alpha * 0.5;
	float visibility = 0.25 / ((nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
	float fresnel = 0.04 + 0.96 * pow(1.0 - lh, 5.0);
	return light_color * attenuation * nl * a2 / (PI * denom * denom) * visibility * fresnel;
}

// Manhole covers in the lanes and drain grates in the gutters of road stretches, one candidate
// of each per cell along the road.
void fr_street_fittings(bool road_space, float s, float l, float half_width, float lane_width,
		float aa, inout vec3 albedo, inout float roughness, inout float height_m, out vec4 drain) {
	drain = vec4(0.0, 0.0, 1.0, 0.0);
	if (!road_space) {
		return;
	}
	// Manholes: a 0.62 m cast-iron cover in a lighter frame, on the centreline or a lane centre.
	float mc = floor(s / 43.0);
	// Rounded before the adds as the grates' key below: a wheel is heard on it (gutter_api.rs).
	float mkey = max(0.0, mc * 7.7);
	float m0 = fr_hash(mkey + 3.0);
	float m1 = fr_hash(mkey + 41.0);
	float ml = m1 < 0.35 ? 0.0 : (m1 < 0.68 ? 1.0 : -1.0) * min(lane_width * 0.5, half_width * 0.5);
	vec2 mq = vec2(s - (mc * 43.0 + 6.0 + m0 * 31.0), l - ml);
	float mr = length(mq);
	float present = step(m0, 0.55);
	float cover = (1.0 - smoothstep(0.31 - aa, 0.31 + aa, mr)) * present;
	float frame = (1.0 - smoothstep(0.37 - aa, 0.37 + aa, mr)) * present - cover;
	// Raised diamond tread on the cover, faded where tyres polish it.
	vec2 tread = abs(fract(vec2(mq.x + mq.y, mq.x - mq.y) * 7.0) - 0.5);
	float boss = step(0.32, max(tread.x, tread.y)) * (1.0 - smoothstep(0.012, 0.03, aa));
	vec3 iron = vec3(0.045, 0.042, 0.040) * (1.0 + 0.35 * boss);
	albedo = mix(albedo, iron, cover);
	albedo = mix(albedo, vec3(0.075, 0.072, 0.068), frame);
	roughness = mix(roughness, 0.55 - 0.15 * boss, cover);
	height_m += -0.008 * (cover + frame) + 0.002 * boss * cover;
	// Drain grates: 0.5 m x 0.4 m in the gutter, bars across the flow.
	float gc = floor(s / 37.0);
	// Road stations are nonnegative. Round the product before either add, as on the CPU.
	float key = max(0.0, gc * 9.1);
	float g0 = fr_hash(key + 11.0);
	float g1 = fr_hash(key + 83.0);
	float gl = (g1 > 0.5 ? 1.0 : -1.0) * (half_width - 0.24);
	vec2 gq = vec2(s - (gc * 37.0 + 3.0 + g0 * 31.0), l - gl);
	drain = vec4(gq, g0, g1);
	float grate_box = max(abs(gq.x) - 0.25, abs(gq.y) - 0.20);
	float grate = (1.0 - smoothstep(-aa, aa, grate_box)) * step(g0, 0.65) * step(2.5, half_width);
	float slot = (1.0 - smoothstep(-aa, aa, max(abs(gq.x) - 0.21, abs(gq.y) - 0.16)))
		* step(0.45, fract(gq.x / 0.05)) * (1.0 - smoothstep(0.008, 0.02, aa));
	albedo = mix(albedo, mix(vec3(0.05, 0.047, 0.044), vec3(0.008), slot), grate);
	roughness = mix(roughness, 0.6, grate);
	height_m += -0.015 * grate - 0.02 * slot * grate;
}

// Signed distance to a rectangle of half size `half_size` with corners rounded by `radius`.
float fr_rounded_box(vec2 q, vec2 half_size, float radius) {
	vec2 e = abs(q) - half_size + radius;
	return length(max(e, 0.0)) + min(max(e.x, e.y), 0.0) - radius;
}

// L3 zebra paint over the already sampled stones. Paint is applied after patches, seals and
// fittings, as a crossing is repainted over them; only cracks break through it. Look-dev targets
// (local Commons and street photos): Jyväskylä's exposed pinholes, Okkerinkatu's and
// Mustinlammenkatu's streaky tyre wear, Nummikatu's fresh paint, doubled bars where a repaint
// missed the old one. Optical values, not photometric measurements.
void fr_zebra_paint(vec4 crossing, vec2 world_xz, float lane_width, float aa, vec4 aggregate,
		vec4 coarse, float crack, inout vec3 albedo, inout float roughness, inout vec2 micro_slope) {
	float age = clamp(crossing.z - 1.0, 0.0, 1.0);
	float h = fract(age * 13.7 + 0.37);
	// Fade the 1/32 m chip cells toward their mean before they become subpixel (aa is half
	// a pixel footprint). Aggregate itself already has mip filtering.
	float chips = mix(0.5, fr_noise2(world_xz * 32.0), 1.0 - smoothstep(1.0 / 128.0, 1.0 / 64.0, aa));
	// Bars 0.5 x 2.5 m on a 1 m pitch, centred at 0.25 m: x is folded to the nearest bar, so the
	// fold falls mid-gap. Sprayed paint has corners rounded by about 4 cm and fades over about a
	// centimetre of overspray, kept inside the nominal bar so the crossing's mesh edge never cuts it.
	vec2 q = vec2(mod(crossing.x + 0.25, 1.0) - 0.5, crossing.y);
	float soft = 0.008 + aa;
	float erosion = (0.002 + 0.012 * age) * chips;
	float bar = 1.0 - smoothstep(-2.0 * soft, 0.0, fr_rounded_box(q, vec2(0.25, 1.25), 0.04) + erosion);
	// Some repaints miss the old bars by a few centimetres, either way and per bar, across and
	// along, leaving the old paint's edge beside the new one: faint, and worn further than the bar
	// over it. A constant offset read as an embossed drop shadow, not as old paint.
	float ghost = 0.0;
	if (h > 0.62) {
		float k = floor(crossing.x + 0.25);
		float shift = fr_hash(k * 3.17 + h * 41.0) - 0.5;
		float slide = fr_hash(k * 5.31 + h * 17.0) - 0.5;
		vec2 g = vec2(crossing.x - 0.25 - k - shift * 0.14, crossing.y - slide * 0.30);
		ghost = 1.0 - smoothstep(-2.0 * soft, 0.0, fr_rounded_box(g, vec2(0.25, 1.25), 0.05) + erosion);
	}
	// Studded tyres thin the paint in two bands per lane, 1.8 m track width, in streaks that run
	// with the traffic: a worn bar fades and speckles down to the stones, never to a clean cut.
	float lane_l = mod(crossing.w, lane_width) - lane_width * 0.5;
	float wheels = 1.0 - smoothstep(0.18, 0.46, abs(abs(lane_l) - 0.90));
	float streak = fr_noise2(vec2(crossing.x * 14.0, crossing.y * 0.9) + h * 31.0);
	float wear = age * (0.15 + 0.75 * wheels) * (0.50 + 1.00 * streak);
	float grain = aggregate.r * 0.65 + coarse.r * 0.35;
	float intact = mix(0.2, 1.0, smoothstep(wear - 0.18, wear + 0.18, grain + chips * 0.2));
	float old_wear = wear + 0.45;
	float old_paint = 0.30 * ghost * smoothstep(old_wear - 0.18, old_wear + 0.18, grain + chips * 0.2);
	float paint = max(bar * intact, old_paint) * (1.0 - crack);
	// The new film smooths the stones' micro relief. It adds no height: a 2 mm step over the
	// centimetre of soft edge became a slope in fr_relief_normal and shaded one side of every bar
	// like an embossed bevel.
	float film = bar * intact * (1.0 - crack);
	// Linear off-white, about 2 mm optical film over most of the substrate micro relief; the
	// stones under it give the sprayed speckle.
	vec3 white = vec3(0.68, 0.67, 0.63) * (1.0 - 0.20 * age) * (0.92 + 0.16 * grain);
	albedo = mix(albedo, white, paint);
	roughness = mix(roughness, 0.56 + 0.16 * age, paint);
	micro_slope *= 1.0 - 0.35 * film;
}

// Share of a pixel footprint_m wide that a line of half width radius_m covers at distance d. A line
// thinner than a pixel fades instead of staying a pixel wide.
float fr_band(float d, float radius_m, float footprint_m) {
	return clamp((min(d + footprint_m * 0.5, radius_m) - max(d - footprint_m * 0.5, -radius_m))
		/ footprint_m, 0.0, 1.0);
}

// condition is the stretch's one state, 0 worn out to 1 newly surfaced (road_condition in
// rust/sim/src/simulation/network/render/road/mod.rs). It alone decides how bad the road is; hashes only
// place the damage. half_width is half the carriageway, centred on road_m.y = 0, parking lanes and a
// median included. lane_l is the lateral position across the traffic lanes from their left edge,
// parking lanes and a median left out, so wheel tracks and paving joints follow the lanes. traffic
// in 0..1 scales the studded-tyre ruts, town in 0..1 what only streets have: covers, drains and
// trenches. bare is 1 where the near side ends in a gravel shoulder, 0 at a kerb; stone_hue turns the
// stones from warm (-1) to cool (1). footprint_m is a pixel's size along and across the road.
// dirt in 0..1 is the winter's sand lying about, swept in 0..1 how far a sweeper has taken it here.
// height_m is optical relief for fr_relief_normal, not geometry.
void fr_asphalt(sampler2D grain_map, vec2 world_xz, vec2 road_m, bool road_space,
		float half_width, float lane_l, float lanes, float lane_width, float traffic, float town,
		float bare, float condition, float stone_hue, float wetness, float dirt, float swept, vec2 footprint_m, vec4 crossing,
		out vec3 albedo, out float roughness, out float height_m, out vec2 micro_slope,
		out float water, out vec4 drain) {
	float s = road_m.x;
	float l = road_m.y;
	float a = 1.0 - clamp(condition, 0.0, 1.0);
	float w = clamp(wetness, 0.0, 1.0);
	vec2 px = max(footprint_m, vec2(0.0005));
	vec4 grain = texture(grain_map, world_xz / 1.6);
	// Single stones melt into the road's own grey as a pixel's finer side grows from half a
	// centimetre to a few: the mips alone leave a speckle that reads as noise from a roof's height,
	// while a driver's flat view keeps its grain further out.
	vec2 across = dFdx(world_xz);
	vec2 down = dFdy(world_xz);
	float finer = abs(across.x * down.y - across.y * down.x)
		/ max(max(length(across), length(down)), 1.0e-6);
	grain.rgb = mix(grain.rgb, vec3(0.5), smoothstep(0.006, 0.024, finer));
	// The tone field on a turned 23 m tile: a street grid along the axes never repeats along itself.
	float tone = texture(grain_map, vec2(0.883 * world_xz.x - 0.469 * world_xz.y,
		0.469 * world_xz.x + 0.883 * world_xz.y) / 23.0).a - 0.5;

	// Bitumen fades from near black to the grey of its stones, which stand out more as it wears off.
	float level = mix(0.062, 0.190, pow(a, 0.85)) * (1.0 + 0.32 * tone);
	float stones = (grain.r - 0.5) * 2.0 * mix(0.60, 1.0, a);
	roughness = 0.90 - 0.06 * a;
	height_m = 0.0;
	float crack = 0.0;
	float seal = 0.0;
	float grit = 0.0;
	float edge = 0.0;
	// Where sand gathers: everywhere a little, along kerbs and between the wheel tracks a lot.
	float lies = 0.30;
	if (road_space) {
		// Tyres scour the binder off the stones in two broad tracks per lane, all along the road; oil
		// darkens the strip between them.
		float lc = mod(lane_l, lane_width) - lane_width * 0.5;
		float on_lanes = step(0.0, lane_l) * step(lane_l, lanes * lane_width);
		float track = on_lanes * (1.0 - smoothstep(0.12, 0.78, abs(abs(lc) - 0.88)))
			* (0.9 + 0.5 * tone);
		level *= 1.0 + track * mix(0.05, 0.26, traffic)
			- on_lanes * mix(0.02, 0.10, traffic) * (1.0 - smoothstep(0.0, 0.6, abs(lc)));
		stones *= 1.0 + 0.3 * track * traffic;
		roughness -= 0.12 * track * traffic;
		height_m -= (0.002 + 0.010 * a) * track * traffic;

		// A service trench across the street or half of it: a straight cut filled with newer asphalt.
		float cell = floor(s / 97.0);
		float h0 = fr_hash(cell * 3.1 + 5.0);
		float h1 = fr_hash(cell * 3.1 + 61.0);
		float side = h1 < 0.4 ? 0.0 : (h1 < 0.7 ? 1.0 : -1.0);
		float cut = max(abs(s - cell * 97.0 - 8.0 - h1 * 80.0) - 0.45 - 0.5 * h0,
			side == 0.0 ? -1.0 : -side * l);
		float has_cut = town * step(h0, 0.55 * smoothstep(0.10, 0.45, a));
		float filled = has_cut * clamp(0.5 - cut / max(px.x, 0.01), 0.0, 1.0);
		level *= 1.0 - filled * mix(0.10, 0.30, h1);
		stones *= 1.0 - 0.25 * filled;
		seal = has_cut * 0.5 * fr_band(cut, 0.010, px.x);

		// Hand patches, soft-cornered: only on a road past its life.
		float patch_cell = floor(s / 13.0);
		float p0 = fr_hash(patch_cell * 7.3 + 17.0);
		float p1 = fr_hash(patch_cell * 7.3 + 53.0);
		vec2 pq = vec2(s - patch_cell * 13.0 - 2.5 - p1 * 8.0,
			l - (fract(p1 * 7.0) - 0.5) * half_width * 1.3);
		float patched = step(p0, 0.65 * smoothstep(0.60, 0.95, a))
			* clamp(0.5 - (fr_rounded_box(pq, vec2(0.45 + p1, 0.35 + p0), 0.12 + 0.2 * p0)
				+ 0.25 * tone) / max(px.x + px.y, 0.03), 0.0, 1.0);
		level *= 1.0 - (0.22 + 0.22 * p1) * patched;

		// The joint between two paving passes opens first: beside a lane line, nearly straight, in
		// lengths. A few lengths were sealed with bitumen.
		float jl = mod(lane_l + lane_width * 0.5, lane_width) - lane_width * 0.5 - 0.14;
		float inner = step(lane_width * 0.5, lane_l) * step(lane_l, (lanes - 0.5) * lane_width);
		float jag = (grain.a - 0.5) * 0.07;
		float run = fr_noise(s * 0.041 + 9.0);
		float open = smoothstep(1.05 - a, 1.20 - a, run);
		crack = inner * fr_band(jl + jag, 0.002 + 0.010 * a * run, px.y) * open;
		seal = max(seal, inner * fr_band(jl + jag * 0.4, 0.022, px.y)
			* smoothstep(0.80, 0.84, run) * smoothstep(0.30, 0.40, a));
		// Frost splits an old road right across, tens of metres apart.
		float frost_cell = floor(s / 23.0);
		float f0 = fr_hash(frost_cell * 5.3 + 93.0);
		float bend = (fr_noise(l * 0.6 + frost_cell * 7.0) - 0.5) * 0.9 + jag;
		float frost = fr_band(s - frost_cell * 23.0 - 2.0 - 19.0 * fract(f0 * 13.0) - bend,
			0.002 + 0.008 * a, px.x);
		crack = max(crack, frost * step(f0, 0.75 * smoothstep(0.45, 0.95, a)));
		crack *= 1.0 - max(filled, patched);

		// Spring leaves the winter's grit along the kerb: pale, uneven, thin. Without a kerb the
		// asphalt's edge breaks off into the shoulder's gravel, short of the edge line.
		float from_edge = half_width - abs(l);
		grit = (0.16 + 0.34 * a) * (1.0 - smoothstep(0.0, mix(0.55, 0.24, bare), from_edge + tone * mix(0.35, 0.10, bare))) * (1.0 - swept);
		lies = 0.16 + 0.95 * (1.0 - smoothstep(0.1, 1.5, from_edge + 1.6 * tone))
			+ 0.34 * on_lanes * (1.0 - smoothstep(0.15, 0.75, abs(lc)))
			+ 0.30 * on_lanes * smoothstep(1.2, 1.7, abs(lc));
		edge = bare * (1.0 - smoothstep(-0.02, 0.06, from_edge + (tone + 0.6 * (grain.a - 0.5)) * 0.16));
	}
	// Slightly cool: the game's sun is warm, and dry asphalt reads neutral beside grass and granite.
	albedo = level * (1.0 + stones) * vec3(0.960, 1.008, 1.036)
		* (1.0 + stone_hue * vec3(-0.030, 0.0, 0.035));
	albedo = mix(albedo, vec3(0.032, 0.032, 0.033), seal * 0.85);
	albedo = mix(albedo, vec3(0.016), crack * 0.9);
	roughness = mix(roughness, 0.62, seal);
	albedo = mix(albedo, vec3(0.185, 0.172, 0.148) * (0.55 + 0.9 * grain.r), grit);
	micro_slope = (grain.gb - 0.5) * mix(0.55, 0.95, a) * (1.0 - 0.6 * max(seal, grit));
	water = 0.0;
	fr_street_fittings(road_space && town > 0.5, s, l, half_width, lane_width,
		max(0.002, min(max(px.x, px.y) * 0.5, 0.10)), albedo, roughness, height_m, drain);
	// Ordinary asphalt takes one cheap branch, with no extra texture samples or paint noise.
	if (crossing.z > 0.5) {
		// The paint was tuned on a stone map of mean 0.37 and lower contrast.
		fr_zebra_paint(crossing, world_xz, lane_width, max(0.002, min(length(px) * 0.5, 0.10)),
			vec4(0.37 + 0.4 * (grain.r - 0.5)), vec4(0.37 + 0.3 * tone), crack,
			albedo, roughness, micro_slope);
	}
	if (dirt > 0.0) {
		// Dry sand: single grains near by, a pale film from afar.
		float drift = 0.55 * fr_noise2(world_xz * 0.9) + 0.45 * fr_noise2(world_xz * 3.7 + 19.0);
		float amount = clamp(dirt * lies * (0.35 + 1.3 * drift), 0.0, 1.0) * (1.0 - swept);
		float speck = 0.45 * grain.r + 0.55 * fr_noise2(world_xz * 71.0);
		float cover = mix(smoothstep(0.86 - amount, 1.10 - amount, speck), amount * 0.75,
			smoothstep(0.004, 0.02, finer));
		albedo = mix(albedo, vec3(0.300, 0.250, 0.180) * (0.6 + 0.8 * grain.r), cover);
		roughness = mix(roughness, 0.98, cover);
		height_m += 0.003 * cover;
	}
	albedo = mix(albedo, vec3(0.200, 0.186, 0.160) * (0.4 + 1.2 * grain.r), edge);
	roughness = mix(roughness, 0.97, edge);
	albedo *= 1.0 - w * 0.35;
	roughness = mix(roughness, 0.27, w * 0.78);
	if (w > 0.3) {
		// Rain stands in the hollows of the surface, in the ruts and along the kerb.
		float hollow = 0.62 * fr_noise2(world_xz * vec2(0.31, 0.34) + 3.0) + 0.38 * fr_noise2(world_xz * 1.13 + 41.0)
			- 6.0 * height_m + 0.10 * (lies - 0.3);
		water = smoothstep(0.68, 0.90, hollow) * smoothstep(0.3, 0.9, w) * (1.0 - edge);
		albedo *= 1.0 - 0.30 * water;
		roughness = mix(roughness, 0.09, water);
	}
}

// The outermost metres of a gravel road (`ROAD-148`), where it thins into the bank's grass: a
// 2.0 m walking room keeps full gravel 1.3 m outside the lanes.
const float FR_GRAVEL_THIN_M = 0.7;
// Metres in from the outer edge past which no grass is left at any pixel size; added to a point's
// own metres it gives full gravel (a lot's mouth, lot_edge.gdshader). MOUTH_DEPTH_M in
// allocator/site/edging/mouths.rs is the same length.
const float FR_GRAVEL_FILL_M = 0.85;
// The same ragged grass on paving (`RENDER-106`), metres in from the outer edge: on both sides of
// a walkway, and on the side of a street's sidewalk away from the carriageway. The strips that
// keep a drive's mouth clean are deeper than either (`MouthKind::depth_m`, edging/mouths.rs).
const float FR_PATH_THIN_M = 0.25;
const float FR_SIDEWALK_THIN_M = 0.20;

// Pebbles of a few centimetres and tufts of a hand's width, 0..1, both faded to their mean before
// they are finer than a pixel (`aa` is half a pixel's metres). The lattice wraps so its hash keeps
// its precision far from the map's middle.
float fr_pebbles(vec2 world_xz, float aa) {
	return mix(0.5, fr_noise2(mod(world_xz, 256.0) * 23.0 + 3.0), 1.0 - smoothstep(0.008, 0.025, aa));
}

float fr_tufts(vec2 world_xz, float aa) {
	return mix(0.5, fr_noise2(mod(world_xz, 256.0) * 7.0 + 11.0), 1.0 - smoothstep(0.03, 0.09, aa));
}

// How much grass lies at a point `cover` thinning widths in from a surface's outer edge, 0..1:
// clumps of about half a metre, tufts and the pebbles between them decide where it has come in,
// so the surface ends in flecks and not along a line. `soft` widens the flecks' rims.
float fr_edge_grass(vec2 world_xz, float tufts, float pebble, float cover, float soft) {
	float ragged = fr_noise2(world_xz * 1.7 + 5.0) * 0.35 + tufts * 0.35 + pebble * 0.30;
	return 1.0 - smoothstep(-0.07, 0.07 + soft, cover - ragged);
}

// The mean colour of the grass over a walkway's edge, the bank's under the noon sun, and of the dusty
// flecks along a gravel road.
const vec3 FR_WALK_TURF = vec3(0.110, 0.166, 0.021);
const vec3 FR_GRAVEL_TURF = vec3(0.158, 0.168, 0.068);

// That grass's colour, mottled round its `mean` as the bank's turf is; `grain` is the aggregate's red.
vec3 fr_edge_turf(vec3 mean, float tufts, float pebble, float grain) {
	return mean * (1.0 + (tufts - 0.5) * 0.6 + (pebble - 0.5) * 0.5 + (grain - 0.34) * 0.8);
}

// Where a walkway's paving reads the aggregate whose red is the grain of its edge's grass.
vec2 fr_walk_grain_uv(vec2 world_xz) {
	return (world_xz + vec2(7.3, 3.1)) / 1.6;
}

// The grass over the outer `thin_m` of a walkway's or sidewalk's own look, `inset_m` in from its
// outer edge; past the last fleck nothing is computed. No texture read and no derivative.
void fr_walk_edge(vec2 world_xz, float inset_m, float thin_m, float grain, float footprint_m,
		inout vec3 albedo, inout vec3 normal_map, inout float roughness) {
	float aa = max(0.002, min(footprint_m * 0.5, 0.10));
	float soft = aa / thin_m;
	float cover = inset_m / thin_m;
	if (cover < 1.07 + soft) {
		float pebble = fr_pebbles(world_xz, aa);
		float tufts = fr_tufts(world_xz, aa);
		float grass = fr_edge_grass(world_xz, tufts, pebble, cover, soft);
		albedo = mix(albedo, fr_edge_turf(FR_WALK_TURF, tufts, pebble, grain), grass);
		normal_map = mix(normal_map, vec3(0.5, 0.5, 1.0), 0.6 * grass);
		roughness = mix(roughness, 1.0, grass);
	}
}

// A gravel road (`ROAD-148`), one surface from edge to edge: loose crushed rock packed in faint
// wheel tracks along the lanes, no line and no change towards the walking room. Everything but the
// tracks lies in world space, so stretches and junctions meet without a seam; the tracks are
// mirrored about the centreline, so a stretch drawn the other way continues them, and fade before
// a junction. `surface` is the vertex slot gravel uses instead of zebra paint: metres to the
// junctions at the stretch's two ends, zero, metres in from the outer edge. `d` and `fine` are the
// two detail reads the caller has made; none here.
void fr_gravel(vec4 d, vec4 fine, vec2 world_xz, bool road_space, float l, float lane_width,
		float mottle, float aa, vec4 surface, out vec3 albedo, out float roughness,
		out float height_m, out vec2 micro_slope, out float water) {
	float broad = fr_noise2(world_xz * 0.045 + 31.0);
	float wander = fr_noise2(world_xz * 0.12 + 53.0) - 0.5;
	float pebble = fr_pebbles(world_xz, aa);
	float track = abs(abs(abs(l) - lane_width * 0.5 + wander * 0.35) - 0.80);
	float rut = road_space ? 1.0 - smoothstep(0.12, 0.62, track + (mottle - 0.5) * 0.25) : 0.0;
	rut *= smoothstep(1.0, 9.0, min(surface.x, surface.y)) * (0.55 + 0.45 * broad);
	float loose = 1.0 - 0.6 * rut;
	float level = 0.210 + 0.05 * (mottle - 0.5) + 0.05 * (broad - 0.5) - 0.018 * rut;
	float stones = ((d.r - 0.34) * 1.9 + (pebble - 0.5) * 0.55) * loose + (fine.r - 0.34) * 0.9;
	albedo = level * (1.0 + stones) * mix(vec3(1.15, 1.0, 0.78), vec3(1.10, 1.0, 0.84), broad);
	roughness = 0.96 - 0.08 * rut;
	height_m = 0.012 * (mottle - 0.5) - 0.014 * rut + 0.002 * (fine.a - 0.3) * loose;
	micro_slope = (d.gb - 0.5) * (0.3 + 0.5 * loose) + (fine.gb - 0.5) * 0.15;
	water = rut * smoothstep(0.5, 0.8, mottle);
	float tufts = fr_tufts(world_xz, aa);
	float grass = fr_edge_grass(world_xz, tufts, pebble, surface.w / FR_GRAVEL_THIN_M, aa);
	// Only here and there, thin and dusty with the stones showing through: a closed strip of it
	// draws a green line along the road, since the bare bank outside is paler than any turf.
	grass *= 0.55 * smoothstep(0.50, 0.78, fr_noise2(world_xz * 0.35 + 23.0));
	albedo = mix(albedo, fr_edge_turf(FR_GRAVEL_TURF, tufts, pebble, d.r), grass);
	roughness = mix(roughness, 1.0, grass);
	micro_slope *= 1.0 - 0.6 * grass;
	water *= 1.0 - grass;
}

// A gravel road's whole surface with its two reads of `detail_map` (aggregate_packed.png) and the
// weather: road_asphalt.gdshader and a lot's gravel mouth (kerb_stone.gdshaderinc) both call it, so
// they meet without a seam. wetness in 0..1; `surface` is fr_gravel's.
void fr_gravel_surface(sampler2D detail_map, vec2 world_xz, vec2 road_m, bool road_space,
		float lane_width, float wetness, float footprint_m, vec4 surface, out vec3 albedo,
		out float roughness, out float height_m, out vec2 micro_slope, out float water) {
	float w = clamp(wetness, 0.0, 1.0);
	vec4 d = texture(detail_map, world_xz);
	vec4 fine = texture(detail_map, (world_xz + vec2(5.3, 2.1)) / 3.3);
	float mottle = fr_noise2(world_xz * 0.55 + 7.0) * 0.55 + fr_noise2(world_xz * 0.16 + 19.0) * 0.45;
	fr_gravel(d, fine, world_xz, road_space, road_m.y, lane_width, mottle,
		max(0.002, min(footprint_m * 0.5, 0.10)), surface,
		albedo, roughness, height_m, micro_slope, water);
	water *= w;
	albedo *= 1.0 - w * 0.35 - water * 0.15;
	roughness = mix(roughness, 0.40, w * 0.65);
	roughness = mix(roughness, 0.085, water);
	micro_slope *= 1.0 - 0.95 * water;
}

// Tangent-space normal (x along road_m.x, y along road_m.y) from the relief height and micro
// slopes. Call in uniform control flow: it takes screen derivatives.
vec3 fr_relief_normal(vec2 road_m, float height_m, vec2 micro_slope, float water) {
	vec2 dx = dFdx(road_m);
	vec2 dy = dFdy(road_m);
	float hx = dFdx(height_m);
	float hy = dFdy(height_m);
	float determinant = dx.x * dy.y - dy.x * dx.y;
	vec2 gradient = vec2(0.0);
	if (abs(determinant) > 1e-10) {
		gradient = vec2(hx * dy.y - hy * dx.y, dx.x * hy - dy.x * hx) / determinant;
	}
	vec3 n = normalize(vec3(-gradient - micro_slope, 1.0));
	return normalize(mix(n, vec3(0.0, 0.0, 1.0), water * 0.9));
}
