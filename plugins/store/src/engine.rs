//! When to ask the store, whom to believe, and when to finish.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::future::poll_fn;
use std::rc::Rc;
use std::task::Poll;

use scion_core::{Bloc, Effect, LifecycleEvent, Signal, UiContext};
use scion_store_contract::catalog::{Catalog, Line};
use scion_store_contract::access::{Entitlement, Fact};
use scion_store_contract::claim::{Claim, Claimed};
use scion_store_contract::tally::key;
use scion_store_contract::{Checked, Period, Product, ProductId, ProductKind, Purchase, Shop as Which};

use crate::error::{StoreError, Why};
use crate::jobs::Jobs;
use crate::ledger::{Granted, Keep, Ledger, Open, SecureKeep, is_paid};
use crate::server::Server;
use crate::shop::{Event, Later, Order, Shelf, Shop};

/// What the app does itself for a purchase, such as a line in its own database.
///
/// It is called before the purchase is written down and finished. **It can be called twice for one purchase**, when the
/// app ends in between, so it has to look for [`Purchase::id`] first. Coins and access need none of this: the book of
/// the store has them.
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
}

/// The last thing that happened after somebody tapped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// A purchase ended.
    Purchase(ProductId, Result<Bought, StoreError>),
    /// The purchases were asked for again. How many there are.
    Restore(Result<usize, StoreError>),
}

