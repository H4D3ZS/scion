//! `scion storage reclaim`: build output whose workspace is gone, or whose worktree is finished.
//!
//! Cargo names the build directory of a workspace after a hash and keeps no list of who uses it.
//! So every build that takes the build lock leaves an [`Origin`] in `~/.scion/origins`, one file
//! for each workspace and build directory. A build directory goes only when its records prove that
//! nothing can use it again. Everything else is listed with the reason it stays.
//!
//! A plan is a guess about a moving target. [`apply`] therefore takes the store lock, judges each
//! item again, takes Cargo's own locks, looks for open files, renames the directory out of the way
//! and looks once more before it deletes anything.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use super::{Result, Usage, cargo_home, free_disk_bytes, load_budget, now_secs, usage};
use crate::build_lock::{self, hold_for_cleanup};
use crate::cache::{self, children, file_name, is_real_dir};
use crate::paths::{home_dir, scion_home};
use crate::ship::format_bytes;

const USAGE: &str = "usage: scion storage reclaim [--apply] [--days 7] [--json]";
const DAY: u64 = 24 * 60 * 60;
/// Ends the name of a directory that is being deleted.
const TRASH: &str = ".scion-trash";
/// Files that sign or authorise something. A directory with one of them is never deleted.
const SIGNING: [&str; 9] = [
    "p12", "pfx", "p8", "jks", "keystore", "mobileprovision", "provisionprofile", "pem", "key",
];

/// Which workspace a build directory belongs to, as seen when Scion built it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    /// Where Cargo keeps the intermediates.
    pub build_dir: PathBuf,
    /// The workspace that was built.
    pub workspace: PathBuf,
    /// The `.git` directory all its worktrees share.
    pub repository: Option<PathBuf>,
    /// Whether that repository has an `origin`, so that a clone anywhere can share `build_dir`.
    pub has_remote: bool,
    /// The device the workspace was on. Another one means a volume is not mounted.
    pub device: u64,
    /// When Scion last built it, in seconds since the Unix epoch.
    pub last_used_unix: u64,
}

fn origins_dir() -> PathBuf {
    scion_home().join("origins")
}

/// Where `scion verify` keeps the harness projects it builds again for every app.
pub(crate) fn harness_dir() -> PathBuf {
    scion_home().join("cache").join("verify")
}

/// Records that `workspace` builds into `build_dir`. A failure only means the directory is later
/// listed as unknown. One file for each pair, because builds of a shared directory can overlap.
pub(crate) fn record(workspace: &Path, build_dir: &Path) {
    let (repository, has_remote) = match build_lock::repository_of(workspace) {
        Some((dir, has_remote)) => (Some(dir), has_remote),
        None => (None, false),
    };
    let Some(device) = device_of(workspace) else { return };
    let origin = Origin {
        build_dir: build_dir.to_path_buf(),
        workspace: workspace.to_path_buf(),
        repository,
        has_remote,
        device,
        last_used_unix: now_secs(),
    };
    let dir = origins_dir();
    if fs::create_dir_all(&dir).is_ok() {
        let _ = build_lock::write_json(&dir.join(record_name(&origin)), &origin);
    }
}

fn record_name(origin: &Origin) -> String {
    format!(
        "{}-{}.json",
        build_lock::lock_name(&origin.build_dir),
        build_lock::lock_name(&origin.workspace)
    )
}

#[cfg(unix)]
fn device_of(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|meta| meta.dev())
}

#[cfg(not(unix))]
fn device_of(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().map(|_| 0)
}

/// What happens, or happened, to an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// Can be rebuilt, belongs to Scion, and nothing can use it again.
    Reclaimable,
    /// Kept on purpose.
    Protected,
    /// A process is using it.
    Active,
    /// Nothing proves who owns it or that it can be rebuilt.
    Unknown,
    /// Deleted by this command.
    Reclaimed,
    /// Could not be deleted.
    Failed,
}

/// One directory, and the one reason for its state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Item {
    /// Absolute path.
    pub path: PathBuf,
    /// `cargo-root`, `worktree-output`, `worktree` (nothing built in it) or `interrupted-cleanup`.
    pub kind: &'static str,
    /// What happens to it.
    pub state: State,
    /// Why.
    pub reason: String,
    /// The workspaces recorded for it.
    pub workspaces: Vec<PathBuf>,
    /// Sum of file lengths, counting a hard-linked file once.
    pub logical_bytes: u64,
    /// Blocks on disk, or `None` where the platform cannot tell.
    pub allocated_bytes: Option<u64>,
    /// Blocks that deleting it frees: not those of files with a hard link elsewhere.
    pub freed_bytes: Option<u64>,
    /// A command for what this one leaves to the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The worktree it is in. A process anywhere in that keeps it.
    #[serde(skip)]
    checkout: Option<PathBuf>,
}

impl Item {
    fn watched(&self) -> &Path {
        self.checkout.as_deref().unwrap_or(&self.path)
    }
}

/// What `scion storage reclaim` found or did.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    /// Whether anything could be deleted.
    pub applied: bool,
    /// Every directory looked at.
    pub items: Vec<Item>,
    /// Free bytes before, or `None` when `df` cannot tell.
    pub free_bytes_before: Option<u64>,
    /// Free bytes after.
    pub free_bytes_after: Option<u64>,
    /// Bytes the storage budget wants to stay free.
    pub reserve_bytes: u64,
    /// Whether less than the reserve is free, or nobody can tell.
    pub reserve_breached: bool,
}

