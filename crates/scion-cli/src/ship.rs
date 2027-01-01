//! `scion ship` — Release pre-flight gate, pure-Rust iOS `.ipa` signing (`apple-codesign`),
//! ephemeral Tart macOS `--cloud` dispatch, App Store Connect upload scaffolding, and
//! zero-Gradle Android `.apk`/`.aab` release packaging.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use apple_codesign::cryptography::{InMemoryPrivateKey, parse_pfx_data};
use apple_codesign::{SettingsScope, SigningSettings, UnifiedSigner};
use serde::Serialize;

use crate::android_adapters::{self, Archives};
use crate::android_package::{ApkContents, assemble_apk, link_manifest};
use crate::app_icon::{ANDROID_BACKUP, ANDROID_EXTRACTION, ANDROID_ICON, ANDROID_THEME, SPLASH_COLOUR};
use crate::app_identity::{AppIdentity, Splash};
use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::release_audit::AuditedBinary;
use crate::build_lock;
use crate::check::{CheckReport, GateStatus, run_check};
use crate::paths::{
    android_abi_spec, android_cc_env, cached_android_keystore,
    find_android_sdk, find_jdk_tool,
    find_tool_in_path,
};
use crate::doctor::{DoctorCheck, run_toolchain_checks};
use crate::release::BuildStage;
use crate::signing::{SigningReport, SigningState, secret};
use crate::plugin::{
    PluginManifest, discover_app_plugins, merge_android_manifest, merge_ios_entitlements,
    merge_ios_plist,
};
use crate::store_audit::{
    Audit, audit_android_manifest, audit_elf, audit_entitlements, audit_info_plist, audit_macho,
    audit_privacy_manifest, find_native_libraries, parse_version, required_privacy_apis,
};
pub(crate) use crate::store_audit::MIN_IOS_VERSION;
use crate::verify::{audit_hello_lippie, run_verify_project};
use crate::xcode::shell_quote;

/// Linker flag enforcing Google Play's mandatory 16 KB ELF `PT_LOAD` page alignment on
/// `aarch64-linux-android` shared libraries.
pub const ANDROID_16KB_LINK_FLAG: &str = "-C link-arg=-Wl,-z,max-page-size=16384";

/// Minimum required `p_align` value (16 KiB) for `aarch64-linux-android` ELF `PT_LOAD` segments.
pub const ANDROID_MIN_PAGE_ALIGN: u64 = 16_384;
/// `PT_GNU_RELRO`: the segment the dynamic linker makes read-only after relocation.
const PT_GNU_RELRO: u32 = 0x6474_e552;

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
    // (p_vaddr, p_vaddr + p_memsz) of every PT_LOAD and PT_GNU_RELRO, for the second half of the rule.
    let mut loads: Vec<(u64, u64)> = Vec::new();
    let mut relros: Vec<(usize, u64, u64)> = Vec::new();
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
            let (vaddr, memsz) = (read_u64(off + 16), read_u64(off + 40));
            loads.push((vaddr, vaddr.saturating_add(memsz)));
        } else if p_type == PT_GNU_RELRO {
            let (vaddr, memsz) = (read_u64(off + 16), read_u64(off + 40));
            relros.push((idx, vaddr, vaddr.saturating_add(memsz)));
        }
    }

    if load_alignments.is_empty() {
        return Err("ELF binary contains zero PT_LOAD program headers".to_string());
    }

    // The other half of Google's 16 KB rule: the read-only-after-relocation region must end on a page
    // boundary, or run to the end of the load segment that holds it. Otherwise the dynamic linker on a
    // 16 KB device cannot protect it and the app crashes at load. Aligned load segments alone, which is
    // all the loop above checks, do not establish this.
    for (idx, start, end) in relros {
        let fills_its_load = loads.iter().any(|&(lo, hi)| lo <= start && start < hi && end == hi);
        if end % ANDROID_MIN_PAGE_ALIGN != 0 && !fills_its_load {
            return Err(format!(
                "Android 16 KB compliance violation: ELF PT_GNU_RELRO segment #{idx} ends at {end:#x}, which is \
                 neither a multiple of {ANDROID_MIN_PAGE_ALIGN} nor the end of its PT_LOAD segment; rebuild with \
                 `{ANDROID_16KB_LINK_FLAG}` (and `-Wl,-z,common-page-size=16384` on NDK r27 or older)"
            ));
        }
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
    /// Treat a non-minimal release profile as a hard error. The dependency audit no longer reads
    /// this: a store stage blocks on its findings regardless (see [`AuditPolicy`]).
    pub strict: bool,
    /// Allow ad-hoc iOS signing (`apple-codesign` ad-hoc) or ephemeral debug Android keystore.
    pub ad_hoc: bool,
    /// Skip `cargo check` inside `scion check` (useful for fast offline static pre-flight tests).
    pub static_check_only: bool,
    /// iOS: dispatch build to an ephemeral Tart macOS VM (`tart clone/run/exec/delete`).
    pub cloud: bool,
    /// iOS: the Tart image that `--cloud` builds in, with its digest: `name@sha256:..`. There is no default: a tag can name
    /// another image tomorrow, and whatever is in it builds the app.
    pub tart_image: String,
    /// iOS: path to `.p12` signing identity (fallback: `SCION_IOS_P12_PATH`).
    pub p12_path: Option<PathBuf>,
    /// iOS: password for `.p12` (fallback: `SCION_IOS_P12_PASSWORD`).
    pub p12_password: Option<scion_core::Redacted<String>>,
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
    /// Lets `xcodebuild` change the Apple developer account while it builds: with
    /// `-allowProvisioningUpdates` Xcode may register the bundle id, create certificates and create
    /// or renew provisioning profiles. That is an account change, so it happens only when asked for
    /// with `--allow-provisioning-updates`; a build that needs it and was not given it fails in Xcode
    /// with a provisioning error rather than quietly editing the account.
    pub allow_provisioning_updates: bool,
    /// Android: output format (`apk` or `aab`).
    pub android_format: AndroidFormat,
    /// Android: list of ABIs to compile (default `["arm64-v8a"]`).
    pub android_abis: Vec<String>,
    /// Android: release keystore path (fallback: `SCION_ANDROID_KEYSTORE_PATH`).
    pub keystore_path: Option<PathBuf>,
    /// Android: keystore alias (fallback: `SCION_ANDROID_KEY_ALIAS`).
    pub keystore_alias: Option<String>,
    /// Android: keystore password (fallback: `SCION_ANDROID_KEYSTORE_PASS`).
    pub keystore_pass: Option<scion_core::Redacted<String>>,
    /// Android: key password (fallback: `SCION_ANDROID_KEY_PASS`).
    pub key_pass: Option<scion_core::Redacted<String>>,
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
    /// Name under the icon (`[app] name`; default derived from package).
    pub app_name: Option<String>,
    /// A square PNG of at least 1024 pixels (`[app] icon`; default drawn by Scion).
    pub icon: Option<PathBuf>,
    /// The colour behind the app while it starts (`[app] splash_background`).
    pub splash: Option<Splash>,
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
            cloud: false,
            tart_image: String::new(),
            p12_path: None,
            p12_password: None,
            cert_path: None,
            key_path: None,
            provisioning_profile: None,
            export_archive: false,
            upload: false,
            allow_provisioning_updates: false,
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
            app_name: None,
            icon: None,
            splash: None,
        }
    }

    /// The options of the app at `project_root`: the defaults, and what `[app]` in its `scion.toml`
    /// sets.
    pub fn for_app(
        platform: ShipPlatform,
        package: impl Into<String>,
        project_root: PathBuf,
    ) -> Result<Self, String> {
        let identity = AppIdentity::load(&project_root, platform)?;
        let mut opts = Self::new(platform, package, project_root);
        identity.apply(&mut opts);
        Ok(opts)
    }

    /// Refuses a package that another directory than `project_root` describes. What is made here is signed and sent, under the name and
    /// with the pictures of `project_root`.
    ///
    /// It does not go to the other directory by itself: `scion check`, the dependency audit, the release profile and the lockfiles are
    /// read from `project_root` too, and a build for a store would be held to less.
    ///
    /// # Errors
    /// When another directory describes the package, with both of them, or when nobody can say where it is.
    pub fn refuse_another_app(&self) -> Result<(), String> {
        let (package, project) = (self.package.as_str(), &self.project_root);
        // The package of the directory itself needs no search.
        if package_name_from_manifest(project).as_deref() == Some(package) {
            return Ok(());
        }
        let own = crate::dev::directory_of(package, project)?;
        if own != *project {
            return Err(format!(
                "nothing was built: `{package}` is described in {own}, and this was run for the project at {}, which would give it \
                 another name, identifier and assets. Run it with `--dir {own}`",
                project.display(),
                own = own.display(),
            ));
        }
        Ok(())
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

    /// The name under the app's icon.
    pub fn app_label(&self) -> String {
        self.app_name.clone().unwrap_or_else(|| self.display_app_name())
    }
}

/// `[profile.release]` guardrail check result.
#[derive(Clone, Debug, Serialize)]
pub struct ReleaseProfileCheck {
    /// `true` when `opt-level = "z"`, LTO, and `strip = "symbols"` are configured.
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
    /// Whether the audit ran and found nothing that keeps an app out of a store, whatever the policy
    /// made of it.
    pub clean: bool,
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
    /// The policy the build is held to. A signature that turns out to be for distribution raises it to
    /// [`AuditPolicy::Blocking`].
    pub policy: AuditPolicy,
    /// What the strict store checks refuse about this build. Under [`AuditPolicy::Blocking`] any of it
    /// stops the build; under the others the build goes on, and a distribution signature stops it later.
    pub store_blockers: Vec<String>,
    /// Static guardrail + `cargo check` report.
    pub check: CheckReport,
    /// `scion verify` report of the app being shipped, which `app` names. With `passed: null` nothing was
    /// verified, and `not_run` says why.
    pub verify: serde_json::Value,
    /// `[profile.release]` stripping & size-optimization check.
    pub release_profile: ReleaseProfileCheck,
    /// `cargo audit` security scan summary.
    pub cargo_audit: CargoAuditResult,
    /// `scion doctor` checks for the platform being shipped: store rules, then, unless this is a
    /// dry run or a cloud build, the local toolchain.
    pub doctor: Vec<DoctorCheck>,
}

impl PreflightReport {
    /// Holds the build to the strict store checks once `signing`, read from the finished package, says it
    /// is for distribution. The checks have run already; what the policy only warned about counts now.
    /// `hooks` are the binaries that carry the acceptance probe.
    ///
    /// This is the backstop for a signature that could not be known before the build. It adds to `notes`
    /// what a package that is for no store may have.
    pub(crate) fn hold_to_signature(
        &mut self,
        signing: &SigningReport,
        hooks: &[String],
        notes: &mut Vec<String>,
    ) -> Result<(), String> {
        if self.policy.strict_checks_owed(signing.state) {
            if !self.store_blockers.is_empty() {
                return Err(format!(
                    "the package is signed for distribution{}, and the strict store checks that such a \
                     package has to pass refuse it: {}",
                    signing.certificate.as_ref().map(|name| format!(" by `{name}`")).unwrap_or_default(),
                    self.store_blockers.join("; ")
                ));
            }
            self.policy = AuditPolicy::Blocking;
        }
        if hooks.is_empty() {
            return Ok(());
        }
        let found = format!(
            "SCION016: {} built with the `motion-acceptance` feature, whose probe can inject touches and \
             read the app's views",
            hooks.join(", ")
        );
        if self.policy.blocks() {
            return Err(format!("{found}; no store or distribution-signed package may have it, so build without the feature"));
        }
        let warning = format!("warning: {found}; a store build refuses it");
        // A staged build looks at what the direct packager has looked at already.
        if !notes.contains(&warning) {
            notes.push(warning);
        }
        Ok(())
    }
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
    /// Artifact role (`ipa`, `apk`, `aab`, `ios_binary`, `android_so`).
    pub kind: String,
    /// Filesystem path to the produced file.
    pub path: String,
    /// Exact file size in bytes.
    pub size_bytes: u64,
    /// Human-readable size (e.g. `"1.42 MiB"`).
    pub size_human: String,
    /// SHA-256 of the file.
    pub sha256: String,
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
    /// What the finished package's signature is worth, and what a store still needs. `None` for a dry
    /// run.
    pub signing: Option<SigningReport>,
    /// Pre-flight gate details.
    pub preflight: PreflightReport,
    /// All release artifacts and stripped binaries with exact sizes.
    pub artifacts: Vec<ShippedArtifact>,
    /// The binaries inside the finished package, as audited there (SCION016).
    pub audited_binaries: Vec<AuditedBinary>,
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
#[derive(Clone)]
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

/// Without the password of the archive: this is printed where a signing step fails.
impl std::fmt::Debug for IosSigningConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::P12 { path, password: _, bundle_id } => f
                .debug_struct("P12")
                .field("path", path)
                .field("password", &scion_core::REDACTION_PLACEHOLDER)
                .field("bundle_id", bundle_id)
                .finish(),
            Self::CertAndKey { cert_path, key_path, bundle_id } => f
                .debug_struct("CertAndKey")
                .field("cert_path", cert_path)
                .field("key_path", key_path)
                .field("bundle_id", bundle_id)
                .finish(),
            Self::AdHoc { bundle_id } => f.debug_struct("AdHoc").field("bundle_id", bundle_id).finish(),
        }
    }
}

