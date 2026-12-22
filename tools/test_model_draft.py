# SPDX-License-Identifier: GPL-3.0-or-later
"""The model draft command (`TOOLS-33`). The unit tests run a stand-in for Godot and need no
build. `GodotDraftTests` drafts a generated model end to end through Godot and the game library;
it runs only with METRUM_MODEL_DRAFT_GODOT=1, which the gate's Godot chain sets after the build.
Every pack it writes is a temporary fixture: no test points `--mods` at the player's packs."""

import hashlib
import json
import os
from pathlib import Path
import stat
import struct
import sys
import tempfile
import unittest
import zlib

import model_draft

PACK = "drafttest"
ASSET = "building.residential.drafted_house"
NAME = "test_house"
BOUNDS = ([-5.35, 0.0, -6.84], [5.35, 9.5625, 6.84])

FAKE_GODOT = """#!/usr/bin/env python3
import json, os, sys
request, report = sys.argv[sys.argv.index("--") + 1:]
sent = json.load(open(request))
seen = {"request": sent, "xdg": os.environ["XDG_DATA_HOME"], "copied": sorted(os.listdir(sent["mods"]))}
copy = {"asset": os.path.join(sent["mods"], "p", "assets", "a"), "ledger": os.path.join(sent["mods"], "p", "l.json"), "passed": True}
json.dump({"status": "drafted", "summary": "fake summary", "seen": seen, "copy": copy}, open(report, "w"))
sys.exit(int(os.environ.get("FAKE_GODOT_EXIT", "0")))
"""


def png(width, height, rgb):
    """A minimal RGB PNG."""
    rows = b"".join(b"\x00" + bytes(rgb) * width for _ in range(height))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def box_glb(material):
    """A box over BOUNDS in one material whose maps are the export's PNGs, as one GLB."""
    low, high = BOUNDS
    corners = [[(low, high)[(i >> axis) & 1][axis] for axis in range(3)] for i in range(8)]
    faces = [(0, 2, 3, 1), (4, 5, 7, 6), (0, 1, 5, 4), (2, 6, 7, 3), (0, 4, 6, 2), (1, 3, 7, 5)]
    indices = [i for a, b, c, d in faces for i in (a, b, c, a, c, d)]
    positions = b"".join(struct.pack("<3f", *corner) for corner in corners)
    index_bytes = struct.pack(f"<{len(indices)}H", *indices)
    binary = positions + index_bytes
    while len(binary) % 4:
        binary += b"\x00"
    gltf = {
        "asset": {"version": "2.0"},
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1, "material": 0}]}],
        "materials": [{"name": material,
                       "pbrMetallicRoughness": {"baseColorTexture": {"index": 0},
                                                "metallicRoughnessTexture": {"index": 1}},
                       "normalTexture": {"index": 2}}],
        "textures": [{"source": 0}, {"source": 1}, {"source": 2}],
        "images": [{"uri": f"{NAME}_albedo_red.png"}, {"uri": f"{NAME}_orm.png"}, {"uri": f"{NAME}_normal.png"}],
        "buffers": [{"byteLength": len(binary)}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": len(positions), "target": 34962},
                        {"buffer": 0, "byteOffset": len(positions), "byteLength": len(index_bytes), "target": 34963}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 8, "type": "VEC3",
                       "min": list(low), "max": list(high)},
                      {"bufferView": 1, "componentType": 5123, "count": len(indices), "type": "SCALAR"}],
    }
    text = json.dumps(gltf).encode()
    while len(text) % 4:
        text += b" "
    total = 12 + 8 + len(text) + 8 + len(binary)
    return (struct.pack("<III", 0x46546C67, 2, total) + struct.pack("<II", len(text), 0x4E4F534A) + text
            + struct.pack("<II", len(binary), 0x004E4942) + binary)


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def write_fixture(root):
    """A models export with its sidecar, a role, and a packs folder with one empty pack."""
    export = root / "models/export"
    export.mkdir(parents=True)
    (root / "models/preview.png").write_bytes(png(16, 10, (90, 120, 160)))
    maps = {f"{NAME}_orm.png": (255, 128, 0), f"{NAME}_normal.png": (128, 128, 255)}
    variants = {"red": (180, 40, 30), "blue": (40, 60, 170)}
    for variant, rgb in variants.items():
        maps[f"{NAME}_albedo_{variant}.png"] = rgb
    for file, rgb in maps.items():
        (export / file).write_bytes(png(4, 4, rgb))
    for tier in range(4):
        (export / f"{NAME}_lod{tier}.glb").write_bytes(box_glb(NAME))
    ref = lambda file: {"file": file, "sha256": sha256(export / file)}
    sidecar = {
        "schema": "metrum-model-facts", "version": 1, "name": NAME, "path": f"buildings/residential/{NAME}",
        "source": {"commit": "0" * 40, "dirty": False, "blender": "5.2.0"}, "license": "CC-BY-4.0",
        "bounds": {"min": BOUNDS[0], "max": BOUNDS[1]},
        "footprint": [[5.0, -5.1], [5.0, 5.1], [-5.0, 5.1], [-5.0, -5.1]],
        "storeys": [{"floor_y_m": 0.7, "area_m2": 86.6}, {"floor_y_m": 3.8, "area_m2": 58.0}],
        "dwellings": 1,
        "doors": [{"id": "front", "kind": "entrance", "position": [-1.2, 0.7, 5.1], "facing": [0.0, 0.0, 1.0],
                   "width_m": 0.9, "height_m": 2.1, "main": True}],
        "lods": [dict(ref(f"{NAME}_lod{tier}.glb"), triangles=12) for tier in range(4)],
        "textures": {"orm": ref(f"{NAME}_orm.png"), "normal": ref(f"{NAME}_normal.png")},
        "variants": [{"id": variant, "albedo": f"{NAME}_albedo_{variant}.png",
                      "sha256": sha256(export / f"{NAME}_albedo_{variant}.png")} for variant in variants],
        "default_variant": "red",
        "preview": {"file": "../preview.png", "sha256": sha256(root / "models/preview.png")},
        "hero": False,
    }
    (export / f"{NAME}.model.json").write_text(json.dumps(sidecar, indent=2))
    (root / "role.json").write_text(json.dumps({
        "pack_id": PACK, "asset_id": ASSET, "display_name": "Drafted House",
        "zone_type": "residential", "density": "low", "level": 1}))
    pack = root / "mods" / PACK
    pack.mkdir(parents=True)
    (pack / "pack.toml").write_text(
        f'pack_id = "{PACK}"\nschema_version = 1\ndisplay_name = "Draft Test"\nversion = "0.1.0"\n'
        'author = "Tester"\nlicense = "CC-BY-4.0"\n')
    return export / f"{NAME}.model.json", sidecar


