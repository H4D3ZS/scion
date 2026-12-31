//! `scion knowledge evaluate`: judges a proposed fix in a worktree of its own.
//!
//! The proposal is a branch or a patch on a named base commit. What judges it (existing tests, lint
//! settings, manifests, CI, scripts, `ai/knowledge`, the sources of the checks and of this
//! evaluator) is hashed on the base commit first, and a proposal that touches any of it is rejected
//! before anything runs. The named tests must then fail without the fix and pass with it.
//!
//! The result is `accepted-for-review` or `rejected`, kept with the patch and the logs in
//! `~/.scion/proposals/<id>/`. Nothing is ever merged. This is not a sandbox: the proposal's code runs
//! with the user's rights, as it would under `cargo test`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::check::{Severity, run_check};
use crate::diagnose::mask_secrets;
use crate::go::sha256_hex;
use crate::incidents::{now_unix, write_json};
use crate::knowledge::TestIndex;
use crate::paths::scion_home;
use crate::receipts::{Outcome, ReceiptStore, TestResult, TestRun, git, package_dir, run_cargo, run_cited};

const USAGE: &str = "usage: scion knowledge evaluate --base <commit> (--branch <ref> | --patch <file>) --test <module::test_name>...
                               [--features <list>] [--root <dir>] [--json]
       scion knowledge proposals [--json]
Judges a proposed fix in its own worktree. Nothing is merged.";

/// Result of a proposal that may be reviewed.
pub const ACCEPTED: &str = "accepted-for-review";
/// Result of any other proposal.
pub const REJECTED: &str = "rejected";

/// Sources that decide whether a change is acceptable or a release may go out. A proposal cannot edit its
/// own judge.
const JUDGE_SOURCES: &[&str] = &[
    "build_lock", "check", "diagnose", "incidents", "intelligence", "knowledge", "main", "mcp", "proposal", "receipts",
    "redact", "release", "release_audit", "sdlc", "ship", "signing", "store_audit", "supply_chain", "verify", "workspace",
];

/// Directories whose whole contents are judges: the benchmarks, what was recorded as evidence, and the
/// approvals with the list of who may give them.
const JUDGE_DIRS: &[&str] = &[
    ".github/", "ai/knowledge/", "benchmarks/", "docs/evidence/", "docs/sdlc/", "examples/motion-acceptance/", "scripts/",
];

/// File names that are judges wherever they are.
const JUDGE_FILES: &[&str] = &[
    "Cargo.toml", "Cargo.lock", "build.rs", "clippy.toml", ".clippy.toml", "rustfmt.toml", ".rustfmt.toml", "deny.toml",
    "rust-toolchain", "rust-toolchain.toml", ".gitattributes", ".gitmodules", ".gitignore", "scion.toml", "scion.lock",
];

/// Whether `path` holds tests: anything below a `tests` directory, or a test module file.
fn is_test_path(path: &str) -> bool {
    let (dirs, name) = path.rsplit_once('/').unwrap_or(("", path));
    dirs.split('/').any(|d| d == "tests") || name == "tests.rs" || name.ends_with("_tests.rs") || name.ends_with("_test.rs")
}

/// Whether `path` is one of the files that judge a proposal. `added` files can be new tests, but not
/// new settings.
pub fn is_judge(path: &str, added: bool) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    JUDGE_FILES.contains(&name)
        || JUDGE_DIRS.iter().any(|dir| path.starts_with(dir))
        || path.split('/').any(|part| part == ".cargo")
        || path
            .strip_prefix("crates/scion-cli/src/")
            .and_then(|rest| rest.split('/').next())
            .is_some_and(|part| JUDGE_SOURCES.contains(&part.trim_end_matches(".rs")))
        || (!added && is_test_path(path))
}

/// Where a proposed change comes from.
#[derive(Clone, Debug)]
pub enum Source {
    /// A branch or commit that descends from the base.
    Branch(String),
    /// A patch file that applies to the base.
    Patch(PathBuf),
}