pub(crate) use crate::temp_dir::TempDirGuard;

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

/// Formats a byte count (e.g. `"1.24 MiB"` or `"412.5 KiB"`).
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    if bytes as f64 >= GIB {
        format!("{:.2} GiB", bytes as f64 / GIB)
    } else if bytes as f64 >= MIB {
        format!("{:.2} MiB", bytes as f64 / MIB)
    } else if bytes as f64 >= KIB {
        format!("{:.1} KiB", bytes as f64 / KIB)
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

/// The checkout of the framework that this `scion` was built from, if `project_root` is in it.
fn own_checkout(project_root: &Path) -> Option<PathBuf> {
    let built_from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().ok()?;
    project_root.canonicalize().ok()?.starts_with(&built_from).then_some(built_from)
}

/// The precompiled Android runner in `templates/android-runner` of the framework's own checkout, for the apps in it. It is only
/// compared: what is packaged is the one in this `scion` ([`crate::android_package::runner_dex`]), everywhere.
pub fn android_runner_dex(project_root: &Path) -> Option<PathBuf> {
    let dex = own_checkout(project_root)?.join("templates/android-runner/classes.dex");
    dex.is_file().then_some(dex)
}

/// Refuses a runner that `project_root` would use although its sources changed since it was built, or that no `scion.lock` pins.
pub(crate) fn check_runner_in_use(project_root: &Path) -> Result<(), String> {
    let Some(checkout) = android_runner_dex(project_root).and_then(|dex| Some(dex.ancestors().nth(3)?.to_path_buf())) else {
        return Ok(());
    };
    if !checkout.join("scion.lock").is_file() {
        return Err(format!("{} has no scion.lock, which pins the Android runner in its templates/", checkout.display()));
    }
    crate::sdk::check_android_runner(&checkout)?;
    // A path is no proof that this is where `scion` was built, and a rebuilt runner is not in it yet.
    crate::android_package::refuse_another_runner(&checkout.join("templates/android-runner"))
}

/// Verifies that `[profile.release]` in `project_root/Cargo.toml` configures size optimization,
/// LTO, and symbol stripping (`opt-level = "z"`, `lto = "fat"` or `"thin"`, `strip = "symbols"`).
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
        "[profile.release] verified (opt-level=z, LTO, strip=symbols; debug_assertions stripped)"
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

/// How hard the store checks bite, which depends on where the artifact is going.
///
/// The rule, which every path of `scion ship` obeys: no artifact that is signed for distribution or bound
/// for a store is reported as shipped unless the strict checks ran and passed. A known vulnerability blocks
/// it, and so does a check, an audit or a verify that could not run, because one that did not happen leaves
/// an unchecked build and not a clean one. It holds with a cached shell and without, with `--stage` and
/// without. Everything else is only told what they found, so a developer without a tool or a network can
/// still build and dry-run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AuditPolicy {
    /// `--stage production` or `post-dev`, `--upload`, or a key that signs for distribution: findings block.
    Blocking,
    /// A dry run of such a build: reports what *would* block, and exits 0 anyway.
    Preview,
    /// A dev build, and one that is signed for development, ad hoc or with a debug key: findings warn.
    Advisory,
}

impl AuditPolicy {
    /// Whether an artifact that turned out to be signed for distribution must get the strict store
    /// checks although the options only asked for advisory ones. The owner's ruling: every
    /// distribution-signed or store-bound artifact gets strict validation, upload requested or not.
    /// A development- or ad-hoc-signed artifact under an advisory policy is what advisory is for.
    pub fn strict_checks_owed(self, state: crate::signing::SigningState) -> bool {
        state == SigningState::ReleaseSigned && !self.blocks()
    }

    /// Picks the policy for a ship invocation before anything is built, from where the artifact is bound
    /// for and else from the key that will sign it.
    ///
    /// TestFlight and Play Internal Testing are stores, so `post-dev` is as strict as `production`. With
    /// `--ad-hoc` it is a local rehearsal, unless a release key is given beside the flag, which then signs.
    ///
    /// Where the key cannot be read it says so and answers [`AuditPolicy::Advisory`]. That is a guess, and
    /// the audit of the finished package corrects it (`hold_to_signature`).
    pub fn for_ship(opts: &ShipOptions) -> Self {
        let store_bound = opts.upload
            || match opts.stage {
                Some(BuildStage::Production) => true,
                Some(BuildStage::PostDev) => !opts.ad_hoc,
                Some(BuildStage::Dev) | None => false,
            };
        let strict = store_bound
            || match crate::signing::expected_state(opts) {
                Ok(state) => state == SigningState::ReleaseSigned,
                Err(why) => {
                    eprintln!(
                        "[scion ship] not known before the build: whether this signs for distribution ({why}). \
                         If the finished package is, it gets the strict store checks then"
                    );
                    false
                }
            };
        match (strict, opts.dry_run) {
            (true, false) => Self::Blocking,
            (true, true) => Self::Preview,
            (false, _) => Self::Advisory,
        }
    }

    /// Whether a finding fails the gate rather than merely reporting.
    pub(crate) fn blocks(self) -> bool {
        matches!(self, Self::Blocking)
    }

    /// The clause appended to a finding, telling the reader what it did to this build.
    fn consequence(self) -> &'static str {
        match self {
            Self::Blocking => "blocking this store build",
            Self::Preview => "would block the real store build",
            Self::Advisory => "not blocking; store builds block on this",
        }
    }
}

/// An accepted advisory from `deny.toml`, with the expiry its reason has to carry.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AcceptedAdvisory {
    id: String,
    /// `expires YYYY-MM-DD` as written in the reason, or `None` when the reason omits it.
    expires: Option<String>,
}

/// Reads the accepted-advisory list out of `deny.toml`.
///
/// `cargo audit` reads the bare id list in `.cargo/audit.toml` and so cannot see an expiry;
/// `scripts/check-advisories.py` does check the dates, but only in CI. Without this, an exception
/// that lapsed keeps silencing its advisory in a store build, which is the one place it matters.
/// Scanned line by line, as the rest of this crate reads TOML.
fn read_accepted_advisories(project_root: &Path) -> Vec<AcceptedAdvisory> {
    let Ok(src) = fs::read_to_string(project_root.join("deny.toml")) else {
        return Vec::new();
    };
    let mut accepted = Vec::new();
    let mut in_ignore = false;
    for line in src.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with("ignore") && trimmed.contains('[') {
            in_ignore = true;
            continue;
        }
        if in_ignore {
            if trimmed.starts_with(']') {
                break;
            }
            if let Some(id) = field_after(trimmed, "id = \"") {
                accepted.push(AcceptedAdvisory {
                    id,
                    expires: expiry_in(trimmed),
                });
            }
        }
    }
    accepted
}

/// Pulls a quoted value out of a single-line TOML inline table.
fn field_after(line: &str, key: &str) -> Option<String> {
    let rest = line.split_once(key)?.1;
    rest.split_once('"').map(|(value, _)| value.to_string())
}

/// Finds `expires YYYY-MM-DD` in an acceptance reason, matching `scripts/check-advisories.py`.
fn expiry_in(line: &str) -> Option<String> {
    let rest = line.split_once("expires ")?.1;
    let date = rest.get(..10)?;
    let bytes = date.as_bytes();
    let shaped = bytes[4] == b'-'
        && bytes[7] == b'-'
        && date
            .bytes()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit());
    shaped.then(|| date.to_string())
}

/// Today as `YYYY-MM-DD`, from the system clock (Howard Hinnant's `civil_from_days`).
pub(crate) fn today_utc() -> String {
    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs() / 86_400)
        .unwrap_or(0) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = era * 400 + yoe + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Runs the dependency audit under `policy`.
///
/// Blocks a store build on a known vulnerability, on an audit that could not run, and on an
/// accepted advisory whose exception has lapsed. Unmaintained, unsound, yanked and notice findings
/// are informational and only ever warn: they are not defects, and failing on them teaches people
/// to bypass the gate.
pub fn run_cargo_audit(project_root: &Path, policy: AuditPolicy) -> CargoAuditResult {
    // An exception that has run out stops being an exception, whether or not the audit can run.
    let today = today_utc();
    let mut warnings: Vec<String> = Vec::new();
    let mut lapsed: Vec<String> = Vec::new();
    for accepted in read_accepted_advisories(project_root) {
        match accepted.expires {
            Some(expires) if expires.as_str() < today.as_str() => {
                lapsed.push(format!("{} (expired {expires})", accepted.id));
            }
            Some(_) => {}
            None => warnings.push(format!(
                "deny.toml accepts {} with no `expires YYYY-MM-DD` in its reason",
                accepted.id
            )),
        }
    }
    if !lapsed.is_empty() {
        let summary = format!(
            "accepted advisory exception has lapsed: {} — renew it with the owner's approval in \
             deny.toml and docs/DEPENDENCY_ADVISORIES.md, or fix the advisory; {}",
            lapsed.join(", "),
            policy.consequence()
        );
        warnings.push(summary.clone());
        return CargoAuditResult {
            installed: true,
            ok: !policy.blocks(),
            clean: false,
            detail: summary,
            warnings,
        };
    }

    // An audit that did not run is not a pass. Say which it was.
    let unrun = |reason: String| {
        let summary = format!("the dependency audit did not run: {reason}; {}", policy.consequence());
        let mut all = warnings.clone();
        all.push(summary.clone());
        CargoAuditResult {
            installed: find_tool_in_path("cargo-audit").is_some(),
            ok: !policy.blocks(),
            clean: false,
            detail: summary,
            warnings: all,
        }
    };

    let Some(tool) = find_tool_in_path("cargo-audit") else {
        return unrun(format!("cargo-audit is not installed, so run `{}`", crate::doctor::CARGO_AUDIT_FIX));
    };
    let lockfile = project_root.join("Cargo.lock");
    if !lockfile.is_file() {
        return unrun("Cargo.lock is not in the project root, so there is nothing to audit".to_string());
    }

    // The program itself: as `cargo audit` an alias in the app's .cargo/config.toml could stand for it.
    let output = Command::new(tool)
        .args(["audit", "--json", "--file"])
        .arg(&lockfile)
        .current_dir(project_root)
        .output();
    let out = match output {
        Ok(out) => out,
        Err(err) => return unrun(format!("cargo audit would not start ({err})")),
    };

    // `cargo audit` exits non-zero for informational findings too, so the exit code cannot tell a
    // vulnerability from an unmaintained crate. The JSON report can.
    let stdout = String::from_utf8_lossy(&out.stdout);
    let Ok(report) = serde_json::from_str::<serde_json::Value>(stdout.trim()) else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let first = stderr.trim().lines().next().unwrap_or("no output").to_string();
        return unrun(format!(
            "cargo audit printed no JSON report, usually a stale or unreachable advisory database \
             ({first})"
        ));
    };

    let Some(vulnerable) = vulnerabilities(&report) else {
        return unrun("cargo audit printed a report without a list of vulnerabilities".to_string());
    };

    for (kind, found) in report["warnings"].as_object().into_iter().flatten() {
        for entry in found.as_array().into_iter().flatten() {
            let id = entry["advisory"]["id"].as_str().unwrap_or("advisory");
            let package = entry["package"]["name"].as_str().unwrap_or("a dependency");
            warnings.push(format!("{kind}: {package} ({id}) — informational, never blocking"));
        }
    }

    if vulnerable.is_empty() {
        let detail = if warnings.is_empty() {
            "the dependency audit found no known vulnerability".to_string()
        } else {
            format!(
                "the dependency audit found no known vulnerability, and {} informational finding(s)",
                warnings.len()
            )
        };
        return CargoAuditResult {
            installed: true,
            ok: true,
            clean: true,
            detail,
            warnings,
        };
    }

    let summary = format!(
        "{} known vulnerabilit{} in the dependency tree: {} — upgrade, drop the feature or replace \
         the crate, or accept it in deny.toml with the owner's approval, a reason and an expiry; {}",
        vulnerable.len(),
        if vulnerable.len() == 1 { "y" } else { "ies" },
        vulnerable.join("; "),
        policy.consequence()
    );
    warnings.push(summary.clone());
    CargoAuditResult {
        installed: true,
        ok: !policy.blocks(),
        clean: false,
        detail: summary,
        warnings,
    }
}

