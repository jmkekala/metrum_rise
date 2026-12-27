shader_type spatial;
render_mode cull_back;

// A person seen from near (walker_figure.gd): skinned, one surface, UV.x says which piece of clothing
// or skin a vertex is, UV.y how loose it hangs and COLOR shades it.
const int SLOTS = 12;
uniform vec4 colours[SLOTS] : source_color;
uniform float specular = 0.35;
// The wind from the front, m/s, and the pace at which clothes fly fully.
uniform float wind = 0.0;
const float FULL_WIND = 11.0;

varying flat vec3 paint;

// Godot's lighting with the cloud shadow on the sun; reads `specular`.
#include "res://scripts/shaders/standard_light.gdshaderinc"
#include "res://scripts/shaders/street_lamp_light.gdshaderinc"
#include "res://scripts/shaders/water_reflection.gdshaderinc"

void vertex() {
	if (wind > 0.0) {
		// Folds run down the cloth to the hem. It billows outwards, never into the body, and flies out behind.
		float flying = UV.y * min(wind / FULL_WIND, 1.0);
		float fold = VERTEX.y * 17.0 + VERTEX.x * 9.0 + TIME * 19.0;
		float wave = 0.65 * sin(fold) + 0.35 * sin(fold * 1.7 + VERTEX.x * 21.0 + TIME * 11.0);
		float behind = smoothstep(0.35, -0.55, NORMAL.z);
		VERTEX += NORMAL * flying * (0.016 + 0.014 * wave);
		VERTEX += vec3(0.0, 0.035, -0.11) * flying * behind * (1.0 + 0.45 * wave);
		NORMAL = normalize(NORMAL + vec3(0.0, 0.55, 0.0) * flying * cos(fold));
	}
	paint = colours[clamp(int(UV.x * 16.0), 0, SLOTS - 1)].rgb;
}

void fragment() {
	// In a lake's mirror nothing under the water is seen.
	if (water_reflection_clipped((INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz, CAMERA_VISIBLE_LAYERS)) {
		discard;
	}
	ALBEDO = paint * COLOR.rgb;
	ROUGHNESS = 0.85;
	METALLIC = 0.0;
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	EMISSION += ALBEDO * street_lamp_surface(VERTEX, NORMAL, TANGENT, BINORMAL, NORMAL_MAP,
		NORMAL_MAP_DEPTH, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
}
