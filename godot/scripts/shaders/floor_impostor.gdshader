shader_type spatial;
render_mode cull_disabled;

// The forest floor's impostor level (VEG-43): each plant past its impostor switch is one quad,
// baked by the vegetation repository's tools/bake_floor_impostors.py from the reduced model it
// replaces, one array layer per floor model (understory_floor.gd impostor_models).

#define IMPOSTOR_FRAME_PX 32.0
#include "res://scripts/shaders/floor_impostor.gdshaderinc"
