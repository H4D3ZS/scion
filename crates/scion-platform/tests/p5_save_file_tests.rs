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

/// The document of version 3 is a list of hundredths; 2 had units, and 1 had a single number.
fn step(from: u32, saved: serde_json::Value) -> Option<serde_json::Value> {
    match from {
        1 => Some(serde_json::json!([saved])),
        2 => saved.as_array()?.iter().map(|n| Some(n.as_u64()? * 100)).collect::<Option<Vec<_>>>().map(Into::into),
        _ => None,
    }
}

fn of_version(dir: &Path, version: u32, document: &serde_json::Value) {
    fs::write(save_path(dir), serde_json::json!({ "doc": document, "doc.version": version }).to_string()).unwrap();
}

#[test]
fn a_document_of_each_earlier_version_becomes_one_of_this() {
    let dir = dir("upgrade");
    for (version, document) in [(1, serde_json::json!(5)), (2, serde_json::json!([5])), (3, serde_json::json!([500]))] {
        of_version(&dir, version, &document);
        let file = open(&dir).upgrade(step);
        assert_eq!(file.load(), Loaded::Found(vec![500u32]), "from version {version}");
        // Not saved yet: a process that ends here finds the same again.
        assert_eq!(open(&dir).upgrade(step).load(), Loaded::Found(vec![500u32]), "from version {version}, twice");
        file.save(&vec![500u32, 1]).unwrap();
        assert_eq!(open(&dir).upgrade(step).load(), Loaded::Found(vec![500u32, 1]));
    }
    assert!(copies(&dir).is_empty(), "nothing was unreadable");
}

#[test]
fn what_no_step_can_read_and_what_is_from_later_is_set_aside() {
    let dir = dir("no-step");
    for (version, document) in [(0, serde_json::json!([5])), (2, serde_json::json!("five")), (4, serde_json::json!([500]))] {
        of_version(&dir, version, &document);
        let loaded = open(&dir).upgrade(step).load::<Vec<u32>>();
        assert!(matches!(loaded, Loaded::Unusable(StorageFault::SetAside { .. })), "version {version}: {loaded:?}");
    }
    assert_eq!(copies(&dir).len(), 3);
}

/// A disk on which the process ends after its first write.
#[derive(Default)]
struct OneWrite(std::sync::atomic::AtomicU32);

impl scion_platform::storage::disk::Disk for OneWrite {
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        fs::read(path)
    }
    fn replace(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        if self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) > 0 {
            return Err(std::io::Error::other("the process has ended"));
        }
        fs::write(path, bytes)
    }
    fn create(&self, _: &Path, _: &[u8]) -> std::io::Result<()> {
        unreachable!("nothing is unreadable")
    }
    fn rename(&self, _: &Path, _: &Path) -> std::io::Result<()> {
        unreachable!("nothing is unreadable")
    }
    fn remove(&self, _: &Path) -> std::io::Result<()> {
        unreachable!("nothing is unreadable")
    }
    fn list(&self, _: &Path) -> std::io::Result<Vec<String>> {
        unreachable!("nothing is unreadable")
    }
}

/// The document and its number were two writes. Ended between them, the next start took hundredths for units.
#[test]
fn a_save_that_dies_after_its_first_write_is_not_upgraded_twice() {
    let dir = dir("two-writes");
    of_version(&dir, 2, &serde_json::json!([5]));
    let file = SaveFile::on(std::sync::Arc::new(OneWrite::default()), &*dir, "doc", "doc.version", 3).upgrade(step);
    let Loaded::Found(document) = file.load::<Vec<u32>>() else { panic!("not read") };
    let _ = file.save(&document);
    assert_eq!(open(&dir).upgrade(step).load(), Loaded::Found(vec![500u32]));
}

