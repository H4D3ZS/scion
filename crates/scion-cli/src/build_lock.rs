//! One atomic lock around every operation that writes or deletes Cargo artifacts.
//!
//! Cargo's own build lock covers compilation only: it is released before the test binaries it
//! built are executed, so another Cargo process can replace or delete them first. This lock is
//! held for the whole operation, in every `scion` process and MCP tool call, and by anything run
//! through `scion build-lock run -- <command>`.
//!
//! **What is locked.** A build takes an exclusive lock on each artifact root it writes and a shared
//! lock on the machine-wide store. The roots are the workspace, the target directory, and the
//! repository, because a Cargo with a shared store gives all worktrees and clones of a repository
//! one set of intermediates. Cleanup takes the store lock exclusively. Builds of unrelated projects
//! therefore run in parallel, and nothing is deleted while any of them runs.
//!
//! **Automatic cleanup.** Such a Cargo also deletes other projects' artifacts at the end of a
//! build. Commands run here have that turned off through [`GC_ENV`]. Whoever took the lock on a build
//! directory clears it of what earlier builds left before releasing the lock, at most once an hour,
//! unless a test or program that Cargo is running from that directory started it.
//!
//! **Liveness.** The locks are kernel advisory locks on files in `~/.scion/locks`, which are never
//! unlinked. The kernel releases them however the holder dies. Std opens files close-on-exec, so
//! no child inherits a lock. The process group of each command is recorded in `groups/`: while
//! anything in it runs, the roots stay busy, whether `scion` was killed or its command ended first.
//! A daemon that starts a group of its own is not waited for.
//!
//! **Re-entrancy.** Children receive the holder's nonce in [`TOKEN_ENV`]. It is honoured only
//! while the root's record carries the same nonce and its lock is still held. All children of one
//! holder carry the same nonce, so commands they run side by side, such as two recipes of
//! `scion build-lock run -- make -j2`, do not exclude each other.
//!
//! Raw `cargo`, IDEs and rust-analyzer do not take this lock. See `docs/BUILD_TOOLCHAIN.md`.

use std::cell::RefCell;
use std::fs::{self, File, TryLockError};
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::marker::PhantomData;
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::paths::scion_home;

/// Exit code when a lock could not be taken in time (`EX_TEMPFAIL`: retrying may succeed).
pub const CONTENTION_EXIT: u8 = 75;

/// Carries the holders' nonces to child processes.
pub const TOKEN_ENV: &str = "SCION_BUILD_LOCK_TOKEN";

/// Seconds to wait for a lock: `0` never waits, unset waits without limit.
pub const TIMEOUT_ENV: &str = "SCION_BUILD_LOCK_TIMEOUT";

/// Cargo's `build.gc.enabled`. Every Cargo without the setting ignores it.
const GC_ENV: &str = "CARGO_BUILD_GC_ENABLED";

/// How long a nested operation waits for a root its parent does not hold. It is bounded because
/// two parents could each be waiting for the other's root.
const NESTED_TIMEOUT: Duration = Duration::from_secs(600);

/// How long a cancelled process group gets to exit before it is killed.
const GRACE: Duration = Duration::from_secs(3);

const POLL: Duration = Duration::from_millis(50);
const PROGRESS: Duration = Duration::from_secs(15);
const STORE: &str = "store";
const USAGE: &str = "usage: scion build-lock run [--dir <path>] [--timeout <secs>] [--no-wait] [--json] -- <command...>\n       scion build-lock status [--dir <path>] [--json]";

/// Who holds a lock, as recorded beside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    /// Process that took the lock.
    pub pid: u32,
    /// What it is doing.
    pub command: String,
    /// Artifact root the lock protects.
    pub root: PathBuf,
    /// When it took the lock, in milliseconds since the Unix epoch.
    pub acquired_unix_ms: u64,
    /// Identifies this acquisition.
    nonce: String,
}

/// A process group running under a lock.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Group {
    pgid: u32,
    started_unix_ms: u64,
    /// Every nonce its environment carries.
    token: String,
    roots: Vec<PathBuf>,
}

/// Why a lock was not taken.
#[derive(Clone, Debug, Serialize)]
pub struct Contention {
    /// Always `build-lock-contention`.
    pub error: &'static str,
    /// Artifact root that is busy.
    pub root: PathBuf,
    /// Who holds it, when they have recorded it.
    pub holder: Option<Holder>,
    /// A process group still running after the `scion` that started it ended.
    pub orphaned_process_group: Option<u32>,
    /// How long this process waited.
    pub waited_ms: u64,
}

impl std::fmt::Display for Contention {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let root = self.root.display();
        if let Some(pgid) = self.orphaned_process_group {
            return write!(
                f,
                "{root} is still being built by process group {pgid}, left behind by an \
                 earlier scion command (stop it with `kill -TERM -{pgid}`)"
            );
        }
        match &self.holder {
            Some(holder) => write!(
                f,
                "{root} is in use by pid {} (`{}`, running for {}s)",
                holder.pid,
                holder.command,
                now_ms().saturating_sub(holder.acquired_unix_ms) / 1000
            ),
            None => write!(f, "{root} is in use by another scion build"),
        }
    }
}

/// Failure to take a lock.
#[derive(Clone, Debug)]
pub enum LockError {
    /// Something else holds it.
    Busy(Box<Contention>),
    /// The caller gave up (an MCP cancellation or disconnect).
    Cancelled,
    /// Cleanup was started from inside a build, which it would have to wait for.
    CleanupInsideBuild,
    /// The lock files could not be used.
    Io(String),
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy(busy) => write!(f, "build lock: {busy}"),
            Self::Cancelled => f.write_str("build lock: cancelled while waiting"),
            Self::CleanupInsideBuild => {
                f.write_str("build lock: cannot clean from inside a command that holds the build lock")
            }
            Self::Io(err) => write!(f, "build lock: {err}"),
        }
    }
}

impl std::error::Error for LockError {}

impl From<LockError> for String {
    fn from(err: LockError) -> Self {
        err.to_string()
    }
}

impl From<LockError> for io::Error {
    fn from(err: LockError) -> Self {
        Self::other(err)
    }
}

/// Whether the last lock this process asked for stayed busy. `scion` then exits with [`CONTENTION_EXIT`].
pub fn contended() -> bool {
    CONTENDED.load(Ordering::Relaxed)
}

static CONTENDED: AtomicBool = AtomicBool::new(false);

#[derive(Clone)]
struct Held {
    dir: PathBuf,
    root: PathBuf,
    nonce: String,
}

thread_local! {
    /// What this thread holds. Another thread is a separate builder and must wait.
    static HELD: RefCell<Vec<Held>> = const { RefCell::new(Vec::new()) };
}

/// A file under an advisory lock. Dropping it releases the lock.
///
/// Closing the file is not enough. The lock belongs to the open file, which a child that another
/// thread is just starting shares until its `exec`, so it would outlive the holder by milliseconds
/// and the next to ask would be told that a build is running.
pub(crate) struct FileLock(File);

impl FileLock {
    /// Takes the lock if nothing else holds it.
    pub(crate) fn try_exclusive(file: File) -> Result<Self, TryLockError> {
        file.try_lock().map(|()| Self(file))
    }

    /// Takes the lock unless something holds it exclusively.
    fn try_shared(file: File) -> Result<Self, TryLockError> {
        file.try_lock_shared().map(|()| Self(file))
    }