/// Where to look, so that tests can point somewhere else.
struct Scope {
    targets: PathBuf,
    origins: PathBuf,
    harness: PathBuf,
    project: PathBuf,
    /// How long a finished worktree or a harness must have been idle.
    idle_secs: u64,
}

impl Scope {
    fn origins(&self) -> Vec<Origin> {
        children(&self.origins)
            .iter()
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .filter_map(|path| serde_json::from_slice(&fs::read(path).ok()?).ok())
            .collect()
    }

    fn forget(&self, build_dir: &Path) {
        for origin in self.origins().iter().filter(|o| o.build_dir == build_dir) {
            let _ = fs::remove_file(self.origins.join(record_name(origin)));
        }
    }

    /// Drops the records of projects that took their build directory along, as tests do.
    fn forget_what_is_gone(&self) {
        let gone = |path: &Path, device| is_gone(path, device) == Ok(true);
        for origin in self.origins() {
            let trash = trash_name(&origin.build_dir);
            if [&origin.workspace, &origin.build_dir, &trash].iter().all(|p| gone(p, origin.device)) {
                self.forget(&origin.build_dir);
            }
        }
    }
}

type Verdict = (State, String);

fn verdict(state: State, reason: impl Into<String>) -> Verdict {
    (state, reason.into())
}

/// Whether nothing is at `path`, on a disk that is there to be asked.
fn is_gone(path: &Path, device: u64) -> std::result::Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => return Ok(false),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("cannot look at {}: {err}", path.display())),
    }
    let nearest = path.ancestors().skip(1).find(|dir| dir.exists());
    if nearest.and_then(device_of) == Some(device) {
        Ok(true)
    } else {
        Err(format!("{} may be on a volume that is not mounted", path.display()))
    }
}

/// What a walk over a directory tells apart from its size.
#[derive(Default)]
struct Contents {
    /// The checkouts that built something in it.
    builders: BTreeSet<String>,
    signing: Option<PathBuf>,
}

fn look_into(path: &Path) -> (Usage, Contents) {
    let mut contents = Contents::default();
    let usage = usage(path, &[], &mut |file| {
        if file_name(file) == ".cargo-checkout" {
            let text = fs::read_to_string(file).unwrap_or_default();
            contents.builders.extend(text.lines().next().map(str::to_string));
        }
        let extension = file.extension().and_then(|ext| ext.to_str()).unwrap_or_default();
        if SIGNING.contains(&extension.to_ascii_lowercase().as_str()) {
            contents.signing.get_or_insert_with(|| file.to_path_buf());
        }
    });
    (usage, contents)
}

/// Something at the top of a build directory that Cargo does not put there.
fn foreign_entry(root: &Path) -> Option<PathBuf> {
    children(root).into_iter().find(|path| {
        let name = file_name(path);
        let cargos = name.starts_with(".cargo-")
            || matches!(name, "CACHEDIR.TAG" | ".rustc_info.json" | "tmp" | ".DS_Store");
        !cargos && !(is_real_dir(path) && cache::holds_profile(path))
    })
}

/// Judges a build directory in Cargo's store.
fn judge_root(scope: &Scope, root: &Path, origins: &[Origin], contents: &Contents) -> Verdict {
    use State::{Active, Protected, Reclaimable, Unknown};
    if file_name(root) == "shared-deps" {
        return verdict(Protected, "dependencies that every workspace on this machine shares");
    }
    if !is_real_dir(root) {
        return verdict(Unknown, "not a directory of its own; a link is never followed");
    }
    if origins.is_empty() {
        return verdict(Unknown, "no record of the workspace that builds into it");
    }
    let idle = |o: &Origin| now_secs().saturating_sub(o.last_used_unix) >= scope.idle_secs;
    let mut why = String::new();
    for origin in origins {
        let shown = origin.workspace.display();
        if origin.workspace.starts_with(&scope.harness) {
            if !idle(origin) {
                return verdict(Protected, "a `scion verify` harness in recent use");
            }
            why = "a `scion verify` harness nobody used lately; the next run rebuilds it".into();
            continue;
        }
        match is_gone(&origin.workspace, origin.device) {
            Ok(true) => {}
            Ok(false) => return verdict(Protected, format!("its workspace {shown} exists")),
            Err(err) => return verdict(Unknown, err),
        }
        if let Some(repository) = &origin.repository {
            if origin.has_remote {
                return verdict(
                    Unknown,
                    format!("{shown} is gone, but any other clone of its origin builds here too"),
                );
            }
            match is_gone(repository, origin.device) {
                Ok(true) => {}
                Ok(false) => {
                    let reason = format!("its repository {} exists", repository.display());
                    return verdict(Protected, reason);
                }
                Err(err) => return verdict(Unknown, err),
            }
        }
        why = format!("its workspace {shown} no longer exists");
    }
    if contents.builders.len() > origins.len() {
        return verdict(Unknown, "a workspace without a record has built here too");
    }
    if !cache::is_cargo_target(root) {
        return verdict(Unknown, "Cargo's marker files are missing");
    }
    if let Some(path) = foreign_entry(root) {
        return verdict(Unknown, format!("{} was not made by Cargo", path.display()));
    }
    if let Some(path) = &contents.signing {
        return verdict(Protected, format!("{} may be a signing file", path.display()));
    }
    if cache::profile_dirs(root).iter().any(|dir| file_name(dir) == "release") {
        return verdict(Protected, "holds a release build");
    }
    if cache::build_is_active(root) {
        return verdict(Active, "a build is running in it");
    }
    verdict(Reclaimable, why)
}

