// SPDX-License-Identifier: GPL-3.0-or-later

//! Reusable authored-world persistence for blank-world authoring.
//!
//! A `WorldDefinition` is intentionally narrower than a city save:
//! it stores only the authored world metadata and source terrain needed to
//! start a fresh game or continue editing the world later.

use crate::simulation::biome::{
    AuthoredBiomes, BIOME_UNKNOWN, BiomeChunkRow, apply_biome_chunk_row, biome_chunk_rows,
};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::network::graph::MAX_LANES_PER_DIRECTION;
use crate::simulation::network::road_types::BUILTIN_ROAD_TYPES;
use crate::simulation::resources::{DepositKind, ResourceDepositSystem};
use crate::simulation::save::refusal::{RefusalKind, Refused};
use crate::simulation::save::sqlite::write_sqlite_snapshot;
use crate::simulation::terrain::{LEGACY_HEIGHT_UNIT_M, TerrainSystem};
use crate::simulation::vegetation::edits::{AuthoredPlant, retired_ground_form, variant_in_range};
use rusqlite::{Connection, params};
use std::fmt::{Display, Formatter};
use std::path::Path;

// Format 6 stores terrain heights and the base elevation in metres; formats 1-5 stored them in
// units of 20 m (`LEGACY_HEIGHT_UNIT_M`) and load converted. Format 7 adds the authored biome
// layer (`VEG-53`); an older world loads with none. Format 8 adds the starting roads (`TERRAIN-106`);
// an older world has none. Format 9 adds the starting plants beside them, likewise.
const WORLD_DEFINITION_FORMAT_VERSION: i64 = 10;

const WORLD_DEFINITION_SCHEMA: &str = r#"
CREATE TABLE world_definition_meta(
    format_version INTEGER NOT NULL,
    name TEXT NOT NULL,
    width_m REAL NOT NULL,
    height_m REAL NOT NULL,
    terrain_cell_m REAL NOT NULL,
    terrain_chunk_m REAL NOT NULL,
    terrain_base_elevation_m REAL NOT NULL,
    env_cell_m REAL NOT NULL,
    zone_cell_m REAL NOT NULL
);
CREATE TABLE world_terrain_chunks(
    chunk_x INTEGER NOT NULL,
    chunk_z INTEGER NOT NULL,
    width_samples INTEGER NOT NULL,
    height_samples INTEGER NOT NULL,
    source_height_blob_f32_le BLOB NOT NULL,
    PRIMARY KEY(chunk_x, chunk_z)
);
CREATE TABLE world_lake_fills(
    world_x REAL NOT NULL,
    world_z REAL NOT NULL,
    surface_elevation_m REAL NOT NULL
);
CREATE TABLE world_open_water_fills(
    world_x REAL NOT NULL,
    world_z REAL NOT NULL,
    surface_elevation_m REAL NOT NULL
);
CREATE TABLE world_resource_deposit_chunks(
    resource_id TEXT NOT NULL,
    chunk_x INTEGER NOT NULL,
    chunk_z INTEGER NOT NULL,
    width_samples INTEGER NOT NULL,
    height_samples INTEGER NOT NULL,
    richness_blob_u16_le BLOB NOT NULL,
    PRIMARY KEY(resource_id, chunk_x, chunk_z)
);
CREATE TABLE world_biome_chunks(
    chunk_x INTEGER NOT NULL,
    chunk_z INTEGER NOT NULL,
    width_samples INTEGER NOT NULL,
    height_samples INTEGER NOT NULL,
    class_blob_u8 BLOB NOT NULL,
    PRIMARY KEY(chunk_x, chunk_z)
);
CREATE TABLE world_starting_roads(
    road INTEGER NOT NULL,
    point INTEGER NOT NULL,
    world_x REAL NOT NULL,
    world_z REAL NOT NULL,
    fwd_lanes INTEGER NOT NULL,
    bkw_lanes INTEGER NOT NULL,
    road_type TEXT NOT NULL,
    PRIMARY KEY(road, point)
);
CREATE TABLE world_starting_plants(
    world_x REAL NOT NULL,
    world_z REAL NOT NULL,
    yaw REAL NOT NULL,
    scale REAL NOT NULL,
    species INTEGER NOT NULL,
    variant INTEGER NOT NULL
);
"#;

/// One authored lake fill record persisted in a reusable world definition.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AuthoredLakeFill {
    /// World-space X seed position in metres.
    pub world_x: f32,
    /// World-space Z seed position in metres.
    pub world_z: f32,
    /// Target authored water surface elevation in rendered world metres.
    pub surface_elevation_m: f32,
}

/// One authored edge-connected open-water fill record persisted in a reusable world definition.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AuthoredOpenWaterFill {
    /// World-space X seed position in metres.
    pub world_x: f32,
    /// World-space Z seed position in metres.
    pub world_z: f32,
    /// Target authored water surface elevation in rendered world metres.
    pub surface_elevation_m: f32,
}

/// One road a new game on the world starts with (`TERRAIN-106`), as the road tool would draw it.
/// An end at the world's edge becomes a border connection.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StartingRoad {
    /// World X and Z of the stroke's points in metres, along the forward direction.
    pub points: Vec<(f32, f32)>,
    /// Forward lane count.
    pub fwd_lanes: u8,
    /// Backward lane count.
    pub bkw_lanes: u8,
    /// The built-in road type it is laid as, by its id; empty for a plain road of its lanes, as in
    /// worlds before format 10.
    pub road_type: String,
}

/// Borrowed view of one authored world ready for persistence.
pub(crate) struct WorldDefinitionView<'a> {
    /// User-facing authored world name.
    pub name: &'a str,
    /// Authoritative world config for the authored world.
    pub config: &'a WorldConfig,
    /// Authoritative terrain source data for the authored world.
    pub terrain: &'a TerrainSystem,
    /// Authored lake fills for the world.
    pub lake_fills: &'a [AuthoredLakeFill],
    /// Authored edge-connected open-water fills for the world.
    pub open_water_fills: &'a [AuthoredOpenWaterFill],
    /// Authored natural-resource deposit layers for the world.
    pub resource_deposits: &'a ResourceDepositSystem,
    /// Authored biome classes (`VEG-53`), unknown where no source classified a sample.
    pub authored_biomes: &'a AuthoredBiomes,
    /// Roads a new game on the world starts with.
    pub starting_roads: &'a [StartingRoad],
    /// Plants a new game on the world starts with.
    pub starting_plants: &'a [AuthoredPlant],
}

