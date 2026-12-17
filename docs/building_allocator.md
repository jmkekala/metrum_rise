# Building Allocator — Implementation Reference

This document describes the current `BuildingAllocator` runtime, its authoritative responsibilities,
and its ownership boundaries with zoning, demand, entrance logic, and the asset pipeline.

Update this file when allocator behavior changes. Update [`project.md`](project.md) when the live
status or ownership map changes materially.

## Scope

`BuildingAllocator` is the live integration layer between:

- roadside building placement and removal
- road-edge attachment and frontage occupancy
- zoning and occupancy fit checks
- allocator-owned search indices and vacancy tracking
- derived building entrance-cache rebuilds
- execution of demand-owned growth decisions

This document owns the allocator-side contracts. It does not own:

- zoning profile design or paint-tool behavior in [`zoning.md`](zoning.md)
- demand formulas or growth-profile tuning in [`demand.md`](demand.md)
- exact entrance or trip movement behavior in [`entrance_and_exit.md`](entrance_and_exit.md)
- asset-authoring UI behavior in [`asset_editor.md`](asset_editor.md)
- building economy behavior in [`economy.md`](economy.md)
- terrain clipping, fixed-site support surfaces, or engineered-ground ownership in
  [`earthworks.md`](earthworks.md)

## Maintenance order and elapsed time

`BuildingAllocator::maintain(elapsed_days, ...)` currently runs in this order:

1. `cleanup_stale_buildings()`
2. `network.rebuild_pathing_if_dirty()`
3. `rebuild_entrance_cache()` when the cache is dirty or length-mismatched
4. `rebuild_building_site_clients()` when the site-client count differs from the building count
5. `rebuild_zone_index()` when indices are dirty
6. clear `dirty`

