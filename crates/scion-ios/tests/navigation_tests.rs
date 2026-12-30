//! The router is the one place that knows where the user is, with the system's bars and sheets on
//! screen. These run the decisions `mounter/native.rs` acts on, against a real `Router`.
//!
//! What UIKit does by itself is played by [`TabBar`] and by calling [`SheetDesk::gone`]: that it selects
//! the tab under the finger before it tells its delegate, and that it says when the user swiped a sheet
//! away and not when code closed it. A device has to confirm those two. The tests at the end that read
//! the source only hold a call in its place; they do not show that it works.

use std::cell::Cell;

use scion_core::native::{self, part};
use scion_core::{A11yState, EventPayload, NodeId, Runtime, Signal, UiContext, WidgetKind};
use scion_ios::choices::{Dialog, MenuBy};
use scion_ios::navigation::{
    Bar, BarContent, BarStep, Detent, Request, Sheet, SheetDesk, SheetStep, bar_height, detent_option, detents,
    on_screen, selected, stops_backdrop_tap, taps, wants_sheet,
};
use scion_router::{DeepLinkTarget, Route, Router};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Page {
    Home,
    Trips,
    Trip(u32),
    Login,
}

impl Route for Page {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::Trips => "trips".into(),
            Self::Trip(n) => format!("trip/{n}"),
            Self::Login => "login".into(),
        }
    }

    fn from_route_id(id: &str) -> Option<Self> {
        match id {
            "home" => Some(Self::Home),
            "trips" => Some(Self::Trips),
            "login" => Some(Self::Login),
            _ => id.strip_prefix("trip/")?.parse().ok().map(Self::Trip),
        }
    }

    fn parse_deep_link_stack(url: &str) -> Option<DeepLinkTarget<Self>> {
        let trip = Self::from_route_id(url.strip_prefix("app://")?)?;
        Some(DeepLinkTarget::in_tab(1, vec![Self::Trips, trip]))
    }
}

thread_local! {
    static SIGNED_IN: Cell<bool> = const { Cell::new(true) };
    /// The app has something unsaved and does not switch tabs.
    static STAYS: Cell<bool> = const { Cell::new(false) };
}

/// The request `scion_ui::native_tab_bar` builds, wired as the shell wires its dock.
fn tab_bar(cx: &mut UiContext<'_>, router: Router<Page>) -> NodeId {
    let active = router.select_tab();
    cx.view(|cx| {
        for (i, (symbol, label)) in [("house", "Home"), ("map", "Trips")].into_iter().enumerate() {
            cx.button(label)
                .tag(format!("{}:symbol={symbol}", part::ITEM))
                .hidden(true)
                .reactive(move |patch| patch.set_a11y_state(A11yState::selected(active.get() == i)))
                .on_tap(move || {
                    if STAYS.get() {
                    } else if router.active_tab() != i {
                        router.switch_tab(i);
                    } else if router.can_pop() {
                        router.pop_to_root(true);
                    }
                });
        }
    })
    .tag(native::TAB_BAR)
    .id()
}

/// A `UITabBar` as the mounter drives it.
struct TabBar {
    node: NodeId,
    shown: Option<BarContent>,
    selected: Option<usize>,
}

impl TabBar {
    fn settle(&mut self, rt: &mut Runtime) -> BarStep {
        rt.flush_mutations();
        let model = native::read(rt, self.node).unwrap();
        let content = BarContent::of(Bar::Tabs, &model, false);
        let step = BarStep::of(self.shown.as_ref(), self.selected, &content, selected(&model));
        if step.rebuild {
            (self.shown, self.selected) = (Some(content), None);
        }
        if let Some(tab) = step.select {
            self.selected = tab;
        }
        step
    }

    /// UIKit selects, then reports.
    fn press(&mut self, rt: &mut Runtime, index: usize) -> BarStep {
        self.selected = Some(index);
        let tap = taps(&native::read(rt, self.node).unwrap())[index].unwrap();
        rt.dispatch_event(tap, EventPayload::Click);
        self.settle(rt)
    }
}

