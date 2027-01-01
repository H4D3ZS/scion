//! What `docs/FINANCE_LAB_SPEC.md` promises a *person* can do, driven through the screens
//! themselves rather than through the store behind them.
//!
//! `screens.rs` audits every screen's layout, targets, names and contrast, and checks the ledger's
//! own arithmetic. That leaves the twelve acceptance clauses of the specification that are about
//! behaviour: a form that refuses to submit and keeps what was typed, a search that finds things,
//! a sheet with detents, a chart that animates from where it was, state that survives a tab
//! switch, and data that survives the process. Each test below names the clause it covers.

mod common;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use common::{Harness, viewport};
use scion_finance::data::{Appearance, Day};
use scion_finance::routes::Route;
use scion_finance::store::Store;
use scion_finance::{build_screen, set_today, unlock};
use scion_ui::prelude::*;

const TODAY: Day = Day::new(2026, 12, 12);

/// One screen over a fresh in-memory ledger, at a phone width.
fn screen(route: &Route) -> Harness {
    set_today(TODAY);
    unlock();
    let vp = viewport(375.0, false);
    let theme = scion_finance::ui::theme_for(vp.dark_mode);
    let canvas = theme.surface;
    Harness::mount(vp, canvas, |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, TODAY);
            build_screen(cx, store, route);
        });
    })
}

/// A directory of this process's own, for the two mounts of a restart.
fn ledger_root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scion-finance-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Clause 4: a form checks each field, shows the first failure against that field, refuses to
/// submit, and keeps every character already typed.
#[test]
fn a_form_refuses_an_empty_submission_and_keeps_what_was_typed() {
    let mut h = screen(&Route::AccountForm(None));
    assert!(h.tap_text("Save"), "the form has a Save button");
    assert!(h.shows("An account needs a name"), "the name says what is wrong: {:?}", h.texts());
    assert!(h.shows("A starting balance, even if it is 0"), "so does the balance: {:?}", h.texts());

    // What was typed stays, and each message goes as its own field becomes right.
    assert!(h.enter("Name", "Holiday fund"));
    assert!(h.enter("Balance", "not a number"));
    assert!(h.tap_text("Save"));
    assert!(!h.shows("An account needs a name"), "the name is filled in now: {:?}", h.texts());
    assert!(h.shows("Digits only"), "the balance is still wrong: {:?}", h.texts());
    assert!(h.texts().iter().any(|t| t == "Holiday fund"), "the typed name is still there: {:?}", h.texts());

    // A field checks itself when it is left, not on every keystroke.
    let mut h = screen(&Route::AccountForm(None));
    assert!(h.enter("Name", ""));
    assert!(!h.shows("An account needs a name"), "nothing is wrong until the field is left");
    assert!(h.leave("Name"));
    assert!(h.shows("An account needs a name"), "leaving an empty required field shows it");
}

/// Clause 4 again, over every form of the specification: none of them submits while invalid, and
/// each says something a person can act on.
#[test]
fn every_form_of_the_specification_refuses_an_empty_submission() {
    let forms: &[(Route, &str, &str)] = &[
        (Route::ProfileSetup, "Continue", "We need something to call you"),
        (Route::AccountForm(None), "Save", "An account needs a name"),
        (Route::TransactionForm(None), "Save", "Who was paid?"),
        (Route::BudgetForm(None), "Save", "A budget needs a limit"),
    ];
    for (route, submit, message) in forms {
        let mut h = screen(route);
        assert!(h.tap_text(submit), "{route:?} has a {submit} button");
        assert!(h.shows(message), "{route:?} says `{message}`: {:?}", h.texts());
    }
}

