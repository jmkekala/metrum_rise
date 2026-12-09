// SPDX-License-Identifier: GPL-3.0-or-later

//! The steel fences of industrial plots drawn through a fourth parked-style layer (`PARCEL-13`
//! round P13w, `docs/parcels.md` section 21.32): the rows `SimulationNode.get_lot_fences` hands
//! over by 512 m chunk (`lot_fences.rs`, 16 floats an instance: the pose, then the piece's code
//! and the variant) are grouped by piece and variant, and each group is written to every tier's
//! bucket of its piece, as the parked cars' looks are (`RENDER-65`, `RENDER-69`): the tier's
//! material keeps only the instances whose own distance from the main camera lies in its band,
//! so exactly one tier draws each piece, and the batch's visibility range (the band widened by
//! the batch's reach) skips a batch none of whose pieces can be in it.
//!
//! **Tiers.** A piece's tier starts where its thinnest member projects to 8, 4 and 2 pixels on a
//! 1080-line view of 60 degrees (`FENCE_PIXELS_PER_M_AT_1M` over the distance): the post by its
//! diameter, the bays and the gates by the bay's frame depth. The posts, three quarters of the
//! near triangles, thus take their far tiers sooner than the bays (66 mm against 42 mm: 7.7,
//! 15.4 and 30.9 m against 5.0, 9.9 and 19.8 m). The near tiers (all but the last) are split by
//! cell of the chunk ([`FENCE_NEAR_CELLS`] a side), so their detailed meshes are shaded only for
//! the cells round the camera; the last tier draws a chunk as one batch a piece, to
//! [`FENCE_DRAW_DISTANCE_M`].
//!
//! Costs: a chunk's install `O(rows x tiers)` copied (the cars' rule: each tier holds the
//! chunk's pieces), nothing a frame; no allocation once the groups' buffers have grown.

/// The fence layer's slots, live and spare (`ParkedLayer::lot_fences`).
pub(crate) const FENCE_SLOT_LIMIT: usize = 8_192;
/// The fence layer's spare slots.
pub(crate) const FENCE_SPARE_LIMIT: usize = 1_024;
/// How far a fence draws, metres: there a fence of 2.02 m stands 3.8 pixels tall on a 1080-line,
/// 60 degree view, its chain link a veil of 18 % and its tubes a tenth of a pixel; beyond it the
/// batches are dropped unseen and the last tier's material draws no instance.
pub(crate) const FENCE_DRAW_DISTANCE_M: f32 = 500.0;
/// Tiers a piece is drawn in.
pub(crate) const FENCE_TIERS: u32 = 4;
/// Variants a piece's buckets leave room for.
pub(crate) const FENCE_VARIANTS: u32 = 4;
/// Cells a side the near tiers split a chunk into: 128 m cells, the parked cars' `NEAR_CELLS`.
pub(crate) const FENCE_NEAR_CELLS: u16 = super::NEAR_CELLS;
/// Pixels a member one metre thick covers per metre of distance on a 1080-line view of 60
/// degrees: `1080 / (2 tan 30)`.
pub(crate) const FENCE_PIXELS_PER_M_AT_1M: f32 = 935.307;
// The pixels a piece's thinnest member covers where each tier after the first starts.
const TIER_PIXELS: [f32; 3] = [8.0, 4.0, 2.0];
// Floats a row and the row's piece code and variant (`lot_fences.rs` `FENCE_STRIDE`).
const STRIDE: usize = 16;
const PIECE: usize = 12;
const VARIANT: usize = 13;

/// The bucket of a piece's code (`lot_fences.rs` `PIECE_*`), its variant and a tier.
pub(crate) fn fence_bucket(piece: u32, variant: u32, tier: u32) -> u32 {
    (piece * FENCE_VARIANTS + variant.min(FENCE_VARIANTS - 1)) * FENCE_TIERS + tier
}