/// The vulnerabilities in the `report` of `cargo audit`. `None` when it does not say whether there are any, which is
/// not the same as none.
fn vulnerabilities(report: &serde_json::Value) -> Option<Vec<String>> {
    let named = |entry: &serde_json::Value| {
        format!(
            "{} in {} {}",
            entry["advisory"]["id"].as_str().unwrap_or("advisory"),
            entry["package"]["name"].as_str().unwrap_or("a dependency"),
            entry["package"]["version"].as_str().unwrap_or("")
        )
    };
    Some(report["vulnerabilities"]["list"].as_array()?.iter().map(named).collect())
}

/// Executes the complete pre-flight release gate: `scion check` + `scion verify` +
/// `[profile.release]` check + `cargo audit`.
pub fn run_preflight(opts: &ShipOptions) -> Result<PreflightReport, String> {
    run_preflight_for(opts, NativeBuild::Needed)
}

/// Whether a ship has native code to compile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NativeBuild {
    /// It has.
    Needed,
    /// A cached shell brings it. Its source was compiled when the shell was made, so neither `cargo check`
    /// nor the native toolchain is asked for. What an artifact is held to does not depend on this.
    Cached,
}

/// [`run_preflight`] of a build that may have nothing native to compile.
pub(crate) fn run_preflight_for(opts: &ShipOptions, native: NativeBuild) -> Result<PreflightReport, String> {
    let policy = AuditPolicy::for_ship(opts);
    let static_only = opts.static_check_only || native == NativeBuild::Cached;
    let check = run_check(&opts.project_root, !static_only);
    let verify = verify_app(opts, static_only);
    let release_profile = verify_release_profile(&opts.project_root);
    let cargo_audit = run_cargo_audit(&opts.project_root, policy);

    let doctor = run_ship_doctor(opts, native)?;

    let profile_gate = !opts.strict || release_profile.ok;
    let doctor_gate = doctor.iter().all(|check| check.ok || check.optional);
    // A guardrail that could not run and a verify that never ran are not passes. This is the owner's
    // ruling on the dependency audit applied unchanged: a store-bound build fails on a check that
    // could not do its job, and every other build says so and carries on.
    let check_degraded = check.status == GateStatus::Degraded;
    let verify_not_run = verify["not_run"].is_string();
    for (what, consequence) in [(check_degraded, "scion check could not run every guardrail"),
        (verify_not_run, "scion verify did not run")]
        .into_iter()
        .filter_map(|(hit, what)| hit.then_some((what, policy.consequence())))
    {
        eprintln!("[scion ship] {what} — {consequence}");
    }
    let mut store_blockers = Vec::new();
    if check_degraded {
        store_blockers.push(
            "scion check reported DEGRADED: a guardrail this store build needs could not run (see the \
             receipt for which, and why)"
                .to_string(),
        );
    }
    if verify_not_run {
        store_blockers.push(format!(
            "scion verify never ran for `{}`: {}",
            opts.package,
            verify["not_run"].as_str().unwrap_or("no reason given")
        ));
    }
    // Which Scion built it is asked of every package that a store has.
    match crate::framework_lock::difference(&opts.project_root)? {
        Some(difference) if policy.blocks() => store_blockers.push(difference),
        Some(difference) => eprintln!("[scion ship] {difference}"),
        None => {}
    }
    // Only of a project that keeps records and requires a release or an approval.
    for lacks in release_record(opts) {
        if !policy.blocks() {
            eprintln!("[scion ship] {lacks}");
        }
        store_blockers.push(lacks);
    }
    // Also for a bundle that Gradle makes and for one from the cache: it is the program that says whether the bundle is good.
    let is_bundle = opts.platform == ShipPlatform::Android && opts.android_format == AndroidFormat::Aab;
    if let Some(unpinned) = crate::bundletool::find().ok().filter(|_| is_bundle).and_then(|tool| tool.unpinned()) {
        if !policy.blocks() {
            eprintln!("[scion ship] {unpinned}");
        }
        store_blockers.push(format!("{unpinned}. A build for a store takes only that one: unset {}", crate::bundletool::PATH_VAR));
    }
    if !cargo_audit.clean {
        // Without what an advisory run says it did about it.
        let said = &cargo_audit.detail;
        let said = said.strip_suffix(&format!("; {}", policy.consequence())).unwrap_or(said);
        store_blockers.push(format!("cargo audit failed: {said}"));
    }
    let verified = verify["passed"] == true || verify_not_run;
    let store_gate = store_blockers.is_empty() || !policy.blocks();
    let passed = check.passed && verified && store_gate && profile_gate && doctor_gate;

    let report = PreflightReport {
        passed,
        policy,
        store_blockers,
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
        if !verified {
            reasons.push(format!("scion verify failed for `{}`: {}", opts.package, verify_failure(&report.verify)));
        }
        if policy.blocks() {
            reasons.extend(report.store_blockers.iter().cloned());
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

/// What the project's own records lack for a release of this source (`docs/sdlc/`, SCION032 and SCION033). Empty for a
/// project without `[sdlc]`, and for one that requires neither a release nor an approval.
fn release_record(opts: &ShipOptions) -> Vec<String> {
    let judged = crate::sdlc::judge(&opts.project_root, &crate::receipts::ReceiptStore::default());
    let Some(release) = judged.and_then(|judged| judged.release) else {
        // An app below the directory with the records would go out past them.
        let root = opts.project_root.canonicalize().unwrap_or_else(|_| opts.project_root.clone());
        let top = crate::receipts::git(&root, &["rev-parse", "--show-toplevel"]).unwrap_or_default();
        let mut inside = root.ancestors().skip(1).take_while(|dir| !top.is_empty() && dir.starts_with(top.trim_end()));
        let kept = inside.find(|dir| crate::sdlc::judge(dir, &crate::receipts::ReceiptStore::default()).is_some());
        return kept.map(|dir| vec![format!("the records of this app (docs/sdlc) are in {}: run `scion ship` there", dir.display())]).unwrap_or_default();
    };
    let mut lacks = release.missing;
    if let Some(approved) = release.version.filter(|approved| *approved != opts.version) {
        lacks.push(format!("the release in docs/sdlc is of version {approved}, and this build is {}", opts.version));
    }
    lacks
}

/// Runs `scion verify` on the app being shipped, never on another one in its place.
///
/// With `static_only` nothing is compiled for an app that does not use Scion, and the report says it was
/// not run.
fn verify_app(opts: &ShipOptions, static_only: bool) -> serde_json::Value {
    let package = &opts.package;
    let report = app_under_ship(&opts.project_root, package).and_then(|(dir, uses_scion)| {
        if static_only && !uses_scion {
            let why = if opts.static_check_only { "with --static-only" } else { "for a cached shell" };
            let reason = format!("`{package}` does not depend on `scion`, and {why} nothing is compiled");
            eprintln!("[scion ship] not verified: {reason}");
            return Ok(serde_json::json!({ "app": package, "passed": null, "not_run": reason }));
        }
        let report = if is_bundled_demo(&dir, package) {
            // This binary carries the same app, so nothing has to be compiled.
            serde_json::to_value(audit_hello_lippie()).map_err(|e| e.to_string())?
        } else {
            run_verify_project(&dir, None)?
        };
        if report["app"] != package.as_str() {
            return Err(format!("the report is about {}, not about `{package}`", report["app"]));
        }
        Ok(report)
    });
    report.unwrap_or_else(|error| serde_json::json!({ "app": package, "passed": false, "error": error }))
}

/// The directory of `package` in the workspace at `project_root`, and whether it depends on Scion.
fn app_under_ship(project_root: &Path, package: &str) -> Result<(PathBuf, bool), String> {
    let output = Command::new("cargo")
        .args(["metadata", "--no-deps", "--offline", "--format-version", "1"])
        .current_dir(project_root)
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !output.status.success() {
        return Err(format!("cargo metadata failed: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    let app = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|found| found["name"] == package)
        .ok_or_else(|| format!("no package `{package}` in {}", project_root.display()))?;
    let dir = app["manifest_path"]
        .as_str()
        .and_then(|manifest| Path::new(manifest).parent())
        .ok_or("cargo metadata names no manifest")?;
    let uses_scion = app["dependencies"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|d| matches!(d["name"].as_str(), Some("scion" | "scion-framework" | "scion-ui")));
    Ok((dir.to_path_buf(), uses_scion))
}

/// Whether the app at `dir` is the demo this binary carries a copy of. A name is not enough: anyone can
/// call an app `hello-lippie`, and the one in the framework can have changed since this was built.
fn is_bundled_demo(dir: &Path, package: &str) -> bool {
    fn code(source: &str) -> Vec<&str> {
        source
            .lines()
            .map(str::trim)
            .take_while(|line| !line.starts_with("scion_ui::android_entry!"))
            .filter(|line| !line.is_empty() && !line.starts_with("//") && !line.starts_with("#!["))
            .collect()
    }
    package == "hello-lippie"
        && fs::read_to_string(dir.join("src/lib.rs"))
            .is_ok_and(|source| code(&source) == code(include_str!("reference_app.rs")))
}

/// What a failed `scion verify` report found, in one line.
fn verify_failure(report: &serde_json::Value) -> String {
    if let Some(error) = report["error"].as_str() {
        return error.to_string();
    }
    let first = report["violations"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|v| v["tier"] == "floor" || (v["tier"] == "reflex" && v["justified"] == false))
        .map(|v| format!(", first {} in {}: {}", v["kind"], v["scenario"], v["message"]))
        .unwrap_or_default();
    format!(
        "{} layout violations{first}; parity={}, interaction={}, perf={}",
        report["total_violations"],
        report["parity"]["passed"],
        report["interaction"]["passed"],
        report["perf"]["passed"]
    )
}

/// Runs the part of `scion doctor` that concerns the platform being shipped.
fn run_ship_doctor(opts: &ShipOptions, native: NativeBuild) -> Result<Vec<DoctorCheck>, String> {
    let mut checks = store_checks(opts)?;
    if !opts.dry_run && !opts.cloud && native == NativeBuild::Needed {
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
            "no problems found".to_string()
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

/// The `Info.plist` the app ships with.
pub(crate) fn ios_plist(opts: &ShipOptions, plugins: &[PluginManifest]) -> String {
    let plist = with_splash(generate_ios_release_plist(&ios_bundle_spec(opts)), opts.splash);
    let plist = merge_ios_plist(&plist, plugins);
    let plist =
        crate::links::inject_ios_url_types(&plist, &crate::links::load_scion_links(&opts.project_root));
    crate::release::bind_ios_channel(plist, opts)
}

/// `plist` with the launch screen in the splash colour, if there is one.
fn with_splash(plist: String, splash: Option<Splash>) -> String {
    if splash.is_none() {
        return plist;
    }
    plist.replacen(
        "<key>UILaunchScreen</key>\n    <dict/>",
        &format!(
            "<key>UILaunchScreen</key>\n    <dict>\n        <key>UIColorName</key>\n        \
             <string>{SPLASH_COLOUR}</string>\n    </dict>"
        ),
        1,
    )
}

/// `template`, an app's own `Info.plist`, with the name, version and splash colour `opts` has, for no iOS
/// older than the runtime works on.
pub(crate) fn brand_ios_template(template: &str, opts: &ShipOptions) -> Result<String, String> {
    let fail = |e: plist::Error| format!("the Info.plist template cannot be read: {e}");
    let mut info = plist::Value::from_reader_xml(template.as_bytes()).map_err(fail)?;
    let keys = info.as_dictionary_mut().ok_or("the Info.plist template is not a dictionary")?;
    for (key, value) in [
        ("CFBundleName", opts.app_label()),
        ("CFBundleDisplayName", opts.app_label()),
        ("CFBundleShortVersionString", opts.version.clone()),
        ("CFBundleVersion", opts.build_number.to_string()),
    ] {
        keys.insert(key.into(), value.into());
    }
    raise_minimum_os(keys, MIN_IOS_VERSION);
    if opts.splash.is_some() {
        let colour = plist::Dictionary::from_iter([("UIColorName", SPLASH_COLOUR)]);
        keys.insert("UILaunchScreen".into(), colour.into());
    }
    let mut xml = Vec::new();
    info.to_writer_xml(&mut xml).map_err(fail)?;
    String::from_utf8(xml).map_err(|e| e.to_string())
}

/// Sets `MinimumOSVersion` to `version`, unless `info` already asks for a newer one.
pub(crate) fn raise_minimum_os(info: &mut plist::Dictionary, version: &str) {
    let asked = info.get("MinimumOSVersion").and_then(plist::Value::as_string).and_then(parse_version);
    if asked < parse_version(version) {
        info.insert("MinimumOSVersion".into(), version.into());
    }
}

fn ios_bundle_spec(opts: &ShipOptions) -> IosBundleSpec {
    IosBundleSpec {
        executable: opts.package.clone(),
        app_name: opts.app_label(),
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
    let manifest = crate::links::inject_android_share(&manifest, &crate::links::load_share(&opts.project_root))
        // As Gradle has it: a content provider needs a name that no other app has.
        .replace("${applicationId}", &xml_escape(&opts.resolved_bundle_id()));
    crate::release::bind_android_channel(manifest, opts)
}

fn android_release_spec(opts: &ShipOptions) -> AndroidReleaseSpec {
    AndroidReleaseSpec {
        package_id: opts.resolved_bundle_id(),
        app_label: opts.app_label(),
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
    <key>UISupportedInterfaceOrientations~ipad</key>
    <array>
        <string>UIInterfaceOrientationPortrait</string>
        <string>UIInterfaceOrientationPortraitUpsideDown</string>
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
        android:icon="{ANDROID_ICON}"
        android:theme="{ANDROID_THEME}"
        android:allowBackup="true"
        android:fullBackupContent="{ANDROID_BACKUP}"
        android:dataExtractionRules="{ANDROID_EXTRACTION}"
        android:extractNativeLibs="true"
        android:enableOnBackInvokedCallback="true">
        <activity
            android:name="dev.scion.runner.ScionActivity"
            android:exported="true"
            android:launchMode="singleTask"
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
    altool_args("--upload-app", ipa_path, creds)
}

fn altool_args(action: &str, ipa_path: &Path, creds: &AscCredentials) -> Vec<String> {
    vec![
        "altool".to_string(),
        action.to_string(),
        "--type".to_string(),
        "ios".to_string(),
        "--file".to_string(),
        ipa_path.display().to_string(),
        "--apiKey".to_string(),
        creds.key_id.clone(),
        "--apiIssuer".to_string(),
        creds.issuer_id.clone(),
        // Without it altool looks only in a few fixed directories.
        "--p8-file-path".to_string(),
        creds.private_key_path.display().to_string(),
    ]
}

/// Where the VM sees the directory with this very `scion`. The one that an image may have is somebody else's build.
const VM_SCION: &str = "/Volumes/My Shared Files/scion";

/// The `scion ship` command a `--cloud` build runs inside the VM.
fn cloud_ship_command(opts: &ShipOptions) -> String {
    let mut command = format!(
        "'{VM_SCION}/scion' ship --platform ios --package {} --version {} --build-number {}",
        shell_quote(&opts.package),
        shell_quote(&opts.version),
        opts.build_number
    );
    if let Some(bundle_id) = &opts.bundle_id {
        command.push_str(&format!(" --bundle-id {}", shell_quote(bundle_id)));
    }
    if opts.ad_hoc {
        command.push_str(" --ad-hoc");
    }
    if opts.strict {
        command.push_str(" --strict");
    }
    command
}

/// Refuses the options a `--cloud` build would drop without a word.
fn refuse_unsupported_cloud_options(opts: &ShipOptions) -> Result<(), String> {
    if !opts.cloud {
        return Ok(());
    }
    if opts.platform != ShipPlatform::Ios {
        return Err("--cloud builds iOS apps only; leave it out to ship for Android".to_string());
    }
    let digest = opts.tart_image.split_once("@sha256:").map(|(_, digest)| digest);
    if !digest.is_some_and(|digest| digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err(format!(
            "--cloud builds the app in an image that has to be named by its digest: --tart-image <name>@sha256:<64 digits>{}. `tart pull <name>` \
             and then `tart fqn <name>` print it. A tag can name another image tomorrow",
            if opts.tart_image.is_empty() { String::new() } else { format!(", and not {}", opts.tart_image) }
        ));
    }
    let default_out = opts.project_root.join("target").join("ship");
    let signing_files = [
        &opts.p12_path,
        &opts.cert_path,
        &opts.key_path,
        &opts.provisioning_profile,
    ];
    let dropped = [
        (
            "--upload",
            opts.upload,
            "upload the .ipa it returns yourself",
        ),
        ("--export-archive", opts.export_archive, "leave it out"),
        (
            "--out-dir",
            opts.out_dir != default_out,
            "the .ipa is left in target/ship",
        ),
        (
            "--p12, --cert, --key or --provisioning-profile",
            signing_files.iter().any(|file| file.is_some()),
            "signing files are not sent to the VM",
        ),
    ];
    match dropped.iter().find(|(_, given, _)| *given) {
        Some((flag, _, hint)) => Err(format!("--cloud does not support {flag}: {hint}")),
        None => Ok(()),
    }
}

/// Refuses `--upload` where nothing could be uploaded.
pub(crate) fn refuse_impossible_upload(opts: &ShipOptions) -> Result<(), String> {
    if !opts.upload {
        return Ok(());
    }
    if opts.ad_hoc {
        return Err("no store accepts an ad-hoc signed app; leave out --ad-hoc or --upload".to_string());
    }
    if opts.platform == ShipPlatform::Android {
        return Err("--upload sends iOS apps only; upload the .aab in Play Console".to_string());
    }
    Ok(())
}

/// Constructs the deterministic Tart macOS VM lifecycle plan for `scion ship --platform ios --cloud`.
pub fn build_tart_cloud_plan(opts: &ShipOptions) -> CloudDispatchPlan {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let vm_name = format!("scion-ship-{}-{ts}", opts.package.replace('_', "-"));
    let inner_cmd = cloud_ship_command(opts);

    CloudDispatchPlan {
        base_image: opts.tart_image.clone(),
        vm_name: vm_name.clone(),
        commands: vec![
            format!("tart clone {} {vm_name}", opts.tart_image),
            format!(
                "tart run --no-graphics --dir=workspace:{} --dir=scion:<the directory of this scion>:ro {vm_name}",
                opts.project_root.display()
            ),
            format!(
                "tart exec {vm_name} /bin/zsh -lc \"cd '/Volumes/My Shared Files/workspace' && {inner_cmd}\""
            ),
        ],
        cleanup_command: format!("tart delete {vm_name}"),
    }
}

/// The certificates in the PEM or DER file at `path`.
fn load_certificates(path: &Path) -> Result<SigningSettings<'static>, String> {
    let bytes = fs::read(path).map_err(|e| format!("failed to read certificate {}: {e}", path.display()))?;
    let mut loader = SigningSettings::default();
    if bytes.starts_with(b"-----BEGIN") {
        loader
            .chain_certificate_pem(&bytes)
            .map_err(|e| format!("apple-codesign failed to parse PEM cert: {e}"))?;
    } else {
        loader
            .chain_certificate_der(&bytes)
            .map_err(|e| format!("apple-codesign failed to parse DER cert: {e}"))?;
    }
    Ok(loader)
}

/// The certificates that `signing` signs with, its own first. None for an ad-hoc signature.
pub(crate) fn signing_certificates(signing: &IosSigningConfig) -> Result<SigningSettings<'static>, String> {
    match signing {
        IosSigningConfig::P12 { path, password, .. } => {
            let bytes = fs::read(path).map_err(|e| format!("failed to read .p12 file {}: {e}", path.display()))?;
            let (certificate, _) =
                parse_pfx_data(&bytes, password).map_err(|e| format!("apple-codesign failed to parse .p12: {e}"))?;
            let mut loader = SigningSettings::default();
            loader.chain_certificate(certificate);
            Ok(loader)
        }
        IosSigningConfig::CertAndKey { cert_path, .. } => load_certificates(cert_path),
        IosSigningConfig::AdHoc { .. } => Ok(SigningSettings::default()),
    }
}

/// Signs an assembled `.app` bundle in pure Rust using `scion-codesign`.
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
            let cert_loader = load_certificates(cert_path)?;
            let leaf_cert = cert_loader
                .certificate_chain()
                .first()
                .cloned()
                .ok_or("no X.509 certificate found in --cert file")?;
            let key_bytes = fs::read(key_path)
                .map_err(|e| format!("failed to read private key {}: {e}", key_path.display()))?;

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
    refuse_unsupported_cloud_options(opts)?;
    refuse_impossible_upload(opts)?;
    if opts.export_archive && !opts.dry_run {
        return Err("--export-archive builds nothing by itself: --stage post-dev or --stage production \
                    archives and exports the app with Xcode"
            .to_string());
    }
    let mut adapter_notes = Vec::new();
    if opts.platform == ShipPlatform::Ios {
        // Before the preflight, which compiles. `ship_ios` asks again for a staged build that comes to it.
        crate::xcode::extension::refuse_without_xcode(opts)?;
        if let Some(path) = provisioning_profile(opts) {
            let profile = fs::read(&path).map_err(|e| format!("failed to read provisioning profile {}: {e}", path.display()))?;
            let plugins = crate::plugin::discover_app_plugins(&opts.project_root, &opts.package)?;
            crate::signing::refuse_profile_without_push(&profile, &plugins)?;
        }
        let adapters = crate::xcode::adapters::find(&opts.project_root, &opts.package, Archives::LeftOut)?;
        if !opts.dry_run && !opts.cloud {
            // Whether they can be compiled here. The build does it, after minutes of checks.
            adapters.linked(crate::xcode::adapters::Target::new("aarch64-apple-ios", true))?;
        }
        adapter_notes = adapters.notes;
    }
    // Before anything is built, and before it is uploaded.
    let made_with = made_with(&opts.project_root)?;
    let preflight = run_preflight(opts)?;
    let mut report = match opts.platform {
        ShipPlatform::Ios => ship_ios(opts, preflight),
        ShipPlatform::Android => ship_android(opts, preflight),
    }?;
    report.notes.extend(adapter_notes);
    report.notes.extend(made_with);
    Ok(report)
}

/// What a report says of what the app was made with: the framework, Rust, and what a file of the repository decided.
///
/// # Errors
/// When the installed Rust is not the release that it says it is.
pub(crate) fn made_with(root: &Path) -> Result<Vec<String>, String> {
    let mut notes: Vec<String> = crate::framework_lock::built_with(root).into_iter().collect();
    notes.push(crate::toolchain::held_rust(root)?);
    notes.extend(crate::repository::look(root)?.notes);
    Ok(notes)
}

fn provisioning_profile(opts: &ShipOptions) -> Option<PathBuf> {
    let from_env = || std::env::var_os("SCION_IOS_PROVISIONING_PROFILE").map(PathBuf::from);
    opts.provisioning_profile.clone().or_else(from_env)
}

pub(crate) fn resolve_ios_signing(opts: &ShipOptions) -> Result<IosSigningConfig, String> {
    let bundle_id = opts.resolved_bundle_id();
    let p12 = opts
        .p12_path
        .clone()
        .or_else(|| std::env::var_os("SCION_IOS_P12_PATH").map(PathBuf::from));
    if let Some(path) = p12 {
        let password = match &opts.p12_password {
            Some(password) => password.expose().clone(),
            None => secret("SCION_IOS_P12_PASSWORD")?.unwrap_or_default(),
        };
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

pub(crate) fn ship_ios(opts: &ShipOptions, mut preflight: PreflightReport) -> Result<ShipReport, String> {
    crate::xcode::extension::refuse_without_xcode(opts)?;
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
                signing: None,
                preflight,
                artifacts: Vec::new(),
                audited_binaries: Vec::new(),
                cloud_plan: Some(plan),
                notes,
            });
        }
        return execute_tart_cloud_build(opts, preflight, plan);
    }

    let signing_cfg = resolve_ios_signing(opts)?;
    // Read first: compiling takes minutes.
    let icon = crate::app_icon::source(opts)?;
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
            signing: None,
            preflight,
            artifacts: Vec::new(),
            audited_binaries: Vec::new(),
            cloud_plan: None,
            notes,
        });
    }

    // 1. Cross-compile release binary for `aarch64-apple-ios`, the adapters of its plugins before it.
    let mut native = crate::xcode::adapters::find(&opts.project_root, &opts.package, Archives::LeftOut)?;
    let known = native.notes.len();
    let native_link = native.compile(crate::xcode::adapters::Target::new("aarch64-apple-ios", true))?;
    // `run_ship` has the others.
    notes.extend(native.notes.drain(known..));
    let runner = ScionCargoRunner::detect(BuildKind::Cross, &opts.project_root);
    let target_dir = runner.target_dir();
    let _ = fs::create_dir_all(target_dir);
    let lock = build_lock::hold(&opts.project_root, Some(target_dir), "scion ship --platform ios")?;
    let mut build = runner.command();
    build
        .args([
            native_link.verb(),
            "--release",
            "--target",
            "aarch64-apple-ios",
            "-p",
            &opts.package,
        ])
        .current_dir(&opts.project_root)
        // Without it rustc targets iOS 10, which no longer gets an LC_BUILD_VERSION.
        .env("IPHONEOS_DEPLOYMENT_TARGET", MIN_IOS_VERSION)
        // The dSYM for crash symbolication comes from this very link (dsymutil runs before strip).
        .envs(crate::symbols::ios_symbol_env());
    native_link.finish(&mut build, &opts.package);
    let failed = "iOS release build (`aarch64-apple-ios`) failed";
    let bin_path = cargo_artifact(&mut build, &opts.package, None, failed)?;
    let ios_binary = shipped("ios_binary", &bin_path)?;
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
    crate::release_audit::require_ahead_of_time(&bin_path)?;

    let staged_bin = app_bundle.join(&opts.package);
    fs::copy(&bin_path, &staged_bin)
        .map_err(|e| format!("failed to copy iOS binary into bundle: {e}"))?;
    drop(lock);
    set_executable_permissions(&staged_bin)?;

    let plugins = discover_app_plugins(&opts.project_root, &opts.package)?;
    fs::write(app_bundle.join("Info.plist"), ios_plist(opts, &plugins))
        .map_err(|e| format!("failed to write Info.plist: {e}"))?;
    notes.extend(crate::app_icon::brand_ios_app(&app_bundle, &icon, opts.splash, "iphoneos")?);
    fs::write(
        app_bundle.join("PrivacyInfo.xcprivacy"),
        generate_ios_privacy_manifest_for(&plugins),
    )
    .map_err(|e| format!("failed to write PrivacyInfo.xcprivacy: {e}"))?;
    fs::write(app_bundle.join("PkgInfo"), b"APPL????")
        .map_err(|e| format!("failed to write PkgInfo: {e}"))?;
    crate::app_assets::copy_to(&opts.project_root, &app_bundle)?;
    if let Some(guest) = &opts.guest_dir {
        crate::release::copy_guest(guest, &app_bundle)?;
    }

    let mut profile_bytes = None;
    if let Some(profile) = provisioning_profile(opts) {
        let fail =
            |e: std::io::Error| format!("failed to embed provisioning profile {}: {e}", profile.display());
        let bytes = fs::read(&profile).map_err(fail)?;
        fs::write(app_bundle.join("embedded.mobileprovision"), &bytes).map_err(fail)?;
        profile_bytes = Some(bytes);
        notes.push(format!("embedded provisioning profile {}", profile.display()));
    }

    // 3. Sign the .app bundle directly in pure Rust via `apple-codesign` 0.29.0.
    let signer = crate::signing::ios_state(&signing_cfg, profile_bytes.as_deref())?;
    let entitlements =
        crate::signing::app_entitlements(profile_bytes.as_deref(), &bundle_id, &plugins, signer, &mut notes)?;
    // The copy in the bundle says what the signature does, not what the plugins asked for.
    if let Some(entitlements) = entitlements.as_ref().filter(|_| merge_ios_entitlements(&plugins).is_some()) {
        fs::write(app_bundle.join("Entitlements.plist"), entitlements)
            .map_err(|e| format!("failed to write Entitlements.plist: {e}"))?;
        notes.push("merged plugin iOS entitlements into Entitlements.plist".to_string());
    }
    let signing_mode = sign_ios_app_bundle_with(&app_bundle, &signing_cfg, entitlements.as_deref())?;

    // 4. Package Payload/<AppName>.app; the audit moves it to `<out_dir>/<package>.ipa`.
    let out_ipa = opts.out_dir.join(format!("{}.ipa", opts.package));
    let staged_ipa = staging.path().join("signed.ipa");
    package_ipa(staging.path(), &staged_ipa)?;

    // Verify ZIP archive structure including mandatory Apple PrivacyInfo.xcprivacy.
    let entries = inspect_zip_entries(&staged_ipa)?;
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

    let Finished { artifact: ipa, audited_binaries, mut signing } =
        audit_finished(opts, &mut preflight, "ipa", &staged_ipa, &out_ipa, &mut notes)?;

    // 5. Optional App Store Connect `.p8` JWT + `xcrun altool` upload.
    if opts.upload {
        notes.push(upload_ipa(&out_ipa, &mut signing)?);
    }

    Ok(ShipReport {
        ok: true,
        platform: ShipPlatform::Ios,
        package: opts.package.clone(),
        bundle_id,
        dry_run: false,
        signing_mode,
        signing: Some(signing),
        preflight,
        artifacts: vec![ios_binary, ipa],
        audited_binaries,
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
        sha256: crate::plugin::sha256_file(path)?,
    })
}

/// Puts the audited `staged` file at `release`. A file that is not the one with `sha256` does not get
/// there, nor does part of one.
pub(crate) fn publish(
    kind: &str,
    staged: &Path,
    sha256: &str,
    release: &Path,
) -> Result<ShippedArtifact, String> {
    let fail = |e: std::io::Error| format!("failed to write {}: {e}", release.display());
    if let Some(parent) = release.parent() {
        fs::create_dir_all(parent).map_err(fail)?;
    }
    let name = release.file_name().unwrap_or_default().to_string_lossy();
    let partial = release.with_file_name(format!("{name}.partial"));
    let published = fs::copy(staged, &partial).map_err(fail).and_then(|_| {
        let artifact = shipped(kind, &partial)?;
        if artifact.sha256 != sha256 {
            return Err(format!(
                "{} is not the app that was audited",
                staged.display()
            ));
        }
        fs::rename(&partial, release).map_err(fail)?;
        Ok(ShippedArtifact {
            path: release.display().to_string(),
            ..artifact
        })
    });
    if published.is_err() {
        let _ = fs::remove_file(&partial);
    }
    published
}

/// A package that passed its audit.
#[derive(Debug)]
struct Finished {
    artifact: ShippedArtifact,
    audited_binaries: Vec<AuditedBinary>,
    signing: SigningReport,
}

/// Audits the binaries inside the finished package `staged` (SCION016) and reads its signature, then
/// puts it at `release` and describes it. Refuses one that breaks a rule, or one that is signed for
/// distribution and `preflight` has something against, leaving nothing at `release`; warnings go to `notes`.
fn audit_finished(
    opts: &ShipOptions,
    preflight: &mut PreflightReport,
    kind: &str,
    staged: &Path,
    release: &Path,
    notes: &mut Vec<String>,
) -> Result<Finished, String> {
    // An earlier release must not be taken for this one.
    match fs::remove_file(release) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!(
                "cannot remove the earlier {}: {e}",
                release.display()
            ));
        }
        _ => {}
    }
    let sha256 = crate::plugin::sha256_file(staged)?;
    let unpacked = TempDirGuard::new("ship_audit")?;
    let plugins = discover_app_plugins(&opts.project_root, &opts.package)?;
    let package = unpacked.path().join("package");
    let found = crate::release::audit_package(opts, staged, &package)?;
    notes.extend(
        found
            .audit
            .warnings
            .iter()
            .map(|warning| format!("warning: {warning}")),
    );
    require(found.audit)?;
    let signing = crate::signing::inspect(opts, &plugins, staged, &package)?;
    preflight.hold_to_signature(&signing, &found.acceptance_hooks, notes).map_err(|why| {
        format!(
            "{why}. The signed package was in a temporary directory and is removed; there is nothing at {}",
            release.display()
        )
    })?;
    Ok(Finished {
        artifact: publish(kind, staged, &sha256, release)?,
        audited_binaries: found.binaries,
        signing,
    })
}

