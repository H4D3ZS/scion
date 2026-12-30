//! The scenarios of `docs/evidence/framework-09/commerce/apple/testing-and-sandbox.md` §2, and what the contracts of
//! the two stores add to them. All of it is the app's side: nothing here says anything about StoreKit or Play.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use scion_core::{LifecycleEvent, Runtime, Viewport};
use scion_plugin_store::{
    Access, Answer, Basis, Bought, Catalog, Claim, Claimed, Deliver, FakeStore, Later, MemoryKeep, Open, Order, Outcome, Ownership, Period, Said, Server,
    Setup, Share, Store, StoreError, Unit, Why, Window, Without, now,
};

const PRODUCTS: &str = r#"
[store.products]
monthly = "subscription pro P1M"
yearly = "subscription pro P1Y"
lifetime = "unlock pro"
coins = "consumable coins 100"
season = "pass pro P7D"
trial = "subscription pro P3D prepaid"
"#;

const DAY: u64 = 86_400_000;
const MONTH: u64 = 30 * DAY;

fn catalog() -> Catalog {
    Catalog::read(PRODUCTS).unwrap()
}

struct App {
    rt: Runtime,
    store: Store,
    fake: FakeStore,
    keep: MemoryKeep,
}

impl App {
    fn open(fake: FakeStore) -> Self {
        Self::over(fake, MemoryKeep::default(), Setup::default())
    }

    fn over(fake: FakeStore, keep: MemoryKeep, setup: Setup) -> Self {
        let fake = fake.watching(&keep);
        let mut rt = Runtime::new();
        let setup = Setup { shop: Some(Rc::new(fake.clone())), keep: Some(Rc::new(keep.clone())), ..setup };
        let store = rt.build(|cx| Store::open_with(cx, catalog(), setup));
        let mut app = Self { rt, store, fake, keep };
        app.settle();
        app
    }

    /// The process ends without a word, and the app is opened again.
    fn crash(mut self) -> Self {
        // The fake store goes on from the last time it saw.
        self.with(|store, _| store.now_ms());
        let Self { rt, store, fake, keep } = self;
        drop((rt, store));
        Self::over(fake, keep, Setup::default())
    }

    fn settle(&mut self) {
        for _ in 0..8 {
            self.rt.flush_mutations();
        }
    }

    fn pass(&mut self, ms: u64) {
        self.rt.advance_clock(ms);
        self.settle();
    }

    fn with<T>(&mut self, act: impl FnOnce(&Store, &FakeStore) -> T) -> T {
        let made = self.rt.enter(|| act(&self.store, &self.fake));
        self.settle();
        made
    }

    fn buy(&mut self, order: impl Into<Order>) -> Result<Bought, StoreError> {
        self.with(|store, _| store.buy(order));
        match self.with(|store, _| store.said()) {
            Some(Said::Purchase(_, end)) => end,
            other => panic!("nothing was said about the purchase: {other:?}"),
        }
    }

    fn access(&mut self) -> Access {
        self.with(|store, _| store.entitlement("pro").access)
    }

    fn coins(&mut self) -> i64 {
        self.with(|store, _| store.balance("coins"))
    }

    fn open_as(&mut self, product: &str) -> Option<Open> {
        self.with(|store, _| store.is_open(&product.into()))
    }

    /// Nobody lost money, everything is finished, and the balance is what was paid for.
    fn is_clean(&mut self) {
        let faults = self.with(|_, fake| fake.faults());
        assert_eq!(faults, Vec::<String>::new());
        assert_eq!(self.fake.unsettled(), 0, "something was given and not finished");
        assert_eq!(self.coins(), self.with(|_, fake| fake.worth("coins")));
    }
}

fn both(test: impl Fn(FakeStore)) {
    test(FakeStore::app_store(&catalog()));
    test(FakeStore::play(&catalog()));
}

fn why(end: Result<Bought, StoreError>) -> (Outcome, Why) {
    let error = end.unwrap_err();
    (error.outcome(), error.why)
}

