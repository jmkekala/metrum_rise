// SPDX-License-Identifier: GPL-3.0-or-later

// Each quad is a short strip of the fan. Velocity and launch time travel with it.
shader_type spatial;
render_mode cull_disabled, depth_draw_never, blend_mix, world_vertex_coords;

uniform float specular = 0.4;
uniform float age_s;
#include "res://scripts/shaders/standard_light.gdshaderinc"

varying float opacity;

void vertex() {
	float t = max(0.0, age_s - INSTANCE_CUSTOM.w);
	vec3 velocity = INSTANCE_CUSTOM.xyz;
	float life = 0.204 * velocity.y;
	float phase = clamp(t / life, 0.0, 1.0);
	opacity = (1.0 - smoothstep(0.55, 1.0, phase)) * 0.52;
	// Unroll the strip along its flight, broad at the foot and thin at the crest.
	float flight = clamp(t + (0.5 - UV.y) * min(0.16, life * 0.42), 0.0, life);
	vec3 world = MODEL_MATRIX[3].xyz + MODEL_MATRIX[0].xyz * (UV.x - 0.5) * (1.0 + phase);
	world += velocity * flight;
	world.y -= 4.905 * flight * flight;
	VERTEX = world;
}

void fragment() {
	standard_light_cloud_sun = standard_light_cloud(VERTEX, INV_VIEW_MATRIX);
	vec2 edge = UV * 2.0 - 1.0;
	ALPHA = opacity * (1.0 - smoothstep(0.15, 1.0, dot(edge, edge)));
	ALBEDO = vec3(0.40, 0.51, 0.57);
	ROUGHNESS = 0.28;
	NORMAL = normalize((VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz + VIEW * 0.55);
}
