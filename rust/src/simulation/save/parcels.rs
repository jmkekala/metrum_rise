// SPDX-License-Identifier: GPL-3.0-or-later

//! The parcel system's tables (`PARCEL-08`, `PARCEL-09`, `docs/parcels.md` section 19.6): the
//! paint raster's held chunks, the built parcels with the rectangles that placed their
//! buildings, the blocks' release counts, the next built id, and supply's owner slots of free
//! land. Everything else of the parcel book (the block store, the paint counts, the free
//! parcels, taken land) is derived and made again at a load (section 19.3, "a load").
//!
//! **Row order.** Every table is written by ascending key: chunks by `(cell_x, cell_z)`, built
//! parcels by id (ascending id is the order of building, section 15 row 15), blocks by key as the
//! book holds it, owner slots by slot. So the same book saves the same bytes.
//!
//! **Bit columns.** A block key and a free parcel key are any 64 bits, a free key with its top
//! bit set: they are written as their bits (`as i64`) and read back as `u64`, as the yard tables
//! write their land ids.
//!
//! **What the load trusts.** Nothing: a chunk of the wrong length, a texel value above 11 or
//! outside the world, an empty chunk, a polygon of fewer than three vertices or not
//! counter-clockwise or outside the world, a land use or rectangle out of range, an id at or
//! above the counter, a slot at or above the slot count, a key held by two slots, a building on a
//! free key or on a built parcel the save does not hold, two buildings on one built parcel, a
//! built parcel the loaded roads put in no block or that overlaps one put back before it, a
//! building on a built parcel with no rectangle: each refuses the load with its reason. The
//! running game writes none of these. None is quarantined as a zoning lot the load cannot
//! restore is ([`super::world::repair_quarantined_loaded_parcels`]): that repair removes the
//! building before the parking is loaded, whose places of that building then fail the parking
//! check, so the load would be refused anyway, with a reason that names the parking. A built
//! parcel no building stands on is dropped (logged on the save channel): it names nothing.
//!
//! **A pack changed under the save** (`BUILD-08`, `docs/parcels.md` section 19.24): a building
//! on a built parcel whose asset is gone, or no longer gives the lot it was placed with, is no
//! bad row. It takes the missing-asset path a cell lot's building takes: it loads broken (the
//! buildings' reader), stands on its saved rectangle with its saved lot as the need, and the
//! day's cleanup clears it and releases its parcel, so the load needs nothing of the asset.

use super::{SaveLoadError, SaveLoadResult, i64_to_u32, i64_to_u64, u64_to_i64};
use crate::assets::AssetRegistry;
use crate::assets::asset::{PlotNeed, ZONE_CELL_MM};
use crate::simulation::buildings::allocator::{
    Building, BuildingAllocator, LandId, LandKind, placed_building_asset,
};
use crate::simulation::economy::demand::SavedParcelOwners;
use crate::simulation::parcels::blocks::WorldFrame;
use crate::simulation::parcels::book::{BuiltLeftOut, BuiltRecord, ParcelBook, SavedBuilt};
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::paint::{CHUNK_BYTES, CHUNK_TEXELS, Paint, PaintRaster};
use crate::simulation::parcels::place::SavedSite;
use crate::simulation::parcels::types::Point;
use godot::prelude::Vector2;
use rusqlite::{Connection, Transaction, params};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

// A rectangle's bytes: the block's origin, the anchor and the direction (two `i64` each), then
// `along` and `across`, little-endian.
const SITE_BYTES: usize = 8 * 8;
// Bounds a loaded rectangle must keep, so its pose's integer steps cannot overflow: frame
// coordinates stay under `2^44` (`parcels/rect.rs`) and a direction is an edge of a block.
const SITE_FRAME_LIMIT: u64 = 1 << 44;
const SITE_DIR_LIMIT: u64 = 1 << 31;

/// What a save holds of the parcel system, read and checked row by row, before a load puts it in
/// the book ([`restore`]).
pub(super) struct SavedParcels {
    raster: PaintRaster,
    built: Vec<SavedBuilt>,
    next_built_id: u64,
    releases: BTreeMap<u64, u32>,
    /// Supply's owner slots of free land, put back in the loaded demand.
    pub(super) owners: SavedParcelOwners,
}

