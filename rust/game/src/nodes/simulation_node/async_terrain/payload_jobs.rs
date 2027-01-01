// SPDX-License-Identifier: GPL-3.0-or-later

//! The one list of patch payloads, for the terrain and for the water (`RENDER-51`, `RENDER-58`):
//! which patches' payloads are asked for, which a job builds, and the finished ones until a patch
//! is built from them. The streaming core asks and hears the news from here, and the scripts take a
//! payload when they build or change a patch; neither keeps a list of its own.
//!
//! - One job a patch. A request for a newer generation waits behind a running job and is handed
//!   back (`Dropped`) when that job ends, for its asker to ask again (`TERRAIN-35`).
//! - A job dropped by [`PayloadJobs::abandon`] or [`PayloadJobs::clear`] still runs, and its end
//!   changes nothing, whatever was asked since (`TERRAIN-111`).
//! - Every request ends in exactly one piece of news, unless the world goes.
//! - A refused patch is never built again in its world: who asks hears `Refused` at once.

use crate::nodes::sim::render::stream::layers::terrain::Payload;
use std::collections::{HashMap, HashSet};
use std::fmt::Debug;

/// A render patch's column and row.
pub(in crate::nodes::simulation_node) type PatchAt = (usize, usize);

/// What a job builds for a patch.
pub(in crate::nodes::simulation_node) trait PatchPayload {
    /// What the payload was built from; another one makes it stale.
    type Generation: Copy + Debug + PartialEq;
    /// The request it answers.
    fn request(&self) -> PayloadRequest<Self::Generation>;
}

/// A request for the payload of a patch at one generation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::nodes::simulation_node) struct PayloadRequest<G> {
    pub(in crate::nodes::simulation_node) at: PatchAt,
    pub(in crate::nodes::simulation_node) id: u64,
    pub(in crate::nodes::simulation_node) generation: G,
}

// A request not answered yet; `ahead` for one that nothing drawn waits for.
#[derive(Clone, Copy)]
struct Asked<G> {
    request: PayloadRequest<G>,
    ahead: bool,
}

/// The jobs' worker times while the perf channel is on (`TERRAIN-41`): a job is one batch of
/// requests. The job counts are running totals, the rest is since [`PayloadJobs::take_perf`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::nodes::simulation_node) struct WorkerPerf {
    pub(in crate::nodes::simulation_node) spawned: u64,
    pub(in crate::nodes::simulation_node) started: u64,
    pub(in crate::nodes::simulation_node) finished: u64,
    // Payloads built, and requests handed back (the core was busy, or a generation moved).
    pub(in crate::nodes::simulation_node) built: u64,
    pub(in crate::nodes::simulation_node) retried: u64,
    // Microseconds summed over the finished jobs: from the spawn to the worker's start, the
    // sources under the core's lock, the rest of the build off it, the whole run; the longest run.
    pub(in crate::nodes::simulation_node) queue_us: f64,
    pub(in crate::nodes::simulation_node) source_us: f64,
    pub(in crate::nodes::simulation_node) bake_us: f64,
    pub(in crate::nodes::simulation_node) run_us: f64,
    pub(in crate::nodes::simulation_node) run_max_us: f64,
}

/// The payloads asked for, built and held, by patch. Every step is `O(1)` unless it says so.
pub(in crate::nodes::simulation_node) struct PayloadJobs<P: PatchPayload> {
    next_id: u64,
    asked: HashMap<PatchAt, Asked<P::Generation>>,
    running: HashMap<PatchAt, PayloadRequest<P::Generation>>,
    held: HashMap<PatchAt, P>,
    refused: HashSet<PatchAt>,
    news: Vec<(PatchAt, Payload)>,
    pub(in crate::nodes::simulation_node) perf: WorkerPerf,
}

impl<P: PatchPayload> Default for PayloadJobs<P> {
    fn default() -> Self {
        Self {
            next_id: 1,
            asked: HashMap::new(),
            running: HashMap::new(),
            held: HashMap::new(),
            refused: HashSet::new(),
            news: Vec::new(),
            perf: WorkerPerf::default(),
        }
    }
}

