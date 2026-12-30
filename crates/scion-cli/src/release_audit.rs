//! Release-binary audit (SCION016): no interpreted or downloaded code, which App Store guideline
//! 2.5.2 forbids, and no debugging socket.
//!
//! A shipped Scion app is ahead-of-time native Rust. The `wasmi` interpreter (behind the `ota` /
//! `hot-reload` features) is refused at compile time in release builds, and this audit is the
//! second line: it reads the binaries themselves, so a toolchain or dependency change that sneaks one
//! back in fails here instead of App Review. `scion check --strict` audits what a project has built,
//! and `scion ship` what is inside the finished `.ipa`, `.apk` or `.aab`.
//!
//! Every audit records the SHA-256 of the bytes it read, so a result cannot be mistaken for one about
//! another binary. What it cannot see: a symbol name assembled at run time, code inside a compressed
//! resource, and what a loader the platform allows is asked to load. See `docs/IOS_DEPLOY.md`.

use std::fs;
use std::path::{Path, PathBuf};

use goblin::elf::Elf;
pub use scion_ios_deploy::ForbiddenReleaseSymbol as ForbiddenPattern;
pub use scion_ios_deploy::signing::FORBIDDEN_RELEASE_SYMBOLS as FORBIDDEN;
use scion_ios_deploy::{app_bundle_binaries, forbidden_in, is_mach_o_file};
use serde::Serialize;

use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::build_lock;
use crate::plugin::sha256_hex;
use crate::store_audit::{Audit, audit_elf};

/// Dalvik classes that load code from outside the package.
const DEX_LOADERS: [&str; 4] = [
    "Ldalvik/system/DexClassLoader;",
    "Ldalvik/system/InMemoryDexClassLoader;",
    "Ldalvik/system/PathClassLoader;",
    "Ldalvik/system/DelegateLastClassLoader;",
];

/// Java classes that accept connections.
const DEX_LISTENERS: [&str; 2] = ["Ljava/net/ServerSocket;", "Landroid/net/LocalServerSocket;"];

/// What an audit read, and what it found there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AuditedBinary {
    /// The file, relative to the package it is in if it is in one.
    pub path: String,
    /// SHA-256 of the bytes audited.
    pub sha256: String,
    /// Number of bytes audited.
    pub size_bytes: u64,
    /// Names of the forbidden patterns found.
    pub findings: Vec<String>,
}

impl AuditedBinary {
    fn new(path: String, bytes: &[u8]) -> Self {
        Self { path, sha256: sha256_hex(bytes), size_bytes: bytes.len() as u64, findings: Vec::new() }
    }
}

/// Audit of the binaries in a finished package.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackageAudit {
    /// Problems found.
    pub audit: Audit,
    /// Every binary read.
    pub binaries: Vec<AuditedBinary>,
    /// Those that hold the acceptance probe, which is judged by who the package is for: the acceptance app
    /// is a release build too, and it runs on the developer's own phones.
    pub acceptance_hooks: Vec<String>,
}

/// What `scion-ios` and `scion-android` have in them with the `motion-acceptance` feature, and only then:
/// the class of the iOS probe, and the tag that the Android one logs under.
const ACCEPTANCE_HOOKS: [&[u8]; 2] = [b"ScionMotionProbe", b"ScionAccept\0"];

/// How a binary with one of [`ACCEPTANCE_HOOKS`] is marked in the evidence.
const ACCEPTANCE_FINDING: &str = "motion-acceptance";

impl PackageAudit {
    fn look_for_hooks(&mut self, record: &mut AuditedBinary, bytes: &[u8]) {
        if ACCEPTANCE_HOOKS.iter().any(|hook| contains(bytes, hook)) {
            record.findings.push(ACCEPTANCE_FINDING.to_string());
            self.acceptance_hooks.push(record.path.clone());
        }
    }
}

/// Returns the [`FORBIDDEN`] patterns found in `binary`, in table order; empty for a clean artifact.
pub fn audit_release_binary(binary: &Path) -> Result<Vec<&'static ForbiddenPattern>, String> {
    Ok(forbidden_in(&read(binary)?))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle)
}

/// Audits every binary inside a finished iOS `.app`, its frameworks and extensions included.
///
/// A bundled interpreter is an error whether or not the app also carries a guest for it to run:
/// guideline 2.5.2 and license section 3.3.1(B) turn on what the interpreter runs, which a scan cannot
/// tell, so Scion ships none.
pub fn audit_ios_binaries(app: &Path) -> PackageAudit {
    let mut found = PackageAudit::default();
    let binaries = match app_bundle_binaries(app) {
        Ok(binaries) => binaries,
        Err(e) => {
            found.audit.errors.push(format!("cannot audit the app (SCION016): {e}"));
            return found;
        }
    };
    for binary in binaries {
        let bytes = match read(&binary) {
            Ok(bytes) => bytes,
            Err(e) => {
                found.audit.errors.push(e);
                continue;
            }
        };
        let mut record = AuditedBinary::new(relative(&binary, app), &bytes);
        for pattern in forbidden_in(&bytes) {
            record.findings.push(pattern.name.to_string());
            found.audit.errors.push(format!(
                "guideline 2.5.2 (SCION016): {}: `{}`: {}",
                record.path, pattern.name, pattern.reason
            ));
        }
        if contains(&bytes, b"_listen\0") {
            found.audit.warnings.push(accepts_connections(&record.path));
        }
        found.look_for_hooks(&mut record, &bytes);
        found.binaries.push(record);
    }
    found
}

