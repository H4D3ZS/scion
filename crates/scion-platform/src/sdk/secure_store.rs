//! `scion::sdk::secure_store` — encrypted key/value storage, a thin typed facade over the
//! process [`crate::secure`] backend (iOS Keychain / Android Keystore; an in-memory store on a
//! debug host). Values are UTF-8 strings; an optional service namespace prefixes keys so several
//! features can share one keystore without collision.

use crate::{PlatformError, secure};

fn scoped(service: Option<&str>, key: &str) -> String {
    match service {
        Some(s) if !s.is_empty() => format!("{s}\u{0}{key}"),
        _ => key.to_string(),
    }
}

/// Stores `value` under `key`.
///
/// # Errors
/// When no secure backend is installed (release host) or the keystore rejects the write.
pub fn set(key: &str, value: &str) -> Result<(), PlatformError> {
    set_in(None, key, value)
}

/// Reads the string stored under `key`, or `None` if absent.
///
/// # Errors
/// When no secure backend is installed or the read fails.
pub fn get(key: &str) -> Result<Option<String>, PlatformError> {
    get_in(None, key)
}

/// Removes `key`.
///
/// # Errors
/// When no secure backend is installed or the delete fails.
pub fn delete(key: &str) -> Result<(), PlatformError> {
    delete_in(None, key)
}

/// Whether `key` is present.
///
/// # Errors
/// When no secure backend is installed or the read fails.
pub fn contains(key: &str) -> Result<bool, PlatformError> {
    Ok(get(key)?.is_some())
}

/// [`set`] within a service namespace.
///
/// # Errors
/// See [`set`].
pub fn set_in(service: Option<&str>, key: &str, value: &str) -> Result<(), PlatformError> {
    let mut store = secure::open()?;
    store.set(&scoped(service, key), value.as_bytes())
}

/// [`get`] within a service namespace.
///
/// # Errors
/// See [`get`].
pub fn get_in(service: Option<&str>, key: &str) -> Result<Option<String>, PlatformError> {
    let store = secure::open()?;
    match store.get(&scoped(service, key))? {
        Some(bytes) => Ok(Some(String::from_utf8(bytes).map_err(|_| {
            PlatformError::System("secure_store value is not valid UTF-8".to_string())
        })?)),
        None => Ok(None),
    }
}

/// [`delete`] within a service namespace.
///
/// # Errors
/// See [`delete`].
pub fn delete_in(service: Option<&str>, key: &str) -> Result<(), PlatformError> {
    let mut store = secure::open()?;
    store.delete(&scoped(service, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_the_debug_backend() {
        // On a debug host `secure::open()` is a shared in-memory store.
        set("sdk_ss_token", "abc123").unwrap();
        assert_eq!(get("sdk_ss_token").unwrap().as_deref(), Some("abc123"));
        assert!(contains("sdk_ss_token").unwrap());
        delete("sdk_ss_token").unwrap();
        assert_eq!(get("sdk_ss_token").unwrap(), None);
        assert!(!contains("sdk_ss_token").unwrap());
    }

    #[test]
    fn namespaces_isolate_keys() {
        set_in(Some("svc_a"), "k", "A").unwrap();
        set_in(Some("svc_b"), "k", "B").unwrap();
        assert_eq!(get_in(Some("svc_a"), "k").unwrap().as_deref(), Some("A"));
        assert_eq!(get_in(Some("svc_b"), "k").unwrap().as_deref(), Some("B"));
        delete_in(Some("svc_a"), "k").unwrap();
        delete_in(Some("svc_b"), "k").unwrap();
    }
}
