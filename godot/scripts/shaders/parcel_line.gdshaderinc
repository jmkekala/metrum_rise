// SPDX-License-Identifier: GPL-3.0-or-later

// The parcel system's lines on the ground (`PARCEL-09` round V1, `docs/parcels.md` 20.19): the
// road tool's line quads (`road_tool_line.gdshaderinc`, which this extends under the parcel
// system's name, so the road tools' pixels stay as they are) with the parcel looks' palette and
// bands. Each corner carries its segment's other end in UV (x, y) and UV2.x, in UV2.y the side it
// moves to as the sign and its station along the strip in metres plus one as the magnitude, and
// in CUSTOM0.x its look, plus a half at the segment's far end (`paint_mask.rs`, `FAR_END`).
//
// A look is a line of `widths_px` pixels centred on its points, or, when `widths_m` is above
// zero, a band of that many metres on the ground on the left of its line (the land's side of a
// curb, the inside of a counter-clockwise parcel), never narrower on the screen than
// `widths_px`: so zoned frontage is painted on the ground near and stays a line far away.

const int LOOKS = 17;
uniform vec4 colors[LOOKS] : source_color;
// Line width in pixels; a band's least width on the screen.
uniform float widths_px[LOOKS];
// A band's width on the ground in metres (0: a line of `widths_px`).
uniform float widths_m[LOOKS];
// Dash and gap in pixels at the depth of `dash_focus` (0 dash: solid).
uniform float dashes_px[LOOKS];
uniform float gaps_px[LOOKS];
// The world point whose depth sets the dashes' scale (the cursor), so a dash keeps its length on
// screen at every zoom without its pattern sliding along the line.
uniform vec3 dash_focus = vec3(0.0);

varying float station_px;
varying float across;
varying vec4 color;
varying float width_px;
varying float dash_px;
varying float gap_px;

// A model point pulled towards the camera along its ray (the screen position stays) by 5 cm plus
// 0.2 % of the distance, as the footprint hue, so the ground it lies on does not cover it while a
// hill in front still does; then projected.
vec4 pulled(mat4 modelview, mat4 projection, vec3 point) {
	vec4 view = modelview * vec4(point, 1.0);
	float distance_m = length(view.xyz);
	view.xyz *= max(distance_m - 0.05 - 0.002 * distance_m, 0.0) / max(distance_m, 1e-4);
	return projection * view;
}

void vertex() {
	int look = clamp(int(floor(CUSTOM0.x + 0.01)), 0, LOOKS - 1);
	bool far_end = fract(CUSTOM0.x + 0.01) > 0.25;
	color = colors[look];
	width_px = widths_px[look];
	dash_px = dashes_px[look];
	gap_px = gaps_px[look];
	vec3 other = vec3(UV.x, UV.y, UV2.x);
	float side = sign(UV2.y);
	vec4 here = pulled(MODELVIEW_MATRIX, PROJECTION_MATRIX, VERTEX);
	vec4 there = pulled(MODELVIEW_MATRIX, PROJECTION_MATRIX, other);
	vec2 here_px = here.xy / max(here.w, 1e-4) * VIEWPORT_SIZE * 0.5;
	// Screen direction in pixels; a point behind the camera is held just in front of it.
	vec2 along = (there.xy / max(there.w, 1e-4)) * VIEWPORT_SIZE * 0.5 - here_px;
	vec2 dir = length(along) > 1e-4 ? normalize(along) : vec2(1.0, 0.0);
	vec2 offset_px = vec2(-dir.y, dir.x) * side * (width_px + 2.0) * 0.5;
	float half_px = (width_px + 2.0) * 0.5;
	if (widths_m[look] > 0.0) {
		// The band: the corner on the line's left (the start's `+1` side, the far end's `-1`,
		// as the line's own corners lie) goes `widths_m` metres to the left on the ground; the
		// other stays on the line. The left in world x and z of a segment running `d` is
		// `(-d.z, d.x)`: the land of a counter-clockwise outline in the kernel's x and z.
		vec2 d = normalize(other.xz - VERTEX.xz) * (far_end ? -1.0 : 1.0);
		bool left_corner = (side > 0.0) != far_end;
		vec3 inner = VERTEX + vec3(-d.y, 0.0, d.x) * widths_m[look];
		vec4 inner_clip = pulled(MODELVIEW_MATRIX, PROJECTION_MATRIX, inner);
		vec2 inner_px = inner_clip.xy / max(inner_clip.w, 1e-4) * VIEWPORT_SIZE * 0.5;
		vec2 band = inner_px - here_px;
		float band_px = length(band);
		vec2 out_dir = band_px > 1e-4 ? band / band_px : vec2(-dir.y, dir.x);
		// never thinner than `widths_px` on the screen: widened about its middle
		float shown_px = max(band_px, widths_px[look]);
		vec2 middle = here_px + band * 0.5;
		vec2 corner = middle + out_dir * (left_corner ? 1.0 : -1.0) * (shown_px * 0.5 + 1.0);
		width_px = shown_px;
		half_px = shown_px * 0.5 + 1.0;
		offset_px = corner - here_px;
		side = left_corner ? 1.0 : -1.0;
	}
	here.xy += offset_px / (VIEWPORT_SIZE * 0.5) * here.w;
	POSITION = here;
	float focus_depth = max(-(VIEW_MATRIX * vec4(dash_focus, 1.0)).z, 0.05);
	float px_per_m = PROJECTION_MATRIX[1][1] * VIEWPORT_SIZE.y * 0.5 / focus_depth;
	station_px = max(abs(UV2.y) - 1.0, 0.0) * px_per_m;
	if (widths_m[look] > 0.0) {
		across = side * half_px;
	} else {
		// The far end's corners see the segment reversed, so their side flips with it: `orient`
		// flips exactly then (the same two clip points, subtracted the other way), which makes
		// `across` the corner's geometric side for the antialiased edge.
		float orient = dot(dir, vec2(1.0, 0.000123)) >= 0.0 ? 1.0 : -1.0;
		across = side * orient * half_px;
	}
}

void fragment() {
	if (dash_px > 0.0 && mod(station_px, dash_px + gap_px) > dash_px) {
		discard;
	}
	ALBEDO = color.rgb;
	// A one-pixel soft edge.
	ALPHA = color.a * clamp(width_px * 0.5 + 0.5 - abs(across), 0.0, 1.0);
}