fn tabbed() -> (Runtime, Router<Page>, TabBar) {
    SIGNED_IN.set(true);
    let mut rt = Runtime::new();
    let (router, node) = rt.build(|cx| {
        let router = Router::create_with_tabs(cx, vec![Page::Home, Page::Trips]);
        (router, tab_bar(cx, router))
    });
    let mut bar = TabBar { node, shown: None, selected: None };
    assert_eq!(bar.settle(&mut rt), BarStep { rebuild: true, select: Some(Some(0)) });
    (rt, router, bar)
}

#[test]
fn a_tab_the_user_picks_is_the_routers_and_the_bar_agrees() {
    let (mut rt, router, mut bar) = tabbed();
    let step = bar.press(&mut rt, 1);
    assert_eq!(rt.enter(|| router.active_tab()), 1);
    assert_eq!(step, BarStep { rebuild: false, select: None }, "nothing is written to a bar that is right");

    // Again on the current tab: once, to its root.
    rt.enter(|| router.push(Page::Trip(7)));
    bar.settle(&mut rt);
    bar.press(&mut rt, 1);
    assert_eq!(rt.enter(|| router.current()), Page::Trips);
    assert_eq!(bar.selected, Some(1));
}

/// The bar has moved already and nothing in the arena changes, so a host that compared the arena with
/// its last state would leave the bar on a tab the app is not on.
#[test]
fn a_tab_the_app_refuses_is_taken_back_on_the_bar() {
    let (mut rt, router, mut bar) = tabbed();
    STAYS.set(true);
    let step = bar.press(&mut rt, 1);
    STAYS.set(false);
    assert_eq!(rt.enter(|| router.active_tab()), 0);
    assert_eq!(step, BarStep { rebuild: false, select: Some(Some(0)) });
    assert_eq!(bar.selected, Some(0));
}

/// The router keeps the tab for after signing in, behind the gate it closes. The bar has to keep it too.
#[test]
fn a_tab_picked_as_a_gate_closes_is_the_one_behind_it() {
    let (mut rt, router, mut bar) = tabbed();
    rt.enter(|| router.gate(|| SIGNED_IN.get(), Page::Login));
    SIGNED_IN.set(false);
    bar.press(&mut rt, 1);
    assert_eq!(rt.enter(|| router.current()), Page::Login);
    assert_eq!(bar.selected, Some(rt.enter(|| router.active_tab())));
    SIGNED_IN.set(true);
    rt.enter(|| router.refresh_gate());
    bar.settle(&mut rt);
    assert_eq!((rt.enter(|| router.current()), bar.selected), (Page::Trips, Some(1)));
}

#[test]
fn a_deep_link_and_a_restored_app_move_the_bar_without_a_press() {
    let (mut rt, router, mut bar) = tabbed();
    assert!(rt.enter(|| router.handle_deep_link("app://trip/4")));
    assert_eq!(bar.settle(&mut rt), BarStep { rebuild: false, select: Some(Some(1)) });
    assert_eq!(rt.enter(|| router.current()), Page::Trip(4));
    let saved = rt.snapshot_state(|_| None);

    let (mut rt, router, mut bar) = tabbed();
    rt.restore_state(&saved);
    bar.settle(&mut rt);
    assert_eq!(bar.selected, Some(1));
    assert_eq!(rt.enter(|| router.current()), Page::Trip(4));
}

