// SPDX-License-Identifier: GPL-3.0-or-later

//! `plan`: a top-down image of one asset (`TOOLS-52`), asset axes with +X to the right and +Z
//! down: the assumed street, the lot and its 10 m cells, the pad, the surfaces by material
//! (setback ones hatched), each setback ramp's extent, the parts' footprints and passages, the
//! access points with labels, the accepted spots' and docks' routes with their corridors' turn
//! squares, the foot ways (`PARK-40`), and every failure in red with its index. Everything drawn comes from the same lot
//! check and pad as `check`. With `solids`, each footprinted part's ground solids outside its
//! outer ring (the `footprint` note's slice of the model, `BUILD-06`) are drawn too, dashed.
//! O(pixels + drawn shapes), plus the models' triangles with `solids`.

use super::check::{bounded_part, setback_layouts};
use super::document::Asset;
use super::raster::{Canvas, Rgb};
use serde_json::Value;

const STREET_DEPTH_M: f64 = 8.0;
const MARGIN_M: f64 = 2.0;
const TITLE_PX: f64 = 40.0;

const LAWN: Rgb = [196, 222, 170];
const STREET: Rgb = [150, 150, 150];
const ASPHALT: Rgb = [92, 92, 98];
const CONCRETE: Rgb = [200, 198, 190];
const PLANTING: Rgb = [90, 160, 80];
const LOT: Rgb = [30, 30, 30];
const PAD: Rgb = [40, 90, 220];
const SETBACK: Rgb = [235, 140, 20];
const WALL: Rgb = [150, 100, 60];
// A part's footprint outline (`BUILD-06`): its walls as the model states them.
const FOOTPRINT: Rgb = [110, 40, 10];
const SPOT: Rgb = [255, 255, 255];
const BAY: Rgb = [250, 210, 40];
const ROUTE: Rgb = [30, 110, 255];
const DOCK_ROUTE: Rgb = [160, 50, 200];
const FAIL: Rgb = [230, 20, 20];
// A ground solid the model has outside its footprint's outer ring.
const SOLID: Rgb = [200, 30, 160];
const TEXT: Rgb = [10, 10, 10];

