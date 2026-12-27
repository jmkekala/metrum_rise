// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(missing_docs)]
//! Godot camera node for RTS-style controls.
//!
//! Provides orbit, pan, and zoom functionality tailored for city simulation.

use crate::nodes::sim::render::stream::view::CameraSample;
use crate::nodes::simulation_node::SimulationNode;
use crate::simulation::save::SavedCameraState;
use godot::classes::camera_3d::ProjectionType;
use godot::classes::{Camera3D, ICamera3D};
use godot::prelude::*;

mod motion;

use glam::DVec2;
use motion::Motion;

const INITIAL_YAW: f32 = -0.785;
const INITIAL_PITCH: f32 = -0.785;
const INITIAL_DISTANCE_M: f32 = 400.0;
// The land whose broad shape carries the view: this many times the zoom distance around the pivot,
// between these radii in metres (`TERRAIN-102`).
const GROUND_REACH: f32 = 1.2;
const GROUND_REACH_M: (f32, f32) = (6.0, 160.0);
// The view starts to rise for ground within this share of the zoom distance of the eye.
const EYE_REACH: f32 = 0.15;
// Seconds in which the view covers 63 % of a height it has yet to follow, and the rest it skips.
const GROUND_EASE_S: f32 = 0.25;
const GROUND_SETTLED_M: f32 = 0.005;

#[derive(GodotClass)]
#[class(base=Camera3D)]
/// A third-person orbit camera controlled via WASD, MMB, and Scroll Wheel.
pub struct CameraNode {
    /// Panning speed in meters per second.
    #[export]
    speed: f32,
    /// Mouse rotation sensitivity.
    #[export]
    sensitivity: f32,
    /// Multiplier for zoom distance changes.
    #[export]
    zoom_speed: f32,
    /// Seconds for zoom to cover 95% of the requested distance change; zero is immediate.
    #[export]
    zoom_response_s: f32,
    /// Seconds for keyboard pan velocity to reach 95% of its requested speed.
    #[export]
    pan_acceleration_s: f32,
    /// Seconds for released keyboard pan velocity to fall to 5% of its previous speed.
    #[export]
    pan_braking_s: f32,
    /// Minimum allowed orbit distance.
    #[export]
    min_distance: f32,
    /// Maximum allowed orbit distance.
    #[export]
    max_distance: f32,
    /// Near clip plane in metres.
    #[export]
    near_clip_m: f32,
    /// Minimum far clip distance in metres.
    #[export]
    min_far_m: f32,
    /// Extra far clip margin beyond the current distance.
    #[export]
    far_margin_m: f32,
    /// Focus framing multiplier applied to `focus_on()`.
    #[export]
    focus_padding_mult: f32,
    /// Mouse-drag pan scale relative to current zoom distance.
    #[export]
    drag_pan_scale: f32,
    /// Minimum world-space pan step when dragging with the mouse.
    #[export]
    drag_pan_min_step: f32,
    /// Whether this camera should stay above the terrain surface.
    #[export]
    terrain_clearance_enabled: bool,
    /// Debug inspection mode: extends pitch to permit looking up from below terrain.
    debug_under_terrain_enabled: bool,
    /// Minimum focus-point clearance above terrain in metres.
    #[export]
    terrain_pivot_clearance_m: f32,
    /// Minimum camera-position clearance above terrain in metres.
    #[export]
    terrain_camera_clearance_m: f32,
    /// Whether to use orthographic projection for a classic "flat" look. Its accessors are named
    /// apart from `Camera3D::set_orthogonal`, the name the default setter would take: Godot 4.8
    /// refuses the duplicate member and the property would have no setter (`TOOLS-66`).
    #[export]
    #[var(get = is_orthogonal_view, set = set_orthogonal_view)]
    orthogonal: bool,

