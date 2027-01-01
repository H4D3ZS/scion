//! The Finance Lab's acceptance gate: every one of the twenty-six screens of
//! `docs/FINANCE_LAB_SPEC.md`, built headlessly over generated data and audited for
//!
//! 1. horizontal overflow at 320 / 375 / 430 / 768pt,
//! 2. 44pt tap targets with a VoiceOver name on every control,
//! 3. WCAG contrast against the actual composited background, in light and dark,
//! 4. system symbols that exist (an unknown one draws nothing and merely looks empty),
//!
//! plus the workflows the specification calls out: adding, editing and deleting a transaction,
//! filtering the ledger, paying into a goal, and the lock.

mod common;

use common::{Harness, WIDTHS, viewport};
use scion_finance::data::{Category, Day};
use scion_finance::routes::Route;
use scion_finance::domain::search::Filter;
use scion_finance::store::Store;
use scion_finance::{build_screen, set_today, unlock};
use scion_ui::prelude::Route as RouteTrait;
use scion_ui::prelude::*;

/// The day every test pins the app to, so a month boundary never moves a number.
const TODAY: Day = Day::new(2026, 12, 12);

/// Every screen of the frozen specification, in its order, as the application declares them. The ones about
/// something that has gone are not among them.
fn every_screen() -> Vec<Route> {
    let shows_content = |fixture: &RouteFixture<Route>| fixture.screen_state() == ScreenState::Content;
    <Route as RouteTrait>::every_route().into_iter().filter(shows_content).map(|fixture| fixture.route).collect()
}

/// Mounts one screen over a fresh in-memory ledger at `vp`.
fn screen(route: &Route, vp: Viewport) -> Harness {
    set_today(TODAY);
    unlock();
    let theme = scion_finance::ui::theme_for(vp.dark_mode);
    let canvas = theme.surface;
    Harness::mount(vp, canvas, |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, TODAY);
            build_screen(cx, store, route);
        });
    })
}

/// Seven day columns cannot each be 44pt wide on a 320pt phone: the content column is 288pt, so
/// a cell is 39pt however little padding the picker keeps. iOS ships ~40pt cells on an SE for the
/// same reason. The cells stay 44pt **tall** and 39pt wide, which meets WCAG 2.2 AA target size
/// (2.5.8, 24x24) while missing Apple's 44pt guidance, and this is the only place in the app
/// where that is true. The picker says so itself, with a tag that `scion verify` reports, and only on
/// such a phone. The exemption is checked, not assumed: see
/// `the_only_small_target_is_a_calendar_day_on_the_narrowest_phone`.
fn calendar_cell_on_a_narrow_phone(problem: &str) -> bool {
    let height = problem.split("small target 39.0x").nth(1).and_then(|rest| rest.split(|c: char| !c.is_ascii_digit() && c != '.').next());
    problem.contains("@ 320pt")
        && problem.contains("justify:seven days of 44 pt")
        && height.and_then(|height| height.parse::<f32>().ok()).is_some_and(|height| height >= 44.0)
}

#[test]
fn every_screen_fits_every_phone_in_both_appearances() {
    let mut problems = Vec::new();
    for route in every_screen() {
        for width in WIDTHS {
            for dark in [false, true] {
                let h = screen(&route, viewport(width, dark));
                let what = format!(
                    "{} @ {width}pt {}",
                    route.title(),
                    if dark { "dark" } else { "light" }
                );
                problems.extend(
                    h.audit(&what).into_iter().filter(|p| !calendar_cell_on_a_narrow_phone(p)),
                );
            }
        }
    }
    assert!(problems.is_empty(), "{} problems:\n{}", problems.len(), problems.join("\n"));
}

