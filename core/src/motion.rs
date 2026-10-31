//! Companion-side motion from cumulative counters.
//!
//! The phone sends its running total; the receiver moves by the difference from the newest packet
//! it has applied. Lost packets cost nothing; older and duplicate packets are dropped by nonce.
//! Fractional pixels carry over between packets, so slow moves are never rounded away.

/// Tracks the last applied counters and the sub-pixel remainder.
#[derive(Clone, Copy, Debug, Default)]
pub struct MotionReceiver {
    last_nonce: Option<u64>,
    last: Option<(i32, i32)>,
    /// Q24.8 remainder, always in `0..256`.
    carry: (i64, i64),
}

impl MotionReceiver {
    /// Applies the counters from the packet with transport nonce `nonce`.
    ///
    /// Returns whole-pixel movement, or `None` if a newer packet was already applied.
    /// The first packet sets the baseline and moves nothing.
    pub fn apply(&mut self, nonce: u64, x: i32, y: i32) -> Option<(i32, i32)> {
        if self.last_nonce.is_some_and(|n| nonce <= n) {
            return None;
        }
        self.last_nonce = Some(nonce);
        let Some((lx, ly)) = self.last.replace((x, y)) else {
            return Some((0, 0));
        };
        let dx = step(&mut self.carry.0, x.wrapping_sub(lx));
        let dy = step(&mut self.carry.1, y.wrapping_sub(ly));
        Some((dx, dy))
    }
}

/// Adds a Q24.8 delta to `carry` and takes out the whole pixels (floor).
fn step(carry: &mut i64, delta: i32) -> i32 {
    let total = *carry + i64::from(delta);
    let px = total >> 8;
    *carry = total & 0xFF;
    // |total| < 2³¹ + 256, so |px| < 2²³ + 1: always fits.
    i32::try_from(px).unwrap_or_default()
}
