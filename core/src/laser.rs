//! Absolute "laser" pointing (Pro): point at a spot and the cursor goes there.
//!
//! Input is the game rotation vector (gyro + accelerometer fusion, no magnetometer, so speakers
//! and laptops cannot disturb it). The direction of the phone's top edge when pointing starts (or
//! on [`LaserPointer::recenter`]) is the screen centre; yaw and pitch away from it map to the
//! screen through a tangent projection, which is what a real laser on a flat wall does. Fused yaw
//! drifts slowly; while the phone is held still the drift is absorbed into the reference, so the
//! cursor stays put. The position goes through the 1€ filter, which removes hand tremor at a
//! steady aim and lets fast sweeps through with little lag.

use std::f64::consts::{PI, TAU};
use std::ops::Mul;

use crate::filter::{OneEuroConfig, OneEuroFilter};
use crate::roll::POINTING_AXIS;
use crate::vec3::Vec3;

/// Pixels from the screen centre to its left or right edge at the reference reach.
const HALF_WIDTH_PX: f64 = 960.0;
/// Default angle from the centre to the screen edge, in degrees.
const DEFAULT_REACH_DEG: f64 = 20.0;
/// Accepted reach angles, in degrees.
const REACH_DEG: std::ops::RangeInclusive<f64> = 5.0..=60.0;
/// Pointing further than this from the centre is clamped (the tangent grows without bound).
const MAX_ANGLE: f64 = 75.0 * PI / 180.0;
/// Below this angular speed (0.6 deg/s) the phone counts as held still.
const STILL_RAD_S: f64 = 0.6 * PI / 180.0;
/// How long the phone must stay below [`STILL_RAD_S`] before drift is absorbed.
const STILL_AFTER_US: u64 = 50_000;
/// Pointing nearly straight up or down has no meaningful heading.
const MIN_HORIZONTAL: f64 = 0.05;
/// Smoothing of the screen position (pixels): 1 Hz at a steady aim removes 8-12 Hz tremor; the
/// cutoff rises 0.01 Hz per px/s, about 50 Hz in a fast sweep.
const SMOOTHING: OneEuroConfig = OneEuroConfig {
    min_cutoff_hz: 1.0,
    beta: 0.01,
    d_cutoff_hz: 1.0,
};
/// A longer gap between samples restarts the smoothing instead of gliding across it.
const MAX_GAP_US: u64 = 100_000;

/// A rotation quaternion `w + xi + yj + zk`, device frame to world frame (Android's rotation
/// vector: `values[3]`, `values[0..3]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    /// Scalar part, cos(angle / 2).
    pub w: f64,
    /// i component.
    pub x: f64,
    /// j component.
    pub y: f64,
    /// k component.
    pub z: f64,
}

impl Quat {
    /// A quaternion from its components.
    #[must_use]
    pub const fn new(w: f64, x: f64, y: f64, z: f64) -> Self {
        Self { w, x, y, z }
    }

    fn normalized(self) -> Option<Self> {
        let n = (self.w * self.w + self.x * self.x + self.y * self.y + self.z * self.z).sqrt();
        (n.is_finite() && n > 1e-9)
            .then(|| Self::new(self.w / n, self.x / n, self.y / n, self.z / n))
    }

    /// `v` rotated by this unit quaternion: v + 2w(u × v) + 2u × (u × v).
    fn rotate(self, v: Vec3) -> Vec3 {
        let u = Vec3::new(self.x, self.y, self.z);
        let t = u.cross(v) * 2.0;
        v + t * self.w + u.cross(t)
    }
}

impl Mul for Quat {
    type Output = Self;

    /// The Hamilton product `self * o`: rotate by `o`, then by `self`.
    fn mul(self, o: Self) -> Self {
        Self {
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
        }
    }
}

/// Wraps an angle into (-π, π].
fn wrap(angle: f64) -> f64 {
    PI - (PI - angle).rem_euclid(TAU)
}

/// Turns orientation into an absolute pointer position.
#[derive(Clone, Debug)]
pub struct LaserPointer {
    /// Pixels per unit of tangent.
    scale: f64,
    /// (yaw, pitch) of the screen centre, set by the first orientation after a recenter.
    reference: Option<(f64, f64)>,
    last: Option<(f64, f64)>,
    calm_since: Option<u64>,
    still: bool,
    smooth: (OneEuroFilter, OneEuroFilter),
    last_t: Option<u64>,
}

impl Default for LaserPointer {
    fn default() -> Self {
        Self {
            scale: HALF_WIDTH_PX / DEFAULT_REACH_DEG.to_radians().tan(),
            reference: None,
            last: None,
            calm_since: None,
            still: false,
            smooth: (OneEuroFilter::new(SMOOTHING), OneEuroFilter::new(SMOOTHING)),
            last_t: None,
        }
    }
}

impl LaserPointer {
    /// How far the phone turns from the centre to reach the screen edge (5-60 degrees; smaller is
    /// faster). Other values are ignored.
    pub fn set_reach_deg(&mut self, deg: f64) {
        if REACH_DEG.contains(&deg) {
            self.scale = HALF_WIDTH_PX / deg.to_radians().tan();
        }
    }

    /// One gyro sample (rad/s) at `t_us`, used only to tell whether the phone is held still.
    pub fn on_gyro(&mut self, t_us: u64, omega: Vec3) {
        if !omega.is_finite() {
            return;
        }
        if omega.norm() < STILL_RAD_S {
            let since = *self.calm_since.get_or_insert(t_us);
            self.still = t_us.saturating_sub(since) >= STILL_AFTER_US;
        } else {
            self.calm_since = None;
            self.still = false;
        }
    }

    /// The pointer position in pixels from the screen centre (+x right, +y down) for the
    /// orientation sampled at `t_us`, or `None` for an invalid quaternion or a phone pointing
    /// straight up or down.
    pub fn on_rotation(&mut self, t_us: u64, q: Quat) -> Option<(f64, f64)> {
        let forward = q.normalized()?.rotate(POINTING_AXIS);
        let horizontal = forward.x.hypot(forward.y);
        if horizontal.is_nan() || horizontal < MIN_HORIZONTAL {
            return None;
        }
        let now = (forward.x.atan2(forward.y), forward.z.atan2(horizontal));
        if self.still
            && let (Some(reference), Some(last)) = (self.reference.as_mut(), self.last)
        {
            reference.0 += wrap(now.0 - last.0);
            reference.1 += now.1 - last.1;
        }
        self.last = Some(now);
        let reference = *self.reference.get_or_insert(now);
        let yaw = wrap(now.0 - reference.0).clamp(-MAX_ANGLE, MAX_ANGLE);
        let pitch = (now.1 - reference.1).clamp(-MAX_ANGLE, MAX_ANGLE);
        let dt = self
            .last_t
            .replace(t_us)
            .and_then(|last| t_us.checked_sub(last))
            .filter(|gap| (1..=MAX_GAP_US).contains(gap))
            .and_then(|gap| u32::try_from(gap).ok())
            .map(|gap| f64::from(gap) * 1e-6);
        if dt.is_none() {
            self.smooth.0.reset();
            self.smooth.1.reset();
        }
        // After a reset the first sample passes through whatever the interval.
        let dt = dt.unwrap_or(1e-3);
        Some((
            self.smooth.0.filter(self.scale * yaw.tan(), dt),
            self.smooth.1.filter(-self.scale * pitch.tan(), dt),
        ))
    }

    /// The next orientation becomes the screen centre.
    pub fn recenter(&mut self) {
        self.reference = None;
        self.last_t = None;
    }
}
