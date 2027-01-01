//! Files that the camera, the pickers and plugins make for an app: photos, videos, and copies of pictures and documents. They lie in
//! the app's cache. What a host in Rust puts there has a folder of its own, so that two of one name are two files; the Android
//! runner gives every file a name that no other has. **A plugin puts a file that it makes for the app into [`FOLDER`]** in the cache,
//! under a name that no other has. What it puts elsewhere stays after a sign-out.
//!
//! **They are the app's.** It copies what it wants to keep, and deletes a file once it has used it. Nothing else deletes them,
//! with two exceptions: the system, when it needs room, and a sign-out ([`scion_core::signed_out`]), which deletes all of
//! them, because they are the last person's. **An app without accounts never signs anybody out, so nothing of Scion's ever
//! deletes these files there.**
//!
//! An answer that comes after a sign-out was asked for by the last person. Its file is deleted and the app gets an error.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use scion_core::Failure;

/// The folder in the cache, for what [`place`] and [`take_in`] put there, and for what a plugin makes.
pub const FOLDER: &str = "scion-taken";

/// What a sign-out calls them.
pub const PART: &str = "photos, videos and documents that were taken, picked or made by a plugin";

/// Counts the sign-outs.
pub(super) static SIGN_OUTS: AtomicU64 = AtomicU64::new(0);

/// The cache folder of the app, as its host has said it.
static CACHE: Mutex<Option<PathBuf>> = Mutex::new(None);

pub(super) fn cache() -> PathBuf {
    let said = CACHE.lock().unwrap_or_else(PoisonError::into_inner).clone();
    #[cfg(feature = "sdk-filesystem")]
    return said.unwrap_or_else(super::filesystem::cache_dir);
    #[cfg(not(feature = "sdk-filesystem"))]
    said.unwrap_or_else(std::env::temp_dir)
}

/// Has a sign-out delete the files. `cache` is the cache folder of the app. For a platform host, at every start of a process, also
/// of one without a screen.
pub fn install(cache: PathBuf) {
    *CACHE.lock().unwrap_or_else(PoisonError::into_inner) = Some(cache);
    scion_core::forgets(PART, forget);
}

/// Where a host puts a file that is called `name`: a folder that is there and has nothing else in it.
///
/// # Errors
/// When the folder could not be made.
pub fn place(name: &str) -> std::io::Result<PathBuf> {
    static FILES: AtomicU64 = AtomicU64::new(0);
    let all = cache().join(FOLDER);
    std::fs::create_dir_all(&all)?;
    loop {
        let own = all.join(format!("{}-{}", std::process::id(), FILES.fetch_add(1, Ordering::Relaxed)));
        match std::fs::create_dir(&own) {
            // A name can be anything a person or another app has thought of.
            Ok(()) => return Ok(own.join(Path::new(name).file_name().unwrap_or_else(|| "file".as_ref()))),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

/// Moves `file` to a [`place`] for `name`: for what the system puts where no sign-out looks, like the inbox of the document picker
/// on iOS.
///
/// # Errors
/// When it could be neither moved nor copied, or the copy could be made and the file is still there. Nothing is left in the cache
/// then.
pub fn take_in(file: &Path, name: &str) -> std::io::Result<PathBuf> {
    let dest = place(name)?;
    let moved = std::fs::rename(file, &dest).or_else(|_| std::fs::copy(file, &dest).and_then(|_| std::fs::remove_file(file)));
    if let Err(error) = moved {
        let _ = std::fs::remove_file(&dest);
        return Err(error);
    }
    Ok(dest)
}

/// Names directly in the cache: the Android runner's, and those that earlier versions gave on iOS. What was picked on iOS had its
/// own name there and cannot be told from the app's files.
pub(super) fn is_named(name: &str) -> bool {
    name == "scion-documents" || ["scion-photo-", "scion-video-", "scion-media-"].iter().any(|start| name.starts_with(start))
}

pub(super) fn delete(path: &Path) -> std::io::Result<()> {
    let gone = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    gone.or_else(|e| if e.kind() == ErrorKind::NotFound { Ok(()) } else { Err(e) })
}

/// The sign-out. What still records is stopped first, or it would go on writing, and filming whoever comes next.
fn forget() -> Result<(), Failure> {
    SIGN_OUTS.fetch_add(1, Ordering::SeqCst);
    let mut why = Vec::new();
    #[cfg(feature = "sdk-camera")]
    super::camera::stop_at_sign_out();
    let cache = cache();
    why.extend(delete(&cache.join(FOLDER)).err().map(|e| format!("{FOLDER}: {e}")));
    match std::fs::read_dir(&cache) {
        Ok(entries) => {
            let old = entries.flatten().filter(|entry| entry.file_name().to_str().is_some_and(is_named));
            why.extend(old.filter_map(|entry| delete(&entry.path()).err().map(|e| format!("{}: {e}", entry.file_name().display()))));
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => why.push(format!("the cache could not be listed: {e}")),
    }
    if why.is_empty() { Ok(()) } else { Err(Failure::Failed(why.join("; "))) }
}
