//! Round-trip-time statistics: a fixed histogram, so recording never allocates.

const BUCKET_US: u32 = 100;
const BUCKETS: usize = 1_000; // 0.1 ms resolution up to 100 ms

/// RTT histogram with 0.1 ms buckets up to 100 ms; slower samples count as overflow.
#[derive(Clone, Debug)]
pub struct LatencyStats {
    buckets: [u32; BUCKETS],
    overflow: u32,
    count: u32,
    last_us: Option<u32>,
}

impl Default for LatencyStats {
    fn default() -> Self {
        Self {
            buckets: [0; BUCKETS],
            overflow: 0,
            count: 0,
            last_us: None,
        }
    }
}

impl LatencyStats {
    /// Records one round trip.
    pub fn record(&mut self, rtt_us: u32) {
        let index = (rtt_us.saturating_sub(1) / BUCKET_US) as usize;
        match self.buckets.get_mut(index) {
            Some(b) => *b = b.saturating_add(1),
            None => self.overflow = self.overflow.saturating_add(1),
        }
        self.count = self.count.saturating_add(1);
        self.last_us = Some(rtt_us);
    }

    /// Number of samples.
    #[must_use]
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Most recent sample.
    #[must_use]
    pub fn last_us(&self) -> Option<u32> {
        self.last_us
    }

    /// The `p`-th percentile (1–100), rounded up to its bucket's upper bound; `u32::MAX` if it
    /// falls in the overflow. `None` without samples.
    #[must_use]
    pub fn percentile_us(&self, p: u32) -> Option<u32> {
        if self.count == 0 {
            return None;
        }
        let rank = (u64::from(self.count) * u64::from(p.clamp(1, 100))).div_ceil(100);
        let mut seen = 0u64;
        for (upper, n) in (1..).map(|i| i * BUCKET_US).zip(self.buckets) {
            seen += u64::from(n);
            if seen >= rank {
                return Some(upper);
            }
        }
        Some(u32::MAX)
    }

    /// Forgets all samples.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}
