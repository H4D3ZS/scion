//! What happens to someone's ledger when the disk does not cooperate: a save that cannot be read, a
//! save from another version, an interrupted write, and a write that fails.
//!
//! Every test drives the store the application uses, over a directory of its own.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::fs;
use std::path::{Path, PathBuf};

use common::Scratch;
use scion_finance::data::Day;
use scion_finance::routes::Route;
use scion_finance::store::Store;
use scion::storage::StorageFault;
use scion_finance::{build_screen, set_today};
use scion_ui::prelude::Route as RouteTrait;
use scion_ui::prelude::*;

const TODAY: Day = Day::new(2026, 12, 12);

/// An empty directory for one test.
fn dir(name: &str) -> Scratch {
    Scratch::new(&format!("persistence-{name}"))
}

/// The file `scion::storage` keeps everything in.
fn save_file(dir: &Path) -> PathBuf {
    dir.join("scion-kv.json")
}

/// A cold start over `dir`: a new runtime, and whatever the disk holds.
fn launch(dir: &Path) -> (Runtime, Store) {
    let mut rt = Runtime::new();
    let store = rt.build(|cx| Store::at(cx, TODAY, dir));
    (rt, store)
}

/// Rewrites the save by hand, and hands back exactly what was left on the disk.
fn damage(dir: &Path, edit: impl FnOnce(String) -> String) -> Vec<u8> {
    let before = fs::read_to_string(save_file(dir)).unwrap();
    let after = edit(before.clone());
    assert_ne!(before, after, "the test damaged nothing");
    fs::write(save_file(dir), &after).unwrap();
    after.into_bytes()
}

/// Drops `"key":[..],` from the save, as a version that did not have the field would have left it.
fn without_list(json: &str, key: &str) -> String {
    let start = json.find(&format!("\"{key}\":[")).expect("the field");
    let mut depth = 0;
    let end = json[start..].find(|c| {
        depth += i32::from(c == '[') - i32::from(c == ']');
        c == ']' && depth == 0
    });
    let rest = &json[start + end.expect("its end") + 1..];
    format!("{}{}", &json[..start], rest.strip_prefix(',').expect("another field after it"))
}

