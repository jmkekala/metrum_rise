# Release Builds

Release binaries for Linux, Windows and macOS are built, tested and published by GitHub Actions
([`.github/workflows/release.yml`](../.github/workflows/release.yml), `TOOLS-16`). Nobody builds
releases by hand.

## When a release is built

- Every push to `main` that changes more than Markdown or `docs/` builds and publishes a
  release. `dev` and every other branch never do: `dev` changes constantly and is for developers.
- To try a workflow change, add a test branch to the trigger temporarily and push it: it builds,
  exports and smoke-tests, and never publishes (`publish` runs on `main` only). Remove the
  trigger before the change lands. The workflow was tested this way on `ci/release`.
- A failed run can be repeated from the Actions page ("Re-run jobs"); a re-run of a released
  commit keeps its version and replaces the files.

## Versions

- A release is `YYYY.M.N` (`2026.11.1`): the UTC year and month of the build, and N counting that
  month's releases from 1. The tag is `v2026.11.1`. `tools/ci/version.sh` computes it.
- Test runs are labelled `test-<sha7>` and take no number.
- The version is stamped into `application/config/version` for the build only, so the main menu
  and the macOS bundle show it; it is never committed. The library jobs get it as
  `METRUM_VERSION`, and saves record it as `save_meta.game_build`. A local build shows and
  records `dev`. The crate version in `Cargo.toml` is not the game version and stays unchanged.
- Save compatibility is not in the number. A save records the format it was written with
  (`SAVE_VERSION` in `simulation/save/schema.rs`), and the game loads a save only at its own
  format (`SAVE-14`): every format change breaks older saves, with no migration, and a refused
  save's message names its format and the game's. The release notes derive their line from
  `SAVE_VERSION` at the release's commit and the previous release's
  (`tools/ci/release_notes.sh`): unchanged, saves still load; changed, saves from earlier
  versions will not load. Supporting older saves resumes when the game has players.
- World definitions of every format from 1 to `WORLD_DEFINITION_FORMAT_VERSION` load, so the
  notes do not mention worlds.
- Whatever their format number, saves and worlds from before the aligned grid (a 512 m terrain
  chunk, 2, 4 or 8 m cells, sides in 128 m steps) are refused with the rule they break
  (`WorldConfig::validate_stored`). No release made such a file (the grid came before the
  first release), so the notes do not mention it either.

## Pipeline