// ---- 1 to 16, in the order of the document ----

#[test]
fn s01_bought_is_given_once_and_then_finished() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::Buys).answers(Answer::Buys));
        assert_eq!(app.buy(Order::new("coins").quantity(2)), Ok(Bought::Given));
        assert_eq!(app.coins(), 200);
        assert_eq!(app.buy("lifetime"), Ok(Bought::Given));
        assert_eq!(app.access(), Access::Active { until: None });
        app.is_clean();
        let mut app = app.crash();
        assert_eq!((app.coins(), app.access()), (200, Access::Active { until: None }));
        app.is_clean();
    });
}

#[test]
fn s02_a_cancelled_purchase_is_an_answer() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::Cancels));
        assert_eq!(why(app.buy("coins")), (Outcome::NotExecuted, Why::Cancelled));
        assert_eq!((app.coins(), app.open_as("coins")), (0, None));
        app.is_clean();
    });
}

#[test]
fn s03_a_parent_says_yes_two_days_later() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::AsksAParent));
        assert_eq!(why(app.buy("lifetime")), (Outcome::Inconclusive, Why::Waiting));
        assert_eq!((app.access(), app.open_as("lifetime")), (Access::None(Without::Never), Some(Open::Waiting)));
        app.pass(2 * DAY);
        app.with(|_, fake| fake.approve("lifetime"));
        assert_eq!((app.access(), app.open_as("lifetime")), (Access::Active { until: None }, None));
        assert_eq!(app.fake.charges("lifetime"), 1);
        app.is_clean();
    });
}

#[test]
fn s04_a_parent_says_no_and_nobody_is_told() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::AsksAParent).answers(Answer::Buys));
        assert!(app.buy("coins").unwrap_err().is_open());
        app.with(|_, fake| fake.decline("coins"));
        app.pass(400 * DAY);
        // It goes on saying that it waits, and it does not stand in the way.
        assert_eq!(app.open_as("coins"), Some(Open::Waiting));
        assert_eq!(app.with(|store, _| store.buying()), None);
        assert_eq!(app.buy("coins"), Ok(Bought::Given));
        assert_eq!((app.coins(), app.open_as("coins"), app.fake.charges("coins")), (100, None, 1));
        app.is_clean();
    });
}

#[test]
fn s05_a_lost_answer_does_not_buy_twice() {
    both(|fake| {
        // The app asks at once, and the store knows of it.
        let mut app = App::open(fake.answers(Answer::SaysNothing { bought: true }));
        assert_eq!(app.buy("coins"), Ok(Bought::Given));
        assert_eq!((app.coins(), app.fake.charges("coins"), app.open_as("coins")), (100, 1, None));
        app.is_clean();
    });
}

#[test]
fn s05_a_lost_answer_stays_open_until_the_store_can_be_asked() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::SaysNothing { bought: true }));
        app.fake.set_silent(true);
        assert_eq!(why(app.buy("coins")), (Outcome::Inconclusive, Why::NoAnswer));
        assert_eq!((app.coins(), app.open_as("coins")), (0, Some(Open::NoAnswer)));
        app.pass(DAY);
        assert_eq!(app.fake.charges("coins"), 1, "nothing repeats it");
        // The person taps again. The store is asked first, and there is no second sheet: nobody scripted one.
        app.fake.set_silent(false);
        assert_eq!(app.buy("coins"), Ok(Bought::Given));
        assert_eq!((app.coins(), app.fake.charges("coins"), app.open_as("coins")), (100, 1, None));
        app.is_clean();
    });
}

#[test]
fn s05_a_lost_answer_to_nothing_can_be_tried_again_by_a_person() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::SaysNothing { bought: false }).answers(Answer::Buys));
        assert!(app.buy("coins").unwrap_err().is_open());
        assert_eq!(app.buy("coins"), Ok(Bought::Given));
        assert_eq!((app.coins(), app.fake.charges("coins")), (100, 1));
        app.is_clean();
    });
}

