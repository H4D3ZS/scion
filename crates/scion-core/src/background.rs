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
//! system calls the phone idle. What was requested outlives a restart of the phone, for which the module also
//! asks for `RECEIVE_BOOT_COMPLETED`.
//!
//! **Work that the user started and that may go on after they leave**, an export or an upload, is
//! [`carry_on`]: it begins at once, says how far it is, and can be stopped by the user.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use crate::failure::Failure;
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
type Carrier = Arc<dyn Fn(CarryOn) -> Result<(), String> + Send + Sync>;
type Report = Box<dyn Fn(Said<'_>) + Send + Sync>;

struct Registry {
    tasks: Vec<(String, TaskKind, Handler)>,
    sealed: bool,
    scheduler: Option<Scheduler>,
    carrier: Option<Carrier>,
    /// What [`carry_on`] has started, or is about to, until its thread has ended.
    carried: Vec<Carried>,
}

struct Carried {
    /// What the user sees of it.
    title: String,
    /// How to stop it. Gone when it has said how it ended.
    state: Weak<State>,
    /// Gone with the last of what runs: a thread that has said how it ended can still write.
    alive: Weak<Alive>,
}

/// Held by work for as long as it runs, or is on its way.
#[derive(Default)]
struct Alive {
    has_begun: AtomicBool,
}

static REGISTRY: Mutex<Registry> =
    Mutex::new(Registry { tasks: Vec::new(), sealed: false, scheduler: None, carrier: None, carried: Vec::new() });

/// The registry is never held while a handler or the platform runs: both may come back in here.
fn with_registry<R>(f: impl FnOnce(&mut Registry) -> R) -> R {
    f(&mut REGISTRY.lock().unwrap_or_else(PoisonError::into_inner))
}

struct State {
    expired: AtomicBool,
    done: Mutex<Option<Done>>,
    /// Where the system shows the work, if it does.
    report: OnceLock<Report>,
}

impl State {
    fn new() -> Arc<Self> {
        Arc::new(Self { expired: AtomicBool::new(false), done: Mutex::new(None), report: OnceLock::new() })
    }

    fn is_expired(&self) -> bool {
        self.expired.load(Ordering::SeqCst)
    }

    fn tells(&self, done: impl FnOnce(bool) + Send + 'static) {
        *self.done.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(done));
    }

    fn expire(&self) {
        // In one order with `Alive::has_begun`: a sign-out sees that the work has begun, or the work that it may not.
        self.expired.store(true, Ordering::SeqCst);
        self.complete(false);
    }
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
    /// Work may take the task along to another thread.
    _alive: Option<Arc<Alive>>,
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
        self.state.is_expired()
    }

    /// Says how far the work is. For [`carry_on`] iOS shows it to the user, and stops work that says nothing for
    /// a while; for any other task nobody sees it.
    pub fn progress(&self, done: u64, total: u64) {
        if let Some(report) = self.state.report.get() {
            report(Said::Progress { done: done.min(total), total });
        }
    }

    /// Changes what the system says about the work of [`carry_on`].
    pub fn describe(&self, title: &str, subtitle: &str) {
        if let Some(report) = self.state.report.get() {
            report(Said::Words { title, subtitle });
        }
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
        self.0.expire();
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
    let state = State::new();
    state.tells(done);
    let task = BackgroundTask {
        reason: LaunchReason::BackgroundTask { identifier: identifier.to_owned() },
        state: Arc::clone(&state),
        _alive: None,
    };
    started(Expiry(state));
    if let Some(handler) = handler {
        handler(task);
    }
}

/// Host only: what a task of [`carry_on`] says about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said<'a> {
    /// How far it is.
    Progress {
        /// So much of it.
        done: u64,
        /// All of it.
        total: u64,
    },
    /// What it is.
    Words {
        /// The first line.
        title: &'a str,
        /// The second line.
        subtitle: &'a str,
    },
}

/// Host only: work on its way to the system.
pub struct CarryOn {
    /// The name the app gave it.
    pub identifier: String,
    /// What the user sees.
    pub title: String,
    /// The line below it.
    pub subtitle: String,
    work: Box<dyn FnOnce(BackgroundTask) + Send>,
    state: Arc<State>,
    alive: Arc<Alive>,
}

