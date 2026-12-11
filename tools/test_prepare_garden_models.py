#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Checks of the garden plant converter (`VEG-41`) on the synthetic fixture family."""

import hashlib
import json
import struct

import numpy as np
import tempfile
import unittest
from pathlib import Path

import garden_fixture
from garden_fixture import CELLS, CUTOFF, FAMILY, MEMBERS, TIER_COLOURS, build, glb, write_png
from prepare_garden_models import (Refused, cell_coverage, cell_coverage_of, cell_levels, prepare, read_glb)
from prepare_tree_models import read_png

FAMILIES = {member: FAMILY for member in MEMBERS}


def convert(root, output):
    return prepare(root, list(MEMBERS), output, families=FAMILIES, cutout_size=garden_fixture.SIZE)


def edit_tier(export, member, tier, change):
    """Rewrites one tier's glTF document through `change` and restates its hash and triangles."""
    path = export / f"{member}_lod{tier}.glb"
    document, binary = read_glb(path)
    change(document)
    path.write_bytes(glb(document, binary))
    facts_path = export / f"{member}.model.json"
    facts = json.loads(facts_path.read_text())
    facts["lods"][tier]["sha256"] = hashlib.sha256(path.read_bytes()).hexdigest()
    facts_path.write_text(json.dumps(facts))


def edit_facts(export, member, change):
    path = export / f"{member}.model.json"
    facts = json.loads(path.read_text())
    change(facts)
    path.write_text(json.dumps(facts))


