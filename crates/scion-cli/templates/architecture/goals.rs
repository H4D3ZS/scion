//! The daily goal, which somebody else sets.

use std::fmt;
use std::future::Future;
use std::pin::Pin;

use domain::Goal;

/// A goal that is on its way.
pub type GoalFuture = Pin<Box<dyn Future<Output = Result<Goal, GoalUnavailable>>>>;

/// Where the goal of the day comes from.
pub trait GoalSource {
    /// Asks for it.
    fn daily_goal(&self) -> GoalFuture;
}

/// There was no goal to get, with the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoalUnavailable(pub String);

impl fmt::Display for GoalUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "The goal could not be loaded: {}", self.0)
    }
}

impl std::error::Error for GoalUnavailable {}
