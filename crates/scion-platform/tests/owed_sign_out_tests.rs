//! Mia is signed out by a push, in a process with no screen. What her screens named is cleared by the first start that builds the
//! app, and by no later one: Ben may be there by then, and it would be his.
//!
//! Each step is a process of its own, as it is on a phone, and plays the host as `scion-ios` and `scion-android` do.

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use scion_core::{Failure, Runtime, take_rebuild_request};
use scion_platform::storage::disk::{Disk, Files, install_disk};
use scion_platform::storage::{app_data_path, owed};
use scion_platform::{may_hold_former_data, signed_out};

const STEP: &str = "SCION_TEST_STEP";

fn session() -> PathBuf {
    app_data_path("session")
}

fn whose() -> String {
    std::fs::read_to_string(session()).unwrap_or_else(|_| "nobody's".to_owned())
}

/// A disk that does not do some of what it is asked.
struct Refuses(&'static [&'static str]);

impl Refuses {
    fn ask<T>(&self, what: &str, path: &Path, does: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        let is_ours = path.to_string_lossy().contains("sign-out");
        if is_ours && self.0.contains(&what) { Err(ErrorKind::PermissionDenied.into()) } else { does() }
    }
}

impl Disk for Refuses {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.ask("read", path, || Files.read(path))
    }
    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.ask("replace", path, || Files.replace(path, bytes))
    }
    fn create(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.ask("create", path, || Files.create(path, bytes))
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.ask("rename", from, || Files.rename(from, to))
    }
    fn remove(&self, path: &Path) -> io::Result<()> {
        self.ask("remove", path, || Files.remove(path))
    }
    fn list(&self, dir: &Path) -> io::Result<Vec<String>> {
        Files.list(dir)
    }
}

/// The host builds the app and begins its first frame. Answers the app, and how often it started over.
fn opens(can_clear: bool) -> (Runtime, usize) {
    let build = move |app: &mut Runtime| {
        app.build(move |cx| {
            cx.forgets("the session", move || {
                if !can_clear {
                    return Err(Failure::Failed("not now".to_owned()));
                }
                match std::fs::remove_file(session()) {
                    Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
                    _ => Ok(()),
                }
            });
        });
    };
    let mut app = Runtime::new();
    owed::app_is_about_to_be_built();
    build(&mut app);
    let mut again = 0;
    for _frame in 0..5 {
        owed::finish();
        if take_rebuild_request() {
            app = app.successor();
            build(&mut app);
            again += 1;
        }
        app.flush_mutations();
    }
    (app, again)
}

/// What the app was told of the screens when there were none.
fn a_push_signs_her_out() -> String {
    let left = signed_out().left;
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].what, scion_core::SCREENS);
    assert_eq!(whose(), "Mia's", "there was nobody to ask");
    left[0].why.message().to_owned()
}

