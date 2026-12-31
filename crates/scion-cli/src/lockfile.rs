//! `Cargo.lock`: every build holds an app to it, and one command brings it along.
//!
//! A `Cargo.toml` can ask for a crate that the lockfile does not have: a pull request changed the one and not the other.
//! Cargo then picks a version, writes it down and runs the crate's build script, and on a server nobody sees it. So every
//! Cargo that Scion starts for an app comes from [`cargo`], which changes no lockfile, and what fails for that reason says
//! [`refusal`]. What changes a `Cargo.toml` for a good reason ends in [`bring_along`]: `scion new`, `scion new feature`,
//! `scion plugin add`, and `scion lock` for whoever added a crate by hand.
//!
//! Scion also builds packages that it writes itself, around an app: the audit of `scion verify` and the guest of
//! `scion dev`. Without a lockfile Cargo takes the newest version of every crate that day. Those are not the ones the
//! framework is tested with nor the ones an app ships with, and a machine without a network does not have them. Such a
//! package gets its versions from [`fit`].

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A `cargo` that builds what the lockfile has, and changes nothing in it.
pub(crate) fn cargo() -> Command {
    let mut command = Command::new("cargo");
    command.arg("--locked");
    command
}

/// Whether what `cargo` wrote to its standard error says that it would have to change the lockfile.
pub(crate) fn is_stale(stderr: &str) -> bool {
    stderr.contains("because --locked was passed")
}

/// What a command says that did not go on for that reason.
pub(crate) fn refusal(root: &Path) -> String {
    format!(
        "Cargo.lock does not have what a Cargo.toml in {} asks for, and nothing was built. Run `scion lock` there: it brings \
         the lockfile along and shows what comes in. Look at it, and commit both files",
        root.display()
    )
}

/// `failed`, or [`refusal`] if the lockfile is why a Cargo in `dir` failed.
pub(crate) fn why(dir: &Path, failed: String) -> String {
    let ask = |more: &[&str]| cargo().args(["update", "--workspace"]).args(more).current_dir(dir).output().ok();
    // Without a network first. It cannot tell when a crate is new to this computer, and then the registry is asked.
    let asked = ask(&["--offline"]).filter(|out| out.status.success() || is_stale(&text(&out.stderr))).or_else(|| ask(&[]));
    match asked {
        Some(out) if is_stale(&text(&out.stderr)) => refusal(dir),
        _ => failed,
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// What came into a lockfile and what went, one line for each package.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// `rand 0.10.4 (crates.io)`.
    pub added: Vec<String>,
    /// The same of what is gone.
    pub removed: Vec<String>,
}

impl std::fmt::Display for Changes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.added.is_empty() && self.removed.is_empty() {
            return writeln!(f, "Cargo.lock has everything already.");
        }
        writeln!(f, "Cargo.lock: {} came in, {} went. Commit it.", self.added.len(), self.removed.len())?;
        for line in &self.added {
            writeln!(f, "  + {line}")?;
        }
        for line in &self.removed {
            writeln!(f, "  - {line}")?;
        }
        Ok(())
    }
}

/// Brings the lockfile of the project at `dir` along with its manifests, and says what that changed. Nothing that is in it
/// already gets another version. A project without one gets the versions that the framework is tested with.
///
/// # Errors
/// When Cargo cannot resolve the project.
pub fn bring_along(dir: &Path) -> Result<Changes, String> {
    let root = workspace(dir)?;
    let lock = root.join("Cargo.lock");
    let before = fs::read_to_string(&lock).unwrap_or_default();
    if before.is_empty()
        && let Some(versions) = framework(&root).and_then(|checkout| fs::read_to_string(checkout.join("Cargo.lock")).ok())
    {
        fs::write(&lock, versions).map_err(|e| format!("cannot write {}: {e}", lock.display()))?;
    }
    if let Err(error) = resolve(&root) {
        if before.is_empty() {
            let _ = fs::remove_file(&lock);
        }
        return Err(format!("Cargo cannot bring {} along:\n{error}", lock.display()));
    }
    let after = fs::read_to_string(&lock).map_err(|e| format!("cannot read {}: {e}", lock.display()))?;
    Ok(changes(&before, &after))
}

