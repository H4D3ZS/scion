//! Pure-Rust iOS bundle code signing using `apple-codesign` (`.p12` + `.mobileprovision`).
//!
//! Never reads macOS Keychain: signing identities are loaded directly from a PKCS#12 file and
//! password, provisioning profiles are decoded from CMS-signed `.mobileprovision` blobs, and
//! embedded frameworks / extensions / main app binaries are signed inside-out.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use apple_codesign::cryptography::{InMemoryPrivateKey, parse_pfx_data};
use apple_codesign::{SettingsScope, SigningSettings, UnifiedSigner};
use cryptographic_message_syntax::SignedData;
use plist::{Dictionary, Value};
use serde::Serialize;

use crate::DeployError;

/// Environment variable that holds the `.p12` password.
pub const P12_PASSWORD_ENV: &str = "SCION_IOS_P12_PASSWORD";

/// The first four bytes of every kind of Mach-O file: 64-bit and 32-bit in both byte orders, then
/// universal files with 32-bit and 64-bit offsets.
const MACH_O_MAGICS: [[u8; 4]; 6] = [
    [0xCF, 0xFA, 0xED, 0xFE],
    [0xCE, 0xFA, 0xED, 0xFE],
    [0xFE, 0xED, 0xFA, 0xCF],
    [0xFE, 0xED, 0xFA, 0xCE],
    [0xCA, 0xFE, 0xBA, 0xBE],
    [0xCA, 0xFE, 0xBA, 0xBF],
];

/// A symbol or byte pattern forbidden in release binaries (SCION016).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForbiddenReleaseSymbol {
    /// Short diagnostic name.
    pub name: &'static str,
    /// Raw bytes scanned for.
    pub bytes: &'static [u8],
    /// Why it is forbidden.
    pub reason: &'static str,
}

/// Name of the [`FORBIDDEN_RELEASE_SYMBOLS`] entry for Scion's own debugging socket.
pub const DEVTOOLS_SERVER: &str = "devtools-server";

/// What a release binary must not contain: the one table behind every SCION016 audit.
///
/// Mach-O import names carry a leading underscore, so `_dlopen` matches the undefined-symbol entry
/// and not prose that merely mentions it.
pub const FORBIDDEN_RELEASE_SYMBOLS: &[ForbiddenReleaseSymbol] = &[
    ForbiddenReleaseSymbol {
        name: "wasmi",
        bytes: b"wasmi",
        reason: "the wasmi interpreter (`ota` / `hot-reload` features) executes downloaded code",
    },
    ForbiddenReleaseSymbol {
        name: "dlopen",
        bytes: b"_dlopen\0",
        reason: "`dlopen` dynamically loads code at run time",
    },
    ForbiddenReleaseSymbol {
        name: "dlopen_from",
        bytes: b"_dlopen_from\0",
        reason: "`dlopen_from` dynamically loads code at run time",
    },
    ForbiddenReleaseSymbol {
        name: "dlopen_preflight",
        bytes: b"_dlopen_preflight\0",
        reason: "`dlopen_preflight` checks code that is to be loaded at run time",
    },
    ForbiddenReleaseSymbol {
        name: "dlsym",
        bytes: b"_dlsym\0",
        reason: "`dlsym` dynamically resolves symbols at run time",
    },
    ForbiddenReleaseSymbol {
        name: "NSBundle.load",
        bytes: b"loadAndReturnError:\0",
        reason: "`NSBundle` loads executable bundles at run time",
    },
    ForbiddenReleaseSymbol {
        name: "CFBundleLoadExecutable",
        bytes: b"_CFBundleLoadExecutable",
        reason: "`CFBundle` loads executable bundles at run time",
    },
    ForbiddenReleaseSymbol {
        name: "NSLinkModule",
        bytes: b"_NSLinkModule\0",
        reason: "`NSLinkModule` links object code at run time",
    },
    ForbiddenReleaseSymbol {
        name: "JSEvaluateScript",
        bytes: b"_JSEvaluateScript\0",
        reason: "JavaScriptCore interprets scripts at run time",
    },
    ForbiddenReleaseSymbol {
        name: DEVTOOLS_SERVER,
        // The server reads its port from this variable, so every build that contains it has the name.
        bytes: b"SCION_DEVTOOLS_PORT",
        reason: "the DevTools server (`devtools` feature or debug assertions) opens a debugging socket",
    },
];

/// Parsed Apple `.mobileprovision` provisioning profile.
#[derive(Clone, Debug)]
pub struct ProvisioningProfile {
    /// Profile display name (`Name`).
    pub name: String,
    /// Profile UUID (`UUID`).
    pub uuid: String,
    /// Apple Developer team identifiers (`TeamIdentifier`).
    pub team_ids: Vec<String>,
    /// Application identifier prefixes (`ApplicationIdentifierPrefix`).
    pub app_id_prefixes: Vec<String>,
    /// Raw `Entitlements.application-identifier` (for example `TEAMID.com.example.*`).
    pub application_identifier: String,
    /// Bundle ID or wildcard pattern derived by stripping the leading `<prefix>.`.
    pub bundle_id_pattern: String,
    /// Raw `Entitlements` dictionary from the profile plist.
    pub entitlements: Dictionary,
    /// UDIDs authorized by a Development / Ad Hoc profile (`ProvisionedDevices`).
    pub provisioned_devices: Vec<String>,
    /// True when `ProvisionsAllDevices` is set (Enterprise profiles).
    pub provisions_all_devices: bool,
    /// Exact original `.mobileprovision` bytes embedded into the signed `.app`.
    pub raw_bytes: Vec<u8>,
}

impl ProvisioningProfile {
    /// Primary team / application-identifier prefix (`ApplicationIdentifierPrefix[0]`, falling
    /// back to `TeamIdentifier[0]`).
    #[must_use]
    pub fn primary_prefix(&self) -> Option<&str> {
        self.app_id_prefixes
            .first()
            .or_else(|| self.team_ids.first())
            .map(String::as_str)
    }

