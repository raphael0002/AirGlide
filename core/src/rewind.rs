//! Click rewind.
//!
//! Tapping the screen jolts the phone. A short history of cursor positions lets a click land
//! where the pointer was just before the jolt began.

/// Samples kept; covers a 150 ms window up to ~850 Hz. Faster sensors get a shorter window.
const CAPACITY: usize = 128;

#[derive(Clone, Copy, Debug, Default)]
struct Sample {
    t_us: u64,
    x: f64,
    y: f64,
}

/// Fixed-size ring buffer of timestamped cursor positions. Allocation-free.
#[derive(Clone, Debug)]
pub struct ClickRewind {
    samples: [Sample; CAPACITY],
    len: usize,
    next: usize,
    window_us: u64,
}

impl ClickRewind {
    /// Creates an empty buffer that never rewinds further than `window_us` behind its newest sample.
    #[must_use]
    pub fn new(window_us: u64) -> Self {
        Self {
            samples: [Sample::default(); CAPACITY],
            len: 0,
            next: 0,
            window_us,
        }
    }

    /// Records the cursor position at `t_us`. Timestamps must not decrease.
    pub fn push(&mut self, t_us: u64, x: f64, y: f64) {
        if let Some(slot) = self.samples.get_mut(self.next) {
            *slot = Sample { t_us, x, y };
        }
        self.next = (self.next + 1) % CAPACITY;
        self.len = (self.len + 1).min(CAPACITY);
    }

    /// Forgets every sample.
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Position of the newest sample taken at or before `target_us`.
    ///
    /// If every sample in the window is newer, returns the oldest sample in the window.
    /// Returns `None` only when the buffer is empty.
    #[must_use]
    pub fn position_before(&self, target_us: u64) -> Option<(f64, f64)> {
        let mut newest_first = (1..=self.len).filter_map(|back| {
            self.samples
                .get((self.next + CAPACITY - back) % CAPACITY)
                .copied()
        });
        let newest = newest_first.next()?;
        let horizon = newest.t_us.saturating_sub(self.window_us);
        let mut oldest = newest;
        for s in std::iter::once(newest).chain(newest_first) {
            if s.t_us < horizon {
                break;
            }
            if s.t_us <= target_us {
                return Some((s.x, s.y));
            }
            oldest = s;
        }
        Some((oldest.x, oldest.y))
    }
}
