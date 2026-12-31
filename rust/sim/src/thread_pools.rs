// SPDX-License-Identifier: GPL-3.0-or-later

//! Rayon pools whose workers the extension joins before Godot unloads it (`CODE-17`).
//!
//! A thread still running extension code when Godot unloads the library executes unmapped
//! code and crashes the process. Rayon never stops its global pool, and dropping a
//! [`rayon::ThreadPool`] only tells its workers to exit, so the extension uses neither:
//!
//! - [`JoinedPool`] is a Rayon pool that joins its workers when dropped.
//! - Two pools replace the global pool, each sized like it and built on first use, in the game
//!   and in test binaries alike. The shared pool runs the work a caller waits for: threads
//!   outside every Rayon pool (Godot's main thread and `WorkerThreadPool`, the simulation
//!   thread, test threads) enter it through [`install`], and code already on a pool worker
//!   stays in that pool. The background pool runs the work nobody waits for in a frame
//!   ([`spawn`]): pure jobs such as the routing hierarchy rebuild, the undo record's kept
//!   terrain tiles, deferred frees and payload jobs.
//! - They share no worker (`TERRAIN-07-E` round 3). An entry waits for a free worker, and a
//!   worker waiting in a join runs whatever it steals, so on one pool a road tool pose, a
//!   commit or an undo waited behind a routing rebuild of tens of milliseconds.
//! - [`disable_global_pool`] runs when the extension loads, so work that bypasses the entry
//!   points panics where it starts instead of starting threads nobody joins. [`stop`] waits
//!   for work in flight and joins both pools' workers before the library unloads.

use std::cell::Cell;
use std::ops::Deref;
use std::sync::{PoisonError, RwLock, RwLockReadGuard};
use std::thread::JoinHandle;

use rayon::{ThreadPool, ThreadPoolBuildError, ThreadPoolBuilder};

#[cfg(any(test, feature = "test-support"))]
use crate::simulation::economy::definitions::{TestEconomy, stand_on_test_economy, test_economy};

/// A Rayon pool that joins its worker threads when dropped.
pub struct JoinedPool {
    // Field order is the shutdown order: dropping the pool tells its workers to finish their
    // queued and spawned work and exit, then `_workers` joins them.
    pool: ThreadPool,
    _workers: Workers,
}

struct Workers(Vec<JoinHandle<()>>);

impl Drop for Workers {
    fn drop(&mut self) {
        // A worker's panic already aborted the process (Rayon's default panic handling).
        for worker in self.0.drain(..) {
            let _ = worker.join();
        }
    }
}

impl JoinedPool {
    /// Builds `builder`'s pool on threads that this value joins, keeping its names and sizes.
    pub fn build(builder: ThreadPoolBuilder) -> Result<Self, ThreadPoolBuildError> {
        let mut workers = Workers(Vec::new());
        // If a spawn fails, Rayon has already told the started workers to exit and `workers`
        // joins them on the early return.
        let pool = builder
            .spawn_handler(|thread| {
                let mut spawn = std::thread::Builder::new();
                if let Some(name) = thread.name() {
                    spawn = spawn.name(name.to_owned());
                }
                if let Some(size) = thread.stack_size() {
                    spawn = spawn.stack_size(size);
                }
                workers.0.push(spawn.spawn(|| thread.run())?);
                Ok(())
            })
            .build()?;
        Ok(Self {
            pool,
            _workers: workers,
        })
    }
}

impl Deref for JoinedPool {
    type Target = ThreadPool;

    fn deref(&self) -> &ThreadPool {
        &self.pool
    }
}

enum State {
    // No entry has run yet: an editor session that never simulates starts no threads.
    Idle,
    Running(JoinedPool),
    // Joined: later installs run on the caller and spawns go to Rayon's global pool, which
    // the extension has disabled, so no thread starts after the join.
    Stopped,
}

/// Which of the extension's pools a worker belongs to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    /// The pool the frame and the simulation step use.
    Shared,
    /// The pool of the jobs that run beside them.
    Background,
}

