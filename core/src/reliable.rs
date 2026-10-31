//! Reliable, in-order event channel on the same encrypted socket (go-back-N ack-and-retry).
//!
//! Clicks and keys must never be lost or reordered. The sender retransmits every unacknowledged
//! event after a fixed timeout; the receiver delivers only the next expected sequence number and
//! answers everything with a cumulative ack.

use crate::error::Error;
use crate::packet::{Event, Message};

/// Maximum unacknowledged events. Fixed array, no allocation.
pub const WINDOW: usize = 64;

#[derive(Clone, Copy, Debug)]
struct Pending {
    event: Event,
    sent_at: Option<u64>,
}

/// Sending half of the reliable channel.
#[derive(Clone, Debug)]
pub struct ReliableSender {
    /// Oldest unacknowledged sequence number.
    base: u32,
    next_seq: u32,
    pending: [Option<Pending>; WINDOW],
    retransmit_us: u64,
}

impl ReliableSender {
    /// Creates a sender that retransmits after `retransmit_us` without an ack.
    #[must_use]
    pub fn new(retransmit_us: u64) -> Self {
        // fixed timeout; adapt it to measured RTT if LAN jitter makes retries spurious.
        Self {
            base: 0,
            next_seq: 0,
            pending: [None; WINDOW],
            retransmit_us,
        }
    }

    /// Number of events waiting for acknowledgement.
    #[must_use]
    pub fn unacked(&self) -> usize {
        (self.next_seq - self.base) as usize
    }

    /// Queues `event` and returns its sequence number.
    ///
    /// # Errors
    ///
    /// [`Error::QueueFull`] with [`WINDOW`] events unacknowledged; [`Error::Exhausted`] after 2³² events.
    pub fn push(&mut self, event: Event) -> Result<u32, Error> {
        if self.unacked() >= WINDOW {
            return Err(Error::QueueFull);
        }
        let seq = self.next_seq;
        self.next_seq = seq.checked_add(1).ok_or(Error::Exhausted)?;
        if let Some(slot) = self.pending.get_mut(slot_of(seq)) {
            *slot = Some(Pending {
                event,
                sent_at: None,
            });
        }
        Ok(seq)
    }

    /// Next message to send at `now_us`: unsent events first, then events whose retransmit
    /// timeout expired, oldest first. Call until it returns `None`.
    pub fn poll(&mut self, now_us: u64) -> Option<Message> {
        for seq in self.base..self.next_seq {
            let Some(Some(p)) = self.pending.get_mut(slot_of(seq)) else {
                continue;
            };
            let due = p
                .sent_at
                .is_none_or(|t| now_us.saturating_sub(t) >= self.retransmit_us);
            if due {
                p.sent_at = Some(now_us);
                return Some(Message::Reliable {
                    seq,
                    event: p.event,
                });
            }
        }
        None
    }

    /// Handles a cumulative ack for `seq`. Acks for unsent or already-acked events are ignored.
    pub fn on_ack(&mut self, seq: u32) {
        if seq < self.base || seq >= self.next_seq {
            return;
        }
        for s in self.base..=seq {
            if let Some(slot) = self.pending.get_mut(slot_of(s)) {
                *slot = None;
            }
        }
        self.base = seq + 1;
    }
}

fn slot_of(seq: u32) -> usize {
    seq as usize % WINDOW
}

/// Receiving half of the reliable channel.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReliableReceiver {
    expected: u32,
}

impl ReliableReceiver {
    /// Handles a received event. Returns the event to deliver (only the next one in order) and
    /// the cumulative ack to send back (`None` until something has arrived in order).
    pub fn on_reliable(&mut self, seq: u32, event: Event) -> (Option<Event>, Option<u32>) {
        if seq == self.expected
            && let Some(next) = seq.checked_add(1)
        {
            self.expected = next;
            return (Some(event), Some(seq));
        }
        (None, self.expected.checked_sub(1))
    }
}
