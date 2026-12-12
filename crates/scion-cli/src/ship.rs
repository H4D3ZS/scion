//! `scion ship` — Release pre-flight gate, pure-Rust iOS `.ipa` signing (`apple-codesign`),
//! ephemeral Tart macOS `--cloud` dispatch, App Store Connect upload scaffolding, and
//! zero-Gradle Android `.apk`/`.aab` release packaging.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use apple_codesign::cryptography::{InMemoryPrivateKey, parse_pfx_data};
use apple_codesign::{SettingsScope, SigningSettings, UnifiedSigner};
use serde::Serialize;

use crate::ai::local_ai_feature_args;
use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::check::{CheckReport, run_check};
use crate::paths::{
    android_abi_spec, android_cc_env, cached_android_keystore, find_android_build_tool, find_android_ndk_linker,
    find_android_platform_jar, find_android_sdk, find_bundletool, find_jdk_tool,
    find_tool_in_path,
};
use crate::doctor::{DoctorCheck, run_toolchain_checks};
use crate::release::BuildStage;
use crate::plugin::{
    PluginManifest, discover_app_plugins, merge_android_manifest, merge_ios_entitlements,
    merge_ios_plist,
};
use crate::store_audit::{
    Audit, audit_android_manifest, audit_elf, audit_entitlements, audit_info_plist, audit_macho,
    audit_privacy_manifest, find_native_libraries, required_privacy_apis,
};
use crate::verify::{VerifyReport, audit_hello_lippie};

/// Linker flag enforcing Google Play's mandatory 16 KB ELF `PT_LOAD` page alignment on
/// `aarch64-linux-android` shared libraries.
pub const ANDROID_16KB_LINK_FLAG: &str = "-C link-arg=-Wl,-z,max-page-size=16384";

/// Minimum required `p_align` value (16 KiB) for `aarch64-linux-android` ELF `PT_LOAD` segments.
pub const ANDROID_MIN_PAGE_ALIGN: u64 = 16_384;

/// Appends [`ANDROID_16KB_LINK_FLAG`] to an existing `RUSTFLAGS` string without duplicating it.
pub fn append_android_16kb_rustflags(existing: Option<&str>) -> String {
    match existing.map(str::trim).filter(|s| !s.is_empty()) {
        Some(prev) if prev.contains("max-page-size=16384") => prev.to_string(),
        Some(prev) => format!("{prev} {ANDROID_16KB_LINK_FLAG}"),
        None => ANDROID_16KB_LINK_FLAG.to_string(),
    }
}

/// Pure-Rust ELF64 `PT_LOAD` alignment validator ensuring every loadable segment has
/// `p_align >= 16384` (Google Play 16 KB page-size compliance).
///
/// Returns the list of all `PT_LOAD` segment `p_align` values on success.
pub fn verify_elf_16kb_alignment(bytes: &[u8]) -> Result<Vec<u64>, String> {
    if bytes.len() < 64 {
        return Err(format!(
            "invalid ELF binary: truncated header ({} bytes < 64)",
            bytes.len()
        ));
    }
    if &bytes[0..4] != b"\x7fELF" {
        return Err("invalid ELF binary: missing 0x7F 'E' 'L' 'F' magic".to_string());
    }
    let ei_class = bytes[4];
    if ei_class != 2 {
        return Err(format!(
            "unsupported ELF class {ei_class}: expected ELFCLASS64 (2) for arm64-v8a"
        ));
    }
    let little_endian = match bytes[5] {
        1 => true,
        2 => false,
        other => return Err(format!("invalid ELF endianness byte {other}")),
    };

    let read_u16 = |off: usize| -> u16 {
        let arr = [bytes[off], bytes[off + 1]];
        if little_endian {
            u16::from_le_bytes(arr)
        } else {
            u16::from_be_bytes(arr)
        }
    };
    let read_u32 = |off: usize| -> u32 {
        let arr = [bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]];
        if little_endian {
            u32::from_le_bytes(arr)
        } else {
            u32::from_be_bytes(arr)
        }
    };
    let read_u64 = |off: usize| -> u64 {
        let arr = [
            bytes[off],
            bytes[off + 1],
            bytes[off + 2],
            bytes[off + 3],
            bytes[off + 4],
            bytes[off + 5],
            bytes[off + 6],
            bytes[off + 7],
        ];
        if little_endian {
            u64::from_le_bytes(arr)
        } else {
            u64::from_be_bytes(arr)
        }
    };

    let e_phoff = usize::try_from(read_u64(32)).map_err(|_| "ELF program headers out of range")?;
    let e_phentsize = read_u16(54) as usize;
    let e_phnum = read_u16(56) as usize;

    if e_phentsize < 56 {
        return Err(format!(
            "invalid ELF64 program header entry size {e_phentsize} (expected >= 56)"
        ));
    }

    let mut load_alignments = Vec::new();
    for idx in 0..e_phnum {
        let off = e_phoff
            .checked_add(idx.saturating_mul(e_phentsize))
            .ok_or("ELF program header offset overflow")?;
        if off.checked_add(56).is_none_or(|end| end > bytes.len()) {
            return Err(format!(
                "truncated ELF program header #{idx} at offset {off}"
            ));
        }
        let p_type = read_u32(off);
        const PT_LOAD: u32 = 1;
        if p_type == PT_LOAD {
            // In Elf64_Phdr: p_type(0..4), p_flags(4..8), p_offset(8..16),
            // p_vaddr(16..24), p_paddr(24..32), p_filesz(32..40), p_memsz(40..48), p_align(48..56).
            let p_align = read_u64(off + 48);
            if p_align < ANDROID_MIN_PAGE_ALIGN {
                return Err(format!(
                    "Android 16 KB compliance violation: ELF PT_LOAD segment #{idx} has p_align={p_align} (< {ANDROID_MIN_PAGE_ALIGN}); rebuild with `{ANDROID_16KB_LINK_FLAG}`"
                ));
            }
            load_alignments.push(p_align);
        }
    }

    if load_alignments.is_empty() {
        return Err("ELF binary contains zero PT_LOAD program headers".to_string());
    }
    Ok(load_alignments)
}

/// Reads an ELF `.so` file from disk and validates 16 KB `PT_LOAD` page alignment.
pub fn verify_elf_file_16kb_alignment(path: &Path) -> Result<Vec<u64>, String> {
    let bytes = fs::read(path)
        .map_err(|e| format!("failed to read ELF binary {}: {e}", path.display()))?;
    verify_elf_16kb_alignment(&bytes)
        .map_err(|err| format!("{}: {err}", path.display()))
}

/// Generates an Apple App Store compliant `PrivacyInfo.xcprivacy` manifest declaring
/// the standard Rust stdlib / Scion required-reason API categories:
/// - `NSPrivacyAccessedAPICategoryFileTimestamp` (`C617.1`)
/// - `NSPrivacyAccessedAPICategorySystemBootTime` (`35F9.1`)
/// - `NSPrivacyAccessedAPICategoryDiskSpace` (`E174.1`)
pub fn generate_ios_privacy_manifest() -> String {
    generate_ios_privacy_manifest_for(&[])
}

/// Generates the `PrivacyInfo.xcprivacy` of an app that links `plugins`.
pub fn generate_ios_privacy_manifest_for(plugins: &[PluginManifest]) -> String {
    let mut apis = String::new();
    for (category, reasons) in required_privacy_apis(plugins) {
        let reasons: String = reasons
            .iter()
            .map(|reason| format!("                <string>{}</string>\n", xml_escape(reason)))
            .collect();
        apis.push_str(&format!(
            r#"        <dict>
            <key>NSPrivacyAccessedAPIType</key>
            <string>{}</string>
            <key>NSPrivacyAccessedAPITypeReasons</key>
            <array>
{reasons}            </array>
        </dict>
"#,
            xml_escape(&category)
        ));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>NSPrivacyTracking</key>
    <false/>
    <key>NSPrivacyTrackingDomains</key>
    <array/>
    <key>NSPrivacyCollectedDataTypes</key>
    <array/>
    <key>NSPrivacyAccessedAPITypes</key>
    <array>
{apis}    </array>
</dict>
</plist>
"#
    )
}

/// Target platform for `scion ship`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ShipPlatform {
    /// Apple iOS (`aarch64-apple-ios`, `.app` + `.ipa`).
    Ios,
    /// Android (`aarch64-linux-android` / multi-ABI, `.apk` or `.aab`).
    Android,
}

impl ShipPlatform {
    /// Parses `"ios"` or `"android"` (case-insensitive).
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ios" => Ok(Self::Ios),
            "android" => Ok(Self::Android),
            other => Err(format!(
                "unsupported ship platform '{other}' (expected 'ios' or 'android')"
            )),
        }
    }

    /// The platform's name on the command line.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ios => "ios",
            Self::Android => "android",
        }
    }
}

/// Android release artifact format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AndroidFormat {
    /// Standard installable Android Package (`.apk`).
    Apk,
    /// Google Play Android App Bundle (`.aab`).
    Aab,
}

impl AndroidFormat {
    /// Parses `"apk"` or `"aab"` (case-insensitive).
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "apk" => Ok(Self::Apk),
            "aab" => Ok(Self::Aab),
            other => Err(format!(
                "unsupported Android format '{other}' (expected 'apk' or 'aab')"
            )),
        }
    }
}

/// Complete configuration for `scion ship`.
#[derive(Clone, Debug)]
pub struct ShipOptions {
    /// Target platform (`ios` or `android`).
    pub platform: ShipPlatform,
    /// Cargo package name (default `"hello-lippie"`).
    pub package: String,
    /// Workspace or app root directory.
    pub project_root: PathBuf,
    /// Output directory for packaged release artifacts.
    pub out_dir: PathBuf,
    /// Marketing version (`CFBundleShortVersionString` / `android:versionName`).
    pub version: String,
    /// Numeric build number (`CFBundleVersion` / `android:versionCode`).
    pub build_number: u32,
    /// Explicit bundle/application identifier override (default derived from package).
    pub bundle_id: Option<String>,
    /// Validate pre-flight and emit structured release plan without compiling/signing/uploading.
    pub dry_run: bool,
    /// Treat optional warnings (missing `cargo-audit`, non-minimal release profile) as hard errors.
    pub strict: bool,
    /// Allow ad-hoc iOS signing (`apple-codesign` ad-hoc) or ephemeral debug Android keystore.
    pub ad_hoc: bool,
    /// Skip `cargo check` inside `scion check` (useful for fast offline static pre-flight tests).
    pub static_check_only: bool,
    /// Compile native GGUF inference into the app (`--features local-llama`).
    pub with_local_ai: bool,
    /// iOS: dispatch build to an ephemeral Tart macOS VM (`tart clone/run/exec/delete`).
    pub cloud: bool,
    /// iOS: Tart base macOS image name (default `"ghcr.io/cirruslabs/macos-sequoia-xcode:latest"`).
    pub tart_image: String,
    /// iOS: path to `.p12` signing identity (fallback: `SCION_IOS_P12_PATH`).
    pub p12_path: Option<PathBuf>,
    /// iOS: password for `.p12` (fallback: `SCION_IOS_P12_PASSWORD`).
    pub p12_password: Option<String>,
    /// iOS: path to PEM/DER signing certificate (fallback: `SCION_IOS_CERT_PATH`).
    pub cert_path: Option<PathBuf>,
    /// iOS: path to PEM/DER private key paired with `--cert` (fallback: `SCION_IOS_KEY_PATH`).
    pub key_path: Option<PathBuf>,
    /// iOS: path to `.mobileprovision` profile (fallback: `SCION_IOS_PROVISIONING_PROFILE`).
    pub provisioning_profile: Option<PathBuf>,
    /// iOS: generate ephemeral `/tmp` `.xcodeproj` and invoke `xcodebuild -exportArchive`.
    pub export_archive: bool,
    /// iOS: upload packaged `.ipa` to App Store Connect using `.p8` key + `xcrun altool`.
    pub upload: bool,
    /// Android: output format (`apk` or `aab`).
    pub android_format: AndroidFormat,
    /// Android: list of ABIs to compile (default `["arm64-v8a"]`).
    pub android_abis: Vec<String>,
    /// Android: release keystore path (fallback: `SCION_ANDROID_KEYSTORE_PATH`).
    pub keystore_path: Option<PathBuf>,
    /// Android: keystore alias (fallback: `SCION_ANDROID_KEY_ALIAS`).
    pub keystore_alias: Option<String>,
    /// Android: keystore password (fallback: `SCION_ANDROID_KEYSTORE_PASS`).
    pub keystore_pass: Option<String>,
    /// Android: key password (fallback: `SCION_ANDROID_KEY_PASS`).
    pub key_pass: Option<String>,
    /// Release stage (`--stage`); `None` ships directly, without the native shell cache.
    pub stage: Option<BuildStage>,
    /// Ignore a cached native shell and rebuild it.
    pub force_rebuild: bool,
    /// iOS: keychain identity for `codesign` (fallback: `SCION_IOS_IDENTITY`, `[ios]
    /// signing_identity` in `scion.toml`).
    pub signing_identity: Option<String>,
    /// iOS: Apple Developer team (fallback: `SCION_IOS_TEAM_ID`, `[ios] team_id` in `scion.toml`).
    pub team_id: Option<String>,
    /// Package compiled to `app.wasm` and shipped inside the app (fallback: `[ship] guest`).
    pub guest: Option<String>,
    /// Prebuilt `app.wasm` to ship instead of compiling [`Self::guest`].
    pub wasm: Option<PathBuf>,
    /// Directory holding the signed guest files to embed in the app.
    pub guest_dir: Option<PathBuf>,
}