    /// Primary Apple Developer Team ID (`TeamIdentifier[0]`, falling back to prefix).
    #[must_use]
    pub fn team_id(&self) -> Option<&str> {
        self.team_ids
            .first()
            .or_else(|| self.app_id_prefixes.first())
            .map(String::as_str)
    }

    /// Returns `true` when `bundle_id` is authorized by this profile's `application-identifier`.
    #[must_use]
    pub fn matches_bundle_id(&self, bundle_id: &str) -> bool {
        if bundle_id.is_empty() {
            return false;
        }
        if self.bundle_id_pattern == "*" {
            return true;
        }
        if let Some(prefix) = self.bundle_id_pattern.strip_suffix('*') {
            bundle_id.starts_with(prefix) && bundle_id.len() > prefix.len()
        } else {
            self.bundle_id_pattern == bundle_id
        }
    }

    /// Returns `true` when the profile allows installing on `udid` (or when the profile does not
    /// carry an explicit device list, such as Distribution/Enterprise profiles).
    #[must_use]
    pub fn allows_device(&self, udid: &str) -> bool {
        if self.provisions_all_devices || self.provisioned_devices.is_empty() {
            return true;
        }
        self.provisioned_devices
            .iter()
            .any(|d| d.eq_ignore_ascii_case(udid))
    }

    /// Produces the concrete XML entitlements plist for `bundle_id`, substituting wildcard
    /// `application-identifier` values (`TEAM.*` -> `TEAM.<bundle_id>`) as required by iOS
    /// `amfid`.
    pub fn resolved_entitlements_xml(&self, bundle_id: &str) -> Result<String, DeployError> {
        if !self.matches_bundle_id(bundle_id) {
            return Err(DeployError::Profile(format!(
                "bundle identifier '{bundle_id}' does not match provisioning profile '{}' (allowed: '{}')",
                self.name, self.bundle_id_pattern
            )));
        }
        let mut dict = self.entitlements.clone();
        if self.application_identifier.contains('*')
            && let Some(prefix) = self.primary_prefix()
        {
            dict.insert(
                "application-identifier".to_string(),
                Value::String(format!("{prefix}.{bundle_id}")),
            );
        }
        let mut xml = Vec::new();
        plist::to_writer_xml(&mut xml, &Value::Dictionary(dict))
            .map_err(|e| DeployError::Profile(format!("failed to serialize entitlements XML: {e}")))?;
        String::from_utf8(xml)
            .map_err(|e| DeployError::Profile(format!("entitlements XML is not UTF-8: {e}")))
    }
}

/// Decodes a CMS-signed `.mobileprovision` file (or raw XML plist in test fixtures) into a
/// [`ProvisioningProfile`].
pub fn parse_mobileprovision(bytes: &[u8]) -> Result<ProvisioningProfile, DeployError> {
    if bytes.is_empty() {
        return Err(DeployError::Profile("provisioning profile is empty".into()));
    }

    let plist_bytes: Vec<u8> = match SignedData::parse_ber(bytes) {
        Ok(signed) => match signed.signed_content() {
            Some(content) => content.to_vec(),
            None => {
                return Err(DeployError::Profile(
                    "CMS SignedData in .mobileprovision has no encapsulated plist content".into(),
                ));
            }
        },
        Err(cms_err) => {
            let trimmed = bytes
                .iter()
                .position(|b| !b.is_ascii_whitespace())
                .map_or(bytes, |idx| &bytes[idx..]);
            if trimmed.starts_with(b"<?xml") || trimmed.starts_with(b"<plist") {
                trimmed.to_vec()
            } else {
                return Err(DeployError::Profile(format!(
                    "failed to decode CMS SignedData from .mobileprovision: {cms_err}"
                )));
            }
        }
    };

    let value = Value::from_reader_xml(std::io::Cursor::new(&plist_bytes))
        .map_err(|e| DeployError::Profile(format!("failed to parse .mobileprovision plist: {e}")))?;
    let dict = value.as_dictionary().ok_or_else(|| {
        DeployError::Profile("root of .mobileprovision plist is not a dictionary".into())
    })?;

    let name = dict
        .get("Name")
        .and_then(Value::as_string)
        .unwrap_or("Unnamed Profile")
        .to_string();
    let uuid = dict
        .get("UUID")
        .and_then(Value::as_string)
        .unwrap_or_default()
        .to_string();
    let team_ids = string_array(dict.get("TeamIdentifier"));
    let app_id_prefixes = string_array(dict.get("ApplicationIdentifierPrefix"));
    let provisioned_devices = string_array(dict.get("ProvisionedDevices"));
    let provisions_all_devices = dict
        .get("ProvisionsAllDevices")
        .and_then(Value::as_boolean)
        .unwrap_or(false);

    let entitlements = dict
        .get("Entitlements")
        .and_then(Value::as_dictionary)
        .cloned()
        .ok_or_else(|| {
            DeployError::Profile("provisioning profile is missing an Entitlements dictionary".into())
        })?;

    let application_identifier = entitlements
        .get("application-identifier")
        .and_then(Value::as_string)
        .ok_or_else(|| {
            DeployError::Profile(
                "provisioning profile Entitlements is missing 'application-identifier'".into(),
            )
        })?
        .to_string();

    let bundle_id_pattern = strip_app_id_prefix(&application_identifier, &app_id_prefixes, &team_ids);
    if bundle_id_pattern.is_empty() {
        return Err(DeployError::Profile(format!(
            "cannot extract bundle identifier pattern from application-identifier '{application_identifier}'"
        )));
    }

    Ok(ProvisioningProfile {
        name,
        uuid,
        team_ids,
        app_id_prefixes,
        application_identifier,
        bundle_id_pattern,
        entitlements,
        provisioned_devices,
        provisions_all_devices,
        raw_bytes: bytes.to_vec(),
    })
}

