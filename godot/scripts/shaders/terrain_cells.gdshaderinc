// Graded terrain cells (TERRAIN-07-D, docs/terrain.md "Godot tile renderer"): the instanced
// 64 m cells of a patch with graded tiles, their lattices and stitching, the exact base and the
// graded texel reads, the exact seam mask and the material class.
//
// Positions are integer half-metres (hm) in the tile's frame, 0..128, so every vertex is exact
// and a border vertex two cells share gets the same bits on both. rust/sim/src/simulation/terrain/
// graded/mask_fixtures.rs ports this arithmetic and the tests check it against the bake: change both.
//
// The lattice codes, 3 bits each: the cell's own (bits 0-2), then the west (x = 0), east
// (x = 128), south (z = 0) and north (z = 128) sides' coarser neighbour. A code below 3 is
// GL0-GL2 (1, 2, 4 hm); from 3 the base lattice at 2^(code - 3) cells (base cells, GL3, a
// neighbouring PlaneMesh patch).
// The world rules (docs/terrain.md section 1: cell 2, 4 or 8 m, sides in 128 m steps, 512 m
// patches from the world edge) put every tile wholly inside one patch and every code's lattice
// in phase with the tile: each spacing divides 128 hm and the base lattice has a line on every
// tile side. So a lattice line k of any code lies at k spacings from the tile's origin, every
// mesh vertex lies on its own lattice, and no vertex leaves its patch (grid alignment A3).
// INSTANCE_CUSTOM, every channel an integer below 2048, which the Compatibility renderer's
// half-float instance data holds exactly: x the tile's column plus 32 times its row among the
// patch's tiles (from the tile holding the patch rectangle's lower corner); y the slot layer
// (-1 for a base cell); z the codes' bits 0-8; w their bits 9-14.

// Per node (instance uniforms, so the base cells share the patch's material): 0 a PlaneMesh
// patch, 1 a PlaneMesh whose cells draw it (collapsed), 2 a node of cells. The patch rectangle
// and the base lattice's world origin (the negative half extents), world hm; the renderer still
// sets the origin, which the in-phase lattice no longer reads.
instance uniform float cell_mode = 0.0;
instance uniform ivec4 cell_patch_rect_hm = ivec4(0);
instance uniform ivec2 cell_lattice_anchor_hm = ivec2(0);
#ifdef TERRAIN_GRADED
// The page of the material's level that the patch's block uses (docs/terrain.md "Pages and the
// row atlas"; one graded material per level and patch, so a draw binds two samplers: the GLES3
// link of the base set plus eight failed, TERRAIN-07-D round 2): the slot layers, one per tile
// (the texels with apron, then a header line), and the row atlas, whose layers of 256 texels
// hold each tile's rows in a run of whole layers (the seams from 0, then the material edges' pieces,
// two texels each, the seams' end heights and the squares' extra candidate lists, at the header's offsets).
uniform sampler2DArray graded_texels : filter_nearest, repeat_disable;
uniform sampler2DArray graded_atlas : filter_nearest, repeat_disable;
#endif

const int CELL_SIDE_HM = 128;

// Tile frame, slot and lattice of the fragment's cell, from vertex() to fragment(): var_cell is
// (slot, code), slot -1 off graded cells.
varying vec2 var_cell_local_m;
varying flat ivec2 var_cell;
varying float var_cell_delta;
varying vec3 var_cell_normal;
#ifdef TERRAIN_GRADED_BEHIND
// 1 where the cell's tile draws its road cut as the backstop (T65 option (c), `ROAD-112` round
// G2): bit 15 of its codes, the fourth custom channel's bit 6, which no side code reads.
varying flat int var_cell_backstop;
#endif

// floor(a / b) for b > 0, exact: GLSL leaves % and / undefined or truncating for negative
// operands, so the float quotient is corrected by the exact integer remainder.
int cell_floor_div(int a, int b) {
	int q = int(floor(float(a) / float(b)));
	if (a - q * b >= b) {
		q += 1;
	} else if (a - q * b < 0) {
		q -= 1;
	}
	return q;
}

int cell_code_spacing_hm(int code, int cell_hm) {
	return code < 3 ? (1 << code) : (cell_hm << (code - 3));
}

// Mesh vertex k on one axis: GL0-GL2 at k spacings; base cells and GL3 at clamp(s (k - 1), 0,
// 128): their generic mesh starts one step before the tile's side, which the clamp folds onto it.
int cell_vertex_hm(int code, int k, int spacing) {
	if (code < 3) {
		return k * spacing;
	}
	return clamp(spacing * (k - 1), 0, CELL_SIDE_HM);
}

// A border vertex (p in [0, 128]) moved onto the coarser side's vertex at or before it: the
// side's ends and the coarse lattice's lines.
int cell_snap_hm(int p, int spacing) {
	return p / spacing * spacing;
}

// The texel index (apron at 0) of the lattice sample at or before p in [0, 128]: the tile's
// lattice as the bake samples it (tile.rs `lattice_axis`).
int cell_index_at(int p, int spacing) {
	return 1 + p / spacing;
}

