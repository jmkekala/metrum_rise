# Asset Editor / Importer Design Spec

## Purpose

Metrum Rise needs a dedicated asset-authoring tool for first-party content and modders. The tool lets creators import and validate game-ready assets without starting a live city simulation. It remains consistent with the performance constraints of the main game: the importer can do expensive offline work, but the shipped runtime assets must be cheap to load and render.

The editor is not a replacement for Blender or other DCC tools. It is a constrained packaging, validation, preview, and metadata-authoring tool that turns external art assets into Metrum Rise content packs.

## Document Conventions

This document is standalone. It is written to be usable by another engineer or another AI without prior conversational context.

Interpretation rules:

- Sections outside `Later / Ecosystem Extensions` are the active v1 specification unless a section explicitly says otherwise.
- `Current repository state` means descriptive information about the present codebase, not a v1 requirement.
- `Later / Ecosystem Extensions` means non-blocking future design material that does not gate the first implementation pass.
- `must` means required for the v1 contract.
- `may` means allowed but optional.

Terminology note:

- `lot_width_cells` and `lot_depth_cells` are authored building footprint dimensions in zoning cells; they do not imply a cadastral parcel system.
- `plot` in this document means an editor preview footprint or buildable rectangle.
- `category` in this document means asset-catalog grouping unless a section explicitly talks about `zone_type`.

## Building colour schemes

Model exposes asset-wide named schemes, separate preview selection and default selection,
confirmed source-folder discovery, manual texture selection, and Default only / Random scheme
spawn metadata. Gameplay applies the authored policy through `RENDER-08` below.

The manifest contract is optional `building.appearance`: `default_scheme`, `spawn`
(`default_only` / `random_scheme`, defaulting to `random_scheme` because authoring several
schemes usually means a varied street), and `schemes`. Each scheme has a stable lowercase
`id`, editable `name`, and material `overrides`. An override identifies a unique mesh-part
`part` name and an explicit `materials` name for every LOD, nearest first. Optional `albedo`,
`orm`, `normal`, and `emission` paths are asset-relative; omitted channels retain source values.
Repeated primitives may share one source material, but duplicate named material definitions
are ambiguous and must be corrected. No material-slot-order inference is allowed.

Discovery lists matching `<base>_albedo_<id>.<extension>` siblings for confirmation only;
it never edits models or adds schemes silently. Arbitrary filenames remain manually authorable.
The workflow preserves schemes through draft history, export and reopening, deduplicates
texture dependencies, and previews all LODs/day/night without rebuilding geometry.

Publication copies only the textures a model references, so an asset reopened from the library
sees just its own albedo. Discovery therefore scans the folder holding the resolved albedo and
offers `Scan another folder…`, which re-runs the same read-only candidate search against the
original modelling export. Confirmed candidates become ordinary scheme dependencies and are
copied on the next publish. The per-LOD material mapping stays explicit in the document, but
the dialog preselects a tier that has a single source material and otherwise matches LOD0's
chosen name; only a genuinely ambiguous tier is left for the author to resolve.

Published colour texture names are derived from the current schemes alone (`TOOLS-08`), never
from editing history. In manifest order (scheme, override, then albedo/ORM/normal/emission),
each distinct source path gets `colours/<file>`; a later source with the same file name gets
`colours/<n>_<file>`. The editor's working `<n>_` prefix, which only keeps names unique within
one session, is stripped first, so replacing a texture keeps its plain name. Republishing an
asset therefore normalizes names left by earlier edits.

## V1 Design Constraints

The first implementation must stay narrow. The asset editor is a packaging, validation, preview, and metadata-authoring tool, not a general-purpose content pipeline for every asset type or every possible runtime behavior.

Core v1 constraints:

- The editor must be a separate tool. Modders need a stable preview sandbox, not a live city with traffic, demand, and simulation noise.
- The preview sandbox uses a `500 m x 500 m` map. That size is sufficient for scale validation, lighting checks, prop placement, and vehicle/character reference scenes.
- Asset metadata must be authored outside raw model files. Building footprint size, jobs, asset category, pack membership, author, and licensing are manifest data, not mesh data.
- Pack enable-disable support is required. The content system must support curation at the pack level from the beginning.

V1 non-goals and hard limits:

- Asset reference spaces are class-specific. Cells are appropriate for zoned buildings and some parks, but not for vehicles or characters. Vehicles need lane-width and turning-radius references; characters need sidewalk, doorway, and camera-distance references.
- Roads are out of scope for the first importer. Road assets are network templates with lane, sidewalk, marking, junction, and topology metadata, not ordinary imported meshes.
- Runtime skeletal crowd animation is out of scope. The editor may ingest rigged source assets, but shipped character runtime content must be static, billboarded, or VAT-baked.
- `3 x 3` is only a preset, not a design limit. Building assets must declare explicit `lot_width_cells` and `lot_depth_cells`.
- The fixed `ZONING_DEPTH` storage model is not acceptable for the long-term asset pipeline. It must be replaced by dynamic zoning extents so building size is limited by painted zoning and map space rather than a compile-time constant.

## Product Shape

Build a separate `asset_editor` executable or launch mode inside the same Godot + Rust project family.

Rationale:

- Godot already gives scene importing, material preview, cameras, lighting, gizmos, thumbnails, and export workflows.
- The runtime and the editor can share the same asset schema and validation rules.
- This keeps the content pipeline consistent with the main game instead of creating a second rendering stack.

Runtime shape:

- Launch into a stripped-down sandbox scene.
- No demographics, no active `AgentSystem`, no demand simulation, no immigration.
- Small world sandbox, for example `WorldConfig::editor_sandbox()`.
- A few preview templates:
  - Flat studio scene
  - Zoned roadside scene
  - Sidewalk + lane scene
  - Day/night lighting scene

The editor follows an in-engine preview model while still keeping explicit metadata files instead of hiding footprint metadata and asset data inside scene files.

## Scope Split

V1 scope includes four authoring targets:

1. Zoned buildings
2. Props / environment details
3. Vehicles
4. Character source assets for offline baking

V1 excludes:

- Full road authoring
- Junction authoring
- Rail/ship/air infrastructure authoring
- Runtime skeletal crowd animation
- Arbitrary simulation scripting inside assets

## Canonical Asset Format

Use `glTF 2.0`, preferably binary `.glb`, as the canonical 3D asset format.

Rationale:

- Godot recommends `glTF 2.0` for 3D scenes.
- It preserves meshes, materials, UVs, skeletons, and animation clips better than older interchange formats.
- It is more pipeline-friendly than OBJ and less awkward than keeping FBX as the canonical shipped format.

Import policy:

- First-class supported source: `.glb`
- Acceptable source for authoring convenience: `.fbx`, but convert it to `.glb` during import or baking
- Do not make raw `.fbx` the canonical packaged format

Texture inputs:

- Required: base color / albedo
- Optional but recommended: normal
- Optional: ORM packed texture or separate roughness / metallic / AO
- Optional: emission
- Optional: opacity mask

Packaged runtime outputs:

- `.glb` for static meshes
- `.png` or engine-imported textures for standard materials
- `.exr` only where VAT baking needs float texture data

## Runtime Ownership

Meshes and textures do not "live in Rust".

Responsibility split:

- Rust owns asset manifests, metadata validation, gameplay categories, footprint rules, pack enable-disable state, and any simulation-facing IDs.
- Godot runtime owns mesh loading, texture loading, material setup, thumbnails, and actual rendering.

Rationale:

- Rust is the simulation/backend layer, not the rendering asset system.
- Godot already has the runtime APIs for loading and instantiating meshes, textures, and scenes.
- Keeping binary art assets in Rust would make modding harder, not easier.

Architecture split:

- Rust reads `pack.toml` and `asset.toml`.
- Godot reads referenced `.glb`, `.png`, `.exr`, and related runtime assets.
- The renderer requests only the metadata and asset IDs it needs from Rust.

## Modding And Deployment

For a moddable shipped game, custom assets do not require import into the Godot project under `res://`.

Current repository state:

- Buildings load raw model files from the enabled packs in `user://mods/`. Explicit pack reload
  replaces both the Rust registry and normal/deserted rendering meshes, including changed files
  under an existing asset ID and removed parts. Disabling every pack clears both owners.
- The asset editor scans all installed packs once per browser refresh, independently of the
  gameplay selection. Gameplay passes an explicit pack-ID array; the authoring API requests
  all packs through the same registry loader.
- Cars load their bundled `.glb` mesh and texture sources at runtime so fresh project-cache
  launches do not depend on `godot/.godot/imported` files; VAT pedestrians already use runtime
  VAT assets, still from project-bundled paths.

Building polling (`AUDIT-01-F5`) uses one refresh per 30 process frames in both windowed and
headless execution. Asset-instance setup owns the aligned packed requests; periodic refresh
reuses them. The all-city Rust transform scans remain a separate audit item.

Matched headless release-extension measurements use `godot --headless --path godot --script
res://tests/building_asset_reload_test.gd -- --benchmark-building-poll`, CPU affinity 0,
`RAYON_NUM_THREADS=24`, `METRUM_DEBUG=0`, and five alternating process pairs. An empty world with
one generated asset containing 2 / 128 / 1,024 mesh parts measures completed request/bridge/upload
calls, excluding busy replies, fixture import and node setup. Medians change from **12.05 / 272.85 /
2,498.85 µs** to **9.90 / 183.85 / 1,598.35 µs**. These are boundary costs, not populated-city
rendering acceptance.

Shipped design:

- Built-in first-party content can remain bundled with the game.
- V1 canonical mod install location: `user://mods/`
- Release bootstrap content may be bundled under `res://bootstrap/mods/`; startup installs each
  pack into `user://mods/` whole and updates only the game's untouched copies, never merging
  into a pack ([after an update](#bundled-packs-and-worlds-after-an-update-tools-17)).
  Every bundled `.glb` and `.png` imports as `keep` (`TOOLS-15`): export otherwise packs only
  the imported form, and the copy would install `.import` stubs instead of the files. The copy
  skips `.import` sidecars, so an installed pack holds only its files, as in an export.
- Fresh profiles seed `user://active_packs.cfg` with the bundled `parking` pack enabled. Once the
  player saves pack selection, even an empty enabled list is preserved as intentional.
- The game bundles no building pack (`TOOLS-32`): a player imports one, and an imported pack
  installs disabled. The Kenney building pack is test-only, in `godot/tests/mods/kenney/`, which
  the export presets exclude with the rest of `tests/`. Rust test and benchmark cities register
  it with the bundled packs (`FIXTURE_PACK_ROOTS`, `nodes/sim/core/scenario.rs`), and Godot
  tests that need both load a copy of the two folders (`tests/test_packs.gd`). A development
  run (not an export template) also seeds it into `user://mods/` and enables it by default, so
  saved test cities keep their buildings.
- Without a building pack the zones stay empty, so the game says so: the zoning palette greys a
  profile no enabled pack has a building for, with a tooltip saying why, and the New Game dialog
  shows one line pointing to Options > Mods when no profile has one. Both answers come from Rust,
  by the allocator's own spawn filter ([zoning API](archive/zoning_cells_2026-12-17.md#4-public-runtime-api)).

```text
user://mods/
```

- Each mod pack contains raw packaged assets plus human-authored manifest files.
- The shipped game scans enabled packs at startup and loads them at runtime.
- No Godot Editor import database is required for user mod packs.

Distinction:

- Godot runtime is required, because the game renders through Godot.
- Godot Editor is not required for mod users.

### Bundled packs and worlds after an update (`TOOLS-17`)

Done 2026-11-26 (rounds T17-1 and T17-2). At every start `UserDataBootstrap.run`
(`godot/scripts/core/user_data_bootstrap.gd`) brings the game's bundled packs and worlds from
`res://bootstrap/` into the profile; the rules live in Rust (`rust/sim/src/assets/bundled.rs`).

The player's rule: a bundled pack or world the player has not changed follows the game's
updates. Once the player changes it (editing a pack in the asset editor, saving over a world),
the copy is theirs and stops updating; for a pack Options > Mods says so under the pack's name,
for a world only the debug channel does (decision D3 (a)). To get the game's version of a pack
back, press its `Restore…` in Options > Mods (below), or delete the pack folder (Options > Mods >
Show folder; the game refuses to remove a bundled pack itself); for a world, delete the world
file. A deleted entry is installed again at the next start.

Rule: an entry (a world file `worlds/<name>` or a pack folder `mods/<name>`) is wholly the
game's or wholly the player's, never merged file by file. The game records the digest of every
bundled entry it installs; when the bundle changes, the game's untouched copy is replaced and a
copy the player changed stays theirs.

- **Manifest** `godot/bootstrap/manifest.sha256`, committed and compiled into the library: one
  `sha256sum` line `<hex>  <worlds|mods>/<name>` per entry the bootstrap seeds (not
  `.`-prefixed, not `*.import`), sorted by path. A world's digest is the file's SHA-256. A pack's
  is the SHA-256 of its own `sha256sum` lines (`<hex>  <relative path>\n`, paths with `/`,
  sorted bytewise) over every regular file the bootstrap copies; symbolic links are not
  followed. It sits beside `mods/` and `worlds/`, so it is never seeded and the release smoke
  test's comparison of `mods` and `worlds` does not see it. The Rust test
  `the_committed_manifest_matches_the_bootstrap_folder` fails when it is stale (and says so
  plainly when the files are Git LFS pointer stubs); regenerate it with
  `cargo test --lib assets::bundled::tests::write_bundled_manifest -- --ignored --exact`.
- **A bundled pack's version** (`TOOLS-47`): whoever changes a bundled pack's content raises
  `version` in its `pack.toml` (semantic-version precedence; `pack.toml` is content, so the
  change of `version` is part of the new digest). `godot/bootstrap/pack_versions.txt` sits beside
  the manifest and is written with it: `<version>  mods/<name>` per pack. When a pack's digest
  differs from the committed manifest's while its version is not above the committed one, the
  freshness test fails and the regenerate command refuses, with "`<name>` changed: raise
  `version` in its `pack.toml` (committed …, found …) and regenerate". Each regeneration is
  compared with the last, so change, raise and regenerate once per change set. Only the tests
  read the file: the update rule above still goes by digest, and a version is only shown
  (Options > Mods, the share dialog and archive name, the import prompt). The rule started at
  `0.1.0` for both packs: no release shipped an earlier content.
- **Receipt** `user://bundled.toml`, outside `mods/` and `worlds/`: `[entries."<path>"]` with
  `revision` (the bundled digest last reconciled) and `owner` (`game` or `player`). It is
  written once per start, atomically, after every step was tried, with the steps that
  succeeded; a start with nothing to do does not write it. A failed step is not recorded and is
  planned again at the next start.
- **Steps**: `AssetAuthoringFiles.bundled_plan` returns the plan. For a seed or a replace
  GDScript copies the bundled entry into the hidden sibling `.bundled-<name>`; for a stale pack
  from before the receipt it first moves the installed folder to the system Trash
  (`OS.move_to_trash`). `bundled_commit` then does the profile side in Rust: renames the staged
  copy into place (a replace first renames the game's old copy to `.bundled-<name>.replaced`
  and removes it after), removes a dropped world, or removes leftover siblings; it never
  follows a symbolic link or overwrites an entry. `bundled_record` writes the receipt. Hidden
  siblings are invisible to the pack scanner, Options > Mods, the asset editor and the world
  and Load browsers, which all skip `.`-prefixed names, and are removed at the next start when
  an interrupted step leaves one.
- **The first finished start writes the receipt**, even when no step succeeded, so the rules for
  a profile from before the receipt (the legacy table, the Trash) apply once: a pack the player
  edits afterwards is never taken for a stale one. Recording at the end rather than per step
  also means a crash during that first start leaves no receipt: every finished step then reads
  as an adoption or a fresh seed, and the stale packs not yet reached still go to the Trash.
- **The Trash**: Godot's `OS.move_to_trash` (Linux: `gio trash`, then `kioclient5`,
  `gvfs-trash`, then the freedesktop Trash folder itself; Windows: the Recycle Bin; macOS: the
  Finder's Trash). Where it fails, nothing is deleted: the stale pack stays, a warning names it,
  the step is not recorded, and the next start, now with a receipt, keeps the copy as the
  player's. Verified on Linux headless with an isolated profile (the folder landed in that
  profile's own `Trash`); Windows and macOS are not tried.
- **Restore** (Options > Mods, round T17-3b): a bundled pack whose receipt entry says `owner =
  player` and whose installed copy is a folder offers `Restore…`
  (`AssetAuthoringFiles.bundled_restorable`, one receipt read and a stat per bundled pack).
  After the player confirms, `bundled_restore` plans the start-up's own `trash_and_replace` step
  for that pack at the manifest's revision (refused for a pack the game does not bundle, a copy
  the receipt holds as the game's, no receipt, a link or file, or a staging or retired sibling
  an earlier step left); `UserDataBootstrap.restore_bundled` carries it out with the bootstrap's
  own helpers (the player's copy to the system Trash, the bundled copy staged and committed) and
  `bundled_record` writes the entry as `owner = game`. If the Trash fails nothing is deleted or
  recorded and the panel says so; if the copy or commit fails after the Trash, the pack is absent
  (or a sibling is left) and the next start installs the game's version. A pack enabled in the
  running city is refused, as Remove and an import over it are; at the main menu the restored
  files load when a city starts. Worlds have no Restore. What the receipt can tell: that the
  copy is the player's and stops updating. It cannot tell whether the copy still differs from
  the game's (a player's entry is never hashed again) nor whether the game's version changed
  since the copy became theirs (the player's `revision` follows the manifest at every start), so
  the note says only that the copy no longer follows the game's updates, and adds "The game's
  version is v<version>." when the bundled `pack.toml` names a version other than the copy's
  (the `TOOLS-47` rule raises it with each content change). The receipt gains no field.
- The development `kenney` pack (`res://tests/mods`, not in exports) is still only copied when
  missing (decision D7 (a)).

| Receipt vs manifest | Installed copy | Step |
| --- | --- | --- |
| same revision | present | nothing, no hashing |
| any | absent | seed, game's |
| revision differs, player's | present | keep, record the new revision, no hashing |
| revision differs, game's | equals the bundle | adopt, game's |
| revision differs, game's | equals the receipt | replace with the bundled one |
| revision differs, game's | neither | keep, player's (one debug log line) |
| not in the receipt | equals the bundle | adopt, game's |
| not in the receipt, no receipt file | a world with a known shipped digest | replace |
| not in the receipt, no receipt file | a differing pack | to the system Trash, bundled one installed |
| not in the receipt | otherwise | keep, player's |
| any | a symbolic link, or a file where a pack belongs | keep, player's |
| in the receipt, not in the manifest | game's world equal to the receipt | remove |
| in the receipt, not in the manifest | a pack, a changed or player's world, or absent | keep, drop from the receipt |
| no receipt file, not in the manifest | a world with a known shipped digest | remove |

The known shipped digests (the legacy table, which replaced the bootstrap's
`SUPERSEDED_WORLDS`) are those of every world copy seeded before the receipt: the old 18,000 m
Kuopio, the old 500 m `test` world and the unreleased 18,432 m Kuopio with rivers. An unreadable
receipt is reported and taken as an empty one, never as a profile from before it, so nothing
goes to the Trash. A leftover staging or retired sibling is removed first. The plan's problems
(an unreadable receipt or installed copy) and each step that changed something are logged on
the `events` debug channel (`bundled: ...`).

Cost: a start with nothing to do reads the receipt and stats three paths per entry (the entry,
its staging and its retired sibling), reading no installed file, copying nothing and writing
nothing: under 1 ms with the debug library. After an update each changed game-owned entry is
hashed once and copied once; a player's entry is hashed once, when it becomes theirs. The
bootstrap runs on the main thread before the menu; measured once (2026-11-26, debug library,
isolated profile, warm page cache), the start that replaced the 22 MB Kuopio took 153 ms
(137 ms of it hashing the installed copy), a fresh install 22 ms and a profile from before the
receipt with a stale `parking` pack 174 ms (every entry hashed once). A release library hashes
faster.

## Toolchain Requirements

The shipped game and shipped asset editor do not require source code, the Rust toolchain, or a separate Godot installation.

Distribution model:

- `metrum_rise_game` executable
- `metrum_rise_asset_editor` executable
- bundled precompiled Rust dynamic library
- bundled Godot runtime

Distribution consequences:

- Players do not need Rust installed.
- Players do not need the Godot Editor installed.
- Players do not need the game source code.

The asset editor is a normal shipped application, not a project that the user opens manually in Godot.

## Pack Distribution And Installation

Exported asset packs must be easy to share as ordinary files.

Distribution model:

- Canonical installed form: unpacked folder in `user://mods/`
- Share form: `<pack_id>-<version>.metrum.zip`, a plain zip containing exactly one pack root folder (see [Share archive format](#share-archive-format--tools-09))

Editor outputs:

- `Export Runtime Pack`: writes the normal unpacked runtime pack folder
- `Export pack as zip…`: writes a share archive of an installed pack to a location the creator chooses
- Default export flow: export the runtime pack folder first, then optionally generate the share archive from that exact folder
- Runtime export and Revalidate each report their outcome under their button: the pack, asset and time of an export or why it did not happen, and the check time and issue count of a revalidation. The next edit clears both (`UI-04`).

Do not make zip the only exported artifact. The unpacked runtime pack should remain the canonical installable form.

Player workflow:

1. Creator exports a runtime pack folder from the asset editor.
2. Creator shares that pack as:
   - the folder itself, or
   - a `.metrum.zip` exported from that folder
3. Another player installs it by:
   - dropping the folder into `user://mods/`, or
   - importing the `.metrum.zip` in the game, which verifies it and unpacks it into `user://mods/` (`TOOLS-10`)
4. The game validates `pack.toml`, asset manifests, `checksums.sha256`, and `pack.index.bin` when present.
5. The player enables or disables the pack from the content/mod manager.

Runtime rule:

- Do not make the game stream mods directly from random zip files as the primary path.
- Use zip as a transport/distribution format, then unpack to the normal mod folder structure.

Rationale:

- An unpacked folder is easier to inspect, debug, patch, and hand-edit.
- It keeps the mod format open instead of hiding content behind a container.
- Checksum verification, cache generation, and asset-path resolution are simpler and more robust on normal extracted files.

Install location:

- canonical v1 install path: `user://mods/`

Conflict rules:

- Each installed pack is keyed by `pack_id`.
- Installing a new version of the same `pack_id` triggers an update/replace prompt instead of creating duplicate parallel installs accidentally.
- The content manager shows:
  - pack name
  - version
  - author
  - enabled/disabled state
  - validation warnings

### Share archive format — `TOOLS-09`

Export and import share one contract so the game can reject anything export would never produce.

Naming:

- Archive: `<pack_id>-<version>.metrum.zip`, e.g. `kuopio-0.1.0.metrum.zip`. The `.zip` ending keeps it openable with ordinary tools; `.metrum` marks it as a Metrum Rise pack. Import identifies an archive by its contents, never by its name.
- Sidecar: `<archive_filename>.sha256`, one `sha256sum` line (`<hex>  <archive_filename>`), written next to the archive.

Contents — the referenced file set, nothing else:

- `pack.toml`
- every `assets/<asset_id>/asset.toml` that parses and validates
- every file those manifests reference: LOD models and the files each `.gltf` loads, colour-scheme textures, the thumbnail and `attribution/`
- `checksums.sha256`, generated into the archive only; the source pack folder is never modified
- Derived caches such as `pack.index.bin`, editor drafts, `.blend` sources, Godot `.import` files and any other unreferenced file are excluded. The export dialog lists excluded files.
- One Rust function, `asset_files` in `rust/sim/src/assets/archive.rs`, derives an asset's referenced file set from its manifest. Publication refuses a staged asset whose files differ from it, export packages exactly it, and import will check against it, so they cannot disagree.

Structure, enforced by export and checked by import:

- Exactly one top-level folder, named after the `pack_id` in `<pack_id>/pack.toml`.
- File entries only: no directory entries, symlinks, duplicate paths, absolute paths, `..` or `\` separators, and no two paths that differ only by letter case.
- UTF-8 entry names; compression is `stored` (PNG, WebP, JPEG) or `deflate` (everything else).
- `<pack_id>/checksums.sha256` lists every other entry exactly once, sorted by path, in `sha256sum` format with paths relative to the pack root.
- Deterministic bytes: entries sorted by path, fixed timestamp (1980-01-01 00:00), fixed `0644` permissions, no extra fields. The same pack exported by the same build produces the same archive hash.

Export refuses, without writing anything, when `pack.toml` or any `asset.toml` fails validation, a referenced file is missing or escapes its asset folder, the pack contains a symbolic link or a non-UTF-8 file name, an `asset.toml` lies outside `assets/<asset_id>/` or in a folder not named after its `asset_id`, or the case-collision rule fails. The runtime scanner loads every `asset.toml` in a pack, so these rules stop an archive from silently dropping an asset the creator's own game loads.

Writing: the archive and then the sidecar are written to temporary files in the destination folder, synced and renamed into place. A failed export removes its temporary files, so no partial archive is left behind and an existing archive of the same name is untouched. If only the final sidecar rename fails, the error reports the archive's SHA-256; any older sidecar then mismatches, which import rejects. Inspection and export run on the `WorkerThreadPool`, and their cost is linear in the pack's file count and bytes; every archived byte is read once, except files sorting after `checksums.sha256` (only `pack.toml`), which are held in memory so their listed hash matches the written bytes.

Export dialog:

- Opened from `Export pack as zip…` in the library pack menu. Shows the pack's name, version, asset count, file count, total size and excluded files before writing, and warns when the open document has unsaved changes for this pack. The archive is built from disk, not from the draft.
- Writes into a chosen folder (default: the system Documents folder, then the last one used). When the archive name already exists there, the first Export press says so and a second press replaces it.
- Offers a patch, minor or major version bump (default: none). A bump rewrites `pack.toml` atomically before the archive is built.
- After export, shows the archive's SHA-256 with a copy action, so the creator can publish it through a separate channel.
- The dialog fits its height to its wrapped text once laid out, by a deferred call. A dialog closed in the frame it opened is skipped there; until round `F1` (`CODE-20`) the call's typed argument refused the freed dialog with an engine error, which failed `asset_pack_export_test` under load (2 of 60 runs) when the inspection finished before its first frame.

Pack settings:

- `Pack settings…` in the library pack menu edits `display_name`, `version`, `author`, `license` and `description`. Values go through `PackManifest` validation, including a semantic-version check on `version`, and `pack.toml` is rewritten atomically. `pack_id` is not editable.

### Share archive import — `TOOLS-10`

Entry point: `Import pack…` in Options → Mods (`godot/scripts/ui/pack_import.gd`; Rust side in `rust/sim/src/assets/archive/import.rs`).

Flow:

1. A file dialog picks a `.metrum.zip`. The archive's SHA-256 starts computing on the `WorkerThreadPool` immediately.
2. A separate prompt asks for the expected SHA-256. It accepts 64 hex characters or a pasted sidecar line (`<hex>  <file>`), ignoring case and surrounding whitespace; a `Paste` button fills it from the clipboard. A `.sha256` file next to the archive is never used to fill the field: a hash from the same source as the archive only proves the download is intact, not that it is the file the author published.
3. A mismatch refuses the import. There is no install-anyway path.
4. Rust inspects the archive and reports the pack's name, `pack_id`, version, author, asset count and size. When the `pack_id` is already installed:
   - Identical contents — every entry in the archive's `checksums.sha256` matches the installed file at that path, and the installed pack has no other file the archive would carry — end the import with "Already installed": nothing is replaced, moved to Trash or re-enabled. Files an archive never carries (drafts, `.blend` sources, `.import` files, derived caches) do not affect the comparison.
   - Otherwise the prompt shows the installed and incoming versions by semantic-version precedence: an update, a same-version import with different contents, or a downgrade, warning on the last two.
   - During gameplay, a pack enabled in `active_packs.cfg` cannot be replaced: the running city has loaded it, so its files must not change underneath it. Return to the main menu to replace it.
5. On confirmation, the pack is installed and appears in the pack list disabled. A fresh install also removes its `pack_id` from `active_packs.cfg`, where a previously deleted copy may still be listed as enabled. A replaced pack keeps its enabled state, and unapplied checkbox changes in the list are kept. Enabling it follows the normal apply flow; a running city is never hot-reloaded.

Import refuses, without changing `user://mods/`, when:

- the archive breaks any `TOOLS-09` structure rule, or the root folder differs from the `pack_id` in its `pack.toml`
- `checksums.sha256` is missing, lists an entry that is absent or mismatched, or the archive holds an entry it does not list
- an asset's files differ from `asset_files` for its manifest, or `pack.toml` or any `asset.toml` fails validation
- the entry count, any entry's uncompressed size, the total uncompressed size or the compression ratio exceeds the import limits; sizes are enforced on the bytes actually decompressed, not on header values. Limits: 10,000 entries, 256 MiB per entry, 1 GiB in total, and a 200:1 ratio for entries over 1 MiB.
- the end-of-central-directory entry count differs from the entries the reader sees (duplicate paths), or the archive is zip64
- the `pack_id` belongs to a bundled pack (a folder in `res://bootstrap/mods`)
- moving the installed copy to Trash fails

Installing: entries are extracted into a hidden `user://mods/.import-<token>/` staging folder, verified, then renamed into place, so a failed import leaves nothing behind. The pack scanner and the pack list skip `.`-prefixed folders, so a staging folder left by a crash is never loaded. Such folders are removed at startup and before each import: staging names carry the creating process id, and a folder from another process is removed once it is an hour old, so a second game instance sharing the profile keeps the pack it is reviewing. Closing the dialog removes a staged pack. The archive is hashed again from the same open handle that is unzipped, so the verified bytes are the ones installed. A replaced pack moves to the system Trash first; if the rename then fails, the error says the previous copy is in Trash. `checksums.sha256` stays in the installed folder for post-install verification. Hashing, inspection and extraction run on the `WorkerThreadPool`; cost is linear in the archive's entries and bytes.

### Installed pack actions — `TOOLS-11`

Each row in Options → Mods carries three buttons (`godot/scripts/ui/pack_actions.gd`; Rust side in `rust/sim/src/assets/archive/verify.rs` and `files::removal_target`):

- `Verify` — shown only for packs that have a `checksums.sha256`, i.e. imported ones. On the `WorkerThreadPool`, every listed file is hashed (in parallel) and compared; the report lists files changed since import, missing files, and files the pack would now export that the checksums do not list (e.g. an added asset), plus the reason if the pack no longer validates. Unreferenced files such as drafts are not reported. Re-importing the archive restores the original files. Read-only; cost is O(listed files + bytes).
- `Show folder` — opens `user://mods/<pack_id>/` in the system file manager.
- `Remove…` — after confirmation, moves the pack folder to the system Trash and removes its `pack_id` from `active_packs.cfg`, keeping other unapplied checkbox changes. Refused for bundled packs (startup seeds them back, so they are disabled instead; the button is disabled with that reason) and, during gameplay, for packs enabled in `active_packs.cfg`. Eligibility is checked again on confirmation.

### Downloading packs in the game — `TOOLS-85`

The game ships no building pack (`TOOLS-32`) and no music (`SOUND-03`). Its main menu offers them in one window
(`godot/scripts/ui/pack_window.gd`), and a release attaches no packs.

- **One list.** `tools/ci/content_packs.txt` gives each pack's id, version, HTTPS address, SHA-256, size and title. The
  game compiles it in, and the release job downloads and checks the same lines, so a game
  installs exactly the bytes its release was checked with. The sums on the server are for people who download by
  hand; the game never reads them, since whoever can change an archive there can change its sum too. A new pack
  version therefore reaches players with a new game release, and a published file never changes, moves or
  disappears.
- **What is offered.** `rust/sim/src/assets/pack_downloads.rs` reads the list and holds the one rule: a listed pack that
  is not installed, or installed at an older version, unless the player declined that version or a newer one. A copy
  whose version cannot be read, or that is a link to another folder, is left alone. It costs one read of each listed
  pack's `pack.toml` when a menu opens, and nothing in play.
- **When.** The main menu asks on a player's own launch with a display, never in a test, a benchmark, an editor or a
  headless run. Each pack is a tick with its title and size, all ticked, with the total on the button: `Download` or
  `Not now`. `Not now` stores the versions (`settings.cfg`, section `packs`), and the menu does not ask again until the
  list names a newer one; so does a pack left unticked, once the others are installed. Esc only puts the question off to
  the next start of the game: the menu asks once a start, not again after a city. `Download packs…` in Options → Mods,
  which the menu's window names, opens the same window, with declined packs too, and is hidden when there is nothing to
  offer.
- **Transfer** (`godot/scripts/ui/pack_download.gd`). Godot's `HTTPRequest` writes one pack after another to
  `user://pack-download.part`, over HTTPS only: redirects are followed one by one and refused to any other address. A
  progress bar and `Cancel` show meanwhile. An answer longer than the list says ends the transfer, and so do 30 seconds
  without a byte. A failure says why and offers `Try again`, which starts that pack from its beginning. Nothing contacts
  the server before the player presses `Download`.
- **Installing** is the import above, which shares `pack_installer.gd`: the size, then `stage_import` with the list's
  SHA-256 and `commit_import`. A new pack is enabled; a replaced one keeps its state and its old copy goes to the system
  Trash. A pack with changes of the player's (`verify_installed_pack`), or without the checksums to tell, is replaced
  only after a question, asked before the download. In a running city an enabled pack cannot be updated.
- **Nothing stays behind** after a success, a failure, a cancel, a closed window or a quit, also in the middle of
  unpacking: no temporary file and no staging folder. The file a crash leaves goes at the next start of the game.
- **No restart.** A city reads the enabled packs when it starts or loads, and the music player starts over with the
  songs once they are installed.
- **Happiness:** no effect.

## Integrity, Corruption, And Authenticity

The export pipeline supports pack hashing by default.

Pack hashing is useful distribution hardening, but it is not a blocker for starting the first editor/importer implementation. It is an early follow-up layer after the core v1 manifest, scanner, and preview flow exist.

But it is important to separate three different goals:

1. Detect accidental corruption
2. Detect local modification after install
3. Prove authorship / prevent undetected tampering by a third party

V1 pack hashing uses SHA-256 only for integrity checks. SHA-256 is valid for goals 1 and 2 and must not be treated as proof of authorship or tamper-resistant authenticity for goal 3. Authenticity guarantees require a signature scheme and a trusted distribution path for the expected public key or signed manifest.

Hashing design:

- Use normal `.zip` as the default share archive format. It is universal, easy to handle, and good enough for the first shipping version.
- Every exported share archive must have a sibling SHA-256 sidecar file named `<archive_filename>.sha256`. Example:
  - archive: `kenney_city_pack-1.0.0.metrum.zip`
  - sidecar: `kenney_city_pack-1.0.0.metrum.zip.sha256`
- Every exported pack folder must contain a per-file checksum manifest named exactly `checksums.sha256`.

Verification flow:

- On archive import (`TOOLS-10`, see [Share archive import](#share-archive-import--tools-10)):
  - compute archive SHA-256
  - compare against the expected hash entered by the player (later: a trusted catalog entry)
  - unpack into a temporary directory
  - verify the unpacked file set against `checksums.sha256`
  - only then move/install into the real `user://mods/` directory
- After install:
  - the game can re-check `checksums.sha256` to detect local corruption or manual edits
  - if files changed, mark the pack as `modified` instead of silently trusting the old cache

V1 status labels in the content manager:

- `Valid`
- `Modified`
- `Corrupt`
- `Missing dependencies`

First integrity milestone:

- ship zip export
- ship archive SHA-256 sidecar generation
- ship per-file `checksums.sha256`
- verify on import and on load

Later integrity milestone:

- add optional digital signatures for authorship verification and third-party tamper detection
- sign the pack or the checksum manifest with `Ed25519`
- if signatures are added later, the content manager can also show:
  - hash valid but unsigned
  - signature verified
  - signature invalid

That gives the project the best of both worlds:

- modders can zip and share packs freely
- players can install them with one action
- the actual installed format remains a transparent folder tree

## Manifest Format

The exported asset configuration is written directly into the output pack folder as visible text files.

Canonical format:

- Pack-level metadata must be stored in `pack.toml`.
- Asset-level metadata must be stored in `asset.toml`.
- TOML is the canonical manifest format for v1.
- Generated cache or index files are optional derived data.
- Cache or index files must be fully regenerable from the TOML manifests.
- The game and the asset editor must load a pack correctly even when cache or index files are missing.

## Later / Ecosystem Extensions

The following sections are useful design direction, but they are not blockers for the first implementation pass. V1 can start without them as long as the v1 manifest and scanner contract above stays stable.

### Compatibility And Versioning

Packs use explicit compatibility metadata.

Pack-level compatibility fields:

- `schema_version` is an integer.
- `content_api_version` is an integer.
- `pack.version` uses semantic versioning: `MAJOR.MINOR.PATCH`.
- `compatibility.min_game_version` uses semantic versioning.
- `compatibility.max_game_version_exclusive` is optional and uses semantic versioning.
- `compatibility.max_tested_game_version` is optional and uses semantic versioning.
- `dependencies` use explicit version bounds, not free-form range strings.

Runtime behavior:

- Reject a pack before registration when `schema_version` is incompatible.
- Reject a pack before registration when `content_api_version` is incompatible.
- Require `current_game_version >= min_game_version`.
- If `max_game_version_exclusive` exists, require `current_game_version < max_game_version_exclusive`.
- If `max_tested_game_version` exists and `current_game_version > max_tested_game_version`, show a warning and allow override behavior defined by the content manager.
- Resolve dependency compatibility against the installed dependency pack version.
- Mark the pack unresolved when a required dependency is missing or outside its declared version bounds.

Version comparison:

- Parse semantic versions before comparing them.
- Do not compare version strings lexicographically.

Canonical TOML shape:

```toml
[compatibility]
min_game_version = "0.3.0"
max_game_version_exclusive = "0.4.0"
max_tested_game_version = "0.3.7"

[[dependencies]]
pack_id = "base_civilian_materials"
min_version = "1.2.0"
max_version_exclusive = "2.0.0"
optional = false
```

Save compatibility:

- Save files use stable fully-qualified asset IDs in the form `pack_id:asset_id`.
- Later versions may add `[[asset_redirects]]` entries to `pack.toml`.
- `from` and `to` in `[[asset_redirects]]` use fully-qualified asset IDs.
- Each redirect maps one old ID to one canonical new ID.
- Multiple old IDs may redirect to the same canonical new ID.
- Redirects do not support wildcards, pattern rules, or one-to-many targets.

Canonical redirect TOML shape:

```toml
[[asset_redirects]]
from = "kenney_city_pack:building.residential.lowrise_corner"
to = "kenney_city_pack:building.residential.lowrise_corner_brick"
reason = "rename"

[[asset_redirects]]
from = "old_city_pack:vehicle.police.cruiser"
to = "community_vehicle_pack:vehicle.police.patrol_cruiser"
reason = "pack_migration"
```

Load behavior:

1. Try exact `pack_id:asset_id` lookup first.
2. If missing, consult the global redirect table built from all installed `[[asset_redirects]]` entries.
3. Follow redirects with cycle detection and a short maximum chain length such as `8`.
4. The final resolved target must exist as a real installed asset.
5. If resolution succeeds, use the canonical target and mark the reference as redirected.
6. If resolution fails or loops, keep the asset unresolved and surface a clear warning.

Cross-pack redirect rule:

- Cross-pack redirects are primarily a save-compatibility tool, not a normal catalog/spawn registration mechanism.
- If `pack_a` redirects an obsolete ID to `pack_b:asset_id`, but `pack_b` is missing or incompatible, do not silently treat that as a healthy dependency chain for new content.
- New spawn/catalog registration should expose only real currently installed assets, not obsolete redirected aliases.
- For old saves or already-placed content, unresolved cross-pack redirects should keep the simulation entry stable and render a placeholder representation with a clear warning, rather than crashing or deleting state.

Save behavior:

- After a successful redirect, the next save should write the final canonical asset ID, not the obsolete one.

Limitation:

- A true split cannot be solved automatically. If one old asset becomes several new assets, the creator must choose one canonical replacement target or leave the old ID unresolved with a warning.

### Building Site Anchors

V1 keeps the generic entrance/exit runtime intentionally simple: every building has one required
`entrance` anchor named `main` for pedestrian access and entrance-cache derivation. The editor
stores and edits that entrance in the same anchor list as the optional site-layout anchors:

- `driveway`: vehicle connector pinned to the road-facing plot edge and pointing inward into the
  lot; requires `width_m`
- `parking`: the entry edge of a bay inside the lot, which runs `length_m` along `forward`; requires
  `width_m` and `length_m`
- `loading_bay`: freight stop position inside the lot; requires `width_m` and `length_m`. With a
  `freight` driveway of at least 4 m (a gate), a placed building publishes it as a dock when a
  truck can reach it ([freight yards](traffic.md#stage-a1-docks-park-19-as-built), `PARK-19`),
  where trucks deliver and load (`PARK-20`). It may name an `exit` driveway and carry `route_in`
  and `route_out` waypoints: a drive-through, entered at one gate and left forward by the other
  ([format](traffic.md#stage-b-drive-through-routes-park-21-as-built), `PARK-21`). A way out whose
  first waypoint lies behind the stop, towards the bay's mouth, is backed along first and then
  driven forward (`PARK-61`). With
  `stand = "tail_in"` a truck backs into it, tail to the bay's far end (a loading door), and
  drives out forward the way it came ([backed in](traffic.md#backed-into-docks-park-23-as-built),
  `PARK-23`)
- `vehicle_class` on a driveway or a bay (`car`, `freight`, `service`; the Vehicle class field of
  Access points). Cars use every driveway; trucks only `freight` driveways of at least 4 m
- All building anchor positions must remain inside the authored lot footprint. `driveway` anchors
  must lie on the frontage edge; the editor lets them slide along it
  and derives their inward direction from that edge. For `driveway`, `parking`, and `loading_bay`, the
  whole authored footprint/rectangle must remain inside the lot; the anchor handle alone being
  inside is not enough. Driveway footprint length is derived by the editor from `width_m` in v1.
  All anchor `forward` vectors must be finite non-zero unit vectors.
- `entrance/main` may be removed from an incomplete draft; runtime export requires it. Dragging an eligible anchor moves it; right-click dragging or the
  shared yaw field rotates its `forward`, except for driveway anchors whose direction follows the
  frontage edge.

Runtime use in v1:

- `entrance/main` remains the only anchor consumed by the live entrance/exit system; a fitting
  `parking` anchor is public supply ([anchor lots](traffic.md#anchor-lots-park-01)); a proven
  `loading_bay` is a saved dock, shown in the building inspector (with its exit when it is a
  drive-through), where trucks deliver and load.
- An `ambulance_bay` anchor, stated in the manifest, says where an ambulance stops in the yard, its
  `forward` the way the nose points: it comes in by the driveway behind it and unloads towards the
  nearest `service_door`. The editor keeps it but has no tool for it.
- A `helipad` anchor, stated in the manifest, says where a helicopter touches down
  ([medical flights](vehicles.md#medical-flights)); the editor keeps it but has no tool for it.
- `entrance/main` may carry `steps`, the height of the steps before the door, which every export
  measures from the model ([Steps before a door](#steps-before-a-door-render-149)).
- `driveway`, `parking`, and `loading_bay` anchors do not create asphalt, concrete, paths, pads, yards, parking markings, loading markings, or other
  visuals by themselves.
- Building yard polygons are authored explicitly through `[[site_surfaces]]`. Live gameplay treats
  them as material/layout regions on the flat building-site support plane.
- Driveway anchors are the preferred runtime connection points used to choose a single flat site
  height from the road/world surface. They still do not create surfaces by themselves; authored
  `[[site_surfaces]]` polygons provide the local material/layout regions on the flat lot.
- Site surfaces do not rewrite source terrain, and they do not imply trip planning, vehicle
  parking, freight stop targeting, queueing, or capacity in v1.
- Do not add prop sockets in v1. Decorative attachment points belong to a later visual-variation
  feature, not to baseline site-layout tooling.

### Lot checks, docks and passages in the editor (`PARK-18`, `PARK-19`, `PARK-21`)

The editor runs the placed game's lot proofs over the asset alone, in Rust
(`AssetAuthoringPolicy.parking_diagnostics_json`, `parking/validation/editor.rs`); the scripts only
draw and list the results.

- **The street is assumed straight and flush with the lot.** The support is the paving as
  authored and an open street beyond the lot's street edge; every driveway's road connection lies
  on that edge straight out from the anchor, 5 cm into the street, as the placed connection does.
  So the leg from the road to the driveway is checked: paving that stops short of the street edge,
  even by 2 cm, rejects the spots reached through that driveway with the placed game's words
  ("the way in from the Driveway leaves the paved yard"). On a straight street the placed site
  derivation does not extend paving either; on a curved one it extends paving drawn within 0.25 m
  of the lot line across the verge, which the editor does not model
  ([freight yards](traffic.md#stage-a1-docks-park-19-as-built) has the verified reach).
- **Walls** are each mesh part's `footprint` rings (`BUILD-06`), or its imported bounds where it
  has none, less its passages for the vehicle class, cut in Rust as the registry cuts them for a
  placed site; ground dressing blocks nothing. The preview draws each part's rings as a solid
  outline (`footprints` in the payload); a footprint that breaks its rules or leaves its part's
  bounds by more than 1 cm blocks Validate & export, and a passage that cuts none of its part's
  footprint is a note there. The key is kept through the editor's document like a passage list;
  the tool's `footprint` command or the draft fills it.
- **Car routes** (`PARK-24`): a parking spot whose straight path from a Driveway fails is routed
  along the lot's drive lines (down the gate line, along its row's line 2.5 m in front of the row
  or onto its own line, and in), as the placed lot routes it
  ([drive-line routes](traffic.md#drive-line-routes-park-24-as-built)). The payload lists each
  accepted spot's route (`spots`: `street`, `straight` or `auto`, its Driveway and the turn
  squares its proof checked). The selected spot's route is drawn dashed with its squares; the
  **Car routes** switch under Site → Access points draws every spot's route faintly (preview
  only, never exported). The line drawn is the one the car is drawn along in the game, each bend
  an arc (`drawn`, [`PARK-29`](traffic.md#drawn-turns-park-29-as-built)), over the stored route as
  a fainter thin guide; an own route's waypoints stay on the stored route. A spot no way reaches is rejected, naming the straight way's failure
  ("no way to drive to this spot: straight from the Driveway, …, and no way along the row or
  straight down from the Driveway is clear …"), and the preview draws in red the route it was
  last tried along with the shape that blocked it. The straight-path pin `car_routes = "direct"`
  is gone (`PARK-43`): the document neither reads nor exports it, and a manifest naming it is
  refused as an unknown key.
- **Bay markings** (`PARK-30`): the payload's `paint_rows` are the game's own bay paint for the
  accepted spots and docks (side and head lines, a loading bay's corner marks,
  [as built](traffic.md#bay-markings-park-30-as-built)), drawn on the preview's paving with the
  game's line quad and material, so an author sees the lines while placing spots; a rejected spot
  draws none. Assets model no bay paint of their own.
- **Car route** (`PARK-26`) is the route panel's section for a selected parking spot
  (`asset_editor/route_panel.gd`; the loading bay's Drive-through section, titled Car route, with
  no stand, exit or way out). An automatic spot offers **Edit this route**: Rust (`route` command,
  op `pin`, `car_route_to_pin`) takes the route the lot check shows for it (a rejected spot's last
  tried route, else the straight path through the first usable car Driveway) and writes its inner
  points, rounded to 0.1 mm, as the spot's `route_in`; a street-edge spot has no route to edit,
  and the lot needs a car Driveway. The spot then follows its own route, drawn solid with its
  waypoint squares (an automatic one stays dashed), and the panel shows the loading bay's tools
  for its way in: the waypoint list, Add waypoint, Insert before, Delete waypoint, the X and Z
  fields, the view's handles, drags and context menu, and Add arc in 30° chords
  (`floor(angle / 30°) + 1`, four for a quarter turn, from the leg arriving at the waypoint: for
  waypoint 1, from the road connection of the car Driveway the route starts at). **Back to
  automatic** (op `unpin`) removes `route_in`, as deleting the last waypoint does. Each is one
  undo step. The proof and its rules are the game's
  ([own routes](traffic.md#a-places-own-route-park-26-as-built)): waypoint 1 inside the lot
  straight ahead of a car Driveway, the last leg within 30° of the spot's direction, a square at
  every bend over 30°; a failing own route rejects its spot with the reason and "This spot
  follows its own route: move its waypoints, or choose Back to automatic", and blocks export. No
  automatic route stands in for it. The own route is the only route written to the file. Agents
  can have one proposed for a rejected spot (`metrum-asset route BAY propose`, `TOOLS-53`: every
  bend under 30°, proven by this lot check before it is written; [agent
  tools](agent_tools.md#metrum-asset)); the editor itself offers no proposal.
- **Loading bays** are proven for a truck (2.6 × 8 m body) from the asset's freight driveways of at
  least 4 m, all docks through the first dock's gate. A rejected loading bay blocks Validate &
  export only when the asset has such a gate; otherwise it is a note on the bay, in amber in the
  access list and above its properties ("unused: no freight Driveway", or the narrow gate's
  reason when the freight driveway is under 4 m), and the asset still exports.
- **A truck and trailer's bay** (`PARK-49`) is a loading bay of vehicle class `combination`, which
  no other access point may carry. It is proven on its own row
  ([rules](traffic.md#a-dock-for-a-truck-and-trailer-park-49-as-built)): a drive-through between two
  freight Driveways at least 16 m wide, a 9 m strip of clear paving (3.5 m between walls from 28 m after
  a bend to 16 m before the next, `PARK-50`), bends of at most 15° on at
  least 12 m (Add arc with radius 12 or more), the last 22 m straight along the bay, a bay at least
  10 m long and Passages at least 4.5 m high. Trucks and vans use it too. `metrum-asset check` and
  `explain` name the class.
- **The preview** draws the selected loading bay's proven route, from the gate's road connection
  to the bay's centre, or its failed shape, and every passage as a dashed rectangle with a solid
  line across each open end. For a drive-through it draws the whole way in (blue), the way out
  (green), the truck's 8.45 m envelope dashed at each bend the proof checked, and the bay's
  authored waypoints as small squares; for a rejected way, the failing corridor or envelope
  dashed in red, or the failing leg (too short, off the bay's direction, touching its way) as a
  red line. The rejection's reason is in the issue list, the access list's tooltip and above the
  bay's properties, as for any loading bay. The selected loading bay also shows the truck that
  stands in it (`PARK-23`): the freight body's 2.6 × 8 m outline centred in the bay, as the dock's
  stop is, with its cab filled at the nose end, at the bay's far end for nose in and at its entry
  for tail in; a bay a truck backs into is labelled "· backs in" whether selected or not.
- **Truck stands** (`PARK-23`) is a loading bay's choice under Site → Access points, above the
  Drive-through section (`asset_editor/route_panel.gd`): "Nose in: drives in, backs out" (the
  default, no key written) or "Tail in: backs in, drives out" (`stand = "tail_in"`). It is the
  same `route` document command (`stand`), one undo step ("Set stand"). The proof does not change
  with it; Rust's manifest validation refuses tail in on a bay that names an exit ("a truck that
  backs into its bay leaves it forward the way it came in, so the bay names no exit"), which the
  issue list shows. The building inspector's dock line for such a dock reads "<bay>: backs in,
  leaves forward through its gate" (a plain dock "backs out through its gate", a drive-through
  "drive-through, leaves forward by '<exit>'").
- **Drive-through** (`PARK-21`) is a section of a loading bay's properties under Site → Access
  points (`asset_editor/route_panel.gd`). Exit Driveway chooses one of the asset's freight
  driveways by name, or none (the truck backs out the way it came); clearing the exit clears the
  way out with it. Waypoints of chooses the way in or the way out (a way out needs an exit), and
  lists its waypoints in drive order. Add waypoint puts one after the selected waypoint (or at the
  end), 4 m along the bay from it; Insert before puts one halfway between the selected waypoint
  and the one before it; Delete waypoint removes it; the X and Z fields move it (asset-local
  metres). Add arc inserts, after the selected waypoint (or the last), the chords of a turn of the
  given radius and angle to the left or the right as a driver sees it, starting along the leg that
  arrives at that waypoint (for the way out's first, the leg out of the bay; for the way in's
  first, the leg from the arrival gate's road connection to its approach, the arrival gate being
  the first usable freight driveway that is not the exit, or the exit itself when it is the only
  one: the proof arrives through any usable gate, fixed 2026-11-21, `TOOLS-40`). Rust lays the chords
  (`route_arc`, `arc_waypoints`): ends on the circle, `floor(angle / 15°) + 1` chords, so every
  bend, the first and the last included, stays under the proof's 15° (13 chords for a half
  circle, 7 for a quarter turn), rounded to 0.1 mm. Every change, an arc included, is one
  document command (`route`: `exit`, `add`, `move`, `delete`, `arc`), one undo step. A way holds
  at most 21 waypoints.
  **A bay with a wall behind it** may still name another gate as its exit (`PARK-61`): put the way
  out's first waypoint behind the stop, in line with the bay, so the truck backs out to it. Reversing
  ends at the first waypoint where the way bends by more than 90°; from there it drives forward, and
  the leg away from that waypoint must point the way the truck then faces, within 15°. Add arc starts
  along the arriving leg, so put one waypoint on the forward stretch first. The check, here and in
  `metrum-asset check`, proves both stretches and names the one that fails.
- **Waypoints in the view** (`TOOLS-36`; a parking spot's own route too, `PARK-26`, every leg of
  its drawn route taking an inserted waypoint): the selected loading bay's authored waypoints are
  square handles with the yard vertices' 8-pixel pick radius (`asset_picker.gd`), on the access-point layer of the selection filter
  (All and Access points), ranked with yard vertices above every shape and cycled by Alt+click;
  no other bay's waypoints are handles. A click selects the waypoint: the panel shows its way,
  highlights its row and opens Drive-through, and the handle turns cyan; a click on the bay
  itself selects the bay with no waypoint. Dragging past the 6-pixel threshold moves it on the
  ground plane, kept in the lot and on the centimetre as yard vertices are. The drag changes only
  the editor's projection: each pointer move reruns the lot check, so the proven way, its
  envelopes and any rejection redraw live, and the panel's row and X and Z fields follow (both at
  0.1 mm). The release sends one `route` `move`, one undo step ("Move waypoint"); a release where
  it started adds none, and Escape, focus loss or a modal cancels with no step. Delete in the view
  removes the selected waypoint, not its bay. The context menu offers Delete waypoint on a
  waypoint and Insert waypoint here on a leg of a proven way (8-pixel line target, as a yard
  edge's): it inserts the clicked point between the leg's ends (`add`), selected. The gate's own
  stretch from its road connection to its approach takes no waypoint, and a rejected way draws no
  legs to click (use Insert before). The gate's road connection, the approach and the stop at the
  bay's centre are corners of the drawn way only, with no handle: they are derived, not authored.
  Measured 2026-11-21 (debug build, gamescope headless, the Kuopio pack's copy): one pointer move
  costs a median 0.96 ms on the grain farm (two waypoints; the lot check 0.28 ms of it) and
  1.25 ms on the coal mine (16 waypoints, two arcs).
- **Passages** are authored on the selected mesh part: Model → Passages lists the part's
  passages; Add passage puts one at the part's front face, opening into it along part-local -Z;
  its fields set the mouth's part-local X and Z, the direction it opens toward (±X, ±Z,
  part-local), its clear width, its depth from the mouth, its clear height and whether the far end
  is open too; Delete passage removes it. Each change is one document command (`passage`), one
  undo step. Validation reports a passage that does not run along a lot axis once the part is
  turned, a non-positive size, a repeated name, and one that leaves its part's bounds by more than
  1 m. Passages travel in the editor's load JSON, drafts, the export TOML
  (`[[mesh_parts.passages]]`, [format](traffic.md#stage-a1-docks-park-19-as-built)) and
  publication. A passage at least 4 m high opens its part for trucks, at least 2 m for cars.

### Site layout tools (`TOOLS-40`)

Added 2026-11-21 after the first real model draft (the machinery factory), whose site layout took
about 25 minutes by hand. Each tool is one document command in Rust
(`nodes/asset_document/commands.rs`, its rules in `assets/authoring/site_move.rs`,
`surface_edit.rs` and `door_bay.rs`), one undo step, refused with its reason as other edits are;
each panel only lists and sends input.

- **Precision of position fields.** Every position field steps in 0.1 mm, the sidecar's and the
  arc helper's precision, with its arrows still stepping 0.1 m: a mesh part's X, Y and Z, an
  access point's X, Y and Z, a surface vertex's X and Z, a waypoint's X and Z, and the Move whole
  site offsets. A field edit writes only the coordinate it changes; the others keep their stored
  values exactly (a part's projection holds a 32-bit vector, so it writes back only the changed
  coordinates). Turning an access point no longer re-rounds its position (only a lot clamp that
  moves it writes it). Passage fields keep their centimetre steps, but an X or Z edit keeps the
  stored other coordinate too. Drags and snaps in the view still land on the centimetre, and
  sizes, heights and angles keep their steps. Opening and publishing an asset unchanged stays byte
  identical, except that a site surface's retired `y_m` line is dropped.
- **Move whole site** (Site → Footprint & frontage, `asset_editor/site_move_panel.gd`; command
  `move_site`): moves everything on the lot by one X and Z offset: every mesh part (its passages
  are part-local and go with it), every access point, every site surface and planting vertex, and
  every loading bay waypoint; every other field, a bay's `stand` included, stays as authored. A Driveway stays on the street edge and moves only along it. With
  several parts (the farm, the mine, the power plant) every part moves; a part selected and
  dragged or typed alone still moves alone, as before. Refused, naming the first object, when any
  part's bounds (0.01 m tolerance), access point, footprint, vertex or waypoint would leave the
  lot. Moved values are rounded to 0.1 mm.
- **Vertices as numbers** (Site → Surfaces, under a selected surface,
  `asset_editor/surface_panel.gd`; commands `set_vertex`, `set_rectangle`): lists the surface's
  vertices; the selected one's X and Z fields move it, one step each, writing that vertex only.
  Set rectangle replaces the outline with the axis-aligned rectangle of two opposite corners
  (prefilled from the surface's bounds when it is selected), wound as a new surface is; so a new
  surface is laid by adding it and typing its corners. Both are refused, as a drag is held back,
  for a vertex outside the lot or an outline that crosses itself; a rectangle needs corners at
  least 1 cm apart on both axes. Dragging, inserting and deleting vertices work as before.
- **Loading bay at vehicle door** (Site → Access points, `asset_editor/door_bay_panel.gd`;
  command `bay_at_door`): for an asset whose pack keeps a model draft ledger
  (`model_sources/<asset_id>.json`, read through `AssetAuthoringFiles.model_vehicle_doors`), one
  button per `vehicle` door of the model adds a loading bay end-on to that door: centred on the
  door, with a new bay's fields and defaults (3.5 × 8 m, freight; the command starts from the same new access point as the Loading bay button) but backed into (`stand = "tail_in"`, `PARK-23`: a truck backs up to a door, where the Loading bay button's bay is nose in), facing the door, its far end at the part's plan bounds on
  that side plus at least 1 cm, rounded outward to the whole centimetre, named after the door. The
  door goes through the part that shows the ledger's `LOD0` file (position, rotation, scale,
  pivot) and must then face a lot axis; a bay that would leave the lot is refused. Without a
  ledger or a vehicle door the row is hidden. It is an authoring helper the author invokes: it
  derives nothing on its own and nothing at runtime, and docks stay the site layout's (freight
  yards owner decision 8). For the machinery factory it places the bay at `[16, 0, -1.5729]`
  facing -X, where the hand-placed bay stood at `[16, 0, -1.6]` (the 0.1 m field step had rounded
  the door's centre).

### The parcel page (`PARCEL-13` round P13h)

For a building that grows on parcels the editor's work is to say what it is, mark its doors and
see its plot ([`parcels.md` 21.6 and 21.22](parcels.md#2122-as-built-round-p13h)). The page sits in
the Site task below the authored site's tools. Rust (`assets/authoring/parcel_page.rs`) decides
who lays out the site: a spawned building whose land use has a parcel recipe and which states no
site of its own is in the new form, and the editor hides the authored site's tools for it (the
Site sections, the yard preview and the Create menu's site entries); a player-placed asset, a
spawned asset of a land use without a recipe and one that still carries an authored site keep
them unchanged. The page shows the land use, density, level, households or economy profile and
the front; the doors (main entrance, one entrance a dwelling, loading doors) with their checks in
words, edited on the model with the placement gesture and anchor dragging, and by the page's
commands (Make main entrance, Put on its wall, the fields, Doors from the model's facts); and the
recipe's plot on the five sample parcels of `metrum-asset plot`, drawn on the model, through one
call made once a document edit. An asset that still carries an authored site is offered "Drop the
authored site", one undoable edit. A new house, shop or factory opens on the page.

### Steps before a door (`RENDER-149`)

The steps before a door are part of the building's model, and the game's ground does not know
them. The main entrance's anchor states them:

```toml
steps = [[0, 0.68], [0.85, 0.68], [1.97, 0]]   # [metres from the door, metres above the ground]
```

It is the height of the walked surface by the straight distance from the door: the first point at
the door, straight lines between the points, the ground from the last one on (its height is 0). 2 to
16 points, at growing distances, 0 to 1 m high; only an entrance may carry them. A door without
steps, and every pack made before, has none. Only the drawing of people reads it (walkers off the
lanes near the door they leave, enter or wait at, those who carry something, the people of a waiting
line, the inspector's marker) and drive mode: the simulation's ground stays flat, and nothing of it is
saved. The anchor's own `position` stays on the ground.

In drive mode the player on foot, a taxi's rider and the taker of a parcel are bound to no building:
`get_walked_surface` gives them the ground with the steps of the nearest door within 6 m, whether it
has any or not. The doors within 48 m are kept and read again, through the 64 m site cells, after 32 m
or a changed building; the call never waits for the simulation. Cars and scooters stay on the ground,
and so does somebody of the city whom the player pushed aside.

Nobody types the value. **Every export measures it** (`authoring/door_steps.rs`, `measured_tomls`)
from the parts and the door as they stand and replaces what the file held, so a moved door or part
is never left with an old one: the editor's Validate & export, the model draft, which publishes
through it, and every `metrum-asset` edit. `metrum-asset door-steps` shows it, and with `--write`
writes it into one asset or a whole pack, touching only the files whose steps change. The rule:

- The surface is read every 2 cm to 6 m from the door, along the way the game's walkers take: the
  generated plot's for a building that has one, else its paved way, else straight to the street. It
  is the highest surface of the parts' nearest tiers at most 1 m up, in the middle and 15 cm to
  either side, the middle one of the three; so a canopy, a wall, a hand rail or a post is no step.
- A flight is one slope through the middles of its treads, from half a tread inside its first riser
  to half a tread past its last (one riser: 30 cm). Somebody on it is at most half a step off the
  treads. A landing longer than 60 cm between two flights stays level.
- A door point inside a wall, in a hollow behind the steps or on a threshold over 25 cm takes the
  height just before it, at most 60 cm out.
- A surface under 5 cm is the ground. A rise of more than 25 cm at once is not walkable, and a
  surface that does not come down within 6 m is no flight: no value, and the export's outcome line
  and the command say why. So it is with a model that cannot be read; the export itself never fails
  for the steps. A ramp has no risers and gets no value.
- Only the main entrance is measured. The game's walkers use no other door: a dwelling's own
  entrance and a service door only shape the generated plot's paths.

A game made before `RENDER-149` refuses an asset with the key, as it does any key it does not know.

### Asset command-line tool (`TOOLS-52`)

Added 2026-12-01 so agents author assets with the editor's own rules instead of editing
`asset.toml` blind and checking each change through an isolated Godot editor run. `metrum-asset`
is a `[[bin]]` of the crate (`rust/game/src/bin/metrum_asset.rs`, the code in `rust/sim/src/assets/cli*`);
it needs no Godot and works on pack files directly. Its command reference (usage, commands,
output and exit status) is in [agent tools](agent_tools.md#metrum-asset).

**How it stays the editor.** It opens an asset folder as the editor opens it (`load_manifest`):
the document's `params` from the manifest (`manifest_document`, the load JSON's body, with the
pack's name and author), its LOD source paths and colour sources, and each part's imported
bounds read from its LOD0 model's glTF JSON (`authoring/glb_bounds.rs`: every node's transform
under the imported scene's new root, a single root node's own transform included, as the game's
Godot generates the scene (`TOOLS-54` round G2 checked it against the real editor's import), each
primitive's `POSITION` bounds through it, in `f32`). It writes
through the editor's export (`validated_tomls`, after `colours::canonical_names`), so a written
manifest is the file Validate & export writes; only `asset.toml` changes, never `pack.toml` or
`checksums.sha256`. Validate & export's list is one Rust function both call
(`authoring/export_issues.rs`, `AssetAuthoringPolicy.export_issues_json`; `TOOLS-52` moved its
composition out of `authoring_session.gd`): the inspection's issues, the colour textures, each
part's LOD files and chain, the parts' fit on the lot (1 cm), the lot check's rejected access
points ("<access list row> is rejected: <reason>") and passage issues, then the side-edge
warnings (`TOOLS-50`). The lot check reads the document with its lot's half extents
(`document_lot`), its waypoints, `stand` and `exit` included.

Two parts are the tool's own and say so: **explanations** sample each blocking rejection's
failing shape or leg every 0.1 m and name what it meets (a wall of the vehicle's class, another
bay, the lot's edge, unpaved ground), never changing the verdict; **setback** reports each marked
surface's run from the pad's front edge to the front line and its shoulders across
(`setback_layout`, the first half of the ramp's layout), with warnings for a run under 3 m
measured from the pad (the manifest's own error, since `BUILD-05` round L2, measures the paving's
reach behind the front line), a shoulder under 0.75 m and a surface the front strip's ramp lays
instead, and for each pair of marked surfaces the steepest fall along the frontage the setback cap
allows them together (`street_fall_limit`, `(band_a + band_b) / d` with `band = c (L - e)` on the
shortest run, an estimate from the asset alone; [earthworks](earthworks.md#13-lawn-setbacks-build-05)).
The editor checks none of these warnings.

**Foot ways** (`PARK-40` round W1, 2026-12-01): `check` lists each main entrance's paved way to
the street ("foot way 'Entrance - main': 40.40 m to the front street at (16.00, 20.00) …", or none
and why) and each parking place's ways to the street and the door; `--json` carries the walk
plan's payload (`walk_plan::document_payload`, points included; the contract is in
[entrance and exit](entrance_and_exit.md#walk-plan-park-40)) and `foot_ways_ms`, the derivation
measured on its own. Its warnings (an entrance without a paved way, a note for a way more than
twice the straight line) are Validate & export's warnings in both, never blocking. `plan` draws
each entrance's way in green, the places' ways thin (dashed to the door), and the straight line in
red where an entrance has none. In the editor, the **Foot ways** switch beside Car routes draws
the same payload, from `AssetAuthoringPolicy.foot_ways_json` over the lot check's input; the
script only draws what Rust returns.

**Differences from the editor, by design.** A colour scheme texture counts as readable when it
has a PNG, JPEG or WebP signature (the editor decodes it with Godot); an access point is refused
rather than clamped into the lot; a polygon move lands on 0.1 mm (a drag lands on the centimetre).
An unchanged asset's export differs from its file only where the editor's export differs too:
the retired `y_m` line is dropped, and so is `worker_capacity` on a building with an
`economy_profile` (the export writes it only without one).

**Verified 2026-12-01** (fresh; a copy of the Kuopio pack, 20 buildings, and 30 cases: the pack,
round L2's three setback drafts and seven variants the tool made, a spot on the wall, a car gate,
a narrow gate, a dock without its way in, a missing LOD, an undecodable texture and a part off
the lot): the asset editor (Godot headless in an isolated profile) and `check` list the same
issues, warnings and access-list notes, word for word, on all of them, and the same verdicts (6
blocked); the editor before and after `TOOLS-52` lists the same on all 30; the tool's bounds equal
the editor's imported bounds within 3e-8 m. A manifest the tool writes from an unchanged document
is byte identical to the file less those lines on all 20 buildings (`y_m` in every one,
`worker_capacity` in the two factories). The editor's document commands and its export
(`publish_document`, as Validate & export calls it), applied in the editor, and the same edits
through the tool write byte-identical manifests in four sequences: Move whole site; a way in's
add, move, delete, stand and arc; a new surface by Set rectangle, marked, its material, an
inserted, a deleted and a moved vertex, renamed, an access point deleted and one renamed; the lot
widened and a spot's route pinned (Edit this route). Not recorded in the editor: the access
point fields and moves, a polygon move and the setback strip, whose rules are GDScript field
handlers or the tool's own. A full `check` takes 10-96 ms in a
debug build (the power plant the longest), a `plan` 0.1-0.7 s. The analysis's dock refusal for the
machinery factory (`PARK-39`) was the test helper `editor_params`, which dropped the bay's
waypoints and stand; it now builds the editor's document, and the editor accepts the dock the
placed game accepts (`the_factorys_dock_is_proven_along_its_own_way_in`).

**First use, `BUILD-05` round L2 (2026-12-01).** The Kuopio pack's three setback versions were
made with `copy-asset` and one `batch` each (the rowhouses' three lines, the factory's yard in
twenty), checked and drawn in well under a second; the real editor (headless, isolated profile,
a copy of the pack) lists no issue on them and its export of each is byte identical to the tool's
file. The trial added `--dry-run --check`, the docks' whole ways in `plan` and `check`, and the
setback pair's street-fall limit, after the placement test, not the tool, found the factory's
door walk limiting its street to about 5 %.

**Second use, `BUILD-05` round L3 (2026-12-01).** The Kuopio pack's
`food_processing_factory_1_setback`, its car places behind the hall, was a `copy-asset` and one
`batch` of 33 lines, made and checked in 55 ms. The model is one part whose bounding box covers
the lawn behind its hall, and the lot check reads a part's box as wall: a passage opens that lawn,
as the shipped design's `forecourt` passage opens the lawn in front, so the trial added the
`passage` command. Its operations equal the editor's (the editor's document command and export,
headless in an isolated profile, on a copy of the pack: byte-identical manifests). A strip on a
document that does not export now names the export's reason.

### Corner assets (`ZONE-15`)

The editor no longer authors a corner asset (`PARCEL-12`, round ZA3): buildings stand on generated
parcels, so it neither shows nor writes a corner lot, the entrance's street or a minimum lot size
(`corner_side`, `street`, `min_zone_*_cells`). An old manifest that declares them still loads; the
editor opens it without them and its export does not write them.

- **Side-edge warnings** (`TOOLS-50`, ordinary assets): a lot whose side meets a junction (a
  corner lot from `ZONE-16`, or a lot facing a T's mouth) has the street's junction mouth
  `JUNCTION_STRETCH_M` beyond that side edge, and the lanes end there. The lot check measures
  each freight Driveway along the frontage from both side edges and gives one entry, the
  stronger level, that never blocks export (`blocks` false, `level`; the access list's note and
  a line under Validate & export after the issues):
  - **Warning**: its kerb cut within 5.0 m of a side edge (`JUNCTION_STRETCH_M`, less the
    junction rule's 1 mm slack, so a cut exactly at 5.0 m is clear): on such a lot the cut lies
    in the junction and placement refuses the asset for it (`ZONE-23`), for example "Truck
    driveway 'truck_gate' is within 5 m of the lot's right side (its kerb cut 2.0 m from it):
    on a corner lot where that side meets a junction the kerb cut lies in the junction, and the
    game will not build this asset there (ZONE-23)". On a copy of the Kuopio pack it is given
    for the machinery factory's `truck_gate`, the food processing factory's `truck_gate` and
    the coal mine's `truck_in` (kerb cuts 2.0, 0.6 and 0.3 m from the side), not its `truck_out`.
  - **Note**: otherwise its road connection (the Driveway's centre) within 13 m of a side edge
    (`JUNCTION_STRETCH_M` plus `CROSSING_JUNCTION_CLEARANCE_M`, one truck length, less that
    rule's 1 mm slack): on such a lot vehicles reach it from their own side of the road only, so
    they turn right into and out of it (`PARK-37`).

  Car Driveways get neither: no placement rule refuses them yet (`ZONE-19`), and on a one-cell
  (10 m) lot no car Driveway could keep clear of both sides. A corner asset keeps its rejection at
  its street corner and gets no side-edge entries. The editor assumes the narrowest roads'
  right-angle crossing, as for the corner rule; the placed game reads the real mouths. Rust lays
  the entries (`side_edge_notes`, `parking/validation/editor.rs`); GDScript only lists them.

### Building Site Surfaces

V1 yard visuals are authored, not inferred. The asset editor is the source of truth for local
asphalt, concrete, walkways, parking pads, service pads, and driveway aprons.

Rules:

- Asset manifests and editor export payloads are strict schemas. Unknown fields are rejected
  instead of silently preserved or repaired; when the schema changes, authored assets must be
  re-exported into the current shape.
- Building assets may define zero or more `[[site_surfaces]]` polygons.
- A site surface has `material`, optional `name`, optional `edge`, and local-space polygon
  `vertices = [[x, z], ...]` in winding order. The editor previews every surface on the lot
  plane; the retired `y_m` key is still read and ignored (below).
- Site surfaces must fit fully inside the authored lot rectangle.
- Site surface polygons must have at least three vertices, non-zero area, and no self-intersection.
- Site surfaces are authored material regions. Gameplay partitions the actual foundation/graded
  terrain triangles; it does not draw a separate horizontal polygon. These regions never become
  independent terrain-cut footprints.
- The flat terrain-ownership footprint derives from mesh-part support, entrance landings and
  authored yard regions. Yard vertices are clamped to the lot's 2 m inset before joining the support
  hull; the remaining edge strips grade to roads, neighboring pads and terrain. Structural mesh
  support is not shrunk. Driveway/parking/loading anchors alone do not expand the pad.
- Site surfaces do not imply access, parking capacity, freight capacity, service eligibility,
  pedestrian paths, or vehicle routing.
- Anchors may sit on top of site surfaces, but anchors never create surfaces by themselves.
- If an asset exports no site surfaces, the live site still has a flat support ground plane, but no
  authored asphalt/concrete material regions.
- The editor can create rectangular starting surfaces, then authors can move the whole polygon,
  drag vertices, right-click an edge to add a vertex, and right-click an existing vertex to delete it
  while preserving the minimum three-vertex polygon.
- Edges where paving meets bare ground are generated ([paving edges](#paving-edges-render-83));
  painted decals and per-material texture selection are later extensions.

### Paving edges (`RENDER-83`)

Where a site surface meets bare ground, the game lays an edge along its outline, inside the
polygon, so asphalt and concrete do not stop at grass with nothing between them. No asset models
it. It is planned in Rust from the placed site (`simulation/buildings/allocator/site/edging.rs`),
previewed in the editor and authored per surface.

```toml
[[site_surfaces]]
material = "asphalt"
edge = "flush"        # kerb | flush | none; absent: kerb for asphalt, flush for concrete
vertices = [...]
```

- Kinds: `kerb`, a raised kerb with the road kerb's size (0.15 m wide, `CURB_BAND_WIDTH_M`; 0.12 m
  high, `CURB_STEP_HEIGHT_M`), the default for `asphalt`; `flush`, a 0.14 m stone row 2 cm proud
  of the paving, the default for `concrete`; `none`. The field is optional; an older game rejects a
  manifest that carries it, as the strict schema does any new field.
- The rule, for every side of every surface whose kind is not `none`: the part of a side gets no
  edge where what lies just beyond it (5 cm outside) is
  1. other paving: another surface of the site or a neighbour's (read through the allocator's
     64 m site cells), so two lots paved to a shared line, or a walk against a car park, have
     nothing between them;
  2. a road, sidewalk or walkway road: the grounded roadbed's top, cut exactly where its outer
     seam crosses the side, at any per-side sidewalk width (`ROAD-135`); a bridge deck or a tunnel
     cuts nothing;
  3. a wall: a mesh part's footprint rings uncut by passages, or its box where it has none
     (`yard_walls`, `BUILD-06` F3: a kerb runs to the wall under an eave or a canopy, where the box
     used to cut it at the eave line; ground dressing no taller than 0.15 m is none), the site's
     or a neighbour's;
  and, for a `kerb` only, where the side lies
  4. in a Driveway's rectangle (its authored footprint, grown 1 cm), so a car never drives
     through a kerb;
  5. within 0.8 m either side of where the line from the main entrance straight to the lot's
     front line crosses it (the hedge's walkway gap), so a walk that ends short of the door
     (Kuopio `house_1`) stays open.
  A `flush` row runs on across Driveways and the entrance walk.
- Collinear pieces of one kind with the paving on the same side merge where they overlap or touch
  (1 cm), and a line under 0.3 m goes, measured with the arcs it runs on into. The
  result is sorted and does not depend on the order of surfaces, vertices, neighbours or walls.
- Corners: two stretches of one kind ending within 2 cm of each other meet in a mitre: both run to
  the outer corner and the inner edge runs to where the two inner edges cross (one width short of
  a convex right angle, one width past a reflex one); a corner sharper than about 28° ends square.
  Any other end is free, and a free kerb end tapers to the ground over 0.5 m, or over half the
  line when that is shorter.
- Round corners (`RENDER-108`): the edge follows the drawn outline below, so a kerb goes
  round every arc in one line with the ground: corners, fills, the S of a jog, a mouth's flare.
  - Order: the outline finds its runs, ends and corners; the planner (`edging/plan.rs`) lays the edges
    on the bare sides of the rings these make, less the stretches the terrain bake cuts at the
    surfaces' joints (`graded::bare_sides`, the bake's own two cuts); then the outline reads where the
    kerbs stand and gives the grass fringe its widths. No radius depends on a kerb.
  - An arc is straight pieces whose ends lie on it, each turning by at most 12° and at most 2 mm off:
    8 for a right angle at 0.3 m, 10 at 0.6 m, 13 at 1 m. The two pieces of a joint are cut along the
    arc's spoke and read one height.
  - Round a flare the kerb goes to the road's seam and is down at the ground there. A taper that runs
    over a joint sinks the pieces evenly into the ground (0.12 m at the end); one on a straight side is
    the shader's, as before.
  - A Driveway's gap that reaches an arc's end takes the arc: a drive that is all Driveway opens to the
    street without a kerb on its flares, a wider one keeps it. The entrance walk's 0.8 m run on round
    an arc.
- Homes (`RENDER-108`): a residential building of one household has no raised kerb and no white bay
  lines, in the game and in the editor's preview; its parking places are what they were
  (`BuildingData::is_home`, `edging::laid_edge`). The flush stone row is laid nowhere: `flush`, the
  default of `concrete`, reads as `none` until the field goes.
  Pieces planned by `record_the_packs_kerb_rows` (eight headings, level and sloped ground), before
  and after, each with its hash:

  | Sites | Before | After |
  |---|---|---|
  | bundled packs, 8 authored | 3,266 `a963ca95573ae875` | 2,701 `37feeb3f501da85c` |
  | Kuopio packs, 83 authored | 43,642 `07c51af1550233e7` | 22,949 `fb5ac271d661f243` |
  | Kuopio packs, 640 generated | 312,720 `10a7cf64e2ec8f0d` | 59,036 `a9a611c1cd5eb700` |

- Rounded corners and soft edges (`RENDER-108`, `site/outline.rs`): the resolved outline, for drawing
  alone. A corner is rounded where two runs that rules 1 to 3 leave bare end within 2 cm of each other
  and turn by 20° to 150°, and where one ends at a road (the mouth of a drive or a walk). At a wall or
  other paving it stays sharp, and so it does within 0.8 m of where the entrance walk leaves the
  paving.
  - An outward corner takes a radius of 0.6 m, an inward one 1 m. An inward corner two surfaces make
    (a drive against a car park) is filled with the earlier surface's material. Where the corner is
    one of that surface's polygon, or of the other's when the two have one material and edge kind,
    that surface's own ring draws the fill: an arc, and a leg to the corner unless the next side runs
    on in its line. Else it is a small ring of its own, three sides. An outward corner two surfaces
    share stays sharp.
  - Two corners share a run by need: a corner's tangent point may lie anywhere on a run that ends
    square, at a wall for one; on a run with another arc at its far end it leaves that arc what it
    needs, but takes half of the run when it wants it. So a walk 1.2 m wide ends in a half circle and
    0.8 m in one of 0.4 m, whatever the order of the corners.
  - A short jog, a run between an outward and an inward corner, becomes an S: the outward arc takes
    what it wants, and an inward arc left too little leans on it, a circle of up to 1 m tangent to its
    other run and, from outside, to the outward arc. On a jog of 0.6 m the two are 0.6 and 1 m, the
    inward one 0.65 m along its other run. What stands within that reach makes it smaller. Where a
    corner has such a jog on either side, or no circle fits, the two share the jog as two of a kind.
    A leaning fill has no ring of its own: the surface whose side the jog is draws it, in its material.
  - An outward arc keeps every parking place, loading bay, Driveway, low part, wall and the
    entrance walk's 0.6 m on the paving; an inward one stays short of walls, other paving and the lot
    line. At a mouth the lot's two side lines bound it, carried on to the road, and its front line
    does not. Paving that only touches a fill's corner or lies flush along one of its legs, as a pad in
    a drive's line does, bounds nothing: it must reach 5 mm into the fill's ground. A corner left
    with less than 0.15 m stays sharp.
  - A mouth is an inward corner between the paving's side and the road's outer seam, on a sidewalk, a
    road without one and a gravel road alike: a drive and a walk widen to the street by a flare of 1 m
    either side. Its run along the seam ends at the next paving on it, where the seam leaves the
    crossed segment's line by 2 cm, at the lot's side lines, and 1.5 m on; two mouths facing each
    other share it by need. A hedge does not move for a flare: its row is cut 0.6 m off the
    paving, and its body stays 0.2 m or more off every flare. A fence's posts and parked leaf at a gate do stand
    in the flares, at the drive's edge: the outline does not know them, nor the steps of a building's
    model, so neither makes the edge beside it hard
    ([what the outline cannot read](#what-the-outline-cannot-read-render-108)). A flare is drawn paving on the ground as it is graded, and grades nothing.
    Its foot goes 2 cm under the road, so that the ground past it is not read as paving.
    The strips that keep the road's grass off a mouth (`edging/mouths.rs`) read the drawn rings, so
    they are as wide as the flares.
  - The arcs are true ones: a ring's side is straight or an arc of a signed radius, tangent to its
    neighbours. The ground's shader draws each by its exact curve
    ([`terrain.md`](terrain.md#the-exact-seam-mask)).
  - Each bare stretch carries the width of its grass fringe at both ends: 0.2 m, 0.3 m on gravel,
    nothing at a kerb and within 0.1 m of a wall, full from 0.35 m of the wall and 0.5 m beyond a
    kerb's end or the entrance walk. The ground's shader draws the fringe and the worn band by them,
    and the grass blades stand up to it ([`terrain.md`](terrain.md#gpu-grass-prototype)).
- On the ground: a stretch whose centre line lies at least 0.75 m inside its building's pad (one
  diagonal of the 0.5 m `GL0` lattice, so every ground triangle under it has its corners on the
  pad) stands at the pad's support height and reads no surface; the others stand on the visible
  surface along their centre lines through one graded gather over their own points (none when
  every stretch is deep on the pad). A level stretch is one piece; a stretch over a graded
  tie-in is halved where the ground bends by more than 2 cm, down to 0.5 m pieces (the bay
  markings' rule, `simulation/buildings/lot_rows.rs`, shared with `PARK-30`), and two halves
  whose shared end lies within 5 mm of the line joining their far ends are one piece again (a
  merged piece merges no further).
- Rows: one instance per piece, 16 floats: a row-major 3 × 4 transform (x along the piece's outer
  line, its length and tilt; y up; z the horizontal unit into the paving, the profile authored in
  metres; the origin at the outer line's middle on the ground; the basis right-handed, so x runs
  with the paving on its left), then custom data: the inner edge's
  mitre run at the start and at the end (metres, signed, on a stretch's first and last piece), the
  flags (1 the start at the ground, 2 the end at the ground: a taper; 4 the piece's middle on the
  building's pad, which a held terrain stroke does not move, `TERRAIN-74`; 8 a piece of an arc, whose
  normals the shader turns along it, from the one mitre to the other) and the kind (0 kerb,
  1 flush; 2 a strip of a gravel road's surface at the lot's mouth, with flags of its own,
  [`ROAD-148`](roads.md#gravel-roads-road-148); 3 and 4 the same of a sidewalk's and a walkway's
  paving, `RENDER-106`).
- Store: the bay markings' per-building store (`lot_rows::LotRows`, shared with the paint): each
  building's rows, published by 512 m chunk under a revision; a snapshot plans up to 96 surface
  sides of marked buildings in parallel and republishes only chunks whose rows changed bit for
  bit; a load or a ground reset plans every building at once. Marked: a changed site (placement,
  rebuild, removal, its undo), the sites whose bounds touch its old or new bounds (rule 1), the
  sites a changed road piece meets (rule 2), and the buildings with a piece off their pad within a
  ground change's rectangle (a terrain stroke, an undo or redo, a road's or a site's graded
  reach). A site change's ground reach is the graded selection's own for the change
  (`graded::site_change_reaches`: the band of its bounds, the `GL0` pass-1 bins where its pad
  seams may bind the base and its lift reach over its window's floor, the same tests
  `dirty_tiles_for_site_changes` makes, one window per change), not the 64 m cap; a road
  change keeps `GRADED_CHANGE_REACH_M` and a base edit its samples' support. Nothing runs on a
  frame without a change. Render data only: nothing in the simulation reads it and nothing is
  saved.
- Drawing (round K2): one unit piece (`WorldMaterials.lot_edge_mesh`, 8 triangles, each face its
  own corners so the stone shades flat) carries the raised kerb's profile in `VERTEX` (0.15 m
  wide, 0.12 m high, a 2 cm chamfer on the paving side, reaching 5 cm under the ground) and the
  flush row's in `UV2`/`UV` (0.14 m at the ground, 2 cm proud, sloped sides); `lot_edge.gdshader`
  picks one by the instance's kind, scales the stone above the ground down to nothing at a
  tapered end, runs the mitres in proportion to the depth across the stone, and adds a held
  terrain stroke's live change (`TERRAIN-74`, `terrain_stroke_change.gdshaderinc`) to every
  piece not flagged on a pad. The stone is the road kerb's: its fragment lives in
  `kerb_stone.gdshaderinc`, which `road_sidewalk_face.gdshader` and `lot_edge.gdshader` both
  include (cloud shadow, rain, street lamps). The stream node draws one batch a 512 m chunk
  through a third parked-style layer (`ParkedLayer::lot_edges`, both kinds in one `MultiMesh`),
  to 300 m (a 0.15 m kerb is about a pixel at 280 m on a 2160-line, 60 degree view), no shadow
  pass (decision D8); `SimulationNode.get_lot_edges` hands changed chunks over as the bay paint's
  packer does, one question a frame in `parked_cars.gd`.
- Editor (round K2): Site > Surfaces has an `Edge` choice per paving surface (Auto, Kerb, Flush,
  None; Auto writes no key). The lot check's payload carries `edge_rows`, the game's planner and
  rows over the asset's paving, its mesh parts' walls, its Driveways, the entrance walk to the
  street edge and the assumed street as the road, on level ground; the preview draws them with
  the game's piece mesh on the paving's preview fill. Export writes `edge` and opening an asset
  reads it back.
- The bundled parking lots (round K2, pack 0.2.0): their modelled `kerbs` parts and `.glb` files
  are gone; the paving runs 0.15 m further at both sides (to the old kerbs' outer face), so the
  generated kerb stands where the boxes stood and the bays stay clear; the rear already met the
  lot line, so the rear kerb now stands 7.5 cm further in. Without the kerbs' bounds the lots'
  pad no longer reaches the lot line: their paving's outer two metres are a graded tie-in, as
  every other asset's are. A player's edited copy of the pack keeps its own kerbs (Options >
  Mods > Restore, `TOOLS-17`).
- Checked in the debug tests: whenever a snapshot has planned edges again, every site's outline and,
  once none waits, every building's edge rows equal a fresh plan's. 1,558 checks in 73 tests of the
  game package, 7 s of test time in all (2026-12-30).
- Bounds: planning one site is O(S × (N + W + D + R) + S²) for its S sides and the N paving sides,
  W walls, D Driveways and R road seam segments within reach; laying it O(pieces) height reads
  after one gather; an edit costs the changed site, its touching neighbours and the buildings in a
  changed ground or road rectangle, never the city.

#### What the outline cannot read (`RENDER-108`)

Counted on 2026-12-30: the given packs' 83 authored sites and 640 generated plots, and a 30,000 city of
9,727 sites with the test fence, yard and lot prop packs.

| What stands there | In a fill | Beside a soft edge | At the resolve |
|---|---|---|---|
| Hedge rows | none | no row's line within 0.3 m; 2,171 flares with a body 0.2 to 0.3 m off | laid after it |
| Fences at a gate | 4,812 fills hold a post or bay, 2,141 a parked leaf | 150 straight sides within 0.3 m of a piece | planned after it |
| Steps and other low parts of a model | 22 authored, 1,592 generated | within 0.1 m: 71 authored sides, 4,208 generated (64 and 1,456 of them nearest the main door) | only the model has them |
| Props of generated lots | none of 7,699, nor on an outward arc | none within 0.35 m | planned after it |

Hedges and props need no rule. Fences are planned when the yards are published, after the outline
resolves, and after a load by an event. A step's shape stands in no manifest: `steps` on an entrance
is a height along the walk, for the main door alone.

#### Round K1 record (2026-11-28)

Branch `kerbs`, for review; the render and the editor are round K2.

- Tests (fresh, debug): the planner on hand-made sites (a lone lot with four mitred corners and
  either winding, two lots paved to a shared line, a partial neighbour, a reflex corner and an L
  of two surfaces as one outline, Driveway and entrance gaps in a kerb and none in a flush row,
  walls, a road seam, the result under reordered surfaces, vertices, neighbours and walls, the
  Kuopio `house_1` drive and walk, level and bent ground); placed bundled lots (the road clip at
  1.5, 3 and 4 m sidewalks: back and sides edged, both sides end free within a centimetre of the
  outer seam, the seam 1.5 and 2.5 m further out; a load plans the same rows bit for bit; a
  demolition clears its chunk; two lots paved to a shared line, placed in either order, plan the
  same edges with none on the line; which edits mark which lots).
- The bay paint's store and halving moved to `lot_rows` unchanged: a digest of the paint rows of
  three lots on a 1:8 slope (876 floats) equal before and after, and the paint tests pass.
- Measured (fresh, diagnostic, not acceptance timing; release `$TEST_BINARY` of the branch, 8
  workers on the P-cores, the prepared 30k city; three runs:
  `METRUM_PERF_RESIDENTS=30000 METRUM_PERF_CACHE=<cache> $TEST_BINARY
  nodes::sim::core::populated_city::parking_supply::lot_edges::lot_edge_cost_on_a_prepared_city
  --exact --ignored --nocapture`):

  | Buildings | Surface sides | Stretches (kerb, flush) | Edge length | Pieces (kerb, flush) | Tapers | Triangles (8 a kerb piece, 6 a flush one) | Chunks | Largest chunk | Load build | Dearest building |
  | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
  | 22,037, every one edged | 150,832 | 124,516 (84,231, 40,285) | 928 km | 407,664 (321,077, 86,587) | 60,756 | 3.09 million | 64 | 9,418 pieces | 184-225 ms | 0.17 ms |

  The fixture's lots are mostly house drives on graded ground, so a stretch averages 3.3 pieces
  (the bay paint's lines 2.4); the triangles are three times the analysis's estimate, about
  75,000 in the largest chunk. Planning alone, serially, is 48 ms for the city (2.2 µs a
  building); the rest of a load build is the gathers and height reads.
- Locality (fresh; `lot_edge_locality_as_the_background_grows`, the zoned 800 m neighbourhood
  and `commit_locality`'s background of 0, 10,000 and 30,000 sites): demolishing the
  neighbourhood's building with the most paving sides marks the same 30 buildings at every tier
  (it, the lots touching it and those with an edge off their pad within the graded change's
  reach), plans the same rows bit for bit, and their planning takes 0.39, 0.43 and 0.52 ms.
- Level R (fresh, `./run.sh --timing --level R --k22`, control `dev`'s code; the path rule says
  F for the snapshot, parking and buildings paths; no 1× day was run): 30k 32× C B B C level on
  every compared row (mean -0.5 %, p99 -1.2 %, p99.9 +2.7 % within 8 %, worst unpreempted
  +0.1 %, snapshot +1.3 %), K22 30k level (commit 7.37 against 7.36 ms). One branch run's p99.9
  read 8.08 ms (the controls 7.86 and 7.72); its one rerun, timed alone after the session, read
  8.07 ms again and the snapshot component +4.3 % (0.948 to 0.988 ms, outside the 2.5 %
  tolerance; the other rows level). The frames over 8 ms are not building-change frames (minutes
  5:43, 10:07 and 12:53, their agent step and wait 2 to 6 ms, the snapshot 1.0 to 1.9 ms), but
  the snapshot's mean grows by the edges replanned after site changes (each placement or
  demolition replans about 30 buildings, most for the graded reach), so the round is handed back
  for an F-level session against a same-session control before landing (`RENDER-83`).

#### Round K2 record (2026-11-29)

Branch `kerbs`, for review: the cost cut, the drawing, the editor field and the pack change.

- Cost (fresh, diagnostic, release `$TEST_BINARY` of the branch, 8 workers on the P-cores, the
  prepared 30k city, the K1 census command): 22,037 buildings, 124,516 stretches (unchanged),
  365,781 pieces (294,492 kerb, 71,289 flush; K1 407,664), 2.78 million triangles (K1 3.09),
  the largest chunk 8,469 pieces (K1 9,418), the load build 174 ms (K1 184-225), the dearest
  building 0.066 ms (K1 0.17). 19,822 stretches stand deep on their pad and read no surface;
  every building has a piece off its pad, so every one still gathers. The rows equal those read
  from the surface everywhere for all 22,037 buildings, bit for bit; the 10 % fewer pieces are
  the planar merge's.
- Locality (fresh, `lot_edge_locality_as_the_background_grows`, the K1 command): the demolition
  marks 2 buildings at 0, 10,000 and 30,000 background sites (K1: 30, most for the 67.5 m cap),
  plans them in 0.13-0.30 ms, the same rows at every tier; the change's ground reach is one
  17 x 20 m rectangle around the lot and takes 0.10-0.11 ms. (The whole demolition, bulldoze and
  publication, took 3.0, 10.7 and 18.6 ms at the three tiers; that path is not this round's and
  was not attributed.)
- Tests (fresh, debug): a site change on a 1:8 rise replans exactly the lots it can move and
  publishes what replanning every lot does, after a placement and a removal; every lot's rows
  equal the read-everywhere rows; planar halves merge and only deep stretches skip the ground;
  the editor plans a placed bundled lot's stretches (both lots) and lays them on level ground as
  `edge_rows`; an authored `edge` exports, loads and opens again. Gate (fresh,
  `env -u DISPLAY -u WAYLAND_DISPLAY ./run.sh --test`): passed, 3,519 Rust tests (the test
  profile, debug assertions on) and the Godot stages; its first run failed two tests this round
  had left behind (the lot check payload's new key, the pack test's version), fixed. Clippy
  (`--all-targets`): no warning in the changed code.
- Level F (fresh, `./run.sh --timing --level F --k22`, control `dev` `0da1fd4cf`'s code built in
  its own worktree, branch rebased on it; one session, 8 workers on the P-cores; the branch's
  30k city is its own fixture, whose two bundled lots changed): every compared row level. 30k
  32x C B B C: mean 3.900 against 3.918 ms (+0.5 %), p99 +0.3 %, p99.9 8.04 against 7.41 ms,
  worst unpreempted +1.7 %, agent +1.2 %, snapshot 0.983 against 0.983 ms (+0.1 %; K1's lone
  rerun read +4.3 %), slot -0.2 %; the acceptance passes on both branch runs (p99.9 7.53 and
  7.28 ms) and on one of the two control runs (8.14 ms on the other). 30k 1x day: mean 1.488
  against 1.497 ms (+0.7 %), p99 -0.7 %, p99.9 +0.9 %, snapshot +0.3 %, agent +0.8 %. K22 30k:
  click-to-ack 7.94 against 7.79 ms, commit 7.91 against 7.76 ms.
- Draw cost (fresh, one rendered census, not a timing: the branch's debug library, gamescope
  headless at 1920 x 1080, the branch's prepared 30k city loaded in the game with the bundled and
  Kuopio packs, the camera 120 m up and 160 m back over the chunk with the most pieces): 64 edge
  batches city-wide holding 347,510 pieces; 5 within the 300 m draw distance (37,312 pieces);
  hiding the edge batches takes the frame from 1,215 to 1,212 draw calls and from 29.60 to
  29.42 million primitives (183,528 edge triangles drawn, 0.6 % of the frame).
- Stills (gamescope headless, isolated profile, the round's street from
  `write_the_edge_still_save` with the Kuopio houses 1 and 2, the grocery and the bundled lots;
  control: `dev`'s library and scripts with the pack as shipped): the lot and its sidewalk join,
  the join in rain, the lot at night, a kerb under a fair-weather cloud deck, two lots side by
  side, the grocery, both houses' drives, a lot on a 1:8 rise and a corner lot, before and after,
  side by side under `$ARTIFACTS/stills` for the user's look. Where the modelled kerb stopped
  in a blunt flat-grey box at the lot line, the generated one runs on in granite and tapers into
  the sidewalk.

#### Fix record (2026-11-29)

Branch `kerb-fixes`, for review: two faults the user found in play, and a third look.

- Dark kerbs ("totally dark sometimes when the other sides are brown"). Cause: each row's basis
  was the piece's direction, up and the inward unit, so a piece whose paving lay right of its
  direction had a mirrored basis (`edging::push_instance`). A MultiMesh does not flip a mirrored
  instance's winding: the rasteriser took that piece's outer faces for back faces and the
  two-sided material turned their normals inward, so every lit face of such a kerb drew dark (on
  a house drive, the walk's side; on a lot, one or two of its sides). Fix: such a piece runs the
  other way, its mitres and taper flags swapped with its ends. The shader's normals now also
  follow a taper and a tilted piece: the shaped face's normal through the inverse transpose of
  the row's basis (a MultiMesh turns `NORMAL` by the basis itself, which left a tapered or
  sloped piece's top facing straight up).
- Tests (fresh): `every_row_is_right_handed_in_every_direction` (a lot of either winding turned
  to the four quarters, with free ends on a slope; it fails on the old rows); the rendered
  `lot_edge_lighting_test` in the gate's Forward+ chain (a square of paving kerbed on all four
  sides by the editor's planner, seen four times with the camera and the sun turned together a
  quarter at a time: the spread of each screen region's mean kerb brightness over the turns was
  0.08 to 0.32 before and at most 0.001 after).
- A kerb ending short and a grass notch at a corner (Kuopio `house_2`, where the drive's back
  meets the walk). Not the mitre, merge or free-end rules. The kerb: rule 3 reads a mesh part's
  bounding rectangle as its wall; `house_2`'s reaches its front steps at local z 9.98 m and the
  drive's back lies at 10.0 m, within the 5 cm probe, so 3.66 m of the drive's back keeps no kerb
  although 0.8 m of lawn lies between it and the porch. The rule acts as specified on the data
  it has (the analysis named the bounding-rectangle limit); a ground-level outline of mesh parts
  would fix it. The notch: the graded terrain's material class near a polygon vertex
  (`terrain_cells.gdshaderinc` `cell_mask`): a fragment takes the class of the nearest corner
  sample on its side of one edge's infinite line, and within a texel of a vertex that sample can
  lie across the other edge, so lawn shows inside the paving there or paving spills into the
  lawn. Neither is changed here, and the asset is unchanged; both are follow-ups for rows.
- Bay lines and kerbs waving on a lot: the ground. Paving off the pad lies on the graded
  tie-in, which follows the natural ground; the paving, the bay lines and the kerb pieces (halved
  at 2 cm bends, as specified) all follow it. Not changed.
- Stills (gamescope headless, isolated profile, the K2 street fixture, top and low views of
  every lot, before and after; and the lighting test's four frames, before and after) under
  `$ARTIFACTS/stills`.

### Lot fences (`PARCEL-13`)

The steel fence round an industrial plot's border (`docs/parcels.md` 21.3 step 8,
[21.31](parcels.md#2131-as-built-round-p13v) the plan and rows, [21.32](parcels.md#2132-as-built-round-p13w)
the drawing). It is drawn as the paving edges are: Rust publishes rows of 16 floats by 512 m
chunk under a revision (`SimulationNode.get_lot_fences`: the pose, then the piece's code and its
variant), and the stream node draws them through a fourth parked-style layer
(`nodes/sim/render/stream/layers/parked/fences.rs`, `ParkedLayer::lot_fences`).

- Pieces: the registered fence family's (`AssetRegistry::fence_family`), listed for the renderer
  by `SimulationNode.get_lot_fence_catalogue` (code 0 the post, 1 the bay, 2 the half bay, 3 on
  the gates by opening, right first; each piece's `[[lods]]` files, its tiers' starts, its
  variants and its `[prop.line.cutout]` facts). No family registered: no pieces, no node, no
  call a frame.
- Bridge: `lot_fences.gd`, made by `parked_cars.gd` at a pack load (the vehicle catalogue's
  revision moves with every registry replaced) only while a family is registered. It loads every
  tier with [mipmaps](#imported-building-textures--render-138) through `building_meshes.gd`,
  takes each variant's albedo beside
  the asset (`<material>_albedo_<variant>.png`), builds every surface through
  `WindowMaterials.create` (the cloud shadow, rain, street lamps) with its tier's band and, on a
  cutout surface, the chain link's facts, registers each mesh by RID
  (`StreamNode.register_lot_fence_mesh`) and asks for changed chunks once a frame
  (`StreamNode.apply_lot_fences`).
- Tiers: a chunk's rows grouped by piece and variant are written to every tier's bucket of their
  piece; each tier's material keeps the pieces whose own distance from the main camera lies in its
  band (`WINDOW_TIER_BAND`), as the parked cars' tiers do (`RENDER-69`). A tier starts where the
  piece's thinnest member covers 8, 4 and 2 pixels on a 1080-line, 60 degree view: the post (66
  mm) at 7.7, 15.4 and 30.9 m, the bays and gates (the bay's 42.4 mm frame) at 5.0, 9.9 and
  19.8 m. The near tiers draw by 128 m cell, the last by 256 m cell to 500 m; no batch is drawn
  beyond 681 m.
- The chain link (`WINDOW_SCREEN_DOOR` in `building_windows.gdshader`, only where a manifest's
  cutout facts ask for it): the authored alpha test while a pixel spans a texel or less; beyond,
  a pixel is kept where its mip-filtered alpha exceeds the agents' screen-space dither
  (`agent_draw_fade.gdshaderinc`), so the kept share is the tile's coverage at every mip; once a
  diamond spans under a pixel (`rho` at least `cell_m x texels_per_m`), the tile's coverage itself
  against the dither, a steady veil. Every other cutout material is built as before.
- Shadows: cast; the posts plainly, the chain link by the same rule in the shadow pass's own
  pixels, a veil of the tile's coverage.
- Yard props (round P13x, [21.33](parcels.md#2133-as-built-round-p13x)): a prop asset with a
  `[prop.yard]` block (`footprint` in plan metres, `front` when one side faces the house,
  `variants`, `[prop.yard.cutout]` for a net; under 13 m along every axis) stands in a house's
  back yard, or on a shop's lot when it has `[[prop.yard.use]]` rows (`PARCEL-92`: `set`, `slot`
  of `island`, `drive_mouth`, `court_side` or `street_corner`, `levels`, `share`, `count`, `rank`;
  a building names a set of its own with `yard_set`). `end_m` states its far cut and `tiers_m`
  the starts of its further tiers. `lamp = { height_m, offset_m, count }` makes it a lamp
  (`PARCEL-94`): its heads light the ground with the street lamps, its emission mask is the lens.
  `yard = true` on a building's `[[mesh_parts]]` marks a part
  that is a yard prop: off the level pad, drawn on the ground under it, and with the same `lamp` key
  a lamp of the lot (`PARCEL-101`; `check` counts them)
  ([parcels](parcels.md#215-the-buildings-manifest-contract)). Drafted from a model's facts by `metrum-asset yard-draft <pack> <model folder>
  [--front] [--lamp HEIGHT:OFFSET:HEADS] [--use SET:SLOT]...`, checked by `metrum-asset check` (an invalid block refused with its message, the
  footprint inside the plan, a lamp's heads inside the model, `LOD0` within `bounding_size_m`). The catalogue lists the props
  after the fence's pieces from code 16 (the registry's yard props by id); the same layer
  and bridge draw them, their tiers starting where the prop's greatest extent covers 512 and 256
  pixels and ending where it covers 2 (or at `tiers_m`, `end_m` and 1,871 m). A pack's share archive carries each colour's albedo.

### Yard Hedges

A building asset may line its yard with a clipped hedge (`VEG-15`):

```toml
[building.yard_hedge]
hedge = "clipped"                         # the old low | medium | tall mean the same
edges = ["front", "back", "left", "right"] # optional; all four when omitted
```

Left and right are as seen from the street. The editor offers it for zoned assets under
Site → Footprint & frontage (`Yard hedge`, `Hedge edges`) and previews the planned rows on the lot
as hedge-coloured bodies at 70% opacity, so the site labels near the lot edge draw over them while
the opaque house still hides the labels behind it (`UI-07`). Rust plans them (`plan_yard_hedge` in `assets/asset/yard_hedge.rs`) from
lot geometry alone, so the preview and a spawned building lay the same rows:

- Side and back rows run on the lot line, where an adjoining lot's hedge stands too; the front row
  stands `0.75 m` inside the lot, clear of the sidewalk. In the game a side or back that borders a
  road too (a corner lot's street side) stands inset the same, and the corner between two such
  rows stays open ([`ZONE-16`](archive/zoning_cells_2026-12-17.md#non-overlap-and-coexistence)); the editor's lot has no
  roads.
- A row is cut where it would pass within `0.6 m` of a yard surface (driveway, walkway) or of a
  building's walls, and the front row is also cut `0.8 m` either side of the main entrance. Pieces
  under `1 m` are dropped. The walls are the mesh parts' boxes (their imported bounds, axis-aligned
  in the lot frame), or, where a part has a `footprint` (`BUILD-06` F3,
  [walls](buildings.md#walls-build-06)), its solids and, inside the boxes, the 3 m strip round its
  outer ring that plants keep off: a row keeps `0.6 m` off that shape, so the game never cuts it.
  The game reads the parts' bounds from its import, the editor from the meshes it loaded
  (`part_bounds`, passed with the live mesh parts to `yard_hedge_rows_json`, the same Rust), so a
  house whose eaves reach the back lot line gets a back row with a gap behind it in both
  (`VEG-16`), and a row runs on past a chamfered corner where the footprint lets it.
- Planning samples each row every `0.25 m`: O(row length / 0.25 x surface vertices), on document
  changes only.

The viewport's **Preview** button (`TOOLS-14`) replaces those with the game's opaque hedge
modules and vegetation materials. Rows still come from `plan_yard_hedge`; the shared `plan_row`
then joins their corners and places their modules. The view represents an isolated flat lot, so
neighboring buildings, roads, water and terrain slopes are not part of this authoring preview.

When a zoned building is placed, the allocator queues its rows in world space; SimCore lays them
with the same row code as the hedge brush (`plan_row`), row by row, so corners close and a row end
near a neighbour's hedge joins it. A yard row keeps to its lot line while it joins (`VEG-22`): its
end moves only to where that line crosses a hedge, or to a hedge end on the line, never to a
neighbour's corner tip half a hedge width off it, which used to tilt the row towards the street and
push its corner modules onto the sidewalk, where they were refused. A module is skipped where any hedge facing the same way already
stands within `2.5 m` across its row, so two adjoining yards share the hedge between them instead of
planting two. On a curved street, rigid lots splay apart and leave a wedge of lawn between their side
lines (`ZONE-07`); there each yard moves its side row onto the wedge's centre line, which starts
midway between the two front corners and runs midway between the two side directions, and its front
and back rows run on to meet it. Both neighbours compute the same line, so the second shares the
first's hedge. Neighbours are lots whose front corners stand within 4 m and whose sides turn less
than 30° apart; on a straight street the shared line is the lot line itself. Hedges already laid in
a save keep their shape until their building is rebuilt. The laid modules are ordinary authored vegetation, edited and removed by the brushes
like any other, and recorded under the building's parcel id and build generation (save version
`68`, table `yard_hedge_modules`). When the building is removed, its recorded modules go only if
every one still stands as laid; if the player cut or rebuilt any of them the rest stays. Hedges the
player drew are never recorded, so a hedge joined to a yard stays when the building goes.
Authored plants, the yard's hedge among them, keep off a building's walls and paving only, not its
whole flat support: wild vegetation still keeps the support clear, but a lawn inside it takes
hedges, shrubs and trees (`VEG-16`). The walls are the parts' boxes, or with a footprint its solids
and the 3 m strip inside the boxes round its outer ring, where canopies, eaves, porches and steps
stand (`BUILD-06` F3, [walls](buildings.md#walls-build-06)). Undoing a
bulldoze lays the yard's hedge again. Buildings placed before an asset gained a yard hedge, and
buildings in saves older than version `68`, have none recorded.

### Yard Planting

A building asset may mark lawn areas its yard grows trees, shrubs or flowers in (`VEG-17`,
`VEG-20`):

```toml
[[building.yard_planting]]
plants = "trees"                                     # trees | bushes | mixed | flowers | small_trees
name = "back yard"                                   # optional editor label
vertices = [[-9, -14], [9, -14], [9, -6.5], [-9, -6.5]]
```

The editor keeps planting areas among the yard surfaces (Site → Surfaces, `Plant trees`, `Plant
bushes`, `Plant mixed`, `Plant flowers`, `Plant small trees`, or Create → Yard planting), as a surface whose material is the plant kind,
so they are drawn, dragged and edited like paving and preview as a green wash. Their labels are
near-white in the dark theme and near-black in the light one, not the wash's green, which
vanished against the lawn (`UI-07`); every site label carries a 10-pixel halo. Export writes them as
`[[building.yard_planting]]`, never as paving, and reading an asset puts them back among the
surfaces. They are validated like surfaces: inside the lot, three or more vertices, non-zero area,
no self-intersection. They do not cut the yard hedge.

When a building is placed, each area is filled on a jittered grid in the lot's frame: trees
(the brush's scattered broadleaf-led mix) about one per 50 m², shrubs (the six yard shrubs) about one
per 14 m², mixed as a few trees among fewer shrubs and a few drifts of flowers, and flowers as a
bed: a perennial (peony, lupine or summer bedding) about every 1.6 m² in drifts of one kind
two to three metres across, with a hydrangea or rhododendron about every 35 m². Each plant keeps
its own room (`1.5 m` for a tree, `0.7 m` for a shrub, `0.35 m` for a perennial) to what the area
planted before it, so a perennial never grows inside a shrub. The grid is salted by the building's parcel
id and build generation, so two copies of one asset grow different yards, a reload grows the same
one, and a rebuilt parcel grows anew. Every plant passes the brush's clearance and spacing tests. A
tree inside a planting area needs only `1.5 m` off walls, paving and roads instead of a wild tree's
`6 m`, which also lets players plant trees there with the brush. The plants are ordinary authored
vegetation, recorded per yard (save version `69`, table `yard_planting_plants`); each one still
standing goes with its building, and undoing a bulldoze plants the same set again. Plants the
player added are never recorded. Planting costs O(area / spacing²) bounded clearance tests per
area, each with a scan of the few dozen plants that area already planted, once per spawn.

`small_trees` (`VEG-45`) is for a lawn in front of a facade: the garden's three apple trees (at
most `4.8 m` tall) about one per 60 m², among a yard shrub about every 45 m². An apple
tree clears paving and walls by its stem only, as in a garden, so draw the area in from a path its
crown must not reach over (up to `2.9 m` from the stem, the leaning tree's `4.7 m` on one side).
None is planted where a wild plant stands within its crown's radius.

A building the player places (a school, a church, a water plant) lays the same hedge and plants the
same areas (`VEG-44`). It stands on no parcel, so its yard is recorded under its stable handle: a
yard's key is one number and the build generation, and a parcel's numbers and a handle's never meet
(`YardOwner`). The number is saved in the yard tables' `parcel_id` column, whose format is
unchanged. Its plants are seeded by the building's own saved seed, not by the handle, which is new
after an undo: a bulldoze's undo plants the same set again. The wild vegetation reads its lot as
zoned land, the open planting instead of a stand; as on a parcel, wild trees keep fully clear only
of its pad and paving, so an open-planting tree may stand on a front lawn. The cost is one bounded site
lookup for each wild plant that stands by its stand alone. A save made before keeps the hand-placed
buildings it holds bare until they are placed again.

Plants keep off the walls as hedges do (above): with a `footprint`, inside the parts' boxes only
its solids and the 3 m strip round its outer ring (`BUILD-06` F3).

A house on a generated plot reads no planting area of its asset: its back yard takes a garden
planned from its saved plot (a large tree sometimes, apple trees, a row of currant bushes;
`PARCEL-13` round P13y, [`parcels.md` 21.34](parcels.md#2134-as-built-round-p13y); the apple trees
and the currants as the imported garden members since round V41c, `VEG-41`), planted
through the same record per yard, so it goes with its building, an undo plants it again and a
save keeps it in `yard_planting_plants`.

**Preview** also replaces planting washes with the trees, shrubs and flowers the shared Rust
planting kernel accepts, keeping the same area order, spacing, wall/paving clearance (the walls
from the loaded parts' bounds and footprints, `yard_preview_plants`, as a placed building's) and
parcel/build-generation hash. The preview uses an incrementing synthetic parcel id with build
generation zero. While active, the button becomes **Reroll**; each press requests another valid
layout. **Exit preview** (or Escape) restores the exact editing meshes, labels, guide visibility
and grid material. Inspector selection, document edits and theme changes exit preview before
rebuilding the editing view. Lighting and camera controls remain available.

The renderer uses `TreeSpecies` meshes/materials and the game's cosmetic variant, proportions and
tint helpers. Editor-only guides, selection/hover overlays, scale reference, comparison mesh and
labels are hidden. Paving and the house remain visible. Neither previewing nor rerolling changes
the document, dirty flag, undo history or sandbox SimCore. Planning allocates only on these
explicit actions; no per-tick or per-frame planning was added. The pure flat-lot planner uses the
existing vegetation edit-cell index for scratch occupancy. Acceptance remains serial because
each accepted plant and hedge row constrains the next. Work is local: O(V² + L × V + C × (V + P))
for lot vertices V, hedge length L, candidate count C and accepted plants P in an area, plus
bounded neighbor queries; no city-wide scans or new spatial index.

### Grave Rows

A cemetery or a churchyard (`PARCEL-98`) states beds, and the game fills them with rows of graves.
Two blocks, both written by hand in `asset.toml`; the editor keeps the beds, moves them with **Move
whole site** and **Extend lot**, and previews every row.

The row model is a prop of the building's own pack, its folder named by its asset id:

```toml
[prop.grave_row]
graves = 5                    # always 5: the rows shown are counted by fives
cell_m = [6.0, 2.5]           # width along the row (the pitch), depth
pivot_m = [0.0, -0.78]        # the model's pivot from the cell's centre, +Z the graves' front
variants = ["mixed_granite"]  # colour variants, the default first
```

A prop is a line piece, a yard prop, a grave row or a log stack, one of them, or a plain prop without such a
block. `metrum-asset check` on it reads the block, LOD0's bounds against `bounding_size_m`, and that the model
stays inside its cell; on a plain prop, the bounds alone.

A cemetery is the building class `cemetery` ("Cemetery" among the service subtypes, profile
`churchyard_basic` by default). It goes with a profile of the kind `cemetery` and needs a grave bed
and a freight loading bay for its hearses; the export, `metrum-asset check` and placement refuse
anything else (`ECON-74`, [economy.md](economy.md#cemeteries-econ-74)).

A school is the building class `education`, with a profile of the kind `school` (`school_town` by
default); neither goes without the other (`ECON-78`, [economy.md](economy.md#schools-econ-78)).
A hospital is the class `healthcare` with a profile of the kind `hospital` (`hospital_city`) by the
same rule (`CIV-04`, [economy.md](economy.md#the-hospital)).

The building, a placed one (`placement_mode = "explicit"`), states up to 32 beds:

```toml
[[building.grave_beds]]
min = [-19.5, -24.9]          # the rectangle, asset-local x, z
max = [19.5, 16.6]
lines = "x"                   # the axis the lines run along
rows = ["prop.grave.hautarivi_1", "prop.grave.hautarivi_2"]  # alternated, all of one cell, at most 8
service_way_m = 3             # optional: a way across every line at the bed's middle
```

**The layout** (`assets/asset/grave_row.rs`, `plan_grave_rows`, pure and in whole millimetres).
Lines fill the bed from its end nearest the main entrance, in pairs back to back with a walk of
1.5 m between pairs; the first line faces that end. Cells are centred on the bed, or stand on both
sides of the service way. Rows are ordered as they will be shown: the nearest line to the entrance
first, in a line the nearest place first. 39.0 by 41.5 m holds 13 lines of 6 cells, 78 rows and 390
graves; 87.0 by 96.0 m 420 rows and 2,100 graves. A building's graves are the sum over its rows
(`AssetRegistry::graves`), never typed. `O(R log R)` for `R` rows, when the building is placed,
loaded or its asset reloaded.

**Checks.** The manifest refuses a bed outside the lot or within 0.75 m of its front line, one that
overlaps another, and beds on a zoned building. The editor's export and `metrum-asset check` refuse a
bed over the building's walls (its `footprint`, else the parts' boxes: a churchyard wall round the
beds needs a footprint, or a part a side). `metrum-asset check` also refuses a row prop the pack
lacks or of another cell, a bed too small for one row, and more than 65,535 graves, and reports the
rows and graves.

**In the game** the rows join the lot fences' store and layer (`nodes/sim/core/lot_fences.rs`,
piece codes from 512), with tiers by the model's size as a yard prop's, sheared along the row to the
ground at the cell's ends. Only the first `shown` rows are published: `ceil((used - open_fetches) / 5)`
(`shown_rows`), set from the cemetery's [burials](economy.md#cemeteries-econ-74) when they change, so a
new cemetery shows none. A change rewrites that building's rows alone. Plants keep off the beds whatever is shown. Nothing is saved. A churchyard
takes 12 of the layer's 16,384 slots, the cemetery of 420 rows 12 in one cell of a chunk and 48
across a corner of four.

### The Log Pile

A log landing (`ECON-82`, [forestry](economy.md#forestry-econ-82)) states one bed, and the game stands
its stock on it as stacks of logs. The stack's two models are props of the building's own pack:

```toml
[prop.log_stack]
fill = "full"                 # or "low": the model while the last load is under half
cell_m = [6.5, 5.5]           # width along the road (the pitch), depth; the same for both
pivot_m = [0.0, 0.0]          # optional: the pivot from the cell's centre, +Z towards the road
variants = ["spruce_pine"]    # colour variants, the default first
```

The building, an explicit one with `[building.field]` `resource = "logs"` and a profile that
harvests forest (`forestry_basic`), states the bed:

```toml
[building.pile_bed]
min = [-34.5, 8.0]            # the rectangle, asset-local x, z
max = [24.0, 13.5]
stack = "prop.logs.full"
low = "prop.logs.low"
```

**The layout** (`assets/asset/pile_bed.rs`, `plan_pile`) is the grave rows' for a bed of one line: the
line runs along the lot's front, whichever way that faces, with the log ends towards the road, its
cells centred on the bed; the cell nearest the first Driveway (the main entrance without one) fills
first. 58.5 m holds the nine stacks a pile may have. The lot has no dock and no freight Driveway: the
truck and trailer stops at the kerb, or on the lot's pull-over (below). A building with a pile bed keeps no household.

**Checks.** The manifest refuses a bed as it refuses a grave bed's rectangle, and one on a lot whose
front is not along an axis. The export, `metrum-asset check` and placement refuse a pile bed on another
profile and a forestry profile without one. The export and `check` refuse a bed over the building's
walls or over a parking or loading bay; `check` also a stack prop the pack lacks, of the wrong fill or
of another cell, a bed too small for one stack, one that would hold a second line, and more than nine
stacks. Nothing checks that a car's or a person's way keeps off the bed. `metrum-asset pile-bed` sets
the bed, `move-site` takes it along, `check` of a stack prop reads its block, its bounds and its cell, and
the editor previews the full bed.

**The pull-over** (`assets/asset/pull_over.rs`). A building with a pile bed may state the strip along
its front on which a truck called to it is to stand, off the driving lane:

```toml
[building.pull_over]
min = [-34.5, 13.6]           # the rectangle, asset-local x, z
max = [24.0, 17.1]
```

It is ground, not a surface: what it is paved with is a site surface of its own. The manifest refuses
one without a pile bed, outside the lot, not wholly in front of the bed, shorter along the front than a
truck and trailer (25 m) or narrower than 3.2 m (a 2.6 m body and 0.3 m a side). The export and `check`
also refuse one over the building's walls, a parking or loading bay or the mouth of a Driveway, and one
a walked way crosses, for every way the walk plan could lay. `metrum-asset pull-over` sets it, `move-site`
and the footprint's back-yard buttons take it along, and the export writes it back. How trucks use it is
[the pull-over's](entrance_and_exit.md#the-pull-over-of-a-landing-econ-82).

**In the game** the stacks are rows of the same store and layer as the graves', the low model in the
last cell while it is low. What stands is [the stock's](economy.md#forestry-econ-82); nothing is saved.

### Back Yards

A back yard is a deeper lot, not a hedge offset: the land stays the building's own, so zoning
reserves it and nothing else is built there. The lot is centred on the asset's origin, so the
footprint's `Back yard` buttons (`+10 m`, `−10 m`) change the lot dimension running away from the
street by one cell and move every mesh part, anchor and surface half a cell towards the street, in
one undo step. The street side, driveway and house stay where they were and the yard opens behind
(`TOOLS-12`).

### Flat-Site Authoring

The building authoring view is WYSIWYG for the local flat lot:

- The editor preview shows a flat lot plane with the authored `lot_width_cells` and
  `lot_depth_cells`, not an abstract infinite grid as the main authoring reference.
- The lot boundary is the runtime site footprint.
- Unpainted preview lot areas use the same grass material as the surrounding ground,
  independent of UI theme. Authored yard surfaces cover only their polygons.
- Mesh parts, anchors, and `[[site_surfaces]]` share the same local coordinate system.
- Authored site-surface materials preview on the flat lot as the runtime site client will render
  them.
- The editor does not choose the world height of the lot. Runtime placement chooses the height from
  road/driveway connection and neighboring fixed sites through the shared placement contract in
  [`earthworks.md`](earthworks.md).
- Zoning previews and parcel edits remain visual/legal intent only. They must not preview terrain
  deformation as if a site already existed.

### Editor Workspace

- The exported pack is the portable runtime artifact.
- The local editor workspace is optional editor-only metadata stored outside the exported runtime pack.
- The game does not require workspace files to load or validate a pack.

Canonical workspace rules:

- workspace format: `TOML`
- workspace directory: `user://asset_editor/workspaces/<workspace_id>/`
- main workspace file name: `workspace.toml`

Workspace contents:

- original source file references
- import recipes and bake settings
- LOD generation settings
- thumbnail camera settings
- editor-only notes and draft state
- autosave / recovery data

Default location:

- store workspaces in `user://asset_editor/workspaces/<workspace_id>/`
- store the editable workspace file at `user://asset_editor/workspaces/<workspace_id>/workspace.toml`
- keep autosaves, recovery files, and any editor-only caches alongside it, not inside the exported pack
- use this sibling layout:

```text
user://asset_editor/workspaces/<workspace_id>/
  workspace.toml
  autosave.toml
  recovery/
  cache/
```

Identity rules:

- `workspace_id` should be a local UUID generated by the editor
- the workspace stores the target `pack_id`
- the workspace stores the current exported pack root path
- the workspace stores editor-only source file references and bake settings
- do not use `pack_id` alone as the workspace folder name, because a creator may have multiple local branches/copies of the same pack

Workspace schema:

- `workspace_id`
- `pack_id`
- `pack_root_path`
- `last_opened_utc`
- `source_files`
- `import_recipes`
- `bake_settings`
- `thumbnail_settings`
- `editor_notes`
- `dirty_state`

Autosave and recovery rules:

- `workspace.toml` is the canonical editable workspace state
- `autosave.toml` is overwritten periodically while the editor is open
- `recovery/` stores crash-recovery snapshots only when needed
- `cache/` stores rebuildable editor-only caches that may be deleted safely
- recover from `autosave.toml` only when it is newer than `workspace.toml` and the previous session ended unexpectedly

Sharing rule:

- do not require the workspace file for the game to load the runtime pack
- do not include editor-only local source paths in the shared runtime pack
- do not include autosaves, recovery files, or editor-only notes in the shared runtime pack
- allow the editor to reopen a plain exported runtime pack even when the workspace file is missing, but warn that some rebake/rebuild features may be unavailable

Editor behavior:

- opening an exported pack should try to find an existing local workspace that points at that pack path
- if none exists, the editor should create a new external workspace automatically
- moving, copying, or re-zipping an exported pack must not invalidate the pack
- if multiple workspaces point at the same exported pack path, the editor should let the user choose which local branch/workspace to open
- if a workspace points at a pack path that no longer exists, mark it as stale instead of deleting it automatically

Lifecycle rules:

- stale workspaces remain reopenable so the user can relink them to a moved pack folder
- the editor provides a cleanup screen for stale workspaces, old autosaves, and orphaned caches
- cleanup is explicit user action, not silent background deletion

Later workspace extension rules:

- published runtime packs remain free of local paths and editor-only machine state
- cross-machine authoring handoff, if implemented, uses an explicit `Export Editable Bundle` feature
- `Export Editable Bundle` is a creator-facing handoff artifact and is not the normal mod install or share format

### Manifest Caches At Scale

- TOML remains the source of truth.
- Generated cache or index files are derived data for large mod libraries.
- Direct TOML scanning remains the fallback mode when cache data is missing, stale, or disabled for debugging.

Cache rules:

- Generate a per-pack index file named `pack.index.bin` at export or install time.
- Build startup registry data from per-pack indices instead of reparsing every `asset.toml`.
- Invalidate a per-pack index when pack version, file size/timestamp, or content hash changes.
- Never treat cache data as authoritative over TOML.
- Regenerate cache data whenever it disagrees with the source manifests.
- If the runtime deduplicates byte-identical textures or material payloads, record those content hashes in `pack.index.bin` at export or install time.
- Recompute missing or stale hashes only for the affected pack.
- Do not re-hash the entire mod library on every boot.

### Shared Resources Across Packs

- Resource sharing within the same pack is allowed.
- Cross-pack resource sharing is explicit and is not the default authoring mode.
- Self-contained packs remain the default pack model.

Cross-pack sharing rules:

- Cross-pack resource access is allowed only through declared dependency packs in `pack.toml`.
- Cross-pack resource lookup uses logical asset or resource IDs.
- Cross-pack resource lookup must not use relative filesystem paths into another pack.
- Library packs may expose shared textures, materials, or reusable prop assets.
- The editor validates that every referenced shared resource exists before export.

Placed library prop export modes:

- `embed` is the default mode.
- `embed` bakes the placed prop geometry and materials into the exported asset and removes the external pack dependency.
- `reference` stores the referenced prop asset ID plus local transform.
- `reference` requires an explicit dependency on the source library pack.

Disallowed patterns:

- arbitrary references into another pack folder
- hidden implicit dependencies
- exported assets that depend on unrelated packs without a declared dependency

Optimization rules:

- If internal deduplication is implemented, deduplicate only byte-identical texture files and material payloads.
- Use a recorded content hash from `pack.index.bin` or an install-time cache entry as the deduplication key.
- Compute or refresh deduplication hashes during export, install, or per-pack reindex.
- Do not rescan and rehash the full installed pack library on every startup only to build deduplication state.

Missing dependency behavior:

- Resolve dependency availability before normal asset registration.
- If a required dependency pack is missing or incompatible, mark the dependent pack unresolved and exclude it from normal spawn and catalog registration.
- A missing referenced prop must not crash the game.
- If an optional child prop is unresolved, load the parent asset, skip the child prop, and surface a warning.
- If a required render resource is unresolved, use a placeholder mesh or placeholder material.
- Use a high-visibility missing-material checker pattern for unresolved material references.
- If an existing save references already-placed assets from an unresolved pack, keep the simulation entry stable and render a placeholder representation until the dependency issue is fixed.

## Authoring Requirements

Supported authoring workflows:

- `packaged_asset` input is `.glb` plus textures plus metadata.
- `packaged_asset` requires only the shipped asset editor.
- `packaged_asset` supports any DCC tool that exports a compliant `.glb` matching the Metrum Rise asset contract.
- `advanced_source` input is raw source data from the reference DCC workflow or animated interchange files such as `.fbx`.
- `advanced_source` uses a conversion or bake pipeline bundled with the shipped asset editor.
- User-installed Blender, Python, Godot Editor, or Rust is not part of the supported authoring workflow.
- If a feature requires external tooling that is not bundled with the shipped editor, that feature is outside the supported workflow until the tooling is bundled.
- Native project-file support for non-Blender DCC tools is outside the v1 contract unless added explicitly later.

V1 workflow assignment:

- Buildings use `packaged_asset`.
- Props use `packaged_asset`.
- Vehicles use `packaged_asset`.
- Character VAT authoring uses `advanced_source`.
- Character VAT baking runs through tooling bundled with the shipped editor.

## Runtime Safety Boundaries

First-party and community asset packs are treated as data, not executable code.

V1 safety rules:

- no arbitrary GDScript in packs
- no native DLL/SO plugins in packs
- no arbitrary gameplay scripting in packs
- no unrestricted custom shader code as the normal mod surface

Material model:

- packs describe materials through a fixed manifest/schema
- the engine maps that schema onto its built-in material/shader set
- if advanced material features are added later, they are exposed as explicit supported flags, not as "run any shader file the pack includes"

Editor/runtime boundary:

- The shipped asset editor is a standalone Godot application, not the Godot Editor.
- The asset pipeline does not rely on `EditorPlugin`, `EditorScenePostImport`, or other editor-only extension points.

Bundled tooling rules:

- VAT baking does not rely on Godot Editor import hooks.
- The shipped editor does not depend on user-installed Blender or ad-hoc external Python scripts as part of the supported modder workflow.
- Advanced bake or decimation steps run through bundled tooling only.
- Bundled bake tooling runs in one of these forms:
  - integrated runtime code inside the shipped Godot application
  - a Rust bridge or backend bundled with that application
  - a bundled helper executable or library invoked by the editor
- Implement bundled bake logic in the existing Rust bridge unless a required bake step cannot be supported there.
- Use a separate helper executable or library only for bake steps that cannot be implemented inside the shipped application or Rust bridge.
- Automatic LOD generation is optional offline tooling.
- Automatic LOD generation is not required for importing content.
- Author-supplied LOD meshes remain the baseline import path.

V1 editor architecture:

- the shipped editor handles preview, validation, manifests, thumbnails, and pack assembly
- advanced baking or decimation uses bundled internal tooling only
- auto-generated LODs are optional outputs and are not required for importing content

Legacy tool retirement rules:

- Existing `tools/bake_vat_blend.py` / `tools/bake_vat.py` are transitional developer tooling and validation references until the self-contained replacement reaches parity. Do not delete them first and then discover the replacement disagrees on output format, orientation, or precision.
- The replacement does not need byte-for-byte float identity with the legacy output.
- The legacy Blender VAT baker supports same-file source clips, explicit action selection,
  target-height normalization, stable vertex-ID UV output, and vertex-color material baking for
  low-cost runtime crowd meshes.
- Retire the legacy tools only when all of the following are true:
  - the previewed walk cycle is visually indistinguishable at expected gameplay camera distances
  - exported VAT textures and rest meshes preserve the same orientation and vertex-ID contract
  - the baked per-channel vertex delta stays within the defined tolerance threshold, default `±0.01 m`, unless the format contract is intentionally changed

## Coordinate Conventions

Imported and exported assets use one canonical local basis.

Current repository state:

- The simulation ground plane is `XZ`; `Y` is vertical/up.
- Many simulation helpers store planar positions as `(x, z)` in `Vector2`. Some legacy field names such as `center_y` and `pos_y` actually mean world `Z`, not vertical `Y`.
- Building transforms use `facing_dir` as the transform's local `+Z` axis, so building meshes must face local `+Z`.
- The pedestrian GLTF/VAT pipeline also expects the imported mesh to face local `+Z`. Existing code comments note that Blender-facing `-Y` becomes `+Z` after the current GLTF import path.
- Vehicles are a legacy exception today: the civilian car loader applies a `180°` yaw on load and the runtime car basis currently uses `basis_z = -fwd`.

Canonical local basis:

- Use a right-handed local asset basis.
- `+Y` = up
- `+Z` = front / forward
- `+X` = right

Building assets should use canonical `+Z` frontage when practical. The exported
`[building].frontage_forward` vector is authoritative for runtime building alignment, so imported
meshes whose frontage is not yet canonical can be represented without pack-specific runtime fixes.

Vehicle compatibility rule: see
[`vehicles.md`](vehicles.md#frame).

Per-asset pivot rules:

- Buildings: see [`buildings.md`](buildings.md#frame-and-pivot).
- Characters: origin at ground level between the feet.
- Vehicles: origin at ground level on the vehicle centerline.
- Props: origin at the exact attachment point or ground-contact point used for placement.

Source authoring rules:

- Blender `4.5 LTS` or newer is the reference source-authoring environment.
- Other DCC tools are supported through compliant `.glb` export that matches the Metrum Rise asset contract.
- Native project files from non-Blender DCC tools are outside the v1 contract.
- Blender source authoring uses Blender's default `Z`-up world orientation.
- Assets that must arrive facing `+Z` in packaged output face Blender `-Y` before glTF export.
- Export canonical source assets as `.glb`.
- Hidden renderer-specific rotations are not part of the asset contract.

Editor validation rules:

- Show an axis gizmo and a front arrow on every imported mesh.
- Provide a one-click `Set Front From Current View` action.
- `Set Front From Current View` sets only the initial frontage guess for building assets and snaps
  that guess to the nearest cardinal 90-degree direction.
- Provide one import-time orientation correction step and bake the corrected result into the packaged asset.
- Show the placement pivot explicitly so creators can confirm the mesh sits on the ground plane instead of floating or sinking.
- Provide a legacy vehicle compatibility override until the runtime vehicle renderer is normalized to the same `+Z` convention as buildings and pedestrians.

Frontage persistence rule:

- The exported asset stores an explicit front direction or entrance anchor after the creator confirms it.

## Texture Orientation

Texture orientation is explicit and deterministic.

Current repository state:

- Standard building and vehicle `.glb` assets are loaded through Godot's GLTF pipeline and currently do not apply any general-purpose texture Y-flip in gameplay code.
- Ordinary `.glb` imports currently keep mesh UVs and texture images as authored.
- The VAT pedestrian pipeline is a special case. Its baked `.exr` texture already includes explicit row reversal in the tooling to match the shader's expected sampling convention, so that path must keep its dedicated handling.

Importer/editor rules:

- Do not silently auto-flip all imported textures.
- Validate albedo, normal, ORM, emission, and mask textures in the preview scene.
- Provide a per-texture vertical flip override.
- Use the vertical flip override only when preview validation shows an orientation mismatch.
- Store every flip override in asset metadata.

Editor validation tools:

- A debug material mode that overlays a numbered UV test pattern.
- A "front/top" orientation test texture so upside-down or mirrored imports are obvious immediately.
- Side-by-side material preview for albedo, normal, and packed maps.
- A checker that warns when a normal map appears to be inverted or authored in the wrong convention.

Pipeline rules:

- Ordinary static assets use `.glb` with authored UV maps.
- Exported `.glb` material orientation is validated in the asset editor before packaging.
- VAT EXR textures are pipeline-generated data.
- Manual texture-flip controls do not change VAT EXR orientation handling.

## Anchors And Bounds

Assets use explicit anchors and bounds for placement, culling, selection, and agent interaction.

Rules:

- Every asset has explicit render bounds.
- The editor auto-generates initial render bounds and the exported asset stores explicit bounds data.
- Runtime selection and culling bounds may differ from the visual mesh and do not depend on exact triangle detail.
  Editor point-picking instead intersects the visible imported LOD's triangles; box selection uses projected bounds.
- Shadow proxies are separate from visual bounds.
- Anchor metadata uses one canonical `[[anchors]]` array-of-tables shape rather than a mix of one-off fields like `entrance_anchor`, `parking_slot_1`, etc.
- Single-anchor assets still use `[[anchors]]` with exactly one entry.

Anchor requirements by asset class:

- Buildings require exactly one `entrance` anchor named `main` that marks the main door or primary access point used by the generic entrance/exit system.
- Buildings may define optional `driveway`, `parking`, and `loading_bay` anchors. These are authored
  site-layout metadata. They do not generate visual yard surfaces. A fitting `parking` anchor is
  public supply ([anchor lots](traffic.md#anchor-lots-park-01)); a `loading_bay` reached from a
  freight gate is a dock ([freight yards](traffic.md#freight-yards-park-19-to-park-22)).
- Buildings may define optional `[[site_surfaces]]` polygons for authored yard materials: asphalt
  and concrete. Live gameplay renders/queries these polygons as material/layout regions on the flat
  building-site support plane.
- Vehicles may define optional `wheel` anchors and `light` anchors for wheel positions and light-marker positions.
- Props use their exported origin as the placement point and do not require a separate anchor in v1.
- Characters use the exported feet-center origin as the placement point and do not require additional anchors in v1.

Canonical anchor TOML shape:

```toml
[[anchors]]
type = "entrance"
name = "main"
position = [0.0, 0.0, 4.5]
forward = [0.0, 0.0, 1.0]

[[anchors]]
type = "parking"
position = [-2.5, 0.0, 1.0]
forward = [0.0, 0.0, 1.0]
width_m = 2.5
length_m = 5.0
vehicle_class = "car"

[[anchors]]
type = "loading_bay"
position = [4.0, 0.0, -3.0]
forward = [0.0, 0.0, -1.0]
width_m = 3.5
length_m = 8.0
vehicle_class = "freight"

[[site_surfaces]]
material = "concrete"
name = "front_walk"
vertices = [[-0.7, 1.0], [0.7, 1.0], [0.7, 8.0], [-0.7, 8.0]]

[[site_surfaces]]
material = "asphalt"
name = "driveway_pad"
vertices = [[2.25, -2.0], [5.75, -2.0], [5.75, 6.0], [2.25, 6.0]]
```

Built-in anchor types:

- `entrance`
- `driveway`
- `parking`
- `loading_bay`
- `wheel`
- `light`

All asset classes use the same `[[anchors]]` table shape, including single-anchor cases.

Built-in site surface materials:

- `asphalt`
- `concrete`

## LOD Strategy

LOD covers authoring, packaging, and runtime selection.

Current repository state:

- Most bundled `.glb` and `.fbx` assets currently rely on Godot import settings with `meshes/generate_lods = true`.
- The roadmap also expects Godot-side distance-based switching on `GeometryInstance3D` / `MultiMeshInstance3D`.

The current repo path is not the shipped moddable-pack contract.

LOD packaging rules:

- The shipped game consumes packaged LOD outputs from the exported pack.
- The exported pack does not require a Godot Editor import step on the end user's machine.

LOD authoring rules:

- `LOD0` is always the highest-detail imported mesh.
- `LOD1`, `LOD2`, and farther representations come from author-supplied meshes or editor-generated simplifications approved in the editor.

LOD review rules:

- Skyline assets, landmark buildings, and silhouette-sensitive vehicles use author-supplied or author-reviewed LOD meshes.
- Auto-generated LODs are allowed only after preview approval in the editor.

LOD enforcement rules:

- `LOD0` is the imported primary mesh and is never replaced by an editor-generated simplification.
- Every editor-generated LOD tier starts in a draft state.
- A draft generated LOD tier is not exportable.
- The editor exports a generated LOD tier only after the creator previews it and marks it approved.
- The editor marks skyline assets, landmark buildings, and silhouette-sensitive vehicles as review-required assets.
- A review-required asset does not export while any generated LOD tier remains unapproved.

LOD rules by asset class:

- Buildings export one or more required `[[mesh_parts]]` entries. Each mesh part requires its
  own `LOD0` under `[[mesh_parts.lods]]`; additional farther tiers are also nested under that
  same part when they exist. Top-level `[[lods]]` is not valid for building assets.
- Building mesh part geometry must fit inside `lot_width_cells` x `lot_depth_cells` after applying
  its authored position, Y rotation, scale, and pivot. This is an editor/export invariant based on
  the imported mesh bounds. Manifest parsing remains engine-independent. Runtime pack loading also
  imports LOD0 bounds through Godot and caches them in the asset registry for structural support;
  it no longer estimates support size from part scale. No new authored field, asset re-export or save
  conversion is required. Import failures produce a pack warning and skip the asset.
- Building part transforms use the editor's positive-Y yaw convention: +X rotates toward -Z.
  Runtime rendering and structural support share one part transform (including scale and pivot),
  and rendering reuses the allocator's frontage basis. Rotated parts must not be mirrored relative
  to the editor or their support footprints.
- Vehicles export with required `LOD0`. Additional farther tiers use ordered `[[lods]]` entries when they exist.
- Props export with required `LOD0`. Props may add `LOD1` and `LOD2`, or cull after `LOD0` or `LOD1`.
- Characters do not use ordinary mesh `[[lods]]`. Character runtime tiers are defined separately:
  - near: optional hero representation
  - mid: required VAT or another crowd-friendly mesh path in v1
  - far: optional billboard or another cheap representation when implemented

Editor responsibilities:

- import multiple LOD meshes when the author provides them
- generate draft simplified meshes offline when requested
- preview distance switching in the sandbox scene
- validate triangle and material counts per LOD tier
- accept `LOD0`-only building, vehicle, and prop assets as valid v1 imports
- warn when a building, vehicle, or prop asset exports only `LOD0` with no additional approved LOD tiers
- keep draft generated LOD tiers in editor-only state until approval
- export only approved LOD files and metadata into the pack
- preview switch behavior with the same discrete thresholds and hysteresis used at runtime

Runtime responsibilities:

- switch representations automatically by camera-distance bands in meters
- never run heavy mesh simplification at gameplay load time
- treat LOD selection as a rendering concern, not simulation metadata
- use discrete switching plus hysteresis

LOD pop-control rules:

- Adjacent LOD tiers preserve the large silhouette, roofline, wheelbase, and other high-contrast shapes.
- Runtime cross-fade blending is not the general LOD policy.
- A future cheap dither or cross-fade mode is reserved for rare skyline or landmark exceptions only.

Packaged metadata:

- store an ordered LOD list in `asset.toml`
- include only approved LOD tiers in exported `asset.toml`
- each tier references its exported file and intended range
- use asset-class default switch distances
- allow per-asset overrides only when silhouette or scale requires them

## Default Performance Budgets

Performance budgets target shipping hardware, not the development machine.

GPU shipping targets:

- GPU floor: `8 GB VRAM`
- GPU recommended: `12-16 GB VRAM`

System RAM is a separate discussion. This section covers GPU memory and render cost.

Budget constraints:

- The total-population target does not imply `1,000,000` fully detailed close-up characters on screen at once.
- VAT character cost scales with visible vertex count.
- Asset budgets must hold even without perfect per-agent occlusion behind buildings.
- Buildings, cars, and props use instancing and LOD, but careless materials and texture sizes still waste VRAM before triangle count becomes the first bottleneck.

Authoring budget rules:

- A material budget refers to render material slots, not to the number of visible real-world surface types in the art.
- Target `1` render material slot per asset.
- Use `2` render material slots only when the second slot resolves a real UV or shading constraint that cannot be handled cleanly in one slot.
- More than `2` materials triggers a warning.
- Use atlases and shared materials aggressively within a pack.
- Use these default texture sizes:
  - buildings: `1024`, with `2048` reserved for landmarks or unusually large skyline assets
  - vehicles: `512`, with `1024` reserved for buses, service trucks, or close-range hero assets
  - props: `256-512`
  - characters: shared `512-1024` atlases per archetype family
- Compression, mipmaps, and byte-identical texture deduplication are mandatory for shipped packs.
- Use masked or alpha-tested detail unless true transparency is required.

Shadow policy:

- Treat shadows as a separate geometry budget.
- Ordinary assets may still cast close-range shadows while rendering `LOD0` visually, but the shadow caster uses a dedicated shadow proxy or `LOD1` or `LOD2` instead of full `LOD0`, unless the asset is marked as a hero or landmark exception.
- Traffic, characters, small props, and foliage disable shadow casting before their final visible LOD or cull distance and may remain visibly rendered after shadows are disabled.
- Traffic impostor tiers and billboard-based render tiers do not cast shadows.
- Shipped mod packs store explicit shadow-caster mesh assets referenced by the pack manifest.
- A shadow-caster mesh may be author-supplied or generated offline by the editor.
- The shipped runtime does not depend on Godot import-time `create_shadow_meshes`.

Default LOD tiers:

### Buildings

Building tiers, triangle ceilings and how the game switches tiers by screen size are in
[`buildings.md`](buildings.md#tiers). The editor preserves variable-length authored chains,
including valid single-tier parts; its automatic inspection uses the shared screen-size policy
(`TOOLS-05`, below), and gameplay switching uses the same policy through spatial batches
(`RENDER-07`, below).

### Vehicles

Vehicle tiers and triangle ceilings are in [`vehicles.md`](vehicles.md#tiers); the provisional
numbers that stood here are kept there under
[earlier provisional tier numbers](vehicles.md#earlier-provisional-tier-numbers).

### Props

- Small prop (bench, bin, bollard, mailbox, planter):
  - `LOD0`: `50-300` triangles
  - `LOD1`: `12-80` triangles
  - optional `LOD2`: `4-20` triangles
- Medium prop (lamp post, kiosk, statue base, playground piece):
  - `LOD0`: `200-800` triangles
  - `LOD1`: `40-200` triangles
  - optional `LOD2`: `8-40` triangles
- Default camera-distance switch and cull bands for props:
  - small props: `LOD0` `0-25 m`, `LOD1` `25-80 m`, then `LOD2` `80-120 m` when present, otherwise cull after `LOD1`
  - medium props: `LOD0` `0-40 m`, `LOD1` `40-120 m`, then `LOD2` `120-250 m` when present, otherwise cull after `LOD1`
- Authoring rules:
  - props are numerous, so culling discipline matters more than making each one pretty in isolation
  - favor shared atlases and repeated materials over unique texture sets

### Foliage

Trees and foliage use a separate budget class.

- Small shrub / flower bed:
  - `LOD0`: `20-120` triangles
  - `LOD1`: `4-24` triangles
  - optional `LOD2`: billboard or card cluster
- Street tree / park tree:
  - `LOD0`: `150-600` triangles
  - `LOD1`: `24-120` triangles
  - `LOD2`: `2-12` triangles as a billboard or impostor
- Default camera-distance switch and cull bands for foliage:
  - shrub / flower bed: `LOD0` `0-15 m`, `LOD1` `15-40 m`, then `LOD2` `40-100 m` when present, otherwise cull after `LOD1`
  - street tree: `LOD0` `0-30 m`, `LOD1` `30-120 m`, `LOD2` `120-600 m`
- Authoring rules:
  - overdraw is the primary foliage bottleneck
  - use masked cutouts and early billboard transitions over dense leaf geometry
  - keep foliage atlased and repetitive; do not give ordinary trees unique 2K material sets
  - far foliage casts no shadow, and near foliage uses simplified shadow proxies

### Characters

For VAT characters, the hot-path cost is per visible vertex sample in the shader. Validate both triangles and vertices.

- Default character runtime-tier budget:
  - VAT near tier: `200-500` triangles, roughly `300-700` vertices
  - optional VAT mid tier: `80-180` triangles, roughly `120-260` vertices
  - optional billboard far tier: `2` triangles as a crowd sprite
- Default camera-distance switch bands for characters:
  - VAT near tier: `0-35 m`
  - VAT mid tier: `35-90 m` when present, otherwise keep the near tier active until the far tier or cull distance
  - billboard far tier: beyond `90 m` when present
- Authoring rules:
  - if the runtime still has only one shipped VAT mesh tier for pedestrians, enforce the lean end of the `LOD0` budget
  - keep one material per archetype family and vary look through shared atlases or palette swaps
  - no per-character unique normal/ORM stacks; the crowd system benefits much more from shared data than from micro-detail

Validation defaults:

- warn when an asset exceeds the ordinary budget for its class
- hard-error only on extreme outliers or missing required tiers
- `hero_asset = true` or equivalent override is allowed for landmarks, special service vehicles, and showcase content
- show estimated VRAM cost in the editor based on mesh, textures, mip chain, and material count

## Asset Classes

### Zoned Building

Building asset data:

- One or more visual mesh parts
- Materials/textures
- Metadata:
  - `placement_mode`
  - `zone_type` and `density` when `placement_mode = "zoned_private"`
  - `lot_width_cells`
  - `lot_depth_cells`
  - `household_capacity` and `flat_size_m2` for housing and farms; `worker_capacity` only for an
    explicit building without an `economy_profile` (a profile supplies the workers, `TOOLS-38`)
  - `service_class`
  - `economy_profile` reference
  - `asset_set`
  - `author`
  - `license`
  - `tags`
  - `mesh_parts` with local position, Y rotation, scale, pivot offset, and LOD references

Constraints:

- `lot_width_cells` and `lot_depth_cells` are first-class authored data and are not inferred from mesh size.
- The legacy `model_metadata.json` path has been replaced. `BuildingAllocator` now holds an `AssetRegistry` keyed by `pack_id:asset_id`, populated from `pack.toml` + `asset.toml` manifests via `scan_pack_dir`. Lot dimensions are read directly from `BuildingData.lot_width_cells` / `lot_depth_cells` in the manifest; no visual-scale multiplier is applied.
- If the importer offers "guess lot size from mesh", that guess is an editor suggestion only.
- The exported manifest stores explicit `lot_width_cells` and `lot_depth_cells`.
- `economy_profile` is a reference to an existing live economy profile. The asset editor should present this as a list or suggestion source from current economy data rather than expecting the importer to invent a new profile name manually.
- The shipped game/editor should include or load a baseline economy profile catalog for asset creators. When that local catalog is outdated, the editor should warn clearly and let the creator refresh to a newer profile list or newer game/editor build instead of inventing new profile names.
- The editor validates the mesh against the lot footprint and does not use free visual scaling to hide a footprint mismatch.
- The editor emits metadata that maps directly onto the runtime `width_cells`, `depth_cells`, and `asset_id` fields on `Building`. The old numeric `variant: u8` field has been removed; placement and rendering are now keyed by the stable qualified `asset_id` string.
- Before shipping arbitrary-size lots beyond `u8` bounds, upgrade footprint-related runtime fields to `u16` or `usize`.
- The current building renderer uses the building's `facing_dir` as local `+Z`, so authored building meshes must face `+Z` in packaged asset space.
- Do not rely on heavy import-time per-model scale tweaking until runtime building scale handling is normalized.
- Building exports require at least one `[[mesh_parts]]` entry, and each part requires explicit
  `LOD0` in `[[mesh_parts.lods]]`.
- Additional lower-detail building tiers are exported as ordered farther `[[mesh_parts.lods]]`
  entries for the same part when they exist.
- The editor may warn when a building part exports only `LOD0`, but `LOD0`-only parts are valid in v1.
- Draft fallback LODs generated by the editor require creator preview approval before export.

Building workflow:

1. Import one or more building mesh parts
2. Set initial frontage from current camera view if the imported front is not already correct
3. Choose `placement_mode`
4. If `placement_mode = "zoned_private"`, choose `zone_type` and `density`
5. Set `lot_width_cells` and `lot_depth_cells`
6. Snap the mesh into a preview footprint rectangle of that exact size
7. Enter capacity and asset-category metadata
8. Run validation for footprint overflow, frontage orientation, and sidewalk clearance

Runtime placement note:

- The allocator-side build-site contract is owned by [`building_allocator.md`](building_allocator.md).
- The zoning storage and paint-model contract is owned by [`zoning.md`](zoning.md).
- For asset authoring, the stable runtime-facing rule is simple: `lot_width_cells` and
  `lot_depth_cells` define the required contiguous footprint that the live allocator must find at a
  legal roadside build site.
- The asset editor does not own zoning storage layout, roadside scan order, or allocator tie-break
  rules.

### Props / Parks / Detail Objects

Version-one prop placement model:

- Props are explicitly authored standalone placeables.
- They are previewed and exported as individual assets, not as procedural "repeat this along a road" rules.
- Roadside generators, fence splines, and other procedural prop systems are later features, not part of the first importer contract.

Required metadata:

- `category`
- `bounding_size_m`
- `snap_mode`
- `terrain_behavior`
- `asset_set`
- `tags`

Concrete v1 enums:

- `snap_mode` = `free`, `grid`, `edge`, `surface`
- `terrain_behavior` = `flat_ground`, `conform_to_surface`, `hang_from_surface`

V1 parks use the prop asset contract plus grouping metadata.

### Vehicle

The vehicle asset contract is in [`vehicles.md`](vehicles.md#the-vehicle-pack-class), with the
model contract that replaces it ([`vehicles.md`](vehicles.md#model-contract-tools-41)).

### Character Source Asset

Character import follows the crowd-rendering contract.

V1 editor support:

- import rest mesh
- import skeleton
- import source clips
- preview clips inside the editor
- bake runtime output

Runtime output rules:

- V1 runtime output is a VAT-ready rest mesh plus baked animation textures.
- V1 runtime packs store baked VAT outputs only and do not include character source clips or source meshes.
- Runtime VAT rest meshes are normalized around a feet-centred origin at their authored target
  height, with shipped adult pedestrians currently baked to `1.8 m`.
- A far-distance SDF billboard descriptor is a later crowd LoD tier, not part of the primary v1 runtime path.
- The bake path is self-contained from the modder's point of view: opening the shipped editor and pressing bake is enough.
- The bake path does not depend on user-managed external tooling.

Character sharing rules:

- Share data within an archetype family.
- Do not force sharing across archetypes with different proportions or silhouettes.

Character archetypes:

- `adult_male`
- `adult_female`
- `child`

Archetype sharing rules:

- Within one archetype family, multiple characters can share the same rest mesh, VAT animation textures, and skeleton source.
- Visual variety inside one archetype family comes from swappable skin or clothing textures, palette variants, and metadata.
- Different archetype families share a texture atlas only when they are authored to the same UV/layout contract.
- Otherwise, use separate atlases for `adult_male`, `adult_female`, and `child`.

V1 archetype rules:

- `adult_male` and `adult_female` use one or a few shared body archetypes.
- Each archetype exposes several albedo or skin variants without duplicating VAT data.
- `child` is a separate archetype family with separate rest meshes and animation bakes.

Animation sharing rules:

- Share source animation clips across archetypes when rigs are compatible or retargeted.
- Shared source animation clips do not imply shared runtime VAT outputs.
- Archetypes with different rest meshes, proportions, or vertex layouts use separate baked runtime data.

Supported character metadata:

- `archetype_family`
- `age_group`
- `body_type`
- `skin_variants`
- `shared_rest_mesh`
- `shared_vat_animation`

Supported source clips in v1:

- `walk` required if using VAT pedestrians
- `idle` optional

V1 does not require a larger animation library than `walk` plus optional `idle`.

## Roads Are A Separate Editor

Road authoring is a separate later tool mode.

A road asset is not just:

- a mesh
- a texture
- a width value

Road assets also require:

- lane definitions
- sidewalk presence and width
- allowed transit mask
- junction clip behavior
- markings
- spline generation rules
- build cost / category
- topology compatibility

Road authoring remains outside the first importer milestone.

## User Experience

### Context menus and explicit manipulation — `TOOLS-07`

One on-demand context menu serves the preview, mesh/access/yard lists and library. Right-click
only opens menus; middle-drag/wheel retain camera navigation and Alt+left-click cycles overlaps.
On a touchpad, Alt (Option) with a left drag of more than 4 px orbits instead, and a two-finger
scroll or pinch zooms (`UI-03`); an Alt press released in place still cycles overlaps.
The depth-aware picker excludes occluded targets. Right-clicking an unselected object selects it
and opens its inspector; clicking a selected object preserves the complete mixed selection.
Empty-space menus preserve selection but offer creation/view actions, never unrelated deletion.
Captured document generations invalidate stale popups and file-pickers. R/Delete respect text,
library and modal focus. Toolbar deletion uses the same complete-selection command.

| Target | Context actions |
|---|---|
| Mesh | Properties, Frame, Rename, Duplicate, Rotate, LOD, Create, Delete entire part/all LOD references |
| Parking/loading | Properties, Frame, Rename, Duplicate, Rotate, Create, Delete |
| Main entrance | Properties, Frame, Rotate, Reset to frontage, Create, Delete; no rename/duplicate |
| Driveway | Properties, Frame, Rename, Duplicate, Create, Delete; no free rotation |
| Yard/edge/vertex | Properties, Frame, Rename, Duplicate, Material; valid edge insertion/vertex deletion; Create, Delete |
| Route waypoint / leg | Delete waypoint, or Insert waypoint here on a leg of the selected bay's proven way; Create |
| Scale reference / comparison | Frame and reset/hide reference, or clear comparison; preview-only, outside history |
| Library asset | Open, editable copy, comparison, show folder, copy ID, confirmed Move to Trash |
| Library pack/category/empty space | Pack-bound/category-prefilled New asset; pack folder/refresh; empty-space New asset/Create pack/Refresh |

Mixed selections expose only shared supported edits: nothing silently omits unsupported members.
The LOD submenu names the captured replacement tier and actual next/last tiers; preview offers
Automatic plus every imported tier. Removing a part never removes its model files.

Rotate offers interactive/R, left/right 90° and reverse 180°. Pointer movement starts without a
popup-to-preview jump and displays the angle and confirmation/cancellation hint. Each object
rotates around its own pivot with relative angle differences preserved, not a group orbit.
Existing lot clamps apply in the same edit. Left-click confirms exactly one undo entry without
selecting/dragging through; Escape, focus loss, another modal or document replacement cancels.
Right-click cancels the provisional operation before opening the next menu.

Create is available over yards as well as empty ground: mesh, unique main entrance (or Select
main entrance), driveway, parking, loading, asphalt and concrete. A missing ground intersection
disables location-based actions with an explanation; no open document offers New asset instead.
Placement captures the clicked **ground** point, including across a mesh picker, never a roof.
Driveways remain frontage-pinned and inward-facing. Duplicate reuses placement, retains complete
LOD/source/unknown metadata, yard polygons/materials and anchor dimensions, assigns deterministic
unique names and preserves group offsets. Cancellation leaves the document untouched; confirmation
is one undoable command. Object duplication does not copy source files.

Library Open and editable Copy use the unsaved-change guard. Copy asks for a new identity/name
and existing writable destination pack, preserves attribution and creates independent files under
`user://asset_editor/copies/`; the document remains unpublished until explicit export. Original
pack author/licence metadata and any inherited credits are retained under `attribution/`, referenced
by the draft's optional `supporting_sources` map and included in staged export. Runtime manifests
are unchanged, and destination pack authorship does not replace original model credits. Trash checks
validated user-root containment, symlinks, writability, the active publication origin and source
references retained by the working document, savepoint and undo/redo history. Confirmation names
the asset/ID/path and warns that existing saves may reference it. The target is revalidated before
native recoverable Trash; failure never falls back to permanent deletion and only success refreshes
the library. Recovery uses system Trash, not document Undo. Pack removal is not provided.

Rust owns lossless command preparation, capabilities, naming, angle/lot/polygon rules, document
history and file validation/copying. GDScript owns popup/dialog presentation, pointer projection
and transient preview transforms. Old library/vertex popups, right-drag state and duplicate
create/delete implementations are removed. Appending/removing parts retains surviving preview
resources and LOD state. Menus do not import meshes, rebuild mesh BVHs or snapshot the whole
document. Availability/rotation calculations are O(selected objects); yard placement additionally
visits selected vertices. Immutable document copies occur at operation/commit boundaries, never
per pointer motion. Selection outlines rebuild once per group update, not once per member.
Existing affected-domain guide rebuilds remain O(domain geometry), measured separately from
transform calculations; mesh-only gestures skip anchor/yard rebuilds. File planning is O(F log F)
for deterministic ordering; copying is O(files + bytes), unrelated to city size.

Hide/isolate/lock, group-pivot rotation, general clipboard and bulk pack operations remain outside
this milestone; no placeholder entries are shown.

Acceptance — 2026-09-20:

- `cargo test --manifest-path rust/Cargo.toml --lib assets::authoring`: 19 passed.
  Release build, `cargo fmt --check`, `cargo doc --no-deps` (no warnings) and `git diff --check` pass.
- All six headless suites pass: `asset_document_test`, `asset_authoring_test`,
  `asset_workspace_test`, `asset_layout_test`, `asset_selection_test`, `asset_editor_preview_test`.
  Coverage includes real input, cancellation/focus/modal/document changes, group pivots/offsets,
  visible-tier relinking, stale dialogs, full-chain undo, copied credits/export, source/undo
  protections, symlinks, read-only destinations, failed Trash and synthetic native Trash recovery.
- Rendered selection/workspace suites pass on stock Godot 4.7.2, X11 / Forward+, RX 7900 XTX:
  light/dark root and nested menus, keyboard navigation, 960×640 screen-edge placement,
  rotation feedback, depth-aware picking, library rows, independent copy and export.
- Unprofiled release comparison: HEAD `42a0ed85` versus this change, i9-12900K,
  Rust 1.98.1, `RAYON_NUM_THREADS=4`, three fresh isolated processes per fixture/build.
  Runs are serial, with no concurrent builds or rendered checks. Existing synthetic workloads:
  selection = two meshes/one anchor/one yard (10,000 idle + 1,000 query iterations);
  workspace = 100 metadata edits + 10,000 idle updates; preview = one part/four LODs,
  40 cached switches + 2,000 automatic transitions. Median of the three process means:

| Measurement | Baseline | Context menus |
|---|---:|---:|
| Idle picking (µs) | 0.730 | 0.744 |
| Pointer query (µs) | 27.818 | 27.658 |
| Metadata edit (µs) | 280.170 | 292.380 |
| Idle workspace update (µs) | 1.616 | 1.549 |
| Cached LOD switch (ms) | 0.002 | 0.002 |
| Automatic LOD transition (µs) | 10.257 | 10.193 |

Metadata notifications add about 12 µs per document edit; idle/picking/LOD costs remain comparable.
Measured queries and warmed LOD transitions perform zero imports/BVH rebuilds. New-operation
timing separates transform calculation from outline/UI rebuild: one/two selected meshes cost
3.423/6.583 µs for transforms and 38.627/66.531 µs for rebuilds; capability lookup is
1.859/2.445 µs. Group outlines rebuild once per update; pointer motion takes no document snapshots.

Reproduce with a release `.so` and a fresh `XDG_DATA_HOME`/`XDG_CONFIG_HOME` for **each** process:
`RAYON_NUM_THREADS=4 godot --headless --path <project> --script res://tests/asset_selection_test.gd
-- --asset-editor --benchmark-asset-selection`; substitute `asset_workspace_test.gd` /
`--benchmark-asset-workspace` or `asset_editor_preview_test.gd` / `--benchmark-asset-preview`.
Render checks use `--display-driver x11 --rendering-method forward_plus` instead of `--headless`,
with `--capture-selection=<directory>` or `--capture-workspace=<directory>`. Baseline/current
library SHA-256 prefixes: `ca964f35eb0f` / `fe522773cce90`. Earlier exploratory runs are not
acceptance data.

Start flow:

1. Choose `New asset…` or open a published asset from the collapsible library. Resume unfinished work through `File → Open Draft`.
2. New asset asks for building type, service subtype when applicable, name, destination pack and optional model.
3. Work freely between Overview, Model, Site, Gameplay, and Validate & export. Save incomplete drafts separately from runtime export.
4. Use the main toolbar's `Export asset…` (also in File) to reveal Validate & export, even with the inspector collapsed. Review the destination and resolve issues, then confirm with `Export runtime asset…`. Opening the review never writes asset files.

The editor does not use a one-asset-only wizard. One pack may contain and edit multiple assets in one session.

V1 editor shell:

- one shared editor shell scene
- one center viewport with shared camera controls
- one building inspector; additional asset classes remain later work
- working preview controls, not selectable placeholders for unimplemented scenes

Editor layout:

- Top: Library, New asset and Export asset are the primary asset actions. Draft open/save remain in File with Ctrl+L / Ctrl+S; they do not occupy toolbar or welcome buttons.
- Center: dominant 3D preview with Lighting & quality controls in a popup; framing respects the visible pane.
- Left: collapsible asset library, hidden initially.
- Right: one task at a time. Model shows the selected part's LOD chain directly, above expandable Placement; there is no Model subsection dropdown or read-only source-material summary. Site separates Footprint & frontage, Access points and Surfaces.
- Bottom: collapsible diagnostics, hidden initially. Addressed validation is in Validate & export, not buried in the log.

Current preview (`TOOLS-04`):

- Flat, shadow-receiving terrain beneath the preview with a 10 m × 10 m grid aligned
  to the lot cells, a selectable 1.8 m scale reference and explicit asset comparison ghost.
  The terrain is preview-only, below the lot surface, and never enters exported assets.
  `WorldMaterials.editor_ground_material()` (`editor_ground.gdshader`) draws the game's grass
  palette and site-ground lighting from two plain grass texture reads, with a fixed tint fitted to
  the terrain shader's mean lawn colour in place of its meadow noise. The full terrain shader on
  this screen-filling plane cost more than the rest of the editor view: at 1.5x render scale on
  the M2 Pro (3456x1928 window, rintamamiestalo house, vsync off) a frame took `46.5 ms` with it
  and `19.4 ms` with the editor ground, where hiding the ground entirely reaches the `16.7 ms`
  display cap. The grid is a transparent overlay.
  One static two-triangle plane uses two material passes: O(1) geometry/storage,
  no per-frame CPU updates or allocations, and constant work per visible fragment.
  Enable Scale reference, then click its figure or 10-logical-pixel circular handle and left-drag.
  Movement is free on the ground XZ plane, including across yards/anchors/meshes and outside the lot;
  it preserves the grab offset, does not snap to geometry, and never changes the asset or undo history.
  The reference turns cyan when selected. Its handle stays visible and pickable over other objects;
  the figure itself uses triangle picking and normal depth testing. Empty-space clicks only deselect.
  Its toolbar switch uses an opaque, padded button background in every state, independent of
  scene lighting; light/dark theme changes preserve readable text, including checked-hovered text.
  Escape, focus loss, a modal or hiding the reference cancels a drag. Hiding/showing, lot/frontage/theme
  changes and asset undo preserve placement; preview rebuilds do not regenerate its geometry/pick cache.
- Day/dusk/night presets and an editable hour use the shared gameplay day-cycle lighting.
  Changing the UI theme does not change the selected lighting.
- Window emission defaults to **Automatic (time of day)**, using the gameplay window
  schedule below, including pre-sunset activation and residential sleep hours. A preview-only
  selector follows the asset type by default, with residential, non-residential and
  abandoned/unfinished overrides. Day/dusk/night presets and manual hour changes update it immediately, including meshes imported later and newly selected LODs. Authored default,
  force off and force on remain explicit overrides that survive clock changes. **Model →
  Window brightness** saves the asset's strength; the lighting popup's brightness multiplier
  is temporary and applies in Automatic and Force on.
  Overrides affect preview-owned materials only; textures/factors in exported files stay unchanged.
  Materials remain authored in the source model; the editor does not expose a material inspector.
  The reference tint is linear RGB `[1.0, 0.76, 0.52]`, with restrained stable house variation
  in Automatic/gameplay (`RENDER-11`). Only materials with an emission texture participate.
  Visible emission contributes screen-space spill (`RENDER-10`).
- Automatic screen-size LOD inspection for every part, temporary per-part tier inspection, global preview
  quality presets and explicit camera framing. The visible Model list offers Automatic and each
  LOD file; clicking a tier previews it immediately. `Add LOD1…` (then LOD2, LOD3, etc.) appends
  the next mesh to this part and previews it without saving/exporting. `Replace LODn…` replaces
  or relinks the selected tier (the actually visible tier in Automatic); other tiers, placement and authored bands
  are preserved. Removing the last tier is explicit; LOD0 cannot be removed independently.
  Add/Replace LOD and mesh import share the last selected mesh directory. Replacement updates
  this saved preference immediately, so the next picker reuses it, including after an editor restart.
  All source/chain edits support undo/redo. The main readout shows the active LOD and triangle count.
  Projected asset size and engine-owned calibration boundaries are under LOD details, collapsed
  by default. The size tooltip explains its stable LOD0-bounds reference; the diagnostic updates
  live even while collapsed. Framing remains in the viewport toolbar.
  Viewport/part selection highlights the rendered tier without disabling Automatic; the highlight
  and replacement target follow zoom/quality transitions. Clicking a LOD row previews it,
  even if already highlighted. Row clicks and Add/Replace hold that tier only until the camera
  moves or its projection changes (zoom, orbit, pan or frame selection); then all inspected parts,
  including unselected ones, resume Automatic with reset transition history. The readout explains
  this temporary state; the Automatic row also exits inspection immediately. Idle, selection and
  lighting changes preserve inspection. Failed automatic switches keep inspection on the retained visible
  mesh; explicitly selecting a failed tier keeps that tier selected for source repair.
  Switching tiers preserves transforms, origins, camera and LOD0 placement bounds.
  Gameplay building switching uses the same selection policy through separate spatial batches.
- Roadside, lane/sidewalk and traffic comparison scenes are deferred and are not exposed as controls.

Planned quality-of-life features (not shipped):

- autosave of editor state
- recovery of unsaved drafts after crash or forced close
- whole-pack revalidation/rebuild (current-asset revalidation is available)

Thumbnail generation rules:

- Overview starts a framing mode that dims everything outside the capture rectangle and shows the
  output size, so the shot is composed against the real crop before it is taken. The camera stays
  live while framing. Taking the snapshot is an explicit authoring command with undo/redo.
- Output is always 1024×768. Capture crops the largest 4:3 rectangle that fits the preview pane and
  resizes once to that size, so thumbnails never vary with window or monitor size. The same image
  backs the editor list and in-game asset detail views, which makes the size a content contract
  rather than a display detail; a pane narrower than the output reports that it was upscaled.
- Captures omit anchor/yard guides and labels, frontage/lot/grid lines, selection/hover handles,
  the scale reference, comparison assets and the framing overlay itself. The model, terrain and
  authored yard surfaces remain. Helper visibility and interaction are restored after the captured
  frame, before saving the image.
- Captures live beside editor drafts, are packaged as `thumbnail.webp` (lossy, quality 0.9) on
  runtime export, and survive draft and published-asset reopening. Publication replaces the asset
  folder with exactly the files the document references (`TOOLS-08`), so a `thumbnail.png` left
  by an earlier export is removed on the next publish.
- Capture requires a rendered window; headless validation/export still works with existing thumbnail files.
- A `copy-asset` copy keeps its source's thumbnail. Agents give it its own with `tools/game.py
  editor thumbnail` (`TOOLS-53`): the editor rendered headless in gamescope, Frame entire asset,
  this capture through its own buttons, then Validate & export into a pack copy; the thumbnail is
  byte-identical to the capture frame's encoding and the same in every launch ([agent
  tools](agent_tools.md#editor)).
- Standardized per-class catalog-thumbnail rigs remain later work; current captures use the author's preview camera and lighting.

V1 inspector and viewport contract:

- The editor shell uses resizable left browser, central viewport, right inspector, and bottom log
  panes. Fixed-width side panels are not acceptable because real content packs can contain hundreds
  of assets and long authored IDs.
- Dense editor shells support dark and light UI themes from a top-right chrome switch. The selected
  mode is a local editor preference and applies to editor-owned dialogs such as mesh import.
- Viewport selection runs in `_input`, ahead of Godot's GUI layer, and claims left-clicks landing
  inside the preview pane. Controls placed inside that pane, such as the thumbnail framing actions,
  must therefore be released explicitly: selection skips the press when a `MOUSE_FILTER_STOP`
  control is hovered. Without that check a pane control still shows hover feedback while its press
  is swallowed, which presents as a dead button rather than a broken handler.
- Resizable editor UI state is local and persistent. The asset editor stores its window size and
  position, browser/inspector/log split sizes, and editor-owned dialog positions/sizes/splits so
  restarts preserve the working layout. Restored dialog geometry must be clamped to the current
  application viewport so a saved layout cannot reopen editor-owned windows outside the app.
  The mesh picker saves its own `mesh_import_dialog` section of `asset_editor.cfg`. An editor save
  takes only that section from disk and writes the rest from memory, so neither save drops the other's state.
- The asset browser (`TOOLS-34`) presents a searchable, deterministic hierarchy rather than one
  flat list. Rust builds its rows (`SimulationNode.get_asset_browser_rows(query)`, grouping in
  `rust/sim/src/assets/browser.rs`); GDScript only draws them and parses no manifest. The hierarchy
  is pack (by id), then a group read from manifest fields, never from the asset ID text, then one
  row per building. Groups appear in this fixed order:
  1. zoned buildings by `zone_type` (residential, commercial, industrial, office, mixed), then
     `density` (low, medium, high, others by name), e.g. `Residential · low density`;
  2. explicit buildings with a declared `service_class`, as `Service · <subtype>`, in the
     editor's service subtype order, unknown classes after them by name;
  3. `Parking lots`: explicit buildings of service class `parking`;
  4. `Resource extractor · <resource>` (an explicit `[building.extractor]`), then
     `Farm · <resource>` (an explicit `[building.field]`), then `Placed industry`
     (`private_business`, `ECON-66`); an explicit building's kind follows the editor's authoring
     precedence: placed industry, extractor, field, service class, plain explicit;
  5. `Other explicit buildings`, then `Props · <category>`, `Vehicles`, `Characters` and a
     fallback `Other assets`.
- Members of one upgrade family (the same `asset_set`) in one pack and group form one row, named
  by its lowest level's `display_name`, with one level chip (`L1`, `L2`, ...) per member in
  ascending level. A building outside any family is its own row with its single level chip, so
  two levels of one building, or two namesakes, never show as identical rows. Rows sort by
  display name (ASCII case folded), then qualified ID. Pack and group counts are of assets, not
  rows. A row's tooltip is its lowest level's qualified ID (and the family); a chip's tooltip is
  its level and qualified ID.
- Single click selects a row; double click or keyboard activation opens the row's lowest level.
  A single click on a level chip opens that level, and its context menu targets that level.
  Delete moves a single-level row's asset to Trash (after confirmation); on a row with more than
  one level it is refused with a line under the library's count asking for a level chip's
  context menu instead, so Delete never guesses a level. A synthetic X server click (XTest
  through gamescope's Xwayland, the path a real pointer takes) on an `L2` chip opened level 2.
  Chips are Tree buttons: a transparent texture reserves each chip's place and Tree's own hit
  test reports the click. An overlay control above the rows paints the chip labels in the button
  rectangles; a custom cell draw callback cannot, because Tree draws its rows on a canvas item of
  their own and the editor theme's opaque focus style covers anything the callback draws.
- Search terms (whitespace-separated, case ignored) must all match. A term matches the
  qualified ID, display name, group heading, zone, density, service class, extractor or field
  resource, `asset_set` or a tag; `L2`, `level2` or `level 2` matches level 2 exactly. A family
  row keeps only its matching levels.
- With no search, a `No assets yet` section after the packs lists, once, every group the game
  names without an asset that no pack fills, each as a greyed, non-selectable `(0)` row in group
  order: each built-in zoning profile's zone and density, each service subtype the editor
  creates that an executable economy profile serves (by the editor's own profile test; today
  power, water and wastewater), parking lots, placed industry, and each resource an executable extractor or field
  economy profile produces. A subtype without gameplay (police, fire, ...) is never listed as
  missing, though a pack's assets of it still show in their group. Other explicit buildings, props, vehicles and characters have no such list and never
  appear there. A group with any asset in any pack is not missing, even if no level-1 asset
  could spawn from it.
- Rows are rebuilt when the library refreshes or the search changes, never per frame:
  `O(N (Q L + log N + log G) + G log G)` for `N` registered assets, `Q` search terms, `L` bytes
  of searchable text per asset and `G` catalogue groups.
- Mesh import uses a project-native picker with folder navigation, current-folder filtering, and a
  live 3D preview of the selected GLB/GLTF/FBX file before it is accepted into the asset. The
  preview loader uses the same import path as the final building preview so the picker cannot show
  a materially different model from the exported asset.
- Building mode inspector edits shared asset fields (`asset_id`, `display_name`, `thumbnail`, `asset_set`, `tags`, optional attribution), building fields (`placement_mode`, conditional `zone_type` and `density`, `service_class`, `economy_profile`, `lot_width_cells`, `lot_depth_cells`, `frontage_forward`, `household_capacity`, `worker_capacity` (explicit buildings without a profile only), `flat_size_m2`, extractor resource metadata, field resource metadata), mesh part files/transforms, optional material paths, the required `entrance/main` anchor, and optional `driveway`/`parking`/`loading_bay` site anchors.
- Normal viewport selection is **All objects**, independent of the current inspector section.
  Click a visible mesh, anchor or yard directly; no toolbar/task change is required first.
  A plain click opens Model, Site / Access points or Site / Surfaces respectively, expanding a
  collapsed inspector. Optional explicit Meshes-only / Anchors-only / Yards-only filters remain;
  inspector navigation never changes the filter. All includes the scale reference and comparison ghost;
  these preview-only helpers select exclusively and never join authored transform groups. Authored
  objects support mixed selection; a deliberately filtered-out object cannot
  intercept a click. Anchor handles use a 12-logical-pixel radius, selected-yard vertices 8 pixels,
  independent of zoom and UI scale. Parking/loading/driveway rectangles and the visible billboard
  labels for anchors/yards are also pickable; text uses its rendered bounds, not its ground projection.
- Point-picking uses actual 3D mesh triangles, the lot-plane yard height, authored anchor heights
  and camera clipping.
  Lot/frontage/site guides, labels, selection brackets and hover outlines use normal mesh depth
  testing. Hidden anchor/yard handles are omitted when their centres are occluded; hidden targets
  never take an ordinary click, including with explicit selection filters. Visible site labels,
  vertex handles and anchor guides retain priority over the yard beneath them; remaining hits
  within a layer are nearest-first with deterministic ties. The scale-reference manipulation
  handle remains the deliberate always-visible exception. Hover outlines and a target name show
  what will be picked.
  **Alt+click** cycles through overlapping eligible objects, including occluded ones; moving the
  pointer more than 3 logical pixels or changing the camera/filter resets the cycle.
- Click selects without moving. A transform starts only after 6 logical pixels of movement;
  Escape, focus loss or a modal dialog cancels it. A completed authored-object drag is one undo command; a cancelled
  drag restores preview geometry and does not undo a preceding inspector edit. Only the selected
  yard exposes vertex and edge editing, with an 8-pixel edge target for its context menu.
- Building mesh parts can be moved on the X/Z plane by left-dragging the part in the preview
  viewport and rotated around Y with Rotate / R followed by horizontal pointer movement, with a light snap when the
  rotation is close to a 90-degree cardinal angle; the clicked part becomes the selected part and
  the inspector transform fields mirror the live manipulation. Selected mesh parts use corner
  handles; the current hover target additionally has a bounding-box outline. The editor clamps the transformed X/Z footprint of
  every mesh part to the authored lot rectangle during explicit import/move/rotate/scale actions.
  Opening a document and changing its lot dimensions never silently repair geometry; validation
  reports overflow, and export rejects parts that cannot fit inside the lot.
- Dragging an empty area in the building preview draws a selection rectangle and selects eligible
  mesh parts/anchors plus at most one yard whose projected bounds intersect it, respecting the
  active filter. Holding `Shift` while left-dragging forces rectangle selection even when the drag
  begins over a mesh part or anchor. Holding `Ctrl` while clicking toggles individual mesh parts,
  the main entrance, site anchors, or one yard into the current selection. Dragging a selected object
  moves the whole selected mesh/anchor/yard group on the X/Z plane; Rotate / R rotates the complete eligible selection. The
  main entrance can be moved or removed in a draft; runtime export requires a valid `entrance/main`.
- Model/Site provide `Delete selection`; keyboard Delete and context menus use the same command.
  Removal deletes the complete authored selection from the draft and preview, never source files.
- Site / Access points provides `Entrance`, `Driveway`, `Parking`, and `Loading Bay` add actions plus a remove action
  for the selected site anchor. Site anchors are selectable in the list or viewport, movable on the
  X/Z plane with left-drag, and (except frontage-bound driveways) rotatable around Y with Rotate / R
  using the same light cardinal snap as meshes. Delete respects the active editing context.
- The task selector stays above independently scrolling task pages. Model and Site disclose one
  relevant sub-section at a time. Changing tasks does not resize the inspector sidebar.
- Overview uses a single `Choose / manage pack…` command plus a compact selected-pack summary instead of
  separate free-form pack fields. The command opens a pack menu listing installed
  `user://mods/*/pack.toml` packs and a `Create New Pack...` action. Creating a pack writes a
  minimal `pack.toml` immediately; asset files are still added on export. Its `license` is empty,
  as is that of a pack first written by an export without one: no licence is assumed for the
  author, who sets it in `Pack settings…`.
- If an existing loaded asset is exported to a different pack, the editor must stop for an explicit
  retarget choice: `Copy`, `Move`, or `Cancel`. `Copy` writes/updates the target pack and leaves the
  original asset folder untouched. `Move` writes/updates the target pack, then deletes only the
  original asset folder after the target export and file copies succeed. A failed or incomplete
  export must never delete the original.
- If `placement_mode = "zoned_private"`, the zoning-choice controls in building mode should load their available categories and density-band combinations from the shipped zoning-profile registry rather than from hardcoded editor-only lists.
- If `placement_mode = "explicit"`, the zoning-choice controls are hidden and the building is authored outside the painted-zoning path.
- Building mode viewport shows the lot rectangle, frontage arrows,
  entrance anchor gizmo, site-anchor previews, orientation validation, and footprint overflow
  warnings. Frontage and access points share filled, tapered arrows with a split-tone head and soft
  dark keyline. The frontage edge is a continuous violet accent with cell ticks and at most three
  compact arrows; the lot uses a neutral fine outline with corner brackets. Anchor type colors,
  low-opacity fills and dashed unselected borders remain distinct; selected yards/anchors use a
  warm highlight. Labels retain their text size with lighter outlining, and screen handles have
  softer strokes without shrinking hit targets. All guides remain unshaded/depth-independent and
  readable in both themes during day/night preview. These are preview-only visuals; authored
  frontage, footprints, materials, picking priority, dragging and Alt+click are unchanged.
- The comparison ghost is explicit, not automatic. Right-clicking an asset browser row opens an
  asset context menu with `Use as comparison`; that asset remains as the viewport comparison until it is
  replaced or cleared.
- The comparison ghost uses the selected asset's first mesh part and authored part scale.
  Loading another asset into the inspector must not replace the ghost. Assets from packs with
  different source-unit conventions must compare in exported/game-space meters.
- Comparison materials retain source textures, shading, depth testing and opacity, with a subtle
  cool albedo tint on preview-owned copies. Opaque walls/roofs stay solid; authored glass/cutouts
  retain their transparency. No unlit translucent blueprint override is applied. Supported windows
  follow the same automatic/manual emission controls as the edited asset, including loading during
  Night. Neither tint nor emission changes source resources, exports or document history.
  Material setup walks N scene nodes and S surfaces in O(N + S) on load; emission changes reuse the
  existing preview-material controller and cached overrides in O(E) for E emission surfaces, with
  O(1) unchanged-state checks. Textures remain shared; clearing/replacing releases material state.
- In the All selection filter, the comparison ghost can be repositioned by dragging it with the left mouse
  button.
- The following prop/vehicle/character modes are future contracts, not selectable placeholders in the current building editor.
- Prop mode inspector edits shared asset fields (`asset_id`, `display_name`, `thumbnail`, `asset_set`, `tags`, optional attribution), prop fields (`category`, `bounding_size_m`, `snap_mode`, `terrain_behavior`), and optional material paths.
- Prop mode viewport shows ground contact, snap target, pivot, authored bounds, and orientation validation.
- Vehicle mode inspector edits shared asset fields (`asset_id`, `display_name`, `thumbnail`, `asset_set`, `tags`, optional attribution), vehicle fields (`vehicle_class`, `vehicle_family`, `length_m`, `width_m`, `height_m`, `color_variants`), optional material paths, optional `wheel`/`light` anchors, and `[[lods]]`.
- Vehicle mode viewport shows lane width, parking-bay reference, turning-circle reference, optional wheel/light anchor gizmos, forward arrow, and orientation validation.
- Character mode inspector edits shared asset fields (`asset_id`, `display_name`, `thumbnail`, `asset_set`, `tags`, optional attribution), character fields (`archetype_family`, `age_group`, `body_type`), source clip paths, bake settings, and baked runtime outputs.
- Character mode viewport plays `walk` and optional `idle`, shows a bake-status panel, and previews the result against sidewalk and doorway references.

## Cells And Reference Areas

Reference systems are class-specific.

For buildings:

- show the zoning-cell reference
- use the current game cell size
- present a resizable plot rectangle, not a fixed `3 x 3` box
- edit explicit `lot_width_cells` and `lot_depth_cells`
- preview frontage, road-facing direction, and sidewalk clearance
- set the current camera-facing side as the initial frontage guess
- always show a front arrow and support explicit frontage override
- provide presets such as `1x1`, `2x2`, `3x3`, `4x4`, `5x5`, `10x10`
- support manual width and depth entry within the currently painted zoning and map bounds

For cars:

- show lane width, parking bay, and a few turning circles
- do not use building-style lot cells as the main reference

For characters:

- show sidewalk width, a standard doorway, bench, crosswalk, and camera-distance silhouettes
- again, do not use building-style lot cells as the main reference

## Metadata And Pack Files

The pipeline uses explicit TOML manifests as the human-authored source of truth. The exported folder keeps manifests visible and editable.

This section is the canonical v1 implementation contract for manifests, IDs, and scanner behavior. If a later design note conflicts with this section, this section wins for the first implementation pass.

V1 deliberately does not require:

- cross-pack dependencies
- `[[asset_redirects]]`
- workspace files
- signature verification
- cross-pack resource references

### V1 Pack Root And Scanner Rules

The installed runtime form is one unpacked pack folder:

```text
user://mods/<pack_id>/
  pack.toml
  checksums.sha256
  pack.index.bin           # optional derived cache
  assets/
```

Scanner rules:

- A directory counts as a pack root only if it contains `pack.toml`.
- A directory counts as an asset root only if it contains `asset.toml`.
- The scanner walks `assets/` recursively and registers every asset root it finds.
- In v1, all file references inside `asset.toml` must be relative paths from that asset root.
- In v1, referenced files must stay inside that asset root. `..` path traversal is invalid.
- Folder names are for human browsing only. Runtime identity comes from `pack_id` and `asset_id`, not from a folder path alone.
- The scanner validates the canonical category-first layout under `assets/buildings/`, `assets/props/`, `assets/vehicles/`, and `assets/characters/`.
- `pack.index.bin` is optional derived data and must not be required for pack discovery.
- `checksums.sha256` is part of the exported pack format but is not the pack-root detection key.

Canonical v1 asset-root paths:

- buildings: `assets/buildings/<building_group>/<asset_slug>/asset.toml`
- props: `assets/props/<category>/<asset_slug>/asset.toml`
- vehicles: `assets/vehicles/<vehicle_class>/<asset_slug>/asset.toml`
- characters: `assets/characters/<archetype_family>/<asset_slug>/asset.toml`

`<building_group>` is a human-browsing folder bucket only. It does not define placement legality.
For ordinary zoned private buildings, the recommended bucket is the authored `zone_type`. For
explicitly placed buildings, use another stable grouping such as `service`, `utility`, or
`landmark`.

Canonical v1 pack structure:

```text
user://mods/
  kenney_city_pack/
    pack.toml
    checksums.sha256
    pack.index.bin
    assets/
      buildings/
        residential/
          lowrise_corner/
            asset.toml
            mesh.glb
            mesh_lod1.glb
            mesh_lod2.glb
            albedo.png
            normal.png
            thumbnail.png
      props/
        street_furniture/
          bench_wood/
            asset.toml
            mesh.glb
            thumbnail.png
      vehicles/
        police/
          police_cruiser/
            asset.toml
            mesh.glb
            mesh_lod1.glb
            thumbnail.png
      characters/
        adult_male/
          casual_male_a/
            asset.toml
            rest.glb
            walk.exr
            thumbnail.png
```

The repository may mirror the same pack subtree under `content/packs/` for development, but the shipped runtime scanner targets `user://mods/`.

### V1 `pack_id` And `asset_id` Rules

`pack_id` rules:

- lower-case ASCII only
- allowed characters: `a-z`, `0-9`, `_`, `-`
- must match: `^[a-z0-9][a-z0-9_-]*$`
- must be unique among installed packs

`asset_id` rules:

- lower-case ASCII only
- segments are separated by `.`
- each segment may contain `a-z`, `0-9`, `_`, `-`
- must match: `^[a-z0-9][a-z0-9_-]*(\\.[a-z0-9][a-z0-9_-]*)+$`
- must be unique within one pack

Canonical v1 `asset_id` shapes:

- building: `building.<building_group>.<slug>`
- prop: `prop.<category>.<slug>`
- vehicle: `vehicle.<vehicle_class>.<slug>`
- character: `character.<archetype_family>.<slug>`

Examples:

- `building.residential.lowrise_corner`
- `prop.street_furniture.bench_wood`
- `vehicle.police.police_cruiser`
- `character.adult_male.casual_male_a`

Editor behavior:

- The editor generates the initial `asset_id` from the asset class, category, and display name slug.
  The display-name slug is lower-case ASCII; every run of spaces, punctuation, hyphens, underscores,
  or other non-alphanumeric characters collapses to one `_`, with no leading or trailing `_`.
- The author can edit that generated ID before first export.
- Save and export both hard-fail on duplicate `asset_id` values inside one pack.
- In v1, renaming an exported asset is a breaking change. Redirects are a later feature, not part of the first implementation contract.

The globally unique runtime key is always `pack_id:asset_id`.

### V1 `pack.toml` Schema

Required fields:

- `schema_version`: integer, must equal `1`
- `pack_id`: string, must follow the `pack_id` grammar above
- `display_name`: string
- `version`: string, semantic version `MAJOR.MINOR.PATCH`
- `author`: string
- `license`: string

Optional fields:

- `description`: string
- `enabled_by_default`: boolean, default `true`

Not part of v1 `pack.toml`:

- `content_api_version`
- `[compatibility]`
- `[[dependencies]]`
- `[[asset_redirects]]`

### V1 Common `asset.toml` Fields

Required fields for every asset:

- `asset_id`: string, must follow the `asset_id` grammar above
- `asset_class`: enum, one of `building`, `prop`, `vehicle`, `character`
- `display_name`: string

Optional common fields:

- `thumbnail`: relative path to preview image
- `icon`: the name of one of the game's HUD icons (`godot/assets/ui/icons/<icon>.svg`, lowercase letters, digits and underscores) shown on the asset's build-menu tile, so assets of one service class tell themselves apart (the bundled parking lots use `parking_lot_small` and `parking_lot`). Without it, or when the game has no such icon (logged on the `events` debug channel), the tile shows the class icon. The editor keeps it as authored
- `asset_set`: lower-case slug for content grouping. For buildings, the current runtime still uses this field name for upgrade-family identity, but the intended clearer building-side concept is `upgrade_family`
- `tags`: array of strings

Optional `[attribution]` table:

- `author`: string
- `license`: string
- `source`: string URL or free-form source note

Required `[orientation]` table for exported assets:

- `up_axis`: enum, must be `+Y`
- `forward_axis`: enum, must be `+Z`
- `origin`: enum

Allowed `origin` values in v1:

- buildings: `footprint_center`
- props: `placement_anchor`
- vehicles: `vehicle_centerline`
- characters: `feet_center`

Optional `[materials]` table for static-mesh assets:

- `albedo`: relative path
- `normal`: relative path
- `orm`: relative path
- `emission`: relative path
- `opacity_mask`: relative path
- `flip_v_albedo`: boolean, default `false`
- `flip_v_normal`: boolean, default `false`
- `flip_v_orm`: boolean, default `false`
- `flip_v_emission`: boolean, default `false`
- `flip_v_opacity_mask`: boolean, default `false`

Optional `[[anchors]]` table:

- `type`: enum, one of `entrance`, `driveway`, `parking`, `loading_bay`, `wheel`, `light`
- `name`: optional string. Building `entrance/main` requires `name = "main"`; parking and loading
  anchors normally omit names and are shown by deterministic type/index labels in the editor.
- `position`: `[f32, f32, f32]`
- `forward`: `[f32, f32, f32]`; the anchor-local access/gizmo direction. Manifest validation
  rejects non-finite, zero, or non-unit vectors.
- `width_m`: optional positive float. Required for building `driveway`, `parking`, and
  `loading_bay` anchors.
- `length_m`: optional positive float. Required for building `parking` and `loading_bay` anchors.
  `driveway` anchors derive their v1 editor footprint length from `width_m`.
- `vehicle_class`: optional string, baseline values `car`, `freight`, or `service`. If present,
  validation rejects any other value.
- `exit`, `route_in`, `route_out`: optional, on a `loading_bay` only (`PARK-21`). `exit` names
  the freight `driveway` a truck leaves by, forward (after backing out of the bay when `route_out`
  starts back out of it, `PARK-61`); `route_in` is `[[x, z], …]` waypoints between
  the arrival gate's approach and the stop, `route_out` those between the stop and the exit's
  approach (only with an `exit`), asset-local metres, finite, at most 21 a way. The proof's rules
  are in [freight yards](traffic.md#stage-b-drive-through-routes-park-21-as-built).
- `stand`: optional, on a `loading_bay` only (`PARK-23`): `"nose_in"` (the default) or
  `"tail_in"`, a truck backing into the bay and leaving it forward; any other value is refused,
  and `"tail_in"` with an `exit` is refused. The editor's load JSON carries it only for
  `"tail_in"`, so an explicit `"nose_in"` is dropped at the next export.

Optional `[[site_surfaces]]` table for building visual yard polygons:

- `material`: enum, one of `asphalt` or `concrete`
- `name`: optional editor label
- `y_m`: retired (2026-11-29). It was a height for the asset-editor preview only, which gameplay
  never read; the editor's "Height (m)" field that set it is gone. It is still accepted and
  ignored, of any value, so packs and drafts written before the removal keep loading, and an
  export no longer writes it. Gameplay paving is a material partition on physical ground, not an
  elevated overlay or platform
- `edge`: optional enum, one of `kerb`, `flush` or `none`; absent takes `kerb` for `asphalt` and
  `flush` for `concrete` ([paving edges](#paving-edges-render-83))
- `setback`: optional bool, absent `false` (`BUILD-05`): a drive or walk across a lawn setback. It
  stays out of the level pad and lies on an eased ramp from the pad's front edge to the road, held
  within the setback grade cap at placement
  ([earthworks](earthworks.md#13-lawn-setbacks-build-05)). It must reach the lot's front line
  (within 0.25 m). The editor sets it with "Crosses the lawn setback" under Site > Surfaces (only
  for paving); export writes the key only when set. An older game rejects a manifest that carries
  it, as the strict schema does any new field
- `vertices`: at least three `[x, z]` pairs in asset-local metres, in winding order
- `vertices` must define a finite, non-self-intersecting polygon fully inside the authored lot

Optional `[[lods]]` table for non-building mesh assets:

- `name`: string
- `mesh`: relative path
- `min_distance_m`: `f32`
- `max_distance_m`: `f32`

LOD rules:

- `lods` are ordered from near to far.
- `min_distance_m` and `max_distance_m` must be monotonically increasing.
- `lod0` is the highest-detail mesh.
- If `lods` is omitted for non-building assets, the runtime uses the asset's primary mesh only.
  Building assets do not use top-level `[[lods]]`; they use `[[mesh_parts.lods]]`.

### V1 Building `asset.toml` Schema

Required fields:

- one `[building]` table
- at least one `[[mesh_parts]]` table
- each `[[mesh_parts]]` table must include at least one `[[mesh_parts.lods]]` entry for `LOD0`
- `placement_mode`: enum, one of `zoned_private`, `explicit`
- `lot_width_cells`: integer, `>= 1`
- `lot_depth_cells`: integer, `>= 1`

Conditional zoning fields:

- `zone_type`: required when `placement_mode = "zoned_private"`; enum, one of `residential`,
  `commercial`, `industrial`
- `density`: required when `placement_mode = "zoned_private"`; enum, one of `low`, `medium`,
  `high`
- `zone_type` and `density` must be omitted when `placement_mode = "explicit"`

Optional fields:

- `mesh_parts.name`: editor label for the part
- `mesh_parts.position`: `[f32, f32, f32]`, local metres from building origin
- `mesh_parts.rotation_degrees`: `[f32, f32, f32]`; the v1 runtime supports Y rotation for building parts
- `mesh_parts.scale`: uniform part scale, default `1.0`
- `mesh_parts.pivot_offset`: optional `[f32, f32, f32]` mesh pivot correction
- `mesh_parts.lods.file`: relative path to the part mesh file
- `mesh_parts.lods.distance_min_m` / `distance_max_m`: existing schema's ordered metre bands,
  retained on save but ignored by the screen-size preview; pending calibrated-policy migration
- `mesh_parts.passages`: optional `[[mesh_parts.passages]]` openings a vehicle drives into or
  through (`PARK-19`): `name` (unique in the part), `position` (part-local centre of the mouth at
  ground level), `forward` (level unit vector into the part that the part's Y rotation turns onto
  a lot axis), `width_m`, `length_m` (depth from the mouth), `clear_height_m` (all positive) and
  `through` (default false). The passage opens the part's wall rectangle for each vehicle class
  whose clear height it meets ([freight yards](traffic.md#stage-a1-docks-park-19-as-built))
- `corner_side` (`right` or `left`) and `[[anchors]] street` (`front` or `side`): retired keys of
  the old zoning's corner assets (`PARCEL-12`). Both are still parsed, so an older manifest loads;
  an anchor's `street` is read by nothing, and an asset that declares `corner_side` is kept out
  of growth on parcels
- `service_class`: enum, one of `none`, `police`, `fire`, `healthcare`, `education`, `power`, `water`, `waste`, `transit`, `parks`, `government`; default `none`. Non-`none` service classes are valid only for `placement_mode = "explicit"` in baseline `v1`.
- `economy_profile`: reference to an authored economy profile. Utility service assets require a resolved utility profile; the starter mappings are `power -> power_plant_basic` or `peat_power_plant_basic`, `water -> water_plant_basic`, and `waste -> wastewater_treatment_basic` (`waste` is the asset-side service class for sewage treatment). Ordinary zoned commercial service assets such as barbers and pharmacies select reusable commercial profiles such as `personal_service_small` or `health_essentials_small`; they do not set `service_class` or define barber/pharmacy-specific economy fields.
- The incoming small Machinery factory uses `placement_mode = "zoned_private"`, `zone_type = "industrial"`, `density = "low"`, `level = 1`, and `economy_profile = "machinery_factory_basic"`. Leave `service_class`, field and extractor metadata unset. Choose lot dimensions that fit the mesh; provide the usual `entrance/main` and freight-capable road access/site anchors. The profile supplies four jobs and consumes 12 Steel, 4 Metals and 2 Machinery per day to produce 42 Machinery (40 net). No factory-specific script or new asset schema is needed. Steel/Metals/Machinery imports work before upstream assets exist; see [`economy.md`](economy.md#machinery-upkeep-econ-09).
- `[building.extractor]`: optional explicit extraction contract with `resource` and `area_mode = "player_polygon"`.
- `[building.field]`: optional explicit agricultural field contract with `resource` and `area_mode = "player_polygon"`; the economy profile must be a `field_producer` that outputs the same resource, and its authored daily output is interpreted per 10,000 m2 of committed field area.
- `private_business`: boolean, default `false` (`ECON-66`). A processor the player places and a private owner runs as a grown factory is run; it has no drawn area. The editor's asset type `Placed industry` sets it and offers the processor profiles that can run placed; export writes the key only when it is set and refuses any other profile. Choosing another type clears it.
- Field/extractor economy profiles use `worker_capacity_area_m2` for staffing independently of hectare-based output. It defaults to 10,000 m2; the grain farm uses one worker per 100,000 m2. The economy editor exposes this as “Area for Worker Capacity (m²)”.
- `min_zone_width_cells`, `min_zone_depth_cells`: retired keys of the old zoning (`PARCEL-12`),
  still parsed so an older manifest loads and read by nothing
- `household_capacity`: integer, `>= 0`. Defines the number of distinct household slots (families). Required for residential. Explicit field-producing farms always provide exactly one slot; the editor displays this as a fixed value.
- `worker_capacity`: integer, `>= 0`, optional for every kind (`TOOLS-38`, checked 2026-11-21). The asset's own number never sets a building's workers in the simulation:
  - A building with an `economy_profile` takes its workers from the profile
    (`BuildingAllocator::worker_capacity_for_asset_with_catalog`); an extractor or farm scales the
    profile's workers per hectare with its drawn area (`physical_worker_capacity_for_profile`). A
    profile that is missing or not executable makes the building economy-broken: no workers. The
    asset's number is not read for any of these, so the editor shows the profile's number
    read-only with its source (for example "Workers: 10 (from the economy profile
    food_processor_basic)"), and export drops an asset's own `worker_capacity` when it has a
    profile. A manifest that still carries one loads unchanged and the number is ignored.
  - A zoned commercial or industrial building without a profile never spawns or becomes a
    level-change target (`asset_placement_params`, `level_change_target`), so export requires the
    profile and the editor does not ask for workers. The manifest loader still accepts the older
    `worker_capacity`-only form.
  - An explicit building without a profile (a parking lot, a police or fire station) hires no one:
    hiring needs a bound profile (`active_work_profile`). Its `worker_capacity` is what the game's
    build menu tile and building inspector show as its jobs; absent means 0. The editor keeps it as
    an input for these kinds only, noting that it is shown, not hired.
  - Residential buildings must not use it.
- `flat_size_m2`: float, `>= 0.0`. The average interior living area per household. Used to derive compatible starter household size from a baseline area, adult-weighted members, and lighter child-weighted extra members. Farmhouses preserve this value through export/re-import, defaulting to 120 m2 at runtime when unspecified. Authoring loads retain raw optional values rather than replacing them with effective runtime defaults. Profile-derived staffing and the fixed one-family farm contract do not erase dormant authored capacity metadata.

Placement-mode interpretation:

- `placement_mode = "zoned_private"` means the building participates in painted zoning legality,
  demand-driven private spawn, rezoning, and ordinary upgrade-family rules
- `placement_mode = "explicit"` means the building is placed directly by player, scenario, or
  explicit city systems and does not participate in painted-zoning legality, demand-owned private
  spawn, or rezoning
- future city-owned service or utility buildings and landmarks belong to `placement_mode =
  "explicit"`

Optional upgrade fields:

- `level`: integer `>= 1`, default `1`. Declares which growth tier this asset represents within its family.
- `upgrade_family`: optional string. Pairs specific assets across levels. Current runtime compatibility note: this is still stored as top-level `asset_set` in the implemented schema today

Building families and upgrade levels:

- `upgrade_family` is the intended family key for buildings. In the current runtime and file format this still uses the field name `asset_set`.
- `upgrade_family` is only meaningful for `placement_mode = "zoned_private"` in baseline `v1`.
- Assets with the same `upgrade_family` must share the same `placement_mode`, `zone_type`,
  `density`, `lot_width_cells`, and `lot_depth_cells`; together those define one closed upgrade
  family.
- `level` must be unique within a family. Two assets with the same `upgrade_family` and `level` are a conflict; the runtime logs a warning. The second asset loaded wins.
- A building at level N upgrades to level N+1 in the same family when the runtime finds a registered asset with the same `upgrade_family` and `level = N+1`. No pointer in the manifest is required. A family member never falls back to assets outside its family.
- Each family member is independently authorable. Creating a level-2 variant later never requires editing the level-1 file.
- A zoned private building with no `upgrade_family` changes level to another asset without a family with the same `zone_type`, `density`, `lot_width_cells` and `lot_depth_cells` at level N±1. A stable per-site hash picks among several, so different lots may upgrade to different variants. Assets in a family are never picked this way. Level is a wealth tier: a higher level may keep the same household or worker capacity.
- Runtime family and zone/density queries borrow their string keys. The upgrade index uses direct
  tier buckets (at most 256 for the `u8` tier domain); tier 255 has no successor. These are the
  existing registry indices, not additional copies of asset identity. Audit acceptance
  (`AUDIT-01-AS1/AS2`): five alternating unprofiled release process pairs per CPU, pinned separately
  to CPUs 0 and 16, `RAYON_NUM_THREADS=24`. Each fixture registers 128 or 2,048 families with two
  validated tiers; setup and correctness assertions are outside timing. Three warmups precede 11
  samples of 64 sweeps, measuring upgrade, downgrade and zone/density lookup as one triplet. Median
  ns/triplet for 128 / 2,048 families: CPU 0 `103.339 / 148.413 → 75.215 / 123.192`; CPU 16 `193.128
  / 263.371 → 145.682 / 213.586`. This measures registry queries only. Command:
  `assets::registry::tests::benchmark_asset_registry_lookups --exact --ignored --nocapture` on the
  matched release test executables.

- `lot_width_cells` and `lot_depth_cells` must be identical for all members of a family. The footprint does not change on upgrade; only the mesh and capacities change.
- `household_capacity` and `flat_size_m2` are tier-specific, and so are a workplace's workers through its tier's `economy_profile`. A level-2 building may house more households or provide larger flats than a level-1 building of the same family.
- Cross-density change is not an ordinary family upgrade. If gameplay later wants a building to move
  into a different density band, that must happen through rezoning plus redevelopment or
  replacement rather than by crossing density inside one `upgrade_family`.

Recommended editor behavior:

- preserve the same `upgrade_family` when creating a higher-level variant from an existing building
- keep `upgrade_family` optional; leaving it blank uses the matching-tier pool above

#### Zoning Registry Integration

The building inspector should not own hardcoded zoning-choice lists. It should consume the shipped
zoning-profile registry from [`zoning/profiles.toml`](../zoning/profiles.toml) and use the
validated runtime registry order defined in [`zoning.md`](zoning.md).

Deterministic editor rules:

- if `placement_mode = "zoned_private"`, load the shipped zoning-profile registry rather than
  maintaining editor-only `zone_type` or density lists
- present zoning choices in the same deterministic order used by the runtime UI:
  top-level `ZoneType` grouping, then `(ui_order, id)` inside each group
- if `placement_mode = "zoned_private"`, derive the available `zone_type` and `density` authoring
  choices from that loaded registry instead of from hardcoded defaults
- in baseline `v1`, the shipped registry exposes only `residential`, `commercial`, and
  `industrial`; any old editor-side `office` or `mixed` zoning controls should be removed rather
  than preserved as dead options
- if `placement_mode = "zoned_private"`, still write the asset's baseline `zone_type` and
  `density` fields into `asset.toml`; the editor does not write `ZoneProfileId` into building
  assets
- if `placement_mode = "zoned_private"`, validate authored `zone_type` and `density` against the
  loaded registry before export
- if `placement_mode = "explicit"`, do not write or validate zoning fields against the painted
  zoning-profile registry
- if the editor later shows compatible `ZoneProfile`s for a building, that compatibility view must
  be derived from the same loaded registry plus the zoning legality rules, not from a second editor
  heuristic
- if later site-specific filters such as corner-capable assets are surfaced in the UI, they should
  appear as explicit derived compatibility information rather than as hidden overrides of
  `zone_type` or `density`

#### Capacity estimation

Not built: the editor suggests no capacity (checked 2026-11-21). The worker rows below no longer
apply in any case: a zoned workplace's workers come from its economy profile (`TOOLS-38`). The
planned formulas are:

```
floors         = max(1, round(scaled_height / 3.5))        # ~3.5 m per storey
res_floors     = max(1, round(scaled_height × 0.65 / 3.5)) # residential: 35% height discount for roof pitch
footprint = scaled_width × scaled_depth           # m²
```

m² per person/worker by zone and density:

| Zone | Low | Medium | High |
|------|-----|--------|------|
| residential | 30 m²/person | 20 m²/person | 12 m²/person |
| commercial | 20 m²/worker | 15 m²/worker | 10 m²/worker |
| industrial | 25 m²/worker | 19 m²/worker | 13 m²/worker |

`level` does not affect the suggestion — capacity scaling by level is deferred until the wealth/money system is implemented.

These are starting-point estimates only. Adjust before export to reflect the intended simulation density.

Building rules:

- `placement_mode = "zoned_private"` requires both `zone_type` and `density`.
- `placement_mode = "explicit"` forbids `zone_type` and `density`.
- `placement_mode = "zoned_private"` and `zone_type = "residential"` requires
  `household_capacity` and must not use `worker_capacity`.
- `placement_mode = "zoned_private"` and `zone_type = "commercial"` or `industrial` requires an
  executable `economy_profile` at export, which supplies its workers; it writes no
  `worker_capacity` (`TOOLS-38`). The manifest loader also accepts an older asset with
  `worker_capacity` and no profile, which never spawns.
- `density` is independent of `zone_type` when `placement_mode = "zoned_private"`. A
  `residential / high` building is a high-density apartment; `residential / low` is a detached
  house. The zoning system uses `zone_type + density` together as the baseline
  placement-legality keys.
- `level` is a growth-tier field inside an upgrade family. It does not make an otherwise illegal zone-type or density combination legal.
- `upgrade_family` must not cross `zone_type` or `density` for `placement_mode = "zoned_private"`.
- `placement_mode = "explicit"` buildings should omit `upgrade_family` in baseline `v1`.
- shared asset `tags` may later act as additional zoning or build-site filters when a `ZoneProfile` explicitly requires them, but tags do not override `zone_type` or `density`.
- The asset editor should validate `zone_type` and `density` against the loaded shipped
  zoning-profile registry only when `placement_mode = "zoned_private"` so content authoring stays
  aligned with the live zoning data rather than with hardcoded editor defaults.
- `service_class = "none"` is the default for ordinary zoned private buildings.
- `placement_mode = "zoned_private"` must not export a non-`none` `service_class`.
- `placement_mode = "explicit"` may use `service_class = "none"` for landmarks or a non-`none`
  value for explicit service or utility buildings.
- Explicit utility service classes (`power`, `water`, `waste`) require an `economy_profile` that
  resolves to a utility producer or processor for the corresponding runtime utility service. The
  `waste` asset-side service class corresponds to runtime `utility_service = "sewage"`.
- `placement_mode = "zoned_private"` must not export `[building.extractor]` or `[building.field]`.
- `placement_mode = "explicit"` may export either `[building.extractor]` or `[building.field]`, but not both.
- Explicit extractor assets require an `economy_profile` that resolves to an `extractor` profile outputting the same resource.
- Explicit field assets require an `economy_profile` that resolves to a `field_producer` profile outputting the same resource.
- `private_business = true` requires `placement_mode = "explicit"` and an `economy_profile`, and
  forbids `[building.extractor]`, `[building.field]`, `service_class` and `asset_set`. The profile
  must resolve to a `processor` with workers, inputs, outputs and both timing profiles; placing the
  building checks that.
- Exactly one `[[anchors]]` entry with `type = "entrance"` and `name = "main"` is required.
- `[building].frontage_forward` defines the asset-local frontage direction used by building
  placement, rendering, and entrance-cache derivation. Older assets that omit it fall back first to
  an authored driveway's road-facing edge direction, then to the `main` entrance anchor's `forward`
  vector.
- Additional building-side site points use `type = "driveway"`, `type = "parking"`, or
  `type = "loading_bay"`, not a second generic `entrance` anchor.
- Driveway anchors require cardinal `[building].frontage_forward`, must lie on that frontage edge,
  and must point inward into the lot.
- Driveway, parking, and loading-bay footprints must fit fully inside the authored lot rectangle.
- In v1, driveway, parking, and loading-bay anchors are not rendered as ground treatment. Authored
  `[[site_surfaces]]` polygons own asphalt, concrete, walkways, parking pads, loading pads, and
  driveway-apron visuals in both the asset editor preview and live gameplay.
- The generic entrance/exit runtime uses only the `main` entrance anchor and does not interpret
  site-anchor capacity, queue behavior, parking, or freight stop behavior yet.
- Every `[[site_surfaces]]` polygon must fit fully inside the authored lot rectangle.
- In the normal case, `min_zone_*` equals the footprint size.
- `min_zone_*` reserves room for future yard or setback support without changing the core format.
- `employment_type` is not part of the v1 building schema. If job-category metadata is needed later, add it as a later extension.

### V1 Prop `asset.toml` Schema

Required fields:

- `asset_class = "prop"`
- `mesh`: relative path to mesh
- `category`: lower-case slug
- `bounding_size_m`: `[f32, f32, f32]`
- `snap_mode`: enum, one of `free`, `grid`, `edge`, `surface`
- `terrain_behavior`: enum, one of `flat_ground`, `conform_to_surface`, `hang_from_surface`

Prop rules:

- V1 props are explicitly placed standalone assets, not procedural road rules.
- V1 does not support "place every N meters along this road edge" or similar generator behavior.
- `surface` snap is for authored placement on a visible surface in the preview scene, not arbitrary runtime attachment to other packs.

### V1 Vehicle `asset.toml` Schema

The vehicle `asset.toml` schema is in [`vehicles.md`](vehicles.md#the-vehicle-pack-class).

### V1 Character `asset.toml` Schema

Required fields:

- `asset_class = "character"`
- `archetype_family`: enum, one of `adult_male`, `adult_female`, `child`
- `age_group`: enum, one of `adult`, `child`
- `body_type`: lower-case slug

Required `[runtime_vat]` table:

- `rest_mesh`: relative path to baked runtime rest mesh
- `animation_texture`: relative path to baked VAT texture
- `frame_count`: integer, `>= 1`
- `fps`: `f32`, `> 0`

Character rules:

- VAT bake authoring requires a source `walk` clip in v1.
- The baked output must be self-contained from the author's point of view: opening the shipped editor and pressing bake is enough.
- The exported runtime character asset stores baked runtime outputs only.
- Character source inputs are editor-only authoring data and are not part of the runtime pack.
- Runtime skeletal playback is out of scope. The shipped output is the baked VAT representation, not the source skeleton.

Example `pack.toml`:

```toml
schema_version = 1
pack_id = "kenney_city_pack"
display_name = "Kenney City Pack"
version = "1.0.0"
author = "Metrum Rise Team"
license = "CC0-1.0"
description = "Low-poly starter city assets."
enabled_by_default = true
```

Example building `asset.toml`:

```toml
asset_id = "building.residential.lowrise_corner"
display_name = "Residential Lowrise Corner"
thumbnail = "thumbnail.png"
asset_set = "kenney"

[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 3
lot_depth_cells = 3
frontage_forward = [0.0, 0.0, 1.0]
min_zone_width_cells = 3
min_zone_depth_cells = 3
household_capacity = 6
flat_size_m2 = 85.0
tags = ["lowrise", "starter", "suburban"]

[attribution]
author = "Kenney"
license = "CC0-1.0"
source = "https://kenney.nl/"

[orientation]
up_axis = "+Y"
forward_axis = "+Z"
origin = "footprint_center"

[materials]
albedo = "albedo.png"
normal = "normal.png"
flip_v_albedo = false
flip_v_normal = false

[[anchors]]
type = "entrance"
name = "main"
position = [0.0, 0.0, 4.5]
forward = [0.0, 0.0, 1.0]

[[mesh_parts]]
name = "main"
position = [0.0, 0.0, 0.0]
rotation_degrees = [0.0, 0.0, 0.0]
scale = 1.0
pivot_offset = [0.0, 0.0, 0.0]

[[mesh_parts.lods]]
file = "mesh.glb"
distance_min_m = 0.0
distance_max_m = 75.0

[[mesh_parts.lods]]
file = "mesh_lod1.glb"
distance_min_m = 75.0
distance_max_m = 250.0

[[mesh_parts.lods]]
file = "mesh_lod2.glb"
distance_min_m = 250.0
distance_max_m = 1000.0

[[mesh_parts]]
name = "side_building"
position = [12.0, 0.0, 0.0]
rotation_degrees = [0.0, 90.0, 0.0]
scale = 1.0

[[mesh_parts.lods]]
file = "side_building.glb"
distance_min_m = 0.0
```

The runtime derives the fully qualified identifier from the pack and asset manifests:

```text
kenney_city_pack:building.residential.lowrise_corner
```

## Validation Rules

Implemented manifest checks reject non-finite mesh-part position/rotation/pivot values, non-finite
or negative living area, and non-finite or non-positive vehicle dimensions. Prop bounds must be
finite and nonnegative, preserving planar props with zero-height bounds. Building mesh parts and
declared non-building LOD lists share file/range/order validation; character source manifests may
still omit LODs. These checks run before registration and rendering.

The validator is strict. Invalid content fails before it enters a playable build.

Hard errors:

- duplicate `pack_id` among installed packs
- duplicate `asset_id` inside one pack
- invalid `pack_id` or `asset_id` grammar
- referenced file escapes the asset root or uses `..`
- missing required textures or generated outputs
- lot size outside supported runtime bounds
- missing `placement_mode` on buildings
- missing `zone_type` on `placement_mode = "zoned_private"` buildings
- missing `density` on `placement_mode = "zoned_private"` buildings
- `zone_type` or `density` present on `placement_mode = "explicit"` buildings
- `[building.extractor]` or `[building.field]` present on `placement_mode = "zoned_private"` buildings
- both `[building.extractor]` and `[building.field]` present on the same building
- one `upgrade_family` spanning multiple `zone_type` values
- one `upgrade_family` spanning multiple `density` values
- one `upgrade_family` spanning multiple footprint sizes
- `upgrade_family` present on `placement_mode = "explicit"` buildings
- missing canonical mesh file
- invalid enum value for asset class, placement mode, zone type, prop snap mode, prop terrain behavior, vehicle taxonomy, or character archetype fields
- invalid axes / origin conventions
- character VAT authoring input lacks required `walk` source clip

Warnings:

- excessive triangle counts
- too many materials
- no additional approved LOD tiers beyond `LOD0`
- LOD distance ranges overlap or leave gaps
- bounding box exceeds declared footprint
- thumbnail missing
- no license / attribution metadata

## Model Draft Pipeline — `TOOLS-33`

**Status: design reviewed by the owner 2026-11-20; the game side is built (branch `model-draft`,
2026-11-20, for review; report and usability fixes after the proof run on branch
`model-draft-fixes`, the same day), the stills and the wanted list are not.** The decisions are marked in
[Open questions](#open-questions); a question still marked Recommended follows its recommendation
until the owner says otherwise. Where the build differs from or adds to the design, it is said in
place and listed in [As built](#as-built). The owner amended the sidecar's doors after the models
repository delivered its first sidecars (a door `kind`; the main door tagged by the builder only).
A statement marked *(unverified)* was not checked in code or files; every other
statement about current behaviour was read in the named source on 2026-11-20. Door positions in
the evidence tables were computed by hand from the `build.py` constants and each asset's
`notes.md` pivot statement, not from a build run.

The pipeline turns a building made in the separate `metrum_models` repository into a draft asset
in a local pack. The two repositories exchange files only. `metrum_models` stays standalone: what
it emits describes geometry and never names a game concept. The asset editor stays the source of
truth for every asset: a draft is a starting point the owner finishes there.

Steps and owners:

1. Wanted list (game, later step, not designed here): the missing building stock, one entry per
   wanted asset, carrying the role inputs of [Draft command](#draft-command).
2. Build (`metrum_models`): the session builds the model and writes the
   [facts sidecar](buildings.md#facts-sidecar) beside its export.
3. Draft (game): a headless command derives a draft asset from sidecar and `.glb` tiers by the
   [derivation rules](#derivation-rules) and publishes it through `files::publish`, the function
   the editor's `AssetAuthoringFiles.publish_document` ends in.
4. Acceptance (game): the [acceptance check](#acceptance-check) and stills.
5. Review (owner): the asset editor, for everything in
   [hand-authored fields](#hand-authored-fields).

Out of scope: pack zip export and releases (manual), props, vehicles, characters, explicit
(service, utility, landmark) buildings in the first version.

### Facts sidecar

The facts sidecar (`export/<name>.model.json`) is owned by
[`buildings.md`](buildings.md#facts-sidecar): its frame, fields and versions (1 and 4 for
buildings, 4 adding each door's `floor_y_m` and `storey`), the doors and their kinds, storeys,
passages, the rule the reader enforces and the worked example. What follows is the design record of
where its facts came from in the models build when the pipeline was designed (2026-11-20).

What the build data held on 2026-11-20 (read in `scripts/asset_build.py` and the ten `build.py` files):

| Fact | Today | Work in `metrum_models` |
| --- | --- | --- |
| `name`, `variants`, `default_variant`, `lods[].file` | `asset_build.Asset` fields | none |
| `lods[].triangles`, `bounds`, pivot offset | returned by `Asset.build_all()` (`stats`), printed, not stored | write them |
| texture and preview file names | fixed by the output contract | hash them |
| `source.commit`, `source.dirty` | not recorded | `git rev-parse` and `git status` at build |
| `doors` position, facing, size | present, but in ten asset-specific shapes: wall item tuples `("door_front", s, z)` with `OPENINGS` sizes (houses, terraces), `DOORS`/`DOOR_W` (pharmacy), an `entrance=True` wall (grocery), tuple tables (hall, factory) | one `doors()` function per `build.py` returning build-frame entries; no shared reader is possible |
| `doors[].main` | nowhere | new tag per asset |
| `footprint` | constants such as `HX`, `HY`, porch corners, the grocery's `OUTLINE`; no common field | new per-asset list |
| `storeys`, `dwellings` | prose in `notes.md` (`Story height`), `UNITS` in the two terraces | new per-asset values |
| `hero` | a `validate_asset.py` command-line word | new per-asset value |

Proposed home: `Asset.write_facts(stats, facts)` in `scripts/asset_build.py`, called by
`Asset.main()` after `export_all()`, with `facts` a dict each `build.py` declares in build-frame
coordinates; `write_facts` applies the pivot. `scripts/validate_asset.py` gains one check: the
sidecar parses, its hashes match the files, at most one door is `main` and that door is an
`entrance` (the file rule, now in [`buildings.md`](buildings.md#top-level-fields)), every door lies within 0.05 m of a
`footprint` edge or inside the polygon. The models repository's `CLAUDE.md` forbids "asset/pack
manifests until a consuming importer exists" and lists the handoff as copying files by hand; both
lines need the owner's edit there, since the sidecar is a facts file for this importer.

### Contract comparison

The models output contract against [Coordinate Conventions](#coordinate-conventions) and the code:

- **Axes agree.** Models: Blender `Z` up, front `-Y`, exported `+Y` up; the game: `+Y` up, `+Z`
  front. All twelve hand-authored assets use `frontage_forward = [0, 0, 1]`, rotation `0`,
  scale `1`, `pivot_offset = [0, 0, 0]`.
- **Pivot wording agrees, the meaning needs care.** Both say "ground level, centred on the
  footprint". The models pivot is the centre of the `LOD0` plan bounding box with eaves, steps,
  yard fences and ladders included, so it is not the centre of the walls: 0.48 to 3.12 m off along
  the depth in seven of the ten models (the pharmacy and the hall were not checked, the grocery is
  centred) and 0.09 m off sideways in three. Rules below position by
  bounds, never by assuming the origin is the wall centre.
- **Tier bounds differ.** Models guarantees one pivot and one plan centre for all tiers (1 mm),
  not equal extents: the factory's `LOD0` is 28.25 m deep and its `LOD3` 28.00 m. The game imports
  `LOD0` bounds only (`nodes/sim/bridge/assets/mesh_bounds.rs`), which is the larger.
- **LOD bands agree**: 35 / 70 / 120 m in both; triangle ceilings agree (12,000 / 4,000 / 1,500 /
  500, hero 20,000 / 6,000 / 2,500 / 700).
- **Thumbnail differs**: the editor publishes `thumbnail.webp` at 1024 × 768
  (`thumbnail_capture.gd`); the models preview is a 1600 × 1000 PNG from a fixed catalog camera.
- **Blender floor differs, compatibly**: this document names 4.5 LTS "or newer"; models requires
  5.2 or newer.
- **This document's manifest contract is ahead of the code** in three places the draft follows the
  code on: published assets live at `assets/<asset_id>/` (`files::publish`; the share archive
  refuses any other layout, `archive::inventory`), not at the category-first paths of
  [V1 Pack Root And Scanner Rules](#v1-pack-root-and-scanner-rules); `build_asset_toml` writes no
  `asset_class`, `[orientation]` or `[attribution]`; and `[attribution]` is not a parsed table
  *(unverified beyond a search of `assets/asset/`)*.

### Derivation rules

Inputs: the sidecar, the `.glb` files it names, and the role inputs. All rules are pure functions
of those; none reads the clock or an existing asset. The lot cell is 10 m: `ZONE_CELL_M` in
`assets/asset/validation.rs` and `EDITOR_LOT_CELL_M` in `assets/authoring.rs` are both `10.0`,
while a world's own `zone_cell_m` is a `WorldConfig` field (10.0 in every constructor found).
`W = bounds.max.x - bounds.min.x`, `D = bounds.max.z - bounds.min.z`. Start values come from
`authoring::conversion("{}", zone_type, "")`, the preset the editor's New Asset uses.

Evidence is the owner's pack: twelve assets made in the editor from eight of the ten models (the
pharmacy and the hall have none). Lot frame, metres; "back gap" is the distance from the mesh
bounds to the back lot edge; "anchor − door" is the `entrance/main` position minus the main door
mapped through the part position.

| Asset | Model | `W × D` | Lot cells | Part `x`, `z` | Back gap | Anchor − door `(x, z)` |
| --- | --- | --- | --- | --- | --- | --- |
| `house_1` | `rintamamiestalo_balcony` | 10.70 × 14.08 | 2 × 2 | −1.09, −2.96 | 0.00 | +0.04, −0.09 |
| `house_1_level_2` | same | same | 2 × 2 | −0.61, −2.18 | 0.78 | +0.27, −0.76 |
| `house_2` | `rintamamiestalo_gable_entry` | 9.08 × 14.98 | 2 × 2 | −0.33, −2.51 | 0.00 | −1.53, +0.09 |
| `house_2_level_2` | same | same | 2 × 2 | −0.38, −1.86 | 0.65 | −1.48, −0.56 |
| `house_3` | `rintamamiestalo_porch` | 10.70 × 13.68 | 2 × 2 | −0.04, −3.16 | 0.00 | +0.10, −0.36 |
| `house_3_level_2` | same | same | 2 × 2 | −0.13, −2.50 | 0.66 | +0.19, −1.02 |
| `house_4` | `rintamamiestalo_side_entry` | 10.70 × 12.44 | 2 × 2 | −0.26, −3.78 | 0.00 | +0.01, −1.18 |
| `house_4_level_2` | same | same | 2 × 2 | +0.23, −3.07 | 0.71 | −0.41, −0.41 |
| `rowhouse_1` | `rivitalo_two_storey` | 36.78 × 15.13 | 4 × 2 | −0.46, −0.47 | 1.96 | +0.44, +0.81 |
| `rowhouse_2` | `rivitalo_brick_gable` | 31.38 × 15.44 | 4 × 2 | +0.58, −2.28 | 0.00 | +0.13, +0.29 |
| `grocery_store_1` | `lahikauppa_corner` | 35.00 × 21.00 | 4 × 3 | +0.26, +0.94 | 5.44 | −0.19, −2.01 |
| `food_processing_factory_1` | `tehdas_brick_gable` | 42.60 × 28.25 | 5 × 4 | 0, 0 | 5.88 | +0.50, −0.76 |

For the two terraces the door is the dwelling door nearest the anchor (the first on the `+X` side
of the centre in both); for the factory it is the front lobby entrance, not the east porch.

| Rule | Exact rule | What the hand values say |
| --- | --- | --- |
| R1 lot cells | Changed 2026-11-20 by the owner. The role's `lot_cells: [width, depth]` when given, used as is; a lot the part does not fit at its R2 position is refused, naming the size it needs (how a shop with front parking or an apartment block is ordered). Without it, one dwelling (a detached house, whose lot holds a yard): `lot_width_cells = ceil((W + 2 × 3.0 − 0.01) / 10)`, `lot_depth_cells = ceil((D + 4.0 − 0.01) / 10)`, at least 3.0 m free on each side across and 4.0 m in front; anything else: the tight fit `max(1, ceil((W − 0.01) / 10))`, depth likewise from `D`. 0.01 m is the editor's fit tolerance (`_mesh_part_fits_in_lot`) | 23 of 24 dimensions match. The factory is 4 deep where the rule gives 3: one cell of yard added by hand. (The tight fit alone, the rule as first written, matched 22: it also gave `house_2`'s 9.08 m width one cell; this section first claimed 23 for it) |
| R2 mesh part | one part; `name` = the `LOD0` file name; `rotation_degrees = [0, 0, 0]`; `scale = 1`; `pivot_offset = [0, 0, 0]`; `position = [−(min.x + max.x) / 2, 0, −lot_depth_m / 2 − min.z]` (centred across, bounds on the back lot edge); `passages` = the sidecar's optional `passages`, copied unchanged (`PARK-21`) | name, rotation, scale, pivot: 12 of 12 (one mislabelled name, below). `z`: exact for the four level-1 houses and `rowhouse_2`; the level-2 houses stand 0.65–0.78 m forward (they have hedges on all four edges), the rest are free drags. `x`: free drags within ±1.1 m, no pattern; only the untouched factory is centred. See Q3 |
| R3 frontage | `frontage_forward = [0, 0, 1]` | 12 of 12 |
| R4 entrance | `type = "entrance"`, `name = "main"`, `position = part.position + [door.x, 0, door.z]` of the `main` door, `forward = door.facing` | `y = 0`: 12 of 12. Position: within 0.5 m of the door in 3 of 12 (`house_1`, `house_3`, `rowhouse_2`), 0.6–2.0 m off in the rest. Forward: the door's facing where it is cardinal for the front-door assets; hand-turned to 71° for the side door that faces 90° (`house_4`, both levels) and to 43.4° for the 45° corner door (grocery). See Q6 |
| R5 capacity, housing | `household_capacity = dwellings`; `flat_size_m2` = `0.8 × Σ storeys.area_m2 / dwellings`, rounded to the nearest 10, and at most 80 when `dwellings = 1` (decided 2026-11-20: a detached house holds one family-sized household whatever its floor area) | households: 10 of 10 (1, 6, 4). Flat size by hand: 80 for every house and `rowhouse_1`, 100 for `rowhouse_2`. Per dwelling the wall plates give 102 m² (`rowhouse_1`) and 120 m² (`rowhouse_2`), so the rule gives 80 and 100 there; for the houses it gives 110 to 120 with the attic counted, against the hand 80, which equals the 10 × 8 m ground plate alone; the cap for one dwelling gives 80 there, so the rule gives all ten hand values. See Q4 |
| R5 capacity, work | `economy_profile` from the role input, which a workplace role must give; no `worker_capacity`, since the profile supplies the workers (changed 2026-11-21, `TOOLS-38`; first written as `worker_capacity = 1`, the editor preset) | both hand assets carry `worker_capacity = 1` and a hand-picked profile (`grocery_basic`, `food_processor_basic`), whose own capacity is the one the game uses; the hand `1` is unused and the editor drops it on the next export |
| R6 LOD bands | tier `i` of `n`: `distance_min_m` = `[0, 35, 70, 120][i]`, `distance_max_m` = the next tier's minimum, none on the last; more than four tiers is an error | 12 of 12. Runtime selection ignores the bands (`TOOLS-05`) |
| R7 colour schemes | one scheme per variant, sorted by `id`: `id` = variant id, `name` = the id with `_` as spaces and each word capitalised, one override with `part` = the part name, `materials` = the single material name of each tier's `.glb` in order, `albedo` = `colours/<albedo file>`; `default_scheme = default_variant`; `spawn = "random_scheme"`. A tier with other than one material stops the draft | ids, names, default, spawn, materials: 12 of 12. Order: by id in 11; `house_1` lists its default first |
| R8 thumbnail | `thumbnail.webp`, 1024 × 768, WebP quality 0.9: the preview cropped about its centre to `round(height × 4 / 3)` wide, then one Lanczos resize | file name, size and format: 12 of 12; the hand images are editor captures with their own framing. See Q9 |
| R9 the rest | `window_brightness = 3`; `placement_mode = "zoned_private"`; no `asset_set`, tags, icon, `min_zone_*`, hedge, planting, surfaces or site anchors | 12 of 12 for brightness, `asset_set`, tags and `min_zone_*` |

The published default albedo exists twice, once beside the `.glb` (its image `uri`) and once under
`colours/`, as in every hand asset; this follows from the present publish path and is not changed
here.

### Draft command

Route: Godot headless, with a thin script and one new Rust static call. `publish_document` and
the bounds importer are Godot-side (`Json`, `Image`, `ProjectSettings`, `GltfDocument`), and the
crate has no binary target, so a plain Rust executable would have to copy the publish body
instead of reusing it.

```bash
tools/model_draft.py --sidecar <path>/export/<name>.model.json --role <role.json> --mods <mods dir> [--write | --check]
    [--source-commit <hash>] [--report <report.json>] [--godot <binary>] [--profile-root <dir>] [--keep-profile]
```

As built, the command prints a text summary and `--report` writes the full JSON report. The
summary's first line is `<pack_id>:<asset_id>: <status>` for every outcome, refusals included;
a refusal the launcher makes before Godot runs is printed as `model_draft: <pack_id>:<asset_id>:
refused: <reason>`, a missing id read as `(no pack_id)` or `(no asset_id)`. A draft's summary
states the lot cells, the part position, the entrance's position and `forward`, the capacities
(households and flat size, or the `economy_profile` that supplies the workers), the free space on each side, and
the acceptance failures and warnings; an existing asset's summary lists its stale lines, then its
information lines marked `info:`. Exit status: 0 drafted (and written), or an existing asset with
no stale line (information lines do not count); 1 refused, failed the acceptance check, or not
run; 2 an existing asset with stale lines.

**Vehicle mode (`TOOLS-41`, 2026-11-22).** A version 2, 3 (with doors, `TOOLS-43`) or 5
(a wheel loader's, `TOOLS-72`) sidecar with `"kind": "vehicle"` is
drafted as a `[vehicle]` asset instead, with the same flags, steps (the copy first, `--write`
into the real pack, never over an existing asset), ledger, exit statuses and `--check`. Its role
file gives `pack_id`, `asset_id`, `vehicle_class`, `vehicle_family` and `seats`, and optionally
`display_name`, `spawn_weight`, `paints` (sRGB `colour` and `weight` each) and `towed`. The summary's
draft line reads `vehicle: <body class> [length, width, height] m; tiers [triangles] from [tier
starts] m; <n> wheels, <n> lenses; variants [...]`; a rerun on an existing vehicle reports the
role values and the published tiers and maps that no longer match. The reader, the asset it
writes and the load check are specified in
[`vehicles.md`](vehicles.md#as-built-pack-assets-drafts-and-the-bundled-pack-tools-41-tools-42);
the bundled pack's roles are `tools/vehicle_roles/`, imported with
`tools/vehicle_roles/import.sh <models checkout> <commit> --write`.

Added 2026-11-21 (`TOOLS-39`), after the first real draft:

- **Dry run or written.** Without `--write` the first line reads `<pack_id>:<asset_id>: drafted
  (dry run: nothing written)` and the last line names where `--write` would publish (the asset
  folder and the ledger in the real pack), or says that it would publish nothing while the
  acceptance check fails; with `--write` the last line reads `written: <asset folder>; ledger
  <file>`. The JSON report carries `dry_run` (true without `--write`), `would_write` (`asset`,
  `ledger`: a passed dry run's target, never written) and `written` (the same paths, only when the
  real pack was written). `copy` names the throwaway copy the draft was checked in; since the
  profile is deleted after the run, the launcher keeps only `copy.passed` and `copy.kept: false`
  (the paths too with `--keep-profile`), rather than turning the deleted copy's paths into the
  real pack's, which a dry run never wrote.
- **Doors in the lot frame.** The summary lists every sidecar door with its kind, id, `(main)`,
  position (`y` the threshold height), facing and width × height, placed through the drafted
  part (a draft) or through the asset's present part (an existing asset or `--check`), so the
  author lays the entrance, the bays and the walks without working the transform out by hand. The
  JSON report's `doors` carries the same list. A [version 4](buildings.md#doors) door adds its
  floor, placed through the same part (`floor_y_m`), and its `storey` (`none` for `null`).
- **`--check`** runs, on the existing asset as it is in the pack (a copy of it, as every run),
  the stale report and the acceptance check, and writes nothing: after finishing an asset in the
  editor it confirms, for example, that the workplace parking warning has cleared. Its status is
  `checked`; exit status 1 when the check fails, else 2 with a stale line, else 0. An asset that
  does not exist is refused ("nothing to check"); `--check` and `--write` exclude each other.
- **`--source-commit <hash>`**: the models commit the files were copied from, when it is not the
  one in the sidecar's `source.commit` (which records the commit of the build scripts, while an
  author may copy the files from a later commit that holds the same files). Checked as 7 to 40
  hexadecimal digits and stored as given in the ledger entry's `source_commit`; a draft's summary
  names both. A rerun on an existing asset that names another commit than the ledger's (or one
  when the ledger has none) gets an information line (`source`, `source_commit`).
- **The pack copy leaves out `.git`.** The launcher's copy of the pack (`copy_pack`) and
  `tools/godot_isolated.py --mods` leave out a `.git` entry, file or folder, at the packs folder
  and at each pack's root (`without_git`): the owner's pack keeps its git data outside the folder
  behind a `.git` pointer file (Q1), and a copy holding the pointer would let a git command in the
  copy act on the real repository. The scanner registers only `asset.toml` files and the export
  lists such an entry as excluded, so neither needs it. A `.git` deeper inside a pack is its
  content and is copied as it is.
- The refusal of a workplace role without a profile reads "an industrial role" or "a commercial
  role".

- `tools/model_draft.py` (new) creates an isolated profile with `tools/godot_isolated.py`
  (`create`, `isolated_env`) and runs
  `godot --headless --path {project} --script res://scripts/editors/asset_editor/model_draft.gd -- …`.
  The script only passes arguments to `AssetAuthoringFiles.draft_from_model(request) -> Dictionary`
  (new) and prints its report. All rules live in Rust (`assets/authoring/`).
- Godot itself always runs in the throwaway profile, so the player's logs, settings and pack
  selection are never touched. The script is outside `res://tests/` and
  `res://scripts/benchmarks/`, so the profile guard (`debug/profile_guard.rs`) does not apply to
  it; isolation comes from the launcher.
- `--mods` is required and has no default. Without `--write` the command works on a copy of
  `<mods>/<pack_id>` inside the profile, runs the acceptance check there and writes nothing
  outside the profile and `$ARTIFACTS`. With `--write` it first does exactly that, and only when
  the check passes publishes once more into `<mods>/<pack_id>`. Every path inside the profile's
  copy of the pack is reported as the same path in `--mods`, in messages and in the JSON report,
  since the profile is deleted after the run, except the report's `copy.asset` and `copy.ledger`:
  they named the deleted copy and are left out (kept, naming the kept copy, with `--keep-profile`);
  a dry run's `would_write` names where `--write` would publish (changed 2026-11-21, `TOOLS-39`:
  before, the copy's paths were reported as the real pack's after a dry run). This is the one sanctioned write
  into the owner's real `user://mods/`; no test and no gate points `--mods` at the player's packs
  (the gate's end-to-end test passes `--write` against a temporary packs folder). As built, the
  copy, its check and the real publish are one `draft_from_model` call: the launcher copies the
  pack and passes both folders, and Rust publishes into the real one only after the copy passed;
  the acceptance check then runs once more, read-only, on the real pack. The draft path takes
  native paths as given and does not resolve them through `ProjectSettings.globalize_path`.
- Role inputs (`role.json`, later an entry of the wanted list): `asset_id`, `zone_type`,
  `density`; `pack_id`, `level` and `display_name` with defaults; optional `economy_profile`
  (required for a commercial or industrial role, 2026-11-20), `asset_set`, `lot_cells` (R1).
  Defaults (2026-11-20): `level` is 1; `display_name`, when absent or blank, is made from the
  last `.`-separated segment of `asset_id`: a trailing `_level_` followed by one or more digits
  (and preceded by at least one character) is dropped, as the owner names both levels of a house
  alike, then `_` is read as spaces and each word's first letter capitalised (R7's scheme name
  rule): `building.residential.house_1` and `building.residential.house_1_level_2` both give
  "House 1", while `level_2` alone or `house_level_two` keep every word; `pack_id`, when absent, is the only pack in `--mods` (a folder holding
  `pack.toml` that is neither a link nor a dot-name), and the role is refused when `--mods` holds
  none or several. A pack id is the pack's folder name: lowercase letters, digits and hyphens, not
  starting or ending with a hyphen; a refusal says so. The
  owner's ids and names are role names (`building.residential.house_3`, "House 3"), not model
  names, and one model serves several assets (each house is published at level 1 and level 2),
  so neither can be derived from the sidecar.
- Preconditions, each a refusal with nothing written: sidecar schema and version; every listed
  hash matches its file; `source.dirty` is `false`; the sidecar's `hero` is `false` (a hero or
  service building, such as the hall, must not slip through under a zoned role; Q12); the model
  has a main entrance door, since every role is zoned and a zoned building needs one (R4); a
  residential role's model lists at least one storey (R5); the pack exists
  (`files::pack_directory`); role values pass `validated_tomls`; a workplace role names an `economy_profile` (without one it
  never spawns); an ordered `lot_cells` holds the model.
- Write: the command builds the same document the editor does (`params`, `sources`,
  `colour_sources`, `thumbnail_source`) and calls the publish path, which validates
  (`validated_tomls`, `colours::canonical_names`, texture decoding) and stages and swaps the
  folder `assets/<asset_id>/`. It never creates a pack and never edits `pack.toml` or
  `checksums.sha256`.
- **No overwrite.** `files::publish` replaces an existing asset folder by design, so the command
  checks first: when `assets/<asset_id>` exists in the target pack (file, folder or link) it
  publishes nothing and produces the stale-geometry report instead. The check and the publish run
  in one Rust call. There is no force flag.
- Ledger: beside the publish, the command copies the sidecar and the role inputs to
  `<pack>/model_sources/<asset_id>.json`. The scanner ignores it (it registers `asset.toml` files
  only), the share archive leaves it out (it lists it as excluded), and an editor republish cannot
  drop it, because publication replaces only `assets/<asset_id>/`. See Q8. As built, the entry is
  `{"sidecar": <the sidecar as read>, "role": <the role with its defaults filled in>}`, read back
  by the same strict
  sidecar reader; it is written after the publish, so a failed ledger write is reported with the
  asset already published. With `--source-commit` the entry also holds `"source_commit"`, as given
  (`TOOLS-39`).

Stale-geometry report (existing `asset_id`; read-only; JSON plus a text summary). Its lines are
stale lines (the JSON `stale` list; any one gives exit status 2) or information lines (the JSON
`info` list; they never change the exit status):

1. Files: each published tier and texture whose SHA-256 differs from the sidecar's file of the
   same name, and names present on one side only.
2. Facts, when a ledger entry exists: every sidecar field that differs from the ledger copy
   (bounds, footprint, storeys, dwellings, each door by `id`, variants, passages). The footprint
   is compared as an outline, as in item 7. A door's `floor_y_m` and `storey`
   ([version 4](buildings.md#doors)) are compared only when both sidecars state them: a model
   rebuilt to version 4 against a version 1 ledger copy compares its doors as before and gets one
   information line naming the two versions (field `ledger`), never a stale line for the new keys.
3. Lot fit: whether the new `LOD0` bounds, through the asset's present part transform, stay
   inside its lot (the editor's rule, tolerance 0.01 m).
4. Entrance: the distance in plan between `entrance/main` and the new `main` door through the
   present part transform, and the angle between the anchor's `forward` and the door's `facing`;
   reported above 0.5 m or 15°. With a ledger entry the door's own move is reported from 0.05 m.
   A sidecar without a main door gives nothing to compare: one information line says so
   (amended 2026-11-21); a main door the model lost since the draft is a facts line (item 2).
5. Schemes: variant ids without a scheme and schemes without a variant.
6. Capacity: `household_capacity` against `dwellings`.
7. Site layout: each site surface, planting area and parking, driveway or loading rectangle that
   shares more than 0.01 m² with the `footprint` polygon placed through the present part
   (decided 2026-11-20). An item that only touches the footprint, such as a walk whose edge lies
   on the front wall, shares no area and is not reported. A site surface that holds the whole
   footprint (all but 0.01 m² of it) is a pad laid under the building and is not reported. Any
   other overlap is an information line naming the shared area and the footprint's area, unless
   the asset has a ledger entry whose sidecar `footprint` differs from the new sidecar's: then it
   is a stale line that says the footprint changed since the asset was drafted. "Changed" compares
   the two `footprint` outlines in the model's own frame, independently of the start point
   (decided 2026-11-20): they are the same when one point list is a rotation of the other, points
   compared exactly, winding kept (the writer always winds positively but may start anywhere). A
   moved, added or dropped point is a change; a hand move of the part in the editor is none.
8. Role (information only): each of `level`, `zone_type`, `density`, `lot_cells` (only when the
   role gives it), `asset_set` and `economy_profile` that differs between the role inputs (with
   their defaults) and the asset's manifest, so a mistyped asset id that hits a real asset is
   noticed.
9. Passages (`PARK-21`): a sidecar without `passages` says nothing about lanes, and the report
   leaves the part's passages as authored (an information line). With `passages` (an empty array
   included) the asset is stale for a passage the part lacks, one the model lacks, or one whose
   fields differ by 1 mm or more; against the ledger copy, "passages changed since the asset was
   drafted" (item 2).

The report names the editor field each line concerns and changes nothing. The owner updates the
asset in the editor (relinking the model files, then the affected fields). As built, files are
matched by base name, so the default albedo published beside the `.glb` and under `colours/` is
compared twice; the thumbnail and `attribution/` are no model files and are skipped. The part the
report places the model through is the one whose `LOD0` file is the sidecar's, else the first.

### Acceptance check

Run on the pack copy in the isolated profile, on every draft and on demand for a whole pack.
Existing validation is reused wherever it exists; "new" marks what must be written.

| Assertion | Source |
| --- | --- |
| The pack scans with no warning naming it | `scan_pack_dir` |
| The pack is exportable: every `asset.toml` at `assets/<asset_id>/`, folder name equal to the id, every referenced file present, no link, no names differing only by case; no file of the new asset is listed as excluded | `archive::inventory` (`inspect_pack`) |
| The manifest validates: one `entrance/main`, anchors and polygons inside the lot, LOD order | `AssetManifest::validate` |
| The LOD chain starts at 0 and is contiguous; a zoned building has four tiers | `authoring::lod_chain_error`; tier count new |
| Each part's bounds import, and the part fits its lot | `import_building_bounds`; the fit rule is new in Rust, moved from `_mesh_part_fits_in_lot` so the editor and the check share it (`CODE-36`) |
| Every scheme texture decodes and every scheme names a material each tier has | `colour_dependencies`, `BuildingAppearance::validate`, `colour_material_error` |
| A level-1 asset is a spawn candidate of its zoning profile, and so is a home of level 2 or 3 while families wait for one (`ECON-52`); a higher level has a level below it with the same zone, density and lot cells | `stocked_zone_profiles` (the allocator's filter); the level rule is new, from the registry's upgrade rule |
| Door sanity, from the ledger sidecar: every `entrance` and `service` door's `height_m` in 2.0–2.6, `width_m` in 0.7–6.0, threshold `y` in 0–1.5 (`vehicle`, `balcony` and `store` doors are not sized: amended 2026-11-20); `entrance/main` within 0.5 m of the `main` door in plan, and a ledger sidecar without a main door fails, since the draft refuses one | new |
| Triangles per tier within the ceilings of [Tiers](buildings.md#tiers), from each `.glb` index count | new; a warning, since the models validator owns this gate |
| A workplace (an `economy_profile`, or an older asset's `worker_capacity`) has a parking anchor | new; a warning: a draft has none until the owner adds them (Q3) |

As built (`model_draft/acceptance.rs`): the fit rule is Rust's (`geometry::fits_lot` over
`MeshPart::plan_bounds`, the editor's rule and 0.01 m), but the editor's `_mesh_part_fits_in_lot`
does not call it yet, so `CODE-36` stays open for that. The registry the level rule reads is the
packs folder the check runs in, which for the copy holds only the role's pack: a higher level
whose level below lives in another pack fails on the copy. The spawn filter rejects a workplace
whose `economy_profile` does not bind to a runtime profile; a role without one is refused before
the draft (decided 2026-11-20), so the check catches only a profile that does not bind. Failures
block `--write`;
warnings do not. The on-demand check of a whole pack is not built.

Stills, for the owner's review, to `$ARTIFACTS`: the `LOD0` three-quarter view in the default
scheme, a top-down lot plan (lot rectangle, bounds, footprint, doors, entrance anchor), and one
frame per tier at its band's near distance. They need a rendered run (gamescope headless, as the
other rendered tools); whether the asset editor's preview can be driven for them without changes
is *(unverified)*. Not built yet.

### Hand-authored fields

A draft leaves these to the owner in the editor, and no rerun of the pipeline ever writes them:
site surfaces; yard hedge and planting; driveway, parking and loading anchors; `economy_profile`
when the role did not give one; `asset_set`, tags and icon; `window_brightness`; the scheme
spawn policy and display names; extra lot cells (back yard, `TOOLS-12`) and the final part
position; `flat_size_m2` and capacities, as corrections of the derived values; the entrance anchor,
as a correction; a recaptured thumbnail.

### Findings in the hand-authored pack

Recorded, not fixed. The pipeline's report or check would have named each:

- `rowhouse_1`'s mesh part is named `rivitalo_brick_gable_lod0.glb` while its files are
  `rivitalo_two_storey_*` (the schemes' `part` matches the name, so it works).
- The four level-2 houses moved the mesh 0.65–0.9 m and kept the level-1 site surface; two of
  them (`house_2_level_2`, `house_3_level_2`) also kept the level-1 entrance anchor, now 1.0–1.6 m
  from the door.
- `house_2`'s entrance anchor stands 1.53 m beside the centred gable door, in front of a window.
- `house_4`'s entrance anchor stands in the corner between porch and front wall, 1.18 m from the
  side door.
- `grocery_store_1`'s entrance anchor is 2.0 m behind the corner door's wall plane.
- All eight textures of `food_processing_factory_1` and the four non-default albedos of
  `rowhouse_1` differ by SHA-256 from the models repository's export at `9c93f65`; every `.glb`
  in the pack is identical to it. Which side is newer is not known.
- `checksums.sha256` lists none of the four level-2 assets, so pack verification reports their
  files as extra.
- `rowhouse_2` carries `flat_size_m2 = 100`; R5 gives its model 90 m². Accepted by the owner
  (2026-11-20): R5 stands, and the hand value stays in the existing asset, which a draft never
  overwrites.

### Open questions

Each with the recommendation first.

- **Q1 Versioning the local pack.** Decided 2026-11-20: a git repository whose data lives outside the
  profile (`git init --separate-git-dir`), leaving one `.git` pointer file in the pack folder.
  Found: the scanner skips dot-names only among the folders of `user://mods/` itself;
  `collect_assets` walks every folder inside a pack, a `.git` directory included, and registers
  only files named `asset.toml` (git stores none unless a ref is named so). The zip export's
  `walk` also enters `.git`: its files are never archived but all appear in the export dialog's
  excluded list, and a link or a non-UTF-8 name there would refuse the export. Importing a newer
  archive of the pack moves the installed folder to Trash, a `.git` directory with it; a pointer
  file loses nothing. Rejected: a plain `.git` directory in the pack plus a rule that
  `collect_assets` and `archive::walk` skip dot-names; and no repository, with backups only.
- **Q2 Hand-authored fields.** Recommended: the list above. Alternative: derive a default front
  walk (a strip from the main door to the front lot edge): every hand asset has exactly one
  surface, asphalt, reaching the front lot edge.
- **Q3 Part position.** Decided 2026-11-20: R2 (centred across, back-flush) is a starting
  position only, valid on every lot, and the final position is hand-authored: it depends on the
  parking, driveway, loading and hedge the owner adds in the editor. The draft's report states the
  free space on each side of the lot. A workplace draft with no parking anchor passes the
  acceptance check with a warning. Deferred, until commercial and industrial models are made
  in number: a site layout role input (parking side and bay count) that places the building,
  adds lot cells and drafts the parking anchors and surface.
- **Q4 `flat_size_m2`.** Decided 2026-11-20: R5's 0.8 × wall-plate area per dwelling, rounded
  to 10, capped at 80 for a building of one dwelling. Uncapped, a 140 to 150 m² house would admit
  a household of four or five adults. Rejected: no cap, and a fixed 80 for every home.
- **Q5 Lot slack.** Decided 2026-11-20: a detached house's default lot keeps a yard of at least
  3.0 m each side and 4.0 m in front (R1; the owner's starting values, judged against four houses
  of similar size); every other building takes the tight fit unless its role orders `lot_cells`;
  the report states the slack on each side. The stale report never reports a hand lot larger than
  the default: a lot is stale only when the part no longer fits the asset's own lot (as built from
  the start). Rejected: no minimum yard for any building.
- **Q6 Entrance point.** Decided 2026-11-20: R4, the door on its wall plane at `y = 0`, and
  0.5 m / 15° as the report's tolerance; nine of the twelve hand anchors are then reported once.
  Rejected: the foot of the entrance steps, which needs one more sidecar fact per door.
- **Q7 Main door.** Decided 2026-11-20 (amendment): the builder tags it, and only the builder;
  a sidecar without a tagged main door of kind `entrance` is refused. Amended 2026-11-21 by the
  owner: a file may tag none (a chimney); the refusal moved from the reader to the zoned draft. Rejected: a fallback rule
  (the door nearest the centre, `+X` on a tie), and the game picking the door nearest the lot's
  front edge centre.
- **Q8 Ledger.** Recommended: `<pack>/model_sources/<asset_id>.json`, no schema change.
  Alternative: a provenance table in `asset.toml`, which needs `ExportParams` and the manifest
  extended (both reject unknown fields) so an editor republish keeps it. Files inside the asset
  folder are no option: publication drops what the manifest does not reference, and a library
  asset reopened through `load_manifest` sets no `supporting_sources`, so even `attribution/`
  files appear not to survive a republish (read in `authoring_session.gd`, not run).
- **Q9 Thumbnail.** Recommended: R8 from the models preview, replaced by an editor capture when
  the owner wants the pack's framing. Alternative: capture it in the rendered stills run.
- **Q10 Existing assets.** Decided 2026-11-20: write ledger entries for the twelve assets once
  (a read-only backfill that touches no `assets/` folder), then fix the findings as reviewed
  commits in the pack's repository (Q1), with door positions taken from the sidecars, not from
  hand calculation. Rejected: leave them outside the pipeline.
- **Q11 Models contract.** Recommended: amend the models repository's manifest ban and handoff
  text for the sidecar, add `write_facts` and the validator check, tag the ten buildings.
  Alternative: none; the pipeline needs the sidecar.
- **Q12 Explicit buildings.** Decided 2026-11-20: zoned buildings only in the first version; the
  hall waits. Deferred: `placement_mode = "explicit"` with a `service_class` role input.

### As built

Branch `model-draft`, 2026-11-20. Where each piece lives:

| Piece | Code |
| --- | --- |
| Sidecar and role readers, ledger | `rust/sim/src/assets/authoring/model_draft/sidecar.rs` |
| R1-R9, free space | `rust/sim/src/assets/authoring/model_draft/rules.rs` |
| Draft document, no-overwrite check | `rust/sim/src/assets/authoring/model_draft.rs` (`read_inputs`, `derive`, `existing`) |
| Stale-geometry report | `rust/sim/src/assets/authoring/model_draft/report.rs` |
| Acceptance check | `rust/sim/src/assets/authoring/model_draft/acceptance.rs` |
| The one Rust call: copy, publish, ledger, check, real write | `rust/game/src/nodes/asset_files/model_draft.rs`, `AssetAuthoringFiles.draft_from_model` |
| Publication, shared with the editor | `publish_state` in `rust/game/src/nodes/asset_files.rs`, which `publish_document` now calls |
| Thumbnail (R8) and bounds import | `write_thumbnail` in `asset_files.rs`; `import_asset_bounds` in `nodes/sim/bridge/assets.rs` |
| Command and script | `tools/model_draft.py`, `godot/scripts/editors/asset_editor/model_draft.gd` |
| Tests | the modules' unit tests (worked-example fixture, flow without Godot); `tools/test_model_draft.py` (launcher; `GodotDraftTests` end to end in the gate's Godot chain) |

Details the design left open, as built:

- The reader also refuses: `bounds.min.y` more than 1 mm from 0, a footprint that is not a simple
  polygon with positive area, storeys not listed lowest first, tier files that are not `.glb`,
  a `source.commit` that is not 40 lowercase hex digits, any listed file outside the export folder
  but the preview (`../` steps then names). Schema and version are read before the fields.
- Sidecar version 4 (branch `buildings-doc`, 2026-11-23): the reader takes building versions 1
  and 4 (`sidecar::VERSIONS`) and checks each door's `floor_y_m` and `storey` on the raw document
  before the typed read (`check_door_floors`), so every refusal names its door; `Door` carries
  them as `floor_y_m: Option<f64>` and `storey: Option<Option<usize>>` (`None` in version 1,
  `Some(None)` for `null`). The draft document is unchanged (no asset field holds a door); the
  ledger keeps the sidecar as read, the report's door list shows the two values, and the stale
  report compares them only between two version 4 sidecars (`report::same_door`). Rules in
  [`buildings.md`](buildings.md#versions).
- The role is strict too: unknown keys, a zone type other than residential, commercial or
  industrial (Q12), level 0, an `economy_profile` on a residential role, a workplace role without
  one, and a `lot_cells` entry of 0 are refusals. A workplace's `dwellings` set no household
  capacity. The launcher fills in a missing `pack_id`; the Rust reader fills in `level` and
  `display_name`.
- The level rule's failure names exactly what `AssetRegistry::prev_level` looks for: with an
  `asset_set`, the set's asset one level below, whatever its zone, density or lot; without one, a
  zoned asset one level below without an `asset_set`, of the same zone, density and lot cells.
- The site layout check measures shared area with the crate's polygon overlay (`i_overlay`,
  `geometry::intersection_area`), which replaced a touch-inclusive overlap test that only the
  report used. Whether the footprint changed since the draft is `report::same_outline`, which
  both the facts line and the site layout check use. The default display name is
  `sidecar::default_display_name`.
- A model without a main door or storeys (amended 2026-11-21, branch `sidecar-no-main`): the
  reader takes `doors: []`, `storeys: []` and doors none of which is `main`; `Facts::main_door`
  is an `Option`. `read_inputs` refuses a model without a main entrance ("`<name>` has no main
  entrance door: a zoned building needs one") and a residential role's model without storeys
  ("`<name>` lists no storeys: a residential building needs them for its flat size (R5)") after
  the role is read and before any file is hashed; R4 (`rules::params`) and the acceptance check
  refuse a missing main door with the same message rather than assuming one. Checked against the
  nineteen sidecars in the `metrum_models` tree at 9aa0427, seventeen committed and two not yet
  (`voimalan_konttori_brick` and the chimney `savupiippu_brick_round`), read only, 2026-11-21:
  the eighteen with a main door read, verify and derive exactly as before (identical rule output
  before and after the change); the chimney (`doors: []`, `storeys: []`) now reads and verifies,
  and a draft of it is refused for its missing main entrance.
- R2 writes `0`, never `-0`, for a centred model. R5 rounds halves away from zero, and a
  residential draft whose flat rounds to 0 is refused. R8 crops a preview narrower than 4:3 in
  height instead.
- Checked against the ten real sidecars at `metrum_models` b9758ed (read only, 2026-11-20): all
  ten parse with door kinds, their hashes match, every tier has one material, four tiers each,
  and no entrance or service door fails the door sanity bounds. The rules give:

  | Model | Lot | Part `z` | Entrance `(x, z)` | Households, flat | Free front / sides |
  | --- | --- | --- | --- | --- | --- |
  | `lahikauppa_corner` | 4 × 3 | −4.50 | 13.75, 2.25 (45°) | — | 9.00 / 2.50 |
  | `liikekeskus_pharmacy` | 3 × 2 | −0.76 | −3.40, 7.24 | — | 1.52 / 2.10 |
  | `tehdas_brick_gable` | 5 × 3 | −0.875 | 6.50, 8.125 | — | 1.75 / 3.70 |
  | `rintamamiestalo_balcony` | 2 × 2 | −2.96 | −1.30, 2.34 | 1, 80 | 5.92 / 4.65 |
  | `rintamamiestalo_gable_entry` | 2 × 2 | −2.51 | 0.09, 1.74 | 1, 80 | 5.02 / 5.46 |
  | `rintamamiestalo_porch` | 2 × 2 | −3.16 | −1.20, 1.94 | 1, 80 | 6.32 / 4.65 |
  | `rintamamiestalo_side_entry` | 2 × 2 | −3.78 | −2.60, 0.94 (+X) | 1, 80 | 7.56 / 4.65 |
  | `rivitalo_brick_gable` | 4 × 2 | −2.28 | 3.84, 4.84 | 4, 90 | 4.56 / 4.31 |
  | `rivitalo_two_storey` | 4 × 2 | −2.4375 | 3.39, 3.075 | 6, 80 | 4.875 / 1.61 |
  | `brick_clocktower_hall` | 5 × 3 | −0.825 | 0.00, 12.15 | — | 1.65 / 0.15 |

  Every part is centred (`x = 0`) with no back gap. The hall parses but is an explicit building:
  the role reader refuses it (Q12), and the three workplaces need an `economy_profile` in their
  role. The four houses take the house yard (R1, 2026-11-20) and come out 2 × 2 like the hand
  assets; the rest take the tight fit. R5 gives `rivitalo_brick_gable` (`rowhouse_2`, 472.72 m²
  over 4 dwellings) 90 m², not the 100 m² the illustrative 120 m² plates gave: accepted by the
  owner (see the findings).

## Implementation Plan

### Phase 0: Schema, Scanner, And Registry

- Lock the v1 `pack.toml` / `asset.toml` schema, scanner rules, and `asset_id` grammar in both Rust and the editor UI.
- Add a pack registry and enable-disable list.
- Add runtime loading that reads manifests, not hardcoded directory assumptions.
- Redesign zoning storage so plot size is bounded by painted area, not by a fixed global `ZONING_DEPTH`.

### Phase 1: Building Importer

- Create the separate editor scene/executable.
- Support `.glb` import, thumbnail generation, metadata editing, variable lot-size authoring, lot-size validation, and pack saving.
- Hook building metadata into the existing variant and footprint systems.
- Replace fixed-depth zoning assumptions in storage, obstruction passes, rendering, and spawning so authored lot dimensions and runtime lot dimensions agree.
- Fix stale runtime `3x3` assumptions and building scale handling so authored lot dimensions and rendered dimensions agree.

### Phase 2: Prop And Vehicle Importer

- Add explicit prop placement authoring using the v1 `snap_mode` and `terrain_behavior` contract.
- Add vehicle-class templates and lane-scale preview scenes.
- Support static meshes, color variants, thumbnails, pack membership, and import-time vehicle orientation normalization.

### Phase 3: Character Source Bake Pipeline

- Add character source import and clip preview.
- Add self-contained offline baking to the current runtime format:
  - VAT outputs from source clips
- Export baked runtime outputs into the runtime pack only.
- Leave room for a future optional far-distance crowd tier:
  - SDF billboard descriptor
- Keep the shipped runtime asset free of skeleton cost.

### Later

- Add in-game content-manager polish, compatibility metadata, redirect handling, workspace support, manifest caches, cross-pack library resources, and signing if/when the moddable ecosystem needs them.
- Define road assets as lane/topology/material templates, not as ordinary imported meshes.

## Implementation Summary

### Task-oriented building authoring — TOOLS-06

Implemented. This replaces the all-fields importer workflow while retaining the existing mesh loader,
screen-size LOD policy and staged package publisher. The shipped contract is:

- With no document open, a welcome screen offers New asset and Browse asset library; File retains Open Draft.
  There is no dummy building, visible lot, inspector, validation count or automatic modal;
  document-only menu actions are disabled. Cancelling creation/open leaves the welcome state intact.
- New asset asks for Residential, Commercial, Industrial, Resource extractor, Farm, Placed industry,
  Service/utility (with subtype), or Other explicitly placed building, then name, destination
  pack and optional model. These are presets of existing Rust contracts, not runtime categories.
  Unsupported asset classes and unimplemented simulation options are not offered.
- Freely navigable **Overview / Model / Site / Gameplay / Validate & export** tasks.
  Overview owns identity, type, pack, thumbnail and completion. Model owns parts, transforms,
  and LOD inspection. Site owns footprint, frontage, entrances, access and surfaces.
  Gameplay displays only applicable fields; Advanced contains uncommon but relevant fields only.
- New/opened assets start in Model; Overview is an explicitly selected metadata task. Empty Model
  invites import rather than showing an empty parts list. Selection-only removal/framing actions
  and Clear comparison are hidden until applicable. Selected parts expose the LOD list and next-tier
  add/selected-tier replacement controls immediately, with Placement collapsed
  below. Pack management uses a dialog.
- Direct all-object selection opens the corresponding settings; optional filters are never tied
  to inspector tasks. Cached triangle-accurate mesh picking, clickable site labels, screen-sized
  handles, hover feedback, Alt+click cycling and cancellable thresholded gestures replace ground
  footprint picking. Visible anchor guides win over underlying yards; yard previews honor authored height.
- The viewport takes remaining space around a resizable, collapsible inspector: 420 logical UI
  pixels by default, bounded to 340–600 and available viewport space (normally at most 45% of
  the right split). Library and diagnostics open on demand. The window minimum is 960×640 logical
  pixels; UI scaling also scales that minimum. Existing text padding and font sizes are retained.
- `workspace_layout.gd` owns event-driven pane sizing, separate from document/session logic.
  It waits for container sorting and normalizes visually clamped divider offsets before resizing.
  Saved widths are bounded; transient startup/hidden-pane measurements never overwrite preferences.
  Intentional inspector width/collapse survive reopening and temporary window constraints.
  **View → Reset layout** restores defaults, expands the inspector and closes library/diagnostics.
- Residential never exposes mining/farm/service/employment controls. Rust filters profiles by
  executable behavior, resource and utility compatibility. Profile staffing is derived/read-only,
  including explicit-work-area staffing density; authors cannot edit a competing worker value.
  Commercial and industrial require a profile and never show a worker field; only an explicit
  building without a profile authors `worker_capacity` (shown in the game, not hired). The Rust
  descriptor's `workers` line states the number and its source (`TOOLS-38`).
- Widget-independent documents, saveable incomplete drafts, open/save/save-as, bounded grouped
  undo/redo (including geometry and type changes), and unsaved-change guards for document replacement,
  leaving the editor and closing the window. A successful runtime export establishes the clean
  revision, so New/Open/Close do not request a draft save until further edits. Undo/redo compares
  against that revision; rejected exports leave changes unsaved. Export remains separate from
  draft save and never writes or changes the associated draft path.
- Inline validation has field/task destinations, including a missing main entrance. Export uses
  the same Rust validation as preflight and remains staged/rollback-safe. Toolbar/File Export asset
  opens the destination/validation review and expands a collapsed inspector; publishing still requires
  the review's explicit export action. Draft commands remain secondary File actions with existing shortcuts.
- Type conversion previews every changed field and requires confirmation. Loading or hiding fields
  never clears authored data. Unsupported/unresolved metadata remains in drafts and must be surfaced
  for explicit resolution rather than silently normalized on export. Preview-only state stays out
  of asset documents. Existing thumbnails, complete LOD chains and precise transforms survive.

`assets/authoring.rs` and `AssetAuthoringPolicy` supply a single cached inspection for
capabilities and addressed diagnostics, plus explicit conversion previews. Rust
`assets/authoring/document.rs` owns savepoints and 100-command history through
`AssetAuthoringDocument`; immutable revisions are shared, with typed deep copies only at the
Godot boundary. Undo/redo and transaction setup are O(1). `assets/authoring/files.rs` and
`AssetAuthoringFiles` own versioned, object-disabled drafts, pack creation, dependency discovery,
staging, publication and source-asset removal. Snapshot work is O(document size) per authoring command, not per frame; capability
queries are O(P log P + P log R + ports) for P profiles and R resources, independent of city size.
`authoring_session.gd` coordinates dialogs and Rust commands; `document_adapter.gd` projects geometry without
repairing it, and `task_panels.gd` builds the task-specific views. Metadata-only edits do not reload
models or rebuild preview geometry. Pointer motion updates preview state; release records one
command. The idle camera/LOD check is O(1); changed camera/geometry LOD work is O(document parts).
Missing LOD0 sources reserve their part index and can be explicitly relinked without changing
placement. Invalid hidden profile/capacity/classification bindings have review-and-confirm
corrections; unknown fields remain in drafts and block unsupported runtime export.

Precommit audit (2026-09-20): mesh/access lists use the actual multi-selection signal; plain
clicks clear unrelated selections and Ctrl+click preserves/toggles the selected group. Added real
list-click regressions. LOD edits retain unknown per-tier metadata and omitted fields; relinking
initializes absent source lists reversibly. Incomplete yards and malformed numeric/vector draft
values render safe display defaults without changing the document. Publication preserves dormant
anchor dimensions and rejects unknown placement modes, orphaned area metadata and profiles
inapplicable to the asset type. The unused direct-write SimulationNode exporter is removed:
runtime publication has one staged file-service implementation.

Fresh audit verification: `cargo test` passes **1,833 tests (63 ignored)**; `cargo check --benches`,
`cargo doc --no-deps`, release build, formatting and shell/diff checks pass without warnings. All
six asset-editor headless suites pass using the isolated project created by `run.sh --test`.
Adjacent machinery, camera-save/load, selection-gesture, UI-settings, day-cycle and building-asset
reload suites pass. Four X11 / Forward+ rendered suites (selection, layout, workspace and preview)
exit successfully; inspected captures cover task spacing and direct access-point selection. Deployed
release library SHA-256: `5a5ddeb006068a5818dbf23394922352a29008e1457543693ce14918aab6a852`.

Two sequential unprofiled release-extension runs use Godot 4.7.2, four Rayon workers and separate
XDG profiles. Commands: `godot --headless --path <isolated-project> --script
res://tests/asset_{document,selection,workspace}_test.gd -- --asset-editor
--benchmark-asset-{document,selection,workspace}` (one matching script/flag pair per process).
The existing two-part/one-anchor/one-yard fixture measures 0.743 / 0.731 µs idle,
22.883 / 23.764 µs per query; with reference enabled, queries take 28.546 / 29.010 µs and
locked drag motion 8.784 / 8.816 µs. Idle queries and motion BVH rebuilds remain zero.
Document undo averages 0.870 / 0.860 µs with 100 entries and 0.900 / 0.890 µs with 1,000 entries;
workspace metadata edits take 298.280 / 293.530 µs without model imports. Workload iteration
counts are logged in `bench-{document,selection,workspace}-{1,2}.log` in the audit directory.
These are current-build editor CPU measurements, not a matched before/after or city/GPU comparison.
`RAYON_NUM_THREADS=4 cargo bench -p metrum_rise_checks --bench asset_lod_benchmark` measures 37.610 ns for projection
plus selection and 4.066 ns for selection alone (`lod-benchmark.log`); prior Criterion percentage
comparisons are not treated as matched baselines. Editor/fixture source SHA-256:
`4e76b81dbee6d11cfa130c9b542ea4d724ee42c61f8a7e5a75e5f4c89bcd8cf7`
(`sha256sum godot/scripts/editors/asset_editor/*.gd godot/scripts/editors/asset_editor.gd godot/scripts/core/editor_camera_input.gd godot/scripts/renderers/building_preview.gd godot/tests/asset_*test.gd | sha256sum`).

Initial authoring verification (2026-09-19): seven `assets::authoring` and nineteen `asset_export::tests` Rust tests;
headless `asset_document_test.gd`, `asset_authoring_test.gd`, `asset_workspace_test.gd`, and
`asset_editor_preview_test.gd`. The real workspace test covers all seven presets' publication/reopen,
all ten service subtypes' applicability, compatible profiles, conversion cancel/confirm/undo/redo,
incomplete draft reopen, geometry and vertex history, save/discard/cancel/failure guards, WM-close
protection, exact metadata preservation, source relinking and issue navigation. The four-tier
preview/package regression remains in the suite. `run.sh --test` gives asset regressions a unique
project identity plus temporary XDG data/config paths, and fails on engine/script errors as well
as nonzero exit status. The unique identity also separates macOS fixtures from actual user data;
the runner prints their location. The runner was verified on Linux; macOS execution remains untested.
The adjacent camera save/load and machinery bridge checks also pass. One concurrent debug machinery
run printed PASS then crashed on shutdown; an isolated debug rerun and three sequential release
reruns exited cleanly. Its cause is unconfirmed; the final asset regressions run sequentially.

Native Wayland / Forward+ rendered checks on Radeon RX 7900 XTX cover dark/light task layouts, Model
sub-sections, bounded creation/pack/preview dialogs, thumbnail
capture/undo/draft/publication/reopen, unclipped chrome and pane-centered framing at 1280×900 and
960×640.

Two matched unprofiled release measurements used the generated one-part box fixture, Godot 4.7.2,
`RAYON_NUM_THREADS=4`, 100 metadata commands and 10,000 idle camera/LOD updates. Command: `godot
--headless --path godot --script res://tests/asset_workspace_test.gd -- --asset-editor
--benchmark-asset-workspace` with isolated `XDG_DATA_HOME` / `XDG_CONFIG_HOME`. Metadata commands
averaged 261.220 / 259.010 µs; idle updates 1.560 / 1.556 µs, with zero model imports and zero idle
per-part policy evaluations. Field edits style only the changed validation subtree, not every editor
dialog. Release library SHA-256: `b50cba91e17a35d7d0257d77bd263e934593421d1b3a89ba5f88442507ab726b`.
Editor/fixture source digest: `6bca33a1f49e61e9699d2123354bc92069b3b0fc549d1953a0a52468e07f9055`
(`sha256sum godot/scripts/editors/asset_editor/*.gd godot/scripts/editors/asset_editor.gd
godot/scripts/core/editor_camera_input.gd godot/tests/asset_workspace_test.gd | sha256sum`). These
measure editor command/idle cost only, not city-scale rendering or GPU performance. Roadside/traffic
scenes, autosave/recovery, standardized thumbnail rigs and gameplay LOD integration remain separate
work.

Startup/layout follow-up verification (2026-09-19): all five targeted headless asset regressions
pass, including the new `asset_layout_test.gd` in `run.sh --test`. It covers a fresh welcome,
cancelled dialogs, import-ready Model, selection/comparison actions, library activation into a real
published fixture, 1,699-pixel stale preferences, drag limits, collapsed/resized restoration, Reset
layout, idle preference stability, and 960×640 / 1440×900 / 3063×1751 layouts at 100/150/200%.
Fixtures are generated in isolated user profiles. Layout work is O(1) per coalesced UI layout event
and adds no idle loop. Two sequential, unprofiled release runs of the existing workspace benchmark
command above used separate isolated profiles and `RAYON_NUM_THREADS=4`, with the same release
library hash above. Metadata edits averaged 276.770 / 275.820 µs; idle updates 1.590 / 1.564 µs;
imports and idle per-part policy evaluations remained zero. Follow-up source digest:
`beab756bd646191b6e97cefde14c6b52bb8e821d4b2d5697436c9ffcba8b3148` (`sha256sum
godot/scripts/editors/asset_editor/*.gd godot/scripts/editors/asset_editor.gd
godot/scripts/core/editor_camera_input.gd godot/scripts/ui/top_menu.gd
godot/tests/asset_workspace_test.gd godot/tests/asset_layout_test.gd | sha256sum`). The earlier Rust
checks and timing/capture artifacts describe the original authoring build; this follow-up changes
only editor UI/workflow and its regressions, not simulation or asset contracts.

Export discoverability verification (2026-09-20): all six headless asset suites pass with the
existing extension. The layout suite exercises toolbar/File export for incomplete and valid assets,
collapsed inspector recovery, non-publishing review, disabled empty-state export and retained File
draft commands. This is event-driven UI navigation using existing validation; no new idle work or
simulation changes.

LOD workflow verification (2026-09-20): all six headless asset suites and rendered X11 / Forward+
preview/layout suites pass. Generated fixtures exercise visible Add LOD1–3, immediate preview,
selected-tier replacement preserving other sources/transforms/bands, undo/redo, removal and
automatic selection. Layout assertions keep Add LOD on-screen at 960×640 through 3063×1751 and
100/150/200% UI scale. Short lists fit their rows; longer lists scroll after five rows.

Matched sequential unprofiled measurements used the existing one-part synthetic-box workspace
benchmark, Godot 4.7.2 and `RAYON_NUM_THREADS=4`, with separate isolated XDG profiles and no
renderer running concurrently. For 100 metadata edits / 10,000 idle updates, before means were
303.770 / 290.700 µs per edit and 1.621 / 1.594 µs idle; after means were 290.900 / 324.760 µs per
edit and 1.562 / 1.585 µs idle. All runs had zero reimports and zero idle per-part policy
evaluations. List rebuilds remain O(LODs) on selection/document changes; fitting their visible
height is O(1), with no new idle work. Unchanged release library SHA-256:
`5a5ddeb006068a5818dbf23394922352a29008e1457543693ce14918aab6a852`; workflow source/test digest:
`c828b0e156cdb66705ef8db039995d626b4f8a0d1b90d1ded54005c928abb379`. These are editor-input
measurements, not city-renderer performance or fresh Rust-suite validation.

Visible-LOD selection follow-up (2026-09-20): all six headless asset suites and rendered X11 /
Forward+ preview/selection suites pass. Tests cover distant-mesh clicks, automatic refinement, part
switching, replacement of the actual rendered tier, explicit clicks on an already highlighted row,
and failed-tier repair. No Rust or asset-format changes. Highlight updates are O(1), do not rebuild
the list, and leave idle policy evaluation at zero. With one part/four LODs, 100 warm-up transitions
then 2,000 alternating 32/900-pixel camera updates, mean CPU update cost was 7.966 / 8.362 µs before
and 9.389 / 9.467 µs after; the extra live row/button synchronization adds about 1.3 µs per
transition, with zero mesh imports and unchanged O(parts) camera-update complexity. These measure
synchronous preview updates, not GPU frame time. Panel/controller/preview-test/selection-test
digest: `b5dbe3f7050e5c7be4128e5050898c8ac7ec937139b46ef737c7d8127b154da1`.

Temporary-inspection correction (2026-09-20): the previous follow-up still left Add/Replace and row
selection permanently forced, so zooming close could remain on LOD3. A generated four-tier
import/replacement regression reproduced this before the fix. Camera transform/projection changes
now resume Automatic, including on unselected parts, with no list rebuild or source mutation. All
six headless suites and rendered X11 / Forward+ preview/selection suites pass, including close
perspective picking after coarse-tier inspection, immediate inspection at a changed view, and idle
inspection retention. Two sequential unprofiled runs of the same command/workload above, unchanged
release extension, four Rayon workers and isolated XDG profiles measured 9.349 / 9.414 µs before and
9.679 / 9.534 µs after per automatic transition, with zero imports; idle policy evaluations remain
zero. Complexity stays O(1) idle and O(parts) on camera changes; this measures editor CPU updates,
not GPU/city rendering. No Rust suite rerun. Source digest (`sha256sum
godot/scripts/editors/asset_editor.gd godot/scripts/editors/asset_editor/preview_panel.gd
godot/scripts/editors/asset_editor/preview_lod.gd godot/tests/asset_editor_preview_test.gd
godot/tests/asset_selection_test.gd | sha256sum`):
`39559648a416debfbedf9b5391632ed694e144b28631594aaa1f0194881bd2d7`.

LOD-details presentation follow-up (2026-09-20): headless preview/layout and rendered X11 /
Forward+ preview checks pass. Regression covers collapsed-by-default projected size, expansion,
live updates in both states and clearing the asset. Using the same benchmark command, release
extension, four workers, isolated profiles and sequential workload above, automatic transitions
measured 9.759 / 9.640 µs before and 10.027 / 10.228 µs after, with zero imports and zero idle
policy evaluations. The label split preserves O(1) selected-panel work; LOD policy is unchanged.
Panel/preview-test digest (`sha256sum` of those two files, then `sha256sum`):
`52bcdca47a71e2170c05d30e5fadcbc1ef4b216e25186594cbdf592eadf765fb`.

Source-material summary removal (2026-09-20): all six headless asset suites and rendered X11 /
Forward+ workspace/preview suites pass, including all-tier night emission and source-preserving
export. The unused UI, catalog and selection-time deep copy/formatting are removed; emission
surface capture is unchanged. For 100 metadata edits / 10,000 idle updates, before means were
289.410 / 286.040 µs per edit and 1.565 / 1.614 µs idle; after means were 275.700 / 287.700 µs and
1.590 / 1.617 µs. This removes O(material surfaces) summary storage/copying; existing import
traversal and idle complexity are unchanged. No Rust or city-renderer changes; no Rust suite rerun.

Initial selection follow-up verification (2026-09-19, before the direct-click correction below): all
six headless asset regressions pass, including `asset_selection_test.gd`, now included in `run.sh
--test`. Generated fixtures cover oblique roof hits, empty space inside bounds, nested transforms,
visible LODs, elevated yards/anchors, missing and relinked sources, task/explicit filters, overlap
cycling, filtered box and mixed selection, zoom/UI-scaled handles, click jitter,
drag/rotation/vertex undo, cancellation, inspector focus, modal blocking, comparison meshes and
cache invalidation. This follow-up does not change Rust or run the full repository test suite;
earlier Rust results remain historical evidence for the unchanged library.

`asset_selection.gd` owns gestures/hover state, `asset_picker.gd` collects deterministic hits, and
`picking_overlay.gd` draws visible screen-space handles; `building_preview.gd` draws depth-tested
world-space hover segments. `mesh_pick_geometry.gd` reuses Godot's native
`TriangleMesh` BVH inside the existing per-part/per-LOD preview cache, with no physics bodies or
new city index. Import builds O(T) cached triangle/BVH storage; transforms and warmed LOD swaps
reuse it. Idle hover checks are O(1), with no geometry queries or document copies. A changed query
visits this asset's mesh instances M, anchors A and yard vertices V, plus intersected BVH nodes;
ordering H hits costs O(H log H). BVH traversal is typically sublinear in triangles but O(T) in
the worst case. None of this iterates over city buildings or agents.

Handle occlusion reuses those same BVHs and caches one visibility result per fixed point. Camera,
projection, mesh/LOD and site-geometry changes invalidate it; pointer-only changes, theme changes
and moving the scale/comparison helpers do not. Rebuilding H handle visibilities costs H bounded
asset-local BVH queries; cached pointer redraw stays O(H), and idle remains O(1). No city index,
physics bodies or per-idle-frame rays are added.

Two sequential, unprofiled release acceptance runs use Godot 4.7.2, `RAYON_NUM_THREADS=4`, isolated
`XDG_DATA_HOME` / `XDG_CONFIG_HOME`, and the release library SHA-256 recorded above. Command:
`godot --headless --path godot --script res://tests/asset_selection_test.gd -- --asset-editor --benchmark-asset-selection`.
The overlapping two-mesh/one-anchor/one-yard fixture averaged **0.776 / 0.755 µs** per idle check
(10,000 iterations, zero geometry queries), and **15.329 / 14.997 µs** per All-filter query
(1,000 iterations, zero cache rebuilds). Dense native-BVH measurements separate setup from querying:

| Triangles per mesh | Instances | Cache build µs, runs 1 / 2 | Query mean µs, runs 1 / 2 |
|---:|---:|---:|---:|
| 4,224 | 1 | 1,257 / 1,243 | 3.680 / 3.642 |
| 4,224 | 16 | 1,215 / 1,229 | 7.134 / 7.216 |
| 66,048 | 1 | 21,373 / 21,532 | 5.677 / 5.698 |
| 66,048 | 16 | 21,090 / 21,603 | 9.187 / 9.264 |

These generated sphere instances share one mesh resource; one lies under the ray and the others
exercise AABB rejection. Each row has 1,000 queries. These are editor CPU acceptance measurements,
not before/after or GPU/city-scale comparisons. Source digest:
`38092abd8599810d5bb1c6003e79756ac6f941f1916316f37d3e97d15141be18` (`sha256sum
godot/scripts/editors/asset_editor/*.gd godot/scripts/editors/asset_editor.gd
godot/scripts/core/editor_camera_input.gd godot/scripts/renderers/building_preview.gd
godot/tests/asset_selection_test.gd | sha256sum`).

Direct-click correction (2026-09-19): task-linked filtering was removed from the default workflow.
Normal clicks select every object kind and open its settings, including reopening a collapsed
inspector. Guide/text priority matches their visible overlay layer; billboard text bounds are
queried from current Label3D nodes, excluding stale labels awaiting deletion. A deferred
bounds-ready invalidation updates stationary hover after glyph layout; idle frames still do no
geometry queries. Layout persistence moved from PREDELETE to tree exit, and detached callbacks
reject unavailable windows. All six headless asset regressions and the native Wayland / Forward+
selection regression pass. The added fixture routes actual viewport mouse events through three
parking rectangles, loading, driveway and their labels over a yard, from Model/Overview/Site, at
100/200% UI scaling. It verifies automatic settings navigation and collapsed-inspector expansion.
Layout checks now detach/free the editor both after settling and with a pending layout callback. Two
sequential unprofiled release runs of the same selection benchmark command above, same Godot, four
Rayon workers and unchanged release library, used separate isolated profiles. Idle checks: 0.733 /
0.741 µs; All-object queries: 20.221 / 20.610 µs, with zero idle queries/cache rebuilds. The
66,048-triangle, 16-instance BVH case measured 9.550 / 9.322 µs per query; builds remained separate
from query timing. Bounds remain O(1) idle and O(asset instances + anchors + yard vertices + visited
BVH nodes + hit sorting) on changed queries. Source digest:
`6d71e4800f38f5524abab529bf9b15c322435faf6d33086e8e9065fd79d164b0` (`sha256sum
godot/scripts/editors/asset_editor/*.gd godot/scripts/editors/asset_editor.gd
godot/scripts/core/editor_camera_input.gd godot/scripts/renderers/building_preview.gd
godot/tests/asset_selection_test.gd godot/tests/asset_layout_test.gd | sha256sum`). No Rust changes
or fresh full-repository test run in this correction.

Scale-reference follow-up (2026-09-19): removed the shell's empty-click relocation path and
duplicated human-toggle state. The shared picker/gesture controller now handles the reference and
comparison helper without document transactions. The capsule is actually 1.8 m tall (the old
configuration used 1.4 m); its cached geometry is created once, not during overlay rebuilds. All six
headless asset regressions pass. The selection regression adds actual mouse events for figure/handle
selection, top-down and oblique dragging, 100/200% UI scale, overlap priority, movement outside the
lot, cancellation, empty-click deselection, rebuild persistence and undo/redo isolation. Native
Wayland / Forward+ checks also pass; dark/light captures were inspected.

Two sequential, unprofiled release-library acceptance runs used Godot 4.7.2, four Rayon workers,
separate isolated XDG profiles, and `godot --headless --path godot --script
res://tests/asset_selection_test.gd -- --asset-editor --benchmark-asset-selection`.
With two parts, one anchor, one yard and the reference enabled: 10,000 idle checks averaged
0.730 / 0.788 µs; 1,000 All-object queries averaged 26.976 / 26.751 µs; 1,000 locked-target drag
updates averaged 8.237 / 8.524 µs. Idle checks and drag motion perform no pick queries; motion/queries
perform no BVH rebuilds. The reference adds fixed-size geometry/handle work to the existing query
bound; reference translation is O(1), with O(anchor count) existing handle redraw work on motion,
and no authored-geometry capture. Idle remains O(1). These are editor CPU measurements, not city/GPU
benchmarks. The unchanged release library SHA-256 is
`b50cba91e17a35d7d0257d77bd263e934593421d1b3a89ba5f88442507ab726b`; the same combined source-digest
command above yields `f5110cb6e1a848b95e438688e5bc7edae48f89143ae5fd5ead5995a720ca5a7a`.
No Rust changes or full-repository test run in this follow-up.

Guide-depth follow-up (2026-09-20): removed depth-test bypasses from guide materials/labels and
replaced canvas hover lines with depth-tested 3D segments. Ordinary clicks skip mesh-occluded
targets; Alt+click still cycles through them. All six asset headless suites pass freshly.
X11/Forward+ on Godot 4.7.2 / RX 7900 XTX passes the selection suite and day/night pixel checks:
four 16×16 regions behind a generated building are byte-identical with guides enabled or hidden.
Visible parking/loading/driveway clicks, label picking, LOD openings, moving occluders and cached
handle visibility are covered.

Matched unprofiled release runs (four Rayon workers, isolated XDG profile, the existing
`asset_selection_test.gd -- --asset-editor --benchmark-asset-selection` command) use two parts,
one anchor and one yard: 10,000 idle checks and 1,000 pointer queries/locked reference-drag steps.
Before/after All-query means are **23.646 / 23.648 → 28.193 / 27.645 µs**; reference-enabled queries
**28.511 / 29.123 → 34.027 / 33.500 µs**; reference drag **8.752 / 8.793 → 9.467 / 9.510 µs**.
Final idle is **0.748 / 0.744 µs**, with zero idle queries, drag visibility rays and BVH rebuilds.
The extra per-query depth ordering is editor-local; unchanged idle and cached reference dragging
avoid recurring occlusion work. Logs: `before-{1,2}.log`, `accepted-after-{1,2}.log`.
Baseline is `7339a7bdf46d1892` for the changed selection/renderer files; release library SHA256
prefix `5a5ddeb006068a581` is unchanged. Final combined SHA256 for `asset_picker.gd`,
`asset_selection.gd`, `picking_overlay.gd`, `building_preview.gd`, `asset_selection_test.gd`
(in that order, `sha256sum ... | sha256sum`) is `cf894331b6392ff001f8c1e6fec597856a4d93bc839b2de7d6154ffd78a8c009`.
No Rust, gameplay renderer or source asset changes are part of this follow-up.

### Working building previews and safe packaging — TOOLS-04

The building editor separates panel/control ownership (`asset_editor/editor_view.gd`),
preview controls (`preview_panel.gd`), editable mesh-part/LOD projections (`mesh_part.gd`), and
non-destructive emission overrides (`preview_materials.gd`). Rust owns the document, history,
drafts and package I/O; the superseded GDScript document, draft, dependency and package backends
are removed. The shell coordinates placement, anchors, yards and the pack browser, while Rust
owns applicability, LOD-chain validation and shared lot/polygon constraints.

Authoring backend consolidation (2026-09-19): pack creation and export use one TOML writer;
dependency planning checks every tier, URI-decoded texture/buffer paths, content collisions,
reserved filenames and directory links. Publication stages on the destination filesystem,
preserves unmanaged regular files, protects the prior asset before replacement, and retains its
backup if restoration fails. File work is O(files + bytes), with O(F log F) ordered planning.
The editor and manifest validator share allocation-free O(V²) polygon checks; the bridge reuses
its O(V) scratch buffer. Yard fill/highlight use Godot's native triangulation with no invalid
concave fan fallback. Mesh bounds use native AABB transforms instead of script-side corner
arrays; lot translation is O(1) in Rust. Numeric/vector preview projection, widget ownership and
active-LOD material ownership are consolidated. Legacy single-mesh loading, global preview
scaling, write-only state and unused editing entry points are removed. UI widgets, camera/input,
native mesh picking and rendering remain GDScript presentation code.

Fresh consolidation verification: `cd rust && cargo test` passes 1,832 tests (63 ignored); `cargo
check --benches` and the release build pass without warnings. All six headless asset-editor suites
and `economy_machinery_test.gd` pass against the deployed release library. Library SHA-256:
`4e9010ddbfca01be311cc31aaeea1a80bc5eeeb1869c13ece4264015ba487b68`.

Sequential unprofiled Godot 4.7.2 release-extension measurements used four Rayon workers and
isolated XDG data/config directories. Command: `godot --headless --path godot --script
res://tests/asset_selection_test.gd -- --asset-editor --benchmark-asset-selection`.
The unchanged two-part/one-anchor/one-yard fixture has 10,000 idle checks, 1,000 queries and
1,000 reference drag updates. Before / two after runs (`before.log`, `after-{1,2}.log`): idle
0.747 / 0.756 / 0.733 µs; query 21.771 / 20.304 / 20.182 µs; reference query
26.972 / 25.567 / 25.591 µs; drag 8.253 / 8.352 / 8.406 µs. BVH rebuilds remain zero.
Frontage submissions (500, ten cells) average 35.380 / 35.484 / 35.352 µs; anchor submissions
(100, one anchor) average 24.410 / 32.090 / 24.640 µs; the first after anchor run was higher.
These measure editor CPU work, not city/GPU performance. The existing document regression's
`--benchmark-asset-document` mode measures 100 edits and undos with 100 / 1,000 metadata entries:
edits 51.040 / 565.120 µs, undo 0.780 / 0.820 µs (`document-benchmark.log`). Boundary copying
scales with document size; Rust history navigation does not copy revisions. UI redraw is excluded.
Source digest (the earlier combined command, plus `asset_document_test.gd` and
`asset_editor_preview_test.gd`): `64e7d071fe092276892ef190696b36b75f94179b3cb1642c9b62112193e9db8e`.
Native Wayland / Forward+ preview assertions pass; inspected `captures/day.png` and `night.png`
show the framed mesh and emission correctly. The capture fixture now waits for deferred container
layout and asserts a visible projected size before framing/capture. These native checks cover
rendering assertions and captures only (`rendered-preview.log`).

Guide visual refresh (2026-09-19): frontage/access arrows share an eight-triangle filled glyph; the
lot outline is constant-size geometry and frontage retains O(frontage cells) tick generation with
at most three arrows. Existing anchor/yard edge generation and picking bounds are unchanged; no new
per-frame mesh builds, textures, scene nodes or draw calls were introduced. All six headless asset
suites pass, including cardinal frontage/lot-size and guide-height checks. Native Wayland /
Forward+ selection assertions and inspected close-up day/night captures pass in both themes; test
camera input is disabled so physical scrolling cannot disturb the fixed capture rig. These native
checks cover selection assertions and captures only.

Matched, sequential, unprofiled before/after runs used Godot 4.7.2, four Rayon workers, the same
release library SHA-256 recorded above, separate isolated XDG profiles, and the existing
`--benchmark-asset-selection` command. A 10-cell frontage (500 rebuild submissions) averaged
154.710 / 154.874 µs before and 34.990 / 36.012 µs after; one entrance anchor (100 rebuild
submissions) averaged 31.810 / 30.770 µs before and 23.540 / 24.380 µs after. Deferred label cleanup
is outside the measured loop. Idle still performs no geometry queries; final idle checks averaged
0.735 / 0.749 µs. Logs: `before-{1,2}.log`, `final-after-{1,2}.log` in the same artifact directory.
Renderer SHA-256 before: `64aaa923d5b39be8fdff9b3b25026f20b3245c6161f1b31155e481daaa8bcfb3`;
after: `2a8d5747908fc64f30f0f923109b5738db919972170ec8a0ada00d0b609e71fb`. The combined source-digest
command above yields `f9afce214d288df7d5b039a8dafb37b280ca654c2fab3e8bb92ce2aca3a28f6c`.
These are editor CPU submission timings, not GPU measurements. No Rust changes/full-repository run.

`editor_spacing.gd` owns asset-editor-wide spacing: 12 px content insets, 8 px control gaps,
roomier input/button text and multiline labels. Inspector/preview tabs and the browser/log
share it in both themes; action rows wrap when narrow. Shared gameplay/other-editor styles
are not modified.

Every part retains its complete `mesh_parts.lods` chain on load/save. Copy planning includes
all tiers' external images and glTF buffers, including different dependencies beside meshes
in the same source directory. Missing files, escaping paths and conflicting destination names
block publication. Export stages a complete candidate, validates it through Rust, then replaces
the asset directory with rollback on a reported rename failure. Unmanaged files are retained;
unreferenced tiers are not automatically deleted. Existing pack metadata is not overwritten.
This is not a crash-recovery journal: an interrupted directory replacement may leave the prior
asset in the pack's `.stage-*/previous` directory for recovery. Copy/Move remains an explicit user choice.

Verification uses generated four-tier box meshes and default-off external emission textures;
no separate content repository is required. `godot --headless --path godot --script
res://tests/asset_editor_preview_test.gd -- --asset-editor` covers the real editor/Rust
save-load-save path, placement preservation, automatic emission through the actual preset buttons,
manual-hour/midnight changes, persistent emission overrides, source isolation, dependency collisions,
failed validation and existing yard/anchor tools. The regression is included in `./run.sh --test`.
Initial headless, Xvfb/Compatibility software-rendered, and native Wayland/Forward+ (RX 7900 XTX)
runs passed on Godot 4.7.2. The economy-profile selector and day-cycle regressions also passed,
along with all 15 Rust `asset_export::tests` cases. Optional
`--capture-preview=<temporary-directory>` captures the generated day/night fixture in a rendered run.
Optional `--benchmark-asset-preview` now measures warmed switches rather than imports (see
`TOOLS-05`). Loading scales with mesh/dependency size, emission updates with preview material
surfaces, and export with the asset's copied bytes. No simulation tick or world-wide rendering
loop is added.

Night-preview follow-up (2026-09-20): all six asset-editor headless suites and `day_cycle_test` pass
freshly; X11/Forward+ (RX 7900 XTX, Godot 4.7.2) also passes, with inspected day/night captures now
exercising Automatic via the actual preset buttons. The sandboxed Xvfb attempt could not open a
display; the rendered check used approved desktop access instead. The isolated
`project/emission_measure.gd` extends the same fixture: 100 warmup Day/Night pairs, then 2,000
alternating preset changes, one part/emissive surface. Two sequential unprofiled headless runs with
`RAYON_NUM_THREADS=4` measured **101.204 / 100.710 µs per change**, zero imports, using the existing
release extension (SHA256 prefix `5a5ddeb006068a581`) and panel source `bf10e33785c8af18`. Run with
`godot --headless --path <isolated-project> --script res://emission_measure.gd -- --asset-editor`
and isolated XDG data/config paths. These are input-handler timings, not GPU/frame timings: the
added solar lookup is O(1); applying emission remains O(parts + emissive surfaces) on input only,
with no idle-frame work, new material copies or simulation changes.

Comparison readability follow-up (2026-09-20): fresh `asset_editor_preview_test` and
`asset_selection_test` headless runs pass. The preview test generates a textured wall/roof GLB,
checks opacity/shading, source isolation, authored glass/cutouts, load-during-night emission and
clear/reload; X11/Forward+ captures pass in both UI themes at Day/Night. Using the isolated project,
fresh XDG profiles, `RAYON_NUM_THREADS=4`, Godot 4.7.2 and the existing release extension
(`d8ce9d24c17ded8c`), `--benchmark-asset-preview` on i9-12900K measures 1.371 ms mean comparison
load (10 loads, two surfaces; import/material/pick-cache setup, excluding deferred scene cleanup)
and 80.678 µs per cached emission change (2,000 changes, one surface). Renderer digest:
`f4aff8e81fc3b960`. These are current-build CPU checks, not before/after or GPU timings; no
simulation code changed. The optional capture/benchmark flags extend the existing command above.

### Gameplay building LODs — RENDER-07

Implemented and verified 2026-09-20. The runtime contract is:

- Creators supply ordered variable-length per-part chains, including LOD0-only assets;
  the engine selects tiers with the same `assets/lod_policy.rs` used by the editor.
  Balanced boundaries remain provisional 512/256/128/64/... render pixels of the placed
  LOD0 bounds. Perspective/orthographic projection, render scale, global detail quality,
  10% hysteresis and direct large-zoom transitions have one implementation.
- `nodes/sim/render/building_lod` owns presentation-only history and reusable packed
  batches. The existing 512 m building center index supplies candidates; conservative
  geometry margins and directional-shadow caster bounds prevent premature retirement.
  Disconnected buildings remain renderable but do not enter economy candidate queries.
- Batch identity is chunk/asset-part/tier/normal-or-deserted/colour-scheme (`RENDER-08`).
  Only occupied groups draw.
  Independent chunks use Rayon; stable chunk/group/instance ordering makes publication
  deterministic. Two packed buffers plus counting scatter avoid per-instance allocation
  during warmed transitions. Cost is O(queried chunks + candidate parts + batch groups),
  plus copying/uploading changed group contents. It is not O(total city × asset parts).
- Godot imports complete tier chains during loading/explicit reload and shares cached
  meshes/materials between instances and chunks. Camera movement never imports resources.
  Failed tiers retain authored ordinals and fall back to a valid mesh with a diagnostic.
- Stationary views with unchanged relevant state perform no repeated LOD evaluation or
  transform upload. Construction animation still advances; completion and abandonment
  have appearance revisions. Level changes replace the model immediately. Only sites draw
  the [cut variant](terrain.md#private-construction-rendering) and construction batches.
  Reference revisions and world replacement invalidate reused
  building indices. Pack generation changes invalidate resource slots and pending output.
- Updates are applied coherently before drawing; no crossfade, duplicate or missing
  instances during a transition. Godot buffers retain peak power-of-two capacity while
  a chunk is resident; leaving residency releases its groups, including cached empty tiers.
  Explicit bounds contain active transforms and the union of all imported tiers; padded
  capacity cannot pull the bounds toward the world origin. Valid meshless sites remain
  meshless; missing/broken assets retain the existing visible error marker.
- Graphics exposes Performance/Balanced/Quality, persisted separately from assets/saves.
  LOD selection neither culls buildings nor changes simulation, picking identity or saves.
  Shadows retain their separate policy. Source emission maps survive all tiers;
  `RENDER-09` applies window schedules without changing LOD groups. Existing serialized metre bands
  remain loadable and do not override screen-size selection; schema removal is a separate
  explicit migration rather than silently reinterpreting metres as pixels.

Fresh correctness: `cargo test` passed **1,849 tests**, 65 opt-in tests ignored;
`cargo doc --no-deps` completed without warnings. Pure tests cover variable chains,
hysteresis/direct jumps, stable capacity, invalid tiers, remapping, construction,
abandonment, disconnected/meshless sites, oversized geometry and shadow-caster bounds.
The generated Godot fixture loads 2,048 buildings / 2,731 parts with one/four/five tiers;
checks actual cached imports and batches across zoom/rotation/render-scale/quality,
selection identity, save replacement/removal, deserted materials and failed-tier recovery.
Pack reload, graphics settings, camera save/load and all six editor regression suites pass.
`run.sh --test` generates its saves and runs the gameplay test in an isolated asset-test
profile. Its deliberately corrupted lower tier emits an expected importer error; assertions
verify fallback and no repeated import. No personal pack is a regression dependency.

Manual Kuopio review through the gameplay importer: all four installed houses' LOD0–3 load
with consistent tier bounds, recognizable silhouettes, source textures and emission maps.
Roof shading changes between authored tiers remain visible in the comparison; thresholds
are provisional, not universal art-quality acceptance. These exports have black authored
emission factors; `RENDER-09` now activates those masks at night.

Matched unprofiled release acceptance: i9-12900K, RX 7900 XTX/RADV, stock Godot 4.7.2,
Forward+/X11, 1280×720, render scale 1, vsync off, `RAYON_NUM_THREADS=4`.
Generated 32×64 grid, shared sphere tiers and one multipart asset; simulation paused,
shadow distance 420 m. Each trial has 60 warmup + 300 measured frames; loading/save
preparation is excluded. Baseline retains its original every-30-frame refresh. Final pairs
ran baseline→candidate and candidate→baseline; GPU means were stable within ~1%.

| Trial | GPU mean ms, old → new | Update CPU mean µs, old → new¹ | Draw calls, old → new² | Transform upload bytes, old → new³ |
|---|---:|---:|---:|---:|
| Wide stationary | 0.854 → 0.452 | 11.7 → 17.2 | 15 → 70 | 2,293,920 → 0 |
| Street stationary | 2.480 → 0.224 | 13.0 → 16.7 | 21 → 51 | 2,293,920 → 0 |
| Street pan | 2.478 → 0.222 | 11.5 → 34.5 | 21 → 54 | 2,293,920 → 0 |
| Continuous zoom | 1.941 → 0.261 | 14.1 → 167.4 | 21 → 30 | 2,293,920 → 8,104,128 |

¹ Reversed-order pair; CPU wall time varied between processes. Final-pair candidate zoom
means were 158–167 µs, p95 377–398 µs. The old renderer performs no tier selection;
switching adds bounded CPU/upload work, not a CPU-speedup claim. ² End-of-trial counters,
not averages; chunking increases draws while reducing submitted geometry (street:
57,686,912 → 4,088,000 primitives, including shadow passes). ³ Total over 300 frames,
including retained capacity padding. The pan stays inside existing tier bands; zoom
exercises actual switches. Stationary candidate evaluation count is zero.

Reversed-order pair memory: process RSS ~525.2 → 526.7 MB at zoom end; Godot static
allocation ~53.1 → 53.5 MB; reported video allocation ~334.9 → 334.6 MB. Preloading
all tiers trades resource memory for import-free switching; tiny generated textures do not
establish a production texture budget. These are building-renderer measurements, not a
full-city/one-million-population FPS claim. Existing site/plot/construction auxiliary buffers
remain revision-gated city-wide batches; their topology rebuild cost is not the LOD hot path.

Baseline scripts/deployed release library were preserved from pre-change `3efc2ff8842d`;
library SHA-256 prefixes: baseline `e831effca05b813d`, candidate `463fa4724b55dfee`.
Harness prefix `680f2bd4101e4901`. Fixed-neighbourhood locality holds 32 candidate parts in
one chunk while adding 0/1,024/65,536 background buildings; setup and index construction
are excluded. Warmed camera transitions retain the same output and buffer capacities.

Reproduce after deploying the rebuilt extension, using an isolated user profile:

```bash
lod_artifacts=$(mktemp -d -t metrum-building-lod.XXXXXX)
export METRUM_BUILDING_LOD_FIXTURE_DIR="$lod_artifacts/saves"
(cd rust && RAYON_NUM_THREADS=4 cargo test --lib generate_building_lod_fixtures -- --ignored)
XDG_DATA_HOME="$lod_artifacts/data" XDG_CONFIG_HOME="$lod_artifacts/config" \
  RAYON_NUM_THREADS=4 godot --headless --path godot \
  --script res://tests/building_lod_test.gd -- --asset-editor
# Render measurement: replace --headless with --display-driver x11 --rendering-method forward_plus
# and append --benchmark-building-lod after --asset-editor (requires a working GPU/display).
(cd rust && RAYON_NUM_THREADS=4 cargo test --release --lib benchmark_building_lod_locality -- --ignored --nocapture)
```

### Pack textures: one a file, read when drawn — RENDER-140

Every tier of a building is a GLB of its own that names the same texture files, and a load reads every tier
of every asset in the enabled packs, whether the city has one or not. The importer decoded each file for each
GLB that named it: with the Kuopio pack 13.1 GB of the 17.0 GB of video memory a small city took.

`pack_textures.gd` keeps one texture a file for all models, tiers and schemes. `building_meshes.gd` hands the
importer the GLB with a one-texel image in the place of each file and then binds the shared textures in those
slots, so the materials are the importer's. For the building renderer they start as one texel of a neutral
colour. When a group is first drawn (`_register_look`), its textures' files are asked for: four worker tasks
read them, and the main thread gives at most 1.5 ms a frame of finished pictures to the same textures. The first
groups after a load are waited for instead, on every core, behind the loading screen. The other users of
`building_meshes.gd` (fences, previews) read at once.

### Imported building textures — RENDER-146

Godot 4.8 loads the packs' glTF images without mipmaps at run time. On ribbed walls a distant
pixel can span several ribs, and sampling only the full-size image produces stripes.
`pack_textures.gd` `prepared` makes the missing levels of every material map: of a texture file in
the worker that reads it, of a picture inside a model as `building_meshes.gd` reads the model. It keeps the full-size level, renormalises normals at
each smaller level and keeps the emission mask's colour channels, including coloured signs
and grey windows. The material still selects the sampler and the shader still decides what lights up.

Before making the mip chain for an emission map, Rust writes the share of room glass into its
alpha from the full-size texels. A texel is grey when the span of its linear RGB channels is at
most 12% of its brightest channel. Its coverage rises to 1 at 0.05 linear light. Coloured texels
have zero coverage. The mip chain averages coverage across the glass and the bars.
The shader reads alpha and uses the wall's orientation to keep rooms out of skylights. A material
without a mask has no room glass.

Tiers, colour schemes and every other reader of a model share one texture a file
([`RENDER-140`](#pack-textures-one-a-file-read-when-drawn--render-140)). An embedded image shares only within its model, including the three channels
of a packed ORM map. An image used as both an emission map and another kind of map has a second
texture to preserve its authored alpha in the other slot. Until an emission file is read its texture
shows no light and no glass. The editor preview, file picker, comparison ghost, agent meshes and lot
props use the same scene loader, `load_scene`. The moving car wash takes the standing building's
materials. The editor's scheme cache and the kiosk's screen pages use the same emission preparation.
A file changed on disk is another texture, so a comparison ghost that outlives the open document
keeps its own.

The extra import work is linear in image references, material slots and the texels of new
maps. Changing tiers adds no work per frame. `building_textures_test` checks all 196 frozen
Kuopio models and six parking models. It checks sharing across tiers, the renormalised normal
chain, and glass coverage at level zero and in the first mip. In headless Godot the frozen pack's
1,120 bindings went from 728 textures (1,923,809,280 bytes) to 191 (645,398,337 bytes) with
shared mipmaps. Glass coverage brings those same 191 textures to 694,331,872 bytes. Parking's
12 embedded textures went from 9,437,184 to 12,582,900 bytes and stayed there with coverage.
These counts sum the images held by distinct textures after loading and exclude temporary
import buffers and GPU overhead.

A pixel that lies partly on a pane takes the room's light by its coverage. The pane's own grey in
the mask adds no light there: only a coloured texel, a sign or a lamp, shines by itself. Without
that rule the bars filled with light at night and dark panes had a warm outline.

The street comparison (2026-12-28, untimed stills) measured how much darker the pharmacy's bars are than the
panes beside them, against the unfiltered picture before, whose bars break up and flicker:

| View | Before | Mipmaps alone | As built |
| --- | ---: | ---: | ---: |
| 60 m, 13:00 | 34.8% | 14.5% | 30.9% |
| 60 m, 23:00 | 28.3% | 0.2% | 17.5% |
| 150 m, 13:00 | 32.5% | 6.9% | 14.3% |
| 150 m, 23:00 | 22.2% | 0.6% | 7.2% |

Three of the four miss the round's tolerance of 25% of the picture before. A bar thinner than a
pixel cannot be as dark in a filtered picture as where a single sample hits it. Apartment stair
halls kept their clear glass and the distant walls stayed free of stripes.

### Gameplay colour scheme selection — RENDER-08

Implemented 2026-09-21. Authored `building.appearance` now reaches the city. The runtime
contract is:

- An instance's scheme comes from its parcel and that parcel's redevelopment generation, never
  from its allocator ordinal. `Building::appearance_key` hashes the zoning-profile runtime id,
  claimed parcel id and captured generation with the same `stable_parcel_selection_hash` that
  placement uses to choose an asset. `BuildingAllocator` swap-removes and remaps, so an
  ordinal-keyed scheme would recolour surviving neighbours whenever one building was
  demolished. Explicit non-zoned sites hold no parcel and fall back to their placed centre,
  quantised to millimetres for bit stability.
- `BuildingAppearance::scheme_for` maps that key onto an authored ordinal. `default_only`
  ignores the key; `random_scheme` takes the high bits of a multiply, which stays uniform for
  scheme counts that are not powers of two where a modulo of the weaker low bits would not.
  The only appearance state is the generation the building captured at placement, so a reloaded
  city is identical and a standing building never changes colour. Demolishing a plot advances
  its parcel's generation, so the replacement can draw a different colour and a different valid
  asset; see
  [the redevelopment contract](building_allocator.md#redevelopment-rerolls-a-plot-render-08).
- Batch identity gains the scheme. Only schemes actually present in a resident chunk create
  groups, and submitted geometry and instance counts are unchanged; the cost is draw calls,
  bounded by visible chunks × parts × tiers × occupied schemes rather than by city size.
  Deserted buildings collapse to scheme `0`, because one flat override material already
  replaces every surface and scheme groups would differ only in bindings nothing samples.
- Godot exposes per-surface overrides on `MeshInstance3D` only, never on a MultiMesh. A tier
  with a single surface therefore takes a whole-instance `material_override` and keeps sharing
  the source mesh, while a multi-material tier gets its own mesh resource with only the named
  surfaces replaced. Either way a surface the scheme does not name keeps its authored values
  including its emission mask. `RENDER-09` additionally converts emission-textured surfaces
  to scheduled window materials; multi-material parts with either kind of override need a mesh variant.
  Meshes and overrides are built once per catalog part/tier/scheme and shared by every chunk
  that draws them; scheme textures decode once per pack generation.
  `renderers/scheme_materials.gd` is shared with the editor preview, so one scheme cannot look
  different between authoring and gameplay.
- Schemes resolve at catalog load, never per frame or per instance. A stale manifest naming
  fewer materials than a part has tiers leaves those tiers with their source materials, and an
  unreadable scheme texture drops its channel with a warning instead of failing the asset.

Per-instance albedo was rejected: it would defeat `RENDER-07`'s MultiMesh batching entirely.
A texture array indexed from per-instance custom data would keep draw calls flat, but requires
replacing `StandardMaterial3D` with a custom shader — reconstructing every authored material
parameter — and a same-size/same-format contract the authoring pipeline does not validate.
That remains the escape hatch if draw calls are ever measured to be the bottleneck.

### Gameplay window emission — RENDER-09

Window emission is cosmetic, whole-building lighting. Existing emission textures identify
luminous windows; no model re-export, per-window nodes, simulation RNG or saved light state
is needed. A surface without an emission texture retains its imported material. `RENDER-117`
gives each window a room of its own behind the glass. `RENDER-10` adds screen-space light spill
onto surrounding surfaces, described below.

- Rust derives four fixed values from `Building::appearance_key()` with a domain-separated
  integer mix: sun-elevation threshold, bedtime, wake hour, profile. The same values reach
  every part and tier, independent of allocator ordinals, camera movement and save/load.
- Residential thresholds span **1–8 degrees above the horizon**, so houses begin lighting
  before sunset. A smooth transition spans 0.7 degrees. Bedtimes span **22:00–02:30**;
  wake times span **05:00–07:30**, with six-minute fades. In a home for one household
  (`household_capacity` 1) the rooms go dark in four steps of 24 minutes that end at its bedtime, each at
  once, for a lamp is heard switched off then (`world.home.lamp_off`). Eight percent of residential
  identities retain an overnight profile. These are deterministic cosmetic schedules,
  not assertions about the household simulation.
- Shops, clinics, restaurants, factories and utilities retain lights throughout darkness. Their
  profile is a number of its own (3) since `RENDER-117`, so that the shader can tell a shop from a
  home awake all night.
- Offices, schools, universities, churches and cemeteries close (`RENDER-137`, profile 4): the
  building's rooms go dark after a closing hour of its own, from 0 to 1 hour after the last
  departure window of its economy profile's work schedule ends (18:00 to 19:00 today), and come on
  from 06:00 to 07:00 while it is still dark. Its signs and door lamps stay lit as a business's. The economy profile decides, never the asset's
  `[windows]` word: its kind is `school` or `cemetery`, or it is a service store that sells to
  businesses, and no shift of its schedule runs through the night
  (`RuntimeEconomyCatalog::closing_minute`, O(1) by the building's profile id when its chunk is
  placed; no work a frame, no new instance data). Under construction such a building is lit as a
  business. Lot lamps keep the street lamps' hours. The game's sun is always midsummer's (it sets at
  21:38), so most rooms are out before the windows would light: at 21:00 about 8 % of a closing
  building's rooms are lit against 71 % of a business's, from 21:30 about 5 against 93 (computed over
  random schedules). In December's light it would be 93 % at 18:00, 41 at 20:00 and 5 from 21:30.
  The asset editor's preview has no sample of it:
  a workplace shows profile 3 there.
- Abandoned and unfinished buildings use a dark profile. Daylight switches both residential
  and non-residential windows off. Sleep hours depend on the clock, not time since sunset.
- `scene_lighting.gd` publishes the displayed hour and true solar elevation together in one
  global uniform, including pinned time-of-day views. `window_schedule.gdshaderinc` evaluates
  the schedule once per vertex. Lighting adds O(1) CPU work per clock update and O(1) work
  per rendered vertex, with no per-frame building iteration, allocation, batch regrouping
  or instance upload caused by time alone.
- Existing spatial batches carry 12 transform floats plus 4 custom-data floats (64 bytes,
  previously 48) per capacity slot. Warm camera scatter stays O(resident parts + groups),
  allocation-free after synchronization; visible chunk work remains parallel in Rust.
  No per-building materials or additional light nodes are added. The emission schedule itself
  adds no rendering passes; `RENDER-10` adds shared screen-space indirect-light passes.
- Shared shader materials bind imported albedo, normal, roughness, metallic and AO textures,
  scalar/channel settings, UV transforms, texture filtering/repeat and alpha/cull settings.
  ORMMaterial3D uses packed channel values directly. Colour-scheme bindings are resolved
  before window conversion. `RENDER-11` updates the reference linear tint to
  `[1.0, 0.76, 0.52]` and adds saved brightness (default 3, originally 1),
  allowing masks exported with a black emissive factor to work. Imported resources and
  exports remain unchanged. Custom ShaderMaterial surfaces are left authored.
- The editor's Automatic mode uses the same factory and GPU schedule, with an explicit
  representative residential sample (4-degree threshold, 00:30 bedtime, 06:00 wake time).
  The default profile follows the current asset type; explicit overrides also demonstrate
  all-night and dark buildings. Forced on/off and Authored remain available. Preview clocks are material-local, so independent preview
  views cannot change gameplay's schedule uniform.

Fresh verification (2026-09-26): `cargo test --release --lib building_lod` passes 13 tests
(two opt-in tests ignored), covering payload integrity through scatter/LOD switches, fixed
capacity, lifecycle darkness, deterministic variation and idle-clock locality. Release build
passes and is deployed at `godot/bin/libmetrum_rise.so` (SHA-256
`c4c817a738448d8f64c01a94adba93635791d71ae1de6e6251ba515b9dd5739c`).
The generated `building_lod_test.gd` passes on Forward+, including 2,048 buildings / 2,731
parts, GPU custom-data readback through camera/LOD/quality changes, save-load roundtrip,
removal and abandonment, and zero uploads/evaluations on clock changes. Its deliberate
bad-GLB errors remain expected. Headless preview, colour-scheme and day-cycle regressions
pass. The preview checks include actual profile controls and metadata selection.

`building_window_test.gd` passes with a real GPU: rendered pre-sunset staggering, intermediate
fade brightness, midnight continuity, bedtime/wake activity, all-night/dark profiles and
pixel agreement between preview and MultiMesh. It also compares daytime ORM shading with
Godot's built-in material across all five alpha modes. Headless dummy rendering cannot
validate those assertions, so this test explicitly requires a real display. All four LODs
of the installed `kuopio:building.residential.house_1` import with normal/ORM/emission maps
and render illuminated windows; the LOD0 image was visually inspected.

Matched unprofiled measurements use Godot 4.7.2 Forward+, RX 7900 XTX and i9-12900K:

- Material microbenchmark: 4,096 instanced quads, 1024² viewport, two alternating built-in /
  scheduled trials, each with 60 warmup and 300 measured frames, VSync off. GPU medians are
  **0.047 / 0.047 ms before**, **0.048 / 0.048 ms after**. This isolates material cost,
  not whole-city frame time. Clock submission medians are 2 µs in both configurations;
  no per-instance updates occur inside that measurement loop.
- Existing release `benchmark_building_lod_locality`, four Rayon workers, 32 local parts,
  background counts 0 / 1,024 / 65,536, alternating camera scale over 2,000 updates per
  sample (3 warmup, 11 measured samples). Two sequential baseline/candidate pairs give
  **3.088–3.791 µs before**, **3.437–3.943 µs after**. The wider scatter payload has a small
  cost; timings remain independent of background population. Baseline is
  `c0fca5ccbff55bc733b60cfb5f61cab51f029254`, built from an isolated source snapshot.

Test executable hashes are retained so the baseline and candidate remain identifiable
independently of later builds.

Reproduce with an isolated `XDG_DATA_HOME` and four Rayon workers:

```sh
cd rust
cargo test --release --lib building_lod
cargo test --release --lib benchmark_building_lod_locality -- --ignored --nocapture
# Generate saves with METRUM_BUILDING_LOD_FIXTURE_DIR set, as in RENDER-07 above.
cd ..
godot --path godot --script res://tests/building_lod_test.gd -- --asset-editor
godot --path godot --script res://tests/building_window_test.gd -- --benchmark-windows
godot --headless --path godot --script res://tests/asset_editor_preview_test.gd -- --asset-editor
godot --headless --path godot --script res://tests/asset_colour_schemes_test.gd -- --asset-editor
```

### Window light spill — RENDER-10

The shared gameplay/world-editor/asset-editor environment enables Godot Forward+ SSIL
(screen-space indirect lighting), with a **6 m radius** and **1.0 intensity**. Visible window
emission now illuminates nearby terrain, site ground and building surfaces. It uses the
rendered emission, so existing dusk, bedtime, wake and abandoned-building schedules also
control the spill without any additional per-building CPU updates or light nodes.

Terrain and site-ground shaders replace `ambient_light_disabled` with zero-valued
`IRRADIANCE`/`RADIANCE` overrides. This preserves their authored day/night ambient floor
and excludes duplicate environment ambient/reflections while allowing SSIL to reach them.
Standard building materials already receive indirect light. No asset re-export is needed.

This is approximate indirect illumination, **not persistent off-screen lighting**. Sources
must be visible in the screen buffers; hidden/off-screen windows and transparent surfaces
outside those buffers cannot contribute. Camera movement can reveal/fade spill, and the
previous-frame history takes a few frames to settle. It does not create projected window
shadows or replace a future authored local-light system. See
[Godot's SSIL contract](https://docs.godotengine.org/en/4.6/tutorials/3d/environment_and_post_processing.html#screen-space-indirect-lighting-ssil).

Complexity: O(render pixels × fixed quality sample count) GPU work and O(render pixels)
history buffers, independent of total city population. No simulation iteration, instance
buffer expansion or clock-driven uploads are introduced. Current upstream defaults use
half-size SSIL and quality 2. The effect also operates during daylight.
Since `RENDER-15` (2026-10-02) gameplay enables SSIL only while the sun is below
`8.35` degrees, the highest window threshold plus its fade, so no lit window ever lacks spill.
By day SSIL changed measured frames by under `0.3/255` mean and cost `1.5-1.9 ms` (M2 Pro).
Drive mode turns it off too (`SceneLighting.window_spill`): on a town street at 22:00 the frame took
`23.0` with it and `20.1 ms` without (M2 Pro, 3456x2168 at half scale), and the pictures looked the same.
`scene_lighting.gd` owns the switch; the asset editor and tests keep the resource default.

Fresh verification (2026-09-26): `window_spill_test.gd` passes on Forward+, checking a
scheduled MultiMesh emitter against both production ground shaders and a neighbouring
wall, warm spill, bedtime/daylight darkness and no duplicate ground ambient. Its terrain
capture was visually inspected. Existing rendered `building_window_test.gd` and headless
`asset_editor_preview_test.gd` pass. The terrain GPU probe's culling variant was adjusted
to the new render-mode declaration and all ten variant generators pass. Rust is unchanged;
the prior release library is reused, not rebuilt or re-tested for this rendering change.

Matched, unprofiled release-engine measurements: Godot **4.7.2**, Forward+, RX **7900 XTX**,
VSync off, one instanced emissive quad, a wall and a site-ground plane. Two alternating
before/after trials per resolution, 60 warmup and 120 measured frames each. Before uses
the original site-ground shader from `f22b8177ec1f6fc69bcb6b8e31f858450ead7064` and SSIL off;
after uses the updated shader and SSIL on. Median viewport GPU times:

| Resolution | Before, two trials | After, two trials |
|---|---|---|
| 640 × 360 | 0.030 / 0.030 ms | 0.061 / 0.061 ms |
| 1920 × 1080 | 0.107 / 0.106 ms | 0.278 / 0.278 ms |

This isolates receiver/SSIL cost; it is not a whole-city frame-time claim. No CPU simulation
worker setting affects this fixture. Reproduce the regression/current-shader SSIL off/on
benchmark with:

```sh
XDG_DATA_HOME=$ARTIFACTS/metrum-spill godot --path godot --script res://tests/window_spill_test.gd -- --benchmark-spill --capture-spill
```

### Window brightness and variation — RENDER-11

**Model → Window brightness** authors `[building].window_brightness`: finite **0–10**,
default **3.0** when absent. Zero disables that asset's window emission. This is a linear
HDR strength, not calibrated nits. It survives draft state, undo/redo, export and reopening.
The lighting popup's **Brightness multiplier (preview only)** defaults to 1 and never
changes the document. Automatic uses the saved strength multiplied by that inspection
value; Force on uses the reference tint, while Authored restores the source material.
Imported GLBs and their emissive factors remain unchanged.

Gameplay binds the saved strength once per cached part/tier/scheme material from the Rust
catalog. The vertex shader derives fixed brightness **0.85–1.15×** and a narrow warm-white
tint range around linear `[1.0, 0.76, 0.52]` from the already stable schedule values.
These cosmetic variations are independent of clock/camera/LOD and simulation RNG. All
parts of a building agree; save/load restores the same result given the same installed
assets. No new instance floats, material groups, saved instance fields or per-frame CPU
work are added. Extra shader work is O(1) per vertex; the varying changes from scalar to
RGB radiance. This still controls whole buildings, not individual rooms.

The shared environment uses **ACES tonemapping** with its white at 4 (AgX before 2026-12-23), plus
normalized glow at **0.15 intensity**, **1.5 HDR threshold**, and zero all-surface bloom.
Only sufficiently bright surfaces bloom. SSIL remains responsible for illumination of
surrounding geometry, with the visibility limitations in `RENDER-10`. These environment
changes also affect daylight: the inspected sky is slightly less saturated. Bloom adds
screen-resolution-bounded GPU passes, with no city-population traversal.

Fresh verification (2026-09-26): release Rust asset tests **93 pass / 1 ignored**, export
tests **21 pass**, building LOD tests **13 pass / 2 ignored**. Coverage includes absent/default,
zero/custom/max brightness, invalid/nonfinite rejection and manifest round trips. Rendered
window tests cover brightness above the default, zero emission, stable variation and
preview parity. The gameplay LOD regression checks custom brightness across all tiers and
schemes along with its existing save/load and zero-clock-upload checks. Headless editor
preview and colour-scheme regressions pass, including actual brightness-control edits,
undo/redo, export/reopen and immediate preview updates. Installed house day/night captures
were visually inspected. Release library rebuilt and deployed (SHA-256
`5368fe8e87315e028fad2437e87a26119a0b7b1b7a63ec7b7bf592b8415dbe89`).

Matched unprofiled Godot 4.7.2 Forward+ runs on RX 7900 XTX, VSync off:

- Existing 4,096-instance / 1024² material fixture, previous versus current shader with
  identical AgX/no-glow post-processing: two alternating pairs, 60 warmup / 300 measured
  frames. GPU medians **0.050 / 0.051 ms before and after**.
- Complete look, with SSIL enabled in both cases: one window quad, wall and site-ground
  plane; previous shader/Linear/no glow versus current shader/AgX/glow. Two alternating
  pairs, 60 warmup / 120 measured frames: **640×360: 0.061 → 0.077 ms** in both pairs;
  **1920×1080: 0.277/0.276 → 0.372/0.373 ms**. This is an isolated rendering fixture,
  not a whole-city frame-time claim. No simulation worker setting affects either fixture.

Source baseline is `f22b8177ec1f6fc69bcb6b8e31f858450ead7064` plus the preceding `RENDER-10`
working changes captured before implementation. Run the committed `building_window_test.gd`,
`window_spill_test.gd`, `building_lod_test.gd` and editor tests with isolated `XDG_DATA_HOME`;
matched scripts preserve the precise baseline comparisons.

### Rooms behind the windows — RENDER-117

Every lit window of a building was the same flat, almost white shape. Behind each there is now a
room, traced in the fragment shader from the view ray (interior mapping): walls, a floor, a ceiling,
a door or a picture, a piece of furniture, a lamp and curtains or a blind. No asset is authored for
it and modded buildings have it too. Cars, fences and plants share the shader and do not change.

- **Which window.** Windows are modelled as faces joined to nothing else. When a building's mesh is
  loaded, `window_rooms.gd` finds the joined groups and writes each one's middle and size into
  `CUSTOM0`, only on surfaces with an emission texture (0.7 ms for 1,400 vertices, 1.3 ms for 3,100).
  Tiers put a window at the same place, so its room stays when the tier changes. A home's
  window wider than 4.5 m or taller than 4 m is split into rooms of about 3 m. The asset editor's
  preview shows the imported mesh as it is, without `CUSTOM0`, and gets a grid of 2.4 x 2.8 m.
- **What is glass.** A grey part of the emission texture is a window. A coloured part is a sign or a
  lamp and shines as painted, as `RENDER-11` describes. So does a skylight. To keep a plain lit
  panel, give it a colour: the largest channel at least 12 % above the smallest.
- **The light.** The building's schedule still decides (`RENDER-09`); a home's rooms come on up to
  2.5 degrees of sun later and go dark up to 1.6 hours earlier than the building, and 12 % stay
  dark. In a home awake all night one room in four stays lit. A business is lit as a whole, whiter
  and more even; in one that closes (`RENDER-137`) the rooms go dark one by one up to 2.5 hours after
  the building's closing hour and come on up to 0.9 hours after its opening hour, 5 % stay lit all
  night for the cleaners and the 7 % that are always dark stay dark. `window_brightness` scales it as before, 0 is off. Windows are darker
  than they were, so the light keeps its colour, and they light the ground less too (`RENDER-10`).
- **By day** the room gives back 0.8 of the daylight on the pane (`ROOM_DAYLIGHT`; 0.3 until
  2026-12-27, too dark to see into), under a smooth reflecting glass that leans a little differently
  in each window.
- **From afar** a room goes over into its mean colour while a pixel grows from 5 to 22 cm on the wall.

Measured at 23:00 with rooms on and off in turn in one run (M2 Pro, 1600x1000 at full scale, about the
player's pixel count): **17.25 against 17.06 ms** a few metres from a house wall, **22.1 against 22.1 ms**
over a street of houses. `window_rooms_test.gd` covers the baked rectangles and that they agree
between tiers; it runs headless.

### What an asset says about its windows — RENDER-118

By default the game picks the rooms of `RENDER-117` by the building's use: homes behind a residence,
a shop behind a business. An asset can say otherwise. **Model → Behind the windows** writes a table
of its own into `asset.toml`; **Automatic** writes nothing, and every asset without it looks as before:

```toml
[windows]
interior = "office"
```

| `interior` | Behind the glass |
|---|---|
| absent | the building's use decides |
| `home` | rooms with a lamp, furniture, curtains or a blind |
| `shop` | one room a window, shelves and machines, even light |
| `office` | rooms of about 3 m, desks with screens, cooler even light |
| `hall` | one high, deep and empty room behind each window |
| `none` | no room: an even lit pane by night, dark reflecting glass by day; for frosted glass or a stairwell |

- The word decides the look only. When the lights are on stays with the building's use (`RENDER-09`).
- An unknown word or key, or `[windows]` on anything but a building, is refused with the reason.
- `rust/sim/src/assets/asset/windows.rs` owns the table. It is checked with the manifest and kept beside
  it, not in it: the render catalogue and the editor's document read it from the asset's folder.
  Each word is a uniform of the building's materials; two assets that share a model and differ in
  the word get a mesh each, as with `window_brightness`.

**A building with an interior of its own.** Model the room and put clear glass in front of it, on a
surface **without an emission texture**. It gets no traced room and is drawn as authored by day and by
night, whatever the word says. What glows inside needs an emission texture with a colour in it (the
largest channel at least 12 % above the smallest); it shines in the building's hours. A grey one would
be taken for a window, and an emission colour without a texture is not drawn in the game.
`window_interior_test.gd` checks all but the last two on a model written as `.glb` and loaded as a pack's.

**Painted shading.** A building material whose name ends in `_vcol` is multiplied by the model's vertex
colours (`building_meshes.gd`), for age and shade that differ from panel to panel under one shared
texture. Without the ending a colour layer in the `.glb` is ignored. `building_vertex_shading_test.gd`
checks both.

The word costs nothing measurable: in the measurement of `RENDER-117`, repeated, rooms took 0.2 ms at a
house wall and 0.1 ms over the street of houses.

**Planned, not built.** Two more keys fit beside `interior` without changing files written today:

```toml
[windows]
interior = "hall"                  # what is behind every window not named below
interior_image = "interior.png"    # planned: the asset's own picture of its room

[[windows.window]]                 # planned: one window, or a group of them
material = "stairwell_glass"
interior = "none"
```

The picture would be mapped with depth into the same traced room. `window_rooms.gdshaderinc` is made for
it: `room_trace` finds where the view ray meets the room and `room_colour` alone says what is there, so
the picture takes the place of that one step. Until they are built both keys are refused as unknown.

### Solar panels on level 3 houses — RENDER-120

A level 3 house (`_level_3` at the end of its id) has arrays of four by two solar panels on its roof,
one to a home: the four detached models and the two rows. The house's model file and the pack stay as
they are.

- `solar_panels.gd` holds a table by model file name: where each array lies on the roof, which way the
  roof falls there and its pitch. The places were measured on the models, clear of chimneys and roof
  windows. A model that is not in the table, such as a block of flats, has no panels.
- `building_lods.gd` adds the panels to a copy of each tier when it loads the meshes, as one more
  surface of one shared material. They so share the house's batches, tier switches, shadow, reflection
  and abandoned look, and cost each batch of such houses one draw and nothing per frame on the CPU.
  An array has 720, 128 and 10 triangles; the third is used for all farther tiers.
- When a model's roof changes, its row in the table must follow. `solar_panels_test.gd` checks which
  houses have panels and that they lie with the roof's pitch, not that the roof is under them.

The panels are looks only: they make no power and cost nothing.

### Shared LOD policy and automatic inspection — TOOLS-05

`rust/sim/src/assets/lod_policy.rs` owns the allocation-free projection and selection functions;
`AssetLodPolicy` is a stateless Godot bridge. `asset_editor/preview_lod.gd` coordinates editor
nodes, not game state. Gameplay's spatial building renderer calls the same Rust policy.

- Project all eight corners of each part's **LOD0** bounds through its placed transform and
  the camera matrix. The metric is the larger projected width/height in render pixels,
  including viewport resolution and 3D render scale. Perspective, orthographic, aspect/FOV
  and camera offsets come from the real projection matrix. Do not use plot bounds, current
  simplified-mesh bounds or clipped-to-viewport dimensions. Near-plane intersections or
  invalid projection inputs retain LOD0; visibility/culling is a separate responsibility.
- Provisional Balanced boundaries are 512 / 256 / 128 px for four tiers; each additional
  tier halves the boundary. Equality keeps the finer tier. Performance multiplies effective
  pixels by 0.5, Quality by 2.0. The editor preview and player Graphics settings use these same
  presets; they are not asset-authored overrides. Screen extent measures size, **not mesh approximation
  error**; representative art still needs silhouette/material/emission transition review.
- Hysteresis uses a 10% margin: coarsen below 90% of a boundary, refine above 110% (equality
  refines). Large camera changes can skip directly to the appropriate tier. Explicit quality
  changes and entering Automatic reset history. Single-tier assets keep LOD0; short chains
  retain their last available tier. Selection never culls an asset or changes its shadows.
- Parts start in Automatic. Explicit tier inspection affects only that part, survives selection
  changes and does not enter the manifest. Camera transform/projection changes end temporary
  inspection on all parts and reset its hysteresis history; idle updates do not.
  Camera/quality/emission controls do not modify source assets.
  Failed tier imports retain the visible mesh with an inspector error; camera movement does
  not continually retry failed imports. Removing a tier/part clears its corresponding cache.
- Import and count geometry only on document/chain changes. All tiers are retained under the
  preview root, with only the active scene visible; material overrides are preallocated and
  source materials untouched. This editor-only cache trades memory for smooth inspection and
  is not a proposed city residency scheme. Idle checks are O(1); camera/placement changes cost
  O(P) for this document's P parts. Projection/selection are O(1) per part, allocation-free in
  Rust. No all-city scan or simulation work is introduced.

Schema scope: this step preserves the existing metre-band fields and does not silently reinterpret
them as pixels. Retire them in a coordinated manifest/editor/validator migration after art
calibration. Gameplay spatial batching/LOD groups and rendering acceptance are owned by
`RENDER-07` above. Existing meshes need not be remade for this step.

Verification commands:

```bash
cd rust
cargo test --lib assets:: -- --test-threads=1
cargo bench -p metrum_rise_checks --bench asset_lod_benchmark
cd ..
# After deploying the rebuilt GDExtension:
godot --headless --path godot --script res://tests/asset_editor_preview_test.gd -- --asset-editor --benchmark-asset-preview
```

The generated regression exercises real editor controls, automatic/forced selection, independent
part state, hysteresis, quality/FOV/render-scale/placement changes, cached imports, failed tiers,
chain edits and unchanged export metadata. Optional `--capture-preview=<temporary-directory>`
captures day, night and the automatic LOD inspector. Fixtures require no external content.

Fresh verification (2026-09-19): 65 asset/policy Rust tests passed (one unrelated, opt-in
registry benchmark ignored), all 15 export tests passed, and `cargo doc --no-deps` completed
without warnings. Headless and native Wayland/Forward+ preview regressions passed on Godot
4.7.2; economy-profile and day-cycle regressions passed too. The rendered inspector was checked
on RX 7900 XTX. This validates the preview, not finished-art thresholds or gameplay GPU cost.

Isolated unprofiled release measurement: i9-12900K, single benchmark thread (no Rayon/world), base
`35f15a5b` plus this working tree; policy SHA-256 prefix `b63d5f2368675356`, benchmark prefix
`2895c0ca0a343a17`. Criterion uses a 20 m box at 100 m, 60° perspective, 1920×1080, four tiers,
Balanced quality and previous LOD1; 1 s warmup, 2 s measurement, 30 samples. Projection plus
selection: **37.54–37.73 ns**; selection alone: **3.94–3.99 ns** (95% intervals). These exclude
Godot calls, loading, uploads and rendering. The headless generated-mesh diagnostic separately
measured 40 warmed switches at **0.003 ms mean, zero imports**. Neither result establishes
city-scale performance or a before/after gameplay improvement.

Implement the editor as a shared Godot-based tool mode with TOML manifests and `.glb` as the canonical asset format. Start implementation from the v1 contract in this document: canonical pack layout, scanner rules, `pack_id` / `asset_id` grammar, per-class `asset.toml` schemas, and the minimum preview-scene interactions required to author each asset class. Export manifest files directly into the pack output folder next to the asset files.

For buildings specifically, plot size is required asset metadata from day one. `3x3` remains only a default preset, not a design limit, and fixed `ZONING_DEPTH` is retired in favor of dynamic per-edge zoning extents. Compatibility metadata, redirect handling, workspaces, cross-pack sharing, signing, and similar ecosystem features stay in the later section until the base importer actually exists.

Parking anchors rejected by the shared Rust parking validator are marked red and labelled
with the rejection reason next to the anchor. Anchor and surface edits recheck the preview.
Road-to-driveway connection checks require a placed frontage; inspect the building in game
for those diagnostics and its valid-place count.
