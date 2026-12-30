// SPDX-License-Identifier: GPL-3.0-or-later

//! The game command-line tool for agents, `metrum-game` (`TOOLS-54`, docs/agent_tools.md):
//! builds street scenes, saves and benchmark cities from a JSON spec and stages them (hours run,
//! cars parked, walkers set), sweeps one asset over street grades, answers questions about a save
//! (buildings, lots, walked ways, terrain tiles, agents, trips, the `SIM-02` day record), gives
//! camera views, and runs product files for comparisons across builds. It drives the simulation only through the
//! mutators the fixtures use and holds no game rule of its own; it needs no Godot and never
//! reads or writes the player's profile. Authoring and testing only: nothing in the game calls
//! it.

mod biomes;
mod city;
mod output;
mod packs;
mod place;
mod product;
mod query;
mod scene;
mod stage;
#[cfg(test)]
mod tests;
mod views;

use std::time::Instant;

/// The core of the scene `spec` (the tool's JSON) after its `ops`, its relative pack folders
/// read from the workspace's folder (`rust/`): for simulation tests on a tool scene.
#[cfg(test)]
pub(crate) fn scene_core(spec: &str) -> crate::nodes::sim::core::SimCore {
    let build = || {
        let spec = scene::SceneSpec::parse(spec)?;
        let base = &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let (entries, _) = packs::load_packs(&spec.packs, base)?;
        scene::build(&spec, base, &entries)
    };
    let built: Outcome<scene::Built> = build();
    built.unwrap_or_else(|failure| panic!("{failure:?}")).core
}

const USAGE: &str = "\
metrum-game <command> [arguments] [--json] [--out FILE] [--quiet]

  scene SPEC --out DIR [--name NAME]      a scene spec to DIR/NAME.sqlite and NAME.scene.json:
                                          a street, a save or a city (`city`), then its `ops`
                                          (free_lots, bulldoze:I, fill_parking, run, walk,
                                          door_walkers, yard_walkers)
  place --asset DIR|ID [--packs LIST] [--climb A:B:STEP|LIST] [--across LIST]
        [--sides both|1|-1] [--along M]   one asset on streets of each grade: verdicts, pads,
                                          setback ramps, the steepest street built
  query SAVE summary|buildings|lots|ways|yards|tiles|agents|trips|day|plants|edges [--packs LIST]
        [--free-lots] [--bulldoze I,J] [--at DAY:HH:MM|+HOURS] [--speed S] [--box X0,Z0,X1,Z1]
        [--where FIELD=V|FIELD!=V] [--rows N] [--all-blocks] [--zoned-blocks]
                                          --at runs the save's clock on first (whole frames);
                                          day: the SIM-02 day records it crossed
  query SAVE happiness [--days D] [--trip A:B:C,...]
                                          runs D days (14) and measures the causes of each
                                          household's happiness (CIV-03) by trip limits, minutes
  views SAVE [--packs LIST] [--preset LIST] [--buildings I,J] [--h]
        presets: street, oblique, drive, local:NAME:EX:EZ:EH:TX:TZ:TH, overview, wall@D,
        point:X:Z@D, walkers, yard;
        --buildings I,J limits the per-lot views
  product FILE --out DIR                  a product file's steps to DIR/product.jsonl
  bounds --packs LIST [--against FILE]    model bounds through glb_bounds, against the
                                          game's (a bounds dump or a manifest mirror)
  biomes WORLD [--png FILE] [--step N]    a world definition's biome map as a new game
                                          resolves it: samples per class, the map drawn;
        [--layer plants] [--crop X0,Z0,X1,Z1]  the shore's water plants instead; a window
                                          in world metres