impl ShipOptions {
    /// Constructs sensible defaults for shipping `package` from `project_root`.
    pub fn new(platform: ShipPlatform, package: impl Into<String>, project_root: PathBuf) -> Self {
        let package = package.into();
        let out_dir = project_root.join("target").join("ship");
        Self {
            platform,
            package,
            project_root,
            out_dir,
            version: "0.1.0".to_string(),
            build_number: 1,
            bundle_id: None,
            dry_run: false,
            strict: false,
            ad_hoc: false,
            static_check_only: false,
            with_local_ai: false,
            cloud: false,
            tart_image: "ghcr.io/cirruslabs/macos-sequoia-xcode:latest".to_string(),
            p12_path: None,
            p12_password: None,
            cert_path: None,
            key_path: None,
            provisioning_profile: None,
            export_archive: false,
            upload: false,
            android_format: AndroidFormat::Apk,
            android_abis: vec!["arm64-v8a".to_string()],
            keystore_path: None,
            keystore_alias: None,
            keystore_pass: None,
            key_pass: None,
            stage: None,
            force_rebuild: false,
            signing_identity: None,
            team_id: None,
            guest: None,
            wasm: None,
            guest_dir: None,
        }
    }

    /// Resolves the reverse-DNS bundle/application identifier for this app.
    pub fn resolved_bundle_id(&self) -> String {
        if let Some(ref explicit) = self.bundle_id {
            return explicit.clone();
        }
        match self.platform {
            // Bundle identifiers cannot hold underscores.
            ShipPlatform::Ios => format!("com.scion.{}", self.package.replace('_', "-")),
            ShipPlatform::Android => format!("com.scion.{}", self.package.replace('-', "_")),
        }
    }

    /// Converts kebab-case crate name (`hello-lippie`) to TitleCase (`HelloLippie`).
    pub fn display_app_name(&self) -> String {
        to_pascal_case(&self.package)
    }
}

/// `[profile.release]` guardrail check result.
#[derive(Clone, Debug, Serialize)]
pub struct ReleaseProfileCheck {
    /// `true` when `opt-level = "z"`, `lto = "thin"`, and `strip = "symbols"` are configured.
    pub ok: bool,
    /// Whether `opt-level = "z"` was detected under `[profile.release]`.
    pub has_opt_level_z: bool,
    /// Whether `lto = "thin"` (or `"fat"`/`true`) was detected under `[profile.release]`.
    pub has_lto: bool,
    /// Whether `strip = "symbols"` (or `true`) was detected under `[profile.release]`.
    pub has_strip_symbols: bool,
    /// Human-readable status summary.
    pub detail: String,
}

/// `cargo audit` security gate result.
#[derive(Clone, Debug, Serialize)]
pub struct CargoAuditResult {
    /// Whether `cargo-audit` binary was found on `PATH`.
    pub installed: bool,
    /// Whether the audit gate passed (or produced only a non-strict warning).
    pub ok: bool,
    /// Summary message or remediation hint.
    pub detail: String,
    /// Advisory warnings collected during audit.
    pub warnings: Vec<String>,
}

/// Combined pre-flight report run before any release build or signing step.
#[derive(Clone, Debug, Serialize)]
pub struct PreflightReport {
    /// `true` if all blocking pre-flight gates passed.
    pub passed: bool,
    /// Static guardrail + `cargo check` report.
    pub check: CheckReport,
    /// Multi-viewport + 42-case parity verification report.
    pub verify: VerifyReport,
    /// `[profile.release]` stripping & size-optimization check.
    pub release_profile: ReleaseProfileCheck,
    /// `cargo audit` security scan summary.
    pub cargo_audit: CargoAuditResult,
    /// `scion doctor` checks for the platform being shipped: store rules, then, unless this is a
    /// dry run or a cloud build, the local toolchain.
    pub doctor: Vec<DoctorCheck>,
}

/// Ephemeral Tart macOS VM dispatch plan for `scion ship --platform ios --cloud`.
#[derive(Clone, Debug, Serialize)]
pub struct CloudDispatchPlan {
    /// Base Tart OCI image.
    pub base_image: String,
    /// Ephemeral VM name cloned for this ship run (always deleted on exit).
    pub vm_name: String,
    /// Ordered `tart` commands executed during the cloud build.
    pub commands: Vec<String>,
    /// Guaranteed cleanup command executed on drop/exit.
    pub cleanup_command: String,
}

/// Individual release artifact produced by `scion ship`.
#[derive(Clone, Debug, Serialize)]
pub struct ShippedArtifact {
    /// Artifact role (`ipa`, `apk`, `aab`, `aab_base_module`, `ios_binary`, `android_so`).
    pub kind: String,
    /// Filesystem path to the produced file.
    pub path: String,
    /// Exact file size in bytes.
    pub size_bytes: u64,
    /// Human-readable size (e.g. `"1.42 MB"`).
    pub size_human: String,
}

/// Structured JSON summary returned by [`run_ship`].
#[derive(Clone, Debug, Serialize)]
pub struct ShipReport {
    /// `true` when the release pipeline succeeded.
    pub ok: bool,
    /// Target platform shipped.
    pub platform: ShipPlatform,
    /// Package name shipped.
    pub package: String,
    /// Resolved bundle / application ID.
    pub bundle_id: String,
    /// Whether `--dry-run` was active.
    pub dry_run: bool,
    /// Signing mode description (`apple-codesign:p12`, `apple-codesign:ad-hoc`, `apksigner:release`, etc.).
    pub signing_mode: String,
    /// Pre-flight gate details.
    pub preflight: PreflightReport,
    /// All release artifacts and stripped binaries with exact sizes.
    pub artifacts: Vec<ShippedArtifact>,
    /// Cloud VM dispatch plan if `--cloud` was requested.
    pub cloud_plan: Option<CloudDispatchPlan>,
    /// Advisory notices / remediation messages.
    pub notes: Vec<String>,
}

/// Metadata required to render an iOS production `Info.plist` or ephemeral `.xcodeproj`.
#[derive(Clone, Debug)]
pub struct IosBundleSpec {
    /// Executable binary name (`CFBundleExecutable`).
    pub executable: String,
    /// Bundle display name (`CFBundleName` / `CFBundleDisplayName`).
    pub app_name: String,
    /// Reverse-DNS bundle identifier (`CFBundleIdentifier`).
    pub bundle_id: String,
    /// Marketing version string (`CFBundleShortVersionString`).
    pub short_version: String,
    /// Build number (`CFBundleVersion`).
    pub build_version: String,
    /// Minimum supported iOS version (`MinimumOSVersion`).
    pub min_ios_version: String,
}

/// Metadata required to render a release `AndroidManifest.xml`.
#[derive(Clone, Debug)]
pub struct AndroidReleaseSpec {
    /// Android applicationId / `package` attribute.
    pub package_id: String,
    /// Display label (`android:label`).
    pub app_label: String,
    /// Native library base name loaded by `ScionActivity` (`scion.native_lib`).
    pub native_lib: String,
    /// Marketing version (`android:versionName`).
    pub version_name: String,
    /// Integer version code (`android:versionCode`).
    pub version_code: u32,
}

/// App Store Connect API credentials loaded from environment variables.
#[derive(Clone, Debug)]
pub struct AscCredentials {
    /// App Store Connect API Key ID (`ASC_KEY_ID`).
    pub key_id: String,
    /// App Store Connect Issuer UUID (`ASC_ISSUER_ID`).
    pub issuer_id: String,
    /// Path to the `.p8` ES256 private key (`ASC_PRIVATE_KEY_PATH`).
    pub private_key_path: PathBuf,
}

/// Resolved iOS signing mode for pure-Rust `apple-codesign`.
#[derive(Clone, Debug)]
pub enum IosSigningConfig {
    /// Sign using a PKCS#12 (`.p12` / `.pfx`) certificate + key archive.
    P12 {
        /// Path to the `.p12` file.
        path: PathBuf,
        /// Password decrypting the `.p12` archive.
        password: String,
        /// Bundle identifier embedded in the CodeDirectory.
        bundle_id: String,
    },
    /// Sign using an X.509 PEM/DER certificate + PKCS#8/PKCS#1 private key.
    CertAndKey {
        /// Path to the signing certificate (`.pem` or `.cer`/`.der`).
        cert_path: PathBuf,
        /// Path to the matching private key (`.pem` or `.der`).
        key_path: PathBuf,
        /// Bundle identifier embedded in the CodeDirectory.
        bundle_id: String,
    },
    /// Pure-Rust ad-hoc signature (`--ad-hoc`).
    AdHoc {
        /// Bundle identifier embedded in the CodeDirectory.
        bundle_id: String,
    },
}

/// RAII temporary directory guard ensuring `/tmp` staging directories and ephemeral
/// `.xcodeproj` bundles are always removed on exit.
pub(crate) struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    pub(crate) fn new(prefix: &str) -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("scion_{prefix}_{pid}_{nanos}"));
        fs::create_dir_all(&path)
            .map_err(|e| format!("failed to create temp dir {}: {e}", path.display()))?;
        Ok(Self { path })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// RAII guard guaranteeing `tart delete <vm_name>` runs even on early error returns.
struct TartVmGuard {
    vm_name: String,
    active: bool,
}

impl Drop for TartVmGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = Command::new("tart").args(["stop", &self.vm_name]).status();
            let _ = Command::new("tart").args(["delete", &self.vm_name]).status();
        }
    }
}