    /// The open file as a child between `fork` and `exec` has it.
    #[cfg(test)]
    pub(crate) fn inherited(&self) -> File {
        self.0.try_clone().unwrap()
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// A locked file, and its holder record if it has one.
type LockedFile = (FileLock, Option<PathBuf>);

/// A held lock. Dropping it releases it.
#[must_use = "the lock is released when this is dropped"]
pub struct BuildLock {
    dir: PathBuf,
    nonce: String,
    files: Vec<LockedFile>,
    /// Where the build writes its intermediates, and whether to be silent about clearing them.
    build_dir: Option<(PathBuf, bool)>,
    /// [`HELD`] belongs to the thread that took the lock.
    _thread: PhantomData<*const ()>,
}

impl Drop for BuildLock {
    fn drop(&mut self) {
        // Before unlocking, so that no other build is reading what goes.
        if let Some((build_dir, quiet)) = self.build_dir.take() {
            crate::storage::clean_after_build(&build_dir, quiet);
        }
        for (file, record) in self.files.drain(..) {
            // The record goes first: once unlocked, it could be the next holder's.
            if let Some(record) = record {
                let _ = fs::remove_file(record);
            }
            drop(file);
        }
        HELD.with_borrow_mut(|held| held.retain(|h| h.nonce != self.nonce || h.dir != self.dir));
    }
}

/// Locks everything a Cargo build of the project at `dir` writes: its workspace, the target
/// directory Cargo reports, and `target_dir` when the caller chooses one.
///
/// Waits as [`TIMEOUT_ENV`] says. Taking a lock this process or a parent already holds succeeds.
pub fn hold(dir: &Path, target_dir: Option<&Path>, label: &str) -> Result<BuildLock, LockError> {
    hold_within(dir, target_dir, label, configured_timeout()?)
}

/// Locks `dir` alone, for a project that is about to be generated and that Cargo cannot read yet.
pub(crate) fn hold_directory(dir: &Path, label: &str) -> Result<BuildLock, LockError> {
    acquire(&lock_dir(), &[canonical(dir)], label, configured_timeout()?)
}

fn hold_within(
    dir: &Path,
    target_dir: Option<&Path>,
    label: &str,
    wait: Wait,
) -> Result<BuildLock, LockError> {
    let (roots, origin) = artifact_roots(dir, target_dir)?;
    let mut lock = acquire(&lock_dir(), &roots, label, wait)?;
    if let Some((workspace, build_dir)) = origin {
        crate::storage::reclaim::record(&workspace, &build_dir);
        // A nested command leaves it to the one that holds the root.
        let record = record_path(&lock.dir, &build_dir);
        if lock.files.iter().any(|(_, own)| own.as_ref() == Some(&record)) {
            lock.build_dir = Some((build_dir, wait.quiet));
        }
    }
    Ok(lock)
}

/// Where Cargo keeps the intermediates of the project at `dir`.
pub(crate) fn build_dir_of(dir: &Path) -> Result<PathBuf, LockError> {
    let (_, origin) = artifact_roots(dir, None)?;
    origin
        .map(|(_, build)| build)
        .ok_or_else(|| LockError::Io(format!("{} is not in a Cargo project", dir.display())))
}

/// Whether the Cargo whose test or program this process descends from keeps its intermediates in
/// `build_dir`. It holds no lock then, and may still need all it planned with, such as for doctests.
pub(crate) fn outer_cargo_uses(build_dir: &Path) -> bool {
    std::env::var_os("CARGO_MANIFEST_DIR")
        .is_some_and(|dir| build_dir_of(Path::new(&dir)).is_ok_and(|outer| outer == build_dir))
}

/// What to lock, and the workspace with its directory of intermediates if Cargo knows them.
type ArtifactRoots = (Vec<PathBuf>, Option<(PathBuf, PathBuf)>);

/// Locks out every build on this machine while artifacts are deleted.
pub fn hold_for_cleanup(label: &str) -> Result<BuildLock, LockError> {
    acquire(&lock_dir(), &[], label, configured_timeout()?)
}

/// [`hold_for_cleanup`] for background work: silent, and gives up after `timeout`.
pub(crate) fn hold_for_cleanup_within(label: &str, timeout: Duration) -> Result<BuildLock, LockError> {
    acquire(&lock_dir(), &[], label, Wait { limit: Some(timeout), quiet: true })
}

#[derive(Clone, Copy)]
struct Wait {
    limit: Option<Duration>,
    quiet: bool,
}

fn configured_timeout() -> Result<Wait, LockError> {
    let limit = match std::env::var(TIMEOUT_ENV) {
        Ok(value) if !value.trim().is_empty() => Some(value.trim().parse().map_err(|_| {
            LockError::Io(format!("{TIMEOUT_ENV} must be whole seconds, not `{value}`"))
        })?),
        _ => None,
    };
    Ok(Wait { limit: limit.map(Duration::from_secs), quiet: false })
}

fn lock_dir() -> PathBuf {
    scion_home().join("locks")
}

/// The roots two builds must not share: the workspace and its target directories.
///
/// A project Cargo cannot describe is an error, because a lock on a guess would exclude nobody.
fn artifact_roots(dir: &Path, target_dir: Option<&Path>) -> Result<ArtifactRoots, LockError> {
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    if !dir.is_dir() {
        return Err(LockError::Io(format!(
            "{} is not a directory",
            dir.display()
        )));
    }
    let in_project = canonical(dir)
        .ancestors()
        .any(|dir| dir.join("Cargo.toml").is_file());
    let (workspace, target, build) = if in_project {
        cargo_directories(dir).map_err(|err| {
            LockError::Io(format!(
                "cannot tell where a build of {} writes: {err}",
                dir.display()
            ))
        })?
    } else {
        (dir.to_path_buf(), dir.join("target"), None)
    };
    // Both, because a Cargo can ignore the directory it is given.
    let mut roots = vec![canonical(&workspace), canonical(&target)];
    let origin = in_project
        .then(|| (roots[0].clone(), canonical(build.as_deref().unwrap_or(&target))));
    roots.extend(target_dir.map(canonical));
    roots.extend(main_checkout_of(&roots[0]));
    roots.extend(remote_identity(&roots[0]));
    roots.sort();
    roots.dedup();
    // `build.build-dir` can give several workspaces one directory of intermediates. Last, so a
    // conflict is reported on the workspace first.
    if let Some(build) = build
        .as_deref()
        .map(canonical)
        .filter(|build| !roots.contains(build))
    {
        roots.push(build);
    }
    Ok((roots, origin))
}

/// The workspace, its target directory and, from a Cargo that reports one, its build directory.
fn cargo_directories(dir: &Path) -> Result<(PathBuf, PathBuf, Option<PathBuf>), String> {
    let out = Command::new("cargo")
        .args([
            "metadata",
            "--no-deps",
            "--offline",
            "--format-version",
            "1",
        ])
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("could not run cargo: {err}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "cargo metadata failed ({}): {}",
            out.status,
            why.trim()
        ));
    }
    let metadata: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|err| format!("cargo metadata: {err}"))?;
    let field = |name: &str| metadata[name].as_str().map(PathBuf::from);
    let required =
        |name: &str| field(name).ok_or_else(|| format!("cargo metadata has no `{name}`"));
    Ok((
        required("workspace_root")?,
        required("target_directory")?,
        field("build_directory"),
    ))
}