/// Fully loaded blank-world definition ready to instantiate as runtime state.
pub(crate) struct LoadedWorldDefinition {
    /// User-facing authored world name.
    pub name: String,
    /// Authoritative world config for the authored world.
    pub config: WorldConfig,
    /// Source terrain loaded into sparse runtime storage.
    pub terrain: TerrainSystem,
    /// Authored lake fills loaded from the world definition.
    pub lake_fills: Vec<AuthoredLakeFill>,
    /// Authored edge-connected open-water fills loaded from the world definition.
    pub open_water_fills: Vec<AuthoredOpenWaterFill>,
    /// Authored natural-resource deposit layers loaded from the world definition.
    pub resource_deposits: ResourceDepositSystem,
    /// Authored biome classes; empty for a world of format 6 or older.
    pub authored_biomes: AuthoredBiomes,
    /// Roads a new game on the world starts with; none for a world of format 7 or older.
    pub starting_roads: Vec<StartingRoad>,
    /// Plants a new game on the world starts with (`TERRAIN-106`), as the vegetation tool would
    /// plant them. A world that has any has authored open ground: the generator's lone meadow
    /// trees are left out there. None for a world of format 8 or older.
    pub starting_plants: Vec<AuthoredPlant>,
}

/// Error produced while reading or writing one authored world definition.
#[derive(Debug)]
pub(crate) struct WorldDefinitionError(String);

type WorldDefinitionResult<T> = Result<T, WorldDefinitionError>;

impl WorldDefinitionError {
    fn custom(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl Display for WorldDefinitionError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for WorldDefinitionError {}

impl From<rusqlite::Error> for WorldDefinitionError {
    fn from(value: rusqlite::Error) -> Self {
        Self(value.to_string())
    }
}

impl From<std::io::Error> for WorldDefinitionError {
    fn from(value: std::io::Error) -> Self {
        Self(value.to_string())
    }
}

/// Saves one authored blank-world definition to a single-file SQLite asset.
pub(crate) fn save_world_definition_to_sqlite(
    path: &Path,
    view: WorldDefinitionView<'_>,
) -> WorldDefinitionResult<()> {
    validate_world_name(view.name)?;
    view.config
        .validate()
        .map_err(WorldDefinitionError::custom)?;
    validate_terrain_dimensions(view.config, view.terrain)?;
    validate_resource_deposit_dimensions(view.config, view.resource_deposits)?;
    validate_authored_water(view.config, view.lake_fills, view.open_water_fills)?;
    validate_starting_roads(view.config, view.starting_roads)?;
    validate_starting_plants(view.config, view.starting_plants)?;

    write_sqlite_snapshot(path, WORLD_DEFINITION_SCHEMA, |tx| {
        write_world_definition(tx, view)
    })
}

fn write_world_definition(
    tx: &rusqlite::Transaction<'_>,
    view: WorldDefinitionView<'_>,
) -> WorldDefinitionResult<()> {
    tx.execute(
        "INSERT INTO world_definition_meta(format_version, name, width_m, height_m, terrain_cell_m, terrain_chunk_m, terrain_base_elevation_m, env_cell_m, zone_cell_m) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            WORLD_DEFINITION_FORMAT_VERSION,
            view.name.trim(),
            view.config.width_m,
            view.config.height_m,
            view.config.terrain_cell_m,
            WorldConfig::TERRAIN_CHUNK_M,
            view.config.terrain_base_elevation_m,
            view.config.env_cell_m,
            view.config.zone_cell_m
        ],
    )?;

    let chunk_size = view.config.terrain_storage_chunk_cells();
    let source_dense = view.terrain.clone_source_dense();
    let chunk_cols = view.terrain.width.div_ceil(chunk_size);
    let chunk_rows = view.terrain.height.div_ceil(chunk_size);
    let mut stmt = tx.prepare(
        "INSERT INTO world_terrain_chunks(chunk_x, chunk_z, width_samples, height_samples, source_height_blob_f32_le) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for chunk_z in 0..chunk_rows {
        for chunk_x in 0..chunk_cols {
            let origin_x = chunk_x * chunk_size;
            let origin_z = chunk_z * chunk_size;
            let width_samples = (view.terrain.width - origin_x).min(chunk_size);
            let height_samples = (view.terrain.height - origin_z).min(chunk_size);
            let mut payload = Vec::with_capacity(width_samples * height_samples);
            let mut touched = false;

            for local_z in 0..height_samples {
                let row_start = (origin_z + local_z) * view.terrain.width + origin_x;
                let row_end = row_start + width_samples;
                let row = &source_dense[row_start..row_end];
                if !touched
                    && row
                        .iter()
                        .any(|value| *value != view.config.terrain_base_elevation_m)
                {
                    touched = true;
                }
                payload.extend_from_slice(row);
            }

            if !touched {
                continue;
            }

            stmt.execute(params![
                chunk_x as i64,
                chunk_z as i64,
                width_samples as i64,
                height_samples as i64,
                pack_f32_slice(&payload),
            ])?;
        }
    }
    drop(stmt);

    let mut lake_stmt = tx.prepare(
        "INSERT INTO world_lake_fills(world_x, world_z, surface_elevation_m) VALUES (?1, ?2, ?3)",
    )?;
    for lake in view.lake_fills {
        lake_stmt.execute(params![
            lake.world_x,
            lake.world_z,
            lake.surface_elevation_m
        ])?;
    }
    drop(lake_stmt);

    let mut open_water_stmt = tx.prepare(
        "INSERT INTO world_open_water_fills(world_x, world_z, surface_elevation_m) VALUES (?1, ?2, ?3)",
    )?;
    for water in view.open_water_fills {
        open_water_stmt.execute(params![
            water.world_x,
            water.world_z,
            water.surface_elevation_m
        ])?;
    }
    drop(open_water_stmt);

    let (resource_w, resource_h) = view.resource_deposits.grid_dimensions();
    let mut resource_stmt = tx.prepare(
        "INSERT INTO world_resource_deposit_chunks(resource_id, chunk_x, chunk_z, width_samples, height_samples, richness_blob_u16_le) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    let chunk_cols = resource_w.div_ceil(chunk_size);
    let chunk_rows = resource_h.div_ceil(chunk_size);
    for kind in DepositKind::ALL {
        if !view.resource_deposits.has_deposits(kind) {
            continue;
        }
        let dense = view.resource_deposits.clone_richness_dense(kind);
        for chunk_z in 0..chunk_rows {
            for chunk_x in 0..chunk_cols {
                let origin_x = chunk_x * chunk_size;
                let origin_z = chunk_z * chunk_size;
                let width_samples = (resource_w - origin_x).min(chunk_size);
                let height_samples = (resource_h - origin_z).min(chunk_size);
                let mut payload = Vec::with_capacity(width_samples * height_samples);
                let mut touched = false;

                for local_z in 0..height_samples {
                    let row_start = (origin_z + local_z) * resource_w + origin_x;
                    let row_end = row_start + width_samples;
                    let row = &dense[row_start..row_end];
                    if !touched && row.iter().any(|value| *value != 0) {
                        touched = true;
                    }
                    payload.extend_from_slice(row);
                }

                if !touched {
                    continue;
                }

                resource_stmt.execute(params![
                    kind.resource_id(),
                    chunk_x as i64,
                    chunk_z as i64,
                    width_samples as i64,
                    height_samples as i64,
                    pack_u16_slice(&payload),
                ])?;
            }
        }
    }
    drop(resource_stmt);

    let mut biome_stmt = tx.prepare(
        "INSERT INTO world_biome_chunks(chunk_x, chunk_z, width_samples, height_samples, class_blob_u8) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for row in biome_chunk_rows(
        &view.authored_biomes.clone_dense(),
        view.authored_biomes.grid_dimensions(),
        view.authored_biomes.chunk_size(),
        BIOME_UNKNOWN,
    ) {
        biome_stmt.execute(params![
            row.chunk_x as i64,
            row.chunk_z as i64,
            row.width_samples as i64,
            row.height_samples as i64,
            row.blob,
        ])?;
    }
    drop(biome_stmt);

    let mut road_stmt = tx.prepare(
        "INSERT INTO world_starting_roads(road, point, world_x, world_z, fwd_lanes, bkw_lanes, road_type) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for (road, stroke) in view.starting_roads.iter().enumerate() {
        for (point, &(world_x, world_z)) in stroke.points.iter().enumerate() {
            road_stmt.execute(params![
                road as i64,
                point as i64,
                world_x,
                world_z,
                stroke.fwd_lanes,
                stroke.bkw_lanes,
                stroke.road_type
            ])?;
        }
    }
    drop(road_stmt);

    let mut plant_stmt = tx.prepare(
        "INSERT INTO world_starting_plants(world_x, world_z, yaw, scale, species, variant) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for plant in view.starting_plants {
        plant_stmt.execute(params![
            plant.x,
            plant.z,
            plant.yaw,
            plant.scale,
            plant.species,
            plant.variant
        ])?;
    }

    Ok(())
}

// The part of a world definition the New Game list reads.
struct WorldHeader {
    format_version: i64,
    name: String,
    // Base elevation in metres, converted from an older format's unit.
    config: WorldConfig,
    // The stored base elevation in the file's unit, which unset terrain samples hold.
    stored_base_elevation: f32,
    // 1 in metres (format 6), `LEGACY_HEIGHT_UNIT_M` for formats 1-5.
    height_unit_m: f32,
}

// The world's format, name and config, refused as the load refuses them: a format outside 1 to
// the current one, an empty name, then a world from before the aligned grid with the rule it
// breaks. One one-row query: no terrain chunk is read.
fn read_world_header(conn: &Connection) -> Result<WorldHeader, Refused> {
    let (format_version, name, width_m, height_m, terrain_cell_m, terrain_chunk_m, terrain_base_elevation_m, env_cell_m, zone_cell_m): (
        i64,
        String,
        f32,
        f32,
        f32,
        f32,
        f32,
        f32,
        f32,
    ) = conn.query_row(
        "SELECT format_version, name, width_m, height_m, terrain_cell_m, terrain_chunk_m, terrain_base_elevation_m, env_cell_m, zone_cell_m FROM world_definition_meta LIMIT 1",
        [],
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
            ))
        },
    )?;
    if format_version > WORLD_DEFINITION_FORMAT_VERSION {
        return Err(Refused::new(
            RefusalKind::Newer,
            format!(
                "world format {format_version} is newer than this game's \
                 ({WORLD_DEFINITION_FORMAT_VERSION})"
            ),
        ));
    }
    if format_version < 1 {
        return Err(Refused::new(
            RefusalKind::Older,
            format!("world format {format_version} is older than the oldest this game loads (1)"),
        ));
    }
    validate_world_name(&name).map_err(Refused::damaged)?;
    // One multiply per stored sample of an older format, at load: `O(samples)`, off the frame.
    let height_unit_m = if format_version < 6 {
        LEGACY_HEIGHT_UNIT_M
    } else {
        1.0
    };
    let config = WorldConfig::new(width_m, height_m, env_cell_m, zone_cell_m)
        .with_terrain_resolution(terrain_cell_m)
        .with_base_elevation(terrain_base_elevation_m * height_unit_m);
    // The stored chunk rows are laid out on the stored span; only the fixed 512 m loads.
    config
        .validate_stored(terrain_chunk_m)
        .map_err(|rule| Refused::new(RefusalKind::BeforeGrid, rule))?;
    Ok(WorldHeader {
        format_version,
        name,
        config,
        stored_base_elevation: terrain_base_elevation_m,
        height_unit_m,
    })
}

