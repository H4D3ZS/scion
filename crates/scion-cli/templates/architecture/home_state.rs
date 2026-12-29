//! What Home shows and what its buttons do. How it looks is in `screens/home.rs`, which reads this.

use app_core::{CounterError, Counters};
use domain::{Counter, Goal};
use scion::prelude::*;

/// The state of Home for as long as it is open. Where the counter is kept is not known here.
#[derive(Clone)]
pub struct HomeState {
    counters: Counters,
    counter: Signal<Counter>,
    problem: Signal<Option<CounterError>>,
}

impl HomeState {
    /// Starts with what `counters` has.
    pub fn open(cx: &mut UiContext<'_>, counters: &Counters) -> Self {
        let state = Self {
            counters: counters.clone(),
            counter: cx.use_state(Counter::default()),
            problem: cx.use_state(None),
        };
        state.show(counters.current());
        state
    }

    /// Counts one tap.
    pub fn increment(&self) {
        self.show(self.counters.increment());
    }

    /// Starts again at zero.
    pub fn reset(&self) {
        self.show(self.counters.reset());
    }

    /// The line with the counter.
    pub fn taps(&self) -> String {
        format!("Taps: {}", self.counter.get().taps())
    }

    /// The line below it: what went wrong, or how the goal stands.
    pub fn status(&self) -> String {
        match self.problem.get() {
            Some(why) => why.to_string(),
            None if Goal::DAILY.is_met_by(self.counter.get()) => "Goal reached".to_string(),
            None => format!("Goal: {}", Goal::DAILY.taps()),
        }
    }

    fn show(&self, outcome: Result<Counter, CounterError>) {
        match outcome {
            Ok(now) => {
                self.counter.set(now);
                self.problem.set(None);
            }
            Err(why) => self.problem.set(Some(why)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use app_core::{CounterStore, StoreError};

    use super::*;

    /// A store that stops working when it is told to.
    struct Store(Rc<Cell<bool>>);

    impl CounterStore for Store {
        fn load(&self) -> Result<Counter, StoreError> {
            Ok(Counter::default())
        }

        fn save(&self, _: Counter) -> Result<(), StoreError> {
            if self.0.get() {
                Err(StoreError::Unwritable("disk full".to_string()))
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn a_tap_that_was_not_kept_is_not_counted_and_is_said() {
        let broken = Rc::new(Cell::new(true));
        let counters = Counters::new(Store(Rc::clone(&broken)));
        let mut rt = Runtime::new();
        let home = rt.build(|cx| HomeState::open(cx, &counters));
        home.increment();
        assert_eq!(home.taps(), "Taps: 0");
        assert_eq!(home.status(), "The counter could not be saved: disk full");

        broken.set(false);
        home.increment();
        assert_eq!(home.taps(), "Taps: 1");
        assert_eq!(home.status(), "Goal: 10");
    }
}
