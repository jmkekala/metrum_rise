shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled;

// A lamp of the helicopter (docs/vehicles.md "Flying"): one camera-facing quad, a small bright core
// in a soft halo. Far away it keeps `min_pixel_radius`, so a flying machine shows across the map.

uniform vec3 colour : source_color = vec3(1.0, 0.05, 0.02);
uniform float world_radius = 0.32;
uniform float min_pixel_radius = 2.4;
uniform float energy = 6.0;

void vertex() {
	vec3 center = (MODELVIEW_MATRIX * vec4(0.0, 0.0, 0.0, 1.0)).xyz;
	float distance_m = max(-center.z, 0.01);
	float pixel_m = distance_m * 2.0 / (PROJECTION_MATRIX[1][1] * VIEWPORT_SIZE.y);
	float radius = max(world_radius, min_pixel_radius * pixel_m);
	POSITION = PROJECTION_MATRIX * vec4(center + vec3(VERTEX.xy * radius, 0.0), 1.0);
}

void fragment() {
	vec2 q = UV * 2.0 - 1.0;
	float r = dot(q, q);
	float halo = exp(-r * 11.0) * 0.3 * smoothstep(1.0, 0.5, r);
	float core = smoothstep(0.05, 0.015, r);
	ALBEDO = (colour * halo + mix(colour, vec3(1.0), 0.35) * core) * energy;
}
