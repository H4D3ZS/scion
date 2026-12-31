use scion_core::{MutationOp, Runtime, StateSnapshot, Viewport};
use scion_router::{Route, Router};

#[derive(Clone, Debug, PartialEq, Eq)]
enum AppRoute {
    Home,
    Feed,
    Profile(String),
    Settings,
}

impl Route for AppRoute {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::Feed => "feed".into(),
            Self::Profile(user) => format!("profile:{user}"),
            Self::Settings => "settings".into(),
        }
    }

    fn title(&self) -> Option<String> {
        match self {
            Self::Home => Some("Home".into()),
            Self::Feed => Some("Feed".into()),
            Self::Profile(user) => Some(format!("@{user}")),
            Self::Settings => Some("Settings".into()),
        }
    }

    fn parse_deep_link(url: &str) -> Option<Self> {
        let rest = url.strip_prefix("lippie://")?;
        if rest == "settings" {
            Some(Self::Settings)
        } else if let Some(user) = rest.strip_prefix("profile/") {
            (!user.is_empty()).then(|| Self::Profile(user.to_string()))
        } else {
            None
        }
    }
}

#[test]
fn router_stack_tabs_sheets_and_native_mutation_ops() {
    let mut rt = Runtime::new();
    let router = Router::with_tabs(&rt, vec![AppRoute::Home, AppRoute::Feed]);

    // Copy handle ergonomics: passing router into closures requires zero Rc::clone.
    let copy_handle = router;
    rt.enter(|| {
        assert_eq!(router.current(), AppRoute::Home);
        assert_eq!(router.active_tab(), 0);
        assert!(!router.can_pop());

        copy_handle.push(AppRoute::Settings);
        assert_eq!(router.current(), AppRoute::Settings);
        assert_eq!(router.depth(), 2);
        assert!(router.can_pop());

        // Switching tabs preserves each tab's independent navigation stack.
        router.switch_tab(1);
        assert_eq!(router.active_tab(), 1);
        assert_eq!(router.current(), AppRoute::Feed);
        assert_eq!(router.depth(), 1);

        router.replace(AppRoute::Profile("alice".into()));
        assert_eq!(router.current(), AppRoute::Profile("alice".into()));
        assert_eq!(router.depth(), 1);

        // Switch back to tab 0 and pop.
        router.switch_tab(0);
        assert_eq!(router.current(), AppRoute::Settings);
        router.pop();
        assert_eq!(router.current(), AppRoute::Home);
        assert!(!router.can_pop());
        // Popping at root is a safe no-op.
        router.pop();
        assert_eq!(router.depth(), 1);

        // Bottom sheet presentation and dismissal.
        router.present_sheet("filters", vec![0.5, 1.0]);
        assert_eq!(
            router.active_sheet().map(|s| (s.id, s.detents)),
            Some(("filters".into(), vec![0.5, 1.0]))
        );
        router.dismiss_sheet();
        assert!(router.active_sheet().is_none());
    });

    let pushed = router.flush_to_runtime(&mut rt);
    assert_eq!(pushed, 5);

    let ops = rt.flush_mutations();
    assert!(ops.contains(&MutationOp::PushRoute {
        route_id: "settings".into(),
        title: Some("Settings".into()),
        animated: true,
    }));
    assert!(ops.contains(&MutationOp::PopRoute { animated: true }));
    assert!(ops.contains(&MutationOp::PresentSheet {
        sheet_id: "filters".into(),
        detents: vec![0.5, 1.0],
        animated: true,
    }));
    assert!(ops.contains(&MutationOp::DismissSheet { animated: true }));
}