impl CarryOn {
    /// Runs the work on this thread. `report` gets what it says, `started` the [`Expiry`] before it begins, and
    /// `done` is called once with whether it succeeded. Work that was stopped before it began does not begin.
    pub fn run(
        self,
        report: impl Fn(Said<'_>) + Send + Sync + 'static,
        started: impl FnOnce(Expiry),
        done: impl FnOnce(bool) + Send + 'static,
    ) {
        let state = self.state;
        state.tells(done);
        let _ = state.report.set(Box::new(report));
        let task = BackgroundTask {
            reason: LaunchReason::BackgroundTask { identifier: self.identifier },
            state: Arc::clone(&state),
            _alive: Some(Arc::clone(&self.alive)),
        };
        // To the end of the work, which may say earlier that it is done.
        let alive = self.alive;
        alive.has_begun.store(true, Ordering::SeqCst);
        started(Expiry(Arc::clone(&state)));
        // Stopped on its way here: `task` is dropped, which tells the system.
        if !state.is_expired() {
            (self.work)(task);
        }
    }
}

/// Starts work that the user asked for just now, on a thread of its own, and asks the system to let it go on when they
/// leave the app.
///
/// ```no_run
/// use scion_core::background;
/// // From a tap: the system lets nothing carry on that the user did not start.
/// let started = background::carry_on("com.example.shop.export", "Exporting orders", "2026", |task| {
///     for month in 0..12 {
///         if task.is_expired() {
///             return; // The time is up, or the user stopped it. It is reported as failed.
///         }
///         // ... one month ...
///         task.progress(month + 1, 12);
///     }
///     task.finish(true);
/// });
/// ```
///
/// - iOS 26 shows it with its progress and a button to stop it, for as long as it makes progress. Every identifier has to
///   be in `BGTaskSchedulerPermittedIdentifiers` with `.*` at its end: `com.example.shop.export.*`.
/// - iOS before that gives it about 30 seconds after the user has left.
/// - A sign-out ([`signed_out`](crate::signed_out)) stops it: [`BackgroundTask::is_expired`] says so from then on.
/// - Android freezes the app about a minute after the user has left, and the work with it. What has to end belongs into
///   [`request`].
///
/// # Errors
/// [`BackgroundError::Unsupported`] in a build without background work, and [`BackgroundError::Refused`]. The work was
/// not started then.
pub fn carry_on(
    identifier: impl Into<String>,
    title: impl Into<String>,
    subtitle: impl Into<String>,
    work: impl FnOnce(BackgroundTask) + Send + 'static,
) -> Result<(), BackgroundError> {
    let (state, alive) = (State::new(), Arc::new(Alive::default()));
    let (title, subtitle) = (title.into(), subtitle.into());
    let carrier = with_registry(|registry| {
        let carrier = registry.carrier.clone().ok_or(BackgroundError::Unsupported)?;
        registry.carried.retain(|one| one.alive.strong_count() > 0);
        registry.carried.push(Carried { title: title.clone(), state: Arc::downgrade(&state), alive: Arc::downgrade(&alive) });
        Ok::<_, BackgroundError>(carrier)
    })?;
    let work = CarryOn { identifier: identifier.into(), title, subtitle, work: Box::new(work), state, alive };
    carrier(work).map_err(BackgroundError::Refused)
}

/// Host only: how [`carry_on`] reaches the system.
pub fn install_carrier(carrier: impl Fn(CarryOn) -> Result<(), String> + Send + Sync + 'static) {
    with_registry(|registry| registry.carrier = Some(Arc::new(carrier)));
    crate::account::forgets("work that goes on after the user has left", stop_carried);
}

/// Stops everything that [`carry_on`] has started. The system is told that it is over, and takes it from its own display. The
/// thread of it ends when the work looks whether its time is up, which nobody can make it do. So it stays in the list until
/// then, and a sign-out that is tried again names it again. Work that the system has not begun never will, and is not named.
fn stop_carried() -> Result<(), Failure> {
    let on_their_way: Vec<_> = with_registry(|registry| registry.carried.iter().filter_map(|one| one.state.upgrade()).collect());
    for state in on_their_way {
        state.expire();
    }
    let titles: Vec<_> = with_registry(|registry| {
        registry.carried.retain(|one| one.alive.upgrade().is_some_and(|alive| alive.has_begun.load(Ordering::SeqCst)));
        registry.carried.iter().map(|one| format!("`{}`", one.title)).collect()
    });
    if titles.is_empty() {
        return Ok(());
    }
    Err(Failure::Inconclusive(format!(
        "{} was told to stop, and ends when it next asks `is_expired`: until then it can still write",
        titles.join(", ")
    )))
}
