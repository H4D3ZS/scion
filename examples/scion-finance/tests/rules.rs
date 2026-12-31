//! What is always true of the ledger, where the domain cannot see it: on the disk, and on two screens at once. The rules
//! themselves are in `domain/tests/rules.rs`.

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::{Harness, viewport};
use scion_finance::data::{Account, AccountKind, Category, Cents, Day, Transaction};
use scion_finance::domain::balance::Transfer;
use scion_finance::format::{money, signed_money};
use scion_finance::routes::Route;
use scion_finance::store::Store;
use scion_finance::ui::App;
use scion_finance::{build_screen, set_today, unlock};
use scion_ui::prelude::*;

const TODAY: Day = Day::new(2026, 12, 12);

struct Dice(u64);

impl Dice {
    fn below(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) % sides
    }
}

/// Things that somebody does to a ledger, made up from `dice`.
fn use_it(store: Store, dice: &mut Dice) {
    for _ in 0..12 {
        let some = store.with(|l| l.transactions[dice.below(l.transactions.len() as u64) as usize].clone());
        let date = Day::from_ordinal(TODAY.ordinal() - 40 + dice.below(60) as i64);
        let amount = 1 + dice.below(50_000) as Cents;
        match dice.below(9) {
            0 | 1 => store.add_transaction(Transaction { id: 0, date, amount: -amount, category: Category::Dining, ..some }),
            2 => store.add_transaction(Transaction { id: 0, date, amount, category: Category::Shopping, ..some }),
            3 => {
                store.transfer(None, Transfer { from: 1, to: 2, amount, date, note: String::new(), cleared: false });
            }
            4 => {
                store.delete_transaction(some.id);
            }
            5 => store.save_account(Account { id: 0, name: "New".into(), kind: AccountKind::Cash, last4: String::new(), balance: amount, tint: 1 }),
            6 => store.recategorize(some.id, Category::Travel),
            7 => store.contribute(1, amount),
            _ => {
                let id = store.alerts().first().map_or(0, |alert| alert.id);
                store.dismiss_alert(id);
            }
        }
    }
}

#[test]
fn closing_and_opening_changes_nothing() {
    for seed in 1..=12 {
        let root = std::env::temp_dir().join(format!("scion-finance-rules-{}-{seed}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let open = |today: Day| {
            let mut rt = Runtime::with_viewport(viewport(375.0, false));
            let store = rt.build(|cx| Store::at(cx, today, root.clone()));
            (rt, store)
        };
        let written = {
            let (_rt, store) = open(TODAY);
            use_it(store, &mut Dice(seed));
            store.snapshot()
        };
        let (_rt, again) = open(TODAY);
        assert_eq!(again.snapshot(), written, "ledger {seed}");

        // Nobody looked at it for three weeks, or somebody did every day: what became due has moved its account.
        let later = TODAY.plus_days(21);
        let expected: Cents = again.net_worth() + again.with(|l| l.transactions.iter().filter(|t| t.date > TODAY && t.date <= later).map(|t| t.amount).sum::<Cents>());
        let (_rt, late) = open(later);
        assert_eq!(late.net_worth(), expected, "ledger {seed}");
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// A save from before a payment waited for its day: every balance has all of them in it.
#[test]
fn an_older_save_is_brought_to_today() {
    let root = std::env::temp_dir().join(format!("scion-finance-older-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let worth = {
        let mut rt = Runtime::with_viewport(viewport(375.0, false));
        let store = rt.build(|cx| Store::at(cx, TODAY, root.clone()));
        let some = store.with(|l| l.transactions[0].clone());
        store.add_transaction(Transaction { id: 0, account: 1, amount: -5_000, date: TODAY.plus_days(5), ..some });
        store.net_worth()
    };
    let file = root.join("scion-kv.json");
    let mut text = std::fs::read_to_string(&file).expect("a save");
    let balance = |cents: Cents| format!("\"balance\":{cents},\"id\":1,");
    for (now, then) in [
        ("\"as_of\":{\"day\":12,\"month\":12,\"year\":2026},".to_string(), String::new()),
        (",\"transfers\":[]".to_string(), String::new()),
        ("\"dismissed\":[],".to_string(), String::new()),
        (balance(428_355), balance(423_355)),
    ] {
        assert!(text.contains(&now), "a save has no {now}");
        text = text.replacen(&now, &then, 1);
    }
    std::fs::write(&file, text).expect("the older save");
    let open = |today| {
        let mut rt = Runtime::with_viewport(viewport(375.0, false));
        let store = rt.build(|cx| Store::at(cx, today, root.clone()));
        assert!(store.storage_fault().is_none(), "{:?}", store.storage_fault());
        store.net_worth()
    };
    assert_eq!(open(TODAY), worth, "the payment of the 17th is in today's balance");
    assert_eq!(open(TODAY.plus_days(5)), worth - 5_000);
    let _ = std::fs::remove_dir_all(&root);
}

fn page(route: &Route, seed: u64) -> (Harness, App) {
    set_today(TODAY);
    unlock();
    let kept: Rc<Cell<Option<App>>> = Rc::new(Cell::new(None));
    let handle = Rc::clone(&kept);
    let h = Harness::mount(viewport(375.0, false), scion_finance::ui::theme_for(false).surface, |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, TODAY);
            use_it(store, &mut Dice(seed));
            handle.set(Some(build_screen(cx, store, route)));
        });
    });
    (h, kept.get().expect("built"))
}

#[test]
fn what_is_shown_in_two_places_is_one_number() {
    for seed in 1..=8 {
        let says = |route: Route, figures: &dyn Fn(Store) -> Vec<String>| {
            let (h, app) = page(&route, seed);
            let texts = h.texts();
            for figure in figures(app.store) {
                assert!(texts.iter().any(|t| t.contains(&figure)), "{route:?} of ledger {seed} has no {figure}: {texts:?}");
            }
        };
        let usd = |amount| money(amount, "USD");
        let spent = |s: Store| usd(s.spent_in(TODAY));
        says(Route::Dashboard, &|s| vec![spent(s), usd(s.earned_in(TODAY)), signed_money(s.earned_in(TODAY) - s.spent_in(TODAY), "USD")]);
        says(Route::Accounts, &|s| vec![usd(s.net_worth())]);
        says(Route::Analytics, &|s| {
            let listed = s.spending_by_category(TODAY);
            assert_eq!(listed.iter().map(|(_, a)| a).sum::<Cents>(), s.spent_in(TODAY));
            listed.into_iter().map(|(_, amount)| usd(amount)).chain([spent(s)]).collect()
        });
        says(Route::CategoryDetail(Category::Dining), &|s| vec![usd(s.spent_on(Category::Dining, TODAY))]);
        let dining = |s: Store| s.standings().into_iter().find(|(b, _)| b.category == Category::Dining).expect("a budget").1;
        says(Route::Budgets, &|s| vec![format!("{} of {}", usd(s.spent_on(Category::Dining, TODAY)), usd(dining(s).cap))]);
        says(Route::Budget(2), &|s| vec![format!("{} of {}", usd(s.spent_on(Category::Dining, TODAY)), usd(dining(s).cap)), format!("{}% used", dining(s).percent().max(0))]);
        says(Route::CashFlow, &|s| vec![usd(s.earned_in(TODAY) - s.spent_in(TODAY))]);
    }
}
