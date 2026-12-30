//! One-shot timers that end with whoever waits for them.

use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::rc::{Rc, Weak};
use std::task::{Poll, Waker};

use crate::id::TimerId;
use crate::store::{ClockHub, active_clock_hub};

/// A callback on the [`VirtualClock`](crate::VirtualClock), taken back when this is dropped. A timer
/// nobody waits for any more would keep the display awake until it is due.
pub(crate) struct Timer {
    hub: Weak<RefCell<ClockHub>>,
    id: TimerId,
}

impl Timer {
    /// Runs `callback` on the UI thread in `delay_ms`, unless the timer is dropped first.
    pub(crate) fn start(delay_ms: u64, callback: impl FnOnce() + 'static) -> Self {
        let clock = active_clock_hub();
        let mut callback = Some(callback);
        let mut hub = clock.borrow_mut();
        let id = hub.clock.schedule_after(delay_ms);
        hub.callbacks.insert(
            id,
            Box::new(move || {
                if let Some(callback) = callback.take() {
                    callback();
                }
            }),
        );
        drop(hub);
        Self { hub: Rc::downgrade(&clock), id }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        let Some(hub) = self.hub.upgrade() else { return };
        let callback = {
            let mut hub = hub.borrow_mut();
            hub.clock.cancel_timer(self.id);
            hub.callbacks.remove(&self.id)
        };
        // The clock is free again: what the callback holds may have a timer of its own.
        drop(callback);
    }
}

/// The time of the seekable [`VirtualClock`](crate::VirtualClock) of the active runtime: the one [`sleep_ms`]
/// waits on, which a test moves. It is not the time of day.
#[must_use]
pub fn now_ms() -> u64 {
    active_clock_hub().borrow().clock.now_ms()
}

/// Completes after `delay_ms` on the seekable [`VirtualClock`](crate::VirtualClock) without polling
/// every frame, and leaves no timer behind when it is dropped before that. Use inside
/// [`UiContext::spawn`](crate::UiContext::spawn) for deterministic retries, debounces, and timed
/// transitions.
pub fn sleep_ms(delay_ms: u64) -> impl Future<Output = ()> {
    struct Waiting {
        over: Rc<Cell<bool>>,
        waker: Rc<RefCell<Option<Waker>>>,
        _timer: Timer,
    }

    let mut waiting: Option<Waiting> = None;
    poll_fn(move |cx| {
        let waiting = waiting.get_or_insert_with(|| {
            let over = Rc::new(Cell::new(false));
            let waker = Rc::new(RefCell::new(None::<Waker>));
            let (is_over, wakes) = (Rc::clone(&over), Rc::clone(&waker));
            let timer = Timer::start(delay_ms, move || {
                is_over.set(true);
                if let Some(waker) = wakes.take() {
                    waker.wake();
                }
            });
            Waiting { over, waker, _timer: timer }
        });
        if waiting.over.get() {
            return Poll::Ready(());
        }
        waiting.waker.replace(Some(cx.waker().clone()));
        Poll::Pending
    })
}
