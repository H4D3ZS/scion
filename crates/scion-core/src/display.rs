//! Refresh-rate-agnostic display pacing shared by the platform mounters.
//!
//! Nothing in Scion assumes 60 or 120Hz. The mounters report the panel's capabilities (its
//! highest refresh rate, Low Power / Battery Saver, Android adaptive refresh support) and the
//! refresh rate each vsync actually ran at; everything else derives from those:
//!
//! - **Frame budget:** `1_000_000 / active_hz` microseconds (16_667us at 60Hz, 6_061us at 165Hz,
//!   4_167us at 240Hz), and a frame is dropped when it overruns that by 15%.
//! - **Pacing:** [`frame_rate_range`] turns the current [`Demand`] into the range a display link
//!   or frame-rate vote should request. `Idle` means "stop ticking", which lets LTPO panels fall
//!   to 1-10Hz; `Interactive` (springs, gestures, timers, touch-reactive shaders) asks for the
//!   panel maximum; `Ambient` (decorative shaders) asks for the maximum too, but is capped at
//!   [`LOW_POWER_AMBIENT_HZ`] in Low Power / Battery Saver mode.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

/// Frame rate ambient (non-interactive) animation is capped to in Low Power / Battery Saver.
pub const LOW_POWER_AMBIENT_HZ: f32 = 30.0;
/// Floor of interactive ranges: never ask the panel to drop below this while animating.
pub const INTERACTIVE_FLOOR_HZ: f32 = 60.0;
/// A frame is dropped when its interval exceeds the budget by this factor.
pub const JANK_FACTOR: f64 = 1.15;

/// What the display currently offers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayCaps {
    /// Highest refresh rate the panel supports (60, 90, 120, 144, 165, 185, 240, ...).
    pub max_hz: f32,
    /// iOS Low Power Mode / Android Battery Saver.
    pub low_power: bool,
    /// Android adaptive refresh rate (`Display.hasArrSupport`, API 36+); ProMotion on iOS.
    pub adaptive: bool,
}

impl Default for DisplayCaps {
    fn default() -> Self {
        Self { max_hz: 60.0, low_power: false, adaptive: false }
    }
}

/// How much the app needs the display right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Demand {
    /// Nothing is moving: stop ticking.
    Idle,
    /// Decorative motion (ambient shaders, the perf HUD).
    Ambient,
    /// Springs, gestures, scrolling, pending timers, touch-reactive shaders.
    Interactive,
}

/// A display-link / frame-rate-vote range in Hz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameRateRange {
    /// Lowest acceptable rate.
    pub min: f32,
    /// Highest useful rate.
    pub max: f32,
    /// Preferred rate.
    pub preferred: f32,
}

/// The range to request for `demand` on `caps`; `None` means pause the ticker.
#[must_use]
pub fn frame_rate_range(caps: DisplayCaps, demand: Demand) -> Option<FrameRateRange> {
    let max = caps.max_hz.max(1.0);
    let top = match demand {
        Demand::Idle => return None,
        Demand::Ambient if caps.low_power => max.min(LOW_POWER_AMBIENT_HZ),
        Demand::Ambient | Demand::Interactive => max,
    };
    Some(FrameRateRange { min: INTERACTIVE_FLOOR_HZ.min(top), max: top, preferred: top })
}

/// Frame budget in microseconds at `hz`.
#[must_use]
pub fn budget_us(hz: f32) -> u32 {
    if hz <= 0.0 { 0 } else { (1_000_000.0 / f64::from(hz)).round() as u32 }
}

/// The interval above which a frame at `hz` counts as dropped, in microseconds.
#[must_use]
pub fn jank_threshold_us(hz: f32) -> u32 {
    (f64::from(budget_us(hz)) * JANK_FACTOR).floor() as u32
}

/// The refresh rate a frame budget corresponds to, snapped to whole Hz.
#[must_use]
pub fn hz_for_budget(budget_us: u32) -> f32 {
    if budget_us == 0 { 0.0 } else { (1_000_000.0 / f64::from(budget_us)).round() as f32 }
}

static MAX_HZ_BITS: AtomicU32 = AtomicU32::new(0x4270_0000); // 60.0
static ACTIVE_HZ_BITS: AtomicU32 = AtomicU32::new(0x4270_0000);
static LOW_POWER: AtomicBool = AtomicBool::new(false);
static ADAPTIVE: AtomicBool = AtomicBool::new(false);

