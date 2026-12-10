//! Crash symbolication artifacts for a release build, in one predictable layout a Sentry / Datadog
//! / Crashlytics upload step can point at:
//!
//! ```text
//! dist/symbols/
//!   manifest.json                      what was built from which git tree, with UUIDs / build ids
//!   ios/<package>.dSYM/                the dSYM of the shipped (stripped) executable, same UUID
//!   android/<abi>/lib<package>.so      the unstripped shared object (the APK carries the stripped
//!                                      one, same ELF build id); no mapping.txt: the runner's dex is
//!                                      precompiled without R8 / ProGuard, so there is nothing to map
//! ```
//!
//! The release profile keeps `strip = "symbols"` for the artifact that ships; the symbols come from
//! the same link, so they match: on iOS `cargo` runs `dsymutil` before stripping
//! (`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`, `CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO=packed`
//! are set on the build), on Android the `.so` is built unstripped and `llvm-strip`ped into the APK.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

/// One symbol artifact written under `dist/symbols/`.
#[derive(Clone, Debug, Serialize)]
pub struct SymbolArtifact {
    /// `dsym` or `so_unstripped`.
    pub kind: &'static str,
    /// Target ABI (`arm64-v8a`) or `aarch64-apple-ios`.
    pub target: String,
    /// Path relative to the project root.
    pub path: String,
    /// Size on disk.
    pub bytes: u64,
    /// Mach-O UUID (`dwarfdump --uuid`) or ELF build id (`llvm-readelf -n`), when the tool exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// `dist/symbols/manifest.json`.
#[derive(Clone, Debug, Default, Serialize)]
pub struct SymbolsManifest {
    /// Package the symbols belong to.
    pub package: String,
    /// `git rev-parse HEAD` of the project when it is a checkout.
    pub git_head: Option<String>,
    /// Whether the tree had uncommitted changes.
    pub git_dirty: Option<bool>,
    /// Artifacts, in write order.
    pub artifacts: Vec<SymbolArtifact>,
    /// What a reader should know (no mapping.txt, missing tools).
    pub notes: Vec<String>,
}

/// Where symbols go, relative to the project root.
pub const SYMBOLS_DIR: &str = "dist/symbols";

/// Cargo profile overrides that make a release link produce debug info for the dSYM while the
/// shipped executable stays stripped by the project's own `[profile.release]`.
pub fn ios_symbol_env() -> [(&'static str, &'static str); 2] {
    [
        ("CARGO_PROFILE_RELEASE_DEBUG", "line-tables-only"),
        ("CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO", "packed"),
    ]
}

/// Cargo profile overrides for an Android release link: full line tables, kept in the `.so`
/// cargo produces (the APK gets an `llvm-strip`ped copy, see [`strip_android_lib`]).
pub fn android_symbol_env() -> [(&'static str, &'static str); 2] {
    [("CARGO_PROFILE_RELEASE_DEBUG", "line-tables-only"), ("CARGO_PROFILE_RELEASE_STRIP", "none")]
}

fn git(project_root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).current_dir(project_root).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn tool_output(tool: &str, args: &[&Path]) -> Option<String> {
    let out = Command::new(tool).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Copies a directory tree.
fn copy_tree(from: &Path, to: &Path) -> Result<u64, String> {
    let mut bytes = 0;
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            bytes += copy_tree(&entry.path(), &target)?;
        } else {
            bytes += fs::copy(entry.path(), &target).map_err(|e| format!("{}: {e}", target.display()))?;
        }
    }
    Ok(bytes)
}

/// Starts (or reopens) the manifest for `package`.
pub fn manifest(project_root: &Path, package: &str) -> SymbolsManifest {
    SymbolsManifest {
        package: package.to_string(),
        git_head: git(project_root, &["rev-parse", "HEAD"]),
        git_dirty: git(project_root, &["status", "--porcelain"]).map(|s| !s.is_empty()),
        ..SymbolsManifest::default()
    }
}

/// Copies the `.dSYM` next to the iOS release `executable` into `dist/symbols/ios/`.
///
/// # Errors
/// When there is no dSYM (the build ran without [`ios_symbol_env`]) or the copy fails.
pub fn export_ios_dsym(project_root: &Path, executable: &Path, manifest: &mut SymbolsManifest) -> Result<PathBuf, String> {
    let dsym = executable.with_file_name(format!(
        "{}.dSYM",
        executable.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    ));
    if !dsym.is_dir() {
        return Err(format!(
            "no dSYM at {}: build with CARGO_PROFILE_RELEASE_DEBUG=line-tables-only CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO=packed (scion build / scion ship set them)",
            dsym.display()
        ));
    }
    let out = project_root.join(SYMBOLS_DIR).join("ios").join(dsym.file_name().unwrap_or_default());
    let _ = fs::remove_dir_all(&out);
    let bytes = copy_tree(&dsym, &out)?;
    let id = tool_output("dwarfdump", &[Path::new("--uuid"), &out])
        .and_then(|text| text.split_whitespace().nth(1).map(str::to_string));
    manifest.artifacts.push(SymbolArtifact {
        kind: "dsym",
        target: "aarch64-apple-ios".to_string(),
        path: relative(project_root, &out),
        bytes,
        id,
    });
    Ok(out)
}