#[test]
fn router_deep_links_and_fine_grained_selectors() {
    let mut rt = Runtime::new();
    let router = Router::with_tabs(&rt, vec![AppRoute::Home, AppRoute::Feed]);

    let (route_sel, tab_sel, sheet_sel) = rt.enter(|| {
        (
            router.select_current(),
            router.select_tab(),
            router.select_sheet_id(),
        )
    });

    let mut route_node = None;
    let mut tab_node = None;
    let mut sheet_node = None;

    rt.build(|cx| {
        cx.screen(|cx| {
            route_node = Some(
                cx.text("")
                    .reactive(move |p| p.set_text(route_sel.get().route_id()))
                    .id(),
            );
            tab_node = Some(
                cx.text("")
                    .reactive(move |p| p.set_text(format!("tab:{}", tab_sel.get())))
                    .id(),
            );
            sheet_node = Some(
                cx.text("")
                    .reactive(move |p| p.set_text(sheet_sel.get().unwrap_or_else(|| "none".into())))
                    .id(),
            );
        });
    });
    let _ = rt.flush_mutations();

    // Valid deep link updates route_node ONLY (tab and sheet stay clean).
    rt.enter(|| {
        assert!(router.handle_deep_link("lippie://profile/hades"));
        assert!(!router.handle_deep_link("https://unknown.example/404"));
        assert_eq!(router.current(), AppRoute::Profile("hades".into()));
    });

    let dirty = rt.dirty_nodes();
    assert!(dirty.contains(&route_node.unwrap()));
    assert!(!dirty.contains(&tab_node.unwrap()));
    assert!(!dirty.contains(&sheet_node.unwrap()));

    let _ = rt.flush_mutations();

    // Presenting a sheet dirties sheet_node ONLY.
    rt.enter(|| {
        router.present_sheet("share-sheet", vec![0.4, 0.9]);
    });
    let dirty_sheet = rt.dirty_nodes();
    assert!(dirty_sheet.contains(&sheet_node.unwrap()));
    assert!(!dirty_sheet.contains(&route_node.unwrap()));
    assert!(!dirty_sheet.contains(&tab_node.unwrap()));
}

use std::sync::atomic::{AtomicBool, Ordering};

use scion_router::DeepLinkTable;

static GATE_SIGNED_IN: AtomicBool = AtomicBool::new(false);

fn gate_is_signed_in() -> bool {
    GATE_SIGNED_IN.load(Ordering::SeqCst)
}

#[test]
fn router_gate_shows_fallback_until_signed_in_then_restores_primary_stack() {
    GATE_SIGNED_IN.store(false, Ordering::SeqCst);
    let rt = Runtime::new();
    let router = Router::new(&rt, AppRoute::Home);
    rt.enter(|| {
        // Build a primary stack: Home -> Settings.
        router.push(AppRoute::Settings);
        assert_eq!(router.depth(), 2);

        // Install the gate while signed out: active view switches to the fallback.
        router.gate(gate_is_signed_in, AppRoute::Feed);
        assert!(router.is_gated());
        assert_eq!(router.current(), AppRoute::Feed);
        assert_eq!(router.depth(), 1);

        // Sign in and re-evaluate: the saved primary stack is restored intact.
        GATE_SIGNED_IN.store(true, Ordering::SeqCst);
        router.refresh_gate();
        assert!(!router.is_gated());
        assert_eq!(router.current(), AppRoute::Settings);
        assert_eq!(router.depth(), 2);

        // Sign back out: fallback again.
        GATE_SIGNED_IN.store(false, Ordering::SeqCst);
        router.refresh_gate();
        assert!(router.is_gated());
        assert_eq!(router.current(), AppRoute::Feed);
    });
}

static TAB_GATE_OPEN: AtomicBool = AtomicBool::new(true);

fn tab_gate_is_open() -> bool {
    TAB_GATE_OPEN.load(Ordering::SeqCst)
}

