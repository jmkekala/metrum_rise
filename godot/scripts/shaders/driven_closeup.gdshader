shader_type spatial;
render_mode blend_mix, depth_draw_opaque, cull_back, diffuse_burley, specular_schlick_ggx, shadows_disabled;

// SPDX-License-Identifier: GPL-3.0-or-later
// The close-up of the vehicle the player drives: the shared body, with what each face is made of
// (docs/vehicles.md "Close-up of the driven vehicle") worked out at the pixel.

#define DRIVEN_CLOSEUP
#include "res://scripts/shaders/vehicle_body.gdshaderinc"
