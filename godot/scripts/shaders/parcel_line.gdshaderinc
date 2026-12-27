// SPDX-License-Identifier: GPL-3.0-or-later

// The parcel system's lines on the ground (`PARCEL-09` rounds V1 and V2, `docs/parcels.md` 20.19
// and 20.21): the road tool's line quads (`road_tool_line.gdshaderinc`, which this extends under
// the parcel system's name, so the road tools' pixels stay as they are) with the parcel looks'
// palette, bands, feathered edges and halos. Each corner carries its segment's other end in UV
// (x, y) and UV2.x, in UV2.y the side it moves to as the sign and its station along the strip in
// metres plus one as the magnitude, and in CUSTOM0.x its look, plus a half at the segment's far
// end (`paint_mask.rs`, `FAR_END`).
//
// A look is a line of `widths_px` pixels centred on its points, or, when `widths_m` is above
// zero, a band of that many metres on the ground on the left of its line (the land's side of a
// curb, the inside of a counter-clockwise parcel), never narrower on the screen than
// `widths_px`: so zoned frontage is painted on the ground near and stays a line far away.
//
// Round V2: every mark is soft. A line or band fades to nothing at both edges over `feathers` of
// its half width (at least a pixel); a dash fades in and out along the line the same way. A band
// whose `glows` is above zero is a halo in the road selection ribbon's language
// (`road_highlight.gdshaderinc`, its edge, glow and fill): a thin bright core along its line,
// whitened, and a glow falling off into the land (and `halo_street_m` onto the street side), over
// a faint fill. Marks are unlit, so at night their opacity is `night_dim` of the day's, following
// the sun as the parcels' fills do (`parcel_fill.gdshader`).

#include "res://scripts/shaders/ground_overlay_pull.gdshaderinc"

const int LOOKS = 18;
uniform vec4 colors[LOOKS] : source_color;
// Line width in pixels; a band's least width on the screen.
uniform float widths_px[LOOKS];
// A band's width on the ground in metres (0: a line of `widths_px`).
uniform float widths_m[LOOKS];
// A band's dash and gap along its line, in its widths on the ground (0 dash: solid). Where a dash
// is shorter on the screen than `DASH_LEAST` band widths (far away, or a line running away from
// the camera) the dashes merge into an even band of their mean cover, so a dash never reads as a
// square.
uniform float dashes[LOOKS];
uniform float gaps[LOOKS];
// The share of each half of a line or band over which it fades to its edge (0: one pixel).
uniform float feathers[LOOKS];
// A halo's glow at its core (0: the band is no halo).
uniform float glows[LOOKS];
// The halo's shape, the ribbon's: the core's width in metres and least pixels, the glow's falloff
// per metre, the fill under it, how far the core is mixed towards white, and how far past its
// line the glow reaches onto the street side.
uniform float halo_core_m = 0.35;
uniform float halo_core_px = 1.5;
uniform float halo_falloff = 1.1;
uniform float halo_fill = 0.1;
uniform float halo_core_white = 0.35;
uniform float halo_street_m = 0.5;
// The marks' opacity at night as a share of the day's.
uniform float night_dim = 0.5;
// The hour and the sun's elevation in degrees (`scene_lighting.gd`).
global uniform vec2 scene_window_clock;

const float DASH_LEAST = 2.5;

varying float station_m;
// Screen pixels from the line's side of the mark (the band's line, or a line's first edge),
// negative past it.
varying float from_line_px;
varying vec4 color;
varying float width_px;
varying float band_m;
varying float dash_m;
varying float gap_m;
varying float feather;
varying float glow;

// A model point pulled towards the camera along its ray (the screen position stays) by 5 cm plus
// 0.2 % of the distance and past the floor's plants (`ground_overlay_pull.gdshaderinc`), so the
// ground and the plants on it do not cover it while a hill in front still does; then projected.
vec4 pulled(mat4 modelview, mat4 inv_view, mat4 projection, vec3 point) {
	return ground_overlay_position((modelview * vec4(point, 1.0)).xyz, inv_view, projection, 0.05,
		0.002);
}

