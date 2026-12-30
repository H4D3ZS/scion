//! A store that a test writes. It keeps time on the virtual clock, so a month passes with `advance_clock`.
//!
//! **Every purchase needs an answer that somebody wrote.** Without one it ends as *not executed*, never as bought: a
//! test of a purchase that passes because nobody thought about it proves nothing.
//!
//! It also watches the app. [`FakeStore::faults`] lists what would have cost somebody money: a purchase that was
//! finished before it was written down, one that was made twice because an answer was lost, one that nobody
//! acknowledged in time.
//!
//! What passes here says something about the app and nothing about StoreKit or Play. Its purchases carry
//! [`Environment::Fake`] and no signature, so a server refuses them, and `scion check` refuses an app that ships it. A
//! test that joins an app and its real server signs them itself: [`FakeStore::signed_by`].

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use scion_store_contract::catalog::{Catalog, Line};
use scion_store_contract::access::{Fact, Source, Standing};
use scion_store_contract::{
    Checked, Environment, Item, Loss, Offer, OfferKind, Ownership, Payment, Period, Phase, Price, Product, ProductId, ProductKind, Proof,
    Purchase, PurchaseId, Share, Shop as Which, Stage, Taken, Terms, play,
};

use crate::error::{StoreError, Why};
use crate::ledger::{Granted, MemoryKeep};
use crate::shop::{Event, Events, Later, Order, Shelf, Shop, Wait, now};

/// 1 December 2026. Every fake store starts then.
pub const START_MS: u64 = 1_796_083_200_000;

/// What the store answers to the next purchase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// It is bought.
    Buys,
    /// The customer closes the sheet.
    Cancels,
    /// A parent has to say yes: [`FakeStore::approve`], or nothing at all.
    AsksAParent,
    /// No answer comes. The purchase went through, or it did not.
    SaysNothing {
        /// Whether it went through.
        bought: bool,
    },
    /// It is bought, and its signature is not right.
    SignsBadly,
    /// It ends in this.
    Fails(StoreError),
}

#[derive(Clone, Debug)]
struct Plan {
    line: PurchaseId,
    product: ProductId,
    until: u64,
    standing: Standing,
    grace_until: Option<u64>,
    renews: bool,
}

type Sign = Rc<dyn Fn(&Purchase) -> Proof>;

#[derive(Default)]
struct World {
    /// The world its purchases say they are from, if not the fake one.
    environment: Option<Environment>,
    sign: Option<Sign>,
    lines: Vec<Line>,
    products: Vec<Product>,
    missing: BTreeSet<ProductId>,
    answers: VecDeque<Answer>,
    always: Option<Answer>,
    purchases: Vec<Purchase>,
    settled: BTreeSet<PurchaseId>,
    plans: Vec<Plan>,
    waiting: Vec<(ProductId, Order)>,
    events: VecDeque<Event>,
    readers: Vec<Waker>,
    charges: BTreeMap<ProductId, usize>,
    /// Purchases without an answer that the app has not asked about.
    unasked: BTreeSet<ProductId>,
    faults: Vec<String>,
    keep: Option<MemoryKeep>,
    grace: Option<Period>,
    is_offline: bool,
    /// What was bought later than this has not reached the phone.
    offline_since: Option<u64>,
    is_silent: bool,
    is_test: Option<bool>,
    breaks_events: bool,
    is_slow: bool,
    is_paying: bool,
    is_repeating: bool,
    refuses_to_settle: usize,
    next: u64,
}

/// The fake store. Its clones are the same one, so it outlives an app that "crashed".
#[derive(Clone)]
pub struct FakeStore {
    shop: Which,
    world: Rc<RefCell<World>>,
    /// The time before this run of the app, and the last one seen in it. The clock of a new run starts at nothing.
    clock: Rc<Cell<(u64, u64)>>,
}

impl FakeStore {
    /// One that behaves as the App Store does: no transaction before a parent has said yes, and a list of what is
    /// owned that cannot report an error.
    #[must_use]
    pub fn app_store(catalog: &Catalog) -> Self {
        Self::new(Which::AppStore, catalog)
    }

    /// One that behaves as Google Play does: a purchase that waits has a token already, consumables have to be used
    /// up, and what nobody acknowledges in time is paid back.
    #[must_use]
    pub fn play(catalog: &Catalog) -> Self {
        Self::new(Which::Play, catalog)
    }

