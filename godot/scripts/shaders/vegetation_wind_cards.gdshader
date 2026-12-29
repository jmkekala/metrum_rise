shader_type spatial;
render_mode world_vertex_coords, cull_disabled;

#include "res://scripts/shaders/vegetation_wind.gdshaderinc"
#include "res://scripts/shaders/terrain_stroke_change.gdshaderinc"
#include "res://scripts/shaders/driven_press.gdshaderinc"
#include "res://scripts/shaders/floor_fade.gdshaderinc"
#include "res://scripts/shaders/terrain_brush.gdshaderinc"

uniform sampler2D foliage_mask : source_color, filter_linear_mipmap, repeat_enable;
// Mean linear shade the atlas bake scales each cell's opaque texels to; see
// tools/bake_foliage_atlas.py, which reads it from here.
const float LEAF_SHADE_MEAN = 0.6;
// Mean linear colour of the opaque texels of `foliage_mask`, and the mean of its mip-4 alpha under
// them. The shared understory atlas is a grey shade at LEAF_SHADE_MEAN; a canopy tree's own atlas
// carries its leaf colour, and tools/prepare_tree_models.py measures both means for it. Dividing
// by the mean keeps vertex colour the mean albedo, which the distant levels read.
uniform vec3 leaf_mean = vec3(0.6);
uniform float leaf_depth_mean = 0.675;
// Leaf albedo share of this form; see LEAF_ALBEDO_SCALE in tree_species.gd.
uniform float leaf_albedo_scale = 1.0;
// Leaf chroma share of this form; see LEAF_CHROMA in tree_species.gd. The floor's cards keep
// FOLIAGE_CHROMA.
uniform float leaf_chroma = 0.78;
// Specular of the cards; the forest floor's (tree_species.gd) takes none.
uniform float leaf_specular = 0.5;

varying float canopy_light;
varying float shadow_keep;
varying float crown_height;
// Stand closure of a canopy tree, from its instance data; understory has none.
varying flat float stand_closure;
varying flat float crossfade;
// Dither thresholds this level keeps, as [x, y); see vegetation_level_keeps.
varying flat vec2 dither;
// One for canopy trees, which have impostors to hand over to. Understory shares these materials
// and keeps its own ranges, so it stays at zero. Set per instance by vegetation.gd.
instance uniform float hands_over = 0.0;

// Share of direct sunlight the clouds let through to this tree.
varying flat float cloud_sun;

void vertex() {
	cloud_sun = vegetation_cloud_sun(MODEL_MATRIX[3].xyz);
	// Measured before the displacement, which is bounded by about two and a half metres and cannot change
	// which side of the gate a tree falls on. One distance now serves both terms. Measured to the
	// main camera, so a tree that casts from its branches sways its shadow with it; the shadow
	// pass's larger VIEWPORT_SIZE only keeps a few pixels more of the sway's fade-out.
	float view_distance_m = distance(VERTEX, MAIN_CAM_INV_VIEW_MATRIX[3].xyz);
	float gust;
	VERTEX += vegetation_wind_offset(MODEL_MATRIX[3].xz, COLOR.a, weather_wind.x, view_distance_m,
		VIEWPORT_SIZE, gust);
	if (rotor_wind.w > 0.0) {
		VERTEX += rotor_wind_push(VERTEX, hands_over > 0.5 ? COLOR.a - 0.16 : COLOR.a);
	}
	// Understory is ground cover rather than a trunk under a crown, so it takes no base shade.
	crown_height = (VERTEX.y - MODEL_MATRIX[3].y) / length(MODEL_MATRIX[1].xyz);
	stand_closure = hands_over > 0.5 ? INSTANCE_CUSTOM.x : 0.0;
	canopy_light = vegetation_canopy_shade(MODEL_MATRIX[3].xz, view_distance_m, hands_over > 0.5
		? (VERTEX.y - MODEL_MATRIX[3].y) / length(MODEL_MATRIX[1].xyz) : CANOPY_BASE_TOP_M)
		* vegetation_gust_sheen(gust);
	shadow_keep = vegetation_shadow_keep(view_distance_m);
	crossfade = hands_over > 0.5
		? vegetation_crossfade(MODEL_MATRIX[3].xyz, MAIN_CAM_INV_VIEW_MATRIX[3].xyz,
			vegetation_small_tree_reach(length(MODEL_MATRIX[1].xyz))) : 0.0;
	// The shadow pass takes no dither: near the camera one level casts whole, and the impostor
	// caster farther out; see vegetation_branched_casts.
	bool shadow_pass = vegetation_shadow_pass(CAMERA_POSITION_WORLD, MAIN_CAM_INV_VIEW_MATRIX[3].xyz);
	float reduced = vegetation_reduced_share(MODEL_MATRIX[3].xyz, MAIN_CAM_INV_VIEW_MATRIX[3].xyz,
		hands_over > 0.5);
	dither = shadow_pass
		? (hands_over < 0.5
			|| vegetation_branched_casts(MODEL_MATRIX[3].xyz, MAIN_CAM_INV_VIEW_MATRIX[3].xyz,
				hands_over > 1.5 ? 1.0 : reduced)
			? vec2(0.0, 2.0) : vec2(1.0, 1.0))
		: vegetation_level_keeps(crossfade, reduced);
	if (!shadow_pass && hands_over > 0.5) {
		// The highest thresholds stay: the impostor drops the same pixels from its lower share.
		dither.x = max(dither.x, 1.0 - terrain_brush_tree_keep(MODEL_MATRIX[3].xz));
	}
	// A tree this level keeps no pixel of collapses to a point and is never rasterised, and so
	// does a floor plant past the floor's ring.
	if (dither.x >= min(dither.y, 1.0) || !floor_fade_keeps(MODEL_MATRIX[3].xyz, MAIN_CAM_INV_VIEW_MATRIX[3].xyz)) {
		VERTEX = MODEL_MATRIX[3].xyz;
	} else if (shadow_pass && hands_over > 0.5) {
		VERTEX = vegetation_caster_setback(VERTEX, MODEL_MATRIX[3].xyz, length(MODEL_MATRIX[1].xyz),
			INV_VIEW_MATRIX[2].xyz);
	}
	if (hands_over < 0.5) {
		VERTEX = driven_pressed(VERTEX, MODEL_MATRIX[3].y);
	}
	// A held terrain stroke's live change at the plant's foot: it stands on the live ground.
	VERTEX.y += terrain_stroke_change_since(MODEL_MATRIX[3].xz, floor_strokes);
}