/// Runs a `cargo build` and returns the file it reports for the target named `package`: the one that
/// ends in `extension`, or the executable. A file an earlier build left at the usual path never counts.
pub(crate) fn cargo_artifact(
    build: &mut Command,
    package: &str,
    extension: Option<&str>,
    failed: &str,
) -> Result<PathBuf, String> {
    let dir = TempDirGuard::new("cargo_messages")?;
    let messages = dir.path().join("messages.json");
    let file = fs::File::create(&messages)
        .map_err(|e| format!("failed to create {}: {e}", messages.display()))?;
    let mut build = crate::xcode::adapters::before_compiler_args(build, "--message-format=json-render-diagnostics");
    build.stdout(file);
    let status = build_lock::status(&mut build).map_err(|e| format!("{failed}: {e}"))?;
    if !status.success() {
        return Err(crate::lockfile::why(build.get_current_dir().unwrap_or(Path::new(".")), failed.to_string()));
    }
    let messages = fs::read_to_string(&messages)
        .map_err(|e| format!("failed to read {}: {e}", messages.display()))?;
    crate::hot_dev::parse_cargo_messages(&messages, package, extension)
        .artifact
        .ok_or_else(|| {
            let kind = extension.unwrap_or("executable");
            format!("{failed}: cargo built no {kind} for a target named `{package}`")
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
    let _lock = build_lock::hold(&opts.project_root, Some(target_dir), "scion Android release build")?;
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
        let linker = crate::android_sdk::ndk_linker(sdk, abi)?;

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
        .current_dir(&opts.project_root)
        .env(linker_env, &linker)
        .envs(android_cc_env(triple, &linker))
        // Unstripped for `dist/symbols/`; the APK gets an `llvm-strip`ped copy below.
        .envs(crate::symbols::android_symbol_env());
        if matches!(triple, "aarch64-linux-android" | "x86_64-linux-android") {
            let existing = std::env::var("RUSTFLAGS").ok();
            cmd.env("RUSTFLAGS", append_android_16kb_rustflags(existing.as_deref()));
        }
        let failed = format!("Android release build failed for target {triple}");
        let so_path = cargo_artifact(&mut cmd, &opts.package, Some(".so"), &failed)?;
        crate::symbols::export_android_so(&opts.project_root, abi, &so_path, symbols)?;
        let shipped = crate::symbols::strip_android_lib(&so_path, &linker, symbols);
        require(audit_elf(&shipped))?;
        let library = fs::read(&shipped).map_err(|e| format!("cannot read {}: {e}", shipped.display()))?;
        let name = format!("lib{lib_name}.so");
        require(crate::release_audit::audit_android_library(&name, &library, true).1)?;
        compiled_libs.push((abi.clone(), shipped));
    }
    Ok(compiled_libs)
}

/// Has Apple validate `ipa`, which makes it store-ready, and uploads it to App Store Connect. Returns a
/// summary.
pub(crate) fn upload_ipa(ipa: &Path, signing: &mut SigningReport) -> Result<String, String> {
    upload_ipa_with(Path::new("xcrun"), &resolve_asc_credentials()?, ipa, signing)
}

fn upload_ipa_with(
    xcrun: &Path,
    creds: &AscCredentials,
    ipa: &Path,
    signing: &mut SigningReport,
) -> Result<String, String> {
    if signing.state != SigningState::ReleaseSigned {
        return Err(format!(
            "{} is not release-signed, so App Store Connect would refuse it; it needs {}",
            ipa.display(),
            signing.missing.join(", ")
        ));
    }
    if !creds.private_key_path.is_file() {
        return Err(format!(
            "ASC_PRIVATE_KEY_PATH does not exist: {}",
            creds.private_key_path.display()
        ));
    }
    let altool = |action: &str| {
        let mut command = Command::new(xcrun);
        command.args(altool_args(action, ipa, creds));
        crate::release::run_logged(&mut command, &format!("xcrun altool {action}"))
    };
    altool("--validate-app")?;
    signing.state = SigningState::StoreReady;
    signing.missing.clear();
    signing.unproven = vec!["that App Review approves the app".to_string()];
    altool("--upload-app")?;
    Ok(format!(
        "uploaded {} to App Store Connect via key_id={}",
        ipa.display(),
        creds.key_id
    ))
}

fn execute_tart_cloud_build(
    opts: &ShipOptions,
    mut preflight: PreflightReport,
    plan: CloudDispatchPlan,
) -> Result<ShipReport, String> {
    if find_tool_in_path("tart").is_none() {
        return Err(
            "tart is not installed; install it from https://github.com/cirruslabs/tart/releases for `--cloud` macOS builds"
                .to_string(),
        );
    }

    // The VM shares the project directory. An earlier build must not be taken for this one.
    let out_ipa = opts.project_root.join("target/ship").join(format!("{}.ipa", opts.package));
    match fs::remove_file(&out_ipa) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("cannot remove the earlier {}: {e}", out_ipa.display()));
        }
        _ => {}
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

    let tool = TempDirGuard::new("cloud_scion")?;
    let own = std::env::current_exe().map_err(|e| format!("cannot find this scion: {e}"))?;
    fs::copy(&own, tool.path().join("scion")).map_err(|e| format!("cannot copy {}: {e}", own.display()))?;
    let mut child = Command::new("tart")
        .args([
            "run",
            "--no-graphics",
            &format!("--dir=workspace:{}", opts.project_root.display()),
            &format!("--dir=scion:{}:ro", tool.path().display()),
            &plan.vm_name,
        ])
        .spawn()
        .map_err(|e| format!("failed to start tart VM: {e}"))?;

    // Wait briefly for Tart guest agent readiness, then execute inner `scion ship`.
    let exec_cmd = format!(
        "cd '/Volumes/My Shared Files/workspace' && {}",
        cloud_ship_command(opts)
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

    let mut notes = vec!["ephemeral Tart macOS VM deleted cleanly on exit".to_string()];
    let staging = TempDirGuard::new("cloud_ship")?;
    let staged_ipa = staging.path().join("signed.ipa");
    let returned = fs::copy(&out_ipa, &staged_ipa);
    let _ = fs::remove_file(&out_ipa);
    returned.map_err(|e| format!("the VM returned no {}: {e}", out_ipa.display()))?;
    let Finished { artifact: ipa, audited_binaries, signing } =
        audit_finished(opts, &mut preflight, "ipa", &staged_ipa, &out_ipa, &mut notes)?;
    Ok(ShipReport {
        ok: true,
        platform: ShipPlatform::Ios,
        package: opts.package.clone(),
        bundle_id: opts.resolved_bundle_id(),
        dry_run: false,
        signing_mode: "cloud:tart".to_string(),
        signing: Some(signing),
        preflight,
        artifacts: vec![ipa],
        audited_binaries,
        cloud_plan: Some(plan),
        notes,
    })
}

