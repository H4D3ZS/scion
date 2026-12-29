//! "Phonycode" — Xcode-free `aarch64-apple-ios` SDK registration, host cross-toolchain detection,
//! linker/`xcrun` shim synthesis, and signing-policy guardrails.
//!
//! Linking against Apple's SDK is for an Apple computer. The command line refuses it on any other before
//! it gets here, and nothing here turns it on by itself.
//!
//! Strictly treats `iPhoneOS.sdk` as a user-supplied external artifact (like `ANDROID_HOME`):
//! never downloads, extracts, or copies Apple SDKs into any repository.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use plist::Value as PlistValue;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;

use crate::DeployError;
use crate::target::{IosTarget, TargetPolicy};

/// Environment variable that forces Phonycode linker/`xcrun` shims even on macOS.
pub const PHONYCODE_ENV: &str = "SCION_IOS_PHONYCODE";
/// Optional override for Scion's local SDK registry path (default `~/.scion/sdks.toml`).
pub const SDKS_CONFIG_ENV: &str = "SCION_SDKS_CONFIG";
/// Default iOS deployment target, matching the one floor the project states in `store_audit.rs`.
///
/// It was 16.0 to avoid `___chkstk_darwin` mismatches on Rust 1.83+. That threshold was measured
/// rather than assumed: linking a Rust binary against a C object built for SDK 26.2, with both
/// Apple `ld` and `rust-lld`, fails with that undefined symbol at 10.0 and 12.0 and links from
/// **13.0** upward. So 15.0 is clear of it, and 16.0 was two versions stricter than it needed to be.
pub const DEFAULT_DEPLOYMENT_TARGET: &str = "15.0";
/// Environment variable overriding the minimum iOS deployment target (e.g. `17.0`, `18.0`).
pub const DEPLOYMENT_TARGET_ENV: &str = "IPHONEOS_DEPLOYMENT_TARGET";

/// Validated metadata for an external user-supplied `iPhoneOS*.sdk` directory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedIosSdk {
    /// Absolute path to the external `iPhoneOS*.sdk` directory.
    pub path: PathBuf,
    /// SDK version extracted from `SDKSettings.json` or `SDKSettings.plist` (e.g. `"18.2"`).
    pub version: String,
    /// Canonical SDK name (e.g. `"iphoneos18.2"`).
    pub canonical_name: String,
    /// Default deployment target (e.g. `"15.0"`).
    pub deployment_target: String,
    /// Source of this SDK (`"imported"` from `~/.scion/sdks.toml`, or `"xcode"` on macOS).
    pub source: String,
}

/// Host cross-compilation readiness report returned by `scion sdk ios-status` and
/// `scion phonycode doctor`.
#[derive(Clone, Debug, Serialize)]
pub struct PhonycodeToolchainStatus {
    /// Active `iPhoneOS.sdk` metadata, if an imported or macOS Xcode SDK was found.
    pub sdk: Option<ImportedIosSdk>,
    /// Path to Scion's local SDK registry file (`~/.scion/sdks.toml`).
    pub config_path: String,
    /// Host `clang` binary path, if detected.
    pub clang: Option<String>,
    /// Host `lld` (`rust-lld` or `ld64.lld`) binary path, if detected.
    pub lld: Option<String>,
    /// Whether `aarch64-apple-ios` is installed in `rustup`.
    pub rust_ios_target_installed: bool,
    /// Whether all cross-compilation prerequisites are satisfied.
    pub ready: bool,
    /// Actionable fix hints for any missing prerequisite.
    pub diagnostics: Vec<String>,
}

/// Generated host-native `xcrun` and linker shims inside Scion's cache directory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PhonycodeShims {
    /// Directory containing the generated shims (prepended to `PATH`).
    pub shim_dir: PathBuf,
    /// Path to the generated `xcrun` (or `xcrun.cmd`) shim.
    pub xcrun_path: PathBuf,
    /// Path to the generated `scion-ios-ld` (or `scion-ios-ld.cmd`) linker wrapper.
    pub linker_path: PathBuf,
}

/// Returns the default path to Scion's local SDK registry (`~/.scion/sdks.toml`), honoring
/// [`SDKS_CONFIG_ENV`] when set.
#[must_use]
pub fn default_sdks_config_path() -> PathBuf {
    if let Some(custom) = std::env::var_os(SDKS_CONFIG_ENV)
        && !custom.is_empty()
    {
        return PathBuf::from(custom);
    }
    home_dir().join(".scion").join("sdks.toml")
}

