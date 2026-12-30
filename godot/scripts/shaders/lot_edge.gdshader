// The lots' generated paving edges (`RENDER-83`, docs/asset_editor.md "Paving edges"): one unit
// mesh (`WorldMaterials.lot_edge_mesh`) one metre long along x about its origin, z into the
// paving, y up, drawn once a piece through a MultiMesh whose rows Rust plans
// (`allocator/site/edging.rs`). VERTEX is the raised kerb's profile, UV2 (z, y) the flush stone
// row's at the same vertex and UV (y, z) that row's normal; the instance custom data picks one
// and shapes the piece:
//   x, y: the inner edge's mitre run past the start and the end (metres, signed);
//   z: flags, 1 the start at the ground, 2 the end at the ground (a taper: the stone above the
//      ground scales down to nothing at that end), 4 on a pad (it keeps its height under a held
//      terrain stroke; every other piece follows the stroke's live ground, `TERRAIN-74`), 8 one of
//      the straight pieces a kerb goes round an arc in (`RENDER-108`): each is cut at both ends along
//      the arc's spokes, so its mitres say how far the arc turns from the piece's middle to either
//      end, and its normals turn with it: the stone shades as one curve;
//   w: the kind, 0 kerb, 1 flush row, 2 a gravel mouth, 3 a sidewalk's, 4 a walkway's.
// A gravel mouth (`ROAD-148`, `edging/mouths.rs`) is a strip of a gravel road's own surface over
// the grass its outer edge thins into, beside a lot's paving: x along the road's edge, z into the
// road, stretched so the profile's top face covers the fringe. It takes that face and the outer
// one, as a rim closing the lift under it; the others fold away. Its flags 1 and 2 thin the gravel
// out to the road's own fringe at that end, 8 is a piece laid against the road's direction and 16
// one on a junction, whose surface has the world's axes. A sidewalk's or walkway's mouth
// (`RENDER-106`) is the same strip of its paving, less deep.
// The stone is the road kerb's (`kerb_stone.gdshaderinc`). Every row's basis is right-handed
// (`edging::push_instance`): the mesh winds its faces for it. Both faces draw, so the inside shows
// through a flush row's open end. The normals follow the taper and the piece's tilt: each face's
// normal is the shaped face's, through the inverse transpose of the row's basis (a MultiMesh
// takes the basis itself, which leaves a scaled, tilted piece's top facing straight up).
shader_type spatial;
render_mode cull_disabled, depth_draw_opaque;

// The two profiles' widths, metres: `KERB_WIDTH_M` and `FLUSH_WIDTH_M`.
const float KERB_WIDTH_M = 0.15;
const float FLUSH_WIDTH_M = 0.14;

// The steepest an arc's piece is cut at its ends, as a tangent: 6 degrees and a little. A steeper cut
// is a corner the arc ends at, which says nothing of the arc.
const float ARC_CUT_MOST = 0.12;
// The top face's depth in the unit mesh, metres.
const float TOP_DEPTH_M = 0.13;
// A gravel strip's height over the road, metres: at a thinned end, and how much more where it is
// full, so of two strips that overlap the fuller is seen. Its rim reaches under the ground.
const float GRAVEL_LIFT_M = 0.005;
const float GRAVEL_RISE_M = 0.010;
const float GRAVEL_RIM_M = -0.02;

#define KERB_STONE_MOUTHS
#include "res://scripts/shaders/kerb_stone.gdshaderinc"
#include "res://scripts/shaders/terrain_stroke_change.gdshaderinc"

