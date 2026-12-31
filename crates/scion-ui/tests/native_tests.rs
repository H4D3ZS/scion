//! `scion_ui::native`: one call that is a request where the host mounts the component, and the drawn
//! component everywhere else.

use std::ops::RangeInclusive;

use scion_core::native::{self, NativeModel};
use scion_layout::SAFE_BOTTOM_TAG;
use scion_ui::prelude::*;

/// Builds `make` on a host that declares `bases`, laid out on a phone, and hands back its root.
fn on_host<T>(bases: &[&'static str], make: impl FnOnce(&mut UiContext<'_>) -> T) -> (Runtime, LayoutEngine, T) {
    let mut rt = Runtime::with_viewport(Viewport {
        width: 390.0,
        height: 844.0,
        scale_factor: 3.0,
        safe_insets: Insets { top: 47.0, bottom: 34.0, left: 0.0, right: 0.0 },
        ..Viewport::default()
    });
    native::declare(bases);
    let made = rt.build(|cx| {
        let mut made = None;
        cx.vstack(|cx| made = Some(make(cx))).width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0));
        made.unwrap()
    });
    native::declare(&[]);
    let mut engine = LayoutEngine::new();
    settle(&mut rt, &mut engine);
    (rt, engine, made)
}

fn settle(rt: &mut Runtime, engine: &mut LayoutEngine) {
    rt.flush_mutations();
    engine.compute(rt, &mut MockTextMeasurer::new());
}

/// Every node under the root in order: depth, kind, tag, text, spoken name, whether it is hidden.
type Shape = Vec<(usize, WidgetKind, Option<String>, Option<String>, Option<String>, bool)>;

fn shape(rt: &Runtime) -> Shape {
    let mut out = Vec::new();
    let mut stack = vec![(0, rt.root().unwrap())];
    while let Some((depth, id)) = stack.pop() {
        let n = rt.get_node(id).unwrap();
        out.push((depth, n.kind, n.tag.clone(), n.text.clone(), n.a11y_label.clone(), n.visibility.hidden));
        stack.extend(n.children.iter().rev().map(|&child| (depth + 1, child)));
    }
    out
}

fn requests(rt: &Runtime) -> Vec<NodeId> {
    let asks = |tag: &Option<String>| tag.as_deref().is_some_and(|tag| tag.starts_with("scion:native:"));
    rt.nodes().filter(|(_, n)| asks(&n.tag)).map(|(id, _)| id).collect()
}

/// The one request in the tree.
fn request(rt: &Runtime) -> (NodeId, NativeModel) {
    let ids = requests(rt);
    assert_eq!(ids.len(), 1, "one request");
    (ids[0], native::read(rt, ids[0]).expect("a readable request"))
}

fn pick(rt: &mut Runtime, item: usize) {
    let tap = request(rt).1.items[item].tap.expect("an item that can be picked");
    assert!(rt.dispatch_event(tap, EventPayload::Click));
    rt.flush_mutations();
}

fn change(rt: &mut Runtime, value: f32) {
    let changed = request(rt).1.value.unwrap().1.expect("a value that can be changed");
    assert!(rt.dispatch_event(changed, EventPayload::Value(value)));
    rt.flush_mutations();
}

fn value(rt: &Runtime) -> ControlStyle {
    request(rt).1.value.expect("a value").0
}

fn selected(rt: &Runtime) -> Vec<bool> {
    request(rt).1.items.iter().map(|item| item.selected).collect()
}

fn tap_named(rt: &mut Runtime, name: &str) {
    let found = rt.nodes().find(|(_, n)| n.a11y_label.as_deref() == Some(name)).map(|(id, _)| id);
    assert!(rt.tap(found.unwrap_or_else(|| panic!("nothing is called {name}"))));
    rt.flush_mutations();
}

type MenuCall =
    for<'a> fn(&'a mut UiContext<'_>, &'static str, Signal<bool>, NodeId, &[MenuItem], Theme, fn(usize)) -> NodeBuilder<'a>;
type DayCall = for<'a> fn(
    &'a mut UiContext<'_>,
    &'static str,
    Signal<CalendarDate>,
    RangeInclusive<CalendarDate>,
    Theme,
) -> NodeBuilder<'a>;

const DAY: CalendarDate = CalendarDate { year: 2026, month: 12, day: 28 };

fn day(n: i64) -> CalendarDate {
    DAY.add_days(n)
}

fn theme() -> Theme {
    Theme::light()
}

fn menu_items() -> [MenuItem; 3] {
    [
        MenuItem::new("Edit").icon("pencil"),
        MenuItem::new("Copy").shortcut("C"),
        MenuItem::new("Delete").destructive().separated().icon("trash"),
    ]
}

const TABS: [(&str, &str); 3] = [("house", "Home"), ("magnifyingglass", "Search"), ("person", "You")];

// ---- Nothing declared: the drawn component, and not a trace of a request ----

/// `native` and `drawn` build the same nodes where no host has declared anything.
fn assert_drawn(native: impl FnOnce(&mut UiContext<'_>), drawn: impl FnOnce(&mut UiContext<'_>)) {
    let (ours, ..) = on_host(&[], native);
    let (theirs, ..) = on_host(&[], drawn);
    assert!(requests(&ours).is_empty(), "no host, no request");
    assert_eq!(shape(&ours), shape(&theirs));
}

#[test]
fn without_a_host_each_call_is_the_drawn_component() {
    let items = menu_items();
    for call in [native_dropdown_menu as MenuCall, native_context_menu] {
        assert_drawn(
            |cx| {
                let (open, anchor) = (cx.create_signal(false), cx.button("More").id());
                call(cx, "Actions", open, anchor, &items, theme(), |_| {});
            },
            |cx| {
                let (open, anchor) = (cx.create_signal(false), cx.button("More").id());
                dropdown_menu(cx, open, anchor, &items, theme(), |_| {});
            },
        );
    }
    assert_drawn(
        |cx| {
            let size = cx.create_signal(0);
            native_select_picker(cx, "Size", &["S", "M"], size, theme());
        },
        |cx| {
            let size = cx.create_signal(0);
            select_picker(cx, "Size", &["S", "M"], size, theme());
        },
    );
    assert_drawn(
        |cx| {
            let at = cx.create_signal(TimeOfDay::new(9, 30));
            native_time_picker(cx, "Alarm", at, theme());
        },
        |cx| {
            let at = cx.create_signal(TimeOfDay::new(9, 30));
            time_picker(cx, "Alarm", at, theme());
        },
    );
    assert_drawn(
        |cx| {
            native_tab_bar(cx, &TABS, theme(), |i| i == 0, |_| {});
        },
        |cx| {
            tab_dock(cx, &TABS, theme(), |i| i == 0, |_| {});
        },
    );
}

