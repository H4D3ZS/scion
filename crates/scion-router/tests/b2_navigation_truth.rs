//! There is one back stack, the router's. These hold what used to let a second idea of it appear:
//! in the host, in the dock, and in the queue of ops for a host that never asks.

use scion_core::{MutationOp, Runtime};
use scion_router::{Route, Router};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Page {
    Home,
    Compose,
    Contacts,
    Item(u32),
}

impl Route for Page {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::Compose => "compose".into(),
            Self::Contacts => "contacts".into(),
            Self::Item(n) => format!("item/{n}"),
        }
    }

    fn from_route_id(id: &str) -> Option<Self> {
        match id {
            "home" => Some(Self::Home),
            "compose" => Some(Self::Compose),
            "contacts" => Some(Self::Contacts),
            _ => id.strip_prefix("item/")?.parse().ok().map(Self::Item),
        }
    }
}

/// Android used to keep the routes it was told of on a stack of its own, and the back button popped
/// that one first. Restoring was the only navigation that told it by itself, so after a restart the
/// first back press slid the screen and left the router where it was. The stack is gone; a restored
/// app still has nothing to announce.
#[test]
fn restoring_tells_the_host_no_more_than_any_other_navigation() {
    let rt = Runtime::new();
    let router = Router::new(&rt, Page::Home);
    router.push(Page::Item(1));
    router.push(Page::Item(2));
    let saved = rt.snapshot_state(|_| None);
    drop(rt);

    let mut rt = Runtime::new();
    rt.restore_state(&saved);
    let router = Router::new(&rt, Page::Home);
    assert_eq!(rt.enter(|| router.current()), Page::Item(2));
    let ops = rt.flush_mutations();
    assert!(!ops.iter().any(|op| matches!(op, MutationOp::PushRoute { .. })), "a second back stack: {ops:?}");

    // An app that does pass its navigation on still passes all of it.
    rt.enter(|| router.pop());
    router.flush_to_runtime(&mut rt);
    let names: Vec<_> = rt.flush_mutations().iter().map(MutationOp::name).collect();
    assert_eq!(names, ["PushRoute", "PushRoute", "PopRoute"]);
}

/// The tab dock hides for a modal. It came back over the second screen of a modal flow.
#[test]
fn what_a_modal_pushes_is_still_modal() {
    let rt = Runtime::new();
    let router = Router::new(&rt, Page::Home);
    router.push(Page::Item(1));
    assert!(!router.is_modal());
    router.present(Page::Compose);
    router.push(Page::Contacts);
    assert!(router.is_modal(), "contacts were opened from the composer");
    router.pop();
    assert!(router.is_modal());
    router.pop();
    assert!(!router.is_modal());
}

/// `dismiss` did nothing from the second screen of a flow, where a close button belongs.
#[test]
fn dismissing_closes_the_whole_flow_and_answers_everyone_who_waits() {
    let rt = Runtime::new();
    let router = Router::new(&rt, Page::Home);
    router.push(Page::Item(1));
    let answered = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (composer, contacts) = (answered.clone(), answered.clone());
    router.present_for_result(Page::Compose, move |r: Option<u32>| composer.borrow_mut().push(("composer", r)));
    router.push_for_result(Page::Contacts, move |r: Option<u32>| contacts.borrow_mut().push(("contacts", r)));
    router.dismiss();
    assert_eq!(router.current(), Page::Item(1));
    let mut answered = answered.borrow().clone();
    answered.sort_unstable();
    assert_eq!(answered, [("composer", None), ("contacts", None)]);
    router.dismiss();
    assert_eq!(router.current(), Page::Item(1), "there is nothing modal left");
}

#[test]
fn a_host_that_never_asks_for_the_native_ops_does_not_collect_them_forever() {
    let rt = Runtime::new();
    let router = Router::new(&rt, Page::Home);
    for n in 0..5_000 {
        router.push(Page::Item(n));
        router.pop();
    }
    assert!(router.store().with_state(|s| s.pending_ops().len()) <= 256);
    let last = router.drain_native_ops();
    assert!(matches!(last.last(), Some(MutationOp::PopRoute { .. })), "the newest are the ones kept");
}
