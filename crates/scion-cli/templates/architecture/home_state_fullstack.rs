//! What Home shows and what its buttons do. How it looks is in `screens/home.rs`, which reads this.

use std::rc::Rc;

use app_core::goals::GoalSource;
use app_core::{CounterError, Counters};
use domain::{Counter, Goal};
use scion::prelude::*;

/// The state of Home for as long as it is open. That the counter is on the device and
/// the goal on a server is not known here.
#[derive(Clone)]
pub struct HomeState {
    counters: Counters,
    counter: Signal<Counter>,
    problem: Signal<Option<CounterError>>,
    goal: Query<Goal>,
}

impl HomeState {
    /// Starts with what `counters` has, and asks `goals` for the goal.
    pub fn open(cx: &mut UiContext<'_>, counters: &Counters, goals: &Rc<dyn GoalSource>) -> Self {
        let state = Self {
            counters: counters.clone(),
            counter: cx.use_state(Counter::default()),
            problem: cx.use_state(None),
            goal: cx.use_query(),
        };
        let goals = Rc::clone(goals);
        state
            .goal
            .load_with_retry(cx, 2, 500, move || goals.daily_goal());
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
        if let Some(why) = self.problem.get() {
            return why.to_string();
        }
        match self.goal.state() {
            QueryState::Idle | QueryState::Loading => "Loading the goal".to_string(),
            QueryState::Error(why) => why,
            QueryState::Ready(goal) | QueryState::Stale(goal) => {
                if goal.is_met_by(self.counter.get()) {
                    "Goal reached".to_string()
                } else {
                    format!("Goal: {}", goal.taps())
                }
            }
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

    use app_core::goals::GoalFuture;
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

    /// A server that never answers.
    struct Silence;

    impl GoalSource for Silence {
        fn daily_goal(&self) -> GoalFuture {
            Box::pin(std::future::pending())
        }
    }

    #[test]
    fn a_tap_that_was_not_kept_is_not_counted_and_is_said() {
        let broken = Rc::new(Cell::new(true));
        let counters = Counters::new(Store(Rc::clone(&broken)));
        let goals: Rc<dyn GoalSource> = Rc::new(Silence);
        let mut rt = Runtime::new();
        let home = rt.build(|cx| HomeState::open(cx, &counters, &goals));
        home.increment();
        assert_eq!(home.taps(), "Taps: 0");
        assert_eq!(home.status(), "The counter could not be saved: disk full");

        broken.set(false);
        home.increment();
        assert_eq!(home.taps(), "Taps: 1");
        assert_eq!(home.status(), "Loading the goal");
    }
}
