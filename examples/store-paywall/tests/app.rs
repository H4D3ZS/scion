//! The app over the fake store: what somebody sees and taps, from the first purchase to the end of a subscription.

use std::rc::Rc;

use scion::prelude::*;
use scion_plugin_store::{Answer, FakeStore, MemoryKeep, PaywallState, Period, Setup, Share, Store, Unit, paywall_state};
use store_paywall::states::State;
use store_paywall::{build, catalog};

const DAY: u64 = 86_400_000;

struct App {
    rt: Runtime,
    store: Store,
    fake: FakeStore,
}

impl App {
    fn open(fake: FakeStore, keep: MemoryKeep) -> Self {
        let fake = fake.watching(&keep);
        let mut rt = Runtime::new();
        let setup = Setup { shop: Some(Rc::new(fake.clone())), keep: Some(Rc::new(keep)), ..Setup::default() };
        let store = rt.build(|cx| build(cx, setup));
        let mut app = Self { rt, store, fake };
        app.settle();
        app
    }

    fn settle(&mut self) {
        for _ in 0..8 {
            self.rt.flush_mutations();
        }
    }

    fn node(&self, test_id: &str) -> Option<NodeId> {
        self.rt.nodes().find(|(_, node)| node.test_id.as_deref() == Some(test_id)).map(|(id, _)| id)
    }

    fn tap(&mut self, test_id: &str) {
        let id = self.node(test_id).unwrap_or_else(|| panic!("there is no {test_id} in:\n{}", self.text()));
        assert!(self.rt.tap(id), "{test_id} cannot be tapped");
        self.settle();
    }

    fn text(&self) -> String {
        let text: Vec<String> = self.rt.nodes().filter_map(|(_, node)| node.text.clone()).filter(|text| !text.is_empty()).collect();
        text.join("\n")
    }

    fn shows(&self, part: &str) -> bool {
        self.text().contains(part)
    }

    fn with(&mut self, act: impl FnOnce(&FakeStore)) {
        let fake = self.fake.clone();
        self.rt.enter(|| act(&fake));
        self.settle();
    }

    fn pass(&mut self, days: u64) {
        self.rt.advance_clock(days * DAY);
        self.settle();
    }

    fn is_clean(&mut self) {
        let fake = self.fake.clone();
        assert_eq!(self.rt.enter(|| fake.faults()), Vec::<String>::new());
        assert_eq!(fake.unsettled(), 0);
        let store = self.store.clone();
        assert_eq!(self.rt.enter(|| store.balance("coins")), fake.worth("coins"));
    }
}

/// The app buys, restores, renews and loses access.
#[test]
fn a_life_of_a_subscription() {
    for fake in [FakeStore::app_store(&catalog()), FakeStore::play(&catalog())] {
        let is_apple = fake.charges("lifetime") == 0 && format!("{:?}", scion_plugin_store::Shop::shop(&fake)) == "AppStore";
        let mut app = App::open(fake.always(Answer::Buys), MemoryKeep::default());
        assert!(app.shows("Pro monthly") && app.shows("a month") && app.shows("You have 0 coins"), "{}", app.text());
        app.tap("paywall.buy.coins_100");
        assert!(app.shows("You have 100 coins"), "{}", app.text());
        app.tap("paywall.buy.pro_monthly");
        assert!(app.shows("It is yours") && app.node("paywall.manage").is_some(), "{}", app.text());
        assert!(app.node("paywall.buy.pro_monthly").is_none(), "nobody buys twice");
        app.pass(65);
        assert!(app.shows("It is yours"), "it was renewed twice: {}", app.text());
        assert_eq!(app.fake.charges("pro_monthly"), 3);

        // On a new phone, with nothing in the book, the store knows.
        let fake = app.fake.clone();
        app.rt.enter(|| app.store.now_ms());
        let App { rt, store, .. } = app;
        drop((rt, store));
        let mut app = App::open(fake, MemoryKeep::default());
        assert!(app.shows("It is yours"), "{}", app.text());
        if is_apple {
            app.with(|fake| fake.cancel_renewal("pro_monthly"));
            assert!(app.shows("Until "), "cancelled is not over: {}", app.text());
            app.pass(31);
            assert!(app.shows("Your access has ended"), "{}", app.text());
            app.tap("paywall.restore");
            assert!(app.shows("nothing to restore"), "{}", app.text());
        }
        assert_eq!(app.rt.enter(|| app.fake.faults()), Vec::<String>::new());
    }
}

