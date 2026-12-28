// SPDX-License-Identifier: GPL-3.0-or-later

//! The parcel system's tables (`PARCEL-08`, `PARCEL-09`, `docs/parcels.md` sections 19.6 and
//! 20.2): the frontage lines, the built parcels with the rectangles that placed their buildings,
//! the blocks' release counts, the next line and built ids, and supply's owner slots of free
//! land. Everything else of the parcel book (the block store, the zoning, the free parcels, the
//! zoned-land raster, taken land) is derived and made again at a load (section 19.3, "a load").
//! Format 136 (round F2) saves the lines in place of format 135's paint chunks.
//!
//! **Row order.** Every table is written by ascending key: lines by id, built
//! parcels by id (ascending id is the order of building, section 15 row 15), blocks by key as the
//! book holds it, owner slots by slot. So the same book saves the same bytes.
//!
//! **Bit columns.** A block key and a free parcel key are any 64 bits, a free key with its top
//! bit set: they are written as their bits (`as i64`) and read back as `u64`, as the yard tables
//! write their land ids.
//!
//! **What the load trusts.** Nothing: a line of fewer than two points, a segment of no length, a
//! value above 10 or retired (8 and 9, `PARCEL-82`), a line id of zero or at or above the line
//! counter, a point off the world, a polygon of fewer than three vertices or not
//! counter-clockwise or outside the world, a land use or rectangle out of range, an id at or
//! above the counter, a slot at or above the slot count, a key held by two slots, a building on a
//! free key or on a built parcel the save does not hold, two buildings on one built parcel, a
//! built parcel the loaded roads put in no block or that overlaps one put back before it and
//! cannot give the shared land up, a
//! building on a built parcel with no rectangle, a building on land of the retired zoning lots
//! (decision D5 of `PARCEL-12`): each refuses the load with its reason. The running game writes
//! none of these. A built parcel no building stands on is
//! dropped (logged on the save channel): it names nothing. **One repair** (`PARCEL-102`): a built
//! parcel that overlaps earlier ones gives them the shared land when it keeps its frontage and its
//! building's rectangle without it (`ParcelBook::restore_saved`; logged on the save channel, the
//! same at every load): a cut's fault had written such a city.
//!
//! **A pack changed under the save** (`BUILD-08`, `docs/parcels.md` section 19.24): a building
//! on a built parcel whose asset is gone, or no longer gives the lot it was placed with, is no
//! bad row. It takes the missing-asset path a cell lot's building takes: it loads broken (the
//! buildings' reader), stands on its saved rectangle with its saved lot as the need, and the
//! day's cleanup clears it and releases its parcel, so the load needs nothing of the asset.

use super::{SaveLoadError, SaveLoadResult, i64_to_u32, i64_to_u64, u64_to_i64};
use crate::assets::AssetRegistry;
use crate::simulation::buildings::allocator::{
    BuildingAllocator, LandId, LandKind, generated_plot_stands, placed_need,
};
use crate::simulation::economy::demand::SavedParcelOwners;
use crate::simulation::parcels::blocks::WorldFrame;
use crate::simulation::parcels::book::{BuiltLeftOut, BuiltRecord, ParcelBook, SavedBuilt};
use crate::simulation::parcels::frontage::{FrontageLine, FrontageLines, LineError, LineValue};
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::paint::TEXEL_MM;
use crate::simulation::parcels::place::SavedSite;
use crate::simulation::parcels::plot::PlotChoice;
use crate::simulation::parcels::types::Point;
use godot::prelude::Vector2;
use rusqlite::{Connection, Transaction, params};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
#[cfg(test)]
pub(crate) mod tests;

// A rectangle's bytes: the block's origin, the anchor and the direction (two `i64` each), then
// `along` and `across`, little-endian; then one byte, the plot choice of a building on a
// generated plot (`PlotChoice::byte`: a house's plot form, `0 ..= 15`, the drive side in bit 0,
// the walk's form in bit 1, the front gap's steps in bits 2 and 3; a shop's 0) or `NO_DRIVE` for
// an authored site (format 137, `PARCEL-13` rounds P13c, P13e2 and P13s; round P13s gave the
// byte's free values their meaning, so a byte of round P13c, 0 or 1, reads as that drive side
// with the own walk at 6 m and no format step was needed).
const SITE_BYTES: usize = 8 * 8 + 1;
const NO_DRIVE: u8 = 0xFF;
// Bounds a loaded rectangle must keep, so its pose's integer steps cannot overflow: frame
// coordinates stay under `2^44` (`parcels/rect.rs`) and a direction is an edge of a block.
const SITE_FRAME_LIMIT: u64 = 1 << 44;
const SITE_DIR_LIMIT: u64 = 1 << 31;