/// Audits every native library and dex file in an unzipped `.apk` or `.aab`, wherever it is.
///
/// `own_library` is the app's Rust library, which must be there and load nothing. The code of a vendor that a
/// plugin brings may load its own parts, which Google Play allows, so for an app that has some that is a warning.
/// `vendor_code` names it, and the warning repeats the names: a dex does not say which class came from where.
pub fn audit_android_binaries(unpacked: &Path, own_library: &str, vendor_code: &[String]) -> PackageAudit {
    let mut found = PackageAudit::default();
    let mut has_own = false;
    let files = match files_under(unpacked) {
        Ok(files) => files,
        Err(e) => {
            found.audit.errors.push(e);
            return found;
        }
    };
    for path in files {
        let bytes = match read(&path) {
            Ok(bytes) => bytes,
            Err(e) => {
                found.audit.errors.push(e);
                continue;
            }
        };
        let shown = relative(&path, unpacked);
        let is_library = path.extension().is_some_and(|ext| ext == "so");
        if is_library || bytes.starts_with(b"\x7fELF") {
            let is_own = path.file_name().is_some_and(|name| name == own_library);
            has_own |= is_own;
            found.audit.errors.extend(audit_elf(&path).errors);
            let (mut record, audit) = audit_android_library(&shown, &bytes, is_own);
            found.look_for_hooks(&mut record, &bytes);
            found.audit.errors.extend(audit.errors);
            found.audit.warnings.extend(audit.warnings);
            found.binaries.push(record);
        } else if bytes.starts_with(b"dex\n") {
            let mut record = AuditedBinary::new(shown, &bytes);
            for class in DEX_LOADERS.iter().filter(|class| contains(&bytes, class.as_bytes())) {
                record.findings.push((*class).to_string());
                let message = format!("SCION016: {}: `{class}` loads code at run time", record.path);
                if vendor_code.is_empty() {
                    found.audit.errors.push(message);
                } else {
                    let vendor = vendor_code.join("; ");
                    found.audit.warnings.push(format!("{message}. The app has vendor code, which may: {vendor}"));
                }
            }
            if DEX_LISTENERS.iter().any(|class| contains(&bytes, class.as_bytes())) {
                found.audit.warnings.push(accepts_connections(&record.path));
            }
            found.binaries.push(record);
        } else if bytes.starts_with(b"PK\x03\x04") {
            found.audit.warnings.push(format!("SCION016: {shown} is an archive, whose contents were not audited"));
        }
    }
    if !has_own {
        found.audit.errors.push(format!("the package does not hold {own_library}"));
    }
    found
}

/// The Android runner's source: every `native` method it declares must have an implementation in
/// the app's library, except those a feature or a debug build adds.
const SCION_HOST_JAVA: &str = include_str!("../../../templates/android-runner/src/dev/scion/runner/ScionHost.java");

/// Natives the runner only calls when the app enables the SDK module, or in debug and `devtools`
/// builds; an app without them is complete without these.
const OPTIONAL_NATIVES: [&str; 15] = [
    "nativeOnNetworkChange", "nativeOnBiometricResult", "nativeOnLocationUpdate", "nativeOnLocationError",
    "nativeOnDocumentPicked", "nativeOnPhotosPicked", "nativeOnCameraCapture", "nativeOnQrLumaFrame",
    "nativeFrameTelemetry", "nativeFrameMetrics", "nativeToggleOverlay", "nativeHudSnapshot", "nativeInspectNode",
    "nativeSelectedNode", "nativeInspectMode",
];

/// What the runner's class puts before the name of a native in the library.
const NATIVE_PREFIX: &str = "Java_dev_scion_runner_ScionHost_";

/// The `native` methods `ScionHost.java` declares, by name.
pub fn runner_natives() -> Vec<&'static str> {
    let mut names: Vec<&str> = SCION_HOST_JAVA
        .lines()
        .filter(|line| line.contains(" native "))
        .filter_map(|line| line.split('(').next())
        .filter_map(|head| head.split_whitespace().last())
        .filter(|name| name.starts_with("native"))
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// The natives every app's library must define.
fn required_natives() -> Vec<&'static str> {
    runner_natives().into_iter().filter(|name| !OPTIONAL_NATIVES.contains(name)).collect()
}

/// Audits one Android library by its imports and its exports. `dlsym` alone loads nothing, and the
/// Rust standard library uses it to look for newer libc functions.
pub fn audit_android_library(name: &str, bytes: &[u8], is_own: bool) -> (AuditedBinary, Audit) {
    let mut record = AuditedBinary::new(name.to_string(), bytes);
    let mut audit = Audit::default();
    for pattern in forbidden_in(bytes) {
        record.findings.push(pattern.name.to_string());
        audit.errors.push(format!("SCION016: {name}: `{}`: {}", pattern.name, pattern.reason));
    }
    let elf = match Elf::parse(bytes) {
        Ok(elf) => elf,
        Err(e) => {
            audit.errors.push(format!("SCION016: cannot read the imports of {name}: {e}"));
            return (record, audit);
        }
    };
    for import in elf.dynsyms.iter().filter(|symbol| symbol.is_import()) {
        match elf.dynstrtab.get_at(import.st_name) {
            Some(loader @ ("dlopen" | "android_dlopen_ext")) => {
                record.findings.push(loader.to_string());
                let message = format!("SCION016: {name}: `{loader}` loads code at run time");
                if is_own { audit.errors.push(message) } else { audit.warnings.push(message) }
            }
            Some("listen") => audit.warnings.push(accepts_connections(name)),
            _ => {}
        }
    }
    if is_own {
        for symbol in undefined_natives(&elf) {
            audit.errors.push(missing_native(name, &symbol));
            record.findings.push(symbol);
        }
    }
    (record, audit)
}

/// The JNI functions the runner calls and `elf` does not export. A library without one dies with
/// `UnsatisfiedLinkError` at the first call (a build without LTO drops a JNI function nothing
/// references).
fn undefined_natives(elf: &Elf<'_>) -> Vec<String> {
    let defined: std::collections::HashSet<&str> = elf
        .dynsyms
        .iter()
        .filter(|symbol| !symbol.is_import() && symbol.is_function())
        .filter_map(|symbol| elf.dynstrtab.get_at(symbol.st_name))
        .collect();
    required_natives()
        .into_iter()
        .map(|native| format!("{NATIVE_PREFIX}{native}"))
        .filter(|symbol| !defined.contains(symbol.as_str()))
        .collect()
}

fn missing_native(name: &str, symbol: &str) -> String {
    let native = symbol.trim_start_matches(NATIVE_PREFIX);
    format!("SCION024: {name}: the runner's `{native}` has no implementation in the library (`{symbol}` is not exported)")
}