    fn new(shop: Which, catalog: &Catalog) -> Self {
        let products = catalog.lines().iter().zip(1_u64..).map(|(line, number)| product(shop, line, number * 5_000_000 - 10_000)).collect();
        let world = World { lines: catalog.lines().to_vec(), products, is_paying: true, ..World::default() };
        Self { shop, world: Rc::new(RefCell::new(world)), clock: Rc::default() }
    }

    /// Answers the next purchase. Several are taken in order.
    #[must_use]
    pub fn answers(self, answer: Answer) -> Self {
        self.answer(answer);
        self
    }

    /// [`Self::answers`], later.
    pub fn answer(&self, answer: Answer) {
        self.world.borrow_mut().answers.push_back(answer);
    }

    /// Answers every purchase that has no answer of its own, for an app that somebody plays with.
    #[must_use]
    pub fn always(self, answer: Answer) -> Self {
        self.world.borrow_mut().always = Some(answer);
        self
    }

    /// Gives a product this name and price, such as a long one.
    #[must_use]
    pub fn priced(self, id: &str, name: &str, display: &str, micros: u64) -> Self {
        for product in self.world.borrow_mut().products.iter_mut().filter(|product| product.id.as_str() == id) {
            name.clone_into(&mut product.name);
            product.price = Price::from_micros(display, micros, "USD");
        }
        self
    }

    /// Does not have this product.
    #[must_use]
    pub fn without(self, id: &str) -> Self {
        self.world.borrow_mut().missing.insert(id.into());
        self
    }

    /// Says that its purchases are from `environment`, and has `sign` make the proof for each one that leaves it. For a test
    /// in which the app's real server checks them, against a certificate of the test's own.
    #[must_use]
    pub fn signed_by(self, environment: Environment, sign: impl Fn(&Purchase) -> Proof + 'static) -> Self {
        let mut world = self.world.borrow_mut();
        world.environment = Some(environment);
        world.sign = Some(Rc::new(sign));
        drop(world);
        self
    }

    /// Counts its purchases from here on. Two customers of one store never have the same number.
    pub fn begin_with(&self, number: u64) {
        self.world.borrow_mut().next = number;
    }

    /// Every purchase as the store has it now, for the part of the store that a server asks. At Play the end of a subscription is in
    /// it too, and which plan it is, as in `pro/yearly`: a phone is told neither.
    #[must_use]
    pub fn purchases(&self) -> Vec<Purchase> {
        self.catch_up();
        let world = self.world.borrow();
        let whole = |purchase: &Purchase| {
            let mut purchase = purchase.clone();
            if let Some(plan) = world.plans.iter().find(|plan| plan.line == purchase.line) {
                purchase.until = Some(plan.until);
                let name = world.lines.iter().find(|line| line.id == plan.product).and_then(|line| line.base_plan.as_deref());
                if let (Which::Play, Some(name), Some(item)) = (self.shop, name, purchase.items.first_mut()) {
                    item.product = format!("{}/{name}", item.product).as_str().into();
                }
            }
            purchase
        };
        world.purchases.iter().map(whole).collect()
    }

    /// `purchase` as it leaves the store.
    fn sealed(&self, purchase: Purchase) -> Purchase {
        let sign = self.world.borrow().sign.clone();
        match sign {
            Some(sign) => Purchase { proof: sign(&purchase), ..purchase },
            None => purchase,
        }
    }

    /// Checks against this book that a purchase is written down before it is finished.
    #[must_use]
    pub fn watching(self, keep: &MemoryKeep) -> Self {
        self.world.borrow_mut().keep = Some(keep.clone());
        self
    }

    /// Goes on giving service for this long when a payment fails. Without it a failed payment ends access.
    #[must_use]
    pub fn with_grace(self, grace: Period) -> Self {
        self.world.borrow_mut().grace = Some(grace);
        self
    }

    /// Somebody bought `product` this long before the store opened. With `renews` it went on by itself until then, unless
    /// there was no money: [`Self::without_money`].
    #[must_use]
    pub fn bought_before(self, product: &str, ago_ms: u64, renews: bool) -> Self {
        let at = START_MS - ago_ms;
        if self.make_at(at, &Order::new(product), Checked::Verified, Ownership::Purchased).is_some() {
            let mut world = self.world.borrow_mut();
            *world.charges.entry(product.into()).or_default() += 1;
            for plan in world.plans.iter_mut().filter(|plan| plan.product.as_str() == product) {
                plan.renews = renews;
            }
        }
        self
    }

    /// Payments for renewals fail from the start.
    #[must_use]
    pub fn without_money(self) -> Self {
        self.world.borrow_mut().is_paying = false;
        self
    }

    /// Never answers when it is asked for its products.
    #[must_use]
    pub fn slow(self) -> Self {
        self.world.borrow_mut().is_slow = true;
        self
    }

