//! What a launch reads before there is anything to read it with.
//!
//! The tree is built for one appearance, so the traveller's choice has to be known before the first
//! node is. `build_app` is what both hosts call, and it goes to the application data directory, which
//! only an environment variable moves: each launch here is a process of its own.

use std::path::Path;
use std::process::Command;

use scion_travel::data::{Appearance, Day};
use scion_travel::store::Store;
use scion_travel::{build_app, theme_for};
use scion_ui::prelude::*;

/// Not a test on its own: the process `what_a_launch_looks_like` starts.
#[test]
#[ignore = "run in a process of its own by the tests below"]
fn launch() {
    let dark_mode = std::env::var_os("SYSTEM_IS_DARK").is_some();
    let mut rt = Runtime::with_viewport(Viewport { dark_mode, ..Viewport::default() });
    build_app(&mut rt);
    let page = rt.nodes().find(|(_, n)| n.background.color_rgba == theme_for(true).surface);
    println!("launched dark={} painted_dark={}", rt.viewport().dark_mode, page.is_some());
}

/// `(whether the application took itself to be dark, whether it was painted dark)`
fn what_a_launch_looks_like(data: &Path, system_is_dark: bool) -> (bool, bool) {
    let mut child = Command::new(std::env::current_exe().expect("this test"));
    child.args(["--exact", "launch", "--ignored", "--nocapture"]).env("SCION_APP_DATA_DIR", data);
    if system_is_dark {
        child.env("SYSTEM_IS_DARK", "1");
    }
    let out = child.output().expect("a launch");
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(said.contains("launched "), "the application did not start: {said}");
    (said.contains("launched dark=true"), said.contains("painted_dark=true"))
}

#[test]
fn a_launch_is_painted_for_the_appearance_the_traveller_picked() {
    for (picked, system_is_dark, dark) in [
        (Appearance::Dark, false, true),
        (Appearance::Light, true, false),
        (Appearance::System, false, false),
        (Appearance::System, true, true),
    ] {
        let name = format!("scion-travel-launch-{picked:?}-{system_is_dark}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        Runtime::new().build(|cx| {
            let store = Store::at(cx, Day::new(2026, 12, 12), &dir);
            store.update_traveller(|me| me.appearance = picked);
        });
        assert_eq!(
            what_a_launch_looks_like(&dir, system_is_dark),
            (dark, dark),
            "{picked:?} was picked on a system that is dark={system_is_dark}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