/// Whether a new game can start from the world definition at `path`, decided from its header
/// as [`load_world_definition_from_sqlite`] decides it (`UI-16`): the format, the name, then the
/// aligned grid; an unreadable file is damaged. Opens the file read-only and reads one one-row
/// table: O(1) pages, whatever the world's size. Terrain damaged past the header is found only
/// by the load.
pub(crate) fn check_world_definition(path: &Path) -> Result<(), Refused> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    read_world_header(&conn).map(drop)
}

/// Loads one authored blank-world definition from a single-file SQLite asset.
pub(crate) fn load_world_definition_from_sqlite(
    path: &Path,
) -> WorldDefinitionResult<LoadedWorldDefinition> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    // The format, the name and the grid are checked by the New Game list's own header read
    // (`UI-16`).
    let WorldHeader {
        format_version,
        name,
        config,
        stored_base_elevation: terrain_base_elevation_m,
        height_unit_m,
    } = read_world_header(&conn)
        .map_err(|refused| WorldDefinitionError::custom(refused.message))?;

    let mut terrain = TerrainSystem::from_world_config(&config);
    let chunk_size = config.terrain_storage_chunk_cells();
    let mut stmt = conn.prepare(
        "SELECT chunk_x, chunk_z, width_samples, height_samples, source_height_blob_f32_le FROM world_terrain_chunks ORDER BY chunk_z, chunk_x",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let chunk_x = i64_to_usize(row.get(0)?)?;
        let chunk_z = i64_to_usize(row.get(1)?)?;
        let width_samples = i64_to_usize(row.get(2)?)?;
        let height_samples = i64_to_usize(row.get(3)?)?;
        let blob: Vec<u8> = row.get(4)?;

        if width_samples == 0 || height_samples == 0 {
            return Err(WorldDefinitionError::custom(
                "world definition terrain chunk has zero-sized payload",
            ));
        }
        if width_samples > chunk_size || height_samples > chunk_size {
            return Err(WorldDefinitionError::custom(
                "world definition terrain chunk exceeds canonical chunk sample span",
            ));
        }

        let origin_x = chunk_x
            .checked_mul(chunk_size)
            .ok_or_else(|| WorldDefinitionError::custom("chunk_x overflow"))?;
        let origin_z = chunk_z
            .checked_mul(chunk_size)
            .ok_or_else(|| WorldDefinitionError::custom("chunk_z overflow"))?;
        if origin_x + width_samples > terrain.width || origin_z + height_samples > terrain.height {
            return Err(WorldDefinitionError::custom(
                "world definition terrain chunk falls outside world terrain bounds",
            ));
        }

        let payload = unpack_f32_blob(&blob, width_samples * height_samples)?;
        for local_z in 0..height_samples {
            let row_start = local_z * width_samples;
            let row_end = row_start + width_samples;
            let payload_row = &payload[row_start..row_end];
            for (local_x, value) in payload_row.iter().enumerate() {
                // The stored base, in the file's unit.
                if *value == terrain_base_elevation_m {
                    continue;
                }
                terrain.set_height(
                    origin_x + local_x,
                    origin_z + local_z,
                    *value * height_unit_m,
                );
            }
        }
    }
    let mut lake_fills = Vec::new();
    let mut open_water_fills = Vec::new();
    if format_version >= 2 {
        let mut lake_stmt = conn.prepare(
            "SELECT world_x, world_z, surface_elevation_m FROM world_lake_fills ORDER BY rowid",
        )?;
        let mut lake_rows = lake_stmt.query([])?;
        while let Some(row) = lake_rows.next()? {
            lake_fills.push(AuthoredLakeFill {
                world_x: row.get(0)?,
                world_z: row.get(1)?,
                surface_elevation_m: row.get(2)?,
            });
        }
    }
    if format_version >= 3 {
        let mut open_water_stmt = conn.prepare(
            "SELECT world_x, world_z, surface_elevation_m FROM world_open_water_fills ORDER BY rowid",
        )?;
        let mut open_water_rows = open_water_stmt.query([])?;
        while let Some(row) = open_water_rows.next()? {
            open_water_fills.push(AuthoredOpenWaterFill {
                world_x: row.get(0)?,
                world_z: row.get(1)?,
                surface_elevation_m: row.get(2)?,
            });
        }
    }
    let mut resource_deposits = ResourceDepositSystem::from_world_config(&config);
    if format_version >= 5 {
        let (resource_w, resource_h) = resource_deposits.grid_dimensions();
        let mut resource_stmt = conn.prepare(
            "SELECT chunk_x, chunk_z, width_samples, height_samples, richness_blob_u16_le FROM world_resource_deposit_chunks WHERE resource_id = ?1 ORDER BY chunk_z, chunk_x",
        )?;
        for kind in DepositKind::ALL {
            let mut resource_rows = resource_stmt.query([kind.resource_id()])?;
            while let Some(row) = resource_rows.next()? {
                let chunk_x = i64_to_usize(row.get(0)?)?;
                let chunk_z = i64_to_usize(row.get(1)?)?;
                let width_samples = i64_to_usize(row.get(2)?)?;
                let height_samples = i64_to_usize(row.get(3)?)?;
                let blob: Vec<u8> = row.get(4)?;

                if width_samples == 0 || height_samples == 0 {
                    return Err(WorldDefinitionError::custom(
                        "world definition resource chunk has zero-sized payload",
                    ));
                }
                if width_samples > chunk_size || height_samples > chunk_size {
                    return Err(WorldDefinitionError::custom(
                        "world definition resource chunk exceeds canonical chunk sample span",
                    ));
                }

                let origin_x = chunk_x
                    .checked_mul(chunk_size)
                    .ok_or_else(|| WorldDefinitionError::custom("resource chunk_x overflow"))?;
                let origin_z = chunk_z
                    .checked_mul(chunk_size)
                    .ok_or_else(|| WorldDefinitionError::custom("resource chunk_z overflow"))?;
                if origin_x + width_samples > resource_w || origin_z + height_samples > resource_h {
                    return Err(WorldDefinitionError::custom(
                        "world definition resource chunk falls outside world bounds",
                    ));
                }

                let payload = unpack_u16_blob(&blob, width_samples * height_samples)?;
                for local_z in 0..height_samples {
                    let row_start = local_z * width_samples;
                    let row_end = row_start + width_samples;
                    let payload_row = &payload[row_start..row_end];
                    for (local_x, value) in payload_row.iter().enumerate() {
                        if *value == 0 {
                            continue;
                        }
                        resource_deposits.set_richness_at(
                            kind,
                            origin_x + local_x,
                            origin_z + local_z,
                            *value,
                        );
                    }
                }
            }
        }
    }
    validate_resource_deposit_dimensions(&config, &resource_deposits)?;
    validate_authored_water(&config, &lake_fills, &open_water_fills)?;
    let authored_biomes = load_authored_biomes(&conn, &config, format_version)?;
    let starting_roads = load_starting_roads(&conn, &config, format_version)?;
    let starting_plants = load_starting_plants(&conn, &config, format_version)?;

    Ok(LoadedWorldDefinition {
        name,
        config,
        terrain,
        lake_fills,
        open_water_fills,
        resource_deposits,
        authored_biomes,
        starting_roads,
        starting_plants,
    })
}

