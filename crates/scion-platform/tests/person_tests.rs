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

#[test]
fn a_state_from_before_a_sign_out_is_nobodys() {
    let dir = std::env::temp_dir().join(format!("scion-person-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let disk = Arc::new(Full::default());
    let person = Person::on(Arc::clone(&disk) as Arc<dyn Disk>, dir.join("scion-person"));
    person.install();

    let _rt = Runtime::new();
    let mut ada = StateSnapshot::new();
    assert!(person.mark(&mut ada));
    assert!(person.left(&ada), "nobody has signed out yet");

    assert!(signed_out().left.is_empty());
    assert!(!person.left(&ada), "the system gives Ada's screens to the next one");
    let mut ben = StateSnapshot::new();
    assert!(person.mark(&mut ben) && person.left(&ben));

    // The mark cannot be written: the sign-out says so, and is no plain success.
    disk.0.store(true, Ordering::SeqCst);
    let left = signed_out().left;
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].what, "the screens the system keeps");

    // A mark that is there and cannot be read could be anybody's.
    std::fs::write(dir.join("scion-person"), [0xFF, 0xFE]).unwrap();
    assert!(!person.left(&ben) && !person.mark(&mut StateSnapshot::new()));
    let _ = std::fs::remove_dir_all(&dir);
}
