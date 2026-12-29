//! What is left when an update is cut short.
//!
//! - **The process dies**: a child process aborts after each thing it does to the disk.
//! - **The power fails**: everything done to the disk is logged, and each state that POSIX allows
//!   after a cut is rebuilt. What was not synced may be there, or not, or be torn.
//!
//! The second is a model. That a phone's storage keeps what it says it has synced takes a phone.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use scion_core::{MutationOp, NodeId, Viewport, WidgetKind};
use scion_layout::MockTextMeasurer;
use scion_wasm_abi::{ABI_VERSION, encode_mutation_ops};

use crate::disk::Op;
use crate::{
    AppIdentity, OtaBootOutcome, OtaError, OtaManager, PatchTarget, public_key_from_secret,
    sign_patch,
};

const KEY: [u8; 32] = [7; 32];
const NOW: u64 = 1_800_000_000;

thread_local! {
    static LOG: RefCell<Vec<Op>> = const { RefCell::new(Vec::new()) };
    static ABORT_AFTER: Cell<Option<usize>> = const { Cell::new(None) };
}

pub(crate) fn note(op: Op) {
    let done = LOG.with_borrow_mut(|log| {
        log.push(op);
        log.len()
    });
    if ABORT_AFTER.get() == Some(done) {
        std::process::abort();
    }
}

// --- A device ---

fn temp_dir() -> PathBuf {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("scion_cut_{}_{count}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A guest that shows a screen, with bytes of its own for each version.
fn wasm(version: &str) -> Vec<u8> {
    let frame = encode_mutation_ops(&[MutationOp::CreateView {
        id: NodeId::default(),
        kind: WidgetKind::Screen,
    }]);
    let packed = 65536u64 << 32 | frame.len() as u64;
    let frame: String = frame.iter().map(|b| format!("\\{b:02x}")).collect();
    wat::parse_str(format!(
        r#"(module
            (memory (export "memory") 2)
            (data (i32.const 4096) "{version}")
            (data (i32.const 65536) "{frame}")
            (func (export "scion_abi_version") (result i32) (i32.const {ABI_VERSION}))
            (func (export "scion_alloc") (param i32) (result i32) (i32.const 64))
            (func (export "scion_free") (param i32 i32))
            (func (export "scion_init") (param i32 i32) (result i64) (i64.const {packed}))
            (func (export "scion_dispatch_event") (param i32 i32) (result i64) (i64.const 0))
            (func (export "scion_advance_clock") (param i64) (result i64) (i64.const 0))
            (func (export "scion_on_viewport") (param i32 i32) (result i64) (i64.const 0)))"#
    ))
    .unwrap()
}

/// A device that keeps everything in `dir`, seen by a new process each time. It saves the time
/// whenever that has moved on, so `now` decides how much a start writes.
struct Device<'a> {
    dir: &'a Path,
    now: u64,
}

impl<'a> Device<'a> {
    fn before(dir: &'a Path) -> Self {
        Self { dir, now: NOW }
    }

    fn during(dir: &'a Path) -> Self {
        Self { dir, now: NOW + 1 }
    }

    fn after(dir: &'a Path) -> Self {
        Self { dir, now: NOW + 2 }
    }

    fn manager(&self) -> OtaManager {
        let app = AppIdentity::new("app", "production", "1.0.0");
        OtaManager::new(self.dir.join("state"), public_key_from_secret(&KEY), app)
            .with_now(self.now)
    }