pub(crate) fn ship_android(opts: &ShipOptions, mut preflight: PreflightReport) -> Result<ShipReport, String> {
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

    let explicit_ks = explicit_keystore(opts);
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

    // Read first: compiling takes minutes.
    let icon = crate::app_icon::source(opts)?;
    if opts.dry_run {
        let manifest_xml = generate_android_release_manifest(&android_release_spec(opts));
        let mut notes = vec![format!(
            "dry-run: generated Android release manifest ({} bytes, format={:?}, abis={})",
            manifest_xml.len(),
            opts.android_format,
            abis.join(",")
        )];
        if opts.android_format == AndroidFormat::Aab
            && let Err(e) = crate::bundletool::find()
        {
            notes.push(format!("dry-run: an .aab needs bundletool: {e}"));
        }
        return Ok(ShipReport {
            ok: true,
            platform: ShipPlatform::Android,
            package: opts.package.clone(),
            bundle_id,
            dry_run: true,
            signing_mode: signing_mode.to_string(),
            signing: None,
            preflight,
            artifacts: Vec::new(),
            audited_binaries: Vec::new(),
            cloud_plan: None,
            notes,
        });
    }

    // Looked up first: compiling takes minutes.
    let mut adapters = android_adapters::find(&opts.project_root, &opts.package)?;
    let bundletool = match opts.android_format {
        // Gradle makes a bundle itself.
        AndroidFormat::Aab if !adapters.needs_gradle() => Some(crate::bundletool::find()?),
        _ => None,
    };
    let sdk = find_android_sdk().ok_or("ANDROID_HOME not found")?;

    let runner_dex = crate::android_package::runner_dex(&opts.project_root)?;
    let shell = match opts.android_format {
        AndroidFormat::Apk if adapters.needs_gradle() => {
            let abis = if opts.android_abis.is_empty() { vec!["arm64-v8a".to_string()] } else { opts.android_abis.clone() };
            Some(crate::gradle::shell(opts, &mut adapters, &abis, false)?)
        }
        _ => None,
    };

    // 1. Cross-compile the `--release` cdylib for each requested ABI (unstripped symbols go to
    //    `dist/symbols/`, the APK gets the stripped copy).
    let mut symbols = crate::symbols::manifest(&opts.project_root, &opts.package);
    // Held until the libraries are packaged.
    let runner = ScionCargoRunner::detect(BuildKind::Cross, &opts.project_root);
    let _lock =
        build_lock::hold(&opts.project_root, Some(runner.target_dir()), "scion ship --platform android")?;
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

    let res = staging.path().join("res");
    crate::app_icon::write_android_resources(&res, &icon, opts.splash)?;
    crate::google_services::write(&opts.project_root, &opts.resolved_bundle_id(), &res)?;

    fs::create_dir_all(&opts.out_dir)
        .map_err(|e| format!("failed to create {}: {e}", opts.out_dir.display()))?;

    let mut notes = vec![format!("symbols: {}", symbols_manifest.display())];
    let packaged_by = if adapters.needs_gradle() {
        format!("with Gradle, for its vendor code: {}", adapters.vendor_code().join("; "))
    } else {
        "with zero Gradle".to_string()
    };
    let adapter_dexes = if adapters.needs_gradle() { Vec::new() } else { adapters.dex(&sdk, &opts.project_root, staging.path())? };
    notes.append(&mut adapters.notes);
    let finished;
    match opts.android_format {
        AndroidFormat::Apk => {
            let contents = ApkContents {
                shell: shell.as_deref(),
                manifest: &release_manifest,
                res: &res,
                runner_dex: &runner_dex,
                adapters: &adapter_dexes,
                libraries: &compiled_libs,
                lib_name: &lib_name,
                project_root: &opts.project_root,
                guest: opts.guest_dir.as_deref(),
            };
            let unaligned = assemble_apk(&sdk, &contents, staging.path())?;

            let out_apk = opts.out_dir.join(format!("{}.apk", opts.package));
            let staged_apk = staging.path().join("signed.apk");
            sign_apk(&unaligned, &staged_apk, opts)?;

            finished = audit_finished(opts, &mut preflight, "apk", &staged_apk, &out_apk, &mut notes)?;
            notes.push(format!("verified release APK signature via apksigner verify (packaged {packaged_by})"));
        }
        AndroidFormat::Aab if adapters.needs_gradle() => {
            let project = staging.path().join("gradle");
            crate::gradle::write_project(&project, opts, &compiled_libs)?;
            let (built, added) = crate::gradle::build(&project, opts)?;
            notes.extend(added);
            let out_aab = opts.out_dir.join(format!("{}.aab", opts.package));
            sign_aab(&built, opts)?;
            finished = audit_finished(opts, &mut preflight, "aab", &built, &out_aab, &mut notes)?;
            notes.push(format!("built and signed Play App Bundle (.aab) {packaged_by}"));
        }
        AndroidFormat::Aab => {
            let proto_apk = staging.path().join("proto-base.apk");
            link_manifest(&sdk, &release_manifest, &res, true, &proto_apk)?;

            // Stage AAB `base` module zip (`manifest/AndroidManifest.xml`, `dex/classes.dex`, `lib/<abi>/*.so`).
            let base_dir = staging.path().join("base_module");
            fs::create_dir_all(base_dir.join("manifest")).map_err(|e| e.to_string())?;
            fs::create_dir_all(base_dir.join("dex")).map_err(|e| e.to_string())?;

            let extract_dir = staging.path().join("proto_extracted");
            crate::release::unzip(&proto_apk, &extract_dir)?;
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
            // The files `resources.pb` names.
            fs::rename(extract_dir.join("res"), base_dir.join("res"))
                .map_err(|e| format!("failed to copy the resources of the app: {e}"))?;
            for (index, dex) in std::iter::once(&runner_dex).chain(&adapter_dexes).enumerate() {
                let name = android_adapters::dex_name(index + 1);
                fs::copy(dex, base_dir.join("dex").join(&name))
                    .map_err(|e| format!("failed to copy {name} for AAB: {e}"))?;
            }

            for (abi, so_path) in &compiled_libs {
                let abi_dir = base_dir.join("lib").join(abi);
                fs::create_dir_all(&abi_dir).map_err(|e| e.to_string())?;
                fs::copy(so_path, abi_dir.join(format!("lib{lib_name}.so")))
                    .map_err(|e| format!("failed to stage AAB lib for {abi}: {e}"))?;
            }

            crate::app_assets::copy_to(&opts.project_root, &base_dir.join("assets"))?;
            if let Some(guest) = &opts.guest_dir {
                crate::release::copy_guest(guest, &base_dir.join("assets"))?;
            }

            let out_aab = opts.out_dir.join(format!("{}.aab", opts.package));
            let staged_aab = staging.path().join("signed.aab");
            let bundletool = bundletool.ok_or("bundletool was not looked up")?;
            crate::aab::build(&bundletool, &base_dir, &staged_aab)?;
            notes.push(format!(
                "unsigned bundle SHA-256: {} (a signature holds the time it was made, so the signed \
                 file differs every time)",
                crate::plugin::sha256_file(&staged_aab)?
            ));
            sign_aab(&staged_aab, opts)?;

            finished = audit_finished(opts, &mut preflight, "aab", &staged_aab, &out_aab, &mut notes)?;
            notes.push(format!("built and signed Play App Bundle (.aab) {packaged_by}"));
        }
    }
    artifacts.push(finished.artifact);

    Ok(ShipReport {
        ok: true,
        platform: ShipPlatform::Android,
        package: opts.package.clone(),
        bundle_id,
        dry_run: false,
        signing_mode: signing_mode.to_string(),
        signing: Some(finished.signing),
        preflight,
        artifacts,
        audited_binaries: finished.audited_binaries,
        cloud_plan: None,
        notes,
    })
}

