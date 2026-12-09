//! One frame of telemetry, shared by the on-device recorder and host tools.

/// Telemetry for one displayed frame (one vsync interval).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameSample {
    /// Monotonic frame index, starting at 1.
    pub frame: u64,
    /// Vsync timestamp in microseconds (platform clock).
    pub timestamp_us: u64,
    /// Hardware frame budget: `8333`us at 120Hz, `16667`us at 60Hz.
    pub budget_us: u32,
    /// Measured interval since the previous vsync.
    pub actual_dt_us: u32,
    /// Event dispatch, signal propagation and reactive re-evaluation.
    pub rust_state_us: u32,
    /// `taffy` layout and pixel snapping.
    pub taffy_layout_us: u32,
    /// Packing `MutationOp`s for the platform (Android packed arrays; `0` on iOS).
    pub wire_encode_us: u32,
    /// Applying ops to native views.
    pub native_mount_us: u32,
    /// `MutationOp`s applied this frame.
    pub mutation_ops: u32,
    /// Live native views after the frame.
    pub native_views: u32,
    /// Interned route index (`devtools::route_name` resolves it on device).
    pub route: u32,
    /// Physical memory footprint in bytes (iOS `phys_footprint`, Android native heap + Java heap).
    pub rss_bytes: u64,
    /// Android `FrameMetrics.TOTAL_DURATION` (0 elsewhere).
    pub hw_total_us: u32,
    /// Android `FrameMetrics.LAYOUT_MEASURE_DURATION`.
    pub hw_layout_us: u32,
    /// Android `FrameMetrics.DRAW_DURATION`.
    pub hw_draw_us: u32,
}

/// A frame counts as dropped when its interval exceeds the budget by more than 15%.
pub const JANK_FACTOR: f64 = 1.15;

impl FrameSample {
    /// Rust work this frame: state + layout + encode + mount.
    #[must_use]
    pub const fn work_us(&self) -> u32 {
        self.rust_state_us
            .saturating_add(self.taffy_layout_us)
            .saturating_add(self.wire_encode_us)
            .saturating_add(self.native_mount_us)
    }

    /// Whether the display missed this frame: `actual_dt > budget * 1.15`.
    #[must_use]
    pub fn dropped(&self) -> bool {
        self.budget_us > 0 && f64::from(self.actual_dt_us) > f64::from(self.budget_us) * JANK_FACTOR
    }

    /// Frame time in milliseconds: the vsync interval on device, the Rust work when there is no
    /// display (host benchmarks).
    #[must_use]
    pub fn frame_ms(&self) -> f64 {
        let us = if self.actual_dt_us > 0 { self.actual_dt_us } else { self.work_us() };
        f64::from(us) / 1000.0
    }
}
