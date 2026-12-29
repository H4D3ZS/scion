//! Centralized Scion cache directories (`~/.scion/cache/target`, `~/.scion/sdk/`)
//! and Android/Java/release tool path resolution.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// Returns the user's home directory (`HOME` or `USERPROFILE`).
pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Returns the root Scion machine cache directory (`~/.scion`).
pub fn scion_home() -> PathBuf {
    home_dir().join(".scion")
}

/// Returns the centralized Cargo artifact directory (`~/.scion/cache/target`) shared
/// across all Scion projects to prevent disk bloat.
pub fn shared_target_dir() -> PathBuf {
    scion_home().join("cache").join("target")
}

/// Returns the cached iOS Simulator shell app directory (`~/.scion/cache/ios-shell.app`).
pub fn cached_ios_shell_app() -> PathBuf {
    scion_home().join("cache").join("ios-shell.app")
}

/// Returns the cached debug Android keystore path (`~/.scion/cache/debug.keystore`).
pub fn cached_android_keystore() -> PathBuf {
    scion_home().join("cache").join("debug.keystore")
}

/// Returns the cached `.scion-pkg` plugin artifact directory (`~/.scion/cache/plugins`).
pub fn cached_plugins_dir() -> PathBuf {
    scion_home().join("cache").join("plugins")
}

/// Searches `PATH` for an executable named `tool`.
pub fn find_tool_in_path(tool: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(tool);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// The selected Xcode's developer directory, when it carries the iOS platform.
///
/// `xcrun` and `xcodebuild` exist in `/usr/bin` on every Mac as shims, so their presence proves
/// nothing; the Command Line Tools answer `xcode-select -p` too but hold no `iPhoneOS.platform`.
/// Only a developer directory with that platform can build for iOS, so that is what counts as found.
pub fn find_xcode_with_ios_platform() -> Option<PathBuf> {
    let out = std::process::Command::new("xcode-select").arg("-p").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let dir = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    dir.join("Platforms").join("iPhoneOS.platform").is_dir().then_some(dir)
}

/// Resolves the Android SDK directory from `ANDROID_HOME`, `ANDROID_SDK_ROOT`, or
/// standard macOS/Linux install paths.
pub fn find_android_sdk() -> Option<PathBuf> {
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(val) = std::env::var_os(var) {
            let p = PathBuf::from(val);
            if p.exists() {
                return Some(p);
            }
        }
    }
    let mac_default = home_dir().join("Library").join("Android").join("sdk");
    if mac_default.exists() {
        return Some(mac_default);
    }
    let linux_default = home_dir().join("Android").join("Sdk");
    if linux_default.exists() {
        return Some(linux_default);
    }
    None
}

/// Resolves the highest versioned subdirectory under `parent` (e.g., `build-tools/` or `ndk/`).
pub fn latest_subdir(parent: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(parent).ok()?;
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.pop()
}

/// Resolves the highest versioned `platforms/android-*/android.jar` inside `sdk`.
pub fn find_android_platform_jar(sdk: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(sdk.join("platforms")).ok()?;
    let mut jars: Vec<(u32, PathBuf)> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter_map(|dir| {
            let jar = dir.join("android.jar");
            if !jar.is_file() {
                return None;
            }
            let api = dir
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix("android-"))
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            Some((api, jar))
        })
        .collect();
    jars.sort_by_key(|(api, _)| *api);
    jars.pop().map(|(_, jar)| jar)
}

/// Resolves a build-tools binary (e.g. `aapt2`, `d8`, `zipalign`, `apksigner`) inside `sdk`.
pub fn find_android_build_tool(sdk: &Path, tool: &str) -> Option<PathBuf> {
    let bt = latest_subdir(&sdk.join("build-tools"))?;
    let path = bt.join(tool);
    path.is_file().then_some(path)
}

/// Resolves `adb` inside the Android SDK or on `PATH`.
pub fn find_adb() -> Option<PathBuf> {
    find_android_sdk()
        .map(|sdk| sdk.join("platform-tools").join("adb"))
        .filter(|adb| adb.is_file())
        .or_else(|| find_tool_in_path("adb"))
}

/// Maps an Android ABI (`arm64-v8a`, `armeabi-v7a`, `x86_64`) to its Rust target triple,
/// Cargo linker environment variable name, and NDK clang wrapper binary name (API 24+).
pub fn android_abi_spec(abi: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match abi.trim() {
        "arm64-v8a" => Some((
            "aarch64-linux-android",
            "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER",
            "aarch64-linux-android24-clang",
        )),
        "armeabi-v7a" => Some((
            "armv7-linux-androideabi",
            "CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER",
            "armv7a-linux-androideabi24-clang",
        )),
        "x86_64" => Some((
            "x86_64-linux-android",
            "CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER",
            "x86_64-linux-android24-clang",
        )),
        _ => None,
    }
}

