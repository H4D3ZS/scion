//! The app's storage is there and cannot be read: a file that is damaged, or a library that was loaded without a word of where the
//! files are. Nobody is signed in then, and nothing is written over what may still be there.

use std::path::Path;
use std::process::Command;

use notifications::{Screen, build_app, heard};
use scion::prelude::*;
use scion::scion_core::{Failure, NodeId, take_rebuild_request};
use scion_platform::PlatformError;
use scion_platform::sdk::PermissionStatus;
use scion_platform::sdk::push::{self, LocalNotification, PushProvider};

const FOLDER: &str = "SCION_APP_DATA_DIR";

struct Phone;

impl PushProvider for Phone {
    fn request_permission(&self) -> PermissionStatus {
        PermissionStatus::Granted
    }
    fn permission_status(&self) -> PermissionStatus {
        PermissionStatus::Granted
    }
    fn register(&self) -> Result<(), PlatformError> {
        Ok(())
    }
    fn schedule_local(&self, _: &LocalNotification) -> Result<(), PlatformError> {
        Ok(())
    }
    fn cancel_local(&self, _: u32) {}
    fn cancel_all(&self) -> Result<(), Failure> {
        Ok(())
    }
    fn set_badge(&self, _: u32) {}
}

#[test]
fn an_error_of_the_storage_is_no_yes_and_costs_nothing_that_is_there() {
    if let (Some(folder), Some(_)) = (std::env::var_os(FOLDER), std::env::var_os("SCION_TEST_UNREADABLE")) {
        return with_a_damaged_file(Path::new(&folder));
    }
    let folder = std::env::temp_dir().join(format!("scion-unreadable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let run = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "an_error_of_the_storage_is_no_yes_and_costs_nothing_that_is_there", "--nocapture"])
        .env(FOLDER, &folder)
        .env("SCION_TEST_UNREADABLE", "1")
        .output()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    assert!(run.status.success(), "{said}");
    let _ = std::fs::remove_dir_all(&folder);
}

fn settle(rt: &mut Runtime) {
    for _ in 0..4 {
        rt.flush_mutations();
    }
}

fn node(rt: &Runtime, name: &str) -> NodeId {
    rt.nodes().find(|(_, node)| node.test_id.as_deref() == Some(name)).unwrap_or_else(|| panic!("no {name}")).0
}

fn with_a_damaged_file(folder: &Path) {
    let file = folder.join("scion-kv.json");
    let damaged = r#"{"signed_in":true,"heard":["a line of hers"#;
    std::fs::write(&file, damaged).unwrap();
    push::keep_in(folder.join("answers"));
    push::install(Phone);
    let mut rt = Runtime::new();
    build_app(&mut rt);
    settle(&mut rt);
    let screen = |rt: &Runtime| rt.enter(|| Router::<Screen>::from_runtime(rt).current());
    assert_eq!(screen(&rt), Screen::SignIn, "an error is no yes");

    heard::note("one more line");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), damaged, "what cannot be read is not written over");
    assert!(heard::all().iter().any(|line| line.contains("cannot be read")), "and the app says so");

    // A sign-in that cannot be saved leaves nobody half signed in: no screen of hers, and no pushes for her.
    let mia = node(&rt, "mia");
    assert!(rt.tap(mia));
    settle(&mut rt);
    assert!(take_rebuild_request(), "she is signed out, and the app starts over");
    let mut fresh = rt.successor();
    build_app(&mut fresh);
    drop(rt);
    settle(&mut fresh);
    assert_eq!(screen(&fresh), Screen::SignIn);
    assert_eq!(push::person().as_deref(), Some(""));
    assert!(push::is_misdirected(r#"{"scion_for":"mia"}"#));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), damaged);
}
