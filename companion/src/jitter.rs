//! How unevenly the phone's motion packets arrive. Each motion packet carries the
//! phone's sample time; the spread of `arrival - sample time` within a window is the extra delay
//! the network added beyond its best case. The two clocks never need to agree: only differences
//! between packets count, and clock drift over one window is negligible.

/// The most packets one window keeps (a 5 s window at 500 Hz is 2,500).
pub const MAX_SAMPLES: usize = 4_096;
/// Fewer packets than this say nothing useful.
const MIN_SAMPLES: usize = 100;
/// Above this 95th percentile the pointer visibly stutters: worth telling the user.
const UNEVEN_P95_US: u64 = 8_000;

/// What to tell the user when [`JitterReport::is_uneven`].
pub const UNEVEN_HINT: &str = "The phone's packets are arriving unevenly, so the pointer may \
     stutter. If this computer is on Wi-Fi, connect it by Ethernet, or plug the laptop in and \
     turn off power saving for its Wi-Fi adapter. A 5 GHz network also helps.";

/// Extra network delay percentiles for one window, in microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JitterReport {
    /// Median extra delay.
    pub p50_us: u64,
    /// 95th percentile extra delay.
    pub p95_us: u64,
    /// 99th percentile extra delay.
    pub p99_us: u64,
    /// Packets measured.
    pub samples: u64,
}

impl JitterReport {
    /// Packets arrive unevenly enough to stutter, typically because a laptop's Wi-Fi dozes
    /// between packets (power saving) or the network is busy.
    #[must_use]
    pub fn is_uneven(&self) -> bool {
        self.p95_us > UNEVEN_P95_US
    }
}

/// Collects one window of packet arrival offsets.
#[derive(Debug)]
pub struct ArrivalJitter {
    offsets: Vec<i128>,
}

impl Default for ArrivalJitter {
    /// Allocates the whole window up front, so recording never allocates.
    fn default() -> Self {
        Self {
            offsets: Vec::with_capacity(MAX_SAMPLES),
        }
    }
}

impl ArrivalJitter {
    /// One motion packet: the phone's sample time and the companion's arrival time, each in
    /// microseconds on its own clock.
    pub fn record(&mut self, sent_us: u64, arrived_us: u64) {
        if self.offsets.len() < MAX_SAMPLES {
            self.offsets
                .push(i128::from(arrived_us) - i128::from(sent_us));
        }
    }

    /// The window's report, if it had enough packets, and starts a new window.
    pub fn take(&mut self) -> Option<JitterReport> {
        let enough = self.offsets.len() >= MIN_SAMPLES;
        let report = enough.then(|| {
            let best = self.offsets.iter().copied().min().unwrap_or_default();
            let mut extra: Vec<u64> = self
                .offsets
                .iter()
                .map(|o| u64::try_from(o - best).unwrap_or(u64::MAX))
                .collect();
            extra.sort_unstable();
            JitterReport {
                p50_us: percentile(&extra, 50),
                p95_us: percentile(&extra, 95),
                p99_us: percentile(&extra, 99),
                samples: extra.len() as u64,
            }
        });
        self.offsets.clear();
        report
    }
}

/// Nearest-rank percentile of sorted, non-empty values.
fn percentile(sorted: &[u64], p: usize) -> u64 {
    let rank = (sorted.len() * p).div_ceil(100).max(1);
    sorted.get(rank - 1).copied().unwrap_or_default()
}