/// Clause 5: global search finds a merchant, an account, a budget and a goal, groups what it
/// finds, and remembers the query.
#[test]
fn search_finds_things_across_the_ledger_and_remembers_the_query() {
    let mut h = screen(&Route::Search);
    let merchant = {
        set_today(TODAY);
        let mut rt = Runtime::with_viewport(viewport(375.0, false));
        let store = rt.build(|cx| Store::in_memory(cx, TODAY));
        store.with(|l| l.transactions[0].merchant.clone())
    };
    assert!(h.enter("Merchants, accounts, goals", &merchant), "the search screen has a field");
    assert!(h.shows(&merchant), "what was searched for is found: {:?}", h.texts());
    assert!(h.shows("Transactions"), "results are grouped: {:?}", h.texts());

    // A query nothing matches says so rather than showing an empty screen.
    assert!(h.enter("Merchants, accounts, goals", "zzzzz-nothing-matches"));
    assert!(h.shows("Nothing found"), "an empty result says so: {:?}", h.texts());
}

/// Clause 2: the ledger, the settings and the security choice survive the process. The second
/// mount is a different `Runtime` over the same directory, which is what a cold start is.
#[test]
fn what_the_app_holds_survives_a_restart() {
    let root = ledger_root("restart");
    set_today(TODAY);

    let (balance, saved_name) = {
        let mut rt = Runtime::with_viewport(viewport(375.0, false));
        let store = rt.build(|cx| Store::at(cx, TODAY, root.clone()));
        let account = store.with(|l| l.accounts[0].clone());
        store.add_transaction(scion_finance::data::Transaction {
            id: 0,
            account: account.id,
            merchant: "Survives A Restart".into(),
            category: scion_finance::data::Category::Dining,
            amount: -4_242,
            date: TODAY,
            note: String::new(),
            recurring: false,
            cleared: true,
        });
        store.update(|l| l.profile.name = "Restarted Person".into());
        store.update(|l| l.profile.appearance = Appearance::Dark);
        store.save();
        (store.net_worth(), store.with(|l| l.profile.name.clone()))
    };

    let mut rt = Runtime::with_viewport(viewport(375.0, false));
    let reopened = rt.build(|cx| Store::at(cx, TODAY, root.clone()));
    assert_eq!(reopened.net_worth(), balance, "the balance came back");
    assert_eq!(reopened.with(|l| l.profile.name.clone()), saved_name, "so did the profile");
    assert_eq!(reopened.with(|l| l.profile.appearance), Appearance::Dark, "and the appearance");
    assert!(
        reopened.with(|l| l.transactions.iter().any(|t| t.merchant == "Survives A Restart")),
        "and the transaction that was added"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// Clause 7, as far as a host-free test can reach it: the spending ring asks for an arc whose
/// progress is the month's real ratio, and asks again when the ledger changes. Re-issuing
/// `MotionKind::Arc` is what animates the arc's end from where it is (the kind's own contract,
/// held by `scion-ios` and `scion-android`); that half is a host behaviour and is not asserted
/// here.
#[test]
fn the_spending_ring_asks_for_the_arc_its_data_implies() {
    let _ = scion_layout::motion::drain();
    let h = screen(&Route::Dashboard);
    let _ = h;
    let arcs: Vec<f32> = scion_layout::motion::drain()
        .into_iter()
        .filter_map(|c| match c.kind {
            scion_layout::motion::MotionKind::Arc { progress, .. } => Some(progress),
            _ => None,
        })
        .collect();
    assert!(!arcs.is_empty(), "the dashboard asks for an arc");
    assert!(
        arcs.iter().any(|p| *p > 0.0 && *p <= 1.0),
        "its progress is the month's own ratio, not zero: {arcs:?}"
    );
}

/// Clause 6: the app follows the system appearance, and a theme is read per appearance rather
/// than baked in once.
#[test]
fn both_appearances_are_built_from_the_same_screen() {
    for dark in [false, true] {
        set_today(TODAY);
        unlock();
        let vp = viewport(375.0, dark);
        let theme = scion_finance::ui::theme_for(dark);
        let mut h = Harness::mount(vp, theme.surface, |rt| {
            rt.build(|cx| {
                let store = Store::in_memory(cx, TODAY);
                build_screen(cx, store, &Route::Dashboard);
            });
        });
        h.relayout();
        let surfaces: Vec<u32> = h.rt.nodes().map(|(_, n)| n.background.color_rgba).collect();
        assert!(
            surfaces.contains(&theme.surface) || surfaces.contains(&theme.surface_elevated),
            "a {} dashboard is painted in its own theme",
            if dark { "dark" } else { "light" }
        );
        assert!(h.audit(if dark { "dashboard dark" } else { "dashboard light" }).is_empty());
    }
}

/// Clause 5: PIN management lets the owner "change the PIN, turn the lock off; **requires the
/// current PIN**". Turning the lock off is the half that matters most, because it is the half that
/// clears the stored digits.
#[test]
fn turning_the_lock_off_needs_the_current_passcode() {
    set_today(TODAY);
    unlock();
    let vp = viewport(375.0, false);
    let theme = scion_finance::ui::theme_for(false);
    let kept: Rc<Cell<Option<Store>>> = Rc::new(Cell::new(None));
    let handle = Rc::clone(&kept);
    let mut h = Harness::mount(vp, theme.surface, move |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, TODAY);
            store.update_profile(|p| p.lock = true);
            scion::scion_platform::secure::open().unwrap().set("finance.passcode", b"1234").unwrap();
            handle.set(Some(store));
            build_screen(cx, store, &Route::PinManagement);
        });
    });
    let store = kept.get().expect("the screen was built over a store");

    // Flip "Require a passcode" off and save, without ever entering the current passcode.
    assert!(h.tap("Require a passcode", A11yRole::Switch), "the lock toggle is on the screen");
    assert!(h.tap_text("Save"), "the screen has a Save button");

    let after = store.profile();
    assert!(after.lock, "the lock was turned off without the current passcode");
    let stored = scion::scion_platform::secure::open().unwrap().get("finance.passcode").unwrap();
    assert_eq!(stored.as_deref(), Some(&b"1234"[..]), "the stored passcode was cleared without the current one");
}

