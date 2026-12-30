//! `native/ios/Storekit2Plugin.swift` as `swiftc` compiles it for each target, and the adapter against Apple's own
//! StoreKit code on this Mac.
//!
//! `cargo test -p scion-plugin-storekit2 --test apple_storekit -- --ignored`. It needs Xcode, and macOS 15 to run. It
//! needs no account, phone, Simulator or network, and no money moves.
#![cfg(target_os = "macos")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const PLATFORM: &str = "Platforms/MacOSX.platform/Developer/Library/Frameworks";
const REGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

fn run(command: &mut Command) -> String {
    let output = command.output().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "{command:?} ended with {}:\n{text}", output.status);
    text
}

fn here(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn work(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// With the deployment target of the framework, and with warnings as errors.
#[test]
#[ignore = "needs Xcode"]
fn the_adapter_compiles_for_every_target() {
    let out = work("storekit2-targets");
    for (sdk, target) in [
        ("iphoneos", "arm64-apple-ios15.0"),
        ("iphonesimulator", "arm64-apple-ios15.0-simulator"),
        ("macosx", "arm64-apple-ios15.0-macabi"),
        ("macosx", "arm64-apple-macos13.0"),
    ] {
        let object = out.join(format!("{target}.o"));
        let mut swiftc = Command::new("xcrun");
        swiftc.args(["--sdk", sdk, "swiftc", "-c", "-parse-as-library", "-warnings-as-errors", "-module-name", "Storekit2Plugin", "-target", target]);
        if target.ends_with("macabi") {
            // UIKit for a Mac is in a place of its own.
            let support = Path::new(run(Command::new("xcrun").args(["--sdk", sdk, "--show-sdk-path"])).trim()).join("System/iOSSupport");
            swiftc.arg("-Fsystem").arg(support.join("System/Library/Frameworks"));
        }
        run(swiftc.arg(here("native/ios/Storekit2Plugin.swift")).arg("-o").arg(&object));
        let symbols = run(Command::new("nm").arg("-U").arg(&object));
        assert!(symbols.contains("_OBJC_CLASS_$_ScionPluginStorekit2"), "{target}: the bridge finds the class by its name");
    }
}

/// The host is registered, because StoreKit asks the system which app is buying, and forgotten again at the end.
struct Registered(PathBuf);

impl Drop for Registered {
    fn drop(&mut self) {
        let _ = Command::new(REGISTER).arg("-u").arg(&self.0).status();
    }
}

#[test]
#[ignore = "needs Xcode and macOS 15"]
fn the_adapter_says_what_apples_storekit_does() {
    let out = work("storekit2-host");
    let app = out.join("StoreKitHost.app");
    for dir in ["Contents/MacOS", "Contents/Resources"] {
        fs::create_dir_all(app.join(dir)).unwrap();
    }
    // Apple's store of a test belongs to a bundle id. Each run is an app that has never bought anything.
    let plist = fs::read_to_string(here("tests/host/Info.plist")).unwrap();
    let plist = plist.replace("dev.scion.storekit-test", &format!("dev.scion.storekit-test-{}", std::process::id()));
    fs::write(app.join("Contents/Info.plist"), plist).unwrap();
    fs::copy(here("tests/host/Shop.storekit"), app.join("Contents/Resources/Shop.storekit")).unwrap();
    // It is a template by name, so that nobody takes the source of a test for a part of an app.
    let main = out.join("main.swift");
    fs::copy(here("tests/host/main.swift.tmpl"), &main).unwrap();

    let frameworks = Path::new(run(Command::new("xcode-select").arg("-p")).trim()).join(PLATFORM);
    let host = app.join("Contents/MacOS/StoreKitHost");
    let mut swiftc = Command::new("xcrun");
    swiftc.args(["--sdk", "macosx", "swiftc", "-target", "arm64-apple-macos14.0", "-framework", "StoreKitTest"]);
    swiftc.arg("-F").arg(&frameworks).args(["-Xlinker", "-rpath", "-Xlinker"]).arg(&frameworks);
    run(swiftc.arg(here("native/ios/Storekit2Plugin.swift")).arg(&main).arg("-o").arg(&host));
    run(Command::new("codesign").args(["-s", "-", "--force", "--entitlements"]).arg(here("tests/host/host.entitlements")).arg(&app));
    run(Command::new(REGISTER).arg("-f").arg(&app));
    let _registered = Registered(app);

    let said = run(&mut Command::new(&host));
    print!("{said}");
    let passed = said.lines().filter(|line| line.starts_with("passed ")).count();
    assert_eq!(passed, 17, "a scenario did not run");
    // A process that ends without finishing, and the next one.
    run(Command::new(&host).arg("leave"));
    let found = run(Command::new(&host).arg("find"));
    assert!(found.contains("passed restart_with_an_unfinished_transaction"), "{found}");
}
