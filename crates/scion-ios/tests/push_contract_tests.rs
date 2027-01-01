//! What of push only iOS can call, held where a desktop can hold it: in the source. That iOS does call it,
//! and when, is seen on the Simulator (`docs/evidence/framework-10/push-background-extensions.md`).

fn source(file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn method<'a>(source: &'a str, selector: &str) -> &'a str {
    let from = source.find(selector).unwrap_or_else(|| panic!("no method {selector}"));
    let rest = &source[from + selector.len()..];
    &rest[..rest.find("#[unsafe(method").unwrap_or(rest.len())]
}

/// P1 and P10: a delegate or a handler that comes after the launch misses the tap or the task that was the
/// reason for it.
#[test]
fn push_and_background_work_are_ready_before_the_launch_is_over() {
    let app = source("app.rs");
    let will = method(&app, "application:willFinishLaunchingWithOptions:");
    assert!(will.contains("crate::launch::ready();"), "{will}");
    let launch = source("launch.rs");
    let ready = &launch[launch.find("fn install(is_launching: bool) {").unwrap()..];
    let ready = &ready[..ready.find("\n}\n").unwrap()];
    // The network and storage first: a handler is promised both, and a process without a scene had neither.
    let at = |call: &str| ready.find(call).unwrap_or_else(|| panic!("{call} is not in {ready}"));
    // The mark of a person too: a handler that finds the session over signs out, and no screen may ever have been there.
    for before in ["crate::net::install()", "KeychainStorage::install()", "crate::restoration::install()", "crate::images::install()", "plugins::install()"] {
        assert!(at(before) < at("crate::sdk::push::install()") && at(before) < at("crate::background::install()"));
    }
    let scene = method(&app, "scene:willConnectToSession:options:");
    let (read, built) = (scene.find("arrive_connection").unwrap(), scene.find("bootstrap_window_for_scene").unwrap());
    assert!(read < built, "the tap that opened the scene is read before the app is built for it");
}

/// A host app has its own delegate, so none of ours prepares the process. A push that it passes on may be the first thing
/// that anything of Scion hears.
#[test]
fn a_push_that_a_host_app_passes_on_finds_everything_in_place() {
    let push = source("sdk/push.rs");
    let host = &push[push.find("pub mod host {").unwrap()..];
    for entry in ["device_token", "registration_failed", "notification_response", "will_present", "background_push"] {
        let body = &host[host.find(&format!("pub fn {entry}(")).unwrap_or_else(|| panic!("no {entry}"))..];
        let first = body.lines().nth(1).unwrap().trim();
        assert_eq!(first, "crate::launch::ready_in_a_host();", "{entry}");
    }
    let app = source("app.rs");
    let boot = &app[app.find("fn boot_state(").unwrap()..];
    assert!(boot.find("ready_in_a_host();").unwrap() < boot.find("install_all();").unwrap());
}

/// P9: a host app that embeds a screen keeps its notification delegate.
#[test]
fn a_delegate_that_is_there_stays() {
    let push = source("sdk/push.rs");
    let install = &push[push.find("pub fn install()").unwrap()..];
    let (looks, takes) = (install.find("delegate().is_some()").unwrap(), install.find("setDelegate(").unwrap());
    assert!(looks < takes && install[looks..takes].contains("return;"));
    assert_eq!(push.matches("setDelegate(").count(), 1);
}

/// Apple writes to the developer of an app that has these methods and no entitlement for push. They were in
/// every app.
#[test]
fn an_app_without_push_has_none_of_its_methods() {
    for selector in ["didRegisterForRemoteNotifications", "didFailToRegister", "didReceiveRemoteNotification"] {
        assert!(!source("app.rs").contains(selector), "{selector}");
        assert!(source("sdk/push.rs").contains(selector), "{selector}");
    }
    let push = source("sdk/push.rs");
    let silent = push.find("method(application:didReceiveRemoteNotification:").unwrap();
    assert!(push[..silent].trim_end().trim_end_matches("#[unsafe(").trim_end().ends_with("#[cfg(feature = \"sdk-background-push\")]"));
}