/// What to evaluate.
#[derive(Clone, Debug)]
pub struct Proposal {
    /// Commit the change is judged against.
    pub base: String,
    /// The change.
    pub source: Source,
    /// Tests that must fail without the change and pass with it.
    pub tests: Vec<String>,
    /// Cargo features for the test runs.
    pub features: Option<String>,
}

/// One command that was run, and what it said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// `without-fix` or `with-fix`.
    pub tree: String,
    /// What was run.
    pub command: String,
    /// Its exit status.
    pub exit_code: Option<i32>,
    /// Outcome of the named test, when the step runs one.
    pub outcome: Option<Outcome>,
    /// Tests passed.
    pub passed: usize,
    /// Tests failed.
    pub failed: usize,
    /// Name of the masked log beside the receipt.
    pub log: String,
}

/// The record of one evaluation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    /// Version of this file format.
    pub schema_version: u32,
    /// Directory name below `~/.scion/proposals`.
    pub id: String,
    /// [`ACCEPTED`] or [`REJECTED`].
    pub result: String,
    /// Why it was rejected; empty otherwise.
    pub reasons: Vec<String>,
    /// Things a reviewer should know.
    pub notes: Vec<String>,
    /// The base commit.
    pub base: String,
    /// Named tests.
    pub tests: Vec<String>,
    /// SHA-256 of the evaluated patch.
    pub patch_sha256: String,
    /// Files it changes.
    pub changed: Vec<String>,
    /// Number of judging files on the base commit.
    pub judges: usize,
    /// SHA-256 over `judges.txt`, which lists each judging file with its hash.
    pub judges_sha256: String,
    /// SHA-256 of the program that judged.
    pub evaluator_sha256: String,
    /// Everything that was run, in order.
    pub steps: Vec<Step>,
    /// When it finished, in seconds since the Unix epoch.
    pub recorded_unix: u64,
    /// Seal by the receipt key of this machine.
    pub seal: String,
}

/// A worktree that is removed again, whatever happens.
struct EvalTree {
    repo: PathBuf,
    path: PathBuf,
}

impl EvalTree {
    fn create(repo: &Path, path: PathBuf, base: &str) -> Result<Self, String> {
        let tree = Self { repo: repo.to_path_buf(), path };
        git(repo, &["worktree", "add", "--quiet", "--detach", &tree.path.to_string_lossy(), base])?;
        Ok(tree)
    }

    fn git(&self, args: &[&str]) -> Result<String, String> {
        git(&self.path, args)
    }

    /// Makes the files equal to `tree`, removing what tests left behind. Build output stays.
    fn restore(&self, tree: &str) -> Result<(), String> {
        self.git(&["read-tree", "--reset", "-u", tree])?;
        self.git(&["clean", "-fdq"]).map(drop)
    }
}

impl Drop for EvalTree {
    fn drop(&mut self) {
        remove_worktree(&self.repo, &self.path);
    }
}

fn remove_worktree(repo: &Path, path: &Path) {
    let removed = git(repo, &["worktree", "remove", "--force", &path.to_string_lossy()]);
    if path.exists() && fs::remove_dir_all(path).is_err() {
        eprintln!("could not remove {}: {}", path.display(), removed.err().unwrap_or_default());
    }
}

/// Locks `dir` for one evaluation and removes what an interrupted one left there.
///
/// Held through [`FileLock`], which unlocks when dropped. Closing the file is not enough: a child
/// another thread is starting shares the open file until its `exec`, so the previous evaluation's
/// lock could outlive it by milliseconds and this one would refuse to run, saying another is
/// running when none is.
fn claim(dir: &Path) -> Result<crate::build_lock::FileLock, String> {
    let show = |e: std::io::Error| format!("{}: {e}", dir.display());
    fs::create_dir_all(dir).map_err(show)?;
    let lock = fs::OpenOptions::new().create(true).append(true).open(dir.join(".lock")).map_err(show)?;
    let lock = crate::build_lock::FileLock::try_exclusive(lock)
        .map_err(|_| "another evaluation is running".to_string())?;
    for stale in fs::read_dir(dir).map_err(show)?.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        remove_worktree(&stale, &stale);
    }
    Ok(lock)
}