/// [`bring_along`] after a command changed a manifest, in words. The change stands where Cargo could not follow it, and the next
/// build says so too.
pub(crate) fn after_a_change(dir: &Path) -> String {
    match bring_along(dir) {
        Ok(changes) => changes.to_string(),
        Err(why) => format!("Cargo.lock is not brought along, and no build goes on before it is. Run `scion lock`.\n{why}\n"),
    }
}

/// Has Cargo complete the lockfile in `root`, without a network if it can.
fn resolve(root: &Path) -> Result<(), String> {
    let run = |more: &[&str]| -> Result<Output, String> {
        let out = Command::new("cargo").args(["update", "--workspace"]).args(more).current_dir(root).output();
        out.map_err(|e| format!("cannot run cargo: {e}"))
    };
    let offline = run(&["--offline"])?;
    let done = if offline.status.success() { offline } else { run(&[])? };
    if done.status.success() { Ok(()) } else { Err(text(&done.stderr).trim().to_string()) }
}

/// The directory of the workspace that the package or project at `dir` is in.
fn workspace(dir: &Path) -> Result<PathBuf, String> {
    let out = Command::new("cargo").args(["locate-project", "--workspace", "--message-format", "plain"]).current_dir(dir).output();
    let out = out.map_err(|e| format!("cannot run cargo: {e}"))?;
    if !out.status.success() {
        return Err(text(&out.stderr).trim().to_string());
    }
    Path::new(text(&out.stdout).trim()).parent().map(Path::to_path_buf).ok_or_else(|| "cargo names no project".to_string())
}

/// The Scion checkout that a package of the project at `root` depends on by its path.
pub(crate) fn framework(root: &Path) -> Option<PathBuf> {
    let out = Command::new("cargo").args(["metadata", "--no-deps", "--offline", "--format-version", "1"]).current_dir(root).output();
    let metadata: serde_json::Value = out.ok().and_then(|out| serde_json::from_slice(&out.stdout).ok()).unwrap_or_default();
    let packages = metadata["packages"].as_array().into_iter().flatten();
    let mut paths = packages.filter_map(|package| package["dependencies"].as_array()).flatten().filter_map(|it| it["path"].as_str());
    let named = paths.find_map(|path| {
        let checkout = Path::new(path).ancestors().nth(2)?;
        checkout.join("crates/scion-core").is_dir().then(|| checkout.to_path_buf())
    });
    named.or_else(|| crate::framework_lock::patched(root))
}

/// The packages of `after` that `before` does not have, and the other way round.
fn changes(before: &str, after: &str) -> Changes {
    let of = |lock: &str| packages(lock).iter().map(Package::label).collect::<BTreeSet<_>>();
    let (before, after) = (of(before), of(after));
    Changes { added: after.difference(&before).cloned().collect(), removed: before.difference(&after).cloned().collect() }
}

/// Gives the package that Scion wrote to `dir` the versions in `locks`, those of the first that has a crate, and fails if
/// it needs one that none of them has: nobody looked at that one.
pub(crate) fn fit(dir: &Path, locks: &[&Path]) -> Result<(), String> {
    let lock = dir.join("Cargo.lock");
    let versions = joined(locks).ok_or_else(|| format!("there is no Cargo.lock to build with. {}", refusal(dir)))?;
    fs::write(&lock, versions).map_err(|e| format!("cannot write {}: {e}", lock.display()))?;
    resolve(dir).map_err(|e| format!("Cargo cannot resolve {}:\n{e}", dir.display()))?;
    let known: Vec<Package> = locks.iter().filter_map(|file| fs::read_to_string(file).ok()).flat_map(|text| packages(&text)).collect();
    let strangers = |lock: &Path| -> Result<Vec<Package>, String> {
        let made = fs::read_to_string(lock).map_err(|e| format!("cannot read {}: {e}", lock.display()))?;
        let is_known = |package: &Package| package.source.is_empty() || known.iter().any(|it| it.about == package.about);
        Ok(packages(&made).into_iter().filter(|package| !is_known(package)).collect())
    };
    // The first file can have an older version than a package of the second allows, and then Cargo took the newest.
    for package in strangers(&lock)? {
        if let Some(wanted) = known.iter().rev().find(|it| it.stands_for(&package.name, &package.version)) {
            let spec = format!("{}@{}", package.name, package.version);
            let _ = Command::new("cargo").args(["update", "--offline", "--quiet", &spec, "--precise", &wanted.version]).current_dir(dir).output();
        }
    }
    let left = strangers(&lock)?;
    if left.is_empty() {
        return Ok(());
    }
    let names: Vec<String> = left.iter().map(Package::label).collect();
    Err(format!("no Cargo.lock that was committed has {}. Run `scion lock` in the app, look at what it shows, and commit it", names.join(", ")))
}

