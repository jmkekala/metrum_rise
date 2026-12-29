// SPDX-License-Identifier: GPL-3.0-or-later

//! A prop laid along a line (`PARCEL-13` round P13v, `docs/parcels.md` section 21.5): a fence's
//! bay, its post or a gate, as the manifest states it in `[prop.line]`, mirroring the model's
//! facts (`line` and `cutout`). Pieces of one `family` make one fence: a full bay, a half bay of
//! half its pitch, a post, and gates. A generated industrial plot's border is laid from the
//! family the registry offers ([`LineFamily`]). Read at registration and by `metrum-asset`'s
//! check; never in a tick.

use super::AssetManifest;
use crate::assets::ManifestError;
use serde::Deserialize;

/// What a piece of a line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineRole {
    /// A bay between two joints: its mesh and rail stop at the joints, `pitch_m` apart at
    /// scale 1; it may be scaled along X within `scale_x` and sheared vertically up to
    /// `shear_max`.
    Bay,
    /// A post: on every joint, corner and free end, plumb and unscaled.
    Post,
    /// A gate on an opening (`[prop.line.gate]`): never scaled or sheared.
    Gate,
}

/// Which way a gate's leaf parks along the fence from the opening's gate-side edge plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateHand {
    /// The leaf parks toward +X; the opening runs from x = 0 to x = -`opening_m`.
    Right,
    /// The leaf parks toward -X; the opening runs from x = 0 to x = +`opening_m`.
    Left,
}

/// A gate's opening and its parked leaf (the facts' `gate` block). The pivot stands on the
/// fence line on the opening's gate-side edge plane; the leaf parks on the model's -Z side.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineGate {
    /// The opening's width between its two edge planes, metres: the paving it closes.
    pub opening_m: f32,
    /// The side the leaf parks to.
    pub hand: GateHand,
    /// How far along the fence from the edge plane the parked leaf reaches, metres (the facts'
    /// `park_x` far end): the fence there must run straight and level.
    pub park_m: f32,
}

/// The chain-link tile of a cutout material (the facts' `cutout`), carried for the renderer's
/// far coverage; the game reads none of it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineCutout {
    /// The cutout albedo of the default variant, relative to the asset folder.
    pub file: String,
    /// The alpha below which a texel is cut.
    pub alpha_cutoff: f32,
    /// The share of the tile's texels kept.
    pub coverage: f32,
    /// Texels a metre along `[u, v]`.
    pub texels_per_m: [f32; 2],
    /// One mesh cell of the tile `[u, v]`, metres.
    pub cell_m: [f32; 2],
}

/// A prop's place in a line (`[prop.line]`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropLine {
    /// The family the piece belongs to: lowercase letters, digits and underscores.
    pub family: String,
    /// What the piece is.
    pub role: LineRole,
    /// A bay's joint-to-joint length at scale 1, metres; 0 for a post; a gate's opening plus one
    /// post diameter (its two posts' centres).
    #[serde(default)]
    pub pitch_m: f32,
    /// A bay's least and greatest scale along X; `[1, 1]` for a post or a gate.
    #[serde(default = "unscaled")]
    pub scale_x: [f32; 2],
    /// A bay's greatest vertical shear (rise over run); 0 for a post or a gate.
    #[serde(default)]
    pub shear_max: f32,
    /// The post's diameter, metres: a gate's posts stand one radius outside its edges.
    pub post_diameter_m: f32,
    /// The colour variants' ids, the default first; a row's variant code indexes it.
    pub variants: Vec<String>,
    /// A gate's opening and leaf; only on a gate.
    #[serde(default)]
    pub gate: Option<LineGate>,
    /// The cutout tile, when the model has one.
    #[serde(default)]
    pub cutout: Option<LineCutout>,
}

fn unscaled() -> [f32; 2] {
    [1.0, 1.0]
}