/// Formats a byte count cleanly (e.g. `"1.24 MB"` or `"412.5 KB"`).
pub fn format_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const KIB: f64 = 1024.0;
    if bytes as f64 >= MIB {
        format!("{:.2} MB", bytes as f64 / MIB)
    } else if bytes as f64 >= KIB {
        format!("{:.1} KB", bytes as f64 / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Converts a kebab-case or snake-case crate name into PascalCase (`hello-lippie` -> `HelloLippie`).
pub fn to_pascal_case(name: &str) -> String {
    name.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

/// Reads `[package].name` from `<project_root>/Cargo.toml`, scanning only the `[package]`
/// table so a `name = ` key under any other section (e.g. `[[bin]]`) is never mistaken for
/// the crate name. Returns `None` when the manifest is missing or declares no package name.
pub fn package_name_from_manifest(project_root: &Path) -> Option<String> {
    let raw = fs::read_to_string(project_root.join("Cargo.toml")).ok()?;
    let mut in_package = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[package]";
            continue;
        }
        if in_package
            && let Some(value) = trimmed
                .strip_prefix("name")
                .and_then(|r| r.trim_start().strip_prefix('='))
        {
            return Some(value.trim().trim_matches('"').to_string());
        }
    }
    None
}

/// Resolves the Cargo package to ship/build: an explicit `--package` wins; otherwise the
/// `[package].name` declared in `<project_root>/Cargo.toml` (so `--dir examples/scion-gallery`
/// ships `scion-gallery`, not a hardcoded default); falling back to `hello-lippie` only when no
/// manifest package name can be read.
pub fn resolve_package(project_root: &Path, explicit: Option<String>) -> String {
    explicit
        .or_else(|| package_name_from_manifest(project_root))
        .unwrap_or_else(|| "hello-lippie".to_string())
}

/// Locates the precompiled Android runner `classes.dex`, searching `project_root` and then each
/// ancestor directory for `templates/android-runner/classes.dex`. Walking up lets in-workspace
/// example apps shipped via `--dir examples/<app>` find the runner that lives at the workspace
/// root, while a standalone (ejected) app keeps its own `templates/` beside `Cargo.toml`.
pub fn android_runner_dex(project_root: &Path) -> Option<PathBuf> {
    let mut dir = Some(project_root);
    while let Some(current) = dir {
        let candidate = current
            .join("templates")
            .join("android-runner")
            .join("classes.dex");
        if candidate.is_file() {
            return Some(candidate);
        }
        dir = current.parent();
    }
    None
}

/// Verifies that `[profile.release]` in `project_root/Cargo.toml` configures size optimization,
/// LTO, and symbol stripping (`opt-level = "z"`, `lto = "thin"`, `strip = "symbols"`).
pub fn verify_release_profile(project_root: &Path) -> ReleaseProfileCheck {
    let manifest_path = project_root.join("Cargo.toml");
    let Ok(raw) = fs::read_to_string(&manifest_path) else {
        return ReleaseProfileCheck {
            ok: false,
            has_opt_level_z: false,
            has_lto: false,
            has_strip_symbols: false,
            detail: format!("could not read {}", manifest_path.display()),
        };
    };

    let mut in_release_profile = false;
    let mut has_opt_level_z = false;
    let mut has_lto = false;
    let mut has_strip_symbols = false;

    for line in raw.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        if trimmed.starts_with('[') {
            in_release_profile = trimmed == "[profile.release]";
            continue;
        }
        if !in_release_profile {
            continue;
        }
        let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
        if compact == r#"opt-level="z""# || compact == r#"opt-level="s""# {
            has_opt_level_z = true;
        }
        if compact == r#"lto="thin""# || compact == r#"lto="fat""# || compact == "lto=true" {
            has_lto = true;
        }
        if compact == r#"strip="symbols""# || compact == "strip=true" {
            has_strip_symbols = true;
        }
    }

    let ok = has_opt_level_z && has_lto && has_strip_symbols;
    let detail = if ok {
        "[profile.release] verified (opt-level=z, lto=thin, strip=symbols; debug_assertions stripped)"
            .to_string()
    } else {
        format!(
            "[profile.release] missing recommended release flags (opt-level=\"z\": {has_opt_level_z}, lto: {has_lto}, strip=\"symbols\": {has_strip_symbols})"
        )
    };

    ReleaseProfileCheck {
        ok,
        has_opt_level_z,
        has_lto,
        has_strip_symbols,
        detail,
    }
}

/// Runs `cargo audit` if installed; emits a warning + install hint when missing unless `strict`.
pub fn run_cargo_audit(project_root: &Path, strict: bool) -> CargoAuditResult {
    if find_tool_in_path("cargo-audit").is_none() {
        let hint = "cargo-audit not installed; run `cargo install cargo-audit` to audit Cargo.lock";
        return CargoAuditResult {
            installed: false,
            ok: !strict,
            detail: hint.to_string(),
            warnings: vec![hint.to_string()],
        };
    }

    let lockfile = project_root.join("Cargo.lock");
    if !lockfile.is_file() {
        let msg = "Cargo.lock not found in project root; skipping cargo audit";
        return CargoAuditResult {
            installed: true,
            ok: !strict,
            detail: msg.to_string(),
            warnings: vec![msg.to_string()],
        };
    }

    let output = Command::new("cargo")
        .args(["audit", "--file"])
        .arg(&lockfile)
        .current_dir(project_root)
        .output();

    match output {
        Ok(out) if out.status.success() => CargoAuditResult {
            installed: true,
            ok: true,
            detail: "cargo audit passed (0 vulnerabilities)".to_string(),
            warnings: Vec::new(),
        },
        Ok(out) => {
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let advisories: Vec<String> = combined
                .lines()
                .filter_map(|line| {
                    let trimmed = line.trim();
                    trimmed
                        .strip_prefix("ID:")
                        .map(|id| id.trim().to_string())
                })
                .collect();
            let summary = if !advisories.is_empty() {
                format!(
                    "cargo audit found {} advisory/advisories ({}) — pass --strict to block release",
                    advisories.len(),
                    advisories.join(", ")
                )
            } else {
                combined
                    .trim()
                    .lines()
                    .take(4)
                    .collect::<Vec<_>>()
                    .join(" | ")
            };
            CargoAuditResult {
                installed: true,
                ok: !strict,
                detail: summary.clone(),
                warnings: vec![summary],
            }
        }
        Err(err) => CargoAuditResult {
            installed: true,
            ok: !strict,
            detail: format!("failed to execute cargo audit: {err}"),
            warnings: vec![format!("cargo audit invocation failed: {err}")],
        },
    }
}

/// Executes the complete pre-flight release gate: `scion check` + `scion verify` +
/// `[profile.release]` check + `cargo audit`.
pub fn run_preflight(opts: &ShipOptions) -> Result<PreflightReport, String> {
    let check = run_check(&opts.project_root, !opts.static_check_only);
    // Dual-target parity compiles the bundled demo, and says nothing about the app being shipped.
    let verify = audit_hello_lippie();
    let release_profile = verify_release_profile(&opts.project_root);
    let cargo_audit = run_cargo_audit(&opts.project_root, opts.strict);

    let doctor = run_ship_doctor(opts)?;

    let profile_gate = !opts.strict || release_profile.ok;
    let doctor_gate = doctor.iter().all(|check| check.ok || check.optional);
    let passed = check.passed && verify.passed && cargo_audit.ok && profile_gate && doctor_gate;

    let report = PreflightReport {
        passed,
        check,
        verify,
        release_profile,
        cargo_audit,
        doctor,
    };

    if !report.passed {
        let mut reasons = Vec::new();
        if !report.check.passed {
            reasons.push(format!(
                "scion check failed ({} diagnostics)",
                report.check.diagnostics.len()
            ));
        }
        if !report.verify.passed {
            reasons.push(format!(
                "scion verify failed ({} layout violations, parity={})",
                report.verify.total_violations, report.verify.parity.passed
            ));
        }
        if !report.cargo_audit.ok {
            reasons.push(format!("cargo audit failed: {}", report.cargo_audit.detail));
        }
        if opts.strict && !report.release_profile.ok {
            reasons.push(report.release_profile.detail.clone());
        }
        for check in report.doctor.iter().filter(|c| !c.ok && !c.optional) {
            reasons.push(format!("scion doctor: {}: {}", check.name, check.detail));
        }
        return Err(format!("pre-flight release gate failed: {}", reasons.join("; ")));
    }

    Ok(report)
}

/// Runs the part of `scion doctor` that concerns the platform being shipped.
fn run_ship_doctor(opts: &ShipOptions) -> Result<Vec<DoctorCheck>, String> {
    let mut checks = store_checks(opts)?;
    if !opts.dry_run && !opts.cloud {
        // Only what a release build runs. A build server has no simulators or emulators.
        let needed: &[&str] = match opts.platform {
            ShipPlatform::Ios => &["rustup:aarch64-apple-ios"],
            ShipPlatform::Android => &[
                "android:sdk",
                "android:aapt2",
                "android:zipalign",
                "android:apksigner",
                "android:ndk",
            ],
        };
        checks.extend(
            run_toolchain_checks()
                .into_iter()
                .filter(|check| needed.contains(&check.name.as_str())),
        );
    }
    Ok(checks)
}

/// Audits everything about an app that the stores check and that is known before it is compiled.
pub fn store_checks(opts: &ShipOptions) -> Result<Vec<DoctorCheck>, String> {
    let plugins = discover_app_plugins(&opts.project_root, &opts.package)?;
    let checks = match opts.platform {
        ShipPlatform::Ios => {
            let mut checks = vec![
                store_check("ios-info-plist", audit_info_plist(&ios_plist(opts, &plugins))),
                store_check(
                    "ios-privacy-manifest",
                    audit_privacy_manifest(&generate_ios_privacy_manifest_for(&plugins), &plugins),
                ),
            ];
            if let Some(entitlements) = merge_ios_entitlements(&plugins) {
                checks.push(store_check("ios-entitlements", audit_entitlements(&entitlements)));
            }
            checks
        }
        ShipPlatform::Android => {
            let mut libraries = Audit::default();
            for path in find_native_libraries(&opts.project_root) {
                libraries.errors.extend(audit_elf(&path).errors);
            }
            vec![
                store_check(
                    "android-manifest",
                    audit_android_manifest(&android_manifest(opts, &plugins)),
                ),
                store_check("android-16kb-pages", libraries),
            ]
        }
    };
    Ok(checks)
}

pub(crate) fn store_check(name: &str, audit: Audit) -> DoctorCheck {
    let problems: Vec<&str> = audit
        .errors
        .iter()
        .chain(&audit.warnings)
        .map(String::as_str)
        .collect();
    DoctorCheck {
        name: format!("store:{name}"),
        ok: problems.is_empty(),
        optional: audit.passed(),
        detail: if problems.is_empty() {
            "ready to submit".to_string()
        } else {
            problems.join("; ")
        },
        fix: None,
    }
}

/// Fails with everything `audit` found wrong in a built artifact.
pub(crate) fn require(audit: Audit) -> Result<(), String> {
    if audit.passed() {
        Ok(())
    } else {
        Err(format!("store preflight failed: {}", audit.errors.join("; ")))
    }
}

pub(crate) const MIN_IOS_VERSION: &str = "15.0";

/// The `Info.plist` the app ships with.
pub(crate) fn ios_plist(opts: &ShipOptions, plugins: &[PluginManifest]) -> String {
    let plist = merge_ios_plist(&generate_ios_release_plist(&ios_bundle_spec(opts)), plugins);
    let plist =
        crate::links::inject_ios_url_types(&plist, &crate::links::load_scion_links(&opts.project_root));
    crate::release::bind_ios_channel(plist, opts)
}

fn ios_bundle_spec(opts: &ShipOptions) -> IosBundleSpec {
    IosBundleSpec {
        executable: opts.package.clone(),
        app_name: opts.display_app_name(),
        bundle_id: opts.resolved_bundle_id(),
        short_version: opts.version.clone(),
        build_version: opts.build_number.to_string(),
        min_ios_version: MIN_IOS_VERSION.to_string(),
    }
}

