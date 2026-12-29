//! Guards for incidents in `ai/knowledge` whose correction had no test.

use std::fs;
use std::path::{Path, PathBuf};

use scion_cli::release::{archive_args, export_args};
use scion_cli::ship::{ShipOptions, ShipPlatform};

/// Entry 0047. With this flag Xcode may register bundle ids and create certificates in the developer's
/// account; every staged build used to pass it.
#[test]
fn no_build_changes_the_apple_account_unless_it_is_asked_to() {
    const FLAG: &str = "-allowProvisioningUpdates";
    let build = Path::new("/build");
    for args in [archive_args(build, false), export_args(build, false)] {
        assert!(!args.iter().any(|arg| arg == FLAG || arg.starts_with("-authenticationKey")), "{args:?}");
    }
    for args in [archive_args(build, true), export_args(build, true)] {
        assert!(args.iter().any(|arg| arg == FLAG), "{args:?}");
    }
    assert!(!ShipOptions::new(ShipPlatform::Ios, "app", PathBuf::new()).allow_provisioning_updates);
}

/// Entry 0042. A call into Java that failed used to be dropped (`let _ = with_host(..)`), so a capability
/// that did nothing looked like one that worked. None is dropped now. 28 can say it only in logcat
/// (`tell_host`), because their signature has no place for a failure, so the app is still not told. That
/// number may only go down, and zero dropped results does not mean that the incident is closed.
#[test]
fn no_new_android_call_throws_its_failure_away() {
    const LOGGED_ONLY: usize = 28;
    let source = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../scion-android/src/sdk/mod.rs")).unwrap();
    let dropped = source.matches("let _ = with_host(").count() + source.matches("let _ = ask_host(").count();
    assert_eq!(dropped, 0, "{dropped} calls throw their failure away: return it to the caller");
    let logged = source.matches("tell_host(").count() - source.matches("fn tell_host(").count();
    assert!(logged <= LOGGED_ONLY, "{logged} calls say their failure only in logcat, {LOGGED_ONLY} were known: return it to the caller");
    assert_eq!(logged, LOGGED_ONLY, "{logged} are left: lower LOGGED_ONLY to it, so that they do not come back");
}
