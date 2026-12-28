# Zoning

This document owns what is left under the name zoning: the zone families, the zone profiles and
the road flag that closes a road to buildings. Zoned land itself (painted land, free and built
parcels, growth, the road take) is the parcel system's: [`parcels.md`](parcels.md) is its
contract.

The road-aligned rectangle parcels and the road-generated zoning cells that this document
described until 2026-12-17 were removed by `PARCEL-12` ([`parcels.md`](parcels.md) section 22).
Their contract and build records are kept as history in
[`archive/zoning_cells_2026-12-17.md`](archive/zoning_cells_2026-12-17.md); nothing in it
describes the running game.

## Authority

- The parcel book (`rust/sim/src/simulation/parcels/`) is the authority for zoned land and for where
  a private building may grow.
- The zoning module (`rust/sim/src/simulation/zoning/`) owns the zone profile registry
  (`profiles.rs`, `profiles/`) and the broad land-use families (`zone_type.rs`), and nothing
  else: no land, no ids, no save table.
- `WorldConfig::zone_cell_m` (10 m by default) is a unit of measure: an asset's
  `lot_width_cells` and `lot_depth_cells` are counted in it. There is no cell lattice in the
  world; a parcel is a polygon.

## Zone families

`ZoneType` is the broad family a profile belongs to: `None`, `Residential`, `Commercial`,
`Industrial`, and the reserved `Office` and `Mixed`, which no shipped profile uses. Systems that
only need the family (demand, the economy's building classes, the overlay's colours) read it
through the registry.

## Zone profiles

A zone profile is what the player paints: a family, a density (`low`, `medium`, `high`), the
asset tags a building needs to be legal on it, and its display data (name, sort order, colour,
icon, tooltip).

- Authored in [`zoning/profiles.toml`](../zoning/profiles.toml), nine profiles: three densities
  each of housing, commercial and industrial. The file is compiled into the library
  (`include_str!`, `TOOLS-15`), so a shipped game needs no file.
- `load_builtin_profile_registry()` validates the authored profiles and assigns each a dense
  `u16` runtime id in a deterministic order; id `0` is reserved for unzoned land, and more than
  65,535 profiles are refused. The registry is immutable and shared.
- `ZoningProfileRegistry` answers by runtime id or authored id (`profile_by_runtime_id`,
  `profile_by_id`), gives the family and density of an id, the default id of a family and
  density, whether an asset is legal for a profile (`asset_is_legal`: family, density and tags),
  and the overlay's colour table (`style_lut_rgba8`, entry 0 transparent). Every lookup is O(1)
  or O(profiles).
- Godot reads the profiles through `get_zone_profiles()` and the profiles the registered packs
  can build on through `get_stocked_zone_profile_ids()` (`TOOLS-32`); a pack load is the only
  refresh of the latter.

How a profile becomes parcels and buildings (the building rectangle a profile needs, the lot
sizes, growth) is [`parcels.md`](parcels.md) section 5.

## Road no-build flag

`Edge::no_building_spawn` closes a road to buildings.

- Default `false`. Saved on `network_edges`; a split copies it to both children.
- Road types (`ROAD-101`): a type's `zoning` flag is `!no_building_spawn`; a stroke takes its
  type's flag and Road Properties' type change applies it. The speed never sets it; 80 km/h
  (`HIGH_SPEED_ROAD_THRESHOLD_MS`) is only the road builder's suggestion for a new type. Type
  matching ignores the flag, so the Road Properties checkbox stays a per-road override.
- **A building stands on a side of a road that has a sidewalk (`ROAD-109`).** One rule, no
  per-kind exceptions. `Edge::zones_side(side)` is the predicate: `!no_building_spawn` and the
  side walked (`Edge::walked_on_side`); `RegionGraph::takes_buildings(edge, side)` adds "fronts
  the ground". Both O(1). The parcel system reads the same predicates for what makes a road side
  a street ([`parcels.md`](parcels.md) section 3); the Zoning checkbox is disabled while no side
  has a sidewalk.
- **Placed buildings.** Service buildings, mines, farms and every other explicit site take the
  nearest frontage and are refused there on a side without a sidewalk
  (`ExplicitServicePlacementRejection::NoSidewalk`), in preview and commit alike. So is one whose
  walls would stand on a road or whose driveway would open into a junction
  (`validate_site_at_roads`), with the reason beside the price. A road with
  the flag set is skipped in that search.
- **Removing a sidewalk.** A road-type change or an in-place edit that would take a sidewalk
  from a side with a building's door is refused (`sidewalk_under_door`, "A building's door is on
  this sidewalk: remove the building first"), a zoning-off change included; an undo that would
  do the same is refused and stays on the stack.
- **Setting the flag** runs allocator maintenance at once and removes the buildings facing the
  newly closed road; a road type with zoning off applied in Road Properties counts them first
  and asks before it applies. What the road take does with built parcels and what its undo
  gives back is [`parcels.md`](parcels.md) (`PARCEL-10`).
- **Overlay.** The zoning overlay draws guide lines along roads with the flag
  (`try_get_no_building_spawn_lines`); a side without a sidewalk shows no line yet (`ROAD-110`).
- Test builds check the sidewalk rule at every entrance rebuild (`check_doors_are_walked`).