/// What is wrong with the app's library `name` as far as the runner's calls go. A debug build is held
/// to this alone: it loads code at run time to hot reload.
pub(crate) fn missing_natives(name: &str, bytes: &[u8]) -> Result<Vec<String>, String> {
    let elf = Elf::parse(bytes).map_err(|e| format!("cannot read the exports of {name}: {e}"))?;
    Ok(undefined_natives(&elf).iter().map(|symbol| missing_native(name, symbol)).collect())
}

fn accepts_connections(path: &str) -> String {
    format!("SCION016: {path} can accept network connections; check that a release needs to")
}

/// `path` as it is called inside `root`.
pub(crate) fn relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).display().to_string()
}

/// Every file under `root`, without following links.
pub(crate) fn files_under(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let fail = |e: std::io::Error| format!("cannot read {}: {e}", dir.display());
        for entry in fs::read_dir(&dir).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let kind = entry.file_type().map_err(fail)?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

/// One of a project's iOS release binaries, audited.
#[derive(Clone, Debug)]
pub struct BuiltBinary {
    /// What was read. Its findings leave out what a dev host is allowed.
    pub record: AuditedBinary,
    /// The forbidden patterns among them.
    pub found: Vec<&'static ForbiddenPattern>,
    /// Where it is.
    pub path: PathBuf,
}

/// Audits every iOS release binary `project_root` has built. Fails when it cannot find or read them.
pub fn audit_built_binaries(project_root: &Path) -> Result<Vec<BuiltBinary>, String> {
    let audited = ios_release_binaries(project_root)?.into_iter().map(|path| {
        let bytes = read(&path)?;
        let mut record = AuditedBinary::new(relative(&path, project_root), &bytes);
        let found = allowed_for_project(project_root, &path, forbidden_in(&bytes));
        record.findings = found.iter().map(|pattern| pattern.name.to_string()).collect();
        Ok(BuiltBinary { record, found, path })
    });
    audited.collect()
}

/// The `binaries` that are not known to be what the current source builds, each with the reason and
/// what to do about it.
///
/// Times cannot answer this. A Cargo that keeps its build units by content puts an old file back when
/// a source was only touched, or changed and restored; and a binary copied in from elsewhere is newer
/// than every source. So the bytes must be those of a build unit Cargo keeps, unchanged since Cargo
/// recorded it, and Cargo must have nothing to compile before it calls that unit up to date.
pub fn unproven(project_root: &Path, binaries: &[BuiltBinary]) -> Vec<(String, String)> {
    let doubts = |binary: &BuiltBinary, why: &str| (binary.record.path.clone(), why.to_string());
    let Some(layout) = cargo_layout(project_root) else {
        let why = "Cargo cannot read the project it would come from";
        return binaries.iter().map(|binary| doubts(binary, why)).collect();
    };
    let doubted = |binary: &BuiltBinary| Some(doubts(binary, &prove(project_root, &layout, binary).err()?));
    binaries.iter().filter_map(doubted).collect()
}

fn prove(project_root: &Path, layout: &CargoLayout, binary: &BuiltBinary) -> Result<(), String> {
    let file = binary.path.file_name().unwrap_or_default().to_string_lossy();
    let artifact = layout
        .artifacts
        .iter()
        .find(|artifact| artifact.file == file)
        .ok_or("no package of this project builds it; delete it")?;
    // <target directory>/<triple>/release/<file>
    let above = |levels: usize| binary.path.ancestors().nth(levels).unwrap_or(Path::new(""));
    let triple = above(2).file_name().unwrap_or_default().to_string_lossy();
    // An iOS app with native plugins was linked with their adapters, and Cargo has to hear of them again.
    let linked = if triple == "aarch64-apple-ios" && artifact.selector.iter().any(|it| it == "--bin") {
        let adapters = crate::xcode::adapters::find(project_root, &artifact.package, crate::android_adapters::Archives::LeftOut)?;
        adapters.linked(crate::xcode::adapters::Target::new(&triple, true))?
    } else {
        crate::xcode::adapters::Linked::default()
    };
    let build = if linked == crate::xcode::adapters::Linked::default() {
        format!("cargo build --release --target {triple} -p {} {}", artifact.package, artifact.selector.join(" "))
    } else {
        format!("scion build --release --platform ios --package {}", artifact.package)
    };
    let rebuild = |why: String| format!("{why}. Build it with `{build}`");
    let units = [&layout.build_dir, &layout.target_dir, above(3)].map(|dir| dir.join(&*triple).join("release"));

    let unit = unit_of(&binary.path, &binary.record.sha256, artifact, &units)
        .and_then(|unit| unit.ok_or("Cargo keeps no build of these bytes, so nothing says what they were built from".into()))
        .map_err(rebuild)?;
    // The question must not change what is asked about: Cargo puts its own file in place of any other.
    let aside = above(2).join(format!(".scion-audited-{}-{file}", std::process::id()));
    let kept = fs::hard_link(&binary.path, &aside).is_ok();
    let answer = up_to_date(project_root, layout, artifact, &unit, above(3), &triple, &linked);
    let unchanged = read(&binary.path).is_ok_and(|bytes| sha256_hex(&bytes) == binary.record.sha256);
    let current = answer.and_then(|current| {
        let sha256 = sha256_hex(&read(&current)?);
        // Cargo does not look at the bytes it links into place, so its own file is examined too.
        let whole = unit_of(&current, &sha256, artifact, &units)?.is_some();
        Ok(whole && sha256 == binary.record.sha256)
    });
    if kept && !unchanged {
        fs::rename(&aside, &binary.path).map_err(|e| format!("cannot restore it after asking Cargo: {e}"))?;
    }
    let _ = fs::remove_file(&aside);
    match current {
        Ok(true) => Ok(()),
        Ok(false) => Err(rebuild("the current source builds another binary".to_string())),
        Err(why) => Err(rebuild(why)),
    }
}

/// One build of an artifact, as Cargo keeps it.
struct Unit {
    /// The `cargo build` arguments that choose the features it was built with.
    features: Vec<String>,
    /// Whether it was built as `scion ship` and `scion build` do, which keep the crash symbols.
    symbols: bool,
}

/// The unit of `artifact` that `binary` is, by hard link or else by content. An error when it is one
/// that was written to after Cargo recorded it: writing to a hard link also changes the unit.
fn unit_of(binary: &Path, sha256: &str, artifact: &Artifact, dirs: &[PathBuf]) -> Result<Option<Unit>, String> {
    let entries = |dir: PathBuf| fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path());
    let recorded = |dir: PathBuf| {
        let json = dir.join(format!("{}.json", artifact.fingerprint));
        json.is_file().then_some(dir)
    };
    // Each directory with files, and the records that may belong to them. The older layout keeps the
    // files of all units together.
    let mut kept: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for dir in dirs {
        let units = entries(dir.join("build").join(&artifact.package));
        kept.extend(units.map(|unit| (unit.join("out"), recorded(unit.join("fingerprint")).into_iter().collect())));
        let ours = |path: &PathBuf| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.rsplit_once('-').is_some_and(|(package, _)| package == artifact.package)
        };
        let records = entries(dir.join(".fingerprint")).filter(ours).filter_map(recorded).collect();
        kept.push((dir.join("deps"), records));
    }
    let files = || {
        let files = kept.iter().filter(|(_, records)| !records.is_empty());
        files.flat_map(|(dir, records)| entries(dir.clone()).filter(|file| file.is_file()).map(move |file| (file, records)))
    };
    let size = |path: &Path| fs::metadata(path).map(|meta| meta.len()).ok();
    let same = |file: &Path| size(file) == size(binary) && read(file).is_ok_and(|bytes| sha256_hex(&bytes) == sha256);
    let Some((file, records)) =
        files().find(|(file, _)| same_file(file, binary)).or_else(|| files().find(|(file, _)| same(file)))
    else {
        return Ok(None);
    };

    // Cargo stamps the start of a unit before compiling and records its fingerprint after: what the
    // compiler wrote lies between the two, whenever the unit is used again.
    let modified = |path: PathBuf| fs::metadata(path).and_then(|meta| meta.modified()).ok();
    let written = modified(file.clone());
    let during = |record: &&PathBuf| {
        let started = modified(record.join(format!("{}.timestamp", artifact.fingerprint)))
            .or_else(|| modified(record.join("invoked.timestamp")));
        let finished = modified(record.join(format!("{}.json", artifact.fingerprint)));
        started.is_some() && finished.is_some() && started <= written && written <= finished
    };
    let record = records.iter().find(during).ok_or_else(|| {
        let unit = file.ancestors().nth(if file.parent().is_some_and(|dir| dir.ends_with("out")) { 2 } else { 0 });
        format!("Cargo's own copy was written to after it was built. Remove {}", unit.unwrap_or(&file).display())
    })?;
    let json = fs::read(record.join(format!("{}.json", artifact.fingerprint))).unwrap_or_default();
    let json: serde_json::Value = serde_json::from_slice(&json).unwrap_or_default();
    let list = |key: &str| -> Vec<String> {
        json[key].as_str().and_then(|text| serde_json::from_str(text).ok()).unwrap_or_default()
    };
    let (on, declared) = (list("features"), list("declared_features"));
    let is_default = |name: &String| name == "default";
    let mut features = Vec::new();
    if !on.iter().any(is_default) && declared.iter().any(is_default) {
        features.push("--no-default-features".to_string());
    }
    if !on.is_empty() {
        features.extend(["--features".to_string(), on.join(",")]);
    }
    let mut bundle = file.clone().into_os_string();
    bundle.push(".dSYM");
    Ok(Some(Unit { features, symbols: Path::new(&bundle).is_dir() }))
}

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let id = |path: &Path| fs::metadata(path).map(|meta| (meta.dev(), meta.ino())).ok();
    id(a).is_some() && id(a) == id(b)
}