#[test]
fn a_navigation_bar_has_one_way_back_and_it_is_the_routers() {
    let mut rt = Runtime::new();
    let (router, node) = rt.build(|cx| {
        let router = Router::create(cx, Page::Trips);
        router.push(Page::Trip(1));
        let node = cx
            .view(|cx| {
                cx.text("Trip").tag(part::TITLE).hidden(true);
                cx.button("Trips").tag("scion:part:item:back").hidden(true).on_tap(move || router.pop());
                cx.button("Share")
                    .tag("scion:part:item:symbol=square.and.arrow.up")
                    .a11y_label("Share this trip")
                    .hidden(true)
                    .on_tap(|| {});
                cx.button("Delete").tag("scion:part:item:destructive").reactive(|p| p.set_a11y_disabled(true)).hidden(true);
            })
            .tag(native::NAV_BAR)
            .id();
        (router, node)
    });
    let model = native::read(&rt, node).unwrap();
    let content = BarContent::of(Bar::Navigation, &model, true);
    assert_eq!(content.title.as_deref(), Some("Trip"));
    assert!(content.dark);
    let back = content.back.unwrap();
    assert_eq!((back.index, back.spoken.as_str(), back.symbol.as_deref()), (0, "Trips", Some("chevron.backward")));
    let actions: Vec<_> =
        content.buttons.iter().map(|b| (b.index, b.spoken.as_str(), b.destructive, b.enabled)).collect();
    assert_eq!(actions, [(1, "Share this trip", false, true), (2, "Delete", true, false)]);

    rt.dispatch_event(taps(&model)[back.index].unwrap(), EventPayload::Click);
    assert_eq!(rt.enter(|| router.current()), Page::Trips);
    assert_eq!(taps(&model)[2], None, "an action without a handler does nothing");
}

/// A message that comes in must not make the bar anew: the chosen tab would light up again.
#[test]
fn a_badge_is_written_on_the_tabs_there_are() {
    let mut rt = Runtime::new();
    let (unread, node) = rt.build(|cx| {
        let unread = cx.create_signal(0u32);
        let node = cx
            .view(|cx| {
                cx.button("Home").tag(part::ITEM).hidden(true);
                cx.button("Inbox").tag("scion:part:item:search").hidden(true).reactive(move |patch| {
                    let value = Some(unread.get()).filter(|n| *n > 0).map(|n| n.to_string());
                    patch.set_a11y_state(A11yState { value, ..A11yState::selected(true) });
                });
            })
            .tag(native::TAB_BAR)
            .id();
        (unread, node)
    });
    let content = |rt: &Runtime| BarContent::of(Bar::Tabs, &native::read(rt, node).unwrap(), false);
    rt.flush_mutations();
    let before = content(&rt);
    assert_eq!((before.buttons[1].badge.as_deref(), before.buttons[1].search), (None, true));
    unread.set(3);
    rt.flush_mutations();
    let after = content(&rt);
    assert_eq!(after.buttons[1].badge.as_deref(), Some("3"));
    assert!(after.has_the_items_of(&before) && !after.has_the_items_of(&after), "nothing to write when nothing differs");
    let renamed = BarContent { title: Some("x".into()), ..before.clone() };
    assert!(!renamed.has_the_items_of(&before));
    // The page behind it turns black: other colours, and the same tabs.
    let mut night = BarContent { tint: Some(0x1D24_33FF), ..before.clone() };
    let day = night.clone().over(Some(0xFFFF_FFFF));
    night = night.over(Some(0x0000_00FF));
    assert!(night != day && night.has_the_items_of(&day));
}

/// Only a navigation bar has somewhere to go back from: anywhere else the item is a button like others.
#[test]
fn a_toolbar_keeps_every_item_it_was_given() {
    let mut rt = Runtime::new();
    let node = rt.build(|cx| {
        cx.view(|cx| {
            cx.text("Unused").tag(part::TITLE).hidden(true);
            cx.button("Back").tag("scion:part:item:back").hidden(true);
            cx.button("Next").tag(part::ITEM).hidden(true);
        })
        .tag(native::TOOLBAR)
        .id()
    });
    let content = BarContent::of(Bar::Toolbar, &native::read(&rt, node).unwrap(), false);
    assert_eq!((content.title, content.back, content.buttons.len()), (None, None, 2));
}