    /// There is no connection from the start.
    #[must_use]
    pub fn offline(self) -> Self {
        let mut world = self.world.borrow_mut();
        (world.is_offline, world.offline_since) = (true, Some(START_MS));
        drop(world);
        self
    }

    /// Whether there is a connection.
    pub fn set_offline(&self, is_offline: bool) {
        let since = is_offline.then(|| self.time());
        let mut world = self.world.borrow_mut();
        (world.is_offline, world.offline_since) = (is_offline, since);
    }

    /// Whether the lists of what is owned and unfinished come back empty, with no error, as Apple's do when
    /// something is wrong.
    pub fn set_silent(&self, is_silent: bool) {
        self.world.borrow_mut().is_silent = is_silent;
    }

    /// Whether it says that this copy of the app is for tests, or nothing about it.
    pub fn set_test(&self, is_test: Option<bool>) {
        self.world.borrow_mut().is_test = is_test;
    }

    /// Whether everything is said twice, and what the sheet answered also comes as an event.
    pub fn set_repeating(&self, is_repeating: bool) {
        self.world.borrow_mut().is_repeating = is_repeating;
    }

    /// Refuses to be told of the next `times` purchases that were delivered.
    pub fn refuse_to_settle(&self, times: usize) {
        self.world.borrow_mut().refuses_to_settle = times;
    }

    /// The parent says yes, or the cash is paid.
    pub fn approve(&self, product: &str) {
        self.catch_up();
        let waiting = {
            let mut world = self.world.borrow_mut();
            let at = world.waiting.iter().position(|(id, _)| id.as_str() == product);
            at.map(|at| world.waiting.remove(at))
        };
        let Some((id, order)) = waiting else { return };
        let bought = if self.shop == Which::Play {
            let mut world = self.world.borrow_mut();
            let at = self.time();
            let store_id = self.store_id(&world, &id);
            let found = world.purchases.iter_mut().find(|p| p.stage == Stage::Pending && p.product() == Some(&store_id));
            let bought = found.map(|purchase| {
                (purchase.stage, purchase.signed_at, purchase.bought_at) = (Stage::Bought, at, at);
                purchase.clone()
            });
            if bought.is_some() {
                *world.charges.entry(id).or_default() += 1;
            }
            bought
        } else {
            self.charge(&order, Checked::Verified)
        };
        if let Some(bought) = bought {
            self.tell(Event::Purchase(bought));
        }
    }

    /// The parent says no. Apple tells nobody. Play takes the purchase off its list.
    pub fn decline(&self, product: &str) {
        let mut world = self.world.borrow_mut();
        let id = self.store_id(&world, &product.into());
        world.waiting.retain(|(waiting, _)| waiting.as_str() != product);
        world.purchases.retain(|purchase| purchase.stage != Stage::Pending || purchase.product() != Some(&id));
    }

    /// Somebody buys it on another device.
    pub fn buy_elsewhere(&self, product: &str) {
        self.catch_up();
        if let Some(purchase) = self.charge(&Order::new(product), Checked::Verified) {
            self.tell(Event::Purchase(purchase));
        }
    }

    /// The family shares it.
    pub fn share(&self, product: &str) {
        self.catch_up();
        let shared = self.make(&Order::new(product), Checked::Verified, Ownership::FamilyShared);
        if let Some(purchase) = shared {
            self.tell(Event::Purchase(purchase));
        }
    }

    /// The money for the last purchase of `product` goes back, all of it or a part. At Play the phone hears nothing of it.
    pub fn refund(&self, product: &str, share: Share) {
        self.take_back(product, Loss::Refund, share);
    }

    /// What nobody has listened to is never said. A store does not repeat what happened while the app was closed.
    pub fn forget_events(&self) {
        self.catch_up();
        self.world.borrow_mut().events.clear();
    }

    /// The stream of events ends with an error, once.
    pub fn break_events(&self) {
        let readers = {
            let mut world = self.world.borrow_mut();
            world.breaks_events = true;
            std::mem::take(&mut world.readers)
        };
        readers.into_iter().for_each(Waker::wake);
    }

    /// The customer moves to a bundle that has `product` in it. Apple says "revoked", with reason 2, and sends the
    /// replacement a moment later: [`Self::buy_elsewhere`].
    pub fn upgrade_into_bundle(&self, product: &str) {
        self.take_back(product, Loss::Upgrade, Share::Whole);
    }