    fn download(&self, version: &str) -> PathBuf {
        let bundle = self.dir.join("bundle");
        fs::create_dir_all(&bundle).unwrap();
        let target = PatchTarget {
            issued_at: NOW,
            expires_at: NOW + 1000,
            ..PatchTarget::new("app", "production", "1.0.0")
        };
        let manifest = sign_patch(&KEY, &target, version, &wasm(version));
        fs::write(bundle.join("app.wasm"), wasm(version)).unwrap();
        fs::write(bundle.join("patch-manifest.json"), serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        bundle
    }

    /// Starts the app. Returns the version that runs, or why the built-in UI does.
    fn start(&self) -> Result<String, OtaError> {
        let outcome = self.manager().boot_bundle(
            &self.dir.join("bundle"),
            Viewport::default(),
            Box::new(MockTextMeasurer::new()),
            |_| Ok(()),
            |_| Vec::new(),
        );
        match outcome {
            OtaBootOutcome::OtaActive { version, .. } => Ok(version),
            OtaBootOutcome::NativeFallback { reason, .. } => Err(reason),
        }
    }

    /// Asserts what must hold after an interruption between `before` and `after`, the versions
    /// installed at either end. `seen` ran before the interruption.
    fn check(&self, before: Option<&str>, after: Option<&str>, seen: Option<&str>, context: &str) {
        let _ = fs::remove_dir_all(self.dir.join("bundle"));
        let runs = self.start();
        match &runs {
            Ok(version) => assert!(
                [before, after].contains(&Some(version)),
                "{context}: {version} runs"
            ),
            // No patch is installed, and the download is gone.
            Err(OtaError::Io(reason)) if reason.contains("bundle/patch-manifest.json") => {
                assert!(before.is_none() || after.is_none(), "{context}: the patch is lost");
            }
            Err(reason) => panic!("{context}: {reason}"),
        }

        // Whatever ran keeps older patches out, installed or not.
        let floor = runs.ok().or(seen.map(str::to_string));
        for uninstalled in [false, true] {
            if uninstalled {
                self.manager().uninstall().unwrap();
            }
            if floor.is_some() {
                let replay = self.manager().install(&self.download("1.0.1"));
                assert!(
                    matches!(replay, Err(OtaError::DowngradeRejected { .. })),
                    "{context}: 1.0.1 over {floor:?}: {replay:?}"
                );
            }
        }
        // And the next update gets through.
        self.download("1.0.9");
        assert_eq!(self.start(), Ok("1.0.9".into()), "{context}");
        let state = self.dir.join("state");
        assert!(!state.join("staging").exists(), "{context}");
        assert_eq!(fs::read_dir(state.join("patches")).unwrap().count(), 1, "{context}");
    }
}

// --- What a device may be doing when it is interrupted ---

struct Scenario {
    name: &'static str,
    installed_before: Option<&'static str>,
    installed_after: Option<&'static str>,
    prepare: fn(&Device),
    run: fn(&Device),
}

fn start(device: &Device) {
    device.start().unwrap();
}

const SCENARIOS: [Scenario; 5] = [
    Scenario {
        name: "first patch",
        installed_before: None,
        installed_after: Some("1.0.5"),
        prepare: |device| drop(device.download("1.0.5")),
        run: start,
    },
    Scenario {
        name: "update",
        installed_before: Some("1.0.5"),
        installed_after: Some("1.0.6"),
        prepare: |device| {
            device.download("1.0.5");
            start(device);
            device.download("1.0.6");
        },
        run: start,
    },
    Scenario {
        name: "start without an update",
        installed_before: Some("1.0.5"),
        installed_after: Some("1.0.5"),
        prepare: |device| {
            device.download("1.0.5");
            start(device);
        },
        run: start,
    },
    Scenario {
        name: "install for the next start",
        installed_before: Some("1.0.5"),
        installed_after: Some("1.0.6"),
        prepare: |device| {
            device.download("1.0.5");
            start(device);
            device.download("1.0.6");
        },
        run: |device| drop(device.manager().install(&device.dir.join("bundle")).unwrap()),
    },
    Scenario {
        name: "uninstall",
        installed_before: Some("1.0.5"),
        installed_after: None,
        prepare: |device| {
            device.download("1.0.5");
            start(device);
        },
        run: |device| device.manager().uninstall().unwrap(),
    },
];

// --- The process dies ---

const CHILD: &str = "SCION_OTA_CHILD";

/// Runs `task` in a child process, which is this test binary again. The process aborts after it has
/// done `abort_after` things to the disk.
fn child(task: &str, abort_after: usize, device: &Device) -> bool {
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "power_cut_tests::child_process", "--nocapture"])
        .env(CHILD, format!("{task}|{abort_after}|{}|{}", device.now, device.dir.display()))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    status.unwrap().success()
}

