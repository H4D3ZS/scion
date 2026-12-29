//! The rules of `__SCION_APP_NAME__`: plain values in, plain values out. This crate knows of no
//! screen, disk or server, so each rule is tested by calling it, and `scion check` (SCION026) keeps
//! it that way.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::fmt;

/// The most a counter or a goal can hold.
pub const MOST_TAPS: u32 = 999;

/// Why a rule refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleError {
    /// The counter holds [`MOST_TAPS`] already.
    CounterFull,
    /// A number that no counter or goal can have.
    OutOfRange(u32),
}

impl fmt::Display for RuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CounterFull => write!(f, "{MOST_TAPS} taps is the most there can be"),
            Self::OutOfRange(taps) => write!(f, "{taps} is out of range"),
        }
    }
}

impl std::error::Error for RuleError {}

/// How often something was tapped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counter {
    taps: u32,
}

impl Counter {
    /// A counter that was at `taps` before.
    ///
    /// # Errors
    /// When `taps` is more than [`MOST_TAPS`].
    pub fn at(taps: u32) -> Result<Self, RuleError> {
        if taps > MOST_TAPS {
            Err(RuleError::OutOfRange(taps))
        } else {
            Ok(Self { taps })
        }
    }

    /// The number of taps.
    #[must_use]
    pub const fn taps(self) -> u32 {
        self.taps
    }

    /// The counter after one more tap.
    ///
    /// # Errors
    /// When it is full.
    pub fn increment(self) -> Result<Self, RuleError> {
        Self::at(self.taps + 1).map_err(|_| RuleError::CounterFull)
    }
}

/// How many taps a day should have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Goal {
    taps: u32,
}

impl Goal {
    /// The goal when nobody has set another.
    pub const DAILY: Self = Self { taps: 10 };

    /// A goal of `taps`.
    ///
    /// # Errors
    /// When it is zero, or more than a counter can reach.
    pub fn of(taps: u32) -> Result<Self, RuleError> {
        if (1..=MOST_TAPS).contains(&taps) {
            Ok(Self { taps })
        } else {
            Err(RuleError::OutOfRange(taps))
        }
    }

    /// The number of taps it asks for.
    #[must_use]
    pub const fn taps(self) -> u32 {
        self.taps
    }

    /// Whether `counter` has reached it.
    #[must_use]
    pub const fn is_met_by(self, counter: Counter) -> bool {
        counter.taps >= self.taps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_counter_stops_at_its_limit() {
        assert_eq!(Counter::default().increment().map(Counter::taps), Ok(1));
        assert_eq!(
            Counter::at(MOST_TAPS).and_then(Counter::increment),
            Err(RuleError::CounterFull)
        );
        assert_eq!(
            Counter::at(MOST_TAPS + 1),
            Err(RuleError::OutOfRange(MOST_TAPS + 1))
        );
    }

    #[test]
    fn a_goal_is_met_from_its_number_on() {
        let goal = Goal::of(2);
        for (taps, met) in [(1, false), (2, true), (3, true)] {
            assert_eq!(
                goal.and_then(|goal| Ok(goal.is_met_by(Counter::at(taps)?))),
                Ok(met),
                "{taps}"
            );
        }
        assert_eq!(Goal::of(0), Err(RuleError::OutOfRange(0)));
    }
}