/// What a save holds of the parcel system, read and checked row by row, before a load puts it in
/// the book ([`restore`]).
pub struct SavedParcels {
    /// The frontage lines along the streets.
    pub lines: FrontageLines,
    /// The parcels with a building on them.
    pub built: Vec<SavedBuilt>,
    /// The id the next built parcel takes.
    pub next_built_id: u64,
    /// How often each block's land was given back, by block key.
    pub releases: BTreeMap<u64, u32>,
    /// Supply's owner slots of free land, put back in the loaded demand.
    pub owners: SavedParcelOwners,
    /// The plot choice of each built parcel's building on a generated plot (a house's plot form,
    /// a shop's 0), by built id, given to its building by [`attach_buildings`].
    pub(super) drives: BTreeMap<u64, PlotChoice>,
}

/// Writes the parcel tables of `book` and supply's `owners`. `O(L p + n v + R + S)` for the `L`
/// lines of `p` points, the `n` built parcels of `v` vertices, the `R` blocks with releases and
/// the `S` held slots: nothing grows with the city but the lines, the built parcels and the
/// slots of the free parcels zoned land holds. The book must not be in a job.
///
/// Each built parcel's rectangle carries its building's plot choice (`allocator`), so a road
/// edit after the load moves no standing drive, walk or front gap (`docs/parcels.md` section
/// 21.3, "Saved").
pub fn save(
    tx: &Transaction<'_>,
    book: &ParcelBook,
    owners: &SavedParcelOwners,
    allocator: &BuildingAllocator,
) -> SaveLoadResult<()> {
    let lines = book.lines();
    let mut line_stmt =
        tx.prepare("INSERT INTO parcel_lines(line_id, value, points) VALUES (?1, ?2, ?3)")?;
    for line in lines.iter() {
        line_stmt.execute(params![
            u64_to_i64(line.id)?,
            i64::from(line.value.code()),
            pack_polygon(&line.points)
        ])?;
    }
    let built = book.built();
    let mut built_stmt = tx.prepare(
        "INSERT INTO parcel_built(parcel_id, polygon, land_use, build_generation, site) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (id, record) in built.iter() {
        built_stmt.execute(params![
            u64_to_i64(id)?,
            pack_polygon(&record.polygon),
            i64::from(record.land_use.id()),
            i64::from(record.build_generation),
            built.site(id).map(|site| pack_site(site, drive_of(allocator, id))),
        ])?;
    }
    let mut block_stmt =
        tx.prepare("INSERT INTO parcel_blocks(block_key, releases) VALUES (?1, ?2)")?;
    for (key, count) in built.release_counts() {
        block_stmt.execute(params![key as i64, i64::from(count)])?;
    }
    tx.execute(
        "INSERT INTO parcel_state(singleton, next_built_id, next_line_id, owner_slots) VALUES (1, ?1, ?2, ?3)",
        params![
            u64_to_i64(built.next_id())?,
            u64_to_i64(lines.next_id())?,
            super::usize_to_i64(owners.len)?
        ],
    )?;
    let mut owner_stmt = tx.prepare(
        "INSERT INTO parcel_supply_owners(slot, free_key, land_use) VALUES (?1, ?2, ?3)",
    )?;
    for &(slot, key, land_use) in &owners.held {
        owner_stmt.execute(params![
            super::usize_to_i64(slot)?,
            key as i64,
            i64::from(land_use.id())
        ])?;
    }
    Ok(())
}

