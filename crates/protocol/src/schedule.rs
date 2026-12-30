use std::time::{Duration, Instant};

pub const ANIMATION_INTERVAL: Duration = Duration::from_millis(50);
pub const KEEP_ALIVE_INTERVAL: Duration = Duration::from_millis(1200);

pub fn fnv1a64(data: &[u8]) -> u64 {
    let mut hash = 14695981039346656037u64;
    for byte in data {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    hash
}

#[derive(Debug, Default)]
pub struct FramePump {
    keep_alive: Duration,
    last_hash: u64,
    has_last: bool,
    last_sent: Option<Instant>,
}
impl FramePump {
    pub fn new(keep_alive: Duration) -> Self {
        Self {
            keep_alive,
            ..Self::default()
        }
    }
    pub fn should_send(&mut self, frame: &[u8], now: Instant) -> bool {
        let hash = fnv1a64(frame);
        if self.has_last
            && hash == self.last_hash
            && self
                .last_sent
                .is_some_and(|last| now.duration_since(last) < self.keep_alive)
        {
            return false;
        }
        self.last_hash = hash;
        self.has_last = true;
        self.last_sent = Some(now);
        true
    }
}

#[derive(Debug)]
pub struct DisplayScheduler {
    next_render: Instant,
    last_sent: Option<Instant>,
    origin: Instant,
}
impl DisplayScheduler {
    pub fn new(origin: Instant) -> Self {
        Self {
            next_render: origin,
            last_sent: None,
            origin,
        }
    }
    pub fn can_render(&self, now: Instant) -> bool {
        now >= self.next_render
    }
    pub fn should_send(&self, now: Instant, changed: bool) -> bool {
        changed
            || self
                .last_sent
                .is_none_or(|last| now.duration_since(last) >= KEEP_ALIVE_INTERVAL)
    }
    pub fn mark_rendered_static(&mut self, now: Instant) {
        self.next_render = now + ANIMATION_INTERVAL;
    }
    pub fn align_animation(&mut self, now: Instant) {
        let elapsed = now.duration_since(self.origin).as_nanos() % ANIMATION_INTERVAL.as_nanos();
        let next_offset = ANIMATION_INTERVAL.as_nanos() - elapsed;
        self.next_render = now + Duration::from_nanos(next_offset as u64);
    }
    pub fn mark_sent(&mut self, now: Instant) {
        self.last_sent = Some(now);
    }
    pub fn remaining(&self, now: Instant) -> Duration {
        self.last_sent.map_or(KEEP_ALIVE_INTERVAL, |last| {
            (last + KEEP_ALIVE_INTERVAL).saturating_duration_since(now)
        })
    }
    pub fn wait(&self, now: Instant, animated: bool) -> Duration {
        let keep_alive = self.last_sent.map_or(Duration::ZERO, |last| {
            (last + KEEP_ALIVE_INTERVAL).saturating_duration_since(now)
        });
        let work = if animated {
            self.next_render.saturating_duration_since(now)
        } else {
            Duration::from_millis(100)
        };
        keep_alive.min(work).max(Duration::from_millis(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_alive_does_not_require_rerender() {
        let start = Instant::now();
        let mut s = DisplayScheduler::new(start);
        s.mark_sent(start);
        assert!(!s.should_send(start + Duration::from_millis(1199), false));
        assert!(s.should_send(start + Duration::from_millis(1200), false));
        assert!(s.should_send(start + Duration::from_millis(1), true));
    }

    #[test]
    fn late_wakeups_stay_aligned_to_clip_origin() {
        let start = Instant::now();
        let mut s = DisplayScheduler::new(start);
        s.align_animation(start + Duration::from_millis(58));
        assert!(!s.can_render(start + Duration::from_millis(99)));
        assert!(s.can_render(start + Duration::from_millis(100)));
    }
}