#[test]
fn a_toolbar_stands_on_the_inset_and_a_tab_bar_covers_it() {
    assert_eq!(bar_height(Bar::Tabs, 83.0, 34.0), 83.0);
    assert_eq!(bar_height(Bar::Toolbar, 78.0, 34.0), 44.0);
    assert_eq!(bar_height(Bar::Toolbar, 44.0, 34.0), 44.0, "above another bar the container has no inset in it");
    assert_eq!(bar_height(Bar::Navigation, 44.0, 34.0), 44.0);
}

struct SheetApp {
    rt: Runtime,
    open: Signal<bool>,
    covered: Signal<bool>,
    request: NodeId,
}

/// The request `BottomSheet::mount_native` builds, in a screen that something can cover.
fn sheet_app(refuses: bool) -> SheetApp {
    let mut rt = Runtime::new();
    let (open, covered, request) = rt.build(|cx| {
        let (open, covered) = (cx.create_signal(false), cx.create_signal(false));
        let mut request = NodeId::default();
        cx.view(|cx| {
            cx.view(|cx| {
                request = cx
                    .view(|cx| {
                        let part = cx.switch(open).tag(part::OPEN).hidden(true);
                        if refuses {
                            part.on_value_changed(move |_| open.set(true));
                        }
                        cx.view(|_| {}).tag(part::CONTENT).reactive(move |p| p.set_hidden(!open.get()));
                    })
                    .tag("scion:native:sheet:persistent:detents=0.45/0.9")
                    .id();
            })
            .reactive(move |p| p.set_hidden(!open.get()));
        })
        .reactive(move |p| p.set_hidden(covered.get()));
        (open, covered, request)
    });
    rt.flush_mutations();
    SheetApp { rt, open, covered, request }
}

impl SheetApp {
    fn next(&mut self, desk: &mut SheetDesk) -> Option<SheetStep> {
        self.rt.flush_mutations();
        let wanted: Vec<_> = wants_sheet(&self.rt, self.request).then_some(Sheet::Request(self.request)).into_iter().collect();
        desk.next(&wanted)
    }

    /// The user swipes it away: UIKit has closed it, and then says so.
    fn swipe(&mut self, desk: &mut SheetDesk) {
        let report = native::read(&self.rt, self.request).unwrap().open.unwrap().1.unwrap();
        self.rt.dispatch_event(report, EventPayload::Value(0.0));
        assert_eq!(desk.gone(), Some((Sheet::Request(self.request), true)));
    }
}

/// Desync 1 of the audit: the sheet was gone and the app still had it open.
#[test]
fn a_sheet_swiped_away_is_closed_in_the_app_too() {
    let mut app = sheet_app(false);
    let sheet = Sheet::Request(app.request);
    let mut desk = SheetDesk::default();
    assert_eq!(app.next(&mut desk), None);
    app.open.set(true);
    assert_eq!(app.next(&mut desk), Some(SheetStep::Present(sheet)));
    assert_eq!(app.next(&mut desk), None, "once");
    app.swipe(&mut desk);
    assert!(!app.open.get_untracked());
    assert_eq!(app.next(&mut desk), None);
    app.open.set(true);
    assert_eq!(app.next(&mut desk), Some(SheetStep::Present(sheet)), "it opens a second time");
}

#[test]
fn a_sheet_the_app_will_not_close_comes_back() {
    let mut app = sheet_app(true);
    let mut desk = SheetDesk::default();
    app.open.set(true);
    app.next(&mut desk);
    app.swipe(&mut desk);
    assert_eq!(app.next(&mut desk), Some(SheetStep::Present(Sheet::Request(app.request))));
}

/// The app opens it again while it is on its way out: UIKit cannot present until it has gone.
#[test]
fn a_sheet_reopened_while_it_closes_waits_for_the_end() {
    let mut app = sheet_app(false);
    let sheet = Sheet::Request(app.request);
    let mut desk = SheetDesk::default();
    app.open.set(true);
    app.next(&mut desk);
    app.open.set(false);
    assert_eq!(app.next(&mut desk), Some(SheetStep::Close(sheet)));
    app.open.set(true);
    assert_eq!(app.next(&mut desk), None);
    assert_eq!(desk.gone(), Some((sheet, false)), "not the user: nothing is reported");
    assert_eq!(app.next(&mut desk), Some(SheetStep::Present(sheet)));
}

