# Metrum Rise — Project Dashboard

This file is the live dashboard for current state, priorities, and links to the owning docs. It is intentionally summary-first.

The old monolithic ledger and numbered backlog are archived in [`archive/project_legacy_2026-04-09.md`](archive/project_legacy_2026-04-09.md). That archive is historical reference only, not the current planning source.

## Snapshot

Yards have round corners and a soft edge where they meet grass, and homes have no raised kerbs (`RENDER-108`, landed
2026-12-30; [landing record](simulation.md#landing-record-of-the-soft-yards-render-108-2026-12-30)).

The View menu shows [smoke](economy.md#smoke) and [noise](economy.md#noise) over the map with a
legend (`CIV-02`, 2026-12-29; [landing record](simulation.md#landing-record-of-smoke-and-noise-civ-02-2026-12-29)). Each household has a
[happiness](happiness.md) score that they and fifteen other causes move, streets no sweeper serves among them (`CIV-10`), shown on its home's card
and for the whole city on the Population page (`CIV-03`, landed 2026-12-30; [landing record](simulation.md#landing-record-of-happiness-civ-03-2026-12-30)); unhappy families move, the very unhappy leave, and the
city's mean paces its newcomers. A home rises a level only while its families are [happy enough](demand.md#level-changes)
(`CIV-09`). Residents [fall ill](economy.md#illness-and-hospitals-civ-04) for five days and stay home from work and school, which costs
their employer their share of its output and a pupil its school days; a [hospital](economy.md#the-hospital) heals them within a
day in its beds, for a [fee](economy.md#the-hospital-fee) if the player asks one. Most travel there themselves; one in three is fetched
by an [ambulance](economy.md#the-ambulances), which drives up to 1.4 times the limit with its blue lights on. An elder left without
care may die (`CIV-04`, landed 2026-12-31;
[landing record](simulation.md#landing-record-of-illness-hospitals-and-ambulances-civ-04-2026-12-31)). Save format 158.

Garbage trucks and street sweepers drive in the traffic like any lorry and stand at their base when idle (`TRAFFIC-61`, landed
2026-12-31; [landing record](simulation.md#landing-record-of-the-citys-vehicles-in-traffic-traffic-61-2026-12-31)).
A waste station has four trucks and a street depot four sweepers, one for each bay ([measured](traffic.md#service-vehicles), `TRAFFIC-58`).
A truck goes to the nearest full bins (`TRAFFIC-65`), and a car whose bay is taken away stays with its driver (`TRAFFIC-66`; 2026-12-31;
[landing record](simulation.md#landing-record-of-the-nearest-bins-cars-without-a-bay-and-dirty-streets-civ-10-2026-12-31)).

The full gate takes half the time it took on 2026-12-30, and a list with a ceiling keeps new test towns out (`CODE-45`;
[landing record](simulation.md#landing-record-of-the-faster-gate-code-45-2026-12-31)).

[Smoke](economy.md#chimney-smoke) rises from works' and homes' chimneys, looks only (`CIV-07`, 2026-12-31; [landing record](simulation.md#landing-record-of-smoke-happy-homes-and-the-bigger-depots-civ-07-2026-12-31)); it needs a pack whose assets state their chimneys.

[Roadside ditches (ROAD-155)](roads.md#roadside-ditches-road-155) now shape the ground beside gravel and paved shoulders, with rain-darkened bottoms and pipe mouths at through junctions.

Options → Graphics has [levels](terrain.md#the-graphics-levels-2027-01-02-render-134) from Low to Ultra (`RENDER-134`, 2027-01-02).
The game draws faster since 2027-01-01 (`RENDER-134` track): scripts [rest while nothing changes](terrain.md#scripts-rest-while-nothing-changes-2027-01-01-perf-53)
(`PERF-53`), and the forest floor is [read](terrain.md#the-forest-floor-is-read-in-the-background-2027-01-01-render-155) (`RENDER-155`)
and [laid out](terrain.md#the-forest-floor-is-laid-out-in-rust-2027-01-01-render-151) (`RENDER-151`) in the background in Rust. The water's meshes and the
batches of road edits are [one book each in Rust](terrain.md#streaming-core-render-32) (`RENDER-58`, `RENDER-51`).

Rain collects around some [street drains](roads.md#finnish-road-surface-and-markings-road-56).
The player's tyres throw spray, and [running drains](sound.md#rain) are audible nearby.

[Private construction](terrain.md#private-construction-rendering) now cuts the actual model
at its working height and builds scaffolding from its sections in every private zone.

The [summer atmosphere](terrain.md#summer-atmosphere-render-91) supplies the visible sky,
direct sunlight, ambient fill, [cloud lighting](terrain.md#summer-cloud-lighting-render-92) and distance haze from one scattering model.

The road tool keeps both routes when a stroke crosses a road twice and keeps the loop when a
stroke crosses itself. The shared topology adds degree-two nodes to keep both routes addressable
by their node pairs. [Road crossings (`ROAD-147`)](roads.md#crossing-a-road-twice-or-crossing-the-stroke-itself-road-147).

Gravel roads: the rule, cost and save flag (save format 148), the level section without kerbs,
the gravel look and the Roads menu's button, and an outer edge that thins into the grass but runs
full up to a lot's paving. Landed 2026-12-26. [Gravel roads (`ROAD-148`)](roads.md#gravel-roads-road-148).
The same grass creeps far less over the edges of walkways and sidewalks (`RENDER-106`, landed 2026-12-26),
in the colour and light of the verge beside them (`RENDER-147`, landed 2026-12-29).
A building on a gravel road has a gravel yard, without kerbs or bay lines (`RENDER-107`, landed 2026-12-26).

Two faults that kept a played city from loading are repaired: lots cut beside a placed building's land could
stand on a neighbour's lot (`PARCEL-102`, a load trims such a pair), and a load did not find the road of a lot
deeper than the apron on open land (`PARCEL-103`).

A frame while the camera sweeps over the map takes a third less main-thread time than right after the
vegetation and water merge, and still twice what it took before
([a moving frame's waste, `RENDER-135`](terrain.md#a-moving-frames-waste-2026-12-27-render-135)).

Shared mipmaps clear building-wall stripes and cut the building textures' memory to about a third; window bars stay visible at a distance, softer than before ([`RENDER-146`](asset_editor.md#imported-building-textures--render-146)).

Cul-de-sacs: an open turning circle at a road's end (save format 149) that
vehicles drive round, placed, undone and bulldozed with the Roundabout tool. Landed 2026-12-26; a
truck and trailer turns between the kerbs from 30 m on. The rim is a street side for the block
maker and takes a zoning drag with the street's sides; zoned, it is cut into 3 to 5 wedge lots, each
of which takes a house with its door and drive on the rim. The houses go with their circle and come
back with its undo.
[Turning circles (`ROAD-149`)](roads.md#turning-circles-road-149).

Veeti's icon UI (`UI-12`: HUD, menus, save browser, card inspectors, select-tool pick and highlights), with road
types' turn pockets (`ROAD-128`), posted speed limits with signs (`ROAD-129`) and build-menu icons (`TOOLS-30`),
landed on `dev` from the merge branch `icon-ui-merge`, ported to `dev`'s road tool: gated, and timed at level L in
merge form, level with `dev` ([timing](ui.md#landing-timing-of-the-icon-ui-merge-ui-12)); new costs, no limit: a
pocket type's hover and commit, and the HUD's 0.02-0.03 ms a frame; the select tool's hover is not measured. The user
played the merged branch on 2026-11-19 and accepted the UI's look ([HUD](ui.md#2-bottom-toolbar)); the
[pockets](roads.md#turn-pockets-road-95) and the speed signs still await the user's play test.

The bottom menu is rebuilt (`UI-24`): named tiles with pictures and prices in one panel for roads, zoning, buildings
and terrain, and a strip in its place while the player builds ([bottom toolbar](ui.md#2-bottom-toolbar)).
The five main menu buttons play [`ui.move`](sound.md) when the pointer enters each row.
[Vehicle audio](sound.md#traffic) uses a separate engine loop for truck models when available.
[Rain](terrain.md) falls, wets the ground and is [heard](sound.md#rain) (`RENDER-23`), and most people
on foot [open an umbrella](traffic.md#walker-drawing-render-71) in it.
[Driving audio](sound.md#the-driven-vehicle) has quieter road and wind loops, a forest road
without an echo, an electric scooter with a bell, and rotors cutting into trees.
A successful service or industry placement plays [`world.building_place`](sound.md) at the site.
The city's bins fill by who lives and works there, waste station trucks empty those full longest, and garbage left
lying gets sacks, a card row and the first [sign over buildings](ui.md#signs-over-buildings)
([garbage collection](vehicles.md#garbage-collection)).
The player can drive [the hearse](vehicles.md#the-hearse): two bearers fetch someone who died in the city and carry the
coffin in at the cemetery (`TOOLS-79`).
[World sounds](sound.md#where-sounds-are-heard) use the active camera for stereo and distance.
Clock controls have dedicated cues. [Building hums](sound.md#ambience) fade out by 36 m.
[Music](sound.md#music-player) plays from the main menu on: the player's own folders and
playlists, and music packs, with a card at the top right (`SOUND-03`).

Parking (`PARK-01`, `PARK-02`, `PARK-05`, Veeti's `feat/parking`) landed on `dev` on 2026-11-07 at
save format 118. The user accepted its `PERF-07` miss at 30k 32× (`PERF-17`): the gate fails there, on
building-change frames up to 9.33 ms with walkers' pose out. Since 2026-11-09 no test, benchmark or tool measures a 100k city (the user; `PERF-08` closed, `PERF-09` not measured): 30k is the largest measured city, and the game's ≥1M target is unchanged. A household's car now stands in a kerbside or lot bay, and a resident walks to it,
drives, parks and walks on, with the economy quoting the same trip; freight keeps its door-to-door
path until round 2b. The parking tick visits candidates from events, not every agent, parked cars
reach Godot through the render snapshot from cached poses, and a building stands on a road side
with a sidewalk (`ROAD-109`). Only format 118 loads
([save contract](simulation.md#save-bytes-road-68-k16)). See [Parking](traffic.md#parking).

On the branch `parcel` the cell zoning is removed (`PARCEL-12`, 2026-12-17) and the parcel system
([`parcels.md`](parcels.md)) is the only zoning; the next paragraph describes the cells as they
stand on `dev`.

Zoning cells, parcels and the painting preview are now drawn into the ground surface itself
(graded terrain included), so trees and buildings stand on them and roads stay clear; the overlay
meshes are gone ([ground mask](archive/zoning_cells_2026-12-17.md#ground-mask-rendering)). Veeti's branch came in as one
squashed commit in round `Z1` with two fixes, verified on the RX 7900 XTX (`ZONE-08`).

Veeti's road-render and signs/parking fixes are merged on `dev` (round `VM`): a graded page grows by device copy, so committed roads no longer drop out (`TERRAIN-21`; on Compatibility the move copies a CPU copy of the uploaded layers since round `T22`, landed on `dev`: `TERRAIN-22`), a ring entry's crossing sign carries B5 + D2 (`ROAD-62`), parking lots refuse walkways (`PARK-01`) and kerb bays save with renumbered roads (`PARK-05`).

Roads, road edits and service/industry placements now take zoned land instead of being refused by
it: the lots they cover go with their houses, the covered cells lose their paint, placed buildings,
fields and mine areas still refuse, and every tool outlines what it would demolish first (branch
`roads-over-zoning`, level L timing level with `dev`, waiting for the user's in-game test;
`ZONE-09`-`ZONE-11`, [zoning](archive/zoning_cells_2026-12-17.md#roads-road-edits-and-placements-over-zoned-land-zone-09-zone-10-zone-11)).

Painted land re-lays itself around a road, a road edit or a placement as unpainted land does: a
diagonal through a zoned block leaves no slivers, gaps or cells without a street, a removed road no
orphaned paint, no cell stands on a ring's island, and undo gives the old cells and paint back
exactly (branch `zone-relay-2`, rounds RL1 and RL2, not landed; `ZONE-14`, `ZONE-13` closed,
[zoning](archive/zoning_cells_2026-12-17.md#roads-road-edits-and-placements-over-zoned-land-zone-09-zone-10-zone-11)).

Camera moves are the next rendering focus (`RENDER-32`, planned and adopted 2026-11-11): on the
30k city a 1 s orbit turn spends 23.5 ms a frame in renderer scripts against 16.5 ms of GPU, led
by the graded tiles' residency, the vegetation's main-thread placement query and the cars' ground
solve. One Rust-owned streaming core (view, rings, a 2.0 ms streaming budget, pooled
`RenderingServer` objects) replaces each renderer's own bookkeeping over sixteen rounds, starting
with a wall-clock stream benchmark ([streaming core](terrain.md#streaming-core-render-32)). Its
second round (`RENDER-32-B`) puts the graded tiles' levels and bake queue in Rust: the 30k turn
is 3-4 ms faster a frame and a 100k load's graded tiles settle in 11 s instead of 34 s. The
third (`RENDER-32-C`) builds every vegetation instance buffer in Rust, bit for bit what the
GDScript built (Rust now owns the plants' appearance hash): Kuopio's turns are 3-5 ms faster.
`RENDER-32-D` (landed) runs the vegetation query on a background thread from a
snapshot: the vegetation's frame time on a turn falls from 6-11 ms to 1.5-2.7 ms, and Kuopio's
turns are twice as fast.
`RENDER-32-H` (landed) moves the street lights' night passes to Rust, bit for bit:
on the 30k city at night they cost 0.2 ms a frame instead of 5 ms, and night turns no longer cost
more than day turns. `RENDER-32-I` (landed) moves the graded renderer's
pages, copies, growth, installed tiles and bake hand-over to Rust, proven by replaying recorded
traces bit for bit: the graded residency work on a 100k turn falls from 2.5-2.8 ms a frame to 0.4, and the pooled
empty pages are bounded at 32 MiB (`TERRAIN-09`). `RENDER-32-E` (landed) installs the
vegetation through pooled `RenderingServer` objects from Rust under one 2.0 ms streaming budget a
frame, with no node per patch: stills identical, the vegetation's frame time on a 30k turn about
1 ms (control 1.6-1.8) and at most 1.5 ms of installs in any frame.
`RENDER-32-G` (accepted by the user 2026-11-12) stops re-solving and re-uploading cars that
stand still: the 30k city's agents cost 0.27 ms a paused frame instead of 4.4 ms, and 1.7 ms at
1x instead of 3.7. `RENDER-32-O` (landed) gives agents the draw distances the user
chose: walkers fade out from 0.8 km and end at 1.0 km, moving cars from 2.0 to 2.5 km, cut before
the snapshot poses them; nothing nearer changes. The 30k paused still runs at 7.5 ms instead of
8.4, and at 100k agents cost 2.0 ms a frame instead of 3.3 with half the primitives drawn.
`RENDER-32-J` (landed) moves the graded cell sets, wall faces and draw states to
Rust, replayed bit for bit: the cell rewrites on a 30k turn fall from 3.2-3.6 ms a frame to 0.5,
and the 30k 1 s turns run at 20 ms p50 (28-32 before `RENDER-32-B`). `RENDER-32-K` part 1 (landed)
draws those cells, walls and their materials as `RenderingServer` objects from
Rust with no node: stills identical, the cells' part of a turn 0.3-0.4 ms a frame instead of
0.5-0.8, and Kuopio's cell-set builds done within its load instead of 0.8 ms a frame after it.
`RENDER-32-K` part 2 (landed) writes the graded page uploads from Rust: a 30k turn
installs 12-23 % more tiles a frame in the same budget, stills identical (after fixing a grass
mask left stale by a cell set build), but the graded time a frame is unchanged, because the turns
keep the install budget full; the renderer test's waits are fixed (`TERRAIN-17`, `TERRAIN-24`).
`RENDER-32-K` part 3 (landed 2026-11-12) takes each finished graded tile from the simulation
to the page in Rust, without dictionaries or GDScript per tile: a 30k turn's graded time falls
from 1.2-1.4 ms a frame to 0.8-0.9 and its install queue keeps up; at 100k the install budget now
also counts the cell rewrites its installs cause, so the graded time is 1.4-1.5 ms against the
control's 1.5-1.6 with half again as many tiles a frame; the 0.5 / 1.0 ms bars stay missed.
`RENDER-32-K` part 4 (landed 2026-11-12, part 5 left) moves the graded edit batch and the road
preview's tiles to Rust, replayed bit for bit; T65's one rule, the tools' holds and the rest of the
renderer's deletion are part 5's, and `TERRAIN-23` (the drag probe's fast commit) is narrowed, not
fixed. `RENDER-32-K` part 5 (landed 2026-11-12) fixes `TERRAIN-23`: a click right after a drag now
installs its graded terrain in the same frame as its road, and the streaming audit's graded
cleanups are in (a page write checked against its own bake, golden traces in the gate, no entry
clone on install, freed pages forgotten); the last junction frames of T65 wait for the user's
choice of rule, and the renderer's deletion to an executor is still to come.
`RENDER-32-K` part 6 hands the graded renderer's resident patches from `terrain.gd` to the
streaming core (the book follows the terrain layer's activations, step changes, departures and
commits directly), puts the graded result path and edit batch under Rust tests without Godot
(`CODE-30`), and moves the patch lists' bookkeeping and the cell set builds into the book;
`terrain_graded_tiles.gd` is 1,347 lines (from 1,425), the rest of its deletion still to come.
`RENDER-32-K` part 7 moves the graded renderer's frame, its counters and perf parts, the readiness
latency and the test and probe readers into the book, and the Godot tests and older traces onto the
streaming core's entries; `terrain_graded_tiles.gd` is an executor of 611 lines (the Godot objects
it makes, the effects that need them and the traced simulation calls).
`RENDER-32-F` (landed)
moves the vegetation's residency, bands and staleness to Rust, decision for decision equal to the
GDScript on the benchmark's recorded paths: its frame time on a turn falls to 0.1-0.3 ms, and an
area draws from one grid tier in every frame.
`RENDER-32-L` (landed) evaluates a building part's level of detail only when the
camera has moved far enough that it could change, exactly as before otherwise, and draws the
building batches and their water reflections through the pooled `RenderingServer` objects: the
buildings' frame time on a 30k turn falls from 1.4-1.9 ms to 0.1-0.2 (0.3-0.5 ms at 100k against
3.5-5.1), the water reflection's hook from 0.3 ms a frame to 0.03, and the near canopy's detail swap
on zooms no longer reads its buffer back from the GPU (`RENDER-37`: 6-11 ms frames to 0.14 ms).
`RENDER-32-M` (landed 2026-11-12) decides the terrain and water patches' residency, mesh
levels and prewarm in Rust, decision for decision as the scripts did on the benchmark's recorded
paths: terrain and water cost 0.13-0.17 ms a frame on Kuopio's turns and pans (0.2-0.3 before), a
100k load's patch bookkeeping falls from 2.1 ms a frame to 0.01, and Kuopio is playable and
settled about 0.6 s sooner after a load (a terrain build 0.41 to 0.16 ms, its land cover built off
the main thread, and a post-load window at the control's own cost a frame). The stream benchmark gains a pond on the 30k city, made by a recorded recipe.
`RENDER-32-P` (landed 2026-11-12) streams a load's road chunks in one at a time,
nearest first with the near ring before the hand-over, instead of every chunk in the load's first
frame (one 1.4 s frame at 100k; now at most 33 ms of road work in any frame), draws the parked
cars through pooled objects with no node per chunk, keeps the zoning masks on a 2 km ring about
the camera, and retries a building frame the full slot pool refused until it draws whole
(`RENDER-42`).
The building batches' pooled objects are freed when the game scene goes and before a world load
lets go of their meshes (`RENDER-39`, `RENDER-41`, fixed 2026-11-12): no more `Parameter "mesh"
is null` bursts on a load or at quit, and no leaked rendering objects at exit.
With the simulation running (`PL1`, measured 2026-11-12, no behaviour change) the main thread's
largest costs are its blocking waits for the simulation core in per-frame queries (`CODE-26`: 0.5
ms a frame at 30k 1x, 2.9 at 30k 32x, 3.1 at 100k 1x, 44 at 100k 32x), the terrain's dirty-patch
commit on growth edits (`RENDER-40`: 8-23 ms frames at 30k, up to 442 ms at 100k) and Godot's own
draw (`RENDER-46`); the paused 30k turn's 6 ms over its GPU time is the draw's command replay, the
core waits, Rayon joins and X11 round trips
([record](terrain.md#where-the-frame-goes-with-the-simulation-running-pl1-2026-11-12)).
The renderers, the camera and the HUD no longer wait for the simulation core (`CODE-26`,
2026-11-13, for review): their per-frame queries (land cover revisions, coal pit revision, growth
summary, terrain, surface and camera-water heights) read values published with the render
snapshot, fresh in the frame of an edit. With the simulation running, the main thread's blocking
core waits fall from 0.6-39 ms a frame to at most 0.2 (the terrain's stale land cover query,
`RENDER-40`), and the 100k city's frame p50 at 32x from 43 to 18 ms; the non-road tools' hovers
still wait while their tool is active
([record](terrain.md#per-frame-queries-read-published-values-code-26-round-c26-2026-11-13)).
Where the GPU goes (`RENDER-44`, `RENDER-46`, measured 2026-11-13, no behaviour change): the
100k still's 99 M main-pass primitives are mostly building batches and parked cars beyond 1 km
(parked cars are drawn to the horizon; cars and walkers have no far mesh), and 73 % of them draw no
visible pixel (off-screen inside drawn batches, sub-pixel or occluded); the parked cars make 64-71 %
of the draws. A turn draws and binds what a still does: its dearer draws are cache misses and
install churn, not state changes. Ranked levers: one body surface per car mesh, the parked cars'
draw distance and far meshes (`RENDER-48`), a far building tier (`RENDER-49`), occlusion later
(`RENDER-50`) ([record](terrain.md#where-the-gpu-goes-render-44-render-46-2026-11-13)).
A car mesh's body is one surface since `RENDER-46` (round CS1, 2026-11-13, for review; no
visible change): the 30k still draws 2,736 instead of 6,009 times in the main pass and 860 instead
of 2,631 in the shadow pass, Godot's draw costs 1.4 ms less a still frame and 3.1 ms less a turn
frame, and the 30k 1 s turns run 3.7-4.2 ms faster ([record](terrain.md#one-body-surface-per-car-mesh-street-lights-left-in-their-cells-render-46-2026-11-13)).
Street light poles draw in chunk batches since `RENDER-46` lever 5 (round SL1, 2026-11-17, for review; the look trade-off accepted by the user): a batch per road chunk, kind and level of detail instead of per 64 m cell, each cell at the level its own batch had; the 30k still draws 526 fewer times in the main pass and 103 fewer in the shadow pass, Godot's draw costs 0.4-0.7 ms less a frame and the 0.5 s turns run 0.5-1.0 ms faster ([record](terrain.md#street-lights-in-chunk-batches-render-46-lever-5-round-sl1-2026-11-17)).
The load's first-use shader stalls are a first-run cost (`RENDER-43`, rounds R43 and R43b,
2026-11-17, landed, decisions for review): with warm caches no frame waits for a pipeline. The main menu
now compiles a first run's terrain, water, vegetation and grass pipelines from the launch: through the menu, cold loads settle 1.4-1.6 s (Kuopio) and 3.0-3.2 s (30k) sooner,
warm loads level. R43b also fixed a load cost it exposed: an asset reload journaled every site's
change as a graded site edit (1.7 s on the 30k city whenever the graded journal was on, every later
load in a session too); it now journals a reset
([record](terrain.md#first-use-pipelines-at-the-load-render-43-round-r43-2026-11-17)).
Round R43c (2026-11-19, landed with round R43d, which put the roads before the mirror, which brings leaving the menu at 6 s on a new game within A7's bar) paces the menu's prewarm a shader at a time and templates the rest of a first run's sets, the water mirror's 2x MSAA included: a first run with 15 s in the menu settles 3.9 s sooner on the Kuopio city ([record](terrain.md#round-r43c-the-paced-menu-prewarm-2026-11-19)).
Parked cars have the moving cars' draw distance since `RENDER-48` (round R48, 2026-11-13, stills
approved by the owner): they fade out between 2.0 and 2.5 km like the moving cars, and Godot skips a
parked batch with no car within 2.5 km. The 100k still draws 22 M fewer primitives (99 to 76 M) and
1,000 fewer batches, about 1.6 ms of GPU; the 30k city, mostly within 2.5 km, changes little
(far zooms 1.2-2.8 ms faster on the GPU, near views 0.02-0.07 ms slower: the fade's dither on the
near parked cars, kept by the owner). The
far car meshes wait for the replacement models (`RENDER-26`)
([record](terrain.md#parked-cars-draw-distance-render-48-2026-11-13)).
The agents' frame is prepared a frame ahead on the background pool since `RENDER-47` (round R47,
2026-11-13, for review): the walkers, the cars' smoothing and ground solve and the parked chunks of
one snapshot are prepared while the frame before is drawn, and the main thread only installs them
(the agents' main-thread time at 30k 1x from 1.3 to 0.3 ms a frame, at 100k 1x from 1.6 to 0.3). The moving cars and walkers cast the sun's shadow from shadow-only copies holding
only those within reach of the shadow range (`RENDER-15`'s `agents_near`, the owner's pick): the
30k city's shadow pass draws 23 M instead of 53 M primitives and takes 1.24 instead of 2.16 ms (the
100k city's 1.22 instead of 2.99 ms), 0.9 and 1.7 ms of GPU a frame by day, with stills identical ([record](terrain.md#car-smoothing-a-frame-ahead-and-near-only-agent-shadow-casters-render-47-render-15-round-r47-2026-11-13)).
The terrain no longer builds a land cover on the main thread (`RENDER-40`, round R40, 2026-11-16, for review): a patch whose land cover went stale after a growth edit gets it from a job on the background pool, and the bridge's synchronous query is gone, so no frame waits for the simulation core any more; a dirty batch with a patch on the world's border no longer rebuilds the border skirt when the border is unchanged. With the simulation running at 30k, the 32x still's frames over 33.3 ms fall from 6-7 to 0 and frames of terrain script over 2 ms from 269-277 to none at 1x and from 424-555 to 31-33 at 32x, the rest being large atomic batch commits at 32x ([record](terrain.md#the-stale-land-cover-off-the-main-thread-and-the-border-skirt-kept-render-40-round-r40-2026-11-16)).
The camera turn's CPU (`RENDER-46`, round R46b, 2026-11-17, for review): on the paused 30k 180-degree turns Godot's draw costs 1.7-2.6 ms more a frame than on the still for the same draws, mostly memory latency; surface rebuilds are no longer an owner (83-98 a frame) and hiding pooled slots by count would add them, so neither was built; the frame queries' site scan now skips far sites' polygons (0.20 to 0.035 ms a turn frame), the 1 s turns 0.1 ms faster ([record](terrain.md#where-the-camera-turns-cpu-goes-and-the-site-scans-reach-first-render-46-round-r46b-2026-11-17)).
The road tool's base class no longer draws the committed road chunks: `RENDER-52`'s first part
(round CB, 2026-11-13, for review) moved the chunk renderer (resident set, staging, holds,
validation, build, lights and signs) into `road_chunk_renderer.gd`, the road tool's child, with
no behaviour change, so the road tool rounds B-D build on a `network_tool.gd` that holds tool
code only. Measured first: a load installs a road chunk in one unit of 6-8 ms (most 30k and 100k
load frames with road work exceed the 4 ms hydration budget). Its second part (round CB2,
2026-11-13, for review) encodes a load's chunks in Godot's surface layout on the background pool,
bitwise equal to the GDScript build, and installs them a surface a part, the street lights in
1.0 ms slices, then one swap: a 30k load's road work is at most 3.6-4.4 ms a frame, 0-1 frames a
run over the 4 ms budget, single engine stalls in one lamp batch node (CB2c, 2026-11-14; control
9.1 ms, 49 frames over); round CB3 (2026-11-14, for review) draws the lamps on pooled server slots
built hidden in the load call, and no 30k load frame's road work passes 4.0 ms (five of five runs,
max 1.8-4.0 ms). Kuopio's first commits no longer make the lamp and sign models in one
frame; a mesh ledger shows the hydration's server meshes freed; edits still build in GDScript ([record](terrain.md#the-road-chunk-renderers-rust-half-render-52-round-cb-part-2-2026-11-13)).
Several road strokes can commit as one transaction (`ROAD-112` rounds F and F2, 2026-11-13/14,
ready to land; no tool uses it yet): every stroke is judged before any land is taken, a refused
stroke changes nothing, one undo takes the batch back, and undo now refunds what a road edit
charged (strokes, widenings, pockets, roundabouts). A batch equals its strokes committed one by
one, bitwise (the user kept exact lots, 2026-11-14); at 30k eight strokes take 73-75 ms, 0.96-0.98
of the bar of eight single cores, the lot plans between strokes and one tail
([record](roads.md#batch-commit-grouped-undo-and-undo-refund-round-f)).
`RENDER-32-N` (2026-11-13, for review) measured how many frames a chunk that comes into view
waits before it draws, per layer, on 0.5 s turns, a far zoom-out to 40 km and a zoom from there to
the street: terrain, water, graded ground and buildings draw within three frames; the vegetation
did not (trees up to 32 frames late on the 30k city, gaps of up to 23 frames on Kuopio). The
vegetation now prepares the patches the camera can reach next while the view is still, and keeps
installed patches' products for a turn back (64 MB at most): the 30k coarse trees draw at once
(was up to 32 frames late) and the fine ones' worst waits are 6-13 frames (was 18); Kuopio's are
now limited by the per-frame install budget
(`RENDER-32-Q`). `CODE-12` stays open for the rest (record in
[terrain.md](terrain.md#entered-to-drawn-and-the-vegetations-prepared-set-render-32-n-code-12-2026-11-13)).
Part 2 (2026-11-13, for review) prepares each tree patch for every detail level the camera can
ask for next, reaches along a zoom in or out, and prepares gaps before detail changes: on the 30k
city trees now draw within two frames on every measured motion; Kuopio's turns wait only for the
install budget, its far zooms still partly for preparation (less than before); with the
simulation running the preparation now yields to the game and costs a still view nothing measurable
([record](terrain.md#the-vegetations-band-variants-and-the-zoom-line-render-32-n-part-2-code-12-2026-11-13)).
`RENDER-32-Q` (2026-11-13, for review) closes the streaming track: every renderer's per-frame
install work (vegetation, terrain and water patches, graded ground, building batches and
construction sites, the terrain's edit commits, the water's meshes) now shares one 2.0 ms ledger a
frame, with gaps in view served before upgrades. Paused, every turn frame of the 30k city and
Kuopio stays inside it; Kuopio's trees no longer wait for the budget on turns (worst waits 7
frames to 1). With the simulation running, a growing city's terrain commits spread over frames
(the 30k city's worst commit frame 25 ms to 12, the 100k city's 71 ms to 18); what remains waits
for `CODE-26` (the core published to the renderers) and `RENDER-30` (construction sites off the
main thread) ([record](terrain.md#the-frames-install-ledger-and-the-tracks-close-out-render-32-q-2026-11-13)).
The second streaming audit's fixes (AX, 2026-11-13, for review) change nothing on screen: a view
needing more building slots than the pool has keeps updating the parts that fit instead of
freezing every building, the trees' prepared store is bounded by the memory it really holds
(120 MiB), and the settle-point digests now cover the vegetation
([record](terrain.md#the-second-streaming-audits-fixes-ax-2026-11-13)).
The graded ground's material edges and road seams no longer flicker from frame to frame
(`RENDER-38`, fixed 2026-11-12): their shading is defined at the edges, which keeps the 30k
city's stills byte-identical run to run again, at the control's GPU and frame time.

Graded terrain now stays visible with a temporal upscaler (any render scale below Native, on every platform):
complete cell-buffer publication fixes `TERRAIN-10`, reproduced and verified under Metal,
Vulkan/MoltenVK and Linux Vulkan, without slowing streaming or setup
([terrain renderer contract](terrain.md#godot-tile-renderer)).

The conditions wheel (C) and stills share seven summer scenes; the wheel also sets the time of day and the weather, and Live returns both to the clock and the schedule ([UI-23](ui.md#conditions-wheel-ui-23)). After rain holds full puddles under broken clouds. A low sun can bring a rainbow both there and after scheduled rain. The same daily weather draws select mist, aerosol haze and high ice in ordinary play. Golden Hour and Midsummer Sunset preview a fair day with both haze and ice ([RENDER-93](terrain.md#summer-looks-render-93)).

The sky now has weather: volumetric clouds that drift on simulation time and are saved with the city, cloud shadows on every lit surface (terrain, water, trees, roads, buildings, cars and pedestrians) that darken the sun as fully as a tree's shadow down to sunset, and cloud reflections in the water ([RENDER-16](terrain.md)). At night, stars and a Milky Way turn with the clock behind the clouds ([RENDER-17](terrain.md)). The weather changes by itself on a seeded, saved schedule, and Tools > Weather holds a chosen scenario or Tools > Looks sets a time and weather in one click ([RENDER-20](roadmap.md)). Trees and water now share one wind that follows the weather and holds still while paused ([RENDER-18](terrain.md)), and on calm mornings mist gathers over the lakes and burns off by ten ([RENDER-19](terrain.md)). Storms come in gusts that bend whole stands of trees, roughen the lakes and roll wind waves across meadows and grain fields ([RENDER-22](terrain.md)); the first GPU grass draws near a low camera ([VEG-23](terrain.md#gpu-grass-prototype--veg-23)), and lakes reflect the stars and the Milky Way at night. The wind now wanders with each weather change, turning and changing speed, and a cirrus layer drifts above the cumulus on its own faster wind ([RENDER-25](roadmap.md)); the moon keeps a month, drifting east among the stars and waxing and waning ([RENDER-24](terrain.md)). Storms now rain: the deck darkens and the ground, roads and roofs go dark and wet; falling streaks and water rings were removed as fake until rain is done properly ([RENDER-23](terrain.md)).

The asset editor's **Preview** button now shows a building's yard as the game would plant it: real hedge modules and the trees, shrubs and flowers its planting areas grow, from the same Rust planners as a spawned house; **Reroll** shows another layout and **Exit preview** returns to editing, all without touching the asset ([TOOLS-14](asset_editor.md#yard-planting)).

Cars now turn around only where the lanes allow it: at dead ends, or by looping, for example
around a roundabout. Routes, commute quotes and same-junction trips follow that rule at both
trip ends, and routes saved under the old rules are replanned on load. The dumped city that
looped cars through impossible U-turns now replays with no trip failures
([NET-07/NET-08](entrance_and_exit.md#vehicle-u-turn-routing-contract-net-07-net-08)).

Lane acquisition now shares one mode/ownership contract across movement, road edits and debug
spawning; save/load use the same checks ([TRAFFIC-02](traffic.md#shared-lane-occupancy-contract-traffic-02)).
The saved-city pedestrian/vehicle-lane mismatch remains under investigation; the original
transition has not been reproduced.

Cars that start at a node (border freight, arrival carriers, replans at a node) now wait there until
their first lane has room instead of stacking on its first metre; the saved 100k city no longer
ends its day with hundreds of vehicles on one point, and the waiting vehicles cost less agent-tick
time than the serial hold would. The hold shows the border's real throughput, which the stacking
hid: at 10k about 1,900 vehicles wait at the single border by the end of a day and the out-of-stock
rate rises by about 0.02 ([TRAFFIC-07](traffic.md#junction-connectors)). Vehicles placed on the
road outside movement (a removed building's occupants, road-edit reattachment, an aborted
driveway entry) likewise wait at their attach point for a gap: a business failing beside a jammed
road no longer drops its whole egress queue onto one point, and the saved 100k day ends with no
lane over capacity ([TRAFFIC-11](traffic.md#junction-connectors)). Cars now reach a door at their
lane's very end and detach only on their route's last visit to the door's lane
([TRAFFIC-15, TRAFFIC-13](traffic.md#detach-rule-traffic-15-traffic-13)). Junction turn connectors are built
from the roadbed layout's mouth frames as tangent arcs or biarcs and stay on the carriageway at
every junction of the demo save, the Kuopio save and the 100k city
([TRAFFIC-12](traffic.md#junction-connectors)). A closed ring of full lanes can stand still for days, now
visible as waiting cars instead of stacking. The 100k city's only
ring came from shoppers who could never reach a door at a lane's end and circled the block until it
locked; with that fixed the city built to day 12 has no ring. A gridlock check once a game minute
now finds rings of waiting cars, sends one car with a free way out on a detour, and shows rings
with no way out to the player as a notice and a ring round each locked junction; its state is
saved (save format 109) ([TRAFFIC-14](traffic.md#gridlock-check-traffic-14)). Connector heads that
wait at a full exit brake to a stop ([TRAFFIC-16](traffic.md#junction-speeds)); that slows
saturated junctions (30k deliveries -13.5%), and the 100k ring it causes is detoured whenever it
locks.

On multi-lane roads each lane now serves its share of a junction's movements instead of every
lane turning everywhere: every lane goes straight where straight on exists, the innermost lane
also turns left and the outermost also right (the user's permissive default; the junction
inspection tool's whitelist restricts further), and a one-lane side street may turn into any lane.
Cars entering a multi-lane road take the lane their next turn needs, move into it before the
junction where there is room, and keep to it rather than overtake out of it; the lane lines are
solid over the last 20 m, where no car changes lanes. A car that misses its turn takes a legal one
and replans on a road its lane reaches. 1+1 streets are unchanged. On the dense 2+2 grid with 50 m
blocks missed turns fall from 68,635 to 10 a day; freight deliveries are 10% under `dev`'s on day one
and level over two days, a measurement under free-flow routing (`TRAFFIC-17`), not a gate
([TRAFFIC-23](roadmap.md)). Save format 114
([ROAD-94](roads.md#default-junction-lane-use-road-94),
[traffic.md](traffic.md#advance-lane-choice-road-94); landed on `dev`).

Approaches whose lanes serve different movements also carry turn arrows: a 2+2 four-way paints
left + straight on the inner lane and straight + right on the outer one, a 3+3 four-way left +
straight / straight / straight + right, a 2+2 T without a right turn left + straight / straight,
one arrow per lane 12 m before the junction. A lane the junction inspection tool's whitelist
lists shows its listed turns, even on a 1+1 street, and the paint now follows a whitelist edit at once. Uniform
approaches and 1+1 streets have no arrows ([ROAD-75](roads.md#finnish-road-surface-and-markings-road-56); landed
on `dev`).

A road can have a turn pocket before a junction: click the junction (select tool) and the Junction
window lists every incoming road with Left, Right and the length (20-300 m, arrows or typed). A
left pocket widens the road on the oncoming side, a right pocket on the kerb side, both on both;
the road tapers over a hidden lane transition, the pocket lane forks off the base lane, and cars
take it for their turn. Divided roads take a left pocket in the median. Zoning and buildings
follow each widened curb; a road joins a pocket road's far end; undo restores everything. Beside
a left pocket the centre line is a solid white no-crossing line and pockets of 40 m or more carry
a second set of arrows; the built-in 2-Lane Road now has its dashed centre line and multi-lane
undivided roads a solid one ([ROAD-106](roads.md#finnish-road-surface-and-markings-road-56)). Save
format 115 ([ROAD-95](roads.md#turn-pockets-road-95); landed on `dev` 2026-11-05).

A road can have its sidewalk on one side only: the road builder has Left and Right sidewalk
checkboxes and Road Properties changes a built road's sides
([ROAD-107](roads.md#one-sided-sidewalks-road-107)). A building stands on a side with a sidewalk:
a side without one makes no zoning cells, takes no placed building, and a sidewalk under a door
cannot be removed ([ROAD-109](zoning.md#road-no-build-flag)). The Roundabout tool (`O`) builds a ring on
empty ground or in place of a junction of 3 to 6 arms: one lane 30-60 m, two lanes 45-80 m,
one-way, 20 km/h, no zoning, a sidewalk on the outer side, one undo step, and bulldozing a ring
piece removes the whole ring. Roads join a bare ring from outside. Entering cars give way to the
ring; each entry has a B5 + D2 pole and a give-way triangle row. A ring has a real capacity, which a
plain junction lacks until `TRAFFIC-09`, so a ring on a city's busiest junction costs deliveries
([traffic.md](traffic.md#give-way-on-entry-to-a-roundabout-road-62)). Save format 117
([ROAD-62](roads.md#roundabouts-road-62); landed on `dev` 2026-11-06).

The road tool can build a tunnel through a hill: with Straight grade (`T` or the road options
checkbox; the tunnel toggle until `ROAD-112` round I) or an end's height handle lowered, a draft
keeps a straight grade through the ground, the stretch where the hill stands 5 m above the road
across its whole width becomes a tunnel between two approaches (on flat ground too: a cut ramp
down to a portal) and cars drive through; a draft that follows the ground is a grounded road. Tunnels under water, crossing
tunnels, strokes without enough cover across the bore and junctions below the ground in an
approach are refused with a reason. The tunnel is closed: a 0.5 m thick concrete lining (walls
and ceiling) around the road, lit by lamp strips every 10 m, and a flat concrete collar round
each mouth; no sky and no line of sun visible from inside. The approach runs in a walled cut:
vertical walls from the road's edge up to the natural ground, ending where the road reaches the
ground, and a wall over the collar where the hill rises higher; the hill beside the cut and over
the bore keeps its natural shape. Over a bore the cursor, zoning heights, vehicles and trees read the hill, and no
parcel or building fronts a tunnel or a bridge ([ROAD-61](roads.md#road-tunnels-road-61), done
2026-11-01).

Roads can again be attached beside an existing sloped three-way junction after loading a save.
Splitting an incident edge now retains its independently solved physical support knots, and the
topology-only junction finalizer adjusts those stations without rebuilding them from sparse control
geometry. All 11 refused strokes in the reported dump build independently against its original
network and installed asset packs (`ROAD-57`; see [`roads.md`](roads.md)).

Building assets can now line their yards with clipped hedges that a spawned house lays itself: rows cut at driveways and the entrance, corners closed and adjoining yards sharing one hedge, editable with the brushes and removed with the house unless the player changed them ([VEG-15](asset_editor.md#yard-hedges)). On sloping streets, hedges and yard plants now stand on the yard's graded lawn instead of sinking into it ([VEG-21](terrain.md#authored-trees-silhouette-shadows-yard-plants-and-rocks-2026-09-27)), and front hedges meet a neighbour's corner straight and without a gap ([VEG-22](asset_editor.md#yard-hedges)). Assets can also mark lawn planting areas that each spawned house fills with its own trees, shrubs or flowers, where players can plant trees too ([VEG-17](asset_editor.md#yard-planting)); six Finnish yard flowers can also be planted with the brush ([VEG-20](terrain.md#authored-trees-silhouette-shadows-yard-plants-and-rocks-2026-09-27)), and grow a back yard without moving the street side ([TOOLS-12](asset_editor.md#back-yards)). Hedge rows drawn with the brush now join at corners and snap to hedges already standing ([VEG-13](roadmap.md)), and hedges stay drawn out to the trees' far range as one box per straight run ([VEG-14](terrain.md)).

Trees, yard shrubs, clipped hedges and rocks are now Blender models; every tree casts its own baked silhouette in place of the old per-species lathe blob, and hedges are laid as rows with a line tool ([VEG-09 and VEG-10 details](terrain.md#authored-trees-silhouette-shadows-yard-plants-and-rocks-2026-09-27)). The brush now thickens gradually: each click or held tenth of a second adds 10 trees/ha until the preset's density ([VEG-11](terrain.md#gradual-brush--veg-11-2026-09-27)). From a distance, lone trees no longer sit on blurred forest-floor blots, far crowns grow up to 1.6x past the shadow range, and the far ground stand-in matches the authored trees' colour and crown-to-crown texture ([details](terrain.md#forest-from-a-distance-2026-09-28)). A far tree now renders within 12% of its near level at every tested pose: small pine crowns no longer vanish from its baked mips, and it catches the near crown's sun sheen ([VEG-12](terrain.md#impostor-refit-to-the-authored-trees--veg-12-2026-09-29)). Each impostor quad is now cropped to what its baked views draw, which takes a dense painted stand from `39.9` to `28.8 ms` of GPU at eye level ([details](terrain.md#impostor-quads-cropped-to-their-views-2026-09-30)).

Vegetation painting now uses live, clumped darts with separate tree, ground-cover and rock spacing, repeat-stamp stability, and single-plant bulldozing ([VEG-05 details and verification](terrain.md#natural-brush-proposals-and-independent-occupancy--veg-05-2026-09-26)).

- **Vegetation grid and near canopy (in progress)**: the vegetation scatter no longer rides the
  terrain grid. A two-tier grid subdivides only ground inside the near canopy and understory, and
  the per-frame staleness sweep caches its generation reads per owner. In a generator-density
  forest that took resident patches from 2518 to 415 and frame time from `27.66 ms` to `13.01 ms`
  with the GPU unchanged. The near band is back at `800 m` after `200 m` proved to be tuned on a
  brush-painted worst case. Foliage cards are cropped to their own alpha bounds, worth about
  `1.1 ms` of GPU from inside a dense stand. Past `SHADOW_PROXY_M` trees cast from the lathe
  crown rather than from the branched tree, worth `19.6 ms` of a close dense forest frame;
  inside it the branched tree still casts, because a proxy shadows the crown it stands in.
  Subdividing the near grid to 8 is worth `10 ms` of GPU and was rejected: it costs more than
  that in CPU spikes while the camera moves, because the residency sweep scales with the square
  of the subdivision. A third canopy level sits between the branched tree and the lathe: it
  keeps every foliage card and drops the interior wood, which is `41%` to `50%` of the near
  triangles and `25.8 ms` of a close painted-stand frame. Each tree dissolves from the full
  into the reduced level by its own distance over `45-55 m`, dithered like the impostor
  handover; a patch the band crosses draws both levels from one mesh. It replaced a whole-patch
  swap on the patch-centre distance, which popped trees `15 m` from the camera during an orbit. Past `250 m` every tree is now a
  hemi-octahedral impostor baked offline from the near tree, and the lathe only casts shadows.
  The painted stand drops from `40.0` to `23.6 ms` of GPU in the stand and from `52.0` to
  `16.5 ms` from the air. Trees stop receiving cast shadows past `120 m`, where every caster
  is a solid proxy that shadowed the trees inside it. Each tree now hands over to its own baked
  impostor by its own distance, dithered over `150-200 m`, instead of a patch at a time. A tree
  now keeps its form when its terrain patch changes between the fine and the coarse patch grid,
  and changes its shadow caster by its own distance rather than its patch's. The impostor is
  now lit by each tree's own yaw; see
  [the impostor lighting](terrain.md#each-impostor-is-lit-by-its-own-yaw-2026-09-25). Past
  `4.5 km` the ground stands in for the trees at their seen density; see
  [the far range](terrain.md#the-ground-stands-in-for-the-trees-past-the-far-range-2026-09-25).
  The forest floor now loses the sky its crowns hide, so a stand's floor in shade is no longer
  lighter than the meadow; see
  [the floor sky](terrain.md#the-forest-floor-loses-the-sky-its-crowns-hide-2026-09-26).
  Past the shadow range the floor now keeps the sun the open crowns pass and takes its shade
  down the sun ray, so a stand edge no longer turns black at `420 m`; see
  [the far floor](terrain.md#the-far-forest-floor-matches-the-shadows-it-replaces-2026-10-01).
  Pine, birch and aspen leaves are calibrated against forest photos, so a stand from the air
  is no longer nearly as bright as the meadow; see
  [the leaf albedo](terrain.md#leaf-albedo-of-pine-birch-and-aspen--calibrated-against-photos-2026-10-01).
  Crowns inside a stand now lose sun to their neighbours by a per-tree stand closure, which
  brings a stand from the air to the photographs' range and leaves lone trees unchanged; see
  [the stand sun](terrain.md#crowns-in-a-stand-lose-sun-to-their-neighbours-2026-10-01).
  Leaves no longer take a sun highlight, so crowns facing the sun stay green instead of turning
  white and flat; see [the leaf highlight](terrain.md#leaves-take-no-sun-highlight-2026-10-02).
  The pine is rebuilt to the Scots pine photo set, with longer crowns and real pine bark; see
  [the pine rebuild](terrain.md#pine-rebuilt-to-the-photo-set--veg-18-2026-10-03).
  Past the handover a tree's trunk zone is shaded, so a far stand no longer floats on lit
  trunks; see [the far stand](terrain.md#a-far-stand-is-dark-under-its-crowns-2026-09-26).
  Terrain residency now covers the cull distance in every direction, so a quick turn no longer
  builds the distance in view for about 2.5 s; terrain and water patches cull by their own
  footprint, which keeps the draw count under its old value (terrain.md, streaming list).
  See [the grid fix](terrain.md#a-tree-keeps-its-form-across-the-patch-grids-2026-09-25),
  [the per-tree handover](terrain.md#each-tree-hands-over-to-its-impostor-on-its-own-distance-2026-09-24),
  [the shadow fade](terrain.md#trees-stop-receiving-the-shadows-of-the-proxies-they-stand-in-2026-09-23),
  [the impostors](terrain.md#distant-trees-are-impostors-of-the-near-tree-2026-09-22),
  [the intermediate canopy measurements](terrain.md#the-branched-tree-at-half-the-wood-is-worth-26-ms-2026-09-22) and
  [the shadow proxy and the measurements behind it](terrain.md#trees-cast-from-the-lathe-crown-not-from-the-tree-2026-09-22).
- **Road preview modes (`ROAD-29`, done)**: Options → Gameplay selects Road only
  (faster, default) or Road and terrain. Changes apply immediately; full preview uses reversible
  terrain rendering and the same placement rules. Tests and rendered checks pass; release deployed. [Contract](archive/roads_legacy_surface_2026-10-23.md#player-selectable-road-preview-modes-road-29).

- **Junction preview refactor (`ROAD-28`, done)**: hover builds road/junction geometry;
  terrain reconstruction waits for click. The locality correction preserves connected roads
  outside junction/profile transitions, removes the blanket preview lift and reuses exact
  committed/previous-cursor geometry. A matched native moving-preview fixture improves flat
  median 20.2 → 17.1 ms and sloped 34.4 → 24.6 ms; genuinely changed junctions still need solving.
  Repeated identical-input worker cost stays near 1 ms through 100,000 background buildings;
  snapshot cost is measured separately. All 2,012 active Rust tests, four headless suites,
  rendered junction checks and Rustdoc pass. Release extension deployed. New geometry may
  intersect unchanged terrain during hover. See [scope, measurements and limits](archive/roads_legacy_surface_2026-10-23.md#junction-preview-without-terrain-reconstruction-road-28).

- **Road-generated cell zoning (`ZONE-04`, done; removed on the branch `parcel` by `PARCEL-12`,
  2026-12-17)**: 10 m square cells extend six rows on
  both sides of eligible roads. Compatible orthogonal junctions share a grid; curves and
  competing roads retain non-overlapping cells. Existing paint/buildings remain fixed when
  incompatible grids meet. Cells/Parcels controls expose Cell, Marquee, Fill and Brush with
  separate Erase; fill follows connected same-profile cells on one local grid.
  Manual parcels coexist through shared reservations. Asset-sized lots use ordinary demand,
  growth, redevelopment and demolition/undo. Save v67 preserves both workflows and loads older
  parcel saves. The release extension is deployed locally. Final verification: 2,004 Rust tests,
  four headless bridge suites, eight rendered layouts and warning-free Rustdoc.
  Post-handoff testing removed whole-grid dominance: shallower rows retain priority so both
  roads keep their frontage, while paint/erase preserves the displayed layout. Empty cells
  cut off from rectangular road-frontage support are removed after overlap resolution.
  Adding a junction now preserves the uninterrupted backside grid of the original straight
  road; endpoint coverage and split/restore phase handling are corrected. Fresh release
  verification passes 2,008 Rust tests and both zoning bridge suites. The earlier rear-cell
  support check added 25–27 µs to the small straight fixture.
  Road options now include a left-side Tool mode / Snapping panel. `Snap to zoning grid`
  aligns straight-road placement with nearby curb frames and road widths through the checkbox
  only. Grid directions attract the cursor nearby while other angles remain free. The Shift
  shortcut is removed. Road connections remain enabled.
  Fresh validation: 2,013 release Rust tests and the road-tool bridge suite pass; the updated
  extension is deployed. Locality measurements are recorded in the zoning document.
  Straight endpoint extensions now inherit both curb phases, closing gaps when the original
  length is not a cell multiple. All 2,016 Rust tests and both zoning bridge suites pass;
  the updated extension is deployed.
  See [feature handoff](archive/zoning_cells_2026-12-17.md#feature-handoff--zone-04).

- **Plot material consistency (`RENDER-13`, done)**: plot grass shares terrain's palette and
  settings; frontage, yards and sidewalks share paving sampling and lighting, with one
  road/yard shader body and material setup. Removed obsolete road-stripe logic alongside
  the old plot-grass implementation and duplicate tuning. Corrected native terrain export
  winding so frontage no longer shades as an underside; shared sky reflectance removes the
  remaining morning-shadow seam. Native export and real day-cycle rendering checks pass.
  Isolated frontage GPU time improves ~0.07 ms, with no measured cost from reflectance parity. [Validation and limits](terrain.md#plot-grass-and-frontage-materials--render-13).

- **Road markings at night (`RENDER-12`, done)**: crossings and lane lines now receive
  scene lighting instead of using an unshaded material. Rendered white/yellow paint checks
  pass; isolated matched 1080p GPU delta is under 0.01 ms. See [road lighting](roads.md#road-marking-lighting--render-12).

- **Window appearance (`RENDER-11`, done)**: saved **Model → Window brightness** control
  (0–10, default 3), brighter warm-white windows, stable variation between houses, AgX
  highlights and restrained bloom. Editor round trips and rendered gameplay/LOD checks pass;
  matched 1080p look fixture adds ~0.10 ms over SSIL alone. Tonemapping also softens daytime
  colours. [Contract and measurements](asset_editor.md#window-brightness-and-variation--render-11).

- **Window light spill (`RENDER-10`, done)**: visible lit windows illuminate nearby terrain,
  site ground and buildings through shared Forward+ SSIL. Existing schedules control spill;
  no per-window lights or city scans. Off-screen/hidden windows cannot contribute. Rendered
  receiver/schedule tests and editor regression pass; matched 1080p probe adds ~0.17 ms GPU
  on RX 7900 XTX (not a whole-city measurement). See
  [the spill contract and measurements](asset_editor.md#window-light-spill--render-10).

- **Building window emission (`RENDER-09`, done)**: deterministic
  house-by-house pre-sunset activation, residential bedtime/wake fades, all-night
  non-residential lighting and dark abandoned/unfinished buildings. Shared GPU schedules
  preserve batching and also drive Automatic in the asset editor. Release, rendered
  schedule/save-load checks and editor regressions pass; measured GPU cost is comparable. See
  [the runtime contract](asset_editor.md#gameplay-window-emission--render-09).

- **Building colour schemes (authoring and gameplay done)**: optional manifest schema, confirmed
  read-only discovery, explicit per-LOD material mapping, live preview across LODs and day/night,
  and draft/export/reopen round trips. Discovery can scan the original modelling folder, because
  publication copies only the albedo a model references. Gameplay selection (`RENDER-08`) derives
  an instance's scheme from its parcel and that parcel's redevelopment generation, so a street
  varies, a standing building never changes, and demolishing a plot rerolls both its colour and
  its spawned asset; spatial batches gain a scheme group, and Godot draws it with a
  whole-instance override or, for a multi-material tier, its own mesh, built through the same
  material code as the editor preview. See
  [the authoring contract](asset_editor.md#building-colour-schemes) and
  [the runtime contract](asset_editor.md#gameplay-colour-scheme-selection--render-08).

- **Gameplay building LODs (`RENDER-07`, done)**: spatial MultiMesh groups replace repeated
  per-asset city scans; Rust shares the editor's screen-size policy, variable chains and hysteresis.
  Group identity also carries the colour scheme (`RENDER-08`).
  Graphics → Building detail applies Performance/Balanced/Quality live. Tier resources are
  cached; unchanged views perform no LOD evaluation/upload. Lifecycle/fallback/selection checks,
  1,849 Rust tests, Godot regressions and rendered Kuopio review pass. Generated release GPU
  trials improved ~0.854→0.452 ms wide and ~2.480→0.224 ms street; switching adds bounded
  CPU/upload work. Automatic gameplay night windows and metre-field migration remain separate.
  See [the contract, measurements and limits](asset_editor.md#gameplay-building-lods--render-07).

- **Asset context menus (`TOOLS-07`, done)**: unified preview/list/library actions; explicit Rotate / R;
  cancellable creation/duplication, full-chain LOD edits and one-step undo. Rust prepares lossless
  commands and safe independent copies; original pack credits survive export, and recoverable
  Trash protects active/undo sources. Legacy handlers removed; group outlines rebuild once.
  Fresh acceptance: 19 Rust tests, all six editor suites, rendered light/dark/keyboard checks and
  matched release measurements pass; idle/picking/LOD costs remain comparable.
  See [the context-menu contract](asset_editor.md#context-menus-and-explicit-manipulation--tools-07).

- **Task-oriented asset authoring (`TOOLS-06`)**: type-first creation for seven building presets;
  Overview / Model / Site / Gameplay / Validate & export; contextual fields and read-only profile
  staffing; independent incomplete drafts, grouped undo/redo, dirty guards and confirmed conversions.
  Rust now owns authoring documents/history, drafts, pack/dependency publication and shared
  lot/polygon/LOD validation; duplicated GDScript backends and write-only state are removed.
  Precommit hardening fixes list selection, lossless LOD/draft editing and export validation;
  the unused direct-write exporter is removed. Fresh verification: 1,833 Rust tests, six asset
  suites, six adjacent bridge suites and four rendered editor suites pass.
  Startup now shows a welcome screen; assets open in Model with a bounded, collapsible 420-pixel
  inspector, contextual actions, and View → Reset layout. Library/log open on demand; missing meshes
  can be relinked and thumbnails survive publication. Toolbar/File **Export asset…** now opens the
  validation/destination review even with the inspector collapsed; draft open/save are secondary File actions.
  Model exposes the LOD chain and Add/Replace controls directly; clicking a tier previews it live,
  while Placement expands below. The read-only Source materials summary and its unused catalog
  are removed; preview emission and source materials are unchanged. Any tier can be relinked with undo/redo.
  Automatic highlights and targets the actually rendered LOD on mesh selection and zoom, without
  forcing it. Add/Replace and list clicks preview a tier temporarily; camera movement resumes
  Automatic so close-ups cannot stay stuck on an imported coarse tier.
  Replacing a LOD now updates the shared, saved mesh browse directory for subsequent pickers;
  picker layout saves preserve the newer directory preference.
  Projected-size diagnostics are tucked into collapsed LOD details; active LOD/triangles stay visible.
  Direct viewport clicks select any object and
  open its settings; visible anchor guides/labels take priority over the yard beneath them. Depth
  testing now hides frontage/site guides and hover outlines behind meshes; hidden anchors no longer
  intercept ordinary clicks, while Alt+click retains deliberate access to hidden targets. Triangle
  picking, hover feedback, Alt+click overlap cycling and thresholded drags remain; inspector tasks
  no longer restrict selection. Layout saves before tree exit, avoiding the detached-window error.
  The 1.8 m scale reference is directly selectable and freely draggable across the ground, including
  over yards/outside the lot; it preserves placement through preview rebuilds without touching asset history.
  Its toolbar switch has an opaque themed background so the label remains readable over the night sky.
  Generated authoring/startup/selection and rendered
  multi-size/100–200% UI-scale regressions pass. See
  [the contract and verification](asset_editor.md#task-oriented-building-authoring--tools-06).

- **Asset previews (`TOOLS-04`)**: placeholder scene templates are replaced by working day/night,
  emission and authored-LOD inspection. Window emission now follows preview time by default:
  Night lights supported windows automatically; manual material overrides remain preview-only.
  Comparison buildings retain textured, lit source materials with a subtle cool tint instead of
  the translucent blueprint override; their supported windows follow the same night controls.
  Mesh-part state, editor views and package I/O have separate
  owners; staged saves preserve complete LOD chains and external dependencies. Frontage/access guides
  share compact filled arrows, softer colors, fine outlines and lighter labels/handles. Roadside/traffic
  scenes remain deferred; gameplay building LOD switching is owned by `RENDER-07`.
  See [the editor contract and checks](asset_editor.md#working-building-previews-and-safe-packaging--tools-04).

- **Automatic asset LOD inspection (`TOOLS-05`)**: a shared Rust screen-size policy now drives
  cached automatic preview tiers, quality presets and temporary per-part inspection. Pixel/triangle
  readouts expose the decision; saved metre bands are preserved but do not drive the preview.
  Art calibration and schema migration remain separate work; spatial gameplay integration is
  owned by `RENDER-07`.
  See [the policy and verification scope](asset_editor.md#shared-lod-policy-and-automatic-inspection--tools-05).

- **Vegetation appearance**. Unmarked canopy above 24 m for birch and aspen or 28 m for conifers now tapers toward a kind-specific height ceiling. Pine point picks switch between young and mature meshes as the height changes. See [the canopy calibration](terrain.md#canopy-height-calibration) and [the tool contract](terrain.md#local-vegetation-experiment-v01).

- **Vegetation brush navigation**: the tool now owns the four brush options; Shift-wheel cycles them in sync with the dropdown, including while its popup is open. `E` and Remove share the erase toggle, and a fading world-space label names the option or erase mode above the disc, which the ground shaders paint (`VEG-29`). Ctrl-wheel sizes the brush. At point size, Up/Down selects a canopy height in metres. See [the tool contract](terrain.md#local-vegetation-experiment-v01).

- **Crown cohesion (`RENDER-06`, visually accepted)**: near foliage cores and cards now share smooth crown-volume lighting and stop assigning independent bright faces. Two-sided cards preserve authored normals on their backs; distant radiance is recalibrated to match. Geometry, placement, density and the atlas are unchanged. Fresh appearance, rendered LOD and wind checks pass; see [the change and measurements](terrain.md#crown-cohesion-candidate--2026-09-19).

- **Vegetation LOD material candidate (`RENDER-02`, partial)**: the distant shader now thins and darkens wood and filters its deterministic mask across derivative-selected octaves, because a lit trunk at a kilometre was the brightest thing on the mesh. A new apparent-height sweep from 64 down to 2 px then found the larger defect underneath: the near crown filled only 14.2% and 15.3% of its own silhouette, against 55.3% and 65.6% for the same meshes with opaque cards, so the baked foliage mask and not the geometry was removing three quarters of the canopy, and the mean near conifer read redder than it read green. Near fill also fell with distance, because a card's cluster vanished outright once a mip held one texel per cell. The mask now fills its atlas cell, carries denser clusters, and fills rather than vanishes when it stops resolving: near fill becomes 41.6% and 50.0% and no longer falls as a tree shrinks, which is the measured form of a forest that stopped gaining weight with every step the camera takes toward it. Those coverage steps then turned out to be measured through a blind spot: coverage is the fill of a crown's own bounding box and every level is rastered at one apparent height, so both of a crown's size terms are divided out, and the distant crowns were built at half the near crown's width because the lathe used the branch base radius where the near crown reaches past it and hangs cards beyond that. The distant lathe is now sized from the measured near foliage envelope, and the harness records `footprint` beside `coverage`. Ground cover at the switch, against the near crown, moves from 52.8%/47.1% to 101.7%/93.0% for conifer and from 47.2%/57.6% to 103.9%/88.4% for broadleaf. No triangle was added at any level for either species, and no range, instance, material or atlas changed anywhere in this work. Paired `E13` GPU captures on a GTX 1060 3GB then priced it: scatter cost moves by `-0.098` to `+0.224 ms` across five views, three of them negative, against a `5.8-6.9 ms` scatter and a `0.25 ms` within-trial spread, so the change is below the noise floor; the fill-bound 1.5x render-scale trial went down. Two of five views gained one draw call and at most `0.131%` primitives, from one more patch clearing frustum culling with the wider crown bounds, and video memory is unchanged. On screen the distant canopy darkens the ground it stands on by `42%` more than before. Patch granularity, distant wind and pine/variant collapse remain open. See [the measurements and verification limits](terrain.md#vegetation-lod-reference-measurements--render-02-2026-09-13).

- **Local experiment V04**: the vegetation branch adds a decorative tree preview to Kuopio. Tree patches now regenerate from the terrain surface generation, so a road or building edit clears the trees it covered without a world reload. An art-direction pass adds aerial perspective, dark water, bushes and rocks, and rebuilt scatter meshes. A fresh E13 capture on the GTX 1060 prices the scatter at 30-41% of GPU frame time from an eye-level 300 m horizon view, superseding the earlier 22% figure; the 9% laptop figure no longer applies and the laptop is still unmeasured. The scatter is vertex- and draw-bound rather than fill-bound: at 1.5x render scale its cost does not move while the rest of the frame nearly doubles. S1 adds deterministic near mesh variants (12/12/6/6) and a per-instance tint, sharing one material and leaving placement and LOD ranges unchanged. Patch upload now depends on patch distance: a patch past the near band skips the variant split, the tints and 36 of its 38 nodes, and the two crown levels share one instance whose mesh swaps at the mid boundary rather than a second uploaded copy. On a fixed headless fixture a near patch costs 18.0 ms and a far patch 2.9 ms, against 20.5 ms and 6.1 ms when every patch built every level. A near patch still exceeds a 60 fps frame and is not accepted; what is left is the placement loop, which rescans the payload once per species. Matched E13 runs across that change give identical draw calls, so the gating is an upload win only: Godot already culled the skipped instances by visibility range. Instance colour multiplies vertex colour, so no shader was needed; the tint has not been checked on screen. S2a replaces the near conifer and broadleaf crowns with a two-level branch skeleton and opaque foliage tufts, leaving the mid, far, bush and rock meshes alone. It costs 565 and 525 triangles against caps of 600 and 550, and 51 ms of startup against 31 ms. A matched E13 pair prices it: draw calls unchanged, primitives 4.34 M to 7.01 M at yaw 180, and the scatter from 30-41% to 42-51% of GPU frame time. The silhouette now reads as a branched tree rather than a cone, but opaque tufts hold less volume than the domes they replaced, so canopy mass and trunk occlusion both dropped and scattered trees show bare leader. S2b then adds three crossed alpha-scissor cards per branch tip as a second surface on the same mesh, sharing the uploaded transforms and adding no instances, with one procedural 128x128 mask and crown-outward normals. A third matched E13 run prices it at +0.6 ms: primitives rise only 4% while draw calls rise by 407, because a second surface is a second draw per near instance. Cut-outs are the cheaper way to add apparent foliage, and the crowns are visibly fuller for it. The scatter now costs 45-55% of GPU frame time. S3 then makes near trees and bushes sway, as a vertex displacement in two lean shaders sharing one include, with the per-plant phase read from the instance origin so no per-instance data is added and the sway weight authored into vertex colour alpha. Distant crowns and rocks stay rigid because their sway would be below a pixel. A fourth matched E13 run returns 0.27 to 0.60 ms with draw calls and primitives identical, because the two shaders replace StandardMaterial3D's general-purpose one on every near plant: the first change in this experiment that made the frame faster. Motion is verified by pixel-identical repeat captures with the scatter off against a 6% frame difference with it on. Still open: the conifer keeps a long bare trunk with foliage only in its upper half, and the wind's flutter term is per-plant rather than per-branch, so a crown translates rigidly instead of its tips moving independently. The palette is not yet calibrated and canopy density is unchanged. A baked 2x2 foliage atlas now supplies distinct broadleaf clusters and conifer sprays with offline coverage-corrected mips, preserving all geometry and sway weights; fresh headless catalogue medians are 65.026 ms before and 56.281 ms after. A forest-floor ground mask was tried and then removed: `woodland_field()` mirrored the scatter's `woodland()` in GLSL, but nothing linked the two at runtime, so the ground was coloured by a sine wave rather than by trees and the mask survived disabling the vegetation renderer entirely. `RENDER-05` now derives forest-floor land cover from the accepted generated and authored canopy: fixed 8 m R8 crown coverage replaces grass hue with litter, moss and duff at unchanged albedo luminance, while actual tree shadows supply occlusion. Coverage includes neighboring crowns and follows the existing terrain and vegetation revisions through reusable terrain texture stages. Understory density is quadrupled and bushes no longer cast shadows, measured together at `+1.89 ms` of scatter on `yaw180`. Quadrupling the canopy instead cost `+19.8 ms` and was rejected: scatter cost follows the square of range, and the canopy reaches `4500 m` against the understory's `420 m`, so the far band and not the near one is what blocks canopy density (`RENDER-04`). Birch now exists as eight of the twelve broadleaf variants with banded pale bark and its own atlas cell. Reference photographs then showed the land palette was systematically wrong in hue, not value: sunlit vegetation in the photographs measures hue `59-79` degrees against `98-115` for every authored green, and a fixed `3.00` chroma gain on the grass photo drove it to full saturation, which together produced the fluorescent open ground. The palette is rotated into the measured band, the gain is now `1.15`, topographic contour lines no longer draw outside the analysis overlays. The foliage palette is rotated with it, so trees no longer read bluer than the ground. The understory's six variants stop being one 3 m faceted cone and become boreal ground layer - blueberry and lingonberry mats, a grass tuft, a fern, prostrate juniper and one spruce sapling - at `36-64` triangles against a flat `64`, measured at `+7.26 ms` of scatter on `yaw180` against `+7.48 ms`. The generator's four hard-coded constants are now `VegetationConfig` - enabled, seed, stand coverage and canopy stems per hectare - chosen per world and persisted in the save at format version 60, with player edits now stored as a sparse cell-keyed delta in save format 61 (`VEG-01`). A tree is now addressable: a Terrain-submenu tool plants one species or clears plants, with a ground-ring cursor and drag strokes, and Rust's independent per-patch vegetation revision rebuilds only the touched patch without advancing any terrain generation. An untouched patch skips the edit store entirely through a coarse cell-block index, measured at 226.4 against 247.5 us for a canopy patch and 2.294 against 2.476 ms for its understory grid, with 100000 background edits elsewhere costing an unedited patch nothing. A road, building, terraform or committed farm field placed later now clears an authored plant as well as a generated one, re-derived on every fetch rather than stored, so removing the surface restores the plant. The tool is two controls, a species choice and a clear, because ctrl and the mouse wheel size the brush and the radius also selects the dispatch: at its minimum a plant lands under the cursor, and above it the disc fills a deterministic 4 m planting lattice (625 points/ha) plus generator candidates (`VEG-05`), bounded to a 256 m planting radius. The ground ring reports both, by size and by colour. Coverage only moves a threshold and is free; density sizes the grid cell and is clamped to four times the shipped grid, a renderer limit rather than a generator one (`RENDER-04`). The two-sine stand field is replaced by three octaves of value noise at a metric `500 m` stand size, because its wavelengths were fixed in metres and put the whole `500 m` sandbox world inside one stand. Scaling that size to the world instead was tried and measured wrong: global coverage stayed correct at `0.565` while the `2 km` window at spawn fell to `0.002` and an E13 probe lost half the resident trees, so local coverage is now pinned by a test. The new-game dialog opens after a world is picked and offers one Rust-owned Forest choice, Less | More, with no readout: Less is the shipped 0.565 coverage on an 11 m canopy grid (about 64 trees/ha) and More is 0.8 on the 8 m ceiling (about 122); it opens on Less with the unchanged seed; `start_new_game` carries them in, while `load_world_definition` keeps the shipped forest for the editor, the benchmarks and the probes. Every brush action is now reversible with `Ctrl+Z`: each edit records a bounded inverse journal of the cells it is about to change, sized O(changed cells) and allocating nothing for a cell the generator still owned, and a held drag mints a stroke id that merges its stamps into one history entry rather than filling the 30-entry stack with fragments of one gesture; the id rather than a first-stamp flag is what keeps a clear from attaching itself to the planting underneath it. An authored plant can now name the tree it is, not only its species: `AuthoredPlant` carries a renderer variant pinned over the appearance seed's own choice, biased so that zero is the unpinned case the generator and every earlier save write, persisted in save format 63 and packed into the existing lane five rather than a seventh float in the stride. Spruce and aspen were already in the world and unreachable, because there was nowhere to record which conifer or broadleaf the player meant. The brush is then driven by an eleven-entry preset table in Rust - four unpinned species, pine, spruce, birch and aspen, and three numbered mixes - each carrying the fraction of its 4 m lattice it keeps, its instance scale band and a weighted species mix, with `BRUSH_OPTIONS` only naming them. The brush offers nine of the eleven: the unpinned conifer and broadleaf stay in the table as what the generator plants, but are not offered, because once pine and spruce are both nameable a "conifer" is only an unnamed two-to-one mix of them. The first four ordinals plant exactly what they planted before. Density presets thin rather than densify, because the lattice is already above a real stand, and a stroke still clears nothing. Bulldoze now answers a vegetation target after its building and road queries, over a fixed 4 m cursor disc, and deletes that one plant through the brush's own clear rather than a new mutator, so it writes the same tombstone and takes one undo entry per click (`VEG-02`). See [the local experiment contract](terrain.md#local-vegetation-experiment-v01).

- **Day/night cycle (`RENDER-01`)**: scene lighting is now a pure function of the simulation's operational clock. A real solar-position solve drives the sun arc; the palette is keyed to solar elevation rather than to the clock, so sunrise and sunset are symmetric and golden hour, blue hour and a moonlit night all fall out of one curve. One key light carries the sun by day and the moon at night; the moon keeps a 29.5-day month, drifting east among the stars, rising later each day and lighting the ground by its phase (`RENDER-24`). Terrain, water and site ground follow through shader globals, so one write per frame relights every resident patch. New games now start at `07:30` instead of midnight. The cycle is cosmetic, so `Tools > Time of Day` now holds the light at `Morning`, `Midday`, `Afternoon`, `Evening` or `Midnight` while the clock keeps running, and `Follow Clock` returns to the cycle. Not yet done: no seasonal sweep, no street or window lighting at night, the pinned hour is not saved with the game, and the laptop cost is unmeasured. See [the lighting contract](terrain.md#14-terrain-site-ground-water-and-lighting-materials-are-runtime-presentation).

- **Scale target**: at least 1,000,000 total population across simulation tiers in one large world.
- **Simulation model**: full-FSM simulation stays inside the active area of interest; distant world regions are expected to degrade to coarser flow-field or aggregate simulation.
- **Current focus**: keep the playable small-to-medium city slice correct, deterministic, and scalable while the docs/planning cleanup continues and baseline water/render plus local road-build performance are hardened.
- **Zoning removal (`PARCEL-12`, done on the branch `parcel`, 2026-12-17)**: the cell zoning is removed: its cells and lots, their stores, paint tools, renderer, bridge functions, save tables and the `ZoningSystem` type are gone, and parcels are the only way land is zoned ([`parcels.md` section 22](parcels.md#22-removing-the-old-zoning-parcel-12)). Saves of format 137 and older are refused (`SAVE_VERSION` 138, no migration). [`zoning.md`](zoning.md) now owns only the zone profiles and the road no-build flag; the old contract is history in [`archive/zoning_cells_2026-12-17.md`](archive/zoning_cells_2026-12-17.md). The subsystem documents' remaining cell wording is `DOC-02`.
- **`PARCEL-77`**: a building on a joined plot takes a lot of it, the rest stays free ([parcels.md 10](parcels.md#10-joined-plots))
- **`PARCEL-80`**: land round an outer street corner is cut at the corner, for every land use ([parcels.md 3.9](parcels.md#39-street-sides-dead-ends-and-keys))
- **`PARCEL-86`** (landed 2026-12-23): residential high is cut in rows of parcels 30 to 40 m wide; a wide building takes a lot of two or three neighbours, a narrow rest going to the free parcel beside, and every family of buildings gets its turn ([parcels.md 20.34](parcels.md#2034-as-built-rows-of-apartment-parcels-parcel-86))

## Shipped Foundations

- **Road guide removal (`ROAD-27`)**: removed guiding lines, guide snapping, their global
  cache and the G shortcut. Zoning-grid snapping, road connections and active placement
  measurements remain. All 2,010 active Rust tests, both Godot cursor/preview suites and eight
  report tests pass; the release extension is deployed. See [road guide removal](archive/roads_legacy_surface_2026-10-23.md#road-guide-removal-road-27).

- **Road preview crash (`ROAD-26`)**: generated-carrier height lookup no longer indexes an
  empty candidate list during preview or commit validation. Missing support follows existing
  validation. All 2,014 Rust tests and both road-tool/continuous-preview Godot suites pass;
  updated extension deployed. See [`roads.md`](archive/roads_legacy_surface_2026-10-23.md#empty-generated-carrier-height-lookup-road-26).

- **Third-road placement (`ROAD-25`)**: node boundary export preserves distinct submillimetre
  segments, closing the reproduced Kuopio terrain ownership gaps. Rejected exact previews retain
  a visible red fallback and explanation. Road drawing waits for simulation acceptance; rejection
  keeps the stroke editable. Road logging no longer enables the cyan surface overlay implicitly.
  See [`roads.md`](archive/roads_legacy_surface_2026-10-23.md#third-road-boundary-and-placement-feedback-road-25).

- **Machinery upkeep (`ECON-09`)**: grain farms use 0.1 kg and coal mines 4 kg Machinery per hectare/day; food processors and utilities use building-level inputs. Paid OWA imports, small-consumer stock batches, startup funding and inspector stock/rates are integrated. Business/utility customers drive matching industrial demand. The audit unified restock/supplier logic, preserved small-shop shipment buffers, corrected net production headroom and city payroll/refund reporting, removed duplicate ledger/resource helpers and production constants, and rejected duplicate recipe ports. Depleted mines now stop creating jobs and Machinery demand; distress sales protect upkeep stock, and inventory fill counts shared input/output stock once. `machinery_factory_basic` is ready for the incoming four-worker industrial asset (Steel + Metals → 40 net Machinery/day); the production model itself is still user-created content. See [`economy.md`](economy.md#machinery-upkeep-econ-09) and [`asset_editor.md`](asset_editor.md).

- **Terrain reload and yard seams**: CDT cleanup now preserves distinct near-endpoint
  intersections instead of merging them by a dimensionless tolerance. This fixes the reproduced
  missing terrain patch without disabling mesh validation; terrain debugging also reports rejected
  patch publication. Shared-side sample welding now precedes containment in both adjacent tiles,
  closing the reproduced narrow commercial-yard gap without changing assets or flattening the
  graded apron. Contract revision 14 also fixes the `farms.sqlite` rejection: site and road guides
  share source heights, and building aprons grade both sides of tile boundaries.
  CDT export now also measures geometry in retained `f64` world coordinates before converting
  patch-local values to Godot buffers. This fixes the benchmark-city patch `(27, 0)`, where early
  `f32` conversion collapsed a valid sub-millimetre site edge and falsely rejected the patch as
  pathologically steep.
  See [`terrain.md`](terrain.md).
- **Level building yards (`EARTH-02`)**: buildings and usable yard interiors share a level pad; 2 m lot-edge strips provide graded road/neighbor/terrain tie-ins. Zoned, service and explicit industry placement now share support preparation, installation and site-terrain invalidation. Mixed 2D/3D frontage projection and the explicit-mode raw-height fallback are removed. Paired zoned/service tests compare final site and terrain geometry; `farms.sqlite` now reproduces and verifies the corrected terrain-rejection path; the original unsaved view remains unavailable. See [`earthworks.md`](earthworks.md).
- **Road network and routing**: modular `RegionGraph`, lane system, CCH pathfinding, road rendering, border nodes, and roadway editing are all live.
- **Zoning and building allocation** (as on `dev`; on the branch `parcel` the lots below are removed by `PARCEL-12` and land is zoned by [`parcels.md`](parcels.md)): Rust-owned road-aligned parcels, parcel occupancy, roadside building placement, vacancy indexing, and no-build edge flags are live. Road hover previews both sides using the selected zoning options; one press creates the valid lots (`ZONE-03`). Manual drags and automatic fill share a layout anchored to existing parcels, respecting mixed lot widths and the selected gap. Slopes, bends and endpoint rounding retain the shared spacing corrections. Every density uses the same terrain check for the selected lot dimensions, independent of assets. Missing compatible assets permit terrain-valid zoning while growth waits for suitable content. Actual site failures use red preview feedback without cursor warning text. See [`zoning.md`](zoning.md) and [`building_allocator.md`](building_allocator.md).
- **Entrance-aware movement**: the building entrance/exit rewrite is implemented through the exact-plan system described in [`entrance_and_exit.md`](entrance_and_exit.md), including the Phase 1–6 and Phase 8 slices already verified against the live code. Cars and pedestrians share road/pad/graded-terrain height ownership in both access directions; source terrain no longer overrides cut or filled yards. Off-lane cars now use mesh-sized rigid footprint support, including after interpolation, so grade breaks cannot bury the sampled bottom contacts despite a correctly grounded centre. The shared Rust solver preserves horizontal heading and remains level on wholly flat pads; lane/access handoffs do not blend across height owners.
- **Benchmark coverage**: Criterion covers live agent access and isolated road kernels; the chunk suite measures generation and fixed-payload Godot upload. Release gameplay measurements separate paired flat layouts, remote-grid scaling, pointer interaction, and pinned saved-city edits; authored Kuopio replays and Samply runs provide diagnostics. Comparisons require matched inputs, complete generation-matched output, and independent process pairs. See [`roads.md`](roads.md).
- **Economy foundation**: household records, building-centric daily economy, physical truck freight jobs, `OWA` fallback, exact entrance-side freight routing/ETA, household transfer disbursement (unemployment, pension, and child support), two-day building bankruptcy, short private-building construction timers, baseline fiscal revenue (income tax, household VAT, business profit tax, and daily property tax), live `CityFiscalPolicy` controls/save state, first city-owned service-building placement/funding, explicit field-backed grain farms, aggregate `service_store` commercial services, and the starter `grain -> packaged_food -> household_supplies` chain are all live. See [`economy.md`](economy.md).
- **Demand foundation**: Rust owns hourly admission and private development, with daily household
  departures. Admission checks bounded actual applicants against ready homes and live,
  revenue-backed jobs; construction jobs drive housing planning, not arrivals. Independent
  businesses reserve customers and workers, including households that can be housed before the
  workplace finishes. Queued placement revalidates those claims before spending owner equity.
  Housing counts actual asset capacity; citywide pressure no longer gates growth or decline.
  Failed-site clearance preserves healthy vacant buildings; departures use individual eligibility.
  The HUD shows actual project counts and concrete constraints. `DEM-02`'s three
  [exit criteria](demand.md#exit-criteria) (second-mix year, 10k time budget, no housing
  overbuild) pass on one build as of 2026-10-11.

- **Asset editor ground**: the preview now has flat terrain with a 10 m × 10 m grid
  continuing beyond the lot, using the game's terrain shader and shared grass textures.
  Unpainted lot areas use that same terrain material in both UI themes.
  It receives scene lighting and shadows; lot guides and authored
  surfaces remain above it. See [`asset_editor.md`](asset_editor.md).

- **Asset export save state (`TOOLS-06`)**: successful export clears the unsaved-change state,
  so immediately creating/opening another asset or closing the editor needs no draft prompt.
  Further edits remain guarded; failed exports preserve the dirty state and existing drafts
  remain untouched. See [`asset_editor.md`](asset_editor.md#task-oriented-building-authoring--tools-06).

- **Asset thumbnails (`TOOLS-06`)**: capture opens a framing mode that dims everything outside the
  crop, then writes a fixed 1024×768 WebP regardless of window size, so one image serves the editor
  list and in-game asset details. Captures retain the model, terrain and yard surfaces while
  omitting editor guides, labels, selection overlays, grids and comparison helpers. Visibility
  and interaction are restored after capture. See [`asset_editor.md`](asset_editor.md).

## Current Priorities

- **Parcels (`PARCEL-01` to `PARCEL-20`, planned; the user, 2026-12-05):** the zoning system is to
  be replaced entirely by land painted on the ground and split into parcels: skeleton strips for
  houses, a box split for industry, shops and city blocks, one validity rule (a building
  rectangle must fit), built parcels that never move, and larger buildings taking joined plots.
  Decided the same day: the nine land uses stay, a block is cut once by its majority land use,
  lots go from cells to metres, paint is inert under a road, and parks and "keep empty" are
  paint values that zone nothing.
  The contract, the evidence from a research prototype and the inventory of what today's zoning
  does are in [`parcels.md`](parcels.md) (accepted by the user 2026-12-05, `PARCEL-01` done).
  `PARCEL-02` built the foundation in `simulation/parcels/` (2026-12-05, for review): exact
  integer geometry, two independent checks, 299 real test blocks with the prototype's recorded
  results. `PARCEL-03` built the building rectangle and the box split on it (2026-12-05, for
  review): every test block gives the research prototype's parcels, free and with built
  parcels. `PARCEL-04` built the strips (2026-12-06, for review): every test block gives the
  prototype's house parcels, free and with built parcels; its check on the release platforms is
  open. `PARCEL-05` built the joined plots (2026-12-06, for review): a larger building takes a
  piece higher up the box split's tree or two to three neighbouring house parcels, picked by a
  stable hash; the prototype's sites are reproduced on every test block. The kernel's cost
  was then measured and cleaned with every result kept (2026-12-06, for review;
  [`parcels.md` section 13.5](parcels.md#135-as-built-the-kernels-cost)): a strips cut makes
  0.38 times the allocations and takes 92.5 us at the median for 113.0 (160.8 for 190.7 with
  a third of the parcels built), a box cut 0.67 times and 3 to 4 % less; the time is in the
  exact tests and the skeleton and grows with the square of a block's outline vertices. An
  exact early answer in the segment test then took 10 % more off a box cut at the mean, 12 to
  14 % on the largest test block and 1.5 % off a strips cut, every result kept. The
  game calls none of it; both zoning workflows stay
  live and [`zoning.md`](zoning.md) stays their contract until `PARCEL-12`.
  `PARCEL-06` round B1 (2026-12-05, for review): how the game makes blocks from its roads is
  designed in [`parcels.md` section 3](parcels.md#3-from-roads-to-blocks). Round B2 (2026-12-05,
  for review): the pure function is built and tested (`parcels::blocks`: closed blocks and
  large land from the roadbed's outer chains; 630 blocks of the 30,000-resident benchmark city
  with no defect). Round B3 (2026-12-06, for review): land that goes round a road is cut
  through its holes, and the box split runs on every block of that city, of the test layouts
  and of a town with bends with both checks clean (70 to 86 us a block on the city, 265 to
  271 us on curved streets). Round B4 (2026-12-06, for review): the strips run on every block
  too, with no fault and no panic (90 us a block on the city, 567 us on curved streets), and a
  block store keeps the blocks between road edits and equals blocks made from nothing after
  every edit of its tests. Round B4b (2026-12-06, for review): large land is read by place,
  from the chains near each 512 m cell, so the store's work follows the edit there too (an
  edit on a town's edge costs the same in a town four times as long); the city's 630 blocks
  are unchanged, and on streets off the world's axes a vertex on a cell line moves by at most
  1 mm. Round B5 (2026-12-06, for review): the performance contract is measured
  ([`parcels.md` section 3.12](parcels.md#312-performance-contract)): the block work after a
  road edit takes 0.28 ms (a street through a block) and 0.65 ms (a street out of the city's
  edge) on one worker against a bar of 1 ms, the same within 2 % in half the city and in twice
  the city; the adoption's bar and idle over a day stay open until something calls the store.
  Round C1 (2026-12-06, for review): the user's two land rules are built: land round a street
  side's end is covered by a quarter circle and a curb return no longer stands out past a short
  street, and a part of large land takes the land across a world cell line that its own streets
  reach (the city's west edge street has its full depth again). Round C2 (2026-12-06, for
  review): the reach rule the user decided is built: a deep closed block under the box split is
  cut only within 60.5 m of its streets (a 400 m block's deepest parcel goes from 171 m to
  60.5 m); the benchmark city's blocks are small and keep every parcel. Round CL2 (2026-12-11,
  branch `corner-land`, for review; the user's "option 2 + snap"): a street corner's land across
  a world cell line stays with the corner's block (`PARCEL-37`), and the zoning drag snaps within
  5 m to the feet of neighbouring parcels' corners beside the curb (`PARCEL-38`).
  `PARCEL-11` round D11 (2026-12-06, for review): an authored site in a parcel, its street, its
  ground, its yard and the drawing are designed on paper in
  [`parcels.md` section 18](parcels.md#181-a-site-in-a-parcel). Round 11a (2026-12-06, for
  review) built the site's pose in a parcel as a pure integer function with its saved form
  (`parcels::place`); nothing calls it.
  Round W1 (2026-12-06, for
  review; [`parcels.md` 19.13](parcels.md#1913-as-built-round-w1)): the block store runs in the
  game, unseen: a parcel book in the simulation core follows every road edit (a commit's job,
  adopted with the cell lots; other edits in place), equals blocks from nothing after each and
  after a load, costs an idle day nothing, and leaves every zoning product as it was. Round W2
  (2026-12-06, for review; [`parcels.md` 19.14](parcels.md#1914-as-built-round-w2)): the book
  keeps the free parcels of every painted block, cut again with each road edit, gesture and built
  parcel, equal to cuts from nothing after each; blocks name the road each street edge runs
  along. Paint in the game is not built, so the cache stays empty there.
  Round T2 (2026-12-06, for review; [`parcels.md` 19.17](parcels.md#1917-as-built-round-t2)):
  the paint can be drawn as a tint in the ground and the parcels as outlines on it, uploading only
  the chunks that changed; the scene shows them from round X0.
  Round T2b (2026-12-06, for review): the outlines' heights are read off the core, from the
  published surface on the background pool (the core held 0.02 to 0.03 ms a changed chunk,
  within the ground mask's budget), and a terrain edit lays again only the chunks it touches.
  `PARCEL-07` part 1 (2026-12-06, for review; [`parcels.md` section 5.2](parcels.md#52-as-built-the-need-and-the-profiles-from-assets-parcel-07-part-1)):
  each building asset's plot need is its cell lot in millimetres (the user: shipped assets as they
  are, tight needs with `PARCEL-12`), the profiles are computed from the assets without being put
  in force, and a price list shows that on the profiles in force a shipped house fits 69 to 81 %
  of the house parcels and a factory about 11 %. Residential medium on the houses' cut, row houses
  by joining, is confirmed (the user, 2026-12-06). Nothing in the game reads it.
  `PARCEL-09` part 1 (2026-12-06, for review): the paint is built in Rust with tests only
  (`parcels::paint`): the 2 m ground raster, the brush held by roads with its dead band, block
  fill and the stroke along a road side, gesture undo with preview equal to commit, and the
  two-land-use rule; built parcels of one method stand clean in blocks cut by the other
  ([`parcels.md` section 2](parcels.md#as-built-parcel-09-part-1)). Not wired, not saved.
  The wiring plan (round W0, 2026-12-06) is [`parcels.md` section 19](parcels.md#19-wiring-plan).
  `PARCEL-09` round T1 (2026-12-06, for review; [`parcels.md` 19.15](parcels.md#1915-as-built-round-t1)):
  the paint tool runs in the game, started from the debug console (`paint`): brush, block fill and
  the stroke along a road side through the bridge, each gesture one step of the shared undo; not
  drawn, not saved and not in the palette yet. Round X0 (2026-12-06, for review;
  [`parcels.md` 19.18](parcels.md#1918-as-built-round-x0)): the paint tool is in the Zoning
  palette ("Paint land") and the paint and its parcels are drawn while it runs; not saved, and
  nothing grows on parcels yet. Round X1 (2026-12-07, for review;
  [`parcels.md` 19.27](parcels.md#1927-as-built-round-x1)): the parcels the paint would zone show
  once the pointer rests, equal to the commit's; a refused undo says why; the paint tool says why
  a free parcel stays empty. Waiting for the user's play. Round Z0 (2026-12-07, for review;
  [`parcels.md` section 20](parcels.md#20-zoning-by-frontage)): zoning by frontage designed to
  replace the paint's gestures, the user's decisions of the same day; nothing built. Round F1
  (2026-12-07, for review; [`parcels.md` 20.14](parcels.md#2014-as-built-round-f1)): the lines,
  their matching and the cut per stretch built and tested, called by nothing; zoned whole it is
  today's cut on every test and game block; two guarantees not met with built parcels and on one
  survey block, options for the user. Round F1b (2026-12-07, for review): a 5 mm take-out seam
  from a stated bound, built parcels held whole by the roots and the copies, the hole cut kept
  off them; kernel faults 0 on every sweep; 9 shared pairs and 4 blocks given whole with built
  parcels left. Round F1c (2026-12-07, for review): no shared area and no fault on any sweep; no
  free parcel on curb its cut does not zone on any game block; 2 test blocks given whole and 79
  survey edges left. Round F1d (2026-12-08, for review): a cut says why it gave no parcels;
  failed cuts 2,402 to 102 (land the rounding broke, mended); the seam strips and the drop's
  chord no longer give land past the reach; the town's 24.9 m was the measure; one 22.6 m seam
  strip on the benchmark city and 3 survey edges left, the overshoot bound not met.
  Round F2 (2026-12-07, for review;
  [`parcels.md` 20.15](parcels.md#2015-as-built-round-f2)): the parcel book cuts every block by
  frontage lines (line steps with undo, a zoned-land raster derived from the parcels, save format
  136, the agent tools' `zone`); the paint's gestures are refused until round F3 builds the drag.
  Round F3 (2026-12-07, for review; [`parcels.md` 20.16](parcels.md#2016-as-built-round-f3)): the
  player zones by the drag in the game: Street (a drag along a street side, snapped ends, the
  parcels previewed live off the core; a click recolours within a cut) and Block, one undo step a
  gesture; the five Godot paint tests rewritten for it. Round F4 (2026-12-08, for review;
  [`parcels.md` 20.17](parcels.md#2017-as-built-round-f4)): the tool's face: a hover that draws
  what a press takes, zoned frontage drawn along the curb (keep empty too), the snap's mark, the
  eleven values without park and every word from Rust. Round F5 (2026-12-08, for review;
  [`parcels.md` 20.18](parcels.md#2018-as-built-round-f5)): zoning by frontage is the parcel
  system's one tool: the paint's brush, fill, stroke, session, values and park removed (2,521
  lines), nothing the game computes moved; undo and redo of every gesture tested among road edits
  (a road edit's undo ends the redo history: proposed `UI-18`). Round V1 (2026-12-08, for review;
  [`parcels.md` 20.19](parcels.md#2019-as-built-round-v1)): the tool's look from pictures: zoned
  parcels filled exactly (the 2 m texel tint gone), frontage, stretch and hover as bands on the
  land's side, fills lighter at night; a picture page holds every choice beside its options.
  Round V2 (2026-12-08, for review; [`parcels.md` 20.21](parcels.md#2021-as-built-round-v2)):
  softer, quieter lines after the user's test drive: feathered bands, long soft dashes, the marks
  dimmed at night, the drag's stretch and the hover as halos in the road selection's language.
  Round F6 (2026-12-08, for review; [`parcels.md` 20.20](parcels.md#2020-as-built-round-f6)): a stretch with no parcel says
  why at the release, in the drag's status and in the hover; no failed cut on the game's sets
  without built parcels (102 to 33 over all sweeps) and the 22.6 m seam strip gone; the drag goes
  round a road end on large land.
  Round F7 (2026-12-08, for review; [`parcels.md` 20.22](parcels.md#2022-as-built-round-f7)): the
  Block click fills only the unzoned run of curb at the pointer, round the corners up to zoned
  frontage, never rewriting it (an empty block still whole); Ctrl with the Street control clicks
  as Block.
  Round F8 (2026-12-08, for review; [`parcels.md` 20.23](parcels.md#2023-as-built-round-f8)): the
  Block hover (and Ctrl with Street) shows the parcels a click gives before any click, quieter
  than standing zoning; one cut per changed lines and value, kept by the press.
  `PARCEL-08` round G1a (2026-12-06, for review; [`parcels.md` 19.16](parcels.md#1916-the-audit-of-parcel_id-round-g1a)):
  a building's land is a `LandId`, and every reader of `parcel_id` says what it means; nothing the
  game does changed (a populated day and a loaded save hash the same).
  `PARCEL-08` round G1b (2026-12-06, for review; [`parcels.md` 19.19](parcels.md#1919-as-built-round-g1b)):
  buildings are placed on parcels and removed through the allocator, and every other building is
  taken land for the parcels; tested only, growth places none until G2.
  `PARCEL-08` round G1c (2026-12-06, for review; [`parcels.md` 19.20](parcels.md#1920-as-built-round-g1c)):
  the block's unread frontage labels removed (the store's counts are round B5's again), parcels
  and lots shown to take every kind on the same slopes, and a field, area or undo tells the parcel
  book only the buildings it touches.
  `PARCEL-08` round G2 (2026-12-06, for review; [`parcels.md` 19.21](parcels.md#1921-as-built-round-g2)):
  growth reads parcels: buildings grow on painted land of every land use beside the cell lots,
  a queued spawn reads its land again at its minute, and a city with buildings on painted land
  cannot be saved until the parcel save (S1) lands; with nothing painted growth is unchanged.
  `PARCEL-08` round S1 (2026-12-06, for review; [`parcels.md` 19.22](parcels.md#1922-as-built-round-s1)):
  save format 135 saves the paint and the built parcels; a game with buildings on painted land
  saves, loads and continues as the running one, and the save guard is gone; older saves are
  refused.
  `PARCEL-08` round G3 (2026-12-07, for review; [`parcels.md` 19.24](parcels.md#1924-as-built-round-g3)):
  a building on a parcel lives as one on a lot: a changed pack's missing asset is cleared after
  the load instead of refusing it, a repaint starts the grace, levels change in place, every
  removal leaves nothing behind; the agent tools paint and build on an exact parcel. `PARCEL-08`
  done, for review (corner assets stay refused).
  `PARCEL-35` round NP2 (2026-12-11, for review; [`parcels.md` 19.29](parcels.md#1929-as-built-round-np2)):
  a block whose joined-plot pick is refused offers the next plot of its order, and a generated
  plot's pick is tested with the placement's own fit; on the user's town block 15491 offers both
  factories again and ten days grow 44 buildings where 37 grew.
  `PARCEL-10` round R1 (2026-12-07, for review; [`parcels.md` 19.25](parcels.md#1925-as-built-round-r1)):
  a road edit takes the buildings on the built parcels it covers, the hover counting them, and its
  undo gives them back whole; buildings on parcels follow their road through splits, merges and
  removals; no road edit writes paint. Round R1b (2026-12-07, for review): a take pays no
  whole-city entrance rebuild per building, a batch's undo gives back what all its strokes took,
  every tool draws the built parcels a demolition takes, each kind of road edit is tested, and
  the K22 commit breakdown is level with the control.
  Round L1 (2026-12-07; [`parcels.md` 19.26](parcels.md#1926-landing-level-timing-of-the-branch-round-l1)):
  the level-L timing of the whole branch against `39e078622`, nothing painted, is level with the
  control on every compared row; its 30k `PERF-07` misses (minute-1 hourly work, `PERF-38`) and
  the contract's two work-scaling failures are the control's too; a painted day needs a new fixture.
  `PARCEL-11` round T3 (2026-12-06, for review; [`parcels.md` 19.23](parcels.md#1923-as-built-round-t3)):
  painted land, keep-empty land and parks take the generator's open planting instead of its
  stands, and a building on a parcel gets its hedges and yard planting as on a lot; where
  nothing is painted the vegetation and the yards are unchanged.
  `PARCEL-13` round D13 (2026-12-08, for review; [`parcels.md` section 21](parcels.md#21-generated-plots-parcel-13)):
  generated plots designed on paper: a house's drive, place, walk and border made on its parcel by
  fixed integer steps, the building's contract cut to doors, loading doors, capacities and
  economy, and eight build rounds with houses playable after the third; nothing built.
  Round P13a (2026-12-08, for review; [`parcels.md` 21.10](parcels.md#2110-as-built-round-p13a)):
  the house recipe built as pure code, nothing wired; the recipe rectangles hold a house on more
  house parcels than the authored lots do (86.9 % against 67.2 % on the test blocks, 99.2 %
  against 81.0 % in the city).
  Round P13b (2026-12-08, for review; [`parcels.md` 21.11](parcels.md#2111-as-built-round-p13b)):
  every reader of a building's site now reads one accessor, ready for a generated site; the game
  is unchanged to the bit.
  Round P13e1 (2026-12-08, for review; [`parcels.md` 21.13](parcels.md#2113-as-built-round-p13e1)):
  the shop recipe built as pure code, nothing wired: a parking court in front of the shop and a
  dock lane to a loading door; every shop of the pack fits its parcels about as often as its
  authored lot or more.
  Round P13g1 (2026-12-08, for review; [`parcels.md` 21.14](parcels.md#2114-as-built-round-p13g1)):
  the industry recipe built as pure code, nothing wired: the shop recipe's court in front and a
  generated truck yard beside a side loading door that the lot proof's straight way can prove;
  the recipe rectangles are 17 % and 28 % larger than the factories' authored lots.
  `PARCEL-07` round P7b (2026-12-08, for review; [`parcels.md` 5.3](parcels.md#53-as-built-the-houses-rectangle-of-18-by-22-m-parcel-07-round-p7b)):
  house land is cut for an 18 x 22 m house (was 14 x 18 m), the user's choice from round P13a's
  numbers: every street parcel now holds a house, in the city 20,652 of 20,652.
  Round P13c (2026-12-08, for review; [`parcels.md` 21.12](parcels.md#2112-as-built-round-p13c)):
  houses grown on painted house land stand on generated plots (centred, a drive with one place a
  household, a walk, no hedge yet); save format 137; cell lots and explicit sites unchanged.
  Round P13d (2026-12-08, for review; [`parcels.md` 21.15](parcels.md#2115-as-built-round-p13d)):
  those houses stand in a low hedge on their parcel's border, open at the drive and the walk, one
  hedge on a line two houses share whatever the order of building and removal; no save change.
  Round P13e2 (2026-12-08, for review; [`parcels.md` 21.16](parcels.md#2116-as-built-round-p13e2)):
  shops grown on painted shop land stand on generated plots (a parking court in front, a dock lane
  to the pharmacy's and the grocery's loading bay, the low hedge on the border; no border since
  round BG2, decided by the user on 2026-12-12: commercial plots have no hedge or fence, and a
  loaded save's shop hedges go at the load); one table names
  each land use's recipe; save format 137 kept; houses, cell lots and explicit sites unchanged.
  Round P13s (2026-12-08, for review; [`parcels.md` 21.18](parcels.md#2118-as-built-round-p13s)):
  each street side's houses stand at one line, 6, 8 or 10 m from the street, further back on a
  slope; a front door joins its walk to the drive on steep land; every house has a paved court;
  kept in the drive side's byte (format 137, older saves read as 6 m with the walk).
  Round P13g2 (2026-12-09, for review; [`parcels.md` 21.17](parcels.md#2117-as-built-round-p13g2)):
  factories grown on painted industrial land stand on generated plots (a workers' court in front,
  a truck lane and turning yard to the side loading door, the low hedge on the border); save
  format 137 kept; houses, shops, cell lots and explicit sites unchanged.
  Round P13f (2026-12-09, for review; [`parcels.md` 21.19](parcels.md#2119-as-built-round-p13f)):
  a building's manifest states its loading doors (`loading_door`) and one entrance a dwelling; a
  draft takes them from the model's facts and writes no site; `metrum-asset plot` shows an asset's
  generated plot on sample parcels; every manifest of today reads as before.
  Round P13t (2026-12-09, for review; [`parcels.md` 21.20](parcels.md#2120-as-built-round-p13t)):
  on a climbing street a shop's or a factory's cars share the truck's gate and its plot stands
  further back; every one now reaches its authored lot's grade along the street (16 to 31 %);
  kept in the building's byte (format 137); level land unchanged.
  Round P13r1 (2026-12-09, for review; [`parcels.md` 21.4a](parcels.md#214a-the-row-house-recipe-residential-medium)
  and [21.21](parcels.md#2121-as-built-round-p13r1)): the row-house recipe designed and built as
  pure code, not wired: a court of places in front of one end of the row with one gate, a front
  path to every dwelling's door; both row houses stand on joined plots of house land about as
  often as their authored lots.
  Round P13h (2026-12-09, for review; [`parcels.md` 21.22](parcels.md#2122-as-built-round-p13h)):
  the asset editor's Site task shows, for a building that grows on parcels, what it is, its doors
  with their checks and its plot on five sample parcels; the authored site's tools show only for
  assets that still carry a site, which can drop it in one undoable edit.
  Round P13r2 (2026-12-09, for review; [`parcels.md` 21.23](parcels.md#2123-as-built-round-p13r2)):
  row houses grown on painted row-house land stand on generated plots (the court at one end, the
  front path, the low hedge), so every spawning kind now does; residents walk to the main door;
  on a hillside the court stands further back (27 and 28 % along); save format 137 kept.
  Round P13k (2026-12-09, for review; [`parcels.md` 21.24](parcels.md#2124-as-built-round-p13k)):
  the border hedge has no hole at a short collinear edge or after an asset reload, follows a road
  that comes to or goes from a side line, keeps what the player cut, and closes the gap an
  authored neighbour's hedge left when that hedge goes; no save change.
  Round P13m (2026-12-09, for review; [`parcels.md` 21.25](parcels.md#2125-as-built-round-p13m)):
  every back, side or staff door a manifest states (`service_door`, from the model's facts) gets a
  paved path round the building to its court, drive or front path on a generated plot, none
  through the model's own walls or fences; one-door assets unchanged; a pack copy with every door
  for the user to import.
  Round P13n (2026-12-09, for review; [`parcels.md` 21.26](parcels.md#2126-as-built-round-p13n)):
  a factory stands in one connected asphalt yard, paved in front, round both sides and 4.5 m
  behind, every door on asphalt; plots 2 to 4 m larger, slope limits 16 and 12 % along.
  Round P13o (2026-12-09, for review; [`parcels.md` 21.27](parcels.md#2127-as-built-round-p13o)):
  the border hedge turns a street corner (a short diagonal across the curb return, or a square
  corner at a tight one) and closes at a joined plot's seam corner; no save change.
  Round P13p (2026-12-09, for review; [`parcels.md` 21.28](parcels.md#2128-as-built-round-p13p)):
  a generated plot's paving is one connected area reaching the street with no grass strip under
  2 m between paved pieces; the pharmacy's and the grocery's 0.6 m between truck lane and court
  is paved, nothing else moved.
  Round P13q (2026-12-09, for review; [`parcels.md` 21.29](parcels.md#2129-as-built-round-p13q)):
  a generated plot's paving is one material, the sidewalk's asphalt (its walks and paths were
  concrete); edges, sizes and the save unchanged.
  Round P13u (2026-12-09, for review; [`parcels.md` 21.30](parcels.md#2130-as-built-round-p13u)): a generated plot stands along one
  street, never on the chord of a frontage run round a corner; every drive, aisle, lane and walk
  ends within 1.25 m of the street edge or the plot is refused; a tilted plot of an older save is
  cleared the day after loading.
  Round P13v (2026-12-09, for review; [`parcels.md` 21.31](parcels.md#2131-as-built-round-p13v)): an
  industrial plot's border is a steel fence planned from the registered fence family, gates at
  its truck lane and aisles; render rows only, not yet drawn.
  Round P13w (2026-12-09, for review; [`parcels.md` 21.32](parcels.md#2132-as-built-round-p13w)): the
  fence drawn (tiers by projected size, the chain link visible at every distance, shadows a veil);
  houses and shops keep the hedge, row houses lay no border; the Kuopio pack copy 0.3.3 carries the
  fence.
  Round S1 (2026-12-09 night, for review; [`parcels.md` 20.24](parcels.md#2024-review-the-splits-oddities-of-2026-12-09)):
  four of the review's fixes built: rows' rears meet (no slivers between rows), a cut of more
  than two pieces never gives its axis up (parcel 20 cut to the grain), a band beyond the reach
  thinner than a building is the root's land, and needles under a metre leave large land's
  outline; fixes G, B and C wait for rounds S2 and S3.
  Round S2 (2026-12-09 night, for review; [`parcels.md` 20.24](parcels.md#2024-review-the-splits-oddities-of-2026-12-09)):
  fix G built: a box-split piece whose rectangle runs off its streets is cut square to its
  longest street edge (the town's slanted sides 18 to 12, the benchmark city's 7 to 1); fix B
  traced and measured, not landed (it leaves corner wedges in no parcel); fix C waits for S3.
  Round S3 (2026-12-10 night, for review; [`parcels.md` 20.27](parcels.md#2027-as-built-round-s3)):
  fix C built: a box-split cut that leaves a piece more than 5 % behind its own frontage's
  reach is refused unless no other cut passes (the town's parcels behind their reach 8 to 3,
  the benchmark city's 905 / 586 / 886 to 163 / 165 / 170, oversized parcels fewer); the box
  cut costs 1.5 to 1.6 times as long on the town with bends (2.2 to 2.5 before an exact bound
  that skips most of test 7's overlays), still over the 10 % bar; round S3b measured why (the
  bound itself, not the rule's extra candidates); a form of two bounds without fragments was
  tried and cost more, so the bar stays not met. Landed on `parcel` 2026-12-10 by the user's
  decision with that cost; the cut's cost is tracked as `PARCEL-29`.
  `PARCEL-28` rounds P28 and P28b (2026-12-10, to land by the user's decision; [`parcels.md` 20.29](parcels.md#2029-as-built-round-p28)):
  a shop or a factory growing on one free parcel takes a lot of the profile's size cut off one
  end when the cut passes its tests and the kernel's trial, leaving the rest free for the next
  landing; released lots join again; on round S3's cut the benchmark city's shops 9,318 to
  11,492; the lot function allocates nothing once its scratch has grown; no save change; a
  whole-parcel landing that reshapes another free parcel of its region is `PARCEL-30`.
  Round B (2026-12-10, for review; [`parcels.md` 20.30](parcels.md#2030-as-built-rounds-b-and-b2)):
  fix B as recommended (a road's tight turn parts its street side, so the corner is cut as any
  street corner) built and measured: the town's 658 m2 of zoned land in a parcel, no whole-zoned
  set worse; not landed, as it brings to light a corner hedge that does not close and a building
  lost through a street's removal and undo, outside the parcel system (`PARCEL-23` stays open).
  Round B2 part 1 (2026-12-10, `PARCEL-31` done; [`parcels.md` 19.25](parcels.md#1925-as-built-round-r1)):
  three defects of `parcel` shown and fixed without the rule: a street's removal keeps the
  buildings on built parcels it takes on its undo record (the undo gives back building, parcel,
  yard and household); a road edit's undo lays the yards it gives back on the restored roads; a
  removed neighbour's hedge past a house's rear corner lays that house's border again.
  Round B2 part 2 (2026-12-10, for review, not landable; [`parcels.md` 20.30](parcels.md#2030-as-built-rounds-b-and-b2)):
  fix B (a tight turn parts the street side) built on part 1 with the suite whole and the
  corner hedge closed across its step; it misses its bar on the town (an L of 5,100 m2 round
  the industrial block's hole, oversized 3 to 4: the box split's cut re-seeded by the block's new
  key, not the corner) and leaves the city's remnant of exactly `W` (+1,425 m2); a determinism
  defect of large land's side keys found on the way, `PARCEL-32`.
  Round B3 (2026-12-10, for review, not landable; [`parcels.md` 20.30](parcels.md#2030-as-built-rounds-b-and-b2)):
  the box split's further places tried after a frontage shortfall cut the L, but leave a
  2,733 m2 L round the hole (the root's foot), drop the city's factories in force 3.3 % and
  expose a trip query assertion in a road edit test; the remnant of exactly `W` is `PARCEL-33`.
  Round B4 (2026-12-11, for review; [`parcels.md` 20.30](parcels.md#2030-as-built-rounds-b-and-b2)):
  by the user's decision the tight turn's rule alone (round B3's dropped; the town's L and the
  remnant of exactly `W` accepted), `parcel` merged, the suite whole; the one clause of its bar
  it misses (the benchmark city's sum of behind, oversized and slanted sides 2,801 -> 2,804)
  accepted by the user's decision of 2026-12-11, and the rule landed (`PARCEL-23` done).
  Round P13x (2026-12-10, for review; [`parcels.md` 21.33](parcels.md#2133-as-built-round-p13x)):
  a house's back yard takes none, one or two yard props (20, 55 and 25 in 100, the user's
  numbers), a grill shelter, a playhouse, a swing or a trampoline, placed by exact integer rules
  from the saved plot, drawn through the fences' layer, never simulated or saved; the planting
  keeps clear of them; the contract `[prop.yard]`, `metrum-asset yard-draft`, the Kuopio pack
  copy 0.3.4 with the four props.
  Round P13y (2026-12-10, for review; [`parcels.md` 21.34](parcels.md#2134-as-built-round-p13y)):
  the back yard's garden by its own hash (a large tree sometimes, apple trees, a currant row),
  clear of the props by exact integer rules; the large tree planted as a yard-form tree and saved
  in the yard's planting record; apple and currant planted when their forms exist (`VEG-41`).
  `VEG-41` round V41a (2026-12-10, for review; [`terrain.md`](terrain.md#garden-and-yard-plants-veg-41)):
  the game's side of the garden plants' richer contract, built on a synthetic family: a
  converter that refuses a breach with its clause, each member's tiers merged into one mesh picked
  per plant in the shader, the forest's wind and cloud shadow, a detail distance and range per
  variant in the stream layer; no real member yet, so the game is unchanged.
  Round V41c (2026-12-11, for review; [`parcels.md` 21.35](parcels.md#2135-as-built-round-v41c)):
  the real members imported, the red currants `punaherukka` and `punaherukka_nuori` and the
  apple trees `omenapuu_vanha`, `omenapuu_kalteva` and `omenapuu_nuori`, in fixed slots; the
  house gardens plant them by their shares, a row along a street edge 2,000 mm in, clear of its
  hedge; today's garden plans unmoved; the leaves green in daylight (the garden shaders' view-
  dependent terms follow the crown, a rendered colour check per member).
  Round V41b (2026-12-11, for review; [`terrain.md`](terrain.md#garden-and-yard-plants-veg-41)):
  the apple trees drawn past the fine tier to their 2 px distance from the same records, and a
  middle mesh of the two last tiers between the second switch and the reach; the forest unchanged.
  `PARCEL-42` round UN1 (2026-12-12, measured and designed, for the user's pick;
  [`parcels.md` 20.33](parcels.md#2033-design-one-rule-for-the-land-a-building-takes-parcel-42)):
  one rule for the land a building takes of free zoned land; factories hold 1.9 times their need
  because industry parcels are cut smaller than any factory and joined whole; recommended: the
  industry grain sized for the largest factory, then `PARCEL-28`'s lot for every class and for
  joined plots; four questions for the user; nothing of the game's rules changed. Round UN2
  (2026-12-12, branch `grain-un2`, for review): the user's answers kept; the industry grain
  8,000 m2, sized for the largest factory; factories land on lots of one parcel and give the
  rest back (21 for 17 on the three grown towns, 1 join for 13, excess along the street 13 %).
  Round UN3 (2026-12-12, branch `lot-un3`, for review; stopped at `PARCEL-43`): every class
  lands on a lot of one free parcel where one fits (houses on the widest strips and at corners),
  a corner's lot at the corner, the strips' region rule amended so a freed lot is a parcel again;
  land in no parcel after a release 0 on every set.
  Rounds YD2 and YD3 (2026-12-12, for review;
  [`parcels.md` 21.36](parcels.md#2136-design-round-yd1)): a shop's or factory's yard paves its
  land to the lot lines where the ground beside the pad is smooth; a line with a hedge keeps a
  2 m strip of ground, a fence stands on the paving's edge; sloped land is as before.
- **Constructive roadbed (`ROAD-68`, done 2026-10-30, on `main`; `ROAD-68-H`, the last gate, done
  on branch `road68-H` 2026-10-29/30, rounds 6-7, its misses carried or accepted by the user's decisions, question 66 (a) on 2026-10-30; on `road` since 2026-10-30)**: the legacy road-surface
  compiler (about 145k lines) is retired. Its rendered baseline missed 16.7 ms on every sampled
  moving pose, and `ROAD-67`, which ported its semantics, is superseded. Junctions will be built
  directly from their arms (corners, round joins, mouth stations, heights `plane + level`) and feed
  the existing terrain CDT through oriented outer chains. Preview runs synchronously; commit adopts
  the preview's pieces. The targets are an exact road-and-terrain preview within 16.7 ms and a
  commit within one frame. The game may break between gates `ROAD-68-A`–`H`. `ROAD-68-A`,
  `ROAD-68-B` and `ROAD-68-C` are done: roads render as span pieces between node pieces built from
  each junction's layout, queries answer from the rendered triangles and buildings place again.
  `ROAD-68-D` (done on its branch) clips terrain to the roads' outer chains per 64 m CDT tile,
  with one grading envelope for roads and sites, and keeps terrain, road chunks and building pads
  watertight in shared frames. Pre-D work makes profiles, clips and
  pieces independent of drawing order on flat ground (open questions 15 and 16), tapers
  straight width changes (D4) and joins footpaths to road junctions at sidewalk height (D5), with
  zebras kept at the corner beside footpaths (open question 17). `ROAD-68-G` rebuilds routing
  off the commit (D7): a pure job adopted one frame later while the frame holds. Its part 2
  makes the commit's publication, entrances and agent pass follow the edit, parts 3 and 4 its
  cell lots, lane lifts and agent passes (median 21.8 ms at 100k residents); part 7 defers the
  commit's lots one frame and part 10 (done, 2026-10-29) brings every populated commit within a
  frame: first commits 9.6-13.8 ms at 10k-100k
  ([commit stages, part 10](roads.md#commit-stages-part-10-the-gate-road-68-g-2026-10-29)). `ROAD-68-H` round 1
  (2026-10-29, in progress) removed the dead paths gates D-G and `TERRAIN-07-G` left, made
  `./run.sh --test` run every rendered test under gamescope and passed the headless rows except
  the commit's locality at 100k remote sites, which the user accepted as measured (later tracks
  `ROAD-71`, `ROAD-72`, `TERRAIN-11`; [record](roads.md#round-1-cleanup-and-the-headless-rows-road-68-h-2026-10-29)).
  Round 2 (2026-10-29): the preview rows' late poses on the user's display run the same work at
  the P-cores' idle clock (70 % of sampled poses on time with the 60 FPS cap, 85-90 % without),
  not presentation pacing; the new populated row (simulation at 1x on the 100k city) misses at
  0 of 590, each pose re-emitting whole 512 m road chunks (11.5 MB); the routing adoption frame's
  125 ms agent tick is the movement scratch re-prepared for the new revision plus waiting replans
  (`PERF-11`). The user decided the next round (questions 62 and 63): no FPS cap in the Method
  with Wayland reported beside Xwayland, the pose's main-thread work cut to fit the idle clock,
  sub-chunk preview payloads; targets unchanged
  ([record](roads.md#round-2-the-pacing-check-the-active-rendered-row-the-carried-items-road-68-h-2026-10-29)).
  Round 3 (2026-10-29): a preview pose sends its rebuilt pieces and the published runs they
  replace, which Godot collapses in the resident chunk (11.5 -> 2.8 MB a pose at 100k, call and
  install 14-15 -> 7-10 ms; committed payloads, composed chunks and 43 preview captures bitwise
  the control's), and the road tool's view holds every published chunk (a latent bug left it the
  unacknowledged upserts); `ROAD-72` makes a split's building migration local (topology 0.48 ->
  0.06 ms at 100,000 remote sites). The rows still miss: paused 78.7 % Xwayland / 90.4 % Wayland
  without the FPS cap (main-thread work at the idle clock unchanged), populated 27-29 % active,
  57-62 % paused, its T's rest of frame the graded renderer's streaming after the load (question
  64, open); the commit row passes (at most 13.0 ms at 100k); the user accepted carried item 1;
  the base terrain variant no longer reads a tangent basis it never uses (Godot's per-pose
  tangent warning, 0 after). The gate is blocked by `TERRAIN-12`, found by the user in play:
  tile-shaped holes where the previous preview pose lay, for 1-2 frames
  ([record](roads.md#round-3-sub-chunk-preview-payloads-the-poses-main-thread-work-the-city-scan-road-68-h-2026-10-29)).
  Round 4 (2026-10-29): `TERRAIN-12` reproduced from the user's dump and fixed in the Rust
  staging (T60 and T61 (1), the user's rules): the renderer is handed a pose's whole graded
  selection, each tile its exact bake (unmoved ones kept through a second selection of the
  move), or none, and no preview terrain for a pose that draws no road; the drag probe swings its
  strokes and checks every frame (the renderer's invariant, no preview tile without its road, no
  background pixel). T61 (2), the undo's one-frame hole, and T62 (a), holding a pose's replaced
  road runs until its terrain displays, are decided and not yet built. By question 65 (a) with
  (d) the rendered preview rows are carried to `TERRAIN-13` (the active row also to
  `RENDER-30`). The populated
  row now measures the steady state (question 64 (c)); the user widened `TERRAIN-13` (the graded
  renderer's GDScript bookkeeping to Rust) and carried the GDScript share of the pose's
  main-thread work there; the rest of the rows' misses is question 65
  ([record](roads.md#round-4-terrain-12-fixed-in-the-rust-staging-the-poses-main-thread-work-attributed-the-runs-road-68-h-2026-10-29)). Round 5
  (2026-10-29): an undo, a road deletion or any other road chunk install made while a graded
  terrain edit has not drawn keeps the replaced chunks drawn until it does (T61 (2), the journal's
  serial against the renderer's); a preview pose keeps its replaced road runs drawn until its
  terrain displays (T62 (a)). The drag probe shows the background in 1 of 6,739 frames (a fast
  click's batch frame), but the held runs double and z-fight with the new junction pieces: back to
  the user as T64, with one populated drag pose frame of 9.67 ms under background adoption; the
  commit row (at most 12.01 ms at 100k) and every bitwise row pass, and `TERRAIN-14`, `ROAD-73`
  and `UI-09` are new rows
  ([record](roads.md#round-5-the-undo-hold-the-junction-hold-the-runs-on-the-final-tip-road-68-h-2026-10-29)).
  Round 6 (2026-10-29): by the user's T64 decision (about 21:45) the junction hold is removed and
  the preview is round 4's united junction again (43 captures identical); the undo hold stays;
  `TERRAIN-12` is done for the hole classes fixed (dump 0 of 416, 100k swing 0 of 282, the undo
  frames 0), with the junction frames and the fast click's crack (17 of Kuopio's 6,038 frames)
  carried to the new root-cause question T65 (one rule for when the drawn road and the graded
  terrain change), and the 9.67 ms drag frame class to the new `PERF-12`
  ([record](roads.md#round-6-the-users-t64-change-t65-the-runs-on-the-final-tip-road-68-h-2026-10-29)).
  Round 7 (2026-10-29): the plants round 6's clip showed on the road after the undo are the
  vegetation's own lag, not the undo hold (the same with the hold off): it updates an edit's
  patches up to 42 frames after the click, so plants stand on a new road meanwhile (612 of
  15,310 Kuopio frames, all converged); carried to T65 as its third layer, no code change
  ([record](roads.md#round-7-plants-on-the-road-after-the-undo-the-vegetations-own-lag-road-68-h-2026-10-29)). Before `ROAD-68-E`, `roadbed/` was
  compacted for quality to 7,229 production lines with every product bitwise unchanged.
  `ROAD-68-E` (done; its open items closed by `TERRAIN-07` and `ROAD-68-G`, confirmed at `ROAD-68-H`) previews each road pose synchronously in the frame that samples it,
  with the commit's own plan, pieces and road chunks, and the commit installs them; one preview
  mode remains (D3). The preview builds the touched terrain patches with the commit's functions
  and the commit installs them when its own sources match; undo puts the pre-edit terrain back.
  Edits rebuild only the terrain near changed chain segments, so a split trunk's far half keeps
  its tiles; since `TERRAIN-07` the preview's terrain is the graded surface's, its stage within
  3.0 ms but for the user's recorded exceptions.
  Part 2 makes strokes ignore the pieces their own edit rebuilds (sloped T
  junctions no longer depend on drawing order), refuses commits whose pieces newly cover fields
  or painted cells, and refuses node moves, crosswalk overrides and edge class changes whose
  pieces would fail or cover reserved land; the road tool keeps an exact copy of the zoning
  cells, updated after each edit from a record of what changed. Still open: the terrain stage
  (`TERRAIN-07`) and building a road's lots in its preview (paused by the user). `ROAD-68-F` part 1 builds zebra paint, street lights
  and road signs from the pieces in the one emission the preview and the commit share, so
  previewed chunks with crossings or signs are the committed chunks bitwise. Part 2 covers the
  road families without terrain: roads without sidewalks, mixed widths and profiles (a straight
  width or sidewalk change now gets a node piece with a taper, and the old span taper is gone),
  bridge decks and tunnel road pieces, and one triangle walk for the zoning and field overlap
  checks. Bridge abutments, tunnel portals and building sites moved to `TERRAIN-07`; since
  `TERRAIN-07-C` round 3 a bridge or tunnel can be built from a road again. Tests that need later gates are disabled until
  then. A road's grade is at most 1:3 (refused as `road_too_steep`, warned from 16%), and
  profiles, junction blends and terrain-synced roads are built within it inside the 5 m
  source-delta band where their pins allow; the Kuopio reference save is re-recorded with today's
  code as an interim reference until the user's new save ([open questions 37-39](roads.md#road-68-open-questions),
  `ROAD-68-K14` to `ROAD-68-K16`). A save is byte-deterministic: the same city saves the same
  file twice and after a load ([`simulation.md`](simulation.md#save-bytes-road-68-k16)).
  See the [design and plan](roads.md#constructive-roadbed-road-68).

- **Graded terrain surface (`TERRAIN-07`, spec adopted 2026-10-25)**: the user adopted
  approach B for the terrain surface rewrite after the spike: the 10 m base heightmap plus a fine
  grading and footprint distance layer per 64 m tile near roads and sites, an exact seam mask in
  the shader and road skirts, at 0.5 m texels, replacing the exact CDT cut that misses the 3.0 ms
  terrain stage beside built-up blocks. The draft specifies a pointwise grading function (1:2
  cones, a 64 m cap, the overlap rule, coverage from the roadbed's top triangles), tiles as a GPU
  residency cache in four levels, pads as terrain, the consumers' query API, budgets and gates
  `TERRAIN-07-A`-`G`. The user adopted the recommendations of open questions T1-T17 and allows
  the game to break while the rewrite is under way. The legacy terrain surface sections moved to
  the archive. Gate `TERRAIN-07-B` (2026-10-25) built the road skirts: every grounded road piece
  hangs a 0.5 m strip from its outer edges, drawn in the curb stone and deepened with distance,
  and bridges close their deck sides down to the concrete slab. While the exact cut still meets
  the roads, the skirts stay hidden in the ground. Gate `TERRAIN-07-A` (done 2026-10-25) built
  the grading core and its queries for roads beside the legacy path, read by no consumer yet: a populated commit's graded tiles take 1.02-2.77 ms
  from 0 to 100k residents, every value bitwise equal however the tiles are batched. On the
  re-recorded Kuopio reference (`roads.md` question 38) 33 of 44 whole-edit bakes fit the 3.0 ms
  stage (worst 6.70 ms); under T20 (a), decided by the coordinator under the user's delegation for
  review, no frame bakes a whole edit (undo keeps the replaced tiles, about 1.4 MB per entry;
  previews bake only what changed since the last pose; the commit adopts), and gate
  `TERRAIN-07-E` accepts those frame paths against 3.0 ms. Gate `TERRAIN-07-C` round 1 (gate done
  2026-10-26 in round 5) makes building sites terrain clients: the terrain is each pad at its support height,
  the yard paving is a material class equal to the legacy partition's, site changes select only
  the tiles within their reach, and retaining walls close the step where a road's embankment
  stands over a lower road; bridge and tunnel ends follow in round 2. Open: with the pads grading
  the ground, three of the populated city's road commits beside built-up blocks take 3.3-4.3 ms
  of terrain against the 3.0 ms stage; exact pruning levers remain. Round 2 (2026-10-26) takes two
  exact levers (2.86-3.86 ms on the edits beside built-up blocks, still a miss at 2k, 10k and
  100k residents: `terrain.md` T21, open) and starts the structure ends
  (T22, decided under the user's delegation for review): a structure's free end is capped and a
  node piece where only structures meet stands off the terrain. Round 3 lets a bridge or tunnel be
  built from a road in play: the road closes its edge across the structure's mouth with a wall
  run, so the commit no longer rejects it, and the graded terrain walls the step there (an
  abutment under a bridge's end, a headwall over a tunnel's); the bridge's own abutment face and
  the opening over the tunnel's bore are round 4's, with T21. Round 4 hangs the abutment face
  below a bridge's slab where it meets a road, so the bridge's road chunks close there; the
  opening over a tunnel's bore is designed for round 5, and the site-dense full-edit budget is
  carried to gate E's frame paths for review (T21). Round 5 opens the ground over a tunnel's
  deck near its mouth wherever it stands less than 5 m above it, with walls along the tunnel's
  sides and none across the opening; with it gate C is done, its whole acceptance re-run, and the
  site-dense full-edit budget stays carried to gate E for review. Gate `TERRAIN-07-D` (landed 2026-10-27, rounds 1-11; the Load miss accepted by the user, 2026-10-27) builds the graded tiles' residency and the Godot tile renderer: the payload workers bake requested tiles off the simulation lock, Godot uploads them in place into prewarmed slot pools and draws each patch's 64 m cells as instances whose borders stitch exactly. Since round 2 the game renders the graded surface (no refined CDT patch is requested) and Godot's surface height and ray queries answer from it; the exact cut stays reachable from the reference test for comparison. Round 3: a commit rebakes and installs only its dirty resident tiles, together in one frame. Round 4 fixes the defect that kept graded terrain from drawing (Rust refused the plain payload of every patch under a road, so those patches never installed), draws the wall faces, and renders the reference fixtures with no pinhole. Round 5: the GPU idle-frame matrix missed (graded GPU p50 0.70-0.94 ms above exact, the frame 4-5 ms longer); the renderer now works on changes instead of every frame (4.6 ms of graded work per idle frame on Kuopio, now 0.05 ms), the Kuopio poses' GPU difference is attributed to frame pacing, the bridge mouth's dark face is fixed at its cause, and the plot lighting suites pass inside `./run.sh --test`. Round 6: graded terrain settles on the populated save (it never did: a capacity of its level-2 tiles was set below what dense blocks need, and refused requests were re-asked every frame), an edit creates no resources and installs within 1.0 ms (0.73 ms on the populated save). Round 7: the GPU matrix's graded poses turned out to draw without parts of the terrain (Godot ran out of room for per-instance shader values, so cells fell back to defaults); the room is now sized and the matrix must run again. The plan-view pinholes are gone (terrain at a road's edge is drawn behind the road), the terrain under a bridge's end now meets the bridge's own face instead of overlapping it, and the extra 4 ms a frame of a fast-moving high camera over a town is attributed, its fix planned (T26). Round 8: the matrix re-run was valid and missed where graded cells draw (0.56-0.84 ms of GPU on the populated town and the saved Kuopio save); the cost was found in the depth write behind the road (withdrawn), the edge mask, and the finest cells reaching too far (levels now end at 64 and 128 m), and the water reflection's extra triangles in over-fine road patch meshes (fixed). The rule for the hidden terrain under roads now always runs down from the road's edge (T34, decided by the user on 2026-10-27: it replaces the user's T4 decision), which closes the background sliver at the Kuopio road edge; the moving camera's work now follows the changes (T26). The matrix on the fix passes every pose but the saved Kuopio one, still 0.20 ms over (T35). Round 9: tiles that need no edge mask draw with a variant without it (exact, but it takes only 0.014 ms of that pose's 0.19 ms; cheaper cell vertices cannot help, measured; reverted in round 11); pooled cell sets no longer hold Godot's per-instance shader room; the dashed line under a bridge's end and the sky pixels beside it are fixed at their cause (the mask's cut edge fell short of the bridge's mouth). Round 10: the saved Kuopio pose's extra GPU time is in the colour pass, where the finer cells within 1 km are shaded (two thirds the 64-128 m ring, a third beyond), with the edge mask about 40% of it; no exact lever closes it (T35). An undo is now tested to rebake exactly the tiles its commit changed, back to their earlier bytes; streaming installs check their 1.0 ms budget before each piece of finished work, the tile lists included (the worst frames were a dozen lists arriving together); the water reflection keeps showing the ungraded ground (T38, decided under the delegation for review). Round 11: the user decided T34 (the hidden terrain under every road runs down from its edge) and accepted the saved Kuopio pose's +0.17 ms of GPU over the exact cut, every other pose at or below (T35); the variant without the edge mask is reverted (0.014 ms for 51 MiB of video memory and twice the cell sets' prewarm on Kuopio), and an arriving tile list now counts its tiles one at a time under the streaming budget (the populated save's worst streaming frame 1.11 -> 1.04 ms, the budget plus one result's work; that last result is named for `TERRAIN-07-G`). The GPU idle-frame matrix on the gate tip: graded at or below the exact cut on every pose but the saved Kuopio one (+0.21 ms, T35's residual with the edge-mask variant reverted; the +0.17 ms the user accepted was measured with it), the populated town 0.40-0.56 ms below; 0 overflow errors. The Load budget misses (Kuopio about +250 ms, the saved Kuopio game about +200 ms over the exact cut; the populated town 1.07 s faster), about half of it the graded renderer's setup, mostly the prewarmed cell sets (T25): accepted by the user, 2026-10-27, the budget unchanged. For the user's review: T25 (a)'s memory side, T38 (a) and `WATER-05`'s buffer setting.
  Gate `TERRAIN-07-E` round 1
  (the Rust half, 2026-10-26, work in progress): each preview pose, the commit and undo stage
  their graded tiles by one rule, reusing a held tile only when its inputs are unchanged, and
  every staged tile equals a fresh bake bitwise on the reference junctions, after save and load
  too. The commit adopts the preview's tiles and undo the tiles the commit replaced (baked off the
  frame after the commit), each within 1.4 ms on Kuopio. No terrain failure can refuse a road any
  more, and a terrain edit that would leave a road steeper than 1:3 is refused with an undo that
  restores the source terrain. Open, not relaxed: a dragged road rebuilds its whole span every
  pose, so a pose reuses almost nothing and 31 of 299 Kuopio drag poses take more than 3.0 ms
  (worst 6.6 ms; `terrain.md` T27, exact levers next). Round 2 (2026-10-27) splits each tile's
  work across the workers and trims the coverage and selection, with every result unchanged:
  Kuopio's worst pose falls from 7.1 to 4.7 ms, but 19-22 of 299 poses and the first poses of
  the populated drags still exceed 3.0 ms, so the user chooses between spreading a large pose
  over frames (recommended) and anchoring a growing road's stations. The game's commit at 100k
  takes 27 ms on its first sample, 9-15 ms after. Round 3 (2026-10-27) gathers each tile's
  inputs once and moves the routing rebuild and every other background job to a pool of its
  own, which removes the populated drags' 23-47 ms stalls; 13-16 Kuopio poses still exceed
  3.0 ms. Round 4 (2026-10-27, rebased onto gate D): the user decided that the preview's
  terrain may lag while a road is dragged (`terrain.md` T27 (d)); each frame now finishes only
  a bounded share of the pose's terrain tiles, nearest the dragged end first, the earlier poses'
  tiles shown until then, and once the drag stops the tiles become exactly the committed ones
  within a few frames. Every drag frame on Kuopio and in the populated city now stays within
  3.0 ms (worst 2.9 ms), every committed tile unchanged. Open for the user: a click right after
  a fast drag finishes the remaining tiles in its own frame, up to 4.3 ms. Round 5 builds the
  Godot half: the preview's tiles show in the game at the camera's levels and the commit's
  tiles install without a rebake, bit for bit the preview's, a fresh bake's and the loaded
  save's; the click right after a fast drag still misses (bound by its tiles' total work), and
  the user accepted it (`terrain.md` T27 (f), 2026-10-27): that click may take its terrain
  past 3.0 ms, exact in its frame, within the 16.7 ms commit. Gate E is done (2026-10-27,
  rounds 6-7 on the real display): every resident patch's cell set is built in the
  background and the commit takes over the preview's tiles; the holes after a world load
  (on `road` since gate D) are fixed; a commit with no preview may exceed 3.0 ms like the
  click after a fast drag (`terrain.md` T43, the user); the idle-frame matrix measures the
  steady state after the background builds, whose seconds after a load the user accepted;
  four close results go to `ROAD-68-H`'s final verification (`roads.md`).
  Gate `TERRAIN-07-F` done 2026-10-28 (rounds 1-14; the real-display idle-frame matrix passes
  every pose): all Rust and Godot
  consumers use the graded surface;
  water suppression is an exact cell-area query, site feasibility reads the base and 64 m cap,
  inspection uses the visible-surface ray, and grass exclusion reads the graded cells' `sdf` and
  class. T37's render-only vehicle rule keeps exact rigid support through 250 m, then uses one
  prepared query for the centre normal and contacts, lifting to 0.020 m clearance. Round 13
  restores the 4.462 MB shared-owner query index and fixes its stale-piece cause: one canonical
  roadbed publisher bypassed the local index/journal updater, leaving the generation unchanged
  for thread-local scratch. Every publisher now drains the same old/new `TerrainChanges` through
  one atomic boundary. The regression fails before that call and passes after it; lifecycle
  products equal a fresh rebuild after every mutation. Fresh matched 100k culled/full means are
  0.846/5.159 ms control, 1.168/5.605 shared, 1.443/6.085 valid no index and 2.145/7.060 exact
  at every distance. Every one of 1,101 products matches; shared's +0.322 ms culled gap is inside
  the unchanged +0.42 ms bar. Fresh full-day snapshot/frame means are 0.963/6.311 ms control,
  1.227/6.609 shared and 1.569/7.181 valid no index; shared's +0.264 ms snapshot gap is inside the
  unchanged +0.40 ms bar. T44 therefore keeps shared under the user's speed-for-marginal-memory
  criterion; the user agreed T44, T46 (b) and T47 (a) on 2026-10-28, validated at `ROAD-68-H`.
  Round 11's invalid empty-index number remains
  marked invalid; no target is relaxed. Round 11 also fixes the T-junction stem's grass
  at the cause: an in-place tile upload rewrote the grading payload without invalidating grass's
  private mask. The fresh 2x crop has clear asphalt, crosswalk and both sidewalks; the final
  opposite-way T is also clear, and its dumped mask contains the complete differently oriented
  stem across the tile/patch split. The first round-13 GPU matrix passed every pose except
  `city_low`, whose graded frames varied between the 3.3 and 5.4 ms modes. Round 14's instrumented
  gamescope attribution disproves the suspected upload loop: the 300-frame windows at `city` and
  `city_low` each contain zero tile uploads, same-level uploads, mask-revision bumps and grass-mask
  renders on gate E, the round-13 tip and the renderer-revert diagnostic. The cause was steady-frame
  state submission: grass rebound all five mirrored cell buffers and their instance uniforms and
  grading textures even when the patch revision was unchanged. Mirror synchronization is now
  revision-driven; unchanged slots do one integer comparison, while a real payload change still
  refreshes only the patches meeting that tile. Two fixed gamescope rounds put graded `city_low`
  below exact (3.20 against 3.46 ms and 3.05 against 3.87 ms). Fresh captures keep both T stems
  clear and all three load views stable. The final full gates are recorded in the owning gate
  record; the control regression stays `PERF-09`. T25 (a), T38 (a), T40, T42 and
  `WATER-05`'s buffer setting remain pending the user's review. See the
  [specification](terrain.md#graded-terrain-surface-terrain-07) and the gate records
  ([A](terrain.md#terrain-07-a-record), [C](terrain.md#terrain-07-c-record),
  [D](terrain.md#terrain-07-d-record), [E](terrain.md#terrain-07-e-record),
  [F](terrain.md#terrain-07-f-record)).

- **`TERRAIN-07-G` done (2026-10-29).** The exact/CDT terrain surface and its
  frontend selector, refined jobs, baked meshes and water clip are deleted; gameplay, references
  and benchmarks are graded-only. The stage, locality and bitwise rows passed before deletion.
  Round 3 found that the earlier bend fix hid its cause: at the plan view's 1 m lattice the edge
  mask can miss a road-edge segment shorter than the lattice spacing, leaving single sky pixels at
  the bend and the road end (`terrain.md` T48); the Kuopio pixel dates from gate D's withdrawal of
  the depth push behind roads (T49). The user decided both on 2026-10-28 (per-square extra mask
  candidates; a depth-writing variant only for conflict tiles); they are the next round's to
  build. Round 3 also restored what the deletion had broken: the first road commit after a load
  or bulk build again stages only its own terrain, and the water reflection reads the ground the
  water is drawn on again, which removes the retained-memory rise the first valid measurement
  showed (the game's settled memory is now at or below road's). Round 4 built both decisions:
  every reference fixture, the bend, the road end and the Kuopio wall included, renders without
  a sky pixel. Their cost is open for the user (`terrain.md` T50, T51): far from the camera the
  extra mask candidates run to hundreds per lattice square and the slot pools would grow from
  133 to 366 MB of GPU memory, and on hills the depth-writing variant covers about half of the
  near tiles. The new bake work first tripled the preview's terrain stage (a miss); made parallel
  it is back under 3.0 ms on the reference fixtures. Round 5 measured the tip: the reference
  preview, the converged commits and undos, locality and bitwise pass, but a populated drag's
  frame, which now bakes a tile in 2-3.5 ms, exceeds 3.0 ms in 2-7 of 150 frames, one undo took
  7 ms, and the game holds 1.3 GB more memory at 100k (0.28 GB on Kuopio; 0.14 GB more on the
  GPU). On the user's display the depth-writing variant costs nothing measurable; the extra
  candidates cost 0.2-0.35 ms on the saved city's high camera paths. These are open for the user
  (`terrain.md` T50-T52); the archive moves are done. The user decided T50, T51 and T52 on
  2026-10-28 (keep both as built; attribute first). Round 6: the reference views that flipped
  between runs were captured before the terrain renderer had finished building its cell sets (a
  patch then draws its ungraded ground over a road in a cut); the test now waits for the
  renderer to settle, and the same window in the game, after a load and while streaming, is open
  for the user (`terrain.md` T53). The memory rise was mostly a defect, fixed: finished terrain
  tiles queued without bound behind the renderer's install budget; the 100k city now settles
  below road's memory, and what remains is the larger slot pools at setup and on the GPU (the
  user's planned list atlas, T50). A populated drag's frame still bakes a tile in 2-3.7 ms (0-2 of 150 frames
  over 3.0 ms), the cost of the two decided mask features (T52). Round 7 built the user's T53 (a):
  a terrain patch whose graded tiles are not all ready draws nothing instead of its ungraded
  ground, and a world load hands the game over (input, camera, clock) only once the terrain has
  settled (since `TERRAIN-15`, once the terrain near the camera is ready), its cell sets built meanwhile at full speed (the 100k city ready in 33 s instead of
  never settling; Kuopio 6.3 s against 5.7 s plus 90 s of background builds). There is no
  loading screen yet (`UI-08`). A drag's catch-up frame now stages two tiles instead of three:
  every populated drag frame fits 3.0 ms, but on Kuopio's steepest strokes one tile alone takes
  up to 3.6 ms (for the user, T27). The round found that the 100k city wants three times more
  level-2 and level-3 terrain slots than the pools hold, so its far graded terrain never
  installed (T54, for the user; now counted instead of re-requested every frame). T50's list
  atlas is decided and not built yet. Round 8 built the user's two decisions together: each level's
  graded tiles now live in pages, one per block of patches (a tile on a block border is held in
  both), and a tile's seam, edge and candidate rows live in its page's atlas sized by use instead
  of fixed rows per slot; a page that fills moves its block to a larger one without a visible gap.
  The 100k city now installs every one of its 10,500 wanted tiles (none left as ungraded ground),
  every reference render is unchanged, and Kuopio holds 190 MB less video memory than road; the
  100k city's video memory and load time grew with the tiles it now holds (details and the
  user's rows in the record). A whole-map view is analysed for later (`RENDER-29`). Round 9 found
  why one undo in about fifty stalls: the terrain stage freed spare buffers in the frame and the
  allocator handed the memory back there (fixed), and the frame's worker threads wait for CPUs
  and allocator locks while background routing rebuilds run (on `road` too; options for the user,
  `terrain.md` T57). An exact speed-up of the steepest Kuopio tiles (the road coverage pass in
  parallel, no product changed) leaves 2-3 of 299 drag frames over 3.0 ms instead of up to 4.3 ms
  (for the user, T27); the terrain renderer's page allocator moved into its own script. The user
  accepted T56, T57 and T27 on 2026-10-29 and asked for the startup memory and a leak to be fixed
  first. Round 10 fixed both: each world load leaked one node per terrain cell set, and every set
  was prewarmed with the meshes of the depth-writing variant that only conflict tiles draw; a set
  now gets them with its first such tile, and the game's memory before a save loads is at road's
  (6 MiB below). Renders, install counts and products are unchanged. The user accepted the last two
  rows: Kuopio's drag frames in the gate session over the numbers accepted before, on the same
  binary (T58), and the settled memory above road's, attributed with `TERRAIN-09` (T59). No target is relaxed; details are
  in the [Gate G record](terrain.md#terrain-07-g-record).

- **Simulation scheduler refactor (`SIM-02`, done 2026-10-22)**: hourly and midnight work moves from
  calendar boundaries to per-entity phases, timed events, rolling snapshots and request queues.
  Old saves break; continuous income and per-entity settlement windows are accepted gameplay
  changes; GPU compute is deferred. See the [engine contract and migration](simulation.md#sim-02-scheduler-refactor)
  and the [`PERF-07` frame budget](simulation.md#frame-budget-perf-07). `SIM-02-A` (2026-10-15) added
  the guards every step must pass (`tools/sim02_gate.py`: behaviour envelope, burst shares,
  money conservation, reference invariants, determinism, worst sim frame) and recorded the
  pre-refactor baseline: the worst frame is 637 ms at 30k and 2.5 s at 100k. `SIM-02-B`
  (2026-10-16) moved saves to format 87: **saves from earlier builds no longer load.** Each
  step since bumps the format again (90 after `SIM-02-D`). `SIM-02-D` (2026-10-16): a
  construction site now completes exactly its authored duration after it starts, at its own
  slot, instead of on the next hour (up to an hour later than before). `SIM-02-E`
  (2026-10-16): trucks, shoppers, service visitors and arriving families no longer all leave on
  the hour. Each kind leaves at slots spread over the hour, and deliveries, store pickups, returns
  home and move-ins settle when the agent arrives instead of at the next hour (save format 91).
  `SIM-02-F` (2026-10-16): each building produces, each household eats and uses its utilities,
  and each resident feels hunger at its own minute of the hour, not all at :00. City-wide
  store sales and electricity dispatch still settle on the hour, and electricity bills the
  activity of the hour before (save format 92). `SIM-02-G` (2026-10-16): midnight no longer
  settles the city. Each building, household and worker settles its own 24-hour window at its
  own minute of the day (wages, taxes, transfers, bills, bankruptcy, rezoning grace), the
  budget report sums payments as they happen, and 00:00 keeps only the calendar close and,
  until `SIM-02-H`, the pollution, noise and desirability update (save format 93). A business
  that cannot pay its workers two days running goes bankrupt, and an adult not paid a wage that
  day draws unemployment benefit. `SIM-02-H` (2026-10-17): pollution, noise and desirability are rebuilt by a
  sweep that runs through each day and publishes at its end, instead of at midnight, and dirty
  building lots regenerate one map region per slot instead of all at once in the hourly demand
  pass. Loading a game no longer re-derives every lot when the asset catalog is unchanged, which
  was most of the stall in the first hour after a load (save format 94). `SIM-02-I` part 1 (2026-10-17):
  each household recounts its members at its own minute of the hour, and electricity, service
  shopping and the shops' activity floor run per building and household, reading the city's
  power coverage and shop prices of the hour before, so power and shop takings lag by an hour.
  Freight finds suppliers listed an hour earlier, and demand plans on a snapshot swept over the
  previous hour. A game saved mid-hour now continues exactly as one that was not saved (save
  format 95). `SIM-02-I` part 2 (2026-10-18): the hourly jobs-funding census no longer runs in one
  frame at the top of the hour. It copies the city over the first half of each hour, works
  through the copy over the second half and takes effect at the next hour, so funded jobs reflect
  the city 31–60 minutes earlier. Tax and service-funding changes reach funded jobs at the next
  hour instead of at once, though workers a funding cut no longer pays still leave at once, and
  demand planning counts unemployed adults and open jobs on the live
  city, which stops the growing starter town admitting more adults than it has jobs (save
  format 97). `SIM-02-I` part 3 (2026-10-18): new shops and factories are checked once an hour,
  when demand is planned, instead of each running its own jobs census as construction starts;
  each keeps a permit until it starts, and one whose door moved in the meantime is rejected. A
  permit voided by a home that failed to place waits for the next hour instead of cancelling the
  building. Every home now draws its new residents from a seed of its own, so households
  differ from earlier versions, and a game saved mid-hour, even right after a road edit,
  continues exactly as before (save format 99). `SIM-02-I` part 4 (2026-10-19): demand
  planning no longer runs in one frame at the top of the hour; homes, shops and industry are
  planned in the hour's first three slots and the hour's buildings are queued, permitted and
  cleared in the fourth, in the same order as before. Newly admitted households set off three
  slots later, and route guidance now follows new and removed buildings at once instead of up to
  a day later (save format 101). `SIM-02-J` parts 1 and 2 (2026-10-19): freight orders, housing
  moves, shopping, service visits and job searches now happen a few at a time through every
  minute instead of all at the top of the hour: each building, household and resident asks at
  its own minute. A family that loses its home looks for a new one at its own minute, so the
  hour's newcomers may take the vacancy first, and a worker whose better job filled before it
  applied waits for its next job review instead of trying again each hour. Shops run out less
  often in larger cities (save format 102). `SIM-02-J` part 3 (2026-10-19): old or failing
  buildings are cleared, families leave and newcomers arrive a few at a time through the hour
  instead of all at its start, and building upgrades and downgrades take effect a slot after
  they are decided (save format 103). The legacy hour and day code is gone: no game code runs because
  the clock crossed an hour or a day. The render snapshot skips agents outside the camera before
  posing them, with identical instances, which halves the 100k mean frame at 1× (`SIM-02-K` part 2).
  Loading now generates the zoning cells near every road and prepares the first frame's routing,
  so the first lot regions and frames after a load no longer stall for 50–130 ms; a 100k load
  takes about 1.6 s longer (`SIM-02-K` part 3). The funding census now runs in bounded slices
  through the hour's second half, so no census slot holds the core for more than about 4 ms at
  100k (`SIM-02-K` part 3). The agent tick no longer rebuilds its lane occupancy from every
  agent when agents spawn or leave, and moves agents in balanced shards: the 100k mean frame
  falls by about 1.5 ms at 1× and 2.6 ms at 32× (`SIM-02-K` part 4). The first hours after
  loading no longer stall in demand planning: loading prepares what the first planning slot used
  to build, and the census storage gets a prepared copy of the live books at load, with spare row
  capacity so appended buildings no longer reallocate it in a planning slot (`SIM-02-K` part 5). Loading also prepares the route scratch the first trips and job
  searches after it used to build, so the first minutes after a load no longer stall for 8–15 ms
  frames at 100k (`SIM-02-K` part 5). The hour's planning now runs a game minute apart,
  residential, commercial, industrial, then admissions and actions (minutes 0 to 3), and
  removals, departures and level changes start at minute 4, so at 32× no frame carries two of
  them (`SIM-02-K` part 5, save format 104). A building leaving a lot it keeps no longer
  regenerates the lot's cells, so the 30k 32× minute-4 frames fall to at most 5.7 ms; the 1×
  render-snapshot spikes are scheduler preemption, not snapshot work. Each census's planning books are now prepared at minute 59 of the hour
  before they serve, so the hour's residential planning slot no longer rebuilds their site rows:
  about 4 ms less at 100k and 1.2 ms less at 30k (`SIM-02-K` part 5). The seventh commit keeps each
  book's pass rows and admission's border sweeps by what changed, splits the minute-59 preparation
  and moves the removal slot's scans onto the pool: the 100k actions slot falls from 6.5 to 4.2 ms
  and the removal slot from 4.6 to 3.5 ms (`SIM-02-K` part 5). The eighth commit refreshes each
  census book's business finance masks at minute 59 instead of in the residential slot's first
  claim and fills the zone index's chunk lists without a sort: the 100k residential slot falls from
  4.2 to 3.4 ms and the zone-index rebuild from 2.1 to 1.5 ms (`SIM-02-K` part 5). The request
  queues pause in the hour's planning, preparation and removal slots and catch up in the next slot,
  and trips due then leave one slot later (`SIM-02-K` part 5). Each hour's planning now counts and
  scans half a game minute before it decides, and the actions run at minute 3's second half
  (`SIM-02-K` part 5, save format 106). Commute departures now leave over
  their minute's slots instead of all at its first, so the 100k departure waves no longer stall
  the agent tick, and the unused per-edge congestion value is gone (`SIM-02-K` part 4, save
  format 105). The 100k city's busy streets are not jammed: shoppers walk several kilometres
  because only the oldest stores get customers (`ECON-22`; `SIM-02-K` part 6).
  The census's business claims now count their scan work, so no census slot holds more than about
  2.2 ms at 100k, and the removal slot keeps the zone index across its swap-removes (slot 64 3.5
  to 2.6 ms at 100k) (`SIM-02-K` part 5). Each removal now scans the agents and households once and
  defers its terrain boxes, and the census book's preparation runs in four parts, so the removal
  slot and the minute-59 preparation no longer set 100k 1× frames over 8 ms; 9 such frames remain
  in `PERF-07` (31 before), mostly preemption (`SIM-02-K` part 5). The planning setups now scan
  beside their workforce count and a workforce reset passes over the buildings once, so no planning
  setup sets a 100k 1× work frame over 8 ms; the actions slot (2.8 / 3.4 ms) is the largest steady
  slot left (`SIM-02-K` part 5). The frontage delay update, which every minute-first frame
  carried, now runs by lane range on the pool, and the planning slots scan the free places beside
  their site preparation; the actions slot (2.7 / 2.9 ms) and slot 65 (2.6 / 3.2 ms) are the
  largest steady slots left (`SIM-02-K` part 5).
  `SIM-02-K` part 7 (acceptance, 2026-10-22) closes the refactor: `PERF-07` accepts on the frames
  no other task preempted, with the raw p99.9 and the preempted frames less their wait as guards,
  and 30k at both speeds and 100k at 1× meet 8 ms. 100k at 32× (13.6 ms mean, 22–24 ms worst) is
  deferred until players' cities approach 100k agents, tracked as `PERF-08`
  ([open questions 6 and 7](simulation.md#open-questions)).

- **Starting treasury**: new games begin with 500,000, increased from 100,000. See
  [money source](economy.md#money-source); earlier balance runs retain their original starting capital.

- **Electricity accounting (implemented)**: profile-authored building demand,
  kWh meters, demand-limited coal generation and unpaid household bills are implemented.
  The [consumption table and 1/2/3-worker ledger](economy.md#utility-service-layer)
  target an affordable 170-resident starter plant. Fresh validation passes 362 economy tests,
  all three village growth tests and six staffed plant/mine scenarios. A labor/housing guard fixes
  an unstaffed industrial startup after housing saturation; fuel buffers now follow staffed capacity.
  The small town supports one power worker, or two with a working 1 ha mine; a third loses money.
  Final matched 10k timing adds 0.18 ms/hour (+8.4%); the earlier revision measured +0.35 ms.
  Neither comparison detects a significant daily change.
  Mid-day save continuation, removal/undo accounting and the Godot display regression pass.
  Pre-73 saves retain cash and convert generation, but lack the new meters for their first partial day;
  see [validation and limitations](archive/economy_history_2026-10-10.md#electricity-validation-econ-14).

- **Healthy city growth (`ECON-11`–`ECON-13` and `DEM-02` done)**:
  The original saved-town replay stayed at seven residents through day 32 despite empty homes
  and high industrial pressure. Independent entry now removes the global startup-cash recovery
  dependency; the same save grows from 7 to 85 residents, with 69 employed, over 30 days.
  See the [saved-town diagnosis and redesign](demand.md#growth-redesign-dem-02).
  The [critical demand review](archive/demand_history_2026-10-10.md#critical-demand-review-2026-10-07) also identifies category
  dilution, repeated distress penalties and size-independent admission pacing. Fresh checks:
  the pre-change build passed 93 demand-related tests and all three growth scenarios; the two
  tracked startup tests failed and the saved-town stall reproduced. The first admission edit now
  evaluates bounded actual applicants without a preview veto and excludes prospective marginal
  jobs from their income. Completion-time workforce reservations now pair needed homes with
  workplaces and reject projects that would reuse workers or depend on homes finishing too late.
  Project operating costs now include authored electricity and real freight batch sizes, and
  grocery entry also requires operating income. Queued projects now reserve parcels, homes,
  workforce and output customers using their delayed completion dates. Employment and admission
  now share revenue-backed hiring with stock/freight working capital; nonworker arrivals preserve
  homes reserved for workers. Placement revalidates labour and customers before owner funding,
  including failed or bulldozed supporting homes. Commerce uses recurring unmet sales value,
  and spawn percentages no longer veto viable construction need. Rejected businesses now expose
  viable alternatives on the same lot, and shared reservations replace the single-export-project
  quota. The mass-zoning regression passes with five additional staffed, profitable factories and
  34,600 owner equity within the observed labour bound. Selection validation passes 2,165 library
  tests and all three growth scenarios; that run retained the utility and cash-continuation failures.
  Its matched 10k timing comparison detects no significant change. The admission preview/runway,
  marginal shop job forecast, regional cutoff and repeated distress penalties are now deleted,
  including their unused config and saved failure memory (format 74). Cleanup verification passes
  2,161 library tests and all three growth scenarios; the existing utility quantity failure remains.
  The matched incremental 10k benchmark shows no significant timing change. Queued save/reload
  and developed-town replays now pass 30 days with sub-cent cash tolerance and exact discrete
  outcomes. Format 75 preserves traffic smoothing and live agent decisions, while freight quotes
  reevaluate current frontage delays over stable free-flow network costs. All 35 focused save
  checks pass, and the final run passes 2,169 library tests and all three growth scenarios, with
  only the pre-existing utility quantity failure. The matched 10k reload-fix comparison detects
  no significant hourly/daily timing change. The cash-continuation issue is resolved.
  Housing selection now counts actual household capacity, removes averaged building quotas and
  accumulated spawn credits (format 76), and retains optional homes for viable workplaces.
  Fresh validation passes 2,165 library tests and all three growth scenarios, including both
  reload continuations; the sole failure remains the existing utility quantity assertion.
  The matched 10k capacity-cleanup comparison detects no performance regression.
  The HUD now reads actual hourly project counts and housing, site, asset, income and labour
  constraints; unused spawn thresholds and saved hysteresis are removed (format 77).
  This revision passes 2,167 library tests, all three growth scenarios and isolated headless/rendered
  Godot meter checks; only the pre-existing utility quantity assertion fails.
  The reversed 10k performance comparison records +0.126 ms per hourly tick (about 5.3%);
  daily timing is unchanged statistically, and performance acceptance remains open.
  Clearance now removes only deserted empty sites, preserving healthy vacant homes and workplaces;
  its pressure thresholds and saved hysteresis are removed (format 78). Worker reservations now
  follow actual employment: losing funding cannot release a still-assigned employee to a new project.
  The grocery-failure regression now replaces the shop without rezoning and retains positive
  operating cash and 96% lifetime staffing over 180 days. Fresh verification passes 2,171 library
  tests and all three growth scenarios, including both cash continuations; only the existing utility
  assertion fails. The latest combined HUD/clearance 10k comparison detects no significant change,
  but does not close full-redesign performance acceptance or the earlier HUD timing concern.
  Household departures now use one eligibility policy in planning and execution; recently displaced
  and recovered households are protected, and unused departure slots cannot remove housed families.
  Format 79 removes the citywide crisis-removal credit. Departure and housing regressions pass;
  all three growth scenarios and both cash continuations pass, with the existing utility failure
  still tracked. A fresh year of the original stalled save grows from 7 to 80 residents, with all
  15 firms earning positive operating cash. Matched departure execution improves at every measured
  size (65,536 households: 3.688 to 0.862 ms); full-redesign performance remains open.
  Instant business upgrades now share workforce/customer reservations with new projects, credit
  incumbent jobs once, and cannot use unfinished homes. Target recurring costs include retained
  employees and target-level property tax. Fresh validation passes 2,173 library tests and all three
  growth scenarios, including both cash continuations; only the existing utility assertion fails.
  The saved-town year still retains 80 residents and all 15 firms with positive operating cash.
  The combined exit/upgrade 10k comparison matches city outcomes; hourly +4.8% (p=0.10) and daily
  timing differences are not significant. Active-project scaling and performance acceptance remain open.
  Upgrades now proceed independently of citywide pressure; format 80 removes their saved
  hysteresis and authored thresholds. Shared target working-capital valuation counts cash,
  usable inventory and paid cargo, replacing the duplicate four/eight-day cash-only reserve.
  Fresh verification passes 2,174 library tests and all three growth scenarios, including both
  cash continuations; only the existing utility quantity assertion fails. The saved-town year
  retains 80 residents / 66 employed and all 15 firms with positive operating cash.
  Business downgrades now preserve supportable incumbents and require a viable replacement with
  shared worker/customer claims. Fresh verification passes the eight-case planner regression,
  2,175 library tests and all three growth scenarios; only the existing utility assertion fails.
  Matched 10k hourly timing rises 16.3% initially and 4.4% in reversed order (the latter not
  significant); the timing concern and active-level-change scaling remain open.
  Format 81 removes downgrade thresholds, saved hysteresis and zoning growth-profile references.
  Downsizing now protects ready homes reserved for workers, vacancy space and unhoused households;
  lower tiers cannot hide viable upgrades. Fresh verification passes 90 demand tests, 2,178 library
  tests and all three growth scenarios, including both cash continuations; only the existing utility
  assertion fails. The incremental matched 10k comparison detects no significant timing change;
  active level-change planning takes 0.577 / 4.173 / 30.727 ms at 2k / 16k / 131k buildings.
  This does not establish active-queue scaling. Business proposals and queued execution now use
  actual outside-route freight prices, including the proposed asset's door. Fresh verification
  passes 2,181 library tests and all three growth scenarios, including both cash continuations;
  only the existing utility assertion fails. The matched 10k comparison detects no significant
  incremental timing change. Consumer forecasts now use each household's recurring disposable
  income, shared by hiring and project reservations; format 82 preserves that census on reload.
  Fresh verification passes 2,185 library tests and all three growth scenarios, including both cash
  continuations; only the existing utility assertion fails. The 10k hourly estimate rises 12%,
  with different admissions, so matched performance acceptance remains open. Full net capacity now
  stays reserved across construction completion and staffing searches, matching live hiring;
  replacement credits and maintenance demand use the same net accounting. The adapted saved-town
  year avoids the unstaffed second health shop and its 3,465 owner grant while retaining 80 residents
  and all 15 operating-cash-positive firms. Fresh verification passes 2,188 library tests and all
  three growth scenarios, with only the existing utility failure; the matched 10k comparison
  detects no significant incremental timing change. Format 83 removes the obsolete R/C/I pressure
  values, their normalization work and saved columns. Daily departures now reuse only the parallel
  household census; the saved-town year remains byte-for-byte identical to the previous report.
  Fresh verification passes 2,181 library tests and all three growth scenarios, including both
  cash continuations, with only the existing utility assertion failing. Matched 10k hourly cost
  decreases 9.95%; daily timing shows no significant change. New isolated queue measurements
  reserve 65,536 projects in 11.161 ms and make 32,768 new claims in 2.791 ms. Repeated project
  validation stays near 0.32 ms per 1,024 checks as background buildings grow to 131,072;
  88 demand and 11 queue regressions pass. The shared operating calculator now accepts per-resource
  supply quotes and matching stock replacement prices. Fresh verification passes 2,184 library
  tests and all three growth scenarios, including both cash continuations; only the existing
  utility assertion fails. All growth and saved-town reports are unchanged; the matched 10k
  comparison detects no incremental regression. Live callers retain import quotes until finite
  local supplier reservations are connected. Housing construction now includes existing unhoused
  households in its capacity target, even without new jobs or an outside connection; ready and
  committed homes offset that need once. Both new regressions reproduce the omission before the
  fix and pass afterward; the full run passes 2,186 library tests and all three growth scenarios,
  with only the existing utility assertion failing and unchanged long-run reports. The initial
  10k timing increase does not reproduce in three balanced-order repeats; all city records match.
  Existing residents now claim affordable ready homes before hourly job and arrival planning,
  using level ordering in the existing vacancy index and the census's member links. Daily eviction
  clocks are unchanged, and moving out of a broken home now releases its old occupancy. Fresh
  verification passes 2,189 library tests and all three growth scenarios, including both cash
  continuations; only the existing utility assertion fails. Long-run and saved-town reports are
  unchanged. Matched 10k timing shows no significant change; 128 rehousing claims stay near
  0.02 ms through 65,536 unrelated vacant homes. Future-home reservations now match displaced
  households by completion time and individual affordability, using actual unemployed adults and
  preserving physical places for nonworkers. Post-employment counts exclude unhoused employees
  from housed labour totals. Fresh verification passes 2,195 library tests and all three growth
  scenarios, including both continuations; only the existing utility assertion fails, and all
  growth/saved-town reports remain identical. At 65,536 homes, displaced-household matching takes
  2.42 ms; 512 prepared worker claims stay near 0.02 ms. The initial matched 10k hourly increase
  does not reproduce in reversed order; all city records match. Live hiring now stages finite local
  production claims using actual supplier prices and directed routes; rejected operations release
  their claims exactly, and dispatch can choose a cheaper executable import. The construction-stage
  full release run passes 2,204 library tests, all three growth scenarios and both cash continuations, with
  only the existing utility assertion failing. The saved-town year retains 80 residents and all
  15 operating-cash-positive firms; optimization preserves all growth and saved-town reports.
  The earlier matched 10k hourly increase from 2.69 → 5.79 ms remains unresolved.
  Construction integration adds no detected regression (5.672 → 5.655 ms hourly), with identical
  city records. Successful placement of 1,024 factories takes 113.36 ms, excluding setup/first
  check, and verifies 13,414,400 owner equity. Zoned construction shares residual inputs across queued/new
  projects, requotes the selected alternative, and commits only after physical placement. Ordered
  replay retains full output reservations without understating unfinished shops' inputs.
  Live services also reserve finite inputs while retaining fiscal payroll limits; the service
  follow-up passes 129 household tests, 99 demand tests, both continuations, all growth scenarios,
  expansion and recovery, with reports unchanged. Upgrades/downgrades now release only the
  incumbent's finite input claims and value retained stock at quoted prices. The subsequent full
  run passes 2,207 library tests, all growth scenarios and both continuations, with the same known
  utility failure and unchanged reports. Matched hourly timing is unchanged (5.547 → 5.581 ms).
  Constructing farms/extractors and services now reserve finite inputs using actual work areas,
  private capital and separate future fiscal ceilings, including placement, undo and remapping.
  The final release run passes 2,211 library tests, all growth scenarios and both continuations;
  only the known utility assertion fails, with all five reports unchanged. The small initial
  hourly increase does not reproduce in reversed order (5.667 ms baseline / 5.661 ms current).
  Private snapshot input demand and supplier quantities now use exact funded recipe activity,
  capped by current staff; rounded jobs cannot inflate production. Local repricing retains a
  valid import alternative when needed to preserve funded staffing and releases rejected claims.
  Fresh verification passes 2,213 library tests, all growth scenarios and both continuations;
  only the known utility assertion fails, and all five reports match. The first 4% hourly increase
  does not reproduce in reversed order (5.608 ms baseline / 5.503 ms current). Fresh physical
  placement verifies 1,024 factories and exact owner equity in 115.45 ms, excluding preparation.
  Equal-route recurring quotes now prefer the cheaper supplier before building index; cached
  search, rollback and proposed-door coverage pass with all 419 economy tests.
  Matched hourly timing detects no incremental change (5.710 → 5.669 ms), with identical city records.
  Recurring quotes now include receiving-window goods prices, with boundary revalidation and
  planning snapshots built from the matching refreshed funding view. Fresh verification passes
  2,216 library tests, all growth integrations and both continuations; only the known utility
  assertion fails, with all five long-run reports unchanged.
  The initial 8% hourly timing increase does not reproduce in reverse order (5.628 / 5.657 ms);
  discrete benchmark counts match, while current treasury ends 54 currency lower. Physical
  execution verifies 1,024 placements in 110.62 ms; warm queue checks remain flat with background size.
  Accepted local funding now publishes additional staffed output into the shared supply book;
  compiled dependency phases place suppliers before downstream buyers. Fresh verification passes
  424 economy tests, 2,219 library tests, all growth integrations and both continuations. Only the
  known utility assertion fails; all five long-run reports remain unchanged.
  The initial hourly increase does not reproduce in reverse order (5.663 / 5.565 ms, p = 0.23);
  discrete benchmark counts match, with current treasury 54 currency higher.
  Live consumer firms now reserve individual recurring family budgets and desired quantities at
  seller prices, with directed shopping round trips and exact rejected-quote rollback. Household
  car access shares the existing census and is reconstructed on load. Commercial construction now
  forks that customer book for constructing/queued projects and replacement rollback; quotes carry
  supported workers through selection, labour calendars and execution. Input-free services are
  included. Fresh focused checks pass 431 economy and 24 pathing tests before the final bounded
  route-cache follow-up. The subsequent current-source release run passes 2,227 library tests,
  all growth integrations and both reload continuations; only the known utility assertion fails.
  The saved-town year passes with an unchanged report and 15 operating-cash-positive firms.
  Fresh matched hourly timing is 6.508 → 6.462 ms against the pre-consumer build (p = 0.88),
  but 2.545 → 6.556 ms against ready-rehousing: the full regression remains. The daily workload
  also changes final employment, so it does not establish equivalent outcomes.
  Cost-only CCH queries and directed pedestrian traversal now reuse prepared search storage.
  A subsequent seller-price correction and reusable commute-query storage pass 2,229 library
  tests and all growth integrations, with only the known utility assertion failing; growth and
  saved-town reports match the preceding build. Matched hourly/daily changes are not significant
  (6.599 → 6.553 ms / 630.34 → 563.60 ms), and the full regression remains. Business financing
  and replacement dependency work are still active. The business ledger/router now has focused
  coverage for shared financing, directed delivery prices and exact replacement rollback.
  Live funding now validates provisional business purchases jointly: both required financing
  regressions pass, including local recipe cycles and unfunded-buyer withdrawal. Household
  output cannot be promised again to business inputs (442 economy tests pass). Subsequent work
  links business deliveries into owned input receipts, reserves current staff before expansion,
  and forks financed business customers into construction, queues and execution. The first
  construction integration passes 445 optimized economy tests. The preceding release passes 2,241
  library tests, all growth integrations, both continuations and the unchanged saved-town year;
  only the known utility assertion fails. Matched hourly timing regresses about 51%; reversing
  run order still shows about 16% (7.0712 → 8.2182 ms). Daily differences are not significant.
  The 10k benchmark ends with six fewer employed residents; each executable repeats its own
  records exactly. Performance and equal-outcome acceptance remain open. Replacement output/dependency
  revalidation, mixed-market closure and scaling remain open. Subsequent bounded complete freight caches,
  combined household/business activity and customer reassignment after financing rejection pass
  448 optimized economy tests. Fresh release checks pass 2,244 library tests, all three growth
  integrations, both reload continuations and the saved-town year; only the known utility
  assertion fails. All five long-run reports match the preceding build. The first matched
  hourly increase (7.123 → 8.001 ms) does not reproduce in reversed order (7.497 / 7.584 ms,
  p = 0.71); complete economic records match. Earlier regressions and outstanding runtime
  requirements remain open.
  Replacement probes now support exact enclosing rollback across several input/customer owners.
  Output publication and affected-buyer traversal remain unfinished. A focused fragmentation
  regression exposes receipt growth beyond the previous bound. Live matching now retries with
  prepared storage (452 optimized economy tests pass); construction/replacement growth remains open.
  Matched 10k timing detects no additional regression (7.165 → 6.815 ms hourly), with identical
  economic records. Earlier regressions remain open.
  The preceding rollback/numeric revision passes 2,247 release library tests, all growth integrations,
  both reload continuations and the unchanged saved-town year, with only the known utility failure.
  Prepared replacement sources now retain actual recipes, prices and doors through CCH metric
  changes; 453 release economy tests pass. Their output transactions still need connection to
  replacement admission and affected-buyer financing revalidation.
  The small initial hourly increase is not significant in reversed order (6.641 / 6.742 ms,
  p = 0.30); economic records match. Earlier performance regressions remain open.
  Operation records now retain supported plans through construction; replacement payroll is
  capped at target slots. Buyer-local business receipt withdrawal preserves exact enclosing
  rollback, and retained prices include receiving-window charges (455 release economy tests pass).
  Matched 10k timing detects no additional regression (6.882 → 6.962 ms hourly, p = 0.38),
  with identical economic records. Runtime affected-operation integration and full performance
  acceptance remain unfinished; details and evidence stay in `demand.md`.
  Customer lookup now retains buyer/recipe-port geometry across financing changes. Fresh checks
  pass 2,251 library tests, all growth integrations, both continuations and the unchanged saved-town
  year; only the known utility assertion fails. Matched hourly time improves in both orders
  (8.116 → 6.930 ms initially), with unchanged economic records. A subsequent exact stop after
  the last active bucket entry passes 456 release economy tests and both locality benchmarks.
  Its small initial hourly increase does not reproduce in reversed order (7.011 ms baseline /
  6.940 ms current, p = 0.51), with unchanged economic records. Full runtime/performance
  acceptance remains open.
  Buyer input reseeding now reuses withdrawn account slots and restores appended/overwritten
  rows and routing availability exactly on rejection (457 release economy tests pass).
  The initial hourly timing increase does not reproduce in reversed order (6.955 ms baseline /
  6.869 ms current, p = 0.29), with identical economic records. Runtime replacement integration
  and full performance acceptance remain pending.
  Household reservations now share the enclosing runtime replacement transaction, restoring
  several accepted owner changes together and recycling old receipts. Fresh verification passes
  2,254 release library tests, all growth integrations, both reload continuations and the unchanged
  saved-town year; only the known utility assertion fails. The initial apparent timing gain does
  not reproduce in reversed order (6.947 ms baseline / 6.951 ms current, p = 0.95), with identical
  economic records. Output publication, affected-operation financing and full performance
  acceptance remain open.
  New, queued and constructing projects now publish input purchases backed by their own
  supported operation. Placed construction uses actual cash/cargo/stock, and failed placement
  proofs roll back future demand. Buyer doors use prepared existing resource buckets and
  parcel identities. Selective downstream input repair now preserves unaffected supplier
  tranches and exact rollback. Replacement selection now withdraws/publishes output and
  revalidates affected buyers and suppliers in one transaction; 463 focused release economy
  tests pass, including buyer/supplier insolvency rejection and storage replay. Broad checks
  pass 2,259 library tests, all growth integrations, both reload continuations and the unchanged
  saved-town year; only the known utility assertion fails. Matched hourly timing regresses
  6.9024 → 7.1106 ms (+3.0%, p = 0.01). The physical execution guard subsequently passes
  the same broad correctness checks and unchanged reports; hourly timing increases
  6.9887 → 7.2055 ms (+3.1%, p = 0.01). Receipt-capacity preflight and full-proposal replay
  pass 465 focused release economy tests, including forced arena growth and exact runtime
  replacement rollback. Matched hourly timing shows no significant additional change
  (7.2829 → 7.3068 ms, p = 0.78), with identical economic records. Subsequent queue execution
  retains financed commitments backed by placed housing; 14 targeted queue tests pass,
  including pending-customer reload. The final queue source passes 2,263 library tests, all
  growth/reload checks and the unchanged saved-town year, with only the known utility assertion
  failing. Its initial hourly increase does not reproduce in reversed order (7.2386 ms baseline /
  7.2114 ms current, p = 0.74), with identical economic records. Profiling identifies CCH query
  work as a major cost; direct road-end label indexing passes 25 pathing tests and the final build passes 2,264 library tests, all growth/reload checks and the unchanged saved-town year (only the known utility assertion fails). Matched hourly timing improves 7.1613 → 6.9396 ms; daily timing shows no significant change. The full regression remains. Prepared household bucket positions subsequently pass 466 economy tests, including four-regime populated-market isolation. The first timing run regresses; reversed and repeated comparisons improve, the latter 7.1301 → 6.7020 ms hourly, with identical economic records. That runtime build passes 2,265 library tests, all growth/reload checks and the unchanged saved-town year, with only the known utility assertion failing. Connected-market repricing now passes after correcting premature customer ceilings; 2,266 library tests, all three growth integrations and the saved-town year pass apart from the known utility assertion. Affected input repair passes 468 focused economy tests and restores mixed-market closure from five to three full passes (53.262 → 34.494 ms at 102,400 residents); matched whole-economy timing shows no significant change and identical economic records. Its broad run passes 2,267 library tests, all three growth integrations and the saved-town year apart from the known utility assertion, with all five reports unchanged. The failed-expansion receipt-loss fix passes 469 focused economy tests and 2,268 library tests plus all three growth integrations and the saved-town year, apart from the known utility assertion; all five reports match. Repeated mixed-market timings are closer, with middle-size increases still recorded. Exact household-quote prefix reuse passes 470 focused economy tests, including an uncached oracle and changed-prefix reconstruction, and improves the largest mixed-market diagnostic from 35.408 to 28.114 ms. Whole-economy timing has no significant change and identical records. Broad validation passes 2,269 library tests, all three growth integrations and the saved-town year apart from the known utility assertion; all five reports match. A fresh whole-workload profile points to daily commute routing and hourly entrance geometry; sample loss and incomplete stacks limit the diagnostic. Lazy freight geometry and indexed business-customer route reuse pass 472 focused economy tests. Matched whole-economy timing has no significant change and identical economic records; after temporary-quota recovery, 2,271 library tests, all three growth integrations and the saved-town year pass apart from the known utility assertion; all five reports match. Subsequent worker-local commute-leg reuse and job-query scratch retention pass 473 focused economy tests. Matched timing improves daily settlement 514.89 → 103.30 ms (−79.94%) with identical economic records; hourly 7.0818 → 7.0013 ms has no significant change. Broad validation passes 2,272 library tests, all three growth integrations and the saved-town year apart from the known utility assertion; all five reports match. Exact cross-census household quotation reuse now validates budget/access inputs and seller requests before retaining claims; changed prefixes reset prepared accounts without recalculating the census. Fresh validation passes 475 focused economy tests, 2,275 library tests, all three growth integrations and the saved-town year, with only the known utility assertion and all five reports unchanged. Matched hourly timing improves 6.4418 → 5.2694 ms (−18.2%) with identical economic records; daily timing shows no significant change. Mixed-market warm medians decrease at all five measured sizes in both run orders. Full-route selection now also reuses prepared scratch, eliminating discarded candidate paths and connector allocations. Fresh validation passes 476 focused economy tests, 2,276 library tests, all three growth integrations and the saved-town year, with only the known utility assertion; all five reports match. Exact route-product comparisons pass and warm route medians improve at all four sizes in both run orders. Whole-economy timing detects no significant change (5.3495 → 5.3587 ms hourly; 99.079 → 97.666 ms daily), with matching economic records. The replacement matrix now also passes five queued-buyer variants, with exact all-owner financing/input/household rollback, 15 supported workers and subsequent physical grocery placement. Its final build passes 476 focused economy tests, 2,276 library tests, all three growth integrations and the saved-town year, with only the known utility assertion and all five reports unchanged. Matched timing detects no significant change. Corrected retry attribution puts local funding at 3.352 ms versus import funding at 0.283 ms in the diagnostic profile. Globally absent-customer propagation now reduces the 64-link withdrawal case from about 30 ms to 1.1 ms and from 64 censuses to two. Buyer counting shares the parallel market census; retries scan staffed input buyers. Its final build passes 478 economy tests, 2,278 library tests, all three growth integrations and the saved-town year, with only the known utility assertion and all five reports unchanged. Whole-economy timing detects no significant change; the initial largest mixed-market penalty no longer appears. A subsequent stale projected-supplier handle fix validates current membership before owner lookup; its fresh broad checks retain these counts and reports, with no significant timing change. The per-buyer search-cache trial was removed without a whole-economy gain. Disconnected chains now use component-local buyer tallies: the 64-link/16,384-background case falls from 29.975 to 1.261 ms (64 censuses to two). Final checks pass 2,280 library tests, all three growth integrations and the saved-town year with only the known utility assertion and all five reports unchanged; matched 10k timing detects no significant change (5.4304 → 5.4566 ms hourly, p = 0.84). The remaining unused-method warnings are resolved: superseded probes/harnesses become test-only. The long-standing utility assertion (540 versus 96) was a stale fixture from the retired MJ power recipe; it now expects 540 kg, so later runs have no known failure. The 2026-10-09 correctness follow-up propagates recounted purchase bounds through partly active supplier chains (32 censuses to at most three, exact against replay), preflights census receipt fragmentation exactly, and covers queued supplier-replacement and cyclic-replacement reloads; 2,283 library tests, all three growth integrations and all five reports pass unchanged, while one of four 10k hourly comparisons detected +12.9% that the others did not reproduce. The 2026-10-09 performance follow-up attributes the hourly gap to serial joint financing (supplier search rejected 90% of visited candidates), skips those regions with exact door bounds, hashes registry lookups faster and proves cashless firms unfundable up front: 10k hourly time falls 5.9985 → 5.0895 ms (−15.15%, p = 0.0014) with identical records, the Step-1 +12.9% flag is not reproduced (p = 0.25), the queue slowdown is explained as new required work, and cashless-rival cascade combinations need two censuses instead of one per link; profitability-failing chains still need one census per link, and the payroll/hiring mismatch (`ECON-17`) is fixed: payroll and worker shedding read the funded census capacity, removing the 10k fixture's 355 daily unpaid quits and 611 re-hires with all five reports unchanged. Broader populated execution/scaling stays open; `demand.md` owns the evidence.
  Broader dependency and performance acceptance remain open; `demand.md`
  owns the evidence and validation boundaries.
  Preceding broad checks pass 2,238 library tests, all growth integrations, both continuations and
  the unchanged saved-town year, with only the known utility failure. The joint funding pass
  still adds 12.199% hourly cost in matched runs (7.0255 → 7.8825 ms); performance is not accepted.
  The preceding build passed
  2,224 library tests and all three growth integrations, with only the known utility assertion failing.
  After owner receipts and cached pedestrian proofs, final checks pass 430 economy, 23 pathing,
  25 save tests, both continuations and the saved-town year; its report is unchanged.
  Matched 10k hourly timing regresses 5.7515 → 6.4500 ms (+12.1%); discrete counts match,
  treasury differs. The [fresh AI handoff](archive/demand_history_2026-10-10.md#ai-continuation-handoff--2026-10-08)
  records historical next steps, validation boundaries and artifacts; [continuation progress](archive/demand_history_2026-10-10.md#continuation-implementation--2026-10-08)
  records the current changes and verification boundary.
  Funded-buyer closure, cyclic local chains, replacement output publication, populated
  execution with changing frontage prices and full growth/performance acceptance remain open. See the
  [implementation contract](archive/demand_history_2026-10-10.md#implementation-contract-and-progress).
  The preceding independent-entry full run passes 2,164 library tests and all three growth scenarios,
  including two years with all five business profiles operating. The scarce-labour expansion
  test then passes separately after correcting its capital bound to count actual arriving adults:
  46 added industrial lots produce three factories, each above 95% staffing and operating cash
  positive, spending 26,940 in owner equity. The pre-existing utility-machinery expectation still
  fails. The saved-town replay retains its population after a year, and all 14 firms have positive
  cumulative operating cash with no bankruptcy/removal. Candidate-site freight, local buyer
  affordability/connectivity and full-redesign performance acceptance remain open. This revision is not accepted
  or deployed.
  Failed-business recovery, grocery viability and regional industrial markets repaired 2026-10-06;
  existing village services, area-based producer costs and explicit resource units extend that foundation.
  Production/freight economics now replace fixed outside buying caps; validation is in progress. Next resolve varied-town affordability,
  define funded activities and simplify demand around unmet capacity.
  - The private local-consumption comparison gives 139.83 jobs per 1,000 residents with 20 ha
    reference grain farms, mostly
    food retail/processing. Additional meshes do not create customers; new activities need
    affordable spending or explicit external/public funding.
  - The [regional-market repair](archive/economy_history_2026-10-10.md#regional-industrial-markets-econ-14) replaces export
    price decay with finite shared customer volumes at 1.0× prices; imports remain 1.25×.
    New factories must cover full operating costs, and household admission requires recurring
    income rather than temporary benefits or pantry-refill jobs. Shopping and rehousing fixes
    keep supply tasks viable. The two-year village now sustains 58 residents and 45 jobs, with no
    bankruptcies or replacement capital, no second-year stockouts, and all eligible benefits paid.
    The [service and producer audit](archive/economy_history_2026-10-10.md#village-services-and-producer-audit-econ-14)
    opens barber/pharmacy at 60 residents, each with one worker and positive year-two operating
    cash (+5,719 / +2,685); city recurring balance is +199,536 after transfers and road upkeep.
    Farms/mines now charge 20,000 / 25,000 per added hectare and consume area-scaled utilities.
    Placement/edit previews quote both costs. Corrected freight clock conversion restores input
    deliveries. One-hectare producers cover ongoing costs; oversized sites fail without fresh
    capital. Initial private capital and diagnostic infrastructure endowments are explicit.
    Varied-town pantry shortages and pensioner affordability remain open; the owner doc records
    fresh correctness and matched 10k performance evidence.
  - [Resource units and payload](economy.md#resource-units-and-freight-payload): physical goods
    use kg, electricity kWh (MWh display), water/sewage m³ and services completed-service equivalents.
    Processing and retail quantities conserve mass while price conversions preserve recipe
    monetary values. A carrier holds at most 20,000 kg; per-resource delivery batches remain
    40/50/100 kg. The payload check adds O(1) arithmetic, with no extra routing or trip expansion.
    Save format 72 preserves arrival composition and carrier quotes and still converts pre-70 quantities; oversized
    legacy shipment cargo is rejected. [Production/freight economics](archive/economy_history_2026-10-10.md#production-and-freight-economics-econ-14)
    remove outside purchase quotas. Quotes use cached route time (4 dispatch + 4 per round-trip
    vehicle-hour), with no additional routing for pricing. Producer reorder lots and daily-output
    export batches replace tiny hourly loads. Grain farms produce 20 kg/ha/day (7.3 t/ha/year)
    with two to six workers; placement and resizing enforce a 4 ha minimum. Area
    construction and upkeep remain uncapped. Expansion waits for operating industry to recover startup cash. Unemployed adults
    now accept reachable funded work even with household savings, matching demand’s labor pool.
    Earlier farm validation: 395 Rust checks and both Godot economy/field checks pass; 4/10/20/100 ha
    farms survive two years with positive final-quarter cash and no recapitalization. Matched 10k
    timing detects no significant change. The subsequent shopping repair retains task ownership
    until hourly delivery acknowledgement; work departures no longer discard paid cargo. Admission
    now reserves incoming adults and transfer claims, checks each family's recurring income, and
    preserves approved composition through arrival/save. Applicants advance with simulation hours
    even after rejection; bulk-input purchase days no longer stall recovered factories. Fresh
    validation: 392 targeted Rust tests and all three growth integration tests pass. The two-year
    village grows from 114 residents / 88 employed at year one to 156 / 119, with no replacement
    business capital, no second-year empty-pantry days, and positive recurring city finances.
    All four farm towns now stay supplied through year two. A 20 ha mine's depletion still leaves
    unemployment and household shortages (182 empty-household-days in year two); recovery after
    a large finite-resource closure remains open. The 1/4 ha mine towns stay supplied after depletion.
    Fresh 10k timing on the same eight performance cores detects no significant change
    (hour 2.086 → 2.050 ms; daily intervals remain broad). The fixture has one extra employed
    resident after the admission fix. Unpinned mixed-core comparisons and full limits are in the owner doc.
    The following results belong to the earlier unit-only build.
    [Unit-only validation](archive/economy_history_2026-10-10.md#unit-and-payload-validation-econ-14): 350 Rust checks, three
    growth scenarios and the Godot quantity display pass; matched 10k timings show no significant
    change. Two residential selection tests fail identically on the pre-change build and remain
    separate `DEM-02` startup/selection work.
  - The 2026-10-05 review at `21100889` passed targeted unit tests and concurrent-year
    determinism; both enabled economic targets failed. The starter scenario ends with 12
    households, no jobs and treasury −42,465. The 600-household regional-pull term is not a hard
    immigration cap and does not explain this early failure.
  - The 10k timing fixture runs a live economy since 2026-10-09 (`ECON-18`): agents move and
    `OWA` freight is uncapped, so only road traffic limits trade. Stock checks are spread evenly
    over the hours (`ECON-19`). Since 2026-10-10 each grocery produces, staffs and restocks at
    its own funded census activity instead of a citywide ratio (`DEM-02`), so output matches
    what households buy and empty pantries fall from about 3,750 to 169; service stores follow
    the same rule. Grocery route checks reuse the cached walking proofs with identical results.
    The new baseline is 34.18 ms hourly and 8.60 ms daily. The first live 100k run completes
    after the `ECON-20` crash fix, but its daily workplace search grows quadratically and its
    single border road starves industry. Job search now shares exact network legs across
    workers and hours: 100k option building falls 28% with identical records, and the 100k
    household hour is the main hourly cost. See the
    [fixture record](archive/economy_history_2026-10-10.md#live-economy-fixture-econ-18-2026-10-09).
  - Use matched **10k** hourly/daily performance checks. **The 1M run is deferred** and larger
    tiers do not block this work. Existing scaling fixes (`ECON-15`, `ALLOC-02`–`ALLOC-04`,
    `ROAD-44`–`ROAD-49`, `ROAD-52`, `ECON-16`) and their measurements remain recorded in the
    owner docs; road span earthwork records remain separate work.
  - Healthy-growth acceptance covers household affordability, business survival beyond startup
    funds, recurring fiscal balance and growth where opportunity exists. Numerical ranges and
    the first added activities are still design work. See the
    [plan and evidence](economy.md#growth-redesign-econ-11econ-12-dem-02).
- **Road preview display performance (`ROAD-30`–`ROAD-35`, `ROAD-37`–`ROAD-40` and `ROAD-42` done;
  `ROAD-36`, `ROAD-41` and `ROAD-43` parked)**: prioritize **Road and terrain**. With input-to-display baselines captured, tackle native buffer validation, rendering
  resource reuse, retained geometry locality, packed payload deltas, worker scheduling and
  compatible mesh updates one at a time. Each step needs matched performance and correctness
  evidence. Keep Road only as a comparison; decide whether to retain both modes after measuring
  the improvements. `ROAD-30` now has request-correlated timings, two matched rendered release
  baselines and a diagnostic matrix. Road validation and terrain-resource creation are the
  larger measured frontend costs. `ROAD-31` moves road-buffer validation into a Rust seal certificate.
  Main-thread validation drops from 1.9–5.0 ms to ≤0.11 ms, and matched stationary medians improve 1.6–4.7 ms
  in full mode. `ROAD-32` recycles preview nodes, meshes, materials and textures through a bounded
  display/staging pair. Per-request terrain resource creation drops to zero and full-mode stationary
  medians improve 3.0–4.2 ms. `ROAD-33` keeps unaffected existing road geometry resident while
  junction bounds move. Only the edited approaches are re-clipped and sent, which cuts dense moving
  payloads by 43–66%. `ROAD-34` gives full-mode terrain products display revisions. Unchanged
  road-free patches are sent as metadata and keep their displayed slots, so each pose restages 4–6
  of 16 patches and full-mode stage-and-install falls 0.3–0.5 ms. `ROAD-35` keeps the worker fed with
  the latest pose: idle gaps vanish and 15–70% more previews show while moving. Displayed age falls
  about 11 ms where compiles fit a frame but each result can be a frame older where they take 1.5–2
  frames; that trade-off is accepted. `ROAD-36` measured in-place mesh buffer updates and parked
  them: only 5–30% of moving road-layer bytes are compatible and all submission costs under 0.5 ms
  per result. The 2026-09-29 bottleneck analysis of the 10-case matrix shows the Rust junction
  compile dominates: `road_ms` is 75–90% of worker time, and a four-way `JunctionN` takes 30–38 ms on
  one thread. Two cheaper defects add to it. The previous preview is freed under the result lock,
  costing 1–6 ms per result plus main-thread waits. Junction tasks also starve a small shared Rayon
  pool, causing 40–103 hitch frames in the crossing fixtures with four workers. `ROAD-37` now frees the
  previous preview on a bounded reclaim thread after an O(1) swap, and the lock wait is gone. `ROAD-38`
  gives the preview worker its own Rayon pool, sized to the machine's logical CPUs. The four-worker
  crossing hitches fall to zero with identical products. `ROAD-39` indexes explicit-step lookups in
  node export: junction `export_ms` roughly halves in crossings, with identical products. `ROAD-40`
  inlines rounding, uses fixed-seed hashing and removes re-sorts. A single-thread junction compile is
  9–11% faster, and moving worker time falls 4–11%, with identical products. mimalloc was measured and
  rejected for now: worker time −6%, but peak RSS +31% and a +23% 1M-agent idle tick. The idle-tick regression is `CODE-15`. Three items were measured and dropped:
  - `ROAD-41` (parallelism inside one junction) is parked: the compile is a chain of 0.1–2 ms stages, and the one candidate was neutral in Godot.
  - `ROAD-42` is a no-go: offering the previous pose's topology cache found almost no reusable keys and slowed moving compiles by up to 2%.
  - `ROAD-43` is parked: the roughly 90,000 allocations per junction compile are small stage products, not reusable scratch, and removing 10% of them changed nothing measurable.

  Next: the Road only review
  ([findings and tasks](archive/roads_legacy_surface_2026-10-23.md#preview-compile-bottlenecks-road-37road-42)).
  [Ordered plan and acceptance criteria](archive/roads_legacy_surface_2026-10-23.md#preview-display-performance-plan-road-30road-36).

- **Codebase audit (`AUDIT-01`, paused by user)**: review the economy, buildings/save lifecycle, Rust/Godot boundary, and network/terrain for obsolete code, duplicated authority, correctness and scaling problems. Coverage and fresh validation are tracked in `code_audit.md`.
  The current passes correct household/freight accounting and persistence, indexed agent removal,
  deterministic demand totals, duplicated shopping helpers, commute-clock conversions and
  save-file preservation on failed writes, shared world-size/malformed-state validation and
  redundant graph rebuilds, allocating/overflowing asset-registry queries, and shared world-reset
  cleanup and startup defaults, stale building meshes and empty pack-selection handling,
  cached building-render requests and indexed building picks. Live service funding now rejects
  non-finite input, and obsolete random-building/test-fixture code is removed.
  Agent scheduling now uses the live world's saved day length through a shared clock reference.
  Daily agent updates run in parallel. Redundant environmental fixture and API state is removed.
  Environmental overlays refresh daily, sample world-space cell centres, and rasterize rows in
  parallel. Single-row/column grids interpolate and clamp correctly; shader intensity and
  world-edge sampling now match those pixels, with unused shader controls removed.
  Live speed controls share Rust-owned steps, reject unsupported values, and preserve the HUD
  when a request is rejected. Saved clocks enforce the same 32× limit and authored 60-second floor.
  Mine area edits now preserve depletion, invalid reserves are rejected on save/load, and shared
  polygon queries replace three copies. Sparse-grid loading avoids default-only payload allocations
  and rebuilds chunks in parallel. Terrain/water diagnostics share their buffer reader, and refined
  terrain exports one height buffer; water exposes one source layer. Farms and mines share ordered
  owner remapping, with logarithmic mine lookups. Claim preparation uses measured parallel batches,
  and final-agent removal clears retained traffic. Lane tests now compare actual occupancy.
  Speed updates no longer keep a second agent-sized buffer; unused whole-agent clone/clear APIs
  are removed. Movement dispatch and tests share column construction; route repairs and watchdog
  recovery reuse the same state mutators. Access steps avoid a redundant segment lookup.
  Movement fixtures share setup and require completed junction crossings. Connector exits and
  lane changes now share reservations; fixed lateral moves choose deterministic owners before
  parallel movement. Resident, arrival and freight spawning share initialization, with obsolete
  spawn arguments and copied road-edit fixtures removed. Road-edit lane reattachment now uses
  deterministic nearest-distance ordering. Retired in-place edge compaction and its disconnected
  remappers/tests are removed; live save snapshots retain their existing mapping path.
  Demand uses resource-specific shortages throughout, with the obsolete aggregate fallback and
  retired labour rejection telemetry removed. Zoning profiles share their immutable cache and
  reject malformed colours and overflowing runtime IDs. Building removal and undo now update
  parcel occupancy through the existing ID index, without scanning unrelated parcels.
  Selected building actions reuse that ownership index and validate stale keys without copying
  every building into a temporary lookup table; repeated lifecycle defaults and fixtures are removed.
  Parcel geometry repair updates only affected chunk memberships and preserves pick order;
  temporary chunk lists and copied rectangle/query helpers are removed.
  Building-site radius maintenance keeps the exact maximum locally unless that maximum decreases;
  full reductions use Rayon, and discarded derivation/duplicate removal code are removed.
  Immediate road edits preserve unrelated buildings' rezoning grace; daily maintenance supplies
  elapsed days explicitly. Duplicate expiry coverage and obsolete demand/immigration fixtures are removed.
  Zoning reserves full explicit-building lots across chunk boundaries, using the existing lot lookup
  even when imported structures have compact support footprints.
  Family and variant selection share one deterministic parcel hash; fixed vectors replace the copied
  test algorithm, and repeated startup fixtures and unused helper arguments are removed.
  Site feasibility records local road dependencies on the fixed query grid, independent of render
  chunk size/origin; local road updates invalidate cached verdicts while remote updates retain reuse.
  Exact routing breaks equal-cost ties deterministically, uses junction-local meeting lookups and
  shares search-state updates and reconstruction buffers; unused A* and heuristic state are removed.
  CCH construction scratch stays local to the build, and its unused elimination tree is removed;
  measured retained storage falls 6.5–11.3% with approximately unchanged build/drop cost.
  Road/site materials no longer load unused displacement textures or discarded road-concrete
  normal input; all 36 render references match, with 48 MiB less texture storage across six materials.
  Vehicle turn whitelists no longer reject or detour walking routes; sidewalk connector checks
  remain authoritative. Finished routing hierarchies return spare construction capacity, with the
  measured cost of additional pedestrian alternatives recorded alongside the memory savings.
  Lane edits preserve untouched far-end connections and assign deterministic IDs. Full/local lane
  builders share construction, and local updates no longer scan the surrounding city's lane maps;
  repeated fixtures and two weaker tests are removed without losing their stronger coverage.
  CCH and flow fields now permit walking both ways along one-way roads and zero-lane footpaths,
  with shared direction masks and disjoint walking alternatives where needed. Five unused routing
  APIs and repeated fixtures are removed; measured compact flow caches remain in use.
  Node edits preserve independent profile heights, update self-loops once, and repair spatial
  entries, canonical aliases and routing costs. Local merges use adjacency instead of scanning
  the city; the retired edge-merging API and redundant split/length code are removed.
  Editor and border node selection share the existing spatial index and live-node checks, with
  deterministic ties and distinct horizontal/3D distance rules. Unused snapping/projection APIs
  and duplicate query helpers are removed; local selection no longer scans every city node.
  Road hovering excludes deleted roads and searches existing spatial bounds; thirteen obsolete
  zoning/geometry query methods and their unused caller chains are removed.
  Node queries account for hash-table capacity retained after index rebuilding, keeping small
  local queries independent of historical node storage.
  Selection owns the lane editor; its inactive duplicate and unused gesture fields are removed.
  Switching tools, clearing connections and consumed releases cancel pending gestures, while
  outgoing self-loop handles remain connectable. Control picks share one terrain hit per update.
  UI settings reject non-finite scale, discard partial parse results on recovery, and refresh
  fonts/windows from one settings snapshot while preserving later setting changes.
  The latest complete release run passes 1,765 tests;
  matched subsystem timings are recorded in the owning subsystem docs linked from the audit ledger. Remaining passes are
  paused at a validated checkpoint; resume instructions and persistent evidence are in `audit-state/` at the project root.

- Residential buildability now uses the same flat-site solver as explicit buildings. Demand selects
  among geometrically feasible assets; zoning previews reject unsupported lots visibly without
  changing terrain. Local dependency caching avoids repeat grading on unchanged sites. See
  [`building_allocator.md`](building_allocator.md), [`zoning.md`](zoning.md) and
  [`earthworks.md`](earthworks.md) for hillside regression coverage and verification.
  The follow-up audit aligns terrain picking with render acceptance, validates in-place level
  changes at fixed support heights, and removes stale asset-index membership and duplicate paving
  elevation/driveway preparation state.

For active tracked work, use [`roadmap.md`](roadmap.md).

- `ROAD-24` completed: RoadEditPlan's local topology/profile/site/terrain ownership, explicit readiness,
  atomic adoption, rollback and undo are implemented. Ownership is separate from elevation;
  approaches can rise inside junctions without shortening the 32 m transition. Terrain gaps
  are fixed at their source: shared-side grading uses uncut halo contributors, guide heights
  share one terrain authority, and metric constraint incidence and strict tile bounds prevent
  slivers. Missing/discarded terrain faces block paired publication in both Rust and Godot.
  The complete profile-finalizer dirty ledger now feeds both planning and commit. Load repairs
  only rejected grounded junctions using that same finalizer; saved node 34 and all 27 reference
  terrain patches compile, without changing the checked-in SQLite or valid nonincident profiles.
  Windowed and headless replays pass all 39 strokes / 158 profiles with zero audit failures;
  117 rendered captures retain the before/preview/committed evidence. All 1,634 Rust tests
  (3 ignored), 15 Python checks, five Godot suites and the 15-test single-worker replay pass.
  Populated-worker measurements pass three processes × 100 observations per level: growing
  remote state to 100,000 buildings / 600,024 agents changes worker p50 from 20.19 to 20.52 ms
  with identical local terrain; readiness stays below 0.019 ms. Source recovery and guide
  incidence now use bounded local queries. Three larger matched timing pairs (20 repetitions,
  three warmups) put second-T preview readiness at 50.89→53.98 ms and mixed-width crossing at
  67.37→69.70 ms, with first-idle effectively unchanged. This small cost for complete terrain is
  accepted explicitly; no general speedup or 60 FPS guarantee is claimed. Details and historical runs:
  [`roads.md`](archive/roads_legacy_surface_2026-10-23.md#kuopio-terrain-regression-replay-road-24).
  The September 9 audit separates CDT pre-composition checks from final buffer acceptance,
  rejects missing/invalid render products in the common validator, and removes obsolete two-pass
  regrade APIs/telemetry. Rustdoc links and load/site/undo/readiness documentation are corrected;
  historical intermediate failures are explicitly separated from current acceptance.

- `ROAD-05`: fixed world-aligned refined-terrain CDT tiles and immutable prior-generation reuse are
  implemented, including cached tile render buffers, bounded incremental road undo with exact
  pre-edit surface-cache restoration, stable exact-XZ `JunctionN` contact reuse, and uniform-height
  ownership reuse. Topology-changing junction rebuilds now also reuse unchanged exact
  same-material contour-pair contacts, cross-kind raised-step contour-pair output, indexed
  raised-step source/group contributors, final noded contact components, and retained-contact
  decisions/authority. Fixed world-aligned source/target tiles and semantic source deduplication
  make later raised-step passes visit only new sources or changed target groups; point incidence no
  longer scans every source. Retained-contact authority uses reverse-indexed immutable buckets, and
  diagnostics separate current-generation duplicate lookups from previous-generation reuse.
  Node-local keys ignore raw edge-ID churn. Canonical ownership cleanup including final self-touch
  splitting, seam extraction/materialization, and final-boundary point provenance now promote exact
  unchanged contributors from the immutable prior generation. An exact final owned-shape/constraint match
  also replays the complete footprint, seams, boundary arrangement, and diagnostics while retaining
  the nested seam cache for the next edit; removed entries are dropped after changed builds,
  Bend-to-JunctionN transitions retain contributor state, and indexed boundary-reference
  construction replaces full point scans. Remote third-road splits now
  recompile the existing and newly created `JunctionN` pieces as one atomic surface generation,
  retaining the last complete render generation on any required-node failure. World-definition
  and save replacement publish their final road generation before terrain/water workers resume,
  while water-only query revisions retain valid unchanged road clipping. Semantic node export now
  reuses final explicit-step topology, exact-XZ height-conflict cohorts, top-boundary contributors,
  and raised-step spans/faces with current-generation index rebinding; final-step misses use
  compact edge-local authority keys and spatially indexed compatible overlap candidates. Exact
  async road-preview validation now follows the matching commit across both the Godot and simulation
  thread boundaries, guarded by generation and complete input equality. That certificate now also
  carries immutable node-topology candidates: an exact node-local rail match reuses contact output,
  exact height identity reuses boolean ownership and the validated triangulated arrangement, and
  every mismatch takes the cold compiler path. Preview topology/profile solving now also consumes
  the same bulk split-edge dirty ledger as the matching simulation-thread commit, so close junction
  clusters retain all exact preview-produced span and node artifacts. Refined-terrain planning now
  sends only contributor-bearing tiles through Spade, lets the existing side-manifest-aware regular
  filler own empty neighbors, and shares each contributor's one exact grading-margin probe between
  coverage and guide generation. Pre-clipped road provenance now resolves exact component edges
  through a deterministic sorted index, while canonical CDT bypasses redundant source-vertex
  recovery only for loops whose source endpoints are already represented. Fresh release gameplay
  measurements pass; complete assembled node export buffers remain. Preview validation now seeds
  committed node-topology candidates through its local node map. Terrain tiles retain exact
  road-input clipping while resampling terrain/site grading. A controlled 48-tile release cache-hit
  benchmark reduced input assembly from 1.650 ms to 0.972 ms (1.70x); the headless gameplay matrix
  shows no clear end-to-end improvement. All 1,541 Rust tests pass; cache-hit timing is available via
  `cargo test --release benchmark_terrain_cdt_road_input_reuse -- --ignored --nocapture` in `rust/`.
  Road-tool UX now retains generation-checked edge targets with continuous projection, reserves
  fixed snaps for nodes, removes interior-knot snap gaps, and coalesces preview updates after fresh
  per-frame cursor sampling. Clicks use current pointer coordinates; fine movements cannot reuse
  an old exact preview. Cursor sweeps, input bursts, camera-only movement, stale targets/results,
  native cursor payloads, and click-before-frame behaviour have targeted regression coverage.
  Moving and settled previews now show shared asphalt/sidewalk textures and lane dividers.
  Valid placement is untinted; checking/rejection feedback remains amber/red. Coarse moving
  ribbons use display-only terrain draping with 15 cm clearance; completed paired previews use
  canonical unlifted road/terrain products. Prepared placement heights remain authoritative. Full-width hill,
  elevated-road, walkway-width, native payload, and rendered-material checks cover the change.
- `QA-01`: revalidate and root-cause the old long-run sim-thread panic.
- `WATER-01`: harden baseline-water rendering and remove remaining dense compatibility boundaries.
- `MOB-01`: ship bicycle support as the next transport mode.
- `DOC-01`: finish replacing old numbered backlog references in live docs.

`QA-01` is now parked in [`roadmap.md`](roadmap.md): the old long-run sim-thread panic has not reproduced recently, including at least one overnight run, so it is no longer treated as an active blocker.

`ROAD-06` / `ROAD-07` are [parked historical reports](roadmap.md#parked-historical-reports),
not current blockers. Their original commit-safety gap is superseded by `ROAD-12` / `ROAD-24`;
reopening requires a current reproduction, not an assumption that the old geometry still fails.

## System Ownership

| Area                                                        | Owning doc                                             |
| -------------------------------------------------------------| --------------------------------------------------------|
| Current status / priorities                                 | [`project.md`](project.md), [`roadmap.md`](roadmap.md) |
| Stable constants / formats / vocabulary                     | [`reference.md`](reference.md)                         |
| Entrance / exit / trip attachment                           | [`entrance_and_exit.md`](entrance_and_exit.md)         |
| Lane-bound vehicle traffic movement                         | [`traffic.md`](traffic.md)                            |
| Vehicle models, sizes, lamps and vehicle assets             | [`vehicles.md`](vehicles.md)                          |
| Building models, facts sidecar, lot conventions, catalogue  | [`buildings.md`](buildings.md)                        |
| Economy / freight / household runtime                       | [`economy.md`](economy.md)                             |
| Demand / city-growth pressure / admission-removal ownership | [`demand.md`](demand.md)                               |
| Zoning                                                      | [`zoning.md`](zoning.md)                               |
| Terrain ingest / chunked terrain runtime / world terrain    | [`terrain.md`](terrain.md)                             |
| Building placement / removal / frontage attachment          | [`building_allocator.md`](building_allocator.md)       |
| Gameplay HUD / menus / floating windows                     | [`ui.md`](ui.md)                                       |
| Asset-editor workflow and pack contract                     | [`asset_editor.md`](asset_editor.md)                   |
| Road surface / roadbed replacement                         | [`roads.md`](roads.md)               |
| Debug channels / log / in-game debug console / `run.sh` debug flags | [`debug.md`](debug.md) |
| Simulation clock / scheduler / sim-frame budget | [`simulation.md`](simulation.md) |

## Recent Structural Changes

- The main menu downloads the Kuopio buildings and a music pack and installs them, checked against the SHA-256 compiled into the game (`TOOLS-85`, 2027-01-02; [as built](asset_editor.md#downloading-packs-in-the-game--tools-85)); also from Options → Mods. Releases attach no packs, and their job still checks the listed ones. No save step.
- The game plays music (`SOUND-03`, 2026-12-29; [the player](sound.md#music-player)): the player's own folders and playlists, and music packs, in MP3, Ogg Vorbis, WAV and FLAC. The `symphonia` crate (MPL-2.0) reads tags and decodes FLAC. Isolated test projects play no sound. The three songs first bundled left the game on 2026-12-31.
- No building is left hanging over or under its street by the terrain brush (`TERRAIN-94`, 2026-12-29; [rule](terrain.md#gameplay-terrain-shaping)): where no height gives it a drive of 12 %, it takes one of up to 1:2, and where that fails too the stroke is undone with a notice. No save step.
- Residents who walk or ride to work and school leave by the time their own way takes, crossings and riding included, so riders no longer come almost an hour early (`ROAD-154`, 2026-12-29; [the plan](traffic.md#cycling-road-153), [landing record](simulation.md#landing-record-of-the-leaving-times-road-154-2026-12-29)). No save step.
- The economy, with agents, live parking and the save, is a package of its own between the simulation and the bridge (`CODE-44`, 2026-12-29; [crates, rules and numbers](simulation.md#crates-code-43)). An economy edit no longer rebuilds roads, terrain and parcels. City speed is level. No save step.
- The Rust code is split into packages, the simulation, the Godot bridge and the checks (`CODE-43`, 2026-12-29; [crates, rules and numbers](simulation.md#crates-code-43)). A test build after an edit takes about half the time, city speed and the rendered view are level, and the 30k days end bit for bit as before. No test file reads another, checked by the gate. No save step.
- The second driving merge landed (2026-12-28, save format 153): the city's phone in place of the City panel, a Country Road with marker posts, roadside ditches (`ROAD-155`), puddles, storm waves, the water scooter and swimming (`TRAFFIC-55`), driving with weight and gravel slides (`TRAFFIC-53`), people who react to the player (`TRAFFIC-52`), many new sounds, a second hand-made map (`TERRAIN-106`) and shorter map loads (`RENDER-144`). City speed is level with the build before it; the view's median frame is 0.3-0.7 ms longer in a few turns and zooms ([landing record](simulation.md#landing-record-of-the-second-driving-merge-2026-12-28)).
- A car that loses its parking place while it turns in a junction drives on `TRAFFIC-57` (2026-12-28; [the rule](traffic.md#recovery-park-02)): it plans from the end of the road ahead, and waits there when nothing can be planned. It used to stand in the junction for good. No save step.
- A church gives food to families without food and money `ECON-62` ([food aid](economy.md#food-aid-econ-62)): one of the family fetches the slider's days of food (0 to 7, default 3) from the family's own grocery at the city's cost, a budget line of its own. The people are served in the order they came, 12 families an hour for each worker of the church, and nobody is sent whose turn would come after closing. People gather from 08:00 and the baskets are handed out from 10:00 to 16:00. The line stands in the yard, one shopper a family, and goes on along the sidewalk of the street and round the corners of the block when the yard is full, with room to walk past. Save format 153.
- The lamps of apartment yards and fuel stations light the ground `PARCEL-101` (landed 2026-12-26; [as built](parcels.md#2141-as-built-a-buildings-own-lamps-light-the-ground-parcel-101)): a lamp among a building's own model parts shines at night with the street lamps, as a shop's lot lamp does. Drawing only, no save step.
- Offices, schools and churches go dark after closing time, room by room (`RENDER-137`, 2026-12-27; [the rule](asset_editor.md#gameplay-window-emission--render-09)): a few windows stay lit for the cleaners, and factories, shops and utilities stay lit all night. Drawing only, no save step.
- Five new workplaces as data `ECON-84` (2026-12-27; [shipped catalog](economy.md#shipped-catalog)): a print shop, a house element factory, a small machine shop, a joinery and a bakery, with the export goods printed goods and wall elements. No asset binds them yet, so no city builds one. No save step.
- A car repair shop can grow on industrial land (`ECON-85`, 2026-12-27, [the rule](economy.md#a-service-store-on-industrial-land-econ-85)). It shares demand with service stations. Residents drive to both, and families without cars still pay as before. No asset binds the repair shop yet. No save step.
- The driving, vegetation, water and weather branch merged (landed 2026-12-27, save format 152, older saves refused): the player drives the city's own vehicles, garbage is collected, residents ride bicycles and e-scooters (`ROAD-153`), rain and new light, forests and lakes with their own plants from a pack beside the game, new menus. The merge's own work: service vehicles are saved (`SAVE-21`), cars keep off the car ahead over a junction's mouth (`TRAFFIC-09`, `TRAFFIC-51`), the agent step (`PERF-51`) and a moving frame (`RENDER-135`) made cheaper; [landing record](simulation.md#landing-record-of-the-vegetation-and-driving-merge-2026-12-27).
- A forest area gives logs `ECON-82` (landed 2026-12-26; [forestry](economy.md#forestry-econ-82)): a log landing's drawn area yields from the standing forest in it, needs a road within 400 m of its forest (the gravel roads a farther one needs are offered with their price and built by the same click), and roads may cross it while nothing else may stand on it. Its stock stands on the lot as stacks of logs, one a truck load ([the log pile](asset_editor.md#the-log-pile)), its trucks load on a [pull-over](entrance_and_exit.md#the-pull-over-of-a-landing-econ-82) beside them, off the driving lane, and a fifth of its forest stands cut in 64 m patches that grow back, with brown slash, strip roads and stumps on their ground. A harvester and a forwarder stand in each area's newest cut ([forest machines](vehicles.md#forest-machines-econ-82)), for show. No landing is in a pack yet. Save format 150.
- A service store may need goods `ECON-81` (landed 2026-12-26; [goods of a service store](economy.md#goods-of-a-service-store-econ-81)): it opens without them, buys them as a factory does, sells no more than its stock covers and uses them for what it sold. The restaurant, the home goods store, the service station and the office have goods; the inspector no longer shows a stock tile for a barber or a pharmacy, which hold none.
- The growth bars show what the city lacks `UI-21` (landed 2026-12-26; [the three bars](demand.md#growth-diagnostics)): homes, also when no residential land is free, as the open jobs of a full city keep asking for them; shops for what residents want to buy; jobs for adults without work. A full bar is a tenth of what the city has. How the city grows is unchanged but for that [need for homes](demand.md#residential).
- Children take places at the city's schools `ECON-78` (landed 2026-12-25; [schools](economy.md#schools-econ-78)): a child of 7 to 17 gets a place at the quickest school on foot with a free one, and the city pays one job for ten pupils. A day at a school with half its staff counts, nine of them give secondary schooling at 18, and who has it asks once for a university, where a student stays a child of its household until 22 and earns higher education in three days. Every pupil and student walks to school and home, leaving by its own pace. The inspectors, an education page and two daily warnings show it. No school asset is in a pack yet. Save format 147.
- The dead take graves `ECON-74` (landed 2026-12-25; [cemeteries](economy.md#cemeteries-econ-74)): a cemetery is a city building with jobs; a death takes a grave for 25 days in the nearest one with room, or counts as buried outside the city. A hearse for each loading bay of the cemetery fetches the body from the home in traffic, at the latest by the end of the next day. The two shipped profiles and the church and large cemetery assets are ready, not yet in a pack. Grave rows appear and go with the burials, each hearse has its own bay and stands parked in it at home, and it has [its own model](vehicles.md#hearses-at-home-econ-74). The inspector shows a cemetery's graves and hearses, the population page where yesterday's dead lie, and a yellow line warns of a day without free graves or with bodies not fetched in time. Save format 146.
- Stores of a sold-out good open without waiting for workers, and jobless adults take a workplace without a worker first `ECON-75`, `ECON-76` (landed 2026-12-25; [the store rule](demand.md#contest-rounds-econ-36), [job choice](economy.md#agents-supply-labor)): in an ageing town firms' open posts exceed the jobless adults for good, so no further grocery opened while shelves were empty, and the farm farthest from the homes had no worker. No save step.
- Jobs of three schooling levels in one workplace `ECON-35` (rounds AE-T1a and AE-T1b, landed 2026-12-25; [job levels](economy.md#job-levels-econ-35)): the job's level decides its pay, a person may hold any job at or below its schooling and moves up when one opens. Families come for the open jobs their adults may hold, and a private workplace is built once adults who may hold its jobs are found for 80 % of them. The shipped workplaces have such jobs since rounds AE-M1 and AE-M2 (landed 2026-12-25): without a school, offices, paper mills and the electronics, components and steel plants stay under 80 % staffed for want of schooled workers; utilities ask a fifth of their jobs for secondary schooling and stay staffed. No save step.
- Families with savings for a week are whole customers `ECON-73` (landed 2026-12-25; [census](economy.md#funding-census-econ-17)): a family whose income does not pay its whole basket counts for all its members when its cash pays the difference for 7 days, so the stores of an ageing town are staffed for what its pensioners buy. No save step.
- People age `ECON-69` (rounds AE-A1 to AE-A3b, landed 2026-12-25; [ages](economy.md#ages-econ-69)): one game day is one year. Children are born and grow up, adults retire at 65, elders die between 70 and 90, and the youngest adult beyond a household's two moves into a basic home of its own once it has a job. Save format 145. The Economy Overview has a Population page, and the inspectors show ages (round AE-V1a). At 30,000 residents single slots got heavier: the worst frame was 8.0 ms at 1x and 22.7 ms at 32x, and is 7.5 and 15.4 ms since `PERF-49` landed the same day ([record](economy.md#landing-of-the-ageing-city-econ-69-econ-73-econ-75-econ-76)).
- No more long pauses from job searches `PERF-47` (2026-12-24, landed with `int-10`; [record](economy.md#landing-of-int-10-perf-47-park-56-tools-75)): route searches from workplaces are kept and spread over slots; at 30,000 residents the worst frame at 1x falls from 13.7 to 5.8 ms (limit 8), at 32x from 19.4 to 12.7 ms (`PERF-48`).
- A building's parking is for the people of that building `PARK-56` (2026-12-24, landed with `int-10`; [the rule](traffic.md#parking-supply-park-01)): a place on a building's lot is taken only for a trip to that building; kerb places and parking lots stay open to all. The doors' lists leave other buildings' places out, so they are 60 % shorter in the 10k city. No save step.
- Quick builds for city runs `TOOLS-75` (2026-12-24, landed with `int-10`; [record](simulation.md#quick-builds-tools-75)): the Cargo profile `quick` is release code in 16 codegen units, a library test build after an edit in 3.9 instead of 15.3 min with every `SIM-02` day equal; the timing tools refuse it; the build slot covers compiling only, a whole suite runs under its own lock, and a build takes its slot before the timing lock.
- The shipped Kuopio has 492.6 ha of peat ground `ECON-51` round PT-6 (landed 2026-12-24; [the rule](terrain.md#6-offline-heightmap--dem-import-is-live)): the topographic database's swamps and paludified ground outside water, joined in the south-west so 60 ha fields fit. No coal. Terrain, lakes and saves are unchanged; an untouched installed copy of the map is replaced, an edited one kept.
- Peat goes by truck and trailer with its own look `ECON-51` (landed 2026-12-24; [as built](vehicles.md#truck-and-trailer-in-its-lane-traffic-50)): `carrier = "bulk_combination"`, the timber train's body, docks, rules and 40 t payload, drawn as a closed peat truck and trailer. No save step.
- Peat fields have a look of their own `ECON-51` round PT-4b (landed 2026-12-24; [the mask and the look](terrain.md#cliffs-coal-pits-retaining-walls)): ditched 20 m strips from the field's longest side, a haul track, an edge ditch and a state a strip and day, painted by the terrain shader; the coal pit mask holds coal only. Peat fields and coal pits hide the plants on them as a farm's field does (round PT-4c). Drawing only, no save step.
- A driver whose family moves goes on to the new home `PARK-54` (landed 2026-12-24; [recovery](traffic.md#recovery-park-02)): a member who drove home while its household moved parked by the old home, went in and stayed there for good, with the car. Anyone indoors with neither home, work nor errand there now goes home. No save step.
- A driver whose parking place is gone no longer stands in the road `PARK-59` (2026-12-26; [recovery](traffic.md#recovery-park-02)): with no free place where it is going it drives home, and with none there either the car leaves the road and the driver walks on. No save step.
- Nobody is left standing by a rezoned building or a full home street `TRAFFIC-63`/`TRAFFIC-64` (2026-12-30; [recovery](traffic.md#recovery-park-02)): whoever is inside a building that rezoning removes walks home, or drives when its car is out with it (`TRAFFIC-66`, 2026-12-31), a driver with no free place at home drives to the kerb by its door and gets out there, a walker left at a junction whose roads are gone takes the nearest sidewalk (`TRAFFIC-68`, 2026-12-31), and the notice of stranded people points to the people. No save step.
- Homes for families that wait for a better one `ECON-52` (rounds U1, U2, landed 2026-12-24; [level changes](demand.md#level-changes)): a family that can pay waits in its home, growth builds a home of the next level for it, poorer families stay and newcomers get basic homes. Save format 144.
- Mills the player places `ECON-66` (landed 2026-12-24; [economy](economy.md#building-bankruptcy)): a private processor on a placed site works, trades, pays and fails as a grown factory; the Industry menu shows its price, its jobs and a note without a truck route to a border.
- Services by home level and by visit `ECON-67`, the peat field and the peat power plant `ECON-51`, components made in the city `ECON-47` (landed 2026-12-24; [catalog](economy.md#shipped-catalog)): data and rules only, no shipped asset uses them yet.
- A truck reaches a recessed front dock of a shop too `PARCEL-87` (landed 2026-12-24; [as built](parcels.md#2138-as-built-a-recessed-front-dock-parcel-93-parcel-87)): the factories' rule, and asphalt from the face to the bay's end, cut round the paths that cross it. No save step.
- A truck reaches a recessed front dock of a factory `PARCEL-93` (landed 2026-12-24; [as built](parcels.md#2138-as-built-a-recessed-front-dock-parcel-93-parcel-87)): the bay stands 5 cm before a loading door behind the front face when the walls leave its 3.5 m clear; the plot, the court and the paving stay. No save step.
- New models of the garbage truck and the ambulance (2026-12-27; [garbage truck](vehicles.md#garbage-truck), [ambulance](vehicles.md#ambulance)): the bundled packs' own, with roof beacons that flash left and right in turn on the vehicles of the traffic too. Models only, no save change.
- [`PARCEL-94`](parcels.md#2139-as-built-lot-lamps-light-the-ground-parcel-94) and [`PARCEL-96`](parcels.md#2140-as-built-the-lot-layers-few-pieces-are-not-split-parcel-96) (landed 2026-12-27, view not timed) add all-night factory and row house lamps. The 30,000 city with pack lamps uses 17,458 of 32,768 lot slots with no refused chunks. Drawing only, no save change.
- Yard props on the lots of zoned shops `PARCEL-92` (landed 2026-12-24; [as built](parcels.md#2137-as-built-lot-props-parcel-92)): lamps, containers, bins and mailboxes stand where the shop recipe's layout leaves room, named by `use` rows of the prop assets; a building's model part may be marked as a yard prop, off the level pad and on the ground. Drawing only, no save step.
- Nobody stays indoors on a car trip `PARK-51`, `PARK-52`, `PARK-53` (landed 2026-12-24; [recovery](traffic.md#recovery-park-02), [road edits](traffic.md#edits-and-towing-park-01-park-05)): a household's move, the loss of its home or a road edit while a member walked out to the car or pulled out left that member indoors for good, with the car and a bay taken. The trip now goes on. The benchmark city's builder no longer puts a carrier that already drives in at home. No save step; the 30k `SIM-02` day is to be recorded again.
- Factory crews that match the buildings `ECON-44` (landed 2026-12-24; [catalog](economy.md#shipped-catalog), [order of jobs](economy.md#agents-supply-labor), [factory opening](demand.md#commercial-and-industrial)): a machinery factory employs 16 and a food factory 24, with goods in proportion. A job that serves households is taken before a factory's, a factory may open with one shift's crew, car places count one shift, and water and wastewater plants staff by the residents they serve. The starter town grows to 323 residents without a bankruptcy in two years. `SAVE_VERSION` 143, older saves refused.
- An adult at work shops on the way home `ECON-38` (landed 2026-12-23; [shopping](economy.md#household-replenishment), [timing](economy.md#landing-of-int-6-econ-38-render-101-park-49-parcel-83-parcel-86)): a restock that would otherwise wait for someone to come home, or for the car, goes to a member whose shift ends within the hour, who leaves at the shift end and goes work, store, home. A member free at home still goes first. In the 10,000 and 30,000 cities 25 and 21 % of the shopping trips now start at work and household-days without stock fall from 404 to 50 and from 396 to 180 over nine days. No save step.
- The drawn train `RENDER-101` (2026-12-23; [as built](vehicles.md#as-built-the-drawn-train-render-101)): the dolly and trailer follow the drawn truck, presentation only, and the logs are hidden on the way back. The bundled pack now has the three timber models.
- A dock for a truck and trailer `PARK-49` (2026-12-23, [proof and rules](traffic.md#a-dock-for-a-truck-and-trailer-park-49-as-built)): a loading bay of class `combination` is proven for the 25 m train and used by it and by every truck; without one it stops at the kerb. No shipped asset has one. No save step.
- A truck and trailer straight through a hall `PARK-50` (2026-12-23, [rule and sums](traffic.md#a-dock-for-a-truck-and-trailer-park-49-as-built)): walls need clear only 3.5 m where the drive runs straight. No shipped lot uses it; the peat power plant's is too narrow.
- Gas station forecourt `PARCEL-83` (2026-12-23; [rule](parcels.md#214-shops-and-industry), [as built](parcels.md#as-built-the-forecourt-parcel-83)): a shop whose model has a car passage along the street is laid with two gates, one asphalt forecourt under its canopy and parking places at the pump islands; no shipped shop has one, every other plot is unchanged, no save format change.
- A restock costs at most the household's budget `ECON-46` (2026-12-23; [shopping](economy.md#household-replenishment)): a household that can pay for a partial basket is no longer refused by a rounding. Landed with the two entries below, level with `dev` in speed ([timing](economy.md#landing-of-int-5-econ-46-park-47-traffic-50-tools-72)); no save step.
- Truck and trailer in its lane `TRAFFIC-50` (2026-12-23; [rule and limits](vehicles.md#truck-and-trailer-in-its-lane-traffic-50)): a 25 m carrier class whose tail holds the vehicles behind it across a lane end. No shipped resource uses it, and a city without one is unchanged. No save step.
- The driver who brought the car takes it back `PARK-47` (2026-12-23; [itinerary](traffic.md#the-itinerary-park-02)): a driver holding the household car that stands by the door they leave from goes by car whenever a car trip can be quoted, so a way home that is short on foot but long by road no longer leaves the car at work or at a shop. No save step.
- Shops open with stock `ECON-43`, a household decides again at the door when its car is out `ECON-50`, and six new car models (2026-12-23, branch `int-4`; [opening stock](economy.md), [shopping](economy.md#household-replenishment), [cars](vehicles.md#a-look-with-few-cars-is-not-split-render-99), [timing](economy.md#landing-of-int-4-econ-43-econ-49-econ-50-build-09)): a new grocery opens with three days of stock and a kiosk with four, so households out of stock fall from 8.9 to 0.7 % in the 10,000 city; a household waiting for its car keeps waiting while it has supplies and no store sells. With the two entries below it landed together: no save step, all 56 recorded days recorded again. The new cars share their textures (`RENDER-98`) and parked cars of a rare look are no longer split into single batches (`RENDER-99`); they cost 0.6 ms a frame on the 30,000 city's still view. Level L at 30k: 32x mean frame -15 %, 1x -11 %; the 8 ms acceptance at 32x still fails (`PERF-38`). Three Godot tests that failed at random are fixed (`ROAD-133`, `UI-17`, `TERRAIN-53`). Gate passed except `vegetation_appearance_test` (`VEG-43`).
- Contest stores fill half their volume `ECON-49` (2026-12-23; [contest rounds](demand.md#contest-rounds-econ-36)): a far district gets its own pharmacy or barber only once it fills half of one, as it already did for a grocery; until then the farther one serves it. The prepared cities' 40 funded pharmacies at 10,000 residents are explained and stay.
- An upgraded building keeps its place, waits for the cars on its lot and lets walkers walk on `BUILD-09` (2026-12-22; [output contract, path 4](parcels.md#212-the-output-contract), [level changes](demand.md#level-changes), [edits and towing](traffic.md#edits-and-towing-park-01-park-05)): a wider level stands round the middle of the old rectangle, moved only as far as its parcel asks, instead of growing to one side from the old corner. The change waits while a car stands in, is booked into or leaves a place of the lot, or a truck holds a dock; a walker whose door moves walks to the new way instead of jumping. Open: drop-off cars, and cars at the kerb where the new drive opens. No save step.
- Shops open in far districts `ECON-36`, shoppers wait for the household car `ECON-37`, an income test for home levels `ECON-40`, and delivery vans (2026-12-22, branch `int-econ3`, accepted by the user; [contest rounds](demand.md#contest-rounds-econ-36), [shopping](economy.md#household-replenishment), [income test](economy.md#income-test-for-a-home-level-econ-40), [vans](vehicles.md), [timing](economy.md#landing-of-int-econ3-econ-36-econ-37-econ-40)): a store lot refused for customers may win them from a farther store when it also earns a worker's wage; a household with a car waits for it when that beats walking; a home level needs recurring income, not only savings; a shipment of at most 1,200 kg goes by a 6 m van. The census budget counts the unemployment benefit (`ECON-25`, in progress). `SAVE_VERSION` 142, older saves refused. Gate passed except `vegetation_appearance_test` (`VEG-43`), its main Godot chain run apart from the Rust stage (`TERRAIN-53`); level L at 30k 32x narrowly missed (mean +2.3 %) with the worst frames level, 1x level, accepted by the user (`PERF-44`). Next: `ECON-50`, `ECON-43`, `ECON-44`, `BUILD-09` and `PARCEL-83`.
- Shops claim customers by travel time `ECON-22`, the steel and electronics chains (`ECON-35` chains 1 and 2) and business services `ECON-41` (2026-12-22, branch `int-econ2`, accepted by the user; [claims](economy.md#funding-census-econ-17), [shopping](economy.md#household-replenishment), [services](economy.md#business-services-econ-41), [timing](economy.md#landing-of-int-econ2-econ-22-econ-41)): stores claim households in rounds of rising distance with no distance limit, a household keeps its store and shops there first, else at the quickest stocked store; no claimed supplies beyond a 10 minute walk at 10k (`dev` 14.7 %) and 0.03 % at 30k (51.6 %). Steel and electronics are made in the city by profiles that no shipped building uses yet; offices can sell to businesses, no shipped profile buys yet. `SAVE_VERSION` 141, older saves refused. Gate passed except `vegetation_appearance_test` (`VEG-43`); level L narrowly missed at 30k 32x (mean +2.5 %) and better at 1x (mean -19 %, every frame under 8 ms), accepted by the user (`PERF-43`). Next: `ECON-25`, `ECON-36`, `ECON-37` and `ECON-40`.
- Workplace education tier `ECON-35` and one industrial land use `PARCEL-82` (2026-12-21, rounds L0 and IND-1, branch `int-econ1`; [tier](economy.md#job-levels-econ-35), [land uses](parcels.md)): every economy profile may require a schooling tier (all `none`, job search filters by it, no product moved, digest 56 days the same); industrial medium and high are removed (ids 8 and 9 retired), `SAVE_VERSION` 139, older saves refused. Landed with the gate passing except `vegetation_appearance_test` (`VEG-43`, a stale impostor bake under a fresh Godot 4.8 import, not caused by the branch) and level L timing level (`PERF-07` 30k at 1x and 32x level with `dev`, both sides missing the known 8 ms acceptance; K22 commit 8.36 against 8.15 ms; the economy contract's work counts equal, `job_search_keys` included). First layers of the economy diversification track (economy first, aging and education later); `ECON-22` (store claims without a distance limit) is being built, `ECON-25`, `ECON-36`, `ECON-37`, `ECON-38` follow.
- A water scooter and swimming, `TRAFFIC-55` (2026-12-27, for review; [record](vehicles.md#water-scooter)): it planes, slides and hops over the waves, its wake crosses the lake as simulated waves, and whoever falls off or walks in swims.
- Ridge, the second hand-authored map, `TERRAIN-106` (2026-12-27; [record](terrain.md#starting-roads-starting-plants-and-the-lakeside-map-terrain-106)): a 4,096 m map with a wooded ridge that hooks round a long bay, islands, three beaches and one Country Road from the west edge to the north, written by `tools/author_ridge_world.py`.
- Lakeside, the first hand-authored map, and starting roads, `TERRAIN-106` (2026-12-23, branch `feat/authored-map`, for review; [record](terrain.md#starting-roads-starting-plants-and-the-lakeside-map-terrain-106)): a 2,048 m map with a lake, a sandy beach, a river, forested hills and a granite knoll, written by `tools/author_lake_world.py`. World format 8 stores roads that a new game lays and joins to the outside; older world files load, and the save format is unchanged.
- One yard hedge, `VEG-50` (2026-12-22, branch `feat/one-hedge`, for review; [record](terrain.md#the-clipped-hedge--veg-50)): the low, medium and tall hedges are one broad clipped currant hedge, 1.2 to 2.1 m tall from plot to plot, with leaves and shoots that break its outline, three levels by distance, rounded ends and a distant run of the same shape and colour. Saves and packs that name the old three load and draw it.
- Light calibration against the Kuopio reference views (2026-12-17, branch `feat/light-calibration`, for review; [record](terrain.md)): the clear day sky follows the reference views (`RENDER-01`); foliage takes one chroma and warmth step, conifers olive and birches fresh (`RENDER-87`); new worlds park dry heath and esker as mesic forest (`VEG-53`); the far forest floor takes the floor plants' ambient and Lambert facing, so it meets the near 3D floor at night as at noon, and meadows and lawns keep the trees' night instead of glowing grey-white (`RENDER-88`). The overnight list `VEG-51`: no grass in a forest whose crown cover is still loading, reeds in a belt along the bank, the road preview's hue over the floor plants, shore islands and forest rims in their own colour, grey rock heath and rocky floor (vegetation pack branch `heath/grey-sand`), and a spruce-led mesic forest on surveyed worlds.
- Shared forest floor field, `VEG-52` (2026-12-18, branch `feat/light-calibration`, for review; [record](terrain.md)): the patch land cover carries the floor's stand mean and open-canopy share beside the crown cover, so the terrain and the grass read one fetch of the same numbers in place of their own 9 + 9 taps, and the 3D floor reads the same field by the same rule, so the plants, the floor colour and the grass's gap end at one edge. The review's fixes: the field is RGBA8 as uploaded and budgeted, a biome stroke rebuilds only the floor chunks it reached, and the brush no longer copies the biome map each stamp.
- Grass pass 3, `VEG-48` (2026-12-20, for review). A sparse outer layer extends meadow and lawn visibility. [Grass and verge changes](terrain.md#ground-looks-the-re-scope-veg-66).
- Lakeshore plants, `VEG-47` slice 7 (2026-12-22, branch `feat/shoreline`, for review; [record](terrain.md#ground-looks-the-re-scope-veg-66)): the bank's domed bushes and flat pads are replaced by sedge, willow, bog myrtle, meadowsweet and loosestrife built from separate blades and leaves, matching the water sedge, the shore changes character every 40 m or so, and its edge breaks up into the meadow.
- Shore and boulders, `VEG-47` slice 6 and `VEG-48` (2026-12-18, branch `feat/light-calibration`, for review; [record](terrain.md#ground-looks-the-re-scope-veg-66)): the lake bed and grass stop at the drawn waterline (no black ring or bare band round lakes); authored meadow keeps its class on a low bank; rocks bed on the lowest ground under their footprint, and the rock rate is per area, independent of the forest density dial.
- Exposed granite, first slices, `VEG-48` (2026-12-19, branch `feat/light-calibration`, for review; [record](terrain.md#ground-looks-the-re-scope-veg-66)): rock is ground from a derived exposure field, not the rocky class's lichen carpet; rocky forest no longer draws as one pale blob from the air, and rocky banks and points show grey stone. The granite is a flat colour until its material lands.
- Quick fixes after the second review (2026-12-18, branch `feat/light-calibration`, for review): the floor edge's repeating wave marks are gone (non-periodic wander, `VEG-52`); the rock placement ghost stands where the rock lands (`VEG-48`); lilies grow right behind the reed belt, 7x as many (`VEG-47`).
- Yard hedge models, `VEG-50` (2026-12-17, branch `feat/hedge-variants`, for review; [record](terrain.md#authored-trees-silhouette-shadows-yard-plants-and-rocks-2026-09-27)): each hedge module draws one of its kind's three models, picked from its position, so a row no longer repeats every metre, and the distant hedge boxes take the darker colour of the vegetation pack's rebuilt hedges.
- Shore lilies and wind, `VEG-47` (2026-12-16, branch `feat/shore-wind`, for review; [record](terrain.md#ground-looks-the-re-scope-veg-66)): lily pads float 2.5 cm over the water as drawn at the full, reduced and impostor levels (a fifth lie just under it), and the lakeshore's reeds, sedge, meadowsweet, gale and willow bend in the wind as the grass does, base still and tips moving.
- Reed-bed field, `VEG-47` slice 4 (2026-12-16, branch `feat/reed-beds`; [record](terrain.md#ground-looks-the-re-scope-veg-66)): a reed and a lily density on every water sample, derived in Rust from a fetch exposure, a littoral depth and the distance from shore, so beds 50-150 m wide fill sheltered bays and keep off exposed points; built in 512 m blocks on read, rebuilt only within 512 m of a water edit, read through `get_water_plant_grid` and drawn by `metrum-game biomes --layer plants`. Slice 5 draws it: the floor's reeds and lilies stand by the field with reed clumps of their own, far impostors carry the beds to 270 m, and past that the water takes their colour, a mottled yellow-green broken into ragged stands and channels, so the bays show their beds from altitude.
- Ground looks adopted (2026-12-16, branch `feat/vegetation-pack`): the road verge grows with the road, `1 m + 0.35 x` the carriageway held to `1.5`-`6 m` (`VEG-66`); each floor set has one far colour, the duff, patch and terrain tables checked equal by the drape test (`VEG-46`); shadows keep a share of the sky fill, lit ground at noon unchanged (`RENDER-86`, [record](terrain.md#shadow-fill--render-86)).
- Ground looks re-scoped, `VEG-66` (2026-12-15, branch `feat/vegetation-pack`, planned; [re-scope](terrain.md#ground-looks-the-re-scope-veg-66)): the biome map keeps its twelve classes as data, and the renderer will draw four looks from them: grass by default (towns, fields, verges), forest floor, rock heath and shore. Work goes in that order of payoff: the forest floor against the birch concept (`VEG-46`), shores with water plants (`VEG-47`), rocks (`VEG-48`), rock heath (`VEG-49`).
- Forest floor detail by distance, `VEG-64` (2026-12-14, branch `feat/vegetation-pack`; [record](terrain.md#forest-floor-detail-by-distance--veg-64)): each floor plant switches from its full to its reduced model at its own distance (12 m for the low cover, 36 m for rocks and logs), plant by plant, in 24 m chunks; past 24 m a plant draws a baked impostor (one quad; the vegetation repository bakes 61 floor models). An eye-level forest view went from about 28 M triangles and 52 ms a frame to 7 M and 20 ms in stills. Past 40 m the floor draws as baked 3 m patches out to 270 m over a ground textured from the same tiles, where it had been flat colour past 88 m.
- Vegetation packs, `VEG-54` round 1 (2026-12-14, branch `feat/vegetation-pack`, for review; [record](terrain.md#vegetation-packs--veg-54)): the trees, yard plants, rocks, forest floor and tree impostors, with the tools that make them, moved out of this repository into a vegetation repository that builds the `vegetation-high` pack. The game reads a pack's `vegetation.toml` in Rust and loads its files at run time (`vegetation_pack.gd`): `METRUM_VEGETATION_PACK`, else the installed pack of Graphics → Vegetation; without one the plants are placed but not drawn. The impostors are re-baked from the run-time meshes (the importer had compressed the vertices). The share archive carries a vegetation pack whole. Not yet: the standard quality and the pinned release packs, so this must not reach `main` before them.
- Trees by biome, `VEG-03` slice 1 (2026-12-13, branch `feat/biome-map`, for review; [table](terrain.md#trees-by-biome-veg-03)): the generator's rates, species (pine, spruce, birch, aspen) and stem height follow the biome map; a surveyed world (the shipped Kuopio) takes its forest edges from the map, fields and open mires open, a world without biome data keeps the stand field; blank worlds grow the same plants bitwise. The northern term is still open.
- A biome map, `VEG-53` slice 1 (2026-12-13, branch `feat/biome-map`, for review; [record](terrain.md#7-biome-map-veg-53)): every terrain sample carries a Finnish site type (12 classes: mesic, herb-rich, dry heath and rocky forest, spruce, pine and open mire, lakeshore, meadow, esker, clearcut, water). World definitions (format 7) store an authored layer from open data (Forest Centre stands, Topographic Database terrain classes, GTK eskers; `tools/import_biome_map.py`); a world's creation resolves every sample (water, a 16 m shore band, the authored class, slope and relief rules for the gaps) and the save stores the result (format 135: older saves are refused). O(1) `biome_at` / `class_at` and a patch sampler for ground cover; terrain debug view `biome` (15); `metrum-game biomes WORLD --png` draws the map as a new game resolves it. The shipped Kuopio carries the layer (OMT stands mesic, groves herb-rich). Formats 135 and 7 need renumbering if `dev` raises either first. A biome brush paints the classes (the Terrain palette's Land type, the world editor's Land Types; undo, the biome view while painting, the trees regrow; [painting](terrain.md#painting-the-biome-map)). The 3D forest floor on it fades out by distance (`74-88 m`) instead of ending at a ring, follows the drawn terrain triangles, and grows dry heath and rocky floor under any crown cover.
- Release builds in one codegen unit, `CODE-39` (2026-12-05, branch `codegen-1205`, for review; [record](simulation.md#release-codegen-units-code-39)): `codegen-units = 1` in `[profile.release]`, so unrelated or test-only code no longer moves a hot loop's inlining (`TERRAIN-90`'s test-only commit: graded `GL0` +13.3% at 16 units, level at one); runtime level or 1-4% faster, products bitwise equal; release builds after an edit take about 4x longer (the timing binary 15.4 instead of 3.8 min), debug and test builds unchanged.
- Trip arrivals as events, `PERF-40` (2026-12-03, branch `perf-40`, for review; [record](economy.md#trip-arrivals-perf-40)): shopper, freight, visit and arrival checks run when the agent's step ends its leg instead of polling every one to eight minutes, so a trip costs two to three check events at any city size (35k a 30k day, about 1.1 million before); trips settle up to eight minutes sooner and `SIM-02` was recorded again; the 30k city's worst frames remain the commercial planning slot's (`PERF-38`).
- Benchmark cities keyed by the recorded behaviour, `PERF-41` (2026-12-03, branch `perf-41`, for review; [record](simulation.md#timing-levels-and-the-session-runner-perf-19)): the economy snapshot key also hashes the recorded `SIM-02` days, so recording them gives a change its own cities; the timing runner asks each binary for its key, prepares a shared key on the control first and refuses a branch generation under it; every snapshot names its generating binary; the contract notes the CCH counts' run-to-run spread instead of calling them deterministic.
- Facing streets split their land in every paint order, `ZONE-27`, with the stock's LOD0 bounds on (`SAVE-19`) and `PARK-44` (2026-12-03, branch `zone-27`, for review; [rule](archive/zoning_cells_2026-12-17.md#paint-a-present-road-generates-pins-nothing-zone-27), [city change](simulation.md#the-city-change-of-zone-27-and-the-stocks-lod0-bounds)): paint pins a retained strip only where no present road generates it, so each side of a band keeps its rows to the middle and painting never changes unpainted cells; the benchmark cities moved once (10k 3,346 to 3,619 buildings, employment 49 % to 78 %), `SIM-02` and the envelope recorded again, the K22 30k continuation passes on the bounded stock; a truck pulling into its dock whose plan a road edit dropped now ends in its bay (`PARK-44`); the edit paths time level, the frame rows read the larger city; filed `PARK-45`, `ZONE-30` and `PERF-42`.
- House upgrades one a game minute, `PERF-38` round 2 (2026-12-03, branch `perf-38-r2`, accepted by the user; [record](simulation.md#perf-38-round-2-house-upgrades-one-a-game-minute-2026-12-03)): the `level changes` queue applies one change a minute at the minute's slot 8 from minute 4 (more than 56 an hour carry into the next hour) instead of an hour's batch in one slot, and repairs the entrance cache and zone index for the changed building alone; the 30k city's level-change frames read at most 7.9 ms at 32x (16.9 before) and 5.9 ms at 1x (14.0); `SIM-02` recorded again (upgrades land a minute apart); the 1x p99.9 rise (4.21 to 4.88 ms) accepted, the `PERF-17` exception unchanged, the yards' and parking publication's retention a later round.
- Road edits leave the zoning cells a load generates, `ZONE-29` and `ZONE-28` (2026-12-03, branch `zone-29`, rounds A and B, for review; [record](archive/zoning_cells_2026-12-17.md#inherited-paint-generates-again-zone-28-zone-29)): a road edit's lot plan generated its region while the paint it releases stood erased, then handed the paint back, so the cells that paint pins kept their unpainted generation and could take lots a load's generation does not (a save after a road split grew other buildings than the running game). The plan now holds the released cells for frame pinning, regenerates only around cells whose paint does not stay in place, and no longer lets a pending dirty envelope's stale cells displace candidates. Cost: a land-taking edit's lot plan 9-20 ms dearer (round A: 21-27), flat with the city; the commit locality benchmark runs every section again (`TOOLS-58`).
- A load keeps a vehicle waiting at its mouth to join its lane without a hold, `SAVE-19` (2026-12-03, branch `save-19`, for review; [record](simulation.md#save-bytes-road-68-k16)): the load sent such trucks into their destinations, so the K22 30k city on the bounded stock parted after a load; with the fix its continuation holds. The stock's LOD0 bounds stay off until the user turns them on.
- The straight-path pin `car_routes = "direct"` removed, `PARK-43` (2026-12-03, branch `park-43`, for review; [record](traffic.md#drive-line-routes-park-24-as-built)): its key, the placed lot's and the editor's straight-only branches and the export round trip are gone, every car place routed along the drive lines when its straight path fails; a manifest still naming the key is refused as an unknown field.
- Commercial planning on free lots, `PERF-38` round 3 (2026-12-03, branch `perf-38-r3`, for review; [record](simulation.md#perf-38-round-3-commercial-planning-on-free-lots-and-the-first-setup-after-loading)): free lots' proposed doors and freight access are kept between hourly plans under the site-row revisions, and loading warms them and the site feasibility cache; no outcome change. On the 30k city the commercial planning slot falls from 5.6-6.0 to 1.8-2.0 ms and the first setup after a load from 9.5 to 2.1 ms; the minute-4 house upgrades remain (round 2).
- The census's route tables and pass plan, `PERF-38` round 1 (2026-12-03, branch `perf-38-r1`, for review; [record](simulation.md#perf-38-round-1-the-censuss-route-tables-and-pass-plan)): the freight route cache's pair tables grow with the routes priced, capped, and a repeated census pass is planned from the census's own first pass; no outcome change. On the 30k city the census falls from 2.9 s to 0.48 s a game day and leads no frame over 8 ms; house upgrades and commercial planning remain (rounds 2 and 3).
- The Kenney test pack deleted, `TOOLS-57` done (2026-12-03): after TP1-TP3 every test, the starter town and the benchmark cities use the frozen Kuopio pack `kuopio-test`; the Kenney pack, its `city_packs.txt` line and its `CREDITS.md` line are gone.
- The starter town and the tests on the frozen test pack, `TOOLS-57` round TP2 (2026-12-02, landed; [record](agent_tools.md#round-tp2-the-tests-and-the-starter-town)): the growth scenario's town registers the frozen Kuopio assets but the kiosk, painted six rows deep with a medium-density rowhouse half street, and grows a grocery, a pharmacy, factories and rowhouses; the scenario, unit, editor, walk-plan and five Godot tests read the frozen pack. The two-year growth acceptance first failed its `DEM-02-C` bound (`DEM-03`, done on the same branch, for review: the proposing pass counted a home's families by parcel id and the queue drew them again by spawn id, so the town overbuilt; a demand home now keeps its parcel id as its applicant seed from proposal to placement, and the town ends at 62 households with 7 vacant places against a bound of 13, all four growth tests passing with the bound unchanged); `ZONE-28` (a save after a road split re-lots otherwise than the running game) was found on an interim town.
- A saved building whose asset changed its lot is cleared, `BUILD-08` (2026-12-02, branch `build-08`, for review; [lots](buildings.md#lots-and-site-layout)): when an asset keeps its id but its lot's width or depth in cells changes (the Kuopio coal mine and power plant in `BUILD-07` A3, the pharmacy and grocery in A2), a saved building of the old lot takes the missing-asset path: it loads broken, its daily cleanup clears it and its lot is free for the current candidates. One O(1) comparison per building at load and at the daily check; no save version change.
- Two save defects a Kuopio-stock town reaches, `SAVE-16` and `SAVE-17` (`TOOLS-57` TP2 step 0, 2026-12-02, landed; [record](simulation.md#save-bytes-road-68-k16)): a save taken after a player's edit removed buildings inside a planning setup's half minute no longer fails to load ("malformed saved planning setup"), and a city with docks saves the same bytes after a load (the settled save clears dock holders whose trucks have left, which only the loaded game's first publication cleared before). Both reproduced on dev with a copy of the live Kuopio pack; each has a test on a Kenney town that fails on dev. `SIM-02` 56 of 56 day fingerprints equal to the record. Found beside them: `SAVE-18` (a retired dock row after its truck left; open, options for the user).
- The benchmark cities on the frozen Kuopio stock, `TOOLS-57` round TP3 (2026-12-02, landed; [record](simulation.md#frozen-stock-cities-tools-57-tp3)): `PopulatedCity` registers the named city stock (`godot/tests/city_stock.txt`) on district bands as deep as their lots, the 10k and 30k tiers housed with docks, setback yards and kiosks; `SIM-02` envelope and fingerprints recorded again; the level-L bridge makes this city the timing baseline (the user) and records its `PERF-07` misses as `PERF-38`; `PARK-07` closed; found `ZONE-27`, `ZONE-29`, `SAVE-19`. The Kenney pack's deletion follows TP2.
- A frozen Kuopio test pack, `TOOLS-57` round TP1 (2026-12-02, landed; [record](agent_tools.md#frozen-test-pack-tools-57)): 16 live Kuopio assets frozen as pack `kuopio-test` in `godot/tests/mods/` (models in LFS, about 59 MiB unique) by `tools/game.py packs freeze`, with a bounds file and a digest test; the hillside tests and `metrum-game`'s `test` packs read it and the hillside mirrors and `packs mirror` are gone; the cities register the packs named in `godot/tests/city_packs.txt` (Kenney still, `SIM-02` equal); no test pack is seeded into a development profile; the rendered tools take the checkout's city packs, not the player's
- Kuopio coal mine and power plant parking off the street, `BUILD-07` round A3 (2026-12-02, branch `build-07-a3`, for review; [record](buildings.md#setback-parking-build-07)): both one cell deeper under their plain ids, `front: clear`; the coal mine's places in front of its office off the exit drive, the power plant's inside its walls by the truck gate with a staff opening beside the office; steepest streets 5 % and 8 % (4 % and flat before); a saved building of the old lot takes the new layout centred on it (`BUILD-08`, open).
- Kuopio ids without `_setback`, `BUILD-07` round A2 (2026-12-02, branch `build-07-ids`, for review; [record](buildings.md#setback-parking-build-07)): the six setback versions whose shipped designs are gone take the plain ids (`grocery_store_1`, `pharmacy_1`, both factories, both rowhouses); files byte-identical apart from the id line, the owner's uncommitted rowhouse edits kept; older saves' buildings of those ids are cleared by the missing-asset path; the hillside fixture mirrors renamed (`packs mirror --rename`).
- Kuopio parking off the street, `BUILD-07` round A1 (2026-12-02, branch `build-07`, for review; [record](buildings.md#setback-parking-build-07)): the houses', barber's and salon's places stand inside their lots behind a marked setback drive, the pharmacy and grocery move to setback versions one cell deeper, the two shipped factories are removed, and twelve new 2 x 2 houses park one car beside a house turned to face it (Kuopio pack 0.3.0); the houses build to 14 % streets instead of 25 % (a longer drive would keep them, for the user's choice). Tools: `metrum-asset part` and `asset-set`, `tools/game.py compare place`, the ways table, `packs mirror`.
- A truck's exit turn no longer flips at its lane, `PARK-41` (2026-12-02, branch `park-41`, for review): a truck turning out left across the near lane, from a yard or a kerb stop, was drawn on the right-hand gate arc from its lane point on, its trip no longer knowing its building; its trip row now keeps the side it joined from, and the drawn turn reads it (drawn pose only, `SIM-02` unchanged). `metrum-game` gains `truck`, `commuter` and `drive` operations that follow a vehicle's drawn pose through its joins ([record](entrance_and_exit.md#the-side-a-truck-joined-from-park-41)); a same-side kerb exit's pop is `PARK-42`.
- A game command-line tool for agents, `TOOLS-54` round G1 (2026-12-02, landed on dev 2026-12-02): `metrum-game` builds street scenes and saves from a JSON spec, sweeps an asset over street grades, answers questions about a save (buildings, every free lot's verdicts, walked ways, tile digests), gives camera views and runs product files for comparisons across builds, through the hillside fixture's builders (moved out of the tests, bitwise) and the game's own code, no Godot. It reproduces rounds L1 and L3's probe figures and found `SAVE-15` ([agent tools](agent_tools.md)). Round G2 (2026-12-02, not landed): `tools/game.py stills` takes stills, sheets and pixel counts through the game without per-round capture scripts (one Godot launch per build) and `editor validate|export` runs the real asset editor headless on a pack copy; it reverted G1's single-root change to `glb_bounds`, which the real editor's import disproved, and found `TOOLS-56`.
- Asset tool additions, `TOOLS-53` (2026-12-02, branch `tools-53`, for review): `tools/game.py editor thumbnail` gives a copied asset its own thumbnail through the real editor's capture (rendered headless, written into a pack copy), and `metrum-asset route BAY propose` proposes a rejected parking spot's own route with every bend under 30°, proven by the lot check (round L2's bay 1 solved); `game.py` gained `chain stop`, `worktree rebase` and the round from the current folder ([agent tools](agent_tools.md)).
- `TOOLS-54` round G4 (2026-12-02, branch `tools-54-g4`): `metrum-game` stages scenes (benchmark cities, hours run, walkers set on door legs and yard walks, cars parked) and answers agents, trips and the `SIM-02` day record (equal to the envelope's fingerprints); the PW2 and PW3 still fixtures became specs; the simulation's stdout prints moved to debug channels; `metrum-asset pack-version` and `plan --solids`, and `game.py` gained dev's recorded SIM-02 fingerprints, a two-pack asset check and `locks` ([agent tools](agent_tools.md)).
- Walkers' paved ways, `PARK-40` round W1 (2026-12-01, branch `park-40-w1`, for review): each asset's walk plan (its paving less its parts, a door link along the entrance's forward, a visibility graph solved in whole millimetres) is derived in Rust and shown in `metrum-asset check`/`plan` and the asset editor's Foot ways switch, with a non-blocking warning for an entrance without a paved way ([entrance and exit](entrance_and_exit.md#walk-plan-park-40)). Round W2 (2026-12-01, branch `park-40-w2`, for review): the game's walkers follow it between door and kerb; a building with a way takes its kerb point and station from where the way meets the street, keeps the way beside its entrance (derived, never saved) and prices the leg as walked; buildings without one keep today's entrance ([record](entrance_and_exit.md#walkers-follow-the-way-round-w2)). A follow-up gives the setback food factory a concrete walk from its door to the yard. Round W3 (2026-12-02, branch `park-40-w3`, for review): walkers between a building's own parking place and its door cross the yard on the paving (the place's stop way, derived, never saved) with no street walk, after `PullIn` and before `PullOut`, priced as walked; places without one walk as before ([record](entrance_and_exit.md#walkers-from-parked-cars-cross-the-yard-round-w3)).
- Walls from the model's footprint, `BUILD-06` round F1 (2026-12-02, landed on dev 2026-12-02): a mesh part may state its walls as `footprint` rings (the model sidecar's outer wall plus free solids), which the walk plan and the lot check read in the game, the editor and `metrum-asset` instead of the part's box; the door link takes paving up to 0.5 m past the box (D2); plants, hedges, kerbs, the road rule and the pad keep the box. Round F2 (2026-12-02, landed on dev 2026-12-02; the pack edits in folders holding the user's uncommitted work are left uncommitted for review) puts footprints and free-solid rings on the Kuopio pack's 24 assets and removes the five workaround passages: the grocery and both `house_4` kinds get paved ways, the setback machinery factory's way rounds its wall; placement and every unchanged way equal ([walls](buildings.md#walls-build-06)). Round F3 (2026-12-02, branch `build-06-f3`, for review; chosen from stills): yard plants and hedges follow the footprint, keeping 3 m off the outer wall inside the box so nothing grows under a canopy, on a porch or on steps, and kerbs run to the wall; the editor's yard preview follows; the rowhouses' sealed rear yards became solid rings in the pack; `metrum-asset footprint PART mesh` proposes a ring from a model alone ([walls](buildings.md#walls-build-06)).
- An asset command-line tool, `TOOLS-52` (2026-12-01, branch `tools-52`, for review): `metrum-asset` checks, edits and draws an asset's files without Godot, with the editor's own Rust: `check` lists Validate & export's entries (one function the editor's Validate now calls too), the editor's operations write the manifest through its export, and `plan` draws the lot, pad, paving, setback ramps, access points, routes and failures; on a copy of the Kuopio pack and 10 failing cases it agrees with the editor word for word. `PARK-39` was a test helper's, not the editor's ([as built](asset_editor.md#asset-command-line-tool-tools-52)).
- Saves load only at the current format, `SAVE-14` round S1 (2026-11-30, branch `save-14`, for review): the loader no longer reads 16 older formats; a save of another format is refused with its format and the game's named, and every format change breaks older saves with no migration until the game has players. Format 134 unchanged; the Kuopio reference save re-saved at 134 ([release.md](release.md#versions)).
- Drives ramp from the sidewalk to the house, `TERRAIN-78` (landed 2026-11-30): in front of each building's level pad, the 2 m front strip (lawn and paving alike, and a corner asset's side-street strip) is a straight ramp from the pad's edge to the road's edge instead of graded ground, so drives on cross-sloped and climbing streets no longer dip into a trench or rise in a ridge (up to 0.5 m on a 10 % cross slope before). Derived, never saved; resolved on placement, road edits, previews and load. Round R3: street-level stills beside the build before the ramp, gates, `SIM-02`; level L passes acceptance, the snapshot component +3.8 to +4.6 % over its tolerance against the build before the ramp. Round R4 (analysis F5): the graded queries' first pass gathers only the sites it can read; the snapshot component now reads 10 % under the build before the ramp at 30k 32x and 15 % at 1x, every bar met; later rounds compare against the new dev ([record](terrain.md#sites-pads-and-paving)).
- A pad meets its roads within 1:2, `TERRAIN-82` (2026-11-30, branch `terrain-82`): placement refuses a level pad that cannot meet every road edge within 64 m within 1:2, so a wide paved front centres on a climbing street or is refused (rowhouses, shops and factories to about 4 %, houses and kiosks on any street); a ramp steeper than 1:2 falls back to the bank and wall (old saves); the 0.35 m second-driveway threshold is gone. Hillside fixture with one asset of every kind ([record](terrain.md#sites-pads-and-paving)).
- Neighbouring pads within 1:2 plus a 2 m wall, `TERRAIN-83` round W1 (2026-11-30, branch `terrain-83`): two pads may differ in height by at most half the distance between their outlines plus 2 m; the rule is one more interval in the support solve, so the second pad shifts within what its street allows before it is refused, and touching pads may terrace by 2 m (was 0.10 m); the site cache keeps the neighbour band, so a placement re-solves only lots whose band moved. The wall itself is drawn in W2 ([record](terrain.md#sites-pads-and-paving)).
- The walled pad side drawn with the exact edge, `TERRAIN-83` round W2a (2026-12-01, branch `terrain-83-w2`, the bake and queries; the shader is W2b's): a pad side stepping more than 5 cm below its neighbour's ground marks the lattice points beside it to move onto it, with rows, moved heights and faces; ground queries answer the drawing there. Measured misses at corners and ramp junctions, mostly at `GL1`/`GL2` ([record](terrain.md#sites-pads-and-paving)).
- End vertices and the tile-side rule for walled pad sides, `TERRAIN-83` round W2a2 (2026-12-01, branch `terrain-83-w2`): the lattice cell holding each end of a walled side collapses onto it, and a triangle beside a tile side is kept flat in plan; no terrain above a pad along a walled side at `GL0`-`GL2`, the bank at the wall's top but mid ramp side at `GL1`/`GL2` (U1); a walled corner within two cells of a tile side still misses at `GL2` (U2) ([record](terrain.md#sites-pads-and-paving)).
- The walled pad side drawn and the walls textured, `TERRAIN-83` round W2b (2026-12-01, branch `terrain-83-w2`): the terrain shader moves the marked points onto their walled sides (fragments read paving and masks where they are, normals one-sided there), the grass mask moves alike and keeps grass off the walls, and every graded wall face (road conflict, cut, tunnel and pad walls) samples the `kivijalka_betoni` plinth kit's concrete, world-anchored, with the flat grey as fallback; level F missed through round W2a's near-wall query, which finds every tile's walled sides again after each edit ([record](terrain.md#sites-pads-and-paving)).
- The near-wall query's cost, `TERRAIN-83` round W2c (2026-12-01, branch `terrain-83-w2`): a tile's moved pad points are kept in its query index entry and found again only when a change within its reach replaces it (not read while road or site changes await publication), and an exact ceiling test skips the walled-side tests on level ground; answers unchanged, level F met (30k 32x level, the 1x day's mean -2.9 %, `PERF-07` passes) ([record](terrain.md#sites-pads-and-paving)).
- Walled pad corners within a cell of a tile side, `TERRAIN-84` (2026-12-02, landed): a walled side running along a tile side within a lattice cell of it moves the next lattice pair on instead of leaving its tile-side point, its ends take the cell one step away, and turned pads' corners standing into a tile and sides crossing a tile side at a shallow angle draw exactly too; no terrain above a pad at a tile side on the new 59-case fixture at `GL0`-`GL2` (dev: 135 / 154 / 161 triangles), but in a tile's corner cell (2 triangles at `GL1`/`GL2`, `TERRAIN-86`); level F met ([record](terrain.md#sites-pads-and-paving)).
- Exact tile sides, `TERRAIN-85` (2026-12-02, landed): where a pad wall crosses a tile side, the tile-side points about the crossing move along the side to it, the same world points at every level (`GL3` too), so the tile-side rule's thin vertical triangle across the wall is gone and every shared border stays bitwise shared at equal and mixed levels (proved over every level pair on four fixtures); unreached: two crossings within a coarser cell and a wall through a tile's corner cell (`TERRAIN-86`); met on the fixtures, about one slanted crossing in four on random walls keeps a wedge, and the bank behind a wall shows a larger bare patch (`TERRAIN-87`) ([record](terrain.md#sites-pads-and-paving)).
- Walled-pad leftovers within the design, `TERRAIN-87` (2026-12-02, landed): the analysis' random walls near tile lines kept as a test with the bank at tile sides measured; shallow off-lattice crossings, 45 degree lots, turned corners' buried tips and the bank where the exact tile sides fan their points now drawn exactly, so the bars' families are clean at `GL0`-`GL2` but one `GL2` case; the bare patch on the bank is the grass mask's (`TERRAIN-88`) ([record](terrain.md#sites-pads-and-paving)).
- Bridge decks keep the ground under them, `TERRAIN-90` (2026-12-05, branch `terrain-90`, for review): a deck's outer chain bounds the graded ground from above only (`h + k d` beside it, the inside rule under it), so cross-sloped ground no longer reaches a low bridge's deck (the player's save: 0 points above the deck, was 61); high bridges keep their ground; deck-free bakes cost dev's (a bake slowdown traced to the codegen-unit partition and fixed); the bridge segmentation's section-width rule is the user's follow-up call ([record](terrain.md#bridge-decks-bound-the-ground-from-above-terrain-90)).
- Bridges only where they clear 1 m, `ROAD-143` (2026-12-05, branch `road-143`, for review): a graded draft is a bridge only where its whole section clears the ground by 1 m (reaching 1.5 m over at least 8 m, or over water, or above 5 m), between its 1.0 m points; the rest above the ground is held ground on fill, so the reported 194 m low bridge is a ground road ([rule](roads.md#heights-and-automatic-bridges-and-tunnels-round-h)).
- Ramps from a bridge land on a road again, `ROAD-145` (2026-12-05, branch `road-143`, for review, lands with `ROAD-143`): a junction's arm to a straight bridge or tunnel joint keeps all but the joint's reserve (1-3 m, more beside a raised median) and blends over the whole fill, and a bridge whose fill ends at a junction on a road ends where the fill can climb from the junction's mouth within 1:3, about 23 m out at 10 % onto a 19 m road ([rule](roads.md#heights-and-automatic-bridges-and-tunnels-round-h), [fitting](roads.md#junction-layout)).
- The food factory's setback version, `BUILD-05` round L3 (2026-12-01, branch `build-05c`, for review): `food_processing_factory_1_setback` parks its eight cars behind the hall (a passage opens the lawn the model's bounding box covers), keeps its dock and builds on streets to 11 % (shipped: flat only); `metrum-asset` gains a `passage` command ([record](earthworks.md#round-l3-record-2026-12-01-branch-build-05c-for-review)).
- Setback versions in the Kuopio pack, `BUILD-05` round L2 (2026-12-01, branch `build-05b`, for review): `rowhouse_1_setback` and `rowhouse_2_setback` build to 24 and 26 % streets, `machinery_factory_1_setback` to 15 % with its yard redesigned (six reachable bays, the dock); a marked setback surface under 3 m deep is a validation error; made with `metrum-asset`, whose first trial added `--dry-run --check`, docks' whole ways and the setback pair's street-fall limit ([record](earthworks.md#round-l2-record-2026-12-01-branch-build-05b-for-review)).
- Lawn setback drives and walks, `BUILD-05` round L1 (2026-12-01, landed on dev; the user chose the 12 % cap): a site surface marked `setback` stays out of the level pad and lies on an eased ramp of its own to the road (level at both ends over 2 m, 0.75 m shoulders, the lawn grading away beside it); placement holds its steepest grade within the setback cap (12 % recommended) as one more interval, so the pad shifts before the site is refused; shipped designs bitwise; the assets come in L2 ([record](earthworks.md#13-lawn-setbacks-build-05)).
- Streets, pads and lawns meet level, `TERRAIN-77` round E1 (2026-11-29, branch `terrain-77`, for review): a car road that takes its height from the ground lays its carriageway one kerb step (0.12 m) below it, so its kerb line lies at the ground and on flat ground the sidewalk, pads, drives and lawns are level; footpaths stay on the ground and meet the sidewalk level; the road tool reads 0.0 m at an end on such a road. Old saves keep their road heights (format 134) ([record](terrain.md#gameplay-terrain-shaping)).
- Ground meets the road edge, `TERRAIN-79` round E (2026-11-29, branch `terrain-79`, for review): the terrain hidden under a road beside its edge continues the visible ground through the edge, so on level or rising ground the drawn ground meets a street's edge within 0.35 cm at any angle (up to 8.8 cm below before, a wave along skewed streets); falling ground keeps about half its sag. Round G (branch `terrain-79-g`, for review) brings the tile bakes within the user's limits for this rule (`GL0` +7.9 %, other levels at most +3.5 %, products bitwise round E's); the coarse levels' rise over the road top is accepted (the user, analysis F). Round H's rendered proof: plan pinholes 0 on dev and the branch (`TERRAIN-36` fixed: the reference test shares the root world), GPU level on the 30k city and +0.4-0.6 % on Kuopio (two small flags, for review), the skirt's band along a skewed street gone within 64 m and nothing changed beyond. Not landed ([record](terrain.md#gameplay-terrain-shaping)).
- Route cost without steepness, `TRAFFIC-46` round S1 (2026-11-29, branch `traffic-46`, for review): an edge's route cost is its length over its speed limit (walking: over walking pace); the 1 + (5 x slope)^2 penalty above 10 % is gone, since nothing moves slower on a slope. Save format 134; older saves load with their costs recomputed and their workplace quotes dropped. The flat test cities route as before ([record](traffic.md#route-cost-traffic-46)).
- Buildings follow their street, `TERRAIN-75` rounds Y1 and Y2 (2026-11-29, branch `terrain-75`, for review): with the terrain brush's Roads follow on, a house whose street follows the ground is no longer kept, and at release each building on a moved road is re-seated by the placement height rule, house and paved yard as one level piece, with its hedges, paving, parked cars and kerbs on the new ground; undo and redo in the stroke's group; a building with no allowed height keeps it; with Roads follow off the label reads "Building and paved yard kept". No new saved state; no per-frame cost ([record](terrain.md#gameplay-terrain-shaping)).
- `SAVE-13` round SV (2026-11-29, branch `save-13`, for review): a save after a "Roads follow" stroke no longer moves the street's lots or deletes buildings on side-by-side lots at load: the stroke re-expresses each attached parcel's frontage fraction on the road's new profile (undo and redo exact), and older saves re-space the overlapping lots instead of quarantining them; format unchanged ([zoning.md](archive/zoning_cells_2026-12-17.md#profile-moves-keep-the-attachment-exact-save-13)).
- Realistic grass, `VEG-38` round G2 (2026-11-28, branch `grass`, for review): the prototype's A+B+C is the grass, no switch: the ground draws a turf near the camera and a meadow nap to 260-420 m, the blades take the ground's colour and light (cloud shadow included), stand evenly (no clumps, no drop-out) and are cards of thin procedural blades; grain's tints retuned so a field is not more orange; lots keep meadow until `VEG-39` ([record](terrain.md#round-g2-veg-38)).
- Paving edges, `RENDER-83` round K1 (2026-11-28, branch `kerbs`, for review): Rust plans a kerb (asphalt) or a flush stone row (concrete) inside every site surface's outline where it meets bare ground, open at other paving, roads and sidewalks (cut at the roadbed's outer seam at any sidewalk width), walls, Driveways and the entrance walk, with mitred corners and tapered free ends, laid on the graded ground in pieces and published by 512 m chunk through the bay markings' store (now shared, `lot_rows`); an optional `edge` field per surface. Round K2 (2026-11-29, for review; `RENDER-83` done): drawn in the road kerb's granite (one shared shader include), one batch a 512 m chunk to 300 m, following a held terrain stroke off the pads; Site > Surfaces `Edge` (Auto, Kerb, Flush, None) with Rust's rows in the preview; the parking pack's modelled kerbs removed; a site change replans only the lots it can move; level F level ([paving edges](asset_editor.md#paving-edges-render-83)). Fix (2026-11-29, for review): no kerb draws inside out any more (mirrored instance rows made right-handed), and its normals follow tapers and slopes ([fix record](asset_editor.md#fix-record-2026-11-29)).
- Gameplay terrain shaping, the owner's `feat/terrain-shaping` (2026-11-22/24, ported to dev 2026-11-28, branch `terrain-shaping`, for review): Y opens a terrain brush in play with five modes (Raise, Lower, Flatten, Smooth, Ramp) that shapes the ground each frame and paints its reach, cut and fill and protected ground. Only road beds, building pads and work areas are protected; yards and lots can be reshaped, and Flatten on a yard holds the building's floor height. **Roads follow** frees road beds and moves the roads under a stroke with the ground at release, within the grade rule, or undoes the stroke. Each stroke is one undo step with redo, restored from a local terrain rectangle. Grass stands on the graded ground of cuts and fills (`VEG-37`). Fix round TB1 (2026-11-28, for review; `TERRAIN-67`, `TERRAIN-68`): Flatten, Smooth and Ramp level a flat interior with a soft rim (decision D1); release, undo and redo rebuild no entrance; hover never waits for the core and a stroke frame waits once; Roads follow keeps bridges, tunnels and the nodes they meet protected. Landing round TL (2026-11-28, for review): rebased onto dev with the walkways merge; walkways follow with Roads follow and are held to the same 1:3 limit ("A road or path would be steeper than 1:3"); gate, determinism, saves and level L timing recorded. Yards round TB2 (2026-11-28, branch `terrain-74`, for review; `TERRAIN-74` in progress): a stroke reserves only the pad and the street surfaces themselves, so a small lot's yard can be levelled; hedges, parked cars and paving stand on the new ground after release, undo and redo, and the drawn pad keeps its height mid-stroke. Round TB3 (2026-11-28, same branch, for review): the yard, its hedges and plants, its parked cars and bay paint follow the live ground every frame of a held stroke while the pad holds (a live-change texture and a pad bit in the graded texels; one branch on a global without a stroke) ([controls and edit rules](terrain.md#gameplay-terrain-shaping)); TB4 (branch `terrain-74-fix`, for review): TB3's 30k 1x +3% was the compiler's inlining in the graded per-frame queries, not added work; two `#[inline]` attributes bring it level with dev
- Walkways merge, the fork's `feat/walkways` (`ROAD-135` per-side sidewalk widths, `ROAD-136` walkway widths and joints, `ROAD-137` the Zebra tool; rounds W1 to W3, 2026-11-28, branch `walkways-merge`, for review): save format 133 (132 and older load with 1.5 m sidewalks); the built-in types' new sidewalk widths (2-Lane 2.0 m, 4-Lane 3.0 m, D1); no Zebra cut journal (D2); the corner rules keep their 2.0 m cut at every width (D3); the Select tool's crossing boxes are gone (D5). The 30k cities, `SIM-02` fingerprints and the gameplay and Kuopio commit records equal `dev`'s; edit planning stays level to 100,000 remote buildings; level L is level with the control. New rows: `ROAD-138` (a zebra over a freight gate), `ROAD-139` (the mixed-width corner wedge), `CODE-38` (the Zebra ghost's stripes in GDScript) ([merge record](roads.md#walkways-merge-record-2026-11-28)).
- Side-edge warnings in the asset editor, `TOOLS-50` round E1 (2026-11-27, branch `tools-50`, for review): the lot check warns of an ordinary asset's freight Driveway whose kerb cut is within 5 m of a lot side (refused on a corner lot there, `ZONE-23`) and notes one whose road connection is within 13 m (right turns only there, `PARK-37`); neither blocks export, car Driveways and corner assets get none ([asset editor](asset_editor.md#corner-assets-zone-15))
- `PARK-37` crossing a truck length from a junction (2026-11-27, branch `park-37`, for review): lots, docks and freight gates are two-sided from 8 m (one truck length) from a lane end instead of 15 m, so on short blocks trucks turn left into and out of yards (in the user's town 13 of 17 freight gates instead of 9; the grocery's supply round trip 1,060 m to 325 m); a drive-through dock's exit takes the rule at the exit. A simulation change: in the 30k city the newly two-sided car lots add 39 leaving give-ups a day, trip failures and wait cycles 0; timing level F: 1× level, 32× mean +1.5 % on the same city (+4.1 % on its own), for the owner ([as built](entrance_and_exit.md#lanes-to-cross-park-32-as-built), item 1).
- Corner lots and corner assets, `ZONE-15` rounds C1 to C3 (2026-11-26/27, branch `zone-15-c3`, for review): a lot whose side column fronts a second road on the same cell grid is a corner lot; an asset declaring `corner_side` grows only there, its door and Driveways on either street, set in the asset editor (Corner lot, Street, a hatched preview of the corner); saves 132 record the side street ([zoning](zoning.md), [asset editor](asset_editor.md#corner-assets-zone-15))
- Released lots, `ZONE-22` round P3 (2026-11-27, branch `zone-22`, for review): a demolished building's cell lot needs no repainting; the bulldoze, the demand's clearance and an expired compatibility return it to free paint and the lot service cuts it with the free cells beside it (a kiosk between two free cells becomes one 3-wide lot), empty lots elsewhere stay; road edits' demolitions unchanged; the bulldoze's undo takes the new cut away and restores the lot, refused once a building stands there; old saves load as saved ([zoning](archive/zoning_cells_2026-12-17.md#released-lots-zone-22), [allocator](building_allocator.md#removal-lifecycle))
- Freight gates at junctions, `ZONE-23` round T2 (2026-11-27, branch `zone-23`, for review): an asset is refused for a lot where a freight Driveway's kerb cut would reach into a junction (the rule corner assets already had), so no factory is built without its loading bay; the lot takes another asset or stays free; a cut touching a mouth stays clear (1 mm float slack); car Driveways stay with `ZONE-19` ([zoning](archive/zoning_cells_2026-12-17.md#freight-gates-at-junctions-zone-23))
- Building plots, `ZONE-21` round P2 (2026-11-27, branch `zone-21`, for review): a building keeps exactly its asset's declared plot; an asset placed on a larger cell lot stands on its plot, flush to the end without free paint beside it, the lot is trimmed to the plot and the freed front cells take new lots at the next lot service (no kiosk across a cell line, no reserved cells); old saves load as saved ([zoning](archive/zoning_cells_2026-12-17.md#building-plots-zone-21), [allocator](building_allocator.md#legality-checks))
- Lots cut per frontage run, `ZONE-20` rounds P1 and P1b (2026-11-27, branch `zone-20`, for review): a free frontage run is cut whole whichever 512 m chunk asks (no more one-cell gaps at chunk lines), for the most front cells with the fewest lots (6 + 5 factories on 11 cells), the leftover in the middle or beside a building at the far end; lots never move, old saves load as saved; growth on a road side prefers the free lot beside a building; the run search's cost attributed and its avoidable part removed (lots unchanged) ([zoning](archive/zoning_cells_2026-12-17.md#frontage-runs-zone-20), [allocator](building_allocator.md#growth-policy-and-lifecycle-responsibilities))
- Block corners, `ZONE-16` round Z16 (2026-11-26, branch `zone-16`, for review): every block corner at a junction has its cell again (a cell's road test leaves out a triangle of the sidewalk's 2 m corner radius at each corner, which holds the junction's rounding); a building's walls stand on no road (a flush design is refused on a corner lot, and a road that meets a building's walls takes its lot), buildings may still touch each other and the street mid-block; a corner lot's hedge on its street side stands 0.75 m inside, as the front row; corner buildings stay `ZONE-15`; round Z16P (branch `zone-16-perf`) brings the populated cell preparation back to +3 % of `dev` (the city's workload) with bitwise equal products ([zoning](archive/zoning_cells_2026-12-17.md#non-overlap-and-coexistence)).
- Refused files and restoring bundled packs, `UI-16` and `TOOLS-17` round T17-3b (2026-11-26, branch `tools-17d`, for review): the Load and New Game lists grey out a save or world the game would refuse (before the aligned grid, a newer or too old format, a damaged file) with a short reason, decided in Rust by the loaders' own header read, and never pick it ([save browser](ui.md)); Options > Mods marks a bundled pack the player changed and offers `Restore…`, which moves their copy to the system Trash and installs the game's version through the start-up's own step ([rules](asset_editor.md#bundled-packs-and-worlds-after-an-update-tools-17)).
- Bundled pack versions, release notes and the update smoke case, `TOOLS-17` round T17-3a (2026-11-26, branch `tools-17c`, for review): a changed bundled pack must raise its `version`, held by the manifest freshness test against the committed `godot/bootstrap/pack_versions.txt` (`TOOLS-47`, [rule](asset_editor.md#bundled-packs-and-worlds-after-an-update-tools-17)); the release notes' save line follows the formats the loader accepts and `release.md` states the loading rules the code has (`TOOLS-46`, [versions](release.md#versions)); the release smoke test checks the install receipt and an update over an older profile, exercised locally only (`TOOLS-49`, [smoke test](release.md#smoke-test)).
- Bundled packs and worlds after an update, `TOOLS-17` rounds T17-1 and T17-2 (2026-11-26, branch `tools-17b`, for review): each start brings a changed bundled pack or world to a profile holding the game's untouched older copy, from a compiled-in bundle manifest and the install receipt `user://bundled.toml`; a copy the player changed stays theirs and stops updating (one `events` line; delete it to get the game's version). Copies go through a hidden sibling and a rename, so an interrupted copy is redone; a profile from before the receipt sends a differing bundled pack to the system Trash once. A start with nothing to do hashes, copies and writes nothing. `SUPERSEDED_WORLDS` is gone into the Rust legacy table ([rules](asset_editor.md#bundled-packs-and-worlds-after-an-update-tools-17)).
- A water patch's first show draws on its ground's heights, `TERRAIN-66` (2026-11-26, for review): the flat light-green squares in lakes on the first zoom-out after a load (one frame each) were water patches built hidden before their ground, on a 2 x 2 zero height texture, whose rebind was queued at the show and came a frame late; the show now binds the terrain patch's height texture itself and the queue is gone. The trace found a second stale binding: a terrain edit's commit gave a shown patch a new height texture without rebinding its water, which kept the old heights until hidden and shown; the commit now binds it too. The bed check and `terrain_backdrop_handover_test` read the material's binding. First zoom-out to 40 km: on the 60 km map 12,245 patches each on the fallback for its show's frame and 275-283 bed patch-frames before, 0 after, at Whole map and 1,024 MB; the shipped Kuopio off the centre 360 and 45-54 before, 0 after; 0 on every second zoom-out. The shipped Kuopio stream row level pooled over three C B B C sessions. ([record](terrain.md#kept-water-meshes-terrain-63-plan-round-w1-2026-11-26)).
- The load waits for the kept water meshes, `TERRAIN-63` round W2 (2026-11-26, for review): a player's load hands over only once every kept hidden wet water patch the terrain memory target has room for holds its coarsest water mesh (decision D7 (a)); behind the loading screen the water mesh pipeline's per-frame counts give way to a time slice (applies until 25 ms a frame, up to 256 requests and 64 MB in flight) and the book asks up to 256 a frame, so the load is not longer for it (the shipped Kuopio off the centre 5.8-5.9 s against 6.1-6.5 s on `dev`, with all 291 kept meshes in at the hand-over against none). A zoom-out at the first gameplay frame finds no water waiting for a mesh; what is left is the water's own show a few frames after its ground (`TERRAIN-58` shown late). Places, ring and built sets equal to `dev`. The no-draw experiment was measured and left out. ([record](terrain.md#kept-water-meshes-terrain-63-plan-round-w1-2026-11-26), roadmap `TERRAIN-63`)
- Kept water meshes, `TERRAIN-63` round W1 (2026-11-26, for review): a water patch the terrain memory target keeps beyond the view now gets a water mesh of the coarsest step in the background (asked by a Rust book nearest the eye first, in frames the view waits for nothing, inside the install ledger; executed by `water.gd` as a third cause after holes and upgrades), so a zoom-out over kept patches no longer waits for their meshes: on the shipped Kuopio's first zoom-out after a load off the centre a patch stays a backdrop cell 2 / 3 / 4 frames (p50 / p90 / most) against 12 / 25 / 193 on `dev`. The kept meshes take only the room the places leave (decision D5 (a)): places, ring and built sets equal to `dev` at every target; 1.8 MB on the shipped map after that load, 35.9 MB on the 60 km map at 1,024 MB. A mesh job's result for a patch released while it ran no longer stays in the jobs' cache. Round W2 (above) makes the load wait for them. ([record](terrain.md#kept-water-meshes-terrain-63-plan-round-w1-2026-11-26), roadmap `TERRAIN-63`)
- The backdrop's land against the patches', `TERRAIN-60` (landed 2026-11-26 after `TERRAIN-58`, for review): measured with the same frame drawn by every patch and by every cell on the shipped Kuopio at 3-10 km: the land's mean is close (within 2.3 sRGB), the cells are a blurred copy (their 32 m land cover is the main cause; normals and relief barely count) and their water line was a 64 m staircase. A cell now draws its water where its wet points' level lies above its interpolated ground, the water's own rule: water/land disagreement -35 to -45 %, no new data. Matching the land itself needs new backdrop data (8 m land cover: +8.9 MB on the shipped map, +63 MB at 60 km): options in the row ([terrain.md](terrain.md#the-backdrops-land-against-the-patches-terrain-60-2026-11-26)).
- The ground waits for its water, `TERRAIN-58` option (a) (landed 2026-11-26, for review): the pale green squares a zoom-out showed in open water (a terrain patch drawn while its water drew nothing: shown a frame late, or no mesh yet the first time) are gone: a patch now hands over from its backdrop cell only once its water draws (nothing to draw, or shown with a mesh), its own draw held meanwhile; on the shipped Kuopio no frame of a player's load, two zoom-outs and a zoom-in draws a lake bed (up to 104 patches in view on `dev`); the first zoom-out shows the backdrop cell a little longer instead (p50 11 frames). Completed the same day: the reflection's books in step, the analysis' 60 km stills clean (no green in settled water), the 60 km rows without a bed at 512 and 1,024 MB, the shipped Kuopio stream row level in 16 of 18 phases pooled over three sessions (the 0.5 s turns' medians +0.2-0.26 ms, unattributed: nothing of the round runs there) ([terrain.md](terrain.md#the-ground-waits-for-its-water-terrain-58-option-a-2026-11-26)).
- The vegetation's wanted set at the eye's height, `VEG-36` (landed 2026-11-26 with the user's acceptance of `trip_in`'s median): a high eye carries only the patches whose square can lie within the canopy's far range in three dimensions (the rise over the map's source ceiling); at a low eye the set is today's (the cut is skipped below 767 m over the ceiling), above 5 km none. The shipped Kuopio's trip installs 42 % fewer products, requests 61 % fewer, frees 43 % fewer, every phase level but `trip_in`'s median (+0.73 ms: the terrain's level changes no longer held behind the vegetation's holes, `RENDER-80`); the 60 km trip requests 26 % fewer, its bars level ([record](terrain.md#the-vegetations-wanted-set-at-the-eyes-height-veg-36-2026-11-26)).
- Trees after a far trip, `VEG-35` round R1b (2026-11-26, landed on `dev` with R0 and R1 the same day): R1's misses at their causes. The vegetation's units among the patch units take only products this frame's residency still wants; a level change runs only for a patch still wanted (`TERRAIN-50`); a held terrain hole beyond the vegetation's reach no longer holds its replacements. On the 60 km trip the vegetation is complete 7-8 ms after the zoom (R1: 0.64-0.79 s) and nothing waits after it. Accepted by the user against the bar: waits and stalled passes during the zoom (the order the rule asks for), the terrain's last patch 0.17 s later than `dev`, the trip's frame medians (the trees are drawn sooner), and one shipped Kuopio phase maximum +1.0 ms ([record](terrain.md#trees-after-a-far-trip-the-vegetations-installs-in-the-hole-order-veg-35-2026-11-25)).
- Trees after a far trip, `VEG-35` round R1 (2026-11-25, landed on `dev` 2026-11-26): the vegetation's waiting holes take their place in the one hole order with the terrain's and the water's (class, then nearest), and its replacements of drawn patches among the level changes, so on the 60 km trip the trees near the pivot draw before the zoom-in ends and the last tree hole 10 ms after it (`dev`: 1.5 s after). A far terrain hole now waits behind a near tree hole, which the backdrop makes acceptable (it shows coarse ground, never sky). Open for the user against the bar: 31 replacements of out-of-view patches still wait about 1 s for the terrain's far holes after the zoom, and during the zoom out-of-view tree holes wait behind in-view terrain holes ([record](terrain.md#trees-after-a-far-trip-the-vegetations-installs-in-the-hole-order-veg-35-2026-11-25)).
- Trees after a far trip, `VEG-35` round R0 (2026-11-25, landed on `dev` 2026-11-26): the stream node counts the vegetation's installs (each product's wait from delivery to install, its class, passes that end with a hole product waiting and nothing installed, the units' predicted and measured cost) and the stream benchmark gains the `trip` phase (a 20 km jump to a 20 km orbit and a 1.5 s zoom-in, then the hold; `tools/stream_benchmark.py trip`), so the 60 km wait the user saw is a row: on `dev` the trees near the pivot draw 1.5 s after the zoom ends while every product was ready before it. No behaviour change ([record](terrain.md#trees-after-a-far-trip-the-vegetations-installs-in-the-hole-order-veg-35-2026-11-25)).
- Hills read in the sun, `RENDER-78` (2026-11-25, branch `render-78`, for review): natural ground, graded grass, site ground and the water reflection's terrain copies light slopes with a relief term relative to flat ground (add form, strength 1, sun and moon; the user's choice after trying it live), a look change of all natural ground. A new Graphics option, `Terrain relief shading` (Off / Low / Normal / High), stores it; the debug console's `relief` command overrides it for a session ([lighting contract](terrain.md#14-terrain-site-ground-water-and-lighting-materials-are-runtime-presentation)).
- The loading screen, `UI-15` (landed 2026-11-26, for review): from the click on Load or Start until gameplay one opaque dark screen covers the world, the HUD, the menu bar and the FPS counter, with `LOADING`, the file name, a thin accent bar with its percentage (the preload's units counted in Rust, never going back) and `CANCEL` (Esc too), which returns to the main menu; the world is first shown in the hand-over's frame. It replaces `TERRAIN-59`'s progress line; tests and tools open no screen ([ui](ui.md#loading-screen), [record](terrain.md#the-loading-screen-ui-15-2026-11-26)).
- The load's terrain preload, `TERRAIN-59` (2026-11-26, branch `terrain-59`, for review): a player's load (the menus' Load and New Game) now shows gameplay only once the base terrain the Terrain memory target keeps is built, terrain and water, nearest the camera first, after the view's own patches and water meshes; the backdrop ready; a line "Loading terrain: N of M patches" shows meanwhile. The patch units run under a 50 ms slice a frame instead of the 2.0 ms ledger while it loads; after the hand-over a still camera builds nothing more within the target. Tests, benchmarks and tools keep the old hand-over (they load through the API without the preload). Load to gameplay, report only: the shipped Kuopio 6.8 s (5.3 before, when the view then settled at 7.3); the 60 km test map 11.6 s at 256 MB, 15.8 s at 512, 24.3 s at 1,024, 18.3 s Whole map (7.4-7.7 s before, the background fill then finishing 2.7-14.9 s after the old settle) ([record](terrain.md#the-loads-terrain-preload-terrain-59-2026-11-26)).
- Round L1 on `dev` with the memory budget, `TERRAIN-41` (landed 2026-11-25 with the user's acceptance of +0.36 ms at the 60 km flight's frame median and +2.5 ms on the jump's one frame): one order across the terrain's and the water's patch units with the budget's donors, releases and fill placed in it, the units' measured prices and an in-view level change a layer a frame, so a fast flight keeps the vegetation and the near ground at their detail. The single slow frames L1 had shown were the water reflection refreshing a proxy's whole material copy for each level change and the terrain rebinding water maps for a burst of water shows or hides, both after the 2.0 ms ledger: the proxy now takes exactly the changed mesh and parameters inside the level change's unit, and the water's show and hide are charged for the rebind. The shipped Kuopio is level with `dev` at every phase's median and maximum but the jump's slowest frame (11.7-12.4 against 8.7-10.2 ms, down from 16-17); the 60 km flight's frame median is +0.36 ms for the drawn detail, its holes and settles level or better; the jump's frame is `VEG-33`. ([record](terrain.md#base-terrain-one-order-with-the-budgets-units-and-the-reflections-share-of-a-level-change-terrain-41-round-l1-with-b1-2026-11-25)).
- The backdrop's hand-over and water, `TERRAIN-41` round D3 (2026-11-25, branch `terrain-41-d3`, for review): the flickering 512 m squares of sky a zoom-out showed while patches loaded are gone: a patch's backdrop cell now goes only when the patch really draws, not when it turns resident (a resident patch draws nothing until the graded tile book knows its list), and comes back when it stops; backdrop lakes take the real water's deep colour, Fresnel and light instead of a bright constant lit as ground, so a lake keeps its colour at the hand-over (on the 60 km map at 256 MB the far zoom-out showed sky squares in 1,671 of 3,089 frames, now none; a lake's mean colour across the hand-over within CIE76 0.25-0.73 by day and 0.35 at night, 12.70 before) ([record](terrain.md#the-backdrops-hand-over-as-drawn-and-its-water-terrain-41-round-d3-2026-11-25)).
- The backdrop drawn, `TERRAIN-41` round D2 (2026-11-25, branch `terrain-41-d2`, for review): every patch of the map that is not drawn as a patch (a hole of the wanted square, or any patch outside it) draws a coarse cell of the backdrop with the terrain shader's backdrop variant (the terrain's colours and light, flat water, land cover from landed payloads), so a patch draws exactly one of the two in every frame; the backdrop is built and uploaded at a world's setup, so a slow machine's first frames after a load show coarse ground instead of sky (4.8 s of sky on a low-spec stand-in before); the shipped Kuopio's stream row is level in all 16 phases pooled over two sessions, its load to settled +0.47 s (report only). The distance haze still ends at the wanted square's radius, so the cells outside the square show as haze: whether the haze moves out to show the whole map is the user's look decision (`TERRAIN-55`, with stills); their cost on the 60 km map is `TERRAIN-57` ([record](terrain.md#the-backdrop-drawn-terrain-41-round-d2-2026-11-25)).
- The backdrop's data, `TERRAIN-41` round D1 (2026-11-25, branch `terrain-41-d1`, for review): the whole map at 64 m (ground and water surface, the heightmap's samples bit for bit) and 32 m land cover, in blocks of 16 x 16 patches, 1.79 MB of textures on the shipped map (12.7 MB at 60 km) and the same in system memory; built at the load on the background pool, refreshed only where a terrain or water edit changed a sample, uploaded under the frame's ledger as textures created or replaced whole. Not drawn yet: round D2 draws it where a patch is missing, so a slow machine shows coarse ground instead of sky after a load or a zoom-out ([record](terrain.md#the-backdrops-data-terrain-41-round-d1-2026-11-25)).
- Round G0, `TERRAIN-41` (2026-11-25, branch `terrain-41-g0`, for review): the graded renderer prewarms at most 1,600 cell sets, the default 20 km world's patches, instead of one per patch of the world; a larger world makes a set when a patch first needs one and pools it as before. Maps up to 20 km are unchanged; the 60 km map loads with 478 MiB less buffer memory and 2.6 GiB less resident memory, and makes its sets during a flight at about 40 us each ([record](terrain.md#graded-cell-sets-made-on-demand-past-the-default-world-terrain-41-round-g0-2026-11-25)).
- Round B2, `TERRAIN-41` (2026-11-25, branch `terrain-41-b2`, for review): Options → Graphics gains `Terrain memory` (Automatic, 256 / 512 / 1,024 MB, Whole map), a target for how much base terrain stays built; Automatic is 512 MB when the renderer reports a discrete adapter and 256 MB otherwise (the Compatibility renderer and headless runs report none), applied live. The debug console's `terrain` command and `StreamNode.get_terrain_budget()` show the target, the counted bytes by kind, places, the wanted square, drawn, built and kept-hidden patches, the fill left and releases. A built patch keeps its payload's metadata only (system memory a terrain patch 62,002 to 4,360 bytes, a water patch 35,912 to 4). Before it, the fix the 256 MB setting needed: releases that are not a build's donor wait for the view over the budget too, so a 256 MB settle no longer starves the vegetation and the level changes (the count returns within the target once the view is in step). The 60 km map's issues are rows for later (`TERRAIN-51`, `TERRAIN-52`, `VEG-35`). ([record](terrain.md#base-terrain-the-memory-setting-the-debug-view-and-the-trims-terrain-41-round-b2-2026-11-25)).
- Base terrain under a memory budget, `TERRAIN-41` round B1 (2026-11-25, branch `terrain-41-b1`, for review): the streaming core keeps the built terrain and water patches within a budget of their texels and the extras the scripts report, fills the room in the background nearest first, and releases patches beyond the keep rectangle and its two-patch ring to the pools, which builds then recycle (a build 133 us instead of 228-236; a build creates its height texture from the payload, since a texture written in place costs every frame's draws). Default: every patch fits (the setting is round B2's). At 512 MB the 60 km flight draws nearly its whole view (terrain wanted-to-drawn p95 9 frames against 92-121, frame median level in each session and pooled, +0.08 ms); at 256 MB its memory stays flat where `dev` grows; the shipped Kuopio is level in all 16 phases. Open for the user: the margin that keeps the counted bytes strictly within the budget (worst frame +7.6 % at 256 MB on the high flight), and, since round B1c ("settled" waits for the view only, the fill waits for the vegetation, donors only when the budget is full), a 256 MB flight's settle after a turn still later than `dev`'s while the over-budget releases run (the 512 MB flight, the shipped Kuopio and the loads are level or better) ([record](terrain.md#base-terrain-under-a-memory-budget-release-recycling-and-the-fill-terrain-41-round-b1-2026-11-25)).
- A terrain edit updates the authored water in place, `TERRAIN-38` (2026-11-25, branch `terrain-38`, for review): the full solve keeps every fill's flooded samples, and a brush edit, a stroke or an undo re-solves only the fills that read a changed sample (locally when exact), bit for bit equal to a full solve, marking only the water patches whose water changed. A sculpt edit beside Kuopio's water falls from about 0.059 s to under 0.5 ms and marks 0-2 water patches instead of 1,296; the road re-sync each sculpt frame still runs (0.46 s on the 30k pond city, unchanged) ([record](terrain.md#9-water-uses-sparse-baseline-depth-storage)).
- Undoing a terrain edit re-solves the authored water, `TERRAIN-37` (2026-11-25, branch `terrain-38`, for review): the undo's terrain restore runs the edit's own water update, so after undoing a shore cut the water equals a fresh solve on the restored ground ([record](terrain.md#3-undo-is-not-yet-fully-authoritative-for-terrain-ownership)).
- Terrain and water payload requests are never lost behind the streaming core's back, `TERRAIN-35` (2026-11-25, branch `terrain-35`, for review): a road committed while a patch's payload request was in flight no longer drops that request silently (the patch stayed wanted and missing, drawing sky, and the world never settled); the payload jobs answer every request once, including one made behind a job for an older generation, those an undo or a bulldoze drops, and a water payload whose generation moved, and every gate run asserts the core's, the scripts' and the jobs' request counts agree ([record](terrain.md#terrain-and-water-patches-on-the-core-render-32-m-2026-11-12)).
- Base terrain's water meshes and graded cell set builds wait behind holes, `TERRAIN-41` round L2 landed alone (2026-11-25, branch `terrain-41-l2only`, for review): a water patch shown again keeps the mesh its node holds, water meshes for holes go before those for a new detail step (which run only in the install ledger's upgrade room), and graded cell set builds no shown tile waits for wait while the patch frame's budget holds a terrain or water hole back. On the 60 km flight the frame median falls 13.4 to 13.1 ms and the terrain backlog is smaller (missing at most 195-205 to 144-172, wanted-to-drawn p95 120-123 to 86-110 frames), settled views equal. Round L1 (one order across the patch layers, measured unit prices, level changes a backlog cannot starve) is held for the user's decision: it draws the correct detail during a fast flight for about +0.3 ms at the frame median and 0.4 M more primitives ([record](terrain.md#base-terrain-water-meshes-and-graded-builds-behind-holes-terrain-41-round-l2-2026-11-25)).
- The water reflection's screen rectangle follows the water patches' events, `RENDER-76`, round R76 (2026-11-24, branch `render-76`, for review): `water.gd` signals a patch's bounds changing and a Rust book (`WaterScreenHull`) keeps the resident water patches' bounds and convex hull; a mirror reuses its rectangle while nothing changed and on a camera move projects the hull's outline (60-76 points) instead of every resident patch, exactly equal to the old walk on every checked frame (8,442 on the 60 km flights, 5,473 on the shipped Kuopio). On the 60 km flight the rectangle falls from 4.5-7.5 to 0.14-0.22 ms a mirrored frame and the reflection's pre-draw hook from 5.5-8.8 to 1.0-2.0 ms ([record](terrain.md#the-water-reflections-screen-rectangle-follows-the-water-patches-events-render-76-round-r76-2026-11-24)).
- The water reflection's terrain proxies follow the patches' events, `RENDER-75`, round R75 (2026-11-24, branch `render-75`, for review): `terrain.gd` signals a built patch shown or hidden, and the reflection syncs only the patches changed since its last sync, every frame on a world with water, instead of a round robin over every built patch (hidden ones included); the water rectangle walks resident water patches only, and a patch's new land cover or water map refreshes its reflection copy (before, 24-38 % of the drawn patches' copies held a stale water map). On the 60 km flight the pre-draw hook falls from 7.0-12.0 to 5.5-8.2 ms a frame and no longer grows with the distance travelled, and the proxy book is in step with the drawn patches on every frame; what remains is the water rectangle over the resident water patches (4.3-6.8 ms), listed ([record](terrain.md#the-water-reflection-follows-the-patches-events-render-75-round-r75-2026-11-24)).
- Base terrain streaming measured on the 60 km Kuopio, `TERRAIN-41` step 1, round T41a (2026-11-24, branch `terrain-41`, for review): the stream benchmark's new flight phases (`flight_low`, `flight_high`, `flight_jump`, `tools/stream_benchmark.py flight`) and counters (payload workers, poll, the install ledger by owner, the drawn probe's backlog, a built patch's bytes) name the limit: the per-frame install ledger, not the payload workers or the poll. A 20 km flight keeps up at 480 m/s and falls behind at 2,400 m/s (backlog 700-730, up to 468 in-view holes); one build costs 238-258 us, half of it new resources because patches that leave are never released, so the built set and the water reflection's per-frame walk over it (`RENDER-75`) grow with the distance travelled ([record](terrain.md#base-terrain-streaming-on-a-60-km-map-terrain-41-step-1-round-t41a-2026-11-24)). No behaviour change.
- Benchmark inputs and landing timing on the aligned grid, grid alignment round A10 (2026-11-24, branch `terrain-grid` with today's `dev` merged, for review): the merged tree passes its gates with no re-pin (the Kuopio pins hold on the world without the narrow rivers). The timing cache's cities regenerate under the branch's own fixture key; the stream benchmark's 30k city and pond are made again on the 4,736 m, 8 m world (old files kept as `.pre-grid`); cities built by playing or by other rounds on the old map stay refused. A level L session against `dev` on its old cities, reported as different worlds: every budget met on the branch's own numbers except one 30k 32x day whose worst frame is 8.013 ms (the other 7.957 ms), a frame of the branch's city at 21:55; like for like on Kuopio, load and sculpt edits are level and bitwise equal, and the 20,480 m, 8 m blank world costs what the old default did (sparse storage) ([`terrain.md`](terrain.md#1-worldconfig-is-the-authoritative-world-metadata)).
- Review fixes on the aligned grid, grid alignment round A8 (2026-11-24, branch `terrain-grid`, for review): a refused load, new game or blank world (every older save and world now) shows the player Rust's message naming the broken rule, in the Load Game or New Game browser (in game, or on the main menu after the world scene gave up) and in the world editor's status line, and leaves the running world as it was, the last commit's deferred lot plan included (it was dropped before the refusal). The lane-rule paint test checks the chunks against the unchunked paint again (its T moved inside one chunk), the rendered cell tests run on 8 m cells, the shader port and the far bake are covered on 2 m and 4 m cells (a 640 m world with a partial last patch), and numbers of the old layout left in defaults, comments, the editor's size limit and two benchmarks are gone ([`terrain.md`](terrain.md#1-worldconfig-is-the-authoritative-world-metadata)).
- Deletions on the aligned grid, grid alignment round A3 (2026-11-24, branch `terrain-grid`, for review): with every 64 m graded tile inside one 512 m patch and every lattice in phase with the tiles, the graded list builder no longer clips a tile to its patch, the bake's irregular far (`GL3`) lattice is gone (its lines are the tile's own multiples), the graded book places a tile's copy for its one patch and drops a side code branch and a border guard for tiles cut by patches, and the cell shader drops its vertex clamp to the patch and its off-phase lattice arithmetic (its Rust port with it). The baked and placed products do not change (the alignment pins of the default world, Kuopio and the 30k city, the nine graded traces and the goldens hold) and the shader's arithmetic is the same on legal worlds: its Rust port's tests pass and eight gameplay-scene stills before and after (Kuopio drawing its cell sets) differ in no pixel; unit fixtures that bypassed the world rules (10 m bake grids, 510 m patches) moved to legal layouts. Debug builds assert the alignment where the deleted handling was ([`terrain.md`](terrain.md#godot-tile-renderer)).
- World rules on the aligned grid, grid alignment round A2 (2026-11-24, branch `terrain-grid`, for review): a world's terrain cell is 2, 4 or 8 m (default 8 m) and its sides whole multiples of 128 m (default world 20,480 m, editor sandbox and the shipped blank `test.sqlite` 512 m); the render patch and storage chunk are a fixed 512 m, so every 64 m graded tile lies in one patch. `WorldConfig::validate` names the broken rule, saves and worlds off the rules are refused at load (no migration), and the chunk span left `WorldConfig`, the world-definition API, `create_blank_world` and the world editor's dialog (cell now a 2/4/8 m choice, sides in metres). Test worlds, the benchmark city builder (sides rounded up to 128 m) and the importer follow; the vegetation product golden and the bridge graded trace are recorded again on the new worlds, and the graded tile lists and per-level bakes of three fixtures are pinned for round A3's deletions ([`terrain.md`](terrain.md#1-worldconfig-is-the-authoritative-world-metadata)).
- Narrow rivers dropped from Kuopio, grid alignment round A9 (2026-11-24, branch `terrain-align`, for review): the DEM importer does not import a river polygon narrower than two terrain cells (inscribed width, decided exactly; lakes unaffected). Kuopio loses two of its three river polygons, 5.96 m and 8.66 m wide, among them the one carved up to 4 m below its banks; the 40 m strait between two lakes stays. The world has 95 lake and 12 open-water fills and 2,541,500 water samples (was 98, 12 and 2,541,524); only the rivers' 24 samples changed, every recorded stroke replays unchanged, and the reference save is re-recorded and pinned ([`terrain.md`](terrain.md#6-offline-heightmap--dem-import-is-live)).
- Authored water solve per fill, grid alignment round A4c (2026-11-24, branch `terrain-align`, for review): each lake or open-water fill now floods only its own samples with scratch shared across the solve (`O(W)` once plus `O(k)` per fill, was `O(fills x W)`), bitwise equal to the old solve on both Kuopios and the water tests' worlds after load and after brush edits. On the shipped Kuopio a solve went from 1.16 s to 0.07 s in release (diagnostic, one run each), which every gameplay sculpt frame pays; edits still re-solve every fill. Review fixes: the DEM importer's Python test skips without numpy, scipy or shapely; four Godot blank-world bases the metres round left raw are metres; `tools/resample_buildability_fixture.py` regenerates the buildability fixture's ground and replaces the dead metres conversion ([`terrain.md`](terrain.md#9-water-uses-sparse-baseline-depth-storage)).
- New Kuopio shipped, grid alignment round A4b (2026-11-24, branch `terrain-align`, for review): `godot/bootstrap/worlds/kuopio_18432m_8m.sqlite` (18,432 m, 8 m cells, 98 lakes and 12 open-water fills from the hydrography, rebuilt byte-identical by the importer) replaces both copies of the 18,000 m, 10 m world with hand-made lakes; the first-run bootstrap removes a player's untouched copy of the old world (a changed copy stays). `run.sh`, the stream, replay and smoke tools, the Godot benchmarks and tests and the Rust tests use it. The Kuopio fixture is re-recorded on it: 35 of the 37 strokes unchanged in verdict and edges, two moved (one now started in a real lake, one turned `road_too_steep` on the 8 m ground), the reference save re-recorded and pinned, the hillside buildability ground resampled with the same verdicts. The unused terrain chunk loader (`terrain/chunks.rs`) and its importer are removed ([`terrain.md`](terrain.md#6-offline-heightmap--dem-import-is-live)).
- Kuopio importer with a size, a centre and real lakes, grid alignment round A4a (2026-11-24, branch `terrain-kuopio`, for review): `tools/import_dem_world_definition.py` cuts a square world around a source centre and, with `--hydrography`, carves synthetic lake beds (`level - min(12 m, 0.15 d)`, 1 m in shoals) under the Topographic Database's lake and river polygons, raises the shores just above the water and writes one lake or open-water fill per connected body of water at the lowest level among its polygons (`tools/dem_water.py`). The new 18,432 m, 8 m Kuopio is a build product, not yet shipped: in the runtime every one of its 2,541,524 water samples is wet and no other sample is, and two runs give equal bytes ([`terrain.md`](terrain.md#6-offline-heightmap--dem-import-is-live)).
- Terrain heights in metres, grid alignment round A1 (2026-11-24, branch `terrain-align`, for review): the base heightmap, its base elevation, the brush strengths and targets, the patch height textures and the save and world-definition blobs are metres; the 20x `HEIGHT_SCALE` and the shaders' `height_scale` uniform are gone. Save format 131 and world-definition format 6 store metres; older saves (118-130) and worlds (1-5) still load, their heights multiplied by 20 once at load. Same grid, cells, chunks and worlds; against the unchanged build every compared product (Kuopio graded tiles at three levels, surface and ray queries, lake depths, the 39 recorded strokes, the sloped reference junctions, the cone-hill follow-ground strokes, brush edits) keeps its verdicts, counts and tile lists, heights within 7.7e-5 m. The Kuopio reference save is re-recorded in metres (its old geometry stood up to 1.5e-5 m past the 5 m quality limit against the metres ground) and `placements.json` re-pinned; the buildability fixture's samples are converted exactly ([`terrain.md`](terrain.md#5-terrain-heights-are-metres)).
- Terrain and water undo records share chunks (grid-alignment round A5, 2026-11-24, branch `terrain-undo`, for review): a terrain brush's undo record holds a shared clone of the sparse source heightmap instead of a dense copy (16 MB on the default 20 km world, with 30 groups kept), and a water record the baseline-depth grid's `Arc`; a later edit copies only the chunks it writes. What an undo restores, and every reset it performs, is unchanged, bit for bit on a scripted brush and undo sequence ([undo ownership](terrain.md#3-undo-is-not-yet-fully-authoritative-for-terrain-ownership)).
- `TOOLS-33` building sidecar version 4 and [`buildings.md`](buildings.md) (2026-11-23, branch `buildings-doc`, for review): the draft command reads building sidecars of version 1 and version 4, whose doors state `floor_y_m` (the walking surface at the threshold) and `storey` (the storey the door opens to, or none); they are validated, kept in the ledger and shown in the report's door list, and nothing in the game uses them yet (`BUILD-02`). A version 4 model against a version 1 ledger copy is one information line, not stale. `buildings.md` now owns buildings as things: the model contract, the facts sidecar moved out of `asset_editor.md`, the ground rules between model and game, the lot conventions and the Kuopio reference catalogue.
- `PERF-34` work per driving event (2026-11-24, branch `contract-checks`, for review): the economy contract's event counts are read per driving event (rows per buyer-site rebuild; trials, supplier searches and route quotes per staffing operation, trial and supplier search), and a count whose 10k city had no driving event is listed as not compared, failing only if neither workload compares it. `dev` failed the old rule on two zero-at-10k ratios and passes the new one; no scaling fault ([economy.md](economy.md#work-per-driving-event-perf-34)).
- `PERF-32` job-search keys per search batch (2026-11-23, branch `perf-32`, for review): the economy contract's fiscal `job_search_keys` failure was no scaling fault. Its searchers search every hour, but a funded job is open in only one or two hours of the fiscal day, and the v12 fixture moved the 10k city from two such hours to one; per search, per batch and per key the work is flat or falls. The check compares keys per search batch (a job-queue slot that met an open job) at the same 1.2× household margin: 2.68× on the 2026-11-23 control that failed the old rule at 5.35×, 2.67× on `dev`. Runner change only; the baseline's event-count limits are listed as the same kind of ratio, unchanged ([economy.md](economy.md#job-search-keys-per-search-batch-perf-32)).
- `ROAD-153` lets a walkway or sidewalk of at least 3.5 m be split between walking and cycling, and residents ride bicycles on them. [Roads](roads.md#walking-and-cycling-paths-road-153)
- `ROAD-137` adds the Zebra tool to Roads. It places a walkable mid-road crossing and toggles existing crossings at the road surface. The cut snaps to nearby road knots; a removal leaves one road point at the cut, and undo restores the road exactly. [Roads](roads.md#zebra-tool-road-137)
- `ROAD-136` gives walkways compact joints in the sidewalk paving and adjustable 1.5 to 5.0 m widths in the road builder and Road Properties. [Roads](roads.md#walkway-width-and-joints-road-136)
- `ROAD-135` adds per-side sidewalk widths to the road builder and Road Properties, with format 133 persistence and 1.5 m defaults for older cities. [Roads](roads.md#per-side-sidewalk-widths-road-135)
- `ECON-31` paid supplies are reserve (2026-11-22, branch `econ-31`, for review): a household's housing reserve counts its pantry and a shopper's paid basket at the catalog price, besides its cash. Shopping may spend the whole budget, so solvent families that shopped before their daily review failed the stay reserve on the cash left and were evicted and rehoused every other day (10 evictions at 30,000 on `dev`). Now 0 stay failures and evictions in the four envelope cities; the 10,000 cities' records are unchanged ([economy](economy.md#household-housing-affordability-relocation-and-eviction)).
- `RENDER-70`, `RENDER-74`, `VEG-31` render bugs (2026-11-22, branch `render-bugs`, for review): under Compatibility every car, parked and moving, drew unpainted, because Godot's GLES3 `MultiMesh` multiplies `COLOR` by an instance colour it never writes and keeps custom data as half floats; the body ids now travel in `CUSTOM0` and the lamp bits and paint in two small whole numbers ([per-car data](vehicles.md#per-car-data-16-floats-64-bytes)). Replacing a world no longer logs `Parameter "mesh" is null`: the cars' shadow twin slots are freed before their meshes, not kept spare ([twins](terrain.md#building-slots-freed-at-teardown-render-39-render-41-2026-11-12)). Point-planted trees draw at once in their ghost's look and survive a save and a load in the real game; the scripted capture that missed them never published its camera ([planting](terrain.md#the-generator-became-the-saved-population-2026-09-12)).
- `ECON-32` kiosk (2026-11-22, branch `kiosk`, not landed): a second store size for household supplies, `grocery_kiosk` (2 workers, 25 kg a day, the grocery's price; a 50 kg delivery about every two days at its door). Where a pack has both, the largest store the unmet demand fills opens (half its daily volume), kiosks do not count as supply in a grocery's case, and a lot prefers the larger store; a pack with one store per good is unchanged ([store sizes](demand.md#store-sizes-econ-32)). The smallest zoned lot is one 10 x 10 m cell. Follow-up (2026-11-24, branch `followups-1124`): the prepared test cities' fill applies the same rule for the population it admits, so a kiosk in the packs no longer fills every leftover cell (with the synthetic kiosk: none at 10k and 30k, 363 and 945 before); without one the cities are unchanged.
- `RENDER-72` walker sizes and children, `PARK-30` head lines inside the place (2026-11-22, branch `render-72`, for review): adults are drawn 1.60 to 2.00 m (1 ± 11 %, flat over the middle of the range; was 1.71 to 1.89 m, most within 2.5 %), a household's children at 0.60 to 0.75 of the model (1.08 to 1.35 m, the adult model scaled, so adult proportions), their legs stepping quicker to match; elders as adults. Presentation only (envelope and determinism records equal to `dev`). Bay lines now lie inside the places: a head line's outer edge on the place's end edge, outer sides and dock corner marks inset, a side two places share still one centred line ([walkers](traffic.md#walker-drawing-render-71), [bay markings](traffic.md#bay-markings-park-30-as-built)).
- `TRAFFIC-41` one walking code path (2026-11-22, branch `traffic-41`, for landing): a walker's speed comes from one function, off-lane steps from one routine, plans from one constant; behaviour-preserving (envelope records and drawn products equal to `dev`). With it `TRAFFIC-42` (a rehoused resident's arrival was charged days on the road) and `RENDER-73` (the render snapshot panicked on stale lane buckets after a demolition, on `dev` since `RENDER-71`) are fixed. The owner decided the speed: 4 m/s everywhere as a gameplay speed (one game minute is one real second, so 240 m a game hour). That step is built on branch `traffic-41-speed` and waits for the car's mode overhead (`TRAFFIC-43`): planned at 4 m/s against 180 s, four trips in five walk and 56 tests fail ([walking](traffic.md#one-walking-code-path-and-the-walking-speed-traffic-41-traffic-42)).
- `TRAFFIC-41` one walking speed and `TRAFFIC-43` the car's side of it (2026-11-22, the owner's decisions): walkers walk a mean 4 m/s everywhere, as a gameplay speed (one game minute is one real second, so 240 m a game hour), each at its own pace, and every plan is priced at it; the car's mode overhead is 35 s, so the walk-or-drive boundary of a short drive stays near 320 m; a vehicle off the lanes drives 5 m/s, a truck on its dock's route 3 m/s. The walking code is one path: a walker's speed from one function, off-lane steps from one routine, plans from one constant. With it `TRAFFIC-42` (a rehoused resident's arrival was charged days on the road), `RENDER-73` (the render snapshot panicked on stale lane buckets after a demolition) and `ROAD-131` (a split left a parcel building on the wrong half for a frame) are fixed. At 30k the envelope passes with no note, out-of-stock 0.0790 to 0.0788, departures that drive 40.9 % to 31.6 % ([walking](traffic.md#one-walking-code-path-and-the-walking-speed-traffic-41-traffic-42)).
- `TRAFFIC-40` walker crowds and `RENDER-71` walker looks (2026-11-22, Veeti Reis's branch ported as `walker-crowds`, for review): each walker walks at its own pace (1 ± 18 %, from its saved seed), overtakes a slower walker when no one comes the other way and the walkway beside it is free, otherwise follows, and queues 0.6 m apart only behind one standing (a held walker now holds the ones behind it, fixed in the port). Drawn beside the foot lane's centre line, keeping to the traffic side for oncoming walkers, the faster of two taking the other side, turning into a side-step; size 1 ± 5 %, own step beat, tops, trousers and hair recoloured per walker. No new saved state; determinism identical. The branch's lower 1.4 m/s network walking speed failed the growth scenarios (households ran out of food) and is left to the owner (`TRAFFIC-41`); the port keeps 4 m/s. Children are still drawn as adults, size range for review (`RENDER-72`) ([walkers](traffic.md#walker-pace-passing-and-queueing-traffic-40), [drawing](traffic.md#walker-drawing-render-71)).
- `VEG-29` brush disc, point planting and canopy heights (Veeti's branch, merged 2026-11-22 on branch `brush-disc`, for review): the vegetation brush is a disc painted by the ground shaders (one uniform branch per ground fragment while off; cut across roads and water, `VEG-30`); at the point radius a ghost shows the held plant and why a spot is refused, Up/Down step five heights in metres, and point-planted trees keep their exact look through a fixed-look bit (save format 127); generated canopy taller than 24 m (broadleaf) or 28 m (conifers) tapers towards 28-35 m, render-only, simulation records equal to `dev`'s ([tool](terrain.md#local-vegetation-experiment-v01), [heights](terrain.md#canopy-height-calibration)).
- `RENDER-69` parked car tiers (2026-11-22, branch `park-tiers`, for review): a parked car draws at the tier its own distance from the camera gives, as moving cars do; before, a chunk's tier followed the camera's distance to its batch's centre, so a car beside the camera could stay coarse. Each tier's material keeps only its band's cars (shadows follow), batch ranges widen by their reach, and the two near tiers batch by 128 m cells; no per-frame work, GPU at a lot 0.05-0.13 ms over `dev`. Parked paint under Compatibility found white on `dev` too (`RENDER-70`) ([as built](vehicles.md#parked-cars-at-their-own-tier-render-69)).
- Landing 2026-11-22: own vehicle models and signals (`TOOLS-41`, `TOOLS-42`, `RENDER-65`, `RENDER-66` with their performance rounds), the gate turn (`PARK-31`), real body lengths in lanes (`TRAFFIC-38`, fixture v12 and its envelope baseline) and bay markings (`PARK-30`) landed on `dev` together, with one merge fix (the bay paint keeps its 12-float rows in the parked layer beside the cars' 16-float rows). Envelope and determinism records equal `TRAFFIC-38`'s own; level L timing level with the control on every verdict row ([landing timing](vehicles.md#landing-timing-level-l-2026-11-22)).
- `RENDER-66` vehicle signals, stage 1b (2026-11-22, landed on `dev` 2026-11-22): brake lamps from the state the next tick's speed update reads, indicators for junction turns (the planned connector's bend), lane changes, roundabout exits and pulling in or out, a reverse lamp on reversing trucks, front wheels steered from the path's curvature and wheels rolling with the drawn travel; the blink runs on the wind clock, so it stops in pause. Drawn only (no saved state, simulation records equal), O(posed cars), a resting car still uploads nothing. High beam and hazard lights stay with `RENDER-67`. Timing (level F) prepared, not run ([as built](vehicles.md#as-built-brake-lights-indicators-reverse-lamp-and-wheels-render-66)).
- `TOOLS-41`, `TOOLS-42`, `RENDER-65` own vehicle models, stage 1a (2026-11-22, landed on `dev` 2026-11-22): the game's own pilot estate and rigid box truck replace the third-party cars. A `[vehicle]` pack class with the model contract's facts and vehicle drafts from version 2 sidecars; a bundled, default-on `vehicles` pack; a Rust catalogue picks each vehicle's look and paint by a stable hash of its identity (no save change, simulation untouched); four tiers chosen in the snapshot by eye distance (parked: per chunk by visibility bands); 16-float rows (transform, steer, roll, lamp/paint/blink word) ready for `RENDER-66`; one body shader decoding the `COLOR_0` ids; ground support from wheel facts; night lamps from the sidecar lenses. Queues packed cars 2.7 m apart until `TRAFFIC-38`, which landed with it. Timing (level F) prepared, not run ([as built](vehicles.md#as-built-renderer-render-65)).
- `TRAFFIC-38` real body lengths in lanes (2026-11-21, landed on `dev` 2026-11-22): a lane bucket entry carries its body's half length (car 4.5 m, freight carrier 8.0 m from its saved vehicle type, walkers 0.5 m), and every spacing test is pairwise from the body centres: following gap, entry and attach slots, lane-change and ring-entry gaps, overtaking pressure and overlap correction. No save change, no new agent column, lookups unchanged; fixture revision v11. Measured lane flow falls 16-25 % (the formula: 16-19 %). The test cities' traffic stays flowing (15-day flow check: no vehicle stuck a game day, no wait cycle) but their single-lane borders throttled freight; the fixture now has a border trunk per 5,000 residents (v12), its cities match or beat `dev`, and the envelope baseline is re-recorded ([as built](vehicles.md#lane-length-by-body-class-traffic-38)).
- `PARK-24` car routes in parking lots, stages C1a and C1b (2026-11-21, branch `car-routes`, for review): a parking place whose straight path from every Driveway fails is routed along the lot's drive lines (down the gate line, along its row's line 2.5 m in front of the row or onto its own line, and in), four points as before, so storage, saves and the tick are unchanged; a place the straight path proves keeps its path bits. No turn square just inside the gate unless the route bends there. A place no way reaches is rejected in plain words naming the straight way's failure. The asset editor draws the selected spot's route with its turn squares, every spot's with the Car routes switch, and a rejected spot's last tried route. The test pack is pinned to the straight path (`car_routes = "direct"`, temporary, removed at `PARK-07`), so the populated fixtures are byte-equal ([as built](traffic.md#drive-line-routes-park-24-as-built)).
- `PARK-25` long car ways, stage C2 of the car routes plan (2026-11-21, branch `car-routes`, for review): a car place's way of more than four points is kept beside its row (a 4-byte column and one shared point pool with per-length reuse, its length stored), driven by the car on the stack as a dock's drive is, and saved in format 126 only on a row that has one. Nothing produces one before `PARK-26`, so every city is unchanged and saves the parking JSON of format 125, which still loads ([as built](traffic.md#long-ways-park-25-as-built)).
- `PARK-26` a parking place's own route, stage C3 of the car routes plan (2026-11-21, branch `car-routes`, for review): in the asset editor's route panel a parking spot's shown route becomes its own with Edit this route (saved as `route_in` on its anchor) and is edited with the loading bay's waypoint tools and Add arc in 30° chords; Back to automatic drops it. The game proves it with the car's sizes (waypoint 1 straight ahead of a car Driveway, the last leg along the place), uses it on any lot and stores a route of five or more points as a `PARK-25` long way; a failing one rejects its place naming Back to automatic, with no fallback. Nothing in the game edits a route; no fixture has one, so every city is unchanged ([as built](traffic.md#a-places-own-route-park-26-as-built)).
- `PARK-34` drop-off arrival (2026-11-22, branch `arrival-doors`, for review): no household walks in from the border. One with its own car and no free home place parks at the nearest free place it reaches beyond the catchment (the eight nearest within 1 km, proved by road and on foot); any other is driven in by a drop-off car, an ordinary car its carrier drives, to the catchment's first free place (not reserved) or to a kerb stop 1.0 m inside the home-side kerb, steps out at its doors as on a family arrival, and the car drives to a border and is removed there; it is no car of the store and in no book. Save format 128 (the trip row's `drop_off` flag); formats 126 and 127 load, their border walkers walk on. The taxi service (`TRANSIT-07`) takes the drop-off over later ([drop-off arrival](traffic.md#drop-off-arrival-park-34)).
- `PARK-35` family arrival and `TOOLS-43` doors (2026-11-22, branch `arrival-doors`, for review): a moving-in household whose car parks forms at that moment and every member steps out of the car, the driver at the driver's door (`config::LEFT_HAND_DRIVE`, left-hand drive by default), the others at the other doors in a fixed order, 0.5 m out, a shared door's later user a step behind, and walks to the home door as an ordinary resident; seats are not read until `PARK-33`, walk-in arrivals are replaced by the drop-off (`PARK-34`). The vehicle draft reads sidecar version 3 doors into `[[vehicle.doors]]`; the bundled pack carries them (files byte-identical). Door points in the simulation are its own car class table, never the renderer's look ([family arrival](traffic.md#family-arrival-park-35)).
- `PARK-36` kerb deliveries and the dock queue (2026-11-22, branch `kerb-freight`, for review): no truck enters a building. At a building without a dock it pulls over to a kerb stop 1.4 m inside the door side's kerb (the `PARK-34` manoeuvre for the 8 m truck), stands there drawn and out of the driving lane for at least 2 game minutes until its check delivers, and pulls out; it also starts at its source's kerb stop and ends its return at its home's. At a building with docks all held it waits in a line along the kerb behind the kerb stop and takes the next free dock in arrival order; the door fallback is gone. Save format 129. Round 2 (2026-11-23): freight always plans as a car (a short delivery between two dockless buildings used to walk the sidewalk, drawn as a pedestrian); at a drive-through yard waiting trucks line up on the way in behind the bay, 9 m per place, holding short of the truck ahead, and only the overflow goes to the kerb; trucks dispatched from one building at one moment start one place apart along the kerb. Round 3 (2026-11-23, branch `gate-queue`, the owner's "solution A"): the line stands at the kerb before the freight gate, against the traffic (the first place 9 m short of the gate's lane point), and a truck decides on its lane at the line's end: a free dock, it drives on and turns in as before; none, it waits there. Granted, it pulls forward into the gate, never passing it and never driving round the block (the queued trucks' drive from grant to dock in the 14-day yard runs: 599 m before, 18 m after; envelope records equal to `dev`'s). Follow-up (2026-11-24, branch `followups-1124`): a truck moving up the line holds 9 m behind the truck ahead, so it is no longer drawn over the one pulling into the gate ([kerb deliveries](traffic.md#kerb-deliveries-and-the-dock-queue-park-36-as-built)).
- `PARK-29` drawn turns in lots and yards (2026-11-21, branch `car-routes`, for review): a car or truck pulling into or out of a lot place or a dock is drawn round each bend of its route on an arc tangent to both legs (car 2.5 m, freight 6 m, at most half of either leg, bends under 5° kept), facing along it, where it used to pivot; the asset editor's Car routes draw the rounded line over the stored route. Drawn pose only: positions, arrival ticks, saves and determinism records unchanged; authored freight chords look as before, reversing trucks keep their pose rule, kerbside places are untouched. The turn between the lane and the driveway is not built (`PARK-31`: it needs the lane pose, and the left turns need lot access across the road first) ([as built](traffic.md#drawn-turns-park-29-as-built)).
- `PARK-30` bay markings (2026-11-22, landed on `dev` 2026-11-22): every lot draws white 0.10 m lines along each car place's sides and head and 0.8 m L marks at a loading bay's corners, generated from the validated places (shared sides once, a row's heads one line), on the visible surface with the road marking material; one draw call per 512 m parking chunk to 400 m, rebuilt only when that chunk's places or ground change; the asset editor previews them; the bundled lots dropped their modelled paint. Render only ([as built](traffic.md#bay-markings-park-30-as-built)).
- `PERF-33` third round (2026-11-24, branch `perf-33-r3`, landed on `dev` 2026-11-24, for review): an entrance's frontage lanes come from one pass over its edge's lanes (every car and walker on a parking leg re-derives its entrance each tick); outcome-neutral. 30k 32× mean -3.0 %/-2.6 %, 1× mean -5.6 %; worst unpreempted 32× frame 7.32-7.53 ms on four branch days against `dev`'s 7.49-8.10 in the same sessions, under 8 ms by at least 0.47 ms but on too few days to call the margin settled ([entrance_and_exit.md](entrance_and_exit.md#lanes-to-cross-park-32-as-built), item 15).
- `PERF-33` second round (2026-11-24, branch `perf-33`, landed on `dev` 2026-11-24, for review): car egress steps that stay off every lane run in the movement pass's parallel part, and the snapshot keeps a standing off-lane car's ground solve; outcome- and draw-neutral. Departure-wave probe frame -3.7 % (6.18 to 5.95 ms), 32× mean -1 %, 1× mean -4.5 %; the 30k 32× worst unpreempted frame 7.4-8.0 ms against `dev`'s 7.6-8.2 in the same sessions, under 8 ms on every day measured but without margin. The timing runner's `PERF-17` exception now covers only minute-4 frames, so a wave frame over 8 ms is a miss ([entrance_and_exit.md](entrance_and_exit.md#lanes-to-cross-park-32-as-built), item 15).
- `TRAFFIC-45` joining a queued lane (2026-11-24, branch `traffic-45`, landed on `dev` 2026-11-24, for review): a car or truck that waited 30 s to join its lane from a lot, driveway, yard, kerb stop or (to its far lane) a mouth holds its place there: the next vehicle in the queue stops short of its slot, and it pulls in once the vehicle ahead has cleared it. In the 30k probe's 56 game hours, join waits over an hour 116 to 24, trucks waiting at their lane point 21 to 0; those left wait under a queue that itself stands (`TRAFFIC-44`). A simulation change, no save change; envelope baseline recorded again ([as built](entrance_and_exit.md#joining-a-queued-lane-traffic-45-as-built)).
- `PERF-33` the cost of `PARK-32` (2026-11-24, branch `park32-perf`, for review): of the 30k 32× mean's +8.8 % and p99's +25 % since b1758fb4e, the code at rest is +2.0 % (mean, p99 level, crossing switched off in a diagnostic build); the rest is the busier city (car trips 18.5k to 26k a day, 2.8 times the cars pulling out in the departure waves, which hold every slow frame). Cut, outcome-neutral: the leaving line measures only vehicles sharing a mouth, the crossing rule samples and projects once (-0.04 ms a frame, -0.06 at the waves; like for like level). The worst unpreempted 32× frame is at the 8 ms limit (`dev` 8.18/8.19, the cut 7.95/7.91 in one session); what remains is in `PERF-33` ([entrance_and_exit.md](entrance_and_exit.md#lanes-to-cross-park-32-as-built), item 15).
- `PARK-32` crossing the road (2026-11-23, branch `park-32`, not landed): cars and trucks enter and leave lots, driveways, docks and gates from the far side of a road without a raised median where one lane is crossed, 15 m from its junctions; doors keep their reach from before. They wait in their lane for a gap (giving up after 30 s) or at the access mouth, and hold the crossed lane while crossing; a truck refused a dock on its gate's far lane joins the line on the gate's side. Vehicles leaving through one mouth wait one behind another on their way out, one at a time at the mouth (also ending `dev`'s stack of same-side exits on one lane point), and a resident's car that waited 30 s to cross leaves on the near lane. In the 30k city 46 % of car trips cross, a car trip is 30 % shorter and 25 % quicker, and more trips are driven instead of walked. A simulation change; save format 130 ([as built](entrance_and_exit.md#lanes-to-cross-park-32-as-built)).
- `PARK-31` gate turn (2026-11-22, landed on `dev` 2026-11-22): a car or truck joining or leaving its lane at a lot or yard gate is drawn on a quarter circle between the lane and the driveway (car 2.5 m, freight 6 m), starting on the lane before the gate and ending on it after, where it turned on the spot; held and waiting cars face along the arc instead of a fixed direction, and the wheels steer by it. Drawn pose only: determinism records equal to the control. Left turns into and out of lots need two-sided access first (`PARK-32`, a simulation change) ([as built](entrance_and_exit.md#the-lane-hop-of-a-lot-or-yard-manoeuvre-park-29)).
- `PARK-23` backed-into docks (2026-11-21, branch `reverse-in`, for review): a loading bay marked `stand = "tail_in"` is reversed into along its proven way in, the truck standing tail to the bay's far end (a loading door) and driving out forward; positions, timing and the proof are as for the same dock driven into nose first, only the pose turns. The asset editor's Truck stands choice and preview, the inspector's "backs in, leaves forward" line; save format 125. A city without such a dock is bit-identical (determinism records and `PERF-06` work counts equal `dev`'s) ([as built](traffic.md#backed-into-docks-park-23-as-built)).
- `TOOLS-38` (2026-11-21, branch `worker-capacity`, for review): an asset's own `worker_capacity` never sets workers in the simulation (a bound economy profile does, and a building without one hires no one), so the asset editor no longer asks a commercial or industrial building for it: it shows the profile's number read-only with its source, requires the profile, and export drops the asset's own number when a profile is bound; the model draft writes none. Older manifests load unchanged. Only an explicit building without a profile keeps the field, as the jobs the game shows ([field reference](asset_editor.md#v1-building-assettoml-schema)).
- `TOOLS-36` (2026-11-21, branch `waypoint-drag`, for review): in the asset editor a loading bay's drive-through waypoints are picked, dragged, deleted and inserted in the view as handles of the existing picker; a drag redraws the proven way live and ends in one `route` `move`, one undo step. Editor only, no Rust change ([`asset_editor.md`](asset_editor.md#lot-checks-docks-and-passages-in-the-editor-park-18-park-19-park-21)).
- `TOOLS-35` (2026-11-21, branch `timing-snapshot-key`, for review): the timing runner's economy snapshots are keyed by the save format too, so a control and a branch on different formats no longer share and overwrite one file and need no `--branch-cache`; at level L a control row skipped for lack of a cached row names the `--rerun` command that times it, and the rerun prepares the snapshots it needs instead of being refused ([session runner](simulation.md#timing-levels-and-the-session-runner-perf-19)).
- `PARK-21` stage B of freight yards (2026-11-21, branch `freight-yards-b`, for review): a loading bay may name an exit Driveway and carry waypoints; a truck then drives its proven way in, stands, and leaves forward by its proven way out through the exit gate (the coal bunker's tunnel can be driven through). The asset editor authors the exit and waypoints with an arc helper whose chords bend under 15° and draws the proven ways, envelopes and rejections; the building inspector names a drive-through's exit; the model draft reads an optional `passages` array from the facts sidecar. A stage A defect is fixed: a dock whose route changes under its truck now keeps the old route for it. Save format 124; a city without a drive-through is bit-identical (determinism records and `PERF-06` work counts equal `dev`'s). A 14-day run with three drive-through docks delivered through them with no failure ([as built](traffic.md#stage-b-drive-through-routes-park-21-as-built)).
- `PARK-20` stage A2 of freight yards (2026-11-21, branch `freight-yards-a2`, for review): a truck bound for a building with a published dock drives in through the freight gate, stands in the first free dock until its check delivers and backs out along its route; with every dock held it goes on from the gate to the door at once, never waiting, and a dispatch from a building with a free dock starts in it. A truck in a yard is never moved by a failure: a lost or stale plan stops it on its route, holding its dock, and the parking phase plans its way out again, retrying on the parking wheel until the shipment's leg timeout; the watchdog keeps to the road (`TRAFFIC-20`). Quotes, prices and journals are unchanged, no save format change, and a city without docks is bit-identical (determinism records and `PERF-06` work counts equal `dev`'s). A 14-day producer-town run with a dock on every loading-bay asset delivered 132 times in a yard and 10 at the door after a refusal, with no failure ([as built](traffic.md#stage-a2-trucks-use-docks-park-20-as-built)).
- `PARK-19` stage A1 and `PARK-18` (2026-11-20/21, branch `freight-yards-a1`, for review): a placed building publishes a saved dock for each `loading_bay` a truck can reach from a `freight` driveway of at least 4 m; mesh parts declare passages that open their walls for trucks or cars; nothing moves differently in A1 (`PARK-20`, above, routes trucks to docks). The building inspector shows "Loading bays: n of m usable" and the rejections; the asset editor runs the same proofs, draws dock routes and passages, authors passages, and now checks the leg from the road to a driveway on an assumed straight street (`PARK-18`). Save format 123; format 122 saves derive their docks once at load. No test-pack or bundled asset has a freight driveway, so existing cities are unchanged ([freight yards](traffic.md#stage-a1-docks-park-19-as-built)).
- `TOOLS-34` (2026-11-20, branch `asset-browser`, for review): the asset editor's library rows come from Rust (`get_asset_browser_rows`), grouped by manifest fields (zone and density, service subtype, parking lots, extractor and farm resource, other kinds) instead of the asset ID text. The levels of one `asset_set` family share one row with a clickable level chip each; search also matches zone, density, level, family and tags; with no search a `No assets yet` section lists the zoning profiles, gameplay service subtypes, parking and extractor or field resources no pack fills ([asset browser](asset_editor.md#user-experience)).
- `TOOLS-33` (2026-11-20, branch `model-draft`, for review): a building made in `metrum_models` can be drafted into a local pack from its facts sidecar: `tools/model_draft.py` runs Godot headless in a throwaway profile, publishes the draft into a copy of the pack through the editor's own publish path, writes its ledger entry and runs the acceptance check, and writes the real pack only with `--write` and a passing check. An existing asset is never overwritten; the command reports stale geometry against it instead, and information lines (a partial site overlap, role inputs that differ from the asset) that leave the exit status alone (fixes on branch `model-draft-fixes`). Stills and the wanted list are not built ([as built](asset_editor.md#as-built)).
- `TOOLS-39`, `TOOLS-40` (2026-11-21, branch `pipeline-improvements`, for review): the model draft command says plainly when a dry run wrote nothing, lists the model's doors in the lot frame, checks an existing asset with `--check` and records `--source-commit`, and its pack copy leaves out the pack's `.git`; the asset editor moves the whole site by one offset, keeps positions to 0.1 mm, takes a surface's vertices as numbers, places a loading bay at a model's vehicle door, and lays a way in's arc when the one gate is also the exit ([site layout tools](asset_editor.md#site-layout-tools-tools-40)).
- `TERRAIN-14` analysis T14C and round T14Cf (2026-11-19/20, branch `terrain-14-trailing`, for review): the trailing display's two missed bars were the drag probe's own per-frame check (bar 9) and a cold driver cache that the menu's prewarm already covers (bar 10). The probe gains a timing mode and a prewarmed launch (landable alone); re-measured that way, commits 3-4 meet the as-played, first-use, hole and streaming-series bars against `dev` (the 30k turn row is within a frame or two of the control, not shown level) and are parked: the user kept the strict display (2026-11-20), the branch kept unlanded ([record](terrain.md#the-previews-graded-sets-staged-in-the-background-terrain-14-analysis-t14s-and-round-t14sb-2026-11-19)).
- `TERRAIN-14` analysis T14S and rounds T14Sb and T14Sv (2026-11-19, for review): the road preview's graded tiles are staged as one set a pose on the background pool and packed there; the frame's terrain stage falls from up to 2.9 ms to 0.05 ms and the terrain shows one frame after a pause (median 5 before), every converged, committed and undone tile bitwise. Landed: commits 1-2, the strict display (today's look while the road moves), which meet the hole, streaming, as-played and first-use bars against the base. Not landed: commits 3-4 (trailing set with a backstopped cut, frame-end poll), which miss the as-played late-frame and first-use bars and stay on branch `terrain-14-staging` for the user ([record](terrain.md#the-previews-graded-sets-staged-in-the-background-terrain-14-analysis-t14s-and-round-t14sb-2026-11-19)).
- `TERRAIN-14` analysis T14 and round T14a (2026-11-19, landed): the graded bake per tile is 19 % cheaper with every product bitwise (pass 1's listing and bin sorts on the pool beside the coverage raster; the lane groups on `wide::f64x4`, `wide` a direct dependency for review): the 60 heavy Kuopio tiles 0.810 x control, the heaviest 2.70 to 1.84 ms, and no Kuopio or populated pose or catch-up frame over the 3.0 ms terrain stage (control: 2 Kuopio pose frames a run). `x86-64-v3` was measured slower and rejected; the preview's lag still needs asynchronous staging, the user's later decision ([record](terrain.md#the-graded-bake-per-tile-terrain-14-analysis-t14-and-round-t14a-2026-11-19)).
- `RENDER-62` round W1b (2026-11-19, branch `wayland-input`, for review): the same controls under Godot's X11 and Wayland drivers, as the user asked. Under Wayland only, the autoload `WaylandInput` gives every event X11's (Xwayland's) shape before anything reads it: high-resolution wheels and touchpad scrolls arrive as whole wheel clicks, motion's `relative` follows the integer pointer position, four physical keycodes take X11's names and a dead-key composition's key gets its release; a pinch still zooms. X11 and macOS are untouched. Found on the way: under X11 the ISO `<` key opens the debug console (`DEBUG-11`) ([record](terrain.md#godots-wayland-display-driver-render-62-analysis-a8-and-round-w1-2026-11-19)).
- `RENDER-62` analysis A8 and round W1 (2026-11-19, branch `wayland-optin`, for review): Godot's Wayland driver stays opt-in (`./run.sh --display-driver wayland`): no frame gain measurable under the `performance` governor, and upstream Godot can hang on quit under Wayland (godot#123059; 3 of 32 quits on the real KDE session). Every rendered tool and test launch names x11, the isolated launcher names a Wayland socket that cannot exist, stream rows can opt into Wayland and fail on an exit hang, and the UI scale and launch window no longer read screen 0 under Wayland. The default waits for upstream ([record](terrain.md#godots-wayland-display-driver-render-62-analysis-a8-and-round-w1-2026-11-19)).
- `RENDER-30` analysis A5 and round R30 (2026-11-19, branch `render-30-sites`, landed, the site rows on the user's word): the branch publishes the construction sites' rows with the per-frame values from a roster of site handles, so the site frame no longer takes the core or scans the buildings, and deletes the hidden plot overlay (key F), the dead site mesh path, its dump and two debug modes. At 30k the site frame's 1.4-1.6 ms pulses (92 and 486 frames a minute at 1x and 32x) are gone; an install costs 0.05-0.13 ms, which misses A5's 0.05 ms p99 bar on the 1x turns; the user accepted it (2026-11-19) ([record](terrain.md#the-construction-sites-published-render-30-analysis-a5-and-round-r30-2026-11-19)).
- `RENDER-27` analysis A-BG and round BG-T (2026-11-19, branch `bench-as-played`, for review): as played, the turn drops on this machine come from the main thread's clock on a large hybrid CPU, not from the pool's CPU time. Background bursts over both kinds of core leave it on slowed CPUs (3.1 against 4.4-4.9 GHz). Homogeneous 6-16-CPU machines drop no frame, so A1's quarter-size pool is rejected. No scheduling lever was built; the choice waits for the user in `PERF-30` (new `PERF-31`, `RENDER-62`). The stream benchmark gains `--as-played` and `--cpus <list or profile>` rows with the main thread's run-queue wait, migrations and clock per phase ([record](terrain.md#background-work-and-the-main-threads-clock-render-27-analysis-a-bg-and-round-bg-t-2026-11-19)).
- `RENDER-50` analysis A3 and round SC1 (2026-11-19, branch `shadow-caster-cells`, for review, nothing of the code landed): Godot's occlusion culling was measured and rejected (nothing culled from 80 m up, a standing render CPU cost); GPU per-instance culling waits for a design round. Shadow caster cells (`RENDER-60`) halve the 30k shadow pass and save 0.38 ms GPU with equal stills, but add 0.4-0.7 ms of render CPU on the CPU-bound fast turns, so they wait for a cheaper form; tight graded cell bounds (`RENDER-61`) gain nothing while a patch box is 8 km tall ([record](terrain.md#shadow-caster-cells-and-graded-cell-bounds-render-60-render-61-analysis-a3-and-round-sc1-2026-11-19)).
- `RENDER-27` round WR1 (2026-11-18, branch `water-reflection-turns`, for review): the camera turn's frame drops with a lake in view were the water reflection's (analysis A1; `RENDER-57` merged into `RENDER-27`). The mirror's target keeps one size, the crop's texels its top left block, so the reflection is the one drawn before, and the reflection's terrain proxies follow a level change in place. On the user's Kuopio city at 4K the 1 s / 0.5 s turns fall from 10.8 / 15.6 to 6.4 / 8.6 ms at p50 and from 26 / 16 frames over 16.7 ms a turn to none, for 67 MB more video memory on the still. The stream benchmark gains a `water_turns` phase. As played, the background pool's size (BG1) stays the user's choice ([record](terrain.md#the-camera-turns-frame-drops-and-the-water-reflection-render-27-analysis-a1-and-round-wr1-2026-11-18)).
- `ROAD-112` round R2-10 (2026-11-18, branch `roadtools-r210`, for review): `road_tool.gd` holds no preview or frame state any more: Rust keeps the standing preview, decides what of it each frame shows, and keeps the queued preview request, whether the tool ticked and the cursor; the script reads them and executes the show. Behaviour-preserving (products bitwise, stills identical, no allocation added, every tick and frame bar met against `dev` in one session), so **R2, the road tool's frame in Rust, is done** ([record](roads.md#road_toolgds-preview-and-frame-state-in-rust-round-r2-10)).
- `ROAD-112` round R2-L (2026-11-18, landed, measurement and docs only): the road tool's frame in Rust (R2) judged on its landing bars against the R2 base and the pre-D library in one session. Met: the frame on-time shares (U-R2-1) in both row groups, no allocation in the tick outside the preview, products bitwise, the tick less the preview call in cycles (D2), the overlay a drag frame in cycles, the hue join wait, level F level. Missed: a still tick (28,528 cycles p95 against 16,000) and `road_tool.gd`'s remaining preview and frame state, so R2 stays open on those two (decision R2L-1); `ROAD-123` done ([record](roads.md#r2-judged-on-its-landing-bars-round-r2-l)).
- `ROAD-118` round JS1 (2026-11-17, branch `roadtools-js1`, for review): a junction beside a road end leaves the road end only its cap's metre instead of half the road, so a T fits 9.5 m from a dead end (17 m before); a stroke that turns a road end into a bend or junction re-checks the junction one road away; a junction that still does not fit names the place in the road tool ("Junction only 10.0 m from the bend; needs 17.0 m") and the debug report names the node, the road and the road an end lands on ([roads.md](roads.md#junction-spacing-road-118)).
- `ROAD-118` round JS2 (2026-11-17, branch `roadtools-js2`, for review): an empty joint (a straight joint of one road, nothing authored there) beside a junction that does not fit dissolves, its two roads joined into one, so the dump's attempts 1 to 5 build; occupied joints keep their place and the refusal names it; buildings and paint follow, undo restores bit for bit ([roads.md](roads.md#empty-joints-dissolve-round-js2)).
- `ROAD-118` round JS3 (2026-11-17, branch `roadtools-js3`, for review): a stub too short for its junction goes, its road end merged into the junction, unless a house fronts it; a stroke end within 8.5 m of a junction, bend or guarded road end on its road joins it (a T becomes a crossroads); crossings too close stay refused, naming the place ([roads.md](roads.md#stubs-go-and-stroke-ends-join-round-js3)).
- `ROAD-124` (2026-11-17, branch `road-124`, for review): a node the player never placed and its tool leaves without a road (a removed pocket's transition, the junction a ring replaces, a removed ring's node without an arm) is retired, a hole as a merged node is: out of the node grid and saved without a row (save format 122), so no stroke end snaps to it, live or loaded (the ring's junction came back into the node grid on a load before). A dissolved joint and a removed stub's road end already saved as aliases; a player's bulldozed road end stays saved and snapped to. Format 121 loads as before ([simulation.md](simulation.md#ids-are-saved-state-save-11)).
- `ROAD-125` (2026-11-17, branch `road-125`, for review): a road grid alignment record the refresh writes is one the load accepts: the refresh keeps or takes a curb frame only by the load's own curb rule, so a road prepended to a slanted line (JS2's attempt 5, whose game did not save) takes its own phase where the line's would not load; a frame key a hair off an axis is valid as `GridFrame::new` builds it; a dissolved joint's connection lanes go with it. Save format unchanged ([zoning.md](archive/zoning_cells_2026-12-17.md#persistent-straight-road-alignment-checkpoint)).
- `ROAD-118` round JS4a (2026-11-17, branch `roadtools-js4a`, for review): a stroke end whose cap touches another ground road joins it instead of building on top: onto a road's side it runs on along its own direction to the centreline and makes a T (the second dump's 14 overlapping ends; the 9-degree one is refused as `roads_overlap`), onto a bend's or junction's piece or a road end's cap it joins that node; the Roads snap no longer matters; an end on a road joins a node within its piece ([roads.md](roads.md#roads-that-touch-join-round-js4a)).
- `ROAD-118` round JS5c (2026-11-18, branch `roadtools-js5c`, for review): road ends make way along their own line: two road ends whose lines meet ahead of both make a corner there, both roads straight, the old road grown along its line; a stroke passing a road end's cap makes a T the same way; guarded ends keep JS5a's arc. A road edit's undo restores the zoning curb frames, and a grown road keeps its frames ([`roads.md`](roads.md#road-ends-make-way-along-their-own-line-round-js5c), [`zoning.md`](zoning.md)).
- `ROAD-118` round JS5d (2026-11-18, branch `roadtools-js5d`, for review): roads alongside are refused: a stroke whose side runs on top of a road with no end involved (alongside within the footprints, or crossing under 25 degrees) is refused as `roads_overlap` naming the road, the preview outlining the overlapped stretch; an end just past an oblique crossing ends at the crossing on its own line instead of moving to its square foot; the preview outlines a passed road end's T ([roads.md](roads.md#roads-alongside-are-refused-round-js5d)).
- `ROAD-118` round JS5e (2026-11-18, landed; the user approved the stills): the preview's join marks get their own look, the junction outline light cyan and a refusal's overlapped stretch a saturated red, 4 px solid, so they read on the hue's fill and on bare ground, day and night ([roads.md](roads.md#the-join-marks-own-look-round-js5e)).
- `ROAD-118` round JS5f / `ROAD-126` (2026-11-18, landed): junction arms and joins down to 20 degrees (the user's decision; it was 25): one shared constant for the validator's arm limit and the join rules; a 20 degree Y and T build, 15 degrees is refused naming the angle ([roads.md](roads.md#junction-arms-down-to-20-degrees-round-js5f)).
- `ROAD-118` round JS5a (2026-11-17, branch `roadtools-js5a`, for review): joins form the junction and nothing the player drew moves: the plan keeps every drawn point and adds a lead-in from the drawn end to the node the roads share (straight on to a road, or an arc tangent to the stroke into a node, at most the reach), replacing JS3's shear and JS4a's carry; chips stay on the drawn stroke ([roads.md](roads.md#joins-form-the-junction-round-js5a)).
- `ROAD-112` round UI2 (2026-11-16, branch `roadtools-ui2`, for review): where the draft meets a road at a right angle (the chip reads 90 degrees) the road tool draws the right-angle square in place of the corner arc, the chip just past its outer corner ([record](roads.md#right-angle-square-round-ui2)).
- `ROAD-112` round UI1 (2026-11-16, branch `roadtools-ui1`, for review): the road tool's guides from the user's in-game feedback: the zoning-depth guide thicker and opaque, a square lock for a branch from a road or node (captures within 8 degrees, holds to 12), an arc in the corner where the draft meets a road with its angle chip at the arc's middle, and alignment guides stronger with a 4 m reach and the two nearest within 12 m drawn faint before they capture ([record](roads.md#road-tool-ui-feedback-round-ui1)).
- `ROAD-116` (2026-11-16, branch `roadtools-pb`, for review): the road tool's cursor pick costs half what it did since round HU3 (30k p99 141-158 us against 284-313 us, below the 0.25 ms bar), with identical answers. HU3 moved the pick onto the shared graded query index, whose preparation of a ray's tile sorted every seam in reach and read nine tiles; it now sorts only the seams it lists and reads the one tile that answers ([record](roads.md#the-picks-graded-preparation-halved-round-pb-road-116)).
- `PARK-17` (2026-11-16, branch `park-17`, for review): after a load the building inspector and the parking panel list a rejected lot's reasons again; they were unsaved and empty until an edit revisited the building. The views now validate, on demand, a lot whose saved supply shows a rejection; the load is unchanged. Save format unchanged ([traffic](traffic.md#parking-in-a-save)).
- `PARK-15` (2026-11-16, branch `park-15`, for review): a load rebuilds the kerb blockers (the driveway and lot-entry gaps in kerbside parking) of every building on a road with a parking lane. Before, a load left none, so the first spawn, removal or completion beside a kerb-parked street after it laid that kerb with bays across the other buildings' driveways. Save format unchanged; `load_s` level ([traffic](traffic.md#kerbside-parking-lanes-park-05)).
- `PARK-16` (2026-11-16, branch `park-16`, for review): every road edit path now lifts its rebuilt lanes onto the roadbed before it derives the entrances along them and publishes the door parking lists, as `PARK-14` made the bulldoze do. An undo restores its roadbed (compiling and publishing it at once when its record kept none) and lifts before its doors and lists; the publication of the in-place edits and of a dense-terrain undo lifts before its entrance rebuild; a commit lifts right after its lane rebuild; the border connection lifts and rebuilds the entrance cache before its lists. On graded or curved roads a door could otherwise keep a kerb a rounding off, or a list or bay access stale, against what a load derives ([traffic](traffic.md#door-catchments-park-02)).
- `PARK-14` (2026-11-16, branch `park-14`, for review): bulldozing a road lifts its rebuilt lanes onto the roadbed before it derives the entrances along them and publishes the door parking lists. Before, both read unlifted lanes, so on graded or curved roads a door's walk times or kerb differed from what a load or the next building removal derives, and its list went stale. An undo of a road edit had the same order (`PARK-16`, fixed).
- `ROAD-119` (2026-11-16, branch `road-119`, for review): the junction lane editor's handles now run across each road in its lanes' order; forward lanes' handles were mirrored, so a player dragging from the left-hand handle edited the right-hand lane and got crossed rules. Saved rules were always stored by lane index and keep their meaning; only the drawing was wrong. An approach lane the rules leave without a turn is drawn orange ("no turn") and the Junction window warns ([roads](roads.md#the-turn-pocket-tool-round-r5b2)).
- `ROAD-120` (2026-11-16, branch `road-120`, for review): a junction lane rule edit (a dragged turn, a cleared lane, a right-click clear) now redraws its turn arrows and solid approach zones at once, also on a paused world, and the Junction window's lane warning follows it; before, the paint waited for the next road edit or undo. Found the same gap in the Road Properties class buttons: `ROAD-121` ([roads](roads.md#the-turn-pocket-tool-round-r5b2)).
- `ROAD-122` (2026-11-16, branch `road-122`, for review): making a road end a border connection can now be undone (Ctrl+Z takes back the connection and the 10 m it lengthens the road), and it rebuilds only the lengthened road's lanes, entrances and parking lists instead of every lane in the city; before, that whole rebuild renumbered every lane under the cars and walkers on them. Undoing a connection settles the freight crossing that border, as removing its road does ([roads](roads.md#in-place-cross-section-edits-road-80)).
- `PERF-28` round S3 (2026-11-16, branch `save-s3`, for review): a local lane rebuild (commit, bulldoze, undo, in-place edit, border connection) gives each rebuilt lane the id of the retired lane with its identity ([rule](simulation.md#ids-are-saved-state-save-11)), so edits that keep a road's lanes no longer grow the lane array (the busy starter town's edit sequence ends at 605 lane entries for 454 live lanes, `dev` 7,962); save format 121 unchanged. The id compaction is `PERF-29`.
- `SAVE-11`, `PERF-27` round S2 (2026-11-16, branch `save-s2`, for review): node, edge and lane ids are saved state (save format 121, [contract](simulation.md#ids-are-saved-state-save-11)): a game saved after road edits loads with the running game's ids exactly and continues as it (two game hours of agents and byte-equal saves after a split, a low-id bulldoze, an in-place edit, an undo and a border connection); retired lanes hold no state, so the walking proof holds after road edits; the parcels' storage order is kept too. Formats 120, 119 and 118 load as before; `SIM-02` fingerprints equal `dev`'s. Id reuse is round S3 (`PERF-28`).
- `SAVE-08`, `SAVE-09` round S1 (2026-11-16, branch `save-s1`, for review): save format 120 keeps three things a load used to start afresh: the freight request failures survive the load (`SAVE-08`), and the day's construction ledger and the buildings' daily input telemetry continue; formats 119 and 118 load as before, and a game that is never loaded runs as before (`SIM-02` fingerprints equal). `SAVE-09`'s id-dependent divergences move to `SAVE-11` (ids become saved state, round S2) ([simulation.md](simulation.md#save-bytes-road-68-k16)).
- `ROAD-121` (2026-11-16, branch `road-121`, for review): Road Properties' Ground / Bridge / Tunnel buttons and the border connection dialog now redraw the road at once, also on a paused world; before, the new bridge, tunnel or lengthened border road waited for the next road edit. Both edits publish through the same path as the lane rule and crossing edits ([roads](roads.md#in-place-cross-section-edits-road-80)).
- `SAVE-07` (2026-11-16, branch `save-07`, for review): bulldozing a road that buildings front no longer breaks saving. Those buildings kept the removed edge until their daily phase removed them, and a save in between failed with "bld edge missing"; every edit that deletes roads (bulldoze, ring removal, road commit, undo) now removes them itself after its attachment repair, as the stale-building cleanup would, and the save error names the building and edge. Road undo returns the road and paint, not the buildings ([building_allocator.md](building_allocator.md#stale-building-cleanup)). Found alongside it: `SAVE-10`.
- `SAVE-06` (2026-11-16, branch `save-06`, for review): bulldozing a border's last road no longer breaks saving. Every shipment naming the border, open or closed, kept its node, which the save drops with the road, so saves failed with "missing shipment border-node mapping" once no agent stood there; the edit (and a ring's build or removal, a road commit and undo) now cancels them as a building's removal does, refunding buyers and returning export cargo, and the save error names the shipment and node ([economy.md](economy.md#border-connections-and-physical-freight)). Found alongside it: `SAVE-07`, `SAVE-08`, `SAVE-09`.
- `PERF-25` part (a) (2026-11-16, branch `perf-25a`, not merged, for review): a construction site's lot is no parking supply and its door holds no list until the building is finished (the user's decision); completion publishes both, half a game minute past the site's whole construction hours so it never shares a frame with the hour's construction start. 30k 1x worst frames 7.24 → 4.99/5.21 ms, the 6 ms target met; 32x level; economy envelope within bands ([traffic.md](traffic.md#construction-sites-perf-25), [frame budget](simulation.md#frame-budget-perf-07)).
- `PERF-25` part (b) (2026-11-16, branch `perf-25b`, not merged, for review): a site's parking publication edits only the lists that can change and bounds each door's walking searches, and a site edit's parked cars are re-posed in parallel; every list and pose bit-identical. 30k 1x worst frames 8.35 → 7.24/6.64 ms, 32x unpreempted frames over 8 ms 8/6 → 1/1; the 6 ms target still misses on two spawn frames a day ([frame budget](simulation.md#frame-budget-perf-07)).
- `PERF-25` (2026-11-16, branch `perf-25`, measurement only, row open, for review): the 30k worst frames at minute 4 of the hour are not a spawn batch. One demand spawn starts there, and almost all of its 2.3-3.9 ms is the parking site publication of its lot (1.6-3.2 ms), which the removal frames at the same minute share; a cheaper publication is the next step ([frame budget](simulation.md#frame-budget-perf-07)).
- `SAVE-04` (2026-11-15, branch `save-04`, for review): bulldozing a road with cars on it no longer breaks saving. A car left with no lane within 30 m kept the removed road's edge, so every later save failed with "missing edge map"; the edit now drops it (node and position kept, as a load leaves them), the street handoff skips a removed road, and the save error names the agent row and edge ([traffic.md](traffic.md#recovery-park-02)).
- `SAVE-05` (2026-11-15, branch `save-05`, for review): bulldozing a piece of a road with a turn pocket no longer leaves a save that fails to load ("invalid or duplicate road grid alignment"). The removal now changes the road graph before it refreshes the zoning grid alignments, as every other road edit does, so the pocket piece left behind keeps a record of the road it now belongs to. Debug builds and tests refuse to write a save whose alignments the load would reject ([zoning.md](archive/zoning_cells_2026-12-17.md#persistent-straight-road-alignment-checkpoint)).
- `PERF-26` (2026-11-15, branch `perf-26`, for review): the 30k fixture city loads in 2.3 s instead of 8.7 s. The load check of saved roads against reserved cells now runs per road piece in parallel, the `ROAD-66` method, instead of one cell query per road triangle, and gives the same answer ([zoning.md](archive/zoning_cells_2026-12-17.md#loaded-reservations-and-boundary-precision)).
- `TRAFFIC-17` (2026-11-15, landed on `dev`, parameters as built, the 30k 1x worst frame on its own fixture city accepted as an exception): cars route around measured queues. A second car metric in the routing hierarchy adds each edge direction's smoothed lane delay to its free-flow cost; a quarter-hourly SIM-02 pure job recustomizes it, and only car routes read it (trip paths, replans, parking legs, the gridlock detour), so no economy quote reprices. Save format 119; format-118 saves still load, on free flow until the first adoption ([traffic.md](traffic.md#congestion-aware-car-routing-traffic-17)).
- `TOOLS-26` (2026-11-15, branch `tools-26`, for review; macOS re-confirmation pending): a touched but unchanged import source (`touch`, a checkout that only rewrites files) no longer stays "stale" for ever. A source newer than its `.import` counts as stale only when its content differs from the md5 Godot recorded at its last import; the touched sources are hashed in one batch, and `keep` sources are never stale ([check](debug.md#import-cache-check)).
- `TOOLS-25` (2026-11-15, on `dev`, confirmed on macOS): `./run.sh` no longer dies before Godot starts on macOS's `/bin/bash` 3.2: the import cache check leaked one process-substitution descriptor per asset until bash overran its own table; it now reads each `.import` with builtins and stats the sources in one batch ([check](debug.md#import-cache-check)).
- `CODE-33` round P1 (2026-11-15, branch `code-33`, for review): the Road properties parking toggle no longer aborts the game when its widening demolishes a building that a carried shipment starts or ends at. The in-place road edits (cross-section, pockets, roundabouts, class, crossing overrides, placement take) take their land inside the shared Rayon pool, so the agent remap after the removed carrier no longer reaches the disabled global pool under the core lock ([shutdown](debug.md#shutdown)). Round P2 adds the lexical gate test (Rayon entries only inside pool-entry closures, a shrink-only list of today's 127 bare functions plus 3 counted waivers); round P3 makes 24 edit-reachable functions (remaps, entrance derivations, routing sweeps, grids, load checks) enter the shared pool themselves, bit-identical in the `SIM-02` envelope (list 103 functions); round P4 does the same for 82 economy functions, bit-identical again (list 21 in-pool-only functions).
- `ROAD-112` round GS (2026-11-15, branch `roadtools-gs`, for review): with the zoning grid snap on, hovering an existing road snaps to its centreline at the grid-aligned positions where a branch's curb lands on a cell line, instead of anywhere along the road ([rule](roads.md#drawing-and-placement-road-63)).
- `ROAD-112` round GS2 (2026-11-15, branch `roadtools-gs2`, for review): with the zoning grid snap on, a road started on an existing road, node or chain now snaps its end to whole cells exactly as one started in a cell (guide lines no longer shadow the grid; one grid rule, [table](roads.md#road-tools-road-112-road-113)).
- `ROAD-112` round HU (2026-11-14, branch `roadtools-hu`, for review): a stopgap while the preview terrain lags (T27 (d); the fix stays `TERRAIN-14`): a translucent hue marks a road draft's footprint (blue valid, amber checking, red and hatched refused), on the higher of the road and the ground (over a cut, on the grass above it), on the ground under a bridge, as an outline on the ground over a tunnel; hills, trees and buildings in front hide it ([record](roads.md#footprint-hue-round-hu)). Round HU2 (2026-11-15, same branch): the hue is the preview's own pieces the draft runs over (kerbs, sidewalks, junction corners, end caps), every point 5 cm over both the road surface and the source terrain; the published graded surface is not read yet (915 ms a pose through the snapshot, decision HU2-1) ([record](roads.md#footprint-hue-on-the-drawn-pieces-round-hu2)). Round HU3 (2026-11-15, branch `roadtools-hu3`, for review): the road tool's view shares the simulation's graded query index, and the hue reads the drawn graded surface (existing roads' cuts and fills included) at about 0.2-0.3 ms a pose ([record](roads.md#the-hue-reads-the-drawn-graded-surface-round-hu3)). Round HF (2026-11-16, branch `roadtools-hf`, for review, `ROAD-123`): the hue's build read the drawn ground as point queries (5.5-10.9 ms a pose on the preview rows); it now reads the lattice block by block, each point once, the mesh bitwise unchanged, 2.8-4.5x faster; the cross rows are back within the pre-D library's on-time distribution ([record](roads.md#the-hues-build-bounded-by-its-footprint-round-hf-road-123)).
- `ROAD-112` round CT2 (2026-11-14, branch `roadtools-ct2`, for review): with Continuous on, a Straight or Curve stroke whose first click lands on an existing road (mid-span, a junction or a dead end the tool did not just build) aims freely instead of being held along that road; only the end of the stroke just built carries its direction, in every mode ([record](roads.md#continuous-carries-a-direction-only-for-a-chained-start-round-ct2)).
- `ROAD-112` round CT (2026-11-14, branch `roadtools-ct`, for review): with Continuous on, an S-curve or a freeform draft built after another road continues from its end in the same direction (the S-curve skips its "start direction" click; freeform's first span leaves along the road), and switching mode at the chain's start keeps the chain ([record](roads.md#continuous-chains-for-the-s-curve-and-freeform-round-ct)).
- `ROAD-112` round SC (2026-11-14, branch `roadtools-sc`, for review): the S-curve shows its road from the first click (a line to the cursor, then the curve through the start direction, then the S-curve), and the S-curve and the simple curve show a hint chip naming the next click ("Click to set the start direction", "Click to set the end direction", "Click to place the end") ([record](roads.md#s-curve-preview-and-step-hints-round-sc)).
- `ROAD-112` round H2 (2026-11-14, branch `roadtools-h2`, for review): the road tool shows how high or deep each end of a draft is: an end off the ground gets a line down (or up) to the ground under it with a ring on that ground, and a chip with its signed height and what it is built as ("+6.5 m bridge", "-10.0 m tunnel", "-3.0 m cut"); the ground is the one the automatic bridge/tunnel split reads, so an end over a lower road measures from that road ([record](roads.md#height-display-round-h2)).
- `ROAD-112` round I (2026-11-14, branch `roadtools-i`, for review): each end of a road draft has a height handle (a grip above the end; drag it up or down in 0.5 m steps, or PageUp/PageDown on the active one; an end on a road is locked to it). A raised or lowered end, or Straight grade (T, the checkbox that replaces the tunnel toggle), runs the road on a straight grade that Rust cuts into ground, bridge and tunnel strokes, previewed as one stroke or a batch and built as one undo step; a lowered end on flat ground ramps down in a cut into a tunnel portal. Details in [`roads.md`](roads.md#height-handles-and-graded-drafts-round-i).
- `ROAD-112` round G1 (2026-11-14, branch `roadtools-g1`, with fix round G1b landed on `dev` over round N by round LG1): a draft that becomes several strokes (automatic bridges and tunnels) previews in two tiers: every pose checks each stroke as the hover does and draws a ghost ribbon with exact cost and length; while the pointer rests the exact pieces build one stroke a frame and replace the ghost, and a click then commits those plans. Batches are capped at 40 strokes and 8 km (`batch_too_large`). The stroke profile now travels inside the preview request. Round G1b (2026-11-14, branch `roadtools-g1b`, for review) builds the accepted batch's exact pieces over the next frames, one share of the batch a frame, so no frame costs more than a single stroke's preview ([record](roads.md#batch-preview-round-g1)).
- `ROAD-112` round V (2026-11-14, branch `roadtools-v`, for review): the road tool's lines are thick on screen and drawn over the terrain (the stroke solid, every guide line one dashed look), the HUD is label chips on the geometry (lengths, radius, angles, grade, cost, bearing, design speed; no upkeep), with zoning-depth guides, alignment guides from their source, the grid snap's curb lines, and a hint plus clickable Build / Cancel chips for an open freeform draft. Round V2 (2026-11-14, branch `roadtools-v2`, for review) puts round V onto `dev` over rounds G1, G1b and I, draws the batch ghost in the same look, moves every chip's text and the road refusal texts into Rust (one place for the strings), and meets the 0.2 ms per-frame overlay bar at p95 ([record](roads.md#lines-labels-and-guides-restyle-round-v)).
- `ROAD-112` round N (2026-11-14, branch `roadtools-n`, for review): the road options panel gains S-curve (four clicks, two arcs meeting tangent; the tighter arc is judged, both radii and every piece's length are in the frame for the coming restyle) and Freeform (clicked nodes of Bezier spans, then an edit phase: drag nodes and handles, Ctrl breaks a joint, Enter or a click elsewhere builds, Esc or right-click drops it); the road chunk renderer and the road tool take their holds from the Rust rule `RoadDrawHolds` ([`roads.md`](roads.md#s-curve-and-freeform-with-edit-before-build-round-n)).
- `ROAD-112` round E (2026-11-14, branch `roadtools-e`, for review): the road options panel gains the snapping toggles (roads, guide lines, zoning grid) and steps (angle lock, length step), sent to the Rust session and re-sent whenever the tool is switched on; the radius check now reads a flattened arc's radius exactly, so a curve at or above the illegal radius is never refused and the tool refuses exactly those below it ([`roads.md`](roads.md#snapping-options-and-the-radius-reading-round-e)).
- `ROAD-112` round G2 (2026-11-14, branch `roadtools-g2`, for review): T65 option (c). The drag probe's last background frames (`kuopio_03` attempt 8) were steps between the published graded terrain's road cut and a pose's rebuilt junction; while a pose replaces published pieces, the published tiles meeting them now draw their cut ground behind every drawn surface, so the ground shows exactly where the background showed, without holding the road (Kuopio's 39 strokes: 0 of 6,138 frames show the background against the control's 17 of 6,146, the same session). The road drawing holds' rule moves to Rust (`RoadDrawHolds`); its GDScript call sites change after round E ([`terrain.md`](terrain.md#t65-option-c-the-backstop-under-a-replaced-road-road-112-round-g2-2026-11-14), [`roads.md`](roads.md#the-terrains-cut-under-a-replaced-road-round-g2)).
- `ROAD-112` round D (2026-11-14, branch `roadtools-d`, for review): every road tool mode runs on the Rust session; Curve is the exact simple curve (three clicks, the arc tangent to both legs), Continuous starts a stroke along the road or chain it leaves, gizmos (centreline, tangent legs, handles) and a HUD of Rust's numbers (length, angle or bearing, radius and design speed, grade, cost and upkeep, warnings); the GDScript `Curve3D` path and its cursor query are deleted; a curve the radius check would refuse is refused before the preview ([record](roads.md#curves-gizmos-and-hud-record-round-d)).
- `ROAD-112` round H (2026-11-14, branch `roadtools-h`, for review): every road stroke carries a profile (follow ground, held ground, bridge, tunnel; the tunnel toggle becomes one of them), and a draft whose ends are raised or lowered is cut along its grade line into ground, bridge and tunnel strokes that commit as one batch and undo as one step; no tool UI until round I, today's strokes unchanged ([record](roads.md#heights-and-automatic-bridges-and-tunnels-round-h)).
- `ROAD-112` round C (2026-11-14, landed on `dev`): straight road strokes run on the Rust road tool session (cursor, snapping with guide lines on by default and the 45° magnet gone (U2), chain, preview and commit); `road_tool.gd` forwards input and shows the frame; committed products bitwise the control's on Kuopio's 39 strokes and the gameplay fixtures; curves keep the GDScript path until round D; the external-connection prompt moves to the committed acknowledgement.
- `ROAD-112` round B (2026-11-14, landed on `dev`): the road tool's Rust session core (pick, snapping precedence, straight, simple and complex curve modes, chain rules, HUD numbers, `nodes/sim/road_tool/`), not wired yet; a cursor ray that misses the roads no longer walks the roadbed index under the ground to the far side of the city. The pick's remaining cache growth with city size is `ROAD-116` ([record](roads.md#session-benchmark-round-b)).
- `ECON-29` and `TRAFFIC-37` round FSTRAND (2026-11-13, landed on `dev`): a family moving in whose new home a road, the player or redevelopment demolishes becomes an unhoused household at once (the owner's rule): no longer "moving in" forever, it waits for a home through the housing queue or leaves by the exit rules, and older saves load such a family the same way ([arrival](demand.md#household-admission)). Walkers standing with no route (stranded, or waiting for a home) keep their place but no longer block the sidewalk: the walkers behind pass ([walkers](traffic.md#walkers-follow-their-routes-sidewalks-road-74)). The owner's dump replayed: 3 of the 5 families housed within a game day, the other 2 left by the exit rules with no home free; the 77 walkers queued behind them moved on. Timing level F: 30k 1x level; 30k 32x level on one shared prepared city at landing (worst unpreempted frame +0.2 %, mean -1.7 %); landed on `dev` 2026-11-13.
- `TOOLS-22` (2026-11-13, branch `stream-t22`): the test guard's refusal ends Godot with `_exit(3)` instead of `std::process::exit(3)`, skipping the C++ teardown that crashed under load (exit 134 in 1,012 of 9,695 loaded runs before, none in 9,969 after) ([guard](debug.md#godot-test-guard)).
- `TOOLS-19` part 2 (2026-11-12, branch `stream-g2c4`): a test script, benchmark or probe started in the player's real profile exits with status 3 before any script runs ([guard](debug.md#godot-test-guard)); the graded drag probe has a tracked runner that fails loudly (`tools/graded_drag_probe.py`, `TERRAIN-23`).
- `TOOLS-19` part 1 and `TOOLS-20` (2026-11-12, branch `stream-tl1`, landed on `dev`): every scripted Godot run (tests, benchmarks, probes, imports) goes through `tools/godot_isolated.py`, an absolute throwaway profile that refuses a relative or home XDG path ([guard](debug.md#godot-test-guard)); the stream benchmark's verdicts are tracked subcommands, `series` (C B B C in one lock), `compare`, `digests` (equal, band or different; the benchmark records the level rule's ends) and `stills` ([tools](terrain.md#stream-benchmark-perf-23)).
- `TOOLS-16` (2026-11-10, landed on `dev`, open until the packages are tried on a Mac and on Windows): release builds. Every push to `main` builds Linux, Windows and macOS packages on GitHub Actions, smoke-tests Linux and (under Wine) Windows by starting both bundled worlds without the build checkout, and publishes a GitHub Release `vYYYY.M.N`; `dev` never does. Saves record the release version as `game_build` and the main menu shows it (`dev` for a checkout). Two full runs passed on the test branch. See [`release.md`](release.md).
- `TOOLS-15` (2026-11-10, landed on `dev`): an exported game can start a city. The first trial export found three blockers: the economy, demand and zoning tuning files were read from the build machine's checkout (now compiled in), and the bundled packs, walker VAT set and car models were read as raw files that export does not ship (now imported as `keep`). See [`TOOLS-15`](roadmap.md).
- `TRAFFIC-32`/`33`/`34` round STUCK2 (2026-11-10, landed on `dev`): a car whose road route to its booked bay is cut off releases the booking and parks in the nearest bay it can reach (the driver walks on), else drives home, else waits at a lane's end and retries home on the stranded walkers' backoff; a parked driver with no walk on drives home or stays in its bay. It never stands in a junction. A parking leg's failure now logs one `events` line with that outcome, and a car with no lane stands at speed 0 ([recovery](traffic.md#recovery-park-02)).
- `TRAFFIC-31` round STUCK (2026-11-10, landed on `dev`): a car left standing at a junction's node by a road edit that cut its route no longer stays there for good once the road is back. A parking leg's recovery planned only from a lane, so its retry never found one; it now plans from the node, as the replan gate does, and the car drives on ([recovery](traffic.md#recovery-park-02)).
- `ROAD-111` round R111 (2026-11-10, landed on `dev`): manual road node moving is removed from the game (the user: "it has not worked in ages"): the move tool, its M shortcut, its bridge calls and core paths and the `pending_demolition` reason are gone, so its away-and-back drift is moot ([`roads.md`](roads.md#land-taken-by-road-edits-zone-09-zone-10)).
- `ALLOC-05` round A05 (2026-11-10, landed on `dev`): Godot's queries, overlays, previews, inspectors and the render snapshot ready only the site part of a stale building index, so when Godot asks never changes the simulation's order lists; the simulation's own readers rebuild them where a headless run does. No day had diverged on `dev` (the frame's start rebuilt first), but the state between frames depended on the pointer. Level F level with `dev`, products bitwise equal ([indices](building_allocator.md#indices-and-vacancy-rules), [Busy Core](debug.md#busy-core)).
- `CODE-25` round C25 (branch `code-25`, 2026-11-09, not landed): no click is lost while the simulation thread holds the core. Clicks, releases and stroke starts in every tool resolve their own point and wait for the core, and a waiting call gets it when the frame in progress ends (a turnstile; before, back-to-back frames starved it up to 0.6 s); hovers keep their last answer instead of clearing ([Busy Core](debug.md#busy-core)).
- `ECON-28` round `E4` (branch `econ-28` on `dev` `e7787837`, 2026-11-09, not landed, for the user's review): every gate passes. The labour-intensive mine case keeps its assertions on a one-street town (44 homes), where the mine loses in every applicant draw instead of breaking even near the two-street town's 128 working adults; the scarce-labour expansion warms up for 30 days instead of 365; the behaviour envelope is re-recorded and the perf fixtures are republished at revision v8 ([`economy.md`](economy.md#econ-12-growth-scenario), roadmap `ECON-28`).
- `ECON-24`, `PARK-11`, `ECON-28` round `E3` (branch `econ-28`, 2026-11-09, not landed): a sales-scaled store whose sales land exactly on a whole crew staffs one refill worker above them, an ordinary funded job the calendar charges, so its shelf recovers ([`economy.md`](economy.md#funding-census-econ-17)); a road edit that drops the plan of a car pulling into its bay ends the pull-in in the bay instead of at the door, latent on `dev` ([`traffic.md`](traffic.md#edits-and-towing-park-01-park-05)). The scarce-labour expansion's warm-up sweep is clean and the two-year growth test passes; the branch still stops on the labour-intensive mine case, whose expected loss depends on its town's applicant draw (user's decision, roadmap `ECON-28`).
- `ECON-28` round `E2` (branch `econ-28`, 2026-11-09, not landed): admission offers each vacancy the family the workforce calendar credited it with, an arrived family leaves the pending count at once, the planner reads a store job its census funded before the store's phase, and the calendar charges the store labour of shoppers no census funds yet (pending arrivals, families after the census's copy, families with a wageless adult). Growth changes in every growing city (perf fixture revision v8). The scarce-labour expansion no longer ends short at any warm-up from 10 to 200 days, but keeps its 365-day warm-up until the parking assertion two warm-ups hit is fixed (`PARK-11`). **Stopped at the gate, not landable:** the changed towns fail two existing tests, the two-year growth town on `ECON-24`'s knife edge (exactly 160 residents) and the labour-intensive mine case, which now has the workers to profit ([`roadmap.md`](roadmap.md) `ECON-28`). [`demand.md`](demand.md#workforce-calendar).
- `PARK-01`, `PARK-02`, `PARK-05`, `ROAD-109` landed on `dev` (2026-11-07, save format 118), with `ECON-23`, `PARK-08`, `PARK-10`, `PERF-15`, `TRAFFIC-29` and `TRAFFIC-30`, the rounds below marked not landed. The landing's one timing session ran the branch only: `dev`'s figures are round M7c's from the same boot and binary, as `dev` had no commits since the work began. 30k 1× passes `PERF-07`; 30k 32× misses on 2 to 4 building-change frames a run, up to 9.33 ms with walkers' pose out, inside the exception the user accepted (`PERF-17`); 100k 1× reads 12.2 ms against `dev`'s 18.2 with 3.2 to 4 times the frames over 8 ms (`PERF-09`). `perf_contract_day`, `PERF-06` and the K22 commit, at most 15.9 ms, hold. The envelope gate passes, its 14 days byte-identical to round M7c's tree, and the Kuopio and 100k connector sweeps read 0 failing ([simulation.md](simulation.md#parking-frame-and-load-acceptance-park-02)).
- `PARK-10`, `TRAFFIC-30` round M8 (branch `port-park-merge`, 2026-11-07, not landed): undoing a road commit keeps its bays and its kerb cars. The undo reattaches the buildings a split moved before it reads their parking, and a stored car no border reaches is towed into a free bay, so a city with no border gets its cars back ([edits and towing](traffic.md#edits-and-towing-park-01-park-05)). A car whose plan is cleared on a junction connector replans from the end of the road the connector leads onto, not from the junction, and 60 days at 10k read 0 trip failures. The user accepted `PERF-07`'s miss at 30k 32× for this merge (`PERF-17`); `PERF-15` is done; 100k 1× stays with `PERF-09` ([acceptance](simulation.md#parking-frame-and-load-acceptance-park-02)). Not timed in this round: the landing's session reads it.
- `PARK-02` round M7c (branch `port-park-merge`, 2026-11-07, not landed, no code): the final timing session on the combined tree. `PERF-06`, `perf_contract_day`, the K22 commit and the locality check pass against `dev`; job reach within 900 s reads 82.6%. `PERF-07` misses: 30k 1× is one frame of 8.0 to 8.5 ms, under 8 with walkers' pose out; 30k 32× keeps 2 or 3 building-change frames a run up to 9.51 ms with pose out, which blocks by the user's rule; 100k 1× fails as `dev` does (`PERF-09`) with four times the frames over 8 ms. The envelope gate passes, not re-recorded, 23 notes. New rows `PARK-09`, `PARK-10`, `PERF-16`, `CODE-19`, `CODE-20`, `TRAFFIC-30`; the four acceptance headings are filled.
- `TRAFFIC-29` round M7b (branch `port-park-merge`, 2026-11-07, not landed): a driver whose trip is taken on the way turns at its lane end for its home, with its car, or parks and walks; one with no home goes on to where it was going. An agent on its access path finishes the leg, and a load repairs only rows with invalid saved references, so the orphan repair and its four guards are gone. The 10k fixture is one block wider through its own fallback, a grid left under 2% spare homes, fixture revision 7 ([recovery](traffic.md#recovery-park-02)).
- `PARK-08` round M7a (branch `port-park-merge`, 2026-11-07, not landed): rounds M6a, M6b and M6c combined on one branch. A load leaves an agent on a parking leg to its recovery: the orphan repair took a car waiting at a lane end for a timed retry for an orphan, in the slot the retry fired, and sent it home. The 100k fixture prepares again ([recovery](traffic.md#recovery-park-02)). Found `TRAFFIC-29`: a driver whose job ends on the way never arrives, on `dev` too.
- `PARK-02` round M6a (branch `port-park-merge`, 2026-11-07, not landed): door catchments no longer stall the sim thread. A rebuild derives each bay's walking and economy ends once and runs its searches on a compact foot-lane graph; a site edit updates only the doors a changed bay enters or leaves; a road commit leaves its parking to the frame after it, whose routing hold reads nothing in between. Moving it also fixes a merge bug: the rebuild ran before the commit's entrance update, leaving lists a load would not rebuild ([`traffic.md`](traffic.md#door-catchments-park-02)).
- `PERF-15` round M6c (branch `port-park-m6c`, 2026-11-07, not landed): a commute longer than the morning leaves the evening before at its true minute, or at once if that has gone by, instead of stopping at 00:00, so the midnight burst is gone ([schedules and departures](economy.md#schedules-and-departures)). The load warm of round M6b is removed. 30k 32x still misses `PERF-07` by 1 or 2 frames a run, and the 100k fixture no longer prepares (`PARK-08`).
- `PARK-02` round M6b (branch `port-park-m6b`, 2026-11-07, not landed): the parking commit's routing runs on every worker ahead of the serial walk, a block of candidates at a time, and the walk takes an answer only to the question it has just formed; network legs stay between ticks in one `SharedNetworkQuotes`, which the economy's resident quotes and the commute estimates read too, and a load prices the departures due within a minute. Each worker's route scratch is prepared at load, pose chunks are 256 agents. Products bit-equal to the round before ([the parking tick](traffic.md#the-parking-tick-park-02)). The midnight burst of `PERF-15` still takes two 30k 32x frames past 8 ms.
- `ECON-23` round M1c (branch `port-park-merge`, 2026-11-06, not landed): job choice holds a wage to the essentials admission priced the family against, so a family takes a job that carries it while one is open. An economy bug that also exists on `dev`, found through `growth_scenario` on the parking merge; cities without parking change. [`economy.md`](economy.md#agents-supply-labor).
- `ROAD-62` round R7d (branch `port-r7d-entry`, 2026-11-06, landed on `dev` 2026-11-06): every roundabout entry has a B5 + D2 pole on the right and a give-way triangle row across its lanes, at the mouth where its cars stand, just outside the zebra; a road between two neighbouring ring nodes now says why it refuses. See [`roads.md`](roads.md#roundabouts-road-62).
- `ROAD-62` round R7c (branch `port-r7c-giveway`, 2026-11-06, landed on `dev` 2026-11-06): cars entering a roundabout give way to the ring, in the lane-end hold, the entry claim and the gridlock check through one test on last tick's buckets; a populated 10k day and its 4-Lane variant with 8 rings run with 0 saturated cycles and 0 trip failures, at about half the ring-free deliveries, nearly all of it the ring on the border trunk ([give-way](traffic.md#give-way-on-entry-to-a-roundabout-road-62)).
- `ROAD-62` round R7b (branch `port-r7b-tool`, 2026-11-06, landed on `dev` 2026-11-06): the roundabout tool: a "Roundabout" button in the Roads menu and key O build a ring on empty ground or in place of a junction, with a Diameter row and `[` `]`, an outline preview that is the commit's verdict, one undo and the ring's build cost. A road drawn onto a bare ring takes the place of a bare node near it, so an ordinary crossroads joins in any order, and the bulldozer removes a ring whole, the arms staying as road ends ([Roundabouts](roads.md#roundabouts-road-62)).
- `ROAD-62` round R7a (branch `port-r7a-ring`, 2026-11-06, landed on `dev` 2026-11-06): the roundabout's ring on the graph, without a tool yet: ring edges hold their circle, a plan builds a ring on empty ground or in place of a junction with 1 m tangent leads at its nodes, each ring node lays out as an ordinary junction, a stroke joins a ring from outside and splits it on the circle, every ring lane may leave at every arm, and the ring's sidewalk is on the outer side only. Save format 117 ([Roundabouts](roads.md#roundabouts-road-62)).
- `ROAD-107` round S1 (branch `port-s1-sidewalks`, 2026-11-05, landed on `dev` 2026-11-06): a road can have its sidewalk on one side only, in the model: the edge stores which sides have one, the roadbed draws a sidewalk on those sides and the shoulder on the others, walkers get lanes only on the sidewalk side, a one-sided arm has no zebra, and a building on the shoulder side is reached by car only. Save format 116. Every road built before has both or none and is unchanged. See [`roads.md`](roads.md#one-sided-sidewalks-road-107).
- `ROAD-107` round S2 (branch `port-s2-sidewalk-ui`, 2026-11-05, landed on `dev` 2026-11-06): the player can draw one-sided roads: the road builder has "Left sidewalk" and "Right sidewalk" checkboxes, its warning names the side whose buildings are reached by car only, Road Properties matches a road's sides and adds or removes one in place with undo, and a replayed attempt keeps the side.
- `ROAD-109` round M4b (branch `port-park-m4b`, 2026-11-06, lands with `PARK-02`): a building stands on a side of a road that has a sidewalk. A side without one makes no cells and takes no parcel, zoned or placed building; a sidewalk under a door cannot be removed by an edit, a type change or an undo; M4's car-only door code is gone ([zoning](zoning.md#road-no-build-flag)).
- `ROAD-95` round R5d3 (branch `port-r5d3-buildings` off `port-r5d1-zoning`, 2026-11-05, landed on `dev` 2026-11-05): buildings on a pocket road front their own curb. On the side a pocket widens a building used to stand its paving across the sidewalk and its pad 0.12 m low at road level, and on the side it keeps no house grew; now both curbs build as on a plain road, and adding, resizing, removing or undoing a pocket keeps the houses beside it on their curb. Also fixed a debug-build panic loading the user's save (`TERRAIN-19`, a `dev` terrain query bug, not pocket related). See [`roads.md`](roads.md#the-pocket-edit-round-r5a2).
- `ROAD-95` round R5d1 (branch `port-r5d1-zoning` off `port-r5-pockets`, 2026-11-05, landed on `dev` 2026-11-05): zoning cells around turn pockets, after the user's report that zoning broke when they made pockets. A pocket road's cells now look like a plain road's: both of its curbs carry cells from the true kerb, the side a pocket does not widen keeps its cells straight through the hidden transition, the grid along the road and on the cross roads keeps its phase through every pocket edit, and removing a pocket or undoing gives the original cells back. Only the cells under the widened road and its taper are lost. Saves with pockets made before this round fail to load. See [`zoning.md`](archive/zoning_cells_2026-12-17.md#turn-pocket-pieces--road-95-round-r5d1).
- `ROAD-106` (branch `port-r5-pockets`, 2026-11-05, landed on `dev` 2026-11-05): the 2-Lane Road (50 km/h) has its dashed centre line (40 km/h or less stays unmarked); the centre line is solid white on undivided roads with several lanes one way and beside a left turn pocket.
- `ROAD-105` (branch `port-r5-pockets`, 2026-11-05, landed on `dev` 2026-11-05): the Cul-De-Sac tool, a placeholder that did nothing, removed from the Roads bar, key C and the Rust API.
- `ROAD-95` round R5d2 (branch `port-r5-pockets`, 2026-11-05, landed on `dev` 2026-11-05): a road can again be joined to the far end of a road with a turn pocket; the stroke check no longer mistook another pocket's transition, with one arm in the stroke's excerpt, for a split one. The Junction window's row highlight no longer flickers as the cursor crosses a row's controls. Pocket lanes of 40 m and longer carry a second arrow set where they begin. The Junction window's pocket length can be stepped with its arrows again, or typed.
- `ROAD-95` round R5c2 (branch `port-r5-pockets`, 2026-11-05, landed on `dev` 2026-11-05): turn pockets are edited from the junction (the user's decision after trying R5). A junction click in the select tool opens a Junction window beside the click with one row per incoming car road, clockwise from north ("From west · 2-Lane Road"): Left / Right (a side the road cannot carry disabled with its reason), the length from the junction, Rust's verdict and "Apply (+N)"; the hovered row's road is highlighted from the junction, Ctrl+Z undoes with the window open, and the rows stay on the junction after every edit or undo. Road Properties' pocket section is gone. Rust gained one read-only call, `get_junction_pockets`; no simulation change. Stills C2 await the user. See [`roads.md`](roads.md#the-turn-pocket-tool-round-r5b2).
- `ROAD-95` round R5c1 (branch `port-r5-pockets`, 2026-11-05, landed on `dev` 2026-11-05): left turn pockets on every undivided two-way road, not only on one-way roads or beside a wide raised median. The road widens by one lane on the oncoming side: the through lanes drive straight on, the pocket lane opens beside the centre line and the oncoming lanes and their kerb move out by a lane across the hidden transition. A right pocket still widens the right side, both pockets both sides; divided and one-way roads are unchanged. Roads without pockets are unchanged; stills await the user. See [`roads.md`](roads.md#left-pockets-on-two-way-roads-round-r5c1).
- `ROAD-95` round R5b1a (branch `port-r5-pockets`, 2026-11-05, landed on `dev` 2026-11-05): right turn pockets on divided roads. A right pocket's transition is laid out, and its node piece now carries a raised median through between its mouths (no nose on either side; the asphalt either side triangulated as before, the median's tops and curb faces a constant strip); a left and right pair on one divided approach narrows the median across the piece. Painted medians are accepted, the hatching ending in chevrons either side. Every other node and span is bitwise unchanged; the Turn pocket section offers Right beside a median. Stills await the user. See [`roads.md`](roads.md#right-pockets-on-divided-roads-round-r5b1a).
- `ROAD-95` round R5b2 (branch `port-r5-pockets`, 2026-11-05, landed on `dev` 2026-11-05): the Turn pocket tool. With one road selected, Road Properties shows a "Turn pocket" section for the road's end nearest the click, highlighted on the road and named by its junction's direction ("towards north-east"): Left and Right check boxes (a side the road cannot carry is disabled with its reason), the length from the junction (20-300 m, default 60 m), Rust's verdict line and "Apply (+N)"; Ctrl+Z undoes. Also a fix of the road chunk timing R5a3 left open: two hot leaves of the roadbed's height queries are now inlined whatever rustc's codegen partition, so a chunk emit runs about 46% faster on a plain road (49% divided), products unchanged. Stills C await the user. See [`roads.md`](roads.md#the-turn-pocket-tool-round-r5b2).
- `ROAD-95` round R5b1 (branch `port-r5-pockets`, 2026-11-05, landed on `dev` 2026-11-05): left turn pockets on divided roads. A left pocket takes a lane of a raised median at least 3.8 m wide, so the road keeps its footprint and both kerbs: the median continues through the hidden transition without a nose, narrows straight over 12 m to a stub of at least 0.3 m, and the pocket lane forks off the inner through lane beside it (arrows L / S / S+R). Narrower or painted medians are refused with their own reason; a right pocket beside a median stays refused. Every existing divided road draws bit for bit as before. Stills B for the narrowing (D3) await the user. See [`roads.md`](roads.md#left-pockets-in-a-median-round-r5b1).
- `ROAD-95` round R5a3 (branch `port-r5-pockets`, 2026-11-05, landed on `dev` 2026-11-05): turn pockets in traffic. A 2+2 road whose junction approach has a pocket now prepares the turn before the fork: the pocket edge is too short to change lanes on, so the base road's lanes are flagged for the junction's turn (solid zone before the transition) and the car's lane choice targets the lane that forks into it; without it the 10k 4-Lane city with 11 trunk pockets missed 9,982 turns a day, with it 19 (control 10), with no gridlock and more deliveries. A pocket lane's outer 1.75 m no longer renders as a gravel shoulder. New `pocket_chunk_emit_only` benchmark row; stills A for the taper (D2) and its paint (D13) await the user. Roads without pockets draw and drive exactly as before (products and the economy envelope byte-identical), but the plain road chunk benchmark row runs 3-7% slower, unattributed (open, before landing). See [`roads.md`](roads.md#pockets-in-traffic-round-r5a3).
- `ROAD-95` round R5a2 (branch `port-r5-pockets`, 2026-11-04, landed on `dev` 2026-11-05): the turn pocket edit, without its Road Properties section yet. A road end gets a pocket, a longer or shorter one (the hidden transition node moves), other roles or none (the pair joins back into one road) through one in-place transaction whose preview is its commit, with an undo that restores the pair's buildings; widening checks and zoning cells read the pocket edge's own carriageway axis. Strokes onto a pocket, and lane or class edits of a pocket edge, are refused. Godot calls `get_road_pocket`, `preview_road_pocket`, `set_road_pocket`. Also `ROAD-103`: a stroke splitting an arm of a junction with turn rules kept the rules on the wrong half. Roads without pockets are unchanged. See [`roads.md`](roads.md#the-pocket-edit-round-r5a2).
- `ROAD-95` round R5a1 (branch `port-r5-pockets`, 2026-11-04, landed on `dev` 2026-11-05): the turn pocket model, without an edit or tool yet. A pocket edge (`Edge::pocket`) carries one extra lane for one turn, split off its base road at a hidden `LaneTransition` node; a kerb pocket moves only its own kerb, the base road's lanes keep their offsets, the transition tapers the pocket side (D4) and has no crossing, the pocket lane serves its turn alone (the base rule when the turn is gone) and the through lanes keep their rank across the transition. Plain lane-count changes are unchanged. Save format 115 (two `network_edges` columns, node type 6); Kuopio re-recorded. Roads without pockets are bitwise unchanged. Also a homeless walker whose job ends on the way is now counted in the stranded report's "waiting for a home" (report-only). See [`roads.md`](roads.md#turn-pockets-road-95).
- `TRAFFIC-24` and `SAVE-03` done (round T24, branch `traffic24-walker-home`, 2026-11-04, not landed): a walker whose trip is taken from it on the way (its job ends mid-walk) and that has a home now plans home from its lane end and walks home, instead of waiting there for good with walkers queued behind it; one with no home still waits for rehousing. The 100k lane audit drops such waiting walkers from 24-26 to 0 (29 walked home); the `SIM-02` envelope and determinism pass, its day records differing from the first walker to take the new path. The save loader also keeps an indoor agent's failed-departure retry timer (`BUILDING_REPLAN_DELAY_S`) instead of zeroing it, so a game loaded mid-backoff retries at the same tick. See [`traffic.md`](traffic.md#walkers-follow-their-routes-sidewalks-road-74) and [`entrance_and_exit.md`](entrance_and_exit.md).
- `ROAD-75` round R4b (branch `port-r4b-arrows`, 2026-11-04, not landed): selective turn arrows from the graph-only lane use (`lanes::approach_arrow_masks`: an approach with a lane choice paints each lane's default movements, a whitelisted lane its listed ones), a filled European road-marking arrow (style A, the user's choice) draped on the span sections, one per lane 12 m back from the marking range's end; a lane rule edit now repaints its node's arms (the solid zone had the same gap). Godot `road_turn_arrows_test`. 1+1 and uniform paint bitwise unchanged ([roads.md](roads.md#finnish-road-surface-and-markings-road-56)).
- `PERF-13` done (round P13, branch `perf13-save-continuation`, 2026-11-04): the contract snapshots publish again and `./run.sh --perf-contract` runs. Since `TRAFFIC-19` (`173578b3`, found by bisect) a walker that waits at the end of its lane with no plan has its route cursor one past its path; the loader took it off the sidewalk as a stale route and sent it home, so a loaded city diverged at the next hour (10k: the walkers queued behind it walked on; 100k: one more employed resident). The loader now keeps it ([`traffic.md`](traffic.md#walkers-follow-their-routes-sidewalks-road-74)); no save format change, live runs byte-identical. New `TRAFFIC-24`: such a walker never gets a destination again and blocks the walkers behind it.
- `TRAFFIC-23` round R4a4 (branch `port-r4a-lane-use`, 2026-11-04, not landed): entry-lane choice by the route's next turn with one-lane turn groups fanning to every target lane, a lane-aware missed-turn recovery and replan (the CCH origin seeded per departure the car's lane reaches), discretionary overtakes kept in the route's lanes, the permissive default lane use (user decision) and the solid zone as a lane field. The 10k 4-Lane variant: 10 missed turns a day (68,635 before), 1,863 deliveries against `dev`'s 2,073 on day one and 3,156 against 3,113 over two days, a measurement until `TRAFFIC-17` (user decision); 1+1 cities unchanged ([`traffic.md`](traffic.md#advance-lane-choice-road-94)).
- `ROAD-94` rounds R4a1-R4a3 (branch `port-r4a-lane-use`, 2026-11-04, not landed: waiting for the user's test): the default junction lane use builds one connector per allowed lane pair (`lanes/lane_use.rs`) and flags approaches whose lanes serve different movements; cars choose their turn lane in a `70 m x (lanes - 1) + 30 m` window, no lane change starts in the last 20 m (painted solid), and a missed turn follows a legal connector and replans at the lane end. Save format 114 (connectors are saved); Kuopio re-recorded. R4a3's 10k 4-Lane audit variant missed 68,635 turns a day with 19 deliveries against `dev`'s 2,073 (`TRAFFIC-23`, fixed in R4a4) ([`roads.md`](roads.md#default-junction-lane-use-road-94), [`traffic.md`](traffic.md#advance-lane-choice-road-94)).
- `ROAD-101` rounds RB1a, RB1b and RB2 (branch `road101-builder`, 2026-11-03, not landed: waiting for the user's test): roads are drawn by picking a road type from the Roads menu (built-ins as before, then the player's custom types in a "Custom roads" drop-down, from a per-user library shared by every city); the Road Builder window builds, edits, duplicates and deletes custom types from parts on a strip drawn to scale, by click or drag and drop ([`roads.md`](roads.md#the-road-builder-road-101-round-rb2)); the drawing panel's lane and median rows and keys are gone; Road Properties changes a road's type in place with Rust's verdict and undo. Built roads keep their own layout, so saves are unchanged and load without the library; library edits have no undo ([`roads.md`](roads.md#road-types-and-the-road-library-road-101)).
- `ROAD-101` rounds RB3a-RB3c (branch `road101-rb3`, 2026-11-03/04, not landed: waiting for the user's test): road types gain sidewalks (both or none), a speed limit and zoning, set in the Road Builder and drawn by the road tool; build and upkeep cost follow the type (the 2-Lane Road keeps 15 / m and 0.1 / m / day; [`economy.md`](economy.md#road-costs-road-101)); Road Properties changes a built road's type with its speed, sidewalks and zoning, charges the difference and asks before zoning off demolishes buildings; the 80 km/h automatic no-build rules are gone. Save format 112 ([`roads.md`](roads.md#road-type-attributes-and-costs-road-101-rounds-rb3a-rb3c)). RB3e (2026-11-04): a type may have its street lights off (builder checkbox, ticked by default; Road Properties; no cost; save format 113); street lights beside roads without sidewalks stand on the drawn ground again instead of under it, and an edit re-spaces its whole street's lights in every chunk ([`roads.md`](roads.md#street-lights-road-59)).
- Road-feature port round R3d (branch `port-r3d-round-nose`, 2026-11-03): a kerbed grass or paving median now ends in a semicircle whose radius is half its width instead of R3b1's 4 m taper to a point; a painted median keeps its pointed chevron. Roads without a raised median are bitwise unchanged ([`roads.md`](roads.md#round-noses-round-r3d)).
- Road-feature port round R3b2 (branch `port-r3b2-median-tool`, 2026-11-03), finishing R3: `ROAD-80` done, the road tool draws medians (the options panel's Median row, N cycles the style, ; and ' the width; a stroke's checks read the wider corridor) and Road Properties gives an existing road a median in place with Rust's verdict and undo (the window now opens tall enough for every row); kerbed grass medians draw on their own lawn layer, painted medians are hatched between the lane groups and nose out as raised ones do; `ROAD-92` done, the Walkway preset clears the tool's median and Rust refuses a median on a walkway or a one-way stroke. Roads without a median are bitwise unchanged and undivided spans cost what they did before R3b1 ([`roads.md`](roads.md#drawing-a-median-round-r3b2)).
- Road-feature port round R3b1 (branch `port-r3b1-medians`, 2026-11-02): `ROAD-80` medians in the data, the save (format 111, two columns; the Kuopio reference re-recorded) and the roadbed: a raised median is a kerbed band on the span's body that noses out near junctions, crossings and road ends and runs on through a straight node where its road continues alike (no default zebra there); bridges and tunnels may be divided; lanes move apart by the median and a raised median keeps frontage cars on their own side. Roads without a median are bitwise unchanged. The tool and window controls, the grass material and the painted hatching follow in R3b2 ([`roads.md`](roads.md#medians-road-80)).
- Road-feature port round R3a (branch `port-r3a`, 2026-11-02, PLAN-R3 with the user's decisions R3-f..R3-l): `ROAD-100` done, lanes on one-way and uneven roads are centred where the paint divides the carriageway (a one-way lane no longer runs on the kerb; symmetric roads bitwise unchanged; saved cars on such roads shift sideways once on load); `ROAD-80` part 1, an existing road's lane counts change in place from the Road Properties window (lane steppers, Rust's verdict, Apply, undo; a widening is refused into water, parcels, fields, painted cells or a tight curve, and a tunnel is not widened in place), the road tool's options panel gains the same lane steppers; `ROAD-97` done, a bridge's abutment faces emit with their piece so spliced chunks equal a full emission; the class change gets an undo record ([`roads.md`](roads.md#in-place-cross-section-edits-road-80)).
- `TRAFFIC-19` round T19b and `CODE-18` done (branch `port-t19b`, 2026-11-02, the user's decision to fix all three): a walker left off every sidewalk by a bulldoze walks across the ground at walking pace to the nearest sidewalk within 200 m (road-edge R-tree) and plans from it, else stays stranded and reported; a walker whose household is evicted mid-walk waits for the economy's rehousing or departure, reported as "N residents waiting for a home"; a background worker no longer nests pure jobs, so a burst of routing rebuilds (2,572 crossing toggles at 100k) cannot overflow its stack ([`traffic.md`](traffic.md#walkers-follow-their-routes-sidewalks-road-74), [`simulation.md`](simulation.md#pure-jobs)).
- `TRAFFIC-19` done: no teleport for walkers (branch `port-traffic19-walkers`, 2026-11-02, the user's decision to fix walkers now): the stuck-agent watchdog never moves a walker; a walker standing at a node with no lane takes the sidewalk it stands on and replans, walks home or waits stranded from there, or is stranded at a node with no sidewalk, reported, on the same backoff; a walker whose path ends keeps its lane. Vehicles keep the watchdog until the parking work gives them somewhere to go (`TRAFFIC-20`, planned) ([`traffic.md`](traffic.md#walkers-follow-their-routes-sidewalks-road-74)).
- `ROAD-99` done: grade separation by structure, not by height (branch `port-road99-gradesep`, 2026-11-02, the user's decisions on REVIEW-GRADESEP): the 4.5 m height window is gone; two ground roads always meet where they cross (or are refused), a bridge or a tunnel's bore crosses every road without a node, and a road passes under a bridge with 4.85 m between the decks (`bridge_too_low` closer, both orders, from one 4.5 m vehicle envelope shared with the tunnel lining); a stroke's profile pins to grounded roads only and the cursor stays on the level its ray hit. Saves load unchanged. Lost by decision: bridges 4.5-4.85 m over a road. Follow-up B1 (branch `port-b1-bridge-join`, the user's request after play-testing): ground branches onto a bridge mid-span and mid-span bridge forks are back: a stroke whose end is snapped onto a bridge's span joins it with a junction on the deck, as at a node, and is no longer refused as "Too low under a bridge: 0.00 m"; the cursor snaps only to the structure its ray hit (never a buried bore; a bridge only on its deck), so roads end on the ground beside a bridge and on the hill over a tunnel as before. `TRAFFIC-19` planned: the watchdog teleport home left for walkers with no lane ([`roads.md`](roads.md#grade-separation-road-99)).
- `ROAD-74` walkers follow their route's sidewalks (branch `port-r6b-walkers`, 2026-11-01, port round R6b, the user's option (a)): at each junction a walker takes the connector into the sidewalk its route's lane witness names, not any connector onto the next road, so crossings turned off no longer strand planned walks; a walker whose connector is removed under it replans from its own lane; with no route it gives the trip up and walks home, and with no way home it waits at its lane's end on a 5 s / 30 s / 2 min backoff, shown as "N pedestrians stranded at M junctions" with rings on those junctions ([`traffic.md`](traffic.md#walkers-follow-their-routes-sidewalks-road-74)).
- `ROAD-98` done: roads over tunnels and zoning above a bore (branch `port-r8h-over-tunnels`, 2026-11-01, port round R8h, the user's play-test of `dc979ad8`): a road drawn over a tunnel is a grade-separated crossing (the stroke's profile no longer pins to the buried deck; no node, no split), refused `tunnel_too_close` where its deck would stand within 5.5 m of the tunnel's deck (the 5 m cover rule, now one named constant, and the road's 0.5 m depth); a tunnel under a road keeps its cover under the road's deck; the land over a bore is used as if no tunnel ran under it (zoning cells, lots, explicit buildings, fields) ([roads.md](roads.md#road-tunnels-road-61), [zoning.md](zoning.md)).
- `CAM-02` whole-map zoom on `camera/playtest` now uses a fixed 40 km gameplay orbit limit and keeps the focus inside the current map, with edge sliding and immediate inward reversal. Cloud-layer fades preserve ground shadows. Ten Rust camera tests, three Godot regressions, a rendered Kuopio boundary sweep and a matched release benchmark pass (2026-11-01). The earlier 60 km checks remain recorded separately. See [ui.md](ui.md#whole-map-zoom--cam-02). Integrated into `dev`.
- `CAM-01` camera response refactor is validated on `camera/playtest` (2026-11-01): shared Rust zoom easing and keyboard acceleration/braking, with direct mouse orbit and immediate view restoration. Nine Rust tests, five Godot regressions, Clippy and the rendered replay pass; matched release camera cost remains below 4.4 µs per active frame in the isolated fixture. See [ui.md](ui.md#smooth-camera-motion--cam-01) for the contract and measurements. User playtest accepted; integrated into `dev`.
- `ROAD-74` authored zebras (branch `port-r6-zebras`, 2026-11-01, port round R6, the user's decision R6-a): pedestrians cross only where a zebra is painted; the select tool's per-arm toggle (eligible arms only, preview = commit, undo) removes or restores the zebra, strip, setback, crossing lanes and signs; overrides survive splits, merges and undo and are saved (save format 110, `road_crosswalks`); split walk networks plan no walk between them and a walker whose crossing is removed waits at the mouth. No change with default crossings ([`roads.md`](roads.md#crossing-toggle-and-save-road-74)).
- `ROAD-61` done: the trough wall's foot (branch `port-r8g-pinhole`, 2026-11-01, port round R8g): a tunnel approach's walls stand from the skirt's bottom, so the road's edge lies inside them and no ray grazing their foot reaches the void under the hill (R8f's two sky pixels); 0 sky pixels on 216 keyed views of the user's dumps; no change without tunnels ([roads.md](roads.md#road-tunnels-road-61)).
- `ROAD-61` tunnel collar and tool rules (branch `port-r8f-tunnel-collar`, 2026-11-01, port round R8f, option T): a flat concrete collar replaces the headwall and its wings; the tool checks cover across the bore's whole width, refuses a junction below the ground in a tunnel approach and never makes a tunnel without the toggle; a bend's lining closes; graded walls are lit from their own side (the quad's winding). No change without tunnels ([roads.md](roads.md#road-tunnels-road-61)).
- `ROAD-61` tunnel mouths in the user's saves (branch `port-r8d-tunnel-mouths`, 2026-11-01, port round R8d): 32 mouths diagnosed; headwalls and the lining's shell take outdoor light (they were black); fins, wedges, stripes and the lining standing out on cross-sloping hills are open, with the terrain-owned portal (option T) recommended ([roads.md](roads.md#road-tunnels-road-61)).
- `ROAD-61` walled tunnel approaches, terrain side (branch `port-r8e-tunnel-trench`, 2026-11-01, port round R8e, option T with walls): an approach's road seams are retained, so the hill beside it stays natural and walls stand from the road's edge up to the ground wherever the road runs below it; R8c's wing seams are gone; render patches grow their wall instances. The roadbed's collar (R8f) replaces the headwall wings next ([roads.md](roads.md#road-tunnels-road-61)).
- `ROAD-61` closed tunnel (branch `port-r8-tunnel-lining`, 2026-11-01, port round R8): tunnel spans are lined (walls, ceiling, an end wall underground, lined bends) with a headwall at each portal row, built constructively in the roadbed and watertight with the deck; no graded tie-in cone reaches past a portal row, so the hill over a bore stays natural and the portal opening is gone; the lining takes no sun and casts its shadow into the bore. Products without a tunnel are bitwise unchanged. See [`roads.md`](roads.md#road-tunnels-road-61).
- `ROAD-61` ground over a bore (branch `port-r2b-tunnel-surface`, 2026-10-31, port round R2b): the visible-surface queries take a tunnel's buried deck only inside its portal opening (the graded terrain's own rule), so over a bore the cursor, zoning heights, off-lane vehicles and vegetation read the hill; buildings front only grounded roads (`Edge::takes_buildings`: no parcel or lot on a tunnel or bridge span). Products without a tunnel are bitwise unchanged. Open: the approaches' tie-in cones still cut a 1:2 hill over the bore to the 64 m cap (R8 or a T22 revision).
- `ROAD-61` logic (branch `port-r2-tunnels`, 2026-10-31, port round R2): a tunnel toggle in the road tool; tunnel strokes keep their authored profile on a 4 m lattice, split at their portals (5 m of cover) into a tunnel edge between standard approaches, with one cover rule for quick and exact checks and refusals for cover, short approaches, crossings and water. Lining and portal headers are round R8. See [`roads.md`](roads.md#road-tunnels-road-61).
- `TRAFFIC-14` and `TRAFFIC-16` done (branch `port-r14d`, 2026-10-31): the `gridlock check` fixed slot (`Period::Minute`, slot 4) finds wait-for cycles in the lane buckets, detours one head of a confirmed cycle through one route query and the normal claim, or reports the cycle's junctions to a HUD notice and a junction highlight; save format 109 keeps the checker's state (Kuopio reference re-recorded). No box rule (rejected: 30k deliveries -41%). 100k to day 12: 21 detours, no cycle at day 12; check mean 0.21-0.71 ms in frame. See [`traffic.md`](traffic.md#gridlock-check-traffic-14).
- `TRAFFIC-15` and `TRAFFIC-13` done (branch `port-r14b`, 2026-10-31): a car detaches when its step reaches its door, the lane's end included (movement now reaches every distance access legality accepts), and only on its route's last visit to the door's lane. The 100k city built from scratch to day 12 has no wait-for cycle (`dev`: a 334-car ring from day 9) and no vehicle planning an unreachable detach (`dev`: 2,375); envelope passes and the 10k out-of-stock rate returns to its band. See [`traffic.md`](traffic.md#detach-rule-traffic-15-traffic-13).
- `TRAFFIC-12` done (branch `port-rj2-connectors`, 2026-10-31): vehicle lanes end on their arms' roadbed mouth frames and junction connectors are one tangent-arc-or-biarc construction from those frames (no cubic), checked against the layout's kerb corners on every lane rebuild. Save sweep of every connector, `dev` against the fix: demo save 117 of 156 failing against 0 of 161, Kuopio 335 of 440 against 0, 100k city 8,282 of 24,834 against 0. Results in [`traffic.md`](traffic.md#junction-connectors).
- `TRAFFIC-11` done (branch `port-r11-traffic11` on `port-r1-traffic07`, 2026-10-30): the bulk attach onto full lanes was a building removal's evacuation, which put every occupant vehicle on the building's attach point with no gap check (the egress queue waiting there). Vehicles placed outside movement (evacuation, road-edit reattachment onto a taken spot, invalid-ingress return) now wait lane-less at the attach point and attach through the egress gap check and claim, off the serial pass while the slot is full; saves keep the hold. Saved 100k day: 0 lanes over capacity and 0 stacked cars at 00:00 and 24:00, 234 vehicles waiting at attach points at day's end. Results in [`traffic.md`](traffic.md#junction-connectors); new `TRAFFIC-13` (detach before a looping route ends).
- `TRAFFIC-07` done (branch `port-r1-traffic07`, 2026-10-30; ported from Veeti's road-chain branch, `a0df7f77`): node-origin cars check the lane entry gap and claim the lane like connector entry, and wait at their node (`HeldEntry`, off the serial pass) when it is full. 100k lane audit, `dev` against the fix: 14 against 2 lanes over capacity at the end of the day, 3,708 against 81 stacked cars; envelope deterministic, the two 10k out-of-stock notes return (border throughput). Results and commands in [`traffic.md`](traffic.md#junction-connectors); `TRAFFIC-11` tracks the remaining bulk attach.
- `main` takes `road` (2026-10-30, fast-forward): the constructive roadbed (`ROAD-68`) and the graded terrain surface (`TERRAIN-07`, `TERRAIN-10`, `TERRAIN-15`) replace the legacy road-surface compiler and terrain core on `main`. Saves from before `ROAD-68` do not load (save compatibility was not kept, by the user's decision). The carried misses stay open under their own IDs: `TERRAIN-13`, `TERRAIN-14`, `PERF-12`, `RENDER-30`, `UI-08` and `terrain.md` T65.
- `TERRAIN-15` done (branch `terrain15`, 2026-10-30): the game is playable while the map streams. A load or a new game hands the game over (input, camera, clock) once the terrain within 2 km of the camera is ready, not once every patch out to 8 km has settled; the far terrain streams on within the frame budget, its unready patches showing the background. Playable after 2.5-3.1 s instead of 6.0 s on a Kuopio save, 2.4-2.7 s instead of 5.9 s on a new game, 38.9-39.4 s instead of 48.1 s at 100k, whose 20 s load call and GDScript set builds (`TERRAIN-13`) remain. See [`terrain.md`](terrain.md#godot-tile-renderer) and T53.
- `ROAD-68-G` done (branch `road68-G10`, part 10, 2026-10-29): a road commit is acknowledged within one frame at every populated tier. Rebased onto `TERRAIN-07-G` (the legacy terrain state is gone), the commit plans its lots in a job the next frame adopts, starts its routing rebuild after that plan, repairs only the attachments its edit reaches, and now queues its undo record's kept terrain tiles after its last stage. Every populated first commit takes 9.6-13.8 ms at 10k-100k residents (control 21.1-27.5 ms); products, locality products and agent records are bitwise unchanged ([`roads.md`](roads.md#commit-stages-part-10-the-gate-road-68-g-2026-10-29)).
- `TERRAIN-07-F` done (branch `terrain07-F`, rounds 1-14, 2026-10-28): every consumer reads the graded surface (grass exclusion, overlays, water suppression, site feasibility, inspection, vehicle ground). T37's 250 m vehicle-ground LOD with T45's 0.020 m contact lift; T44's shared-owner query index (4.46 MB at 100k), now published with the canonical roadbed piece map. Matched 100k gaps +0.322 ms culled pose and +0.264 ms snapshot against +0.42/+0.40 bars. Round 14 fixed grass rebinding unchanged mask mirrors every frame, the real-display matrix's `city_low` miss. T44, T46 (b) and T47 (a) agreed by the user, validated at `ROAD-68-H`.
- `TERRAIN-07-E` done (branch `terrain07-E`, rounds 1-7, 2026-10-27): round 7 found that round 6's hole check could never fail (it compared a 32-bit float with a 64-bit constant); with it fixed, the renderer before round 6's fix fails after the second load and the tip passes 13 loads, and renders show `road`'s gate D tip with the same hole after a reload, and the grass on the asphalt and the zoning cells the same on gate D (gate F's). A built cell set now waits hidden under its patch's node, so starting to draw moves no node. The real-display probe passes (0 failures, 0 holes; pose 1.55 ms, commit 0.49, undo 0.85). The first idle-frame matrix read Kuopio's close and overview 0.6-0.8 ms over the exact cut: they were sampled inside the background cell-set builds after the load (about 3 s uncapped, 82 s at 60 Hz); once those finish the graded terrain costs what the exact cut does. The user accepted that window; the matrix now samples the steady state (`5972bef8`): Kuopio's poses at the exact cut (`close` +0.01, `overview` -0.00, `ground` -0.02 ms GPU p50), `saved` +0.21 (T35's), `city` -0.41, `city_low` -0.13, 0 overflows. The user carried four close results to `ROAD-68-H` (`roads.md`).
- `TERRAIN-07-E` round 6 (branch `terrain07-E`, work in progress): the user accepted the click right after a fast drag taking its terrain past 3.0 ms (`terrain.md` T27 (f)). A drag probe on the real display found pose frames of up to 17.7 ms where a road first reached a patch: its cell set was built whole in that frame. Every resident patch now builds its set in the background, hidden and holding no instance-uniform slot until it draws, with its data kept on the CPU so a tile's move no longer reads the GPU buffer back; the commit takes over the preview's tiles without uploading them. Under gamescope every catch-up, commit and undo frame now fits 1.0 ms and pose frames take at most 1.8 ms (the sets starting to draw); the display run on these fixes is pending. A world load no longer leaks the previous renderer's cell sets.
- `TERRAIN-07-E` round 5 (branch `terrain07-E`, work in progress): the road tool's preview now shows its graded terrain tiles in Godot: each frame hands the terrain renderer the tiles it changed, which draw from slots of their own over the installed tiles at the camera's levels (`terrain.md` T42, for review), and a commit's tiles install through the edit journal in one frame with the preview's released, never rebaked; the exact cut's preview patches and `road_terrain_preview.gd` are gone. Preview, committed tiles, a fresh bake and the bake after save and load are equal bit for bit in `road_junction_preview_test.gd`. Finer sampling bands take the worst tile from 2.67 to 2.30 ms; the click right after a fast drag still misses 3.0 ms because it is bound by its tiles' total work, so `terrain.md` T27 goes to the user (recommended: hold such a click until the preview has caught up, at most a few frames). A crossing committed across a trunk on a 10 m world panics in the exact cut's legacy road loops (named for `TERRAIN-07-G`).
- `TERRAIN-07-E` round 4 (branch `terrain07-E`, work in progress, rebased onto gate D): the road tool's preview now finishes a large drag pose's terrain over the following frames (`terrain.md` T27 (d), decided by the user): one tile in the pose's frame, nearest the dragged end, then three a frame, each shown tile an exact bake of some pose, converging to the committed tiles bit for bit; every Kuopio and populated drag frame stays within the 3.0 ms terrain stage (worst 2.87 ms; the populated first poses fell from 3.9-4.4 to 1.4-1.9 ms). A click right after a fast drag bakes what the preview had not, up to 4.3 ms (open for the user). The road tool's per-frame call `advance_road_preview_terrain` is in place for the Godot half.
- `TERRAIN-07-E` round 3 (branch `terrain07-E`, work in progress): each terrain tile of a preview pose, commit or undo now gathers its inputs once, and a tile whose inputs are unchanged stops before sampling; every tile is bit for bit as before, and Kuopio's drag poses are about 0.1 ms faster (worst 4.3-4.6 ms against 5.2 ms, 13-16 of 299 still over the 3.0 ms stage). The occasional 23-47 ms stall of an undo or a drag's first pose in the populated city was the commit's routing rebuild: it ran on the same thread pool as the frame's work, which then waited for it. All background work (the routing rebuild, the undo record's terrain tiles, deferred frees and payload jobs) now runs on a background pool of its own, and no stall remains in repeated runs. Spreading a large pose's terrain over the following frames, recommended in round 2, would show stale tiles and is withdrawn; anchoring a growing road's stations at its start, estimated to bring every Kuopio pose but one within 3.0 ms if the road's heights behind its end stay put, is the user's decision (`terrain.md` T27). See [`terrain.md`](terrain.md#terrain-07-e-record).
- `TERRAIN-07-E` round 2 (branch `terrain07-E`, work in progress): a preview pose's terrain tiles are now split across the worker threads row by row, the road coverage test skips the points a triangle cannot reach, and the tile selection decides most tiles before reading their surroundings; every tile is bit for bit as before. On the Kuopio drags the worst pose falls from 7.1 to 4.7 ms and the median from 1.40 to 1.24 ms, but 19-22 of 299 poses still exceed the 3.0 ms terrain stage, as do the first poses of the populated city's drags (3.8-5.2 ms at 10k-100k residents): the choice between finishing a large pose's terrain over the following frames and anchoring a growing road's stations is the user's (`terrain.md` T27, the first recommended). Measured as the game commits, with the preview's tiles adopted, the populated city's first road commit takes 25-30 ms against the 16.7 ms frame, 8-11 ms of it lot regeneration; the later commits 6-16 ms. See [`terrain.md`](terrain.md#terrain-07-e-record).
- `TERRAIN-07-E` round 1 (branch `terrain07-E`, work in progress, the Rust half): the road tool's preview, the road commit and undo prepare the graded terrain tiles, still read by no consumer. A preview pose bakes only tiles whose inputs changed since the last pose, the commit takes the preview's tiles when their inputs match, and undo puts back the tiles the commit replaced, which a background job bakes after the commit; a tile is reused only when its inputs are unchanged, so every tile equals a fresh bake bit for bit. The commit's legacy terrain validation is gone: no terrain failure refuses a road. Terrain undo now restores the source terrain the roads and lots read, and a terrain edit that would leave a road steeper than 1:3 is refused, so a sculpt can no longer leave a city whose save fails to load (`roads.md` question 48, closed). On Kuopio the commit's terrain takes at most 1.35 ms and undo's 0.99 ms; a dragged road rebuilds its whole span every pose, so its poses reuse almost nothing and 31 of 299 drag poses miss the 3.0 ms stage (`terrain.md` T27, open). See [`terrain.md`](terrain.md#terrain-07-e-record).
- `ROAD-68-K24` (branch `road68-K24`): the road commit benchmark now runs without the test build's extra checks, as the economy benchmarks already did, so the times it reports hold only game work (the user's decision on [`roads.md`](roads.md#road-68-open-questions) question 50). Measured once against the same code with the checks: every result is bit for bit the same, the time agents take per frame drops by up to 3 ms in the 100k city, and the road commit itself does not change; the 100k commit still misses its 16.7 ms budget in two of three samples. The benchmark city could never be built for 1,300 or 13,000 residents: its street grid rounds its width down to whole blocks, which for those sizes leaves too few homes. Such a city is now built one block wider, and every size that already worked is built exactly as before (question 55, decided by the coordinator under the user's delegation, for review). The wider 13,000-resident city showed that the benchmark city moved its first households in without taking them out of the road occupancy lists; it now does. A saved and reloaded benchmark city keeps a few fewer cached empty map areas than a freshly built one, which a later request rebuilds; the benchmark's comparison now counts everything else in that store. See [`roads.md`](roads.md#commit-breakdown-without-test-only-checks-road-68-k24-2026-10-26).
- `ROAD-68-K19` (branch `road68-K19`): the test that decides whether a point lies on the road surface, which the terrain's road coverage, road heights and lane heights read, is now exact: it no longer counts points up to 0.1% of a triangle's height past its edges, and a point on an edge counts for every triangle that meets there, so the answer is the same however a junction is turned (confirmed by the user, 2026-10-26). Roads, junctions and saves are bit for bit the same; coverage and road heights change only at points a hair beyond an edge that the old test still counted ([`roads.md`](roads.md#road-68-open-questions) question 37). The exact test made the graded terrain's road coverage slower. `ROAD-68-K23` found that the whole rise in the 10k city's commit is that coverage pass and made it faster with the same answers, but the graded stage still ran 0.12-0.22 ms over `road` there. `ROAD-68-K25`'s landing session measures the graded stage under its 3.0 ms budget at every tier and sample from 0 to 100k (at most 2.72 ms, where `road` itself takes up to 3.11 ms), with every product as recorded, so the branch is ready to land: the 3.0 ms budget, not `road`'s speed, is the target (decided by the coordinator under the user's delegation, 2026-10-26, for review). The same branch carries the crossing ends of foot lanes on the carriageway rather than on the curb by rounding (`ROAD-68-K20` part 2; the surface choice is pending the user's review) and a fix that measures the angle between a junction's roads the same however the junction is turned: the reference 25° Y was refused in two of its eight orientations, on `road` too.
- `ROAD-68-K22` (branch `road68-K22`): the road commit benchmark no longer builds its 10k, 30k and 100k cities in every timing run. Each test binary saves them once before a session, through the economy benchmark's saved-city code and its check that a loaded city continues exactly as the saved one, and every timed run loads them; the measured commits give bitwise the same products on a loaded city as on a built one. That check found a save bug: a game saved while households were on their way into the city forgot them, so the loaded game planned the rest of the hour differently. Saves now keep them (save format 108; older saves do not load, and the Kuopio reference save is re-recorded with every road point unchanged). See [`roads.md`](roads.md#saved-cities-for-the-commit-breakdown-road-68-k22-2026-10-26) and [`simulation.md`](simulation.md#save-bytes-road-68-k16).
- `ROAD-68-K21` (branch `road68-K21`): the user's decisions of 2026-10-26 on [`roads.md`](roads.md#road-68-open-questions) question 37. The road tool's cursor snap and the bulldozer pick the nearer road, and between roads at exactly the same distance always the one with the lower id, whatever order the edge index holds them in; the bulldozer's near-tie tolerance, which could pick the farther road, is gone. A save holding a road steeper than 1:3 no longer loads: the load fails with `road_too_steep`, the rule an edit meets, through the existing load failure path (an error message, no crash, the live city kept). Loads repair nothing any more: the junction repair for saves from before `ROAD-68-C` and two dead branches for saves without the budget and service tables are removed. Every road, junction and save product is unchanged. Open for review: until `TERRAIN-07-E` refuses them, a terrain edit can leave a road steeper than 1:3, and that city's save would not load (question 48).
- `TERRAIN-07-C` (branch `terrain07-C`, five rounds): building sites and structure ends on the graded terrain, still read by no consumer. The terrain is each building's pad at its support height, bitwise; yard and frontage paving are material classes equal to the legacy paving partition's; a placement or removal rebakes only the tiles within its reach (0.7-2.8 ms, flat from 0 to 100k background sites); retaining walls close the step where one road's embankment stands over a lower road or a pad over a road. Bridges and tunnels can be built from a road in play again: a road closes its edge across a structure's mouth, a bridge's free end and slab ends are closed, the terrain walls the step under a bridge's mouth, and near a tunnel's mouth the ground over the deck opens wherever it stands less than 5 m above it, with walls along the tunnel's sides. Every value stays bitwise equal to the evaluation over every seam. Decided under the user's delegation for review: the structure-end shapes (`terrain.md` T22) and one narrowed rule of the opening. Open for review: with the city's sites as grading inputs the first road commit beside built-up blocks takes 3.1-4.1 ms of terrain against 3.0 ms, carried to gate E's frame paths under T20 (a) (T21). See [`terrain.md`](terrain.md#terrain-07-c-record).
- `ROAD-68-K18` (branch `road68-K18`): the check that every junction the road tool touches still lays out and sits on its plane, which runs on every preview pose, no longer allocates working memory: the junction's arms, layout and mouth stations are built in buffers that stay with each worker thread, and the check no longer builds the mouth sections it threw away. In the preview benchmark its allocations fall from 222,520 to 69 and the plan stage's from 450,320 to 227,693; the roadbed's own plans allocate only what they keep. Every road, junction and save is bit for bit the same. The R-tree queries whose results depend on the tree's internal order are recorded (only two pickers' ties, which no fixture exercises), with the recommendation, open for review, to sort those two by edge id when the tree's re-index is narrowed ([`roads.md`](roads.md#road-68-open-questions) question 37).
- `ROAD-68-K17` (branch `road68-K17`): the solve that fits each junction's plane and eases its roads onto it, which runs twice on every preview pose and on every commit, no longer allocates working memory: its buffers stay with each worker thread, as the road tool's height solve's do since `ROAD-68-K16`. In the preview benchmark its allocations fall from 163,224 to 11,619 (the R-tree's own bookkeeping and the profiles it writes), and every road, junction and save is bit for bit the same ([`roads.md`](roads.md#road-68-open-questions) question 37).
- `ROAD-68-K16` (branch `road68-K16`): `ROAD-68-K15` lands on `road` after gate E and `TERRAIN-07-A`. The road tool's height solve, which runs on every preview pose, no longer allocates working memory per stroke: its buffers stay with each worker thread, and every road it builds is bit for bit the same. Saves are now byte-for-byte reproducible: lane connections were written in hash-map order, so two saves of the same city differed; they are written in key order, and the save time is the save's only outside input. The Kuopio reference save is re-recorded (only that row order changes) and re-pinned. The commit's `surface` stage rise that `ROAD-68-K15` had put down to code layout without a profile is now attributed by profile: in `ROAD-68-K15`'s build the site paving query's envelope test was compiled out of line (the same queries, more instructions), and the rebased build has no rise. What the grade rule still costs the preview's plan, about 0.016 ms a pose, is its own work, measured by profile (`roads.md` question 37).
- `ROAD-68-K15` (branch `road68-K15`): the blends that ease a road onto a junction's plane stay within 5 m of the ground, as the road itself does, so all of the recorded Kuopio session's roads meet the replay's quality limits again; where a junction's plane and the ground leave no such blend within 1:3, the edit is refused as `road_too_steep`. A terrain edit re-grades the roads on it by the same rule (refusing one that would leave a road steeper than 1:3 is still open). Old saves with steeper roads load unchanged; only new edits are refused. The Kuopio reference save is re-recorded (five roads move by at most 0.36 m). See [`roads.md`](roads.md#road-68-open-questions) questions 37-39.
- `ROAD-68-K14` (branch `road68-K14`): roads are at most 1:3 steep (the user's decision: just under the world's steepest streets). The road tool refuses a steeper road as `road_too_steep` with the grade and the limit before the click, and shows an amber warning from 16%; node moves and other node edits refuse it too. Profiles are built within 33% where their ends and the 5 m cut-or-fill limit allow, including the blends that ease a road onto a junction's plane, so the recorded Kuopio session's 36 strokes all build again with no road over 1:3 (21 before). The Kuopio reference save is re-recorded from those strokes with today's code as an interim reference until the user's new save, which is pinned the same way. Four re-recorded junction blends leave the ground by up to 0.36 m more than 5 m ([open question 39](roads.md#road-68-open-questions)). See [`roads.md`](roads.md#road-68-open-questions) questions 37 and 38.
- `TERRAIN-07-B` (branch `terrain07-B`): road skirts and bridge fascias. Road pieces now hang strips from their outer edges, a layer of the piece mesh beside the top surface: 0.5 m skirts on every grounded piece, so the graded terrain can sag below a road's edge without a visible gap, and fascias on bridges, which close the slit between the deck and its concrete slab (the slab now shares their vertices). The skirts travel in the road chunks' former earthwork layer and the curb shader deepens their bottoms with the camera distance. Every top-surface product of the roadbed probe is unchanged; the road chunk watertightness checks are stricter, since every outer edge of a road must now be closed by a skirt or fascia. See [`terrain.md`](terrain.md#terrain-07-b--road-skirts-in-the-piece-mesh).
- `TERRAIN-07-A` (branch `terrain07-A`): the graded terrain's grading core and queries for roads, beside the legacy exact cut in `simulation/terrain/graded/`. Seams are the roadbed's grounded outer-chain segments in key order, coverage is the roadbed's own top-triangle predicate, the pointwise grading function is pruned exactly per tile, and tiles bake on four level lattices into texels and seam rows, independent of batch, order and worker count. Dirty tiles follow each changed segment's own reach and, for changed pieces, only where the covering triangles differ, so a populated commit bakes 6-12 tiles in 1.55-2.48 ms from 0 to 100k residents. The spec gained corrections (the inside rule's depth limit, coverage from grounded pieces, the selection rule) and open questions T18 (hilly terrain cost) and T19 (point-query cost). The user decided T2: where two roads' tie-in cones conflict the ground takes the upper road's embankment and a retaining wall closes the step at the lower road (walls built in `TERRAIN-07-C`). Rounds 2 and 3 made the pruning cheap on hills while keeping every value bitwise: two passes per 4 m bin, a per-sample stop once no later seam can change the value, and four points evaluated together. Round 4 (gate done) re-measured on the Kuopio reference re-recorded under the 1:3 grade limit: a populated edit takes 1.02-2.77 ms, the tallest retaining wall falls from 43.9 m to 0.37 m, and 33 of 44 whole-edit bakes fit 3.0 ms (worst 6.70 ms). Open question T20 is decided (a) by the coordinator under the user's delegation, for review: undo keeps the tiles it replaced (about 1.4 MB per entry, 3.7 MB at most) and previews bake only what changed since the last pose, so no frame bakes a whole edit, and gate `TERRAIN-07-E` accepts those frame paths against the unchanged 3.0 ms. See [`terrain.md`](terrain.md#terrain-07-a-record).
- `TERRAIN-07` specification drafted for review (branch `road68-T07spec`, docs only): the graded terrain surface (approach B, 0.5 m texels, user decision 2026-10-25) with its invariants, grading function, levels, renderer, queries, budgets, gates and open questions in [`terrain.md`](terrain.md#graded-terrain-surface-terrain-07); the legacy terrain surface sections of `terrain.md` and the CDT parts of `earthworks.md` are archived in [`archive/terrain_legacy_surface_2026-10-25.md`](archive/terrain_legacy_surface_2026-10-25.md).
- `ROAD-68-F` part 2 (branch `road68-F2`): the remaining road families that do not touch terrain, tested flat and sloped through the node-piece checks, the product probe and the road chunk watertightness check. Roads without sidewalks lay out, cap and cross as specified (only roads with sidewalks cross); a mouth now keeps every run beyond a corner at least 1 m long, which removed a sliver where an arm without a crossing has two corners ending a hair apart. A straight degree-two node between two profiles (a width change, or sidewalks against shoulders) is laid out with D4 tapers, since such spans share no mouth row; the span model's own width taper is removed. Bridges and tunnels are pieces like any road and meet roads at node pieces or span mouths watertight; their abutments and portals (the terrain side of `ROAD-61`) are `TERRAIN-07`'s, and a structure stroke that joins a road is rejected until then. Zoning cells and fields are tested against road pieces through one triangle walk on the pieces' own grids. Open question 17's footpaths beside roads without sidewalks stay open. Round 4 (branch `road68-F4`) closes gate F: a 0.06 ms slower preview payload after part 2 was the road chunk router's inlining and the triangle clip's copies following the crate's codegen-unit partition (same chunks bitwise); the router is now compiled beside its caller and the clip works in place. See [`roads.md`](roads.md#remaining-families-road-68-f-part-2-2026-10-25).
- `ROAD-68-F` part 1 (branch `road68-F1`): crosswalk paint, street lights and road signs are built from the roadbed's pieces, never from lanes, in the one chunk emission the road tool's preview and the commit share, so a previewed stroke with crossings or signs publishes exactly its previewed chunks ([open question 26](roads.md#road-68-open-questions), met). Crossings come from the node pieces' layouts, or from the span row a pass-through crossing keeps, oriented by the lanes' own rule, so the painted zebra and its pedestrian connectors share one kerb segment bitwise. A road end keeps its street lights 6 m clear of its round cap. The faded bars noted on the sloped Y are the designed studded-tyre wear of old crossings, not z-fighting ([open question 35](roads.md#road-68-open-questions)). See [`roads.md`](roads.md#markings-lights-and-signs-from-the-layout-road-68-f-part-1-2026-10-25).
- `ROAD-68-E` part 2, round 7 (branch `road68-E7`): nothing visible changes. A road commit hands the road tool its copy of the zoning cells while it copies the road graph for routing, so the hand-over costs no extra time, and preparing many new lots at once (a populated city, a load, a large paint) no longer slows down with their number, which round 5 had made quadratic; every product is bitwise unchanged. Gate E lands with this round; building a road's lots in its preview stays paused ([question 33](roads.md#road-68-open-questions)) and the terrain stage is `TERRAIN-07`'s.
- `ROAD-68-E` part 2, round 6 (branch `road68-E6`, in progress): nothing visible changes. The game's zoning cell store is fast again (plain maps), and the road tool keeps its own exactly maintained copy, updated after each edit from a record of what changed ([question 32](roads.md#road-68-open-questions)). Building a road's lots in its preview is paused by the user until the commit is measured with `TERRAIN-07`'s terrain ([question 33](roads.md#road-68-open-questions)). A rare false "invalid" in the road tool's hover test was the test misreading a "try again" answer.
- `ROAD-68-E` part 2, round 5 (branch `road68-E5`, in progress): nothing visible changes. The slower road commits beside painted cells come from the shareable cell store itself, not from sharing it; three fixes were measured and none removes it, so how the road tool gets a cell store it can plan lots on is [question 32](roads.md#road-68-open-questions) (the user decided: find the cost first, otherwise keep the game's store fast and give the road tool its own exactly maintained copy). Lots are now planned by one planner and installed by one installer, the step the preview will reuse.
- `ROAD-68-E` part 2, round 4 (branch `road68-E4`, in progress): round 3 on top of `ROAD-68-F` part 2. The junction rule of open question 31 also applies to part 2's narrow rural Y and its width and sidewalk-to-shoulder changes on slopes and at bridges, which changes six of their probe entries; nothing else changes. Its second part keeps the zoning cell store in a form the road tool can share without copying (the first step towards building a road's new lots in its preview; the preview will not show them, user decision); nothing visible changes, but road commits beside painted cells are about 1 ms slower until that is fixed.
- `ROAD-68-E` part 2, round 3 (branch `road68-E3`, in progress): the road tool's preview now shows, before the click, when a road or its junction corners would cover a farm field or painted zoning cells, with the same test the commit uses; painting cells refreshes what the tool sees. A road whose junction lies next to another junction outside the stroke's immediate neighbourhood no longer fails at the commit with a broken far junction (a recorded Kuopio stroke and a street-grid T on an 8% slope failed this way). Junctions on slopes whose mouths reach beyond 12 m (narrow Y junctions, wide roads at an angle) now take their tilt from the ground across their own extent, which removed three 5-6 m embankments beside steep recorded Kuopio junctions ([open question 31](roads.md#road-68-open-questions), for review).
- `ROAD-68-E` part 2 (branch `road68-E2`, in progress): a stroke no longer pins its profile to the road pieces its own edit rebuilds; it meets a road it crosses at that road's profile and joins a road end at the node's height, and a road drawn from another road's end joins it like any junction instead of re-solving the old road's height profile, so sloped T and Y junctions come out the same whichever road is drawn first; at a crossing the road drawn second meets the first exactly at the first road's height, so the first-drawn road sets it ([open question 30](roads.md#road-68-open-questions)). Terrain edits no longer leave sloped junctions broken (every junction's profile is re-solved, and an edit that would still break one is rolled back), and bulldozing a road is refused when it would break a junction. A commit is refused when its road pieces would newly cover a farm field or painted zoning cells, junction corners and road ends included, instead of testing straight corridors. Moving a road node, toggling a crosswalk or changing an edge's class is tried first and refused, with nothing changed, when a junction would fail or reserved land would be covered. See [`roads.md`](roads.md#road-68-open-questions).
- `ROAD-68-E` part 1 (branch `road68-E1`, in progress): the road tool previews synchronously. Each changed pose calls `preview_road` in the tool's early process callback, which plans the stroke with the commit's own plan on a versioned context (the published view and a private graph replica that follows commits by records, with no per-command copy of the city) and returns the changed road chunks as the commit publishes them; Godot shows them in that frame. A click installs the previewed pieces when nothing changed since, and the preview stays shown until the committed chunks are installed. The request mailbox, late publisher, ribbon and "Road only" mode are gone (D3). Undo swaps the replaced pieces back and restores the graph and lanes locally. Crosswalk paint and road signs are missing from the preview until `ROAD-68-F` builds them from the layout. The preview also builds the terrain patches its pieces touch (the commit's tiles, sources and build functions, on a published per-patch terrain context), Godot stages them with the road chunks, and the commit installs the preview's entries when its own sources have the same signatures; undo puts the pre-edit refined terrain entries back. Since round 4 the terrain CDT input names chain runs by geometry inside the tile instead of graph pieces, and an edit stamps only tiles within the envelope cap of changed chain segments (or of changed pieces where a building site grades), so a T on a long trunk rebuilds the same tiles as on a short one; replaced road-tool views are freed on the shared pool. Round 5 is on `road` (work in progress, rebased onto `ROAD-68-G` parts 3-5): a lane-local undo now derives the entrances on its rebuilt lanes again, and the terrain staging is tested on the real terrain renderer; the terrain stage (with `ROAD-68-D` part 6) still misses its budget, and at the CPU's idle clock 38 of 864 streamed frames exceed 16.7 ms. See [`roads.md`](roads.md#preview-commit-undo-and-load).
- `ROAD-68-D` (branch `road68-D`, done 2026-10-25): terrain is clipped to the roads again. Each 64 m CDT tile builds its road loops from the roadbed's outer chains inside its halo (`roadbed/terrain.rs`), closed blocks are holes by orientation, the CDT sees one `RoadBoundary` source per chain segment, roads and building sites share one grading envelope (`terrain/grading.rs`), and an edit re-assembles only the tiles its old and new pieces reach. A street on a tile line keeps one exact seam in both tiles, and each tile probes its grading rays once. Road ownership refreshes only patches a compile or terrain stroke changed; building-site changes keep it. Bridges and tunnels leave their patches unrefined until `TERRAIN-07` (abutments and portals moved there from `ROAD-68-F`). The sloped T's terrain stage takes 1.85–1.88 ms against its 2 ms target ([open question 22](roads.md#road-68-open-questions), resolved), and the economy perf contract is back within its control's range. Span rows follow one constructive station rule; terminal cap apexes are exact. Patch terrain is watertight: the regular filler conforms to its tiles' sides and small faces are no longer dropped. The road surface is watertight too: zebras paint whole asphalt triangles instead of cutting them, road chunks clip at chunk lines and take the frame of the terrain patch under them, and building pads are composed into the terrain patch mesh (no separate site foundation mesh), so the Kuopio yard test runs again ([open questions 23 and 24](roads.md#road-68-open-questions)). Reference-screenshot pinholes: 33, then 9, now 0. Straight-edge seam T-vertices at CDT tile lines stay open (question 23). Part 6 (branch `road68-D6`): commits work at city scale; a load or bulk road build refreshes the world's terrain once instead of leaving its changes to the first commit, and the CDT tile clip leaves no zero-width rails along tile sides, which rejected the first commit of the 100k-resident city. The commit's terrain stage still misses its 3.0 ms budget at city scale (10-73 ms; [open question 29](roads.md#road-68-open-questions)). See [the archive](archive/terrain_legacy_surface_2026-10-25.md#from-roadsmd-footprint-and-terrain-the-road-side-of-the-exact-cut) (deleted by `TERRAIN-07-G`).
- `ROAD-68` compaction before E (branch `road68-compact`): `roadbed/` drops from 7,545 to 7,229 production lines with no behaviour change. Shared grid, bounds, mesh-assembly and layout helpers replace near-duplicates, dead code and needless parameters go, and a product-hash probe over every roadbed fixture and the rendered reference junctions guards later gates. See [`roads.md`](roads.md#roadbed-compaction-before-e).
- `ROAD-68-G` (branch `road68-G`): a road commit, undo or road bulldoze no longer builds the CCH. It runs as a pure job on the road-tool snapshot's graph copy and is adopted six frames later; until then `step_frame` holds, so no route query pairs the new graph with the old hierarchy, and a late job blocks only the adoption frame. Paused frames count; a second edit restarts the hold; a save installs the result and ends the hold. Results are bitwise identical across worker counts, a 400 ms late rebuild and a save in the hold. The commit loses 312 ms at 100k residents. Part 2 (branch `road68-G2`): the 2.4 s left was the breakdown harness never acknowledging an upload; the publication now re-lifts only rebuilt pieces' lanes and splices only rebuilt pieces into the changed chunks, the commit derives only changed entrances and runs the agents' route test in parallel, the adoption offset is one frame with a late build awaited outside the core lock, and the remaining editor rebuilds are deferred too. Outcomes are bit for bit unchanged; the commit takes 41 ms at 100k (78 ms before), its cell-lot regeneration about 20 ms of it ([open question 21](roads.md#road-68-open-questions)). See [`roads.md`](roads.md#local-commit-publication-road-68-g-part-2-2026-10-24) and [`simulation.md`](simulation.md#pure-jobs). Part 3 (branch `road68-G3`): a road edit queues cell-lot regions and invalidates cells only for the roads whose geometry or curb frames changed, not for every arm of a re-solved junction and its ring, and cell generation rounds, hashes and looks up legality more cheaply; the lots, parcels and generated cells are bit for bit the control's. The commit takes 28.6 ms at 100k (41.7 ms control), lots 7.8 ms of it, and still misses a frame ([`roads.md`](roads.md#commit-cell-lots-road-68-g-part-3-2026-10-24)). Part 4: undo and the other queued edits mark the whole curb-frame ring again (part 3's narrower marks queued fewer regions after an undo; a digest test now compares every edit kind with the whole-ring marks), each new lane is lifted once, the publication splices into reserved buffers, cells are invalidated without the lots' frontage reach and the agent passes probe their sets cheaply; products and determinism digests are bit for bit unchanged and the commit takes a median 21.8 ms at 100k (41.8 ms control), still missing a frame, mostly in the snapshot publish and copy `ROAD-68-E` owns ([`roads.md`](roads.md#commit-stages-part-4-road-68-g-2026-10-24)). Part 5: no pool worker waits for a pure job any more (the adoption frame's wait deadlocked the debug suite once joins ran on the pool; the frame's caller now finishes the rebuild before entering the pool, with a regression test), the new-lane lift and chunk seal run on the pool and the cell road-overlap test is exact without rounding; median 19.3 ms at 100k before the `ROAD-68-D` rebase. On `road` the 100k commit is rejected and the commit's terrain validation costs 15–69 ms, which `ROAD-68-D` part 6 fixes ([`roads.md`](roads.md#commit-stages-part-5-road-68-g-2026-10-25), [`simulation.md`](simulation.md#pure-jobs)). Part 6: the first, slowest sample is the larger edit beside the painted grid, not a cold start; its reattachment search, street lights and signs and retained frontage lines run on the pool and crossing signs no longer copy sections, bit for bit (20.5 / 17.9 / 16.0 ms per sample at 100k before the rebase, control 23.4 / 19.2 / 13.7); still WIP until the 100k commit can be measured on `road` ([`roads.md`](roads.md#commit-stages-part-6-road-68-g-2026-10-25)). Part 7 (branch `road68-G7` on `terrain07-E`, WIP): a commit plans its cell lots in a pure job that the next frame adopts with the attachment repair and entrance update, bitwise as planning in the commit (question 33 (c)); the first commits take 16.0-17.3 ms at 10k-100k (control 25.8-29.7) and only the first 100k sample still misses 16.7 ms, its largest stage the legacy refined terrain ownership that `TERRAIN-07` removes ([`roads.md`](roads.md#commit-stages-part-7-road-68-g-2026-10-27)). Part 8 (WIP): the routing rebuild starts after the lot plan and the sim thread ticks a frame after a commit that deferred its lots (question 58, taken pending the user's review), so the adoption frame takes 0.3-2.3 ms; three of twelve populated first commits still take 17.0-17.9 ms; a new locality fixture keeps the commit's products bitwise from 0 to 100k remote sites, with about 3 ms more commit and 3-6 ms more adoption repair at 100k ([`roads.md`](roads.md#commit-stages-part-8-road-68-g-2026-10-27)). Part 9 (branch `road68-G9` on `road`, WIP): the adoption's attachment repair tests only the buildings in the 512 m chunks the edit reaches (0.07-0.17 ms at 100k remote sites, 2.8-8.1 before; checked against the whole city's test in test builds); first commits 14.4-18.2 ms, three of twelve populated first samples still miss; the agent passes and the graph copy are open questions 59 and 60 ([`roads.md`](roads.md#commit-stages-part-9-road-68-g-2026-10-28)). Part 10 (branch `road68-G10` on `TERRAIN-07-G`, the gate, 2026-10-29): the rebase drops the legacy terrain state with `TERRAIN-07-G`, and the commit queues its undo record's kept terrain tiles after its last stage, so their bake no longer takes the commit's cores; every populated first commit takes 9.6-13.8 ms at 10k-100k (control 21.1-27.5), every later sample at most 7.5 ms, products and agent records bitwise. Questions 58 (b), 59 (b) and 60 (a) are the user's decisions (2026-10-28), carried to `ROAD-68-H` with the locality growth at 100k remote sites and the economy contract's fiscal means ([`roads.md`](roads.md#commit-stages-part-10-the-gate-road-68-g-2026-10-29)).
- `ROAD-68` pre-D review fixes (branch `road68-fix`): a footpath beside a crossable arm moves only its mouth, and its zebra stays right outside the corner (user decision, [open question 17](roads.md#road-68-open-questions)); footpaths join the sidewalk where their centreline meets it, also between the crossing and the mouth. Footpaths on both sides of a road end lay out, junction profiles rank their corridors by a documented geometric rule in `f64` with the layout's arm directions, node moves and road removals re-solve the profiles they reach, and the remaining silent skips reject placements. See [`roads.md`](roads.md#pre-d-review-fixes).
- `ROAD-68` pre-D (branch `road68-pre1`): footpaths join road junctions (D5, [open question 14](roads.md#road-68-open-questions)). A footpath at a road node is attached to the sector it lies in: its ribbon meets the sidewalk's outer boundary on shared vertices at sidewalk height, and the profile solve pins its end there. Footpath-only nodes lay out as ordinary arms, footpath lanes end at their layout mouths and join the corner walks, dead ends keep a turn-back connector, and road arms keep their crossings. A bend whose crossing does not fit on its first arm crosses on the other ([open question 13](roads.md#road-68-open-questions)). See [`roads.md`](roads.md#footpath-junctions-and-the-bend-crossing-fallback-pre-d).
- `ROAD-68` pre-D (branch `road68-pre2`): the junction profile solve derives every physical profile from its control polyline and the final topology, never rewriting control or ranking roads by build order; junction layouts read control geometry; strokes pin only to carriageways. Flat reference junctions are bitwise independent of drawing order; slopes remain [open question 16](roads.md#road-68-open-questions). A straight width change now tapers linearly along both approaches (D4) instead of stepping at the node, and nearly straight joins miter without sliver strips. See [`roads.md`](roads.md#edit-order-independence-pre-d).
- `ROAD-68-C` follow-up 2 (branch `road`): every degree-two node crosses once again, as the legacy rule did (user decision 2026-10-24, [open question 12](roads.md#road-68-open-questions)): a bend on its node piece right outside the curve, a pass-through node on its arm's span beside the node, with kerb points from the span's section row there. Walkers can change sides at every node, so the walking planner's whole-network proof holds again, on the street-grid benchmark city too. See [`roads.md`](roads.md#one-crossing-per-degree-two-node-follow-up-2).
- `ROAD-68-C` follow-up (branch `road`): curb returns are 3.5 m (D1), and pedestrian crossings come from the junction layout: each zebra fills the 3 m straight approach right outside the curve on the node piece, sidewalk lanes end on its crossing line, corner walks follow the layout's sidewalk, and spans carry no zebras. Bends cross only where forced, so walkers change sides only on crossings ([open question 12](roads.md#road-68-open-questions)). See [`roads.md`](roads.md#tighter-corners-and-junction-crosswalks-follow-up).
- `ROAD-68-C` (branch `road`): junctions, bends and road ends render again as node pieces built from their junction layouts: carriageway core, curbs, sidewalks and curb faces sharing exact mouth sections with the spans, heights on each node's solved plane. Graph clips and the profile solve's hard zone come from the layout mouths, obtuse corners between two- and four-lane arms fit by extending the wider arm backwards, and layout failures reject placements with reasons. A four-way node piece builds in 0.071 ms. See [`roads.md`](roads.md#road-68-c--junction-layout-and-node-pieces).
- `ROAD-68-B` (branch `road`): roads render again as constructive span pieces (carriageway, curbs, sidewalks, footpaths and curb faces) between the graph clips, with lane markings, street lights and signs on their sections. Height, band, ray, overlap and lane queries answer from the rendered triangles through a 32 m query-cell index, so lanes snap and buildings place on their frontage again. Junction, bend and terminal areas stay empty until `ROAD-68-C`. A 100 m span builds in 0.017 ms. See [`roads.md`](roads.md#road-68-b--profiles-and-spans).
- `ROAD-68-A` (branch `road`): the legacy road-surface compiler (`surface/`, 432 files) and the asynchronous road preview worker are removed. Consumers read the empty `roadbed/` façade, so roads render nothing and buildings cannot be placed until `ROAD-68-B`; the road preview validates synchronously. Tests that need road geometry are disabled until their gate. See [`roads.md`](roads.md#road-68-a--remove-legacy-stand-up-the-façade).
- `VEG-25`: trees no longer turn darker as the camera comes within 60 m. The near trees' detailed shadow casters shaded their own crowns; they now stand back from the sun as the far casters do, and the ground shadows are unchanged. See [the shadows paragraph](terrain.md#authored-trees-silhouette-shadows-yard-plants-and-rocks-2026-09-27).
- `RENDER-16`: an overcast or stormy sky no longer shows a grey stripe on the horizon at night or a lilac one at dusk. The far cloud layer now fades into the sky's horizon haze. See [`terrain.md`](terrain.md#14-terrain-site-ground-water-and-lighting-materials-are-runtime-presentation).
- `VEG-26`: forest and brushed trees keep `3 m` off footpaths and sidewalks and `4 m` off lamp poles; a path drawn later clears the trees beside it. Yard plantings keep their layout. See [`terrain.md`](terrain.md#local-vegetation-experiment-v01).
- `VEG-25`: tree shadows now start at the trunk and move smoothly with the sun. Trees near the
  camera cast from their own model, at a frame cost of about 2-3 ms. See
  [the shadows paragraph](terrain.md#authored-trees-silhouette-shadows-yard-plants-and-rocks-2026-09-27).
- `WATER-04`: lake reflections no longer stair-step at the shore, trees in them keep their size as you move, two lakes no longer flip between high and low quality, and the camera stays above the water. The Rainy afternoon look is hidden until rain ships. See [`terrain.md`](terrain.md#14-terrain-site-ground-water-and-lighting-materials-are-runtime-presentation).
- `WATER-04`: buildings now reflect in lakes. The planar reflection pass mirrors each building
  batch through one shared proxy, within 1 km, at no measurable frame cost; bridges, hedges and
  ground roads are not reflected yet. See
  [the reflection buildings contract](terrain.md#14-terrain-site-ground-water-and-lighting-materials-are-runtime-presentation).
- `ROAD-64`: the inside of a curve through a junction no longer gets a second sidewalk, and zebra crossings sit square to the road with even kerb margins and are worn paint in the asphalt itself, painted over patches and drains. See [`roads.md`](roads.md#pedestrian-junction-crossings).
- `TRAFFIC-03`: cars no longer turn around where a footpath joins a road; footpaths no longer count as junction arms for cars' connectors. A road ending in a footpath is still not a dead end, so cars do not turn around there (upstream's `NET-07` U-turn rule). See [`traffic.md`](traffic.md#junction-connectors).
- `TRAFFIC-04`: walkers no longer cut across the lawn where curved roads meet; bends and Y junctions get sensible clips. Saved bends keep their old clips until redrawn. See [`roads.md`](roads.md#pedestrian-junction-crossings).
- `ZONE-07`: on curved streets, driveways reach the road and neighbouring yards share one hedge across the wedge between their lots. See [`earthworks.md`](earthworks.md) and [`asset_editor.md`](asset_editor.md#yard-hedges).
- `ROAD-54`: road placement now refuses hairpins tighter than the road, junction arms closer than 25° and junctions with more than six arms, and says why. Steep grades wait for the hill policy. See [`roads.md`](roads.md#road-geometry-validation-road-54).
- `ROAD-60`: Finnish crossing signs stand at every zebra, at the near edge of the stripes, speed-limit signs where the limit changes or after the junction of a long street, and warning signs (steep hill with its percentage, bends, uneven road) on the awkward roads placement still accepts. Cosmetic for now. See [`roads.md`](roads.md#road-signs-road-60).
- `TRAFFIC-05`: walking is priced at walking pace instead of the road's speed limit, so trips longer than about 280 m now drive. See [`entrance_and_exit.md`](entrance_and_exit.md#mode-policy). Lane heights now follow the road surface in the simulation itself, not only where a chunk is drawn, so a session continues identically after save and reload; see [`traffic.md`](traffic.md#current-scope).
- `RENDER-26`: at night the cars' lamps glow and the nearest cars' headlights light the street; since `TOOLS-42` the cars are the bundled pack's own models. See [`vehicles.md`](vehicles.md#vehicle-models-and-lamps-render-26).
- `ROAD-59`: street lights along every road and footpath, Finnish models placed in Rust along whole streets, poles of meeting streets kept 12 m apart; at night lit roads and lamps read from across the map, lamps past the 32 real lights are lit inside the materials with the real light's maths, so far streets keep their contrast and walls light up at any distance; past 500-700 m a coarse lamp light map keeps streets lit over 8 km around the view. See [`roads.md`](roads.md#street-lights-road-59).
- `ROAD-56`: roads look Finnish: worn grey stone-mastic asphalt that fades light with age, long trench patches, manholes and drain grates, ruts only on busy roads, granite kerbs, sealed cracks and patches, and white lane lines with Traficom dash lengths (1 m / 3 m up to 50 km/h, 3 m / 9 m above) instead of the yellow centre line; two-lane residential streets are unmarked. See [`roads.md`](roads.md#finnish-road-surface-and-markings-road-56).

- `ROAD-55`: footpaths now connect to sidewalks and to each other at junctions, so walkers can route along them. Before, the junction builder skipped them and no walker could ever reach one. See [`roads.md`](roads.md#pedestrian-junction-crossings).

- `ROAD-65`: saves no longer break after a terrain-brush stroke or an undo while agents cross junctions. Both rebuild every lane, and agents now keep their lanes by identity instead of by the old lane number. See [`roads.md`](roads.md).
- Trip failure log (2026-10-13, `DEBUG-06`): every trip failure in the movement tick logs a
  line on `events`. A line names the agent by render id with its row, kind and mode, where it
  was, its destination, the reason from the failure site's own data (missing turns and roads,
  the planner's rejection of each exit candidate, stale access plans, departures that cannot be
  planned) and what happens next: a replan, a retry with its failure count, or the watchdog's
  recovery home or to a border. Records are collected during the parallel pass under a lock
  taken only on failure and logged after it in agent order. Repeats are quiet for a simulated
  minute. Past 20 per place or 200 per minute, failures fold into one summary per reason. The
  agent inspector's `Last failure` row shows the inspected agent's latest line. See
  [`debug.md`](debug.md#trip-failures).
- Road rejection reports (2026-10-13, `DEBUG-03`): every refused road stroke, whether refused by
  the road tool's click check or the simulation's commit, logs on `events` why (the check's
  reason and numbers), where, and the stroke itself, then a `road_attempt` line with the exact
  points, lanes, snapping and road generation. Plans refused for a failed check now name that
  check instead of a plan state. The console dump writes its save first and names it.
  `./run.sh --replay-road-attempts <dump>` loads that save in a throwaway profile and replays
  each attempt, reporting whether the refusal reproduces. See
  [`debug.md`](debug.md#road-rejections).
- Agent inspector (2026-10-13, `DEBUG-05`): with no tool active, a click on a car, bike or
  pedestrian on a road opens a window beside the cursor (draggable and resizable, like the
  Building Inspector) with its mode, state, speed, activity, lane, route progress and its home,
  work and destination as links that frame the building and open its inspector. The route is
  an outlined line of constant screen width, readable from far away; panning stops the follow
  but keeps the inspection until Esc, and Follow returns to the agent. Its route is drawn from the agent to the
  destination door, walked with the movement tick's own lane and connector rules. The camera
  follows the agent's drawn position, with zoom and orbit still working, until Esc, the close
  button, a miss, a world load or the agent's removal (explained on `events`). The selection
  lives in the agent system and is repaired in O(1) at swap-remove; picking reads the lane
  occupancy snapshot near the click. There is no source building: agents do not store where a
  trip began. Since 2026-12-26 it is a card at the left edge like the building's: a name, how they
  travel, where to and how far, what keeps them from it, home and work; the debug data goes to
  `events`. See [`debug.md`](debug.md#agent-inspector).
- Junction connector overlay (2026-10-13, `DEBUG-04`): the `junction_connectors` visual mode
  draws the connector arcs cars drive through junctions near the camera, straight from the lane
  geometry. Its views color them by whitelist (`arcs`), turn speed cap (`speed`) or cars on them
  (`occupancy`), or add the road lane lines (`lanes`). With no tool active, a click focuses one
  junction and logs its connectors on `events`. While the view is on, a stall detector logs each
  car stopped on a connector for 10 simulated seconds, with the blocking car or the cause. The
  mesh rebuilds only on network, view, focus or camera-chunk changes. With the view off it does
  no work and nothing runs on the simulation tick. See
  [`debug.md`](debug.md#junction-connectors).
- Debug visual modes (2026-10-12, `DEBUG-02`): the terrain, grass, building-site, pedestrian VAT
  and terrain residency (force LOD1, full world) debug views now switch at runtime from the
  console's Visual modes pickers or the `visual` command. Launch flags set only the starting
  value. Terrain and grass views are global shader uniforms, so a switch touches no patch
  material. Residency switches go through normal streaming, with no teardown. Mode names and
  parsing moved to Rust (`debug::visual`), and the `pedestrian_vat` offsets view is now
  `offsets`, since `off` means no view. See [`debug.md`](debug.md#visual-modes).
- Debug system (2026-10-12, `DEBUG-01`): Rust and GDScript debug output now share one fixed
  channel registry in a single atomic, so a disabled call is one relaxed load with no
  allocation. Enabled lines keep their `[DEBUG:<tag>]` stdout text and also join a 4096-line log.
  Traffic lines now print to stdout as `[DEBUG:traffic]`. An always-on, buffer-only `events`
  channel keeps engine warnings and errors and road-tool rejections. The `§` key opens the
  in-game console on every scene: Log, Perf and Channels tabs, commands, Copy, and Dump to
  `user://debug/`. GDScript no longer parses `METRUM_DEBUG*` variables. Under a bare
  `--debug`, `terrain`, `buildings`, `perf`, `traffic`, `sim` and `lighting` are opt-in. Rust,
  Godot bridge and asset suites pass. The matched agent-tick run is within spread. Access ingress
  measured +5.3% in the default build and −0.6% with code alignment forced, which confirms code
  placement. See [`debug.md`](debug.md). `agent_benchmark`
  compiles again: the `Building` electricity fields are public. `PERF-06` tracks a shorter
  agent-tick check. The Kuopio replay fixture hash in `placements.json` is repinned to the
  file `51cc4ca0` re-saved for save format 83, so `test_road_terrain_replay.py` passes again.

- Routing performance follow-up (2026-10-11): `NET-02`–`NET-05` track exact CCH hot-path
  improvements, nested dissection/elimination-tree queries, bucket many-to-many commutes and
  restricted CPU sweeps. `NET-02` is done against `03c1cf45`: query time falls 35–38% at
  10k/100k; four matched 10k economy pairs improve the hour 35.50 → 25.13 ms and the day
  9.22 → 9.01 ms, with identical paths, records and five growth reports. All 2,298 library
  tests and four growth tests pass. `ECON-13-B` stays open; the full 100k economy benchmark
  was not rerun for NET-02. `NET-03` now gives a further 21–29× point-query speedup at
  10k/100k and fixes `NET-06`; all 2,303 library and four growth tests pass. Its changed
  route ties/f32 sums alter populated-city records. The 10k hour improves 24.99 → 11.14 ms,
  but the day regresses 9.09 → 14.15 ms. `NET-04` is complete: exact bucket commutes preserve
  records and reduce the 100k open-job query matrix 61×; the full daily mean falls 6.2% in one
  pair. `NET-05` is a measured production no-go; its scalar/eight-source prototype stays test-only;
  the user deferred 1M runs. See the
  [routing plan and measurements](entrance_and_exit.md#cch-routing-performance-track-net-02net-05).
  `NET-06` now has an independent regression: the previous hierarchy priced a required
  5-second loop as zero. The replacement charges it correctly and also preserves required
  return detours. All five independent growth reports remain byte-identical.

- Economy performance contract (2026-10-12): `ECON-13` is closed and replaced by a standing
  [contract](economy.md#performance-contract-perf-01perf-05). It uses saved 10k and 30k cities,
  one simulated day per tier, deterministic work-count scaling (≤1.2× the household ratio) and
  fixed time budgets (10k: 40 ms per hour, 10 ms per day; 30k: 3×), in at most 5 minutes. The 100k
  tier is deferred. `PERF-01` builds the runner, `PERF-02` per-phase checks, and `PERF-03`–`PERF-05`
  track the known superlinear costs.
  Implementation started 2026-10-13: snapshot-backed runner, phase attribution, conservative
  diff selection and short locality gates are wired. The short agent and locality contracts
  pass initial release checks. Completing bulk lane-height initialization fixes exact 10k
  save/load continuation. The 30k probe found omitted retained commute quotes; save version 86
  now persists them without changing their daily pricing cadence. Preserving pending network
  retries fixes another continuation mismatch; both tiers now pass at day 12. A complete cached
  run with physical-core affinity finishes in 55.20 seconds; locality and short agent gates pass.
  `PERF-02` and `PERF-06` are complete. The 30k daily budget and census/owner/staffing/supplier/job
  work bounds fail. Stable workplace and movement query ownership now makes all work counters
  match across three fresh runs per tier, with unchanged next-day records and 125 targeted
  regressions passing. All five growth reports remain byte-identical; busy-city and queued
  save continuation pass. Active-window coverage and full economy acceptance remain pending.
  A short staffing experiment removed only four daily trials at 30k and was reverted;
  fresh five-report references are retained for the remaining census and search changes.
  Opt-in funding-input traces complete in 3.15/10.06 seconds at 10k/30k. They identify one/four
  unchanged execution inputs; reusing only those would still fail census scaling (3.5395×).
  The remaining census fix must address changed inputs or eliminate additional full passes.
  Exact import-quote reuse within closure retries now cuts staffing trials to 60,333/291,769
  at 10k/30k, preserving next-day records and passing 118 targeted regressions. The 4.8360×
  ratio still fails the 3.4176× limit. All five growth reports remain byte-identical and
  recovery/expansion/save-load checks pass; full acceptance remains pending.
  Hourly placement/removal counters now enforce fixture coverage: fresh short day runs show
  churn in only 8/24 intervals at 10k and 20/24 at 30k. Both snapshots fail `PERF-01`
  coverage; next-day records and previous work counts remain unchanged.
  Early and later continuation scans rule out every day-4–18 midnight boundary. The historical
  every-hour observation was for 100k; choosing a different boundary in this window cannot
  satisfy the unchanged 10k/30k fixture requirement.
  Snapshot revisions now include runtime economy and demand TOML inputs. Fresh regeneration
  preserves exact continuation and previous records/counts; the cached full contract takes
  56.05 seconds, with the same nine failures. Configuration invalidation and 14 runner tests pass.
  Local-input funding now skips an unused import-priced inventory valuation. All 122 targeted
  tests pass; short day checks preserve both records and all work counts. The 30k daily sample
  remains over budget at 34.57 ms; no additional contract gate is closed.
  A normal fiscal-policy stress case now demonstrates hourly removals throughout days 16–25
  at both tiers. Loading now rebuilds vacancy/admission indices after restoring the asset
  registry, fixing the extra unhoused household. Twenty focused regressions pass; both stress
  continuations match every hourly record and churn count in 11.26/31.82 seconds including
  preparation. The integrated two-workload runner passes 19 unit regressions. Loading also now
  preserves valid immediate network replans after demolition; 33 save regressions pass and both
  fiscal snapshots pass exact agent continuation and 24/24 churn coverage. The expanded contract
  finishes in 67.16 seconds, with 31.72 seconds of initial 30k fiscal generation reported separately.
  Thirteen limits fail: the original seven, plus four fiscal time budgets and fiscal supplier/CCH
  scaling. Original records/counts remain identical; phase, locality and agent checks pass.
  Demand now reuses the existing cell-generation completeness cache while deriving every dirty
  lot region. A fresh full contract takes 64.91 seconds: fiscal hourly samples pass at
  30.17/85.62 ms; eleven limits remain, including daily settlement and work scaling. All four
  next-day records, work counts and churn sequences match the retained pre-cache build.
  Recovery, expansion and the corrected four-test growth run pass; all five reports are
  byte-identical. A fixed-cost profit bound was tested and removed because it reduced no work
  counts. Household claims now defer downward eligibility-index updates until acceptance,
  preserving immediate release and rollback semantics. All 179 targeted regressions pass;
  the full contract takes 65.36 seconds with the same eleven failures and unchanged records
  and work counts. Fiscal daily samples are 28.01/91.48 ms. Four growth tests plus recovery and
  expansion pass; all five reports remain byte-identical.
  Recurring supplier quotes now bypass spatial search for empty resources using existing indices.
  All 238 targeted tests pass; records, churn and other counters are unchanged. The full contract
  takes 64.50 seconds with ten failures: fiscal supplier searches are now zero, while baseline
  searches fall to 20,978/105,798 and still fail scaling. Four growth tests plus recovery and
  expansion pass; all five reports remain byte-identical.
  Both workloads retain independent time/work gates because bankruptcy sharply reduces employment.
  Fresh opt-in staffing attribution preserves both baseline records and all work counts:
  30k successful trials alone exceed the scaling allowance. Failed-worker pruning cannot close
  `PERF-04`; the next target is repeated successful funding evaluations/passes (see economy.md).
  `PERF-03` now has allocator-owned, allocation-free worker-change tracking across employment,
  agent removal and bulk recounts. All 362 targeted tests and four unchanged cached days pass.
  Census counts and acceptance failures remain unchanged.
  The journal now also covers productive area and operational eligibility. All 375 targeted
  tests and four unchanged cached days pass; an opt-in 30k assertion validates nine complete
  execution-pair journals and six conservative layout-change fallbacks. Funding now reuses unchanged
  production-market chunks; 379 targeted tests and four unchanged cached days pass. Its full
  cached contract takes 63.95 seconds; phase, locality and agent checks pass, while ten limits
  remain open. Fresh import-plan attribution rules out a broader capital guard alone as the
  staffing fix. Fresh growth integration, recovery and scarce-labor expansion regressions pass;
  all five reports remain byte-identical. Full funding reuse remains pending.
  Exact import-plan handoff now passes 131 targeted tests and preserves all four cached-day
  records/churn. Baseline staffing trials fall to 56,488/251,537, still above the scaling limit.
  The full cached contract takes 64.15 seconds: phase, locality and agent checks pass, with the
  same ten failed limits. Fresh growth integration, recovery and scarce-labor expansion tests
  pass on the handoff build; all five reports are byte-identical. A short fiscal trace identifies
  household reservations for rejected plans as the next daily-cost investigation. Exact-key
  diagnostics now find reusable rejected queries covering 82.50%/84.12% of daily visited
  candidates at 10k/30k. Production reuse now retains exact rejected single-output quantities
  and restages receipts before any later acceptance. It passes 147 targeted tests and preserves
  all four cached-day records, churn and work counts. The full contract takes 64.20 seconds;
  phase, locality and agent checks pass, but the same ten limits remain open. Fiscal daily
  samples are 22.21/72.67 ms, still over budget; no matched speedup is claimed. Fresh growth
  integration, recovery and scarce-labor expansion tests pass; all five reports are byte-identical.
  **Scope clarified 2026-10-14:** the fast benchmark suite is the deliverable and is complete
  (`PERF-01`, `PERF-02`, `PERF-06`). Scaling fixes (`PERF-03`–`PERF-05`) are parked.
  The suite continues to report the ten known limits without requiring their repair. Use
  `./run.sh --perf-contract`, `--phase census`, or `--agents`; see economy.md for routine commands.

- `ECON-13` (2026-10-12): test-only work counters (`debug::work`,
  `benchmark_populated_work_counts`) show the 100k scaling gap is algorithmic: proposed site rows
  grow 67×, execution-epoch censuses 6.4× and market copies 12.8× for a 10.2× city. Proposed
  site rows now update only the buildings and parcels named by new allocator and zoning change
  logs, behind a separate exact proposed-site index. The hourly pass plans on the live economic
  books inside per-book pass journals and restores them exactly instead of copying them. All
  library tests, five growth reports and populated records match; test builds fingerprint the
  live books after every pass. 10k: 8.17 ms/hour, 8.31 ms/day (from 8.72/8.79, p = 0.0286);
  100k: 111.38/174.93 ms (from 115.46/181.52). `ECON-13-B` is rewritten as per-phase work-count scaling (≤1.2× the
  household ratio) plus a fixed 100k budget (400 ms/hour, 100 ms/day). The old same-build ratio rose
  whenever linear work got faster. Execution epochs borrow their census books too, so copied
  rows are 0. B still fails on execution-epoch censuses, staffing and search fan-out; paused. See the
  [record](economy.md#econ-13-work-counts-and-live-book-planning-2026-10-12).

- `ECON-13` (2026-10-11): economy prices read a per-lane frontage delay published once per
  operational hour (`TransitNetwork::publish_frontage_prices`); agent trips keep the per-second
  live delay; save format 85 stores both. The funding census pins operations that cannot profit
  even at their best possible prices, and customer propagation prepares the business layout
  itself, so a loss-making supply cycle resolves in 2 censuses at any length. Latest routing
  measurements fail `A/B` (10k day 14.33 ms; 100k hour/day 20.37× / 84.18×) and freshly pass
  `C/D`. The 10k spike includes 55.97 ms of dirty lot regeneration; funding preparation remains
  expensive at 100k. Exact follow-up candidates separate explicit-site cell invalidation from
  terrain publication, index road-surface clearance, skip authored-parcel scans when none exist,
  and combine existing border quote minima. Cached entrance geometry and exact shopping
  shortlist/proof reuse, narrower walking-proof invalidation and bounded freight replacement
  plus exact lattice overlap, repeated-clearance and pedestrian-prefix reuse bring two
  10k runs to 9.22 ms/hour and 10.45 ms/day. One complete 100k run averages 134.95 / 287.73 ms
  with the same final record; A/B still fail (14.64× / 27.54× scaling). All five growth reports
  are byte-identical. Complete freight-quote replacement and customer-tree traversal preserve
  records but do not establish a full-run gain. Exact customer/price dependency checks pass;
  compact connectors, a turn-completeness proof, equivalent query keys and shared entrance
  projection pass. Entrance-input/allocation retention also passes correctness checks, but its
  10k 10.03/10.53 ms and 100k 143.99/305.38 ms measurements establish no further improvement.
  Car-access-only updates and parallel entrance/removal maintenance pass 2,317 library tests
  and preserve all reports/records. Their fresh 10k means are 9.59/10.10 ms and one 100k run
  measures 140.87/264.65 ms. Household remaps, retained car membership, constant-time ring
  bounds and exact freight affordability bounds pass 2,322 library tests and preserve all
  reports/records: 10k 9.38/10.34 ms, one 100k run 143.02/252.15 ms. A/B remain open at
  15.24×/24.38×. Exact freight-door retention and shared household visit labels now pass
  2,324 library tests and all growth reports. Latest 10k means: 9.46/10.02 ms; one 100k run:
  136.34/256.70 ms (14.41×/25.62×), with unchanged records. A/B remain open. Exact-price
  affordability masks pass 2,327 library tests and all unchanged reports/records, but
  10k 9.36/10.05 ms and 100k 138.15/255.01 ms establish no overall gain. The trial remains
  under performance review. Borrowed cell footprints and shopping-shortlist pruning pass
  2,329 library tests and all reports; 10k 9.48/10.10 ms and isolated cell timings establish
  no gain. Component-wide eligibility counts pass 2,330 library tests and all reports:
  10k 9.28/10.03 ms, one 100k 135.22/215.71 ms (14.57×/21.51×), records unchanged.
  Clipped chunk scans, same-frame cell exclusion and cached shopping distances pass 2,334
  library tests and all reports. Their two 10k runs meet A's budget at 9.23/9.67 ms, with
  unchanged records. One 100k run measures 129.43/205.53 ms (14.01×/21.25×), preserving
  records; B still fails and final repeat acceptance remains pending.
  The workplace-cache hasher also passes 2,334 library tests and all reports: 10k
  9.30/9.66 ms, one 100k 129.00/203.78 ms (13.87×/21.09×), with identical records.
  Its isolated lookup gain does not establish a significant whole-city improvement.
  Shared commute-cache stripes pass 2,336 library tests and all reports: 10k 9.26/9.62 ms,
  one 100k 122.96/201.52 ms (13.28×/20.95×), preserving records. B remains open. A fresh
  daily trace identifies 32–34 ms of proposed-site preparation. Exact entrance reuse passes
  2,337 library tests and all reports: 10k 9.24/9.91 ms and one 100k 121.72/200.62 ms
  (13.18×/20.25×), preserving records without a clear overall gain. Tied-radius maintenance
  and household walking-proof reuse are committed as `5a268e64`. The unsuccessful recurring-
  supplier bound trial was removed.
  A diagnostic initialization stack overflow was
  fixed by allocating the fixed crash-recording ring once on the heap.
  Continued exact fixes are authorized, preserving economic decisions and
  job-lock timing. See the [status](economy.md#routing-follow-up-2026-10-11).

- `DEM-02` done (2026-10-11): residential need and the workforce calendar count
  arriving households and their adults from admission's own applicant stream, not one home or one
  worker per job. The calendar credits those adults net of the store workers their shopping
  needs, and a store short only of workers opens with the crew the calendar can supply.
  `GrowthScenario::producer_town` adds a farm, mine and power-plant town. All three exit criteria
  pass on one build; all library and growth tests pass; 10k timing is unchanged. See the
  [exit-criteria status](demand.md#exit-criteria).

- `DEM-02` level changes (2026-10-10): the upgrade family (`asset_set`) is optional. Zoned
  buildings without one change level to an unfamilied asset with the same zone, density and lot
  footprint at the next level, chosen by a stable per-site hash; family members stay within their
  family. A pre-zoned player save with four unfamilied level-2 houses now records 85 residential
  upgrades in 60 days (none before). Level changes now refresh the yard (hedge/planting) of the
  new asset and play a 2.5 s render-only rise of the new model (visually accepted in game); the
  simulation swap stays instant. See [level changes](demand.md#level-changes).

- Docs (2026-10-10): [`economy.md`](economy.md) and [`demand.md`](demand.md) are rewritten as
  current-state specifications. Their previous contents, including the `ECON-14`/`DEM-02`
  diagnoses, implementation logs and dated measurements, moved verbatim to
  [`archive/economy_history_2026-10-10.md`](archive/economy_history_2026-10-10.md) and
  [`archive/demand_history_2026-10-10.md`](archive/demand_history_2026-10-10.md); links to dated
  evidence now point there.

- `ECON-10`: the developer economy editor is removed: its scene, scripts, Tools menu entry,
  `--economy-editor` mode, sandbox playback, scenarios, controllers and JSON export. Economy data
  is hand-edited in `economy/profiles.toml` and validated when the game loads it. See
  [economy profiles file](economy.md#economy-profiles-file).
- Idle frames against upstream `7e471302`, whole branch (M2 Pro, 1080p, idle p50): Kuopio
  overview `16.0 -> 11.6 ms`, close `13.3 -> 9.5 ms`, forest `13.3 -> 9.7 ms`, cliff
  `12.5 -> 8.8 ms`. Upstream skips the Kuopio pack's hedged houses, so town poses and load
  times do not compare. See [branch acceptance](terrain.md).

- `UI-05`: the Building Inspector shows one building at a time; clicking another building
  replaces the open window instead of stacking a new one. See [`ui.md`](ui.md).

- `UI-06`: Max FPS now holds in game after a restart. Starting a world no longer resets the cap
  to 60. See [`ui.md`](ui.md).

- `UI-07`: asset editor planting labels are near-white (or near-black) with a wider halo instead
  of green on the green lawn, and the yard hedge preview is translucent so labels draw over it. See [`asset_editor.md`](asset_editor.md).

- `WATER-03`: water reflects the shore and trees, the lake bed fades with the water the view ray
  crosses, and wind ripples move the surface. The lake had been lit as a downward-facing surface
  (flipped back-face normal), which pinned Fresnel at its maximum; it now uses water's physical
  Fresnel, so it is darker looking down. About `+0.5-0.9 ms` at water-filled 1080p views on the
  M2 Pro. See [`terrain.md`](terrain.md).

- `WATER-02`: lake seam slivers, hairline seam cracks and water tilting up steep banks were
  rendering faults, not the Kuopio DEM import: the water shader read terrain height with the
  watermap's layout, water borders repeated edge depth instead of the neighbour's, and shoreline
  vertices took dry terrain height. Water now stays flat at its level and terrain forms the
  shoreline. See [`terrain.md`](terrain.md).

- Options → Graphics gains V-Sync, Show FPS (top-right readout), Max FPS, Render scale (MetalFX temporal where the GPU has it, else FSR 2),
  Shadows and View distance, applied live and persisted in `user://settings.cfg`. They replace
  the `METRUM_GFX` preset environment variable and its F8-F11 hotkeys. Low shadows, reduced view
  distance and 67% render scale together take the Kuopio overview from `11.8` to `8.8 ms` on an
  M2 Pro. See [`ui.md`](ui.md).

- `TERRAIN-06`: Rust bakes per-patch relief and cliff-reach masks on the payload worker; the
  terrain shader reads them from one shared texture array and runs the cliff test only near cliffs.
  Image unchanged, idle p50 `-0.13-0.28 ms` on M2 Pro. New `cliff` / `cliff_low` benchmark poses.
  See [`terrain.md`](terrain.md).

- Idle-frame matrix: `forest` / `forest_low` poses and `METRUM_IDLE_BENCH_CANOPY_DENSITY` (now
  `METRUM_BENCH_FOREST`) measure denser canopy; at the `121.9/ha` ceiling vegetation costs up to `7.35 ms`, mostly tree vertex
  work. Benchmark runs no longer pick up the saved fullscreen state, building detail or HiDPI UI
  scale. See [`terrain.md`](terrain.md).

- `TERRAIN-03` / `TERRAIN-04`: idle frames and startup. Eleven road/site textures now import
  VRAM-compressed with mipmaps (startup `3.7 -> 1.9 s`), and the terrain shader reads four
  position-only noise fields from a texture baked once per world (`terrain_world_noise.gd`)
  instead of evaluating them per pixel. Idle p50 on an M2 Pro: overview `15.91 -> 15.01 ms`,
  town `11.17 -> 10.43 ms`, visually unchanged. A new idle-frame benchmark matrix
  (`METRUM_GAMEPLAY_BENCHMARK_MATRIX=idle`) and `tools/xctrace_report.py` support the work. See
  [`terrain.md`](terrain.md).

- `TOOLS-11`: pack rows in Options → Mods gain `Verify` (imported packs, against the kept
  `checksums.sha256`), `Show folder` and `Remove…` (to Trash; drops the enabled entry; refused for
  bundled packs and packs a running city uses). See
  [installed pack actions](asset_editor.md#installed-pack-actions--tools-11).
- `TOOLS-10`: Options → Mods gains `Import pack…`. It picks a `.metrum.zip`, refuses it unless the
  SHA-256 entered separately matches, and has Rust re-check every export rule, size limits and
  `checksums.sha256` off the main thread before staging and renaming the pack into `user://mods/`.
  Identical reinstalls change nothing; replacements go to Trash first; new packs install disabled.
  The pack scanner now skips hidden folders. See
  [share archive import](asset_editor.md#share-archive-import--tools-10).
- `TOOLS-09`: the library pack menu gains `Pack settings…` (validated `pack.toml` edits; versions
  must now be semantic versions) and `Export pack as zip…`, which writes a deterministic
  `<pack_id>-<version>.metrum.zip` plus `.sha256` sidecar off the main thread. The archive holds
  exactly the files the manifests reference, from `assets/archive.rs`, which publication now
  checks against too. See [the archive format](asset_editor.md#share-archive-format--tools-09).
- `TOOLS-08`: asset publication now writes a fresh folder containing only the files the document
  references, instead of merging into the previous one; textures, LODs and thumbnails dropped by an
  edit no longer pile up in packs. Published `colours/` names come from the current schemes, not
  editing history. Existing packs are cleaned by republishing each asset. See
  [`asset_editor.md`](asset_editor.md).
- `ZONE-05`: road-side cells now appear with the committed road instead of 9–15 frames later.
  Terrain keeps per-512 m height revisions from exactly changed samples, replacing the global
  generations that re-uploaded every visible cell chunk. While the overlay is shown, the sim tick
  regenerates edited warm chunks before publishing the edit. Chunk state polling returns four
  values per chunk. See [`zoning.md`](archive/zoning_cells_2026-12-17.md#road-commit-cell-overlay-latency--2026-09-30).
- `RENDER-14`: car render interpolation moved from GDScript to Rust (`smooth_car_render_data`,
  `nodes/sim/render/car_visual.rs`). Behaviour is unchanged: same rates, 80 m snap, height-owner snap
  and busy-support fallback. `agents.gd` now only uploads buffers. Main-thread cost for lane cars fell
  from about 1.2 µs to 0.06 µs per car (20,000 cars: 25 → 1.2 ms per frame, windowed matched A/B).
  Off-lane cars keep the native support solve. See [`traffic.md`](traffic.md).
- `EARTH-02`: fixed the missing farm-city terrain chunk caused by conflicting site/road guide
  heights and ungraded building aprons at tile sides. New Game advances terrain payload versions,
  resets camera framing and clears the old save filename. See
  [`earthworks.md`](earthworks.md#saved-farm-city-terrain-rejection-2026-09-11).
  Normal and debug cameras share terrain anchoring, initial framing, pan and zoom; debug only
  extends orbit pitch for upward views beneath terrain. Camera regressions compare both modes'
  zoom endpoints, terrain following, and transitions into and out of underground inspection.
  Cleanup centralizes camera setup and projection updates, removes empty native callbacks and
  obsolete API checks, and fixes orthographic zoom synchronization when distance bounds change.

- `ECON-08`: each farm provides one normal household slot alongside its area-scaled jobs.
  Resident adults can work on site without road trips; larger farms can hire commuters.
  Farm inspectors include resident age-group counts and shared household economy details.
  Field resizing preserves the family home. Audit fixes preserve farmhouse area through asset
  export, withdraw bankrupt vacancies, and keep families intact after automatic removal.
  Shared housing/worker rules and authored plot geometry replace duplicate and unused paths.
  The full changed-file audit also removes stale manifest-capacity fallbacks, shared-area math
  duplication and unused APIs; city diagnostics now include filled farm jobs consistently.
  See [`economy.md`](economy.md#farm-households-econ-08).

- `ECON-07`: fields reserve land against road, building and parcel placement, with matching
  checks when fields are created or resized. Farm inspectors now offer **Edit Field**; dragging
  existing vertices commits and recalculates on each valid release, with invalid moves restored.
  Drawing and resizing show the farm lot in yellow and the blocking building/yard in red.
  `ECON-06` keeps the existing staffing density with a minimum capacity of two workers per field.
  Saved fields retain reservations through load, building removal/remapping and demolition undo.
  Industry-tool cleanup runs on deactivation; inactive tools no longer reset every frame.
  See [`economy.md`](economy.md#field-placement-and-editing-econ-07) and [`ui.md`](ui.md).

- `EARTH-02` audit: rendering and structural support now share editor-consistent part yaw and
  allocator frontage transforms. Duplicate asset/lifecycle/bounds paths and the superseded
  centre-normal query pipeline are removed; vehicle footprint grounding remains active.
  CDT revision 13 invalidates old derived products. See
  [`earthworks.md`](earthworks.md#changeset-audit-2026-09-11).

- `EARTH-02`: small-lot frontage gaps now use actual imported model bounds instead of a fixed
  structural-pad radius. Buildings/usable yards remain flat; the surrounding terrain can join the
  sloping sidewalk. The reported shop passes 99 frontage probes and all eight terrain patches on
  read-only reload, without editing assets or the save. Pack reload invalidates derived sites and
  ground; CDT revision 11 excludes older cached pads. See [`earthworks.md`](earthworks.md#imported-structural-bounds-verification-2026-09-11).

- `ROAD-20`: road edits no longer rebuild a second whole-network ghost-snapping R-tree.
  Snapping streams local guides through the existing edge index without traversal/candidate buffers.
  Three matched release/headless pairs reduce side-32 T click-to-first-idle `199 → 141 ms` and
  snapshot work `40.6 → 6.1 ms`; warmed 112-edge first-road commits improve `54.1 → 39.5 ms`.
  Dense cursor queries cost about `0.10 ms` rather than `0.002 ms`; empty-network commit results
  remain inconclusive, and preview readiness is not uniformly faster. All 1,575 Rust tests, five
  Godot suites, single-worker junction replay and matched guide/graph/lane checks pass. This recovers
  commit responsiveness without attributing the historical regression to mesh-owner bookkeeping.
  See [`roads.md`](roads.md).

- `ROAD-23`: fixed compiled-preview terrain seams. Existing road coverage stays unlifted;
  transition triangles get explicit cutout contacts, and vacated terminal footprints receive
  temporary ground infill. Visual regressions now use actual clipped terrain rather than a solid
  plane: all nine fixtures have zero preview-only sky pixels, versus 142–355 before. All 1,573 Rust
  tests, five Godot suites and single-worker replay pass. Matched motion medians remain about
  19–37 ms; wide bends have fewer updates in two of three pairs, so this is a correctness fix,
  not a speedup. Terrain data remains unchanged. See [`roads.md`](roads.md).

- `ROAD-22`: compiled previews now include bends and straight continuations, with matching sloped
  terminal reprofiles. Hover validation no longer builds unused ribbons, and completed poses survive
  pending-check recovery. Isolated release comparisons reduce that validation step from `78 → 40 µs`
  (two lanes) and `135 → 56 µs` (eight lanes); total preview latency does not improve proportionally.
  Moving bends show `66–90` updates per 96 inputs at `18–19 ms` median new-mesh latency. All 1,569 Rust
  tests, five Godot suites and layout/rendered regressions pass. See [`roads.md`](roads.md).

- `ROAD-21`: junction previews now update throughout pointer motion, replacing the idle timer and
  unbounded request queue with one running job and latest-input coalescing. Unchanged retained road
  meshes are shared across CPU payloads/GPU instances; outdated display poses never authorize a click.
  Three headless captures show `40–72` updates per 96 moving inputs versus zero before, with median
  input-to-new-mesh latency `19–37 ms` (displayed pose age medians `20–50 ms`, not a 60 FPS guarantee).
  Pending checks preserve the visible junction; rejection/context changes retire it. All 1,566 Rust
  tests, five Godot suites, 48 matrix fixtures and interaction/scaling/saved-city/single-worker replays
  pass. The independent commit regression is addressed separately by `ROAD-20`. See [`roads.md`](roads.md).

- `ROAD-19`: the initial settled road preview added the compiled junction, connecting spans, sidewalks,
  curbs and markings using committed materials. Exact source-owner filtering preserves unrelated
  roads; cancellation restores resident meshes. Five cold-commit geometry comparisons and all
  1,562 Rust tests pass, plus four native Godot suites including water-only revision changes.
  Three matched process pairs put T preview readiness at about `67 ms`, versus `61–67 ms` for
  the former ribbon. The 48-layout matrix, interaction/saved-city/single-worker replays and rendered
  comparisons also pass. Side-32 preview readiness stays near `62 ms`, but T commit latency rises
  `182 → 207 ms`; the later `ROAD-20` follow-up recovers responsiveness. See [`roads.md`](roads.md).

- `ROAD-12`: road acceptance now requires complete road/terrain products before routing changes or
  charging, with bounded rollback of graph and split building references. Complete-boundary dust
  cleanup fixes the latest iso `(23, 1)` failure; the 52-road save rebuilds all five engineered
  patches through save/load. All 1,535 Rust tests and both Godot bridges pass.
  `ROAD-13` now fixes the connector's delete/redraw workflow: incremental preview retains valid
  required pieces despite unrelated frontier failures, duplicate detection ignores deleted roads,
  and bulldozing preserves distant lane identities. Exact/certified and uncached commits restore
  52 roads, six road chunks, and five terrain patches through save/load, also with one Rayon worker.
  All 1,555 Rust tests pass. See [`roads.md`](roads.md).

- `SIM-01`: terrain/water payload jobs no longer block Rayon workers on the simulation mutex.
  Busy snapshots use the existing retry protocol; completed terrain waits for nonblocking cache
  publication. The saved-city streaming replay now advances with power-plant previews on both one
  worker and the default pool. All 1,532 Rust tests and both Godot bridges pass. See [`terrain.md`](terrain.md).

- `ROAD-11`: terrain clipping resolves numeric-dust gaps using only their connected source anchors,
  so a distant curb step cannot block road/terrain publication. The iso save now produces all five
  engineered terrain patches and six road chunks on load, save/reload, and live road rebuilding.
  All 1,530 Rust tests and both Godot bridge regressions pass. See [`roads.md`](roads.md).

- `SAVE-01`: city saves include the active camera's position, orbit angles, zoom, and projection.
  Native load restores the view before renderer refresh; older saves remain loadable.
  See [`ui.md`](ui.md).

- `ROAD-10`: road/walkway mode shows parcel constraints, and every preview path checks the same
  local parcel corridor as commit. Span framing stays continuous across closely spaced profile
  samples while retaining exact node-mouth geometry. See [`roads.md`](roads.md) and [`zoning.md`](zoning.md).

- `BUILD-01`: explicit farms and service/industry buildings restore their saved fractional road
  frontage instead of moving to grid cell zero. Placement and load share the transform calculation,
  preserving the saved support plane and rebuilding site footprints at the correct position.
  See [`building_allocator.md`](building_allocator.md).

- `TRAFFIC-01`: saves preserve directed sidewalk lanes and junction connector endpoints through
  lane rebuilds and graph compaction. Load restores lane heights and entrance caches before agent
  references; version 57 saves recover junction routes from saved topology and positions.
  See [`traffic.md`](traffic.md) and [`entrance_and_exit.md`](entrance_and_exit.md).

- `ROAD-09` / `ZONE-02`: road/terrain clipping preserves exact tile boundaries and short canonical
  edges; save/load preserves road grades instead of resnapping roads to terrain. Curved parcel-run
  spacing validates its final attachment, and existing invalid endpoint parcels use the save
  quarantine lifecycle. See [`roads.md`](roads.md) and [`zoning.md`](zoning.md).

- Road placement no longer applies the Godot-only 90-degree spline guard or exposes the dead
  `Too steep` rejection; standard-road grade targets now shape and diagnose the generated profile
  without acting as player limits. Exact surface compilation remains a transactional integrity gate.
  Two logged ordinary continuation/T-junction regressions now compile reliably because canonical
  same-material band fragments retain profile authority across their ownership seams, while
  genuinely unanchored bands remain rejected. Bounded candidate validation also retains successful
  required artifacts when an unchanged excerpt-frontier node fails its cold context compile, rather
  than misreporting that unrelated failure as a road rejection. Terrain CDT source recovery now
  also preserves ownership for junction boundary edges shorter than `1 mm` when their endpoints
  occupy distinct canonical cells, preventing a successful commit from being hidden by the atomic
  terrain/road upload guard. See [`roads.md`](roads.md).
- Road benchmark schema 3 separates unprofiled release measurement from CPU/GPU diagnostics.
  Add `--gpu-profile` to a windowed road workload to retain Godot GPU stage timings in its log;
  runtime metadata marks the capture as profiled, excluding it from acceptance comparisons.
  The RX 7900 XTX / 1080p repeat with grass mipmaps and the window left stationary passes all
  48 fixtures in each run: median periodic GPU time is 0.630 ms; unprofiled road-operation frame
  intervals average 16.360 ms and reach 40.742 ms. Longer intervals therefore recur without
  reported desktop switching, but their cause remains unresolved: these are CPU callback
  intervals, not GPU presentation timings. This is an empty, paused road fixture. See
  [`roads.md`](roads.md).
  `./run.sh --benchmark-gameplay-roads[-headless]` defaults to 48 paired flat-terrain fixtures,
  resetting the world per case. Select `scaling` for fixed local edits with larger remote grids,
  `interaction` for prepared/dragged/immediate-click paths, or `saved` for pinned edits in a city.
  Authored Kuopio matrices remain diagnostic options. Metrics separate readiness, atomic render
  acknowledgement, idle settlement, frame intervals, and generation-matched command stages.
  Summaries no longer pool initial roads with junction edits or report tiny-sample maxima as p95.
  Strict paired reports reject mismatched inputs/settings and profiled captures. All Criterion
  targets compile again, real mutations complement no-op controls, and normal tests check benchmark
  API drift. Flat-world setup also fixed dirty flags with empty patch ledgers that prevented render
  settlement. The side-32 stress fixture now completes: local span footprint exports fix the
  `ROAD-14` integer-overlay overflow, preserving precision, authored endpoints, and full
  render/earthwork outlines. All 1,024 grid degrees and 1,984 edges validate before local edits.
  Contracts: [`roads.md`](roads.md).
  The first measured optimization reuses existing triangle grids for visible road-height queries.
  Across three matched release/headless process pairs, local T click-to-ready medians fell from
  `252 → 65 ms` with 112 background edges and `1140 → 139 ms` with 480; empty-network results
  remain within noise. Strict output checks also exposed and fixed dropped guides on lock
  contention (`ROAD-15`) and nondeterministic split-created edge IDs (`ROAD-16`). Both comparison
  binaries include those correctness fixes; guide counts and graph/lane cardinalities match.
  All 1,544 Rust tests, eight report checks, three Godot bridge suites, 48 paired layout fixtures,
  and interaction/authored-terrain replays passed for that first optimization.
  The next pass retains per-edge guide geometry against exact mesh/terrain dependencies and
  incrementally maintains CCH contraction scores. It also fixes discarded routing alternatives
  and premature query termination (`ROAD-17`). Three matched process triplets at side 32 show
  local T click-to-first-idle `3731 → 202 ms`, routing `3437 → 21 ms`, and an additional
  `359 → 202 ms` response reduction from guide reuse with the router held fixed.
  All 1,553 Rust tests and bridge/interaction/authored-terrain replays pass. These are headless
  road-edit measurements, not whole-game FPS. That pass's warmed empty-network first stroke
  regressed `36.2 → 41.2 ms`; subsequent T latency was unchanged. `ROAD-18` now removes the
  uninterruptible command sleep and publishes completed edit snapshots between fixed movement
  ticks. Three new matched warmed pairs improve first-road response `43.7 → 30.8 ms`
  (`16.1–36.3%` across pairs), with queue wait `7.33 → 0.079 ms`. Side-32 controls retain the
  large-grid gains with matching guide/graph/lane output; their additional speedup is inconclusive.
  All 1,557 Rust tests, eight report checks, three Godot bridge suites, 48 paired fixtures,
  interaction and saved-city replays pass. See [`roads.md`](roads.md) for measurement limits.
  Earlier schema-2 optimization passes removed duplicate exact preview/commit validation, cached
  target-group geometry and quantized ownership predicates, spatially indexed rail/seam coverage,
  eliminated repeated contour and source scans, and handed exact preview-produced junction
  rail/ownership/arrangement topology to the matching commit. On the same headless baseline
  three-repetition workload, total runtime fell from `14.28 s` to `9.84 s`; fixture p95 fell from
  `687/832/988 ms` to `422/442/442 ms` for bend/T/four-way, while commit p95 fell from
  `229/328/463 ms` to `96/83/83 ms`. Instrumented four-way commit compilation replays the
  junction rail stage in about `2.8 ms` and skips the prior height/arrangement/triangulation block;
  road-triggered terrain regeneration, road-mesh precompute, and terrain visual refresh were the
  dominant measured boundary in those fixtures. The matching windowed workload also passed: total runtime fell
  from `24.72 s` to `21.36 s`, four-way fixture p95 from `1,134 ms` to `823 ms`, and four-way commit
  p95 from `517 ms` to `244 ms`. The controlled matrix then exposed that the fixed `100 ms` exact
  preview debounce dominated every successful fixture and that an exact rejection did not replace
  the cheap synchronous verdict. Initially reducing the idle gate to `25 ms` (since removed by
  `ROAD-21`) and making the exact result
  authoritative cut controlled headless preview p50 by `52.7–60.5%`, fixture p50 by `29.1–40.2%`,
  and total measured runtime from `29.96 s` to `24.72 s`. The exact ROAD-08 curve then rejected in
  `41–75 ms` instead of appearing pending beyond `90 s`; current geometry accepts and commits it,
  and schema 3 verifies that successful outcome at the same site. A follow-up
  profile found that each exact preview cold-compiled every node in its bounded validation graph.
  Exact validation now seeds the incremental compiler with only required edges/nodes and their local
  incidence closure: sampled preview node-compiler CPU fell `18.1%`, the hardest double-T local
  compile fell from about `41 ms` to `27 ms`, and the full headless capture fell to `24.28 s`.
  Profiling then found that the double-T commit's bulk topology finalizer re-solved a wider split-edge
  ledger than its exact preview, invalidating three of five span artifacts and two of four node
  artifacts. Preview now replays that exact bulk ledger through shared scope helpers: the third
  commit reuses `5/5` spans and `4/4` nodes, its surface compiler fell from about `37.3 ms` to
  `0.69 ms`, and an isolated repeated third-commit p50 fell from `92.0 ms` to `83.0 ms`. The next
  downstream profile identified refined-terrain CDT as the commit bottleneck. Contributor-only CDT
  planning halves the first double-T patch from `16` windows / about `2,768` source samples to `8` /
  about `1,318`, and reusing its exact adaptive grading margin removes the duplicate terrain-probe
  pass. Per-contributor margin/guide construction and per-window clipping/sampling now execute as
  ordered Rayon jobs, with fingerprint and manifest aggregation remaining serial and canonical.
  Direct dense-layout instrumentation lowers refined input p50 from `10.677 ms` to `4.886 ms` and
  complete refined-worker p50 from `13.758 ms` to `12.428 ms`; the matching full controlled capture
  lowers measured commit-phase CPU samples from `1,842` to `1,545` and commit wall-time sum from
  `4,118 ms` to `3,858 ms`, with all 32 fixtures passing. A 12-repetition focused release run
  lowers aggregate double-T commit p50 from `82.875 ms` to `76.436 ms`; a clean release run also
  passes all 32 controlled fixtures. See
  [`roads.md`](roads.md) and [`reference.md`](reference.md).
- Committed roads now render as deterministic terrain-span-sized meshes instead of one
  full-network `ArrayMesh`. Rust rebuilds only the changed surface/earthwork chunk union, emits its
  unique owners once, assigns each triangle to one centroid-owned chunk, retains distant chunk
  buffers by immutable `Arc`, and publishes accumulated upserts/removal tombstones until an exact
  generation acknowledgement. Godot preflights the complete dirty terrain batch, stages changed
  road chunks as detached instances, and commits the matching terrain/road pair back-to-back; a
  failed engineered CDT retains the complete previous pair without acknowledging the road revision.
  World replacement clears old road chunks before rebuilding terrain, then hydrates an explicit
  full road snapshot. The road grid now starts at the terrain world minimum instead of
  making world zero a four-chunk corner, reducing a representative central edit to one chunk while
  retaining O(1) key lookup. `./run.sh --benchmark-road-chunks` replays fixed Rust generation and
  Godot upload workloads across increasing resident-chunk counts. See [`roads.md`](roads.md).
- Explicit grain farms now follow the coal-mine style placement flow: the player places the farm
  building, draws a nearby field polygon, and the saved field site gates renewable `grain`
  production without consuming a map resource deposit. `ECON-06` corrects grain-farm staffing from
  eight workers per hectare to one per ten hectares, rounded up with a two-worker minimum. Output stays at
  290 grain/day/hectare; staffing, demand, startup payroll, and export reserves share the new
  authored worker density, and the inspector shows total field capacity. The weaker `OWA` export bid
  remains a real external market when a connected outside freight gateway exists, so starter farms
  can advertise their area-scaled jobs even before local processing demand is large enough to absorb
  the crop.
- WorldEditor now has authored coal-deposit painting as a sparse terrain-aligned resource layer.
  `WorldDefinition` persists coal richness chunks separately from terrain and water, and the editor
  visualizes richer deposits as darker terrain-shader overlay data instead of mesh decals. See
  [`terrain.md`](terrain.md) and [`ui.md`](ui.md).
- Explicit industry extractors can now bind to authored deposits: coal-mine assets use the
  `coal_mine_basic` extractor profile, place through the Industry toolbar, and attach a player-drawn
  extraction polygon within 10 m of the building footprint. The committed extraction area scales
  hourly output and physical worker capacity against the same 10,000 m2 baseline, while local input
  holds and lower `OWA` pricing keep local buyers preferred without suppressing gateway-backed
  export staffing. See
  [`economy.md`](economy.md) and [`ui.md`](ui.md).
- Release launches now default to a low-overhead crash-diagnostics recorder: `run.sh --release`
  sets `METRUM_CRASH_DIAGNOSTICS=1`, Rust installs a panic hook plus hang watchdog, and the sim
  thread records a fixed-size flight recorder of command, phase, and frame summaries that dumps to
  `logs/` on panic or watchdog-detected progress stalls. `METRUM_HANG_WATCHDOG_MS=0` disables only
  hang detection. Interactive developer release runs default `METRUM_HANG_ABORT=1`, producing an
  all-thread core after the first hang report; automation, headless runs and explicit
  `METRUM_HANG_ABORT=0` remain dump-only. Road commands retain allocation-free endpoints and a
  stable all-point hash, and pre-transaction markers distinguish shared-pool wait, preview-plan
  validation, cold road compilation, terrain completion and transaction opening (`DEBUG-09`). The
  watchdog, the threads `SimulationNode` starts and the extension's shared Rayon pool, which
  replaces Rayon's global pool, are joined before Godot unloads the library
  ([`CODE-17`](debug.md#shutdown)).
  Foreground debug modes such as `--debug road`, `--debug perf`, and `--debug traffic` remain
  opt-in. See [`reference.md`](reference.md).
- The Rust runtime bridge now keeps `simulation_node.rs` as the `SimulationNode` lifecycle and
  routing shell, with Godot APIs, async job state, and Variant export split into focused
  `nodes/simulation_node/` modules. Authoritative state, thread orchestration, snapshots, budgets,
  previews, and shared terrain/water payload computation are split under `nodes/sim/core/`;
  `CODE-08` tracks the remaining Godot-independent terrain/CDT work still below the node boundary.
- Rust production monoliths now route through ownership-focused modules: building-site support is
  split into model, derivation, grading, terrain clipping, query, and geometry; graph rebuilds into
  adjacency, compaction, clips, junction profiles, and terrain sync; compiled standard-road
  rendering into coverage, top surface, bridges, markings, earthwork, and geometry; and asset
  manifests into class models plus centralized validation. Large allocator, agent, and household
  test modules are also split by behavior. The audit additionally made incremental junction clips
  proportional to incident edges, removed repeated road-render coverage sorting, made island
  counting iterative and deterministic, and fixed asymmetric building-site broad-phase radius and
  geometry tolerance errors without changing the owning subsystem contracts.
- Gameplay bulldoze is now a dedicated Rust-backed tool instead of a selection special case. The
  bottom-right HUD action activates a one-click delete cursor with Rust-owned deterministic
  targeting (`building` before `road`, then a plant when neither covers the cursor). Bulldoze and
  undo are queued onto the simulation thread so
  Godot never performs road-surface, road-mesh, or refined-CDT rebuilding in an input callback.
  Road deletion uses local graph and attached-parcel deltas, while building deletion uses the
  allocator lifecycle path with a bounded inverse journal for only the touched
  building/site/economy records; derived render caches are regenerated instead of cloned. See
  [`ui.md`](ui.md), [`roads.md`](roads.md), and [`building_allocator.md`](building_allocator.md).
- Pedestrian junction lanes and visible zebra crossings now consume the same authoritative
  crossing records. Both walking directions traverse the rendered asphalt-edge segment, while
  adjacent-arm turns stay on the sidewalk perimeter instead of cutting mouth-to-mouth through the
  carriageway. Each incoming sidewalk now also has a precomputed legal route to both sidewalks of
  every reachable road arm, so exact destination-side access cannot stall or reselect a lane
  across the junction. Road-sidewalk endpoints now coincide with the crosswalk inset, removing the
  visual pass-and-backtrack discontinuity before a crossing. Adjacent-arm turns share the compiled
  road surface's sampled corner-rounding policy instead of walking through a sharp asphalt miter.
  Incremental lane updates rebuild connectors at both ends of every incident arm and invalidate
  active agents across that same closure, so no current route can target an orphaned lane ID. See
  [`roads.md`](roads.md).
- Road-edit traffic hardening now reattaches invalidated on-road agents to rebuilt physical lanes
  from their preserved world positions using authoritative lane arc length, while strict
  degree-two road splits may use direct vehicle lane continuity instead of zero-length junction
  connectors. True junctions keep connector lanes so speed and spacing semantics still apply, and
  building-site CDT seams now prefer road-owned heights at shared XZ vertices. Repeated failed
  live network/access replans now trigger a watchdog recovery: housed citizens are returned inside
  `home_building`, while freight and immigrant carriers recover to a connected border node with
  traffic-debug evidence preserved. See
  [`roads.md`](roads.md) and [`traffic.md`](traffic.md).
- The city's walkers are the project's own people (`tools/people`), thinned to about 900 points and
  baked to a walk texture, with body shapes in a second one. The renderer stays on the GPU VAT
  MultiMesh path instead of per-agent skeleton playback, and walkers follow the vehicles' dynamic
  shadow-caster policy. See [`traffic.md`](traffic.md#walker-drawing-render-71).
- Terrain/water streaming now smooths remaining activation spikes by keeping speculative prewarm
  local to the resident halo, deferring LOD/prewarm work when earlier render stages have already
  consumed the frame, skipping no-op baked/CDT terrain LOD mesh rebuilds, and running water mesh
  refresh as poll-ready, apply-ready, submit-new work. Water mesh apply/poll now also reports and
  gates by estimated payload bytes, fully wet unclipped water grids reuse shared Godot mesh
  resources by LOD/topology and prewarm the regular full-grid variants during load, regular
  terrain mesh variants are prewarmed from the active world layout, terrain/water patch
  nodes/materials/images/textures are pooled before first visible activation, Rust asynchronously
  prepares terrain/water non-mesh patch payloads for residency and resident dirty uploads, and
  ready residency work can now burst up to `12` terrain plus `12` water patches per frame under
  separate `4 ms` safety budgets instead of being forced through a two-patch drain. Water mesh
  publication has matching bounded apply headroom, while perf summaries include the active
  residency limits/budgets plus viewport, draw-call, primitive, memory, vsync, FPS-cap, and
  resource-pool stats. See [`terrain.md`](terrain.md).
- Refined terrain payload preparation no longer performs road clipping, building-site grading, or
  CDT input construction while holding the central simulation mutex. A perf capture exposed a
  `16.7 s` terrain-input lock hold that stopped simulation ticks, camera handling, and log output
  together as buildings spawned. Workers now take bounded patch-local terrain/site snapshots,
  perform indexed road/site work off-lock, use patch-local source revisions, and coalesce revision
  churn behind one physical build per patch/render-step. Refined publication is also atomic across
  local CDT windows: site geometry cannot mask a failed/missing road clip, and raw terrain payloads
  are refused for all road- or building-site-owned patches. Generation-tagged acknowledgements
  cannot erase a mutation newer than the uploaded terrain, water, or road revision. See
  [`terrain.md`](terrain.md) and
  [`earthworks.md`](earthworks.md).
- Terrain/water presentation now has a documented runtime contract: terrain and building-site
  grass use the Grass002 world-space material stack with luminance-preserving macro/mid/micro
  detail fade. Runtime grass albedo/height imports now include full mipmap chains (`TERRAIN-02`),
  verified through the shared material loader. The stationary-window RX 7900 XTX repeat reports
  0.630 ms median periodic GPU time; both 48-fixture runs pass. Earlier before/after timings are
  qualified by reported desktop switching; see [`terrain.md`](terrain.md).
  Water uses a dark Baltic-blue depth palette with
  less terrain bleed and restrained
  physical Fresnel from the level surface: dark looking down, reflective at grazing angles. It
  reflects the shore and trees through a screen-space march, the engine reflects the sky and
  sun, and wind waves, faded by pixel footprint, move the surface (`WATER-03`, `RENDER-94`). Scene lighting / shadow policy is
  centralized through the Godot rendering bridge. Gameplay and WorldEditor now
  share a continuous procedural hemisphere sky with no literal horizon seam and a sun driven by
  that same directional light. Volumetric clouds drift with a saved Rust weather state, cast
  shadows on every lit surface and reflect in the water, and stars and the Milky Way turn with the
  clock at night (`RENDER-16`, `RENDER-17`). Gameplay now exposes the renderer's full
  normal-height `8 km` terrain range through a `9 km` camera far plane, then fades all world
  geometry into the sky before the cull boundary; the existing desired/resident/prewarm patch bands
  remain behind that fade. The `run.sh` debug launch flags and terrain/water/building visual modes
  are now listed in [`reference.md`](reference.md), while the rendering invariants live in
  [`terrain.md`](terrain.md).
- Building-site earthworks now keep the derived required support footprint flat, reject placement
  when the surrounding terrain/road cannot tie in within the deterministic apron envelope, and
  derive sample-only apron guides from the actual support edges, so site grading cannot add hard
  CDT rails across neighboring roads or sites. Road-facing access anchors stay behind the exact
  sidewalk/road boundary so the frontage strip remains tie-in space instead of a conflicting hard
  site loop. Near-road tie-ins sample the nearest visible road surface, stale parcel/building
  frontage attachments are repaired after road topology edits, and `--debug site-grading`
  combines road and site diagnostics. See
  [`earthworks.md`](earthworks.md), [`roads.md`](roads.md), and [`reference.md`](reference.md).
- Standard road placement now prepares a dense terrain-aware vertical profile before preview or
  commit: the player's XZ alignment is preserved, terrain / visible-road support samples become
  height targets, endpoints and road connections are pinned, and `physical_geometry` stores the
  solved dense profile that section compilation and earthworks consume. Degree-1 terminal road
  extensions re-solve the previous terminal edge plus the new edge as one corridor, so building in
  pieces and one-stroke placement share the same vertical validity. Placement preview and commit
  now also dry-run the local post-split surface compile, including interior crossings against nearby
  road edges, so degenerate tight bends are rejected with a visible reason instead of landing as
  missing roadbed. Grounded `Standard` roadbeds that touch authored
  water are now rejected in hover preview, exact preview, live commit, and edge-class editing;
  explicit `Bridge` spans remain legal. Road-locked terrain payload queries now preserve the same
  safety pad as grading-envelope patch selection, preventing source-less terrain holes where a
  bridge approach returns to grounded road. Degree-two pass-through bridge/road handoffs now retain
  the preview-validated vertical profile and share one exact endpoint cross-section, removing the
  post-commit bump and narrow transverse cap. A continuation from either end of a degree-one
  elevated bridge terminal down to source terrain now remains a structural bridge ramp across its
  full approach, rather than becoming `Standard` earthwork that raises the terrain to meet the
  deck. Ground-contact bridge-ramp sections now join the adjacent node / standard-road terrain
  cutout with source-owned abutment boundaries, preventing coplanar terrain from z-fighting through
  connected bridge landings without clipping elevated midspans. Padded terrain-CDT queries now
  discard margin-only road loops whose patch-clamped bounds collapse to a line, preventing a bridge
  landing from invalidating and hiding an adjacent terrain patch. Road geometry dumps now include
  compact cut/fill summaries. See [`roads.md`](roads.md).
- Road-preview cell-reservation validation now queries each affected compiled span/junction owner
  once through the existing cell and surface-triangle indices, then caches the exact verdict by
  cell revision. This removes the simulation-lock freeze when a dense four-way preview contained
  thousands of valid surface polygons, without weakening commit validation or making the work
  depend on remote zoning (`ROAD-66`). See [`roads.md`](roads.md).
- Corrected road-speed units so the current urban road presets use `50 km/h` as `13.89 m/s`,
  and capped car movement through junction connector lanes at `6 m/s`. See
  [`reference.md`](reference.md).
- Traffic movement now uses connector curvature to cap junction turn speed, acceleration/braking
  limits for speed changes, and target-lane gap checks plus speed-scaled S-curve poses for
  same-edge car lane changes. Clear lane changes preserve road speed; blocked target lanes are
  treated as traffic and can force braking. Conservative same-edge overtaking is live for
  multi-lane vehicle roads: cars pass only after being traffic-blocked, only toward the center
  lane, and return outward after a cooldown when the cruising lane is clear. See
  [`traffic.md`](traffic.md).
- `ROAD-04` is closed for the current node top-surface quality pass: `Bend` / `JunctionN`
  carriageway triangulation now canonicalizes same-owner / same-height / same-provenance numeric
  dust, can insert road-owned interior guide support before CDT, and validates visible
  pathological top-surface triangles with source-rich diagnostics. Road-edit rebuilds also regrade
  affected junction mouths through an authority-corridor-aware horizontal-distance profile solve
  that keeps the best stable through corridor as the whole-`JunctionN` base grade, prevents
  secondary opposite branch pairs from rotating that plane, and blends edited branches into it with
  a small dynamic mouth pin, one solve/control sample, sparse transition support vertices, and
  protected handoff sampling. Section compilation now applies the same small profile hard pin to
  sparse grounded `Standard` two-mouth `Bend` vertical-curve blending instead of treating the
  farther material ownership handoff as a flat platform extent, while preserving source-sampled
  Bend, terrain, and earthwork footprint provenance. Edge span sampling, visible queries, and
  grounded `Standard` earthwork section ranges now consume the same node-mouth ownership policy
  rather than separate local clip helpers. `Bend` / `JunctionN` adjacent-mouth side joins now emit
  rounded mouth-to-mouth asphalt-to-curb and sidewalk-to-terrain ownership boundaries instead of
  routing visible corners through the shared graph endpoint, even when a split carriageway slice
  collapses against the centerline. Non-terminal carriageway owner carriers are part of the same
  rounded ownership policy, so production asphalt cannot keep old miter endpoints while side-join
  helper contours look rounded.
  See
  [`roads.md`](roads.md).
- Removed the zoning paint-surface runtime: zoning now lives under `simulation::zoning`, stores
  Rust-owned parcels only, and no longer exposes dense zoning patch/texture APIs. See
  [`zoning.md`](zoning.md).
- Transitioned the residential simulation to a **household-centric occupancy model**, replacing legacy per-resident capacity with family slots (`household_capacity`).
- Household operational ticks now use a fused parallel agent reduction for household membership and worker counts, skip hot-path repair of stale household references in favor of debug validation, progress household stock / utility drain / replenishment classification in one household pass before deterministic reservation apply, and plan workplace assignment from hourly job-supply snapshots plus per-home ranked job options instead of per-agent job scans.
- Household replenishment now uses a bounded one-shopper household task: it waits for an eligible
  member at home before claiming store stock, then uses ordinary building-origin trips for
  `Home -> Store -> Home`. Store reservations now require exact trip feasibility before stock or
  budget is claimed, failed searches continue through farther deterministic supplier windows on
  later coarse retries, active shopping legs have explicit timeouts, and repeated failures surface as
  unresolved shortages instead of silent retry loops. See [`economy.md`](economy.md) and
  [`entrance_and_exit.md`](entrance_and_exit.md).
- Resident age groups are live for the baseline economy: adults can work and shop, elders can shop
  only, children consume household resources but do not work or shop, immigrant households cap at
  two adults and two elders, and children only appear with adult households. Demand admission now
  previews exact child/adult/elder candidate composition for move-in jobs, unemployment, pension,
  child support, and essential-cost viability rather than using a full-household or average-worker
  proxy. Starter household sizing now uses a deterministic admission mix, including one-person
  households, capped by `flat_size_m2` with adult and lighter child area weights; larger
  single-family homes permit larger families without forcing every arrival to fill the home. See
  [`economy.md`](economy.md) and
  [`demand.md`](demand.md).
- Baseline city fiscal policy is live: gross wage payments withhold income tax, household store
  pickup splits buyer-paid VAT from seller revenue, positive
  daily commercial/industrial budget growth pays business profit tax, occupied residential homes
  and active private commercial/industrial buildings pay daily property tax, and households may
  receive treasury-backed unemployment, pension, and child-support transfers. All tax and transfer
  call sites route through live
  `CityFiscalPolicy`; accepted policy changes are logged to the economy debug stream;
  `get_economy_overview()` exposes bounded Policy tab controls plus selected-control
  revenue/transfer detail; save/load persists policy state and separate tax/transfer ledger
  buckets. See
  [`economy.md`](economy.md).
- First explicit Services placement is live: the bottom toolbar discovers city service assets from
  the asset registry, places them on road frontage through Rust allocator validation, charges the
  city treasury, funds municipal utility wages from the treasury, and routes local city-owned
  utility fees back to the treasury. Coal-fired power plants now request coal through ordinary
  freight, draw fuel/input purchases from the city treasury, accumulate produced power from staffed
  fueled operation, route covered household utility payments into matching local utility revenue,
  and expose uncovered private demand as OWA fallback spend. The Economy Overview window now reads
  Rust-owned daily budget ledgers, graphs city income/expenses/net/treasury, and exposes a live
  electricity funding slider that sets default staffed power-plant worker slots; individual power
  plants can override that default from their inspector without being reset by later citywide
  changes. Production follows the staffed workers and fuel availability. `CIV-01` is now marked
  done after a 39-day gameplay run validated coal power placement, coal freight, funding-sensitive
  production, local utility revenue, OWA fallback on under-coverage, and recovery to full power
  coverage after increasing funding. See
  [`economy.md`](economy.md).
- Freight shipments now dispatch physical truck carrier agents through the existing lane movement
  system. Local freight, `OWA` imports, and `OWA` exports settle only when the carrier reaches the
  destination building or border terminal; empty carriers then return to their source building or
  border base before being removed. In-transit freight now expires after a bounded timeout, refunds
  reserved buyer payments, restores dispatched source inventory when possible, and clears stale
  request failures after route-topology changes. The Godot renderer maps the freight vehicle type
  to `assets/models/vehicles/freight/delivery.glb`. See [`economy.md`](economy.md).
- Industrial exports now hold affordable local business and utility input demand before selling to `OWA`,
  and repeated same-resource exports saturate to a lower outside bid. Grocery jobs/input targets
  now follow resident consumption and pantry recovery net of shelves and shopper reservations;
  whole worker rounding and bulk sales do not inflate production demand.
- Added `service_store` economy profiles for aggregate standalone commercial services, with starter
  barber and pharmacy assets bound to `personal_service_small` and `health_essentials_small`;
  personal-service demand now also creates capped representative visible visits without changing
  aggregate revenue accounting.
- Added `flat_size_m2` to building assets to control household compatibility.
- Enforced authoritative `worker_capacity` derivation from Economy Profiles, removing redundant asset-level overrides for businesses.
- Updated the Inspector UI to display both Household occupancy and total Agent counts.
- `project.md` was reduced from a monolithic implementation ledger into this dashboard.
- `roadmap.md` now owns active tracked work through stable IDs instead of positional numbering.
- `README.md` now serves as the docs index and ownership map.
- Added [`terrain.md`](terrain.md) as the owning spec for GeoTIFF terrain ingest, chunked terrain
  runtime, and large-world terrain rules.
- Added the first terrain chunk importer slice: `tools/build_terrain_chunks.py` now reads the
  Kuopio world manifest and exports internal `512 m` chunk assets with raw `f32` height payloads
  plus `2 m / 4 m / 8 m / 32 m` LOD files. See [`terrain.md`](terrain.md). Removed 2026-11-24
  with its loader below: nothing read the chunk assets.
- Tightened the shipped `ROAD-01` contract so compiled standard-road sections now follow the
  solved edge elevation profile already stored on the graph instead of silently re-sampling source
  terrain during render / earthwork compilation. This keeps preview, committed surface mesh, and
  terrain earthworks on the same longitudinal grade solve in authored sloped worlds. See
  [`roads.md`](roads.md).
- `ROAD-01` core roadbed ownership is live: `TransitNetwork` now owns one `RoadSurfaceSystem`
  cache that deterministically compiles preview geometry, committed road / sidewalk surfaces,
  bridge decks, tunnel portals, lane-divider markings, terrain earthworks, and world-surface
  picking from the same roadbed ownership model. Bridges render structural concrete supports
  instead of terrain earthworks, tunnel
  earthworks are portal-only, dirty terrain rebuilds stay bounded to touched chunks, the network
  tools can visualize compiled sections / bands / piece boundaries / earthwork chunks through the
  debug overlay, and the old widened-ribbon renderer plus dense centerline flattening
  compatibility path were removed. Phase 9 and Phase 10 are now live as well: grounded roads
  now replace visual terrain with the owned top surface through the grounded footprint, and the compiled
  carriageway keeps a bounded design crossfall instead of rolling to match the full hillside
  slope. Terrain under the owned footprint is now specified as road-following support, not as an
  independent visible surface or trench carrier, terrain render patches intersecting compiled road
  ownership now stay at full mesh resolution and use a denser visible mesh step near roads so
  terrain triangles cannot simplify back through the roadbed. Road-locked terrain patch selection
  is bounded to each road-owned footprint plus its required grade-limited tie-in envelope,
  road-locked patches now carry explicit road footprint clip polygons instead of a
  road-ownership shader mask, and
  road-touched terrain patches now build clipped double-sided `ArrayMesh` topology instead of
  relying on fragment discard. The clipped-patch renderer now fast-paths untouched / fully
  road-owned cells, and visible water patches now use depth-owned local topology plus the same road
  footprint clips so full water patch planes cannot leak through dry terrain or under grounded
  asphalt, shoulder / curb, and sidewalk.
  Terminal cap topology now also lives outside the node input extractor: `surface::terminal`
  generates canonical cap carriers, including side-to-end corner closures, consumed by rail
  ownership and height fields, so the retired endpoint end-band helper is no longer part of the
  ROAD-01 path.
  `ROAD-01` is now closed for the roadbed / terrain handover: clipped topology is validated
  against flat, diagonal, sloped, water-overlap, bridge / tunnel, terminal, bend, junction,
  production authored DEM, and compact imported Kuopio DEM cases. The first imported DEM closure
  failure was fixed in the terrain-CDT ownership stage by removing only road-owned internal chords
  from the terrain seam constraint set after both sides classify against the final footprint.
  Phase 11 remains the deterministic `10 m` versus `5 m` characterization gate, Phase 12 is the
  fixed-roadbed-under-later-terrain-edits follow-up, and the hardcut road geometry target is now
  road-owned top surfaces plus Rust-stitched terrain topology rather than more polishing of the
  corridor-sheet prototype or visible closure meshes. That rewrite now has one explicit target
  split: the logical graph stays as connectivity/routing authority,
  while the visible road system becomes a separate deterministic piece/profile carrier built from
  `Span`, `Bend`, `Terminal`, and `JunctionN` pieces. The hard-cut carrier replacement is live in
  the road-surface runtime: renderer output, visible-surface queries, road-surface debug overlays,
  road-driven earthwork stamping, and clipped terrain topology all consume explicit visual pieces
  instead of a node-patch carrier.
  `Terminal`, `Bend`, and `JunctionN` now compile explicit road / sidewalk
  polygons from mouth profiles, width changes are no longer treated as a separate visual node
  piece, cached visual polygons now carry deterministic triangles for render/query/stamp reuse,
  span pieces now also own the earthwork chunk coverage and terrain-stamping carrier instead of
  falling back to raw section windows after compile, `Bend` and `JunctionN` no longer share one
  generic connected-node builder, adjacent mouth-side sectors no longer collapse to one fallback
  quad when side profiles differ, node incident ordering now reads inward directions from compiled
  span mouth profiles instead of from section tangents, `JunctionN` adjacent-gap sectors now use
  the ordered-mouth ownership rule directly (`current.left` with `next.right`) instead of a
  heuristic gap-facing side selector, and node
  pieces now also own explicit earthwork polygons and outer earthwork boundaries instead of
  borrowing visible polygons for node earthwork bounds and terrain stamping. Span outer boundary
  loops now also compile directly from section ranges instead of being extracted from emitted
  polygons. The `Bend` path no longer borrows the generic junction-style center asphalt core
  either: two-way corners now use direct sampled mouth-to-mouth sector geometry with fixed
  `<= 1 m` connector steps, `Terminal` outer boundary loops now come directly from explicit
  sidewalk / curb cap geometry instead of generic polygon extraction, bend outer boundary
  loops now come directly from compiled bend sectors instead of a generic polygon extraction pass,
  and footpath mouths now compile directly in the incident-mouth builder instead of through a
  separate fallback helper.
  `Bend` and `JunctionN` no longer share one connector-strip polygon builder either. `JunctionN`
  also no longer relies on one global angle-sorted center asphalt polygon; its carriageway core is
  now assembled from adjacent-mouth wedges around the node, its outer boundary loops now come
  directly from compiled adjacent-gap sectors instead of a second-pass mouth reconstruction, and
  it no longer shares the bend-side sector builder as its final geometry carrier. The shared
  node-piece assembler no longer infers node earthwork ownership from visible geometry either:
  `Terminal`, `Bend`, and `JunctionN` now pass explicit earthwork polygons and explicit earthwork
  outer loops directly from their own builders. Node earthwork stamping no longer regenerates
  tie-in faces from boundary loops at stamp time, span pieces now do the same, and combined
  visible-world queries can now hit compiled span and node earthwork geometry before falling
  through to terrain. The render path still compiles a cleaner render-only earthwork face set for
  structural or intentionally exposed cases, but suppressing that visible layer for grounded
  `Standard` roads is not accepted as complete until terrain patches are clipped to the
  road-owned seam. Gentle tie-in faces stay on the earthwork material path only when they are
  intentionally surfaced, while steep faces route deterministically to the retaining / wall
  concrete path. Dirty surface and road-touched terrain chunk rebuilds now use piece-owned chunk
  coverage indices, so changed `Span`, `Terminal`, `Bend`, and `JunctionN` pieces rebuild
  `old_coverage union new_coverage` instead of relying on edge-centerline chunk guesses or global
  node-piece scans. Visual node handoffs now use a conflict-first ownership hardcut: local profile
  width is the minimum handoff, shallow-angle arms extend shared visual ownership as far as their
  roadbed / asphalt materials would otherwise overlap, and exact graph clip points remain section
  carrier samples for height and routing metadata.
  The paired adjacent-mouth strip candidate model has been hard-cut out of node-piece ownership.
  Conflict-bounded full-roadbed corridor unions now define node footprints, conflict-bounded
  carriageway corridor unions define asphalt, and non-road ownership is split into explicit curb /
  shoulder and sidewalk owned regions. `Terminal`, `Bend`, and `JunctionN` top-surface heights now
  use owner-local `NodeBandHeightField` surfaces identified by `NodeBandHeightFieldId`; the old
  source-vector plumbing, boundary rail snapping, shared post-overlay grade sampler, and derived
  curb-transition fallback have been removed. Logged terminal and 2-arm bend curb / sidewalk join
  ownership is now hardened through the canonical path, and raised-step contact rails now use a
  generic source-owned owner-pair constraint instead of material-specific asphalt/curb and
  curb/sidewalk contact kinds; arrangement and debug seam output now reports generic
  `RaisedStepContact` sources, with bend side-join final-owner handoff limited to endpoint contacts
  from exact source rails. Non-terminal side-join ownership now enters through the dedicated
  `surface::joins` adapter rather than the input extractor; the rail contour set consumes terminal
  cap bands and side-join bands as separate carriers, and `JunctionN` side joins no longer add
  carriageway bubble fill or contribute to `node_footprint`. `JunctionN` side-join paths are now
  Cavalier-cleaned adjacent-mouth non-road joins. Generated node contours now carry explicit
  footprint / asphalt / non-road authority roles, so boolean ownership no longer infers primary
  material authority from band kind alone and clips asphalt authority to `node_footprint` before
  residual checks. Bend / JunctionN raw full-roadbed and carriageway corridor authority is now
  separated from per-band owner carriers before boolean splitting. Generated contact contours and
  final owned-region rings no longer use projected-key or overlay-neighbor repair; owner-pair
  contacts must stay exact-source authorized, backend drift may canonicalize only through the
  owning source rail key, and node raised-step face export emits generic owner-pair faces only
  from exact canonical arrangement-key support instead of overlay-sibling edge matching. `JunctionN`
  final owned asphalt / curb step edges now materialize after boolean ownership from exact
  owner-pair source polyline authority before height validation / CDT export; missed
  source-authorized materialization now blocks with a canonical-keys diagnostic that names the
  final edge and source constraint. JunctionN final owned vertices now also evaluate through their
  post-boolean region-scoped band carrier, keeping same-material overlap conflicts local to the
  explicit owner instead of reviving the old node-wide grade sampler; same-height seam validation
  now keys separate materialized owner-pair seams independently even when they came from the same
  source rail index. Same-material carrier tie-breaks now require equal `SurfaceHeightMmKey`
  heights or raw heights within 0.1 mm, so elevated multi-arm nodes with contradictory same-XZ
  carriageway owners reject deterministically until ownership selects one carrier before height
  sampling. The 0.1 mm allowance (2026-09-29) stops f32 rounding splitting two band fields
  across a half-millimetre key boundary; a sloped 4-way junction was rejected this way. Source-band height
  carriers now also reject one-sided explicit paths during height-field
  construction; any required opposite rail must already be materialized by the rail / topology
  stage with matching canonical path vertices before height evaluation. Source handoff and
  final-region support heights are now likewise materialized as explicit rail-owned `RoadVec3`
  support points before height-field construction, so height evaluation no longer interpolates
  along source edges to authorize contour support. Node footprint boundary
  export now resolves heights only from adjacent solved boundary provenance, with terminal
  raised-step corners accepted only when ordered source edges prove the material step. The render mesh
  payload now exposes those faces as `raised_step_*` buffers rather than curb-specific vertical
  buckets. Post-boolean `node_non_road`
  subdivision now requires every final curb /
  shoulder and sidewalk owned region to carry explicit profile seam-rail evidence, and
  carrier-only leftovers are reported as deterministic boolean-ownership residual diagnostics.
  Road geometry debug dumps now include final span / node top-region coordinates, post-boolean
  node owned-region contours and side-join trim provenance when capture is enabled, plus an
  opt-in road-surface probe for identifying the exact final triangle owner under a hovered XZ
  point.
  Span output now also routes through resolved top-region records and generic owner-pair
  raised-step constraints before exporting the existing render, query, terrain-clip, earthwork, and
  chunk-coverage fields, so span rendering is no longer the authority layer for material ownership.
  Road-touched terrain support now uses the lower
  road-owned top-surface envelope when grounded support overlaps terminal caps or raised bands, and
  bridge / tunnel earthwork ranges are class-aware so bridges do not stamp terrain while visible
  tunnel portals still stamp. Road-touched terrain CDT diagnostics now expose source
  samples omitted to widen over-steep cut / fill tie-ins, and `ROAD-03` keeps ordinary grounded
  `Standard` seams on the terrain path with `RoadSurfaceSystem` owned grade-limited guide samples
  around the final unioned road-owned footprint instead of retaining-wall teeth. Bridge abutments
  now retain the terrain material for emitted grade-compliant faces even when one nearby source
  sample must be omitted, rather than promoting the whole span boundary into triangular wall fans;
  actual over-budget bridge faces and portal-required tunnel sources retain explicit wall output.
  Convex single-loop footprints may constrain their guide rails; concave or multi-loop junction
  footprints stay sample-only so grading constraints cannot cross the roadbed. Synthetic DEM
  validation still covers structural retaining-wall classification while preserving exact road seam
  constraints.
  Production road-surface authored DEM coverage now also validates supportive spans, steep
  along-slope and extreme cross-slope spans, raised standard spans, raised terminals and bends near
  authored ridge / valley terrain, raised multiway junctions on flat and steep authored terrain,
  and edit-order-stable emitted terrain-CDT topology through final road-owned terrain loops.
  Production imported DEM coverage now bakes a compact Kuopio height window and validates ordinary
  lower-shelf tie-ins, grounded steep terrain, raised spans, raised terminals / bends, raised
  `JunctionN`, widened tie-in diagnostics, structural retaining-wall provenance, and
  edit-order-stable emitted topology through the same production path. `ROAD-02` generated helper
  hardening now covers mixed sidewalk / curb and no-sidewalk curb / shoulder profile modes across
  flat and elevated mixed-width 4-way / 5-way / 6-way `JunctionN` cases. `CODE-14` is now closed:
  road-surface long-lived geometry is `RoadVec2` / `RoadVec3` internally, Godot vectors are limited
  to graph/API input, render upload, debug output, and bridge adapters, and arrangement split
  vertices preserve source-owned height provenance at exact canonical split keys.
  The shared engineered-ground contract now lives in
  [`earthworks.md`](earthworks.md), with road-specific rules staying in
  [`roads.md`](roads.md) and terrain storage / chunking rules staying in
  [`terrain.md`](terrain.md).
- `ROAD-01` node earthwork visibility is now owner-scoped: mixed Standard / Bridge or visible
  Tunnel nodes retain Standard boundary roots for terrain/CDT, but render, query, and stamp only
  structural owner faces as visible earthwork.
- Added the first Rust-side terrain chunk loader in `rust/src/simulation/terrain/chunks.rs`,
  including strict `chunk.toml` validation and `.f32` payload loading for partial border chunks as
  well as full-size interior chunks. See [`terrain.md`](terrain.md). Removed 2026-11-24 with the
  chunk importer: it had no caller.
- The legacy numbered backlog and bug table were preserved in the archive rather than kept half-live in the dashboard.
- `rust/checks/benches/agent_benchmark.rs` now includes access-phase microbenchmarks for `ACCESS_EGRESS` and `ACCESS_INGRESS`, so old Criterion result history is no longer strictly apples-to-apples with the updated suite.
- Added a shared top menu scaffold across gameplay and editor scenes, with gameplay File/View/City/Tools/Help menus and reduced editor File/editor-action menus. See [`ui.md`](ui.md).
- Migrated the Building Inspector and SelectTool road-properties UI onto draggable Godot `Window` surfaces instead of custom anchored panels. See [`ui.md`](ui.md).
- Building Inspector now supports multiple simultaneous per-building windows and refreshes open inspectors on each in-game hour boundary. See [`ui.md`](ui.md).
- Moved content-pack management into the shared Options window, available from MainMenu and gameplay `File -> Options...`; the gameplay construction toolbar no longer carries a `Mods` action. The Options window also now exposes `Graphics -> Fullscreen` and `Accessibility -> UI Scale`, persisted through `user://settings.cfg`; UI Scale applies immediately to scale-aware procedural UI, including inspector/economy detail text and eligible floating-window sizes. `settings.cfg` also stores restored `layout/<id>` window sizes/positions and Economy Overview split offsets. See [`ui.md`](ui.md).
- Asset Editor building assets now use building-only `[[mesh_parts]]` with per-part transforms and
  nested LOD entries, replacing the old top-level building `[[lods]]` contract. See
  [`asset_editor.md`](asset_editor.md).
- Reworked the zoning toolbar from one flat profile row into Residential / Commercial / Industrial family buttons with a second profile row above for the selected family. See [`ui.md`](ui.md).
- Added a compact bottom-left R/C/I demand meter beside the clock, driven by live normalized demand pressures from `SimulationNode`. See [`ui.md`](ui.md).
- Replaced the legacy `MapConfig` type with chunk-aware `WorldConfig`, added terrain chunk metadata to saves, added explicit `terrain_cell_m`, restored canonical metre-based world coordinates for terrain / water / zoning tooling, removed the old `10 km` versus `20 km` gameplay startup split, and moved terrain plus water runtime storage onto sparse chunk-backed buffers with dense materialization only at save/render boundaries.
- Added blank-world `WorldDefinition` persistence as a separate authored-world asset path, with deterministic SQLite metadata plus sparse-authored terrain chunk storage and runtime methods to create, save, and load blank worlds independently from city saves. See [`terrain.md`](terrain.md).
- Added the first `WorldEditor` launch mode and scene, with a reduced File/Help top menu, bottom terrain and water authoring toolbars, shared brush controls, on-map brush previews, a two-anchor slope brush workflow, and direct blank-world `WorldDefinition` create/open/save flows on the shared paused runtime. See [`terrain.md`](terrain.md) and [`ui.md`](ui.md).
- Extended `WorldEditor` with authored baseline water: bottom-toolbar `Water` subtools for `Lake Fill` and `Open Water`, `WorldDefinition` persistence for inland lake fills and edge-connected open-water fills, and editor-only 3D markers for committed water features plus active surface-fill previews. See [`terrain.md`](terrain.md) and [`ui.md`](ui.md).
- Removed the legacy dynamic water prototype: `Source` / `Sink`, dynamic depth, velocity, flux, source lists, and the low-rate runtime solver path are gone. `Lake Fill` / `Open Water` now rebuild flat baseline still water only, with shader-side waves kept as presentation. See [`terrain.md`](terrain.md).
- The current `Lake Fill` / `Open Water` workflow is now treated as the shipped water-authoring baseline; richer river-path or hydrology ownership is optional future work rather than a required next milestone. See [`terrain.md`](terrain.md).
- Reworked `WorldEditor` surface fills into a two-phase preview workflow: click once to seed a transient basin or open-water preview, adjust `Surface +m`, then use the dedicated `OK` / `Cancel` flow to confirm or dismiss it. Unconfirmed preview state is runtime-only and never serialized into `WorldDefinition`, and terrain sculpting now rebakes authored water so previewed/committed water reacts to basin changes. See [`terrain.md`](terrain.md) and [`ui.md`](ui.md).
- Terrain rendering now adds procedural hillshade directly from the live heightmap in both gameplay and WorldEditor, so imported DEM worlds and hand-sculpted worlds get better relief readability without any separate hillshade asset pipeline. See [`terrain.md`](terrain.md).
- Terrain and water rendering now use the first render-only realism pass: slope-aware terrain coloring, shoreline-aware terrain tinting, macro terrain breakup, depth-aware water color, fresnel-style water highlights, and mild aperiodic procedural surface variation that does not expose repeating wave bands from high camera views, all without introducing authored material data or external texture requirements. See [`terrain.md`](terrain.md).
- Terrain coloring now follows a surface-classification-first and absolute-height-second model, so blank worlds and imported DEM worlds no longer depend mainly on one global elevation ramp for their palette. See [`terrain.md`](terrain.md).
- Added an offline DEM-to-`WorldDefinition` importer in `tools/import_dem_world_definition.py`, validated against the Kuopio `324 km²` Maanmittauslaitos `Korkeusmalli 2 m` tiles under `maps/raw/Kuopio/324km2/`, producing a ready-to-open authored world asset at `maps/processed/Kuopio/kuopio_324km2_10m.sqlite`. See [`terrain.md`](terrain.md).
- Water shoreline rendering on the existing `10 m` grid now derives its visible coast from the linearly interpolated live water field instead of whole-cell shoreline masks, giving contour-style diagonal coastlines and channels without a denser authored map. See [`terrain.md`](terrain.md).
- Terrain rendering on the existing coarse authored grid now also includes render-only cliff breakline / cliff band treatment derived from the live terrain field, improving steep cuts and man-made cliffs without changing authored world data or forcing a denser map. See [`terrain.md`](terrain.md).
- Terrain rendering now adds a render-only terrain-border skirt derived from the live terrain edge, with a side wall, bottom cap, contour continuation, irregular earth strata, restrained surface relief, and a shallow topsoil lip so the world reads as a visible slice instead of a paper-thin plane. See [`terrain.md`](terrain.md).
- Water rendering now also adds a render-only edge curtain where water reaches the map boundary, so outside views do not see straight through to the submerged terrain plane at the border. See [`terrain.md`](terrain.md).
- `TERRAIN-01` is now live: terrain and water rendering no longer use one whole-world mesh plus one whole-map dense runtime upload. Both renderers now consume chunk-local patch snapshots aligned to the terrain patch grid, terrain/water roots now own per-patch child meshes instead of a single mesh boundary, dirty patch uploads stay local, and the old whole-map Godot render bridge methods were removed from the steady-state render path. This makes the `10 m` versus `5 m` terrain-density decision measurable on the actual large-world render boundary instead of on the old overlay-era compatibility path. See [`terrain.md`](terrain.md).
- Earthworks cleanup note: the old whole-map terrain render boundary is no longer the active
  blocker for engineered ground. The remaining blocker is now the near-road representation itself:
  the current corridor-sheet prototype is retired, and [`earthworks.md`](earthworks.md) plus
  [`roads.md`](roads.md) now reset the target to a closed road-owned earthwork
  mesh carried by a separate piece/profile visual road layer rather than by graph-derived node
  fills.
- Terrain / water patch rendering now also uses deterministic distance-based mesh LOD on top of the
  split patch snapshot path, so far-field camera views can reuse the same resident patch snapshots
  without paying full near-field vertex density for every visible patch. The temporary seam /
  emissive terrain-debug visual modes used during patch-hardening were removed from the steady
  runtime after the seam-width bug was fixed. See [`terrain.md`](terrain.md).
- Water patch mesh topology now builds through async Rust/Rayon cache jobs keyed by patch, LOD,
  road-clip signature, and depth signature; Godot submits mesh requests in small time-capped
  batches, Rust owns the ready queue, and Godot polls completed buffers without resubmitting pending
  keys every frame. Uploads apply under a measured per-frame time budget with pending-job
  backpressure, stale road/depth signatures are rejected before `ArrayMesh` upload, stale queued
  water-mesh requests are compacted before submission, request/cache/job perf counters expose queue
  health, ready polling plus apply drains use a conservative headroom boost while backlog is high,
  and fully wet unclipped patches use indexed grid buffers instead of expanded per-cell triangles. See
  [`terrain.md`](terrain.md).
- Terrain shoreline/debug water sampling now reuses the Water renderer's resident patch depth
  texture binding instead of requesting a second terrain-aligned water snapshot and uploading a
  duplicate `ImageTexture` from GDScript. See [`terrain.md`](terrain.md).
- Gameplay world-load refresh now consumes the terrain, water, and network render-dirty flags after
  rebuilding the visible scene, so the first live frame no longer repeats resident terrain/water
  uploads that were already performed by the load coordinator. See [`terrain.md`](terrain.md).
- Terrain and water patch residency plus speculative cache prewarm now run under elapsed-time
  budgets with camera-prioritized patch order, and steady-state water residency follows the terrain
  resident-set revision instead of rebuilding desired patch lookups every frame. Terrain and water
  mesh-LOD refreshes and terrain-to-water texture sync are queued and drained under small per-frame
  time budgets; LOD refreshes are movement-gated and cap checked/changed patches per frame,
  movement-triggered LOD sweeps replace stale pending sweep entries instead of appending another
  full resident pass, only enqueue patches whose target LOD/subdivision differs from current
  state, activation removes far patches before adding new ones, and water mesh submit/poll/apply
  queues process camera-near work first so startup and camera motion favor visible activation
  before far cache warming or far-field LOD churn. See [`terrain.md`](terrain.md).
- The first roads-first engineered-ground prototype did useful architectural work but is no longer
  treated as the final path: later terrain edits can keep committed roads fixed, chunk-local
  rebuilds and visible-surface precedence remain required, and terrain / road ownership stays
  explicit, but the thin corridor-sheet visual carrier is now retired in favor of road-owned top
  surfaces, band-owned node geometry, and Rust-stitched terrain topology. See [`earthworks.md`](earthworks.md),
  [`roads.md`](roads.md), and [`terrain.md`](terrain.md).
- `ROAD-01` is now pinned to one deterministic target architecture: the next road geometry pass
  must stop treating the logical graph as the visible-shape carrier and instead compile a separate
  deterministic piece/profile geometry layer with `Span`, `Bend`, `Terminal`, and `JunctionN`
  pieces, while the elevated `Bend` / `JunctionN` hardcut replaces post-overlay height sampling
  with band-owned regions and `NodeBandHeightField` surfaces identified by
  `NodeBandHeightFieldId`. The existing graph / clip / lane ownership layers stay intact. See
  [`roads.md`](roads.md).
- The retired annulus/corridor prototype still produced useful conclusions that remain valid after
  the code revert: arbitrary-angle bends and multi-arm junctions need explicit road and sidewalk
  piece ownership, not one sampled outer loop plus one sampled inner loop with triangulation
  layered on afterward. See [`roads.md`](roads.md).
- Gameplay and `WorldEditor` now share one terrain-aware world-camera core in `CameraNode`, including a common terrain-clearance rule that keeps the camera above the terrain surface while preserving separate scene-level zoom and clip policy. See [`ui.md`](ui.md).
- Added release startup user-data bootstrap: the router creates `user://worlds/`, `user://mods/`,
  and `user://saves/`, then copies missing bundled starter entries from `res://bootstrap/worlds/`
  and `res://bootstrap/mods/` without overwriting user-owned files. Fresh profiles also seed
  `user://settings.cfg` for general options state and `user://active_packs.cfg` with the bundled
  `parking` pack enabled (the Kenney building pack is test-only since `TOOLS-32`; the zoning palette greys a profile no enabled pack stocks, and the New Game dialog says when none does); later saved pack selections, including an empty list, remain
  player-owned. See [`ui.md`](ui.md), [`terrain.md`](terrain.md), and
  [`asset_editor.md`](asset_editor.md).
- Added a dedicated `MainMenu` front-door scene and `LaunchState` startup handoff so normal launch no longer boots an empty fallback gameplay map. `New Game` now begins from `user://worlds/`, `Load Game` begins from `user://saves/`, and gameplay only opens after one of those selections. See [`ui.md`](ui.md).
- Gameplay `File -> New Game` now opens a `user://worlds/` picker and loads the selected `WorldDefinition` into the live gameplay scene, pausing immediately after the refresh. See [`terrain.md`](terrain.md) and [`ui.md`](ui.md).
- Gameplay `Save` and `Load` now open file pickers rooted at `user://saves/` instead of using one fixed `savegame.sqlite` path. See [`ui.md`](ui.md).
- Added a compact city-status HUD panel between the clock and R/C/I meter for treasury balance and live agent count, backed by continuously refreshed snapshot values. See [`ui.md`](ui.md).
- **Pioneer demand floor removed**: the static 0.70 floor on `ResidentialGrowth`, `CommercialGrowth`, and admission pressure has been removed from `demand.rs`. Real household transfers now provide early-city bootstrap solvency through normal household budgets and spending.
- **Demand formula changes**: `ResidentialGrowth` no longer gates on `job_availability` (people can settle before jobs exist), and household pull now includes explicit regional migration pressure in addition to open jobs. `IndustrialGrowth` now uses the local industrial input-capacity deficit for active business and utility inputs, with resource-specific output absorption. `NonResidentialSpawnLimit` changed from `resident_presence` to `1.0` to break the commercial/industrial bootstrap deadlock.
- **Household transfer and starter tuning live**: `pay_household_transfers` implemented in `households.rs`; unemployment, pension, child support, household starting budget/stock, household utility cost, and OWA utility costs are authored in `economy/profiles.toml`, initialized into live fiscal policy, and validated by the runtime loader.
- **Building bankruptcy live**: two-day `budget_distress` check implemented in `households.rs`, `budget_distress: bool` persisted in SQLite schema.
- **Household economy cleanup**: deserted buildings are excluded from household supplier flows, forced OWA liquidation sells only unreserved inventory, utility providers must be staffed before providing local service revenue, and unemployment timers advance even when the treasury is empty.

## Reference

- Stable technical lookup data: [`reference.md`](reference.md)
- Live work tracker: [`roadmap.md`](roadmap.md)
- Historical numbered ledger: [`archive/project_legacy_2026-04-09.md`](archive/project_legacy_2026-04-09.md)
