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
    /// Displayed frames per second (from vsync intervals; from work time on host). Like the
    /// percentiles, it leaves out frames without an interval ([`FrameSample::untimed`]).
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
    /// Mean of that spent on events, signals and reactive re-evaluation, in microseconds.
    pub state_us: f64,
    /// Mean of that spent in `taffy` layout and pixel snapping, in microseconds.
    pub layout_us: f64,
    /// Mean native mount time per busy frame, in ms.
    pub native_mount_ms: f64,
    /// Highest memory footprint seen, in bytes.
    pub peak_rss_bytes: u64,
    /// Latest memory footprint, in bytes.
    pub rss_bytes: u64,
    /// Growth in memory footprint across the window (last minus first), in bytes. Negative values
    /// are clamped to `0`: a window that ends lower than it started did not grow.
    pub rss_growth_bytes: u64,
    /// Median refresh rate the frames ran at (whole Hz; 0 for host runs).
    pub active_hz: u16,
    /// The panel's highest refresh rate (latest frame).
    pub max_hz: u16,
    /// Mean time spent stepping the motion engine per busy frame, in microseconds.
    pub motion_step_us: f64,
    /// 95th percentile of the framework's share of touch-to-render, over the frames that carried
    /// input, in ms. `0.0` when no input reached Rust during the window.
    pub input_p95_ms: f64,
    /// Worst touch-to-render frame in the window, in ms.
    pub input_max_ms: f64,
    /// CPU use over the window, in thousandths of one core: each frame's reading weighted by how long
    /// the frame took. `0.0` where the platform reports none.
    pub cpu_permille: f64,
    /// Highest CPU use seen over one vsync interval, in thousandths of one core.
    pub peak_cpu_permille: u16,
    /// Milliseconds from the framework's entry point to its first frame; see
    /// [`devtools::startup_ms`](super::frame::startup_ms). `0.0` outside a measured process.
    pub startup_ms: f64,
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
        let mut times: Vec<f64> = samples.iter().filter(|s| !s.untimed()).map(FrameSample::frame_ms).collect();
        times.sort_by(f64::total_cmp);
        let mean_ms = times.iter().sum::<f64>() / times.len().max(1) as f64;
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
            state_us: busy.iter().fold(0.0, |a, s| a + f64::from(s.rust_state_us)) / busy_n,
            layout_us: busy.iter().fold(0.0, |a, s| a + f64::from(s.taffy_layout_us)) / busy_n,
            native_mount_ms: busy.iter().fold(0.0, |a, s| a + f64::from(s.native_mount_us)) / busy_n / 1000.0,
            active_hz: {
                let mut hz: Vec<u16> = samples.iter().map(|s| s.active_hz).collect();
                hz.sort_unstable();
                hz[hz.len() / 2]
            },
            max_hz: samples.last().map_or(0, |s| s.max_hz),
            peak_rss_bytes: samples.iter().map(|s| s.rss_bytes).max().unwrap_or_default(),
            rss_bytes: samples.last().map_or(0, |s| s.rss_bytes),
            rss_growth_bytes: {
                let first = samples.iter().map(|s| s.rss_bytes).find(|rss| *rss > 0).unwrap_or_default();
                samples.last().map_or(0, |s| s.rss_bytes).saturating_sub(first)
            },
            motion_step_us: busy.iter().fold(0.0, |a, s| a + f64::from(s.motion_step_us)) / busy_n,
            input_p95_ms: {
                let mut latencies: Vec<f64> =
                    samples.iter().filter(|s| s.input_latency_us > 0).map(|s| f64::from(s.input_latency_us) / 1000.0).collect();
                latencies.sort_by(f64::total_cmp);
                percentile(&latencies, 0.95)
            },
            input_max_ms: samples.iter().map(|s| s.input_latency_us).max().map_or(0.0, |us| f64::from(us) / 1000.0),
            // A zero is a reading: Android counts CPU time in 10 ms ticks, so most frames of a process
            // that uses little of it read zero, and the mean of the others is several times too high.
            cpu_permille: {
                let (used, time) = samples.iter().filter(|s| !s.untimed()).fold((0.0, 0.0), |(used, time), s| {
                    let dt = f64::from(s.actual_dt_us.max(1));
                    (used + f64::from(s.cpu_permille) * dt, time + dt)
                });
                if time > 0.0 { used / time } else { 0.0 }
            },
            peak_cpu_permille: samples.iter().map(|s| s.cpu_permille).max().unwrap_or_default(),
            // Filled by whoever knows: a host run from its own process, a device run from the
            // app's `hello`. Samples alone cannot say when the app started.
            startup_ms: 0.0,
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
    fn motion_input_and_cpu_summarize_only_the_frames_that_have_them() {
        let frame = |motion, input, cpu| FrameSample {
            budget_us: 8_333,
            actual_dt_us: 8_333,
            rust_state_us: 100,
            motion_step_us: motion,
            input_latency_us: input,
            cpu_permille: cpu,
            ..FrameSample::default()
        };
        // Two frames carried a touch; the idle ones must not drag the latency down.
        let s = FrameStats::from_samples(&[frame(200, 0, 300), frame(400, 4_000, 0), frame(600, 12_000, 900)]);
        assert_eq!(s.motion_step_us, 400.0, "mean over the busy frames");
        assert_eq!(s.input_p95_ms, 12.0, "the worst of the two frames that had input");
        assert_eq!(s.input_max_ms, 12.0);
        assert_eq!(s.cpu_permille, 400.0, "a frame that used no CPU counts as one");
        assert_eq!((s.state_us, s.layout_us), (100.0, 0.0), "state and layout are reported apart");
        assert_eq!(s.peak_cpu_permille, 900);
        let quiet = FrameStats::from_samples(&[frame(0, 0, 0)]);
        assert_eq!((quiet.input_p95_ms, quiet.input_max_ms, quiet.cpu_permille), (0.0, 0.0, 0.0));
        // Motion is Rust work like any other: it counts towards the frame's time.
        assert_eq!(frame(900, 0, 0).work_us(), 1_000);
    }

    #[test]
    fn cpu_use_is_not_the_mean_of_the_ticks_alone() {
        // Android counts CPU time in 10 ms ticks. A process that uses a tenth of a core at 60 Hz reads
        // 600 on one frame in six and 0 on the others.
        let frames: Vec<FrameSample> = (0..60)
            .map(|i| FrameSample {
                timestamp_us: 1 + i * 16_667,
                budget_us: 16_667,
                actual_dt_us: 16_667,
                cpu_permille: if i % 6 == 0 { 600 } else { 0 },
                ..FrameSample::default()
            })
            .collect();
        let s = FrameStats::from_samples(&frames);
        assert!((s.cpu_permille - 100.0).abs() < 1e-9, "{}", s.cpu_permille);
        // A late frame spans more time than one on time, and its reading is a rate over all of it.
        let late = [(16_667, 1_000), (50_001, 200)].map(|(actual_dt_us, cpu_permille)| FrameSample {
            timestamp_us: 1,
            budget_us: 16_667,
            actual_dt_us,
            cpu_permille,
            ..FrameSample::default()
        });
        assert!((FrameStats::from_samples(&late).cpu_permille - 400.0).abs() < 1e-9);
    }

    #[test]
    fn the_first_frame_after_an_idle_stop_is_not_a_fast_one() {
        let frame = |actual_dt_us| FrameSample {
            timestamp_us: 5_000_000,
            budget_us: 16_667,
            actual_dt_us,
            rust_state_us: 200,
            ..FrameSample::default()
        };
        // Both hosts report no interval when the frame clock starts again. The 0.2 ms of work such a
        // frame did is not how long it was on screen.
        let s = FrameStats::from_samples(&[frame(0), frame(0), frame(16_667)]);
        assert_eq!((s.p50_ms, s.frames, s.busy_frames), (16.667, 3, 3));
        assert!((s.fps - 60.0).abs() < 0.01, "{}", s.fps);
        // A host run has no display, no timestamps, and its work is all there is.
        let host = FrameSample { rust_state_us: 200, ..FrameSample::default() };
        assert_eq!(FrameStats::from_samples(&[host]).p50_ms, 0.2);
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
        assert_eq!(s.rss_growth_bytes, 10 << 20, "memory ends 10 MB above where the window started");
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