def tree(folder):
    """Every file under `folder` with its bytes."""
    return {path.relative_to(folder): path.read_bytes() for path in sorted(Path(folder).rglob("*")) if path.is_file()}


class CommandTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.sidecar, _ = write_fixture(self.root)
        self.godot = self.root / "fake-godot"
        self.godot.write_text(FAKE_GODOT)
        self.godot.chmod(self.godot.stat().st_mode | stat.S_IEXEC)

    def tearDown(self):
        self.temp.cleanup()

    def draft(self, *extra):
        report = self.root / "report.json"
        status = model_draft.main(["--sidecar", str(self.sidecar), "--role", str(self.root / "role.json"),
                                   "--mods", str(self.root / "mods"), "--godot", str(self.godot),
                                   "--profile-root", str(self.root), "--report", str(report), *extra])
        return status, json.loads(report.read_text()) if report.is_file() else None

    def test_mods_is_required(self):
        with self.assertRaises(SystemExit), open(os.devnull, "w") as quiet:
            stderr, sys.stderr = sys.stderr, quiet
            try:
                model_draft.main(["--sidecar", "s", "--role", "r"])
            finally:
                sys.stderr = stderr

    def test_godot_runs_in_a_throwaway_profile_on_a_copy_of_the_pack(self):
        before = tree(self.root / "mods")
        status, report = self.draft()
        self.assertEqual(status, 0)
        seen = report["seen"]
        self.assertTrue(Path(seen["xdg"]).is_relative_to(self.root))
        self.assertTrue(Path(seen["request"]["mods"]).is_relative_to(self.root))
        self.assertEqual(seen["copied"], [PACK])
        self.assertIsNone(seen["request"]["write_mods"])
        self.assertEqual(seen["request"]["role"]["asset_id"], ASSET)
        self.assertEqual(tree(self.root / "mods"), before)
        # The profile is gone after the run.
        self.assertEqual(sorted(p.name for p in self.root.iterdir() if p.name.startswith("metrum-model-draft.")), [])

    def test_a_dry_run_names_the_real_pack_as_target_and_drops_the_deleted_copys_paths(self):
        status, report = self.draft()
        self.assertEqual(status, 0)
        self.assertEqual(report["seen"]["request"]["target_mods"], os.path.abspath(self.root / "mods"))
        self.assertIsNone(report["seen"]["request"]["write_mods"])
        # The copy is gone with the profile: its paths are not reported as the real pack's.
        self.assertEqual(report["copy"], {"passed": True, "kept": False})
        status, report = self.draft("--keep-profile")
        self.assertTrue(report["copy"]["kept"])
        self.assertTrue(Path(report["copy"]["asset"]).is_relative_to(self.root))
        self.assertNotEqual(Path(report["copy"]["asset"]).parent.parent.parent, self.root / "mods")

    def test_source_commit_is_passed_as_given(self):
        self.assertEqual(self.draft("--source-commit", "034dc4c")[1]["seen"]["request"]["source_commit"], "034dc4c")
        self.assertIsNone(self.draft()[1]["seen"]["request"]["source_commit"])

    def test_check_asks_for_the_check_only_and_never_with_write(self):
        status, report = self.draft("--check")
        self.assertEqual(status, 0)
        self.assertTrue(report["seen"]["request"]["check"])
        self.assertIsNone(report["seen"]["request"]["write_mods"])
        self.assertFalse(self.draft()[1]["seen"]["request"]["check"])
        with self.assertRaises(SystemExit), open(os.devnull, "w") as quiet:
            stderr, sys.stderr = sys.stderr, quiet
            try:
                self.draft("--check", "--write")
            finally:
                sys.stderr = stderr

    def test_write_names_the_real_packs_folder_and_the_status_passes_through(self):
        os.environ["FAKE_GODOT_EXIT"] = "2"
        try:
            status, report = self.draft("--write")
        finally:
            del os.environ["FAKE_GODOT_EXIT"]
        self.assertEqual(status, 2)
        self.assertEqual(report["seen"]["request"]["write_mods"], os.path.abspath(self.root / "mods"))

    def test_the_pack_copy_leaves_out_the_packs_git_entry(self):
        pack = self.root / "mods" / PACK
        # The owner's pack: its git data outside, a `.git` pointer file in the folder.
        (pack / ".git").write_text("gitdir: /elsewhere/kuopio.git\n")
        (pack / "assets" / "a" / ".git").mkdir(parents=True)
        model_draft.copy_pack(self.root / "mods", PACK, self.root / "copy")
        copied = self.root / "copy" / PACK
        self.assertTrue((copied / "pack.toml").is_file())
        self.assertFalse((copied / ".git").exists())
        # Only the pack's own entry: a deeper `.git` is the pack's content, copied as it is.
        self.assertTrue((copied / "assets" / "a" / ".git").is_dir())
        (pack / ".git").unlink()
        (pack / ".git").mkdir()
        (pack / ".git" / "HEAD").write_text("ref: refs/heads/main\n")
        model_draft.copy_pack(self.root / "mods", PACK, self.root / "copy2")
        self.assertFalse((self.root / "copy2" / PACK / ".git").exists())

    def test_a_pack_id_that_is_a_path_is_refused(self):
        with self.assertRaises(ValueError):
            model_draft.copy_pack(self.root / "mods", "../mods", self.root / "copy")
        with self.assertRaisesRegex(ValueError, "lowercase letters, digits and hyphens"):
            model_draft.copy_pack(self.root / "mods", ".hidden", self.root / "copy")

    def test_a_role_without_pack_id_takes_the_only_pack(self):
        role = json.loads((self.root / "role.json").read_text())
        del role["pack_id"]
        (self.root / "role.json").write_text(json.dumps(role))
        status, report = self.draft()
        self.assertEqual(status, 0)
        self.assertEqual(report["seen"]["request"]["role"]["pack_id"], PACK)
        # Dot-names, links and folders without pack.toml are no packs.
        (self.root / "mods" / ".git").mkdir()
        (self.root / "mods" / "loose").mkdir()
        self.assertEqual(model_draft.with_pack_id(role, self.root / "mods")["pack_id"], PACK)
        (self.root / "mods" / "second").mkdir()
        (self.root / "mods" / "second" / "pack.toml").write_text("")
        with self.assertRaisesRegex(ValueError, "holds 2 packs"):
            model_draft.with_pack_id(role, self.root / "mods")
        self.assertEqual(model_draft.with_pack_id(dict(role, pack_id="x"), self.root / "mods")["pack_id"], "x")
        self.assertEqual(self.draft()[0], 1)

    def test_paths_in_the_pack_copy_are_reported_as_mods_paths(self):
        status, report = self.draft()
        self.assertEqual(status, 0)
        # The stand-in reports the copy's packs folder, which the profile no longer holds.
        self.assertEqual(report["seen"]["request"]["mods"], os.path.abspath(self.root / "mods"))
        copy, mods = str(self.root / "p" / "draft-mods"), "/packs"
        report = {"error": f"assets/x: Missing referenced file: {copy}{os.sep}kuopio{os.sep}a.png",
                  "copy": {"asset": f"{copy}{os.sep}kuopio"}, "lines": [copy, f"{copy}-other"], "exit": 2}
        self.assertEqual(model_draft.unprofile(report, copy, mods), {
            "error": f"assets/x: Missing referenced file: /packs{os.sep}kuopio{os.sep}a.png",
            "copy": {"asset": f"/packs{os.sep}kuopio"}, "lines": ["/packs", f"{copy}-other"], "exit": 2})

    def test_labels_name_pack_and_asset_even_when_missing(self):
        self.assertEqual(model_draft.label({"pack_id": "kuopio", "asset_id": "a.b"}), "kuopio:a.b")
        self.assertEqual(model_draft.label({"asset_id": "a.b"}), "(no pack_id):a.b")


