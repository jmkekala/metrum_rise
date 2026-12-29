# Sound

Metrum Rise plays sound through named **sound events** (`SOUND-01`). Game code fires an event by
its id, such as `Sound.play("ui.click")`, and never names a file. The files live in folders, so a
sound is changed by changing its folder, without touching code.

## Sound events

A sound event is a folder holding WAV or Ogg Vorbis files. Every file in it is a variant, and one
is picked at random each time the event plays, never the same one twice in a row. The folder's
path is the event's id, with dots for slashes:

```
ui/click/              click_a.wav  click_b.wav  click_c.wav   -> ui.click
ambience/forest/near/  wind_trees.wav  event.cfg               -> ambience.forest.near
```

Folder names use `a-z`, `0-9`, `_` and `-`. An optional `event.cfg` sets how the event plays:

```ini
[event]
volume_db=-6.0        ; level of every variant (default 0)
pitch_semitones=1.0   ; random detune either way (default 0)
bus="UI"              ; UI, Ambience, World or Music
loop=true             ; play until stopped (default false)
max_voices=4          ; copies heard at once; a new one takes over the oldest (default 4)
cooldown_ms=40        ; shortest time between two starts (default 0)
```

Without a `bus`, the top folder picks it: `ui/` plays on UI, `ambience/` on Ambience, `music/` on
Music, and anything else on World. The buses are in `godot/default_bus_layout.tres`, so effects
and levels can be set in Godot's Audio panel; all four send to Master.

## Shipped sounds and the workshop

The game reads two places:

- **Shipped sounds** in `godot/assets/sounds/`. Each one is original work, listed by event id in
  that folder's `credits.txt`. `godot/tests/sound_bank_test.gd` fails if a shipped event is not
  credited or is marked as a placeholder.
- **The sound workshop**, a folder outside the repository where sounds are made and tried. A
  workshop event replaces the shipped event with the same id as a whole. The workshop is
  `METRUM_SOUND_WORKSHOP` if set, otherwise the folder saved by the console's
  `sound workshop <folder>`, otherwise `user://sound_workshop`. The game makes the folder, with a
  short README, if it is missing.

Folders whose name starts with `_` or `.` are skipped, so synth sources and renders in progress
can sit beside the sounds (`_src/`, `_tmp/`).

A `source.txt` in a workshop event folder marks the event as a placeholder made from someone
else's recording. It plays in the game but is never shipped.

The game watches the workshop while it runs. A file bounced over from a DAW is read once the
folder has held still for half a second, so a file still being written is not read half done.
The next play of that event uses the new file, and a running loop restarts with it.

## How the shipped sounds are made