fn string_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_string)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn strip_app_id_prefix(app_id: &str, prefixes: &[String], teams: &[String]) -> String {
    for prefix in prefixes.iter().chain(teams.iter()) {
        if let Some(rest) = app_id.strip_prefix(&format!("{prefix}.")) {
            return rest.to_string();
        }
    }
    app_id
        .split_once('.')
        .map_or_else(|| app_id.to_string(), |(_, rest)| rest.to_string())
}

/// Loaded PKCS#12 signing certificate and private key (never backed by macOS Keychain).
pub struct SigningIdentity {
    cert: x509_certificate::CapturedX509Certificate,
    key: InMemoryPrivateKey,
}

impl std::fmt::Debug for SigningIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SigningIdentity")
            .field("subject", &self.cert.subject_common_name())
            .finish_non_exhaustive()
    }
}

impl SigningIdentity {
    /// Subject Common Name (CN) from the leaf X.509 certificate, if present.
    #[must_use]
    pub fn common_name(&self) -> Option<String> {
        self.cert.subject_common_name()
    }
}

/// Resolves the `.p12` password from an explicit value or [`P12_PASSWORD_ENV`].
pub fn resolve_p12_password(cli_password: Option<&str>) -> Result<String, DeployError> {
    if let Some(pw) = cli_password {
        return Ok(pw.to_string());
    }
    std::env::var(P12_PASSWORD_ENV).map_err(|_| {
        DeployError::Signing(format!(
            "missing .p12 password: set {P12_PASSWORD_ENV}"
        ))
    })
}

/// Loads a signing certificate and private key directly from a PKCS#12 (`.p12` / `.pfx`) file.
pub fn load_p12_identity(p12_path: &Path, password: &str) -> Result<SigningIdentity, DeployError> {
    let data = fs::read(p12_path).map_err(|e| {
        DeployError::Io(format!(
            "failed to read PKCS#12 file {}: {e}",
            p12_path.display()
        ))
    })?;
    let (cert, key) = parse_pfx_data(&data, password).map_err(|e| {
        DeployError::Signing(format!(
            "failed to parse PKCS#12 identity {} (check password): {e}",
            p12_path.display()
        ))
    })?;
    Ok(SigningIdentity { cert, key })
}

/// Parameters controlling pure-Rust `.app` bundle signing.
#[derive(Clone)]
pub struct SignOptions {
    /// Path to the `.app` bundle directory to sign in place.
    pub app_path: PathBuf,
    /// Path to the PKCS#12 (`.p12` / `.pfx`) signing identity file.
    pub p12_path: PathBuf,
    /// Password unlocking `p12_path`.
    pub p12_password: String,
    /// Path to the Apple `.mobileprovision` provisioning profile.
    pub profile_path: PathBuf,
    /// Optional explicit `CFBundleIdentifier` override written to `Info.plist` before validation
    /// and signing (useful for dev / benchmark runs under a shared profile).
    pub bundle_id_override: Option<String>,
    /// When `true`, enforce App Store Guideline 2.5.2 (reject `wasmi` / dynamic loader symbols)
    /// before signing.
    pub release: bool,
}

/// Without the password of the signing identity.
impl std::fmt::Debug for SignOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignOptions")
            .field("app_path", &self.app_path)
            .field("p12_path", &self.p12_path)
            .field("p12_password", &"[REDACTED]")
            .field("profile_path", &self.profile_path)
            .field("bundle_id_override", &self.bundle_id_override)
            .field("release", &self.release)
            .finish()
    }
}

/// Summary returned after signing an `.app` bundle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SignedBundleReport {
    /// Final signed `CFBundleIdentifier`.
    pub bundle_id: String,
    /// Apple Developer Team ID embedded in the signature.
    pub team_id: String,
    /// Provisioning profile name embedded as `embedded.mobileprovision`.
    pub profile_name: String,
    /// Nested `.framework`, `.appex`, and `.dylib` paths discovered and signed inside-out.
    pub signed_nested_items: Vec<String>,
    /// Whether the App Store Guideline 2.5.2 release binary audit ran.
    pub release_audited: bool,
}

/// The [`FORBIDDEN_RELEASE_SYMBOLS`] in `bytes`, in table order.
pub fn forbidden_in(bytes: &[u8]) -> Vec<&'static ForbiddenReleaseSymbol> {
    FORBIDDEN_RELEASE_SYMBOLS
        .iter()
        .filter(|pattern| bytes.windows(pattern.bytes.len()).any(|w| w == pattern.bytes))
        .collect()
}

/// Audits every Mach-O file inside `app_bundle` against App Store Guideline 2.5.2 and for debugging
/// sockets. Fails when it cannot look at all of them.
pub fn check_release_252_compliance(app_bundle: &Path) -> Result<(), DeployError> {
    let mut violations = Vec::new();
    for bin in app_bundle_binaries(app_bundle)? {
        let bytes = fs::read(&bin)
            .map_err(|e| DeployError::Io(format!("failed to read {}: {e}", bin.display())))?;
        for pattern in forbidden_in(&bytes) {
            let rel = bin.strip_prefix(app_bundle).unwrap_or(&bin);
            violations.push(format!(
                "{}: forbidden symbol '{}' ({})",
                rel.display(),
                pattern.name,
                pattern.reason
            ));
        }
    }

    if !violations.is_empty() {
        return Err(DeployError::ReleaseAudit(format!(
            "App Store Guideline 2.5.2 release audit failed:\n  - {}",
            violations.join("\n  - ")
        )));
    }
    Ok(())
}