/// Returns the default cache directory where Phonycode shims are written
/// (`~/.scion/cache/phonycode`).
#[must_use]
pub fn default_phonycode_cache_dir() -> PathBuf {
    home_dir().join(".scion").join("cache").join("phonycode")
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(std::env::temp_dir, PathBuf::from)
}

/// Returns `true` when Phonycode mode was asked for: with `force_flag`, or `SCION_IOS_PHONYCODE=1`.
/// Never because of the host: off a Mac it means to link with Apple's SDK where that may not be used.
#[must_use]
pub fn should_use_phonycode(force_flag: bool) -> bool {
    asked_for_phonycode(force_flag, std::env::var(PHONYCODE_ENV).ok().as_deref())
}

/// The whole of the decision. It is not given the host.
fn asked_for_phonycode(force_flag: bool, env: Option<&str>) -> bool {
    force_flag || env.is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
}

/// Validates a user-supplied `iPhoneOS*.sdk` directory without copying any files.
///
/// Checks:
/// 1. `SDKSettings.json` or `SDKSettings.plist`
/// 2. `usr/lib/libSystem.tbd` (or `usr/lib/libSystem.B.tbd`)
/// 3. `usr/include/`
/// 4. `System/Library/Frameworks/UIKit.framework/`
pub fn validate_ios_sdk(sdk_dir: &Path) -> Result<ImportedIosSdk, DeployError> {
    if !sdk_dir.is_dir() {
        return Err(DeployError::Io(format!(
            "iPhoneOS SDK directory does not exist: {}",
            sdk_dir.display()
        )));
    }
    let canonical = fs::canonicalize(sdk_dir).unwrap_or_else(|_| sdk_dir.to_path_buf());

    let mut missing = Vec::new();
    let has_libsystem = canonical.join("usr/lib/libSystem.tbd").is_file()
        || canonical.join("usr/lib/libSystem.B.tbd").is_file();
    if !has_libsystem {
        missing.push("usr/lib/libSystem.tbd");
    }
    if !canonical.join("usr/include").is_dir() {
        missing.push("usr/include/");
    }
    if !canonical
        .join("System/Library/Frameworks/UIKit.framework")
        .is_dir()
    {
        missing.push("System/Library/Frameworks/UIKit.framework/");
    }

    let (version, canonical_name, deployment_target) = parse_sdk_settings(&canonical)?;
    if !missing.is_empty() {
        return Err(DeployError::Io(format!(
            "incomplete iPhoneOS SDK at {} — missing required entries: {}",
            canonical.display(),
            missing.join(", ")
        )));
    }

    Ok(ImportedIosSdk {
        path: canonical,
        version,
        canonical_name,
        deployment_target,
        source: "imported".to_string(),
    })
}

fn parse_sdk_settings(sdk_dir: &Path) -> Result<(String, String, String), DeployError> {
    let json_path = sdk_dir.join("SDKSettings.json");
    if json_path.is_file() {
        let raw = fs::read_to_string(&json_path).map_err(|e| {
            DeployError::Io(format!("failed to read {}: {e}", json_path.display()))
        })?;
        let val: JsonValue = serde_json::from_str(&raw).map_err(|e| {
            DeployError::Io(format!("invalid JSON in {}: {e}", json_path.display()))
        })?;
        let version = val
            .get("Version")
            .and_then(JsonValue::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                DeployError::Io(format!(
                    "{} is missing string field 'Version'",
                    json_path.display()
                ))
            })?
            .to_string();
        let canonical_name = val
            .get("CanonicalName")
            .and_then(JsonValue::as_str)
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("iphoneos{version}"), ToString::to_string);
        let deployment_target = resolve_deployment_target(&version, None);
        return Ok((version, canonical_name, deployment_target));
    }

    let plist_path = sdk_dir.join("SDKSettings.plist");
    if plist_path.is_file() {
        let val = PlistValue::from_file(&plist_path).map_err(|e| {
            DeployError::Io(format!("failed to parse {}: {e}", plist_path.display()))
        })?;
        let dict = val.as_dictionary().ok_or_else(|| {
            DeployError::Io(format!("{} root is not a dictionary", plist_path.display()))
        })?;
        let version = dict
            .get("Version")
            .and_then(PlistValue::as_string)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                DeployError::Io(format!(
                    "{} is missing string field 'Version'",
                    plist_path.display()
                ))
            })?
            .to_string();
        let canonical_name = dict
            .get("CanonicalName")
            .and_then(PlistValue::as_string)
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("iphoneos{version}"), ToString::to_string);
        let deployment_target = resolve_deployment_target(&version, None);
        return Ok((version, canonical_name, deployment_target));
    }

    Err(DeployError::Io(format!(
        "{} is missing both SDKSettings.json and SDKSettings.plist",
        sdk_dir.display()
    )))
}

