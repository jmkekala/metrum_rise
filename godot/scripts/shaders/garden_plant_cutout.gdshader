shader_type spatial;
render_mode world_vertex_coords;

// Garden and yard plants: the leaf cards, fruit cells and the far-view cell, cut at the file's
// alphaCutoff, back faces culled (cards are back-to-back pairs); see the include.

#define GARDEN_CUTOUT
#include "res://scripts/shaders/garden_plant.gdshaderinc"