    fn take_back(&self, product: &str, loss: Loss, share: Share) {
        self.catch_up();
        let at = self.time();
        let taken = {
            let mut world = self.world.borrow_mut();
            let id = self.store_id(&world, &product.into());
            let last = world.purchases.iter_mut().rev().find(|purchase| purchase.product() == Some(&id));
            let taken = last.map(|purchase| {
                (purchase.taken, purchase.signed_at) = (Some(Taken { at, loss, share }), at);
                purchase.clone()
            });
            if let Some(purchase) = &taken
                && purchase.is_taken()
                && share == Share::Whole
            {
                let of = |plan: &&mut Plan| plan.line == purchase.line;
                for plan in world.plans.iter_mut().filter(of) {
                    (plan.standing, plan.renews) = (Standing::Revoked, false);
                }
            }
            taken
        };
        // Play stops to list it, and tells only a server.
        if let Some(purchase) = taken.filter(|_| self.shop == Which::AppStore) {
            self.tell(Event::Purchase(purchase));
        }
    }

    /// Payments for renewals fail from now on.
    pub fn fail_payments(&self) {
        self.catch_up();
        self.world.borrow_mut().is_paying = false;
    }

    /// The customer repairs the payment. What failed is charged at once.
    pub fn repair_payment(&self) {
        self.catch_up();
        let due: Vec<Plan> = {
            let mut world = self.world.borrow_mut();
            world.is_paying = true;
            let is_due = |plan: &&Plan| matches!(plan.standing, Standing::Grace | Standing::Retry);
            world.plans.iter().filter(is_due).cloned().collect()
        };
        for plan in due {
            // Within grace the old rhythm goes on. After it a new period starts.
            let from = if plan.standing == Standing::Grace { plan.until } else { self.time() };
            self.renew(&plan, from);
        }
    }

    /// The customer stops the renewal of `product`. It stays open until its date.
    pub fn cancel_renewal(&self, product: &str) {
        self.catch_up();
        for plan in self.world.borrow_mut().plans.iter_mut().filter(|plan| plan.product.as_str() == product) {
            plan.renews = false;
        }
        for fact in self.facts() {
            self.tell(Event::Status(fact));
        }
    }

    /// Somebody taps `product` in the App Store.
    pub fn ask_for(&self, product: &str) {
        let id = self.store_id(&self.world.borrow(), &product.into());
        self.tell(Event::Asked(id));
    }

    /// How often somebody was charged for `product`.
    #[must_use]
    pub fn charges(&self, product: &str) -> usize {
        self.world.borrow().charges.get(&product.into()).copied().unwrap_or(0)
    }

    /// How many of `name`, such as `coins`, everything that was paid and not refunded in full is worth. The balance
    /// of an app that has spent nothing is this.
    #[must_use]
    pub fn worth(&self, name: &str) -> i64 {
        let world = self.world.borrow();
        let is_good = |purchase: &&Purchase| {
            let is_gone = purchase.is_taken() && purchase.taken.is_some_and(|taken| taken.share == Share::Whole);
            purchase.stage == Stage::Bought && !is_gone && !matches!(purchase.checked, Checked::Refused(_))
        };
        let units = |purchase: &Purchase| -> i64 {
            let items = purchase.items.iter().filter_map(|item| Some((world.line_of(self.shop, &item.product)?, item.quantity)));
            items.filter(|(line, _)| line.opens == name).map(|(line, quantity)| i64::from(line.units) * i64::from(quantity)).sum()
        };
        world.purchases.iter().filter(is_good).map(units).sum()
    }

    /// How many purchases nobody has finished.
    #[must_use]
    pub fn unsettled(&self) -> usize {
        let world = self.world.borrow();
        world.purchases.iter().filter(|purchase| purchase.stage != Stage::Pending && !world.settled.contains(&purchase.id)).count()
    }

    /// What the app did that would have cost somebody money.
    #[must_use]
    pub fn faults(&self) -> Vec<String> {
        self.catch_up();
        self.world.borrow().faults.clone()
    }

    fn time(&self) -> u64 {
        let (mut before, last) = self.clock.get();
        let this = scion_core::now_ms();
        if this < last {
            before += last;
        }
        self.clock.set((before, this));
        START_MS + before + this
    }

    fn store_id(&self, world: &World, product: &ProductId) -> ProductId {
        let line = world.lines.iter().find(|line| line.id == *product);
        line.map_or_else(|| product.clone(), |line| if self.shop == Which::Play { line.play.as_str() } else { line.apple.as_str() }.into())
    }

