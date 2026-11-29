// The lots' generated paving edges (`RENDER-83`, docs/asset_editor.md "Paving edges"): one unit
// mesh (`WorldMaterials.lot_edge_mesh`) one metre long along x about its origin, z into the
// paving, y up, drawn once a piece through a MultiMesh whose rows Rust plans
// (`allocator/site/edging.rs`). VERTEX is the raised kerb's profile, UV2 (z, y) the flush stone
// row's at the same vertex and UV (y, z) that row's normal; the instance custom data picks one
// and shapes the piece:
//   x, y: the inner edge's mitre run past the start and the end (metres, signed);
//   z: flags, 1 the start at the ground, 2 the end at the ground (a taper: the stone above the
//      ground scales down to nothing at that end), 4 on a pad (it keeps its height under a held
//      terrain stroke; every other piece follows the stroke's live ground, `TERRAIN-74`);
//   w: the kind, 0 kerb, 1 flush row.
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

#include "res://scripts/shaders/kerb_stone.gdshaderinc"
#include "res://scripts/shaders/terrain_stroke_change.gdshaderinc"

void vertex() {
	vec4 custom = INSTANCE_CUSTOM;
	bool flush = custom.w > 0.5;
	int flags = int(custom.z + 0.5);
	vec3 p = VERTEX;
	vec3 n = NORMAL;
	if (flush) {
		p.yz = vec2(UV2.y, UV2.x);
		n = vec3(0.0, UV.x, UV.y);
	}
	// A taper: the stone above the ground falls to nothing at a free end. A face above the
	// ground, n.y y + n.z z = d, becomes n.y y' / s(x) + n.z z = d, whose normal is
	// (-n.y y s'(x), n.y, n.z s(x)) at the face's unscaled height y; a face reaching under the
	// ground is vertical (n.y = 0) and keeps its plane. The mitre below shears along x by depth
	// only, which turns no face.
	if (p.y > 0.0) {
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
	// A mitre: the stone across its width runs past the end in proportion to its depth in, the
	// outer line ending at the corner and the inner edge at the inner edges' crossing.
	float length_m = max(length(MODEL_MATRIX[0].xz), 1.0e-4);
	float depth = clamp(p.z / (flush ? FLUSH_WIDTH_M : KERB_WIDTH_M), 0.0, 1.0);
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
}