/// Every Mach-O file inside `app_bundle`, wherever it is: frameworks and extensions are reviewed with
/// the app. The main executable comes first, and not finding it is an error.
pub fn app_bundle_binaries(app_bundle: &Path) -> Result<Vec<PathBuf>, DeployError> {
    let info = read_info_plist(app_bundle)?;
    let name = info
        .get("CFBundleExecutable")
        .and_then(Value::as_string)
        .ok_or_else(|| {
            DeployError::ReleaseAudit(format!(
                "{} names no CFBundleExecutable to audit",
                app_bundle.display()
            ))
        })?;
    let main = app_bundle.join(name);
    if !is_mach_o_file(&main)? {
        return Err(DeployError::ReleaseAudit(format!(
            "{} is not a Mach-O executable, so it cannot be audited",
            main.display()
        )));
    }
    let mut others = Vec::new();
    collect_macho_files(app_bundle, &mut others)?;
    others.sort();
    others.retain(|path| *path != main);
    let mut binaries = vec![main];
    binaries.append(&mut others);
    Ok(binaries)
}

fn collect_macho_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), DeployError> {
    let entries = fs::read_dir(dir)
        .map_err(|e| DeployError::Io(format!("failed to read {}: {e}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| DeployError::Io(format!("directory entry error: {e}")))?;
        let path = entry.path();
        // Does not follow links: what one points to in the bundle is audited where it is.
        let file_type = entry
            .file_type()
            .map_err(|e| DeployError::Io(format!("file_type error for {}: {e}", path.display())))?;
        if file_type.is_dir() {
            collect_macho_files(&path, out)?;
        } else if file_type.is_file() && is_mach_o_file(&path)? {
            out.push(path);
        }
    }
    Ok(())
}

/// Whether `path` is a Mach-O file of any kind. A file that cannot be read is an error, not a no.
pub fn is_mach_o_file(path: &Path) -> Result<bool, DeployError> {
    let mut magic = Vec::with_capacity(4);
    fs::File::open(path)
        .and_then(|file| file.take(4).read_to_end(&mut magic))
        .map_err(|e| DeployError::Io(format!("failed to read {}: {e}", path.display())))?;
    Ok(MACH_O_MAGICS.iter().any(|known| magic == known))
}

/// Signs an iOS `.app` bundle completely in Rust using `apple-codesign`:
///
/// 1. Parses the `.mobileprovision` CMS plist and `.p12` identity (zero Keychain).
/// 2. Optionally overrides `CFBundleIdentifier` in `Info.plist` when `bundle_id_override` is set.
/// 3. Validates `CFBundleIdentifier` against the provisioning profile's `application-identifier`.
/// 4. Runs the App Store Guideline 2.5.2 release check when `release` is `true`.
/// 5. Embeds `embedded.mobileprovision`.
/// 6. Signs embedded `.framework`s, `.appex` extensions, standalone `.dylib`s, and finally the
///    outer `.app` bundle inside-out with resolved entitlements.
pub fn sign_app_bundle(options: &SignOptions) -> Result<SignedBundleReport, DeployError> {
    if !options.app_path.is_dir() {
        return Err(DeployError::Signing(format!(
            "app bundle directory does not exist: {}",
            options.app_path.display()
        )));
    }

    let profile_bytes = fs::read(&options.profile_path).map_err(|e| {
        DeployError::Io(format!(
            "failed to read provisioning profile {}: {e}",
            options.profile_path.display()
        ))
    })?;
    let profile = parse_mobileprovision(&profile_bytes)?;
    let identity = load_p12_identity(&options.p12_path, &options.p12_password)?;

    let mut info_dict = read_info_plist(&options.app_path)?;
    if let Some(override_id) = &options.bundle_id_override {
        if override_id.trim().is_empty() {
            return Err(DeployError::Signing(
                "--bundle-id override cannot be empty".into(),
            ));
        }
        info_dict.insert(
            "CFBundleIdentifier".to_string(),
            Value::String(override_id.clone()),
        );
        write_info_plist(&options.app_path, &info_dict)?;
    }

    let bundle_id = info_dict
        .get("CFBundleIdentifier")
        .and_then(Value::as_string)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            DeployError::Signing(format!(
                "{} is missing CFBundleIdentifier",
                options.app_path.join("Info.plist").display()
            ))
        })?
        .to_string();

    if !profile.matches_bundle_id(&bundle_id) {
        return Err(DeployError::Profile(format!(
            "CFBundleIdentifier '{bundle_id}' in {} does not match provisioning profile '{}' \
             (allowed pattern: '{}'; raw application-identifier: '{}'). \
             Pass --bundle-id <matching-id> or supply a matching .mobileprovision.",
            options.app_path.display(),
            profile.name,
            profile.bundle_id_pattern,
            profile.application_identifier,
        )));
    }

    if options.release {
        check_release_252_compliance(&options.app_path)?;
    }

    // Embed provisioning profile before sealing CodeResources.
    fs::write(
        options.app_path.join("embedded.mobileprovision"),
        &profile.raw_bytes,
    )
    .map_err(|e| {
        DeployError::Io(format!(
            "failed to write embedded.mobileprovision into {}: {e}",
            options.app_path.display()
        ))
    })?;

    // Clear stale signatures before inside-out signing.
    remove_stale_code_signatures(&options.app_path)?;

    let entitlements_xml = profile.resolved_entitlements_xml(&bundle_id)?;
    let team_id = profile.team_id().unwrap_or_default().to_string();

    // Discover nested items (deepest first) for explicit inside-out signing and reporting.
    let nested_items = discover_nested_signable_items(&options.app_path)?;
    let mut signed_nested_items = Vec::with_capacity(nested_items.len());

    for item in &nested_items {
        let mut nested_settings = build_base_settings(&identity, &team_id);
        if item.is_dir()
            && let Ok(nested_info) = read_info_plist(item)
            && let Some(nested_id) = nested_info
                .get("CFBundleIdentifier")
                .and_then(Value::as_string)
        {
            nested_settings.set_binary_identifier(SettingsScope::Main, nested_id);
        }
        let nested_signer = UnifiedSigner::new(nested_settings);
        nested_signer.sign_path_in_place(item).map_err(|e| {
            DeployError::Signing(format!(
                "apple-codesign failed signing nested item {}: {e}",
                item.display()
            ))
        })?;
        let rel = item
            .strip_prefix(&options.app_path)
            .unwrap_or(item)
            .to_string_lossy()
            .into_owned();
        signed_nested_items.push(rel);
    }

    // Sign the outer .app bundle with Main-scoped entitlements and bundle identifier.
    // `apple-codesign` seals nested bundle signatures into CodeResources and signs the main
    // Mach-O executable with the resolved provisioning entitlements.
    let mut main_settings = build_base_settings(&identity, &team_id);
    main_settings.set_binary_identifier(SettingsScope::Main, &bundle_id);
    main_settings
        .set_entitlements_xml(SettingsScope::Main, entitlements_xml)
        .map_err(|e| DeployError::Signing(format!("failed to attach entitlements XML: {e}")))?;

    let main_signer = UnifiedSigner::new(main_settings);
    main_signer
        .sign_path_in_place(&options.app_path)
        .map_err(|e| {
            DeployError::Signing(format!(
                "apple-codesign failed signing app bundle {}: {e}",
                options.app_path.display()
            ))
        })?;

    Ok(SignedBundleReport {
        bundle_id,
        team_id,
        profile_name: profile.name,
        signed_nested_items,
        release_audited: options.release,
    })
}

