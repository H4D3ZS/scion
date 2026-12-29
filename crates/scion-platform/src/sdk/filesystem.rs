//! `scion::sdk::filesystem` — standard app directories and ergonomic file I/O.
//!
//! The four sandbox directories come from a platform [`DirProvider`] the host installs (iOS
//! `NSSearchPathForDirectoriesInDomains`, Android `Context.getFilesDir()` / `getCacheDir()` /
//! `getNoBackupFilesDir()`); without one (desktop/test host) they fall back to a per-app data root
//! (`$SCION_APP_DATA_DIR` or `~/.scion/app-data`) and the system temp dir. The read/write/list
//! helpers are plain `std::fs`, so they are host-testable.
//!
//! On Android a background task gets the directories of the app, in a process without an activity too. A
//! directory that the platform does not tell has no substitute: every call on it fails and says why.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

/// The four standard directories, resolved natively per platform.
pub trait DirProvider: Send + Sync {
    /// User documents (backed up).
    fn documents(&self) -> PathBuf;
    /// Purgeable cache.
    fn cache(&self) -> PathBuf;
    /// Temporary scratch.
    fn temp(&self) -> PathBuf;
    /// App-support / no-backup storage (databases, keystores).
    fn app_support(&self) -> PathBuf;
}

type Provider = Box<dyn DirProvider>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

/// Installs the platform directory provider (host only).
pub fn install(provider: impl DirProvider + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(provider));
}

/// Nothing can be made under a device file, by this module or past it.
const NOWHERE: &str = "/dev/null";
const NO_DIRECTORY: &str = "no directory: ";

/// What a [`DirProvider`] answers for a directory that it cannot tell (host only): a path under which nothing
/// exists and nothing can be made. The calls of this module and of `sdk::sqlite` fail on it with `why`.
#[must_use]
pub fn unusable(why: &str) -> PathBuf {
    Path::new(NOWHERE).join(format!("{NO_DIRECTORY}{}", why.replace(['/', '\0'], ".")))
}

/// `path`, or why the directory it is in cannot be told.
pub(crate) fn usable(path: &Path) -> io::Result<&Path> {
    let first = path.strip_prefix(NOWHERE).ok().and_then(|rest| rest.iter().next());
    match first.map(|name| name.to_string_lossy()) {
        Some(why) if why.starts_with(NO_DIRECTORY) => Err(io::Error::new(io::ErrorKind::NotFound, why.into_owned())),
        _ => Ok(path),
    }
}

fn app_data_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("SCION_APP_DATA_DIR") {
        return PathBuf::from(dir);
    }
    // The runner sets it before it loads the app. There is no home directory to fall back on.
    if cfg!(target_os = "android") {
        return unusable("the app has not started yet");
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".scion").join("app-data")
}

fn with_provider<T>(f: impl FnOnce(&dyn DirProvider) -> T, fallback: impl FnOnce() -> T) -> T {
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_deref() {
        Some(p) => f(p),
        None => fallback(),
    }
}

/// The documents directory (user files, backed up).
#[must_use]
pub fn documents_dir() -> PathBuf {
    with_provider(|p| p.documents(), || app_data_root().join("Documents"))
}

/// The purgeable cache directory.
#[must_use]
pub fn cache_dir() -> PathBuf {
    with_provider(|p| p.cache(), || app_data_root().join("Caches"))
}

/// The temporary scratch directory.
#[must_use]
pub fn temp_dir() -> PathBuf {
    with_provider(|p| p.temp(), std::env::temp_dir)
}

/// The app-support / no-backup directory (databases, secure stores).
#[must_use]
pub fn app_support_dir() -> PathBuf {
    with_provider(|p| p.app_support(), app_data_root)
}

/// File metadata returned by [`metadata`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileMetadata {
    /// Size in bytes.
    pub size: u64,
    /// `true` for a directory.
    pub is_dir: bool,
    /// Last-modified time as seconds since the Unix epoch, when available.
    pub modified_unix: Option<u64>,
}

/// Reads a file's bytes.
///
/// # Errors
/// Any `std::fs::read` error.
pub fn read_bytes(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    std::fs::read(usable(path.as_ref())?)
}

/// Writes bytes to a file, creating parent directories.
///
/// # Errors
/// Any filesystem error.
pub fn write_bytes(path: impl AsRef<Path>, bytes: &[u8]) -> io::Result<()> {
    let path = usable(path.as_ref())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, bytes)
}

/// Reads a UTF-8 file.
///
/// # Errors
/// I/O or UTF-8 errors.
pub fn read_string(path: impl AsRef<Path>) -> io::Result<String> {
    std::fs::read_to_string(usable(path.as_ref())?)
}

/// Writes a UTF-8 string, creating parent directories.
///
/// # Errors
/// Any filesystem error.
pub fn write_string(path: impl AsRef<Path>, text: &str) -> io::Result<()> {
    write_bytes(path, text.as_bytes())
}

/// Whether a path exists.
#[must_use]
pub fn exists(path: impl AsRef<Path>) -> bool {
    path.as_ref().exists()
}

/// Removes a file or directory (recursively for directories).
///
/// # Errors
/// Any filesystem error.
pub fn remove(path: impl AsRef<Path>) -> io::Result<()> {
    let path = usable(path.as_ref())?;
    if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// Reads a path's [`FileMetadata`].
///
/// # Errors
/// Any filesystem error.
pub fn metadata(path: impl AsRef<Path>) -> io::Result<FileMetadata> {
    let meta = std::fs::metadata(usable(path.as_ref())?)?;
    let modified_unix = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    Ok(FileMetadata {
        size: meta.len(),
        is_dir: meta.is_dir(),
        modified_unix,
    })
}

/// Lists a directory's entries (full paths), sorted.
///
/// # Errors
/// Any filesystem error.
pub fn list_dir(path: impl AsRef<Path>) -> io::Result<Vec<PathBuf>> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(usable(path.as_ref())?)?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_dirs_resolve_without_a_provider() {
        // No provider installed (host): the four dirs resolve to real paths.
        assert!(documents_dir().ends_with("Documents"));
        assert!(cache_dir().ends_with("Caches"));
        assert!(!temp_dir().as_os_str().is_empty());
        assert!(!app_support_dir().as_os_str().is_empty());
    }

    #[test]
    fn read_write_list_remove_round_trip() {
        let base = std::env::temp_dir().join(format!("scion_fs_{}", std::process::id()));
        let file = base.join("sub/hello.txt");
        write_string(&file, "hi there").unwrap();
        assert!(exists(&file));
        assert_eq!(read_string(&file).unwrap(), "hi there");
        write_bytes(&file, &[1, 2, 3]).unwrap();
        assert_eq!(read_bytes(&file).unwrap(), vec![1, 2, 3]);
        let meta = metadata(&file).unwrap();
        assert_eq!(meta.size, 3);
        assert!(!meta.is_dir);
        let listed = list_dir(base.join("sub")).unwrap();
        assert!(listed.iter().any(|p| p.ends_with("hello.txt")));
        remove(&base).unwrap();
        assert!(!exists(&file));
    }
}
