//! Whether a screen's figures agree with each other, with the control beside them, and with what
//! is on the disk. `screens.rs` audits how a screen looks; nothing here is about looks.

mod common;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use common::{Harness, WIDTHS, viewport};
use scion_finance::data::{AlertKind, Budget, Category, Cents, Day, Period, Transaction};
use scion_finance::routes::Route;
use scion_finance::domain::search::Filter;
use scion_finance::store::Store;
use scion_finance::ui::App;
use scion_finance::{build_screen, set_today};
use scion_ui::prelude::*;

const TODAY: Day = Day::new(2026, 12, 12);

/// One screen, with its toasts, over a store `open` made.
fn screen_over(route: &Route, open: impl FnOnce(&mut UiContext<'_>) -> Store) -> (Harness, App) {
    set_today(TODAY);
    let vp = viewport(375.0, false);
    let theme = scion_finance::ui::theme_for(false);
    let kept: Rc<Cell<Option<App>>> = Rc::new(Cell::new(None));
    let handle = Rc::clone(&kept);
    let h = Harness::mount(vp, theme.surface, |rt| {
        rt.build(|cx| {
            cx.zstack(|cx| {
                let store = open(cx);
                let app = build_screen(cx, store, route);
                toast_host(cx, app.toasts, theme);
                handle.set(Some(app));
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        });
    });
    let app = kept.get().expect("the screen was built");
    (h, app)
}

/// One screen over a generated ledger that `change` has been at.
fn screen(route: &Route, change: impl FnOnce(Store)) -> (Harness, App) {
    screen_over(route, |cx| {
        let store = Store::in_memory(cx, TODAY);
        change(store);
        store
    })
}

fn says(h: &Harness, text: &str) -> bool {
    h.texts().iter().any(|t| t == text)
}

fn payment(id: u32, category: Category, amount: Cents, date: Day) -> Transaction {
    Transaction {
        id,
        account: 1,
        merchant: format!("Merchant {id}"),
        category,
        amount,
        date,
        note: String::new(),
        recurring: false,
        cleared: true,
    }
}

/// One budget on Dining, and one payment against it this month.
fn only_dining(store: Store, limit: Cents, period: Period, spent: Cents) {
    store.update(|l| {
        l.budgets = vec![Budget { id: 1, category: Category::Dining, limit, period, carry_over: false }];
        l.transactions = vec![payment(1, Category::Dining, -spent, Day::new(2026, 12, 5))];
    });
}

// -- budgets ---------------------------------------------------------------------------------------

#[test]
fn a_weekly_budget_is_not_over_in_words_while_its_bar_is_fine() {
    // 150.00 a week is 650.00 a month, and 300.00 of it is gone.
    let (h, _) = screen(&Route::Budgets, |s| only_dining(s, 15_000, Period::Weekly, 30_000));
    assert!(!says(&h, "over"), "the bar is inside the limit and the words say over: {:?}", h.texts());
    assert!(says(&h, "$350.00"), "what is left of the month: {:?}", h.texts());
}

#[test]
fn an_overspend_says_how_much() {
    let (h, _) = screen(&Route::Budgets, |s| only_dining(s, 60_000, Period::Monthly, 78_000));
    assert!(says(&h, "over"));
    assert!(says(&h, "$180.00"), "over by nothing: {:?}", h.texts());
    let spoken = h.rt.nodes().filter_map(|(_, n)| n.a11y_label.as_deref()).any(|label| label == "Dining, 130% of the limit used");
    assert!(spoken, "130% of the limit reads as exactly all of it");
}

#[test]
fn a_weekly_budget_is_projected_against_the_month_it_is_shown_in() {
    // 200.00 in twelve days is 516.66 by the 31st, inside 650.00.
    let (h, _) = screen(&Route::Budget(1), |s| only_dining(s, 15_000, Period::Weekly, 20_000));
    assert!(h.shows("which stays inside the limit"), "{:?}", h.texts());
    assert!(says(&h, "$200.00 of $650.00"), "{:?}", h.texts());
}

#[test]
fn the_budget_in_most_trouble_comes_first() {
    let (h, _) = screen(&Route::Budgets, |s| {
        s.update(|l| {
            let budget = |id, category, limit, period| Budget { id, category, limit, period, carry_over: false };
            l.budgets = vec![
                budget(1, Category::Dining, 15_000, Period::Weekly),
                budget(2, Category::Transport, 30_000, Period::Monthly),
            ];
            l.transactions = vec![
                payment(1, Category::Dining, -30_000, Day::new(2026, 12, 5)),
                payment(2, Category::Transport, -27_000, Day::new(2026, 12, 5)),
            ];
        });
    });
    let texts = h.texts();
    let at = |name: &str| texts.iter().position(|t| t == name).expect("the budget");
    assert!(at("Transport") < at("Dining"), "90% used is behind 46% used: {texts:?}");
}

#[test]
fn a_new_budget_is_shown_what_the_chosen_category_costs() {
    let (mut h, _) = screen(&Route::BudgetForm(None), |s| only_dining(s, 60_000, Period::Monthly, 78_000));
    assert!(h.shows("$0 so far this month on Groceries"), "{:?}", h.texts());
    assert!(h.tap_text("Dining"));
    assert!(h.shows("$780 so far this month on Dining"), "one category's figure under another's name: {:?}", h.texts());
}

// -- transactions ----------------------------------------------------------------------------------

#[test]
fn correcting_a_recurring_transaction_leaves_it_recurring() {
    let rent = |s: Store| s.with(|l| l.transactions.iter().find(|t| t.note == "Rent").cloned()).expect("the rent");
    let id = {
        let mut rt = Runtime::new();
        rent(rt.build(|cx| Store::in_memory(cx, TODAY))).id
    };
    let (mut h, app) = screen(&Route::TransactionForm(Some(id)), |_| {});
    assert!(h.enter("Note", "Rent, corrected"));
    assert!(h.tap_text("Save"));
    let after = app.store.transaction(id).expect("the transaction");
    assert_eq!(after.note, "Rent, corrected");
    assert!(after.recurring, "a corrected note took the rent off the recurring list");
    assert_eq!(app.store.with(|l| l.recurring.iter().filter(|bill| bill.name == after.merchant).count()), 1, "the rent is one bill");
}

#[test]
fn a_transaction_can_be_said_to_repeat() {
    let (mut h, app) = screen(&Route::TransactionForm(None), |_| {});
    assert!(h.enter("Merchant", "Gym"));
    assert!(h.enter("Amount", "30"));
    assert!(h.tap("Repeats", A11yRole::Switch), "screen 15 of the specification has a recurring toggle");
    assert!(h.tap_text("Save"));
    assert!(app.store.with(|l| l.transactions.iter().any(|t| t.merchant == "Gym" && t.recurring)));
    let bill = app.store.with(|l| l.recurring.iter().find(|bill| bill.name == "Gym").cloned()).expect("a bill that comes round");
    let next = app.store.bills().into_iter().find(|due| due.id == bill.id).expect("it is due again").next;
    assert_eq!((bill.amount, next), (-3_000, Day::new(2027, 1, 12)));
}

#[test]
fn an_amount_too_large_to_keep_is_refused() {
    for typed in ["inf", "1e30", "-inf", "NaN"] {
        let (mut h, app) = screen(&Route::AccountForm(None), |_| {});
        let before = app.store.with(|l| l.accounts.len());
        assert!(h.enter("Name", "Vault"));
        assert!(h.enter("Balance", typed));
        assert!(h.tap_text("Save"));
        assert_eq!(app.store.with(|l| l.accounts.len()), before, "`{typed}` was saved as money");
    }
}

#[test]
fn renaming_a_card_in_credit_does_not_put_it_in_debt() {
    let (mut h, app) = screen(&Route::AccountForm(Some(3)), |s| {
        s.update(|l| l.accounts[2].balance = 2_000);
    });
    assert!(h.enter("Name", "Card"));
    assert!(h.tap_text("Save"));
    let card = app.store.account(3).expect("the card");
    assert_eq!((card.name.as_str(), card.balance), ("Card", 2_000));
}

#[test]
fn a_transaction_with_no_account_to_go_through_is_refused() {
    let (mut h, app) = screen(&Route::TransactionForm(None), |s| {
        s.update(|l| {
            l.accounts.clear();
            l.transactions.clear();
        });
    });
    assert!(!h.enter("Merchant", "Gym"), "a form that cannot be saved is offered");
    assert!(h.shows("An account comes first"), "{:?}", h.texts());
    assert!(h.tap_text("Add an account"));
    assert_eq!(app.router.current(), Route::AccountForm(None));
}

// -- controls and what they control ------------------------------------------------------------------

#[test]
fn the_insights_figures_follow_the_month_arrows() {
    let (mut h, _) = screen(&Route::Analytics, |s| {
        s.update(|l| {
            l.transactions = vec![
                payment(1, Category::Dining, -11_100, Day::new(2026, 12, 5)),
                payment(2, Category::Travel, -22_200, Day::new(2026, 11, 5)),
            ];
        });
    });
    assert!(says(&h, "$111.00"), "{:?}", h.texts());
    assert!(h.tap("Previous month", A11yRole::Button));
    assert!(says(&h, "November 2026"));
    assert!(says(&h, "$222.00"), "November's title over December's figures: {:?}", h.texts());
    assert!(!says(&h, "$111.00"));
    assert!(h.tap("Next month", A11yRole::Button));
    assert!(says(&h, "$111.00"), "and back again: {:?}", h.texts());
}

#[test]
fn the_agenda_follows_the_day_that_is_picked() {
    let (mut h, _) = screen(&Route::Calendar, |s| {
        s.update(|l| {
            l.recurring.clear();
            l.transactions = vec![payment(1, Category::Dining, -11_100, Day::new(2026, 12, 5))];
        });
    });
    assert!(h.shows("No bills due and nothing spent."), "{:?}", h.texts());
    let fifth = CalendarDate::new(2026, 12, 5).display();
    assert!(h.tap(&fifth, A11yRole::Button), "the fifth is on the calendar");
    assert!(says(&h, "Merchant 1"), "the fifth is picked and the twelfth is shown: {:?}", h.texts());
}

#[test]
fn the_calendar_marks_every_day_a_bill_comes_round() {
    // The Metro Card is weekly from the 14th; the rent is monthly from 3 January.
    let (mut h, _) = screen(&Route::Calendar, |_| {});
    let marked = |day| format!("{}, marked", day);
    for day in [14, 21, 28] {
        let day = CalendarDate::new(2026, 12, day).display();
        assert!(h.tap(&marked(day.clone()), A11yRole::Button), "{day} has no mark");
        assert!(says(&h, "Metro Card"), "and its agenda is empty: {:?}", h.texts());
    }
    assert!(h.tap("Next month", A11yRole::Button));
    assert!(h.tap(&marked(CalendarDate::new(2027, 1, 3).display()), A11yRole::Button), "next month has no marks");
    assert!(says(&h, "Harbour Lofts"), "{:?}", h.texts());
}

#[test]
fn the_ledger_follows_its_filter() {
    let (mut h, app) = screen(&Route::Transactions, |s| {
        s.update(|l| {
            l.transactions = vec![
                payment(2, Category::Travel, -22_200, Day::new(2026, 12, 6)),
                payment(1, Category::Dining, -11_100, Day::new(2026, 12, 5)),
            ];
        });
    });
    assert!(says(&h, "Merchant 1") && says(&h, "Merchant 2"), "{:?}", h.texts());
    assert!(says(&h, "December 2026") && says(&h, "-$333.00"), "the month says what it came to: {:?}", h.texts());
    app.set_filter(Filter { categories: vec![Category::Dining], ..Filter::default() });
    h.relayout();
    assert!(says(&h, "1 transaction") && says(&h, "-$111.00"), "the count did not follow: {:?}", h.texts());
    assert!(says(&h, "Merchant 1") && !says(&h, "Merchant 2"), "the rows did not follow: {:?}", h.texts());

    app.set_filter(Filter { text: "nothing at all".into(), ..Filter::default() });
    h.relayout();
    assert!(says(&h, "Nothing matches"), "no empty state: {:?}", h.texts());

    assert!(h.tap_text("Clear filters"));
    assert!(says(&h, "Merchant 2") && !says(&h, "Nothing matches"), "{:?}", h.texts());
}

/// Screen 12 of the specification: "sticky month headers" and a "running balance".
#[test]
fn the_ledger_goes_by_month_and_knows_what_an_account_held() {
    let (mut h, app) = screen(&Route::Transactions, |s| {
        s.update(|l| {
            l.accounts.truncate(1);
            l.accounts[0].balance = 100_000;
            l.transactions = vec![
                payment(3, Category::Dining, -1_000, Day::new(2026, 12, 5)),
                payment(2, Category::Travel, -2_000, Day::new(2026, 11, 6)),
                payment(1, Category::Dining, -3_000, Day::new(2026, 11, 5)),
            ];
        });
    });
    assert!(says(&h, "December 2026") && says(&h, "November 2026") && says(&h, "-$50.00"), "{:?}", h.texts());
    assert!(!says(&h, "$1,000.00"), "a balance over several accounts means nothing: {:?}", h.texts());
    app.set_filter(Filter { account: Some(app.store.with(|l| l.accounts[0].id)), ..Filter::default() });
    h.relayout();
    for held in ["$1,000.00", "$1,010.00", "$1,030.00"] {
        assert!(says(&h, held), "{held} after one of them: {:?}", h.texts());
    }
}

/// A slip of the finger is the one way to delete something by mistake.
#[test]
fn what_is_deleted_can_be_taken_back() {
    let (mut h, app) = screen(&Route::Transaction(1), |s| {
        s.update(|l| l.transactions = vec![payment(1, Category::Dining, -11_100, Day::new(2026, 12, 5))]);
    });
    let worth = app.store.net_worth();
    assert!(h.tap("Delete", A11yRole::Button) && h.tap_text("Delete"), "{:?}", h.texts());
    assert_eq!(app.store.net_worth(), worth + 11_100, "it was not deleted");
    assert!(h.tap_text("Undo"), "{:?}", h.texts());
    assert_eq!(app.store.net_worth(), worth);
    assert_eq!(app.store.transactions(&Filter::default()).len(), 1);
}

#[test]
fn a_goal_is_started_and_can_be_let_go_of() {
    let (mut h, app) = screen(&Route::Goals, |s| s.update(|l| l.goals.clear()));
    assert!(h.tap_text("Start a goal"), "{:?}", h.texts());
    assert!(h.tap_text("Start saving"));
    assert!(h.shows("What is it for?") && h.shows("How much will it cost?"), "{:?}", h.texts());
    assert!(h.enter("What for", "A canoe") && h.enter("How much", "900"));
    assert!(h.tap_text("Start saving"));
    let goal = app.store.with(|l| l.goals.first().cloned()).expect("a goal");
    assert_eq!((goal.name.as_str(), goal.target, goal.saved), ("A canoe", 90_000, 0));
    assert_eq!(app.router.current(), Route::Goal(goal.id), "it is opened, so that something can be paid in");

    let (mut h, app) = screen(&Route::Goal(2), |_| {});
    let before = app.store.goal(2);
    assert!(h.tap("Delete goal", A11yRole::Button), "{:?}", h.texts());
    assert_eq!(app.store.goal(2), None);
    assert!(h.tap_text("Undo"), "{:?}", h.texts());
    assert_eq!(app.store.goal(2), before);
}

#[test]
fn a_first_launch_offers_the_first_step() {
    let nothing = |s: Store| {
        s.update(|l| {
            l.accounts.clear();
            l.transactions.clear();
        });
    };
    for route in [Route::Dashboard, Route::Accounts] {
        let (mut h, app) = screen(&route, nothing);
        assert!(!h.shows("$0.00"), "{route:?} gives an overview of nothing: {:?}", h.texts());
        assert!(h.tap_text("Add an account"), "{route:?}: {:?}", h.texts());
        assert_eq!(app.router.current(), Route::AccountForm(None));
    }
}

#[test]
fn applying_a_filter_again_keeps_its_dates() {
    let (mut h, app) = screen(&Route::Filters, |_| {});
    assert!(h.tap("This month", A11yRole::Tab) || h.tap_text("This month"), "{:?}", h.texts());
    assert!(h.tap_text("Apply"));
    let dated = app.filter.get();
    assert_eq!(dated.from, Some(TODAY.first_of_month()));

    // The sheet as it opens the second time, over the filter that is now in force.
    let (mut h, app) = screen_with_filter(&Route::Filters, (*dated).clone());
    assert!(h.enter("Merchant or note", "blue"));
    assert!(h.tap_text("Apply"));
    let again = app.filter.get();
    assert_eq!(again.text, "blue");
    assert_eq!(again.from, dated.from, "changing the text widened the dates");
}

/// A screen built when `filter` was already in force.
fn screen_with_filter(route: &Route, filter: Filter) -> (Harness, App) {
    set_today(TODAY);
    let theme = scion_finance::ui::theme_for(false);
    let kept: Rc<Cell<Option<App>>> = Rc::new(Cell::new(None));
    let handle = Rc::clone(&kept);
    let h = Harness::mount(viewport(375.0, false), theme.surface, |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, TODAY);
            // `build_screen` makes the handle, so the screen under test is built from it a second time.
            cx.view(|cx| {
                let app = build_screen(cx, store, &Route::Welcome);
                app.set_filter(filter);
                handle.set(Some(app));
            })
            .hidden(true);
            scion_finance::screens::screen(cx, handle.get().expect("the handle"), route);
        });
    });
    let app = kept.get().expect("the screen was built");
    (h, app)
}