impl PropLine {
    /// Checks the piece alone; the family's checks are [`family_issues`]. O(variants²).
    pub(crate) fn validate(&self, asset_id: &str) -> Result<(), ManifestError> {
        let fail = |message: &str| {
            Err(ManifestError::Validation(format!(
                "asset_id '{asset_id}': [prop.line] {message}"
            )))
        };
        let name_ok = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        if !name_ok(&self.family) {
            return fail("family must be lowercase letters, digits and underscores");
        }
        if !(self.post_diameter_m.is_finite() && self.post_diameter_m > 0.0) {
            return fail("post_diameter_m must be above 0");
        }
        if self.variants.is_empty() || !self.variants.iter().all(|v| name_ok(v)) {
            return fail(
                "variants must list at least one id of lowercase letters, digits and underscores",
            );
        }
        if (1..self.variants.len()).any(|i| self.variants[..i].contains(&self.variants[i])) {
            return fail("variants must be unique");
        }
        let [lo, hi] = self.scale_x;
        let rigid = lo == 1.0 && hi == 1.0 && self.shear_max == 0.0;
        match self.role {
            LineRole::Bay => {
                if !(self.pitch_m.is_finite() && self.pitch_m > 0.0) {
                    return fail("a bay's pitch_m must be above 0");
                }
                if !(lo.is_finite() && hi.is_finite() && 0.0 < lo && lo <= 1.0 && 1.0 <= hi) {
                    return fail("a bay's scale_x must hold 1, its least above 0");
                }
                if !(self.shear_max.is_finite() && (0.0..1.0).contains(&self.shear_max)) {
                    return fail("a bay's shear_max must be 0 or more and under 1");
                }
                if self.gate.is_some() {
                    return fail("only a gate has a [prop.line.gate]");
                }
            }
            LineRole::Post => {
                if self.pitch_m != 0.0 || !rigid || self.gate.is_some() {
                    return fail("a post has pitch_m 0, scale_x [1, 1], shear_max 0 and no gate");
                }
            }
            LineRole::Gate => {
                let Some(gate) = &self.gate else {
                    return fail("a gate needs its [prop.line.gate]");
                };
                if !rigid {
                    return fail("a gate is never scaled or sheared: scale_x [1, 1], shear_max 0");
                }
                if !(gate.opening_m.is_finite() && gate.opening_m > 0.0)
                    || !(gate.park_m.is_finite() && gate.park_m > 0.0)
                {
                    return fail("a gate's opening_m and park_m must be above 0");
                }
                if (self.pitch_m - gate.opening_m - self.post_diameter_m).abs() > 0.002 {
                    return fail("a gate's pitch_m is its opening plus one post diameter");
                }
            }
        }
        Ok(())
    }
}

/// A fence family as the registry offers it: the qualified ids of its pieces and their numbers
/// in millimetres and thousandths, so the border's plan is integers (`plot/fence.rs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineFamily {
    /// The family's name.
    pub family: String,
    /// The full bay's qualified id.
    pub bay: String,
    /// The half bay's qualified id.
    pub half: String,
    /// The post's qualified id.
    pub post: String,
    /// The gates: (opening mm, hand, park mm, qualified id), by opening then hand (right first).
    pub gates: Vec<(i64, GateHand, i64, String)>,
    /// The full bay's pitch, millimetres; the half's is half of it.
    pub pitch_mm: i64,
    /// The bays' least and greatest scale, thousandths.
    pub scale_permille: [i64; 2],
    /// The bays' greatest shear, thousandths.
    pub shear_permille: i64,
    /// The post's radius, millimetres.
    pub post_radius_mm: i64,
    /// The colour variants, the default first.
    pub variants: Vec<String>,
}

fn mm(m: f32) -> i64 {
    (f64::from(m) * 1000.0).round() as i64
}