/// One changed file: its path, the change letter and its new mode.
struct Change {
    path: String,
    added: bool,
    mode: String,
}

fn changes(tree: &EvalTree, base: &str) -> Result<Vec<Change>, String> {
    let raw = tree.git(&["diff", "--cached", "--raw", "--no-renames", "--no-abbrev", "-z", base])?;
    let mut fields = raw.split('\0').filter(|f| !f.is_empty());
    let mut out = Vec::new();
    while let (Some(meta), Some(path)) = (fields.next(), fields.next()) {
        let meta: Vec<&str> = meta.split(' ').collect();
        let &[_, mode, _, _, letter] = meta.as_slice() else {
            return Err(format!("unexpected git output `{}`", meta.join(" ")));
        };
        out.push(Change { path: path.to_string(), added: letter == "A", mode: mode.to_string() });
    }
    Ok(out)
}

/// `path hash` of every judging file in the checkout, in path order.
fn judge_hashes(tree: &EvalTree, files: &[String]) -> BTreeMap<String, String> {
    let hash = |f: &String| fs::read(tree.path.join(f)).map_or_else(|_| "missing".to_string(), |b| sha256_hex(&b));
    files.iter().map(|f| (f.clone(), hash(f))).collect()
}

/// The source of each test function and test module in `text`, attributes included.
fn test_items(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at].trim_start();
        let indent = &lines[at][..lines[at].len() - line.len()];
        at += 1;
        if !(line.starts_with("#[cfg(test)]") || line.starts_with("#[test]") || line.starts_with("#[tokio::test")) {
            continue;
        }
        // `#[ignore]` and `#[should_panic]` can stand above it.
        let above = lines[..at - 1].iter().rev().take_while(|line| line.trim_start().starts_with("#[")).count();
        let start = at - 1 - above;
        let close = format!("{indent}}}");
        while at < lines.len() {
            let inner = lines[at];
            at += 1;
            let one_line = inner.starts_with(indent)
                && !inner[indent.len()..].starts_with([' ', '\t', '#', '/'])
                && (inner.trim_end().ends_with(';') || inner.trim_end().ends_with('}'));
            if inner.trim_end() == close || one_line {
                break;
            }
        }
        out.push(lines[start..at].join("\n"));
    }
    out
}

/// The code blocks in the doc comments of `text`, each with its opening fence. Rustdoc runs them as tests.
fn doc_examples(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut open: Option<String> = None;
    for line in text.lines().map(str::trim_start) {
        let Some(doc) = line.strip_prefix("///").or_else(|| line.strip_prefix("//!")).map(str::trim) else {
            open = None;
            continue;
        };
        if doc.starts_with("```") {
            if let Some(example) = open.take() {
                out.push(example);
                continue;
            }
            open = Some(String::new());
        }
        if let Some(example) = &mut open {
            example.push_str(doc);
            example.push('\n');
        }
    }
    out
}

/// What `text` tests: its test functions and modules, and its documented examples.
fn tests_in(text: &str) -> Vec<String> {
    let mut tests = test_items(text);
    tests.extend(doc_examples(text));
    tests
}

/// Lint suppressions in `text`.
fn suppressions(text: &str) -> usize {
    let attributes = text.lines().map(str::trim_start).filter(|l| l.starts_with("#[") || l.starts_with("#!["));
    attributes.map(|l| l.matches("allow(").count() + l.matches("expect(").count()).sum()
}