#[test]
fn s06_a_bad_signature_gives_nothing_and_finishes_nothing() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::SignsBadly));
        let (outcome, why) = why(app.buy("coins"));
        assert!(outcome == Outcome::Failed && matches!(why, Why::Verification(_)), "{why:?}");
        assert_eq!((app.coins(), app.fake.unsettled()), (0, 1));
        assert_eq!(app.with(|_, fake| fake.faults()), Vec::<String>::new());
    });
}

/// The app ends after the store took the money and before anything was written down.
#[test]
fn s07_a_crash_before_the_end_gives_it_at_the_next_start_once() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::Buys));
        app.keep.break_down(true);
        assert_eq!(why(app.buy("coins")), (Outcome::Failed, Why::NotStored));
        assert_eq!((app.coins(), app.fake.unsettled()), (0, 1), "not given, so not finished");
        app.keep.break_down(false);
        let mut app = app.crash();
        assert_eq!(app.coins(), 100);
        app.is_clean();
        let mut app = app.crash();
        assert_eq!(app.coins(), 100);
        app.is_clean();
    });
}

/// The app ends after it was written down and before the store was told.
#[test]
fn s07_a_crash_before_the_finish_finishes_and_gives_nothing_more() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::Buys).answers(Answer::Buys));
        app.fake.refuse_to_settle(2);
        assert_eq!(app.buy("coins"), Ok(Bought::Given));
        assert_eq!(app.buy("lifetime"), Ok(Bought::Given));
        // Apple lists it as owned, and that does not mean that somebody finished it.
        app.with(|store, _| store.restore());
        assert_eq!((app.coins(), app.fake.unsettled()), (100, 2));
        let mut app = app.crash();
        assert_eq!((app.coins(), app.access().is_open()), (100, true));
        app.is_clean();
    });
}

#[test]
fn s08_the_same_purchase_from_two_ways_is_given_once() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::Buys));
        app.fake.set_repeating(true);
        assert_eq!(app.buy("coins"), Ok(Bought::Given));
        app.with(|store, fake| {
            fake.buy_elsewhere("coins");
            store.look();
            store.restore();
        });
        assert_eq!((app.coins(), app.fake.charges("coins")), (200, 2));
        app.is_clean();
    });
}

#[test]
fn s09_a_payment_fails_and_is_repaired_in_time() {
    let fake = FakeStore::app_store(&catalog()).with_grace(Period::new(16, Unit::Day)).answers(Answer::Buys);
    let mut app = App::open(fake);
    app.buy("monthly").unwrap();
    app.with(|_, fake| fake.fail_payments());
    app.pass(MONTH + DAY);
    assert!(matches!(app.access(), Access::Grace { until: Some(_) }), "it still opens everything");
    app.pass(10 * DAY);
    assert!(app.access().is_open());
    app.with(|_, fake| fake.repair_payment());
    assert!(matches!(app.access(), Access::Active { .. }));
    assert_eq!(app.fake.charges("monthly"), 2);
    app.is_clean();
}

#[test]
fn s09_grace_ends_when_nobody_repairs_it() {
    let fake = FakeStore::app_store(&catalog()).with_grace(Period::new(3, Unit::Day)).answers(Answer::Buys);
    let mut app = App::open(fake);
    app.buy("monthly").unwrap();
    app.with(|_, fake| fake.fail_payments());
    app.pass(MONTH + 4 * DAY);
    assert_eq!(app.access(), Access::None(Without::Unpaid));
    app.is_clean();
}

#[test]
fn s10_a_payment_fails_without_grace() {
    let mut app = App::open(FakeStore::app_store(&catalog()).answers(Answer::Buys));
    app.buy("monthly").unwrap();
    app.with(|_, fake| fake.fail_payments());
    app.pass(MONTH + 1);
    assert_eq!(app.access(), Access::None(Without::Unpaid), "ask for a payment, and sell nothing new");
    app.pass(5 * DAY);
    app.with(|_, fake| fake.repair_payment());
    assert!(app.access().is_open());
    app.is_clean();
}

