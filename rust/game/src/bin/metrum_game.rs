// SPDX-License-Identifier: GPL-3.0-or-later

//! `metrum-game`: street scenes, grade sweeps, save queries, camera views and product files
//! over the simulation, without Godot (`TOOLS-54`, docs/agent_tools.md).

fn main() {
    // Without METRUM_DEBUG the output stays the answer alone.
    if std::env::var_os("METRUM_DEBUG").is_some() {
        metrum_rise::debug::init();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(metrum_rise::nodes::sim::game_cli::main(&args));
}
