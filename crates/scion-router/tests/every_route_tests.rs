//! What an app declares about its screens, and how a verifier that cannot name its route type opens them.
//! Where a test says a screen is open it asks the router, because there is no tree here; `scion verify`
//! never does (`verify_every_screen.rs` in `scion-cli`).

use std::cell::Cell;

use scion_core::Runtime;
use scion_router::{Route, RouteFixture, Router, ScreenState, probe};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Page {
    SignIn,
    SignUp,
    Home,
    Cart,
    Item(u32),
    Filters,
    Scanner,
}

thread_local! {
    static SIGNED_IN: Cell<bool> = const { Cell::new(false) };
    static PREPARED: Cell<u32> = const { Cell::new(0) };
}

fn signed_in() -> bool {
    SIGNED_IN.get()
}

impl Route for Page {
    fn route_id(&self) -> String {
        match self {
            Self::SignIn => "sign-in".into(),
            Self::SignUp => "sign-up".into(),
            Self::Home => "home".into(),
            Self::Cart => "cart".into(),
            Self::Item(n) => format!("item/{n}"),
            Self::Filters => "filters".into(),
            Self::Scanner => "scanner".into(),
        }
    }

    fn parse_deep_link(url: &str) -> Option<Self> {
        url.strip_prefix("shop://item/")?.parse().ok().map(Self::Item)
    }

    fn from_route_id(id: &str) -> Option<Self> {
        match id {
            "sign-in" => Some(Self::SignIn),
            "sign-up" => Some(Self::SignUp),
            "home" => Some(Self::Home),
            "cart" => Some(Self::Cart),
            "scanner" => Some(Self::Scanner),
            // `filters` is left out: the one route here that a restart cannot return to.
            _ => id.strip_prefix("item/")?.parse().ok().map(Self::Item),
        }
    }

    fn every_route() -> Vec<RouteFixture<Self>> {
        vec![
            RouteFixture::new(Self::SignIn).signed_out(),
            RouteFixture::new(Self::SignUp).signed_out(),
            Self::Home.into(),
            Self::Cart.into(),
            RouteFixture::new(Self::Item(7)).deep_link("shop://item/7"),
            RouteFixture::new(Self::Item(7)).state(ScreenState::Loading).prepare(|_| PREPARED.set(PREPARED.get() + 1)),
            RouteFixture::new(Self::Filters).modal(),
            RouteFixture::new(Self::Scanner).unsupported("needs a camera"),
        ]
    }
}

/// An app that says nothing about its screens, like every one written before it could.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Silent;

impl Route for Silent {
    fn route_id(&self) -> String {
        "silent".into()
    }
}

fn app() -> (Runtime, Router<Page>, Vec<probe::RouterProbe>) {
    let rt = Runtime::new();
    let (router, probes) = probe::record(|| {
        let router = Router::with_tabs(&rt, vec![Page::Home, Page::Cart]);
        router.gate(signed_in, Page::SignIn);
        router
    });
    (rt, router, probes)
}

#[test]
fn an_app_that_declares_nothing_has_an_empty_list_and_not_a_guess() {
    assert!(Silent::every_route().is_empty());
}

#[test]
fn a_route_is_its_own_fixture_and_shows_content() {
    let fixture: RouteFixture<Page> = Page::Home.into();
    assert_eq!((fixture.route.clone(), fixture.screen_state()), (Page::Home, ScreenState::Content));
}

#[cfg(debug_assertions)]
mod in_a_debug_build {
    use super::*;

    #[test]
    fn a_router_is_seen_only_by_the_record_it_is_created_in() {
        let rt = Runtime::new();
        let _before = Router::new(&rt, Page::Home);
        let ((), none) = probe::record(|| ());
        assert!(none.is_empty());
        let (_rt, _router, probes) = app();
        assert_eq!(probes.len(), 1);
        assert!(probes[0].route_type().ends_with("Page"));
        let _after = Router::new(&rt, Page::Cart);
        assert!(probe::record(|| ()).1.is_empty(), "a router made outside a record is in the next one");
    }