// The position of texel index idx >= 0, hm: the inverse of cell_index_at, aprons included.
int cell_index_hm(int idx, int spacing) {
	return (idx - 1) * spacing;
}

// The graded variant's slot reads, from the material's level.
#ifdef TERRAIN_GRADED
vec4 cell_texel(ivec2 index, int slot) {
	return texelFetch(graded_texels, ivec3(index, slot), 0);
}

// The slot's header texel (residency.rs `pack_slot`), first on its last line: the first atlas
// layer of the tile's row run (Godot writes it at the upload), then the first rows of its
// material edges, its seams' heights and its extra candidate lists.
ivec4 cell_header(int slot) {
	return ivec4(texelFetch(graded_texels, ivec3(0, textureSize(graded_texels, 0).y - 1, slot), 0));
}

// Row `index` of the tile's run: 256 texels a layer (residency.rs `ATLAS_WIDTH`).
vec4 cell_row(int index, ivec4 header) {
	return texelFetch(graded_atlas, ivec3(index & 255, 0, header.x + (index >> 8)), 0);
}

// The seam channel (residency.rs `seam_channel`): the texel's named row (-1 none) plus 2048 times
// one more than the first row texel of the extra candidate list of the square whose lower corner
// it is (0 none), an integer below 2^24.
int cell_seam_list(float channel) {
	return (int(channel) + 1) >> 11;
}

int cell_seam_row(float channel) {
	return int(channel) - (cell_seam_list(channel) << 11);
}

// Value `k` of the list whose first row texel is `at`, four a texel: for 0 its counts, `seams + 4096 x
// pieces` (paving_lists.rs), then its seams' rows and its pieces' numbers.
int cell_list_value(int at, int k, ivec4 header) {
	vec4 values = cell_row(at + k / 4, header);
	int c = k % 4;
	return int(c == 0 ? values.x : (c == 1 ? values.y : (c == 2 ? values.z : values.w)));
}
#endif

// The base b(p) at a world point in hm, bilinear over the patch heightmap's texels in f32: the
// exact sample on a base lattice point, the same expression for every cell of every variant.
float cell_base_height_m(ivec2 world_hm, int cell_hm) {
	ivec2 from_min = world_hm - cell_patch_rect_hm.xy;
	ivec2 g = ivec2(cell_floor_div(from_min.x, cell_hm), cell_floor_div(from_min.y, cell_hm));
	vec2 f = vec2(from_min - g * cell_hm) / float(cell_hm);
	ivec2 last = ivec2(heightmap_texture_size) - 1;
	ivec2 t0 = clamp(ivec2(inner_sample_offset_texels) + g, ivec2(0), last);
	ivec2 t1 = min(t0 + 1, last);
	float h00 = texelFetch(heightmap, t0, 0).r;
	float h10 = texelFetch(heightmap, ivec2(t1.x, t0.y), 0).r;
	float h01 = texelFetch(heightmap, ivec2(t0.x, t1.y), 0).r;
	float h11 = texelFetch(heightmap, t1, 0).r;
	return mix(mix(h00, h10, f.x), mix(h01, h11, f.x), f.y);
}

struct CellFrame {
	int code;
	int slot;
	ivec2 origin_hm;
	ivec2 spacing;
};

// The lattice codes from their two INSTANCE_CUSTOM channels.
int cell_codes(vec4 custom) {
	return int(round(custom.z)) | (int(round(custom.w)) << 9);
}

CellFrame cell_frame(vec4 custom, int cell_hm) {
	CellFrame frame;
	frame.code = cell_codes(custom) & 7;
	frame.slot = int(round(custom.y));
	int place = int(round(custom.x));
	ivec2 first = ivec2(
		cell_floor_div(cell_patch_rect_hm.x, CELL_SIDE_HM),
		cell_floor_div(cell_patch_rect_hm.y, CELL_SIDE_HM)
	);
	frame.origin_hm = (first + ivec2(place % 32, place / 32)) * CELL_SIDE_HM;
	frame.spacing = ivec2(cell_code_spacing_hm(frame.code, cell_hm));
	return frame;
}

// The frame of a fragment's cell from the flat varying var_cell (slot, code).
CellFrame cell_frame_from(ivec2 packed, int cell_hm) {
	CellFrame frame;
	frame.slot = packed.x;
	frame.code = packed.y;
	frame.origin_hm = ivec2(0);
	frame.spacing = ivec2(cell_code_spacing_hm(frame.code, cell_hm));
	return frame;
}

// The tile-frame position of mesh vertex k (hm): the lattice vertex, stitched on each side to a
// coarser neighbour. It stays in the tile, and so in the patch.
ivec2 cell_vertex_position_hm(CellFrame frame, ivec2 k, int codes, int cell_hm) {
	ivec2 p = ivec2(
		cell_vertex_hm(frame.code, k.x, frame.spacing.x),
		cell_vertex_hm(frame.code, k.y, frame.spacing.y)
	);
	int west = (codes >> 3) & 7;
	int east = (codes >> 6) & 7;
	int south = (codes >> 9) & 7;
	int north = (codes >> 12) & 7;
	if (p.x == 0 || p.x == CELL_SIDE_HM) {
		int side = p.x == 0 ? west : east;
		p.y = cell_snap_hm(p.y, cell_code_spacing_hm(side, cell_hm));
	}
	if (p.y == 0 || p.y == CELL_SIDE_HM) {
		int side = p.y == 0 ? south : north;
		p.x = cell_snap_hm(p.x, cell_code_spacing_hm(side, cell_hm));
	}
	return p;
}