#[test]
fn the_only_small_target_is_a_calendar_day_on_the_narrowest_phone() {
    // The exemption above is allowed to cover exactly one shape of violation, on one screen.
    let mut exempted = 0usize;
    for route in every_screen() {
        for width in WIDTHS {
            let h = screen(&route, viewport(width, false));
            for problem in h.audit(&format!("{} @ {width}pt light", route.title())) {
                assert!(
                    calendar_cell_on_a_narrow_phone(&problem),
                    "a violation the exemption does not cover: {problem}"
                );
                exempted += 1;
            }
        }
    }
    assert_eq!(exempted, 42, "the calendar is 6 rows of 7 cells and nothing else is exempt");
}

#[test]
fn every_screen_puts_something_on_the_phone() {
    // A screen that builds but shows nothing is the failure mode a compile check cannot see.
    for route in every_screen() {
        let h = screen(&route, viewport(375.0, false));
        let visible_text = h
            .rt
            .nodes()
            .filter(|(id, n)| {
                matches!(n.kind, WidgetKind::Text | WidgetKind::Button)
                    && n.text.as_deref().is_some_and(|t| !t.trim().is_empty())
                    && !h.hidden(*id)
            })
            .count();
        assert!(visible_text >= 3, "{} shows only {visible_text} lines of text", route.title());
    }
}

