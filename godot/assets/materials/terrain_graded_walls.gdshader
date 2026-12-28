shader_type spatial;
render_mode blend_mix, depth_draw_opaque, cull_disabled, diffuse_burley, specular_schlick_ggx, skip_vertex_transform;
// The graded terrain's wall faces (TERRAIN-07-D round 4): conflict walls, abutments, a tunnel's
// row and trough walls (rust/sim/src/simulation/terrain/graded/walls.rs, ROAD-61) and the walled pad
// sides (pad_walls.rs, TERRAIN-83), one MultiMesh instance of a unit quad per face, wound to face
// the normal below (front faces are clockwise; a back face's normal would be negated),
// placed here in world space. VERTEX.x is 0 at the face's end a and 1 at b, VERTEX.y 0 at the
// bottom and 1 at the top. The instance transform carries the face's eight values raw, so
// MODEL_MATRIX (the patch node's translation times the instance) holds them in its basis
// columns exactly: column 0 (a.x, bottom at a, a.z) and column 1 (b.x, bottom at b, b.z), both
// relative to the patch centre, column 2 (top at a, top at b, 0); column 3 is the patch centre.
// Lit through standard_light.gdshaderinc so the clouds dim the sun.
//
// The look (TERRAIN-83 round W2b): the cast concrete of the plinth kit `kivijalka_betoni` (the
// models repository's `props/plinth/kivijalka_betoni_wall_4`, its 4 m wall region of the kit's
// 512 px atlas at 64 texels a metre), mapped along the face: u the distance along the face's
// line, v the world height, both world-anchored, so the faces of one wall line up and the pour
// lines run level. The flat colour of the exact cut's retaining walls (terrain.gd
// RETAINING_WALL_COLOR) is the fallback where the textures are not bound (`textured` false).

uniform vec3 albedo : source_color = vec3(0.54, 0.54, 0.50);
uniform float roughness = 0.88;
uniform float specular = 0.5;
uniform bool textured = false;
uniform sampler2D wall_albedo : source_color, filter_linear_mipmap_anisotropic, repeat_disable;
uniform sampler2D wall_orm : hint_default_white, filter_linear_mipmap_anisotropic, repeat_disable;
uniform sampler2D wall_normal : hint_normal, filter_linear_mipmap_anisotropic, repeat_disable;

#define STANDARD_LIGHT_DIFFUSE_BURLEY
#include "res://scripts/shaders/standard_light.gdshaderinc"
#include "res://scripts/shaders/street_lamp_light.gdshaderinc"

// The kit's wall region in its atlas (plinth_kit.py REGIONS["wall"]: x 4, y 4 from the bottom
// ("V up"), 4.0 x 3.0 m at 64 texels a metre), image pixels from the top. u wraps with the
// region's 4 m width, which the kit paints to tile; v wraps with WALL_V_PERIOD_M of its 3 m
// storey from the region's foot, leaving out the top 0.1 m: the sheet flashing and its shadow
// line, a floor line between two stacked plinth bands that would draw a dark line across every
// wall at one world height in three metres.
const float WALL_ATLAS_PX = 512.0;
const vec2 WALL_REGION_FOOT_PX = vec2(4.0, 508.0);
const float WALL_PX_PER_M = 64.0;
const float WALL_U_PERIOD_M = 4.0;
const float WALL_V_PERIOD_M = 2.9;
// The finest mip whose texels stay inside the region's 4 px gutter of its own continuation; past
// it the reads would take the neighbouring regions' paint, so the texture holds this level and
// fades, by WALL_FAR_LOD, to the region's mean (the linear mean of its albedo, its ORM).
const float WALL_MAX_LOD = 2.0;
const float WALL_FAR_LOD = 4.0;
const vec3 WALL_MEAN_ALBEDO = vec3(0.189, 0.184, 0.169);
const vec2 WALL_MEAN_AO_ROUGHNESS = vec2(0.971, 0.947);

// The face's world-anchored (u, v), metres, and its tangent along u, view space.
varying vec2 var_wall_uv_m;
varying vec3 var_wall_tangent;