#ifdef TERRAIN_GRADED
// The texel of a mesh vertex (hm), its graded delta in r and its material word in a: the texel
// itself, as every vertex is a lattice point of its cell's code (a side's coarser lattice is a
// sub-lattice of it).
vec4 cell_vertex_texel(CellFrame frame, ivec2 p) {
	return cell_texel(ivec2(cell_index_at(p.x, frame.spacing.x), cell_index_at(p.y, frame.spacing.y)), frame.slot);
}

#ifdef TERRAIN_GRADED_BEHIND
// Whether the behind-the-road variant keeps nothing of any triangle of a mesh vertex (hm, its
// texel), `RENDER-113`. The texel holds the seam's distance up to the bake's band, three spacings
// or more (tile.rs `band_m`), and a triangle reaches 1.42 spacings: beyond the band all of it lies
// over 1.58 from a seam. Under a road that must also be more than `pixel_m`, a pixel's reach on
// the ground, as the variant keeps that much inside the seam. Not for a vertex moved onto a wall,
// nor beside a tile side, where a coarser neighbour's lattice stretches triangles.
bool cell_far_from_seam(CellFrame frame, ivec2 p, vec4 texel, float pixel_m) {
	int spacing = frame.spacing.x;
	float sdf = texel.g > 0.0 || pixel_m < 0.79 * float(spacing) ? abs(texel.g) : 0.0;
	return sdf > 1.5 * float(spacing) - 0.001 && texel.a < 8192.0
		&& min(p.x, p.y) > spacing && max(p.x, p.y) < CELL_SIDE_HM - spacing;
}
#endif

// Whether a mesh vertex (hm) takes a building pad's height: the pad bit of its texel's material
// word (tile.rs `PAD_BIT`, `TERRAIN-74`).
bool cell_pad_vertex(CellFrame frame, ivec2 p) {
	vec4 texel = cell_texel(ivec2(cell_index_at(p.x, frame.spacing.x), cell_index_at(p.y, frame.spacing.y)), frame.slot);
	return (int(texel.a) & 8) != 0;
}

// The material word of a texel's last channel, `16 (edge + 1) + 8 pad + class`, without the pad
// mark the bake adds above it (pad_walls.rs `MARK_STEP`, `TERRAIN-83`): the word is below 8192.
int cell_material_word(float channel) {
	return int(channel) & 8191;
}

// Where a graded cell's mesh vertex (hm, its texel's last channel `word`) is drawn, tile-local
// metres (`TERRAIN-83`, docs/terrain.md "The walled pad side and the exact edge"): the lattice
// point, or for a point the bake moved onto a walled pad side the nearest point of its row's
// segment, with the clamps of cell_segment_at. The word holds `8192 (row + 1)` above the material
// word; the walled sides' rows (then the corners, a row of zero length) follow the seams' heights
// in the tile's run, at `header.z + header.y`. The texel's delta is already the height where it
// moves to, over the base at the lattice point. A tile side's points move only along the side,
// to where a wall crosses it, and every tile sharing the side at every level moves the same
// world points the same way (`TERRAIN-85`), so a shared border vertex (a finer tile's snapped to
// its coarser neighbour's lattice point, reading its own texel there) keeps its bits on both.
// pad_walls.rs `moved_to` and pad_wall_tests.rs `drawn`/`drawn_side` port this arithmetic:
// change both.
vec2 cell_drawn_m(CellFrame frame, ivec2 p, float word) {
	vec2 at = vec2(p) * 0.5;
	int mark = (int(word) >> 13) - 1;
	if (mark < 0 || frame.slot < 0) {
		return at;
	}
	ivec4 header = cell_header(frame.slot);
	vec4 seg = cell_row(header.z + header.y + mark, header);
	vec2 ab = seg.zw - seg.xy;
	float len2 = ab.x * ab.x + ab.y * ab.y;
	if (len2 <= 0.0) {
		return seg.xy;
	}
	float t = ((at.x - seg.x) * ab.x + (at.y - seg.y) * ab.y) / len2;
	return t <= 0.0 ? seg.xy : (t >= 1.0 ? seg.zw : seg.xy + ab * t);
}

// Central difference of delta at a lattice vertex over its neighbours, per metre.
vec2 cell_delta_gradient(CellFrame frame, ivec2 p) {
	ivec2 i = ivec2(cell_index_at(p.x, frame.spacing.x), cell_index_at(p.y, frame.spacing.y));
	float dx = cell_texel(i + ivec2(1, 0), frame.slot).r
		- cell_texel(i - ivec2(1, 0), frame.slot).r;
	float dz = cell_texel(i + ivec2(0, 1), frame.slot).r
		- cell_texel(i - ivec2(0, 1), frame.slot).r;
	int wx = cell_index_hm(i.x + 1, frame.spacing.x) - cell_index_hm(i.x - 1, frame.spacing.x);
	int wz = cell_index_hm(i.y + 1, frame.spacing.y) - cell_index_hm(i.y - 1, frame.spacing.y);
	return vec2(dx, dz) * 2.0 / vec2(max(ivec2(wx, wz), ivec2(1)));
}