/// Fails if `features` bring a crate into the build of `package` that its lockfile does not have. Cargo builds one that a
/// feature of a *dependency* turns on, such as `scion/hot-reload`, without a word and without the lockfile.
pub(crate) fn require_features(root: &Path, package: &str, features: &str, target: &str) -> Result<(), String> {
    if !features.contains('/') {
        return Ok(());
    }
    let ask = |more: &[&str]| {
        let mut command = cargo();
        command.args(["metadata", "--format-version", "1", "--filter-platform", target, "--features", features]).args(more).current_dir(root);
        command.output().map_err(|e| format!("cannot run cargo: {e}"))
    };
    let offline = ask(&["--offline"])?;
    let out = if offline.status.success() { offline } else { ask(&[])? };
    let stderr = text(&out.stderr);
    if !out.status.success() {
        return Err(if is_stale(&stderr) { refusal(root) } else { format!("cargo metadata failed:\n{stderr}") });
    }
    let metadata: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
    let lock = metadata["workspace_root"].as_str().map(|root| Path::new(root).join("Cargo.lock")).ok_or("cargo metadata names no workspace")?;
    let known = packages(&fs::read_to_string(&lock).map_err(|e| format!("cannot read {}: {e}", lock.display()))?);
    let missing: Vec<String> = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|it| !it["source"].is_null())
        .filter(|it| !known.iter().any(|has| it["name"] == has.name.as_str() && it["version"] == has.version.as_str()))
        .map(|it| format!("{} {}", it["name"].as_str().unwrap_or_default(), it["version"].as_str().unwrap_or_default()))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let (_, name) = features.split_once('/').unwrap_or_default();
    Err(format!(
        "this build turns on `{features}`, which brings {} that Cargo.lock does not have ({}{}). Write `{name} = [\"{features}\"]` under \
         [features] of {package}'s Cargo.toml, run `scion lock`, and commit both files",
        if missing.len() == 1 { "a crate".to_string() } else { format!("{} crates", missing.len()) },
        missing.iter().take(5).cloned().collect::<Vec<_>>().join(", "),
        if missing.len() > 5 { ", .." } else { "" }
    ))
}

/// How many new crates are asked about. More than that is a new app, and nobody reads a list of them.
const ASKED: usize = 25;

/// What crates.io says of `crates`, each `<name> <version>`: one line of JSON for each that answered. Without a network, none.
fn ask(crates: &[&str]) -> String {
    if crates.is_empty() || crates.len() > ASKED {
        return String::new();
    }
    let addresses: String = crates.iter().map(|it| format!("url = \"https://crates.io/api/v1/crates/{}\"\n", it.replace(' ', "/"))).collect();
    let mut curl = Command::new("curl");
    // crates.io answers nobody without a name.
    curl.args(["-sS", "--proto", "=https", "--max-time", "20", "-A", "scion-cli", "-w", "\\n", "-K", "-"]);
    curl.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let asked = curl.spawn().and_then(|mut curl| {
        std::io::Write::write_all(&mut curl.stdin.take().ok_or_else(|| std::io::Error::other("no stdin"))?, addresses.as_bytes())?;
        curl.wait_with_output()
    });
    asked.map(|out| text(&out.stdout)).unwrap_or_default()
}