/// The camera distances, metres, at which a piece's tiers start, of a piece whose thinnest
/// member is `member_m` thick and which has `tiers` tiers: 0, then where the member covers 8, 4
/// and 2 pixels; the last ends at [`FENCE_DRAW_DISTANCE_M`]. O(1).
pub(crate) fn fence_tier_starts(member_m: f32, tiers: usize) -> Vec<f32> {
    let mut starts = vec![0.0];
    for px in TIER_PIXELS.iter().take(tiers.saturating_sub(1)) {
        starts.push(member_m * FENCE_PIXELS_PER_M_AT_1M / px);
    }
    starts
}

/// The cells a side a tier's bucket splits a chunk into: [`FENCE_NEAR_CELLS`] for every tier
/// but the last of `tiers`, 1 (the chunk as one batch) for the last.
pub(crate) fn fence_cells(tier: u32, tiers: u32) -> u16 {
    if tier + 1 < tiers { FENCE_NEAR_CELLS } else { 1 }
}

/// A chunk's fence rows grouped by piece and variant, kept for the groups' capacity.
#[derive(Default)]
pub(crate) struct FenceGroups {
    // (piece, variant) and its rows, in the order first met; emptied, not dropped, between
    // chunks.
    groups: Vec<((u32, u32), Vec<f32>)>,
    // The install's buckets: (bucket, group index).
    buckets: Vec<(u32, usize)>,
}

impl FenceGroups {
    /// Groups `rows` (16 floats a piece) by piece and variant and lists, for each group, every
    /// tier bucket `registered` says has its mesh. A row of a piece or variant with no
    /// registered bucket draws nothing. `O(rows x groups + groups x tiers)`; the groups are at
    /// most the family's pieces times its variants.
    pub(crate) fn split(&mut self, rows: &[f32], registered: impl Fn(u32) -> bool) {
        for (_, group) in &mut self.groups {
            group.clear();
        }
        for row in rows.as_chunks::<STRIDE>().0 {
            let key = (row[PIECE].max(0.0) as u32, row[VARIANT].max(0.0) as u32);
            let at = match self.groups.iter().position(|(k, _)| *k == key) {
                Some(at) => at,
                None => {
                    self.groups.push((key, Vec::new()));
                    self.groups.len() - 1
                }
            };
            self.groups[at].1.extend_from_slice(row);
        }
        self.buckets.clear();
        for (at, ((piece, variant), group)) in self.groups.iter().enumerate() {
            if group.is_empty() {
                continue;
            }
            for tier in 0..FENCE_TIERS {
                let bucket = fence_bucket(*piece, *variant, tier);
                if registered(bucket) {
                    self.buckets.push((bucket, at));
                }
            }
        }
    }

    /// The install's buckets and their rows: each group's rows under each of its tiers'
    /// buckets.
    pub(crate) fn buckets(&self) -> impl Iterator<Item = (u32, &[f32])> + Clone {
        self.buckets
            .iter()
            .map(|&(bucket, at)| (bucket, self.groups[at].1.as_slice()))
    }
}

/// One fence piece as the renderer loads it (`SimulationNode.get_lot_fence_catalogue`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FenceCataloguePiece {
    /// The piece's code in the rows (`lot_fences.rs` `PIECE_*`): 0 the post, 1 the bay, 2 the
    /// half bay, 3 and on the gates in the family's order.
    pub(crate) code: u32,
    /// The qualified asset id.
    pub(crate) asset: String,
    /// The asset's folder, where its variants' textures lie.
    pub(crate) dir: String,
    /// Its tiers' model files, joined to the folder.
    pub(crate) lods: Vec<String>,
    /// Where each tier starts, metres of camera distance ([`fence_tier_starts`]).
    pub(crate) starts: Vec<f32>,
    /// The colour variants, the default first.
    pub(crate) variants: Vec<String>,
    /// The chain link's cutout facts (`[prop.line.cutout]`): its coverage, the texels a diamond
    /// spans (its cell times the texels a metre, the larger of the two axes) and the alpha
    /// cutoff; `None` for a piece without chain link.
    pub(crate) cutout: Option<[f32; 3]>,
}

