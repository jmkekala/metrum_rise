# Earthworks / Engineered Ground

## Purpose

This document owns the shared engineered-ground contract for local terrain overrides such as road
cuts, embankments, flat building pads, and future retaining structures.

The first live road client was closed under [`ROAD-01`](roadmap.md). Building-site support tie-ins
now share the graded terrain surface (`TERRAIN-07`); future terrain closure, plot-foundation, or
retaining work should extend this document under its own tracked ID instead of duplicating the same
terrain-override rules elsewhere.

It answers these questions:

- what `source terrain`, `visual terrain`, and `engineered ground` each mean
- which subsystem owns the support surface, cut / fill envelope, and terrain tie-in
- how local ground overrides participate in rendering, picking, and chunk invalidation
- why a single-height terrain grid is not sufficient to represent every engineered-ground case
- what the current runtime does today and what the longer-term shared target must become

It does not own:

- lane routing, junction routing, or roadbed section generation details
- terrain chunk storage internals or water runtime rules
- zoning legality, frontage semantics, or building program rules

Those remain owned by [`roads.md`](roads.md), [`terrain.md`](terrain.md),
[`zoning.md`](zoning.md), and [`building_allocator.md`](building_allocator.md).

## Document Conventions

Interpretation rules:

- `current runtime` means the shipped implementation in the repository today
- `shared target` means the required long-term subsystem contract across multiple clients
- `must` means required for the owning contract
- `should` means intended unless a better measured implementation replaces it
- `may` means optional

Terminology:

- `engineered-ground client`: a subsystem that owns a local support surface and the surrounding cut
  / fill transition back to terrain
- `support surface`: the authoritative local surface that terrain must support, such as a roadbed
  or flat build pad
- `placed client`: a committed engineered-ground client whose support surface must remain fixed
  until the player explicitly edits, moves, or removes that client
- `footprint`: the directly owned top surface area of the client
- `earthwork margin`: the local transition zone outside the footprint where terrain ties back
  toward source terrain
- `tie-in boundary`: the outer edge where engineered ground hands ownership back to visual terrain
- `local earthwork mesh`: a local owner-controlled cut / fill mesh that represents the engineered
  slope, retaining face, closure, or other tie-in geometry near the footprint

## Shared Model

### 1. Source Terrain Remains The Authored Ground

The engineered-ground system must not rewrite authored source terrain.

The terrain runtime continues to own:

- source terrain
- visual terrain storage
- chunk residency and upload boundaries

Engineered-ground clients contribute derived local overrides that affect the visible world surface,
not the authored source terrain.

### 2. Clients Own Local Support Surfaces

Each engineered-ground client owns one authoritative support surface for its footprint.

Current and planned clients include:

- roads, using the compiled roadbed
- buildings, using a fixed flat structural foundation, entrance landings and usable yard interior;
  authored `[[site_surfaces]]` partition that support and the graded lot-edge tie-ins by material
- future parking platforms, rail beds, retaining structures, or other built ground

The support surface must not be inferred from the terrain heightfield after the fact.

### 3. Heightfields Alone Are Not The Long-Term Visual Carrier

A single-height terrain grid can only store one height per `(x, z)` position.

That is not sufficient to cleanly represent all of these at once near the same footprint edge:

- uphill cut face
- support surface
- downhill fill / support

Structural terrain stamping may still be used for explicit bridge / tunnel / retaining cases, but
ordinary grounded roads must solve the road / terrain boundary through road-owned top surfaces plus
Rust-generated stitched terrain topology.

Superseded for ordinary grounded roads and building pads by [`TERRAIN-07`](terrain.md#graded-terrain-surface-terrain-07) (approach B,
decided by the user 2026-10-25; draft spec): a heightfield graded at 0.5 m near footprints carries
the cut and fill slopes, the road's top surface owns its footprint, and an exact seam mask plus road
skirts form the seam. Vertical faces (retaining walls, abutments, portals) stay client geometry.

### 4. Placed Client Surfaces Stay Fixed Under Later Terrain Edits

Placement and later terrain authoring are separate operations.

Required rule:

- placement-time grounding may choose the initial support surface for a client
- once a client is committed, later terrain-authoring edits must not move that client's support
  surface implicitly
- later terrain edits must instead recompute the surrounding earthworks and tie-in back to terrain
  around the already placed client
- moving, regrading, or deleting the client remains an explicit client-edit operation, not a side
  effect of terrain brushes

This rule applies equally to linear clients such as roads and to area clients such as placed flat
building-site support footprints.