    fn tell(&self, event: Event) {
        let event = match event {
            Event::Purchase(purchase) => Event::Purchase(self.sealed(purchase)),
            event => event,
        };
        let readers = {
            let mut world = self.world.borrow_mut();
            if world.is_repeating {
                world.events.push_back(event.clone());
            }
            world.events.push_back(event);
            std::mem::take(&mut world.readers)
        };
        readers.into_iter().for_each(Waker::wake);
    }

    fn charge(&self, order: &Order, checked: Checked) -> Option<Purchase> {
        let purchase = self.make(order, checked, Ownership::Purchased)?;
        *self.world.borrow_mut().charges.entry(order.product.clone()).or_default() += 1;
        Some(purchase)
    }

    fn make(&self, order: &Order, checked: Checked, ownership: Ownership) -> Option<Purchase> {
        self.make_at(self.time(), order, checked, ownership)
    }

    fn make_at(&self, at: u64, order: &Order, checked: Checked, ownership: Ownership) -> Option<Purchase> {
        let mut world = self.world.borrow_mut();
        let line = world.lines.iter().find(|line| line.id == order.product)?.clone();
        let until = match (line.kind, line.period) {
            (ProductKind::Subscription, Some(period)) => Some(at + period.about_ms()),
            _ => None,
        };
        let purchase = world.record(self.shop, &line, None, at, until, order.quantity, checked, ownership);
        // The store has the name too, and says it each time.
        let account = order.account.as_ref().map(|account| account.as_str().to_owned());
        for known in world.purchases.iter_mut().filter(|known| known.id == purchase.id) {
            known.account.clone_from(&account);
        }
        let purchase = Purchase { account, ..purchase };
        if let Some(until) = until {
            let plan = Plan {
                line: purchase.line.clone(),
                product: line.id.clone(),
                until,
                standing: Standing::Active,
                grace_until: None,
                renews: !line.is_prepaid,
            };
            // One of a group at a time: the new plan takes the place of the one that opened the same.
            let same: Vec<ProductId> = world.lines.iter().filter(|other| other.opens == line.opens).map(|other| other.id.clone()).collect();
            if ownership == Ownership::Purchased {
                world.plans.retain(|plan| !same.contains(&plan.product) || !matches!(plan.standing, Standing::Active));
            }
            world.plans.push(plan);
        }
        Some(purchase)
    }

    fn renew(&self, plan: &Plan, from: u64) {
        let purchase = {
            let mut world = self.world.borrow_mut();
            let Some(line) = world.lines.iter().find(|line| line.id == plan.product).cloned() else { return };
            let until = from + line.period.map_or(0, Period::about_ms);
            for known in world.plans.iter_mut().filter(|known| known.line == plan.line) {
                (known.until, known.standing, known.grace_until) = (until, Standing::Active, None);
            }
            *world.charges.entry(line.id.clone()).or_default() += 1;
            if self.shop == Which::Play {
                // The same purchase goes on, and nobody has to acknowledge it again.
                let found = world.purchases.iter_mut().find(|purchase| purchase.id == plan.line);
                found.map(|purchase| {
                    purchase.signed_at = from;
                    purchase.clone()
                })
            } else {
                Some(world.record(self.shop, &line, Some(plan.line.clone()), from, Some(until), 1, Checked::Verified, Ownership::Purchased))
            }
        };
        if let Some(purchase) = purchase.filter(|_| self.shop == Which::AppStore) {
            self.tell(Event::Purchase(purchase));
        }
    }

    /// Lives through what has happened since anybody looked.
    fn catch_up(&self) {
        let at = self.time();
        loop {
            let due = self.world.borrow().plans.iter().find(|plan| plan.next().is_some_and(|next| next <= at)).cloned();
            let Some(plan) = due else { break };
            let (is_paying, grace) = (self.world.borrow().is_paying, self.world.borrow().grace);
            if plan.standing == Standing::Active && plan.renews && is_paying {
                self.renew(&plan, plan.until);
                continue;
            }
            let (standing, grace_until) = match (plan.standing, plan.renews, grace) {
                (Standing::Active, true, Some(grace)) => (Standing::Grace, Some(plan.until + grace.about_ms())),
                (_, true, _) => (Standing::Retry, None),
                (_, false, _) => (Standing::Expired, None),
            };
            for known in self.world.borrow_mut().plans.iter_mut().filter(|known| known.line == plan.line) {
                (known.standing, known.grace_until) = (standing, grace_until);
            }
            if self.shop == Which::AppStore {
                for fact in self.facts().into_iter().filter(|fact| fact.line == plan.line) {
                    self.tell(Event::Status(fact));
                }
            }
        }
        self.pay_back_what_nobody_acknowledged(at);
    }