/// Reads and checks the parcel tables for the world `world` (module documentation). `O(L (p +
/// log L) + n v + R log R + S log S)`.
pub fn load(conn: &Connection, world: &WorldFrame) -> SaveLoadResult<SavedParcels> {
    let (next_built_id, next_line_id, owner_slots): (i64, i64, i64) = conn.query_row(
        "SELECT next_built_id, next_line_id, owner_slots FROM parcel_state WHERE singleton = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let next_built_id = i64_to_u64(next_built_id)?;
    if next_built_id > LandId::BUILT_BIT {
        return Err(SaveLoadError::custom("built parcel counter out of range"));
    }
    let next_line_id = i64_to_u64(next_line_id)?;
    if next_line_id == 0 {
        return Err(SaveLoadError::custom("frontage line counter out of range"));
    }
    let lines = load_lines(conn, world, next_line_id)?;
    let (built, drives) = load_built(conn, world, next_built_id)?;
    let releases = load_releases(conn)?;
    let owners = load_owners(conn, owner_slots, world)?;
    Ok(SavedParcels {
        lines,
        built,
        next_built_id,
        releases,
        owners,
        drives,
    })
}

// The frontage lines by ascending id (section 20.2): each id below the counter and above zero,
// its value a line value (0 to 10), its points two or more on the world with no segment of no
// length, put back under its id. `O(L (p + log L))`.
fn load_lines(
    conn: &Connection,
    world: &WorldFrame,
    next_line_id: u64,
) -> SaveLoadResult<FrontageLines> {
    let mut lines = FrontageLines::with_counter(*world, next_line_id);
    let mut stmt =
        conn.prepare("SELECT line_id, value, points FROM parcel_lines ORDER BY line_id")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let bad = |why: &str| SaveLoadError::custom(format!("frontage line {id} {why}"));
        let id = u64::try_from(id)
            .ok()
            .filter(|&id| id > 0 && id < next_line_id)
            .ok_or_else(|| bad("is not below the line counter"))?;
        let value = u8::try_from(row.get::<_, i64>(1)?)
            .ok()
            .and_then(LineValue::from_code)
            .ok_or_else(|| bad("has no line value (0 to 7, 10)"))?;
        let points = unpack_points(&row.get::<_, Vec<u8>>(2)?)
            .ok_or_else(|| bad("has no points"))?;
        let line = FrontageLine {
            id,
            value,
            points,
            depth: None,
        };
        lines.restore(line).map_err(|e| {
            bad(match e {
                LineError::TooFewPoints => "has fewer than two points",
                LineError::EmptySegment => "has a segment of no length",
                LineError::OffWorld => "has a point off the world",
                LineError::BadDepth => "has a depth of zero or less",
                LineError::IdNotFree => "is not below the line counter",
            })
        })?;
    }
    Ok(lines)
}

// The built parcels by ascending id, each below the counter, with its polygon, land use,
// generation and rectangle, and the plot choices of the generated plots. `O(n v)`.
#[allow(clippy::type_complexity)]
fn load_built(
    conn: &Connection,
    world: &WorldFrame,
    next_built_id: u64,
) -> SaveLoadResult<(Vec<SavedBuilt>, BTreeMap<u64, PlotChoice>)> {
    let mut stmt = conn.prepare(
        "SELECT parcel_id, polygon, land_use, build_generation, site FROM parcel_built ORDER BY parcel_id",
    )?;
    let mut rows = stmt.query([])?;
    let mut built = Vec::new();
    let mut drives = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let bad = |why: &str| SaveLoadError::custom(format!("built parcel {id} {why}"));
        let id = u64::try_from(id)
            .ok()
            .filter(|&id| id < next_built_id)
            .ok_or_else(|| bad("is not below the built parcel counter"))?;
        let polygon = unpack_polygon(&row.get::<_, Vec<u8>>(1)?)
            .filter(|polygon| polygon_fits(polygon, world))
            .ok_or_else(|| bad("has no counter-clockwise polygon on the world"))?;
        let land_use = u8::try_from(row.get::<_, i64>(2)?)
            .ok()
            .and_then(LandUse::from_id)
            .ok_or_else(|| bad("has no land use"))?;
        let build_generation = i64_to_u32(row.get(3)?)?;
        let site = match row.get::<_, Option<Vec<u8>>>(4)? {
            Some(bytes) => {
                let (site, drive) = unpack_site(&bytes, world)
                    .ok_or_else(|| bad("has a rectangle out of range"))?;
                if let Some(drive) = drive {
                    drives.insert(id, drive);
                }
                Some(site)
            }
            None => None,
        };
        built.push(SavedBuilt {
            id,
            record: BuiltRecord {
                polygon,
                land_use,
                build_generation,
            },
            site,
        });
    }
    Ok((built, drives))
}

