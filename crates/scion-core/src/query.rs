//! Declarative async data-fetching cache (`Query<T>`) built on reactive [`Signal`]s, with
//! stale-while-revalidate semantics.
//!
//! The query holds a `Signal<QueryState<T>>`; a UI closure reads [`Query::state`] reactively and
//! re-renders only when the state slice changes. Background fetches transition the state machine:
//! a refetch while data is already present keeps serving the previous value as [`QueryState::Stale`]
//! until the new value resolves (stale-while-revalidate).
//!
//! Three things hold for every request, whoever sends it:
//!
//! - **It ends.** A request nobody answers is over after its deadline, one whose task is cancelled is
//!   over at once, and both say [`Failure::Inconclusive`]. No spinner is left behind.
//! - **The last one counts.** A new request supersedes the one that is out: that one is dropped, and
//!   its answer is ignored if it comes in anyway.
//! - **What went wrong is kept.** [`Query::failure`] says why the last request failed, also when an
//!   older value is still on screen.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::task::{Context, Poll, Waker};

use crate::failure::Failure;
use crate::runtime::{Runtime, UiContext};
use crate::signal::{Signal, SignalStore, active_store, enter_store, spawn};
use crate::timer::{Timer, sleep_ms};

/// How long a query waits for an answer (ms) unless it is told otherwise. `scion::net` gives up on a
/// silent connection earlier; this one also ends what never got that far.
pub const QUERY_DEADLINE_MS: u64 = 60_000;

/// Lifecycle state of a [`Query<T>`].
#[derive(Clone, Debug, PartialEq)]
pub enum QueryState<T> {
    /// No fetch has been requested yet.
    Idle,
    /// A fetch is in flight and no cached value is available.
    Loading,
    /// A fresh value is available. When the last fetch failed this is the one from before it, and
    /// [`Query::failure`] says so.
    Ready(T),
    /// A cached value is being served while a background revalidation is in flight.
    Stale(T),
    /// The last fetch gave no value and there is none from before; the string is the message of
    /// [`Query::failure`].
    Error(String),
}

impl<T> QueryState<T> {
    /// Returns the currently available value, fresh ([`QueryState::Ready`]) or stale
    /// ([`QueryState::Stale`]).
    pub fn value(&self) -> Option<&T> {
        match self {
            QueryState::Ready(v) | QueryState::Stale(v) => Some(v),
            _ => None,
        }
    }

    /// Returns `true` while a fetch is in flight (`Loading`, or `Stale` revalidating).
    pub fn is_fetching(&self) -> bool {
        matches!(self, QueryState::Loading | QueryState::Stale(_))
    }
}

/// The request that is out, if one is.
struct Flight<T> {
    /// Names the request whose answer counts.
    turn: Cell<u64>,
    is_out: Cell<bool>,
    /// Whether it got as far as being sent.
    was_sent: Cell<bool>,
    /// The value before a [`Query::change`] that is not confirmed yet.
    before: RefCell<Option<T>>,
    deadline: RefCell<Option<Timer>>,
    waker: RefCell<Option<Waker>>,
}

impl<T> Flight<T> {
    fn new() -> Self {
        Self {
            turn: Cell::new(0),
            is_out: Cell::new(false),
            was_sent: Cell::new(false),
            before: RefCell::new(None),
            deadline: RefCell::new(None),
            waker: RefCell::new(None),
        }
    }

    fn is_current(&self, turn: u64) -> bool {
        self.is_out.get() && self.turn.get() == turn
    }

    fn is_change(&self) -> bool {
        self.before.borrow().is_some()
    }

    /// Ends the request that is out. Its task wakes up, finds that it is over, and drops it.
    fn end(&self) {
        self.turn.set(self.turn.get() + 1);
        self.is_out.set(false);
        self.was_sent.set(false);
        drop(self.before.take());
        drop(self.deadline.take());
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }

    /// Why a request that is cancelled now has no answer.
    fn cancelled(&self) -> Failure {
        if self.was_sent.get() {
            Failure::Inconclusive("cancelled before the answer came".to_owned())
        } else {
            Failure::NotExecuted("cancelled before it was sent".to_owned())
        }
    }
}

/// `Copy` handle to a declarative async query cache. Clone/capture it freely into callbacks; it is
/// backed by reactive [`Signal`]s in the [`Runtime`] arena.
pub struct Query<T: Clone + 'static> {
    state: Signal<QueryState<T>>,
    failure: Signal<Option<Failure>>,
    flight: Signal<Rc<Flight<T>>>,
}

impl<T: Clone + 'static> Copy for Query<T> {}

impl<T: Clone + 'static> Clone for Query<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Clone + 'static> Query<T> {
    /// Creates a new idle query backed by reactive signals in `rt`.
    #[track_caller]
    pub fn new(rt: &Runtime) -> Self {
        Self {
            state: rt.create_signal(QueryState::Idle),
            failure: rt.create_signal(None),
            flight: rt.create_signal(Rc::new(Flight::new())),
        }
    }