impl<P: PatchPayload> PayloadJobs<P> {
    /// Asks for `at` at `generation`. Returns the request a job must be started for, none when one
    /// is on its way, when the request waits behind an older job, or when the payload is held or
    /// was refused (which is news at once).
    pub(in crate::nodes::simulation_node) fn ask(
        &mut self,
        at: PatchAt,
        generation: P::Generation,
        ahead: bool,
    ) -> Option<PayloadRequest<P::Generation>> {
        if let Some(held) = self.held.get(&at) {
            if held.request().generation == generation {
                self.news.push((at, Payload::Ready));
                return None;
            }
            self.held.remove(&at);
        }
        if self.refused.contains(&at) {
            self.news.push((at, Payload::Refused));
            return None;
        }
        if let Some(asked) = self.asked.get_mut(&at)
            && asked.request.generation == generation
        {
            asked.ahead &= ahead;
            return None;
        }
        let request = PayloadRequest { at, id: self.next_id, generation };
        self.next_id += 1;
        self.asked.insert(at, Asked { request, ahead });
        if self.running.contains_key(&at) {
            return None;
        }
        self.running.insert(at, request);
        Some(request)
    }

    // Ends the job of `request`, and says whether that answers what is asked for its patch. A
    // request that waited behind the job is handed back.
    fn end(&mut self, request: PayloadRequest<P::Generation>) -> bool {
        if self.running.get(&request.at) != Some(&request) {
            return false;
        }
        self.running.remove(&request.at);
        let Some(asked) = self.asked.remove(&request.at) else { return false };
        if asked.request != request {
            self.news.push((request.at, Payload::Dropped));
            return false;
        }
        true
    }

    /// Takes a finished payload in.
    pub(in crate::nodes::simulation_node) fn finish(&mut self, payload: P) {
        let request = payload.request();
        if self.end(request) {
            self.held.insert(request.at, payload);
            self.news.push((request.at, Payload::Ready));
        }
    }

    /// Ends a job that gave no payload: `news` is `Dropped` to ask again or `Refused` for a request
    /// that can never be answered. Returns whether the request still stood.
    pub(in crate::nodes::simulation_node) fn fail(
        &mut self,
        request: PayloadRequest<P::Generation>,
        news: Payload,
    ) -> bool {
        let stood = self.end(request);
        if stood && news == Payload::Refused {
            self.refuse(request.at);
        } else if stood {
            self.news.push((request.at, news));
        }
        stood
    }

    /// Refuses the payload of `at` for good.
    pub(in crate::nodes::simulation_node) fn refuse(&mut self, at: PatchAt) {
        self.refused.insert(at);
        self.news.push((at, Payload::Refused));
    }

    /// Takes the payload of `at` if it is of `generation`. An older one is dropped.
    pub(in crate::nodes::simulation_node) fn take(
        &mut self,
        at: PatchAt,
        generation: P::Generation,
    ) -> Option<P> {
        self.held.remove(&at).filter(|held| held.request().generation == generation)
    }

    /// Drops the held payloads that are not of their patch's `current` generation, for their asker
    /// to ask again. `O(held)`.
    pub(in crate::nodes::simulation_node) fn drop_stale(
        &mut self,
        current: impl Fn(PatchAt) -> P::Generation,
    ) {
        let news = &mut self.news;
        self.held.retain(|&at, held| {
            let keep = held.request().generation == current(at);
            if !keep {
                news.push((at, Payload::Dropped));
            }
            keep
        });
    }

    /// Forgets what is asked and held for the patches `unwanted` names, each news for its asker.
    /// `O(asked + held)`.
    pub(in crate::nodes::simulation_node) fn forget(&mut self, unwanted: impl Fn(PatchAt) -> bool) {
        let news = &mut self.news;
        let mut keep = |at: PatchAt| {
            let unwanted = unwanted(at);
            if unwanted {
                news.push((at, Payload::Dropped));
            }
            !unwanted
        };
        self.asked.retain(|&at, _| keep(at));
        self.held.retain(|&at, _| keep(at));
    }

    /// Drops every job, request and payload in the same world (an undo or a bulldoze), each
    /// request and payload news for its asker.
    pub(in crate::nodes::simulation_node) fn abandon(&mut self) {
        self.running.clear();
        self.forget(|_| true);
    }

    /// Drops everything: the world is gone.
    pub(in crate::nodes::simulation_node) fn clear(&mut self) {
        *self = Self { next_id: self.next_id, ..Self::default() };
    }

    /// Whether there is news to take.
    pub(in crate::nodes::simulation_node) fn has_news(&self) -> bool {
        !self.news.is_empty()
    }

    /// The news since the last call, moved to the end of `out`, of one patch in the order they came
    /// and the patches in key order, so that no map's order shows.
    pub(in crate::nodes::simulation_node) fn take_news(
        &mut self,
        out: &mut Vec<(PatchAt, Payload)>,
    ) {
        self.news.sort_by_key(|&(at, _)| at);
        out.append(&mut self.news);
    }

