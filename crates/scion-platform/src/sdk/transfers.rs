//! `scion::sdk::transfers` — downloads and uploads that the system carries out itself, also after the user has left the
//! app or iOS has ended it to save memory.
//!
//! The app hears how they go in [`on_event`], which it registers before it is built: iOS may start the process for
//! nothing but the end of a transfer, with no screen. What belongs to which is the transfer's `id`, which the system
//! keeps with it.
//!
//! ```
//! use scion_core::Failure;
//! use scion_platform::sdk::transfers::{self, State, Transfer};
//!
//! fn on_launch() {
//!     transfers::on_event(|event| match event.state {
//!         State::Moving { done, total } => println!("{}: {done} of {total:?}", event.id),
//!         State::Done { status, file } => println!("{}: {status} {file:?}", event.id),
//!         State::Ended(why) => println!("{}: {}", event.id, why.message()),
//!     });
//! }
//!
//! fn keep_for_the_flight() -> Result<(), Failure> {
//!     // Into the app's own folder, `storage::app_data_path("maps/paris.zip")`.
//!     transfers::start(&Transfer::download("map-paris", "https://example.com/paris.zip", "maps/paris.zip").wifi_only())
//! }
//! # on_launch();
//! # assert!(matches!(keep_for_the_flight(), Err(Failure::Unsupported(_)))); // a desktop has none
//! ```
//!
//! iOS carries them on by itself (`URLSession` in the background). Android gives the app a job when there is a network, some
//! minutes at a time: a download goes on from where it was if the server says that the file is the same (`ETag`), and an
//! upload begins again. Both go on trying for seven days.

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use scion_core::Failure;
use scion_core::secrets::public_url;
use serde::{Deserialize, Serialize};

mod book;

/// One file on its way.
#[derive(Clone, PartialEq, Eq)]
pub struct Transfer {
    /// Names it. A second one with the same name takes the place of the first.
    pub id: String,
    /// Where from, or where to.
    pub url: String,
    /// What moves.
    pub what: What,
    /// What is sent along, such as a token. The system keeps it on the phone until the transfer is over.
    pub headers: Vec<(String, String)>,
    /// Whether it waits for a connection that costs nothing.
    pub wifi_only: bool,
}

/// Without the headers and the query of the address, which have tokens in them.
impl std::fmt::Debug for Transfer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transfer").field("id", &self.id).field("url", &public_url(&self.url)).field("what", &self.what).finish_non_exhaustive()
    }
}

/// The direction of a [`Transfer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// Into a file under `storage::app_data_path`.
    Download {
        /// Its path there.
        to: PathBuf,
    },
    /// A file of this phone, as the body of a request.
    Upload {
        /// The file. It has to stay until the transfer is over.
        from: PathBuf,
        /// `PUT` or `POST`.
        method: &'static str,
    },
}

impl Transfer {
    /// Fetches `url` into `to`, a path under `storage::app_data_path`.
    #[must_use]
    pub fn download(id: impl Into<String>, url: impl Into<String>, to: impl Into<PathBuf>) -> Self {
        Self { id: id.into(), url: url.into(), what: What::Download { to: to.into() }, headers: Vec::new(), wifi_only: false }
    }

    /// Sends the file `from` with `PUT`, which a server may get twice and end with one file.
    #[must_use]
    pub fn upload(id: impl Into<String>, url: impl Into<String>, from: impl Into<PathBuf>) -> Self {
        let what = What::Upload { from: from.into(), method: "PUT" };
        Self { id: id.into(), url: url.into(), what, headers: Vec::new(), wifi_only: false }
    }

    /// Sends a header along.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Waits for a connection that costs nothing.
    #[must_use]
    pub fn wifi_only(mut self) -> Self {
        self.wifi_only = true;
        self
    }

    /// Whether the system would take it.
    ///
    /// # Errors
    /// [`Failure::Failed`] with what is wrong.
    pub fn check(&self) -> Result<(), Failure> {
        let fail = |why: String| Err(Failure::Failed(format!("transfer `{}`: {why}", self.id)));
        if self.id.is_empty() {
            return fail("it has no id".to_owned());
        }
        if !self.url.starts_with("https://") {
            return fail("only https is carried on in the background".to_owned());
        }
        match &self.what {
            // The app's folder moves with an update of the app, so only the part below it is kept.
            What::Download { to } if to.as_os_str().is_empty() || !to.components().all(|part| matches!(part, Component::Normal(_))) => {
                fail(format!("{} is no path below the app's own folder", to.display()))
            }
            What::Upload { from, .. } if !from.is_file() => fail(format!("{} is no file", from.display())),
            _ => Ok(()),
        }
    }
}