#[test]
fn a_closed_gate_covers_every_tab_push_sheet_and_deep_link() {
    let rt = Runtime::new();
    let router = Router::with_tabs(&rt, vec![AppRoute::Home, AppRoute::Profile("me".into())]);
    rt.enter(|| {
        router.gate(tab_gate_is_open, AppRoute::Feed);
        router.present_sheet("filters", vec![0.5]);
        assert!(!router.is_gated());

        // A sign-out nobody reported: the next navigation shows the fallback, not its destination.
        TAB_GATE_OPEN.store(false, Ordering::SeqCst);
        router.push(AppRoute::Settings);
        assert_eq!(router.current(), AppRoute::Feed);
        assert_eq!(router.active_sheet(), None, "a sheet over a gated screen closes");

        router.switch_tab(1);
        assert_eq!(router.current(), AppRoute::Feed, "another tab is covered too");

        // The fallback has a stack of its own.
        router.push(AppRoute::Home);
        assert_eq!((router.current(), router.depth()), (AppRoute::Home, 2));
        router.pop();
        assert_eq!(router.current(), AppRoute::Feed);

        assert!(router.handle_deep_link("lippie://settings"));
        assert_eq!(router.current(), AppRoute::Feed, "the link waits for access");

        TAB_GATE_OPEN.store(true, Ordering::SeqCst);
        router.refresh_gate();
        assert_eq!(router.current(), AppRoute::Settings);
        assert_eq!((router.active_tab(), router.depth()), (1, 2));
        router.switch_tab(0);
        assert_eq!((router.current(), router.depth()), (AppRoute::Home, 1), "the refused push is gone");
    });
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ShopRoute {
    Cart,
    Product(u64),
    Review(String),
    OrderItem(u64, String),
    Promo(bool),
}

#[test]
fn typed_deep_link_table_matches_typed_path_patterns() {
    let table = DeepLinkTable::new()
        .link0("cart", || ShopRoute::Cart)
        .link1("products/{id}", |id: u64| ShopRoute::Product(id))
        .link1("reviews/{slug}", |slug: String| ShopRoute::Review(slug))
        .link1("promo/{on}", |on: bool| ShopRoute::Promo(on))
        .link2("orders/{id}/items/{sku}", |id: u64, sku: String| {
            ShopRoute::OrderItem(id, sku)
        });

    // Scheme + query/fragment are stripped; typed captures parse.
    assert_eq!(
        table.resolve_url("lippie://products/42"),
        Some(ShopRoute::Product(42))
    );
    assert_eq!(table.resolve("cart"), Some(ShopRoute::Cart));
    assert_eq!(
        table.resolve("reviews/best-lipstick"),
        Some(ShopRoute::Review("best-lipstick".into()))
    );
    assert_eq!(table.resolve("promo/true"), Some(ShopRoute::Promo(true)));
    assert_eq!(
        table.resolve_url("lippie://orders/7/items/SKU-9?ref=push"),
        Some(ShopRoute::OrderItem(7, "SKU-9".into()))
    );

    // Typed mismatch (u64 cannot parse) and unknown shapes fall through to None.
    assert_eq!(table.resolve("products/not-a-number"), None);
    assert_eq!(table.resolve("promo/maybe"), None);
    assert_eq!(table.resolve("unknown/path/here"), None);
}

#[test]
fn entry_ids_modal_present_and_push_for_result_work_cleanly() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let rt = Runtime::new();
    let router = Router::new(&rt, AppRoute::Home);
    let results: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));

    rt.enter(|| {
        // Two pushes of the same route get distinct EntryIds.
        router.push(AppRoute::Settings);
        let first_id = router.top_entry().id;
        router.push(AppRoute::Settings);
        let second_id = router.top_entry().id;
        assert_ne!(first_id, second_id);
        router.pop_to_root(false);

        // push_for_result + pop_with delivers Some(value).
        let sink = Rc::clone(&results);
        router.push_for_result(AppRoute::Profile("pick".into()), move |v: Option<String>| {
            sink.borrow_mut().push(v);
        });
        router.pop_with("chosen".to_string());

        // present_for_result + dismiss delivers None.
        let sink = Rc::clone(&results);
        router.present_for_result(AppRoute::Settings, move |v: Option<String>| {
            sink.borrow_mut().push(v);
        });
        assert!(router.is_modal());
        router.dismiss();
        assert!(!router.is_modal());
    });

    assert_eq!(*results.borrow(), vec![Some("chosen".to_string()), None]);
}

