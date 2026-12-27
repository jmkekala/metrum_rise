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
//! the cells round the camera; the last tier by larger cells ([`FENCE_FAR_CELLS`]), to
//! [`FENCE_DRAW_DISTANCE_M`], so no such batch is drawn beyond 681 m. A piece and variant with at
//! most [`SPLIT_ABOVE_LOT_ROWS`] rows in a chunk is not split in any tier (`PARCEL-96`): its batch's range
//! reaches every piece it holds, at most 862 m for a fence's. Budget of 100 fenced factories
//! (`a_hundred_fenced_factories_hold_the_budget`, every batch taken as in view): from 40 m above
//! them 108 draw calls, 0.52 M triangles submitted and 0.34 M rasterized; from 150 m 88, 0.34 M
//! and 0.33 M; from the whole-town view (700 m) none.
//!
//! Costs: a chunk's install `O(rows x tiers)` copied (the cars' rule: each tier holds the
//! chunk's pieces), nothing a frame; no allocation once the groups' buffers have grown.

/// The lot layer keeps every chunk resident. Fences and props on the 30k city need room
/// beyond the cars' pool once factories and row houses have lamps (`PARCEL-96`, 21.40).
/// Slots grow on demand. Each costs one MultiMesh and one main instance, with 64 bytes
/// of transform and custom data per row of capacity (at least 16 rows, or 1 KiB).
pub(crate) const SLOT_LIMIT: usize = 32_768;
/// Keep up to this many rows of one piece and variant together per chunk at every tier.
/// Larger groups split by the tier's cells.
pub(crate) const SPLIT_ABOVE_LOT_ROWS: u32 = 64;
/// Spare slots retained for reuse within the lot layer's limit.
pub(crate) const FENCE_SPARE_LIMIT: usize = 1_024;
/// How far a fence draws, metres: there a fence of 2.02 m stands 3.8 pixels tall on a 1080-line,
/// 60 degree view, its chain link a veil of 18 % and its tubes a tenth of a pixel; beyond it the
/// batches are dropped unseen and the last tier's material draws no instance.
pub(crate) const FENCE_DRAW_DISTANCE_M: f32 = 500.0;
/// How far the layer draws, metres: 1,871 m, where a prop 4 m large covers 2 pixels on a
/// 1080-line, 60 degree view (round P13x). A larger prop ends there too (`PARCEL-92`): what is
/// large of a lamp or a mast is a pole, a sixth of a pixel wide at that distance, and holding
/// chunks to a 13 m prop's 2 pixels (6,080 m) would hold ten times as many. A fence's batches
/// still end at [`FENCE_DRAW_DISTANCE_M`], its bands' end.
pub(crate) const LOT_LAYER_DRAW_DISTANCE_M: f32 =
    4.0 * FENCE_PIXELS_PER_M_AT_1M / YARD_LAST_PIXELS;
/// The pixels a yard prop's greatest extent covers where it is drawn no more (round P13x).
pub(crate) const YARD_LAST_PIXELS: f32 = 2.0;
/// Tiers a piece is drawn in.
pub(crate) const FENCE_TIERS: u32 = 4;
/// Variants a piece's buckets leave room for.
pub(crate) const FENCE_VARIANTS: u32 = 4;
/// Cells a side the near tiers split a chunk into: 128 m cells, the parked cars' `NEAR_CELLS`.
pub(crate) const FENCE_NEAR_CELLS: u16 = super::NEAR_CELLS;
/// Cells a side the last tier splits a chunk into: 256 m cells, so a batch's reach (181 m) ends
/// its range by 681 m and the whole-town view draws none (a chunk-wide batch reaches 362 m and
/// submits its pieces, collapsed, to 862 m: only the few of a piece kept whole, `PARCEL-96`).
pub(crate) const FENCE_FAR_CELLS: u16 = 2;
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
/// but the last of `tiers`, [`FENCE_FAR_CELLS`] for the last.
pub(crate) fn fence_cells(tier: u32, tiers: u32) -> u16 {
    if tier + 1 < tiers { FENCE_NEAR_CELLS } else { FENCE_FAR_CELLS }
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
    /// Where its last tier ends, metres of camera distance: [`FENCE_DRAW_DISTANCE_M`] for a
    /// fence's piece, [`yard_prop_end`] for a yard prop's.
    pub(crate) end: f32,
    /// The lamp of a yard prop that is one (`[prop.yard.lamp]`, `PARCEL-94`), or of a building's
    /// yard prop part (`PARCEL-101`, a piece without a model): its lens glows and
    /// its heads join the street lamps' book.
    pub(crate) lamp: Option<crate::assets::asset::YardLamp>,
}

/// The camera distances, metres, at which a yard prop's tiers start (round P13x), of a prop whose
/// greatest extent is `size_m` with `tiers` tiers: 0, then where it covers the building props'
/// switch pixels (`lod_policy::switch_pixels`: 512, 256, ...), as a building's tiers, or where
/// the manifest's `stated` (`tiers_m`) says; never before the tier in front of it. O(1).
pub(crate) fn yard_tier_starts(size_m: f32, tiers: usize, stated: &[f32]) -> Vec<f32> {
    use crate::assets::lod_policy::{LodQuality, switch_pixels};
    let mut starts = vec![0.0f32];
    for k in 0..tiers.saturating_sub(1) {
        let ruled = size_m * FENCE_PIXELS_PER_M_AT_1M / switch_pixels(k, LodQuality::Balanced);
        let start = stated.get(k).copied().unwrap_or(ruled);
        starts.push(start.max(starts[k]));
    }
    starts
}