class FreshWorktreeTests(unittest.TestCase):
    def project(self, root):
        project = Path(root) / "project"
        (project / "bin").mkdir(parents=True)
        (project / "bin/metrum_rise.gdextension").write_text("")
        (project / "bin/metrum_rise.gdextension.uid").write_text("")
        return project

    def test_a_project_without_godot_folder_gets_the_extension_list(self):
        with tempfile.TemporaryDirectory() as root:
            project = self.project(root)
            model_draft.ensure_extension_list(project)
            listed = project / ".godot/extension_list.cfg"
            self.assertEqual(listed.read_text(), "res://bin/metrum_rise.gdextension\n")
            listed.write_text("kept")
            model_draft.ensure_extension_list(project)
            self.assertEqual(listed.read_text(), "kept")

    def test_a_missing_library_is_named(self):
        with tempfile.TemporaryDirectory() as root:
            project = self.project(root)
            self.assertIn("no game library", model_draft.missing_library(project))
            (project / "bin/libmetrum_rise.so").write_text("")
            self.assertEqual(model_draft.missing_library(project), "")


@unittest.skipUnless(os.environ.get("METRUM_MODEL_DRAFT_GODOT") == "1", "needs Godot and the built library")
class GodotDraftTests(unittest.TestCase):
    """A generated model drafted through Godot into a temporary packs folder."""

    def test_draft_write_and_stale_report(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            sidecar_path, sidecar = write_fixture(root)
            mods = root / "mods"
            report_path = root / "report.json"

            def draft(*extra):
                status = model_draft.main(["--sidecar", str(sidecar_path), "--role", str(root / "role.json"),
                                           "--mods", str(mods), "--profile-root", str(root),
                                           "--report", str(report_path), *extra])
                return status, json.loads(report_path.read_text())

            status, report = draft()
            self.assertEqual((status, report["status"]), (0, "drafted"), report)
            self.assertEqual(report["acceptance"]["failures"], [], report)
            self.assertFalse((mods / PACK / "assets").exists(), "a draft without --write writes nothing")

            status, report = draft("--write")
            self.assertEqual((status, report["status"]), (0, "written"), report)
            asset = mods / PACK / "assets" / ASSET
            for file in ("asset.toml", "thumbnail.webp", f"{NAME}_lod3.glb", f"colours/{NAME}_albedo_blue.png"):
                self.assertTrue((asset / file).is_file(), file)
            self.assertTrue((mods / PACK / "model_sources" / f"{ASSET}.json").is_file())
            installed = tree(mods)

            status, report = draft("--check")
            self.assertEqual((status, report["status"], report["acceptance"]["failures"]), (0, "checked", []), report)
            self.assertEqual(tree(mods), installed, "a check writes nothing")

            status, report = draft("--write")
            self.assertEqual((status, report["status"], report["stale"]), (0, "existing", []), report)
            sidecar["doors"][0]["position"][0] = -2.0
            sidecar["dwellings"] = 2
            sidecar_path.write_text(json.dumps(sidecar))
            status, report = draft("--write")
            self.assertEqual((status, report["status"]), (2, "existing"), report)
            checks = {line["check"] for line in report["stale"]}
            self.assertTrue({"facts", "entrance", "capacity"} <= checks, report)
            self.assertEqual(tree(mods), installed, "an existing asset is never overwritten")


if __name__ == "__main__":
    unittest.main()