/// Not a test of its own: what [`child`] runs.
#[test]
fn child_process() {
    let Ok(args) = std::env::var(CHILD) else {
        return;
    };
    let args: Vec<_> = args.splitn(4, '|').collect();
    let device = Device { dir: Path::new(args[3]), now: args[2].parse().unwrap() };
    ABORT_AFTER.set(Some(args[1].parse().unwrap()));
    (SCENARIOS.iter().find(|scenario| scenario.name == args[0]).unwrap().run)(&device);
}

#[test]
fn killing_the_process_at_any_point_leaves_the_old_patch_or_the_new_one() {
    for scenario in SCENARIOS {
        for abort_after in 1.. {
            let dir = temp_dir();
            (scenario.prepare)(&Device::before(&dir));
            let finished = child(scenario.name, abort_after, &Device::during(&dir));
            Device::after(&dir).check(
                scenario.installed_before,
                scenario.installed_after,
                scenario.installed_before,
                &format!("{}, killed after {abort_after}", scenario.name),
            );
            fs::remove_dir_all(&dir).unwrap();
            if finished {
                assert!(abort_after > 3, "{}: nothing was interrupted", scenario.name);
                break;
            }
        }
    }
}

#[test]
fn another_process_cannot_install_at_the_same_time() {
    let dir = temp_dir();
    let device = Device::before(&dir);
    device.download("1.0.5");
    let held = device.manager().lock().unwrap();
    assert!(!child("install for the next start", usize::MAX, &device));
    assert!(!dir.join("state/current").exists());
    drop(held);
    assert!(child("install for the next start", usize::MAX, &device));
    assert_eq!(device.start(), Ok("1.0.5".into()));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_start_cut_short_once_is_tried_again_and_twice_is_not() {
    let dir = temp_dir();
    let mut device = Device::before(&dir);
    device.download("1.0.5");
    start(&device);
    device.now += 1;
    LOG.take();
    start(&device);
    // Before it removes the lock and syncs that.
    let last = LOG.take().len() - 2;
    let cut_short = |device: &mut Device| {
        device.now += 1;
        assert!(!child("start without an update", last, device));
        assert!(device.manager().pending_lock_path().exists());
        device.now += 1;
    };
    cut_short(&mut device);
    assert_eq!(device.start(), Ok("1.0.5".into()));
    cut_short(&mut device);
    cut_short(&mut device);
    assert!(matches!(device.start(), Err(OtaError::PreviousBootCrashed(_))));
    device.download("1.0.6");
    assert_eq!(device.start(), Ok("1.0.6".into()));
    fs::remove_dir_all(&dir).unwrap();
}

// --- The power fails ---

/// Files with their contents, and directories.
type Tree = BTreeMap<PathBuf, Option<Vec<u8>>>;

fn read_tree(dir: &Path, tree: &mut Tree) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            tree.insert(path.clone(), None);
            read_tree(&path, tree);
        } else {
            tree.insert(path.clone(), Some(fs::read(&path).unwrap()));
        }
    }
}

fn write_tree(from: &Path, to: &Path, tree: &Tree) {
    for (path, contents) in tree {
        let path = to.join(path.strip_prefix(from).unwrap());
        match contents {
            Some(contents) => fs::write(path, contents).unwrap(),
            None => fs::create_dir(path).unwrap(),
        }
    }
}

/// How much of what was written is there, if it was not synced.
#[derive(Clone, Copy)]
enum Torn {
    Whole,
    Half,
    Empty,
    Zeros,
}

