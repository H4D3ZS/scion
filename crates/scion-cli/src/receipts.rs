//! Test receipts: proof that a named test ran, on which commit, and what it said.
//!
//! `scion knowledge receipt "<citation>"` builds the command itself from the citation, runs it and
//! stores what the test harness reported in `~/.scion/receipts/`. `scion knowledge record` accepts a
//! `resolved` entry only when each `module::test` it cites has a passing receipt for the current
//! commit. Nothing typed into a draft counts, and neither does a pass beside a failure of the same test on
//! the same commit ([`Standing::Inconclusive`]).
//!
//! Each receipt is sealed with a random key kept beside it. The seal stops a hand-written receipt;
//! it does not stop somebody who reads the key.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::build_lock;
use crate::diagnose::{mask_secrets, names_a_secret};
use crate::go::sha256_hex;
use crate::incidents::{now_unix, write_json};
use crate::knowledge::TestIndex;
use crate::paths::scion_home;
use crate::sdlc;

const USAGE: &str = "usage: scion knowledge receipt \"<module::test_name>\"... [--features <list>] [--root <dir>] [--json]
Runs each test on the current commit and stores what the harness reported. `STORY-0001/C1` instead of a test stands for the one
that criterion names, `STORY-0001` for all of its criteria and `REL-0001` for those of every story in the release. Such a
receipt is of the files as they are, committed or not.";

/// What happened to a cited test.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// It ran and passed, and Cargo succeeded.
    Passed,
    /// It ran and failed.
    Failed,
    /// It did not run: no test matched, it is ignored, or the build failed.
    NotRun,
}

/// What every receipt of one test on one commit says together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Every run that said anything passed. The newest one.
    Passed(Receipt),
    /// It ran and never passed. The newest failure.
    Failed(Receipt),
    /// It passed and it failed on the same source, so neither run settles it. Running it again until it
    /// passes does not change that: only another commit does.
    Inconclusive {
        /// The newest run that passed.
        passed: Box<Receipt>,
        /// The newest run that failed.
        failed: Box<Receipt>,
    },
    /// No run here says anything: there is none, it had uncommitted changes, or the test did not run.
    NotExecuted,
}

/// One result line of the test harness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TestResult {
    Ok,
    Failed,
    Ignored,
}

/// One finished `cargo test`.
#[derive(Clone, Debug)]
pub(crate) struct TestRun {
    pub(crate) command: Vec<String>,
    pub(crate) exit_code: Option<i32>,
    /// Every test the harness named, in order.
    pub(crate) results: Vec<(String, TestResult)>,
    pub(crate) filtered_out: u64,
    /// Both output streams, credentials masked.
    pub(crate) log: String,
}

impl TestRun {
    pub(crate) fn count(&self, result: TestResult) -> usize {
        self.results.iter().filter(|(_, r)| *r == result).count()
    }
}

/// A cited test after it was run.
#[derive(Clone, Debug)]
pub(crate) struct CitedRun {
    /// Repository-relative source file of the test.
    pub(crate) file: String,
    pub(crate) outcome: Outcome,
    pub(crate) run: TestRun,
}

/// The machine-made record of one test run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    /// Version of this file format.
    pub schema_version: u32,
    /// The citation, as `module::test_name`.
    pub test: String,
    /// Source file that holds the test.
    pub file: String,
    /// The commit that was checked out.
    pub commit: String,
    /// Whether anything was uncommitted before or after the run.
    pub dirty: bool,
    /// The command, as run from the root of the repository.
    pub command: Vec<String>,
    /// Its exit status, or `None` when a signal ended it.
    pub exit_code: Option<i32>,
    /// What happened to the cited test.
    pub outcome: Outcome,
    /// Tests that passed in this run.
    pub passed: usize,
    /// Tests that failed in this run.
    pub failed: usize,
    /// Tests that were skipped in this run.
    pub ignored: usize,
    /// Tests the name filter excluded.
    pub filtered_out: u64,
    /// SHA-256 of the masked log stored beside the receipt.
    pub log_sha256: String,
    /// When it ran, in seconds since the Unix epoch.
    pub recorded_unix: u64,
    /// The program that made it.
    pub tool: String,
    /// The hash of the criterion it was run for, in the words it had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub criterion: Option<String>,
    /// The source it ran on, if it was run for a criterion and nothing was changed meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Vec<String>>,
    /// See the [module docs](self).
    pub seal: String,
}