/// The drawn components these three stand on lack something the call promises, so there is more than
/// the component: the days are held to the range, and a stepper has its label.
#[test]
fn without_a_host_dates_and_steppers_still_are_what_was_asked_for() {
    for call in [native_calendar_picker as DayCall, native_date_picker] {
        let (mut rt, _, on) = on_host(&[], |cx| {
            let on = cx.create_signal(DAY);
            call(cx, "Due", on, day(-2)..=day(1), theme());
            on
        });
        assert!(requests(&rt).is_empty());
        assert!(rt.nodes().any(|(_, n)| n.tag.as_deref() == Some("calendar-picker")));
        tap_named(&mut rt, &day(-1).display());
        assert_eq!(on.get_untracked(), day(-1));
        tap_named(&mut rt, &day(3).display());
        assert_eq!(on.get_untracked(), day(1), "the nearest day in the range");
        // Again, now that the nearest day is what it already has: the month must not keep the refusal.
        tap_named(&mut rt, &day(3).display());
        assert_eq!(on.get_untracked(), day(1));
        let marked = |rt: &Runtime, date: CalendarDate| {
            let cell = |n: &UiNode| n.a11y_label == Some(date.display()) && n.a11y_state.selected == Some(true);
            rt.nodes().any(|(_, n)| cell(n))
        };
        assert!(marked(&rt, day(1)) && !marked(&rt, day(3)));
        // The app's own changes are shown, and are not held to the range.
        on.set(day(2));
        rt.flush_mutations();
        assert!(marked(&rt, day(2)));
        assert_eq!(on.get_untracked(), day(2));
    }

    let (mut rt, _, guests) = on_host(&[], |cx| {
        let guests = cx.create_signal(2_u8);
        native_stepper(cx, "Guests", guests, 1, 3, theme());
        guests
    });
    assert!(requests(&rt).is_empty());
    assert!(rt.nodes().any(|(_, n)| n.text.as_deref() == Some("Guests")));
    tap_named(&mut rt, "Increase, Guests");
    tap_named(&mut rt, "Increase, Guests");
    assert_eq!(guests.get_untracked(), 3);
}

#[test]
fn a_drawn_date_row_opens_on_a_tap_and_closes_on_a_choice() {
    let (mut rt, mut engine, on) = on_host(&[], |cx| {
        let on = cx.create_signal(DAY);
        native_date_picker(cx, "Due", on, day(-9)..=day(9), theme());
        on
    });
    let month = rt.nodes().find(|(_, n)| n.tag.as_deref() == Some("calendar-picker")).map(|(id, _)| id).unwrap();
    let shown = |rt: &Runtime| !rt.get_node(rt.get_node(month).unwrap().parent.unwrap()).unwrap().visibility.hidden;
    assert!(!shown(&rt));
    tap_named(&mut rt, "Due");
    settle(&mut rt, &mut engine);
    assert!(shown(&rt));
    assert!(engine.frame(month).unwrap().height > 200.0);
    tap_named(&mut rt, &day(-1).display());
    assert_eq!(on.get_untracked(), day(-1));
    assert!(!shown(&rt));
}

#[test]
fn without_a_host_the_bars_keep_every_action() {
    let ran = |rt: &mut Runtime, log: Signal<Vec<&'static str>>, name: &str| {
        tap_named(rt, name);
        log.get_untracked().last().copied()
    };
    let items = || vec![MenuItem::new("Share").icon("square.and.arrow.up"), MenuItem::new("Edit")];
    let (mut rt, _, log) = on_host(&[], |cx| {
        let log = cx.create_signal(Vec::new());
        NativeAppBar::new("Trip", theme())
            .back("Trips", move || log.update(|l| l.push("back")))
            .actions(items(), move |i| log.update(|l| l.push(["share", "edit"][i])))
            .mount(cx);
        log
    });
    assert!(requests(&rt).is_empty());
    assert!(rt.nodes().any(|(_, n)| n.text.as_deref() == Some("Trip") && n.a11y_role == A11yRole::Header));
    assert_eq!(ran(&mut rt, log, "Trips"), Some("back"));
    assert_eq!(ran(&mut rt, log, "Share"), Some("share"));
    assert_eq!(ran(&mut rt, log, "Edit"), Some("edit"));

    let (mut rt, engine, log) = on_host(&[], |cx| {
        let log = cx.create_signal(Vec::new());
        native_toolbar(cx, &items(), theme(), move |i| log.update(|l| l.push(["share", "edit"][i])));
        log
    });
    assert!(requests(&rt).is_empty());
    assert_eq!(ran(&mut rt, log, "Share"), Some("share"));
    assert_eq!(ran(&mut rt, log, "Edit"), Some("edit"));
    for (id, n) in rt.nodes().filter(|(_, n)| n.event_handlers.contains_key(&EventKind::Tap)) {
        let frame = engine.frame(id).unwrap();
        assert!(frame.width >= 44.0 && frame.height >= 44.0, "{:?}: {frame:?}", n.a11y_label);
    }
}

// ---- Declared: a request, and nothing drawn beside it ----

/// The request is all there is: what is laid out is empty containers, labels and the inset.
fn assert_nothing_drawn(rt: &Runtime) {
    for (_, n) in rt.nodes() {
        if n.tag.as_deref().is_some_and(|tag| tag.starts_with("scion:part:")) {
            assert!(n.visibility.hidden, "{:?} would show", n.tag);
        } else {
            assert!(matches!(n.kind, WidgetKind::View | WidgetKind::Text), "a drawn {:?}", n.kind);
            assert!(n.event_handlers.is_empty(), "a handler outside the parts");
        }
    }
}

