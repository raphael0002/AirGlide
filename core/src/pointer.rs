//! The per-sample air-mouse pipeline.
//!
//! gyro → bias removal → roll compensation → soft deadzone → 1€ filter → acceleration curve →
//! cumulative cursor position, gated by the clutch and stabilised by click rewind, plus a short
//! speed-faded prediction that hides the remaining pipeline delay.

use crate::accel::AccelCurve;
use crate::bias::{BiasConfig, BiasEstimator};
use crate::filter::{OneEuroConfig, OneEuroFilter, soft_deadzone};
use crate::rewind::ClickRewind;
use crate::roll::screen_rates;
use crate::vec3::Vec3;

/// Tuning for [`AirPointer`]. Filter defaults are measured on real traces with
/// `examples/tune_filter.rs`; gains are a starting point for per-device presets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerConfig {
    /// Residual bias estimation.
    pub bias: BiasConfig,
    /// 1€ filter applied to the yaw and pitch rates (°/s).
    pub filter: OneEuroConfig,
    /// Soft-deadzone floor (°/s); measured per device at calibration.
    pub noise_floor_dps: f64,
    /// Angular speed → pixels-per-degree curve.
    pub accel: AccelCurve,
    /// How far back a click may rewind (µs).
    pub rewind_window_us: u64,
    /// How long before the tap the click lands, to skip the tap's jolt (µs).
    pub rewind_lead_us: u64,
    /// How long the pointer stays frozen after a tap (µs).
    pub freeze_us: u64,
    /// A longer gap between gyro samples restarts filtering instead of integrating across it (µs).
    pub max_gap_us: u64,
    /// How far ahead the output extrapolates the current velocity (µs).
    pub predict_us: u64,
    /// Below this speed (°/s) there is no prediction, so slow precise moves and stops stay crisp.
    pub predict_from_dps: f64,
    /// At and above this speed (°/s) the full prediction applies.
    pub predict_full_dps: f64,
}

impl Default for PointerConfig {
    fn default() -> Self {
        Self {
            bias: BiasConfig::default(),
            // Measured on the S24 Ultra trace: lag 89 ms -> 2.2 ms (one sample) vs beta 0,
            // hand-tremor jitter 1.6 -> 1.9 px/s, resting jitter unchanged at 0.02 px/s.
            filter: OneEuroConfig {
                min_cutoff_hz: 1.0,
                beta: 0.1,
                d_cutoff_hz: 1.0,
            },
            noise_floor_dps: 0.3,
            accel: AccelCurve::default(),
            rewind_window_us: 150_000,
            rewind_lead_us: 30_000,
            freeze_us: 100_000,
            max_gap_us: 100_000,
            predict_us: 5_000,
            predict_from_dps: 10.0,
            predict_full_dps: 40.0,
        }
    }
}

/// Turns gyro and gravity samples into a cumulative cursor position in pixels
/// (+x right, +y down). Allocation-free; meant for the sensor thread.
#[derive(Clone, Debug)]
pub struct AirPointer {
    config: PointerConfig,
    gravity: Option<Vec3>,
    bias: BiasEstimator,
    yaw: OneEuroFilter,
    pitch: OneEuroFilter,
    last_t: Option<u64>,
    x: f64,
    y: f64,
    rewind: ClickRewind,
    frozen_until: u64,
    /// Current prediction offset in pixels, added to the true position on output.
    lead: (f64, f64),
}

impl AirPointer {
    /// Creates a pointer at position (0, 0).
    #[must_use]
    pub fn new(config: PointerConfig) -> Self {
        Self {
            config,
            gravity: None,
            bias: BiasEstimator::new(config.bias),
            yaw: OneEuroFilter::new(config.filter),
            pitch: OneEuroFilter::new(config.filter),
            last_t: None,
            x: 0.0,
            y: 0.0,
            rewind: ClickRewind::new(config.rewind_window_us),
            frozen_until: 0,
            lead: (0.0, 0.0),
        }
    }

    /// Latest gravity reading, pointing away from the earth in the device frame
    /// (see [`screen_rates`]). Invalid readings are ignored.
    pub fn on_gravity(&mut self, gravity_up: Vec3) {
        if gravity_up.normalized().is_some() {
            self.gravity = Some(gravity_up);
        }
    }

    /// Temperature reading (°C) used to invalidate the gyro bias estimate.
    pub fn on_temperature(&mut self, celsius: f64) {
        self.bias.on_temperature(celsius);
    }