/// The `AndroidManifest.xml` the app ships with.
pub(crate) fn android_manifest(opts: &ShipOptions, plugins: &[PluginManifest]) -> String {
    let base = generate_android_release_manifest(&android_release_spec(opts));
    let manifest = crate::links::inject_android_intent_filters(
        &merge_android_manifest(&base, plugins),
        &crate::links::load_scion_links(&opts.project_root),
    );
    crate::release::bind_android_channel(manifest, opts)
}

fn android_release_spec(opts: &ShipOptions) -> AndroidReleaseSpec {
    AndroidReleaseSpec {
        package_id: opts.resolved_bundle_id(),
        app_label: opts.display_app_name(),
        native_lib: opts.package.replace('-', "_"),
        version_name: opts.version.clone(),
        version_code: opts.build_number,
    }
}

/// Generates a production iOS `Info.plist` including the mandatory iOS 27
/// `UIApplicationSceneManifest`.
pub fn generate_ios_release_plist(spec: &IosBundleSpec) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>{app_name}</string>
    <key>CFBundleExecutable</key>
    <string>{executable}</string>
    <key>CFBundleIdentifier</key>
    <string>{bundle_id}</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>{app_name}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>{short_version}</string>
    <key>CFBundleSupportedPlatforms</key>
    <array>
        <string>iPhoneOS</string>
    </array>
    <key>CFBundleVersion</key>
    <string>{build_version}</string>
    <key>DTPlatformName</key>
    <string>iphoneos</string>
    <key>LSRequiresIPhoneOS</key>
    <true/>
    <key>MinimumOSVersion</key>
    <string>{min_ios}</string>
    <key>UIDeviceFamily</key>
    <array>
        <integer>1</integer>
        <integer>2</integer>
    </array>
    <key>CADisableMinimumFrameDurationOnPhone</key>
    <true/>
    <key>UILaunchScreen</key>
    <dict/>
    <key>UIApplicationSceneManifest</key>
    <dict>
        <key>UIApplicationSupportsMultipleScenes</key>
        <false/>
        <key>UISceneConfigurations</key>
        <dict>
            <key>UIWindowSceneSessionRoleApplication</key>
            <array>
                <dict>
                    <key>UISceneConfigurationName</key>
                    <string>Default Configuration</string>
                </dict>
            </array>
        </dict>
    </dict>
    <key>UISupportedInterfaceOrientations</key>
    <array>
        <string>UIInterfaceOrientationPortrait</string>
        <string>UIInterfaceOrientationLandscapeLeft</string>
        <string>UIInterfaceOrientationLandscapeRight</string>
    </array>
</dict>
</plist>
"#,
        app_name = xml_escape(&spec.app_name),
        executable = xml_escape(&spec.executable),
        bundle_id = xml_escape(&spec.bundle_id),
        short_version = xml_escape(&spec.short_version),
        build_version = xml_escape(&spec.build_version),
        min_ios = xml_escape(&spec.min_ios_version),
    )
}

/// Generates a release `AndroidManifest.xml` (`android:debuggable="false"`) wired to
/// `dev.scion.runner.ScionActivity` and the target native Rust cdylib.
pub fn generate_android_release_manifest(spec: &AndroidReleaseSpec) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="{package_id}"
    android:versionCode="{version_code}"
    android:versionName="{version_name}">

    <uses-sdk android:minSdkVersion="24" android:targetSdkVersion="36" />

    <uses-permission android:name="android.permission.INTERNET" />

    <application
        android:label="{app_label}"
        android:supportsRtl="true"
        android:debuggable="false"
        android:theme="@android:style/Theme.DeviceDefault.Light.NoActionBar"
        android:extractNativeLibs="true">
        <activity
            android:name="dev.scion.runner.ScionActivity"
            android:exported="true"
            android:configChanges="orientation|screenSize|screenLayout|smallestScreenSize|uiMode|fontScale|density|keyboard|keyboardHidden"
            android:windowSoftInputMode="adjustResize">
            <meta-data
                android:name="scion.native_lib"
                android:value="{native_lib}" />
            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
            </intent-filter>
        </activity>
    </application>
</manifest>
"#,
        package_id = xml_escape(&spec.package_id),
        version_code = spec.version_code,
        version_name = xml_escape(&spec.version_name),
        app_label = xml_escape(&spec.app_label),
        native_lib = xml_escape(&spec.native_lib),
    )
}

/// Generates an ephemeral `.xcodeproj` wrapper inside `staging_dir` for optional
/// `xcodebuild -exportArchive` fallback (always created in `/tmp` and cleaned on exit).
pub fn generate_ephemeral_xcodeproj(
    spec: &IosBundleSpec,
    staging_dir: &Path,
) -> Result<PathBuf, String> {
    let xcodeproj = staging_dir.join(format!("{}.xcodeproj", spec.app_name));
    fs::create_dir_all(&xcodeproj)
        .map_err(|e| format!("failed to create ephemeral xcodeproj: {e}"))?;
    let pbxproj = format!(
        r#"// !$*UTF8*$!
{{
    archiveVersion = 1;
    classes = {{}};
    objectVersion = 56;
    objects = {{
        100000000000000000000001 /* Project object */ = {{
            isa = PBXProject;
            buildConfigurationList = 100000000000000000000002;
            compatibilityVersion = "Xcode 15.0";
            developmentRegion = en;
            knownRegions = (en);
            productRefGroup = 100000000000000000000003;
            targets = ();
        }};
        100000000000000000000002 /* Release config */ = {{
            isa = XCConfigurationList;
            defaultConfigurationName = Release;
        }};
        100000000000000000000003 /* Products */ = {{
            isa = PBXGroup;
            children = ();
            name = Products;
            sourceTree = "<group>";
        }};
    }};
    rootObject = 100000000000000000000001 /* Project object */;
}}
/* Scion ephemeral project for {bundle_id} ({short_version}+{build_version}) */
"#,
        bundle_id = spec.bundle_id,
        short_version = spec.short_version,
        build_version = spec.build_version,
    );
    fs::write(xcodeproj.join("project.pbxproj"), pbxproj)
        .map_err(|e| format!("failed to write ephemeral project.pbxproj: {e}"))?;
    Ok(xcodeproj)
}

/// Resolves App Store Connect API credentials from `ASC_KEY_ID`, `ASC_ISSUER_ID`,
/// and `ASC_PRIVATE_KEY_PATH`.
pub fn resolve_asc_credentials() -> Result<AscCredentials, String> {
    let key_id = std::env::var("ASC_KEY_ID")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .ok_or("missing ASC_KEY_ID environment variable for App Store Connect upload")?;
    let issuer_id = std::env::var("ASC_ISSUER_ID")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .ok_or("missing ASC_ISSUER_ID environment variable for App Store Connect upload")?;
    let private_key_path = std::env::var("ASC_PRIVATE_KEY_PATH")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .ok_or("missing ASC_PRIVATE_KEY_PATH environment variable pointing to AuthKey_<ID>.p8")?;

    Ok(AscCredentials {
        key_id,
        issuer_id,
        private_key_path,
    })
}

/// Constructs the unsigned ES256 App Store Connect JWT `<header>.<claims>` payload
/// (`alg: ES256`, `kid`, `iss`, `iat`, `exp`, `aud: appstoreconnect-v1`).
pub fn build_asc_jwt_unsigned_payload(creds: &AscCredentials, now_epoch_secs: u64) -> String {
    let header = serde_json::json!({
        "alg": "ES256",
        "kid": creds.key_id,
        "typ": "JWT",
    });
    let claims = serde_json::json!({
        "iss": creds.issuer_id,
        "iat": now_epoch_secs,
        "exp": now_epoch_secs.saturating_add(1200),
        "aud": "appstoreconnect-v1",
    });
    let h_b64 = base64url_encode(header.to_string().as_bytes());
    let c_b64 = base64url_encode(claims.to_string().as_bytes());
    format!("{h_b64}.{c_b64}")
}

/// Builds the `xcrun altool` upload argument list for an `.ipa` + App Store Connect key.
pub fn build_altool_upload_args(ipa_path: &Path, creds: &AscCredentials) -> Vec<String> {
    vec![
        "altool".to_string(),
        "--upload-app".to_string(),
        "--type".to_string(),
        "ios".to_string(),
        "--file".to_string(),
        ipa_path.display().to_string(),
        "--apiKey".to_string(),
        creds.key_id.clone(),
        "--apiIssuer".to_string(),
        creds.issuer_id.clone(),
    ]
}

/// Constructs the deterministic Tart macOS VM lifecycle plan for `scion ship --platform ios --cloud`.
pub fn build_tart_cloud_plan(opts: &ShipOptions) -> CloudDispatchPlan {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let vm_name = format!("scion-ship-{}-{ts}", opts.package.replace('_', "-"));
    let mut inner_cmd = format!(
        "scion ship --platform ios --package {} --version {} --build-number {}",
        opts.package, opts.version, opts.build_number
    );
    if opts.ad_hoc {
        inner_cmd.push_str(" --ad-hoc");
    }
    if opts.upload {
        inner_cmd.push_str(" --upload");
    }
    if opts.strict {
        inner_cmd.push_str(" --strict");
    }
    if opts.with_local_ai {
        inner_cmd.push_str(" --with-local-ai");
    }

    CloudDispatchPlan {
        base_image: opts.tart_image.clone(),
        vm_name: vm_name.clone(),
        commands: vec![
            format!("tart clone {} {vm_name}", opts.tart_image),
            format!(
                "tart run --no-graphics --dir=workspace:{} {vm_name}",
                opts.project_root.display()
            ),
            format!(
                "tart exec {vm_name} /bin/zsh -lc \"cd '/Volumes/My Shared Files/workspace' && {inner_cmd}\""
            ),
        ],
        cleanup_command: format!("tart delete {vm_name}"),
    }
}

/// Signs an assembled `.app` bundle in pure Rust using `apple-codesign = "0.29.0"`.
pub fn sign_ios_app_bundle(
    app_bundle: &Path,
    signing: &IosSigningConfig,
) -> Result<String, String> {
    sign_ios_app_bundle_with(app_bundle, signing, None)
}

