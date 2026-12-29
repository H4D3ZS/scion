//! *Remove animations* has to reach both the engine and what the app builds with. The two calls that
//! carry it are in Java and in a file that only compiles for Android, so they are read here.

fn repo_file(path: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The text of `source` between `from` and the next `to`.
#[track_caller]
fn between<'a>(source: &'a str, from: &str, to: &str) -> &'a str {
    let (_, rest) = source.split_once(from).unwrap_or_else(|| panic!("no `{from}`"));
    rest.split_once(to).unwrap_or_else(|| panic!("no `{to}` after `{from}`")).0
}

/// The engine heard of it and nothing else did: a leaving screen was kept for a transition that takes
/// no time, and the parallax went on moving.
#[test]
fn the_switch_reaches_the_engine_and_what_the_app_builds_with() {
    let bridge = repo_file("crates/scion-android/src/jni_bridge.rs");
    let native = between(&bridge, "ScionHost_nativeSetReduceMotion<", "\n}\n");
    for call in ["scion_layout::motion::set_reduced_motion(reduced)", "motion_engine.set_system_reduce_motion(reduced)"] {
        assert!(native.contains(call), "nativeSetReduceMotion does not call `{call}`: {native}");
    }
}

#[test]
fn the_host_says_it_before_the_first_screen_and_whenever_it_changes() {
    let host = repo_file("templates/android-runner/src/dev/scion/runner/ScionHost.java");
    // The first screen is built inside `nativeInit`.
    let first = between(&host, "if (!initialized) {", "nativeInit(");
    assert!(first.contains("refreshReduceMotion();"), "{first}");
    // Quick settings change it without pausing the activity.
    let observer = between(&host, "reduceMotionObserver = new", "reduceMotionObserver);");
    assert!(observer.contains("refreshReduceMotion();") && observer.contains("ANIMATOR_DURATION_SCALE"), "{observer}");
    assert!(host.contains("unregisterContentObserver(reduceMotionObserver)"), "it is never let go of");
}