/// The `module::test_name` part of a citation, without the prose after it.
pub(crate) fn cited_path(cited: &str) -> &str {
    cited.split_whitespace().next().unwrap_or_default().trim_matches('`').trim_end_matches([',', ';', '.'])
}

/// Runs git on the repository at `root`, without its hooks.
pub(crate) fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root).args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false"]).args(args);
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_EXTERNAL_DIFF"] {
        cmd.env_remove(name);
    }
    let out = cmd.output().map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let sub = args.first().copied().unwrap_or_default();
        Err(format!("git {sub}: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

fn head(root: &Path) -> Result<String, String> {
    git(root, &["rev-parse", "--verify", "HEAD^{commit}"]).map(|s| s.trim().to_string())
}

fn is_dirty(root: &Path) -> Result<bool, String> {
    git(root, &["status", "--porcelain"]).map(|s| !s.trim().is_empty())
}

/// The nearest directory at or above `file` whose `Cargo.toml` describes a package.
pub(crate) fn package_dir(root: &Path, file: &str) -> Option<PathBuf> {
    let path = root.join(file);
    path.ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(root))
        .find(|dir| crate::doctor::package_name(dir).is_some())
        .map(Path::to_path_buf)
}

/// Runs a Cargo subcommand for the package at `dir`, a directory in `root`, under the build lock. Credentials in the
/// environment and settings that change the harness output are withheld from it.
pub(crate) fn run_cargo(root: &Path, dir: &Path, sub: &str, args: &[String]) -> Result<TestRun, String> {
    let _lock = build_lock::hold(dir, None, "scion knowledge").map_err(|e| e.to_string())?;
    let mut cmd = ScionCargoRunner::detect(BuildKind::Host, dir).command();
    cmd.arg(sub).arg("--manifest-path").arg(dir.join("Cargo.toml")).args(args).current_dir(dir);
    cmd.env("CARGO_TERM_COLOR", "never");
    for (name, _) in std::env::vars_os() {
        let text = name.to_string_lossy();
        if text.starts_with("RUST_TEST_") || (names_a_secret(&text) && text != build_lock::TOKEN_ENV) {
            cmd.env_remove(&name);
        }
    }
    let manifest = dir.strip_prefix(root).unwrap_or(dir).join("Cargo.toml").to_string_lossy().into_owned();
    let mut command: Vec<String> = ["cargo", sub, "--manifest-path", &manifest].map(str::to_string).to_vec();
    command.extend(args.iter().cloned());
    let out = build_lock::output(&mut cmd).map_err(|e| format!("cargo {sub}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let (results, filtered_out) = parse_harness(&stdout);
    Ok(TestRun {
        command,
        exit_code: out.status.code(),
        results,
        filtered_out,
        log: mask_secrets(&format!("{stdout}{}", String::from_utf8_lossy(&out.stderr))),
    })
}

/// Reads the result lines of the standard test harness. What a failing test printed comes after
/// `failures:` and is skipped.
fn parse_harness(stdout: &str) -> (Vec<(String, TestResult)>, u64) {
    let (mut results, mut filtered, mut listing) = (Vec::new(), 0, false);
    for line in stdout.lines() {
        if line.starts_with("running ") && (line.ends_with(" tests") || line.ends_with(" test")) {
            listing = true;
        } else if line == "failures:" {
            listing = false;
        } else if let Some(summary) = line.strip_prefix("test result: ") {
            listing = false;
            let count = summary.split("; ").find_map(|part| part.strip_suffix(" filtered out"));
            filtered += count.and_then(|n| n.trim().parse::<u64>().ok()).unwrap_or(0);
        } else if listing && let Some((name, result)) = line.strip_prefix("test ").and_then(|l| l.rsplit_once(" ... ")) {
            let result = match result {
                "ok" => TestResult::Ok,
                "FAILED" => TestResult::Failed,
                r if r.starts_with("ignored") => TestResult::Ignored,
                _ => continue,
            };
            let name = name.strip_suffix(" - should panic").unwrap_or(name);
            results.push((name.to_string(), result));
        }
    }
    (results, filtered)
}

/// Finds the test a citation names and runs it.
///
/// # Errors
/// When the citation names no test, or Cargo cannot be started. A failed build is not an error: the
/// outcome is [`Outcome::NotRun`].
pub(crate) fn run_cited(root: &Path, tests: &TestIndex, cited: &str, features: Option<&str>) -> Result<CitedRun, String> {
    let path = cited_path(cited);
    let file = tests.resolve(path, root)?;
    let name = path.rsplit("::").next().filter(|_| path.contains("::"));
    let name = name.ok_or_else(|| format!("`{path}` names a file; a receipt needs `module::test_name`"))?;
    let dir = package_dir(root, &file).ok_or_else(|| format!("{file} belongs to no Cargo package"))?;
    let full = root.join(&file);
    let inside = full.strip_prefix(&dir).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
    let stem = inside.rsplit('/').next().unwrap_or_default().trim_end_matches(".rs").to_string();

    let mut args: Vec<String> = match inside.strip_prefix("tests/") {
        Some(rest) => {
            let target = rest.split('/').next().unwrap_or_default().trim_end_matches(".rs");
            vec!["--test".to_string(), target.to_string()]
        }
        None if inside.starts_with("src/bin/") || inside == "src/main.rs" || !dir.join("src/lib.rs").exists() => {
            vec!["--bins".to_string()]
        }
        None => vec!["--lib".to_string()],
    };
    if let Some(features) = features {
        args.extend(["--features".to_string(), features.to_string()]);
    }
    args.extend(["--".to_string(), name.to_string()]);
    let run = run_cargo(root, &dir, "test", &args)?;

    let named: Vec<&(String, TestResult)> =
        run.results.iter().filter(|(test, _)| test.rsplit("::").next() == Some(name)).collect();
    // Two modules can hold tests of one name; the cited file decides. Where another file of the package has one too, the
    // module has to be the whole way to the cited file: the cited test can be left out of this build, and its namesake not.
    let others = tests.files_with(name).iter().filter(|other| **other != file && package_dir(root, other).as_ref() == Some(&dir)).count();
    let way = inside.trim_start_matches("src/").trim_end_matches(".rs").trim_end_matches("/mod").replace('/', "::");
    let is_root = inside.starts_with("tests/") || ["src/lib.rs", "src/main.rs"].contains(&inside.as_str()) || inside.starts_with("src/bin/");
    let text = fs::read_to_string(&full).unwrap_or_default();
    let is_cited = |test: &str| match (others, is_root) {
        (0, _) => test.split("::").any(|part| part == stem),
        // A root has the tests that stand in it, by themselves or in a `mod tests { .. }`, and none of a module in a file.
        (_, true) => test.split_once("::").is_none_or(|(module, _)| text.contains(&format!("mod {module} {{"))),
        (_, false) => test.starts_with(&format!("{way}::")),
    };
    let in_file: Vec<TestResult> = named.iter().filter(|(test, _)| is_cited(test)).map(|(_, r)| *r).collect();
    let matched = match (in_file.is_empty(), named.as_slice()) {
        (false, _) => in_file,
        (true, [only]) if others == 0 => vec![only.1],
        (true, _) => Vec::new(),
    };
    let outcome = if matched.contains(&TestResult::Failed) {
        Outcome::Failed
    } else if !matched.is_empty() && matched.iter().all(|r| *r == TestResult::Ok) && run.exit_code == Some(0) {
        Outcome::Passed
    } else {
        Outcome::NotRun
    };
    Ok(CitedRun { file, outcome, run })
}

/// A directory of receipts and the key that seals them.
#[derive(Clone, Debug)]
pub struct ReceiptStore {
    dir: PathBuf,
}

impl Default for ReceiptStore {
    fn default() -> Self {
        Self::at(scion_home().join("receipts"))
    }
}

impl ReceiptStore {
    /// A store in `dir`, which is created when first written.
    pub fn at(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Runs the cited test on the current commit of the repository at `root` and stores a receipt,
    /// whatever the outcome.
    ///
    /// # Errors
    /// When `root` is not a git checkout, no such test exists, or the receipt cannot be written.
    pub fn issue(&self, root: &Path, cited: &str, features: Option<&str>) -> Result<Receipt, String> {
        self.issue_for(root, cited, features, None)
    }

    /// The same for the criterion with that hash. It is of the files as they are, so it needs no commit.
    fn issue_for(&self, root: &Path, cited: &str, features: Option<&str>, criterion: Option<&str>) -> Result<Receipt, String> {
        let root = &root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
        let source = criterion.map(|_| sdlc::source(root)).transpose()?;
        let commit = if criterion.is_some() { head(root).unwrap_or_default() } else { head(root)? };
        let dirty_before = is_dirty(root)?;
        let cited_run = run_cited(root, &TestIndex::scan(root), cited, features)?;
        let run = &cited_run.run;
        let mut receipt = Receipt {
            schema_version: 1,
            test: cited_path(cited).to_string(),
            file: cited_run.file.clone(),
            dirty: dirty_before || is_dirty(root)? || head(root).unwrap_or_default() != commit,
            commit,
            command: run.command.clone(),
            exit_code: run.exit_code,
            outcome: cited_run.outcome,
            passed: run.count(TestResult::Ok),
            failed: run.count(TestResult::Failed),
            ignored: run.count(TestResult::Ignored),
            filtered_out: run.filtered_out,
            log_sha256: sha256_hex(run.log.as_bytes()),
            recorded_unix: now_unix(),
            tool: format!("scion {}", env!("CARGO_PKG_VERSION")),
            criterion: criterion.map(str::to_string),
            source: source.filter(|before| sdlc::source(root).as_ref() == Ok(before)),
            seal: String::new(),
        };
        receipt.seal = self.seal(&receipt)?;
        let name = format!("{}-{}", &receipt.seal[..12], receipt.recorded_unix);
        write_json(&self.dir.join(format!("{name}.json")), &receipt)?;
        fs::write(self.dir.join(format!("{name}.log")), &run.log).map_err(|e| format!("write the log: {e}"))?;
        Ok(receipt)
    }

    /// What the receipts of `cited` for `commit` say together. Those of a tree with uncommitted changes are
    /// about another source, and those not sealed here are about nothing.
    pub fn standing(&self, cited: &str, commit: &str) -> Standing {
        let files = fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|e| e.path());
        let (mut passed, mut failed): (Option<Receipt>, Option<Receipt>) = (None, None);
        for receipt in files
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .filter_map(|p| serde_json::from_slice::<Receipt>(&fs::read(p).ok()?).ok())
            .filter(|r| r.test == cited_path(cited) && r.commit == commit && !r.dirty)
            .filter(|r| self.is_sealed(r))
        {
            let newest = match receipt.outcome {
                Outcome::Passed if receipt.exit_code == Some(0) && receipt.passed > 0 => &mut passed,
                Outcome::Failed => &mut failed,
                _ => continue,
            };
            if newest.as_ref().is_none_or(|kept| receipt.recorded_unix >= kept.recorded_unix) {
                *newest = Some(receipt);
            }
        }
        match (passed, failed) {
            (Some(passed), Some(failed)) => Standing::Inconclusive { passed: Box::new(passed), failed: Box::new(failed) },
            (Some(passed), None) => Standing::Passed(passed),
            (None, Some(failed)) => Standing::Failed(failed),
            (None, None) => Standing::NotExecuted,
        }
    }

    /// Every receipt that was made here for a criterion.
    pub(crate) fn of_criteria(&self) -> Vec<Receipt> {
        let files = fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|entry| entry.path());
        let receipts = files.filter(|path| path.extension().is_some_and(|x| x == "json"));
        let receipts = receipts.filter_map(|path| serde_json::from_slice::<Receipt>(&fs::read(path).ok()?).ok());
        receipts.filter(|receipt| receipt.criterion.is_some() && self.is_sealed(receipt)).collect()
    }

    /// Why no test of `receipt` ran: what Cargo said was wrong. None when the harness ran.
    fn why_not_built(&self, receipt: &Receipt) -> Option<String> {
        if receipt.outcome != Outcome::NotRun || receipt.exit_code == Some(0) {
            return None;
        }
        let name = format!("{}-{}.log", receipt.seal.get(..12)?, receipt.recorded_unix);
        let log = fs::read_to_string(self.dir.join(name)).unwrap_or_default();
        Some(log.lines().filter(|line| line.starts_with("error")).take(3).collect::<Vec<_>>().join("\n"))
    }

    /// The newest passing receipt of `cited` for `commit`, if no run of it on that commit failed.
    pub fn passing(&self, cited: &str, commit: &str) -> Option<Receipt> {
        match self.standing(cited, commit) {
            Standing::Passed(receipt) => Some(receipt),
            _ => None,
        }
    }

    /// Whether this store made `receipt` and nothing in it was changed.
    pub fn is_sealed(&self, receipt: &Receipt) -> bool {
        let blank = Receipt { seal: String::new(), ..receipt.clone() };
        self.dir.join("key").exists() && self.seal(&blank).is_ok_and(|seal| seal == receipt.seal)
    }

    /// The seal of `value`, keyed so that it cannot be computed from the contents alone.
    pub(crate) fn seal<T: Serialize>(&self, value: &T) -> Result<String, String> {
        let text = serde_json::to_string(value).map_err(|e| e.to_string())?;
        let key = self.key()?;
        Ok(sha256_hex(format!("{key}{}", sha256_hex(format!("{key}{text}").as_bytes())).as_bytes()))
    }

    fn key(&self) -> Result<String, String> {
        let path = self.dir.join("key");
        let show = |e: std::io::Error| format!("{}: {e}", path.display());
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        fs::create_dir_all(&self.dir).map_err(show)?;
        match options.open(&path) {
            Ok(mut file) => {
                let mut bytes = [0_u8; 32];
                getrandom::getrandom(&mut bytes).map_err(|e| format!("no randomness for the receipt key: {e}"))?;
                file.write_all(sha256_hex(&bytes).as_bytes()).map_err(show)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(show(e)),
        }
        let mut key = String::new();
        fs::File::open(&path).and_then(|mut f| f.read_to_string(&mut key)).map_err(show)?;
        if key.len() == 64 { Ok(key) } else { Err(format!("{} is damaged; delete it", path.display())) }
    }

    /// What proves that the tests a `resolved` entry cites passed on the current commit.
    ///
    /// # Errors
    /// One message per cited test without a usable receipt, or one when no test is cited at all.
    pub(crate) fn proofs(&self, root: &Path, cited: &[&str]) -> Result<Vec<Value>, Vec<String>> {
        let tests: Vec<&str> = cited.iter().copied().filter(|c| cited_path(c).contains("::")).collect();
        if tests.is_empty() {
            return Err(vec!["a resolved entry needs at least one `module::test_name` in `regression_coverage`".to_string()]);
        }
        let commit = head(root).map_err(|e| vec![format!("a resolved entry needs a git commit to be tied to ({e})")])?;
        let (mut found, mut missing) = (Vec::new(), Vec::new());
        for test in tests {
            match self.standing(test, &commit) {
                Standing::Passed(r) => found.push(json!({
                    "test": r.test, "commit": r.commit, "command": r.command.join(" "), "exit_code": r.exit_code,
                    "passed": r.passed, "recorded_unix": r.recorded_unix, "seal": r.seal,
                })),
                Standing::Inconclusive { failed, .. } => missing.push(format!(
                    "`{}` both passed and failed on the current commit, so a pass proves nothing (it failed with `{}`); find out why, commit the fix and run it again, or record the entry as `open`",
                    cited_path(test),
                    failed.command.join(" ")
                )),
                Standing::Failed(_) | Standing::NotExecuted => missing.push(format!(
                    "no passing receipt for `{0}` on the current commit without uncommitted changes; run `scion knowledge receipt \"{0}\"`, or record the entry as `open`",
                    cited_path(test)
                )),
            }
        }
        if missing.is_empty() { Ok(found) } else { Err(missing) }
    }
}

/// Runs `scion knowledge receipt`.
///
/// # Errors
/// On bad usage, or when any named test did not pass.
pub fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (mut root, mut features, mut json, mut tests) = (PathBuf::from("."), None, false, Vec::new());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{arg} needs a value\n{USAGE}"));
        match arg.as_str() {
            "--root" => root = PathBuf::from(value()?),
            "--features" => features = Some(value()?.clone()),
            "--json" => json = true,
            flag if flag.starts_with("--") => return Err(format!("unexpected argument `{flag}`\n{USAGE}").into()),
            test => tests.push(test.to_string()),
        }
    }
    if tests.is_empty() {
        return Err(USAGE.into());
    }
    let store = ReceiptStore::default();
    if let [named] = &tests[..] && sdlc::is_record(named) {
        return run_criteria(&store, &root, named, features.as_deref(), json);
    }
    let mut receipts = Vec::new();
    for test in &tests {
        receipts.push(store.issue(&root, test, features.as_deref())?);
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&receipts)?);
    } else {
        for r in &receipts {
            println!("{:?}  {}  {} passed, {} failed, {} ignored", r.outcome, r.test, r.passed, r.failed, r.ignored);
            println!("  commit {}{}  {}", &r.commit[..12], if r.dirty { " with uncommitted changes" } else { "" }, r.command.join(" "));
        }
    }
    let bad = receipts.iter().filter(|r| r.outcome != Outcome::Passed || r.dirty).count();
    if bad > 0 {
        return Err(format!("{bad} receipt(s) prove nothing: the test did not pass on a clean commit").into());
    }
    let flaky: Vec<&str> = receipts
        .iter()
        .filter(|r| matches!(store.standing(&r.test, &r.commit), Standing::Inconclusive { .. }))
        .map(|r| r.test.as_str())
        .collect();
    if flaky.is_empty() {
        return Ok(());
    }
    Err(format!("inconclusive: {} passed now and failed before on this same commit", flaky.join(", ")).into())
}

