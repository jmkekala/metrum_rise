// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `fences::tests` that other test modules use too.

use crate::nodes::sim::render::stream::layers::parked::{Aabb, ParkedLayer};
use crate::nodes::sim::render::stream::layers::parked::fences::{
    FenceCataloguePiece, fence_bucket, fence_cells,
};

// The models' triangles a tier and surfaces, by asset name: the lot props' (`PARCEL-92`), the
// houses' yard props' and the fence's.
pub(crate) fn model_facts(asset: &str) -> (&'static [u64], u64) {
    match asset.rsplit('.').next().unwrap() {
        "pysakointivalaisin_kaksivartinen" => (&[316, 124, 84], 1),
        "pysakointivalaisin_yksivartinen" => (&[240, 92, 64], 1),
        "pihavalaisin_hattu" => (&[282, 162, 90], 1),
        "pihavalomasto_kolme_valoa" => (&[404, 184, 128], 1),
        "kierratyspiste_nelja" => (&[596, 176, 108], 1),
        "keraysastia_kartonki" => (&[136, 136, 104], 1),
        "keraysastia_metalli" => (&[104, 104, 88], 1),
        "jateastia_660l_pari" => (&[584, 200, 72], 1),
        "postilaatikkorivi_kahdeksan" => (&[220, 188, 76], 1),
        "grillikatos" => (&[642, 184, 160], 1),
        "leikkimokki" => (&[308, 196, 148], 1),
        "pihakeinu" => (&[524, 180], 1),
        "trampoliini" => (&[620, 188], 2),
        "hautarivi_1" | "hautarivi_2" | "hautarivi_3" => (&[310, 94, 66, 52], 1),
        "verkkoaita_post" => (&TRIANGLES[0], 1),
        "verkkoaita_panel" | "verkkoaita_panel_half" => (&TRIANGLES[1], 2),
        "verkkoaita_gate_6m_right" | "verkkoaita_gate_6m_left" => (&TRIANGLES[5], 2),
        _ => (&TRIANGLES[3], 2),
    }
}

/// Registers every catalogue piece's variants and tiers in `layer`, each bucket its own mesh, the
/// piece's stated size as its bounds, as `lot_fences.gd` does with the loaded models.
pub(crate) fn register_catalogue(
    layer: &mut ParkedLayer,
    registry: &crate::assets::AssetRegistry,
    pieces: &[FenceCataloguePiece],
) {
    for piece in pieces {
        let prop = registry.get(&piece.asset).unwrap().manifest.prop.as_ref().unwrap();
        let [x, y, z] = prop.bounding_size_m;
        let bounds = Aabb { position: [-x / 2.0, 0.0, -z / 2.0], size: [x, y, z] };
        let tiers = piece.starts.len() as u32;
        assert_eq!(tiers as usize, model_facts(&piece.asset).0.len(), "{}", piece.asset);
        for variant in 0..piece.variants.len() as u32 {
            for tier in 0..tiers {
                let end = piece.starts.get(tier as usize + 1).copied().unwrap_or(piece.end);
                let bucket = fence_bucket(piece.code, variant, tier);
                layer.register(bucket, bucket, bounds, [piece.starts[tier as usize], end], fence_cells(tier, tiers));
            }
        }
    }
}

// The fence test pack's triangles a tier, by piece code (its model facts), and draw calls
// an instance batch (surfaces: the post one, every other piece its frame and its chain link).
pub(super) const TRIANGLES: [[u64; 4]; 7] = [
    [118, 62, 28, 12],
    [40, 24, 24, 20],
    [40, 24, 24, 20],
    [148, 112, 76, 48],
    [148, 112, 76, 48],
    [180, 120, 76, 48],
    [180, 120, 76, 48],
];
