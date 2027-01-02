// The forest floor's impostor body (VEG-64), shared by floor_impostor.gdshader (one plant a
// layer) and floor_patch_impostor.gdshader (a patch of plants a layer), which set
// IMPOSTOR_FRAME_PX before including it: a camera-facing quad, cropped to the baked views around
// the view direction and blended over three of them, as the trees' impostors are
// (vegetation_impostor.gdshader), lit as the floor's cards are: the canopy's shade, the sun
// through the clouds, backlight, and a wrap where the baked normals under a texel disagree.

#include "res://scripts/shaders/vegetation_wind.gdshaderinc"
#include "res://scripts/shaders/vegetation_impostor.gdshaderinc"
#include "res://scripts/shaders/terrain_stroke_change.gdshaderinc"
#include "res://scripts/shaders/floor_fade.gdshaderinc"
#include "res://scripts/shaders/terrain_brush.gdshaderinc"
#include "res://scripts/shaders/vegetation_brush.gdshaderinc"

// Far draw origin, child width and four packed progress rows (zero width on individual cards).
instance uniform vec3 floor_children = vec3(0.0);
instance uniform vec4 floor_rows = vec4(0.0);
uniform float handoff_cell_m = 0.0;
// The cell of a plant or group where the floor draws groups (VEG-56): the group's own square
// (understory_floor.gd GROUP_M), so a square's plants and the picture of them trade whole.
const float GROUP_CELL_M = 3.0;
// Water points jitter around lattice vertices, land around cell centres.
vec2 handoff_cell(vec2 xz, float step_m) {
	vec2 grid = xz / step_m;
	return (handoff_cell_m < 0.0 ? floor(grid + 0.5) : floor(grid) + 0.5) * step_m;
}
uniform sampler2DArray albedo_atlas : source_color, filter_linear_mipmap, repeat_disable;
uniform sampler2DArray normal_atlas : filter_linear_mipmap, repeat_disable;
// One row per layer: texels 0-63 each baked view's coverage rectangle (frame UV), texel 64 the
// model's bounds centre (xyz) and the diameter its frames span (w), texel 65 its source material's
// response: specular (x), roughness (y) and backlight (z), cards (0, 1, 1) and the opaque mats
// (0.5, 0.92, 0), whose window material reflects the sky and transmits nothing; and the views along a side of its
// grid (w), 0 for the 8 of every bake but the groups' 4. A plant's texel 66 holds the band, in metres,
// over which its impostor takes over from its reduced model (xy), and 1 for a bed's standing stems (z).
uniform sampler2D layer_data : filter_nearest, repeat_disable;
// Wrap of the diffuse term by how far the baked normals under a texel disagree; see the trees'
// volume_wrap_gain.
uniform float volume_wrap_gain = 1.0;
// How far a plant in the open takes the ground's ambient under a cloud, as the grass does
// (scatter_plant.gdshaderinc open_sky): 1 on the water's plants, which no crown shades.
uniform float open_sky_share = 0.0;
// The baked cover a texel draws from. Thin stems and small pads fill under half of a far texel, so
// the water's plants cut lower, or a bed would thin to specks as the camera draws back.
uniform float alpha_cut = 0.4;
uniform float ground_shadow_ambient = 0.5;
// What brings the bake's colour to that of the plants it stands for, seen on the same ground (VEG-46):
// one for every plant's picture, and a patch's own by layer (layer_data texel 66).
uniform vec3 picture_gain = vec3(1.0);
#ifdef FLOOR_IMPOSTOR_FLAT
varying flat vec3 patch_gain;
#endif
global uniform vec4 scene_floor_ambient_light : source_color;
// Standing stems (layer_data texel 66 z) are far thinner than a texel, so a texel holds a share of
// them, and one cut over the whole view drew a clump as a solid block about three times its cover.
// Each STEM_M wide column of the view, or a pixel's width where that is wider, takes a cut of its
// own instead, so a texel draws its share as upright stems with water between them, at every
// distance. STEM_GAIN returns the stems the bake's samples miss.
const float STEM_M = 0.03;
const float STEM_GAIN = 1.25;
// The height, in the plant's own frame, below which a quad corner would stand in the ground.
const float FOOT_Y = 0.02;
// Metres a quad laid on the ground (a patch, or a low mat's impostor) stands nearer along the
// view: a base, and a share of its distance. A land plant's upright impostor takes it too, so
// the floor's impostors keep their order among themselves.
const vec2 PATCH_PULL = vec2(0.15, 0.003);
// The most a floating pad's corner slides along the view onto its plane, in quad sizes: a view
// down to a degree above the water.
const float FLOAT_SLIDE = 50.0;
#ifdef FLOOR_IMPOSTOR_FLAT
// The far chunk's cover lattice (floor_layout/far.rs far_cover: open ground, the floor's set
// and the stand ramp, 0 to 1) and its bounds (origin xz, size xz). A patch draws a pixel where a
// hash of its ground point's PATCH_FRAY_M cell lies under the cover there, so the floor frays
// into meadow and keeps off roads at about a plant's grain, as the plants do, not by its squares.
// Read bilinear: nearest, the fray followed the lattice's 1.5 m steps along every stand edge.
uniform sampler2D patch_cover : filter_linear, repeat_disable;
uniform vec4 patch_cover_bounds = vec4(0.0, 0.0, 1.0, 1.0);
const float PATCH_FRAY_M = 0.3;
// A PATCH_FRAY_M cell's hash, 0 to 1, salted, from 32-bit integer arithmetic. The sine hash it
// replaced took dot products near 6e6 at the far side of a 20 km map, where float32 steps by
// 0.5: its values fell into a lattice, and a floor at partial cover (beside exposed bedrock,
// VEG-48) drew a regular grid of dots.
float patch_fray_hash(vec2 cell, uint salt) {
	uvec2 p = uvec2(ivec2(cell));
	uint mixed = (p.x * 0x27d4eb2du) ^ (p.y * 0x165667b1u) ^ (salt * 0x9e3779b9u);
	mixed ^= mixed >> 15u;
	mixed *= 0x2c1b3c6du;
	mixed ^= mixed >> 12u;
	mixed *= 0x297a2d39u;
	mixed ^= mixed >> 15u;
	return float(mixed & 0xffffffu) / 16777215.0;
}
// The patch kept: a rounded square (superellipse of power 4) of PATCH_EDGE_M half-width, its rim
// ragged inward by up to PATCH_RAGGED of it per PATCH_FRAY_M cell, from a hash seeded per patch
// (INSTANCE_CUSTOM.w), so scattered patches overlap without straight seams.
const float PATCH_EDGE_M = 1.5;
const float PATCH_RAGGED = 0.2;
// A group (VEG-56; its seed, INSTANCE_CUSTOM.w, is floor_layout/far.rs GROUP_SEED): no rim, as each
// plant lies in one group, and its instance basis is sheared along the ground's slope.
const float GROUP_SEED = 1.5;
const float GROUP_LIFT_M = 3.0;
// The height the baked views are lined up on, about the carpet's own: see plane_point.
const float PATCH_PLANE_M = 0.08;
// The pixel's ground point in the patch's own frame (xy) and the patch's edge seed (z, the same
// at every corner): one varying, as the shader stands at the stage's limit.
varying vec3 patch_frame;
varying vec3 patch_ground;
#endif

