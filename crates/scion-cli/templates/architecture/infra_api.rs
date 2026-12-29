//! The server of `__SCION_APP_NAME__`, as the app sees it: it implements the ports of `app-core`, and
//! turns what comes over the network into values of `domain` or refuses it.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use api_contract::{GOAL_PATH, GoalDto};
use app_core::goals::{GoalFuture, GoalSource, GoalUnavailable};
use domain::Goal;
use scion::net::{Request, Response, fetch};

/// Asks the server for the goal.
pub struct ApiGoalSource {
    server: String,
}

impl ApiGoalSource {
    /// `server` is its address without a path, such as `https://api.example.com`.
    #[must_use]
    pub fn new(server: impl Into<String>) -> Self {
        Self {
            server: server.into(),
        }
    }
}

impl GoalSource for ApiGoalSource {
    fn daily_goal(&self) -> GoalFuture {
        let request = Request::get(format!("{}{GOAL_PATH}", self.server));
        Box::pin(async move {
            let response = fetch(request)
                .await
                .map_err(|why| GoalUnavailable(why.text()))?;
            goal_in(&response)
        })
    }
}

fn goal_in(response: &Response) -> Result<Goal, GoalUnavailable> {
    if !response.ok() {
        return Err(GoalUnavailable(format!(
            "the server answered {}",
            response.status
        )));
    }
    let goal: GoalDto = response
        .json()
        .map_err(|why| GoalUnavailable(why.text()))?;
    Goal::of(goal.taps).map_err(|why| GoalUnavailable(why.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_goal_the_rules_allow_gets_in() {
        let answer = |status, body: &str| {
            goal_in(&Response {
                status,
                headers: Vec::new(),
                body: body.into(),
            })
        };
        assert_eq!(answer(200, r#"{"taps":25}"#).map(Goal::taps), Ok(25));
        for (status, body) in [
            (200, r#"{"taps":0}"#),
            (200, "<html>"),
            (503, r#"{"taps":25}"#),
        ] {
            assert!(answer(status, body).is_err(), "{status} {body}");
        }
    }
}