/// Draws the plan of `asset` with `scale` pixels per metre, given `check`'s report; with
/// `solids`, each footprinted part's ground solids too. A model whose slice cannot be read is
/// named in the returned notes.
pub(super) fn draw(asset: &Asset, report: &Value, scale: f64, solids: bool) -> (Canvas, Vec<String>) {
    let mut notes = Vec::new();
    let [hx, hz] = asset.lot_half();
    let reach = STREET_DEPTH_M + MARGIN_M;
    let (x0, z0) = (-hx - reach, -hz - reach);
    let width = ((2.0 * (hx + reach)) * scale).ceil().max(640.0) as usize;
    // Under the drawing, one line per failure and per line of its explanation.
    let footer: Vec<(String, Rgb)> = footer_lines(report, width);
    let height = ((2.0 * (hz + reach)) * scale + TITLE_PX).ceil() as usize + 12 * footer.len() + 8;
    let mut c = Canvas::new(width, height, LAWN);
    let px = |p: [f64; 2]| [(p[0] - x0) * scale, (p[1] - z0) * scale + TITLE_PX];
    let poly = |points: &[[f64; 2]]| points.iter().map(|&p| px(p)).collect::<Vec<_>>();
    let points = |value: &Value| -> Vec<[f64; 2]> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| [p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0)])
            .collect()
    };
    let params = asset.params();
    let lot_check = asset.lot_params();
    let payload = crate::simulation::parking::validation::editor_lot_payload(&lot_check, &asset.part_bounds);

    // The assumed streets: beyond the frontage edge, and a corner asset's side edge.
    let f = &params["frontage_forward"];
    let outward = [f[0].as_f64().unwrap_or(0.0), f[2].as_f64().unwrap_or(1.0)];
    let mut streets = vec![outward];
    match params["corner_side"].as_str() {
        Some("right") => streets.push([outward[1], -outward[0]]),
        Some("left") => streets.push([-outward[1], outward[0]]),
        _ => {}
    }
    for axis in streets {
        let edge = axis[0].abs() * hx + axis[1].abs() * hz;
        let along = [-axis[1], axis[0]];
        let half = along[0].abs() * (hx + reach) + along[1].abs() * (hz + reach);
        let corner = |a: f64, d: f64| [axis[0] * d + along[0] * a, axis[1] * d + along[1] * a];
        let rect = [corner(-half, edge), corner(half, edge), corner(half, edge + STREET_DEPTH_M), corner(-half, edge + STREET_DEPTH_M)];
        c.fill(&poly(&rect), STREET, 1.0);
        // Labelled at its end nearer the image's top left.
        let ends = [corner(-half + 2.0, edge + STREET_DEPTH_M * 0.5), corner(half - 2.0, edge + STREET_DEPTH_M * 0.5)];
        let label = if ends[0][0] + ends[0][1] <= ends[1][0] + ends[1][1] { ends[0] } else { ends[1] };
        c.text(px(label), "street", TEXT, 2);
    }

    // Surfaces, setback ones hatched.
    for surface in params["site_surfaces"].as_array().into_iter().flatten() {
        let outline = poly(&points(&surface["vertices"]));
        let colour = match surface["material"].as_str() {
            Some("asphalt") => ASPHALT,
            Some("concrete") => CONCRETE,
            _ => PLANTING,
        };
        c.fill(&outline, colour, 0.9);
        if surface["setback"] == true {
            hatch(&mut c, &outline, SETBACK);
        }
        c.outline(&outline, [60, 60, 60], 1.0, 0.0);
    }

    // The lot, its cells and the pad.
    let lot = [[-hx, -hz], [hx, -hz], [hx, hz], [-hx, hz]];
    let mut x = -hx + 10.0;
    while x < hx - 1e-6 {
        c.line(px([x, -hz]), px([x, hz]), [120, 140, 110], 1.0, 4.0);
        x += 10.0;
    }
    let mut z = -hz + 10.0;
    while z < hz - 1e-6 {
        c.line(px([-hx, z]), px([hx, z]), [120, 140, 110], 1.0, 4.0);
        z += 10.0;
    }
    c.outline(&poly(&lot), LOT, 3.0, 0.0);
    if let Some(manifest) = super::check::bounded_manifest(asset) {
        let pad: Vec<[f64; 2]> = super::check::pad(&manifest)
            .iter()
            .map(|v| [f64::from(v.x), f64::from(v.y)])
            .collect();
        c.outline(&poly(&pad), PAD, 2.0, 8.0);
    }

    // Each setback ramp's extent: across its paving and shoulders, from the pad's front edge to
    // the front line, in the setback frame (`s` = (-f.z, f.x), `t` towards the street).
    let norm = (outward[0] * outward[0] + outward[1] * outward[1]).sqrt().max(1e-9);
    let (fx, fz) = (outward[0] / norm, outward[1] / norm);
    let world = |s: f64, t: f64| [-s * fz + t * fx, s * fx + t * fz];
    for (_, name, layout) in setback_layouts(asset) {
        let Some(layout) = layout else { continue };
        let [s0, s1] = layout.ramp;
        let rect = [world(s0, layout.pad_edge[0]), world(s1, layout.pad_edge[0]), world(s1, layout.front), world(s0, layout.front)];
        c.outline(&poly(&rect), SETBACK, 2.0, 6.0);
        let colour = if layout.strip { FAIL } else { SETBACK };
        c.text(px(world((s0 + s1) * 0.5, (layout.pad_edge[0] + layout.front) * 0.5)), &format!("ramp {name}"), colour, 1);
    }

    // The parts' walls (cars' walls: a footprint or the box, less the passages, `BUILD-06`),
    // each footprint's own outline over them, the box dashed around a part that has one, and
    // the passages.
    for (index, part) in params["mesh_parts"].as_array().into_iter().flatten().enumerate() {
        let bounds = asset.part_bounds.get(index * 6..index * 6 + 6).unwrap_or_default();
        let placed = bounded_part(part, bounds);
        let mut walls = crate::assets::asset::walls::WallPool::default();
        crate::assets::asset::walls::part_walls(&placed, 2.0, &mut walls);
        for wall in walls.polygons(0..walls.len()) {
            let wall: Vec<[f64; 2]> = wall.iter().map(|p| px(p.map(f64::from))).collect();
            c.fill(&wall, WALL, 0.75);
            c.outline(&wall, [90, 60, 30], 1.0, 0.0);
        }
        if walls.len() > 0 && !placed.footprint.is_empty() {
            for ring in crate::assets::asset::walls::footprint_rings(&placed) {
                let ring: Vec<[f64; 2]> = ring.into_iter().map(px).collect();
                c.outline(&ring, FOOTPRINT, 2.0, 0.0);
            }
            if let Some([a, b]) = crate::assets::asset::structure_footprint(&placed) {
                let rect = [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]].map(|p| px(p.map(f64::from)));
                c.outline(&rect, [90, 60, 30], 1.0, 5.0);
            }
        }
        if solids && bounds.len() == 6 && let Some(ring) = placed.footprint.first() {
            let file = part["lods"][0]["file"].as_str().unwrap_or_default();
            match super::footprint::ground_solids(&asset.dir.join(file), ring, bounds) {
                Ok(boxes) => {
                    let transform = placed.local_transform();
                    for [a, b] in boxes {
                        let corners = [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]].map(|[x, z]| {
                            let p = transform.transform_point3(glam::Vec3::new(x, 0.0, z));
                            px([f64::from(p.x), f64::from(p.z)])
                        });
                        c.outline(&corners, SOLID, 2.0, 3.0);
                    }
                }
                Err(error) => notes.push(format!("{file}: the ground slice was not read: {error}")),
            }
        }
        if let Some(Some(plan)) = placed.imported_bounds.map(|b| Some(placed.plan_bounds(b))) {
            let label = [f64::from(plan[0][0]) + 0.5, f64::from(plan[0][1]) + 0.5];
            c.text(px(label), part["name"].as_str().unwrap_or_default(), TEXT, 1);
        }
    }
    for passage in payload["passages"].as_array().into_iter().flatten() {
        c.outline(&poly(&points(&passage["corners"])), [255, 255, 255], 1.0, 4.0);
    }

    // Routes and their turn squares.
    for spot in payload["spots"].as_array().into_iter().flatten() {
        let dash = if spot["kind"] == "auto" { 6.0 } else { 0.0 };
        c.polyline(&poly(&points(&spot["route"])), ROUTE, 2.0, dash);
        for square in spot["envelopes"].as_array().into_iter().flatten() {
            c.outline(&poly(&points(square)), ROUTE, 1.0, 3.0);
        }
    }
    for dock in payload["docks"].as_array().into_iter().flatten() {
        // The whole proven way in where the payload has it; `route` is a four-point summary.
        let way_in = dock.get("route_in").filter(|way| way.is_array()).unwrap_or(&dock["route"]);
        c.polyline(&poly(&points(way_in)), DOCK_ROUTE, 2.5, 0.0);
        c.polyline(&poly(&points(&dock["route_out"])), [20, 160, 60], 2.0, 6.0);
        for square in dock["envelopes"].as_array().into_iter().flatten() {
            c.outline(&poly(&points(square)), DOCK_ROUTE, 1.0, 3.0);
        }
    }

    super::foot_ways::draw(&mut c, report, &px);

    // Access points: bays as their painted rectangles, Driveways and the entrance as markers.
    let rejected: Vec<&Value> = ["rejected", "dock_rejected"]
        .iter()
        .flat_map(|key| payload[*key].as_array().into_iter().flatten())
        .filter(|r| r["blocks"] != false)
        .collect();
    let failed = |index: usize| rejected.iter().any(|r| r["anchor"].as_u64() == Some(index as u64));
    let anchors = lot_check["anchors"].as_array().cloned().unwrap_or_default();
    let labels = crate::assets::authoring::export_issues::access_point_labels(&anchors);
    for (index, anchor) in anchors.iter().enumerate() {
        let p = [anchor["position"][0].as_f64().unwrap_or(0.0), anchor["position"][2].as_f64().unwrap_or(0.0)];
        let mut fw = [anchor["forward"][0].as_f64().unwrap_or(0.0), anchor["forward"][2].as_f64().unwrap_or(1.0)];
        let n = (fw[0] * fw[0] + fw[1] * fw[1]).sqrt().max(1e-9);
        fw = [fw[0] / n, fw[1] / n];
        let across = [-fw[1], fw[0]];
        let kind = anchor["anchor_type"].as_str().unwrap_or_default();
        let w = anchor["width_m"].as_f64().unwrap_or(3.0) * 0.5;
        let colour = if failed(index) { FAIL } else { match kind {
            "parking" => SPOT,
            "loading_bay" => BAY,
            "driveway" => [255, 120, 0],
            _ => [200, 0, 160],
        } };
        let at = |a: f64, d: f64| [p[0] + across[0] * a + fw[0] * d, p[1] + across[1] * a + fw[1] * d];
        match kind {
            "parking" | "loading_bay" => {
                let l = anchor["length_m"].as_f64().unwrap_or(5.0);
                c.outline(&poly(&[at(-w, 0.0), at(w, 0.0), at(w, l), at(-w, l)]), colour, 2.0, 0.0);
            }
            "driveway" => {
                c.outline(&poly(&[at(-w, 0.0), at(w, 0.0), at(w, 1.0), at(-w, 1.0)]), colour, 3.0, 0.0);
                c.line(px(at(0.0, 0.0)), px(at(0.0, 2.5)), colour, 2.0, 0.0);
            }
            _ => {
                c.fill(&poly(&[at(-0.6, -0.6), at(0.6, -0.6), at(0.6, 0.6), at(-0.6, 0.6)]), colour, 1.0);
                c.line(px(p), px(at(0.0, 1.5)), colour, 2.0, 0.0);
            }
        }
        for (k, waypoint) in points(&anchor["route_in"]).into_iter().chain(points(&anchor["route_out"])).enumerate() {
            let q = px(waypoint);
            c.outline(&[[q[0] - 3.0, q[1] - 3.0], [q[0] + 3.0, q[1] - 3.0], [q[0] + 3.0, q[1] + 3.0], [q[0] - 3.0, q[1] + 3.0]], [0, 0, 0], 1.0, 0.0);
            if k == 0 {
                c.text([q[0] + 4.0, q[1] - 10.0], &format!("#{index} w1"), TEXT, 1);
            }
        }
        // A spot is labelled by its index only (rows of spots crowd); `check` lists the names.
        let label = if kind == "parking" {
            format!("#{index}")
        } else {
            format!("#{index} {}", labels[index].replace("Loading Bay", "Bay").replace("Driveway", "Drive"))
        };
        c.text([px(p)[0] + 4.0, px(p)[1] + 4.0], &label, if failed(index) { FAIL } else { TEXT }, 1);
    }

    // Failures: the shape or leg each rejection names, in red.
    for rejection in &rejected {
        let shape = points(&rejection["shape"]);
        if shape.len() >= 3 {
            let outline = poly(&shape);
            c.fill(&outline, FAIL, 0.3);
            c.outline(&outline, FAIL, 2.0, 0.0);
        }
        let leg = points(&rejection["leg"]);
        if leg.len() == 2 {
            c.line(px(leg[0]), px(leg[1]), FAIL, 3.0, 0.0);
        }
        c.polyline(&poly(&points(&rejection["route"])), FAIL, 1.5, 5.0);
        let at = shape.first().or(leg.first()).copied().unwrap_or_else(|| {
            let a = &anchors[rejection["anchor"].as_u64().unwrap_or(0) as usize]["position"];
            [a[0].as_f64().unwrap_or(0.0), a[2].as_f64().unwrap_or(0.0)]
        });
        c.text(px(at), &format!("X #{}", rejection["anchor"]), FAIL, 1);
    }
    let top = height - 12 * footer.len() - 4;
    for (line, (text, colour)) in footer.iter().enumerate() {
        c.text([6.0, (top + 12 * line) as f64], text, *colour, 1);
    }

    // Title and legend.
    let verdict = report["verdict"].as_str().unwrap_or_default();
    let title = format!(
        "{} - {} x {} cells - {} - issues {} warnings {}",
        report["asset"].as_str().unwrap_or_default(),
        params["lot_width_cells"],
        params["lot_depth_cells"],
        verdict,
        report["issues"].as_array().map_or(0, Vec::len),
        report["warnings"].as_array().map_or(0, Vec::len)
    );
    let size = if title.chars().count() * 12 + 12 <= width { 2 } else { 1 };
    c.text([6.0, 6.0], &title, if verdict == "ready" { TEXT } else { FAIL }, size);
    let legend = "pad blue dashed - setback ramp orange - car route blue (dashed auto) - dock purple - foot way green (none: red) - failure red - +x right +z down";
    c.text(
        [6.0, 24.0],
        &if solids { format!("{legend} - ground solid magenta dashed") } else { legend.to_owned() },
        TEXT,
        1,
    );
    (c, notes)
}