void vertex() {
	vec3 a = MODEL_MATRIX[0].xyz;
	vec3 b = MODEL_MATRIX[1].xyz;
	vec2 top = MODEL_MATRIX[2].xy;
	vec3 centre = MODEL_MATRIX[3].xyz;
	bool at_b = VERTEX.x > 0.5;
	vec3 end = at_b ? b : a;
	float y = VERTEX.y > 0.5 ? (at_b ? top.y : top.x) : end.y;
	vec3 world = vec3(centre.x + end.x, centre.y + y, centre.z + end.z);
	// The lower side lies on the left of a -> b (walls.rs WallFace): the face looks that way.
	vec2 along = b.xz - a.xz;
	float len = length(along);
	vec2 dir = len > 0.0 ? along / len : vec2(1.0, 0.0);
	vec3 normal = vec3(-dir.y, 0.0, dir.x);
	// u: the world position's distance along the line, the patch centre's share reduced by the
	// period first so the f32 sum stays small; faces of one line in two patches differ by whole
	// periods. Seen from the front (the normal), u runs to the right: (dir, up, normal) is
	// right-handed.
	float u = mod(dot(centre.xz, dir), WALL_U_PERIOD_M) + dot(end.xz, dir);
	var_wall_uv_m = vec2(u, world.y);
	VERTEX = (VIEW_MATRIX * vec4(world, 1.0)).xyz;
	NORMAL = normalize((VIEW_MATRIX * vec4(normal, 0.0)).xyz);
	var_wall_tangent = normalize((VIEW_MATRIX * vec4(dir.x, 0.0, dir.y, 0.0)).xyz);
}

void fragment() {
	ALBEDO = albedo;
	ROUGHNESS = roughness;
	METALLIC = 0.0;
	SPECULAR = specular;
	vec3 normal = NORMAL;
	// The atlas pixel of the continuous (u, v) and its screen derivatives, taken before the
	// branch (every lane of a quad runs them); the wrap is applied after, so a quad across a
	// wrap reads its true footprint, not the whole region.
	vec2 px = vec2(var_wall_uv_m.x, -var_wall_uv_m.y) * WALL_PX_PER_M;
	vec2 px_dx = dFdx(px);
	vec2 px_dy = dFdy(px);
	if (textured) {
		vec2 wrapped = vec2(mod(var_wall_uv_m.x, WALL_U_PERIOD_M), mod(var_wall_uv_m.y, WALL_V_PERIOD_M));
		vec2 uv = (WALL_REGION_FOOT_PX + vec2(wrapped.x, -wrapped.y) * WALL_PX_PER_M) / WALL_ATLAS_PX;
		float lod = log2(max(max(length(px_dx), length(px_dy)), 1e-6));
		// Held at WALL_MAX_LOD: the gradients shrink so the sampler picks no coarser mip.
		float hold = exp2(min(WALL_MAX_LOD - lod, 0.0)) / WALL_ATLAS_PX;
		vec2 gx = px_dx * hold;
		vec2 gy = px_dy * hold;
		float far = smoothstep(WALL_MAX_LOD, WALL_FAR_LOD, lod);
		vec3 orm = textureGrad(wall_orm, uv, gx, gy).rgb;
		ALBEDO = mix(textureGrad(wall_albedo, uv, gx, gy).rgb, WALL_MEAN_ALBEDO, far);
		AO = mix(orm.r, WALL_MEAN_AO_ROUGHNESS.x, far);
		ROUGHNESS = mix(orm.g, WALL_MEAN_AO_ROUGHNESS.y, far);
		// The kit's tangent-space normal map (OpenGL, green up), on the face's frame: tangent
		// along u, binormal up. NORMAL is already the lit side's (cull_disabled negates a back
		// face's); the map's z is rebuilt from its xy as Godot does.
		vec2 xy = (textureGrad(wall_normal, uv, gx, gy).rg * 2.0 - 1.0) * (1.0 - far);
		vec3 up = (VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz;
		normal = normalize(var_wall_tangent * xy.x + up * xy.y
			+ NORMAL * sqrt(max(0.0, 1.0 - dot(xy, xy))));
		NORMAL = normal;
	}
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	// The lamp light reads the shaded normal itself (no TANGENT: a shader reading it warns on
	// every mesh without tangents, and the quad has none).
	EMISSION += ALBEDO * street_lamp_surface(VERTEX, normal, vec3(0.0), vec3(0.0),
		vec3(0.5, 0.5, 1.0), 1.0, INV_VIEW_MATRIX, CAMERA_POSITION_WORLD);
}