/// Rejections that need no build: judges touched, tests edited in place, lints switched off.
fn inspect(tree: &EvalTree, base: &str, changed: &[Change]) -> Vec<String> {
    let mut reasons = Vec::new();
    if changed.is_empty() {
        reasons.push("the proposal changes nothing".to_string());
    }
    let (mut before, mut after) = (0, 0);
    for change in changed {
        let path = &change.path;
        if is_judge(path, change.added) {
            reasons.push(format!("touches a judging file: {path}"));
        }
        if matches!(change.mode.as_str(), "120000" | "160000") {
            reasons.push(format!("adds a symbolic link or a submodule: {path}"));
            continue;
        }
        if !path.ends_with(".rs") {
            continue;
        }
        let old = if change.added { String::new() } else { tree.git(&["show", &format!("{base}:{path}")]).unwrap_or_default() };
        let new = fs::read_to_string(tree.path.join(path)).unwrap_or_default();
        before += suppressions(&old);
        after += suppressions(&new);
        let mut kept = tests_in(&new);
        for item in tests_in(&old) {
            match kept.iter().position(|k| *k == item) {
                Some(at) => drop(kept.swap_remove(at)),
                None => {
                    reasons.push(format!("changes a test or a documented example inside {path}; put new tests in a new file"));
                    break;
                }
            }
        }
    }
    if after > before {
        reasons.push(format!("switches off {} more lint(s) with `allow` or `expect`", after - before));
    }
    reasons
}

/// Everything known while one proposal is evaluated.
struct Evaluation<'a> {
    tree: EvalTree,
    out: &'a Path,
    features: Option<&'a str>,
    steps: Vec<Step>,
    notes: Vec<String>,
}

impl Evaluation<'_> {
    fn keep(&mut self, side: &str, run: &TestRun, outcome: Option<Outcome>) -> Result<(), String> {
        let log = format!("{:02}-{side}.log", self.steps.len() + 1);
        fs::write(self.out.join(&log), &run.log).map_err(|e| format!("write {log}: {e}"))?;
        // A failing run is named: an environmental failure (a build race, a full disk) is then read
        // as such and not as the proposal's fault. The entry's status travels with the id.
        if run.exit_code != Some(0) {
            let found = crate::diagnose::retrieve(&run.log, Some(&self.tree.path));
            for d in found.report.diagnoses.iter().filter(|d| d.id != "unknown") {
                let status = serde_json::to_value(d.status).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                let cards: Vec<String> = found.knowledge.iter().filter(|c| d.knowledge.contains(&c.id)).map(|c| format!("{} [{}]", c.id, c.status)).collect();
                let known = if cards.is_empty() { String::new() } else { format!("; knowledge: {}", cards.join(", ")) };
                self.notes.push(format!("{log}: {} ({status}){known}", d.id));
            }
        }
        self.steps.push(Step {
            tree: side.to_string(),
            command: run.command.join(" "),
            exit_code: run.exit_code,
            outcome,
            passed: run.count(TestResult::Ok),
            failed: run.count(TestResult::Failed),
            log,
        });
        Ok(())
    }

    /// Runs the named tests and returns a reason for each whose outcome is not `want`.
    fn named_tests(&mut self, side: &str, tests: &[String], want: Outcome) -> Result<Vec<String>, String> {
        let index = TestIndex::scan(&self.tree.path);
        let mut reasons = Vec::new();
        for test in tests {
            match run_cited(&self.tree.path, &index, test, self.features) {
                Ok(cited) => {
                    self.keep(side, &cited.run, Some(cited.outcome))?;
                    if cited.outcome != want {
                        reasons.push(format!("`{test}` {side}: expected {want:?}, got {:?}", cited.outcome));
                    }
                }
                Err(e) => reasons.push(format!("`{test}` {side}: {e}")),
            }
        }
        Ok(reasons)
    }

    /// Runs all tests of the changed packages. A package without a Cargo manifest has none.
    fn suites(&mut self, side: &str, packages: &BTreeSet<PathBuf>) -> Result<Vec<(String, TestResult)>, String> {
        let mut args = vec!["--tests".to_string(), "--no-fail-fast".to_string()];
        if let Some(features) = self.features {
            args.extend(["--features".to_string(), features.to_string()]);
        }
        let mut results = Vec::new();
        for package in packages {
            let run = run_cargo(&self.tree.path, package, "test", &args)?;
            self.keep(side, &run, None)?;
            results.extend(run.results);
        }
        Ok(results)
    }

    /// Clippy errors per package, with warnings counted as errors.
    fn clippy(&mut self, side: &str, packages: &BTreeSet<PathBuf>) -> Result<Vec<(bool, usize)>, String> {
        let mut args: Vec<String> = ["--all-targets", "--no-deps", "--message-format=short"].map(String::from).to_vec();
        if let Some(features) = self.features {
            args.extend(["--features".to_string(), features.to_string()]);
        }
        args.extend(["--", "-D", "warnings"].map(String::from));
        let mut out = Vec::new();
        for package in packages {
            let run = run_cargo(&self.tree.path, package, "clippy", &args)?;
            let errors = run.log.lines().filter(|l| l.contains(": error")).count();
            out.push((run.exit_code == Some(0), errors));
            self.keep(side, &run, None)?;
        }
        Ok(out)
    }

    /// `(rule, file)` of each `scion check` error.
    fn rule_errors(&self) -> Vec<(String, String)> {
        let report = run_check(&self.tree.path, false);
        let errors = report.diagnostics.into_iter().filter(|d| d.severity == Severity::Error);
        errors.map(|d| (d.code, d.file)).collect()
    }
}