#[test]
fn s11_a_refund_is_taken_once() {
    let mut app = App::open(FakeStore::app_store(&catalog()).answers(Answer::Buys).answers(Answer::Buys));
    app.fake.set_repeating(true);
    app.buy("coins").unwrap();
    app.buy("lifetime").unwrap();
    app.with(|_, fake| {
        fake.refund("coins", Share::Whole);
        fake.refund("lifetime", Share::Whole);
    });
    assert_eq!((app.coins(), app.access()), (0, Access::None(Without::Revoked)));
    let mut app = app.crash();
    assert_eq!((app.coins(), app.access()), (0, Access::None(Without::Revoked)));
}

/// The owner's ruling: a part of the price back keeps access, unless the app says otherwise.
#[test]
fn s11_a_part_of_a_refund_keeps_what_was_bought() {
    let mut app = App::open(FakeStore::app_store(&catalog()).answers(Answer::Buys).answers(Answer::Buys));
    app.buy("coins").unwrap();
    app.buy("lifetime").unwrap();
    app.with(|_, fake| {
        fake.refund("coins", Share::Part(50_000));
        fake.refund("lifetime", Share::Part(50_000));
    });
    assert_eq!((app.coins(), app.access()), (100, Access::Active { until: None }));
}

#[test]
fn s12_an_upgrade_into_a_bundle_keeps_access() {
    let mut app = App::open(FakeStore::app_store(&catalog()).answers(Answer::Buys));
    app.buy("monthly").unwrap();
    app.with(|_, fake| fake.upgrade_into_bundle("monthly"));
    assert!(app.access().is_open(), "\"revoked\" with reason 2 is not a loss");
    app.pass(DAY);
    app.with(|_, fake| fake.buy_elsewhere("yearly"));
    app.pass(MONTH);
    assert!(app.access().is_open());
    app.is_clean();
}

#[test]
fn s13_offline_keeps_what_was_known_and_says_that_it_is_old() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::Buys));
        app.buy("monthly").unwrap();
        app.pass(DAY);
        app.with(|_, fake| fake.set_offline(true));
        let mut app = app.crash();
        let entitlement = app.with(|store, _| store.entitlement("pro"));
        assert!(entitlement.access.is_open());
        assert!(matches!(entitlement.basis, Basis::Cached { .. }), "{:?}", entitlement.basis);
        let window = app.with(|store, _| store.window());
        assert!(matches!(&window, Window::Closed(error) if error.why == Why::Offline), "{window:?}");
        // Until its date and no longer: nobody has said that it was renewed.
        app.pass(31 * DAY);
        assert_eq!(app.access(), Access::None(Without::Expired));
        app.with(|store, fake| {
            fake.set_offline(false);
            store.look();
        });
        assert!(app.access().is_open(), "it was renewed meanwhile");
    });
}

#[test]
fn s14_payments_that_are_not_allowed_are_blocked() {
    let refusal = StoreError::new(Why::PaymentsRestricted, "Screen Time");
    let mut app = App::open(FakeStore::app_store(&catalog()).answers(Answer::Fails(refusal)));
    assert_eq!(why(app.buy("coins")), (Outcome::Blocked, Why::PaymentsRestricted));
    app.is_clean();
}

#[test]
fn s15_what_is_missing_is_named_and_the_rest_is_sold() {
    both(|fake| {
        let mut app = App::open(fake.without("yearly"));
        let Window::Open(shelf) = app.with(|store, _| store.window()) else { panic!("closed") };
        assert_eq!((shelf.products.len(), shelf.missing), (5, vec!["yearly".into()]));
    });
}

/// The sixteenth is a layout: `paywall.rs` measures it. Here, that the text of the store arrives as it is.
#[test]
fn s16_a_long_price_is_shown_as_the_store_wrote_it() {
    let fake = FakeStore::app_store(&catalog()).priced("yearly", "Jahresabonnement für die ganze Familie", "US$ 1,299.99", 1_299_990_000);
    let mut app = App::open(fake);
    let Window::Open(shelf) = app.with(|store, _| store.window()) else { panic!("closed") };
    let yearly = shelf.products.iter().find(|product| product.id.as_str() == "yearly").unwrap();
    assert_eq!((yearly.price.display.as_str(), yearly.price.amount.as_str()), ("US$ 1,299.99", "1299.99"));
}