/// Writes the parcel tables of `book` and supply's `owners`. `O(C + n v + R + S)` for the `C`
/// held chunks (32,768 bytes each), the `n` built parcels of `v` vertices, the `R` blocks with
/// releases and the `S` held slots: nothing grows with the city but the paint, the built parcels
/// and the slots of the free parcels painted land holds. The book must not be in a job.
pub(super) fn save(
    tx: &Transaction<'_>,
    book: &ParcelBook,
    owners: &SavedParcelOwners,
) -> SaveLoadResult<()> {
    let raster = book.raster();
    let mut chunk_stmt =
        tx.prepare("INSERT INTO parcel_paint_chunks(cell_x, cell_z, texels) VALUES (?1, ?2, ?3)")?;
    for key in raster.chunks() {
        if let Some(bytes) = raster.chunk_bytes(key) {
            chunk_stmt.execute(params![i64::from(key.0), i64::from(key.1), &bytes[..]])?;
        }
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
            built.site(id).map(pack_site),
        ])?;
    }
    let mut block_stmt =
        tx.prepare("INSERT INTO parcel_blocks(block_key, releases) VALUES (?1, ?2)")?;
    for (key, count) in built.release_counts() {
        block_stmt.execute(params![key as i64, i64::from(count)])?;
    }
    tx.execute(
        "INSERT INTO parcel_state(singleton, next_built_id, owner_slots) VALUES (1, ?1, ?2)",
        params![
            u64_to_i64(built.next_id())?,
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

/// Reads and checks the parcel tables for the world `world` (module documentation). `O(C x
/// 65,536 + n v + R log R + S log S)`.
pub(super) fn load(conn: &Connection, world: &WorldFrame) -> SaveLoadResult<SavedParcels> {
    let (next_built_id, owner_slots): (i64, i64) = conn.query_row(
        "SELECT next_built_id, owner_slots FROM parcel_state WHERE singleton = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let next_built_id = i64_to_u64(next_built_id)?;
    if next_built_id > LandId::BUILT_BIT {
        return Err(SaveLoadError::custom("built parcel counter out of range"));
    }
    let raster = load_raster(conn, world)?;
    let built = load_built(conn, world, next_built_id)?;
    let releases = load_releases(conn)?;
    let owners = load_owners(conn, owner_slots, &raster)?;
    Ok(SavedParcels {
        raster,
        built,
        next_built_id,
        releases,
        owners,
    })
}

// The raster from its chunks: each one 32,768 bytes, on the world, every value a paint code,
// none outside the world, not all "none". `O(C x 65,536)`.
fn load_raster(conn: &Connection, world: &WorldFrame) -> SaveLoadResult<PaintRaster> {
    let mut raster = PaintRaster::new(*world);
    let size = raster.size();
    let chunks = size.map(|texels| (texels + CHUNK_TEXELS - 1) / CHUNK_TEXELS);
    let mut stmt = conn.prepare(
        "SELECT cell_x, cell_z, texels FROM parcel_paint_chunks ORDER BY cell_x, cell_z",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let (x, z): (i64, i64) = (row.get(0)?, row.get(1)?);
        let bytes: Vec<u8> = row.get(2)?;
        let bad = |why: &str| SaveLoadError::custom(format!("paint chunk ({x}, {z}) {why}"));
        let key = [i32::try_from(x), i32::try_from(z)];
        let [Ok(i), Ok(j)] = key else {
            return Err(bad("is off the world"));
        };
        if !(0..chunks[0]).contains(&i) || !(0..chunks[1]).contains(&j) {
            return Err(bad("is off the world"));
        }
        if bytes.len() != CHUNK_BYTES {
            return Err(bad(&format!(
                "holds {} bytes, not {CHUNK_BYTES}",
                bytes.len()
            )));
        }
        let mut painted = false;
        for (index, byte) in bytes.iter().enumerate() {
            for half in 0..2 {
                let code = (byte >> (4 * half)) & 0xF;
                if code == 0 {
                    continue;
                }
                let Some(value) = Paint::from_code(code) else {
                    return Err(bad(&format!("holds the value {code}, above 11")));
                };
                let place = 2 * index + half;
                let texel = [
                    i * CHUNK_TEXELS + (place % CHUNK_TEXELS as usize) as i32,
                    j * CHUNK_TEXELS + (place / CHUNK_TEXELS as usize) as i32,
                ];
                if raster.set(texel, value).is_none() {
                    return Err(bad("paints a texel outside the world"));
                }
                painted = true;
            }
        }
        if !painted {
            return Err(bad("holds no paint"));
        }
    }
    Ok(raster)
}

// The built parcels by ascending id, each below the counter, with its polygon, land use,
// generation and rectangle. `O(n v)`.
fn load_built(
    conn: &Connection,
    world: &WorldFrame,
    next_built_id: u64,
) -> SaveLoadResult<Vec<SavedBuilt>> {
    let mut stmt = conn.prepare(
        "SELECT parcel_id, polygon, land_use, build_generation, site FROM parcel_built ORDER BY parcel_id",
    )?;
    let mut rows = stmt.query([])?;
    let mut built = Vec::new();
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
            Some(bytes) => Some(
                unpack_site(&bytes, world).ok_or_else(|| bad("has a rectangle out of range"))?,
            ),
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
    Ok(built)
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
// known. The count is at most one slot a texel of the world (a free parcel holds land), so a
// damaged count cannot ask for more memory than the world's paint could need. `O(S log S)`.
fn load_owners(
    conn: &Connection,
    owner_slots: i64,
    raster: &PaintRaster,
) -> SaveLoadResult<SavedParcelOwners> {
    let size = raster.size();
    let texels = i64::from(size[0]) * i64::from(size[1]);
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

/// Puts the saved paint and built parcels into `book`, a book just made from the loaded roads,
/// after checking them against `allocator`'s buildings (module documentation); a bad one refuses
/// the load. `O(B + n log n)` and the book's [`ParcelBook::restore_saved`].
pub(super) fn restore(
    book: &mut ParcelBook,
    saved: SavedParcels,
    allocator: &BuildingAllocator,
) -> SaveLoadResult<()> {
    let SavedParcels {
        raster,
        built,
        next_built_id,
        releases,
        owners: _,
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
            LandKind::Zoning(_) | LandKind::None => {}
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
    let left_out = book.restore_saved(raster, kept, next_built_id, releases);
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
/// by its built id (`BuildingAllocator::parcel_buildings`). Call after [`restore`] and before the
/// derived transforms, which keep a built parcel's pose. `O(B log n)`.
pub(super) fn attach_buildings(
    allocator: &mut BuildingAllocator,
    book: &ParcelBook,
    registry: &AssetRegistry,
) -> SaveLoadResult<()> {
    allocator.parcel_buildings.clear();
    for index in 0..allocator.buildings.len() {
        let LandKind::Built(id) = allocator.buildings[index].parcel_id.kind() else {
            continue;
        };
        let Some(site) = book.built().site(id) else {
            return Err(SaveLoadError::custom(format!(
                "building {index} on built parcel {id} has no rectangle to stand on"
            )));
        };
        let need = need_of(&allocator.buildings[index], registry);
        let pose = site.pose(&need).to_engine();
        let building = &mut allocator.buildings[index];
        building.center_x = pose.center_x;
        building.center_y = pose.center_y;
        building.facing_dir = Vector2::new(pose.facing_dir[0], pose.facing_dir[1]);
        let handle = allocator.building_handles.handle(index);
        allocator.parcel_buildings.insert(id, handle);
    }
    Ok(())
}

// The need a building on a parcel was placed with: its asset's, when the asset still gives the
// lot the building was placed with. Otherwise (`BUILD-08`: the asset is gone or its lot changed,
// so the building loaded broken and the day's cleanup clears it) the building's own saved lot,
// `width_cells` along the street and `depth_cells` back, centred: the frame a cell building
// stands on its lot in (`recompute_derived_transforms`), and the rectangle its yard is laid on.
// So the load needs nothing of the asset to put the building back where it stood until then.
fn need_of(building: &Building, registry: &AssetRegistry) -> PlotNeed {
    placed_building_asset(
        registry,
        &building.asset_id,
        building.width_cells,
        building.depth_cells,
    )
    .and_then(|entry| entry.plot_need())
    .unwrap_or_else(|| {
        let [width, depth] = [building.width_cells, building.depth_cells]
            .map(|cells| i64::from(cells) * ZONE_CELL_MM);
        PlotNeed {
            width,
            depth,
            origin: [width / 2, depth / 2],
            front: [0, 1],
        }
    })
}

// The polygon as little-endian `i64` pairs, world millimetres.
fn pack_polygon(polygon: &[Point]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(polygon.len() * 16);
    for p in polygon {
        bytes.extend_from_slice(&p[0].to_le_bytes());
        bytes.extend_from_slice(&p[1].to_le_bytes());
    }
    bytes
}

fn unpack_polygon(bytes: &[u8]) -> Option<Vec<Point>> {
    if !bytes.len().is_multiple_of(16) || bytes.len() < 3 * 16 {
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

fn pack_site(site: &SavedSite) -> Vec<u8> {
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
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

// A loaded rectangle: its block's origin on the world, a direction that is not zero, and every
// number within the bounds its pose's integer steps need.
fn unpack_site(bytes: &[u8], world: &WorldFrame) -> Option<SavedSite> {
    if bytes.len() != SITE_BYTES {
        return None;
    }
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
    .then_some(site)
}
