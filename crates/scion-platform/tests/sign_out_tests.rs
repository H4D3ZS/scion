//! Somebody is signed out where no screen was ever built: a push has started the process, its handler finds that the
//! session is over. The next start must not be given what the last person had left on the screens.
//!
//! Each part is a process of its own, as it is on a phone. Nothing in them installs anything.

use std::path::Path;
use std::process::Command;

use scion_core::{Failure, SCREENS_OF_THE_SYSTEM, StateSnapshot};
use scion_platform::storage::person::Person;

const PART: &str = "SCION_TEST_PART";

/// The system holds this between the processes.
fn held(folder: &Path) -> std::path::PathBuf {
    folder.join("held-by-the-system")
}

/// Starts this test again as `part`, with its own app data.
fn process(test: &str, part: &str, folder: &Path) {
    let run = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("SCION_APP_DATA_DIR", folder)
        .env(PART, part)
        .output()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    assert!(run.status.success(), "{part}: {said}");
}

fn play(part: &str) {
    let folder = std::path::PathBuf::from(std::env::var_os("SCION_APP_DATA_DIR").unwrap());
    let state = || StateSnapshot::from_bytes(&std::fs::read(held(&folder)).unwrap()).unwrap();
    match part {
        "mia leaves the screen" => {
            let mut state = StateSnapshot::new();
            state.insert("draft", "a line of Mia's");
            assert!(Person::of_this_app().mark(&mut state));
            std::fs::write(held(&folder), state.to_bytes()).unwrap();
        }
        "it is still hers" => assert!(Person::of_this_app().is_theirs(&state()), "or this test shows nothing"),
        "a push signs her out" => {
            let left = scion_platform::signed_out().left;
            let names: Vec<_> = left.iter().map(|left| left.what.as_str()).collect();
            assert_eq!(names, ["the screens"], "there is no app here to start over, and nothing else is left");
        }
        // A host names it at its start as well, some hosts twice: when the process starts and when a screen is built.
        "a host that names it signs her out" => {
            Person::of_this_app().install();
            Person::of_this_app().install();
            let before = std::fs::read(scion_platform::storage::app_data_path("scion-person")).ok();
            let left = scion_platform::signed_out().left;
            assert_eq!(left.len(), 1, "named three times, asked once: {left:?}");
            let now = std::fs::read(scion_platform::storage::app_data_path("scion-person")).ok();
            assert!(now.is_some() && now != before);
        }
        "a push signs her out with half of it" => {
            let left = scion_core::signed_out().left;
            let system = left.iter().find(|left| left.what == SCREENS_OF_THE_SYSTEM).expect("a silent success");
            assert!(matches!(system.why, Failure::NotExecuted(_)));
        }
        "ben starts the app" => {
            let given = Person::of_this_app().take(state());
            assert!(given.is_none());
        }
        other => panic!("{other}"),
    }
}

fn story(test: &str, parts: &[&str]) {
    if let Ok(part) = std::env::var(PART) {
        return play(&part);
    }
    let folder = std::env::temp_dir().join(format!("scion-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    parts.iter().for_each(|part| process(test, part, &folder));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_sign_out_in_a_process_without_a_screen_reaches_what_the_system_keeps() {
    let parts = ["mia leaves the screen", "it is still hers", "a push signs her out", "ben starts the app"];
    story("a_sign_out_in_a_process_without_a_screen_reaches_what_the_system_keeps", &parts);
}

/// The hosts name the mark at their start, and the sign-out brings it along. Both in one process do no harm.
#[test]
fn a_mark_that_is_installed_twice_is_one_mark() {
    let parts = ["mia leaves the screen", "it is still hers", "a host that names it signs her out", "ben starts the app"];
    story("a_mark_that_is_installed_twice_is_one_mark", &parts);
}

/// The half that knows no platform does not say that all is well.
#[test]
fn the_half_of_the_core_alone_is_no_silent_success() {
    let parts = ["mia leaves the screen", "a push signs her out with half of it"];
    story("the_half_of_the_core_alone_is_no_silent_success", &parts);
}