// Whether a neighbour of the mesh vertex `p` (hm) lies in a roadside ditch: the fraction of its
// texel's last channel is the ditch's depth there.
bool cell_beside_ditch(CellFrame frame, ivec2 p) {
	ivec2 i = ivec2(cell_index_at(p.x, frame.spacing.x), cell_index_at(p.y, frame.spacing.y));
	return fract(cell_texel(i + ivec2(1, 0), frame.slot).a) + fract(cell_texel(i - ivec2(1, 0), frame.slot).a)
		+ fract(cell_texel(i + ivec2(0, 1), frame.slot).a) + fract(cell_texel(i - ivec2(0, 1), frame.slot).a) > 0.0;
}

// The delta's gradient at a vertex moved onto a walled pad side (`TERRAIN-83`), per metre: on an
// axis along which it moved, the one-sided difference towards its lattice point's own side (the
// pad's flat, or the bank behind the wall's top), so no normal leans across the wall; the central
// difference on an axis it did not move along. `away` is the lattice point less the drawn point.
// The neighbour across the wall is itself moved onto the side (both ends of a lattice edge across
// it are), so the central difference would take the wall's height for a slope.
vec2 cell_delta_gradient_moved(CellFrame frame, ivec2 p, vec2 away) {
	vec2 gradient = cell_delta_gradient(frame, p);
	ivec2 i = ivec2(cell_index_at(p.x, frame.spacing.x), cell_index_at(p.y, frame.spacing.y));
	ivec2 s = ivec2(sign(away));
	float here = cell_texel(i, frame.slot).r;
	if (s.x != 0) {
		float next = cell_texel(i + ivec2(s.x, 0), frame.slot).r;
		int w = cell_index_hm(i.x + s.x, frame.spacing.x) - cell_index_hm(i.x, frame.spacing.x);
		gradient.x = (next - here) * 2.0 / float(w);
	}
	if (s.y != 0) {
		float next = cell_texel(i + ivec2(0, s.y), frame.slot).r;
		int w = cell_index_hm(i.y + s.y, frame.spacing.y) - cell_index_hm(i.y, frame.spacing.y);
		gradient.y = (next - here) * 2.0 / float(w);
	}
	return gradient;
}

// The fragment's lattice cell on one axis: the index at or before x (tile-frame metres) and the
// fraction towards the next sample.
vec2 cell_axis_stop(CellFrame frame, float x_m, int axis) {
	int spacing = axis == 0 ? frame.spacing.x : frame.spacing.y;
	int p = clamp(int(floor(x_m * 2.0)), 0, CELL_SIDE_HM - 1);
	int index = cell_index_at(p, spacing);
	float p0 = float(cell_index_hm(index, spacing)) * 0.5;
	float p1 = float(cell_index_hm(index + 1, spacing)) * 0.5;
	return vec2(float(index), clamp((x_m - p0) / max(p1 - p0, 1e-6), 0.0, 1.0));
}

struct CellSeamHit {
	float distance;
	float line_distance;
	float signed_distance;
	int index;
	// The nearest point's parameter along the segment, 0 at a and 1 at b.
	float along;
};

// One row segment (tile-frame [ax, az, bx, bz]) at a point: the nearest point with the clamps
// of seams.rs `segment_at`, the distance to the segment's line for ties, and the side: the road
// (or the surface) lies on the segment's left, cross > 0.
CellSeamHit cell_segment_at(vec4 seg, vec2 p, int index) {
	vec2 a = seg.xy;
	vec2 ab = seg.zw - seg.xy;
	float len2 = dot(ab, ab);
	vec2 q = a;
	float cross_z = 0.0;
	float t = 0.0;
	if (len2 > 0.0) {
		t = dot(p - a, ab) / len2;
		cross_z = ab.x * (p.y - a.y) - ab.y * (p.x - a.x);
		q = t <= 0.0 ? a : (t >= 1.0 ? seg.zw : a + ab * t);
	}
	float d = length(p - q);
	float line = len2 > 0.0 ? abs(cross_z) / sqrt(len2) : 0.0;
	return CellSeamHit(d, line, cross_z > 0.0 ? -d : d, index, clamp(t, 0.0, 1.0));
}

// The nearest-seam total order of seams.rs `nearer_than`: smaller distance, then the larger
// distance to the line, then the smaller index.
bool cell_nearer(CellSeamHit a, CellSeamHit b) {
	if (a.distance != b.distance) {
		return a.distance < b.distance;
	}
	if (a.line_distance != b.line_distance) {
		return a.line_distance > b.line_distance;
	}
	return a.index < b.index;
}