    fn pay_back_what_nobody_acknowledged(&self, at: u64) {
        if self.shop != Which::Play {
            return;
        }
        let world = &mut *self.world.borrow_mut();
        for purchase in world.purchases.iter_mut().filter(|purchase| purchase.stage == Stage::Bought && purchase.taken.is_none()) {
            let line = world.lines.iter().find(|line| purchase.product().is_some_and(|product| product.as_str() == line.play));
            let prepaid = line.filter(|line| line.is_prepaid).and_then(|line| line.period);
            let by = play::settle_by(purchase.bought_at, prepaid);
            if by <= at && !world.settled.contains(&purchase.id) {
                purchase.taken = Some(Taken { at: by, loss: Loss::Refund, share: Share::Whole });
                world.faults.push(format!("{:?} was not acknowledged in time, and Play paid it back", purchase.items[0].product));
            }
        }
    }

    fn facts(&self) -> Vec<Fact> {
        let (at, world) = (self.time(), self.world.borrow());
        let fact = |plan: &Plan| {
            let last = world.purchases.iter().rev().find(|purchase| purchase.line == plan.line)?;
            Some(Fact {
                shop: self.shop,
                line: plan.line.clone(),
                purchase: last.id.clone(),
                product: last.product()?.clone(),
                standing: plan.standing,
                until: plan.grace_until.or(Some(plan.until)),
                renews: Some(plan.renews),
                ownership: last.ownership,
                bought_at: last.bought_at,
                said_at: at,
                heard_at: at,
                source: Source::Device,
            })
        };
        world.plans.iter().filter_map(fact).collect()
    }

    /// Notes that the app asked what became of its purchases.
    fn asked<T>(&self, list: impl FnOnce(&World) -> Vec<T>) -> Vec<T> {
        self.catch_up();
        let is_silent = self.world.borrow().is_silent;
        if is_silent {
            return Vec::new();
        }
        let list = list(&self.world.borrow());
        self.world.borrow_mut().unasked.clear();
        list
    }

    fn no_connection<T: 'static>() -> Later<T> {
        now(Err(StoreError::new(Why::Offline, "the fake store is offline")))
    }
}

impl Plan {
    /// When something happens to it next.
    fn next(&self) -> Option<u64> {
        match self.standing {
            Standing::Active => Some(self.until),
            Standing::Grace => self.grace_until,
            _ => None,
        }
    }
}

impl World {
    fn line_of(&self, shop: Which, id: &ProductId) -> Option<&Line> {
        self.lines.iter().find(|line| if shop == Which::Play { line.play == id.as_str() } else { line.apple == id.as_str() })
    }

    #[expect(clippy::too_many_arguments, reason = "the parts of one purchase, in one place")]
    fn record(&mut self, shop: Which, line: &Line, of: Option<PurchaseId>, at: u64, until: Option<u64>, quantity: u32, checked: Checked, ownership: Ownership) -> Purchase {
        self.next += 1;
        let id = PurchaseId::from(format!("fake-{}", self.next));
        let product = if shop == Which::Play { &line.play } else { &line.apple };
        let purchase = Purchase {
            shop,
            environment: self.environment.unwrap_or(Environment::Fake),
            line: of.unwrap_or_else(|| id.clone()),
            id,
            items: vec![Item { product: product.as_str().into(), quantity }],
            kind: Some(line.kind),
            group: (line.kind == ProductKind::Subscription).then(|| line.opens.clone()),
            stage: Stage::Bought,
            bought_at: at,
            until: until.filter(|_| shop == Which::AppStore),
            signed_at: at,
            taken: None,
            ownership,
            account: None,
            is_settled: false,
            proof: Proof::None,
            checked: if shop == Which::Play && checked == Checked::Verified { Checked::Unchecked } else { checked },
        };
        self.purchases.push(purchase.clone());
        purchase
    }
}

fn product(shop: Which, line: &Line, micros: u64) -> Product {
    let price = Price::from_micros(format!("${}.{:02}", micros / 1_000_000, micros / 10_000 % 100), micros, "USD");
    let words = line.id.as_str().replace(['_', '.', '-'], " ");
    let mut name = words.clone();
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    let terms = line.period.filter(|_| line.kind == ProductKind::Subscription).map(|period| {
        let phase = Phase { price: price.clone(), period, times: None, payment: Payment::EachPeriod };
        let token = (shop == Which::Play).then(|| format!("offer-{}", line.id));
        let base = Offer { id: None, base_plan: line.base_plan.clone(), token, kind: OfferKind::BasePlan, phases: vec![phase] };
        let offers = if shop == Which::Play { vec![base] } else { Vec::new() };
        Terms { group: line.opens.clone(), period, offers, is_new_customer: None }
    });
    let description = match line.kind {
        ProductKind::Consumable => format!("{} {}", line.units, line.opens),
        _ => format!("Opens {}", line.opens),
    };
    Product { id: line.id.clone(), kind: line.kind, name, description, price, is_family_shareable: false, terms }
}