// ---- What the contracts add ----

#[test]
fn a_purchase_nobody_scripted_does_not_pass() {
    both(|fake| {
        let mut app = App::open(fake);
        assert_eq!(why(app.buy("coins")), (Outcome::NotExecuted, Why::Unscripted));
        assert_eq!(why(app.buy("nonsense")), (Outcome::NotExecuted, Why::NotInCatalog));
        assert_eq!(app.coins(), 0);
    });
}

#[test]
fn an_empty_list_never_takes_access_away() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::Buys));
        app.buy("lifetime").unwrap();
        app.fake.set_silent(true);
        app.with(|store, _| store.restore());
        assert_eq!(app.with(|store, _| store.said()), Some(Said::Restore(Ok(0))));
        assert!(app.access().is_open());
        let mut app = app.crash();
        app.pass(400 * DAY);
        assert!(app.access().is_open());
    });
}

#[test]
fn a_subscription_renews_ends_and_is_bought_again() {
    let mut app = App::open(FakeStore::app_store(&catalog()).answers(Answer::Buys).answers(Answer::Buys));
    app.buy("monthly").unwrap();
    for month in 1..=6 {
        app.pass(MONTH);
        assert!(app.access().is_open(), "month {month}");
    }
    assert_eq!(app.fake.charges("monthly"), 7);
    app.with(|_, fake| fake.cancel_renewal("monthly"));
    let entitlement = app.with(|store, _| store.entitlement("pro"));
    assert!(entitlement.access.is_open() && entitlement.renews == Some(false), "cancelled is not ended: {entitlement:?}");
    app.pass(MONTH + 1);
    assert_eq!(app.access(), Access::None(Without::Expired));
    app.buy("monthly").unwrap();
    assert!(app.access().is_open());
    app.is_clean();
}

#[test]
fn a_family_shares_and_any_grant_wins() {
    let mut app = App::open(FakeStore::app_store(&catalog()).answers(Answer::Buys));
    app.buy("monthly").unwrap();
    app.with(|_, fake| {
        fake.cancel_renewal("monthly");
        fake.share("yearly");
    });
    app.pass(MONTH + 1);
    let entitlement = app.with(|store, _| store.entitlement("pro"));
    assert!(entitlement.access.is_open() && entitlement.ownership == Ownership::FamilyShared, "{entitlement:?}");
}

/// Apple lists a pass for ever, also when it is long over. The app computes its end.
#[test]
fn a_pass_ends_although_the_store_goes_on_listing_it() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::Buys));
        app.buy("season").unwrap();
        app.pass(6 * DAY);
        assert!(app.access().is_open());
        app.pass(DAY);
        app.with(|store, _| store.look());
        assert_eq!(app.access(), Access::None(Without::Expired));
        app.is_clean();
    });
}

#[test]
fn a_return_to_the_app_finds_what_happened_meanwhile() {
    both(|fake| {
        let mut app = App::open(fake.answers(Answer::SaysNothing { bought: true }));
        app.fake.set_silent(true);
        assert!(app.buy("coins").unwrap_err().is_open());
        app.rt.dispatch_lifecycle(LifecycleEvent::Background);
        app.fake.set_silent(false);
        app.rt.dispatch_lifecycle(LifecycleEvent::Foreground);
        app.settle();
        assert_eq!((app.coins(), app.open_as("coins")), (100, None));
        app.is_clean();
    });
}

#[test]
fn play_is_told_again_until_it_has_heard_and_before_the_deadline() {
    let mut app = App::open(FakeStore::play(&catalog()).answers(Answer::Buys));
    app.fake.refuse_to_settle(6);
    app.buy("trial").unwrap();
    let (_, by) = app.store.owed_to_play()[0];
    assert_eq!(by - scion_plugin_store::START_MS, 3 * DAY / 2, "half of a plan of three days");
    // Each time it waits twice as long.
    for _ in 0..7 {
        app.pass(DAY / 24);
    }
    assert!(app.store.owed_to_play().is_empty());
    app.is_clean();
}