    /// The requests not answered yet: those something drawn waits for, and all.
    pub(in crate::nodes::simulation_node) fn asked_counts(&self) -> [usize; 2] {
        [self.asked.values().filter(|asked| !asked.ahead).count(), self.asked.len()]
    }

    /// The payloads held.
    pub(in crate::nodes::simulation_node) fn held_count(&self) -> usize {
        self.held.len()
    }

    /// The patches refused.
    pub(in crate::nodes::simulation_node) fn refused_count(&self) -> usize {
        self.refused.len()
    }

    /// The worker times since the last call.
    pub(in crate::nodes::simulation_node) fn take_perf(&mut self) -> WorkerPerf {
        let WorkerPerf { spawned, started, finished, .. } = self.perf;
        std::mem::replace(
            &mut self.perf,
            WorkerPerf { spawned, started, finished, ..WorkerPerf::default() },
        )
    }

    /// Whether the payload of `at` is asked for.
    #[cfg(test)]
    fn is_asked(&self, at: PatchAt) -> bool {
        self.asked.contains_key(&at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    struct Built(PayloadRequest<u64>);

    impl PatchPayload for Built {
        type Generation = u64;
        fn request(&self) -> PayloadRequest<u64> {
            self.0
        }
    }

    const AT: PatchAt = (5, 6);

    fn news(jobs: &mut PayloadJobs<Built>) -> Vec<Payload> {
        let mut out = Vec::new();
        jobs.take_news(&mut out);
        out.into_iter().map(|(_, news)| news).collect()
    }

    #[test]
    fn a_payload_is_held_until_it_is_taken() {
        let mut jobs = PayloadJobs::default();
        let request = jobs.ask(AT, 1, true).expect("a job to start");
        assert_eq!(jobs.ask(AT, 1, true), None, "one job a patch");
        assert_eq!(jobs.asked_counts(), [0, 1]);
        jobs.ask(AT, 1, false);
        assert_eq!(jobs.asked_counts(), [1, 1], "now something drawn waits for it");
        jobs.finish(Built(request));
        assert_eq!(news(&mut jobs), [Payload::Ready]);
        assert_eq!((jobs.asked_counts(), jobs.held_count()), ([0, 0], 1));
        assert_eq!(jobs.ask(AT, 1, false), None, "held already");
        assert_eq!(news(&mut jobs), [Payload::Ready]);
        assert_eq!(jobs.take(AT, 1), Some(Built(request)));
        assert_eq!(jobs.take(AT, 1), None);
    }

    #[test]
    fn a_stale_payload_is_never_taken() {
        let mut jobs = PayloadJobs::default();
        let request = jobs.ask(AT, 1, false).unwrap();
        jobs.finish(Built(request));
        assert_eq!(jobs.take(AT, 2), None);
        assert_eq!(jobs.held_count(), 0);

        let request = jobs.ask(AT, 2, false).unwrap();
        jobs.finish(Built(request));
        news(&mut jobs);
        jobs.drop_stale(|_| 2);
        assert!(news(&mut jobs).is_empty());
        jobs.drop_stale(|_| 3);
        assert_eq!(news(&mut jobs), [Payload::Dropped]);
        assert!(jobs.ask(AT, 3, false).is_some());
    }

    // `TERRAIN-35`: a request made while the job for an older generation still runs is handed back
    // when that job ends, whichever way; before, nobody answered it.
    #[test]
    fn a_request_behind_an_older_job_is_handed_back_when_it_ends() {
        for finished in [true, false] {
            let mut jobs = PayloadJobs::default();
            let older = jobs.ask(AT, 1, false).unwrap();
            assert_eq!(jobs.ask(AT, 2, false), None, "it waits");
            if finished {
                jobs.finish(Built(older));
            } else {
                assert!(!jobs.fail(older, Payload::Refused), "the older request no longer stands");
            }
            assert_eq!(news(&mut jobs), [Payload::Dropped]);
            assert_eq!((jobs.asked_counts()[1], jobs.held_count()), (0, 0));
            assert!(jobs.ask(AT, 2, false).is_some(), "asked again, it gets a job of its own");
        }
    }

    #[test]
    fn a_failed_job_says_whether_to_ask_again() {
        let mut jobs = PayloadJobs::<Built>::default();
        for of in [Payload::Dropped, Payload::Refused] {
            let request = jobs.ask(AT, 1, false).unwrap();
            assert!(jobs.fail(request, of));
            assert_eq!(news(&mut jobs), [of]);
            assert_eq!(jobs.asked_counts(), [0, 0]);
        }
        // Refused for good, at any generation, until the world goes.
        jobs.abandon();
        assert_eq!(jobs.ask(AT, 2, false), None);
        assert_eq!((news(&mut jobs), jobs.refused_count()), (vec![Payload::Refused], 1));
        jobs.clear();
        assert!(jobs.ask(AT, 2, false).is_some());
    }

    // `TERRAIN-35`: an undo drops the work, and each asker hears of it, in key order.
    #[test]
    fn abandoned_requests_and_payloads_are_news() {
        let mut jobs = PayloadJobs::default();
        let held = jobs.ask((1, 1), 4, false).unwrap();
        jobs.finish(Built(held));
        news(&mut jobs);
        for at in [(3, 1), (0, 2)] {
            jobs.ask(at, 4, false);
        }
        jobs.abandon();
        let mut out = Vec::new();
        jobs.take_news(&mut out);
        assert_eq!(out, [(0, 2), (1, 1), (3, 1)].map(|at| (at, Payload::Dropped)));
        assert_eq!((jobs.asked_counts()[1], jobs.held_count()), (0, 0));
    }

    // `TERRAIN-111`: a job dropped with an undo or a world ends late, when its patch was asked for
    // again: the newer request and its payload stay as they are.
    #[test]
    fn a_dropped_job_that_ends_late_touches_no_newer_request() {
        for case in 0..8 {
            let [abandoned, finished, newer_ended] = [1, 2, 4].map(|bit| case & bit != 0);
            let mut jobs = PayloadJobs::default();
            let dropped = jobs.ask(AT, 4, false).unwrap();
            if abandoned { jobs.abandon() } else { jobs.clear() }
            news(&mut jobs);
            let newer = jobs.ask(AT, 4, false).unwrap();
            if newer_ended {
                jobs.finish(Built(newer));
                news(&mut jobs);
            }
            if finished {
                jobs.finish(Built(dropped));
            } else {
                assert!(!jobs.fail(dropped, Payload::Dropped), "case {case}");
            }
            assert!(news(&mut jobs).is_empty(), "case {case}");
            assert_eq!(jobs.is_asked(AT), !newer_ended, "case {case}");
            assert_eq!(jobs.take(AT, 4).is_some(), newer_ended, "case {case}");
        }
    }

    // Whatever happens in whatever order, an asker that asks again on `Dropped` is never left
    // waiting: with no news and no payload its request stands, and a job runs for its patch.
    #[test]
    fn no_asker_waits_for_nothing() {
        use crate::simulation::parcels::hash::mix;
        for seed in 0..200_u64 {
            let mut jobs = PayloadJobs::default();
            let mut started: Vec<PayloadRequest<u64>> = Vec::new();
            let (mut generation, mut waits) = (1, [false; 3]);
            for step in 0..120_u64 {
                let roll = mix(seed << 32 | step);
                let (act, k) = (roll % 8, (roll >> 8) as usize % 3);
                let at = (k, 0);
                match act {
                    0..=2 if !waits[k] => {
                        started.extend(jobs.ask(at, generation, roll & 1 << 20 != 0));
                        waits[k] = true;
                    }
                    3 | 4 if !started.is_empty() => {
                        let request = started.remove((roll >> 16) as usize % started.len());
                        if act == 3 {
                            jobs.finish(Built(request));
                        } else {
                            jobs.fail(request, Payload::Dropped);
                        }
                    }
                    5 => generation += 1,
                    6 => jobs.drop_stale(|_| generation),
                    7 if roll & 7 << 24 == 0 => jobs.abandon(),
                    _ => {}
                }
                let mut heard = Vec::new();
                jobs.take_news(&mut heard);
                for (at, news) in heard {
                    waits[at.0] = news == Payload::Ready;
                    if news == Payload::Ready && roll & 1 << 28 == 0 {
                        // Built from it, or stale by now and asked for again later.
                        jobs.take(at, generation);
                        waits[at.0] = false;
                    }
                }
                for (k, &waits) in waits.iter().enumerate() {
                    let at = (k, 0);
                    let runs = jobs.running.get(&at).is_some_and(|job| started.contains(job));
                    assert!(
                        !waits || jobs.held.contains_key(&at) || jobs.is_asked(at) && runs,
                        "seed {seed} step {step}: patch {k} waits for nothing"
                    );
                }
            }
        }
    }
}
