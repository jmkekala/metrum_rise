// SPDX-License-Identifier: GPL-3.0-or-later

//! `assets::cli::tests` in a whole city.

use crate::assets::cli::document::Asset;
use crate::assets::cli::fixtures::{Fixture, STEPPED, boxes_glb, main_steps};
use serde_json::{Value, json};

// Every export measures the steps before the door from the parts and the door as they stand: the
// command and the editor's publication write the same value, a moved door or part the new one, and
// a building without steps none, whatever value the file held.
#[test]
fn every_export_writes_the_steps_before_the_door_as_measured() {
    let fixture = Fixture::new("steps");
    let write_model = |boxes: &[[f32; 6]]| {
        std::fs::write(fixture.dir().join("block.glb"), boxes_glb(boxes)).unwrap();
    };
    // Published as the editor does, from the document as it opens and edits it.
    let published = |edit: &dyn Fn(&mut Value)| -> Vec<[f32; 2]> {
        let mut state = Asset::open(&fixture.dir()).unwrap().state;
        edit(&mut state["params"]);
        let pack = fixture.root.join("published");
        crate::nodes::asset_files::publish_state(state, &pack, &|_| true).unwrap();
        let file = pack.join("assets/building.residential.cli_fixture/asset.toml");
        main_steps(&std::fs::read_to_string(file).unwrap())
    };
    write_model(&STEPPED);
    let before = fixture.manifest();
    let (said, _) = fixture.run(&["door-steps"]).unwrap();
    assert!(said.contains("steps 0.30 m high at the door"), "{said}");
    assert_eq!(fixture.manifest(), before, "asked, not written");
    fixture.run(&["door-steps", "--write"]).unwrap();
    // The wall is at z 0, the door 0.5 m out: risers 0.5 and 0.8 m from it.
    let at_door = main_steps(&fixture.manifest());
    // Within the reading's own two centimetres.
    let near = |steps: &[[f32; 2]], top: f32, foot: f32| {
        assert!(matches!(steps, [[0.0, 0.3], [a, 0.3], [b, 0.0]] if (a - top).abs() < 0.021 && (b - foot).abs() < 0.021), "{steps:?}");
    };
    near(&at_door, 0.35, 0.95);
    assert_eq!(published(&|_| {}), at_door);
    assert_eq!(fixture.run(&["round-trip"]).unwrap().1, 0);

    // The door moved 0.4 m towards the wall, then the part 0.2 m further out.
    let nearer = published(&|params| params["anchors"][0]["position"] = json!([-5.0, 0.0, 0.1]));
    near(&nearer, 0.75, 1.35);
    let further = published(&|params| params["mesh_parts"][0]["position"] = json!([-5.0, 0.0, -4.8]));
    near(&further, 0.55, 1.15);
    // A door beside the steps, or a model without them: the value in the file is not kept.
    assert!(published(&|params| params["anchors"][0]["position"] = json!([2.0, 0.0, 0.5])).is_empty());
    fixture.run(&["set-anchor", "main", "--at", "-5", "0.1"]).unwrap();
    assert_eq!(main_steps(&fixture.manifest()), nearer, "every edit of the tool measures");
    write_model(&STEPPED[..1]);
    assert!(published(&|_| {}).is_empty());
    fixture.run(&["door-steps", "--write"]).unwrap();
    assert!(!fixture.manifest().contains("steps"));
}