void fragment() {
	// Godot flips normals on back faces of a two-sided material. These normals describe
	// the foliage volume, not the card plane: both sides must keep the authored direction.
	NORMAL = FRONT_FACING ? NORMAL : -NORMAL;
	// A coarse mip of the mask measures how deep a texel sits inside its cluster: the leaves
	// at the ragged rim catch light, and the packed middle is shaded by the leaves around it.
	// leaf_depth_mean is the mean depth over the opaque texels, so the term averages one.
	// The level of a 32-texel atlas: mip 4 of the 512-texel atlases the means were measured on,
	// the same texels in a smaller pack's atlas (VEG-54).
	float depth = textureLod(foliage_mask, UV, log2(float(textureSize(foliage_mask, 0).x)) - 5.0).a;
	vec4 leaf = texture(foliage_mask, UV);
	// Dividing the atlas colour by its mean varies the colour inside a cluster without moving it.
	vec3 leaf_colour = COLOR.rgb * leaf_albedo_scale;
	ALBEDO = foliage_colour_kept(leaf_colour * canopy_light * (1.0 + 0.55 * (leaf_depth_mean - depth)) * leaf.rgb
		/ leaf_mean, leaf_chroma);
	ROUGHNESS = 1.0;
	SPECULAR = leaf_specular;
	BACKLIGHT = vegetation_backlight(leaf_colour) * canopy_light;
	float threshold = vegetation_dither_threshold(
		vegetation_dither_pixel(FRAGCOORD.xy, PROJECTION_MATRIX, VIEWPORT_SIZE));
	ALPHA = threshold >= dither.x && threshold < dither.y ? leaf.a : 0.0;
	ALPHA_SCISSOR_THRESHOLD = 0.4;
	if (terrain_brush_enabled && hands_over < 0.5) {
		apply_terrain_brush((INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz, ALBEDO, EMISSION);
	}
}

void light() {
	float shadow = vegetation_shadow(ATTENUATION, LIGHT_IS_DIRECTIONAL, shadow_keep);
	if (LIGHT_IS_DIRECTIONAL) {
		shadow = min(shadow, vegetation_stand_sun(crown_height, stand_closure));
		shadow *= cloud_sun;
	}
	// No sun highlight. A card stands for a cluster of leaves under one normal, so the highlight
	// lit a whole cluster at once and turned crowns facing the sun white. In a real crown the
	// leaves around a leaf hide most of its grazing glint. The sky reflection stays.
	DIFFUSE_LIGHT += vegetation_diffuse_light(NORMAL, LIGHT, LIGHT_COLOR, shadow, BACKLIGHT, 0.0);
}
