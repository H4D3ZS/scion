//! The server of `__SCION_APP_NAME__`. It has the same rules as the app, from the same `domain`.
//!
//! [`answer`] knows nothing of sockets, so it moves unchanged from `main.rs`, which is for
//! development, to the web framework you deploy.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use api_contract::{GOAL_PATH, GoalDto};
use domain::Goal;

/// An answer to a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    /// HTTP status.
    pub status: u16,
    /// JSON.
    pub body: String,
}

/// Answers `method` on `path` when `goal` is the goal of the day.
#[must_use]
pub fn answer(goal: Goal, method: &str, path: &str) -> Reply {
    match (method, path) {
        ("GET", GOAL_PATH) => match serde_json::to_string(&GoalDto { taps: goal.taps() }) {
            Ok(body) => Reply { status: 200, body },
            Err(_) => refusal(500, "the goal could not be written"),
        },
        (_, GOAL_PATH) => refusal(405, "only GET is allowed"),
        _ => refusal(404, "there is nothing here"),
    }
}

fn refusal(status: u16, why: &str) -> Reply {
    Reply {
        status,
        body: serde_json::json!({ "error": why }).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_goal_is_what_the_contract_says() {
        let reply = answer(Goal::DAILY, "GET", GOAL_PATH);
        assert_eq!(reply.status, 200);
        assert_eq!(
            serde_json::from_str::<GoalDto>(&reply.body).ok(),
            Some(GoalDto {
                taps: Goal::DAILY.taps()
            })
        );
        assert_eq!(answer(Goal::DAILY, "POST", GOAL_PATH).status, 405);
        assert_eq!(answer(Goal::DAILY, "GET", "/").status, 404);
    }
}