// Whether the point of `hit` is on the surface's side of a material edge. A point on the edge's
// line between its ends is the surface's (sites.rs `polygon_holds`): there the cross product is 0
// and the distance is what rounding leaves, 0 or about 1e-6 m, so the sign alone gave some rows
// of a lattice line to the outside (`RENDER-103`).
bool cell_inside_edge(CellSeamHit hit) {
	return hit.signed_distance <= 0.0
		|| (hit.line_distance == 0.0 && hit.along > 0.0 && hit.along < 1.0);
}

// Whether a segment's ends lie on the two sides of the line through p and q, or on it: with p and
// q on the two sides of the segment's own line, the segment lies between them.
bool cell_segment_crosses(vec4 seg, vec2 p, vec2 q) {
	vec2 to = q - p;
	vec2 a = seg.xy - p;
	vec2 b = seg.zw - p;
	return (to.x * a.y - to.y * a.x) * (to.x * b.y - to.y * b.x) <= 0.0;
}

// A piece of a material edge (`RENDER-108`, paving_edges.rs `EdgePiece`, change both): its two row
// texels, `seg` the ends as a seam's and `side` = (bend, the grass fringe's width at a and at b, the
// paving's class plus 8 where open ground lies beyond).
struct CellPiece {
	vec4 seg;
	vec4 side;
};

CellPiece cell_piece(int index, ivec4 header) {
	return CellPiece(cell_row(header.y + 2 * index, header), cell_row(header.y + 2 * index + 1, header));
}

// A piece at a point: a straight one as a seam's segment; an arc (`bend`, the tangent of a quarter
// of its angle, positive with the centre on the left) by its circle inside its sector, elsewhere
// from its nearer end, signed by the tangent there, so where two pieces meet without a corner both
// give one side.
CellSeamHit cell_piece_at(CellPiece piece, vec2 p, int index) {
	float bend = piece.side.x;
	if (bend == 0.0) {
		return cell_segment_at(piece.seg, p, index);
	}
	vec2 a = piece.seg.xy;
	vec2 b = piece.seg.zw;
	vec2 ab = b - a;
	float turn = sign(bend);
	vec2 c = 0.5 * (a + b) + vec2(-ab.y, ab.x) * ((1.0 - bend * bend) / (4.0 * bend));
	float radius = length(ab) * (1.0 + bend * bend) / (4.0 * abs(bend));
	vec2 ca = a - c;
	vec2 cb = b - c;
	vec2 v = p - c;
	if (turn * (ca.x * v.y - ca.y * v.x) >= 0.0 && turn * (v.x * cb.y - v.y * cb.x) >= 0.0) {
		float reach = length(v);
		float out_m = turn * (reach - radius);
		vec2 q = c + v * (radius / max(reach, 1e-6));
		return CellSeamHit(abs(out_m), abs(out_m), out_m, index,
			clamp(dot(q - a, ab) / dot(ab, ab), 0.0, 1.0));
	}
	vec2 wa = p - a;
	vec2 wb = p - b;
	bool first = dot(wa, wa) <= dot(wb, wb);
	vec2 spoke = first ? ca : cb;
	vec2 w = first ? wa : wb;
	float side = -turn * (spoke.y * w.y + spoke.x * w.x);
	float d = length(w);
	return CellSeamHit(d, abs(side) / radius, side > 0.0 ? -d : d, index, first ? 0.0 : 1.0);
}

// Whether cell_mask gives open ground its distance to the nearest named edge, bare or not (`edge_m`),
// on squares no outline crosses too: the ground reads none there and is spared the pieces; the grass
// mask, drawn once, asks for it.
#ifndef CELL_LAWN_EDGE
#define CELL_LAWN_EDGE false
#endif

// How far round a fragment its clearance is wanted, metres: the grass mask's texel's diagonal. And
// how near a piece can tell the clearance there: within its cap of 0.75 m from a point so far off.
const float CELL_EVEN_M = 0.7072;
const float CELL_EVEN_REACH_M = 1.4572;

struct CellPaving {
	int class_id;
	// How far in from the paving's bare edge the fragment lies, metres, and how wide the grass
	// fringe is at that edge (0 none): 1e30 and 0 where no bare piece is named near, negative on
	// open ground.
	float edge_m;
	float soft_m;
	// For the grass mask alone (`CELL_LAWN_EDGE`): how the clearance `-edge_m` changes with the
	// place, a unit vector, where one straight bare piece alone tells it all round the fragment
	// (`CELL_EVEN_M`), else 0.
	vec2 slope;
};

struct CellMask {
	float sdf;
	// The road top at the nearest seam's nearest point (world metres) where the exact distance
	// was taken, else -1e30: what the outer-band overlap compares the terrain with (T24 (a)).
	float road_top;
	CellPaving paving;
};

// Corner `c` of the square whose lower corner is `i0`, tile-frame metres.
vec2 cell_corner_m(CellFrame frame, ivec2 i0, int c) {
	return vec2(
		float(cell_index_hm(i0.x + (c & 1), frame.spacing.x)),
		float(cell_index_hm(i0.y + (c >> 1), frame.spacing.y))
	) * 0.5;
}

