// SPDX-License-Identifier: GPL-3.0-or-later

//! What grows on each biome (`VEG-03`): the generator's acceptance rates, species mix and stem
//! size for a candidate, from its biome and whether it stands in a forest.
//!
//! Whether a candidate stands in a forest is the world's [`LandCover`]: the stand field on a
//! world without surveyed biomes, the map's classes on one with them. Inside a forest the class
//! sets the rates and the mix; outside one the open-country rates hold, except on open mire,
//! which is open whatever decides. [`Biome::MesicForest`] and [`Biome::Meadow`] keep the
//! generic profile, the generator's rates before biomes with the renderer choosing between
//! pine and spruce, birch and aspen, so a world of only those two (every blank world) grows
//! the same plants it did; on a surveyed world mesic forest keeps the generic rates but names
//! a conifer-led mix. Every other class names its trees through a pinned mesh variant.
//!
//! The shares follow the Finnish site types: spruce on moist and rich mineral soil and in
//! korpi, pine on dry heath, eskers, bedrock and räme, birch on shores and regrowth, aspen
//! among the broadleaves of groves; poorer and wetter sites grow sparser and shorter stands.

use super::{
    CANOPY_OPEN_ACCEPT, CANOPY_STAND_ACCEPT, ROCK_ACCEPT, UNDERSTORY_OPEN_ACCEPT,
    UNDERSTORY_STAND_ACCEPT, VegetationGenerator,
};
use crate::simulation::biome::{Biome, BiomeSample, LandCover};

/// Which modelled trees a canopy candidate draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum CanopyMix {
    /// Conifer or broadleaf at even odds, the renderer choosing the tree within the species.
    Generic,
    /// Named trees: `conifer` the conifer share, `spruce` the spruce share of the conifers (the
    /// rest pine), `alder` the grey alder share of the broadleaves, `rowan` the rowan share of the
    /// broadleaves that are not alder and `aspen` the aspen share of those that are neither (the
    /// rest birch).
    Named {
        /// Share of the stems that are conifers.
        conifer: f32,
        /// Share of the conifers that are spruce.
        spruce: f32,
        /// Share of the broadleaves, alder and rowan aside, that are aspen.
        aspen: f32,
        /// Share of the broadleaves that are grey alder. Drawn on its own, so every stem that is
        /// not alder is the tree it is at a share of zero.
        alder: f32,
        /// Mean share of the broadleaves, alder aside, that are rowan, drawn in the same way. It
        /// gathers in small groups (`rowan_group`).
        rowan: f32,
    },
}

// The rowan share of the broadleaves, alder aside, where a stand meets a meadow.
const ROWAN_EDGE_SHARE: f32 = 0.55;

impl CanopyMix {
    /// A mean mix as one stand of it draws it, by `lead` in 0 to 1: spruce-led low, birch-led high,
    /// with the pine between them. Over all leads the shares keep near the mean.
    pub(crate) fn in_stand(self, lead: f32) -> Self {
        let CanopyMix::Named {
            conifer,
            spruce,
            aspen,
            alder,
            rowan,
        } = self
        else {
            return self;
        };
        // Value noise gathers around its middle; this spreads it over the stands.
        let t = ((lead - 0.5) * 2.6).clamp(-1.0, 1.0);
        CanopyMix::Named {
            conifer: (conifer - 0.30 * t - 0.05 * t.abs()).clamp(0.0, 1.0),
            spruce: (spruce - 0.38 * t).clamp(0.0, 1.0),
            aspen,
            alder,
            rowan,
        }
    }

    /// A stand's mix with its rowans rising toward a meadow, over the map's one-sample ramp; a
    /// mix without rowan has none at its edge either. Which stems stand does not change.
    pub(crate) fn toward_meadow(self, site: impl FnOnce() -> BiomeSample) -> Self {
        let CanopyMix::Named {
            conifer,
            spruce,
            aspen,
            alder,
            rowan,
        } = self
        else {
            return self;
        };
        if rowan <= 0.0 {
            return self;
        }
        let site = site();
        let meadow = if site.primary == Biome::Meadow {
            1.0 - site.blend
        } else if site.secondary == Biome::Meadow {
            site.blend
        } else {
            0.0
        };
        CanopyMix::Named {
            conifer,
            spruce,
            aspen,
            alder,
            rowan: rowan.max(ROWAN_EDGE_SHARE * (2.0 * meadow).min(1.0)),
        }
    }
}

