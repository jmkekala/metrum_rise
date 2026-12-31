# Agent tools

The command-line tools agents use instead of writing per-round scripts (`TOOLS-52`, `TOOLS-54`).
Read this page at the start of a round. None of them needs Godot except the stills and editor
commands of `tools/game.py`, and none ever reads or writes the player's Godot profile, packs or
saves: work on copies.

## Which tool

| Task | Command |
|---|---|
| A street of a given grade with assets on lots, saved | `metrum-game scene SPEC --out DIR` |
| The steepest street an asset builds on (a grade sweep) | `metrum-game place --asset DIR\|ID` |
| A benchmark city or a scene run on, cars parked, walkers set at given points of their walks | `metrum-game scene SPEC` with `city` and `ops` |
| What a save holds: buildings and pads, every free lot's verdicts, walked ways, yard walks, terrain tiles, the ground under a road, the parcel book's free and built parcels | `metrum-game query SAVE KIND` |
| Land zoned by frontage lines and one building on an exact free parcel (by its key or a point in it) | `metrum-game scene SPEC` with the `zone` and `place_parcel` operations |
| What moves: agents by state and phase, their trips and quotes, the `SIM-02` day fingerprint | `metrum-game query SAVE agents\|trips\|day [--at T]` |
| What the causes of a household's happiness measure over days of a save (`CIV-03`), and the score they would give | `metrum-game query SAVE happiness [--days D] [--trip A:B:C,...]` |
| Camera views of a save for stills | `metrum-game views SAVE` |
| A product set to compare two builds | `metrum-game product FILE --out DIR` on each build; `tools/game.py compare` |
| A model's bounds against the game's import | `metrum-game bounds --packs LIST --against FILE` |
| Stills, sheets and pixel differences | `tools/game.py stills shoot\|sheet\|diff` |
| The real asset editor's Validate & export on a pack copy | `tools/game.py editor validate\|export` |
| A copied asset's own thumbnail, captured by the real editor into a pack copy | `tools/game.py editor thumbnail` |
| An own route for a parking spot the lot check rejects | `metrum-asset route BAY propose` |
| Builds, worktrees, the round's chain of jobs, waiting | `tools/game.py build`, `worktree`, `chain`, `status`, `wait` |
| An asset's checks, edits and plan image (`--solids`: the model's ground solids) | `metrum-asset check\|plan\|<edit>` |
| An asset's generated plot on five sample parcels, as the game lays it out (`PARCEL-13`) | `metrum-asset plot` |
| Two pack copies' checks side by side (before and after an edit), with each asset's ways | `tools/game.py compare asset-check A B --tag T [--pair OLD=NEW]` |
| A turned model and its entrance; an asset's upgrade family | `metrum-asset part PART --yaw DEG --carry main`; `metrum-asset asset-set FAMILY` |
| The steps before a building's door, measured from its model (`RENDER-149`) | `metrum-asset door-steps ASSET\|PACK [--write]` |
| The chimneys of a building's models, from the models' facts (`CIV-07`) | `metrum-asset chimneys ASSET\|PACK --models DIR [--write]` |
| A pack's version | `metrum-asset pack-version PACK [VERSION\|major\|minor\|patch]` |
| A fence piece or a back-yard prop drafted from its model's facts into a pack (`PARCEL-13`) | `metrum-asset line-draft PACK MODEL...`; `metrum-asset yard-draft PACK MODEL... [--front] [--use SET:SLOT]...` |
| Every asset's grade sweep on two pack copies, the cells the new one refuses | `tools/game.py compare place A B --tag T [--pair OLD=NEW]` |
| The frozen test pack written from a copy of the live Kuopio pack (a refresh is its own round, on the user's word) | `tools/game.py packs freeze --from COPY --tag T` ([frozen test pack](#frozen-test-pack-tools-57)) |
| A branch's `SIM-02` day fingerprints against dev's, no control build | `tools/game.py compare sim02 --base recorded --branch T` |

If no tool answers your question, extend the tool on your branch ([below](#extending-the-tools))
instead of installing a probe or writing a script.

## metrum-game

A `[[bin]]` of the crate (`rust/game/src/bin/metrum_game.rs`, the code in
`rust/game/src/nodes/sim/game_cli*`). It drives the simulation only through the mutators the fixtures
use and holds no game rule of its own; the street builders are the hillside fixture's
(`nodes/sim/core/street_scene.rs`), shared with the tests.

```bash
cd rust && cargo build --release --bin metrum-game   # target/release/metrum-game
metrum-game help
metrum-game <command> [arguments] [--json] [--out FILE] [--quiet]
```

**Packs.** `test` is the hillside fixture's one asset of every shipped kind and `test:setback`
its setback versions, read from the [frozen test pack](#frozen-test-pack-tools-57) embedded in the
binary (manifests and LOD0 bounds, no models). Anything else is a path: a pack folder (with
`pack.toml`), such as `godot/tests/mods/kuopio-test` itself, a mods folder of packs, or a manifest
mirror file (`{"assets": [{"pack", "manifest", "bounds"}]}`).
Pack folders are read directly, each part's imported bounds from its LOD0 model through
`glb_bounds` (the asset tool's reader, written to match the game's import). A path inside the
player's Godot profile or `~/.config/godot` is refused with status 4: copy the packs first. In
the examples `$COPY` is such a copy and `$ARTIFACTS` an output folder ([README](README.md)).

| Command | Example | Answer |
|---|---|---|
| `scene SPEC --out DIR [--name N]` | `scene specs/climb08.json --out $ARTIFACTS/saves` | `N.sqlite` (saved at time 0), `N.scene.json` (a row per lot, a `stage` row per operation), `N.side.json` (packs, the clock's sampled departures, time); prints a line per lot and operation. Since `PARCEL-12` round p12-F3 a lot is a station on parcels: a zoned asset's Street stroke of its land use 12 m off the centreline, centred on the station, 1 m longer than the asset's need (never shorter than the profile's building rectangle), then the asset on the free parcel holding the station's point (`street_scene::place_on_free_parcel`; the row's `parcel` names it), or on the joined plot growth gives over it when the need is wider than one parcel of the stroke (a row house); an explicit asset through its tool; a `row`'s lots are spaced by their strokes ([parcels](parcels.md#22-removing-the-old-zoning-parcel-12)) |
| `place --asset DIR\|ID [--packs L] [--climb A:B:STEP\|LIST] [--across LIST] [--sides both\|1\|-1] [--along M]` | `place --asset $COPY/kuopio/assets/building.industrial.food_processing_factory_1` | a row per cell (climb, across, side): verdict, reason, pad, setback ramps; the summary's `steepest_built` and `first_refusal`. A zoned asset stands on its station's free parcel as in `scene` (since round p12-F3: a house or shop on its recipe's generated plot, so an authored site of a spawned asset is no longer swept; explicit assets keep theirs) |
| `query SAVE summary\|buildings\|lots\|ways\|yards\|tiles\|tiles_gl1\|tiles_gl2\|agents\|trips\|day\|plants\|edges\|ground\|parcels\|land\|paving\|stores\|shoppers\|standing\|lamps\|happiness [--packs L] [--free-lots] [--bulldoze I,J] [--at DAY:HH:MM\|+H] [--speed S] [--box X0,Z0,X1,Z1] [--bits] [--all-blocks] [--zoned-blocks]` | `query $COPY/dump.sqlite lots --packs $COPY/mods --free-lots --where verdict!=ok` | rows of the kind; `summary` the save's totals and its shape (`TOOLS-57` TP3: `by_asset`, `lanes`, `junctions`, usable parking `places`, `docks`) and `cut_off_jobs`, the `adults` without a job and the open `jobs` with no way on foot between them (`UI-26`); `lots` is every candidate of every free lot with its site verdict and its lot's (`lot_verdict`: `ok` when a candidate stands, else the first candidate's refusal, why a free lot or free parcel stays empty; `refused_lots` in the summary; `PARCEL-11` T3; a free parcel's `lot_verdict` is the one `free_parcel_refusal` gives it, the zoning tool's reason line, round X1; the cell lots' rows remain only on a cells' city until round Z1); since round NP1 a free parcel's row also names its plot (`parcels`: the free parcels' keys, the row's own alone or the joined plot it names with the row's first, round NP2) and, refused, its `cause`: the refusing `step` (`recipe`, `need`; `alone_no_pick` or `alone_pick_elsewhere` for a `noplot`: the wanted rectangle fits the parcel alone nowhere by the placement's fit (a generated plot's along one street since round NP2), and the parcel names no plot of the block's order for the need, whose first plot, `pick`, is none or named by another parcel; `one_street` or `fit` for a `NoFit`: it fits by the fit at the street but not by a generated plot's fit along one street; then `street`, `sidewalk`, `overlap`, `driveway`, `site`, `asset`), the wanted rectangle `want_mm` and for a fit's step what the plot offers (`fit`: `area_m2`, the greatest width at the wanted depth and depth at the wanted width by the fit at the street, `widest_mm` and `deepest_mm`, the same along one street, `street_widest_mm` and `street_deepest_mm`, the greatest width on any edge's line, `any_widest_mm`, and each frontage run as `[edges, length, longest edge, chord]` in millimetres); the summary's `joins` lists every joined plot of every zoned block for each asset of its land use, picked or not (`block`, `land_use`, `asset`, `key`, `parcels`, `fits` by the placement's fit and `sound` by the join's own tests, `picked`, and since round NP2 its place in the block's `order` for the need, the `name` parcel's key it is offered at and whether growth `offered` it there: the first of the order with a name that stands, when no single parcel holds the need; the placement's `verdict` on it with its `step`, or `norect`, and `fit`), all read through the game's own fit, pick and placement code ([parcels](parcels.md#10-joined-plots)); `yards` every building place's yard walk to its door (`PARK-40` W3: building, anchor, points, metres as priced); `buildings` carries each pad's `outline` and its `households` of `places` (`TOOLS-57` TP2); `tiles` the town's tiles at `GL0` by payload SHA-256 with their walled pad sides' counts, `tiles_gl1`/`tiles_gl2` the same tiles at those levels (`TERRAIN-84`); `plants` each building's yard hedge modules and planting-area plants as the save records them, with how many stand inside its parts' boxes and its garden members as `[name, x, z]` (`garden`, `VEG-41` round V41c), and `edges` its paving's kerb and flush stretches and metres (derived by the binary's own code, so each build answers its own) with the metres inside the boxes (`BUILD-06` F3); `ground` (needs `--box`) each `GL0` lattice point of the box as baked and as queried with the road over it, the summary counting the points whose ground stands above a road outside a grounded road's footprint (`above_road`: a bridge deck the ground reaches, `TERRAIN-90`) and those where bake and query differ; `parcels` the parcel book as the loaded game holds it (`PARCEL-08` round G3, `PARCEL-09` round F2): a row per frontage line (`kind` `line`, its `line` id, `value` and `points` in world metres), per free parcel of every zoned block (`kind` `free`, its `block`, its `parcel` key, its `cut` (the least land use of the cut that made it), its `land_use` by its zoned frontage or null, its `polygon` in world metres and `area`) and per built parcel (`kind` `built`, its `built` id, `land_use`, `generation`, `polygon` and the `building` on it), the summary counting `lines`, `painted_blocks` (the zoned blocks), `free_parcels`, `zoned` and `built_parcels`; since the review of 2026-12-09 ([parcels](parcels.md#2024-review-the-splits-oddities-of-2026-12-09)) also a row per zoned block (`kind` `block`: its `land`, its `outline` in world metres with each edge's `kind` and street `side`, its `sides` with their keys and dead-end flags, its `zoning` per side as `[start, end, value]` in millimetres along the side, its `cuts` with each cut's `zoned_m`, the land the kernel was `given` (the copy whole for the strips, the reach's roots for the box split) and `no_parcels`, and its `input` in the block's integer frame, enough to cut it again in a test) and per piece of its land in no parcel (`kind` `unparcelled`, `parcels::frontage::unparcelled`: its `polygon`, `holes`, `area`, `perimeter`, `mean_width` (`2A / P`), its boundary on the block's outline in metres by what the outline is there (`fronts`: `zoned`, `unzoned`, `curb_return`, `land`) and `why`: left by a cut that was given the land (the strips' claim at their depth, the box split's roots), zoned frontage given to no cut, unzoned frontage, or behind the zoned land), the summary counting the `blocks`; with `--all-blocks` (round CL2, [parcels](parcels.md#35-large-land)) a `block` row for every block that can hold parcels as well, zoned or not, each row with `zoned` (an unzoned block's row has no zoning, no cuts and no `unparcelled` rows), so a change to the block maker can be counted block by block: since round U2b (`PARCEL-39`, [parcels](parcels.md#2032-design-the-zoned-land-as-the-block-parcel-39)) the store's closed blocks and the book's zoned blocks of open land (a block row of open land carries `parted`: made by rule 7's fall-back); since round U4 the store makes no block of large land (its curb is the zoning tool's and the outlines'), so the rows are the same; `--zoned-blocks` (round U1) is a no-op alias since round U2b: the book holds the zoned blocks, so the rows without it are the maker's; `--box` keeps the lines, blocks and parcels whose bounds meet it; `land` (`PARCEL-42` round UN1) is the land each standing building holds against what it needs: a `built` row per building of the parcel system (its class, its land's area, width along its street and depth by its facing, front and side frontage, polygon, what the land is of the free cut made from nothing with the same lines: `single`, `joined2`, `joined3`, `lot` for part of one parcel, `other`; its `need` rectangle, growth's own; the `excess` of each), a `free` row per zoned free parcel and a `taken` row per taken land; the summary per land use holds the spreads of the excess, what it is made of (`excess_width_by_m`: the join, a corner parcel, one parcel, a lot), its area beside and behind the need, the buildings whose excess is at least the profile's width (`rests_at_profile`, the width test of a lot at a landing) and two upper bounds of the buildings the same frontage would hold; `paving` (`PARCEL-42` round YD1, [parcels](parcels.md#2136-design-round-yd1)) is what covers the land of each building on a generated plot and how smooth its ground is: a row per building on a built parcel whose land use has a recipe, its land sampled on the `GL0` lattice (0.5 m) and split into `building_m2` (its wall boxes), `paved_m2` (a site surface outside them), and the rest by its ground (`unpaved_pad_m2`, `unpaved_graded_m2`, `unpaved_natural_m2`), with `paved_share` of the land less the building; per zone (`pad`, `front`: before the pad's front edge within its extent across, `around`: the rest) the graded ground and the base terrain each with their height range, the largest difference between lattice points 0.5 m, 1 m and 5 m apart, the steepest `slope` and the sharpest `bend_1m` (a point's distance from the straight line between its neighbours 1 m either side); and `street`: the run from the pad's front edge to the street line, the road's top before the land less the pad's height before the pad and over the land's whole width, and the fall an eased setback ramp of that run holds within placement's cap; `grading`: the recipe rectangle's and the pad's areas, how far from the pad the graded ground reaches and its greatest height there, the drawn ground 0.1 m outside the pad's outline (`edge_rise_m`, `edge_fall_m`: a wall's step) and each side's greatest distance from the pad's height (`off_pad_height_m`: `front`, `back`, `left`, `right`); `neighbours`: the other pads within 24 m with the gap, the height difference and the wall the gap's 1:2 bank leaves; in `areas` also `level_joined_m2` (unpaved ground within 25 mm of the pad's height that joins the pad) and `rule_share` (the paved share with it paved); the summary sums the areas and keeps each zone's worst per class; since round YD2 ([parcels](parcels.md#as-built-rounds-yd2-and-yd3)) a shop's or factory's row carries `yard`: the sides its site paves (`site`: 1 the front, 2 the back, 4 and 8 the side lines of the pad's box, 16 the whole land) and what the rule (`smooth`) and the first design's 25 mm test (`level`) would pave there, and the summary's `yards` counts per class the plots paved on all four sides, some and none under each test, the neighbouring pairs (two lands sharing a line of at least 1 m) that differ in whether that line is paved, and of the pairs facing one street those that differ in the front; three graded point queries a lattice point, so a town of 60 buildings takes about a minute in a debug build; `stores` (`ECON-22`) a row per commercial store or service store with what the published census claimed for it (`customers`, `claimed` units, the claims' mean and longest straight line from home to door) beside its funded jobs, workers and stock and the units it holds by account tag (`held_by_tag` as `[tag, units]`, `ECON-36`), the summary with the book's `claim_work` and the census's `claim_passes`; `shoppers` a row per housed household with its census claims as `[owner, resource, units, tag]` (the tag: the claim pass that first claimed the account in the census, 255 for a whole claim of the staffing sweeps, `ECON-36`), its `claimer` (the store its restock tries first, `ECON-22` part C), what the census left `unclaimed`, the store its shopper is at with the leg's length and trip estimate, and the trip estimate to each claiming store on foot and, for a household that owns a car, by car (`claim_s`); `standing` (`ECON-82` round F4b) a row per forest machine standing in a cut, with the vehicle models of `--packs`: its `asset`, `at`, its `nose`'s direction, whether its load is hidden (`empty`) and `cut_days_ago`; `happiness` (`CIV-03`) runs the save `--days` on (14) and takes each household once a day at its own daily phase: a row per day with the score's spread for every set of `--trip` limits in minutes (`20:45:75`), the summary with every cause's measure and points over all days and on the last, the receipts by service and the city's dead and leavers by day, with the day's housing searches and moves of unhappy families, the city's mean and the hours a newcomer took 18, 24 or 36 open jobs (a watched city goes as an unwatched one); `lamps` (`PARCEL-101`) publishes pending yards after load and returns a row per lamp head on the buildings' lots, the lot props' and the buildings' own, with its lens' place and its lamp, the summary with the `street_lamps`, the light grid's `fullest_cell` over the whole map, `fullest_at` its place, of `cell_limit`, and the heads `refused` a full cell; `--json` prints rows and summary together; `--at` first runs the save's clock on in whole frames |
| `views SAVE [--preset L] [--buildings I,J] [--h]` | `views saves/climb08.sqlite --preset street,drive,wall@30 --h` | views with world `eye` and `target` and the `name:cx,cz,eye,tx,tz,at` form; a lot's view names its `lot`, `verdict` and `kind`. Presets: `street`, `oblique`, `drive` (a setback drive from its side and gate), `local:NAME:EX:EZ:EH:TX:TZ:TH` (per lot, eye and target in the lot's own metres: x along `right`, z along `facing` from its centre, heights above the ground), `overview`, `wall@D`, `point:X:Z@D`, and per building `walkers` and `yard` (the `PARK-40` walker stills' views) |
| `product FILE --out DIR` | `product products/hillside.json --out $ARTIFACTS/br` | `DIR/product.jsonl`, one canonical line per row; times in `DIR/product.side.json` |
| `bounds --packs L [--against FILE]` | `bounds --packs $COPY/mods --against bounds.json` | the parts whose model bounds differ from a dump of the game's (or a manifest mirror's), and how many are bitwise equal |

A save's packs default to those its scene used (`N.side.json` beside it). Every command takes
`--where FIELD=V` / `FIELD!=V` and `--rows N` on its rows.

**Sources and staging.** A spec starts from a street (above), a `save`, or a `city`: a
populated benchmark city (`"city":{"residents":10000,"workload":"baseline"}`, the `SIM-02`
envelope's and the timing tiers' `PopulatedCity`; workloads `baseline`, `fiscal_stress`,
`arrivals`) or the growth scenario's town (`"city":{"kind":"starter_town"}`). A city reads its
assets from a checkout, named as its one pack, `"packs":["fixture:$WT"]`, so a copied binary needs
no source tree: a populated city the city stock (`godot/tests/city_stock.txt`, `TOOLS-57` TP3),
which its save's side file names `stock:$WT`; the starter town registers the embedded frozen stock
instead ([TP2](#round-tp2-the-tests-and-the-starter-town)). Then `ops`, in order, each reported as
a `stage` row:

| Operation | Does |
|---|---|
| `"free_lots"`, `"bulldoze:I"` | every building bulldozed, the cell lots prepared again (a cells' city, until round Z1) and the parcel book adopted, so the built parcels are free land again; one building |
| `"grow_full"` | `PARCEL-42` round UN1: the zoned free parcels built to full under today's rules with no demand asked (`street_scene::grow_full`): pass after pass each free parcel takes one of the assets whose placement stands on it now (which one by the parcel's key hashed), through growth's execution of a queued spawn (a joined plot or a lot at a landing included), built at once, until a pass places nothing; the row holds `placed`, `passes` and `buildings`. After `"free_lots"` it gives the land's capacity for `query ... land` |
| `"grow_scan"` | `PARCEL-86`: the zoned free land grown as the game's own hours grow it, with no demand asked (`street_scene::grow_scan`): hour after hour growth's scan of the free land (each land's one candidate by the selection key, joined plots by the land use's rule), every candidate placed through growth's execution and built at once, until an hour places nothing; the row holds `placed`, `hours` and `buildings`. `grow_full` picks among the standing assets itself, so it shows the land's capacity and not the mix the game grows |
| `"fill_parking"` | a car in every free bay, the game's debug fill (no household's cars: a save drops them; the stills' `fill_parking` toggle fills them at load) |
| `{"op":"border","at":[X,Z]}` | `ECON-36` round B: the game's border connection of the road end at the point (`check_border_candidate_internal`, then `set_border_connection_internal`: within 3 m of the world's edge); the row's `node` is the border node, -1 when no road end is there |
| `{"op":"street","points":[[X,Z],...]}` | `ECON-52`: a two-lane street through the points, committed as the road tool commits it (`street_scene::add_street`, joining the roads it meets); `"type":"builtin:gravel"` (or `builtin:road_2l`, with that type's 2.0 m sidewalks) lays that built-in type (`ROAD-148`), and `builtin:walkway` a walkway (`RENDER-106`); a refusal ends the scene with its reason. With `zone` it gives a `city` or a `save` free land |
| `{"op":"roundabout","at":[X,Z],"diameter":D}` | `ROAD-149`: the Roundabout tool's click at the point: a ring, or a turning circle at a road's end; without `diameter` the site's own starting size; a refusal ends the scene with its key |
| `{"op":"work_area","lot":I,"polygon":[[X,Z],...]}` (or `"building"`) | `ECON-51` round PT-4b: a farm's field, a log landing's forest area or a mine's extraction area through the player's polygon commit; a mine's deposit (coal or peat, by its asset) is painted under it first at full richness; `"roads":true` takes the gravel roads the game offers with a forest area too far from one (`ECON-82` round F5), built with it as by the click. The row: `asset`, `resource`, `area_m2`, with roads built also `roads` (their lengths) and `offer` (the price line); a refusal ends the scene with its reason |
| `{"op":"place","asset":ID,"at":[X,Z]}` | `ECON-74` round CH-V1: an explicit building (a service or an industry one, a fully qualified id of the scene's packs) put at the ground point by the nearest street through its tool and built at once (`street_scene::place_explicit`), in a `city`, a `save` or a street scene; the row: `verdict` `built` with its `building`, or `refused` with the `reason` |
| `{"op":"bury","lot":I,"graves":N}` (or `"building"`) | `ECON-74` round CH-V1: `N` more graves of a cemetery in use, in equal numbers for each of the 24 days before, as if their bodies were fetched long ago (`Graveyards::fill`); nobody dies. The row: `used` of `graves`; more than are free ends the scene |
| `{"op":"out_of_food","families":N}` | `ECON-62` round AID-4: the first `N` families (all when left out) lose their food and money and every grocery is full: the poor of a line for food aid, in a town with a church, after the hour when they shop; the row: `families` of `households` |
| `"move_in"` | `ECON-36` round B: a family of two adults into every free household place of every home (`street_scene::move_in`, admitted as an immigrant family is, its members housed at the door at once); a street scene has no border, so the game's admission brings nobody. The row gives `families` and `households` |
| `{"op":"run","hours":H}` (or `days`, `minutes`, `"until":"D:HH:MM"`; `speed`) | whole simulation frames at the core's speed (the fastest when paused); each day entered gives a day record (`query ... day`); its `food_aid` holds the `ECON-62` counts as households and people (need aid: under 1.5 days of food and less cash than a day of food; the split of those; benefit ended; homeless) and the `flows` since the day before (evicted, left, left homeless, left in need), outside the fingerprint; the `SIM-02` envelope test prints the same as `SIM02_AID` with `METRUM_SIM02_AID=1` (days: `METRUM_SIM02_DAYS`) |
| `{"op":"walk","seconds":S}` | agent movement alone in the walker tests' 0.1 s ticks, the clock standing, until every door leg and yard walk under way has ended (default 600 s); a row per leg: `walked_m` along its way, `way_m`, `quoted_m`, ticks |
| `{"op":"door_walkers","lot":L,"at":[0.12,0.5],"leaving":"alternate"}` | `PARK-40` W2: walkers on a building's door leg (`lot`, or `building` by index), leaving the door or arriving at the kerb (`true`, `false` or in turn), standing at fractions of the leg |
| `{"op":"yard_walkers","lot":L,"from":0.15,"step":0.13}` (or `"at":[...]`) | `PARK-40` W3: a dropped-off household member on each place's yard walk to the door, at `from + step × k` (or a fraction per place) |
| `{"op":"truck","from":{"lot":L},"to":{"lot":M}}` (or `{"building":I}`; `"class":"combination"` or `"bulk_combination"`) | `PARK-41`: a loaded shipment's truck (with the class, a 25 m truck and trailer, `TRAFFIC-50`; the second one's load is peat, `ECON-51`) sent from the first building to the second by the logistics system's dispatch (`street_scene::dispatch_load`): it starts in the source's free dock or at its kerb stop, on the game's plan; the row names the `agent`, its `phase` and whether it has a `dock` |
| `{"op":"commuter","from":{"lot":L},"to":{"lot":M}}` | a resident of the first building on a car commute to the second, departing now (`debug_add_parking_commuter`); `agent` null when the home has no room |
| `{"op":"drive","seconds":S,"trace":true}` | vehicle movement alone in the parking tests' 0.1 s ticks with the parking retries, the clock standing, for `S` seconds (default 60); each car or truck the snapshot draws within 12 m of its attach (`out`) or detach (`in`) lane point gets a row per tick with its pose as drawn (`posed_car_pose`): `drawn`, `heading` (degrees), `turn` from the tick before, `moved` (simulated metres), `on_lane`, `phase`; then a row per vehicle with each join's largest `max_turn` in one tick, its `at_tick` and its `lane_switches` (`trace: false` keeps only these) |
| `{"op":"zone","value":V,"from":[X,Z],"to":[X,Z]}` or `{"op":"zone","value":V,"block":[X,Z]}` | `PARCEL-09` round F2: the parcel system's land zoned by frontage lines through the game's line step (`nodes/sim/paint.rs`, one undo step; `docs/parcels.md` section 20): `value` a land use (`residential_low` ... `industrial_low`), `keep_empty` or `erase`; `from` and `to` zone the stretch of the street side nearest `from` in the block holding it (a point inside the land, a few metres from the curb), between the two points' places on it; `block` is the Block click at the point (round F7, `docs/parcels.md` 20.22): with a land use or keep empty the unzoned run of curb nearest the point, round the block's corners up to zoned frontage (the whole block when nothing is zoned; nothing, `lines` 0, when the nearest curb is zoned), with erase every run not kept empty. On open land (round U3, `docs/parcels.md` 20.32) `from` takes the nearest street within 60.5 m and its stretch runs on the curb's side across cell lines, and `block` zones the street side within 60.5 m of the point from node to node; in a closed block a stretch stops at the block's end. The row gives the `lines` the step kept, the lines `held` and the `zoned_blocks`, or `verdict` `refused` with the `reason` (no block holds the point, or a line the book refuses) |
| `{"op":"drag","value":V,"control":"street","points":[[X,Z],...]}`, `{"op":"hover","control":C,"at":[X,Z]}` (with `"value":V`, `residential_low` when left out: the Block click's lines hang on it), `{"op":"undo"}`, `{"op":"redo"}` | `PARCEL-09` round F4: the zoning tool as a player drives it (`nodes/sim/paint/drag.rs`, `hover.rs`; `docs/parcels.md` 20.17): a drag presses at the first point (`control` `street` or `block`), moves through the others and releases at the last; the row gives what the player reads (`status` during the drag, the release's `line`, or `reason` for a press that takes nothing), `length_m`, `snaps`, `written`, `click`, `parcels`, and `book`: the `lines`, `zoned_blocks`, `free` parcels by land use, `built`, `curb_lines` and `curb_chunks` (the zoned frontage's lines the drawing lays) and `stray` (free parcels fronting no line of their land use: 0 when only marked stretches are parcelled). A hover gives `found`, the run's `run_m` and `run_sides` (on open land the street sides between road ends, since round U3) or the Block click's `block_lines`, the `parcel` under the point and `built`, and its `status`. `undo` and `redo` are the shared stack's, with `done` and `book`: a road edit has no redo, and undoing one ends the redo history, so every `redo` after it gives `done` false (round F5, `docs/parcels.md` 20.18) |
| `{"op":"place_parcel","asset":ID,"parcel":KEY}` (or `"at":[X,Z]`) | `PARCEL-08` round G3: one building put on an exact free parcel of a zoned block, named by its key (`query ... parcels`) or by a point in it, through the placement growth uses (`street_scene::place_on_free_parcel`: the plot of that one parcel with its land use, `resolve_parcel_slot`'s checks, `place_on_parcel`, built at once); the row: `verdict` `built` with `building`, `built` (its built parcel), the pose and `parcels` (the free parcels its plot took), or `refused` with the slot's `reason` (`NotLegal`, `Site(DrivewayAtJunction)`, ...); a fully qualified asset id. With `"joined": true` (`PARCEL-11` round X2) the plot is the one growth gives the asset at that free parcel (`free_land_plot`): the parcel when the asset fits it, else the joined plot of section 10 it names (round NP2: the block's order of plots for the need, each named by its least parcel that names no earlier plot; `no plot` otherwise), so a row house or a factory can be put on a joined plot |

An operation on a refused lot is skipped with a `skipped` row, so one spec serves a grade sweep.

**Agents, trips and days.** `agents` is a row per agent as the agent inspector reads it: `state`,
`mode`, `activity`, car trip `phase`, `at` (its lane, the door of its building, or where it
stands), its buildings and speed; the summary counts states, activities and phases. `trips` is a
row per agent under way: the way out still ahead (`out`, `out_m`), the lanes and `road_m`, the
way in (`in`, `in_m`; a yard walk's way on a yard), how the route ends, and the `quote`: the
door way's walked metres and the yard walk's. `day` is a row per day the run or `--at` entered:
the `SIM-02` envelope's day `fingerprint` (`SIM02_DAY`), its named `parts` and the city totals;
the summary is the record now. The fingerprint, parts and record are the envelope's own code
(`core/populated_city/day_record.rs`), so a city's fingerprints equal the envelope's for the
same city and day.

**Shapes.** Every file carries `"v": 1`; fields are added, never renamed.

```json
// scene spec: a street scene, or {"v":1,"save":"$DUMP","packs":[...],"ops":["free_lots","bulldoze:3"]},
// or {"v":1,"city":{"residents":10000},"packs":["fixture:$WT"],"ops":[{"op":"run","days":14}]};
// world.size (optional, ECON-36 round B) is the world's side in metres, 512 to 20480 (512 when left
// out), for a scene of districts kilometres apart;
// world.wave [range_m, wavelength_m] (optional, PARCEL-42 round YD2) lays an undulation over the
// plane, crest to trough range_m, period wavelength_m along both axes, on the 8 m base samples
{"v":1,"world":{"climb":0.08,"across":0.0},
 "streets":[{"points":[[-150,0],[150,0]]}],
 "packs":["test","test:setback","../mods/kuopio"],
 "lots":[{"asset":"kuopio:building.industrial.machinery_factory_1","side":1,"along":10},
         {"row":["building.residential.rowhouse_1","building.residential.rowhouse_2"],"side":-1,"along":-40,"gap":0}]}
// scene.json, one row per lot (asset ids may drop their pack when unique)
{"lot":1,"asset":"...","parcel":1234567,"verdict":"built","building":1,"pad":2.4,"front":[10,-10],"facing":[0,1],"right":[1,0],
 "centre":[10,-30],"depth":40,"width":50,"drive_x":20,"surfaces":["drive"],
 "ramps":[{"surface":"drive","width":6,"fall":0.56,"run":10,"steepest":0.07}]}
{"lot":0,"asset":"...","verdict":"refused","reason":"SiteSupportTieInInvalid",...}
// place: rows, then the summary
{"climb":0.12,"across":0,"side":1,"verdict":"refused","reason":"SetbackRampTooSteep"}
{"asset":"...","cells":108,"built":48,"steepest_built":0.11,"first_refusal":{"climb":0.12,"across":0,"side":1,"reason":"SetbackRampTooSteep"}}
// product file
{"v":1,"steps":[{"scene":"scenes/hillside.json","sweep":{"climb":[0,0.08,0.12],"across":[0,0.1]},"queries":["scene","buildings","tiles","save"]},
                {"save":"$HILL_DUMP","packs":["$COPY/mods"],"ops":["free_lots"],"queries":["lots"]},
                {"place":"building.residential.rowhouse_1","climb":"0:0.26:0.01"}]}
// product.jsonl, one line per row, joined across builds by step, cell, query and key
{"cell":{"across":0,"climb":0.08},"key":3,"query":"buildings","row":{...},"step":0}
```

Text output is a `key=value` line per row (at most 40, `--rows`) and a summary line; `--json`
prints `{"rows":[...],"summary":{...}}`; `--out FILE` writes the rows as JSON lines with the
summary last and prints the summary with the file's SHA-256. Keys are sorted and floats print as
their `f32` shortest text, so the same answer is the same bytes; times go to standard error and
side files, never into a product (`--quiet` drops the time line). The same spec gives the same
save and products at any worker count (`RAYON_NUM_THREADS`). The simulation's own debug lines
go to standard output only on a debug channel (`run.sh --debug`, [debug](debug.md)); the tool
turns on only those `METRUM_DEBUG=1` with `METRUM_DEBUG_FILTER` names, so without them hours of
`run` print nothing of their own. Machine readers still use `--out FILE`.

**Exit status:** 0 done; 1 the answer is no (`bounds` found differences); 2 usage or failure; 3
this build lacks the query (a product naming a newer query on an older build); 4 a safety refusal.

**Speed** (release build, 2026-12-02, fresh): `scene` 0.03 s for a 300 m street of five lots
plus about 2.5 s to save it on the encrypted home disk (`SAVE-15`: the save's `fsync`s; 0.03 s on
a RAM disk); `place` 0.25-0.45 s for 108 cells; `query` 0.02-0.2 s on the 18 km hill dump
(`lots` with `--free-lots` 0.19 s, `tiles` 0.17 s); `views` 0.04 s; `bounds` 0.01 s; a product
of eight swept scenes with their saves, the dump's lots and a 108-cell sweep 25-31 s, saves
included.

**Checked against the rounds' probes** (`TOOLS-54` round G1, fresh): round L1's `climb08` scene
from a spec reading the pack copy directly gives the same verdicts, refusals, fronts and pads
(bitwise as `f32`), and the same save bytes as the spec reading the fixture mirror; `query lots
--free-lots` on the hill dump gives L1's 206 rows in order with the same support bits (plus 24
rows for the `_setback10` versions the copy now holds); `place` gives round L3's cap matrix for
`food_processing_factory_1_setback` in all 108 cells (verdict, reason, pad, ramp fall and steepest
grade bitwise): 11 %, first refused at 12 % by `SetbackRampTooSteep`, the same with the pack's
newer version, whose door walk is yard paving the placement does not read. Round G2's `editor
validate` read the real editor's imported box of every part of copies of the Kuopio and parking
packs: all equal to `glb_bounds` within 0.1 mm once a single moved root node's transform applies
again (G1 had dropped it, matching round SB's `bounds.json`, which held the accessors' raw boxes,
not the import's).

**Checked against the envelope and the walker rounds** (`TOOLS-54` round G4, fresh, release):
the four envelope cities (`baseline` and `fiscal_stress` at 10,000 and 30,000 residents) built
and run 14 days by `scene` give all 56 day fingerprints of dev's `SIM-02` record; the scene
specs of rounds W2 and W3's still fixtures write saves byte-identical to the fixtures' (both
streets each), and `views --preset walkers|yard` gives their views; the `walk` operation walks
the setback machinery factory's door way 41.145 m, its quote, both ways, both sides, level and
at 12 %. A 10k city builds and runs 14 days in 37-47 s, a 30k one in 121-229 s (machine load
varied); a W2 street with 20 walkers 0.1 s.

## metrum-asset

A `[[bin]]` of the crate (`rust/game/src/bin/metrum_asset.rs`, the code in `rust/sim/src/assets/cli*`): the
asset editor's checks, operations and a plan image over a pack's files, through the editor's own
Rust ([how it stays the editor](asset_editor.md#asset-command-line-tool-tools-52)).

```bash
cd rust && cargo build --bin metrum-asset          # target/debug/metrum-asset
metrum-asset <command> <asset folder> [arguments] [--json] [--dry-run] [--check]
metrum-asset <command> --pack <pack folder> --id <asset id> [arguments] ...
```

Names are matched exactly; `#N` picks the N-th entry, 0-based; vertex and waypoint indices are
0-based; every edit is written once, refused with the editor's words when it would not export.

| Command | Example | Rule |
|---|---|---|
| `check` | `check $A --json` | Validate & export's entries; exit 1 when one blocks; `doors` (round P13f): who lays out the site, the entrances against the households, the loading doors (stated or read from a `loading_bay`) and each door's distance to the wall |
| `plan` | `plan $A --out $ARTIFACTS/f.png --scale 16 [--solids]` | the image below |
| `plot` | `plot $A --json [--out $ARTIFACTS/plots --scale 8]` | read only but the images (`PARCEL-13` round P13f, [parcels](parcels.md#2119-as-built-round-p13f)): the asset registered as the game registers it and its recipe's plot by `AssetPlots::plot_on` on five sample parcels sized to its recipe rectangle (`plain`, `corner`, `curved`, `just_large_enough`, `much_larger`, the kernel's test shapes, on no block: a house at the least front gap): `{asset, land_use, recipe, refusal, need, samples [{name, polygon, front, verdict, refusal?, placed {rect, pose}, choice, line, top, site {lot, anchors, surfaces, door_way, stop_ways}}]}`, the refusal in plain words; `--out` writes `<id>.<sample>.plot.png` a sample |
| `round-trip` | `round-trip $A` | the file against the editor's export of it; exit 1 if they differ |
| `move-site` | `move-site $A 0 -5` | Move whole site (`site_move`) |
| `set-lot` | `set-lot $A 5 4` | the lot's cells (the Footprint fields) |
| `copy-asset` | `copy-asset $A building.industrial.x_setback --name "X Setback"` | the folder's files copied, ids changed, written through the export; the copy lands beside its source, in the source's pack |
| `asset-set` | `asset-set $A kuopio_house_1_left` | the upgrade family field (`asset_set`, `DEM-02`); `''` leaves the asset without one. A copy keeps its source's family, so a copy on another lot needs its own (`BUILD-07`) |
| `set-type` | `set-type $A placed_industry --profile food_processor_basic` | the inspector's type change (`authoring::conversion`): `residential`, `commercial`, `industrial`, `extractor`, `farm`, `placed_industry` (`private_business`, `ECON-66`), `service` (`--service` names its subtype) or `explicit`; the other types' fields are cleared, the model, access points and paving kept; `--profile` binds the economy profile in the same edit, since a type that needs one is refused without it |
| `part` | `part $A '#0' --at -1.71 0.65 --yaw 90 --carry main` | the mesh part panel's position and yaw (the rotate gesture's snapping: a cardinal within 4°, else 0.1°); `--carry ANCHOR` turns and moves an access point with the model as if fixed to it (the entrance on its door), waypoints too; the footprint and passages are part-local and follow on their own. Refused, naming it, when the part's box would leave the lot or a carried point would (`BUILD-07`) |
| `setback` | `setback $A walk on` | the surface's Setback checkbox |
| `material` | `material $A yard concrete` | a surface's material |
| `add-surface` | `add-surface $A asphalt 6 -15 20 10 --name yard2 [--setback]` | a new surface (named after its material unless named) laid by Set rectangle |
| `set-rect`, `set-vertex`, `insert-vertex`, `delete-vertex` | `set-vertex $A yard 1 20 -9` | the surface panel's fields and the edge/vertex menus (`surface_edit`) |
| `move-surface` | `move-surface $A yard 0 -5` | a whole polygon moved, at 0.1 mm, kept in the lot |
| `add-anchor` | `add-anchor $A parking 9.25 -13 --yaw 180` | a new access point with the editor's defaults |
| `set-anchor` | `set-anchor $A gate --at 19 20 --class freight` | the access point fields (yaw snaps to a cardinal within 4°; `combination` on a loading bay is a truck and trailer's dock, `PARK-49`) |
| `move-anchor` | `move-anchor $A truck_gate 19 20 --carry-route loading_door` | a move; `--carry` moves other bays by the same offset, `--carry-route` only their waypoints |
| `remove`, `rename` | `rename $A anchor "parking 2" p2` | Delete and Rename |
| `remove-override` | `remove-override $A 'tiilimuuri_run_5m_lod0.glb 3'` | the Colour schemes panel's Remove override: every material override naming the part, in scheme `--scheme ID` or in every scheme; a part deleted while overrides name it no longer exports (in the editor too), so a batch removes them before `remove part` (`BUILD-07` A3) |
| `route` | `route $A loading_door arc --radius 6 --angle 90 --side right` | the route panel: `add`, `move`, `delete`, `clear`, `exit`, `stand`, `unpin`, `arc` (`route_arc`), `pin` (Edit this route, `car_route_to_pin`); and `propose` (below) |
| `add-setback-strip` | `add-setback-strip $A --to main --width 1.5` | a marked strip centred on the access point, from the pad's front edge to the front line |
| `passage` | `passage $A '#0' set back_lawn width 26.4` | the Passages panel through the document's `passage` command: `add` (at the part's +Z face and bounds' centre, opening along -Z, 5 x 8 m, 4.5 m clear), `delete PASSAGE`, `set PASSAGE FIELD VALUE` for `name`, `x`, `z` (the mouth, part-local; the other coordinate kept), `forward` (`+x`, `-x`, `+z`, `-z`), `width`, `length`, `height`, `through` (`on`, `off`) |
| `footprint` | `footprint $A '#0' model --sidecar $PACK/model_sources/building.industrial.machinery_factory_1.json` | a part's walls (`BUILD-06`, [walls](buildings.md#walls-build-06)): `model` copies the model's outer wall ring from its sidecar (the pack's ledger `model_sources/<asset_id>.json`, or `--sidecar` a ledger or sidecar file, for a setback copy sharing another asset's model), refusing a sidecar whose bounds differ from the part's model by more than 1 mm, and notes the solids `LOD0` has 0.05 to 0.3 m above ground outside the ring but inside the box; `solid X0 Z0 X1 Z1` adds a free solid's plan rectangle (part-local) as a further ring, after ring 0 and inside the part's bounds; `mesh` (round F3) proposes ring 0 for a model without a sidecar from `LOD0`'s ground band (the note's 0.05-0.3 m slice on 0.25 m cells inside the box, closed by 1.25 m so doors close, filled, its outline traced and simplified to at most 64 points; deterministic, written through the edit like any edit, `--dry-run` shows it): check it by eye, the band holds steps and low walls and closing cuts inside corners; `box` removes the key |
| `yard-hedge` | `yard-hedge $A clipped back left` | the Yard hedge field (`clipped` or `none`; the old `low`, `medium` and `tall` mean `clipped`) and its edges (all four when none is named); refused for a building that is not zoned (`BUILD-06` F3) |
| `pile-bed` | `pile-bed $A -34.5 8 24 13.5 prop.logs.full prop.logs.low` | the bed a log landing's stock stands on and its full and low stack props (`ECON-82`, [the log pile](asset_editor.md#the-log-pile)); `pile-bed $A none` removes it; only an asset whose profile harvests forest exports with one, and it needs one |
| `pull-over` | `pull-over $A -34.5 13.6 24 17.1` | the strip in front of that bed a truck is to stand on, at least 25 m along the front and 3.2 m deep; `pull-over $A none` removes it |
| `door-steps` | `door-steps $PACK --write` | the steps before the main entrance as every export measures them from the model ([steps before a door](asset_editor.md#steps-before-a-door-render-149)), for one asset or every building of a pack: the value, or why a door has none; writes nothing without `--write`. `--json` adds the surface as read, `[distance, height]` every 2 cm, the milliseconds, and `other_lines`: how many lines besides the steps the export changes |
| `chimneys` | `chimneys $PACK --models $MODELS --write` | each part's `[[mesh_parts.chimneys]]` as the facts of its model state them ([chimneys](buildings.md#chimneys)), for one asset or every building of a pack. `$MODELS` is a checkout of the models, searched for every `<model>.model.json`; the model is the one whose facts list the SHA-256 of the part's `LOD0` file, never one of the same name alone. A part without such a model, or with one whose facts say nothing of chimneys, keeps what it has; the first is reported with its asset. Yard props are left out. Writes nothing without `--write`, and never an asset whose export would change another line (`other_lines`, exit 1). It ends with the chimneys by kind, the works whose profile smokes but that have no `factory` chimney, and the works with a `factory` or `house` chimney whose profile does not smoke. `--json` has the same, a row an asset. As with every edit, a pack's `checksums.sha256` is left alone until its next export |
| `batch` | `batch $A edits.txt` | edit commands one per line (a line starting `# ` or ` # ` to its end is a comment), written once |
| `pack-version` | `pack-version $PACK minor` | `pack.toml`'s `version` shown, set (`0.2.0`) or one part bumped (`major`, `minor`, `patch`; the later parts zeroed); only that line changes, and the file must still load as a pack manifest |
| `yard-draft` | `yard-draft $PACK $MODELS/props/yard/grillikatos --front` | each model folder (or folder of models) drafted as a back-yard prop `prop.yard.<model>`, or with `--use SET:SLOT` (repeatable) as a lot prop (`PARCEL-92`). Sets are `shop`, `industry`, `row` or a building's `yard_set`. Use `island` for courts, `dock_side` beside docks and `drive_mouth`, `court_side` or `street_corner` for shops; `--lamp HEIGHT:OFFSET:HEADS` makes it a lamp (`PARCEL-94`) (`PARCEL-13` round P13x, [parcels](parcels.md#2133-as-built-round-p13x)): `[prop.yard]` from the facts' footprint, variants and cutout, `front` from `--front` (the facts state none), the tiers, maps and variant albedos copied with `keep` import files, the sidecar under `model_sources/`, as `line-draft` drafts a fence piece; the models only read; `check` on the result reports the yard contract. Both draft commands report a skipped input folder when no model facts are found |
| `plot-needs` | `plot-needs $COPY/kuopio --json` | read only, a pack folder or a folder of packs (`PARCEL-07` part 1, [parcels](parcels.md#52-as-built-the-need-and-the-profiles-from-assets-parcel-07-part-1)): each zoned building's land use, cell lot and plot need (millimetres, the origin's place and the frontage), then each parcel profile's building rectangle and grain computed from the assets beside the values in force; each part's LOD0 model is read only for the asset's `recipe` rectangle (`PARCEL-13` round P13f: `{recipe, rect_mm}`, a refusal in words, or null for a land use without a recipe) |

A Driveway is put on its street's edge and faced in, as a drag places it
(`clamp_driveway_to_street_edge`). Where the editor's field clamps an access point back into the
lot, the tool refuses the edit and names it. `batch` exists because a file cannot hold the
states the editor's document passes through: a lot made one cell deeper leaves its Driveways off
the street edge until they are moved, so a setback version is `set-lot`, `move-site`, the
surfaces and `move-anchor` in one batch.

**`route BAY propose`** (`TOOLS-53`) gives a parking spot the lot check rejects its own route
(`PARK-26`): waypoints from a car Driveway with every bend under 30°, so the proof needs no turn
square, and every leg's corridor paved and clear of walls and the other spots, as the proof reads
them. It writes the route (or, with `--dry-run`, only shows it) and prints it as `route` lines for
a batch file (`route BAY clear`, then one `add` a waypoint), and names the Driveway, the length and
the states searched. The search (`parking/validation/editor/propose.rs`) steps the car 1 m at a
time over a 0.5 m lattice of positions and 10° headings, turning at most 20° a step (a 2.88 m
circle, wider than the 2.5 m a car's bends are drawn with), then cuts the path to the fewest
waypoints whose legs stay clear and whose bends stay under 29.5°; the result is proven by the lot
check (`validate_car_route`) before it is written. It proposes a route only; the check decides.
Refused for a spot already accepted (by the automatic route or its own), a spot the lot rejects
for itself (on a wall, off the paving, over another spot: no route helps) and a lot without a car
Driveway; "No route found" when the search finds none (it stops at 400,000 states a Driveway).
Round L2's bay 1 of the setback machinery factory, unpinned: two waypoints, 36.98 m from
`truck_gate`, accepted, in 48 ms (debug build; L2's hand route had three). On the Kuopio pack's
copy, every spot moved 3 m each way: 25 moves left the spot sound but its route failing; the
proposal solved 23, found none for 2 (the search exhausted, at most 1.6 s), and the check
rejected none it wrote.

**`check --json`:** `{asset, verdict ("ready"|"blocked"), issues [{section, field, message,
anchor?}], warnings [...], notes [...] (the access list's notes Validate & export leaves out),
access {spots [{anchor, name, kind, route}], docks [{anchor, name, route, way_in, way_out}]}
(`route` the lot check's four-point summary, `way_in`/`way_out` the whole proven ways),
explanations [{anchor, name, leg, shape, hits [text]}], setback [{surface, name, run_m [min, max],
shoulders_m, paving_across, ramp_across, pad_edge, front, strip, street_fall_limit?, warnings}],
front {line, lot_width_m, paved_m, pad_gap_m, surfaces [{surface, name, material, setback,
from, to, width_m}], bays [{anchor, name, kind, spot, gap_m, from, to, width_m}], gates [{anchor,
name, class, from, to, width_m}], clear}, foot_ways (the walk plan, [asset
editor](asset_editor.md#asset-command-line-tool-tools-52)), bounds [[six floats] per part],
bounds_errors, elapsed_ms, foot_ways_ms}`. Edits with `--json`
print `{ok, message, file, written, check?}`; with `--dry-run` nothing is written and they print
the lines the edit would change (`diff`) and, with `--check`, the check of the edited document.

**`front`** (`BUILD-07`) is what meets the lot's front line, the street edge: each site surface
reaching within 0.25 m of it (the paving run-on rule) with the span it covers there (`from`/`to`
asset-local, `setback` for a marked drive or walk); each parking place or loading bay whose painted
rectangle comes within the 3 m setback minimum of it (`gap_m`; `spot` the lot check's kind for an
accepted place, `street` opening straight onto the street); the Driveways; `paved_m` the length
of the front line under unmarked paving; `pad_gap_m` how far the level pad stands behind it.
`clear` when only marked setback paving reaches the street and no bay lies within 3 m of it. The
text check prints it as `front: clear` or `front: at the street` with the rows under it. The
tool's reading, no editor or game rule.

**Exit status:** 0 done (`check`: ready to export); 1 `check` blocked (or `--check` after an
edit) or `round-trip` differs; 2 refused or failed.

**`plan`** writes a PNG (default 16 px a metre, +X right, +Z down): the assumed street, the lot and
its 10 m cells, the pad (blue, dashed), surfaces by material with setback ones hatched, each
setback ramp's extent (orange, dashed), the parts' walls and passages (a part with a `footprint`:
its walls filled, each ring outlined dark and its box dashed, `BUILD-06`), every access
point with its index, the accepted spots' routes (blue, dashed when automatic) and docks' whole
ways in (purple, way out green) with their turn squares, waypoints as squares, and each blocking
rejection's shape, leg and last tried route in red; the issues, explanations and warnings are
listed under the drawing. With `--solids`, each part with a `footprint` also shows its model's
ground solids outside the outer ring (the `footprint` note's slice, 0.05-0.3 m above ground),
dashed magenta, so a solid that touches paving, a route or a bay is seen without placing it by
hand. `--grade` (the pad and ramp heights against a falling street) is not
built: it needs the placement solve over a street, not the asset alone.

## tools/game.py

The Python front door for a round's machine work (`tools/game.py`, tests in
`tools/test_game.py`, run by the gate): builds through the build slot, worktrees, comparisons of
two builds, the round's chain of jobs with its locks, waits, digests and clean-up. It holds no
game rule: game questions go to `metrum-game`, gates to `sim02_gate.py` and `./run.sh`, timing
to `timing_session.py`. Do not write chain, build, gate, digest or wait scripts: run these
commands, and extend the tool on your branch where one is missing.

```bash
tools/game.py help                # every command in one line
tools/game.py help COMMAND        # one command, with an example
export METRUM_ROUND=$ARTIFACTS    # the round's folder (or --round DIR on every command, or run
                                  # in it: a folder holding TOOL-LOG.md, chain/, profiles/ or
                                  # bin/<tag>/build.json is a round's)
```

| Command | Example | Does |
|---|---|---|
| `build --wt WT --tag T [--what bins,so,test] [--profile release\|quick\|debug]` | `build --wt $ARTIFACTS/wt-ctl --tag ctl --what bins,test` | A release build through the build slot (then the shared `.timing.lock`) copied to `bin/T/`: every `[[bin]]`, `libmetrum_rise.so`, the library test executables: the bridge's as `lib-test`, the economy's as `economy-test`, the simulation's as `sim-test`. `bin/T/build.json`: commit, changed `rust/` paths, SHA-256 per file, its `profile` and `needs_worktree`. `--profile quick` (`TOOLS-75`): release code in 16 codegen units, for `SIM-02` runs, scenes, stills, editor jobs and any other city run: a fraction of the build time, the same results bit for bit ([record](simulation.md#quick-builds-tools-75)). Only a release build is timed: `./run.sh --timing`, `perf_contract.py`, `sim02_gate.py perf07`, `stream_benchmark.py run\|series` and `graded_drag_probe.py --timing` read the codegen units from the file and refuse any other. `--profile debug` (or `--debug`) copies the worktree's warm debug profile (`PARCEL-09` round V1: a round's own stills; slower to run) |
| `worktree new NAME --from REF [--branch B]` | `worktree new wt-ctl --from dev` | A worktree in the round's folder, LFS files checked out, `godot/.godot` filled by a headless import in a throwaway profile (`TOOLS-51`); `worktree import WT` repeats the import alone |
| `worktree rebase WT [--onto REF]` | `worktree rebase $ARTIFACTS/wt --onto dev` | The worktree's branch replayed onto REF (default dev) with `git replay`, the branch moved and the worktree reset to it: `git rebase` refuses while the LFS files show as changed (the checkout's noise), and `git stash` is not used. Refused with any other uncommitted change; a conflict changes nothing |
| `packs copy [NAME...] [--to DIR]` | `packs copy kuopio` | The player's packs copied, read only and without `.git`, to the round's `mods/`; beside each copy `NAME.source.json`, the commit it came from (read with `git --no-optional-locks`) |
| `compare product --base T --branch T FILE...` | `compare product --base ctl --branch br products/hillside.json` | Each side's `metrum-game product`; lines joined by step, cell, query and key |
| `compare test NAME --out-env VAR --base T --branch T [--key F,G] [--worse F,G]` | `compare test nodes::sim::...::x --out-env OUT --base ctl --branch br` | The escape hatch: one ignored test of each side's `lib-test` (`nodes::…`), or of `economy-test` or `sim-test`, whichever holds it, run in its worktree, writing JSON, JSON lines (one object a line) or a folder to `$VAR`; `--worse` lists first the joined rows whose numeric fields the branch raises (lower is better: a measure of misses, `TERRAIN-87`) |
| `compare asset-check PACK --base T --branch T` | `compare asset-check $ARTIFACTS/mods/kuopio --base ctl --branch br` | Each side's `metrum-asset check --json` on every asset of a pack copy, times ignored |
| `compare asset-check A B --tag T [--pair OLD=NEW]...` | `compare asset-check mods-before/kuopio mods-after/kuopio --tag br --pair building.x=building.x_setback` | One build's checks on two pack copies (before and after an edit), joined by asset folder; `ways.txt` is a row per asset with its door ways, spots' and docks' verdicts and every place's walks to the door and the street, A beside B, a removed asset joined to its replacement by `--pair` (`BUILD-07`) |
| `compare place A B --tag T [--pair OLD=NEW]... [--sweep "ARGS"]` | `compare place mods-before/kuopio mods/kuopio --tag br --pair building.x=building.x_left` | Each asset's `metrum-game place` sweep on both pack copies (climb 0-26 %, level and 10 % across, both sides; or `--sweep`); `place.txt`: cells built, the steepest street and every cell A builds that B refuses with B's reason; one OLD may pair with several NEW. Exit 1 when B refuses a cell A builds (`BUILD-07`) |
| `packs freeze --from COPY --tag T [--add ID[,ID]] [--to GODOT_DIR]` | `packs freeze --from $ARTIFACTS/mods/kuopio --tag br` | The [frozen test pack](#frozen-test-pack-tools-57) written into this checkout from a pack copy: assets, bounds file, freeze record, digests; `--add` puts only the named assets into the pack that stands |
| `compare sim02 --base T\|recorded --branch T [--reuse]` | `compare sim02 --base recorded --branch br` | `sim02_gate.py envelope determinism` per side (`.run.lock`, then `.timing.lock` shared) and the day fingerprints; `recorded` is dev's record (below), no control build |
| `record sim02 DIR [--to FILE]` | `record sim02 $ARTIFACTS/sim02-dev` | A SIM-02 run's day fingerprints and build as dev's record, `tools/sim02_fingerprints.json` |
| `compare files A B [--key F,G] [--ignore K] [--worse F,G] [--tables]` | `compare files ctl.json br.json --key asset,climb,side` | Two product files or folders already on disk; `--tables` compares `.sqlite` saves table by table (row count and a digest of the rows in any order; `PERF-41`: two builds' benchmark cities) |
| `chain FILE [--detach] [--from STEP] [--dry-run]` | `chain $ARTIFACTS/finish.json --detach` | A round's steps from one file (below) |
| `chain stop DIR` | `chain stop $ARTIFACTS/chain/finish` | SIGTERM to the running chain's runner (only a `tools/game.py chain` process; anything else is refused, exit 4), which stops its step's whole process group and records it `killed` |
| `status DIR` | `status $ARTIFACTS/chain/finish` | A chain in at most ten lines: each step's state, time, exit and note |
| `wait DIR` / `wait --pid PID` | `wait $ARTIFACTS/chain/finish` | Blocks on the chain's PID (never a log line) until it ends, at most 9 minutes |
| `digest gate LOG` | `digest gate $ARTIFACTS/chain/finish/02-gate.log` | The stage table; per failed stage its tests with their first assertion line |
| `digest worst LOG\|DIR... [--scan]` | `digest worst $ARTIFACTS/timing-F` | Each `PERF-07` day's worst-frame lists; `--scan` one line per day |
| `digest spread SESSION\|DIR...` | `digest spread $ARTIFACTS/timing-F` | The same-binary run-to-run spread of `PERF-07` day figures over timing sessions' `session.json` (a cached day counts once) |
| `digest sim02 CTL BR` | `digest sim02 recorded sim02-br` | `SIM-02` day fingerprints side by side, `same` or `moved`; a side is an artefact folder, a recorded file or `recorded` |
| `locks` | `locks` | Who holds and who waits on `.gate.lock`, `.run.lock`, `.timing.lock`, the build slots and the suite lock (shared or exclusive), with each process's age and command |
| `clean WT [--force] [--target-only]`, `clean --bins DIR` | `clean $ARTIFACTS/wt-ctl` | Removes a worktree unless a kept test executable needs it |
| `stills shoot JOB [--only S] [--sides T] [--by side\|lot\|scene] [--dry-run] [--untimed]` | `stills shoot $ARTIFACTS/jobs/l3.json` | Each side's scenes and views from its own `metrum-game`, then every save of a side in one Godot launch ([stills](#stills)); then the sheets. `--untimed` (round P13x): each launch holds `.timing.lock` shared and unpinned, for a round beside a player or another round's builds; the images are the same, the launch times no record |
| `stills sheet NAME [--by side\|lot\|scene]` | `stills sheet l3 --by lot` | Labelled sheets, `INDEX.txt` and phone JPEGs of a shoot |
| `stills sheet DIR --by images [--columns N]` | `stills sheet $ARTIFACTS/plans --by images` | Any folder of PNGs (`metrum-asset plan` images): a sheet per subfolder (and one of the folder's own), each image whole in its panel with its file name, N (default three) to a row; `sheets/` and phone JPEGs in `phone/` |
| `stills diff A B` / `stills diff NAME --base T --branch T` | `stills diff l3 --base ctl --branch br` | Changed pixels per image, with difference images |
| `editor validate\|export --pack COPY --tag T [--ids A,B]` | `editor export --pack $ARTIFACTS/mods/kuopio --tag br --ids building.x_setback` | The real asset editor's Validate & export, headless ([editor](#editor)) |
| `editor thumbnail --pack COPY --tag T [--ids A,B] [--frame model\|site]` | `editor thumbnail --pack $ARTIFACTS/mods/kuopio --tag br --ids building.x_setback` | The editor's own thumbnail capture, rendered, written into the pack copy ([editor](#editor)) |

**Comparing.** Products are data, never code: each side runs its own binary, and the tool joins
the rows and prints `equal: N rows` or the first differences (`--rows N`), with the whole diff in
`compare/NAME/diff.json`. Values compare as JSON: `1` and `1.0` differ, so a bitwise product stays
bitwise. A save is never handed from one build to the other (`SAVE-14`): each side builds its own
scenes from the spec.

**Dev's SIM-02 record.** `tools/sim02_fingerprints.json` holds dev's day fingerprints for the
four envelope runs (14 days each, with households, employed, deliveries and trip failures) and
the commit and test binary that made them. A round that must leave the simulation unchanged runs
`sim02` on its branch and compares with `--base recorded`, without building a control. The
coordinator refreshes the file at each landing that moves a fingerprint (`record sim02` on dev's
own run) and commits it with the landing; a record older than dev's simulation code is a stale
control, so the comparison prints the record's commit.

**Chains.** A chain file lists steps; paths are relative to the round (`"round"`, default the
file's folder). A failed step stops the chain unless it says `"continue": true`. Each step kind
knows its locks, so a chain never orders them by hand:

```json
{"v": 1, "name": "finish", "steps": [
  {"kind": "wait", "name": "stills", "pid_file": "logs/stills.pid"},
  {"kind": "build", "wt": "wt", "tag": "br", "what": ["bins", "test"]},
  {"kind": "sim02", "tag": "br", "wt": "wt"},
  {"kind": "clippy", "wt": "wt"},
  {"kind": "gate", "wt": "wt"},
  {"kind": "timing", "wt": "wt", "level": "R", "control": "ctl", "branch": "br", "base": "dev"}]}
```

| Kind | Fields | Runs |
|---|---|---|
| `build` | `wt`, `tag`, `what`, `profile` (default `release`; `quick` for city runs) | `tools/game.py build` |
| `clippy` | `wt` | `cargo clippy --all-targets` through the build slot, which takes the shared `.timing.lock` itself once it has a slot (a waiting build holds nothing, `TOOLS-75`); the note counts warnings |
| `gate` | `wt`, `import` (default on) | the isolated import, then `.gate.lock` and exclusive `.timing.lock`, no displays, `METRUM_SKIP_GODOT_IMPORT_REPAIR=1`, `./run.sh --test`; the note is the gate's digest (the import's line only when the import failed) |
| `sim02` | `tag` or `binary`, `checks`, `artifacts`, `wt` | `sim02_gate.py` under `.run.lock`, then shared `.timing.lock` |
| `compare` | `args` | `tools/game.py compare ...` |
| `scene` | `tag`, `spec`, `out` | the tag's `metrum-game scene`, shared `.timing.lock` |
| `timing` | `wt`, `level`, `control`, `branch` (tags or test executable paths), `base`, `args` | `./run.sh --timing`, which takes its own locks and waits for a quiet machine; `args` may add the change's own benchmarks (`--bench NAME`, a test's short name or path) |
| `cmd` | `cmd` (a string for bash, or a list), `cwd`, `locks`, `godot` | anything else; `locks` from `gate`, `run`, `timing`, `timing-shared`, refused out of order; `godot: true` guards it |
| `wait` | `pid` or `pid_file`, `timeout_min` | waits until that process ends |
| `stills` | `job`, `args` | `tools/game.py stills shoot JOB [args]`, which takes `.run.lock` then `.timing.lock` exclusive per Godot launch (shared with `--untimed`); guarded |
| `editor` | `args` | `tools/game.py editor ARGS` (`validate\|export ...` hold the shared `.timing.lock`, `thumbnail` the stills' locks); guarded |

Every step is checked before the first runs. The status is `chain/NAME/status.json`, a log per
step beside it. Start a long chain with `--detach` (its own session; the PID is printed) or as a
background command, then `wait` on it: do not poll logs. `--from STEP` restarts at a step;
`chain stop DIR` stops a running one, so stopping needs no `kill`.

**The guard.** Every Godot step (the isolated import, the gate, a `cmd` marked `godot`) stats
the player's `~/.config/godot` folder, its `editor_settings-*.tres` and the game's app_userdata
folder and packs before and after. A change prints `GUARD: the player's Godot profile changed`
with each path's times and exits 4; a chain stops there. A pack path inside the player's profile
is refused the same way: copy the packs first.

**Baked paths.** `metrum-game` and `metrum-asset` are relocatable. A library test executable
reads its fixtures through its worktree's path, so `build` records that worktree and `clean`
refuses to remove it while `bin/T/lib-test` is kept; it also refuses when an unrecorded
executable in a `bin/` folder holds the worktree's path (`--unrecorded-ok` once known to be
relocatable). Remove the build first with `clean --bins bin/T`.

**Exit status:** 0 done or equal; 1 the answer is no (differs, a failed step, a failed gate); 2
usage or failure; 3 a build lacks a product's query; 4 a safety refusal (the guard, a player
path, a needed worktree); 5 still running when `wait` gave up. `--json` prints the full record.

**`./run.sh --help`** prints `run.sh`'s options and starts nothing. An option `run.sh` does not
know is refused (exit 2) before any build; the game's own arguments (`--asset-editor`,
`--world-editor`, `--benchmark`, `--generate-benchmark`, `--huge-map`,
`--gameplay-road-benchmark`) still pass through.

### Stills

A capture view may set `"look": "Golden Hour"` or any exact Tools > Looks
label. It overrides the view weather and hour, and the weather holds until
changed. Use one job hour for a sheet of looks to avoid repeating them.

`stills shoot JOB` takes pictures through the game: no capture script, view script or sheet
script is written by hand. A job file names the builds, the pack copy, the light and the scenes:

```json
{"v": 1, "name": "l3", "title": "...", "notes": "text for INDEX.txt",
 "sides": [{"tag": "ctl", "label": "dev"}, {"tag": "br", "label": "branch"}],
 "mods": "mods", "packs": ["kuopio", "parking", "vehicles"],
 "size": [1600, 1000], "hours": [10, 16], "weather": "clear", "grass": true,
 "fill_parking": true, "walls": "textured", "fov": 60, "saves_per_launch": 0,
 "views": [{"preset": "street,oblique"},
           {"preset": "drive,local:parking_rear:-4:-38:14:-4:-14:0.5", "where": "verdict=built", "buildings": 1}],
 "scenes": [{"name": "climb08", "spec": "specs/l3.json", "world": {"climb": 0.08}},
            {"name": "dump", "save": "$HILL_DUMP", "packs": ["mods"], "views": [{"name": "saved"}]}],
 "sheet": {"by": "lot", "enlarge": [[100, 2], [200, 4]]}}
```

- **Sides** are build tags of the round (`build --what bins,so`): each side's library, its
  worktree's Godot scripts (imported: `worktree new` does it), and its `metrum-game`. A side may
  hold its own pack copy, `"mods"` (an asset round's packs before and after on one build,
  `BUILD-07`): its Godot profile holds it and its scenes read it in place of every pack inside the
  job's `mods`; and `"assets"`, a map of the specs' asset ids to its own (a removed asset's
  predecessor shown beside its replacement): its lots' views keep the spec's names, so the sheets
  pair them. Each side
  builds its own saves from the specs (`world` overrides the spec's, for a climb sweep from one
  spec) and asks its own `metrum-game views` for the cameras (`preset`, `buildings`, `where`), so a
  save never passes between builds (`SAVE-14`). A view may also be given as it stands: `{"name",
  "eye": [x, y, z], "target": [x, y, z]}` in world metres, `{"name", "h": "cx,cz,eye,tx,tz,at"}`
  (heights above the ground), `{"file": "views.txt"}` (an earlier round's `name:cx,cz,...;...`
  views), or `{"name": "saved"}` for the save's own camera. A scene of a `save` takes `packs` for
  its views when no side file lies beside it; two scenes may share a save (another `hours`).
- **`"far"`** (`ECON-51` round PT-4b): the camera's far plane in metres, 3000 when left out; a view
  from kilometres away needs more.
- **One launch per side.** The committed capture script (`godot/scripts/benchmarks/
  stills_capture.gd`, this tree's copy on every side, so a base without it still shoots) loads
  each save in a fresh Main scene in the same process, as the rounds' capture scripts loaded
  one, and takes every view at every hour, with `walls` `both` also the walls' flat colour
  (`_plain`). `saves_per_launch` splits a side's saves over several launches (0: all in one).
  **Checked** (round G2, fresh): the same save shot alone in two launches is bitwise equal (0
  pixels of 8 views); shot second in a launch it differs from that only in time-driven shading,
  the drifting cloud band in the sky and wind-moved far foliage: 0.12 to 2.1 % of the pixels a view,
  at most 74 pixels a view over 2 % of full scale. Shoot both sides of a comparison from the same
  job so a save has the same place in each launch, or use `saves_per_launch: 1` where a
  comparison must be bitwise against a single-save launch.
  Round L3's sheet (three saves, 20 views) is one launch of 2 min 02 s in Godot (L3: three
  launches); round W2B's 17 scene entries of 13 saves, 268 frames with the walls both ways, one
  launch of 13 min 28 s a side (W2B: 35 launches for its branch, 57 with the control), with the
  same frame names, 71 of them bitwise equal to W2B's from the day before and the median frame
  0.05 % changed.
- **Bins and street dirt** (`TOOLS-81`). Every load has the bins, the bin sheds and the dirt on the streets.
  The sand before a construction site's gate and the litter are not drawn: the game lays them round
  its own camera each frame, which the tool stops.
- **Parcels and switches** (`PARCEL-11` round X2). `"parcels": true` (the job's, or a scene's own)
  shows the parcel system's drawing as the zoning tool shows it (the tool itself off): since
  round V1 the parcels' fills and outlines and the zoned frontage, one drawing; each still waits
  until it has landed (`settled()` of `parcel_outlines.gd`; a build without it waits for the
  terrain alone). `"env": {"NAME": "value"}` is set for every `metrum-game` call and the Godot launch of
  the job, so one build shoots a variant switched at start-up; `shoot.json` and `INDEX.txt` record
  both.
- **The zoning tool's pointer and the interface** (`PARCEL-09` round V1, [`parcels.md`
  20.19](parcels.md#2019-as-built-round-v1)). A named view (`eye` and `target`, or `h`; never a
  preset's) may drive the zoning tool as a player does: `"pointer": {"control": "street"|"block",
  "value": CODE, "hover": [X, Z]}` moves the pointer to that ground point and waits for the
  hover's answer (with `block`, until the parcels the click gives have landed: round F8, 20.23); `"drag": [[X, Z], ...]` presses at the first point and moves through the others
  with the button held, a frame each, and is held open at the shot with its live parcels landed,
  then cancelled by a right-click; `"release": true` commits it instead, as the player's release
  (a scene zoned in the game, as the round's city was). Values are the bridge's codes (0 erase, 1
  to 9 the land uses, 10 keep empty). The tool runs as the build menu's zoning tiles run it, and the
  events go through its own script (`paint_tool.gd` reads the pointer from its events), so the
  stills show the tool's own drawing. `"ui": true` shows the game's interface over the world for
  the view. `"tooltip"` fails the shot: the build menu's zoning tiles have no tooltip card.
  Each image's `capture.json` row records what the tool said (`tool`: the status line, the
  hover's and the drag's words, the snaps, the previewed chunks). The job's views are checked
  before any build is read (`tools/test_game.py`, `test_a_view_drives_the_zoning_tool_and_shows_the_interface`).
- **Windows** (`ECON-74` round CH-V1). A named view's `"window"` opens one of the game's windows over
  the world and closes it after the shot: `{"building": [X, Z]}` the inspector of the building at that
  ground point, as a click there opens it; `{"economy": "Budget"|"Services"|"Policy"|"Population"|"Education"}` the
  Economy Overview on that page. `capture.json` records its texts (`tool.window`).
- **The Roundabout tool** (`ROAD-149`). A named view's `"roundabout": [X, Z]` holds the tool over that
  ground point: its outline, node markers and label, nothing placed. `capture.json` records the label
  and whether it would build (`tool.label`, `tool.valid`).
- **Map views** (`CIV-02`). A named view's `"overlay": "smoke"|"noise"|"deposits"` opens that view as
  the View menu does, with the interface and so its legend, and closes it after the shot.
  `capture.json` records the legend's words (`tool.legend`, empty for `deposits`).
- **A forest area before its click** (`ECON-82` round F5). A named view's `"area": {"building": I,
  "polygon": [[X, Z], ...]}` holds the industry tool with that area drawn for building `I`, the pointer on its
  first corner: the area, the gravel roads offered and the price label, nothing built. `capture.json` records
  the label, whether the click would build, how many roads are offered and how long the offer took
  (`tool.label`, `tool.can_build`, `tool.road_count`, `tool.took_ms`).
- **A look the game does not have yet** (`CIV-07`). A named view's `"trial": {"script": "smoke.gd", ...}`
  adds a `Node3D` script of the round's folder (relative to the job file) to the scene for the shot; its
  `show_trial(sim, scene, trial)` reads the other keys and returns what `capture.json` records (`trial`).
- **The paving without its kerbs** (`RENDER-108`). `"kerbs": false` (the job's, or a scene's own) leaves the
  kerbs of the lots' paving undrawn, so the edge the ground's shader draws is seen.
- **Playing on** (`ROAD-149`). A named view's `"play": SECONDS` (at most 600) runs the save on at normal
  speed before the shot, after the views before it, and stops it again: a drawn trailer follows the
  way it was drawn along, which no save holds, so a loaded one stands straight behind its truck.
- **Stood vehicles** (`ECON-82` round F4a). A named view's `"vehicles": [{"asset": "PACK:ID", "at": [X, Z],
  "turn": DEGREES, "empty": true, "paint": N, "lamps": BITS, "closeup": true}]` stands models of the job's packs parked on the ground for
  the shot, whether or not the game draws them (a forest machine, a towed unit): `turn` 0 points the
  nose at -Z and 90 at -X, `empty` hides the load, `paint` is a palette index, `lamps` the lamp bits
  ([per-car data](vehicles.md#per-car-data-16-floats-64-bytes): 1 lights, 2 brake, 64 beacon) and `closeup` the model the player drives.
- **Safety.** Only through an isolated profile (`godot_isolated.create`) holding a copy of the
  job's packs (a player path is refused, exit 4), gamescope headless at `size`, the P-cores,
  eight workers, `.run.lock` then `.timing.lock` exclusive; the player's Godot profile is
  stat'ed before and after every launch (exit 4). A failed launch keeps its profile.
- **Out** (`<round>/stills/NAME/`): `raw/<tag>/<scene>/<view>[_h<hour>][_plain].png` with
  `capture.json` (each image, whether the terrain settled before it), `saves/<tag>/`,
  `views/<tag>/<scene>.json`, `logs/`, `shoot.json` (builds, launches, times), then
  `sheets/*.png`, `phone/*.jpg` (at most 1,600 px a side) and `INDEX.txt`: the builds, the
  render settings, the job's notes, each scene's lots with their verdicts and pads, each sheet's
  panels and the frames not settled.
- **Sheets.** `by side` (default): per view, every side (and walls variant) side by side,
  labelled; a view 100 m or more from its target adds a row of the image centre enlarged x2, from
  200 m x4 (`enlarge`). `by lot`: per scene and view kind, the lots side by side with their
  verdicts (`built, pad 0.48 m`, `REFUSED: reason`), a row per side; a view of one lot alone
  is a sheet of its own. `by scene` (`BUILD-06` F3): one sheet a scene, a row per lot with each
  of its views' sides side by side, the first panel labelled with the lot's verdict (far views get
  no enlargement), so a shoot of one item a scene gives one phone JPEG an item; a scene's own
  `views` replace the job's. `stills sheet` redraws them from the raw frames.
- **`stills diff`** compares two PNG files or folders, or two sides of a shoot: per image the
  changed pixels (any channel), their share, the largest change and the pixels over 2 % and 5 %
  of full scale; difference images draw B in grey with changed pixels yellow, orange (over 2 %)
  or red (over 5 %). Exit 1 when any image differs: the visual rule's pixel counts.

### Editor

`editor validate|export --pack COPY --tag T [--ids A,B]` runs the real asset editor (build T's
library and scripts, headless, an isolated profile holding only a copy of the pack, `--
--asset-editor` as a user argument, so the editor runs in its own mode and sandbox world) over
named assets (default all): each opened as the asset browser opens it, then Validate & export's
issue list (`validate`), or the editor's own Validate & export (`export`), whose written files
are compared with the copy byte for byte. With `bin/T/metrum-asset` the tool's `check` issues
and warnings are compared too, and each part's box from the editor's own import of its model
against `glb_bounds` (a difference over 0.1 mm is listed). It replaces the rounds' hand-written
editor probes (L2, L3, WF), which passed `--asset-editor` as an engine argument and so validated
outside the editor's mode.
Out: `<round>/editor/<pack>-T/<asset>.json` (issues, warnings, the access list's notes and
rejections, the export's result line), `written/` (what the export wrote), `editor.json`,
`editor.log`. Exit 0 when every asset opened and is ready (and, exporting, identical); 1
otherwise.

**`editor thumbnail`** (`TOOLS-53`) gives an asset its own thumbnail: a `copy-asset` copy keeps
its source's. The editor runs rendered (gamescope's headless backend at 2560 x 1440, so its
preview pane is wider than the 1024 px thumbnail; the stills' locks and P-cores), opens each asset,
frames its mesh parts as Frame selection frames them all (the default, the user's choice of
2026-12-02; `--frame site` frames the whole lot with Frame entire asset), presses the Overview's "Capture thumbnail from preview…" and the framing's "Take snapshot",
and publishes through Validate & export; the folder it wrote replaces the asset's folder in the
pack copy (publication writes exactly the files the document references). The camera is the
editor's default orbit at that framing and the light its Day preset, so a thumbnail is the same
bytes in every launch. Out also: `<asset>.thumbnail.png` (decoded), `<asset>.render.png` (the
capture's own frame, cropped and resized as the capture does, lossless) and `.render.webp` (that
frame encoded as the capture encodes it), each compared: the thumbnail is byte-identical to the
encoded frame, and its changed pixels against the lossless frame (the WebP loss) and against the
copy's thumbnail before are printed. **Checked** (`TOOLS-53`, fresh): the Kuopio copy's
`machinery_factory_1_setback` and `rowhouse_1_setback` (copies of their sources): thumbnail
byte-identical to the capture frame's encoding; against the lossless frame 98.9 % of pixels move,
5.6 % by over 2 % of full scale, at most 35/255 (WebP at quality 0.9); against the source's
thumbnail they had, 100 % and 99.4 % of pixels changed; a second launch wrote byte-identical
thumbnails (0 pixels). 10 s a launch for two assets. Standardised per-class catalog rigs
remain later work ([asset editor](asset_editor.md)).

## Frozen test pack (`TOOLS-57`)

A frozen copy of twenty-seven live Kuopio assets in the repository, so an edit to the live pack never
reaches a test: a refresh is its own round, on the user's word, and moves the tests on purpose.
It replaced the hillside fixture's manifest mirrors (`hillside-kinds.json`,
`hillside-setback-kinds.json`) and `packs mirror`; asset rounds no longer touch repository
fixtures. Since `TOOLS-57` TP3 the benchmark cities register it through the city stock (below),
in place of the Kenney pack; the starter town and the tests moved off Kenney in TP2
([below](#round-tp2-the-tests-and-the-starter-town)).

**The contract** (stable: TP2 and TP3 build on it):

| What | Where | Rule |
|---|---|---|
| The pack | `godot/tests/mods/kuopio-test/` | pack id `kuopio-test` (its own: pack ids are kebab-case, so not `kuopio_test`; a save made on it never takes the live pack's manifests); `house_1`, `house_1_level_2`, `house_1_left`, `house_1_right` and their `_level_2`, `rowhouse_1`, `kiosk_1`, `barber_1`, `pharmacy_1`, `grocery_store_1`, `food_processing_factory_1`, `machinery_factory_1`, `grain_farm_1`, `coal_mine_1`, `power_plant_1`, since round L4b (2026-12-23) `steel_mill_1`, `electronics_plant_1`, and since `TOOLS-74` (2026-12-24) `components_factory_1`, `furniture_factory_1`, `paper_mill_1`, `office_1`, `fuel_station_small_1`, `restaurant_1`, `clinic_1`, `service_station_1`, `home_goods_store_1`; manifests byte for byte the live copy's, every model and colour texture (Git LFS), the ledgers (`model_sources/`), no thumbnails; a `keep` `.import` beside each imported file, as the other packs have; CC BY 4.0 in `pack.toml`; tests only, exports exclude `tests/*` |
| The freeze record | `kuopio-test/freeze.toml` | the live pack's commit, its commit date and how many paths differed from it, its version, the copy's and the freeze's dates, the asset list; one `[[added]]` table for each later `--add` (its ids, its copy's commit and version, the date, the pack's new version) |
| The bounds file | `godot/tests/lod0_bounds.txt` | `pack:asset`, part, LOD0 min and max (`f32` text from `metrum-game bounds`, the `glb_bounds` reader) for every part of `kuopio-test` and of the bundled `parking` pack (the hillside fixture places its small lot): the library's tests and `metrum-game` read the pack without its models |
| The digests | `godot/tests/frozen_pack.sha256` | `sha256sum` lines for `mods/kuopio-test` (the bundled packs' folder digest, a Git LFS stub read through its `oid`, so the same with or without LFS files) and `lod0_bounds.txt`; `the_frozen_pack_matches_its_recorded_digests` fails on a hand edit |
| The city packs | `godot/tests/city_packs.txt` | the packs the test cities (the starter town and the unit tests) register, by folder, one a line: never every pack under a folder |
| The city stock | `godot/tests/city_stock.txt` | the packs and named assets the benchmark cities register (TP3: `PopulatedCity`, the `SIM-02` envelope, the timing tiers, K22, the economy contract): a pack folder a line with its asset ids indented under it (twenty-six of the twenty-seven frozen assets: the kiosk left with `TOOLS-74`), the bundled `parking` and `vehicles` whole, the manifests without their parts' bounds (meshless sites, as the Kenney fixture's; the bounds file's are held for `SAVE-19`); an asset frozen later for a unit test enters no city, `SIM-02` record or timing baseline until a round names it here; the snapshot caches' key hashes this file and the named assets' manifests only (`stock.rs`) |

**Who reads it.** The library embeds the manifests and the bounds file
(`assets/test_pack.rs`): the hillside tests register `test_pack_entries`,
`metrum-game`'s `test` is the hillside kinds (the nine of the old mirror, `kuopio-test:` ids, the
small lot `parking:`) and `test:setback` the setback test versions (`_setback3`, `_setback5`,
test-only manifests in `assets/test_pack/setback_versions.json`) followed by the
machinery factory, `rowhouse_1` and the food factory; `rowhouse_2` is not frozen (it matched
`rowhouse_1`). Tests read a frozen manifest with `test_pack_manifest(id)`. The pack folder is an
ordinary pack for the game, the editor, `metrum-asset` and `metrum-game` (`--packs
godot/tests/mods/kuopio-test`). A third test (`the_bounds_file_holds_each_lod0_models_bounds`)
compares each bound with its model bit for bit where the LFS file is checked out.

**No test pack in a profile.** A development run no longer seeds `godot/tests/mods` into the
profile (`user_data_bootstrap.gd`) nor enables `kenney` by default (`mod_pack_config.gd`); a
profile seeded before keeps its copy until its owner removes it. The rendered tools
(`tools/stream_benchmark.py` rows and stills, `tools/graded_drag_probe.py`, `run.sh`'s gameplay
road benchmark) copy the checkout's city packs and the city stock's pack folders (TP3) into their
isolated profile and enable exactly them (`godot_isolated.py --mods checkout`), so their rows draw
the buildings the cities were built from;
before, they copied the player's installed packs (a `kenney` copy seeded on 2026-11-20 and never
updated). `tools/capture_parking.py` captures the frozen pack, or a pack copy given with `--mods`.
Godot tests' `TestPacks.mods_root()` copies the city packs only.

**Refresh.** `tools/game.py packs copy kuopio`, then `tools/game.py packs freeze --from
$ARTIFACTS/mods/kuopio --tag T` (a build's `metrum-game` for the bounds): the folder is replaced
whole, the version raised (`1.0.0` first, then the minor part), the record, bounds and digests
written. Then every test reading the pack is run, a moved expectation listed with its reason, and,
once the cities read the pack (TP3), `SIM-02` recorded again with a level-L session.

**Add an asset.** `tools/game.py packs freeze --from COPY --tag T --add ID[,ID]` puts only the
named assets into the folder that stands, by the same rules; no file of an earlier asset and no
earlier bounds line changes. An id already frozen, or missing from the copy, is refused. Name the
new ids in `FROZEN_ASSETS` (`tools/game.py`) and the library's list (`test_pack.rs`), after the
others, and in the city stock when the cities are to hold them. An asset with a ledger also enters
the doors pack (`DOORS` in `test_pack.rs`, `write_the_doors_pack`). The starter town and the
growth scenarios register a named list of their own (`TOWN` in `test_pack.rs`, since `TOOLS-74`),
so an asset frozen later changes no growing town.

**Round TP1** (2026-12-02, fresh unless said). Frozen from a `packs copy` of the live pack at
commit `905ffec30` (version 0.3.0) with 251 uncommitted paths, the owner's work in progress
(`BUILD-06` footprints among it): 388 files, 90.0 MiB, 361 of them LFS (244 distinct objects,
58.8 MiB), 81 parts' bounds.
- **Assets:** `compare asset-check` of the live copy against the frozen folder (release
  `metrum-asset`): all 16 `ready`, every field of every check equal but the asset's pack id, every
  way equal (`ways.txt`: 16 `equal`).
- **Hillside products:** `metrum-game product` of every hillside kind's grade sweep (climb 0-26 %,
  level and 10 % across, both sides; 16 kinds, 1,744 rows): dev's binary reading a manifest mirror
  built from the frozen pack and the branch's reading `test`/`test:setback` give byte-identical
  products. Against dev's own embedded mirrors, 14 kinds are equal but the pack id; two moved,
  both from content the mirrors lacked: the small parking lot builds 28 cells, not 24 (the mirror
  held its heater posts' bounds from before `RENDER-83` K2, 1.34 m below ground; the bounds file
  reads the current models), and `rowhouse_1` to 8 %, not 24 % (the live design moved its row
  about 6.3 m towards the street; the setback test expects 8 %). `rowhouse_2` is not frozen.
- **`SIM-02`:** `compare sim02 --base recorded --branch br`: 56 days, 56 same.
- **Profile:** the player's `mods/` and `~/.config/godot` keep every file's time and size (a listing
  before and after); the editor settings file is still at 2026-12-01 20:16:48.
- **Gates:** `./run.sh --test` through a `tools/game.py chain` `gate` step passed on the first run
  (rust 3,650 tests, the debug suite and `metrum_game`; godot-main; godot-vehicle); clippy adds no
  warning in changed code.

**Round TP3** (2026-12-02, fresh). The benchmark cities register the city stock
(`godot/tests/city_stock.txt`) instead of the Kenney pack; their layout, measurement and timing
bridge are in [`simulation.md`](simulation.md#frozen-stock-cities-tools-57-tp3). The tools:
`metrum-game query SAVE summary` reports the city's shape (buildings by asset, lanes, junctions,
usable parking places, docks), and a populated city scene's side file names its registry
`stock:$WT`, so later queries of the save register the stock (`fixture:$WT` stays the city packs,
the starter town's); `godot_isolated.py --mods checkout` copies the stock's pack folders beside the
city packs, each once. The synthetic test kiosk (`METRUM_TEST_KIOSK`) is retired: the stock's
`kiosk_1` was the one-cell store until `TOOLS-74` took it out of the cities.

### Round TP2: the tests and the starter town

`TOOLS-57` round TP2 (2026-12-02, branch `tools-57-tp2`, for review; fresh unless said).

- **The starter town** (`GrowthScenario::starter_town`, its producer town and every scenario
  test built on them) registers `install_town_assets`: the frozen assets but the kiosk, then the
  bundled parking lots and vehicles, embedded with each part's LOD0 bounds
  (`street_scene::town_entries`), so the town's sites, walls and yards read the bounds the game
  imports. The kiosk is left out: its `grocery_kiosk` store took the town's food demand (4 kiosks,
  no grocery on day 30), and the grocery cases follow a grocery. The paint is six cell rows deep
  (brush 70 m, was 40 m) so the deep lots fit, and the centre street's north half is medium
  density for the rowhouse. On day 30 (`metrum-game scene` with `ops` `run` 30 days, `query
  buildings`): 69 buildings, 50 houses (`house_1` and its left, right and level-2 kinds), 4
  rowhouses, a grocery, a pharmacy, a barber, 5 food and 7 machinery factories; the Kenney town
  had 106: 83 houses, a grocery, a pharmacy, a barber, 4 food plants and 16 milling machines.
- **Growth, old against new** (`rust/checks/tests/growth_scenario.rs`, release, dev `884428b43` against
  the branch; the town stops changing after its 10th day but for cash):

  | Town, day | Households | Residents | Employed / jobs | Vacant places | Firms (food, machinery, grocery, pharmacy, barber; farm, mine) | Treasury |
  |---|---|---|---|---|---|---|
  | Starter, 365, Kenney | 79 | 152 | 119 / 129 | 4 | 4, 16, 1, 1, 1 | 1,287,627 |
  | Starter, 365, frozen | 60 | 106 | 88 / 103 | 14 | 5, 7, 1, 1, 1 | 1,095,405 |
  | Starter, 731, Kenney | 79 | 152 | 119 / 129 | | 4, 16, 1, 1, 1 | 2,130,804 |
  | Starter, 731, frozen | 60 | 106 | 88 / 103 | 14 | 5, 7, 1, 1, 1 | 1,742,973 |
  | Producer, 365, Kenney | 82 | 157 | 122 / 130 | | 3, 17, 1, 1, 1; 1, 1 | 1,147,855 |
  | Producer, 365, frozen | 71 | 124 | 99 / 110 | | 5, 7, 1, 1, 1; 1, 1 | 835,906 |

  No firm went bankrupt on either side. Three of the four growth tests pass; the two-year
  acceptance fails its `DEM-02-C` vacancy bound alone (`DEM-03`; its other assertions pass with
  the bound skipped locally).
- **`DEM-03` fixed on the branch** (fresh, release, the fix before the dev merge): a demand home
  keeps its parcel id as its applicant seed from proposal to placement
  ([`demand.md`](demand.md#growth-redesign-dem-02)), and all four growth tests pass with the
  bound unchanged:

  | Town, day | Households | Residents | Employed / jobs | Vacant places | Firms (as above) | Treasury |
  |---|---|---|---|---|---|---|
  | Starter, 365, frozen | 62 | 110 | 89 / 103 | 7 | 5, 7, 1, 1, 1 | 1,087,920 |
  | Starter, 731, frozen | 62 | 110 | 89 / 103 | 7 | 5, 7, 1, 1, 1 | 1,728,231 |
  | Producer, 365, frozen | 67 | 117 | 98 / 110 | | 5, 7, 1, 1, 1; 1, 1 | 854,400 |

  On day 30 (`metrum-game scene`, `query buildings`): 69 buildings, 51 houses, 3 rowhouses and
  the same shops and factories; the 7 vacant places are 5 level-1 houses and 2 places in one
  rowhouse, against a reserve of 7 and one rowhouse of 6. No firm went bankrupt. On the branch
  merged with dev `fe194248f` (`TOOLS-57` TP3), `compare sim02 --base recorded`: 56 days, 56
  same as TP3's record, envelope and determinism without a failure, so the fix leaves the record
  as it stands; the gate (`./run.sh --test` through a chain `gate` step) passed on the first run:
  Rust 3,655 tests, godot-main and godot-vehicle; clippy adds no warning in a changed file.
- **Tests.** Every test naming a Kenney id reads a frozen one; tests that only labelled their own
  manifests `kenney` say `fixture`; `no_fixture_pack_asset_publishes_a_dock` became
  `the_town_stocks_docks_are_its_frozen_yards_with_a_freight_gate` (seven frozen yards, none of
  the bundled packs); the walk-plan tests read the frozen pack's embedded manifests and bounds;
  the two editor tests read the frozen pack beside the city packs; the freight-yard cases keep a
  yard's own freight gate. The four Godot fixtures' recorders place the frozen 2 x 2 houses, and
  `zoning_stock_test`, `road_tool_demolition_test`, `road_edit_demolition_test`,
  `placement_demolition_test` and `terrain_brush_tool_test` load `kuopio-test`; Godot's
  `TestPacks.mods_root()` links the frozen pack into the test profile (90 MiB, read only) beside
  its copies of the city packs. `save_and_load` loads into a town holding the saved game's assets.
  The populated-city tests (and the probes on city saves) stay on the city packs: TP3 moves them.
- **Defects found.** `DEM-03`: the two-year acceptance failed its vacancy bound alone (nothing
  relaxed). The user asked for a bound that follows building capacity; the day-30 save's
  buildings (`query buildings`, which now gives each building's `households` of `places`) showed
  12 empty one-household level-1 houses and 2 free places in one rowhouse, so no such bound fit.
  The analysis found the cause in the applicant stream, fixed above. `ZONE-28`: on the first town of the round, which still held the
  kiosk, the renumbered-permits continuation failed: a road split left cached generated cells a
  load regenerates otherwise (a probe: invalidating them after the edits made the two games
  equal); the final town passes that test, so no committed test reproduces it.
- **Checks** (all fresh): the gate (`./run.sh --test` through a chain `gate` step) on the branch
  merged with dev `151410f7a`: Rust 3,653 tests, one failure (the two-year acceptance,
  `DEM-03`), godot-main and godot-vehicle pass (the second gate's one-off
  `core_busy_input_test` failure, `TOOLS-55`, passed alone twice and in the rerun); the five
  moved Godot tests also passed alone on the round's library; `compare sim02 --base recorded`: 56 days, 56 same
  (record `e16e6df69`); clippy adds no warning in a changed file; the editor settings file kept
  its time.

## Extending the tools

- **No probes.** A round that would install a probe, copy a fixture or write a capture or chain
  script adds a query, a scene operation or a view preset to the tool on its branch instead, with
  a test, and lands it with the round.
- **Shared Rust, no game rules in the tool.** A new answer reads the simulation through an
  accessor in the owning subsystem's module (`pub(crate)`, as the allocator's `lot_verdicts`);
  the tool never reaches into private fields or decides an outcome. Scene builders live with the
  fixtures that use them (`street_scene.rs`); `metrum-asset` calls the editor's Rust, never a copy.
- **One file per query or operation** where it grows past a few lines, each with a unit test on a
  small scene (`game_cli/tests.rs`, `assets/cli/tests.rs`) and a row in the tables above. The
  binaries stay relocatable: data is embedded (`include_str!`) or passed as an argument, never
  read from the source tree at run time (`rust/checks/tests/metrum_game.rs` runs a copy from another
  folder).
- **Shapes** carry `"v"`; add fields, do not rename them. A product naming a query an older build
  lacks gets status 3, so the comparison says so instead of failing late.
- **Friction log.** For the first rounds that use a tool, keep `TOOL-LOG.md` in the round's
  folder: each step, the command, its time, and what was missing or fixed. Hand it back with the
  round.