/// Resolves the effective minimum iOS deployment target (`IPHONEOS_DEPLOYMENT_TARGET` and
/// `-target arm64-apple-ios<ver>`):
/// 1. Explicit `--min-ios <ver>` override, if provided and non-empty.
/// 2. `IPHONEOS_DEPLOYMENT_TARGET` environment variable, if set and non-empty.
/// 3. Default `"15.0"`, capped at `sdk_version` only when the SDK itself is older than `15.0`.
#[must_use]
pub fn resolve_deployment_target(sdk_version: &str, explicit_min_ios: Option<&str>) -> String {
    let env_override = std::env::var(DEPLOYMENT_TARGET_ENV).ok();
    resolve_deployment_target_with_env(sdk_version, explicit_min_ios, env_override.as_deref())
}

fn resolve_deployment_target_with_env(
    sdk_version: &str,
    explicit_min_ios: Option<&str>,
    env_override: Option<&str>,
) -> String {
    if let Some(v) = explicit_min_ios.map(str::trim).filter(|s| !s.is_empty()) {
        return v.to_string();
    }
    if let Some(v) = env_override.map(str::trim).filter(|s| !s.is_empty()) {
        return v.to_string();
    }
    let sdk_major = sdk_version
        .trim()
        .split('.')
        .next()
        .and_then(|s| s.parse::<u32>().ok());
    match sdk_major {
        Some(major) if major < 16 => sdk_version.trim().to_string(),
        _ => DEFAULT_DEPLOYMENT_TARGET.to_string(),
    }
}

/// Validates `sdk_dir` and registers its external path in `config_path` (`~/.scion/sdks.toml`).
/// Never copies SDK files into any project directory.
pub fn import_ios_sdk(
    sdk_dir: &Path,
    config_path: &Path,
) -> Result<ImportedIosSdk, DeployError> {
    let sdk = validate_ios_sdk(sdk_dir)?;
    if let Some(parent) = config_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| {
            DeployError::Io(format!("failed to create {}: {e}", parent.display()))
        })?;
    }
    let toml = render_sdks_toml(&sdk);
    fs::write(config_path, toml).map_err(|e| {
        DeployError::Io(format!("failed to write {}: {e}", config_path.display()))
    })?;
    Ok(sdk)
}

fn render_sdks_toml(sdk: &ImportedIosSdk) -> String {
    let escaped_path = sdk.path.display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "# Project Scion local external SDK registry — managed by `scion sdk import-ios`\n\
         # Apple SDK files stay outside your repo; only the external path is stored here.\n\n\
         [ios]\n\
         sdk_path = \"{escaped_path}\"\n\
         version = \"{}\"\n\
         canonical_name = \"{}\"\n\
         deployment_target = \"{}\"\n",
        sdk.version, sdk.canonical_name, sdk.deployment_target
    )
}

/// Reads the imported iOS SDK path from `config_path` (`~/.scion/sdks.toml`) and re-validates it
/// on disk.
pub fn load_imported_ios_sdk(config_path: &Path) -> Result<Option<ImportedIosSdk>, DeployError> {
    if !config_path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(config_path).map_err(|e| {
        DeployError::Io(format!("failed to read {}: {e}", config_path.display()))
    })?;
    let mut in_ios = false;
    let mut sdk_path: Option<String> = None;
    for line in raw.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_ios = trimmed == "[ios]";
            continue;
        }
        if !in_ios {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim() == "sdk_path"
        {
            let unquoted = v
                .trim()
                .trim_matches('"')
                .replace("\\\"", "\"")
                .replace("\\\\", "\\");
            if !unquoted.is_empty() {
                sdk_path = Some(unquoted);
            }
        }
    }
    let Some(path_str) = sdk_path else {
        return Ok(None);
    };
    let sdk = validate_ios_sdk(Path::new(&path_str))?;
    Ok(Some(sdk))
}