#[test]
fn play_pays_back_what_nobody_acknowledges() {
    let mut app = App::open(FakeStore::play(&catalog()).answers(Answer::Buys));
    app.fake.refuse_to_settle(usize::MAX);
    app.buy("lifetime").unwrap();
    app.pass(3 * DAY);
    let faults = app.with(|_, fake| fake.faults());
    assert!(faults.len() == 1 && faults[0].contains("not acknowledged in time"), "{faults:?}");
}

/// Play does not say until when. Whoever stopped a yearly plan has it for a week after it was last listed, and not for
/// another year.
#[test]
fn what_play_stops_to_list_ends_within_a_week() {
    let mut app = App::open(FakeStore::play(&catalog()).answers(Answer::Buys));
    app.buy("yearly").unwrap();
    app.with(|_, fake| fake.cancel_renewal("yearly"));
    for _ in 0..73 {
        app.pass(5 * DAY);
        app.with(|store, _| store.look());
    }
    app.pass(DAY);
    assert!(app.access().is_open(), "a week without a connection is no loss");
    app.pass(7 * DAY);
    assert_eq!(app.access(), Access::None(Without::Expired));
}

/// The appearance changes while the sheet is open. The tree is built again, and the purchase goes on.
#[test]
fn a_purchase_outlives_the_screens_it_was_started_in() {
    let fake = FakeStore::app_store(&catalog()).answers(Answer::Buys);
    let keep = MemoryKeep::default();
    let build = |rt: &mut Runtime| {
        let (fake, keep) = (fake.clone(), keep.clone());
        rt.build(|cx| {
            cx.text("a screen");
            Store::open_with(cx, catalog(), Setup { shop: Some(Rc::new(fake)), keep: Some(Rc::new(keep)), ..Setup::default() })
        })
    };
    let mut rt = Runtime::new();
    let store = build(&mut rt);
    rt.flush_mutations();
    rt.enter(|| store.buy("coins"));
    rt.set_viewport(Viewport { dark_mode: true, ..rt.viewport() });
    assert!(rt.needs_restyle());
    let mut dark = rt.successor();
    let again = build(&mut dark);
    drop(rt);
    for _ in 0..4 {
        dark.flush_mutations();
    }
    assert_eq!(dark.enter(|| again.balance("coins")), 100);
    assert_eq!(dark.enter(|| store.balance("coins")), 100, "the same store");
    assert_eq!(fake.unsettled(), 0);
}

#[test]
fn one_sheet_at_a_time() {
    let mut app = App::open(FakeStore::app_store(&catalog()).answers(Answer::Buys));
    app.with(|store, _| {
        store.buy("coins");
        store.buy("coins");
        assert!(matches!(store.said(), Some(Said::Purchase(_, Err(error))) if error.why == Why::Busy));
    });
    assert_eq!((app.coins(), app.fake.charges("coins")), (100, 1));
}

#[test]
fn a_tap_in_the_app_store_opens_the_sheet_here() {
    let mut app = App::open(FakeStore::app_store(&catalog()).answers(Answer::Buys));
    app.with(|_, fake| fake.ask_for("lifetime"));
    assert!(app.access().is_open());
}

// ---- The app's own part ----

