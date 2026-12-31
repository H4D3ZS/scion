//! The passcode: where it is kept, and the three things that are done with it.
//!
//! The digits are in the Keychain or the Keystore, through [`SecureStorage`], and nowhere else. The
//! ledger is an ordinary file that is copied, backed up and set aside, and all it says is that there
//! is a passcode ([`Profile::lock`]). What may be done is decided in [`crate::domain::passcode`];
//! here the passcode is fetched, and what was decided is written down in an order that a crash or a
//! full disk cannot turn into an open app or a lock with no key.
//!
//! The ledger's half is passed in as a closure, so all of it runs over a `MockSecureStorage`, with no
//! screen and no runtime.

use scion::scion_platform::secure::{self, BoxedSecureStorage};
use scion::scion_platform::{PlatformError, SecureStorage};
use scion::sdk::biometrics::{self, BiometricKind, BiometricOutcome, BiometricPromptOptions};

use crate::data::Profile;
use crate::domain::passcode::{self, Change, Lock, Passcode, Refusal, Request};

/// Where the digits are kept.
const KEY: &str = "finance.passcode";

/// Something that keeps secrets.
type Secrets = dyn SecureStorage<Error = PlatformError>;

/// This device's secure store. One that will not open refuses everything it is asked, so what cannot
/// be reached is reported like any other failure, and never taken for "there is no passcode".
#[must_use]
pub fn device() -> BoxedSecureStorage {
    secure::open().unwrap_or_else(|why| Box::new(Shut(why)))
}

struct Shut(PlatformError);

impl SecureStorage for Shut {
    type Error = PlatformError;

    fn set(&mut self, _: &str, _: &[u8]) -> Result<(), PlatformError> {
        Err(self.0.clone())
    }

    fn get(&self, _: &str) -> Result<Option<Vec<u8>>, PlatformError> {
        Err(self.0.clone())
    }

    fn delete(&mut self, _: &str) -> Result<(), PlatformError> {
        Err(self.0.clone())
    }
}

/// The lock in force. A ledger that says there is one is believed even when the passcode is not
/// there: that happens to a ledger restored to another phone, since the passcode stays on the first.
#[must_use]
pub fn in_force(profile: &Profile, secrets: &Secrets) -> Lock {
    if !profile.lock {
        return Lock::Off;
    }
    let held = match secrets.get(KEY) {
        Ok(Some(bytes)) => String::from_utf8(bytes).unwrap_or_default(),
        // Not moved yet: see `adopt`.
        Ok(None) | Err(_) => profile.legacy_pin.clone(),
    };
    Passcode::typed(&held).map_or(Lock::Unreadable, Lock::On)
}

/// What this phone can recognise its owner by at this moment, in the word the phone has for it.
#[must_use]
pub fn recognises_by() -> Option<&'static str> {
    let sensor = biometrics::availability();
    match sensor.kind {
        _ if !sensor.can_authenticate => None,
        BiometricKind::FaceId => Some("Face ID"),
        BiometricKind::TouchId => Some("Touch ID"),
        BiometricKind::Fingerprint => Some("your fingerprint"),
        BiometricKind::Iris => Some("your eyes"),
        BiometricKind::None => None,
    }
}

/// Whether the phone may open the lock in place of the passcode: the owner said so, and the passcode is on this phone. A ledger
/// that was restored to another one is not opened by whoever that one recognises.
#[must_use]
pub fn may_recognise(profile: &Profile, secrets: &Secrets) -> bool {
    profile.recognise && matches!(in_force(profile, secrets), Lock::On(_))
}

/// Has the phone look, and calls `recognised` if it is its owner, on whatever thread the answer comes. The passcode of the phone
/// itself is not taken for an answer: others may know it.
pub fn recognise(recognised: impl FnOnce() + Send + 'static) {
    let options = BiometricPromptOptions {
        reason: "Open your ledger".into(),
        title: "Open your ledger".into(),
        ..BiometricPromptOptions::default()
    };
    let answer = move |answer| {
        if matches!(answer, Ok(BiometricOutcome::Authenticated)) {
            recognised();
        }
    };
    biometrics::authenticate(options, Box::new(answer));
}

/// Whether `entered` opens the app.
///
/// # Errors
///
/// Why it does not.
pub fn unlock(profile: &Profile, secrets: &Secrets, entered: &str) -> Result<(), Refusal> {
    passcode::check(&in_force(profile, secrets), entered)
}

/// Turns the lock on or off, or changes the passcode, and says which way the lock now is.
///
/// `write` puts the lock's new state in the ledger, forgets [`Profile::legacy_pin`], and answers
/// whether that reached the disk.
///
/// # Errors
///
/// Why nothing was changed.
pub fn change(
    profile: &Profile,
    secrets: &mut Secrets,
    request: &Request,
    write: impl FnOnce(bool) -> bool,
) -> Result<bool, Refusal> {
    match passcode::decide(&in_force(profile, secrets), request)? {
        Change::Set(fresh) => {
            // The passcode first: a ledger that says "locked" is only written once there is a key.
            secrets.set(KEY, fresh.digits().as_bytes()).map_err(|_| Refusal::NotKept)?;
            write(true);
            Ok(true)
        }
        Change::TurnOff => {
            // The ledger first, and the passcode only if that is on the disk. The other way round, a
            // failed write leaves the next launch locked with nothing that opens it. A passcode that
            // will not go is one nobody asks for, and the next one replaces it.
            if write(false) {
                let _ = secrets.delete(KEY);
            }
            Ok(false)
        }
    }
}

