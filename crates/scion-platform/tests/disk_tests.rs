//! The hosts agree: what `SaveFile` and `KvStore` do over the files of a phone they do over the storage of a
//! browser. The browser is a stand-in here, and `host_storage.json` says how it answers; the same table is run
//! against the shell's `storage.js` (`scion-web/tests/storage_contract.mjs`).

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use scion_platform::storage::disk::{
    Disk, Files, HOST_DISABLED, HOST_ELSEWHERE, HOST_FULL, HOST_MALFORMED, HOST_NOT_FOUND, HostDisk, HostOp,
};
use scion_platform::storage::{KvStore, Loaded, SaveFile, StorageError, StorageFault};
use serde_json::Value;

#[derive(Default)]
struct Page {
    items: BTreeMap<String, Vec<u8>>,
    full: bool,
    elsewhere: bool,
}

impl Page {
    fn answer(&mut self, op: u32, name: &str, buffer: &mut [u8]) -> i32 {
        let mut fill = |bytes: &[u8]| {
            if let Some(start) = buffer.get_mut(..bytes.len()) {
                start.copy_from_slice(bytes);
            }
            i32::try_from(bytes.len()).unwrap()
        };
        match op {
            1 => self.items.get(name).map_or(HOST_NOT_FOUND, |bytes| fill(bytes)),
            4 => {
                let below = self.items.keys().filter_map(|key| key.strip_prefix(name)?.strip_prefix('/'));
                fill(below.filter(|name| !name.contains('/')).collect::<Vec<_>>().join("\n").as_bytes())
            }
            2 | 3 if self.elsewhere => HOST_ELSEWHERE,
            2 if self.full => HOST_FULL,
            2 => {
                self.items.insert(name.to_owned(), buffer.to_vec());
                0
            }
            3 => {
                self.items.remove(name);
                0
            }
            _ => HOST_MALFORMED,
        }
    }
}

fn browser() -> (Arc<Mutex<Page>>, Arc<dyn Disk>) {
    let page = Arc::new(Mutex::new(Page::default()));
    let host = Arc::clone(&page);
    let disk = HostDisk::new(move |op: HostOp, name: &str, buffer: &mut [u8]| {
        host.lock().unwrap().answer(op as u32, name, buffer)
    });
    (page, Arc::new(disk))
}

