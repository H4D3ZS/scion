//! Per-frame timers: exactly one call per presented frame, at any refresh rate.

use std::cell::RefCell;
use std::rc::Rc;

use scion_core::{Runtime, VirtualClock};

#[test]
fn per_frame_timers_fire_once_per_advance_without_catch_up() {
    let mut clock = VirtualClock::new();
    let frame = clock.schedule_frame();
    let tick = clock.schedule_interval(1);
    let fired = clock.advance_clock(17);
    assert_eq!(fired.iter().filter(|&&id| id == frame).count(), 1, "one call for a long frame");
    assert_eq!(fired.iter().filter(|&&id| id == tick).count(), 17, "intervals still catch up");
    assert_eq!(clock.advance_clock(4).iter().filter(|&&id| id == frame).count(), 1);
}

#[test]
fn frame_drivers_see_presentation_times_at_any_rate() {
    for frame_ms in [16u64, 8, 7, 6, 5, 4] {
        let mut rt = Runtime::new();
        let times = Rc::new(RefCell::new(Vec::new()));
        let seen = times.clone();
        let id = rt.schedule_frame(move |now| seen.borrow_mut().push(now));
        for _ in 0..10 {
            rt.advance_clock(frame_ms);
        }
        let times = times.borrow().clone();
        assert_eq!(times.len(), 10, "{frame_ms}ms frames");
        assert_eq!(times.last().copied(), Some(frame_ms * 10));
        assert!(rt.cancel_timer(id));
        rt.advance_clock(frame_ms);
        assert_eq!(rt.clock().pending_count(), 0);
    }
}
