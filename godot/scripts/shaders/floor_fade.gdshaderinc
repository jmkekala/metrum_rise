// The forest floor's ring edge (understory_floor.gd FLOOR_FADE_M). The floor is stamped over square
// chunks out to a ring around the camera, so its outer edge would be the chunks' straight sides.
// Instead a floor plant is drawn while a hash of its position lies under the share a band leaves at
// its distance from the main camera: inside the band every plant, beyond it none, and between a
// thinning that frays the edge plant by plant. Whole plants, decided per instance in vertex(), so
// it costs no fragment discard. The shadow passes keep the main camera's distance.

// Materials outside the floor keep the default band, which drops nothing.
// The nearest the draw's chunk may lie at its level, metres. A level that ends nearer is not in the
// chunk, so what takes over from it keeps its inner edge (floor_taken).
instance uniform float floor_cut = 1.0;
// Previous nearest band and fraction of newly available detail.
instance uniform vec2 floor_detail = vec2(0.0, 1.0);
instance uniform float floor_from_m = 0.0;
// Terrain strokes in the ground this draw was built on (understory_floor.gd `_stand_on`), for
// terrain_stroke_change_since; other users of these shaders keep -1 and follow the live one alone.
instance uniform int floor_strokes = -1;
uniform vec2 floor_fade_m = vec2(1.0e9, 2.0e9);
// The band over which a reduced model takes over from its full one (understory_floor.gd
// _switch_m): the full model's floor_fade_m is this band, and its reduced model's floor_fade_in_m.
// A plant kept by one is dropped by the other, as both read the same hash of the same origin.
// The default keeps every plant.
uniform vec2 floor_fade_in_m = vec2(-2.0, -1.0);


// An integer hash of a centimetre position, 0 to 1: float sine hashes lose their bits at world
// coordinates of kilometres.
float floor_fade_hash(vec2 xz) {
	uvec2 p = uvec2(ivec2(floor(xz * 100.0)));
	uint h = p.x * 1664525u ^ (p.y * 1013904223u + 0x9e3779b9u);
	h ^= h >> 16u;
	h *= 0x7feb352du;
	h ^= h >> 15u;
	return float(h & 0xffffu) / 65536.0;
}

// Separate publication from distance thinning so partially visible bands
// do not wait until the last frame to start appearing.
float floor_rank(vec2 xz) {
	return floor_fade_hash(xz.yx + vec2(17.0, 31.0));
}

bool floor_published(vec2 xz) {
	if (floor_cut >= 1.0) {
		return true;
	}
	float rank = floor_rank(xz);
	return floor_cut < 0.0 ? rank >= -floor_cut : rank < floor_cut;
}

// The two draws use the same cap on the same rank, even if a fast
// approach crosses the whole distance band before the mesh arrives.
float floor_share(vec2 band, float d) {
	float share = 1.0 - smoothstep(band.x, band.y, d);
	return band.y > 0.0 && band.y <= floor_detail.x ? min(share, floor_detail.y) : share;
}

// The share of the plants `d` metres away that the level before, ending over `band`, still draws.
float floor_taken(vec2 band, float d) {
	return band.y <= floor_from_m ? 0.0 : floor_share(band, d);
}

// Whether the floor plant at `origin` is drawn from `main_camera`. Call from vertex(), where
// MODEL_MATRIX includes the MultiMesh instance's transform.
bool floor_fade_keeps(vec3 origin, vec3 main_camera) {
	float d = distance(origin, main_camera);
	float share = floor_share(floor_fade_m, d);
	float taken = floor_taken(floor_fade_in_m, d);
#ifndef FLOOR_DUFF
	if (!floor_published(origin.xz)) {
		return false;
	}
#endif
	return floor_fade_hash(origin.xz) < share && floor_fade_hash(origin.xz) >= taken;
}