class GardenConverterTests(unittest.TestCase):
    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        self.tmp = Path(self._dir.name)
        self.root = self.tmp / "models"
        self.exports = build(self.root)

    def tearDown(self):
        self._dir.cleanup()

    def test_all_five_png_filters_round_trip(self):
        tmp_path = self.tmp
        rng = np.random.default_rng(7)
        for channels in (3, 4):
            image = rng.integers(0, 256, (11, 13, channels), dtype=np.uint8)
            write_png(tmp_path / "x.png", image)
            assert np.array_equal(read_png(tmp_path / "x.png"), image)


    def test_family_converts_and_twice_gives_equal_bytes(self):
        root, tmp_path = self.root, self.tmp
        first = convert(root, tmp_path / "a")
        convert(root, tmp_path / "b")
        names = sorted(p.name for p in (tmp_path / "a").iterdir())
        assert names == sorted(p.name for p in (tmp_path / "b").iterdir())
        for name in names:
            assert (tmp_path / "a" / name).read_bytes() == (tmp_path / "b" / name).read_bytes(), name
        assert [m["name"] for m in first["members"]] == list(MEMBERS)
        assert [len(m["tiers"]) for m in first["members"]] == [3, 4]
        # Image references are gone from every stripped tier; the material names stay.
        document, _ = read_glb(tmp_path / "a" / "testi_puu_lod0.glb")
        assert "images" not in document and "textures" not in document
        assert [m["name"] for m in document["materials"]] == ["testi_puu", "testi_puu_cutout"]
        assert "metallicRoughnessTexture" not in document["materials"][1]["pbrMetallicRoughness"]
        header = struct.unpack_from("<31I", (tmp_path / "a" / f"{FAMILY}_cutout_albedo.dds").read_bytes(), 4)
        assert header[2:4] == (garden_fixture.SIZE,) * 2 and header[6] == garden_fixture.SIZE.bit_length()


    def test_members_keep_their_slots_whatever_is_imported_when(self):
        # Round V41c: a member takes its slot in the families' fixed order; one of a two-member
        # family imported alone converts, its earlier sibling's slot reserved, and the sibling
        # fills that slot later without moving it. The same members in either import order give
        # the same bytes.
        root, tmp_path = self.root, self.tmp
        first = prepare(root, ["testi_puu"], tmp_path / "o", families=FAMILIES, cutout_size=garden_fixture.SIZE)
        assert first["members"][0] == {"name": "testi_pensas", "family": FAMILY, "reserved": True}
        assert first["members"][1]["name"] == "testi_puu" and "reserved" not in first["members"][1]
        assert not (tmp_path / "o" / "testi_pensas_lod0.glb").exists()
        document = prepare(root, ["testi_pensas"], tmp_path / "o", families=FAMILIES, cutout_size=garden_fixture.SIZE)
        assert [m["name"] for m in document["members"]] == ["testi_pensas", "testi_puu"]
        assert not any(m.get("reserved") for m in document["members"])
        convert(root, tmp_path / "all")
        for path in (tmp_path / "all").iterdir():
            assert path.read_bytes() == (tmp_path / "o" / path.name).read_bytes(), path.name
        # A first member alone lists no slot after it.
        alone = prepare(root, ["testi_pensas"], tmp_path / "p", families=FAMILIES, cutout_size=garden_fixture.SIZE)
        assert [m["name"] for m in alone["members"]] == ["testi_pensas"]
        # A garden.json out of the fixed order is refused.
        (tmp_path / "o" / "garden.json").write_text(json.dumps({"members": [{"name": "testi_puu"}]}))
        with self.assertRaises(Refused):
            prepare(root, [], tmp_path / "o", families=FAMILIES, cutout_size=garden_fixture.SIZE)


    def test_a_conversion_again_keeps_each_texture_uid(self):
        # Round LG1: Godot keeps a texture's uid in its .import file; a conversion over an
        # imported family keeps that line, so the import does not give the texture a new uid.
        root, tmp_path = self.root, self.tmp
        convert(root, tmp_path / "a")
        settings = tmp_path / "a" / f"{FAMILY}_albedo.png.import"
        assert "uid=" not in settings.read_text()
        lines = settings.read_text().splitlines()
        lines.insert(lines.index('type="CompressedTexture2D"') + 1, 'uid="uid://btestuid"')
        settings.write_text("\n".join(lines) + "\npath.s3tc=\"res://.godot/imported/x.ctex\"\n")
        convert(root, tmp_path / "a")
        convert(root, tmp_path / "b")
        kept = settings.read_text().splitlines()
        assert kept[kept.index('type="CompressedTexture2D"') + 1] == 'uid="uid://btestuid"'
        assert [line for line in kept if not line.startswith("uid=")] == \
            (tmp_path / "b" / settings.name).read_text().splitlines()


    @staticmethod
    def cell_levels_of_fixture():
        atlas = garden_fixture.cutout_atlas()
        return atlas, cell_levels(atlas, list(CELLS), CUTOFF)


    def test_per_cell_mips_keep_coverage_down_to_four_pixel_cells(self):
        atlas, levels = self.cell_levels_of_fixture()
        rows = cell_coverage(levels, list(CELLS), CUTOFF)
        for (x, y, w, h), cell in zip(CELLS, rows):
            target = cell_coverage_of(atlas[y:y + h, x:x + w, 3], CUTOFF)
            for level, (texels, coverage) in enumerate(cell):
                if min(w, h) >> level >= 4:
                    assert abs(coverage - target) <= 0.02, (x, y, level, coverage, target, texels)


    def test_no_cell_feeds_another_at_any_mip(self):
        _, levels = self.cell_levels_of_fixture()
        owner0 = np.full((garden_fixture.SIZE,) * 2, -1)
        for index, (x, y, w, h) in enumerate(CELLS):
            owner0[y:y + h, x:x + w] = index
        for level, image in enumerate(levels[1:], 1):
            step = 1 << level
            owner = owner0[step // 2::step, step // 2::step]
            assert np.all(image[..., 3][owner < 0] == 0), level
            for index, colour in enumerate(TIER_COLOURS):
                texels = image[..., :3][owner == index].astype(int)
                if len(texels):
                    assert np.abs(texels - colour).max() <= 1, (level, index)


    def refused_clause(self, breach):
        root, exports, tmp_path = self.root, self.exports, self.tmp
        member = "testi_puu"
        export = exports[member]

        def material_name(d):
            d["materials"][0]["name"] = "kuori"

        def blend(d):
            d["materials"][1]["alphaMode"] = "BLEND"

        def double_sided(d):
            d["materials"][1]["doubleSided"] = True

        def no_colour(d):
            del d["meshes"][0]["primitives"][1]["attributes"]["COLOR_0"]

        def extra_uv(d):
            primitive = d["meshes"][0]["primitives"][1]
            primitive["attributes"]["TEXCOORD_2"] = primitive["attributes"]["TEXCOORD_1"]

        def pivot(d):
            d["nodes"][0]["translation"] = [0.5, 0.0, 0.0]

        def cutoff(d):
            d["materials"][1]["alphaCutoff"] = 0.3

        tier_edits = {"material_name": material_name, "blend": blend, "double_sided": double_sided,
                      "no_colour": no_colour, "extra_uv": extra_uv, "pivot": pivot, "cutoff": cutoff}
        if breach in tier_edits:
            edit_tier(export, member, 1, tier_edits[breach])
        elif breach == "ceiling":
            # The count must match the file for the ceiling to be the clause that refuses it.
            edit_tier(export, member, 3, lambda d: d["accessors"][d["meshes"][0]["primitives"][1]["indices"]]
                      .update(count=d["accessors"][d["meshes"][0]["primitives"][1]["indices"]]["count"] + 30))
            edit_facts(export, member, lambda f: f["lods"][3].update(triangles=30))
        elif breach == "bounds":
            # Moves the cards of LOD1 outward by rewriting its positions in the binary chunk.
            path = export / f"{member}_lod1.glb"
            document, binary = read_glb(path)
            acc = document["accessors"][document["meshes"][0]["primitives"][1]["attributes"]["POSITION"]]
            view = document["bufferViews"][acc["bufferView"]]
            positions = np.frombuffer(binary, np.float32, acc["count"] * 3, view["byteOffset"]).copy()
            positions[0::3] *= 1.5
            binary = binary[:view["byteOffset"]] + positions.tobytes() + binary[view["byteOffset"] + positions.nbytes:]
            path.write_bytes(glb(document, binary))
            edit_facts(export, member, lambda f: f["lods"][1].update(
                sha256=hashlib.sha256(path.read_bytes()).hexdigest()))
        elif breach == "hash":
            path = export / f"{member}_orm.png"
            path.write_bytes(path.read_bytes() + b"\0")
        elif breach == "tiers":
            edit_facts(export, member, lambda f: f["lods"].pop())
        with self.assertRaises(Refused) as error:
            convert(root, tmp_path / "out")
        return str(error.exception)

    def test_breaches_are_refused_with_their_clause(self):
        for breach, clause in BREACHES:
            with self.subTest(breach=breach):
                self.tearDown()
                self.setUp()
                message = self.refused_clause(breach)
                self.assertIn(clause, message)


BREACHES = [
    ("material_name", "two material slots"),
    ("blend", "MASK, never BLEND"),
    ("double_sided", "never doubleSided"),
    ("no_colour", "attributes"),
    ("extra_uv", "attributes"),
    ("ceiling", "ceilings"),
    ("pivot", "one pivot"),
    ("bounds", "grown 10 %"),
    ("hash", "every file's hash"),
    ("cutoff", "file's cutoff"),
    ("tiers", "three tiers or a tree's four"),
]


if __name__ == "__main__":
    unittest.main()