struct Inner {
    catalog: Catalog,
    shop: Rc<dyn Shop>,
    server: Option<Rc<dyn Server>>,
    deliver: Option<Deliver>,
    ledger: RefCell<Ledger>,
    /// Since when what is heard is not cached.
    opened: u64,
    jobs: Jobs,
    /// The purchases that are being given now.
    given_now: RefCell<BTreeSet<String>>,
    /// The purchases that the store is being told of now.
    settling: RefCell<BTreeSet<String>>,
    /// How often the server was asked for nothing, by purchase.
    asked: RefCell<BTreeMap<String, u32>>,
    /// The groups of the subscriptions that were seen.
    groups: RefCell<BTreeSet<String>>,
    is_looking: Cell<bool>,
    /// Set by each change of the book, and read by whoever shows something of it.
    turn: Signal<u64>,
    window: Signal<Window>,
    buying: Signal<Option<ProductId>>,
    said: Signal<Option<Said>>,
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
    /// What the app does itself.
    pub deliver: Option<Deliver>,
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
            Self(Rc::new(Inner {
                catalog,
                opened: shop.now_ms(),
                shop,
                server: setup.server,
                deliver: setup.deliver,
                ledger: RefCell::new(ledger),
                jobs: Jobs::default(),
                given_now: RefCell::default(),
                settling: RefCell::default(),
                asked: RefCell::default(),
                groups: RefCell::default(),
                is_looking: Cell::new(false),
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
        ledger.borrow().entitlement(|product| catalog.opens(product, name), shop.now_ms(), *opened)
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
        self.0.ledger.borrow().balance(name)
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
        self.0.ledger.borrow().is_open(product)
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

    // ---- What a person asks for ----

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

    /// Asks the store for what was bought before, from a tap. Apple wants a button for it, and asks for the password.
    pub fn restore(&self) {
        let store = self.clone();
        self.0.jobs.push(async move {
            let end = match store.0.shop.restore().await {
                Ok(purchases) => {
                    let count = purchases.len();
                    store.take_all(purchases).await;
                    store.look_at_statuses().await;
                    Ok(count)
                }
                Err(error) => Err(error),
            };
            store.say(Said::Restore(end));
        });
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
            store.sweep().await;
            store.look_at_statuses().await;
            store.0.is_looking.set(false);
        });
    }

    /// Spends `units` of what is counted, if there are so many.
    ///
    /// # Errors
    /// When it could not be written down. Then nothing was spent.
    pub fn spend(&self, name: &str, units: u32) -> Result<bool, StoreError> {
        let spent = self.0.ledger.borrow_mut().spend(name, units);
        self.changed();
        spent
    }

    /// Stops saying that a purchase of `product` waits. If it comes, it is given all the same.
    pub fn dismiss(&self, product: &ProductId) {
        let _ = self.0.ledger.borrow_mut().dismiss(product);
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
        let latest = self.0.ledger.borrow().latest(product);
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

    fn start(&self) {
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
        let mut events = self.0.shop.events();
        while let Some(event) = poll_fn(|cx| events.poll_next(cx)).await {
            match event {
                Ok(Event::Purchase(purchase)) => {
                    let _ = self.take(purchase).await;
                }
                Ok(Event::Status(fact)) => self.learn(fact),
                // Apple says it once at every start. What is in the window stays there until there is something newer.
                Ok(Event::PricesChanged) => {
                    let store = self.clone();
                    self.0.jobs.push(async move { store.load().await });
                }
                Ok(Event::Asked(product)) => {
                    if let Some(line) = self.0.catalog.of_store(self.shop(), &product) {
                        self.buy(line.id.clone());
                    }
                }
                // The stream is over. What it would have said is found when the app comes back.
                Err(_) => return,
            }
        }
    }

    /// Looks again when something ends by itself. The date is the store's, and it may have a newer one.
    async fn watch_the_clock(&self) {
        const HOUR: u64 = 3_600_000;
        loop {
            let now = self.now_ms();
            let end = self.0.ledger.borrow().next_end(now);
            // The book can learn of an earlier end, so it is read again when it changes.
            let turn = self.0.turn.get_untracked();
            let mut sleep = self.0.shop.sleep(end.map_or(24 * HOUR, |end| end - now));
            let is_over = poll_fn(|cx| {
                if self.0.turn.get_untracked() != turn && self.0.ledger.borrow().next_end(self.now_ms()) != end {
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
        let is_doubtful = self.0.ledger.borrow().is_open(&line.id).is_some();
        if is_doubtful && self.came_after_all(&line).await {
            return Ok(Bought::Given);
        }
        let error = match self.0.shop.purchase(&line, &order).await {
            Ok(purchase) => return self.take(purchase).await,
            Err(error) => error,
        };
        let open = match error.why {
            Why::Waiting => Some(Open::Waiting),
            _ if error.is_open() => Some(Open::NoAnswer),
            _ => None,
        };
        if let Some(open) = open {
            let _ = self.0.ledger.borrow_mut().mark_open(&line.id, open, self.now_ms());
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

    /// Whether the store has a purchase of `line` that nobody had heard of.
    async fn came_after_all(&self, line: &Line) -> bool {
        self.sweep().await.contains(&line.id)
    }

    /// Takes everything the store has. Returns the products of what was new.
    async fn sweep(&self) -> BTreeSet<ProductId> {
        let mut new = BTreeSet::new();
        for list in [self.0.shop.unfinished().await, self.0.shop.owned().await] {
            // An error and an empty list are the same here: nobody said anything.
            new.extend(self.take_all(list.unwrap_or_default()).await);
        }
        new
    }

    async fn take_all(&self, purchases: Vec<Purchase>) -> BTreeSet<ProductId> {
        let mut new = BTreeSet::new();
        for purchase in purchases {
            let was_known = self.0.ledger.borrow().has(&purchase);
            let products: Vec<ProductId> = self.items(&purchase).into_iter().map(|(line, _)| line.id).collect();
            if self.take(purchase).await.is_ok() && !was_known {
                new.extend(products);
            }
        }
        new
    }

    fn items(&self, purchase: &Purchase) -> Vec<(Line, u32)> {
        self.0.catalog.items(purchase)
    }

    fn learn(&self, fact: Fact) {
        let Some(line) = self.0.catalog.of_store(fact.shop, &fact.product) else { return };
        let fact = Fact { product: line.id.clone(), ..fact };
        let _ = self.0.ledger.borrow_mut().learn(fact);
        self.changed();
    }

    async fn look_at_statuses(&self) {
        let groups: Vec<String> = self.0.groups.borrow().iter().cloned().collect();
        for fact in self.0.shop.statuses(&groups).await.unwrap_or_default() {
            self.learn(fact);
        }
    }

    /// Gives a purchase, whichever way it came: believe it, ask the server, write it down, and only then finish it.
    async fn take(&self, purchase: Purchase) -> Result<Bought, StoreError> {
        let name = key(&purchase);
        // The same purchase comes from the sheet and as an event, and while the first asks the server the second waits.
        poll_fn(|_| if self.0.given_now.borrow().contains(&name) { Poll::Pending } else { Poll::Ready(()) }).await;
        self.0.given_now.borrow_mut().insert(name.clone());
        let _turn = Turn { store: self, name };
        if let Some(group) = &purchase.group {
            self.0.groups.borrow_mut().insert(group.clone());
        }

        let items = self.items(&purchase);
        if items.is_empty() {
            let what = purchase.product().map_or_else(String::new, ToString::to_string);
            return Err(StoreError::new(Why::NotInCatalog, format!("bought `{what}`, which [store.products] does not have; it is not finished")));
        }
        if !is_paid(&purchase) {
            for (line, _) in &items {
                let _ = self.0.ledger.borrow_mut().mark_open(&line.id, Open::Waiting, self.now_ms());
            }
            self.changed();
            return Err(StoreError::new(Why::Waiting, "the store waits for the money"));
        }
        let confirmed = match &self.0.server {
            Some(_) => Some(self.claim(&purchase, items[0].0.kind).await),
            None => None,
        };
        match (&confirmed, &purchase.checked) {
            (Some(Ok(claimed)), _) => {
                // Written down before anything is finished, as the rest.
                self.0.ledger.borrow_mut().hear(claimed, self.now_ms())?;
            }
            (Some(Err(error)), _) if matches!(error.why, Why::Refused(_)) => return Err(error.clone()),
            (_, Checked::Refused(why)) => {
                return Err(StoreError::new(Why::Verification(why.clone()), "the store's signature is not right; nothing was given or finished"));
            }
            (Some(Err(_)), checked) => {
                self.ask_the_server_again(&purchase);
                // What the phone checked itself opens the door meanwhile. What is counted waits, and so does the end.
                if *checked == Checked::Verified {
                    self.learn_from(&purchase, &items);
                }
                return Ok(Bought::Confirming);
            }
            (None, _) => {}
        }
        if let Some(deliver) = &self.0.deliver {
            deliver(&purchase).await?;
        }
        // The server counts what an account has, if there is one, and its number has just been written down.
        let is_counted_there = matches!(&confirmed, Some(Ok(claimed)) if !claimed.balances.is_empty());
        let counted: Vec<(Line, u32)> = if is_counted_there { uncounted(&items) } else { items };
        let granted = self.0.ledger.borrow_mut().give(&purchase, &counted, self.0.catalog.partial_refund, self.now_ms())?;
        self.changed();
        if matches!(&confirmed, Some(Ok(claimed)) if claimed.is_settled) {
            let _ = self.0.ledger.borrow_mut().settled(&granted);
        } else if !granted.is_settled() {
            self.settle(granted);
        }
        Ok(Bought::Given)
    }

    fn learn_from(&self, purchase: &Purchase, items: &[(Line, u32)]) {
        for (line, _) in items {
            let lasts = line.period.map(Period::about_ms);
            if let Some(fact) = Fact::of(purchase, &line.id, line.kind, lasts, self.0.catalog.partial_refund, self.now_ms()) {
                let _ = self.0.ledger.borrow_mut().learn(fact);
            }
        }
        self.changed();
    }

    async fn claim(&self, purchase: &Purchase, kind: ProductKind) -> Result<Claimed, StoreError> {
        match &self.0.server {
            Some(server) => server.claim(Claim::of(purchase, kind)).await,
            None => Err(StoreError::new(Why::NoAnswer, "there is no server")),
        }
    }

    /// Brings the purchase again in a while, for as long as it takes. The claim can be repeated.
    fn ask_the_server_again(&self, purchase: &Purchase) {
        let (store, purchase) = (self.clone(), purchase.clone());
        let claim = format!("claim {}", purchase.id.as_str());
        if !self.0.settling.borrow_mut().insert(claim.clone()) {
            return;
        }
        let times = *self.0.asked.borrow_mut().entry(claim.clone()).and_modify(|times| *times += 1).or_insert(0);
        self.0.jobs.push(async move {
            // Half a minute, and twice as long each time, up to an hour. Coming back to the app asks at once.
            store.0.shop.sleep(30_000 << times.min(7)).await;
            store.0.settling.borrow_mut().remove(&claim);
            let _ = store.take(purchase).await;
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
                wait = (wait * 2).min(3_600_000);
            }
            let _ = store.0.ledger.borrow_mut().settled(&granted);
            store.0.settling.borrow_mut().remove(&id);
        });
    }
}

/// `items` without what is counted, for a phone whose server counts.
fn uncounted(items: &[(Line, u32)]) -> Vec<(Line, u32)> {
    let without = |line: &Line| if line.kind == ProductKind::Consumable { 0 } else { line.units };
    items.iter().map(|(line, quantity)| (Line { units: without(line), ..line.clone() }, *quantity)).collect()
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