/// Publishes the display's capabilities (mounters, on mount and on screen / power changes).
pub fn set_caps(caps: DisplayCaps) {
    MAX_HZ_BITS.store(caps.max_hz.to_bits(), Ordering::Relaxed);
    LOW_POWER.store(caps.low_power, Ordering::Relaxed);
    ADAPTIVE.store(caps.adaptive, Ordering::Relaxed);
}

/// The current display capabilities.
#[must_use]
pub fn caps() -> DisplayCaps {
    DisplayCaps {
        max_hz: f32::from_bits(MAX_HZ_BITS.load(Ordering::Relaxed)),
        low_power: LOW_POWER.load(Ordering::Relaxed),
        adaptive: ADAPTIVE.load(Ordering::Relaxed),
    }
}

/// Publishes the refresh rate the latest vsync ran at.
pub fn set_active_hz(hz: f32) {
    ACTIVE_HZ_BITS.store(hz.to_bits(), Ordering::Relaxed);
}

/// The refresh rate the latest vsync ran at (the panel maximum until the first vsync).
#[must_use]
pub fn active_hz() -> f32 {
    f32::from_bits(ACTIVE_HZ_BITS.load(Ordering::Relaxed))
}

/// Longest single clock step, so a resumed app does not fast-forward through a long pause.
pub const MAX_CLOCK_STEP_MS: u64 = 100;

/// Converts presentation timestamps into whole-millisecond virtual-clock steps without drift.
///
/// At 240Hz a frame lasts 4.1667ms; truncating each step to 4ms would run timers 4% slow, and
/// rounding to 5ms 20% fast. `FrameClock` carries the remainder, so any refresh rate (and rates
/// that change frame to frame on adaptive panels) advances the clock by exactly the elapsed time.
///
/// There are two ways to have no frames. A host whose app shows something that does not change [rests](Self::rest): the time goes
/// on, and [`wake`](Self::wake) says how much of it there was. An app that left the screen is [reset](Self::reset): its clock stands
/// still, and goes on where it was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameClock {
    last_ns: Option<u64>,
    carry_ns: u64,
    /// Since when there are no frames because none are needed.
    resting: Option<Instant>,
}

impl FrameClock {
    /// A clock that has not seen a frame.
    #[must_use]
    pub const fn new() -> Self {
        Self { last_ns: None, carry_ns: 0, resting: None }
    }

    /// Whole milliseconds elapsed since the previous frame for a frame presented at
    /// `presented_ns` (the first frame, and any step back in time, yields 0).
    pub fn advance(&mut self, presented_ns: u64) -> u64 {
        self.resting = None;
        let Some(last) = self.last_ns.replace(presented_ns) else {
            return 0;
        };
        if presented_ns <= last {
            return 0;
        }
        let total = (presented_ns - last) + self.carry_ns;
        let ms = total / 1_000_000;
        if ms > MAX_CLOCK_STEP_MS {
            self.carry_ns = 0;
            return MAX_CLOCK_STEP_MS;
        }
        self.carry_ns = total % 1_000_000;
        ms
    }

    /// There are no frames from `at` on, because nothing needs one. A clock that rests already goes on with that.
    pub fn rest(&mut self, at: Instant) {
        let since = self.resting.unwrap_or(at);
        *self = Self { resting: Some(since), ..Self::new() };
    }

    /// Whole milliseconds that the clock has rested and not told yet. A host asks before it lets anything look at the time or set
    /// a timer: one that is set by a clock that is behind would be due too early. It rests on until the next frame.
    pub fn wake(&mut self, at: Instant) -> u64 {
        let Some(since) = self.resting else { return 0 };
        let whole = at.saturating_duration_since(since).as_millis().min(u128::from(u64::MAX)) as u64;
        self.resting = since.checked_add(std::time::Duration::from_millis(whole));
        whole
    }