/// The crates of the project at `dir` that run code on this computer while they are built, as `<name> <version>`.
fn runs_when_built(dir: &Path) -> BTreeSet<String> {
    let out = cargo().args(["metadata", "--format-version", "1"]).current_dir(dir).output();
    let metadata: serde_json::Value = out.ok().and_then(|out| serde_json::from_slice(&out.stdout).ok()).unwrap_or_default();
    let packages = metadata["packages"].as_array().cloned().unwrap_or_default();
    let runs = |package: &&serde_json::Value| {
        let kinds = package["targets"].as_array().into_iter().flatten().filter_map(|target| target["kind"].as_array()).flatten();
        kinds.into_iter().any(|kind| kind == "custom-build" || kind == "proc-macro")
    };
    let name = |package: &serde_json::Value| format!("{} {}", package["name"].as_str().unwrap_or_default(), package["version"].as_str().unwrap_or_default());
    packages.iter().filter(runs).map(name).collect()
}

/// `crates` in words that a person can judge.
fn described(crates: &[&str], answers: &str, running: &BTreeSet<String>) -> Vec<String> {
    let answers: Vec<serde_json::Value> = answers.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
    let about = |it: &&str| {
        let (name, number) = it.split_once(' ').unwrap_or((it, ""));
        let version = answers.iter().map(|answer| &answer["version"]).find(|version| version["crate"] == name && version["num"] == number);
        let who = version.and_then(|version| version["published_by"]["login"].as_str()).unwrap_or("somebody crates.io does not name");
        let when = version.and_then(|version| version["created_at"].as_str()).and_then(|at| at.get(..10));
        let runs = if running.contains(*it) { ", runs code while it is built" } else { "" };
        match when {
            Some(when) => format!("{it}: published by {who} on {when}{runs}"),
            None => format!("{it}: crates.io was not reached{runs}"),
        }
    };
    let shown = if crates.len() > ASKED { &[] } else { crates };
    shown.iter().map(about).collect()
}

/// `scion lock`. With `--check` it changes nothing and says whether the framework is the one that the app names; with `--store` that is
/// an error, as it is for `scion ship`. The build phase of a project for Xcode asks it.
///
/// # Errors
/// When the arguments are wrong, or Cargo cannot resolve the project.
pub fn run(args: &[String]) -> Result<(), String> {
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    let dir = args.iter().position(|arg| arg == "--dir").and_then(|at| args.get(at + 1)).map_or_else(|| PathBuf::from("."), PathBuf::from);
    if has("--check") {
        return match crate::framework_lock::difference(&dir)? {
            Some(difference) if has("--store") => Err(difference),
            said => {
                said.iter().for_each(|said| println!("warning: {said}"));
                Ok(())
            }
        };
    }
    if has("--store") {
        return Err("--store belongs to `scion lock --check`".to_string());
    }
    let changes = bring_along(&dir)?;
    print!("{changes}");
    let new: Vec<&str> = changes.added.iter().filter_map(|line| line.strip_suffix(" (crates.io)")).collect();
    for line in described(&new, &ask(&new), &runs_when_built(&dir)) {
        println!("    {line}");
    }
    print!("{}", crate::framework_lock::take_over(&dir)?);
    Ok(())
}

/// One `[[package]]` of a lockfile.
struct Package {
    name: String,
    version: String,
    /// Where it comes from, and nothing for a package of the project.
    source: String,
    /// Its lines up to `dependencies`: name, version, source, checksum.
    about: String,
    /// Name and version of each package it builds against.
    needs: Vec<(String, String)>,
}

impl Package {
    /// `rand 0.10.4 (crates.io)`.
    fn label(&self) -> String {
        let from = match self.source.as_str() {
            "" => "in this project",
            "registry+https://github.com/rust-lang/crates.io-index" => "crates.io",
            other => other,
        };
        format!("{} {} ({from})", self.name, self.version)
    }

    /// Whether Cargo builds this one where `version` of `name` was asked for: it takes one of all compatible versions.
    fn stands_for(&self, name: &str, version: &str) -> bool {
        self.name == name && range(&self.version) == range(version)
    }
}