fn apply(tree: &mut Tree, op: &Op, torn: Torn) {
    let is_dir = |tree: &Tree, path: &Path| tree.get(path).is_some_and(Option::is_none);
    match op {
        Op::CreateDir(path) => {
            tree.entry(path.clone()).or_insert(None);
        }
        // What is in a directory whose own name was lost is lost as well.
        Op::Write(path, data) if is_dir(tree, path.parent().unwrap()) => {
            let data = match torn {
                Torn::Whole => data.clone(),
                Torn::Half => data[..data.len() / 2].to_vec(),
                Torn::Empty => Vec::new(),
                Torn::Zeros => vec![0; data.len()],
            };
            tree.insert(path.clone(), Some(data));
        }
        Op::Rename(from, to) if is_dir(tree, to.parent().unwrap()) => {
            let moved: Vec<_> = tree.keys().filter(|p| p.starts_with(from)).cloned().collect();
            for path in moved {
                let contents = tree.remove(&path).unwrap();
                let rest = path.strip_prefix(from).unwrap();
                let dest = if rest == Path::new("") { to.clone() } else { to.join(rest) };
                tree.insert(dest, contents);
            }
        }
        Op::Remove(path) => tree.retain(|p, _| !p.starts_with(path)),
        _ => {}
    }
}

/// Every tree that `log` may have made of `before` when the power fails right after it.
fn after_power_cut(before: &Tree, log: &[Op]) -> BTreeSet<Tree> {
    let synced_dir = |i: usize, name: &Path| {
        log[i..].iter().any(|op| matches!(op, Op::SyncDir(dir) if Some(&**dir) == name.parent()))
    };
    let mut is_durable: Vec<bool> = (0..log.len())
        .map(|i| match &log[i] {
            Op::CreateDir(name) | Op::Write(name, _) | Op::Rename(_, name) | Op::Remove(name) => {
                synced_dir(i, name)
            }
            Op::SyncFile(_) | Op::SyncDir(_) => true,
        })
        .collect();
    // What was renamed for good was there.
    for i in (0..log.len()).rev() {
        if let Op::Rename(from, _) = &log[i]
            && is_durable[i]
        {
            for j in 0..i {
                if matches!(&log[j], Op::CreateDir(p) | Op::Write(p, _) if p == from) {
                    is_durable[j] = true;
                }
            }
        }
    }
    let is_synced = |i: usize| {
        let Op::Write(path, _) = &log[i] else {
            return true;
        };
        log[i..].iter().any(|op| matches!(op, Op::SyncFile(p) if p == path))
    };

    let mut trees = BTreeSet::from([before.clone()]);
    for (i, op) in log.iter().enumerate() {
        let torn: &[Torn] = match is_synced(i) {
            true => &[Torn::Whole],
            false => &[Torn::Whole, Torn::Half, Torn::Empty, Torn::Zeros],
        };
        let mut next = if is_durable[i] { BTreeSet::new() } else { trees.clone() };
        for tree in trees {
            for torn in torn {
                let mut tree = tree.clone();
                apply(&mut tree, op, *torn);
                next.insert(tree);
            }
        }
        trees = next;
    }
    trees
}

#[test]
fn a_power_cut_at_any_point_leaves_the_old_patch_or_the_new_one() {
    for scenario in SCENARIOS {
        let dir = temp_dir();
        (scenario.prepare)(&Device::before(&dir));
        let mut before = Tree::new();
        read_tree(&dir, &mut before);
        LOG.take();
        (scenario.run)(&Device::during(&dir));
        let log = LOG.take();
        assert!(log.len() > 3, "{}: {log:?}", scenario.name);

        let mut checked = BTreeSet::new();
        for done in 0..=log.len() {
            for tree in after_power_cut(&before, &log[..done]) {
                let is_finished = done == log.len();
                if is_finished {
                    let lock = dir.join("state/pending_patch.lock");
                    assert!(!tree.contains_key(&lock), "{}: the lock is back", scenario.name);
                }
                if !checked.insert((is_finished, tree.clone())) {
                    continue;
                }
                let copy = temp_dir();
                write_tree(&dir, &copy, &tree);
                let context = format!("{}, power cut after {:?}", scenario.name, log[..done].last());
                // What has finished is kept.
                let before = match is_finished {
                    true => scenario.installed_after,
                    false => scenario.installed_before,
                };
                Device::after(&copy).check(
                    before,
                    scenario.installed_after,
                    scenario.installed_before,
                    &context,
                );
                fs::remove_dir_all(&copy).unwrap();
            }
        }
        println!("{}: {} operations, {} states", scenario.name, log.len(), checked.len());
        fs::remove_dir_all(&dir).unwrap();
    }
}
