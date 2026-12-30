//! The iOS native lifecycle hook bus: the shared seam feature-gated SDKs register into so they
//! observe `UIApplicationDelegate` / `UNUserNotificationCenterDelegate` events without the app
//! delegate growing a hard dependency on any one SDK.
//!
//! The registry itself is plain Rust (no Objective-C), so dispatch is unit-tested on the host.
//! `crate::app`'s `ScionAppDelegate` fires events into it; the `UserNotifications` delegate
//! (behind `sdk-push`) fires the notification events. `OPEN_URL` also carries the link of a tapped
//! notification, so whoever subscribes to it hears of every place the user wants to go. A payload of
//! `OPEN_URL` or `NOTIFICATION_RESPONSE` that finds no handler waits for the first one.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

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

type Handler = Arc<dyn Fn(&str) + Send + Sync>;

/// How many payloads of one event wait for a handler before the oldest goes.
const COLD_KEPT: usize = 16;
/// How long they wait. A handler that is registered later is not for the launch they came with, and would
/// send the user where they wanted to go then.
const COLD_AGE: Duration = Duration::from_secs(5 * 60);

/// Of several taps on notifications only the last one says what the user wants.
fn kept(event: &str) -> usize {
    if event == NOTIFICATION_RESPONSE { 1 } else { COLD_KEPT }
}

/// The payloads that are young enough at `now`.
fn fresh(waiting: Vec<(SystemTime, String)>, now: SystemTime) -> Vec<String> {
    let is_fresh = |came: SystemTime| now.duration_since(came).is_ok_and(|age| age <= COLD_AGE);
    waiting.into_iter().filter(|(came, _)| is_fresh(*came)).map(|(_, payload)| payload).collect()
}

#[derive(Default)]
struct Bus {
    /// Each with the runtime it was registered for; `0` before there was one.
    handlers: HashMap<String, Vec<(u64, Handler)>>,
    runtime: u64,
    /// Payloads captured before any handler was registered (cold launch), replayed on first
    /// registration for that event.
    cold: HashMap<String, Vec<(SystemTime, String)>>,
}

fn bus() -> &'static Mutex<Bus> {
    static BUS: OnceLock<Mutex<Bus>> = OnceLock::new();
    BUS.get_or_init(|| Mutex::new(Bus::default()))
}

fn with_bus<T>(f: impl FnOnce(&mut Bus) -> T) -> T {
    f(&mut bus().lock().unwrap_or_else(PoisonError::into_inner))
}

/// A runtime is about to be built: forgets the handlers of the one it replaces, which would post into
/// a tree that is gone and keep it in memory. What was registered before the first runtime belongs
/// to the process and stays.
pub fn begin_runtime() {
    with_bus(|b| {
        b.runtime += 1;
        for handlers in b.handlers.values_mut() {
            handlers.retain(|(runtime, _)| *runtime == 0);
        }
    });
}

/// Registers `handler` for `event`. If a cold-launch payload for `event` was captured before any
/// handler existed, it is replayed to this handler immediately (so a tap that launched the app is
/// not lost).
pub fn register(event: &str, handler: impl Fn(&str) + Send + Sync + 'static) {
    let replay = with_bus(|b| {
        let runtime = b.runtime;
        b.handlers
            .entry(event.to_string())
            .or_default()
            .push((runtime, Arc::new(handler)));
        fresh(b.cold.remove(event).unwrap_or_default(), SystemTime::now())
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
    let handlers = with_bus(|b| b.handlers.get(event).cloned().unwrap_or_default());
    if handlers.is_empty() {
        if event == OPEN_URL || event == NOTIFICATION_RESPONSE {
            with_bus(|b| {
                let cold = b.cold.entry(event.to_string()).or_default();
                if cold.len() == kept(event) {
                    cold.remove(0);
                }
                cold.push((SystemTime::now(), payload.to_string()));
            });
        }
        return;
    }
    // Called outside the lock: a handler may register or fire in turn.
    for (_, handler) in handlers {
        handler(payload);
    }
}

/// Replays any captured cold-launch payloads for `event` (used by the delegate once the scene is
/// connected, in case registration happened between capture and now).
pub fn replay_cold_launch(event: &str) {
    let payloads = with_bus(|b| fresh(b.cold.remove(event).unwrap_or_default(), SystemTime::now()));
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
        b.runtime = 0;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;
    use std::sync::atomic::{AtomicU32, Ordering};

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
    fn a_handler_may_register_and_fire() {
        let _g = GUARD.lock().unwrap();
        reset();
        let hits = Arc::new(AtomicU32::new(0));
        let h = Arc::clone(&hits);
        register(OPEN_URL, move |_| {
            let inner = Arc::clone(&h);
            register(DID_BECOME_ACTIVE, move |_| {
                inner.fetch_add(1, Ordering::SeqCst);
            });
            fire(DID_BECOME_ACTIVE, "");
        });
        fire(OPEN_URL, "scion://preview");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        reset();
    }

    #[test]
    fn the_handlers_of_a_replaced_tree_go_with_it() {
        let _g = GUARD.lock().unwrap();
        reset();
        let seen = Arc::new(StdMutex::new(Vec::<&'static str>::new()));
        let listen = |who: &'static str| {
            let s = Arc::clone(&seen);
            register(OPEN_URL, move |_| s.lock().unwrap().push(who));
        };
        listen("process");
        begin_runtime();
        listen("first tree");
        // A theme switch builds the tree again, and its router subscribes again.
        begin_runtime();
        listen("second tree");
        fire(OPEN_URL, "scion://order/1");
        assert_eq!(*seen.lock().unwrap(), ["process", "second tree"]);
        reset();
    }

    #[test]
    fn payloads_nobody_takes_do_not_pile_up() {
        let _g = GUARD.lock().unwrap();
        reset();
        for n in 0..COLD_KEPT + 2 {
            fire(OPEN_URL, &n.to_string());
        }
        let seen = Arc::new(StdMutex::new(Vec::<String>::new()));
        let s = Arc::clone(&seen);
        register(OPEN_URL, move |p| s.lock().unwrap().push(p.to_string()));
        let seen = seen.lock().unwrap();
        assert_eq!((seen.len(), seen.last()), (COLD_KEPT, Some(&(COLD_KEPT + 1).to_string())));
        reset();
    }

    /// P11: every tap that nobody took was kept, and all of them went to whoever subscribed first.
    #[test]
    fn of_the_taps_that_nobody_took_the_last_is_kept_for_a_few_minutes() {
        let _g = GUARD.lock().unwrap();
        reset();
        fire(NOTIFICATION_RESPONSE, "first");
        fire(NOTIFICATION_RESPONSE, "second");
        let seen = Arc::new(StdMutex::new(Vec::<String>::new()));
        let s = Arc::clone(&seen);
        register(NOTIFICATION_RESPONSE, move |p| s.lock().unwrap().push(p.to_string()));
        assert_eq!(*seen.lock().unwrap(), ["second"]);
        let came = SystemTime::UNIX_EPOCH + COLD_AGE;
        let waiting = || vec![(came, "old".to_string())];
        assert_eq!(fresh(waiting(), came + COLD_AGE), ["old"]);
        assert!(fresh(waiting(), came + COLD_AGE + Duration::from_secs(1)).is_empty());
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