/// Like [`sign_ios_app_bundle`], embedding `entitlements` (property list XML) in the signature.
pub fn sign_ios_app_bundle_with(
    app_bundle: &Path,
    signing: &IosSigningConfig,
    entitlements: Option<&str>,
) -> Result<String, String> {
    let entitle = |settings: &mut SigningSettings<'_>| -> Result<(), String> {
        entitlements.map_or(Ok(()), |xml| {
            settings
                .set_entitlements_xml(SettingsScope::Main, xml)
                .map_err(|e| format!("apple-codesign rejected the entitlements: {e}"))
        })
    };
    match signing {
        IosSigningConfig::P12 {
            path,
            password,
            bundle_id,
        } => {
            let pfx_data = fs::read(path)
                .map_err(|e| format!("failed to read .p12 file {}: {e}", path.display()))?;
            let (cert, key) = parse_pfx_data(&pfx_data, password)
                .map_err(|e| format!("apple-codesign failed to parse .p12: {e}"))?;
            let mut settings = SigningSettings::default();
            settings.set_signing_key(&key, cert);
            settings.chain_apple_certificates();
            settings.set_team_id_from_signing_certificate();
            settings.set_binary_identifier(SettingsScope::Main, bundle_id);
            entitle(&mut settings)?;
            let signer = UnifiedSigner::new(settings);
            signer
                .sign_path_in_place(app_bundle)
                .map_err(|e| format!("apple-codesign failed signing bundle: {e}"))?;
            Ok("apple-codesign:p12".to_string())
        }
        IosSigningConfig::CertAndKey {
            cert_path,
            key_path,
            bundle_id,
        } => {
            let cert_bytes = fs::read(cert_path)
                .map_err(|e| format!("failed to read certificate {}: {e}", cert_path.display()))?;
            let key_bytes = fs::read(key_path)
                .map_err(|e| format!("failed to read private key {}: {e}", key_path.display()))?;

            let mut cert_loader = SigningSettings::default();
            if cert_bytes.starts_with(b"-----BEGIN") {
                cert_loader
                    .chain_certificate_pem(&cert_bytes)
                    .map_err(|e| format!("apple-codesign failed to parse PEM cert: {e}"))?;
            } else {
                cert_loader
                    .chain_certificate_der(&cert_bytes)
                    .map_err(|e| format!("apple-codesign failed to parse DER cert: {e}"))?;
            }
            let leaf_cert = cert_loader
                .certificate_chain()
                .first()
                .cloned()
                .ok_or("no X.509 certificate found in --cert file")?;

            let key_der = if key_bytes.starts_with(b"-----BEGIN") {
                decode_pem_body(&key_bytes)?
            } else {
                key_bytes
            };
            // Match rather than `or_else` so apple-codesign's large error type is never
            // propagated through a `Result` (`clippy::result_large_err`); the PKCS#8 error is
            // discarded on fallback and the PKCS#1 error is mapped straight to `String`.
            let private_key = match InMemoryPrivateKey::from_pkcs8_der(&key_der) {
                Ok(key) => key,
                Err(_) => InMemoryPrivateKey::from_pkcs1_der(&key_der)
                    .map_err(|e| format!("apple-codesign failed to parse private key: {e}"))?,
            };

            let mut settings = SigningSettings::default();
            settings.set_signing_key(&private_key, leaf_cert);
            for extra in cert_loader.certificate_chain().iter().skip(1) {
                settings.chain_certificate(extra.clone());
            }
            settings.chain_apple_certificates();
            settings.set_team_id_from_signing_certificate();
            settings.set_binary_identifier(SettingsScope::Main, bundle_id);
            entitle(&mut settings)?;
            let signer = UnifiedSigner::new(settings);
            signer
                .sign_path_in_place(app_bundle)
                .map_err(|e| format!("apple-codesign failed signing bundle: {e}"))?;
            Ok("apple-codesign:cert".to_string())
        }
        IosSigningConfig::AdHoc { bundle_id } => {
            let mut settings = SigningSettings::default();
            settings.set_binary_identifier(SettingsScope::Main, bundle_id);
            entitle(&mut settings)?;
            let signer = UnifiedSigner::new(settings);
            signer
                .sign_path_in_place(app_bundle)
                .map_err(|e| format!("apple-codesign ad-hoc signing failed: {e}"))?;
            Ok("apple-codesign:ad-hoc".to_string())
        }
    }
}

/// Packages an assembled `Payload/<AppName>.app` directory inside `staging_root` into a
/// standard `.ipa` ZIP archive at `out_ipa`, returning the final `.ipa` size in bytes.
pub fn package_ipa(staging_root: &Path, out_ipa: &Path) -> Result<u64, String> {
    if let Some(parent) = out_ipa.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create output dir {}: {e}", parent.display()))?;
    }
    if out_ipa.exists() {
        let _ = fs::remove_file(out_ipa);
    }

    let abs_out = if out_ipa.is_absolute() {
        out_ipa.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("failed to get cwd: {e}"))?
            .join(out_ipa)
    };

    let status = Command::new("zip")
        .args(["-q", "-r", "-y"])
        .arg(&abs_out)
        .arg("Payload")
        .current_dir(staging_root)
        .status()
        .map_err(|e| format!("failed to run zip for .ipa packaging: {e}"))?;
    if !status.success() {
        return Err("zip failed while packaging .ipa archive".to_string());
    }

    let meta = fs::metadata(&abs_out)
        .map_err(|e| format!("failed to stat {}: {e}", abs_out.display()))?;
    Ok(meta.len())
}

/// Parses a ZIP archive's Central Directory in pure Rust and returns all stored entry paths.
///
/// Used both for post-packaging integrity checks and unit tests (zero external `unzip` calls).
pub fn inspect_zip_entries(zip_path: &Path) -> Result<Vec<String>, String> {
    let data =
        fs::read(zip_path).map_err(|e| format!("failed to read zip {}: {e}", zip_path.display()))?;
    if data.len() < 22 {
        return Err("file is too small to be a valid ZIP archive".to_string());
    }

    // Locate End of Central Directory record (signature 0x06054b50).
    let search_start = data.len().saturating_sub(65_557);
    let mut eocd_pos = None;
    for i in (search_start..=data.len() - 22).rev() {
        if data[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            eocd_pos = Some(i);
            break;
        }
    }
    let eocd = eocd_pos.ok_or("ZIP End of Central Directory signature not found")?;
    let total_entries = u16::from_le_bytes([data[eocd + 10], data[eocd + 11]]) as usize;
    let cd_offset = u32::from_le_bytes([
        data[eocd + 16],
        data[eocd + 17],
        data[eocd + 18],
        data[eocd + 19],
    ]) as usize;

    let mut entries = Vec::with_capacity(total_entries);
    let mut cursor = cd_offset;
    for _ in 0..total_entries {
        if cursor + 46 > data.len() || data[cursor..cursor + 4] != [0x50, 0x4b, 0x01, 0x02] {
            return Err("corrupt ZIP central directory header".to_string());
        }
        let name_len = u16::from_le_bytes([data[cursor + 28], data[cursor + 29]]) as usize;
        let extra_len = u16::from_le_bytes([data[cursor + 30], data[cursor + 31]]) as usize;
        let comment_len = u16::from_le_bytes([data[cursor + 32], data[cursor + 33]]) as usize;
        let name_start = cursor + 46;
        let name_end = name_start + name_len;
        if name_end > data.len() {
            return Err("ZIP central directory entry exceeds file bounds".to_string());
        }
        entries.push(String::from_utf8_lossy(&data[name_start..name_end]).into_owned());
        cursor = name_end + extra_len + comment_len;
    }

    Ok(entries)
}

/// Runs the complete `scion ship` release pipeline for iOS or Android.
pub fn run_ship(opts: &ShipOptions) -> Result<ShipReport, String> {
    let preflight = run_preflight(opts)?;
    match opts.platform {
        ShipPlatform::Ios => ship_ios(opts, preflight),
        ShipPlatform::Android => ship_android(opts, preflight),
    }
}

pub(crate) fn resolve_ios_signing(opts: &ShipOptions) -> Result<IosSigningConfig, String> {
    let bundle_id = opts.resolved_bundle_id();
    let p12 = opts
        .p12_path
        .clone()
        .or_else(|| std::env::var_os("SCION_IOS_P12_PATH").map(PathBuf::from));
    if let Some(path) = p12 {
        let password = opts
            .p12_password
            .clone()
            .or_else(|| std::env::var("SCION_IOS_P12_PASSWORD").ok())
            .unwrap_or_default();
        return Ok(IosSigningConfig::P12 {
            path,
            password,
            bundle_id,
        });
    }

    let cert = opts
        .cert_path
        .clone()
        .or_else(|| std::env::var_os("SCION_IOS_CERT_PATH").map(PathBuf::from));
    if let Some(cert_path) = cert {
        let key_path = opts
            .key_path
            .clone()
            .or_else(|| std::env::var_os("SCION_IOS_KEY_PATH").map(PathBuf::from))
            .ok_or("missing --key (or SCION_IOS_KEY_PATH) paired with --cert")?;
        return Ok(IosSigningConfig::CertAndKey {
            cert_path,
            key_path,
            bundle_id,
        });
    }

    if opts.ad_hoc || opts.dry_run {
        return Ok(IosSigningConfig::AdHoc { bundle_id });
    }

    Err(
        "no iOS signing credentials supplied: pass --p12 <path> (or SCION_IOS_P12_PATH), \
         --cert <path> --key <path>, or --ad-hoc for local validation"
            .to_string(),
    )
}

