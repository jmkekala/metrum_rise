// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `contract` that other test modules use too.

use std::path::PathBuf;

pub(super) fn cache_dir() -> PathBuf {
    std::env::var_os("METRUM_PERF_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/perf-contract"))
}

pub(super) fn residents() -> u32 {
    std::env::var("METRUM_PERF_RESIDENTS")
        .unwrap_or_else(|_| "10000".into())
        .parse()
        .expect("METRUM_PERF_RESIDENTS must be an integer")
}

// Runtime guard: the ignored check must still compile in a debug test build.
#[allow(clippy::assertions_on_constants)]
pub(super) fn timing_mode() {
    assert!(
        !cfg!(debug_assertions),
        "performance contracts require --release"
    );
    // Ignored library tests bypass GDExtension startup. Honor explicit debug-channel
    // requests so short phase diagnostics can use the existing funding/search traces.
    crate::debug::init();
    // Full-book fingerprints are correctness oracles, not gameplay work. Targeted regression
    // tests retain them; this serialized manual runner disables only that extra test work.
    crate::simulation::economy::demand::VERIFY_LIVE_PASSES
        .store(false, std::sync::atomic::Ordering::Relaxed);
    // So are the operational hour's whole-city consistency checks (`SIM-02-K`).
    crate::debug::work::set_city_checks(false);
}