// The blocks' release counts, each above zero. `O(R log R)`.
fn load_releases(conn: &Connection) -> SaveLoadResult<BTreeMap<u64, u32>> {
    let mut stmt =
        conn.prepare("SELECT block_key, releases FROM parcel_blocks ORDER BY block_key")?;
    let mut rows = stmt.query([])?;
    let mut releases = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let key = row.get::<_, i64>(0)? as u64;
        let count = i64_to_u32(row.get(1)?)?;
        if count == 0 {
            return Err(SaveLoadError::custom(format!(
                "block {key:#x} holds a release count of zero"
            )));
        }
        releases.insert(key, count);
    }
    Ok(releases)
}

// Supply's owner slots: each below the count, each key a free parcel key held once, each land use
// known. The count is at most one slot a 2 m texel of the world (a free parcel holds land), so a
// damaged count cannot ask for more memory than the world's land could need. `O(S log S)`.
fn load_owners(
    conn: &Connection,
    owner_slots: i64,
    world: &WorldFrame,
) -> SaveLoadResult<SavedParcelOwners> {
    let texels = ((world.far[0] - world.origin[0]) / TEXEL_MM)
        .saturating_mul((world.far[1] - world.origin[1]) / TEXEL_MM);
    let len = usize::try_from(owner_slots)
        .ok()
        .filter(|_| owner_slots <= texels)
        .ok_or_else(|| SaveLoadError::custom("supply owner slot count out of range"))?;
    let mut stmt =
        conn.prepare("SELECT slot, free_key, land_use FROM parcel_supply_owners ORDER BY slot")?;
    let mut rows = stmt.query([])?;
    let mut held = Vec::new();
    let mut keys = BTreeSet::new();
    while let Some(row) = rows.next()? {
        let slot: i64 = row.get(0)?;
        let bad = |why: &str| SaveLoadError::custom(format!("supply owner slot {slot} {why}"));
        let slot = usize::try_from(slot)
            .ok()
            .filter(|&slot| slot < len)
            .ok_or_else(|| bad("is not below the slot count"))?;
        let key = row.get::<_, i64>(1)? as u64;
        if !matches!(LandId::from_raw(key).kind(), LandKind::Free(_)) || !keys.insert(key) {
            return Err(bad("names no free parcel key of its own"));
        }
        let land_use = u8::try_from(row.get::<_, i64>(2)?)
            .ok()
            .and_then(LandUse::from_id)
            .ok_or_else(|| bad("has no land use"))?;
        held.push((slot, key, land_use));
    }
    Ok(SavedParcelOwners { len, held })
}

/// Refuses a building whose saved land is in the retired zoning lots' range: non-zero and below
/// [`LandId::BUILT_BIT`] (`PARCEL-12` round Z3a, decision D5). No game of format 138 writes one,
/// and no system answers for such land, so it is refused by name rather than read as no land.
/// Called right after the buildings are read. `O(B)`.
pub(super) fn refuse_retired_lot_land(allocator: &BuildingAllocator) -> SaveLoadResult<()> {
    for (index, building) in allocator.buildings.iter().enumerate() {
        let raw = building.parcel_id.raw();
        if raw != 0 && raw < LandId::BUILT_BIT {
            return Err(SaveLoadError::custom(format!(
                "building {index} stands on the retired zoning lot {raw}"
            )));
        }
    }
    Ok(())
}

