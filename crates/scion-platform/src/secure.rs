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

use std::sync::{Mutex, OnceLock, PoisonError};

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
