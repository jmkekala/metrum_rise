// SPDX-License-Identifier: GPL-3.0-or-later

#ifndef FOLIAGE_COLOUR_INCLUDED
#define FOLIAGE_COLOUR_INCLUDED

// The share of a leaf albedo's chroma the game keeps, around its own luminance. The authored
// palette drew crowns at displayed saturation 0.37-0.41 at noon where the Kuopio reference
// views show 0.30-0.32 (RENDER-87), and the rock floor's lichen and stone drew tan where they
// show warm grey. Every vegetation path takes the same scale (near cards, bark and the opaque
// floor models, tree impostors, the floor's patches and the ground past the floor's rings, and
// the hedges), so the levels still match where they hand over.
// Luminance is kept: the lighting calibration stays valid. Scaling chroma alone turned the crowns
// blue-green (hue 102-122 where the references show 80-90), so red is lifted a tenth and the
// result rescaled to its luminance: the crowns read olive, as the references' do.
const float FOLIAGE_CHROMA = 0.78;
const vec3 FOLIAGE_WARMTH = vec3(1.10, 1.0, 1.0) / 1.02126;

// Birch and aspen are a lively yellow-green in the references and keep their chroma: their
// leaves take a per-form share (tree_species.gd LEAF_CHROMA), the conifers and the floor this one.
vec3 foliage_colour_kept(vec3 leaf, float chroma) {
	float luminance = dot(leaf, vec3(0.2126, 0.7152, 0.0722));
	return (vec3(luminance) + (leaf - vec3(luminance)) * chroma) * FOLIAGE_WARMTH;
}

vec3 foliage_colour(vec3 leaf) {
	return foliage_colour_kept(leaf, FOLIAGE_CHROMA);
}

#endif