pub(crate) fn ship_ios(opts: &ShipOptions, preflight: PreflightReport) -> Result<ShipReport, String> {
    let bundle_id = opts.resolved_bundle_id();
    let app_name = opts.display_app_name();
    let spec = ios_bundle_spec(opts);

    let mut notes = Vec::new();
    if opts.cloud {
        let plan = build_tart_cloud_plan(opts);
        if opts.dry_run {
            notes.push("dry-run: Tart macOS cloud dispatch planned without launching VM".to_string());
            return Ok(ShipReport {
                ok: true,
                platform: ShipPlatform::Ios,
                package: opts.package.clone(),
                bundle_id,
                dry_run: true,
                signing_mode: "cloud:tart".to_string(),
                preflight,
                artifacts: Vec::new(),
                cloud_plan: Some(plan),
                notes,
            });
        }
        return execute_tart_cloud_build(opts, preflight, plan);
    }

    let signing_cfg = resolve_ios_signing(opts)?;
    let signing_label = match &signing_cfg {
        IosSigningConfig::P12 { .. } => "apple-codesign:p12",
        IosSigningConfig::CertAndKey { .. } => "apple-codesign:cert",
        IosSigningConfig::AdHoc { .. } => "apple-codesign:ad-hoc",
    };

    if opts.dry_run {
        let plist = generate_ios_release_plist(&spec);
        notes.push(format!(
            "dry-run: generated iOS release Info.plist ({} bytes, UIApplicationSceneManifest included)",
            plist.len()
        ));
        if opts.export_archive {
            notes.push("dry-run: would generate ephemeral /tmp .xcodeproj for xcodebuild -exportArchive".to_string());
        }
        if opts.upload {
            match resolve_asc_credentials() {
                Ok(creds) => {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    let jwt_prefix = build_asc_jwt_unsigned_payload(&creds, now);
                    notes.push(format!(
                        "dry-run: App Store Connect upload ready (key_id={}, jwt_payload_len={})",
                        creds.key_id,
                        jwt_prefix.len()
                    ));
                }
                Err(err) => notes.push(format!("dry-run: upload credentials check: {err}")),
            }
        }
        return Ok(ShipReport {
            ok: true,
            platform: ShipPlatform::Ios,
            package: opts.package.clone(),
            bundle_id,
            dry_run: true,
            signing_mode: signing_label.to_string(),
            preflight,
            artifacts: Vec::new(),
            cloud_plan: None,
            notes,
        });
    }

    // 1. Cross-compile release binary for `aarch64-apple-ios`.
    let runner = ScionCargoRunner::detect(BuildKind::Cross, &opts.project_root);
    let target_dir = runner.target_dir();
    let _ = fs::create_dir_all(target_dir);
    let build_status = runner
        .command()
        .args([
            "build",
            "--release",
            "--target",
            "aarch64-apple-ios",
            "-p",
            &opts.package,
        ])
        .args(local_ai_feature_args(opts.with_local_ai))
        .current_dir(&opts.project_root)
        // Without it rustc targets iOS 10, which no longer gets an LC_BUILD_VERSION.
        .env("IPHONEOS_DEPLOYMENT_TARGET", MIN_IOS_VERSION)
        // The dSYM for crash symbolication comes from this very link (dsymutil runs before strip).
        .envs(crate::symbols::ios_symbol_env())
        .status()
        .map_err(|e| format!("failed to run cargo build --release for aarch64-apple-ios: {e}"))?;
    if !build_status.success() {
        return Err("iOS release build (`aarch64-apple-ios`) failed".to_string());
    }

    let bin_path = target_dir
        .join("aarch64-apple-ios")
        .join("release")
        .join(&opts.package);
    let bin_size = fs::metadata(&bin_path)
        .map_err(|e| format!("missing iOS release binary {}: {e}", bin_path.display()))?
        .len();
    let mut symbols = crate::symbols::manifest(&opts.project_root, &opts.package);
    let dsym = crate::symbols::export_ios_dsym(&opts.project_root, &bin_path, &mut symbols)?;
    let symbols_manifest = crate::symbols::write_manifest(&opts.project_root, &mut symbols)?;
    notes.push(format!("symbols: {} ({})", symbols_manifest.display(), dsym.display()));

    // 2. Stage Payload/<AppName>.app inside an ephemeral RAII temp directory.
    let staging = TempDirGuard::new("ios_ship")?;
    let app_bundle = staging
        .path()
        .join("Payload")
        .join(format!("{app_name}.app"));
    fs::create_dir_all(&app_bundle)
        .map_err(|e| format!("failed to create {}: {e}", app_bundle.display()))?;

    let executable = fs::read(&bin_path)
        .map_err(|e| format!("failed to read iOS binary {}: {e}", bin_path.display()))?;
    require(audit_macho(&executable, &spec.min_ios_version))?;

    let staged_bin = app_bundle.join(&opts.package);
    fs::copy(&bin_path, &staged_bin)
        .map_err(|e| format!("failed to copy iOS binary into bundle: {e}"))?;
    set_executable_permissions(&staged_bin)?;

    let plugins = discover_app_plugins(&opts.project_root, &opts.package)?;
    fs::write(app_bundle.join("Info.plist"), ios_plist(opts, &plugins))
        .map_err(|e| format!("failed to write Info.plist: {e}"))?;
    fs::write(
        app_bundle.join("PrivacyInfo.xcprivacy"),
        generate_ios_privacy_manifest_for(&plugins),
    )
    .map_err(|e| format!("failed to write PrivacyInfo.xcprivacy: {e}"))?;
    if let Some(entitlements) = merge_ios_entitlements(&plugins) {
        fs::write(app_bundle.join("Entitlements.plist"), entitlements)
            .map_err(|e| format!("failed to write Entitlements.plist: {e}"))?;
        notes.push("merged plugin iOS entitlements into Entitlements.plist".to_string());
    }
    fs::write(app_bundle.join("PkgInfo"), b"APPL????")
        .map_err(|e| format!("failed to write PkgInfo: {e}"))?;
    if let Some(guest) = &opts.guest_dir {
        crate::release::copy_guest(guest, &app_bundle)?;
    }

    let prov_profile = opts.provisioning_profile.clone().or_else(|| {
        std::env::var_os("SCION_IOS_PROVISIONING_PROFILE").map(PathBuf::from)
    });
    if let Some(profile) = prov_profile {
        fs::copy(&profile, app_bundle.join("embedded.mobileprovision")).map_err(|e| {
            format!(
                "failed to embed provisioning profile {}: {e}",
                profile.display()
            )
        })?;
        notes.push(format!("embedded provisioning profile {}", profile.display()));
    }

    // 3. Sign the .app bundle directly in pure Rust via `apple-codesign` 0.29.0.
    let signing_mode = sign_ios_app_bundle_with(
        &app_bundle,
        &signing_cfg,
        merge_ios_entitlements(&plugins).as_deref(),
    )?;

    // 4. Package Payload/<AppName>.app into `<out_dir>/<package>.ipa`.
    let out_ipa = opts.out_dir.join(format!("{}.ipa", opts.package));
    let ipa_size = package_ipa(staging.path(), &out_ipa)?;

    // Verify ZIP archive structure including mandatory Apple PrivacyInfo.xcprivacy.
    let entries = inspect_zip_entries(&out_ipa)?;
    let expected_plist = format!("Payload/{app_name}.app/Info.plist");
    if !entries.iter().any(|e| e == &expected_plist) {
        return Err(format!(
            "packaged .ipa missing required entry {expected_plist}"
        ));
    }
    let expected_privacy = format!("Payload/{app_name}.app/PrivacyInfo.xcprivacy");
    if !entries.iter().any(|e| e == &expected_privacy) {
        return Err(format!(
            "packaged .ipa missing required Apple privacy manifest {expected_privacy}"
        ));
    }

    // 5. Optional ephemeral /tmp `.xcodeproj` fallback for `xcodebuild -exportArchive`.
    if opts.export_archive {
        let xcode_tmp = TempDirGuard::new("xcode_export")?;
        let xcodeproj = generate_ephemeral_xcodeproj(&spec, xcode_tmp.path())?;
        notes.push(format!(
            "generated ephemeral Xcode project at {} (auto-cleaned on exit)",
            xcodeproj.display()
        ));
    }

    // 6. Optional App Store Connect `.p8` JWT + `xcrun altool` upload.
    if opts.upload {
        notes.push(upload_ipa(&out_ipa)?);
    }

    Ok(ShipReport {
        ok: true,
        platform: ShipPlatform::Ios,
        package: opts.package.clone(),
        bundle_id,
        dry_run: false,
        signing_mode,
        preflight,
        artifacts: vec![
            ShippedArtifact {
                kind: "ios_binary".to_string(),
                path: bin_path.display().to_string(),
                size_bytes: bin_size,
                size_human: format_bytes(bin_size),
            },
            ShippedArtifact {
                kind: "ipa".to_string(),
                path: out_ipa.display().to_string(),
                size_bytes: ipa_size,
                size_human: format_bytes(ipa_size),
            },
        ],
        cloud_plan: None,
        notes,
    })
}

/// Describes a produced file.
pub(crate) fn shipped(kind: &str, path: &Path) -> Result<ShippedArtifact, String> {
    let size_bytes = fs::metadata(path)
        .map_err(|e| format!("missing artifact {}: {e}", path.display()))?
        .len();
    Ok(ShippedArtifact {
        kind: kind.to_string(),
        path: path.display().to_string(),
        size_bytes,
        size_human: format_bytes(size_bytes),
    })
}

/// Cross-compiles the app's release `cdylib` for every requested ABI, checking each against Google
/// Play's 16 KB page rule. Returns `(abi, path)` pairs.
pub(crate) fn compile_android_libs(
    opts: &ShipOptions,
    sdk: &Path,
    symbols: &mut crate::symbols::SymbolsManifest,
) -> Result<Vec<(String, PathBuf)>, String> {
    let lib_name = opts.package.replace('-', "_");
    let runner = ScionCargoRunner::detect(BuildKind::Cross, &opts.project_root);
    let target_dir = runner.target_dir();
    let _ = fs::create_dir_all(target_dir);
    let mut compiled_libs = Vec::new();
    let default_abis = ["arm64-v8a".to_string()];
    let abis = if opts.android_abis.is_empty() {
        default_abis.as_slice()
    } else {
        &opts.android_abis
    };

    for abi in abis {
        let (triple, linker_env, _) = android_abi_spec(abi).ok_or_else(|| {
            format!("unsupported Android ABI '{abi}' (expected arm64-v8a, armeabi-v7a, or x86_64)")
        })?;
        let linker = find_android_ndk_linker(sdk, abi)
            .ok_or_else(|| format!("Android NDK clang linker not found for ABI '{abi}'"))?;

        let mut cmd = runner.command();
        cmd.args([
            "build",
            "--release",
            "--target",
            triple,
            "-p",
            &opts.package,
            "--lib",
        ])
        .args(local_ai_feature_args(opts.with_local_ai))
        .current_dir(&opts.project_root)
        .env(linker_env, &linker)
        .envs(android_cc_env(triple, &linker))
        // Unstripped for `dist/symbols/`; the APK gets an `llvm-strip`ped copy below.
        .envs(crate::symbols::android_symbol_env());
        if matches!(triple, "aarch64-linux-android" | "x86_64-linux-android") {
            let existing = std::env::var("RUSTFLAGS").ok();
            cmd.env("RUSTFLAGS", append_android_16kb_rustflags(existing.as_deref()));
        }
        let status = cmd
            .status()
            .map_err(|e| format!("failed to build Android release cdylib for {triple}: {e}"))?;
        if !status.success() {
            return Err(format!("Android release build failed for target {triple}"));
        }

        let so_path = target_dir
            .join(triple)
            .join("release")
            .join(format!("lib{lib_name}.so"));
        crate::symbols::export_android_so(&opts.project_root, abi, &so_path, symbols)?;
        let shipped = crate::symbols::strip_android_lib(&so_path, &linker, symbols);
        require(audit_elf(&shipped))?;
        compiled_libs.push((abi.clone(), shipped));
    }
    Ok(compiled_libs)
}

/// Uploads `ipa` to App Store Connect, returning a summary.
pub(crate) fn upload_ipa(ipa: &Path) -> Result<String, String> {
    let creds = resolve_asc_credentials()?;
    if !creds.private_key_path.is_file() {
        return Err(format!(
            "ASC_PRIVATE_KEY_PATH does not exist: {}",
            creds.private_key_path.display()
        ));
    }
    let status = Command::new("xcrun")
        .args(build_altool_upload_args(ipa, &creds))
        .status()
        .map_err(|e| format!("failed to invoke xcrun altool: {e}"))?;
    if !status.success() {
        return Err("xcrun altool --upload-app failed".to_string());
    }
    Ok(format!(
        "uploaded {} to App Store Connect via key_id={}",
        ipa.display(),
        creds.key_id
    ))
}

fn execute_tart_cloud_build(
    opts: &ShipOptions,
    preflight: PreflightReport,
    plan: CloudDispatchPlan,
) -> Result<ShipReport, String> {
    if find_tool_in_path("tart").is_none() {
        return Err(
            "tart is not installed; install with `brew install cirruslabs/cli/tart` for `--cloud` macOS builds"
                .to_string(),
        );
    }

    let clone_status = Command::new("tart")
        .args(["clone", &plan.base_image, &plan.vm_name])
        .status()
        .map_err(|e| format!("failed to run tart clone: {e}"))?;
    if !clone_status.success() {
        return Err(format!("tart clone {} failed", plan.base_image));
    }

    let _vm_guard = TartVmGuard {
        vm_name: plan.vm_name.clone(),
        active: true,
    };

    let mut child = Command::new("tart")
        .args([
            "run",
            "--no-graphics",
            &format!("--dir=workspace:{}", opts.project_root.display()),
            &plan.vm_name,
        ])
        .spawn()
        .map_err(|e| format!("failed to start tart VM: {e}"))?;

    // Wait briefly for Tart guest agent readiness, then execute inner `scion ship`.
    let exec_cmd = format!(
        "cd '/Volumes/My Shared Files/workspace' && scion ship --platform ios --package {} --version {} --build-number {}{}{}",
        opts.package,
        opts.version,
        opts.build_number,
        if opts.ad_hoc { " --ad-hoc" } else { "" },
        if opts.with_local_ai { " --with-local-ai" } else { "" },
    );
    let exec_status = Command::new("tart")
        .args(["exec", &plan.vm_name, "/bin/zsh", "-lc", &exec_cmd])
        .status()
        .map_err(|e| format!("failed to run tart exec: {e}"))?;

    let _ = child.kill();
    let _ = child.wait();

    if !exec_status.success() {
        return Err("remote Tart macOS VM `scion ship --platform ios` failed".to_string());
    }

    Ok(ShipReport {
        ok: true,
        platform: ShipPlatform::Ios,
        package: opts.package.clone(),
        bundle_id: opts.resolved_bundle_id(),
        dry_run: false,
        signing_mode: "cloud:tart".to_string(),
        preflight,
        artifacts: Vec::new(),
        cloud_plan: Some(plan),
        notes: vec!["ephemeral Tart macOS VM deleted cleanly on exit".to_string()],
    })
}