    /// The focal point the camera is looking at.
    pivot: Vector3,
    /// Horizontal rotation in radians.
    yaw: f32,
    /// Vertical rotation in radians.
    pitch: f32,
    /// Displayed/target distance and transient keyboard velocity, never saved as pending input.
    motion: Motion,
    // Keep sub-f32 pan increments at large world coordinates instead of losing them every frame.
    pan_remainder: DVec2,
    /// While true the owner moves the pivot with `follow()`; pan input ends it.
    following: bool,
    /// Cached terrain/runtime source for height sampling.
    simulation_node: Option<Gd<SimulationNode>>,

    // The pivot's height over the land, and the lift above it that keeps the eye off the ground
    // (`TERRAIN-102`): moving eases both, so shaped ground neither drops nor kicks the view.
    anchor_y: f32,
    lift_m: f32,
    ground_settling: bool,

    water_clearance_pending: bool,
    world_bounds_enabled: bool,
    // The view the streaming core measures from, published each time the camera moves
    // (`RENDER-32-F`).
    published: Option<CameraSample>,

    base: Base<Camera3D>,
}

#[godot_api]
impl ICamera3D for CameraNode {
    fn init(base: Base<Camera3D>) -> Self {
        Self {
            base,
            speed: 240.0,
            sensitivity: 0.003,
            zoom_speed: 1.2,
            zoom_response_s: 0.15,
            pan_acceleration_s: 0.10,
            pan_braking_s: 0.06,
            min_distance: 10.0,
            max_distance: 1000.0,
            near_clip_m: 0.5,
            min_far_m: 5000.0,
            far_margin_m: 1000.0,
            focus_padding_mult: 2.5,
            drag_pan_scale: 0.0025,
            drag_pan_min_step: 0.5,
            terrain_clearance_enabled: false,
            debug_under_terrain_enabled: false,
            terrain_pivot_clearance_m: 0.25,
            terrain_camera_clearance_m: 1.5,
            pivot: Vector3::new(0.0, 0.0, 0.0),
            yaw: INITIAL_YAW,
            pitch: INITIAL_PITCH,
            motion: Motion::new(INITIAL_DISTANCE_M),
            pan_remainder: DVec2::ZERO,
            following: false,
            simulation_node: None,
            orthogonal: false,
            anchor_y: 0.0,
            lift_m: 0.0,
            ground_settling: false,
            water_clearance_pending: false,
            world_bounds_enabled: false,
            published: None,
        }
    }

    fn process(&mut self, delta: f64) {
        self.advance_motion(delta);
    }

    fn ready(&mut self) {
        self.update_projection();
        self.update_camera_transform();
    }
}

#[godot_api]
impl CameraNode {
    /// Getter of the exported `orthogonal` property.
    #[func]
    fn is_orthogonal_view(&self) -> bool {
        self.orthogonal
    }

    /// Setter of the exported `orthogonal` property; the projection follows at the next update.
    #[func]
    fn set_orthogonal_view(&mut self, orthogonal: bool) {
        self.orthogonal = orthogonal;
    }

    /// Starts a new world at its centre without retaining the previous city's orbit.
    pub(crate) fn reset_for_world(&mut self, surface_height_m: f32) {
        self.restore_saved_state(SavedCameraState {
            pivot: [0.0, surface_height_m + self.terrain_pivot_clearance_m, 0.0],
            yaw: INITIAL_YAW,
            pitch: INITIAL_PITCH,
            distance: INITIAL_DISTANCE_M,
            orthogonal: self.orthogonal,
        });
    }

    /// Captures the displayed orbit, excluding pending input and transient response velocity.
    pub(crate) fn saved_state(&self) -> SavedCameraState {
        SavedCameraState {
            pivot: [self.pivot.x, self.pivot.y, self.pivot.z],
            yaw: self.yaw,
            pitch: self.pitch,
            distance: self.motion.distance(),
            orthogonal: self.orthogonal,
        }
    }

