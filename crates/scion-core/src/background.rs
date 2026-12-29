//! Work the system starts the app for while nobody looks at it: a refresh, a long clean-up.
//!
//! There is no screen then and there may be no [`Runtime`](crate::Runtime), so a handler has storage
//! and the network but no signals, no router and no views. It runs on a thread of the system's
//! choosing. Register handlers with [`handle`] before the app starts, once per process: iOS wants
//! them all before the launch is over, and ends an app that registers one twice.
//!
//! ```
//! use scion_core::background::{self, TaskKind};
//!
//! fn on_launch() {
//!     let _ = background::handle("com.example.shop.refresh", TaskKind::Refresh, |task| {
//!         // Ask for the next one first: the system keeps none by itself.
//!         let _ = background::request("com.example.shop.refresh", 60 * 60);
//!         let saved = !task.is_expired(); // fetch and store something here
//!         task.finish(saved);
//!     });
//! }
//! on_launch(); // in `main.rs`, before `scion::run_app(build_app)`
//! // And in `lib.rs`: `scion::android_entry!(build_app, launch = on_launch);`
//! ```
//!
//! **The system decides when a task runs, and whether it does.** [`request`] answering `Ok` means that
//! the request was accepted, never that the work will happen. The user can turn background refresh
//! off for the app, and iOS starts nothing after the user swiped the app away.
//!
//! On iOS this is `BGTaskScheduler`, in a build with the `background` feature, and every identifier
//! has to be in `BGTaskSchedulerPermittedIdentifiers` of the app's `Info.plist`. The Simulator runs no
//! tasks.
//!
//! On Android it is `JobScheduler`, in a build with the same feature, and the manifest has to declare
//! the runner's `ScionJobService`, which the `background-tasks` module does. A long task runs once the
//! system calls the phone idle. A restart of the phone forgets what was requested, so an app asks
//! again when it is opened.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::lifecycle::LaunchReason;

/// What a task is allowed to take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskKind {
    /// A short update of what the app shows: about 30 seconds on iOS.
    Refresh,
    /// Minutes of work, while the device is idle. It ends when the user picks the device up.
    Processing,
}

/// Why a task was not registered or not requested.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BackgroundError {
    /// The identifier has a handler already.
    Duplicate,
    /// The launch is over, and the system takes no more handlers.
    TooLate,
    /// No handler is registered for the identifier.
    NoHandler,
    /// This platform or build starts no background work.
    Unsupported,
    /// The system refused the request, in its own words.
    Refused(String),
}

impl fmt::Display for BackgroundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duplicate => write!(f, "this background task has a handler already"),
            Self::TooLate => write!(f, "background tasks are registered before the app starts"),
            Self::NoHandler => write!(f, "no handler is registered for this background task"),
            Self::Unsupported => write!(f, "this build starts no background tasks"),
            Self::Refused(reason) => write!(f, "the system refused the background task: {reason}"),
        }
    }
}

impl std::error::Error for BackgroundError {}

type Handler = Arc<dyn Fn(BackgroundTask) + Send + Sync>;
type Done = Box<dyn FnOnce(bool) + Send>;
type Scheduler = Arc<dyn Fn(&str, TaskKind, u32) -> Result<(), String> + Send + Sync>;

struct Registry {
    tasks: Vec<(String, TaskKind, Handler)>,
    sealed: bool,
    scheduler: Option<Scheduler>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { tasks: Vec::new(), sealed: false, scheduler: None });

/// The registry is never held while a handler or the platform runs: both may come back in here.
fn with_registry<R>(f: impl FnOnce(&mut Registry) -> R) -> R {
    f(&mut REGISTRY.lock().unwrap_or_else(PoisonError::into_inner))
}

struct State {
    expired: AtomicBool,
    done: Mutex<Option<Done>>,
}

impl State {
    /// Tells the system once, whoever comes first: the handler, the end of the time, or a drop.
    fn complete(&self, success: bool) {
        let done = self.done.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(done) = done {
            done(success);
        }
    }
}

/// One run of a task. The system waits until [`Self::finish`]; one that is dropped, by a handler that
/// returned early or panicked, is reported as failed.
pub struct BackgroundTask {
    reason: LaunchReason,
    state: Arc<State>,
}