// World XZ of the quad's point, where a brush footprint is drawn as on the ground under it.
varying vec2 brush_xz;
// Where the zoning overlay is read: a plant's foot (one colour a plant, as grass takes its root's)
// or, on a patch, the ground point under each pixel.
varying vec3 zoning_at;
// Frame UVs 0 (xy) and 1 (zw).
varying vec4 frame_uv01;
// Frame UV 2 (xy), the array layer (z) and the shadow keep (w).
varying vec4 frame_uv2_layer;
// Atlas cells 0 (xy) and 1 (zw), and cell 2 (xy) with the views along a side of the grid (z).
varying flat vec4 cells01;
varying flat vec3 cell2;
varying flat vec3 weights;
varying float canopy_light;
varying float volume_wrap;
varying flat float cloud_sun;
// The layer's specular (x), roughness (y) and backlight share (z), and the share of its colour
// drawn as painted (w): a mat's beside groups, as the opaque mat it stands for is drawn.
varying flat vec4 response;
#ifndef FLOOR_IMPOSTOR_FLAT
// A stem plant's columns across its view (x; 0 for any other plant) and its seed (y).
varying flat vec2 stem_columns;
#endif

// Baked object-space normals to view space, for this instance (the fragment stage of a MultiMesh
// sees the node's normal matrix, not the instance's).
varying flat mat3 normal_to_view;