void vertex() {
	vec4 custom = INSTANCE_CUSTOM;
	// A mouth of any road's surface: gravel, or paving from 3 on.
	bool gravel = custom.w > 1.5;
	bool flush = custom.w > 0.5 && !gravel;
	int flags = int(custom.z + 0.5);
	vec3 p = VERTEX;
	vec3 n = NORMAL;
	if (flush) {
		p.yz = vec2(UV2.y, UV2.x);
		n = vec3(0.0, UV.x, UV.y);
	}
	float full = 1.0;
	if (gravel) {
		full = (flags & 1) != 0 && p.x < 0.0 || (flags & 2) != 0 && p.x > 0.0 ? 0.0 : 1.0;
		bool top = NORMAL.y > 0.9;
		bool rim = NORMAL.z < -0.9;
		p.y = rim && p.y < 0.0 ? GRAVEL_RIM_M : GRAVEL_LIFT_M + GRAVEL_RISE_M * full;
		p = top || rim ? p : vec3(0.0);
		n = vec3(0.0, 1.0, 0.0);
	}
	// A taper: the stone above the ground falls to nothing at a free end. A face above the
	// ground, n.y y + n.z z = d, becomes n.y y' / s(x) + n.z z = d, whose normal is
	// (-n.y y s'(x), n.y, n.z s(x)) at the face's unscaled height y; a face reaching under the
	// ground is vertical (n.y = 0) and keeps its plane. The mitre below shears along x by depth
	// only, which turns no face.
	if (p.y > 0.0 && !gravel) {
		float scale = 1.0;
		float slope = 0.0;
		if ((flags & 1) != 0) {
			slope = slope * (p.x + 0.5) + scale;
			scale *= p.x + 0.5;
		}
		if ((flags & 2) != 0) {
			slope = slope * (0.5 - p.x) - scale;
			scale *= 0.5 - p.x;
		}
		n = vec3(-n.y * p.y * slope, n.y, n.z * scale);
		p.y *= scale;
	}
	float length_m = max(length(MODEL_MATRIX[0].xz), 1.0e-4);
	// A piece of an arc: at either end each upright face looks along the arc's own spoke there. The
	// turn is a tangent, positive towards x for the inner face; a unit of x is the piece's length.
	if (custom.w < 0.5 && (flags & 8) != 0) {
		vec2 cut = custom.xy / KERB_WIDTH_M;
		cut *= step(abs(cut), vec2(ARC_CUT_MOST));
		float turn = mix(-cut.x, cut.y, p.x + 0.5);
		n = vec3(n.z * turn * length_m, n.y * sqrt(1.0 + turn * turn), n.z);
	}
	// A mitre: the stone across its width runs past the end in proportion to its depth in, the
	// outer line ending at the corner and the inner edge at the inner edges' crossing.
	float depth = clamp(p.z / (gravel ? TOP_DEPTH_M : (flush ? FLUSH_WIDTH_M : KERB_WIDTH_M)), 0.0, 1.0);
	p.x += p.x < 0.0 ? -custom.x * depth / length_m : custom.y * depth / length_m;
	if ((flags & 4) == 0 && terrain_stroke_change_grid.w > 0.0) {
		float lift = terrain_stroke_change_at((MODEL_MATRIX * vec4(p, 1.0)).xz);
		if (lift != 0.0) {
			p += inverse(mat3(MODEL_MATRIX)) * vec3(0.0, lift, 0.0);
		}
	}
	// The true normal is the inverse transpose of the basis on n; Godot turns NORMAL by the
	// basis itself, so NORMAL is that normal taken back through the basis's inverse.
	mat3 basis_inverse = inverse(mat3(MODEL_MATRIX));
	world_normal = normalize(transpose(basis_inverse) * n);
	VERTEX = p;
	NORMAL = basis_inverse * world_normal;
	world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	mouth = vec4(0.0);
	if (gravel) {
		float in_m = p.z * length(MODEL_MATRIX[2].xyz);
		vec2 road_m = vec2(p.x * length_m, in_m) * ((flags & 8) != 0 ? -1.0 : 1.0);
		mouth = vec4((flags & 16) != 0 ? world_pos.xz : road_m, in_m + FR_GRAVEL_FILL_M * full, 1.0);
		if (custom.w > 2.5) {
			mouth = vec4(full, custom.w > 3.5 ? FR_PATH_THIN_M : FR_SIDEWALK_THIN_M, in_m, 2.0);
		}
	}
}
