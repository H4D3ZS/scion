//! Where the bytes of [`storage`](super) go. A phone and a desktop have files ([`Files`]); an app in a
//! browser asks the page it runs in ([`HostDisk`]). Everything above this line is the same code on all
//! of them, so a damaged save is treated the same way everywhere.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// The few things storage asks of a disk.
///
/// A write that returns `Ok` is kept. One that returns an error has left what was there before.
pub trait Disk: Send + Sync {
    /// The bytes at `path`.
    ///
    /// # Errors
    /// [`ErrorKind::NotFound`] when nothing was ever written there. No other error may be taken for it.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// Puts `bytes` at `path`, whole or not at all.
    ///
    /// # Errors
    /// When they could not be written.
    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Puts `bytes` at a `path` that has nothing yet.
    ///
    /// # Errors
    /// [`ErrorKind::AlreadyExists`] when it has, or when they could not be written.
    fn create(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Moves what is at `from` to `to`, over what is there. There is no moment with nothing at `to`.
    ///
    /// # Errors
    /// When it was not moved.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Deletes the file, or the empty directory, at `path`.
    ///
    /// # Errors
    /// When it is still there.
    fn remove(&self, path: &Path) -> io::Result<()>;

    /// The names of the files in `dir`, in no order.
    ///
    /// # Errors
    /// When they could not be listed.
    fn list(&self, dir: &Path) -> io::Result<Vec<String>>;
}

/// Where the app's folder is as long as nobody has said it. Nothing can be made under a device file, so a call that does
/// not come by here fails as well, and none says that there is nothing.
pub(super) const NO_FOLDER_YET: &str = "/dev/null/the folder of the app is not known yet";

/// Why there is no answer: on Android the runner says where the app's folder is before it loads the app, and it has not.
#[derive(Debug)]
pub(super) struct NoFolder;

impl std::fmt::Display for NoFolder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the folder of the app is not known yet: the runner sets SCION_APP_DATA_DIR before it loads the app")
    }
}

impl std::error::Error for NoFolder {}

/// `path` in the app's folder as it is known by now, for one that was made before it was. `folder` is what is known.
fn found(path: &Path, folder: impl FnOnce() -> Option<PathBuf>) -> io::Result<Cow<'_, Path>> {
    let Ok(rest) = path.strip_prefix(NO_FOLDER_YET) else { return Ok(Cow::Borrowed(path)) };
    folder().map(|folder| Cow::Owned(folder.join(rest))).ok_or_else(|| io::Error::other(NoFolder))
}

/// [`found`] on this device. It is asked at each call, and costs nothing where the folder was known from the start.
pub(super) fn now(path: &Path) -> io::Result<Cow<'_, Path>> {
    found(path, || std::env::var_os("SCION_APP_DATA_DIR").map(PathBuf::from))
}

/// One name for `path`, whether the app's folder was known when it was made or not.
pub(super) fn whatever_is_known(path: &Path) -> Cow<'_, Path> {
    unfound(path, std::env::var_os("SCION_APP_DATA_DIR").map(PathBuf::from))
}

fn unfound(path: &Path, folder: Option<PathBuf>) -> Cow<'_, Path> {
    match folder.as_ref().and_then(|folder| path.strip_prefix(folder).ok()) {
        Some(rest) => Cow::Owned(Path::new(NO_FOLDER_YET).join(rest)),
        None => Cow::Borrowed(path),
    }
}

/// The files of this device.
#[derive(Clone, Copy, Debug, Default)]
pub struct Files;

impl Disk for Files {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(now(path)?)
    }

    /// By way of a sibling `.part` file. Its bytes are on the disk before it gets the name: otherwise a
    /// power cut could leave the name on a file that is cut short, with the old one gone.
    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let path = &*now(path)?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        clear_old_parts(path);
        // A name of its own: with one for all, two that write the same file would write into each other's.
        static PARTS: AtomicU64 = AtomicU64::new(0);
        let mut part = path.as_os_str().to_owned();
        part.push(format!(".{}-{}.part", std::process::id(), PARTS.fetch_add(1, Ordering::Relaxed)));
        let written = fs::File::create_new(&part).and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        });
        let moved = written.and_then(|()| fs::rename(&part, path));
        if moved.is_err() {
            let _ = fs::remove_file(&part);
        }
        moved
    }

    fn create(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let path = &*now(path)?;
        let mut file = fs::File::create_new(path)?;
        if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
            let _ = fs::remove_file(path);
            return Err(e);
        }
        // Its name has to be on the disk as well.
        if let Some(dir) = path.parent() {
            let _ = fs::File::open(dir).and_then(|dir| dir.sync_all());
        }
        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(now(from)?, now(to)?)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        let path = now(path)?;
        if path.is_dir() { fs::remove_dir(path) } else { fs::remove_file(path) }
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in fs::read_dir(now(dir)?)? {
            names.extend(entry?.file_name().into_string());
        }
        Ok(names)
    }
}

/// Deletes the `.part` files that a process left when it was ended in the middle of a write, once for each file. One that
/// is less than an hour old may be of another process that writes now.
fn clear_old_parts(path: &Path) {
    static CLEARED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    if !CLEARED.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_owned()) {
        return;
    }
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|name| name.to_str())) else { return };
    let is_old = |entry: &fs::DirEntry| {
        let changed = entry.metadata().and_then(|data| data.modified()).ok();
        changed.and_then(|at| at.elapsed().ok()).is_some_and(|age| age > Duration::from_secs(3600))
    };
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let is_part = entry.file_name().to_str().is_some_and(|other| other.starts_with(name) && other.ends_with(".part"));
        if is_part && is_old(&entry) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// What a [`HostDisk`] asks the host for. The numbers are the wire format: `host_storage` in
