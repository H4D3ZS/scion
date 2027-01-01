//! The screens of Finance, driven the way a careless person would. A reader who mistrusted every figure wrote these.
mod common;
use std::cell::Cell;
use std::rc::Rc;
use common::{Harness, viewport};
use scion_finance::data::{Account, Budget, Category, Cents, Day, Period, Transaction};
use scion_finance::routes::Route;
use scion_finance::store::Store;
use scion_finance::ui::App;
use scion_finance::{build_screen, set_today, unlock};
use scion_ui::prelude::*;

const TODAY: Day = Day::new(2026, 12, 12);

fn on(today: Day, vp: Viewport, route: &Route, change: impl FnOnce(Store)) -> (Harness, App) {
    set_today(today);
    unlock();
    let theme = scion_finance::ui::theme_for(vp.dark_mode);
    let kept: Rc<Cell<Option<App>>> = Rc::new(Cell::new(None));
    let handle = Rc::clone(&kept);
    let h = Harness::mount(vp, theme.surface, |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, today);
            change(store);
            handle.set(Some(build_screen(cx, store, route)));
        });
    });
    (h, kept.get().unwrap())
}
fn screen(route: &Route, change: impl FnOnce(Store)) -> (Harness, App) { on(TODAY, viewport(375.0, false), route, change) }
fn pay(id: u32, category: Category, amount: Cents, date: Day) -> Transaction {
    Transaction { id, account: 1, merchant: format!("Shop {id}"), category, amount, date, note: String::new(), recurring: false, cleared: true }
}