| Job | Runner | Work |
| --- | --- | --- |
| `version` | Ubuntu 24.04 | the version above |
| `shipped-packs` | Ubuntu 24.04 | the [packs that go inside every package](#shipped-packs), fetched and checked |
| `lib-linux` | Ubuntu 22.04 | `libmetrum_rise.so`; the oldest supported image keeps the glibc requirement low. Also the linked crates' licence texts (`tools/ci/third_party_licenses.py`), and the check of the [content packs](#content-packs) by the `metrum-asset` it built |
| `lib-windows` | Ubuntu 24.04 | `metrum_rise.dll`, cross-built with MinGW (`x86_64-pc-windows-gnu`) |
| `lib-macos` | macOS 15 | `libmetrum_rise.dylib`, arm64 and x86_64 merged with `lipo`, macOS 11 minimum |
| `export` | Ubuntu 24.04 | pinned official Godot editor and templates (`tools/ci/install_godot.sh`, checked against Godot's SHA512 sums), import, the three exports, the licence files, the Linux and Windows packages with `.sha256` files |
| `package-macos` | macOS 15 | the shipped packs into the exported app, ad-hoc signed again and verified, and its package |
| `smoke-linux`, `smoke-windows` | Ubuntu 24.04 | `tools/ci/smoke.sh` on the unpacked packages; Windows runs under WineHQ's Wine 11.0, pinned (Ubuntu's Wine 9.0 crashes starting Godot 4.7) |
| `publish` | Ubuntu 24.04 | `main` only: a GitHub Release with the packages and notes, published only when complete |

- Rust is pinned to the version developers use (`RUST_VERSION`), Godot to `GODOT_VERSION`.
  Libraries are built `--locked` and without debug info.
- Godot exits 0 even when an import or export logs errors, so the export job fails on any `ERROR`
  line itself. A file that an autoload script preloads (a font, a shader) needs its `.import` file in
  git: without it, a clean checkout's first import compiles the script before it knows the file's
  importer, and logs errors.
- Only GitHub's own actions are used, each pinned to a commit.

## Packages

| File | Contents |
| --- | --- |
| `MetrumRise-linux-x86_64.tar.gz` | `MetrumRise/` with the executable, `MetrumRise.pck`, the library and `packs/` |
| `MetrumRise-windows-x86_64.zip` | `MetrumRise/` with `MetrumRise.exe`, `MetrumRise.pck`, the DLL and `packs/` |
| `MetrumRise-macos-universal.zip` | `Metrum Rise.app`, bundle ID `com.metrumrise.game`, ad-hoc signed, with `packs/` in its `Contents/Resources` |

- Every package also carries `LICENSE.md` (GPL version 3), `CREDITS.md` and
  `THIRD-PARTY-LICENSES.txt`, beside the executable or, on macOS, beside the app in the zip
  (`TOOLS-31`). See [Licence files](#licence-files).
- The macOS bundle ID is fixed: a change makes macOS treat the game as a different app.
- Builds are unsigned. Windows shows SmartScreen (More info → Run anyway). macOS blocks a
  downloaded copy ("Apple could not verify…") until the player picks Open Anyway under System
  Settings → Privacy & Security; only signing and notarization through a paid Apple Developer
  account would avoid that.
- macOS minimums are Godot 4.8's for the Forward+ renderer: macOS 13 on Apple silicon, 12 on Intel
  (its Intel template starts from 11, where only the OpenGL fallback runs, which cannot draw the
  terrain). The templates hold one executable for each architecture, and the `universal` preset
  joins them.
- The Windows minimum is Windows 10 (64-bit): Rust has required it for `x86_64-pc-windows-gnu`
  since Rust 1.78.
- Players keep saves and packs in `user://`, so an update replaces only the game folder.
- About 500 MB compressed per platform; 4K textures in `assets/textures/general` are most of it.
  The shipped vegetation pack adds about 90 MB (336 MB unpacked).
- Buildings and music are in no package: the game downloads them ([content packs](#content-packs)).
  Other packs are shared as `.metrum.zip` (`TOOLS-09`/`TOOLS-10`).

## Content packs

The game ships no building pack (`TOOLS-32`) and no music. Its main menu offers to download them
from the project's web server and installs them
([design](asset_editor.md#downloading-packs-in-the-game--tools-85), `TOOLS-85`); a release attaches
no packs (until 2027-01-02 it attached the building pack, `TOOLS-59`).

- `tools/ci/content_packs.txt` lists each pack: id, version, HTTPS URL, the archive's SHA-256 (the
  `.metrum.zip.sha256` the editor writes on export), its size in bytes and the title the window
  shows. The game compiles the list in and checks every download against it, so a list change
  reaches players with the next release. A Rust test refuses a malformed list.
- `tools/ci/fetch_packs.sh` (in `lib-linux`) downloads each over HTTPS only and fails the run
  when the SHA-256 or the size differs from the list, when the archive is not one root folder named
  after the pack, when `pack.toml` names another id or version, when a file misses the pack's
  `checksums.sha256`, when `metrum-asset check` blocks an asset, or when a pack has neither assets
  nor a `music.toml`. So no release offers a download that fails. Nothing is uploaded or attached;
  the notes name the packs the game offers.
- A published file never changes, moves or disappears: every released game downloads the URL it was
  built with, and a released commit's re-run does too. A new pack version is a new file name and a
  new line, and that commit builds a release.
- To update a pack: export it from the editor (Validate & export), upload both files under a new
  name, then change its line to the new version, URL, SHA-256 and size (`stat -c %s`).
- Not covered in CI: the download and the installing in the exported game.

## Shipped packs

The vegetation pack goes inside every package (`VEG-54`), so the plants come with the game
([where the game looks](terrain.md#vegetation-packs--veg-54)).

- `tools/ci/shipped_packs.txt` pins it as `content_packs.txt` lists the downloaded packs (without size and title), and the same
  hosting rules hold. `tools/ci/fetch_packs.sh --shipped` makes the same archive checks but
  `metrum-asset check` (the pack has no assets) and leaves the pack unpacked. The smoke test
  proves that the exported game draws from it.
- Without a pinned vegetation pack the job fails with "no vegetation pack pinned" and nothing is
  released.
- To pin or update it: upload `vegetation-high-<version>.metrum.zip` (one root folder
  `vegetation-high`, with the version in its `pack.toml`) under a new name, then write the line
  with its URL and SHA-256.
- A file added to a signed macOS app breaks its signature, and macOS then calls a downloaded copy
  damaged, so `package-macos` signs the app again. It runs on macOS for `codesign`.

## Licence files

The game is `GPL-3.0-or-later`, and the engine and the Rust crates in the library are under MIT,
Apache-2.0, BSD, Zlib, MPL-2.0 and similar licences that require their texts and copyright
notices to travel with a binary. `THIRD-PARTY-LICENSES.txt` holds them, in two parts:

- Godot's licence, the copyright notices of its bundled components and the licence texts they
  name. `tools/ci/godot_licenses.gd` reads them from the pinned editor (`Engine.get_license_text`,
  `get_copyright_info`, `get_license_info`), so they match the Godot version that exported.
- The licence and notice files of every crate reachable from the game crate through normal
  dependencies, on all platforms, read from the sources Cargo downloaded
  (`tools/ci/third_party_licenses.py`). Development and build-only dependencies are not linked
  and are left out. Identical texts are printed once.

A crate that ships no licence file gets the standard text of its declared licence, from the
script (MIT) or `tools/ci/license_texts/`, with its authors and repository. The job fails when a
crate has neither, so a new dependency cannot ship without a notice: add the missing standard
text there.

The same script checks every linked crate's declared licence against its `ACCEPTED` list, the
licences that may be combined with `GPL-3.0-or-later`. A crate passes when one alternative of its
licence expression is accepted in full; a crate with no declared licence fails. The release job
runs the check before it writes the file, and `./run.sh --test` runs it alone (`--check`), so a
new dependency with an unfit licence fails on `dev`. Add a licence to the list only after
checking it against the FSF's list of GPL-compatible licences.

The source code that the GPL requires is the repository at the release's tag; `CREDITS.md` says
so. Assets stored in Git LFS are not in GitHub's automatic source archives, only in a clone.

## Exported-game rules

An exported game has neither the repository nor raw `res://` files (`TOOLS-15`):

- Runtime Rust embeds shipped data with `include_str!`; `env!("CARGO_MANIFEST_DIR")` paths are for
  tests and benchmarks only.
- A file that scripts read raw (`GLTFDocument.append_from_file`, `Image.load_from_file`,
  `FileAccess`) imports as `keep`; a non-resource file it needs (the walker and bicycle `.bin`
  buffers, the sounds' `event.cfg`) goes in the presets' include filter. The gate's
  `files_read_raw_reach_an_exported_game` checks bundled packs, keep-imported glTF models and
  the sound settings.
- Start-up setup installs `res://bootstrap/` without `.import` sidecars and brings a changed
  bundled pack or world to a profile holding the game's untouched older copy; a copy the player
  changed stays theirs (`TOOLS-17`,
  [rules](asset_editor.md#bundled-packs-and-worlds-after-an-update-tools-17)). The bundle's
  digests are compiled in from `godot/bootstrap/manifest.sha256`: a change to a bundled pack or
  world regenerates it in the same commit, or the gate's manifest test fails and the update
  would reach no player; a changed pack also raises its `version` (`TOOLS-47`). The receipt `user://bundled.toml` lies outside `mods/` and `worlds/`, and
  no staging sibling survives a start, so the smoke test's byte comparison holds.
- A release bundles no building pack (`TOOLS-32`); the game downloads it
  ([content packs](#content-packs)). The Kenney building pack is test-only under
  `godot/tests/mods/`, which the presets' `tests/*` exclude filter keeps out of every export.

## Smoke test

`tools/ci/smoke.sh linux|windows <game-dir> <bootstrap.sha256>` runs each bundled world on a fresh
profile, with `tools/ci/smoke_driver.gd` injected as an autoload through `override.cfg` (release
templates ignore `--script`). The driver starts a new game as the main menu does. A world passes
when:

- the driver reports a real `SimulationNode` in the gameplay scene, and a vegetation pack drawn
  (the fresh profile has none installed, so it is the shipped one);
- the log has no `ERROR` or `WARNING` line;
- the first-run packs and worlds match the export job's `bootstrap.sha256` byte for byte, with no
  Git LFS pointer files;
- the install receipt `user://bundled.toml` names every bundled pack and world as the game's, at
  the digest of its installed copy, so the manifest compiled into the library matches the
  exported bundle;
- `LICENSE.md`, `CREDITS.md` and `THIRD-PARTY-LICENSES.txt` are beside the executable.

Then the update case (`TOOLS-49`) starts the first world once more on a profile made from the
first passing fresh one as an older release would have left it: the first bundled pack with a
file changed, one added and one removed, the started world with other bytes, both recorded in a
receipt at those older digests; and the second pack edited by the player, recorded at an older
bundled digest. It passes when the game's entries end byte-equal to `bootstrap.sha256`, the
edited pack is unchanged, and the receipt records the bundle's digests with the edited pack as
the player's. The script computes a pack's digest with `find`, `sort` and `sha256sum` (the line
format of `assets/bundled.rs`), so no old release or extra tool is needed.

The smoke jobs check out only `tools/ci`, so a path baked in at compile time cannot resolve. A run
took well under a minute per platform with the two fresh starts; the update case adds a third
start of the small `test` world. Locally, hide the checkout the same way (for example with
`bwrap --tmpfs <checkout>`) and keep Godot on an isolated profile.

Not covered in CI: macOS (no Mac runner smoke test yet), real Windows, GPU rendering, and play
beyond starting a city. A person tries each platform's package before announcing a release.

First manual check (2026-11-11, test packages of runs 42878759282/42885365956): on an M2 Pro the
macOS package's checksum, bundle ID, universal executable and library, ad-hoc signature
(`codesign --verify --deep --strict`) and this smoke test ported to macOS passed for both worlds
on arm64 and for `test` under Rosetta, and the game played in a window. The Windows package ran
and played on Windows. Test builds show version `1.0.0` on macOS because `test-<sha7>` is not a
valid bundle version; `main` builds carry `YYYY.M.N`.

## When Godot or Rust changes

- New Godot: update `GODOT_VERSION` and the version in `readme.md`, and commit the keys the new
  editor adds to the `.import` files (4.8: `VEG-43`).
- New Rust for development: update `RUST_VERSION` and the version in `readme.md` in the same change.
