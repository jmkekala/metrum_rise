// SPDX-License-Identifier: GPL-3.0-or-later

//! `metrum-asset`: the asset editor's checks, operations and plan image over a pack's files,
//! without Godot (`TOOLS-52`, docs/asset_editor.md "Asset command-line tool").

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(metrum_rise::assets::cli::main(&args));
}