#[test]
fn text_still_fits_when_the_phone_asks_for_bigger_type() {
    // Dynamic Type at 1.5x: the size an accessibility audit asks for.
    for route in every_screen() {
        let mut vp = viewport(375.0, false);
        vp.font_scale = 1.5;
        let h = screen(&route, vp);
        let problems: Vec<String> = h
            .audit(&format!("{} @ fontScale 1.5", route.title()))
            .into_iter()
            .filter(|p| !calendar_cell_on_a_narrow_phone(p))
            .collect();
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}

/// The largest types a phone asks for, on the narrowest phone and on a usual one, as `scion verify` has them.
#[test]
fn the_largest_type_leaves_every_text_its_room() {
    let mut problems = Vec::new();
    for route in every_screen() {
        for (width, font_scale) in [(320.0, 1.5), (320.0, 2.0), (393.0, 3.1)] {
            let h = screen(&route, Viewport { font_scale, ..viewport(width, false) });
            let audit = h.audit(&format!("{} @ {width}pt {font_scale}x", route.title()));
            problems.extend(audit.into_iter().filter(|p| !calendar_cell_on_a_narrow_phone(p)));
        }
    }
    assert!(problems.is_empty(), "{} problems:\n{}", problems.len(), problems.join("\n"));
}

#[test]
fn a_transaction_can_be_added_edited_and_deleted() {
    set_today(TODAY);
    let mut rt = Runtime::with_viewport(viewport(375.0, false));
    let store = rt.build(|cx| Store::in_memory(cx, TODAY));
    let before = store.transactions(&Filter::default()).len();
    let balance_before = store.net_worth();

    let account = store.with(|l| l.accounts[0].id);
    store.add_transaction(scion_finance::data::Transaction {
        id: 0,
        account,
        merchant: "Test Merchant".into(),
        category: Category::Dining,
        amount: -1_234,
        date: TODAY,
        note: "a test".into(),
        recurring: false,
        cleared: true,
    });
    let added = store.transactions(&Filter::default());
    assert_eq!(added.len(), before + 1);
    let written = added.iter().find(|t| t.merchant == "Test Merchant").expect("the new transaction");
    assert_eq!(store.net_worth(), balance_before - 1_234);

    let mut edited = written.clone();
    edited.amount = -2_000;
    store.edit_transaction(edited);
    assert_eq!(store.net_worth(), balance_before - 2_000);

    store.delete_transaction(written.id);
    assert_eq!(store.transactions(&Filter::default()).len(), before);
    assert_eq!(store.net_worth(), balance_before);
}

#[test]
fn the_filter_narrows_the_ledger_and_clears_again() {
    set_today(TODAY);
    let mut rt = Runtime::with_viewport(viewport(375.0, false));
    let store = rt.build(|cx| Store::in_memory(cx, TODAY));
    let all = store.transactions(&Filter::default());
    let dining = store.transactions(&Filter { categories: vec![Category::Dining], ..Filter::default() });
    assert!(!dining.is_empty(), "the generated year has no dining in it");
    assert!(dining.len() < all.len());
    assert!(dining.iter().all(|t| t.category == Category::Dining));

    let this_month = store.transactions(&Filter {
        from: Some(TODAY.first_of_month()),
        ..Filter::default()
    });
    assert!(this_month.iter().all(|t| t.date.same_month(TODAY)));
    assert_eq!(store.transactions(&Filter::default()).len(), all.len());
}

#[test]
fn paying_into_a_goal_moves_it_along() {
    set_today(TODAY);
    let mut rt = Runtime::with_viewport(viewport(375.0, false));
    let store = rt.build(|cx| Store::in_memory(cx, TODAY));
    let goal = store.with(|l| l.goals[0].clone());
    store.contribute(goal.id, 25_000);
    let after = store.goal(goal.id).expect("the goal");
    assert_eq!(after.saved, goal.saved + 25_000);
    assert!(after.progress() >= goal.progress());
    assert_eq!(after.contributions.len(), goal.contributions.len() + 1);
}

#[test]
fn the_lock_screen_is_what_a_locked_app_shows() {
    set_today(TODAY);
    let h = screen(&Route::Lock, viewport(375.0, false));
    let has_pin_entry = h.rt.nodes().any(|(_, n)| n.kind == WidgetKind::TextInput);
    let names: Vec<String> = h
        .rt
        .nodes()
        .filter_map(|(_, n)| n.text.clone())
        .filter(|t| !t.trim().is_empty())
        .collect();
    assert!(has_pin_entry, "no way to enter a passcode");
    assert!(names.iter().any(|t| t.contains("passcode")), "{names:?}");
}

#[test]
fn every_screen_can_be_reached_from_another_one() {
    // A screen that builds but that nothing navigates to is not a screen of the app. The roots
    // are reached by launching or by the dock; everything else needs a `push` behind some
    // control, and the source is the one place that records which.
    let source = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src/screens"))
        .expect("the screens directory")
        .filter_map(Result::ok)
        .map(|entry| std::fs::read_to_string(entry.path()).unwrap_or_default())
        .collect::<String>();

    let roots: Vec<Route> = Route::tab_roots();
    let launch_only = [Route::Welcome, Route::Lock];
    for route in every_screen() {
        if roots.contains(&route) || launch_only.contains(&route) {
            continue;
        }
        // `Route::Account(1)` is pushed as `Route::Account(id)`: match the name, not the
        // payload, and only where it is navigated to -- `screens::screen` names every route
        // once already, in the match that builds it.
        let name = format!("{route:?}");
        let name = name.split('(').next().unwrap_or(&name).to_string();
        let navigated = ["push(Route::", "replace(Route::", "present(Route::"]
            .iter()
            .any(|verb| source.contains(&format!("{verb}{name}")));
        assert!(navigated, "{name} is built by screens::screen but nothing navigates to it");
    }
}

/// An unfolded phone, a tablet upright and on its side.
const WIDE: [f32; 3] = [673.0, 834.0, 1194.0];

#[test]
fn every_screen_fits_a_wide_window() {
    let mut problems = Vec::new();
    for route in every_screen() {
        for width in WIDE {
            let h = screen(&route, viewport(width, false));
            problems.extend(h.audit(&format!("{} @ {width}pt", route.title())));
        }
    }
    assert!(problems.is_empty(), "{} problems:\n{}", problems.len(), problems.join("\n"));
}

/// Where the first text that reads `text` is.
fn place(h: &Harness, text: &str) -> Frame {
    let found = h.rt.nodes().find(|(id, n)| n.text.as_deref() == Some(text) && !h.hidden(*id));
    found.and_then(|(id, _)| h.layout.frame(id)).unwrap_or_else(|| panic!("{text:?} is not shown: {:?}", h.texts()))
}

#[test]
fn a_wide_window_shows_the_transaction_beside_the_ledger() {
    for width in WIDE {
        set_today(TODAY);
        unlock();
        let vp = viewport(width, false);
        let mut handle = None;
        let mut h = Harness::mount(vp, scion_finance::ui::theme_for(false).surface, |rt| {
            rt.build(|cx| {
                let store = Store::in_memory(cx, TODAY);
                handle = Some(build_screen(cx, store, &Route::Transactions));
            });
        });
        let app = handle.expect("built");
        let (list, detail) = (place(&h, "December 2026"), place(&h, "Repeats"));
        assert!(h.shows("Edit") && detail.x > list.x + 300.0, "{width} pt: the newest one is open beside the list: {list:?} {detail:?}");
        let newest = app.chosen.get_untracked().expect("something is chosen");
        // The rows of the list that are not chosen, from the top.
        let mut rows: Vec<(f32, NodeId)> = (h.rt.nodes())
            .filter(|(id, n)| n.a11y_role == A11yRole::Button && n.a11y_state.selected == Some(false) && !h.hidden(*id))
            .filter_map(|(id, _)| h.layout.frame(id).map(|frame| (frame.y, id)))
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(rows.len() > 2 && h.rt.tap(rows[1].1), "{width} pt: {} rows", rows.len());
        h.relayout();
        let chosen = app.chosen.get_untracked().expect("something is chosen");
        assert_ne!(chosen, newest, "{width} pt");
        assert!(h.shows("Edit") && h.shows("Spending"), "{width} pt: the list stays");
        assert!(h.shows("Repeats"), "{width} pt: a line that only the page of a payment has, which is how a phone is told below");
        // A change builds the screen again, and must not lose what was chosen.
        app.store.recategorize(chosen, Category::Travel);
        h.relayout();
        assert_eq!(app.chosen.get_untracked(), Some(chosen), "{width} pt");
        // One that is deleted makes room for the newest.
        app.store.delete_transaction(chosen);
        h.relayout();
        assert!(app.chosen.get_untracked().is_some_and(|id| id != chosen) && h.shows("Edit"), "{width} pt");
    }
    let h = screen(&Route::Transactions, viewport(430.0, false));
    assert!(!h.shows("Repeats"), "a phone has the list alone");
}

#[test]
fn what_a_phone_shows_below_each_other_a_tablet_shows_in_two_columns() {
    for (route, first, second) in [
        (Route::Dashboard, "Net worth", "Coming up"),
        (Route::CashFlow, "Six months", "Month by month"),
        (Route::Profile, "Appearance", "Security and news"),
    ] {
        let wide = screen(&route, viewport(834.0, false));
        assert!(place(&wide, second).x >= place(&wide, first).x + 380.0, "{}: beside each other", route.title());
        let phone = screen(&route, viewport(393.0, false));
        assert!(place(&phone, second).y > place(&phone, first).y, "{}: below each other", route.title());
        let large = screen(&route, Viewport { font_scale: 2.0, ..viewport(834.0, false) });
        assert!(place(&large, second).y > place(&large, first).y, "{}: large type is one column again", route.title());
    }
}

/// Text that is put together for a sentence loses its capitals easily, and with them the name of a month: "Next feb 1". It depends on
/// how the phone writes a day, so both ways are tried. "may" is a word as well and is not looked for.
#[test]
fn no_screen_writes_a_month_in_lower_case() {
    use scion::scion_core::region::{DateOrder, Region, set_region};
    const MONTHS: [&str; 22] = [
        "january", "february", "march", "april", "june", "july", "august", "september", "october", "november", "december", "jan", "feb", "mar",
        "apr", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let mut wrong = Vec::new();
    for date_order in [DateOrder::DayMonthYear, DateOrder::MonthDayYear] {
        set_region(Region { date_order, ..Region::default() });
        for route in every_screen() {
            let says = screen(&route, viewport(375.0, false)).texts();
            wrong.extend(says.into_iter().filter(|text| text.split(|c: char| !c.is_alphabetic()).any(|word| MONTHS.contains(&word))));
        }
    }
    set_region(Region::default());
    assert!(wrong.is_empty(), "{wrong:#?}");
}