/// Puts the saved lines and built parcels into `book`, a book just made from the loaded roads,
/// after checking them against `allocator`'s buildings (module documentation); a bad one refuses
/// the load. A built parcel over an earlier one is trimmed to what its building needs, read from
/// `registry` and the plot choices `drives`. `O(B + n log n)` and the book's [`ParcelBook::restore_saved`].
pub(crate) fn restore(
    book: &mut ParcelBook,
    saved: SavedParcels,
    allocator: &BuildingAllocator,
    registry: &AssetRegistry,
    drives: &BTreeMap<u64, PlotChoice>,
) -> SaveLoadResult<()> {
    let SavedParcels {
        lines,
        built,
        next_built_id,
        releases,
        owners: _,
        drives: _,
    } = saved;
    // the built parcel each building stands on
    let mut named: BTreeMap<u64, usize> = BTreeMap::new();
    for (index, building) in allocator.buildings.iter().enumerate() {
        match building.parcel_id.kind() {
            LandKind::Built(id) => {
                if named.insert(id, index).is_some() {
                    return Err(SaveLoadError::custom(format!(
                        "two buildings stand on built parcel {id}"
                    )));
                }
            }
            LandKind::Free(key) => {
                return Err(SaveLoadError::custom(format!(
                    "building {index} names the free parcel {key:#x}"
                )));
            }
            LandKind::None => {}
        }
    }
    let held: BTreeSet<u64> = built.iter().map(|saved| saved.id).collect();
    if let Some((id, index)) = named.iter().find(|(id, _)| !held.contains(id)) {
        return Err(SaveLoadError::custom(format!(
            "building {index} stands on built parcel {id}, which the save does not hold"
        )));
    }
    let mut orphans = 0usize;
    let mut kept = Vec::with_capacity(built.len());
    for saved in built {
        let Some(&index) = named.get(&saved.id) else {
            orphans += 1;
            continue;
        };
        if saved.site.is_none() {
            return Err(SaveLoadError::custom(format!(
                "built parcel {} of building {index} has no rectangle",
                saved.id
            )));
        }
        kept.push(saved);
    }
    if orphans > 0 {
        crate::debug_log!(
            "save",
            "parcel_load dropped_built_without_building={orphans}"
        );
    }
    // the need a trimmed built parcel must still hold: its building's, with its saved plot choice
    // (which `attach_buildings` gives the building only after this)
    let need_of = |id: u64| {
        let mut building = allocator.buildings[*named.get(&id)?].clone();
        building.plot_choice = drives.get(&id).copied();
        Some(placed_need(&building, registry))
    };
    let left_out = book.restore_saved(lines, kept, next_built_id, releases, &need_of);
    match left_out.first() {
        None => Ok(()),
        Some((id, BuiltLeftOut::NoBlock)) => Err(SaveLoadError::custom(format!(
            "built parcel {id} lies in no block of the loaded roads"
        ))),
        Some((id, BuiltLeftOut::Overlaps(other))) => Err(SaveLoadError::custom(format!(
            "built parcel {id} overlaps built parcel {other}"
        ))),
    }
}

/// Gives every building on a built parcel the pose its saved rectangle makes (section 18.1: the
/// rectangle's integers, then one conversion to floats, as the placement made it) and indexes it
/// by its built id (`BuildingAllocator::parcel_buildings`, with its land in `parcel_lands`, round
/// YD2). Call after [`restore`] and before the
/// derived transforms, which keep a built parcel's pose. `O(B log n)`.
///
/// A building on a generated plot takes its saved plot choice first (`drives`, rebuild path 2 of
/// `docs/parcels.md` section 21.2): its pose is its layout's on the saved rectangle and its site
/// its asset's generated site. Where its asset's recipe no longer serves it, or its resized
/// recipe rectangle leaves its built parcel (the exact `inside_land` test), the building takes
/// the missing-asset path (`BUILD-08`): it loads broken on its saved lot and the day's cleanup
/// clears it.
pub(super) fn attach_buildings(
    allocator: &mut BuildingAllocator,
    book: &ParcelBook,
    registry: &AssetRegistry,
    drives: &BTreeMap<u64, PlotChoice>,
) -> SaveLoadResult<()> {
    allocator.parcel_buildings.clear();
    allocator.parcel_lands.clear();
    for index in 0..allocator.buildings.len() {
        let LandKind::Built(id) = allocator.buildings[index].parcel_id.kind() else {
            continue;
        };
        let Some(site) = book.built().site(id) else {
            return Err(SaveLoadError::custom(format!(
                "building {index} on built parcel {id} has no rectangle to stand on"
            )));
        };
        let drive = drives.get(&id).copied();
        allocator.buildings[index].plot_choice = drive;
        if drive.is_some()
            && !generated_plot_stands(&allocator.buildings[index], book, id, registry)
        {
            let building = &mut allocator.buildings[index];
            building.plot_choice = None;
            building.broken = true;
        }
        let need = placed_need(&allocator.buildings[index], registry);
        let pose = site.pose(&need).to_engine();
        let building = &mut allocator.buildings[index];
        building.center_x = pose.center_x;
        building.center_y = pose.center_y;
        building.facing_dir = Vector2::new(pose.facing_dir[0], pose.facing_dir[1]);
        let handle = allocator.building_handles.handle(index);
        let land = book.built().get(id).map_or(&[][..], |record| &record.polygon[..]);
        allocator.index_built_land(id, handle, land);
    }
    Ok(())
}

