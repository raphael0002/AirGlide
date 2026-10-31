//! Per-source token buckets ("Rate-limit pairing attempts and incoming packets").
//!
//! The table is bounded, so a flood from many spoofed addresses cannot grow memory: when it is
//! full, the least recently seen entry is replaced.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::Instant;

/// Sources tracked at once.
const MAX_SOURCES: usize = 256;

#[derive(Clone, Copy, Debug)]
struct Bucket {
    tokens: f64,
    at: Instant,
}

/// Allows `burst` events at once per source, refilling at `per_second`.
#[derive(Debug)]
pub struct RateLimiter {
    burst: f64,
    per_second: f64,
    sources: HashMap<IpAddr, Bucket>,
}

impl RateLimiter {
    /// Creates a limiter.
    #[must_use]
    pub fn new(burst: u32, per_second: u32) -> Self {
        Self {
            burst: f64::from(burst),
            per_second: f64::from(per_second),
            sources: HashMap::new(),
        }
    }

    /// Takes one token for `source` at `now`; false if it has none left.
    pub fn allow(&mut self, source: IpAddr, now: Instant) -> bool {
        if !self.sources.contains_key(&source) && self.sources.len() >= MAX_SOURCES {
            let oldest = self
                .sources
                .iter()
                .min_by_key(|(_, b)| b.at)
                .map(|(ip, _)| *ip);
            if let Some(ip) = oldest {
                self.sources.remove(&ip);
            }
        }
        let (burst, rate) = (self.burst, self.per_second);
        let bucket = self.sources.entry(source).or_insert(Bucket {
            tokens: burst,
            at: now,
        });
        let elapsed = now.saturating_duration_since(bucket.at).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * rate).min(burst);
        bucket.at = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}