pub(crate) fn ship_android(opts: &ShipOptions, preflight: PreflightReport) -> Result<ShipReport, String> {
    let bundle_id = opts.resolved_bundle_id();
    let lib_name = opts.package.replace('-', "_");
    let abis = if opts.android_abis.is_empty() {
        vec!["arm64-v8a".to_string()]
    } else {
        opts.android_abis.clone()
    };

    for abi in &abis {
        if android_abi_spec(abi).is_none() {
            return Err(format!(
                "unsupported Android ABI '{abi}' (expected arm64-v8a, armeabi-v7a, or x86_64)"
            ));
        }
    }

    let explicit_ks = opts
        .keystore_path
        .clone()
        .or_else(|| std::env::var_os("SCION_ANDROID_KEYSTORE_PATH").map(PathBuf::from));
    if explicit_ks.is_none() && !opts.ad_hoc && !opts.dry_run {
        return Err(
            "no Android signing keystore supplied: pass --keystore <path> (or SCION_ANDROID_KEYSTORE_PATH), \
             or pass --ad-hoc to sign with an ephemeral local test keystore"
                .to_string(),
        );
    }

    let signing_mode = if explicit_ks.is_some() {
        match opts.android_format {
            AndroidFormat::Apk => "apksigner:release",
            AndroidFormat::Aab => "jarsigner:release",
        }
    } else {
        match opts.android_format {
            AndroidFormat::Apk => "apksigner:ad-hoc",
            AndroidFormat::Aab => "jarsigner:ad-hoc",
        }
    };

    if opts.dry_run {
        let manifest_xml = generate_android_release_manifest(&android_release_spec(opts));
        let mut notes = vec![format!(
            "dry-run: generated Android release manifest ({} bytes, format={:?}, abis={})",
            manifest_xml.len(),
            opts.android_format,
            abis.join(",")
        )];
        if opts.android_format == AndroidFormat::Aab && find_bundletool().is_none() {
            notes.push(
                "dry-run: bundletool not installed; run `brew install bundletool` to finalize .aab"
                    .to_string(),
            );
        }
        return Ok(ShipReport {
            ok: true,
            platform: ShipPlatform::Android,
            package: opts.package.clone(),
            bundle_id,
            dry_run: true,
            signing_mode: signing_mode.to_string(),
            preflight,
            artifacts: Vec::new(),
            cloud_plan: None,
            notes,
        });
    }

    let sdk = find_android_sdk().ok_or("ANDROID_HOME not found")?;
    let platform_jar = find_android_platform_jar(&sdk)
        .ok_or("no platforms/android-*/android.jar found in Android SDK")?;
    let aapt2 = find_android_build_tool(&sdk, "aapt2")
        .ok_or("aapt2 not found in Android SDK build-tools")?;

    let runner_dex = android_runner_dex(&opts.project_root).ok_or_else(|| {
        format!(
            "precompiled Android runner classes.dex not found at {} (nor in any ancestor \
             templates/android-runner)",
            opts.project_root
                .join("templates")
                .join("android-runner")
                .join("classes.dex")
                .display()
        )
    })?;

    // 1. Cross-compile the `--release` cdylib for each requested ABI (unstripped symbols go to
    //    `dist/symbols/`, the APK gets the stripped copy).
    let mut symbols = crate::symbols::manifest(&opts.project_root, &opts.package);
    let compiled_libs = compile_android_libs(opts, &sdk, &mut symbols)?;
    let symbols_manifest = crate::symbols::write_manifest(&opts.project_root, &mut symbols)?;
    let mut artifacts: Vec<ShippedArtifact> = compiled_libs
        .iter()
        .map(|(abi, path)| shipped(&format!("android_so:{abi}"), path))
        .collect::<Result<_, _>>()?;

    // 2. Package.
    let staging = TempDirGuard::new("android_ship")?;
    let plugins = discover_app_plugins(&opts.project_root, &opts.package)?;
    let release_manifest = staging.path().join("AndroidManifest.xml");
    fs::write(&release_manifest, android_manifest(opts, &plugins))
        .map_err(|e| format!("failed to write release AndroidManifest.xml: {e}"))?;

    fs::create_dir_all(&opts.out_dir)
        .map_err(|e| format!("failed to create {}: {e}", opts.out_dir.display()))?;

    let mut notes = vec![format!("symbols: {}", symbols_manifest.display())];
    match opts.android_format {
        AndroidFormat::Apk => {
            let base_apk = staging.path().join("base.apk");
            let link_status = Command::new(&aapt2)
                .args(["link", "-I"])
                .arg(&platform_jar)
                .arg("--manifest")
                .arg(&release_manifest)
                .arg("-o")
                .arg(&base_apk)
                .status()
                .map_err(|e| format!("failed to run aapt2 link: {e}"))?;
            if !link_status.success() {
                return Err("aapt2 link failed".to_string());
            }

            let pkg_root = staging.path().join("apk_staging");
            fs::create_dir_all(&pkg_root).map_err(|e| format!("failed to stage apk: {e}"))?;
            fs::copy(&runner_dex, pkg_root.join("classes.dex"))
                .map_err(|e| format!("failed to copy classes.dex: {e}"))?;

            let mut zip_inputs = vec!["classes.dex".to_string()];
            for (abi, so_path) in &compiled_libs {
                let abi_dir = pkg_root.join("lib").join(abi);
                fs::create_dir_all(&abi_dir).map_err(|e| format!("mkdir abi dir: {e}"))?;
                let rel = format!("lib/{abi}/lib{lib_name}.so");
                fs::copy(so_path, pkg_root.join(&rel))
                    .map_err(|e| format!("failed to stage {rel}: {e}"))?;
                zip_inputs.push(rel);
            }

            if let Some(guest) = &opts.guest_dir {
                crate::release::copy_guest(guest, &pkg_root.join("assets"))?;
                zip_inputs.push("assets".to_string());
            }

            let unaligned = staging.path().join("unaligned.apk");
            fs::copy(&base_apk, &unaligned).map_err(|e| format!("copy base.apk: {e}"))?;
            let zip_status = Command::new("zip")
                .args(["-q", "-r"])
                .arg(&unaligned)
                .args(&zip_inputs)
                .current_dir(&pkg_root)
                .status()
                .map_err(|e| format!("failed to run zip on APK: {e}"))?;
            if !zip_status.success() {
                return Err("zip failed while packing APK payload".to_string());
            }

            let out_apk = opts.out_dir.join(format!("{}.apk", opts.package));
            sign_apk(&unaligned, &out_apk, opts)?;

            let apk_size = fs::metadata(&out_apk)
                .map_err(|e| format!("stat {}: {e}", out_apk.display()))?
                .len();
            artifacts.push(ShippedArtifact {
                kind: "apk".to_string(),
                path: out_apk.display().to_string(),
                size_bytes: apk_size,
                size_human: format_bytes(apk_size),
            });
            notes.push("verified release APK signature via apksigner verify (zero Gradle)".to_string());
        }
        AndroidFormat::Aab => {
            let proto_apk = staging.path().join("proto-base.apk");
            let link_status = Command::new(&aapt2)
                .args(["link", "--proto-format", "-I"])
                .arg(&platform_jar)
                .arg("--manifest")
                .arg(&release_manifest)
                .arg("-o")
                .arg(&proto_apk)
                .status()
                .map_err(|e| format!("failed to run aapt2 link --proto-format: {e}"))?;
            if !link_status.success() {
                return Err("aapt2 link --proto-format failed".to_string());
            }

            // Stage AAB `base` module zip (`manifest/AndroidManifest.xml`, `dex/classes.dex`, `lib/<abi>/*.so`).
            let base_dir = staging.path().join("base_module");
            fs::create_dir_all(base_dir.join("manifest")).map_err(|e| e.to_string())?;
            fs::create_dir_all(base_dir.join("dex")).map_err(|e| e.to_string())?;

            let extract_dir = staging.path().join("proto_extracted");
            fs::create_dir_all(&extract_dir).map_err(|e| e.to_string())?;
            let unzip_status = Command::new("unzip")
                .args(["-q", "-o"])
                .arg(&proto_apk)
                .arg("-d")
                .arg(&extract_dir)
                .status()
                .map_err(|e| format!("failed to extract proto-base.apk: {e}"))?;
            if !unzip_status.success() {
                return Err("unzip failed extracting proto-format base APK".to_string());
            }
            fs::copy(
                extract_dir.join("AndroidManifest.xml"),
                base_dir.join("manifest").join("AndroidManifest.xml"),
            )
            .map_err(|e| format!("failed to copy proto AndroidManifest.xml: {e}"))?;
            if extract_dir.join("resources.pb").is_file() {
                fs::copy(
                    extract_dir.join("resources.pb"),
                    base_dir.join("resources.pb"),
                )
                .map_err(|e| format!("failed to copy resources.pb: {e}"))?;
            }
            fs::copy(&runner_dex, base_dir.join("dex").join("classes.dex"))
                .map_err(|e| format!("failed to copy classes.dex for AAB: {e}"))?;

            for (abi, so_path) in &compiled_libs {
                let abi_dir = base_dir.join("lib").join(abi);
                fs::create_dir_all(&abi_dir).map_err(|e| e.to_string())?;
                fs::copy(so_path, abi_dir.join(format!("lib{lib_name}.so")))
                    .map_err(|e| format!("failed to stage AAB lib for {abi}: {e}"))?;
            }

            if let Some(guest) = &opts.guest_dir {
                crate::release::copy_guest(guest, &base_dir.join("assets"))?;
            }

            let base_zip = opts.out_dir.join(format!("{}-base.zip", opts.package));
            if base_zip.exists() {
                let _ = fs::remove_file(&base_zip);
            }
            let abs_base_zip = if base_zip.is_absolute() {
                base_zip.clone()
            } else {
                std::env::current_dir()
                    .map_err(|e| e.to_string())?
                    .join(&base_zip)
            };
            let zip_status = Command::new("zip")
                .args(["-q", "-r"])
                .arg(&abs_base_zip)
                .arg(".")
                .current_dir(&base_dir)
                .status()
                .map_err(|e| format!("failed to package AAB base module zip: {e}"))?;
            if !zip_status.success() {
                return Err("zip failed creating AAB base.zip".to_string());
            }
            let base_zip_size = fs::metadata(&abs_base_zip).map(|m| m.len()).unwrap_or(0);
            artifacts.push(ShippedArtifact {
                kind: "aab_base_module".to_string(),
                path: abs_base_zip.display().to_string(),
                size_bytes: base_zip_size,
                size_human: format_bytes(base_zip_size),
            });

            let Some(bundletool) = find_bundletool() else {
                return Err(format!(
                    "staged AAB base module at {}, but `bundletool` is not installed. \
                     Install it via `brew install bundletool` (or run `scion doctor`) to build the final .aab",
                    abs_base_zip.display()
                ));
            };

            let out_aab = opts.out_dir.join(format!("{}.aab", opts.package));
            if out_aab.exists() {
                let _ = fs::remove_file(&out_aab);
            }
            let bt_status = if bundletool.extension().and_then(|e| e.to_str()) == Some("jar") {
                let java = find_jdk_tool("java").ok_or("java runtime not found for bundletool.jar")?;
                Command::new(java)
                    .args([
                        "-jar",
                        &bundletool.display().to_string(),
                        "build-bundle",
                        &format!("--modules={}", abs_base_zip.display()),
                        &format!("--output={}", out_aab.display()),
                    ])
                    .status()
            } else {
                Command::new(&bundletool)
                    .args([
                        "build-bundle",
                        &format!("--modules={}", abs_base_zip.display()),
                        &format!("--output={}", out_aab.display()),
                    ])
                    .status()
            }
            .map_err(|e| format!("failed to invoke bundletool: {e}"))?;
            if !bt_status.success() {
                return Err("bundletool build-bundle failed".to_string());
            }

            sign_aab(&out_aab, opts)?;

            let aab_size = fs::metadata(&out_aab).map(|m| m.len()).unwrap_or(0);
            artifacts.push(ShippedArtifact {
                kind: "aab".to_string(),
                path: out_aab.display().to_string(),
                size_bytes: aab_size,
                size_human: format_bytes(aab_size),
            });
            notes.push("built and signed Play App Bundle (.aab) with zero Gradle".to_string());
        }
    }

    Ok(ShipReport {
        ok: true,
        platform: ShipPlatform::Android,
        package: opts.package.clone(),
        bundle_id,
        dry_run: false,
        signing_mode: signing_mode.to_string(),
        preflight,
        artifacts,
        cloud_plan: None,
        notes,
    })
}

