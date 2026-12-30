//! When to ask the store, whom to believe, and when to finish.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::future::poll_fn;
use std::rc::Rc;
use std::task::Poll;

use scion_core::{Bloc, Effect, LifecycleEvent, Signal, UiContext};
use scion_store_contract::catalog::{Catalog, Line};
use scion_store_contract::access::{Entitlement, Fact, Source};
use scion_store_contract::claim::{Act, Ask, Claim, Held, MOST_NAMES, Refusal, Spend};
use scion_store_contract::tally::key;
use scion_store_contract::{Checked, Environment, Product, ProductId, ProductKind, Purchase, Shop as Which};

use crate::error::{StoreError, Why};
use crate::jobs::Jobs;
use crate::ledger::{At, Granted, Keep, Ledger, Open, SecureKeep, Step, is_paid};
use crate::server::Server;
use crate::shop::{Account, Event, Later, Move, Order, Shelf, Shop};

const HOUR: u64 = 3_600_000;

/// What the app does itself for a purchase, such as a line in its own database.
///
/// It is called once for a purchase, before that is written down and finished: when somebody paid, and again when a refund was
/// reversed. **It is called a second time if the app ends in between**, so it has to look for [`Purchase::id`] first. An
/// error means that it was not delivered: the purchase is not finished and comes again. Coins and access need none of this:
/// the book of the store has them.
pub type Deliver = Rc<dyn Fn(&Purchase) -> Later<()>>;

/// What is in the shop window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Window {
    /// The store was asked.
    #[default]
    Loading,
    /// It answered. **An empty shelf has two reasons**: a fault in the store's console, or no connection, for which Apple
    /// has no error. Offer to try again.
    Open(Shelf),
    /// It did not.
    Closed(StoreError),
}

/// How a purchase that was made ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bought {
    /// It was given.
    Given,
    /// The store took it, and the app's server has not said that it is stored. It goes on asking.
    Confirming,
    /// The change of the plan is arranged, and begins when the plan of now ends. Nothing new is open yet.
    Later,
}

/// The last thing that happened after somebody tapped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// A purchase ended.
    Purchase(ProductId, Result<Bought, StoreError>),
    /// The purchases were asked for again. How many things there are: 0 only if everybody who has to know said so.
    Restore(Result<usize, StoreError>),
}

struct Inner {
    catalog: Catalog,
    shop: Rc<dyn Shop>,
    server: Option<Rc<dyn Server>>,
    deliver: Option<Deliver>,
    take_back: Option<Deliver>,
    account: RefCell<Option<Account>>,
    ledger: RefCell<Ledger>,
    /// Since when what is heard is not cached.
    opened: u64,
    jobs: Jobs,
    /// The purchases that are being given now.
    given_now: RefCell<BTreeSet<String>>,
    /// Whether a question to the server is under way.
    is_asking: Cell<bool>,
    /// The spendings that somebody waits for.
    spending: RefCell<BTreeSet<String>>,
    /// The purchases that the store is being told of now.
    settling: RefCell<BTreeSet<String>>,
    /// How often the server was asked for nothing, by purchase.
    asked: RefCell<BTreeMap<String, u32>>,
    /// The groups of the subscriptions that were seen.
    groups: RefCell<BTreeSet<String>>,
    is_looking: Cell<bool>,
    /// Somebody signed in while it looked.
    looks_again: Cell<bool>,
    /// Set by each change of the book, and read by whoever shows something of it.
    turn: Signal<u64>,
    window: Signal<Window>,
    buying: Signal<Option<ProductId>>,
    said: Signal<Option<Said>>,
}

/// What the server is known to have said about a purchase before it is taken.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Word {
    /// Nothing yet: ask.
    Ask,
    /// It has it.
    Has,
    /// It did not answer a moment ago.
    Silent,
}

/// What became of a list of purchases.
#[derive(Default)]
struct Swept {
    /// The products of the store in what was new and is not taken back.
    new: BTreeSet<String>,
    /// How many are there and were given.
    given: usize,
    /// Why one of them was not.
    refused: Option<StoreError>,
    /// Why the server did not say what the account has.
    silent: Option<StoreError>,
}

/// The purchases of the app. Its clones are the same one.
///
/// Open it once, at the top of `build_app`: it listens from the start, because a purchase of yesterday, of another
/// device or of a parent who said yes arrives when the app opens and not when a paywall does.
#[derive(Clone)]
pub struct Store(Rc<Inner>);

/// Ends the jobs of a store with the app. They hold the store, and it holds them.
struct Owner(Store);

impl Drop for Owner {
    fn drop(&mut self) {
        self.0.0.jobs.clear();
    }
}

/// What a store is opened with, where it is not the ordinary.
#[derive(Default)]
pub struct Setup {
    /// The store. Without one it is the one of the platform.
    pub shop: Option<Rc<dyn Shop>>,
    /// The app's server. Without one the phone decides from what its store says.
    pub server: Option<Rc<dyn Server>>,
    /// Where the book is kept. Without one, in the Keychain or the Keystore.
    pub keep: Option<Rc<dyn Keep>>,
    /// The account of the app that is signed in. An app with accounts names it here and in [`Store::sign_in`]: every purchase
    /// is made in its name, and each account has a book of its own. Without one the purchases are whoever's who has the phone.
    pub account: Option<Account>,
    /// What the app does itself for a purchase.
    pub deliver: Option<Deliver>,
    /// What the app does itself when the store took one back that was delivered. Under the same rules.
    pub take_back: Option<Deliver>,
}