/// Path, key alias, keystore password and key password.
pub(crate) type AndroidKeystore = (PathBuf, String, String, String);

/// Environment variables that carry the signing passwords to `apksigner` and `jarsigner`: any user
/// of the machine can read a process's arguments.
pub(crate) const KEYSTORE_PASS_VAR: &str = "SCION_SIGN_KEYSTORE_PASS";
const KEY_PASS_VAR: &str = "SCION_SIGN_KEY_PASS";

fn apksigner_sign_command(
    apksigner: &Path,
    (path, alias, keystore_pass, key_pass): &AndroidKeystore,
    aligned: &Path,
    out_apk: &Path,
) -> Command {
    let mut command = Command::new(apksigner);
    command
        .args(["sign", "--ks"])
        .arg(path)
        .args(["--ks-key-alias", alias])
        .args(["--ks-pass", &format!("env:{KEYSTORE_PASS_VAR}")])
        .args(["--key-pass", &format!("env:{KEY_PASS_VAR}")])
        .arg("--out")
        .args([out_apk, aligned])
        .env(KEYSTORE_PASS_VAR, keystore_pass)
        .env(KEY_PASS_VAR, key_pass);
    command
}

fn jarsigner_command(
    jarsigner: &Path,
    (path, alias, keystore_pass, key_pass): &AndroidKeystore,
    aab: &Path,
) -> Command {
    let mut command = Command::new(jarsigner);
    command
        .args([
            "-sigalg",
            "SHA256withRSA",
            "-digestalg",
            "SHA-256",
            "-keystore",
        ])
        .arg(path)
        .args([
            "-storepass:env",
            KEYSTORE_PASS_VAR,
            "-keypass:env",
            KEY_PASS_VAR,
        ])
        .arg(aab)
        .arg(alias)
        .env(KEYSTORE_PASS_VAR, keystore_pass)
        .env(KEY_PASS_VAR, key_pass);
    command
}