/// Signs an iOS `.app` bundle ad-hoc via `apple-codesign` (strictly for dev builds on a
/// Simulator — NEVER permitted for `--release` production signing).
pub fn sign_app_bundle_adhoc(
    app_path: &Path,
    bundle_id_override: Option<&str>,
) -> Result<SignedBundleReport, DeployError> {
    if !app_path.is_dir() {
        return Err(DeployError::Signing(format!(
            "app bundle directory does not exist: {}",
            app_path.display()
        )));
    }
    let mut info_dict = read_info_plist(app_path)?;
    if let Some(override_id) = bundle_id_override {
        if override_id.trim().is_empty() {
            return Err(DeployError::Signing(
                "--bundle-id override cannot be empty".into(),
            ));
        }
        info_dict.insert(
            "CFBundleIdentifier".to_string(),
            Value::String(override_id.to_string()),
        );
        write_info_plist(app_path, &info_dict)?;
    }

    let bundle_id = info_dict
        .get("CFBundleIdentifier")
        .and_then(Value::as_string)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            DeployError::Signing(format!(
                "{} is missing CFBundleIdentifier",
                app_path.join("Info.plist").display()
            ))
        })?
        .to_string();

    remove_stale_code_signatures(app_path)?;

    let nested_items = discover_nested_signable_items(app_path)?;
    let mut signed_nested_items = Vec::with_capacity(nested_items.len());
    for item in &nested_items {
        let mut settings = SigningSettings::default();
        if item.is_dir()
            && let Ok(nested_info) = read_info_plist(item)
            && let Some(nested_id) = nested_info
                .get("CFBundleIdentifier")
                .and_then(Value::as_string)
        {
            settings.set_binary_identifier(SettingsScope::Main, nested_id);
        }
        UnifiedSigner::new(settings)
            .sign_path_in_place(item)
            .map_err(|e| {
                DeployError::Signing(format!(
                    "apple-codesign failed ad-hoc signing {}: {e}",
                    item.display()
                ))
            })?;
        signed_nested_items.push(
            item.strip_prefix(app_path)
                .unwrap_or(item)
                .to_string_lossy()
                .into_owned(),
        );
    }

    let mut main_settings = SigningSettings::default();
    main_settings.set_binary_identifier(SettingsScope::Main, &bundle_id);
    UnifiedSigner::new(main_settings)
        .sign_path_in_place(app_path)
        .map_err(|e| {
            DeployError::Signing(format!(
                "apple-codesign failed ad-hoc signing {}: {e}",
                app_path.display()
            ))
        })?;

    Ok(SignedBundleReport {
        bundle_id,
        team_id: "ad-hoc".to_string(),
        profile_name: "ad-hoc (dev/emulator only)".to_string(),
        signed_nested_items,
        release_audited: false,
    })
}

fn build_base_settings<'a>(
    identity: &'a SigningIdentity,
    fallback_team_id: &str,
) -> SigningSettings<'a> {
    let mut settings = SigningSettings::default();
    settings.set_signing_key(&identity.key, identity.cert.clone());
    settings.chain_apple_certificates();
    if settings.set_team_id_from_signing_certificate().is_none() && !fallback_team_id.is_empty() {
        settings.set_team_id(fallback_team_id);
    }
    settings
}

fn read_info_plist(bundle: &Path) -> Result<Dictionary, DeployError> {
    let path = bundle.join("Info.plist");
    let value = Value::from_file(&path).map_err(|e| {
        DeployError::Signing(format!("failed to read {}: {e}", path.display()))
    })?;
    value.into_dictionary().ok_or_else(|| {
        DeployError::Signing(format!("{} root is not a dictionary", path.display()))
    })
}

fn write_info_plist(bundle: &Path, dict: &Dictionary) -> Result<(), DeployError> {
    let path = bundle.join("Info.plist");
    Value::Dictionary(dict.clone())
        .to_file_xml(&path)
        .map_err(|e| DeployError::Io(format!("failed to write {}: {e}", path.display())))
}

fn remove_stale_code_signatures(dir: &Path) -> Result<(), DeployError> {
    let entries = fs::read_dir(dir)
        .map_err(|e| DeployError::Io(format!("failed to read {}: {e}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| DeployError::Io(format!("directory entry error: {e}")))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| DeployError::Io(format!("file_type error for {}: {e}", path.display())))?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if path.file_name().and_then(|n| n.to_str()) == Some("_CodeSignature") {
                fs::remove_dir_all(&path).map_err(|e| {
                    DeployError::Io(format!(
                        "failed to remove stale {}: {e}",
                        path.display()
                    ))
                })?;
            } else {
                remove_stale_code_signatures(&path)?;
            }
        }
    }
    Ok(())
}