/// Resolves the active iOS SDK: prefers an explicitly imported SDK in `config_path`, then on
/// macOS falls back to `xcrun --sdk iphoneos --show-sdk-path`.
#[must_use]
pub fn resolve_active_ios_sdk(config_path: &Path) -> Option<ImportedIosSdk> {
    if let Ok(Some(imported)) = load_imported_ios_sdk(config_path) {
        return Some(imported);
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = Command::new("xcrun")
            .args(["--sdk", "iphoneos", "--show-sdk-path"])
            .output()
            && out.status.success()
        {
            let path_s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !path_s.is_empty()
                && let Ok(mut sdk) = validate_ios_sdk(Path::new(&path_s))
            {
                sdk.source = "xcode".to_string();
                return Some(sdk);
            }
        }
    }
    None
}

/// Inspects the host machine for all Phonycode cross-compilation prerequisites.
#[must_use]
pub fn detect_phonycode_toolchain(config_path: &Path) -> PhonycodeToolchainStatus {
    let mut diagnostics = Vec::new();

    let sdk = match load_imported_ios_sdk(config_path) {
        Ok(Some(s)) => Some(s),
        Ok(None) => resolve_active_ios_sdk(config_path),
        Err(err) => {
            diagnostics.push(format!(
                "imported iOS SDK in {} is invalid: {err} — re-run `scion sdk import-ios <path-to-iPhoneOS.sdk>`",
                config_path.display()
            ));
            None
        }
    };
    if sdk.is_none() {
        diagnostics.push(
            "no iPhoneOS.sdk configured — run `scion sdk import-ios <path-to-iPhoneOS.sdk>` \
             (Apple SDKs are user-supplied and never bundled)"
                .to_string(),
        );
    }

    let clang = find_executable(&["clang", "clang-19", "clang-18", "clang-17"]);
    if clang.is_none() {
        diagnostics.push(
            "host `clang` not found on PATH — install the command line tools (`xcode-select --install`)"
                .to_string(),
        );
    }

    let lld = find_lld();
    if lld.is_none() {
        diagnostics.push(
            "neither `rust-lld` nor `ld64.lld` / `lld` found — install LLVM's `lld` (e.g. `brew install lld`)"
                .to_string(),
        );
    }

    let rust_ios_target_installed = has_rustup_target("aarch64-apple-ios");
    if !rust_ios_target_installed {
        diagnostics.push(
            "Rust target `aarch64-apple-ios` is not installed — run `rustup target add aarch64-apple-ios`"
                .to_string(),
        );
    }

    let ready = sdk.is_some() && clang.is_some() && lld.is_some() && rust_ios_target_installed;

    PhonycodeToolchainStatus {
        sdk,
        config_path: config_path.display().to_string(),
        clang,
        lld,
        rust_ios_target_installed,
        ready,
        diagnostics,
    }
}

fn find_executable(names: &[&str]) -> Option<String> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate.display().to_string());
            }
            #[cfg(windows)]
            {
                let exe = dir.join(format!("{name}.exe"));
                if exe.is_file() {
                    return Some(exe.display().to_string());
                }
            }
        }
    }
    None
}

fn find_lld() -> Option<String> {
    if let Some(found) = find_executable(&["ld64.lld", "lld", "rust-lld"]) {
        return Some(found);
    }
    // Check rustup's bundled `rust-lld` inside `rustc --print sysroot`.
    if let Ok(out) = Command::new("rustc").args(["--print", "sysroot"]).output()
        && out.status.success()
    {
        let sysroot = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        let rustlib = sysroot.join("lib").join("rustlib");
        if let Ok(entries) = fs::read_dir(&rustlib) {
            for entry in entries.flatten() {
                let bin_dir = entry.path().join("bin");
                for name in ["rust-lld", "rust-lld.exe"] {
                    let candidate = bin_dir.join(name);
                    if candidate.is_file() {
                        return Some(candidate.display().to_string());
                    }
                }
            }
        }
    }
    None
}

fn has_rustup_target(target: &str) -> bool {
    Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .any(|line| line.trim() == target)
        })
}