    #[test]
    fn what_is_declared_arrives_without_its_type() {
        let (rt, _router, probes) = app();
        let declared = probes[0].declared(&rt);
        let ids: Vec<&str> = declared.iter().map(|route| route.id.as_str()).collect();
        assert_eq!(ids, ["sign-in", "sign-up", "home", "cart", "item/7", "item/7", "filters", "scanner"]);
        let tabs: Vec<Option<usize>> = declared.iter().map(|route| route.tab).collect();
        assert_eq!(tabs, [None, None, Some(0), Some(1), None, None, None, None]);
        assert_eq!(declared[4].deep_link.as_deref(), Some("shop://item/7"));
        assert_eq!((declared[5].state, declared[5].prepared), (ScreenState::Loading, true));
        assert!(declared[6].modal);
        assert_eq!(declared[7].unsupported.as_deref(), Some("needs a camera"));
        let lost: Vec<&str> = declared.iter().filter(|route| !route.restores).map(|route| route.id.as_str()).collect();
        assert_eq!(lost, ["filters"], "the round trip is measured and not assumed");
    }

    #[test]
    fn a_screen_behind_the_gate_is_opened_and_a_signed_out_one_leaves_the_gate_closed() {
        SIGNED_IN.set(false);
        let open = |index: usize| {
            let (mut rt, router, probes) = app();
            assert!(probes[0].is_gated(&rt), "this app opens on its sign-in");
            probes[0].open(&mut rt, index);
            let at = rt.enter(|| (router.current(), router.is_gated(), router.is_modal(), router.active_tab()));
            // And the change is one that a router host sees: it follows the revision.
            assert!(rt.enter(|| router.store().with_state(|s| s.revision())) > 0);
            at
        };
        assert_eq!(open(0), (Page::SignIn, true, false, 0));
        assert_eq!(open(1), (Page::SignUp, true, false, 0));
        assert_eq!(open(2), (Page::Home, false, false, 0));
        assert_eq!(open(3), (Page::Cart, false, false, 1));
        assert_eq!(open(4), (Page::Item(7), false, false, 0));
        assert_eq!(open(6), (Page::Filters, false, true, 0));
        // The gate of the next app is that app's own again.
        let (rt, _router, probes) = app();
        assert!(probes[0].is_gated(&rt));
    }

    /// The tab that is open when the gate closes is the one a change of tab does not move, so nothing
    /// but the gate itself can tell the host to draw it.
    #[test]
    fn lifting_the_gate_over_the_open_tab_is_a_navigation() {
        SIGNED_IN.set(false);
        let (mut rt, router, probes) = app();
        let revision = |rt: &Runtime| rt.enter(|| router.store().with_state(|s| s.revision()));
        let before = revision(&rt);
        assert!(probes[0].lift_gate(&mut rt));
        assert!(revision(&rt) > before);
        assert_eq!(rt.enter(|| router.current()), Page::Home);
        assert!(!probes[0].lift_gate(&mut rt), "it is open");
    }

    #[test]
    fn preparing_runs_for_the_fixture_that_asks_for_it() {
        PREPARED.set(0);
        let (mut rt, _router, probes) = app();
        probes[0].open(&mut rt, 4);
        assert_eq!(PREPARED.get(), 0);
        probes[0].open(&mut rt, 5);
        assert_eq!(PREPARED.get(), 1);
    }

    #[test]
    fn a_route_that_is_not_declared_opens_by_its_id_and_an_unknown_id_opens_nothing() {
        let (mut rt, router, probes) = app();
        assert!(probes[0].open_id(&mut rt, "item/9"));
        assert_eq!(rt.enter(|| router.current()), Page::Item(9));
        assert!(!probes[0].open_id(&mut rt, "checkout"));
        assert_eq!(rt.enter(|| router.current()), Page::Item(9));
    }

    #[test]
    fn a_link_behind_a_closed_gate_waits() {
        SIGNED_IN.set(false);
        let (mut rt, router, probes) = app();
        assert!(probes[0].follow(&mut rt, "shop://item/7"));
        assert_eq!(rt.enter(|| router.current()), Page::SignIn);
        probes[0].lift_gate(&mut rt);
        assert_eq!(rt.enter(|| router.current()), Page::Item(7));
        assert!(!probes[0].follow(&mut rt, "shop://nowhere"));
    }
}

/// `cargo test --release -p scion-router --test every_route_tests`. A shipped app cannot be walked past its
/// sign-in by what it declares, because there is nothing to do it with.
#[cfg(not(debug_assertions))]
#[test]
fn a_release_build_hands_out_no_way_to_open_a_declared_route() {
    let (_rt, router, probes) = app();
    assert!(!probe::AVAILABLE);
    assert!(probes.is_empty());
    assert!(router.is_gated());
}
