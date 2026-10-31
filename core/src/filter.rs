//! Smoothing: the 1€ filter (Casiez, Roussel, Vogel, CHI 2012) and the soft deadzone.

use std::f64::consts::TAU;

/// 1€ filter parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OneEuroConfig {
    /// Cutoff (Hz) when the signal is steady; lower removes more jitter.
    pub min_cutoff_hz: f64,
    /// How fast the cutoff rises with the signal's rate of change; higher removes more lag.
    pub beta: f64,
    /// Cutoff (Hz) for the derivative estimate.
    pub d_cutoff_hz: f64,
}

impl Default for OneEuroConfig {
    /// The tuning starting point from `minCutoff = 1.0 Hz`, `beta = 0`.
    fn default() -> Self {
        Self {
            min_cutoff_hz: 1.0,
            beta: 0.0,
            d_cutoff_hz: 1.0,
        }
    }
}

/// Speed-adaptive low-pass filter for one signal.
#[derive(Clone, Debug)]
pub struct OneEuroFilter {
    config: OneEuroConfig,
    /// Last filtered value and filtered derivative.
    prev: Option<(f64, f64)>,
}

/// Exponential-smoothing factor for `cutoff_hz` at sample interval `dt` seconds.
fn alpha(cutoff_hz: f64, dt: f64) -> f64 {
    let r = TAU * cutoff_hz * dt;
    r / (r + 1.0)
}

impl OneEuroFilter {
    /// Creates a filter with no history.
    #[must_use]
    pub fn new(config: OneEuroConfig) -> Self {
        Self { config, prev: None }
    }

    /// Forgets history; the next sample passes through unchanged.
    pub fn reset(&mut self) {
        self.prev = None;
    }

    /// Filters sample `x` taken `dt` seconds after the previous one.
    ///
    /// A non-finite `x` or a non-positive or non-finite `dt` leaves the state untouched and
    /// returns the last output (0 before the first valid sample).
    pub fn filter(&mut self, x: f64, dt: f64) -> f64 {
        if !x.is_finite() {
            return self.prev.map_or(0.0, |(x_hat, _)| x_hat);
        }
        let Some((x_prev, dx_prev)) = self.prev else {
            self.prev = Some((x, 0.0));
            return x;
        };
        if !(dt.is_finite() && dt > 0.0) {
            return x_prev;
        }
        let a_d = alpha(self.config.d_cutoff_hz, dt);
        let dx_hat = a_d * ((x - x_prev) / dt) + (1.0 - a_d) * dx_prev;
        let a = alpha(
            self.config.min_cutoff_hz + self.config.beta * dx_hat.abs(),
            dt,
        );
        let x_hat = a * x + (1.0 - a) * x_prev;
        self.prev = Some((x_hat, dx_hat));
        x_hat
    }
}

/// Radial soft deadzone.
///
/// Shortens the vector `(x, y)` by `floor`, with a quadratic knee below `2·floor` so tiny
/// intentional moves still register. Direction is preserved; `floor <= 0` is the identity.
#[must_use]
pub fn soft_deadzone(x: f64, y: f64, floor: f64) -> (f64, f64) {
    let m = x.hypot(y);
    if floor.is_nan() || floor <= 0.0 || m < f64::MIN_POSITIVE {
        return (x, y);
    }
    let shrunk = if m >= 2.0 * floor {
        m - floor
    } else {
        m * m / (4.0 * floor)
    };
    let k = shrunk / m;
    (x * k, y * k)
}
