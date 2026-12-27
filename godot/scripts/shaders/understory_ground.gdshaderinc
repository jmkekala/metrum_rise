// The forest floor seen from above (VEG-64), shared by the terrain past the floor's rings and the
// floor's duff sheet under its patches (understory_floor.gd _duff_material), so whatever shows
// between the patches is the floor's own structure at every distance (VEG-46): one layer per
// floor set in understory_floor.gd SET_NAMES order, its first tile baked straight down over its
// 12 m (the vegetation repository's tools/bake_floor_impostors.py). Set by understory_floor.gd;
// unset, the floor keeps its flat far colour, and so it does without the sampler, for a shader that
// defines UNDERSTORY_GROUND_FLAT.
#ifndef UNDERSTORY_GROUND_FLAT
global uniform sampler2DArray understory_ground : source_color, filter_linear_mipmap_anisotropic,
	repeat_enable;
#endif
const float UNDERSTORY_TILE_M = 12.0;

// ground_grass.gdshaderinc's hash12, under its own name so this file stands alone.
float understory_hash(vec2 p) {
	vec3 p3 = fract(vec3(p.xyx) * 0.1031);
	p3 += dot(p3, p3.yzx + 33.33);
	return fract((p3.x + p3.y) * p3.z);
}

// The floor's structure at a point as a factor on its far colour: the baked texel of `layer` over
// the texture's mean (its last mip), so the far colour keeps its mean; 1 for no layer. Hex-tiled
// (three lookups, each hexagon's own turn and offset, after Mikkelsen's hex-tiling and a
// scanned-forest renderer's ground) so the 12 m tile does not repeat visibly. `uv_dx`, `uv_dy`:
// the derivatives of xz / UNDERSTORY_TILE_M, taken outside any branch.
vec3 understory_ground_layer_detail(int layer, vec2 xz, vec2 uv_dx, vec2 uv_dy) {
#ifdef UNDERSTORY_GROUND_FLAT
	return vec3(1.0);
#else
	if (layer < 0 || textureSize(understory_ground, 0).z <= layer) {
		return vec3(1.0);
	}
	vec3 mean = textureLod(understory_ground, vec3(0.5, 0.5, float(layer)), 12.0).rgb;
	if (dot(mean, vec3(1.0)) < 1.0e-4) {
		return vec3(1.0);
	}
	vec2 uv = xz / UNDERSTORY_TILE_M;
	vec2 st = uv * 1.6;
	vec2 skewed = vec2(st.x, -0.57735027 * st.x + 1.15470054 * st.y);
	vec2 base = floor(skewed);
	vec3 t = vec3(fract(skewed), 0.0);
	t.z = 1.0 - t.x - t.y;
	float s = step(0.0, -t.z);
	float s2 = 2.0 * s - 1.0;
	vec3 w = vec3(-t.z * s2, s - t.y * s2, s - t.x * s2);
	vec2 corners[3] = vec2[3](base + vec2(s, s), base + vec2(s, 1.0 - s), base + vec2(1.0 - s, s));
	vec3 sum = vec3(0.0);
	vec3 weights = w * w * w;
	weights /= max(weights.x + weights.y + weights.z, 1.0e-6);
	for (int i = 0; i < 3; i++) {
		float angle = understory_hash(corners[i] + vec2(17.0, 3.0)) * 6.2831853;
		vec2 offset = vec2(understory_hash(corners[i] + vec2(5.0, 41.0)), understory_hash(corners[i] + vec2(29.0, 11.0)));
		mat2 turn = mat2(vec2(cos(angle), sin(angle)), vec2(-sin(angle), cos(angle)));
		sum += textureGrad(understory_ground, vec3(turn * uv + offset * 7.0, float(layer)),
			turn * uv_dx, turn * uv_dy).rgb * weights[i];
	}
	return sum / mean;
#endif
}
