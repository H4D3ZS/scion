//! Checks the pages against the real layout engine, so that a driver's expectations rest on a tree
//! that has what it looks for.

use scion_core::motion_probe::{self, Details, Snapshot, ViewDetail};
use scion_core::{EventKind, EventPayload, Runtime, Viewport};
use scion_layout::{LayoutEngine, MockTextMeasurer};

use crate::{pages, report};

fn show(page: &str, width: f32) -> Runtime {
    let mut rt = Runtime::with_viewport(Viewport { width, height: 800.0, ..Viewport::default() });
    crate::build(&mut rt);
    let at = format!("nav_{page}");
    tap(&mut rt, &at);
    let mut rt = Runtime::with_viewport(rt.viewport());
    crate::build(&mut rt);
    LayoutEngine::new().compute(&mut rt, &mut MockTextMeasurer::default());
    rt
}

fn tap(rt: &mut Runtime, role: &str) {
    let handler = rt.get_node(id(role)).and_then(|n| n.event_handlers.get(&EventKind::Tap).copied());
    assert!(rt.dispatch_event(handler.unwrap_or_else(|| panic!("{role} takes no taps")), EventPayload::Click));
}

fn id(role: &str) -> scion_core::NodeId {
    let roles = pages::roles();
    roles.iter().find(|(name, _)| *name == role).unwrap_or_else(|| panic!("no {role} on {}", pages::page())).1
}

fn frame(rt: &Runtime, role: &str) -> scion_core::Frame {
    rt.get_node(id(role)).and_then(|n| n.frame).unwrap_or_else(|| panic!("{role} has no frame"))
}

#[test]
fn every_page_is_reached_by_its_button_and_has_something_to_scroll() {
    for page in pages::PAGES {
        let rt = show(page, 375.0);
        assert_eq!(pages::page(), page);
        if !["text", "layout"].contains(&page) {
            let content = rt.get_node(id("scroller")).and_then(|n| n.content_size).map(|s| s.height);
            assert!(content > Some(2000.0), "{page} is {content:?} high");
        }
        assert!(frame(&rt, "scroller").height > 600.0);
        assert!(frame(&rt, "nav_layout").x > 250.0, "the page buttons share one row");
    }
}

#[test]
fn the_grid_and_the_halves_follow_the_width() {
    let columns = |rt: &Runtime| {
        let top = frame(rt, "cell_0").y;
        (0..6).filter(|i| (frame(rt, &format!("cell_{i}")).y - top).abs() < 1.0).count()
    };
    let beside = |rt: &Runtime| (frame(rt, "half_a").y - frame(rt, "half_b").y).abs() < 1.0;
    let phone = show("layout", 375.0);
    assert_eq!((columns(&phone), beside(&phone)), (2, false));
    let tablet = show("layout", 834.0);
    assert_eq!((columns(&tablet), beside(&tablet)), (5, true));
    assert_eq!(frame(&phone, "box").width, pages::BOX);
}

#[test]
fn taps_are_counted_and_survive_a_rebuild() {
    let before = pages::counts();
    let mut rt = show("touch", 375.0);
    tap(&mut rt, "button");
    tap(&mut rt, "card");
    tap(&mut rt, "card");
    show("nested", 375.0);
    let after = pages::counts();
    assert_eq!((after.button - before.button, after.card - before.card), (1, 2));
}

#[test]
fn a_report_says_what_the_platform_said() {
    let rt = show("text", 375.0);
    let hidden = id("hidden");
    assert!(rt.get_node(hidden).is_some_and(|n| n.visibility.hidden));
    let details = Details {
        viewport: rt.viewport(),
        scale: 3.0,
        views: vec![(hidden, ViewDetail::default())],
    };
    let state = report::state(7, &details);
    assert_eq!(state["seq"], 7);
    assert_eq!(state["page"], "text");
    assert_eq!(state["width_class"], "Compact");
    assert_eq!(state["views"]["hidden"]["seen"], serde_json::Value::Null);
}

#[test]
fn a_report_is_printed_twice_a_second_and_only_when_the_host_read_the_views() {
    let _rt = show("touch", 375.0);
    let at = |now_s| motion_probe::tick(&Snapshot { now_s, ..Snapshot::default() });
    assert!(at(1.0).is_empty());
    assert!(motion_probe::details_wanted());
    assert!(at(1.1).is_empty() && !motion_probe::details_wanted());
    motion_probe::set_details(Details::default());
    assert_eq!(at(1.2).len(), 1);
    assert!(at(1.6).is_empty() && motion_probe::details_wanted());
}