// How near two pieces' distances are one distance, metres: `CELL_SAME_M` at a corner two pieces of
// one ring share, where only the arithmetic differs; `CELL_TIE_M` where two surfaces meet, whose
// corners and sides lie on each other as nearly as the world's coordinates place them.
const float CELL_SAME_M = 2e-5;
const float CELL_TIE_M = 1e-3;
// How far apart the two sides of a joint may lie, and how far two surfaces of two classes may
// overlap there (paving_edges.rs `JOINT_M`, both ways).
const float CELL_JOINT_M = 1e-2;
// Two lines nearer to each other than this, on whose opposite sides the paving lies, are one.
const float CELL_CUSP_M = 1e-4;

// The order of `cell_nearer` for a paving's pieces: of two as near, the one whose line is farther.
bool cell_piece_nearer(CellSeamHit a, CellSeamHit b) {
	return abs(a.distance - b.distance) > CELL_SAME_M
		? a.distance < b.distance
		: a.line_distance > b.line_distance;
}

// Whether `hit` is as near as the hit `best`, within `tie_m`, and its line no nearer.
bool cell_as_near(CellSeamHit hit, CellSeamHit best, float tie_m) {
	return hit.distance <= best.distance + tie_m && hit.line_distance >= best.line_distance - CELL_TIE_M;
}

// Whether the paving that holds the fragment by `own` ends in a point where the bare piece does: a
// round corner's arc runs out along the side it ends on, so both have one line there.
bool cell_cusp(CellSeamHit own, CellSeamHit bare) {
	return bare.line_distance > CELL_TIE_M
		&& abs(own.line_distance - bare.line_distance) < CELL_CUSP_M;
}

// Of the pieces a square names and lists, at a fragment: the nearest, the nearest bare one, and with
// the fragment on its surface's side the one of farthest line of those as near as the nearest.
struct CellNearest {
	CellSeamHit edge;
	CellSeamHit bare;
	CellSeamHit own;
	float own_least;
	// The distance to the nearest bare piece the fragment lies straight out from.
	float beyond_d;
	vec4 own_side;
	vec4 bare_side;
	vec4 bare_seg;
	// The pieces within CELL_EVEN_REACH_M, for the grass mask.
	int in_reach;
};

// Takes one piece into `near`; whether the fragment is on its surface's side.
bool cell_take_piece(inout CellNearest near, CellPiece piece, vec2 p, int index) {
	CellSeamHit hit = cell_piece_at(piece, p, index);
	bool holds = cell_inside_edge(hit);
	if (CELL_LAWN_EDGE && hit.distance < CELL_EVEN_REACH_M) {
		near.in_reach++;
	}
	if (cell_piece_nearer(hit, near.edge)) {
		near.edge = hit;
	}
	if (holds) {
		near.own_least = min(near.own_least, hit.distance);
		if (near.own.distance > near.own_least + CELL_TIE_M || (hit.distance <= near.own_least + CELL_TIE_M
			&& hit.line_distance > near.own.line_distance)) {
			near.own = hit;
			near.own_side = piece.side;
		}
	}
	if (piece.side.w >= 8.0) {
		if (cell_piece_nearer(hit, near.bare)) {
			near.bare = hit;
			near.bare_side = piece.side;
			near.bare_seg = piece.seg;
		}
		if (!holds && hit.along > 0.0 && hit.along < 1.0) {
			near.beyond_d = min(near.beyond_d, hit.distance);
		}
	}
	return holds;
}

// The lattice square a fragment lies in: its lower corner's texel index, the fractions across it and
// its four samples.
struct CellSquare {
	ivec2 i0;
	vec2 at;
	vec4 t00;
	vec4 t10;
	vec4 t01;
	vec4 t11;
	float spacing_m;
	// The samples' material words, or-ed: 16 or more where one names a piece.
	int words;
};

CellSquare cell_square(CellFrame frame, vec2 p) {
	vec2 sx = cell_axis_stop(frame, p.x, 0);
	vec2 sz = cell_axis_stop(frame, p.y, 1);
	CellSquare square;
	square.i0 = ivec2(int(sx.x), int(sz.x));
	square.at = vec2(sx.y, sz.y);
	square.t00 = cell_texel(square.i0, frame.slot);
	square.t10 = cell_texel(square.i0 + ivec2(1, 0), frame.slot);
	square.t01 = cell_texel(square.i0 + ivec2(0, 1), frame.slot);
	square.t11 = cell_texel(square.i0 + ivec2(1, 1), frame.slot);
	square.spacing_m = float(min(frame.spacing.x, frame.spacing.y)) * 0.5;
	square.words = cell_material_word(square.t00.a) | cell_material_word(square.t10.a)
		| cell_material_word(square.t01.a) | cell_material_word(square.t11.a);
	return square;
}

// What a fragment's square says of the road's seam, and the reads the paving's half then shares.
struct CellSeam {
	float sdf;
	float road_top;
	// Whether a seam is near, so that the next two were read: the slot's header and the counts of the
	// square's list (0 without one).
	bool beside;
	ivec4 header;
	int counts;
};