/// The generator's rates, mix and size for one candidate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StandProfile {
    /// Acceptance of a canopy candidate.
    pub(crate) canopy: f32,
    /// Acceptance of an understory shrub candidate.
    pub(crate) understory: f32,
    /// Acceptance of a rock candidate (one understory candidate in eight).
    pub(crate) rock: f32,
    /// Factor on the candidate's scale: below 1 a stunted or young stand.
    pub(crate) height: f32,
    /// Which trees the canopy draws.
    pub(crate) mix: CanopyMix,
}

impl StandProfile {
    /// The young growth of a clump beside a road through a meadow, `clump` 0 to 1: birch and grey
    /// alder with a little spruce and rowan, two to seven metres tall.
    pub(crate) fn roadside_growth(self, clump: f32) -> Self {
        named(
            self.canopy + 0.55 * clump,
            self.understory + 0.45 * clump,
            self.rock,
            0.22 + 0.20 * clump,
            [0.12, 0.80, 0.05, 0.35, 0.12],
        )
    }

    /// Young birch, grey alder, rowan and shrubs among rejected meadow candidates. The native
    /// bilinear stencil stays inside the brush's one-sample invalidation rim.
    pub(crate) fn meadow_fringe(self, site: BiomeSample) -> Self {
        let forest = if site.primary == Biome::Meadow {
            site.secondary
        } else if site.secondary == Biome::Meadow {
            site.primary
        } else {
            return self;
        };
        if !forest.surveyed_forest() || forest == Biome::Lakeshore {
            return self;
        }
        let edge = if forest == site.primary {
            1.0 - site.blend
        } else {
            site.blend
        };
        named(
            self.canopy + 0.30 * edge,
            self.understory + 0.54 * edge,
            self.rock,
            0.26 + 0.32 * edge,
            [0.12, 0.30, 0.10, 0.25, 0.25],
        )
    }
}

// A named stand's profile.
const fn named(
    canopy: f32,
    understory: f32,
    rock: f32,
    height: f32,
    [conifer, spruce, aspen, alder, rowan]: [f32; 5],
) -> StandProfile {
    StandProfile {
        canopy,
        understory,
        rock,
        height,
        mix: CanopyMix::Named {
            conifer,
            spruce,
            aspen,
            alder,
            rowan,
        },
    }
}

impl Biome {
    /// Whether the class is forest on a world whose land cover is [`LandCover::Surveyed`]:
    /// everything but fields and meadows, open mire, beaches and water. A clearcut is young forest.
    pub(crate) fn surveyed_forest(self) -> bool {
        !matches!(
            self,
            Biome::Meadow
                | Biome::Lawn
                | Biome::KeptLawn
                | Biome::OpenMire
                | Biome::Beach
                | Biome::Water
        )
    }
}

/// Whether a candidate at `biome` stands in a forest: the stand field's verdict `in_stand` or
/// the map's, by the world's land cover.
pub(crate) fn forested(land_cover: LandCover, biome: Biome, in_stand: bool) -> bool {
    if matches!(biome, Biome::Lawn | Biome::KeptLawn | Biome::Beach) {
        return false;
    }
    match land_cover {
        LandCover::StandField => in_stand,
        LandCover::Surveyed => biome.surveyed_forest(),
    }
}

