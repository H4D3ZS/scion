//! The system ends an app in the background without a word. Here it does so after each step of an afternoon with the
//! ledger, and every time the next process has to show what this one showed: the screen, what is typed in it, what is
//! chosen, the sheet that is open. Each step is taken in the app that was brought back after the one before.

mod common;

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use common::{Harness, Scratch, viewport};
use scion_finance::data::Day;
use scion_finance::routes::Route;
use scion_finance::store::Store;
use scion_finance::ui::App;
use scion_finance::{mount, set_today, unlock};
use scion_ui::prelude::*;

const TODAY: Day = Day::new(2026, 12, 12);

/// Whether the app is locked is one answer for the whole process, so these tests take turns.
fn alone() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A process: the ledger is in `root`, and the system has `left`, if there was one before.
fn launch(root: &Path, left: Option<&[u8]>) -> (Harness, App) {
    set_today(TODAY);
    let vp = viewport(375.0, false);
    let canvas = scion_finance::ui::theme_for(false).surface;
    let mut app = None;
    let h = Harness::mount(vp, canvas, |rt| {
        if let Some(left) = left {
            rt.restore_state(&StateSnapshot::from_bytes(left).expect("what was saved"));
        }
        app = Some(rt.build(|cx| {
            let store = Store::at(cx, TODAY, root);
            mount(cx, store)
        }));
    });
    (h, app.expect("the app"))
}

/// Whether `id` is a passing message. One that is gone when the app comes back is not missed.
fn passes(h: &Harness, id: NodeId) -> bool {
    std::iter::successors(h.rt.get_node(id), |n| h.rt.get_node(n.parent?)).any(|n| n.tag.as_deref() == Some("toast-host"))
}

/// Everything there is to see and hear, in no order. What is kept from a reader is a picture, or a figure on its way out.
fn shown(h: &Harness) -> Vec<String> {
    let mut all: Vec<String> = h
        .rt
        .nodes()
        .filter(|(id, _)| !h.hidden(*id) && !h.rt.is_a11y_hidden(*id) && !passes(h, *id))
        .filter(|(_, n)| n.text.is_some() || n.control.is_some() || n.a11y_state != A11yState::default())
        .map(|(_, n)| format!("{:?} {:?} {:?} {:?}", n.text, n.a11y_label, n.a11y_state, n.control.map(|c| c.value)))
        .collect();
    all.sort();
    all
}

/// Presses the visible control that says `name`, in its text, in its only child's or in its name for a reader.
fn press(h: &mut Harness, name: &str) {
    let says = |id: NodeId| h.rt.get_node(id).is_some_and(|n| n.text.as_deref() == Some(name));
    let found = h
        .rt
        .nodes()
        .filter(|(id, n)| n.event_handlers.contains_key(&EventKind::Tap) && !h.hidden(*id))
        .find(|(id, n)| says(*id) || n.a11y_label.as_deref() == Some(name) || n.children.iter().any(|child| says(*child)))
        .map(|(id, _)| id);
    let id = found.unwrap_or_else(|| panic!("nothing says {name:?}: {:?}", h.texts()));
    assert!(h.rt.tap(id), "{name:?} takes no tap");
    h.relayout();
}

/// Whether 8642 is a value in `left`, and not four digits of the name of one.
fn has_passcode(left: &[u8]) -> bool {
    String::from_utf8_lossy(left).contains("4:8642")
}

fn go(h: &mut Harness, app: App, route: Route) {
    h.rt.enter(|| app.router.push(route));
    h.relayout();
}

/// Passing messages go, and motions end.
fn settle(h: &mut Harness) {
    for _ in 0..40 {
        h.rt.advance_clock(250);
        h.relayout();
    }
}