/// Generates host-native `xcrun` and `scion-ios-ld` linker shims inside `cache_dir`.
pub fn materialize_shims(
    sdk: &ImportedIosSdk,
    clang_path: &str,
    lld_path: &str,
    cache_dir: &Path,
) -> Result<PhonycodeShims, DeployError> {
    fs::create_dir_all(cache_dir).map_err(|e| {
        DeployError::Io(format!("failed to create {}: {e}", cache_dir.display()))
    })?;

    let sdk_str = sdk.path.display().to_string();
    let deployment = if sdk.deployment_target.is_empty() {
        DEFAULT_DEPLOYMENT_TARGET
    } else {
        sdk.deployment_target.as_str()
    };

    #[cfg(unix)]
    let (xcrun_path, linker_path) = {
        use std::os::unix::fs::PermissionsExt;

        let xcrun_path = cache_dir.join("xcrun");
        let xcrun_script = format!(
            "#!/bin/sh\n\
             # Generated by Project Scion Phonycode — Xcode-free iOS SDK shim.\n\
             for arg in \"$@\"; do\n\
               case \"$arg\" in\n\
                 --show-sdk-path) printf '%s\\n' '{sdk}'; exit 0 ;;\n\
                 --show-sdk-version) printf '%s\\n' '{ver}'; exit 0 ;;\n\
                 --show-sdk-platform-version) printf '%s\\n' '{ver}'; exit 0 ;;\n\
                 clang) printf '%s\\n' '{clang}'; exit 0 ;;\n\
                 ld) printf '%s\\n' '{lld}'; exit 0 ;;\n\
               esac\n\
             done\n\
             printf '%s\\n' '{sdk}'\n",
            sdk = shell_single_quote_escape(&sdk_str),
            ver = shell_single_quote_escape(&sdk.version),
            clang = shell_single_quote_escape(clang_path),
            lld = shell_single_quote_escape(lld_path),
        );
        fs::write(&xcrun_path, xcrun_script).map_err(|e| {
            DeployError::Io(format!("failed to write {}: {e}", xcrun_path.display()))
        })?;
        fs::set_permissions(&xcrun_path, fs::Permissions::from_mode(0o755)).map_err(|e| {
            DeployError::Io(format!("failed to chmod {}: {e}", xcrun_path.display()))
        })?;

        let linker_path = cache_dir.join("scion-ios-ld");
        let linker_script = format!(
            "#!/bin/sh\n\
             # Generated by Project Scion Phonycode — clang + lld driver for aarch64-apple-ios.\n\
             exec '{clang}' -fuse-ld='{lld}' -target 'arm64-apple-ios{dep}' -isysroot '{sdk}' \"$@\"\n",
            clang = shell_single_quote_escape(clang_path),
            lld = shell_single_quote_escape(lld_path),
            dep = shell_single_quote_escape(deployment),
            sdk = shell_single_quote_escape(&sdk_str),
        );
        fs::write(&linker_path, linker_script).map_err(|e| {
            DeployError::Io(format!("failed to write {}: {e}", linker_path.display()))
        })?;
        fs::set_permissions(&linker_path, fs::Permissions::from_mode(0o755)).map_err(|e| {
            DeployError::Io(format!("failed to chmod {}: {e}", linker_path.display()))
        })?;

        (xcrun_path, linker_path)
    };

    #[cfg(windows)]
    let (xcrun_path, linker_path) = {
        let xcrun_path = cache_dir.join("xcrun.cmd");
        let xcrun_script = format!(
            "@echo off\r\n\
             rem Generated by Project Scion Phonycode — Xcode-free iOS SDK shim.\r\n\
             for %%A in (%*) do (\r\n\
               if \"%%~A\"==\"--show-sdk-path\" (echo {sdk_str}& exit /b 0)\r\n\
               if \"%%~A\"==\"--show-sdk-version\" (echo {ver}& exit /b 0)\r\n\
               if \"%%~A\"==\"--show-sdk-platform-version\" (echo {ver}& exit /b 0)\r\n\
               if \"%%~A\"==\"clang\" (echo {clang_path}& exit /b 0)\r\n\
               if \"%%~A\"==\"ld\" (echo {lld_path}& exit /b 0)\r\n\
             )\r\n\
             echo {sdk_str}\r\n",
            ver = sdk.version
        );
        fs::write(&xcrun_path, xcrun_script).map_err(|e| {
            DeployError::Io(format!("failed to write {}: {e}", xcrun_path.display()))
        })?;

        let linker_path = cache_dir.join("scion-ios-ld.cmd");
        let linker_script = format!(
            "@echo off\r\n\
             \"{clang_path}\" -fuse-ld=\"{lld_path}\" -target arm64-apple-ios{deployment} -isysroot \"{sdk_str}\" %*\r\n"
        );
        fs::write(&linker_path, linker_script).map_err(|e| {
            DeployError::Io(format!("failed to write {}: {e}", linker_path.display()))
        })?;
        (xcrun_path, linker_path)
    };

    Ok(PhonycodeShims {
        shim_dir: cache_dir.to_path_buf(),
        xcrun_path,
        linker_path,
    })
}