Every shipped sound but those named at the end of this section is synthesized by a script, so its
source is text that can be changed and rendered again.
`tools/sounds/workshop/` holds the Csound instruments of the interface, tool, street and building
sounds; `render.py` there, run from `godot/assets/sounds/`, renders them. `tools/sounds/drive_sounds.py
godot/assets/sounds/world/drive` renders the driven vehicle's, and `tools/sounds/taxi_sounds.py
godot/assets/sounds/world/taxi` the taxi's. `tools/sounds/horn_sounds.py
godot/assets/sounds/world/drive` renders the horns and the siren, `sweeper_sounds.py` the street sweeper's, `door_sounds.py` the doors and
`crossing_sounds.py` the kerbs and the paint. No voice is synthesized. A new event needs a line in
`credits.txt`. `tools/sounds/drive_preview.py` mixes a short drive without the
game.

Some sounds are generated with OpenAI's Sound model from written descriptions, then cut, levelled, faded
or looped and, in the world, mixed to mono: the gasps of people the player startles (`world.startled_man`,
`world.startled_woman`), the footsteps, a car's crashes (`world.drive.bump`, `knock`, `crash`,
`crash_heavy`, `pole_*`, `sign_*`, `rock_*`, `wood_*`, `wall_*`, `fence_*`, `hedge`, `manhole`), the grounds under its tyres, its slides and the water
through its wheels (`dirt`, `grass`, `forest`, `gravel_*`, `rock`, `sand`, `mire`, `*_slide`, `screech`, `brake_skid`, `water_*`, `ditch`), the sounds of homes, traffic and
the city, and the Terrain menu's `ui.hover_tree`, `ui.hover_shrub` and `ui.hover_rock`, and the loops of the shore, open
water, forest birds, shops and industry (`ambience.*`), the helicopter's downwash (`world.drive.heli_low`,
`heli_grass`, `heli_water`, `heli_trees`, `heli_ground`), its fast flight (`heli_rush`, `heli_cruise`) and
the trees it cuts (`cut_0` to `cut_3`), the leaves under the wheels
(`world.drive.leaves_car`, `leaves_scooter`) and the car's own body (`world.drive.body_*`). They have no
script to render them again. `credits.txt` lists generated sounds under their own heading; they
are never described as recordings or as made by hand, and the watermark they carry is left alone.

## Where sounds are heard

The active camera is the listener. Godot uses its position and orientation for distance and
stereo, so orbiting around a vehicle no longer puts the listener inside the vehicle. Each
source's configured level, including any fades, caps the gain on close approaches.

Tool sounds use the camera's orbit distance as their reference distance (at least 10 m).
They fade out over four times the orbit distance (at least 200 m) and lose another 3 dB per
doubling of the orbit distance past 200 m. `Sound.play_at(id, position)` plays at a world
point. `Sound.play_at_pointer(id)` projects the pointer onto the orbit focus plane.
Scripts that a test may compile before the autoloads exist (the tools) call
`scripts/audio/sound_events.gd` instead of naming `Sound`.

Hooked so far:

| Event | Plays when |
|---|---|
| `ui.click` | Any button, or anything on the city's phone, is pressed, unless the press played a tool or speed cue or the button has the meta `no_click_sound`. |
| `ui.tool_select` | A tool is picked. |
| `ui.hover` | The pointer enters a button that is not disabled. |
| `ui.hover_tree`, `ui.hover_shrub`, `ui.hover_rock` | The same, for the plants, rocks and kinds of land of the Terrain menu. A button names its own hover event in the meta `hover_sound`. |
| `ui.move` | The keyboard moves between menu items or list rows. |
| `ui.error` | A road is refused. |
| `ui.phone` | The [city's phone](ui.md#the-citys-phone) peeks up with something new to do: two low buzzes, once. |
| `ui.speed_up`, `ui.speed_down` | The running clock changes speed by button or shortcut. |
| `ui.pause`, `ui.resume` | The clock enters or leaves pause. Resetting the clock on load stays quiet. |
| `world.road_place` | A road is built, under the pointer. |
| `world.building_place` | A service or industry building is placed at the clicked site. For farms and extractors this plays once when the building is placed, before drawing its area. |
| `world.road_drag` | A soft tick each time the dragged road end moves 4 % of the camera distance (at least 4 m). |
| `world.car` | Engine loop for nearby vehicles without a dedicated engine sound. |
| `world.truck` | Engine loop for nearby truck models. Falls back to `world.car` if absent. |
| `world.home.*` | Now and then at a lived-in house near the camera (`home_sounds.gd`): `dog`, `door`, `chores`, `mower`, `yard`, `magpie`, each in its own hours. |
| `world.home.lamp_off` | A window goes dark in the evening in a house for one household within 30 m of the camera (`get_home_lamps_near`). Only the nearest house, at most one every 2.5 s, fading out with the distance. |
| `world.footstep`, `world.footstep_gravel`, `world.footstep_grass`, `world.footstep_forest` | A walker near the camera, or the player on foot, takes a step (below). |
| `world.walker_voice` | Now and then, a walker near the camera yawns, sighs or coughs. |
| `world.tree_plant` | A tree, a brush stroke of plants or a hedge is planted. |
| `world.bulldoze` | Something is bulldozed, where it was. |
| `world.zone_paint` | Zoning is painted, under the pointer. |

## Ambience

`scripts/audio/ambience.gd` mixes every looping event under `ambience/<place>/<layer>`.
The `homes`, `shops` and `industry` layers sample nearby buildings eight times a second.
`SimulationNode.get_building_hum` visits only nearby site cells and measures from the camera to
the nearest wall at 2 m above each site's base, using the site footprint if walls are absent.
The gain fades from 6 m to 36 m and eases over 0.55 s. Each use takes its strongest source.
The combined power is capped. Offices share the shop layer, mixed use splits between homes
and shops, and utilities and explicit industry use the industrial layer. Deserted buildings
and construction sites stay quiet.

When landscape layers are active, `SimulationNode.get_ambience_sample` returns the forest,
water and built shares twice a second. It samples a square around the focus with sides
1.5 times the camera distance, clamped to 200–1024 m. Near landscape layers fade out
from 100 m to 1.5 km, `far` layers come in from 250 m to 1.5 km, and `sky` layers, a faint hush
at half level at most, from 400 m to 2 km. Far and sky layers fade out again from 3.5 km to
15 km, so far enough out the world goes quiet. Levels ease over 1.5 s. `water` comes in from 55% to 95%
water, and the shore goes as it comes. `shore` follows the closest water itself:
`SimulationNode.get_water_near` asks where water stands (`has_water_at`, no graded ground) in 24 ways around the focus about seven times a
second. The level falls with the square of the distance to nothing at 35 m plus 0.6 of the camera
distance, is lower for a pond or a brook that few ways meet, and eases over 0.55 s. The loops are
stereo, so the shore has a bus of its own (`AmbienceShore`) that leans to the water's side. A `birds` layer falls silent as the sun sets, in the rain and for whoever drives faster than a slow ride. The sky
layer and the forest's own air have no sounds yet and stay silent. The console's
`trees` is heard already from a few trees and makes way for `forest`; `open` is the ground that is
neither forest, water nor town, and `city` the faraway traffic of a built-up place.

`home_sounds.gd` asks `get_homes_near` for homes with somebody living in them within 90 m and plays
one sound at a time from one of them, every 7 to 20 s among many houses and three times as seldom at a
single one. Rain, height over 80 m, a rotor and a paused city silence them.

`sound ambience` shows the sample, the zoom and every layer's level.

## Rain

`tools/sounds/puddle_sounds.py` generates three variants each of `world.drive.puddle_car`
and `world.drive.puddle_scooter` and the 24 s `weather.rain.storm_drain` loop. The first
wheel through a pool triggers the splash. While water runs into grates, the player samples the nearest
drain every 0.12 s. The Ambience loop fades out by 12 m and plays at 9% gain inside a
car. It follows the player on foot even when the engine mixer has stopped.

`Ambience` owns `scripts/audio/rain_sounds.gd` and calls `rain(delta, amount, place, trees)`
with the rain of `SceneLighting` and the share of forest it samples. After rain cuts the beds
and individual drops immediately and leaves the drain loop running. Use 0 for dry, 0.6 for steady rain and 1 for a downpour.
The mixer follows the city pause and sends `weather.rain.*` to Ambience. Keeping the events
outside `ambience.*` lets the rain mixer alone start and stop them.

- `open` blends wet ground into slower leaf patter as tree cover rises from 0 to 1.
- `car` puts roof and windscreen impacts over a quieter distant bed.
- `under` and `high` keep only faint distant rain, quietest high above the city.

Levels travel 95% of the way in half a second. At zero rain the loops stop within about
three seconds, then dry calls return immediately. Work is constant per frame, with four
loop players and at most one new close drop per call. Close impacts use twelve variants per
surface with independent timing, level and pitch. The beds fall away faster in light rain.

Run `python3 tools/sounds/rain_sounds.py godot/assets/sounds/weather/rain` to regenerate
the bank. Impacts wrap across each stereo loop boundary before filtering. The four loops
last 37, 41, 43 and 47 seconds and start at independent offsets. Set `RAIN_LISTEN` to an
absolute directory when running `rain_sound_test` to record twelve seconds each of walking,
car, forest and downpour from Ambience.

## Traffic

The agent renderer shares eight engine voices between nearby vehicles. Each time the vehicle
catalogue changes, it marks all detail tiers of truck models using the catalogue's `is_truck`
flag. `scripts/audio/vehicle_sounds.gd` queries the vehicles nearest the camera 20 times a
second. The search radius is the hypotenuse of the orbit distance and a ground radius of
80% of that distance, clamped to 60–250 m. This keeps vehicles directly below an overhead
camera in range. Each voice follows the nearest vehicle of the same kind to its last position.
New arrivals take free voices. Departing voices fade out. Pitch and level follow speed.
Engines use a fixed 12 m reference distance and fade out as the orbit distance increases
from 350 m to 800 m, while the city is paused, or when the agent frame stops feeding them.

`scripts/audio/walker_sounds.gd` follows up to ten walkers within 45 m of the camera.
Each time a walker's drawn walk cycle passes phase 0 or 0.5, a step plays at the
walker. `SimulationNode.get_step_ground` names the ground under it: paving has `world.footstep`, a
gravel road `_gravel`, the forest floor among trees `_forest` and all other open ground `_grass`. A standing walker makes no steps. Every 20 to 60 seconds one walker can yawn, sigh
or cough. Steps and voices fade from 12 m to 45 m away from the camera. Tracking stops while
the city is paused or the camera is at least 45 m above the focus plane. Both pools read
`SimulationNode.nearest_agent_rows` for the nearest drawn vehicles or walkers.

## The driven vehicle

Drive mode ([`vehicles.md`](vehicles.md#drive-mode)) has its own sounds under `world.drive`
(`godot/scripts/audio/drive_sounds.gd`). Traffic keeps the simple engines above.

- **Engine.** Loops at fixed revs, once pulling and once rolling, for a car and for a truck
  (`car_on.3300`, `truck_off.1050`). The two nearest the gearbox's revs play together, bent to
  them, and the accelerator fades between pulling and rolling. The car's loops keep `drive_sounds.py`'s engine below
  250 Hz and have a generated one above it, so running that script does not make them again. The truck's eight are generated whole, cut and set to
  their revs by hand. A folder with another number adds
  another step. The engine gains follow at 28/s and the
  road beds at 14/s. Overrun pops sit behind the exhaust. No turbo is heard.
- **Tyres and wind.** `screech` follows a slide sideways and `brake_skid` one straight ahead, `scrub` hard bends, braking and
  setting off, `scrape` a wall alongside, `wind` the speed. `wind_rush` and `trees_pass`
  (by the forest round it) are the soft upper end of a fast drive, far under the engine. Wind and road are heard
  for minutes on end. The wind has no imposed gust envelope and rolls off above 360 Hz.
  On a paved road `tyres_slow`, `tyres_mid` and `tyres_fast` (made at 36, 79 and 151 km/h) blend into one another
  by the pace. They lie at 500 to 1500 Hz, some 5 dB under the pulling engine, and fill what the engine leaves empty.
  Neither scrub nor screech runs at steady straight cruise.
- **Ground.** Off the road the biome under the car picks the loop: `grass` in a meadow, `forest` on
  a forest floor, `rock` in a rocky forest, `sand` on a beach, `mire` on a mire, `dirt` elsewhere.
  A gravel road has a quiet `gravel_roll`, and `gravel_slide` in a slide. Off the road, in a slide it steps back to `ROLL_IN_SLIDE` under
  `soft_slide`, or `sand_slide` on sand.
- **Water and ditches.** Driving into water plays `water_in`, and `water_drive` follows its depth
  (`WADE_M`) and the pace. `ditch` is the suspension taking a ditch or a bank. Somebody wading steps
  with `world.footstep_water`.
- **Leaves.** `leaves_car` and `leaves_scooter` rustle with the dry leaves lying under the wheels
  (`StreetLitter.leaves_at`) and the pace; wet ones hardly do, swept streets not at all.
- **The car's body.** `drive_body.gd` reads the body's height, dive and lean on its springs: a bump the
  springs turn from is `body_spring_soft` or, from 6 cm deep, `body_spring_firm`, and `body_rebound`
  follows a deep one; a lean or dive that turns back creaks (`body_creak`), at most every 1.1 s; springs
  at their stop strike the floor on the ground (`body_bottom_out`). The floor dragging over a bank or a
  crest is `body_scrape_soft` on soil and `body_scrape_hard` on paving and rock, by how deep and how
  fast. Off the asphalt `body_rattle` runs quietly with the pace, and stones tick under the floor on
  gravel (`body_stones`). A level road is silent. Constant work per step.
- **The water scooter.** `jet_engine` follows the throttle and races while the pump is out of the water;
  `jet_water` is the water along the hull, by the pace, and still in the air. `hull_slap` is the hull
  coming down, by how fast it falls, and `water_plunge` somebody falling in.
- **The water scooter's hull on plants and the bottom.** `reeds_brush` runs with the share of the hull that stands in
  reeds, club-rush or sedge and the pace, `reeds_enter` is running into a stand, and `lily_brush` a pad going under
  every 2 m of them. Running aground is `hull_ground`, by the pace, and the slide after it `hull_scrape_sand`, or
  `hull_scrape_rock` on bare rock.
- **Horns and siren.** `car_horn`, `truck_horn` and the ambulance's `air_horn` sound while the button
  is held. `siren` runs while the ambulance is on its way to a call or to the hospital, unless the
  player has switched it off. Under the air horn it steps back and turns to `siren_fast`, for
  2.5 s after the blast too.
- **Impatient drivers.** Someone held up by the player's standing car plays the same `car_horn`, or
  `truck_horn` in a garbage truck or sweeper, from where they are, 6 dB lower: a short toot after 1.5 to 3 s, later two or a longer one, every 3 to 6 s
  (`impatient_drivers.gd`).
- **Street sweeper.** `sweeper_fan` is its motor and suction fan, in place of the car's engine, and
  `sweeper_brush` the brushes while they are down: quiet, as they are heard for minutes on end.
- **Doors.** `door_car`, `door_van`, `door_truck`, `door_sweeper` and `door_heli` are the driver's doors,
  `door_car` a passenger's too, `door_rear` the ambulance's back and `shutter` the lorry's; each has an
  `_open` and a `_close`. `door` in `drive_sounds.gd` is told how far each stands open and plays them as it
  starts to open and as it falls to, with the engine off too. `tools/sounds/door_sounds.py` computes them.
- **Knocks.** `shift` and `hedge`. A hit is graded by the speed into it, at 2.5 and 7 m/s: against
  another vehicle `bump`, `knock`, then `crash`, or `crash_heavy` for a truck or bus; against what
  stands `pole_1` to `pole_3`, and so `rock`, `wood` and `wall`; `sign` and `fence` have two grades.
  `drive_obstacles.gd` names what a shape is made of.
- **Kerbs and paint.** Each axle knocks on a kerb by itself: `kerb_soft`, and `kerb_firm` above
  8 m/s, where the suspension is heard too. `paint` is a tyre on the line between two lanes, or on a
  zebra once a metre: faint. `drive_crossings.gd` finds a kerb as a step in the ground under a wheel
  and asks `get_road_paint` for the paint near the car.
- **Manhole covers.** `manhole` as a wheel comes onto one, the front and the rear each; a car that
  takes it between its wheels is silent. The road shader places the covers and `get_manholes` finds
  the same ones in the drawn road. The e-scooter's wheels play it 6 dB lower.
- **Echo.** The `Drive` bus under World carries the car and diffuse reverb. Four rays per frame
  probe for walls out to 96 m. Only walls get distinct early returns on `DriveEcho` (41 and
  63 ms, softer and darker for homes). Fences bypass both. A field is nearly dry. Water
  adds a faint bright return, sampled 15 m to either side every 120 ms. A tunnel or overhead
  deck gives the longest tail. All surroundings blend with a 250 ms time constant.
- **Forest.** The nine cached 32 m obstacle cells span 96 m. Even with 10 m cleared on
  either side, the test stand at 7 m spacing has 154 trunks (full at 150). The square root
  of density brings up sparse stands. Openings between walls admit a diffuse, more damped
  and slightly longer return than the street. This works on pavement independently of the
  forest-floor loop. Work stays constant with city size.

- **Camera.** The car gets quieter as the camera moves away from it; its echo and the ground much
  less, the wind not at all, so `WIND` is low enough for a truck's farther camera.

### The scooter

The mixer entry point is `ride(delta, speed, pull, slide, held_bell)` between `begin()` and `end()`.
Speed in m/s turns a 135 mm radius wheel. The hub hum follows 18 cycles per turn (147 Hz
at 25 km/h, 248 Hz at 42). Positive pull raises `hub`, braking raises `regen`, and `small_roll`
follows speed. Slip past 0.12 radians starts one `small_scrub`, rearmed below 0.04. Each press
starts a single two-strike `bell`. Pass a step in metres to `scooter_kerb` for `small_kerb`.
All three loops fade out at rest. The scooter needs no car or helicopter update.

### The helicopter

Hovering high up, only its rotor is heard (`heli_rotor`, `fly` in `drive_sounds.gd`). With speed `heli_rush`,
the air going by, comes in quietly beneath it, and from a third of the top speed `heli_cruise`, the blades
biting harder, on the rotor's own 26 beats a second. No engines, warnings, job tunes or echo, as anything else beats or ticks all the flight. Pitch and level follow the rotor, so it starts and
runs down by ear too, and it fades with the camera's distance when the player walks away.
`tools/sounds/helicopter_sounds.py` computes it, every beat as loud as the others: a grain that stands
out would come back with each loop.

Near the ground its downwash is heard in what it beats on, never as wind. From 14 m down `heli_low` adds
the thud of the blades. `wash_shares` asks the ground one point of a 6 m ring every 0.12 s and shares the
wash among `heli_water`, `heli_grass` (meadow, verge and yard), `heli_ground` and, from the crowns around
it, `heli_trees`; each follows the wash's own strength (`HelicopterBody.blows`). The rotor covers the
ambience (`Ambience.drown`), so no gentle shore or birds are heard beneath it. `ride_sound_test` holds the
shares.

For contact, `HelicopterBody.tree_cut` identifies tree bumps separately from the shake signal.
Route it to `cut_tree(into)` in place of the general impact sound. The four events `cut_0`
through `cut_3` last 0.4, 0.65, 0.9 and 1.2 s, stepping up at 3, 7 and 13 m/s. Each has three
variants of wood cut through: a hard crack at once, then splinters. A new one
requires both the previous sound to finish and at least 320 ms clear of branches.
`tools/sounds/ride_sounds.py` renders the scooter into `godot/assets/sounds/world/drive`.

For listening comparisons, set `RIDE_LISTEN` to an absolute output filename prefix when running
`ride_sound_test`. It captures the actual stereo World mix at the engine rate with scripted
speed, load and surroundings. Each run uses the installed bank and mixer, with no normalization.

## Settings

Options has a Sound tab: a volume for Master, Music, Interface, World and Ambience (the buses), heard
while the slider moves and saved with Apply, and the workshop folder. A volume in percent is a
square curve on its bus, so halfway is about half as loud; 0 mutes it.

## Console

The debug console's `sound` command (`snd` for short):

| Command | Does |
|---|---|
| `sound` | Lists every event: where it comes from, its bus, variant count, and whether it is a placeholder or loops. |
| `sound play <event>` | Plays the event once. |
| `sound repeat <event> [seconds]` | Plays it every few seconds (1 s by default), for changing a sound in the DAW while hearing it in the game. |
| `sound stop` | Stops every sound and any repeat. |
| `sound reload` | Reads the workshop now. |
| `sound workshop [<folder>]` | Shows, or sets and saves, the workshop folder. |
| `sound problems` | Lists everything that could not be used. |
| `sound ambience` | Shows the ground sample around the focus, the zoom and each ambience layer's level. |

Nothing fails quietly. An event that is missing, a file that cannot be read, a bad folder name or
a wrong `event.cfg` value is written to the `events` log once, and `sound problems` lists the
bank's problems.

## Music player

The game plays songs one after another (`SOUND-03`). `scripts/audio/music.gd`, the autoload
`Music`, plays them, `playlist.gd` picks the next one and `scripts/ui/music_panel.gd` is what the
player sees. The songs are the player's own files and those of installed music packs, one of which
comes with the game. It plays MP3, Ogg Vorbis, WAV and FLAC.

**Your music.** Options > Sound lists folders and M3U playlists (`.m3u`, `.m3u8`) on the player's
disk; Apply saves their paths (setting `sound/music_sources`) and starts the player over with them,
and every later launch reads them again. A folder gives every song below it in path order, except in
hidden and linked folders; a playlist keeps its order, and lines that name no song on this disk (a
web address, a lost file) are counted in the `events` log. A source that is not there, such as an
unplugged disk, stays listed as not found. Title, artist and front cover come from the file's tags,
the title otherwise from its file name; only the song about to play is opened, so a large
collection costs one folder walk at the start.

`rust/game/src/nodes/music_files.rs` (`MusicFiles`) does the reading, with the `symphonia` crate for
the tags. Godot plays all but FLAC, which `symphonia` decodes on a worker thread to 16-bit samples
at the file's own rate. The song playing is then held in memory, about 10 MB a minute at CD quality;
one of more than 512 MB is skipped.

**Music packs.** A music pack is a content pack with a `music.toml` beside its `pack.toml`, as a
vegetation pack has a `vegetation.toml`, and with its files in `music/`:

```toml
format = 1