/// A route type an app can rebuild from its id, which is what state restoration needs.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SavedRoute {
    Home,
    Order(u32),
    Account,
    Gone,
}

impl Route for SavedRoute {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::Order(id) => format!("order:{id}"),
            Self::Account => "account".into(),
            Self::Gone => "gone".into(),
        }
    }

    fn from_route_id(id: &str) -> Option<Self> {
        match id {
            "home" => Some(Self::Home),
            "account" => Some(Self::Account),
            other => other
                .strip_prefix("order:")
                .and_then(|n| n.parse().ok())
                .map(Self::Order),
        }
    }

    fn parse_deep_link(url: &str) -> Option<Self> {
        Self::from_route_id(url.strip_prefix("shop://")?)
    }
}

#[test]
fn a_saved_app_starts_again_where_it_was() {
    let mut rt = Runtime::new();
    let router = Router::with_tabs(&rt, vec![SavedRoute::Home, SavedRoute::Account]);
    rt.enter(|| {
        router.push(SavedRoute::Order(42));
        router.push(SavedRoute::Order(7));
        router.switch_tab(1);
    });
    let saved = rt.snapshot_state(|_| None);
    let _ = rt.flush_mutations();

    // A new process, which is told what was saved before the app is built.
    let mut next = Runtime::new();
    next.restore_state(&saved);
    let restored = Router::with_tabs(&next, vec![SavedRoute::Home, SavedRoute::Account]);
    next.enter(|| {
        assert_eq!(restored.active_tab(), 1, "the tab that was open");
        restored.switch_tab(0);
        assert_eq!(restored.depth(), 3, "and how deep its other tab was");
        assert_eq!(restored.current(), SavedRoute::Order(7));
        restored.pop();
        assert_eq!(restored.current(), SavedRoute::Order(42), "every screen under it came back too");
    });
    // Restoring puts the app on screen without animating its way there.
    restored.flush_to_runtime(&mut next);
    assert!(next.flush_mutations().iter().any(|op| matches!(
        op,
        MutationOp::PushRoute { animated: false, .. }
    )));
}

/// A builder restores what was saved, and it runs again when the phone goes dark. Where the user has got to by
/// then is newer.
#[test]
fn a_switch_to_dark_does_not_take_the_app_back_to_where_it_was_saved() {
    let before = Runtime::new();
    let router = Router::with_tabs(&before, vec![SavedRoute::Home, SavedRoute::Account]);
    before.enter(|| router.push(SavedRoute::Order(1)));
    let saved = before.snapshot_state(|_| None);
    let app = |rt: &mut Runtime| {
        let router = Router::with_tabs(rt, vec![SavedRoute::Home, SavedRoute::Account]);
        rt.build(|cx| {
            let ink = if cx.viewport().dark_mode { 0xFFFF_FFFF } else { 0x0000_00FF };
            cx.text("Orders").text_color(ink);
        });
        router
    };
    let mut rt = Runtime::new();
    rt.restore_state(&saved);
    let router = app(&mut rt);
    rt.flush_mutations();
    rt.enter(|| {
        assert_eq!(router.current(), SavedRoute::Order(1), "a start goes back there");
        router.push(SavedRoute::Order(2));
        router.switch_tab(1);
    });

    rt.set_viewport(Viewport { dark_mode: true, ..rt.viewport() });
    assert!(rt.needs_restyle());
    let mut dark = rt.successor();
    let router = app(&mut dark);
    assert!(dark.adopt_mounted_from(&rt));
    dark.enter(|| {
        assert_eq!(router.active_tab(), 1, "the tab that is open");
        router.switch_tab(0);
        assert_eq!((router.current(), router.depth()), (SavedRoute::Order(2), 3));
    });

    let mut again = dark.successor();
    let router = app(&mut again);
    assert_eq!(again.enter(|| router.current()), SavedRoute::Home, "an app that starts over is at its root");
}

