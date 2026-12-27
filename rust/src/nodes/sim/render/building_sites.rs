// SPDX-License-Identifier: GPL-3.0-or-later

//! Construction membership and cached render products for all private zones.
//!
//! Which buildings are sites comes from a roster of building handles, not from a scan. Every
//! building under construction has its completion scheduled, or waits in the allocator's
//! `pending_construction` to be scheduled at the next slot; the roster notes each handle the
//! scheduling drains ([`SimCore::schedule_construction_completions`]) and a refresh reads the
//! pending ones beside it. A load or a new world (a moved world epoch) and a clock set directly
//! ([`SimCore::align_events_to_clock`], which reschedules every completion from a scan) refill
//! it with one scan. A refresh resolves the handles and keeps the buildings that are under
//! construction, so a stale handle never adds a wrong site; only a missing one could drop a
//! site, which test builds check against a scan at every refresh.
//!
//! The roster is derived state: never saved and never read by the simulation.
//!
//! Cost: `O(1)` while the building revisions are unmoved. A moved revision costs
//! `O(S log S + P + T)` for `S` sites, `P` pending placements and `T` buildings without a handle
//! yet (normally none), with a new publication only on membership changes.
//! A new site costs `O(1)` amortized in the scheduling hook; the roster holds at most `2 S + 64`
//! handles between refreshes. Only a load, a new world or a clock set directly scans the
//! buildings, `O(B)`, beside the scans those paths already make.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

mod crew;
mod draw;
mod machines;
mod plan;
mod slice;
pub(crate) use draw::{Draw, SITE_MODELS};

use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::handles::Handle;
// Generations across every publisher of the process, so two products never share one and a
// renderer's known generation never matches another core's product.
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

// The perf channel's publisher counters (`RENDER-30`): refreshes after a moved revision, their
// time in nanoseconds, and the roster's full passes. Only counted while the channel is on.
static REFRESHES: AtomicU64 = AtomicU64::new(0);
static REFRESH_NS: AtomicU64 = AtomicU64::new(0);
static FULL_PASSES: AtomicU64 = AtomicU64::new(0);

/// Building indices valid only for this publication's core revision.
#[derive(Default)]
pub(crate) struct SiteRows {
    pub(crate) generation: u64,
    pub(crate) members: Box<[usize]>,
}

// The handles of the buildings that were sites at the last refresh, plus those noted since.
#[derive(Default)]
struct SiteRoster {
    handles: Vec<Handle<Building>>,
    // Handles kept by the last refresh; the noting hook prunes past `2 kept + 64`.
    kept: usize,
    // Whether the next refresh refills the roster from a scan.
    stale: bool,
    // Full passes made, for tests.
    full_passes: u64,
}

/// The construction sites' publication and the roster it is built from; derived, never saved.
#[derive(Default)]
pub(crate) struct SiteRowsPublisher {
    roster: SiteRoster,
    // (world epoch, building reference revision, building visual revision) at the last refresh.
    key: Option<(u64, u64, u64)>,
    published: Arc<SiteRows>,
    members: Vec<usize>,
}

impl SiteRowsPublisher {
    /// The latest product.
    pub(crate) fn published(&self) -> &Arc<SiteRows> {
        &self.published
    }

    /// Notes a building handle the completion scheduling drained: a new site. `O(1)`.
    pub(crate) fn note_site(&mut self, building: Handle<Building>) {
        self.roster.handles.push(building);
    }

    /// Keeps the roster within `2 S + 64` handles when no refresh runs (a headless game):
    /// `O(1)` amortized.
    pub(crate) fn bound_roster(&mut self, allocator: &BuildingAllocator) {
        let roster = &mut self.roster;
        if roster.handles.len() <= 2 * roster.kept + 64 {
            return;
        }
        roster.handles.retain(|&handle| {
            allocator
                .building_handles
                .resolve(handle)
                .is_some_and(|idx| allocator.buildings[idx].is_under_construction())
        });
        roster
            .handles
            .sort_unstable_by_key(|handle| handle.to_bits());
        roster.handles.dedup();
        roster.kept = roster.handles.len();
    }

    /// Marks the roster for a refill from a scan at the next refresh: the completions were
    /// rescheduled from the buildings themselves.
    pub(crate) fn mark_roster_stale(&mut self) {
        self.roster.stale = true;
    }

