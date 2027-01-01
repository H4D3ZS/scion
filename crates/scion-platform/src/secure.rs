//! The process's [`SecureStorage`] backend: the iOS Keychain or the Android Keystore the platform
//! host installs at boot, an in-memory store on a debug desktop host, and an explicit error in a
//! release build nothing installed into. There is no silent mock in a shipped app.
//!
//! ```
//! use scion_platform::secure;
//! let mut store = secure::open().expect("a backend");
//! store.set("session", b"token").unwrap();
//! assert_eq!(store.get("session").unwrap().as_deref(), Some(&b"token"[..]));
//! store.delete("session").unwrap();
//! assert_eq!(store.get("session").unwrap(), None);
//! ```
//!
//! Prefer a [`Vault`] over it for a session: it can say that a value did not come along to a new phone, where
//! the store only knows that there is none.

use std::path::Path;
use std::sync::{Mutex, OnceLock, PoisonError};

use scion_core::Redacted;

use crate::storage::{KvStore, StorageError, app_data_path, kv_at};
use crate::{PlatformError, SecureStorage};

/// A backend handle: the trait object every caller gets from [`open`].
pub type BoxedSecureStorage = Box<dyn SecureStorage<Error = PlatformError> + Send>;

type Factory = Box<dyn Fn() -> BoxedSecureStorage + Send + Sync>;

static FACTORY: OnceLock<Mutex<Option<Factory>>> = OnceLock::new();

fn factory() -> &'static Mutex<Option<Factory>> {
    FACTORY.get_or_init(|| Mutex::new(None))
}

/// Installs the platform backend (`scion-ios` installs the Keychain, `scion-android` the
/// Keystore). Replaces any earlier backend; apps never call it.
pub fn install(open: impl Fn() -> BoxedSecureStorage + Send + Sync + 'static) {
    *factory().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(open));
}

/// Opens the process's secure store.
///
/// # Errors
/// [`PlatformError::Unavailable`] in a release build whose host installed no backend, so a
/// missing Keychain / Keystore never degrades into a plaintext or in-memory store unnoticed.
pub fn open() -> Result<BoxedSecureStorage, PlatformError> {
    if let Some(open) = factory().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        return Ok(open());
    }
    #[cfg(debug_assertions)]
    {
        Ok(Box::new(DebugMemoryStorage))
    }
    #[cfg(not(debug_assertions))]
    {
        Err(PlatformError::Unavailable(
            "no SecureStorage backend: the platform host (scion-ios / scion-android) installs one at boot".to_string(),
        ))
    }
}

/// Whether a secret may leave the device it was stored on. Say it for each one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moves {
    /// It stays here. For a session, a refresh token, a key that names this device: the server can revoke one
    /// device without the others, and a stolen backup opens nothing.
    Never,
    /// It may go to the user's next device in an encrypted backup. For what only the user has and nobody can
    /// issue again.
    ///
    /// iOS can do this. Android cannot: a Keystore key never leaves the phone, so [`Vault::keep`] refuses
    /// and stores nothing.
    WithBackup,
}

/// What [`Vault::recall`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recalled {
    /// The value. Its `Debug` is masked.
    Value(Redacted<Vec<u8>>),
    /// Nothing was stored, or it was forgotten.
    Missing,
    /// It was stored, by this app on another device or before it was installed again, and did not come along.
    /// It will not come back, so do not try again: ask the user to sign in. Nothing has failed.
    LeftBehind,
}

/// The [`SecureStorage`] of this process, and the names of what was put in it.
///
/// The names are in the app's ordinary data, which a backup does take along. A name without its value is how a
/// new installation knows what is missing. Do not put anything secret in a name.
///
/// ```no_run
/// use scion_platform::secure::{Moves, Recalled, Vault};
/// let mut vault = Vault::open()?;
/// vault.keep("session", b"token", Moves::Never)?;
/// let note = match vault.recall("session")? {
///     Recalled::Value(token) => format!("Signed in with {} bytes", token.expose().len()),
///     Recalled::Missing => "Sign in".to_owned(),
///     Recalled::LeftBehind => "This is a new phone. Sign in again to continue.".to_owned(),
/// };
/// println!("{note}");
/// vault.forget("session")?;
/// # Ok::<(), scion_platform::PlatformError>(())
/// ```
pub struct Vault {
    store: BoxedSecureStorage,
    names: KvStore,
}

impl Vault {
    /// The vault of this app.
    ///
    /// # Errors
    /// As [`open`].
    pub fn open() -> Result<Self, PlatformError> {
        Ok(Self::over(open()?, &app_data_path("")))
    }

    /// A vault over `store` whose names are kept in the app data directory `dir`, for a test.
    #[must_use]
    pub fn over(store: BoxedSecureStorage, dir: &Path) -> Self {
        // Beside the app's own document and not in it, where a damaged name would set the ledger aside.
        Self { store, names: kv_at(dir.join("secure-names")) }
    }

    /// Stores `value` under `name`, over what is there.
    ///
    /// # Errors
    /// [`PlatformError::Unavailable`] for [`Moves::WithBackup`] where nothing moves, and what the platform says
    /// when it cannot store the value. What was there before is then still there.
    pub fn keep(&mut self, name: &str, value: &[u8], moves: Moves) -> Result<(), PlatformError> {
        match moves {
            Moves::Never => self.store.set(name, value)?,
            Moves::WithBackup => self.store.set_moving(name, value).unwrap_or_else(|| {
                Err(PlatformError::Unavailable("on this platform a secret cannot move to another device".to_owned()))
            })?,
        }
        self.note(name, true);
        Ok(())
    }