/// The same directory in the repository's main checkout, when `workspace` is in a linked worktree.
/// A Cargo with a shared store gives every worktree of a repository one set of intermediates.
pub(crate) fn main_checkout_of(workspace: &Path) -> Option<PathBuf> {
    let top = checkout_of(workspace)?;
    let common = linked_git_dir(top)?;
    let main = if common.ends_with(".git") { common.parent()? } else { &common };
    Some(canonical(&main.join(workspace.strip_prefix(top).ok()?)))
}

/// The checkout `path` is in.
fn checkout_of(path: &Path) -> Option<&Path> {
    path.ancestors().find(|dir| dir.join(".git").exists())
}

/// The `.git` directory that the linked worktree `top` shares with its main checkout.
fn linked_git_dir(top: &Path) -> Option<PathBuf> {
    // In the main checkout `.git` is a directory, and reading it fails.
    let link = fs::read_to_string(top.join(".git")).ok()?;
    let git_dir = top.join(link.strip_prefix("gitdir:")?.trim());
    let common = fs::read_to_string(git_dir.join("commondir")).ok()?;
    Some(canonical(&git_dir.join(common.trim())))
}

/// The `.git` directory of the repository `workspace` is in, and whether it has an `origin`.
pub(crate) fn repository_of(workspace: &Path) -> Option<(PathBuf, bool)> {
    let top = checkout_of(workspace)?;
    let dir = linked_git_dir(top).unwrap_or_else(|| canonical(&top.join(".git")));
    Some((dir, origin_url(top).is_some()))
}

fn origin_url(top: &Path) -> Option<String> {
    let out = Command::new("git")
        .args(["config", "--get", "remote.origin.url"])
        .current_dir(top)
        .stdin(Stdio::null())
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Stands for `workspace` in every clone of its `origin`: `git:<host>/<repository>/<directory>`.
fn remote_identity(workspace: &Path) -> Option<PathBuf> {
    let top = checkout_of(workspace)?;
    let name = repository_name(&origin_url(top)?)?;
    Some(Path::new(&format!("git:{name}")).join(workspace.strip_prefix(top).ok()?))
}

/// `host/owner/name`, however the URL spells it. Too few distinctions only cost a wait.
fn repository_name(url: &str) -> Option<String> {
    let url = url.trim();
    let (host, path) = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/').unwrap_or((rest, "")),
        None => url.split_once(':').unwrap_or(("", url)),
    };
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let host = host.split(':').next().unwrap_or(host);
    let path = path.trim_matches('/').trim_end_matches(".git");
    let name = format!("{host}/{path}").to_lowercase();
    (name != "/").then_some(name)
}

/// Canonicalises `path`, whose last components may not exist yet.
fn canonical(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    for ancestor in path.ancestors() {
        if let Ok(real) = fs::canonicalize(ancestor) {
            return match path.strip_prefix(ancestor) {
                Ok(rest) if !rest.as_os_str().is_empty() => real.join(rest),
                _ => real,
            };
        }
    }
    path
}

/// File stem of a root's lock and record.
pub(crate) fn lock_name(root: &Path) -> String {
    let mut digest = scion_ota::sha256_hex(root.as_os_str().as_encoded_bytes());
    digest.truncate(16);
    digest
}

fn record_path(dir: &Path, root: &Path) -> PathBuf {
    dir.join(format!("{}.json", lock_name(root)))
}

fn read_json<T: for<'a> Deserialize<'a>>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Writes a record so that a reader sees all of it or none of it. Only this user can read it.
pub(crate) fn write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let partial = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = File::options();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&partial)?.write_all(&serde_json::to_vec(value)?)?;
    fs::rename(&partial, path)
}

/// Opens a lock file. It is never removed: a second file of the same name would be a second lock.
fn open_lock(dir: &Path, name: &str) -> io::Result<File> {
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(dir.join(format!("{name}.lock")))
}

fn is_locked(dir: &Path, name: &str) -> bool {
    open_lock(dir, name)
        .is_ok_and(|file| matches!(FileLock::try_shared(file), Err(TryLockError::WouldBlock)))
}

/// Nonces inherited from parent processes.
fn inherited_token() -> String {
    std::env::var(TOKEN_ENV).unwrap_or_default()
}

fn carries(token: &str, nonce: &str) -> bool {
    token.split(',').any(|part| part == nonce)
}

/// Whether a parent process holds `root` right now. The token alone proves nothing: a daemon can
/// outlive the build that gave it one.
fn parent_holds(dir: &Path, root: &Path, token: &str) -> bool {
    !token.is_empty()
        && read_json::<Holder>(&record_path(dir, root)).is_some_and(|h| carries(token, &h.nonce))
        && is_locked(dir, &lock_name(root))
}

/// Records of builds, whether or not their holders still live.
fn records(dir: &Path) -> Vec<Holder> {
    crate::cache::children(dir)
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .filter_map(|path| read_json(&path))
        .collect()
}

/// Takes `roots`, or the whole store when there are none.
fn acquire(
    dir: &Path,
    roots: &[PathBuf],
    label: &str,
    wait: Wait,
) -> Result<BuildLock, LockError> {
    let io = |err: io::Error| LockError::Io(format!("{}: {err}", dir.display()));
    let token = inherited_token();
    let mine = HELD.with_borrow(Clone::clone);
    let mine = |root: &Path| mine.iter().any(|h| h.dir == dir && h.root == root);
    let cleanup = roots.is_empty();
    let nested = HELD.with_borrow(|held| held.iter().any(|h| h.dir == dir))
        || (!token.is_empty() && records(dir).iter().any(|h| parent_holds(dir, &h.root, &token)));
    if cleanup && nested {
        return Err(LockError::CleanupInsideBuild);
    }
    let missing: Vec<PathBuf> = roots
        .iter()
        .filter(|root| !mine(root) && !parent_holds(dir, root, &token))
        .cloned()
        .collect();
    let mut nonce = [0u8; 8];
    getrandom::getrandom(&mut nonce).map_err(|err| LockError::Io(err.to_string()))?;
    let mut lock = BuildLock {
        dir: dir.to_path_buf(),
        nonce: format!("{:016x}", u64::from_ne_bytes(nonce)),
        files: Vec::new(),
        build_dir: None,
        _thread: PhantomData,
    };
    fs::create_dir_all(dir.join("groups")).map_err(io)?;

    // At least two polls: `is_locked` in another process holds a free lock for an instant.
    let limit = wait.limit.map(|limit| limit.max(POLL * 2)).or(nested.then_some(NESTED_TIMEOUT));
    let start = Instant::now();
    let mut next_report = Duration::ZERO;
    let request = Request { dir, roots: &missing, cleanup, token: &token };
    lock.files = loop {
        let (root, orphan) = match request.try_take().map_err(io)? {
            Ok(files) => break files,
            Err(busy) => busy,
        };
        let waited = start.elapsed();
        let busy = Contention {
            error: "build-lock-contention",
            holder: if orphan.is_some() { None } else { request.holder_of(&root) },
            root,
            orphaned_process_group: orphan,
            waited_ms: waited.as_millis() as u64,
        };
        if limit.is_some_and(|limit| waited >= limit) {
            CONTENDED.store(true, Ordering::Relaxed);
            return Err(LockError::Busy(Box::new(busy)));
        }
        if CANCELLED.load(Ordering::Relaxed) {
            return Err(LockError::Cancelled);
        }
        if !wait.quiet && wait.limit != Some(Duration::ZERO) && waited >= next_report {
            eprintln!("scion: waiting for the build lock ({}s): {busy}", waited.as_secs());
            next_report = waited + PROGRESS;
        }
        std::thread::sleep(POLL);
    };

    let recorded: &[PathBuf] = if cleanup { &[PathBuf::from(STORE)] } else { &missing };
    for (root, (_, slot)) in recorded.iter().zip(lock.files.iter_mut()) {
        let record = if cleanup { dir.join("store.json") } else { record_path(dir, root) };
        if let Some(dead) = read_json::<Holder>(&record) {
            eprintln!(
                "scion: recovered the build lock on {} from pid {} (`{}`), which exited without \
                 releasing it",
                dead.root.display(),
                dead.pid,
                dead.command
            );
        }
        let holder = Holder {
            pid: std::process::id(),
            command: label.to_string(),
            root: root.clone(),
            acquired_unix_ms: now_ms(),
            nonce: lock.nonce.clone(),
        };
        write_json(&record, &holder).map_err(io)?;
        *slot = Some(record);
        HELD.with_borrow_mut(|held| {
            held.push(Held {
                dir: dir.to_path_buf(),
                root: root.clone(),
                nonce: lock.nonce.clone(),
            });
        });
    }
    CONTENDED.store(false, Ordering::Relaxed);
    Ok(lock)
}