    /// The roster's full passes so far.
    #[cfg(test)]
    pub(crate) fn full_passes(&self) -> u64 {
        self.roster.full_passes
    }

    /// The roster's handle count.
    #[cfg(test)]
    pub(crate) fn roster_len(&self) -> usize {
        self.roster.handles.len()
    }
}

/// The publisher's perf-channel counters: refreshes after a moved revision, their time in
/// microseconds, and the roster's full passes, all since the process started.
pub(crate) fn site_row_work() -> (u64, f64, u64) {
    (
        REFRESHES.load(Ordering::Relaxed),
        REFRESH_NS.load(Ordering::Relaxed) as f64 / 1000.0,
        FULL_PASSES.load(Ordering::Relaxed),
    )
}

impl SimCore {
    /// Brings the published site rows up to the buildings; whether a buffer changed. `O(1)`
    /// while the building revisions are unmoved (see the module docs for a change).
    pub(crate) fn refresh_site_rows(&mut self) -> bool {
        let key = (
            self.world_epoch,
            self.allocator.building_ref_revision(),
            self.allocator.building_visual_revision,
        );
        let previous = self.site_rows.key;
        if previous == Some(key) {
            return false;
        }
        let perf = crate::debug::Channel::Perf.enabled();
        let start = perf.then(std::time::Instant::now);
        self.site_rows.key = Some(key);
        let world = previous.is_none_or(|p| p.0 != key.0);
        let full = world || self.site_rows.roster.stale;
        let publisher = &mut self.site_rows;
        if full {
            scan_members(&self.allocator, &mut publisher.members);
            publisher.roster.full_passes += 1;
            if perf {
                FULL_PASSES.fetch_add(1, Ordering::Relaxed);
            }
        } else {
            roster_members(&self.allocator, &publisher.roster, &mut publisher.members);
        }
        #[cfg(test)]
        {
            let mut scanned = Vec::new();
            scan_members(&self.allocator, &mut scanned);
            assert_eq!(
                publisher.members, scanned,
                "the site roster lists every building under construction"
            );
        }
        // The roster keeps the members with a handle; the tail without one is read again.
        let roster = &mut publisher.roster;
        roster.handles.clear();
        roster.handles.extend(
            publisher
                .members
                .iter()
                .map(|&idx| self.allocator.building_handles.handle(idx))
                .filter(|handle| *handle != Handle::NONE),
        );
        roster.kept = roster.handles.len();
        roster.stale = false;

        let any = world || publisher.members != *publisher.published.members;
        if any {
            publisher.published = Arc::new(SiteRows {
                generation: NEXT_GENERATION.fetch_add(1, Ordering::Relaxed),
                members: publisher.members.clone().into_boxed_slice(),
            });
        }
        if let Some(start) = start {
            REFRESHES.fetch_add(1, Ordering::Relaxed);
            REFRESH_NS.fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
        any
    }
}

// Every building under construction, in index order: `O(B)`.
fn scan_members(allocator: &BuildingAllocator, members: &mut Vec<usize>) {
    members.clear();
    members.extend(
        allocator
            .buildings
            .iter()
            .enumerate()
            .filter(|(_, building)| building.is_under_construction())
            .map(|(idx, _)| idx),
    );
}

// The roster's, the pending placements' and the handle-less tail's buildings that are under
// construction, in index order: `O(S log S + P + T)`.
fn roster_members(allocator: &BuildingAllocator, roster: &SiteRoster, members: &mut Vec<usize>) {
    members.clear();
    let handles = &allocator.building_handles;
    let pending = allocator
        .pending_construction
        .iter()
        .map(|&(handle, _)| handle);
    members.extend(
        roster
            .handles
            .iter()
            .copied()
            .chain(pending)
            .filter_map(|handle| handles.resolve(handle)),
    );
    members.extend(handles.registered().min(allocator.buildings.len())..allocator.buildings.len());
    members.retain(|&idx| allocator.buildings[idx].is_under_construction());
    members.sort_unstable();
    members.dedup();
}

#[cfg(test)]
pub(crate) fn assert_site_rows_match_scans(core: &SimCore, stage: &str) {
    let mut expected = Vec::new();
    scan_members(&core.allocator, &mut expected);
    assert_eq!(&*core.frame_queries().site_rows.members, expected, "{stage}");
}