#[cfg(unix)]
fn shell_single_quote_escape(s: &str) -> String {
    s.replace('\'', "'\\''")
}

/// Synthesizes the Cargo cross-compilation environment variables for Phonycode mode.
#[must_use]
pub fn phonycode_build_env(
    sdk: &ImportedIosSdk,
    shims: &PhonycodeShims,
    clang_path: &str,
    existing_path: Option<&str>,
) -> BTreeMap<String, String> {
    let deployment = if sdk.deployment_target.is_empty() {
        DEFAULT_DEPLOYMENT_TARGET
    } else {
        sdk.deployment_target.as_str()
    };
    let sdk_str = sdk.path.display().to_string();
    let sep = if cfg!(windows) { ";" } else { ":" };
    let new_path = match existing_path.filter(|p| !p.is_empty()) {
        Some(prev) => format!("{}{sep}{prev}", shims.shim_dir.display()),
        None => shims.shim_dir.display().to_string(),
    };

    let mut env = BTreeMap::new();
    env.insert("SDKROOT".to_string(), sdk_str.clone());
    env.insert(
        "IPHONEOS_DEPLOYMENT_TARGET".to_string(),
        deployment.to_string(),
    );
    env.insert(
        "CARGO_TARGET_AARCH64_APPLE_IOS_LINKER".to_string(),
        shims.linker_path.display().to_string(),
    );
    env.insert("CC_aarch64_apple_ios".to_string(), clang_path.to_string());
    env.insert(
        "CFLAGS_aarch64_apple_ios".to_string(),
        format!("-target arm64-apple-ios{deployment} -isysroot {sdk_str}"),
    );
    env.insert("PATH".to_string(), new_path);
    env
}

/// Signing mode selected after applying Scion's release and target guardrails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigningPolicy {
    /// Official Apple Developer `.p12` + `.mobileprovision` signing (required for all `--release`
    /// builds and all physical iPhone targets).
    DeveloperP12,
    /// Ad-hoc signing via `apple-codesign` (strictly for dev builds on a Simulator).
    AdHocDevOnly,
}

