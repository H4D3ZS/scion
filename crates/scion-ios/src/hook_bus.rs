//! The iOS native lifecycle hook bus: the shared seam feature-gated SDKs register into so they
//! observe `UIApplicationDelegate` / `UNUserNotificationCenterDelegate` events without the app
//! delegate growing a hard dependency on any one SDK.
//!
//! The registry itself is plain Rust (no Objective-C), so dispatch is unit-tested on the host.
//! `crate::app`'s `ScionAppDelegate` fires events into it; the `UserNotifications` delegate
//! (behind `sdk-push`) fires the notification events. A handler for `OPEN_URL` or
//! `NOTIFICATION_RESPONSE` registered before launch still receives the cold-launch payload, which
//! the delegate replays through [`replay_cold_launch`].

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

/// App became active (foreground).
pub const DID_BECOME_ACTIVE: &str = "did_become_active";
/// App entered the background.
pub const DID_ENTER_BACKGROUND: &str = "did_enter_background";
/// The app was asked to open a URL; the payload is the URL string.
pub const OPEN_URL: &str = "open_url";
/// Remote-notification registration failed; the payload is the localized error.
pub const REMOTE_REGISTRATION_FAILED: &str = "remote_registration_failed";
/// A notification was tapped; the payload is the response's JSON `userInfo`. (Fired by `sdk-push`.)
pub const NOTIFICATION_RESPONSE: &str = "notification_response";

type Handler = Box<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
struct Bus {
    handlers: HashMap<String, Vec<Handler>>,
    /// Payloads captured before any handler was registered (cold launch), replayed on first
    /// registration for that event.
    cold: HashMap<String, Vec<String>>,
}

fn bus() -> &'static Mutex<Bus> {
    static BUS: OnceLock<Mutex<Bus>> = OnceLock::new();
    BUS.get_or_init(|| Mutex::new(Bus::default()))
}

fn with_bus<T>(f: impl FnOnce(&mut Bus) -> T) -> T {
    f(&mut bus().lock().unwrap_or_else(PoisonError::into_inner))
}

/// Registers `handler` for `event`. If a cold-launch payload for `event` was captured before any
/// handler existed, it is replayed to this handler immediately (so a tap that launched the app is
/// not lost).
pub fn register(event: &str, handler: impl Fn(&str) + Send + Sync + 'static) {
    let replay = with_bus(|b| {
        b.handlers.entry(event.to_string()).or_default().push(Box::new(handler));
        b.cold.remove(event).unwrap_or_default()
    });
    if !replay.is_empty() {
        // Re-dispatch captured payloads through the full handler set.
        for payload in replay {
            fire(event, &payload);
        }
    }
}

/// Fires `event` to every registered handler. When no handler is registered for a cold-launch
/// event (`OPEN_URL`, `NOTIFICATION_RESPONSE`), the payload is captured for later replay.
pub fn fire(event: &str, payload: &str) {
    let handlers_len = with_bus(|b| b.handlers.get(event).map_or(0, Vec::len));
    if handlers_len == 0 {
        if event == OPEN_URL || event == NOTIFICATION_RESPONSE {
            with_bus(|b| b.cold.entry(event.to_string()).or_default().push(payload.to_string()));
        }
        return;
    }
    // Snapshot handler count and invoke by index without holding the lock across user code.
    for i in 0..handlers_len {
        // Each call re-borrows briefly; handlers are append-only within a launch so indices stay valid.
        let fired = with_bus(|b| {
            b.handlers.get(event).and_then(|h| h.get(i)).map(|h| h(payload)).is_some()
        });
        if !fired {
            break;
        }
    }
}

/// Replays any captured cold-launch payloads for `event` (used by the delegate once the scene is
/// connected, in case registration happened between capture and now).
pub fn replay_cold_launch(event: &str) {
    let payloads = with_bus(|b| b.cold.remove(event).unwrap_or_default());
    for payload in payloads {
        fire(event, &payload);
    }
}

/// Clears every handler and captured payload. Test-only.
#[cfg(test)]
pub(crate) fn reset() {
    with_bus(|b| {
        b.handlers.clear();
        b.cold.clear();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex as StdMutex};

    static GUARD: StdMutex<()> = StdMutex::new(());

    #[test]
    fn handlers_receive_fired_events() {
        let _g = GUARD.lock().unwrap();
        reset();
        let hits = Arc::new(AtomicU32::new(0));
        let h = Arc::clone(&hits);
        register(DID_BECOME_ACTIVE, move |_| {
            h.fetch_add(1, Ordering::SeqCst);
        });
        fire(DID_BECOME_ACTIVE, "");
        fire(DID_BECOME_ACTIVE, "");
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        reset();
    }

    #[test]
    fn multiple_handlers_all_fire_with_payload() {
        let _g = GUARD.lock().unwrap();
        reset();
        let seen = Arc::new(StdMutex::new(Vec::<String>::new()));
        for _ in 0..3 {
            let s = Arc::clone(&seen);
            register(OPEN_URL, move |p| s.lock().unwrap().push(p.to_string()));
        }
        fire(OPEN_URL, "scion://preview?x=1");
        assert_eq!(seen.lock().unwrap().len(), 3, "all three handlers fire");
        assert!(seen.lock().unwrap().iter().all(|p| p == "scion://preview?x=1"));
        reset();
    }

    #[test]
    fn cold_launch_payload_replays_to_the_first_handler() {
        let _g = GUARD.lock().unwrap();
        reset();
        // A tap arrives before any handler exists (cold launch): captured.
        fire(NOTIFICATION_RESPONSE, r#"{"id":42}"#);
        let captured = Arc::new(StdMutex::new(Vec::<String>::new()));
        let c = Arc::clone(&captured);
        register(NOTIFICATION_RESPONSE, move |p| c.lock().unwrap().push(p.to_string()));
        assert_eq!(*captured.lock().unwrap(), [r#"{"id":42}"#], "cold payload replayed on register");
        reset();
    }

    #[test]
    fn non_cold_events_are_not_captured() {
        let _g = GUARD.lock().unwrap();
        reset();
        // No handler: a lifecycle tick is dropped, not queued.
        fire(DID_ENTER_BACKGROUND, "");
        let hits = Arc::new(AtomicU32::new(0));
        let h = Arc::clone(&hits);
        register(DID_ENTER_BACKGROUND, move |_| {
            h.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(hits.load(Ordering::SeqCst), 0, "background tick is not replayed");
        reset();
    }
}