/// Resolves the Android NDK LLVM clang linker for `abi` inside `sdk`.
pub fn find_android_ndk_linker(sdk: &Path, abi: &str) -> Option<PathBuf> {
    let (_, _, clang_name) = android_abi_spec(abi)?;
    let ndk = latest_subdir(&sdk.join("ndk"))?;
    let prebuilt = ndk.join("toolchains").join("llvm").join("prebuilt");
    let host_candidates: &[&str] = if cfg!(target_os = "macos") {
        &["darwin-x86_64", "darwin-arm64"]
    } else if cfg!(target_os = "windows") {
        &["windows-x86_64"]
    } else {
        &["linux-x86_64", "linux-aarch64"]
    };
    for host_tag in host_candidates {
        let candidate = prebuilt.join(host_tag).join("bin").join(clang_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Environment variables pointing C build scripts (such as `ring`'s) at the NDK toolchain that
/// contains `linker`. Cargo's own linker setting is invisible to them.
pub fn android_cc_env(triple: &str, linker: &Path) -> [(String, PathBuf); 2] {
    let target = triple.replace('-', "_");
    [
        (format!("CC_{target}"), linker.to_path_buf()),
        (format!("AR_{target}"), linker.with_file_name("llvm-ar")),
    ]
}

/// Resolves a JDK executable (`javac`, `java`, `keytool`, `jarsigner`) via `JAVA_HOME`, `PATH`, or
/// the usual install directories. A JDK that does not start is passed over; when none does, the
/// first one is returned, so that the caller shows how it fails.
pub fn find_jdk_tool(tool: &str) -> Option<PathBuf> {
    let candidates = jdk_tools(tool);
    first_that_starts(&candidates).or_else(|| candidates.into_iter().next())
}

/// Every installed copy of a JDK executable, the preferred one first.
pub fn jdk_tools(tool: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::env::var_os("JAVA_HOME")
        .map(|home| PathBuf::from(home).join("bin").join(tool))
        .into_iter()
        .chain(find_tool_in_path(tool))
        .chain(installed_jdks().into_iter().map(|home| home.join("bin").join(tool)))
        .collect();
    found.retain(|path| path.is_file());
    let mut seen = std::collections::HashSet::new();
    found.retain(|path| seen.insert(path.clone()));
    found
}

fn installed_jdks() -> Vec<PathBuf> {
    let mut homes = Vec::new();
    for (parent, home) in [
        (home_dir().join("Library/Java/JavaVirtualMachines"), "Contents/Home"),
        (PathBuf::from("/Library/Java/JavaVirtualMachines"), "Contents/Home"),
        (PathBuf::from("/usr/lib/jvm"), ""),
    ] {
        let Ok(entries) = std::fs::read_dir(parent) else { continue };
        let mut jdks: Vec<_> = entries.flatten().map(|entry| entry.path().join(home)).collect();
        jdks.sort();
        homes.extend(jdks);
    }
    homes.push(PathBuf::from("/Volumes/WD-SSD/Android/jdk17"));
    homes
}

fn first_that_starts(tools: &[PathBuf]) -> Option<PathBuf> {
    tools.iter().find(|tool| jdk_starts(tool)).cloned()
}

/// Whether the `java` next to `tool` runs. Some builds crash before any Java code does, and every
/// tool of that JDK with them. Asked once per JDK.
pub fn jdk_starts(tool: &Path) -> bool {
    static ANSWERS: Mutex<Option<HashMap<PathBuf, bool>>> = Mutex::new(None);

    let java = tool.with_file_name(if cfg!(windows) { "java.exe" } else { "java" });
    if !java.is_file() {
        return true;
    }
    let mut answers = ANSWERS.lock().unwrap_or_else(PoisonError::into_inner);
    *answers.get_or_insert_default().entry(java).or_insert_with_key(|java| {
        // A crash report holds the environment, and would land in the current directory.
        let mut version = Command::new(java);
        version.args(["-XX:ErrorFile=/dev/null", "-version"]);
        // One that hangs does not start either.
        crate::build_lock::output_within(&mut version, Duration::from_secs(30)).is_ok_and(|answer| answer.status.success())
    })
}

/// Resolves a `javac` executable path via `JAVA_HOME`, `PATH`, or common local JDK 17 paths.
pub fn find_javac() -> Option<PathBuf> {
    find_jdk_tool("javac")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::ship::TempDirGuard;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_jdk_that_crashes_is_passed_over() {
        let dir = TempDirGuard::new("jdk").unwrap();
        let jdk = |name: &str, java: Option<&str>| {
            let bin = dir.path().join(name).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            for (tool, script) in [("java", java), ("javac", Some("exit 0"))] {
                let Some(script) = script else { continue };
                let path = bin.join(tool);
                std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            bin.join("javac")
        };
        let crashes = jdk("crashes", Some("kill -BUS $$"));
        let works = jdk("works", Some("exit 0"));
        let unknown = jdk("unknown", None);

        assert_eq!(first_that_starts(&[crashes.clone(), works.clone()]), Some(works));
        assert_eq!(first_that_starts(std::slice::from_ref(&crashes)), None);
        // Nothing to ask: leave it to the caller to find out.
        assert_eq!(first_that_starts(&[unknown.clone(), crashes]), Some(unknown));
    }
}
