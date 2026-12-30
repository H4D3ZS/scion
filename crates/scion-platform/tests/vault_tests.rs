//! A secret on a phone, and on the phone that comes after it.

#![cfg(debug_assertions)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use scion_platform::secure::{Moves, Recalled, Vault};
use scion_platform::{MockSecureStorage, PlatformError, SecureStorage};

/// One phone: a keychain, and the directory a backup copies.
struct Phone {
    keychain: Arc<Mutex<Keychain>>,
    data: PathBuf,
}

#[derive(Clone, Default)]
struct Keychain {
    stays: MockSecureStorage,
    moves: MockSecureStorage,
    can_move: bool,
    /// What a restored Android file holds without its key.
    left: Vec<String>,
    locked: bool,
}

struct Handle(Arc<Mutex<Keychain>>);

impl SecureStorage for Handle {
    type Error = PlatformError;

    fn set(&mut self, key: &str, value: &[u8]) -> Result<(), PlatformError> {
        self.0.lock().unwrap().stays.set(key, value)
    }

    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, PlatformError> {
        let keychain = self.0.lock().unwrap();
        if keychain.locked {
            return Err(PlatformError::Unavailable("not unlocked".into()));
        }
        Ok(keychain.stays.get(key)?.or(keychain.moves.get(key)?))
    }

    fn delete(&mut self, key: &str) -> Result<(), PlatformError> {
        let mut keychain = self.0.lock().unwrap();
        if keychain.locked {
            return Err(PlatformError::Unavailable("not unlocked".into()));
        }
        keychain.stays.delete(key)?;
        keychain.moves.delete(key)
    }

    fn left_behind(&self, key: &str) -> Result<bool, PlatformError> {
        Ok(self.0.lock().unwrap().left.iter().any(|left| left == key))
    }

    fn set_moving(&mut self, key: &str, value: &[u8]) -> Option<Result<(), PlatformError>> {
        let mut keychain = self.0.lock().unwrap();
        keychain.can_move.then(|| keychain.moves.set(key, value))
    }
}

impl Phone {
    fn new(name: &str, can_move: bool) -> Self {
        let data = std::env::temp_dir().join(format!("scion-a9-vault-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        fs::create_dir_all(&data).unwrap();
        Self { keychain: Arc::new(Mutex::new(Keychain { can_move, ..Keychain::default() })), data }
    }

    fn vault(&self) -> Vault {
        Vault::over(Box::new(Handle(Arc::clone(&self.keychain))), &self.data)
    }

    /// The next phone: the data of this one, and of its keychain only what moves.
    fn backed_up_to(&self, name: &str) -> Self {
        let next = Self::new(name, self.keychain.lock().unwrap().can_move);
        copy(&self.data, &next.data);
        next.keychain.lock().unwrap().moves = self.keychain.lock().unwrap().moves.clone();
        next
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.data);
    }
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), to).unwrap();
        }
    }
}

fn value(text: &str) -> Recalled {
    Recalled::Value(text.as_bytes().to_vec().into())
}

#[test]
fn a_new_phone_knows_what_did_not_come_along() {
    let old = Phone::new("old", true);
    old.vault().keep("session", b"s1", Moves::Never).unwrap();
    old.vault().keep("journal key", b"k", Moves::WithBackup).unwrap();
    assert_eq!(old.vault().recall("session").unwrap(), value("s1"));

    let new = old.backed_up_to("new");
    assert_eq!(new.vault().recall("session").unwrap(), Recalled::LeftBehind);
    assert_eq!(new.vault().recall("session").unwrap(), Recalled::LeftBehind, "asking is not an answer");
    assert_eq!(new.vault().recall("journal key").unwrap(), value("k"));
    assert_eq!(new.vault().recall("never stored").unwrap(), Recalled::Missing);

    new.vault().keep("session", b"s2", Moves::Never).unwrap();
    assert_eq!(new.vault().recall("session").unwrap(), value("s2"));
}

#[test]
fn a_restored_file_without_its_key_says_so_without_the_names() {
    let phone = Phone::new("file", false);
    phone.keychain.lock().unwrap().left = vec!["session".into()];
    assert_eq!(phone.vault().recall("session").unwrap(), Recalled::LeftBehind);
}

#[test]
fn signing_out_is_not_moving() {
    let old = Phone::new("signed-out", false);
    old.vault().keep("session", b"s1", Moves::Never).unwrap();
    old.vault().forget("session").unwrap();
    assert_eq!(old.vault().recall("session").unwrap(), Recalled::Missing);
    assert_eq!(old.backed_up_to("signed-out-new").vault().recall("session").unwrap(), Recalled::Missing);
}

#[test]
fn a_value_from_before_there_were_names_gets_one() {
    let old = Phone::new("unnamed", false);
    Handle(Arc::clone(&old.keychain)).set("session", b"s1").unwrap();
    assert_eq!(old.vault().recall("session").unwrap(), value("s1"));
    assert_eq!(old.backed_up_to("unnamed-new").vault().recall("session").unwrap(), Recalled::LeftBehind);
}

#[test]
fn a_secret_is_not_kept_under_a_promise_the_platform_cannot_keep() {
    let android = Phone::new("android", false);
    let refused = android.vault().keep("journal key", b"k", Moves::WithBackup);
    assert!(matches!(refused, Err(PlatformError::Unavailable(_))), "{refused:?}");
    assert_eq!(android.vault().recall("journal key").unwrap(), Recalled::Missing, "it was stored as one that stays");
}

#[test]
fn a_keychain_that_cannot_answer_now_has_lost_nothing() {
    let phone = Phone::new("locked", false);
    phone.vault().keep("session", b"s1", Moves::Never).unwrap();
    phone.keychain.lock().unwrap().locked = true;
    assert!(matches!(phone.vault().recall("session"), Err(PlatformError::Unavailable(_))));
    assert!(phone.vault().forget("session").is_err());
    phone.keychain.lock().unwrap().locked = false;
    assert_eq!(phone.vault().recall("session").unwrap(), value("s1"));
}

#[test]
fn a_secret_is_in_no_dump() {
    let shown = format!("{:?}", value("s1"));
    assert!(shown.contains("REDACTED") && !shown.contains("115"), "{shown}");
}