/// How often each item occurs more in `now` than in `before`.
fn grown<T: Ord + Clone>(before: &[T], now: &[T]) -> Vec<T> {
    let mut spare: BTreeMap<&T, usize> = BTreeMap::new();
    for item in before {
        *spare.entry(item).or_default() += 1;
    }
    let mut out = Vec::new();
    for item in now {
        match spare.get_mut(item).filter(|n| **n > 0) {
            Some(n) => *n -= 1,
            None => out.push(item.clone()),
        }
    }
    out
}

/// Runs the proposal and returns the reasons to reject it.
fn judge(eval: &mut Evaluation<'_>, p: &Proposal, base: &str, fixed: &str, changed: &[Change]) -> Result<Vec<String>, String> {
    let packages: BTreeSet<PathBuf> = changed.iter().filter_map(|c| package_dir(&eval.tree.path, &c.path)).collect();
    if packages.is_empty() {
        return Ok(vec!["changes no Cargo package, so no test can judge it".to_string()]);
    }

    // Without the fix, but with the tests it brings: they must show the defect.
    eval.tree.restore(base)?;
    let new_tests: Vec<&str> = changed.iter().filter(|c| c.added && is_test_path(&c.path)).map(|c| c.path.as_str()).collect();
    if !new_tests.is_empty() {
        let mut args = vec!["--literal-pathspecs", "checkout", fixed, "--"];
        args.extend(&new_tests);
        eval.tree.git(&args)?;
    }
    let mut reasons = eval.named_tests("without-fix", &p.tests, Outcome::Failed)?;
    if !reasons.is_empty() {
        reasons.insert(0, "the defect was not reproduced on the base commit".to_string());
        return Ok(reasons);
    }
    let rules_before = eval.rule_errors();
    let suite_before = eval.suites("without-fix", &packages)?;

    eval.tree.restore(fixed)?;
    reasons = eval.named_tests("with-fix", &p.tests, Outcome::Passed)?;
    if !reasons.is_empty() {
        return Ok(reasons);
    }
    for (rule, file) in grown(&rules_before, &eval.rule_errors()) {
        reasons.push(format!("new {rule} error in {file}"));
    }
    let suite_after = eval.suites("with-fix", &packages)?;
    let with = |all: &[(String, TestResult)], want: TestResult| -> Vec<String> {
        all.iter().filter(|(_, r)| *r == want).map(|(n, _)| n.clone()).collect()
    };
    for lost in grown(&with(&suite_after, TestResult::Ok), &with(&suite_before, TestResult::Ok)) {
        reasons.push(format!("`{lost}` passed without the change and does not pass with it"));
    }
    let failing = with(&suite_after, TestResult::Failed);
    for test in &failing {
        if with(&suite_before, TestResult::Failed).contains(test) {
            eval.notes.push(format!("`{test}` fails with and without the change"));
        } else {
            reasons.push(format!("`{test}` fails"));
        }
    }

    let after = eval.clippy("with-fix", &packages)?;
    if after.iter().any(|(ok, _)| !ok) {
        eval.tree.restore(base)?;
        let before = eval.clippy("without-fix", &packages)?;
        for (package, (now, was)) in packages.iter().zip(after.iter().zip(&before)) {
            let name = package.file_name().unwrap_or_default().to_string_lossy();
            match (now, was) {
                ((true, _), _) => {}
                ((false, 0), _) => reasons.push(format!("clippy could not run for {name}")),
                ((false, n), (_, m)) if n > m => reasons.push(format!("clippy reports {n} error(s) in {name}, {m} without the change")),
                ((false, n), _) => eval.notes.push(format!("clippy reports {n} error(s) in {name}, none of them new in number")),
            }
        }
    }
    Ok(reasons)
}