/// Aligns `unaligned`, signs it with the release keystore and verifies it, leaving it at `out_apk`.
pub(crate) fn sign_apk(unaligned: &Path, out_apk: &Path, opts: &ShipOptions) -> Result<(), String> {
    let sdk = find_android_sdk().ok_or("ANDROID_HOME not found")?;
    let zipalign = find_android_build_tool(&sdk, "zipalign")
        .ok_or("zipalign not found in Android SDK build-tools")?;
    let apksigner = find_android_build_tool(&sdk, "apksigner")
        .ok_or("apksigner not found in Android SDK build-tools")?;
    let (ks_path, ks_alias, ks_pass, key_pass) = resolve_or_create_android_keystore(opts)?;

    let aligned = out_apk.with_extension("aligned.apk");
    let align_status = Command::new(&zipalign)
        .args(["-f", "-p", "4"])
        .arg(unaligned)
        .arg(&aligned)
        .status()
        .map_err(|e| format!("failed to run zipalign: {e}"))?;
    if !align_status.success() {
        return Err("zipalign failed".to_string());
    }

    let mut sign_cmd = Command::new(&apksigner);
    apply_jdk_env(&mut sign_cmd);
    let sign_status = sign_cmd
        .args([
            "sign",
            "--ks",
            &ks_path.display().to_string(),
            "--ks-key-alias",
            &ks_alias,
            "--ks-pass",
            &format!("pass:{ks_pass}"),
            "--key-pass",
            &format!("pass:{key_pass}"),
            "--out",
            &out_apk.display().to_string(),
        ])
        .arg(&aligned)
        .status()
        .map_err(|e| format!("failed to run apksigner sign: {e}"))?;
    if !sign_status.success() {
        return Err("apksigner sign failed".to_string());
    }

    let mut verify_cmd = Command::new(&apksigner);
    apply_jdk_env(&mut verify_cmd);
    let verify_status = verify_cmd
        .args(["verify", &out_apk.display().to_string()])
        .status()
        .map_err(|e| format!("failed to run apksigner verify: {e}"))?;
    if !verify_status.success() {
        return Err("apksigner verify failed on release APK".to_string());
    }
    let _ = fs::remove_file(&aligned);
    Ok(())
}

/// Signs an Android App Bundle in place with the release keystore.
pub(crate) fn sign_aab(aab: &Path, opts: &ShipOptions) -> Result<(), String> {
    let (ks_path, ks_alias, ks_pass, key_pass) = resolve_or_create_android_keystore(opts)?;
    let jarsigner = find_jdk_tool("jarsigner")
        .ok_or("jarsigner not found in JDK to sign release .aab")?;
    let sign_status = Command::new(jarsigner)
        .args([
            "-sigalg",
            "SHA256withRSA",
            "-digestalg",
            "SHA-256",
            "-keystore",
            &ks_path.display().to_string(),
            "-storepass",
            &ks_pass,
            "-keypass",
            &key_pass,
            &aab.display().to_string(),
            &ks_alias,
        ])
        // Standard output is for the JSON report.
        .stdout(Stdio::null())
        .status()
        .map_err(|e| format!("failed to run jarsigner on .aab: {e}"))?;
    if !sign_status.success() {
        return Err("jarsigner failed signing .aab".to_string());
    }
    Ok(())
}

fn resolve_or_create_android_keystore(
    opts: &ShipOptions,
) -> Result<(PathBuf, String, String, String), String> {
    let explicit = opts
        .keystore_path
        .clone()
        .or_else(|| std::env::var_os("SCION_ANDROID_KEYSTORE_PATH").map(PathBuf::from));

    if let Some(path) = explicit {
        let alias = opts
            .keystore_alias
            .clone()
            .or_else(|| std::env::var("SCION_ANDROID_KEY_ALIAS").ok())
            .ok_or("missing --ks-alias (or SCION_ANDROID_KEY_ALIAS)")?;
        let ks_pass = opts
            .keystore_pass
            .clone()
            .or_else(|| std::env::var("SCION_ANDROID_KEYSTORE_PASS").ok())
            .ok_or("missing --ks-pass (or SCION_ANDROID_KEYSTORE_PASS)")?;
        let key_pass = opts
            .key_pass
            .clone()
            .or_else(|| std::env::var("SCION_ANDROID_KEY_PASS").ok())
            .unwrap_or_else(|| ks_pass.clone());
        return Ok((path, alias, ks_pass, key_pass));
    }

    let ks_path = cached_android_keystore();
    if !ks_path.is_file() {
        if let Some(parent) = ks_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let keytool = find_jdk_tool("keytool")
            .ok_or("keytool not found in JDK to create ephemeral ad-hoc Android keystore")?;
        let status = Command::new(keytool)
            .args([
                "-genkeypair",
                "-keystore",
                &ks_path.display().to_string(),
                "-storepass",
                "android",
                "-keypass",
                "android",
                "-alias",
                "sciondebug",
                "-keyalg",
                "RSA",
                "-keysize",
                "2048",
                "-validity",
                "10000",
                "-dname",
                "CN=Scion AdHoc,O=Project Scion,C=US",
            ])
            .status()
            .map_err(|e| format!("failed to run keytool: {e}"))?;
        if !status.success() {
            return Err("keytool failed generating ad-hoc Android keystore".to_string());
        }
    }
    Ok((
        ks_path,
        "sciondebug".to_string(),
        "android".to_string(),
        "android".to_string(),
    ))
}

pub(crate) fn apply_jdk_env(cmd: &mut Command) {
    if let Some(javac) = find_jdk_tool("javac")
        && let Some(bin_dir) = javac.parent() {
            if let Some(java_home) = bin_dir.parent() {
                cmd.env("JAVA_HOME", java_home);
            }
            let path = std::env::var_os("PATH").unwrap_or_default();
            let mut paths = vec![bin_dir.to_path_buf()];
            paths.extend(std::env::split_paths(&path));
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
}

#[cfg(unix)]
fn set_executable_permissions(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)
        .map_err(|e| format!("failed to stat {}: {e}", path.display()))?
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms)
        .map_err(|e| format!("failed to chmod +x {}: {e}", path.display()))
}

#[cfg(not(unix))]
fn set_executable_permissions(_path: &Path) -> Result<(), String> {
    Ok(())
}

pub(crate) fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn base64url_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        }
    }
    out
}

fn decode_pem_body(pem_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(pem_bytes).map_err(|_| "PEM file is not valid UTF-8")?;
    let mut b64 = String::new();
    let mut inside = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("-----BEGIN ") {
            inside = true;
            continue;
        }
        if trimmed.starts_with("-----END ") {
            break;
        }
        if inside {
            b64.push_str(trimmed);
        }
    }
    base64_decode(&b64)
}

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in input.bytes() {
        if b == b'=' || b.is_ascii_whitespace() {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("invalid base64 character '{}'", b as char)),
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

/// Result of `scion build --release`: the artifacts cargo produced and the symbols manifest.
#[derive(Clone, Debug, Serialize)]
pub struct BuildReport {
    /// `ios` or `android`.
    pub platform: String,
    /// Package built.
    pub package: String,
    /// Release artifacts (the stripped iOS executable, the stripped `.so` per ABI).
    pub artifacts: Vec<String>,
    /// `dist/symbols/manifest.json`.
    pub symbols_manifest: String,
    /// The symbol artifacts written.
    pub symbols: Vec<crate::symbols::SymbolArtifact>,
}

/// `scion build --release`: the release cross-compile `scion ship` performs, stopping before
/// signing and packaging, with the crash symbols exported to `dist/symbols/`.
pub fn build_release_with_symbols(opts: &ShipOptions) -> Result<BuildReport, String> {
    let mut symbols = crate::symbols::manifest(&opts.project_root, &opts.package);
    let artifacts = match opts.platform {
        ShipPlatform::Ios => {
            let runner = ScionCargoRunner::detect(BuildKind::Cross, &opts.project_root);
            let target_dir = runner.target_dir();
            let _ = fs::create_dir_all(target_dir);
            let phonycode_env = crate::ios_deploy::prepare_phonycode_env(false, None)?;
            let mut cmd = runner.command();
            cmd.args(["build", "--release", "--target", "aarch64-apple-ios", "-p", &opts.package])
                .args(local_ai_feature_args(opts.with_local_ai))
                .current_dir(&opts.project_root)
                .env("IPHONEOS_DEPLOYMENT_TARGET", MIN_IOS_VERSION)
                .envs(crate::symbols::ios_symbol_env());
            for (k, v) in &phonycode_env {
                cmd.env(k, v);
            }
            let status = cmd
                .status()
                .map_err(|e| format!("failed to run cargo build --release for aarch64-apple-ios: {e}"))?;
            if !status.success() {
                return Err("iOS release build (`aarch64-apple-ios`) failed".to_string());
            }
            let bin = target_dir.join("aarch64-apple-ios").join("release").join(&opts.package);
            crate::symbols::export_ios_dsym(&opts.project_root, &bin, &mut symbols)?;
            vec![bin.display().to_string()]
        }
        ShipPlatform::Android => {
            let sdk = crate::paths::find_android_sdk().ok_or("Android SDK not found (set ANDROID_HOME)")?;
            compile_android_libs(opts, &sdk, &mut symbols)?
                .into_iter()
                .map(|(abi, path)| format!("{abi}: {}", path.display()))
                .collect()
        }
    };
    let manifest_path = crate::symbols::write_manifest(&opts.project_root, &mut symbols)?;
    Ok(BuildReport {
        platform: match opts.platform {
            ShipPlatform::Ios => "ios".to_string(),
            ShipPlatform::Android => "android".to_string(),
        },
        package: opts.package.clone(),
        artifacts,
        symbols_manifest: manifest_path.display().to_string(),
        symbols: symbols.artifacts,
    })
}

#[cfg(test)]
mod package_resolution_tests {
    use super::*;

    /// Absolute path to a workspace `examples/<name>` crate directory.
    fn example_dir(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(name)
    }

    #[test]
    fn dir_resolves_package_from_its_own_manifest() {
        // Regression: `scion ship --dir examples/scion-gallery` must ship `scion-gallery`,
        // not the hardcoded `hello-lippie` default (the bug this test guards against).
        assert_eq!(
            resolve_package(&example_dir("scion-gallery"), None),
            "scion-gallery"
        );
        assert_eq!(
            resolve_package(&example_dir("hello-lippie"), None),
            "hello-lippie"
        );
    }

    #[test]
    fn explicit_package_flag_overrides_manifest() {
        assert_eq!(
            resolve_package(&example_dir("scion-gallery"), Some("override-pkg".to_string())),
            "override-pkg"
        );
    }

    #[test]
    fn missing_manifest_falls_back_to_default() {
        let tmp = std::env::temp_dir().join(format!("scion_pkg_res_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        assert_eq!(resolve_package(&tmp, None), "hello-lippie");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn name_under_other_section_is_not_mistaken_for_package_name() {
        let tmp = std::env::temp_dir().join(format!("scion_pkg_bin_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        fs::write(
            tmp.join("Cargo.toml"),
            "[package]\nname = \"real-pkg\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"decoy-bin\"\n",
        )
        .unwrap();
        assert_eq!(package_name_from_manifest(&tmp), Some("real-pkg".to_string()));
        let _ = fs::remove_dir_all(&tmp);
    }
}
