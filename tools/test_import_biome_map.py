"""Biome layer importer regressions (`VEG-53`): the stand codes, the sample frame, the drawing
order and the stored chunks; no Godot."""

import json
import sqlite3
import sys
import tempfile
import unittest
from pathlib import Path

# The importer's third-party modules are optional on a gate machine: without them the module
# skips, and says so, instead of failing the gate.
try:
    import numpy as np
    import pyogrio  # noqa: F401 (the importer reads its sources through it)
    import rasterio  # noqa: F401
    import shapely
    from shapely.geometry import box
except ImportError as missing:
    print(
        f"test_import_biome_map: SKIPPED, Python module {missing.name or missing} is missing "
        "(the biome importer tests need numpy, pyogrio, rasterio and shapely)",
        file=sys.stderr,
    )
    raise unittest.SkipTest(f"missing Python module {missing.name or missing}") from None

import import_biome_map as ib


class StandBiomeTest(unittest.TestCase):
    def test_codes_map_to_site_types(self):
        cases = [
            # (maingroup, subgroup, fertility, soiltype, development) -> biome
            ((1, 1, 1, 10, "04"), ib.HERB_RICH_FOREST),
            ((1, 1, 2, 20, "03"), ib.MESIC_FOREST),
            ((1, 1, 3, 10, "04"), ib.MESIC_FOREST),
            ((1, 1, 4, 10, "04"), ib.DRY_HEATH_FOREST),
            ((1, 1, 5, 10, "04"), ib.DRY_HEATH_FOREST),
            ((1, 1, 3, 40, "04"), ib.ROCKY_FOREST),
            ((1, 1, 7, 10, "04"), ib.ROCKY_FOREST),
            ((1, 1, 4, 12, "04"), ib.ESKER),
            ((1, 2, 3, 61, "04"), ib.SPRUCE_MIRE),
            ((1, 3, 5, 62, "03"), ib.PINE_MIRE),
            ((1, 4, 6, 62, None), ib.OPEN_MIRE),
            ((3, 1, 7, 40, None), ib.ROCKY_FOREST),
            ((2, 3, 6, 62, None), ib.PINE_MIRE),
            # A young stand is a clearcut whatever its site; a mire stays a mire.
            ((1, 1, 3, 10, "T1"), ib.CLEARCUT),
            ((1, 1, 3, 10, "A0"), ib.CLEARCUT),
            ((1, 1, 3, 10, "T2"), ib.MESIC_FOREST),
            ((1, 2, 3, 61, "T1"), ib.SPRUCE_MIRE),
            ((1, 1, None, 10, "04"), None),
        ]
        for codes, expected in cases:
            self.assertEqual(ib.stand_biome(*codes), expected, codes)


class FrameTest(unittest.TestCase):
    def test_pixel_centres_are_the_samples(self):
        # The DEM importer's frame: sample (i, j) at E = c_e - W/2 + i * cell, N = c_n + H/2 - j * cell.
        transform = ib.sample_transform(1024.0, 512.0, 8.0, 500_000.0, 7_000_000.0)
        for i, j in [(0, 0), (5, 3), (128, 64)]:
            e, n = transform @ (i + 0.5, j + 0.5)
            self.assertAlmostEqual(e, 500_000.0 - 512.0 + i * 8.0)
            self.assertAlmostEqual(n, 7_000_000.0 + 256.0 - j * 8.0)


def make_world(path: Path, size_m=1024.0, cell_m=8.0):
    conn = sqlite3.connect(path)
    conn.executescript(
        """CREATE TABLE world_definition_meta(format_version INTEGER NOT NULL, name TEXT NOT NULL,
        width_m REAL NOT NULL, height_m REAL NOT NULL, terrain_cell_m REAL NOT NULL,
        terrain_chunk_m REAL NOT NULL, terrain_base_elevation_m REAL NOT NULL,
        env_cell_m REAL NOT NULL, zone_cell_m REAL NOT NULL);"""
    )
    conn.execute(
        "INSERT INTO world_definition_meta VALUES (6, 'T', ?, ?, ?, 512.0, 0.0, 40.0, 10.0)",
        (size_m, size_m, cell_m),
    )
    conn.commit()
    conn.close()


class ImportTest(unittest.TestCase):
    def test_layers_draw_in_order_and_store_chunks(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            world = tmp / "world.sqlite"
            make_world(world)
            # Two GTK formations around the centre (500000, 7000000): an esker over the
            # whole west half and a moraine that is not drawn.
            eskers = tmp / "eskers.geojson"
            features = [
                {"type": "Feature", "properties": {"OBJECTID": 2, "DEPOSIT_TYPE_NAME": "Esker"},
                 "geometry": shapely.geometry.mapping(box(499_400, 6_999_400, 500_000, 7_000_600))},
                {"type": "Feature", "properties": {"OBJECTID": 1, "DEPOSIT_TYPE_NAME": "Hummocky moraine"},
                 "geometry": shapely.geometry.mapping(box(500_000, 6_999_400, 500_600, 7_000_600))},
            ]
            eskers.write_text(json.dumps({"type": "FeatureCollection", "features": features}))

            class Args:
                centre_e = 500_000.0
                centre_n = 7_000_000.0
                forest_stands = None
                topographic = None

            Args.eskers = str(eskers)
            conn = sqlite3.connect(world)
            grid, report = ib.build_layer(Args, 1024.0, 1024.0, 8.0)
            ib.write_layer(conn, grid, 8.0)
            conn.commit()
            # Sample (10, 64) lies at E 499592, N 7000000: in the esker; (100, 64) is not.
            self.assertEqual(grid[64, 10], ib.ESKER)
            self.assertEqual(grid[64, 100], ib.UNKNOWN)
            self.assertEqual(report["eskers"], 1)
            version = conn.execute("SELECT format_version FROM world_definition_meta").fetchone()[0]
            self.assertEqual(version, ib.WORLD_FORMAT_WITH_BIOMES)
            rows = conn.execute(
                "SELECT chunk_x, chunk_z, width_samples, height_samples, class_blob_u8 FROM world_biome_chunks ORDER BY chunk_z, chunk_x"
            ).fetchall()
            conn.close()
            # 129 x 129 samples in 64-sample chunks: 3 x 3, the east column wholly unknown.
            stored = np.full(grid.shape, ib.UNKNOWN, dtype=np.uint8)
            for cx, cz, w, h, blob in rows:
                stored[cz * 64:cz * 64 + h, cx * 64:cx * 64 + w] = np.frombuffer(blob, np.uint8).reshape(h, w)
            np.testing.assert_array_equal(stored, grid)
            self.assertNotIn(2, [cx for cx, *_ in rows])


if __name__ == "__main__":
    unittest.main()