    /// Processes one gyro sample (rad/s, device frame) taken at `t_us` (monotonic µs).
    ///
    /// The cursor only moves while `clutch` is engaged and no click freeze is active; filters
    /// and bias estimation keep running either way. Returns whether the pointer was live.
    pub fn on_gyro(&mut self, t_us: u64, omega: Vec3, clutch: bool) -> bool {
        if !omega.is_finite() || self.last_t.is_some_and(|last| t_us <= last) {
            return false;
        }
        self.bias.update(t_us, omega);
        let dt = self
            .last_t
            .replace(t_us)
            .map(|last| t_us - last)
            .filter(|&gap| gap <= self.config.max_gap_us)
            .and_then(|gap| u32::try_from(gap).ok())
            .map(|gap| f64::from(gap) * 1e-6);
        let Some(dt) = dt else {
            self.settle();
            self.yaw.reset();
            self.pitch.reset();
            self.rewind.push(t_us, self.x, self.y);
            return false;
        };
        let Some(rates) = self
            .gravity
            .and_then(|g| screen_rates(omega - self.bias.bias(), g))
        else {
            return false;
        };
        let (yaw, pitch) = soft_deadzone(
            rates.yaw.to_degrees(),
            rates.pitch.to_degrees(),
            self.config.noise_floor_dps,
        );
        let yaw = self.yaw.filter(yaw, dt);
        let pitch = self.pitch.filter(pitch, dt);
        let live = clutch && t_us >= self.frozen_until;
        if live {
            let speed = yaw.hypot(pitch);
            let gain = self.config.accel.gain(speed);
            self.x += gain * yaw * dt;
            self.y -= gain * pitch * dt;
            let ahead = self.prediction_s(speed);
            self.lead = (gain * yaw * ahead, -gain * pitch * ahead);
        } else {
            self.settle();
        }
        self.rewind.push(t_us, self.x, self.y);
        live
    }

    /// Moves the cursor directly by `(dx, dy)` pixels (touchpad), unless a click freeze is on.
    pub fn add_offset(&mut self, t_us: u64, dx: f64, dy: f64) {
        if !(dx.is_finite() && dy.is_finite()) || t_us < self.frozen_until {
            return;
        }
        self.settle();
        self.x += dx;
        self.y += dy;
        self.rewind
            .push(t_us.max(self.last_t.unwrap_or(0)), self.x, self.y);
    }

    /// Sets the feel from 0 (steadiest) to 1 (snappiest); 0.5 is the measured default
    /// (`min_cutoff` 1 Hz, `beta` 0.1). Both grow geometrically along the slider.
    pub fn set_snappiness(&mut self, snappiness: f64) {
        let s = if snappiness.is_finite() {
            snappiness.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let filter = OneEuroConfig {
            min_cutoff_hz: 0.5 * 4f64.powf(s),
            beta: 0.01 * 100f64.powf(s),
            d_cutoff_hz: self.config.filter.d_cutoff_hz,
        };
        self.config.filter = filter;
        self.yaw = OneEuroFilter::new(filter);
        self.pitch = OneEuroFilter::new(filter);
    }

    /// Sets the soft-deadzone floor (°/s), e.g. from calibration. Clamped to 0–2 °/s.
    pub fn set_noise_floor_dps(&mut self, floor: f64) {
        if floor.is_finite() {
            self.config.noise_floor_dps = floor.clamp(0.0, 2.0);
        }
    }

    /// The gyro noise measured during the last still period (°/s, one standard deviation),
    /// once the phone has lain still for half a second.
    #[must_use]
    pub fn measured_noise_dps(&self) -> Option<f64> {
        self.bias.noise_std().map(f64::to_degrees)
    }

    /// Cumulative cursor position in pixels, without prediction.
    #[must_use]
    pub fn position(&self) -> (f64, f64) {
        (self.x, self.y)
    }

    /// What the cursor should show: the position plus the prediction offset.
    #[must_use]
    pub fn output(&self) -> (f64, f64) {
        (self.x + self.lead.0, self.y + self.lead.1)
    }

    /// The output as wire counters (Q24.8 fixed point, wrapping).
    #[must_use]
    pub fn counters(&self) -> (i32, i32) {
        let (x, y) = self.output();
        (to_fixed(x), to_fixed(y))
    }

    /// Prediction horizon (s) at `speed_dps`: zero when slow, full when fast, smooth between.
    fn prediction_s(&self, speed_dps: f64) -> f64 {
        let span = self.config.predict_full_dps - self.config.predict_from_dps;
        let t = ((speed_dps - self.config.predict_from_dps) / span).clamp(0.0, 1.0);
        let t = if t.is_nan() { 0.0 } else { t };
        #[allow(clippy::cast_precision_loss)] // Horizons are a few thousand µs.
        let horizon = self.config.predict_us as f64 * 1e-6;
        horizon * t * t * (3.0 - 2.0 * t)
    }

    /// Ends prediction without moving the shown cursor backwards: the offset becomes real.
    fn settle(&mut self) {
        self.x += self.lead.0;
        self.y += self.lead.1;
        self.lead = (0.0, 0.0);
    }

    /// Handles a tap that touched the screen at `t_us` (sensor clock): moves the cursor back to
    /// where it was just before the tap's jolt, freezes it for `freeze_us`, and returns the
    /// position the click should land on.
    pub fn click(&mut self, t_us: u64) -> (f64, f64) {
        self.lead = (0.0, 0.0);
        let before_jolt = t_us.saturating_sub(self.config.rewind_lead_us);
        if let Some((x, y)) = self.rewind.position_before(before_jolt) {
            self.x = x;
            self.y = y;
        }
        // Positions recorded during this jolt must never be rewound to by a later click.
        self.rewind.clear();
        self.rewind.push(t_us, self.x, self.y);
        self.frozen_until = t_us.saturating_add(self.config.freeze_us);
        (self.x, self.y)
    }
}

/// Converts pixels to the wire's Q24.8 fixed point, wrapping modulo 2³².
#[must_use]
#[allow(clippy::cast_possible_truncation)] // Wrapping is the counter contract; f64→i64 saturates.
pub fn to_fixed(px: f64) -> i32 {
    ((px * 256.0).round() as i64) as i32
}