thread_local! {
    // Set on each extension pool worker when it starts; read by `on_pool_worker` and by a
    // pool's own spawns.
    static ROLE: Cell<Option<Role>> = const { Cell::new(None) };
}

/// One of the extension's pools, built on first use and joined by [`SharedPool::stop`].
struct SharedPool {
    state: RwLock<State>,
    role: Role,
    builder: fn() -> ThreadPoolBuilder,
}

impl SharedPool {
    const fn new(role: Role, builder: fn() -> ThreadPoolBuilder) -> Self {
        Self {
            state: RwLock::new(State::Idle),
            role,
            builder,
        }
    }

    fn stop(&self) {
        // The write lock waits for every `install` in flight; dropping the pool then waits for
        // spawned jobs, which hold Rayon's terminate count, and joins the workers.
        let state = std::mem::replace(
            &mut *self.state.write().unwrap_or_else(PoisonError::into_inner),
            State::Stopped,
        );
        drop(state);
    }

    // `None` when the caller already is a worker of some Rayon pool. The guard is held for the
    // whole entry, so `stop` cannot join the workers under it.
    fn entry(&self) -> Option<RwLockReadGuard<'_, State>> {
        if rayon::current_thread_index().is_some() {
            return None;
        }
        Some(self.started())
    }

    // The state, the pool built first if no entry has run yet.
    fn started(&self) -> RwLockReadGuard<'_, State> {
        let read = || self.state.read().unwrap_or_else(PoisonError::into_inner);
        let state = read();
        if !matches!(*state, State::Idle) {
            return state;
        }
        drop(state);
        {
            let mut state = self.state.write().unwrap_or_else(PoisonError::into_inner);
            // Rechecked under the lock: another entry or `stop` may have run since.
            if matches!(*state, State::Idle) {
                let pool = JoinedPool::build((self.builder)());
                *state = State::Running(pool.expect("the extension's thread pools must start"));
            }
        }
        read()
    }

    fn install<R: Send>(&self, op: impl FnOnce() -> R + Send) -> R {
        match self.entry().as_deref() {
            Some(State::Running(pool)) => pool.install(op),
            _ => op(),
        }
    }

    // Queues `op` on this pool from any thread of the extension. Its own workers queue without
    // the lock, so a job never waits for `stop`, which waits for the jobs.
    fn spawn(&self, op: impl FnOnce() + Send + 'static) {
        let foreign = || ROLE.get().is_none() && rayon::current_thread_index().is_some();
        // A worker of a pool outside the extension (a test's own pool) queues on that pool.
        if ROLE.get() == Some(self.role) || foreign() {
            return rayon::spawn(op);
        }
        match &*self.started() {
            State::Running(pool) => pool.spawn(op),
            // After `stop`, Rayon's global pool refuses it.
            _ => rayon::spawn(op),
        }
    }
}

// Each sized like the global pool they replace: Rayon's builder reads RAYON_NUM_THREADS, else
// one thread per logical CPU.
static SHARED: SharedPool = SharedPool::new(Role::Shared, || {
    ThreadPoolBuilder::new()
        .thread_name(|index| format!("metrum-{index}"))
        .start_handler(|_| ROLE.set(Some(Role::Shared)))
});
static BACKGROUND: SharedPool = SharedPool::new(Role::Background, || {
    ThreadPoolBuilder::new()
        .thread_name(|index| format!("metrum-bg-{index}"))
        .start_handler(|_| ROLE.set(Some(Role::Background)))
});

