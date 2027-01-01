//! Session-only free camera. Horizontal coordinates and elevation remain in
//! project/world metres (f64), so a renderer anchor or terrain datum change
//! never translates the camera. This module cannot mutate a Project.
use bevy::{math::DVec3, prelude::*};
use geometry::Point2;

const SPEED_MPS: f64 = 6.;
const BOOST: f64 = 4.;
const MAX_DT: f64 = 0.25;
const LOOK_RAD_PER_PIXEL: f64 = 0.0035;
const MAX_PITCH: f64 = std::f64::consts::FRAC_PI_2 - 0.01;
const MAX_DELTA_PIXELS: f64 = 1000.;
const PAN_METRES_PER_PIXEL: f64 = 0.025;
const DOLLY_METRES_PER_UNIT: f64 = 1.5;
// Free movement is intended for site-scale navigation. Never let repeated
// input carry the camera an unbounded distance away from the engagement point.
const MAX_TRAVEL_M: f64 = 25_000.;
const MAX_LOCAL_M: f64 = 100_000.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pose {
    pub position: Point2,
    pub elevation: f64,
    yaw: f64,
    pitch: f64,
}
impl Pose {
    /// Reconstruct the actual displayed camera from its local transform. The
    /// renderer's +X is east, -Z is north, Y is elevation minus terrain datum.
    /// The existing orbit/eye presets are roll-free; recover yaw from the
    /// camera's right vector so even a nearly vertical pose is well-defined.
    pub(super) fn from_render(camera: Transform, anchor: Point2, datum: f64) -> Option<Self> {
        if !camera.translation.is_finite()
            || !camera.rotation.is_finite()
            || !anchor.finite()
            || !datum.is_finite()
        {
            return None;
        }
        let forward = (camera.rotation * Vec3::NEG_Z).try_normalize()?;
        let right = (camera.rotation * Vec3::X).try_normalize()?;
        let pose = Self {
            position: anchor.offset(
                f64::from(camera.translation.x),
                -f64::from(camera.translation.z),
            ),
            elevation: datum + f64::from(camera.translation.y),
            yaw: (-f64::from(right.z)).atan2(f64::from(right.x)),
            pitch: f64::from(forward.y).atan2(f64::from(forward.x).hypot(f64::from(forward.z))),
        };
        pose.finite().then_some(pose)
    }
    fn finite(self) -> bool {
        self.position.finite()
            && self.elevation.is_finite()
            && self.yaw.is_finite()
            && self.pitch.is_finite()
    }
    fn right(self) -> DVec3 {
        DVec3::new(self.yaw.cos(), 0., -self.yaw.sin())
    }
    fn forward(self) -> DVec3 {
        DVec3::new(
            -self.yaw.sin() * self.pitch.cos(),
            self.pitch.sin(),
            -self.yaw.cos() * self.pitch.cos(),
        )
    }
    fn up(self) -> DVec3 {
        self.right().cross(self.forward())
    }
    fn local(self, anchor: Point2, datum: f64) -> DVec3 {
        DVec3::new(
            self.position.x - anchor.x,
            self.elevation - datum,
            anchor.y - self.position.y,
        )
    }
    fn render(self, anchor: Point2, datum: f64) -> Option<Transform> {
        let pos = self.local(anchor, datum);
        if !self.finite() || !pos.is_finite() || pos.abs().max_element() > MAX_LOCAL_M {
            return None;
        }
        Some(Transform::from_translation(pos.as_vec3()).with_rotation(
            Quat::from_rotation_y(self.yaw as f32) * Quat::from_rotation_x(self.pitch as f32),
        ))
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct State {
    pose: Option<Pose>,
    start: Option<Pose>,
}
impl State {
    pub(super) fn is_free(&self) -> bool {
        self.pose.is_some()
    }
    /// Engage once from the actual projected camera, not a planned preset.
    /// Repeated mouse presses do not silently recapture/reset ongoing flight.
    pub(super) fn engage(&mut self, pose: Pose) {
        if !self.is_free() && pose.finite() {
            self.pose = Some(pose);
            self.start = Some(pose);
        }
    }
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
    pub(super) fn look(&mut self, delta: Vec2) {
        if !delta.is_finite() || delta == Vec2::ZERO {
            return;
        }
        let Some(pose) = &mut self.pose else { return };
        let dx = f64::from(delta.x).clamp(-MAX_DELTA_PIXELS, MAX_DELTA_PIXELS);
        let dy = f64::from(delta.y).clamp(-MAX_DELTA_PIXELS, MAX_DELTA_PIXELS);
        pose.yaw = (pose.yaw - dx * LOOK_RAD_PER_PIXEL).rem_euclid(std::f64::consts::TAU);
        pose.pitch = (pose.pitch - dy * LOOK_RAD_PER_PIXEL).clamp(-MAX_PITCH, MAX_PITCH);
    }
    /// X/right, Y/world up, Z/forward. Clamp time after e.g. suspend and
    /// normalize combined keys; diagonal movement never accelerates the camera.
    pub(super) fn move_local(&mut self, direction: Vec3, dt: f32, boost: bool) {
        if !direction.is_finite() || !dt.is_finite() || dt <= 0. {
            return;
        }
        let Some(pose) = self.pose else { return };
        let mut axis = direction.as_dvec3();
        let len = axis.length();
        if len <= 1e-12 {
            return;
        }
        axis /= len.max(1.);
        let mut world = pose.right() * axis.x + DVec3::Y * axis.y + pose.forward() * axis.z;
        // Vertical and pitched forward are not orthogonal, so bound the
        // resulting world speed as well as the input vector.
        world /= world.length().max(1.);
        let speed = SPEED_MPS * if boost { BOOST } else { 1. };
        let distance = speed * f64::from(dt).min(MAX_DT);
        self.translate(world * distance);
    }
    /// Middle-button grab/pan: move opposite the cursor horizontally and
    /// along camera-up for vertical screen displacement.
    pub(super) fn pan(&mut self, delta: Vec2) {
        if !delta.is_finite() {
            return;
        }
        let Some(pose) = self.pose else { return };
        self.translate(
            (pose.right() * -f64::from(delta.x).clamp(-MAX_DELTA_PIXELS, MAX_DELTA_PIXELS)
                + pose.up() * f64::from(delta.y).clamp(-MAX_DELTA_PIXELS, MAX_DELTA_PIXELS))
                * PAN_METRES_PER_PIXEL,
        );
    }
    pub(super) fn dolly(&mut self, amount: f32) {
        if !amount.is_finite() {
            return;
        }
        let Some(pose) = self.pose else { return };
        self.translate(pose.forward() * f64::from(amount).clamp(-20., 20.) * DOLLY_METRES_PER_UNIT);
    }
    fn translate(&mut self, displacement: DVec3) {
        let (Some(pose), Some(start)) = (&mut self.pose, self.start) else {
            return;
        };
        if !displacement.is_finite() || displacement == DVec3::ZERO {
            return;
        }
        let candidate = pose.local(start.position, start.elevation) + displacement;
        let len = candidate.length();
        if len.is_finite() {
            let bounded = candidate * (MAX_TRAVEL_M / len.max(MAX_TRAVEL_M));
            let position = start.position.offset(bounded.x, -bounded.z);
            let elevation = start.elevation + bounded.y;
            if position.finite() && elevation.is_finite() {
                pose.position = position;
                pose.elevation = elevation;
            }
        }
    }
    pub(super) fn transform(&self, anchor: Point2, datum: f64) -> Option<Transform> {
        self.pose?.render(anchor, datum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn origin() -> Point2 {
        Point2::new(4_500_000.5, 7_800_000.25)
    }
    fn engage(camera: Transform) -> State {
        let mut state = State::default();
        state.engage(Pose::from_render(camera, origin(), 212.75).unwrap());
        state
    }
    #[test]
    fn capture_preserves_view_and_f64_world_rebase() {
        let camera =
            Transform::from_xyz(12.125, 17.25, -38.75).looking_at(Vec3::new(2., 3., 5.), Vec3::Y);
        let mut state = engage(camera);
        let pose = state.pose.unwrap();
        assert_eq!(pose.position, origin().offset(12.125, 38.75));
        assert_eq!(pose.elevation, 230.);
        let render = state.transform(origin(), 212.75).unwrap();
        assert!(render.translation.distance(camera.translation) < 1e-5);
        assert!(render.rotation.dot(camera.rotation).abs() > 0.999999);
        // New renderer anchor/datum must not move the world camera.
        let rebased = state.transform(origin().offset(100., -50.), 200.).unwrap();
        assert_eq!(rebased.translation, Vec3::new(-87.875, 30., -88.75));
        assert!(rebased.rotation.dot(camera.rotation).abs() > 0.999999);
        state.engage(Pose::from_render(Transform::IDENTITY, origin(), 0.).unwrap());
        assert_eq!(state.pose, Some(pose));
    }
    #[test]
    fn look_signs_and_movement_are_normalized() {
        let mut state = engage(Transform::IDENTITY);
        state.move_local(Vec3::new(1., 0., 1.), 0.1, false);
        let d = state.pose.unwrap().position.distance(origin());
        assert!((d - 0.6).abs() < 1e-7);
        assert!(
            state.pose.unwrap().position.x > origin().x
                && state.pose.unwrap().position.y > origin().y
        );
        let start = state.pose.unwrap();
        state.look(Vec2::new(100., -100.));
        let forward = state.pose.unwrap().forward();
        assert!(forward.x > 0. && forward.y > 0. && forward.z < 0.);
        state.move_local(Vec3::new(0., 1., 1.), 10., true);
        let pose = state.pose.unwrap();
        assert!(
            (pose.local(start.position, start.elevation).length() - SPEED_MPS * BOOST * MAX_DT)
                .abs()
                < 1e-7
        );
        assert!(pose.elevation > start.elevation);
    }
    #[test]
    fn pan_dolly_and_bad_inputs_are_bounded() {
        let mut state = engage(Transform::IDENTITY);
        state.pan(Vec2::new(20., 10.));
        state.dolly(2.);
        let p = state.pose.unwrap();
        assert!((p.position.x - (origin().x - 0.5)).abs() < 1e-8);
        assert!((p.position.y - (origin().y + 3.)).abs() < 1e-8);
        assert_eq!(p.elevation, 213.);
        let previous = state.clone();
        state.look(Vec2::new(f32::NAN, 0.));
        state.move_local(Vec3::new(0., f32::INFINITY, 1.), 1., true);
        state.move_local(Vec3::ONE, f32::INFINITY, false);
        state.pan(Vec2::splat(f32::NAN));
        state.dolly(f32::NAN);
        assert_eq!(state, previous);
        state.look(Vec2::new(f32::MAX, -f32::MAX));
        assert!(state.pose.unwrap().pitch <= MAX_PITCH);
        for _ in 0..2000 {
            state.dolly(f32::MAX);
        }
        let p = state.pose.unwrap();
        assert!(p.local(origin(), 212.75).length() <= MAX_TRAVEL_M + 1e-7);
        assert!(state.transform(origin(), 212.75).is_some());
    }
    #[test]
    fn default_and_reset_leave_orbit_authoritative() {
        let state = State::default();
        assert!(!state.is_free());
        assert!(state.transform(origin(), 0.).is_none());
        let mut state = engage(Transform::IDENTITY);
        state.reset();
        assert_eq!(state, State::default());
    }
}
