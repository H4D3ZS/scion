//! Lock-free ring buffer of the last [`RING_FRAMES`] frame samples.
//!
//! One writer (the UI thread, once per vsync) and any number of readers (the `DevTools` sender
//! thread, the HUD, `scion bench`). Each slot is a seqlock: the writer bumps the slot's sequence
//! to odd, stores the packed words, then bumps it to even; a reader keeps a copy only when it saw
//! the same even sequence before and after reading. Neither side ever blocks or allocates.

use std::sync::atomic::{AtomicU64, Ordering, fence};

pub use super::sample::FrameSample;

/// Frames kept in the ring (5 seconds at 60Hz, 2.5 at 120Hz).
pub const RING_FRAMES: usize = 300;

impl FrameSample {
    fn pack(&self) -> [u64; WORDS] {
        let pair = |a: u32, b: u32| (u64::from(a) << 32) | u64::from(b);
        [
            self.frame,
            self.timestamp_us,
            pair(self.budget_us, self.actual_dt_us),
            pair(self.rust_state_us, self.taffy_layout_us),
            pair(self.wire_encode_us, self.native_mount_us),
            pair(self.mutation_ops, self.native_views),
            pair(self.route, self.hw_total_us),
            self.rss_bytes,
            pair(self.hw_layout_us, self.hw_draw_us),
            pair((u32::from(self.active_hz) << 16) | u32::from(self.max_hz), self.hw_sync_us),
            pair(self.motion_step_us, self.input_latency_us),
            u64::from(self.cpu_permille),
        ]
    }

    fn unpack(w: [u64; WORDS]) -> Self {
        let hi = |v: u64| (v >> 32) as u32;
        let lo = |v: u64| v as u32;
        Self {
            frame: w[0],
            timestamp_us: w[1],
            budget_us: hi(w[2]),
            actual_dt_us: lo(w[2]),
            rust_state_us: hi(w[3]),
            taffy_layout_us: lo(w[3]),
            wire_encode_us: hi(w[4]),
            native_mount_us: lo(w[4]),
            mutation_ops: hi(w[5]),
            native_views: lo(w[5]),
            route: hi(w[6]),
            hw_total_us: lo(w[6]),
            rss_bytes: w[7],
            hw_layout_us: hi(w[8]),
            hw_draw_us: lo(w[8]),
            active_hz: (hi(w[9]) >> 16) as u16,
            max_hz: hi(w[9]) as u16,
            hw_sync_us: lo(w[9]),
            motion_step_us: hi(w[10]),
            input_latency_us: lo(w[10]),
            cpu_permille: w[11] as u16,
        }
    }
}

const WORDS: usize = 12;

struct Slot {
    seq: AtomicU64,
    words: [AtomicU64; WORDS],
}

impl Slot {
    const fn new() -> Self {
        Self { seq: AtomicU64::new(0), words: [const { AtomicU64::new(0) }; WORDS] }
    }
}

/// The seqlock ring. Use the process-wide [`FRAMES`] instance.
pub struct TelemetryRing {
    slots: [Slot; RING_FRAMES],
    /// Index of the next frame to write (frames are numbered from 1).
    next: AtomicU64,
}

impl TelemetryRing {
    /// An empty ring.
    #[must_use]
    pub const fn new() -> Self {
        Self { slots: [const { Slot::new() }; RING_FRAMES], next: AtomicU64::new(1) }
    }

