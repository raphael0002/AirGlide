//! Sliding-window replay protection for explicit-nonce transport (the RFC 6479 idea, 128 slots).

/// Nonces this far behind the highest accepted one are rejected as stale.
pub const WINDOW: u64 = 128;

/// Tracks which recent nonces have been accepted.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReplayWindow {
    highest: Option<u64>,
    /// Bit `i` set ⇔ nonce `highest − i` was accepted.
    seen: u128,
}

impl ReplayWindow {
    /// True if `nonce` is new and not stale. Does not record it.
    #[must_use]
    pub fn check(&self, nonce: u64) -> bool {
        let Some(highest) = self.highest else {
            return true;
        };
        if nonce > highest {
            return true;
        }
        let behind = highest - nonce;
        behind < WINDOW && self.seen >> behind & 1 == 0
    }

    /// Records `nonce`. Call only after the datagram authenticated, so forgeries cannot move the
    /// window, and only for nonces that passed [`check`](Self::check).
    pub fn mark(&mut self, nonce: u64) {
        match self.highest {
            Some(highest) if nonce <= highest => {
                let behind = highest - nonce;
                if behind < WINDOW {
                    self.seen |= 1 << behind;
                }
            }
            Some(highest) => {
                let ahead = nonce - highest;
                self.seen = if ahead < WINDOW {
                    self.seen << ahead
                } else {
                    0
                } | 1;
                self.highest = Some(nonce);
            }
            None => {
                self.seen = 1;
                self.highest = Some(nonce);
            }
        }
    }
}
