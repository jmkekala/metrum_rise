// SPDX-License-Identifier: GPL-3.0-or-later

//! The job that finds the street lights and road signs standing in a yard's entrance their free
//! places (`clear_poles.gd`, `ROAD-60`): one road chunk at a time on the background pool, from the
//! published surface it shares, so neither a frame nor the core waits for it.

use super::*;
use crate::nodes::sim::core::SurfaceView;
use crate::simulation::network::render::road::road_signs::sign_slide_m;
use std::sync::Weak;

// How far along its kerb a street light may move out of a yard's entrance.
const LIGHT_SLIDE_M: f32 = 12.0;

#[derive(Default)]
struct Job {
    running: bool,
    // The checked chunk with its lights and signs, five floats each as in its payload.
    found: Option<(Vector2i, [Vec<f32>; 2])>,
}

/// Holds road chunks' poles against the published ground, one chunk at a time.
#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct PoleClearer {
    snapshot: Arc<RwLock<RenderSnapshot>>,
    async_jobs: Arc<super::async_jobs::AsyncJobs>,
    job: Arc<Mutex<Job>>,
    // The surface each chunk was last checked against.
    seen: HashMap<Vector2i, Weak<SurfaceView>>,
}

#[godot_api(secondary)]
impl SimulationNode {
    /// A checker of road chunks' poles for `clear_poles.gd`.
    #[func]
    pub fn get_pole_clearer(&self) -> Gd<PoleClearer> {
        Gd::from_object(PoleClearer {
            snapshot: Arc::clone(&self.snapshot),
            async_jobs: Arc::clone(&self.async_jobs),
            job: Arc::default(),
            seen: HashMap::new(),
        })
    }
}

#[godot_api]
impl PoleClearer {
    /// Starts checking chunk `key`'s `lights` and `signs`, in their payload's form from `origin`.
    /// Not while another check runs or waits to be taken, nor when the ground is the one the chunk
    /// was last checked against, unless its poles are `fresh`. False if none started. `O(1)`.
    #[func]
    pub fn check(
        &mut self,
        key: Vector2i,
        origin: Vector3,
        lights: PackedFloat32Array,
        signs: PackedFloat32Array,
        fresh: bool,
    ) -> bool {
        let Some(surface) = self.snapshot.read().unwrap().queries.surface.clone() else {
            return false;
        };
        let source = Arc::downgrade(&surface);
        if !fresh && self.seen.get(&key).is_some_and(|seen| seen.ptr_eq(&source)) {
            return false;
        }
        {
            let mut job = self.job.lock().unwrap();
            if job.running || job.found.is_some() {
                return false;
            }
            job.running = true;
        }
        self.seen.insert(key, source);
        let (lights, signs) = (lights.to_vec(), signs.to_vec());
        let shared = Arc::clone(&self.job);
        self.async_jobs.spawn(move || {
            let lights = cleared(&surface, origin, lights, &[], |_| LIGHT_SLIDE_M);
            let signs = cleared(&surface, origin, signs, &lights, sign_slide_m);
            let mut job = shared.lock().unwrap();
            job.running = false;
            job.found = Some((key, [lights, signs]));
        });
        true
    }

    /// The finished check, once: the chunk's key, its lights and its signs. Empty when none is.
    #[func]
    pub fn take(&mut self) -> VarArray {
        let found = self.job.lock().unwrap().found.take();
        found.map_or_else(VarArray::new, |(key, [lights, signs])| {
            varray![
                key,
                &PackedFloat32Array::from(lights),
                &PackedFloat32Array::from(signs)
            ]
        })
    }
}

// `rows` of five floats from `origin`, those in a yard's entrance moved along the kerb at most
// `slide_m` of their kind and clear of `poles`' rows.
fn cleared(
    surface: &SurfaceView,
    origin: Vector3,
    mut rows: Vec<f32>,
    poles: &[f32],
    slide_m: impl Fn(u8) -> f32,
) -> Vec<f32> {
    let place = |row: &[f32; 5]| origin + Vector3::new(row[0], row[1], row[2]);
    let placed: Vec<_> = (rows.as_chunks::<5>().0.iter())
        .map(|row| (place(row), row[3], slide_m(row[4] as u8)))
        .collect();
    let poles: Vec<_> = (poles.as_chunks::<5>().0.iter())
        .map(|row| Vector2::new(origin.x + row[0], origin.z + row[2]))
        .collect();
    let places = surface.clear_poles(&placed, &poles);
    for ((row, had), now) in rows.as_chunks_mut::<5>().0.iter_mut().zip(placed).zip(places) {
        if now != had.0 {
            let local = now - origin;
            row[..3].copy_from_slice(&[local.x, local.y, local.z]);
        }
    }
    rows
}
