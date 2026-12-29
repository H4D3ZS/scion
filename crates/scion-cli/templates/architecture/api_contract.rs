//! What goes over the network between `__SCION_APP_NAME__` and its server. Both build against this, so
//! they cannot disagree about a name. These are not the values of `domain`: each side converts them.
//!
//! `wire/` has an example of each message. A server in another language does not build against this crate:
//! it is tested against the same files.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use serde::{Deserialize, Serialize};

/// `GET` answers with a [`GoalDto`].
pub const GOAL_PATH: &str = "/v1/goal";

/// The goal of the day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalDto {
    /// The number of taps it asks for.
    pub taps: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goal_is_written_as_the_example_says() {
        let example: serde_json::Value =
            serde_json::from_str(include_str!("../wire/goal.json")).expect("JSON");
        let goal: GoalDto = serde_json::from_value(example.clone()).expect("a goal");
        assert_eq!(serde_json::to_value(goal).expect("JSON"), example);
    }
}