    /// Restores validated presentation state after its world has been loaded.
    pub(crate) fn restore_saved_state(&mut self, state: SavedCameraState) {
        self.pivot = Vector3::new(state.pivot[0], state.pivot[1], state.pivot[2]);
        self.yaw = state.yaw;
        // A saved debug view must still respect the active mode's pitch limits.
        self.pitch = Self::clamp_pitch(state.pitch, self.debug_under_terrain_enabled);
        let distance = if self.world_bounds_enabled {
            state.distance.clamp(self.min_distance, self.max_distance)
        } else {
            state.distance
        };
        self.motion = Motion::new(distance);
        self.pan_remainder = DVec2::ZERO;
        self.following = false;
        self.orthogonal = state.orthogonal;
        self.update_projection();
        self.anchor_y = self.pivot.y;
        self.lift_m = 0.0;
        self.ground_settling = false;
        // The saved pivot already includes terrain clearance. Applying it directly preserves
        // the view and avoids a terrain callback into the SimulationNode still finishing load.
        self.apply_camera_transform(self.camera_offset());
        // Load is still binding SimulationNode; defer its height query until that bind ends.
        self.water_clearance_pending = true;
    }

    /// Recheck a saved eye against newly derived relief while load owns the simulation bind.
    pub(crate) fn clear_loaded_ground(&mut self, simulation: &SimulationNode) {
        let offset = self.camera_offset();
        if self.terrain_clearance_enabled && offset.y >= 0.0 {
            let eye = self.pivot + offset;
            let floor = simulation.camera_ground(Vector2::new(eye.x, eye.z));
            let lift = (floor + self.terrain_camera_clearance_m - eye.y).max(0.0);
            self.pivot.y += lift;
            self.lift_m += lift;
            self.apply_camera_transform(offset);
        }
    }

    /// The orbit view as `[pivot_x, pivot_y, pivot_z, yaw, pitch, distance, orthogonal]`, so a
    /// caller such as a benchmark can return to exactly this view with `set_view_state`.
    #[func]
    pub fn get_view_state(&self) -> PackedFloat32Array {
        let state = self.saved_state();
        let mut values = state.pivot.to_vec();
        values.extend([
            state.yaw,
            state.pitch,
            state.distance,
            f32::from(u8::from(state.orthogonal)),
        ]);
        PackedFloat32Array::from(values.as_slice())
    }

    /// Restores a view from `get_view_state`; false, leaving the camera unchanged, when the
    /// array is malformed or its values invalid.
    #[func]
    pub fn set_view_state(&mut self, values: PackedFloat32Array) -> bool {
        let v = values.as_slice();
        if v.len() != 7 {
            return false;
        }
        let state = SavedCameraState {
            pivot: [v[0], v[1], v[2]],
            yaw: v[3],
            pitch: v[4],
            distance: v[5],
            orthogonal: v[6] != 0.0,
        };
        if state.validate().is_err() {
            return false;
        }
        self.restore_saved_state(state);
        true
    }

    /// Return the orbit pivot so editor chrome can center its unobscured preview without changing navigation.
    #[func]
    pub fn get_focus_position(&self) -> Vector3 {
        self.pivot
    }

    /// Requests keyboard pan for the next rendered frame, relative to the current view.
    /// Call every held frame; an omitted request releases the keys and applies braking.
    #[func]
    pub fn pan(&mut self, direction: Vector3, speed_mult: f32) {
        if direction.is_finite() && speed_mult.is_finite() && direction.length_squared() > 0.0 {
            // The player takes the camera back from whatever it was following.
            self.following = false;
            let yaw_rot = Basis::from_euler(EulerOrder::YXZ, Vector3::new(0.0, self.yaw, 0.0));
            // Scale pan speed by zoom distance: faster when zoomed out, slower when close
            let zoom_factor = (self.motion.distance() / INITIAL_DISTANCE_M).max(0.1);
            let velocity =
                (yaw_rot * direction.normalized()) * self.speed * speed_mult * zoom_factor;
            self.motion
                .request_pan(DVec2::new(velocity.x.into(), velocity.z.into()));
        }
    }

    /// Stops pending zoom and keyboard motion at the displayed view, for UI capture/focus loss.
    #[func]
    pub fn cancel_motion(&mut self) {
        self.motion.cancel();
        self.pan_remainder = DVec2::ZERO;
    }