/// Discovers nested `.framework`, `.appex`, and standalone `.dylib` items under `Frameworks/`
/// and `PlugIns/`, sorted deepest-first for strict inside-out signing.
fn discover_nested_signable_items(app_bundle: &Path) -> Result<Vec<PathBuf>, DeployError> {
    let mut items = Vec::new();
    for container in ["Frameworks", "PlugIns"] {
        let dir = app_bundle.join(container);
        if dir.is_dir() {
            walk_nested(&dir, &mut items)?;
        }
    }
    // Deepest path components first so children are signed before their enclosing bundles.
    items.sort_by(|a, b| {
        let depth_a = a.components().count();
        let depth_b = b.components().count();
        depth_b.cmp(&depth_a).then_with(|| a.cmp(b))
    });
    Ok(items)
}

fn walk_nested(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), DeployError> {
    let entries = fs::read_dir(dir)
        .map_err(|e| DeployError::Io(format!("failed to read {}: {e}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| DeployError::Io(format!("directory entry error: {e}")))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| DeployError::Io(format!("file_type error for {}: {e}", path.display())))?;
        if file_type.is_symlink() {
            continue;
        }
        let ext = path.extension().and_then(|e| e.to_str());
        if file_type.is_dir() {
            if matches!(ext, Some("framework" | "appex")) {
                // Recurse first in case an extension embeds its own frameworks.
                for sub in ["Frameworks", "PlugIns"] {
                    let nested = path.join(sub);
                    if nested.is_dir() {
                        walk_nested(&nested, out)?;
                    }
                }
                out.push(path);
            }
        } else if file_type.is_file() && ext == Some("dylib") {
            out.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The options of a signing step are what an error about it would print.
    #[test]
    fn sign_options_print_no_password() {
        let options = SignOptions {
            app_path: PathBuf::from("Demo.app"),
            p12_path: PathBuf::from("id.p12"),
            p12_password: "hunter2-correct-horse".into(),
            profile_path: PathBuf::from("demo.mobileprovision"),
            bundle_id_override: None,
            release: false,
        };
        let text = format!("{options:?}\n{options:#?}");
        assert!(!text.contains("hunter2") && text.contains("[REDACTED]") && text.contains("id.p12"), "{text}");
    }
    use apple_codesign::{CertificateProfile, create_self_signed_code_signing_certificate};
    use x509_certificate::KeyAlgorithm;

    fn sample_profile_xml(app_id: &str, team_id: &str) -> Vec<u8> {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Name</key>
    <string>Scion Test Profile</string>
    <key>UUID</key>
    <string>11111111-2222-3333-4444-555555555555</string>
    <key>TeamIdentifier</key>
    <array><string>{team_id}</string></array>
    <key>ApplicationIdentifierPrefix</key>
    <array><string>{team_id}</string></array>
    <key>ProvisionedDevices</key>
    <array><string>00008020-000123456789002E</string></array>
    <key>Entitlements</key>
    <dict>
        <key>application-identifier</key>
        <string>{app_id}</string>
        <key>com.apple.developer.team-identifier</key>
        <string>{team_id}</string>
        <key>get-task-allow</key>
        <true/>
    </dict>
</dict>
</plist>"#
        )
        .into_bytes()
    }

    fn cms_signed_profile(plist_xml: &[u8], team_id: &str) -> Vec<u8> {
        let (cert, key_pair) = create_self_signed_code_signing_certificate(
            KeyAlgorithm::Ecdsa(x509_certificate::EcdsaCurve::Secp256r1),
            CertificateProfile::AppleDevelopment,
            team_id,
            "Scion Test CMS",
            "US",
            chrono::Duration::days(1),
        )
        .expect("self-signed test cert");
        cryptographic_message_syntax::SignedDataBuilder::default()
            .content_inline(plist_xml.to_vec())
            .certificate(cert.clone())
            .signer(
                cryptographic_message_syntax::SignerBuilder::new(&key_pair, cert),
            )
            .build_der()
            .expect("build CMS SignedData")
    }

    /// Minimal valid 64-bit arm64 Mach-O executable (with `__TEXT` + `__LINKEDIT` segments)
    /// accepted by `apple-codesign` for offline signing unit tests.
    fn minimal_arm64_macho(extra_bytes: &[u8]) -> Vec<u8> {
        // 32-byte mach_header_64 + (72 + 80)-byte __TEXT (with 1 __text section_64) +
        // 72-byte __LINKEDIT = 256 bytes. Align __LINKEDIT fileoff to 4096 so apple-codesign
        // can append LC_CODE_SIGNATURE cleanly.
        const PAGE: usize = 4096;
        let mut buf = vec![0u8; PAGE];
        // mach_header_64 (little-endian)
        buf[0..4].copy_from_slice(&0xFEED_FACFu32.to_le_bytes()); // MH_MAGIC_64
        buf[4..8].copy_from_slice(&0x0100_000Cu32.to_le_bytes()); // CPU_TYPE_ARM64
        buf[8..12].copy_from_slice(&0u32.to_le_bytes()); // CPU_SUBTYPE_ARM64_ALL
        buf[12..16].copy_from_slice(&2u32.to_le_bytes()); // MH_EXECUTE
        buf[16..20].copy_from_slice(&2u32.to_le_bytes()); // ncmds = 2
        buf[20..24].copy_from_slice(&(224u32).to_le_bytes()); // sizeofcmds = 152 + 72
        buf[24..28].copy_from_slice(&0x0020_0085u32.to_le_bytes()); // flags
        buf[28..32].copy_from_slice(&0u32.to_le_bytes()); // reserved

        // Load command 0: LC_SEGMENT_64 (__TEXT, fileoff=0, filesize=PAGE, nsects=1)
        let mut off = 32;
        buf[off..off + 4].copy_from_slice(&0x19u32.to_le_bytes()); // LC_SEGMENT_64
        buf[off + 4..off + 8].copy_from_slice(&152u32.to_le_bytes()); // 72 + 80
        buf[off + 8..off + 14].copy_from_slice(b"__TEXT");
        buf[off + 24..off + 32].copy_from_slice(&0x1_0000_0000u64.to_le_bytes()); // vmaddr
        buf[off + 32..off + 40].copy_from_slice(&(PAGE as u64).to_le_bytes()); // vmsize
        buf[off + 40..off + 48].copy_from_slice(&0u64.to_le_bytes()); // fileoff
        buf[off + 48..off + 56].copy_from_slice(&(PAGE as u64).to_le_bytes()); // filesize
        buf[off + 56..off + 60].copy_from_slice(&5u32.to_le_bytes()); // maxprot = RX
        buf[off + 60..off + 64].copy_from_slice(&5u32.to_le_bytes()); // initprot = RX
        buf[off + 64..off + 68].copy_from_slice(&1u32.to_le_bytes()); // nsects = 1

        // section_64 (__text, __TEXT) at off + 72 (80 bytes)
        let s = off + 72;
        buf[s..s + 6].copy_from_slice(b"__text");
        buf[s + 16..s + 22].copy_from_slice(b"__TEXT");
        buf[s + 32..s + 40].copy_from_slice(&(0x1_0000_0000u64 + 512).to_le_bytes()); // addr
        buf[s + 40..s + 48].copy_from_slice(&64u64.to_le_bytes()); // size
        buf[s + 48..s + 52].copy_from_slice(&512u32.to_le_bytes()); // offset
        buf[s + 52..s + 56].copy_from_slice(&2u32.to_le_bytes()); // align (2^2 = 4)
        buf[s + 64..s + 68].copy_from_slice(&0x8000_0400u32.to_le_bytes()); // S_ATTR_PURE_INSTRUCTIONS | SOME_INSTRUCTIONS

        // Load command 1: LC_SEGMENT_64 (__LINKEDIT, fileoff=PAGE, filesize=0)
        off += 152;
        buf[off..off + 4].copy_from_slice(&0x19u32.to_le_bytes());
        buf[off + 4..off + 8].copy_from_slice(&72u32.to_le_bytes());
        buf[off + 8..off + 18].copy_from_slice(b"__LINKEDIT");
        buf[off + 24..off + 32]
            .copy_from_slice(&(0x1_0000_0000u64 + PAGE as u64).to_le_bytes());
        buf[off + 32..off + 40].copy_from_slice(&(PAGE as u64).to_le_bytes());
        buf[off + 40..off + 48].copy_from_slice(&(PAGE as u64).to_le_bytes());
        buf[off + 48..off + 56].copy_from_slice(&0u64.to_le_bytes());
        buf[off + 56..off + 60].copy_from_slice(&1u32.to_le_bytes()); // maxprot = R
        buf[off + 60..off + 64].copy_from_slice(&1u32.to_le_bytes()); // initprot = R

        // Embed optional marker bytes inside the __TEXT page slack.
        if !extra_bytes.is_empty() {
            let start = 512;
            let end = (start + extra_bytes.len()).min(PAGE);
            buf[start..end].copy_from_slice(&extra_bytes[..end - start]);
        }
        buf
    }

    fn write_test_p12(path: &Path, team_id: &str, password: &str) {
        let (cert, key_pair) = create_self_signed_code_signing_certificate(
            KeyAlgorithm::Ecdsa(x509_certificate::EcdsaCurve::Secp256r1),
            CertificateProfile::AppleDevelopment,
            team_id,
            "Scion Test Signer",
            "US",
            chrono::Duration::days(1),
        )
        .expect("self-signed cert");
        let pfx = p12::PFX::new(
            &cert.encode_der().expect("cert der"),
            &key_pair.to_pkcs8_one_asymmetric_key_der(),
            None,
            password,
            "scion-test",
        )
        .expect("create p12");
        fs::write(path, pfx.to_der()).expect("write p12");
    }

    fn write_info_plist_file(dir: &Path, bundle_id: &str, executable: &str) {
        let mut dict = Dictionary::new();
        dict.insert(
            "CFBundleIdentifier".into(),
            Value::String(bundle_id.to_string()),
        );
        dict.insert(
            "CFBundleExecutable".into(),
            Value::String(executable.to_string()),
        );
        dict.insert("CFBundleName".into(), Value::String(executable.to_string()));
        dict.insert("CFBundlePackageType".into(), Value::String("APPL".into()));
        dict.insert("CFBundleShortVersionString".into(), Value::String("1.0".into()));
        dict.insert("CFBundleVersion".into(), Value::String("1".into()));
        Value::Dictionary(dict)
            .to_file_xml(dir.join("Info.plist"))
            .expect("write Info.plist");
    }

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "scion_ios_deploy_{label}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn parses_cms_signed_mobileprovision_and_matches_wildcards() {
        let xml = sample_profile_xml("TEAM123456.dev.scion.*", "TEAM123456");
        let cms = cms_signed_profile(&xml, "TEAM123456");
        let profile = parse_mobileprovision(&cms).expect("parse CMS mobileprovision");

        assert_eq!(profile.name, "Scion Test Profile");
        assert_eq!(profile.uuid, "11111111-2222-3333-4444-555555555555");
        assert_eq!(profile.team_id(), Some("TEAM123456"));
        assert_eq!(profile.bundle_id_pattern, "dev.scion.*");
        assert!(profile.matches_bundle_id("dev.scion.demo"));
        assert!(profile.matches_bundle_id("dev.scion.sub.app"));
        assert!(!profile.matches_bundle_id("com.other.app"));
        assert!(profile.allows_device("00008020-000123456789002E"));
        assert!(!profile.allows_device("00008020-FFFFFFFFFFFFFFFF"));

        // Wildcard application-identifier resolves to concrete team + bundle ID.
        let resolved = profile
            .resolved_entitlements_xml("dev.scion.demo")
            .expect("resolved entitlements");
        assert!(resolved.contains("TEAM123456.dev.scion.demo"));
        assert!(resolved.contains("get-task-allow"));
    }

    #[test]
    fn merges_aps_environment_and_keychain_groups_into_resolved_entitlements() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>Name</key><string>Push Profile</string>
    <key>UUID</key><string>22222222-3333-4444-5555-666666666666</string>
    <key>TeamIdentifier</key><array><string>TEAM123456</string></array>
    <key>ApplicationIdentifierPrefix</key><array><string>TEAM123456</string></array>
    <key>Entitlements</key>
    <dict>
        <key>application-identifier</key><string>TEAM123456.dev.scion.*</string>
        <key>aps-environment</key><string>development</string>
        <key>keychain-access-groups</key>
        <array><string>TEAM123456.dev.scion.shared</string></array>
        <key>get-task-allow</key><true/>
    </dict>
</dict>
</plist>"#;
        // Raw XML plist is accepted directly (test fixtures), no CMS wrapper required.
        let profile = parse_mobileprovision(xml.as_bytes()).expect("parse profile");
        let resolved = profile
            .resolved_entitlements_xml("dev.scion.demo")
            .expect("resolved entitlements");
        // The wildcard application-identifier resolves to the concrete bundle id, and the
        // push + keychain entitlements survive the merge into the Mach-O signature.
        assert!(resolved.contains("TEAM123456.dev.scion.demo"), "resolved app id: {resolved}");
        assert!(resolved.contains("aps-environment"), "aps-environment preserved");
        assert!(resolved.contains("development"));
        assert!(resolved.contains("keychain-access-groups"), "keychain groups preserved");
        assert!(resolved.contains("TEAM123456.dev.scion.shared"));
    }

    #[test]
    fn rejects_bundle_id_mismatch_before_signing() {
        let dir = temp_dir("mismatch");
        let app = dir.join("Demo.app");
        fs::create_dir_all(&app).unwrap();
        write_info_plist_file(&app, "com.wrong.bundle", "Demo");
        fs::write(app.join("Demo"), minimal_arm64_macho(&[])).unwrap();

        let p12 = dir.join("dev.p12");
        write_test_p12(&p12, "TEAM123456", "secret");
        let profile = dir.join("dev.mobileprovision");
        let cms = cms_signed_profile(
            &sample_profile_xml("TEAM123456.com.expected.app", "TEAM123456"),
            "TEAM123456",
        );
        fs::write(&profile, cms).unwrap();

        let err = sign_app_bundle(&SignOptions {
            app_path: app,
            p12_path: p12,
            p12_password: "secret".into(),
            profile_path: profile,
            bundle_id_override: None,
            release: false,
        })
        .expect_err("must reject mismatched bundle ID");

        let msg = err.to_string();
        assert!(msg.contains("com.wrong.bundle"), "{msg}");
        assert!(msg.contains("com.expected.app"), "{msg}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn signs_bundle_and_nested_framework_inside_out_with_test_p12() {
        let dir = temp_dir("sign_ok");
        let app = dir.join("Sample.app");
        let fw = app.join("Frameworks").join("Helper.framework");
        fs::create_dir_all(&fw).unwrap();

        write_info_plist_file(&app, "com.old.id", "Sample");
        fs::write(app.join("Sample"), minimal_arm64_macho(&[])).unwrap();

        write_info_plist_file(&fw, "dev.scion.helper", "Helper");
        fs::write(fw.join("Helper"), minimal_arm64_macho(&[])).unwrap();

        let p12 = dir.join("dev.p12");
        write_test_p12(&p12, "TEAM999999", "test-pass");
        let profile = dir.join("dev.mobileprovision");
        let cms = cms_signed_profile(
            &sample_profile_xml("TEAM999999.dev.scion.sample", "TEAM999999"),
            "TEAM999999",
        );
        fs::write(&profile, cms).unwrap();

        let report = sign_app_bundle(&SignOptions {
            app_path: app.clone(),
            p12_path: p12,
            p12_password: "test-pass".into(),
            profile_path: profile,
            bundle_id_override: Some("dev.scion.sample".into()),
            release: true,
        })
        .expect("inside-out signing succeeds");

        assert_eq!(report.bundle_id, "dev.scion.sample");
        assert_eq!(report.team_id, "TEAM999999");
        assert!(report.release_audited);
        assert_eq!(report.signed_nested_items, vec!["Frameworks/Helper.framework"]);
        assert!(app.join("embedded.mobileprovision").is_file());
        assert!(app.join("_CodeSignature/CodeResources").is_file());
        assert!(fw.join("_CodeSignature/CodeResources").is_file());

        // Verify Info.plist was patched with the override bundle ID.
        let patched = read_info_plist(&app).unwrap();
        assert_eq!(
            patched.get("CFBundleIdentifier").and_then(Value::as_string),
            Some("dev.scion.sample")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn release_mode_rejects_wasmi_linked_binary_before_signing() {
        let dir = temp_dir("audit_252");
        let app = dir.join("Bad.app");
        fs::create_dir_all(&app).unwrap();
        write_info_plist_file(&app, "dev.scion.bad", "Bad");
        fs::write(app.join("Bad"), minimal_arm64_macho(b"wasmi::engine\0")).unwrap();

        let p12 = dir.join("dev.p12");
        write_test_p12(&p12, "TEAM999999", "test-pass");
        let profile = dir.join("dev.mobileprovision");
        fs::write(
            &profile,
            sample_profile_xml("TEAM999999.dev.scion.bad", "TEAM999999"),
        )
        .unwrap();

        let err = sign_app_bundle(&SignOptions {
            app_path: app,
            p12_path: p12,
            p12_password: "test-pass".into(),
            profile_path: profile,
            bundle_id_override: None,
            release: true,
        })
        .expect_err("release signing must reject wasmi binary");

        assert!(matches!(err, DeployError::ReleaseAudit(_)), "{err}");
        assert!(err.to_string().contains("wasmi"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }
}