/// Sets the permission bits of a file or a directory.
#[cfg(unix)]
fn allow(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// Whether any file in `dir` still holds exactly `bytes`.
fn is_kept(dir: &Path, bytes: &[u8]) -> bool {
    fs::read_dir(dir).unwrap().flatten().any(|f| fs::read(f.path()).is_ok_and(|held| held == bytes))
}

/// A ledger with something in it that no generator would write.
fn a_used_ledger(dir: &Path) {
    let (_rt, store) = launch(dir);
    store.update(|l| {
        l.profile.name = "Real Person".into();
        l.accounts[0].name = "Real Account".into();
    });
}

fn has_account(store: Store, name: &str) -> bool {
    store.with(|l| l.accounts.iter().any(|a| a.name == name))
}

#[test]
fn a_ledger_with_a_value_it_cannot_read_is_kept_and_not_overwritten() {
    let dir = dir("value");
    a_used_ledger(&dir);
    let damaged = damage(&dir, |s| s.replacen("\"balance\":", "\"balance\":\"?\",\"was\":", 1));

    let (_rt, store) = launch(&dir);
    store.update(|l| l.profile.name = "Next".into());
    assert!(is_kept(&dir, &damaged), "the only copy of the owner's ledger was overwritten");
}

#[test]
fn a_ledger_that_cannot_be_read_is_not_answered_with_an_invented_one() {
    let dir = dir("invented");
    a_used_ledger(&dir);
    damage(&dir, |s| s[..s.len() / 2].to_string());

    let (_rt, store) = launch(&dir);
    let invented = store.with(|l| l.transactions.len());
    assert_eq!(invented, 0, "somebody else's transactions are shown as the owner's");
}

#[test]
fn a_ledger_cut_short_is_kept_and_the_app_can_save_again() {
    let dir = dir("short");
    a_used_ledger(&dir);
    let damaged = damage(&dir, |s| s[..s.len() / 2].to_string());

    let (_rt, store) = launch(&dir);
    store.update(|l| l.profile.name = "After".into());
    assert!(is_kept(&dir, &damaged), "the damaged original is gone");
    let (_rt, again) = launch(&dir);
    assert_eq!(again.with(|l| l.profile.name.clone()), "After", "nothing was ever saved again");
}

#[test]
fn a_ledger_from_before_a_field_existed_keeps_everything_else() {
    let dir = dir("field");
    a_used_ledger(&dir);
    damage(&dir, |s| without_list(&s, "recent_searches"));

    let (_rt, store) = launch(&dir);
    assert!(has_account(store, "Real Account"), "one missing field erased the ledger");
    assert!(store.with(|l| l.recent_searches.is_empty()), "the new field was filled with invented data");
}

#[test]
fn a_ledger_whose_version_was_never_written_is_still_the_owners() {
    // The document and its version are two writes, and the process can die between them.
    let dir = dir("unversioned");
    a_used_ledger(&dir);
    damage(&dir, |s| s.replace("\"finance.version\"", "\"unrelated\""));

    let (_rt, store) = launch(&dir);
    assert!(has_account(store, "Real Account"), "an interrupted save was taken for a first launch");
}

#[test]
fn a_ledger_from_another_version_is_kept() {
    let dir = dir("newer");
    a_used_ledger(&dir);
    let newer = damage(&dir, |s| s.replace("\"finance.version\":1", "\"finance.version\":2"));

    let (_rt, store) = launch(&dir);
    store.update(|l| l.profile.name = "Next".into());
    assert!(is_kept(&dir, &newer), "a newer version's ledger was overwritten");
}

#[test]
fn a_write_that_died_half_way_leaves_the_last_good_save() {
    let dir = dir("interrupted");
    a_used_ledger(&dir);
    let good = fs::read(save_file(&dir)).unwrap();
    // A write goes to a sibling first, so this is what a process killed inside one leaves behind.
    fs::write(dir.join("scion-kv.json.part"), &good[..good.len() / 3]).unwrap();

    let (_rt, store) = launch(&dir);
    assert!(has_account(store, "Real Account"), "the last good save was lost");
}

#[cfg(unix)]
#[test]
fn a_change_that_could_not_be_written_is_told_and_then_retried() {
    let dir = dir("unwritable");
    a_used_ledger(&dir);
    let good = fs::read(save_file(&dir)).unwrap();
    let (_rt, store) = launch(&dir);
    let quiet = store.unread_alerts();

    allow(&dir, 0o555);
    store.update(|l| l.profile.name = "Unsaved".into());
    let told = store.unread_alerts();
    let on_disk = fs::read(save_file(&dir)).unwrap();
    allow(&dir, 0o755);
    assert_eq!(on_disk, good, "a failed write damaged the save");
    assert_eq!(told, quiet + 1, "the change was not written and the app said nothing");

    // The change is still in memory, so the next save that works carries it and the warning goes.
    store.save();
    assert_eq!(store.unread_alerts(), quiet, "the warning outlived the problem");
    let (_rt, again) = launch(&dir);
    assert_eq!(again.with(|l| l.profile.name.clone()), "Unsaved");
}

#[cfg(unix)]
#[test]
fn a_save_that_cannot_be_opened_is_left_alone() {
    let dir = dir("locked");
    a_used_ledger(&dir);
    let good = fs::read(save_file(&dir)).unwrap();
    // What a device does to an application's files before it is first unlocked.
    allow(&save_file(&dir), 0o000);

    let (_rt, store) = launch(&dir);
    store.update(|l| l.profile.name = "Lost".into());
    let fault = store.storage_fault();
    let told = store.unread_alerts();
    allow(&save_file(&dir), 0o600);
    assert!(matches!(fault, Some(StorageFault::Locked { .. })), "{fault:?}");
    assert_eq!(told, 1, "nothing said that changes are not being saved");
    store.save();
    assert_eq!(fs::read(save_file(&dir)).unwrap(), good, "a save nobody had read was written over");

    let (_rt, again) = launch(&dir);
    assert_eq!(again.storage_fault(), None);
    assert!(has_account(again, "Real Account"), "opening it again did not find it");
}

#[cfg(unix)]
#[test]
fn a_damaged_save_that_cannot_be_copied_is_not_written_over() {
    let dir = dir("no-copy");
    a_used_ledger(&dir);
    // Damaged inside our document, which is the damage `scion::storage` would happily replace.
    let damaged = damage(&dir, |s| without_list(&s, "accounts"));
    allow(&dir, 0o555);
    let (_rt, store) = launch(&dir);
    let fault = store.storage_fault();
    allow(&dir, 0o755);
    assert!(matches!(fault, Some(StorageFault::Locked { .. })), "{fault:?}");

    store.update(|l| l.profile.name = "Lost".into());
    assert_eq!(fs::read(save_file(&dir)).unwrap(), damaged, "the only copy was written over");

    let (_rt, again) = launch(&dir);
    assert!(matches!(again.storage_fault(), Some(StorageFault::SetAside { .. })), "the next launch recovers");
    assert!(is_kept(&dir, &damaged));
}

#[test]
fn what_was_set_aside_is_named_and_still_told_after_a_restart() {
    let dir = dir("told");
    a_used_ledger(&dir);
    let damaged = damage(&dir, |s| s[..s.len() - 9].to_string());

    let (_rt, store) = launch(&dir);
    let Some(StorageFault::SetAside { kept_at, .. }) = store.storage_fault() else {
        panic!("{:?}", store.storage_fault());
    };
    assert_eq!(fs::read(&kept_at).unwrap(), damaged, "the copy is not the original");
    let name = kept_at.file_name().unwrap().to_str().unwrap().to_string();
    assert!(name.starts_with("scion-kv.json.") && name.ends_with(".corrupt"), "{name}");
    assert!(store.alerts()[0].body.contains(&name), "the alert does not say where it is");

    let (_rt, again) = launch(&dir);
    assert_eq!(again.storage_fault(), None, "the new save is sound");
    assert_eq!(again.unread_alerts(), 1, "closing the app lost the only word of it");
    let copies = fs::read_dir(&dir).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "corrupt"));
    assert_eq!(copies.count(), 1, "a sound save was set aside");
}