/// `scion-wasm-abi`, and `storage.js` in the browser shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum HostOp {
    /// Fills the buffer with the bytes of the name, and answers how many there are. When that is more
    /// than fit, nothing was filled in.
    Read = 1,
    /// Puts the buffer under the name, whole or not at all. Answers 0.
    Replace = 2,
    /// Deletes the name. Answers 0, also when there was nothing.
    Remove = 3,
    /// As [`Self::Read`], with the names below a directory, one per line.
    List = 4,
}

/// Nothing is stored under the name.
pub const HOST_NOT_FOUND: i32 = -1;
/// The host did not understand the call.
pub const HOST_MALFORMED: i32 = -2;
/// The host has no room left. What was there before still is.
pub const HOST_FULL: i32 = -3;
/// This host keeps nothing for a guest.
pub const HOST_DISABLED: i32 = -4;
/// The same app saved something in another tab. Writing now would undo that.
pub const HOST_ELSEWHERE: i32 = -5;

type HostCall = dyn Fn(HostOp, &str, &mut [u8]) -> i32 + Send + Sync;

/// The disk of an app without one: every call goes to the host it runs in.
pub struct HostDisk {
    call: Box<HostCall>,
}

impl HostDisk {
    /// A disk over `call`, which takes what to do, a name and a buffer, and answers a length or one of
    /// the `HOST_*` numbers.
    #[must_use]
    pub fn new(call: impl Fn(HostOp, &str, &mut [u8]) -> i32 + Send + Sync + 'static) -> Self {
        Self { call: Box::new(call) }
    }

    fn call(&self, op: HostOp, path: &Path, buffer: &mut [u8]) -> io::Result<usize> {
        let answer = (self.call)(op, &path.to_string_lossy(), buffer);
        usize::try_from(answer).map_err(|_| match answer {
            HOST_NOT_FOUND => ErrorKind::NotFound.into(),
            HOST_FULL => io::Error::new(ErrorKind::StorageFull, "there is no room left for this site"),
            HOST_DISABLED => io::Error::new(ErrorKind::Unsupported, "nothing can be saved here"),
            HOST_ELSEWHERE => io::Error::new(
                ErrorKind::ResourceBusy,
                "the app is open in another tab, which has saved since; reload this one",
            ),
            _ => io::Error::other(format!("the host refused with {answer}")),
        })
    }

    /// Asks with a guess for the size, and again if there was more.
    fn fetch(&self, op: HostOp, path: &Path) -> io::Result<Vec<u8>> {
        let mut buffer = vec![0; 16 * 1024];
        loop {
            let size = self.call(op, path, &mut buffer)?;
            let fits = size <= buffer.len();
            buffer.resize(size, 0);
            if fits {
                return Ok(buffer);
            }
        }
    }
}

impl Disk for HostDisk {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.fetch(HostOp::Read, path)
    }

    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.call(HostOp::Replace, path, &mut bytes.to_vec()).map(drop)
    }

    // A guest is one thread, so nobody comes in between the two calls.
    fn create(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        match self.read(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => self.replace(path, bytes),
            Ok(_) => Err(ErrorKind::AlreadyExists.into()),
            Err(e) => Err(e),
        }
    }

    // Two copies for a moment rather than none.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.replace(to, &self.read(from)?)?;
        self.remove(from)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        self.call(HostOp::Remove, path, &mut []).map(drop)
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<String>> {
        let names = self.fetch(HostOp::List, dir)?;
        Ok(String::from_utf8_lossy(&names).lines().map(str::to_owned).collect())
    }
}

static INSTALLED: Mutex<Option<Arc<dyn Disk>>> = Mutex::new(None);

/// Host only: where [`kv`](super::kv) and [`SaveFile::new`](super::SaveFile::new) keep things from now
/// on. A `wasm32` guest installs its [`HostDisk`] here; everything else has [`Files`] already.
pub fn install_disk(disk: Arc<dyn Disk>) {
    *INSTALLED.lock().unwrap_or_else(PoisonError::into_inner) = Some(disk);
}

/// The installed disk, else the files of this device. On `wasm32` those answer every call with an error,
/// which is the truth.
pub(super) fn installed() -> Arc<dyn Disk> {
    INSTALLED.lock().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_else(|| Arc::new(Files))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_from_before_the_folder_was_known_is_in_it_afterwards() {
        let early = Path::new(NO_FOLDER_YET).join("people/7/scion-kv.json");
        let why = found(&early, || None).unwrap_err();
        assert!(why.kind() != ErrorKind::NotFound && why.get_ref().is_some_and(|why| why.is::<NoFolder>()), "{why:?}");
        let folder = PathBuf::from("/data/files");
        let late = folder.join("people/7/scion-kv.json");
        assert_eq!(&*found(&early, || Some(folder.clone())).unwrap(), late);
        assert_eq!(&*found(&late, || panic!("it has a place of its own")).unwrap(), late);
        // Both are one name for what is remembered about the file.
        assert_eq!(unfound(&early, None), unfound(&late, Some(folder.clone())));
        assert_eq!(&*unfound(Path::new("/elsewhere"), Some(folder)), Path::new("/elsewhere"));
    }

    /// A call that goes past [`Files`] must not say that there is nothing either.
    #[cfg(unix)]
    #[test]
    fn nothing_says_that_there_is_nothing() {
        let early = Path::new(NO_FOLDER_YET).join("parcel.png");
        assert_ne!(fs::read(&early).unwrap_err().kind(), ErrorKind::NotFound);
        assert!(fs::create_dir_all(early.parent().unwrap()).is_err());
    }
}