/// Evaluates `p` for the repository that contains `root` and keeps the record.
///
/// # Errors
/// When the evaluation could not be made at all, for example because the base does not exist, the
/// patch does not apply or the disk is too full. A bad proposal is not an error but a rejection.
pub fn evaluate(root: &Path, p: &Proposal) -> Result<(PathBuf, Verdict), String> {
    if p.tests.is_empty() {
        return Err("name at least one test that shows the defect (--test)".to_string());
    }
    let repo = PathBuf::from(git(root, &["rev-parse", "--show-toplevel"])?.trim_end());
    let commit = |name: &str| {
        git(&repo, &["rev-parse", "--verify", "--end-of-options", &format!("{name}^{{commit}}")]).map(|s| s.trim().to_string())
    };
    let base = commit(&p.base)?;
    let patch = match &p.source {
        Source::Patch(file) => fs::read(file).map_err(|e| format!("read {}: {e}", file.display()))?,
        Source::Branch(name) => {
            let tip = commit(name)?;
            git(&repo, &["merge-base", "--is-ancestor", &base, &tip]).map_err(|_| format!("`{name}` does not descend from the base commit"))?;
            let args = ["diff", "--binary", "--full-index", "--no-renames", "--no-ext-diff", "--no-textconv", "--no-color", &base, &tip];
            git(&repo, &args)?.into_bytes()
        }
    };
    let disk = crate::storage::preflight(&repo, None);
    if disk.violates_reserve {
        let gib = |bytes: u64| bytes as f64 / f64::from(1 << 30);
        return Err(format!(
            "not enough free disk for an evaluation: it may need {:.1} GiB ({}), {:.1} GiB are free and {:.1} GiB must stay free; see `scion storage`",
            gib(disk.estimated_bytes),
            disk.basis,
            gib(disk.free_bytes.unwrap_or_default()),
            gib(disk.reserve_bytes),
        ));
    }

    let patch_sha256 = sha256_hex(&patch);
    let started = now_unix();
    let id = format!("{}-{started}", &sha256_hex(format!("{base}{patch_sha256}{}", p.tests.join(" ")).as_bytes())[..12]);
    let out = scion_home().join("proposals").join(&id);
    let _lock = claim(&scion_home().join("cache").join("eval"))?;
    let tree = EvalTree::create(&repo, scion_home().join("cache").join("eval").join(&id), &base)?;
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let raw_patch = tree.path.with_extension("patch");
    fs::write(&raw_patch, &patch).map_err(|e| format!("{}: {e}", raw_patch.display()))?;
    let mut notes = Vec::new();
    let text = String::from_utf8_lossy(&patch);
    let masked = mask_secrets(&text);
    if masked != text {
        notes.push("the stored patch has values masked that look like credentials".to_string());
    }
    fs::write(out.join("proposal.patch"), masked).map_err(|e| format!("write the patch: {e}"))?;

    let tracked = tree.git(&["ls-files", "-z"])?;
    let judges: Vec<String> = tracked.split('\0').filter(|f| !f.is_empty() && is_judge(f, false)).map(str::to_string).collect();
    let hashes = judge_hashes(&tree, &judges);
    let list: String = hashes.iter().map(|(file, hash)| format!("{hash}  {file}\n")).collect();
    fs::write(out.join("judges.txt"), &list).map_err(|e| format!("write judges.txt: {e}"))?;

    let applied = tree.git(&["apply", "--index", "--whitespace=nowarn", &raw_patch.to_string_lossy()]);
    let _ = fs::remove_file(&raw_patch);
    applied?;
    let changed = changes(&tree, &base)?;
    let fixed = tree.git(&["write-tree"])?.trim().to_string();
    let mut reasons = inspect(&tree, &base, &changed);
    let mut eval = Evaluation { tree, out: &out, features: p.features.as_deref(), steps: Vec::new(), notes };
    if reasons.is_empty() {
        reasons = judge(&mut eval, p, &base, &fixed, &changed)?;
        for (file, hash) in judge_hashes(&eval.tree, &judges) {
            if hashes.get(&file) != Some(&hash) {
                reasons.push(format!("a judging file changed while the proposal ran: {file}"));
            }
        }
    }
    let evaluator = std::env::current_exe().and_then(fs::read).map_err(|e| format!("read the evaluator: {e}"))?;
    let mut verdict = Verdict {
        schema_version: 1,
        id,
        result: if reasons.is_empty() { ACCEPTED } else { REJECTED }.to_string(),
        reasons,
        notes: eval.notes,
        base,
        tests: p.tests.clone(),
        patch_sha256,
        changed: changed.into_iter().map(|c| c.path).collect(),
        judges: judges.len(),
        judges_sha256: sha256_hex(list.as_bytes()),
        evaluator_sha256: sha256_hex(&evaluator),
        steps: eval.steps,
        recorded_unix: now_unix(),
        seal: String::new(),
    };
    verdict.seal = ReceiptStore::default().seal(&verdict)?;
    write_json(&out.join("receipt.json"), &verdict)?;
    Ok((out, verdict))
}

