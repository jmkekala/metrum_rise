// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `archive::tests` that other test modules use too.

use crate::assets::archive::{Exported, export};
use std::fs;
use std::path::PathBuf;

pub(super) struct Fixture(pub(super) PathBuf);

impl Fixture {
    // mods/test-pack with one prop whose glTF loads an image and a buffer, plus credits,
    // a thumbnail and unreferenced files export must leave out.
    pub(super) fn new() -> Self {
        let fixture = Self(std::env::temp_dir().join(format!("metrum-archive-{}", crate::assets::authoring::files::token())));
        fixture.write(
            "pack.toml",
            "pack_id = \"test-pack\"\nschema_version = 1\ndisplay_name = \"Test\"\n\
             version = \"1.0.0\"\nauthor = \"A\"\nlicense = \"CC0\"\ntags = [\"kept\"]\n",
        );
        fixture.write(
            "assets/prop.bench/asset.toml",
            &manifest("prop.bench", "\"thumb.png\""),
        );
        fixture.write(
            "assets/prop.bench/model.gltf",
            r#"{"images":[{"uri":"tex.png"}],"buffers":[{"uri":"mesh.bin"}]}"#,
        );
        fixture.write("assets/prop.bench/tex.png", "png");
        fixture.write("assets/prop.bench/mesh.bin", "mesh");
        fixture.write("assets/prop.bench/thumb.png", "thumb");
        fixture.write("assets/prop.bench/attribution/other.toml", "credit");
        fixture.write("assets/prop.bench/unused.png", "stale");
        fixture.write("assets/prop.bench/source.blend", "draft");
        fixture.write("pack.index.bin", "cache");
        fixture.write("checksums.sha256", "stale");
        fs::create_dir_all(fixture.0.join("out")).unwrap();
        fixture
    }
    pub(super) fn pack(&self) -> PathBuf {
        self.0.join("mods/test-pack")
    }
    pub(super) fn write(&self, relative: &str, data: &str) {
        let path = self.pack().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    pub(super) fn export(&self, out: &str, bump: Option<&str>) -> Result<Exported, String> {
        let destination = self.0.join(out);
        fs::create_dir_all(&destination).unwrap();
        export(&self.0.join("mods"), "test-pack", &destination, bump)
    }
    pub(super) fn out_files(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.0.join("out"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mesh = self.pack().join("assets/prop.bench/mesh.bin");
            let _ = fs::set_permissions(mesh, fs::Permissions::from_mode(0o644));
        }
        fs::remove_dir_all(&self.0).unwrap();
    }
}

pub(super) fn manifest(id: &str, thumbnail: &str) -> String {
    format!(
        "asset_id = \"{id}\"\ndisplay_name = \"Bench\"\nthumbnail = {thumbnail}\n[prop]\n\
         category = \"test\"\nbounding_size_m = [1.0, 1.0, 1.0]\nsnap_mode = \"free\"\n\
         terrain_behavior = \"flat_ground\"\n[[lods]]\nfile = \"model.gltf\"\ndistance_min_m = 0.0\n"
    )
}
