//! Behaviour tests: the app runs headless with stores of the test, and events go to nodes by `tag`.

use app_core::Counters;
use infra_device::MemoryCounterStore;
use scion::prelude::*;

fn start(counters: &Counters) -> Runtime {
    let mut rt = Runtime::with_viewport(Viewport {
        width: 375.0,
        height: 812.0,
        ..Viewport::default()
    });
    app_shell::build_with(&mut rt, counters.clone());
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
    let mut rt = start(&counters);
    assert!(shows(&rt, "Taps: 0"));
    tap(&mut rt, "increment");
    assert!(shows(&rt, "Taps: 1"));
    assert!(shows(&start(&counters), "Taps: 1"));
}
