//! What the system still holds of the screens after a sign-out is worth nothing.

use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use scion_core::{Runtime, StateSnapshot, signed_out};
use scion_platform::storage::disk::{Disk, Files};
use scion_platform::storage::person::Person;

/// Files, on a disk that can fill up.
#[derive(Default)]
struct Full(AtomicBool);

impl Disk for Full {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        Files.read(path)
    }
    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.0.load(Ordering::SeqCst) { Err(ErrorKind::StorageFull.into()) } else { Files.replace(path, bytes) }
    }
    fn create(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        Files.create(path, bytes)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        Files.rename(from, to)
    }
    fn remove(&self, path: &Path) -> io::Result<()> {
        Files.remove(path)
    }
    fn list(&self, dir: &Path) -> io::Result<Vec<String>> {
        Files.list(dir)
    }
}

/// A sign-out belongs to the process, so one test at a time.
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Whether `state` would be given to the app that starts now, as if none had started before.
fn is_given(person: &Person, state: &StateSnapshot) -> bool {
    let _ = person.mark(&mut StateSnapshot::new());
    person.take(state.clone()).is_some()
}

#[test]
fn a_state_from_before_a_sign_out_is_nobodys() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = std::env::temp_dir().join(format!("scion-person-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let disk = Arc::new(Full::default());
    let person = Person::on(Arc::clone(&disk) as Arc<dyn Disk>, dir.join("scion-person"));
    person.install();

    let _rt = Runtime::new();
    let mut ada = StateSnapshot::new();
    assert!(person.mark(&mut ada));
    assert!(is_given(&person, &ada), "nobody has signed out yet");

    assert!(signed_out().left.is_empty());
    assert!(!is_given(&person, &ada), "the system gives Ada's screens to the next one");
    let mut ben = StateSnapshot::new();
    assert!(person.mark(&mut ben) && is_given(&person, &ben));

    // The mark cannot be written: the sign-out says so, and is no plain success.
    disk.0.store(true, Ordering::SeqCst);
    let left = signed_out().left;
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].what, "the screens the system keeps");

    // A mark that is there and cannot be read could be anybody's.
    std::fs::write(dir.join("scion-person"), [0xFF, 0xFE]).unwrap();
    assert!(!is_given(&person, &ben) && !person.mark(&mut StateSnapshot::new()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The app ends itself while it is built from the state, or right after, and the system has the same one for the next start.
#[test]
fn a_state_is_used_once_until_the_app_has_left_the_screen_again() {
    let dir = std::env::temp_dir().join(format!("scion-person-used-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let disk = Arc::new(Full::default());
    let person = || Person::on(Arc::clone(&disk) as Arc<dyn Disk>, dir.join("scion-person"));
    let mut left = StateSnapshot::new();
    left.insert("cart", "3");
    assert!(person().mark(&mut left));
    assert!(person().is_theirs(&left) && person().is_theirs(&left));
    assert_eq!(person().take(left.clone()), Some(left.clone()), "asking whose it is does not use it up");
    assert_eq!(person().take(left.clone()), None, "the start before this one had it and is gone");
    assert!(person().is_theirs(&left), "used, and theirs all the same");
    assert_eq!(person().take(left.clone()), None);

    // It starts afresh, is left at the same place and ended by the system: this one is good.
    assert!(person().mark(&mut StateSnapshot::new()));
    assert_eq!(person().take(left.clone()), Some(left.clone()));

    // Another state is another matter, and a full disk takes nobody's screens away.
    let mut other = left.clone();
    other.insert("cart", "4");
    disk.0.store(true, Ordering::SeqCst);
    assert_eq!(person().take(other.clone()), Some(other));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The last start was given a state. Whether it was still in front when it ended is told once, and to nobody else.
#[test]
fn a_start_that_came_back_and_did_not_leave_is_told_once() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = std::env::temp_dir().join(format!("scion-person-stayed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let person = || Person::on(Arc::new(Files), dir.join("scion-person"));
    let mut left = StateSnapshot::new();
    left.insert("cart", "3");
    assert!(person().mark(&mut left));
    assert!(!person().last_start_did_not_leave(), "nothing was given back yet");

    assert!(person().take(left.clone()).is_some());
    assert!(person().last_start_did_not_leave());
    assert!(!person().last_start_did_not_leave(), "once");
    assert_eq!(person().take(left.clone()), None, "and what it ended over is still not used again");

    // It was closed: the app is not in front then, and may never be asked for a state.
    assert!(person().mark(&mut StateSnapshot::new()));
    assert!(person().take(left.clone()).is_some());
    person().left_the_front();
    assert!(!person().last_start_did_not_leave(), "a close on purpose was told as an end");
    assert_eq!(person().take(left.clone()), None, "the protection went with it");

    // The next person is not told how the app of the last one ended.
    assert!(person().mark(&mut StateSnapshot::new()));
    assert!(person().take(left.clone()).is_some());
    person().install();
    let _rt = Runtime::new();
    let _ = signed_out();
    assert!(!person().last_start_did_not_leave());
    let _ = std::fs::remove_dir_all(&dir);
}
