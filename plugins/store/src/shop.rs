//! What a store has to be able to do. The App Store, Play and the fake store each implement [`Shop`].

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use scion_store_contract::catalog::Line;
use scion_store_contract::access::Fact;
use scion_store_contract::{Product, ProductId, Purchase, PurchaseId};
use sha2::{Digest, Sha256};

use crate::error::{StoreError, Why};
use crate::ledger::Granted;

/// An answer that comes later. It is polled on the UI thread.
pub type Later<T> = Pin<Box<dyn Future<Output = Result<T, StoreError>>>>;

/// Something that is over after a while.
pub type Wait = Pin<Box<dyn Future<Output = ()>>>;

/// An answer that is there already.
pub fn now<T: 'static>(answer: Result<T, StoreError>) -> Later<T> {
    Box::pin(std::future::ready(answer))
}

/// What the store has of what was asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shelf {
    /// What it has, by the names of the app.
    pub products: Vec<Product>,
    /// What it did not bring. Some of them: a fault in the store's console. All of them: that, or no connection.
    pub missing: Vec<ProductId>,
}

/// The account of the app that something is bought for, so that a server can tell whose it is.
///
/// There is no way to make one from any text: Google blocks a purchase with an email address in it, and Apple
/// takes nothing but a UUID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account(String);

impl Account {
    /// A UUID that the app's server gave this account.
    #[must_use]
    pub fn issued(uuid: &str) -> Option<Self> {
        let groups: Vec<&str> = uuid.split('-').collect();
        let is_hex = groups.iter().all(|group| group.bytes().all(|b| b.is_ascii_hexdigit()));
        let lengths: Vec<usize> = groups.iter().map(|group| group.len()).collect();
        (is_hex && lengths == [8, 4, 4, 4, 12]).then(|| Self(uuid.to_ascii_lowercase()))
    }

    /// A UUID from the SHA-256 of `app` and the id the app has for the account. The same two always give the
    /// same one, and nobody can read the id out of it.
    #[must_use]
    pub fn derived(app: &str, user: &str) -> Self {
        let mut bytes: [u8; 32] = Sha256::new().chain_update(app).chain_update([0]).chain_update(user).finalize().into();
        // Version 8, "custom", and the usual variant.
        bytes[6] = bytes[6] & 0x0f | 0x80;
        bytes[8] = bytes[8] & 0x3f | 0x80;
        let hex: String = bytes[..16].iter().map(|b| format!("{b:02x}")).collect();
        Self(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
    }

    /// The UUID.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Which offer to buy with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OfferChoice {
    /// One of the offers of Play, by its token.
    Play(String),
    /// Apple's promotional offer, signed by the app's server.
    Promotional {
        /// Its id in App Store Connect.
        id: String,
        /// The signature.
        jws: String,
    },
    /// Apple's offer for people who left. iOS 18.
    WinBack(String),
    /// Whether the introductory offer applies, as the app's server decided it.
    Introductory {
        /// The signature.
        jws: String,
    },
}

/// How Play moves somebody from one plan to another. Apple decides that itself, inside the group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Now, and what is left of the old one becomes time on the new one.
    WithTime,
    /// Now, and the difference is paid now. Only to a plan that costs more.
    PayTheDifference,
    /// Now, and the new price is paid now, with time for what is left of the old one.
    PayInFull,
    /// When the old one ends. For a cheaper plan.
    AtRenewal,
}

/// What somebody wants to buy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    /// The product, by the name the app has for it.
    pub product: ProductId,
    /// How many. **Only Apple lets the app say so**; at Play the customer chooses, and one is asked for.
    pub quantity: u32,
    /// Whose it will be. **The store sets it** to the account it was opened for, whatever is here.
    pub account: Option<Account>,
    /// With which offer.
    pub offer: Option<OfferChoice>,
    /// The plan it replaces. **Only Play asks.**
    pub replaces: Option<(PurchaseId, Move)>,
}

impl Order {
    /// One of `product`, at the ordinary price or with Apple's introductory offer.
    #[must_use]
    pub fn new(product: impl Into<ProductId>) -> Self {
        Self { product: product.into(), quantity: 1, account: None, offer: None, replaces: None }
    }

    /// With this offer.
    #[must_use]
    pub fn offer(mut self, offer: OfferChoice) -> Self {
        self.offer = Some(offer);
        self
    }