/// Moves a passcode out of a ledger saved by a version that kept it there. `forget` clears it from the
/// ledger, and is called only once the passcode is somewhere safer. Until then it still opens the app.
pub fn adopt(profile: &Profile, secrets: &mut Secrets, forget: impl FnOnce()) {
    if profile.legacy_pin.is_empty() {
        return;
    }
    // One already there is newer: this move was made before, and its last step did not reach the disk.
    let moved = matches!(secrets.get(KEY), Ok(Some(_)));
    if profile.lock
        && !moved
        && let Some(held) = Passcode::typed(&profile.legacy_pin)
        && secrets.set(KEY, held.digits().as_bytes()).is_err()
    {
        return;
    }
    forget();
}

/// Forgets the passcode, for a ledger that is being started over.
pub fn forget(secrets: &mut Secrets) {
    let _ = secrets.delete(KEY);
}

// The mock is not in a release build of the framework.
#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use scion::scion_platform::MockSecureStorage;
    use std::cell::Cell;

    fn locked() -> Profile {
        Profile { lock: true, ..Profile::default() }
    }

    fn holding(digits: &str) -> MockSecureStorage {
        MockSecureStorage::new().with_item(KEY, digits)
    }

    fn held(secrets: &MockSecureStorage) -> Option<String> {
        secrets.get(KEY).unwrap().map(|b| String::from_utf8(b).unwrap())
    }

    fn ask(current: &str, lock: bool, fresh: &str) -> Request {
        Request { current: current.into(), lock, fresh: fresh.into() }
    }

    fn broken() -> Shut {
        Shut(PlatformError::System("broken".into()))
    }

    #[test]
    fn a_passcode_opens_the_app_it_was_set_on() {
        let mut secrets = MockSecureStorage::new();
        assert_eq!(change(&Profile::default(), &mut secrets, &ask("", true, "1234"), |on| on), Ok(true));
        assert_eq!(unlock(&locked(), &secrets, "1234"), Ok(()));
        assert_eq!(unlock(&locked(), &secrets, "4321"), Err(Refusal::Wrong));
        assert_eq!(unlock(&locked(), &secrets, ""), Err(Refusal::Wrong));
    }

    #[test]
    fn nothing_is_written_until_the_passcode_in_force_is_given() {
        let mut secrets = holding("1234");
        for request in [ask("", false, ""), ask("0000", false, ""), ask("0000", true, "5678")] {
            let refused = change(&locked(), &mut secrets, &request, |_| panic!("the ledger was written"));
            assert_eq!(refused, Err(Refusal::Wrong));
        }
        assert_eq!(held(&secrets).as_deref(), Some("1234"));
    }

    #[test]
    fn turning_it_off_forgets_the_digits() {
        let mut secrets = holding("1234");
        assert_eq!(change(&locked(), &mut secrets, &ask("1234", false, ""), |_| true), Ok(false));
        assert_eq!(held(&secrets), None);
    }

    #[test]
    fn a_lock_that_could_not_be_turned_off_on_the_disk_keeps_its_key() {
        let mut secrets = holding("1234");
        assert_eq!(change(&locked(), &mut secrets, &ask("1234", false, ""), |_| false), Ok(false));
        // The next launch reads a ledger that still says "locked".
        assert_eq!(unlock(&locked(), &secrets, "1234"), Ok(()));
    }

    #[test]
    fn a_passcode_that_cannot_be_kept_does_not_lock_the_app() {
        let refused = change(&Profile::default(), &mut broken(), &ask("", true, "1234"), |_| panic!("locked with no key"));
        assert_eq!(refused, Err(Refusal::NotKept));
    }

    #[test]
    fn a_lock_whose_passcode_is_missing_or_unreadable_stays_shut() {
        let (missing, mangled) = (MockSecureStorage::new(), holding("?"));
        let stores: [&Secrets; 3] = [&missing, &mangled, &broken()];
        for secrets in stores {
            assert_eq!(unlock(&locked(), secrets, ""), Err(Refusal::Unreadable));
            assert_eq!(unlock(&locked(), secrets, "1234"), Err(Refusal::Unreadable));
        }
    }

    #[test]
    fn a_passcode_in_an_old_ledger_is_moved_and_then_cleared() {
        let old = Profile { legacy_pin: "1234".into(), ..locked() };
        let mut secrets = MockSecureStorage::new();
        let cleared = Cell::new(false);
        adopt(&old, &mut secrets, || cleared.set(true));
        assert!(cleared.get());
        assert_eq!(unlock(&locked(), &secrets, "1234"), Ok(()));
    }

    #[test]
    fn an_old_passcode_that_cannot_be_moved_is_not_lost() {
        let old = Profile { legacy_pin: "1234".into(), ..locked() };
        adopt(&old, &mut broken(), || panic!("cleared, and kept nowhere"));
        assert_eq!(unlock(&old, &broken(), "1234"), Ok(()));
        assert_eq!(unlock(&old, &broken(), "0000"), Err(Refusal::Wrong));
    }

    #[test]
    fn an_old_passcode_does_not_replace_a_newer_one() {
        let old = Profile { legacy_pin: "1234".into(), ..locked() };
        let mut secrets = holding("5678");
        let cleared = Cell::new(false);
        adopt(&old, &mut secrets, || cleared.set(true));
        assert!(cleared.get());
        assert_eq!(held(&secrets).as_deref(), Some("5678"));
    }

    #[test]
    fn a_passcode_left_behind_by_a_lock_that_is_off_is_only_cleared() {
        let old = Profile { legacy_pin: "1234".into(), ..Profile::default() };
        let mut secrets = MockSecureStorage::new();
        let cleared = Cell::new(false);
        adopt(&old, &mut secrets, || cleared.set(true));
        assert!(cleared.get());
        assert_eq!(held(&secrets), None);
    }
}