void vertex() {
	int look = clamp(int(floor(CUSTOM0.x + 0.01)), 0, LOOKS - 1);
	bool far_end = fract(CUSTOM0.x + 0.01) > 0.25;
	color = colors[look];
	// the sun from 3 degrees below the horizon to 15 degrees up: night to day
	color.a *= mix(night_dim, 1.0, smoothstep(-3.0, 15.0, scene_window_clock.y));
	width_px = widths_px[look];
	band_m = widths_m[look];
	dash_m = dashes[look] * band_m;
	gap_m = gaps[look] * band_m;
	feather = feathers[look];
	glow = band_m > 0.0 ? glows[look] : 0.0;
	vec3 other = vec3(UV.x, UV.y, UV2.x);
	float side = sign(UV2.y);
	vec4 here = pulled(MODELVIEW_MATRIX, INV_VIEW_MATRIX, PROJECTION_MATRIX, VERTEX);
	vec4 there = pulled(MODELVIEW_MATRIX, INV_VIEW_MATRIX, PROJECTION_MATRIX, other);
	vec2 here_px = here.xy / max(here.w, 1e-4) * VIEWPORT_SIZE * 0.5;
	// Screen direction in pixels; a point behind the camera is held just in front of it.
	vec2 along = (there.xy / max(there.w, 1e-4)) * VIEWPORT_SIZE * 0.5 - here_px;
	vec2 dir = length(along) > 1e-4 ? normalize(along) : vec2(1.0, 0.0);
	vec2 offset_px = vec2(-dir.y, dir.x) * side * (width_px + 2.0) * 0.5;
	if (band_m > 0.0) {
		// The band: the corner on the line's left (the start's `+1` side, the far end's `-1`,
		// as the line's own corners lie) goes `widths_m` metres to the left on the ground; the
		// other stays on the line. The left in world x and z of a segment running `d` is
		// `(-d.z, d.x)`: the land of a counter-clockwise outline in the kernel's x and z.
		vec2 d = normalize(other.xz - VERTEX.xz) * (far_end ? -1.0 : 1.0);
		bool left_corner = (side > 0.0) != far_end;
		vec3 inner = VERTEX + vec3(-d.y, 0.0, d.x) * band_m;
		vec4 inner_clip = pulled(MODELVIEW_MATRIX, INV_VIEW_MATRIX, PROJECTION_MATRIX, inner);
		vec2 inner_px = inner_clip.xy / max(inner_clip.w, 1e-4) * VIEWPORT_SIZE * 0.5;
		vec2 band = inner_px - here_px;
		float band_px = length(band);
		vec2 out_dir = band_px > 1e-4 ? band / band_px : vec2(-dir.y, dir.x);
		// never thinner than `widths_px` on the screen: widened about its middle
		float shown_px = max(band_px, widths_px[look]);
		// a halo's glow reaches past its line onto the street side, in the band's own scale
		float street_px = glow > 0.0 ? halo_street_m * shown_px / band_m : 0.0;
		vec2 middle = here_px + band * 0.5;
		float reach = left_corner ? shown_px * 0.5 + 1.0 : -(shown_px * 0.5 + 1.0 + street_px);
		offset_px = middle + out_dir * reach - here_px;
		width_px = shown_px;
		from_line_px = left_corner ? shown_px + 1.0 : -1.0 - street_px;
	} else {
		// The far end's corners see the segment reversed, so their side flips with it: `orient`
		// flips exactly then (the same two clip points, subtracted the other way), which makes
		// the corner's offset its geometric side for the feathered edge.
		float orient = dot(dir, vec2(1.0, 0.000123)) >= 0.0 ? 1.0 : -1.0;
		from_line_px = side * orient * (width_px + 2.0) * 0.5 + width_px * 0.5;
	}
	here.xy += offset_px / (VIEWPORT_SIZE * 0.5) * here.w;
	POSITION = here;
	station_m = max(abs(UV2.y) - 1.0, 0.0);
}

// The share of a dash drawn at `station_m`, `m_per_px` metres a pixel along the line: feathered
// ends, or the dashes' mean cover where a dash would be shorter on the screen than `DASH_LEAST`
// widths. Station is continuous along a strip, so the pattern does not slide.
float dash_cover(float m_per_px) {
	float period = dash_m + gap_m;
	float s = mod(station_m, period);
	float ends = min(max(0.5 * feather * band_m, 1.5 * m_per_px), 0.5 * dash_m);
	float dash = smoothstep(0.0, ends, s) * (1.0 - smoothstep(dash_m - ends, dash_m, s));
	float on_screen = dash_m / m_per_px / max(width_px, 1.0);
	return mix(dash_m / period, dash, smoothstep(DASH_LEAST, DASH_LEAST + 0.5, on_screen));
}

void fragment() {
	// Derivatives first, outside any branch: metres a pixel along the line, and the halo's
	// metres from its line (`u`, in the band's own scale when it is held at its least pixels).
	float m_per_px = max(length(vec2(dFdx(station_m), dFdy(station_m))), 1e-5);
	float u = from_line_px / max(width_px, 1e-3) * band_m;
	float aa = fwidth(u) * 1.2 + 0.001;
	float alpha;
	vec3 rgb = color.rgb;
	if (glow > 0.0) {
		float core_m = max(halo_core_m, halo_core_px * band_m / width_px);
		float core = smoothstep(-aa, aa, u) * (1.0 - smoothstep(core_m - aa, core_m + aa, u));
		float past = max(abs(u - core_m * 0.5) - core_m * 0.5, 0.0);
		// the glow and the fill fade out before the quad's two sides, so no edge shows
		float ends = smoothstep(-max(halo_street_m, aa), 0.0, u) * (1.0 - smoothstep(band_m * 0.6, band_m, u));
		float fill = halo_fill * smoothstep(-aa, aa, u) * (1.0 - smoothstep(band_m * 0.4, band_m, u));
		alpha = clamp(fill + exp(-past * halo_falloff) * glow * ends + core, 0.0, 1.0);
		rgb = mix(rgb, vec3(1.0), core * halo_core_white);
	} else {
		float edge_px = min(from_line_px, width_px - from_line_px);
		float ramp = max(feather * width_px * 0.5, 1.0);
		alpha = smoothstep(0.0, 1.0, clamp((edge_px + 0.5) / ramp, 0.0, 1.0));
	}
	if (dash_m > 0.0) {
		alpha *= dash_cover(m_per_px);
	}
	alpha *= color.a;
	if (alpha <= 0.002) {
		discard;
	}
	ALBEDO = rgb;
	ALPHA = alpha;
}