#[test]
fn a_saved_screen_the_app_no_longer_knows_is_left_out_and_the_rest_restored() {
    let rt = Runtime::new();
    let router = Router::new(&rt, SavedRoute::Home);
    rt.enter(|| {
        router.push(SavedRoute::Order(1));
        router.push(SavedRoute::Gone);
        router.push(SavedRoute::Order(2));
    });
    let saved = rt.snapshot_state(|_| None);

    let mut next = Runtime::new();
    next.restore_state(&saved);
    let restored = Router::new(&next, SavedRoute::Home);
    next.enter(|| {
        assert_eq!(restored.depth(), 2, "the screens it could read, and none that was opened from the lost one");
        assert_eq!(restored.current(), SavedRoute::Order(1));
    });

    // Text from somewhere else changes nothing.
    let mut other = StateSnapshot::new();
    for (key, _) in saved.entries() {
        other.insert(key, "not a snapshot");
    }
    next.restore_state(&other);
    assert_eq!(next.enter(|| restored.current()), SavedRoute::Order(1));
}

thread_local! {
    static OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The gate is installed after the router is made. What was saved is behind it, not on top of the lock.
#[test]
fn a_locked_app_comes_back_locked_and_opens_where_it_was() {
    let rt = Runtime::new();
    let router = Router::with_tabs(&rt, vec![SavedRoute::Home, SavedRoute::Account]);
    rt.enter(|| {
        router.push(SavedRoute::Order(1));
        router.present(SavedRoute::Order(2));
        router.present_sheet("filters", vec![0.5]);
        // Locked when it was saved, too: the stacks are the tabs' and not the lock's.
        OPEN.set(false);
        router.gate(|| OPEN.get(), SavedRoute::Gone);
    });
    let saved = rt.snapshot_state(|_| None);

    let mut rt = Runtime::new();
    rt.restore_state(&saved);
    let router = Router::with_tabs(&rt, vec![SavedRoute::Home, SavedRoute::Account]);
    rt.enter(|| {
        router.gate(|| OPEN.get(), SavedRoute::Gone);
        assert_eq!((router.current(), router.depth()), (SavedRoute::Gone, 1));
        OPEN.set(true);
        router.refresh_gate();
        assert_eq!((router.current(), router.depth()), (SavedRoute::Order(2), 3));
        assert!(router.is_modal(), "a screen that was presented comes back as one");
        router.dismiss();
        assert_eq!(router.current(), SavedRoute::Order(1));
    });
}

/// The system ended the app with a sheet open, and a tapped notification starts it: its screen is what the user sees,
/// over what was left, and behind the lock until it is opened.
#[test]
fn a_link_opens_over_what_was_left_and_closes_its_sheet() {
    let tabs = || vec![SavedRoute::Home, SavedRoute::Account];
    let rt = Runtime::new();
    let router = Router::with_tabs(&rt, tabs());
    rt.enter(|| {
        router.push(SavedRoute::Order(1));
        router.present_sheet("filters", vec![0.5]);
    });
    let saved = rt.snapshot_state(|_| None);

    for locked in [false, true] {
        let mut rt = Runtime::new();
        rt.restore_state(&saved);
        let router = Router::with_tabs(&rt, tabs());
        rt.enter(|| {
            assert_eq!(router.active_sheet().map(|sheet| sheet.id).as_deref(), Some("filters"));
            if locked {
                OPEN.set(false);
                router.gate(|| OPEN.get(), SavedRoute::Gone);
            }
            assert!(router.handle_deep_link("shop://order:2"));
            assert_eq!(router.is_gated(), locked);
            if locked {
                assert_eq!(router.current(), SavedRoute::Gone, "the link waits, too");
                OPEN.set(true);
                router.refresh_gate();
            }
            assert_eq!((router.current(), router.depth(), router.active_sheet()), (SavedRoute::Order(2), 3, None));
            router.pop();
            assert_eq!(router.current(), SavedRoute::Order(1));
        });
    }

    // A link that names no screen closes nothing.
    rt.enter(|| {
        assert!(!router.handle_deep_link("shop://nowhere"));
        assert!(router.active_sheet().is_some());
    });
}

/// Signing up is done over the closed gate, and the phone is put away in the middle of it.
#[test]
fn what_is_open_over_a_closed_gate_comes_back_over_the_same_gate_only() {
    OPEN.set(false);
    let app = |rt: &Runtime, fallback| {
        let router = Router::new(rt, SavedRoute::Home);
        rt.enter(|| router.gate(|| OPEN.get(), fallback));
        router
    };
    let rt = Runtime::new();
    let router = app(&rt, SavedRoute::Account);
    rt.enter(|| router.push(SavedRoute::Order(1)));
    let saved = rt.snapshot_state(|_| None);

    let brought_back = |fallback| {
        let mut rt = Runtime::new();
        rt.restore_state(&saved);
        let router = app(&rt, fallback);
        (rt, router)
    };
    let (rt, router) = brought_back(SavedRoute::Account);
    rt.enter(|| {
        assert_eq!((router.current(), router.depth()), (SavedRoute::Order(1), 2));
        router.pop();
        assert_eq!(router.current(), SavedRoute::Account);
        OPEN.set(true);
        router.refresh_gate();
        assert_eq!((router.current(), router.depth()), (SavedRoute::Home, 1));
        // Signed out later, the gate starts at its own screen.
        OPEN.set(false);
        router.refresh_gate();
        assert_eq!((router.current(), router.depth()), (SavedRoute::Account, 1));
    });

    let (rt, router) = brought_back(SavedRoute::Gone);
    assert_eq!(rt.enter(|| (router.current(), router.depth())), (SavedRoute::Gone, 1), "a lock, where there was a sign-up");
}

/// iOS shows every app that leaves the screen in the other appearance too, for its pictures, so this happens each time.
#[test]
fn a_switch_to_dark_leaves_a_sign_up_where_it_is() {
    OPEN.set(false);
    let app = |rt: &mut Runtime| {
        let router = Router::new(rt, SavedRoute::Home);
        rt.enter(|| router.gate(|| OPEN.get(), SavedRoute::Account));
        rt.build(|cx| {
            cx.text("Sign up");
        });
        router
    };
    let mut rt = Runtime::new();
    let router = app(&mut rt);
    rt.enter(|| router.push(SavedRoute::Order(1)));
    for dark_mode in [true, false] {
        rt.set_viewport(Viewport { dark_mode, ..rt.viewport() });
        let mut next = rt.successor();
        let router = app(&mut next);
        assert_eq!(next.enter(|| (router.current(), router.depth())), (SavedRoute::Order(1), 2), "dark: {dark_mode}");
        rt = next;
    }
    OPEN.set(true);
    let mut rt = {
        rt.set_viewport(Viewport { dark_mode: true, ..rt.viewport() });
        rt.successor()
    };
    let router = app(&mut rt);
    assert_eq!(rt.enter(|| router.current()), SavedRoute::Home, "and it opens when it may");
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Page {
    Home,
    News,
    Account,
    Order(u32),
    /// Its id is a secret, and nothing makes it again from it.
    Reset(String),
    /// It could be made again, and says that it must not.
    Pay(u32),
}

impl Route for Page {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::News => "news".into(),
            Self::Account => "account".into(),
            Self::Order(n) => format!("order/{n}"),
            Self::Reset(token) => format!("reset/{token}"),
            Self::Pay(n) => format!("pay/{n}"),
        }
    }
    fn from_route_id(id: &str) -> Option<Self> {
        let number = |prefix: &str| id.strip_prefix(prefix)?.parse().ok();
        match id {
            "home" => Some(Self::Home),
            "news" => Some(Self::News),
            "account" => Some(Self::Account),
            _ => number("order/").map(Self::Order).or_else(|| number("pay/").map(Self::Pay)),
        }
    }
    fn comes_back(&self) -> bool {
        !matches!(self, Self::Pay(_))
    }
}