Packs: `test` (the hillside fixture's kinds from the frozen test pack kuopio-test, embedded),
`test:setback` (its setback versions), `fixture:REPO` (a checkout's city packs,
godot/tests/city_packs.txt, as the benchmark cities register them), or a pack folder or mods
folder (a copy: never the player's profile). A save's
packs default to those its scene used (NAME.side.json).
Output is short text; --json prints JSON; --out FILE writes it and prints a summary.
Workers: RAYON_NUM_THREADS (the answer is the same bytes at any count).
METRUM_DEBUG=1 METRUM_DEBUG_FILTER=economy,... prints those debug channels before the answer.
Exit status: 0 done, 1 the answer is no, 2 usage or failure, 3 this build lacks the query,
4 a safety refusal.";

/// Runs the tool with `args` (without the program name), printing to standard output and
/// error; returns the exit status: 0 done, 1 the answer is no, 2 usage or failure, 3 a query
/// this build lacks, 4 a safety refusal.
pub fn main(args: &[String]) -> i32 {
    let started = Instant::now();
    let parsed = match Args::parse(args) {
        Ok(parsed) => parsed,
        Err(failure) => return failure.report(),
    };
    // On the main thread, as the simulation thread and the tests call the game: its parallel
    // regions enter the extension's shared pool (sized by RAYON_NUM_THREADS) themselves, and a
    // frame's pure jobs must not be waited for on a pool worker (`PureJob`).
    let result = execute(&parsed);
    match result {
        Ok((text, status)) => {
            print!("{text}");
            if !parsed.switch("--help") && !parsed.switch("--quiet") && !parsed.positional.is_empty() {
                eprintln!("metrum-game: {:.2} s", started.elapsed().as_secs_f64());
            }
            status
        }
        Err(failure) => failure.report(),
    }
}

/// A command's failure and its exit status.
#[derive(Debug)]
struct Failure {
    status: i32,
    message: String,
}

impl Failure {
    // Status 3: the query is not in this build.
    fn missing_query(name: &str) -> Self {
        Self {
            status: 3,
            message: format!("this build has no query '{name}'"),
        }
    }

    // Status 4: a path in the player's profile.
    fn refused(message: String) -> Self {
        Self { status: 4, message }
    }

    fn report(&self) -> i32 {
        eprintln!("metrum-game: {}", self.message);
        self.status
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self { status: 2, message }
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        Self::from(message.to_owned())
    }
}

type Outcome<T> = Result<T, Failure>;

/// Parsed arguments: positionals, flags with their values in order, and switches.
#[derive(Debug, Default)]
struct Args {
    positional: Vec<String>,
    values: Vec<(String, String)>,
    switches: Vec<String>,
}

const SWITCHES: [&str; 8] = [
    "--json",
    "--help",
    "--free-lots",
    "--bits",
    "--h",
    "--quiet",
    "--all-blocks",
    "--zoned-blocks",
];

impl Args {
    fn parse(args: &[String]) -> Outcome<Self> {
        let mut out = Self::default();
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            if SWITCHES.contains(&arg.as_str()) {
                out.switches.push(arg.clone());
            } else if arg.starts_with("--") && arg.len() > 2 {
                let value = iter.next().ok_or_else(|| format!("{arg} needs a value"))?;
                out.values.push((arg.clone(), value.clone()));
            } else {
                out.positional.push(arg.clone());
            }
        }
        Ok(out)
    }

    fn switch(&self, name: &str) -> bool {
        self.switches.iter().any(|s| s == name)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.values.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    // A comma-separated list flag, empty when absent.
    fn list(&self, name: &str) -> Vec<String> {
        self.value(name)
            .map(|v| v.split(',').filter(|s| !s.is_empty()).map(str::to_owned).collect())
            .unwrap_or_default()
    }

    fn known(&self, allowed: &[&str]) -> Outcome<()> {
        for (key, _) in &self.values {
            if !allowed.contains(&key.as_str()) && key != "--out" {
                return Err(format!("Unknown option {key} here").into());
            }
        }
        Ok(())
    }

    fn positional(&self, at: usize, what: &str) -> Outcome<&str> {
        self.positional
            .get(at)
            .map(String::as_str)
            .ok_or_else(|| Failure::from(format!("Name the {what}; see metrum-game help")))
    }
}

fn execute(args: &Args) -> Outcome<(String, i32)> {
    let Some(command) = args.positional.first() else {
        return Ok((format!("{USAGE}\n"), 2));
    };
    if args.switch("--help") || command == "help" {
        return Ok((format!("{USAGE}\n"), 0));
    }
    match command.as_str() {
        "scene" => scene::command(args),
        "place" => place::command(args),
        "query" => query::command(args),
        "views" => views::command(args),
        "product" => product::command(args),
        "bounds" => packs::bounds_command(args),
        "biomes" => biomes::command(args),
        other => Err(format!("Unknown command '{other}'; see metrum-game help").into()),
    }
}
