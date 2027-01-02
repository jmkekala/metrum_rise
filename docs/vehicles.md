# Metrum Rise - Vehicles

This document owns vehicles as things: their models, sizes, lamps and glass, how they are
declared in packs, and how they are loaded and drawn. It holds the **model contract** that the
models repository builds to.

It does not own:

- how vehicles move: car following, junctions, lane changes, render smoothing, parking, parked
  cars and freight yards; see [`traffic.md`](traffic.md)
- attach and detach at buildings and the off-lane ground support solve; see
  [`entrance_and_exit.md`](entrance_and_exit.md)
- the pack format, the asset editor and the draft command in general; see
  [`asset_editor.md`](asset_editor.md)
- dated GPU measurement records of the car meshes (`RENDER-46`, `RENDER-48`); see
  [`terrain.md`](terrain.md#one-body-surface-per-car-mesh-street-lights-left-in-their-cells-render-46-2026-11-13)

Every section says whether it describes the game **as built** or work that is **planned**, with
its roadmap row. The owner accepted the plan on 2026-11-21.

| Topic | State | Row |
| --- | --- | --- |
| Model contract and pilot pair | as built; the pilot pair is the game's traffic | `TOOLS-41` |
| `[vehicle]` assets in packs, vehicle drafts | as built | `TOOLS-41` |
| Bundled `vehicles` pack, removal of the placeholder cars | as built | `TOOLS-42` |
| Vehicle renderer: catalogue, shader, tiers (stage 1a) | as built | `RENDER-65` |
| Brake lights, indicators, reverse lamp, steered and rolling wheels (stage 1b) | as built | `RENDER-66` |
| Low and high beam, hazard lights, later lamps, glass features | planned | `RENDER-67` |
| Lane length by body class | as built | `TRAFFIC-38` |
| Truck and trailer in its lane | as built; `logs` and `peat` go by it | `TRAFFIC-50` |
| Dolly and trailer drawn behind the truck | as built, with the bundled timber and peat models | `RENDER-101` |
| Waiting position at junctions | planned | `TRAFFIC-39` |
| Night lamps (glows, beams, the headlight pool) | as built, from the sidecar lenses | `RENDER-26` |

## Model contract (`TOOLS-41`)

**As built: the pilot pair is built to it in the models repository ([Pilot pair](#pilot-pair)) and
drawn by the game ([renderer](#as-built-renderer-render-65)).** This is the authoritative copy; the models repository's own
`CLAUDE.md`, section "Vehicles", states the same contract for its builders. The game
turns the wheels, lights the lamps and paints the body itself, per vehicle, from ids stored in
the mesh: **no rig, no animation, no separate wheel files; one mesh and one material per tier.**
Lamp and glass groups the game does not use yet are still required, so that no model is
reworked later.

### Body classes

A model belongs to one body class and must fit that class's box. The game parks and queues
every vehicle of a class as the same box, so adding or removing models never changes simulation
results.

| Class | Box, length × width × height (m) | Why |
| --- | --- | --- |
| `car` | 4.50 × 1.80 × 1.95 | the car lot proof body, 1.8 × 4.5 m, clear height 2.0 m |
| `van` | 6.00 × 2.10 × 2.70 | a large panel van; uses freight gates and docks |
| `truck` | 8.00 × 2.55 × 3.80 | the freight lot proof body, 2.6 × 8.0 m, clear height 4.0 m |
| `bus` | 12.00 × 2.55 × 3.20 | a 12 m city bus (not ordered yet) |
| `timber_truck` | 10.00 × 2.55 × 4.20 | leads a timber train |
| `timber_dolly` | 4.80 × 2.55 × 1.50 | the front bogie and drawbar of a timber or peat trailer |
| `timber_trailer` | 12.90 × 2.55 × 4.20 | the trailer's body, pinned on its dolly |
| `peat_truck` | 10.00 × 2.55 × 4.20 | leads a peat train |
| `peat_trailer` | 12.90 × 2.55 × 4.20 | the trailer's body, pinned on its dolly |
| `tractor` | 5.85 × 3.65 × 3.35 | wider than a lane: field and yard only |
| `harvester_wagon` | 9.15 × 4.05 × 4.50 | a tractor's peat harvester wagon, field and yard only |
| `wheel_loader` | 9.05 × 3.45 × 3.45 | yard only |
| `harvester` | 7.48 × 2.90 × 3.90 | fells and cuts to length: forest and yard only (`ECON-82`) |
| `forwarder` | 9.98 × 2.90 × 3.91 | carries the logs to the landing: forest and yard only (`ECON-82`) |

- Width is without mirrors. Mirrors may add 0.12 m a side on a car and 0.25 m on the others.
  Nothing but the mirrors reaches past the width: the validator takes vertices outside it, above
  the lowest wheel centre and in the front half, for mirrors.
- The box applies to every tier as exported, wheels straight ahead. A steered wheel may leave it.
- Sizes are targets within ±0.05 m. A dimension whose target equals a class limit has the
  tolerance -0.05 to 0, so it is built slightly under: the pilot estate is 4.48 m long and the
  pilot truck 2.53 m wide, nominal.

**The last ten, as built (`TOOLS-72`, the forest machines `ECON-82`):** they are read, drafted and checked; the bundled pack holds
the three timber units and the two peat units. A timber or peat truck draws a truck and trailer's agent with its towed units behind it
([below](#as-built-the-drawn-train-render-101)). It holds the two forest machines too, drawn standing in a
forest area's newest cut ([forest machines](#forest-machines-econ-82)); nothing draws or simulates the others. One table, `CLASS_RULES` in
`rust/sim/src/assets/asset/vehicle.rs`, drives the sidecar reader and the pack check; the first four
classes keep their rules.

| Class | `coupling` | `cargo` | `doors`, just these | Lamp groups required | `seats` |
| --- | --- | --- | --- | --- | --- |
| `timber_truck` | `tow` | a box, `door` `null` | both front | as `truck` | 1 or more |
| `timber_dolly` | `eye`, `tow` | `null` | none | 15 | 0 |
| `timber_trailer` | `eye` | a box, `door` `null` | none | 3 (or 1 and 2), 4, 5, 15 | 0 |
| `peat_truck` | `tow` | a box, `door` `rear` | both front, rear cargo | as `truck` | 1 or more |
| `peat_trailer` | `eye` | a box, `door` `rear` | rear cargo | as `timber_trailer` | 0 |
| `tractor` | `tow` | `null` | both front | as every vehicle | 1 or more |
| `harvester_wagon` | `eye` | `null` | none | 3 (or 1 and 2), 4, 5 | 0 |
| `wheel_loader` | `null` | `null` | left front | as every vehicle | 1 or more |
| `harvester` | `null` | `null` | left front | as every vehicle | 1 or more |
| `forwarder` | `null` | a box, `door` `null` | left front | as every vehicle | 1 or more |

The same table states each class's moving parts, the sidecar's `joints` (version 5); no other class
has any. The crane's parts carry nothing.

| Class | Parts, in list order | What they carry |
| --- | --- | --- |
| `wheel_loader` | 10 front frame, 11 lifting arms, 12 bucket | any wheel parts |
| `harvester` | 15 rear frame, 16 crane post, 17 and 18 its booms, 19 the harvester head | 15 just wheels 5 to 8 |
| `forwarder` | 15 rear frame, 16 crane post, 17 and 18 its booms, 19 the grapple | 15 just wheels 5 to 8 and the load, 9 |

Like the wheels, the parts exist on LOD0 and LOD1 alone; from LOD2 on all but a load is body.

### Fleet

| Model | Class | Length × width × height (m) | Wheelbase | Wheel radius | Suggested share in class | Order |
| --- | --- | --- | --- | --- | --- | --- |
| Compact estate | car | 4.50 × 1.80 × 1.47 | 2.65 | 0.32 | 25 % | pilot |
| Compact hatchback | car | 4.30 × 1.79 × 1.46 | 2.62 | 0.32 | 20 % | fleet |
| Small hatchback | car | 4.00 × 1.74 × 1.48 | 2.55 | 0.30 | 15 % | fleet |
| Sedan | car | 4.50 × 1.78 × 1.44 | 2.68 | 0.32 | 10 % | fleet |
| Compact SUV | car | 4.40 × 1.80 × 1.62 | 2.65 | 0.34 | 20 % | fleet |
| Mid SUV | car | 4.50 × 1.80 × 1.68 | 2.69 | 0.36 | 5 % | fleet |
| Small van | car | 4.45 × 1.80 × 1.83 | 2.75 | 0.32 | 5 % | fleet |
| Large panel van | van | 5.95 × 2.05 × 2.60 | 3.66 | 0.35 | 100 % | fleet |
| Hearse | van | 5.80 × 1.90 × 1.88 | 3.80 | 0.34 | hearses only | `ECON-74` |
| Rigid box truck, two axles | truck | 7.90 × 2.55 × 3.70 | 4.50 | 0.52 | 100 % | pilot |

The pilot pair proves the contract. The seven fleet models are ordered together, and only after
the pilot pair has been seen in the engine (the owner, 2026-11-21). The
pilot estate: five doors, roof rails, track 1.54 m. The pilot truck: cab over engine, twin rear
wheels, box body with a rear roller door, under-run bars, front track 2.05 m. No real makes.
Later, not ordered: a city bus, emergency and service vehicles, trailers.

### Frame

- Blender `Z` up, front toward `-Y`. Exported glTF: `+Y` up, nose at `+Z`; in that frame `+X` is
  the driver's left.
- Origin on the ground at the centre of the body's plan box (length × width without mirrors).
  One origin for all tiers. The simulation's lane position and a parking bay's centre are both
  the body centre.
- Tyres touch `y = 0` exactly; nothing is below it, on any tier.
- Symmetric about `x = 0`: wheel and lens pairs mirror within 1 mm. A lens of `reverse` (6),
  `fog_rear` (11), `plate` (12), `beacon` (13) or `sign` (14) may stand alone off the centre
  line; a car's high-mounted brake lamp is one lens on the centre line. The sidecar has no field
  for any other asymmetry.
- "Left" and "right" always mean the driver's. The sidecar names every side, so the game never
  infers one from a sign.

### Wheels

- In the source file each wheel is its own object with its origin at the wheel centre. At export
  everything is joined into one mesh.
- A wheel is a closed solid (tyre, rim face, inner face), so a turned wheel shows no hole. A
  truck's twin rear wheels are one part a side, and their axle says `twin: true`.
- Parts are numbered in sidecar order: front axle first, left before right.
- The arch is a dark recess. Every wheel straight ahead, and every front wheel turned 35 degrees
  either way about the vertical axis through its centre, keeps 10 mm from every body triangle.
- The game spins a wheel about the model `X` axis and steers it about `Y`, both through the
  wheel centre stated in the sidecar. Signs, the same in the models repository's tooling: a
  positive steer angle turns the wheel's nose toward `+X` (the driver's left, a left turn), a
  right-handed rotation about `+Y`; a positive spin rolls the wheel forward (the top of the tyre
  moves toward `+Z`), a right-handed rotation about `+X`.
- No brake discs, suspension or tread geometry. At most 8 wheel parts.

### Vertex ids

Every tier of every vehicle, pilot and fleet, carries its ids in one attribute: glTF `COLOR_0`
as a **normalised `UNSIGNED_BYTE` `VEC4`**. There is no float form and no second attribute.

| Channel | Meaning | Byte value |
| --- | --- | --- |
| R | part | `0` body; `1` front left wheel, `2` front right, `3` rear left, `4` rear right (up to `8`, in sidecar order); `9` the `load` of a timber truck or trailer or a forwarder, on every tier, and `10` a wheel loader's front frame; in a driven close-up instead `9` and `10` rear doors, `11` the stretcher, `12` to `17` [disc brushes](#street-sweeper), `18` and `19` [back doors or a lorry's right one](#getting-in), `20` the driver, `21` a [shutter](#loading-goods), `22` to `24` a [garbage truck's](#garbage-truck) tailgate, lifter and packer, `25` [the driver's door](#getting-in) |
| G | surface | `0` plain; `1..16` a lamp; `32..47` glass; other values unused |
| B | paint | `255` on painted body panels, `0` elsewhere (glass, tyres, trim, lamps, plates) |
| A | unused | `255` |

- The three corners of every triangle carry identical values, R, G and B alike: ids never blend
  and paint never fades across a panel edge.
- A lamp or glass face is body: R = 0 and B = 0 wherever G is not 0. A harvester's and a forwarder's
  rear lamps sit on the rear frame and have R = 15.
- B is 0 or 255 at every vertex.
- A face is a lamp, or glass, or neither, so one channel holds both ranges.

How the bytes are produced (models side, tested 2026-11-21 with the Blender 5.3.0 exporter):

- Author a **linear float** colour attribute on the **face-corner** domain. A byte colour
  attribute in Blender is sRGB-encoded and bends the ids.
- The exporter writes `COLOR_0` as normalised `UNSIGNED_SHORT`. The models build converts it to
  normalised `UNSIGNED_BYTE` without loss and refuses any value more than 1e-3 off a whole byte.
- The exporter splits vertices where ids differ: no extra vertices on a surface of one id, up to
  33 to 48 % more on a mesh with an id per triangle.
- Draco and meshopt compression stay off.
- Blender's own importer is lossy for `COLOR_0`, so the validator reads the GLB accessors
  directly, never a re-import.

`COLOR_0` was chosen knowingly: standard glTF viewers multiply it into the base colour and show
these files dark. A custom attribute (`_METRUM_IDS`) was tried on the pilot and dropped from the
contract: Godot's stock glTF importer discards it. What the game does with the bytes, and what
was and was not tested there, is under
[the renderer's id decode](#as-built-renderer-render-65).

### Lamps

A lamp is ordinary faces of the mesh (a lens quad or a few triangles) with a lamp id in G. The
lens is painted unlit in the albedo and lit, in its own colour, in the emission texture. The
model has no glow, halo or beam geometry; the game adds those.

| Id | Group | Colour | Where | Lit by the game when |
| --- | --- | --- | --- | --- |
| 1 | `tail` | red | rear, both sides | lights on (night) |
| 2 | `brake` | red | rear, both sides, and a car's high-mounted lamp | braking |
| 3 | `tail_brake` | red | a rear lens that is both | dim at night, bright when braking |
| 4 | `indicator_left` | amber | front, rear and side repeater, left | blinking |
| 5 | `indicator_right` | amber | the same, right | blinking |
| 6 | `reverse` | white | rear | reversing |
| 7 | `low_beam` | white | front, both sides | lights on (night) |
| 8 | `high_beam` | white | front, both sides | high beam |
| 9 | `daytime` | white | front, both sides | driving by day; dim as position lamps at night |
| 10 | `fog_front` | white | optional | reserved |
| 11 | `fog_rear` | red | optional | reserved |
| 12 | `plate` | white | rear plate lamp, optional | reserved |
| 13 | `beacon` | blue (emergency), amber (maintenance) | roof, a left and a right lens, none across the centre line | left and right flash in turn on an ambulance on a call, the player's or the city's |
| 14 | `sign` | not defined yet | taxi sign, bus destination board | reserved |
| 15 | `marker` | amber, white, red | truck and bus outline lamps | reserved |
| 16 | `work` | white | the cab roof of a tractor, wheel loader, harvester or forwarder, front and rear; refused on every other class | reserved |

- Every vehicle but a towed one ([Body classes](#body-classes)) has 3 (or 1 and 2), 4, 5, 6, 7, 8
  and 9. A car also has 2 on its high-mounted
  lamp, on the centre line, which is a lamp face and not glass. A truck also has 15.
- Low beam, high beam and daytime are separate faces even inside one headlamp.
- A lens is one connected group of faces of the same id, measured from LOD0. The sidecar lists
  each lens with its lit colour: `white`, `amber`, `red` or `blue`. The colour is the group's own from
  the table; a marker's may be `white`, `amber` or `red`. The colour of `sign` is defined
  with the bus orders; until then any is accepted.
- A lamp is on the body (part 0); on a harvester and a forwarder it may also be on the rear frame
  (part 15), and on no other part or class.
- LOD0 and LOD1 carry every lamp face. LOD2 keeps the ids on flat faces inside the same lens
  rectangles; a lamp id missing on LOD2 is a warning, not a failure. LOD3 has none.
- Emission is exported bound with factor zero.

### Glass

Glass is drawn opaque, dark and glossy, with no interior. Every pane is still its own tagged
region, so that tint, lit cabins and see-through glass can come later without touching a model.

| Id | Group | What it covers |
| --- | --- | --- |
| 32 | `glass_windscreen` | the windscreen |
| 33 | `glass_front_side` | front door windows, both sides; a truck or van cab's side windows |
| 34 | `glass_rear_side` | rear door and quarter windows, both sides |
| 35 | `glass_rear` | the rear window or tailgate glass; glazed rear doors of a van |
| 36 | `glass_roof` | a glass roof or sunroof (optional) |
| 37 | `glass_cab_rear` | the rear window of a truck or pickup cab |
| 38 | `glass_saloon` | passenger-row windows of a bus or minibus; load-area windows of a van |
| 39 | `glass_door` | glazed doors of a bus |
| 40..47 | reserved | |

- Glass faces are separate faces with paint 0. Mirror glass, lamp lenses and plates are not glass.
- A car has at least 32, 33, 34 and 35; a van and a truck at least 32 and 33; a bus at least 32.
- LOD0 and LOD1 carry every glass id. On LOD2 a face that is wholly glass keeps its id; front
  and rear side glass may merge into one band a side, tagged 33. LOD3 has no surface ids.
- In the emission texture, glass texels hold a dim, neutral picture of the lit cabin (the
  building night-room painter at a low level, no colour). The game keeps it dark until lit
  cabins are built.
- The texture generator writes a record of which texels are glass, `glass_texels.png`, beside
  the model's `notes.md`, so the validator can tell an unmarked glass face. It is not shipped and
  not in the sidecar.

### Interior

- A body mesh has **no interior and no seats**, in any tier, and its glass stays opaque (the
  owner, 2026-11-21).
- Reserved for later, and not built for the pilot: an **optional, separate** interior mesh per
  model, `<name>_interior.glb`, in the body's frame and origin. One mesh, one material, a
  ceiling of about 400 triangles: seat shapes, dashboard, steering wheel, optionally a driver's
  silhouette.
- The sidecar field `interior` is `null` until a model has one. Because the interior is its own
  file, adding it later needs no rework of a body mesh.
- The game's use of it is under [glass, later](#planned-beams-later-lamps-and-glass-render-67).

### Paint and textures

- Painted panels (B = 1) are neutral light grey in the albedo, about 0.75 linear, with panel
  gaps and light wear only. The game multiplies them by the vehicle's paint colour. No body
  colour is baked.
- The paint level is held so that every vehicle takes a paint alike. On LOD0 and LOD1 the panel
  field, the area-weighted median of the painted texels, lies within 0.70 to 0.80 linear. On
  every tier the area-weighted mean of the painted texels is within 10 % of LOD0's, so a vehicle
  keeps its brightness at a tier switch. Either miss fails the validator.
- Known and accepted for now: under dark paint a truck's far tiers render about 9 to 13 % darker
  overall, because its light unpainted parts shrink away there.
- Plates are blank white rectangles.
- Maps: albedo per variant, ORM and emission are required; a normal map is optional. The
  emission holds lit lamp lenses, the lit cabin on glass, and black everywhere else. External
  PNGs, one set for all tiers. One material slot.
- Size: 1024 for every class (car, van, truck, bus). That is about 128 texels per metre on a
  car body and about 64 on a truck, with denser rectangles for lamps and wheel faces. Mirrored
  left/right UVs are fine except where a livery needs lettering.
- Every vehicle has the variant `plain` (`"paint": true`). Liveries are further variants:
  another albedo on the same geometry. A livery that covers painted panels paints them in full
  colour and is marked `"paint": false` in the sidecar; the game then uses white as that
  vehicle's paint colour. A livery names no real company. The pilot truck has `plain` and
  `haulier`.

### Tiers

Triangle ceilings; no floors. All tiers share the origin, plan box and textures. The bands
assume a 4.5 m car on a 1080p screen at a 75 degree field of view: about 105 pixels long at 30 m,
32 at 100 m, 8 at 400 m.

| Tier | Seen at | Car | Van | Truck, bus | Must keep |
| --- | --- | --- | --- | --- | --- |
| `LOD0` | under 30 m | 3,000 | 3,500 | 4,500 | separate wheel parts (16 to 20 sides), every lamp and glass face, mirrors, arches |
| `LOD1` | 30 to 100 m | 900 | 1,000 | 1,400 | separate wheel parts (8 to 10 sides), every lamp and glass face |
| `LOD2` | 100 to 400 m | 220 | 260 | 350 | silhouette; wheels merged into the body as part 0; lamp ids on flat faces; glass ids on wholly glass faces; paint |
| `LOD3` | beyond 400 m | 40 | 40 | 60 | a box with the roofline; paint only (R = 0, G = 0); the glass band is in the texture |

These replace the [earlier provisional tier numbers](#earlier-provisional-tier-numbers).

### Facts sidecar

`export/<name>.model.json`, schema `metrum-model-facts`, **version 2** or **3**, with `"kind":
"vehicle"`. Version 3 adds door positions ([Doors](#doors-sidecar-version-3-tools-43)); the game
reads both. Version 5 is version 3 plus `joints` (below, `TOOLS-72`), for the classes with moving parts
(a wheel loader, a harvester, a forwarder). Building
sidecars are versions 1, 4 and 7, in the same version sequence (see
[`buildings.md`](buildings.md#versions)). Metres, in the exported
frame. Geometry and files only.

The example is the pilot estate's sidecar cut down to one entry per list, with the keys in the
order the models build writes them. It illustrates the form; a real sidecar states the values
measured from its own files.

```json
{
  "schema": "metrum-model-facts", "version": 2, "kind": "vehicle",
  "name": "estate_compact", "path": "vehicles/car/estate_compact",
  "source": {"commit": "…", "dirty": false, "blender": "5.3.0"},
  "license": "CC-BY-4.0",
  "bounds": {"min": [-1.01, 0.0, -2.24], "max": [1.01, 1.468, 2.24]},
  "body": {"class": "car", "length_m": 4.48, "width_m": 1.79, "width_mirrors_m": 2.02,
           "height_m": 1.468, "wheelbase_m": 2.65, "front_overhang_m": 0.86,
           "rear_overhang_m": 0.97, "ground_clearance_m": 0.19},
  "axles": [{"z": 1.38, "track_m": 1.54, "steer": true, "twin": false},
            {"z": -1.27, "track_m": 1.54, "steer": false, "twin": false}],
  "wheels": [{"id": "front_left", "part": 1, "axle": 0, "side": "left",
              "centre": [0.77, 0.32, 1.38], "radius_m": 0.32, "width_m": 0.207, "steer": true}],
  "attributes": {"set": "COLOR_0", "r": "part", "g": "surface", "b": "paint", "version": 1},
  "lamps": [{"group": "high_beam", "lamp": 8, "side": "left", "position": "front",
             "colour": "white", "centre": [0.6062, 0.7582, 2.0864],
             "facing": [0.2385, 0.5562, 0.7961], "width_m": 0.2286, "height_m": 0.1254}],
  "glass": [{"group": "glass_windscreen", "id": 32, "area_m2": 1.199}],
  "cargo": null,
  "coupling": null,
  "interior": null,
  "lods": [{"file": "estate_compact_lod0.glb", "triangles": 2906, "sha256": "…",
            "wheel_parts": true, "lamp_ids": true, "glass_ids": true}],
  "textures": {"orm": {"file": "…", "sha256": "…"}, "emission": {"file": "…", "sha256": "…"},
               "normal": {"file": "…", "sha256": "…"}},
  "variants": [{"name": "plain", "albedo": {"file": "…", "sha256": "…"}, "paint": true}],
  "default_variant": "plain",
  "preview": {"file": "preview.png", "sha256": "…"}
}
```

- The models build measures the values from the exported files, geometry from LOD0. A model's
  own build states `cargo`, and may state `lamps`, `glass`, `coupling` or `interior` instead of
  the measured ones.
- `bounds`: LOD0, mirrors included.
- `body.class` is a word of [Body classes](#body-classes); the game maps it to its own class.
  `wheelbase_m` runs from the first to the last axle; `ground_clearance_m` is the height of the
  lowest body point.
- `axles`: front first; `twin` is true for an axle with twin wheels, one part a side.
- `wheels`: one entry per wheel part, in part order; `centre.y` equals `radius_m`.
- `attributes` names the id attribute and its channels; the byte form is fixed by
  [Vertex ids](#vertex-ids).
- `lamps`: a flat list with **one entry per lens**, keys in this order: `group`, `lamp` (the
  id), `side` (`left`, `right` or `centre`), `position` (`front`, `rear`, `side` or `roof`,
  from the facing's main axis), `colour` (the lit colour: `white`, `amber`, `red` or `blue`), the lens
  `centre`, its unit outward `facing`, `width_m` (along up × facing) and `height_m` (across
  it). An indicator group with a front lamp, a rear lamp and a side repeater on each side has six
  entries. The game uses the entries for the far glow points and the origin of the light beams.
  `facing` is the lens surface's normal and carries the body's lean (the estate's headlamp
  lenses face upward by about 0.55 in `y`): it is not a beam direction, so beams are aimed from
  the vehicle's forward axis, and lamps are found by `group` and `facing`, not by `position`
  alone (a wrap-round headlamp reads `side`).
- `glass`: one entry per group present, with its id and area.
- `lods`: all four tiers.
- `cargo`: the load box of a van or truck, `{"min": [x, y, z], "max": [x, y, z], "door":
  "rear"}`; `null` for a car and a service vehicle (a van or truck with a `beacon` lens: its body is
  working gear), and a failure on any other van or truck. The key `door` is always there; a
  timber unit's is `null`.
- `coupling`: `null` on a class that neither tows nor is towed, else
  `{"eye": [0, y, z], "tow": [0, y, z]}` with just the points its class has: a follower's `eye` is
  pinned to the `tow` of the vehicle ahead. The timber units: truck `tow` (0, 0.90, −4.60); dolly
  `eye` (0, 0.90, 3.60), `tow` (0, 1.25, 0); trailer `eye` (0, 1.25, 8.70).
- `joints` (version 5 only, and there required): one entry per moving part of the class, in the order
  of its row under [Body classes](#body-classes): `part`, `parent` (0 the body, or an earlier part),
  `point`, `axis` (a unit vector within 0.01), `min_deg` ≤ 0 ≤ `max_deg` (0 is the exported pose,
  positive by the right-hand rule) and `carries`, the parts that move with it: a loader's any wheel
  parts, each at most once, a forest machine's just its row's. The reader checks them and the draft
  does not copy them: nothing bends a machine yet. A limit is a joint's own: some combinations put
  a crane through the cab, so the cranes stay folded.
- `interior`: `null`, or `{"file": "…", "triangles": n, "sha256": "…"}` once a model ships the
  optional interior mesh; `null` in the pilot.
- `textures.normal`: `null` when the model has no normal map.
- `preview.file` is relative to the asset folder, not to `export/`.
- Seats are not in the sidecar. Seating is a value of the pack asset on the game side. The
  family arrival does not read it yet: every member of a moving-in household steps out of the one
  car, more people than seats included, until a household can own a second car (`PARK-33`).
- The lists and LOD0 agree both ways: no listed group is missing from the mesh, and no id in
  the mesh is missing from the lists.

### Doors (sidecar version 3, `TOOLS-43`)

Agreed with the models repository on 2026-11-22 and built there for the two pilot models
(models commits 5eff594 and 0f4757e, on a branch awaiting the owner's review). The draft reads it
and writes the doors into the asset ([The `[vehicle]` pack class](#the-vehicle-pack-class),
`TOOLS-43`); the bundled pack was re-imported from 0f4757e with every tier, map and albedo
byte-identical.

Version 3 is version 2 plus one key, `doors`, directly after `cargo`; nothing else changes, and
no mesh, texture, vertex id or tier changes. Doors are painted seams of the body, not parts.

- `doors`: a flat list with one entry per door, keys in this order: `side` (`left`, `right` or
  `rear`; left and right are the driver's), `row` (`front`, `rear` or `cargo`), `centre` and
  `width_m`. List order: front row, rear row, cargo; left before right.
- `centre`: the door opening's centre on the door skin at ground level (`y = 0`), in the exported
  frame. A side door's centre lies on the plan box's side or up to 0.15 m inside it, never
  outside (the truck's cab is 0.103 m narrower a side than its load box). A rear door's centre is
  on the plan box's rear plane at `x = 0`, not on a raked tailgate. It is geometry only: the game
  adds its own offset outward for the point where a person stands.
- `width_m`: the opening's width along the body. The estate's rear door is measured at the belt
  (the wheel arch cuts its lower corner), its tailgate between the cut lines at the bumper.
- `row: "cargo"` is a load door or tailgate, on the rear or on a side.
- The values come from the shut-line constants each model's build states, which also draw the
  seams in the textures. A model's build without doors writes no sidecar.
- The drive side (left- or right-hand drive) is not model data: the body is symmetric and has no
  interior. It is a setting on the game side.

Validator checks, in the models repository: the front row exists on both sides and mirrors
within 1 mm; rear and cargo rows mirror where both sides have one (a van with one sliding door is
legal); a car, van or truck has both front doors, a bus at least one door; a van or truck has a
cargo door on the side `cargo.door` names, no wider than the load box. The timber, peat and
off-road classes have just the doors of their row in [Body classes](#body-classes).

| Model | `side` | `row` | `centre` | `width_m` |
| --- | --- | --- | --- | --- |
| `estate_compact` | `left` / `right` | `front` | [±0.895, 0, 0.3675] | 1.135 |
| `estate_compact` | `left` / `right` | `rear` | [±0.895, 0, −0.58] | 0.76 |
| `estate_compact` | `rear` | `cargo` | [0, 0, −2.24] | 1.15 |
| `rigid_box_18t` | `left` / `right` | `front` | [±1.162, 0, 3.0275] | 0.955 |
| `rigid_box_18t` | `rear` | `cargo` | [0, 0, −3.95] | 2.24 |

### Validator checks

The models repository runs these on the exported files:

1. Every tier, wheels straight ahead, fits its class box (mirrors taken as under
   [Body classes](#body-classes)), keeps LOD0's plan box (mirrors excluded), and has its lowest
   point at 0 within 1 mm; each wheel's lowest point is 0 within 1 mm and `centre.y` equals
   `radius_m`.
2. Wheel and lens pairs mirror in `x` within 1 mm, apart from the single lenses allowed under
   [Frame](#frame).
3. Ids, read from the GLB accessors: `COLOR_0` is a normalised `UNSIGNED_BYTE` `VEC4`; R and G
   are exact bytes from the allowed sets; the three corners of every triangle are identical, so
   R, G and B are uniform per triangle; R = 0 (or 15, [Lamps](#lamps)) and B = 0 wherever G is not 0; B is 0 or 255; A is
   255. No Draco or meshopt extension.
4. Per tier: LOD0 and LOD1 have every wheel part (16 to 20 sides on LOD0, 8 to 10 on LOD1),
   every required lamp id and every required and listed glass id; LOD2 has no wheel parts, and a
   lamp id missing there is a warning; LOD3 has R = 0 (a load 9) and G = 0 everywhere.
5. On LOD0 and LOD1 each wheel part's vertices lie inside its sidecar cylinder (plus 5 mm) and
   no body vertex does.
6. Wheel clearance: every wheel straight ahead, and each steering wheel turned +35 and -35
   degrees, sampled at its vertices and at points along every edge, comes no closer than 10 mm
   to a body triangle.
7. Lamps: each lamp face lies within the rectangle of the nearest sidecar lens of its lamp id,
   to 2 mm in the lens plane and 50 mm along its facing; every lens has at least one face; lamp
   emission texels are not black. Each lens's `colour` is present, allowed for its group (see
   [Lamps](#lamps)) and matches the emission texels its LOD0 faces sample.
8. Glass, against `glass_texels.png`: on LOD0 and LOD1 a triangle sampling glass texels without
   a glass id fails, and a glass-id triangle sampling non-glass texels fails (LOD2: the second
   only); glass emission is not black. Over the glass texels of each albedo variant the mean
   sRGB value is 40-78 (8-bit, mean of the three channels), the mean roughness 0.05-0.12 and
   metallic below 0.02 (pilot: estate 52 and 0.080, truck 57 and 0.082).
9. Emission texels that faces sample and that are neither lamp nor glass are black. Painted
   faces are near neutral in the albedo. The paint level holds (see
   [Paint and textures](#paint-and-textures)): the panel field of LOD0 and LOD1 within 0.70 to
   0.80 linear, every tier's painted mean within 10 % of LOD0's.
10. Triangle ceilings, one material, external textures, hashes and a clean source, as for
    buildings; the sidecar's lists against the mesh both ways, and `cargo` present on a van or
    truck.

A review sheet (views, wheels turned 35 degrees, each lamp group lit, the cabin lit, a
false-colour view of the ids, three paint colours, tiers at their switch distances, a 1.8 m
figure and the class's bay outline: car 2.5 × 5.0 m, van and truck 3.0 × 8.0 m, bus 3.0 ×
13.0 m) is rendered for the owner's look. It is not a committed deliverable.

### Pilot pair

**Built in the models repository** (commit `22f26cb`, 2026-11-21, not yet pushed there). The
figures are those of the two sidecars.

| | Compact estate | Rigid box truck |
| --- | --- | --- |
| Folder | `vehicles/car/estate_compact` | `vehicles/truck/rigid_box_18t` |
| Length × width × height (m) | 4.480 × 1.790 × 1.468 | 7.900 × 2.530 × 3.700 |
| Width over mirrors (m) | 2.020 | 2.98 |
| Wheelbase (m) | 2.650 | 4.50 |
| Track (m) | 1.540 | front 2.05; rear twins 1.84 between centres |
| Wheel radius (m) | 0.320 | 0.52 |
| Triangles, LOD0 / 1 / 2 / 3 | 2,906 / 890 / 218 / 40 | 4,062 / 1,388 / 348 / 60 |
| Lenses | 20 | 27, 10 of them markers |
| Glass ids | 32 to 35 | 32, 33 |
| Variants | `plain` | `plain` (paint true), `haulier` (paint false) |
| Validator | 0 FAIL, 1 WARN: the high brake lamp's id is missing on LOD2, accepted | 0 FAIL, 0 WARN |

The game draws the pair as imported from models commit `428a413` (2026-11-22: new looks and
lens entries; the truck gained a front fog pair, 29 lenses), whose sidecars give the triangle
counts 2,990 / 880 / 216 / 40 (estate) and 4,490 / 1,398 / 348 / 60 (truck). Still to
do on the game side: wheel steer and spin, on the twin wheel parts as on single ones
([steered wheels](#as-built-brake-lights-indicators-reverse-lamp-and-wheels-render-66),
[wheel spin](#planned-beams-later-lamps-and-glass-render-67)), and the owner's look at the `car`
box with the estate beside a bay ([open points](#open-points-of-the-contract)).

### Open points of the contract

- The `car` box (4.50 × 1.80 m) is looked at once more with the pilot estate beside a parking
  bay, before the fleet is ordered. This is the only open point.

Closed 2026-11-21: the id attribute (`COLOR_0` as normalised unsigned bytes, see
[Vertex ids](#vertex-ids)) and the glass texel mask for check 8.

## Sizes

### Sizes the simulation uses today

**As built.** Since `TRAFFIC-38` (landed on `dev` 2026-11-22) lanes and parking use the same
real body lengths; before it a vehicle of any kind, and a walker, took the 2.6 m of the
placeholder cars (`CAR_LENGTH`) in a lane.

| What | Value | Where |
| --- | --- | --- |
| Length a vehicle takes in a lane, by body class | car 4.5 m (`CAR_BODY_LENGTH_M`), van 6.0 m (`VAN_BODY_LENGTH_M`), truck 8.0 m (`TRUCK_BODY_LENGTH_M`); bus 12.0 m has no simulated vehicle yet | `rust/sim/src/config.rs`, read through `lane_half_length` |
| Length a walker takes in a foot lane | 0.5 m (`WALKER_BODY_LENGTH_M`) | `rust/sim/src/config.rs` |
| Standstill gap | 0.1 m (`IDM_S_MIN`) | `rust/sim/src/config.rs` |
| Time headway | 0.5 s (`IDM_T_HEAD`) | `rust/sim/src/config.rs` |
| Car body for lot proofs | 1.8 × 4.5 m (the length is `CAR_BODY_LENGTH_M`), turn square 4.85 m, clear height 2.0 m, smallest bay 1.8 × 4.5 m | `CLASS_TABLE` in `rust/sim/src/simulation/parking/validation.rs` |
| Truck body for lot proofs | 2.6 × 8.0 m (the length is `TRUCK_BODY_LENGTH_M`), turn square 8.45 m, bay 3.0 × 8.0 m, gate 4.0 m, clear height 4.0 m | the same table |
| Kerbside bay | 6.0 m long in a 2.5 m parking lane | `KERB_BAY_LENGTH_M` in `rust/economy/src/simulation/parking/kerb.rs`, `PARKING_LANE_WIDTH_M` in `rust/sim/src/simulation/network/graph/cross_section.rs` |
| Bays of the bundled lots | 2.5 × 5.0 m | `godot/bootstrap/mods/parking/assets/` |
| Driving lane | 3.5 m (`LANE_WIDTH`) | `rust/sim/src/config.rs` |
| Walker | 1.80 m tall | `godot/assets/models/people/crowd/` |

Which tests read the lengths, and how two bodies of different classes are spaced, is specified
with car following in [`traffic.md`](traffic.md#car-following); the measured effect is in
[lane length by body class](#lane-length-by-body-class-traffic-38) below.

### The placeholder cars, measured

**As built.** Bounds read from the `.glb` files (2026-11-21); the game draws them at this size.

| Model | Drawn length × width × height (m) | Wheelbase / track (m) | A real one (m) | Length ratio |
| --- | --- | --- | --- | --- |
| Sedan | 2.55 × 1.50 × 1.30 | 1.32 / 0.85 | 4.5 × 1.8 × 1.45 | 57 % |
| Sports sedan | 2.55 × 1.30 × 1.10 | 1.32 / 0.85 | 4.4 × 1.8 × 1.30 | 58 % |
| SUV | 2.70 × 1.50 × 1.30 | 1.32 / 0.85 | 4.5 × 1.85 × 1.65 | 60 % |
| Luxury SUV | 2.85 × 1.50 × 1.30 | 1.52 / 0.85 | 4.8 × 1.9 × 1.70 | 59 % |
| Delivery van | 3.25 × 1.50 × 1.65 | 1.62 / 0.90 | van 5.95 × 2.05 × 2.6; truck 8.0 × 2.55 × 3.7 | 55 % / 41 % |

Wheels are 0.60 m across on every model. Length is about 0.57 of real, width about 0.83, height
about 0.9. A 1.8 m walker is 0.5 m taller than a sedan. Each model is 2,032 to 2,476 triangles,
about 1,330 of them wheels.

### Truck and trailer in its lane (`TRAFFIC-50`)

**As built (2026-12-23), the simulation only; its docks are [`PARK-49`](traffic.md#a-dock-for-a-truck-and-trailer-park-49-as-built),
the picture is [the drawn train](#as-built-the-drawn-train-render-101).** One agent,
`vehicle_type` 6, `CarrierClass::Combination` (saved code 2): no second body, no new column, no save
change. A resource asks for it with `carrier = "combination"`, which also gives its loads the 40 t
payload; `logs` does (`ECON-47`, [`economy.md`](economy.md#resource-units-and-freight-payload)).
`metrum-game` stages one with `{"op":"truck","class":"combination"}`.

**The bulk one (`ECON-51`, 2026-12-24).** `carrier = "bulk_combination"`, which `peat` sets, is the
same `CarrierClass::Combination` in every rule: body, docks, near side, tail rule and payload. Only its
carrier's `vehicle_type` is 7 instead of 6, a new value in the same saved column (no save step), which
the catalogue draws as the peat train. The rules ask `is_combination(vehicle_type)`, one compare;
the type is chosen at the dispatch from the load's resource (`Shipment::vehicle_type`, O(1)).
Staged by `"class":"bulk_combination"`, with peat.

| | Length | Lane distance is | Bucket entry | Half length |
| --- | --- | --- | --- | --- |
| Every other class | 0.5 to 8.0 m | the body's centre | the lane distance | half the length |
| Combination | 25.0 m | the truck's centre, 5.0 m behind the front | 7.5 m behind it, the body's centre | 12.5 m |

- `lane_body(mode, vehicle_type)` gives offset and half length; the offset is exactly 0 for every
  other class, so its tests read the same bits as before. Two compares for a car. A crossing entry
  (`PARK-32`) keeps the truck's point.
- **The tail rule:** a lane's head keeps both half lengths and `IDM_S_MIN` to a long body ahead
  across the lane end. The body ahead is the first in the next lane or, when that is an empty
  connector, in its one exit lane. An entry is refused while that tail is nearer than the entering
  body's front and the gap; the speed pass brakes the head to a stop point pulled back from (or
  pushed past) the lane end by the same measure, and never lets one step pass it.
- The head also keeps clear of a tail still over its own lane end while the truck is on another
  connector out of that lane.
- Only a body longer than a truck counts. `TRAFFIC-51` would extend the rule to every class.
- Cost: `AgentSystem::combinations`, a count kept by spawn and removal and recounted at load and
  undo (never saved), turns the rule on. At 0 the speed pass is the copy without it and an entry
  test reads one empty pointer. Otherwise one look is O(1) and a head near its lane end adds the
  connectors out of its lane; nothing allocates.
- The gridlock check counts a head held short of its lane end by a tail as waiting for the tail's
  lane, and gives it no detour (it cannot change its turn there).
- No discretionary overtaking and no return lane change for the class; planned lane changes stay.

Limits, not solved:

- The look is two lanes deep: over a road lane shorter than about 12 m between two junctions a
  follower can reach the trailer's last metres.
- A roundabout entry, a driveway within 20 m before a junction and a lane change into a lane whose
  end lies under a tail do not see it. Crossing streams pass through it, as through every vehicle.
- On another connector only a truck still on that connector is seen: when it is already in its exit
  lane (a connector under 20 m) the last metres over the lane end hold only its own followers.

### Lane length by body class (`TRAFFIC-38`)

**As built (2026-11-21, landed on `dev` 2026-11-22).** The rules, the
position convention and the hot-path cost are in [car following](traffic.md#car-following).

- A lane distance is the body's centre. Two bodies are clear when their centres differ by both
  half lengths plus `IDM_S_MIN`, plus the headway where a test adds it.
- Class from saved columns, no new state and no save change: a walker 0.5 m, a freight truck
  (`vehicle_type` 4) the `truck` class 8.0 m, a delivery van (`vehicle_type` 5) the `van` class
  6.0 m, as a cemetery's hearse (`vehicle_type` 8), a truck and trailer (`vehicle_type` 6 and 7)
  25.0 m ([below](#truck-and-trailer-in-its-lane-traffic-50)), every other vehicle the `car` class
  4.5 m.
  The measurements below are from before the van,
  when every freight carrier was a truck. Bus 12.0 m waits for a simulated vehicle.
- Which carrier a shipment gets is one comparison of its mass
  ([freight payload](economy.md#resource-units-and-freight-payload)). A van is a truck in everything but its lane
  length and its picture: the same docks and lot proofs, freight gates, kerb stop, waiting places
  9 m apart, freight quote and timeout (`is_freight_carrier`).
- A hearse (`ECON-74`, [cemeteries](economy.md#cemeteries-econ-74)) is a van in every one of these but
  the quote and the timeout: it carries no shipment, and its fetch ends at a day close. It draws the
  [hearse model](#which-look-a-vehicle-gets), and stands parked in its bay while it is
  [at home](#hearses-at-home-econ-74). So is a hospital's ambulance (`CIV-04`, `vehicle_type` 13), with the
  [ambulance model](#ambulance).
- The lot proof table reads the same two lengths; the proofs are unchanged.
- Walkers queue single file 0.6 m apart (0.5 m, a standing person's body depth, plus the
  standstill gap), where they kept the cars' 2.7 m. Since `TRAFFIC-40` only behind a walker
  standing still; moving walkers pass ([walkers](traffic.md#walker-pace-passing-and-queueing-traffic-40)).
- Standstill gap, headway and acceleration are not retuned.
- The populated-city fixture revision is `perf-fixture-revision-v12` (v11 for the lengths, v12
  for the border trunks below): every cached city is built again by the engine under test.

**Measured against the model's own formula.** Control `dev` `daab78d4c`, branch `ead1c18a3`'s
simulation (release test binaries, `measure_capacity` from
`tick/ring_capacity_tests.rs`, saturating sources, cars per minute per entry lane):

| | Formula | Measured |
| --- | --- | --- |
| Jam spacing, cars | 2.7 to 4.6 m: 41 % fewer cars per jammed km | enforced exactly by the slot and overlap tests (`traffic38_*` tests; the ring lock fills a 380 m lane with 82 cars, where it held 141) |
| Lane flow at 50 km/h | -16.5 % at the cruise spacing; the model's peak lane flow 4,230 to 3,441 an hour (-18.7 %) | straight road, 1+1 and 2+2 lanes: 55.1-56.3 to 44.1-47.4 a minute per lane (-15.8 % to -20.0 %) |
| Lane flow at 20 km/h | | -20.9 % to -24.1 % |
| Junction movements, 1+1 and 2+2 | | through, left, right: -16.6 % to -24.7 %; mixed: -15.7 % to -19.9 % |
| One-lane roundabout, 36 m | | -8.9 % to -28.2 % by movement |
| Trucks | 8.1 m jam spacing; peak lane flow 2,608 an hour (-38 % against the old 2.6 m) | not measured alone |

**The fixture cities** (one game day of each side's own prepared city at 32x, 8 workers, the
lane-entry audit `traffic07_lane_entry_audit` with its `TRAFFIC38_TRIPS` line; trip times are in
simulation seconds, a game minute each at 1x):

| 30k / 10k | Control | Branch |
| --- | --- | --- |
| Freight deliveries in the day | 4,458 / 1,461 | 3,205 / 1,063 (-28 % / -27 %) |
| Car trip, mean (p95) | 285 (677) / 208 (421) | 336 (870) / 240 (504): +18 % / +16 % |
| Commute by car, mean | 158 / 127 | 181 / 150: +14 % / +18 % |
| Freight trip, mean | 281 / 239 | 364 / 337: +29 % / +41 % |
| Car trips finished | 29,095 / 11,490 | 25,882 / 9,748 (-11 % / -15 %) |
| Lanes full at day end (spacings past the length) | 18 / 0 | 136 / 15 |
| Lanes overfilled, bodies stacked | 0 / 0 | 0 / 0 |
| Freight held at the border nodes at day end | 687 / 126 | 452 / 17 |
| Gridlock cycles, detours, saturation reports, trip failures | 0 | 0 |
| Departures that drove / walked because parking near the destination was full | 23,284 / 2,230 (30k) | 20,451 / 2,908 |

**Behaviour envelope** (`sim02_gate.py envelope`, fresh cities, 14 days; control the `dev`
binary's records): **16 notes outside the bands, no failure, no invariant broken.** The baseline
cities lose freight first and their economy follows:

| Baseline, 14-day mean | 10k control | 10k branch | 30k control | 30k branch |
| --- | --- | --- | --- | --- |
| Deliveries / 1k buildings / day | 172.3 | 129.1 (-25 %) | 175.4 | 142.6 (-19 %) |
| Households out of stock | 13.3 % | 19.6 % | 9.8 % | 16.1 % |
| Employment (final day) | 68.1 % (67.8 %) | 58.5 % (45.7 %) | 67.3 % (65.2 %) | 61.2 % (50.9 %) |
| Net income / resident / day | 11.20 | 5.19 (-54 %) | 11.00 | 7.11 (-35 %) |
| Bankruptcies / 1k buildings / day | 0.02 | 1.36 | 0.15 | 0.99 |

The fiscal-stress cities deliver more (+33 % to +51 %) and keep their other numbers within a few
per cent. Determinism is unchanged: the gate's repeat, 1- and 3-worker and save-reload checks are
identical, twice, and the 30k audit day ends in the same state at 1 and 8 workers.

**Round 1's open question** (the owner chose the fixture). No band was widened and no constant
tuned. An attribution run with freight carriers at the car's 4.5 m in lanes (not committed) still
left the bands (11 notes) but halved the loss, so about half came from the slower car traffic and
half from the 8 m trucks. The test cities' freight was the limit: every border was one
single-lane trunk per 10,000 residents.

**Flow check (round 2, 2026-11-22).** Is the slide traffic that flows slower, or vehicles stuck
for good? The lane-entry audit's flow check (`stuck.rs`, test-only: every agent on a trip
sampled each game minute, a vehicle stationary until it has moved 0.5 m; zero-throughput
lane-hours; per-day `TRAFFIC38_FLOW_DAY`) ran 15 days of each fresh city, `METRUM_AUDIT_FRESH=1`,
8 workers, 32x. A game minute is one simulated second. Days 7-18, mean (max) of day-end values:

| | `dev` 30k | Branch 30k | `dev` 10k | Branch 10k |
| --- | --- | --- | --- | --- |
| Vehicles stationary a whole game day (1,440 min) | 0 | 0 | 0 | 0 |
| Cars stationary 240 / 720 min | 12 / 0 | 36 / 0 | 0 / 0 | 3 / 0 |
| Trucks stationary 240 / 720 min | 190 / 40 | 434 / 91 | 63 / 9 | 76 / 17 |
| Of those over 240 min, also over 240 min a day earlier | 0 | 1 (3) | 0 | 0 (1) |
| Lanes full at day end | 22 | 169 | 2 | 34 |
| Zero-throughput lane-hours a day | 236 | 1,903 | 15 | 283 |
| Freight held at the border nodes at day end | 285 (922) | 623 (1,119) | 110 (320) | 118 (288) |
| Wait-for cycles (4-hourly), gridlock, trip failures | 0 | 0 | 0 | 0 |

Verdict: congested but flowing. The set of long waits is new every day, no cycle of lanes waiting
on each other forms, no agent leaves the trip accounting, and on the branch the counts stop
growing after day 8 while deliveries hold at about 3,270 (30k) and 1,110 (10k) a day. The only
vehicles that stand past 720 minutes are freight carriers held at the border nodes for their
first lane, off the map, in both builds; the longest wait chains end at the moving border trunk
lanes. Long-standing cars wait for a leader, for room on the next lane at a junction (spillback)
or for a gap to pull out of a driveway. Against the new lengths no road lane is shorter than
30 m and 3 of 7,577 connectors at 30k are shorter than a truck's 8.1 m spacing (none than a
car's); a short connector still takes one body at a time.

**Fixture change: one border trunk per 5,000 residents** (`RESIDENTS_PER_BORDER`, was 10,000;
fixture revision v12). Each trunk is the existing 1 + 1 row street continued to the world edge,
so 30k has 6 borders and 10k has 2, at the same lane count per border. Widening the trunks to
the 4-Lane Road instead was tried first: the wider trunk rows cost their lots' depth and the 30k
grid then housed 29,614 of 30,000 residents. With the extra borders the cities' business
failures stop altogether, so the 30k prepare's check that the snapshot's next day rebuilds a
building no longer holds; it is removed (the fiscal-stress fixture still checks churn every
hour). Flow on the new cities, days 7-18: no vehicle stationary 720 minutes at 10k and 5 trucks
(57) at 30k, all border-held; lanes full at day end 14 (30k) and 2 (10k); zero-throughput
lane-hours 98 and 2; border hold at day end 94 (607) and 31 (347); no cycle, no trip failure.

**Before and after** (one game day of each side's own day-12 snapshot at 32x, 8 workers; `dev`
`daab78d4c`, branch before the fixture change, branch after):

| 30k / 10k | `dev` | Branch, 1 trunk per 10k | Branch, 1 trunk per 5k |
| --- | --- | --- | --- |
| Freight deliveries in the day | 4,458 / 1,461 | 3,205 / 1,063 | 5,126 / 1,617 |
| Car trip, mean (p95) s | 285 (677) / 208 (421) | 336 (870) / 240 (504) | 286 (675) / 211 (430) |
| Commute by car, mean s | 158 / 127 | 181 / 150 | 158 / 128 |
| Freight trip, mean s | 281 / 239 | 364 / 337 | 225 / 210 |
| Lanes full at day end (peak of the 4-hourly checks) | 18 (25) / 0 (0) | 136 (160) / 15 (53) | 50 (68) / 4 (4) |
| Freight held at the border nodes at day end | 687 / 126 | 452 / 17 | 713 / 143 |
| Gridlock, wait cycles, trip failures | 0 | 0 | 0 |

| Envelope, baseline, 14-day mean | `dev` 10k | Before | After | `dev` 30k | Before | After |
| --- | --- | --- | --- | --- | --- | --- |
| Deliveries / 1k buildings / day | 172.3 | 129.1 | 175.0 | 175.4 | 142.6 | 182.6 |
| Households out of stock | 13.3 % | 19.6 % | 9.8 % | 9.8 % | 16.1 % | 7.8 % |
| Employment (final day) | 68.1 % (67.8 %) | 58.5 % (45.7 %) | 68.3 % (68.3 %) | 67.3 % (65.2 %) | 61.2 % (50.9 %) | 68.2 % (68.2 %) |
| Net income / resident / day | 11.20 | 5.19 | 11.51 | 11.00 | 7.11 | 11.59 |
| Bankruptcies / 1k buildings / day | 0.02 | 1.36 | 0 | 0.15 | 0.99 | 0 |

Against the old baseline the new cities leave 4 bands, all on the better side (30k deliveries,
final employment, out-of-stock; fiscal-stress 10k final employment, a note in round 1 too).
Employment, income and deliveries are flat over the last days, so the baseline is re-recorded on
this fixture (`tools/sim02_envelope_baseline.json`). Fiscal stress stays within a few per cent
of `dev`. Determinism: repeat, 1 and 3 workers and save-reload identical.

### Planned: waiting position at junctions (`TRAFFIC-39`)

**Planned check.** A vehicle lane ends on its junction mouth
([lane ends](traffic.md#junction-connectors)), and a waiting car stands with its centre, not its
nose, at the lane's end. Half its body is past the mouth: 1.3 m today, 2.25 m for a 4.5 m car,
4 m for a truck. This was read from the code, not seen in a still. With the pilot car, one still
at a junction with a crossing decides it: if the body stands on the crossing or in the
junction, queue heads hold half a body length before the lane end, compared against a control.

## As built today

### Models, loading and drawing

**As built (since `TOOLS-42` and `RENDER-65`, 2026-11-22).** The cars, vans and trucks are the bundled
`vehicles` pack's models, drawn by the vehicle renderer; see
[the pack](#as-built-pack-assets-drafts-and-the-bundled-pack-tools-41-tools-42) and
[the renderer](#as-built-renderer-render-65). What stays as it was:

- Moving cars: one `MultiMeshInstance3D` per bucket in `godot/scripts/renderers/agents.gd`, made
  when the bucket is first drawn and remade when packs load. The simulation thread poses the
  cars in view into a snapshot (`rust/game/src/nodes/sim/core/snapshot/agents.rs`); a background job
  smooths the poses and grounds off-lane cars (`rust/game/src/nodes/sim/render/car_visual.rs`,
  `agent_frame.rs`); only buckets that changed are uploaded, and a car at rest is not uploaded
  again. See [Render Movement](traffic.md#render-movement).
- A car or truck pulling into or out of a lot place or a dock is posed on arcs round its route's
  bends (car 2.5 m, freight 6 m), not at its simulated point
  ([Drawn turns](traffic.md#drawn-turns-park-29-as-built), `PARK-29`); it still turns on the spot
  where it joins or leaves its lane (`PARK-31`).
- Cars draw out to 2,500 m, fading over 2,000 to 2,500 m (`CAR_FADE_START_M`,
  `CAR_DRAW_DISTANCE_M` in `rust/sim/src/config.rs`); the tiers switch within that.
- The exact ground solve runs within 250 m of the camera and a cheaper one beyond
  (`rust/game/src/nodes/sim/render/vehicle_ground.rs`), now on each model's support from its wheels.
- Parked cars are drawn by `godot/scripts/renderers/parked_cars.gd` through the streaming core
  with the same meshes and shader and no lamps; see
  [Parked-car rendering](traffic.md#parked-car-rendering-park-01-park-02).
- Shadows: shadow-only twins near the camera take each bucket's mesh and material.
- The runtime points a car's `-Z` along travel; the models are turned at load.

### Vehicle models and lamps (`RENDER-26`)

Until `TOOLS-42` the cars were third-party placeholder models whose meshes carried no lamp data, so
`vehicle_lamps.gd` held a measured table of lamp anchors per model. The lamps now come from the
sidecar lenses ([Lamps at night](#lamps-at-night)); the layers below are unchanged. A car body is
one surface with one material (`RENDER-46`), now because every tier is one mesh with one material
by contract.

At night (sun below 4 to -2 degrees, as the street lights):

- `vehicle_lamps.gd` adds a camera-facing glow quad per
  lamp (`vehicle_lamp_glow.gdshader`) that keeps at least 1.6 pixels, so traffic shows across the
  map; headlights show from ahead, tail lights from behind;
- the 12 drawn cars nearest the camera within 100 m get a real `SpotLight3D` each
  (`vehicle_headlights.gd`, 60 m range, inverse-square decay, 35 degrees with a soft rim, no
  shadows; see below), chosen in Rust by
  `nearest_car_poses` (O(drawn cars · log 12) with a bounded heap). They light the road, trees,
  walls, walkers and the car ahead by their own colour;
- every car carries a light box (`vehicle_headlight_beam.gdshader`) that rebuilds each covered
  pixel from the depth buffer and adds a small red tail glow behind, and for cars from 70-100 m
  out (where the spot lights fade) the same cone the real headlight casts: Godot's SpotLight3D
  falloff with its 60 m range, inverse-square decay, 35° angle and rim attenuation 3, lit as level
  ground. This light is added blind to surface colour, acceptable only at that distance. Near the camera the box shrinks in the vertex shader
  to the tail region; by day and past 450 m it collapses and draws nothing.

Measured 2026-10-09 on the M2 Pro, `no-headlights` save (7 cars), release build, 120 frames,
old (Kenney models, no lamps) and new alternated three times: by day the new models cost under
0.1 ms. At 23:00, with real lights already on for the street lights: saved view +1.15 ms,
eye level +0.8 ms, 32 m overhead +0.4 ms with a 45 m spot range. Without the spot lights the
lamps cost 0.1-0.35 ms; the spot lights' cost follows their reach, not their count (6 or 12 the
same), and a 28 m range saved 0.45 ms in the saved view (about +0.85 ms over old in total), so
the range is 30 m. The 30 m setting itself was checked visually, not re-timed.

Near and far headlights did not match: up close the lighting shrank and dimmed. The real lights
were about 100 times weaker than the far light box on ordinary surfaces (their light is scaled by
albedo, the box's is added blind to it), fell off linearly instead of with the square of distance,
and reached 30 m against the box's 45. `tools/bake_headlight_projector.py` calibrates the
two against each other and bakes the box's own low-beam pattern into a spot-light projector
(`godot/assets/textures/vehicles/headlight_projector.png`). Above the horizon that one thins out over a few
degrees, so no hard line crosses a hedge. Godot 4.7 applies a projector only to
a shadowed light (`SpotLight3D` warns so; `storage_rd/light_storage.cpp` builds the projector
matrix only for shadowed lights), and four shadowed lights cost 1.9-2.9 ms a frame on the M2 Pro,
two 1.3-2.1 ms; hard shadows or an empty caster mask saved little, so the cost is per-pixel
shading. They are off (`SHADOWED := 0`), and every light is a plain cone: 60 m range,
inverse-square decay, 35 degrees with a steep rim falloff, energy 1200, matching the box's hot
spot near 20 m and overlighting the first few metres. Against the old 30 m lights (same save,
23:00, 120 frames, alternated twice): close view -0.1 ms, saved view +0.4 ms, overhead +0.15 ms.
Shots: `screenshots/2026-10-09-roads/headlights-4-shadowed.png` and
`headlights-shadowless-cone.png`.

Far and near headlights still did not match (2026-10-14): from 70 m out a car lit a wide white
block with straight edges, and close up a narrow soft cone. The box drew its own low-beam pattern,
still strong at the box's front face (45 m) and side faces (16 m), and lit each pixel with a
normal rebuilt from depth derivatives, which broke at every kerb and depth step into bright dashes
and straight-edged patches. The box now draws the real light's cone (above), lights everything as
level ground, and reaches 60 m ahead and 42 m (tan 35° × 60 m) to each side, where that cone is
spent; it fades out below the box's 8 m top. Its energy (62) and a ground tint (1.07, 1.0, 0.85)
were fitted to the mean light the real headlights add to the same views (`light-road` save at
01:00, cars 60 and 110 m away, all-real against all-box: 86-110 % per channel before the tint).
Frame cost was not measurable apart from the street-light change it shipped with (`ROAD-59`).

### Earlier provisional tier numbers

**Superseded by [Tiers](#tiers).** Moved from `asset_editor.md` unchanged, for the record.

- Ordinary civilian car:
  - `LOD0`: `400-1,200` triangles
  - `LOD1`: `120-350` triangles
  - `LOD2`: `24-80` triangles
  - optional `LOD3`: `2-8` triangles as an unlit color block, light sprite, or traffic impostor
- Large service vehicle, truck, or bus:
  - `LOD0`: `800-1,800` triangles
  - `LOD1`: `200-500` triangles
  - `LOD2`: `40-120` triangles
  - optional `LOD3`: `4-16` triangles as a coarse impostor or light-only marker
- Default camera-distance switch bands for traffic vehicles:
  - `LOD0`: `0-40 m`
  - `LOD1`: `40-120 m`
  - `LOD2`: `120-300 m`
  - optional `LOD3`: `300-500 m`
  - beyond `500 m`: cull unless a dedicated traffic-visibility pass justifies going farther
- Authoring rules:
  - do not model interior dashboards, seats, and undercarriage detail for ordinary traffic cars
  - mirrors, wheel arches, grille detail, and trim collapse aggressively in lower tiers
  - use `1` material for ordinary traffic vehicles
  - keep a far-distance impostor instead of hard disappearance on long straight roads

## As built: pack assets, drafts and the bundled pack (`TOOLS-41`, `TOOLS-42`)

**As built (2026-11-22).**

### The `[vehicle]` pack class

A vehicle is a pack asset (`rust/sim/src/assets/asset/vehicle.rs`). Its `asset.toml` holds the
model contract's facts, copied from the facts sidecar by the vehicle draft, plus the values only
the pack decides:

```toml
asset_id = "vehicle.civil.estate_compact"
display_name = "Estate Compact"
thumbnail = "thumbnail.webp"

[[lods]]                       # exactly four, LOD0 first; each band ends where the next begins
file = "estate_compact_lod0.glb"
distance_min_m = 0.0
distance_max_m = 30.0
# ... LOD1 30-100, LOD2 100-398, LOD3 from 398 (no distance_max_m)

[vehicle]
vehicle_class = "civil"        # civil, police, fire, ambulance, utility, bus
vehicle_family = "estate"      # sedan, hatchback, estate, suv, van, truck, bus: descriptive only;
                               # hearse: a van-class model only a cemetery's hearse draws
body_class = "car"             # a class of "Body classes": the box it must fit
length_m = 4.48
width_m = 1.79
height_m = 1.468
seats = 5                      # a pack value, not a model fact; 0 on a towed class
spawn_weight = 1.0             # optional, default 1: the share among its class's models; 0 keeps it out of traffic
orm = "estate_compact_orm.png"
emission = "estate_compact_emission.png"
normal = "estate_compact_normal.png"   # optional
# A train's units only: `tow` and `eye` are the sidecar's `coupling`, `towed` is the role's: asset ids
# of this pack, nearest first, at most two.
# tow = [0.0, 0.9, -4.6]
# eye = [0.0, 0.9, 3.6]
# towed = ["vehicle.utility.timber_dolly", "vehicle.utility.timber_trailer"]

[[vehicle.variants]]           # the first is the default
name = "plain"
albedo = "estate_compact_albedo_plain.png"
paint = true                   # false: a livery, painted faces stay white

[vehicle.closeup]              # optional: the model the player drives, see "Close-up of the driven vehicle"
file = "estate_compact_closeup.glb"
albedo = "estate_compact_closeup_albedo.png"
orm = "estate_compact_closeup_orm.png"
emission = "estate_compact_closeup_emission.png"

[[vehicle.paints]]             # optional, at most 64; none takes the class's default palette
colour = [0.92, 0.92, 0.91]    # sRGB
weight = 24.0

[[vehicle.wheels]]             # part order: part 1, 2, ...
part = 1
side = "left"
centre = [0.77, 0.32, 1.38]    # contract frame, nose at +Z
radius_m = 0.32
width_m = 0.207
steer = true
twin = false

[[vehicle.lamps]]              # one entry per lens, the sidecar's keys
group = "low_beam"
lamp = 7
side = "left"
position = "front"
colour = "white"
centre = [0.7307, 0.7487, 1.9913]
facing = [0.446, 0.6131, 0.6521]
width_m = 0.2036
height_m = 0.1707

[[vehicle.doors]]              # optional; version 3 sidecars: list order, the sidecar's keys
side = "left"                  # left, right (the driver's) or rear
row = "front"                  # front, rear or cargo
centre = [0.895, 0.0, 0.3675]  # on the door skin at ground level, contract frame
width_m = 1.135
```

Checked when a pack loads, O(wheels + lamps + paints) per asset: the size fits the body class
box (5 mm of rounding allowed); four contiguous tiers; 4 to 8 wheels, parts 1, 2, ... in order,
each resting on the ground (centre height equals its radius within 1 mm); every lamp id matches
its group and every facing is a unit vector; the required lamp groups (indicators, reverse, low
and high beam, daytime, and `tail_brake` or `tail` and `brake`; a car's `brake`, a truck's
`marker`); at least one variant, names unique; paints with channels 0 to 1 and a positive weight;
doors, when listed: each on the ground (`y` 0 within 1 mm) with a positive width, in list order
(front, rear, cargo; left before right; once each), a `rear` side only for a cargo door, a left
door at `+X` and a right one at `-X`, both front doors on a car, van or truck (any one on a bus),
and each row present on both sides mirrored within 1 mm. A vehicle of those four classes without
doors is legal. The other classes follow their row in [Body classes](#body-classes), coupling
points and seats included.

**Trains (`TOOLS-72`).** Once a pack's assets are read, each `towed` list is checked across them,
O(vehicle assets) for the pack: every id is a vehicle of the same pack with an `eye`, the vehicle ahead of
it has a `tow`, and the two heights agree within 0.02 m. A leader that fails is left out with a
warning; its followers stay.

**Doors in the game.** The asset's doors are for drawing and tooling. The simulation keeps its
own door points per body class (`rust/sim/src/simulation/parking/doors.rs`): a simulated car has no
asset, and the look the catalogue picks for it changes with the loaded packs, so it never decides
where a person stands. The car class's points are the bundled estate's (a test holds them equal).
The drive side is the game setting `config::LEFT_HAND_DRIVE` (default left-hand drive: the
driver's door is `left`/`front`); the family arrival places its members by it
([Family arrival](traffic.md#family-arrival-park-35), `PARK-35`).
The unused `wheel` and `light` anchor types are removed. The asset browser lists vehicles under
"Vehicles"; share archives package the tiers, maps and albedos.

The `[[lods]]` bands are the tier switch distances (the renderer reads them, below). The draft
writes the contract's bands for a 4.5 m car, 0 / 30 / 100 / 400 m, scaled by the model's length
over 4.5 m and rounded to whole metres, so a tier switches at the same size on screen: the estate
switches at 30 / 100 / 398 m, the truck at 53 / 176 / 702 m.

### Vehicle drafts

`tools/model_draft.py` takes a version 2, 3 or 5 `kind: "vehicle"` sidecar
(`rust/sim/src/assets/authoring/model_draft/vehicle.rs`, the draft's flow in
`rust/game/src/nodes/asset_files/model_draft.rs`); see
[the draft command](asset_editor.md#draft-command):

- the reader is as strict as version 1's: unknown keys, another schema, version or kind, a
  `coupling`, `cargo` or `joints` its class does not have or misses, other than four `.glb` tiers,
  an id attribute other than `COLOR_0` with
  `part`, `surface`, `paint`, wheels out of part order or steering unlike their axle, a missing
  `cargo` on a van, truck or bus without a `beacon` lens, and a file outside the export folder are refusals; a dirty
  source and a file whose SHA-256 differs from the sidecar's too; version 3 requires `doors` and
  version 2 may not have the key;
- the vehicle role gives `pack_id`, `asset_id`, `vehicle_class`, `vehicle_family`, `seats`, and
  optionally `display_name`, `spawn_weight`, `paints` and `towed`;
- the draft publishes the tiers, maps, albedos and the thumbnail through the editor's file plan,
  writes `asset.toml` (the default variant first) and the ledger
  `model_sources/<asset_id>.json`, and checks that the pack scanner loads the asset as a vehicle;
- a rerun on an existing asset publishes nothing and reports stale lines: a role or body class
  the asset no longer carries, and every tier or map whose published file differs from the new
  sidecar's; `--check` reports the same and the load check;
- no lot, building-door or parking rule applies; the building rules are untouched.

### The bundled pack

The game's own vehicles ship in `godot/bootstrap/mods/vehicles/` (`pack.toml` licence CC BY 4.0),
seeded into a player's mods on first run and enabled by default like `parking`. A profile that
saved its pack selection before the pack shipped gets it enabled once
(`godot/scripts/core/mod_pack_config.gd`, `bundled_offered`); disabled afterwards, it stays
disabled. Every file is imported as `keep`, so an exported game reads them raw (`TOOLS-15`).

| Asset | Model | Variants |
| --- | --- | --- |
| `vehicles:vehicle.civil.estate_compact` | the pilot compact estate, seats 5, weight 1.0 | `plain` |
| `vehicles:vehicle.civil.hatchback_compact` | compact hatchback, seats 5, weight 1.0 | `plain` |
| `vehicles:vehicle.civil.hatchback_small` | small hatchback, seats 5, weight 0.8 | `plain` |
| `vehicles:vehicle.civil.sedan_compact` | compact sedan, seats 5, weight 0.8 | `plain` |
| `vehicles:vehicle.civil.suv_compact` | compact SUV, seats 5, weight 0.8 | `plain` |
| `vehicles:vehicle.civil.suv_mid` | mid-size SUV, seats 5, weight 0.7 | `plain` |
| `vehicles:vehicle.civil.van_small_glazed` | small glazed van, seats 5, weight 0.3, car class | `plain` |
| `vehicles:vehicle.utility.forwarder` | the forwarder with its load of logs, seats 1, moss green (2 of 3) or ochre | `plain` |
| `vehicles:vehicle.utility.harvester` | the harvester, seats 1, the same two paints | `plain` |
| `vehicles:vehicle.utility.hearse` | the hearse, seats 2, black (3 of 4) or dark grey | `plain` |
| `vehicles:vehicle.utility.panel_van_large` | the large panel van, seats 3 | `plain` |
| `vehicles:vehicle.utility.peat_trailer` | the peat trailer's closed box, towed on the timber trailer's dolly | `plain`, `helma_vihrea` (green) |
| `vehicles:vehicle.utility.peat_truck` | the peat truck with a closed box, seats 2, tows the dolly and the peat trailer | `plain`, `helma_vihrea` (green) |
| `vehicles:vehicle.utility.rigid_box_18t` | the pilot rigid box truck, seats 2 | `plain`, `haulier` (`paint: false`) |
| `vehicles:vehicle.utility.timber_dolly` | the timber trailer's dolly, towed | `plain` |
| `vehicles:vehicle.utility.timber_trailer` | the timber trailer's body, towed | `plain` |
| `vehicles:vehicle.utility.timber_truck` | the timber truck, seats 2, tows the dolly and trailer | `plain` |

The seven cars are of the `car` body class and fit its box; their arriving households use the class's
door points (the estate's), whatever model is drawn. The panel van is 5.95 × 2.05 × 2.60 m, inside the `van` box; it draws the delivery vans
([which look a vehicle gets](#which-look-a-vehicle-gets)).

The role files are `tools/vehicle_roles/<name>.json`. One command re-imports them from a commit
of the models repository, extracting that commit's `vehicles/` tree so uncommitted files are
never read, and records the commit in each ledger:

```bash
tools/vehicle_roles/import.sh <metrum_models checkout> <commit> --write
```

A draft never replaces an asset: remove `assets/<asset_id>/` and `model_sources/<asset_id>.json`
first. The pack was imported from models commit `0f4757e` (version 3 sidecars from clean trees,
with doors; the files are byte-identical to the earlier `428a413` import), the panel van from
`5dd0f5f`, the seven cars (the estate again, for its new maps) from `088e682`
the three timber units from `4d17862`, the two peat units from `c544ce4`, the hearse from `cd1a019` and the two forest machines from `79eea6b`;
without `--write` the command is a dry run, which drafts into a temporary copy of the packs. Roles
with `towed` are drafted last, so a leader finds its followers.

Other packs may add vehicles: the catalogue merges them by body class and weight. With no
vehicle model at all, a procedural box car the size of the car class box draws every vehicle.

The third-party placeholder cars (`godot/assets/models/vehicles/`, four cars and a delivery
van), their hand-written GLB reader and their lamp table left the game with this pack; their
measurements stay under [The placeholder cars, measured](#the-placeholder-cars-measured).

### Model sources

The scripts that build our own models are in `tools/models/`, a folder each: the close-ups of the estate, the box
truck, the garbage truck, the hearse with its coffin, the ambulance and the sweeper, both of the latter with their
normal tiers (`ambulance/ambulanssi_ela`, `sweeper/katuharja`), and beside them the bins, bin shed, litter,
solar roof, kiosk and buildings. The helicopter, helipad, stretcher, scooter, cargo and building site machines are
`tools/*_model.py` and `tools/*_models*.py`, the people `tools/people/`.

- **Building one**: `cd tools/models/estate && blender -b --factory-startup -P estate.py` writes a `.blend` beside
  the script; `blender -b estate_closeup.blend -P export.py` then writes the GLB of named parts, which
  `tools/driven_closeup.py` turns into the game's close-up. The other vehicles go the same way.
- **Order**: a building with an atlas script needs that run first (Python with numpy and Pillow), the sweeper needs
  `grime.py`, and the garbage truck's test scenes need `bins`.
- **The hospital, depot, car wash and waste station** use the Metrum Rise models repository's `scripts/`: move the
  folder there, or link that folder as `tools/models/buildings/scripts`.
- **The church, farm, industrial halls and power plant** (`buildings/service`, `agriculture`, `industrial`, `power`) are
  laid out as in the models repository and work there as they are.
- **The apartment blocks** (`buildings/lamelli_8`, `pistetalo_12`) stand on their own: `python3 atlas.py` in `lamelli_8`
  (numpy, scipy, Pillow), then `blender -b --factory-startup -P build.py` in either writes `export/`.
- **Driver's doors** (vertex id 25) of the estate, box truck, garbage truck, ambulance and sweeper were split off the
  finished close-ups afterwards, by `driver_doors/`. The shipped GLBs have them; a fresh build does not. The scripts
  there and in `garbage_truck/join/` (the garbage truck's normal tiers) are kept as a record of how it was done and
  name working folders that are not in the repository.

## As built: renderer (`RENDER-65`)

**As built (2026-11-22).** Stage 1a: models, paint, tiers and the night lamps; the data layout
and the shader are ready for brake lights, indicators and steered wheels (`RENDER-66`), which
only fill values.

### Catalogue

`rust/game/src/nodes/sim/render/vehicle_catalogue.rs`, rebuilt whenever packs load
(`SimCore::rebuild_vehicle_catalogue`, O(vehicle assets)): the models sorted by qualified asset
id, and the **looks**, one per model and albedo variant. A car's bucket key is `look * 4 + tier`
(a `u8` holds 64 looks). Per model: tier files and switch distances (the `[[lods]]` starts),
wheels and lenses, the palette (linear colour) and its cumulative weights, and `tow`, `eye` and the
model indices of `towed` ([the drawn train](#as-built-the-drawn-train-render-101)). Presentation only:
the simulation never reads it, nothing of it is saved, and a revision number counts rebuilds.

GDScript reads it once a revision (`SimulationNode.get_vehicle_catalogue`): per look the tier
files, tier starts, maps, `paint`, palette, wheel centres, the right-hand low-beam and tail lenses
and the size. The `is_truck` flag selects the [engine sound](sound.md#traffic) across all tiers.

### Which look a vehicle gets

`VehicleCatalogue::pick_type(vehicle type, identity)`: a freight truck (vehicle type 4) draws from the truck
class (then van, then car, whichever has models), a delivery van (type 5) from the van class (then
car, then truck: the truck's 7.9 m body would reach into its neighbours in a van's 6 m place), any
other vehicle from the car class; the class `timber_truck` has the order timber truck, truck, van,
car, and a truck and trailer (type 6) asks for it; `peat_truck` has the same after its own and a bulk
truck and trailer (type 7) asks for it, so without the peat models it is the timber train; the towed and
off-road classes are never drawn by a pick; a hearse (type 8) draws from the models of the family
`hearse`, which no other vehicle draws, and as a delivery van without one; an ambulance (type 13) draws the
first model of the vehicle class `ambulance`, and as a delivery van without one; a splitmix64 hash of the identity picks the model by spawn
weight, the variant uniformly, the paint by palette weight (from a second mix) and a blink phase.
The identity is the parking vehicle handle when the car has one (moving and parked alike, so a car
keeps its look across the handoff), a hearse's or an ambulance's its building and bay, else the agent's render id. O(models of the class + paints), no
allocation. With the bundled pack every car is one of the seven car models by weight, every delivery van the
panel van, every freight truck the truck, about half of them `haulier`, and every truck and trailer the timber
truck with its dolly and trailer, or for peat the peat truck, half of them green, with the dolly and a
trailer of its own variant.
The saved model and colour bytes are no longer read. The vehicle type names that meant models are
gone; the freight types 4 (truck) and 5 (van) stay.

### Per-car data: 16 floats, 64 bytes

A row is the MultiMesh transform (12 floats) and one custom-data vector:

| Float | Content | Filled by |
| --- | --- | --- |
| `custom.x` | front wheel steer angle, radians, positive to the left | the snapshot's target, eased by the frame job ([`RENDER-66`](#as-built-brake-lights-indicators-reverse-lamp-and-wheels-render-66)) |
| `custom.y` | wheel roll angle, radians, positive rolling forward | the frame job, from the drawn travel |
| `custom.z` | the lamp bits, a whole number 0-255 | the snapshot |
| `custom.w` | the look word, a whole number: bits 0-5 paint index, 6-9 blink phase | the snapshot |

Lamp bits: 0 lights on (driving), 1 brake, 2 indicator left, 3 indicator right, 4 reverse,
5 high beam, 6 beacon (the driven ambulance and garbage truck, and the city's own sweeper and garbage truck at work and its ambulance out of its bay); bit 7 (128) is no lamp and hides the model's `load` part (`RENDER-101`),
0 on every vehicle but an empty truck and trailer. The snapshot writes the vector per posed car
(`RenderSnapshot::car_custom`, aligned with `car_transforms`); the smoothing carries it unchanged
into the drawn rows and compares it in its untouched-bucket test, so a car at rest uploads
nothing and a changed word uploads once. Parked rows carry the paint with every lamp bit zero.
Vehicle MultiMeshes keep `use_colors = false` and set `use_custom_data`; the shadow twins and
the parked slots take the same rows.

Why two whole numbers and not one (`RENDER-70`): the Compatibility renderer keeps instance custom
data as half floats (Godot 4.7.2's GLES3 `MultiMesh`), which hold whole numbers exactly only up to
2048 and turn anything past 65504 into infinity. One 18-bit word lost its lamp bits above 2048 and
became infinity for every blink phase from 4 up; split, each value stays below 1024 and is exact
in both renderers. The steer and roll angles lose only precision there (a roll in `[0, 2π)` keeps
about a quarter degree).

### Tiers

The snapshot already measures a posed car's distance to the eye for the draw distance; the same
squared distance picks the tier against the model's squared starts (`VehicleCatalogue::tier`,
one comparison chain per posed car, no new pass, no state). There is no hysteresis: the tier is a
pure function of the distance, and a car that changes bucket keeps its smoothed pose (the
smoothing keys cars by render id across buckets). The ground solve takes the bucket's model.

Parked cars (`RENDER-69`, [as built](#parked-cars-at-their-own-tier-render-69)): the parked
layer registers a look's four tier meshes as four buckets (`ParkedLayer`, `stream_node.rs`
`register_parked_mesh`) and writes a chunk's cars of that look into each. Each tier's material
keeps only the cars whose own distance from the main camera is in the tier's half-open band
(`tier_band_m` in the body shader; the moving cars' rule, so a parked and a moving car at the same
distance draw the same tier) and collapses the others in the vertex stage; each batch's visibility
range is the band widened by the batch's reach, so the engine skips only batches none of whose
cars can be in the band. The two near tiers split a chunk by 128 m cells. No work a frame; a
changed chunk uploads its rows four times.

### Mesh loading and the reader

GDScript loads each tier through Godot's glTF importer, as building meshes are
(`godot/scripts/renderers/vehicle_resources.gd`), after taking the images, textures and material
texture slots out of the GLB's JSON chunk: the body shader binds the maps itself, so the importer
decodes no texture and never tries to load a `keep` file as a resource. The tier is then turned
half a turn about `Y` (`x` and `z` negated exactly), and the `COLOR_0` ids move to the mesh's
`CUSTOM0` as one float, the three bytes as a whole number (`r | g << 8 | b << 16`, exact below
2^24, read in the vertex stage, so no interpolation touches it); the mesh keeps no `COLOR`
(`RENDER-70`). The Compatibility renderer multiplies a shader's `COLOR` by the instance colour of
a `MultiMesh` even when it has no colours: its GLES3 storage reserves the colour beside the custom
data and never writes it, so the ids came out as zero (the custom data's raw bits for a moving
car) and every body drew unpainted. Forward+ multiplies only with instance colours on, which is
why the bug showed in Compatibility alone. One float and not four bytes because the same GLES3
storage reads only the first component of a byte or half `CUSTOM` format (its size is the
format's bytes over four), so RGBA8 lost surface and paint there; the float formats are read
whole. The lamp glow quads carry their colour and radius in `CUSTOM0` (RGBA float) for the same
reason. Same vertex size as the colour bytes, same row size: no cost. The hand-written
GDScript GLB reader is gone (`RENDER-59`), and with it the `Color8` path the contract allowed
for it. `godot/tests/parking_test.gd` checks every tier of every bundled look: one body surface,
ids exact whole numbers in `CUSTOM0` with bytes in the allowed sets and no `COLOR`, wheel parts on LOD0 and LOD1 only, the low beams at `-Z`.

**Forward axis: not changed in 1a.** The runtime still points a car's `-Z` along travel, and the
models are turned at load, as the placeholder cars were. The planned `+Z` runtime touches the
snapshot, the off-lane and parked poses, the ground solve, the beam shader and the headlight pool
at once; 1a keeps all of them and converts once, in the catalogue (`turned`) and at load. The
contract's frame is unchanged; switching later is a contained render change.

### One body shader

`godot/scripts/shaders/vehicle_body.gdshaderinc`, compiled as `vehicle_body.gdshader` for every vehicle
and as `driven_closeup.gdshader` for the [close-up](#close-up-of-the-driven-vehicle), with the cloud shadow (`standard_light.gdshaderinc`),
rain, the street lamps' light and the draw fade (`agent_draw_fade.gdshaderinc`); bodies receive no
shadows, as before:

- vertex: the three bytes of `CUSTOM0.x` give part, surface and paint; a wheel vertex (part 1 to 8)
  and its normal are rotated about the wheel's centre (a uniform array per model), roll about
  the model's `X`, then steer about `Y` for a steering wheel; the lamp gain of the vertex's
  surface comes from the lamp bits, the night value (sun 4 to -2 degrees) and, for indicators,
  a blink of 90 flashes a minute on the wind clock (`weather_wind.x`, which stops while the game
  is paused and keeps normal pace above normal speed); the palette colour by the paint index,
  white for a `paint: false` variant;
- fragment: albedo, times the paint where `B` is 255; ORM; the optional normal map; emission
  times the lamp gain. Glass and every surface without a lit lamp have gain 0: glass draws
  opaque as painted, and the cabin picture stays dark.

A moving car at night lights its tail, tail-and-brake (half), low-beam and marker lenses; brake,
indicator and reverse lenses light by their bits at any hour; a parked car, and a truck standing in
its dock, none.

### Lamps at night

The night layers of [`RENDER-26`](#vehicle-models-and-lamps-render-26) stay, positioned from the
sidecar lenses instead of the measured table: the glow quads and the beam box take the right-hand
`low_beam` lens and the right-hand `tail_brake` lens (else `tail`), each the one of its group whose
facing points most along the nose (or the tail), mirrored for the left; the headlight pool takes
the same head lens. A lens's `facing` is a surface normal, not a beam: the glows face along the
vehicle's axis and the beams are aimed along it, as before.

### Ground support

Each model's ground support comes from its wheel facts (`VehicleCatalogue::ground_supports`): the
nine plan-box samples and a 3 x 3 grid over each wheel's contact patch (both tread edges and the
middle, under the centre and a quarter radius ahead and behind), 45 contacts for four wheels. The
GDScript vertex scan and the fixed five profiles are gone. `vehicle_ground_support_test.gd`
grounds both bundled models on a pitched and rolled grade with abrupt breaks: no tyre vertex is
buried, the lowest 0.3 mm under the 2 cm the solve lifts its support points (19.7 mm clearance).

### Cost

- CPU per frame: unchanged in kind, O(drawn cars). The snapshot adds the look pick and the tier
  comparison per posed car and fills one more bucket map; the smoothing copies four floats more
  per changed car and builds the 16-float rows only for buckets that changed. Rows are 64 bytes
  (48 before), a third more to upload for buckets that moved. Nothing allocates per frame once the
  buffers have grown.
- GPU per car: LOD0 2,990 triangles for the estate and 4,490 for the truck within its 53 m; 880 /
  1,398 to 100 / 176 m; 216 / 348 to 398 / 702 m; 40 / 60 beyond. The placeholder cars were
  2,032 to 2,476 triangles at every distance. The wheel and lamp work is a few ALU operations per
  vertex.
- Parked: four slots per chunk and look instead of one at first; since `RENDER-69` a far tier keeps
  one slot a chunk and look and a near tier one a 128 m cell with cars (1,758 slots on the 30k city
  instead of 256), and each car draws at its own distance's tier. Since `RENDER-99` a look with at
  most 32 cars in a chunk is not split.
- Not timed in this round (the owner batches timing); the prepared session is level F, see
  `TOOLS-41` in the roadmap's notes.

### Known limits of 1a

- Lanes queued cars 2.7 m apart (`CAR_LENGTH`) while the estate is 4.48 m and the truck 7.90 m
  long, so queued cars overlapped nose to tail; fixed by `TRAFFIC-38`, which landed with 1a.
- One car shape in many paints until the fleet is built.
- The tier pops at a band edge, without a cross-fade. Seen in stills at the switch distances
  (2026-11-22, the 428a413 pair, Forward+ and Compatibility, 13:00): at 30 m the estate's mirrors
  go (LOD0 to LOD1), at 100 m its grey rims take the body colour (LOD1 to LOD2), the truck's
  steps at 53 and 176 m are as slight; at 398 m (estate) and 702 m (truck) LOD2 and LOD3 read
  alike at 1080p. LOD3 has no wheels and a dark lower strip, visible only near.
- Parked tiers switched per chunk, by the distance to the chunk's batch centre, so a parked car
  beside the camera could stay on a far tier; fixed by `RENDER-69`.

## As built: brake lights, indicators, reverse lamp and wheels (`RENDER-66`)

**As built (2026-11-22, stage 1b, landed on `dev` 2026-11-22).** The values 1a left at zero are filled
from the simulation's state, drawn only: nothing is saved, nothing is written back, and no speed,
route or position reads them. The lamp bits and the steer target are a pure function of the state
the snapshot reads, so two runs draw the same bits and angles for the same tick
(`rust/game/src/nodes/sim/render/vehicle_signals.rs`); the drawn steer and the wheel roll are the frame
job's, like the smoothed pose (`car_visual.rs`).

| Value | Rule | Computed in | Bound per posed car |
| --- | --- | --- | --- |
| Brake (bit 1) | below | the snapshot, LOD0 to LOD2 | the speed pass's own reads: O(log cars in the lane), near a lane end the planned connector and one entry-slot test |
| Indicators (bits 2, 3) | below | the snapshot, within 100 m of the eye | O(1) plus one or two lane samples, O(log lane points); near a lane end the planned connector |
| Reverse (bit 4) | a truck drawn tail first in a yard manoeuvre | the snapshot | O(1) |
| Steer target (`custom.x`) | below | the snapshot, LOD0 and LOD1 (the tiers with wheels) | two lane tangents, O(log lane points) each |
| Steer drawn, roll (`custom.x`, `custom.y`) | eased and integrated | the frame job's existing loop | O(1), two floats per drawn car |
| Blink | 90 flashes a minute on the wind clock | the shader | none on the CPU |

**Brake.** A car on a live lane brakes when the next tick's speed update would slow it or it
stands: its speed is at most 0.05 m/s, or one of the speed pass's braking caps (a junction
approach, a connector's blocked exit lane, a blocked planned lane change) is below its speed, or
its IDM acceleration is below -1.0 m/s². The pass's caps and IDM step are shared code
(`AgentSystem::speed_outlook`, `idm_acceleration`), read on the lane buckets the last tick rebuilt
after its movement, so they are what the next tick reads. The -1.0 m/s² margin keeps a car that
follows at a steady gap, whose acceleration hovers about zero, dark: a memoryless rule cannot flicker
there, and needs no hold time. A car off every lane brakes while it waits to join its lane (the
lane-attach hold, or an egress car within 0.5 m of its lane point). Braking is read from the state,
not from a speed change between snapshots, so it is not a snapshot late.

**Indicators.** Left or right, never both (no hazard state fits yet, below):

- during a lane change, toward the target lane;
- on a road lane, from 40 m before its lane end, or 3 s of its speed when that is farther, toward
  the bend of its planned connector, and on that connector to its end. A connector bends when its
  first and last tangent differ by 25 degrees or more; a U-turn takes its side from its chord;
- roundabouts: no signal entering the ring or circulating, the exit's bend side leaving it (a
  connector at a node with a ring edge that does not lead onto the ring);
- within the same lead of its detach point, toward the door of the building it drives to;
- pulling out (egress or the lane-attach hold), toward the way it turns onto its lane when that
  turn is 25 degrees or more, else toward the lane point when it lies 0.5 m or more to a side (out
  of a kerb bay);
- pulling in, toward the side of its lane it has left, until it faces 60 degrees from the lane;
- none while reversing.

**Reverse.** A truck whose yard pose is reversed (`yard_pose_reversed`: backing out of a dock, or
into a `tail_in` one) while it pulls in or out off the lane. Resident cars never back up.

**Steer.** On a lane, the signed angle between the path's tangents at the front and the rear axle
(the means of the steering and the fixed wheels' centres from the facts): an arc of radius `R`
gives `L / R` for a wheelbase `L`. Past its lane's end the front axle reads the lane the car takes
next (its planned connector, or a connector's exit lane), so the wheels turn in before the
connector, not when the car's centre reaches it. During a lane change both tangents are the
S-curve's. Off a lane, `atan(L κ)` of the drawn arc's curvature `κ` (`PARK-29`, 0 on a straight
leg), negated for a vehicle backing. Clamped to 35 degrees (the contract's wheel clearance) and
rounded to a quarter of a degree, with zero as `+0.0`: a car on a straight or a steady curve gives
one value tick after tick. The frame job eases the drawn steer toward the target at the body's
rotation rate (18 per second) and takes the target once within 0.002 rad, so the easing ends
exactly; a car is at rest only once its steer has settled.

**Roll.** The drawn origin's travel along the nose (the runtime's `-Z`) over the model's wheel
radius (the first wheel's; the pilot pair's wheels are one size each), added each frame and wrapped
to a turn: it stops with the drawn pose (paused, queued), runs backward when the car backs, and
follows any game speed. It carries on across tier and bucket switches and a change of height owner
(lane to off-lane); a car first drawn starts at zero, as a parked row has it. Not quantised: it
changes only while the pose does, and a resting car's row is copied, so it never churns on its
own.

**Parked and standing.** Parked rows keep every lamp bit zero, steer and roll zero, as in 1a: no
work a frame. A truck standing in its dock (`AtDock`) is drawn with every lamp bit zero and
straight wheels.

**Uploads.** The untouched-bucket test compares the snapshot's steer target and lamp word, and a
car's rest includes a settled steer, so a resting or steadily queued car uploads nothing; a lamp
bit that changes uploads its bucket once. The indicator blink needs no upload. Measured
(2026-11-22, the prepared 10k city, 1,190 frames at normal speed after 10 of warm-up, the release
library test `vehicle_rows_uploaded_on_a_prepared_city`, each frame drawn through the agents' frame
job twice, with 1b's values and with stage 1a's): a street view (eye 25 m up, a 300 m box) draws
28.7 cars a frame, of which 3.6 brake, 1.7 indicate and 1.1 steer; a district view (300 m up, 2 km)
826.6 cars, 8.6 braking, none indicating or steering (all on LOD2 and LOD3). Both views upload the
same buckets and rows as 1a, 5.2 and 6.0 buckets with 28.7 and 826.6 rows a frame: every drawn
bucket holds a moving car, so it uploads each frame either way, and the new values add no upload.

**Left out.**

- High beam stays off: an honest rule needs the oncoming lanes' buckets and on and off distances
  kept between frames (presentation memory), and only its lens would show without the beam layers;
  it stays with `RENDER-67`.
- Hazard lights: no state fits. A truck standing at a dock is parked (engine off, lamps dark), and
  a car stuck in gridlock is waiting, not broken down. Left for a breakdown or emergency state.
- No early indicator before a lane change starts: the simulation has no planned-change state.

**Tests.** `vehicle_signals/tests.rs` (brake for a braking, a standing and a queued car, dark for a
cruising and a steadily following one, and for an off-lane car in the attach hold; indicators on a
left and a right connector, a straight one and both lane changes, none beyond 100 m or on LOD3;
steer `L / R` with its sign on a known arc, zero on a straight, the lock, none on LOD2, the arc rule
forward and backing; the same state draws the same bits, angles and custom data);
`car_visual/tests.rs` (roll follows the drawn travel through speed changes, a tier switch and a
change of height owner, stops exactly and uploads nothing at rest, runs backward backing, restarts
when a car is drawn anew; the steer eases and settles); `docks/backs_in.rs` (a truck backing into
a `tail_in` dock shows the reverse lamp and no indicator, stands with every lamp dark, and leaves
forward without it).

## As built: the drawn train (`RENDER-101`)

**As built (2026-12-23).** A truck and trailer
([`TRAFFIC-50`](#truck-and-trailer-in-its-lane-traffic-50)) is one agent at its truck's centre. Its
dolly and trailer are presentation only: the agents' frame job keeps two points a drawn train
(`rust/game/src/nodes/sim/render/train_follow.rs`), never saved and never read by the simulation. The
bundled pack's timber truck, dolly and trailer draw it, and for a bulk load (type 7) the peat truck and
trailer on the same dolly, 24.805 m coupled.

**The follow.** After the frame's cars are smoothed, solved and recorded, for each drawn truck whose
model has `towed`, dolly first, then the trailer from the dolly's `tow`:

- `H` is the leader's tow point in the world, `P` the follower's kept point on its axle at its eye's
  height, `L` its `eye.z`: `nose = normalize(H - P)`, `P = H - nose * L`;
- the follower stands at `P` less the eye's height along its up; its up is the truck's, made square to
  the nose (two Newton steps for the length, no root: a rotation to 1e-6 up to 10 degrees between
  the truck's and the follower's pitch, to 0.2 % at 30);
- first seen, after a jump of the hitch past the smoother's 80 m, on a rebuilt catalogue or with `H`
  on `P`: straight behind its leader.

It cuts corners as a real trailer does, on lanes, connectors, lane changes, gate turns and yard ways
alike, and needs no ground solve: the points trail the truck's grounded hitch. A step lags by half
its angle `a`: on a circle of radius `R` the axle settles on `r² + 2 L r sin(a/2) = R² - L²`, so at 0.2 m
a frame the trailer runs up to 86 mm further inside than `sqrt(R² - L²)`.

**Rows.** A follower is a row of its look's bucket at the truck's tier (its own variant of the truck's
index, else its last), with the truck's roll, lamp bits and look word and steer 0. No pick draws a towed
class, so these buckets hold no car. Uploads, the draw fade and the shadow twins take them as cars.
The paint is an index: a train's models must list the same paints, or none.

**The load.** `custom.z` bit 7 hides part 9 in the body shader, moving and in the shadow passes. The
snapshot sets it for a type 6 or 7 vehicle whose shipment is `Returning`, found by a binary search:
O(log shipments), no allocation, one compare for any other vehicle. The peat units' boxes are closed
and have no part 9: a peat train looks the same loaded and empty. The bit works on any model with a
part 9, so it hides a forwarder's logs too; nothing draws a forwarder yet.

**Lamps.** A towed model without low beams gets no headlight glow, beam or place in the headlight pool,
only its tail glow; one without rear lamps (the dolly) gets no lamp surface. Its lenses light by the
truck's bits.

**Gate turn.** The class is drawn on a 10 m radius (a rigid truck 6 m), up to 4.15 m beside its lane; the
snapshot's early cull widens by that for this class alone. Drawn only.

**Rest and cost.**

| Case | Cost a frame |
| --- | --- |
| No truck of a train drawn | one test in the frame job; per snapshot, four bucket lookups a towing look |
| A moving train | 2 normalisations, 2 row writes (16 floats each), 1 map lookup |
| A resting train, its truck's bucket at rest | none; nothing is uploaded |
| A resting train beside a moving one in its bucket | 1 map lookup, 2 row copies, no normalisation |

A follower bucket is written only in a frame that changed a truck bucket feeding it, and the
follow is O(drawn trains) with every buffer reused. A train adds at most two buckets a tier. With the
timber train's models a train has 10,608 / 3,984 / 948 / 160 triangles by tier; the peat train has
7,188 / 2,948 / 740 / 116. A city
without a train draws what it drew: the drawn-product hashes of the 10k city are identical in eight
views of 300 frames. The frame job's time with 1,000 drawn trains is not measured yet (the ignored
release test `a_thousand_drawn_trains_in_the_frame_job` prints it).

**Limits.** The follow takes one step a frame, so at 32x the cut in a corner is coarse. A
truck that enters the view mid-turn has its trailer straight for the first metres. The camera cull
tests the truck alone; its 200 m padding hides that.

**Tests.** `train_follow/tests.rs` (the closed form on a 12 m hitch circle, the coupled lengths, closed
joints on a winding hilly way, first sight and snap, rest, counts and storage over 1,000 frames, shared
dollies, tier changes); `core/tests/parking/combination.rs` (an agent through the snapshot and
the frame job, and its load by shipment status); `gate_turn.rs` (the 10 m arc).

## Snapshot cost of the vehicle stage (performance round, 2026-11-22)

The F-level sessions of stages 1a, 1b and `PARK-31` read the 30k city's mean snapshot time per
frame 0.17 to 0.18 ms over `dev` (1x 0.805 to 0.971 ms, 32x 1.252 to 1.431 ms). A round on branch
`vehicles-perf` (on `park-31`) split that cost and removed what could go without changing a drawn
value.

**Split.** Per-phase timers in diagnostic builds only (not committed), on the `PERF-07` workload
(the prepared 30k city, the 2 km camera box with no eye, the bundled pack's catalogue), 8 workers
on the P-cores, alternated with a `dev` build carrying the same timers; means of two or three runs
of 900 frames at 32x and 1,777 at 1x, on a machine another session also used, so read the columns
against each other, not against the timing rows. The camera has no eye, so every car is posed at
the nearest tier: the worst case of the signals' work. 1,475 cars and 2,593 agents are posed a
frame at 32x, 57 of the cars off their lanes.

| Phase, ms a frame | `dev` 32x | `park-31` 32x | `vehicles-perf` 32x | `dev` 1x | `vehicles-perf` 1x |
| --- | --- | --- | --- | --- | --- |
| Posing | 0.63 | 0.69 | 0.69 | 0.48 | 0.45 |
| Bucket fill | 0.15 | 0.07 | 0.04 | 0.12 | 0.03 |
| Ground solve of off-lane cars | 0.27 | 0.41 | 0.41 | 0.20 | 0.32 |
| Parked chunks | 0.27 | 0.38 | 0.34 | 0.04 | 0.05 |

- Posing: the look pick, the tier, the signals (0.045 ms at 32x, measured by switching them off),
  the custom data and 88-byte instances (72 before).
- Bucket fill: two car buckets where `dev` had ten, each of which scanned every posed agent.
- Ground solve: 45 support points a model (the nine plan-box points and a 3 x 3 patch a wheel),
  where the headless `dev` grounded every car on the nine-point fallback profile. In the game,
  `dev` grounded cars on their meshes' bottom vertices (up to 64), so the benchmark's `dev` row
  understated what the game paid.
- Parked chunks: three look picks for each car of a rebuilt chunk (about 12,900 picks a frame at
  32x), and the parked ground solves on the same 45 points.

The gate turn's test and the wider off-lane cull box measured nothing (switched off, the posing
time did not move); no off-lane car keeps its pose bit for bit from one frame to the next at
either speed, so a ground-solve cache would never hit.

**Changes** (drawn products bitwise equal, below):

- The look pick's three 64-bit divisions became a widening multiply by a reciprocal fixed when
  packs load, with at most two corrections (`Divisor`, exact for every divisor); a rebuilt parked
  chunk picks each car's look once, and its ground model alone (`ParkedLooks::ground_model`).
- Each posing task sorts its agents' bucket codes with their slots, and a bucket copies its run
  from each task in agent order: O(posed agents) plus a binary search a task and bucket, where every
  bucket scanned every posed agent. Memory: 4 bytes a posed agent, kept with the task's buffer.
- The steer samples only the lane tangent (`sample_lane_tangent_at`, bitwise the tangent of
  `sample_lane_pose`), one position sample less a tangent.

**Proof.** `vehicle_products_on_a_prepared_city` (release, ignored) hashes every snapshot's drawn
products (each car bucket's rows, custom data, render ids and ground flags, the walkers' rows, the
draw cuts and the newly published parked chunks' rows) for 300 frames at 32x from four views (the
`PERF-07` camera with no eye, a street eye, a district eye, play height), first with the city's
catalogue, then with none:

```bash
METRUM_PERF_RESIDENTS=30000 METRUM_PERF_CACHE=<snapshot cache> RAYON_NUM_THREADS=8 \
  "$TEST_BINARY" nodes::sim::core::populated_city::frame_budget::vehicle_rows::vehicle_products_on_a_prepared_city \
  --exact --ignored --nocapture --test-threads=1 2> "$ARTIFACTS/hash-30000.log"
```

Every hash of the 10k and 30k cities (2,400 a city) equals the one the `park-31` code gives with
this test added; two runs of one build agree. `SIM-02` envelope and determinism records equal the
`park-31` binary's.

**Timing** (level F, 2026-11-22 05:22, the same boot as the stage sessions, 8 workers on the
P-cores; control the `dev` build of daab78d4c, branch the `vehicles-perf` code):

```bash
./run.sh --timing --level F --control <dev $TEST_BINARY> --branch "$TEST_BINARY" --base dev \
  --k22 --artifacts "$ARTIFACTS/timing-F1"
./run.sh --timing ... --artifacts "$ARTIFACTS/timing-F1" --rerun p07-5-ctl   # the 1x control
```

The cached 1x control row was the noisy one of the stage 1a session (13 frames over 8 ms), so it
was timed afresh.

| 30k, mean a frame | `dev` | `park-31` (its session) | `vehicles-perf` |
| --- | --- | --- | --- |
| Snapshot, 32x | 1.260 ms | 1.431 ms | 1.402 ms (+11.3 %, WORSE) |
| Snapshot, 1x | 0.849 ms | 0.971 ms | 0.977 ms (+15.0 %, WORSE) |
| Frame, 32x | 4.306 ms | | 4.438 ms (+3.1 %) |
| Frame, 1x | 2.087 ms | | 2.224 ms (+6.6 %) |

Acceptance passes (1x: 5.05 / 5.31 ms worst unpreempted frame, p99.9 3.85 / 3.88 ms; 32x within
the `PERF-17` exception as `dev`); K22 commit 6.94 ms against 6.61. The changes take 0.03 ms off
the 32x snapshot in these rows (0.07 ms at 32x and 0.025 ms at 1x in the alternated diagnostic
runs). What is left is mostly the support points (0.13 ms at 32x and 0.07 ms at 1x in the
diagnostic runs, below), then the posing's own work for the signals at the nearest tier (about
0.05 ms at 32x).

**What remains, and why.** The support points. Each off-lane car's ground solve and each parked
ground solve reads its surface at every point, an exact road or graded-surface query, and the 45
points of 1a are five times the fallback's nine. Measured with the points per wheel switched in a
diagnostic build (the same workload, two runs each, means of the snapshot a frame):

| Points a model | 32x | 1x |
| --- | --- | --- |
| 45: nine plan-box points, 3 x 3 a wheel (as built) | 1.477 ms | 0.861 ms |
| 21: nine, three a wheel along its centre line | 1.387 ms | 0.819 ms |
| 13: nine, one a wheel under its centre | 1.344 ms | 0.790 ms |
| `dev`, the nine-point fallback (other runs) | 1.333 ms | 0.774 ms |

Fewer points per wheel lower the solve in proportion and change drawn heights where a tyre's patch
spans a kerb or a grade break, which is why the patch exists; the choice is the owner's. With no
eye the signals run for every car on the nearest tier; with the game's eye the brake rule runs only
within the LOD2 range and the indicators and steer within 100 m.

**Second round: the ground solve, exact** (2026-11-22, same branch). The 45 points stay and every
solved pose stays bit for bit; only the work per point changed. The solves a `PERF-07` run makes
at 32x (900 frames) were recorded in a diagnostic build and replayed on one thread against the
round's starting code:

| A solve, replayed serially | Off-lane car (57 a frame) | Parked car (8.3 a frame) |
| --- | --- | --- |
| Before | 25.2 µs | 29.9 µs |
| Graded-surface gather (`gather_near`, the 64 m cap's seams and sites) | about 10 µs, 0.92 a solve | 10.2 µs, 1.0 a solve |
| Points: on a road / on the ground | 11.6 / 33.5 | 2.9 / 46.1 |
| Lattice deltas evaluated, before -> after | 110.8 -> 36.2 | 138.4 -> 39.8 |
| After | 16.7 µs | 19.2 µs |

- The points of one solve fall on about a dozen `GL0` cells (a tyre's 3 x 3 patch on one or two),
  and each ground point evaluated its triangle's three lattice deltas afresh, about 0.1 µs each over
  the window's listed seams. The graded query scratch now keeps the deltas of its current
  preparation (`DeltaMemo` in `terrain/graded/query.rs`): 256 slots direct-mapped by the low four
  bits of each lattice index, so no two points of an 8 m block evict each other, stamped so that
  forgetting is O(1); forgotten wherever the prepared inputs are replaced. A delta is a pure function
  of the lattice point and those inputs, so a kept one is the value a fresh evaluation gives. 7 KB a
  query scratch (one a thread), no allocation; every graded consumer reads through it.
- The scratch also keeps the query index's last quiet-tile answer, by index identity, generation
  and tile: one ordered-map lookup a solve where it was one a ground point.
- The off-lane solve's parallel loop kept a minimum split of 32 cars from the nine-point profile;
  a bucket flags a few dozen of its cars, scattered in agent order, at microseconds each, so the
  minimum is gone (stolen halves split down to single cars). Products are unchanged: each car is
  solved alone.
- Not done: a parked-pose cache per (place, model). The recorded run made 7,474 parked solves on
  7,402 distinct places, so it would almost never hit. Snapping the gather to an 8 m grid so that
  neighbouring cars share it read the same values but cost more (a wider window, no sharing in
  practice): 0.06 ms worse at 32x.

The diagnostic phase timers (alternated runs, same build, means of two; snapshot a frame):

| `PERF-07` 30k | Off-lane ground | Parked chunks | Snapshot |
| --- | --- | --- | --- |
| 32x, before | 0.439 ms | 0.350 ms | 1.497 ms |
| 32x, kept deltas and tile | 0.343 ms | 0.294 ms | 1.374 ms |
| 32x, and no minimum split | 0.291 ms | 0.303 ms | 1.336 ms |
| 1x, before | 0.331 ms | 0.054 ms | 0.866 ms |
| 1x, all three | 0.217 ms | 0.037 ms | 0.752 ms |

The gather is now the largest part of a solve: about 0.6 ms of work a frame at 32x across the
workers, nearly all of it copying the sites and walking the road pieces' seams within the 64 m cap
of the car, which the graded surface needs for an exact value anywhere in the window. The signals'
0.05 ms at 32x is the brake, indicator and steer rules themselves (the speed pass's outlook, lane
samples, the planned connector), run for every car because `PERF-07` has no eye; nothing in it is
repeated work.

**A standing car's solve kept** (`PERF-33`, 2026-11-24). The rounds above found that a moving
off-lane car never kept an identical pose from one frame to the next; since `PARK-32` many stand
(in their bay waiting their turn, in the leaving line, at the mouth waiting to cross). The
snapshot's pose scratch keeps each car bucket's solves of the last snapshot by render id, and a
car whose inputs are bitwise those of its last solve takes the kept rows: the drawn position and
heading, which solve the camera's distance picks, under the same stamp (world epoch,
`vehicle_ground_generation`, the full-detail radius, the catalogue revision). The solve is a
pure function of those, so the products are a fresh solve's (`vehicle_products_on_a_prepared_city`
hashes equal at 10k and 30k). 72 bytes a drawn off-lane car in each of two lists, storage kept.
Agent instances at 30k 32x: 0.719 to 0.689 ms a frame, 1.304 to 1.240 at the departure waves (the
probe build, means of two); the whole snapshot 1x mean -7 % in the timing rows
([`entrance_and_exit.md`](entrance_and_exit.md#lanes-to-cross-park-32-as-built), item 15).

**Proof.** `vehicle_products_on_a_prepared_city` (above): all 2,400 hashes of the 10k and 30k
cities equal those of the first round's build. The replay compared every recorded solve with the
memo on and off: equal. `SIM-02` envelope and determinism records equal the `park-31` binary's.
The graded tests read two worlds in turn through one scratch at the same lattice points
(`kept_lattice_deltas_go_with_their_preparation`), and in debug builds every indexed query is
still compared with an index-free reference on its sampled points.

**Timing** (level F, 2026-11-22 06:36, the same boot, 8 workers on the P-cores; control the `dev`
build of daab78d4c as before, branch this round's code):

```bash
./run.sh --timing --level F --control <dev $TEST_BINARY> --branch "$TEST_BINARY" --base dev \
  --k22 --artifacts "$ARTIFACTS/timing-F2"
```

The 1x control row came from the cache: the fresh 05:43 rerun of the same `dev` binary in another
session of this boot (mean 2.098 ms, acceptance passing), not the noisy row the first round
replaced. The session's first 32x control row calibrated against the cache (+0.0 % mean).

| 30k, mean a frame | `dev` | `vehicles-perf`, first round | `vehicles-perf`, second round |
| --- | --- | --- | --- |
| Snapshot, 32x | 1.251 ms | 1.402 ms | 1.252 ms (+0.1 %, level) |
| Snapshot, 1x | 0.853 ms | 0.977 ms | 0.827 ms (-3.0 %, level) |
| Frame, 32x | 4.277 ms | 4.438 ms | 4.298 ms (+0.5 %, level) |
| Frame, 1x | 2.098 ms | 2.224 ms | 2.079 ms (-0.9 %, level) |

Acceptance passes (1x: 5.11 ms worst unpreempted frame, p99.9 3.66 ms; 32x within the `PERF-17`
exception as `dev`); K22 commit 6.58 ms against 6.80. The stack's snapshot is level with `dev` at
both speeds with the 45 support points, so the points table above is no longer a cost choice.

## Landing timing (level L, 2026-11-22)

`TOOLS-41`, `TOOLS-42`, `RENDER-65`, `RENDER-66` with the performance rounds, `PARK-31`,
`TRAFFIC-38` and `PARK-30` landed on `dev` together. One merge fix came with them: the parked
layer's bay paint keeps its 12-float rows beside the cars' 16-float rows with custom data.
Before the session, on the landing's head: `./run.sh --test` passes; the `SIM-02` envelope and
determinism records equal `TRAFFIC-38`'s own records (the vehicle stack and `PARK-30` are
simulation-neutral); `vehicle_products_on_a_prepared_city` gives the same hashes in two runs.

Session 2026-11-22 10:18-10:29, eight performance cores and eight workers, nothing else running,
no build during it. The control is the `dev` build of `daab78d4c` that `TRAFFIC-38` was timed
against, on its own city (one border trunk per 10,000 residents); the branch prepares and times
its own v12 city. Read the rows as the cost of the landing on its own city.

```bash
./run.sh --timing --level L --control "$CONTROL_TEST_BINARY" --branch "$TEST_BINARY" --base dev \
    --k22 --artifacts "$ARTIFACTS/timing-L"
./run.sh --timing --artifacts "$ARTIFACTS/timing-L" --rerun contract-1-ctl
```

Reused by the runner's rules from this boot's level F session of the same control: its 30k 1×
day and K22 row (calibration on the first control 32× run: +0.1 % mean, +0.6 % p99, +0.3 %
p99.9). The control's contract row is cache-only at L and was timed with the rerun above.

| Row | Control | Branch | Acceptance | Reading |
| --- | --- | --- | --- | --- |
| 30k 32×, C B B C: mean / p99 / p99.9 / worst unpreempted, ms | 4.283 / 6.364 / 7.365 / 8.225 | 4.235 / 6.193 / 6.817 / 7.361 | `PERF-07`, `PERF-17` the known exception | level on every metric; worst unpreempted frame and slot component better; both branch runs pass, the control one pass and one exception |
| 30k 32× snapshot / agent component, ms | 1.245 / 1.965 | 1.258 / 1.949 | | level |
| 30k 1×, control one day (reused), branch two: mean / p99 / p99.9 / worst unpreempted, ms | 2.088 / 3.290 / 3.625 / 5.286 | 2.073 / 3.278 / 3.673 / 4.428 | `PERF-07` | passes on every day; level, worst unpreempted better |
| 30k 1× snapshot / agent component, ms | 0.849 / 1.152 | 0.834 / 1.156 | | level |
| `load_s` (30k 32× and 1×) | 2.284, 2.260 | 2.282, 2.290 | | level |
| K22 30k: click-to-ack / commit, ms | 6.86 / 6.82 (reused, level F 03:43) | 7.50 / 7.47 | | one run a side, reported; `TRAFFIC-38`'s branch alone read 8.00 / 7.97 on its own city in its L session |
| Economy contract, hour means: baseline 10k / 30k, fiscal 10k / 30k, ms | 0.91 / 3.23 / 6.26 / 13.79 | 0.93 / 2.99 / 6.03 / 12.06 | the contract's limits | level or better; no time limit fails |
| Economy contract, work-count limits | baseline `buyer_sites_built`, `staffing_trials`, `supplier_searches`, `supplier_routes`, `job_search_keys` (the known five) | fiscal stress `job_search_keys` 7,707 -> 41,262 (limit 3.28×) | | the fixture's: the control's 30k count is the same (41,295) but its 10k city searched 15,353 keys, so its ratio stays inside; the v12 cities no longer fail businesses, which clears the baseline five. The branch's counts equal `TRAFFIC-38`'s own L session's except `cch_point_searches` (worker schedule) |

No verdict row reads worse.

## Hearses at home (`ECON-74`)

**As built (round CH-S1, 2026-12-25, on a branch, not landed).** Every vehicle is a real vehicle with a
parked copy: each loading bay of a cemetery whose hearse is not out draws a hearse with the parked cars.

- The bay's dock row goes on its chunk's parked list (`ParkingSystem::set_dock_parked`) without a
  vehicle or an agent, so the parked chunk, its look, tiers, cells, shadow and draw distance are a
  parked car's. One slot test in the list, no scan. Derived, never saved.
- It stands where the driven one stands in the dock (`dock_stand`: the route's end, along its last leg,
  turned about in a dock it backs into), on the ground as any parked car, and both are drawn by the
  bay's identity (`hearse_identity`), so nothing changes at the handoff.
- `SimCore::show_changed_yards` puts it there and takes it away, for the cemeteries whose hearses or docks
  changed ([cemeteries](economy.md#cemeteries-econ-74)). A hearse that leaves or returns rebuilds its
  chunk once; fourteen bays are fourteen rows a tier. A city without a cemetery has none of it.
- A hospital's [ambulances](economy.md#the-ambulances) (`CIV-04`, round ILL-3d) stand in their bays by the same
  steps, marked by their hospital (`Hospitals::take_changed`).

## Forest machines (`ECON-82`)

**As built (landed 2026-12-26).** Each forest area shows a harvester and
a forwarder standing still in its [newest cut](economy.md#forestry-econ-82). Decoration: no agent, no
trip, no yield, nothing in a save.

- They belong to no bay or dock, so they are **standing vehicles** (`parking/standing.rs`): a second
  list in the parking chunk beside its parked cars, a row each of type, identity, load shown, place,
  heading and cached pose, and no place row, which a save would hold. The rebuild, ground solve and
  invalidation are the parked cars', so look, tiers, cells, shadow and draw distance are too. The
  module holds no rule of the forest; a world without one pays an emptiness test a rebuilt chunk.
- `SimCore::show_forest_machines` places them at a snapshot when the day, the world, an area, a road, the
  water or the vehicle models changed, else after one compare. Only a chunk one appears in, leaves or
  changes in is built again. Each draws its own body class, or nothing where no pack has it.
- The forwarder shows its load in the odd half of the compartments, by hash (`LOAD_HIDDEN`).

## Parked cars at their own tier (`RENDER-69`)

**As built (2026-11-22, branch `park-tiers`, for review).** The owner saw parked cars drawn at a
coarse tier (wheels as flat boxes) with the camera right beside them, and zooming in never
helped; moving cars were fine. Cause: the parked layer drew a chunk's cars of a look in four
batches, one a tier, and gave each the tier's band as its engine visibility range. The engine
tests that range against the camera's distance to the centre of the batch's bounds, which for a
512 m parking chunk can be hundreds of metres from the car in front of the camera: the nearest
tier drew only within 30 m of that centre. In the 30k city a lot car 357 m from its batch's
centre drew LOD2 at 5, 20, 60, 200 and 600 m.

### The rule

- **Each car's own tier, in the vertex stage.** The body shader takes `tier_band_m`, `[begin,
  end)` metres of the car's own distance from the main camera (the fade's distance,
  `MAIN_CAM_INV_VIEW_MATRIX`, so the depth and shadow passes keep the tier the main view
  draws). A car outside the band collapses to its origin and rasterizes nothing in any pass. The
  parked cars' resources give each tier its own copy of the look's material with the tier's band
  (`vehicle_resources.gd` `tier_bands`), from the catalogue's tier starts, the last tier
  unbounded; the moving cars keep the default band, every distance. The bands tile the distances
  half-open in one expression evaluated alike for every tier, so exactly one tier draws a car:
  the one the moving cars' rule (`VehicleCatalogue::tier`, `d >= start`) gives it.
- **Batch ranges that never cut a car in its band.** Every car of a batch stands within the
  batch's reach (the farthest car origin from the bounds' centre) of that centre, so a car in the
  band has the centre within the band widened by the reach. The range is `[max(0, begin -
  reach), min(end, draw distance) + reach]`. The bay paint (one band, `[0, inf)`) keeps its range.
- **Near tiers by 128 m cells.** Shading every car of a chunk with the two detailed meshes
  whenever the camera is within the widened range would draw collapsed triangles for every car of
  the chunk (below), so the layer splits a near tier's cars by a fixed 128 m cell of the world
  grid the parking chunks share (four a side), a counting sort, stable, so a cell's cars keep the
  chunk's order; the far tiers keep one batch a chunk. A chunk still installs whole or not at all,
  through the same slot pool, size classes and refusal; `get_parked_drawn` names each batch's
  cell. Install `O(B log B + rows)` for a chunk's `B` batches (no allocation once the scratch has
  grown); no work a frame and no slot shown or hidden for the tiers.

### Choosing the split

`parked_tier_batches_on_a_prepared_city` (ignored, release) installs every parked chunk of the
prepared 30k city (64 chunks, 12,013 parked cars, three looks) into the layer against the recorder
once a split, and counts, over 124 cameras standing by parked cars at 2, 20, 60 and 200 m height,
the triangles the engine's ranges send to the vertex stage (every car of an admitted batch,
every direction):

| Cells a side, tiers 0 / 1 / 2 | Slots | Shaded triangles a camera | Batches admitted |
| --- | --- | --- | --- |
| 1 / 1 / 1 (no split) | 256 | 2.24 M | 60.5 |
| 4 / 4 / 1 (128 m) | 1,758 | 0.82 M | 62.1 |
| 8 / 4 / 1 | 3,808 | 0.77 M | 61.8 |
| 8 / 8 / 1 (64 m) | 5,858 | 0.74 M | 65.1 |
| 8 / 8 / 4 | 6,609 | 0.58 M | 95.6 |
| 16 / 16 / 1 | 13,708 | 0.72 M | 70.6 |

The cars' own tiers draw 0.44 M a camera; the old rule drew 0.48 M (cheap only because it drew
far tiers near). Then rendered: the 30k city paused, three poses round the car above (20 and 60 m
from it, a 200 m overview), gamescope headless at 1,000 Hz, eight performance cores, one row each
in the order control, none, 128 m, 64 m, 64 m, 128 m, none, control (2026-11-22 11:22-11:26;
the desktop was in use, 1-min load 7-10). GPU and render CPU are Godot's measured viewport times,
medians of 360 frames; install is the Godot side of installing all 64 chunks again with the same
rows (slots kept), from GDScript:

| Library | Slots | GPU ms (20 m / 60 m / 200 m) | Render CPU ms | Primitives (20 m) | Install all, ms |
| --- | --- | --- | --- | --- | --- |
| `dev` (control) | 256 | 2.43 / 2.65 / 2.71 | 0.44 / 0.54 / 0.62 | 20.7 M | 0.6 |
| no split | 256 | 3.43 / 3.54 / 3.32 | 0.49 / 0.78 / 0.76 | 39.2 M | 0.6-1.2 |
| 128 m cells | 1,758 | 2.56 / 2.75 / 2.77 | 0.47 / 0.62 / 0.71 | 22.9 M | 1.3-1.5 |
| 64 m cells | 5,860 | 2.50 / 2.67 / 2.73 | 0.51 / 0.73 / 0.76 | 21.8 M | 2.9-3.5 |

Each pair of rows of one library agreed within 0.03 ms GPU. The collapsed vertices are not free:
without the split the frame costs 0.6-1.0 ms more GPU. 128 m cells bring it to 0.05-0.13 ms over
`dev`, which drew far tiers near; 64 m cells save another 0.04-0.06 ms GPU but take 3.3 times the
slots (72 % of the pool's 8,192 at 30k, so a larger city could fill it and have chunks refused),
more render CPU (Godot culls per instance: `RENDER-60`'s caster cells cost render CPU for the same
reason) and twice the install time. 128 m cells are built. Installing one chunk again costs about
22 µs on the Godot side with them (9 µs on `dev`).

### A look with few cars is not split (`RENDER-99`)

2026-12-23. With ten looks instead of three or four a chunk holds few cars of each, so 128 m cells gave
almost every parked car a batch of its own in both near tiers: the 30k city (12,747 cars, 144 chunks)
asked for 16,162 slots of the pool's 8,192. Chunks were refused, so their cars were not drawn, and each
refused chunk was packed and sent again every frame (1.2 ms of the frame; `RENDER-100`). A look with at
most `SPLIT_ABOVE_CARS` = 32 cars in a chunk now keeps one batch a near tier, and the pool's limit is
16,384 slots. `parked_tier_batches_on_a_prepared_city`, ten looks:

| Split only above | 30k slots | 30k shaded triangles a camera | Install all | 10k slots | 10k triangles |
| --- | ---: | ---: | ---: | ---: | ---: |
| 0 (before) | 16,162 | 0.36 M | 18.5 ms | 5,504 | 0.24 M |
| 8 cars | 14,386 | 0.39 M | 15.2 ms | 4,578 | 0.28 M |
| 16 cars | 8,476 | 0.58 M | 10.1 ms | 2,644 | 0.46 M |
| **32 cars** | 4,096 | 0.79 M | 6.3 ms | 1,752 | 0.59 M |
| never | 4,020 | 0.79 M | 6.3 ms | 1,752 | 0.59 M |

At 32 this city splits almost nothing; a car park or a city with more cars a look still does. Rendered, the
same city running at 1x, unprofiled release builds in the order four looks, 16, 32, 32, 16, four looks
(gamescope headless, builds held; medians of 180 frames of the still view and of the 1.5 s zoom in):

| Cars | Still frame | Render CPU | GPU | Draw calls | Zoom in | Texture memory |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| four looks (the vehicle pack before) | 4.80, 4.80 ms | 2.46 ms | 3.31 ms | 4,305 | 5.84, 5.75 ms | 3,206 MiB |
| ten looks, before the fix (earlier the same night) | 7.42, 7.08 ms | | 4.95 ms | 4,545 | 8.0 ms | 3,335 MiB |
| ten looks, above 16 | 5.52, 5.49 ms | 2.86 ms | 3.54 ms | 4,721 | 6.56, 6.58 ms | 3,335 MiB |
| **ten looks, above 32** | 5.40, 5.32 ms | 2.78 ms | 3.62 ms | 4,748 | 6.64, 6.31 ms | 3,335 MiB |

16 and 32 read alike, so the one with half the slots is built. What is left of the new models' cost,
0.6 ms a frame, comes with 440 more draw calls and 130 MiB more textures.

### Proof

- `parked/tests.rs`: 600 cars over a chunk, three past its edges, the estate's bands; for
  cameras on rings at 0 to 2,600 m about five points, every car in a tier's band within the draw
  distance has its batch admitted by the engine's range test (failing on the old range); the near
  tiers' batches each hold one cell, the far ones one batch, a second install sends the same rows;
  a split chunk one slot short of the pool is refused with nothing sent, then fits, and its batches
  that leave free their slots. The draw-distance test now builds 16-float car rows.
- Stills, 30k city, gamescope headless, isolated profile, Forward+ and Compatibility: the lot car
  357 m from its batch's centre at 5, 20, 60, 200 and 600 m by day, at 5 and 20 m at 17:30 and at
  22:00. `dev` drew LOD2 at every distance (the engine's read-back: only the LOD2 batch's range
  held the camera); the branch draws LOD0, LOD0, LOD1, LOD2, LOD3. With only the drawn tier's
  batches shown, the car's crop (240 px square) is unchanged (0 % of pixels, 0.8-1 % at 20 m in low
  sun, a neighbour's shadow); with them hidden the car and its shadow are gone (3-94 %): no other
  tier draws it. Shadows follow each tier by day and in low sun; night unchanged.
- `parking_test.gd`: each tier's batches sum to the look's cars, and the tier materials' bands
  tile every distance.

## Drive mode

Tools > Drive lets the player drive one vehicle through the city in third person
(`godot/scripts/tools/drive_mode.gd`). A click on a road places the car in the lane on that side;
Esc or the gamepad's Start puts it away and gives the camera and the interface back.

- **Preparation.** Drive setup runs a step a frame behind a player's loading screen, which waits
  for it; after any other load it yields between steps on a 2.5 ms budget.
  Workers read the selected model, then other offered models when the car menu opens, including
  door geometry and texture mipmaps. Each close-up mesh lasts for one catalogue revision.
  Early selections wait for their own model. Placement still reads live obstacles and passengers
  change seats only when the car changes.
- **Presentation only.** The car is not an agent, and neither the simulation nor the save knows
  about it. The [traffic](traffic.md#external-vehicles) is told where it is, driven or left
  standing: cars wait behind it, pass it when the other side is free, and make room for the
  ambulance on a call. Where it holds up a driver though the street before it is free, they toot
  after 1.5 to 3 s and again after a pause (`impatient_drivers.gd`), but never at the ambulance, the
  sweeper or the garbage truck. The driven car itself is not stopped by the traffic.
- **Clock.** While the player drives or walks the simulation runs at 1x at most; pause and 0.5x still
  work. A faster speed from before comes back afterwards, unless they paused it (`_hold_clock` in
  `input_manager.gd`).
- **Collisions** (`godot/scripts/tools/drive_obstacles.gd`). A building is solid where its mesh
  has a wall 0.6 m above its ground (`get_building_part_rows` places the parts), so parking bays,
  paved yards and the ground under a canopy are open. Buildings, trees, large rocks, hedges,
  fences, yard props and lamp posts stop the car or scrape along it. A hard knock can tip a
  [garbage bin](#garbage-collection). Road signs and marker posts
  fall over and stand again when their road chunk is next built; the helicopter fells them too and
  flies on unmoved. A hedge
  takes the speed softly and its leaves shake round the knock (`hedge_knock` in `hedge.gdshader`).
  Stumps and fallen trunks stop the car too. Bushes are driven through. Deep
  water and the map's edge stop the car. The forest floor's loose stones are solid from 0.4 m up
  (`solid_stones_at`).
- **Other cars** are solid where they are drawn, driving and parked, read once a frame from the
  renderers' own rows. A knock counts the speed between the two and
  [pushes the other](#cars-give-way-to-a-knock-traffic-53).
- **Ground.** Off the road the car keeps less speed (`get_drive_ground`, `GROUND_SPEED_MPS`): about
  95 km/h on a lawn, a yard's grass or a verge, 35 in a meadow, 30 on a beach, 10 among a forest's
  trees and 8 in a mire; a truck 0.7 of that. Roads and paving slow nothing.
- **View.** The camera's vertical view angle is 60 degrees at rest (`VIEW_DEG`) and widens with the
  square of the speed: 66 degrees at 70 km/h, 71 at 100, 76 at 120 and 90 from 162 (`WIDE_DEG`). It
  starts narrower than the city's 75, near the chase cameras of driving games, because widening an
  already wide view hardly shows. The city's own angle is given back after the drive.
- **Drawing.** The car is one instance of the catalogue's nearest tier with the body shader's own
  per-car data, so its wheels steer and roll and its lamps, brake lights and indicators work as
  they do on traffic.
- **Rear lights.** The driven car's are two real spot lights without shadows and a wider, softer glow
  round each lens, brighter under braking. Traffic keeps the red drawn on the road, which costs no
  light but ends at a visible edge from close behind; the driven car's own material turns it off.
- **Motion.** A two-axle model without physics. The four wheels rest on
  `get_world_surface_height`; where that is a deck overhead or the ground above a tunnel, the car
  takes the road or open ground under its own height instead (`get_surface_below`), so it stays
  on the road it is on. Bare granite is ground too: wheels, feet and skids stand on its top as it is
  drawn. A tunnel's rock has neither: the car scrapes along it and turns with it.
- **Handling** is two axles with tyres, made easy to drive, and follows the vehicle's length. Up to 6 m it is a car,
  180 km/h at most; a longer one is a truck, 90 km/h at most, slower to gain speed, brake and turn.
- **Weight.** The front and rear tyres push the car aside by how far they slip, up to what the ground
  holds, and the car's weight about its middle has to be turned: a turn takes a moment to begin and to
  end, and the tail passes its line a little and settles. A slope pulls the car down. The body stands on its own springs over the wheels:
  it squats, dives, leans out of a bend and bounces over a kerb (`driven_body` in
  `driven_body.gdshaderinc`, for the driven car only).
- **Gears** (`godot/scripts/tools/drive_gears.gd`). Six gears and reverse, changed by themselves,
  with a dip in the pull at each change. The gauge at the bottom right
  (`godot/scripts/ui/drive_gauge.gd`) shows the revs, the speed and the gear.
- **Sound.** See [`sound.md`](sound.md#the-driven-vehicle).
- **Drifting.** On a dry road the handbrake in a bend breaks the grip. The stick then aims how far the
  car slides sideways, the accelerator holds the slide, and letting go of it ends the drift. The front
  wheels steer against a slide by themselves in part.
- **Gravel** (`get_step_ground`) holds about 80% of a road's grip and lets go early and gently. A car is
  steered as a rally car there (`LOOSE_*`): it turns in as on a road, the tail comes round over the next
  second to at most 28 degrees with the accelerator down and less without, and swings over for the other
  way. The handbrake throws the tail round to 50 degrees and more, and the accelerator carries that on.
  A sliding tyre digs in and holds more than a rolling one, so a slide pulls the car round the bend.
  A truck is not steered so. Braking takes longer. It sounds as loose ground, leaves no rubber and soils the car sooner.
- **In the air.** Over a crest the car flies on as it climbed, from 6 m/s up; the wheels reach 6 cm down for
  the ground first, so a kerb throws no one. In the air it neither steers nor pulls. The landing pushes the
  body down on its springs, is heard and felt, and counts as a knock for whoever rides along.
- **On its side** (`drive_tip.gd`). On the level the tyres let go before a vehicle tips. Sliding sideways at
  5 m/s or more into a ditch or a bank its wheels catch on it, by speed and steepness: it lifts two wheels and
  falls back, or goes over. It then lies on its side for 1.6 s and rocks back onto its wheels by itself.
  Nobody is hurt and nothing breaks; the pedals do nothing and nobody gets out meanwhile.
- **Banks.** The far side of a ditch, or any rise steeper than a kerb's over a third of a metre, takes
  speed, throws the body up and is heard. Straight across a roadside ditch costs about a quarter of it.
- **Tyre marks** (`godot/scripts/tools/tyre_marks.gd`). Sliding and locked rear tyres leave rubber
  on roads and paving, nowhere else. A mark stays for a minute and fades in half a minute; the
  newest 4096 pieces are kept.
- **Grooves in sand** (`sand_tracks.gdshader`, laid by the same script). On a beach every wheel
  presses a groove with raised rims and the tread's bars, wider and smooth where the car slides. The
  front wheels' grooves are drawn only where the rear wheels do not roll over them, and none under
  water. The groove multiplies the ground by the light its walls would take from the sun, so dry and
  wet sand keep their colour. Grooves stay two minutes; the newest 8192 pieces are kept.
- **Tracks on gravel** (the same shader, its own ring). Rolling wheels leave a faint line. Sliding or
  locked ones sweep a wide shallow one: darker packed earth in patches, loose stones along the rims
  and no tread.
- **Pressed plants** (`grass_tracks.gd`, `driven_press.gdshaderinc`). Grass, herbs, flowers, saplings
  and the forest floor under the car stand no higher than its floor, so none poke through it, lean
  away on both sides of it, and lie flat where its wheels rolled. The e-scooter parts them the same way,
  half a metre wide. They rise again after 25 to 45 seconds. A map of 0.25 m squares, 64 m
  across, repeats over the world and holds when and which way a wheel last rolled; squares are cleared
  as they come into it. A plant over 30 m from the car costs one distance test.
- **Lit kerbs** (`taxi_bay.gdshader`). The light at a stop finds its surface in the depth buffer, so it
  lies on road, markings and kerb as they are and follows their slope. A destination also has a
  chequered finish line across the lane, white and black.
- **Braking.** Standing on the brake locks the tyres within a sixth of a second: they screech and leave
  rubber, the nose dives and the camera surges towards the car. It stops from 100 km/h in about
  1.8 seconds. A light brake only slows it. The
  handbrake in a straight line stops it a little later; in a drift it slows the car less.
- **Car menu** (`godot/scripts/ui/car_menu.gd`). One row per look in the vehicle catalogue that
  has a close-up or is a truck, so a vehicle a pack adds with a close-up appears by itself, and the
  paints of a look that takes paint. Other vehicles are drawn for traffic only and are not listed. The choice
  applies at once to the car on the road.

### On foot

Tools > Walk puts a person where the click falls, seen from behind. The car menu lists a man, a
woman and a police officer after the cars, so the player can change to either at any time, and back.

- **Three parts.** `godot/scripts/tools/walker_body.gd` is the person: position, legs, what stops
  them. It reads no controls: `advance` takes a direction and a pace, so the game itself can steer one.
  `on_foot.gd` turns the player's stick into that direction and holds the camera. `drive_mode.gd`
  owns the entry, the keys and the car.
- **Controls.** The left stick walks as the camera looks (1.8 m/s), the bottom button or Shift jogs
  (5.2 m/s), the right stick or the mouse turns the view, up and down on the pad or the wheel set its
  distance. After 1.2 seconds without a turn by hand the view comes round behind a walker who turns.
- **The police officer** puts an arm up with the horn's button, silently. Nobody in the city takes
  notice yet.
- **Out of the car and in.** The right button or F stops the car and lets the player out by the left
  door, or by another side when that one is blocked. The car stays, solid, with its lamps off; the
  same button within 1.6 m of it gets in. Jobs wait meanwhile.
- **Legs.** A stride covers the ground its legs do (`stride_m`), so no foot slides; a slow walk has
  shorter strides, and standing brings the legs together. A walking
  cycle is 1.5 m for a man and 1.41 m for a woman, and its hips, knees and ankles bend as in a normal
  gait (`walk` in `tools/people/clips.py`). From 2.0 to 3.6 m/s a run takes over: 3.1 m a cycle for a
  man and 2.9 m for a woman.
- **Ground** (`drive_ground.gd`, shared with the car). They step up what the ground does within a
  step, slide along walls and rock, fall off an edge, wade to 0.75 m and swim where it is deeper
  (1.2 m/s, 2 m/s when jogging; `WalkerFigure.swim`): a breast stroke on the way, upright when they stop.
  Before a door they stand on its steps (`get_walked_surface`,
  [steps before a door](asset_editor.md#steps-before-a-door-render-149)).
- **Solid things** are the car's (`drive_obstacles.gd`): buildings, fences, hedges, rocks, trunks,
  lamp posts and cars. On the steps before a door the side of their landing is none. The view shortens in front of a building or a tunnel's rock.

### E-scooter

The car menu lists an e-scooter after the helicopter; whoever the player is on foot rides it from where
they are. The right button or F stops it and steps off, and it stays on its stand, solid, until they step
on again within a metre of it. It is `scooter.gd`, steered by `drive_mode.gd` with the car's controls.
The rider is the person on foot, so the view, the menu and the jobs treat them as walking.

- **Pace.** 25 km/h at most, 42 while the left shoulder button or Shift is held, softly up to it, less uphill, 4 m/s on grass and 2 on sand
  (`GROUND_MPS`, from `get_drive_ground`), and it rolls to a stop when let go. It turns within 1.2 m at low
  pace and leans into bends.
- **Handbrake.** The right shoulder button or Space locks the rear wheel: with the stick aside the tail
  comes round until the scooter points back the way it came, slowing as it slides, and it grips again
  when let go.
- **Weight and springs.** The left stick up and down shifts the rider's weight forward and back; pulling
  away and braking do so too. Both wheels are sprung: the deck dips and tips on kerbs, on uneven ground
  and as the weight moves. None of it changes how it steers.
- **Hop.** The right trigger or E held makes the rider crouch, and let go they hop with the scooter: 15 cm
  for a tap, 55 cm after a second, moving or on the spot. In the air there is no gas, brake or handbrake.
- **Kerbs** come from the ground read every 6 cm under the front wheel, with no list of their own: up to
  4.5 cm is not felt, a full kerb jolts the rider's knees and costs a little pace over a quarter of a second,
  and one over 21 cm is a wall. Down a kerb is only a jolt. A hop clears a kerb. Only a rise steeper than
  1.3 is a kerb: a ditch's bank (0.8) is a slope, ridden up at the pace it costs. A road's gravel shoulder
  answers with the slope it is drawn as (`RoadbedSystem::shoulder_drop_m`), not the roadbed's raised band,
  whose 0.12 m step at the white line threw riders off a Country Road.
- **Falling** (`scooter_fall.gd`). A kerb of 7 cm or more throws the rider off above 4.4 m/s met squarely and
  above 2.6 m/s met askew; so does anything solid met head on above 3.6 m/s, and a sign above 1.8 m/s, which
  falls to its own side while they and the scooter go past it on the other. They fly over the bars the nearest way with room, slide, get up, walk back and
  step on: 3 to 4 s, unharmed. `TUMBLE` in `walker_figure.gd` holds the poses.
- **Clothes** fly in the wind of the ride: UV.y of the figures says how loose a vertex hangs (`export.py`),
  and `person_near.gdshader` moves it by the pace (`WalkerFigure.blow`).
- **The rider** (`WalkerFigure.ride`) stands in one modelled pose; hands and feet are then held to the
  bars and the deck, so every size of person fits and the hands follow the steering.
- **Others.** The traffic is told of it as of the player's car, in its own small size; a car left standing
  is not told of meanwhile. Solid things and water over 0.3 m stop it. People: [below](#people-react-traffic-52).
- **The model** is built by `tools/scooter_model.py`, with nothing taken from elsewhere:
  `blender -b --factory-startup -P tools/scooter_model.py`.

### Water scooter

Tools > Water scooter puts the player on it where the click meets a lake deep enough to float it. The car
menu's last entry puts a water scooter in the nearest water deep enough to float it, within 120 m
of the player, facing out; with none there the player is told so. Out in deep
water the menu holds only the people, who swim, and the water scooter; whoever just came there from land by the same
open menu can still choose the rest and is back where they stood. The right button or F stops it and steps
off onto the shore within reach, or into the water, and it floats there until they step on again. It is
`water_scooter.gd`, driven by `drive_mode.gd` through the same calls as the e-scooter.

- **Pace.** 25 m/s at most, 50 km/h in about 2.5 s. Below planing speed the hull ploughs with its bow up;
  above it, it rides on top of the water and drags less.
- **Steering is the jet's.** With the throttle open the nozzle turns it hard and it slides wide, leaning
  into the turn; with it closed it hardly steers. Pulling back drops the bucket over the jet, which brakes
  it and then backs it.
- **Waves.** In fair wind the drawn surface is flat and its waves are only slopes, so `water_surface.gd` sums the same
  waves the water shader draws (`WaterWaves.drawn_waves`) into a height under the bow, the stern and both
  sides, larger than drawn so that they are felt, and lower in the lee of a shore. A storm's
  [swell](terrain.md#lake-waves-render-94) lifts the drawn water itself: the hull, a swimmer and the view ride
  it as high as it stands, and head-on at speed the scooter leaps from crest to crest. It pitches and rolls on them,
  leaves the water off a crest at speed and lands on its springs.
- **Fast water is hard water.** The faster it runs, the stiffer the water under it: it drops into a trough at once,
  stops sharply as it lands and loses up to 9 % of its way for it. Over 2 m/s of fall the view dips with it, 14 cm at
  most. A short chop, a few centimetres high and higher in the wind, drums on the hull once it planes; it moves the
  drawn hull only. The hull also bites quicker into a bend at speed; how tightly it turns is the same.
- **Shallows.** It runs aground where the bed is close under the hull, where the pump draws nothing, and
  comes off backwards. Its hull is heard running onto the bottom and rubbing on it, `rubs` by the least water
  under bow, middle and stern: on rock where the ground there is bare rock, else on sand.
- **Water plants give way** (`grass_tracks.gd` `run_over`, `driven_press.gdshaderinc` `driven_reed`, `driven_pad`).
  Reeds, club-rush and sedge lean away beside the hull and before its bow, lie down under it, and swing back
  past upright behind it; one to three in ten of their lean stays for 12 to 32 seconds, so a lane shows where it went.
  Lily pads slip under it, come up again within 4 seconds, and rock on its wake. A car in the shallows
  bends them too. It shares the [pressed plants'](#drive-mode) map; per point four reads of it within 30 m of
  the hull and one of the wake, for the beds' plants only. What the hull runs through is heard by
  `get_beds_under` (`floor_layout/rules.rs`), some ten lattice points ten times a second.
- **Falling.** Hitting something solid at 6 m/s, or running aground at 9.6 m/s, throws the rider into the
  water, unharmed: over the bars and clear of the hull, the way it was going or as near to that as there is
  deep, open water, and backwards over the stern when that is all there is. They come up beside it and the player swims them: back to it, where the right button or F climbs
  aboard, or anywhere else. The same button on open water lets them down into it.
- **Wake** (`water_wake.gd`, `water_wake_waves.glsl`). The hull's waves are simulated on a grid of half-metre
  cells round the scooter, in the engine's compute shader: long waves outrun short ones, as on deep water, so a V opens
  behind the hull, crosses the lake and goes on after the scooter has stopped. Reeds and shores take them
  in. The grid gives `water.gdshader` their slope, which bends what the lake mirrors and lights their far
  side; with no wake about, that is one test of a uniform. The jet leaves the water stirred and a little
  green for a second. **No white foam is drawn**: every version of it looked like a texture on the water.
- **Spray** (`water_spray.gd`) is one multimesh of 420 small, faint drops flown by their shader: from the
  bow, more on the side it leans to, from the jet, and as it lands or somebody falls in.
- **Its surfaces** (`water_scooter.gdshader`). The model gives each face its material: gelcoat, vinyl,
  foam mat, steel, plastic or glass. The shader wears them as some summers on a brown lake do: a yellowed
  hull with dirt low on it and scratches, a saddle rubbed smooth, a tide line.
- **In the lake's mirror.** The mirror draws a world of its own, so `water_mirrored.gd` puts the scooter and
  the player's figure into it once more, with their materials and bones.
- **The water round it.** Lake water is brown: a hull or a swimmer's legs fade within `WATER_VISIBILITY_M` (0.55 m,
  `water.gd`), and in open water they meet the surface at a line rather than a soft shore's blend. Behind the jet
  the beaten-in air is a shade lighter, never a white or coloured band.
- **What the rider wears.** The man changes into the `rider` figure as he gets on, with a life vest, shorts and
  dark glasses, and back as he steps off (`walker_body.gd` `dress`). The others keep their clothes. A red
  cord ties the left wrist to the engine's switch and comes off in a fall.
- **The model** is built by `tools/water_scooter_model.py`, with nothing taken from elsewhere:
  `blender -b --factory-startup -P tools/water_scooter_model.py -- godot/assets/models/water_scooter`.

### People react (`TRAFFIC-52`)

The city's people notice the player, on foot, on the e-scooter or in a car (`city_people.gd`). They are
annoyed at most: nobody is hurt, no job or money changes, and the simulation knows nothing of it.

- **They get out of the way.** Somebody who sees the player come steps aside, 1.5 s ahead of a car,
  1.2 s of a scooter and 0.6 s of a walker, as quickly as the time asks for (1.1 to 2.4 m/s), and looks after
  a fast one for a moment before going on. They stay aside until it has passed. Who is deep in thought or
  has their back to a car hears it 0.7 s ahead. They jump only where steps would come too late.
  Those who look the other way notice later, and three in ten (`DREAMING`, by their look) are deep in
  thought; one of those walking away from a scooter does not notice at all. Everybody hears a car.
- **A vehicle left in their way**, driven at a standstill or got out of, stops them 1.5 m before it. They
  look at it for 0.5 to 1.1 s, seven in ten (`CROSS`, by their look) put an arm out at the player, and they
  walk the shortest way round its outline, 0.35 m clear of it and not along a wall where the other side is
  free, at 2.2 m/s until they have caught up with the city's place for them. Riders go round without a stop.
- **They are solid** for the player on foot and on the scooter.
- **Run into** at 1.2 m/s or more they stumble, from 3.6 m/s they fall, get up, brush themselves off and
  turn to the player with an arm out. The scooter's rider falls too from 3.6 m/s and only slows below it.
  Before a car they always leap clear and never fall. Somebody riding wobbles and stays on.
- **Voices.** `world.startled_man` and `world.startled_woman`, one gasp at most every 3 s each. An umbrella
  drops and is taken up again.
- **How.** Up to eight people at once are left out of the crowd by their look
  (`taken_people.gdshaderinc`) and drawn by `city_people.gd` with the crowd's own mesh and paint, at an
  offset from where the simulation has them. They walk back to that place at 1.6 m/s over its own pace, and
  once there in place, direction and step the crowd draws them again.
- **Traffic** is told of those who lie or stand off their way, as of the medics (`set_player_scene`).
- **Clips.** `<figure>_vat_react.exr` holds six, 15 rows a second (`tools/people/reactions.py`):
  `blender -b --factory-startup -P tools/people/export_crowd.py -- react`.
- **Cost.** One read of the drawn rows a frame and the people met, whatever the city's size; nothing
  outside drive mode. `godot/tests/city_people_test.gd` covers who does what and the way back.

### Cars give way to a knock (`TRAFFIC-53`)

A car the player's vehicle runs into slides and turns, by the speed between the two and their weights
(`city_cars.gd`; the weight is 125 kg for each m³ of the box round it, so an estate is 1.5 t and a lorry some
15 t and hardly moves). Off its middle a knock turns it more and pushes it less. The player loses as much less speed. Nothing is damaged and nobody is hurt.

- **It moves as a car.** Each axle's tyres stop their own end sideways, so a car hit at a corner swings
  round on the other end; hit from behind it rolls on for 0.45 s before the driver brakes. The body leans on
  its springs, up to 4°, and settles.
- **The driver** brakes in the lane as the car slides on (10 m from its place at most, braking harder to stop by there), honks half a second later, waits 1.8 s and until the player is off the way back (9 s
  more at most), then steers back into the lane over the next metres and drives on.
- **A parked car** stays where it was pushed, up to 1.5 m from its place, until it leaves
  (`parked_cars.gd shove`). It leaves from its own place. Another city or a reload puts it back.
- **Nothing is passed on.** A sliding car stops at walls, poles and other cars. A scooter or a walker moves none.
- **How.** The simulation keeps the car in its lane. `shove_cars` gives the drawn frame each car's
  distance from there, its turn and its lean, applied to its row before the trailers follow (`car_shoves.rs`), so shadows, lamps
  and sounds go with it. A small body ahead of its place holds the driver, and one where it is drawn holds
  the others (`set_player_scene`).
- **Cost.** At most eight cars at once. While the player drives, the frame's job reads the drawn cars
  once more to know those within 30 m. Nothing outside drive mode. Tests: `godot/tests/city_cars_test.gd`
  and `a_shoved_car_stands_off_its_place_and_goes_back_to_the_same_bits`.

### Bicycles

Residents who cycle ([traffic](traffic.md#cycling-road-153)) ride one of two bicycles, built by
`tools/bicycles.py`: `city`, a step-through with 28 inch wheels and a basket, and `small`, a one-size
bike with 24 inch wheels and a low main tube.

- **Two details.** `<name>_far` has under 400 vertices, for the crowd; `<name>_near` about 2,400, within
  25 m of the camera.
- **Drawing.** Riders are the city's walkers in buckets of their own (`walker_bucket`: the figure, 4
  more on a bicycle, 8 more on a near one, 12 and 16 more likewise on an e-scooter), the same mesh and shader with a riding clip. The bicycle
  is a second instanced draw from the same rows (`bicycle.gdshader`), so there is no node a cyclist and
  the figure can be changed without the bicycle.
- **Motion.** One phase, a turn of the cranks every 5.7 m, picks the rider's pose and turns cranks,
  pedals and wheels. The vertex
  colour, moved to `CUSTOM0` on loading, says in its alpha what moves a vertex and `UV2` holds its pivot.
- **Pose.** `tools/people/export_crowd.py` bakes `<figure>_vat_ride.exr` with the walk. Both bicycles have
  the saddle, cranks and grips in the same places (`RIDER`), so any figure rides either.
- **Paint.** The rider's look picks one of eight frame colours.
- **E-scooters.** `scooter_near` (2,700 vertices) and `scooter_far` (under 400) are the player's e-scooter with less
  detail, all in its violet, written by `tools/scooter_model.py -- crowd` in the bicycles' format; `gear` turns the small
  wheels seven times to a phase. Riders stand on it in `<figure>_vat_scooter.exr`.

### People from near

The player on foot and the medics are `godot/scripts/tools/walker_figure.gd`, one skinned mesh each
(`godot/assets/models/people/`, 11,000 to 13,500 triangles, one draw). The city's own walkers keep
their models (`agents.gd`).

- **Colours.** A vertex says which piece it belongs to (`PIECES`: skin, top, trousers, hair and so
  on); `FIGURES` gives each figure its colours, so a new outfit colour needs no new model.
- **Clips.** `stand`, `walk` and `run`, which begin as the left foot lands, `wave`, and the arms that
  `push` and `pull` the stretcher. `pose` mixes them by pace on the script's own clock and bends the
  back. The strides in `FIGURES` are those the clips were made with.
- **Source.** `tools/people/` builds them in Blender, with nothing taken from elsewhere:
  `blender -b --factory-startup -P tools/people/export.py -- godot/assets/models/people`. `rider.py` is the
  outfit for the water scooter.

### Getting in

A taxi's passenger is a figure as above in clothes picked by chance, and `taxi_seat.gd` owns their place.
They walk round the car to the back door on their side, which opens for them, get in, sit there on
the ride and get out the same way. The clips `board`, `climb` and `lie` are made in the seat's and the stretcher's own
frame, metres, so the figure is placed once and the clip does the rest; `_left` is the same to the other side.

- The estate's close-up has its back doors as parts of their own (18 and 19, with glass and trim), and
  `_back_hinges` in `vehicle_resources.gd` finds where they hang. A vehicle without them takes a passenger
  as before: they walk up to it and are in.
- The big lorry has only the right door of its cab (19). Its passenger walks round to that side, climbs the
  two steps (`climb`), and sits down beside the driver.
- The driver in a close-up is a part too (20) and leaves the seat with the player: `leave_seat` in
  `vehicle_resources.gd` folds it away while the vehicle stands without them.
- A car that drives off before they are in leaves them behind; one that moves before they are out
  takes them along until it stops. The next passenger waits until the last is out.
- For a patient the medics lower the stretcher; the patient sits down on its edge, swings the legs up and
  lies back, and it is raised with the blanket drawn up (`_draw_patient` in `medic_crew.gd`).

**The player** gets in and out the same way through the driver's door, and `driver_seat.gd` owns that. The
button by the vehicle sends them to the door, round the vehicle if they stand on its other side; pressed
again before they are in it calls that off. The door (part 25) opens, they get in over 1.5 to 2.1 s, and the view goes over to the
vehicle's in 0.7 s. Getting out is the same backwards.

- Each kind has its own clip, seat and hinge in a constant of `driver_seat.gd`: `board_left` for a car,
  `van_left` for the ambulance, `sweeper_left`, `climb_left` for a lorry's cab and `helicopter`, whose
  pilot sits on the right behind the model's node `crew_door`. `step_in` in `tools/people/clips.py` makes such a clip
  from the floor's and the seat's height.
- A vehicle whose close-up has no part 25 lets them fade in and out by its left side.
- With no room to stand by the door they are in at once, and get out on another side as before.

### Loading goods

A lorry with a roller shutter (part 21 of its close-up) is loaded from the back when it fetches goods
(`cargo_crew.gd`). A worker waits at the kerb with a roll cage from the moment the job is taken.
When the lorry stops they push the cage to its rear, the shutter goes up and a tail lift slides out and
comes down; they ride up, roll the cage in, come down and go home. It takes about ten seconds, and
the lorry stands still from when the lift rises until they are off it. The drive counts from then on.

- One that drives off before that is waited for. Without room behind it, or a way on foot to there, the
  player is told, and it is tried again once the lorry has moved.
- The cage, the lift and its arms come from `tools/cargo_models.py`.
- Vehicles without a shutter, and food, are loaded at once as before. Unloading is not shown.

### Flying

Tools > Fly puts a helicopter on level open ground where the click falls, and the car menu lists it
last, with its paints. It holds its height and hovers when the controls are let go.

- **Three parts.** `godot/scripts/tools/helicopter_body.gd` is the machine: position, tilt, rotor, what
  stops it. It reads no controls: `advance` takes a `Command` (ahead, turn, aside, climb from -1 to
  1), so the game itself can fly one. `flying.gd` holds the player's view, `helicopter_model.gd` the looks.
- **Controls.** The left stick flies ahead and back and turns, the triggers slide sideways,
  the bottom button climbs and the left one descends, where accelerating and braking are in a car.
  On the keyboard W, S, A, D, then Q and E sideways, Space up and Shift down. The right stick or the
  mouse looks round.
- **Speed.** 209 km/h ahead; it climbs at 12 m/s and stops 320 m above the ground, and turns back softly
  at the map's edge. Flown gently or let go it pulls 9.5 m/s²; a stick pushed past 60 % goes on to
  14.5 m/s² and a tilt near 35°. Flown that hard the nose trades height for speed: down it dives a
  little, and pulled back at speed it swoops up.
- **Lamps** (`LAMPS` in `helicopter_model.gd`, `aircraft_light.gdshader`) burn while the engine runs: red
  to the left, green to the right, a flashing red beacon on the fin and one under the belly, and a white
  double flash on the tail. They light nothing round them.
- **Landing.** It sinks at up to 19 m/s, brakes by itself near the ground and settles at 0.7 m/s (34 m
  in 3.9 s, 150 m in 11 s), on any ground up to 16° and on flat roofs, not on a ridge, water or
  treetops. The ground is the uppermost thing there, bare rock included (`get_surface_below`). On the
  ground the rotor idles and is ready to lift off at once; it winds down after the player gets out, which only works on the ground.
- **No landing.** Where it cannot stand, holding down says why in one plain line (`no_landing`): too
  steep, too uneven, water or trees. Let go and the line goes.
- **The rotor's wind** is one shader input, the hub and how hard it blows (`rotor_wind.gdshaderinc`,
  set by `helicopter_body.gd`). It runs outward along the ground, strongest at a low hover and gone
  about 34 m up. Grass, reeds, sedge and floor plants lean from it, shrubs, hedges, flowers and the
  branches of trees shake by their own sway weight, lily pads drift and lift at their edges, water takes outward rings with a
  little froth on their crests, and dry sand gives a
  little low dust (`rotor_dust.gd`). Measured on an M2 Pro, a low hover
  costs 0.3 to 0.8 ms a frame; with no helicopter the shaders test one uniform, 0.1 to 0.2 ms.
- **Solid things** are the car's, with roofs and treetops added. Hitting one is a bump that turns
  it away; nothing breaks.
- **The model** is built by `tools/helicopter_model.py` in Blender, with nothing taken from elsewhere:
  `blender -b --factory-startup -P tools/helicopter_model.py -- godot/assets/models/helicopter/helicopter.glb`.
  It is a light twin of 5.2 m rotor radius with crew and sliding doors, glass, a cabin and a
  stretcher. The body has 49,000, 4,900 and 960 triangles; the player's own always shows the first
  (`full`), others change at 45 and 160 m.
- **Paints** are `PAINTS`. Only the medical one carries text, MEDIHELI and ELÄ, which is a mesh part
  of its own (`lettering`, from `LETTERING` in the script).

### Helipad

`building.transit.helipad`, in the bundled pack `aviation`, under Services > Transit. A lot of 3 × 3
cells by a street, with a round deck of 18 m, its H, 16 green edge lights and a windsock. It is flat
and clear, so Tools > Fly and landing work on it as on other level ground. Within 150 m of a hospital
it takes the patients of [medical flights](#medical-flights).

A building states where a helicopter touches down with an anchor of type `helipad`: `position` is the
deck's middle at its height, and `forward` with `length_m` leads from there to the door people leave
it by.

`tools/helipad_models.py` builds its models in Blender. The deck, markings and lights are one part,
0.1 m thick, so a building can carry the same `helipad_deck.glb` on its roof as a mesh part at the roof's
height, with `window_brightness = 8` for the lights, which burn while it is dark. The lot's paving
under the deck keeps the grass off it. The deck's asphalt, wear and markings are one picture that the tool
draws, 2048 pixels near and 512 far.

**Later, not built.** What each would need:

- *Helicopter transport between helipads:* which pads are linked, and helicopters flown by the game
  along those links (nothing flies a helicopter by itself yet, nor keeps two apart). Passengers and fares belong to the
  simulation's transit, not to this mode.
- *Deliveries by helicopter:* jobs of the phone (`drive_taxi.gd`) whose ends are helipads or level
  ground near industry, and loading while the rotor idles.

### Car wash

`building.government.autopesu`, in the bundled pack `upkeep`. A lot of 3 × 3 cells by a street: a hall
one car wide with the machine in it, a payment post, a vacuum with two parking bays, and the pillar
PESTE. The player drives in nose first through the open door and backs out. The door is 3.8 m wide
and 3.6 m high, and the bay in front of the parked machine 5.0 × 8.4 m; the open machine passes
over a vehicle 2.6 m wide and 2.7 m high, so the estate, the street sweeper, the van and the
ambulance fit and the 18 t truck does not. A collision reads walls at bumper height only, so nothing
but a check of the vehicle's size keeps the truck out.

The machine is the asset's second mesh part, `machine`: a gantry with two upright brushes and one
across, and the roll-up door. The building renderer draws it parked, the door open, as far as 110 m.
Its file keeps every piece as a node about its own axis, so code can load the file and move them;
`godot/scripts/tools/car_wash_facts.gd` states the axes, reaches, nozzles and where the car stops,
and how to hide the parked one meanwhile. The hall's own mesh has a second surface, its glass, which
is really transparent up to 110 m and a painted window beyond.

Within 60 m, the wash prepares its moving parts with the building’s original materials.
The menu prewarms the standing machine’s hide shader, spray and wet close-up body.

### Close-up of the driven vehicle

Only the player's grounded wheels throw water. `drive_mode.gd` passes the existing axle
contacts or the scooter's two tyre positions to `puddle_splash.gd`. Each wet tyre launches
four strips outward per frame, on both sides at reduced strength on the scooter. One
384-instance multimesh carries their velocities and launch times. The shader follows
gravity and uses the cloud-shadowed light. The first contact sounds once across both
axles. The batch stops after the last strips land. See [gutter water](roads.md#finnish-road-surface-and-markings-road-56).

A vehicle asset may name a second model in `[vehicle.closeup]`, drawn only for the vehicle the
player drives, because the camera is always a few metres behind it. Traffic and parked vehicles
never use it, so it may cost far more than the nearest tier. It has two surfaces: the body with
the contract's vertex ids, and the window glass, which is really transparent
(`driven_glass.gdshader`). `tools/driven_closeup.py <closeup.glb> <asset folder> <name>` makes it
from a model of named parts and writes its three small palette maps. Both surfaces move on the
springs together (`driven_body.gdshaderinc`). A vehicle without one is driven as its nearest tier.

The body's third id byte says what a face is made of, from the first word of its material's name
(`STUFF` in the tool): rubber, metal, paint, plastic, cloth, lamp lens, reflector or skin.
`driven_stuff.gdshaderinc` gives each its grain, dust and shine from the position on the model, with
no picture to load. Detail finer than a pixel fades out. Only this one vehicle pays for it. A material
with a picture of its own keeps it: the tool puts it in the vehicle's one albedo map with its
roughness, and the palette in that map's corner.

In a close-up the paint byte also holds what the face is made of: its low seven bits are the material
class that gives the face its grain (`driven_stuff.gdshaderinc`), and `128` on top means that it takes
the car's paint. The tool gives a material named `paint_car` that bit.

### Estate Compact

`vehicle.civil.estate_compact` keeps its tiers for the traffic and has a close-up of 109,000 triangles
for the player, of the same outline, wheels and lamps. The four doors, the tailgate, the bonnet and the
bumpers are separate panels with joints between them. The glass is clear, and behind it are five
seats, a dash, a luggage cover and a driver. The lamps have housings behind a clear cover. It takes every
paint of the palette, as the traffic's estate does.

### Ambulance

`vehicle.ambulance.ambulanssi_ela`, in the bundled pack `healthcare`: 5.97 × 2.05 × 2.61 m, one
livery, tiers of 3,182, 946, 252 and 36 triangles drafted from the models' source (2026-12-27) with a
left and a right blue lens in each roof bar, a close-up of 109,000 triangles with a driver in the cab. Its `spawn_weight` is 0, so it is in the car menu but not
in the ordinary traffic; a hospital's own [ambulances](economy.md#the-ambulances) are drawn with it, on the
road and parked in their bays. Its blue lenses flash alternately by day and night while it is on a call
(lamp bit 6): the city's own from leaving its bay until it stands in it again, the player's from taking a call
until it is paid, and after dark each of the player's throws blue light on what is around it. The jobs phone offers it
[emergency calls](#emergency-calls).

### Street sweeper

`vehicle.utility.katuharja`, in the bundled pack `upkeep`: 4.62 × 1.86 × 2.10 m, body class `van`, one
livery, a close-up of 142,000 triangles with a driver in the cab. Its `spawn_weight` is 0, so it is in
the car menu but not in the traffic. It has an amber beacon (lamp 13).

Its two disc brushes are parts of the close-up of their own, moved by `driven_brushes.gdshaderinc`:

| Part | What it is |
| --- | --- |
| 12, 13 | left and right disc with its bristles |
| 14, 15 | the arm that carries it |
| 16, 17 | its hoses |

`VehicleResources.spin_brushes(mesh, angle, lift_m)` turns both, in opposite senses, so that a growing
angle carries dirt to the middle, and lifts them. The arms and hoses swing up about their
roots. The bristles are modelled pressed on the ground: lifted, they hang straighter, and one that
would reach through the ground bends out along it. Where the discs turn is read from the mesh, and a vehicle
without these parts is drawn as before. `godot/scripts/tools/sweeper_facts.gd` says where the
brushes, the water nozzles and the suction mouth are.

### Garbage truck

`vehicle.utility.garbage_truck_18t`, in the bundled pack `upkeep`: a rear loader of 7.90 × 2.53 × 3.65 m on
the frame, cab and wheels of the 18 t box truck, body class `truck`, one livery, a close-up of 148,000
triangles with a driver. Its tiers have 5,042, 1,866, 460 and 60 triangles, drafted from the models'
source (2026-12-27), and two amber beacons, one to the left at the rear and one to the right at the
front. The close-up's tail is 6 cm longer. Its `spawn_weight` is 0.

The tailgate is part 22 of the close-up, the lifter on it 23 and the packer in it 24.
`VehicleResources.turn_loader(mesh, tailgate, lifter)` turns both up about their axles
(`driven_doors.gdshaderinc`); `godot/scripts/tools/garbage_facts.gd` has the same axles, where bins hang
and where their lids are hinged. The packer goes with the tailgate and has no motion of its own yet.

### Waste station

`building.government.jateasema`, in `upkeep`, under Services: a lot of 9 × 9 cells by a street with a
weighbridge, a tipping hall, containers and a mound, and four loading bays where its
[garbage trucks](traffic.md#service-vehicles) stand and tip. `STATION_WAY` in `service_rounds.rs` has the way through it for the player's truck:
in at the gate, over the weighbridge, a turn, and backwards into the hall. It costs and does nothing else yet.

### Hospital

`building.healthcare.sairaala_ela`, in the bundled pack `healthcare`, under Services > Healthcare. A lot
of 9 × 6 cells by a street: a brick base of two floors, a ward block of four, 26 parking places, a
covered ambulance bay on the right with its own way in and out, and a helicopter deck of 22 m on the
roof, 27 m up. The deck is a mesh part of its own (`tools/helipad_models.py`), and the helicopter lands on it as on any flat roof; its
`helipad` anchor makes it the end of [medical flights](#medical-flights), and its `ambulance_bay` anchor
is where the [ambulance](#emergency-calls) stops. The city runs it as a
[service](economy.md#the-hospital) with 60 beds.

The building comes from the models repository (`CIV-04`), its facts in the pack's `model_sources/`. It
draws in four steps of detail that change at 124, 275 and 549 m, and the deck lies 5 cm over the model's
own pad. The model's own twelve edge lamps are left out since
2026-12-31: they stood 1 cm out of the deck, between the deck's twelve. The facts list
sixteen balconies; [nothing in the game reads them](buildings.md#balconies), so they stay empty.

Four loading bays of 3.5 × 8 m for the city's own ambulances (`CIV-04`) stand side by side against the
back edge of the lot, straight ahead of the ambulance way in: middles at x 20.25, 23.75, 27.25 and
30.75, mouths at z −21.75, on a strip of asphalt behind the yard. They took no parking place. An ambulance drives in nose first by "ambulance in", past the emergency door;
bays 3 and 4 have a way in of their own (`route_in`), as the straight one would cut the island. It
backs out of the bay, stops, and drives forward to "ambulance out"
([out in reverse](traffic.md#stage-b-drive-through-routes-park-21-as-built), `PARK-61`). [The ambulances](economy.md#the-ambulances)
drive from them and back, and each stands parked in its own while it is not out.

### Dirt on the driven vehicle

`car_dirt.gd` keeps a level from 0 to 1 and a colour for each vehicle, in the settings too (`drive/dirt`), so it is the
same in every city and after a restart. Each
metre driven adds to it by the ground (`get_drive_ground`): roads slowly and up to a limit, a meadow in
seconds, forest, mire and shore almost at once. A dirty street soils it up to twice as fast and a swept
one at a quarter of the pace (`StreetSweeper.dirt_at`). It never fades. The close-up shader
(`driven_stuff.gdshaderinc`) draws the dust and, above a quarter, mud that climbs up the body.

Only a car wash cleans it (`car_wash.gd`, the asset's measures in `car_wash_facts.gd`). A vehicle driven
nose first into the bay is held while the gantry runs to its tail and back, about 3 s, and the camera
watches from the door. The building's standing machine is hidden meanwhile and its own file's pieces move
in its place. What does not fit between the gantry's legs is refused with a line, and so is a vehicle that stands in
the bay the wrong way round, askew, not far enough in or clean already. City cars are not washed.

### Street cleaning

`godot/scripts/tools/street_sweeper.gd`. The streets round the player are dusty and strewn with leaves
from the moment a city is open, driving or not (`tend_streets` in `drive_mode.gd`; round what the
city view looks at, within 110 m); the player's street sweeper cleans them. The right shoulder
button or Space lets the brushes down and lifts them; the machine has no handbrake. With them down it
goes at most 4 m/s. It takes no passengers, so nobody waves at it; its phone offers yards to clean.

- **What is swept** is a map of texels of 0.25 m round the machine, with when each was first and last
  swept. `street_sweep.gdshaderinc` reads it in the road's shader, so sand goes and the asphalt behind
  is wet, then dries in 75 s. The map lives as long as the city is open; it is not saved.
- **Sidewalks and yards** carry more leaves than dust. A thin film of it shows on their paving
  (`sweep_paving`), and sweeping leaves the same wet trail.
- **Yard cleaning.** The phone lists up to three hospitals and industrial buildings with at least 120 m2 of
  paving that is still dirty (`get_yards_to_sweep`); homes are left alone. From the gate on, the card shows
  how much is swept. It is clean at 80 % of the paving, or 700 m2 of a large yard, and pays one coin for
  every 40 m2 besides the way there.
- **Sand from construction sites** (`street_sand.gd`) lies on the sidewalk and the near lane before a
  site's gate, more as the building grows, and thins out within 22 m each way. Sweeping takes it like
  the rest. What a finished site left fades over a day of the city's clock. The shaders draw the
  nearest four sites'; it is only drawn, not saved, and calls no sweeper.
- **Leaves and stones** (`street_litter.gd`) lie along the kerbs within 85 m and leaves on the sidewalks,
  against their backs, and on every yard's paving within 48 m, most along its edges
  (`get_paved_lot`); the same ones every time. `LitterField` (`litter_field.rs`, `RENDER-165`) keeps what
  lies where and lays out a stretch of about 45 m, or a square of yard, a frame, the nearest first, each on
  its own piece of the road's line, so a road's length costs nothing (`RENDER-138`). Every 8 m the script
  asks for the near streets (`get_streets_near`, from the road index, `O(log roads + their points)`); while
  the simulation is busy it asks again in the next frame and never waits. `get_paved_lot` asks each point for
  paving first, as most of a square has none, and for the road only where there is some. Each flies to the suction mouth when the ground under it is swept.
  Whoever passes, on foot, riding or driving, stirs the leaves within 1.5 to 3.7 m: they tip, shiver and
  slide a hand's width, and lie as they lay a moment later (`street_stir`, one input to the shader).
- **Grit, dust and water** (`street_spray.gd`) fly off the brushes, as much as there is dirt under them.

Nothing of it is simulated: every piece follows from its numbers and the sweeper's clock.

### Garbage collection

Buildings have garbage bins by who lives or works in them (`simulation/buildings/bins.rs`): a house a
small green one and half of them a small brown one too, row houses one or two big and perhaps a brown one,
blocks of flats two or three big and one or two brown in a locked shed, shops and industry one or two big.
They stand on the building's own land near the street, clear of its paving, ways, doors, parked cars,
plants, hedges, fences and walls and on level ground; where nothing fits there is none, and what the
building throws away shows in those that fit. A yard prop part of the building (`yard = true`: a bike shelter,
a bench, a lamp) counts as a wall by its whole plan box, unless it is under 0.1 m high.
The trucks and the save count all of a building's bins,
as where they stand depends on what is drawn and who looked (`SAVE-21`); the player's knock or emptying
keeps those that stand. The plan is not saved. It is made when first asked for, one building a frame on the
simulation's thread, and again when what it was made from changes. The ground 6 m before a shed's door and
1.5 m round it is kept mown (`shed_mown`): a new plan restales the vegetation patches it touches.

- **Filling up** (`simulation/buildings/bin_fill.rs`). A small bin holds 240 l and a big one 660 l. Each
  day a resident throws away 20 l of mixed and 5 l of food waste at home, the latter only where there is a
  brown bin, and a worker 30 l at work; it is shared among the building's bins by their size. An empty
  building makes none. A bin takes three times its size, and from a third over it 1 to 3 sacks lie beside
  it, for a shed outside its door. Emptying it takes them along.
- **When.** The sweep over households and buildings runs in slots over the day (`SimSystem::Garbage`),
  wherever the view is, without planning where bins stand: O(households + buildings) a day.
- **Saved** by building (`simulation/save/garbage.rs`). Alongside litres, when emptied and since when full,
  the optional `garbage_bins.falls` column records the time, position, turn and fill at impact. Earlier
  records load upright. Without the table, bins start filled by chance, none over full. A demolished
  building's garbage goes too.
- **How much stays.** In a saved town of 140 residents one waste station keeps 0 to 3 of 107 bins overfull
  over 14 days, none for longer than two; without one 71 of 111 are, still growing.
- **Shown** as sacks, as a yellow `Garbage` row in the building's card, and as
  [signs](ui.md#signs-over-buildings). It has no effect on happiness, money or growth.

`garbage_bins.gd` draws them round the camera in every mode: the full models to 32 m, simple ones to 240 m,
nothing further away. Sacks and litter share MultiMeshes by model to 130 m. The two black sacks, grey
sack, white bag and torn sack switch to simpler models at 32 m. At one building in four a bin with
three sacks may also have a pizza box or two bottles beside it. One 64 m square is requested per frame
at most, with nearby squares refreshed every few seconds.

`GarbageView` in Rust (`nodes/garbage_view.rs`, `RENDER-162`) keeps what the squares hold, says which one to ask for, and
lays out every model's instances when the camera has moved 5 m or a bin changed; the script holds the models
and moves a bin that falls. When a building site changes anywhere, one call gives a stamp for each of the 81
squares in reach (`get_garbage_stamps`), and only those whose buildings changed are asked for again. A
bin that fell or was emptied more than 130 m away shows it once the camera comes nearer. In the
10,000-resident city's 1 s turn the script went from 0.20 to 0.10 ms a frame (2027-01-01).

Only the player's vehicle tips a loose bin. The speed into its side must reach 4 m/s for 240 l or
8 m/s for 660 l. Walking, helpers, passengers and city traffic leave it standing. Sheds, their contents
and bins in hand cannot be tipped. The car loses a little speed. In half a second the bin falls and
slides, usually 1.7 m. Its new outline is solid and another knock can move it again. Each push
checks a bounded set of poses within 5 m of home against carriageway triangles, walls, hedges,
fences and water. In a confined space it turns clear of the road at home.

Below a tenth full it lies without a spill until the next day and out of view. Otherwise the building
gets the garbage sign immediately in city view and the yellow card row reads **Bin knocked over**.
The spill fans out 1 to 3 m from the mouth, with about 5 to 25 pieces, a torn sack from half full
and a second sack when full. Brown bins spill only paper balls, cartons and cups as loose pieces.
The building key and bin place seed the pattern. Litter has no collision. The litres stay in the bin
and the building keeps adding to them.

City trucks seek spills after one game hour, before ordinary full bins. A new spill clears the previous
search delay. Without a reachable station it stays until collected. Either crew takes three extra
seconds to stand the bin up, empties it with its litter and sacks, and returns it to its original place.

In the garbage truck, `garbage_round.gd` marks full bins and spills within 160 m, and the kerb beside them. Wherever
the player stops with some within 20 m of the truck's rear, a helper gets out of the cab, brings them to the
lifter, nearest first and two small ones together, and takes them back. They take a bin from its front, or
from beside it where a hedge stands before it. The truck
stands still while the helper is out. When the player wants to go on, they finish the bin in hand, take no
more and come back to the cab, by a way round what stands between. Of a shed two trips are walked and the rest
counts with the second. They never walk through
the truck, a wall, a hedge or a fence (`foot_way.gd`); bins without a way are passed over, with one line
when that leaves none.

A full small bin fills the truck by 1, a big one by 4, what lies beside them comes on top, and it is
full at 40. Then the marks go and arrows lead
to the nearest waste station and through its yard. The truck is emptied where it stands in the hall with its
rear to the back wall, at any load, and pays 1 for each small bin's worth.

### Jobs

`godot/scripts/tools/drive_taxi.gd`, while the player drives. Someone walking to a place at least
180 m away stops at the kerb and waves, and the kerb beside them lights up. Stopping there takes them in.
Arrows on the road lead to a lit kerb at their destination, and stopping there pays. The card at the top
shows who it is and where they are going, from the moment the car is near them.

- **The phone** (`job_phone.gd`) comes up at the bottom left with jobs from up to 1.2 km away: food
  from a shop to a home, goods between industry and shops, and people calling a taxi. Arrows lead to
  where a job starts, then to where it ends. New jobs are drawn after two minutes, 500 m or a job
  done, and it peeks up to tell of them. They are made up from the buildings standing
  (`get_delivery_places`); no goods move in the economy.
- **Off.** The phone's switch ends all of it, waving people included, and is kept in the settings
  (`drive/jobs`).
- **On foot.** People go from the car to the kerb of their building and in by its walked way
  (`walk_ways.rs`), as the city's walkers do.
- **The pay** is 5, or 4 and one more for every 220 m for a job from the phone, times up to 3 for a fast drive: the multiplier falls as the seconds pass.
- **Drift tips.** Every other passenger likes a drift and tips for one, up to 6 a ride. Nobody pays
  less for being thrown about.
- **A dirty car.** Over half dirty, which roads alone never make it, the passenger says so once and pays
  less, down to 60 % in a filthy one. A wash on the way makes up for it.
- **Too many crashes.** Knocks over 4 m/s add up, each at most 12; at 21 the passenger has had enough and
  the job has failed: the car stops, they get out there and walk off, and nothing is paid. At least two
  crashes, no bar and no sound.
- **A failed job** says "Mission failed" and in a few words why, where the pay would show (`show_failed` in
  `taxi_hud.gd`).
- **Cancelling.** Stopped, the button for getting out ends any job: "Job cancelled", no pay. A passenger walks
  into the nearest building on the right within 45 m, or fades away as they walk off where there is none.
- **Getting out.** The car is held while a passenger gets in or out, so nobody is driven off from their goal.
- **Names.** The simulation has none; each person keeps one by their render ID. The destination is
  its asset's name without size, side and number, "Home", or "A friend's home".

- **One at a time.** One person waves, and after a ride or once they are out of sight the next does no
  sooner than 3 to 4 minutes and 1.5 to 2 km later (`REST_S`, `REST_M`). Only people out walking wave, so
  a small town may take longer; those at home or at work call by phone.
- **Outside the simulation.** The passenger is a real walker, left out of the snapshot
  (`set_taxi_riders` in `taxi_api.rs`) and drawn by the taxi, who meanwhile walks the whole way in
  the simulation. Whoever is driven quickly is there before their own walk ends, and stays undrawn
  until it does.
- **The money** is a figure of its own on the screen. It is not saved and does not reach the
  treasury.
- **The way** is the quickest drive by the traffic's own route search (`get_taxi_route`), in the
  right-hand lanes. It is looked for again when the car is 18 m off it.

The controller, when the player drives with one, shakes at a knock by its speed, and twice softly when
a job is paid.

#### Emergency calls

In an [ambulance](#ambulance) nobody waves and the phone lists up to three emergency calls instead of
taxi rides and deliveries. Someone ill stands at the kerb of their building with whoever called, who
waves. [The medics](#the-medics) fetch the patient, and the way leads to the hospital nearest to the
player (`get_nearest_hospital`), in by its ambulance gate and to the emergency door, where they wheel the
patient in. The road beside it does not count. A hospital whose asset has no `ambulance_bay` anchor is
reached at its kerb.
The time for the multiplier runs from the moment the call is taken, over both drives, so a city whose
hospital is far from its homes pays its driver less. Without a hospital the phone says so. Changing to
another vehicle ends the call.

Not everyone goes on the stretcher (`MedicCrew.Care`), and the phone does not tell beforehand:

- Half of those with something like a cut or a sting **walk in** between the medics, slowly, and walk into
  the hospital the same way. The stretcher stays in the ambulance.
- A quarter of those with something like a dizzy spell turn out to be **well**. The medics look them over,
  they go back in, and the visit pays for the drive there. If the ambulance has driven off, the medics
  wait to be picked up.

**The patient's health** shows beside the way left during the ride (`health` in `drive_taxi.gd`). A knock
over 2 m/s costs 2.8 % for each m/s more, at most 40 %; so does landing hard. At full tilt the woods
cost 7 % a second and other open ground 1.8 %. The pay falls with it, almost to half. At nothing the job has
failed: another ambulance takes the patient over, unseen, and this one is free. Nobody dies.

The ill are made up from the buildings standing; nobody in the
simulation falls ill.

#### Medical flights

The helicopter's phone lists emergency calls too, in any paint. The pilot stays aboard: two medics
fetch whoever is ill on a stretcher, and the machine takes them to the hospital's helipad.

- **From the roof.** Tools > Fly lights the pad of the nearest hospital, and a click on that hospital
  starts there, in the medical paint. A click elsewhere starts there as before.
- **Which calls.** `medical_flight.gd` weighs up to 12 places within 3 km: the farther from the hospital,
  and the longer the road against the straight line, the sooner it is asked. A place is offered only
  when the helicopter has room to stand off the road within 72 m of whoever is ill, and the medics can
  walk between the two. It reads the city a little each frame, so calls come in one by one over a few
  seconds. The phone says why there are none: no hospital, no helipad, or no open ground.
- **Where to land.** Two rings on the ground round whoever is ill show how near is near enough: the
  medics come from anywhere within 90 m, and landing within the inner ring, 30 m, pays a little more.
- **It waits for its crew.** While the medics are out the helicopter stays on the ground, and holding up
  says why in one line.
- **The mark** (`sky_mark.gd`): a circle of light on the ground, a column of light that shows over the
  roofs, and a turning stone that keeps its size from far off; yellow over whoever is ill, and in the
  colour of the finish line, with its checks, on the pad. The card at the top has an arrow beside the distance.
- **Boarding.** On the ground, [the medics](#the-medics) get out at the rear with the stretcher.
  Whoever called gets in by the side door. If there is no way, one line says so and nobody sets off. If the
  machine lifts off, the medics wait where they are, and it cannot lift off while they are in its doorway.
- **The end.** Standing on a pad of that hospital pays, as the ambulance does. The medics wheel the
  patient to the roof's door.
- **The time** for three times the pay is 30 s and one more for every 28 m of the straight way there
  and back; twice the pay lasts 1.6 times as long. It runs from the moment the call is taken, the walk
  included, so landing close is worth it. A clean flight of 1.7 km takes 67 of its 91 s.

#### The medics

`medic_crew.gd` is two medics and a stretcher, for the ambulance and the helicopter alike.

- **The machine's rear** (`loading_bay.gd`) says how high the floor is, where the doorway is and how low
  one must bow in it. The rear doors open, the medics step down, and the stretcher's legs unfold as it
  leaves the floor; on the way back the legs fold as it goes in. Nobody passes through the machine: its body and its open
  doors are obstacles to all who walk near it, and it is held still while someone is in the doorway.
- **Room behind it.** The doors stay shut where a hedge, wall, tree or stone stands within 0.45 m of
  the way out; the player reads that there is no room for the medics, and moves the machine. The
  helicopter's medics take whichever side is clear.
- **The way** is searched as for anyone on foot (`foot_way.gd`): round hedges, fences, walls, water and steps.
- **Whoever is ill** stands bent with an arm across the belly and sways until they are lifted. Whoever
  called makes room, stays, and watches an ambulance until it is 50 m away before going in.

`tools/stretcher_model.py` builds the stretcher in Blender. The ambulance's rear doors are parts 9 and 10
of the [close-up](#close-up-of-the-driven-vehicle), and the stretcher standing in it part 11; the vertex shader turns the doors about
hinges read from the mesh (`driven_doors.gdshaderinc`). The helicopter's are nodes of its model.

#### The hearse

In the hearse the phone lists the dead of the city's [cemeteries](economy.md#cemeteries-econ-74) who
wait to be fetched, and nothing else: a job exists only when someone really died. `hearse_round.gd` has
the job, `bearer_crew.gd` the two bearers, who are the driver and the one beside them.

- **From the city view** the [city's phone](ui.md#the-citys-phone) tells of the dead, and its button puts
  the player in the hearse on the road by the cemetery with the job taken (`DriveMode.fetch_dead`). When
  the city's own hearse has gone for them meanwhile, a line says so and the player stays where they are.
- **At the home** both get out by the front doors, walk in by the building's way, and carry the coffin
  out and onto the deck; the tailgate and the doors shut and they sit again. The coffin's end rises to
  the deck's height as it comes near, and the one before it steps aside at the edge. The way is searched
  as [the medics'](#the-medics); without one a line says so, and the hearse can be moved. It stands
  still while they are out, and its footprint for the traffic reaches back over them.
- **At the cemetery** they carry it in by the door. Once the coffin is clear of the shut tailgate the
  body is buried, the job is paid and the hearse may drive on; the next pair sits in it then.
- **A calm drive** pays, by the length of both ways. Turning, braking and speeding up beyond 7.5 m/s²,
  driving over 100 km/h, knocks over 2 m/s and open ground add up while the coffin is aboard
  (`_shake`); once it is too much a line says so and nothing is paid. The dead are buried all the same.
- **A bad crash**, from 9 m/s on, throws the tailgate open and the coffin out (`loose_coffin.gd`): it slides
  off the deck, drops, and slides on down the street until friction or a wall stops it. The lid stays shut.
  Once the hearse has stood for a second within 45 m the two go back, lift it and load it again. The hearse's
  footprint for the traffic reaches back over it, and the drive is not paid.
- **The simulation** (`hearse_api.rs`, `graveyards/player.rs`): while the player has the hearse,
  or the city's phone may tell them of the dead, each cemetery leaves the latest body of the day to them, and from the next day on its own hearses fetch it.
  A body the player took is theirs until it is buried, given up or left behind; then it waits again. The
  grave was taken at the death, so a delivery only ends the fetch. A save has it waiting at the home.

The close-up's tailgate is part 22, turned up about `tailgate_axle`; its front doors are 25 and 19.
`hearse_facts.gd` has the measures.

#### On the hospital's roof

`godot/scripts/tools/standing_helicopter.gd`. While the player does not fly, the medical helicopter stands
on the hospital's pad with its rotor still. It goes when the player takes a helicopter and is back after.
It never flies by itself.

#### Drifts

`drift_meter.gd` counts points while the car slides at more than 6 m/s: more for speed and angle.
Slides less than 0.9 s apart are one drift, a stop ends it, and running into something solid loses it.
Only the taxi's tips use the points; the screen does not show them.

| Action | Gamepad | Keyboard and mouse |
| --- | --- | --- |
| Accelerate | bottom button, right trigger | W, up |
| Brake, then reverse | left button, left trigger | S, down |
| Steer | left stick | A and D, left and right |
| Handbrake, also the scooter's; in the street sweeper its brushes down or up | right shoulder button | Space |
| Car menu | top button | C |
| Look round | right stick: the view sets off gently, stays where it is held, up to 109° aside; on foot also 54° up, where the view widens (`stick_look.gd`) | middle-button drag |
| Look back | press the right stick | none |
| Indicators | pad left and right | Q and E |
| Horn; in the ambulance its air horn; the police officer's raised arm | press the left stick | H |
| The ambulance's siren on or off, remembered | Select | G |
| Camera distance | pad up and down | wheel |
| Jobs phone | left shoulder button | Tab |
| The scooter's boost | left shoulder button, held | Shift |
| The scooter's hop | right trigger, held and let go | E |
| Give the job up, let the passenger out | right button | F |
| Leave | Start | Esc |

In the menu, up and down choose the vehicle and left and right its paint. The game reads a gamepad
nowhere else. `godot/tests/drive_mode_test.gd` covers the motion, the gears, the springs,
the menu and the gamepad.

## Planned: beams, later lamps and glass (`RENDER-67`)

**Planned, after `RENDER-66`.** The lamp regions are in the models from the pilot on.

| Lamp | On when |
| --- | --- |
| `daytime` | the car is driving, by day; dimmed at night |
| `low_beam`, `tail` | driving, and the global night value is above zero |
| `high_beam` | lights on, and the road has no street lights, and no vehicle is ahead in its lane within 150 m, and none is oncoming on the road's opposite lanes within 300 m |
| hazard (both indicators) | a state that fits (a breakdown, an emergency stop); not a truck at a dock, which is parked (`RENDER-66`) |

- The high-beam rule is cosmetic: no speed, route or headway reads it. It is decided per posed
  car in the snapshot from the road's street-light flag and two lane-bucket lookups, O(log cars
  in a lane) ahead and O(opposite lanes × log) oncoming, only for posed cars on unlit roads at
  night. Vehicles beyond the current road are not seen.
- To stop flicker at the thresholds the frame job keeps one bit per drawn car, with on and off
  distances of 150 / 180 m ahead and 300 / 350 m oncoming.

How the light is shown, through the three existing layers with a per-car high flag and no new
light type:

| Layer | Low beam | High beam | Bound |
| --- | --- | --- | --- |
| Lit lens (emission) | yes | yes, its own faces | part of the body draw |
| Glow point per lamp entry | as today | larger and brighter | 2 triangles per lamp; collapses when off |
| Real spot lights, the 12 nearest within 100 m | 60 m range | 120 m range, narrower | a fixed pool; the cost follows reach |
| Beam box on the ground, 70 to 450 m | as today | stretched to 150 m only for cars whose bit is set | fill rate; high-beam cars are isolated by the rule, so few are in view at once |

Glass, later, on the ids and the cabin picture the models already carry:

- **Tint variety:** darker rear glass (ids 34, 35) on a share of cars, picked by the paint's
  hash. One multiply in the shader.
- **Lit cabin at night:** the emission on `glass_saloon`, `glass_door` or a cab's glass comes on
  from one more lamp bit. Same draw, no new texture.
- **See-through glass with an interior, nearest tier only:** for the few cars closest to the
  camera, on LOD0 only, the game splits the glass-id faces into a second, transparent surface at
  load and draws the model's optional interior mesh (`<name>_interior.glb`, the sidecar's
  `interior`, about 400 triangles) inside it. A model without an interior keeps opaque glass.
  It is not part of the first renderer because it breaks the one-draw rule (a second, blended
  draw per bucket, and the interior's own draw), transparent instances of one MultiMesh are not
  sorted against each other, and the fade and the shadow twins need a second material. Limited
  to the nearest cars the cost is bounded by a fixed count; anywhere else there is nothing to
  see.