/// Two windows, or the app and its extension. Both saves said that they worked, and the first was gone.
#[test]
fn a_handle_that_has_not_seen_the_last_save_may_not_save() {
    let dir = dir("elsewhere");
    let (first, second) = (open(&dir), open(&dir));
    first.save(&vec![0u32]).unwrap();
    assert_eq!((first.load(), second.load()), (Loaded::Found(vec![0u32]), Loaded::Found(vec![0u32])));
    first.save(&vec![0u32, 1]).unwrap();
    assert_eq!(second.save(&vec![0u32, 2]), Err(StorageFault::ChangedElsewhere));
    assert_eq!(open(&dir).load(), Loaded::Found(vec![0u32, 1]), "the first save is there");
    // It reads again and goes on from there. A setting beside the document is nobody's conflict.
    assert_eq!(second.load(), Loaded::Found(vec![0u32, 1]));
    kv_at(&*dir).set("other", &1u32).unwrap();
    second.save(&vec![0u32, 1, 2]).unwrap();
    second.save(&vec![0u32, 1, 2, 3]).unwrap();
    assert_eq!(first.save(&vec![9u32]), Err(StorageFault::ChangedElsewhere));

    // Nobody had saved anything when both began.
    let dir = self::dir("elsewhere-new");
    let (first, second) = (open(&dir), open(&dir));
    assert_eq!((first.load::<Vec<u32>>(), second.load::<Vec<u32>>()), (Loaded::Missing, Loaded::Missing));
    first.save(&vec![1u32]).unwrap();
    assert_eq!(second.save(&vec![2u32]), Err(StorageFault::ChangedElsewhere));
}

/// A place on the map has more digits than most. Read back one bit off, the document would be another one than was
/// saved: refused here, and drifting a little with each start.
#[test]
fn a_number_is_read_back_as_it_was_written() {
    let dir = dir("places");
    let mut seed = 7_u64;
    let places: Vec<f64> = (0..5_000)
        .map(|_| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 11) as f64 / (1_u64 << 53) as f64 * 360.0 - 180.0
        })
        .collect();
    let file = open(&dir);
    file.save(&places).unwrap();
    // A setting beside it writes the whole file again, twice.
    kv_at(&*dir).set("other", &0.1_f32).unwrap();
    kv_at(&*dir).set("other", &0.2_f32).unwrap();
    file.save(&places).unwrap();
    assert_eq!(open(&dir).load(), Loaded::Found(places));
}

/// A task writes settings while a screen saves its document. Both are in one file, and `Ok` means that it is there.
#[test]
fn two_threads_that_write_one_file_lose_nothing() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = dir("threads");
    let file = open(&dir);
    assert_eq!(file.load::<Vec<u32>>(), Loaded::Missing);
    let is_over = Arc::new(AtomicBool::new(false));
    let writers: Vec<_> = ["one", "two"]
        .map(|key| {
            let (dir, is_over) = (dir.to_path_buf(), Arc::clone(&is_over));
            std::thread::spawn(move || {
                let mut last = 0_u32;
                while !is_over.load(Ordering::SeqCst) {
                    last += 1;
                    kv_at(&*dir).set(key, &last).unwrap();
                }
                (key, last)
            })
        })
        .into();
    for n in 0..100_u32 {
        file.save(&vec![n]).unwrap();
        assert_eq!(open(&dir).load(), Loaded::Found(vec![n]), "save {n} said that it is there");
    }
    is_over.store(true, Ordering::SeqCst);
    for writer in writers {
        let (key, last) = writer.join().unwrap();
        assert!(last > 0);
        assert_eq!(kv_at(&*dir).get::<u32>(key).unwrap(), Some(last), "the last setting {key} is there as well");
    }
    let left: Vec<_> = std::fs::read_dir(&*dir).unwrap().map(|file| file.unwrap().file_name()).collect();
    assert_eq!(left.len(), 1, "{left:?}");
}

/// Somebody saves without having looked. What is there may be years of work.
#[test]
fn a_document_that_nobody_has_read_is_not_written_over() {
    let dir = dir("unread");
    open(&dir).save(&vec![1u32]).unwrap();
    let blind = open(&dir);
    assert_eq!(blind.save(&vec![2u32]), Err(StorageFault::ChangedElsewhere));
    assert_eq!(blind.load(), Loaded::Found(vec![1u32]));
    blind.save(&vec![2u32]).unwrap();
}
