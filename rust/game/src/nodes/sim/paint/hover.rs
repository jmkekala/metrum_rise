// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning tool's hover (`docs/parcels.md` section 20.6, the row "Hover", round F4): with no
//! drag in progress, what a press at the pointer would take and the parcel under it.
//!
//! **One pick.** The Street control's run is [`Run::pick`], the routine the press calls; the Block
//! control's pick is [`BlockPick::at`] and its lines [`BlockPick::fill`] with the chosen value at
//! the pointer (round F7: the unzoned run of curb there, none when that curb is zoned; on open
//! land the street side under the pointer from node to node, round U3), what the Block press
//! copies and its release writes. So the hover draws what the press takes, by construction.
//!
//! **What the hover shows** (`docs/parcels.md` 20.32, round U3). The Street control: the run a
//! press takes (a closed block's side, or open land's street side from node to node across cell
//! lines), else nothing. The Block control: the lines its click writes (a closed block's unzoned
//! run, or the open side's unzoned interval at the pointer), none with the words of a zoned
//! place, or nothing. Both: the parcel under the pointer, closed or open (the book's
//! `block_at`: its closed block or zoned block of open land, then the built parcels), and with
//! no parcel there the words for zoned frontage with no parcel. No block outline is drawn: on
//! open land there is none to see.
//!
//! **Read under a try-lock.** The bridge asks once a frame at most, with the core taken only when
//! it is free (`docs/debug.md`, Busy Core): a held core or a road commit's job holding the book
//! answers busy and the tool asks again on the next frame. The pick reads the store's blocks
//! within 50 m of the pointer, as the press does; nothing is adopted or written.
//!
//! **The parcels a Block click gives, before the click** (round F8, `docs/parcels.md` 20.23):
//! with the Block control in force, the hover's lines are exactly the lines its click writes, so
//! the bridge cuts their parcels as it cuts a drag's ([`ask_preview`]: the copies under the core,
//! the cut on the background pool). A preview is keyed by what its cut reads ([`preview_key`]:
//! the lines, their value and the book's stamp), so a pointer that stays in one run, a still
//! pointer and a refused hover cut nothing; a Block press with the same key takes the landed
//! preview over ([`takes_over`]).

