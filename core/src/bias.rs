//! Residual gyro bias estimation from stillness.
//!
//! Samples are grouped into fixed windows. A window whose per-axis standard deviation is under a
//! threshold, and whose mean is small enough to be bias rather than slow steady rotation, updates
//! the running bias with an exponential average. A temperature step invalidates the estimate so
//! the next still window replaces it outright.

use crate::vec3::Vec3;

/// Tuning for [`BiasEstimator`]. Defaults are starting points to be tuned on real devices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiasConfig {
    /// Length of one stillness window, in microseconds.
    pub window_us: u64,
    /// Maximum per-axis standard deviation (rad/s) for a window to count as still.
    pub max_std: f64,
    /// Maximum window mean magnitude (rad/s) accepted as bias; larger means real rotation.
    pub max_bias: f64,
    /// Weight of each new still window in the running bias.
    pub alpha: f64,
    /// Temperature change (°C) after which the bias is re-measured from scratch.
    pub temperature_step_c: f64,
}

impl Default for BiasConfig {
    fn default() -> Self {
        Self {
            window_us: 500_000,
            max_std: 0.01,
            max_bias: 0.05,
            alpha: 0.1,
            temperature_step_c: 2.0,
        }
    }
}

/// Running gyro bias estimate. Allocation-free; call [`update`](Self::update) for every sample.
#[derive(Clone, Debug)]
pub struct BiasEstimator {
    config: BiasConfig,
    bias: Vec3,
    calibrated: bool,
    noise_std: Option<f64>,
    reference_temp: Option<f64>,
    last_t: Option<u64>,
    window_start: u64,
    count: u32,
    sum: Vec3,
    sum_sq: Vec3,
}

impl BiasEstimator {
    /// Creates an estimator with zero bias.
    #[must_use]
    pub fn new(config: BiasConfig) -> Self {
        Self {
            config,
            bias: Vec3::ZERO,
            calibrated: false,
            noise_std: None,
            reference_temp: None,
            last_t: None,
            window_start: 0,
            count: 0,
            sum: Vec3::ZERO,
            sum_sq: Vec3::ZERO,
        }
    }

    /// Current bias estimate (rad/s); subtract it from raw gyro readings.
    #[must_use]
    pub fn bias(&self) -> Vec3 {
        self.bias
    }

    /// True once a still window has been measured since creation or the last temperature step.
    #[must_use]
    pub fn is_calibrated(&self) -> bool {
        self.calibrated
    }

    /// Largest per-axis standard deviation (rad/s) of the last still window: the sensor noise floor.
    #[must_use]
    pub fn noise_std(&self) -> Option<f64> {
        self.noise_std
    }

    /// Feeds one raw gyro sample taken at `t_us` (monotonic microseconds).
    pub fn update(&mut self, t_us: u64, omega: Vec3) {
        if !omega.is_finite() {
            return;
        }
        let contiguous = self
            .last_t
            .is_some_and(|last| t_us > last && t_us - last <= self.config.window_us);
        if !contiguous {
            self.restart_window(t_us);
        }
        self.last_t = Some(t_us);
        self.count = self.count.saturating_add(1);
        self.sum = self.sum + omega;
        self.sum_sq =
            self.sum_sq + Vec3::new(omega.x * omega.x, omega.y * omega.y, omega.z * omega.z);
        if t_us - self.window_start >= self.config.window_us {
            self.finish_window();
            self.restart_window(t_us);
        }
    }

    /// Reports a temperature reading (°C). A change of at least `temperature_step_c` since the
    /// last reference makes the next still window replace the bias instead of blending into it.
    pub fn on_temperature(&mut self, celsius: f64) {
        if !celsius.is_finite() {
            return;
        }
        match self.reference_temp {
            Some(r) if (celsius - r).abs() < self.config.temperature_step_c => {}
            Some(_) => {
                self.calibrated = false;
                self.reference_temp = Some(celsius);
            }
            None => self.reference_temp = Some(celsius),
        }
    }

    fn restart_window(&mut self, t_us: u64) {
        self.window_start = t_us;
        self.count = 0;
        self.sum = Vec3::ZERO;
        self.sum_sq = Vec3::ZERO;
    }

    fn finish_window(&mut self) {
        if self.count < 2 {
            return;
        }
        let n = f64::from(self.count);
        let mean = self.sum * n.recip();
        let var = |sq: f64, m: f64| (sq / n - m * m).max(0.0);
        let max_var = var(self.sum_sq.x, mean.x)
            .max(var(self.sum_sq.y, mean.y))
            .max(var(self.sum_sq.z, mean.z));
        let std = max_var.sqrt();
        if std > self.config.max_std || mean.norm() > self.config.max_bias {
            return;
        }
        self.bias = if self.calibrated {
            self.bias + (mean - self.bias) * self.config.alpha
        } else {
            mean
        };
        self.calibrated = true;
        self.noise_std = Some(std);
    }
}