/// What happened to a transfer.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// Its name.
    pub id: String,
    /// How it is.
    pub state: State,
}

/// How a transfer is.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// On its way. Not heard while the app is suspended.
    Moving {
        /// Bytes so far.
        done: u64,
        /// All of them, if the server said.
        total: Option<u64>,
    },
    /// The server answered. Look at the `status`: 404 is an answer, too.
    Done {
        /// The HTTP status.
        status: u16,
        /// What was downloaded, if the status is a success.
        file: Option<PathBuf>,
    },
    /// It ended without an answer: [`Failure::Inconclusive`] when an upload may have arrived.
    Ended(Failure),
}

type Hear = Arc<dyn Fn(Event) + Send + Sync>;

/// The system's half (platform host only).
pub trait TransferProvider: Send + Sync {
    /// Hands `transfer`, which was checked, to the system, with `label` for it to keep.
    ///
    /// # Errors
    /// When the system does not take it.
    fn start(&self, transfer: &Transfer, label: &Label) -> Result<(), Failure>;
    /// Stops the transfer `id`, if there is one.
    fn cancel(&self, id: &str);
    /// Stops every transfer that [`is_current`] does not know.
    ///
    /// # Errors
    /// [`Failure::Inconclusive`] where the system is asked and does not answer, or with why one goes on.
    fn stop_strays(&self) -> Result<(), Failure>;
}

struct Registry {
    provider: Option<Arc<dyn TransferProvider>>,
    hear: Option<Hear>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { provider: None, hear: None });

fn with_registry<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    f(&mut REGISTRY.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Installs the system's half (platform host only). `folder` is one that no backup has. What the system still carries for
/// nobody is stopped.
pub fn install(folder: impl Into<PathBuf>, provider: impl TransferProvider + 'static) {
    book::open(folder.into());
    let provider: Arc<dyn TransferProvider> = Arc::new(provider);
    with_registry(|registry| registry.provider = Some(Arc::clone(&provider)));
    scion_core::forgets("transfers", cancel_all);
    // What still comes from one is thrown away.
    let _ = provider.stop_strays();
}

/// Registers who hears of every transfer, also of those that an earlier run of the app began. It runs on a thread of the
/// system's, with storage and the network and without signals. Register it before the app is built.
pub fn on_event(callback: impl Fn(Event) + Send + Sync + 'static) {
    with_registry(|registry| registry.hear = Some(Arc::new(callback)));
}

/// Host only: tells the app how the transfer of `label` is, unless it is one that the app no longer means.
#[doc(hidden)]
pub fn dispatch(label: &Label, state: State) {
    if !is_current(label) {
        return;
    }
    if !matches!(state, State::Moving { .. }) {
        // Before the handler: one that ends the app must not be given the same end at every start.
        book::strike(label);
    }
    if let Some(hear) = with_registry(|registry| registry.hear.clone()) {
        hear(Event { id: label.id.clone(), state });
    }
}

/// Host only: whether `label` is of a transfer that was neither replaced nor given up with [`cancel_all`].
#[doc(hidden)]
#[must_use]
pub fn is_current(label: &Label) -> bool {
    book::has(label)
}

/// Starts `transfer`. `Ok` is that the system took it.
///
/// # Errors
/// [`Failure::Failed`] for one that no system would take, [`Failure::Unsupported`] where there is none.
pub fn start(transfer: &Transfer) -> Result<(), Failure> {
    transfer.check()?;
    let provider = with_registry(|registry| registry.provider.clone());
    let provider = provider.ok_or_else(|| Failure::Unsupported("this platform carries on no transfers for an app".to_owned()))?;
    let (made, undo) = book::enter(&transfer.id)?;
    provider.start(transfer, &Label::of(transfer, made)).inspect_err(|_| undo())?;
    // The one that this takes the place of, of which the app hears nothing more.
    let _ = provider.stop_strays();
    Ok(())
}

/// The names of the transfers that have not ended. In the handler of its end, a transfer is no longer one of them.
#[must_use]
pub fn running() -> Vec<String> {
    book::all()
}

/// Stops every transfer, also those that an earlier run of the app began. **The app hears of none of them again**, and no
/// file of theirs gets to its place. [`scion_core::signed_out`] does this.
///
/// # Errors
/// When that could not be written down, and a transfer may go on. [`Failure::Inconclusive`] on iOS if there was one: it is
/// asked to stop them, and does not say when it has.
pub fn cancel_all() -> Result<(), Failure> {
    let had_some = !book::all().is_empty();
    book::clear()?;
    match with_registry(|registry| registry.provider.clone()) {
        Some(provider) if had_some => provider.stop_strays(),
        _ => Ok(()),
    }
}

/// Host only: when to tell iOS that the app has dealt with everything it was started for. The two come in either order:
/// the last event, and what to call after it.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct Handover<H> {
    waiting: Vec<H>,
    all_told: bool,
}

