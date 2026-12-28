#!/usr/bin/env python3
"""
Write the authored biome layer (`VEG-53`) into an existing `WorldDefinition` SQLite asset.

The layer holds one class id per terrain sample (`world_biome_chunks`, world format 7), from real
open data where a source classifies the sample and 255 (unknown) elsewhere; the game fills the
gaps, the shore band and the water from its own rules when a world is created
(`rust/sim/src/simulation/biome/derive.rs`). Class ids follow `rust/sim/src/simulation/biome.rs`.

Sources, all in ETRS-TM35FIN (EPSG:3067), all CC BY 4.0 (attribution in CREDITS.md):

- `--forest-stands`: Finnish Forest Centre (Metsäkeskus) open forest stand data, the `stand`
  layer of the per-sheet GeoPackages `MV_<sheet>.zip` from
  https://avoin.metsakeskus.fi/aineistot/Metsavarakuviot/Karttalehti/. Private forest only.
- `--topographic`: National Land Survey Topographic Database per-sheet shapefiles
  `<sheet>L.shp.zip` / `<sheet>R.shp.zip` (themes `m_` terrain and `n_` terrain/2 polygons).
- `--eskers`: Geological Survey of Finland glaciofluvial and moraine formations as GeoJSON
  (GTK_Maapera_WMS layer 4, queried in EPSG:3067).

The sample frame is the DEM importer's (`import_dem_world_definition.py`): sample (i, j) lies at
E = centre_e - width/2 + i * cell, N = centre_n + height/2 - j * cell, and a polygon classifies
the samples whose point lies inside it. Layers are drawn in a fixed order, each over the last:

1. topographic forested mire (35412, 35422) -> pine mire; paludified land (35300) -> spruce
   mire; open forest land (39110) -> clearcut
2. forest stands, by `stand_biome`
3. GTK eskers (`Esker`, `Esker sand`, `Coarse grained esker core`) -> esker
4. topographic open mire (35411, 35421) -> open mire; field, garden, meadow, park, sports
   ground, cemetery (32611, 32612, 32800, 32900, 33100, 32200) -> meadow; sand (34300) ->
   esker; rock and boulder field (34100, 34700) -> rocky forest

Within a layer features are drawn in id order, so the output is deterministic: the same inputs
give the same bytes. Needs numpy, shapely, pyogrio and rasterio (`pip install numpy shapely
pyogrio rasterio`; `--report-dir` also uses Pillow for the preview).
"""

from __future__ import annotations

import argparse
import json
import sqlite3
import sys
import zipfile
from pathlib import Path

import numpy as np

UNKNOWN = 255
WORLD_FORMAT_WITH_BIOMES = 7
TERRAIN_CHUNK_M = 512.0

# Class ids, `rust/sim/src/simulation/biome.rs`.
MESIC_FOREST = 0
HERB_RICH_FOREST = 1
DRY_HEATH_FOREST = 2
ROCKY_FOREST = 3
SPRUCE_MIRE = 4
PINE_MIRE = 5
OPEN_MIRE = 6
LAKESHORE = 7
MEADOW = 8
ESKER = 9
CLEARCUT = 10
WATER = 11
CLASS_NAMES = [
    "mesic_forest", "herb_rich_forest", "dry_heath_forest", "rocky_forest", "spruce_mire",
    "pine_mire", "open_mire", "lakeshore", "meadow", "esker", "clearcut", "water",
]
# The terrain debug view's palette (terrain_surface.gdshaderinc), for the preview.
CLASS_COLORS = [
    (46, 122, 46), (122, 204, 56), (168, 117, 56), (143, 143, 153), (20, 87, 87), (122, 87, 158),
    (224, 140, 204), (102, 224, 235), (255, 219, 64), (250, 117, 31), (224, 41, 41), (20, 56, 178),
]
UNKNOWN_COLOR = (24, 24, 24)

