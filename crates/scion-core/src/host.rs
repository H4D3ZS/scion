//! The seam between a Scion screen and the native app that embeds it (`ScionViewController` on
//! iOS, `ScionFragment` on Android).
//!
//! The host hands the screen **initial props** (a JSON document by convention; decode it with
//! `serde_json` into your own type) and receives **events** the screen emits (navigation,
//! analytics, actions): `name` plus a JSON payload. Both cross the boundary as strings, so the
//! contract is the same from Swift, Kotlin and Rust, and the types live in the app crate.
//!
//! ```
//! use scion_core::{Runtime, host};
//! host::set_props(r#"{"user_id":42}"#);
//! let mut rt = Runtime::new();
//! rt.build(|cx| {
//!     let props = cx.host_props();
//!     cx.button("Checkout").on_tap(move || {
//!         host::emit_event("navigate", format!(r#"{{"to":"checkout","props":{props}}}"#));
//!     });
//! });
//! host::emit_event("screen_viewed", r#"{"name":"cart"}"#);
//! let events = host::take_events();
//! assert_eq!(events[0].name, "screen_viewed");
//! ```

use std::cell::RefCell;

/// An event a Scion screen sends to the native app hosting it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostEvent {
    /// Event name (`navigate`, `analytics`, `dismiss`, ...): the host switches on it.
    pub name: String,
    /// JSON payload (an empty object when there is nothing to say).
    pub payload: String,
}

thread_local! {
    static PROPS: RefCell<String> = const { RefCell::new(String::new()) };
    static EVENTS: RefCell<Vec<HostEvent>> = const { RefCell::new(Vec::new()) };
}

/// Records the props the host passed for the screen built next (hosts call it before the
/// builder runs; tests call it directly).
pub fn set_props(props: impl Into<String>) {
    PROPS.with(|p| *p.borrow_mut() = props.into());
}

/// The props the host passed (`""` when the screen runs as a standalone app).
#[must_use]
pub fn props() -> String {
    PROPS.with(|p| p.borrow().clone())
}

/// Queues an event for the host; the platform host drains the queue after the flush that
/// produced it and forwards each event to the native listener.
pub fn emit_event(name: impl Into<String>, payload: impl Into<String>) {
    let mut payload = payload.into();
    if payload.trim().is_empty() {
        payload = "{}".to_string();
    }
    EVENTS.with(|e| e.borrow_mut().push(HostEvent { name: name.into(), payload }));
}

/// Takes every queued event, oldest first.
#[must_use]
pub fn take_events() -> Vec<HostEvent> {
    EVENTS.with(|e| std::mem::take(&mut *e.borrow_mut()))
}
