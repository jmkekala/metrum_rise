# Metrum Rise

An open-source city-building game on real Finnish terrain. Every resident is simulated: they
commute, shop, drive, park and walk, and the city's economy, traffic and growth come from what
they do. Built with the Godot engine and a simulation written in Rust.

![A town at dawn, with its church and blocks of flats in the forest](screenshots/town_at_dawn.jpg)

Metrum Rise is in early development. Expect bugs, missing features and saves that stop loading
between versions.

## Play

Download the latest build from the [Releases](https://github.com/jmkekala/metrum_rise/releases)
page:

| System | File |
| --- | --- |
| Windows (64-bit) | `MetrumRise-windows-x86_64.zip` |
| Linux (64-bit) | `MetrumRise-linux-x86_64.tar.gz` |
| macOS (Apple silicon and Intel) | `MetrumRise-macos-universal.zip` |

Unpack it and start `MetrumRise` (`Metrum Rise.app` on macOS). To update, replace the game folder
with the new one; your saves and packs are kept elsewhere.

The builds are not signed:

- **Windows** shows a SmartScreen warning: choose *More info → Run anyway*.
- **macOS** refuses to open the app at first: choose *Open Anyway* under *System Settings →
  Privacy & Security*.

### Buildings and music

The game itself comes without buildings and music. Its main menu offers to download the Kuopio
buildings (485 MiB) and 51 songs by Scott Buckley (397 MiB) and installs what you tick. You can do it
later too, with *Options → Mods → Download packs…*.

![The download window, with the Kuopio buildings and the music ticked](screenshots/download_packs.jpg)

The music is by [Scott Buckley](https://www.scottbuckley.com.au), released under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The game's music player shows the credit
of each song.

### Requirements

- Windows 10 or 11 (64-bit), Linux (glibc 2.35 or newer, as in Ubuntu 22.04) or macOS (12 on
  Intel, 13 on Apple silicon)
- A graphics card with Vulkan (Windows, Linux) or Metal (macOS). The OpenGL fallback cannot draw
  the terrain yet.

### Saves

A save loads only in a version with the same save format. Each release's notes say whether saves
from the previous release still load.

## Features

- **Real terrain**: an 18 km × 18 km map of Kuopio, Finland, from the National Land Survey of
  Finland's elevation model, with its lakes, forests and hills. Reshape the ground where you build.
- **Roads**: curved roads, gravel roads with ditches, junctions, roundabouts, turning circles, turn
  pockets, speed limits, sidewalks, zebra crossings, bridges and tunnels.
- **Zoning and growth**: paint residential, commercial and industrial land and the city grows on
  it, lot by lot.
- **People and traffic**: residents travel to work, to school, to shops and home again by car, by
  bicycle and on foot. Cars park at the kerb, in driveways and in parking lots; trucks deliver goods
  to shops and factories.
- **Lives**: children are born, go to school, grow up and move out; people age, fall ill and die. A
  happiness score shows how each family fares, and the unhappy move away.
- **City services**: schools, a hospital with ambulances, churches and cemeteries with hearses,
  garbage trucks and street sweepers, all driving in the same traffic as everyone else.
- **Economy**: farms, forests, mines, factories, power plants and shops trade goods along supply
  chains, and the city trades with the outside world. Industry brings smoke and noise to its
  neighbours.
- **Drive it yourself**: take a car, a garbage truck, an ambulance, a helicopter or a water scooter
  through your city, drive a taxi, or walk its streets.
- **Day, night and weather**: lit windows, street lights, headlights, clouds, rain and water
  reflections.
- **Music**: a player for music packs and for your own folders and playlists.
- **Modding**: an asset editor for buildings, vehicles and parking lots, and packs you can share
  as `.metrum.zip` files.

![Garbage trucks at a waste station](screenshots/waste_station.jpg)

## Build from source

Requirements:

- Linux or macOS (Windows is not supported for development)
- [Git LFS](https://git-lfs.com/)
- [Godot](https://godotengine.org/) 4.8 and [Rust](https://rustup.rs/) 1.100.1, the versions the
  release builds use

Set up Git LFS once per machine, then clone:

```
git lfs install
git clone https://github.com/jmkekala/metrum_rise.git
cd metrum_rise
```

Run the game, the asset editor or the test suite:

```
./run.sh --release                  # the game
./run.sh --release --asset-editor   # the asset editor
./run.sh --test                     # the full test suite
```

`./run.sh --world-editor` opens the world editor, which is experimental. In a source build your
saves and packs live in Godot's user folder, `~/.local/share/godot/app_userdata/Metrum Rise/` on
Linux.

The developer documentation starts at [docs/README.md](docs/README.md). The current state of the
project is in [docs/project.md](docs/project.md), and known bugs and planned work are in
[docs/roadmap.md](docs/roadmap.md).

## Contributing

Bug reports and ideas are welcome as [issues](https://github.com/jmkekala/metrum_rise/issues).
If you want to contribute code, open an issue first so we can agree on the approach before you
start. Contributions are accepted under the project's licence, `GPL-3.0-or-later`; you keep the
copyright in your work and add your name to [CREDITS.md](CREDITS.md) with your first change.

## Licence and credits

Metrum Rise is free software under the
[GNU General Public License, version 3 or later](LICENSE.md) (`GPL-3.0-or-later`).
Copyright © 2026 the Metrum Rise authors. Authors, assets and third-party software are listed in
[CREDITS.md](CREDITS.md).

## Screenshots

![Riding a water scooter among reeds and water lilies](screenshots/water_scooter.jpg)

![Two undertakers carry a coffin to the hearse](screenshots/hearse.jpg)

![A helicopter over the reeds of a pond in the evening sun](screenshots/helicopter.jpg)

### State of the Game (12/2026)

[![Metrum Rise - State of the Game - 12/2026](https://img.youtube.com/vi/1xp5AUJ4c-Q/maxresdefault.jpg)](https://youtu.be/1xp5AUJ4c-Q)
