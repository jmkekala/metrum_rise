// SPDX-License-Identifier: GPL-3.0-or-later

// Native sample centres, one shared field for all resident terrain LODs and grass.
// Linear filtering combines weights only. The class byte in A is for CPU probes.
uniform sampler2D biome_texture : hint_default_black, repeat_disable, filter_linear;
uniform vec4 biome_world_bounds = vec4(0.0);
// The class of a painted beach (`Biome::Beach`).
const int BEACH_CLASS = 14;