// project_frame for a grid of `views` views a side.
vec2 project_view(vec3 offset, vec2 cell, float views) {
	vec3 d = hemi_decode((cell + 0.5) / views * 2.0 - 1.0);
	vec3 right = normalize(cross(vec3(0.0, 1.0, 0.0), d));
	return vec2(dot(offset, right), -dot(offset, cross(d, right))) + 0.5;
}

#ifdef FLOOR_IMPOSTOR_FLAT
// The rotation that turns a patch's ground, the plane of height slope.x * x + slope.y * z in the
// patch's own frame (INSTANCE_CUSTOM.yz), level: the shortest turn of its normal n onto +y. The
// views were baked of a patch lying level and are looked up in this frame, so a patch on a slope
// shows the view of its ground the camera has, not the one of level ground at the camera's
// elevation. Looked up by elevation above the horizon, a slope faced from below took the bake's
// edge-on views, whose thin strips drew a dark band of spots across it.
mat3 ground_frame(vec2 slope) {
	vec3 n = normalize(vec3(-slope.x, 1.0, -slope.y));
	// Rodrigues for axis n x y = (-n.z, 0, n.x): I + K + K^2 / (1 + n.y), K its cross matrix.
	mat3 k = mat3(vec3(0.0, n.x, 0.0), vec3(-n.x, 0.0, -n.z), vec3(0.0, n.z, 0.0));
	return mat3(1.0) + k + k * k / (1.0 + n.y);
}

// The point `offset` (quad units about the bounds' centre) moved along `d` onto the level plane at
// `drop`. A group is a carpet 3 m wide, so its views agree on that plane: blended where they cross
// the quad facing the camera instead, the three views of a plant at the patch's edge stood up to
// 0.3 m apart, which mixed plants, moss and litter into one blurred tone.
vec3 plane_point(vec3 offset, vec3 d, float drop) {
	return offset + d * ((drop - offset.y) / max(d.y, 0.05));
}

// impostor_crop for views lined up on that plane.
vec4 plane_crop(vec4 crop, vec3 right, vec3 up, vec2 cell, float views, vec4 rect, float pad, float drop) {
	vec3 d = hemi_decode((cell + 0.5) / views * 2.0 - 1.0);
	vec3 frame_right = normalize(cross(vec3(0.0, 1.0, 0.0), d));
	vec3 frame_up = cross(d, frame_right);
	rect += vec4(-pad, -pad, pad, pad);
	for (int i = 0; i < 4; i++) {
		vec2 uv = vec2((i & 1) == 0 ? rect.x : rect.z, (i & 2) == 0 ? rect.y : rect.w) - 0.5;
		vec3 at = plane_point(frame_right * uv.x - frame_up * uv.y, d, drop);
		vec2 p = vec2(dot(at, right), dot(at, up));
		crop = vec4(min(crop.xy, p), max(crop.zw, p));
	}
	return crop;
}
#endif

