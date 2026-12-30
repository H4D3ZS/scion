//! The whole way, on this Mac: the app as a Mac Catalyst app, UIKit, the plugin bridge, the Swift adapter and Apple's own
//! StoreKit code, with the products of `Shop.storekit`.
//!
//! `cargo test -p store-paywall --test catalyst -- --ignored --nocapture`. It needs Xcode and the Rust target
//! `aarch64-apple-ios-macabi`. No account, phone, Simulator or network, and no money. It opens a window.
//!
//! It says nothing about an iPhone, whose sheet is another one, and nothing about the App Store.
#![cfg(target_os = "macos")]

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const TARGET: &str = "aarch64-apple-ios-macabi";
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

fn plist(executable: &str, id: &str, more: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\
         <key>CFBundleExecutable</key><string>{executable}</string><key>CFBundleIdentifier</key><string>{id}</string>\
         <key>CFBundleName</key><string>{executable}</string><key>CFBundlePackageType</key><string>APPL</string>\
         <key>CFBundleShortVersionString</key><string>0.1.0</string><key>CFBundleVersion</key><string>1</string>\
         <key>LSMinimumSystemVersion</key><string>14.0</string>{more}</dict></plist>\n"
    )
}

/// A bundle that StoreKit takes for the app, forgotten again when the test is over.
struct Bundle {
    path: PathBuf,
    executable: PathBuf,
    name: &'static str,
    more: &'static str,
}

impl Bundle {
    fn new(work: &Path, name: &'static str, more: &'static str) -> Self {
        let path = work.join(format!("{name}.app"));
        fs::create_dir_all(path.join("Contents/MacOS")).unwrap();
        fs::create_dir_all(path.join("Contents/Resources")).unwrap();
        fs::copy(here("Shop.storekit"), path.join("Contents/Resources/Shop.storekit")).unwrap();
        Self { executable: path.join("Contents/MacOS").join(name), path, name, more }
    }

    /// Makes it the app `id`. Without the entitlement StoreKit does not listen to a test, and without the registration it
    /// does not know the app.
    fn become_app(&self, id: &str) {
        fs::write(self.path.join("Contents/Info.plist"), plist(self.name, id, self.more)).unwrap();
        let entitlements = here("../../plugins/storekit2/tests/host/host.entitlements");
        run(Command::new("codesign").args(["-s", "-", "--force", "--entitlements"]).arg(entitlements).arg(&self.path));
        run(Command::new(REGISTER).arg("-f").arg(&self.path));
    }
}

impl Drop for Bundle {
    fn drop(&mut self) {
        let _ = Command::new(REGISTER).arg("-u").arg(&self.path).status();
    }
}

fn xcrun(args: &[&str]) -> String {
    run(Command::new("xcrun").args(["--sdk", "macosx"]).args(args)).trim().to_owned()
}

/// The adapter as a static library, and the arguments that link it.
fn adapter(work: &Path) -> Vec<String> {
    let sdk = PathBuf::from(xcrun(&["--show-sdk-path"]));
    let library = work.join("libStorekit2Adapter.a");
    let mut swiftc = Command::new("xcrun");
    swiftc.args(["--sdk", "macosx", "swiftc", "-emit-library", "-static", "-parse-as-library", "-module-name", "Storekit2Adapter"]);
    swiftc.args(["-target", "arm64-apple-ios15.0-macabi", "-Fsystem"]).arg(sdk.join("System/iOSSupport/System/Library/Frameworks"));
    run(swiftc.arg(here("../../plugins/storekit2/native/ios/Storekit2Plugin.swift")).arg("-o").arg(&library));
    let toolchain = PathBuf::from(xcrun(&["--find", "swiftc"])).join("../../lib/swift");
    vec![
        // Nothing names the class, so the linker would leave it out.
        format!("-Wl,-force_load,{}", library.display()),
        format!("-L{}", toolchain.join("maccatalyst").display()),
        format!("-L{}", toolchain.join("macosx").display()),
        format!("-L{}", sdk.join("usr/lib/swift").display()),
        "-Wl,-rpath,/usr/lib/swift".to_owned(),
        "-Wl,-framework,StoreKit".to_owned(),
    ]
}

/// The app, running, and what it says it shows.
struct Running {
    child: Child,
    lines: Receiver<String>,
    seen: Vec<String>,
}