/// A drawn sheet is in its screen and goes behind a closed gate with it. The system's is over everything,
/// so it would have stayed on top of the sign-in screen.
#[test]
fn a_sheet_goes_with_its_screen_and_returns_with_it() {
    let mut app = sheet_app(false);
    let sheet = Sheet::Request(app.request);
    let mut desk = SheetDesk::default();
    app.open.set(true);
    app.next(&mut desk);
    app.covered.set(true);
    assert_eq!(app.next(&mut desk), Some(SheetStep::Close(sheet)));
    assert!(!on_screen(&app.rt, app.request), "which is why it goes without an animation");
    assert!(app.open.get_untracked(), "the app closed nothing");
    desk.gone();
    app.covered.set(false);
    assert_eq!(app.next(&mut desk), Some(SheetStep::Present(sheet)));
}

/// A rebuilt tree uses the ids of the last one again.
#[test]
fn a_sheet_whose_node_is_gone_closes_whatever_has_its_id_now() {
    let (a, b) = (Sheet::Request(NodeId::default()), Sheet::Router);
    let mut desk = SheetDesk::default();
    assert_eq!(desk.next(&[a, b]), Some(SheetStep::Present(a)), "one at a time");
    desk.orphan(b);
    assert!(desk.is_open(), "another one's node");
    desk.orphan(a);
    assert_eq!(desk.next(&[a]), Some(SheetStep::Close(a)));
    assert_eq!(desk.next(&[b]), None);
    assert_eq!(desk.gone(), Some((a, false)));
    assert_eq!(desk.next(&[b]), Some(SheetStep::Present(b)));
}

#[test]
fn a_sheet_stops_at_each_height_once() {
    use Detent::{Fraction, Large, Medium};
    assert_eq!(detents(&[0.4, 0.6], false), [Medium], "iOS 15 has two heights, and these are one of them");
    assert_eq!(detents(&[0.9, 0.45], false), [Medium, Large]);
    assert_eq!(detents(&[0.9, 0.45, 0.45], true), [Fraction(0.45), Fraction(0.9)]);
    assert_eq!(detents(&[1.0], true), [Large]);
    assert_eq!(detents(&[], true), [Fraction(0.65)]);
    assert_eq!(detents(&[f32::NAN, 0.0, -1.0], false), [Medium]);
    let app = sheet_app(false);
    let model = native::read(&app.rt, app.request).unwrap();
    assert_eq!(detent_option(&model), [0.45, 0.9]);
    assert!(model.flag("persistent"));
}

#[test]
fn what_ios_does_not_mount_is_refused_and_not_passed_over() {
    let of = |tag| Request::of(tag, WidgetKind::View);
    assert_eq!(of("scion:native:tab-bar"), Some(Ok(Request::Bar(Bar::Tabs))));
    assert_eq!(of("scion:native:sheet:detents=0.5"), Some(Ok(Request::Sheet)));
    assert_eq!(of("scion:native:alert:persistent"), Some(Ok(Request::Dialog(Dialog::Alert))));
    assert!(matches!(of(native::MENU), Some(Err(_))), "a menu without an anchor has nowhere to open");
    assert_eq!(of("scion:native:menu:anchor=7"), Some(Ok(Request::Menu(MenuBy::Tap))));
    assert!(matches!(of(native::SEARCH), Some(Err(_))), "it is a text input");
    assert!(matches!(of("scion:native:made-up:x=1"), Some(Err(_))));
    assert!(matches!(Request::of(native::TOOLBAR, WidgetKind::Text), Some(Err(_))));
    for other in [native::GLASS, part::ITEM, "scion:route:home", "my-tag"] {
        assert_eq!(of(other), None, "{other}");
    }
}

