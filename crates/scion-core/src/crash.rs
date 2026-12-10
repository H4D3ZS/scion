//! The FFI panic firewall: a Rust panic must never unwind across an `extern "C"` / JNI frame
//! (that is undefined behavior and, in practice, an abort with no usable report). Every native
//! entry point in `scion-ios` and `scion-android` runs its body through [`guard`], which catches
//! the panic, hands a structured [`CrashReport`] (message, file, line, thread) to the sink the
//! host installed with [`set_crash_sink`], and returns a fallback value so the host keeps
//! running. [`install_panic_hook`] captures the location, which `catch_unwind` alone loses.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, UnwindSafe};
use std::sync::{Mutex, OnceLock, PoisonError};

/// What the firewall reports about a caught panic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrashReport {
    /// The native entry point that was running (`nativeDispatchClick`, `handleTap:`).
    pub entry_point: String,
    /// The panic message.
    pub message: String,
    /// Source file of the panic, when the hook saw it.
    pub file: Option<String>,
    /// Source line of the panic, when the hook saw it.
    pub line: Option<u32>,
    /// Name of the thread that panicked.
    pub thread: String,
}

type CrashSink = Box<dyn Fn(&CrashReport) + Send + Sync>;

static SINK: OnceLock<Mutex<Option<CrashSink>>> = OnceLock::new();

thread_local! {
    /// Location of the latest panic on this thread, recorded by the hook for `guard`.
    static LAST_LOCATION: RefCell<Option<(String, u32)>> = const { RefCell::new(None) };
}

fn sink() -> &'static Mutex<Option<CrashSink>> {
    SINK.get_or_init(|| Mutex::new(None))
}

/// Installs where caught panics go (a native crash reporter, a log). Replaces any earlier sink.
pub fn set_crash_sink(report: impl Fn(&CrashReport) + Send + Sync + 'static) {
    *sink().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(report));
}

/// Installs the panic hook that records each panic's file and line for [`guard`], keeping the
/// default hook's stderr message. Idempotent.
pub fn install_panic_hook() {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let location = info.location().map(|l| (l.file().to_string(), l.line()));
            LAST_LOCATION.with(|last| *last.borrow_mut() = location);
            previous(info);
        }));
    });
}

/// The message of a caught panic payload.
fn message_of(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic with a non-string payload".to_string())
}

/// Reports a caught panic payload as a [`CrashReport`] for `entry_point` and returns it.
pub fn report_panic(entry_point: &str, payload: &(dyn std::any::Any + Send)) -> CrashReport {
    let (file, line) = LAST_LOCATION
        .with(|last| last.borrow_mut().take())
        .map_or((None, None), |(f, l)| (Some(f), Some(l)));
    let report = CrashReport {
        entry_point: entry_point.to_string(),
        message: message_of(payload),
        file,
        line,
        thread: std::thread::current().name().unwrap_or("unnamed").to_string(),
    };
    if let Some(sink) = sink().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        sink(&report);
    }
    report
}

/// Runs `body` for the native entry point `entry_point`; a panic becomes a [`CrashReport`] for
/// the sink and `fallback()` is returned instead of unwinding into the host.
pub fn guard<R>(entry_point: &str, fallback: impl FnOnce() -> R, body: impl FnOnce() -> R + UnwindSafe) -> R {
    install_panic_hook();
    match std::panic::catch_unwind(body) {
        Ok(value) => value,
        Err(payload) => {
            report_panic(entry_point, payload.as_ref());
            fallback()
        }
    }
}

/// [`guard`] for bodies that borrow mutable state (every JNI / Objective-C handler does): the
/// state is left as the panic left it, which the host tolerates better than an abort.
pub fn guard_mut<R>(entry_point: &str, fallback: impl FnOnce() -> R, body: impl FnOnce() -> R) -> R {
    guard(entry_point, fallback, AssertUnwindSafe(body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_panic_becomes_a_report_with_its_location_and_the_fallback_value() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink_seen = Arc::clone(&seen);
        set_crash_sink(move |report| sink_seen.lock().unwrap().push(report.clone()));
        // Keep the test output quiet: the hook still forwards to the default hook.
        let value = guard_mut("nativeDispatchClick", || -1, || {
            if std::hint::black_box(true) {
                panic!("boom in a handler");
            }
            7
        });
        assert_eq!(value, -1);
        let reports = seen.lock().unwrap();
        let report = reports.last().expect("one report");
        assert_eq!(report.entry_point, "nativeDispatchClick");
        assert_eq!(report.message, "boom in a handler");
        assert!(report.file.as_deref().is_some_and(|f| f.ends_with("crash.rs")));
        assert!(report.line.is_some());
        assert_eq!(guard("ok", || 0, || 7), 7, "no panic, no report, the value");
    }
}