impl VegetationGenerator {
    /// The rates, mix and size of a candidate on `biome`, in a forest or not, on a world of
    /// `land_cover`. `O(1)`.
    pub(crate) fn stand_profile(
        &self,
        biome: Biome,
        land_cover: LandCover,
        forested: bool,
    ) -> StandProfile {
        let generic = |forest: bool| StandProfile {
            canopy: self.canopy_accept(forest),
            understory: self.understory_accept(forest),
            rock: self.rock_accept(),
            height: 1.0,
            mix: CanopyMix::Generic,
        };
        if !self.config.enabled {
            return generic(false);
        }
        // Open bog and fen: a few stunted pines over dwarf shrubs, no boulders on the peat.
        if biome == Biome::OpenMire {
            return named(0.03, 0.20, 0.0, 0.40, [1.0, 0.0, 0.0, 0.0, 0.0]);
        }
        // Bare sand: what stands on a beach the player planted.
        if biome == Biome::Beach {
            return named(0.0, 0.0, 0.0, 1.0, [1.0, 0.0, 0.0, 0.0, 0.0]);
        }
        if !forested {
            return generic(false);
        }
        //       [conifer, spruce of conifers, aspen of the other broadleaves, alder of
        //       broadleaves, rowan of broadleaves but alder]
        match biome {
            // MT on a surveyed world: spruce-led with pine and birch (pine 30, spruce 45, birch
            // 21, aspen 3, alder 1, rowan 1), at the generic rates. Even odds of broadleaf drew a Kuopio forest as
            // a pale, rounded broadleaf canopy (`VEG-51`).
            Biome::MesicForest if land_cover == LandCover::Surveyed => StandProfile {
                mix: CanopyMix::Named {
                    conifer: 0.75,
                    spruce: 0.6,
                    aspen: 0.12,
                    alder: 0.03,
                    rowan: 0.03,
                },
                ..generic(true)
            },
            Biome::Lawn | Biome::KeptLawn | Biome::Beach => generic(false),
            Biome::MesicForest | Biome::Meadow | Biome::Water | Biome::OpenMire => generic(true),
            // Lehto: spruce, birch, aspen and grey alder (40 / 31 / 15 / 12) with a few rowans, no
            // pine; a dense shrub layer.
            Biome::HerbRichForest => named(
                CANOPY_STAND_ACCEPT,
                0.75,
                ROCK_ACCEPT,
                1.05,
                [0.40, 1.0, 1.0 / 3.0, 0.20, 0.04],
            ),
            // VT and CT: pine heath over lichen and heather (pine 92, spruce 3, birch 5). As many
            // stems as a mesic stand (the dry heath concept is a closed pine stand), as the pines'
            // narrow crowns cover little: at 0.66 the rock heath look read as bare ground from
            // above (`VEG-46`).
            Biome::DryHeathForest => named(
                CANOPY_STAND_ACCEPT,
                0.35,
                0.015,
                0.95,
                [0.95, 3.0 / 95.0, 0.0, 0.0, 0.0],
            ),
            // Thin soil over bedrock: sparser, lower pine, boulders, a rare rowan.
            Biome::RockyForest => named(0.55, 0.25, 0.080, 0.80, [0.90, 0.05, 0.10, 0.0, 0.10]),
            // Korpi: spruce and downy birch on wet peat, with a few grey alders.
            Biome::SpruceMire => named(0.70, 0.55, 0.002, 0.90, [0.75, 0.85, 0.05, 0.10, 0.0]),
            // Räme: sparse stunted pine (pine 92, spruce 2, birch 6).
            Biome::PineMire => named(0.42, 0.45, 0.0, 0.55, [0.94, 2.0 / 94.0, 0.0, 0.0, 0.0]),
            // Shores fringed with birch and grey alder, thinner stands.
            Biome::Lakeshore => named(0.55, 0.55, ROCK_ACCEPT, 0.95, [0.40, 0.40, 0.15, 0.45, 0.0]),
            // Sorted sand and gravel: pine with a little birch (pine 95, birch 5).
            Biome::Esker => named(
                CANOPY_STAND_ACCEPT,
                0.35,
                ROCK_ACCEPT,
                1.0,
                [0.95, 0.0, 0.0, 0.0, 0.0],
            ),
            // Young regrowth: few low saplings of birch, pine, grey alder and rowan in a dense shrub
            // layer.
            Biome::Clearcut => named(0.10, 0.85, ROCK_ACCEPT, 0.35, [0.50, 0.30, 0.20, 0.15, 0.15]),
        }
    }
}