#[test]
fn a_host_gets_only_what_it_declared() {
    // It has an alert. That says nothing about selects.
    let (rt, ..) = on_host(&[native::ALERT], |cx| {
        let size = cx.create_signal(0);
        native_select_picker(cx, "Size", &["S"], size, theme());
    });
    assert!(requests(&rt).is_empty());
}

#[test]
fn a_menu_request_names_its_anchor_and_closes_before_it_acts() {
    for (base, call) in [
        (native::MENU, native_dropdown_menu as MenuCall),
        (native::CONTEXT_MENU, native_context_menu),
    ] {
        let (mut rt, engine, (open, anchor)) = on_host(&[base], |cx| {
            let (open, anchor) = (cx.create_signal(true), cx.view(|_| {}).height(44.0).id());
            call(cx, "Actions", open, anchor, &menu_items(), theme(), |i| {
                assert_eq!(i, 2);
                PICKED.with(|p| p.set(p.get() + 1));
            });
            (open, anchor)
        });
        assert_nothing_drawn(&rt);
        let (id, model) = request(&rt);
        assert_eq!(engine.frame(id), None, "it takes no room");
        assert!(model.tag.starts_with(base));
        assert_eq!(model.label.as_deref(), Some("Actions"));
        assert_eq!(model.option("anchor"), Some(scion_core::node_id_to_u64(anchor).to_string().as_str()));
        assert_eq!(model.tint, Some(theme().accent));
        let [edit, copy, delete] = &model.items[..] else { panic!("{:?}", model.items) };
        assert_eq!((edit.label.as_str(), edit.symbol.as_deref()), ("Edit", Some("pencil")));
        assert_eq!((copy.symbol.as_deref(), copy.destructive, copy.separated), (None, false, false));
        assert_eq!((delete.symbol.as_deref(), delete.destructive, delete.separated), (Some("trash"), true, true));
        assert!(model.open.unwrap().0);

        let before = PICKED.with(std::cell::Cell::get);
        pick(&mut rt, 2);
        assert_eq!(PICKED.with(std::cell::Cell::get), before + 1);
        assert!(!open.get_untracked());
        assert!(!request(&rt).1.open.unwrap().0);

        // Closed by the user, without a choice.
        open.set(true);
        rt.flush_mutations();
        let closed = request(&rt).1.open.unwrap().1.unwrap();
        rt.dispatch_event(closed, EventPayload::Value(0.0));
        assert!(!open.get_untracked());
        assert_eq!(PICKED.with(std::cell::Cell::get), before + 1, "closing is not choosing");
    }
}