/// Removes this thread's records, for an exit that runs no destructors.
fn forget_records() {
    for held in HELD.take() {
        let store = held.root == Path::new(STORE);
        let record = if store { held.dir.join("store.json") } else { record_path(&held.dir, &held.root) };
        let _ = fs::remove_file(record);
    }
}

struct Request<'a> {
    dir: &'a Path,
    roots: &'a [PathBuf],
    cleanup: bool,
    token: &'a str,
}

/// The busy root, and the orphaned group building in it if that is the reason.
type Busy = (PathBuf, Option<u32>);

impl Request<'_> {
    /// Takes every lock or none, so a waiting process never holds one another needs.
    fn try_take(&self) -> io::Result<Result<Vec<LockedFile>, Busy>> {
        let mut files = Vec::new();
        for root in self.roots {
            let file = open_lock(self.dir, &lock_name(root))?;
            match FileLock::try_exclusive(file) {
                Ok(file) => files.push((file, None)),
                Err(TryLockError::WouldBlock) => return Ok(Err((root.clone(), None))),
                Err(TryLockError::Error(err)) => return Err(err),
            }
        }
        // Also when nested, because this operation can outlive the one that started it.
        let store = open_lock(self.dir, STORE)?;
        let take = if self.cleanup { FileLock::try_exclusive } else { FileLock::try_shared };
        match take(store) {
            Ok(store) => files.push((store, None)),
            Err(TryLockError::WouldBlock) => return Ok(Err((PathBuf::from(STORE), None))),
            Err(TryLockError::Error(err)) => return Err(err),
        }
        for path in crate::cache::children(&self.dir.join("groups")) {
            let Some(group) = read_json::<Group>(&path) else { continue };
            let ours = group.token.split(',').any(|nonce| carries(self.token, nonce));
            let shared = group.roots.iter().find(|root| self.cleanup || self.roots.contains(root));
            let Some(root) = shared.filter(|_| !ours) else { continue };
            if process::group_survives(&group) {
                return Ok(Err((root.clone(), Some(group.pgid))));
            }
            let _ = fs::remove_file(&path);
        }
        Ok(Ok(files))
    }

    /// Whoever holds `root`; for the store, any live build or cleanup.
    fn holder_of(&self, root: &Path) -> Option<Holder> {
        if root != Path::new(STORE) {
            return read_json(&record_path(self.dir, root));
        }
        let live = |h: &Holder| h.root != Path::new(STORE) && is_locked(self.dir, &lock_name(&h.root));
        if self.cleanup {
            records(self.dir).into_iter().find(live)
        } else {
            read_json(&self.dir.join("store.json"))
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// `Command::status` for a build step: see [`output`]. The child gets no stdin.
pub fn status(cmd: &mut Command) -> io::Result<ExitStatus> {
    status_while(cmd, &mut || true)
}

/// [`status`] that asks `go_on` many times a second and ends the child's group when it says no.
pub fn status_while(cmd: &mut Command, go_on: &mut dyn FnMut() -> bool) -> io::Result<ExitStatus> {
    supervise(&mut start(cmd.stdin(Stdio::null()))?, go_on)
}

/// `Command::output` for a build step run under a held lock.
///
/// The child leads its own process group, so cancelling `scion` (SIGINT, SIGTERM, SIGHUP) or the
/// MCP request ends every compiler it started. It inherits the lock's token but not the lock.
pub fn output(cmd: &mut Command) -> io::Result<Output> {
    output_while(cmd, &mut || true)
}

/// [`output`] for a tool that should answer soon and may never do it. After `limit` its process group is
/// ended, and the error is of kind `TimedOut`.
pub fn output_within(cmd: &mut Command, limit: Duration) -> io::Result<Output> {
    let started = Instant::now();
    let mut in_time = true;
    let answer = output_while(cmd, &mut || {
        in_time = started.elapsed() < limit;
        in_time
    });
    if in_time {
        return answer;
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, format!("no answer in {} s, so it was stopped", limit.as_secs())))
}

fn output_while(cmd: &mut Command, go_on: &mut dyn FnMut() -> bool) -> io::Result<Output> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut running = start(cmd)?;
    let stdout = drain(running.child.stdout.take());
    let stderr = drain(running.child.stderr.take());
    let status = supervise(&mut running, go_on)?;
    // A daemon the build left behind can hold the pipes open for ever.
    let deadline = Instant::now() + Duration::from_secs(2);
    let collect = |(bytes, done): Drained| {
        let _ = done.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        std::mem::take(&mut *locked(&bytes))
    };
    Ok(Output { status, stdout: collect(stdout), stderr: collect(stderr) })
}

type Drained = (Arc<Mutex<Vec<u8>>>, mpsc::Receiver<()>);

fn drain(pipe: Option<impl Read + Send + 'static>) -> Drained {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let (finished, done) = mpsc::channel();
    let sink = Arc::clone(&bytes);
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        let Some(mut pipe) = pipe else { return };
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => locked(&sink).extend_from_slice(&chunk[..n]),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = finished.send(());
    });
    (bytes, done)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Running {
    child: Child,
    record: Option<PathBuf>,
    _active: process::Active,
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(record) = &self.record {
            let _ = fs::remove_file(record);
        }
    }
}