/// Has a store look again when the app comes back. A purchase can end while it is away.
struct Return;

impl Bloc for Return {
    type State = Option<Store>;
    type Event = ();

    fn reduce(state: &mut Self::State, (): ()) -> Effect<()> {
        if let Some(store) = state {
            store.look();
        }
        Effect::none()
    }
}

impl Store {
    /// Opens the store of the platform for `[store.products]` of a `scion.toml`: `include_str!("../scion.toml")`.
    ///
    /// A line that means nothing stops a debug build, with the line. `scion check` refuses it before a release, which
    /// would sell nothing.
    pub fn selling(cx: &mut UiContext<'_>, scion_toml: &str) -> Self {
        let catalog = Catalog::read(scion_toml).unwrap_or_else(|why| {
            debug_assert!(false, "{why}");
            Catalog::default()
        });
        Self::open(cx, catalog)
    }

    /// Opens the store of the platform for what `catalog` sells.
    pub fn open(cx: &mut UiContext<'_>, catalog: Catalog) -> Self {
        Self::open_with(cx, catalog, Setup::default())
    }

    /// Opens a store.
    pub fn open_with(cx: &mut UiContext<'_>, catalog: Catalog, setup: Setup) -> Self {
        // The tree is built again when the appearance changes, and this gives back the store of the one before.
        let kept = cx.use_state(None::<Rc<Owner>>);
        let known = kept.with_untracked(|owner| owner.as_ref().map(|owner| owner.0.clone()));
        let (turn, window) = (cx.use_state(0), cx.use_state(Window::Loading));
        let (buying, said) = (cx.use_state(None), cx.use_state(None));
        let is_new = known.is_none();
        let store = known.unwrap_or_else(|| {
            let shop = setup.shop.unwrap_or_else(crate::of_this_platform);
            let ledger = Ledger::open(setup.keep.unwrap_or_else(|| Rc::new(SecureKeep)));
            let mut ledger = ledger;
            if let Some(account) = &setup.account {
                let _ = ledger.adopt(account);
            }
            Self(Rc::new(Inner {
                catalog,
                opened: shop.now_ms(),
                shop,
                server: setup.server,
                deliver: setup.deliver,
                take_back: setup.take_back,
                account: RefCell::new(setup.account),
                ledger: RefCell::new(ledger),
                jobs: Jobs::default(),
                given_now: RefCell::default(),
                is_asking: Cell::new(false),
                spending: RefCell::default(),
                settling: RefCell::default(),
                asked: RefCell::default(),
                groups: RefCell::default(),
                is_looking: Cell::new(false),
                looks_again: Cell::new(false),
                turn,
                window,
                buying,
                said,
            }))
        });
        if is_new {
            kept.set(Some(Rc::new(Owner(store.clone()))));
            store.start();
        }
        let running = store.clone();
        cx.spawn(async move { running.0.jobs.run().await });
        let returns = cx.create_store::<Return>(Some(store.clone()));
        cx.on_lifecycle(returns, |event| (event == LifecycleEvent::Foreground).then_some(()));
        store
    }

    // ---- What an app shows ----

    /// Whether somebody has `name`, such as `pro`, and how that is known. Read it in a `reactive` closure.
    #[must_use]
    pub fn entitlement(&self, name: &str) -> Entitlement {
        let _ = self.0.turn.get();
        let Inner { catalog, shop, opened, ledger, .. } = &*self.0;
        ledger.borrow().entitlement(&self.at(), |product| catalog.opens(product, name), shop.now_ms(), *opened)
    }