/// Runs `test` on every kind of disk, in an empty directory.
fn everywhere(name: &str, test: impl Fn(&Arc<dyn Disk>, &Path)) {
    let dir = std::env::temp_dir().join(format!("scion-a9-disk-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let files: Arc<dyn Disk> = Arc::new(Files);
    test(&files, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    test(&browser().1, Path::new("data"));
}

fn open(disk: &Arc<dyn Disk>, dir: &Path) -> SaveFile {
    SaveFile::on(Arc::clone(disk), dir, "doc", "doc.version", 3)
}

fn copies(disk: &Arc<dyn Disk>, dir: &Path) -> Vec<Vec<u8>> {
    let mut names = disk.list(dir).unwrap();
    names.retain(|name| name.ends_with(".corrupt"));
    names.sort();
    names.iter().map(|name| disk.read(&dir.join(name)).unwrap()).collect()
}

#[test]
fn the_stand_in_answers_as_the_table_says() {
    let table: Value = serde_json::from_str(include_str!("host_storage.json")).unwrap();
    let mut page = Page::default();
    for step in table["steps"].as_array().unwrap() {
        let what = step[0].as_str().unwrap();
        let Some(op) = step[1].as_u64() else {
            (page.full, page.elsewhere) = (step[1] == "fill", step[1] == "other");
            continue;
        };
        let bytes = |value: &Value| value.as_array().unwrap().iter().map(|b| b.as_u64().unwrap() as u8).collect();
        let mut buffer: Vec<u8> = match step[3].as_u64() {
            Some(size) => vec![0; size as usize],
            None => bytes(&step[3]),
        };
        let answer = page.answer(op as u32, step[2].as_str().unwrap(), &mut buffer);
        assert_eq!(i64::from(answer), step[4].as_i64().unwrap(), "{what}");
        let back: Vec<u8> = match &step[5] {
            Value::Null => continue,
            Value::String(text) => text.clone().into_bytes(),
            list => bytes(list),
        };
        assert_eq!(&buffer[..back.len()], back, "{what}");
        assert!(buffer[back.len()..].iter().all(|b| *b == 0), "{what}: more was filled in");
    }
}

#[test]
fn a_disk_does_what_it_says_on_every_host() {
    everywhere("calls", |disk, dir| {
        let (a, b) = (dir.join("a"), dir.join("b"));
        assert_eq!(disk.read(&a).unwrap_err().kind(), ErrorKind::NotFound);
        // Larger than the first guess for the buffer.
        let long: Vec<u8> = (0..100_000u32).map(|i| i as u8).collect();
        disk.replace(&a, &long).unwrap();
        assert_eq!(disk.read(&a).unwrap(), long);
        assert_eq!(disk.create(&a, b"x").unwrap_err().kind(), ErrorKind::AlreadyExists);
        disk.create(&b, b"new").unwrap();
        disk.rename(&b, &a).unwrap();
        assert_eq!((disk.read(&a).unwrap(), disk.list(dir).unwrap()), (b"new".to_vec(), vec!["a".to_owned()]));
        disk.remove(&a).unwrap();
        assert!(disk.list(dir).unwrap().is_empty());
    });
}

#[test]
fn missing_found_and_damaged_are_told_apart_on_every_host() {
    everywhere("save", |disk, dir| {
        assert_eq!(open(disk, dir).load::<Vec<u32>>(), Loaded::Missing);
        open(disk, dir).save(&vec![1u32, 2]).unwrap();
        assert_eq!(open(disk, dir).load::<Vec<u32>>(), Loaded::Found(vec![1, 2]));

        // Not even text.
        let damaged = [b'{', 0xff, 0, 0x80];
        disk.replace(&dir.join("scion-kv.json"), &damaged).unwrap();
        let file = open(disk, dir);
        let Loaded::Unusable(StorageFault::SetAside { kept_at, .. }) = file.load::<Vec<u32>>() else {
            panic!("it was not set aside");
        };
        assert_eq!(disk.read(&kept_at).unwrap(), damaged, "the copy is not the original");
        file.save(&vec![3u32]).unwrap();
        assert_eq!(open(disk, dir).load::<Vec<u32>>(), Loaded::Found(vec![3]));

        for text in ["{ b", "{ c", "{ d", "{ e"] {
            disk.replace(&dir.join("scion-kv.json"), text.as_bytes()).unwrap();
            let file = open(disk, dir);
            assert!(matches!(file.load::<Vec<u32>>(), Loaded::Unusable(StorageFault::SetAside { .. })));
            file.save(&vec![0u32]).unwrap();
        }
        assert_eq!(copies(disk, dir), [damaged.to_vec(), b"{ d".to_vec(), b"{ e".to_vec()]);
        open(disk, dir).erase_copies().unwrap();
        assert!(copies(disk, dir).is_empty());
        assert_eq!(disk.list(dir).unwrap(), ["scion-kv.json"], "something was left lying about");
    });
}

#[test]
fn a_full_browser_keeps_the_last_good_save_and_says_so() {
    let (page, disk) = browser();
    let dir = PathBuf::from("data");
    let file = open(&disk, &dir);
    file.save(&vec![1u32]).unwrap();
    page.lock().unwrap().full = true;
    let told = file.save(&vec![2u32]);
    assert!(matches!(&told, Err(StorageFault::NotSaved { reason }) if reason.contains("no room")), "{told:?}");
    assert_eq!(open(&disk, &dir).load::<Vec<u32>>(), Loaded::Found(vec![1]));

    // Damaged, and no room for the copy: nothing may be written over it.
    page.lock().unwrap().items.insert("data/scion-kv.json".into(), b"{ cut".to_vec());
    let file = open(&disk, &dir);
    assert!(matches!(file.load::<Vec<u32>>(), Loaded::Unusable(StorageFault::Locked { .. })));
    page.lock().unwrap().full = false;
    assert!(matches!(file.save(&vec![3u32]), Err(StorageFault::Locked { .. })));
    assert_eq!(page.lock().unwrap().items["data/scion-kv.json"], b"{ cut");
}

#[test]
fn a_tab_that_fell_behind_does_not_undo_the_other() {
    let (page, disk) = browser();
    let file = open(&disk, Path::new("data"));
    file.save(&vec![1u32]).unwrap();
    page.lock().unwrap().elsewhere = true;
    let told = file.save(&vec![2u32]);
    assert!(matches!(&told, Err(StorageFault::NotSaved { reason }) if reason.contains("another tab")), "{told:?}");
}

#[test]
fn a_host_that_keeps_nothing_is_not_a_first_launch() {
    let disk: Arc<dyn Disk> = Arc::new(HostDisk::new(|_, _, _| HOST_DISABLED));
    let file = open(&disk, Path::new("data"));
    assert!(matches!(file.load::<Vec<u32>>(), Loaded::Unusable(StorageFault::Locked { .. })));
    let read = KvStore::on(disk, "data").get::<u32>("theme");
    assert!(matches!(&read, Err(StorageError::Io(e)) if e.kind() == ErrorKind::Unsupported), "{read:?}");
}
