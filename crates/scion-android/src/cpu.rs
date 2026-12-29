//! Process CPU use, read from `/proc/self/stat`, for the frame telemetry `scion bench` collects.
//!
//! Field 14 (`utime`) and field 15 (`stime`) of that line are the process's user and system time
//! in clock ticks since it started. Android fixes `USER_HZ` at 100, so one tick is 10ms; a frame
//! that uses less than a tick reads as part of a later frame's share, which is why the rate is
//! measured over the interval between two `Choreographer` frames rather than inside one.

use std::cell::Cell;

/// Clock ticks per second on Android (`USER_HZ`, fixed at 100 on every Android ABI).
const USER_HZ: u64 = 100;

thread_local! {
    /// CPU microseconds at the last frame, and that frame's timestamp in nanoseconds.
    static LAST: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

/// CPU time this process has used, in microseconds; `0` when `/proc` cannot be read.
#[must_use]
pub fn cpu_time_us() -> u64 {
    let Ok(stat) = std::fs::read_to_string("/proc/self/stat") else { return 0 };
    // The second field is the executable name in parentheses and may itself contain spaces.
    let Some(after_name) = stat.rsplit_once(") ") else { return 0 };
    let fields: Vec<&str> = after_name.1.split_whitespace().collect();
    // `utime` and `stime` are fields 14 and 15 of the line, so 11 and 12 after the name.
    let tick = |index: usize| fields.get(index).and_then(|f| f.parse::<u64>().ok()).unwrap_or(0);
    (tick(11) + tick(12)) * 1_000_000 / USER_HZ
}

/// CPU use since the previous frame, in thousandths of one core (`1000` = one core fully busy),
/// and remembers this frame. `0` on the first frame and where `/proc` is unreadable.
#[must_use]
pub fn permille_since_last_frame(frame_time_nanos: u64) -> u16 {
    let now_us = cpu_time_us();
    let (previous_us, previous_nanos) = LAST.get();
    LAST.set((now_us, frame_time_nanos));
    permille(previous_us, now_us, frame_time_nanos.saturating_sub(previous_nanos) / 1_000)
}

/// Thousandths of one core from two CPU-time readings and the wall microseconds between them.
#[must_use]
pub fn permille(previous_us: u64, now_us: u64, wall_us: u64) -> u16 {
    if wall_us == 0 || previous_us == 0 || now_us < previous_us {
        return 0;
    }
    u16::try_from((now_us - previous_us) * 1_000 / wall_us).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_use_is_thousandths_of_one_core() {
        assert_eq!(permille(1_000, 1_500, 8_333), 60, "half a millisecond of a 120Hz frame");
        assert_eq!(permille(1, 16_668, 8_334), 1_999, "two threads busy for the whole interval");
        assert_eq!(permille(1_000, 1_500, 0), 0, "no wall time, no rate");
        assert_eq!(permille(0, 500, 8_333), 0, "no earlier reading to measure from");
        assert_eq!(permille(900, 500, 8_333), 0, "a clock that went backwards");
    }

    #[test]
    fn the_first_frame_has_nothing_to_compare_with() {
        assert_eq!(permille_since_last_frame(1_000_000), 0);
    }
}
