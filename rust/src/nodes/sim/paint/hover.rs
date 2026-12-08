// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning tool's hover (`docs/parcels.md` section 20.6, the row "Hover", round F4): with no
//! drag in progress, what a press at the pointer would take and the parcel under it.
//!
//! **One pick.** The Street control's run is [`Run::pick`], the routine the press calls; the Block
//! control's block is [`block_at`] and its lines [`block_fill`] with the chosen value at the
//! pointer (round F7: the unzoned run of curb there, none when that curb is zoned), what the
//! Block press copies and its release writes. So the hover draws what the press takes, by
//! construction.
//!
//! **Read under a try-lock.** The bridge asks once a frame at most, with the core taken only when
//! it is free (`docs/debug.md`, Busy Core): a held core or a road commit's job holding the book
//! answers busy and the tool asks again on the next frame. The pick reads the store's blocks
//! within 50 m of the pointer, as the press does; nothing is adopted or written.

use super::DragControl;
use super::drag::fronting;
use super::run::{Run, block_at};
use super::words;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::render::paint_mask::OutlineLook;
use crate::simulation::parcels::book::{EmptyStretch, ParcelBook, block_fill, empty_stretch};
use crate::simulation::parcels::frontage::{LineValue, MatchCounters};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::paint::holds;
use crate::simulation::parcels::types::Point;

/// The parcel under the pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HoverParcel {
    /// Its polygon, world millimetres, counter-clockwise.
    pub(crate) polygon: Vec<Point>,
    /// Its land use by its zoned frontage, `None`: not zoned.
    pub(crate) land_use: Option<LandUse>,
    /// Whether a building stands on it.
    pub(crate) built: bool,
}

/// What the hover shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hover {
    /// The Street control's run a press here takes.
    pub(crate) run: Option<Run>,
    /// The Block control's block (its store key) and the lines its click writes: none when the
    /// curb nearest the pointer is zoned ([`Hover::refusal`]).
    pub(crate) block: Option<(u64, Vec<Vec<Point>>)>,
    /// Why the Block control's click here writes nothing (round F7: [`words::BLOCK_ZONED`]).
    pub(crate) refusal: Option<&'static str>,
    /// The parcel under the pointer.
    pub(crate) parcel: Option<HoverParcel>,
    /// With no parcel under the pointer, the Street control's run zoned at the pointer's place
    /// with a land use that has no parcel along that zoned piece: the land use and why (round
    /// F6).
    pub(crate) empty: Option<(LandUse, EmptyStretch)>,
}

impl Hover {
    /// The hover of `control` with `value` at `at` (world millimetres) on the core's book, which
    /// must not be held by a road commit's job. `O(c log B + k n)` for the run's pick among the
    /// `k` blocks within 50 m of `n` vertices (the Block control: the blocks of `at`'s world cell,
    /// one match and `block_fill`'s `O(n + k + s log s)`), then `O(k' (log B + n) + P v)` for the
    /// parcel among the blocks of `at`'s cell.
    pub(crate) fn at(book: &ParcelBook, control: DragControl, value: LineValue, at: Point) -> Hover {
        let (store, world) = (book.store(), *book.world());
        let mut refusal = None;
        let (run, block) = match control {
            DragControl::Street => (Run::pick(store, &world, at), None),
            DragControl::Block => {
                let block = block_at(store, &world, at).map(|(key, block)| {
                    let fill =
                        block_fill(block, book.lines(), value, at, &mut MatchCounters::default());
                    refusal = fill.zoned.then_some(words::BLOCK_ZONED);
                    (key, fill.lines)
                });
                (None, block)
            }
        };
        let parcel = parcel_at(book, at);
        let empty = match (&run, &parcel) {
            (Some(run), None) => empty_frontage(book, run, at),
            _ => None,
        };
        Hover {
            run,
            block,
            refusal,
            parcel,
            empty,
        }
    }

    /// Whether a press here takes something: a run or a block.
    pub(crate) fn found(&self) -> bool {
        self.run.is_some() || self.block.is_some()
    }

