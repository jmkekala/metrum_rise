# Metrum Rise - Buildings

This document owns buildings as things: the **model contract** the models repository builds
buildings to, as the game relies on it; the **facts sidecar** a building model ships; the ground
rules between a model and the game's ground; the lot and site layout conventions of the reference
set; and the catalogue of that set.

It does not own:

- the asset editor, the model draft command, the acceptance check procedure and the ledger
  mechanics; see [`asset_editor.md`](asset_editor.md#model-draft-pipeline--tools-33)
- the `asset.toml` schema of a building; see
  [`asset_editor.md`](asset_editor.md#v1-building-assettoml-schema)
- business types, economy profiles, shop sizes and levels; see
  [`economy.md`](economy.md#asset-binding-and-failure-states) and
  [`demand.md`](demand.md#level-changes)
- zoning cells, lots and how lots are derived along roads; see [`zoning.md`](zoning.md) and
  [`building_allocator.md`](building_allocator.md)
- access: entrances, walkers at doors, parking, driveways, docks, freight gates and kerb
  deliveries; see [`entrance_and_exit.md`](entrance_and_exit.md) and
  [`traffic.md`](traffic.md#anchor-lots-park-01)
- how buildings are drawn: tier batches, colour schemes and night windows; see
  [`asset_editor.md`](asset_editor.md#gameplay-building-lods--render-07) (`RENDER-07` to
  `RENDER-11`)

Every section says whether it describes the game **as built** or work that is **planned**, with
its roadmap row.

| Topic | State | Row |
| --- | --- | --- |
| Model contract (frame, bounds, tiers, materials, textures) | as built; the reference set is built to it | `TOOLS-33` |
| Facts sidecar versions 1, 4 and 7, read by the draft command | as built | `TOOLS-33` |
| Door floors and storeys used by the game | planned | `BUILD-02` |
| Floor slabs in door recesses at grade | as built in the models; the pack holds them where swapped in | none |
| Corner lots | planned | `ZONE-15` |

## Model contract

**As built: every building of the reference set is built to it in the models repository, and the
draft command ([`asset_editor.md`](asset_editor.md#draft-command)) reads it.** The models
repository's own `CLAUDE.md`, section "Output Contract — Buildings", is the builders' full
contract (style, construction, texture painting, validation). This section lists what the game
relies on; a change on either side is a change on both.

### Frame and pivot

- **glTF frame:** right-handed, metres, `+Y` up, `+Z` front, `+X` right. Blender builds with `Z` up
  and the front toward `-Y`; the export turns that into `+Z`. No hidden turn at load: the game
  places a building with its mesh part's own position, yaw and scale, and its frontage is `+Z`
  (`frontage_forward = [0, 0, 1]` in every drafted asset).
- **Pivot:** on the ground (`y = 0`) at the centre of `LOD0`'s **plan bounds**: eaves, steps,
  porches, fences and ladders included. It is not the centre of the walls (the sidecar's
  `footprint`): in the reference set the two differ by up to 3.12 m in depth. The game never
  assumes the origin is the wall centre; the draft positions a model by its bounds
  ([`asset_editor.md`](asset_editor.md#derivation-rules), R2).
- **One origin for every tier.** A simplified tier is never recentred on its own bounds.

### Bounds and footprint

- **Bounds** are `LOD0`'s vertex bounds, `min.y = 0`. The game imports `LOD0`'s bounds only
  (`nodes/sim/bridge/assets/mesh_bounds.rs`) for the lot fit, structural support and the tier
  metric; far tiers are never read for size.
- **Far tiers may be smaller than `LOD0`, never larger, and never move the pivot.** A simplified
  roof may lose its eaves; nothing may stick out past `LOD0`'s box. (On 2026-11-23 three models
  were found with a far tier past `LOD0`: `rivitalo_two_storey` `LOD2` by 0.64 m,
  `rivitalo_brick_gable` `LOD2` by 0.86 m, `hiilenvastaanotto_brick_shed` `LOD3` by 5 cm. The game
  is not hurt by it, since it reads `LOD0` only, but such a tier can poke through a neighbour's
  surface; they are the models side's to fix.)
- **Footprint** is the outer wall outline at ground level, one simple polygon wound positively in
  `[x, z]`, without eaves, steps, fences or ladders. The game uses it to say when a site surface
  lies under the building ([stale report](asset_editor.md#draft-command), site layout check), and,
  copied into the manifest, as the part's walls ([Walls](#walls-build-06)).
- Assets that meet (a gallery and the hall it enters) meet on a shared plan-bounds plane and never
  overlap: the game may take the whole plan bounds as solid.

### Tiers

Four tiers, `LOD0` to `LOD3`, every one a complete building. Triangle ceilings, binding, with no
floor: a simple building does not add geometry to reach a number.

| Tier | Ceiling | Hero or landmark ceiling |
| --- | --- | --- |
| `LOD0` | 12,000 | 20,000 |
| `LOD1` | 4,000 | 6,000 |
| `LOD2` | 1,500 | 2,500 |
| `LOD3` | 500 | 700 |

Each tier models the silhouette, the roofline and the major recesses; windows, facade repetition
and small trim are texture. The draft's acceptance check warns over a ceiling
(`model_draft/acceptance.rs`); the models validator is the gate. A zoned building needs all four tiers; the editor still accepts shorter
chains, `LOD0` alone included, for hand-made assets.

**The game switches tiers by screen size, not by distance bands.** The shared policy
(`assets/lod_policy.rs`, [`TOOLS-05`](asset_editor.md#shared-lod-policy-and-automatic-inspection--tools-05))
projects the eight corners of the placed `LOD0` bounds and switches at 512 / 256 / 128 render
pixels of the larger projected side, with 10 % hysteresis, scaled by the player's graphics quality;
the gameplay renderer uses the same function ([`RENDER-07`](asset_editor.md#gameplay-building-lods--render-07)).
A small building therefore changes tier much nearer than a large one. Measured in the game at
1080p and a 75 degree field of view (2026-11-23, Balanced):

| Building | Largest bounds side | `LOD1` from | `LOD2` from | `LOD3` from |
| --- | --- | --- | --- | --- |
| kiosk (`lippakioski_corner_glazed`) | 6.75 m | about 11 to 15 m | 22 to 25 m | 52 m |
| salon and barber (`kampaamo_tile_corner`, `parturi_brick_pyramid`) | 10.1 to 10.9 m | about 20 m | 42 m | 90 m |
| pharmacy (`liikekeskus_pharmacy`) | 26.0 m | 50 m | 100 m | 200 m |
| grocery (`lahikauppa_corner`) | 35.0 m | 65 m | 120 m | 240 m |

The distance depends on the view: the kiosk read 11 and 22 m from the front and 15 and 25 m
from the rear-left in two measurements of the same day.

As a rule of thumb the switches fall at about 1.8, 4 and 8 times the largest bounds side. What a
tier drops must not pop at those distances: counters, bins, benches and signs seen against the
wall stay, simplified, until the tier whose switch hides their loss.

The manifest's `distance_min_m` / `distance_max_m` fields are kept as written (a draft writes the
old provisional 35 / 70 / 120 m bands, R6) but nothing selects by them; removing them is a later
schema migration, not a reinterpretation of metres as pixels.

### Materials and textures

- **One mesh and one material per tier**, the same material on every tier. The draft refuses a
  tier with any other material count (R7). (The models contract allows a second slot for a real
  UV constraint; no reference building uses one, and the draft does not take it.)
- **External PNGs** beside the `.glb` files, 1024 square (2048 only for a documented landmark),
  64 texels per metre, fully opaque, no embedded images:
  - an **albedo per colour variant**, `<name>_albedo_<variant>.png`; variants change textures
    only, never geometry or UVs. The game turns each variant into a colour scheme
    ([`RENDER-08`](asset_editor.md#gameplay-colour-scheme-selection--render-08)); a set of
    buildings meant to stand together (a plant, a farm) shares variant names;
  - one **ORM** (occlusion, roughness, metallic) and one tangent-space **normal** map, shared by
    every variant;
  - an **emission** mask for a building with glazing or a lit sign.
- **Night lighting is the game's.** The models export the emission texture bound with the glTF
  emissive factor at zero; the game ignores that factor and drives emission itself from the mask,
  a per-building schedule and the asset's `window_brightness` (default 3)
  ([`RENDER-09`](asset_editor.md#gameplay-window-emission--render-09) to
  [`RENDER-11`](asset_editor.md#window-brightness-and-variation--render-11)). The mask marks every
  pane as the lit room behind it, in grey; colour, intensity and the on and off hours are the
  game's. No schedule or random occupancy is baked into a texture.
- **Sign lettering is Finnish** (the modellers' rule): the generic word for the business
  (`APTEEKKI`, `PARTURI`, `KAMPAAMO`, `KIOSKI`) or a fictional name, never a real brand.
- **No interiors, opaque glass.** Glass is an opaque closed surface, doors are closed, and no
  opening shows an unmodelled inside. Nothing in the game looks into a building.

## Facts sidecar

**As built: the models build writes one per building; the draft command reads versions 1, 4
and 7 (`model_draft/sidecar.rs`).** One JSON file per model, `export/<name>.model.json`, beside the
`.glb` tiers. UTF-8, no comments; unknown keys are refused (`deny_unknown_fields`, as the game's
manifests are). It states geometry and files only: no zone, lot, capacity, anchor or other game
term.

Units and frame: metres, in the frame of the exported `.glb` files ([Frame and
pivot](#frame-and-pivot)). No second frame exists in the file: a consumer may add any sidecar
point to a `.glb` vertex. For the builder, a Blender point `(bx, by, bz)` with the build's pivot
offset `(px, py, pz)` (`asset_build.pivot_offset`) is `[bx - px, bz - pz, -(by - py)]`. Plan
points are `[x, z]` pairs of that frame.

### Versions

One version sequence for the one schema, whatever the kind: a number names one document shape.

| Version | Kind | Shape | Read by the game |
| --- | --- | --- | --- |
| 1 | buildings and boundary props | the fields below; doors without `floor_y_m` and `storey` | yes |
| 2 | vehicles (`"kind": "vehicle"`) | [`vehicles.md`](vehicles.md#facts-sidecar) | yes |
| 3 | vehicles | version 2 plus `doors` ([`TOOLS-43`](vehicles.md#doors-sidecar-version-3-tools-43)) | yes |
| 4 | buildings and boundary props | version 1 with `floor_y_m` and `storey` on every door | yes |
| 5 | vehicles | version 3 plus `joints` | yes |
| 7 | buildings with marked balconies | version 4 plus `balconies` ([Balconies](#balconies)) | yes |
| 8 | buildings | version 4 plus `chimneys` ([Chimneys](#chimneys)); `balconies` where marked | yes |

The models build writes version 8 for buildings (`CIV-07`). It wrote version 4 for buildings and boundary props since models commit
`0f48233` (2026-11-23); the sidecars in the reference pack's ledger are still version 1 until the
regenerated models are swapped in. A building sidecar without a `kind` key is read as version 1,
4, 7 or 8; any other version is refused by name ("sidecar version 5 is not supported; building
sidecars are versions 1, 4, 7 and 8"), before any field is read, so a newer file is refused for its
version and not for the keys it adds. A version 1 door with either new key is refused; a version 4
7 or 8 door without either is refused, naming the door. `balconies` is required in version 7,
optional in 8 and refused in the others; `chimneys` is required in 8 and refused in the others.

### Top-level fields

Keys in this order in every building version.

| Field | Type | Meaning |
| --- | --- | --- |
| `schema` | string | `"metrum-model-facts"` |
| `version` | integer | `1`, `4`, `7` or `8` ([Versions](#versions)) |
| `name` | string | the asset folder name, e.g. `rintamamiestalo_porch` |
| `path` | string | repository path of the asset folder, e.g. `buildings/residential/rintamamiestalo_porch` |
| `source.commit` | string | 40-hex commit of the models repository whose build scripts reproduce the files |
| `source.dirty` | boolean | whether the asset folder or `scripts/` differed from that commit |
| `source.blender` | string | version of the Blender that wrote the sidecar (the `.glb` files may come from an earlier export) |
| `license` | string | SPDX id of the content, `CC-BY-4.0` |
| `bounds.min`, `bounds.max` | `[x, y, z]` | `LOD0` vertex bounds; `min.y` is `0` |
| `footprint` | array of `[x, z]` | outer wall outline at ground level, one simple polygon, no repeated end point, positive shoelace area in `[x, z]` from any start point; excludes eaves, steps, fences, ladders |
| `storeys` | array of `{floor_y_m, area_m2}` | one entry per occupied storey, lowest first; `area_m2` is the area inside the outer wall faces, and for a storey under a roof only the part with at least 1.6 m to the roof underside; empty for a model with no occupied storey |
| `dwellings` | integer | separate dwelling units with their own front door; `0` for a building that is not housing |
| `doors` | array | every door leaf or door pair in an outer wall ([Doors](#doors)); empty for a model without one |
| `lods` | array of `{file, triangles, sha256}` | nearest first; `file` is relative to the sidecar's folder |
| `textures.orm`, `.normal`, `.emission` | `{file, sha256}` | shared maps; `emission` absent for an unlit building |
| `variants` | array of `{id, albedo, sha256}` | every colour variant; `id` is the `<variant>` of `<name>_albedo_<variant>.png` |
| `default_variant` | string | the `id` the `.glb` files reference |
| `preview` | `{file, sha256}` | `../preview.png`, the catalog render |
| `hero` | boolean | whether the hero or landmark triangle ceilings apply |
| `passages` | array, optional | every lane a vehicle drives into or through the model ([Passages](#passages-and-vehicle-lanes)) |
| `balconies` | array, version 7 (and 8 where marked) | every balcony a person can stand on ([Balconies](#balconies)) |
| `chimneys` | array, version 8 | every opening that faces up and may smoke ([Chimneys](#chimneys)) |

The rule for the file (the models validator checks the same rule; the game's reader refuses a
sidecar that breaks it):

- `doors` may be empty. At most one door has `main: true`, and that door has `kind` `"entrance"`.
- `storeys` may be empty; the entries it has are listed lowest first, with a finite `floor_y_m`
  and a finite `area_m2` of 0 or more.
- Every listed file hashes to its `sha256`; the files lie in the export folder, except the
  preview (`../`).

A sidecar with no main door, or with no storey, is a valid file: it describes a piece that
honestly has none, such as a chimney, or one part of a multi-building placed asset (a power plant)
that is assembled by hand from several sidecars and never drafted alone. What a draft needs of a
model is the draft's precondition (a zoned building needs one main entrance; a residential one
needs storeys; [`asset_editor.md`](asset_editor.md#draft-command)). Lengths are rounded to 0.1 mm
and areas to 0.01 m².

### Doors

One entry per door leaf or door pair in an outer wall. Keys in this order: version 1 `id`, `kind`,
`position`, `facing`, `width_m`, `height_m`, `main`; version 4 `id`, `kind`, `position`, `facing`,
`width_m`, `height_m`, `floor_y_m`, `storey`, `main`.

| Field | Type | Meaning |
| --- | --- | --- |
| `id` | string | unique in the asset, e.g. `front`, `back`, `unit_3` |
| `kind` | string | `entrance` (a pedestrian door from the ground into the occupied space), `service` (a staff or back pedestrian door at ground level), `vehicle` (loading and goods doors), `balcony` (any door not reachable from the ground, upper-floor doors included), `store` (sheds and unheated stores) |
| `position` | `[x, y, z]` | centre of the threshold on the outer wall plane; `y` is the threshold height above ground (a balcony door carries its upper floor's) |
| `facing` | `[x, 0, z]` | unit outward normal of that wall |
| `width_m`, `height_m` | number | clear opening of the leaf or pair, without fanlight |
| `floor_y_m` | number, version 4 | metres above grade of the walking surface at the threshold, `>= 0`, measured on `LOD0` just behind the wall plane where the leaf stands: 0.02 on a floor slab, 0.0 at bare grade (no door of the reference models reads 0.0 since every door at grade stands on a slab), the top of the step, landing, deck, sill or dock a raised door stands on, a sill's own height where nothing is under it |
| `storey` | integer or `null`, version 4 | the 0-based index into `storeys` of the storey the door opens to: the listed storey whose floor is nearest the door's `floor_y_m`, within 0.5 m (the lower on a tie); `null` when none is, or none is listed. The builder may state either value where the measurement cannot decide |
| `main` | boolean | at most one door is `true`, and that door is an `entrance`: the entrance a visitor uses |

The builder tags the main door; the reader never picks one. A door set back in a lobby or reveal
keeps its `position` on the outer wall plane; a door in the side wall of a pocket lies on a
`footprint` edge.

`position.y` and `floor_y_m` answer different questions. `position.y` is where the door opening
starts in the wall; `floor_y_m` is what a person stands on there. Examples from the reference
models:

- A raised entrance reads its landing: the machinery factory's main door
  (`konepaja_element_monitors`, `entrance`) has its threshold at 0.1562 m on a stepped landing,
  so its `floor_y_m` is 0.1562 and its `storey` 0.
- A door at grade in a recess stands on its slab: `floor_y_m` 0.02, `storey` 0 for a ground floor
  at 0.
- A balcony door reads the balcony deck: a door whose `position.y` is 3.4375 (the upper storey's
  floor, as on the terrace balconies) on a deck whose top is 3.5 has `floor_y_m` 3.5 and opens to
  that storey.
- A loft hatch in a gable opens to no listed storey (the loft is not occupied space): `storey`
  `null`.

The values above illustrate the rule; the regenerated sidecars state each model's own. Version 4
in full, one door (the schema's example):

```json
{"id": "front", "kind": "entrance", "position": [0.0, 0.1562, 13.015], "facing": [0.0, 0.0, 1.0], "width_m": 2.0, "height_m": 2.3438, "floor_y_m": 0.1562, "storey": 0, "main": true}
```

The reader refuses, naming the door: a missing `floor_y_m` or `storey` in version 4, a
`floor_y_m` that is not a finite number of 0 or more, a `storey` that is neither `null` nor a whole
number below the count of `storeys`, and either key in version 1.

### Balconies

`balconies` (version 7, and 8 where marked): one entry per balcony a person can stand on.

| Field | Type | Meaning |
| --- | --- | --- |
| `name` | string | unique in the model and stable across rebuilds |
| `centre` | `[x, z]` | centre of the clear floor |
| `floor_y_m` | number | metres above grade of the floor, `>= 0` |
| `width_m`, `depth_m` | number | the clear floor along the wall and out from it: the largest rectangle inside railing, wall and glazing |
| `facing` | `[x, z]` | unit direction out of the building |
| `storey` | integer or `null` | as a door's `storey` |
| `door_x_m` | number, optional | the door's place from the balcony's centre, positive to the right for a viewer outside; absent without a door |
| `glazed` | boolean | whether the balcony has glazing |

The reader refuses, naming the balcony: an empty or repeated `name`, a centre that is not finite, a
facing that is not a unit vector (within 0.01), a negative floor, a size of 0 or less, a `storey`
outside `storeys`, a `door_x_m` outside the width, and an unknown key. As with door floors, the
list is kept in the pack's ledger and compared by the stale report only when both sidecars have
it; no asset field holds a balcony and nothing in the game reads them yet.

### Chimneys

`chimneys` (version 8, `CIV-07`): one entry per opening that faces up, empty for none. All
`factory` and `house` openings are listed; a `vent` only where it could be taken for a chimney
(0.3 m or more across and 0.5 m or more over its roof), and an unclear one counts as `vent`.

| Field | Type | Meaning |
| --- | --- | --- |
| `name` | string | unique in the model and stable across rebuilds |
| `kind` | string | `factory`, `house` or `vent` |
| `top` | `[x, y, z]` | centre of the opening on the plane of the rim's top, in the `.glb`'s frame |
| `width_m` | number | diameter of the largest circle that fits in the opening |

The reader refuses, naming the entry: an unknown key or kind, an empty or repeated `name`, a `top`
outside the plan bounds, at or under the ground or more than 1 mm over `bounds.max.y`, a `width_m`
of 0 or less or wider than the model's smaller plan side, and more than 64 entries. The draft
copies each entry unchanged onto the part that shows the model (`[[mesh_parts.chimneys]]`), where
a pack load refuses a repeated name or a `top` outside the part's imported bounds. The stale
report compares them by name; a sidecar before version 8 says nothing of chimneys and gets one
information line when the part has some. `metrum-asset chimneys` brings them into assets drafted
before version 8, by the hash of each part's `LOD0` file ([agent tools](agent_tools.md)). In the
game only the [smoke](economy.md#chimney-smoke) reads them.

### Passages and vehicle lanes

`passages` (`PARK-21`, added 2026-11-21; optional in every building version): every lane a
vehicle drives into or through the model.

| Field | Type | Meaning |
| --- | --- | --- |
| `id` | string | unique in the asset, e.g. `tunnel`; the passage's `name` in the manifest |
| `position` | `[x, 0, z]` | centre of the mouth on the outer wall plane, at ground level (`y` within 1 mm of 0) |
| `forward` | `[x, 0, z]` | unit direction into the model from the mouth: the opposite of the mouth's outward normal |
| `width_m` | number | clear width |
| `length_m` | number | depth from the mouth to the far end |
| `clear_height_m` | number | clear height; at least 4 m lets a truck through, at least 2 m a car |
| `through` | boolean | whether the far end is open too |

The fields are a mesh part passage's (`[[mesh_parts.passages]]`) in the sidecar's own frame, the
`.glb`'s, which is the drafted part's local frame: the draft copies each entry onto the part that
shows the model, and the part's position places it with the model. For a model whose lanes run
along its own axes, `forward` is one of `[0, 0, ±1]`, `[±1, 0, 0]`. The reader refuses an unknown
key in an entry, a repeated or empty `id`, a non-finite or off-ground mouth, a forward that is not
a horizontal unit vector (within 0.01), and a non-positive size; whether a passage lies inside the
model and runs along a lot axis is the drafted asset's validation. Absent, the model says nothing
about lanes; present (an empty array included), it is the whole list. Example, the coal bunker's
tunnel as the asset authors it on its part (a model build writes its own numbers):

```json
"passages": [
  {"id": "tunnel", "position": [-1.9, 0.0, 8.125], "forward": [0, 0, -1], "width_m": 5.0, "length_m": 16.25, "clear_height_m": 4.6, "through": true}
]
```

A loading point needs no field beyond a `vehicle` door. No loading bay, exit, driveway or way is
derived from a sidecar: docks are the site layout's, authored in the pack (freight yards owner
decision 8, [`traffic.md`](traffic.md#owner-decisions-freight-yards)).

### Worked example

`rintamamiestalo_porch` in version 1 (bounds, triangles, `LOD0` hash and commit read from the
files; door and footprint points computed from its `build.py`; storey areas illustrative;
`<sha256>` stands for a 64-hex digest). In version 4 the same document has `"version": 4` and each
door gains `floor_y_m` and `storey` before `main` (here `0.70` and `0` for both doors).

```json
{
  "schema": "metrum-model-facts",
  "version": 1,
  "name": "rintamamiestalo_porch",
  "path": "buildings/residential/rintamamiestalo_porch",
  "source": {"commit": "9c93f65ae0f3e78d40c9c86f3b65cc290965c35a", "dirty": false, "blender": "5.2.0"},
  "license": "CC-BY-4.0",
  "bounds": {"min": [-5.35, 0.0, -6.84], "max": [5.35, 9.5625, 6.84]},
  "footprint": [[-5.0, -5.1], [5.0, -5.1], [5.0, 2.9], [0.3, 2.9], [0.3, 5.1], [-2.7, 5.1], [-2.7, 2.9], [-5.0, 2.9]],
  "storeys": [{"floor_y_m": 0.70, "area_m2": 86.6}, {"floor_y_m": 3.80, "area_m2": 58.0}],
  "dwellings": 1,
  "doors": [
    {"id": "front", "kind": "entrance", "position": [-1.2, 0.70, 5.1], "facing": [0, 0, 1], "width_m": 0.90, "height_m": 2.10, "main": true},
    {"id": "back", "kind": "service", "position": [1.5, 0.70, -5.1], "facing": [0, 0, -1], "width_m": 0.90, "height_m": 2.10, "main": false}
  ],
  "lods": [
    {"file": "rintamamiestalo_porch_lod0.glb", "triangles": 2642, "sha256": "9729cbe0649a29cace4df2d3f04418d3e8033130c25acabca2cf53e9340b75fb"},
    {"file": "rintamamiestalo_porch_lod1.glb", "triangles": 2054, "sha256": "<sha256>"},
    {"file": "rintamamiestalo_porch_lod2.glb", "triangles": 682, "sha256": "<sha256>"},
    {"file": "rintamamiestalo_porch_lod3.glb", "triangles": 342, "sha256": "<sha256>"}
  ],
  "textures": {
    "orm": {"file": "rintamamiestalo_porch_orm.png", "sha256": "<sha256>"},
    "normal": {"file": "rintamamiestalo_porch_normal.png", "sha256": "<sha256>"},
    "emission": {"file": "rintamamiestalo_porch_emission.png", "sha256": "<sha256>"}
  },
  "variants": [
    {"id": "red", "albedo": "rintamamiestalo_porch_albedo_red.png", "sha256": "<sha256>"},
    {"id": "yellow", "albedo": "rintamamiestalo_porch_albedo_yellow.png", "sha256": "<sha256>"},
    {"id": "white", "albedo": "rintamamiestalo_porch_albedo_white.png", "sha256": "<sha256>"},
    {"id": "blue", "albedo": "rintamamiestalo_porch_albedo_blue.png", "sha256": "<sha256>"},
    {"id": "green", "albedo": "rintamamiestalo_porch_albedo_green.png", "sha256": "<sha256>"}
  ],
  "default_variant": "red",
  "preview": {"file": "../preview.png", "sha256": "<sha256>"},
  "hero": false
}
```

### What the game reads

Nothing at run time: a city loads the pack asset (`asset.toml` and its files), never a sidecar.
The draft command reads every field to validate the file, and uses:

| Fact | Used for |
| --- | --- |
| `bounds` | lot cells (R1), part position (R2), the lot fit and free space |
| `footprint` | the drafted part's `footprint`, its walls ([Walls](#walls-build-06)); the stale report's site layout check (a surface under the walls) and its footprint line |
| `storeys`, `dwellings` | household capacity and flat size (R5) |
| `doors` (`main`) | the `entrance/main` anchor (R4) and its distance check |
| `doors` (all, `kind`) | door sanity in the acceptance check, the doors listed in the lot frame for the author, the loading bays the editor offers at `vehicle` doors (`TOOLS-40`) |
| `lods`, `textures`, `variants`, `preview` | the published files, colour schemes (R7), thumbnail (R8), hashes and the stale report |
| `hero` | a hero model is refused for a zoned role |
| `passages` | the drafted part's passages |
| `chimneys` | the drafted part's chimneys |

**Stored for later: `floor_y_m` and `storey`.** No asset field holds a door: the draft turns the
main door into the entrance anchor and keeps the rest of the model's facts only in the pack's
ledger, which copies the sidecar as read (`model_sources/<asset_id>.json`,
[`asset_editor.md`](asset_editor.md#draft-command)). A version 4 sidecar's door floors and storeys
are therefore stored there, word for word, and the draft's report shows them in its door list
(each door's floor through the part, and its storey). Nothing in the simulation or the renderer
reads them yet. Uses planned under `BUILD-02`:

- a walker standing on a door's own floor instead of the ground, at a raised entrance or a slab;
- doors above grade (a balcony, a loading dock's sill) that no walker or truck is sent to as if
  at grade;
- lighting floor by floor: which storey's windows a door belongs to.

**Not in the data: walkable surfaces.** Stairs, ramps, landings and decks are geometry only; the
sidecar states where a door's floor is, not how a person gets up to it. A walker following the
steps needs walkable surfaces, which no sidecar version describes.

## Ground rules between model and game

**As built.**

- **The game's ground carries vehicles and walkers, never the mesh.** Their height is the graded
  terrain ([`terrain.md`](terrain.md)) plus the asset's site surfaces, drawn at about `y` 0.01.
  A walker reaches a door at ground height, 2 cm under a
  slab's top; a car parks on the site surface.
- **Floor slabs in door recesses.** Because the ground shows wherever the model has no upward face,
  every opening recessed at grade has a concrete slab filling its plan in the models: top 0.02 m
  above grade (a face at grade fights the terrain), a nosing on the wall plane, nothing past it,
  on every tier that models the recess. None is needed where the opening is painted flat on a
  tier, stands on a step, landing, sill or plinth, opens off a floored lobby or porch, is a
  balcony door, or is an open bay or a drivable lane (the sidecar's passages), whose floor is the
  game's ground by design.
- **A slab changes nothing else.** It never changes bounds, pivot, footprint or door facts
  (`position`, size); version 4 reads its top as the door's `floor_y_m` (0.02). A pack asset takes
  a slab by a file swap alone.
- **A pivot move is compensated in the pack.** When a rebuilt model's pivot moves (its plan
  bounds grew on one side), the pack asset's mesh part position moves by the opposite amount, so
  walls, doors and anchors stay where they were in the lot. On 2026-11-23 the pharmacy
  (`liikekeskus_pharmacy`, +0.09 m in `x`) and the grocery (`lahikauppa_corner`, +0.09 m in `z`)
  moved 9 cm; their parts moved −0.09 m on the same axis, and every door and footprint corner was
  checked to stand within 0.00 mm of its old place in the lot.
- **Passages and truck lanes are declared in the pack against the model's opening, to the
  centimetre.** A part's passage must lie inside the opening it drives through: the power plant's
  coal shed lane was narrowed from 5.6 m to 5.575 m and its centre moved 1.25 cm when the shed's
  rebuilt opening narrowed (2026-11-23). The sidecar's `passages` are the reference.

## Walls (`BUILD-06`)

**As built (round F1, 2026-12-02; the Kuopio pack carries the key since round F2, 2026-12-02).** A building's walls were its mesh
parts' bounding boxes, so porches, steps, canopies, chamfered corners and lawn inside a model's box
counted as wall. A part may now state its walls:

```toml
[[mesh_parts]]
name = "lahikauppa_corner_lod0.glb"
position = [1.75, 0, -7.59]
rotation_degrees = [0, 0, 0]
scale = 1
pivot_offset = [0, 0, 0]
footprint = [
    [[-16, -8.91], [16, -8.91], [16, 4.59], [11.5, 9.09], [-9, 9.09], [-9, 4.09], [-16, 4.09]],
]
```

- **The key** (`footprint` on `[[mesh_parts]]`, `assets/asset/model.rs`): rings of `[x, z]` in the
  part's own frame (the `.glb`'s, as passages are), each one simple polygon wound positively, 3 to
  64 points, at most 32 rings. The first ring is the model's outer wall, the sidecar's
  `footprint`; further rings are free solids the author adds where the outer ring leaves them out
  (free pillars under an overhang, a column at a loading bay, a detached bin, a yard wall). Absent:
  the part's plan box is its wall, as before.
- **Validation.** Manifest validation checks each ring's own rules; once the part's bounds are
  imported (a pack load, the editor, the tool) every point must lie inside them within 1 cm
  (`walls::check_footprint_in_bounds`), so walls only shrink against the box. `MeshPart` refuses
  unknown keys, so a pack with the key does not load in an older game: F2 raises the pack's
  version.
- **The walls** (`assets/asset/walls.rs`): each part's footprint, or its box, less the passages a
  class fits through (with the eaves margins), per vehicle class and for walkers (no height). A
  box keeps `PARK-19`'s rectangle cuts; a footprint is cut through the polygon overlay, and a hole
  a cut leaves inside a ring is split away along a line through it, so every wall is one simple
  polygon. They are derived once per asset at registration and cached on the registry entry beside
  `door_way` (`AssetEntry::walls`): the parts' boxes, then, when a part declares a passage or a
  footprint, the car set and the freight set, and, when a part has a footprint, the yard's sets
  (round F3): the parts' outer rings (each footprint's ring 0) and their solids (the further rings,
  and the box of each part without a footprint), uncut by passages. A placed site transforms the
  points into one flat pool (`BuildingSiteClient::walls`, `Walls::placed`; two allocations,
  O(wall points)); nothing is saved.
- **Who reads the footprint (D3):** the walk plan (walls and the door link) and the lot check (bays,
  car routes, docks) in the game, the editor and `metrum-asset`; since round F3 (D5, the user's
  choice from stills, 2026-12-02) yard plants, yard hedges and the paving's kerbs too, below.
  **Who keeps the box (D4):** the rule that walls never stand on a road (`ZONE-16`) and the level
  pad.
- **Yard plants and hedges (F3):** an authored plant (a yard planting area's, a hedge module, the
  player's brush in a yard) is refused on a part's solids, and, inside the parts' boxes, within
  `PLANT_WALL_CLEARANCE_M` (3 m) of a part's outer ring (`BuildingSiteClient::blocks_yard_plant`,
  each of a plant's nine samples). What hangs off the outer wall stands over that strip: on the
  Kuopio models a canopy (1.2 m), an eave (1.5 m), a porch and its steps (1.74 m), the food
  factory's roof on its free pillars (3.0 m) and `house_2`'s terrace and steps (3.24 m, with a
  plant's own 0.3 m), so no plant grows under a canopy, on a porch or on steps, and lawn inside the
  box beyond the strip (between a factory's wings, a rowhouse's rear gardens) is planted. Free
  solids carry nothing overhead and keep no strip. Outside the boxes, and for an asset without a
  footprint, nothing changes. The hedge planner keeps its rows 0.6 m off the same shape
  (`YardLot::outer_rings` and `solids`: off a solid, or within 3.6 m of an outer ring inside 0.6 m
  of a box), so a planned row is never cut in the world, and hedges run past a chamfered corner. A
  first try at 2 m let flowers stand between the food factory's pillars under the roof's edge.
- **Kerbs (F3):** a paving side gets no edge where a wall lies beyond it, and the walls are the
  footprint's rings uncut (or the boxes without a footprint): a kerb runs to the wall, under an
  eave or a canopy too, where the box used to cut it at the eave line ([kerbs](asset_editor.md#paving-edges-render-83)).
- **The door rule (D2,** [entrance and exit](entrance_and_exit.md#walk-plan-park-40)**):** the door
  link takes the first paving along the door's `forward` that begins within 0.5 m past the walls or
  past the parts' boxes, whichever is further: the zone between a model's wall and its box is its
  porch, steps and canopy. Where the walls are the boxes the two reaches are one.
- **Open ground under eaves and canopies (D7):** outside the footprint the lot check sees open
  ground whatever stands overhead; the author decides by where paving is drawn.
- **A passage that cuts no wall** of its part's footprint gets a note in Validate & export and
  `check` (never blocking): the ground it opens is open already. A lane through open ground inside
  the ring (a drive-through) still cuts it and gets none.
- **Authoring:** the draft writes the sidecar's ring; `metrum-asset footprint PART model|box` copies
  it into an existing asset or removes it, `footprint PART solid X0 Z0 X1 Z1` adds a free
  solid's plan rectangle as a further ring (round F2), and `footprint PART mesh` proposes ring 0
  from `LOD0`'s ground band for a model without a sidecar (round F3, for the author's eye)
  ([asset editor](asset_editor.md#asset-command-line-tool-tools-52));
  the stale report says when a part's ring differs from the model's. `plan` and the editor's
  preview draw each ring.

**What the outer ring leaves out** (the models session, 2026-12-02; every sidecar is version 4,
every footprint one simple counter-clockwise ring inside `LOD0`'s plan bounds, no courtyard):

- free solids inside the box: `tehdas_brick_gable`'s four pillars (x 20.44..20.85) under the east
  overhang, `lahikauppa_corner`'s steel column at the loading bay's corner (x -16.0..-15.68, z
  8.77..9.09), `viljakuivuri_tower`'s detached bin, `hiilenvastaanotto_brick_shed`'s trestle legs,
  `muuntajakentta_walled`'s yard wall ring (the footprint is the hut only);
- the rowhouses' rear yards: `rivitalo_two_storey` and `rivitalo_brick_gable` have their yards
  sealed by walls and fences with painted gates, so under the outer ring alone the lot check sees
  them open. Round F2 lays no paving, route or bay there and adds no ring for them;
- open ground inside the ring: the drive-through lanes of `hiilisiilo_drive_through`,
  `hiilenvastaanotto_brick_shed` and `konehalli_open_bays`, which keep their passages.

`metrum-asset footprint PART model` lists the solids `LOD0` has 0.05 to 0.3 m above ground outside
the ring but inside the box, so the author can add a ring for each that touches paving, a route or a
bay. Steps differ by tier, so only `LOD0` is read.

**Round F1 record** (2026-12-02, branch `build-06-f1`, fresh runs; `$ARTIFACTS` holds the logs).

- **No pack carries the key, so nothing moves.** `metrum-asset check --json` of the 36 buildings
  of an isolated copy of the Kuopio pack (pack commit `c64ec09`, the setback food factory's door
  walk included), the bundled parking pack and the test pack is byte identical between the
  release tool of `dev` (`1cedb4178`) and the branch's, timing fields (`elapsed_ms`,
  `foot_ways_ms`) aside. `SIM-02` (`sim02_gate.py envelope determinism`, release lib test
  binaries of both): every day fingerprint of the four envelope runs is equal (day 17: baseline
  10k 18137268603093960182, 30k 12019962963365478961, fiscal stress 10k 3355212714175750519, 30k
  5849480552925168117), `envelope.json` equal but for wall time, and the determinism record
  (repeat, reload, 1 and 3 threads) shows no difference on either side.
- **Table tests** (`walls.rs`, `walk_plan/tests.rs`, the editor's lot check, the tool, the stale
  report): a part without the key (its box and `PARK-19`'s rectangle cuts, corner for corner), a
  footprint with a second ring, a passage through a polygon and a blind one inside it (the hole
  split away, the area kept), a footprint outside its box and broken rings refused, a passage over
  open lawn noted and a drive-through lane not, a chamfer door, a porch-notch door (no way on the
  box, none under the old reach, a way under D2), the door rule at and past the box edge, a car
  spot the box covered and the footprint frees, and the `footprint` command (a sidecar of other
  bounds refused, the key written and round-tripped, `box` removing it).
- **A probe copy of the Kuopio pack with footprints** (the new command on the 17 assets with a
  ledger and, with `--sidecar` their base asset's ledger, the four setbacks; the farm, the mine
  and the power plant have no ledger and keep their boxes), against `dev`'s tool on the same pack
  without them:

| Kind | `dev` (boxes) | Footprints, D2 |
| --- | --- | --- |
| `grocery_store_1` | no way | straight 20.75 m |
| `house_4` | no way | 10.67 m: door, over the steps to (-1.25, 5.94), down the walk |
| `house_4_level_2` | no way | 9.47 m |
| `machinery_factory_1_setback` | 40.40 m, 4 points | 39.20 m, 3 points: round the wall, not the box |
| `food_processing_factory_1_setback` | 44.88 m (the pack's new door walk) | 44.88 m |
| the other 17 kinds | straight or as before | the same |

  The analysis's probe gave `house_4` 10.65 and 9.45 m: it ended the door link 2 cm early, inside
  the paving's slack; the real link ends on the walk's edge at x -1.25. Every spot's and dock's
  verdict and route (`access`) is equal on all 24 assets. The parking places' foot ways shorten
  where they rounded a box corner: the barber's two by 0.19 and 0.28 m to the door, the setback
  food factory's places by 0.05 to 0.68 m to the street (seven of eight; they bend at the wall's corner, (-14.0,
  -8.3), not the box's) and 0.26 to 1.02 m to the door, the setback machinery factory's six by
  2.7 to 2.9 m to the door, `house_1`'s second by 0.01 m. Validate & export's warnings change by
  the grocery's and the two `house_4` kinds' lost "no paved way" warnings and five passage notes
  (`forecourt` on both food factories and both machinery factories, the setback food factory's
  `back_lawn`), the analysis's five unneeded passages (D6). The command's ground-slice notes list,
  among others, the food factory's four pillars, the grocery's loading-bay column and pilasters,
  the houses' steps and the rowhouses' sealed rear yards.

- **Cost.** Per asset at registration (release, one worker, the probe pack with footprints):
  the walls take at most 3.5 µs (the power plant's 43 boxes; a footprint part 0.1 to 2.7 µs), the
  door way 0.008 to 0.56 ms (the grocery's footprint walls 0.56 ms against 0.017 ms on its box)
  beside the unchanged coal mine (1.7 ms) and power plant (6.0 ms). Timing level R (one boot, P
  cores, eight workers; the path rule says F for `simulation/buildings` and `parking`, the brief R:
  no per-frame code reads the walls, but the site client shrinks by 24 bytes, its two wall fields
  one boxed pool): the round's benchmark `benchmark_site_walls_and_lot_proofs` (one worker, C B B C
  three rounds) derives a site with a passage in 0.41 to 0.44 µs against 0.56 to 0.61 µs (the
  passage cuts moved from every building to registration) and proves a sweep in 0.432 µs against
  0.421 µs (+2.6%, the walls read through an iterator); the footprint form derives in 0.38 µs and
  proves in 0.245 µs. `PERF-07` 30k 32× C B B C, the noisy branch row timed again: every component
  level (mean 3.927 against 3.903 ms, p99 6.89 against 6.76, p99.9 8.02 against 7.98, agent,
  snapshot and slot components within 2%); the machine was busy (preempted frames 131 to 354), one
  control row and both branch rows fail the 8 ms acceptance as dev's `PERF-17` frames do.
- **Gate:** `./run.sh --test` (debug test profile, under the gate and timing locks after the
  isolated import): Rust 3611 passed, godot-main and godot-vehicle passed. A first gate's
  godot-main failed in `road_pocket_test` (junction markers, untouched here); the test passed twice
  alone and in the second whole gate. Editor parity (the real asset editor, headless in an isolated
  profile, copies of the probe pack, the parking pack and the test pack, 36 buildings): its foot
  ways equal `metrum-asset check`'s within 1e-6 m, Validate & export's issues and warnings word for
  word, and the preview draws the 21 parts' rings.

**Round F2 record** (2026-12-02, branch `build-06-f2`, fresh runs; `$ARTIFACTS` holds the edit
files, the `check --json` and `plan` outputs, the scenes and the products).

- **The pack** (Kuopio, version 0.2.0: `MeshPart` refuses unknown keys in older builds). Every
  one of its 24 assets carries `footprint` on its building parts, ring 0 from the model's version
  4 sidecar (the ledger, or `--sidecar` the models repository's sidecar for the setback copies
  and the farm's, the mine's and the power plant's parts): 34 parts, every sidecar's bounds
  within 1 mm of the shipped `LOD0`. The power plant's 38 boundary-wall parts keep their boxes
  (D8). Free solids get rings where they stand on paving or by a route or bay, from the ground
  slice note and the models session's list: the four pillars under the food factories' east
  overhang, the grocery's loading-bay column, the hair salon's corner column, the farm's
  detached bin (its square), the coal mine's two trestle footings, the coal shed's two gallery
  trestle legs, and the transformer yard's closed wall (a ring on the part's bounds: the gate
  is shut, so the yard is solid). Steps, landings, pilasters, buttresses, quoins and downpipe
  shoes get none. The five workaround passages are gone (`forecourt` on both food factories and
  both machinery factories, the setback food factory's `back_lawn`); the drive-through lanes
  keep theirs, and the coal shed's `under_gallery` (a sidecar passage that now cuts no
  footprint, a note) stays. Both food factories' main doors stand on the sidecar's front door,
  part (6.5, 0, 9.0) facing +Z: (13.5, 8.7) and (13.5, 3.7). The rowhouses' sealed rear yards
  have no paving, route or bay, and get no ring.
- **The asset checks** (`metrum-asset`, against the same tool on the pack before the edits):
  `check` is ready with no issue on all 24, `round-trip` clean, and the real asset editor
  (headless, isolated profile, a copy) validates each with the tool's issues and warnings and
  exports each byte-identical to the tool's file. Every spot's and dock's verdict and route
  (`access`) is equal on all 24. Door ways:

| Kind | Before | After |
| --- | --- | --- |
| `grocery_store_1` | no way | straight 20.75 m |
| `house_4` | no way | 10.67 m, 3 points |
| `house_4_level_2` | no way | 9.47 m, 3 points |
| `machinery_factory_1_setback` | 40.40 m, 4 points | 39.20 m, 3 points |
| `food_processing_factory_1_setback` | 44.88 m, 4 points | 46.46 m, 5 points, from the moved door |
| `food_processing_factory_1` | straight 5.04 m | straight 6.30 m, from the moved door |
| the other 18 kinds | | equal |

  The parking places' walks to the door change on 18 kinds (none to the street but the setback
  food factory's seven, -0.06 to -0.67 m): they round walls, not boxes, so most shorten (the
  power plant's eight by 2.1 m, the setback machinery factory's six by 2.7 to 2.9 m, the
  machinery factory's by 0.5 to 1.2 m, the coal mine's by 0.1 to 0.8 m, the pharmacy, barber,
  hair salon and six house kinds by up to 0.55 m); the food factories' lengthen with their
  doors (0.5 to 1.3 m); the grocery's 17 and the two `house_4` kinds' two gain a walk. The farm,
  the kiosk and the four rowhouses are unchanged. Writing through the editor's export drops each
  dirty manifest's retired `y_m` and the two factories' dormant `worker_capacity = 1`
  (`TOOLS-38`).
- **The game** (`metrum-game`, release, the pack before and after): `place` sweeps of all 24
  kinds (108 cells each) are byte equal, as D4 keeps the pad and the road rule on the box. Two
  scenes, a 5 % street with the setback factories, the grocery, the machinery factory, the
  pharmacy, all eight house kinds, the barber, the hair salon, the kiosk and the setback rowhouse,
  and a flat street with the food factory, the coal mine, the power plant, the farm, the
  rowhouses and the setback factories, build every lot with the same verdicts, pads and ramps
  (`scene.json` equal), and `query lots --free-lots` is equal. `query ways`: the setback food
  factory's door way is walked 47.21 m (45.63), the setback machinery factory's 39.95 m (41.15),
  `house_4` 11.42 m and level 2 10.22 m (the straight line before), the food factory's straight
  line 7.05 m (5.79); the rest equal. `query yards` (round F2's new query, W3's place to door
  walks): the same kinds change as in `check`, 63 places on the slope street all walked
  (42 before: the grocery's and `house_4`'s now are). These are the new products D9 accepts,
  widened from F1's list (`house_4`, its level 2, the setback machinery factory; the barber,
  `house_1` and both setback factories by F1's decision 3) to the 18 kinds above.
- **Gate and the rest:** `SIM-02` (`sim02_gate.py envelope determinism`, release library test
  binaries of the branch and of `dev` e16e6df69; the test pack carries no key): all 56 day
  fingerprints of the four envelope runs are equal (day 17: baseline 10k 16295955639787643222,
  fiscal stress 10k 16254700242015485466, baseline 30k 12500654902129686240, fiscal stress 30k
  10977327869951258186), `envelope.json` equal but for its build and run times, and the
  determinism record shows no difference on either side. `./run.sh --test` (under the gate and
  timing locks, after the isolated import): Rust 3624 passed, godot-main and godot-vehicle
  passed; clippy adds no warning in changed code. No engine code changed, so no timing round. The editor settings file
  kept its modification time through every run.

**Round F3 record** (2026-12-02, branch `build-06-f3`; the user's choice from side-by-side stills,
2026-12-02: plants on the footprint with the 3 m strip, hedges with them, kerbs to the wall, fence
rings on the four rowhouses, the multi-part tests and "propose from mesh"; `$ARTIFACTS` holds the
stills, the products and the logs).

- **Stills** (`tools/game.py stills shoot`, dev beside the branch, one launch a side, a flat
  street of `food_processing_factory_1_setback`, `food_processing_factory_1`, `grocery_store_1`,
  `house_4`, `house_4_level_2`, `house_2` and `rowhouse_1` with a fenced copy, on pack copies with
  a flower bed over each whole lot, a medium hedge on all four lot edges, or plain): one sheet an
  item, street and close range (`--by scene`), and the plants from above.
- **Per lot** (`metrum-game query plants|edges`, each side's own build; plants and hedge modules
  as the save records them, kerb and flush metres as planned, in brackets what stands inside the
  parts' boxes):

| Lot | Plants dev | Plants F3 | Hedge modules dev | Hedge modules F3 | Kerb m dev | Kerb m F3 | Flush m dev | Flush m F3 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `food_processing_factory_1_setback` | 378 (0) | 429 (43) | 126 | 150 | 75.6 (21.5) | 94.5 (41.3) | 0 | 58.4 (58.4) |
| `food_processing_factory_1` | 117 (0) | 234 (102) | 53 | 77 | 34.7 (0) | 49.3 (14.2) | 0 | 0 |
| `grocery_store_1` | 119 (0) | 123 (3) | 124 | 124 | 37.3 (0) | 111.1 (72.1) | 0 | 0 |
| `house_4` | 227 (0) | 227 (0) | 66 | 66 | 20.1 (0) | 26.6 (1.5) | 0 | 0 |
| `house_4_level_2` | 214 (0) | 214 (0) | 66 | 66 | 0 | 0 | 18.7 (0) | 24.1 (4.6) |
| `house_2` | 242 (0) | 242 (0) | 68 | 68 | 11.4 (0) | 16.0 (0.5) | 0 | 0 |
| `rowhouse_1` (fence rings) | 64 (0) | 88 (22) | | | 7.6 (0) | 33.9 (26.8) | 0 | 0 |
| `rowhouse_2` (fence rings) | 80 (0) | 143 (62) | | | 11.1 (0.4) | 13.3 (1.7) | 0 | 0 |
| `rowhouse_1_setback` (fence rings) | 267 (0) | 287 (19) | | | 63.0 (0) | 89.3 (26.8) | 0 | 0 |
| `rowhouse_2_setback` (fence rings) | 275 (0) | 328 (51) | | | 59.9 (0.4) | 62.1 (1.7) | 0 | 0 |

  No plant stands under a canopy, on a porch or on steps on any house; the factories gain lawn
  between their wings and front hedge pieces, the rowhouses their rear gardens; kerbs now edge
  paving that stops under an eave (the grocery's surround) or a canopy.
- **The pack** (the live Kuopio pack, version unchanged, `BUILD-07` raises it): the rowhouses'
  sealed rear yards as solid rings (`footprint '#0' solid`), from the models session's measures:
  `rowhouse_1` and its setback the seven 0.15 m divider walls and the end wall; `rowhouse_2` and
  its setback the screens and fences on the three party lines (x -7.41, 0.09, 7.59, 0.1 m) and
  both ends and the back fence. Without them a flower can stand on a divider wall. The setbacks
  are committed (`71b72c9`, `7ff52ce`); the two base folders hold the user's uncommitted work and
  are left uncommitted with backups. `check` and the real editor: ready, the other checks equal.
- **The editor:** the hedge rows' and the yard preview's walls come from the document's mesh
  parts with the loaded bounds through the registry's own derivation (`yard_walls`,
  `document_mesh_parts`; the scripts pass `part_bounds()` and the live parts), and its kerb plan
  reads the yard's walls, as a placed building's.
- **Multi-part assets (item 3):** the farm, the mine and the power plant carry footprints since F2
  (4 of 4, 4 of 4 and 5 of 43 parts; the power plant's 38 boundary-wall parts keep their boxes,
  D8, which are their walls); a table test covers each shape: per-part outer rings and solids, a
  turned part, a box-only wall part as a solid.
- **Propose from mesh (item 4):** `metrum-asset footprint PART mesh`, a ring from `LOD0`'s ground
  band for a model without a sidecar ([agent tools](agent_tools.md#metrum-asset)); tested on an L
  of walls with a door gap (area within 6 m² of 150, the outer corners within a cell and a half,
  the same ring on every run).
- **Unchanged** (fresh, release): `SIM-02` (`compare sim02`, a control of `dev` `8662825e0`, as
  the recorded fingerprints predate it): all 56 day fingerprints equal (day 17: baseline 10k
  16295955639787643222, fiscal stress 10k 16254700242015485466, baseline 30k
  12500654902129686240, fiscal stress 30k 10977327869951258186), the determinism record clean on
  both; the test pack has no footprint, and plants are not simulation state. `metrum-asset check
  --json` of the Kuopio (24 assets), parking (2) and test (10) pack copies is equal between `dev`
  and the branch, and the Kuopio copy before and after the fence rings is equal (no paving, route
  or bay lies in the rear yards). The real editor's Validate & export agrees with the tool on all
  36 (the fenced Kuopio copy ready; the parking copy's `service_class` and the test pack's
  rejected spots block in `dev`'s equal tool check too).
- **Table tests:** a plant refused under a canopy and on a porch and allowed on lawn inside the
  box beyond the strip, and on a pillar; a hedge along a chamfer; a kerb running to the wall and
  not cut at the eave line; the multi-part shapes; the mesh proposal; the `yard-hedge` command and
  the `plants` and `edges` queries.
- **Cost:** per asset at registration (release, one worker, the fenced Kuopio copy) the walls take
  at most 12.5 µs (the power plant's 43 parts; 11.8 µs on `dev`) and 0.2 to 0.9 µs a footprint
  part; the door ways are unchanged. Nothing runs per tick: the plant test runs when a yard is
  planted, a hedge laid or the player brushes in a yard, the hedge plan once a building, the kerb
  plan when a site's edges are marked dirty. The round's benchmark
  (`benchmark_site_walls_and_lot_proofs`, C B B C three rounds): sites derive in 0.19 to 0.23 µs
  (`dev` 0.19 to 0.29), lot proofs 0.25 to 0.46 µs, level (+1 to 2%); the yard-plant test costs
  9 ns a sample on a box (`dev` 9 ns) and 24 ns on a footprint (the distance to the outer ring's
  edges; `dev` 9 ns on its box), O(ring points), so about 0.2 µs a plant. Timing level R (`PERF-07`
  30k 32× C B B C, the noisy branch row timed again): every component level (mean 3.868 against
  3.911 ms, p99 7.06 against 7.10, p99.9 8.65 against 8.13 within its tolerance, max unpreempted
  7.51 against 7.72); the machine was busy and all four rows miss the 8 ms acceptance, the control's
  as the branch's.
- **Gate:** `./run.sh --test` (debug test profile, after the isolated import): Rust 3643 passed,
  godot-main and godot-vehicle passed; clippy adds no warning in changed files.

## Lots and site layout

**As built, in the reference set (the Kuopio pack).** The rules a lot obeys are
[`zoning.md`](zoning.md)'s and the allocator's; this section records how the reference buildings
use them.

- **The zoning cell is 10 m** (`ZONE_CELL_M` in `assets/asset/validation.rs`, the editor's
  `EDITOR_LOT_CELL_M`, and `WorldConfig::zone_cell_m`, 10.0 in every constructor). A lot is
  `lot_width_cells` × `lot_depth_cells` cells, its front edge on the street.
- **Lot sizes in use:** kiosk 1 × 1; barber and salon 2 × 2; pharmacy 3 × 4 and grocery 4 × 5
  (their setback versions since `BUILD-07`); houses 2 × 3 (a back yard behind the 2 × 2 the draft
  gives), and the side-parking houses 2 × 2; rowhouses 4 × 2 (setback versions 4 × 3); machinery
  factory 5 × 4 and food factory 6 × 4 (setback versions; the 5 × 3 and 6 × 3 designs were removed
  in `BUILD-07`). The explicit (placed by the player) assets: grain farm 4 × 3, coal mine 5 × 5 and
  power plant 9 × 6 (5 × 4 and 9 × 5 before `BUILD-07` round A3).
- **An asset that changes its lot under the same id** (`BUILD-08`, the user, 2026-12-02) takes a
  saved building of the old lot through the missing-asset path, as a removed id does: the save
  loads with the building broken, the building's daily cleanup clears it, and its lot is free for the
  current candidates. A lot differs when its width or depth in cells differs from the building's
  saved lot. No save version or migration is involved; a building whose asset kept its lot is
  untouched. The check is one comparison against the registry entry the load and the cleanup
  already read (`placed_building_asset`), O(1) per building. A building on a parcel of the
  parcel system takes the same path (`PARCEL-08` round G3,
  [`parcels.md` 19.24](parcels.md#1924-as-built-round-g3)): it loads broken on its saved
  rectangle, its saved lot as the need, and the cleanup releases its parcel. Checks (fresh, 2026-12-02): the test
  `a_saved_building_whose_asset_changed_its_lot_is_cleared_by_the_days_cleanup` (fails on dev at the
  load); round A3's save of two coal mines and the power plant on the old lots, loaded with a copy of
  the current Kuopio pack (`metrum-game query ... buildings --at +26`): 3 buildings at load, none
  after the day (dev keeps all 3), no lot or pad left; `SIM-02` equal to the record (56 days the same).
- **The building stands at the back of its lot with a forecourt in front.** The draft starts it
  flush with the back edge and centred across (R2); the shops keep that, and an asphalt or
  concrete forecourt runs from the front wall to the street.
- **Parking stands inside the lot, reached by a marked setback drive** (`BUILD-07`, the user,
  2026-12-02: no parking or paving reached straight from the street). The houses' two places stand
  in front of the house at the head of a 5 m drive; the barber's and the salon's two at one end of
  their forecourt, turned to face the lot's side, the forecourt their aisle; the pharmacy's six
  nose to its shop front with an aisle on the street side; the grocery's car park of seventeen
  behind 10 m of lawn; the setback factories' in their yards; the coal mine's five nose to the
  office forecourt with an aisle off its truck exit drive; the power plant's eight inside its walls
  by the truck gate. Before `BUILD-07` these places stood on the street edge, opening straight onto
  it (a bay on the street edge needs no driveway,
  [anchor lots](traffic.md#anchor-lots-park-01)). [Setback parking](#setback-parking-build-07) records the layouts.
- **A 1 × 1 lot has no dock, driveway or parking.** The kiosk is delivered at the kerb: a truck
  stops at the kerb before the door and stands there ([kerb
  deliveries](traffic.md#kerb-deliveries-and-the-dock-queue-park-36-as-built), `PARK-36`).
- **Dock buildings have a freight gate**: a `freight` driveway at least 4 m wide on the street
  edge, and one `loading_bay` inside the lot reached through it ([freight
  yards](traffic.md#freight-yards-park-19-to-park-22)). In the reference set: the grocery (6 m
  gate, a bay backed into, `stand = "tail_in"`), the pharmacy (4 m), the food and machinery
  factories (6 m gates, bays backed into at their loading doors), the coal mine (separate 6 m
  `truck_in` and `truck_out` gates, a drive-through through the bunker's `tunnel` passage), the
  power plant (6 m `truck_gate`, coal tipped in the shed's lane) and the grain farm (4 m).
  A truck that finds the dock taken waits in line at the kerb before the gate (`PARK-36`).
- Houses have two places in front of the house and a 3.5 m car driveway with a 5 m marked drive;
  the 2 × 2 side-parking houses one place beside the house and a 3 m driveway and drive;
  rowhouses have neither.
- **Setback versions** (`BUILD-05`, the engine since round L1, the assets in L2): a separate asset
  one zoning cell deeper, its building, paving and yard moved back behind a lawn strip; the drive
  or walk across the lawn is a site surface marked `setback = true`, reaching the lot's front line
  and at least 0.75 m inside the pad's sides. It is not pad: it lies on an eased ramp to the road
  whose steepest grade placement holds within the setback cap
  ([earthworks](earthworks.md#13-lawn-setbacks-build-05)). A gate stays on the front line (the
  editor's "Move whole site" keeps it there); bays that face the street need an aisle behind them
  once set back.

### Parking lot paving

A building of service class `parking` that says `asphalt` in its site surfaces gets the lot's own
asphalt (`SiteSurfaceMaterial::LotAsphalt`, material class 4) in the game: the carriageway's stones
with frost cracks, sealed cracks, patches, oil and blown sand (`lot_asphalt.gdshaderinc`). Other
yards keep the asphalt of the sidewalks. The manifest is unchanged, and the asset editor's preview
still shows the plain asphalt.

## Setback parking (`BUILD-07`)

**The rule (the user, 2026-12-02, after play).** No parking place, dock or paving of a Kuopio asset
is reached straight from the street: what meets the lot's front line is a marked setback drive or
walk (`BUILD-05`, at least 3 m long), and the parking stands inside the yard, in front of a building
moved back, beside it or behind it. `metrum-asset check` reports it as `front: clear`
([agent tools](agent_tools.md)). The survey's recommendations were accepted (the user,
2026-12-02): the eight houses, the barber and the hair salon keep their lots and ids; the pharmacy
and the grocery move to a lot one cell deeper under new `_setback` ids, the old ids removed; the
two shipped factories are removed (their setback versions exist); the coal mine and the power plant
follow in a second round (A3); the kiosk, the grain farm and the two old rowhouses stay.

**Round A1 (2026-12-02, branch `build-07`, the Kuopio pack's version 0.3.0; for review).** Every
layout below is a `metrum-asset batch` on a copy of the player's pack, written to the live pack
only once `ready` in the tool and the real editor.

| Assets | Layout | Lot | Front |
| --- | --- | --- | --- |
| `house_1`-`house_4`, each level | the house and its paving 4 m back (back yard 6 m); the two places at the head of a 5 m marked drive, each on a proposed route; the pad's paving 0.75 m past the drive where the drive would lose its shoulder (six of eight) | 2 × 3, same ids | clear, pad 4 m back |
| `barber_1`, `hair_salon_1` | the forecourt ends 3 m short of the street; the two places at its far end from the door, turned to face the lot's side, the forecourt their aisle; a 3.5 m marked car drive (the salon's second place on a proposed route) | 2 × 2, same ids | clear, pad 3 m back |
| `pharmacy_1_setback` | the site 5 m back; the six places nose to the shop front, an aisle on the street side; the dock up the one 4 m freight drive, shared by cars | 3 × 4, replaces `pharmacy_1` | clear, pad 4 m back |
| `grocery_store_1_setback` | the whole site 5 m back, its 17 places and dock unchanged; the 6 m gate's drive marked | 4 × 5, replaces `grocery_store_1` | clear, pad 10 m back |
| `food_processing_factory_1`, `machinery_factory_1` | removed; their setback versions stay | - | - |

**The 2 × 2 side-parking houses** (the user, 2026-12-02): `house_1_left`, `house_1_right`,
`house_3_left`, `house_3_right`, `house_4_left`, `house_4_right` and each one's `_level_2` (concrete
paving and the low hedge, as the 2 × 3 level 2s), each pair an upgrade family of its own
(`kuopio_house_N_left`/`_right`), made from the 2 × 3 house with the same model.

- **The house is turned so its entrance faces its place** (the user's addition): a part yaw in the
  manifest, `metrum-asset part '#0' --yaw ±90 --carry main` (house 4, whose entrance already faces
  `+X`, 0° or 180°). The entrance anchor turns with the model onto the same door (`--carry`), the
  `BUILD-06` footprint ring is part-local and turns with the part, and the door way is derived
  from them: it leaves the door along the turned entrance's forward onto the side yard's paving.
- **Left and right** are seen from the street facing the lot (`CornerSide`: right is `+X`). The
  house stands against the other side with a **1.25 m margin**; its place, 2.5 × 5 m, nose in,
  0.25 m off the house's box, at the head of a 3 m wide marked drive 4 m long (the pad 4 m behind
  the front line, as the 2 × 3 houses). A yard of paving holds the place and reaches the right
  versions' doors; the left versions' doors stand further back, reached by a 1.5 m walk along the
  side yard; house 4's side entrance opens into the model's front (right) or back (left) notch,
  crossed by a 1.5 m walk from its steps.
- **Why 1.25 m.** Paving joins the level pad only 2 m inside the lot's sides
  (`lot_support_inset_m`), so on a 20 m lot a setback drive must end within 8 m of the centre
  line ("The strip lies beside the pad" otherwise). The turned houses' boxes are 14.08 (house 1),
  13.68 (house 3) and 10.7 m (house 4) across; with the place and a 3 m drive covering the car's
  1.8 m path, the margin may be at most 1.52, 1.92 and 4.9 m. 1.25 m sits in the user's range with
  room on houses 1 and 3. The drive keeps both 0.75 m shoulders on house 4; on houses 1 and 3 its
  outer edge meets the pad's limit (outer shoulder 0.00 and 0.07 m, the tool's warning: the cell
  over that edge blends paving with lawn), and house 1's drive stands 0.33 m inside its place, which
  takes a proposed route.
- **`house_2` does not fit.** Its gable entry's 3.24 m terrace stands in front of the entrance,
  so the turned box is 14.98 m across. With the place beside the terrace and the drive within 8 m
  of the centre line, the margin is at most 0.62 m (0.87 m with no gap to the box), and none with
  the drive's outer shoulder kept. No 2 × 2 `house_2` is made.

| 2 × 2 house | Part (x, z), yaw | Entrance | Place to door | Door to street |
| --- | --- | --- | --- | --- |
| `house_1_left` | (1.71, 0.65), -90° | (-3.50, -0.61), facing -x | 6.20 m | 12.44 m |
| `house_1_right` | (-1.71, 0.65), 90° | (3.50, 1.91), facing +x | 4.02 m | 9.92 m |
| `house_3_left` | (1.91, 0.65), -90° | (-2.83, -0.45), facing -x | 6.33 m | 12.55 m |
| `house_3_right` | (-1.91, 0.65), 90° | (2.83, 1.75), facing +x | 4.40 m | 10.35 m |
| `house_4_left` | (3.40, -0.22), -180° | (6.00, -4.94), facing -x | 15.83 m | 22.19 m |
| `house_4_right` | (-3.40, -0.22), 0° | (-6.00, 4.50), facing +x | 9.52 m | 12.75 m (a note: over twice the straight line) |

The level 2s walk within 0.27 m of their level 1s.

**Ways, old against new** (`tools/game.py compare asset-check A B --pair`, release tool, the
pack before and after): every place and dock accepted on every changed asset. The houses' places
take their proposed routes (`yours`) and walk 6.5 m to the street up the drive (2.5 m from the
street edge before), their walks to the door unchanged; their door ways lengthen by 4.1 m (house
1 7.75 to 11.84 m). The barber's and salon's places walk 9-11 m to the street (2.5 m) and
10.9/11.8 and 9.2/10.2 m to the door (13.2/11.4 and 11.3/9.7); the barber's door way 11.54 m
(11.37), the salon's 10.50 m. The pharmacy's door way 20.16 m (9.90), its places 12.6-20.0 m to
the street; the grocery's 41.17 m (20.75), its places 13.7-32.9 m to the street, their walks to the
door unchanged. The setback factories, the kiosk, the farm, the coal mine, the power plant and
the four rowhouses are equal.

**Slopes** (`tools/game.py compare place`, 108 cells a kind: climbs 0-26 %, level and 10 % across,
both sides; every kind):

| Kind | Before | After | Cells dev builds and the branch refuses |
| --- | --- | --- | --- |
| `house_1`-`house_3`, each level | 104, to 25 % | 60, to 14 % | 44, from 15 %: `SetbackRampTooSteep` |
| `house_4`, each level | 108, to 26 % | 60, to 14 % | 48, from 15 %: `SetbackRampTooSteep` |
| 2 × 2 houses 1 and 3 (against their 2 × 3 house) | 104, to 25 % | 56, to 13 % | 48, from 14 %: `SetbackRampTooSteep`, `SiteSupportTieInInvalid` |
| 2 × 2 house 4 (against `house_4`) | 108, to 26 % | 68, to 16 % | 40, from 17 % (the same reasons) |
| `barber_1`, `hair_salon_1` | 52, to 12 % | 64, to 15 % | none |
| `pharmacy_1` → `_setback` | 32, to 7 % | 48, to 11 % | none |
| `grocery_store_1` → `_setback` | 24, to 5 % | 76, to 18 % | none |
| `food_processing_factory_1` → `_setback` | 12, to 2 % | 48, to 11 % | none |
| `machinery_factory_1` → `_setback` | 24, to 5 % | 64, to 15 % | none |
| the other ten kinds | | equal | none |

The houses' 4 m drive holds their pad within the 12 % setback cap of the road at one point, where
the paving that met the street before held it only along the drive's straight ramp: they lose
their 15-25 % streets. Each further metre of drive adds about 3 %: on the same lot `house_1` moved
5, 6 or 7 m back builds to 18, 21 or 25 % (all dev's streets at 7 m, a 3 m back yard); a 2 × 2
house with a 6 or 7 m drive (its pad 4 or 3 m behind the front line, back yard 3.3 or 2.3 m) to 19
or 22 % (house 1) and 23 or 26 % (house 4). A row of three setback groceries on 12 % refuses the
middle one by the neighbour rule (`TERRAIN-83`; 4.8 m of street between 40 m lot centres): dev's
grocery never built past 5 %.

**The pack** (the player's Kuopio pack, version 0.2.0 to 0.3.0, written only once every asset was
ready in the tool and the editor, then `diff -r` equal to the checked copy): the fourteen new
folders are committed one by one (`pharmacy_1_setback`, `grocery_store_1_setback`, the twelve 2 × 2
houses); the edits of the eight houses, the barber and the salon, the four removed folders and
`pack.toml` lie in files holding the owner's uncommitted work and are left uncommitted for review,
with a backup of each beside the round. The new folders copy those folders' current models.

**Removed ids** go through the missing-asset path ([building allocator](building_allocator.md)):
a save built on the pack before, loaded with the pack after (`metrum-game query --at +26`), keeps
the four buildings until the day's cleanup clears them; their lots are free again and their
setback versions are candidates where they fit; `house_1` and `barber_1` keep their buildings and
take the new layouts. The models' ledgers (`model_sources/`) of the removed ids stay: the setback
copies read them with `--sidecar`.

**Checks** (fresh, release `metrum-asset`): all 34 assets `ready`, `round-trip` byte identical;
every changed or new one `front: clear`. The real asset editor (`tools/game.py editor validate` and
`export`, headless, isolated profile, a copy) opens the 24 changed and new assets with the tool's
issues and warnings word for word (the pharmacy's and grocery's `PARK-37` corner notes, house 4
right's "a walk may be missing" note) and exports each byte-identical; `editor thumbnail` gave
each its own thumbnail (the capture byte-identical to the frame's encoding). The hillside fixture
`hillside-kinds.json` mirrors the pack's `house_1`, `barber_1` and the two shop setback versions and
drops the two factories (`tools/game.py packs mirror`); the tests that named the removed ids use the
setback versions.

**Stills** (`tools/game.py stills shoot`, one build, the dev pack and the branch pack as two sides
with the dev side's replaced ids renamed back to their predecessors; flat and 8 %, street and
oblique, every lot of the four groups; `$ARTIFACTS/stills/b07`): dev beside the branch per group.

**`SIM-02`:** `tools/game.py compare sim02 --base recorded --branch gt` (release library test
binary of the branch): all 56 day fingerprints equal to dev's record (`e16e6df69`). They do not
move: the envelope cities are built from the repository's test and bootstrap packs, which hold no
Kuopio asset, and no runtime code changed; the hillside fixture's mirror is read only by tests and
`metrum-game`'s `test` pack.

**Gates** (fresh): debug `cargo test --lib` 3635 passed; `./run.sh --test` through a `tools/game.py
chain` `gate` step (the isolated import, the gate and timing locks): rust, godot-main and
godot-vehicle passed in 7 min. Clippy adds no warning in changed code. No runtime code changed, so
no timing. The editor settings file kept its modification time through every run.

**Round A2, the plain ids (2026-12-02, branch `build-07-ids`; for review).** The user: "refactor
the asset ids to be without _setback". The shipped designs are gone (A1 removed four, the owner
deleted the old `rowhouse_1` and `rowhouse_2`), so each setback version takes its plain id:
`grocery_store_1`, `pharmacy_1`, `food_processing_factory_1`, `machinery_factory_1`, `rowhouse_1`
and `rowhouse_2` (each was `<id>_setback`). Per asset the folder moves to `assets/<id>/` and the
`asset_id` line changes; no other file or field in the pack named the old ids (no `asset_set`), and
the models' ledgers already lie at `model_sources/<id>.json`, so the setback designs now find them
without `--sidecar`. Every other file is byte-identical to before (a SHA-256 list per file,
`asset.toml` without its first line), the owner's uncommitted edits in the two rowhouses (display
names, moved parts, entrance and paving) included. Display names are unchanged: the four other
assets still read "… Setback".

- **Checks** (fresh, release `metrum-asset` and the real editor, on a copy, then the live pack):
  all 32 assets `ready`; each renamed asset's `check --json` equal to before apart from its id,
  `round-trip` byte-identical; `compare asset-check` ways (doors, places, docks, walks) equal for
  all 32 with the six paired; the editor's Validate & export of the six byte-identical with the
  tool's issues and warnings word for word. After the write the live pack equals the checked copy
  (`diff -r`) and gives the same `check` for every asset.
- **The pack's history:** one commit per asset moving the committed files and changing the id line,
  built from the commit's own blobs so the owner's working-tree edits stay unstaged; the commit
  replaces the old designs' committed files at the plain paths, which the working tree had already
  deleted. Version stays 0.3.0 (A1's uncommitted bump, the day's one breaking change).
- **Saves** (`metrum-game`): a street of the six old ids built on the pack before, loaded with the
  pack after, keeps the six buildings with their old ids until the day's cleanup (`query --at +26`),
  which clears them through the missing-asset path ([building allocator](building_allocator.md));
  their lots come back free with the renamed assets as candidates.
- **Fixtures:** `hillside-kinds.json` drops the removed `rowhouse_1` design and renames the pharmacy
  and grocery entries; `hillside-setback-kinds.json` renames the factories and rowhouses
  (`tools/game.py packs mirror --rename`, which keeps an entry's text and bounds: these entries
  predate the pack's `BUILD-06` footprints, so a full re-mirror would change the tests' geometry).
  The round L1 test versions (`_setback3`, `_setback5`) keep their ids. The neighbour tests'
  mixed row takes the setback-design `rowhouse_1`.
- **Gates** (fresh): debug `cargo test --lib` 3635 passed (one walker-view name fixed and rerun);
  `./run.sh --test` through a `tools/game.py chain` `gate` step: rust, godot-main and godot-vehicle
  passed; clippy adds no warning in changed code. No runtime code changed: no timing, no
  `SIM-02` run (the envelope cities hold no Kuopio asset).

**Round A3, the coal mine and the power plant (2026-12-02, branch `build-07-a3`; for review).** The
two explicit assets, each one cell deeper under its plain id (the user: no `_setback` ids; a new
version replaces the old in place, even where the lot grows). Batch files: `$ARTIFACTS/edits/`.

| Asset | Layout | Lot | Front |
| --- | --- | --- | --- |
| `coal_mine_1` | the whole site 5 m back (10 m of lawn); the five staff places stay nose to the office forecourt, with a 6 m aisle on the street side running 3 m past the last place, off the `truck_out` drive; `truck_in` 2.5 m east so its drive keeps both shoulders; both 6 m truck drives marked, the truck loop's two legs carried to them (the `truck_in` leg's front raised inside the pad's hull, so no lawn lies between the leg and its drive) | 5 × 5 (5 × 4) | clear, pad 4 m back |
| `power_plant_1` | the walled site 5 m back (10 m of lawn); the truck gate's 6 m drive marked; the eight staff places inside the front wall east of the gate, nose to the wall, the yard their aisle; the car pocket outside the wall becomes lawn; the 5 m wall run beside the office (`tiilimuuri_run_5m_lod0.glb 3`) removed with its three colour overrides, a 4.5 m staff opening from the yard onto the office forecourt (the office's only door faces the street, outside the wall) | 9 × 6 (9 × 5) | clear, pad 10 m back |

- **Ways, old against new** (`tools/game.py compare asset-check A B`): every place and the dock
  accepted on both (`auto` routes; before, `street` places). The coal mine's places walk 5.76-13.35 m
  to the door as before and 13.2-20.1 m to the street up the exit drive (2.5 m); its door way 25.03 m
  over the exit drive (7.80 m). The power plant's places walk 32.0-48.5 m to the door through the
  staff opening (9.5-27.0 m outside the wall before) and 14.7-31.1 m to the street through the truck
  gate; its door way 62.41 m through the opening, the yard and the gate (3.66 m), more than twice the
  straight line (13.66 m), so the check adds "a walk may be missing". A marked walk from the
  forecourt to the street would shorten it but cost the street grade (below). The other 30 assets'
  ways are equal.
- **Slopes** (`tools/game.py compare place`, 108 cells, climbs 0-26 %, level and 10 % across, both
  sides): the coal mine 20 cells to 4 % → 24 to 5 % (its two drives, 22.8 m apart, hold the pad near
  the road at two places: within the 12 % cap the street may fall about 4.6 % along the frontage);
  the power plant 4 cells, flat only → 36 to 8 % (with a 1.5 m marked walk at the office door too:
  16 to 3 %). No cell dev builds is refused. A row of three plants on the 4 % and 8 % streets refuses
  the middle one by the neighbour rule (`TERRAIN-83`; 3.3 and 6.9 m between pads, 90 m lots), as the
  setback grocery's row on 12 %.
- **A save with the old buildings** (`metrum-game scene` on the pack before: two coal mines and the
  plant, loaded with the pack after, `query buildings|ways`, `--at +26`): no refusal and no
  missing-asset path. Each placed building keeps its saved lot (40 or 50 m deep) and is kept through
  the day's cleanup, but takes the new layout centred on that lot, so the layout reaches 5 m past the
  saved lot at the front and at the back: the coal mine's door way runs down its drive to the road's
  centre line, and the setback ramps are laid from the pad to the saved front line. Recorded as
  `BUILD-08`; since `BUILD-08` such a building takes the missing-asset path
  ([lots](#lots-and-site-layout)).
- **Tool:** `metrum-asset remove-override PART [--scheme ID]`, the Colour schemes panel's Remove
  override: a part deleted while overrides name it no longer exports, in the editor as in the tool.
- **Checks** (fresh, release `metrum-asset` and the real editor, on a copy, then the live pack): all
  32 assets `ready`, `round-trip` byte-identical; both `front: clear`; the editor's Validate & export
  of both with the tool's issues and warnings word for word (the coal mine's `ZONE-23` note on
  `truck_in`, now 2.8 m from the lot's side; the plant's door-way note), each export byte-identical;
  `editor thumbnail` gave each a new thumbnail. `hillside-kinds.json` mirrors both again (`tools/game.py
  packs mirror`); the hillside kinds test expects the plant to 8 %, the neighbour rows its middle
  lot refused on 4 and 8 %.
- **The pack:** the live pack equalled the round's starting copy before the write and the checked
  copy after (`diff -r`). The two thumbnails are committed one by one; both `asset.toml` files also
  hold the owner's uncommitted edits (the `BUILD-06` footprint rings, the coal loop's and the
  passage's tweaks), so they are left uncommitted for review, the rings unchanged.
- **Stills** (`tools/game.py stills shoot`, one build, the pack before and after as two sides;
  flat and 8 %, street and oblique, and the old save under each pack; `$ARTIFACTS/stills/a3`).
- **Gates** (fresh): debug `cargo test --lib` 3641 passed and the neighbour rows' new expectation
  (rerun alone); `./run.sh --test` through a `tools/game.py chain` `gate` step: rust, godot-main and
  godot-vehicle passed on the first run; clippy adds no warning in changed code. No runtime code
  changed: no timing, no `SIM-02` run.

**Test fixtures since `TOOLS-57` (round TP1).** The hillside mirrors and `packs mirror` the
records above name are gone: the hillside tests and `metrum-game`'s `test` packs read the frozen
test pack `kuopio-test`, frozen from the live pack after A3 ([agent
tools](agent_tools.md#frozen-test-pack-tools-57)), with the `BUILD-06` footprints the mirrors
lacked. An asset round no longer touches repository fixtures; a live change reaches the tests
only through a refresh, its own round on the user's word.

## Life inside

What moves inside a building is only seen, never simulated: nobody of the city is meant. It is drawn
from near alone, by a script that asks `get_buildings_near` twice a second for the finished buildings of
its assets round the camera, with the drawn pose of their first mesh.

- **Gym** (`gym_people.gd`): people walk on the three treadmills, up to three after work and none in the
  small hours. Who and where goes by the building's key and the shown hour, so they are the same on
  coming back within the hour. They are the people from near (`walker_figure.gd`), gone from 90 m on.

- **Kiosk** (`kiosk_people.gd`) opens at 07:00 on weekdays, 08:00 Saturday and 09:00 Sunday
  (Day 1 is Monday). At 21:00 the blind comes down, the boards come in and the room goes dark.
  Within 70 m the keeper and up to two customers use the same figures as the gym. The key and
  shown hour choose the customers. Teletext turns every 15 seconds. The usual building batches
  draw the glazed tiers from `tools/kiosk.py` with the lot's wall colour. The bench and bin
  belong to the outside set alone.

## Catalogue

**The reference set: the Kuopio pack**, the owner's own pack of Finnish buildings from the models
repository (CC BY 4.0), not shipped in this repository. Twenty assets, read from their
`asset.toml` files and ledger entries on 2026-11-23. "Ledger" names the models commit the files
were copied from; the three multi-model assets have no ledger entry (a ledger entry holds one
sidecar). All ledger sidecars are version 1 on that date.

| Asset id (`building.…`) | Source model(s) | Use (economy profile) | Lot | Colour schemes (default first) | Notable facts |
| --- | --- | --- | --- | --- | --- |
| `commercial.kiosk_1` | `lippakioski_corner_glazed` | grocery kiosk (`grocery_kiosk`) | 1 × 1 | ochre, cream, green, red boards | no parking or dock: kerb deliveries; lot-wide paving; ledger `dc0fd03` |
| `commercial.barber_1` | `parturi_brick_pyramid` | barber (`personal_service_small`) | 2 × 2 | yellow, brown, red, white brick | drafted by the tool; lobby slab in the entrance recess; sign PARTURI; ledger `dc0fd03` |
| `commercial.hair_salon_1` | `kampaamo_tile_corner` | hair salon (`personal_service_small`) | 2 × 2 | teal, blue, brown, rose tile | a corner shop on a mid-block lot (`ZONE-15`); shop-door slab; ledger `db65c64` (the corner recess stays unfloored by the owner's decision; the pack's paving is its floor) |
| `commercial.pharmacy_1` (the setback design since `BUILD-07`: `pharmacy_1_setback` in round A1, its id since round A2) | `liikekeskus_pharmacy` | pharmacy (`health_essentials_small`) | 3 × 4 (3 × 3) | grey, beige, brown, red stone | part moved −0.09 m in `x` for the 9 cm pivot move; 6 places, dock; ledger `dc0fd03` |
| `commercial.grocery_store_1` (the setback design since `BUILD-07`: `grocery_store_1_setback` in round A1, its id since round A2) | `lahikauppa_corner` | grocery (`grocery_basic`) | 4 × 5 (4 × 4) | red, brown, grey, yellow brick | 45° corner door; part moved −0.09 m in `z`; lobby slab; 17 places, backed-into dock; ledger `dc0fd03` |
| `industrial.food_processing_factory_1` (the 10 m setback design, `BUILD-05` round L3, since `BUILD-07`; the 6 × 3 design removed) | `tehdas_brick_gable` | food processing (`food_processor_basic`) | 6 × 4 (6 × 3) | red, brown, grey, yellow brick | eight doors; `forecourt` passage; backed-into dock at the loading door; the only `--check` failure: `entrance/main` 1.30 m from the `front` door |
| `industrial.machinery_factory_1` (the 10 m setback design, `BUILD-05` round L2, since `BUILD-07`; the 5 × 3 design removed) | `konepaja_element_monitors` | machinery (`machinery_factory_basic`) | 5 × 4 (5 × 3) | grey, beige, red aggregate | raised main entrance, threshold 0.1562 m on its landing; `forecourt` passage; backed-into dock; ledger `dc0fd03` |
| `residential.house_1`, `_level_2` | `rintamamiestalo_balcony` | detached house, 1 household, 80 m² | 2 × 3 | red, blue, green, white, yellow | front and back doors at 0.70 m (raised floor), a balcony door; level 2 is the same model placed further forward |
| `residential.house_2`, `_level_2` | `rintamamiestalo_gable_entry` | detached house, 1 household, 80 m² | 2 × 3 | red, blue, green, white, yellow | gable entrance; balcony door at 3.9 m |
| `residential.house_3`, `_level_2` | `rintamamiestalo_porch` | detached house, 1 household, 80 m² | 2 × 3 | red, blue, green, white, yellow | the sidecar's worked example |
| `residential.house_4`, `_level_2` | `rintamamiestalo_side_entry` | detached house, 1 household, 80 m² | 2 × 3 | red, blue, green, white, yellow | side entrance facing `+X` |
| `residential.house_1_left`, `_right`, `house_3_left`, `_right`, `house_4_left`, `_right`, each with `_level_2` (`BUILD-07`) | the house's model, turned | detached house, 1 household, 80 m² | 2 × 2 | as the house | one place beside the house, the entrance turned to face it ([setback parking](#setback-parking-build-07)) |
| `residential.rowhouse_1` (the 10 m setback design, `BUILD-05` round L2, since `BUILD-07`; the 4 × 2 design removed by the owner) | `rivitalo_two_storey` | terrace, 6 households, 80 m² | 4 × 3 (4 × 2) | yellow, brown, green, red, white | 18 doors (unit, back and store doors at 0.35 m); its part is named after the other terrace's file |
| `residential.rowhouse_2` (the 10 m setback design, `BUILD-05` round L2, since `BUILD-07`; the 4 × 2 design removed by the owner) | `rivitalo_brick_gable` | terrace, 4 households, 100 m² (hand value; R5 gives 90) | 4 × 3 (4 × 2) | brown, green, grey, ochre, red | balcony doors at 3.4375 m |
| `agricultural.grain_farm_1` (explicit) | `rintamamiestalo_porch`, `navetta_board_gable`, `viljakuivuri_tower`, `konehalli_open_bays` | grain farm (`grain_farm_basic`) | 4 × 3 | red, grey, yellow ochre | four parts turned on the yard; farmyard surface; dock |
| `industrial.coal_mine_1` (explicit) | `kaivoskonttori_brick`, `hiilisiilo_drive_through`, `kaivostorni_concrete`, `nostokonehuone_brick` | coal mine (`coal_mine_basic`) | 5 × 5 (5 × 4 before `BUILD-07` A3) | red, yellow, brown brick | drive-through dock through the bunker's `tunnel` (part turned 180°) |
| `power.power_plant_1` (explicit) | `voimalaitos_brick_hall`, `savupiippu_brick_round`, `hiilenvastaanotto_brick_shed`, `voimalan_konttori_brick`, `muuntajakentta_walled`, six `tiilimuuri_*` wall pieces | power plant (`power_plant_basic`, service `power`) | 9 × 6 (9 × 5 before `BUILD-07` A3) | red, yellow, brown brick | 42 parts, the wall pieces placed 37 times round the lot (one run removed for the staff opening, `BUILD-07` A3); `truck_lane` and `under_gallery` passages |

## Open items

- **`BUILD-02`, planned, later:** the game uses `floor_y_m` and `storey` ([What the game
  reads](#what-the-game-reads)). Not started; nothing reads them.
- **The regenerated version 4 models** are not in the reference pack yet. At the swap every
  ledger entry is rewritten from its version 4 sidecar; before that, `--check` with a version 4
  sidecar against a version 1 ledger gives one information line, not a stale line
  ([`asset_editor.md`](asset_editor.md#draft-command)).
- **`ZONE-15`, corner lots:** the kiosk, the salon and the grocery are corner models
  (`*_corner*`) placed on ordinary lots, their corner door facing the street side.
- **`PARK-32`, both-sides lot access:** a car or truck cannot turn left into or out of a lot; it
  drives on to turn round. It decides how parking and gates sit on a lot only once built.
- **The food factory's entrance anchor** stands 1.30 m from its `front` door, the one acceptance
  failure of the reference set: 1.26 m outside the footprint, where nothing in the model stands
  (the sidecar's front door is at (6.5, 0, 9.0) facing +Z, in a lobby recess under a canopy with
  nothing at ground level). `BUILD-06` F2 aligns the anchor.
- **Door recesses at grade** all stand on slabs since the models of 2026-11-23 (every pack asset
  takes them; the five doors where ground showed in the reveal are closed). One line of ground
  remains along the food factory's main facade: the pack's yard edge falls short of the wall
  there, the owner's to move.
- **Thumbnails**: the barber's, salon's and kiosk's are the tool's own; the other updated assets
  keep the owner's captures, with tool-made candidates saved.
- **Walkable surfaces** (stairs, ramps) are not in any data; later, after `BUILD-02`.