[[song]]                      # in playing order
title = "Song name"
artist = "Who made it"
license = "CC BY 4.0"         # the short name the card shows
credit = "The line its author asks for"
file = "song.mp3"             # a file name in music/; also .ogg, .wav or .flac
license_url = "https://..."   # optional, as are the two below
source = "https://..."
cover = "song.png"            # PNG, JPG or WebP; without one the card shows a note
```

`music_pack.rs` reads and checks both manifests and refuses a pack whose song has no title, artist,
licence or credit, or whose files are missing or outside `music/`; the reason goes to the `events`
log. The pack is imported, enabled and exported as any other (Options > Mods; enabling takes effect
at the next start), and everything in `music/` travels with it, so a `credits.txt` there does too.

**The game's songs.** The bundled pack `music` (`godot/bootstrap/mods/music/`, enabled by default)
holds 'Castles in the Sky', first in its list, 'Reverie' and 'Growing Up', by Scott Buckley under
CC BY 4.0, unchanged and without covers, which that licence does not clearly include. Each is
credited in the pack's `credits.txt`, in the card's credits and in `CREDITS.md`
(`the_bundled_songs_are_credited`). The files are in Git LFS.

**Playlist.** One list: the player's own music in the order it is listed, then every enabled music
pack in the order of their ids. It wraps at both ends. Every launch starts at the top of the list,
or on any song when shuffle is on. Shuffle is off by default; with it on, no song repeats before all
have played, and Previous goes back through what was played. Previous restarts a song that has
played for more than 3 seconds. Three seconds of silence separate the songs. A file that cannot be
read is logged and skipped.

**Playing.** Music plays on the Music bus from the main menu on and carries on through loading.
Pausing the game does not stop it, and the simulation speed does not change it. Whether it was
paused and whether shuffle was on are remembered between launches. The Music volume starts at 50%.
Files are read off the main thread. The editors, which run as processes of their own, benchmarks
and tests play none: only the launch into the main menu starts the player, and every isolated
project copy (`tools/godot_isolated.py`), which the gate and the rendered tools run, has Godot's
silent `Dummy` audio driver. There songs still advance, so a test can follow them unheard.

**Panel.** A note icon sits near the right end of the gameplay menu bar, left of the frame rate, and
in the main menu's top right corner. It is dimmed while the music is paused and hidden without a
playable song. Below it opens a card with the cover, title, artist and licence
(the player's own files have none):

- a new song shows the card without buttons for 5 seconds;
- the pointer on the icon opens it with the progress line, Playlist, Previous, Play/Pause, Next
  and Shuffle, until shortly after it leaves;
- a click on the icon keeps it open until the next click;
- a click or drag on the progress line goes to that place in the song when the button is let go,
  also while paused, and the wheel over it goes 10 seconds forward or back;
- the Playlist button shows every song and its artist in the list's order with the one playing marked, and a click
  on a song plays it, also when the music was paused (`song_list.gd` draws the
  rows in view only, so its cost does not grow with the collection, and reads the player's own files' tags for those rows only);
- a click on the licence opens the credits, with a button that copies them for video descriptions.

The card hides with the HUD. There are no keyboard shortcuts.

## Not built yet

- A sound playground panel: every event with play buttons, live volume and pitch, bus meters, a
  log of events as they fire, and a step that moves a finished sound into the game.
- Sounds for the forest, water, city and sky layers, the walkers' voices and opening windows.
- Hooks for the simulation's events (a building finished) and for walkers.
- Day and night, other weather and season in the ambience.