fn brought_back(rt: Runtime, tabs: Vec<Page>) -> (Runtime, Router<Page>, String) {
    let saved = rt.snapshot_state(|_| None);
    let text = String::from_utf8_lossy(&saved.to_bytes()).into_owned();
    drop(rt);
    let mut rt = Runtime::new();
    rt.restore_state(&saved);
    let router = Router::with_tabs(&rt, tabs);
    (rt, router, text)
}

/// Tabs were matched by their position, so an update that adds one gave the new tab the root of another.
#[test]
fn a_tab_is_found_by_what_it_is_and_not_by_its_place() {
    let rt = Runtime::new();
    let router = Router::with_tabs(&rt, vec![Page::Home, Page::Account]);
    rt.enter(|| {
        router.switch_tab(1);
        router.push(Page::Order(7));
    });
    let (rt, router, _) = brought_back(rt, vec![Page::Home, Page::News, Page::Account]);
    rt.enter(|| {
        assert_eq!((router.active_tab(), router.current(), router.depth()), (2, Page::Order(7), 2));
        router.switch_tab(1);
        assert_eq!((router.current(), router.depth()), (Page::News, 1));
    });
    // And one that the app no longer has is left out, with the choice of it.
    let (rt, router, _) = brought_back(rt, vec![Page::Account, Page::Home]);
    rt.enter(|| {
        assert_eq!((router.active_tab(), router.current()), (0, Page::Order(7)), "News is gone, so the app opens where it does");
    });
}

