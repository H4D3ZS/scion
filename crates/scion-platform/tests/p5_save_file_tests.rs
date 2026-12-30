//! One saved document, over a disk that cuts files short, fills up and refuses.

use std::fs;
use std::path::{Path, PathBuf};

use scion_platform::storage::{Loaded, SaveFile, StorageFault, kv_at};

/// An empty directory for one test. It goes when the test ends, also when it fails.
struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("scion-p5-save-file-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}

fn open(dir: &Path) -> SaveFile {
    SaveFile::new(dir, "doc", "doc.version", 3)
}

fn save_path(dir: &Path) -> PathBuf {
    dir.join("scion-kv.json")
}

/// What is in the copies, oldest first.
fn copies(dir: &Path) -> Vec<String> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).collect();
    found.retain(|path| path.extension().is_some_and(|e| e == "corrupt"));
    found.sort();
    found.iter().map(|path| fs::read_to_string(path).unwrap()).collect()
}

/// A launch that finds `contents` where the save should be, and starts over.
fn launch_over(dir: &Path, contents: &str) {
    fs::write(save_path(dir), contents).unwrap();
    let file = open(dir);
    assert!(matches!(file.load::<Vec<u32>>(), Loaded::Unusable(StorageFault::SetAside { .. })));
    file.save(&vec![0u32]).unwrap();
}

#[test]
fn missing_found_and_unusable_are_three_answers() {
    let dir = dir("three");
    assert_eq!(open(&dir).load::<Vec<u32>>(), Loaded::Missing);
    open(&dir).save(&vec![1u32, 2]).unwrap();
    assert_eq!(open(&dir).load::<Vec<u32>>(), Loaded::Found(vec![1, 2]));

    // Somebody else's keys in the same file outlive a document of ours that could not be read.
    kv_at(&*dir).set("other", &7u32).unwrap();
    let file = open(&dir);
    assert!(matches!(file.load::<String>(), Loaded::Unusable(StorageFault::SetAside { .. })));
    file.save(&"new").unwrap();
    assert_eq!(kv_at(&*dir).get::<u32>("other").unwrap(), Some(7));
    assert_eq!(open(&dir).load::<String>(), Loaded::Found("new".into()));
}

#[test]
fn a_save_that_stays_unreadable_is_copied_once() {
    // Nothing is saved in between, as on a full disk: each launch finds the same file.
    let dir = dir("once");
    fs::write(save_path(&dir), "{ cut sho").unwrap();
    for _ in 0..5 {
        assert!(matches!(open(&dir).load::<Vec<u32>>(), Loaded::Unusable(StorageFault::SetAside { .. })));
    }
    assert_eq!(copies(&dir), ["{ cut sho"]);
}

#[test]
fn the_first_copy_outlives_the_ones_in_the_middle() {
    let dir = dir("bounded");
    for contents in ["{ years of it", "{ b", "{ c", "{ d", "{ e"] {
        launch_over(&dir, contents);
    }
    assert_eq!(copies(&dir), ["{ years of it", "{ d", "{ e"]);
}

#[test]
fn erasing_deletes_the_copies_and_nothing_else() {
    let dir = dir("erase");
    launch_over(&dir, "{ a");
    launch_over(&dir, "{ b");
    let theirs = ["notes.corrupt", "scion-kv.json.corrupt", "scion-kv.json.old.corrupt"];
    for name in theirs {
        fs::write(dir.join(name), "not a copy of ours").unwrap();
    }
    open(&dir).erase_copies().unwrap();
    assert_eq!(copies(&dir).len(), theirs.len());
    assert_eq!(open(&dir).load::<Vec<u32>>(), Loaded::Found(vec![0]));
    open(&dir).erase_copies().unwrap();
}

#[cfg(unix)]
#[test]
fn a_copy_that_cannot_be_deleted_is_told() {
    use std::os::unix::fs::PermissionsExt;
    let allow = |dir: &Path, mode| fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
    let dir = dir("still-there");
    launch_over(&dir, "{ a");
    allow(&dir, 0o555);
    let told = open(&dir).erase_copies();
    allow(&dir, 0o755);
    assert!(matches!(told, Err(StorageFault::NotErased { .. })), "{told:?}");
    assert_eq!(copies(&dir), ["{ a"]);
}
