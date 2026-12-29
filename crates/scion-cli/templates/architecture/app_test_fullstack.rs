//! Behaviour tests: the app runs headless with stores and a server of the test, and events go to nodes
//! by `tag`.

use std::rc::Rc;

use app_core::Counters;
use app_core::goals::{GoalFuture, GoalSource, GoalUnavailable};
use domain::Goal;
use infra_device::MemoryCounterStore;
use scion::prelude::*;

struct Answer(Result<Goal, GoalUnavailable>);

impl GoalSource for Answer {
    fn daily_goal(&self) -> GoalFuture {
        Box::pin(std::future::ready(self.0.clone()))
    }
}

fn start(counters: &Counters, goal: Result<Goal, GoalUnavailable>) -> Runtime {
    let mut rt = Runtime::with_viewport(Viewport {
        width: 375.0,
        height: 812.0,
        ..Viewport::default()
    });
    app_shell::build_with(&mut rt, counters.clone(), Rc::new(Answer(goal)));
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime) {
    rt.flush_mutations();
    LayoutEngine::new().compute(rt, &mut MockTextMeasurer::new());
}

fn tap(rt: &mut Runtime, tag: &str) {
    let node = rt
        .nodes()
        .find(|(_, node)| node.tag.as_deref() == Some(tag))
        .map(|(id, _)| id);
    assert!(
        node.is_some_and(|id| rt.tap(id)),
        "no tappable node tagged `{tag}`"
    );
    settle(rt);
}

fn shows(rt: &Runtime, text: &str) -> bool {
    rt.nodes()
        .any(|(_, node)| node.text.as_deref() == Some(text))
}

#[test]
fn the_home_counter_counts_and_is_there_after_a_restart() {
    let counters = Counters::new(MemoryCounterStore::default());
    let mut rt = start(&counters, Ok(Goal::DAILY));
    assert!(shows(&rt, "Taps: 0"));
    tap(&mut rt, "increment");
    assert!(shows(&rt, "Taps: 1"));
    assert!(shows(&start(&counters, Ok(Goal::DAILY)), "Taps: 1"));
}

#[test]
fn the_goal_comes_from_the_server_and_its_absence_is_said() {
    let counters = Counters::new(MemoryCounterStore::default());
    let mut rt = start(
        &counters,
        Goal::of(2).map_err(|why| GoalUnavailable(why.to_string())),
    );
    assert!(shows(&rt, "Goal: 2"));
    tap(&mut rt, "increment");
    tap(&mut rt, "increment");
    assert!(shows(&rt, "Goal reached"));

    let mut offline = start(&counters, Err(GoalUnavailable("no connection".to_string())));
    // It is asked for twice more, after 500 and 1000 ms.
    for wait in [500, 1_000] {
        offline.advance_clock(wait);
        settle(&mut offline);
    }
    assert!(shows(
        &offline,
        "The goal could not be loaded: no connection"
    ));
}
