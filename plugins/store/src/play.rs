//! Google Play as a [`Shop`]. It translates and decides nothing.

use std::task::{Context, Poll};

use scion_plugin_play_billing::{self as billing, Flow, PlayBilling, PlayPurchase, Replacement};
use scion_store_contract::catalog::Line;
use scion_store_contract::{ProductKind, Purchase, Shop as Which};

use crate::error::{StoreError, Why};
use crate::ledger::Granted;
use crate::shop::{Event, Events, Later, Move, OfferChoice, Order, Shelf, Shop, now};

/// Google Play, over its billing library.
#[derive(Clone)]
pub struct Play {
    billing: PlayBilling,
}

impl Default for Play {
    fn default() -> Self {
        Self::over(PlayBilling::connect())
    }
}

impl Play {
    /// Play over this library, for what only Play has, or for a test.
    #[must_use]
    pub const fn over(billing: PlayBilling) -> Self {
        Self { billing }
    }

    fn owned_now(&self) -> Later<Vec<Purchase>> {
        let (reply, at) = (self.billing.owned(), self.now_ms());
        Box::pin(async move { Ok(purchases(reply.await?, at)) })
    }
}

/// One that says nothing about how far it is does not count. It is asked for again.
fn purchases(theirs: Vec<PlayPurchase>, at: u64) -> Vec<Purchase> {
    theirs.into_iter().filter_map(|purchase| purchase.into_purchase(None, at).ok()).collect()
}

impl Shop for Play {
    fn shop(&self) -> Which {
        Which::Play
    }

    fn products(&self, lines: &[Line]) -> Later<Shelf> {
        let (billing, lines) = (self.billing.clone(), lines.to_vec());
        Box::pin(async move {
            // Two plans of one product are two lines and one id.
            let ids = |is_subscription: bool| {
                let of_kind = lines.iter().filter(|line| (line.kind == ProductKind::Subscription) == is_subscription);
                let mut ids: Vec<&str> = of_kind.map(|line| line.play.as_str()).collect();
                ids.sort_unstable();
                ids.dedup();
                ids
            };
            let found = billing.products(&ids(false), &ids(true)).await?.products;
            let mut shelf = Shelf::default();
            for line in &lines {
                let theirs = found.iter().find(|product| product["id"].as_str() == Some(&line.play));
                match theirs.map(|theirs| billing::product(theirs, line.id.clone(), line.kind, line.base_plan.as_deref())) {
                    Some(Ok(product)) => shelf.products.push(product),
                    Some(Err(_)) | None => shelf.missing.push(line.id.clone()),
                }
            }
            Ok(shelf)
        })
    }

    fn purchase(&self, line: &Line, order: &Order) -> Later<Purchase> {
        let offer_token = match &order.offer {
            None => None,
            Some(OfferChoice::Play(token)) => Some(token.clone()),
            Some(_) => return now(Err(StoreError::new(Why::Unsupported, "that is an offer of the App Store"))),
        };
        if order.quantity > 1 {
            return now(Err(StoreError::new(Why::Unsupported, "at Play the customer chooses how many")));
        }
        let mode = |how| match how {
            Move::WithTime => Replacement::WithTimeProration,
            Move::PayTheDifference => Replacement::ChargeProratedPrice,
            Move::PayInFull => Replacement::ChargeFullPrice,
            Move::AtRenewal => Replacement::Deferred,
        };
        // Called now and not when it is polled: the screen belongs to this tap.
        let reply = self.billing.purchase(&Flow {
            product: line.play.clone(),
            is_subscription: line.kind == ProductKind::Subscription,
            base_plan: line.base_plan.clone(),
            offer_token,
            account: order.account.as_ref().map(|account| account.as_str().to_owned()),
            replaces: order.replaces.as_ref().map(|(purchase, how)| (purchase.as_str().to_owned(), mode(*how))),
        });
        let (id, at) = (line.play.clone(), self.now_ms());
        let old = order.replaces.as_ref().map(|(purchase, _)| purchase.clone());
        Box::pin(async move {
            let all = purchases(reply.await?, at);
            // Something from another device can come along. The events have it too. A change at the renewal comes with a new
            // token and **the old product** until then.
            let is_ours = |purchase: &Purchase| purchase.items.iter().any(|item| item.product.as_str() == id);
            let is_change = |purchase: &Purchase| old.as_ref().is_some_and(|old| purchase.id != *old);
            let at = all.iter().position(is_ours).or_else(|| all.iter().position(is_change));
            let ours = at.and_then(|at| all.into_iter().nth(at));
            ours.ok_or_else(|| StoreError::new(Why::NoAnswer, "Play named another purchase"))
        })
    }

    /// Play has no such list. What it is owed is in [`Shop::owned`], not acknowledged.
    fn unfinished(&self) -> Later<Vec<Purchase>> {
        now(Ok(Vec::new()))
    }

    fn owned(&self) -> Later<Vec<Purchase>> {
        self.owned_now()
    }

    fn settle(&self, granted: &Granted) -> Later<()> {
        let token = granted.id().as_str();
        let reply = if granted.is_consumed() { self.billing.consume(token) } else { self.billing.acknowledge(token) };
        Box::pin(async move { Ok(reply.await?) })
    }

    /// The same as looking: Play needs no button for it, and an app that has one does no harm.
    fn restore(&self) -> Later<Vec<Purchase>> {
        self.owned_now()
    }

    fn events(&self) -> Box<dyn Events> {
        Box::new(Listener { events: self.billing.events(), waiting: Vec::new() })
    }

    fn manage(&self, line: Option<&Line>) -> Later<()> {
        let reply = self.billing.manage(line.map(|line| line.play.as_str()));
        Box::pin(async move { Ok(reply.await?) })
    }
}

struct Listener {
    events: billing::Events<Vec<PlayPurchase>>,
    waiting: Vec<Purchase>,
}

impl Events for Listener {
    fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Event, StoreError>>> {
        loop {
            if let Some(purchase) = self.waiting.pop() {
                return Poll::Ready(Some(Ok(Event::Purchase(purchase))));
            }
            match std::task::ready!(std::pin::pin!(self.events.next()).poll(cx)) {
                None => return Poll::Ready(None),
                Some(Err(failure)) => return Poll::Ready(Some(Err(failure.into()))),
                Some(Ok(theirs)) => {
                    self.waiting = purchases(theirs, Play::default().now_ms());
                    self.waiting.reverse();
                }
            }
        }
    }
}