impl Running {
    fn start(app: &Bundle, book: &Path, steps: &str) -> Self {
        let mut command = Command::new(&app.executable);
        command.env("SCION_STORE_DRIVE", steps).env("SCION_STORE_BOOK", book).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn().unwrap();
        let (say, lines) = channel();
        let out = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = say.send(line);
            }
        });
        Self { child, lines, seen: Vec::new() }
    }

    /// Waits for a line with all of `parts`.
    fn until(&mut self, what: &str, parts: &[&str]) {
        let end = Instant::now() + Duration::from_secs(25);
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            let Ok(line) = self.lines.recv_timeout(left) else { break };
            self.seen.push(line);
            if parts.iter().all(|part| self.seen.last().unwrap().contains(part)) {
                println!("passed {what}: {}", self.seen.last().unwrap());
                return;
            }
        }
        panic!("{what}: no line has {parts:?}. The app said:\n{}", self.seen.join("\n"));
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
#[ignore = "needs Xcode and the Mac Catalyst target; opens a window"]
fn the_app_sells_over_apples_storekit() {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("store-paywall");
    fs::create_dir_all(&work).unwrap();

    let keeper = Bundle::new(&work, "Shopkeeper", "<key>LSUIElement</key><true/>");
    let frameworks = Path::new(run(Command::new("xcode-select").arg("-p")).trim()).join("Platforms/MacOSX.platform/Developer/Library/Frameworks");
    let main = work.join("main.swift");
    fs::copy(here("tests/catalyst/shopkeeper.swift.tmpl"), &main).unwrap();
    let mut swiftc = Command::new("xcrun");
    swiftc.args(["--sdk", "macosx", "swiftc", "-target", "arm64-apple-macos14.0", "-framework", "StoreKitTest", "-F"]).arg(&frameworks);
    run(swiftc.args(["-Xlinker", "-rpath", "-Xlinker"]).arg(&frameworks).arg(&main).arg("-o").arg(&keeper.executable));
    let store = |words: &[&str]| run(Command::new(&keeper.executable).args(words));

    let mut cargo = Command::new(env!("CARGO"));
    cargo.args(["rustc", "-p", "store-paywall", "--bin", "store-paywall", "--target", TARGET, "--message-format=json-render-diagnostics", "--"]);
    for arg in adapter(&work) {
        cargo.args(["-C", &format!("link-arg={arg}")]);
    }
    let built = run(cargo.env("IPHONEOS_DEPLOYMENT_TARGET", "15.0"));
    let at = built.rfind("\"executable\":\"").expect("an executable") + "\"executable\":\"".len();
    let executable = built[at..].split('"').next().unwrap();
    let app = Bundle::new(
        &work,
        "Paywall",
        "<key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array><key>UIDeviceFamily</key><array><integer>2</integer></array>\
         <key>UIApplicationSceneManifest</key><dict><key>UIApplicationSupportsMultipleScenes</key><false/><key>UISceneConfigurations</key><dict>\
         <key>UIWindowSceneSessionRoleApplication</key><array><dict><key>UISceneConfigurationName</key><string>Default Configuration</string></dict>\
         </array></dict></dict>",
    );
    fs::copy(executable, &app.executable).unwrap();
    // Apple's store of a test belongs to a bundle id, and what was cleared can come back when a retry of a payment is still
    // on its way. So each part is an app of its own, with a store nobody has used.
    let run_id = std::process::id();
    let part = |name: &str| {
        let id = format!("dev.scion.paywall.{name}-{run_id}");
        keeper.become_app(&id);
        app.become_app(&id);
        let _ = fs::remove_file(work.join("book.json"));
        run(Command::new(&keeper.executable).arg("open"));
    };
    let book = work.join("book.json");

    // Buys, and every purchase is finished.
    part("buys");
    let mut shown = Running::start(&app, &book, "buy coins_100,buy pro_monthly");
    shown.until("prices", &["pro_monthly $4.99", "lifetime $99.99"]);
    shown.until("coins", &["coins 100"]);
    shown.until("subscribed", &["bought", "pro_monthly", "Active", "coins 100"]);
    shown.until("driven", &["driven"]);
    // Renewed while the app is open, bought on another device, and taken back.
    store(&["renew", "pro_monthly"]);
    store(&["buy", "coins_100"]);
    shown.until("coins from elsewhere", &["coins 200"]);
    store(&["fail"]);
    store(&["renew", "pro_monthly"]);
    shown.until("grace", &["bought", "Grace"]);
    drop(shown);

    // The next start: nothing is given a second time, and a purchase that was made meanwhile is there.
    part("restarts");
    let mut shown = Running::start(&app, &book, "buy coins_100");
    shown.until("coins again", &["coins 100"]);
    shown.until("driven", &["driven"]);
    drop(shown);
    store(&["buy", "lifetime"]);
    let mut shown = Running::start(&app, &book, "restore");
    shown.until("found at the start", &["bought", "lifetime", "coins 100"]);
    shown.until("driven", &["driven"]);
    store(&["refund", "lifetime"]);
    shown.until("paid back", &["selling", "coins 100"]);
    drop(shown);

    // A parent is asked, and says yes.
    part("asks");
    store(&["ask"]);
    let mut shown = Running::start(&app, &book, "buy lifetime");
    shown.until("waiting", &["Waiting(", "lifetime"]);
    store(&["approve", "lifetime"]);
    shown.until("approved", &["bought", "lifetime"]);
    drop(shown);

    // A subscription is paid back, and another ends by itself.
    part("pays-back");
    let mut shown = Running::start(&app, &book, "buy pro_monthly");
    shown.until("subscribed again", &["bought", "pro_monthly"]);
    store(&["refund", "pro_monthly"]);
    shown.until("paid back too", &["selling"]);
    drop(shown);
    part("ends");
    let mut shown = Running::start(&app, &book, "buy pro_yearly");
    shown.until("subscribed for a year", &["bought", "pro_yearly"]);
    store(&["expire", "pro_yearly"]);
    shown.until("ended", &["selling", "Expired"]);
    drop(shown);
}