void vertex() {
	int layer = int(INSTANCE_CUSTOM.x + 0.5);
	vec4 bounds = texelFetch(layer_data, ivec2(64, layer), 0);
	vec3 centre = bounds.xyz;
	vec4 answer = texelFetch(layer_data, ivec2(65, layer), 0);
	response = vec4(answer.xyz, 0.0);
#ifdef FLOOR_IMPOSTOR_FLAT
	patch_gain = texelFetch(layer_data, ivec2(66, layer), 0).rgb;
#else
	response.w = INSTANCE_CUSTOM.w > 0.5 ? 1.0 - answer.z : 0.0;
	stem_columns = texelFetch(layer_data, ivec2(66, layer), 0).z > 0.5
		? vec2(bounds.w * length(MODEL_MATRIX[0].xyz) / STEM_M, fract(dot(MODEL_MATRIX[3].xz, vec2(0.137, 0.291))) * 977.0)
		: vec2(0.0);
#endif
	float views = answer.w > 0.0 ? answer.w : 8.0;
	float size = bounds.w;
	// The frame the views are taken in: the plant's own, or a patch's ground (see ground_frame).
	mat3 to_frame = mat3(1.0);
#ifdef FLOOR_IMPOSTOR_FLAT
	// A group's basis carries its slope, and INSTANCE_CUSTOM.y how far the ground rises over its plane.
	bool on_basis = INSTANCE_CUSTOM.w > GROUP_SEED;
	to_frame = on_basis ? mat3(1.0) : ground_frame(INSTANCE_CUSTOM.yz);
#endif
	vec3 camera_object = to_frame * (inverse(MODEL_MATRIX) * vec4(CAMERA_POSITION_WORLD, 1.0)).xyz;
	vec3 view = normalize(camera_object - centre);
	vec2 f = (hemi_encode(view) * 0.5 + 0.5) * views - 0.5;
	vec2 base = floor(f);
	vec2 part = fract(f);
	vec2 cell0;
	if (part.x + part.y < 1.0) {
		cell0 = base;
		weights = vec3(1.0 - part.x - part.y, part.x, part.y);
	} else {
		cell0 = base + vec2(1.0);
		weights = vec3(part.x + part.y - 1.0, 1.0 - part.y, 1.0 - part.x);
	}
	cell0 = clamp(cell0, vec2(0.0), vec2(views - 1.0));
	vec2 cell1 = clamp(base + vec2(1.0, 0.0), vec2(0.0), vec2(views - 1.0));
	cell2 = vec3(clamp(base + vec2(0.0, 1.0), vec2(0.0), vec2(views - 1.0)), views);
	vec3 right = cross(vec3(0.0, 1.0, 0.0), view);
	right = dot(right, right) > 0.000001 ? normalize(right) : vec3(1.0, 0.0, 0.0);
	vec3 up = cross(view, right);
	float quad_m = size * length(MODEL_MATRIX[0].xyz);
	float pixel_m = 2.0 * distance((MODEL_MATRIX * vec4(centre, 1.0)).xyz, CAMERA_POSITION_WORLD)
		/ (PROJECTION_MATRIX[1][1] * VIEWPORT_SIZE.y);
	// The pad is reckoned at 8 views' texels; fewer views have finer ones, which it covers.
	float pad = impostor_crop_pad(pixel_m / quad_m);
	vec4 crop = vec4(1.0e9, 1.0e9, -1.0e9, -1.0e9);
	for (int i = 0; i < 3; i++) {
		vec2 cell = i == 0 ? cell0 : (i == 1 ? cell1 : cell2.xy);
		vec4 rect = texelFetch(layer_data, ivec2(int(cell.x) + int(views) * int(cell.y), layer), 0);
#ifdef FLOOR_IMPOSTOR_FLAT
		crop = views < 8.0 ? plane_crop(crop, right, up, cell, views, rect, pad, (PATCH_PLANE_M - centre.y) / size)
			: impostor_crop(crop, right, up, cell, rect, pad);
#else
		crop = impostor_crop(crop, right, up, cell, rect, pad);
#endif
	}
	vec3 offset = impostor_crop_offset(crop, right, up, UV);
	VERTEX = centre + offset * size;
#ifdef FLOOR_IMPOSTOR_FLAT
	if (views < 8.0) {
		offset = plane_point(offset, view, (PATCH_PLANE_M - centre.y) / size);
	}
#endif
	// A floor plant's centre lies at the ground, so the quad's lower half sank into the terrain and a
	// mat drew half its cover. A corner under the plant's foot slides toward the camera along the
	// view until it stands on it: the views are orthographic along the view, so it samples the same
	// texels, and the quad tilts out of the ground. The slide is bounded by the bounds, which leaves
	// a grazing view's lower edge in the ground. Writing each pixel's baked depth instead cost the
	// early depth test and doubled an eye-level forest frame.
#ifdef FLOOR_IMPOSTOR_FLAT
	// A patch is under half a metre tall: every corner slides along the view onto the ground, so
	// the quad lies on it and its depth and the shadows it samples are the ground's, not those of
	// points up to a few metres above it. The ground is the plane through the patch's foot at its
	// slope, level in the ground frame: on a level plane the rising ground hid it along its
	// contours. Bounded by the bounds both ways, so a grazing view's upper edge stays near the
	// patch. Then it stands PATCH_PULL nearer along the view, which the image does not see, against
	// the coarser ground the terrain draws far off; then back to the patch's own frame.
	VERTEX += view * clamp((FOOT_Y - VERTEX.y) / max(view.y, 0.001), -size, size);
	VERTEX += view * (PATCH_PULL.x + PATCH_PULL.y * length(camera_object - VERTEX));
	vec3 lift = vec3(0.0);
	if (on_basis) {
		// Along the view, which the image does not see either; at most GROUP_LIFT_M nearer.
		lift = view * min(INSTANCE_CUSTOM.y / max(view.y, 0.05), GROUP_LIFT_M);
		VERTEX += lift;
	}
	patch_frame = vec3(VERTEX.xz, INSTANCE_CUSTOM.w);
	VERTEX = transpose(to_frame) * VERTEX;
	view = transpose(to_frame) * view;
#else
	if (INSTANCE_CUSTOM.y > 1.5) {
		// A pad floating on the water (INSTANCE_CUSTOM.y 2; understory_floor.gd SURFACE_FORMS),
		// its instance at the height it floats: every corner slides along the view onto the
		// plane through it, unbounded but for a camera at the water's own level. The views are
		// orthographic, so the pad lies in its own plane, all of it above the water the near
		// levels float over. Standing, the near half of a pad's image sank under the surface and
		// the far half stood up to a tenth of a metre above it.
		VERTEX += view * clamp(-VERTEX.y / max(view.y, 0.02), -FLOAT_SLIDE * size, FLOAT_SLIDE * size);
		if (rotor_wind.w > 0.0) {
			VERTEX += inverse(mat3(MODEL_MATRIX)) * rotor_wind_float((MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz);
		}
	} else if (INSTANCE_CUSTOM.y > 0.5) {
		// A low mat that lies along the ground (lichen, moss, litter; INSTANCE_CUSTOM.y, its
		// transform already tilted to the slope): standing, a grazing view sank most of the quad
		// and the mats between 24 and 40 m left bare ground. It lies on its own ground plane as a
		// patch does, at its own bounds' centre height: on one plane for every mat the litter,
		// the most numerous, drew over the lichen that lies on it (VEG-51).
		VERTEX += view * clamp((centre.y - VERTEX.y) / max(view.y, 0.001), -size, size);
		VERTEX += view * (PATCH_PULL.x + PATCH_PULL.y * length(camera_object - VERTEX));
	} else {
		if (VERTEX.y < FOOT_Y) {
			VERTEX += view * min((FOOT_Y - VERTEX.y) / max(view.y, 0.001), size);
		}
		// The mats' pull too, so a shrub keeps standing in front of the litter and lichen it
		// grows from; without it the pulled mats covered crowberry and heather (VEG-51).
		VERTEX += view * (PATCH_PULL.x + PATCH_PULL.y * length(camera_object - VERTEX));
	}
	if (INSTANCE_CUSTOM.z > 0.0) {
		// An upright plant that sways (INSTANCE_CUSTOM.z its height, as its models' floor_sway_height_m)
		// bends its quad as its reduced model bends, by each corner's height, so the hand-over
		// keeps the motion.
		float scale = length(MODEL_MATRIX[1].xyz);
		vec3 bend = floor_wind_bend(MODEL_MATRIX[3].xyz, VERTEX.y * scale, INSTANCE_CUSTOM.z * scale,
			distance(MODEL_MATRIX[3].xyz, MAIN_CAM_INV_VIEW_MATRIX[3].xyz), VIEWPORT_SIZE);
		VERTEX += transpose(mat3(MODEL_MATRIX)) * bend / (scale * scale);
	}
#endif
	NORMAL = view;
	mat3 turn = MODEL_NORMAL_MATRIX;
#ifdef FLOOR_IMPOSTOR_FLAT
	if (on_basis) {
		// The mats lie on the slope (LIES_FLAT), as a patch's do: tilt, not shear, the normals.
		vec3 across = MODEL_MATRIX[0].xyz;
		vec3 along = MODEL_MATRIX[2].xyz;
		vec2 grade = vec2(across.y * across.x + along.y * along.x, across.y * across.z + along.y * along.z);
		across.y = 0.0;
		along.y = 0.0;
		turn = transpose(ground_frame(grade)) * mat3(across, vec3(0.0, 1.0, 0.0), along);
	}
#endif
	normal_to_view = mat3(VIEW_MATRIX) * turn * transpose(to_frame);
#ifdef FLOOR_IMPOSTOR_FLAT
	zoning_at = (MODEL_MATRIX * vec4(VERTEX - lift, 1.0)).xyz;
	brush_xz = zoning_at.xz;
#else
	brush_xz = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xz;
	zoning_at = MODEL_MATRIX[3].xyz;
#endif
#ifdef FLOOR_IMPOSTOR_FLAT
	patch_ground = (MODEL_MATRIX * vec4(VERTEX - lift, 1.0)).xyz;
	patch_ground.y = 0.0; // Signed child progress. Only xz carries position.
#endif
	frame_uv01 = vec4(project_view(offset, cell0, views), project_view(offset, cell1, views));
	cells01 = vec4(cell0, cell1);
	float view_distance_m = distance(MODEL_MATRIX[3].xyz, MAIN_CAM_INV_VIEW_MATRIX[3].xyz);
	frame_uv2_layer = vec4(project_view(offset, cell2.xy, views), float(layer), vegetation_shadow_keep(view_distance_m));
	cloud_sun = vegetation_cloud_sun(MODEL_MATRIX[3].xyz);
	// Ground cover, as the floor's cards: no base shade under a trunk.
	canopy_light = vegetation_canopy_shade(MODEL_MATRIX[3].xz, view_distance_m, CANOPY_BASE_TOP_M);
	float stroke_lift = terrain_stroke_change_since(MODEL_MATRIX[3].xz, floor_strokes);
	if (stroke_lift != 0.0) {
		VERTEX += inverse(mat3(MODEL_MATRIX)) * vec3(0.0, stroke_lift, 0.0);
	}
	vec3 root = MODEL_MATRIX[3].xyz;
	float cell_m = abs(handoff_cell_m);
#ifdef FLOOR_IMPOSTOR_FLAT
	cell_m = INSTANCE_CUSTOM.w > GROUP_SEED ? GROUP_CELL_M : cell_m;
#else
	cell_m = INSTANCE_CUSTOM.w > 0.5 ? GROUP_CELL_M : cell_m;
#endif
	bool keep;
	if (handoff_cell_m == 0.0 || (floor_children.z > 0.0 && abs(floor_cut) == 1.0
			&& view_distance_m >= floor_fade_in_m.y + cell_m)) {
		// Beyond one cell of the band the snapped root cannot cross back.
		keep = floor_fade_keeps(root, MAIN_CAM_INV_VIEW_MATRIX[3].xyz);
	} else {
		bool parent = floor_children.z > 0.0;
		vec2 band = parent ? floor_fade_in_m : floor_fade_m;
		vec2 anchor = handoff_cell(root.xz, cell_m);
		float d = distance(vec3(anchor.x, root.y, anchor.y), MAIN_CAM_INV_VIEW_MATRIX[3].xyz);
		bool near_side = d < band.x || (d < band.y && floor_fade_hash(anchor) < 1.0 - smoothstep(band.x, band.y, d));
		if (parent && near_side) {
			ivec2 cell = ivec2(clamp((anchor - floor_children.xy) / floor_children.z, vec2(0.0), vec2(3.0)));
			int code = (int(floor_rows[cell.y]) >> (4 * cell.x)) & 15;
			float ready = float(code & 7) * 0.25;
#ifdef FLOOR_IMPOSTOR_FLAT
			// A single patch can span the whole close-up. During arrival
			// transfer small pieces of it, still culling complete cells here.
			keep = ready < 1.0;
			patch_ground.y = code >= 8 ? -ready : ready;
#else
			keep = (floor_rank(anchor) >= ready) != (code >= 8);
#endif
		} else if (parent) {
			keep = floor_fade_hash(root.xz) < 1.0 - smoothstep(floor_fade_m.x, floor_fade_m.y, view_distance_m);
		} else {
			keep = near_side && floor_fade_hash(root.xz) >= floor_taken(floor_fade_in_m, view_distance_m);
		}
#ifndef FLOOR_IMPOSTOR_FLAT
		keep = keep && floor_published(parent || handoff_cell_m > 0.0 ? root.xz : anchor);
#endif
	}
#ifndef FLOOR_IMPOSTOR_FLAT
	// Each layer takes over from its reduced model at its own distance.
	keep = keep && floor_fade_hash(root.xz)
		>= floor_taken(texelFetch(layer_data, ivec2(66, layer), 0).xy, view_distance_m);
#endif
	if (!keep) {
		VERTEX = vec3(0.0);
	}
}

// Texels along a side of this layer's views: every layer is one size, however many views it holds.
float view_px() {
	return FRAME_PX * 8.0 / cell2.z;
}

// The last independent mip of a view: a coarser one would read the neighbouring views.
float frame_lod(vec2 uv) {
	float footprint = max(length(dFdx(uv)), length(dFdy(uv))) * view_px();
	return clamp(log2(max(footprint, 1.0)), 0.0, log2(view_px()));
}

vec3 atlas_uv(vec2 uv, vec2 cell, float mip) {
	float inset = 0.5 * exp2(mip) / view_px();
	return vec3((cell + clamp(uv, vec2(inset), vec2(1.0 - inset))) / cell2.z, frame_uv2_layer.z);
}

// Each integer mip clamped to its own frame, then blended (see vegetation_impostor.gdshader).
vec4 atlas_sample(sampler2DArray atlas, vec2 uv, vec2 cell, float lod) {
	float lo = floor(lod);
	float hi = min(lo + 1.0, log2(view_px()));
	return mix(textureLod(atlas, atlas_uv(uv, cell, lo), lo),
		textureLod(atlas, atlas_uv(uv, cell, hi), hi), fract(lod));
}

void fragment() {
#ifdef FLOOR_IMPOSTOR_FLAT
	// R frays natural gaps. G thins by the stable seed of a whole plant
	// cluster, so the built edge never acquires the fine stipple pattern.
	if (patch_ground.y != 0.0 || floor_cut < 1.0) {
		vec2 point = floor(patch_ground.xz * 10.0);
		float rank = patch_fray_hash(point, 1001u);
		if (!floor_published(point) || (patch_ground.y < 0.0 ? rank >= -patch_ground.y : rank < patch_ground.y)) {
			discard;
		}
	}
	vec2 cover = texture(patch_cover, (patch_ground.xz - patch_cover_bounds.xy) / patch_cover_bounds.zw).rg;
	vec2 cell = floor(patch_ground.xz / PATCH_FRAY_M);
	bool group = patch_frame.z > GROUP_SEED;
	// A group thins toward a road as its plants do, by the margin on their cover.
	if ((!group && patch_frame.z >= cover.g) || patch_fray_hash(cell, 0u) >= (group ? cover.r * cover.g : cover.r)) {
		discard;
	}
	vec2 rim = abs(patch_frame.xy) / PATCH_EDGE_M;
	rim *= rim;
	// Seeded per patch: its INSTANCE_CUSTOM.w, thousandths 0 to 0.999 (floor_layout/far.rs).
	float ragged = patch_fray_hash(cell, uint(patch_frame.z * 1000.0 + 0.5) + 1u);
	if (!group && sqrt(sqrt(dot(rim, rim))) > 1.0 - PATCH_RAGGED * ragged) {
		discard;
	}
#endif
	float lod0 = frame_lod(frame_uv01.xy);
	float lod1 = frame_lod(frame_uv01.zw);
	float lod2 = frame_lod(frame_uv2_layer.xy);
	vec4 albedo = atlas_sample(albedo_atlas, frame_uv01.xy, cells01.xy, lod0) * weights.x
		+ atlas_sample(albedo_atlas, frame_uv01.zw, cells01.zw, lod1) * weights.y
		+ atlas_sample(albedo_atlas, frame_uv2_layer.xy, cell2.xy, lod2) * weights.z;
	vec4 facing = atlas_sample(normal_atlas, frame_uv01.xy, cells01.xy, lod0) * weights.x
		+ atlas_sample(normal_atlas, frame_uv01.zw, cells01.zw, lod1) * weights.y
		+ atlas_sample(normal_atlas, frame_uv2_layer.xy, cell2.xy, lod2) * weights.z;
	vec3 n = facing.xyz * 2.0 - 1.0;
	float spread = 1.0 - clamp(length(n), 0.0, 1.0);
	NORMAL = normalize(normal_to_view * normalize(n + vec3(0.0, 0.0001, 0.0)));
	vec3 answer = response.xyz;
	// The bank's blades are told from the wood's floor by their light passed (OPEN_FORMS).
	float open_sky = max(open_sky_share, smoothstep(1.0, 3.0, answer.z));
#ifdef FLOOR_IMPOSTOR_FLAT
	albedo.rgb *= patch_gain;
#else
	albedo.rgb *= mix(picture_gain, vec3(1.0), open_sky);
#endif
	// The near models of the lake's plants (building_windows.gdshader) draw their colour as painted.
	vec3 colour = mix(foliage_colour(albedo.rgb), albedo.rgb, max(response.w, open_sky));
#ifdef FLOOR_IMPOSTOR_FLAT
	if (cell2.z < 8.0) {
		// A group's bake keeps the share of leaves under each texel (the normal's alpha): the
		// bilberry answers the light as cards do and the moss beside it as the opaque mats do, drawn
		// as painted. One share a layer dimmed the leaves by the number of litter pieces.
		answer = mix(vec3(0.5, 0.92, 0.0), vec3(0.0, 1.0, 1.0), facing.a);
		colour = mix(albedo.rgb, colour, facing.a);
	}
#endif
	ALBEDO = colour * canopy_light;
	BACKLIGHT = vegetation_backlight(albedo.rgb) * canopy_light * answer.z;
	if (open_sky > 0.0) {
		IRRADIANCE = vec4(ground_shadow_ambient * scene_floor_ambient_light.rgb, open_sky * (1.0 - cloud_sun));
	}
	ROUGHNESS = answer.y;
	SPECULAR = answer.x;
	volume_wrap = clamp(volume_wrap_gain * spread, 0.0, 1.0);
	ALPHA = albedo.a;
	ALPHA_SCISSOR_THRESHOLD = alpha_cut;
#ifndef FLOOR_IMPOSTOR_FLAT
	if (stem_columns.x > 0.0) {
		float pixel = max(fwidth(frame_uv01.x) * stem_columns.x, 1.0);
		float column = floor(frame_uv01.x * stem_columns.x / exp2(ceil(log2(pixel) - 0.25)));
		ALPHA = clamp(albedo.a * STEM_GAIN, 0.0, 1.0);
		ALPHA_SCISSOR_THRESHOLD = 0.03 + 0.97 * fract(sin(column * 12.9898 + stem_columns.y) * 43758.547);
	}
#endif
	// The zoning overlay and brush footprint the ground and grass draw: the floor covers the
	// ground, so it carries them too.
	if (vegetation_brush_enabled) {
		apply_vegetation_brush(brush_xz, ALBEDO, EMISSION);
	}
	if (terrain_brush_enabled) {
		apply_terrain_brush((INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz, ALBEDO, EMISSION);
	}
}

void light() {
	float shadow = vegetation_shadow(ATTENUATION, LIGHT_IS_DIRECTIONAL, frame_uv2_layer.w);
	if (LIGHT_IS_DIRECTIONAL) {
		shadow *= cloud_sun;
	}
	DIFFUSE_LIGHT += vegetation_diffuse_light(NORMAL, LIGHT, LIGHT_COLOR, shadow, BACKLIGHT,
		volume_wrap);
}