/// The part of a version that compatible ones have in common: up to its first number that is not 0.
fn range(version: &str) -> &str {
    let mut end = 0;
    for number in version.split(['.', '-', '+']).take(3) {
        end += number.len() + 1;
        if number != "0" {
            break;
        }
    }
    &version[..version.len().min(end - 1)]
}

/// The packages in the text of a lockfile. It names a version it builds against only where it has several.
fn packages(lock: &str) -> Vec<Package> {
    let quoted = |line: &str| line.split('"').nth(1).unwrap_or_default().to_string();
    let field = |block: &str, key: &str| block.lines().find(|line| line.starts_with(key)).map(quoted);
    let blocks = lock.split("\n\n").map(str::trim).filter(|block| block.starts_with("[[package]]"));
    let mut found: Vec<Package> = blocks
        .filter_map(|block| {
            let (about, needs) = block.split_once("\ndependencies = [").unwrap_or((block, ""));
            let needs = needs.lines().filter(|line| line.starts_with(" \"")).map(|line| {
                let need = quoted(line);
                let mut words = need.split(' ').map(str::to_string);
                (words.next().unwrap_or_default(), words.next().unwrap_or_default())
            });
            let source = field(about, "source = ").unwrap_or_default();
            Some(Package { name: field(block, "name = ")?, version: field(block, "version = ")?, source, about: about.to_string(), needs: needs.collect() })
        })
        .collect();
    let versions: Vec<_> = found.iter().map(|package| (package.name.clone(), package.version.clone())).collect();
    for (name, version) in found.iter_mut().flat_map(|package| &mut package.needs).filter(|(_, version)| version.is_empty()) {
        *version = versions.iter().find(|(named, _)| named == name).map(|(_, version)| version.clone()).unwrap_or_default();
    }
    found
}