    /// Whether to open the door of `name`.
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.entitlement(name).access.is_open()
    }

    /// What is left of what is counted, such as `coins`. Below zero after a refund of what was spent.
    #[must_use]
    pub fn balance(&self, name: &str) -> i64 {
        let _ = self.0.turn.get();
        self.0.ledger.borrow().balance(&self.at(), name)
    }

    /// What the store shows, for everything that is sold.
    #[must_use]
    pub fn window(&self) -> Window {
        self.0.window.get()
    }

    /// The product whose sheet is open.
    #[must_use]
    pub fn buying(&self) -> Option<ProductId> {
        self.0.buying.get()
    }

    /// The last thing that happened after a tap.
    #[must_use]
    pub fn said(&self) -> Option<Said> {
        self.0.said.get()
    }

    /// Whether a purchase of `product` was started and has not ended. It is a message to show and **never a reason to
    /// lock the button**: when a parent declines, Apple says nothing at all.
    #[must_use]
    pub fn is_open(&self, product: &ProductId) -> Option<Open> {
        let _ = self.0.turn.get();
        self.0.ledger.borrow().is_open(&self.at(), product)
    }

    /// What is sold.
    #[must_use]
    pub fn catalog(&self) -> &Catalog {
        &self.0.catalog
    }

    /// Which store it is.
    #[must_use]
    pub fn shop(&self) -> Which {
        self.0.shop.shop()
    }

    /// The time of the store, in milliseconds since 1970.
    #[must_use]
    pub fn now_ms(&self) -> u64 {
        self.0.shop.now_ms()
    }

    /// The purchases that were given and that Play does not know of, with the time at which it pays them back.
    #[must_use]
    pub fn owed_to_play(&self) -> Vec<(String, u64)> {
        self.0.ledger.borrow().owed_to_play()
    }

    /// Whose purchases these are.
    #[must_use]
    pub fn account(&self) -> Option<Account> {
        let _ = self.0.turn.get();
        self.0.account.borrow().clone()
    }

    // ---- What a person asks for ----

    /// Another account of the app is signed in, or none. **Call it together with the change of the session**: from now on this is
    /// what is shown, and whoever was there before finds theirs again when they come back.
    ///
    /// The first account that signs in gets what was bought on this phone before anybody had. What names somebody else, or
    /// was somebody else's first, is neither given nor finished.
    pub fn sign_in(&self, account: Option<Account>) {
        if *self.0.account.borrow() == account {
            return;
        }
        if let Some(account) = &account {
            let _ = self.0.ledger.borrow_mut().adopt(account);
        }
        self.0.account.replace(account);
        self.0.said.set(None);
        self.changed();
        if self.0.is_looking.get() {
            self.0.looks_again.set(true);
        }
        self.look();
    }

    /// Buys, from a tap. What becomes of it is in [`Self::said`], [`Self::entitlement`] and [`Self::balance`].
    ///
    /// **Nothing buys a second time by itself.** If the last answer for this product was lost, the store is asked first
    /// what became of it, and the sheet opens only when it knows of nothing.
    pub fn buy(&self, order: impl Into<Order>) {
        let (store, order) = (self.clone(), order.into());
        if store.0.buying.with_untracked(Option::is_some) {
            store.say(Said::Purchase(order.product, Err(StoreError::new(Why::Busy, "a sheet is open already"))));
            return;
        }
        store.0.buying.set(Some(order.product.clone()));
        store.0.said.set(None);
        let job = store.clone();
        store.0.jobs.push(async move {
            let product = order.product.clone();
            let end = job.purchase(order).await;
            job.0.buying.set(None);
            job.say(Said::Purchase(product, end));
        });
    }

    /// Moves to another plan, from a tap. Apple does that itself inside a group. Play has to be told which plan is left and `how`,
    /// or both of them go on and are paid; the store finds the one that runs. Later is [`Bought::Later`].
    pub fn change_plan(&self, product: impl Into<ProductId>, how: Move) {
        let order = Order::new(product);
        if self.shop() != Which::Play {
            return self.buy(order);
        }
        let running = self.0.catalog.get(order.product.as_str()).and_then(|line| self.running_plan(line));
        match running {
            Some((_, fact)) => self.buy(order.replaces(fact.purchase, how)),
            None => self.say(Said::Purchase(order.product, Err(StoreError::new(Why::NotFound, "no plan of Play runs that this could take the place of")))),
        }
    }

    /// The plan at Play that `to` would take the place of: one that opens the same, or the only one there is.
    fn running_plan(&self, to: &Line) -> Option<(Line, Fact)> {
        let facts = self.0.ledger.borrow().open_facts(&self.at(), self.now_ms());
        let plan = |fact: Fact| Some((self.0.catalog.get(fact.product.as_str())?.clone(), fact));
        let is_plan = |(line, fact): &(Line, Fact)| fact.shop == Which::Play && line.kind == ProductKind::Subscription;
        let mut plans: Vec<(Line, Fact)> = facts.into_iter().filter_map(plan).filter(is_plan).collect();
        plans.sort_by_key(|(_, fact)| std::cmp::Reverse(fact.bought_at));
        let same = plans.iter().position(|(line, _)| line.opens == to.opens);
        let one_purchase = plans.iter().all(|(_, fact)| fact.purchase == plans[0].1.purchase);
        same.or((one_purchase && !plans.is_empty()).then_some(0)).map(|at| plans.swap_remove(at))
    }

    /// Asks the store and the app's server for what was bought before, from a tap. Apple wants a button for it, and asks for
    /// the password.
    pub fn restore(&self) {
        let store = self.clone();
        self.0.jobs.push(async move {
            let end = store.restored().await;
            store.say(Said::Restore(end));
        });
    }

    async fn restored(&self) -> Result<usize, StoreError> {
        let mut purchases = self.0.shop.restore().await?;
        purchases.extend(self.0.shop.refunded().await.unwrap_or_default());
        let swept = self.take_all(purchases).await;
        self.look_at_statuses().await;
        let (at, now) = (self.at(), self.now_ms());
        let there = self.0.ledger.borrow().open_facts(&at, now).iter().filter(|fact| fact.source == Source::Server).count();
        let count = swept.given.max(there).max(usize::from(self.0.ledger.borrow().has_a_balance(&at)));
        // "There is nothing" is said only when nobody had a reason not to know.
        match swept.refused.or(swept.silent) {
            Some(error) if count == 0 => Err(error),
            _ => Ok(count),
        }
    }

    /// Loads the products again, such as after the connection came back.
    pub fn reload(&self) {
        let store = self.clone();
        self.0.window.set(Window::Loading);
        self.0.jobs.push(async move { store.load().await });
    }

    /// Looks again at everything the store has. It happens by itself when the app opens and when it comes back.
    pub fn look(&self) {
        if self.0.is_looking.replace(true) {
            return;
        }
        let store = self.clone();
        self.0.jobs.push(async move {
            loop {
                store.sweep().await;
                store.look_at_statuses().await;
                if !store.0.looks_again.replace(false) {
                    break;
                }
            }
            store.0.is_looking.set(false);
        });
    }

    /// Spends `units` of what is counted. `then` hears `true` when they are spent, and only then gives what they were for;
    /// `false`: there are not so many.
    ///
    /// Without a server that is at once. With one, **the server counts**, and `then` hears it when the server has answered. If no
    /// answer comes, `then` hears the error, and nobody knows whether they were spent. The next spending of as many is the same
    /// one again: it is not taken twice, also after the app was closed.
    pub fn spend(&self, name: &str, units: u32, then: impl FnOnce(Result<bool, StoreError>) + 'static) {
        let at = self.at();
        let own = if self.0.server.is_some() { self.0.ledger.borrow().own(&at, name).min(units) } else { units };
        if own == units {
            let spent = self.0.ledger.borrow_mut().spend(&at, name, units);
            self.changed();
            return then(spent);
        }
        // Written down before it is sent.
        let begun = self.0.ledger.borrow_mut().begin_spend(&at, name, units - own, &self.0.spending.borrow(), new_id);
        let (spend, is_paid) = match begun {
            Ok(begun) => begun,
            Err(error) => return then(Err(error)),
        };
        self.0.spending.borrow_mut().insert(spend.id.clone());
        let store = self.clone();
        self.0.jobs.push(async move {
            let end = store.spent(&at, &spend, own, is_paid).await;
            store.0.spending.borrow_mut().remove(&spend.id);
            store.changed();
            then(end);
        });
    }

    async fn spent(&self, at: &At, spend: &Spend, own: u32, is_paid: bool) -> Result<bool, StoreError> {
        let name = spend.name();
        if !is_paid {
            let act = Act::Spend(spend.clone());
            let held = self.ask(at, Some(act.clone()), vec![name.clone()]).await?;
            if !held.known.contains(&name) {
                self.0.ledger.borrow_mut().end_spend(at, spend, 0)?;
                return Ok(false);
            }
            self.0.ledger.borrow_mut().hand(at, name, act)?;
        }
        // Before `then` gives something for it: an error here leaves it paid, and the next one costs nothing.
        self.0.ledger.borrow_mut().end_spend(at, spend, own)?;
        Ok(true)
    }

    /// Stops saying that a purchase of `product` waits. If it comes, it is given all the same.
    pub fn dismiss(&self, product: &ProductId) {
        let at = self.at();
        let _ = self.0.ledger.borrow_mut().dismiss(&at, [product]);
        self.changed();
    }

    /// Shows the store's own screen to change or cancel a subscription.
    pub fn manage(&self, product: Option<&ProductId>) {
        let line = product.and_then(|product| self.0.catalog.get(product.as_str())).cloned();
        let store = self.clone();
        self.0.jobs.push(async move {
            let _ = store.0.shop.manage(line.as_ref()).await;
            store.look();
        });
    }

    /// Apple's sheet to ask for the money back. `then` hears whether Apple has the request, which is **not** a refund.
    pub fn request_refund(&self, product: &ProductId, then: impl FnOnce(Result<(), StoreError>) + 'static) {
        let latest = self.0.ledger.borrow().latest(&self.at(), product);
        let store = self.clone();
        self.0.jobs.push(async move {
            let asked = match latest {
                Some(purchase) => store.0.shop.request_refund(&purchase).await,
                None => Err(StoreError::new(Why::NotFound, "nothing of that is known")),
            };
            then(asked);
        });
    }

    /// The sheet for a code. What the code gives arrives by itself.
    pub fn redeem_code(&self) {
        let store = self.clone();
        self.0.jobs.push(async move {
            let _ = store.0.shop.redeem_code().await;
        });
    }

    // ---- The engine ----

    /// The book of whoever is signed in, in the world the app is in.
    fn at(&self) -> At {
        let place = (self.shop() == Which::AppStore).then(|| self.0.ledger.borrow().place());
        At { account: self.0.account.borrow().clone(), place }
    }

    /// The store said in which world it is.
    fn is_in(&self, place: Environment) {
        if self.shop() == Which::AppStore && self.0.ledger.borrow().place() != place {
            let account = self.0.account.borrow().clone();
            let _ = self.0.ledger.borrow_mut().move_to(account.as_ref(), place);
            self.changed();
        }
    }

    fn start(&self) {
        let store = self.clone();
        self.0.jobs.push(async move {
            let place = store.0.ledger.borrow().place();
            match store.0.shop.is_test().await {
                // Xcode's world looks like the real one from here. Whoever was in it can sign the app, and stays there.
                Ok(Some(false)) if place != Environment::Xcode => store.is_in(Environment::Production),
                Ok(Some(true)) if place == Environment::Production => store.is_in(Environment::Sandbox),
                _ => {}
            }
        });
        let store = self.clone();
        // First, so that nothing is missed while the rest is asked for.
        self.0.jobs.push(async move { store.listen().await });
        let store = self.clone();
        self.0.jobs.push(async move { store.load().await });
        self.look();
        let store = self.clone();
        self.0.jobs.push(async move { store.watch_the_clock().await });
    }

    fn changed(&self) {
        self.0.turn.update(|turn| *turn += 1);
        self.0.jobs.wake();
    }

    fn say(&self, said: Said) {
        self.0.said.set(Some(said));
    }

    async fn load(&self) {
        let window = match self.0.shop.products(self.0.catalog.lines()).await {
            Ok(shelf) => {
                let groups = shelf.products.iter().filter_map(|product| Some(product.terms.as_ref()?.group.clone()));
                self.0.groups.borrow_mut().extend(groups);
                Window::Open(shelf)
            }
            Err(error) => Window::Closed(error),
        };
        self.0.window.set(window);
        self.look_at_statuses().await;
    }

    async fn listen(&self) {
        const FIRST: u64 = 5_000;
        let mut wait = FIRST;
        loop {
            let mut events = self.0.shop.events();
            let error = loop {
                match poll_fn(|cx| events.poll_next(cx)).await {
                    Some(Ok(event)) => {
                        wait = FIRST;
                        self.hear(event).await;
                    }
                    Some(Err(error)) => break error,
                    None => return,
                }
            };
            drop(events);
            // A build without the native half does not get one.
            if matches!(error.why, Why::AdapterMissing | Why::Unsupported) {
                return;
            }
            eprintln!("scion-plugin-store: the store stopped to say what happens, and is asked again: {}", error.text);
            self.0.shop.sleep(wait).await;
            wait = (wait * 2).min(HOUR);
            // What it would have said meanwhile is in the lists.
            self.look();
        }
    }

    async fn hear(&self, event: Event) {
        match event {
            Event::Purchase(purchase) => {
                let _ = self.take(purchase, Word::Ask).await;
            }
            Event::Status(fact) => self.learn(fact),
            // Apple says it once at every start. What is in the window stays there until there is something newer.
            Event::PricesChanged => {
                let store = self.clone();
                self.0.jobs.push(async move { store.load().await });
            }
            Event::Asked(product) => {
                if let Some(line) = self.0.catalog.of_store(self.shop(), &product) {
                    self.buy(line.id.clone());
                }
            }
        }
    }

    /// Looks again when something ends by itself. The date is the store's, and it may have a newer one.
    async fn watch_the_clock(&self) {
        loop {
            let now = self.now_ms();
            let end = self.0.ledger.borrow().next_end(&self.at(), now);
            // The book can learn of an earlier end, so it is read again when it changes.
            let turn = self.0.turn.get_untracked();
            let mut sleep = self.0.shop.sleep(end.map_or(24 * HOUR, |end| end - now));
            let is_over = poll_fn(|cx| {
                if self.0.turn.get_untracked() != turn && self.0.ledger.borrow().next_end(&self.at(), self.now_ms()) != end {
                    return Poll::Ready(false);
                }
                sleep.as_mut().poll(cx).map(|()| true)
            })
            .await;
            if is_over {
                self.sweep().await;
                self.look_at_statuses().await;
                self.changed();
            }
        }
    }

    async fn purchase(&self, order: Order) -> Result<Bought, StoreError> {
        let Some(line) = self.0.catalog.get(order.product.as_str()).cloned() else {
            return Err(StoreError::new(Why::NotInCatalog, format!("[store.products] has no `{}`", order.product)));
        };
        // Read first: what could not be written down afterwards had better not be bought.
        self.0.ledger.borrow_mut().read()?;
        let at = self.at();
        // Every purchase carries the name of who made it. Nobody else can have it then.
        let order = Order { account: at.account.clone(), ..order };
        let is_doubtful = self.0.catalog.plans_of(self.shop(), &line).any(|line| self.0.ledger.borrow().is_open(&at, &line.id).is_some());
        if is_doubtful && self.came_after_all(&line).await {
            return Ok(Bought::Given);
        }
        if self.shop() == Which::Play
            && line.kind == ProductKind::Subscription
            && order.replaces.is_none()
            && let Some((running, _)) = self.running_plan(&line).filter(|(running, _)| running.opens == line.opens && running.play != line.play)
        {
            return Err(StoreError::new(Why::PlanRuns, format!("`{}` runs and opens the same; change_plan moves to `{}`", running.id, line.id)));
        }
        let error = match self.0.shop.purchase(&line, &order).await {
            Ok(purchase) => {
                // Play sends the plan of now along until the new one begins.
                let is_later = order.replaces.is_some() && purchase.items.iter().all(|item| item.product.as_str() != line.at(purchase.shop));
                let is_new = order.replaces.as_ref().is_some_and(|(old, _)| *old != purchase.id);
                let bought = self.take(purchase, Word::Ask).await?;
                if let Some((old, _)) = order.replaces.filter(|_| is_new) {
                    // What is left of it went over to the new one.
                    let _ = self.0.ledger.borrow_mut().replaced(&at, &old, self.now_ms());
                    self.changed();
                }
                return Ok(if is_later && bought == Bought::Given { Bought::Later } else { bought });
            }
            Err(error) => error,
        };
        let open = match error.why {
            Why::Waiting => Some(Open::Waiting),
            _ if error.is_open() => Some(Open::NoAnswer),
            _ => None,
        };
        if let Some(open) = open {
            let _ = self.0.ledger.borrow_mut().mark_open(&at, &line.id, open, self.now_ms());
            self.changed();
        }
        // The store may know more than its answer said. Play says "cancelled" also when its screen was closed by
        // something else, and "owned" for a purchase that was never finished.
        let may_know_more = match error.why {
            Why::Cancelled => self.shop() == Which::Play,
            Why::AlreadyOwned => true,
            _ => open == Some(Open::NoAnswer),
        };
        if may_know_more && self.came_after_all(&line).await {
            return Ok(Bought::Given);
        }
        Err(error)
    }

    /// Whether the store has a purchase of `line` that nobody had heard of. Play does not say which plan of a product it is.
    async fn came_after_all(&self, line: &Line) -> bool {
        self.sweep().await.new.contains(line.at(self.shop()))
    }

    /// Takes everything the store has.
    async fn sweep(&self) -> Swept {
        let mut all: Vec<Purchase> = Vec::new();
        for list in [self.0.shop.unfinished().await, self.0.shop.owned().await, self.0.shop.refunded().await] {
            // An error and an empty list are the same here: nobody said anything.
            all.extend(list.unwrap_or_default());
        }
        self.take_all(all).await
    }

    /// Takes a list of the store, after the server has said what it knows of it and what the account has beside.
    async fn take_all(&self, purchases: Vec<Purchase>) -> Swept {
        let mut swept = Swept::default();
        if let Some(purchase) = purchases.first() {
            self.is_in(purchase.environment);
        }
        let at = self.at();
        let held = match &self.0.server {
            Some(_) => Some(self.ask(&at, None, purchases.iter().map(key).collect()).await),
            None => None,
        };
        match &held {
            Some(Ok(held)) => self.resolve_spendings(&at, held),
            Some(Err(error)) => swept.silent = Some(error.clone()),
            None => {}
        }
        for purchase in purchases {
            let was_known = self.0.ledger.borrow().has(&self.at(), &purchase);
            let ids: Vec<String> = purchase.items.iter().map(|item| item.product.as_str().to_owned()).collect();
            let is_there = !purchase.is_taken();
            let word = match &held {
                Some(Ok(held)) if self.is_done(&at, held, &purchase) => Word::Has,
                Some(Err(_)) => Word::Silent,
                _ => Word::Ask,
            };
            match self.take(purchase, word).await {
                Ok(_) if is_there => {
                    swept.given += 1;
                    if !was_known {
                        swept.new.extend(ids);
                    }
                }
                Err(error) if is_there => swept.refused = Some(error),
                // Whoever's it was, there is nothing of it left.
                _ => {}
            }
        }
        swept
    }

    /// Whether `purchase` need not be handed in again.
    fn is_done(&self, at: &At, held: &Held, purchase: &Purchase) -> bool {
        // The same token is another month later, and only Google can say so: have the server ask it.
        let can_change = purchase.shop == Which::Play && self.items(purchase).iter().any(|(line, _)| line.kind == ProductKind::Subscription);
        held.known.contains(&key(purchase)) && !can_change && !self.0.ledger.borrow().is_refund_new(at, purchase)
    }

    fn resolve_spendings(&self, at: &At, held: &Held) {
        let asked = self.0.ledger.borrow().asked(at);
        for spend in asked.iter().filter(|spend| !self.0.spending.borrow().contains(&spend.id)) {
            let _ = self.0.ledger.borrow_mut().resolve_spend(at, spend, held.known.contains(&spend.name()));
        }
    }

    fn items(&self, purchase: &Purchase) -> Vec<(Line, u32)> {
        self.0.catalog.items(purchase)
    }

    fn learn(&self, fact: Fact) {
        let Some(line) = self.0.catalog.of_store(fact.shop, &fact.product) else { return };
        let fact = Fact { product: line.id.clone(), ..fact };
        let (at, now) = (self.at(), self.now_ms());
        let _ = self.0.ledger.borrow_mut().learn(&at, fact, now);
        self.changed();
    }

    async fn look_at_statuses(&self) {
        let groups: Vec<String> = self.0.groups.borrow().iter().cloned().collect();
        for fact in self.0.shop.statuses(&groups).await.unwrap_or_default() {
            self.learn(fact);
        }
    }

    /// Gives a purchase, whichever way it came: believe it, ask the server, write it down, and only then finish it.
    async fn take(&self, purchase: Purchase, word: Word) -> Result<Bought, StoreError> {
        let name = key(&purchase);
        // The same purchase comes from the sheet and as an event, and while the first asks the server the second waits.
        poll_fn(|_| if self.0.given_now.borrow().contains(&name) { Poll::Pending } else { Poll::Ready(()) }).await;
        self.0.given_now.borrow_mut().insert(name.clone());
        let _turn = Turn { store: self, name: name.clone() };
        if let Some(group) = &purchase.group {
            self.0.groups.borrow_mut().insert(group.clone());
        }
        // A store hands over purchases of its own world only.
        self.is_in(purchase.environment);
        let (at, partial) = (self.at(), self.0.catalog.partial_refund);

        let items = self.items(&purchase);
        if !self.0.catalog.knows(&purchase) {
            let what: Vec<&str> = purchase.items.iter().map(|item| item.product.as_str()).collect();
            return Err(StoreError::new(Why::NotInCatalog, format!("bought {what:?}, and [store.products] does not have all of it; it is not finished")));
        }
        let has_server = self.0.server.is_some();
        // What a server has said is this account's is that. Before it was asked, nobody hands in what another account of this phone had
        // first. An app that names no account leaves it to its server.
        let is_said = has_server && (word == Word::Has || at.account.is_none());
        if !is_said && !self.0.ledger.borrow().is_theirs(&at, &purchase) {
            return Err(StoreError::new(Why::Refused(Refusal::BelongsToAnotherAccount), "it was bought by another account of this app; it is not finished"));
        }
        if !is_paid(&purchase) {
            for (line, _) in &items {
                let _ = self.0.ledger.borrow_mut().mark_open(&at, &line.id, Open::Waiting, self.now_ms());
            }
            self.changed();
            return Err(StoreError::new(Why::Waiting, "the store waits for the money"));
        }
        let not_genuine = |why: &String| StoreError::new(Why::Verification(why.clone()), "the store's signature is not right; nothing was given or finished");
        if has_server {
            let handed = match word {
                Word::Has => Ok(true),
                Word::Silent => Ok(false),
                Word::Ask => self.hand_in(&at, &purchase, &items).await,
            };
            match (handed, &purchase.checked) {
                (Ok(true), _) => {}
                (Err(error), _) if matches!(error.why, Why::Refused(_)) => {
                    self.0.ledger.borrow_mut().refuse(&at, &purchase)?;
                    self.changed();
                    return Err(error);
                }
                (Err(error), _) if error.why == Why::NotStored => return Err(error),
                (_, Checked::Refused(why)) => return Err(not_genuine(why)),
                (_, checked) => {
                    self.ask_the_server_again(&purchase);
                    let _ = self.0.ledger.borrow_mut().seen(&at, &purchase);
                    // What the phone checked itself opens the door meanwhile. What is counted waits, and so does the end.
                    let is_theirs = self.0.ledger.borrow().is_theirs(&at, &purchase);
                    if *checked == Checked::Verified && is_theirs {
                        let _ = self.0.ledger.borrow_mut().open_meanwhile(&at, &purchase, &items, partial, self.now_ms());
                        self.changed();
                    }
                    return Ok(Bought::Confirming);
                }
            }
        } else if let Checked::Refused(why) = &purchase.checked {
            self.0.ledger.borrow_mut().refuse(&at, &purchase)?;
            self.changed();
            return Err(not_genuine(why));
        }
        // No store lists it again once it is finished, and the server can lose it. Everything else is in the lists.
        if has_server && !purchase.is_taken() && items.iter().any(|(line, _)| line.kind == ProductKind::Consumable) {
            let act = Act::Purchase(Claim::of(&purchase, items[0].0.kind));
            self.0.ledger.borrow_mut().hand(&at, name, act)?;
        }
        let step = self.0.ledger.borrow().step(&at, &purchase, partial);
        let own_part = match step {
            Step::Deliver => &self.0.deliver,
            Step::TakeBack => &self.0.take_back,
            Step::Nothing => &None,
        };
        if let Some(own_part) = own_part {
            // Whatever went wrong there: the money was paid, and the purchase comes again.
            own_part(&purchase).await.map_err(|error| StoreError::new(Why::NotStored, format!("the app could not deliver it: {}", error.text)))?;
        }
        let granted = self.0.ledger.borrow_mut().give(&at, &purchase, &items, partial, has_server, self.now_ms())?;
        // A phone does not hear which plan of a product it is, so the doubt about each of them is over.
        let plans: Vec<ProductId> = items.iter().flat_map(|(line, _)| self.0.catalog.plans_of(purchase.shop, line)).map(|line| line.id.clone()).collect();
        let _ = self.0.ledger.borrow_mut().dismiss(&at, &plans);
        self.changed();
        self.is_confirmed(&plans);
        if !granted.is_settled() {
            self.settle(granted);
        }
        Ok(Bought::Given)
    }

    /// Somebody still reads that their purchase is being confirmed, and it was.
    fn is_confirmed(&self, products: &[ProductId]) {
        let waits = self.0.said.with_untracked(|said| match said {
            Some(Said::Purchase(product, Ok(Bought::Confirming))) if products.contains(product) => Some(product.clone()),
            _ => None,
        });
        if let Some(product) = waits {
            self.say(Said::Purchase(product, Ok(Bought::Given)));
        }
    }

    /// Hands `purchase` to the server. Whether it has it now.
    async fn hand_in(&self, at: &At, purchase: &Purchase, items: &[(Line, u32)]) -> Result<bool, StoreError> {
        let name = key(purchase);
        let held = self.ask(at, Some(Act::Purchase(Claim::of(purchase, items[0].0.kind))), vec![name.clone()]).await?;
        Ok(held.known.contains(&name))
    }

    /// Asks the server, one question after another, and writes down what it answers. What it was told before and does not have any
    /// more is handed in again: it came back from a backup.
    async fn ask(&self, at: &At, act: Option<Act>, mut about: Vec<String>) -> Result<Held, StoreError> {
        let Some(server) = &self.0.server else { return Err(StoreError::new(Why::NoAnswer, "there is no server")) };
        poll_fn(|_| if self.0.is_asking.get() { Poll::Pending } else { Poll::Ready(()) }).await;
        self.0.is_asking.set(true);
        let _question = Question(self);
        let (handed, asked) = (self.0.ledger.borrow().handed(at), self.0.ledger.borrow().asked(at));
        // Whatever is left out is taken for unknown, and is handed in one by one.
        about.truncate(MOST_NAMES * 3 / 4);
        about.extend(handed.iter().map(|(name, _)| name.clone()).chain(asked.iter().map(Spend::name)));
        about.truncate(MOST_NAMES);
        let put = |act| {
            let account = at.account.as_ref().map(|account| account.as_str().to_owned());
            let ask = Ask { account, world: self.0.ledger.borrow().world(at), about: about.clone(), act };
            server.ask(ask)
        };
        let mut held = put(act.clone()).await?;
        self.0.ledger.borrow_mut().hear(at, &held, self.now_ms())?;
        let mut was_lost = false;
        for (name, act) in handed {
            if held.known.contains(&name) {
                continue;
            }
            match put(Some(act.clone())).await {
                Ok(newer) => {
                    self.0.ledger.borrow_mut().hear(at, &newer, self.now_ms())?;
                    // There is not so much there any more.
                    if matches!(act, Act::Spend(_)) && !newer.known.contains(&name) {
                        self.0.ledger.borrow_mut().drop_handed(at, &name)?;
                    }
                    (held, was_lost) = (newer, true);
                }
                Err(error) if matches!(error.why, Why::Refused(_)) => self.0.ledger.borrow_mut().drop_handed(at, &name)?,
                Err(_) => break,
            }
        }
        // There may be enough now.
        if let (true, Some(Act::Spend(spend))) = (was_lost, &act)
            && !held.known.contains(&spend.name())
        {
            held = put(act).await?;
            self.0.ledger.borrow_mut().hear(at, &held, self.now_ms())?;
        }
        self.changed();
        Ok(held)
    }

    /// Brings the purchase again in a while, for as long as it takes. The claim can be repeated.
    fn ask_the_server_again(&self, purchase: &Purchase) {
        let (store, purchase) = (self.clone(), purchase.clone());
        let claim = format!("claim {}", key(&purchase));
        if !self.0.settling.borrow_mut().insert(claim.clone()) {
            return;
        }
        let times = *self.0.asked.borrow_mut().entry(claim.clone()).and_modify(|times| *times += 1).or_insert(0);
        self.0.jobs.push(async move {
            // Half a minute, and twice as long each time, up to an hour. Coming back to the app asks at once.
            store.0.shop.sleep(30_000 << times.min(7)).await;
            store.0.settling.borrow_mut().remove(&claim);
            // If somebody else is signed in now, it is not taken for them. Whoever comes back looks at once.
            let _ = store.take(purchase, Word::Ask).await;
        });
    }

    /// Tells the store that a purchase was delivered, and again until it has heard.
    fn settle(&self, granted: Granted) {
        let id = granted.id().as_str().to_owned();
        if !self.0.settling.borrow_mut().insert(id.clone()) {
            return;
        }
        let store = self.clone();
        self.0.jobs.push(async move {
            let mut wait = 5_000;
            loop {
                match store.0.shop.settle(&granted).await {
                    Ok(()) => break,
                    // It is not among the unfinished any more, so somebody was faster.
                    Err(error) if error.why == Why::NotFound => break,
                    Err(error) => {
                        // Play pays it back when it hears nothing for three days. A developer should see that early.
                        if cfg!(debug_assertions) && wait > 60_000 && store.shop() == Which::Play {
                            eprintln!("scion-plugin-store: Play has not been told of {:?} for a minute: {}", granted.id(), error.text);
                        }
                    }
                }
                store.0.shop.sleep(wait).await;
                wait = (wait * 2).min(HOUR);
            }
            let _ = store.0.ledger.borrow_mut().settled(&granted);
            store.0.settling.borrow_mut().remove(&id);
        });
    }
}

/// The right to ask the server. It ends with the question, also when that is dropped half way.
struct Question<'a>(&'a Store);

impl Drop for Question<'_> {
    fn drop(&mut self) {
        self.0.0.is_asking.set(false);
        self.0.0.jobs.wake();
    }
}

/// A name that nobody else has: 128 bits that the system chose.
fn new_id() -> String {
    let random = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", random(), random())
}

/// The right to give one purchase. It ends with the task that has it, also when that is dropped half way.
struct Turn<'a> {
    store: &'a Store,
    name: String,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.store.0.given_now.borrow_mut().remove(&self.name);
        self.store.0.jobs.wake();
    }
}

/// The products of the window that open or give `name`, in the order of `scion.toml`.
#[must_use]
pub fn on_sale(store: &Store, shelf: &Shelf, name: &str) -> Vec<Product> {
    let lines = store.catalog().for_sale(name);
    lines.filter_map(|line| shelf.products.iter().find(|product| product.id == line.id).cloned()).collect()
}