#[test]
fn a_recovery_that_cannot_be_written_leaves_the_original_in_its_place() {
    let dir = dir("recovery");
    a_used_ledger(&dir);
    let damaged = damage(&dir, |s| s[..s.len() / 2].to_string());
    // In the way of the replacement being prepared.
    let in_the_way = dir.join("scion-kv.json.fresh");
    fs::write(&in_the_way, "").unwrap();

    let (_rt, store) = launch(&dir);
    assert!(matches!(store.storage_fault(), Some(StorageFault::NotSaved { .. })), "{:?}", store.storage_fault());
    assert_eq!(fs::read(save_file(&dir)).unwrap(), damaged, "gone, so the next launch would look like the first");

    fs::remove_file(&in_the_way).unwrap();
    store.update(|l| l.profile.name = "After".into());
    assert_eq!(store.storage_fault(), None);
    let (_rt, again) = launch(&dir);
    assert_eq!(again.with(|l| l.profile.name.clone()), "After");
}

/// A folder in which nothing can be made while this lives, so every write fails.
struct Jammed(PathBuf);

impl Jammed {
    fn new(dir: &Path) -> Self {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o555)).unwrap();
        Self(dir.to_owned())
    }
}

impl Drop for Jammed {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}

#[test]
fn a_write_that_fails_half_way_leaves_the_last_good_save() {
    let dir = dir("half");
    a_used_ledger(&dir);
    let good = fs::read(save_file(&dir)).unwrap();
    let (_rt, store) = launch(&dir);
    let jammed = Jammed::new(&dir);
    store.update(|l| l.profile.name = "Kept In Memory".into());
    assert!(matches!(store.storage_fault(), Some(StorageFault::NotSaved { .. })));
    assert_eq!(fs::read(save_file(&dir)).unwrap(), good);

    drop(jammed);
    store.update(|l| l.recent_searches.clear());
    let (_rt, again) = launch(&dir);
    assert_eq!(again.with(|l| l.profile.name.clone()), "Kept In Memory", "the change that failed was dropped");
}

