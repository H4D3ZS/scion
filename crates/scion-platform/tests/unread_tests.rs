//! What is there and cannot be read is no "nothing there", and nobody writes over it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use scion_platform::storage::disk::Files;
use scion_platform::storage::{KvStore, Loaded, SaveFile, StorageError, StorageFault, kv_at};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Old {
    name: String,
}

/// The same after an update of the app: one more field, and no default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Trip {
    name: String,
    days: u32,
}

const KEY: &str = "trips.v1";

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scion-unread-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn old(name: &str) -> Vec<Old> {
    vec![Old { name: name.into() }]
}

fn new(name: &str) -> Vec<Trip> {
    vec![Trip { name: name.into(), days: 3 }]
}

/// An app as our recipe was: an error is an empty list, and "Add" saves what is on the screen. In an ordinary update that
/// was the end of the real one.
#[test]
fn a_list_that_an_update_cannot_read_is_put_aside_and_not_written_over() {
    let dir = dir("update");
    let store = kv_at(&dir);
    store.set(KEY, &old("Lisbon")).unwrap();

    let trips: Vec<Trip> = store.get(KEY).ok().flatten().unwrap_or_default();
    assert!(trips.is_empty());
    // Another handle, as `storage::kv()` gives one at each call.
    kv_at(&dir).set(KEY, &new("Rome")).unwrap();
    assert_eq!(kv_at(&dir).get(KEY).unwrap(), Some(new("Rome")));
    assert_eq!(kv_at(&dir).put_aside(KEY).unwrap(), Some(old("Lisbon")), "the real list is gone");

    // What is saved after that is saved over, and the one that was put aside stays.
    store.set(KEY, &new("Oslo")).unwrap();
    assert_eq!(store.put_aside(KEY).unwrap(), Some(old("Lisbon")));

    // At most one: the next that cannot be read takes its place, and nothing piles up.
    assert!(store.get::<u32>(KEY).is_err());
    store.set(KEY, &7_u32).unwrap();
    assert_eq!(store.put_aside(KEY).unwrap(), Some(new("Oslo")));
    let text = std::fs::read_to_string(dir.join("scion-kv.json")).unwrap();
    assert_eq!(text.matches("aside").count(), 1, "{text}");

    // Somebody signs out: what was put aside is theirs as well.
    store.remove(KEY).unwrap();
    assert_eq!(store.put_aside::<Vec<Trip>>(KEY).unwrap(), None);
    assert!(!std::fs::read_to_string(dir.join("scion-kv.json")).unwrap().contains("Oslo"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// An app that reads the old type after the new one has read it, and brings it along itself.
#[test]
fn what_was_read_in_the_end_is_written_over_as_ever() {
    let dir = dir("brought-along");
    let store = kv_at(&dir);
    store.set(KEY, &old("Lisbon")).unwrap();
    assert!(store.get::<Vec<Trip>>(KEY).is_err());
    assert_eq!(store.get(KEY).unwrap(), Some(old("Lisbon")));
    store.set(KEY, &new("Lisbon")).unwrap();
    assert_eq!(store.put_aside::<Vec<Old>>(KEY).unwrap(), None);
    // And one that reads nothing first, such as a setting that is only written.
    kv_at(&dir).set("theme", &1_u32).unwrap();
    kv_at(&dir).set("theme", &2_u32).unwrap();
    assert_eq!(store.put_aside::<u32>("theme").unwrap(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// It cannot be written: then it is not put aside either, and the old one is where it was.
#[cfg(unix)]
#[test]
fn where_it_cannot_be_put_aside_nothing_is_written() {
    use std::os::unix::fs::PermissionsExt;
    let dir = dir("full");
    let store = kv_at(&dir);
    store.set(KEY, &old("Lisbon")).unwrap();
    assert!(store.get::<Vec<Trip>>(KEY).is_err());
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let written = store.set(KEY, &new("Rome"));
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(written.is_err());
    assert_eq!(store.get(KEY).unwrap(), Some(old("Lisbon")));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where the runner has not said yet where the app's folder is. It is the text in `storage/disk.rs`.
const NO_FOLDER_YET: &str = "/dev/null/the folder of the app is not known yet";

/// Android, in a process where the library was loaded some other way.
#[test]
fn until_the_folder_is_known_storage_answers_an_error() {
    for with_folder in [false, true] {
        let folder = dir(if with_folder { "known" } else { "unknown" });
        let mut child = Command::new(std::env::current_exe().unwrap());
        child.args(["--exact", "in_a_process_of_its_own", "--ignored", "--nocapture"]).env_remove("SCION_APP_DATA_DIR");
        if with_folder {
            std::fs::create_dir_all(&folder).unwrap();
            kv_at(&folder).set(KEY, &old("Lisbon")).unwrap();
            child.env("SCION_APP_DATA_DIR", &folder);
        }
        let out = child.output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains("1 passed"), "with a folder: {with_folder}\n{said}{}", String::from_utf8_lossy(&out.stderr));
        let _ = std::fs::remove_dir_all(&folder);
    }
}

#[test]
#[ignore = "until_the_folder_is_known_storage_answers_an_error runs it in a process with and without a folder"]
fn in_a_process_of_its_own() {
    let early = KvStore::on(Arc::new(Files), NO_FOLDER_YET);
    let document = || SaveFile::on(Arc::new(Files), NO_FOLDER_YET, "notes", "notes.version", 1).load::<Vec<Old>>();
    let Some(folder) = std::env::var_os("SCION_APP_DATA_DIR") else {
        assert!(matches!(early.get::<Vec<Old>>(KEY), Err(StorageError::NoFolder)));
        assert!(matches!(early.contains(KEY), Err(StorageError::NoFolder)));
        assert!(matches!(early.remove(KEY), Err(StorageError::NoFolder)));
        assert!(matches!(early.set(KEY, &old("Rome")), Err(StorageError::NoFolder)));
        assert!(matches!(document(), Loaded::Unusable(StorageFault::Locked { .. })), "{:?}", document());
        return;
    };
    // The same store that was made too early, now that the folder is known.
    assert_eq!(early.get(KEY).unwrap(), Some(old("Lisbon")));
    assert!(early.contains(KEY).unwrap());
    assert_eq!(document(), Loaded::Missing);
    early.set("theme", &1_u32).unwrap();
    assert_eq!(kv_at(Path::new(&folder)).get("theme").unwrap(), Some(1_u32));
    // One could not read it, and another writes: they are about the same file.
    assert!(early.get::<Vec<Trip>>(KEY).is_err());
    kv_at(Path::new(&folder)).set(KEY, &new("Rome")).unwrap();
    assert_eq!(early.put_aside(KEY).unwrap(), Some(old("Lisbon")));
}
