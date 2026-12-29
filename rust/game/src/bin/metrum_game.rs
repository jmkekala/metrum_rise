// SPDX-License-Identifier: GPL-3.0-or-later

//! `metrum-game`: street scenes, grade sweeps, save queries, camera views and product files
//! over the simulation, without Godot (`TOOLS-54`, docs/agent_tools.md).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(metrum_rise::nodes::sim::game_cli::main(&args));
}