// The footer: each blocking issue (`X<n>` in the drawing, in the lot check's order), the
// tool's reading of its shape, the warnings and the setback warnings, wrapped to the image.
fn footer_lines(report: &Value, width: usize) -> Vec<(String, Rgb)> {
    let columns = (width.saturating_sub(12) / 6).max(40);
    let mut lines = Vec::new();
    let mut push = |text: String, colour: Rgb| {
        let mut line = String::new();
        for word in text.split(' ') {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > columns {
                lines.push((std::mem::take(&mut line), colour));
                line.push_str("    ");
            }
            if !line.is_empty() && !line.ends_with("    ") {
                line.push(' ');
            }
            line.push_str(word);
        }
        lines.push((line, colour));
    };
    for issue in report["issues"].as_array().into_iter().flatten() {
        push(format!("issue: {}", issue["message"].as_str().unwrap_or_default()), FAIL);
    }
    for explanation in report["explanations"].as_array().into_iter().flatten() {
        for hit in explanation["hits"].as_array().into_iter().flatten() {
            push(format!("why #{}: {}", explanation["anchor"], hit.as_str().unwrap_or_default()), FAIL);
        }
    }
    for warning in report["warnings"].as_array().into_iter().flatten() {
        push(warning["message"].as_str().unwrap_or_default().to_owned(), [160, 90, 0]);
    }
    for setback in report["setback"].as_array().into_iter().flatten() {
        for warning in setback["warnings"].as_array().into_iter().flatten() {
            push(format!("setback '{}': {}", setback["name"].as_str().unwrap_or_default(), warning.as_str().unwrap_or_default()), [160, 90, 0]);
        }
    }
    lines
}

// Diagonal hatch lines every 8 pixels inside `outline`.
fn hatch(c: &mut Canvas, outline: &[[f64; 2]], colour: Rgb) {
    let (lo, hi) = outline.iter().fold(([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]), |(lo, hi), p| {
        ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
    });
    let mut k = lo[0] - (hi[1] - lo[1]);
    while k < hi[0] {
        let mut y = lo[1];
        while y < hi[1] {
            let p = [k + (y - lo[1]), y];
            if super::explain::inside(outline, p) {
                c.line(p, p, colour, 1.5, 0.0);
            }
            y += 1.0;
        }
        k += 8.0;
    }
}