// The pools of the tests on another economy catalog than the shipped one: a worker that starts
// there stands on it, so the choice of a test thread reaches every worker its work can run on,
// nested and stolen jobs included, and no other test's (`definitions::TestEconomy`).
#[cfg(any(test, feature = "test-support"))]
macro_rules! test_economy_pool {
    ($pool:ident, $role:ident, $economy:ident, $name:literal) => {
        static $pool: SharedPool = SharedPool::new(Role::$role, || {
            ThreadPoolBuilder::new()
                .thread_name(|index| format!($name, index))
                .start_handler(|_| {
                    ROLE.set(Some(Role::$role));
                    stand_on_test_economy(TestEconomy::$economy);
                })
        });
    };
}
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(FIXTURE_SHARED, Shared, Fixture, "metrum-fixture-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(FIXTURE_BACKGROUND, Background, Fixture, "metrum-fixture-bg-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(GATED_SHARED, Shared, GatedPersonalServices, "metrum-gated-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(GATED_BACKGROUND, Background, GatedPersonalServices, "metrum-gated-bg-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(LEISURE_SHARED, Shared, LeisureTown, "metrum-leisure-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(LEISURE_BACKGROUND, Background, LeisureTown, "metrum-leisure-bg-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(CHURCHYARD_SHARED, Shared, Churchyard, "metrum-churchyard-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(CHURCHYARD_BACKGROUND, Background, Churchyard, "metrum-churchyard-bg-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(MIXED_SHARED, Shared, MixedJobs, "metrum-mixed-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(MIXED_BACKGROUND, Background, MixedJobs, "metrum-mixed-bg-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(GOODS_SHARED, Shared, GoodsBarber, "metrum-goods-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(GOODS_BACKGROUND, Background, GoodsBarber, "metrum-goods-bg-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(SCHOOL_SHARED, Shared, SchoolTown, "metrum-school-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(SCHOOL_BACKGROUND, Background, SchoolTown, "metrum-school-bg-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(WHOLE_SHARED, Shared, WholeTown, "metrum-whole-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(WHOLE_BACKGROUND, Background, WholeTown, "metrum-whole-bg-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(PLAIN_SHARED, Shared, PlainJobs, "metrum-plain-{}");
#[cfg(any(test, feature = "test-support"))]
test_economy_pool!(PLAIN_BACKGROUND, Background, PlainJobs, "metrum-plain-bg-{}");

// The pool of `role` for the calling thread's work.
fn pool(role: Role) -> &'static SharedPool {
    #[cfg(any(test, feature = "test-support"))]
    match (test_economy(), role) {
        (TestEconomy::Shipped, _) => {}
        (TestEconomy::Fixture, Role::Shared) => return &FIXTURE_SHARED,
        (TestEconomy::Fixture, Role::Background) => return &FIXTURE_BACKGROUND,
        (TestEconomy::GatedPersonalServices, Role::Shared) => return &GATED_SHARED,
        (TestEconomy::GatedPersonalServices, Role::Background) => return &GATED_BACKGROUND,
        (TestEconomy::LeisureTown, Role::Shared) => return &LEISURE_SHARED,
        (TestEconomy::LeisureTown, Role::Background) => return &LEISURE_BACKGROUND,
        (TestEconomy::Churchyard, Role::Shared) => return &CHURCHYARD_SHARED,
        (TestEconomy::Churchyard, Role::Background) => return &CHURCHYARD_BACKGROUND,
        (TestEconomy::MixedJobs, Role::Shared) => return &MIXED_SHARED,
        (TestEconomy::MixedJobs, Role::Background) => return &MIXED_BACKGROUND,
        (TestEconomy::GoodsBarber, Role::Shared) => return &GOODS_SHARED,
        (TestEconomy::GoodsBarber, Role::Background) => return &GOODS_BACKGROUND,
        (TestEconomy::SchoolTown, Role::Shared) => return &SCHOOL_SHARED,
        (TestEconomy::SchoolTown, Role::Background) => return &SCHOOL_BACKGROUND,
        (TestEconomy::WholeTown, Role::Shared) => return &WHOLE_SHARED,
        (TestEconomy::WholeTown, Role::Background) => return &WHOLE_BACKGROUND,
        (TestEconomy::PlainJobs, Role::Shared) => return &PLAIN_SHARED,
        (TestEconomy::PlainJobs, Role::Background) => return &PLAIN_BACKGROUND,
    }
    match role {
        Role::Shared => &SHARED,
        Role::Background => &BACKGROUND,
    }
}

/// Whether the calling thread is a worker of one of the extension's pools. Such a thread must
/// never block on work it did not start: a worker waiting in a join runs whatever it steals, so
/// the work it would wait for, or a part of it, may lie lower on its own stack or on another
/// blocked worker's ([`crate::simulation::core::pure_job`]). O(1).
pub fn on_pool_worker() -> bool {
    ROLE.get().is_some()
}

/// Runs `op` in the shared pool and returns its result, as Rayon runs work that a thread
/// outside every pool submits to the global pool: the caller blocks and does not steal other
/// work. Runs inline when the caller already is a Rayon worker, or after [`stop`].
pub fn install<R: Send>(op: impl FnOnce() -> R + Send) -> R {
    pool(Role::Shared).install(op)
}

/// Runs `op` in the background pool and returns its result: [`install`] for work that belongs
/// there, a pure job its owner finishes. Runs inline when the caller already is a Rayon worker,
/// or after [`stop`].
pub fn install_background<R: Send>(op: impl FnOnce() -> R + Send) -> R {
    pool(Role::Background).install(op)
}

/// `f` over `items`, results in the order of `items`: on the calling thread when `work` (the
/// caller's count of the work, at most `items.len()`) is under `pool_from`, else in the shared
/// pool ([`install`]) by `par_iter`. One function, two drivers, the same results: for short
/// work a hand-over to sleeping workers costs more than it saves (`PARCEL-39` round PF4,
/// `docs/parcels.md` 20.32). `O(n)` calls of `f`, as `par_iter` makes.
pub fn map_short_on_caller<T: Sync, R: Send>(
    items: &[T],
    work: usize,
    pool_from: usize,
    f: impl Fn(&T) -> R + Sync + Send,
) -> Vec<R> {
    use rayon::prelude::*;
    if work < pool_from {
        return items.iter().map(f).collect();
    }
    install(|| items.par_iter().map(f).collect())
}

/// Queues `op` on the background pool without waiting for it, from any thread of the extension
/// (a worker of a test's own pool queues it there); [`stop`] waits for it to finish.
#[track_caller]
pub fn spawn(op: impl FnOnce() + Send + 'static) {
    #[cfg(any(test, feature = "test-support"))]
    let op = spans::recorded(op, std::panic::Location::caller());
    pool(Role::Background).spawn(op);
}

/// Queues `op` on the shared pool without waiting for it: work whose owner joins it later in the
/// same frame, off the frame's own thread meanwhile (the road tool's footprint hue, `ROAD-123`
/// round HF2), so it must not wait behind the background pool's long jobs. [`stop`] waits for it.
pub fn spawn_shared(op: impl FnOnce() + Send + 'static) {
    pool(Role::Shared).spawn(op);
}

/// When each spawned job ran, for benchmarks that place a frame's stall against the background
/// work beside it (`TERRAIN-07-E` round 3). Off until a benchmark turns it on.
#[cfg(any(test, feature = "test-support"))]
pub mod spans {
    use std::panic::Location;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, PoisonError};
    use std::time::Instant;

    /// One spawned job: where it was spawned, when it started and ended.
    pub(crate) type Span = (&'static Location<'static>, Instant, Instant);

    static RECORDING: AtomicBool = AtomicBool::new(false);
    static SPANS: Mutex<Vec<Span>> = Mutex::new(Vec::new());
    static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

    /// Milliseconds from the first [`start`] (or call) in this process to `at`, so a benchmark
    /// prints its stages and the recorded jobs on one clock.
    pub fn ms(at: Instant) -> f64 {
        let epoch = *EPOCH.get_or_init(Instant::now);
        at.saturating_duration_since(epoch).as_secs_f64() * 1000.0
    }

    pub(super) fn recorded(
        op: impl FnOnce() + Send + 'static,
        at: &'static Location<'static>,
    ) -> impl FnOnce() + Send + 'static {
        let recording = RECORDING.load(Ordering::Relaxed);
        move || {
            let started = Instant::now();
            op();
            if recording {
                let span = (at, started, Instant::now());
                SPANS
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(span);
            }
        }
    }

    /// Records the jobs spawned from now on, dropping any recorded before.
    pub fn start() {
        ms(Instant::now());
        SPANS.lock().unwrap_or_else(PoisonError::into_inner).clear();
        RECORDING.store(true, Ordering::Relaxed);
    }

    /// The jobs recorded so far that have ended, in end order.
    pub fn take() -> Vec<Span> {
        std::mem::take(&mut *SPANS.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Waits for the pools' work in flight, then joins their workers. Called once before the
/// extension unloads, after the nodes that submit work have been freed. The shared pool goes
/// first: its workers may still queue background work, and no background job enters it.
pub fn stop() {
    SHARED.stop();
    BACKGROUND.stop();
}

/// Spends Rayon's one-time global pool initialization on a pool that cannot start. Every
/// later use of the global pool then panics with "The global thread pool has not been
/// initialized.", which turns work started outside [`install`]/[`spawn`] into a panic at its
/// call site instead of threads that keep running extension code after the library unloads.
/// Returns false when the global pool already existed and so stays usable.
pub fn disable_global_pool() -> bool {
    let mut refused = false;
    let built = ThreadPoolBuilder::new()
        .num_threads(1)
        .spawn_handler(|_| {
            refused = true;
            Err(std::io::Error::other(
                "the extension runs Rayon work in its shared pool",
            ))
        })
        .build_global();
    // The handler only runs while no global pool exists.
    built.is_err() && refused
}

pub mod lane;

#[cfg(test)]
mod entry_gate;

#[cfg(test)]
mod tests {
    use super::{JoinedPool, Role, SharedPool};
    use rayon::ThreadPoolBuilder;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex};

    // Each test pool counts its own live workers through its start and exit handlers.
    static SHARED_LIVE: AtomicUsize = AtomicUsize::new(0);
    static JOINED_LIVE: AtomicUsize = AtomicUsize::new(0);

    fn counted(name: &'static str, live: &'static AtomicUsize) -> ThreadPoolBuilder {
        ThreadPoolBuilder::new()
            .num_threads(3)
            .thread_name(move |index| format!("{name}-{index}"))
            .start_handler(move |_| {
                live.fetch_add(1, Ordering::SeqCst);
            })
            // The last thing a worker does in Rayon's loop, after its last job.
            .exit_handler(move |_| {
                live.fetch_sub(1, Ordering::SeqCst);
            })
    }

    // Spawned jobs that wait until `open` is called, so all of them are still queued or
    // running when the pool is dropped.
    struct Gate(Arc<(Mutex<bool>, Condvar)>);

    impl Gate {
        fn new() -> Self {
            Self(Arc::new((Mutex::new(false), Condvar::new())))
        }

        fn job(&self, ran: &Arc<AtomicUsize>) -> impl FnOnce() + Send + 'static {
            let (gate, ran) = (Arc::clone(&self.0), Arc::clone(ran));
            move || {
                let (open, wake) = &*gate;
                drop(
                    wake.wait_while(open.lock().unwrap(), |open| !*open)
                        .unwrap(),
                );
                ran.fetch_add(1, Ordering::SeqCst);
            }
        }

        fn open(&self) {
            *self.0.0.lock().unwrap() = true;
            self.0.1.notify_all();
        }
    }

    fn worker_name() -> Option<String> {
        std::thread::current().name().map(str::to_owned)
    }

    // Rayon's own drop only signals the workers. A joined pool returns from drop after every
    // worker has run its spawned work and left Rayon's loop.
    #[test]
    fn dropping_a_joined_pool_waits_for_spawned_work_and_every_worker() {
        let pool = JoinedPool::build(counted("joined-test", &JOINED_LIVE)).unwrap();
        let name = pool.install(worker_name);
        assert!(name.is_some_and(|name| name.starts_with("joined-test-")));
        let (gate, ran) = (Gate::new(), Arc::new(AtomicUsize::new(0)));
        for _ in 0..16 {
            pool.spawn(gate.job(&ran));
        }
        gate.open();
        drop(pool);
        assert_eq!(ran.load(Ordering::SeqCst), 16);
        assert_eq!(JOINED_LIVE.load(Ordering::SeqCst), 0);
    }

    // Round PF4: short work runs on the calling thread, long work in the shared pool, and both
    // give the same results in the same order.
    #[test]
    fn short_work_stays_on_the_calling_thread_with_the_same_results() {
        let items: Vec<u64> = (0..64).map(|i| i * 0x9E37_79B9 % 1_000_003).collect();
        let f = |&i: &u64| (i * i) ^ (i >> 3);
        let want: Vec<u64> = items.iter().map(f).collect();
        let caller = std::thread::current().id();
        let short = super::map_short_on_caller(&items, 15, 16, |i| {
            (f(i), std::thread::current().id())
        });
        assert!(short.iter().all(|&(_, thread)| thread == caller));
        assert_eq!(short.iter().map(|s| s.0).collect::<Vec<_>>(), want);
        let pooled = super::map_short_on_caller(&items, 16, 16, |i| {
            (f(i), rayon::current_thread_index())
        });
        assert!(pooled.iter().all(|&(_, index)| index.is_some()));
        assert_eq!(pooled.iter().map(|s| s.0).collect::<Vec<_>>(), want);
    }

    // A test thread on the fixture economy catalog takes it into both pools: into `install`, its
    // nested jobs on every worker and spawned work; other threads' entries keep the shipped one.
    #[test]
    fn a_fixture_tests_catalog_reaches_every_worker_of_its_pools() {
        use crate::simulation::economy::definitions::{
            fixture_economy_catalog, load_runtime_economy_catalog,
        };
        let loaded = || load_runtime_economy_catalog().unwrap();
        let shipped = loaded();
        let fixture = fixture_economy_catalog().unwrap();
        assert!(!Arc::ptr_eq(&shipped, &fixture));
        let on_every_worker = |workers: Vec<Arc<_>>, catalog: &Arc<_>| {
            workers.len() > 1 && workers.iter().all(|worker| Arc::ptr_eq(worker, catalog))
        };
        assert!(Arc::ptr_eq(&super::install(loaded), &fixture));
        assert!(Arc::ptr_eq(&super::install_background(loaded), &fixture));
        let shared = super::install(|| rayon::broadcast(|_| loaded()));
        assert!(on_every_worker(shared, &fixture));
        let background = super::install_background(|| rayon::broadcast(|_| loaded()));
        assert!(on_every_worker(background, &fixture));
        let (send, receive) = std::sync::mpsc::channel();
        super::install(move || super::spawn(move || send.send(loaded()).unwrap()));
        assert!(Arc::ptr_eq(&receive.recv().unwrap(), &fixture));
        let elsewhere = std::thread::spawn(move || {
            super::install(|| rayon::broadcast(|_| loaded()))
        });
        assert!(on_every_worker(elsewhere.join().unwrap(), &shipped));
    }

    #[test]
    fn shared_pool_starts_on_first_entry_and_stop_joins_it() {
        let shared = SharedPool::new(Role::Shared, || counted("shared-test", &SHARED_LIVE));
        assert_eq!(SHARED_LIVE.load(Ordering::SeqCst), 0);
        let (name, nested, threads) = shared.install(|| {
            // A worker's own entry stays on that worker.
            let nested = shared.install(worker_name);
            (worker_name(), nested, rayon::current_num_threads())
        });
        assert!(
            name.as_ref()
                .is_some_and(|name| name.starts_with("shared-test-"))
        );
        assert_eq!(nested, name);
        assert_eq!(threads, 3);
        // A worker of another pool stays on its own pool too.
        let other = JoinedPool::build(ThreadPoolBuilder::new().num_threads(1)).unwrap();
        assert_eq!(
            other.install(|| shared.install(rayon::current_num_threads)),
            1
        );

        let (gate, ran) = (Gate::new(), Arc::new(AtomicUsize::new(0)));
        for _ in 0..16 {
            shared.spawn(gate.job(&ran));
        }
        gate.open();
        shared.stop();
        assert_eq!(ran.load(Ordering::SeqCst), 16);
        assert_eq!(SHARED_LIVE.load(Ordering::SeqCst), 0);
        // Stopped: entries run on the caller and start no pool.
        assert_eq!(shared.install(rayon::current_thread_index), None);
        assert_eq!(SHARED_LIVE.load(Ordering::SeqCst), 0);
    }
}
