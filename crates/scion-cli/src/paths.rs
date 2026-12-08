//! Centralized Scion cache directories (`~/.scion/cache/target`, `~/.scion/sdk/`)
//! and Android/Java/release tool path resolution.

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

/// Resolves a JDK executable (`javac`, `java`, `keytool`, `jarsigner`) via `JAVA_HOME`,
/// `PATH`, or common local JDK 17 installs.
pub fn find_jdk_tool(tool: &str) -> Option<PathBuf> {
    if let Some(java_home) = std::env::var_os("JAVA_HOME") {
        let candidate = PathBuf::from(java_home).join("bin").join(tool);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Some(found) = find_tool_in_path(tool) {
        return Some(found);
    }
    let local_jdk = PathBuf::from("/Volumes/WD-SSD/Android/jdk17/bin").join(tool);
    if local_jdk.is_file() {
        return Some(local_jdk);
    }
    None
}

/// Resolves a `javac` executable path via `JAVA_HOME`, `PATH`, or common local JDK 17 paths.
pub fn find_javac() -> Option<PathBuf> {
    find_jdk_tool("javac")
}

/// Resolves `bundletool` (`BUNDLETOOL_JAR`, `bundletool` on `PATH`, or `~/.scion/tools/bundletool.jar`).
pub fn find_bundletool() -> Option<PathBuf> {
    if let Some(jar) = std::env::var_os("BUNDLETOOL_JAR") {
        let p = PathBuf::from(jar);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(bin) = find_tool_in_path("bundletool") {
        return Some(bin);
    }
    let local_jar = scion_home().join("tools").join("bundletool.jar");
    if local_jar.is_file() {
        return Some(local_jar);
    }
    None
}