    /// Advances camera presentation once per rendered frame. Manual replay/benchmark owners
    /// must disable automatic processing before calling this. Idle frames perform no queries.
    #[func]
    pub fn advance_motion(&mut self, delta: f64) {
        if !delta.is_finite() || delta <= 0.0 {
            return;
        }
        let step = self.motion.advance(
            delta,
            self.zoom_response_s.into(),
            self.pan_acceleration_s.into(),
            self.pan_braking_s.into(),
        );
        if step.pan_offset != DVec2::ZERO || step.zoom_changed {
            let next = DVec2::new(self.pivot.x.into(), self.pivot.z.into())
                + self.pan_remainder
                + step.pan_offset;
            self.pivot.x = next.x as f32;
            self.pivot.z = next.y as f32;
            self.pan_remainder = next - DVec2::new(self.pivot.x.into(), self.pivot.z.into());
            if step.zoom_changed {
                self.update_orthographic_size();
            }
            self.move_over_ground(delta as f32);
        } else if self.ground_settling {
            self.move_over_ground(delta as f32);
        } else if self.water_clearance_pending {
            self.water_clearance_pending = false;
            if self.constrain_world_pivot() {
                self.update_camera_transform();
                return;
            }
            let offset = self.camera_offset();
            self.enforce_water_clearance(offset);
            self.apply_camera_transform(offset);
        }
    }

    /// Pans the camera on the ground plane from a screen-space drag.
    #[func]
    pub fn pan_screen(&mut self, mouse_delta: Vector2) {
        if mouse_delta.length_squared() <= 0.0 {
            return;
        }
        self.following = false;
        self.motion.stop_pan();
        self.pan_remainder = DVec2::ZERO;
        let yaw_rot = Basis::from_euler(EulerOrder::YXZ, Vector3::new(0.0, self.yaw, 0.0));
        let right = yaw_rot * Vector3::RIGHT;
        let forward = yaw_rot * Vector3::new(0.0, 0.0, -1.0);
        let pan_scale = (self.motion.distance() * self.drag_pan_scale).max(self.drag_pan_min_step);
        self.pivot -= right * mouse_delta.x * pan_scale;
        self.pivot -= forward * mouse_delta.y * pan_scale;
        // A drag has no time step of its own: the next frame eases the height.
        self.move_over_ground(0.0);
    }

    /// Rotates the camera around the focal point.
    #[func]
    pub fn orbit(&mut self, mouse_delta: Vector2) {
        if mouse_delta.length() > 0.0 {
            let delta_v = mouse_delta * self.sensitivity;
            self.yaw -= delta_v.x;
            self.pitch -= delta_v.y;
            self.pitch = Self::clamp_pitch(self.pitch, self.debug_under_terrain_enabled);
            self.turn_over_ground();
        }
    }

    /// Zooms in by `amount` wheel notches, or out when negative. A fraction of a notch is a
    /// fraction of the step, which is what a touchpad scroll or a pinch delivers. Notches
    /// accumulate on the target; the displayed distance approaches it during frame processing.
    #[func]
    pub fn zoom(&mut self, amount: f32) {
        if amount.is_finite() && amount != 0.0 {
            let distance = self.motion.target_distance() / self.zoom_speed.powf(amount);
            self.motion
                .zoom_to(distance.clamp(self.min_distance, self.max_distance));
        }
    }

    /// Immediately frames a spherical area and discards previous keyboard/zoom motion.
    #[func]
    pub fn focus_on(&mut self, center: Vector3, radius: f32) {
        self.pivot = center;
        self.cancel_motion();
        self.following = false;
        self.set_orbit_distance(radius * self.focus_padding_mult);
        self.update_camera_transform();
    }

    /// Centres the orbit on `target` and starts following. The owner calls this every frame with
    /// the followed object's drawn position; zoom and orbit keep working, and panning stops the
    /// follow (`is_following()` turns false). Terrain clearance still sets the pivot height.
    #[func]
    pub fn follow(&mut self, target: Vector3) {
        self.following = true;
        self.motion.stop_pan();
        self.pan_remainder = DVec2::ZERO;
        self.pivot = target;
        self.update_camera_transform();
    }

