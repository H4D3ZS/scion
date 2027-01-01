//! What the user did with a notification, on disk until the app's handler has returned.
//!
//! A phone starts the app for a typed answer, and may end it while the answer is on its way to the server. So a
//! [`Response`] is written down before the handler runs, taken away when the handler has returned, and given again by a
//! later process if neither happened. The Android runner writes the same files (`ScionAnswers.java`), before Rust is
//! there.

use std::collections::BTreeSet;
use std::fs;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use scion_core::Failure;
use serde::{Deserialize, Serialize};

use super::{Action, Response};

/// How often an answer is given in all. An app that ends over one must not do so at every start.
const MOST_GIVEN: u32 = 5;

/// One file.
#[derive(Clone, Serialize, Deserialize)]
struct Written {
    /// `open`, `dismiss` or `button`.
    what: String,
    id: String,
    button: String,
    text: Option<String>,
    link: String,
    payload: String,
    /// In milliseconds since 1970, for the order.
    came: u64,
    /// How often a handler began with it.
    given: u32,
}

struct Kept {
    folder: Option<PathBuf>,
    /// What this process deals with or is about to, so that nothing is given twice in it.
    here: BTreeSet<String>,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept { folder: None, here: BTreeSet::new() });

fn with_kept<T>(f: impl FnOnce(Option<&Path>, &mut BTreeSet<String>) -> T) -> T {
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let Kept { folder, here } = &mut *kept;
    f(folder.as_deref(), here)
}

/// Host only: where answers wait, in a folder that no backup has. Another phone must not give them a second time.
#[doc(hidden)]
pub fn keep_in(folder: impl Into<PathBuf>) {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner).folder = Some(folder.into());
}

/// Host only: the answer `key` is on disk already, and [`super::run_response`] is about to get it.
#[doc(hidden)]
pub fn expect(key: &str) {
    with_kept(|_, here| here.insert(key.to_owned()));
}

/// A name for an answer that no other has, on this phone or another.
fn new_key() -> String {
    let random = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", random(), random())
}