# Topographic Database classes (`LUOKKA`), by drawing layer.
TOPO_UNDER_STANDS = {35412: PINE_MIRE, 35422: PINE_MIRE, 35300: SPRUCE_MIRE, 39110: CLEARCUT}
TOPO_OVER_STANDS = {
    35411: OPEN_MIRE, 35421: OPEN_MIRE,
    32611: MEADOW, 32612: MEADOW, 32800: MEADOW, 32900: MEADOW, 33100: MEADOW, 32200: MEADOW,
    34300: ESKER,
    34100: ROCKY_FOREST, 34700: ROCKY_FOREST,
}
# Drawn in this order inside the top layer, so rock lies over the meadow it outcrops in.
TOPO_OVER_ORDER = [OPEN_MIRE, MEADOW, ESKER, ROCKY_FOREST]
GTK_ESKER_TYPES = {"Esker", "Esker sand", "Coarse grained esker core"}
# Development classes of a stand without grown trees: open land (A0), seed-tree stand (S0), young
# seedling stand (T1) and seedlings under holdover trees (Y1). An advanced sapling stand (T2,
# trees to about 7 m) reads as young forest and keeps its site type.
CLEARCUT_DEVELOPMENT = {"A0", "S0", "T1", "Y1"}


def stand_biome(maingroup, subgroup, fertility, soiltype, development):
    """The biome of one Forest Centre stand from its open-data codes (Metsätietostandardi).

    maingroup 1 forest land, 2 scrub land, 3 waste land; subgroup 1 mineral soil, 2 spruce mire
    (korpi), 3 pine mire (räme), 4 open bog (neva), 5 fen (letto); fertility 1 grove (lehto),
    2 herb-rich heath (OMT), 3 mesic (MT), 4 sub-dry (VT), 5 dry (CT), 6 barren, 7 rock and sand,
    8 fell; soiltype 12 coarse sorted soil (glaciofluvial sand and gravel), 40 rock or boulders.
    Returns `None` for a stand the codes do not place.
    """
    mire = {2: SPRUCE_MIRE, 3: PINE_MIRE, 4: OPEN_MIRE, 5: OPEN_MIRE}
    if maingroup in (2, 3):
        if subgroup == 1:
            return ROCKY_FOREST
        if subgroup in (2, 3):
            return PINE_MIRE
        if subgroup in (4, 5):
            return OPEN_MIRE
        return None
    if subgroup in mire:
        return mire[subgroup]
    if development in CLEARCUT_DEVELOPMENT:
        return CLEARCUT
    if soiltype == 40 or (fertility is not None and fertility >= 7):
        return ROCKY_FOREST
    if soiltype == 12:
        return ESKER
    if fertility is None:
        return None
    if fertility == 1:
        return HERB_RICH_FOREST
    # OMT (2) is a rich heath forest, not a grove: its dominant biome is mesic.
    if fertility <= 3:
        return MESIC_FOREST
    return DRY_HEATH_FOREST


def sample_transform(width_m, height_m, cell_m, centre_e, centre_n):
    """The affine transform whose pixel (i, j) is centred on terrain sample (i, j)."""
    from rasterio.transform import Affine

    west = centre_e - width_m / 2.0
    north = centre_n + height_m / 2.0
    return Affine(cell_m, 0.0, west - cell_m / 2.0, 0.0, -cell_m, north + cell_m / 2.0)


def sample_bounds(width_m, height_m, cell_m, centre_e, centre_n):
    """(min_e, min_n, max_e, max_n) of every sample's pixel."""
    half = cell_m / 2.0
    return (
        centre_e - width_m / 2.0 - half,
        centre_n - height_m / 2.0 - half,
        centre_e + width_m / 2.0 + half,
        centre_n + height_m / 2.0 + half,
    )


def read_world(conn):
    format_version, width_m, height_m, cell_m = conn.execute(
        "SELECT format_version, width_m, height_m, terrain_cell_m FROM world_definition_meta"
    ).fetchone()
    return int(format_version), float(width_m), float(height_m), float(cell_m)


def draw(grid, transform, shapes):
    """Draws (geometry, class) pairs over `grid` in the given order; later shapes win."""
    from rasterio.features import rasterize

    if not shapes:
        return
    layer = rasterize(
        shapes, out_shape=grid.shape, transform=transform, fill=UNKNOWN, dtype="uint8",
        all_touched=False,
    )
    known = layer != UNKNOWN
    grid[known] = layer[known]


def vsizip_members(path: Path, suffix: str):
    with zipfile.ZipFile(path) as archive:
        return sorted(name for name in archive.namelist() if name.endswith(suffix))


