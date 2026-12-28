// SPDX-License-Identifier: GPL-3.0-or-later

// Suppress the standing gantry while its moving parts are drawn.
shader_type spatial;

void vertex() { VERTEX = vec3(0.0); }
void fragment() { discard; }