impl Shop for FakeStore {
    fn shop(&self) -> Which {
        self.shop
    }

    fn now_ms(&self) -> u64 {
        self.time()
    }

    fn sleep(&self, ms: u64) -> Wait {
        Box::pin(scion_core::sleep_ms(ms))
    }

    fn products(&self, lines: &[Line]) -> Later<Shelf> {
        let world = self.world.borrow();
        if world.is_offline {
            return Self::no_connection();
        }
        if world.is_slow {
            return Box::pin(std::future::pending());
        }
        let mut shelf = Shelf::default();
        for line in lines {
            match world.products.iter().find(|product| product.id == line.id && !world.missing.contains(&product.id)) {
                Some(product) => shelf.products.push(product.clone()),
                None => shelf.missing.push(line.id.clone()),
            }
        }
        now(Ok(shelf))
    }

    fn purchase(&self, line: &Line, order: &Order) -> Later<Purchase> {
        self.catch_up();
        if self.world.borrow().is_offline {
            return Self::no_connection();
        }
        let answer = {
            let mut world = self.world.borrow_mut();
            if world.unasked.remove(&line.id) {
                world.faults.push(format!("{:?} was bought again, and nobody had asked what became of the last time", line.id));
            }
            let always = world.always.clone();
            world.answers.pop_front().or(always)
        };
        let failed = |why, text: &str| now(Err(StoreError::new(why, text)));
        let nothing = || failed(Why::NotForSale, "the fake store does not sell that");
        let is_repeating = self.world.borrow().is_repeating;
        match answer {
            None => failed(Why::Unscripted, "the test does not say how this purchase ends"),
            Some(Answer::Cancels) => failed(Why::Cancelled, "the customer closed the sheet"),
            Some(Answer::Fails(error)) => now(Err(error)),
            Some(Answer::Buys) => match self.charge(order, Checked::Verified) {
                Some(purchase) => {
                    if is_repeating {
                        self.tell(Event::Purchase(purchase.clone()));
                    }
                    now(Ok(self.sealed(purchase)))
                }
                None => nothing(),
            },
            Some(Answer::SignsBadly) => self.charge(order, Checked::Refused("invalid signature".to_owned())).map_or_else(nothing, |p| now(Ok(self.sealed(p)))),
            Some(Answer::SaysNothing { bought }) => {
                if bought {
                    let _ = self.charge(order, Checked::Verified);
                }
                self.world.borrow_mut().unasked.insert(line.id.clone());
                failed(Why::NoAnswer, "no answer came")
            }
            Some(Answer::AsksAParent) => {
                self.world.borrow_mut().waiting.push((line.id.clone(), order.clone()));
                if self.shop == Which::AppStore {
                    return failed(Why::Waiting, "somebody has to say yes");
                }
                let Some(purchase) = self.make(order, Checked::Unchecked, Ownership::Purchased) else { return nothing() };
                let mut world = self.world.borrow_mut();
                for known in world.purchases.iter_mut().filter(|known| known.id == purchase.id) {
                    known.stage = Stage::Pending;
                }
                drop(world);
                now(Ok(self.sealed(Purchase { stage: Stage::Pending, ..purchase })))
            }
        }
    }

    fn unfinished(&self) -> Later<Vec<Purchase>> {
        if self.shop == Which::Play {
            // Play has no such list. What it owes is in the other one, not acknowledged.
            return now(Ok(Vec::new()));
        }
        let unfinished = self.asked(|world| {
            let is_here = |purchase: &&Purchase| world.offline_since.is_none_or(|since| purchase.bought_at <= since);
            world.purchases.iter().filter(is_here).filter(|purchase| !world.settled.contains(&purchase.id)).cloned().collect()
        });
        now(Ok(unfinished.into_iter().map(|purchase| self.sealed(purchase)).collect()))
    }