const _: () = assert!(CANOPY_OPEN_ACCEPT < CANOPY_STAND_ACCEPT);
const _: () = assert!(UNDERSTORY_OPEN_ACCEPT < UNDERSTORY_STAND_ACCEPT);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn biome_meadow_fringe_tapers_and_leaves_shores_lawns_and_rocks_alone() {
        let open = VegetationGenerator::default().stand_profile(
            Biome::Meadow,
            LandCover::Surveyed,
            false,
        );
        let at = |secondary, blend| {
            open.meadow_fringe(BiomeSample {
                primary: Biome::Meadow,
                secondary,
                blend,
            })
        };
        for other in [Biome::Lawn, Biome::Water, Biome::Lakeshore, Biome::Meadow] {
            assert_eq!(at(other, 0.5), open);
        }
        let outer = at(Biome::MesicForest, 0.1);
        let inner = at(Biome::MesicForest, 0.5);
        assert!(open.canopy < outer.canopy && outer.canopy < inner.canopy);
        assert!(open.understory < outer.understory && outer.understory < inner.understory);
        assert!(outer.height < inner.height && inner.height < open.height);
        assert_eq!(inner.rock, open.rock);
    }

    #[test]
    fn mesic_and_meadow_keep_the_generic_rates() {
        let generator = VegetationGenerator::default();
        for biome in [Biome::MesicForest, Biome::Meadow] {
            for forest in [true, false] {
                let profile = generator.stand_profile(biome, LandCover::StandField, forest);
                assert_eq!(profile.mix, CanopyMix::Generic);
                assert_eq!(profile.height, 1.0);
                assert_eq!(profile.canopy, generator.canopy_accept(forest));
                assert_eq!(profile.understory, generator.understory_accept(forest));
                assert_eq!(profile.rock, generator.rock_accept());
            }
        }
    }

    #[test]
    fn wet_and_poor_sites_grow_sparser_and_lower_than_mesic() {
        let generator = VegetationGenerator::default();
        let mesic = generator.stand_profile(Biome::MesicForest, LandCover::StandField, true);
        for biome in [
            Biome::PineMire,
            Biome::RockyForest,
            Biome::OpenMire,
            Biome::Clearcut,
        ] {
            let profile = generator.stand_profile(biome, LandCover::Surveyed, true);
            assert!(
                profile.canopy < mesic.canopy && profile.height < mesic.height,
                "{biome:?}"
            );
        }
        // Open mire is open even where the stand field says forest.
        let open_mire = generator.stand_profile(Biome::OpenMire, LandCover::Surveyed, true);
        assert!(open_mire.canopy < CANOPY_OPEN_ACCEPT);
    }

    #[test]
    fn surveyed_worlds_read_forest_from_the_map() {
        assert!(forested(LandCover::Surveyed, Biome::MesicForest, false));
        assert!(!forested(LandCover::Surveyed, Biome::Meadow, true));
        assert!(forested(LandCover::Surveyed, Biome::Clearcut, false));
        assert!(forested(LandCover::StandField, Biome::Meadow, true));
        assert!(!forested(LandCover::StandField, Biome::MesicForest, false));
    }

    #[test]
    fn a_disabled_generator_stays_empty() {
        let mut generator = VegetationGenerator::default();
        generator.config.enabled = false;
        for biome in Biome::ALL {
            let profile = generator.stand_profile(biome, LandCover::Surveyed, true);
            assert_eq!(
                (profile.canopy, profile.understory, profile.rock),
                (0.0, 0.0, 0.0)
            );
        }
    }

    // Rowan is an accent of dry edges: it rises toward a meadow, and wet shores, mires and mixes
    // that name none have none anywhere.
    #[test]
    fn rowan_rises_toward_a_meadow_and_stays_off_wet_ground() {
        let generator = VegetationGenerator::default();
        let rowan = |mix| match mix {
            CanopyMix::Named { rowan, .. } => rowan,
            CanopyMix::Generic => 0.0,
        };
        let toward = |biome, secondary, blend| {
            let mix = generator.stand_profile(biome, LandCover::Surveyed, true).mix;
            let site = BiomeSample {
                primary: biome,
                secondary,
                blend,
            };
            (rowan(mix), rowan(mix.toward_meadow(|| site)))
        };
        for biome in [Biome::MesicForest, Biome::HerbRichForest, Biome::RockyForest, Biome::Clearcut] {
            let (inside, outer) = toward(biome, Biome::Meadow, 0.2);
            let (_, rim) = toward(biome, Biome::Meadow, 0.5);
            assert!(inside > 0.0 && inside <= outer && outer < rim, "{biome:?}");
            assert_eq!(rim, ROWAN_EDGE_SHARE);
            assert_eq!(toward(biome, Biome::Lakeshore, 0.5), (inside, inside));
        }
        for biome in [Biome::Lakeshore, Biome::SpruceMire, Biome::PineMire, Biome::OpenMire] {
            assert_eq!(toward(biome, Biome::Meadow, 0.5), (0.0, 0.0), "{biome:?}");
        }
    }

    // The concept round's art direction with the grey alder and the rowan taken out of its
    // broadleaves (pine / spruce / birch / aspen / grey alder / rowan, percent); spruce mire and
    // lakeshore keep their own mix.
    #[test]
    fn species_mixes_follow_the_ground_concepts() {
        let generator = VegetationGenerator::default();
        for (biome, expected) in [
            (Biome::DryHeathForest, [92.0, 3.0, 5.0, 0.0, 0.0, 0.0]),
            (Biome::Esker, [95.0, 0.0, 5.0, 0.0, 0.0, 0.0]),
            (Biome::PineMire, [92.0, 2.0, 6.0, 0.0, 0.0, 0.0]),
            (Biome::HerbRichForest, [0.0, 40.0, 30.72, 15.36, 12.0, 1.92]),
            (Biome::SpruceMire, [11.25, 63.75, 21.375, 1.125, 2.5, 0.0]),
            (Biome::Lakeshore, [24.0, 16.0, 28.05, 4.95, 27.0, 0.0]),
            (Biome::MesicForest, [30.0, 45.0, 20.6998, 2.8227, 0.75, 0.7275]),
        ] {
            let CanopyMix::Named {
                conifer,
                spruce,
                aspen,
                alder,
                rowan,
            } = generator.stand_profile(biome, LandCover::Surveyed, true).mix
            else {
                panic!("{biome:?} names its mix");
            };
            let shares = [
                conifer * (1.0 - spruce),
                conifer * spruce,
                (1.0 - conifer) * (1.0 - alder) * (1.0 - rowan) * (1.0 - aspen),
                (1.0 - conifer) * (1.0 - alder) * (1.0 - rowan) * aspen,
                (1.0 - conifer) * alder,
                (1.0 - conifer) * (1.0 - alder) * rowan,
            ];
            for (share, percent) in shares.iter().zip(expected) {
                assert!((share * 100.0 - percent).abs() < 1e-4, "{biome:?}: {shares:?}");
            }
        }
    }

    // A mesic stand is led by one tree (`VEG-61`), and the stands together keep the mean mix.
    #[test]
    fn mesic_stands_have_a_lead_and_keep_the_mean() {
        let generator = VegetationGenerator::default();
        let mean = generator
            .stand_profile(Biome::MesicForest, LandCover::Surveyed, true)
            .mix;
        let shares = |mix: CanopyMix| match mix {
            CanopyMix::Named {
                conifer, spruce, ..
            } => [conifer * spruce, conifer * (1.0 - spruce), 1.0 - conifer],
            CanopyMix::Generic => panic!("a surveyed mesic stand names its mix"),
        };
        let [spruce, _, broadleaf] = shares(mean.in_stand(0.0));
        assert!(
            spruce > 0.8 && broadleaf < 0.05,
            "spruce-led: {spruce} {broadleaf}"
        );
        let [spruce, _, broadleaf] = shares(mean.in_stand(1.0));
        assert!(
            broadleaf > 0.5 && spruce < 0.15,
            "birch-led: {spruce} {broadleaf}"
        );
        let mut total = [0.0; 3];
        for step in 0..=100 {
            let stand = shares(mean.in_stand(step as f32 / 100.0));
            total = std::array::from_fn(|k| total[k] + stand[k] / 101.0);
        }
        for (stands, mean) in total.iter().zip(shares(mean)) {
            assert!((stands - mean).abs() < 0.08, "{total:?}");
        }
        assert_eq!(CanopyMix::Generic.in_stand(0.9), CanopyMix::Generic);
    }
}