    /// Appends `sample` (its `frame` is assigned here) and returns the frame index. Single writer.
    pub fn push(&self, mut sample: FrameSample) -> u64 {
        let frame = self.next.load(Ordering::Relaxed);
        sample.frame = frame;
        let slot = &self.slots[(frame as usize) % RING_FRAMES];
        let seq = slot.seq.load(Ordering::Relaxed);
        slot.seq.store(seq.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        for (word, value) in slot.words.iter().zip(sample.pack()) {
            word.store(value, Ordering::Relaxed);
        }
        slot.seq.store(seq.wrapping_add(2), Ordering::Release);
        self.next.store(frame + 1, Ordering::Release);
        frame
    }

    /// The newest frame index written, `0` before the first frame.
    #[must_use]
    pub fn latest_frame(&self) -> u64 {
        self.next.load(Ordering::Acquire).saturating_sub(1)
    }

    /// Frame `frame` if it is still in the ring and was not being overwritten while read.
    #[must_use]
    pub fn get(&self, frame: u64) -> Option<FrameSample> {
        if frame == 0 {
            return None;
        }
        let slot = &self.slots[(frame as usize) % RING_FRAMES];
        for _ in 0..4 {
            let before = slot.seq.load(Ordering::Acquire);
            if before % 2 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let mut words = [0u64; WORDS];
            for (out, word) in words.iter_mut().zip(&slot.words) {
                *out = word.load(Ordering::Relaxed);
            }
            fence(Ordering::Acquire);
            if slot.seq.load(Ordering::Relaxed) == before {
                let sample = FrameSample::unpack(words);
                return (sample.frame == frame).then_some(sample);
            }
        }
        None
    }

    /// Up to `count` most recent frames, oldest first.
    #[must_use]
    pub fn recent(&self, count: usize) -> Vec<FrameSample> {
        self.since(self.latest_frame().saturating_sub(count.min(RING_FRAMES) as u64))
    }

    /// Every frame newer than `after` still in the ring, oldest first.
    #[must_use]
    pub fn since(&self, after: u64) -> Vec<FrameSample> {
        let latest = self.latest_frame();
        let first = after.saturating_add(1).max(latest.saturating_sub(RING_FRAMES as u64 - 1));
        (first..=latest).filter_map(|f| self.get(f)).collect()
    }
}

impl Default for TelemetryRing {
    fn default() -> Self {
        Self::new()
    }
}

/// The process-wide frame ring written by the platform mounters.
pub static FRAMES: TelemetryRing = TelemetryRing::new();

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn sample(i: u32) -> FrameSample {
        FrameSample { budget_us: 16_667, actual_dt_us: 16_000 + i, rust_state_us: i, rss_bytes: u64::from(i) << 20, ..FrameSample::default() }
    }

    #[test]
    fn packs_every_field_and_wraps() {
        let ring = TelemetryRing::new();
        assert!(ring.recent(10).is_empty());
        let s = FrameSample {
            timestamp_us: 9, budget_us: 8_333, actual_dt_us: 9_000, rust_state_us: 1, taffy_layout_us: 2,
            wire_encode_us: 3, native_mount_us: 4, mutation_ops: 5, native_views: 6, route: 7,
            rss_bytes: 123_456_789, hw_total_us: 8, hw_layout_us: 10, hw_draw_us: 11, frame: 0,
            hw_sync_us: 12, active_hz: 120, max_hz: 165, motion_step_us: 13, input_latency_us: 14,
            cpu_permille: 1_500,
        };
        let f = ring.push(s);
        assert_eq!(ring.get(f), Some(FrameSample { frame: 1, ..s }));
        for i in 0..700 {
            ring.push(sample(i));
        }
        let recent = ring.recent(1_000);
        assert_eq!(recent.len(), RING_FRAMES);
        assert_eq!(recent.last().map(|s| s.frame), Some(701));
        assert!(recent.windows(2).all(|w| w[1].frame == w[0].frame + 1));
        assert_eq!(ring.get(1), None, "overwritten frames are gone");
        assert_eq!(ring.since(699).len(), 2);
    }

    #[test]
    fn concurrent_readers_never_see_torn_samples() {
        let ring: Arc<TelemetryRing> = Arc::new(TelemetryRing::new());
        let writer = {
            let ring = Arc::clone(&ring);
            std::thread::spawn(move || {
                for i in 0..20_000u32 {
                    // Every field derives from `i`, so a torn read is detectable.
                    ring.push(FrameSample { rust_state_us: i, taffy_layout_us: i, native_views: i, rss_bytes: u64::from(i), ..FrameSample::default() });
                }
            })
        };
        let mut checked = 0;
        while !writer.is_finished() {
            for s in ring.recent(64) {
                assert!(s.rust_state_us == s.taffy_layout_us && s.native_views == s.rust_state_us && s.rss_bytes == u64::from(s.rust_state_us));
                assert_eq!(u64::from(s.rust_state_us) + 1, s.frame);
                checked += 1;
            }
        }
        writer.join().unwrap();
        assert!(checked > 0);
    }

    #[test]
    fn jank_rule_is_budget_times_1_15() {
        let at = |dt| FrameSample { budget_us: 8_333, actual_dt_us: dt, ..FrameSample::default() };
        // 8_333 * 1.15 = 9_582.95
        assert!(!at(9_582).dropped());
        assert!(at(9_583).dropped());
        assert!(!FrameSample::default().dropped(), "no budget, never dropped");
    }
}
