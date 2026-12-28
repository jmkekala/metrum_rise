shader_type spatial;
render_mode world_vertex_coords;

#include "res://scripts/shaders/vegetation_wind.gdshaderinc"
#include "res://scripts/shaders/terrain_stroke_change.gdshaderinc"
#include "res://scripts/shaders/driven_press.gdshaderinc"
#include "res://scripts/shaders/floor_fade.gdshaderinc"

varying float canopy_light;
varying float shadow_keep;
varying float crown_height;
// Stand closure of a canopy tree, from its instance data; understory has none.
varying flat float stand_closure;
// One for canopy trees, which have impostors to hand over to. Understory shares these materials
// and keeps its own ranges, so it stays at zero. Set per instance by vegetation.gd.
instance uniform float hands_over = 0.0;
// A canopy tree's bark tile and its mean linear colour; see tools/prepare_tree_models.py. The
// division keeps vertex colour the mean albedo. Procedural wood has neither and samples white.
uniform sampler2D bark_albedo : source_color, hint_default_white, filter_linear_mipmap, repeat_enable;
uniform vec3 bark_mean = vec3(1.0);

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
		? (VERTEX.y - MODEL_MATRIX[3].y) / length(MODEL_MATRIX[1].xyz) : CANOPY_BASE_TOP_M);
	shadow_keep = vegetation_shadow_keep(view_distance_m);
	float crossfade = hands_over > 0.5
		? vegetation_crossfade(MODEL_MATRIX[3].xyz, MAIN_CAM_INV_VIEW_MATRIX[3].xyz,
			vegetation_small_tree_reach(length(MODEL_MATRIX[1].xyz))) : 0.0;
	// Wood takes no dither: a discard would move every trunk off the opaque fast path, and a
	// trunk in the handover is about two pixels wide. It leaves at the middle of its tree's
	// handover, when the impostor has drawn half the pixels and its own baked trunk. The same holds
	// between the full and the reduced level: both carry the trunk, and the fine branches of the
	// full level leave at the middle of the tree's own detail handover. The shadow pass keeps a
	// canopy tree only near the camera; see vegetation_branched_casts.
	float reduced = vegetation_reduced_share(MODEL_MATRIX[3].xyz, MAIN_CAM_INV_VIEW_MATRIX[3].xyz,
		hands_over > 0.5);
	bool shadow_pass = vegetation_shadow_pass(CAMERA_POSITION_WORLD, MAIN_CAM_INV_VIEW_MATRIX[3].xyz);
	bool keeps = shadow_pass
		? hands_over < 0.5
			|| vegetation_branched_casts(MODEL_MATRIX[3].xyz, MAIN_CAM_INV_VIEW_MATRIX[3].xyz,
				hands_over > 1.5 ? 1.0 : reduced)
		: crossfade < 0.5 && (reduced >= 0.5) == reduced_level;
	// A floor plant past the floor's ring is dropped as well.
	if (!keeps || !floor_fade_keeps(MODEL_MATRIX[3].xyz, MAIN_CAM_INV_VIEW_MATRIX[3].xyz)) {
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
	// Godot folds MultiMesh instance tint into COLOR before vertex(). Alpha is weight only.
	// The floor's moss, litter and stone and the boulders draw here beside the bark; they take the
	// leaf chroma like the floor's patches and its far colour, so the rings meet at one colour.
	ALBEDO = foliage_colour(COLOR.rgb * texture(bark_albedo, UV).rgb / bark_mean) * canopy_light;
	ROUGHNESS = 1.0;
	BACKLIGHT = vegetation_backlight(COLOR.rgb) * canopy_light;
}

void light() {
	float shadow = vegetation_shadow(ATTENUATION, LIGHT_IS_DIRECTIONAL, shadow_keep);
	if (LIGHT_IS_DIRECTIONAL) {
		shadow = min(shadow, vegetation_stand_sun(crown_height, stand_closure));
		shadow *= cloud_sun;
	}
	DIFFUSE_LIGHT += vegetation_diffuse_light(NORMAL, LIGHT, LIGHT_COLOR, shadow, BACKLIGHT, 0.0);
	SPECULAR_LIGHT += vegetation_specular_light(NORMAL, LIGHT, VIEW, LIGHT_COLOR, shadow,
		SPECULAR_AMOUNT);
}