type Step = (&'static str, fn(&mut Harness, App));

const AFTERNOON: &[Step] = &[
    ("the overview", |_, _| {}),
    ("the second tab", |h, app| {
        h.rt.enter(|| app.router.switch_tab(1));
        h.relayout();
    }),
    ("the filter form", |h, app| go(h, app, Route::Filters)),
    ("a text to filter by", |h, _| assert!(h.enter("Merchant or note", "a"))),
    ("a category", |h, _| press(h, "Dining")),
    ("an amount", |h, _| assert!(h.enter("At least", "5"))),
    ("a period", |h, _| press(h, "6 months")),
    ("the filtered list", |h, _| press(h, "Apply")),
    ("an empty form", |h, app| go(h, app, Route::TransactionForm(None))),
    ("a merchant", |h, _| assert!(h.enter("Merchant", "Blue Bottle"))),
    ("a wrong amount, and what is wrong with it", |h, _| {
        assert!(h.enter("Amount", "abc") && h.leave("Amount"));
        assert!(h.shows("Digits only"));
    }),
    ("an amount that is right", |h, _| assert!(h.enter("Amount", "6.50"))),
    ("income, not an expense", |h, _| press(h, "Income")),
    ("another category", |h, _| press(h, "Travel")),
    ("the list of accounts, open", |h, _| press(h, "Account")),
    ("a switch", |h, _| press(h, "Repeats")),
    ("a note", |h, _| assert!(h.enter("Note", "with Grace\nafter work"))),
    ("the saved transaction, in the list", |h, _| press(h, "Save")),
    ("a goal", |h, app| go(h, app, Route::Goal(1))),
    ("its sheet", |h, _| press(h, "Add to this goal")),
    ("an amount in the sheet", |h, _| assert!(h.enter("Amount", "250"))),
    ("the goal after it was paid in", |h, _| press(h, "Pay in")),
    ("a transaction and the sheet to move it", |h, app| {
        go(h, app, Route::Transaction(1));
        press(h, "Category, Income, change");
    }),
    ("the search, with something in it", |h, app| {
        go(h, app, Route::Search);
        assert!(h.enter("Merchants, accounts, goals", "rent"));
    }),
];

#[test]
fn ended_after_every_step_the_app_comes_back_as_it_was() {
    let _turn = alone();
    let root = Scratch::new("restoration");
    {
        let mut rt = Runtime::new();
        let store = rt.build(|cx| Store::at(cx, TODAY, &*root));
        store.update_profile(|p| p.onboarded = true);
    }
    let (mut h, mut app) = launch(&root, None);
    for (name, step) in AFTERNOON {
        step(&mut h, app);
        settle(&mut h);
        let (before, route) = (shown(&h), h.rt.enter(|| app.router.current()));
        let left = h.rt.snapshot_state(|_| None).to_bytes();
        drop(h);

        (h, app) = launch(&root, Some(&left));
        settle(&mut h);
        assert_eq!(h.rt.enter(|| app.router.current()), route, "{name}: another screen");
        let after = shown(&h);
        let missing: Vec<_> = before.iter().filter(|line| !after.contains(line)).collect();
        let new: Vec<_> = after.iter().filter(|line| !before.contains(line)).collect();
        assert!(missing.is_empty() && new.is_empty(), "{name}:\n  gone: {missing:#?}\n  new: {new:#?}");
    }
    assert!(AFTERNOON.len() >= 20, "twenty points were asked for");
    // Every screen under it is there as well, back to the overview of the tab.
    let depth = h.rt.enter(|| app.router.depth());
    assert_eq!(depth, 4, "the list, the goal, the transaction and the search");
}

/// The passcode is asked for again, what is behind it waits, and no digit was written down.
#[test]
fn behind_the_lock_a_half_filled_form_waits() {
    let _turn = alone();
    let root = Scratch::new("restoration-lock");
    {
        let mut rt = Runtime::new();
        let store = rt.build(|cx| Store::at(cx, TODAY, &*root));
        store.update_profile(|p| {
            p.onboarded = true;
            p.lock = true;
        });
    }
    let (mut h, app) = launch(&root, None);
    assert_eq!(h.rt.enter(|| app.router.current()), Route::Lock);
    unlock();
    h.rt.enter(|| app.router.refresh_gate());
    h.relayout();
    go(&mut h, app, Route::TransactionForm(None));
    assert!(h.enter("Merchant", "Blue Bottle"));
    go(&mut h, app, Route::PinManagement);
    let field = h.rt.nodes().find(|(id, n)| n.tag.as_deref() == Some("otp-field") && !h.hidden(*id)).map(|(id, _)| id);
    assert!(h.rt.enter_text(field.expect("a field for the digits"), "8642"));
    h.relayout();
    let left = h.rt.snapshot_state(|_| None).to_bytes();
    drop(h);
    assert!(!has_passcode(&left), "the passcode is on the disk");

    // Ended twice: the second time before anybody unlocked it.
    let (h, app) = launch(&root, Some(&left));
    assert_eq!(h.rt.enter(|| app.router.current()), Route::Lock);
    assert!(!h.texts().iter().any(|text| text == "Blue Bottle"), "it is on the screen of a locked app");
    let left = h.rt.snapshot_state(|_| None).to_bytes();
    drop(h);
    let (mut h, app) = launch(&root, Some(&left));
    unlock();
    h.rt.enter(|| {
        app.router.refresh_gate();
        app.router.pop();
    });
    h.relayout();
    assert_eq!(h.rt.enter(|| app.router.current()), Route::TransactionForm(None));
    assert!(h.texts().iter().any(|text| text == "Blue Bottle"), "{:?}", h.texts());
}

/// The first launch: who somebody is, typed over the gate.
#[test]
fn a_half_filled_sign_up_comes_back() {
    let _turn = alone();
    let root = Scratch::new("restoration-sign-up");
    let (mut h, app) = launch(&root, None);
    go(&mut h, app, Route::ProfileSetup);
    assert!(h.enter("Name", "Grace") && h.enter("Email, if you like", "grace@"));
    let left = h.rt.snapshot_state(|_| None).to_bytes();
    drop(h);
    let (h, app) = launch(&root, Some(&left));
    assert_eq!(h.rt.enter(|| app.router.current()), Route::ProfileSetup);
    for typed in ["Grace", "grace@"] {
        assert!(h.texts().iter().any(|text| text == typed), "{typed}: {:?}", h.texts());
    }
}

/// The first launch of somebody who has been through the sign-up.
fn signed_up(root: &Path) -> (Harness, App) {
    let mut rt = Runtime::new();
    rt.build(|cx| Store::at(cx, TODAY, root)).update_profile(|p| p.onboarded = true);
    drop(rt);
    launch(root, None)
}

/// [`launch`] on another day.
fn launch_on(day: Day, root: &Path, left: &[u8]) -> Harness {
    set_today(day);
    let canvas = scion_finance::ui::theme_for(false).surface;
    let h = Harness::mount(viewport(375.0, false), canvas, |rt| {
        rt.restore_state(&StateSnapshot::from_bytes(left).expect("what was saved"));
        rt.build(|cx| {
            let store = Store::at(cx, day, root);
            mount(cx, store);
        });
    });
    set_today(TODAY);
    h
}

#[test]
fn a_form_begun_before_midnight_is_the_same_form_after_it() {
    let _turn = alone();
    let root = Scratch::new("restoration-midnight");
    let (mut h, app) = signed_up(&root);
    go(&mut h, app, Route::TransactionForm(None));
    assert!(h.enter("Merchant", "Blue Bottle") && h.enter("Amount", "6.50"));
    let left = h.rt.snapshot_state(|_| None).to_bytes();
    let next_day = Day::new(TODAY.year, TODAY.month, TODAY.day + 1);
    let shows = |h: &Harness, text: &str| h.texts().iter().any(|shown| shown == text);

    let after = launch_on(next_day, &root, &left);
    assert!(shows(&after, "Blue Bottle") && shows(&after, "6.50"), "{:?}", after.texts());
    drop(after);

    press(&mut h, "Date");
    let label = CalendarDate { year: 2026, month: 12, day: 1 }.display();
    press(&mut h, &label);
    let left = h.rt.snapshot_state(|_| None).to_bytes();
    let after = launch_on(next_day, &root, &left);
    assert!(shows(&after, &label) && shows(&after, "Blue Bottle"), "{:?}", after.texts());
}

/// The same with the app running: nobody touches the phone, and the screen is built again by itself.
#[test]
fn a_form_that_is_open_at_midnight_keeps_what_is_typed() {
    let _turn = alone();
    let root = Scratch::new("restoration-open-at-midnight");
    let next_day = Day::new(TODAY.year, TODAY.month, TODAY.day + 1);
    for is_chosen in [false, true] {
        let (mut h, app) = signed_up(&root);
        go(&mut h, app, Route::TransactionForm(None));
        assert!(h.enter("Merchant", "Blue Bottle") && h.enter("Amount", "6.50"));
        let label = CalendarDate { year: 2026, month: 12, day: 1 }.display();
        if is_chosen {
            press(&mut h, "Date");
            press(&mut h, &label);
        }
        set_today(next_day);
        assert!(h.rt.needs_restyle());
        let (vp, canvas) = (h.rt.viewport(), scion_finance::ui::theme_for(false).surface);
        let h = Harness::mount(vp, canvas, |rt| {
            *rt = h.rt.successor();
            rt.build(|cx| {
                let store = Store::at(cx, next_day, &*root);
                mount(cx, store);
            });
        });
        set_today(TODAY);
        let texts = h.texts();
        for typed in ["Blue Bottle", "6.50"].into_iter().chain(is_chosen.then_some(label.as_str())) {
            assert!(texts.iter().any(|text| text == typed), "{typed}, chosen {is_chosen}: {texts:?}");
        }
    }
}

/// The owner changes the region with a payment half written. The amount is the same one, as it is written there.
#[test]
fn an_amount_that_is_typed_is_the_same_amount_in_another_region() {
    use scion::scion_core::region::{Region, set_region};
    let _turn = alone();
    let root = Scratch::new("restoration-region");
    for (typed, there) in [("6.50", "6,50"), ("1,800", "1.800"), ("1,234.50", "1.234,50")] {
        let (mut h, app) = signed_up(&root);
        go(&mut h, app, Route::TransactionForm(None));
        assert!(h.enter("Merchant", "Blue Bottle") && h.enter("Amount", typed));
        let amount = scion_finance::format::read_money(typed);
        set_region(Region { decimal: ',', grouping: Some('.'), ..Region::default() });
        assert!(h.rt.needs_restyle());
        let (vp, canvas) = (h.rt.viewport(), scion_finance::ui::theme_for(false).surface);
        let h = Harness::mount(vp, canvas, |rt| {
            *rt = h.rt.successor();
            rt.build(|cx| {
                let store = Store::at(cx, TODAY, &*root);
                mount(cx, store);
            });
        });
        let (texts, read) = (h.texts(), scion_finance::format::read_money(there));
        set_region(Region::default());
        for text in ["Blue Bottle", there] {
            assert!(texts.iter().any(|shown| shown == text), "{typed}: {text} is not there: {texts:?}");
        }
        assert!(amount.is_some() && amount == read, "{typed} was {amount:?} and is {read:?}");
    }
}

#[test]
fn a_new_passcode_in_another_tab_stays_secret_when_the_phone_goes_dark() {
    let _turn = alone();
    let root = Scratch::new("restoration-dark");
    let (mut h, app) = signed_up(&root);
    h.rt.enter(|| {
        app.router.switch_tab(1);
        app.router.push(Route::PinManagement);
    });
    h.relayout();
    let is_code = |h: &Harness, id: NodeId| h.rt.get_node(id).is_some_and(|n| n.tag.as_deref() == Some("otp-field"));
    let field = |h: &Harness| h.rt.nodes().map(|(id, _)| id).find(|id| is_code(h, *id) && !h.hidden(*id));
    if field(&h).is_none() {
        press(&mut h, "Require a passcode");
    }
    let field = field(&h).expect("a field for the digits");
    assert!(h.rt.enter_text(field, "8642"));
    h.rt.enter(|| app.router.switch_tab(0));
    h.relayout();
    let has = |rt: &Runtime| has_passcode(&rt.snapshot_state(|_| None).to_bytes());
    assert!(!has(&h.rt), "in light");
    h.rt.set_viewport(viewport(375.0, true));
    let mut dark = h.rt.successor();
    dark.build(|cx| {
        let store = Store::at(cx, TODAY, &*root);
        mount(cx, store);
    });
    dark.flush_mutations();
    assert!(!has(&dark), "in dark, with the tab not opened again");
}

/// The app that is there, built again because the phone went dark or light.
fn switched(h: Harness, root: &Path) -> (Harness, App) {
    let height = h.rt.viewport().height;
    switched_in(h, root, height)
}

/// The same in a window that has another height by then.
fn switched_in(h: Harness, root: &Path, height: f32) -> (Harness, App) {
    let mut before = h.rt;
    let vp = Viewport { dark_mode: !before.viewport().dark_mode, height, ..before.viewport() };
    before.set_viewport(vp);
    assert!(before.needs_restyle());
    let mut app = None;
    let h = Harness::mount(vp, scion_finance::ui::theme_for(vp.dark_mode).surface, |rt| {
        *rt = before.successor();
        app = Some(rt.build(|cx| {
            let store = Store::at(cx, TODAY, root);
            mount(cx, store)
        }));
    });
    (h, app.expect("the app"))
}

/// The sun sets after each step. No screen empties itself for that, and the test names every one that does.
#[test]
fn a_switch_to_dark_after_every_step_costs_nothing() {
    let _turn = alone();
    let root = Scratch::new("restoration-every-dark");
    {
        let mut rt = Runtime::new();
        let store = rt.build(|cx| Store::at(cx, TODAY, &*root));
        store.update_profile(|p| p.onboarded = true);
    }
    let (mut h, mut app) = launch(&root, None);
    let mut emptied = Vec::new();
    for (name, step) in AFTERNOON {
        step(&mut h, app);
        settle(&mut h);
        let (before, route) = (shown(&h), h.rt.enter(|| app.router.current()));
        (h, app) = switched(h, &root);
        settle(&mut h);
        assert_eq!(h.rt.enter(|| app.router.current()), route, "{name}: another screen");
        let after = shown(&h);
        let gone: Vec<_> = before.iter().filter(|line| !after.contains(line)).collect();
        let new: Vec<_> = after.iter().filter(|line| !before.contains(line)).collect();
        if !gone.is_empty() || !new.is_empty() {
            emptied.push(format!("{route:?}, {name}:\n  gone: {gone:#?}\n  new: {new:#?}"));
        }
    }
    assert!(emptied.is_empty(), "{} of {} steps:\n{}", emptied.len(), AFTERNOON.len(), emptied.join("\n"));
}

/// What stands in the fields that are on the screen.
fn typed(h: &Harness) -> Vec<String> {
    let fields = h.rt.nodes().filter(|(id, node)| node.kind == WidgetKind::TextInput && !h.hidden(*id));
    fields.filter_map(|(_, node)| node.text.clone().filter(|text| !text.is_empty())).collect()
}

/// The sun sets after each step, and the window has another height each time. A list has other rows on the screen then, so only what
/// somebody typed is compared.
#[test]
fn a_switch_to_dark_in_another_window_costs_nothing_that_was_typed() {
    let _turn = alone();
    let root = Scratch::new("restoration-every-window");
    {
        let mut rt = Runtime::new();
        let store = rt.build(|cx| Store::at(cx, TODAY, &*root));
        store.update_profile(|p| p.onboarded = true);
    }
    let (mut h, mut app) = launch(&root, None);
    let mut emptied = Vec::new();
    for (name, step) in AFTERNOON {
        step(&mut h, app);
        settle(&mut h);
        let (before, route) = (typed(&h), h.rt.enter(|| app.router.current()));
        let height = if h.rt.viewport().height > 750.0 { 620.0 } else { 812.0 };
        (h, app) = switched_in(h, &root, height);
        settle(&mut h);
        assert_eq!(h.rt.enter(|| app.router.current()), route, "{name}: another screen");
        let after = typed(&h);
        let gone: Vec<_> = before.iter().filter(|line| !after.contains(line)).collect();
        if !gone.is_empty() {
            emptied.push(format!("{route:?}, {name}:\n  gone: {gone:#?}"));
        }
    }
    assert!(emptied.is_empty(), "{} of {} steps:\n{}", emptied.len(), AFTERNOON.len(), emptied.join("\n"));
}

const LOST: &str = "What you had typed here could not be kept.";

/// More than the system keeps of an app is left out, and the page it was typed on is the one that says so.
#[test]
fn a_form_that_could_not_be_kept_says_so() {
    let _turn = alone();
    let root = Scratch::new("restoration-too-much");
    let (mut h, app) = signed_up(&root);
    go(&mut h, app, Route::TransactionForm(None));
    assert!(h.enter("Merchant", "Blue Bottle") && h.enter("Note", &"x".repeat(210_000)));
    assert!(!h.shows(LOST), "nothing is lost yet");
    let left = h.rt.snapshot_state(|_| None).to_bytes();
    drop(h);
    let (h, app) = launch(&root, Some(&left));
    assert_eq!(app.router.current(), Route::TransactionForm(None), "the place is kept");
    assert!(!h.shows("Blue Bottle") && h.shows(LOST), "{:?}", h.texts());
    let problems = h.audit("a form that says what was lost");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// A form about a payment that is another one by now starts afresh whole, also when it was the note that was being typed and not the
/// name that has changed: the note may have been about that name. Either way the form says that something was lost.
#[test]
fn a_form_about_something_that_has_changed_since_says_what_was_lost_and_only_then() {
    let _turn = alone();
    for (field, typed) in [("Note", "half a no"), ("Merchant", "Half a na")] {
        let root = Scratch::new("restoration-changed");
        let (mut h, app) = signed_up(&root);
        let id = app.store.with(|l| l.transactions[0].id);
        go(&mut h, app, Route::TransactionForm(Some(id)));
        assert!(h.enter(field, typed));
        let left = h.rt.snapshot_state(|_| None).to_bytes();
        drop(h);
        let (h, app) = launch(&root, Some(&left));
        assert!(h.shows(typed) && !h.shows(LOST), "nothing was lost: {:?}", h.texts());
        // Something else writes another name on it while the app does not run.
        let held = app.store.transaction(id).expect("it is there");
        app.store.edit_transaction(scion_finance::data::Transaction { merchant: "Somebody else".into(), ..held });
        drop(h);
        let (h, _) = launch(&root, Some(&left));
        assert!(h.shows("Somebody else"), "{:?}", h.texts());
        assert!(!h.shows(typed) && h.shows(LOST), "{field}: {:?}", h.texts());
    }
}

/// The line stands where nothing was lost on no page that can be opened.
#[test]
fn a_restart_that_lost_nothing_says_nothing() {
    let _turn = alone();
    let root = Scratch::new("restoration-nothing-lost");
    for route in [Route::TransactionForm(None), Route::AccountForm(Some(1)), Route::BudgetForm(None), Route::Filters, Route::Goals] {
        let (mut h, app) = signed_up(&root);
        go(&mut h, app, route);
        let left = h.rt.snapshot_state(|_| None).to_bytes();
        drop(h);
        let (h, app) = launch(&root, Some(&left));
        assert_eq!(app.router.current(), route);
        assert!(!h.shows(LOST), "{route:?}: {:?}", h.texts());
    }
}

/// A sheet over a page is no page of its own. It asks inside of itself, and says it when it is opened again.
#[test]
fn a_sheet_that_could_not_be_kept_says_so_when_it_is_opened_again() {
    let _turn = alone();
    for (typed, is_lost) in [("A canoe".to_string(), false), ("x".repeat(210_000), true)] {
        let root = Scratch::new("restoration-sheet");
        let (mut h, app) = signed_up(&root);
        go(&mut h, app, Route::Goals);
        assert!(!h.shows(LOST), "nobody opened it yet");
        assert!(h.tap("New goal", A11yRole::Button) && h.enter("What for", &typed), "{:?}", h.texts());
        let left = h.rt.snapshot_state(|_| None).to_bytes();
        drop(h);
        let (mut h, app) = launch(&root, Some(&left));
        assert_eq!(app.router.current(), Route::Goals);
        if is_lost {
            assert!(!h.shows(LOST), "the page under it lost nothing that somebody typed: {:?}", h.texts());
            assert!(h.tap("New goal", A11yRole::Button), "the sheet is closed again");
        }
        assert_eq!((h.shows(&typed), h.shows(LOST)), (!is_lost, is_lost), "{} characters", typed.len());
        // It goes with the first thing that is written, and is not there for the next goal.
        assert!(h.enter("What for", "A tent") && !h.shows(LOST), "{:?}", h.texts());
        assert!(h.enter("How much", "90") && h.tap_text("Start saving"));
        h.rt.enter(|| app.router.pop());
        h.relayout();
        assert!(h.tap("New goal", A11yRole::Button) && !h.shows(LOST), "a new goal lost nothing: {:?}", h.texts());
    }
}
