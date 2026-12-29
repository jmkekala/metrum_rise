# Credits

## Authors

The people below wrote Metrum Rise and hold the copyright in it.

- Juha Kekalainen
- Veeti Reis

Copyright © 2026 the Metrum Rise authors.

Metrum Rise is free software under the
[GNU General Public License, version 3 or later](LICENSE.md) (`GPL-3.0-or-later`).

The project was licensed under `GPL-2.0-only` until 2026-11-20. On that date all authors
agreed to relicense it under `GPL-3.0-or-later`.

## Original assets

Models, textures and icons made for Metrum Rise are original work. Models and textures are
under CC BY 4.0 unless the folder says otherwise; the scripts that generate them are code,
under `GPL-3.0-or-later`. Each asset folder has a `credits.txt` with the exact terms:

- [Road signs](godot/assets/models/road_signs/credits.txt): sign faces are public domain
  (Republic of Finland, via Wikimedia Commons); the geometry is original.
- [Street lights](godot/assets/models/street_lights/credits.txt)
- Trees, shrubs, hedges, flowers, rocks and tree impostor atlases come in the vegetation pack
  (`packs/vegetation-high/` beside the game), whose terms are in its
  `vegetation/trees/credits.txt`, `vegetation/landscape/credits.txt`,
  `vegetation/rocks/credits.txt` and `vegetation/impostors/credits.txt`.
- [Garden and yard plants](godot/assets/models/vegetation/garden/credits.txt): the red currant
  and the apple tree from the Metrum Rise models repository.
- [Road textures](godot/assets/textures/road/finnish/credits.txt)
- [Terrain wall concrete](godot/assets/textures/general/kivijalka_betoni/credits.txt): the
  `kivijalka_betoni` plinth kit's texture set from the Metrum Rise models repository.
- [Vehicles](godot/bootstrap/mods/vehicles/pack.toml): the bundled `vehicles` pack's cars and
  trucks, built in the Metrum Rise models repository; CC BY 4.0, as its `pack.toml` states.
- [Hospital](godot/bootstrap/mods/healthcare/pack.toml): the bundled `healthcare` pack's building,
  made with the Metrum Rise models repository's kits; CC BY 4.0, as its `pack.toml` states.
- [Street sweeper](godot/bootstrap/mods/upkeep/pack.toml): the bundled `upkeep` pack's vehicle,
  modelled for the game; CC BY 4.0, as its `pack.toml` states.
- [Water scooter](godot/assets/models/water_scooter) and [people](godot/assets/models/people): built from
  nothing by `tools/water_scooter_model.py` and `tools/people/`, scripts written with the help of AI models.
- [Kuopio test pack](godot/tests/mods/kuopio-test/pack.toml): a frozen copy of sixteen Kuopio
  buildings from the Metrum Rise models repository, used by tests only, not in release packages;
  CC BY 4.0, as its `pack.toml` states.
- Kuopio building pack (`kuopio`, the `.metrum.zip` attached beside each release, pinned in
  [`tools/ci/content_packs.txt`](tools/ci/content_packs.txt)): buildings from the Metrum Rise
  models repository; CC BY 4.0, as its `pack.toml` states.

## Third-party assets

- Kuopio map: contains data from the National Land Survey of Finland, Kuopio height model and
  Topographic Database, retrieved 2026-04-19. Licence: CC BY 4.0.
- Kuopio map, 18,432 m import (`tools/import_dem_world_definition.py`): contains data from the
  National Land Survey of Finland Elevation model 2 m (`Korkeusmalli 2 m`, 25 sheets around
  Kuopio, retrieved 2026-04-19) and Topographic Database hydrography (lakes, river areas and
  shoals from the open topographic data service, retrieved 2026-04-17). Licence: CC BY 4.0, the
  National Land Survey's open data licence; the downloaded files carry no licence text, so this
  was not confirmed from the files themselves. Its peat ground: Topographic Database swamps and
  paludified ground (`suo`, `soistuma`), 11/2026, and `maps/raw/Kuopio/peat_joined.geojson`, areas
  derived from them that join neighbouring swamps. Licence: CC BY 4.0.
- Music: the bundled `music` pack's songs, unchanged, from
  [Scott Buckley's library](https://www.scottbuckley.com.au/library/). Licence:
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)
  ([terms and sources](godot/bootstrap/mods/music/music/credits.txt)).
  - 'Castles in the Sky' by Scott Buckley - released under CC-BY 4.0. www.scottbuckley.com.au
  - 'Reverie' by Scott Buckley - released under CC-BY 4.0. www.scottbuckley.com.au
  - 'Growing Up' by Scott Buckley - released under CC-BY 4.0. www.scottbuckley.com.au
- Parcel test blocks (`rust/sim/tests/data/parcels/`, used by tests only, not in release packages):
  299 block outlines of Kuopio, Tampere, Espoo and Helsinki with their street edges, and results
  derived from them. Contains data from the National Land Survey of Finland Cadastral Index Map,
  12/2026, and Topographic Database, 11/2026. Licence: CC BY 4.0.
  packages. Licence: CC0 1.0.
- [Open Sans](https://github.com/googlefonts/opensans) SemiCondensed (the building inspector's
  card): copyright 2020 The Open Sans Project Authors. Licence: SIL Open Font License 1.1
  ([text](godot/assets/ui/fonts/OFL.txt)).
- [ambientCG](https://ambientcg.com/view?id=DaySkyHDRI059B): Day Sky HDRI 059 B. Licence: CC0 1.0.
- [CGBookcase](https://www.cgbookcase.com/textures/grass-01): Grass 01. Licence: CC0 1.0.
- [Poly Haven](https://polyhaven.com/). Licence: CC0 1.0.
  - [Concrete Layers 02](https://polyhaven.com/a/concrete_layers_02)
  - [Asphalt 04](https://polyhaven.com/a/asphalt_04)
  - [Clean Asphalt](https://polyhaven.com/a/clean_asphalt)
  - [Withered Grass](https://polyhaven.com/a/withered_grass)
  - [Dark Rock](https://polyhaven.com/a/dark_rock)
  - [Forest Ground 06](https://polyhaven.com/a/forest_ground_06)

## Third-party software

- [Godot Engine](https://godotengine.org/): MIT licence.
- [godot-rust (gdext)](https://godot-rust.github.io/): MPL-2.0.
- [SQLite](https://sqlite.org/): public domain.
- Rust crates under the MIT, Apache-2.0, BSD, Zlib and MPL-2.0 licences. The complete list
  with versions is in [`rust/Cargo.lock`](rust/Cargo.lock).

Release packages carry the full licence texts of the engine, its components and the crates in
`THIRD-PARTY-LICENSES.txt`. The source code of every release is at
<https://github.com/jmkekala/metrum_rise>, under the release's tag.

## Atmosphere

The Rust atmospheric integration adapts the [SkyAtmosphere reference](https://github.com/sebh/UnrealEngineSkyAtmosphere)
for “A Scalable and Production Ready Sky and Atmosphere Rendering Technique”.

MIT License

Copyright (c) 2020 Epic Games, Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