#[test]
fn a_route_that_must_not_come_back_is_not_written_and_takes_along_what_was_opened_from_it() {
    for (route, id) in [(Page::Reset("tok_SECRET".into()), "tok_SECRET"), (Page::Pay(3), "pay/3")] {
        let rt = Runtime::new();
        let router = Router::with_tabs(&rt, vec![Page::Home]);
        rt.enter(|| {
            router.push(Page::Order(1));
            router.push(route);
            router.push(Page::Order(2));
        });
        let (rt, router, text) = brought_back(rt, vec![Page::Home]);
        assert!(!text.contains(id) && !text.contains("order/2"), "{id} is on the disk");
        assert_eq!(rt.enter(|| (router.current(), router.depth())), (Page::Order(1), 2));
    }
}

/// Whoever waits for the answer is gone when the app comes back, so the user would choose and nothing would happen.
#[test]
fn a_screen_opened_for_a_result_stays_away_and_its_caller_comes_back() {
    let rt = Runtime::new();
    let router = Router::with_tabs(&rt, vec![Page::Home]);
    rt.enter(|| {
        router.push(Page::Order(1));
        router.push_for_result::<u32>(Page::Account, |_| {});
        router.push(Page::News);
    });
    let (rt, router, _) = brought_back(rt, vec![Page::Home]);
    assert_eq!(rt.enter(|| (router.current(), router.depth())), (Page::Order(1), 2));
}

#[test]
fn two_routers_of_the_same_routes_keep_their_own_stacks() {
    let app = |rt: &Runtime| (Router::with_tabs(rt, vec![Page::Home]), Router::with_tabs(rt, vec![Page::News]));
    let rt = Runtime::new();
    let (left, right) = app(&rt);
    rt.enter(|| {
        left.push(Page::Order(1));
        right.push(Page::Order(2));
    });
    let saved = rt.snapshot_state(|_| None);
    let mut rt = Runtime::new();
    rt.restore_state(&saved);
    let (left, right) = app(&rt);
    assert_eq!(rt.enter(|| (left.current(), right.current())), (Page::Order(1), Page::Order(2)));
}