    /// This many of a consumable. See [`Self::quantity`].
    #[must_use]
    pub const fn quantity(mut self, quantity: u32) -> Self {
        self.quantity = quantity;
        self
    }

    /// In place of the plan bought with `purchase`. [`Store::change_plan`](crate::Store::change_plan) finds that by itself.
    #[must_use]
    pub fn replaces(mut self, purchase: PurchaseId, how: Move) -> Self {
        self.replaces = Some((purchase, how));
        self
    }
}

impl<T: Into<ProductId>> From<T> for Order {
    fn from(product: T) -> Self {
        Self::new(product)
    }
}

/// What a store says without being asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A purchase from anywhere: another device, a parent who said yes, a renewal, a refund. The same one can come
    /// more than once.
    Purchase(Purchase),
    /// How a subscription stands now.
    Status(Fact),
    /// The country of the account changed, and the prices with it.
    PricesChanged,
    /// Somebody tapped a product in the App Store. The app opens its screen for it and buys it from there.
    Asked(ProductId),
}

/// The events of a store. Dropping it ends them.
pub trait Events {
    /// The next one. `None`: there will be no more.
    fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Event, StoreError>>>;
}

/// The events of a store that has none.
pub struct NoEvents;

impl Events for NoEvents {
    fn poll_next(&mut self, _: &mut Context<'_>) -> Poll<Option<Result<Event, StoreError>>> {
        Poll::Ready(None)
    }
}

fn unsupported<T: 'static>(what: &str) -> Later<T> {
    now(Err(StoreError::new(Why::Unsupported, format!("this store has no {what}"))))
}

/// One store. Its answers are facts and its implementation takes no decision: when to ask, whom to believe and
/// when to finish is the engine's.
pub trait Shop {
    /// Which one it is.
    fn shop(&self) -> scion_store_contract::Shop;

    /// The time of day, in milliseconds since 1970. The fake store has its own.
    fn now_ms(&self) -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| u64::try_from(time.as_millis()).unwrap_or(u64::MAX))
    }

    /// Waits. A timer of the runtime would keep the display awake for as long, and a subscription can have a month
    /// to go, so this is a thread that sleeps. The fake store waits on the virtual clock.
    fn sleep(&self, ms: u64) -> Wait {
        Box::pin(Nap::new(ms))
    }

    /// The products in `lines`, under the names of the app, and which of them the store does not have.
    fn products(&self, lines: &[Line]) -> Later<Shelf>;

    /// Shows the sheet and waits for the customer. **`Ok` says that the store took it, and nothing more.**
    fn purchase(&self, line: &Line, order: &Order) -> Later<Purchase>;

    /// What was bought and never finished.
    fn unfinished(&self) -> Later<Vec<Purchase>>;

    /// What the store says this account has. **An empty list says nothing**: Apple's cannot report an error.
    fn owned(&self) -> Later<Vec<Purchase>>;

    /// What was taken back, as far as this store lists it: also what was finished long ago, and while the app was closed.
    fn refunded(&self) -> Later<Vec<Purchase>> {
        now(Ok(Vec::new()))
    }

    /// Whether this copy of the app buys in the sandbox, such as one from TestFlight. `None`: nobody can tell.
    fn is_test(&self) -> Later<Option<bool>> {
        now(Ok(None))
    }

    /// How the subscriptions of these groups stand. The products are under the ids of the store.
    fn statuses(&self, groups: &[String]) -> Later<Vec<Fact>> {
        let _ = groups;
        now(Ok(Vec::new()))
    }

    /// Tells the store that a purchase was delivered: Apple's `finish`, Play's `acknowledge`, and `consume` for
    /// what can be bought again. A [`Granted`] can only be had from the ledger, after it was written down.
    fn settle(&self, granted: &Granted) -> Later<()>;

    /// Asks the store again, with the customer's password if it has to. **Only from a tap.**
    fn restore(&self) -> Later<Vec<Purchase>>;

    /// What comes without being asked for.
    fn events(&self) -> Box<dyn Events>;

    /// Shows the store's own screen to change or cancel a subscription.
    fn manage(&self, line: Option<&Line>) -> Later<()> {
        let _ = line;
        unsupported("screen to manage subscriptions")
    }

    /// Asks Apple for the money back. `Ok`: Apple **has the request**. A refund comes later, as an event.
    fn request_refund(&self, purchase: &PurchaseId) -> Later<()> {
        let _ = purchase;
        unsupported("refund sheet")
    }

    /// Shows the sheet for a code. What it gives comes as an event.
    fn redeem_code(&self) -> Later<()> {
        unsupported("sheet for codes")
    }
}