def read_stands(directory: Path, bbox):
    """Stand polygons with their biome, deduplicated by stand id (each sheet repeats the stands
    crossing its edge), sorted by stand id."""
    import pyogrio

    stands = {}
    columns = ["standid", "maingroup", "subgroup", "fertilityclass", "soiltype", "developmentclass"]
    for archive in sorted(directory.glob("MV_*.zip")):
        for member in vsizip_members(archive, ".gpkg"):
            frame = pyogrio.read_dataframe(
                f"/vsizip/{archive}/{member}", layer="stand", bbox=bbox, columns=columns
            )
            for row in frame.itertuples(index=False):
                if row.standid in stands or row.geometry is None:
                    continue
                stands[row.standid] = (row.geometry, stand_biome(
                    _int_or_none(row.maingroup), _int_or_none(row.subgroup),
                    _int_or_none(row.fertilityclass), _int_or_none(row.soiltype),
                    None if row.developmentclass is None else str(row.developmentclass),
                ))
    return [stands[key] for key in sorted(stands)]


def _int_or_none(value):
    if value is None:
        return None
    try:
        if np.isnan(value):
            return None
    except TypeError:
        pass
    return int(value)


def read_topographic(directory: Path, bbox, classes):
    """Topographic polygons of the given classes as (geometry, biome, class, feature order),
    from the terrain themes of every sheet half, sorted for drawing."""
    import pyogrio

    features = []
    for archive in sorted(directory.glob("*.shp.zip")):
        for member in vsizip_members(archive, "_p.shp"):
            if not (member.startswith("m_") or member.startswith("n_")):
                continue
            frame = pyogrio.read_dataframe(
                f"/vsizip/{archive}/{member}", bbox=bbox, columns=["LUOKKA"]
            )
            for index, row in enumerate(frame.itertuples(index=False)):
                luokka = int(row.LUOKKA)
                if luokka in classes and row.geometry is not None:
                    features.append((row.geometry, classes[luokka], luokka, archive.name, member, index))
    features.sort(key=lambda f: (f[3], f[4], f[5]))
    return features


def read_eskers(path: Path, bbox):
    import pyogrio

    frame = pyogrio.read_dataframe(path, bbox=bbox)
    eskers = [
        (row.geometry, int(row.OBJECTID))
        for row in frame.itertuples(index=False)
        if row.DEPOSIT_TYPE_NAME in GTK_ESKER_TYPES and row.geometry is not None
    ]
    eskers.sort(key=lambda e: e[1])
    return [geometry for geometry, _ in eskers]


def build_layer(args, width_m, height_m, cell_m):
    samples_x = int(round(width_m / cell_m)) + 1
    samples_z = int(round(height_m / cell_m)) + 1
    grid = np.full((samples_z, samples_x), UNKNOWN, dtype=np.uint8)
    transform = sample_transform(width_m, height_m, cell_m, args.centre_e, args.centre_n)
    bbox = sample_bounds(width_m, height_m, cell_m, args.centre_e, args.centre_n)
    report = {"layers": {}}

    def count(name, before):
        changed = int(np.count_nonzero(grid != before))
        report["layers"][name] = changed

    if args.topographic:
        under = read_topographic(Path(args.topographic), bbox, TOPO_UNDER_STANDS)
        before = grid.copy()
        draw(grid, transform, [(f[0], f[1]) for f in under])
        count("topographic_under_stands", before)
    if args.forest_stands:
        stands = read_stands(Path(args.forest_stands), bbox)
        placed = [(geometry, biome) for geometry, biome in stands if biome is not None]
        report["stands"] = {"read": len(stands), "placed": len(placed)}
        before = grid.copy()
        draw(grid, transform, placed)
        count("forest_stands", before)
    if args.eskers:
        eskers = read_eskers(Path(args.eskers), bbox)
        report["eskers"] = len(eskers)
        before = grid.copy()
        draw(grid, transform, [(geometry, ESKER) for geometry in eskers])
        count("gtk_eskers", before)
    if args.topographic:
        over = read_topographic(Path(args.topographic), bbox, TOPO_OVER_STANDS)
        for biome in TOPO_OVER_ORDER:
            before = grid.copy()
            draw(grid, transform, [(f[0], f[1]) for f in over if f[1] == biome])
            count(f"topographic_{CLASS_NAMES[biome]}", before)
    report["samples"] = int(grid.size)
    report["classes"] = {
        CLASS_NAMES[c]: int(np.count_nonzero(grid == c)) for c in range(len(CLASS_NAMES))
    }
    report["unknown"] = int(np.count_nonzero(grid == UNKNOWN))
    return grid, report