    /// Stops following; the camera stays where it is and panning works again.
    #[func]
    pub fn stop_follow(&mut self) {
        self.following = false;
    }

    /// Returns `true` between `follow()` and `stop_follow()`.
    #[func]
    pub fn is_following(&self) -> bool {
        self.following
    }

    /// Sets the allowed zoom-distance range for the current scene.
    #[func]
    pub fn set_distance_bounds(&mut self, min_distance: f32, max_distance: f32) {
        self.min_distance = min_distance.max(0.01);
        self.max_distance = max_distance.max(self.min_distance);
        let target = self
            .motion
            .target_distance()
            .clamp(self.min_distance, self.max_distance);
        self.set_orbit_distance(self.motion.distance());
        self.motion.zoom_to(target);
        self.update_camera_transform();
    }

    /// Sets the clip-plane and far-distance policy for the current scene.
    #[func]
    pub fn set_clip_policy(&mut self, near_clip_m: f32, min_far_m: f32, far_margin_m: f32) {
        self.near_clip_m = near_clip_m.max(0.01);
        self.min_far_m = min_far_m.max(self.near_clip_m + 1.0);
        self.far_margin_m = far_margin_m.max(0.0);
        self.update_camera_transform();
    }

    /// Sets the focus framing multiplier for `focus_on()`.
    #[func]
    pub fn set_focus_padding(&mut self, focus_padding_mult: f32) {
        self.focus_padding_mult = focus_padding_mult.max(1.0);
    }

    /// Applies the shared terrain-following policy and the application's debug orbit setting.
    #[func]
    pub fn configure_world_camera(&mut self) {
        self.terrain_clearance_enabled = true;
        self.set_debug_under_terrain_enabled(crate::debug::debug_session());
        self.update_camera_transform();
    }

    /// Keeps the gameplay focus inside the current world's horizontal extent; editors opt out.
    #[func]
    pub fn set_world_bounds_enabled(&mut self, enabled: bool) {
        self.world_bounds_enabled = enabled;
        self.update_camera_transform();
    }

    /// Extends orbit pitch for upward inspection beneath the shared terrain-following focus.
    #[func]
    pub fn set_debug_under_terrain_enabled(&mut self, enabled: bool) {
        self.debug_under_terrain_enabled = enabled;
        self.pitch = Self::clamp_pitch(self.pitch, enabled);
        self.turn_over_ground();
    }

    fn set_orbit_distance(&mut self, distance: f32) {
        self.motion
            .set_distance(distance.clamp(self.min_distance, self.max_distance));
        self.update_orthographic_size();
    }

    fn update_projection(&mut self) {
        let projection = if self.orthogonal {
            ProjectionType::ORTHOGONAL
        } else {
            ProjectionType::PERSPECTIVE
        };
        self.base_mut().set_projection(projection);
        self.update_orthographic_size();
    }

    fn update_orthographic_size(&mut self) {
        if self.orthogonal {
            let size = self.motion.distance() * 0.5;
            self.base_mut().set_size(size);
        }
    }

    fn resolve_simulation_node_if_needed(&mut self) {
        if self.simulation_node.is_some() {
            return;
        }
        let Some(parent) = self.base().get_parent() else {
            return;
        };
        self.simulation_node = parent.try_get_node_as::<SimulationNode>("SimulationNode");
    }

    fn terrain_height_at(&mut self, world_x: f32, world_z: f32) -> Option<f32> {
        if !self.terrain_clearance_enabled {
            return None;
        }
        self.resolve_simulation_node_if_needed();
        self.simulation_node.as_ref().map(|simulation| {
            simulation
                .bind()
                .camera_ground(Vector2::new(world_x, world_z))
        })
    }

    fn clamp_pitch(pitch: f32, debug_under_terrain_enabled: bool) -> f32 {
        if debug_under_terrain_enabled {
            pitch.clamp(-1.5, 1.5)
        } else {
            pitch.clamp(-1.5, -0.1)
        }
    }