/// The lockfiles `files` as one, or `None` when there is none to read. Of compatible versions of a crate it has that of the
/// first file with one, and everything that builds against the crate names that. Cargo drops what nothing needs.
pub(crate) fn joined(files: &[&Path]) -> Option<String> {
    let mut lock = None;
    let mut chosen: Vec<Package> = Vec::new();
    for text in files.iter().filter_map(|file| fs::read_to_string(file).ok()) {
        let text = text.replace("\r\n", "\n");
        // The comment and the format version stand before the first package.
        let head = text.split("[[package]]").next().unwrap_or_default();
        lock.get_or_insert_with(|| format!("{}\n", head.trim_end()));
        let earlier = chosen.len();
        for package in packages(&text) {
            if !chosen[..earlier].iter().any(|taken| taken.stands_for(&package.name, &package.version)) {
                chosen.push(package);
            }
        }
    }
    let mut lock = lock?;
    for package in &chosen {
        let _ = write!(lock, "\n{}\n", package.about);
        if !package.needs.is_empty() {
            lock.push_str("dependencies = [\n");
            for (name, version) in &package.needs {
                let taken = chosen.iter().find(|taken| taken.stands_for(name, version)).map_or(version, |taken| &taken.version);
                let _ = writeln!(lock, " \"{name} {taken}\",");
            }
            lock.push_str("]\n");
        }
    }
    Some(lock)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `name version` and what it needs, as a lockfile has them, and a patch that nothing uses.
    fn lock(packages: &[(&str, &[&str])]) -> String {
        let block = |(package, needs): &(&str, &[&str])| {
            let (name, version) = package.split_once(' ').unwrap();
            let needs: String = needs.iter().map(|need| format!(" \"{need}\",\n")).collect();
            let needs = if needs.is_empty() { needs } else { format!("dependencies = [\n{needs}]\n") };
            format!("\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n{needs}")
        };
        format!("version = 4\n{}", packages.iter().map(block).collect::<String>())
    }

    #[test]
    fn of_compatible_versions_the_first_file_has_the_one_that_counts() {
        let dir = std::env::temp_dir().join(format!("scion-lockfile-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (app, framework, none) = (dir.join("app.lock"), dir.join("framework.lock"), dir.join("none.lock"));
        // The app has one `rand`, so it does not say which; the framework has two and an older one of the app's.
        let unused = "\n[[patch.unused]]\nname = \"left\"\nversion = \"1.0.0\"\n";
        fs::write(&app, lock(&[("app 0.1.0", &["rand", "serde"]), ("rand 0.10.4", &[]), ("serde 1.0.2", &[])]) + unused).unwrap();
        let cli = lock(&[("cli 0.1.0", &["rand 0.10.1", "rand 0.9.5", "serde"]), ("rand 0.9.5", &["serde"]), ("rand 0.10.1", &[]), ("serde 1.9.0", &[])]);
        fs::write(&framework, cli.replace('\n', "\r\n")).unwrap();
        assert_eq!(
            joined(&[&none, &app, &framework]).unwrap(),
            lock(&[
                ("app 0.1.0", &["rand 0.10.4", "serde 1.0.2"]),
                ("rand 0.10.4", &[]),
                ("serde 1.0.2", &[]),
                ("cli 0.1.0", &["rand 0.10.4", "rand 0.9.5", "serde 1.0.2"]),
                ("rand 0.9.5", &["serde 1.0.2"]),
            ])
        );
        assert_eq!(joined(&[&none]), None);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A project with a path dependency, whose manifest asks for more than its lockfile has.
    struct Project(crate::ship::TempDirGuard);

    impl Project {
        fn new() -> Self {
            let project = Self(crate::ship::TempDirGuard::new("lockfile").unwrap());
            project.write("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n\n[dependencies]\n");
            project.write("app/src/lib.rs", "");
            project.write("extra/Cargo.toml", "[package]\nname = \"extra\"\nversion = \"0.2.0\"\nedition = \"2024\"\n\n[workspace]\n");
            project.write("extra/src/lib.rs", "");
            project
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn app(&self) -> PathBuf {
            self.0.path().join("app")
        }

        fn ask_for_more(&self) {
            let manifest = fs::read_to_string(self.app().join("Cargo.toml")).unwrap();
            self.write("app/Cargo.toml", &format!("{manifest}extra = {{ path = \"../extra\" }}\n"));
        }
    }

    #[test]
    fn a_manifest_that_asks_for_more_is_refused_until_the_lockfile_is_brought_along() {
        let project = Project::new();
        let app = project.app();
        let metadata = || cargo().args(["metadata", "--offline", "--format-version", "1"]).current_dir(&app).output().unwrap();
        // None at all is no permission either.
        assert!(is_stale(&text(&metadata().stderr)) && !app.join("Cargo.lock").exists());
        assert!(why(&app, "it failed".into()).contains("Run `scion lock`"));
        let first = bring_along(&app).unwrap();
        assert_eq!((first.added, first.removed), (vec!["app 0.1.0 (in this project)".to_string()], Vec::new()));
        assert!(metadata().status.success());
        assert_eq!(why(&app, "it failed".into()), "it failed", "the lockfile is not why");

        project.ask_for_more();
        let before = fs::read_to_string(app.join("Cargo.lock")).unwrap();
        assert!(is_stale(&text(&metadata().stderr)));
        assert_eq!(fs::read_to_string(app.join("Cargo.lock")).unwrap(), before, "it was changed all the same");
        let refused = why(&app, "it failed".into());
        assert!(refused.contains("Cargo.lock does not have") && refused.contains("scion lock") && !refused.contains('\n'), "{refused}");
        let changes = bring_along(&app).unwrap();
        assert_eq!(changes.to_string(), "Cargo.lock: 1 came in, 0 went. Commit it.\n  + extra 0.2.0 (in this project)\n");
        assert!(metadata().status.success());
        assert_eq!(bring_along(&app).unwrap().to_string(), "Cargo.lock has everything already.\n");
    }

    /// `itoa` stands for any crate: it is in the lockfile of this repository, so it is on every computer that builds it.
    #[test]
    fn a_feature_on_the_command_line_brings_nothing_that_is_not_locked() {
        let project = Project::new();
        let app = project.app();
        let optional = "[dependencies]\nitoa = { version = \"1\", optional = true }\n\n[features]\nhot = [\"dep:itoa\"]\n";
        project.write("extra/Cargo.toml", &format!("[package]\nname = \"extra\"\nversion = \"0.2.0\"\nedition = \"2024\"\n\n[workspace]\n\n{optional}"));
        project.ask_for_more();
        bring_along(&app).unwrap();
        let host = "aarch64-apple-darwin";
        // Cargo itself has nothing against it.
        let built = cargo().args(["metadata", "--offline", "--format-version", "1", "--features", "extra/hot"]).current_dir(&app).output().unwrap();
        assert!(built.status.success() && text(&built.stdout).contains("\"name\":\"itoa\""), "{}", text(&built.stderr));
        let error = require_features(&app, "app", "extra/hot", host).unwrap_err();
        assert!(error.contains("a crate that Cargo.lock does not have (itoa 1.") && error.contains("`hot = [\"extra/hot\"]`") && error.contains("scion lock"), "{error}");
        // Done as it says.
        let manifest = fs::read_to_string(app.join("Cargo.toml")).unwrap();
        project.write("app/Cargo.toml", &format!("{manifest}\n[features]\nhot = [\"extra/hot\"]\n"));
        let changes = bring_along(&app).unwrap();
        assert!(changes.added.len() == 1 && changes.added[0].starts_with("itoa 1.") && changes.added[0].ends_with("(crates.io)"), "{changes:?}");
        assert_eq!(require_features(&app, "app", "extra/hot", host), Ok(()));
        assert_eq!(require_features(&app, "app", "hot", host), Ok(()), "a feature of the app is in its lockfile");
    }

    /// What Scion writes around an app is built from the lockfiles that somebody committed, and from nothing else.
    #[test]
    fn a_package_around_an_app_gets_no_crate_that_nobody_committed() {
        let project = Project::new();
        project.write("around/src/lib.rs", "");
        let around = |needs: &str| project.write("around/Cargo.toml", &format!("[package]\nname = \"around\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[workspace]\n\n[dependencies]\n{needs}"));
        let framework = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
        bring_along(&project.app()).unwrap();
        let (dir, own) = (project.0.path().join("around"), project.app().join("Cargo.lock"));
        around("app = { path = \"../app\" }\nitoa = \"1\"\n");
        assert_eq!(fit(&dir, &[&own, &framework]), Ok(()));
        assert!(cargo().args(["metadata", "--offline", "--format-version", "1"]).current_dir(&dir).output().unwrap().status.success());
        let error = fit(&dir, &[&own]).unwrap_err();
        assert!(error.contains("no Cargo.lock that was committed has itoa 1.") && error.contains("scion lock"), "{error}");
        assert!(fit(&dir, &[&project.0.path().join("none")]).unwrap_err().contains("no Cargo.lock to build with"));
    }

    #[test]
    fn a_new_crate_is_described_for_a_person() {
        let answers = "{\"version\":{\"crate\":\"rand\",\"num\":\"0.10.4\",\"created_at\":\"2026-11-02T10:00:00Z\",\"published_by\":{\"login\":\"ada\"}}}\n\
                       {\"version\":{\"crate\":\"old\",\"num\":\"1.0.0\",\"created_at\":\"2015-01-02T10:00:00Z\",\"published_by\":null}}\nno json\n";
        let running = BTreeSet::from(["rand 0.10.4".to_string()]);
        assert_eq!(
            described(&["rand 0.10.4", "old 1.0.0", "lost 0.1.0"], answers, &running),
            [
                "rand 0.10.4: published by ada on 2026-11-02, runs code while it is built",
                "old 1.0.0: published by somebody crates.io does not name on 2015-01-02",
                "lost 0.1.0: crates.io was not reached",
            ]
        );
    }

    #[test]
    fn compatible_versions_have_a_range_in_common() {
        let ranges = ["1.2.3", "0.22.4", "0.0.3", "0.0.0", "2.0.0-rc.1", "0.4.1+wasi-0.2.4", "12"].map(range);
        assert_eq!(ranges, ["1", "0.22", "0.0.3", "0.0.0", "2", "0.4", "12"]);
    }
}