/// Aligns `unaligned`, signs it with the release keystore and verifies it, leaving it at `out_apk`.
pub(crate) fn sign_apk(unaligned: &Path, out_apk: &Path, opts: &ShipOptions) -> Result<(), String> {
    sign_apk_with(unaligned, out_apk, &resolve_or_create_android_keystore(opts)?)
}

/// [`sign_apk`] with `keystore`.
pub(crate) fn sign_apk_with(unaligned: &Path, out_apk: &Path, keystore: &AndroidKeystore) -> Result<(), String> {
    let sdk = find_android_sdk().ok_or("ANDROID_HOME not found")?;
    let zipalign = crate::android_sdk::tool(&sdk, "zipalign")?;
    let apksigner = crate::android_sdk::tool(&sdk, "apksigner")?;

    let aligned = out_apk.with_extension("aligned.apk");
    let align = |pages: &[&str]| {
        let mut command = Command::new(&zipalign);
        command.arg("-f").args(pages).arg("4").arg(unaligned).arg(&aligned);
        crate::release::run_logged(&mut command, "zipalign")
    };
    // Build-tools before 35 align libraries to 4 KB only.
    align(&["-P", "16"]).or_else(|_| align(&["-p"]))?;

    let mut sign_cmd = apksigner_sign_command(&apksigner, keystore, &aligned, out_apk);
    apply_jdk_env(&mut sign_cmd);
    crate::release::run_signing_tool(&mut sign_cmd, "apksigner sign", SIGNING_LIMIT)?;

    let mut verify_cmd = Command::new(&apksigner);
    apply_jdk_env(&mut verify_cmd);
    verify_cmd.arg("verify").arg(out_apk);
    crate::release::run_signing_tool(&mut verify_cmd, "apksigner verify", SIGNING_LIMIT)?;
    let _ = fs::remove_file(&aligned);
    Ok(())
}

/// Signs an Android App Bundle in place with the release keystore.
pub(crate) fn sign_aab(aab: &Path, opts: &ShipOptions) -> Result<(), String> {
    let keystore = resolve_or_create_android_keystore(opts)?;
    let jarsigner =
        find_jdk_tool("jarsigner").ok_or("jarsigner not found in JDK to sign release .aab")?;
    crate::release::run_signing_tool(&mut jarsigner_command(&jarsigner, &keystore, aab), "jarsigner", SIGNING_LIMIT)
}

/// How long a tool may take to sign a package or to make a key.
const SIGNING_LIMIT: Duration = Duration::from_secs(300);

/// The keystore that was named, which signs even with `--ad-hoc`.
pub(crate) fn explicit_keystore(opts: &ShipOptions) -> Option<PathBuf> {
    opts.keystore_path.clone().or_else(|| std::env::var_os("SCION_ANDROID_KEYSTORE_PATH").map(PathBuf::from))
}

pub(crate) fn resolve_or_create_android_keystore(opts: &ShipOptions) -> Result<AndroidKeystore, String> {
    if let Some(path) = explicit_keystore(opts) {
        let alias = opts
            .keystore_alias
            .clone()
            .or_else(|| std::env::var("SCION_ANDROID_KEY_ALIAS").ok())
            .ok_or("missing --ks-alias (or SCION_ANDROID_KEY_ALIAS)")?;
        let ks_pass = match &opts.keystore_pass {
            Some(password) => password.expose().clone(),
            None => secret("SCION_ANDROID_KEYSTORE_PASS")?.ok_or(
                "missing the keystore password: set SCION_ANDROID_KEYSTORE_PASS, or \
                 SCION_ANDROID_KEYSTORE_PASS_FILE to a file that holds it",
            )?,
        };
        let key_pass = match &opts.key_pass {
            Some(password) => password.expose().clone(),
            None => secret("SCION_ANDROID_KEY_PASS")?.unwrap_or_else(|| ks_pass.clone()),
        };
        return Ok((path, alias, ks_pass, key_pass));
    }
    debug_keystore()
}