    fn camera_offset(&self) -> Vector3 {
        let yaw_basis = Basis::from_euler(EulerOrder::YXZ, Vector3::new(0.0, self.yaw, 0.0));
        let pitch_basis = Basis::from_euler(EulerOrder::YXZ, Vector3::new(self.pitch, 0.0, 0.0));
        let rotation = yaw_basis * pitch_basis;

        rotation * Vector3::new(0.0, 0.0, self.motion.distance())
    }

    // Live snapshot dimensions avoid stale bounds after world replacement. O(1), no allocation.
    fn constrain_world_pivot(&mut self) -> bool {
        if !self.world_bounds_enabled {
            return false;
        }
        self.resolve_simulation_node_if_needed();
        let Some(simulation) = self.simulation_node.as_ref() else {
            return false;
        };
        let size = simulation.bind().get_terrain_world_size();
        if !size.is_finite() || size.x <= 0.0 || size.y <= 0.0 {
            return false;
        }
        let x = self.pivot.x.clamp(-size.x * 0.5, size.x * 0.5);
        let z = self.pivot.z.clamp(-size.y * 0.5, size.y * 0.5);
        let blocked_x = x != self.pivot.x;
        let blocked_z = z != self.pivot.z;
        self.pivot.x = x;
        self.pivot.z = z;
        if blocked_x {
            self.pan_remainder.x = 0.0;
        }
        if blocked_z {
            self.pan_remainder.y = 0.0;
        }
        self.motion.stop_pan_axes(blocked_x, blocked_z);
        blocked_x || blocked_z
    }

    fn update_camera_transform(&mut self) {
        self.constrain_world_pivot();
        let offset = self.camera_offset();
        let pivot = self.pivot;
        if let Some(pivot_surface_y) = self.terrain_height_at(pivot.x, pivot.z) {
            self.anchor_y = pivot_surface_y + self.terrain_pivot_clearance_m;
            self.lift_m = self.eye_lift(offset, 0.0);
            self.pivot.y = self.anchor_y + self.lift_m;
        }
        self.ground_settling = false;
        self.enforce_water_clearance(offset);
        self.water_clearance_pending = false;
        self.apply_camera_transform(offset);
    }

    // An orbit keeps the anchor and lifts the eye at once when it meets the ground.
    fn turn_over_ground(&mut self) {
        if !self.terrain_clearance_enabled || self.following {
            self.update_camera_transform();
            return;
        }
        let offset = self.camera_offset();
        self.lift_m = self.eye_lift(offset, 0.0);
        self.pivot.y = self.anchor_y + self.lift_m;
        self.enforce_water_clearance(offset);
        self.apply_camera_transform(offset);
    }

    // Moves the view over the land: the anchor eases to the broad shape of the ground the view
    // covers, the lift to what the ground around the eye asks for, and the eye never goes under
    // the ground it is over. A followed object keeps its own ground.
    fn move_over_ground(&mut self, delta: f32) {
        if !self.terrain_clearance_enabled || self.following {
            self.update_camera_transform();
            return;
        }
        self.constrain_world_pivot();
        self.resolve_simulation_node_if_needed();
        let offset = self.camera_offset();
        let reach =
            (self.motion.distance() * GROUND_REACH).clamp(GROUND_REACH_M.0, GROUND_REACH_M.1);
        let at = Vector2::new(self.pivot.x, self.pivot.z);
        if let Some(simulation) = self.simulation_node.as_ref() {
            let anchor =
                simulation.bind().camera_broad_ground(at, reach) + self.terrain_pivot_clearance_m;
            let part = 1.0 - (-delta / GROUND_EASE_S).exp();
            self.anchor_y += (anchor - self.anchor_y) * part;
            let lift = self.eye_lift(offset, self.motion.distance() * EYE_REACH);
            self.lift_m += (lift - self.lift_m) * part;
            self.lift_m = self.lift_m.max(self.eye_lift(offset, 0.0));
            self.ground_settling = (anchor - self.anchor_y).abs() > GROUND_SETTLED_M
                || (lift - self.lift_m).abs() > GROUND_SETTLED_M;
            self.pivot.y = self.anchor_y + self.lift_m;
        }
        self.enforce_water_clearance(offset);
        self.water_clearance_pending = false;
        self.apply_camera_transform(offset);
    }