// The seam's half of cell_mask: bilinear sdf of the four samples around the fragment; within two
// texels of zero the exact signed distance to the nearest of their seams and their square's extra
// candidates.
CellSeam cell_seam(CellFrame frame, CellSquare square, vec2 p) {
	CellSeam seam;
	seam.sdf = mix(mix(square.t00.g, square.t10.g, square.at.x),
		mix(square.t01.g, square.t11.g, square.at.x), square.at.y);
	seam.road_top = -1e30;
	seam.header = ivec4(0);
	seam.counts = 0;
	// Most ground is near no seam: it is done before the arrays and loops below, which are dear on a
	// GPU (`RENDER-122`).
	seam.beside = abs(seam.sdf) < 2.0 * square.spacing_m;
	if (seam.beside) {
		vec4 t[4] = { square.t00, square.t10, square.t01, square.t11 };
		int list = cell_seam_list(t[0].b);
		ivec4 header = cell_header(frame.slot);
		int list_at = header.w + list - 1;
		seam.header = header;
		seam.counts = list > 0 ? cell_list_value(list_at, 0, header) : 0;
		CellSeamHit best = CellSeamHit(1e30, 0.0, 1e30, 1 << 30, 0.0);
		for (int c = 0; c < 4; c++) {
			int index = cell_seam_row(t[c].b);
			if (index < 0) {
				continue;
			}
			CellSeamHit hit = cell_segment_at(cell_row(index, header), p, index);
			if (cell_nearer(hit, best)) {
				best = hit;
			}
		}
		// The square's extra candidates (T48 (a)): the seams no corner names that may be nearest
		// in it.
		int seams = seam.counts & 4095;
		for (int k = 1; k <= seams; k++) {
			int index = cell_list_value(list_at, k, header);
			CellSeamHit hit = cell_segment_at(cell_row(index, header), p, index);
			if (cell_nearer(hit, best)) {
				best = hit;
			}
		}
		if (best.index < (1 << 30)) {
			seam.sdf = best.signed_distance;
			vec4 heights = cell_row(header.z + best.index, header);
			seam.road_top = mix(heights.x, heights.y, best.along);
		}
	}
	return seam;
}

