//! Declarative async data-fetching cache (`Query<T>`) built on a reactive [`Signal`] and designed
//! to be driven by [`crate::Effect::task`] completions, with stale-while-revalidate semantics.
//!
//! The query holds a `Signal<QueryState<T>>`; a UI closure reads [`Query::state`] reactively and
//! re-renders only when the state slice changes. Background fetches transition the state machine:
//! a refetch while data is already present keeps serving the previous value as [`QueryState::Stale`]
//! until the new value resolves (stale-while-revalidate).

use crate::runtime::Runtime;
use crate::signal::Signal;

/// Lifecycle state of a [`Query<T>`].
#[derive(Clone, Debug, PartialEq)]
pub enum QueryState<T> {
    /// No fetch has been requested yet.
    Idle,
    /// A fetch is in flight and no cached value is available.
    Loading,
    /// A fresh value is available.
    Ready(T),
    /// A cached value is being served while a background revalidation is in flight.
    Stale(T),
    /// The last fetch failed; the string is the error message.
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

/// `Copy` handle to a declarative async query cache. Clone/capture it freely into callbacks; it is
/// backed by a reactive [`Signal`] in the [`Runtime`] arena.
pub struct Query<T: Clone + 'static> {
    state: Signal<QueryState<T>>,
}

impl<T: Clone + 'static> Copy for Query<T> {}

impl<T: Clone + 'static> Clone for Query<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Clone + 'static> Query<T> {
    /// Creates a new idle query backed by a reactive signal in `rt`.
    pub fn new(rt: &Runtime) -> Self {
        Self {
            state: rt.create_signal(QueryState::Idle),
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

    /// Begins a fetch: `Idle`/`Error` -> `Loading`; an existing `Ready(v)`/`Stale(v)` is kept as
    /// `Stale(v)` so the UI keeps rendering the cached value while revalidating.
    pub fn begin_load(&self) {
        self.state.update(|s| {
            let next = match std::mem::replace(s, QueryState::Loading) {
                QueryState::Ready(v) | QueryState::Stale(v) => QueryState::Stale(v),
                _ => QueryState::Loading,
            };
            *s = next;
        });
    }

    /// Resolves the fetch with a fresh value (`-> Ready(value)`).
    pub fn resolve(&self, value: T) {
        self.state.set(QueryState::Ready(value));
    }

    /// Fails the fetch. A previously cached value is preserved as `Stale(v)` (so the UI keeps
    /// showing data); otherwise the state becomes `Error(message)`.
    pub fn fail(&self, message: impl Into<String>) {
        self.state.update(|s| {
            let next = match std::mem::replace(s, QueryState::Idle) {
                QueryState::Ready(v) | QueryState::Stale(v) => QueryState::Stale(v),
                _ => QueryState::Error(message.into()),
            };
            *s = next;
        });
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
}