/// A platform without a store: a desktop, or the browser.
pub(crate) struct NoShop;

impl Shop for NoShop {
    fn shop(&self) -> scion_store_contract::Shop {
        scion_store_contract::Shop::AppStore
    }

    fn products(&self, _: &[Line]) -> Later<Shelf> {
        unsupported("products: this platform has no store")
    }

    fn purchase(&self, _: &Line, _: &Order) -> Later<Purchase> {
        unsupported("purchases: this platform has no store")
    }

    fn unfinished(&self) -> Later<Vec<Purchase>> {
        now(Ok(Vec::new()))
    }

    fn owned(&self) -> Later<Vec<Purchase>> {
        now(Ok(Vec::new()))
    }

    fn settle(&self, _: &Granted) -> Later<()> {
        unsupported("purchases")
    }

    fn restore(&self) -> Later<Vec<Purchase>> {
        unsupported("purchases to restore")
    }

    fn events(&self) -> Box<dyn Events> {
        Box::new(NoEvents)
    }
}

/// A thread that sleeps and then wakes whoever waits.
struct Nap {
    ms: u64,
    shared: Option<Arc<(Mutex<Sleep>, Condvar)>>,
}

#[derive(Default)]
struct Sleep {
    is_over: bool,
    waker: Option<Waker>,
}

impl Nap {
    const fn new(ms: u64) -> Self {
        Self { ms, shared: None }
    }
}

impl Future for Nap {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if let Some(shared) = &self.shared {
            let mut sleep = shared.0.lock().unwrap_or_else(PoisonError::into_inner);
            if sleep.is_over {
                return Poll::Ready(());
            }
            sleep.waker = Some(cx.waker().clone());
            return Poll::Pending;
        }
        let shared = Arc::new((Mutex::new(Sleep { is_over: false, waker: Some(cx.waker().clone()) }), Condvar::new()));
        self.shared = Some(Arc::clone(&shared));
        let ms = Duration::from_millis(self.ms);
        // Where there are no threads it never ends, and the next look at the store does the work.
        let _ = std::thread::Builder::new().name("scion-store-nap".to_owned()).stack_size(64 * 1024).spawn(move || {
            let sleep = shared.0.lock().unwrap_or_else(PoisonError::into_inner);
            let (mut sleep, _) = shared.1.wait_timeout_while(sleep, ms, |sleep| !sleep.is_over).unwrap_or_else(PoisonError::into_inner);
            sleep.is_over = true;
            let waker = sleep.waker.take();
            drop(sleep);
            if let Some(waker) = waker {
                waker.wake();
            }
        });
        Poll::Pending
    }
}

impl Drop for Nap {
    fn drop(&mut self) {
        if let Some(shared) = &self.shared {
            let mut sleep = shared.0.lock().unwrap_or_else(PoisonError::into_inner);
            (sleep.is_over, sleep.waker) = (true, None);
            shared.1.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_a_uuid_and_never_an_address() {
        assert_eq!(Account::issued("ada@example.org"), None);
        assert_eq!(Account::issued("6F9619FF-8B86-D011-B42D-00C04FC964FF").unwrap().as_str(), "6f9619ff-8b86-d011-b42d-00c04fc964ff");
        let derived = Account::derived("dev.scion.demo", "ada@example.org");
        assert_eq!(Account::issued(derived.as_str()).as_ref(), Some(&derived));
        assert_eq!(derived, Account::derived("dev.scion.demo", "ada@example.org"));
        assert_ne!(derived, Account::derived("dev.scion.demo", "bob@example.org"));
        assert!(!derived.as_str().contains("ada"));
    }

    #[test]
    fn a_nap_wakes_its_reader_and_ends_when_nobody_waits() {
        struct Unpark(std::thread::Thread);
        impl std::task::Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
        let mut cx = Context::from_waker(&waker);
        let mut nap = Nap::new(5);
        while Pin::new(&mut nap).poll(&mut cx).is_pending() {
            std::thread::park();
        }
        let mut long = Nap::new(u64::MAX / 2);
        assert!(Pin::new(&mut long).poll(&mut cx).is_pending());
        let shared = Arc::downgrade(long.shared.as_ref().unwrap());
        drop(long);
        while shared.strong_count() > 0 {
            std::thread::yield_now();
        }
    }
}