// The paving's half of cell_mask, the material class and the distance to the paving's edge.
// The class: the nearest sample's where no sample names a piece of a material edge, and the four's
// where they agree and the square lists no piece (the outline does not pass through it). Else the
// nearest of the pieces named and listed decide: open ground where a bare one is as near as any and
// the fragment lies beyond it, unless a piece as near holds the fragment (`RENDER-108`). Beside a
// wall, a road or other paving, and for which paving it is, the samples do: the four's class where
// they agree, else the nearest's with no named edge between it and the fragment, and where an edge
// hides every sample, the nearest sample's on the fragment's side of the nearest edge.
// Without `edged` the distance is not wanted (no soft edge is drawn so far off), and where the outline
// does not cross the square nothing is read for it.
CellPaving cell_paving(CellFrame frame, CellSquare square, CellSeam seam, vec2 p, bool edged) {
	CellPaving mask;
	mask.slope = vec2(0.0);
	mask.soft_m = 0.0;
	if (square.words < 16) {
		mask.class_id = int(square.at.y < 0.5 ? (square.at.x < 0.5 ? square.t00.a : square.t10.a)
			: (square.at.x < 0.5 ? square.t01.a : square.t11.a)) & 7;
		mask.edge_m = mask.class_id > 0 ? 1e30 : -1e30;
		return mask;
	}
	ivec2 i0 = square.i0;
	vec4 t[4] = { square.t00, square.t10, square.t01, square.t11 };
	// The material word: 16 (piece + 1) + 8 pad + class, under a moved point's pad mark.
	int nearest = (square.at.x < 0.5 ? 0 : 1) + (square.at.y < 0.5 ? 0 : 2);
	mask.class_id = int(t[nearest].a) & 7;
	ivec4 classes = ivec4(vec4(t[0].a, t[1].a, t[2].a, t[3].a)) & ivec4(7);
	bool same = all(equal(classes, ivec4(mask.class_id)));
	mask.edge_m = mask.class_id > 0 ? 1e30 : -1e30;
	int list = cell_seam_list(t[0].b);
	// Open ground beside a yard, or paving without `edged`, where the outline does not pass.
	bool plain = !CELL_LAWN_EDGE && (mask.class_id == 0 || !edged);
	if (plain && list == 0 && same) {
		return mask;
	}
	// The pieces are read through the slot's header, and the square's list, if it has one, by its
	// counts.
	ivec4 header = seam.header;
	int counts = seam.counts;
	if (!seam.beside) {
		header = cell_header(frame.slot);
		counts = list > 0 ? cell_list_value(header.w + list - 1, 0, header) : 0;
	}
	int list_at = header.w + list - 1;
	int seams = counts & 4095;
	int listed = counts >> 12;
	bool settled = same && listed == 0;
	if (plain && settled) {
		return mask;
	}
	mask.edge_m = 1e30;
	// The pieces the samples name, each once: its number (-1: none, or named before), the piece
	// and whether the fragment is on its surface's side; then the square's listed ones. The two loops
	// stand apart, so that the first, of constant length, needs no indexed registers.
	int rows[4];
	CellPiece pieces[4];
	bool inside[4];
	CellNearest near;
	near.edge = CellSeamHit(1e30, 0.0, 1e30, 1 << 30, 0.0);
	near.bare = near.edge;
	near.own = near.edge;
	near.own_least = 1e30;
	near.beyond_d = 1e30;
	near.own_side = vec4(0.0);
	near.bare_side = vec4(0.0);
	near.bare_seg = vec4(0.0);
	near.in_reach = 0;
	for (int c = 0; c < 4; c++) {
		int index = cell_material_word(t[c].a) / 16 - 1;
		for (int k = 0; k < c; k++) {
			if (rows[k] == index) {
				index = -1;
			}
		}
		rows[c] = index;
		if (index < 0) {
			continue;
		}
		pieces[c] = cell_piece(index, header);
		inside[c] = cell_take_piece(near, pieces[c], p, index);
	}
	for (int k = 1; k <= listed; k++) {
		int index = cell_list_value(list_at, seams + k, header);
		cell_take_piece(near, cell_piece(index, header), p, index);
	}
	CellSeamHit edge = near.edge;
	CellSeamHit bare = near.bare;
	CellSeamHit own = near.own;
	vec4 bare_side = near.bare_side;
	if (CELL_LAWN_EDGE && near.in_reach == 1 && bare.index < (1 << 30) && bare_side.x == 0.0
		&& bare_side.y == bare_side.z) {
		vec2 ab = near.bare_seg.zw - near.bare_seg.xy;
		float len = length(ab);
		if (min(bare.along, 1.0 - bare.along) * len >= CELL_EVEN_M) {
			mask.slope = vec2(ab.y, -ab.x) / len;
		}
	}
	if (CELL_LAWN_EDGE && settled && mask.class_id == 0) {
		// Open ground whose square no outline crosses: only its distance was wanted.
		mask.edge_m = -edge.distance;
		mask.soft_m = bare.index < (1 << 30) ? mix(bare_side.y, bare_side.z, bare.along) : 0.0;
		return mask;
	}
	if (bare.index < (1 << 30)) {
		mask.edge_m = bare.distance;
		mask.soft_m = mix(bare_side.y, bare_side.z, bare.along);
		// Open ground has an edge between it and every sample on paving: none so near, and the
		// fragment only lies past the end of a piece whose neighbour no sample names. Where two
		// surfaces meet a bare side ends on the other's, whose paving goes on beyond it.
		float paved_d = 1e30;
		for (int c = 0; c < 4; c++) {
			if (classes[c] > 0) {
				paved_d = min(paved_d, distance(cell_corner_m(frame, i0, c), p));
			}
		}
		bool goes_on = near.beyond_d > bare.distance + CELL_SAME_M
			&& cell_as_near(own, bare, CELL_TIE_M) && !cell_cusp(own, bare);
		if (!settled && !cell_inside_edge(bare) && !goes_on
			&& bare.distance <= min(paved_d, edge.distance) + CELL_TIE_M) {
			mask.class_id = 0;
			mask.edge_m = -bare.distance;
			return mask;
		}
	}
	bool unseen = false;
	if (!same && edge.index < (1 << 30)) {
		float seen_d = 1e30;
		float side_d = 1e30;
		int side_class = mask.class_id;
		for (int c = 0; c < 4; c++) {
			vec2 corner = cell_corner_m(frame, i0, c);
			bool seen = true;
			bool same_side = true;
			for (int k = 0; k < 4; k++) {
				if (rows[k] < 0 || cell_inside_edge(cell_piece_at(pieces[k], corner, rows[k])) == inside[k]) {
					continue;
				}
				seen = seen && !cell_segment_crosses(pieces[k].seg, p, corner);
				same_side = same_side && rows[k] != edge.index;
			}
			float d = distance(corner, p);
			if (seen && d < seen_d) {
				seen_d = d;
				mask.class_id = classes[c];
			}
			if (same_side && d < side_d) {
				side_d = d;
				side_class = classes[c];
			}
		}
		unseen = seen_d == 1e30;
		if (unseen) {
			mask.class_id = side_class;
		}
	}
	// Open ground at the sample taken, but on the paving's side of the nearest edge, or no sample
	// to go by: the paving's whose edge holds the fragment.
	if (mask.class_id == 0 && own.index < (1 << 30) && (unseen || cell_as_near(own, edge, CELL_JOINT_M))) {
		mask.class_id = int(near.own_side.w) & 7;
	}
	mask.edge_m = mask.class_id > 0 ? mask.edge_m : -(CELL_LAWN_EDGE ? edge.distance : mask.edge_m);
	return mask;
}

// The exact seam mask and the material class at a fragment of a graded cell (docs/terrain.md
// "The exact seam mask"), in two halves that share no result: a pass that writes depth alone asks
// for the seam's, and the compiler drops the paving's with its loop over the pieces. It kept that
// loop while both stood in one function, whose early ends the seam's result hung on (`RENDER-108`).
CellMask cell_mask(CellFrame frame, vec2 p, bool edged) {
	CellSquare square = cell_square(frame, p);
	CellSeam seam = cell_seam(frame, square, p);
	return CellMask(seam.sdf, seam.road_top, cell_paving(frame, square, seam, p, edged));
}
#endif