/// The copies in `dir` of saves that could not be read.
fn copies(dir: &Path) -> usize {
    let is_copy = |f: &fs::DirEntry| f.path().extension().is_some_and(|e| e == "corrupt");
    fs::read_dir(dir).unwrap().flatten().filter(is_copy).count()
}

#[test]
fn starting_over_leaves_nothing_to_recover() {
    // Both dialogs say so, and a copy of an old ledger can have the old passcode in it.
    for erase in [Store::reset, Store::erase] {
        let dir = dir("start-over");
        a_used_ledger(&dir);
        damage(&dir, |s| s[..s.len() / 2].to_string());
        let (_rt, store) = launch(&dir);
        assert_eq!(copies(&dir), 1);
        erase(store);
        assert_eq!((copies(&dir), store.storage_fault()), (0, None));
        assert!(!fs::read_to_string(save_file(&dir)).unwrap().contains("Real Account"));
    }
}

#[cfg(unix)]
#[test]
fn starting_over_that_cannot_be_saved_deletes_nothing() {
    let dir = dir("start-over-unwritable");
    a_used_ledger(&dir);
    damage(&dir, |s| s[..s.len() / 2].to_string());
    let (_rt, store) = launch(&dir);
    allow(&dir, 0o555);
    store.erase();
    let fault = store.storage_fault();
    allow(&dir, 0o755);
    assert!(matches!(fault, Some(StorageFault::NotSaved { .. })), "{fault:?}");
    assert_eq!(copies(&dir), 1, "the copy is all there is until the new ledger is written");
}

#[test]
fn a_first_launch_is_the_only_one_that_opens_on_generated_data() {
    let dir = dir("first");
    let (_rt, store) = launch(&dir);
    assert!(store.with(|l| l.transactions.len() > 200), "a first launch shows a full application");
    assert_eq!(store.storage_fault(), None);
    assert!(save_file(&dir).exists(), "and writes it down");
}

/// The screens the application declares for its content. What each shows without any is for this test.
fn every_screen() -> Vec<Route> {
    let shows_content = |fixture: &RouteFixture<Route>| fixture.screen_state() == ScreenState::Content;
    <Route as RouteTrait>::every_route().into_iter().filter(shows_content).map(|fixture| fixture.route).collect()
}

#[test]
fn every_screen_opens_on_an_empty_document() {
    let dir = dir("screens");
    a_used_ledger(&dir);
    damage(&dir, |s| s[..s.len() / 2].to_string());
    set_today(TODAY);
    let mut problems = Vec::new();
    for route in every_screen() {
        for dark in [false, true] {
            let vp = common::viewport(375.0, dark);
            let h = common::Harness::mount(vp, scion_finance::ui::theme_for(dark).surface, |rt| {
                rt.build(|cx| {
                    let store = Store::at(cx, TODAY, &*dir);
                    build_screen(cx, store, &route);
                });
            });
            problems.extend(h.audit(&format!("{} {dark}", route.title())));
            if route == Route::Notifications {
                let said = h.texts();
                assert!(said.iter().any(|t| t.contains("could not be read")), "the alert is not on the screen: {said:?}");
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