    /// Creates a new idle query scoped to the current [`UiContext`] (survives hot reloads and is
    /// disposed automatically when its [`UiContext::keyed`] screen pops).
    #[track_caller]
    pub fn create(cx: &mut UiContext<'_>) -> Self {
        Self {
            state: cx.use_state(QueryState::Idle),
            failure: cx.use_state(None),
            flight: cx.use_state(Rc::new(Flight::new())),
        }
    }

    /// Spawns an async fetch owned by `cx`'s scope, transitioning this query through
    /// `Loading`/`Stale` -> `Ready` or `Error`. Cancelled automatically if the screen pops, and over
    /// after [`QUERY_DEADLINE_MS`] when nothing answers. From a tap handler, which has no `cx`, use
    /// [`Self::reload`].
    ///
    /// The error is anything that can be printed, or a [`Failure`] that says what kind it was.
    pub fn load<E, F, Fut>(self, cx: &mut UiContext<'_>, fetch: F) -> crate::TaskId
    where
        E: Into<Failure>,
        F: FnOnce() -> Fut + 'static,
        Fut: Future<Output = Result<T, E>> + 'static,
    {
        self.load_within(cx, QUERY_DEADLINE_MS, fetch)
    }

    /// [`Self::load`] with its own deadline, for a download that may take longer or an answer that is
    /// of no use after a second.
    pub fn load_within<E, F, Fut>(self, cx: &mut UiContext<'_>, deadline_ms: u64, fetch: F) -> crate::TaskId
    where
        E: Into<Failure>,
        F: FnOnce() -> Fut + 'static,
        Fut: Future<Output = Result<T, E>> + 'static,
    {
        let turn = self.begin(deadline_ms);
        cx.spawn(self.request(turn, async move { fetch().await.map_err(|error| -> Failure { error.into() }) }))
    }

    /// [`Self::load`] from anywhere on the UI thread: a retry button, pull to refresh, an effect.
    ///
    /// ```
    /// use scion_core::{QueryState, Runtime};
    /// let mut rt = Runtime::new();
    /// let (query, retry) = rt.build(|cx| {
    ///     let query = cx.use_query::<u32>();
    ///     let retry = cx.button("Try again").on_tap(move || query.reload(|| async { Ok::<_, String>(7) })).id();
    ///     (query, retry)
    /// });
    /// rt.flush_mutations();
    /// assert!(rt.tap(retry));
    /// assert_eq!(query.state_untracked(), QueryState::Loading);
    /// rt.flush_mutations();
    /// assert_eq!(query.state_untracked(), QueryState::Ready(7));
    /// ```
    pub fn reload<E, F, Fut>(self, fetch: F)
    where
        E: Into<Failure>,
        F: FnOnce() -> Fut + 'static,
        Fut: Future<Output = Result<T, E>> + 'static,
    {
        if let Some(turn) = self.begin(QUERY_DEADLINE_MS) {
            spawn(self.request(Some(turn), async move { fetch().await.map_err(|error| -> Failure { error.into() }) }));
        }
    }

    /// Like [`Self::load`], retrying failed attempts up to `retries` times with exponential backoff
    /// (`base_delay_ms * 2^attempt`) on the seekable [`crate::VirtualClock`]. Cancelled
    /// automatically if the enclosing [`UiContext::keyed`] screen pops while waiting or fetching.
    /// Each attempt has [`QUERY_DEADLINE_MS`].
    ///
    /// Only a [`Failure::Failed`] is tried again ([`Failure::may_retry`]). An attempt without an answer
    /// is not: it may have taken effect.
    pub fn load_with_retry<E, F, Fut>(
        self,
        cx: &mut UiContext<'_>,
        retries: u32,
        base_delay_ms: u64,
        mut fetch: F,
    ) -> crate::TaskId
    where
        E: Into<Failure>,
        F: FnMut() -> Fut + 'static,
        Fut: Future<Output = Result<T, E>> + 'static,
    {
        let turn = self.begin(QUERY_DEADLINE_MS);
        cx.spawn(self.request(turn, async move {
            let mut attempt: u32 = 0;
            loop {
                let failure: Failure = match fetch().await {
                    Ok(value) => return Ok(value),
                    Err(error) => error.into(),
                };
                if attempt >= retries || !failure.may_retry() {
                    return Err(failure);
                }
                let delay = base_delay_ms.saturating_mul(1u64 << attempt.min(10));
                attempt += 1;
                if let Some(turn) = turn {
                    self.expect_answer(turn, delay.saturating_add(QUERY_DEADLINE_MS));
                }
                sleep_ms(delay).await;
            }
        }))
    }

    /// Shows a change before the server has confirmed it: `apply` edits the value on screen at once,
    /// `send` asks for the change and answers with the value the server has now. When it fails, or
    /// nothing answers, the value from before is back and [`Self::failure`] says why. After a
    /// [`Failure::Inconclusive`] the server may have made the change all the same: load again.
    ///
    /// One change at a time. A load that is out is dropped, since its answer is older than the change;
    /// a load that comes while the change is out does nothing, since the change brings a newer value.
    ///
    /// # Errors
    /// [`Failure::NotExecuted`], with nothing applied or sent, while another change is out or before
    /// there is a value to change.
    ///
    /// ```
    /// use scion_core::{Failure, QueryState, Runtime};
    /// let mut rt = Runtime::new();
    /// let likes = rt.build(|cx| cx.use_query::<u32>());
    /// likes.resolve(41);
    /// likes.change(|n| *n += 1, || async { Err::<u32, _>("offline") }).unwrap();
    /// assert_eq!(likes.state_untracked(), QueryState::Stale(42), "on screen already");
    /// rt.flush_mutations();
    /// assert_eq!(likes.state_untracked(), QueryState::Ready(41), "and taken back");
    /// assert_eq!(likes.failure(), Some(Failure::Failed("offline".into())));
    /// ```
    pub fn change<E, F, Fut>(self, apply: impl FnOnce(&mut T), send: F) -> Result<(), Failure>
    where
        E: Into<Failure>,
        F: FnOnce() -> Fut + 'static,
        Fut: Future<Output = Result<T, E>> + 'static,
    {
        let refused = |why: &str| Err(Failure::NotExecuted(why.to_owned()));
        let Some(flight) = self.flight.peek() else { return refused("the screen it belongs to is closed") };
        if flight.is_change() {
            return refused("the last change is still on its way");
        }
        let Some(before) = self.state.with_untracked(|state| state.value().cloned()) else {
            return refused("there is nothing to change yet");
        };
        let Some(turn) = self.begin(QUERY_DEADLINE_MS) else { return refused("the last change is still on its way") };
        flight.before.replace(Some(before));
        self.state.update(|state| {
            if let QueryState::Stale(value) = state {
                apply(value);
            }
        });
        spawn(self.request(Some(turn), async move { send().await.map_err(|error| -> Failure { error.into() }) }));
        Ok(())
    }

    /// Drops the request that is out, if one is. A value from before stays; [`Self::failure`] says
    /// [`Failure::Inconclusive`] when the request had been sent, [`Failure::NotExecuted`] when not.
    pub fn cancel(self) {
        if let Some(flight) = self.flight.peek() {
            self.finish(&flight, flight.turn.get(), Err(flight.cancelled()));
        }
    }

    /// Returns the backing [`Signal`] for reactive subscription in a UI closure.
    pub fn signal(&self) -> Signal<QueryState<T>> {
        self.state
    }

    /// Reads the current state, subscribing the active reactive node.
    pub fn state(&self) -> QueryState<T> {
        self.state.get()
    }

    /// Reads the current state without registering a reactive dependency.
    pub fn state_untracked(&self) -> QueryState<T> {
        self.state.get_untracked()
    }

    /// Why the last request has no result, subscribing the active reactive node. `None` before the
    /// first one, while one is out, and after one that passed.
    ///
    /// A screen that keeps showing [`QueryState::Ready`] after a failed refresh asks this whether to
    /// say that what it shows is old.
    pub fn failure(&self) -> Option<Failure> {
        self.failure.get()
    }

    /// Begins a fetch: `Idle`/`Error` -> `Loading`; an existing `Ready(v)`/`Stale(v)` is kept as
    /// `Stale(v)` so the UI keeps rendering the cached value while revalidating.
    ///
    /// It asks nobody for anything. Call it only where something else answers with [`Self::resolve`]
    /// or [`Self::fail`], such as an [`crate::Effect::task`]; otherwise it is over after
    /// [`QUERY_DEADLINE_MS`] with [`Failure::Inconclusive`].
    pub fn begin_load(&self) {
        if self.begin(QUERY_DEADLINE_MS).is_some()
            && let Some(flight) = self.flight.peek()
        {
            flight.was_sent.set(true);
        }
    }

    /// Resolves the fetch with a fresh value (`-> Ready(value)`). A request that is out is superseded.
    pub fn resolve(&self, value: T) {
        if let Some(flight) = self.flight.peek() {
            flight.end();
            self.failure.set_if_changed(None);
            self.state.set(QueryState::Ready(value));
        }
    }

    /// Fails the fetch. A previously cached value goes back to `Ready(v)`: the UI keeps showing
    /// data and `is_fetching` ends. Otherwise the state becomes `Error(message)`. [`Self::failure`]
    /// keeps the reason either way.
    pub fn fail(&self, why: impl Into<Failure>) {
        if let Some(flight) = self.flight.peek() {
            flight.is_out.set(true);
            self.finish(&flight, flight.turn.get(), Err(why.into()));
        }
    }

    /// Triggers a revalidation (alias of [`Self::begin_load`]); pair with an [`crate::Effect::task`]
    /// that calls [`Self::resolve`] / [`Self::fail`] on completion.
    pub fn refetch(&self) {
        self.begin_load();
    }

    /// Marks any cached value stale and begins a background revalidation.
    pub fn invalidate(&self) {
        self.begin_load();
    }

    /// Supersedes the request that is out and returns the number of the new one. `None` while a change
    /// is on its way, which must not be dropped, or once the query is disposed.
    fn begin(self, deadline_ms: u64) -> Option<u64> {
        let flight = self.flight.peek().filter(|flight| !flight.is_change())?;
        flight.end();
        flight.is_out.set(true);
        let turn = flight.turn.get();
        self.expect_answer(turn, deadline_ms);
        self.failure.set_if_changed(None);
        self.state.update(|state| {
            *state = match std::mem::replace(state, QueryState::Loading) {
                QueryState::Ready(v) | QueryState::Stale(v) => QueryState::Stale(v),
                _ => QueryState::Loading,
            };
        });
        Some(turn)
    }

    /// Ends request `turn` in `ms` if it is still out by then.
    fn expect_answer(self, turn: u64, ms: u64) {
        let Some(flight) = self.flight.peek().filter(|flight| flight.is_current(turn)) else { return };
        let timer = Timer::start(ms, move || {
            if let Some(flight) = self.flight.peek() {
                self.finish(&flight, turn, Err(Failure::Inconclusive("no answer came in time".to_owned())));
            }
        });
        drop(flight.deadline.replace(Some(timer)));
    }

    /// Takes the answer of request `turn`, unless that one is no longer the one that counts.
    fn finish(self, flight: &Flight<T>, turn: u64, result: Result<T, Failure>) {
        if !flight.is_current(turn) {
            return;
        }
        let before = flight.before.take();
        flight.end();
        match result {
            Ok(value) => {
                self.failure.set_if_changed(None);
                self.state.set(QueryState::Ready(value));
            }
            Err(why) => {
                self.state.update(|state| {
                    let shown = match std::mem::replace(state, QueryState::Idle) {
                        QueryState::Ready(v) | QueryState::Stale(v) => Some(v),
                        _ => None,
                    };
                    *state = match before.or(shown) {
                        Some(value) => QueryState::Ready(value),
                        None => QueryState::Error(why.message().to_owned()),
                    };
                });
                self.failure.set(Some(why));
            }
        }
    }

    fn request(
        self,
        turn: Option<u64>,
        answer: impl Future<Output = Result<T, Failure>> + 'static,
    ) -> Request<T> {
        Request { query: self, flight: self.flight.peek(), store: active_store(), turn, answer: Box::pin(answer) }
    }
}

/// One request of a [`Query`], as the task that waits for its answer. It ends early when it is
/// superseded, and tells the query when it is dropped before the answer came.
struct Request<T: Clone + 'static> {
    query: Query<T>,
    flight: Option<Rc<Flight<T>>>,
    /// The arena of `query`. A task can be dropped while another runtime is the active one, whose
    /// signals have the same ids.
    store: Option<Weak<RefCell<SignalStore>>>,
    /// `None` for one that was not allowed to start.
    turn: Option<u64>,
    answer: Pin<Box<dyn Future<Output = Result<T, Failure>>>>,
}

impl<T: Clone + 'static> Request<T> {
    /// The flight, as long as this is the request that counts.
    fn current(&self) -> Option<(Rc<Flight<T>>, u64)> {
        let (flight, turn) = (self.flight.as_ref()?, self.turn?);
        flight.is_current(turn).then(|| (Rc::clone(flight), turn))
    }
}

impl<T: Clone + 'static> Future for Request<T> {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let Some((flight, turn)) = self.current() else { return Poll::Ready(()) };
        flight.waker.replace(Some(cx.waker().clone()));
        flight.was_sent.set(true);
        let Poll::Ready(result) = self.answer.as_mut().poll(cx) else { return Poll::Pending };
        if flight.is_current(turn) {
            // It ends here, so it need not be woken to notice.
            drop(flight.waker.take());
        }
        self.query.finish(&flight, turn, result);
        Poll::Ready(())
    }
}

impl<T: Clone + 'static> Drop for Request<T> {
    fn drop(&mut self) {
        let Some((flight, turn)) = self.current() else { return };
        let Some(store) = self.store.as_ref().and_then(Weak::upgrade) else { return };
        let _store = enter_store(&store);
        drop(flight.waker.take());
        self.query.finish(&flight, turn, Err(flight.cancelled()));
    }
}
