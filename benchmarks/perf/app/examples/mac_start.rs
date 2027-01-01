//! How long an app takes from its launch to its first frame in the real UIKit host, in a window on a Mac (tier "catalyst"): no iPhone.
//!
//!     cargo run --release --example mac_start --target aarch64-apple-ios-macabi
//!
//! Each app is started six times a round, three rounds, in a process and a bundle of its own, and the first start of a round does not
//! count. A line is the median of the other five. All times are of the wall clock, from the moment before the process is made:
//!
//! | column | what has happened by then |
//! |---|---|
//! | main | the program is loaded, and `main` runs |
//! | asked | UIKit has started and asks for the screen: the app's builder is called |
//! | built | the builder is done |
//! | shown | the views are there, and the display link has come for the first time after that |
//!
//! The app finds nothing of its own on the disk, as after an installation.

#[cfg(not(target_env = "macabi"))]
fn main() {}

#[cfg(target_env = "macabi")]
fn main() {
    match (std::env::var("SCION_START_APP"), std::env::var("SCION_START_AT")) {
        (Ok(app), Ok(at)) => inside::run(&app, at.parse().expect("nanoseconds")),
        _ => outside::all(),
    }
}

#[cfg(target_env = "macabi")]
fn now_ns() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("after 1970").as_nanos()
}

#[cfg(target_env = "macabi")]
mod inside {
    use super::now_ns;

    pub fn run(app: &str, began: u128) -> ! {
        let since = move || (now_ns() - began) as f64 / 1e6;
        let main = since();
        let build: fn(&mut scion_core::Runtime) = match app {
            "hello" => |rt| drop(hello_lippie::build_hello_lippie(rt)),
            "finance" => scion_finance::build_app,
            "travel" => scion_travel::build_app,
            _ => panic!("no app called {app}"),
        };
        scion_ios::run_ios_app(move |rt| {
            let asked = since();
            build(rt);
            let built = since();
            // Runs with the first frame that comes after the views were made.
            scion_core::after_ms(0, move || {
                println!("STAGES {main:.1} {asked:.1} {built:.1} {:.1}", since());
                std::process::exit(0);
            });
        })
    }
}

#[cfg(target_env = "macabi")]
mod outside {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use super::now_ns;

    const PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.scion.perf.start</string>
<key>CFBundleExecutable</key><string>start</string>
<key>CFBundleName</key><string>Start</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array>
<key>LSMinimumSystemVersion</key><string>13.1</string>
<key>UIDeviceFamily</key><array><integer>2</integer></array>
<key>UIApplicationSceneManifest</key><dict>
<key>UIApplicationSupportsMultipleScenes</key><false/>
<key>UISceneConfigurations</key><dict><key>UIWindowSceneSessionRoleApplication</key><array><dict>
<key>UISceneConfigurationName</key><string>Default Configuration</string></dict></array></dict></dict>
</dict></plist>
"#;

    fn bundle(dir: &Path) -> PathBuf {
        let contents = dir.join("Start.app/Contents");
        std::fs::create_dir_all(contents.join("MacOS")).unwrap();
        let program = contents.join("MacOS/start");
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        std::fs::write(contents.join("Info.plist"), PLIST).unwrap();
        let signed = Command::new("codesign").args(["--force", "--sign", "-"]).arg(dir.join("Start.app")).output().unwrap();
        assert!(signed.status.success(), "{}", String::from_utf8_lossy(&signed.stderr));
        program
    }

    fn start(program: &Path, home: &Path, app: &str) -> [f64; 4] {
        let _ = std::fs::remove_dir_all(home);
        // Never the home of whoever runs this.
        std::fs::create_dir_all(home.join("tmp")).unwrap();
        let mut command = Command::new(program);
        command.env("SCION_START_APP", app).env("SCION_DEVTOOLS", "0").env("HOME", home).env("CFFIXED_USER_HOME", home);
        command.env("TMPDIR", home.join("tmp")).stdin(Stdio::null()).stderr(Stdio::null());
        let out = command.env("SCION_START_AT", now_ns().to_string()).output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let line = said.lines().find_map(|line| line.strip_prefix("STAGES ")).unwrap_or_else(|| panic!("{app} ended with {}: {said}", out.status));
        let stages: Vec<f64> = line.split(' ').map(|word| word.parse().unwrap()).collect();
        stages.try_into().unwrap()
    }

    pub fn all() {
        let dir = std::env::temp_dir().join(format!("scion-mac-start-{}", std::process::id()));
        let program = bundle(&dir);
        println!("{:<6} {:<8} {:>8} {:>8} {:>8} {:>8}   slowest", "round", "app", "main", "asked", "built", "shown");
        for round in 1..=3 {
            for app in ["hello", "finance", "travel"] {
                let runs: Vec<[f64; 4]> = (0..6).map(|_| start(&program, &dir.join("home"), app)).skip(1).collect();
                let median = |stage: usize| {
                    let mut times: Vec<f64> = runs.iter().map(|run| run[stage]).collect();
                    times.sort_by(f64::total_cmp);
                    (times[times.len() / 2], times[times.len() - 1])
                };
                let [main, asked, built, shown] = [0, 1, 2, 3].map(median);
                println!("{round:<6} {app:<8} {:>8.1} {:>8.1} {:>8.1} {:>8.1}   {:.1}", main.0, asked.0, built.0, shown.0, shown.1);
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