impl<H> Handover<H> {
    /// Nothing has come.
    #[must_use]
    pub const fn new() -> Self {
        Self { waiting: Vec::new(), all_told: false }
    }

    /// Something was told: there may be more.
    pub fn told_one(&mut self) {
        self.all_told = false;
    }

    /// The system says that this was all. Returns what has to be called now.
    #[must_use]
    pub fn told_all(&mut self) -> Vec<H> {
        self.all_told = self.waiting.is_empty();
        std::mem::take(&mut self.waiting)
    }

    /// The system wants `handler` called when everything is told. Returns it if that is now.
    #[must_use]
    pub fn asks(&mut self, handler: H) -> Option<H> {
        if std::mem::take(&mut self.all_told) {
            return Some(handler);
        }
        self.waiting.push(handler);
        None
    }
}

/// Stops a transfer. It ends as [`Failure::NotExecuted`].
pub fn cancel(id: &str) {
    if let Some(provider) = with_registry(|registry| registry.provider.clone()) {
        provider.cancel(id);
    }
}

/// Host only: what the system keeps with a transfer, for the run of the app that hears of its end.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    /// The transfer's id.
    pub id: String,
    /// Tells it from others of the same id.
    #[serde(default)]
    pub made: u64,
    /// Where a download goes, below the app's folder.
    pub to: Option<PathBuf>,
}

impl Label {
    /// What is kept with `transfer`.
    #[must_use]
    pub fn of(transfer: &Transfer, made: u64) -> Self {
        let to = match &transfer.what {
            What::Download { to } => Some(to.clone()),
            What::Upload { .. } => None,
        };
        Self { id: transfer.id.clone(), made, to }
    }

