// SPDX-License-Identifier: GPL-3.0-or-later

shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, shadows_disabled, fog_disabled;

// The parcel system's lines and bands with the normal depth test (`parcel_line.gdshaderinc`):
// hills, trees and buildings in front hide them.
#include "res://scripts/shaders/parcel_line.gdshaderinc"
