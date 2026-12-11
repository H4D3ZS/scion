//! Release-binary audit for App Store guideline 2.5.2 (no interpreted or downloaded code).
//!
//! A shipped Scion app is ahead-of-time native Rust. The `wasmi` interpreter (behind the `ota` /
//! `hot-reload` features) is refused at compile time in release builds, and this audit is the
//! second line: it scans the iOS release artifacts a project has built for the interpreter and
//! for dynamic code loaders, so a toolchain or dependency change that sneaks one back in fails
//! `scion check --strict` instead of App Review.

use std::fs;
use std::path::{Path, PathBuf};

/// A byte pattern a release binary must not contain, with what it means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForbiddenPattern {
    /// Short name reported in the diagnostic.
    pub name: &'static str,
    /// The bytes searched for.
    pub bytes: &'static [u8],
    /// Why it is forbidden.
    pub reason: &'static str,
}

/// What a release app must not link. Mach-O import names carry a leading underscore, so
/// `_dlopen` matches the undefined-symbol entry and not prose that merely mentions it.
pub const FORBIDDEN: &[ForbiddenPattern] = &[
    ForbiddenPattern {
        name: "wasmi",
        bytes: b"wasmi",
        reason: "the wasmi interpreter (the `ota` / `hot-reload` features) executes downloaded code",
    },
    ForbiddenPattern {
        name: "dlopen",
        bytes: b"_dlopen\0",
        reason: "`dlopen` loads code at run time",
    },
    ForbiddenPattern {
        name: "dlsym",
        bytes: b"_dlsym\0",
        reason: "`dlsym` resolves code at run time",
    },
    ForbiddenPattern {
        name: "NSBundle.load",
        bytes: b"loadAndReturnError:\0",
        reason: "`NSBundle` loads executable bundles at run time",
    },
];

/// 64-bit Mach-O magic as it appears in the file (little-endian `MH_MAGIC_64`).
const MACH_O_64: [u8; 4] = [0xCF, 0xFA, 0xED, 0xFE];

/// Returns the names of the [`FORBIDDEN`] patterns found in `binary`, in table order; empty for
/// a clean artifact.
pub fn audit_release_binary(binary: &Path) -> Result<Vec<&'static ForbiddenPattern>, String> {
    let bytes = fs::read(binary).map_err(|e| format!("cannot read {}: {e}", binary.display()))?;
    Ok(FORBIDDEN
        .iter()
        .filter(|p| bytes.windows(p.bytes.len()).any(|w| w == p.bytes))
        .collect())
}

/// The iOS release executables a project has built: Mach-O files directly under
/// `<target>/aarch64-apple-ios/release/` for the project's `target/` and, when set, the
/// `CARGO_TARGET_DIR` cargo writes to.
pub fn ios_release_binaries(project_root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![project_root.join("target")];
    if let Some(shared) = std::env::var_os("CARGO_TARGET_DIR") {
        dirs.push(PathBuf::from(shared));
    }
    let mut found = Vec::new();
    for dir in dirs {
        let release = dir.join("aarch64-apple-ios").join("release");
        let Ok(entries) = fs::read_dir(&release) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && is_mach_o(&path) && !found.contains(&path) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn is_mach_o(path: &Path) -> bool {
    let mut magic = [0u8; 4];
    fs::File::open(path)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic))
        .is_ok_and(|()| magic == MACH_O_64)
}

/// Returns true when `binary` explicitly opted into the dev-host `wasmi` preview runtime via an
/// adjacent `apps/<binary>/scion.toml` or project-root `scion.toml` containing `dev_host = true`.
/// All other release binaries (including `scion-remote` and every user app) stay under strict
/// App Store Guideline 2.5.2 zero-`wasmi` enforcement.
#[must_use]
pub fn is_explicit_dev_host_binary(project_root: &Path, binary: &Path) -> bool {
    let Some(stem) = binary.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let candidates = [
        project_root.join("apps").join(stem).join("scion.toml"),
        project_root.join("scion.toml"),
    ];
    for cfg in candidates {
        let Ok(text) = fs::read_to_string(&cfg) else {
            continue;
        };
        let has_dev_host = text
            .lines()
            .any(|l| l.trim().replace(' ', "") == "dev_host=true");
        let mentions_bin = text.contains(stem);
        if has_dev_host && mentions_bin {
            return true;
        }
    }
    false
}

/// Audits `binary` under App Store Guideline 2.5.2, allowing `wasmi` only when
/// [`is_explicit_dev_host_binary`] returns `true` (while still forbidding `dlopen`, `dlsym`,
/// and `NSBundle.load`).
pub fn audit_release_binary_for_project(
    project_root: &Path,
    binary: &Path,
) -> Result<Vec<&'static ForbiddenPattern>, String> {
    let found = audit_release_binary(binary)?;
    if is_explicit_dev_host_binary(project_root, binary) {
        Ok(found.into_iter().filter(|p| p.name != "wasmi").collect())
    } else {
        Ok(found)
    }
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
        let mut bytes = MACH_O_64.to_vec();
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

        let binaries = ios_release_binaries(&dir);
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
        let binaries = ios_release_binaries(&dir);
        assert_eq!(binaries.len(), 1);
        assert!(audit_release_binary(&binaries[0]).unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_project_without_release_artifacts_has_nothing_to_audit() {
        let dir = temp_dir("none");
        assert!(ios_release_binaries(&dir).is_empty());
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
        assert!(audit_release_binary_for_project(&dir, &go_bin).unwrap().is_empty());
        // scion-remote stays strictly rejected if wasmi ever appears
        let remote_hits: Vec<&str> = audit_release_binary_for_project(&dir, &remote_bin)
            .unwrap()
            .iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(remote_hits, ["wasmi"]);
        let _ = fs::remove_dir_all(&dir);
    }
}