thread_local! {
    static PICKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[test]
fn a_select_request_follows_the_signal_both_ways() {
    let (mut rt, engine, size) = on_host(&[native::SELECT], |cx| {
        let size = cx.create_signal(1);
        native_select_picker(cx, "Size", &["S", "M", "L"], size, theme());
        size
    });
    assert_nothing_drawn(&rt);
    let (id, model) = request(&rt);
    assert_eq!(model.label.as_deref(), Some("Size"));
    assert_eq!(model.items.iter().map(|item| &item.label[..]).collect::<Vec<_>>(), ["S", "M", "L"]);
    assert_eq!(selected(&rt), [false, true, false]);
    let frame = engine.frame(id).unwrap();
    assert_eq!((frame.x, frame.width, frame.height), (195.0, 195.0, theme().min_hit), "the end half of the row");
    let spoken_twice = rt.nodes().any(|(_, n)| n.text.as_deref() == Some("Size") && n.a11y_tree != A11yTree::Hidden);
    assert!(!spoken_twice);

    pick(&mut rt, 2);
    assert_eq!(size.get_untracked(), 2);
    assert_eq!(selected(&rt), [false, false, true]);
    size.set(9);
    rt.flush_mutations();
    assert_eq!(selected(&rt), [false; 3]);
}

#[test]
fn a_date_request_counts_days_and_stays_in_its_range() {
    for (base, call) in [
        (native::DATE, native_date_picker as DayCall),
        (native::CALENDAR, native_calendar_picker),
    ] {
        let (mut rt, engine, on) = on_host(&[base], |cx| {
            let on = cx.create_signal(DAY);
            call(cx, "Due", on, day(-30)..=day(30), theme());
            on
        });
        assert_nothing_drawn(&rt);
        let (id, model) = request(&rt);
        assert_eq!((model.tag.as_str(), model.label.as_deref()), (base, Some("Due")));
        let control = value(&rt);
        // 2026-12-28 is 20815 days after 1970-01-01.
        assert_eq!((control.value, control.min, control.max, control.step), (20815.0, 20785.0, 20845.0, 1.0));
        assert!(control.enabled);
        assert_eq!(control.active_rgba, theme().accent);

        change(&mut rt, 20816.0);
        assert_eq!(on.get_untracked(), day(1));
        assert_eq!(value(&rt).value, 20816.0);
        change(&mut rt, 99999.0);
        assert_eq!(on.get_untracked(), day(30));
        on.set(day(-1));
        rt.flush_mutations();
        assert_eq!(value(&rt).value, 20814.0, "the app moves it too");

        let frame = engine.frame(id).unwrap();
        let size = if base == native::DATE { (195.0, 44.0) } else { (390.0, 340.0) };
        assert_eq!((frame.width, frame.height), size);
    }
}

/// A slider needs two ends, so a range of one day cannot be said exactly. What must not happen is
/// what `cx.slider` makes of one by itself: 1970-01-02.
#[test]
fn a_range_of_one_day_is_that_day_and_cannot_be_changed() {
    for range in [DAY..=DAY, DAY..=day(-5)] {
        let (mut rt, _, on) = on_host(&[native::DATE], |cx| {
            let on = cx.create_signal(DAY);
            native_date_picker(cx, "Due", on, range, theme());
            on
        });
        let control = value(&rt);
        assert_eq!((control.value, control.min, control.enabled), (20815.0, 20815.0, false));
        change(&mut rt, 20816.0);
        assert_eq!(on.get_untracked(), DAY);
        assert_eq!(value(&rt).value, 20815.0);
    }
}

#[test]
fn a_time_request_counts_minutes() {
    let (mut rt, _, at) = on_host(&[native::TIME], |cx| {
        let at = cx.create_signal(TimeOfDay::new(9, 30));
        native_time_picker(cx, "Alarm", at, theme());
        at
    });
    assert_nothing_drawn(&rt);
    let control = value(&rt);
    assert_eq!((control.value, control.min, control.max, control.step), (570.0, 0.0, 1439.0, 1.0));
    change(&mut rt, 1439.0);
    assert_eq!(at.get_untracked(), TimeOfDay::new(23, 59));
    change(&mut rt, 0.0);
    assert_eq!(at.get_untracked(), TimeOfDay::new(0, 0));
}

#[test]
fn a_stepper_request_shows_its_number_and_keeps_to_its_ends() {
    let (mut rt, engine, guests) = on_host(&[native::STEPPER], |cx| {
        let guests = cx.create_signal(2_u8);
        native_stepper(cx, "Guests", guests, 1, 4, theme());
        guests
    });
    assert_nothing_drawn(&rt);
    let (id, model) = request(&rt);
    assert_eq!(model.label.as_deref(), Some("Guests"));
    let control = value(&rt);
    assert_eq!((control.value, control.min, control.max, control.step), (2.0, 1.0, 4.0, 1.0));
    change(&mut rt, 3.0);
    assert_eq!(guests.get_untracked(), 3);
    assert!(rt.nodes().any(|(_, n)| n.text.as_deref() == Some("3")), "the platform's control shows no number");
    change(&mut rt, 200.0);
    assert_eq!(guests.get_untracked(), 4);
    let frame = engine.frame(id).unwrap();
    assert_eq!((frame.width, frame.height), (104.0, 44.0));
}

/// The rule for every control: the app decides. The host has already moved, so the core has to say
/// so again although the app's value never changed.
#[test]
fn a_refused_change_is_sent_back() {
    let (mut rt, _, guests) = on_host(&[native::STEPPER], |cx| {
        let guests = cx.create_signal(2_u8);
        native_stepper(cx, "Guests", guests, 1, 4, theme());
        cx.use_effect(move || {
            if guests.get() > 2 {
                guests.set(2);
            }
        });
        guests
    });
    let part = request(&rt).1.value.unwrap().1.unwrap();
    rt.dispatch_event(part, EventPayload::Value(3.0));
    let ops = rt.flush_mutations();
    assert_eq!(guests.get_untracked(), 2);
    assert!(ops.iter().any(|op| matches!(op, MutationOp::SetControl { control, .. } if control.value == 2.0)), "{ops:?}");
}

#[test]
fn a_tab_bar_request_reports_taps_and_shows_what_the_app_says() {
    let (mut rt, engine, (tab, taps)) = on_host(&[native::TAB_BAR], |cx| {
        let (tab, taps) = (cx.create_signal(0), cx.create_signal(Vec::new()));
        native_tab_bar(cx, &TABS, theme(), move |i| tab.get() == i, move |i| taps.update(|t| t.push(i)));
        (tab, taps)
    });
    let (id, model) = request(&rt);
    let symbols: Vec<_> = model.items.iter().map(|item| (item.symbol.as_deref().unwrap(), &item.label[..])).collect();
    assert_eq!(symbols, TABS);
    pick(&mut rt, 1);
    pick(&mut rt, 0);
    assert_eq!(taps.get_untracked(), [1, 0], "also for the tab that is showing");
    assert_eq!(selected(&rt), [true, false, false], "a tap alone changes nothing");
    tab.set(2);
    rt.flush_mutations();
    assert_eq!(selected(&rt), [false, false, true]);

    // The bar and the inset below it, in one container.
    let frame = engine.frame(id).unwrap();
    assert_eq!((frame.width, frame.height), (390.0, NATIVE_TAB_BAR_HEIGHT + 34.0));
    assert!(rt.nodes().any(|(_, n)| n.tag.as_deref() == Some(SAFE_BOTTOM_TAG)));
}

/// UIKit wants 62 points for it in a narrow window of an iPad, and drew the icons on their labels in 49.
#[test]
fn a_tab_bar_is_as_high_as_the_platform_draws_it() {
    let says = std::rc::Rc::new(std::cell::Cell::new(Some(62.0)));
    let asked = says.clone();
    native::set_tab_bar_measure(Some(std::rc::Rc::new(move || asked.get())));
    let height = || {
        let (rt, engine, ()) = on_host(&[native::TAB_BAR], |cx| {
            native_tab_bar(cx, &TABS, theme(), |i| i == 0, |_| {});
        });
        engine.frame(request(&rt).0).unwrap().height - 34.0
    };
    assert!(!native::tab_bar_height_changed(), "nothing was built with it");
    assert_eq!(height(), 62.0);
    assert!(!native::tab_bar_height_changed());
    // The window was made wide.
    says.set(Some(44.0));
    assert_eq!(height(), 62.0, "until the host asks again");
    assert!(native::tab_bar_height_changed() && !native::tab_bar_height_changed());
    assert_eq!(height(), 44.0);
    for no_answer in [None, Some(0.0), Some(f32::NAN), Some(400.0)] {
        says.set(no_answer);
        assert!(!native::tab_bar_height_changed() && height() == 44.0, "{no_answer:?}");
    }
    native::set_tab_bar_measure(None);
    assert_eq!(height(), NATIVE_TAB_BAR_HEIGHT);
}

#[test]
fn a_tab_bar_the_platform_has_no_room_for_is_the_dock() {
    for count in [0, 1, 6] {
        let items = vec![("house", "Home"); count];
        let (rt, ..) = on_host(&[native::TAB_BAR], |cx| {
            native_tab_bar(cx, &items, theme(), |_| false, |_| {});
        });
        assert!(requests(&rt).is_empty(), "{count} tabs");
    }
}

#[test]
fn bar_requests_carry_the_title_the_way_back_and_the_actions() {
    let items = || vec![MenuItem::new("Share").icon("square.and.arrow.up"), MenuItem::new("Edit")];
    let (mut rt, engine, log) = on_host(&[native::NAV_BAR], |cx| {
        let log = cx.create_signal(Vec::new());
        NativeAppBar::new("Trip", theme())
            .back("Trips", move || log.update(|l| l.push(99)))
            .actions(items(), move |i| log.update(|l| l.push(i)))
            .mount(cx);
        log
    });
    assert_nothing_drawn(&rt);
    let (id, model) = request(&rt);
    assert_eq!(model.title.as_deref(), Some("Trip"));
    let [back, share, edit] = &model.items[..] else { panic!("{:?}", model.items) };
    assert!(back.back && back.label == "Trips" && !share.back && !edit.back);
    assert_eq!(share.symbol.as_deref(), Some("square.and.arrow.up"));
    for item in [0, 1, 2] {
        pick(&mut rt, item);
    }
    assert_eq!(log.get_untracked(), [99, 0, 1]);
    assert_eq!(engine.frame(id).unwrap().height, 44.0);

    let (mut rt, engine, log) = on_host(&[native::TOOLBAR], |cx| {
        let log = cx.create_signal(Vec::new());
        native_toolbar(cx, &items(), theme(), move |i| log.update(|l| l.push(i)));
        log
    });
    pick(&mut rt, 1);
    pick(&mut rt, 0);
    assert_eq!(log.get_untracked(), [1, 0]);
    assert_eq!(engine.frame(request(&rt).0).unwrap().height, 44.0 + 34.0);
}

// ---- Components with fields of their own ----

fn alert() -> AlertDialog {
    AlertDialog::new("Delete the file?", "It cannot be undone.", theme())
        .confirm_label("Delete")
        .cancel_label("Keep")
        .destructive(true)
}

fn actions(log: Signal<Vec<String>>) -> Vec<SheetAction> {
    let say = move |what: &'static str| move || log.update(|l| l.push(what.to_string()));
    vec![SheetAction::new("Share", say("share")), SheetAction::new("Delete", say("delete")).destructive()]
}

#[test]
fn without_a_host_the_structs_mount_what_they_always_did() {
    assert_drawn(
        |cx| {
            let open = cx.create_signal(true);
            alert().mount_native(cx, open, || {});
        },
        |cx| {
            let open = cx.create_signal(true);
            alert().mount(cx, open, || {});
        },
    );
    assert_drawn(
        |cx| {
            let (open, log) = (cx.create_signal(true), cx.create_signal(Vec::new()));
            native_action_sheet(cx, open, "File", actions(log), "Cancel", theme());
        },
        |cx| {
            let (open, log) = (cx.create_signal(true), cx.create_signal(Vec::new()));
            action_sheet(cx, open, "File", actions(log), theme());
        },
    );
    assert_drawn(
        |cx| {
            let open = cx.create_signal(true);
            BottomSheet::new(theme()).title("Filters").mount_native(cx, open, |cx| {
                cx.text("Body");
            });
        },
        |cx| {
            let open = cx.create_signal(true);
            BottomSheet::new(theme()).title("Filters").mount(cx, open, |cx| {
                cx.text("Body");
            });
        },
    );
    assert_drawn(
        |cx| {
            let query = cx.create_signal(String::new());
            SearchBar::new("Find", theme()).show_cancel(true).mount_native(cx, query, || {});
        },
        |cx| {
            let query = cx.create_signal(String::new());
            SearchBar::new("Find", theme()).show_cancel(true).mount(cx, query, || {});
        },
    );
    assert_drawn(
        |cx| {
            let view = cx.create_signal(0);
            SegmentedControl::new(&["Day", "Week"], theme()).mount_native(cx, "View", view);
        },
        |cx| {
            let view = cx.create_signal(0);
            SegmentedControl::new(&["Day", "Week"], theme()).mount(cx, view);
        },
    );
}

#[test]
fn a_drawn_action_sheet_cancels_in_the_apps_language() {
    let (mut rt, _, open) = on_host(&[], |cx| {
        let (open, log) = (cx.create_signal(true), cx.create_signal(Vec::new()));
        native_action_sheet(cx, open, "Fichier", actions(log), "Annuler", theme());
        open
    });
    tap_named(&mut rt, "Annuler");
    assert!(!open.get_untracked());
}

#[test]
fn an_alert_request_confirms_then_closes_and_cancels_without_confirming() {
    for persistent in [false, true] {
        let (mut rt, engine, (open, log)) = on_host(&[native::ALERT], |cx| {
            let (open, log) = (cx.create_signal(true), cx.create_signal(Vec::new()));
            alert().dismiss_on_backdrop(!persistent).mount_native(cx, open, move || log.update(|l| l.push(open.get_untracked())));
            (open, log)
        });
        assert_nothing_drawn(&rt);
        let (id, model) = request(&rt);
        assert_eq!(engine.frame(id), None);
        assert_eq!(model.flag("persistent"), persistent);
        assert_eq!(model.title.as_deref(), Some("Delete the file?"));
        assert_eq!(model.message.as_deref(), Some("It cannot be undone."));
        let [cancel, confirm] = &model.items[..] else { panic!("{:?}", model.items) };
        assert!(cancel.cancel && !cancel.destructive && cancel.label == "Keep");
        assert!(confirm.destructive && !confirm.cancel && confirm.label == "Delete");

        pick(&mut rt, 0);
        assert!(!open.get_untracked() && log.get_untracked().is_empty());
        open.set(true);
        rt.flush_mutations();
        assert!(request(&rt).1.open.unwrap().0);
        pick(&mut rt, 1);
        assert_eq!(log.get_untracked(), [true], "it was still open when the app was told");
        assert!(!open.get_untracked());
    }
}

#[test]
fn an_action_sheet_request_closes_then_acts() {
    let (mut rt, _, (open, log)) = on_host(&[native::ACTION_SHEET], |cx| {
        let (open, log) = (cx.create_signal(true), cx.create_signal(Vec::new()));
        native_action_sheet(cx, open, "", actions(log), "Annuler", theme());
        (open, log)
    });
    assert_nothing_drawn(&rt);
    let model = request(&rt).1;
    assert_eq!(model.title, None, "an empty title is no title");
    let items: Vec<_> = model.items.iter().map(|i| (&i.label[..], i.destructive, i.cancel)).collect();
    assert_eq!(items, [("Share", false, false), ("Delete", true, false), ("Annuler", false, true)]);
    pick(&mut rt, 1);
    assert_eq!(log.get_untracked(), ["delete"]);
    assert!(!open.get_untracked());
    open.set(true);
    pick(&mut rt, 2);
    assert_eq!(log.get_untracked(), ["delete"]);
    assert!(!open.get_untracked());
}

#[test]
fn a_sheet_request_lays_its_content_out_without_moving_the_page() {
    let (mut rt, mut engine, (open, below)) = on_host(&[native::SHEET], |cx| {
        let open = cx.create_signal(true);
        BottomSheet::new(theme()).title("Filters").detents(vec![0.9, 0.45]).dismiss_on_backdrop(false).mount_native(
            cx,
            open,
            |cx| {
                cx.view(|_| {}).height(200.0);
            },
        );
        (open, cx.view(|_| {}).height(10.0).id())
    });
    let model = request(&rt).1;
    assert_eq!(model.option("detents"), Some("0.45/0.9"));
    assert!(model.flag("persistent"));
    assert_eq!(model.label.as_deref(), Some("Filters"));
    let content = model.content.expect("the content");
    let frame = engine.frame(content).unwrap();
    assert_eq!(frame.width, 390.0);
    assert!(frame.height > 200.0 + 34.0, "the body, the header and the bottom inset: {frame:?}");
    assert_eq!(engine.frame(below).unwrap().y, 0.0);
    // One tag, or the host would also take it for the content of a router's sheet.
    assert!(!rt.nodes().any(|(_, n)| n.tag.as_deref() == Some(SHEET_CONTENT_TAG)));

    // A swipe down.
    rt.dispatch_event(model.open.unwrap().1.unwrap(), EventPayload::Value(0.0));
    settle(&mut rt, &mut engine);
    assert!(!open.get_untracked());
    assert!(rt.get_node(content).unwrap().visibility.hidden);
    open.set(true);
    settle(&mut rt, &mut engine);
    assert!(!rt.get_node(content).unwrap().visibility.hidden);
    tap_named(&mut rt, "Close sheet");
    assert!(!open.get_untracked());

    let (rt, ..) = on_host(&[native::SHEET], |cx| {
        let open = cx.create_signal(false);
        BottomSheet::new(theme()).mount_native(cx, open, |_| {});
    });
    assert_eq!(request(&rt).1.option("detents"), Some("0.65"));
}

#[test]
fn a_search_request_is_the_text_field_itself() {
    let (mut rt, _, (query, cancelled)) = on_host(&[native::SEARCH], |cx| {
        let (query, cancelled) = (cx.create_signal("tea".to_string()), cx.create_signal(false));
        SearchBar::new("Find", theme()).show_cancel(true).cancel_label("Fermer").mount_native(cx, query, move || cancelled.set(true));
        (query, cancelled)
    });
    let [field] = requests(&rt)[..] else { panic!("one field") };
    let node = rt.get_node(field).unwrap();
    assert_eq!((node.kind, node.return_key_type), (WidgetKind::TextInput, Some(ReturnKeyType::Search)));
    assert_eq!((node.placeholder.as_deref(), node.a11y_label.as_deref()), (Some("Find"), Some("Find")));
    assert!(!rt.nodes().any(|(_, n)| n.kind == WidgetKind::Image), "the field has its own magnifier");
    assert!(rt.enter_text(field, "coffee"));
    assert_eq!(query.get_untracked(), "coffee");
    tap_named(&mut rt, "Fermer");
    assert!(query.get_untracked().is_empty() && cancelled.get_untracked());
}

#[test]
fn a_segmented_request_follows_the_signal_both_ways() {
    let (mut rt, engine, view) = on_host(&[native::SEGMENTED], |cx| {
        let view = cx.create_signal(0);
        SegmentedControl::new(&["Day", "Week"], theme()).mount_native(cx, "View", view);
        view
    });
    assert_nothing_drawn(&rt);
    let (id, model) = request(&rt);
    assert_eq!(model.label.as_deref(), Some("View"));
    let frame = engine.frame(id).unwrap();
    assert_eq!((frame.width, frame.height), (390.0, theme().min_hit));
    pick(&mut rt, 1);
    assert_eq!((view.get_untracked(), selected(&rt)), (1, vec![false, true]));
}

/// A page leaves the bottom inset to a bar that has it inside, or the inset would be there twice.
#[test]
fn a_bar_at_the_foot_of_a_page_owns_the_bottom_inset() {
    let bars: [fn(&mut UiContext<'_>); 2] = [
        |cx| {
            native_tab_bar(cx, &TABS, theme(), |_| false, |_| {});
        },
        |cx| {
            native_toolbar(cx, &menu_items(), theme(), |_| {});
        },
    ];
    for bar in bars {
        let (rt, ..) = on_host(&[native::TAB_BAR, native::TOOLBAR], |cx| {
            PageScaffold::new(theme()).mount_with_footer(cx, |_| {}, bar);
        });
        assert_eq!(rt.nodes().filter(|(_, n)| n.tag.as_deref() == Some(SAFE_BOTTOM_TAG)).count(), 1);
    }
}

// ---- The edges of the encoding ----

/// The core cannot tell a text color that was set to its default from one that was not.
#[test]
fn an_accent_that_is_the_default_ink_still_arrives() {
    for accent in [0x1111_11FF, 0x3366_CCFF] {
        let (rt, ..) = on_host(&[native::SELECT], |cx| {
            let size = cx.create_signal(0);
            native_select_picker(cx, "Size", &["S"], size, Theme { accent, ..theme() });
        });
        let tint = request(&rt).1.tint.expect("a tint");
        assert!((tint ^ accent) & !0x0000_0100 == 0, "{tint:08X} for {accent:08X}");
    }
}

#[test]
fn a_symbol_that_would_break_the_tag_is_left_out() {
    let items = [MenuItem::new("Odd").icon("a:destructive").separated()];
    let (rt, ..) = on_host(&[native::TOOLBAR], |cx| {
        native_toolbar(cx, &items, theme(), |_| {});
    });
    let item = &request(&rt).1.items[0];
    assert_eq!((item.symbol.as_deref(), item.destructive, item.separated), (None, false, true));
}

/// The wrapper is the app's to tag; the request is inside.
#[test]
fn tagging_what_comes_back_does_not_erase_the_request() {
    let all = [
        native::MENU, native::SELECT, native::DATE, native::TIME, native::CALENDAR, native::STEPPER, native::TAB_BAR,
        native::NAV_BAR, native::TOOLBAR,
    ];
    let (rt, ..) = on_host(&all, |cx| {
        let anchor = cx.view(|_| {}).id();
        let open = cx.create_signal(false);
        native_dropdown_menu(cx, "Menu", open, anchor, &menu_items(), theme(), |_| {}).tag("mine");
        let size = cx.create_signal(0);
        native_select_picker(cx, "Size", &["S"], size, theme()).tag("mine");
        let on = cx.create_signal(DAY);
        native_date_picker(cx, "Due", on, DAY..=day(3), theme()).tag("mine");
        native_calendar_picker(cx, "Due", on, DAY..=day(3), theme()).tag("mine");
        let at = cx.create_signal(TimeOfDay::new(9, 30));
        native_time_picker(cx, "Alarm", at, theme()).tag("mine");
        let guests = cx.create_signal(2_u8);
        native_stepper(cx, "Guests", guests, 1, 4, theme()).tag("mine");
        native_tab_bar(cx, &TABS, theme(), |_| false, |_| {}).tag("mine");
        NativeAppBar::new("Trip", theme()).mount(cx).tag("mine");
        native_toolbar(cx, &menu_items(), theme(), |_| {}).tag("mine");
    });
    assert_eq!(requests(&rt).len(), all.len());
}

#[test]
fn the_tags_scion_ui_writes_are_the_ones_hosts_declare() {
    assert_eq!(GLASS_DOCK_TAG, native::GLASS);
    assert_eq!(SHEET_CONTENT_TAG, native::SHEET_CONTENT);
    assert_eq!(SCROLL_RESET_TAG, native::SCROLL_RESET);
    assert_eq!(scion_ui::blocks::commerce::PAGED_TAG, native::PAGED);
    assert_eq!(scion_ui::kit::accordion::CLIP_TAG, native::CLIP);
    assert_eq!(scion_ui::virtualize::LIVE_SCROLL_TAG, native::LIVE_SCROLL);
}

/// A screen reader has to hear what a control *is*, not "button". Android reads
/// `A11yRole` straight through to the view's class, so a drawn toggle announced as a
/// button is a toggle TalkBack cannot describe or operate as one.
#[test]
fn a_toggle_a_checkbox_and_a_radio_say_which_they_are() {
    let mut rt = Runtime::with_viewport(Viewport::default());
    let on = rt.create_signal(false);
    let pick = rt.create_signal(0usize);
    let theme = Theme::light();

    rt.build(|cx| {
        scion_ui::components::toggle_switch(cx, "Face ID", on, theme);
        scion_ui::components::checkbox(cx, "Remember me", on, theme);
        scion_ui::controls::radio_group(cx, &["Daily", "Weekly"], pick, theme);
    });

    fn role_of(rt: &Runtime, label: &str) -> Option<A11yRole> {
        rt.nodes().find(|(_, n)| n.a11y_label.as_deref() == Some(label)).map(|(_, n)| n.a11y_role)
    }
    fn checked_of(rt: &Runtime, label: &str) -> Option<bool> {
        rt.nodes().find(|(_, n)| n.a11y_label.as_deref() == Some(label)).and_then(|(_, n)| n.a11y_state.checked)
    }

    assert_eq!(role_of(&rt, "Face ID"), Some(A11yRole::Switch), "a toggle announced itself as something else");
    assert_eq!(role_of(&rt, "Remember me"), Some(A11yRole::Checkbox), "a checkbox announced itself as something else");
    assert_eq!(role_of(&rt, "Daily"), Some(A11yRole::Radio), "a radio option announced itself as something else");
    assert_eq!(role_of(&rt, "Weekly"), Some(A11yRole::Radio), "a radio option announced itself as something else");

    // Saying "switch" without saying on or off leaves the control unreadable in a different way.
    assert_eq!(checked_of(&rt, "Face ID"), Some(false), "a toggle never said whether it was on");
    assert_eq!(checked_of(&rt, "Remember me"), Some(false), "a checkbox never said whether it was ticked");
    rt.enter(|| on.set(true));
    rt.flush_mutations();
    assert_eq!(checked_of(&rt, "Face ID"), Some(true), "a toggle turned on without telling a screen reader");
}

/// Desync 1 of the navigation audit: the user swiped the router's sheet away, UIKit closed it, and the
/// router still had it open, because nothing in the content could be told.
#[test]
fn a_routers_sheet_that_is_swiped_away_is_closed_in_the_router_each_time() {
    let mut rt = Runtime::new();
    let (sheet, closed) = rt.build(|cx| {
        let closed = cx.create_signal(0);
        let sheet = BottomSheet::new(theme())
            .title("Filters")
            .mount_content(cx, move || closed.update(|n| *n += 1), |cx| {
                cx.text("Body");
            })
            .id();
        (sheet, closed)
    });
    rt.flush_mutations();
    for times in 1..=2 {
        let model = native::read(&rt, sheet).expect("the host can read it");
        let (open, report) = model.open.expect("an open part");
        assert!(open);
        rt.dispatch_event(report.unwrap(), EventPayload::Value(0.0));
        rt.flush_mutations();
        assert_eq!(closed.get_untracked(), times);
    }
}

// ---- What else a bar may have ----

/// A badge follows its signal in the platform's bar and in the drawn one, and is read out in both.
#[test]
fn a_badge_follows_its_signal_whoever_draws_the_bar() {
    let bar = |cx: &mut UiContext<'_>| {
        let unread = cx.create_signal(0u32);
        NativeTabs::new(&TABS, theme())
            .badges(move |i| (i == 2 && unread.get() > 0).then(|| unread.get().to_string()))
            .search(1)
            .mount(cx, |i| i == 0, |_| {});
        unread
    };
    let (mut rt, _, unread) = on_host(&[native::TAB_BAR], bar);
    assert_nothing_drawn(&rt);
    let badges = |rt: &Runtime| request(rt).1.items.iter().map(|item| item.badge.clone()).collect::<Vec<_>>();
    assert_eq!(badges(&rt), [None, None, None]);
    unread.set(3);
    rt.flush_mutations();
    assert_eq!(badges(&rt), [None, None, Some("3".to_string())]);
    let model = request(&rt).1;
    assert_eq!(model.items.iter().map(|item| item.search).collect::<Vec<_>>(), [false, true, false]);
    assert_eq!(model.items[1].symbol.as_deref(), Some("magnifyingglass"), "one option does not hide the other");

    let (mut rt, _, unread) = on_host(&[], bar);
    assert!(requests(&rt).is_empty());
    let shown = |rt: &Runtime| {
        let text = |n: &UiNode| n.kind == WidgetKind::Text && !n.visibility.hidden && n.text.as_deref() == Some("3");
        let spoken = |n: &UiNode| n.a11y_label.as_deref() == Some("You") && n.a11y_state.value.as_deref() == Some("3");
        (rt.nodes().any(|(_, n)| text(n)), rt.nodes().any(|(_, n)| spoken(n)))
    };
    assert_eq!(shown(&rt), (false, false));
    unread.set(3);
    rt.flush_mutations();
    assert_eq!(shown(&rt), (true, true));
}

/// The bar lies over the start of the page, so the content begins below it, and scrolls under it to the top
/// edge of the window.
#[test]
fn a_page_under_a_large_title_begins_below_it() {
    let page = |cx: &mut UiContext<'_>| {
        NativeAppBar::new("Trips", theme())
            .subtitle("4 planned")
            .back("Home", || {})
            .actions(vec![MenuItem::new("Add").icon("plus")], |_| {})
            .page(cx, |cx| {
                cx.text("Kyoto");
            });
    };
    let (rt, engine, ()) = on_host(&[native::NAV_BAR], page);
    let (id, model) = request(&rt);
    assert!(model.flag("large"));
    assert_eq!((model.title.as_deref(), model.message.as_deref()), (Some("Trips"), Some("4 planned")));
    assert_eq!(model.items.iter().map(|item| item.back).collect::<Vec<_>>(), [true, false]);
    let bar = engine.frame(id).unwrap();
    assert_eq!((bar.x, bar.y, bar.width), (0.0, 0.0, 390.0), "it has the status bar in it");
    let scroller = rt.nodes().find(|(_, n)| n.kind == WidgetKind::ScrollView).map(|(id, _)| id).unwrap();
    assert_eq!(engine.frame(scroller).unwrap().y, 0.0);
    let kyoto = rt.nodes().find(|(_, n)| n.text.as_deref() == Some("Kyoto")).map(|(id, _)| id).unwrap();
    let first = engine.frame(kyoto).unwrap().y;
    assert!(first >= bar.height && first < bar.height + 24.0, "{first} under a bar of {}", bar.height);

    // Drawn, everything is there too.
    let (mut rt, ..) = on_host(&[], page);
    assert!(requests(&rt).is_empty());
    for text in ["Trips", "4 planned", "Kyoto"] {
        assert!(rt.nodes().any(|(_, n)| n.text.as_deref() == Some(text)), "{text}");
    }
    tap_named(&mut rt, "Home");
    tap_named(&mut rt, "Add");
}