/// Runs every test that the criteria of `named` name.
fn run_criteria(store: &ReceiptStore, root: &Path, named: &str, features: Option<&str>, json: bool) -> Result<(), Box<dyn std::error::Error>> {
    let (mut receipts, mut wrong) = (Vec::new(), 0);
    for (id, criterion, test) in sdlc::tests_of(root, named)? {
        let receipt = store.issue_for(root, &test, features, Some(&criterion))?;
        let same = |other: &Receipt| other.criterion == receipt.criterion && other.source == receipt.source && other.outcome != receipt.outcome;
        let said = match receipt.outcome {
            _ if receipt.source.is_none() => "not executed: the files were changed while it ran, so run it again".to_string(),
            Outcome::NotRun => match store.why_not_built(&receipt) {
                Some(why) => format!("not executed: it was not built\n{why}"),
                None => "not executed: the harness left it out, as it does with one that is ignored or not compiled for this computer".to_string(),
            },
            _ if store.of_criteria().iter().any(|other| other.outcome != Outcome::NotRun && same(other)) => {
                "inconclusive: it passed and it failed on this source. Find out why: only a change of the source settles it".to_string()
            }
            Outcome::Passed => "passed".to_string(),
            Outcome::Failed => "failed".to_string(),
        };
        wrong += usize::from(said != "passed");
        if !json {
            println!("{id}  {test}  {said}");
        }
        receipts.push(receipt);
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&receipts)?);
    }
    if wrong > 0 { Err(format!("{wrong} of {} did not pass", receipts.len()).into()) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_result_lines_of_the_harness_count() {
        let out = "\nrunning 4 tests\ntest a::one ... ok\ntest a::two - should panic ... ok\ntest a::three ... ignored, slow\n\
                   test a::four ... FAILED\n\nfailures:\n\n---- a::four stdout ----\ntest a::forged ... ok\n\nfailures:\n    a::four\n\n\
                   test result: FAILED. 2 passed; 1 failed; 1 ignored; 0 measured; 7 filtered out; finished in 0.00s\n";
        let (results, filtered) = parse_harness(out);
        let names: Vec<&str> = results.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["a::one", "a::two", "a::three", "a::four"]);
        assert_eq!((results[2].1, results[3].1, filtered), (TestResult::Ignored, TestResult::Failed, 7));
    }
}
