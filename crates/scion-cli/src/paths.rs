//! Centralized Scion cache directories (`~/.scion/cache/target`, `~/.scion/sdk/`)
//! and Android/Java SDK path resolution.

use std::path::{Path, PathBuf};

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

/// Resolves a `javac` executable path via `JAVA_HOME`, `PATH`, or common local JDK 17 paths.
pub fn find_javac() -> Option<PathBuf> {
    if let Some(java_home) = std::env::var_os("JAVA_HOME") {
        let candidate = PathBuf::from(java_home).join("bin").join("javac");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("javac");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let local_jdk = PathBuf::from("/Volumes/WD-SSD/Android/jdk17/bin/javac");
    if local_jdk.is_file() {
        return Some(local_jdk);
    }
    None
}
