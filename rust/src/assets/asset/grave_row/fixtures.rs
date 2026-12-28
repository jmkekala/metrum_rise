// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `grave_row::tests` that other test modules use too.

/// The manifest of the coffin graves' row `n` of three, four tiers.
pub(crate) fn row_toml(n: usize) -> String {
    let mut toml = format!(
        "asset_id = \"prop.grave.hautarivi_{n}\"\ndisplay_name = \"Row\"\n
[prop]\ncategory = \"cemetery\"\nbounding_size_m = [5.83, 1.26, 0.74]\nsnap_mode = \"free\"\nterrain_behavior = \"conform_to_surface\"
[prop.grave_row]\ngraves = 5\ncell_m = [6.0, 2.5]\npivot_m = [0.0, -0.78]\nvariants = [\"mixed_granite\"]\n"
    );
    for tier in 0..4 {
        let from = tier * 20;
        toml.push_str(&format!("\n[[lods]]\nfile = \"row_lod{tier}.glb\"\ndistance_min_m = {from}\n"));
        if tier < 3 {
            toml.push_str(&format!("distance_max_m = {}\n", from + 20));
        }
    }
    toml
}
