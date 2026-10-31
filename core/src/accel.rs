//! Pointer-acceleration curve: angular speed → gain.

/// Smooth sigmoid from `low_gain` to `high_gain` between two angular speeds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AccelCurve {
    /// Pixels per degree at and below `low_speed_dps`, for pixel-precise work.
    pub low_gain: f64,
    /// Pixels per degree at and above `high_speed_dps`, so a wrist flick crosses a 4K screen.
    pub high_gain: f64,
    /// Speed (°/s) where the gain starts rising.
    pub low_speed_dps: f64,
    /// Speed (°/s) where the gain reaches `high_gain`.
    pub high_speed_dps: f64,
}

impl Default for AccelCurve {
    /// Thresholds of 5 °/s and 60 °/s. Gains are starting points for device tuning.
    fn default() -> Self {
        Self {
            low_gain: 8.0,
            high_gain: 64.0,
            low_speed_dps: 5.0,
            high_speed_dps: 60.0,
        }
    }
}

impl AccelCurve {
    /// Gain in pixels per degree at angular speed `speed_dps`. Invalid speeds get `low_gain`.
    #[must_use]
    pub fn gain(&self, speed_dps: f64) -> f64 {
        let span = self.high_speed_dps - self.low_speed_dps;
        let t = if span > 0.0 {
            ((speed_dps - self.low_speed_dps) / span).clamp(0.0, 1.0)
        } else if speed_dps >= self.high_speed_dps {
            1.0
        } else {
            0.0
        };
        let t = if t.is_nan() { 0.0 } else { t };
        let smooth = t * t * (3.0 - 2.0 * t);
        self.low_gain + (self.high_gain - self.low_gain) * smooth
    }
}
