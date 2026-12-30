//! The paywall in each of its states, over a fake store that was brought there. Debug builds only.

use std::rc::Rc;

use scion::prelude::*;
use scion_plugin_store::{Answer, Catalog, FakeStore, MemoryKeep, Paywall, Period, Setup, Store, StoreError, Unit, Why};

use crate::catalog;

const DAY: u64 = 86_400_000;

/// A fake store in which everything can be bought, for a desktop.
#[must_use]
pub fn playing() -> Setup {
    over(FakeStore::app_store(&catalog()).always(Answer::Buys))
}

fn over(fake: FakeStore) -> Setup {
    let keep = MemoryKeep::default();
    Setup { shop: Some(Rc::new(fake.watching(&keep))), keep: Some(Rc::new(keep)), ..Setup::default() }
}

/// What a paywall can have to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The store has not answered yet.
    Loading,
    /// It has nothing.
    Empty,
    /// There is no connection.
    Offline,
    /// This device may not buy.
    Restricted,
    /// Everything is for sale.
    Selling,
    /// One product is missing, and the others have the longest names and prices.
    Long,
    /// A parent was asked.
    Waiting,
    /// The last answer was lost.
    Unclear,
    /// The store said no.
    Refused,
    /// They have it, and it renews.
    Subscribed,
    /// They have it for good.
    Owned,
    /// A payment failed, and there is time.
    Grace,
    /// A payment failed, and the time is over.
    Unpaid,
    /// It ended.
    Expired,
}

impl State {
    /// Every one.
    pub const ALL: [Self; 14] = [
        Self::Loading, Self::Empty, Self::Offline, Self::Restricted, Self::Selling, Self::Long, Self::Waiting, Self::Unclear, Self::Refused,
        Self::Subscribed, Self::Owned, Self::Grace, Self::Unpaid, Self::Expired,
    ];

    /// Its name in the address.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::Empty => "empty",
            Self::Offline => "offline",
            Self::Restricted => "restricted",
            Self::Selling => "selling",
            Self::Long => "long",
            Self::Waiting => "waiting",
            Self::Unclear => "unclear",
            Self::Refused => "refused",
            Self::Subscribed => "subscribed",
            Self::Owned => "owned",
            Self::Grace => "grace",
            Self::Unpaid => "unpaid",
            Self::Expired => "expired",
        }
    }

    /// What kind of screen `scion verify` has to expect.
    #[must_use]
    pub const fn kind(self) -> ScreenState {
        match self {
            Self::Loading => ScreenState::Loading,
            Self::Empty => ScreenState::Empty,
            Self::Offline | Self::Restricted => ScreenState::Error,
            _ => ScreenState::Content,
        }
    }

    /// The store that is in this state, and what somebody tapped to bring it there.
    #[must_use]
    pub fn store(self) -> (FakeStore, Option<&'static str>) {
        let catalog: Catalog = catalog();
        let fake = FakeStore::app_store(&catalog);
        let month = || FakeStore::app_store(&catalog).without_money().bought_before("pro_monthly", 31 * DAY, true);
        match self {
            Self::Loading => (fake.slow(), None),
            Self::Empty => (catalog.lines().iter().fold(fake, |fake, line| fake.without(line.id.as_str())), None),
            Self::Offline => (fake.offline(), None),
            Self::Restricted => (fake.answers(Answer::Fails(StoreError::new(Why::PaymentsRestricted, "Screen Time"))), Some("lifetime")),
            Self::Selling => (fake, None),
            Self::Long => {
                let fake = fake.without("pro_monthly").priced("pro_yearly", "Jahresabonnement für die ganze Familie und alle Geräte", "US$ 1,299.99", 1_299_990_000);
                (fake.priced("lifetime", "Einmalzahlung ohne Verlängerung", "CHF 12’999.00", 12_999_000_000), None)
            }
            Self::Waiting => (fake.answers(Answer::AsksAParent), Some("lifetime")),
            Self::Unclear => (fake.answers(Answer::SaysNothing { bought: false }), Some("pro_yearly")),
            Self::Refused => (fake.answers(Answer::Fails(StoreError::new(Why::Rejected("offer".to_owned()), "the offer is over"))), Some("pro_yearly")),
            Self::Subscribed => (fake.bought_before("pro_yearly", 20 * DAY, true), None),
            Self::Owned => (fake.bought_before("lifetime", 20 * DAY, false), None),
            Self::Grace => (month().with_grace(Period::new(16, Unit::Day)), None),
            Self::Unpaid => (month(), None),
            Self::Expired => (fake.bought_before("pro_monthly", 40 * DAY, false), None),
        }
    }

    /// The screen.
    pub(crate) fn screen(self, cx: &mut UiContext<'_>) {
        let theme = Preset::Shadcn.resolve(cx);
        let (fake, tapped) = self.store();
        let store = Store::open_with(cx, catalog(), over(fake));
        if let Some(product) = tapped {
            store.buy(product);
        }
        PageScaffold::new(theme).mount(cx, move |cx| {
            app_bar(cx, "Paywall", theme);
            Paywall::new("pro", theme).title("Everything in Pro").feature("Unlimited projects").link("Terms of use", || {}).link("Privacy policy", || {}).mount(cx, &store);
        });
    }
}