/// Where a yard prop of greatest extent `size_m` is drawn no more (round P13x): it covers
/// [`YARD_LAST_PIXELS`] there, or the layer ends ([`LOT_LAYER_DRAW_DISTANCE_M`]), or the
/// manifest's `stated` (`end_m`) says so, the nearest. O(1).
pub(crate) fn yard_prop_end(size_m: f32, stated: Option<f32>) -> f32 {
    (size_m * FENCE_PIXELS_PER_M_AT_1M / YARD_LAST_PIXELS)
        .min(LOT_LAYER_DRAW_DISTANCE_M)
        .min(stated.unwrap_or(f32::INFINITY))
}

// The registered yard props as pieces, by code (`lot_fences.rs` `YARD_PIECE_BASE` plus the
// prop's index in the registry's yard props), appended to `pieces`. O(yard props).
fn yard_pieces(registry: &crate::assets::AssetRegistry, pieces: &mut Vec<FenceCataloguePiece>) {
    let base = crate::nodes::sim::core::lot_fences::YARD_PIECE_BASE as u32;
    for (index, id) in registry.yard_prop_ids().enumerate() {
        let Some(entry) = registry.get(id) else {
            continue;
        };
        let manifest = &entry.manifest;
        let (Some(prop), Some(yard)) = (manifest.prop.as_ref(), manifest.prop_yard()) else {
            continue;
        };
        let size = prop.bounding_size_m.iter().fold(0.0f32, |m, &v| m.max(v));
        let lods = lod_files(entry);
        let cutout = yard.cutout.as_ref().map(cutout_facts);
        pieces.push(FenceCataloguePiece {
            code: base + index as u32,
            asset: id.to_string(),
            dir: entry.asset_dir.clone(),
            starts: yard_tier_starts(size, lods.len().min(FENCE_TIERS as usize), &yard.tiers_m),
            lods,
            variants: yard.variants.clone(),
            cutout,
            end: yard_prop_end(size, yard.end_m),
            lamp: yard.lamp,
        });
    }
}

// The registered grave rows and log stacks as pieces, by code (`lot_fences.rs` `GRAVE_PIECE_BASE`
// plus the prop's index in the registry's grave rows), their tiers by the model's size as a yard prop's
// (`PARCEL-98`), appended to `pieces`. O(grave rows).
fn grave_pieces(registry: &crate::assets::AssetRegistry, pieces: &mut Vec<FenceCataloguePiece>) {
    let base = crate::nodes::sim::core::lot_fences::GRAVE_PIECE_BASE as u32;
    for (index, id) in registry.grave_row_ids().enumerate() {
        let Some(entry) = registry.get(id) else {
            continue;
        };
        let manifest = &entry.manifest;
        let (Some(prop), Some((_, variants))) = (manifest.prop.as_ref(), manifest.bed_prop()) else {
            continue;
        };
        let size = prop.bounding_size_m.iter().fold(0.0f32, |m, &v| m.max(v));
        let lods = lod_files(entry);
        pieces.push(FenceCataloguePiece {
            code: base + index as u32,
            asset: id.to_string(),
            dir: entry.asset_dir.clone(),
            starts: yard_tier_starts(size, lods.len().min(FENCE_TIERS as usize), &[]),
            lods,
            variants: variants.to_vec(),
            cutout: None,
            end: yard_prop_end(size, None),
            lamp: None,
        });
    }
}

// The lamps of the buildings' yard prop parts (`PARCEL-101`), by code (`lot_fences.rs`
// `YARD_LAMP_BASE` plus the lamp's place in the registry's yard lamps), appended to `pieces`: no
// model, since the building layer draws the part; only the lamp, for the street lamps' book.
// O(lamps).
fn lamp_pieces(registry: &crate::assets::AssetRegistry, pieces: &mut Vec<FenceCataloguePiece>) {
    let base = crate::nodes::sim::core::lot_fences::YARD_LAMP_BASE as u32;
    pieces.extend(registry.yard_lamps().iter().enumerate().map(|(index, &lamp)| {
        FenceCataloguePiece {
            code: base + index as u32,
            asset: String::new(),
            dir: String::new(),
            lods: Vec::new(),
            starts: Vec::new(),
            variants: Vec::new(),
            cutout: None,
            end: 0.0,
            lamp: Some(lamp),
        }
    }));
}

