shader_type spatial;
render_mode blend_mix, depth_draw_opaque, cull_back, diffuse_burley, specular_schlick_ggx, shadows_disabled;

// Every car but the close-up of the one the player drives (driven_closeup.gdshader).

#include "res://scripts/shaders/vehicle_body.gdshaderinc"
