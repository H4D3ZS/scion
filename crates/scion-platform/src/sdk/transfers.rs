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
//! iOS has them (`URLSession` in the background). Android's `DownloadManager` takes only downloads, and its half is not
//! written: [`start`] is [`Failure::Unsupported`] there.

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use scion_core::Failure;
use scion_core::secrets::public_url;
use serde::{Deserialize, Serialize};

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
    /// Hands `transfer`, which was checked, to the system.
    ///
    /// # Errors
    /// When the system does not take it.
    fn start(&self, transfer: &Transfer) -> Result<(), Failure>;
    /// Stops the transfer `id`, if there is one.
    fn cancel(&self, id: &str);
}

struct Registry {
    provider: Option<Arc<dyn TransferProvider>>,
    hear: Option<Hear>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { provider: None, hear: None });

fn with_registry<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    f(&mut REGISTRY.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Installs the system's half (platform host only).
pub fn install(provider: impl TransferProvider + 'static) {
    with_registry(|registry| registry.provider = Some(Arc::new(provider)));
}

/// Registers who hears of every transfer, also of those that an earlier run of the app began. It runs on a thread of the
/// system's, with storage and the network and without signals. Register it before the app is built.
pub fn on_event(callback: impl Fn(Event) + Send + Sync + 'static) {
    with_registry(|registry| registry.hear = Some(Arc::new(callback)));
}

/// Host only: tells the app.
#[doc(hidden)]
pub fn dispatch(event: Event) {
    if let Some(hear) = with_registry(|registry| registry.hear.clone()) {
        hear(event);
    }
}

/// Starts `transfer`. `Ok` is that the system took it.
///
/// # Errors
/// [`Failure::Failed`] for one that no system would take, [`Failure::Unsupported`] where there is none.
pub fn start(transfer: &Transfer) -> Result<(), Failure> {
    transfer.check()?;
    let provider = with_registry(|registry| registry.provider.clone());
    provider.ok_or_else(|| Failure::Unsupported("this platform carries on no transfers for an app".to_owned()))?.start(transfer)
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
    /// Where a download goes, below the app's folder.
    pub to: Option<PathBuf>,
}

impl Label {
    /// What is kept with `transfer`.
    #[must_use]
    pub fn of(transfer: &Transfer) -> Self {
        let to = match &transfer.what {
            What::Download { to } => Some(to.clone()),
            What::Upload { .. } => None,
        };
        Self { id: transfer.id.clone(), to }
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
        assert!(matches!(start(&fine), Err(Failure::Unsupported(_))));
    }

    #[test]
    fn a_download_finds_its_place_in_another_run_of_the_app() {
        let root = std::env::temp_dir().join(format!("scion-transfers-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let fetched = root.join("CFNetworkDownload.tmp");
        std::fs::write(&fetched, "zip").unwrap();
        let kept = Label::of(&Transfer::download("map", "https://example.com/a", "maps/a.zip")).write();
        let label = Label::read(&kept).unwrap();
        assert_eq!(label.id, "map");
        let file = label.place(&fetched, &root).unwrap();
        assert_eq!((file.strip_prefix(&root).unwrap(), std::fs::read_to_string(&file).unwrap().as_str()), (Path::new("maps/a.zip"), "zip"));
        assert!(!fetched.exists());
        assert_eq!(Label::read("somebody else's"), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
