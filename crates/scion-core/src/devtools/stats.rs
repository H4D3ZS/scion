//! Frame statistics shared by the HUD, `scion devtools` and `scion bench`.

use super::sample::FrameSample;

/// Health of one frame, for the HUD sparkline and the timeline colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameHealth {
    /// On time with headroom.
    Good,
    /// On time, but Rust work used more than half the budget or the interval ran over 5%.
    Warn,
    /// Dropped: the interval exceeded the budget by more than 15%.
    Jank,
}

impl FrameHealth {
    /// Classifies `sample`.
    #[must_use]
    pub fn of(sample: &FrameSample) -> Self {
        if sample.dropped() {
            Self::Jank
        } else if sample.budget_us > 0
            && (sample.work_us() * 2 > sample.budget_us
                || f64::from(sample.actual_dt_us) > f64::from(sample.budget_us) * 1.05)
        {
            Self::Warn
        } else {
            Self::Good
        }
    }

    /// Sparkline color `0xRRGGBBAA` (green / amber / red).
    #[must_use]
    pub const fn rgba(self) -> u32 {
        match self {
            Self::Good => 0x34C7_59FF,
            Self::Warn => 0xFF9F_0AFF,
            Self::Jank => 0xFF45_3AFF,
        }
    }
}

/// Summary of a window of frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameStats {
    /// Frames summarized.
    pub frames: usize,
    /// Displayed frames per second (from vsync intervals; from work time on host).
    pub fps: f64,
    /// Dropped (janky) frames.
    pub dropped: usize,
    /// Median frame time in ms.
    pub p50_ms: f64,
    /// 95th percentile frame time.
    pub p95_ms: f64,
    /// 99th percentile frame time.
    pub p99_ms: f64,
    /// 99.9th percentile frame time.
    pub p999_ms: f64,
    /// Worst frame time.
    pub max_ms: f64,
    /// Frames that did Rust work (idle vsyncs excluded from the stage means).
    pub busy_frames: usize,
    /// Mean Rust state + layout time per busy frame, in microseconds.
    pub rust_taffy_us: f64,
    /// Mean native mount time per busy frame, in ms.
    pub native_mount_ms: f64,
    /// Highest memory footprint seen, in bytes.
    pub peak_rss_bytes: u64,
    /// Latest memory footprint, in bytes.
    pub rss_bytes: u64,
    /// Median refresh rate the frames ran at (whole Hz; 0 for host runs).
    pub active_hz: u16,
    /// The panel's highest refresh rate (latest frame).
    pub max_hz: u16,
}

/// Nearest-rank percentile of an ascending slice (`q` in `0.0..=1.0`).
#[must_use]
pub fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (q.clamp(0.0, 1.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

impl FrameStats {
    /// Statistics over `samples`.
    #[must_use]
    pub fn from_samples(samples: &[FrameSample]) -> Self {
        if samples.is_empty() {
            return Self::default();
        }
        let n = samples.len() as f64;
        let mut times: Vec<f64> = samples.iter().map(FrameSample::frame_ms).collect();
        times.sort_by(f64::total_cmp);
        let mean_ms = times.iter().sum::<f64>() / n;
        let busy: Vec<&FrameSample> = samples.iter().filter(|s| s.work_us() > 0).collect();
        let busy_n = busy.len().max(1) as f64;
        Self {
            frames: samples.len(),
            fps: if mean_ms > 0.0 { 1000.0 / mean_ms } else { 0.0 },
            dropped: samples.iter().filter(|s| s.dropped()).count(),
            p50_ms: percentile(&times, 0.50),
            p95_ms: percentile(&times, 0.95),
            p99_ms: percentile(&times, 0.99),
            p999_ms: percentile(&times, 0.999),
            max_ms: times.last().copied().unwrap_or_default(),
            busy_frames: busy.len(),
            // `fold` from +0.0: an empty `sum` of floats is -0.0.
            rust_taffy_us: busy.iter().fold(0.0, |a, s| a + f64::from(s.rust_state_us + s.taffy_layout_us)) / busy_n,
            native_mount_ms: busy.iter().fold(0.0, |a, s| a + f64::from(s.native_mount_us)) / busy_n / 1000.0,
            active_hz: {
                let mut hz: Vec<u16> = samples.iter().map(|s| s.active_hz).collect();
                hz.sort_unstable();
                hz[hz.len() / 2]
            },
            max_hz: samples.last().map_or(0, |s| s.max_hz),
            peak_rss_bytes: samples.iter().map(|s| s.rss_bytes).max().unwrap_or_default(),
            rss_bytes: samples.last().map_or(0, |s| s.rss_bytes),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_use_nearest_rank() {
        let v: Vec<f64> = (1..=1000).map(f64::from).collect();
        assert_eq!(percentile(&v, 0.5), 500.0);
        assert_eq!(percentile(&v, 0.99), 990.0);
        assert_eq!(percentile(&v, 0.999), 999.0);
        assert_eq!(percentile(&v, 1.0), 1000.0);
        assert_eq!(percentile(&[], 0.5), 0.0);
    }

    #[test]
    fn stats_count_drops_fps_and_health() {
        let mut frames: Vec<FrameSample> = (0..119)
            .map(|_| FrameSample { budget_us: 8_333, actual_dt_us: 8_333, rust_state_us: 900, taffy_layout_us: 100, rss_bytes: 50 << 20, ..FrameSample::default() })
            .collect();
        frames.push(FrameSample { budget_us: 8_333, actual_dt_us: 25_000, rss_bytes: 60 << 20, ..FrameSample::default() });
        let s = FrameStats::from_samples(&frames);
        assert_eq!((s.frames, s.dropped), (120, 1));
        // mean interval (119 * 8.333 + 25) / 120 = 8.472ms
        assert!((s.fps - 118.04).abs() < 0.05, "{}", s.fps);
        assert_eq!(s.p50_ms, 8.333);
        assert_eq!(s.max_ms, 25.0);
        assert_eq!(s.peak_rss_bytes, 60 << 20);
        assert_eq!(s.busy_frames, 119, "the idle late frame is excluded from stage means");
        let at = |hz: u16| FrameSample { active_hz: hz, max_hz: 165, budget_us: 6_061, actual_dt_us: 6_061, ..FrameSample::default() };
        let mixed = FrameStats::from_samples(&[at(165), at(165), at(120)]);
        assert_eq!((mixed.active_hz, mixed.max_hz), (165, 165));
        assert_eq!(s.rust_taffy_us, 1_000.0);
        let idle = FrameStats::from_samples(&[FrameSample { budget_us: 8_333, actual_dt_us: 8_333, ..FrameSample::default() }]);
        assert!(idle.rust_taffy_us.is_sign_positive() && idle.native_mount_ms.is_sign_positive());
        assert_eq!(FrameHealth::of(&frames[0]), FrameHealth::Good);
        assert_eq!(FrameHealth::of(&frames[119]), FrameHealth::Jank);
        let busy = FrameSample { budget_us: 8_333, actual_dt_us: 8_333, native_mount_us: 5_000, ..FrameSample::default() };
        assert_eq!(FrameHealth::of(&busy), FrameHealth::Warn);
    }
}