fn is_key(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn file(folder: &Path, key: &str) -> PathBuf {
    folder.join(format!("{key}.json"))
}

fn read(folder: &Path, key: &str) -> Option<Written> {
    serde_json::from_slice(&fs::read(file(folder, key)).ok()?).ok()
}

/// Whole or not at all: the process can end at any moment.
fn write(folder: &Path, key: &str, written: &Written) -> Result<(), Failure> {
    use std::io::Write as _;
    fs::create_dir_all(folder)?;
    let fresh = folder.join(format!("{key}.new"));
    let mut out = fs::File::create(&fresh)?;
    out.write_all(&serde_json::to_vec(written)?)?;
    out.sync_all()?;
    Ok(fs::rename(&fresh, file(folder, key))?)
}

impl Written {
    fn of(response: &Response) -> Self {
        let (what, button) = match &response.action {
            Action::Open => ("open", ""),
            Action::Dismiss => ("dismiss", ""),
            Action::Button(id) => ("button", id.as_str()),
        };
        let came = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        Self {
            what: what.to_owned(),
            id: response.id.clone(),
            button: button.to_owned(),
            text: response.text.clone(),
            link: response.link.clone().unwrap_or_default(),
            payload: response.payload_json.clone(),
            came: u64::try_from(came).unwrap_or(u64::MAX),
            given: 0,
        }
    }

    fn response(self, key: String) -> Response {
        Response {
            key,
            id: self.id,
            action: match self.what.as_str() {
                "open" => Action::Open,
                "dismiss" => Action::Dismiss,
                _ => Action::Button(self.button),
            },
            text: self.text,
            link: (!self.link.is_empty()).then_some(self.link),
            payload_json: self.payload,
            given_before: self.given > 0,
        }
    }
}

/// Writes `response` down unless it is there, and gives it a name if it has none. It is this process's to give from now
/// on. Without a folder, or without room, it is only in memory.
pub(super) fn write_down(response: &mut Response) {
    if !is_key(&response.key) {
        response.key = new_key();
    }
    with_kept(|folder, here| {
        here.insert(response.key.clone());
        let Some(folder) = folder else { return };
        if !file(folder, &response.key).is_file()
            && let Err(why) = write(folder, &response.key, &Written::of(response))
        {
            eprintln!("[scion] an answer to a notification is not on disk: {}", why.message());
        }
    });
}

/// A handler begins with the answer `key`. From now on, no other does in this process.
pub(super) fn begins(key: &str) {
    with_kept(|folder, here| {
        here.insert(key.to_owned());
        count(folder, key);
    });
}

fn count(folder: Option<&Path>, key: &str) {
    if let Some((folder, mut written)) = folder.and_then(|folder| Some((folder, read(folder, key)?))) {
        written.given += 1;
        let _ = write(folder, key, &written);
    }
}

/// The handler has returned, or nobody will ever ask for it.
pub(super) fn over(key: &str) {
    with_kept(|folder, here| {
        if let Some(folder) = folder {
            let _ = fs::remove_file(file(folder, key));
        }
        here.remove(key);
    });
}

/// Leaves `key` to whoever listens first, in this process or a later one. `false` when it is not on disk.
pub(super) fn wait(key: &str) -> bool {
    with_kept(|folder, here| {
        here.remove(key);
        folder.is_some_and(|folder| file(folder, key).is_file())
    })
}

/// What is on disk and not this process's, the oldest first.
fn left(folder: &Path, here: &BTreeSet<String>) -> Vec<(String, Written)> {
    let names = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut left: Vec<_> = names
        .filter(|path| path.extension().is_some_and(|kind| kind == "json"))
        .filter_map(|path| path.file_stem()?.to_str().map(str::to_owned))
        .filter(|key| is_key(key) && !here.contains(key))
        .filter_map(|key| read(folder, &key).map(|written| (key, written)))
        .collect();
    left.sort_by_key(|(_, written)| written.came);
    left
}

/// Takes the next answer that an earlier process did not finish, for a handler that begins now.
pub(super) fn next() -> Option<Response> {
    with_kept(|folder, here| {
        let folder = folder?;
        let (key, written) = left(folder, here).into_iter().find(|(_, written)| written.given < MOST_GIVEN)?;
        here.insert(key.clone());
        count(Some(folder), &key);
        Some(written.response(key))
    })
}

/// The answers of the user that no handler has finished, and that none is at work on: the process ended, or the handler
/// panicked, five times. They are not given again by themselves. Show them, send them another way, and [`settle`] them.
#[must_use]
pub fn unfinished() -> Vec<Response> {
    with_kept(|folder, here| {
        let left = folder.map(|folder| left(folder, here)).unwrap_or_default();
        left.into_iter().map(|(key, written)| written.response(key)).collect()
    })
}

/// The answer with this [`Response::key`] is dealt with, and is not given again.
pub fn settle(key: &str) {
    if is_key(key) {
        over(key);
    }
}

/// Deletes every answer that waits: it is somebody else's phone now. The folder stays, with what the host said of it.
pub(super) fn forget() -> Result<(), Failure> {
    with_kept(|folder, _| {
        for entry in folder.into_iter().filter_map(|folder| fs::read_dir(folder).ok()).flatten() {
            let file = entry?.path();
            if file.extension().is_some() {
                fs::remove_file(file)?;
            }
        }
        Ok(())
    })
}

/// Files without an ending, which are no answers: a registration that was to end and has not, and that there is one.
const OWED: &str = "unregister";
const REGISTERED: &str = "registered";

fn mark(name: &str, is_set: bool) {
    with_kept(|folder, _| {
        let Some(folder) = folder else { return };
        let file = folder.join(name);
        let _ = if is_set { fs::create_dir_all(folder).and_then(|()| fs::write(file, "")) } else { fs::remove_file(file) };
    });
}

fn is_marked(name: &str) -> Option<bool> {
    with_kept(|folder, _| folder.map(|folder| folder.join(name).is_file()))
}

pub(super) fn owes_unregister() -> bool {
    is_marked(OWED).unwrap_or(false)
}

/// Counts the registrations of this process, so that the late end of one is not taken for that of the next.
static REGISTRATION: AtomicU64 = AtomicU64::new(0);
/// The newest one that was asked to end.
static ENDING: AtomicU64 = AtomicU64::new(u64::MAX);

pub(super) fn registers() {
    REGISTRATION.fetch_add(1, Ordering::SeqCst);
    mark(OWED, false);
    mark(REGISTERED, true);
}

pub(super) fn registration() -> u64 {
    REGISTRATION.load(Ordering::SeqCst)
}

/// The last registration is asked to end. Returns which it is.
pub(super) fn unregisters() -> u64 {
    let which = registration();
    ENDING.store(which, Ordering::SeqCst);
    mark(OWED, true);
    which
}

/// Whether somebody wants to be reached: there is a registration that nobody has asked to end.
pub(super) fn is_wanted() -> bool {
    ENDING.load(Ordering::SeqCst) != registration()
}

/// The registration `which` has ended. `false` when there is a newer one, which has not.
pub(super) fn is_unregistered(which: u64) -> bool {
    let is_last = which == registration();
    if is_last {
        mark(OWED, false);
        mark(REGISTERED, false);
    }
    is_last
}

/// Whether this phone has ever asked to be reached, and not ended it. Where nothing is kept it may have.
pub(super) fn is_registered() -> bool {
    is_marked(REGISTERED).unwrap_or(true)
}

/// Who is signed in, in a file without an ending, too: a process that was started for a push has to know.
const WHO: &str = "who";

/// Empty for nobody, and for a name that is there and cannot be read: it could be anybody's. `None` when there is none.
pub(super) fn who() -> Option<String> {
    with_kept(|folder, _| match fs::read_to_string(folder?.join(WHO)) {
        Ok(name) => Some(name),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(String::new()),
    })
}

/// `false` where nothing is kept.
pub(super) fn keep_who(name: &str) -> Result<bool, Failure> {
    with_kept(|folder, _| {
        let Some(folder) = folder else { return Ok(false) };
        let file = folder.join(WHO);
        fs::create_dir_all(folder)?;
        if name.is_empty() {
            // It takes no room, so a full disk does not keep the last person here.
            fs::write(file, "")?;
            return Ok(true);
        }
        let fresh = folder.join("who.new");
        fs::write(&fresh, name)?;
        fs::rename(fresh, file)?;
        Ok(true)
    })
}

/// As a new process finds it.
#[cfg(test)]
pub(super) fn another_process(folder: Option<&Path>) {
    *KEPT.lock().unwrap_or_else(PoisonError::into_inner) = Kept { folder: folder.map(Path::to_owned), here: BTreeSet::new() };
}
