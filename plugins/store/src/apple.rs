//! The App Store as a [`Shop`]. It translates and decides nothing.

use std::task::{Context, Poll};

use scion_plugin_storekit2::{self as storekit, ApplyOffer, Signed, Storekit2};
use scion_store_contract::catalog::Line;
use scion_store_contract::access::{Fact, Source};
use scion_store_contract::{Purchase, PurchaseId, Shop as Which, apple};

use crate::error::{StoreError, Why};
use crate::ledger::Granted;
use crate::shop::{Event, Events, Later, OfferChoice, Order, Shelf, Shop, now};

/// The App Store, over StoreKit 2.
#[derive(Clone)]
pub struct AppStore {
    kit: Storekit2,
}

impl Default for AppStore {
    fn default() -> Self {
        Self::over(Storekit2::connect())
    }
}

impl AppStore {
    /// The App Store over this StoreKit, for what only Apple has, or for a test.
    #[must_use]
    pub const fn over(kit: Storekit2) -> Self {
        Self { kit }
    }
}

/// `signed` as purchases. One that cannot be read is left where it is: it was not finished, so it comes again.
fn purchases(signed: Vec<Signed>, is_settled: bool) -> Vec<Purchase> {
    let purchase = |signed: Signed| signed.into_purchase().ok().map(|purchase| Purchase { is_settled, ..purchase });
    signed.into_iter().filter_map(purchase).collect()
}

/// `None` also for one that StoreKit does not believe: it says nothing.
fn fact(status: storekit::Status, at: u64) -> Option<Fact> {
    if status.refused.is_some() {
        return None;
    }
    apple::status(status.state, status.transaction, &status.renewal, at, Source::Device).ok()
}

impl Shop for AppStore {
    fn shop(&self) -> Which {
        Which::AppStore
    }

    fn products(&self, lines: &[Line]) -> Later<Shelf> {
        let (kit, lines) = (self.kit.clone(), lines.to_vec());
        Box::pin(async move {
            let ids: Vec<&str> = lines.iter().map(|line| line.apple.as_str()).collect();
            let found = kit.products(&ids).await?;
            let mut shelf = Shelf::default();
            for line in lines {
                let theirs = found.iter().find(|product| product["id"].as_str() == Some(&line.apple));
                match theirs.map(|theirs| storekit::product(theirs, line.id.clone(), line.kind)) {
                    Some(Ok(product)) => shelf.products.push(product),
                    Some(Err(_)) | None => shelf.missing.push(line.id),
                }
            }
            Ok(shelf)
        })
    }

    fn purchase(&self, line: &Line, order: &Order) -> Later<Purchase> {
        let offer = match &order.offer {
            None => None,
            Some(OfferChoice::Promotional { id, jws }) => Some(ApplyOffer::Promotional { id, jws }),
            Some(OfferChoice::Introductory { jws }) => Some(ApplyOffer::Introductory { jws }),
            Some(OfferChoice::WinBack(id)) => Some(ApplyOffer::WinBack { id }),
            Some(OfferChoice::Play(_)) => return now(Err(StoreError::new(Why::Unsupported, "that is an offer of Google Play"))),
        };
        if order.replaces.is_some() {
            return now(Err(StoreError::new(Why::Unsupported, "Apple moves somebody inside a group by itself; buy the other product")));
        }
        let account = order.account.as_ref().map(|account| account.as_str());
        // Called now and not when it is polled: the sheet belongs to this tap.
        let reply = self.kit.purchase(&line.apple, order.quantity.max(1), account, offer);
        Box::pin(async move { Ok(reply.await?.into_purchase()?) })
    }

    fn unfinished(&self) -> Later<Vec<Purchase>> {
        let reply = self.kit.unfinished();
        Box::pin(async move { Ok(purchases(reply.await?, false)) })
    }

    fn owned(&self) -> Later<Vec<Purchase>> {
        let reply = self.kit.owned();
        // What is not finished is in the other list too.
        Box::pin(async move { Ok(purchases(reply.await?, true)) })
    }

    fn refunded(&self) -> Later<Vec<Purchase>> {
        let reply = self.kit.refunded();
        // Whoever has not finished one finds it in the other list.
        Box::pin(async move { Ok(purchases(reply.await?, true)) })
    }

    fn is_test(&self) -> Later<Option<bool>> {
        let reply = self.kit.is_test();
        Box::pin(async move { Ok(reply.await?) })
    }

    fn statuses(&self, groups: &[String]) -> Later<Vec<Fact>> {
        if groups.is_empty() {
            return now(Ok(Vec::new()));
        }
        let (reply, at) = (self.kit.statuses(groups), self.now_ms());
        Box::pin(async move { Ok(reply.await?.into_iter().filter_map(|status| fact(status, at)).collect()) })
    }

    fn settle(&self, granted: &Granted) -> Later<()> {
        let reply = self.kit.finish(granted.id().as_str());
        Box::pin(async move { Ok(reply.await?) })
    }

    fn restore(&self) -> Later<Vec<Purchase>> {
        let reply = self.kit.restore();
        Box::pin(async move { Ok(purchases(reply.await?, true)) })
    }

    fn events(&self) -> Box<dyn Events> {
        Box::new(Listener(self.kit.events()))
    }

    fn manage(&self, line: Option<&Line>) -> Later<()> {
        // The group is Apple's own id, which `scion.toml` does not have. Its screen for all of them has it too.
        let _ = line;
        let reply = self.kit.manage(None);
        Box::pin(async move { Ok(reply.await?) })
    }

    fn request_refund(&self, purchase: &PurchaseId) -> Later<()> {
        let reply = self.kit.refund(purchase.as_str());
        Box::pin(async move { Ok(reply.await?) })
    }

    fn redeem_code(&self) -> Later<()> {
        let reply = self.kit.redeem();
        Box::pin(async move { Ok(reply.await?) })
    }
}

struct Listener(storekit::Events<storekit::Event>);

impl Events for Listener {
    fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Event, StoreError>>> {
        loop {
            let next = std::task::ready!(std::pin::pin!(self.0.next()).poll(cx));
            let event = match next {
                None => return Poll::Ready(None),
                Some(Err(failure)) => return Poll::Ready(Some(Err(failure.into()))),
                Some(Ok(event)) => event,
            };
            let ours = match event {
                storekit::Event::Transaction(signed) => signed.into_purchase().ok().map(Event::Purchase),
                storekit::Event::Status(status) => fact(*status, AppStore::default().now_ms()).map(Event::Status),
                storekit::Event::Storefront => Some(Event::PricesChanged),
                storekit::Event::Intent(product) => Some(Event::Asked(product)),
                storekit::Event::Unreadable(_) | storekit::Event::Other(_) => None,
            };
            if let Some(ours) = ours {
                return Poll::Ready(Some(Ok(ours)));
            }
        }
    }
}