    /// The lines to draw, each with its look ([`OutlineLook::Hover`]): the run's whole curb or
    /// the block's lines, then the parcel's outline closed. `O(e + v)`.
    pub(crate) fn lines(&self) -> Vec<(Vec<Point>, OutlineLook)> {
        let mut out = Vec::new();
        if let Some(run) = self.run.as_ref().filter(|r| r.length > 0) {
            out.push((run.stretch(0, run.length), OutlineLook::Hover));
        }
        if let Some((_, lines)) = &self.block {
            out.extend(lines.iter().map(|l| (l.clone(), OutlineLook::Hover)));
        }
        if let Some(parcel) = &self.parcel {
            let mut closed = parcel.polygon.clone();
            closed.extend(parcel.polygon.first().copied());
            out.push((closed, OutlineLook::Hover));
        }
        out
    }

    /// The status line: why a Block click here writes nothing, else the parcel's land use and
    /// "built" or "free", else why the zoned frontage at the pointer has no parcel, else what a
    /// press here takes (`words::hover_status`).
    pub(crate) fn status(&self, core: &SimCore, control: DragControl) -> String {
        let parcel = (self.parcel.as_ref()).map(|p| {
            let name = (p.land_use).map(|u| words::value_name(core, LineValue::Land(u)));
            (name, p.built)
        });
        let empty = (self.empty).map(|(u, why)| {
            (
                words::value_name(core, LineValue::Land(u)),
                words::no_parcel_words(why, u),
            )
        });
        let empty = empty.as_ref().map(|(n, w)| (n.as_str(), w.as_str()));
        words::hover_status(parcel, self.found(), control, empty, self.refusal)
    }
}

// The zoned piece of the run's side at the pointer's place (the place a press there starts
// from), when it is zoned with a land use and no free parcel of it in its block fronts the piece:
// that land use and why ([`empty_stretch`] of the block's entry). Reads the cache's entry, makes
// no cut. `O(s + z + e)` for the run's `s` sides, the side's `z` pieces and the run's `e` edges,
// then `O(P (v + p l))` for the block's free parcels against the piece's line.
fn empty_frontage(book: &ParcelBook, run: &Run, at: Point) -> Option<(LandUse, EmptyStretch)> {
    let (piece, along) = run.side_at(run.place_of(at))?;
    let entry = book.free_block(piece.block)?;
    let zoned = (entry.zoning.sides.get(piece.side)?.iter())
        .find(|z| z.start <= along && along <= z.end)?;
    let land_use = zoned.value.land_use()?;
    let line = [(
        zoned.value,
        run.stretch(piece.from + zoned.start, piece.from + zoned.end),
    )];
    if fronting(entry, &line).next().is_some() {
        return None;
    }
    Some((land_use, empty_stretch([entry], land_use)))
}

// The parcel under `at`: a parcel of the cut of the zoned block holding it (free or built), else
// a built parcel whose polygon holds it (by ascending id).
fn parcel_at(book: &ParcelBook, at: Point) -> Option<HoverParcel> {
    let (store, world) = (book.store(), *book.world());
    if let Some((key, block)) = block_at(store, &world, at)
        && let Some(entry) = book.free_block(key)
    {
        let o = block.origin;
        let local = [at[0] - o[0], at[1] - o[1]];
        if let Some(i) = (entry.cut.parcels.iter()).position(|p| holds(&p.polygon, local)) {
            return Some(HoverParcel {
                polygon: (entry.cut.parcels[i].polygon.iter())
                    .map(|q| [q[0] + o[0], q[1] + o[1]])
                    .collect(),
                land_use: entry.cut.land_use[i],
                built: i >= entry.cut.free as usize,
            });
        }
    }
    let mut ids = Vec::new();
    book.built()
        .in_box(&world, [at[0], at[1], at[0], at[1]], &mut ids);
    ids.into_iter().find_map(|id| {
        let record = book.built().get(id)?;
        holds(&record.polygon, at).then(|| HoverParcel {
            polygon: record.polygon.clone(),
            land_use: Some(record.land_use),
            built: true,
        })
    })
}