/// The keystore of this machine for debug and `--ad-hoc` builds, created on first use.
pub(crate) fn debug_keystore() -> Result<AndroidKeystore, String> {
    let ks_path = cached_android_keystore();
    if !ks_path.is_file() {
        if let Some(parent) = ks_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let keytool = find_jdk_tool("keytool")
            .ok_or("keytool not found in JDK to create ephemeral ad-hoc Android keystore")?;
        let mut make = Command::new(keytool);
        make.args([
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
            ]);
        crate::release::run_signing_tool(&mut make, "keytool (making the ad-hoc Android keystore)", SIGNING_LIMIT)?;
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
            let target = crate::xcode::adapters::Target::new("aarch64-apple-ios", true);
            let native = crate::xcode::adapters::prepare("scion build", &opts.project_root, &opts.package, target)?;
            let runner = ScionCargoRunner::detect(BuildKind::Cross, &opts.project_root);
            let target_dir = runner.target_dir();
            let _ = fs::create_dir_all(target_dir);
            let _lock = build_lock::hold(&opts.project_root, Some(target_dir), "scion build --release")?;
            let phonycode_env = crate::ios_deploy::prepare_phonycode_env(false, Some(MIN_IOS_VERSION))?;
            let mut cmd = runner.command();
            cmd.args([native.verb(), "--release", "--target", "aarch64-apple-ios", "-p", &opts.package])
                .current_dir(&opts.project_root)
                .envs(crate::symbols::ios_symbol_env());
            for (k, v) in &phonycode_env {
                cmd.env(k, v);
            }
            native.finish(&mut cmd, &opts.package);
            let failed = "iOS release build (`aarch64-apple-ios`) failed";
            let bin = cargo_artifact(&mut cmd, &opts.package, None, failed)?;
            crate::release_audit::require_ahead_of_time(&bin)?;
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

#[cfg(test)]
pub(crate) mod release_path_tests {
    use super::*;

    /// The report of a pre-flight that let everything pass, with `blockers` for a store.
    pub(crate) fn advisory(blockers: &[&str]) -> PreflightReport {
        let dir = TempDirGuard::new("advisory").unwrap();
        PreflightReport {
            passed: true,
            policy: AuditPolicy::Advisory,
            store_blockers: blockers.iter().map(|blocker| (*blocker).to_string()).collect(),
            check: run_check(dir.path(), false),
            verify: serde_json::Value::Null,
            release_profile: verify_release_profile(dir.path()),
            cargo_audit: run_cargo_audit(dir.path(), AuditPolicy::Advisory),
            doctor: Vec::new(),
        }
    }

    /// An `.ipa` signed with a certificate that says what one for distribution says, and what signs it. The
    /// certificate is not Apple's: while this lives, the test's thread takes it for one. `probe` puts a
    /// framework with the acceptance probe in the app.
    #[cfg(target_os = "macos")]
    pub(crate) struct Distribution {
        pub dir: TempDirGuard,
        pub ipa: PathBuf,
        pub opts: ShipOptions,
    }

    #[cfg(target_os = "macos")]
    impl Distribution {
        pub fn new(probe: bool, entitlements: Option<&str>) -> Self {
            crate::signing::tests::TRUSTS_ITS_OWN.with(|trusts| trusts.set(true));
            let dir = TempDirGuard::new("distribution").unwrap();
            let path = |name: &str| dir.path().join(name);
            let made = Command::new("/usr/bin/openssl")
                .args(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2"])
                .args(["-subj", "/CN=Apple Distribution: Example (TEAM123456)"])
                .args(["-addext", "1.2.840.113635.100.6.1.4=critical,DER:05:00", "-keyout"])
                .arg(path("key.pem"))
                .arg("-out")
                .arg(path("cert.pem"))
                .output()
                .unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            let mut opts = options(ShipPlatform::Ios, &path("app"));
            fs::create_dir_all(path("app/src")).unwrap();
            fs::write(path("app/Cargo.toml"), "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n[workspace]\n").unwrap();
            fs::write(path("app/src/lib.rs"), "").unwrap();
            opts.static_check_only = true;
            (opts.cert_path, opts.key_path) = (Some(path("cert.pem")), Some(path("key.pem")));

            let app = path("Payload/Demo.app");
            fs::create_dir_all(&app).unwrap();
            fs::write(app.join("Info.plist"), generate_ios_release_plist(&ios_bundle_spec(&opts))).unwrap();
            fs::write(app.join("PrivacyInfo.xcprivacy"), generate_ios_privacy_manifest()).unwrap();
            fs::write(app.join("demo"), fs::read("/usr/bin/true").unwrap()).unwrap();
            sign_ios_app_bundle_with(&app, &resolve_ios_signing(&opts).unwrap(), entitlements).unwrap();
            if probe {
                fs::create_dir_all(app.join("Frameworks/Lab.framework")).unwrap();
                let binary = [&[0xCF, 0xFA, 0xED, 0xFE][..], b"\0ScionMotionProbe\0"].concat();
                fs::write(app.join("Frameworks/Lab.framework/Lab"), binary).unwrap();
            }
            let ipa = path("signed.ipa");
            package_ipa(dir.path(), &ipa).unwrap();
            Self { ipa, opts, dir }
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for Distribution {
        fn drop(&mut self) {
            crate::signing::tests::TRUSTS_ITS_OWN.with(|trusts| trusts.set(false));
        }
    }

    /// `ship_ios` and the cloud build both end here with what their signature turned out to be.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_ios_package_signed_for_distribution_is_held_to_the_store_checks() {
        let signed = Distribution::new(false, None);
        let release = signed.dir.path().join("out/demo.ipa");
        let finish = |preflight: &mut PreflightReport| {
            audit_finished(&signed.opts, preflight, "ipa", &signed.ipa, &release, &mut Vec::new())
        };
        let mut found = advisory(&["scion verify never ran for `demo`: no reason", "cargo audit failed: leaky"]);
        let why = finish(&mut found).unwrap_err();
        for said in ["signed for distribution by `Apple Distribution: Example (TEAM123456)`", "never ran", "leaky", "is removed"] {
            assert!(why.contains(said), "{said}: {why}");
        }
        assert!(!release.exists());

        // A guess that was wrong is no reason to refuse a build that passes.
        let mut clean = advisory(&[]);
        let finished = finish(&mut clean).unwrap();
        assert_eq!((finished.signing.state, clean.policy), (SigningState::ReleaseSigned, AuditPolicy::Blocking));
        assert!(release.is_file());

        // The same findings do not stop what is not for distribution.
        crate::signing::tests::TRUSTS_ITS_OWN.with(|trusts| trusts.set(false));
        let mut found = advisory(&["leaky"]);
        assert_eq!(finish(&mut found).unwrap().signing.state, SigningState::DebugSigned);
        assert_eq!(found.policy, AuditPolicy::Advisory);
    }

    /// The certificate says what the package will be, so a build that would be refused is not begun.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_apple_distribution_certificate_gets_the_store_checks_before_the_build() {
        let mut signed = Distribution::new(false, None);
        assert_eq!(AuditPolicy::for_ship(&signed.opts), AuditPolicy::Blocking);
        let why = run_ship(&signed.opts).unwrap_err();
        assert!(why.contains("pre-flight release gate failed") && why.contains("scion verify never ran for `demo`"), "{why}");

        // A `.p12` is read as well, and one that cannot be read is only a guess.
        let p12 = signed.dir.path().join("dist.p12");
        let made = Command::new("/usr/bin/openssl")
            .args(["pkcs12", "-export", "-passout", "pass:throwaway", "-in"])
            .arg(signed.opts.cert_path.take().unwrap())
            .arg("-inkey")
            .arg(signed.opts.key_path.take().unwrap())
            .arg("-out")
            .arg(&p12)
            .status();
        assert!(made.unwrap().success());
        signed.opts.p12_path = Some(p12);
        signed.opts.p12_password = Some(scion_core::Redacted::new("throwaway".to_string()));
        assert_eq!(AuditPolicy::for_ship(&signed.opts), AuditPolicy::Blocking);
        signed.opts.p12_password = Some(scion_core::Redacted::new("wrong".to_string()));
        assert!(crate::signing::expected_state(&signed.opts).is_err());
        assert_eq!(AuditPolicy::for_ship(&signed.opts), AuditPolicy::Advisory);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_ios_package_for_a_store_may_not_have_the_acceptance_probe() {
        let signed = Distribution::new(true, None);
        let release = signed.dir.path().join("out/demo.ipa");
        let finish = |notes: &mut Vec<String>| {
            audit_finished(&signed.opts, &mut advisory(&[]), "ipa", &signed.ipa, &release, notes).map(|done| done.audited_binaries)
        };
        let why = finish(&mut Vec::new()).unwrap_err();
        assert!(why.contains("SCION016: Frameworks/Lab.framework/Lab") && why.contains("motion-acceptance"), "{why}");
        assert!(!release.exists());
        // The acceptance app itself, signed for the developer's phones.
        crate::signing::tests::TRUSTS_ITS_OWN.with(|trusts| trusts.set(false));
        let mut notes = Vec::new();
        let binaries = finish(&mut notes).unwrap();
        assert!(notes.iter().any(|note| note.contains("a store build refuses it")), "{notes:?}");
        assert!(binaries.iter().any(|binary| binary.findings == ["motion-acceptance"]), "{binaries:?}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_distribution_signature_does_not_go_with_the_sandbox_push_service() {
        let push = |service: &str| format!("<plist version=\"1.0\"><dict><key>aps-environment</key><string>{service}</string></dict></plist>");
        for (service, passes) in [("development", false), ("production", true)] {
            let signed = Distribution::new(false, Some(&push(service)));
            let release = signed.dir.path().join("out/demo.ipa");
            let done = audit_finished(&signed.opts, &mut advisory(&[]), "ipa", &signed.ipa, &release, &mut Vec::new());
            assert_eq!((done.is_ok(), release.exists()), (passes, passes), "{service}: {done:?}");
            assert!(passes || done.unwrap_err().contains("`aps-environment` is `development`"));
        }
    }

    #[test]
    fn a_splash_colour_reaches_every_ios_plist() {
        let mut opts = options(ShipPlatform::Ios, Path::new("."));
        opts.app_name = Some("Salt & Tide".to_string());
        opts.version = "2.1".to_string();
        let template = include_str!("../../../templates/ios-shell.app/Info.plist");
        for splash in [None, Some(Splash { light: [255; 3], dark: [0; 3] })] {
            opts.splash = splash;
            for xml in [ios_plist(&opts, &[]), brand_ios_template(template, &opts).unwrap()] {
                let info = plist::Value::from_reader_xml(xml.as_bytes()).unwrap();
                let info = info.as_dictionary().unwrap();
                let launch = info["UILaunchScreen"].as_dictionary().unwrap();
                assert_eq!(launch.contains_key("UIColorName"), splash.is_some(), "{xml}");
                assert_eq!(info["CFBundleDisplayName"].as_string(), Some("Salt & Tide"));
                assert_eq!(info["CFBundleShortVersionString"].as_string(), Some("2.1"));
            }
        }
    }

    fn options(platform: ShipPlatform, dir: &Path) -> ShipOptions {
        ShipOptions::new(platform, "demo", dir.to_path_buf())
    }

    const PINNED: &str = "ghcr.io/a/b@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn a_cloud_build_refuses_what_it_would_drop() {
        let refused = |change: fn(&mut ShipOptions)| {
            let mut opts = options(ShipPlatform::Ios, Path::new("/nowhere"));
            opts.cloud = true;
            opts.tart_image = PINNED.into();
            change(&mut opts);
            run_ship(&opts).unwrap_err()
        };
        for image in ["", "ghcr.io/cirruslabs/macos-sequoia-xcode:latest", "ghcr.io/a/b@sha256:abc"] {
            let mut opts = options(ShipPlatform::Ios, Path::new("/nowhere"));
            (opts.cloud, opts.tart_image) = (true, image.into());
            let error = run_ship(&opts).unwrap_err();
            assert!(error.contains("--tart-image <name>@sha256:") && error.contains(image), "{image}: {error}");
        }
        assert!(refused(|o| o.upload = true).contains("--upload"));
        assert!(refused(|o| o.export_archive = true).contains("--export-archive"));
        assert!(refused(|o| o.out_dir = PathBuf::from("/elsewhere")).contains("--out-dir"));
        assert!(refused(|o| o.p12_path = Some(PathBuf::from("a.p12"))).contains("--p12"));
        assert!(refused(|o| o.platform = ShipPlatform::Android).contains("iOS"));
    }

    #[test]
    fn a_cloud_build_passes_its_options_to_the_vm() {
        let mut opts = options(ShipPlatform::Ios, Path::new("/project"));
        opts.cloud = true;
        opts.tart_image = PINNED.into();
        assert!(refuse_unsupported_cloud_options(&opts).is_ok());
        opts.strict = true;
        opts.bundle_id = Some("com.example.it's".to_string());
        opts.version = "1.0; id".to_string();
        opts.package = "demo; id".to_string();
        let command = cloud_ship_command(&opts);
        assert!(command.starts_with("'/Volumes/My Shared Files/scion/scion' ship "), "the scion of the image: {command}");
        assert!(command.contains(" --package 'demo; id'"), "{command}");
        assert!(command.contains(" --version '1.0; id'"), "{command}");
        assert!(command.contains(" --strict"), "{command}");
        assert!(
            command.contains(r" --bundle-id 'com.example.it'\''s'"),
            "{command}"
        );
        assert!(build_tart_cloud_plan(&opts).commands[2].contains(&command));
    }

    #[cfg(unix)]
    #[test]
    fn only_a_file_cargo_reports_is_shipped() {
        let build = |script: &str, extension: Option<&str>| {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            cargo_artifact(&mut command, "my-app", extension, "build failed")
        };
        let library = r#"echo '{"reason":"compiler-artifact","target":{"name":"my_app"},"filenames":["/t/libmy_app.rlib","/t/libmy_app.so"],"executable":null}'"#;
        let program = r#"echo '{"reason":"compiler-artifact","target":{"name":"my-app"},"filenames":["/t/my-app"],"executable":"/t/my-app"}'"#;
        assert_eq!(
            build(library, Some(".so")),
            Ok(PathBuf::from("/t/libmy_app.so"))
        );
        assert_eq!(build(program, None), Ok(PathBuf::from("/t/my-app")));
        assert!(build(library, None).unwrap_err().contains("no executable"));
        assert!(build("true", Some(".so")).unwrap_err().contains("no .so"));
        assert_eq!(
            build(&format!("{program}; exit 1"), None),
            Err("build failed".to_string())
        );
    }

    #[test]
    fn a_package_reaches_the_release_path_only_after_its_audit() {
        let dir = TempDirGuard::new("release_path").unwrap();
        let opts = options(ShipPlatform::Android, dir.path());
        let staged = dir.path().join("staged.apk");
        let release = dir.path().join("out/demo.apk");
        fs::create_dir_all(dir.path().join("out")).unwrap();

        fs::write(&staged, "not a package").unwrap();
        fs::write(&release, "an earlier release").unwrap();
        assert!(audit_finished(&opts, &mut advisory(&[]), "apk", &staged, &release, &mut Vec::new()).is_err());
        assert!(!release.exists());

        assert!(publish("apk", &staged, "another hash", &release).is_err());
        assert_eq!(fs::read_dir(dir.path().join("out")).unwrap().count(), 0);

        let sha256 = crate::plugin::sha256_file(&staged).unwrap();
        let artifact = publish("apk", &staged, &sha256, &release).unwrap();
        assert_eq!(
            (artifact.path, artifact.sha256),
            (release.display().to_string(), sha256)
        );
        assert_eq!(fs::read(&release).unwrap(), b"not a package");
        assert_eq!(fs::read_dir(dir.path().join("out")).unwrap().count(), 1);
    }

    #[test]
    fn an_upload_that_cannot_work_is_refused_before_the_build() {
        let refused = |platform, ad_hoc| {
            let mut opts = options(platform, Path::new("/nowhere"));
            (opts.upload, opts.ad_hoc) = (true, ad_hoc);
            run_ship(&opts).unwrap_err()
        };
        assert!(refused(ShipPlatform::Android, false).contains("Play Console"));
        assert!(refused(ShipPlatform::Ios, true).contains("ad-hoc"));
    }

    #[cfg(unix)]
    #[test]
    fn only_an_app_apple_validated_is_store_ready_and_uploaded() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempDirGuard::new("upload").unwrap();
        let path = |name: &str| dir.path().join(name);
        fs::write(path("key.p8"), "key").unwrap();
        let creds = AscCredentials {
            key_id: "KEY".into(),
            issuer_id: "ISSUER".into(),
            private_key_path: path("key.p8"),
        };
        let upload = |state: SigningState, refuses: &str| {
            let _ = fs::remove_file(path("log"));
            let script = format!(
                "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$*\" in *{refuses}*) echo refused; exit 1;; esac\n",
                path("log").display()
            );
            fs::write(path("xcrun"), script).unwrap();
            fs::set_permissions(path("xcrun"), fs::Permissions::from_mode(0o755)).unwrap();
            let mut signing = SigningReport {
                state,
                certificate: None,
                certificate_sha256: None,
                missing: vec!["an app icon".into()],
                unproven: Vec::new(),
            };
            let result = upload_ipa_with(&path("xcrun"), &creds, &path("demo.ipa"), &mut signing);
            let log = fs::read_to_string(path("log")).unwrap_or_default();
            (result, signing.state, log)
        };

        let (result, state, log) = upload(SigningState::ReleaseSigned, "nothing");
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(state, SigningState::StoreReady);
        let calls: Vec<&str> = log.lines().collect();
        assert_eq!(calls.len(), 2, "{log}");
        assert!(calls[0].contains("--validate-app") && calls[1].contains("--upload-app"), "{log}");
        assert!(calls[1].contains(&format!("--p8-file-path {}", path("key.p8").display())), "{log}");

        let (result, state, log) = upload(SigningState::ReleaseSigned, "--validate-app");
        assert!(result.unwrap_err().contains("refused"));
        assert_eq!(state, SigningState::ReleaseSigned);
        assert!(!log.contains("--upload-app"), "{log}");

        let (result, _, log) = upload(SigningState::DevelopmentSigned, "nothing");
        assert!(result.unwrap_err().contains("not release-signed"));
        assert_eq!(log, "");
    }

    #[test]
    fn an_ipad_app_supports_every_orientation() {
        // App Store Connect refuses an iPad app that takes part in multitasking without all four.
        let plist = generate_ios_release_plist(&ios_bundle_spec(&options(ShipPlatform::Ios, Path::new("/x"))));
        let info = plist::Value::from_reader_xml(plist.as_bytes()).unwrap();
        let ipad = info.as_dictionary().unwrap().get("UISupportedInterfaceOrientations~ipad");
        assert_eq!(ipad.and_then(plist::Value::as_array).map(Vec::len), Some(4));
    }

    #[test]
    fn signing_passwords_are_not_process_arguments() {
        let keystore: AndroidKeystore = (
            "release.jks".into(),
            "upload".into(),
            "store-secret".into(),
            "key-secret".into(),
        );
        let file = Path::new("app");
        for command in [
            apksigner_sign_command(Path::new("apksigner"), &keystore, file, file),
            jarsigner_command(Path::new("jarsigner"), &keystore, file),
        ] {
            let arguments: Vec<_> = command
                .get_args()
                .map(|arg| arg.to_string_lossy())
                .collect();
            assert!(
                !arguments.iter().any(|arg| arg.contains("secret")),
                "{arguments:?}"
            );
            for (name, value) in [
                (KEYSTORE_PASS_VAR, "store-secret"),
                (KEY_PASS_VAR, "key-secret"),
            ] {
                assert!(
                    arguments.iter().any(|arg| arg.ends_with(name)),
                    "{arguments:?}"
                );
                assert!(
                    command
                        .get_envs()
                        .any(|(key, given)| key == name && given == Some(value.as_ref()))
                );
            }
        }
    }
}

#[cfg(test)]
mod strict_signing_tests {
    use super::AuditPolicy;
    use crate::signing::SigningState::{AdHocSigned, DebugSigned, DevelopmentSigned, ReleaseSigned, Unsigned};

    #[test]
    fn a_distribution_signature_owes_strict_checks_only_when_the_policy_was_advisory() {
        // Advisory and preview policies did not run the strict checks, so a distribution-signed
        // artifact under them owes a rerun; the blocking policy already ran them.
        assert!(AuditPolicy::Advisory.strict_checks_owed(ReleaseSigned));
        assert!(AuditPolicy::Preview.strict_checks_owed(ReleaseSigned));
        assert!(!AuditPolicy::Blocking.strict_checks_owed(ReleaseSigned));
        // Anything not signed for distribution is what advisory checks are for.
        for state in [Unsigned, AdHocSigned, DebugSigned, DevelopmentSigned] {
            assert!(!AuditPolicy::Advisory.strict_checks_owed(state), "{state:?}");
        }
    }
}