fn start(cmd: &mut Command) -> io::Result<Running> {
    let held = HELD.with_borrow(Clone::clone);
    let mut token = inherited_token();
    let dir = held.first().map_or_else(lock_dir, |h| h.dir.clone());
    // What a parent holds counts too: this child can outlive both.
    let mut roots: Vec<PathBuf> = records(&dir)
        .into_iter()
        .map(|holder| holder.root)
        .filter(|root| parent_holds(&dir, root, &token))
        .collect();
    roots.extend(held.iter().map(|h| h.root.clone()));
    for hold in &held {
        if !carries(&token, &hold.nonce) {
            if !token.is_empty() {
                token.push(',');
            }
            token.push_str(&hold.nonce);
        }
    }
    cmd.env(TOKEN_ENV, &token);
    // A deliberate setting of the user's wins.
    if std::env::var_os(GC_ENV).is_none() {
        cmd.env(GC_ENV, "false");
    }
    process::lead_group(cmd);
    // Before the spawn, so a signal from here on ends the child too.
    let active = process::Active::begin();
    let child = cmd.spawn()?;
    let mut running = Running { child, record: None, _active: active };
    if !roots.is_empty() {
        let pgid = running.child.id();
        let group = Group {
            pgid,
            started_unix_ms: now_ms(),
            token,
            roots,
        };
        let record = dir.join("groups").join(format!("{pgid}.json"));
        // Without the record, nothing would know of this build if `scion` were killed.
        if let Err(err) = write_json(&record, &group) {
            process::end_group(&mut running.child, None);
            return Err(io::Error::new(err.kind(), format!("cannot write {}: {err}", record.display())));
        }
        running.record = Some(record);
    }
    Ok(running)
}

/// Waits for the child. On cancellation it ends the child's whole group; then a signal ends
/// `scion` the same way, and an MCP cancellation or a no from `go_on` is an error of kind
/// `Interrupted`.
fn supervise(running: &mut Running, go_on: &mut dyn FnMut() -> bool) -> io::Result<ExitStatus> {
    let mut pause = Duration::from_millis(1);
    let status = loop {
        let exited = running.child.try_wait()?;
        let signal = process::received_signal();
        if signal.is_some() || CANCELLED.load(Ordering::Relaxed) || (exited.is_none() && !go_on()) {
            process::end_group(&mut running.child, signal);
            if let Some(record) = running.record.take() {
                let _ = fs::remove_file(record);
            }
            if let Some(signal) = signal {
                forget_records();
                process::die_by(signal);
            }
            return Err(io::Error::new(io::ErrorKind::Interrupted, "build cancelled"));
        }
        if let Some(status) = exited {
            if status.code().is_none() {
                // Killed, so it could not end the compilers it started.
                process::end_survivors(&mut running.child);
            }
            break status;
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(20));
    };
    if process::has_survivors(&running.child) {
        // They can still write to the roots, so their record stays until the next build finds them gone.
        running.record = None;
    }
    Ok(status)
}

/// Set while the current MCP request is cancelled.
static CANCELLED: AtomicBool = AtomicBool::new(false);

/// Reads JSON-RPC lines while requests are being handled, so that `notifications/cancelled` or a
/// vanished client stops the build of the request in progress.
pub fn cancellable_requests() -> impl Iterator<Item = io::Result<String>> {
    #[derive(Default)]
    struct State {
        current: Option<serde_json::Value>,
        cancelled: Vec<serde_json::Value>,
    }
    let state = Arc::new(Mutex::new(State::default()));
    let (send, lines) = mpsc::channel();
    let reader = Arc::clone(&state);
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let message = line.as_ref().ok().filter(|line| line.contains("notifications/cancelled"));
            let message = message.and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok());
            if let Some(message) = message.filter(|m| m["method"] == "notifications/cancelled") {
                let id = message["params"]["requestId"].clone();
                let mut state = locked(&reader);
                if state.current.as_ref() == Some(&id) {
                    CANCELLED.store(true, Ordering::Relaxed);
                } else {
                    state.cancelled.push(id);
                }
                continue;
            }
            if send.send(line).is_err() {
                return;
            }
        }
        drop(send);
        // Closing stdin alone is how a script ends its input; it may still read the answers.
        while !process::stdout_hung_up() {
            std::thread::sleep(Duration::from_millis(200));
        }
        CANCELLED.store(true, Ordering::Relaxed);
    });
    std::iter::from_fn(move || {
        locked(&state).current = None;
        loop {
            let line = lines.recv().ok()?;
            let id = line.as_ref().ok().and_then(|line| {
                Some(serde_json::from_str::<serde_json::Value>(line).ok()?.get("id")?.clone())
            });
            let mut state = locked(&state);
            if let Some(at) = state.cancelled.iter().position(|c| Some(c) == id.as_ref()) {
                state.cancelled.remove(at);
                continue;
            }
            CANCELLED.store(false, Ordering::Relaxed);
            state.current = id;
            return Some(line);
        }
    })
}

/// Cancels the build of an HTTP request if its client disconnects before this is dropped.
pub struct DisconnectWatch {
    stream: TcpStream,
    finished: Arc<AtomicBool>,
    watcher: Option<std::thread::JoinHandle<()>>,
}

impl DisconnectWatch {
    /// Watches the connection a request arrived on.
    pub fn new(stream: &TcpStream) -> io::Result<Self> {
        let watched = stream.try_clone()?;
        watched.set_read_timeout(None)?;
        let finished = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&finished);
        CANCELLED.store(false, Ordering::Relaxed);
        let watcher = std::thread::spawn(move || {
            let gone = !matches!(watched.peek(&mut [0]), Ok(1..));
            if gone && !done.load(Ordering::Relaxed) {
                CANCELLED.store(true, Ordering::Relaxed);
            }
        });
        Ok(Self { stream: stream.try_clone()?, finished, watcher: Some(watcher) })
    }
}

impl Drop for DisconnectWatch {
    fn drop(&mut self) {
        self.finished.store(true, Ordering::Relaxed);
        // Wakes the watcher; the response has been sent.
        let _ = self.stream.shutdown(Shutdown::Both);
        if let Some(watcher) = self.watcher.take() {
            let _ = watcher.join();
        }
        CANCELLED.store(false, Ordering::Relaxed);
    }
}

#[cfg(unix)]
mod process {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::process::{
        Pid, Signal, getpid, kill_process, kill_process_group, test_kill_process_group,
    };
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

    use super::{GRACE, Group, locked, now_ms};

    struct Signals {
        /// No child is running: signals keep their default action.
        idle: Arc<AtomicBool>,
        received: Arc<AtomicUsize>,
        children: Mutex<usize>,
    }

