// SPDX-License-Identifier: GPL-3.0-or-later

//! The painted lines of the live lots; how a line is drawn is below, in `sim`.

pub use metrum_rise_sim::simulation::parking::paint::*;
use super::*;
use crate::simulation::buildings::lot_rows::LotRows;

/// The paint store: the docks' chunk lists and the buildings' rows (`lot_rows::LotRows`: the
/// buildings to repaint, each painted building's chunk, that of its first painted place, and
/// rows, each chunk's buildings, and the published rows).
#[derive(Debug, Default)]
pub(super) struct LotPaint {
    // The dock rows of each chunk (docks are in no car chunk list), for a ground change's
    // rectangle; `Place::chunk_slot` of a dock is its slot here, so removal is O(1).
    pub(super) docks: HashMap<(i32, i32), Vec<Handle<Place>>>,
    rows: LotRows,
}

impl ParkingSystem {
    // Notes that the paint of the building hosting `source` must be rebuilt: one of its places or
    // docks was added, removed or changed. Kerb places draw no paint. O(log dirty).
    pub(super) fn mark_paint(&mut self, source: PlaceSource) {
        if let PlaceSource::Building { building, .. } | PlaceSource::Dock { building, .. } = source
        {
            self.paint.rows.mark(building);
        }
    }

    /// Marks every building with places, docks or paint, rebuilt at the next snapshot at once:
    /// a load, a ground reset (a reloaded world, a dense terrain undo). O(buildings log
    /// buildings).
    pub fn mark_all_paint(&mut self) {
        let buildings = self.building_sources.keys().chain(self.building_docks.keys());
        self.paint.rows.mark_all(buildings.copied());
    }

    // The buildings with a place or dock centred within `rect` (world `[min_x, min_z, max_x,
    // max_z]`), whose ground changed. O(chunks the rectangle touches + their places and docks).
    pub(super) fn mark_paint_in(&mut self, rect: [f32; 4]) {
        let (first, last) = (chunk_at([rect[0], rect[1]]), chunk_at([rect[2], rect[3]]));
        for z in first.1..=last.1 {
            for x in first.0..=last.0 {
                let places = self.chunks.get(&(x, z)).into_iter().flat_map(|c| &c.places);
                let docks = self.paint.docks.get(&(x, z)).into_iter().flatten();
                for &handle in places.chain(docks) {
                    let p = self.place_handles.resolve(handle).expect("indexed place");
                    let [px, _, pz] = self.places.position[p];
                    if (rect[0]..=rect[2]).contains(&px)
                        && (rect[1]..=rect[3]).contains(&pz)
                        && let PlaceSource::Building { building, .. }
                        | PlaceSource::Dock { building, .. } = self.places.source[p]
                    {
                        self.paint.rows.mark(building);
                    }
                }
            }
        }
    }

    // Lists a new dock row in its chunk; returns its slot. O(1) amortised.
    pub(super) fn list_dock(&mut self, handle: Handle<Place>, position: [f32; 3]) -> usize {
        let list = self
            .paint
            .docks
            .entry(chunk_at([position[0], position[2]]))
            .or_default();
        list.push(handle);
        list.len() - 1
    }

    // Takes dock row `p` off its chunk's list. O(1).
    pub(super) fn unlist_dock(&mut self, p: usize) {
        let [x, _, z] = self.places.position[p];
        let key = chunk_at([x, z]);
        let slot = self.places.chunk_slot[p];
        let list = self.paint.docks.get_mut(&key).expect("listed dock");
        list.swap_remove(slot);
        if let Some(&moved) = list.get(slot) {
            self.places.chunk_slot[self.place_handles.resolve(moved).expect("live dock")] = slot;
        }
        if list.is_empty() {
            self.paint.docks.remove(&key);
        }
    }

    /// The next marked buildings whose paint this snapshot rebuilds, in id order, up to
    /// `PLACES_PER_SNAPSHOT` places and docks (one building at least; one without any counts as
    /// one), or every one after [`Self::mark_all_paint`]; the store forgets them.
    /// O(taken x (log marked + their places)).
    pub fn take_paint_dirty(&mut self) -> Vec<u64> {
        let (sources, building_sources, building_docks) =
            (&self.sources, &self.building_sources, &self.building_docks);
        let rows = |list: Option<&Vec<PlaceSource>>| {
            list.into_iter()
                .flatten()
                .filter_map(|source| sources.get(source))
                .flatten()
                .count()
        };
        // A building without places (a demolished lot clears its paint) counts as one.
        self.paint.rows.take(PLACES_PER_SNAPSHOT, |building| {
            rows(building_sources.get(&building)) + rows(building_docks.get(&building))
        })
    }

    /// Marks one building's paint for a rebuild, as an edit of its lot does (tests, diagnostics).
    #[cfg(any(test, feature = "test-support"))]
    pub fn repaint_building(&mut self, building: u64) {
        self.paint.rows.mark(building);
    }

    /// The buildings whose paint waits to be rebuilt, in id order (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn paint_marked(&self) -> Vec<u64> {
        self.paint.rows.marked()
    }

    // The place rows of every source in `list`. O(rows).
    fn source_rows<'a>(
        &'a self,
        list: Option<&'a Vec<PlaceSource>>,
    ) -> impl Iterator<Item = &'a Handle<Place>> + 'a {
        list.into_iter()
            .flatten()
            .filter_map(|source| self.sources.get(source))
            .flatten()
    }

    /// The merged marking lines of `building`'s active places and docks, and the chunk of its
    /// first painted place (none without one); a place whose centre fails `takes_paint` has no
    /// line. O(P log P) for its P places and docks, and a test each.
    pub fn paint_lines(
        &self,
        building: u64,
        takes_paint: impl Fn([f32; 2]) -> bool,
    ) -> (Vec<Segment>, Option<(i32, i32)>) {
        let car = self
            .source_rows(self.building_sources.get(&building))
            .map(|&h| (h, false));
        let docks = self
            .source_rows(self.building_docks.get(&building))
            .map(|&h| (h, true));
        let mut chunk = None;
        let lines = paint_segments(car.chain(docks).filter_map(|(handle, dock)| {
            let p = self.place_handles.resolve(handle)?;
            let [x, _, z] = self.places.position[p];
            (self.places.active[p] && takes_paint([x, z])).then(|| {
                chunk.get_or_insert(chunk_at([x, z]));
                PaintPlace {
                    centre: [x, z],
                    heading: self.places.heading[p],
                    width: self.places.width[p],
                    length: self.places.length[p],
                    dock,
                }
            })
        }));
        (lines, chunk)
    }

    /// Takes rebuilt buildings and republishes the chunks whose rows changed, each as its
    /// buildings' rows in id order, under one new revision; nothing changing moves nothing.
    /// O(rebuilt rows + the changed chunks' buildings), plus one copy of the chunk map while a
    /// snapshot holds it: a chunk's rows are shared, never copied.
    pub fn install_paint(&mut self, built: Vec<BuiltPaint>) {
        self.paint.rows.install(built);
    }

    /// The paint half of a snapshot. O(1).
    pub fn paint_publication(&self) -> PaintPublication {
        self.paint.rows.publication()
    }

    /// Whether any building's paint waits to be rebuilt. O(1).
    pub fn has_paint_dirty(&self) -> bool {
        self.paint.rows.has_dirty()
    }
}

#[cfg(test)]
mod tests;
