//! The Android native lifecycle hook bus: the shared seam feature-gated SDKs register into so
//! they observe Activity lifecycle and result callbacks without the runner shell depending on any
//! one SDK. Plain Rust (no JNI), so dispatch is unit-tested on the host; the JNI bridge fires
//! events into it from the Java shell's `onRequestPermissionsResult` / `onActivityResult` /
//! `onNewIntent` / `onResume` / `onPause`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

/// `onResume`.
pub const RESUME: &str = "resume";
/// `onPause`.
pub const PAUSE: &str = "pause";
/// `onNewIntent`; the payload is the intent's data URI (empty when none).
pub const NEW_INTENT: &str = "new_intent";
/// `onRequestPermissionsResult`; the payload is `"<permission>=<granted|denied>"` per result.
pub const PERMISSIONS_RESULT: &str = "permissions_result";
/// `onActivityResult`; the payload is `"<requestCode>:<resultCode>"`.
pub const ACTIVITY_RESULT: &str = "activity_result";

type Handler = Box<dyn Fn(&str) + Send + Sync>;

fn bus() -> &'static Mutex<HashMap<String, Vec<Handler>>> {
    static BUS: OnceLock<Mutex<HashMap<String, Vec<Handler>>>> = OnceLock::new();
    BUS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Registers `handler` for `event`.
pub fn register(event: &str, handler: impl Fn(&str) + Send + Sync + 'static) {
    bus()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(event.to_string())
        .or_default()
        .push(Box::new(handler));
}

/// Fires `event` to every registered handler (no-op when none are registered).
pub fn fire(event: &str, payload: &str) {
    let count = bus()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(event)
        .map_or(0, Vec::len);
    for i in 0..count {
        let _ = bus()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(event)
            .and_then(|h| h.get(i))
            .map(|h| h(payload));
    }
}

/// Clears every handler. Test-only.
#[cfg(test)]
pub(crate) fn reset() {
    bus().lock().unwrap_or_else(PoisonError::into_inner).clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex as StdMutex};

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
}