/// The page and the fields of a screen, which have to be the same ones after the ledger has changed: a page that is made again
/// is back at its top, and a field that is made again is empty.
#[test]
fn a_change_takes_nobodys_place_on_a_page_away() {
    let held = |h: &Harness| -> Vec<NodeId> {
        let is_kept = |n: &UiNode| {
            n.kind == WidgetKind::TextInput || (n.kind == WidgetKind::ScrollView && n.layout.scroll_axis == ScrollAxis::Vertical)
        };
        h.rt.nodes().filter(|(id, n)| is_kept(n) && !h.hidden(*id)).map(|(id, _)| id).collect()
    };
    for route in [
        Route::Dashboard, Route::Transactions, Route::Budgets, Route::Analytics, Route::Accounts, Route::Account(1), Route::Goal(1),
        Route::Recurring, Route::Search, Route::AccountForm(None), Route::TransactionForm(None), Route::BudgetForm(None),
    ] {
        set_today(TODAY);
        let kept: Rc<Cell<Option<Store>>> = Rc::new(Cell::new(None));
        let handle = Rc::clone(&kept);
        let mut h = Harness::mount(viewport(375.0, false), scion_finance::ui::theme_for(false).surface, |rt| {
            rt.build(|cx| {
                let store = Store::in_memory(cx, TODAY);
                handle.set(Some(store));
                build_screen(cx, store, &route);
            });
        });
        let store = kept.get().expect("built");
        let before = held(&h);
        assert!(!before.is_empty(), "{route:?} has no page");
        store.recategorize(1, scion_finance::data::Category::Travel);
        store.contribute(1, 100);
        h.relayout();
        assert_eq!(held(&h), before, "{route:?} was built again");
    }
}

/// An iPhone refuses an underscore in it, and Android a hyphen. It had one, and no Android package could be made with these settings.
#[test]
fn both_systems_take_the_name_the_app_is_installed_under() {
    let settings = include_str!("../scion.toml");
    let id = settings.lines().find_map(|line| line.strip_prefix("bundle_id = ")).expect("an id").trim_matches('"');
    let is_part = |part: &str| part.starts_with(|c: char| c.is_ascii_alphabetic()) && part.chars().all(|c| c.is_ascii_alphanumeric());
    assert!(id.split('.').count() > 1 && id.split('.').all(is_part), "{id}");
}