fn play(step: &str) {
    match step {
        "a push signs her out" => {
            assert!(!may_hold_former_data());
            assert!(a_push_signs_her_out().contains("when the app is next built"));
            assert!(may_hold_former_data(), "asked before the app is built");
        }
        "a push signs her out, and the process ends in the middle" => {
            scion_core::forgets("a part that is too much for it", || std::process::exit(0));
            let left = signed_out().left;
            panic!("it goes on: {left:?}");
        }
        "the disk takes no note" => {
            install_disk(Arc::new(Refuses(&["replace"])));
            assert!(a_push_signs_her_out().contains("could not be noted"));
        }
        "the app starts" => {
            let (_app, again) = opens(true);
            assert_eq!((whose().as_str(), again, may_hold_former_data()), ("nobody's", 1, false), "cleared, and started over once");
        }
        "the app starts, and nobody knows what else is left" => {
            let (_app, again) = opens(true);
            assert_eq!((whose().as_str(), again, may_hold_former_data()), ("nobody's", 1, true));
        }
        "the app starts with nothing owed" => {
            let (_app, again) = opens(true);
            assert_eq!((whose().as_str(), again), ("Mia's", 0));
        }
        "the app starts, and it cannot be cleared" => {
            let (_app, again) = opens(false);
            assert_eq!((whose().as_str(), again, may_hold_former_data()), ("Mia's", 1, true));
        }
        "the app starts, and the note stays where it is" => {
            install_disk(Arc::new(Refuses(&["rename", "remove"])));
            let (_app, again) = opens(true);
            assert_eq!((whose().as_str(), again, may_hold_former_data()), ("Mia's", 0, true), "it would be owed for ever");
        }
        "the app starts, and the note can only be deleted" => {
            install_disk(Arc::new(Refuses(&["rename"])));
            let (_app, again) = opens(true);
            assert_eq!((whose().as_str(), again, may_hold_former_data()), ("nobody's", 1, false));
        }
        "ben signs in" => std::fs::write(session(), "Ben's").unwrap(),
        "the app starts for ben" => {
            let (_app, again) = opens(true);
            assert_eq!((whose().as_str(), again), ("Ben's", 0), "what he saved is his");
        }
        "the app starts for ben on a disk that refuses" => {
            install_disk(Arc::new(Refuses(&["rename", "remove"])));
            let (_app, again) = opens(true);
            assert_eq!((whose().as_str(), again), ("Ben's", 0), "what he saved is his");
        }
        "ben signs out, and nothing is left" => {
            let (_app, _) = opens(true);
            assert!(may_hold_former_data(), "until somebody has cleared everything");
            let left = signed_out().left;
            assert!(left.is_empty(), "{left:?}");
            assert_eq!((whose().as_str(), may_hold_former_data()), ("nobody's", false));
        }
        "a thread signs out while the app is open" => {
            let (mut app, _) = opens(true);
            let on_a_thread = || std::thread::spawn(|| signed_out().left.len()).join().unwrap();
            std::fs::write(session(), "Mia's").unwrap();
            assert_eq!(on_a_thread(), 1, "the screens are not on that thread");
            owed::finish();
            assert_eq!((whose().as_str(), take_rebuild_request()), ("nobody's", true), "before the events of the next frame");
            app = app.successor();
            app.build(|cx| cx.forgets("the session", || Ok(std::fs::remove_file(session())?)));
            // Once in a process. The second time it is noted, and no later start does it for whoever is there then.
            std::fs::write(session(), "Ben's").unwrap();
            on_a_thread();
            owed::finish();
            assert_eq!((whose().as_str(), take_rebuild_request(), may_hold_former_data()), ("Ben's", false, true));
        }
        other => panic!("{other}"),
    }
}

fn story(test: &str, steps: &[&str]) {
    if let Ok(step) = std::env::var(STEP) {
        return play(&step);
    }
    let folder = std::env::temp_dir().join(format!("scion-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("session"), "Mia's").unwrap();
    for step in steps {
        let run = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env("SCION_APP_DATA_DIR", &folder)
            .env(STEP, step)
            .output()
            .unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
        assert!(run.status.success(), "{step}: {said}");
    }
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_next_start_clears_what_her_screens_named_and_the_one_after_it_nothing() {
    let steps = ["a push signs her out", "the app starts", "ben signs in", "the app starts for ben"];
    story("the_next_start_clears_what_her_screens_named_and_the_one_after_it_nothing", &steps);
}

#[test]
fn what_could_not_be_cleared_is_not_tried_again_when_it_would_work() {
    let steps = [
        "a push signs her out",
        "the app starts, and it cannot be cleared",
        "ben signs in",
        "the app starts for ben",
        "ben signs out, and nothing is left",
    ];
    story("what_could_not_be_cleared_is_not_tried_again_when_it_would_work", &steps);
}

#[test]
fn a_note_that_cannot_be_taken_away_clears_nothing() {
    let steps = [
        "a push signs her out",
        "the app starts, and the note stays where it is",
        "ben signs in",
        "the app starts for ben on a disk that refuses",
    ];
    story("a_note_that_cannot_be_taken_away_clears_nothing", &steps);
}

#[test]
fn a_note_that_can_only_be_deleted_is_taken_away_too() {
    let steps = ["a push signs her out", "the app starts, and the note can only be deleted", "ben signs in", "the app starts for ben"];
    story("a_note_that_can_only_be_deleted_is_taken_away_too", &steps);
}

#[test]
fn the_note_is_there_before_anything_is_cleared() {
    let steps = [
        "a push signs her out, and the process ends in the middle",
        "the app starts, and nobody knows what else is left",
        "ben signs in",
        "the app starts for ben",
    ];
    story("the_note_is_there_before_anything_is_cleared", &steps);
}

#[test]
fn a_sign_out_that_could_not_be_noted_says_so() {
    story("a_sign_out_that_could_not_be_noted_says_so", &["the disk takes no note", "the app starts with nothing owed"]);
}

#[test]
fn a_sign_out_on_another_thread_is_finished_in_the_next_frame() {
    story("a_sign_out_on_another_thread_is_finished_in_the_next_frame", &["a thread signs out while the app is open"]);
}