def write_layer(conn, grid, cell_m):
    """Replaces `world_biome_chunks` with the layer's storage chunks (512 m; chunks wholly
    unknown are left out) and moves the world to format 7."""
    chunk = max(1, int(np.ceil(TERRAIN_CHUNK_M / cell_m)))
    conn.execute(
        """CREATE TABLE IF NOT EXISTS world_biome_chunks(
    chunk_x INTEGER NOT NULL,
    chunk_z INTEGER NOT NULL,
    width_samples INTEGER NOT NULL,
    height_samples INTEGER NOT NULL,
    class_blob_u8 BLOB NOT NULL,
    PRIMARY KEY(chunk_x, chunk_z)
)"""
    )
    conn.execute("DELETE FROM world_biome_chunks")
    rows, cols = grid.shape
    for chunk_z in range((rows + chunk - 1) // chunk):
        for chunk_x in range((cols + chunk - 1) // chunk):
            block = grid[chunk_z * chunk:(chunk_z + 1) * chunk, chunk_x * chunk:(chunk_x + 1) * chunk]
            if np.all(block == UNKNOWN):
                continue
            conn.execute(
                "INSERT INTO world_biome_chunks(chunk_x, chunk_z, width_samples, height_samples, class_blob_u8) VALUES (?, ?, ?, ?, ?)",
                (chunk_x, chunk_z, block.shape[1], block.shape[0], np.ascontiguousarray(block).tobytes()),
            )
    conn.execute(
        "UPDATE world_definition_meta SET format_version = MAX(format_version, ?)",
        (WORLD_FORMAT_WITH_BIOMES,),
    )


def write_preview(path: Path, grid):
    from PIL import Image

    palette = np.array(CLASS_COLORS + [UNKNOWN_COLOR] * (256 - len(CLASS_COLORS)), dtype=np.uint8)
    palette[UNKNOWN] = UNKNOWN_COLOR
    Image.fromarray(palette[grid]).save(path)


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[1])
    parser.add_argument("--world", required=True, help="World definition SQLite to update in place")
    parser.add_argument("--centre-e", type=float, required=True, help="World centre easting (EPSG:3067)")
    parser.add_argument("--centre-n", type=float, required=True, help="World centre northing (EPSG:3067)")
    parser.add_argument("--forest-stands", help="Directory of Forest Centre MV_<sheet>.zip files")
    parser.add_argument("--topographic", help="Directory of Topographic Database <sheet>[LR].shp.zip files")
    parser.add_argument("--eskers", help="GTK glaciofluvial and moraine formations GeoJSON")
    parser.add_argument("--report-dir", help="Directory for biome_report.json and biome_preview.png")
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    if not (args.forest_stands or args.topographic or args.eskers):
        raise SystemExit("give at least one of --forest-stands, --topographic, --eskers")
    world = Path(args.world)
    if not world.is_file():
        raise SystemExit(f"world definition not found: {world}")
    conn = sqlite3.connect(world)
    try:
        format_version, width_m, height_m, cell_m = read_world(conn)
        if format_version < 6:
            raise SystemExit(f"world format {format_version} predates metre heights; rebuild it first")
        grid, report = build_layer(args, width_m, height_m, cell_m)
        with conn:
            write_layer(conn, grid, cell_m)
        conn.execute("VACUUM")
    finally:
        conn.close()
    if args.report_dir:
        report_dir = Path(args.report_dir)
        report_dir.mkdir(parents=True, exist_ok=True)
        (report_dir / "biome_report.json").write_text(json.dumps(report, indent=2, sort_keys=True) + "\n")
        write_preview(report_dir / "biome_preview.png", grid)
    print(json.dumps(report["classes"] | {"unknown": report["unknown"]}, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
