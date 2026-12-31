//! `docs/SUPPLY_CHAIN.md` against the code: what loads something is in its tables, and no Cargo that Scion starts for an app
//! can change a lockfile.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// What starts a download, by the name that the tables have for it. Each is looked for in one line of code.
const LOADERS: [(&str, &[&str]); 11] = [
    ("curl", &["Command::new(\"curl\")", "curl -fL", "curl --proto"]),
    ("tart", &["Command::new(\"tart\")"]),
    ("xcodebuild", &["-resolvePackageDependencies"]),
    ("gradle", &["\"wrapper\"", "isolated(&gradle()?)"]),
    ("sdkmanager", &["\"$sdkmanager\" --sdk_root", "Command::new(\"sdkmanager\")"]),
    ("rustup", &["rustup toolchain install \"", "rustup toolchain install stable --", "rustup target add $"]),
    ("cargo-install", &["cargo install --locked \"", "cargo install --locked --version"]),
    ("cargo-audit", &[".args([\"audit\""]),
    ("npm", &["npm ci", "npm install", "npx "]),
    ("python", &["urlopen(", "urlretrieve(", "import requests", "import http.client"]),
    ("other", &["wget ", "pip install", "pip3 install", "apt-get install", "apt install", "git clone https", "Command::new(\"wget\")", "Command::new(\"brew\")"]),
];

/// Code that is started by a command, a script or CI, without the tests in it. Those of `plugins/` are read: they load what the
/// plugins are for.
fn code() -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut pending: Vec<PathBuf> = ["crates", "plugins", "scripts", "templates", ".github"].iter().map(|dir| root().join(dir)).collect();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap().flatten() {
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
            if entry.file_type().unwrap().is_dir() {
                let of_a_plugin = name == "tests" && path.starts_with(root().join("plugins"));
                if of_a_plugin || !["target", "tests", "node_modules", "bundled", "fixtures", "benches"].contains(&name.as_str()) {
                    pending.push(path);
                }
                continue;
            }
            let is_code = [".rs", ".sh", ".py", ".yml", ".java", ".tmpl"].iter().any(|end| name.ends_with(end)) || path.parent().is_some_and(|dir| dir.ends_with("bin"));
            let Some(text) = fs::read_to_string(&path).ok().filter(|_| is_code && !name.starts_with("test_") && !name.ends_with("_tests.rs")) else { continue };
            let text = text.split("#[cfg(test)]\nmod ").next().unwrap_or_default();
            let line_is_code = |line: &&str| !["//", "#", "*"].iter().any(|mark| line.trim_start().starts_with(mark));
            // Text for people says what they can run. docs.rs has nothing else.
            if name != "docs.rs" {
                let lines: Vec<&str> = text.lines().filter(line_is_code).collect();
                found.push((path.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/"), lines.join("\n")));
            }
        }
    }
    assert!(found.len() > 300, "only {} files were read", found.len());
    found
}

/// `<file> <loader>` for each place in the last column of the tables.
fn told() -> BTreeSet<String> {
    let text = fs::read_to_string(root().join("docs/SUPPLY_CHAIN.md")).unwrap();
    let rows = text.lines().filter(|line| line.starts_with("| ") && line.matches(" |").count() == 5);
    let places = rows.filter_map(|row| row.trim_end_matches('|').trim_end().rsplit('|').next());
    let places = places.flat_map(|cell| cell.split(',')).filter_map(|place| place.trim().strip_prefix('`')?.split_once("` "));
    places.map(|(file, loader)| format!("{file} {loader}")).collect()
}

fn loads(code: &[(String, String)]) -> BTreeSet<String> {
    let of = |(file, text): &(String, String)| {
        let hits = LOADERS.iter().filter(|(_, marks)| marks.iter().any(|mark| text.contains(mark)));
        hits.map(|(loader, _)| format!("{file} {loader}")).collect::<Vec<_>>()
    };
    code.iter().flat_map(of).collect()
}

#[test]
fn what_is_loaded_has_a_row_and_every_row_is_true() {
    let mut code = code();
    let told: BTreeSet<String> = told().into_iter().filter(|place| !place.ends_with(" cargo")).collect();
    assert!(told.len() >= 15, "the tables name only {told:?}");
    let found = loads(&code);
    let new: Vec<_> = found.difference(&told).collect();
    assert!(new.is_empty(), "these load something and are not in docs/SUPPLY_CHAIN.md: {new:?}. Say what holds it, or that nothing does");
    let gone: Vec<_> = told.difference(&found).collect();
    assert!(gone.is_empty(), "docs/SUPPLY_CHAIN.md names what is not in the code any more: {gone:?}");

    // One that comes in is seen.
    code.push(("crates/scion-cli/src/new.rs".into(), "    let mut get = Command::new(\"curl\");".into()));
    assert_eq!(loads(&code).difference(&told).collect::<Vec<_>>(), ["crates/scion-cli/src/new.rs curl"]);
}