#[test]
fn what_the_app_cannot_deliver_is_not_finished_and_comes_again() {
    let is_broken = Rc::new(Cell::new(true));
    let delivered = Rc::new(RefCell::new(Vec::new()));
    let (broken, log) = (Rc::clone(&is_broken), Rc::clone(&delivered));
    let deliver: Deliver = Rc::new(move |purchase| {
        if broken.get() {
            return now(Err(StoreError::new(Why::NotStored, "the app's database is full")));
        }
        log.borrow_mut().push(purchase.id.clone());
        now(Ok(()))
    });
    let fake = FakeStore::app_store(&catalog()).answers(Answer::Buys);
    let mut app = App::over(fake, MemoryKeep::default(), Setup { deliver: Some(deliver), ..Setup::default() });
    assert_eq!(why(app.buy("coins")), (Outcome::Failed, Why::NotStored));
    assert_eq!((app.coins(), app.fake.unsettled()), (0, 1));
    is_broken.set(false);
    app.with(|store, _| store.look());
    assert_eq!((app.coins(), delivered.borrow().len()), (100, 1));
    app.is_clean();
}

// ---- The app's server ----

/// A server that answers as it is told, and counts what it is asked.
#[derive(Clone)]
struct FakeServer {
    answer: Rc<RefCell<Result<Claimed, StoreError>>>,
    claims: Rc<Cell<usize>>,
}

impl FakeServer {
    fn new(answer: Result<Claimed, StoreError>) -> Self {
        Self { answer: Rc::new(RefCell::new(answer)), claims: Rc::default() }
    }
}

impl Server for FakeServer {
    fn claim(&self, _: Claim) -> Later<Claimed> {
        self.claims.set(self.claims.get() + 1);
        now(self.answer.borrow().clone())
    }
}

fn with_server(fake: FakeStore, answer: Result<Claimed, StoreError>) -> (App, FakeServer) {
    let server = FakeServer::new(answer);
    let app = App::over(fake.answers(Answer::Buys), MemoryKeep::default(), Setup { server: Some(Rc::new(server.clone())), ..Setup::default() });
    (app, server)
}

#[test]
fn nothing_is_finished_before_the_server_has_it() {
    let offline = || Err(StoreError::new(Why::Offline, "on a train"));
    both(|fake| {
        let (mut app, server) = with_server(fake, offline());
        assert_eq!(app.buy("coins"), Ok(Bought::Confirming));
        assert_eq!((app.coins(), app.fake.unsettled()), (0, 1), "what is counted waits for the server");
        *server.answer.borrow_mut() = Ok(Claimed::default());
        app.pass(30_000);
        assert_eq!(app.coins(), 100);
        assert!(server.claims.get() >= 2);
        app.is_clean();
    });
}

/// Apple's system has checked the signature itself, so the door can open on a train. Play leaves that to a server.
#[test]
fn what_the_phone_verified_opens_the_door_meanwhile() {
    let offline = || Err(StoreError::new(Why::NoAnswer, "504"));
    let (mut app, _) = with_server(FakeStore::app_store(&catalog()), offline());
    assert_eq!(app.buy("lifetime"), Ok(Bought::Confirming));
    assert_eq!((app.access().is_open(), app.fake.unsettled()), (true, 1));
    let (mut app, _) = with_server(FakeStore::play(&catalog()), offline());
    assert_eq!(app.buy("lifetime"), Ok(Bought::Confirming));
    assert_eq!((app.access().is_open(), app.fake.unsettled()), (false, 1));
}

#[test]
fn what_the_server_refuses_is_not_given_and_not_finished() {
    both(|fake| {
        let refused = StoreError::new(Why::Refused("BelongsToAnotherAccount".into()), "409");
        let (mut app, _) = with_server(fake, Err(refused.clone()));
        assert_eq!(app.buy("lifetime"), Err(refused));
        assert_eq!((app.access().is_open(), app.fake.unsettled()), (false, 1));
    });
}

#[test]
fn the_server_counts_and_an_old_answer_of_it_does_not() {
    let answer = |coins, version| Ok(Claimed { is_settled: true, balances: [("coins".to_owned(), coins)].into(), version, ..Claimed::default() });
    let (mut app, server) = with_server(FakeStore::app_store(&catalog()), answer(1_100, 7));
    app.buy("coins").unwrap();
    assert_eq!(app.coins(), 1_100, "its number, and not that number and a hundred");
    *server.answer.borrow_mut() = answer(5, 6);
    app.with(|store, _| store.look());
    assert_eq!(app.coins(), 1_100);
}