/// The registered fence family's pieces as the renderer loads them, by code; empty when no
/// family is registered (`AssetRegistry::fence_family`), and nothing is drawn. The post's tiers
/// start by its diameter, every other piece's by the bay's frame depth (`bounding_size_m`'s
/// depth). O(pieces).
pub(crate) fn fence_catalogue(registry: &crate::assets::AssetRegistry) -> Vec<FenceCataloguePiece> {
    let Some(family) = registry.fence_family() else {
        return Vec::new();
    };
    let ids = [&family.post, &family.bay, &family.half]
        .into_iter()
        .chain(family.gates.iter().map(|gate| &gate.3));
    let depth = |id: &str| {
        let manifest = &registry.get(id)?.manifest;
        Some(manifest.prop.as_ref()?.bounding_size_m[2])
    };
    let frame = depth(&family.bay).unwrap_or(0.04);
    let mut pieces = Vec::new();
    for (code, id) in ids.enumerate() {
        let Some(entry) = registry.get(id) else {
            continue;
        };
        let manifest = &entry.manifest;
        let Some(line) = manifest.prop_line() else {
            continue;
        };
        let member = if code == 0 { line.post_diameter_m } else { frame };
        let lods: Vec<String> = (manifest.lods.iter())
            .map(|lod| {
                std::path::Path::new(&entry.asset_dir)
                    .join(&lod.file)
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        let cutout = line.cutout.as_ref().map(|cut| {
            let texels = (cut.cell_m[0] * cut.texels_per_m[0]).max(cut.cell_m[1] * cut.texels_per_m[1]);
            [cut.coverage, texels, cut.alpha_cutoff]
        });
        pieces.push(FenceCataloguePiece {
            code: code as u32,
            asset: id.clone(),
            dir: entry.asset_dir.clone(),
            starts: fence_tier_starts(member, lods.len().min(FENCE_TIERS as usize)),
            lods,
            variants: line.variants.clone(),
            cutout,
        });
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::super::super::super::backend::Scenario;
    use super::super::super::super::backend::recorder::Recorder;
    use super::super::{Aabb, ParkedLayer};
    use super::*;

    // A row of piece `piece` at `x` metres along the chunk, 3 m from its edge.
    fn row(piece: f32, x: f32) -> [f32; 16] {
        [
            1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 3.0, piece, 0.0, 0.0, 0.0,
        ]
    }

    const PIECE_BOUNDS: Aabb = Aabb {
        position: [-1.25, 0.0, -0.03],
        size: [2.5, 2.0, 0.06],
    };

    /// The tiers by projected size: the post (66 mm) takes its far tiers sooner than the bays
    /// (42.4 mm); the last tier ends at the draw distance.
    #[test]
    fn the_posts_take_their_far_tiers_sooner_than_the_bays() {
        let post = fence_tier_starts(0.066, 4);
        let bay = fence_tier_starts(0.0424, 4);
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(near(post[1], 7.72) && near(post[2], 15.43) && near(post[3], 30.87), "{post:?}");
        assert!(near(bay[1], 4.96) && near(bay[2], 9.91) && near(bay[3], 19.83), "{bay:?}");
        assert_eq!(fence_tier_starts(0.066, 2).len(), 2);
        assert_eq!((fence_cells(0, 4), fence_cells(2, 4), fence_cells(3, 4)), (4, 4, 1));
    }

    /// The fence test pack's catalogue: seven pieces by code (the post, the bay, the half bay,
    /// the gates by opening, right first), four tiers each, the chain link's facts on all but the
    /// post (a diamond 32 texels across, 18 % covered, cut at 0.33).
    #[test]
    fn the_test_packs_catalogue_lists_its_pieces_by_code() {
        let mut registry = crate::assets::AssetRegistry::default();
        assert!(fence_catalogue(&registry).is_empty(), "no family, nothing drawn");
        let pack = concat!(env!("CARGO_MANIFEST_DIR"), "/../godot/tests/mods/verkkoaita-fence/assets");
        let mut folders: Vec<_> = (std::fs::read_dir(pack).unwrap())
            .map(|entry| entry.unwrap().path())
            .collect();
        folders.sort();
        for folder in folders {
            let text = std::fs::read_to_string(folder.join("asset.toml")).unwrap();
            registry.register("verkkoaita-fence", text.parse().unwrap(), "fence".into());
        }
        let pieces = fence_catalogue(&registry);
        let short: Vec<(u32, &str)> = (pieces.iter())
            .map(|p| (p.code, p.asset.rsplit('.').next().unwrap()))
            .collect();
        assert_eq!(
            short,
            vec![
                (0, "verkkoaita_post"),
                (1, "verkkoaita_panel"),
                (2, "verkkoaita_panel_half"),
                (3, "verkkoaita_gate_4_5m_right"),
                (4, "verkkoaita_gate_4_5m_left"),
                (5, "verkkoaita_gate_6m_right"),
                (6, "verkkoaita_gate_6m_left"),
            ]
        );
        for piece in &pieces {
            assert_eq!((piece.lods.len(), piece.starts.len()), (4, 4));
            assert!(piece.lods[0].starts_with("fence/") && piece.lods[0].ends_with("_lod0.glb"));
            assert_eq!(piece.variants, ["galvanised", "green", "black"]);
            let cutout = piece.cutout.map(|c| (c[0], (c[1] * 10.0).round(), c[2]));
            if piece.code == 0 {
                assert_eq!(cutout, None);
            } else {
                assert_eq!(cutout, Some((0.1797, 320.0, 0.33)), "{}", piece.asset);
            }
        }
        assert!((pieces[0].starts[3] - 30.87).abs() < 0.01 && (pieces[1].starts[3] - 19.83).abs() < 0.01);
    }

    /// Every row is an instance of its piece's and variant's every registered tier, and of no
    /// other bucket; a piece with no registered mesh draws nothing.
    #[test]
    fn each_row_draws_in_every_tier_of_its_piece() {
        let rows: Vec<f32> = [row(0.0, 10.0), row(1.0, 11.25), row(0.0, 12.5), row(3.0, 20.0)]
            .concat();
        let mut layer = ParkedLayer::lot_fences();
        for piece in [0u32, 1] {
            for tier in 0..FENCE_TIERS {
                let cells = fence_cells(tier, FENCE_TIERS);
                let band = [tier as f32 * 10.0, (tier + 1) as f32 * 10.0];
                layer.register(fence_bucket(piece, 0, tier), piece * 4 + tier, PIECE_BOUNDS, band, cells);
            }
        }
        let mut groups = FenceGroups::default();
        groups.split(&rows, |bucket| layer.has_mesh(bucket));
        let mut backend = Recorder::new();
        assert!(layer.install(&mut backend, (0, 0), groups.buckets()));
        // posts and bays, four tiers each; the gate (piece 3) has no mesh
        let mut drawn: Vec<(u32, usize)> = backend
            .visible(Scenario::Main)
            .map(|(_, instance)| {
                let multimesh = &backend.multimeshes[&instance.base];
                let count = multimesh.visible_count.unwrap_or(multimesh.capacity) as usize;
                (multimesh.mesh.unwrap(), count)
            })
            .collect();
        drawn.sort_unstable();
        assert_eq!(
            drawn,
            vec![(0, 2), (1, 2), (2, 2), (3, 2), (4, 1), (5, 1), (6, 1), (7, 1)]
        );
        // the fences cast the sun's shadow
        assert!(
            backend
                .visible(Scenario::Main)
                .all(|(_, instance)| instance.shadow == super::super::super::super::backend::Shadow::On)
        );
        // a second chunk's split reuses the groups: the same rows, the same buckets
        let before: Vec<(u32, Vec<f32>)> =
            groups.buckets().map(|(b, r)| (b, r.to_vec())).collect();
        groups.split(&rows, |bucket| layer.has_mesh(bucket));
        let after: Vec<(u32, Vec<f32>)> = groups.buckets().map(|(b, r)| (b, r.to_vec())).collect();
        assert_eq!(before, after);
    }
}