Daily settlement passes one elapsed day. Immediate no-building road edits pass zero: they remove
invalid attachments immediately without consuming unrelated buildings' rezoning grace. The first
incompatible-zone detection starts three full grace days; subsequent daily calls consume one each.
Restoring compatible zoning clears the pending state even when no day has elapsed. A building on
a built parcel of the parcel book is compatible while the land use painted at the centre of its
building rectangle accepts its asset ([`parcels.md` 19.24](parcels.md#1924-as-built-round-g3)):
the daily phase and the removal queue read the paint; editing paths' maintenance holds no book
and leaves such a building's grace as it stands. Missing assets
(an asset whose lot no longer matches the building's counts as missing, `BUILD-08`),
parcels, deleted roads and roads that disallow buildings remain immediate-removal conditions;
an edit that deletes a road removes its buildings itself ([below](#stale-building-cleanup), `SAVE-07`).

Important ownership note:

- ordinary household admission runs after the hourly demand pass, outside allocator maintenance;
  the runtime executes the demand-owned count through
  `execute_demand_household_admission_with_preference(...)`
- private building spawn, despawn, upgrade, and downgrade also no longer depend on allocator-local
  heuristics; the live runtime consumes demand-owned hourly plans. Spawns are distributed into
  minute-queued actions; non-spawn actions execute immediately after the hourly pass.
- fresh-map startup no longer uses an allocator-owned founding placement exception; the live runtime
  now relies on the organic pioneer-demand bootstrap described in [`demand.md`](demand.md)
- midnight settlement/removals precede the hour-zero demand pass. Each hourly pass admits
  households, queues spawns, then executes non-spawn building actions and publishes pending site
  changes. Workplace assignment remains outside allocator ownership.

Demand-owned demolition uses `AgentSystem::evacuate_building_for_removal` before clearing the
building record. A deserted site with zero employees can still contain former workers; they
must receive a physical route home while the old entrance exists. The subsequent removal and
swap-remap preserve that destination. The existing removal scans remain O(A) per bounded action;
evacuation adds routing only for displaced occupants. Housed occupants do not trigger a border
search. Other cleanup and player-bulldoze paths retain their existing lifecycle contracts.
Every removal turns a family still on its way in to the removed home (an arrival carrier) into an
unhoused household first (`ECON-29`, [`demand.md`](demand.md#household-admission)): the evacuation
does it in its household pass, and a removal that does not evacuate (an expired compatibility)
does it in its eviction (`evict_building_unhousing_arrivals`), so no removal leaves a carrier with
a household and no home.

## Core Data Model

### `Building`

The authoritative placement-side fields on each building are:

- `zone_profile_runtime_id`
- `zone_type` (derived broad-family cache)
- `edge_idx`
- `side`
- `cell_x`
- `cell_y`
- `width_cells`
- `depth_cells`
- `center_x`, `center_y`
- `support_height_m`
- `facing_dir`
- `frontage_t`
- `asset_id`
- `level`
- `side_road`: a corner building's side street (`ZONE-15`), edge and side, or none

These fields define where the building is attached, how large its footprint is, and which asset and
growth tier it represents. `zone_profile_runtime_id` is the authoritative zoning-side legality key
that now saves and loads with each building. `zone_type` is intentionally retained as a derived
broad-family cache because allocator indices, vacancy tracking, and several hot-path consumers only
need the baseline residential/commercial/industrial family. Later systems such as entrance
planning, economy, and rendering consume these fields rather than inventing their own separate
placement truth.

`support_height_m` is the fixed placement support plane consumed by building rendering, entrance
derivation, and the engineered-ground building-site client that owns the required flat support
footprint.

`facing_dir` is the road-facing frontage direction: the direction the building's authored front
points in world space. It is the negative of the zoning parcel `normal`, because parcel `normal`
points from the road into the parcel while a building frontage faces back toward the road.

### `EdgeOccupancy`

`edge_occupancy: HashMap<usize, EdgeOccupancy>` tracks claimed frontage columns per road edge side.

- `cells_long`: number of frontage columns currently represented for that edge
- `left`: claimed leading columns for buildings on the left side
- `right`: claimed leading columns for buildings on the right side

This is a fast O(1) pre-check that rejects same-edge frontage conflicts before the more expensive
world-grid footprint tests run.

### Allocator-owned indices and caches

- `zone_index`: building indices grouped by `ZoneType`
- `vacancy_index` and `vacancy_pos`: O(1) resident-vacancy tracking
- `building_chunks`: coarse 512 m spatial index of building centers
- `entrances`: derived per-building entrance/access cache
- `building_changes`: building rows changed at each `building_ref_revision` step. Placement,
  removal (both swapped rows) and level changes name their rows; every other revision bump
  clears the log, so incremental readers rebuild (`building_changes_since`). The log holds at
  most 65,536 entries; a reader further behind rebuilds once.

`entrances` is allocator-owned derived data, but its detailed semantics belong to
[`entrance_and_exit.md`](entrance_and_exit.md).

## Removal Lifecycle

Building deletion must enter through allocator lifecycle helpers, not through direct vector
mutation. Player bulldoze uses `remove_building_for_bulldoze(...)`, which wraps the existing
private removal path so parcel occupancy is cleared, agents are evicted, households and logistics
invalidate building references, swap-removed building IDs are remapped through dependent stores,
site terrain bounds are marked dirty, and entrance caches are rebuilt.

A removal's cell lot goes as the caller's `VacatedLot` says (`ZONE-22`,
[`zoning.md`](archive/zoning_cells_2026-12-17.md#released-lots-zone-22)): the bulldoze, the demand's clearance and an
expired compatibility in the `building removals` queue release it to free paint
(`ZoningSystem::vacate_parcel`), to be cut again with the free cells beside it at the next lot
service; a road edit's demolitions keep it for the edit's own take.

A building on a built parcel of the parcel book (`PARCEL-08` round G1b,
[`parcels.md` 19.19](parcels.md#1919-as-built-round-g1b)) gives up its land in the same place
(`vacate_land`): its built parcel goes into the allocator's release outbox whatever
`VacatedLot` says, and the core releases it in the book at the book's next adoption
(`BuildingAllocator::tell_book`), with the land of every building whose site changed (the
book's taken land). Such buildings are placed by `resolve_parcel_slot` and `place_on_parcel`
(`placement/parcel_slot.rs`), through `place_building_instance` like every other.

Production-site remaps are published after ordinary cleanup as well as player demolition.
Field reservations follow swap-removal immediately and are restored with their saved polygons
on demolition undo (`ECON-07`; see [`economy.md`](economy.md#field-placement-and-editing-econ-07)).
The bulldoze command retains the actual footprint center for revalidation: an offset imported
building footprint need not contain the logical lot center.

**Roads, road edits and explicit placements as callers** (`ZONE-09`-`ZONE-11`, branch
`roads-over-zoning`; rules in
[`zoning.md`](archive/zoning_cells_2026-12-17.md#roads-road-edits-and-placements-over-zoned-land-zone-09-zone-10-zone-11)).
A road stroke, a graph edit or an explicit placement (building, field, extraction area) that takes
zoned land demolishes the growable buildings on the lots it removes through
`SimCore::demolish_for_road` (`nodes/sim/editing.rs`), with no undo record (road undo returns the
paint, never the buildings). One batch per edit, in descending index order so the remaining
indices survive the swap-removes:

1. one parallel scan for the agents naming any building of the batch
   (`agents_referencing_any_building`) and one for the households
   (`households_referencing_any_building`), rescanned only if a removal renumbered agents;
2. every building of the batch evacuated before the first removal, its households rehoused
   outside the batch (`claim_available_home_except` takes the excluded set), so no evacuee is
   rehoused into a building about to go and the zone index is not rebuilt per removed home;
3. `remove_building_for_road` per building (the lifecycle's removal: parcel occupancy, households,
   logistics, electricity, the swap remap through agents, households, logistics, parcel occupancy,
   the field and extraction indices and production sites);
4. once: `publish_pending_building_site_changes`, terrain dirty bounds, flow fields dirty.

The agent scan, O(agents / P) per demolishing edit, is decision D11 (`PERF-20`). Building, parcel
and cell products are bitwise equal across 0 / 10k / 30k background (`benchmark_commit_locality`);
the removals take 0.15-0.48 ms for four housed homes and the site publication 6.6-20 ms, flat with
the city. Which home an evacuee gets can differ from per-building evacuation. Explicit placements
call the same path after their checks: `prepare_explicit_placement` (sidewalk, land, roads, support;
the support's neighbour-height test skips the buildings the take demolishes), the take, then
`place_explicit_site`; fields and extraction areas follow their owner by handle across the
removals (`take_land_for_work_area`) and return its new index to Godot.

## Build-Site Model

In the live runtime, a build site is one frontage-attached roadside candidate footprint. It is not a
free-floating parcel.

**Over a tunnel** (`ROAD-61` round R8h, the user's rule of 2026-11-01): the land over a tunnel's
bore is used exactly as land with no tunnel under it. Lots, explicit (service and industry) sites
and fields stand over a bore; a site's road probes read only roads on or above the ground
(`SiteRoads::sample_visible_height` reads `exposed_height_at`, and the nearest-road probe skips
tunnel edges), so a pad never takes a buried tunnel deck as its road height; explicit placement's
road-corridor overlap skips tunnel edges. Nothing keeps a pad's cut out of the bore's cover; the
round measured how often it happens (`roads.md`, R8h).

Baseline build-site identity:

- `edge_idx`: attached road edge
- `side`: one side of that edge
- `parcel_id`: authored parcel identity (`0` for explicit sites)
- `width_cells` and `depth_cells`: candidate footprint size

Placement parameters currently come from the building asset manifest:

- `zone_type`
- `lot_width_cells`
- `lot_depth_cells`
- `level`

Deterministic discovery order in the current allocator:

- ascending `edge_idx`
- side order `[1, -1]`
- remaining ties by frontage column, asset dimensions, profile and parcel ID

Rayon collection sorts by this key before demand consumes candidates. There is no founding-placement
exception; compatible assets are ranked deterministically within each parcel.

### Legality checks

`resolve_slot()` currently validates a candidate parcel in this order:

1. parent edge exists, is not deleted, and allows building spawn
2. the parcel is not already occupied
3. the parcel has a non-zero runtime `ZoneProfile`
4. that `ZoneProfile` accepts the candidate asset's baseline `zone_type`, `density`, and authored
   tag filters
5. the asset footprint fits inside the parcel frontage and depth
6. a corner asset (`corner_side`, `ZONE-15`) only on a cell lot of exactly its size whose parcel
   records a road on its hand, and with every Driveway's kerb cut between its road's junction
   mouths (`DrivewayAtJunction`); an authored parcel never takes one
7. the asset's plot (`ZONE-21`): on a cell lot larger than the asset's `lot_width_cells` x
   `lot_depth_cells`, the placement stands on that plot of the lot, flush to the end with no free
   paint of the lot's profile beside it, and its road, frontage parameter and pose are the
   plot's (`ZoningSystem::building_plot`); a plot fronting no eligible road whole is refused

**Corner buildings (`ZONE-15`).** Among the assets fitting a lot the ranking key is `(need, store
rank, corner match, hashes...)`: a corner asset wins a corner lot of its hand only on a tie of need
and rank. The building's `side_road` is copied from the parcel at placement and on reattachment,
saved (format 132), rewritten by every road edit that rewrites `edge_idx` through one shared helper
(`buildings_fronting`, `remap_side_road`: split, join, dissolve, and their undo rows), and a
removed side street removes the building as a removed front road does. Its walls are tested less
the 2 m corner cut at its street corner. The door's road (`door_road`) and each Driveway's road
(`Building::street_road`) follow the asset's `street` choices. Rules and the record:
[zoning.md](zoning.md), "Corner lots and corner assets".

Candidate discovery also checks the shared site-support solution for every compatible initial
asset before deterministic hash ranking (commercial output priorities remain primary). A rejected
asset cannot suppress a different constructible variant. Both positive and negative solutions are
memoized by exact asset/parcel pose. Commit re-runs legality and support validation against current
inputs before claiming anything; queued actions are not permission to use stale geometry.

Zoning reserves the entire explicit-building lot, including land outside the imported structure's
flat support footprint. This check shares the existing lot query used by placement neighbors and
converts its cached cell radius using the live world's cell size. Since `ZONE-11` an explicit
lot over zoned land takes it (the lots and authored parcels it covers are removed with their
buildings, the covered paint erased) and only plotted land refuses: explicit sites refuse each
other by exact lot polygons, shared edges allowed (`SiteOverlap`, "building lot overlaps a placed
building's lot"), fields and extraction areas by their polygons; the old axis-aligned box loop over
every building site and `validate_explicit_zoning_reservation` are gone. Surface-height, terrain and
bulldoze queries retain their support-footprint bounds. Both use the same building chunk index.

Committing placement first trims a cell lot larger than the asset's plot to the plot
(`ZoningSystem::trim_cell_lot`: the other cells return to free paint and their lot service is
queued, [zoning.md](archive/zoning_cells_2026-12-17.md#building-plots-zone-21)), then appends the building and derived
site, marks `dirty`, `dirty_index`, `entrances_dirty` and the relevant `dirty_zones` entry, and
claims parcel occupancy in `ZoningSystem`. The site support cache's hourly prune keeps a pose
only while it is the pose `building_plot` answers for its lot, and the demand pass's free-lot
entrances stand at the plot too.

The committed building center is still `front_center + parcel.normal * depth / 2`, on the trimmed
lot's geometry, so the building fills its lot. Only the
frontage orientation flips: `Building::facing_dir = -parcel.normal`. Runtime render and entrance
transforms then align the asset's authored `main` entrance `forward` vector to `facing_dir`.

### Flat Building-Site Handoff

Live building sites are engineered-ground clients, and the allocator remains the placement
authority:

- zoning parcels remain legal intent only and do not alter terrain
- allocator placement chooses/validates one flat `support_height_m` for the building and yard pad
- structural mesh support, entrance landings and the authored yard interior require flat ground;
  mesh support uses cached imported LOD0 bounds and the renderer's part transform, not a fixed pad radius;
  part yaw/scale/pivot and frontage basis are shared with rendering, using Godot's positive-Y yaw;
  paving support reserves a 2 m lot-edge strip for graded road/neighbor/terrain tie-ins, using the
  existing support hull and terrain compiler rather than an independent flat overlay
- allocator registers the site client at construction start, not after the construction animation
  finishes
- terrain clipping, CDT stitching, material-region rendering, and chunk-local patch rebuilds remain
  owned by the earthworks / terrain path

Zoned, service, and explicit industry placement share `prepare_site_support()` and
`place_building_instance()`: the former resolves and validates the road-attached plane; the latter
installs the site, bumps the building revision, invalidates derived indices/entrances, and records
terrain bounds in the allocator's shared pending-site outbox. Demand accounting no longer carries
a separate terrain-dirtiness result. Placement, level changes and removal own their invalidation;
the simulation consumes it through `publish_pending_building_site_changes()`.
Explicit sites additionally publish separate local cell-exclusion bounds. The terrain outbox keeps
one box per site change, never merged, and the publication refreshes the union of the terrain
patches the boxes touch (`SIM-02-K`); the boxes are not a zoning invalidation envelope: ordinary parcel buildings cannot change cell exclusions,
and clearing their occupancy already queues the parcel's local frontage checks. Field removal
continues to invalidate its saved polygon before swap-remapping. Both site outboxes are derived,
cleared with the allocator, and consumed by the same publication boundary.
Live site bounds and detached terrain-snapshot bounds use the same footprint/material union.
Fresh asset selection has one feasibility/ranking loop; commercial resource priorities filter that
loop rather than maintaining a separate placement implementation. Level upgrades and downgrades
also share one execution path, retaining downgrade-before-upgrade ordering.

Roadside height selection uses the deterministic rule in [`earthworks.md`](earthworks.md):
driveway anchors first, parcel frontage midpoint as the no-driveway fallback. This sets the preferred
height; a deterministic interval solver chooses the closest feasible level pad satisfying driveway
and perimeter grades. All current placement
modes require a road attachment and reject a missing road surface; explicit placement is not
permission to silently substitute source-terrain height. A future non-road mode needs its own
explicit eligibility contract. Frontage projection and sampling both parameterize attachments by
3D physical arc length, even though nearest-point selection happens in XZ.

Zoning legality/occupancy, service/industry eligibility and charging, and private construction
timers remain mode-specific. The private-building rise animation still lowers the model during
construction; it never changes the authoritative site plane or terrain geometry.

The same grading solver serves non-mutating zoning previews and actual building placement.
Zoning always checks the selected lot interior with the shared perimeter inset, independent of
density and assets. Missing compatible initial assets therefore permit terrain-valid zoning but
supply no building-growth candidate. Growth checks each actual asset's footprint separately.
Both caches live in `placement/feasibility.rs`; the asset-independent zoning path is in its
`zoning.rs` submodule. Cache epochs cover source/visual terrain, road publication and building
references; building-specific entries also cover asset registration. After an epoch change,
existing terrain chunk snapshots, road chunk owner identities and indexed nearby site snapshots
distinguish local changes from unrelated city edits. Failed/pending road compilation cannot reuse
a verdict. Cloned allocators start with an empty cache. Obsolete stored-parcel poses are pruned
during the existing hourly collection; cursor poses have a separate 256-entry zoning cap and
256-entry-per-asset building cap. Zoning keys include the lot footprint and attachment but omit
the profile and asset registry, so density switches and asset registration reuse the terrain result.
New assets invalidate building-specific decisions without requiring save edits.
Replacing an asset removes its previous zone, density and upgrade-family index memberships before
registering the new manifest, so re-evaluation cannot discover stale classifications.

Complexity: the existing hourly Rayon pass remains O(P × A) for P parcels and A compatible assets;
unchanged feasibility lookup is O(1) per resolved asset/pose or zoning lot pose. Cold solves and changed-epoch dependency
checks visit only the existing bounded terrain/road/building indices near that lot. For K grading
rays and R sampled rings, the interval solver has at most O(KR) interval endpoints, with a conservative
O(K²R² log(KR)) bound; K follows the checked pad perimeter at the fixed sample spacing, and R is at most six.
It does not scale with the city. Cache storage follows evaluated parcel and asset poses and their local
dependencies, plus bounded cursor poses. Index preparation is maintained outside the parallel pass.

The allocator must reject placement instead of repairing geometry when:

- the selected road/driveway connection cannot be resolved
- no single pad height meets every driveway-to-pad connection within the shared grade budget
  (`TERRAIN-82` dropped the `0.35 m` threshold between connections)
- the pad cannot meet every grounded road edge within the 64 m reach within 1:2 (`TERRAIN-82`,
  [`terrain.md`](terrain.md#sites-pads-and-paving)): `O(road seams kept x pad edges)` a cold
  solve, through the roadbed's piece grid and the seams' runs of eight
- no height the driveways, roads and rays allow keeps within `0.5 d + 2.0 m` of every standing
  pad within 64 m, `d` the distance between the outlines (`TERRAIN-83`, the neighbour rule,
  [`earthworks.md`](earthworks.md#4-multiple-driveways-and-neighbor-sites-are-validation-inputs);
  touching pads may terrace by 2.0 m): `NeighborSiteHeightConflict`

Existing placed sites are fixed clients. A new placement must not average, move, or regrade them.
In-place upgrades and downgrades also validate the target asset's footprint, driveway connections,
neighbor clearances and terrain tie-ins through the shared solver. Their preferred height is the
existing support height, and any solution requiring it to change is rejected before mutation.
This adds a bounded site solve per attempted level-change action, not per agent or simulation tick.

## Removal And Synchronization

### Stale-building cleanup

`cleanup_stale_buildings()` removes a building when any of these becomes true:

- its `edge_idx` no longer exists or its edge is deleted
- its edge now has `no_building_spawn = true`
- its footprint has become too close to a road surface
- its full footprint no longer resolves to one compatible runtime `ZoneProfile` for the current
  asset after any rezoning grace has expired
- its `asset_id` no longer resolves to a valid building manifest required for legality checks

Removal order is important and currently deterministic:

1. clear the parcel claim in `ZoningSystem`
2. invalidate logistics references to the removed building
3. if `swap_remove` will move another building, remap moved building indices in dependent systems;
   parcel occupancy uses that building's known parcel ID through the existing stable-id map, and
   undo applies the inverse update after restoring the building records (`AUDIT-01-Z2`)
4. `swap_remove` from `buildings`
5. mark indices and entrance cache dirty

**Road edits remove their buildings at once (`SAVE-07`).** A building whose road is removed
does not wait for its daily phase: every edit that deletes edges (the bulldoze, a ring's removal,
a road commit and its deferred lot adoption, undo) runs its attachment repair first, which
reattaches a building a live road can take (a cell lot that another road supplies, an authored
parcel or explicit site within the repair's reach), then removes each building still naming a
deleted or absent edge through the same removal (`SimCore::remove_buildings_of_removed_roads`,
`BuildingAllocator::buildings_on_removed_roads`): occupants evicted, households, freight and
electricity settled, the swap remapped, then once the building revision, the entrance cache and
the site publication. After every edit no building names a removed edge, which the save requires
(its error names the building and edge). Road undo brings back the road and its paint, not the
buildings, as for a road's take (`ZONE-09`). The candidates are the buildings in the 512 m chunks
within a lot's reach of the removed edges (the commit's and undo's are its repair's visits),
`O(candidates / P)`; the whole city, `O(B / P)`, while the chunk index is stale; test builds check
the candidates against the whole city. A removal adds one entrance rebuild, `O(B)`, as the cleanup
does. A ring's build deletes no edge and a ring's edges take no buildings (`ROAD-62`). Decided by
the coordinator under the user's delegation 2026-11-16, for review: removal, not a building undo
record (the cleanup's outcome, now; `ZONE-09` already keeps buildings out of road undo).

Important invariant:

- stale-building cleanup no longer falls back to broad `ZoneType` checks when a building's
  `asset_id` is missing or malformed
- explicit buildings are ignored by zoning-compatibility cleanup, but malformed or unresolved
  building manifests are treated as invalid runtime state and are removed instead of silently
  surviving on a weaker zoning check

### Save/load and topology rebuilds

- parcel occupancy is rebuilt from saved building parcel ids
- saving maps live road/node references into the snapshot without mutating live graph, building
  or parcel indices; retired in-place compaction/remap APIs are removed (`AUDIT-01-A15`)
- save/load uses `recompute_derived_transforms()` to rebuild `center_x`, `center_y`, and `facing_dir`
  from saved attachment data plus live road geometry
- live road splits and `repair_road_attachments_after_topology_edit()` instead preserve the placed
  world pose and `support_height_m`, changing attachment references rather than moving the site;
  entrance caches then rebuild against those repaired references
- a road commit repairs only the buildings it can reach (`ROAD-68-G` part 9,
  [`roads.md`](roads.md#commit-stages-part-9-road-68-g-2026-10-28)):
  `attachment_repair_candidates()` takes the buildings indexed in the 512 m chunks within the
  largest lot's frontage reach, the repair search radius and the edge's frontage offset of each
  segment of the lane rebuild closure, and `repair_road_attachments_that_may_act()` tests only
  those (the whole city while the chunk index is stale); test builds compare the admitted set
  with the whole city's test
- `RoadEditPlan` captures nearby site footprints/support heights through the prepared building index
  and grades against final planned roads. Readiness never rebuilds that index; changed local sites
  invalidate the plan, and adoption checks the site set again after topology changes.
- Explicit sites (`parcel_id = 0`), including farms, use the saved `edge_idx`, `frontage_t`,
  `side`, and depth. `frontage_t` locates the frontage center along the physical road polyline;
  `cell_x = 0` is not a road station. Placement and load share the same position/tangent sampler,
  sidewalk setback, and half-depth offset. `support_height_m` remains the saved placement plane;
  site footprints and entrance caches rebuild from the restored transform.
- `BUILD-01` debugging: compare SQLite `buildings` attachment/support fields and
  `network_edge_geometry` physical points with the building inspector's `center_x` / `center_z`.
  `METRUM_DEBUG_BUILDINGS=1` adds footprint, facing, support-height, and nearby road/terrain
  samples to the building render frame's `site_mesh_data.debug_sites`. Its `center` is the
  support polygon centroid, which can differ from the building center. A second save/load must
  preserve building-part transforms, site surface vertices, and farm field polygons.
- The `iso.sqlite` native replay restores all three farms within 2 mm of independently sampled
  saved frontage positions. Their support heights, 43 field vertices, rendered building parts,
  and site surface meshes survive another save/load unchanged; all five surrounding terrain
  patch payloads compile successfully.

## Indices And Vacancy Rules

`rebuild_zone_index()` repopulates:

- `zone_index`
- `vacancy_index`
- `vacancy_pos`
- `building_chunks`

A building removal's swap-remove keeps a current index in step (`keep_index_across_swap_remove`,
`SIM-02-K`): the removed building leaves its zone and chunk lists, the last building takes its
place there, the vacancy lists drop the removed building and rename the last one, and the
list of explicit cell sites (`explicit_cell_sites`, ascending; it replaced their count in
`ROAD-68-G` part 7, and a road commit's deferred lot plan snapshots it as `ExplicitSiteSnapshot`)
and the counts of buildings at the support and lot-radius maxima follow. A level change keeps it
too (`keep_index_across_in_place_change`, `PERF-38`): the building leaves the vacancy list its old
asset's capacity put it on and joins the one its new asset's puts it on; a change that moved
anything else in the index (chunk, zone list, explicit site, support, lot radius) drops the kept
state. The removal and level change queues' repair (`rebuild_kept_zone_index`) then returns the
vacancy lists to building order (each list sorted: O(V log V), no pass over every building) and
recomputes the admission order, which is what a rebuild gives (`ALLOC-03`), and recomputes the
maxima or chunk bounds only when a removal may have lowered them. Any other stale mark drops the
kept state and every other caller rebuilds in full; test builds compare the kept index with a
rebuild. The level change queue also re-derives the changed building's entrance and walk way
alone when the entrance cache was clean (`rebuild_entrances_of`), O(changed), where it rebuilt
every entrance after each batch. A clearance from the removal queue finds the agents and households naming
the removed or the moved building in one scan each and repairs only those (`SIM-02-K`); the
agent remap scans every agent when a removed carrier renumbered agents meanwhile. The slot's
production-site terrain boxes are render state: they refresh one a light slot later while the
zone index and site clients are current, and a load recomputes them whole.

**A hover readies only the site part** (`ZONE-11` round RZ11b). A placement hover runs outside
the simulation's order, so it must not rebuild the order-carrying lists: on a stale index every
site query (`lot_candidate_indices_for_bounds`, `site_at`, `site_candidate_indices_for_bounds`)
would otherwise enumerate all B sites, several times per hover. `prepare_site_query_chunks`
rebuilds the site part alone (chunk lists, chunk bounds, the maxima with their counts, the explicit
sites; `rebuild_zone_index` is split into `rebuild_site_chunks` and the zone/vacancy fill, outputs
unchanged) behind its own flag, `site_chunks_current`; the three site queries read the chunks
whenever `site_chunks_ready()`. The zone, vacancy and admission lists and the stale flag are left
to their next reader, so a hover changes no simulation order; every stale mark and every
swap-remove clears the flag. Cost: O(1) when ready, else O(B/p + chunks) plus an O(B) fill once per
stale episode, not per hover (0.07 / 0.10 / 0.19 ms at 0 / 10k / 30k background in
`benchmark_preview_locality`'s `lot_stale` row; a prepared hover 0.06-0.10 ms). The field
editor's check and the industry area quote use the same refresh.

**Only the simulation rebuilds the order** (`ALLOC-05`). The order-carrying lists (zone, vacancy,
admission order) of a stale index are rebuilt by the simulation's own readers, where they read
them: its steps (the frame's start, admission, rehousing, spawns, level changes, planning), the
player's edits and loading (`prepare_building_site_query_index`, `rebuild_zone_index`). Every
reader outside that order readies only the site part, through `SimCore::prepare_site_queries`
(with the roadbed compile: `prepare_site_and_road_reads`): the render snapshot the simulation
thread builds after every frame and edit (never in a headless run), the pointer's
`hover_world_surface`, `intersect_world_surface` and `get_world_surface_height`, the graded
tiles' inputs, the vegetation, water and parcel-overlay queries, the agent inspector, the building
LOD view, the bulldoze hover, the cell overlay's chunks (requested and stale), the cell gesture and
parcel previews, and the building pick below. The construction sites' published rows read building
rows only and ready nothing (`RENDER-30`, round R30); their site roster is derived render state,
never saved and never read by the simulation (`render::building_sites`).
`building_site_query_index_ready()` accepts the site part, which is all a site query reads
(`graded_site_snapshot`, the vehicle ground solve, the cell mask request, `has_explicit_cell_sites`,
the explicit-site snapshot); an edit's graded stage prepares the whole index without asking it, so
whether its rebuild runs never depends on a query. A building-removal undo, which writes the
building store directly, marks the index stale, so a site part readied since the removal is not
read. Cost: a reader on a current index pays O(1) as before. In the game the render snapshot's
whole rebuild after an edit that leaves the index stale became the site refresh, O(B/p + B), and
the simulation's next reader rebuilds the index where a headless run does, O(B/p + B): one more
chunk fill and parallel derivation per stale episode, not per frame (in the starter town's three
days every stale episode began with an edit; its frames ended with the index current). Reusing a current site part in that rebuild was tried and dropped: it holds only while
every write to the building store marks the index stale, which the undo above did not, and
nothing enforces it.

On `dev` `da5ede14` these readers rebuilt the whole index, so after an edit that left the index
stale the lists, their positions and the stale flag differed from a headless game's until the next
frame's start. No day diverged: the frame's start rebuilds a stale index before any order-sensitive
work, and the edits between frames that read the order rebuild it first, so a query's earlier
rebuild gave the same lists. The order between frames still depended on Godot, and nothing kept
the next order-sensitive change from landing in that gap. `query_cases.rs` holds the evidence:
`godot_queries_leave_the_days_and_their_records` plays the starter town twice in lockstep for three
days with the same edits every other game hour (a parking lot west of the town, the first occupied
home bulldozed), asks Godot's queries of one after every frame and edit, and compares the order
lists after each, the products at each day's close (the day record, every building and household)
and a save after an edit that leaves the index stale; on `da5ede14` it fails at the first edit
(frame 58 of 7,258) with the products and the save equal.
`each_godot_reader_leaves_a_stale_index_to_its_next_reader` pins the lists, positions, admission
order and stale flag across each reader on an index whose rebuild would reorder them.

Inspector and service-funding picks share `nearest_building_idx_at()`. It searches building
centres strictly within 30 m, preferring the lowest building index on an exact distance tie.
Non-finite points return no hit. A clean query examines at most four existing 512 m chunks,
uses constant auxiliary storage and costs O(buildings in those chunks); it does not allocate or
sort a candidate list. A stale index readies only its site part first
(`prepare_site_query_chunks`, `ALLOC-05`), so a pick, which the inspector asks outside the
simulation's order, never moves the order. Broken and unfinished placed buildings remain
inspectable.
Household detail aggregation is a separate bridge path and remains under audit.

`AUDIT-01-B1` locality validation runs the ignored release test
`simulation::buildings::allocator::tests::indexing::benchmark_building_pick_locality` with
`RAYON_NUM_THREADS=24` and CPU affinity 0. Five fresh processes each use three warm-up and 11
measured samples of 2,000 picks, retaining 32 nearby buildings and adding 0 / 1,024 / 65,536 distant
buildings. Setup/index construction is excluded; each workload checks the same chosen building.
Query medians are **76.752 / 74.401 / 75.689 ns**. This establishes clean-query locality, not an
old/new speedup.

Current vacancy rule:

- a building enters the residential vacancy index when `household_capacity(idx) > occupancy`
- `claim_vacancy()` and `release_vacancy()` update that index in O(1)
- `mark_building_deserted()` removes remaining vacancies immediately in O(1), including farms; admission and forced rehousing never wait for a later full index rebuild.
- Housing capacity comes from the resolved asset, with exactly one household slot for explicit field-producing farms. Unresolved, broken, deserted, and under-construction buildings offer no usable housing.
- Farms share the residential vacancy list without joining the residential zoning/growth index; household capacity does not grow with field area. Farmhouse area uses the authored `flat_size_m2`, defaulting to 120 m2 when unspecified.
- `worker_capacity_with_catalog(idx, catalog)` uses the bound economy profile and committed production area. Inspector, toolbar and city diagnostics reuse the live catalog; unresolved profiles offer zero jobs. Manifest capacity applies only to assets without an economy profile, and there only to what is shown: hiring needs a bound profile (`active_work_profile`), so such a building has no workers (`TOOLS-38`).

This index is allocator-owned because household admission and home claiming still route through the
allocator today.

## Entrance Cache Boundary

The allocator owns when the entrance cache is rebuilt. The entrance doc owns what the cache means.

Current rebuild triggers include:

- building placement and removal
- load or restore paths that rebuild building transforms
- road/lane changes that invalidate or recreate live edge or lane topology
- explicit dirty-flag or length-mismatch detection during allocator maintenance

The derived entrance cache must never become a second authoritative source of placement truth.

## Growth Policy And Lifecycle Responsibilities

[`demand.md`](demand.md) owns immigration, emigration, spawn, despawn, upgrade and downgrade
pressure. The allocator executes those decisions and owns placement legality and indexed lifecycle
updates, including cleanup after zoning or road attachments become illegal. It does not choose
growth policy or calculate admission pressure. Execution revalidates the current geometry even
when demand already accepted a candidate.

The demand pass walks its free-lot candidates in one sorted order: road edge index, side, then
(`ZONE-20` rule G, 2026-11-27) whether the lot touches a building, then the asset's cell size,
profile and parcel id. A free cell lot touches a building when the front cell just past either
end of its front row belongs to an occupied lot (`ZoningSystem::lot_beside_building`), so within
one road side growth continues beside the buildings already there; the order between roads is
unchanged. A side's first building still takes its lowest key (the run's low end, where lot ids
rise from). Growth starts elsewhere on that side only when no free lot touches a building (the
cells beside it are a leftover, another zone, a corner or lots already built), when every
touching lot was tried and refused (no legal asset, its business proof or the store size rule),
or when the pass builds more than the touching lots, since the key is read once at the pass's
start. Two cell lookups and at most two parcel lookups per free lot, inside the existing
parallel collection; nothing is cached, and authored parcels never touch.

Selected despawn and level-change actions resolve the parcel's current occupant through the existing
stable-ID map, then compare all action-key fields against that building. This follows allocator
swap-removes without a temporary table or asset-string copies and rejects stale/replaced actions.
Lookup is expected O(1) in city size, with O(asset-ID length) comparison and constant auxiliary
storage per action. Placement initializes the profit-tax budget baseline once; demand execution
uses that same initialized record. Actual removal, placement and cache maintenance retain their
separate lifecycle costs.

`AUDIT-01-B2` measures the ignored release test
`simulation::buildings::allocator::tests::demand_actions::benchmark_demand_action_lookup`.
Five alternating before/after process pairs use CPU 0, `RAYON_NUM_THREADS=1`, `METRUM_DEBUG=0`,
three warm-up calls and 21 samples of four calls. One selected despawn becomes ineligible because
the home is occupied, matching the admission-before-action ordering. The plan is nonempty: the
live core skips empty and spawn-only immediate plans. Minimal indexed building/parcel records
supply increasing distant background; no full gameplay constructor, routing, agent simulation,
site rebuild or setup time is measured. Building/parcel checksums and revisions match in every pair.

| Total buildings and parcels | Before, ms per call | After, ms per call |
| --- | ---: | ---: |
| 1 | 0.000100750 | 0.000026500 |
| 1,024 | 0.064289500 | 0.000026750 |
| 65,536 | 5.776955250 | 0.000026500 |
| 262,144 | 31.211681750 | 0.000027750 |

These are medians of process medians for dispatch/revalidation, not whole-tick or demolition
speedups. The removed O(B) key construction allocated one hash table plus an asset-ID copy per
building. Before/after executable SHA-256 values are
`120735fac831810ccdd5855fe61eef5837575050c6a89c454e0ad9d2e12eacbc` and
`82818134ba5af4d05188806130e0646fbeb0668a1e8dea78acb10518ec76295a`. The existing combined
action regression now removes the first storage slot before upgrading and downgrading
survivors, and rejects a stale asset key on an otherwise removable parcel.

### Site radius maintenance audit (`AUDIT-01-B3`)

The site query margin remains the exact largest site radius measured from its indexed lot centre.
Appending a site updates the maximum directly. Replacing a site examines its old/new radii and
counts the sites sharing the exact maximum. A shrink or swap-removal reduces all sites only
when the last owner of the old maximum disappears and no replacement reaches it. Bulk rebuild
and undo reconstruct both the exact maximum and its count; no new index or approximate upper
bound is added. This tied-maximum follow-up is undergoing ECON-13 validation.

Ordinary radius maintenance is O(V) for the changed site's V support/paving vertices. A shrinking
or removed last maximum and a full rebuild remain O(total site vertices), using Rayon with a minimum
split length of 4,096 sites. Radius calculation takes the maximum squared distance before one
square root. Mismatched site-store lengths go directly to the existing full rebuild, avoiding a
client that would immediately be discarded. The unused quad-bounds wrapper and a copied test
building/footprint are removed.

All 1,754 release tests pass (51 ignored). The new regression covers radius growth/shrinkage,
nonmaximum/maximum removal, the empty store and height queries across a chunk boundary. Five
alternating before/after pairs at each of one and eight workers preserve complete footprint/height
and radius-bit checksums. The ignored test is
`simulation::buildings::allocator::site::tests::benchmark_site_radius_maintenance`; each phase uses
three warmups and 21 batches of four calls. Minimal isolated records use the existing missing-asset
lot-footprint fallback, excluding gameplay setup, imported asset complexity and routing. One fixed
small site is rebuilt under a larger background maximum; a separate phase forces the full reduction.
Eight-worker medians, milliseconds per call:

| Sites | Local rebuild before | Local rebuild after | Full reduction before | Full reduction after |
| --- | ---: | ---: | ---: | ---: |
| 1 | 0.000041750 | 0.000042500 | 0.000012250 | 0.000016000 |
| 1,024 | 0.006327000 | 0.000045500 | 0.006309500 | 0.006272000 |
| 65,536 | 0.408843750 | 0.000045500 | 0.407894500 | 0.066663000 |
| 262,144 | 2.190566750 | 0.000055500 | 2.183913250 | 0.411176500 |

The single-record overhead is sub-nanosecond for rebuilding and about 4 ns for forced reduction.
With one worker, the 262,144-site local rebuild changes from 2.166914 to 0.000045750 ms, while forced
reduction is approximately unchanged at 2.188272250 versus 2.207823250 ms. The latter remains a full
scan. These measurements isolate site/radius maintenance and do not claim whole-demolition or
asset-placement speedups.

Three alternating eight-worker populated-road pairs also retain identical local products within
each build as the background grows to 100,000 buildings and 600,024 agents. Worker medians at
0 / 1,000 / 10,000 / 100,000 background buildings are **20.813 / 20.696 / 20.563 / 20.819 ms before**
and **20.958 / 20.770 / 20.815 / 20.925 ms after**. One-time snapshot costs, measured separately,
grow from 0.0069 to 3.4011 ms before and 0.0070 to 3.3856 ms after. Planning remains local; these
results establish no general road-planning speedup or exported cross-build payload-hash comparison.

Builds use `cargo test --offline --manifest-path rust/Cargo.toml --release --lib`, Rust 1.98.1
(48a229cea 2026-09-01). Affinity is CPU 0 for one worker and `0,2,4,6,8,10,12,14` for eight, with
`RAYON_NUM_THREADS` matching and `METRUM_DEBUG=0`. Before/after executable SHA-256 values are
`33a93821ce3c018a4c516237cbceb3a6d2b7087d52fefa63bbc11f7279e1041f` and
`87652b2ff206b2409017f57562c6daafc09337b26953d0154e09ca62f52b45ee`. Source/binaries stayed fixed and
no compilation, tests or archive compression competed with accepted measurements. The initial
capture hit the temporary quota; its incomplete copy and unmatched probe were excluded.

## Rezoning clock correction (`AUDIT-01-B4`)

No-building road edits previously invoked the same implicit daily countdown as settlement. The
regression reproduced an unrelated building losing a grace day after one edit. Maintenance now
receives actual elapsed days, preserving immediate removal, recovery and swap-remapping hooks.
No saved fields, compatibility switches or extra city passes are introduced. The compatibility
scan remains O(B); removal and dependent-cache costs retain their existing ownership.

All 1,753 release tests pass (52 ignored). One duplicate expiry test was removed after its exact
three-day assertions were incorporated into the existing occupancy/removal test. Recovery and
expiry share a minimal two-building fixture; obsolete forced demand, immigration and copied
building initialization are removed. The road-edit regression checks immediate deletion, the
surviving parcel's remapped owner, repeated edits and the following real daily decrement.

Five alternating, unprofiled release pairs measure
`simulation::buildings::allocator::tests::lifecycle::benchmark_rezone_maintenance` on CPU 0 with
`RAYON_NUM_THREADS=1`, `METRUM_DEBUG=0`. Each process uses three warmups and 21 samples of four daily
compatibility updates. Half the buildings have incompatible zoning; countdowns start at 255 so
all 87 updates run without expiry. Setup, removal, cache rebuilds and immediate edits are excluded.
All pairs retain identical parcel/position/countdown checksums and occupancy/reference revisions.

| Buildings | Before median ms | After median ms |
| ---: | ---: | ---: |
| 1 | 0.00002775 | 0.00002775 |
| 1,024 | 0.025191 | 0.025731 |
| 65,536 | 2.851052 | 2.854124 |
| 262,144 | 15.8464665 | 15.940285 |

These medians of process medians show essentially unchanged daily scan cost; they establish no
road-edit locality or whole-maintenance speedup. Builds use Rust 1.98.1 and `cargo test --offline
--manifest-path rust/Cargo.toml --release --lib`. Before/after executable SHA-256 values are
`7c139ec8bd65608a81e73684535721497177ee4f786563580b4d04eda51a7bfe` and
`51c4d9a6cc124ce4e40b62e792b44c17a1dea0ef5529f5002cd892023f19172a`. Compilation and engine checks
ran separately from timing comparisons.

## Explicit lot-query correction (`AUDIT-01-B5`)

The zoning reservation check used a support-footprint search radius before testing full lot
geometry. A validated power-plant asset with a compact imported structure in a 200 m lot reproduced
the failure: a parcel overlapping the remote part of its lot was rejected before index preparation
but accepted afterward. The strengthened regression covers both signs of the 512 m boundary and
retains legal edge contact. It uses normal site derivation and index preparation with isolated road
and building fixtures, replacing unrelated gameplay placement setup.

The check now shares the existing full-lot candidate lookup with placement neighbors. That helper
takes query bounds, live cell size and the optional replaced-building index directly; no new index
or radius cache is added. The indexed search visits the intersected chunks and their candidates,
with existing candidate sorting; it does not scan unrelated buildings. Support-surface queries
retain their smaller radius and exact geometry. All 1,753 release tests pass (52 ignored).

Five alternating, unprofiled release pairs run the existing
`nodes::sim::core::tests::road_plan_scaling::populated_zoning_feasibility_scaling` workload. Four fixed
local residential sites remain while background grows to 100,000 buildings, 100,004 total parcels,
391 remote roads and 600,024 agents. Each case performs 300 warm queries; every result remains legal
and the total local solve count stays one across all background sizes and builds.

| Background buildings | Before warm median µs | After warm median µs |
| ---: | ---: | ---: |
| 0 | 0.683 | 0.671 |
| 1,000 | 0.702 | 0.682 |
| 10,000 | 0.689 | 0.682 |
| 100,000 | 0.686 | 0.674 |

These medians of process medians establish retained locality for cached zoning feasibility. The
separately measured first/revalidation call is 0.05649/0.05487 ms before/after at zero background and
0.01968/0.02009 ms at 100,000. This workload does not time explicit-lot rejection or establish a
general placement speedup; the boundary regression establishes the corrected rejection behavior.

Builds use Rust 1.98.1 and `cargo test --offline --manifest-path rust/Cargo.toml --release --lib`.
Runs use CPU affinity `0,2,4,6,8,10,12,14`, `RAYON_NUM_THREADS=8`, `METRUM_DEBUG=0`, without
competing compilation/tests. Before/after executable SHA-256 values are
`e01d8824fbf3aa3df8c0151bb0e97647c333f3d567a39995096c0a85892b68f9` and
`4a530c6a5d508e409a9a91bd0c797dc4add738b2ef05ccf0d2c87d45c1c2f76b`.

## Redevelopment rerolls a plot (`RENDER-08`)

A parcel carries a `build_generation`, advanced whenever a building is cleared from it, and
`stable_parcel_selection_hash` now writes it between the parcel ID and the key. Spawn asset
selection and colour scheme choice both read it, so demolishing a building lets the plot draw
a different valid asset and a different authored colour instead of deterministically rebuilding
exactly what the player just removed.

The counter is state, not randomness: it is read-only during the parallel candidate sweep, so
selection stays deterministic and Rayon scheduling cannot influence it. Only the per-parcel
clear advances it; `clear_all_parcel_occupancy`, which a world reset uses, must not, or loading
a save would reshuffle an existing city. Each building captures the generation it was placed
under, so a standing building keeps its asset and colour when a neighbour is cleared, and a
level upgrade mutates in place and keeps them too. Both values are saved from
`REDEVELOPMENT_SAVE_VERSION`; older saves read back at generation `0` and reproduce the choices
they were written under.

## Parcel-selection hash cleanup (`AUDIT-01-B6`)

Family and variant selection now call one `stable_parcel_selection_hash` implementation. The
existing hasher still writes the little-endian profile ID, little-endian parcel ID and UTF-8 key,
with `0xff` after each field. The family/hash/string/variant ordering is unchanged. The byte-folding
implementation and ranking tuple are checked against the preceding source; no loops, allocations
or data layouts change, and no new timing claim is made for this cleanup.

Five fixed vectors cover empty keys, full-width IDs, UTF-8 and embedded nulls. They pass against
both old functions before consolidation and against the shared function afterward. The startup
family and within-family variant tests retain their separate assertions while sharing setup.
Their copied hash algorithm, obsolete strip naming and profile-lookup helper with ignored allocator
and graph arguments are removed. Missing spawned parcels now fail the fixture explicitly.

All 1,754 release tests pass (52 ignored).

## Road dependency grid correction (`AUDIT-01-B7`)

Site feasibility cached nearby road records using configurable render-chunk coordinates to read
the fixed 32 m query index. With offset 512 m render chunks, the regression captured no local roads.
The cache could therefore reuse a preview/demand verdict after a local road update when its other
dependencies matched. Committed placement already performs uncached site validation.

Dependency capture now calls the existing fine-query coordinate converter. No new grid, radius or
cache is introduced. Collection remains local: O(C + K log K), for queried chunks C and candidate
record visits K. The regression covers positive/negative road positions, both render layouts,
local span and junction-record replacement, and preservation after remote span replacement.
All 1,755 release tests pass (52 ignored); the new regression fails against the preceding code.

Five alternating release pairs run
`nodes::sim::core::tests::road_plan_scaling::populated_zoning_feasibility_scaling`, with four fixed
local residential sites and 0/1,000/10,000/100,000 background buildings. At the largest size there
are 100,004 parcels, 391 remote roads and 600,024 agents. Each case performs 300 warm queries;
verdicts remain legal and the local solve count remains one at every size in both builds.

| Background buildings | Before warm median µs | After warm median µs |
| ---: | ---: | ---: |
| 0 | 0.682 | 0.677 |
| 1,000 | 0.704 | 0.698 |
| 10,000 | 0.680 | 0.674 |
| 100,000 | 0.678 | 0.681 |

The first/revalidation median is 0.049995/0.050701 ms before/after with no background and
0.020004/0.025032 ms with 100,000 background buildings. Correct local record checks add a few
microseconds to revalidation; warm queries retain locality. These measurements cover cached
feasibility, not complete placement or arbitrary road-edit latency.

Builds use Rust 1.98.1 and `cargo test --offline --manifest-path rust/Cargo.toml --release --lib`.
Matched runs use `RAYON_NUM_THREADS=8`, `METRUM_DEBUG=0`, CPU affinity `0,2,4,6,8,10,12,14`, and
no competing compilation/tests. Executable SHA-256 values are
`69080b7e81319429aec298641bef2a4c60f5ab0e43544bd68ef5f0d6c697f3e2` before and
`c29c1f793a1914aba3c6abb10029c13d20d567f0c939f80292cdce2935e7c2e6` after.

## City-scale spawn and admission cost (`ALLOC-02`, `ALLOC-03`)

Found 2026-10-03 while sizing the 1M `ECON-13` `PopulatedCity` build (`economy.md`); both done the
same day, and the arrival-border follow-up `ALLOC-04` with them.
Building spawns and household admission each cost time proportional to the whole city, per
building or per household, so both grow quadratically. Both paths are the game's own: hourly
demand spawns use the same batch executor, and hourly admission the same candidate pick.

Measurement: temporary timers (not committed) around each phase of `PopulatedCity::build` and each
sub-step of a spawn and an admission, release build, default Rayon workers, one run per size. Per
call means total time divided by calls:

| Step | 10k | 30k | 100k (phase total) | Per call, 10k → 30k |
| --- | ---: | ---: | ---: | --- |
| Spawn batch (`execute_demand_building_actions`) | 1.7 s | 8.6 s | 175 s | |
| — `resolve_slot` overlap check | 0.42 s | 3.15 s | | 57 → 154 µs, linear |
| — `validate_neighbor_site_height` | 0.42 s | 3.15 s | | 57 → 154 µs, linear |
| — support height solve | 0.74 s | 2.03 s | | 100 → 99 µs, constant |
| Admission (`admit_households_from_demand`) | 1.5 s | 8.2 s | ~132 s | |
| — candidate pick | 0.71 s | 5.23 s | | 140 → 349 µs, linear |
| — border-to-home route query | 0.82 s | 2.95 s | | 146 → 193 µs, mild |

At 1M (about 740,000 buildings and 500,000 households) this projects to about 5 hours of spawning
and 3.5 hours of admission.

**`ALLOC-02`: batch spawns scan every building.** Placing a building sets `dirty_index`. While it
is set, `lot_candidate_indices_for_bounds` returns every building site instead of the 512 m
chunk candidates. So after the first spawn of a batch, every later spawn's overlap and neighbour
height checks visit all N sites. `execute_single_demand_spawn_action` already keeps the index
clean with `index_appended_building` (O(1) per building); `execute_demand_building_actions` does
not, and rebuilds the index once after the batch. Fix: append each placed building to the index
inside the batch loop, falling back to the rebuild only when the batch also despawned or changed
levels. The appended `vacancy_index` order must equal the rebuild order, because admission picks
homes by that order. Exit: identical city records at 10k and 100k, and spawn cost per building
independent of city size. Expected 1M spawn time: about 1.5 minutes.

Done 2026-10-03. Each successful batch spawn calls `index_appended_building`. Before a spawn, a
stale index (left by despawns or level changes earlier in the batch) is rebuilt once, so no spawn
falls back to the full scan. The rebuild after the batch stays, even when appends kept the index
clean: claims since the last rebuild swap-remove vacancies out of building order, and admission
breaks ties by vacancy position (`ALLOC-03`), so dropping it would change which homes households
get. It costs one O(N) pass per batch, not per spawn. Verification: `PopulatedCity::build` records
identical with and without the fix at 10k and 100k, treasury included. Matched release runs,
default workers, temporary timers:

| 100k build | Before | After |
| --- | ---: | ---: |
| Spawn batch (`fill.execute`) | 129.2 s | 9.7 s |
| — `resolve_slot` overlap check, per building | | 5.3 µs |
| — `validate_neighbor_site_height`, per building | | 4.7 µs |
| — support height solve, per building | | 106 µs |
| Whole build | 505.5 s | 382.9 s |

The spawn batch is now about 128 µs per building, mostly the height solve, which does not grow
with the city: about 1.6 minutes at 1M. The unfixed 175 s in the table above came from an
earlier, slower run of the same code.

**`ALLOC-03`: admission scans every vacancy per household.**
`next_household_admission_candidate_for_household` walks the whole residential `vacancy_index`
for each household and takes the smallest `(worker_rank, household_size, vacancy_index
position)`. An index that reproduces this exactly is awkward for two reasons:

- the position changes whenever `claim_vacancy` swap-removes a full building;
- with `prefer_worker_capable`, the worker rank hashes the incoming household's id, so the order
  between buildings changes for every household.

Decision (2026-10-03): keep the current rule and find the same home through an ordered index
kept in step with every `vacancy_index` swap-remove, so admission results and city records stay
identical. Changing the rule to an order that indexes directly (for example building index) was
rejected because it would change every recorded city. If the worker-rank case cannot be indexed
exactly, it may keep a narrower scan, with its bound stated here.

Exit: candidate pick cost independent of the vacancy count, with identical city records at 10k
and 100k.

Done 2026-10-03. `AdmissionOrder` (`allocator/admission_order.rs`) groups residential vacancy
positions by the household size admission offers there, each group a `BTreeSet` ordered by
position. One helper, `admission_size`, defines the offered size for both the index and the old
scan. The index changes with every residential vacancy push, swap-remove and occupancy change
(O(log V) each), is rebuilt with `rebuild_zone_index`, by the removal queue's kept-index repair
and after an asset-registry reload (O(V log V)), and is cleared with the allocator. While
`dirty_index` is set, the vacancy list may
name moved buildings, so the pick falls back to the scan. Admission runs after the spawn batch and
`maintain` have rebuilt the index, so the hourly path does not hit the fallback.

Pick cost:

- Without the worker preference, the pick is the first entry of the smallest non-empty group:
  O(log V).
- With the worker preference, every household of two or more has an adult, so a group's first
  position is always rank 0. A single is a lone elder one time in five, so the size-1 group is
  walked from its start: 1.25 checks on average, and k checks with probability 5^-(k-1). It walks
  the whole group only when every single there hashes to an elder for that household id.

Verification:

- `test_admission_order_matches_vacancy_scan` compares the pick with the scan after each of 2,000
  mixed operations (claims, releases, desertions, appends, rebuilds), in both preference modes.
  The test fails if the claim hook is removed.
- `PopulatedCity::build` records are identical at 10k and 100k, treasury included.

Release runs, default workers, temporary timers:

| Admission | Before | After |
| --- | ---: | ---: |
| Candidate pick, 10k (5,618 households) | 0.71 s | < 0.01 s |
| Candidate pick, 100k (56,483 households) | about 98 s (132 s admission minus route query) | < 0.01 s |
| `admit_households` phase, 100k | 182.7 s | 81.8 s |
| Whole 100k build (with `ALLOC-02`) | 505.5 s | 285.3 s |

The remaining 48 s of the 100k phase were the two admission hours (`ECON-15`, since fixed).

**`ALLOC-04`: arrival border per household.** Found 2026-10-03 while closing `ALLOC-03`, done the
same day. `household_arrival_border_node` scanned every graph node for border nodes, then ran a car
route query from each border node to the household's home and kept the fastest (ties to the lowest
node id). The route queries grew with the city, about 4× per 10× city, which projected to about 20
minutes at 1M.

Now each admission batch scans for car-connected border nodes once and computes each border's car
costs to every node with `CchGraph::costs_from_each`: one upward search and one pass down the
hierarchy per border (see [`entrance_and_exit.md`](entrance_and_exit.md#flow-field-and-cch-precedence)).
The table is built at the batch's first household, so a batch that admits nobody costs nothing.
Each household then reads its two detach nodes' network times from the table, O(borders), and adds
the unchanged frontage and access terms. The comparison and tie rule are unchanged.

The table's costs cover the same hierarchy paths, turn checks and reachability as the old queries,
but sum in a different order. Two borders whose route times differ only by float rounding could
therefore swap. The test city has one border, so its records cannot change this way, and they are
identical.

Verification: matched release runs of the HEAD and changed trees, default workers, with temporary
timers (since removed) around the arrival step. Records were identical at 10k and 100k, treasury
included:

| Arrival step | Before | After |
| --- | ---: | ---: |
| 10k, 5,618 households | 0.82 s, 146 µs each | 0.005 s, 0.94 µs each |
| 100k, 56,579 households | 33.6 s, 594 µs each | 0.15 s, 2.7 µs each |
| One batch's border table, 100k (2,211 nodes, 40,070 arcs) | | about 2 ms |
| Whole 100k build | 280.8 s | 247.3 s |

The table lookup is about 0.9 µs per household at both sizes. What remains grows with the
hierarchy arc count, at one table per batch: 4 batches at 10k and about 50 at 100k, most of them
small warm-up demand ticks. At 1M that projects to tens of milliseconds per batch and a few seconds
over the build.

## Known Limitations And Follow-Up

The current allocator foundation is usable and directionally correct for a road-frontage city
builder, but several parts still need cleanup or hardening before the allocator should be treated as
fully mature.

Current follow-up limitations:

- Building and terrain frame publication are not one atomic renderer transaction. Geometry
  regressions do not establish that every transient construction/publication artifact is fixed;
  visual hardening remains tracked under `EARTH-02`.
- `edge_occupancy` is currently only a fast leading-column pre-check. Final overlap safety still
  depends on the occupied-footprint test rather than on full frontage-span reservation.
- The runtime legality path is now profile-based and footprint-wide. The remaining broad
  `zone_type` field on `Building` is an intentional derived hot-path cache, not a second
  authoritative legality source.
- Stale-building cleanup now uses footprint-wide profile compatibility plus deterministic rezoning
  grace, but some other attachment-invalidity paths still collapse directly into removal rather than
  through a richer reattachment or redevelopment flow.
- Temporary road deletion and rebuild currently collapse into ordinary attachment invalidation. This
  is intentionally deferred to later allocator hardening work: frontage attachment should eventually
  get its own short deterministic reattachment grace so buildings are not demolished unnecessarily
  during intentional road rebuilds.
- The current full frontage scan order is acceptable for the baseline demand-owned spawn batches,
  but it should not become the permanent large-city private-development allocator once
  demand-driven growth scales further.

Recommended interpretation:

- keep the frontage-attached allocator model
- treat these items as hardening and ownership cleanup work, not as a reason to replace the whole
  allocator concept

## Ownership Boundaries

Recommended ownership split:

- [`zoning.md`](zoning.md): parcel legality, parcel geometry, and parcel occupancy helpers
- road/network systems: authoritative road-edge geometry, edge existence, and
  `no_building_spawn` policy
- [`asset_editor.md`](asset_editor.md): asset-authored footprint dimensions, baseline `zone_type`,
  `density`, anchors, and tags
- `BuildingAllocator`: build-site discovery, frontage attachment, fit checks, placement, removal,
  indices, and derived entrance-cache rebuild ownership
- [`demand.md`](demand.md): growth pressure, site scoring, and spawn-despawn-upgrade
  decisions
- [`entrance_and_exit.md`](entrance_and_exit.md): exact meaning and runtime use of the derived
  entrance cache
- [`economy.md`](economy.md): post-placement building economy behavior