    fn owned(&self) -> Later<Vec<Purchase>> {
        let is_offline = self.world.borrow().is_offline;
        if is_offline && self.shop == Which::Play {
            return Self::no_connection();
        }
        let owned = self.asked(|world| {
            if is_offline {
                return Vec::new();
            }
            let is_owned = |purchase: &&Purchase| {
                let plan = world.plans.iter().find(|plan| plan.line == purchase.line);
                let is_last = world.purchases.iter().rev().find(|other| other.line == purchase.line).is_some_and(|last| last.id == purchase.id);
                match purchase.kind {
                    _ if purchase.taken.is_some_and(|taken| taken.share == Share::Whole) => false,
                    Some(ProductKind::Subscription) => {
                        is_last && (purchase.stage == Stage::Pending || plan.is_some_and(|plan| matches!(plan.standing, Standing::Active | Standing::Grace)))
                    }
                    // Used up, it is gone.
                    Some(ProductKind::Consumable) => self.shop == Which::Play && !world.settled.contains(&purchase.id),
                    _ => true,
                }
            };
            let owned = world.purchases.iter().filter(is_owned).cloned();
            // Apple's list does not say whether somebody finished it. The adapter reads all of it as finished.
            let is_settled = |purchase: &Purchase| self.shop == Which::AppStore || world.settled.contains(&purchase.id);
            owned.map(|purchase| Purchase { is_settled: is_settled(&purchase), ..purchase }).collect()
        });
        now(Ok(owned.into_iter().map(|purchase| self.sealed(purchase)).collect()))
    }

    fn is_test(&self) -> Later<Option<bool>> {
        now(Ok(self.world.borrow().is_test))
    }

    fn refunded(&self) -> Later<Vec<Purchase>> {
        if self.shop == Which::Play || self.world.borrow().is_offline {
            return now(Ok(Vec::new()));
        }
        let refunded = self.asked(|world| world.purchases.iter().filter(|purchase| purchase.is_taken()).cloned().collect());
        now(Ok(refunded.into_iter().map(|purchase| self.sealed(Purchase { is_settled: true, ..purchase })).collect()))
    }

    fn statuses(&self, _: &[String]) -> Later<Vec<Fact>> {
        self.catch_up();
        if self.world.borrow().is_offline {
            return Self::no_connection();
        }
        // Play tells a phone nothing of the kind.
        now(Ok(if self.shop == Which::Play { Vec::new() } else { self.facts() }))
    }

    fn settle(&self, granted: &Granted) -> Later<()> {
        let mut world = self.world.borrow_mut();
        let Some(purchase) = world.purchases.iter().find(|purchase| purchase.id == *granted.id()).cloned() else {
            return now(Err(StoreError::new(Why::NotFound, "no such purchase")));
        };
        if world.keep.as_ref().is_some_and(|keep| !keep.has(&purchase)) {
            world.faults.push(format!("{:?} was finished before it was written down", granted.id()));
        }
        if purchase.stage == Stage::Pending || matches!(purchase.checked, Checked::Refused(_)) {
            world.faults.push(format!("{:?} was finished, and it was not paid or not genuine", granted.id()));
        }
        if world.is_offline || world.refuses_to_settle > 0 {
            world.refuses_to_settle = world.refuses_to_settle.saturating_sub(1);
            return Self::no_connection();
        }
        world.settled.insert(granted.id().clone());
        now(Ok(()))
    }

    fn restore(&self) -> Later<Vec<Purchase>> {
        if self.world.borrow().is_offline {
            return Self::no_connection();
        }
        self.owned()
    }

    fn events(&self) -> Box<dyn Events> {
        Box::new(Listener { store: self.clone(), timer: None })
    }
}

/// Reads the events, and wakes up when a subscription renews.
struct Listener {
    store: FakeStore,
    timer: Option<(u64, Wait)>,
}

impl Events for Listener {
    fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Event, StoreError>>> {
        loop {
            self.store.catch_up();
            let next = {
                let mut world = self.store.world.borrow_mut();
                if std::mem::take(&mut world.breaks_events) {
                    return Poll::Ready(Some(Err(StoreError::new(Why::NoAnswer, "the stream broke"))));
                }
                if !world.is_offline
                    && let Some(event) = world.events.pop_front()
                {
                    return Poll::Ready(Some(Ok(event)));
                }
                world.readers.push(cx.waker().clone());
                world.plans.iter().filter_map(Plan::next).min()
            };
            let Some(next) = next else { return Poll::Pending };
            if self.timer.as_ref().is_none_or(|(at, _)| *at != next) {
                self.timer = Some((next, self.store.sleep(next.saturating_sub(self.store.time()))));
            }
            let is_due = self.timer.as_mut().is_some_and(|(_, timer)| timer.as_mut().poll(cx).is_ready());
            if !is_due {
                return Poll::Pending;
            }
            self.timer = None;
        }
    }
}