/// Without a way to tell two names of one file, only the content decides.
#[cfg(not(unix))]
fn same_file(_: &Path, _: &Path) -> bool {
    false
}

/// Stands in for the compiler. It answers Cargo's questions about rustc, and compiles nothing.
const NO_COMPILER: &str = r#"#!/bin/sh
crate=; last=
for arg in "$@"; do [ "$last" = --crate-name ] && crate=$arg; last=$arg; done
case "$crate" in ''|___) exec "$@" ;; esac
echo "scion: would compile $crate" >&2
exit 1
"#;

/// Asks Cargo for `artifact` with a compiler that refuses to work, and returns the file Cargo names.
/// Fails when anything would have to be compiled first.
fn up_to_date(
    project_root: &Path,
    layout: &CargoLayout,
    artifact: &Artifact,
    unit: &Unit,
    target_dir: &Path,
    triple: &str,
    linked: &crate::xcode::adapters::Linked,
) -> Result<PathBuf, String> {
    let temp = crate::ship::TempDirGuard::new("no_compiler")?;
    let compiler = temp.path().join("rustc");
    fs::write(&compiler, NO_COMPILER).map_err(|e| format!("cannot write {}: {e}", compiler.display()))?;
    #[cfg(unix)]
    fs::set_permissions(&compiler, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .map_err(|e| format!("cannot write {}: {e}", compiler.display()))?;

    let mut runner = ScionCargoRunner::detect(BuildKind::Cross, project_root);
    if !crate::toolchain::active_cargo_is_fork() {
        runner = runner.with_target_dir(target_dir);
    }
    let mut cargo = runner.command();
    cargo
        .args([linked.verb(), "-v", "--release", "--locked", "--offline", "--message-format=json", "--target", triple])
        .args(["-p", &artifact.package_id])
        .args(&artifact.selector)
        .args(&unit.features)
        .current_dir(project_root)
        .env("RUSTC_WRAPPER", &compiler);
    if unit.symbols {
        cargo.envs(crate::symbols::ios_symbol_env()).env("IPHONEOS_DEPLOYMENT_TARGET", crate::store_audit::MIN_IOS_VERSION);
    }
    linked.finish(&mut cargo, &artifact.file);
    let out = build_lock::hold(project_root, Some(&layout.target_dir), "scion check")
        .map_err(|e| e.to_string())
        .and_then(|_lock| build_lock::output(&mut cargo).map_err(|e| format!("cannot run Cargo: {e}")))?;
    let errors = String::from_utf8_lossy(&out.stderr);
    if let Some(name) = errors.lines().find_map(|line| line.trim().strip_prefix("scion: would compile ")) {
        // "Dirty name v0.1.0 (/path): the file `src/lib.rs` has changed (times)". New units get no such line.
        let dirty = errors.lines().find_map(|line| line.trim().strip_prefix("Dirty ")?.split_once("): "));
        let why = dirty.map_or("this source has no build of it", |(_, why)| why.split(" (").next().unwrap_or(why));
        return Err(format!("Cargo would compile `{name}` first: {why}"));
    }
    if !out.status.success() {
        let said = errors.lines().find(|line| line.starts_with("error") || line.contains("refused"));
        let said = said.or(errors.lines().last()).unwrap_or("nothing");
        return Err(format!("Cargo could not say whether it is up to date ({}): {said}", out.status));
    }
    let named = String::from_utf8_lossy(&out.stdout).lines().find_map(|line| {
        let message: serde_json::Value = serde_json::from_str(line).ok()?;
        let ours = message["reason"] == "compiler-artifact" && message["package_id"] == artifact.package_id.as_str();
        let files = message["filenames"].as_array().filter(|_| ours)?;
        let mut files = files.iter().filter_map(|file| file.as_str().map(PathBuf::from));
        files.find(|file| file.file_name().is_some_and(|name| name == artifact.file.as_str()))
    });
    named.ok_or_else(|| "Cargo names no such file among what it builds".to_string())
}

/// The iOS release executables a project has built: Mach-O files directly under
/// `<target>/aarch64-apple-ios/release/`.
///
/// Everything in the project's own `target/` and in `CARGO_TARGET_DIR` counts. The workspace's
/// target directory and Scion's shared build cache also hold other projects' binaries, so there only
/// the artifacts of the packages under `project_root` do. Not being able to tell is an error.
pub fn ios_release_binaries(project_root: &Path) -> Result<Vec<PathBuf>, String> {
    let env = |name: &str| std::env::var_os(name);
    let mut own = vec![project_root.join("target")];
    if let Some(explicit) = std::env::var_os("CARGO_TARGET_DIR") {
        own.push(PathBuf::from(explicit));
    }
    let mut shared = vec![project_root.join(crate::build_cache::resolve_target_dir(&env, false))];
    let built = cargo_layout(project_root);
    if built.is_none() && project_root.join("Cargo.toml").is_file() {
        return Err(
            "`cargo metadata` failed, so this project's release binaries cannot be found and audited. \
             Run `cargo metadata --no-deps --offline` to see why."
                .to_string(),
        );
    }
    shared.extend(built.as_ref().map(|layout| layout.target_dir.clone()));
    let artifacts = built.map(|layout| layout.artifacts).unwrap_or_default();
    let names: Vec<String> = artifacts.into_iter().map(|artifact| artifact.file).collect();
    release_binaries_in(&own, &shared, &names)
}

fn release_binaries_in(own: &[PathBuf], shared: &[PathBuf], names: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut seen = Vec::new();
    let dirs = own.iter().map(|dir| (dir, true)).chain(shared.iter().map(|dir| (dir, false)));
    for (dir, all) in dirs {
        let release = dir.join("aarch64-apple-ios").join("release");
        // Two of these are often one directory, spelled differently.
        let real = match fs::canonicalize(&release) {
            Ok(real) => real,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("cannot read {}: {e}", release.display())),
        };
        if seen.contains(&real) {
            continue;
        }
        seen.push(real);
        let fail = |e: std::io::Error| format!("cannot read {}: {e}", release.display());
        for entry in fs::read_dir(&release).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let path = entry.path();
            let ours = all || entry.file_name().to_str().is_some_and(|name| names.iter().any(|n| n == name));
            if ours && path.is_file() && is_mach_o_file(&path).map_err(|e| e.to_string())? {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Where cargo builds a project, and what its packages link to.
struct CargoLayout {
    target_dir: PathBuf,
    /// Where the intermediates go. Cargo versions that do not say keep them in `target_dir`.
    build_dir: PathBuf,
    artifacts: Vec<Artifact>,
}

/// A program or dynamic library that a package links.
struct Artifact {
    file: String,
    package: String,
    package_id: String,
    /// The `cargo build` arguments that choose it.
    selector: Vec<String>,
    /// The name of its records in a unit's fingerprint directory.
    fingerprint: String,
}

/// Asks cargo, because a member's binaries go to its workspace's target directory and
/// `.cargo/config.toml` can move that anywhere. `None` when there is no manifest cargo can read.
fn cargo_layout(project_root: &Path) -> Option<CargoLayout> {
    if !project_root.join("Cargo.toml").is_file() {
        return None;
    }
    parse_layout(&cargo_metadata(project_root)?, &fs::canonicalize(project_root).ok()?)
}

/// What Cargo knows about the workspace `project_root` is in, without its dependencies.
pub(crate) fn cargo_metadata(project_root: &Path) -> Option<serde_json::Value> {
    let out = std::process::Command::new("cargo")
        .args(["metadata", "--no-deps", "--offline", "--format-version", "1"])
        .current_dir(project_root)
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    serde_json::from_slice(&out.stdout).ok()
}

fn parse_layout(metadata: &serde_json::Value, project_root: &Path) -> Option<CargoLayout> {
    let mut artifacts = Vec::new();
    for package in metadata["packages"].as_array()? {
        let manifest = Path::new(package["manifest_path"].as_str()?);
        let manifest = fs::canonicalize(manifest).unwrap_or_else(|_| manifest.to_path_buf());
        if !manifest.starts_with(project_root) {
            continue;
        }
        let (Some(package_name), Some(package_id)) = (package["name"].as_str(), package["id"].as_str()) else { continue };
        for target in package["targets"].as_array().into_iter().flatten() {
            let Some(name) = target["name"].as_str() else { continue };
            let artifact = |file: String, kind: &str, selector: &[&str]| Artifact {
                file,
                package: package_name.to_string(),
                package_id: package_id.to_string(),
                selector: selector.iter().map(|arg| arg.to_string()).collect(),
                fingerprint: format!("{kind}-{name}"),
            };
            for kind in target["kind"].as_array().into_iter().flatten() {
                match kind.as_str() {
                    Some("bin") => artifacts.push(artifact(name.to_string(), "bin", &["--bin", name])),
                    Some("cdylib" | "dylib") => {
                        artifacts.push(artifact(format!("lib{}.dylib", name.replace('-', "_")), "lib", &["--lib"]));
                    }
                    _ => {}
                }
            }
        }
    }
    let target_dir = PathBuf::from(metadata["target_directory"].as_str()?);
    let build_dir = metadata["build_directory"].as_str().map_or_else(|| target_dir.clone(), PathBuf::from);
    Some(CargoLayout { target_dir, build_dir, artifacts })
}

/// Returns true when `binary` explicitly opted into the dev-host `wasmi` preview runtime: an
/// adjacent `apps/<binary>/scion.toml` or project-root `scion.toml` sets `dev_host.dev_host = true`
/// and names it in `dev_host.allow_wasmi_binaries`.
/// All other release binaries (including `scion-remote` and every user app) stay under strict
/// App Store Guideline 2.5.2 zero-`wasmi` enforcement.
#[must_use]
pub fn is_explicit_dev_host_binary(project_root: &Path, binary: &Path) -> bool {
    let Some(stem) = binary.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let candidates = [
        project_root.join("apps").join(stem),
        project_root.to_path_buf(),
    ];
    candidates.iter().filter_map(|dir| crate::scion_toml::ScionToml::load(dir).ok()).any(|toml| {
        toml.get("dev_host.dev_host").is_some_and(|on| on.trim() == "true")
            && toml.list("dev_host.allow_wasmi_binaries").iter().any(|name| name == stem)
    })
}

/// Takes `wasmi` out of what was found in a binary that [`is_explicit_dev_host_binary`]. Everything
/// else stays forbidden there too.
fn allowed_for_project(
    project_root: &Path,
    binary: &Path,
    mut found: Vec<&'static ForbiddenPattern>,
) -> Vec<&'static ForbiddenPattern> {
    if is_explicit_dev_host_binary(project_root, binary) {
        found.retain(|pattern| pattern.name != "wasmi");
    }
    found
}

/// Refuses to package a binary with anything [`FORBIDDEN`] in it. A dev host is no exception: it
/// may be built, never shipped.
pub fn require_ahead_of_time(binary: &Path) -> Result<(), String> {
    let found = audit_release_binary(binary)?;
    if found.is_empty() {
        return Ok(());
    }
    let why: Vec<String> = found.iter().map(|p| format!("`{}`: {}", p.name, p.reason)).collect();
    Err(format!(
        "{} breaks App Store guideline 2.5.2 or Scion's own release rules (SCION016): {}",
        binary.display(),
        why.join("; ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("scion_release_audit_{name}_{nanos}"));
        fs::create_dir_all(dir.join("target/aarch64-apple-ios/release")).unwrap();
        dir
    }

    fn mach_o(extra: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0xCF, 0xFA, 0xED, 0xFE];
        bytes.extend_from_slice(b"\0\0\0\0__TEXT\0main\0");
        bytes.extend_from_slice(extra);
        bytes
    }

    #[test]
    fn finds_the_interpreter_and_dynamic_loaders_in_a_release_binary() {
        let dir = temp_dir("dirty");
        let release = dir.join("target/aarch64-apple-ios/release");
        fs::write(release.join("app"), mach_o(b"_dlopen\0wasmi::engine\0")).unwrap();
        // Not Mach-O: a build script's output next to the executables is ignored.
        fs::write(release.join("app.d"), b"app: src/main.rs wasmi").unwrap();

        let binaries = ios_release_binaries(&dir).unwrap();
        assert_eq!(binaries, vec![release.join("app")]);
        let names: Vec<&str> = audit_release_binary(&binaries[0]).unwrap().iter().map(|p| p.name).collect();
        assert_eq!(names, ["wasmi", "dlopen"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pure_aot_binary_is_clean_and_prose_mentions_do_not_count() {
        let dir = temp_dir("clean");
        let release = dir.join("target/aarch64-apple-ios/release");
        // A message that talks about dlopen is not an import of it.
        fs::write(release.join("app"), mach_o(b"never calls dlopen\0")).unwrap();
        let binaries = ios_release_binaries(&dir).unwrap();
        assert_eq!(binaries.len(), 1);
        assert!(audit_release_binary(&binaries[0]).unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_project_without_release_artifacts_has_nothing_to_audit() {
        let dir = temp_dir("none");
        assert!(ios_release_binaries(&dir).unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_member_is_audited_where_its_workspace_builds_it() {
        let dir = temp_dir("member");
        let member = dir.join("apps/app");
        fs::create_dir_all(member.join("src")).unwrap();
        fs::write(dir.join("Cargo.toml"), "[workspace]\nresolver = \"2\"\nmembers = [\"apps/app\"]\n").unwrap();
        fs::write(
            member.join("Cargo.toml"),
            "[package]\nname = \"my-app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n",
        )
        .unwrap();
        fs::write(member.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(member.join("src/lib.rs"), "").unwrap();
        let release = dir.join("target/aarch64-apple-ios/release");
        for name in ["my-app", "libmy_app.dylib", "someone-else"] {
            fs::write(release.join(name), mach_o(b"_dlopen\0")).unwrap();
        }

        let names: Vec<String> = ios_release_binaries(&member)
            .unwrap()
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        assert_eq!(names, ["libmy_app.dylib", "my-app"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_shared_build_cache_is_audited_for_this_projects_artifacts_only() {
        let dir = temp_dir("shared");
        let release = dir.join("target/aarch64-apple-ios/release");
        for name in ["app", "other"] {
            fs::write(release.join(name), mach_o(b"")).unwrap();
        }
        let shared = [dir.join("target")];
        assert_eq!(release_binaries_in(&[], &shared, &["app".to_string()]).unwrap(), [release.join("app")]);
        assert_eq!(release_binaries_in(&shared, &shared, &[]).unwrap().len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn explicit_dev_host_opt_in_allows_wasmi_only_for_scion_go() {
        let dir = temp_dir("devhost");
        let release = dir.join("target/aarch64-apple-ios/release");
        fs::create_dir_all(dir.join("apps/scion-go")).unwrap();
        fs::write(
            dir.join("apps/scion-go/scion.toml"),
            "[dev_host]\ndev_host = true\nallow_wasmi_binaries = [\"scion-go\"]\n",
        )
        .unwrap();

        let go_bin = release.join("scion-go");
        let remote_bin = release.join("scion-remote");
        fs::write(&go_bin, mach_o(b"wasmi::engine\0")).unwrap();
        fs::write(&remote_bin, mach_o(b"wasmi::engine\0")).unwrap();

        // scion-go passes wasmi check via explicit dev_host opt-in
        let names = |path: &Path| -> Vec<&str> {
            let found = audit_release_binary(path).unwrap();
            allowed_for_project(&dir, path, found).iter().map(|p| p.name).collect()
        };
        assert!(names(&go_bin).is_empty());
        // but neither can be packaged.
        for binary in [&go_bin, &remote_bin] {
            assert!(require_ahead_of_time(binary).is_err_and(|e| e.contains("wasmi")));
        }
        // Being mentioned in a dev host's file is not being named by it.
        fs::write(
            dir.join("scion.toml"),
            "# scion-remote is strict\n[dev_host]\ndev_host = true\nallow_wasmi_binaries = [\"scion-go\"]\n",
        )
        .unwrap();
        assert!(!is_explicit_dev_host_binary(&dir, &remote_bin));
        // scion-remote stays strictly rejected if wasmi ever appears
        assert_eq!(names(&remote_bin), ["wasmi"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn evidence_names_the_exact_bytes_audited() {
        let dir = temp_dir("evidence");
        let binary = dir.join("target/aarch64-apple-ios/release/app");
        let build = |extra: &[u8]| {
            fs::write(&binary, mach_o(extra)).unwrap();
            audit_built_binaries(&dir).unwrap().remove(0)
        };

        let clean = build(b"");
        assert_eq!(clean.record.sha256, sha256_hex(&mach_o(b"")));
        assert!(clean.record.findings.is_empty());
        let dirty = build(b"SCION_DEVTOOLS_PORT");
        assert_eq!(dirty.record.findings, ["devtools-server"]);
        assert_ne!(dirty.record.sha256, clean.record.sha256);

        // Nothing here builds it, so it proves nothing about the source.
        let doubted = unproven(&dir, &[dirty]);
        assert_eq!(doubted.len(), 1);
        assert_eq!(doubted[0].0, "target/aarch64-apple-ios/release/app");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_layout_cargo_cannot_read_is_an_error() {
        let dir = temp_dir("layout");
        fs::write(dir.join("Cargo.toml"), "not a manifest").unwrap();
        assert!(audit_built_binaries(&dir).is_err_and(|e| e.contains("cargo metadata")));
        let _ = fs::remove_dir_all(&dir);
    }

    /// A 64-bit Android library, aligned to 16 KB, that imports `symbol`.
    #[test]
    fn every_native_of_the_runner_is_required_or_optional() {
        let natives = runner_natives();
        assert!(natives.len() >= 40, "{natives:?}");
        assert!(natives.contains(&"nativeOnLifecycle") && natives.contains(&"nativeInit"));
        for optional in OPTIONAL_NATIVES {
            assert!(natives.contains(&optional), "{optional} is no longer declared by ScionHost.java");
        }
        assert!(required_natives().contains(&"nativeOnLifecycle"));
        assert!(!required_natives().contains(&"nativeOnNetworkChange"));
    }

    #[test]
    fn a_library_without_the_runners_natives_is_refused() {
        // The fake library imports one symbol and defines none: every required native is missing.
        let (_, audit) = audit_android_library("libapp.so", &elf("dlsym", b""), true);
        assert!(audit.errors.iter().any(|e| e.contains("SCION024") && e.contains("nativeOnLifecycle")), "{:?}", audit.errors);
        assert_eq!(audit.errors.iter().filter(|e| e.contains("SCION024")).count(), required_natives().len());
        // A library that is not the app's own is not held to it.
        let (_, other) = audit_android_library("libother.so", &elf("dlsym", b""), false);
        assert!(!other.errors.iter().any(|e| e.contains("SCION024")));
    }

    fn elf(symbol: &str, extra: &[u8]) -> Vec<u8> {
        const HEADERS: u64 = 64 + 2 * 56;
        let strings = [b"\0", symbol.as_bytes(), b"\0"].concat();
        let (symtab, strtab) = (HEADERS, HEADERS + 48);
        // The SysV hash table is what says how many symbols there are.
        let hash = (strtab + strings.len() as u64).next_multiple_of(8);
        let dynamic = hash + 24;
        let size = dynamic + 6 * 16;

        let mut out = b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0".to_vec();
        let half = |out: &mut Vec<u8>, values: &[u16]| values.iter().for_each(|v| out.extend(v.to_le_bytes()));
        let word = |out: &mut Vec<u8>, values: &[u32]| values.iter().for_each(|v| out.extend(v.to_le_bytes()));
        let long = |out: &mut Vec<u8>, values: &[u64]| values.iter().for_each(|v| out.extend(v.to_le_bytes()));
        half(&mut out, &[3, 183]);
        word(&mut out, &[1]);
        long(&mut out, &[0, 64, 0]);
        word(&mut out, &[0]);
        half(&mut out, &[64, 56, 2, 64, 0, 0]);
        word(&mut out, &[1, 5]);
        long(&mut out, &[0, 0, 0, size, size, 0x4000]);
        word(&mut out, &[2, 6]);
        long(&mut out, &[dynamic, dynamic, dynamic, 96, 96, 8]);
        // The null symbol, then an undefined global function.
        long(&mut out, &[0, 0, 0]);
        word(&mut out, &[1, 0x12]);
        long(&mut out, &[0, 0]);
        out.extend(&strings);
        out.resize(hash as usize, 0);
        word(&mut out, &[1, 2, 1, 0, 0, 0]);
        long(&mut out, &[4, hash, 5, strtab, 6, symtab, 10, strings.len() as u64, 11, 24, 0, 0]);
        out.extend(extra);
        out
    }

    #[test]
    fn an_android_package_is_audited_by_what_its_libraries_import() {
        let dir = temp_dir("android");
        let package = dir.join("package");
        let write = |path: &str, bytes: &[u8]| {
            let path = package.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        };
        let audited = |vendor: bool| {
            let names = ["com.pay:sdk:1.0 (scion-plugin-pay)".to_string()];
            let found = audit_android_binaries(&package, "libapp.so", if vendor { &names } else { &[] });
            let loads = found.audit.warnings.iter().filter(|it| it.contains(".dex: `"));
            assert!(loads.clone().all(|it| it.ends_with("vendor code, which may: com.pay:sdk:1.0 (scion-plugin-pay)")), "{:?}", found.audit);
            // The fake library defines no symbol, so every runner native is missing; that is the
            // export check's own test, not this one's.
            let errors: Vec<String> = found.audit.errors.into_iter().filter(|e| !e.starts_with("SCION024")).collect();
            (errors, found.audit.warnings, found.binaries.len())
        };
        let own = "lib/arm64-v8a/libapp.so";

        write(own, &elf("dlsym", b""));
        write("classes.dex", b"dex\n035\0Ljava/lang/Object;");
        assert_eq!(audited(false), (vec![], vec![], 2));
        write(own, &elf("listen", b""));
        assert_eq!((audited(false).0.len(), audited(false).1.len()), (0, 1));
        for bad in [elf("dlopen", b""), elf("android_dlopen_ext", b""), elf("x", b"wasmi"), elf("x", b"SCION_DEVTOOLS_PORT")] {
            write(own, &bad);
            assert_eq!(audited(false).0.len(), 1);
        }
        write(own, &elf("x", b""));

        // A vendor's library may load its own parts, but a second interpreter is still one.
        write("res/raw/plugin.bin", &elf("dlopen", b""));
        assert_eq!((audited(true).0.len(), audited(true).1.len()), (0, 1));
        write("res/raw/plugin.bin", &elf("x", b"wasmi"));
        assert_eq!(audited(true).0.len(), 1);
        fs::remove_file(package.join("res/raw/plugin.bin")).unwrap();

        write("classes2.dex", b"dex\n035\0Ldalvik/system/DexClassLoader;");
        assert_eq!((audited(false).0.len(), audited(true).0.len(), audited(true).1.len()), (1, 0, 1));
        fs::remove_file(package.join("classes2.dex")).unwrap();

        write(own, b"\x7fELF");
        assert!(!audited(false).0.is_empty(), "a library that cannot be parsed is refused");
        fs::remove_file(package.join(own)).unwrap();
        assert!(audited(false).0[0].contains("libapp.so"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// The names are looked for in finished packages, so the probes have to go on having them.
    #[test]
    fn the_acceptance_probes_still_have_the_names_the_audit_looks_for() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let source = |file: &str| fs::read_to_string(crates.join(file)).unwrap();
        assert!(source("scion-ios/src/app/probe.rs").contains("#[name = \"ScionMotionProbe\"]"));
        assert!(source("scion-android/src/jni_bridge/probe.rs").contains("c\"ScionAccept\""));
        assert_eq!(ACCEPTANCE_HOOKS, [&b"ScionMotionProbe"[..], b"ScionAccept\0"]);
        // They are no rule for every release binary: the acceptance app is one, and is deployed as one.
        assert!(ACCEPTANCE_HOOKS.iter().all(|hook| forbidden_in(hook).is_empty()));
    }

    #[test]
    fn a_packaged_app_with_a_loader_is_refused() {
        let app = temp_dir("app").join("Demo.app");
        fs::create_dir_all(&app).unwrap();
        let info = "<plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>app</string></dict></plist>";
        fs::write(app.join("Info.plist"), info).unwrap();
        let audited = |binary: &[u8]| {
            fs::write(app.join("app"), binary).unwrap();
            let found = audit_ios_binaries(&app);
            (found.audit.errors.len(), found.audit.warnings.len(), found.binaries.len())
        };
        assert_eq!(audited(&mach_o(b"\0_dlclose\0")), (0, 0, 1));
        assert_eq!(audited(&mach_o(b"\0_listen\0")), (0, 1, 1));
        assert_eq!(audited(&mach_o(b"\0_dlopen\0")), (1, 0, 1));
        assert_eq!(audited(&mach_o(b"SCION_DEVTOOLS_PORT")), (1, 0, 1));
        for import in [
            &b"\0_dlopen_from\0"[..],
            b"\0_dlopen_preflight\0",
            b"\0_JSEvaluateScript\0",
        ] {
            assert_eq!(audited(&mach_o(import)), (1, 0, 1));
        }
        assert_eq!(
            audited(&mach_o(b"calls JSEvaluateScript or dlopen_from\0")),
            (0, 0, 1)
        );
        // Carrying a guest for it to run does not excuse an interpreter.
        fs::write(app.join("app.wasm"), b"\0asm").unwrap();
        assert_eq!(audited(&mach_o(b"wasmi")), (1, 0, 1));
        // What cannot be inspected does not pass.
        assert_eq!(audited(b"not a program"), (1, 0, 0));
        fs::remove_file(app.join("app")).unwrap();
        assert_eq!(audit_ios_binaries(&app).audit.errors.len(), 1);

        let framework = app.join("Frameworks/Sdk.framework");
        fs::create_dir_all(&framework).unwrap();
        fs::write(framework.join("notes.txt"), b"\0_dlopen\0").unwrap();
        assert_eq!(audited(&mach_o(b"")), (0, 0, 1));
        for magic in [
            [0xCF, 0xFA, 0xED, 0xFE],
            [0xCE, 0xFA, 0xED, 0xFE],
            [0xCA, 0xFE, 0xBA, 0xBE],
            [0xCA, 0xFE, 0xBA, 0xBF],
        ] {
            fs::write(framework.join("Sdk"), [&magic[..], b"\0_dlopen\0wasmi"].concat()).unwrap();
            assert_eq!(audited(&mach_o(b"")), (2, 0, 2));
        }
        let _ = fs::remove_dir_all(app.parent().unwrap());
    }
}