// An asset's tiers' model files, joined to its folder.
fn lod_files(entry: &crate::assets::AssetEntry) -> Vec<String> {
    (entry.manifest.lods.iter())
        .map(|lod| {
            std::path::Path::new(&entry.asset_dir)
                .join(&lod.file)
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

// A cutout's facts as the renderer reads them: its coverage, the texels a cell spans (the larger
// of the two axes) and the alpha cutoff.
fn cutout_facts(cut: &crate::assets::asset::LineCutout) -> [f32; 3] {
    let texels = (cut.cell_m[0] * cut.texels_per_m[0]).max(cut.cell_m[1] * cut.texels_per_m[1]);
    [cut.coverage, texels, cut.alpha_cutoff]
}

/// The registered fence family's pieces as the renderer loads them, by code, then the
/// registered yard props' (round P13x, [`yard_tier_starts`]), then the grave rows'
/// (`PARCEL-98`), then the lamps of the buildings' yard prop parts (`PARCEL-101`, no model); empty
/// when none is registered (`AssetRegistry::fence_family`, `AssetRegistry::yard_prop_ids`,
/// `AssetRegistry::grave_row_ids`, `AssetRegistry::yard_lamps`), and nothing is drawn. The
/// post's tiers start by its diameter, every other fence piece's by the bay's frame depth
/// (`bounding_size_m`'s depth). O(pieces).
pub(crate) fn fence_catalogue(registry: &crate::assets::AssetRegistry) -> Vec<FenceCataloguePiece> {
    let mut pieces = Vec::new();
    yard_pieces(registry, &mut pieces);
    grave_pieces(registry, &mut pieces);
    lamp_pieces(registry, &mut pieces);
    let Some(family) = registry.fence_family() else {
        return pieces;
    };
    let ids = [&family.post, &family.bay, &family.half]
        .into_iter()
        .chain(family.gates.iter().map(|gate| &gate.3));
    let depth = |id: &str| {
        let manifest = &registry.get(id)?.manifest;
        Some(manifest.prop.as_ref()?.bounding_size_m[2])
    };
    let frame = depth(&family.bay).unwrap_or(0.04);
    let mut fence = Vec::new();
    for (code, id) in ids.enumerate() {
        let Some(entry) = registry.get(id) else {
            continue;
        };
        let manifest = &entry.manifest;
        let Some(line) = manifest.prop_line() else {
            continue;
        };
        let member = if code == 0 { line.post_diameter_m } else { frame };
        let lods = lod_files(entry);
        let cutout = line.cutout.as_ref().map(cutout_facts);
        fence.push(FenceCataloguePiece {
            code: code as u32,
            asset: id.clone(),
            dir: entry.asset_dir.clone(),
            starts: fence_tier_starts(member, lods.len().min(FENCE_TIERS as usize)),
            lods,
            variants: line.variants.clone(),
            cutout,
            end: FENCE_DRAW_DISTANCE_M,
            lamp: None,
        });
    }
    fence.append(&mut pieces);
    fence
}

#[cfg(test)]
pub(crate) mod tests {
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
        assert_eq!((fence_cells(0, 4), fence_cells(2, 4), fence_cells(3, 4)), (4, 4, 2));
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

    /// Round G2: each gate of the fence test pack, its tiers as imported (`glb_triangles`, the
    /// asset tool's reader of the game's import) holding the facts' triangles ([`TRIANGLES`]),
    /// its leaf drawn by exactly one tier at each camera distance, by the layer's batch range and
    /// the catalogue's bands (the bay's frame depth: 4.96, 9.91 and 19.83 m): tier 0 at 4 m, 1 at
    /// 8 m, 2 at 15 m, 3 at 25 m.
    #[test]
    fn a_gate_leaf_draws_one_tier_at_each_distance() {
        use crate::assets::authoring::glb_bounds::{glb_bounds, glb_triangles};
        let pack = concat!(env!("CARGO_MANIFEST_DIR"), "/../godot/tests/mods/verkkoaita-fence/assets");
        let mut registry = crate::assets::AssetRegistry::default();
        for folder in std::fs::read_dir(pack).unwrap() {
            let folder = folder.unwrap().path();
            let text = std::fs::read_to_string(folder.join("asset.toml")).unwrap();
            registry.register("verkkoaita-fence", text.parse().unwrap(), folder.to_string_lossy().into());
        }
        let pieces = fence_catalogue(&registry);
        for piece in &pieces[3..7] {
            let code = piece.code as usize;
            let triangles: Vec<u64> = (piece.lods.iter())
                .map(|lod| glb_triangles(std::path::Path::new(lod)).unwrap().len() as u64)
                .collect();
            assert_eq!(triangles, TRIANGLES[code], "{}", piece.asset);
            let [lo, hi] = glb_bounds(std::path::Path::new(&piece.lods[0])).unwrap();
            let bounds = Aabb { position: lo, size: [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]] };
            let mut layer = ParkedLayer::lot_fences();
            for tier in 0..FENCE_TIERS {
                let end = piece.starts.get(tier as usize + 1).copied().unwrap_or(piece.end);
                let band = [piece.starts[tier as usize], end];
                layer.register(fence_bucket(piece.code, 0, tier), tier, bounds, band, fence_cells(tier, FENCE_TIERS));
            }
            let mut rows = row(piece.code as f32, 100.0);
            rows[11] = 100.0;
            let mut groups = FenceGroups::default();
            groups.split(&rows, |bucket| layer.has_mesh(bucket));
            let mut backend = Recorder::new();
            assert!(layer.install(&mut backend, (0, 0), groups.buckets()));
            let mut drawn = Vec::new();
            for distance in [4.0f32, 8.0, 15.0, 25.0] {
                let eye = [100.0, 0.0, 100.0 + distance];
                let mut tiers = Vec::new();
                for (_, instance) in backend.visible(Scenario::Main) {
                    let multimesh = &backend.multimeshes[&instance.base];
                    let c = multimesh.aabb.center();
                    let d = ((c[0] - eye[0]).powi(2) + (c[1] - eye[1]).powi(2) + (c[2] - eye[2]).powi(2)).sqrt();
                    let tier = multimesh.mesh.unwrap() as usize;
                    let end = piece.starts.get(tier + 1).copied().unwrap_or(piece.end);
                    if d >= instance.range[0] && d < instance.range[1] && distance >= piece.starts[tier] && distance < end {
                        tiers.push(tier);
                    }
                }
                drawn.push(tiers);
            }
            eprintln!("G2 gate {}: triangles {triangles:?}, tier starts {:?}, drawn at 4/8/15/25 m {drawn:?}", piece.asset, piece.starts);
            assert_eq!(drawn, [[0], [1], [2], [3]], "{}", piece.asset);
        }
    }

    /// Bar P13x-6: the yard props' catalogue, after the fence's pieces: codes 16 to 19 in the
    /// registry's order, each prop's tiers starting where it covers 512 and 256 pixels and its
    /// last ending where it covers 2 (the grill shelter, 3 m: 5.48 m, 10.96 m and 1,403 m), the
    /// trampoline's net with its cutout's facts.
    #[test]
    fn the_yard_props_join_the_catalogue_after_the_fence() {
        let mut registry = crate::assets::AssetRegistry::default();
        for pack in ["yard-props", "verkkoaita-fence"] {
            let dir = format!("{}/../godot/tests/mods/{pack}/assets", env!("CARGO_MANIFEST_DIR"));
            for folder in std::fs::read_dir(dir).unwrap() {
                let text = std::fs::read_to_string(folder.unwrap().path().join("asset.toml")).unwrap();
                registry.register(pack, text.parse().unwrap(), "yard".into());
            }
        }
        let pieces = fence_catalogue(&registry);
        let codes: Vec<u32> = pieces.iter().map(|p| p.code).collect();
        assert_eq!(codes, [0, 1, 2, 3, 4, 5, 6, 16, 17, 18, 19]);
        let grill = &pieces[7];
        assert!(grill.asset.ends_with("grillikatos"));
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert_eq!(grill.starts.len(), 3);
        assert!(near(grill.starts[1], 5.48) && near(grill.starts[2], 10.96), "{:?}", grill.starts);
        assert!(near(grill.end, 1_402.96), "{}", grill.end);
        assert!(pieces[..7].iter().all(|p| p.end == FENCE_DRAW_DISTANCE_M));
        assert!(pieces[7..].iter().all(|p| p.end <= LOT_LAYER_DRAW_DISTANCE_M));
        assert!(near(LOT_LAYER_DRAW_DISTANCE_M, 1_870.61));
        let cut: Vec<bool> = pieces[7..].iter().map(|p| p.cutout.is_some()).collect();
        assert_eq!(cut, [false, false, false, true]);
        assert_eq!(pieces[10].variants, ["green_pad", "blue_pad"]);
    }

    /// Bar P13x-6, the yard props' draw counts: 100 houses on a 10 by 10 grid (25 by 40 m),
    /// 125 props (every fourth house two, the kinds and colours in turn) seen from above the
    /// grid's middle at 40, 150, 700 and 1,500 m, every batch taken as in view (the worst case):
    /// the batches whose range holds the camera's distance drawn (draw calls: their surfaces),
    /// each submitting its every instance's triangles, each instance rasterizing its own tier's.
    /// Recorded, with the bound that the far view draws no more than the near.
    #[test]
    fn a_hundred_yards_draw_counts() {
        // the models' facts: greatest extent, triangles a tier, surfaces
        const PROPS: [(f32, &[u64], u64); 4] = [
            (3.0, &[642, 184, 160], 1),
            (3.0, &[308, 196, 148], 1),
            (2.6, &[524, 180], 1),
            (3.72, &[620, 188], 2),
        ];
        let mut layer = ParkedLayer::lot_fences();
        for (k, (size, tris, _)) in PROPS.iter().enumerate() {
            let starts = yard_tier_starts(*size, tris.len(), &[]);
            for variant in 0..2 {
                for tier in 0..tris.len() as u32 {
                    let end = starts.get(tier as usize + 1).copied().unwrap_or(yard_prop_end(*size, None));
                    let half = size / 2.0;
                    let bounds = Aabb { position: [-half, 0.0, -half], size: [*size, *size, *size] };
                    let code = 16 + k as u32;
                    layer.register(fence_bucket(code, variant, tier), code * 16 + variant * 4 + tier, bounds,
                        [starts[tier as usize], end], fence_cells(tier, tris.len() as u32));
                }
            }
        }
        let mut chunks: std::collections::BTreeMap<(i32, i32), Vec<f32>> = Default::default();
        let mut n = 0usize;
        for j in 0..10 {
            for i in 0..10 {
                let (x, z) = (-125.0 + 25.0 * i as f32, -200.0 + 40.0 * j as f32);
                let key = ((x / 512.0).floor() as i32, (z / 512.0).floor() as i32);
                for p in 0..1 + usize::from((i + j) % 4 == 0) {
                    let code = 16.0 + (n % 4) as f32;
                    let variant = ((n / 4) % 2) as f32;
                    chunks.entry(key).or_default().extend_from_slice(&[
                        1.0, 0.0, 0.0, x + 6.0 * p as f32, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, z + 12.0, code, variant, 0.0, 0.0,
                    ]);
                    n += 1;
                }
            }
        }
        assert_eq!(n, 125);
        let mut backend = Recorder::new();
        let mut groups = FenceGroups::default();
        for (&key, rows) in &chunks {
            groups.split(rows, |bucket| layer.has_mesh(bucket));
            assert!(layer.install(&mut backend, key, groups.buckets()));
        }
        let mut seen = Vec::new();
        for height in [40.0f32, 150.0, 700.0, 1_500.0] {
            let eye = [0.0, height, 0.0];
            let (mut calls, mut batches, mut submitted, mut drawn, mut instances) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for (_, instance) in backend.visible(Scenario::Main) {
                let multimesh = &backend.multimeshes[&instance.base];
                let mesh = multimesh.mesh.unwrap();
                let (k, tier) = ((mesh / 16 - 16) as usize, (mesh % 4) as usize);
                let c = multimesh.aabb.center();
                let d = ((c[0] - eye[0]).powi(2) + (c[1] - eye[1]).powi(2) + (c[2] - eye[2]).powi(2)).sqrt();
                if d < instance.range[0] || d >= instance.range[1] {
                    continue;
                }
                let (size, tris, surfaces) = PROPS[k];
                let count = multimesh.visible_count.unwrap_or(multimesh.capacity) as usize;
                calls += surfaces;
                batches += 1;
                submitted += count as u64 * tris[tier];
                let starts = yard_tier_starts(size, tris.len(), &[]);
                let end = starts.get(tier + 1).copied().unwrap_or(yard_prop_end(size, None));
                for pose in multimesh.rows[..count * 16].as_chunks::<16>().0 {
                    let e = ((pose[3] - eye[0]).powi(2) + (pose[7] - eye[1]).powi(2) + (pose[11] - eye[2]).powi(2)).sqrt();
                    if e >= starts[tier] && e < end {
                        drawn += tris[tier];
                        instances += 1;
                    }
                }
            }
            eprintln!(
                "P13X budget: camera {height} m above the middle: batches {batches}, draw calls {calls}, \
                 instances drawn {instances}, triangles submitted {submitted}, rasterized {drawn}"
            );
            seen.push((calls, submitted, drawn, instances));
        }
        // every prop drawn once from 40 to 700 m (all within its far cut); from 1,500 m only the
        // trampolines (their far cut 1,740 m; the others' 1,216 to 1,403 m), a quarter
        assert_eq!((seen[0].3, seen[1].3, seen[2].3), (125, 125, 125), "{seen:?}");
        assert!(seen[3].3 > 0 && seen[3].3 <= 32, "{seen:?}");
        assert!(seen[3].1 <= seen[0].1 && seen[3].2 <= seen[0].2, "{seen:?}");
    }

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

    /// `PARCEL-92`'s census: 100 mixed plots on a 10 by 10 grid (80 by 60 m): 40 shops (the frozen
    /// pack's four in turn, the grocery in the `grocery` set) with the lot props their plans
    /// give, 40 houses with one yard prop or two, 10 fenced factories and 10 row houses with their
    /// yard lamps (`PARCEL-94`),
    /// seen from above the grid's middle at 40, 150, 700 and 1,500 m, every batch taken as in
    /// view: the MultiMeshes and draw calls whose range holds the camera, the triangles
    /// submitted and rasterized, and the layer's slots, all resident at every distance. The bar:
    /// at most 6,000 of the layer's slots. Then its lamps in the street lamps' book (`PARCEL-94`),
    /// each row of plots on a main street lit on both sides every 30 m (closer than any street's
    /// lamps stand): no lamp cell holds more than its 16 heads.
    #[test]
    fn a_hundred_mixed_plots_draw_counts() {
        use crate::assets::AssetRegistry;
        use crate::nodes::sim::core::lot_fences::{YARD_PIECE_BASE, YardPlot, yard_rows};
        use crate::simulation::parcels::place::Plot;
        use crate::simulation::parcels::plot::lot_props::{LotPlan, LotWants, lot_yard};
        use crate::simulation::parcels::plot::yard_props::YardPlan;
        use crate::simulation::parcels::types::BlockInput;
        let mut registry = AssetRegistry::default();
        for (pack, manifest, dir) in crate::nodes::sim::core::street_scene::town_entries_with_kiosk().unwrap() {
            registry.register(&pack, manifest, dir);
        }
        for pack in ["yard-props", "lot-props", "verkkoaita-fence"] {
            let dir = format!("{}/../godot/tests/mods/{pack}/assets", env!("CARGO_MANIFEST_DIR"));
            for folder in std::fs::read_dir(dir).unwrap() {
                let text = std::fs::read_to_string(folder.unwrap().path().join("asset.toml")).unwrap();
                registry.register(pack, text.parse().unwrap(), "lot".into());
            }
        }
        crate::simulation::parcels::plot::lot_props::tests::with_yard_lamps(&mut registry);
        let pieces = fence_catalogue(&registry);
        let mut layer = ParkedLayer::lot_fences();
        register_catalogue(&mut layer, &registry, &pieces);
        const SHOPS: [&str; 4] = ["kiosk_1", "barber_1", "pharmacy_1", "grocery_store_1"];
        const FACTORIES: [&str; 2] = ["machinery_factory_1", "food_processing_factory_1"];
        // a building's lot props on its generated plot from `at`, their rows appended; their count
        let lot = |name: &str, [x, z]: [f32; 2], chunk: (i32, i32), rows: &mut Vec<f32>| {
            let entry = registry.get(&format!("kuopio-test:building.{name}")).unwrap();
            let Some(Ok(plots)) = &entry.plots else { panic!("{name}") };
            let need = plots.need();
            let polygon = [[0, 0], [need.width + 4_000, 0], [need.width + 4_000, need.depth + 4_000], [0, need.depth + 4_000]];
            let origin = [(x * 1000.0) as i64, (z * 1000.0) as i64];
            let plot = Plot { origin, polygon: &polygon, front: &[true, false, false, false] };
            let on = plots.plot_on(&plot, &BlockInput::default(), 7, 1, &mut Default::default()).unwrap();
            let own = if name.ends_with("grocery_store_1") { "grocery" } else { "" };
            let set = plots.recipe().lot_set();
            let wants = LotWants { rows: [registry.lot_uses(set), registry.lot_uses(own)], level: 1 };
            let world = polygon.map(|p| [p[0] + origin[0], p[1] + origin[1]]);
            let mut plan = LotPlan::default();
            let frame = lot_yard(&world, &on.placed.saved, plots, on.choice, wants, |_| Some(0), &mut Default::default(), &mut plan).unwrap();
            let lot = plan.props.iter().flatten().map(|p| p.1).collect();
            let yard = YardPlot { generation: 0, plan: YardPlan::default(), lot, frame, chunk, bounds: [0.0; 4] };
            yard_rows(&yard, |_| 0.0, rows);
            plan.count
        };
        let mut chunks: std::collections::BTreeMap<(i32, i32), Vec<f32>> = Default::default();
        let (mut shops, mut houses, mut props) = (0usize, 0usize, [0usize; 2]);
        let mut yard_lamps = [0usize; 2];
        for n in 0..100 {
            let (x, z) = (-400.0 + 80.0 * (n % 10) as f32, -300.0 + 60.0 * (n / 10) as f32);
            let key = (((x + 37.5) / 512.0).floor() as i32, ((z + 26.25) / 512.0).floor() as i32);
            let rows = chunks.entry(key).or_default();
            // the kinds mixed over the grid: of ten plots four shops, four houses, a factory, a row
            match (n * 3 + n / 10) % 10 {
                0..4 => {
                    let name = format!("commercial.{}", SHOPS[shops % 4]);
                    shops += 1;
                    props[0] += lot(&name, [x, z], key, rows);
                }
                4..8 => {
                    for p in 0..1 + usize::from(houses % 4 == 0) {
                        let code = YARD_PIECE_BASE + (props[1] % 4) as f32;
                        let variant = ((props[1] / 4) % 2) as f32;
                        rows.extend_from_slice(&[
                            1.0, 0.0, 0.0, x + 8.0 + 6.0 * p as f32, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, z + 30.0, code, variant, 0.0, 0.0,
                        ]);
                        props[1] += 1;
                    }
                    houses += 1;
                }
                8 => {
                    factory(x, z, rows);
                    yard_lamps[0] += lot(&format!("industrial.{}", FACTORIES[n / 10 % 2]), [x, z], key, rows);
                }
                _ => yard_lamps[1] += lot("residential.rowhouse_1", [x, z], key, rows),
            }
        }
        assert_eq!((shops, houses), (40, 40));
        assert!(yard_lamps[0] >= 10 && yard_lamps[1] == 10, "{yard_lamps:?}");
        let mut backend = Recorder::new();
        let mut groups = FenceGroups::default();
        for (&key, rows) in &chunks {
            groups.split(rows, |bucket| layer.has_mesh(bucket));
            assert!(layer.install(&mut backend, key, groups.buckets()));
        }
        let slots = layer.pool().live();
        let by_code = |code: u32| pieces.iter().find(|p| p.code == code).unwrap();
        let lot_prop = |asset: &str| asset.starts_with("lot-props:") || asset.starts_with("lamps:");
        let of_lot = (backend.visible(Scenario::Main))
            .filter(|(_, instance)| {
                let bucket = backend.multimeshes[&instance.base].mesh.unwrap();
                lot_prop(&by_code(bucket / FENCE_TIERS / FENCE_VARIANTS).asset)
            })
            .count();
        eprintln!(
            "PARCEL-92 census: 100 plots, {} lot props on 40 shops, {} yard props on 40 houses, \
             10 fences; {yard_lamps:?} yard lamps on 10 factories and 10 row houses; layer slots {slots} of {SLOT_LIMIT}, the lot props' {of_lot}",
            props[0], props[1]
        );
        for height in [40.0f32, 150.0, 700.0, 1_500.0] {
            // [the lot props', all]: MultiMeshes, draw calls, triangles submitted, rasterized
            let mut seen = [[0u64; 4]; 2];
            for (_, instance) in backend.visible(Scenario::Main) {
                let multimesh = &backend.multimeshes[&instance.base];
                let bucket = multimesh.mesh.unwrap();
                let (tier, piece) = ((bucket % FENCE_TIERS) as usize, by_code(bucket / FENCE_TIERS / FENCE_VARIANTS));
                let c = multimesh.aabb.center();
                let d = (c[0].powi(2) + (c[1] - height).powi(2) + c[2].powi(2)).sqrt();
                if d < instance.range[0] || d >= instance.range[1] {
                    continue;
                }
                let (tris, surfaces) = model_facts(&piece.asset);
                let count = multimesh.visible_count.unwrap_or(multimesh.capacity) as usize;
                let end = piece.starts.get(tier + 1).copied().unwrap_or(piece.end);
                let drawn = (multimesh.rows[..count * 16].as_chunks::<16>().0.iter())
                    .filter(|pose| {
                        let e = (pose[3].powi(2) + (pose[7] - height).powi(2) + pose[11].powi(2)).sqrt();
                        e >= piece.starts[tier] && e < end
                    })
                    .count() as u64;
                let lot = lot_prop(&piece.asset);
                for row in &mut seen[usize::from(!lot)..] {
                    for (sum, v) in row.iter_mut().zip([1, surfaces, count as u64 * tris[tier], drawn * tris[tier]]) {
                        *sum += v;
                    }
                }
            }
            eprintln!(
                "PARCEL-92 census: camera {height} m: MultiMeshes, draw calls, triangles submitted, rasterized: lot props {:?}, all {:?}",
                seen[0], seen[1]
            );
            assert!(seen[0][0] <= seen[1][0]);
        }
        assert!(props[0] >= 40 && slots <= 6_000, "{slots} slots");
        let mut book = crate::nodes::sim::render::street_lights::LampBook::default();
        let lamps: Vec<_> = pieces.iter().filter_map(|p| Some((p.code, p.lamp?))).collect();
        assert_eq!(lamps.len(), 5);
        let mut lights = Vec::new();
        for n in 0..10 * 28 {
            let (x, z) = (-420.0 + 30.0 * (n % 28) as f32, -300.0 + 60.0 * (n / 28) as f32);
            // the arms (+X) over the street, 10.5 m between the poles' lines
            lights.push([x, 0.0, z - 1.5, std::f32::consts::FRAC_PI_2, 2.0]);
            lights.push([x, 0.0, z - 12.0, -std::f32::consts::FRAC_PI_2, 2.0]);
        }
        book.set_world_lights(&lights);
        let mut cells = vec![0u8; 128 * 128 * 16 * 16];
        book.recentre_grid([0, 0], &mut cells);
        let street = book.fullest_cell();
        book.set_lot_lamps(&lamps, [1.0; 4], &mut []);
        for (&key, rows) in &chunks {
            book.set_lot_rows(key, rows, &mut []);
        }
        book.recentre_grid([0, 0], &mut cells);
        let all = book.fullest_cell();
        eprintln!(
            "PARCEL-94 census: {} lot heads beside {} street lamps; the fullest cell and the heads \
             left out: streets alone {street:?}, with the lots {all:?}",
            book.lot_heads().len(),
            lights.len()
        );
        assert!(book.lot_heads().len() >= 40 && all.0 > street.0 && all.1 == 0, "{all:?}");
    }

    /// `PARCEL-98`'s count against the layer's slots: every row of the design's churchyard (78 rows,
    /// three models) takes a slot a model and tier, 12; its large cemetery (420 rows) is split by
    /// cell, at most 48 across a corner of the far cells. The original census used 14,670
    /// (`PARCEL-96`, 30k with the shops); 25 churchyards and four large cemeteries at their worst
    /// still leave it whole.
    #[test]
    fn grave_rows_fit_the_lot_layers_slots() {
        use crate::assets::asset::{GraveBed, GraveLines, grave_row::tests::row_toml, plan_grave_rows};
        use crate::assets::registry::GravePlan;
        use crate::nodes::sim::core::lot_fences::{GRAVE_PIECE_BASE, grave_rows};
        let mut registry = crate::assets::AssetRegistry::default();
        for n in 1..=3 {
            registry.register("graves", row_toml(n).parse().unwrap(), "graves".into());
        }
        let pieces = fence_catalogue(&registry);
        let codes: Vec<u32> = pieces.iter().map(|p| p.code).collect();
        assert_eq!(codes, [0, 1, 2].map(|k| GRAVE_PIECE_BASE as u32 + k));
        // tiers by the row's 5.83 m as a yard prop's: 10.65, 21.30 and 42.60 m, its end the layer's
        assert_eq!(pieces[0].starts, yard_tier_starts(5.83, 4, &[]));
        assert_eq!(pieces[0].end, LOT_LAYER_DRAW_DISTANCE_M);
        let kinds: Vec<_> = (registry.grave_row_ids())
            .map(|id| Some(registry.get(id).unwrap().manifest.prop_grave_row().unwrap().kind()))
            .collect();
        let slots = |size: [f32; 2], at: [f32; 2]| {
            let bed = GraveBed {
                min: [-size[0] / 2.0, -size[1] / 2.0],
                max: [size[0] / 2.0, size[1] / 2.0],
                lines: GraveLines::X,
                rows: (1..=3).map(|n| format!("prop.grave.hautarivi_{n}")).collect(),
                service_way_m: 3.0,
            };
            let rows = plan_grave_rows(&[bed], &kinds, [0.0, 200.0]);
            let props = (0..3).map(|k| Some((k, 6.0))).collect();
            let count = rows.len();
            let mut out = Vec::new();
            grave_rows(&GravePlan { rows, props, ..Default::default() }, [at, [1.0, 0.0], [0.0, 1.0]], count, |_| 0.0, &mut out);
            let mut layer = ParkedLayer::lot_fences();
            register_catalogue(&mut layer, &registry, &pieces);
            let mut groups = FenceGroups::default();
            groups.split(&out, |bucket| layer.has_mesh(bucket));
            assert!(layer.install(&mut Recorder::new(), (0, 0), groups.buckets()));
            (count, layer.pool().live())
        };
        let churchyard = slots([39.0, 41.5], [256.0, 256.0]);
        let inside = slots([87.0, 96.0], [192.0, 192.0]);
        let corner = slots([87.0, 96.0], [256.0, 256.0]);
        eprintln!("PARCEL-98 slots: (rows, slots) churchyard {churchyard:?}, cemetery in one cell {inside:?}, on a corner {corner:?}");
        assert_eq!((churchyard, inside.0), ((78, 12), 420));
        assert!(inside.1 <= corner.1 && corner.1 <= 48, "{inside:?} {corner:?}");
        assert!(14_670 + 25 * churchyard.1 + 4 * corner.1 <= SLOT_LIMIT);
    }

    // The fence test pack's triangles a tier, by piece code (its model facts), and draw calls
    // an instance batch (surfaces: the post one, every other piece its frame and its chain link).
    const TRIANGLES: [[u64; 4]; 7] = [
        [118, 62, 28, 12],
        [40, 24, 24, 20],
        [40, 24, 24, 20],
        [148, 112, 76, 48],
        [148, 112, 76, 48],
        [180, 120, 76, 48],
        [180, 120, 76, 48],
    ];
    const SURFACES: [u64; 7] = [1, 2, 2, 2, 2, 2, 2];

    // One factory's fence about as round P13v counts one (there 105 bays and halves, 107 posts,
    // 2 leaves), as rows: a 75 by 52.5 m plot's ring of 102 bays (the last four half bays), a
    // post at every joint, two leaves (codes 3 and 5) on the street side, from `(x, z)`.
    fn factory(x: f32, z: f32, rows: &mut Vec<f32>) {
        let corners = [[0.0, 0.0], [75.0, 0.0], [75.0, 52.5], [0.0, 52.5]];
        let mut joints = Vec::new();
        for side in 0..4 {
            let (a, b): ([f32; 2], [f32; 2]) = (corners[side], corners[(side + 1) % 4]);
            let n = ((b[0] - a[0]).abs() + (b[1] - a[1]).abs()) / 2.5;
            for k in 0..n as usize {
                let t = k as f32 / n;
                joints.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            }
        }
        let n = joints.len();
        for (i, p) in joints.iter().enumerate() {
            rows.extend_from_slice(&[
                1.0, 0.0, 0.0, x + p[0], 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, z + p[1], 0.0, 0.0, 0.0, 0.0,
            ]);
            let q = joints[(i + 1) % n];
            let mid = [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5];
            let piece = if i + 4 >= n { 2.0 } else { 1.0 };
            rows.extend_from_slice(&[
                1.0, 0.0, 0.0, x + mid[0], 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, z + mid[1], piece, 0.0, 0.0, 0.0,
            ]);
        }
        for (piece, along) in [(3.0, 20.0), (5.0, 50.0)] {
            rows.extend_from_slice(&[
                1.0, 0.0, 0.0, x + along, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, z, piece, 0.0, 0.0, 0.0,
            ]);
        }
    }

    /// Bar P13w-3: the budget of 100 fenced factories (10,200 bays and half bays, 10,200 posts,
    /// 200 leaves on a 10 by 10 grid of plots, 800 by 575 m) seen from above the grid's middle at
    /// 40 m and 150 m and from the whole-town view at 700 m, every batch taken as in view (the
    /// frustum ignored: the worst case), through the layer itself: the batches whose range holds
    /// the camera's distance are drawn (draw calls: their surfaces), each submits its every
    /// instance's triangles (the vertex work), and each instance rasterizes its own tier's.
    #[test]
    fn a_hundred_fenced_factories_hold_the_budget() {
        let mut layer = ParkedLayer::lot_fences();
        for piece in 0..7u32 {
            let member = if piece == 0 { 0.066 } else { 0.0424 };
            let starts = fence_tier_starts(member, 4);
            for tier in 0..FENCE_TIERS {
                let end = starts.get(tier as usize + 1).copied().unwrap_or(FENCE_DRAW_DISTANCE_M);
                let bounds = if piece == 0 {
                    Aabb { position: [-0.033, 0.0, -0.033], size: [0.066, 2.06, 0.066] }
                } else {
                    PIECE_BOUNDS
                };
                layer.register(fence_bucket(piece, 0, tier), piece * 4 + tier, bounds, [starts[tier as usize], end], fence_cells(tier, 4));
            }
        }
        let mut chunks: std::collections::BTreeMap<(i32, i32), Vec<f32>> = Default::default();
        for j in 0..10 {
            for i in 0..10 {
                let (x, z) = (-400.0 + 80.0 * i as f32, -287.5 + 57.5 * j as f32);
                let key = (((x + 37.5) / 512.0).floor() as i32, ((z + 26.25) / 512.0).floor() as i32);
                factory(x, z, chunks.entry(key).or_default());
            }
        }
        let instances: usize = chunks.values().map(|r| r.len() / 16).sum();
        assert_eq!(instances, 100 * (2 * 102 + 2));
        let mut backend = Recorder::new();
        let mut groups = FenceGroups::default();
        for (&key, rows) in &chunks {
            groups.split(rows, |bucket| layer.has_mesh(bucket));
            assert!(layer.install(&mut backend, key, groups.buckets()));
        }
        let mut seen = Vec::new();
        for height in [40.0f32, 150.0, 700.0] {
            let eye = [0.0, height, 0.0];
            let (mut calls, mut submitted, mut drawn) = (0u64, 0u64, 0u64);
            for (_, instance) in backend.visible(Scenario::Main) {
                let multimesh = &backend.multimeshes[&instance.base];
                let mesh = multimesh.mesh.unwrap();
                let (piece, tier) = ((mesh / 4) as usize, (mesh % 4) as usize);
                let c = multimesh.aabb.center();
                let d = ((c[0] - eye[0]).powi(2) + (c[1] - eye[1]).powi(2) + (c[2] - eye[2]).powi(2)).sqrt();
                if d < instance.range[0] || d >= instance.range[1] {
                    continue;
                }
                let count = multimesh.visible_count.unwrap_or(multimesh.capacity) as usize;
                calls += SURFACES[piece];
                submitted += count as u64 * TRIANGLES[piece][tier];
                // the material's band: the instance's own distance
                let starts = fence_tier_starts(if piece == 0 { 0.066 } else { 0.0424 }, 4);
                let end = starts.get(tier + 1).copied().unwrap_or(FENCE_DRAW_DISTANCE_M);
                for pose in multimesh.rows[..count * 16].as_chunks::<16>().0 {
                    let e = ((pose[3] - eye[0]).powi(2) + (pose[7] - eye[1]).powi(2) + (pose[11] - eye[2]).powi(2)).sqrt();
                    if e >= starts[tier] && e < end {
                        drawn += TRIANGLES[piece][tier];
                    }
                }
            }
            eprintln!(
                "P13W budget: camera {height} m above the middle: draw calls {calls}, triangles submitted {submitted}, rasterized {drawn}"
            );
            seen.push((calls, submitted, drawn));
        }
        // the budget held (a pass: the main view; a shadow cascade the batches it reaches): at
        // 40 m at most 160 draw calls, 0.6 M triangles submitted and 0.4 M rasterized; at 150 m
        // 140 calls and 0.4 M submitted; the whole-town view draws nothing (past 500 m)
        assert!(seen[0].0 <= 160 && seen[0].1 <= 600_000 && seen[0].2 <= 400_000, "{seen:?}");
        assert!(seen[1].0 <= 140 && seen[1].1 <= 400_000, "{seen:?}");
        assert_eq!(seen[2], (0, 0, 0), "{seen:?}");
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