    fn signals() -> &'static Signals {
        static SIGNALS: OnceLock<Signals> = OnceLock::new();
        SIGNALS.get_or_init(|| {
            let idle = Arc::new(AtomicBool::new(true));
            let received = Arc::new(AtomicUsize::new(0));
            let mut ending = vec![SIGINT, SIGTERM];
            if !hangup_is_ignored() {
                ending.push(SIGHUP);
            }
            for signal in ending {
                // If either fails, the signal keeps ending `scion` alone.
                let _ = signal_hook::flag::register_conditional_default(signal, Arc::clone(&idle))
                    .and_then(|_| {
                        let value = usize::try_from(signal).unwrap_or(0);
                        signal_hook::flag::register_usize(signal, Arc::clone(&received), value)
                    });
            }
            Signals { idle, received, children: Mutex::new(0) }
        })
    }

    /// Whether this process was started to survive a hangup, as `nohup` does. An ignored signal
    /// stays ignored in a child, and a child can test it. Call it before handling the signal.
    fn hangup_is_ignored() -> bool {
        Command::new("sh")
            .args(["-c", "kill -HUP $$"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    /// Defers terminating signals while a child runs.
    pub struct Active(());

    impl Active {
        pub fn begin() -> Self {
            let signals = signals();
            let mut children = locked(&signals.children);
            *children += 1;
            signals.idle.store(false, Ordering::SeqCst);
            Self(())
        }
    }

    impl Drop for Active {
        fn drop(&mut self) {
            let signals = signals();
            let mut children = locked(&signals.children);
            *children -= 1;
            signals.idle.store(*children == 0, Ordering::SeqCst);
        }
    }

    pub fn received_signal() -> Option<i32> {
        match signals().received.load(Ordering::SeqCst) {
            0 => None,
            signal => i32::try_from(signal).ok(),
        }
    }

    pub fn lead_group(cmd: &mut Command) {
        cmd.process_group(0);
    }

    fn group_exists(pgid: Pid) -> bool {
        // macOS answers EPERM for a group of zombies, so only success means a live member.
        test_kill_process_group(pgid).is_ok()
    }

    /// Passes the signal on to the group, then kills whatever is left of it.
    pub fn end_group(child: &mut Child, signal: Option<i32>) {
        let group = Pid::from_child(child);
        let signal = match signal {
            Some(SIGINT) => Signal::INT,
            Some(SIGHUP) => Signal::HUP,
            _ => Signal::TERM,
        };
        for (signal, limit) in [(signal, GRACE), (Signal::KILL, Duration::from_secs(5))] {
            let _ = kill_process_group(group, signal);
            let deadline = Instant::now() + limit;
            loop {
                let reaped = !matches!(child.try_wait(), Ok(None));
                if reaped && !group_exists(group) {
                    return;
                }
                if Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    /// Whether anything is left of the group of a child that has exited.
    pub fn has_survivors(child: &Child) -> bool {
        group_exists(Pid::from_child(child))
    }

    /// Ends what is left of a group whose leader is gone.
    pub fn end_survivors(child: &mut Child) {
        if has_survivors(child) {
            end_group(child, None);
        }
    }

    /// Ends this process with `signal`, as if it had never been deferred. Other threads get a
    /// moment to end their own children first.
    pub fn die_by(signal: i32) -> ! {
        let signals = signals();
        *locked(&signals.children) -= 1;
        let deadline = Instant::now() + GRACE * 2;
        while *locked(&signals.children) > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = signal_hook::low_level::emulate_default_handler(signal);
        std::process::exit(128 + signal)
    }

    /// Exits exactly as the child did, including by the same signal.
    pub fn exit_like(status: ExitStatus) -> i32 {
        if let Some(code) = status.code() {
            return code;
        }
        let signal = status.signal().unwrap_or(1);
        if let Some(named) = Signal::from_named_raw(signal) {
            let _ = kill_process(getpid(), named);
            // Delivery is asynchronous only for a blocked or ignored signal.
            std::thread::sleep(Duration::from_millis(50));
        }
        128 + signal
    }

    /// Whether the group in this record is still running, rather than one that reused its id.
    pub fn group_survives(group: &Group) -> bool {
        let Some(pgid) = i32::try_from(group.pgid).ok().and_then(Pid::from_raw) else {
            return false;
        };
        if !group_exists(pgid) {
            return false;
        }
        let elapsed = Command::new("ps")
            .args(["-o", "etime=", "-p", &group.pgid.to_string()])
            .output()
            .ok()
            .and_then(|out| elapsed_seconds(String::from_utf8_lossy(&out.stdout).trim()));
        // Without its leader the group must be the original: an id in use is not reissued.
        elapsed.is_none_or(|secs| {
            now_ms().saturating_sub(secs * 1000) <= group.started_unix_ms.saturating_add(2000)
        })
    }

    /// Parses `ps` elapsed time, `[[dd-]hh:]mm:ss`.
    pub fn elapsed_seconds(etime: &str) -> Option<u64> {
        let (days, clock) = match etime.split_once('-') {
            Some((days, clock)) => (days.parse::<u64>().ok()?, clock),
            None => (0, etime),
        };
        let clock = clock
            .split(':')
            .try_fold(0u64, |total, part| Some(total * 60 + part.parse::<u64>().ok()?))?;
        Some(days * 86_400 + clock)
    }

    pub fn stdout_hung_up() -> bool {
        let stdout = std::io::stdout();
        // macOS reports a hangup only to those who ask whether they can write.
        let mut fds = [PollFd::new(&stdout, PollFlags::OUT)];
        let now = Timespec { tv_sec: 0, tv_nsec: 0 };
        poll(&mut fds, Some(&now)).is_ok()
            && fds[0].revents().intersects(PollFlags::HUP | PollFlags::ERR)
    }
}

#[cfg(not(unix))]
mod process {
    use std::process::{Child, Command, ExitStatus};

    use super::Group;

    pub struct Active(());

    impl Active {
        pub fn begin() -> Self {
            Self(())
        }
    }

    pub fn received_signal() -> Option<i32> {
        None
    }

    pub fn lead_group(_cmd: &mut Command) {}

    pub fn end_group(child: &mut Child, _signal: Option<i32>) {
        let _ = child.kill();
        let _ = child.wait();
    }

    pub fn has_survivors(_child: &Child) -> bool {
        false
    }

    pub fn end_survivors(_child: &mut Child) {}

    pub fn die_by(signal: i32) -> ! {
        std::process::exit(128 + signal)
    }

    pub fn exit_like(status: ExitStatus) -> i32 {
        status.code().unwrap_or(1)
    }

    pub fn group_survives(_group: &Group) -> bool {
        false
    }

    pub fn stdout_hung_up() -> bool {
        false
    }
}

/// One lock in `scion build-lock status`.
#[derive(Clone, Debug, Serialize)]
pub struct LockStatus {
    /// `held`, `orphaned` (its `scion` ended but something it started still runs) or `stale` (its
    /// `scion` was killed; the next build recovers it).
    pub state: &'static str,
    /// Who holds it, or held it last. What a finished `scion` left behind is named by its group.
    #[serde(flatten)]
    pub holder: Holder,
}

/// Locks with a holder record in `dir`, and roots kept busy by what a finished `scion` left behind.
fn lock_status(dir: &Path) -> Vec<LockStatus> {
    let groups: Vec<Group> = crate::cache::children(&dir.join("groups"))
        .iter()
        .filter_map(|path| read_json(path))
        .collect();
    let mut locks: Vec<LockStatus> = records(dir)
        .into_iter()
        .map(|holder| {
            let store = holder.root == Path::new(STORE);
            let name = if store { STORE.to_string() } else { lock_name(&holder.root) };
            let orphaned = || {
                let mut groups = groups.iter().filter(|g| g.roots.contains(&holder.root));
                groups.any(process::group_survives)
            };
            let state = if is_locked(dir, &name) {
                "held"
            } else if orphaned() {
                "orphaned"
            } else {
                "stale"
            };
            LockStatus { state, holder }
        })
        .collect();
    for group in &groups {
        let unlisted: Vec<&PathBuf> = group
            .roots
            .iter()
            .filter(|root| !locks.iter().any(|l| l.holder.root == **root))
            .collect();
        if unlisted.is_empty() || !process::group_survives(group) {
            continue;
        }
        locks.extend(unlisted.into_iter().map(|root| LockStatus {
            state: "orphaned",
            holder: Holder {
                pid: group.pgid,
                command: format!("process group {}", group.pgid),
                root: root.clone(),
                acquired_unix_ms: group.started_unix_ms,
                nonce: String::new(),
            },
        }));
    }
    locks.sort_by(|a, b| a.holder.root.cmp(&b.holder.root));
    locks
}

/// Runs `scion build-lock run|status` and returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    match parse(args) {
        Ok(Action::Status { dir, json }) => print_status(dir.as_deref(), json),
        Ok(Action::Run { dir, wait, json, command }) => run_locked(&dir, wait, json, &command),
        Err(err) => {
            eprintln!("error: {err}\n{USAGE}");
            2
        }
    }
}

enum Action {
    Status { dir: Option<PathBuf>, json: bool },
    Run { dir: PathBuf, wait: Wait, json: bool, command: Vec<String> },
}

fn parse(args: &[String]) -> Result<Action, String> {
    let (action, rest) = args.split_first().ok_or("expected `run` or `status`")?;
    let split = rest.iter().position(|arg| arg == "--").unwrap_or(rest.len());
    let (flags, command) = rest.split_at(split);
    let command = command.get(1..).unwrap_or_default().to_vec();
    let mut dir = None;
    let mut json = false;
    let mut wait = configured_timeout()?;
    let mut flags = flags.iter();
    while let Some(flag) = flags.next() {
        match (action.as_str(), flag.as_str()) {
            (_, "--json") => json = true,
            (_, "--dir") => dir = Some(PathBuf::from(flags.next().ok_or("--dir needs a path")?)),
            ("run", "--no-wait") => wait.limit = Some(Duration::ZERO),
            ("run", "--timeout") => {
                let secs = flags.next().and_then(|v| v.parse().ok());
                wait.limit = Some(Duration::from_secs(secs.ok_or("--timeout needs whole seconds")?));
            }
            (_, other) => return Err(format!("unexpected argument `{other}`")),
        }
    }
    match action.as_str() {
        "status" if command.is_empty() => Ok(Action::Status { dir, json }),
        "run" if command.is_empty() => Err("expected a command after `--`".to_string()),
        "run" => Ok(Action::Run {
            dir: dir.unwrap_or_else(|| PathBuf::from(".")),
            wait,
            json,
            command,
        }),
        other => Err(format!("unexpected action `{other}`")),
    }
}

/// The value of `--name value` or `--name=value` in a Cargo command line.
fn cargo_flag<'a>(command: &'a [String], name: &str) -> Option<&'a str> {
    let cargo_args = command.split(|arg| arg == "--").next().unwrap_or_default();
    cargo_args.iter().enumerate().find_map(|(at, arg)| match arg.strip_prefix(name)? {
        "" => cargo_args.get(at + 1).map(String::as_str),
        value => value.strip_prefix('='),
    })
}

/// Names a command for other processes to see: arguments can carry secrets, so only the program and
/// its subcommand are shown.
fn command_label(command: &[String]) -> String {
    let shown = command.iter().take(2).take_while(|word| !word.contains('='));
    let shown: Vec<&str> = shown.map(String::as_str).collect();
    let more = if shown.len() < command.len() { " ..." } else { "" };
    format!("{}{more}", shown.join(" "))
}

fn run_locked(dir: &Path, wait: Wait, json: bool, command: &[String]) -> i32 {
    let manifest = cargo_flag(command, "--manifest-path").map(PathBuf::from);
    let dir = manifest
        .as_deref()
        .and_then(Path::parent)
        .map(|parent| if parent.as_os_str().is_empty() { dir } else { parent })
        .unwrap_or(dir);
    let target = cargo_flag(command, "--target-dir").map(Path::new);
    let label = command_label(command);
    // Standard error then holds the JSON alone.
    let wait = Wait {
        quiet: wait.quiet || json,
        ..wait
    };
    let taken = hold_within(dir, target, &label, wait);
    let lock = match taken {
        Ok(lock) => lock,
        Err(LockError::Busy(busy)) => {
            if json {
                eprintln!("{}", serde_json::to_string(&busy).unwrap_or_default());
            } else {
                eprintln!("error: build lock: {busy}");
            }
            return i32::from(CONTENTION_EXIT);
        }
        Err(err) => {
            eprintln!("error: {err}");
            return 1;
        }
    };
    let mut child = Command::new(&command[0]);
    child.args(&command[1..]);
    if io::stdin().is_terminal() {
        // A background process group that reads the terminal is stopped, not served.
        child.stdin(Stdio::null());
    }
    let result = start(&mut child).and_then(|mut running| supervise(&mut running, &mut || true));
    drop(lock);
    match result {
        Ok(status) => process::exit_like(status),
        Err(err) => {
            eprintln!("error: could not run `{}`: {err}", command[0]);
            if err.kind() == io::ErrorKind::NotFound { 127 } else { 126 }
        }
    }
}

fn print_status(dir: Option<&Path>, json: bool) -> i32 {
    let mut locks = lock_status(&lock_dir());
    let mut cargo_active = None;
    if let Some(dir) = dir {
        let (roots, _) = match artifact_roots(dir, None) {
            Ok(roots) => roots,
            Err(err) => {
                eprintln!("error: {err}");
                return 1;
            }
        };
        locks.retain(|lock| {
            lock.holder.root == Path::new(STORE) || roots.contains(&lock.holder.root)
        });
        cargo_active = Some(roots.iter().any(|root| crate::cache::build_is_active(root)));
    }
    if json {
        let report = serde_json::json!({
            "schema": 1,
            "lock_dir": lock_dir(),
            "locks": locks,
            "cargo_lock_held": cargo_active,
        });
        println!("{report:#}");
        return 0;
    }
    if locks.is_empty() {
        println!("build lock: free");
    }
    for LockStatus { state, holder } in &locks {
        println!("{state:<9} {}  pid {} `{}`", holder.root.display(), holder.pid, holder.command);
    }
    if cargo_active == Some(true) {
        println!("a Cargo process holds its own build lock in the target directory");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Locks(PathBuf);

    impl Locks {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("scion-build-lock-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn take(&self, roots: &[&str]) -> Result<BuildLock, LockError> {
            let roots: Vec<PathBuf> = roots.iter().map(PathBuf::from).collect();
            acquire(&self.0, &roots, "test", Wait { limit: Some(Duration::ZERO), quiet: true })
        }

        /// Whether another thread, which stands for another process, can take `roots`.
        fn free(&self, roots: &[&str]) -> bool {
            std::thread::scope(|scope| scope.spawn(|| self.take(roots).is_ok()).join().unwrap_or(false))
        }
    }

    impl Drop for Locks {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_released_lock_is_free_while_a_child_is_still_starting() {
        let locks = Locks::new("inherited");
        fs::create_dir_all(&locks.0).unwrap();
        for take in [FileLock::try_exclusive, FileLock::try_shared] {
            let held = take(open_lock(&locks.0, "root").unwrap()).unwrap();
            let _child = held.inherited();
            drop(held);
            assert!(FileLock::try_exclusive(open_lock(&locks.0, "root").unwrap()).is_ok());
        }
    }

    #[test]
    fn worktrees_of_a_repository_share_the_root_of_its_main_checkout() {
        let locks = Locks::new("worktree");
        fs::create_dir_all(locks.0.join("main/.git/worktrees/second")).unwrap();
        fs::create_dir_all(locks.0.join("main/app")).unwrap();
        fs::create_dir_all(locks.0.join("second/app")).unwrap();
        let base = canonical(&locks.0);
        let git_dir = base.join("main/.git/worktrees/second");
        fs::write(git_dir.join("commondir"), "../..\n").unwrap();
        fs::write(base.join("second/.git"), format!("gitdir: {}\n", git_dir.display())).unwrap();
        assert_eq!(main_checkout_of(&base.join("second/app")), Some(base.join("main/app")));
        assert_eq!(main_checkout_of(&base.join("main/app")), None);

        // A submodule has a `.git` file too, but shares nothing.
        fs::create_dir_all(base.join("main/.git/modules/sub")).unwrap();
        fs::create_dir_all(base.join("main/sub")).unwrap();
        fs::write(base.join("main/sub/.git"), "gitdir: ../.git/modules/sub\n").unwrap();
        assert_eq!(main_checkout_of(&base.join("main/sub")), None);
    }

    #[test]
    fn clones_of_a_repository_share_a_root() {
        let same = [
            "https://github.com/Acme/app.git\n",
            "https://user:secret@github.com/Acme/app",
            "git@github.com:Acme/app.git",
            "ssh://git@github.com:22/Acme/app/",
        ];
        for url in same {
            assert_eq!(repository_name(url).as_deref(), Some("github.com/acme/app"), "{url}");
        }
        assert_ne!(repository_name("https://github.com/acme/other"), repository_name(same[0]));
        assert_eq!(repository_name(""), None);

        let locks = Locks::new("clones");
        let identity = |clone: &str| {
            let app = locks.0.join(clone).join("app");
            fs::create_dir_all(&app).unwrap();
            for args in [&["init", "-q"][..], &["config", "remote.origin.url", same[0].trim()]] {
                assert!(Command::new("git").args(args).current_dir(locks.0.join(clone)).status().unwrap().success());
            }
            remote_identity(&app)
        };
        assert_eq!(identity("a"), Some(PathBuf::from("git:github.com/acme/app/app")));
        assert_eq!(identity("a"), identity("b"));
    }

    #[test]
    fn an_empty_directory_is_the_current_one() {
        let here = artifact_roots(Path::new("."), None).unwrap();
        assert_eq!(artifact_roots(Path::new(""), None).unwrap(), here);
    }

    #[test]
    fn a_build_cannot_start_during_cleanup() {
        let locks = Locks::new("cleanup");
        let cleaning = locks.take(&[]).unwrap();
        assert!(!locks.free(&["/a"]) && !locks.free(&[]));
        let states: Vec<_> = lock_status(&locks.0).iter().map(|l| l.state).collect();
        assert_eq!(states, ["held"]);
        drop(cleaning);
        assert!(locks.free(&["/a"]));
        assert!(lock_status(&locks.0).is_empty());
    }

    #[test]
    fn builds_conflict_on_any_shared_root_and_cleanup_waits_for_all() {
        let locks = Locks::new("roots");
        let build = locks.take(&["/a", "/target"]).unwrap();
        assert!(!locks.free(&["/b", "/target"]));
        assert!(locks.free(&["/b"]), "a failed attempt must release what it took");
        assert!(!locks.free(&[]));
        drop(build);
        assert!(locks.free(&["/b", "/target"]) && locks.free(&[]));
    }

    #[test]
    fn nested_holds_release_only_what_they_added() {
        let locks = Locks::new("nested");
        let outer = locks.take(&["/a"]).unwrap();
        let inner = locks.take(&["/a", "/b"]).unwrap();
        assert!(!locks.free(&["/b"]));
        assert!(matches!(locks.take(&[]), Err(LockError::CleanupInsideBuild)));
        drop(inner);
        assert!(locks.free(&["/b"]) && !locks.free(&["/a"]));
        drop(outer);
        assert!(locks.free(&["/a"]));
    }

    #[test]
    fn a_nested_hold_dropped_last_still_keeps_cleanup_out() {
        let locks = Locks::new("order");
        let outer = locks.take(&["/a"]).unwrap();
        let inner = locks.take(&["/b"]).unwrap();
        drop(outer);
        assert!(!locks.free(&[]), "/b is still being built");
        drop(inner);
        assert!(locks.free(&[]));
    }

    #[test]
    fn a_reused_group_id_does_not_look_like_an_orphan() {
        let group = |started_unix_ms| Group {
            pgid: std::process::id(),
            started_unix_ms,
            token: "t".to_string(),
            roots: vec![PathBuf::from("/a")],
        };
        let mut leader = Command::new("sleep");
        process::lead_group(leader.arg("30"));
        let mut leader = leader.spawn().unwrap();
        let mut now = group(now_ms());
        now.pgid = leader.id();
        assert!(process::group_survives(&now));
        now.started_unix_ms = 1_000;
        assert!(!process::group_survives(&now), "started long after the record");
        let _ = leader.kill();
        let _ = leader.wait();
        now.started_unix_ms = now_ms();
        assert!(!process::group_survives(&now));
    }

    #[test]
    fn a_shown_command_keeps_its_arguments_private() {
        let label = |text: &str| command_label(&text.split(' ').map(str::to_string).collect::<Vec<_>>());
        assert_eq!(label("cargo publish --token X"), "cargo publish ...");
        assert_eq!(label("cargo login X"), "cargo login ...");
        assert_eq!(label("env TOKEN=X cargo"), "env ...");
        assert_eq!(label("cargo test"), "cargo test");
    }

    #[test]
    fn compilers_do_not_outlive_a_build_that_was_killed() {
        let out = output(Command::new("sh").args(["-c", "sleep 60 & echo $!; kill -KILL $$"])).unwrap();
        assert_eq!(out.status.code(), None);
        let pid = String::from_utf8(out.stdout).unwrap();
        let alive = Command::new("kill").args(["-0", pid.trim()]).output().unwrap().status.success();
        assert!(!alive, "{pid}");
    }

    #[test]
    fn a_tool_that_never_answers_is_stopped() {
        let started = Instant::now();
        let error = output_within(Command::new("sleep").arg("60"), Duration::from_millis(200)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
        assert!(started.elapsed() < Duration::from_secs(30), "{:?}", started.elapsed());
        let answer = output_within(Command::new("echo").arg("signed"), Duration::from_secs(60)).unwrap();
        assert_eq!(answer.stdout, b"signed\n");
    }

    #[test]
    fn output_does_not_wait_for_a_daemon_holding_the_pipes() {
        let start = Instant::now();
        let out = output(Command::new("sh").args(["-c", "echo built; sleep 30 &"])).unwrap();
        assert_eq!(out.stdout, b"built\n");
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn cargo_flags_are_read_up_to_the_test_arguments() {
        let words = |text: &str| -> Vec<String> { text.split(' ').map(str::to_string).collect() };
        let command = words("cargo test --target-dir=/t --manifest-path a/Cargo.toml -- --target-dir /no");
        assert_eq!(cargo_flag(&command, "--target-dir"), Some("/t"));
        assert_eq!(cargo_flag(&command, "--manifest-path"), Some("a/Cargo.toml"));
        assert_eq!(cargo_flag(&words("cargo build --target wasm -- --target-dir /no"), "--target-dir"), None);
    }
}