/// `scion-ui` builds nothing else for what is declared, so a base that is not mounted is an empty box.
#[test]
fn every_component_ios_declares_is_one_it_mounts() {
    for tag in scion_ios::native::DECLARED.into_iter().filter(|tag| tag.starts_with("scion:native:")) {
        let asked = match tag {
            native::MENU | native::CONTEXT_MENU => Request::of(&format!("{tag}:anchor=1"), WidgetKind::View),
            native::SEARCH => Request::of(tag, WidgetKind::TextInput),
            _ => Request::of(tag, WidgetKind::View),
        };
        assert!(matches!(asked, Some(Ok(_))), "{tag}");
    }
}

/// Glass has no background colour, so a tap on a panel of it closed the overlay it was in.
#[test]
fn a_touch_on_glass_is_not_a_touch_on_the_backdrop() {
    assert!(stops_backdrop_tap(0.0, true, false));
    assert!(stops_backdrop_tap(0.0, false, true));
    assert!(stops_backdrop_tap(1.0, false, false));
    assert!(!stops_backdrop_tap(0.0, false, false), "a layout container is see-through");
}

// ---- Weak: these read the source ----

/// Two stacks can only disagree if there are two.
#[test]
fn source_no_controller_is_given_a_stack_or_tabs() {
    let sources = [
        include_str!("../src/app.rs"),
        include_str!("../src/brownfield.rs"),
        include_str!("../src/mounter.rs"),
        include_str!("../src/mounter/native.rs"),
    ];
    for call in ["pushViewController", "popViewController", "popToRootViewController", "setViewControllers", "UITabBarController::"] {
        assert!(sources.iter().all(|source| !source.contains(call)), "{call}");
    }
}

/// The one file that does have controllers has them for their bars. A page with something in it, a second page
/// or a tab that UIKit goes to by itself would each be a second answer to where the user is.
#[test]
fn source_a_controller_that_is_there_for_its_bar_has_empty_pages() {
    let chrome = include_str!("../src/mounter/chrome.rs");
    for call in ["pushViewController", "popViewController", "setViewControllers", "presentViewController"] {
        assert!(!chrome.contains(call), "{call}");
    }
    assert_eq!(chrome.matches("UINavigationController::").count(), 1);
    assert_eq!(chrome.matches("initWithRootViewController(mtm.alloc(), &page)").count(), 1);
    assert_eq!(chrome.matches("UIViewController::new(").count(), 1, "every page is `empty_page`");
    // That the router is asked first, and what happens when it says no, is pressed in UIKit: `mac_answers`.
}

#[test]
fn source_native_components_settle_after_a_flush_that_changed_nothing() {
    let app = include_str!("../src/app.rs");
    let ops = app.find("self.mounter.apply_ops(&ops, &self.runtime);").unwrap();
    let settle = app.find("self.unsettled = true;\n        self.settle_native();").unwrap();
    assert!(ops < settle);
    // Not while input waits, and then again after it was delivered and on every frame: it need not lead to a flush.
    assert!(app.contains("if self.unsettled && !APP_STATE.with(HostCell::pending) {"));
    for (after, what) in [("for (handler, payload) in pending.drain_events()", "a delivery"), ("self.advance_vsync(target_s);", "a frame")] {
        let rest = &app[app.find(after).unwrap()..];
        let body = &rest[..rest.find("\n    }\n").unwrap()];
        assert!(body.contains("self.settle_native();"), "after {what}");
    }
    assert_eq!(app.matches("self.mounter.settle_native(").count(), 1, "nothing goes around that");
}

#[test]
fn source_the_hosts_back_gesture_waits_for_the_routers() {
    let feedback = include_str!("../src/mounter/feedback.rs");
    assert!(feedback.contains("gestureRecognizer:shouldBeRequiredToFailByGestureRecognizer:"));
    assert!(feedback.contains("edge.setDelegate(Some(ProtocolObject::from_ref(&*controller)));"));
}
