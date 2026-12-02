// SPDX-License-Identifier: GPL-3.0-or-later

//! `metrum-game` is relocatable (`TOOLS-54`): a copy of the binary, run from another folder,
//! builds a scene of the embedded hillside kinds; nothing it needs is read from the source
//! tree at run time.

use std::process::Command;

#[test]
fn a_copied_binary_builds_a_scene_from_another_folder() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("metrum-game-relocated");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let binary = dir.join("metrum-game");
    std::fs::copy(env!("CARGO_BIN_EXE_metrum-game"), &binary).unwrap();
    std::fs::write(
        dir.join("street.json"),
        r#"{"v": 1, "world": {"climb": 0.08},
            "streets": [{"points": [[-100, 0], [100, 0]]}],
            "packs": ["test", "test:setback"],
            "lots": [{"asset": "building.residential.rowhouse_1_setback", "side": -1}]}"#,
    )
    .unwrap();
    let help = Command::new(&binary).arg("help").current_dir(&dir).output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("scene SPEC"));
    let scene = Command::new(&binary)
        .args(["scene", "street.json", "--out", "out", "--json"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(scene.status.success(), "{}", String::from_utf8_lossy(&scene.stderr));
    let answer: serde_json::Value = serde_json::from_slice(&scene.stdout).unwrap();
    assert_eq!(answer["rows"][0]["verdict"], "built", "{answer}");
    assert!(dir.join("out/street.sqlite").is_file());
    assert!(dir.join("out/street.scene.json").is_file());
}