/// The Cargos of `text` that are no [`scion_cli::lockfile`] one, by the words after them, and that could resolve something.
fn free_cargos(text: &str) -> Vec<String> {
    let harmless = ["\"--no-deps\"", "\"--locked\"", "\"--version\"", "\"-V\"", "\"-vV\"", "\"locate-project\"", "\"audit\""];
    let after = text.split("Command::new(\"cargo\")").skip(1);
    after.map(|rest| rest.chars().take(220).collect::<String>()).filter(|rest| !harmless.iter().any(|word| rest.contains(word))).collect()
}

/// A Cargo without `--locked` changes the lockfile when a manifest asks for more, and nobody sees it on a server.
#[test]
fn no_cargo_that_scion_starts_can_change_a_lockfile() {
    let sources = code().into_iter().filter(|(file, _)| file.starts_with("crates/scion-cli/src/") || file.starts_with("crates/scion-ios-deploy/src/"));
    let mut seen = 0;
    for (file, text) in sources {
        seen += text.matches("Command::new(\"cargo\")").count();
        // Two that change one on purpose, one that adds the option itself, and one that asks which Cargo it is.
        let allowed = ["crates/scion-cli/src/lockfile.rs", "crates/scion-cli/src/build_cache.rs"].contains(&file.as_str());
        let free = free_cargos(&text);
        assert!(allowed || free.is_empty(), "{file} starts a Cargo that can change a lockfile: use crate::lockfile::cargo(). It goes on with: {free:?}");
    }
    assert!(seen > 8, "only {seen} were looked at");
    let runner = fs::read_to_string(root().join("crates/scion-cli/src/build_cache.rs")).unwrap();
    assert!(runner.contains("cmd.arg(\"--locked\");"), "ScionCargoRunner::command");
    let xcode = fs::read_to_string(root().join("crates/scion-cli/src/xcode.rs")).unwrap();
    assert!(xcode.contains("cargo rustc --locked --target") && xcode.matches("\ncargo ").count() == 1, "the script that Xcode runs");
    assert_eq!(free_cargos("let c = Command::new(\"cargo\"); c.args([\"build\", \"--release\"])").len(), 1);
}

/// A `target/` that somebody has committed stands in for a locked crate: Cargo takes it for its own work. So what puts an app onto a
/// phone is built where Scion builds.
#[test]
fn an_app_is_compiled_where_scion_builds() {
    let code = code();
    for file in ["hot_dev.rs", "ios_deploy.rs", "android_package.rs", "ship.rs", "dev.rs"] {
        let (_, text) = code.iter().find(|(path, _)| path.ends_with(&format!("scion-cli/src/{file}"))).unwrap();
        let elsewhere: Vec<_> = compiles_elsewhere(text);
        assert!(text.contains("ScionCargoRunner") && elsewhere.is_empty(), "{file} compiles beside the app: {elsewhere:?}");
    }
    assert_eq!(compiles_elsewhere("let mut cmd = crate::lockfile::cargo();\ncmd.arg(\"build\")").len(), 1);
}

/// The plain Cargos of `text` that compile.
fn compiles_elsewhere(text: &str) -> Vec<String> {
    let after = text.split("lockfile::cargo();").skip(1).map(|rest| rest.chars().take(160).collect::<String>());
    after.filter(|rest| ["\"build\"", "\"rustc\"", "\"run\""].iter().any(|word| rest.contains(word))).collect()
}

/// What the text says of numbers and versions is what the code has.
#[test]
fn the_tables_count_what_is_committed() {
    let text = fs::read_to_string(root().join("docs/SUPPLY_CHAIN.md")).unwrap();
    let list = |path: &str| fs::read_to_string(root().join("crates/scion-cli/bundled").join(path)).unwrap().lines().filter(|line| !line.starts_with('#')).count();
    assert!(text.contains(&format!("the SHA-256 of {} files, for macOS, Linux and Windows", list("android-gradle/toolchain.sha256"))));
    assert_eq!(list("android-sdk/packages.sha256"), 6);
    // Every action of CI is named by its commit.
    for (file, text) in code().into_iter().filter(|(file, _)| file.starts_with(".github/")) {
        for line in text.lines().filter_map(|line| line.trim().trim_start_matches("- ").strip_prefix("uses: ")) {
            let commit = line.split_once('@').map(|(_, at)| at.split(' ').next().unwrap_or_default());
            assert!(line.starts_with("./") || commit.is_some_and(|it| it.len() == 40 && it.bytes().all(|b| b.is_ascii_hexdigit())), "{file}: {line}");
        }
    }
}
