//! The steps, with a store that is only a value: no screen, no disk.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use app_core::{CounterError, CounterStore, Counters, StoreError};
use domain::{Counter, MOST_TAPS, RuleError};

/// What was saved, as taps, or the reason it cannot be read.
type Saved = Rc<RefCell<Result<u32, String>>>;

struct Fake {
    saved: Saved,
    writes: Rc<Cell<u32>>,
}

impl CounterStore for Fake {
    fn load(&self) -> Result<Counter, StoreError> {
        let taps = self
            .saved
            .borrow()
            .clone()
            .map_err(StoreError::Unreadable)?;
        Counter::at(taps).map_err(|why| StoreError::Unreadable(why.to_string()))
    }

    fn save(&self, counter: Counter) -> Result<(), StoreError> {
        self.writes.set(self.writes.get() + 1);
        *self.saved.borrow_mut() = Ok(counter.taps());
        Ok(())
    }
}

fn counters(saved: Result<u32, String>) -> (Counters, Saved, Rc<Cell<u32>>) {
    let (saved, writes) = (Rc::new(RefCell::new(saved)), Rc::new(Cell::new(0)));
    (
        Counters::new(Fake {
            saved: Rc::clone(&saved),
            writes: Rc::clone(&writes),
        }),
        saved,
        writes,
    )
}

#[test]
fn a_tap_is_saved() {
    let (counters, saved, _) = counters(Ok(4));
    assert_eq!(counters.increment().map(Counter::taps), Ok(5));
    assert_eq!(*saved.borrow(), Ok(5));
}

#[test]
fn a_full_counter_is_refused_and_not_written() {
    let (counters, _, writes) = counters(Ok(MOST_TAPS));
    assert_eq!(
        counters.increment(),
        Err(CounterError::Refused(RuleError::CounterFull))
    );
    assert_eq!(writes.get(), 0);
}

#[test]
fn a_counter_that_cannot_be_read_is_not_written_over() {
    let (counters, _, writes) = counters(Err("damaged".to_string()));
    assert_eq!(
        counters.increment(),
        Err(CounterError::Store(StoreError::Unreadable(
            "damaged".to_string()
        )))
    );
    assert_eq!(writes.get(), 0);
}