#[test]
fn the_number_of_commitments_is_the_number_that_was_added_up() {
    let (h, _) = screen(&Route::Recurring, |_| {});
    // Eight in all: one is paused, and one is a salary, which is not a commitment.
    assert!(h.shows("in 6 bills and subscriptions"), "{:?}", h.texts());
}

// -- what is said about saving -----------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn nothing_says_saved_when_it_was_not() {
    use std::os::unix::fs::PermissionsExt;
    let dir: PathBuf = std::env::temp_dir().join(format!("scion-finance-figures-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let allow = |mode| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap();

    let saved = |h: &mut Harness| {
        assert!(h.enter("Name", "Holiday"));
        assert!(h.enter("Balance", "10"));
        assert!(h.tap_text("Save"));
    };
    let (mut h, _) = screen_over(&Route::AccountForm(None), |cx| Store::at(cx, TODAY, &dir));
    saved(&mut h);
    assert!(h.shows("Account added"), "a save that works says so: {:?}", h.texts());

    let (mut h, _) = screen_over(&Route::AccountForm(None), |cx| Store::at(cx, TODAY, &dir));
    allow(0o555);
    saved(&mut h);
    allow(0o755);
    assert!(!h.shows("Account added"), "it was not: {:?}", h.texts());
    assert!(h.shows("Your last change is not saved"), "{:?}", h.texts());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_save_that_was_set_aside_is_not_told_as_an_overspent_budget() {
    let dir = std::env::temp_dir().join(format!("scion-finance-alert-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("scion-kv.json"), "{\"finance.ledger\":").unwrap();
    let (h, app) = screen_over(&Route::Notifications, |cx| Store::at(cx, TODAY, &dir));
    let kinds: Vec<AlertKind> = app.store.alerts().iter().map(|a| a.kind).collect();
    assert_eq!(kinds, [AlertKind::Storage]);
    let problems = h.audit("the storage alert");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn budgets_past_their_limit_fit_every_phone() {
    for route in [Route::Budgets, Route::Budget(1), Route::Dashboard] {
        for (width, dark) in WIDTHS.into_iter().flat_map(|w| [(w, false), (w, true)]) {
            for font_scale in [1.0, 1.5] {
                set_today(TODAY);
                let vp = Viewport { font_scale, ..viewport(width, dark) };
                let h = Harness::mount(vp, scion_finance::ui::theme_for(dark).surface, |rt| {
                    rt.build(|cx| {
                        let store = Store::in_memory(cx, TODAY);
                        only_dining(store, 1_234_567, Period::Weekly, 98_765_432);
                        build_screen(cx, store, &route);
                    });
                });
                let problems = h.audit(&format!("{route:?} @ {width}pt x{font_scale} dark={dark}"));
                assert!(problems.is_empty(), "{}", problems.join("\n"));
            }
        }
    }
}

#[test]
fn a_screen_for_something_that_is_gone_draws_its_symbol() {
    for route in [Route::Account(99), Route::Transaction(9_999), Route::Budget(99), Route::Goal(99)] {
        let (h, _) = screen(&route, |_| {});
        assert!(h.shows("Gone"), "{route:?}");
        let problems = h.audit(&format!("{route:?}"));
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}
