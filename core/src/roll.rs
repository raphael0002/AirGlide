//! Roll compensation: device-frame gyro rates → screen yaw and pitch rates at any grip.
//!
//! Vector math instead of angles: horizontal motion is rotation
//! about the world vertical, `yaw = −ω · g`; vertical motion is rotation about the horizontal axis
//! perpendicular to where the phone points, `pitch = ω · normalize(p × g)`.

use crate::vec3::Vec3;

/// The pointing axis **p**: the phone's top edge.
pub const POINTING_AXIS: Vec3 = Vec3::new(0.0, 1.0, 0.0);

/// Below this `|p × g|` the phone points (almost) straight up or down; the pitch axis is undefined.
const DEGENERATE_POINTING: f64 = 1e-3;

/// Angular rates about the screen axes, in the gyro's unit (rad/s).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenRates {
    /// Positive turns the pointer right.
    pub yaw: f64,
    /// Positive raises the pointer.
    pub pitch: f64,
}

/// Projects device-frame angular velocity `omega` onto the screen axes.
///
/// `gravity_up` points away from the earth in the device frame, in any unit: the Android
/// `TYPE_GRAVITY` convention. iOS callers pass the negated `CMDeviceMotion.gravity`.
/// Returns `None` for non-finite input or a zero gravity vector.
#[must_use]
pub fn screen_rates(omega: Vec3, gravity_up: Vec3) -> Option<ScreenRates> {
    if !omega.is_finite() {
        return None;
    }
    let g = gravity_up.normalized()?;
    let horizontal = POINTING_AXIS.cross(g);
    let len = horizontal.norm();
    // aiming at the ceiling or floor has no pitch axis; report none rather than guess.
    let pitch = if len < DEGENERATE_POINTING {
        0.0
    } else {
        omega.dot(horizontal) / len
    };
    Some(ScreenRates {
        yaw: -omega.dot(g),
        pitch,
    })
}