/// A small title takes the height of a bar and no more, and stands below the status bar.
#[test]
fn a_page_under_a_small_title_begins_below_it() {
    let page = |cx: &mut UiContext<'_>| {
        NativeAppBar::new("New trip", theme()).inline().back("Trips", || {}).page(cx, |cx| {
            cx.text("Where to?");
        });
    };
    let (rt, engine, ()) = on_host(&[native::NAV_BAR], page);
    let (id, model) = request(&rt);
    assert!(!model.flag("large"));
    let bar = engine.frame(id).unwrap();
    let clear = rt.viewport().safe_insets.top;
    assert_eq!((bar.x, bar.y, bar.width, bar.height), (0.0, clear, 390.0, 44.0));
    let text = rt.nodes().find(|(_, n)| n.text.as_deref() == Some("Where to?")).map(|(id, _)| id).unwrap();
    let first = engine.frame(text).unwrap();
    assert!(first.y >= clear + 44.0 && first.y < clear + 68.0, "{}", first.y);
    assert_eq!(first.x, Fit::of(rt.viewport()).margin(), "its margin is that of every other page");

    let (mut rt, ..) = on_host(&[], page);
    assert!(requests(&rt).is_empty());
    tap_named(&mut rt, "Trips");
}

/// The page ends in its scroll view, although the bar is its last child: the last row can be scrolled clear of
/// a tab bar over it.
#[test]
fn a_page_under_a_large_title_leaves_room_for_the_tab_bar() {
    let height = |bar: bool, inline: bool| {
        let (rt, ..) = on_host(&[native::NAV_BAR, native::TAB_BAR], |cx| {
            cx.zstack(|cx| {
                cx.vstack(|cx| {
                    let title = NativeAppBar::new("Trips", theme());
                    let title = if inline { title.inline() } else { title };
                    title.page(cx, |cx| {
                        cx.view(|_| {}).height(900.0);
                    });
                })
                .tag("scion:under-bar=49")
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0));
                native_tab_bar(cx, &TABS, theme(), |i| i == 0, |_| {}).hidden(!bar);
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        });
        let scroller = rt.nodes().find(|(_, n)| n.kind == WidgetKind::ScrollView).unwrap().1;
        scroller.content_size.unwrap().height
    };
    for inline in [false, true] {
        assert_eq!(height(true, inline) - height(false, inline), 49.0, "the inset is there either way, inline: {inline}");
    }
}

#[test]
fn an_action_sheet_names_what_it_was_opened_from() {
    let (rt, _, anchor) = on_host(&[native::ACTION_SHEET], |cx| {
        let open = cx.create_signal(true);
        let anchor = cx.view(|_| {}).height(44.0).id();
        native_action_sheet_from(cx, open, anchor, "Share", vec![SheetAction::new("Link", || {})], "Cancel", theme());
        anchor
    });
    let model = request(&rt).1;
    assert_eq!(model.option("anchor"), Some(scion_core::node_id_to_u64(anchor).to_string().as_str()));
    assert_eq!(model.items.iter().map(|item| item.cancel).collect::<Vec<_>>(), [false, true]);
}