/// Enforces Scion's signing compliance guardrail:
/// - `--release` ALWAYS requires a valid `.p12` + `.mobileprovision` (never permits ad-hoc signing).
/// - Physical USB/Wi-Fi devices ALWAYS require `.p12` + `.mobileprovision`.
/// - Non-release Simulator targets may use ad-hoc signing when `.p12` is omitted.
/// - Nothing is signed for a virtual iPhone: the class is blocked ([`TargetPolicy`]).
pub fn validate_signing_policy(
    target: Option<&IosTarget>,
    release: bool,
    has_p12: bool,
    has_profile: bool,
) -> Result<SigningPolicy, DeployError> {
    if let Some(target) = target {
        TargetPolicy::CURRENT.require(target.kind)?;
    }
    if release {
        if !has_p12 || !has_profile {
            return Err(DeployError::Signing(
                "--release builds require official Apple Developer signing (--p12 and --profile) \
                 and enforce App Store Guideline 2.5.2. Ad-hoc signing is strictly restricted to \
                 non-release dev builds."
                    .into(),
            ));
        }
        return Ok(SigningPolicy::DeveloperP12);
    }

    if has_p12 || has_profile {
        if has_p12 != has_profile {
            return Err(DeployError::Signing(
                "both --p12 and --profile must be provided together".into(),
            ));
        }
        return Ok(SigningPolicy::DeveloperP12);
    }

    if let Some(t) = target
        && t.capabilities.needs_p12_signing
    {
        return Err(DeployError::Signing(format!(
            "target '{}' ({}) is a physical iOS device and requires --p12 and --profile \
             (ad-hoc signing is only permitted for Simulator dev builds)",
            t.name,
            t.kind.short_label()
        )));
    }

    Ok(SigningPolicy::AdHocDevOnly)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::{IosTargetCapabilities, IosTargetKind};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "scion_phonycode_{label}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn create_mock_sdk(root: &Path, include_libsystem: bool) -> PathBuf {
        let sdk = root.join("iPhoneOS18.2.sdk");
        fs::create_dir_all(sdk.join("usr/lib")).unwrap();
        fs::create_dir_all(sdk.join("usr/include")).unwrap();
        fs::create_dir_all(sdk.join("System/Library/Frameworks/UIKit.framework")).unwrap();
        fs::write(
            sdk.join("SDKSettings.json"),
            r#"{"Version":"18.2","CanonicalName":"iphoneos18.2","DefaultDeploymentTarget":"15.0"}"#,
        )
        .unwrap();
        if include_libsystem {
            fs::write(sdk.join("usr/lib/libSystem.tbd"), b"--- !tapi-tbd\n").unwrap();
        }
        sdk
    }

    #[test]
    fn imports_valid_mock_sdk_materializes_shims_and_synthesizes_env() {
        let dir = temp_dir("valid_sdk");
        let sdk_dir = create_mock_sdk(&dir, true);
        let cfg = dir.join("sdks.toml");

        let imported = import_ios_sdk(&sdk_dir, &cfg).expect("import mock SDK");
        assert_eq!(imported.version, "18.2");
        assert_eq!(imported.canonical_name, "iphoneos18.2");
        // A lower deployment target is raised to the project's floor, which is clear of the
        // ___chkstk_darwin threshold (measured at 13.0, see DEFAULT_DEPLOYMENT_TARGET).
        assert_eq!(imported.deployment_target, "15.0");

        let reloaded = load_imported_ios_sdk(&cfg)
            .expect("load config")
            .expect("sdk present");
        assert_eq!(reloaded.version, "18.2");
        assert_eq!(reloaded.path, imported.path);

        let shims = materialize_shims(
            &reloaded,
            "/usr/bin/clang",
            "/usr/bin/ld64.lld",
            &dir.join("shims"),
        )
        .expect("materialize shims");
        assert!(shims.xcrun_path.is_file());
        assert!(shims.linker_path.is_file());

        #[cfg(unix)]
        {
            let out_path = Command::new(&shims.xcrun_path)
                .args(["--sdk", "iphoneos", "--show-sdk-path"])
                .output()
                .expect("run xcrun shim");
            assert!(out_path.status.success());
            assert_eq!(
                String::from_utf8_lossy(&out_path.stdout).trim(),
                reloaded.path.display().to_string()
            );

            let out_ver = Command::new(&shims.xcrun_path)
                .args(["--sdk", "iphoneos", "--show-sdk-version"])
                .output()
                .expect("run xcrun shim version");
            assert_eq!(String::from_utf8_lossy(&out_ver.stdout).trim(), "18.2");
        }

        let env = phonycode_build_env(&reloaded, &shims, "/usr/bin/clang", Some("/usr/bin"));
        assert_eq!(env["SDKROOT"], reloaded.path.display().to_string());
        assert_eq!(env["IPHONEOS_DEPLOYMENT_TARGET"], "15.0");
        assert_eq!(
            env["CARGO_TARGET_AARCH64_APPLE_IOS_LINKER"],
            shims.linker_path.display().to_string()
        );
        assert_eq!(env["CC_aarch64_apple_ios"], "/usr/bin/clang");
        assert!(env["CFLAGS_aarch64_apple_ios"].contains("-target arm64-apple-ios15.0"));
        assert!(env["CFLAGS_aarch64_apple_ios"].contains("-isysroot"));
        assert!(env["PATH"].starts_with(&shims.shim_dir.display().to_string()));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_sdk_missing_libsystem_stub() {
        let dir = temp_dir("missing_stub");
        let sdk_dir = create_mock_sdk(&dir, false);
        let err = validate_ios_sdk(&sdk_dir).expect_err("must reject incomplete SDK");
        assert!(err.to_string().contains("libSystem.tbd"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn linking_with_the_sdk_is_asked_for_and_never_follows_from_the_host() {
        // Off a Mac it was `true` whatever was asked.
        assert!(!asked_for_phonycode(false, None));
        assert!(!asked_for_phonycode(false, Some("0")));
        assert!(asked_for_phonycode(true, None) && asked_for_phonycode(false, Some("1")));
    }

    #[test]
    fn signing_policy_blocks_release_adhoc_and_every_virtual_target() {
        let vphone = IosTarget {
            id: "vphone:127.0.0.1:1339".into(),
            name: "vphone".into(),
            kind: IosTargetKind::VPhone,
            ios_version: "26.1".into(),
            product_type: "iPhone17,1".into(),
            state: "ready".into(),
            transport_endpoint: "tcp:127.0.0.1:1339".into(),
            capabilities: IosTargetCapabilities {
                needs_p12_signing: false,
                supports_screenshots: true,
                supports_logs: true,
                foldable: false,
            },
        };
        let usb = IosTarget {
            id: "00008020-USB".into(),
            name: "Dev-iPhone".into(),
            kind: IosTargetKind::PhysicalUsb,
            ios_version: "18.1".into(),
            product_type: "iPhone11,8".into(),
            state: "connected".into(),
            transport_endpoint: "usbmuxd:usb".into(),
            capabilities: IosTargetCapabilities {
                needs_p12_signing: true,
                supports_screenshots: false,
                supports_logs: true,
                foldable: false,
            },
        };

        // Nothing is signed for a virtual iPhone, whatever is given.
        for (release, p12) in [(false, false), (false, true), (true, false), (true, true)] {
            let signing = validate_signing_policy(Some(&vphone), release, p12, p12);
            assert!(matches!(signing, Err(DeployError::Blocked(_))), "{signing:?}");
        }
        // Release without p12 -> rejected!
        assert!(validate_signing_policy(None, true, false, false).is_err());
        assert_eq!(validate_signing_policy(None, false, false, false).unwrap(), SigningPolicy::AdHocDevOnly);
        // Physical USB without p12 -> rejected!
        assert!(validate_signing_policy(Some(&usb), false, false, false).is_err());
        // Release on physical USB with p12 + profile -> DeveloperP12!
        assert_eq!(
            validate_signing_policy(Some(&usb), true, true, true).unwrap(),
            SigningPolicy::DeveloperP12
        );
    }

    #[test]
    fn deployment_target_defaults_to_the_project_floor_and_honors_overrides() {
        // Any current SDK defaults to the one floor the project states, in `store_audit.rs`.
        assert_eq!(resolve_deployment_target_with_env("26.2", None, None), "15.0");
        assert_eq!(resolve_deployment_target_with_env("18.2", None, None), "15.0");
        assert_eq!(resolve_deployment_target_with_env("16.0", None, None), "15.0");

        // An SDK older than the floor caps at the SDK version itself.
        assert_eq!(resolve_deployment_target_with_env("14.5", None, None), "14.5");

        // IPHONEOS_DEPLOYMENT_TARGET overrides the default.
        assert_eq!(
            resolve_deployment_target_with_env("26.2", None, Some("17.2")),
            "17.2"
        );

        // Explicit --min-ios takes precedence over both env and default.
        assert_eq!(
            resolve_deployment_target_with_env("26.2", Some("18.0"), Some("17.2")),
            "18.0"
        );

        // Synthetic SDK with DefaultDeploymentTarget = "26.2" still resolves to the project floor.
        let dir = temp_dir("sdk_26_2");
        let sdk = dir.join("iPhoneOS26.2.sdk");
        fs::create_dir_all(sdk.join("usr/lib")).unwrap();
        fs::create_dir_all(sdk.join("usr/include")).unwrap();
        fs::create_dir_all(sdk.join("System/Library/Frameworks/UIKit.framework")).unwrap();
        fs::write(sdk.join("usr/lib/libSystem.tbd"), "--- !tapi-tbd\n").unwrap();
        fs::write(
            sdk.join("SDKSettings.json"),
            r#"{"Version":"26.2","CanonicalName":"iphoneos26.2","DefaultDeploymentTarget":"26.2"}"#,
        )
        .unwrap();

        let validated = validate_ios_sdk(&sdk).expect("validate 26.2 sdk");
        assert_eq!(validated.version, "26.2");
        assert_eq!(validated.deployment_target, "15.0");

        let shims = materialize_shims(
            &validated,
            "/usr/bin/clang",
            "/usr/bin/ld64.lld",
            &dir.join("shims"),
        )
        .expect("shims");
        let env = phonycode_build_env(&validated, &shims, "/usr/bin/clang", Some("/usr/bin"));
        assert_eq!(env["IPHONEOS_DEPLOYMENT_TARGET"], "15.0");
        assert!(env["CFLAGS_aarch64_apple_ios"].contains("-target arm64-apple-ios15.0"));
        let linker_script = fs::read_to_string(&shims.linker_path).expect("read linker shim");
        assert!(linker_script.contains("arm64-apple-ios15.0"), "{linker_script}");
        assert!(!linker_script.contains("arm64-apple-ios26.2"), "{linker_script}");

        let _ = fs::remove_dir_all(&dir);
    }
}