// The polygon's (or a line's) points as little-endian `i64` pairs, world millimetres.
fn pack_polygon(polygon: &[Point]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(polygon.len() * 16);
    for p in polygon {
        bytes.extend_from_slice(&p[0].to_le_bytes());
        bytes.extend_from_slice(&p[1].to_le_bytes());
    }
    bytes
}

fn unpack_polygon(bytes: &[u8]) -> Option<Vec<Point>> {
    if bytes.len() < 3 * 16 {
        return None;
    }
    unpack_points(bytes)
}

// Little-endian `i64` pairs (a polygon's or a line's points); `None` for a length that is not
// whole pairs.
fn unpack_points(bytes: &[u8]) -> Option<Vec<Point>> {
    if !bytes.len().is_multiple_of(16) {
        return None;
    }
    let words: Vec<i64> = (bytes.as_chunks::<8>().0.iter())
        .map(|word| i64::from_le_bytes(*word))
        .collect();
    Some(words.as_chunks::<2>().0.to_vec())
}

// A loaded polygon must lie on the world and wind counter-clockwise.
fn polygon_fits(polygon: &[Point], world: &WorldFrame) -> bool {
    let on_world = |p: &Point| {
        (world.origin[0]..=world.far[0]).contains(&p[0])
            && (world.origin[1]..=world.far[1]).contains(&p[1])
    };
    polygon.iter().all(on_world) && twice_area(polygon) > 0
}

// The plot choice of the building on the built parcel `id`, when it stands on a generated plot.
fn drive_of(allocator: &BuildingAllocator, id: u64) -> Option<PlotChoice> {
    let index = allocator
        .building_handles
        .resolve(*allocator.parcel_buildings.get(&id)?)?;
    allocator.buildings.get(index)?.plot_choice
}

fn pack_site(site: &SavedSite, drive: Option<PlotChoice>) -> Vec<u8> {
    let words = [
        site.block_origin[0],
        site.block_origin[1],
        site.anchor[0],
        site.anchor[1],
        site.dir[0],
        site.dir[1],
        site.along,
        site.across,
    ];
    let mut bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    bytes.push(drive.map_or(NO_DRIVE, PlotChoice::byte));
    bytes
}

// A loaded rectangle: its block's origin on the world, a direction that is not zero, and every
// number within the bounds its pose's integer steps need.
fn unpack_site(bytes: &[u8], world: &WorldFrame) -> Option<(SavedSite, Option<PlotChoice>)> {
    if bytes.len() != SITE_BYTES {
        return None;
    }
    let (bytes, &[drive]) = bytes.split_at(SITE_BYTES - 1) else {
        return None;
    };
    let drive = match drive {
        NO_DRIVE => None,
        byte => Some(PlotChoice::from_byte(byte)?),
    };
    let w: Vec<i64> = (bytes.as_chunks::<8>().0.iter())
        .map(|word| i64::from_le_bytes(*word))
        .collect();
    let site = SavedSite {
        block_origin: [w[0], w[1]],
        anchor: [w[2], w[3]],
        dir: [w[4], w[5]],
        along: w[6],
        across: w[7],
    };
    let frame = |v: i64| v.unsigned_abs() < SITE_FRAME_LIMIT;
    let on_world = (world.origin[0]..=world.far[0]).contains(&site.block_origin[0])
        && (world.origin[1]..=world.far[1]).contains(&site.block_origin[1]);
    (on_world
        && site.dir != [0, 0]
        && site.dir.iter().all(|d| d.unsigned_abs() < SITE_DIR_LIMIT)
        && site.anchor.iter().copied().all(frame)
        && frame(site.along)
        && frame(site.across))
    .then_some((site, drive))
}