    /// As text.
    #[must_use]
    pub fn write(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads it. `None` for a transfer that is not of this module.
    #[must_use]
    pub fn read(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }

    /// Moves what the system has downloaded to `fetched` into its place below `root`.
    ///
    /// # Errors
    /// When there is no room, or something is in the way.
    pub fn place(&self, fetched: &Path, root: &Path) -> Result<PathBuf, Failure> {
        let to = root.join(self.to.as_ref().ok_or_else(|| Failure::Failed("an upload brings no file".to_owned()))?);
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder)?;
        }
        if !fetched.exists() && to.is_file() {
            // A process before this one had moved it, and ended before the app heard of it.
            return Ok(to);
        }
        // Whole or not at all, also when the two are on different disks.
        if std::fs::rename(fetched, &to).is_err() {
            let fresh = to.with_extension("part");
            std::fs::copy(fetched, &fresh)?;
            std::fs::rename(&fresh, &to)?;
        }
        Ok(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_no_system_would_carry_is_refused() {
        let fine = Transfer::download("a", "https://example.com/a?token=s3cret", "maps/a.zip").header("authorization", "Bearer s3cret");
        assert_eq!(fine.check(), Ok(()));
        assert!(!format!("{fine:?}").contains("s3cret"));
        for wrong in [
            Transfer::download("", "https://example.com/a", "a"),
            Transfer::download("a", "http://example.com/a", "a"),
            Transfer::download("a", "https://example.com/a", "../a"),
            Transfer::download("a", "https://example.com/a", "/etc/a"),
            Transfer::upload("a", "https://example.com/a", "/no/such/file"),
        ] {
            assert!(matches!(wrong.check(), Err(Failure::Failed(_))), "{wrong:?}");
        }
        assert!(with_registry(|registry| registry.provider.is_some()) || matches!(start(&fine), Err(Failure::Unsupported(_))));
    }

    /// The system, which goes on with everything until it is told not to.
    #[derive(Default)]
    struct System(Mutex<Vec<Label>>);

    impl TransferProvider for Arc<System> {
        fn start(&self, transfer: &Transfer, label: &Label) -> Result<(), Failure> {
            if transfer.url.ends_with("full") {
                return Err(Failure::Failed("no room".into()));
            }
            self.0.lock().unwrap().push(label.clone());
            Ok(())
        }
        fn cancel(&self, _: &str) {}
        fn stop_strays(&self) -> Result<(), Failure> {
            self.0.lock().unwrap().retain(is_current);
            Ok(())
        }
    }

    #[test]
    fn only_what_the_app_means_is_heard_also_by_a_later_run() {
        book::alone(means_is_heard);
    }

    fn means_is_heard() {
        let folder = std::env::temp_dir().join(format!("scion-book-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let system = Arc::new(System::default());
        let heard = Arc::new(Mutex::new(Vec::new()));
        let hear = Arc::clone(&heard);
        on_event(move |event| hear.lock().unwrap().push(event));
        install(&folder, Arc::clone(&system));
        let map = |url: &str| Transfer::download("map", url, "maps/a.zip");
        start(&map("https://example.com/1")).unwrap();
        let old = system.0.lock().unwrap()[0].clone();
        start(&map("https://example.com/2")).unwrap();
        let new = system.0.lock().unwrap()[0].clone();
        assert_eq!((system.0.lock().unwrap().len(), running()), (1, vec!["map".to_owned()]), "the first one is stopped");
        // The end of the first one, which iOS says all the same.
        dispatch(&old, State::Ended(Failure::NotExecuted("it was cancelled".into())));
        assert!(heard.lock().unwrap().is_empty(), "the app would take it for the end of the second");
        // One that the system does not take leaves the other in its place.
        assert!(start(&map("https://example.com/full")).is_err());
        dispatch(&new, State::Moving { done: 1, total: None });
        assert_eq!(heard.lock().unwrap().len(), 1);

        // Another run of the app hears the end, and once.
        install(&folder, Arc::clone(&system));
        for _ in 0..2 {
            dispatch(&new, State::Done { status: 200, file: None });
        }
        assert_eq!((heard.lock().unwrap().len(), running()), (2, Vec::new()));

        // Somebody signs out, and the process ends before the system has heard it.
        start(&map("https://example.com/3")).unwrap();
        let left = system.0.lock().unwrap().last().unwrap().clone();
        cancel_all().unwrap();
        *system.0.lock().unwrap() = vec![left.clone()];
        install(&folder, Arc::clone(&system));
        dispatch(&left, State::Done { status: 200, file: None });
        assert_eq!((heard.lock().unwrap().len(), running().len(), system.0.lock().unwrap().len()), (2, 0, 0));
        std::fs::remove_dir_all(folder).unwrap();
        with_registry(|registry| *registry = Registry { provider: None, hear: None });
    }

    /// A handler that ends the app must not be given the same end at every start, and the file is in its place by then.
    #[test]
    fn what_has_ended_is_written_down_before_the_handler_runs() {
        let folder = std::env::temp_dir().join(format!("scion-ended-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        book::alone(|| {
            install(&folder, Arc::new(System::default()));
            start(&Transfer::download("map", "https://example.com/1", "a.zip")).unwrap();
            let label = Label { id: "map".into(), made: book::numbers()[0], to: Some("a.zip".into()) };
            on_event(|_| {
                assert!(running().is_empty(), "it has ended");
                panic!("a bug of the app");
            });
            let ends = || std::panic::catch_unwind(|| dispatch(&label, State::Done { status: 200, file: None }));
            assert!(ends().is_err());
            book::open(folder.clone());
            assert!(ends().is_ok() && running().is_empty(), "the next process gives it again");
            // The process ended between the move and that note: the file is not fetched again.
            std::fs::write(folder.join("a.zip"), "zip").unwrap();
            assert_eq!(label.place(&folder.join("gone.part"), &folder), Ok(folder.join("a.zip")));
            assert!(Label { to: Some("b.zip".into()), ..label }.place(&folder.join("gone.part"), &folder).is_err());
            with_registry(|registry| *registry = Registry { provider: None, hear: None });
        });
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn ios_is_told_whatever_comes_first() {
        let mut order = Handover::new();
        assert_eq!(order.asks("a"), None);
        assert_eq!(order.asks("b"), None);
        order.told_one();
        assert_eq!(order.told_all(), ["a", "b"], "each is called");
        // The last event was told before iOS said what to call.
        assert!(order.told_all().is_empty());
        assert_eq!(order.asks("c"), Some("c"));
        assert_eq!(order.asks("d"), None, "that was for the events before");
        assert_eq!(order.told_all(), ["d"]);
        // More came since.
        assert!(order.told_all().is_empty());
        order.told_one();
        assert_eq!(order.asks("e"), None);
    }

    #[test]
    fn a_download_finds_its_place_in_another_run_of_the_app() {
        let root = std::env::temp_dir().join(format!("scion-transfers-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let fetched = root.join("CFNetworkDownload.tmp");
        std::fs::write(&fetched, "zip").unwrap();
        let kept = Label::of(&Transfer::download("map", "https://example.com/a", "maps/a.zip"), 7).write();
        let label = Label::read(&kept).unwrap();
        assert_eq!(label.id, "map");
        let file = label.place(&fetched, &root).unwrap();
        assert_eq!((file.strip_prefix(&root).unwrap(), std::fs::read_to_string(&file).unwrap().as_str()), (Path::new("maps/a.zip"), "zip"));
        assert!(!fetched.exists());
        assert_eq!(Label::read("somebody else's"), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