    /// The value under `name`, or why there is none.
    ///
    /// # Errors
    /// When the platform cannot tell now. [`PlatformError::Unavailable`] means that it can later: after a restart
    /// an iPhone opens nothing until it was unlocked once. **An error is no reason to ask somebody to sign in again**: the secret
    /// may be there, and a new sign-in would write over it. [`Recalled::Missing`] and [`Recalled::LeftBehind`] are.
    pub fn recall(&self, name: &str) -> Result<Recalled, PlatformError> {
        if let Some(value) = self.store.get(name)? {
            // Also for what was stored before there were names.
            self.note(name, true);
            return Ok(Recalled::Value(Redacted::new(value)));
        }
        let was_here = match self.names.contains(name) {
            // Nobody can say whether it was ever here, so this is no "sign in".
            Err(e @ StorageError::NoFolder) => return Err(PlatformError::Unavailable(e.to_string())),
            // The names are a hint, and a damaged one must not keep anybody out.
            other => other.unwrap_or(false),
        };
        let left_behind = self.store.left_behind(name)? || was_here;
        Ok(if left_behind { Recalled::LeftBehind } else { Recalled::Missing })
    }

    /// Deletes `name`, and that it ever was.
    ///
    /// # Errors
    /// When the value may still be there.
    pub fn forget(&mut self, name: &str) -> Result<(), PlatformError> {
        // The name first. If the value then stays, the next `recall` finds both again; the other way round,
        // signing out would read as having moved.
        self.note(name, false);
        self.store.delete(name)
    }

    /// The names are a hint for the next installation, so one that cannot be written fails nothing here.
    fn note(&self, name: &str, is_there: bool) {
        let _ = match (is_there, self.names.contains(name).unwrap_or(false)) {
            (true, false) => self.names.set(name, &true),
            (false, true) => self.names.remove(name),
            _ => Ok(()),
        };
    }
}

/// Process-wide in-memory store for debug desktop hosts (tests, `cargo run`, `scion verify`):
/// every [`open`] sees the same items, like a device store would, and nothing is persisted.
#[cfg(debug_assertions)]
struct DebugMemoryStorage;

#[cfg(debug_assertions)]
fn debug_items() -> &'static Mutex<std::collections::HashMap<String, Vec<u8>>> {
    static ITEMS: OnceLock<Mutex<std::collections::HashMap<String, Vec<u8>>>> = OnceLock::new();
    ITEMS.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

#[cfg(debug_assertions)]
impl SecureStorage for DebugMemoryStorage {
    type Error = PlatformError;

    fn set(&mut self, key: &str, value: &[u8]) -> Result<(), Self::Error> {
        debug_items().lock().unwrap_or_else(PoisonError::into_inner).insert(key.to_string(), value.to_vec());
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, Self::Error> {
        Ok(debug_items().lock().unwrap_or_else(PoisonError::into_inner).get(key).cloned())
    }

    fn delete(&mut self, key: &str) -> Result<(), Self::Error> {
        debug_items().lock().unwrap_or_else(PoisonError::into_inner).remove(key);
        Ok(())
    }
}

/// Explicit file-backed [`SecureStorage`] fallback for desktop CLI runs and host tests.
/// Never auto-selected in mobile release builds (use [`install`] on iOS/Android instead).
#[derive(Clone, Debug)]
pub struct FileFallbackStorage {
    path: std::path::PathBuf,
}

impl FileFallbackStorage {
    /// Creates a file-backed store persisting key/value entries as JSON at `path`.
    #[must_use]
    pub fn new(path: impl Into<std::path::PathBuf>) -> Self {
        Self { path: path.into() }
    }

    fn load_map(&self) -> Result<std::collections::BTreeMap<String, Vec<u8>>, PlatformError> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| PlatformError::System(format!("corrupt credential store: {e}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Ok(std::collections::BTreeMap::new())
            }
            Err(e) => Err(PlatformError::System(e.to_string())),
        }
    }

    fn save_map(
        &self,
        map: &std::collections::BTreeMap<String, Vec<u8>>,
    ) -> Result<(), PlatformError> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| PlatformError::System(e.to_string()))?;
        }
        let bytes =
            serde_json::to_vec_pretty(map).map_err(|e| PlatformError::System(e.to_string()))?;
        std::fs::write(&self.path, bytes).map_err(|e| PlatformError::System(e.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
}

impl SecureStorage for FileFallbackStorage {
    type Error = PlatformError;

    fn set(&mut self, key: &str, value: &[u8]) -> Result<(), Self::Error> {
        let mut map = self.load_map()?;
        map.insert(key.to_string(), value.to_vec());
        self.save_map(&map)
    }

    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, Self::Error> {
        Ok(self.load_map()?.get(key).cloned())
    }

    fn delete(&mut self, key: &str) -> Result<(), Self::Error> {
        let mut map = self.load_map()?;
        map.remove(key);
        self.save_map(&map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_host_store_is_shared_across_opens_and_a_backend_overrides_it() {
        let mut a = open().unwrap();
        a.set("k", b"v").unwrap();
        assert_eq!(open().unwrap().get("k").unwrap().as_deref(), Some(&b"v"[..]));

        struct Fixed;
        impl SecureStorage for Fixed {
            type Error = PlatformError;
            fn set(&mut self, _: &str, _: &[u8]) -> Result<(), PlatformError> {
                Err(PlatformError::PermissionDenied("read-only".into()))
            }
            fn get(&self, key: &str) -> Result<Option<Vec<u8>>, PlatformError> {
                Ok(Some(key.as_bytes().to_vec()))
            }
            fn delete(&mut self, _: &str) -> Result<(), PlatformError> {
                Ok(())
            }
        }
        install(|| Box::new(Fixed));
        let mut store = open().unwrap();
        assert_eq!(store.get("k").unwrap().as_deref(), Some(&b"k"[..]));
        assert!(store.set("k", b"x").is_err());
    }
}