#[test]
fn what_is_left_is_carried_over() {
    let shown = |carry_over| {
        let (h, _) = screen(&Route::Budget(1), |s| s.update(|l| {
            l.budgets = vec![Budget { id: 1, category: Category::Dining, limit: 30_000, period: Period::Monthly, carry_over }];
            l.transactions = vec![pay(1, Category::Dining, -10_000, Day::new(2026, 11, 5)), pay(2, Category::Dining, -5_000, Day::new(2026, 12, 5))];
        }));
        h.texts()
    };
    assert_ne!(shown(false), shown(true), "200.00 was left in November and the page is the same");
}
#[test]
fn money_moved_between_accounts_stays_ones_own() {
    let (mut h, app) = screen(&Route::TransactionForm(None), |_| {});
    let before = app.store.net_worth();
    assert!(h.enter("Amount", "100"));
    assert!(h.enter("Merchant", "To savings"));
    assert!(h.tap_text("Transfer"));
    assert!(h.tap_text("Save"));
    assert_eq!(app.store.net_worth(), before, "a transfer changed what one is worth");
}
#[test]
fn a_bill_that_was_deleted_stays_deleted() {
    let (_h, app) = screen(&Route::Transactions, |_| {});
    let s = app.store;
    let rent = s.with(|l| l.transactions.iter().find(|t| t.merchant == "Harbour Lofts" && t.recurring).cloned()).unwrap();
    s.delete_recurring(1);
    s.edit_transaction(Transaction { cleared: !rent.cleared, ..rent });
    assert!(s.with(|l| l.recurring.iter().all(|r| r.name != "Harbour Lofts")), "\"Cleared or pending\" brought the bill back");
}
#[test]
fn a_new_rent_is_the_rent_from_now_on() {
    let (_h, app) = screen(&Route::Recurring, |_| {});
    let s = app.store;
    let rent = s.with(|l| l.transactions.iter().find(|t| t.merchant == "Harbour Lofts" && t.recurring).cloned()).unwrap();
    s.add_transaction(Transaction { id: 0, amount: -160_000, date: TODAY, ..rent });
    assert_eq!(s.with(|l| l.recurring.iter().find(|r| r.name == "Harbour Lofts").unwrap().amount), -160_000);
}
#[test]
fn a_cash_account_can_be_renamed() {
    let (mut h, app) = screen(&Route::AccountForm(Some(5)), |_| {});
    assert!(h.enter("Name", "Wallet"));
    assert!(h.tap_text("Save"));
    assert_eq!(app.store.account(5).unwrap().name, "Wallet", "{:?}", h.texts());
}
#[test]
fn an_amount_with_a_decimal_comma_can_be_saved() {
    let (mut h, app) = screen(&Route::TransactionForm(None), |_| {});
    let n = app.store.with(|l| l.transactions.len());
    assert!(h.enter("Amount", "12,50"));
    assert!(h.enter("Merchant", "Bäckerei"));
    assert!(h.tap_text("Save"));
    assert_eq!(app.store.with(|l| l.transactions.len()), n + 1, "{:?}", h.texts());
}
#[test]
fn a_filter_that_makes_no_sense_says_so() {
    let (mut h, app) = screen(&Route::Filters, |_| {});
    assert!(h.enter("At least", "abc"));
    assert!(h.tap_text("Apply"));
    assert!(h.shows("Digits only") , "it was dropped in silence: {:?}", app.with_filter(Clone::clone));
}
#[test]
fn a_budget_that_goes_over_raises_an_alert() {
    let (_h, app) = screen(&Route::Notifications, |s| s.update(|l| l.alerts.clear()));
    app.store.add_transaction(pay(0, Category::Dining, -500_000, TODAY));
    assert!(!app.store.alerts().is_empty(), "\"A budget going over or a bill coming due shows up here.\"");
}
#[test]
fn a_goal_that_is_reached_raises_an_alert() {
    let (_h, app) = screen(&Route::Goal(2), |s| s.update(|l| l.alerts.clear()));
    app.store.contribute(2, 1_000_000);
    assert!(!app.store.alerts().is_empty());
}
#[test]
fn a_future_payment_is_the_same_on_every_figure_of_a_page() {
    let (h, app) = screen(&Route::Analytics, |s| s.update(|l| {
        l.transactions = vec![pay(1, Category::Dining, -1_000, Day::new(2026, 12, 5)), pay(2, Category::Dining, -9_000, Day::new(2026, 12, 28))];
    }));
    assert_eq!(app.store.spent_in(TODAY), app.store.pace().0, "ring and pill/line: {:?}", h.texts());
}
#[test]
fn yen_have_no_cents() {
    let (h, _) = screen(&Route::Accounts, |s| s.update_profile(|p| p.currency = "JPY".into()));
    assert!(!h.texts().iter().any(|t| t.contains('\u{a5}') && t.contains('.')), "{:?}", h.texts());
}
#[test]
fn over_by_a_little_does_not_read_as_just_spent() {
    let (h, _) = screen(&Route::Dashboard, |s| s.update(|l| {
        l.budgets = vec![Budget { id: 1, category: Category::Dining, limit: 200_000, period: Period::Monthly, carry_over: false }];
        l.transactions = vec![pay(1, Category::Dining, -208_900, Day::new(2026, 12, 5))];
    }));
    assert!(!h.shows("$2.0k of $2.0k"), "88.90 over");
}
#[test]
fn a_card_that_is_owed_on_does_not_say_owed_minus() {
    let (h, _) = screen(&Route::Account(3), |_| {});
    assert!(!(h.shows("Owed") && h.shows("-$829.40")), "Owed -$829.40");
}
#[test]
fn an_account_without_digits_shows_no_dots() {
    let (h, _) = screen(&Route::Accounts, |s| s.update(|l| l.accounts[0].last4.clear()));
    let odd: Vec<_> = h.texts().into_iter().filter(|t| t.starts_with("•••• ") && t.chars().filter(char::is_ascii_digit).count() != 4).collect();
    assert!(odd.is_empty(), "{odd:?}");
}
#[test]
fn correcting_a_balance_leaves_the_past_alone() {
    let (_h, app) = screen(&Route::Accounts, |_| {});
    let s = app.store;
    let before = s.balance_history(1, 30)[0];
    let a = s.account(1).unwrap();
    s.save_account(Account { balance: a.balance + 100_000, ..a });
    assert_eq!(s.balance_history(1, 30)[0], before, "what was held 30 days ago changed");
}
#[test]
fn a_salary_can_be_moved_back_to_income() {
    let (mut h, app) = screen(&Route::Transactions, |_| {});
    let pay = app.store.with(|l| l.transactions.iter().find(|t| t.amount > 0).unwrap().id);
    h.rt.enter(|| app.moving.set(Some(pay)));
    h.relayout();
    assert!(h.shows("Income"), "the sheet has only: {:?}", h.texts().iter().rev().take(14).collect::<Vec<_>>());
}
#[test]
fn every_screen_holds_on_awkward_days_and_with_long_names() {
    let mut wrong = Vec::new();
    for today in [Day::new(2026, 12, 31), Day::new(2027, 1, 1), Day::new(2027, 2, 28)] {
        for route in <Route as scion::prelude::Route>::every_route().into_iter().map(|f| f.route) {
            for (width, scale) in [(320.0, 1.0), (320.0, 1.5), (768.0, 1.0)] {
                let mut vp = viewport(width, false);
                vp.font_scale = scale;
                let (h, _) = on(today, vp, &route, |s| s.update(|l| {
                    for a in &mut l.accounts { a.name = "Gemeinschaftskonto Haushalt".into(); a.balance *= 1_000; }
                    for t in &mut l.transactions { t.merchant = "Donaudampfschifffahrtsgesellschaft Wien".into(); }
                    for g in &mut l.goals { g.name = "Weltumsegelungsvorbereitungen".into(); g.target *= 1_000; }
                }));
                wrong.extend(h.audit(&format!("{today:?} {route:?} {width} x{scale}")));
            }
        }
    }
    wrong.retain(|w| !w.contains("justify:seven days"));
    for w in wrong.iter().take(60) { println!("{w}"); }
    assert!(wrong.is_empty(), "{} findings", wrong.len());
}
#[test]
fn half_a_month_is_held_against_half_a_month_for_a_category_too() {
    // 100 by the 12th in both months, and 300 more late in November: the same pace.
    let (h, _) = screen(&Route::Analytics, |s| s.update(|l| {
        l.transactions = vec![pay(1, Category::Dining, -10_000, Day::new(2026, 12, 5)), pay(2, Category::Dining, -10_000, Day::new(2026, 11, 5)), pay(3, Category::Dining, -30_000, Day::new(2026, 11, 25))];
    }));
    let pct: Vec<_> = h.texts().into_iter().filter(|t| t.contains('%')).collect();
    assert!(!pct.iter().any(|t| t == "-75%"), "the pill over the list and the list disagree: {pct:?}");
}
#[test]
fn where_it_went_is_the_same_time_as_the_bars_over_it() {
    let (h, app) = screen(&Route::CategoryDetail(Category::Dining), |s| s.update(|l| {
        l.transactions = vec![pay(1, Category::Dining, -10_000, Day::new(2026, 12, 5)), Transaction { merchant: "Old".into(), ..pay(2, Category::Dining, -90_000, Day::new(2026, 1, 5)) }];
    }));
    let six: Cents = app.store.with(|l| l.transactions.iter().filter(|t| t.date >= Day::new(2026, 7, 1)).map(|t| -t.amount).sum());
    assert!(!h.shows("$900.00"), "the bars come to {six} cents and the list has a payment of January: {:?}", h.texts());
}
/// Twenty of twenty-one without a word is a list that looks whole.
#[test]
fn a_category_that_lists_only_the_newest_has_a_way_to_the_rest() {
    let with = |count: u32| {
        screen(&Route::CategoryDetail(Category::Dining), |s| s.update(|l| {
            l.transactions = (0..count).map(|id| pay(id, Category::Dining, -1_000, Day::new(2026, 12, 5))).collect();
        }))
    };
    let (h, _) = with(20);
    assert!(h.shows("Shop 0") && !h.shows("See all"), "all of them are here: {:?}", h.texts());
    let (mut h, app) = with(21);
    assert!(h.tap_text("See all"), "{:?}", h.texts());
    assert_eq!(app.filter.with(|filter| filter.categories.clone()), [Category::Dining]);
}
#[test]
fn a_cash_flow_without_a_payment_is_not_a_page_of_zeros() {
    let (h, _) = screen(&Route::CashFlow, |s| s.update(|l| l.transactions.clear()));
    assert!(h.shows("Nothing in or out yet") && !h.shows("0%"), "{:?}", h.texts());
    let (h, _) = screen(&Route::CashFlow, |s| s.update(|l| l.transactions = vec![pay(1, Category::Dining, -1_000, Day::new(2026, 12, 5))]));
    assert!(h.shows("Month by month"), "{:?}", h.texts());
}
#[test]
fn the_alert_and_the_page_say_the_same_percentage() {
    let mut wrong = 0;
    for day in 1..=31 {
        let today = Day::new(2026, 12, day);
        let l = scion_finance::data::generate(today, 7);
        let sum = |m: Day| -> Cents { l.transactions.iter().filter(|t| t.category == Category::Groceries && t.amount < 0 && t.date.same_month(m) && t.date.day <= day).map(|t| -t.amount).sum() };
        let (now, then) = (sum(today), sum(today.months_ago(1)));
        let Some(page) = scion_finance::format::delta_percent(now, then) else { continue };
        let said = &l.alerts.iter().find(|a| a.title.starts_with("Groceries are")).expect("a line about groceries").title;
        if page != "0%" && !said.contains(page.trim_start_matches(['+', '-'])) { wrong += 1; println!("{today:?}: alert {said:?}, page {page}"); }
    }
    assert_eq!(wrong, 0);
}
#[test]
fn what_a_screen_reader_hears_has_the_amounts() {
    let (h, app) = screen(&Route::Dashboard, |_| {});
    let heard: Vec<String> = h.rt.nodes().filter(|(id, n)| n.event_handlers.contains_key(&EventKind::Tap) && !h.hidden(*id)).filter_map(|(id, _)| h.rt.effective_a11y_label(id).map(|s| s.to_string())).collect();
    let spent = scion_finance::format::money(app.store.spent_in(TODAY), "USD");
    assert!(heard.iter().any(|l| l.contains(&spent)), "nobody hears {spent}");
}
/// The same ledger, written on 31 December and opened again on 1 January.
#[test]
fn over_midnight_at_the_end_of_the_year() {
    let (eve, new) = (Day::new(2026, 12, 31), Day::new(2027, 1, 1));
    for (name, today) in [("eve", eve), ("new year", new)] {
        for route in [Route::Dashboard, Route::Notifications, Route::Budgets, Route::Budget(1), Route::Budget(5), Route::Analytics, Route::CashFlow, Route::Recurring, Route::Calendar, Route::Goals, Route::Goal(2)] {
            let (h, app) = on(today, viewport(375.0, false), &route, |s| s.update(|l| *l = scion_finance::data::generate(eve, 7)));
            let texts = h.texts();
            assert!(!texts.iter().any(|t| t.contains("100% less")), "{name} {route:?}: {texts:?}");
            assert_eq!(app.store.pace().0, app.store.spent_in(today), "{name}");
        }
    }
}