/// What keeps the pieces `members` (each a qualified id and its manifest, all of one family)
/// from making a fence, one line a reason; empty when they make one. The family needs one bay,
/// one half bay of half its pitch with the same scale range, one post whose diameter every
/// piece states, the variants alike; and its scale range must close every length of two half
/// pitches or more (`3 lo <= 2 hi`: `k` half bays at one scale reach `[k u lo, k u hi]`, and
/// those meet from `k = 2` on). A gate needs a post's diameter alike. O(members²).
pub fn family_issues(members: &[(&str, &AssetManifest)]) -> Vec<String> {
    let lines: Vec<(&str, &PropLine)> = (members.iter())
        .filter_map(|(id, m)| Some((*id, m.prop.as_ref()?.line.as_ref()?)))
        .collect();
    let mut issues = Vec::new();
    let of = |role: LineRole| -> Vec<&(&str, &PropLine)> {
        lines.iter().filter(|(_, l)| l.role == role).collect()
    };
    let (bays, posts) = (of(LineRole::Bay), of(LineRole::Post));
    let family = lines.first().map_or("", |(_, l)| l.family.as_str());
    if posts.len() != 1 {
        issues.push(format!(
            "family {family}: {} posts; a fence needs exactly one",
            posts.len()
        ));
    }
    let mut pitches: Vec<i64> = bays.iter().map(|(_, l)| mm(l.pitch_m)).collect();
    pitches.sort_unstable();
    if bays.len() != 2 || pitches[1] != 2 * pitches[0] {
        issues.push(format!(
            "family {family}: bays of pitches {pitches:?} mm; a fence needs one bay and one half \
             bay of half its pitch"
        ));
    } else if bays[0].1.scale_x != bays[1].1.scale_x || bays[0].1.shear_max != bays[1].1.shear_max {
        issues.push(format!(
            "family {family}: the bay and the half bay differ in scale_x or shear_max"
        ));
    } else {
        let [lo, hi] = bays[0]
            .1
            .scale_x
            .map(|s| (f64::from(s) * 1000.0).round() as i64);
        if 3 * lo > 2 * hi {
            issues.push(format!(
                "family {family}: scale_x [{lo}, {hi}] thousandths cannot close every length of \
                 two half pitches or more (it needs 3 x least <= 2 x greatest)"
            ));
        }
    }
    if let Some((_, post)) = posts.first() {
        for (id, line) in &lines {
            if mm(line.post_diameter_m) != mm(post.post_diameter_m) {
                issues.push(format!(
                    "{id}: post_diameter_m differs from the family's post"
                ));
            }
            if line.variants != post.variants {
                issues.push(format!("{id}: variants differ from the family's post"));
            }
        }
    }
    issues
}

/// The family `members` make (see [`family_issues`], which must be empty), with its gates.
/// O(members log members).
pub fn family_of(members: &[(&str, &AssetManifest)]) -> Option<LineFamily> {
    if !family_issues(members).is_empty() {
        return None;
    }
    let lines: Vec<(&str, &PropLine)> = (members.iter())
        .filter_map(|(id, m)| Some((*id, m.prop.as_ref()?.line.as_ref()?)))
        .collect();
    let mut bays: Vec<&(&str, &PropLine)> = lines
        .iter()
        .filter(|(_, l)| l.role == LineRole::Bay)
        .collect();
    bays.sort_by_key(|(_, l)| std::cmp::Reverse(mm(l.pitch_m)));
    let (post_id, post) = *lines.iter().find(|(_, l)| l.role == LineRole::Post)?;
    let mut gates: Vec<(i64, GateHand, i64, String)> = (lines.iter())
        .filter_map(|(id, l)| {
            let g = l.gate.as_ref()?;
            Some((mm(g.opening_m), g.hand, mm(g.park_m), (*id).to_owned()))
        })
        .collect();
    gates.sort_by(|a, b| {
        (a.0, a.1 == GateHand::Left, &a.3).cmp(&(b.0, b.1 == GateHand::Left, &b.3))
    });
    // one gate of each opening and hand: the lowest id
    gates.dedup_by(|b, a| a.0 == b.0 && a.1 == b.1);
    let bay = bays[0].1;
    Some(LineFamily {
        family: bay.family.clone(),
        bay: bays[0].0.to_owned(),
        half: bays[1].0.to_owned(),
        post: post_id.to_owned(),
        gates,
        pitch_mm: mm(bay.pitch_m),
        scale_permille: bay.scale_x.map(|s| (f64::from(s) * 1000.0).round() as i64),
        shear_permille: (f64::from(bay.shear_max) * 1000.0).round() as i64,
        post_radius_mm: mm(post.post_diameter_m) / 2,
        variants: post.variants.clone(),
    })
}

impl AssetManifest {
    /// The prop's line block, if it is a piece of a line.
    pub fn prop_line(&self) -> Option<&PropLine> {
        self.prop.as_ref()?.line.as_ref()
    }
}