#[test]
fn a_refund_closes_the_door_and_takes_the_coins() {
    let mut app = App::open(FakeStore::app_store(&catalog()).always(Answer::Buys), MemoryKeep::default());
    app.tap("paywall.buy.coins_100");
    assert!(app.shows("Thank you. Your purchase is here."));
    app.tap("paywall.buy.lifetime");
    assert!(app.shows("It is yours") && app.shows("You have 100 coins"));
    assert!(!app.shows("Thank you"), "that was the coins");
    app.with(|fake| {
        fake.refund("lifetime", Share::Whole);
        fake.refund("coins_100", Share::Whole);
    });
    assert!(!app.shows("It is yours") && app.shows("You have 0 coins"), "{}", app.text());
    app.is_clean();
}

/// What was restored and paid back later was there to restore.
#[test]
fn a_restore_that_found_something_says_nothing_of_nothing() {
    let mut app = App::open(FakeStore::app_store(&catalog()).bought_before("pro_yearly", 20 * DAY, true).bought_before("lifetime", DAY, false), MemoryKeep::default());
    let store = app.store.clone();
    app.with(|_| store.restore());
    app.with(|fake| {
        fake.refund("lifetime", Share::Whole);
        fake.refund("pro_yearly", Share::Whole);
    });
    assert!(!app.shows("It is yours") && !app.shows("nothing to restore"), "{}", app.text());
}

#[test]
fn a_parent_is_asked_and_the_button_stays() {
    let fake = FakeStore::app_store(&catalog()).answers(Answer::AsksAParent).answers(Answer::Cancels);
    let mut app = App::open(fake, MemoryKeep::default());
    app.tap("paywall.buy.lifetime");
    assert!(app.shows("Waiting for approval"), "{}", app.text());
    app.tap("paywall.buy.lifetime");
    assert!(app.shows("Waiting for approval"), "the button works, and it still waits");
    app.with(|fake| fake.approve("lifetime"));
    assert!(app.shows("It is yours"), "{}", app.text());
    app.is_clean();
}

#[test]
fn a_payment_fails_and_is_repaired() {
    let fake = FakeStore::app_store(&catalog()).with_grace(Period::new(16, Unit::Day)).always(Answer::Buys);
    let mut app = App::open(fake, MemoryKeep::default());
    app.tap("paywall.buy.pro_monthly");
    app.with(FakeStore::fail_payments);
    app.pass(31);
    assert!(app.shows("Update your payment method to keep your access"), "{}", app.text());
    app.pass(16);
    assert!(app.shows("Your last payment did not go through"), "{}", app.text());
    app.with(FakeStore::repair_payment);
    assert!(app.shows("It is yours"), "{}", app.text());
    app.is_clean();
}

/// Each state is what it is called, also after the paywall was drawn.
#[test]
fn each_state_is_the_one_it_is_called() {
    for state in State::ALL {
        let (fake, tapped) = state.store();
        let mut app = App::open(fake, MemoryKeep::default());
        if let Some(product) = tapped {
            app.tap(&format!("paywall.buy.{product}"));
        }
        let store = app.store.clone();
        let shown = app.rt.enter(|| paywall_state(&store, "pro"));
        let note = match &shown {
            PaywallState::Selling { note, .. } => format!("{note:?}"),
            _ => String::new(),
        };
        let is_so = match state {
            State::Loading => shown == PaywallState::Loading,
            State::Empty => shown == PaywallState::Empty,
            State::Offline => shown == PaywallState::Offline,
            State::Restricted => shown == PaywallState::Closed,
            State::Selling => note == "None",
            State::Long => note == "None" && app.shows("US$ 1,299.99") && app.shows("CHF 12’999.00"),
            State::Waiting => note.contains("Waiting"),
            State::Unclear => note.contains("Unclear"),
            State::Refused => note.contains("Refused"),
            State::Subscribed => matches!(shown, PaywallState::Bought { is_subscription: true, .. }) && app.shows("Renews on"),
            State::Owned => matches!(shown, PaywallState::Bought { is_subscription: false, .. }),
            State::Grace => app.shows("keep your access"),
            State::Unpaid => note.contains("Unpaid"),
            State::Expired => note.contains("Expired"),
        };
        assert!(is_so, "{state:?} is {shown:?}\n{}", app.text());
    }
}

/// While the phone is offline the prices are gone, and what was bought is not.
#[test]
fn offline_somebody_keeps_what_they_have() {
    let keep = MemoryKeep::default();
    let mut app = App::open(FakeStore::app_store(&catalog()).always(Answer::Buys), keep.clone());
    app.tap("paywall.buy.lifetime");
    let App { rt, store, .. } = app;
    drop((rt, store));
    let mut app = App::open(FakeStore::app_store(&catalog()).offline(), keep);
    assert!(app.shows("It is yours") && app.shows("You are offline"), "{}", app.text());
    app.with(|fake| fake.set_offline(false));
    app.tap("paywall.again");
    assert!(app.shows("100 coins"), "the coins are for sale again: {}", app.text());
}