    /// Forgets the previous frame, and that it rested: the app was not on the screen, and its time stood still.
    pub fn reset(&mut self) {
        *self = Self::new();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets_and_jank_thresholds_scale_with_any_refresh_rate() {
        for (hz, budget, threshold) in [
            (60.0, 16_667, 19_167),
            (90.0, 11_111, 12_777),
            (120.0, 8_333, 9_582),
            (144.0, 6_944, 7_985),
            (165.0, 6_061, 6_970),
            (185.0, 5_405, 6_215),
            (200.0, 5_000, 5_750),
            (240.0, 4_167, 4_792),
        ] {
            assert_eq!(budget_us(hz), budget, "{hz}Hz budget");
            assert_eq!(jank_threshold_us(hz), threshold, "{hz}Hz threshold");
            assert_eq!(hz_for_budget(budget), hz);
        }
        assert_eq!(budget_us(0.0), 0);
    }

    #[test]
    fn pacing_follows_demand_panel_and_power() {
        let pro = DisplayCaps { max_hz: 165.0, low_power: false, adaptive: true };
        assert_eq!(frame_rate_range(pro, Demand::Idle), None, "idle stops the ticker");
        assert_eq!(frame_rate_range(pro, Demand::Interactive), Some(FrameRateRange { min: 60.0, max: 165.0, preferred: 165.0 }));
        assert_eq!(frame_rate_range(pro, Demand::Ambient).map(|r| r.preferred), Some(165.0));
        let saver = DisplayCaps { low_power: true, ..pro };
        assert_eq!(frame_rate_range(saver, Demand::Ambient), Some(FrameRateRange { min: 30.0, max: 30.0, preferred: 30.0 }));
        assert_eq!(frame_rate_range(saver, Demand::Interactive).map(|r| r.preferred), Some(165.0), "touch stays fast");
        let basic = DisplayCaps { max_hz: 48.0, ..DisplayCaps::default() };
        assert_eq!(frame_rate_range(basic, Demand::Interactive), Some(FrameRateRange { min: 48.0, max: 48.0, preferred: 48.0 }));
    }

    #[test]
    fn caps_round_trip_through_the_globals() {
        let caps = DisplayCaps { max_hz: 240.0, low_power: true, adaptive: true };
        set_caps(caps);
        assert_eq!(super::caps(), caps);
        set_active_hz(144.0);
        assert_eq!(active_hz(), 144.0);
        set_caps(DisplayCaps::default());
    }

    #[test]
    fn frame_clock_never_drifts_at_any_rate() {
        for hz in [60u64, 90, 120, 144, 165, 185, 240, 360] {
            let mut clock = FrameClock::new();
            let frame_ns = 1_000_000_000 / hz;
            let mut total = clock.advance(5_000_000_000);
            for i in 1..=hz {
                total += clock.advance(5_000_000_000 + i * frame_ns);
            }
            // `hz` frames of 1/hz s each: one second, give or take the integer frame length.
            assert!((999..=1_000).contains(&total), "{hz}Hz advanced {total}ms");
        }
        let mut clock = FrameClock::new();
        clock.advance(1_000_000);
        assert_eq!(clock.advance(10_000_000_000), MAX_CLOCK_STEP_MS, "long pauses are capped");
        assert_eq!(clock.advance(5_000_000), 0, "time never runs backwards");
        clock.reset();
        assert_eq!(clock.advance(20_000_000), 0);
    }

    #[test]
    fn time_goes_on_while_a_clock_rests_and_stands_still_while_the_app_is_away() {
        let began = Instant::now();
        let at = |us: u64| began + std::time::Duration::from_micros(us);
        let mut clock = FrameClock::new();
        clock.advance(1_000_000_000);
        assert_eq!(clock.wake(at(0)), 0, "it does not rest");

        clock.rest(at(0));
        clock.rest(at(400_000));
        assert_eq!(clock.wake(at(1_800_000_700)), 1_800_000, "half an hour, all of it and not 100 ms");
        assert_eq!(clock.wake(at(1_800_001_500)), 1, "each millisecond once, and no part of one is lost");
        assert_eq!(clock.advance(5_000_000_000), 0, "the next frame does not count it again");
        assert_eq!((clock.wake(at(9_000_000_000)), clock.advance(5_016_000_000)), (0, 16));

        clock.rest(at(0));
        clock.reset();
        assert_eq!(clock.wake(at(1_800_000_000)), 0, "the app goes on where it was");
    }

    /// What a host does when somebody touches a screen that nothing happened on for a while.
    #[test]
    fn a_timer_that_is_set_after_a_rest_waits_all_of_its_time() {
        let began = Instant::now();
        let (mut rt, mut clock) = (crate::Runtime::new(), FrameClock::new());
        let rang = std::rc::Rc::new(std::cell::Cell::new(false));
        let before = rt.clock().now_ms();
        clock.rest(began);
        rt.advance_clock(clock.wake(began + std::time::Duration::from_secs(10)));
        assert_eq!(rt.clock().now_ms() - before, 10_000, "somebody who asks how long it has been is told");
        let ring = std::rc::Rc::clone(&rang);
        rt.schedule_after(300, move || ring.set(true));
        rt.advance_clock(clock.advance(1));
        rt.advance_clock(290);
        assert!(!rang.get(), "290 ms are not 300");
        rt.advance_clock(10);
        assert!(rang.get());
    }
}