use super::DragControl;
use super::drag::{fronting, lines_area};
use super::run::{BlockPick, Run};
use super::words;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::render::paint_mask::OutlineLook;
use crate::nodes::sim::render::paint_mask::rest::RestCopy;
use crate::simulation::parcels::blocks::BlockLand;
use crate::simulation::parcels::book::{EmptyStretch, FreeBlock, ParcelBook, empty_stretch};
use crate::simulation::parcels::frontage::{LINE_TOLERANCE_MM, LineValue};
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
    /// The lines the Block control's click writes when it takes something here (a closed block,
    /// or open land's street side): none when the curb nearest the pointer is zoned
    /// ([`Hover::refusal`]).
    pub(crate) block: Option<Vec<Vec<Point>>>,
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
    /// must not be held by a road commit's job. [`Run::pick`]'s cost (the Block control:
    /// [`BlockPick::at`]'s, one match and the fill's `O(n + k + s log s)`), then `O(k' (log B +
    /// n) + P v)` for the parcel among the blocks of `at`'s cell.
    pub(crate) fn at(book: &ParcelBook, control: DragControl, value: LineValue, at: Point) -> Hover {
        let (store, world) = (book.store(), *book.world());
        let mut refusal = None;
        let (run, block) = match control {
            DragControl::Street => (Run::pick(store, &world, at), None),
            DragControl::Block => {
                let block = BlockPick::at(store, &world, at).map(|pick| {
                    let fill = pick.fill(book.lines(), value, at);
                    refusal = fill.zoned.then_some(words::BLOCK_ZONED);
                    fill.lines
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
        if let Some(lines) = &self.block {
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

    /// The lines a Block click here writes, each with `value` (the press's own, round F7): what
    /// the hover's parcel preview cuts. Empty for the Street control, a refused click or no
    /// block. `O(points)`.
    pub(crate) fn click_lines(&self, value: LineValue) -> Vec<(LineValue, Vec<Point>)> {
        (self.block.iter())
            .flat_map(|lines| lines.iter().map(|l| (value, l.clone())))
            .collect()
    }
}

/// The book's stamp a parcel preview is cut at: its line steps (a zoning step, an undo or a redo
/// moves them) and the block store's updates (a road edit that changed a block). Growth's built
/// parcels move neither: a preview does not wait for them, as a drag's does not (20.16, decided
/// 6). `O(1)`.
pub(crate) fn preview_stamp(book: &ParcelBook) -> [u64; 2] {
    [book.counters().line_steps, book.store().counters().updates]
}

/// The key of a parcel preview of `lines` (each a value and its points) cut at `stamp`: equal
/// keys cut equal parcels. `O(points)`, no allocation.
pub(crate) fn preview_key<'a>(
    lines: impl IntoIterator<Item = (LineValue, &'a [Point])>,
    stamp: [u64; 2],
) -> u64 {
    use std::hash::{BuildHasher, Hash, Hasher};
    let mut h = foldhash::fast::FixedState::with_seed(0x5052_4556_4945_5746).build_hasher();
    for (value, points) in lines {
        h.write_u8(value.code());
        points.hash(&mut h);
    }
    stamp.hash(&mut h);
    h.finish()
}

/// What the hover's question decides for its parcel preview (round F8).
pub(crate) enum PreviewAsk {
    /// The standing preview has this key: nothing to cut.
    Keep,
    /// No preview here: the Street control, a refused click, no block, or no block near the
    /// lines to copy.
    End,
    /// A new preview: its key, its lines and the copies its cut reads, made under the core and
    /// indexed off it ([`RestCopy::index`]).
    Cut {
        /// [`preview_key`] of the lines at the book's stamp.
        key: u64,
        /// The lines the click writes, each with its value.
        lines: Vec<(LineValue, Vec<Point>)>,
        /// What the cut reads: the blocks near the lines, the lines, the built land, the
        /// standing chunk lists (boxed: the other answers are a word).
        copy: Box<RestCopy>,
    },
}

/// The hover's parcel preview for `hover` with `value` on `book` (under the core, the hover's
/// question), `standing` the key of the preview standing, if any. Copies only when the key
/// changed: what a Block press copies over the same lines ([`RestCopy::of`] over their boxes
/// grown by `T`), `O(c log B + k v + b + s)` and a copy of the lines; a key the standing preview
/// has costs the hash of the lines, `O(points)`, and allocates nothing.
pub(crate) fn ask_preview(
    hover: &Hover,
    value: LineValue,
    book: &ParcelBook,
    standing: Option<u64>,
) -> PreviewAsk {
    let points = hover.block.as_ref().map_or(&[][..], |lines| lines.as_slice());
    if points.is_empty() {
        return PreviewAsk::End;
    }
    let key = preview_key(
        points.iter().map(|l| (value, l.as_slice())),
        preview_stamp(book),
    );
    if standing == Some(key) {
        return PreviewAsk::Keep;
    }
    let lines = hover.click_lines(value);
    let Some(copy) = lines_area(lines.iter().map(|(_, l)| l.as_slice()))
        .and_then(|area| RestCopy::of(book, area))
    else {
        return PreviewAsk::End;
    };
    PreviewAsk::Cut {
        key,
        lines,
        copy: Box::new(copy),
    }
}

/// Whether a Block press whose lines are `lines` at `stamp` takes over the hover's preview of
/// key `standing`: the same lines, value and stamp, so the same parcels; no second cut.
/// `O(points)`.
pub(crate) fn takes_over(
    standing: Option<u64>,
    lines: &[(LineValue, Vec<Point>)],
    stamp: [u64; 2],
) -> bool {
    let key = preview_key(lines.iter().map(|(v, l)| (*v, l.as_slice())), stamp);
    !lines.is_empty() && standing == Some(key)
}

// The zoned piece of the run's side at the pointer's place (the place a press there starts
// from), when it is zoned with a land use and no free parcel of it in its block fronts the piece:
// that land use and why ([`empty_stretch`] of the block's entry). Reads the cache's entry, makes
// no cut. `O(s + z + e)` for the run's `s` sides, the side's `z` pieces and the run's `e` edges,
// then `O(P (v + p l))` for the block's free parcels against the piece's line.
fn empty_frontage(book: &ParcelBook, run: &Run, at: Point) -> Option<(LandUse, EmptyStretch)> {
    let place = run.place_of(at);
    let (piece, along) = run.side_at(place)?;
    // a run's pieces name closed blocks only (round U3)
    if let Some(key) = piece.block {
        let entry = book.free_block(key)?;
        let zoned = (entry.zoning.sides.get(piece.side)?.iter())
            .find(|z| z.start <= along && along <= z.end)?;
        let line = [(
            zoned.value,
            run.stretch(piece.from + zoned.start, piece.from + zoned.end),
        )];
        return said_empty(entry, line);
    }
    // Open land (section 20.32, round U2b): the open entry among those meeting the pointer's
    // place (grown by `T`) with a street side on that place, its own side and zoned piece.
    let q = run.point_at(place);
    let t = LINE_TOLERANCE_MM;
    (book.entries_meeting([q[0] - t, q[1] - t, q[0] + t, q[1] + t]).into_iter()).find_map(|key| {
        let block = book.block(key).filter(|b| b.land != BlockLand::Closed)?;
        let entry = book.free_block(key)?;
        (0..entry.zoning.sides.len()).find_map(|s| {
            let side = Run::side(block, key, s).filter(|r| r.holds_point(q))?;
            let along = side.place_of(q);
            let zoned = (entry.zoning.sides[s].iter()).find(|z| z.start <= along && along <= z.end)?;
            said_empty(entry, [(zoned.value, side.stretch(zoned.start, zoned.end))])
        })
    })
}

// A zoned piece `line` of `entry` with no free parcel of its land use fronting it: that land
// use and why ([`empty_stretch`] of the entry); `None` for a piece not zoned with a land use or
// one a parcel fronts.
fn said_empty(entry: &FreeBlock, line: [(LineValue, Vec<Point>); 1]) -> Option<(LandUse, EmptyStretch)> {
    let land_use = line[0].0.land_use()?;
    if fronting(entry, &line).next().is_some() {
        return None;
    }
    Some((land_use, empty_stretch([entry], land_use)))
}

// The parcel under `at`: a parcel of the cut of the zoned block holding it (free or built), else
// a built parcel whose polygon holds it (by ascending id).
fn parcel_at(book: &ParcelBook, at: Point) -> Option<HoverParcel> {
    let world = *book.world();
    if let Some((key, block)) = book.block_at(at)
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