impl BackgroundTask {
    /// Why the handler runs: [`LaunchReason::BackgroundTask`] with the identifier.
    #[must_use]
    pub fn reason(&self) -> &LaunchReason {
        &self.reason
    }

    /// Whether the time is up. Long work asks this between steps and stops; the task has been
    /// reported as failed by then.
    #[must_use]
    pub fn is_expired(&self) -> bool {
        self.state.expired.load(Ordering::Acquire)
    }

    /// Tells the system that the work is over. An app that does not is given less time.
    pub fn finish(self, success: bool) {
        self.state.complete(success);
    }
}

impl Drop for BackgroundTask {
    fn drop(&mut self) {
        self.state.complete(false);
    }
}

/// The host's end of a running task.
pub struct Expiry(Arc<State>);

impl Expiry {
    /// The system takes the time back. Reports the task as failed if it is still running.
    pub fn expire(&self) {
        self.0.expired.store(true, Ordering::Release);
        self.0.complete(false);
    }
}

/// Registers `handler` for the task `identifier`. Call it before the app starts.
///
/// # Errors
/// [`BackgroundError::Duplicate`] for a second handler, [`BackgroundError::TooLate`] once the app has
/// launched.
pub fn handle(
    identifier: impl Into<String>,
    kind: TaskKind,
    handler: impl Fn(BackgroundTask) + Send + Sync + 'static,
) -> Result<(), BackgroundError> {
    let identifier = identifier.into();
    with_registry(|registry| {
        if registry.sealed {
            return Err(BackgroundError::TooLate);
        }
        if registry.tasks.iter().any(|(id, ..)| *id == identifier) {
            return Err(BackgroundError::Duplicate);
        }
        registry.tasks.push((identifier, kind, Arc::new(handler)));
        Ok(())
    })
}

/// Asks the system to run the task once, no sooner than `after_secs` from now. A later request for the
/// same task replaces an earlier one.
///
/// # Errors
/// When there is no handler for it, the platform has no scheduler, or the system refuses.
pub fn request(identifier: &str, after_secs: u32) -> Result<(), BackgroundError> {
    let (kind, scheduler) = with_registry(|registry| {
        let kind = registry.tasks.iter().find(|(id, ..)| id == identifier).map(|(_, kind, _)| *kind);
        (kind, registry.scheduler.clone())
    });
    let kind = kind.ok_or(BackgroundError::NoHandler)?;
    let scheduler = scheduler.ok_or(BackgroundError::Unsupported)?;
    scheduler(identifier, kind, after_secs).map_err(BackgroundError::Refused)
}

/// Host only: how [`request`] reaches the system.
pub fn install_scheduler(scheduler: impl Fn(&str, TaskKind, u32) -> Result<(), String> + Send + Sync + 'static) {
    with_registry(|registry| registry.scheduler = Some(Arc::new(scheduler)));
}

/// Host only: closes the registration and returns what the app registered, for the system. A second
/// call returns nothing, so nothing is registered twice.
pub fn seal() -> Vec<(String, TaskKind)> {
    with_registry(|registry| {
        if std::mem::replace(&mut registry.sealed, true) {
            return Vec::new();
        }
        registry.tasks.iter().map(|(id, kind, _)| (id.clone(), *kind)).collect()
    })
}

/// Host only: runs the handler of `identifier`. `done` is called exactly once, from any thread, with
/// whether the work succeeded. `started` gets the [`Expiry`] before the handler runs, because the
/// handler may take all the time there is. An unknown task is reported as failed.
pub fn run(identifier: &str, started: impl FnOnce(Expiry), done: impl FnOnce(bool) + Send + 'static) {
    let handler = with_registry(|registry| {
        registry.tasks.iter().find(|(id, ..)| id == identifier).map(|(.., handler)| Arc::clone(handler))
    });
    let state = Arc::new(State { expired: AtomicBool::new(false), done: Mutex::new(Some(Box::new(done))) });
    let task = BackgroundTask {
        reason: LaunchReason::BackgroundTask { identifier: identifier.to_owned() },
        state: Arc::clone(&state),
    };
    started(Expiry(state));
    if let Some(handler) = handler {
        handler(task);
    }
}