/// Copies the unstripped Android `so` into `dist/symbols/android/<abi>/`.
pub fn export_android_so(project_root: &Path, abi: &str, so: &Path, manifest: &mut SymbolsManifest) -> Result<PathBuf, String> {
    let out = project_root.join(SYMBOLS_DIR).join("android").join(abi).join(so.file_name().unwrap_or_default());
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let bytes = fs::copy(so, &out).map_err(|e| format!("{}: {e}", out.display()))?;
    let id = tool_output("llvm-readelf", &[Path::new("-n"), &out])
        .or_else(|| tool_output("readelf", &[Path::new("-n"), &out]))
        .and_then(|text| text.lines().find_map(|l| l.trim().strip_prefix("Build ID:").map(|v| v.trim().to_string())));
    manifest.artifacts.push(SymbolArtifact {
        kind: "so_unstripped",
        target: abi.to_string(),
        path: relative(project_root, &out),
        bytes,
        id,
    });
    Ok(out)
}

/// Produces the stripped copy of `so` that ships in the APK, next to it as `<name>.stripped.so`,
/// with the NDK's `llvm-strip` (found next to `clang`). Returns the original when the tool is
/// missing and records that in the manifest.
pub fn strip_android_lib(so: &Path, ndk_clang: &Path, manifest: &mut SymbolsManifest) -> PathBuf {
    let strip = ndk_clang.with_file_name("llvm-strip");
    let stripped = so.with_extension("stripped.so");
    let ok = strip.is_file()
        && Command::new(&strip)
            .arg("--strip-unneeded")
            .arg("-o")
            .arg(&stripped)
            .arg(so)
            .status()
            .is_ok_and(|s| s.success());
    if ok {
        stripped
    } else {
        manifest.notes.push(format!("llvm-strip not found at {}; the APK carries the unstripped library", strip.display()));
        so.to_path_buf()
    }
}

/// Writes `dist/symbols/manifest.json`.
pub fn write_manifest(project_root: &Path, manifest: &mut SymbolsManifest) -> Result<PathBuf, String> {
    if !manifest.notes.iter().any(|n| n.contains("mapping.txt")) {
        manifest.notes.push(
            "no mapping.txt: the Android runner's classes.dex is precompiled without R8 / ProGuard, so Java frames are not obfuscated".to_string(),
        );
    }
    let dir = project_root.join(SYMBOLS_DIR);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join("manifest.json");
    let json = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scion_symbols_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn exports_a_dsym_and_an_unstripped_so_into_the_dist_layout() {
        let root = temp("layout");
        let target = root.join("target/aarch64-apple-ios/release");
        fs::create_dir_all(target.join("demo.dSYM/Contents/Resources/DWARF")).unwrap();
        fs::write(target.join("demo"), b"\xcf\xfa\xed\xfestripped").unwrap();
        fs::write(target.join("demo.dSYM/Contents/Resources/DWARF/demo"), b"dwarf").unwrap();
        let so = root.join("target/aarch64-linux-android/release/libdemo.so");
        fs::create_dir_all(so.parent().unwrap()).unwrap();
        fs::write(&so, b"\x7fELFunstripped").unwrap();

        let mut manifest = manifest(&root, "demo");
        export_ios_dsym(&root, &target.join("demo"), &mut manifest).unwrap();
        export_android_so(&root, "arm64-v8a", &so, &mut manifest).unwrap();
        let path = write_manifest(&root, &mut manifest).unwrap();

        assert!(root.join("dist/symbols/ios/demo.dSYM/Contents/Resources/DWARF/demo").is_file());
        assert!(root.join("dist/symbols/android/arm64-v8a/libdemo.so").is_file());
        let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(json["package"], "demo");
        assert_eq!(json["artifacts"][0]["kind"], "dsym");
        assert_eq!(json["artifacts"][0]["path"], "dist/symbols/ios/demo.dSYM");
        assert_eq!(json["artifacts"][1]["kind"], "so_unstripped");
        assert!(json["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("mapping.txt")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_release_built_without_debug_info_is_refused_with_the_fix() {
        let root = temp("nodsym");
        let exe = root.join("target/aarch64-apple-ios/release/demo");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, b"bin").unwrap();
        let mut manifest = manifest(&root, "demo");
        let err = export_ios_dsym(&root, &exe, &mut manifest).unwrap_err();
        assert!(err.contains("CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO=packed"), "{err}");
        let _ = fs::remove_dir_all(&root);
    }
}