// The starting plants of a format-9 world in stored order; none for an older one.
fn load_starting_plants(
    conn: &Connection,
    config: &WorldConfig,
    format_version: i64,
) -> WorldDefinitionResult<Vec<AuthoredPlant>> {
    if format_version < 9 {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT world_x, world_z, yaw, scale, species, variant FROM world_starting_plants ORDER BY rowid",
    )?;
    let plants = stmt
        .query_map([], |row| {
            Ok(AuthoredPlant {
                x: row.get(0)?,
                z: row.get(1)?,
                yaw: row.get(2)?,
                scale: row.get(3)?,
                species: row.get(4)?,
                variant: row.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    validate_starting_plants(config, &plants)?;
    Ok(plants)
}

// The starting roads of a format-8 world in stored order; none for an older one.
fn load_starting_roads(
    conn: &Connection,
    config: &WorldConfig,
    format_version: i64,
) -> WorldDefinitionResult<Vec<StartingRoad>> {
    let mut roads: Vec<StartingRoad> = Vec::new();
    if format_version < 8 {
        return Ok(roads);
    }
    let road_type = if format_version < 10 { "''" } else { "road_type" };
    let mut stmt = conn.prepare(&format!(
        "SELECT road, world_x, world_z, fwd_lanes, bkw_lanes, {road_type} FROM world_starting_roads ORDER BY road, point",
    ))?;
    let mut rows = stmt.query([])?;
    let mut current = None;
    while let Some(row) = rows.next()? {
        let road: i64 = row.get(0)?;
        if current != Some(road) {
            current = Some(road);
            roads.push(StartingRoad {
                points: Vec::new(),
                fwd_lanes: row.get(3)?,
                bkw_lanes: row.get(4)?,
                road_type: row.get(5)?,
            });
        }
        if let Some(stroke) = roads.last_mut() {
            stroke.points.push((row.get(1)?, row.get(2)?));
        }
    }
    validate_starting_roads(config, &roads)?;
    Ok(roads)
}

// The authored biome layer of a format-7 world; empty for an older one.
fn load_authored_biomes(
    conn: &Connection,
    config: &WorldConfig,
    format_version: i64,
) -> WorldDefinitionResult<AuthoredBiomes> {
    let mut authored = AuthoredBiomes::from_world_config(config);
    if format_version < 7 {
        return Ok(authored);
    }
    let dimensions = authored.grid_dimensions();
    let chunk = authored.chunk_size();
    let mut dense = vec![BIOME_UNKNOWN; dimensions.0 * dimensions.1];
    let mut stmt = conn.prepare(
        "SELECT chunk_x, chunk_z, width_samples, height_samples, class_blob_u8 FROM world_biome_chunks ORDER BY chunk_z, chunk_x",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let row = BiomeChunkRow {
            chunk_x: i64_to_usize(row.get(0)?)?,
            chunk_z: i64_to_usize(row.get(1)?)?,
            width_samples: i64_to_usize(row.get(2)?)?,
            height_samples: i64_to_usize(row.get(3)?)?,
            blob: row.get(4)?,
        };
        apply_biome_chunk_row(&mut dense, dimensions, chunk, &row)
            .map_err(|err| WorldDefinitionError::custom(format!("world definition {err}")))?;
    }
    authored
        .replace_from_dense(&dense)
        .map_err(|err| WorldDefinitionError::custom(format!("world definition {err}")))?;
    Ok(authored)
}

fn validate_world_name(name: &str) -> WorldDefinitionResult<()> {
    if name.trim().is_empty() {
        return Err(WorldDefinitionError::custom(
            "world definition name must not be empty",
        ));
    }
    Ok(())
}

fn validate_terrain_dimensions(
    config: &WorldConfig,
    terrain: &TerrainSystem,
) -> WorldDefinitionResult<()> {
    let expected_w = config.terrain_grid_width();
    let expected_h = config.terrain_grid_height();
    if terrain.width != expected_w || terrain.height != expected_h {
        return Err(WorldDefinitionError::custom(format!(
            "terrain size mismatch: got {}x{}, expected {}x{}",
            terrain.width, terrain.height, expected_w, expected_h
        )));
    }
    Ok(())
}

fn validate_resource_deposit_dimensions(
    config: &WorldConfig,
    resource_deposits: &ResourceDepositSystem,
) -> WorldDefinitionResult<()> {
    let expected_w = config.terrain_grid_width();
    let expected_h = config.terrain_grid_height();
    let (resource_w, resource_h) = resource_deposits.grid_dimensions();
    if resource_w != expected_w || resource_h != expected_h {
        return Err(WorldDefinitionError::custom(format!(
            "resource deposit size mismatch: got {}x{}, expected {}x{}",
            resource_w, resource_h, expected_w, expected_h
        )));
    }
    if (resource_deposits.cell_size_m() - config.terrain_cell_m).abs() > f32::EPSILON {
        return Err(WorldDefinitionError::custom(
            "resource deposit cell size must match terrain_cell_m",
        ));
    }
    Ok(())
}

fn validate_authored_water(
    config: &WorldConfig,
    lake_fills: &[AuthoredLakeFill],
    open_water_fills: &[AuthoredOpenWaterFill],
) -> WorldDefinitionResult<()> {
    for lake in lake_fills {
        validate_world_position(config, lake.world_x, lake.world_z, "authored lake fill")?;
        if !lake.surface_elevation_m.is_finite() {
            return Err(WorldDefinitionError::custom(
                "authored lake fill surface_elevation_m must be finite",
            ));
        }
    }
    for water in open_water_fills {
        validate_world_position(
            config,
            water.world_x,
            water.world_z,
            "authored open water fill",
        )?;
        if !water.surface_elevation_m.is_finite() {
            return Err(WorldDefinitionError::custom(
                "authored open water fill surface_elevation_m must be finite",
            ));
        }
    }
    Ok(())
}

fn validate_starting_roads(
    config: &WorldConfig,
    roads: &[StartingRoad],
) -> WorldDefinitionResult<()> {
    for road in roads {
        if road.points.len() < 2 {
            return Err(WorldDefinitionError::custom(
                "starting road needs at least two points",
            ));
        }
        if road.fwd_lanes.max(road.bkw_lanes) > MAX_LANES_PER_DIRECTION
            || road.fwd_lanes.max(road.bkw_lanes) == 0
        {
            return Err(WorldDefinitionError::custom(format!(
                "starting road cannot have {} + {} lanes",
                road.fwd_lanes, road.bkw_lanes
            )));
        }
        if !road.road_type.is_empty()
            && !BUILTIN_ROAD_TYPES.iter().any(|builtin| {
                let section = builtin.cross_section;
                builtin.id == road.road_type
                    && (section.fwd_lanes, section.bkw_lanes) == (road.fwd_lanes, road.bkw_lanes)
            })
        {
            return Err(WorldDefinitionError::custom(format!(
                "no {} starting road has {} + {} lanes",
                road.road_type, road.fwd_lanes, road.bkw_lanes
            )));
        }
        for &(world_x, world_z) in &road.points {
            validate_world_position(config, world_x, world_z, "starting road")?;
        }
    }
    Ok(())
}

fn validate_starting_plants(
    config: &WorldConfig,
    plants: &[AuthoredPlant],
) -> WorldDefinitionResult<()> {
    for plant in plants {
        validate_world_position(config, plant.x, plant.z, "starting plant")?;
        if !variant_in_range(plant.species, plant.variant)
            || retired_ground_form(plant.species, plant.variant)
        {
            return Err(WorldDefinitionError::custom(format!(
                "starting plant has no model for species {} variant {}",
                plant.species, plant.variant
            )));
        }
        if !plant.yaw.is_finite() || !plant.scale.is_finite() || plant.scale <= 0.0 {
            return Err(WorldDefinitionError::custom(
                "starting plant needs a finite yaw and a positive scale",
            ));
        }
    }
    Ok(())
}

fn validate_world_position(
    config: &WorldConfig,
    world_x: f32,
    world_z: f32,
    label: &str,
) -> WorldDefinitionResult<()> {
    if !world_x.is_finite() || !world_z.is_finite() {
        return Err(WorldDefinitionError::custom(format!(
            "{label} position must be finite"
        )));
    }
    let half_w = config.width_m * 0.5;
    let half_h = config.height_m * 0.5;
    if world_x < -half_w || world_x > half_w || world_z < -half_h || world_z > half_h {
        return Err(WorldDefinitionError::custom(format!(
            "{label} position falls outside world bounds"
        )));
    }
    Ok(())
}

fn pack_f32_slice(values: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(std::mem::size_of_val(values));
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

fn unpack_f32_blob(blob: &[u8], expected_len: usize) -> WorldDefinitionResult<Vec<f32>> {
    let expected_bytes = expected_len
        .checked_mul(std::mem::size_of::<f32>())
        .ok_or_else(|| WorldDefinitionError::custom("f32 blob size overflow"))?;
    if blob.len() != expected_bytes {
        return Err(WorldDefinitionError::custom(format!(
            "f32 blob length mismatch: got {}, expected {}",
            blob.len(),
            expected_bytes
        )));
    }

    let mut out = Vec::with_capacity(expected_len);
    for chunk in blob.as_chunks::<4>().0 {
        out.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Ok(out)
}

fn pack_u16_slice(values: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(std::mem::size_of_val(values));
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

fn unpack_u16_blob(blob: &[u8], expected_len: usize) -> WorldDefinitionResult<Vec<u16>> {
    let expected_bytes = expected_len
        .checked_mul(std::mem::size_of::<u16>())
        .ok_or_else(|| WorldDefinitionError::custom("u16 blob size overflow"))?;
    if blob.len() != expected_bytes {
        return Err(WorldDefinitionError::custom(format!(
            "u16 blob length mismatch: got {}, expected {}",
            blob.len(),
            expected_bytes
        )));
    }

    let mut out = Vec::with_capacity(expected_len);
    for chunk in blob.as_chunks::<2>().0 {
        out.push(u16::from_le_bytes([chunk[0], chunk[1]]));
    }
    Ok(out)
}

fn i64_to_usize(value: i64) -> WorldDefinitionResult<usize> {
    usize::try_from(value).map_err(|_| {
        WorldDefinitionError::custom(format!("could not convert SQLite integer {value} to usize"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::biome::Biome;

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "metrum_rise_world_definition_{name}_{}_{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn world_definition_round_trip_preserves_config_and_source_terrain() {
        let path = temp_path("round_trip");
        let config = WorldConfig::new(256.0, 128.0, 40.0, 10.0).with_base_elevation(2.0);
        let mut terrain = TerrainSystem::from_world_config(&config);
        terrain.set_height(0, 0, 3.0);
        terrain.set_height(1, 0, 4.0);
        terrain.set_height(4, 5, 7.5);
        terrain.set_height(9, 3, 1.0);
        let mut resource_deposits = ResourceDepositSystem::from_world_config(&config);
        resource_deposits.set_richness_at(DepositKind::Coal, 2, 2, 450);
        resource_deposits.set_richness_at(DepositKind::Coal, 7, 6, 900);
        resource_deposits.set_richness_at(DepositKind::Peat, 7, 6, 300);
        resource_deposits.set_richness_at(DepositKind::Peat, 20, 9, 1000);
        let mut authored_biomes = AuthoredBiomes::from_world_config(&config);
        authored_biomes.set(3, 1, Some(Biome::OpenMire));
        authored_biomes.set(32, 16, Some(Biome::Esker));

        save_world_definition_to_sqlite(
            &path,
            WorldDefinitionView {
                name: "Blank Test World",
                config: &config,
                terrain: &terrain,
                lake_fills: &[AuthoredLakeFill {
                    world_x: 0.0,
                    world_z: 0.0,
                    surface_elevation_m: 44.0,
                }],
                open_water_fills: &[AuthoredOpenWaterFill {
                    world_x: -20.0,
                    world_z: 15.0,
                    surface_elevation_m: 41.5,
                }],
                resource_deposits: &resource_deposits,
                authored_biomes: &authored_biomes,
                starting_roads: &[],
                starting_plants: &[],
            },
        )
        .expect("world definition should save");

        let loaded =
            load_world_definition_from_sqlite(&path).expect("world definition should load");

        assert_eq!(loaded.name, "Blank Test World");
        assert_eq!(
            loaded.authored_biomes.clone_dense(),
            authored_biomes.clone_dense()
        );
        assert_eq!(loaded.authored_biomes.get(32, 16), Some(Biome::Esker));
        assert_eq!(loaded.authored_biomes.get(4, 1), None);
        assert_eq!(loaded.config, config);
        assert_eq!(
            loaded.terrain.clone_source_dense(),
            terrain.clone_source_dense()
        );
        assert_eq!(
            loaded.lake_fills,
            vec![AuthoredLakeFill {
                world_x: 0.0,
                world_z: 0.0,
                surface_elevation_m: 44.0,
            }]
        );
        assert_eq!(
            loaded.open_water_fills,
            vec![AuthoredOpenWaterFill {
                world_x: -20.0,
                world_z: 15.0,
                surface_elevation_m: 41.5,
            }]
        );
        for kind in DepositKind::ALL {
            assert!(loaded.resource_deposits.has_deposits(kind));
            assert_eq!(
                loaded.resource_deposits.clone_richness_dense(kind),
                resource_deposits.clone_richness_dense(kind)
            );
        }
        // The loaded world writes the same file, byte for byte.
        let again = temp_path("round_trip_again");
        save_world_definition_to_sqlite(
            &again,
            WorldDefinitionView {
                name: &loaded.name,
                config: &loaded.config,
                terrain: &loaded.terrain,
                lake_fills: &loaded.lake_fills,
                open_water_fills: &loaded.open_water_fills,
                resource_deposits: &loaded.resource_deposits,
                authored_biomes: &loaded.authored_biomes,
                starting_roads: &loaded.starting_roads,
                starting_plants: &loaded.starting_plants,
            },
        )
        .expect("loaded world definition should save");
        assert!(std::fs::read(&path).unwrap() == std::fs::read(&again).unwrap());
        std::fs::remove_file(again).ok();
        std::fs::remove_file(path).ok();
    }

    // `TERRAIN-106`: starting roads keep their order, points and lanes; a file from before format 8
    // has no table for them and loads with none; a road off the world is refused.
    #[test]
    fn starting_roads_and_plants_round_trip_and_older_worlds_have_none() {
        let path = temp_path("starting_roads");
        let config = WorldConfig::new(256.0, 128.0, 40.0, 10.0);
        let terrain = TerrainSystem::from_world_config(&config);
        let resource_deposits = ResourceDepositSystem::from_world_config(&config);
        let authored_biomes = AuthoredBiomes::from_world_config(&config);
        let save = |roads: &[StartingRoad], plants: &[AuthoredPlant]| {
            save_world_definition_to_sqlite(
                &path,
                WorldDefinitionView {
                    name: "Roads",
                    config: &config,
                    terrain: &terrain,
                    lake_fills: &[],
                    open_water_fills: &[],
                    resource_deposits: &resource_deposits,
                    authored_biomes: &authored_biomes,
                    starting_roads: roads,
                    starting_plants: plants,
                },
            )
        };
        let roads = [
            StartingRoad {
                points: vec![(-127.0, 8.5), (-60.0, 10.0), (0.0, 0.0)],
                fwd_lanes: 1,
                bkw_lanes: 1,
                road_type: "builtin:country".into(),
            },
            StartingRoad {
                points: vec![(0.0, 60.0), (0.0, 0.0)],
                fwd_lanes: 2,
                bkw_lanes: 0,
                road_type: String::new(),
            },
        ];
        let birch = AuthoredPlant {
            x: 12.5,
            z: -40.0,
            yaw: 1.25,
            scale: 0.9,
            species: 1,
            variant: 1,
        };
        let plants = [birch, AuthoredPlant { species: 3, variant: 0, ..birch }];
        save(&roads, &plants).expect("world with roads saves");
        let loaded = load_world_definition_from_sqlite(&path).expect("format 10 loads");
        assert_eq!(loaded.starting_roads, roads);
        assert_eq!(loaded.starting_plants, plants);

        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "ALTER TABLE world_starting_roads DROP COLUMN road_type; UPDATE world_definition_meta SET format_version = 9;",
            )
            .unwrap();
        let older = load_world_definition_from_sqlite(&path).expect("format 9 loads");
        let plain = roads.clone().map(|road| StartingRoad {
            road_type: String::new(),
            ..road
        });
        assert_eq!(older.starting_roads, plain);

        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "DROP TABLE world_starting_plants; UPDATE world_definition_meta SET format_version = 8;",
            )
            .unwrap();
        let older = load_world_definition_from_sqlite(&path).expect("format 8 loads");
        assert_eq!(older.starting_roads, plain);
        assert!(older.starting_plants.is_empty());

        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "DROP TABLE world_starting_roads; UPDATE world_definition_meta SET format_version = 7;",
            )
            .unwrap();
        let older = load_world_definition_from_sqlite(&path).expect("format 7 loads");
        assert!(older.starting_roads.is_empty());

        let mut off_world = roads[0].clone();
        off_world.points[0].0 = -129.0;
        assert!(save(&[off_world], &[]).is_err());
        let mut wrong_type = roads[1].clone();
        wrong_type.road_type = "builtin:country".into();
        assert!(save(&[wrong_type], &[]).is_err(), "a country road has 1 + 1 lanes");
        for wrong in [
            AuthoredPlant { x: 500.0, ..birch },
            AuthoredPlant { variant: 60, ..birch },
            AuthoredPlant { scale: 0.0, ..birch },
        ] {
            assert!(save(&[], &[wrong]).is_err(), "{wrong:?}");
        }
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn world_definition_rejects_unrepresentable_grid_layouts() {
        let config = WorldConfig::new(128.0, 128.0, 40.0, 10.0);
        for invalid in [
            WorldConfig {
                width_m: f32::MAX,
                ..config
            },
            WorldConfig {
                terrain_cell_m: f32::MIN_POSITIVE,
                ..config
            },
            WorldConfig {
                env_cell_m: f32::MIN_POSITIVE,
                ..config
            },
            WorldConfig {
                zone_cell_m: f32::MIN_POSITIVE,
                ..config
            },
            WorldConfig {
                width_m: 1.0e12,
                height_m: 1.0e12,
                ..config
            },
            WorldConfig {
                env_cell_m: 1000.0,
                ..config
            },
        ] {
            assert!(
                invalid.validate().is_err(),
                "unusable grid config accepted: {invalid:?}"
            );
        }
    }

    // A format-5 world holds heights and base elevation in units of 20 m: they load in metres,
    // as the code before format 6 reported them.
    #[test]
    fn format_5_world_definition_loads_heights_in_metres() {
        let path = temp_path("v5_metres");
        let config = WorldConfig::new(256.0, 128.0, 40.0, 10.0).with_base_elevation(2.0);
        let mut terrain = TerrainSystem::from_world_config(&config);
        terrain.set_height(0, 0, 3.0);
        terrain.set_height(4, 5, 7.5);
        save_world_definition_to_sqlite(
            &path,
            WorldDefinitionView {
                name: "Legacy Units",
                config: &config,
                terrain: &terrain,
                lake_fills: &[],
                open_water_fills: &[],
                resource_deposits: &ResourceDepositSystem::from_world_config(&config),
                authored_biomes: &AuthoredBiomes::from_world_config(&config),
                starting_roads: &[],
                starting_plants: &[],
            },
        )
        .expect("world definition should save");
        Connection::open(&path)
            .unwrap()
            .execute("UPDATE world_definition_meta SET format_version = 5", [])
            .unwrap();

        let loaded = load_world_definition_from_sqlite(&path).expect("format 5 loads");
        assert_eq!(loaded.config.terrain_base_elevation_m, 40.0);
        let metres: Vec<f32> = terrain.clone_source_dense().iter().map(|h| h * 20.0).collect();
        assert_eq!(loaded.terrain.clone_source_dense(), metres);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn world_definition_only_persists_touched_terrain_chunks() {
        let path = temp_path("chunk_count");
        let config = WorldConfig::new(1024.0, 1024.0, 40.0, 10.0);
        let mut terrain = TerrainSystem::from_world_config(&config);
        terrain.set_height(0, 0, 5.0);
        terrain.set_height(100, 100, 6.0);
        let resource_deposits = ResourceDepositSystem::from_world_config(&config);

        save_world_definition_to_sqlite(
            &path,
            WorldDefinitionView {
                name: "Sparse Save",
                config: &config,
                terrain: &terrain,
                lake_fills: &[],
                open_water_fills: &[],
                resource_deposits: &resource_deposits,
                authored_biomes: &AuthoredBiomes::from_world_config(&config),
                starting_roads: &[],
                starting_plants: &[],
            },
        )
        .expect("world definition should save");

        let conn = Connection::open(&path).expect("saved world definition should exist");
        let chunk_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM world_terrain_chunks", [], |row| {
                row.get(0)
            })
            .expect("chunk count query should succeed");
        assert_eq!(chunk_count, 2);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn version_one_world_definition_still_loads_as_dry_world() {
        let path = temp_path("v1_load");
        let conn = Connection::open(&path).expect("temp sqlite should open");
        conn.execute_batch(
            r#"
CREATE TABLE world_definition_meta(
    format_version INTEGER NOT NULL,
    name TEXT NOT NULL,
    width_m REAL NOT NULL,
    height_m REAL NOT NULL,
    terrain_cell_m REAL NOT NULL,
    terrain_chunk_m REAL NOT NULL,
    terrain_base_elevation_m REAL NOT NULL,
    env_cell_m REAL NOT NULL,
    zone_cell_m REAL NOT NULL
);
CREATE TABLE world_terrain_chunks(
    chunk_x INTEGER NOT NULL,
    chunk_z INTEGER NOT NULL,
    width_samples INTEGER NOT NULL,
    height_samples INTEGER NOT NULL,
    source_height_blob_f32_le BLOB NOT NULL,
    PRIMARY KEY(chunk_x, chunk_z)
);
"#,
        )
        .expect("v1 schema should create");
        conn.execute(
            "INSERT INTO world_definition_meta(format_version, name, width_m, height_m, terrain_cell_m, terrain_chunk_m, terrain_base_elevation_m, env_cell_m, zone_cell_m) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![1_i64, "Legacy World", 128.0_f32, 128.0_f32, 8.0_f32, 512.0_f32, 0.0_f32, 40.0_f32, 10.0_f32],
        )
        .expect("v1 metadata should insert");
        drop(conn);

        let loaded =
            load_world_definition_from_sqlite(&path).expect("v1 world definition should load");

        assert_eq!(loaded.name, "Legacy World");
        assert!(loaded.lake_fills.is_empty());
        assert!(loaded.open_water_fills.is_empty());
        assert!(DepositKind::ALL.iter().all(|kind| !loaded.resource_deposits.has_deposits(*kind)));
        let conn = Connection::open(&path).unwrap();
        for invalid in [-1.0, 0.0] {
            conn.execute(
                "UPDATE world_definition_meta SET terrain_cell_m = ?1",
                [invalid],
            )
            .unwrap();
            assert!(
                load_world_definition_from_sqlite(&path).is_err(),
                "invalid terrain spacing {invalid} was silently clamped"
            );
        }
        drop(conn);
        std::fs::remove_file(path).ok();
    }

    // Worlds stored before the aligned grid (10 m cells, 520 m chunks, sides off the 128 m
    // lattice) are refused at load with the rule they break.
    #[test]
    fn world_definition_off_the_world_rules_is_refused_with_the_rule() {
        let path = temp_path("off_rules");
        let config = WorldConfig::new(256.0, 256.0, 40.0, 10.0);
        save_world_definition_to_sqlite(
            &path,
            WorldDefinitionView {
                name: "Ruled",
                config: &config,
                terrain: &TerrainSystem::from_world_config(&config),
                lake_fills: &[],
                open_water_fills: &[],
                resource_deposits: &ResourceDepositSystem::from_world_config(&config),
                authored_biomes: &AuthoredBiomes::from_world_config(&config),
                starting_roads: &[],
                starting_plants: &[],
            },
        )
        .expect("world definition should save");
        assert!(load_world_definition_from_sqlite(&path).is_ok());
        let conn = Connection::open(&path).unwrap();
        for (update, rule) in [
            (
                "UPDATE world_definition_meta SET terrain_chunk_m = 520.0",
                "terrain chunk span must be 512 m",
            ),
            (
                "UPDATE world_definition_meta SET terrain_chunk_m = 512.0, terrain_cell_m = 10.0",
                "terrain_cell_m must be 2, 4 or 8 m",
            ),
            (
                "UPDATE world_definition_meta SET terrain_cell_m = 8.0, width_m = 500.0",
                "width_m must be a whole multiple of 128 m",
            ),
        ] {
            conn.execute(update, []).unwrap();
            let error = load_world_definition_from_sqlite(&path)
                .err()
                .expect("a world off the rules must not load")
                .to_string();
            assert!(error.contains(rule), "{error}");
        }
        drop(conn);
        std::fs::remove_file(path).ok();
    }

    // The New Game list's verdict (`UI-16`) is the load's outcome, with the load's message, for
    // a current world, an older format the loader converts, a world from before the aligned
    // grid, a newer format and damaged files.
    #[test]
    fn the_listing_verdict_matches_the_load() {
        let path = temp_path("listing_verdict");
        let config = WorldConfig::new(256.0, 256.0, 40.0, 10.0);
        save_world_definition_to_sqlite(
            &path,
            WorldDefinitionView {
                name: "Listed",
                config: &config,
                terrain: &TerrainSystem::from_world_config(&config),
                lake_fills: &[],
                open_water_fills: &[],
                resource_deposits: &ResourceDepositSystem::from_world_config(&config),
                authored_biomes: &AuthoredBiomes::from_world_config(&config),
                starting_roads: &[],
                starting_plants: &[],
            },
        )
        .expect("world definition should save");
        let agrees = |expected: Option<RefusalKind>, case: &str| {
            let listed = check_world_definition(&path);
            let loaded = load_world_definition_from_sqlite(&path);
            assert_eq!(listed.as_ref().err().map(|r| r.kind), expected, "{case}");
            assert_eq!(
                listed.err().map(|r| r.message),
                loaded.err().map(|e| e.to_string()),
                "{case}"
            );
        };
        agrees(None, "current format");
        let conn = Connection::open(&path).unwrap();
        for (update, expected, case) in [
            (
                "UPDATE world_definition_meta SET format_version = 5",
                None,
                "format 5, heights converted",
            ),
            (
                "UPDATE world_definition_meta SET format_version = 11",
                Some(RefusalKind::Newer),
                "newer format",
            ),
            (
                "UPDATE world_definition_meta SET format_version = 0",
                Some(RefusalKind::Older),
                "format 0",
            ),
            (
                "UPDATE world_definition_meta SET format_version = 6, terrain_chunk_m = 520.0",
                Some(RefusalKind::BeforeGrid),
                "before the aligned grid",
            ),
            (
                "UPDATE world_definition_meta SET terrain_chunk_m = 512.0, name = ' '",
                Some(RefusalKind::Damaged),
                "empty name",
            ),
            (
                "DROP TABLE world_definition_meta",
                Some(RefusalKind::Damaged),
                "no header table",
            ),
        ] {
            conn.execute(update, []).unwrap();
            agrees(expected, case);
        }
        drop(conn);
        for (bytes, case) in [
            (&b""[..], "empty file"),
            (
                &b"not a world, just bytes that are long enough to be no SQLite header"[..],
                "not SQLite",
            ),
        ] {
            std::fs::write(&path, bytes).unwrap();
            agrees(Some(RefusalKind::Damaged), case);
        }
        std::fs::remove_file(path).ok();
    }
}
