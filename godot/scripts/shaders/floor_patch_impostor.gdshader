shader_type spatial;
render_mode cull_disabled;

// The forest floor's patch level (VEG-43): past the patch switch a PATCH_M square of a tile's
// plants is one quad, baked by the vegetation repository's tools/bake_floor_impostors.py from the
// plants' reduced models, one array layer per patch (understory_floor.gd patch_layouts). Larger
// than one plant, so more texels a view.

#define IMPOSTOR_FRAME_PX 64.0
#define FLOOR_IMPOSTOR_FLAT
#include "res://scripts/shaders/floor_impostor.gdshaderinc"
