//! The Android native lifecycle hook bus: the shared seam feature-gated SDKs register into so
//! they observe Activity lifecycle and result callbacks without the runner shell depending on any
//! one SDK. Plain Rust (no JNI), so dispatch is unit-tested on the host; the JNI bridge fires
//! events into it from the Java shell's `onRequestPermissionsResult` / `onActivityResult` /
//! `onNewIntent` / `onResume` / `onPause`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

/// `onResume`.
pub const RESUME: &str = "resume";
/// `onPause`.
pub const PAUSE: &str = "pause";
/// The app was opened with a link: the intent's data URI, or the `link` of a tapped notification.
pub const NEW_INTENT: &str = "new_intent";
/// `onRequestPermissionsResult`; the payload is `"<permission>=<granted|denied>"` per result.
pub const PERMISSIONS_RESULT: &str = "permissions_result";
/// `onActivityResult`; the payload is `"<requestCode>:<resultCode>"`.
pub const ACTIVITY_RESULT: &str = "activity_result";

type Handler = Arc<dyn Fn(&str) + Send + Sync>;

/// How many payloads of one event wait for a handler before the oldest goes.
const COLD_KEPT: usize = 16;
/// How long they wait. A handler that is registered later is not for the launch they came with, and would
/// send the user where they wanted to go then.
const COLD_AGE: Duration = Duration::from_secs(5 * 60);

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
    /// Payloads captured before any handler registered (cold-launch deep link), replayed once
    /// the first handler registers for that event.
    cold: HashMap<String, Vec<(SystemTime, String)>>,
}

fn bus() -> &'static Mutex<Bus> {
    static BUS: OnceLock<Mutex<Bus>> = OnceLock::new();
    BUS.get_or_init(|| Mutex::new(Bus::default()))
}

/// A runtime is about to be built, or the activity it drew into is gone: forgets the handlers of the
/// one before, which would post into a tree that is gone and keep its activity in memory. What was
/// registered before the first runtime belongs to the process and stays.
pub fn begin_runtime() {
    let mut b = bus().lock().unwrap_or_else(PoisonError::into_inner);
    b.runtime += 1;
    for handlers in b.handlers.values_mut() {
        handlers.retain(|(runtime, _)| *runtime == 0);
    }
}

/// Registers `handler` for `event`. Any cold-launch [`NEW_INTENT`] URI captured before the first
/// handler registered is replayed immediately.
pub fn register(event: &str, handler: impl Fn(&str) + Send + Sync + 'static) {
    let replay = {
        let mut b = bus().lock().unwrap_or_else(PoisonError::into_inner);
        let runtime = b.runtime;
        b.handlers
            .entry(event.to_string())
            .or_default()
            .push((runtime, Arc::new(handler)));
        fresh(b.cold.remove(event).unwrap_or_default(), SystemTime::now())
    };
    for payload in replay {
        fire(event, &payload);
    }
}

/// Fires `event` to every registered handler. When no handler is registered yet for a non-empty
/// [`NEW_INTENT`] deep link, it is captured for replay on first registration. Handlers run with
/// the bus unlocked, so they may register or fire themselves.
pub fn fire(event: &str, payload: &str) {
    let handlers = {
        let mut b = bus().lock().unwrap_or_else(PoisonError::into_inner);
        let list = b.handlers.get(event).cloned().unwrap_or_default();
        if list.is_empty() && event == NEW_INTENT && !payload.is_empty() {
            let cold = b.cold.entry(event.to_string()).or_default();
            if cold.len() == COLD_KEPT {
                cold.remove(0);
            }
            cold.push((SystemTime::now(), payload.to_string()));
        }
        list
    };
    for (_, handler) in handlers {
        handler(payload);
    }
}

/// Clears every handler and cold-launch payload. Test-only.
#[cfg(test)]
pub(crate) fn reset() {
    let mut b = bus().lock().unwrap_or_else(PoisonError::into_inner);
    b.handlers.clear();
    b.cold.clear();
    b.runtime = 0;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    static GUARD: StdMutex<()> = StdMutex::new(());

    #[test]
    fn fires_registered_handlers_with_payload() {
        let _g = GUARD.lock().unwrap();
        reset();
        let seen = Arc::new(StdMutex::new(Vec::<String>::new()));
        let s = Arc::clone(&seen);
        register(PERMISSIONS_RESULT, move |p| s.lock().unwrap().push(p.to_string()));
        fire(PERMISSIONS_RESULT, "android.permission.POST_NOTIFICATIONS=granted");
        assert_eq!(*seen.lock().unwrap(), ["android.permission.POST_NOTIFICATIONS=granted"]);
        reset();
    }

    #[test]
    fn unregistered_event_is_a_no_op() {
        let _g = GUARD.lock().unwrap();
        reset();
        fire(RESUME, "");
        let hits = Arc::new(AtomicU32::new(0));
        let h = Arc::clone(&hits);
        register(RESUME, move |_| {
            h.fetch_add(1, Ordering::SeqCst);
        });
        fire(RESUME, "");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        reset();
    }

    #[test]
    fn a_link_does_not_wait_for_ever() {
        let came = SystemTime::UNIX_EPOCH + COLD_AGE;
        let waiting = || vec![(came, "shop://orders/1".to_string())];
        assert_eq!(fresh(waiting(), came + COLD_AGE), ["shop://orders/1"]);
        assert!(fresh(waiting(), came + COLD_AGE + Duration::from_secs(1)).is_empty());
    }

    #[test]
    fn the_handlers_of_a_replaced_tree_go_with_it() {
        let _g = GUARD.lock().unwrap();
        reset();
        let seen = Arc::new(StdMutex::new(Vec::<&'static str>::new()));
        let listen = |who: &'static str| {
            let s = Arc::clone(&seen);
            register(NEW_INTENT, move |_| s.lock().unwrap().push(who));
        };
        listen("process");
        begin_runtime();
        listen("first tree");
        // A theme switch builds the tree again, and its router subscribes again.
        begin_runtime();
        listen("second tree");
        fire(NEW_INTENT, "scion://order/1");
        assert_eq!(*seen.lock().unwrap(), ["process", "second tree"]);
        reset();
    }

    #[test]
    fn payloads_nobody_takes_do_not_pile_up() {
        let _g = GUARD.lock().unwrap();
        reset();
        for n in 0..COLD_KEPT + 2 {
            fire(NEW_INTENT, &n.to_string());
        }
        let seen = Arc::new(StdMutex::new(Vec::<String>::new()));
        let s = Arc::clone(&seen);
        register(NEW_INTENT, move |p| s.lock().unwrap().push(p.to_string()));
        let seen = seen.lock().unwrap();
        assert_eq!((seen.len(), seen.last()), (COLD_KEPT, Some(&(COLD_KEPT + 1).to_string())));
        reset();
    }

    #[test]
    fn a_handler_may_register_and_fire() {
        let _g = GUARD.lock().unwrap();
        reset();
        let hits = Arc::new(AtomicU32::new(0));
        let h = Arc::clone(&hits);
        register(NEW_INTENT, move |_| {
            let h = Arc::clone(&h);
            register(RESUME, move |_| {
                h.fetch_add(1, Ordering::SeqCst);
            });
            fire(RESUME, "");
        });
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            fire(NEW_INTENT, "myapp://a");
            let _ = done.send(());
        });
        finished
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the handler deadlocked on the bus");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        reset();
    }
}
