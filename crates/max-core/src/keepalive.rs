//! Sans-I/O keepalive dead-socket tracking and `LOGIN` storm protection (`SEC-05`).
//!
//! `DeadSocketTracker` follows the `first_send_since_recv` invariant: the deadline is measured
//! monotonically from the FIRST outbound write after the last inbound packet. Repeated writes
//! never postpone the dead-socket deadline.

use std::collections::VecDeque;

/// Pure monotonic dead-socket detector driven by caller-supplied timestamps (`ms`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeadSocketTracker {
    first_send_since_recv_ms: Option<u64>,
    generation: u64,
}

impl DeadSocketTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record an outbound packet write at monotonic timestamp `now_ms`.
    /// Subsequent sends before any `record_recv()` do NOT shift the start timestamp.
    pub fn record_send(&mut self, now_ms: u64) {
        if self.first_send_since_recv_ms.is_none() {
            self.first_send_since_recv_ms = Some(now_ms);
        }
    }

    /// Record receipt of any valid inbound packet, clearing the pending dead-socket timer.
    pub fn record_recv(&mut self) {
        self.first_send_since_recv_ms = None;
    }

    /// Reset state on connection replacement and bump transport generation.
    pub fn reset_connection(&mut self) {
        self.first_send_since_recv_ms = None;
        self.generation = self.generation.saturating_add(1);
    }

    /// Current transport generation counter.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// First unacknowledged send timestamp since the last received packet, if any.
    pub fn first_send_since_recv_ms(&self) -> Option<u64> {
        self.first_send_since_recv_ms
    }

    /// Returns `true` when at least `timeout_ms` elapsed since the first send without any recv.
    pub fn is_dead(&self, now_ms: u64, timeout_ms: u64) -> bool {
        match self.first_send_since_recv_ms {
            Some(first) => now_ms.saturating_sub(first) >= timeout_ms,
            None => false,
        }
    }
}

/// Sliding-window limiter protecting against rapid repeated `LOGIN (19)` attempts
/// with the same token (which risks server-side token revocation, `SEC-05`).
#[derive(Debug, Clone)]
pub struct LoginRateLimiter {
    max_attempts: usize,
    window_ms: u64,
    attempts: VecDeque<(u64, u64)>, // (timestamp_ms, token_fingerprint)
}

impl Default for LoginRateLimiter {
    fn default() -> Self {
        Self::new(5, 60_000)
    }
}

impl LoginRateLimiter {
    pub fn new(max_attempts: usize, window_ms: u64) -> Self {
        Self {
            max_attempts: max_attempts.max(1),
            window_ms: window_ms.max(1),
            attempts: VecDeque::new(),
        }
    }

    /// Check whether a `LOGIN (19)` attempt for `token` is allowed at `now_ms`, recording it if so.
    pub fn check_and_record(&mut self, token: &str, now_ms: u64) -> bool {
        let cutoff = now_ms.saturating_sub(self.window_ms);
        while let Some(&(ts, _)) = self.attempts.front() {
            if ts <= cutoff {
                self.attempts.pop_front();
            } else {
                break;
            }
        }
        let fp = fnv1a_64(token.as_bytes());
        let count = self.attempts.iter().filter(|(_, f)| *f == fp).count();
        if count >= self.max_attempts {
            return false;
        }
        self.attempts.push_back((now_ms, fp));
        true
    }

    /// Reset recorded attempts (e.g., after an explicit logout or token replacement).
    pub fn clear(&mut self) {
        self.attempts.clear();
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_sends_do_not_postpone_dead_socket_deadline() {
        let mut tracker = DeadSocketTracker::new();
        tracker.record_send(1_000);
        // Rapid subsequent writes must NOT shift first_send_since_recv_ms.
        tracker.record_send(2_500);
        tracker.record_send(4_900);
        assert_eq!(tracker.first_send_since_recv_ms(), Some(1_000));
        assert!(!tracker.is_dead(5_999, 5_000));
        assert!(tracker.is_dead(6_000, 5_000));

        // Receiving a packet clears the timer.
        tracker.record_recv();
        assert_eq!(tracker.first_send_since_recv_ms(), None);
        assert!(!tracker.is_dead(100_000, 5_000));

        // Connection reset clears timer and advances generation.
        tracker.record_send(10_000);
        let gen0 = tracker.generation();
        tracker.reset_connection();
        assert_eq!(tracker.generation(), gen0 + 1);
        assert_eq!(tracker.first_send_since_recv_ms(), None);
        assert!(!tracker.is_dead(20_000, 5_000));
    }

    #[test]
    fn login_rate_limiter_blocks_rapid_storms_and_recovers_after_window() {
        let mut limiter = LoginRateLimiter::new(2, 10_000);
        assert!(limiter.check_and_record("tok_a", 1_000));
        assert!(limiter.check_and_record("tok_a", 2_000));
        assert!(!limiter.check_and_record("tok_a", 3_000));
        // Distinct token is tracked independently.
        assert!(limiter.check_and_record("tok_b", 3_000));
        // After window elapses, tok_a is permitted again.
        assert!(limiter.check_and_record("tok_a", 11_001));
    }
}