fn item(path: PathBuf, kind: &'static str, found: Verdict, size: &Usage) -> Item {
    Item {
        path,
        kind,
        state: found.0,
        reason: found.1,
        workspaces: Vec::new(),
        logical_bytes: size.logical,
        allocated_bytes: size.allocated,
        freed_bytes: size.freed,
        command: None,
        checkout: None,
    }
}

fn root_item(scope: &Scope, root: &Path, all: &[Origin]) -> Item {
    // What an interrupted cleanup left was judged before it got its name.
    if let Some(name) = file_name(root).strip_suffix(TRASH) {
        let original = root.with_file_name(name);
        let ours = is_real_dir(root) && all.iter().any(|o| o.build_dir == original);
        let found = if ours {
            verdict(State::Reclaimable, "an earlier cleanup was interrupted while deleting it")
        } else {
            verdict(State::Unknown, "named like an interrupted cleanup, but without a record")
        };
        return item(root.to_path_buf(), "interrupted-cleanup", found, &look_into(root).0);
    }
    let origins: Vec<Origin> = all.iter().filter(|o| o.build_dir == root).cloned().collect();
    let (size, contents) =
        if is_real_dir(root) { look_into(root) } else { Default::default() };
    let mut item = item(
        root.to_path_buf(),
        "cargo-root",
        judge_root(scope, root, &origins, &contents),
        &size,
    );
    item.workspaces = origins.into_iter().map(|o| o.workspace).collect();
    item
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        // `git status` would otherwise write to the index of a worktree that is not ours.
        .arg("--no-optional-locks")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// A linked worktree of the project's repository, and whether Git has it locked.
struct Worktree {
    path: PathBuf,
    locked: bool,
}

/// The linked worktrees, and the branch the main checkout is on.
fn linked_worktrees(project: &Path) -> (Vec<Worktree>, Option<String>) {
    let list = git(project, &["worktree", "list", "--porcelain", "-z"]).unwrap_or_default();
    let mut entries = list.split("\0\0");
    let value = |entry: &str, key: &str| {
        entry.split('\0').find_map(|line| line.strip_prefix(key)).map(str::to_string)
    };
    // The first is the main checkout.
    let branch = entries.next().and_then(|main| value(main, "branch "));
    let trees = entries.filter_map(|entry| {
        Some(Worktree {
            path: PathBuf::from(value(entry, "worktree ")?),
            locked: entry.split('\0').any(|line| line.split(' ').next() == Some("locked")),
        })
    });
    (trees.collect(), branch)
}

/// The branch finished work ends up on.
fn default_branch(dir: &Path) -> Option<String> {
    let exists = |name: &str| git(dir, &["rev-parse", "--verify", "--quiet", name]).is_some();
    git(dir, &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"])
        .map(|name| name.trim().to_string())
        .into_iter()
        .chain(["refs/heads/main".to_string(), "refs/heads/master".to_string()])
        .find(|name| exists(name))
}

/// When Git or Cargo last changed something in a worktree. `None` if nothing tells.
fn last_change(tree: &Path) -> Option<u64> {
    let git_dir = PathBuf::from(git(tree, &["rev-parse", "--absolute-git-dir"])?.trim());
    let mut paths = vec![git_dir.join("index"), git_dir.join("HEAD"), git_dir.join("logs/HEAD")];
    for profile in development_output(&tree.join("target")) {
        paths.extend(children(&profile));
        paths.push(profile);
    }
    paths
        .iter()
        .filter_map(|path| fs::symlink_metadata(path).ok()?.modified().ok())
        .filter_map(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|time| time.as_secs())
        .max()
}

/// The directories below a `target/` that a development build fills. Nothing else in it goes: not
/// release binaries, and not what tests or tools put there.
fn development_output(target: &Path) -> Vec<PathBuf> {
    let development = |dir: &PathBuf| {
        // Also what an interrupted cleanup renamed.
        let name = file_name(dir);
        let name = name.strip_suffix(TRASH).unwrap_or(name);
        is_real_dir(dir) && name != "release" && super::is_profile_dir(Path::new(name))
    };
    let mut out = Vec::new();
    for dir in children(target).into_iter().filter(|dir| is_real_dir(dir)) {
        if development(&dir) {
            out.push(dir);
        } else {
            out.extend(children(&dir).into_iter().filter(development));
        }
    }
    out
}

fn judge_worktree(
    scope: &Scope,
    tree: &Worktree,
    current: Option<&str>,
    origins: &[Origin],
) -> Verdict {
    use State::{Active, Protected, Reclaimable, Unknown};
    let path = &tree.path;
    if fs::canonicalize(path).ok() == fs::canonicalize(&scope.project).ok() {
        return verdict(Protected, "the worktree this command runs in");
    }
    if tree.locked {
        return verdict(Protected, "locked with `git worktree lock`");
    }
    match git(path, &["status", "--porcelain"]) {
        None => return verdict(Unknown, "`git status` fails in it"),
        Some(changes) if !changes.trim().is_empty() => {
            return verdict(Protected, "has uncommitted work");
        }
        Some(_) => {}
    }
    // Work also counts as merged once it is on the branch the main checkout has out.
    let branches: Vec<String> =
        default_branch(path).into_iter().chain(current.map(str::to_string)).collect();
    if branches.is_empty() {
        return verdict(Unknown, "the repository has no default branch to compare with");
    }
    let merged = |branch: &&String| {
        git(path, &["merge-base", "--is-ancestor", "HEAD", branch]).is_some()
    };
    let Some(branch) = branches.iter().find(merged) else {
        return verdict(Protected, format!("has commits that are not in {}", branches.join(" or ")));
    };
    let Some(changed) = last_change(path) else {
        return verdict(Unknown, "nothing tells when it was last used");
    };
    let last_used = origins.iter().map(|o| o.last_used_unix).fold(changed, u64::max);
    // A worktree somebody has just made looks finished too.
    let idle = now_secs().saturating_sub(last_used);
    if idle < scope.idle_secs {
        return verdict(Protected, format!("used {} day(s) ago", idle / DAY));
    }
    let target = path.join("target");
    if cache::build_is_active(&target) || origins.iter().any(|o| cache::build_is_active(&o.build_dir)) {
        return verdict(Active, "a build is running in it");
    }
    verdict(
        Reclaimable,
        format!("clean, merged into {branch}, and not used for {} day(s)", idle / DAY),
    )
}

fn worktree_items(scope: &Scope, all: &[Origin]) -> Vec<Item> {
    let mut items = Vec::new();
    let (trees, current) = linked_worktrees(&scope.project);
    for tree in trees.into_iter().filter(|tree| is_real_dir(&tree.path)) {
        let real = fs::canonicalize(&tree.path).unwrap_or_else(|_| tree.path.clone());
        let origins: Vec<Origin> =
            all.iter().filter(|o| o.workspace.starts_with(&real)).cloned().collect();
        let found = judge_worktree(scope, &tree, current.as_deref(), &origins);
        // The checkout can hold ignored files, such as keys, so removing it is not ours to do.
        let command = (found.0 == State::Reclaimable)
            .then(|| format!("git worktree remove '{}'", tree.path.display()));
        let target = tree.path.join("target");
        let output = if is_real_dir(&target) { development_output(&target) } else { Vec::new() };
        let mut of_tree = Vec::new();
        if output.is_empty() {
            let found = if found.0 == State::Reclaimable {
                verdict(State::Protected, format!("{}; it holds no build output", found.1))
            } else {
                found.clone()
            };
            let nothing = Usage { logical: 0, allocated: Some(0), freed: Some(0) };
            of_tree.push(item(tree.path.clone(), "worktree", found, &nothing));
        }
        for dir in output {
            let (size, contents) = look_into(&dir);
            let found = match &contents.signing {
                _ if found.0 != State::Reclaimable => found.clone(),
                Some(path) => {
                    verdict(State::Protected, format!("{} may be a signing file", path.display()))
                }
                None if !cache::is_cargo_target(&target) => {
                    verdict(State::Unknown, "Cargo's marker files are missing")
                }
                None => found.clone(),
            };
            of_tree.push(item(dir, "worktree-output", found, &size));
        }
        for mut item in of_tree {
            item.workspaces = origins.iter().map(|o| o.workspace.clone()).collect();
            item.command.clone_from(&command);
            item.checkout = Some(real.clone());
            items.push(item);
        }
    }
    items
}

/// Lists every build directory and worktree in `scope`. `open` is what processes have open.
fn plan(scope: &Scope, open: Option<&[PathBuf]>) -> Vec<Item> {
    let origins = scope.origins();
    let mut items: Vec<Item> = children(&scope.targets)
        .iter()
        .filter(|path| is_real_dir(path) || path.is_symlink())
        .map(|root| root_item(scope, root, &origins))
        .chain(worktree_items(scope, &origins))
        .collect();
    for item in items.iter_mut().filter(|item| item.state == State::Reclaimable) {
        (item.state, item.reason) = match open {
            None => verdict(State::Unknown, "`lsof` cannot tell whether a process uses it"),
            Some(open) if is_open(open, item.watched()) => {
                // Removing the checkout would pull the ground from under that process.
                item.command = None;
                verdict(State::Active, "a running process has a file or its directory in it")
            }
            Some(_) => continue,
        };
    }
    items.sort_by_key(|item| std::cmp::Reverse(item.allocated_bytes.unwrap_or(item.logical_bytes)));
    items
}

fn is_open(open: &[PathBuf], dir: &Path) -> bool {
    open.iter().any(|path| path.starts_with(dir))
}

/// Every file, executable and working directory that another process of this user has open.
fn open_paths() -> Option<Vec<PathBuf>> {
    let out = Command::new("lsof")
        .args(["-nPw", "-Fn", "-p"])
        .arg(format!("^{}", std::process::id()))
        .stdin(Stdio::null())
        .output()
        .ok()?;
    // Its exit code also reports processes it may not look at.
    let paths: Vec<PathBuf> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix("n/"))
        .map(|path| Path::new("/").join(path))
        .collect();
    (!paths.is_empty()).then_some(paths)
}

/// Deletes what is still reclaimable. The caller holds the store lock, so no Scion build runs.
fn apply(scope: &Scope, items: &mut [Item], open: &mut dyn FnMut() -> Option<Vec<PathBuf>>) {
    for item in items.iter_mut().filter(|item| item.state == State::Reclaimable) {
        let origins = scope.origins();
        // The plan may be minutes old.
        let again = if item.kind == "worktree-output" {
            worktree_items(scope, &origins).into_iter().find(|now| now.path == item.path)
        } else {
            item.path.exists().then(|| root_item(scope, &item.path, &origins))
        };
        let Some(again) = again else {
            (item.state, item.reason) = verdict(State::Unknown, "it is gone already");
            continue;
        };
        *item = again;
        if item.state != State::Reclaimable {
            continue;
        }
        (item.state, item.reason) = match delete(&item.path, item.watched(), open) {
            Ok(()) => {
                if item.kind == "cargo-root" {
                    scope.forget(&item.path);
                }
                (State::Reclaimed, std::mem::take(&mut item.reason))
            }
            Err(kept) => kept,
        };
    }
    scope.forget_what_is_gone();
}

fn trash_name(dir: &Path) -> PathBuf {
    dir.with_file_name(format!("{}{TRASH}", file_name(dir)))
}

/// Moves `dir` out of the way and deletes it, unless something uses it before or after the move.
/// Before the move, nothing may use `watched` either, which is `dir` or what contains it.
fn delete(
    dir: &Path,
    watched: &Path,
    open: &mut dyn FnMut() -> Option<Vec<PathBuf>>,
) -> std::result::Result<(), Verdict> {
    let failed = |err: io::Error| verdict(State::Failed, format!("{}: {err}", dir.display()));
    let mut in_use = |path: &Path| match open() {
        None => Err(verdict(State::Unknown, "`lsof` cannot tell whether a process uses it")),
        Some(open) if is_open(&open, path) => {
            Err(verdict(State::Active, "a running process has a file or its directory in it"))
        }
        Some(_) => Ok(()),
    };
    // A plain `cargo` does not know Scion's lock, but it takes these.
    let mut locks = Vec::new();
    for profile in cache::profile_dirs(dir).into_iter().chain([dir.to_path_buf()]) {
        let held = cache::lock_profile_dir(&profile)
            .ok_or_else(|| verdict(State::Active, "a build is running in it"))?;
        locks.extend(held);
    }
    in_use(watched)?;
    if file_name(dir).ends_with(TRASH) {
        return fs::remove_dir_all(dir).map_err(failed);
    }
    let trash = trash_name(dir);
    if fs::symlink_metadata(&trash).is_ok() {
        fs::remove_dir_all(&trash).map_err(failed)?;
    }
    fs::rename(dir, &trash).map_err(failed)?;
    if let Err(kept) = in_use(&trash) {
        // Unless a new build has made the directory again.
        if fs::symlink_metadata(dir).is_err() {
            fs::rename(&trash, dir).map_err(failed)?;
        }
        return Err(kept);
    }
    fs::remove_dir_all(&trash).map_err(failed)
}

/// Entry point for `scion storage reclaim`.
pub(super) fn run(args: &[String]) -> Result<()> {
    let (mut json, mut applied, mut days) = (false, false, cache::DEFAULT_MAX_AGE_DAYS);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--apply" => applied = true,
            "--dry-run" => applied = false,
            "--days" => {
                let value = args.next().ok_or("--days needs a value")?;
                days = value.parse().map_err(|_| "--days needs a number")?;
            }
            other => return Err(format!("unexpected argument `{other}`\n{USAGE}").into()),
        }
    }
    let targets = cargo_home().join("targets");
    let scope = Scope {
        targets: fs::canonicalize(&targets).unwrap_or(targets),
        origins: origins_dir(),
        harness: fs::canonicalize(harness_dir()).unwrap_or_else(|_| harness_dir()),
        project: fs::canonicalize(".")?,
        idle_secs: days.saturating_mul(DAY),
    };
    let free_bytes_before = free_disk_bytes(&home_dir());
    let mut items = plan(&scope, open_paths().as_deref());
    if applied {
        let _lock = hold_for_cleanup("scion storage reclaim")?;
        apply(&scope, &mut items, &mut open_paths);
    }
    let free_bytes_after = if applied { free_disk_bytes(&home_dir()) } else { free_bytes_before };
    let reserve_bytes = (load_budget().min_free_gb * super::GIB) as u64;
    let report = Report {
        applied,
        items,
        free_bytes_before,
        free_bytes_after,
        reserve_bytes,
        reserve_breached: free_bytes_after.is_none_or(|free| free < reserve_bytes),
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print(&report);
    }
    let failed: Vec<&str> = report
        .items
        .iter()
        .filter(|item| item.state == State::Failed)
        .map(|item| item.reason.as_str())
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("could not remove:\n  {}", failed.join("\n  ")).into())
    }
}