// -- the whole application, with its router and its sheets
fn whole(change: impl FnOnce(Store)) -> (Harness, App) {
    set_today(TODAY);
    unlock();
    let vp = viewport(375.0, false);
    let mut held = None;
    let h = Harness::mount(vp, scion_finance::ui::theme_for(false).surface, |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, TODAY);
            store.update_profile(|p| p.onboarded = true);
            change(store);
            held = Some(scion_finance::mount(cx, store));
        });
    });
    (h, held.unwrap())
}
#[test]
fn whole_two_quick_taps_on_save() {
    let (mut h, app) = whole(|_| {});
    h.rt.enter(|| app.router.present(Route::TransactionForm(None)));
    h.relayout();
    let n = app.store.with(|l| l.transactions.len());
    assert!(h.enter("Amount", "10"));
    assert!(h.enter("Merchant", "Twice"));
    assert!(h.tap_text("Save"));
    h.tap_text("Save");
    assert_eq!(app.store.with(|l| l.transactions.len()), n + 1);
}
#[test]
fn whole_a_form_that_is_closed_changes_nothing_and_begins_empty_again() {
    let (mut h, app) = whole(|_| {});
    let before = app.store.snapshot();
    for _ in 0..2 {
        h.rt.enter(|| app.router.present(Route::TransactionForm(None)));
        h.relayout();
        assert!(!h.shows("Half typed"));
        assert!(h.enter("Merchant", "Half typed"));
        h.rt.enter(|| app.router.dismiss_animated(false));
        h.relayout();
    }
    assert_eq!(app.store.snapshot(), before);
}
#[test]
fn a_salary_written_down_with_the_chip_only_counts_as_earned() {
    let (mut h, app) = screen(&Route::TransactionForm(None), |_| {});
    let s = app.store;
    let (net, earned) = (s.net_worth(), s.earned_in(TODAY));
    assert!(h.enter("Amount", "100"));
    assert!(h.enter("Merchant", "Employer"));
    let handlers: Vec<_> = h.rt.nodes().filter(|(id, n)| n.text.as_deref() == Some("Income") && !h.hidden(*id)).filter_map(|(_, n)| n.event_handlers.get(&EventKind::Tap).copied()).collect();
    h.rt.dispatch_event(*handlers.last().unwrap(), EventPayload::Click);
    h.relayout();
    assert!(h.tap_text("Save"));
    assert_eq!((s.net_worth() - net, s.earned_in(TODAY) - earned), (10_000, 10_000));
}
#[test]
fn undoing_a_deletion_leaves_the_bills_alone() {
    let (_h, app) = screen(&Route::Transactions, |_| {});
    let s = app.store;
    let rent = s.with(|l| l.transactions.iter().find(|t| t.merchant == "Harbour Lofts" && t.recurring).cloned()).unwrap();
    let before = (s.net_worth(), s.with(|l| l.recurring.clone()));
    s.delete_transaction(rent.id);
    s.add_transaction(rent);
    assert_eq!((s.net_worth(), s.with(|l| l.recurring.clone())), before);
}
#[test]
fn a_search_with_more_than_it_shows_says_so() {
    let (mut h, app) = screen(&Route::Search, |_| {});
    let n = app.store.with(|l| l.transactions.iter().filter(|t| t.category == Category::Dining).count());
    assert!(h.enter("Merchants, accounts, goals", "Dining"));
    let rows = h.texts().iter().filter(|t| t.starts_with("Dining \u{b7}")).count();
    assert!(rows == n || h.shows(&n.to_string()), "{rows} of {n}, and nothing says that there are more");
}
#[test]
fn the_sheet_to_move_a_payment_has_income() {
    let (mut h, app) = screen(&Route::Budgets, |_| {});
    let pay = app.store.with(|l| l.transactions.iter().find(|t| t.amount > 0).unwrap().id);
    h.rt.enter(|| app.moving.set(Some(pay)));
    h.relayout();
    assert!(h.shows("Move to"), "the sheet is not open");
    assert!(h.texts().iter().any(|t| t == "Income"), "{:?}", h.texts());
}
#[test]
fn a_goal_that_was_paid_into_shows_one_percentage() {
    let (mut h, app) = whole(|_| {});
    h.rt.enter(|| app.router.push(Route::Goal(1)));
    h.relayout();
    // The old figure rolls out, hidden from a reader, until the motion of a host has ended. No host runs here.
    let look = |h: &Harness| -> Vec<String> {
        let is_shown = |id| !h.hidden(id) && !h.rt.is_a11y_hidden(id);
        h.rt.nodes().filter(|(id, _)| is_shown(*id)).filter_map(|(_, n)| n.text.clone().filter(|t| t.ends_with('%'))).collect()
    };
    h.rt.enter(|| app.store.contribute(1, 25_000));
    h.relayout();
    let after = look(&h);
    for _ in 0..40 { h.rt.advance_clock(250); h.relayout(); }
    let later = look(&h);
    assert!(after.iter().any(|t| t == "71%"), "{after:?}");
    assert!(after.iter().chain(&later).all(|t| !t.contains("68%")), "$6,370 of $9,000 is 71%");
}
fn controls(h: &Harness) -> Vec<String> {
    h.rt.nodes().filter(|(id, n)| n.event_handlers.contains_key(&EventKind::Tap) && !h.hidden(*id))
        .map(|(id, n)| h.rt.effective_a11y_label(id).or_else(|| n.text.clone()).unwrap_or_default()).collect()
}
#[test]
fn what_one_can_do_with_oneself_and_an_account() {
    let (h, _) = screen(&Route::Profile, |_| {});
    let (h2, _) = screen(&Route::AccountForm(Some(1)), |_| {});
    let has = |h: &Harness, w: &str| controls(h).iter().any(|c| c.to_lowercase().contains(w));
    assert_eq!((has(&h, "export"), has(&h, "name"), has(&h2, "delete")), (true, true, true), "(export, edit the name, delete an account)");
}