    // The lift over the anchor that clears the highest ground within `reach` of the eye. Only the
    // upward orbit of the debug mode may stand below the ground.
    fn eye_lift(&mut self, offset: Vector3, reach: f32) -> f32 {
        if offset.y < 0.0 {
            return 0.0;
        }
        let eye = Vector2::new(self.pivot.x + offset.x, self.pivot.z + offset.z);
        let mut ground = self.terrain_height_at(eye.x, eye.y);
        if reach > 0.0 {
            for k in 0..8 {
                let at = eye + Vector2::from_angle(k as f32 * std::f32::consts::FRAC_PI_4) * reach;
                ground = match (ground, self.terrain_height_at(at.x, at.y)) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
            }
        }
        ground.map_or(0.0, |ground| {
            (ground + self.terrain_camera_clearance_m - offset.y - self.anchor_y).max(0.0)
        })
    }

    fn water_clearance_pivot_y(pivot_y: f32, offset_y: f32, water_y: f32, clearance: f32) -> f32 {
        if water_y.is_finite() {
            pivot_y.max(water_y + clearance.max(1.5) - offset_y)
        } else {
            pivot_y
        }
    }

    fn enforce_water_clearance(&mut self, offset: Vector3) {
        if !self.terrain_clearance_enabled {
            return;
        }
        self.resolve_simulation_node_if_needed();
        let Some(simulation) = self.simulation_node.as_ref() else {
            return;
        };
        let eye = self.pivot + offset;
        let water_y = simulation
            .bind()
            .get_camera_water_surface_at(Vector2::new(eye.x, eye.z));
        // Water clearance also applies to an upward debug orbit; its terrain exception must
        // not let the mirrored camera cross the lake plane.
        self.pivot.y = Self::water_clearance_pivot_y(
            self.pivot.y,
            offset.y,
            water_y,
            self.terrain_camera_clearance_m,
        );
    }

    fn apply_camera_transform(&mut self, offset: Vector3) {
        let pivot = self.pivot;
        let new_pos = pivot + offset;
        let near_clip = self.near_clip_m;
        let far_clip = (self.motion.distance() * 4.0 + self.far_margin_m).max(self.min_far_m);
        self.base_mut().set_near(near_clip);
        self.base_mut().set_far(far_clip);
        self.base_mut().set_global_position(new_pos);
        self.base_mut().look_at(pivot);
        self.published = Some(CameraSample {
            eye: new_pos.to_array(),
            pivot: pivot.to_array(),
            yaw: self.yaw,
            pitch: self.pitch,
            distance: self.motion.distance(),
            min_distance: self.min_distance,
            max_distance: self.max_distance,
            zoom_rate: self.zoom_speed,
        });
    }

    /// The view as of the camera's last move (`RENDER-32-F`): what the streaming core measures
    /// its chunks from, so no renderer derives its own. `None` before the first move.
    pub(crate) fn published_view(&self) -> Option<CameraSample> {
        self.published
    }
}

#[cfg(test)]
mod tests {
    use super::CameraNode;

    #[test]
    fn water_clearance_lifts_low_and_upward_orbits_without_lowering_dry_views() {
        assert_eq!(
            CameraNode::water_clearance_pivot_y(100.0, 0.0, 110.05, 1.5),
            111.55
        );
        assert_eq!(
            CameraNode::water_clearance_pivot_y(100.0, -20.0, 110.05, 0.0),
            131.55
        );
        assert_eq!(
            CameraNode::water_clearance_pivot_y(120.0, 0.0, 110.05, 1.5),
            120.0
        );
        assert_eq!(
            CameraNode::water_clearance_pivot_y(100.0, -20.0, f32::NAN, 1.5),
            100.0
        );
    }

    #[test]
    fn debug_under_terrain_mode_allows_camera_below_pivot_pitch() {
        assert!((CameraNode::clamp_pitch(0.75, true) - 0.75).abs() < 0.001);
        assert!((CameraNode::clamp_pitch(0.75, false) + 0.1).abs() < 0.001);
    }
}