The gameplay brush's **Roads follow** switch is that explicit edit (`TERRAIN-75`): with it on, the
roads under a stroke move with the ground at release, and each building fronting a moved road is
re-seated by the placement height rule ("Placement Chooses One Flat Foundation Height") on the
moved road and the new ground, its pad, house and paved yard, as one level piece, in the stroke's
undo group. Where the setback cap leaves no height and the building would hang over or under its
street, that cap is 1:2; where no height is left even so, the stroke is undone (`TERRAIN-94`). With it off, roads and buildings keep their heights ([`terrain.md`](terrain.md#gameplay-terrain-shaping)).

A road on the ground sits with its kerb line at the ground (`TERRAIN-77`): where a car road takes
its height from the ground (the stroke solve, the editor's terrain sync), its carriageway lies one
kerb step (`CURB_STEP_HEIGHT_M`, 0.12 m) below the ground, so on flat ground the sidewalk top, the
pads that take their height from it, their drives and the lawns meet level. Roads follow moves a
road by the ground's change, so a seated road stays seated ([`terrain.md`](terrain.md#gameplay-terrain-shaping)).

### 5. Earthworks Derive From The Client Support Surface

Earthworks must be generated from the client-owned support surface, not from ad hoc terrain
flattening.

Required rule:

- inside the footprint, the visible world surface is the client-owned surface
- inside the footprint, visual terrain is not a visible carrier:
  - for grounded roads, asphalt, shoulder / curb, and sidewalk geometry are the visible ground
  - terrain fragments under those road-owned bands must not be rendered
  - the road-owned top surface follows the client-owned solved profile rather than a separate
    world-horizontal terrain plane
  - physical road profiles remain distinct from hard-pinned junction solver controls; clipping,
    splitting and support materialization must not substitute those controls as visible heights
  - node/span footprint ownership does not define an elevation plateau: junction approaches may
    change elevation inside node-owned surfaces, using the final `RoadEditPlan` physical profile
  - bends preserve their fitted grade; crossing cores and material seams use matching heights,
    and straight footprint boundaries retain any non-linear elevation supports
  - source terrain is not blended or drawn there; the client-owned support surface replaces visual
    terrain locally inside the owned footprint
- outside the footprint but inside the earthwork margin, the visible world surface transitions back
  toward source terrain using deterministic cut / fill rules
- the seam between the road-owned top surface and surrounding terrain must be covered by a
  deterministic carrier: since [`TERRAIN-07`](terrain.md#graded-terrain-surface-terrain-07) the
  graded terrain is discarded exactly inside the footprint ([the exact seam
  mask](terrain.md#the-exact-seam-mask)) and the road's skirts close the seam below its outer
  chains ([skirts](terrain.md#skirts))
- terrain suppression alone is not a seam solution; it may only hide terrain under geometry that
  actually exists
- for grounded clients, the runtime must not render a second visible support mesh under an ordinary
  grounded footprint just to hide terrain overlap
- ordinary grounded roads must not render a visible closure strip, carpet, or second support mesh;
  the mask and the skirts are the only ordinary seam carriers outside the road-owned footprint

The legacy exact cut's seam contract (terrain patch topology clipped to the footprint loops by a
constrained Delaunay triangulation, seam vertices at road heights, grading guide samples, the
Spade and `i_overlay` contract, atomic CDT windows and water's road clip) was deleted with its code
by `TERRAIN-07-G` and is archived in
[`archive/terrain_legacy_surface_2026-10-25.md`](archive/terrain_legacy_surface_2026-10-25.md#from-earthworksmd-section-5-the-legacy-seam-contract).

For roads, that means:

- grounded road footprint support is owned by the committed road top surface
- the planned longitudinal profile preserves a local source-supported grade envelope; endpoint
  slope alone must not erase an interior hill or valley. Junction finalization keeps a supported
  hillside corridor authoritative, and terrain compilation consumes that same final profile
- when multiple committed road-owned top surfaces overlap at the same XZ, terrain support clearance
  uses the lower top-surface envelope so terrain remains below every visible road-owned face; this
  does not change visible-surface picking, which still resolves the topmost rendered surface
- away from junction transitions, committed road sections are laterally flat and sidewalks use
  `road_height + curb_step`; near crossings, lateral offsets follow the shared solved crossing
  plane relative to the physical centerline, without replacing its longitudinal height
- drainage crown, banking, and terrain-derived crossfall are not part of the road support surface
- bridges limit that support to abutment-owned grounded regions
- tunnels limit that support to visible portal-owned grounded regions
- grounded `Standard` roads replace the near-road visible terrain locally:
  - asphalt and sidewalk render as the visible terrain replacement inside the road-owned footprint
  - the graded terrain is discarded inside the footprint by the exact seam mask and meets the
    road at its skirts ([`TERRAIN-07`](terrain.md#graded-terrain-surface-terrain-07))
  - the runtime must not render a separate visible cut / fill support mesh or ordinary closure strip
    below or beside grounded asphalt or sidewalk
- structural or intentionally exposed cases such as bridge abutments, tunnel portals, or future
  retaining variants may still render explicit earthwork / wall geometry where terrain alone is
  not the intended visible carrier

The system must not treat "sample terrain at the centerline and widen it later" as the shared
earthworks model.

### 6. World-Surface Query Precedence Must Be Explicit

Terrain-only queries remain authoritative against source terrain.

Visible world-surface queries must resolve in this order:

1. client-owned top surface
2. client-owned local earthwork geometry only when that geometry is intentionally surfaced
3. visual terrain
4. source terrain only for terrain-only APIs

This rule must stay shared between roads, future build pads, and any other engineered-ground
clients.

### 7. Invalidation Must Stay Chunk-Local

A local client edit must invalidate only the touched local region.

Required rule:

- only touched derived terrain regions are rebuilt: a road or site edit re-grades only the graded
  tiles it dirties
- only touched engineered-ground caches are rebuilt
- unchanged world regions keep their existing graded tiles and cached meshes

The shared subsystem must not fall back to whole-map terrain flattening for one local support
surface edit.

A road edit's preview and commit grade only the 64 m graded tiles the edit dirties, from the
outer chains of the pieces it rebuilds and the sites near them; the commit adopts the preview's
tiles when its inputs equal the preview's, and undo restores the tiles its record keeps
([`terrain.md`](terrain.md#preview-commit-undo-and-load),
[`roads.md`](roads.md#preview-commit-undo-and-load)). The legacy click-completion plan that
stood here (structural stamps, CDT tiles, joined patch buffers) is [archived](archive/terrain_legacy_surface_2026-10-25.md#moved-at-road-68-h-2026-10-29).

### 8. Authoring Query Domains Must Stay Explicit

Editor and gameplay tools must declare whether they are operating on authored ground or on the
visible engineered surface.

Required rule:

- terrain-authoring tools read and write source terrain only
- visible-surface inspection, placement, and selection tools read the combined visible world
  surface in the precedence defined above
- terrain-authoring brushes must not silently move or regrade an already placed client support
  surface
- engineered-ground clients must not silently intercept terrain-authoring brushes and treat them as
  direct edits to a roadbed, pad, or local earthwork mesh

This keeps authored ground editing deterministic even after local engineered-ground geometry becomes
more capable than the terrain heightfield alone.

## Current Runtime

### 1. Roads Are The Live Client

The current runtime ships roads and level building/yard pads with graded edge tie-ins as
engineered-ground clients.

That means:

- `RoadbedSystem` owns the roadbed support surface
- `BuildingAllocator` owns required flat building-site support clients registered at construction
  start
- authored `[[site_surfaces]]` polygons expand the level support hull inside the lot's tie-in strip
  and paint the graded terrain's paving classes; outside the support pad they follow the pad's
  ramp in front of it (`TERRAIN-78`) or the graded tie-in, not an independent flat sheet
  ([`terrain.md`](terrain.md#sites-pads-and-paving))
- live gameplay must not render authored yard surfaces as loose decal / overlay meshes over terrain;
  their geometry must be the shared support/terrain geometry, without offset or overlapping covers
- grounded roads do not stamp the terrain: the graded terrain grades from the roadbed's outer
  chains, and its exact seam mask discards it inside the footprint
  ([`TERRAIN-07`](terrain.md#graded-terrain-surface-terrain-07))
- bridges do not stamp terrain earthworks; raised spans and elevated terminals render structural
  concrete support instead of terrain fill
- tunnel earthworks remain portal-only and use class-owned endpoint ranges so visible portals are
  not trimmed away before portal visibility is evaluated

Road-specific section and junction rules continue to live in [`roads.md`](roads.md).

### 2. Former Whole-Map Render Boundary Is No Longer The Blocker

The earlier terrain-side blocker for earthworks work was the old whole-map dense render boundary.

That blocker is now removed:

- [`TERRAIN-01`](roadmap.md) is done
- terrain and water rendering now use chunk-local patch upload and residency instead of one
  whole-world mesh plus one whole-map dense steady-state upload
- `10 m` versus `5 m` terrain characterization now runs on the split render path instead of on the
  old overlay-era whole-map render boundary

So the current earthworks problem is no longer "the renderer makes any denser or more local
engineered-ground work pay a whole-world cost." The remaining problem is what the current terrain
representation can express near engineered-ground footprints.

### 3. Terrain Density Is A Blend-Quality Input, Not The Seam Carrier

The terrain heightfield does not carry the grounded-road seam. The graded terrain does: 0.5 m
grading per 64 m tile from the roadbed's outer chains, the exact seam mask and the road skirts
([`TERRAIN-07`](terrain.md#graded-terrain-surface-terrain-07)); terrain density affects far-field
blend quality and patch cost, not correctness under the road footprint.

The current deterministic characterization now proves:

- the `10 m` grid can still show coarse far-field blend facets around a road
- `5 m` or finer terrain may improve that blend quality
- density is not allowed to become the engineered-ground seam fix
- any future baseline move from `10 m` to `5 m` or finer terrain must follow the chunk-local
  terrain / water render-boundary split owned by [`terrain.md`](terrain.md), not the current
  whole-map dense renderer upload path

So terrain density may improve far-field blend quality, but the accepted seam representation is the
graded terrain's exact seam mask and road skirts ([`TERRAIN-07`](terrain.md#graded-terrain-surface-terrain-07)).

### 4. Current Runtime Compatibility Gap On Post-Placement Terrain Edits

The current runtime still violates the fixed-client rule for grounded roads.

Current compatibility gap:

- later terrain edits still resynchronize placed `Standard` road geometry against edited source
  terrain
- the graded tiles are then re-graded from that moved roadbed, so the road can shift instead of the
  terrain alone reshaping around it
- building-site clients now ship as fixed flat in-lot pad surfaces with deterministic sample-only
  perimeter tie-in guides; richer foundation meshes remain later work

### 5. The Graded Terrain Is The Visual Carrier

The terrain renders the graded surface: the 10 m base heightmap plus 0.5 m grading per 64 m tile
near roads and sites, an exact seam mask and road skirts
([`TERRAIN-07`](terrain.md#graded-terrain-surface-terrain-07)). The legacy source / visual buffer
pair and the stitched cut were deleted by `TERRAIN-07-G`; structural cases (bridges, tunnels,
retaining walls) keep client-owned local geometry. The section that stood here is [archived](archive/terrain_legacy_surface_2026-10-25.md#moved-at-road-68-h-2026-10-29).

## Geometry Decision

The former whole-map dense terrain / water render boundary is intentionally not listed here as an
open blocker, because [`TERRAIN-01`](roadmap.md) already removed it.

**Terrain side replaced by [`TERRAIN-07`](terrain.md#graded-terrain-surface-terrain-07) (user, 2026-10-25: approach B; draft spec).** The
piece-owned road carrier, piece-owned tie-in boundaries, fixed clients and the shared query order
below stand. Their constrained-Delaunay parts, stitched terrain topology as the seam carrier and the
ban on skirts and shader discard, are replaced: terrain is graded per 64 m tile from the outer chains
and pads, an exact seam mask discards it inside the footprint, and road skirts cover the
interpolation at the seam. The replaced text is archived in
[`archive/terrain_legacy_surface_2026-10-25.md`](archive/terrain_legacy_surface_2026-10-25.md#from-earthworksmd).

### 1. The Current Corridor-Sheet Prototype Is Retired

The repository currently contains a roads-first corridor-sheet prototype, but it is not the target
solution anymore.

Deterministic choice:

- stop treating a thin visible corridor sheet plus terrain stamping / terrain suppression as the
  final near-road representation
- do not continue polishing the current corridor-sheet prototype as the long-term fix for flat
  ground or arbitrary road angles
- keep only the parts of that prototype that remain architecturally useful:
  1. fixed-client semantics after commit
  2. chunk-local invalidation and rebuild boundaries
  3. visible-world query precedence
  4. bounded render uploads
  5. the rule that terrain is not the sole near-footprint owner
- the replacement target for ordinary grounded roads is the road-owned top surface plus
  Rust-stitched terrain topology; visible road-owned closure / earthwork meshes are reserved for
  structural classes or later explicit retaining variants

### 2. Roads-First Rewrite Uses A Separate Piece/Profile Carrier Plus Stitched Terrain

The next implementation slice is still roads-first, but the geometry contract changes.

Required road geometry contract:

- the logical road graph remains the simulation and connectivity authority only; it must not remain
  the direct visible-shape carrier
- the visible road system compiles a separate deterministic piece/profile geometry layer
- the minimum required visual piece set is:
  1. `Span`
  2. `Bend`
  3. `Terminal`
  4. `JunctionN`
- each visual piece must own one ordered side-aware road profile rather than one anonymous width:
  1. left outer sidewalk edge
  2. left curb / shoulder edge
  3. left carriageway edge
  4. right carriageway edge
  5. right curb / shoulder edge
  6. right outer sidewalk edge
- terrain seam generation must derive from those same piece-owned profile boundaries instead of
  from separate terrain-side widening or generic node-fill polygons
- ordinary grounded `Standard` roads use the road-owned top surface inside the footprint and
  the graded terrain of [`TERRAIN-07`](terrain.md#graded-terrain-surface-terrain-07) outside it; the road skirt hangs from the outer
  chain as part of that seam contract, and no visible closure strip, carpet or second support mesh
  is a seam fix
- structural road classes or later explicit retaining variants may render local earthwork geometry,
  but that path is not a compatibility fallback for ordinary grounded-road gaps
- terrain owns the far-field ground outside the deterministic road-owned footprint and grades
  it from the road's outer chains (`TERRAIN-07`)
- flat-ground cases must collapse toward a visually minimal shoulder / verge join instead of
  emitting a wide apron
- sloped ordinary-road cases must keep asphalt, curb / shoulder, and sidewalk as road-owned top
  surfaces while the graded terrain's mask ends exactly at their outer footprint

### 3. Tie-In Boundaries Follow Piece-Owned Boundaries, Not Coarse Terrain Cells Or Generic Node Loops

The next geometry pass must stop deriving the visible outline mainly from coarse terrain cells or
from the existing compiled road section spacing.

Required first variant:

- each `Span` must derive one left-side and one right-side outer tie-in polyline
- those tie-in polylines must be sampled from terrain at a maximum `2 m` longitudinal spacing in
  world space
- the visible tie-in boundary must not be inferred only from the authored terrain cell grid or
  only from the current compiled road section spacing
- consecutive samples stitch those inner and outer anchors into continuous side geometry per side
- edge-local ownership still stops at deterministic road throats so `Span` ownership hands off
  cleanly into `Bend`, `Terminal`, or `JunctionN` ownership
- `Bend` and `JunctionN` pieces must be built from incident mouth profiles and their ordered band
  boundaries, not from one generic angle-sorted throat-point polygon and not from one global outer
  loop plus one global inner loop
- two-edge non-pass-through nodes and `3+` arm nodes share the same band semantics, but they
  remain different visual piece classes with different builders
- node top-surface ownership must compile to explicit band-owned regions whose seam constraints and
  height owners are preserved through clipping and triangulation; it must not rely on one
  annulus-style ring carrier or a post-overlay nearest-height sampler
- building site surfaces follow the same owner model, but with authored area loops instead of two
  longitudinal side runs; future full building pads extend this with a perimeter tie-in ring

Required seam acceptance checks:

- a flat straight grounded road must show no source-terrain pixels, background pixels, or shadowed
  voids between asphalt / sidewalk and terrain when terrain under the footprint is suppressed
- a diagonal road against the terrain grid must meet the same rule; correctness must not depend on
  alignment to terrain-cell axes
- a sloped road must keep asphalt, shoulder / curb, and sidewalks as the visible top surface while
  the graded terrain meets the road-owned seam (`TERRAIN-07` seam contract)
- a `JunctionN` with any ordered arm count must build seam sectors from adjacent mouth profiles,
  not from a special-case `3`-arm or `4`-arm template
- no terrain fragment renders inside the full asphalt, shoulder / curb, and sidewalk footprint
  (the `TERRAIN-07` mask), so nothing z-fights with the road
- water must not render inside a grounded road-owned footprint; road placement over water must not
  leave a hidden lake plane or transparent fragment wedges between the road mesh and its owned
  support surface (water reads the `TERRAIN-07` mask)
- bridges remain a separate class: midspan bridge decks do not claim grounded terrain ownership
  except at explicit abutment / portal support regions

### 4. The First Required Variant Is Rust-Stitched Terrain Topology (replaced)

Replaced by [`TERRAIN-07`](terrain.md#graded-terrain-surface-terrain-07) (approach B, user 2026-10-25): terrain is not clipped or
triangulated around roads. It is the base heightmap plus a per-tile grading layer, a pure function of
the outer chains, the pads and the base; the terrain shader discards it exactly inside the road
footprint, and road skirts from the outer chains cover the interpolation at the seam. The variant's
text for the deleted exact cut is archived in
[`archive/terrain_legacy_surface_2026-10-25.md`](archive/terrain_legacy_surface_2026-10-25.md#4-the-first-required-variant-is-rust-stitched-terrain-topology).

### 5. Terrain Runtime Rewrites Are Allowed, But The Ownership Contract Is Not Optional

A terrain-runtime rewrite is acceptable if it materially improves the system and still preserves the
shared engineered-ground rules.

Required rule:

- whether the implementation extends the current terrain runtime or rewrites it, the resulting
  runtime must still preserve:
  1. authoritative source terrain
  2. explicit client-owned top surfaces
  3. client-owned local earthwork geometry near the footprint
  4. chunk-local invalidation and rebuild boundaries
  5. visible-world query precedence
  6. no regression back to whole-world rebuild or upload behavior

### 6. Fixed-Client Runtime Behavior Is Deterministic After Commit

The fixed-client rule now has one required runtime interpretation.

Required runtime contract:

- placement-time grounding may choose the initial support surface only before the client is
  committed
- committing the client freezes that support surface for later terrain-authoring edits
- terrain-authoring edits write source terrain only
- after the source-terrain edit, the runtime rebuilds only the touched local earthwork meshes,
  stitched terrain patches, and derived visual terrain around the already committed support surface
- explicit client-edit operations remain the only path that may move, regrade, or replace the
  committed support surface
- if a later terrain edit would make the surrounding cut / fill extreme, the runtime still keeps
  the committed client fixed; later geometry variants may change how that earthwork is represented,
  but terrain brushes must not silently move the client

### 7. Extra Geometry Uses Chunk-Local Client Caches And One Shared Query Order

The extra geometry layer now has one required cache and query model.

Required cache and query contract:

- client-owned top surfaces remain owned by the client that authored them
- client-owned local earthwork geometry is stored in chunk-local caches aligned to terrain chunk
  boundaries
- when a client rebuilds, it must partition the produced local geometry into touched terrain chunks
  instead of keeping one whole-world monolithic mesh
- renderer uploads for that local geometry must stay bounded to the touched chunk caches
- visible-world queries must resolve in this order:
  1. client-owned top surface
  2. client-owned local earthwork geometry for the touched chunk
  3. visual terrain
  4. source terrain only for terrain-only APIs
- the terrain renderer must not draw terrain inside a client-owned top surface or client-owned local
  earthwork geometry; for grounded `Standard` roads the omission is the exact footprint mask of
  [`TERRAIN-07`](terrain.md#graded-terrain-surface-terrain-07), which is the footprint itself and never hides missing road topology
- world-surface picking and visible-surface queries must not require a whole-world scan across every
  engineered-ground client
- rebuilding local earthwork geometry or stitched terrain patches must not force whole-world terrain
  restamps or whole-world render uploads

## Roads-First Rewrite Status

The roads-first rewrite is live: the piece / profile carrier (`ROAD-68`'s constructive roadbed,
[`roads.md`](roads.md#constructive-roadbed-road-68)) owns the road footprint and its outer chains,
and the graded terrain grades from them and masks the footprint
([`TERRAIN-07`](terrain.md#graded-terrain-surface-terrain-07)). Local road ownership uses
chunk-local rebuild boundaries, and the visible-world query order is the graded surface's ([`terrain.md`](terrain.md#queries-for-consumers)).
The building-site target below uses the same graded ownership for area clients. The
stitched-CDT status and hardcut rules that stood here are [archived](archive/terrain_legacy_surface_2026-10-25.md#moved-at-road-68-h-2026-10-29).

## Building-Site Target (`EARTH-02`)

`EARTH-02` is the live first-pass target for building yards, pads, and authored site surfaces.
Buildings register a required flat support footprint at construction start, and the graded terrain
grades their pads and paving as it grades roads ([`terrain.md`](terrain.md#sites-pads-and-paving)).
The dated records below (2026-09-10 and 2026-09-11) describe the CDT clip and its contract
revisions that `TERRAIN-07` replaced; they are evidence for those builds.

### 1. The Runtime Site Support Footprint Is Protected

The v1 runtime building-site authoring envelope is the occupied lot rectangle:

- for zoned private buildings, the claimed zoning parcel area occupied by the asset's
  `lot_width_cells` and `lot_depth_cells`
- for explicit buildings, the explicit placement footprint defined by the asset and allocator

The required flat support footprint is the area that terrain may never enter after placement. The
occupied lot rectangle remains the reservation / overlap envelope, while runtime derives the
required support footprint from mesh parts, entrance landings, and authored yard material regions.
Yard support vertices are clamped to the lot rectangle inset by **2 m** on all sides before joining
the existing convex support hull; a surface marked `setback` (a drive or walk across a lawn
setback, [section 13](#13-lawn-setbacks-build-05)) does not join it. For very small lots, the inset is capped at half each half-extent.
This makes the usable yard level while reserving road, neighbor and rear-ground transition strips.
Directly in front of the pad the front strip is no longer graded ground: it is the pad's ramp
(`TERRAIN-78`), the straight surface from the pad's edge to the road's outer edge, lawn and paving
alike ([`terrain.md`](terrain.md#sites-pads-and-paving)); a site has the one front strip since
`PARCEL-12` removed corner assets and their side-street strip. Beside the ramps and along the other lot edges the strips stay
terrain-owned tie-ins. The terrain brush holds a ramp as it holds the pad.
Structural mesh support uses the imported LOD0 bounds, transformed with the same position, yaw,
scale and pivot convention as rendering. It is not expanded by a fixed-radius estimate or reduced
by the yard inset. Godot imports these bounds once per distinct mesh path during pack loading;
the asset registry retains them for pure Rust site derivation, with no per-building file I/O.
Buildings with an unimportable mesh are skipped with a pack warning, not assigned invented bounds.
An authoritative pack refresh rebuilds site clients and entrance caches, advances site revisions,
and invalidates the old/new terrain envelopes. Load regenerates sites from the current asset bounds.
Part transforms now share the editor's positive-Y yaw (+X toward -Z), including scale and pivot;
rendering also reuses the allocator's frontage basis. CDT revision **13** invalidates derived
terrain products made with the former opposite-sign part yaw. Authoring files are unchanged.
Driveway, parking and loading anchors
alone do not expand the pad. Road-facing entrance support stays behind the exact road /
sidewalk boundary by a deterministic clearance so the frontage strip is a ramp/apron region
(the pad's ramp in front of the pad, `TERRAIN-78`; a tie-in beside it) instead of a second hard
terrain-CDT loop sharing the road seam. Terrain, road, and apron tie-ins
start outside the support footprint; they must not cross back through it, and apron guides remain
sample-only so neighboring site or road windows cannot gain extra hard CDT rails. Authored
`[[site_surfaces]]` polygons do not define separate terrain-ownership cuts. They define
material regions on the final support triangles, such as asphalt, concrete, paved yards, or
walkways. Outside the level support pad, those triangles can rise or fall to match the whole frontage.
Partitioning preserves triangle planes and area; road boundary heights remain authoritative.
The retired `y_m` key (once a flat-editor preview offset, now read and ignored; [asset editor](asset_editor.md)) was never a gameplay displacement or raised-platform contract.

On a curved street a lot is still a rigid rectangle (`ZONE-04`), so its front line is a chord and
the road bends away from it, up to about 1.5 m on the curves players draw (`ZONE-07`). Paving drawn
to within 0.25 m of the front line runs on across that verge to the road: each building measures
the gap between its front line and the outer edge of the road in front of it at both ends and the
centre (`Building::front_gap_m`, from the road edge R-tree, so O(nearby road points)), and each
front vertex moves toward the road by the gap at its position, through those three samples, plus
0.1 m that tucks under the sidewalk. The extension is a material region on terrain triangles like
any other paving, so it follows the ground. The gap is derived, never saved: placement measures it
with the site support, loading measures it again, and a reattachment that changes it rebuilds that
site. A gap under 1 cm is rounding and moves nothing; a sample with no road within 4 m, a lot
corner past the end of its road, reads zero.

The site CDT cutout uses the exact flat-support boundary and height, also used by the foundation
mesh and ground queries. The former 2 cm inward cutout offset is removed: it let the terrain
transition begin inside the flat pad and disagree with its height query at the edge. Rust/Godot
CDT contract revision **13** includes that boundary fix and the shared part-transform correction.
Cars and walkers use this same surface
ownership during entry and exit; see [`entrance_and_exit.md`](entrance_and_exit.md#render-height-ownership).

Zoning is not an engineered-ground client:

- creating, previewing, dragging, resizing, or rezoning parcels must not alter source terrain,
  visual terrain, road surfaces, or site surfaces
- terrain integration begins only when allocator placement accepts a building on a parcel

### 2. Asset Editor Is WYSIWYG For The Flat Lot

The asset editor previews the asset on a flat local lot with the authored lot dimensions, not
on an abstract infinite grid. The authoring view should show:

- the lot boundary as the reservation / overlap footprint
- the derived required flat support footprint that runtime keeps terrain out of
- the building mesh parts on that flat plane
- `entrance`, `driveway`, `parking`, and `loading_bay` anchors in the same local coordinate space
- authored `[[site_surfaces]]` polygons as material regions on top of the flat lot

This editor view is WYSIWYG for local layout and materials. It is not responsible for choosing the
world height of the site; runtime placement still chooses that height from road / driveway /
neighbor context.

### 3. Placement Chooses One Flat Foundation Height

Every accepted building has one support height shared by its structure and usable yard interior:

```text
building.support_height_m = site_plane_y
```

For normal roadside buildings, height selection is deterministic:

1. Build candidate connection points from authored `driveway` anchors.
2. Convert anchors to world space using the accepted building transform.
3. Project/query each candidate against the claimed road edge and side.
4. Sort valid candidates by distance to the frontage edge, then by authored anchor order.
5. Select the first valid driveway as the primary driveway.
6. Sample the existing visible road/world surface at that connection.
7. Use that height as the preferred plane, not an immutable height constraint.
8. Intersect every driveway's grade interval, the road interval (every grounded road seam within
   the 64 m reach within 1:2 of the pad, `TERRAIN-82`, [`terrain.md`](terrain.md#sites-pads-and-paving))
   and the feasible height intervals of the existing perimeter/corner grading rays. Choose the
   feasible height closest to the preference; equal-distance ties choose the lower height. The
   building and usable yard remain level. A pad that cannot meet its road within 1:2 is refused
   (`SiteSupportTieInInvalid`): a wide paved front on a climbing street centres on it or does not
   build. The standing pads near it narrow that choice by the neighbour rule (section 4,
   `TERRAIN-83`): the new pad shifts within what its street allows, and is refused
   (`NeighborSiteHeightConflict`) only when no allowed height is left. A setback drive or walk
   ([section 13](#13-lawn-setbacks-build-05)) narrows it once more, after the rays and before the
   neighbours, to the heights its eased ramp allows within the setback cap
   (`SetbackRampTooSteep` when none).
9. Validate all terrain tie-ins before accepting the solved plane. Never move the road or
   neighboring committed pads.

If an asset has no driveway anchors, the fallback connection is the parcel frontage midpoint on the
claimed road side. All currently implemented placement modes are road-bound: an explicit service
or industry asset must not silently substitute source terrain when the road surface is missing.
Placement is rejected with a diagnostic. A future genuinely non-road mode requires an explicit
eligibility contract rather than checking only `placement_mode = "explicit"`.

The `main` entrance does not choose the site height. It sits on the flat site plane chosen from the
road / driveway rule above.

After the support height is selected, placement validates the required flat support footprint:

- the support footprint must be non-degenerate
- deterministic edge and corner samples must find terrain or visible road surface outside the
  support footprint within the building-site apron envelope
- the height delta from the support plane to that tie-in target must fit the shipped terrain
  tie-in slope budget
- driveway-to-pad height deltas must fit the same 50% maximum grade over their available XZ run
- grading probes include the full existing envelope endpoint (20 m on 10 m terrain), not only
  the interior power-of-two rings; validation and emitted grading guides use the same distances
- if no legal tie-in exists, placement is rejected before the building is committed

### 4. Multiple Driveways And Neighbor Sites Are Validation Inputs

Multiple driveways are allowed, but they do not create multiple site heights.

Required rule:

- primary driveway: closest valid driveway to the frontage edge; tie-break by authored anchor order
- secondary driveways: their driveway-to-pad grade intervals enter the solve like the primary's,
  so two gates may differ by what their runs take within 1:2 (`TERRAIN-82` dropped the v1
  `0.35 m` threshold between connections, which kept a two-gate design off any street climbing
  more than about 1.8 %)

Neighboring placed sites are fixed clients:

- existing neighboring site heights must not be moved, averaged, or repaired by a new placement
- **the neighbour rule** (`TERRAIN-83`, decided 2026-11-30, the design's E2 to E4 (a)): two pads of
  different buildings may differ in height by at most `0.5 d + 2.0 m`, `d` the distance between
  their outlines. `0.5 d` is what the 1:2 bank between them grades; the rest stands as a wall at
  the lower pad's edge, at most 2.0 m tall. Touching pads (`d = 0`) may therefore terrace by
  2.0 m; the `0.10 m` touching rule of v1 is folded in. Every standing pad within the graded
  terrain's 64 m cap counts (farther pads cannot shape the ground at all).
- the rule enters the height solve as one more interval per near pad, `[H_n - 0.5 d - 2,
  H_n + 0.5 d + 2]`, intersected with the driveway, road and ray intervals, so the second pad of a
  pair shifts within what its own street allows before it is refused. Whether a lot is refused
  can depend on which neighbour was built first; the order is the allocator's fixed candidate
  order, so the same save gives the same town.
- pairs already over the limit (older saves) are left as they stand; nothing is handled at load
- the zoning check of a whole lot's interior applies the rule to the pads that touch it only
  (as it keeps off the road rule): the interior stands for every design, and a real pad on the
  lot keeps its own distance from the neighbours

When the solved pad conflicts with a neighboring fixed site, placement is rejected. The runtime
must not average or move existing road and neighbor heights. Until `TERRAIN-83` round W2 draws
the wall, the step at the lower pad's edge is the graded terrain's lattice cell stretched across
it ([`terrain.md`](terrain.md#sites-pads-and-paving)).

### 5. Terrain Integration Uses The Same Topology Ownership As Roads

The placed building site replaces visible terrain inside the required flat support footprint.

Required runtime behavior:

- source terrain remains unchanged
- the support footprint is clipped out of visual terrain topology
- building and usable-yard top surfaces render on the flat support plane; edge/apron paving
  partitions the final terrain mesh
- terrain outside the support footprint stitches to the site boundary through the same Rust-owned
  terrain-patch / CDT ownership model used by grounded roads
- boundary vertices at the site seam reuse the site plane height, not resampled source terrain
  heights
- visible-world height and ray queries see road surfaces, foundation tops, and current compiled
  terrain triangles; the visual heightfield is the fallback outside compiled engineered ground
- no shader mask, z-bias, loose overlay mesh, terrain alpha, or hidden second support plane may hide
  missing topology

Removal rule:

- removing a building removes its site client
- visual terrain rebuilds from source terrain plus remaining roads and building sites
- v1 does not leave persistent foundation, asphalt, or yard remnants after removal

Construction rule:

- the flat site client is registered at construction start, before the rising building animation
  finishes
- construction pads and scaffolding reference the committed site plane; the unfinished private
  building model may rise from below it without changing the authoritative support or terrain

Shared placement lifecycle:

- Zoned, service and explicit industry assets use the same support preparation, site installation,
  revision/invalidation finalizer and pending-site terrain update mechanism. Zoning and economic
  eligibility remain separate from geometry.
- Site creation, redevelopment and removal record their bounds inside allocator mutators, not in
  caller-specific demand reports. Simulation placement/cadence entry points consume the same
  outbox to invalidate local terrain payload generations.
- Road attachment projection is nearest in XZ but stores the 3D physical arc-length fraction used
  by road sampling and save/load. Mixing 2D projection distance with 3D sampling moves sites along
  sloped roads and is forbidden.
- This is one geometry/update contract, not a new atomic building/terrain renderer transaction.
  The `farms.sqlite` save reproduces rejected terrain publication: overlapping site/road guide
  heights and ungraded building aprons at tile sides are corrected below. The unsaved live view
  remains unavailable; construction animation and delayed/failed terrain publication must still
  be distinguished from a wrong final support plane.

### Saved Farm City Terrain Rejection (2026-09-11)

`buildings.log` records rejected terrain patch `(22, 0)` after loading `farms.sqlite`. An engine-free
replay with the save's seven asset manifests and imported model bounds reproduces the failure.
Road guides sampled source terrain while site guides independently targeted nearby road heights:
two samples roughly 2.5 cm apart differed by 0.88 m, producing triangle slopes above 490. The
exporter correctly rejected those faces and therefore the patch. Separately, building footprints
were excluded from shared-side halo grading, allowing a pad apron to meet an ungraded tile edge.

Site and road guides now share the source-terrain height authority. Pad boundaries retain their
fixed support height, and CDT derives the graded transition. The obsolete separate site-guide
height solver is removed; support-placement feasibility still checks actual road connection
heights. Both tiles grade their boundary samples against the uncut building footprint, including
when only its apron enters the neighboring tile. CDT contract revision 14 invalidates older
derived geometry. Mesh rejection thresholds and the prohibition on raw-heightmap fallback remain.

A failed live terrain batch can retain the previous ground while newly placed buildings already
use their pad elevations; a reload has no previous ground to retain. This explains a mechanism
consistent with the reported floating/buried buildings followed by a missing chunk. The original
unsaved view was not recorded. The corrected save replay validates every rebuilt patch and samples
the visible support height at each foundation triangle's centre.

The change uses the existing local tile inputs and spatial queries. Canonical grading remains
O(samples × local boundary edges), and guide generation replaces nearest-road searches with O(1)
terrain samples. No per-agent or per-tick work, new spatial index, or city-wide scan is added.
New Game clears city/terrain state as before, now advances the terrain payload generation, and
resets its camera and save filename; unchanged camera framing did not indicate two simulation maps.

Fresh verification for this change:

- Includes populated-city reset, rejection of old-world terrain acknowledgements, matching apron
  heights across tile sides, and a Rust/Godot contract version check. Release build, rustdoc and
  formatting/diff checks pass without compiler warnings.
- Godot camera/save-load and terrain/road renderer regressions pass. These are headless CPU
  geometry/frame and instance-count checks; Xvfb could not create a display, so GPU readback was
  not verified.
- Unprofiled release measurement: `RAYON_NUM_THREADS=24` and the test binary with `--exact
  nodes::sim::core::tests::building_site_terrain::building_site_terrain_rebuild_benchmark
  --ignored --nocapture`. Three separate processes, two warmups and 20 measured rebuilds each, use
  the existing four-yard Kuopio fixture; placement and road compilation are outside timing. All
  **27 patches / 586 tiles** pass final mesh validation. Assembly p50: **86.203 / 84.163 / 88.706
  ms**; CDT/buffer build p50: **45.912 / 46.483 / 43.565 ms**. This measures complete fixture
  terrain rebuilding, not a single building placement or a before/after speedup.
- Populated-map locality: same executable and 24 Rayon workers, run alone with `--exact
  nodes::sim::core::tests::road_plan_scaling::populated_paved_road_plan_scaling --ignored
  --nocapture`. Across 0 / 1,000 / 10,000 / 100,000 remote buildings, matching remote parcels, 0 /
  4 / 40 / 391 remote roads and 24–600,024 agents, the four local paved sites produce identical
  terrain products. Plan p50 stays **22.196 / 21.769 / 21.015 / 21.240 ms**, and worker p50 stays
  **22.750 / 22.170 / 22.468 / 22.105 ms** (100 samples/level). One-time snapshot cost, outside
  those timings, is **0.010 / 0.052 / 0.352 / 3.359 ms**.
- Build identity: release test executable SHA-256
  `a92c2250a3fa3f04f671f7e7339157457bfe1ad31da2cee7ac1a1190686364b7`;
  deployed library SHA-256 `725c26f69ad6230e0407407df7d39449551060497d2ae1a640f370e54127c708`.

### 6. Determinism And Performance

The building-site implementation must reuse existing ownership and indexing systems:

- `BuildingAllocator` placement lifecycle and parcel claims
- zoning parcel geometry for lot footprints
- `Building.support_height_m` for the chosen flat support plane
- `RoadbedSystem` / visible-world queries for road connection height
- the graded terrain's site grading, as grounded roads use it ([`terrain.md`](terrain.md#sites-pads-and-paving))
- building chunk indices for nearby fixed-site adjacency checks
- asset `[[anchors]]` and `[[site_surfaces]]` schemas for local layout metadata
- building-site render buffers are rebuilt from allocator revisions, not every frame
- foundation material partitions are cached per derived site; terrain material partitions are built
  off-thread per affected patch using the existing polygon CDT and an R-tree over local material
  regions: a strictly convex surface is one region, a non-convex one its triangles, and a split
  point is computed from its segment's lower end so the faces sharing a segment split it alike
  (`ROAD-68-D`; a region's own triangulation diagonal left T-vertex cracks before). No
  city-wide building query or new global spatial index is introduced.
- exact paving inputs participate in terrain-buffer reuse and RoadEditPlan site dependencies;
  a material-only edit can reuse geometric CDT windows but must rebuild the final material partition
- point queries allocate nothing and use the existing patch/64 m CDT tile grid, then the road
  compiler's existing triangle lookup grid (4 m initial cells, at most 256 cells per tile).
  Immutable tile-local indices are built off-thread and reused with unchanged CDT windows.
  Ray queries visit intersected patch rows/columns and tiles, never compile terrain in a query.
- Height/picking queries require matching generations and the same complete terrain acceptance
  checks as rendering. Finite vectors alone cannot authorize conflicted or pathological output.
- In-place level changes validate the new asset support at the existing fixed site height, through
  the same local solver; unsupported changes reject before modifying the building or its terrain.
  Paving regions carry material/layout only, not an independent or duplicated elevation field.
- asynchronous site-terrain rebuilds copy only chunk-indexed sites overlapping the affected patch;
  site grading samples the bounded road-surface ownership index and must not scan all buildings or
  all compiled roads
- creating, changing, or removing a site invalidates only intersecting terrain payload revisions;
  it must not invalidate unrelated patches or permanently add a site-only patch to road ownership
- road and building-site ownership remain distinct authoritative sets plus one engineered union;
  raw terrain is forbidden for the union, and every refined Rust payload carries that provenance so
  renderer safety cannot depend on a later Godot membership query

Deterministic ordering rules:

- driveway candidates sort by distance to frontage edge, then authored anchor order
- neighboring sites sort by stable building index / parcel id before validation or merge handling
- dirty terrain/site patch rebuilds run in canonical chunk order
- no unordered hash iteration may decide accepted height, rejected height, or emitted seam topology

### 7. Initial Graded-Yard Regression Coverage (2026-09-10)

Historical verification for the initial gap fix, before the level-yard follow-up below. These
measurements validate their recorded binary, not the later footprint change.

The initial frontage-gap fix kept only mesh support and entrance landings level. Yard materials partition
the already solved foundation/terrain triangles, so they cannot leave a separate elevated or sunken
yard sheet beside the sidewalk. The renderer, height queries, pedestrian ground sampling and picking
consume that geometry. RoadEditPlan retains the same paving inputs and final material buffers through
preview and adoption. A second reproduced defect, an inside-boundary CDT guide within a micrometre
of the tile side at a conflicting height, now joins the exact boundary within the existing 1 mm
canonicalization tolerance; outside halo samples remain outside.

The later shared-side correction (CDT revision 12) applies this welding symmetrically before
containment. Samples within the side tolerance join the exact boundary in both tiles; more distant
halo samples remain excluded. Otherwise the neighboring tile can discard the same grading sample
and bridge its elevation with an unsplit terrain edge, reopening a narrow gap inside a paved apron.

The reference `benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite` is unchanged:
SHA-256 `e1d7e0baf4eefd23293f0a770345f50e455815124c0a0920aefe10cc7a1033c0`.
It still contains 70 roads and no saved buildings or parcels. The companion `building-site.toml`
provides a portable 20 × 20 m residential lot and paved frontage; tests register it in memory and
use production zoning/placement without installed user assets. Its SHA-256 is
`70d99572341f7be954cb565b40467a2c32ee0ef6b2981c3cd7f147081443c300`.

`nodes::sim::core::tests::building_site_terrain` covers:

- Six adjacent yards on each of +15% and −15% roads, on both sides; foundation triangles stay flat.
- Eight recorded placements at the midpoints of saved edges 3, 9, 15 and 18, on both sides.
  Four are accepted; `(9, +1)`, `(15, −1)`, `(15, +1)` and `(18, +1)` deliberately retain
  `SiteSupportTieInInvalid`. The test asserts these outcomes instead of moving rejected lots.
- 160 interior samples per accepted yard compare rendered paving, world height and picking within
  3 mm, plus 19 frontage samples within 5 cm of the road at a 25 mm inward offset.
- A later T-road edit beside the synthetic yards retains exact ready-preview/adopted buffer identity
  and repeats yard coverage checks.
- Asphalt-to-concrete changes reuse unchanged CDT windows but rebuild final material buffers.

These are reconstructed regressions, not a reproduction of the screenshot's exact save and assets.
The tests do not promise arbitrary terrain/lot compatibility: secondary-driveway and adjacent-pad
height conflicts remain placement rejections. No change to those acceptance thresholds was needed.

Verification commands, run from `rust/` unless a repository-root path is shown:

```bash
cargo test --release --lib
cargo build --release
cargo doc --no-deps
RAYON_NUM_THREADS=24 cargo test --release --lib populated_road_plan_scaling -- --ignored --nocapture --test-threads=1
RAYON_NUM_THREADS=24 cargo test --release --lib populated_paved_road_plan_scaling -- --ignored --nocapture --test-threads=1
RAYON_NUM_THREADS=24 cargo test --release --lib graded_yard_height_query_benchmark -- --ignored --nocapture --test-threads=1
# Repository root, after deploying the release library to godot/bin:
godot --headless --path godot --log-file $ARTIFACTS/metrum-yard-godot-engine-indexed.log --script res://tests/road_junction_preview_test.gd
xvfb-run -a godot --display-driver x11 --path godot --rendering-method gl_compatibility --log-file $ARTIFACTS/metrum-yard-rendered-engine-indexed.log --script res://tests/road_junction_preview_test.gd
```

Fresh Rust result: **1,640 passed, 5 intentionally ignored measurements, 0 failed**, including
the unchanged Kuopio road replay's 39 strokes and 158 profile checks. The three commands above
explicitly run the relevant ignored measurements. Release build and rustdoc emit no warnings.
Both Godot runs pass (Godot 4.7.2; Xvfb uses llvmpipe OpenGL 4.6/Mesa 26.2.2). Godot's
regression checks the actual packed vertex/color upload, rejects incomplete material tags, and
under Xvfb renders a graded paving triangle through the real terrain shader; headless mode only
checks the payload, not rasterized shader output.
Deployed release-library SHA-256:
`3432fe089e4ff108859a9942c61e6b404f77edc09861e0749aafa5befd644966`.

Performance acceptance uses sequential, unprofiled release runs on the same host, Rust 1.98.1,
24 Rayon workers, 100 measured plans per population level. Baseline is the unmodified source at
`91af8afca4eb2e9a493ab3bc7f2025a2b87195d9`; final is that source plus this graded-yard change.
Final test-binary SHA-256:
`a16c164aea5e752dc89be2ccc2a12a127de9c1ee95e3ac1ed041e20a6a1e8127`.
No profiler, Godot process or concurrent build ran during the timed measurement loops.

| Background buildings | Baseline bare compile p50 (ms) | Final bare compile p50 (ms) | Final paved compile p50 (ms) | Paved snapshot, once per edit (ms) |
|---:|---:|---:|---:|---:|
| 0 | 19.489 | 20.094 | 20.582 | 0.0065 |
| 1,000 | 19.257 | 19.481 | 21.000 | 0.0514 |
| 10,000 | 20.163 | 19.463 | 21.093 | 0.3674 |
| 100,000 | 19.758 | 20.083 | 22.493 | 3.4700 |

Only the bare columns are a matched before/after comparison. The new paved workload changes the
four fixed local sites to 20 × 20 m paved lots; it is not an old-build speedup comparison. Both
workloads keep the edited neighborhood fixed while background totals increase to 100,004 parcels,
600,024 agents and 391 roads. Local products match exactly across population levels. Final worker
p50 ranges are 20.40–21.37 ms bare and 21.77–22.75 ms paved; paved readiness p50 is 0.017–0.019 ms.
Repeated local planning shows no city-proportional growth. The existing one-time snapshot cost is
reported separately, not hidden inside or confused with repeated local compilation.

The complete world-height query over 76 accepted Kuopio apron points measures **953.4 ns p50**
(10 batches of 100,000 queries, placement/compilation untimed). An intermediate tile-wide triangle
scan measured 10,713.9 ns; it was replaced with the existing owner-local triangle index before
acceptance. The index adds no point-query allocation or query-time compilation.

The measurements above remain here after those temporary artifacts expire. These are local
correctness/locality and renderer-contract checks, not an uncapped gameplay FPS acceptance
or a claim that every possible lot is buildable.

### 8. Level-Yard Follow-up (2026-09-10)

Visual feedback showed that terrain-conforming paving made a large industrial yard look like
a paved hillside. The current contract therefore includes authored yard interiors in the existing
level support hull. Only the 2 m lot-edge strips remain terrain-owned tie-ins (since `TERRAIN-78`,
2026-11-30, the front strip in front of the pad is its ramp, see section 1); structural support
and entrance landings are preserved. Small-lot inset caps and hull ordering are deterministic.
This adds authored yard vertices to the existing O(V log V) per-site derivation, not a per-frame
solver or a city-wide query. The exact support footprint feeds placement checks, rendering, height
queries, terrain clipping and RoadEditPlan through the existing client. This follow-up introduced
CDT contract revision 7; later buildability and exact pad-boundary updates use revisions 8 and 9.

The regression `frontage_paving_has_a_flat_yard_and_separate_boundary_tie_ins` first failed on the
previous implementation because `(0, -6)` was outside the level pad. It now requires yard interior
coverage while excluding the frontage and side tie-in strips. Existing sloped-road and Kuopio
coverage checks additionally assert eight level interior samples per yard. The new 40 × 40 m
paved-lot regression checks an 11 × 11 level interior grid over both a 3 m hill and a 3 m depression,
on both road sides, plus the existing coverage/picking/frontage checks. The same cases at 14 m
relief must reject placement as `SiteSupportTieInInvalid`: the existing 50% tie-in slope budget
over the fixture's 8 m grading margin is not relaxed to force an impossible lot through.

The saved Kuopio map and portable asset fixture remain unchanged. The exact screenshot save was
not available, so the larger-lot cases are reconstructed geometry regressions, not a replay of that
particular factory. New placements still reject unsupported cut/fill; supporting arbitrary steep
sites or adding retaining structures is not implied by making the usable yard level.

Fresh follow-up checks: `cargo test --release --lib` passes **1,641 tests** (5 measurement tests
ignored). The same production Kuopio road replay, site coverage, material-cache reuse and later
RoadEditPlan adoption checks still pass. The following two release measurements were run
sequentially, with no concurrent assistant build/render test, using 24 Rayon workers:

```bash
RAYON_NUM_THREADS=24 cargo test --release --lib populated_paved_road_plan_scaling -- --ignored --nocapture --test-threads=1
RAYON_NUM_THREADS=24 cargo test --release --lib graded_yard_height_query_benchmark -- --ignored --nocapture --test-threads=1
```

The paved locality baseline was freshly rerun before this footprint change. Workload, host,
Rust 1.98.1 release settings and 100 samples per level match. Its binary is the initial version
recorded above (`a16c164a…`); the follow-up test binary SHA-256 is
`38172ab375c1f7fe7bfa8a43371a5a6ccd8d3e3a278259cb9bfb15500d28db1e`.

| Background buildings | Before compile p50 (ms) | Level-yard compile p50 (ms) | Level-yard worker p50 (ms) | Snapshot, once per edit (ms) |
|---:|---:|---:|---:|---:|
| 0 | 20.164 | 21.342 | 22.258 | 0.0107 |
| 1,000 | 19.611 | 22.137 | 22.782 | 0.0619 |
| 10,000 | 20.014 | 22.535 | 23.020 | 0.3508 |
| 100,000 | 20.124 | 21.478 | 22.163 | 3.5252 |

The observed compile median is 1.2–2.5 ms higher for the changed geometry; this is not a speedup
claim. Local products remain identical across population levels, and repeated planning remains
bounded to the fixed neighborhood rather than growing proportionally with background population.
Snapshot/setup cost remains separate. World-height queries over the same 76 frontage-apron points
measure **676.7 ns p50**, with compilation and placement excluded (10 × 100,000 queries).

`cargo build --release` and `cargo doc --no-deps` also pass without warnings. The release library
was deployed to `godot/bin/libmetrum_rise.so`, SHA-256
`d203e6ef059e905f4fc3e140593862ad1d4862e8e0b6e727388c97a2cedd2936`. Formatting and `git diff
--check` pass. These checks retain the earlier caveat: the factory in the user's exact saved scene
has not been visually replayed.

#### Imported structural bounds verification (2026-09-11)

The small-shop frontage gap came from the former `max(scale * 0.75, 5.25 m)` mesh-support
half-extent, not from a malformed paving polygon. It expanded the level pad to the sidewalk on
a 10×10 m lot, removing the terrain-owned transition strip. Runtime now imports LOD0 bounds
through Godot, including descendant transforms, then applies the authored part transform during
shared site derivation. It preserves required structural support without that arbitrary expansion.
Rust/Godot CDT revision **11** prevents reuse of the older support/terrain products.

`small_commercial_pads_leave_a_watertight_sloping_frontage` covers a 10×10 m commercial lot on
both sides of ±4% roads, using portable model bounds. It checks level support, paved coverage,
height-query/render agreement and frontage heights, including an asset-footprint refresh.
`imported_support_bounds_apply_scale_yaw_and_pivot_without_padding` locks the part-transform
convention. Existing meshless geometry fixtures now state their structural boxes explicitly.

A read-only headless replay of the reported scene keeps the shop's pad at **98.75009 m**, reduces
its support area from **90 to 48 m²**, and reduces the maximum road/yard difference from
**293.8 to 6.5 mm** across 99 frontage probe pairs placed 25 mm either side of the boundary.
All eight requested terrain patches pass and all frontage probes have surface coverage. The
remaining nonzero probe difference measures grade over 50 mm, not coincident-vertex separation.
No user assets, save files or the checked-in terrain reference were modified.

Import is O(imported model data) once per distinct mesh path per catalog refresh; support
derivation remains O(P log P) in local support points, with four points per mesh part. It performs
no file I/O during placement or per-agent queries. A whole-catalog refresh rebuilds potentially
affected sites in parallel and invalidates their terrain; this is not per-cursor/tick work.

Unprofiled release measurements ran sequentially with `RAYON_NUM_THREADS=24`, after compilation.
The existing `graded_yard_height_query_benchmark --ignored --nocapture --test-threads=1` holds the
76 query points and portable geometry fixed, excluding setup/compilation (10×100,000 queries).
Three paired run medians were **576.2/596.6, 594.6/599.0, 569.4/639.4 ns** before/after; this is a
small increase, not a claimed speedup. Pack import alone took **29.45, 28.41, 27.90 ms**, versus a
**0.95 ms** pre-change manifest-only observation; those startup measurements are separate from
query timing. These do not establish populated-city catalog-reload performance.

Deployed release library SHA-256:
`849010f4a5bb4d96c3023a47cc78cd7f473ed49fc47c44259332f231d1cc6574`. Query measurement binary
SHA-256: `fb911df62022790741a122b4c5b48296c52e2bec8aa6fabf7f08884922267577`; baseline is the
preceding corner-noding build described in `terrain.md`. Fresh final verification: `cargo test
--release --lib` passes **1,658 tests** (9 measurements ignored), including the asset-refresh
assertion added after the query measurements. Headless `road_junction_preview_test.gd` and
`network_tool_chunk_renderer_test.gd` both pass; release build, rustdoc, formatting and `git diff
--check` are clean.

### 9. Shared Zoned / Explicit Site Contract (2026-09-10)

The placement-mode refactor removes duplicated service/industry preview and installation bodies,
moves revision/index/site invalidation into the common building installer, and replaces demand's
separate dirty-bounds result with the allocator's existing pending-site outbox. Level changes and
removal record old/new bounds inside their owning mutators. Private construction duration,
zoning occupancy, service eligibility and charging remain independent of support geometry.

Two inconsistencies were removed:

- Explicit roadside placement no longer falls back to source height when its road surface is
  unavailable. Missing frontage surfaces fail without inserting a building or dirtying its site.
- The shared road-frontage projection previously divided accumulated XZ distances by a 3D road
  length, then fed that fraction into 3D sampling. Uphill/downhill roads consequently shifted
  placements along the road. Projection now uses XZ for nearest-point/side selection and 3D arc
  distance for the stored attachment, matching sampling and save/load. This remains O(S) per
  candidate road's S segments with O(1) scratch space and no new allocations or spatial index.

`queued_asymmetric_houses_publish_graded_terrain` exercises six neighboring placements, on both
sides of a 15% road and on each of ±5% cross-slopes. It uses the asymmetric layout of the installed
family house as portable geometry, runs both minute-queued private spawning and explicit service
placement, rebuilds through the renderer's production terrain-input path after each placement,
and acknowledges exact terrain revisions before the next spawn. Both modes must produce identical
support footprints, foundation/material triangles and final terrain buffers. Interior probes also
require terrain to be excluded from the flat pads, rather than merely trusting a height query
that prioritizes the foundation. Existing Kuopio tests use the unchanged saved reference.

`sloped_frontage_projection_round_trips_the_shared_attachment` covers varying grades and bends on
both road sides. `explicit_roadside_site_rejects_missing_surface_without_raw_terrain_fallback`
locks the fail-closed contract. The yard test helper also requires placement itself to publish site
bounds, so a caller cannot mask an absent invalidation by manually marking terrain dirty.

These tests do not establish that the September 10 floating/buried-house screenshots are fully
fixed. The exact scene/save has not been replayed; private construction still intentionally lowers
unfinished models, and building-frame publication is not an atomic terrain/building transaction.
Those distinctions remain part of `EARTH-02` visual hardening, not a claim of completed repair.

Fresh verification for this refactor: `cargo test --release -- --test-threads=12` passes **1,644
tests** (5 measurement tests ignored); release build, rustdoc, formatting and `git diff --check`
pass without compiler warnings. Source identity is the working tree over
`91af8afca4eb2e9a493ab3bc7f2025a2b87195d9` including the preceding yard changes. Final release test
binary SHA-256: `b1d60aaa4ada18fbd28609ab0f473801fb13c88137975fb4a0bbb27ef3ec1e09`.

Fresh unprofiled measurements ran sequentially after compilation, with 24 Rayon workers and no
concurrent assistant build/render test. They use the same existing paved locality fixture and
100 samples per population level; setup and the one-time snapshot remain outside repeated work:

```bash
RAYON_NUM_THREADS=24 $TEST_BINARY populated_paved_road_plan_scaling --ignored --nocapture --test-threads=1
RAYON_NUM_THREADS=24 $TEST_BINARY graded_yard_height_query_benchmark --ignored --nocapture --test-threads=1
```

| Background buildings | Compile p50 (ms) | Worker p50 (ms) | One-time snapshot (ms) |
|---:|---:|---:|---:|
| 0 | 20.129 | 21.287 | 0.0106 |
| 1,000 | 19.817 | 21.324 | 0.0574 |
| 10,000 | 19.851 | 21.347 | 0.3785 |
| 100,000 | 20.080 | 21.466 | 9.0101 |

Local geometry matches exactly across levels (up to 600,024 agents / 100,004 parcels / 391 remote
roads). Height queries measure **675.1 ns p50**, **686.8 ns p90**, over the same 76 Kuopio apron
points and 10 × 100,000 queries. Earlier sections are historical evidence, not a freshly rerun
before/after baseline for this refactor; these numbers establish current locality, not a speedup.
The 9 ms largest snapshot is reported explicitly and is not part of the ~20 ms repeated compile.

The deployed release library SHA-256 is
`2bc8e9a5dc681303995f04f0587d44217a367c51d89035f7fae73c200b1b9449`. This is a fresh headless
contract check, not a graphical replay of the reported houses; prior rendered runs in sections 7–8
are historical.

### 10. Residential Buildability (2026-09-10)

The hillside regression covers five residential lots (6, 7, 8, 9, 16). Deterministic selection
previously chose a small house that failed site support; the
family-house alternative already fit four lots. Parcel 7 additionally needed a different level
pad height: its primary road connection fixed the old plane too low for the rear terrain tie-in.
At one failing rear probe the source rose 8.38 m over 16 m, exceeding the existing 8 m grade budget.

The shared solver now intersects permissible height intervals from road-to-pad runs and existing
perimeter rays, selecting the closest feasible height to the preferred connection. It does not
relax the 50% grade, move roads/neighbors, add a retaining-wall workaround, or make the yard follow
the hill. Ray validation and guide generation both include the exact grading-envelope endpoint.
This changed terrain compiler inputs to CDT contract revision **8**; the subsequent exact
pad-boundary update uses revision **9**.

Demand evaluates support before ranking compatible assets. Zoning preview/commit use the same
solver for the selected lot's level interior and perimeter grading strip, regardless of density
or installed assets. Support failures are red and are not accepted as new zoned lots. Missing
compatible assets permit terrain-valid zoning, with the actual building footprint checked when
content becomes available; see the current contract in `zoning.md`.
Existing blocked lots remain authored intent and are re-evaluated after relevant changes. Positive
and negative results are cached with exact lot-pose keys for zoning and pose/asset keys for buildings,
using local terrain/road/site dependencies. Unchanged or remote-only edits do not repeat local
geometry solves; switching density reuses the same zoning terrain result. Queued placement
revalidates current state before insertion. See [`zoning.md`](zoning.md) and
[`building_allocator.md`](building_allocator.md) for API and complexity contracts.

`benchmarks/fixtures/kuopio-terrain/residential-buildability.json` is a portable hillside fixture:
a local source grid, three road profiles, parcel attachments and two house manifests.
It has no mesh dependency and does not replace the Kuopio SQLite or `building-site.toml` fixture.
Portable tests compare zoning terrain verdicts across all profiles and construct all five existing
empty lots, requiring the family house on parcel 7. That lot's full zoning pad fails where the
smaller actual building footprint fits. Tests compile final terrain patches and check terrain-neutral
feasibility, remote-cache reuse, local terrain/road invalidation, asset-independent terrain checks,
stale queued-action rejection and unzoning.

Fresh unprofiled locality measurements used Rust 1.98.1 release settings, 24 Rayon workers,
the working tree over `91af8afca4eb2e9a493ab3bc7f2025a2b87195d9`, and the existing four-local-site
populated fixture (up to 600,024 agents, 100,004 parcels and 391 remote roads). The following ran
sequentially after compilation, without concurrent assistant builds or render tests:

```bash
# Repository root; build with cargo test --release --lib --no-run from rust/ first.
RAYON_NUM_THREADS=24 $TEST_BINARY populated_zoning_feasibility_scaling --ignored --nocapture --test-threads=1
RAYON_NUM_THREADS=24 $TEST_BINARY populated_paved_road_plan_scaling --ignored --nocapture --test-threads=1
```

| Background buildings | First/revalidate site query (ms) | Warm site p50 / p95 (µs) | Road plan compile p50 (ms) | Road snapshot, once per edit (ms) |
|---:|---:|---:|---:|---:|
| 0 | 0.0583 | 0.752 / 0.799 | 20.203 | 0.0067 |
| 1,000 | 0.0143 | 0.761 / 0.809 | 20.205 | 0.0586 |
| 10,000 | 0.0151 | 0.751 / 0.877 | 20.194 | 0.3757 |
| 100,000 | 0.0177 | 0.750 / 1.065 | 20.587 | 3.5066 |

There are 300 warm feasibility samples and 100 measured plans per population level. Feasibility
performs exactly one local solve over the entire matrix; subsequent remote changes only check local
dependencies. Road/terrain products match exactly across population levels. Fixture insertion and
normal index preparation are outside measured queries; cold solving/revalidation and one-time road
snapshots are reported separately. This establishes current locality, not an old-build speedup or
end-to-end zoning-tool frame latency. Earlier sections' timings are historical, not fresh baselines.
Measured executable SHA-256: `16fa69e5a6e2bfcf04f4fe1513c2119eba8a3a8ee981ea734fc785355e5ca353`;
subsequent test-only cleanup leaves the measured production implementation unchanged.

Final correctness verification: `cargo test --release` passes **1,646 tests**, with six measurements
ignored by the ordinary suite (the two relevant locality measurements are run explicitly above).
Release test executable SHA-256:
`a8dcdd116cbe04cd73fb5abd5f1c5b08b7f7cd4dc02962eb8b2d75ce62941f3c`.
`cargo build --release`, `cargo check --all-targets`, `cargo doc --no-deps`, formatting and diff
whitespace checks pass without Rust warnings. Godot 4.7.2 passes the headless bridge test and the
Xvfb/llvmpipe rendered test below; the latter reports only its unsupported V-Sync warning. The new
bridge assertions verify red rejected lots, their reason strings, terrain-neutral preview/rejection,
per-parcel drag colors, tool mesh/label handling, free-parcel placement and dependency changes.

```bash
# Repository root, against the deployed release library.
godot --headless --path godot --log-file $ARTIFACTS/metrum-buildability-godot-engine.log --script res://tests/road_junction_preview_test.gd
xvfb-run -a godot --display-driver x11 --path godot --rendering-method gl_compatibility --log-file $ARTIFACTS/metrum-buildability-rendered-engine.log --script res://tests/road_junction_preview_test.gd
```

Deployed `godot/bin/libmetrum_rise.so` SHA-256:
`bbcafb1a30b2f4d50066a9d2fbf55e9178ecc35dc01d71e83d70c6bcd9c913f8`.

### 11. Building-Site Spec Audit (2026-09-10)

The full uncommitted source/fixture/documentation audit found and corrected these contract gaps:

- Engineered height/picking accepted finite buffers even when terrain publication rejected omitted
  pathological faces. Both now use the complete shared acceptance checks on current-generation
  patches; queries remain allocation-free and bounded to local windows.
- In-place upgrades/downgrades bypassed support validation. The target asset now passes the same
  connection, footprint, neighbor and terrain checks at the existing fixed height before mutation.
- Replacing an asset retained old zone/density/family memberships. Registration now removes those
  memberships from the affected buckets before indexing the replacement.
- Shared support preparation repeated driveway queries, and paving retained an unused duplicate
  elevation field. Connections are resolved once per attempt; material regions carry no height.
  An obsolete dead-code suppression and unnecessary helper visibility were also removed.
- Allocator documentation still described daily/founding placement and compared secondary
  driveways against the solved pad instead of the primary road connection. It now matches the
  hourly/minute-queued lifecycle and the actual support constraints.

Regressions cover render-rejected ground queries, changed asset classifications, and rejected
level changes after terrain edits with unchanged building identity, height and revision. Existing
paired zoned/service, hillside placement, coverage, cache and RoadEditPlan regressions remain.
The earlier `EARTH-02` transient renderer-publication and exact-scene limitations are not erased
by this audit.

Fresh final verification: `cargo test --release` passes **1,648 tests**, with six measurement tests
ignored in the ordinary suite. `cargo check --all-targets`, `cargo doc --no-deps`, release build,
formatting and both working/index diff-whitespace checks pass without Rust warnings. The headless
and Xvfb rendered `road_junction_preview_test.gd` both pass against the rebuilt/deployed library;
Xvfb reports only the unsupported V-Sync warning.

Matched unprofiled comparisons ran each baseline/final pair sequentially after all builds, using
Rust 1.98.1 release settings and 24 Rayon workers, with no concurrent assistant build or renderer.
Both builds are the working tree over `91af8afca4eb2e9a493ab3bc7f2025a2b87195d9`, before/after the
audit fixes above.

```bash
# Repository root; each measurement is a fresh process, setup excluded from its timed loops.
for audit_measurement in graded_yard_height_query_benchmark populated_zoning_feasibility_scaling populated_paved_road_plan_scaling; do
  RAYON_NUM_THREADS=24 $ARTIFACTS/metrum-site-audit-baseline-tests "$audit_measurement" --ignored --nocapture --test-threads=1
  RAYON_NUM_THREADS=24 $TEST_BINARY "$audit_measurement" --ignored --nocapture --test-threads=1
done
```

| Background buildings | Road compile p50 before / after (ms) | Warm feasibility p50 before / after (µs) | Final snapshot, once per edit (ms) |
|---:|---:|---:|---:|
| 0 | 20.308 / 20.154 | 0.758 / 0.739 | 0.0069 |
| 1,000 | 20.074 / 20.192 | 0.783 / 0.849 | 0.0585 |
| 10,000 | 20.271 / 20.233 | 0.751 / 0.746 | 0.3858 |
| 100,000 | 20.440 / 20.493 | 0.760 / 0.749 | 3.7441 |

The workload retains four local paved sites and grows to 600,024 agents, 100,004 parcels and 391
remote roads. Each level has 100 road plans and 300 warm feasibility samples. Local products match
exactly across levels; feasibility solves once over the matrix. Final first/revalidation queries
take 0.0522/0.0152/0.0149/0.0186 ms, reported separately from warm queries and fixture/index setup.
Final worker medians are 21.54–21.89 ms. No city-proportional repeated planning cost is observed.
These are locality checks, not whole-game frame-latency or arbitrary-lot acceptance claims.

The complete height query over 76 Kuopio apron points (10 × 100,000 queries) changes from
**683.8 ns p50 / 686.2 ns p90** to **766.3 ns p50 / 810.6 ns p90**. The full acceptance guard
therefore costs about 83 ns per median query; this correctness cost is explicit, not a speedup.

The tables retain evidence after these temporary artifacts expire. Deployed
`godot/bin/libmetrum_rise.so` SHA-256:
`d0b260e94c5aef161c438a44cb35bb27b82befa362f4175beba31c3a5e2117e5`.

### 12. Entry/Exit Grounding And Exact Pad Boundaries (2026-09-10)

Off-lane cars sampled source terrain, while walkers selected the maximum of terrain, road and pad
heights. Both now use the shared ownership-ordered world query in either access direction, with
0.02 m clearance; lane-bound heights are unchanged. No vertical profile is cached in agent/access
state. The existing site index is prepared once before snapshot iteration, avoiding per-agent
fallback scans. See [`entrance_and_exit.md`](entrance_and_exit.md#render-height-ownership).

The new Kuopio regression first reproduced a car origin 0.36 m above the required surface plus
clearance. Sampling the pad boundary also exposed an 8 mm mismatch: the old 2 cm inward terrain
cutout allowed grading inside the pad. Exact cutouts now share the foundation/query boundary
(CDT revision 9). The neighbor-height guard includes touching supports, not only positive-area
overlaps. Different-height neighboring pads need grading space; a legacy low-level test that
placed their incompatible boundaries at identical XZ now supplies that space. The rollback test
uses a registered minimal asset and coherent derived transforms, instead of a missing-asset
full-lot fallback against the road seam.

Fresh correctness verification: **1,648 Rust tests pass, 7 ignored**, including 352 car/walker
ingress/egress transform checks against rendered cut/fill yards, aprons, sidewalk and carriageway;
pending-terrain checks also keep agents on fixed pads above or below the visual heightfield.
Exact live/planned site-loop coordinates, neighbor-height rejection, terrain coverage and
RoadEditPlan rollback remain covered. `cargo check --all-targets`, `cargo doc --no-deps`, release
build, formatting and diff checks pass without Rust warnings. The Kuopio SQLite is unchanged.
`road_junction_preview_test.gd` passes both headless and rendered under Xvfb with the deployed
revision-9 library. The rendered run only reports the virtual driver's unsupported VSync mode.

Matched, unprofiled release measurements ran sequentially after all builds, with Rust 1.98.1 and
`RAYON_NUM_THREADS=24`, over working-tree base `91af8afca4eb2e9a493ab3bc7f2025a2b87195d9`. Final
test executable `$TEST_BINARY`, SHA-256
`4c01acddd54e3ec9f80af733ada0b98788a6c4f4426e55eec94cda64f3e7ab7c`.

```bash
for measurement in graded_yard_access_snapshot_benchmark populated_paved_road_plan_scaling populated_zoning_feasibility_scaling graded_yard_height_query_benchmark; do
  RAYON_NUM_THREADS=24 $ARTIFACTS/metrum-access-baseline-tests "$measurement" --ignored --nocapture --test-threads=1
  RAYON_NUM_THREADS=24 $TEST_BINARY "$measurement" --ignored --nocapture --test-threads=1
done
```

Snapshot workload: 76 fixed Kuopio frontage/pad-boundary positions, equal cars/walkers and
ingress/egress, 10 warmups and 100 recycled snapshots per count. Placement, compilation, agent
creation and buffer warmup are outside timing; no Godot or build runs concurrently.

| Simultaneously visible access agents | Snapshot p50 before → after (ms) | p90 before → after (ms) |
| --- | --- | --- |
| 100 | 0.2027 → 0.2325 | 0.2203 → 0.2388 |
| 1,000 | 0.5852 → 0.9364 | 0.6085 → 0.9470 |
| 10,000 | 4.4585 → 7.9714 | 4.4977 → 8.0166 |

Correctly grounding cars adds about 0.35 ms per 1,000 access agents in this mixed workload.
That bounded, allocation-free query cost is retained explicitly; it is not a speedup or a
whole-game frame-rate guarantee. Network-bound and camera-culled agents do not pay it.

| Remote buildings | Road compile p50 before → after (ms) | Warm feasibility p50 before → after (µs) | Final one-time edit snapshot (ms) |
| --- | --- | --- | --- |
| 0 | 20.358 → 19.957 | 0.766 → 0.758 | 0.0103 |
| 1,000 | 20.145 → 20.092 | 0.757 → 0.773 | 0.0572 |
| 10,000 | 20.268 → 19.855 | 0.777 → 0.802 | 0.3550 |
| 100,000 | 20.321 → 20.176 | 0.792 → 0.822 | 3.2621 |

Each level measures 100 local road plans and 300 warm feasibility queries, increasing background
state to 600,024 agents / 100,004 parcels / 391 roads. Final local products are identical across
population levels; the feasibility matrix still performs one local solve. Final first/revalidation
queries take 0.0559/0.0145/0.0151/0.0174 ms, separately from warm measurements. Worker p50 stays
21.31–21.40 ms; repeated planning remains local, with one-time snapshot cost reported separately.
The existing 76-point height-query benchmark (10 × 100,000 samples) remains stable:
756.7 → 751.2 ns p50 and 760.3 → 751.7 ns p90. Its pair ran after the Godot checks had exited.

The deployed library SHA-256 is
`7230d78be163ab17e94909acc02e672f9ef47e00c00de98ece5d60d3d528debe`.

### Changeset audit (2026-09-11)

The audit of the pending site/terrain/access changes corrected runtime mesh-part yaw: the editor
uses positive-Y rotation (+X toward -Z), while rendering and support derivation had independently
implemented its opposite. `MeshPart::local_transform` now owns yaw, scale and pivot for both;
rendering reuses the allocator's frontage basis too. The regression
`building_part_pose_matches_editor_yaw_scale_and_pivot` compares packed render transforms against
Godot's independent Basis math for 20 signed-yaw/building-heading combinations. The imported-bounds
regression verifies the corresponding structural footprint. CDT revision 13 prevents stale reuse.

Removed duplicate fresh-asset ranking loops, upgrade/downgrade application loops and live/snapshot
site-bounds calculations. Commercial output priorities, deterministic ranking and downgrade-before-
upgrade ordering are unchanged. Removed the superseded optional-normal surface-query pipeline and
the unused standard-building-scale helper/test, uncalled capacity/world-size wrappers, and direct
car/pedestrian exporters that still sampled raw terrain. Coherent snapshots are the only instance
export path; path debug overlays share the snapshot's access-destination resolver. Vehicle pitch/roll
still uses the active footprint solver; authored mesh scale and the missing-asset error mesh remain
supported. These changes add no spatial index, per-agent allocation or city-wide query: part
transforms remain O(1), site bounds
remain O(local vertices), and selection/terrain query complexity is unchanged.

The changed-line Clippy audit has no unused-variable/dead-code diagnostics; its only retained
changed-line suggestion concerns the intentional release-only benchmark assertion. Default Clippy
still fails at the unchanged `economy/agents/tick/slices.rs` unsafe `RawSlice::get_mut(&self)` API
(`clippy::mut_from_ref`). Diagnostic continuation used a command-line lint override, not a source
suppression or a change to the agent aliasing contract. Other pre-existing repository lints are
outside this changeset cleanup. Historical verification sections above describe their original
builds, not this audit's final executable. Broader `EARTH-02` frame-publication limitations remain.
Removing the direct exporters also exposed a missed migration: only the obsolete exporter used
lane-change S-curves. The active snapshot now consumes the existing sampler with matching-owner
checks, as required by [`traffic.md`](traffic.md#render-movement).

Matched measurements caught a cleanup regression before acceptance: copying an indexed triangle
through the height-query helper introduced 72-byte stack copies per candidate. Generated-code
inspection identified the call boundary; both the index loop and helper now borrow the triangle.
The intermediate 736–744 ns/query results are not the final implementation's acceptance timings.

Fresh final verification (not the historical results above):

- `RAYON_NUM_THREADS=24 cargo test --release --lib`: **1,660 passed**, 10 ignored measurement cases.
- `cargo build --release`, `cargo doc --no-deps`, `cargo fmt --all --check`, `bash -n run.sh`,
  staged/unstaged `git diff --check`, changed-source licensing/module headers and documentation
  file links: pass. Release build and rustdoc emit no warnings.
- `cargo clippy --all-targets --message-format=json -- -A clippy::mut_from_ref`: diagnostic
  continuation completes, with the pre-existing repository warnings described above. The override
  does not constitute default-Clippy acceptance.
- Godot `vehicle_ground_support`, `network_tool_chunk_renderer`, `road_benchmark_metrics`,
  `road_junction_preview`, `road_preview_stream` and `camera_save_load` headless test scripts: pass.
  Vehicle support checks 4,840 poses (2,480 tilted), with minimum contact clearance **0.020000 m**.
  `road_junction_preview_test.gd` also passes under Xvfb/OpenGL Compatibility (Mesa llvmpipe).

Commands run from `rust/` for Cargo and the repository root for Godot:
`RAYON_NUM_THREADS=24 godot --headless --path godot --script res://tests/<name>_test.gd`;
rendered check uses `xvfb-run -a godot --display-driver x11 --path godot
--rendering-method gl_compatibility --script res://tests/road_junction_preview_test.gd`.
Toolchain: Rust 1.98.1; Godot 4.7.2, gdext API 4.5. The checked-in Kuopio SQLite and user
assets remain unchanged.

Final unprofiled measurements use independent release processes on an i9-12900K, with
`RAYON_NUM_THREADS=24`, no concurrent builds/render tests and no profiler. The height-query
microbenchmark alone uses `taskset -c 0` for matched core affinity: three before/after process
pairs, each sampling 76 points in ten 100,000-query batches. Its median process p50 is
**584.1 → 560.4 ns/query**; final process medians span 557.4–561.4 ns. The generated code also
confirms the eliminated copies; no application-wide speedup is inferred.

Access snapshots and vehicle-support batches use three matched process pairs, each with ten
warmups and 100 measurements at 100/1,000/10,000 entities. Fixture setup is excluded and snapshot
buffers are reused. Median process p50 values (ms):

| Workload | Entities | Before | Final |
| --- | ---: | ---: | ---: |
| Access snapshot | 100 | 0.4160 | 0.5037 |
| Access snapshot | 1,000 | 1.0985 | 1.1637 |
| Access snapshot | 10,000 | 8.6098 | 7.5713 |
| Vehicle-support batch | 100 | 0.4415 | 0.3632 |
| Vehicle-support batch | 1,000 | 1.0333 | 1.3082 |
| Vehicle-support batch | 10,000 | 5.1362 | 4.6879 |

Small parallel batches remain process-sensitive; the largest median increase here is 0.275 ms
at 1,000 support queries, while both 10,000-entity workloads improve. The audit accepts these
bounded costs with unchanged query complexity, not a claim that every workload became faster.
All process results, including slower samples, remain in the logs.

The populated paved-site check uses four unchanged local sites and 0/1,000/10,000/100,000 remote
buildings, up to 100,004 parcels, 600,024 agents and 391 background roads. In the final paired
run, worker p50 spans **22.19–23.86 → 22.01–22.79 ms** across population levels, with identical
local products in every compile/worker assertion. Each level has three warmups and 100 measured
samples. Final readiness p50 stays below 0.020 ms. The one-time 100,000-background snapshot costs
**3.330 → 3.413 ms**, separately from repeated planning. Cached zoning checks retain one local
solve across all four levels; final warm p50 is 0.694–0.718 µs (300 queries/level). The local CDT
fixture has unchanged 763 vertices / 1,369 accepted faces and no missing/invalid constraints;
20 batches of 50 compiles after four warmup batches measure **0.4577 → 0.4444 ms/compile**.
These are locality/cost checks, not a guarantee of city-wide frame time.

Reproduction: `RAYON_NUM_THREADS=24 <binary> <measurement> --ignored --nocapture --test-threads=1`.
Use `taskset -c 0 <binary>` for `graded_yard_height_query_benchmark` only. Other exact workload
names are `graded_yard_access_snapshot_benchmark`, `graded_yard_vehicle_support_batch_benchmark`,
`populated_zoning_feasibility_scaling`, `populated_paved_road_plan_scaling` and
`benchmark_road_site_cdt_noding`.

Build identities (working changes on `91af8afca4eb2e9a493ab3bc7f2025a2b87195d9`, SHA-256):

- Final executable `$TEST_BINARY`:
  `a0346d598d43f8386d373bb0958ab83da9863368f082f68386c2576b01b32cc0`.
- Final deployed library `godot/bin/libmetrum_rise.so`:
  `890c719920b8a947e8067040f069515bb7e36b9d3801e2f296f1464a04f8f62e`.

### 13. Lawn Setbacks (`BUILD-05`)

A setback version of a design (the user, 2026-12-01, after the setback probe) is a separate asset
whose lot is one zoning cell deeper: its building, paving and yard stand back behind an unpaved
lawn strip, so its pad may stand about as far from the road's height as the pad stands from the
road. Round L1 built the engine; round L2 authored the Kuopio pack's first versions and made the
3 m minimum an error (both landed); round L3 (landed 2026-12-01) the food processing
factory's version, its car places behind the hall.

**The mark.** A `[[site_surfaces]]` entry with `setback = true` is a drive or walk across the lawn
setback ([asset editor](asset_editor.md)). It must reach the lot's front line (within 0.25 m, the
paving run-on rule). It is paving on graded ground, not pad: it stays out of the level support hull
(`required_flat_support_footprint_local`), so the pad ends where the drive starts. No shipped asset
carries the mark; their sites, verdicts and products are bitwise unchanged.

**The ramp.** Each setback surface gets one ramp of its own (`site/ramp.rs`, `resolve_ramps`, after
the front and side strips'): rulings along the lot's facing direction from the pad's front edge to
the road's outer edge, across the paving's extent and 0.75 m shoulders each side (within the pad's
extent), a ruling at each side of the paving. The ground under the paving is that ramp, so no 1:2
cone kinks it; the lawn beside grades away from the shoulders. Along each ruling the profile is
eased: level at the pad and at the road, the grade rising and falling linearly over
`e = min(2 m, L / 4)` at each end, constant between, for a ruling of any length `L` (the drive's
length is the geometry's, from the pad's front edge to the road's outer edge; nothing assumes
10 m) ([`terrain.md`](terrain.md#sites-pads-and-paving)). Half of every ruling holds the steepest
grade, and the grade changes by at most `0.5 g / e` over 0.5 m: two thirds of it on a 3 m drive.
Where the pad reaches the front strip in front of the paving (a setback of 2 m or less), the
strip's straight `TERRAIN-78` ramp lays the paving like any other in front of a pad: no eased
ramp and no cap.
At the road edge it follows the street's fall across its width; at the pad it is level. The 1:2
rule of `TERRAIN-82` still ends a ruling that falls steeper end to end (a later road edit), as
for every ramp. The ramps are derived like the front strip's: resolved at publication and at
load, never saved, kept between a mutator and its publication only while the setback surfaces
are bitwise unchanged too (`carry_ramps`).

**The cap.** Placement holds the eased profile's steepest grade, `|H - h| / (L - e)` for a ruling
of road edge height `h`, length `L` and ease `e = min(2 m, L / 4)`, within the setback cap
(`SETBACK_RAMP_CAP`, 12 %, the user's choice 2026-12-01), on every ruling across the
paving (`setback_support_band`, the rulings `resolve_ramps` would lay, unthinned; fall and length are
linear between them, so the steepest lies on one; the shoulders are lawn). That is one more
interval on the pad's height, `[h - c (L - e), h + c (L - e)]` per ruling, intersected with the
rays' result before the neighbours' band, so the pad shifts within what its street and the drive
allow; refused with `SetbackRampTooSteep` only when the driveways, roads and rays leave heights but
none within the cap. The easing costs nothing on its own: only the end-to-end height refuses. The
walk takes the same cap: it cost the rowhouses no street on the fixture or the hill (the pad
shifts). `placement_setback_band` returns at once, unbounded, for an asset without a setback
surface; otherwise `O(setback surfaces x resolve)` at placement, which the site feasibility cache
keeps (the road pieces it reads lie within the lot's dependency bounds).

**Authoring.** The drive or walk runs from the lot's front line to the pad's front edge. A marked
surface reaching less than 3 m behind the lot's front line is a manifest validation error (round
L2; the editor's Validate & export and pack loading refuse it, `SETBACK_MIN_RUN_M`): "a setback
drive or walk needs at least 3 m, leave a shorter one unmarked". Keep it at least 0.75 m inside the pad's sides, or the
shoulder there is lost and the lattice cell over that edge blends the paving with the lawn (round
L1's factory versions: their drive on the yard's edge shows a 5 cm edge step; the rowhouse walks
none). A building whose people walk to the street needs a marked walk from its door to the front
line too: the walker's leg from the door to the kerb is straight (`MODE_WALK`, `door_pos` to
`curb_pos`), and it crosses the lawn where no walk lies under it.

**Two marked surfaces hold one pad.** Every ruling of every marked surface keeps the one level pad
within `c (L - e)` of the road's height at its end, so two of them `d` metres apart along the
frontage allow a street falling along it by at most `(band_a + band_b) / d`: about 1.92 m over
35.4 m, 5.4 %, for a 10 m drive and walk at the 12 % cap (round L2's factory door walk, measured
5 %). The asset command-line tool reports this figure for each pair (`metrum-asset check`). A
walk far from the drive therefore needs the drive's street to be nearly level along the lot. The
user's decision (2026-12-01): `machinery_factory_1_setback` ships with its drive as its only
marked paving and keeps its 15 % streets; its walkers cross the lawn in a straight line until
walkers follow yard paving from the kerb up the drive to the door, a separate engine item to be
designed later.

**Who uses it.** Cars and trucks: the lot proof (the asset editor's check and the placed game's)
reads every site surface as paving, the marked drive included, so a way in from a Driveway on the
front line crosses the lawn on it (`the_dock_route_crosses_the_setback_drive`: a truck's straight
way to a dock is accepted with the drive and refused, "leaves the paved yard", without it).
Vehicles and walkers stand on the graded surface, which inside the ramp is the eased profile
itself; a car's rigid pose there rests on its wheels ([`terrain.md`](terrain.md#sites-pads-and-paving)).
Walkers: the leg from the door to the kerb runs along a marked walk that lies under the door's
line to the street (the rowhouse versions' walks, centred on the main entrance); on a curved street
the kerb point is the door's projection on the road, which leaves that line by about
`a d / (R + d)` for a door `a` metres off the lot's centre line, `d` from the road and a curve of
radius `R` (0.6 m for the rowhouse door, 2.9 m off centre, 15 m from a 60 m curve: within the 1.5 m
walk, at its edge).

#### Round L1 record (2026-12-01, branch `build-05`, for review)

Fresh unless said. Fixture: `hillside-setback-kinds.json`, test-only 10 m versions of
`rowhouse_1`, `rowhouse_2` (4 x 3) and `machinery_factory_1` (5 x 4, its yard as the probe left
it, without the bays' aisle), and 3 m and 5 m versions of `rowhouse_1` and the factory (on the
same deeper lots), each drive or walk marked, in the `TERRAIN-82` hillside fixture
(`setback_ramps.rs`): streets climbing 0 to 26 % in 1 % steps, level and 10 % across, both
sides. The drawn
surface is sampled every 0.5 m along the paving's centreline and both edges (5 cm inside) from
0.5 m out on the sidewalk to 2.5 m into the yard.

Steepest street each version builds on (every lower grade built, both sides, level and 10 %
across; `setback_cap_matrix`), and the hill dump's lots (each base lot with its version on a deeper
virtual lot sharing its front line; shipped designs 1 of 6 factory lots, 4 of 9 rowhouse lots):

| Version | Cap 12 % | Cap 15 % | No cap | Hill dump (12 % / 15 % / none) |
|---|---|---|---|---|
| `machinery_factory_1` 10 m | 15 % | 15 % | 22 % | 2 of 6 / 2 / 2 |
| `rowhouse_1` 10 m | 24 % | 24 % | 24 % | 9 of 9 / 9 / 9 |
| `rowhouse_2` 10 m | 26 % (every street measured) | 26 % | 26 % | 9 of 9 / 9 / 9 |
| `machinery_factory_1` 5 m | 7 % | 8 % | 13 % | not measured |
| `machinery_factory_1` 3 m | 4 % | 4 % | 7 % | not measured |
| `rowhouse_1` 5 m | 13 % | 13 % | 13 % | not measured |
| `rowhouse_1` 3 m | 8 % | 8 % | 8 % | not measured |

What each cap costs: the factory loses 16 to 22 % streets at either cap (refused
`SetbackRampTooSteep`; past 22 % the road rule refuses); its drive needs 14.9 % at 16 %, 20 % at
17 %, 51 % at 22 % (no cap). 12 % and 15 % build the same streets everywhere measured: the
factory's drive sits at the gate's road height (0 m fall at the centre) up to 15 %, and at 16 %
the road rule moves the pad 0.72 m off it. The rowhouses' walks cost nothing at either cap:
`rowhouse_2`'s pad shifts on 19 % and steeper to keep its walk at 11.9 % (12 % cap) or 14.9 % (15
%), where without a cap it would take 16.4 % at 25 %.

The drive or walk on the drawn surface (worst of both sides, level across; 10 % across reads the
same):

| Version, street | Fall / run | Steepest 0.5 m step | Largest grade change (road end / yard end) | Cross-fall at road edge | Edge step | Own walls |
|---|---|---|---|---|---|---|
| factory, 8 % | 0.00 m / 10.0 m | 3.0 % | 0.7 pt (0.7 / 0.4) | 8 % | 0.051 m | 0 |
| factory, 12 % | 0.00 m / 10.0 m | 4.4 % | 1.1 pt (1.1 / 0.6) | 12 % | 0.053 m | 0 |
| factory, 16 % | refused at 12 and 15 %; no cap 0.72 m, 14.9 % | | 3.7 pt | 16 % | 0.057 m | 0 |
| `rowhouse_1`, 8 / 12 / 16 % | 0.23 / 0.35 / 0.47 m | 3.6 / 5.4 / 7.3 % | 0.9 / 1.4 / 1.8 pt | street's | 0.012 to 0.024 m | 0 |
| `rowhouse_2`, 8 / 12 / 16 % | 0.36 / 0.55 / 0.73 m | 5.3 / 7.9 / 10.5 % | 1.3 / 2.0 / 2.6 pt | street's | 0.012 to 0.024 m | 0 |
| `rowhouse_2`, 25 % (12 % cap) | 0.77 m | 11.8 % | 3.0 pt | 25 % | 0.037 m | 0 |
| factory 5 m, 4 % | 0.00 m / 5.0 m | 3.1 % | 1.3 pt | 4 % | 0.027 m | 0 |
| factory 5 m, 8 % (15 % cap; refused at 12 %) | 0.26 m | 13.3 % | 5.3 pt | 8 % | 0.052 m | 0 |
| factory 3 m, 4 % | 0.00 m / 3.0 m | 5.2 % | 3.1 pt | 4 % | 0.026 m | 0 |
| `rowhouse_1` 5 m, 4 / 8 / 12 % | 0.12 / 0.23 / 0.35 m | 3.9 / 7.7 / 11.6 % | 1.5 / 3.1 / 4.6 pt | street's | 0.006 to 0.018 m | 0 |
| `rowhouse_1` 3 m, 4 / 8 % (12 % cap) | 0.12 / 0.21 m | 6.5 / 11.8 % | 3.8 / 6.9 pt | street's | 0.006 / 0.011 m | 0 |

The grade changes by at most 4.1 pt between neighbouring 0.5 m steps on the 10 m versions and
6.9 pt on the 3 m ones at the 12 % cap (7.5 pt at 15 %; the aim was 8, and on a 3 m drive at the
cap it is `2 c / L`, 8 pt),
the steepest step never exceeds the cap, the cross-fall runs from the street's grade at the road
edge to level at the pad, and no site raised a wall face over 1 cm. The edge step is the height
between the paving's edge and the ground 15 cm outside it: on the shoulders for the rowhouses,
at the yard's side for the factory's drive (no shoulder fits there, see Authoring).

Access (the hillside test, every built version): the factory versions keep their loading dock
(their six car bays were already lost in the probe: no aisle behind them once set back, round L2's
yard), and a synthetic lot shows the editor's dock check accepts a truck's straight way in along
a marked drive and refuses it, "leaves the paved yard", without it. The editor refuses the factory
versions' dock as it refuses the shipped factory's (its straight-strip check ends 1.4 m behind the
yard and the backing-in sweep 1.25 m past its side; the placed game takes the authored way):
not the setback's doing, an existing editor gap for the shipped asset. The rowhouses' walker leg
from the door to the kerb stays on the walk (0.00 m off it) on every street. The factory's door
is 32 m across the lot from its drive, so its walkers cross the lawn: round L2 adds a marked walk
from its door to the front line. On the drawn surface: inside the ramp it is the eased profile
(0.0000 m apart at every step); a car's rigid pose on the factory drive keeps 2 to 7 cm above the
point under its centre (its wheels on a curved profile) and changes by at most 1.4 cm between
0.5 m steps. No car is shown on a 16 % drive: the factory version is refused there at either cap,
and the debug fill finds no free bay on it (no aisle).

Shortest setback (round L1's recommendation): a drive or walk of 2 m or less is meaningless as a
setback, since the pad's front then lies in the 2 m front tie-in strip, and the engine lays the
paving on the strip's straight ramp (above). Between 2 and 3 m the eased ramp works, but at the
cap its grade changes by `2 c / L` over 0.5 m, more than the 8 points aimed for. Recommended: an
asset-validation error (the editor and pack loading) for a marked surface reaching less than 3 m
behind the lot line, "a setback drive or walk needs at least 3 m: leave a shorter one unmarked".
Built in round L2 (Authoring, above).

Shipped designs, dev `5b8fd77e2` against the branch (fresh, test-profile executables of each,
an uncommitted probe): bitwise equal on the hill dump (copies of the dump and the packs: the 8
saved sites' support heights, footprints and ramps, the 72 town tiles' `GL0` payloads, and every
candidate's verdict and support height on the 206 lot and design pairs with every lot free) and on
the `TERRAIN-82` hillside fixture (240 placements: verdict, support height, ramps and the 16 tiles'
payloads after each), the new ramp field's `false` aside. The flat 10k and 30k envelope cities'
day fingerprints (`sim02_gate.py envelope determinism`, release library test executables) equal
dev's on all 56 days, determinism unchanged. Gate: `./run.sh --test` passed (Rust, both Godot
chains); a run on the round's first commit lost `terrain_brush_tool_test` once to a preview the busy
core skipped, which passed three times alone. Clippy: no new warning.

Timing, level R (`./run.sh --timing --level R`, release library test executables of dev
`5b8fd77e2` and the branch, the change's own benchmark `hillside_lot_scan_timing` three rounds
each, then 30k 32x C B B C; artifacts `$ARTIFACTS/timing-R2`; a first session's benchmark rows
ran nothing for a short test name and are void, its 30k rows were level too): the lot scan
uncached 387.8 against 377.3 us (0.973), cached 16.8 against 16.7 us, the solve 16.2 against
15.7 us; 30k 32x mean 3.902 against 3.877 ms (level), p99 6.679 against 6.710 (level), p99.9
8.092 against 7.376 (better; one control row's p99.9 8.76 ms failed `PERF-07` acceptance, the
branch's rows pass). An asset without a setback surface pays one scan of its manifest's surface
list per solve; the setback path is placement-only and cached with the site's verdict.

#### Round L2 record (2026-12-01, branch `build-05b`, for review)

**The assets** (the Kuopio pack, each a new folder made from the shipped one with the asset
command-line tool, `copy-asset` then one `batch`; the shipped models and textures copied, as the
level-2 houses' are, since a manifest cannot name another folder's files; `pack.toml` and
`checksums.sha256` need no entry):
- `building.residential.rowhouse_1_setback` and `rowhouse_2_setback` ("Rowhouse 1 Setback",
  "Rowhouse 2 Setback"): lot 4 x 3, the whole site 10 m behind the front line, a 1.5 m marked walk
  centred on the main entrance from the pad's front edge (z 5) to the front line (z 15).
- `building.industrial.machinery_factory_1_setback` ("Machinery Factory 1 Setback"): lot 5 x 4,
  the site 10 m back, its yard redesigned. The gate moves 1 m west (x 19) so its 6 m marked drive
  (x 16-22) keeps 1 m inside the pad's east side for its shoulder. The dock stays at the loading
  door, its way in rebuilt down the gate line and round a 6 m quarter turn onto the dock's line
  (`route clear`, `route add`, `route arc`). The east yard is paved to the pad's back inset (z -18)
  and the six car bays stand in one row nose to its back (entries at z -13, x 8-23), south of the
  dock and clear of the truck's turn, the yard in front of them their aisle: bays 2 to 6 take the
  automatic straight way from the gate; bay 1, against the building's east wall, has its own way
  in (`PARK-26`; bends of 28 and 21 degrees, no turn square). No marked door walk (the user's
  decision, above): its walkers cross the lawn as round L1's version's did.

Fresh unless said. Release library and test-profile executables of dev `890e5f21c` (the control)
and the branch, the round's measurements as uncommitted probes (round L1's, the version ids
renamed). Hillside fixture `hillside-setback-kinds.json`: the three 10 m entries now mirror the
pack's assets (their part bounds read from the models by the tool); round L1's 3 m and 5 m test
versions are kept and give round L1's figures again.

Steepest street built (every lower grade built, both sides, level and 10 % across;
`setback_cap_matrix`) and the hill dump's lots (each base lot with its version on a deeper
virtual lot sharing its front line; shipped designs 1 of 6 factory lots, 4 of 9 rowhouse lots):

| Version | Cap 12 % | Cap 15 % | No cap | Hill dump (every cap) |
|---|---|---|---|---|
| `machinery_factory_1_setback` | 15 % | 16 % | 22 % | 2 of 6 |
| `rowhouse_1_setback` | 24 % | 24 % | 24 % | 9 of 9 |
| `rowhouse_2_setback` | 26 % (every street measured) | 26 % | 26 % | 9 of 9 |
| factory with the brief's door walk (variant, not shipped) | 5 % | 6 % | 22 % | not measured |

The drive or walk on the drawn surface at the 12 % cap (level across, worst of both sides; 10 %
across reads the same):

| Version, street | Fall / run | Steepest 0.5 m step | Largest grade change (road / yard end) | Edge step |
|---|---|---|---|---|
| factory, 8 / 12 / 15 % | 0.00 / 0.00 / 0.20 m over 10 m | 3.0 / 4.4 / 8.0 % | 0.7 / 1.1 / 2.0 pt (yard 0.4 / 0.6 / 1.0) | 0.012 / 0.018 / 0.022 m |
| `rowhouse_1`, 8 / 12 / 16 / 24 % | 0.23 / 0.35 / 0.47 / 0.70 m | 3.6 / 5.4 / 7.3 / 10.9 % | 0.9 / 1.4 / 1.8 / 2.7 pt | 0.012 to 0.036 m |
| `rowhouse_2`, 8 / 12 / 16 / 25 % | 0.36 / 0.55 / 0.73 / 0.77 m | 5.3 / 7.9 / 10.5 / 11.8 % | 1.3 / 2.0 / 2.6 / 3.0 pt | 0.012 to 0.037 m |

Every built version's drawn ramp is its eased profile (within 1 micrometre), no step exceeds the
cap, the grade changes by at most 3.0 points between neighbouring steps, and no site raised a wall
face. The factory's drive now keeps its shoulders: its edge step is 1.2 to 2.2 cm, where round L1's
version, its drive on the yard's edge, showed 5 cm. On every built factory version the lot proof
keeps its six car bays and its dock (`setback_versions_build_on_the_hillside` asserts both); a
car's pose on its drive moves by at most 0.9 cm between 0.5 m steps. The rowhouses' walkers keep
to their walks (0.00 m off).

Shipped designs (the control against the branch, copies of the dump, the hill's packs without the
new folders and the analysis's bounds): bitwise equal on the hill dump (the 8 saved sites, the 72
town tiles' `GL0` payloads, the 206 lot and design verdicts) and on the `TERRAIN-82` hillside
fixture (240 placements and the tiles after each); the hillside rows also equal round L1's.
The flat 10k and 30k envelope cities' day fingerprints (`sim02_gate.py envelope determinism`,
release library test executables) equal dev's on all 56 days (and round L1's), determinism
passed on both.

Editor (Godot headless, an isolated profile, a copy of the packs with the three folders, the
branch's release library): Validate & export lists no issue on the three (the factory: the
`TOOLS-50` side-edge warning, its gate's kerb cut 3.0 m from the lot's side), its export of each is
byte identical to the tool's file, and the factory's dock is accepted (`PARK-39` does not fire).
A copy with a 2.5 m marked walk is dropped at pack load. Gate: `./run.sh --test` passed (Rust
3581, both Godot chains); debug `cargo test --lib` 3577 passed. Clippy: no warning in changed
files.

Stills (gamescope headless, an isolated profile, the pack copies; `$ARTIFACTS/stills` with an
index): on 8, 15 and 16 % streets each version beside its shipped design (every shipped one
refused; the factory version built on 8 and 15 %, its six bays filled by the debug parking fill,
refused on 16 %), from the street, obliquely, and close views of each drive and walk.

Timing, level F (`./run.sh --timing --level F`, release library test executables of dev
`890e5f21c` and the branch, artifacts `$ARTIFACTS/timing-F`; the change touches no simulation
path, only manifest validation, a test fixture and the tool): 30k 32x C B B C mean 3.848 against
3.870 ms (level), p99 6.636 against 6.592 (level), p99.9 7.225 against 7.240 (level); 30k 1x day
mean 1.451 against 1.473 ms (level), p99 2.994 against 3.046 (level), p99.9 3.386 against 4.464
(better, one row each); every row passes `PERF-07` acceptance. Validation adds one fold over a
setback surface's vertices at manifest load, `O(vertices)`.

#### Round L3 record (2026-12-01, branch `build-05c`, for review)

**The asset** (the Kuopio pack, made from the shipped folder's working-tree design with the asset
command-line tool, `copy-asset` then one `batch`; models and textures copied):
`building.industrial.food_processing_factory_1_setback` ("Food Processing Factory 1 Setback"),
lot 6 x 4, the whole site 10 m behind the front line.
- **The drive.** The truck gate moves 2.4 m east (x -24) so its 6 m marked drive (x -27 to -21)
  keeps 1 m inside the pad's west side (x -28, the 2 m inset) for its shoulder; at the shipped
  x -26.4 the drive would pass beside the pad. The dock stays at the loading door, backed into; its
  way in runs down the gate line and round a 5 m quarter turn onto the dock's line (`route
  clear`, `add`, `arc`; 5.6 m would end on the stop).
- **Parking behind the building** (the user's request). The eight car places leave the street
  front for one row behind the hall, nose to the back of the lot (entries at z -14.4, x -14 to 6);
  their aisle runs along the hall's back wall (z -8.3 to -14.4), reached down the gate line through
  the truck yard, each by the automatic row route (`PARK-24`), every turn square 0.15 m clear of
  the wall. The model is one mesh part whose bounding box (the hall, its back wing and front wing)
  covers that lawn, and the lot check and the placed game read a part's box as wall: a passage
  (`back_lawn`, 26.4 x 10.1 m, 7 m clear, from the part's back face to 0.6 m short of the hall's
  eaves, west of the back wing) opens it, as the shipped design's `forecourt` passage opens the
  lawn in front. No engine change.
- **Compact.** The paving is the truck yard west of the hall (to z -15 for the cars' turn onto the
  aisle) and the car park; the front of the lot is lawn (the shipped forecourt paving is gone). No
  marked door walk: its walkers cross the lawn until walkers follow paving (`PARK-40`).

Fresh unless said. The cap matrix (`setback_cap_matrix`, every 1 % to 26 %, both sides, level and
10 % across) and round L1's uncommitted probes, on the branch's test-profile executable; the
shipped designs against a dev test-profile executable of `bb971c6dd` with the same probes.

| Version | Cap 12 % | Cap 15 % | No cap | Hill dump (every cap) |
|---|---|---|---|---|
| `food_processing_factory_1_setback` | 11 % | 11 % | 17 % | 1 of 1 |
| `food_processing_factory_1` (shipped, hillside fixture) | flat only | | | 1 of 1 |

The steepest street is the 60 m lot's: its drive lies 6 m from the lot's west end, and the one
level pad must stay within `c (L - e)` (0.96 m at 12 %) of the road at the drive and within the
road rule's 1:2 of the road 54 m away at the east end; from 12 % the two leave no height in common
(refused `SetbackRampTooSteep`; the uncapped drive would need 15.1 % at 12 % and 37 % at 15 %,
past 17 % the road rule refuses). Every other version's figures equal round L2's.

The drive on the drawn surface (worst of both sides, level across; 10 % across reads the same):

| Street | Fall / run | Steepest 0.5 m step | Largest grade change (road / yard end) | Edge step |
|---|---|---|---|---|
| 4 % | 0.00 m / 10 m | 1.5 % | 0.4 / 0.2 pt | 0.006 m |
| 8 % | 0.00 m / 10 m | 3.0 % | 0.7 / 0.4 pt | 0.012 m |
| 11 % | 0.30 m / 10 m | 7.8 % | 2.0 / 1.0 pt | 0.016 m |

The drawn ramp is the eased profile on every built street (0.0000 m apart), the cross-fall runs
from the street's grade at the road edge to level at the pad, and no site raised a wall face. On
every built version, under every cap, the lot proof keeps all eight car places and the dock
(`setback_versions_build_on_the_hillside` asserts both, and the 11 % boundary on both sides); a
car's pose on the drive moves by at most 1.1 cm between 0.5 m steps.

Shipped designs (the control against the branch, copies of the dump and the packs): bitwise equal
on the hill dump (the saved sites, the town tiles' `GL0` payloads, the lot and design verdicts)
and on the `TERRAIN-82` hillside fixture (every placement and the tiles after each). Debug
`cargo test --lib`: 3578 passed.

Editor (Godot headless, an isolated profile, a copy of the packs, dev's release library): Validate
& export lists no issue on the version (the `TOOLS-50` side-edge warning only, its gate's kerb cut
3.0 m from the lot's side, 0.6 m shipped) and accepts its eight spots and its dock; its export is
byte identical to the tool's file. The editor's Passages operations (Add, the fields, a second Add
and Delete) through its document command and export write the same bytes as the tool's `passage`
commands, and Add's defaults equal.

Run by the coordinator before landing: the stills (8, 11 and 15 % streets, the rear parking), clippy
(no warning in changed files) and the `./run.sh --test` gate, on the branch and again after merging
`PARK-40` W1. The flat 10k/30k digests and timing were not run: the round changes no simulation code
(the tool, the fixture and the pack's asset only).

## Later Additions

The following items remain intentionally open as later extensions of the same subsystem.

### 1. When Do Later Geometry Variants Replace The First Closed Slope / Closure Mesh?

The first shipped geometry variant is intentionally only the closed slope / closure mesh.

Open decision:

- which deterministic thresholds or authored classes should replace the first closed slope /
  closure mesh with retaining walls, cliff faces, or other later variants when the cut / fill case
  becomes too extreme for the simple slope solution

## Shared Target

### 1. Local Earthwork Geometry Becomes Owner-Controlled

The longer-term shared target is for engineered-ground clients to own closed local tie-in geometry
near their footprints instead of asking the terrain heightfield to represent every cut and fill
detail.

That means:

- top support surface remains client-owned
- side slopes, embankments, retaining faces, closure faces, or local skirts become client-owned
  geometry
- terrain becomes the far-field ground that the local geometry ties back into

### 2. Roads And Building Support Footprints Use The Same Rules

This shared subsystem must work for both:

- linear corridor clients such as roads
- area clients such as flat building-site support footprints

The client shape differs, but the shared ownership model is the same:

- support surface
- earthwork envelope
- tie-in boundary
- query precedence
- chunk-local invalidation

Placed-client rule:

- once a road or flat foundation pad is committed, later terrain brushes reshape authored ground
  and derived earthworks around that placed client
- the placed client surface moves only when the player explicitly edits that client itself

### 3. Density Changes Must Be Measured, Not Assumed

Changing terrain density is a world-storage and performance decision, not a visual tweak.

Deterministic conclusion:

- denser terrain may improve visual blend quality around engineered ground
- denser terrain is not allowed to become the sole required earthworks fix
- any future move from `10 m` to `5 m` or finer terrain must happen only after the chunk-local
  terrain / water render-boundary split defined in [`terrain.md`](terrain.md) is live
- any future density move must be justified by deterministic characterization tests against the
  same world-space engineered-ground cases on that split render path

The selected non-density seam representation is the Spade CDT terrain-patch hardcut in
[`roads.md`](roads.md); density changes remain a later quality / cost decision.

### 4. Transition Path Preserves Ownership Even If The Terrain Runtime Changes

The shared target is an ownership contract first and an implementation choice second.

Required transition path:

- keep `source terrain` as the authoritative authored ground
- keep a derived far-field terrain surface as the renderer upload source beyond engineered-ground
  tie-in boundaries
- split terrain and water render/upload work into chunk-local windows before treating denser
  terrain as a baseline runtime choice
- add client-owned local earthwork geometry caches near engineered-ground footprints
- extend visible-surface queries to consider:
  1. client-owned top surface
  2. client-owned local earthwork geometry
  3. visual terrain
  4. source terrain only for terrain-only APIs

This means the long-term earthworks architecture may extend or rewrite the current terrain runtime,
but it must preserve the same client-ownership rules and must not regress back to a terrain-only
model near engineered-ground footprints.