fn print(report: &Report) {
    let shown = |bytes: Option<u64>| bytes.map_or_else(|| "unknown".to_string(), format_bytes);
    let mut totals: HashMap<&str, u64> = HashMap::new();
    for item in &report.items {
        let state = match item.state {
            State::Reclaimable => "reclaimable",
            State::Protected => "protected",
            State::Active => "active",
            State::Unknown => "unknown",
            State::Reclaimed => "reclaimed",
            State::Failed => "FAILED",
        };
        *totals.entry(state).or_default() += item.freed_bytes.unwrap_or_default();
        println!("{state:<12} {:>10}  {}", shown(item.freed_bytes), item.path.display());
        println!("{:<24} {}", "", item.reason);
        if let Some(command) = &item.command {
            println!("{:<24} to remove the checkout as well: {command}", "");
        }
    }
    let total = |state: &str| format_bytes(totals.get(state).copied().unwrap_or_default());
    if report.applied {
        println!("reclaimed {}", total("reclaimed"));
    } else {
        println!("would reclaim {}; nothing was deleted, pass --apply to do it", total("reclaimable"));
    }
    println!(
        "free disk {}, reserve {}{}",
        shown(report.free_bytes_after),
        format_bytes(report.reserve_bytes),
        if report.reserve_breached { " (BREACHED)" } else { "" }
    );
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let name = format!(
                "scion-reclaim-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let dir = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&dir);
            for sub in ["targets", "origins", "harness", "project", "apps"] {
                fs::create_dir_all(dir.join(sub)).unwrap();
            }
            Self(fs::canonicalize(dir).unwrap())
        }

        fn scope(&self) -> Scope {
            Scope {
                targets: self.0.join("targets"),
                origins: self.0.join("origins"),
                harness: self.0.join("harness"),
                project: self.0.join("project"),
                idle_secs: 7 * DAY,
            }
        }

        fn file(&self, path: &str, text: &str) -> PathBuf {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        /// A build directory as Cargo leaves it, with one unit.
        fn root(&self, name: &str) -> PathBuf {
            let tag = "Signature: 8a477f597d28d172789f06886806bc55\n# created by cargo\n";
            self.file(&format!("targets/{name}/CACHEDIR.TAG"), tag);
            self.file(&format!("targets/{name}/debug/.cargo-build-lock"), "");
            let unit = format!("targets/{name}/debug/build/app/0123456789abcdef");
            self.file(&format!("{unit}/.cargo-checkout"), "aaaaaaaaaaaaaaaa");
            self.file(&format!("{unit}/out/app"), &"x".repeat(9000));
            self.0.join("targets").join(name)
        }

        fn origin(&self, root: &Path, workspace: &str) -> Origin {
            let origin = Origin {
                build_dir: root.to_path_buf(),
                workspace: self.0.join(workspace),
                repository: None,
                has_remote: false,
                device: device_of(&self.0).unwrap(),
                last_used_unix: now_secs() - 30 * DAY,
            };
            self.write(&origin);
            origin
        }

        fn write(&self, origin: &Origin) {
            let path = self.0.join("origins").join(record_name(origin));
            build_lock::write_json(&path, origin).unwrap();
        }

        fn state(&self, root: &Path) -> (State, String) {
            let items = plan(&self.scope(), Some(&[]));
            let item = items.into_iter().find(|item| item.path == root).unwrap();
            (item.state, item.reason)
        }

        #[track_caller]
        fn expect(&self, root: &Path, state: State, reason: &str) {
            let found = self.state(root);
            assert!(found.0 == state && found.1.contains(reason), "{found:?}, not {state:?} {reason}");
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn nothing_open() -> Option<Vec<PathBuf>> {
        Some(vec![PathBuf::from("/dev/null")])
    }

    #[test]
    fn only_a_recorded_root_without_its_workspace_goes() {
        let fixture = Fixture::new();
        let dead = fixture.root("dead-00000001");
        fixture.origin(&dead, "apps/dead");
        let alive = fixture.root("alive-00000002");
        fixture.origin(&alive, "apps/alive");
        fs::create_dir_all(fixture.0.join("apps/alive")).unwrap();
        let nobody = fixture.root("nobody-00000003");
        let shared = fixture.root("shared-deps");
        fixture.origin(&shared, "apps/dead");
        // One of two workspaces is enough to keep what both use.
        let both = fixture.root("both-00000004");
        fixture.origin(&both, "apps/dead");
        fixture.origin(&both, "apps/alive");

        fixture.expect(&dead, State::Reclaimable, "no longer exists");
        fixture.expect(&alive, State::Protected, "exists");
        fixture.expect(&nobody, State::Unknown, "no record");
        fixture.expect(&shared, State::Protected, "shares");
        fixture.expect(&both, State::Protected, "exists");

        let scope = fixture.scope();
        let mut items = plan(&scope, Some(&[]));
        assert!(dead.is_dir(), "a plan deletes nothing");
        apply(&scope, &mut items, &mut nothing_open);
        assert!(!dead.exists());
        assert!([&alive, &nobody, &shared, &both].iter().all(|root| root.join("debug").is_dir()));
        let reclaimed: Vec<_> = items.iter().filter(|i| i.state == State::Reclaimed).collect();
        assert_eq!(reclaimed.len(), 1);
        assert!(reclaimed[0].freed_bytes.unwrap() >= 9000);
        assert_eq!(scope.origins().iter().filter(|o| o.build_dir == dead).count(), 0);
        assert_eq!(children(&scope.targets).len(), 4, "nothing is left under another name");
    }

    #[test]
    fn what_cannot_be_rebuilt_or_attributed_stays() {
        let fixture = Fixture::new();
        let case = |name: &str| {
            let root = fixture.root(name);
            fixture.origin(&root, "apps/dead");
            root
        };
        let release = case("a-00000001");
        fixture.file("targets/a-00000001/aarch64-apple-ios/release/.cargo-build-lock", "");
        fixture.expect(&release, State::Protected, "release build");

        let signing = case("b-00000002");
        fixture.file("targets/b-00000002/tmp/store.JKS", "");
        fixture.expect(&signing, State::Protected, "signing file");

        let evidence = case("c-00000003");
        fixture.file("targets/c-00000003/evidence/run.json", "");
        fixture.expect(&evidence, State::Unknown, "not made by Cargo");

        let marker = case("d-00000004");
        fs::remove_file(marker.join("CACHEDIR.TAG")).unwrap();
        fixture.expect(&marker, State::Unknown, "marker files");

        let stranger = case("e-00000005");
        fixture.file(
            "targets/e-00000005/debug/build/app/fedcba9876543210/.cargo-checkout",
            "bbbbbbbbbbbbbbbb\nbound",
        );
        fixture.expect(&stranger, State::Unknown, "without a record");

        // The volume of the workspace is not mounted.
        let away = fixture.root("f-00000006");
        let mut origin = fixture.origin(&away, "apps/dead");
        origin.device += 1;
        fixture.write(&origin);
        fixture.expect(&away, State::Unknown, "not mounted");

        let mut items = plan(&fixture.scope(), Some(&[]));
        apply(&fixture.scope(), &mut items, &mut nothing_open);
        assert!([release, signing, evidence, marker, stranger, away].iter().all(|r| r.is_dir()));
    }

    #[test]
    fn a_repository_keeps_the_root_its_worktrees_share() {
        let fixture = Fixture::new();
        let root = fixture.root("repo-00000001");
        let git_dir = fixture.0.join("apps/main/.git");
        fs::create_dir_all(&git_dir).unwrap();
        let mut origin = fixture.origin(&root, "apps/worktree");
        origin.repository = Some(git_dir.clone());
        fixture.write(&origin);
        fixture.expect(&root, State::Protected, "repository");
        fs::remove_dir_all(fixture.0.join("apps/main")).unwrap();
        fixture.expect(&root, State::Reclaimable, "no longer exists");
        origin.has_remote = true;
        fixture.write(&origin);
        fixture.expect(&root, State::Unknown, "clone");
    }

    #[test]
    fn a_verify_harness_goes_once_it_is_idle() {
        let fixture = Fixture::new();
        let root = fixture.root("scion-verify-harness-00000001");
        fs::create_dir_all(fixture.0.join("harness/0")).unwrap();
        let mut origin = fixture.origin(&root, "harness/0");
        fixture.expect(&root, State::Reclaimable, "nobody used lately");
        origin.last_used_unix = now_secs();
        fixture.write(&origin);
        fixture.expect(&root, State::Protected, "recent use");
    }

    #[test]
    fn a_link_is_never_followed_out_of_the_store() {
        let fixture = Fixture::new();
        let outside = fixture.file("outside/keep", "keep");
        let link = fixture.0.join("targets/linked-00000001");
        std::os::unix::fs::symlink(outside.parent().unwrap(), &link).unwrap();
        fixture.origin(&link, "apps/dead");
        fixture.expect(&link, State::Unknown, "never followed");

        let root = fixture.root("dead-00000002");
        fixture.origin(&root, "apps/dead");
        std::os::unix::fs::symlink(outside.parent().unwrap(), root.join("debug/build/out")).unwrap();
        let mut items = plan(&fixture.scope(), Some(&[]));
        apply(&fixture.scope(), &mut items, &mut nothing_open);
        assert!(!root.exists() && link.is_symlink());
        assert_eq!(fs::read_to_string(outside).unwrap(), "keep");
    }

    #[test]
    fn a_workspace_that_comes_back_after_the_scan_keeps_its_root() {
        let fixture = Fixture::new();
        let root = fixture.root("app-00000001");
        fixture.origin(&root, "apps/app");
        let mut items = plan(&fixture.scope(), Some(&[]));
        assert_eq!(items[0].state, State::Reclaimable);
        fs::create_dir_all(fixture.0.join("apps/app")).unwrap();
        apply(&fixture.scope(), &mut items, &mut nothing_open);
        assert_eq!(items[0].state, State::Protected, "{items:?}");
        assert!(root.is_dir());
    }

    #[test]
    fn a_build_that_starts_after_the_scan_keeps_its_root() {
        let fixture = Fixture::new();
        let root = fixture.root("app-00000001");
        fixture.origin(&root, "apps/app");
        let mut items = plan(&fixture.scope(), Some(&[]));
        let lock = fs::File::open(root.join("debug/.cargo-build-lock")).unwrap();
        lock.lock().unwrap();
        apply(&fixture.scope(), &mut items, &mut nothing_open);
        assert_eq!(items[0].state, State::Active, "{items:?}");
        assert_eq!(delete(&root, &root, &mut nothing_open).unwrap_err().0, State::Active);
        assert!(root.is_dir());
    }

    #[test]
    fn a_process_that_starts_during_the_delete_keeps_its_root() {
        let fixture = Fixture::new();
        let root = fixture.root("app-00000001");
        let trash = fixture.0.join(format!("targets/app-00000001{TRASH}"));
        // It opens the file after the first look, so only the second one, after the move, sees it.
        let mut looks = 0;
        let mut open = || {
            looks += 1;
            Some(vec![if looks == 1 { "/dev/null".into() } else { trash.join("debug/build/app") }])
        };
        assert_eq!(delete(&root, &root, &mut open).unwrap_err().0, State::Active);
        assert!(root.join("debug/build/app").is_dir() && !trash.exists());
        // A process that another test is starting can hold a copy of Cargo's lock for a moment.
        let settled = |open: &mut dyn FnMut() -> Option<Vec<PathBuf>>| {
            (0..500)
                .map(|_| {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    delete(&root, &root, open)
                })
                .find(|result| !matches!(result, Err((State::Active, _))))
                .unwrap()
        };
        assert_eq!(settled(&mut || None).unwrap_err().0, State::Unknown);
        assert!(root.is_dir());
        settled(&mut nothing_open).unwrap();
        assert!(!root.exists() && !trash.exists());
    }

    #[test]
    fn an_interrupted_cleanup_is_finished_only_with_a_record() {
        let fixture = Fixture::new();
        let ours = fixture.root(&format!("app-00000001{TRASH}"));
        fixture.origin(&fixture.0.join("targets/app-00000001"), "apps/app");
        let other = fixture.root(&format!("other-00000002{TRASH}"));
        let mut items = plan(&fixture.scope(), Some(&[]));
        apply(&fixture.scope(), &mut items, &mut nothing_open);
        assert!(!ours.exists() && other.is_dir());
        assert!(fixture.scope().origins().is_empty(), "its record has done its work");
    }

    #[test]
    fn lsof_sees_what_another_process_has_open() {
        let fixture = Fixture::new();
        let path = fixture.file("targets/app-00000001/debug/open", "");
        let mut child = Command::new("sleep")
            .arg("60")
            .stdin(fs::File::open(&path).unwrap())
            .spawn()
            .unwrap();
        let open = open_paths();
        child.kill().unwrap();
        child.wait().unwrap();
        // Without `lsof` nothing is reclaimable, which the test above covers.
        if let Some(open) = open {
            assert!(is_open(&open, &fixture.0.join("targets/app-00000001")));
            assert!(!is_open(&open, &fixture.0.join("targets/app-0000000")));
        }
    }

    #[test]
    fn only_a_finished_idle_worktree_loses_its_development_output() {
        let fixture = Fixture::new();
        let project = fixture.0.join("project");
        let git = |dir: &Path, args: &[&str]| {
            let out = Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(dir)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        git(&project, &["init", "-q", "-b", "main"]);
        fixture.file("project/.gitignore", "target/\n");
        git(&project, &["add", "."]);
        git(&project, &["commit", "-qm", "first"]);
        let names = ["merged", "integrated", "dirty", "ahead", "fresh", "recorded", "locked", "unmarked"];
        for name in names {
            let path = fixture.0.join("trees").join(name);
            git(&project, &["worktree", "add", "-q", "-b", name, path.to_str().unwrap()]);
            fixture.file(&format!("trees/{name}/target/.rustc_info.json"), "{}");
            fixture.file(&format!("trees/{name}/target/debug/app"), "binary");
            fixture.file(&format!("trees/{name}/target/aarch64-apple-ios/release/app"), "shipped");
            fixture.file(&format!("trees/{name}/target/evidence/run.json"), "{}");
            if name == "recorded" {
                let mut origin = fixture.origin(&path.join("target"), "trees/recorded");
                origin.last_used_unix = now_secs();
                fixture.write(&origin);
            }
        }
        fixture.file("trees/dirty/notes.txt", "not committed");
        fs::remove_file(fixture.0.join("trees/unmarked/target/.rustc_info.json")).unwrap();
        for name in ["ahead", "integrated"] {
            let tree = fixture.0.join("trees").join(name);
            git(&tree, &["commit", "-qm", name, "--allow-empty"]);
        }
        // Not on the default branch yet, but on the one the main checkout is on.
        git(&project, &["checkout", "-qb", "next"]);
        git(&project, &["merge", "-q", "integrated"]);
        git(&project, &["worktree", "lock", fixture.0.join("trees/locked").to_str().unwrap()]);

        let output = |name: &str| fixture.0.join("trees").join(name).join("target/debug");
        let month_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * DAY);
        let age = |name: &str| {
            let git_dir = project.join(".git/worktrees").join(name);
            let of_git = ["index", "HEAD", "logs/HEAD"].map(|file| git_dir.join(file));
            for path in of_git.into_iter().chain([output(name).join("app"), output(name)]) {
                fs::File::open(path).unwrap().set_modified(month_ago).unwrap();
            }
        };
        names.iter().filter(|name| **name != "fresh").for_each(|name| age(name));
        fixture.expect(&output("merged"), State::Reclaimable, "merged into refs/heads/main");
        fixture.expect(&output("dirty"), State::Protected, "uncommitted");
        fixture.expect(&output("ahead"), State::Protected, "commits that are not in");
        fixture.expect(&output("fresh"), State::Protected, "0 day(s) ago");
        fixture.expect(&output("locked"), State::Protected, "locked");
        fixture.expect(&output("recorded"), State::Protected, "0 day(s) ago");
        fixture.expect(&output("integrated"), State::Reclaimable, "merged into refs/heads/next");
        fixture.expect(&output("unmarked"), State::Unknown, "marker files");
        // A shell in the checkout is enough to keep its output, at the scan and at the delete.
        let shell = vec![fixture.0.join("trees/merged")];
        let state = |items: &[Item]| {
            items.iter().find(|item| item.path == output("merged")).map(|item| item.state)
        };
        assert_eq!(state(&plan(&fixture.scope(), Some(&shell))), Some(State::Active));
        let mut items = plan(&fixture.scope(), Some(&[]));
        items.retain(|item| item.path == output("merged"));
        apply(&fixture.scope(), &mut items, &mut || Some(shell.clone()));
        assert_eq!(state(&items), Some(State::Active));
        assert!(output("merged").is_dir());

        let mut items = plan(&fixture.scope(), Some(&[]));
        // Work that starts between the scan and the delete counts as well.
        let late = fixture.file("trees/merged/late.txt", "");
        fixture.file("trees/integrated/late.txt", "");
        apply(&fixture.scope(), &mut items, &mut nothing_open);
        assert!(output("merged").is_dir());
        fs::remove_file(late).unwrap();
        let mut items = plan(&fixture.scope(), Some(&[]));
        apply(&fixture.scope(), &mut items, &mut nothing_open);
        for name in names {
            let target = fixture.0.join("trees").join(name).join("target");
            assert_eq!(target.join("debug").exists(), name != "merged", "{name}");
            assert!(target.join("aarch64-apple-ios/release/app").is_file(), "{name}");
            assert!(target.join("evidence/run.json").is_file(), "{name}");
            assert!(target.parent().unwrap().join(".gitignore").is_file(), "{name}");
        }
    }
}
