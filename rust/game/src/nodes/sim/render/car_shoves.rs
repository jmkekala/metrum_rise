// SPDX-License-Identifier: GPL-3.0-or-later

//! Cars drawn beside their place (`TRAFFIC-53`): the player's vehicle shoved them.
//!
//! Presentation state only, like [`super::car_visual`]: never saved and never read by the
//! simulation. Drive mode says each frame which drawn cars stand how far off and turned by how much,
//! and reads back where the simulation has them. The agents' frame job moves their rows once the
//! frame's cars are recorded and before the trains follow, so trailers, shadows, lamps and sounds go
//! with them.

use super::car_visual::CarVisualSmoother;
use glam::Vec3;

/// How far round the player the drawn cars are listed, metres.
const NEAR_M: f32 = 30.0;

/// One drawn car off its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shove {
    /// Its render ID.
    pub(crate) id: i64,
    /// Metres from its place.
    pub(crate) offset: Vec3,
    /// Turned by this about the vertical, radians, as Godot's yaw.
    pub(crate) yaw: f32,
    /// Leaning by this on its springs to its right and forwards, radians.
    pub(crate) lean: [f32; 2],
}

/// What drive mode asks of a frame and what the frame answers.
#[derive(Default)]
pub(crate) struct CarShoves {
    /// The shoved cars, a handful.
    pub(crate) shoves: Vec<Shove>,
    /// The player's vehicle; `None` lists no cars.
    pub(crate) player: Option<Vec3>,
    /// Those of `shoves` that are drawn: the ID, where the car would stand and its unit forward.
    pub(crate) places: Vec<(i64, Vec3, Vec3)>,
    /// The drawn cars near the player: where they are drawn and their render IDs.
    pub(crate) near: Vec<(Vec3, i64)>,
}

impl CarShoves {
    /// Takes the next frame's questions, keeping the storage. `O(shoves)`.
    pub(crate) fn ask(&mut self, of: &Self) {
        self.shoves.clone_from(&of.shoves);
        self.player = of.player;
    }

    /// Takes a finished frame's answers. `O(shoves + cars near the player)`.
    pub(crate) fn take_answers(&mut self, of: &Self) {
        self.places.clone_from(&of.places);
        self.near.clone_from(&of.near);
    }

    /// Moves the shoved cars' rows and lists those near the player. Nothing without a player; else
    /// `O(drawn cars)` for the list and the shoved cars' buckets.
    pub(crate) fn apply(&mut self, cars: &mut CarVisualSmoother) {
        self.places.clear();
        self.near.clear();
        cars.shove(&self.shoves, &mut self.places);
        if let Some(player) = self.player {
            cars.list_near(player, NEAR_M, &mut self.near);
        }
    }

    /// The car drawn at `at`, to a hand's breadth. `O(cars near the player)`.
    pub(crate) fn car_at(&self, at: Vec3) -> Option<i64> {
        self.near.iter().map(|&(place, id)| (place.distance_squared(at), id))
            .filter(|&(far, _)| far < 0.01)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id)
    }
}