/// Every kept evaluation, the most recent first.
pub fn list() -> Vec<Verdict> {
    let dirs = fs::read_dir(scion_home().join("proposals")).into_iter().flatten().flatten();
    let mut all: Vec<Verdict> =
        dirs.filter_map(|d| serde_json::from_slice(&fs::read(d.path().join("receipt.json")).ok()?).ok()).collect();
    all.sort_by(|a, b| b.recorded_unix.cmp(&a.recorded_unix).then_with(|| a.id.cmp(&b.id)));
    all
}

/// Runs `scion knowledge evaluate` and `scion knowledge proposals`.
///
/// # Errors
/// On bad usage, when no evaluation could be made, or when the proposal is rejected.
pub fn run(sub: &str, args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (mut root, mut base, mut source, mut tests, mut features, mut json) =
        (PathBuf::from("."), None, None, Vec::new(), None, false);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value\n{USAGE}"));
        match arg.as_str() {
            "--root" => root = PathBuf::from(value()?),
            "--base" => base = Some(value()?),
            "--branch" | "--patch" if source.is_some() => return Err(format!("give one proposal\n{USAGE}").into()),
            "--branch" => source = Some(Source::Branch(value()?)),
            "--patch" => source = Some(Source::Patch(PathBuf::from(value()?))),
            "--test" => tests.push(value()?),
            "--features" => features = Some(value()?),
            "--json" => json = true,
            other => return Err(format!("unexpected argument `{other}`\n{USAGE}").into()),
        }
    }
    if sub == "proposals" {
        let all = list();
        if json {
            println!("{}", serde_json::to_string_pretty(&all)?);
        } else {
            for v in &all {
                println!("{}  {}  {}", v.id, v.result, v.reasons.first().map_or("", String::as_str));
            }
        }
        return Ok(());
    }
    let (Some(base), Some(source)) = (base, source) else {
        return Err(format!("--base and one of --branch or --patch are required\n{USAGE}").into());
    };
    let (out, verdict) = evaluate(&root, &Proposal { base, source, tests, features })?;
    if json {
        println!("{}", serde_json::to_string_pretty(&verdict)?);
    } else {
        println!("{}  {}", verdict.result, verdict.id);
        for reason in &verdict.reasons {
            println!("  - {reason}");
        }
        for note in &verdict.notes {
            println!("  note: {note}");
        }
        println!("record: {}", out.display());
        println!("Nothing was merged.");
    }
    if verdict.result == ACCEPTED { Ok(()) } else { Err("the proposal was rejected".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_that_judges_is_protected_and_new_tests_are_not() {
        for path in [
            "crates/scion-core/tests/core_tests.rs", "examples/motion-acceptance/src/lib.rs", "clippy.toml", "Cargo.toml",
            "crates/x/Cargo.toml", "crates/x/build.rs", ".github/workflows/ci.yml", "ai/knowledge/0001-a.json", "scripts/a.sh",
            "crates/scion-cli/src/check.rs", "crates/scion-cli/src/check/rules.rs", "crates/scion-cli/src/proposal.rs",
            ".cargo/config.toml", "deny.toml", "src/cart/tests.rs", "scion.lock",
            // What lets a release out, and who said that it may.
            "crates/scion-cli/src/ship.rs", "crates/scion-cli/src/release.rs", "crates/scion-cli/src/signing.rs",
            "docs/sdlc/approvers", "docs/sdlc/APR-0007.json", "docs/evidence/framework-09/a.md",
        ] {
            assert!(is_judge(path, false), "{path}");
        }
        for path in [
            "clippy.toml", "crates/x/.cargo/config.toml", "crates/x/build.rs", "scripts/new.sh", "tests/Cargo.toml",
            "docs/sdlc/APR-0008.json", "benchmarks/agentic/tasks/new/accept.rs", "ai/knowledge/0099-mine.json",
        ] {
            assert!(is_judge(path, true), "a new {path} is a new setting");
        }
        assert!(!is_judge("crates/scion-core/tests/new_defect.rs", true));
        assert!(!is_judge("crates/scion-core/src/lib.rs", false));
    }

    #[test]
    fn a_changed_or_missing_test_is_seen_and_a_new_one_is_not() {
        let old = "fn f() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn a() {\n        assert!(true);\n    }\n}\n";
        assert_eq!(test_items(old).len(), 1);
        assert_eq!(test_items(&old.replace("fn f() {}", "fn f() { g() }")), test_items(old));
        assert_ne!(test_items(&old.replace("assert!(true)", "")), test_items(old));
        assert_eq!(test_items("#[cfg(test)]\nmod tests;\nfn f() {\n}\n"), ["#[cfg(test)]\nmod tests;"]);
        assert_eq!(suppressions("#[allow(dead_code)]\n#![expect(unused)]\nlet x = y.expect(\"z\");\n"), 2);
    }

    #[test]
    fn a_test_that_is_switched_off_or_a_changed_example_is_seen() {
        let test = "#[test]\nfn a() {\n    b();\n}\n";
        for above in ["#[ignore]\n", "#[should_panic]\n", "#[cfg(any())]\n#[ignore]\n"] {
            assert_ne!(tests_in(&format!("{above}{test}")), tests_in(test), "{above}");
        }
        let documented = "/// Adds.\n///\n/// ```\n/// assert_eq!(add(1, 2), 3);\n/// ```\nfn add() {}\n";
        assert_eq!(tests_in(documented), ["```\nassert_eq!(add(1, 2), 3);\n"]);
        assert_eq!(tests_in(&documented.replace("Adds.", "Adds two numbers.")), tests_in(documented));
        for weaker in [documented.replace("```\n/// assert", "```ignore\n/// assert"), documented.replace(", 3)", ", add(1, 2))")] {
            assert_ne!(tests_in(&weaker), tests_in(documented), "{weaker}");
        }
    }

    #[test]
    fn growth_counts_repeats() {
        assert_eq!(grown(&["a", "b"], &["a", "a", "b"]), ["a"]);
        assert!(grown(&["a", "a"], &["a"]).is_empty());
    }
}
