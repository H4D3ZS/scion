//! Pruning twice in a process that is starting others: `scion mcp` does, and so do the tests of this
//! crate. A lock released only by closing its file lives on in a child until its `exec`, and the
//! second prune then took the first one's lock for a running build.
#![cfg(unix)]

use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use scion_cli::cache::prune_target_dir;

/// Ends the spawning threads however the test ends.
struct Stop<'a>(&'a AtomicBool);

impl Drop for Stop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[test]
fn a_prune_never_mistakes_the_one_before_it_for_a_running_build() {
    const PRUNES: usize = 500;
    let target = std::env::temp_dir().join(format!("scion-p0f-prune-{}", std::process::id()));
    let _ = fs::remove_dir_all(&target);
    fs::create_dir_all(target.join("debug")).unwrap();
    fs::write(target.join("debug/.cargo-lock"), "").unwrap();

    let stop = AtomicBool::new(false);
    let busy = std::thread::scope(|scope| {
        let _stop = Stop(&stop);
        for _ in 0..4 {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    assert!(Command::new("true").status().unwrap().success());
                }
            });
        }
        (0..PRUNES).filter(|_| !prune_target_dir(&target, 7, true).skipped_busy.is_empty()).count()
    });
    let _ = fs::remove_dir_all(&target);
    assert_eq!(busy, 0, "of {PRUNES} prunes in a row, this many found the directory in use");
}
