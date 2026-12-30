//! What a finished package's signature is worth, read back from the package itself: a key with a
//! convincing name, or a flag, does not make a release. Also where signing secrets come from.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use apple_codesign::{AppleCertificate, CodeSigningCertificateExtension, MachFile, SigningSettings};
use scion_ios_deploy::signing::{ProvisioningProfile, parse_mobileprovision};
use serde::Serialize;

use crate::paths::{find_android_build_tool, find_android_sdk, find_jdk_tool};
use crate::plugin::{PluginManifest, merge_ios_entitlements, sha256_hex};
use crate::release::find_by_extension;
use crate::ship::{
    AndroidFormat, IosSigningConfig, KEYSTORE_PASS_VAR, ShipOptions, ShipPlatform, android_manifest, apply_jdk_env,
    explicit_keystore, resolve_ios_signing, resolve_or_create_android_keystore, signing_certificates,
};

/// Google Play takes only keys that are valid after 22 October 2033 (as a Unix time).
const PLAY_KEY_VALID_UNTIL: i64 = 2_013_638_400;

/// How far a package is from a store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SigningState {
    /// No signature.
    Unsigned,
    /// iOS: sealed without a certificate. No device or store takes it as it is.
    AdHocSigned,
    /// Signed with a throwaway or self-made key.
    DebugSigned,
    /// iOS: signed for the developer's registered devices.
    DevelopmentSigned,
    /// Signed with a release key. What the store thinks of it is not known.
    ReleaseSigned,
    /// Release-signed, and the store's own validation accepted this very file.
    StoreReady,
}

/// The signature of a finished package, and what still separates it from a store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SigningReport {
    /// What the signature is.
    pub state: SigningState,
    /// Common name of the signing certificate.
    pub certificate: Option<String>,
    /// SHA-256 fingerprint of the signing certificate.
    pub certificate_sha256: Option<String>,
    /// What a store needs and the package does not have.
    pub missing: Vec<String>,
    /// What a store needs and this machine cannot tell.
    pub unproven: Vec<String>,
}

/// Reads the signature of `package`, which is unzipped in `unpacked`.
pub(crate) fn inspect(
    opts: &ShipOptions,
    plugins: &[PluginManifest],
    package: &Path,
    unpacked: &Path,
) -> Result<SigningReport, String> {
    match opts.platform {
        ShipPlatform::Ios => {
            inspect_app(&find_by_extension(&unpacked.join("Payload"), "app")?, &opts.resolved_bundle_id())
        }
        ShipPlatform::Android => {
            let mut report = inspect_android(package, opts.android_format)?;
            if !android_manifest(opts, plugins).contains("android:icon=") {
                report.missing.push("a launcher icon (`android:icon`)".to_string());
            }
            report.unproven.push(format!("that Google Play has not seen version code {} yet", opts.build_number));
            Ok(report)
        }
    }
}

/// What the package `opts` asks for will be signed as, read from the key before anything is built. An error
/// where that cannot be told.
pub(crate) fn expected_state(opts: &ShipOptions) -> Result<SigningState, String> {
    if opts.cloud {
        return if opts.ad_hoc { Ok(SigningState::AdHocSigned) } else { Err("the VM signs it".to_string()) };
    }
    match opts.platform {
        ShipPlatform::Ios => {
            let profile = opts
                .provisioning_profile
                .clone()
                .or_else(|| std::env::var_os("SCION_IOS_PROVISIONING_PROFILE").map(Into::into));
            let profile = profile
                .map(|path| fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display())))
                .transpose()?;
            ios_state(&resolve_ios_signing(opts)?, profile.as_deref())
        }
        ShipPlatform::Android if explicit_keystore(opts).is_none() => Ok(SigningState::DebugSigned),
        ShipPlatform::Android => {
            let (path, alias, password, _) = resolve_or_create_android_keystore(opts)?;
            let keytool = find_jdk_tool("keytool").ok_or("keytool not found in JDK")?;
            let printed = read_output(
                Command::new(keytool)
                    .args(["-list", "-rfc", "-storepass:env", KEYSTORE_PASS_VAR, "-alias", &alias, "-keystore"])
                    .arg(&path)
                    .env(KEYSTORE_PASS_VAR, password),
            )?;
            let certificates = printed_certificates(&printed, &path)?;
            let certificate = certificates.certificate_chain().first().ok_or("no certificate")?;
            Ok(android_state(certificate.subject_common_name().as_deref()))
        }
    }
}

/// What an iOS app signed with `signing` and `profile` is.
pub(crate) fn ios_state(signing: &IosSigningConfig, profile: Option<&[u8]>) -> Result<SigningState, String> {
    let certificates = signing_certificates(signing)?;
    let Some(certificate) = certificates.certificate_chain().first() else {
        return Ok(SigningState::AdHocSigned);
    };
    let profile = profile.map(parse_mobileprovision).transpose().map_err(|e| e.to_string())?;
    let allows_debugger = profile.is_some_and(|profile| is_true(&profile.entitlements, "get-task-allow"));
    Ok(apple_state(is_from_apple(certificate), &certificate.apple_code_signing_extensions(), allows_debugger))
}

fn is_from_apple(certificate: &impl AppleCertificate) -> bool {
    // Nobody can make a certificate of Apple's, so a test says that its own is one.
    #[cfg(test)]
    if tests::TRUSTS_ITS_OWN.with(std::cell::Cell::get) {
        return true;
    }
    certificate.chains_to_apple_root_ca()
}

/// The certificates in what a JDK or SDK tool `printed` about `file`, the signer's first.
fn printed_certificates(printed: &str, file: &Path) -> Result<SigningSettings<'static>, String> {
    let pem = printed
        .find("-----BEGIN CERTIFICATE-----")
        .map(|start| &printed[start..])
        .ok_or_else(|| format!("no certificate in {}", file.display()))?;
    let mut certificates = SigningSettings::default();
    certificates
        .chain_certificate_pem(pem)
        .map_err(|e| format!("cannot read the certificate of {}: {e}", file.display()))?;
    Ok(certificates)
}

fn android_state(common_name: Option<&str>) -> SigningState {
    if is_debug_key(common_name) { SigningState::DebugSigned } else { SigningState::ReleaseSigned }
}

fn inspect_android(package: &Path, format: AndroidFormat) -> Result<SigningReport, String> {
    let (mut verify, mut certificate) = match format {
        AndroidFormat::Apk => {
            let sdk = find_android_sdk().ok_or("ANDROID_HOME not found")?;
            let apksigner = find_android_build_tool(&sdk, "apksigner")
                .ok_or("apksigner not found in Android SDK build-tools")?;
            let mut verify = Command::new(&apksigner);
            verify.arg("verify").arg(package);
            let mut certificate = Command::new(&apksigner);
            certificate.args(["verify", "--print-certs-pem"]).arg(package);
            (verify, certificate)
        }
        AndroidFormat::Aab => {
            let tool = |name: &str| find_jdk_tool(name).ok_or(format!("{name} not found in JDK"));
            let mut verify = Command::new(tool("jarsigner")?);
            verify.args(["-J-Duser.language=en", "-verify"]).arg(package);
            let mut certificate = Command::new(tool("keytool")?);
            certificate.args(["-printcert", "-rfc", "-jarfile"]).arg(package);
            (verify, certificate)
        }
    };
    let verified = read_output(&mut verify)?;
    // jarsigner succeeds on a file without a signature, and on one with files added since.
    if format == AndroidFormat::Aab
        && (!verified.contains("jar verified") || verified.contains("unsigned entries"))
    {
        return Err(format!("{} is not signed as a whole: {}", package.display(), verified.trim()));
    }

    let printed = read_output(&mut certificate)?;
    let certificates = printed_certificates(&printed, package)?;
    let certificate = certificates.certificate_chain().first().ok_or("no certificate")?;
    let name = certificate.subject_common_name();

    let mut missing = Vec::new();
    let state = android_state(name.as_deref());
    if state == SigningState::DebugSigned {
        missing.push("a release key".to_string());
    }
    if certificate.validity_not_after().timestamp() < PLAY_KEY_VALID_UNTIL {
        missing.push("a key that is valid after 22 October 2033".to_string());
    }
    if format == AndroidFormat::Apk {
        missing.push("an .aab, which Google Play wants for a new app".to_string());
    }
    Ok(SigningReport {
        state,
        certificate: name,
        certificate_sha256: Some(sha256_hex(certificate.constructed_data())),
        missing,
        unproven: vec![
            "that the key is the upload key Play Console has for the app".to_string(),
            "that the store listing and its declarations are complete".to_string(),
        ],
    })
}

/// Whether a key is a debug key: the Android SDK's, or one Scion made. Every other one counts as a release key, also
/// without a common name or with "debug" somewhere in it. Taken for a debug key, it would sign a package that nobody
/// held to the checks of a release.
fn is_debug_key(common_name: Option<&str>) -> bool {
    matches!(common_name, Some("Android Debug" | "Scion AdHoc" | "Scion Debug"))
}

/// How long a tool may take to read a key or a signature.
const READING_LIMIT: Duration = Duration::from_secs(60);

fn read_output(command: &mut Command) -> Result<String, String> {
    apply_jdk_env(command);
    let program = command.get_program().to_string_lossy().into_owned();
    let output = crate::build_lock::output_within(command, READING_LIMIT)
        .map_err(|e| crate::release::could_not_run(&program, &e))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        return Ok(stdout);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(format!("{program} refused the package: {} {}", stdout.trim(), stderr.trim()))
}

/// Reads the signature of the iOS app at `app`.
fn inspect_app(app: &Path, bundle_id: &str) -> Result<SigningReport, String> {
    let info = plist::Value::from_file(app.join("Info.plist")).map_err(|e| format!("Info.plist: {e}"))?;
    let info = info.as_dictionary().ok_or("Info.plist is not a dictionary")?;
    let executable = info.get("CFBundleExecutable").and_then(plist::Value::as_string).unwrap_or_default();
    let bytes = fs::read(app.join(executable)).map_err(|e| format!("executable: {e}"))?;
    let unreadable = |e: &dyn std::fmt::Display| format!("cannot read the signature of {executable}: {e}");

    let file = MachFile::parse(&bytes).map_err(|e| unreadable(&e))?;
    let binary = file.nth_macho(0).map_err(|e| unreadable(&e))?;
    let mut report = SigningReport {
        state: SigningState::Unsigned,
        certificate: None,
        certificate_sha256: None,
        missing: Vec::new(),
        unproven: Vec::new(),
    };
    let mut entitlements = plist::Dictionary::new();
    if let Some(signature) = binary.code_signature().map_err(|e| unreadable(&e))? {
        report.state = SigningState::AdHocSigned;
        if let Some(blob) = signature.entitlements().map_err(|e| unreadable(&e))? {
            let xml = plist::Value::from_reader_xml(blob.as_str().as_bytes()).map_err(|e| unreadable(&e))?;
            entitlements = xml.into_dictionary().unwrap_or_default();
        }
        let signed = signature.signed_data().map_err(|e| unreadable(&e))?;
        // The certificates come in no order; the signer's is the one that is not an authority's.
        let signer = signed.iter().flat_map(|data| data.certificates()).find(|certificate| {
            !certificate.is_apple_root_ca() && !certificate.is_apple_intermediate_ca()
        });
        if let Some(certificate) = signer {
            report.state = apple_state(
                is_from_apple(certificate),
                &certificate.apple_code_signing_extensions(),
                is_true(&entitlements, "get-task-allow"),
            );
            report.certificate = certificate.subject_common_name();
            report.certificate_sha256 = Some(sha256_hex(certificate.constructed_data()));
            if !certificate.time_constraints_valid(None) {
                report.missing.push("a certificate that is valid today".to_string());
            }
        }
    }

    if report.state != SigningState::ReleaseSigned {
        report.missing.push("the signature of an Apple Distribution certificate".to_string());
    } else if entitlements.get(APS).and_then(plist::Value::as_string) == Some("development") {
        // Its device tokens would be for Apple's sandbox, and no push of the live service reaches it.
        return Err(format!("the app is signed for distribution and its `{APS}` is `development`"));
    }
    match fs::read(app.join("embedded.mobileprovision")) {
        Err(_) => report.missing.push("an App Store provisioning profile".to_string()),
        Ok(bytes) => match parse_mobileprovision(&bytes) {
            Err(e) => report.missing.push(format!("a readable provisioning profile ({e})")),
            Ok(profile) => report.missing.extend(profile_gaps(&profile, bundle_id)),
        },
    }
    for key in ["application-identifier", "com.apple.developer.team-identifier"] {
        if !entitlements.contains_key(key) {
            report.missing.push(format!("the `{key}` entitlement in the signature"));
        }
    }
    if !app.join("Assets.car").is_file() {
        report.missing.push("an app icon (Assets.car, which Xcode makes from `[app] icon`)".to_string());
    }
    if !info.contains_key("DTXcode") {
        report.unproven.push("that Apple takes a build without Xcode's `DT*` keys in Info.plist".to_string());
    }
    report.unproven.extend(
        [
            "that Apple's validation accepts the app (`--upload` asks it first)",
            "that the certificate and the profile have not been revoked",
            "that App Store Connect has a record for the app",
        ]
        .map(str::to_string),
    );
    Ok(report)
}

/// The state of an app signed with a certificate that has these Apple `extensions`.
fn apple_state(
    is_from_apple: bool,
    extensions: &[CodeSigningCertificateExtension],
    allows_debugger: bool,
) -> SigningState {
    use CodeSigningCertificateExtension::{AppleDeveloperCertificateSubmission, IPhoneDeveloper, MacDeveloper};
    if !is_from_apple {
        SigningState::DebugSigned
    } else if !allows_debugger && extensions.contains(&AppleDeveloperCertificateSubmission) {
        SigningState::ReleaseSigned
    } else if allows_debugger || extensions.contains(&IPhoneDeveloper) || extensions.contains(&MacDeveloper) {
        SigningState::DevelopmentSigned
    } else {
        // An Apple certificate for something else, such as Developer ID.
        SigningState::DebugSigned
    }
}

fn is_true(entitlements: &plist::Dictionary, key: &str) -> bool {
    entitlements.get(key).and_then(plist::Value::as_boolean).unwrap_or(false)
}

/// What keeps `profile` from being an App Store profile for `bundle_id`.
fn profile_gaps(profile: &ProvisioningProfile, bundle_id: &str) -> Vec<String> {
    let mut gaps = Vec::new();
    if !profile.matches_bundle_id(bundle_id) {
        gaps.push(format!("a provisioning profile for {bundle_id} (it holds {})", profile.bundle_id_pattern));
    }
    let is_for_devices = !profile.provisioned_devices.is_empty() || profile.provisions_all_devices;
    if is_for_devices || is_true(&profile.entitlements, "get-task-allow") {
        gaps.push(format!("an App Store provisioning profile (`{}` is for devices)", profile.name));
    }
    gaps
}

/// The entitlement that names the push service an app registers with.
const APS: &str = "aps-environment";

/// The entitlements an app is signed with: those its plugins ask for, and the ones that tie it to its
/// provisioning profile, without which neither a device nor App Store Connect takes it. Notes go to
/// `notes`.
///
/// A plugin or an `sdk` module can only ask for push. Which service it is, `development` or `production`,
/// follows from how the app is signed: the profile says it, and without one `signer` does. Xcode does the
/// same when it exports an app.
pub(crate) fn app_entitlements(
    profile: Option<&[u8]>,
    bundle_id: &str,
    plugins: &[PluginManifest],
    signer: SigningState,
    notes: &mut Vec<String>,
) -> Result<Option<String>, String> {
    let requested = merge_ios_entitlements(plugins);
    if requested.is_none() && profile.is_none() {
        return Ok(None);
    }
    let mut entitlements = match &requested {
        Some(xml) => plist::Value::from_reader_xml(xml.as_bytes())
            .map_err(|e| format!("plugin entitlements: {e}"))?
            .into_dictionary()
            .unwrap_or_default(),
        None => plist::Dictionary::new(),
    };
    if entitlements.contains_key(APS) {
        let service = if signer == SigningState::ReleaseSigned { "production" } else { "development" };
        entitlements.insert(APS.into(), service.into());
    }
    if let Some(profile) = profile {
        refuse_profile_without_push(profile, plugins)?;
        add_profile_entitlements(&mut entitlements, profile, bundle_id, notes)?;
    }
    let mut xml = Vec::new();
    plist::Value::Dictionary(entitlements)
        .to_writer_xml(&mut xml)
        .map_err(|e| format!("failed to write entitlements: {e}"))?;
    String::from_utf8(xml).map(Some).map_err(|e| e.to_string())
}

/// Refuses, before anything is compiled, an app that asks for push and a profile that does not allow it.
/// Such an app is signed with an entitlement no phone accepts, or runs and never gets a token.
pub(crate) fn refuse_profile_without_push(profile: &[u8], plugins: &[PluginManifest]) -> Result<(), String> {
    let asks = plugins.iter().any(|plugin| plugin.ios.entitlements.contains_key(APS));
    let profile = parse_mobileprovision(profile).map_err(|e| e.to_string())?;
    if !asks || profile.entitlements.contains_key(APS) {
        return Ok(());
    }
    let wildcard = if profile.bundle_id_pattern.ends_with('*') {
        " (it is for every app of the team, and Apple allows push only for an app ID of its own)"
    } else {
        ""
    };
    Err(format!(
        "blocked: the app asks for push, and provisioning profile `{}` does not allow it{wildcard}. Turn Push \
         Notifications on for the app ID in Apple's developer portal and make the profile again, or take \"push\" out \
         of [sdk] enabled in scion.toml",
        profile.name
    ))
}

/// Ties `entitlements` to the provisioning profile the app is signed for.
fn add_profile_entitlements(
    entitlements: &mut plist::Dictionary,
    profile: &[u8],
    bundle_id: &str,
    notes: &mut Vec<String>,
) -> Result<(), String> {
    let profile = parse_mobileprovision(profile).map_err(|e| e.to_string())?;
    if !profile.matches_bundle_id(bundle_id) {
        return Err(format!(
            "provisioning profile `{}` is for {}, not {bundle_id}",
            profile.name, profile.bundle_id_pattern
        ));
    }
    for (key, _) in entitlements.iter().filter(|(key, _)| !profile.entitlements.contains_key(key)) {
        notes.push(format!("warning: provisioning profile `{}` does not grant `{key}`", profile.name));
    }
    let prefix = profile.primary_prefix().ok_or("the provisioning profile names no team")?;
    entitlements.insert("application-identifier".into(), format!("{prefix}.{bundle_id}").into());
    for key in ["com.apple.developer.team-identifier", "get-task-allow", "beta-reports-active"] {
        if let Some(value) = profile.entitlements.get(key) {
            entitlements.insert(key.into(), value.clone());
        }
    }
    if let Some(service) = profile.entitlements.get(APS).filter(|_| entitlements.contains_key(APS)) {
        entitlements.insert(APS.into(), service.clone());
    }
    Ok(())
}

/// Flags that used to take a password, and the variable that takes it now.
const SECRET_FLAGS: [(&str, &str); 3] = [
    ("--p12-password", "SCION_IOS_P12_PASSWORD"),
    ("--ks-pass", "SCION_ANDROID_KEYSTORE_PASS"),
    ("--key-pass", "SCION_ANDROID_KEY_PASS"),
];

/// Refuses a password on the command line, which every user of the machine can read.
pub fn refuse_secret_arguments(args: &[String]) -> Result<(), String> {
    let flag_of = |arg: &String| arg.split('=').next().unwrap_or_default().to_string();
    let given = SECRET_FLAGS.iter().find(|(flag, _)| args.iter().any(|arg| flag_of(arg) == *flag));
    match given {
        Some((flag, var)) => Err(format!(
            "{flag} would show the password to every process on this machine; set {var}, or {var}_FILE \
             to a file that holds it"
        )),
        None => Ok(()),
    }
}

/// The secret in the environment variable `var`, or in the file that `<var>_FILE` names.
pub(crate) fn secret(var: &str) -> Result<Option<String>, String> {
    if let Ok(value) = std::env::var(var) {
        return Ok(Some(value));
    }
    let file = format!("{var}_FILE");
    std::env::var_os(&file).map(|path| read_secret(&file, Path::new(&path))).transpose()
}

/// The contents of `path`, without the line break an editor leaves at the end.
fn read_secret(var: &str, path: &Path) -> Result<String, String> {
    fs::read_to_string(path)
        .map(|text| text.trim_end_matches(['\r', '\n']).to_string())
        .map_err(|e| format!("cannot read the file {var} names: {e}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ship::TempDirGuard;

    thread_local! {
        /// Whether this test takes any certificate for one of Apple's.
        pub(crate) static TRUSTS_ITS_OWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// A provisioning profile for the App Store.
    pub(crate) fn profile(app_id: &str, extra: &str) -> Vec<u8> {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict>\
             <key>Name</key><string>Demo</string>\
             <key>TeamIdentifier</key><array><string>TEAM123456</string></array>\
             <key>ApplicationIdentifierPrefix</key><array><string>TEAM123456</string></array>\
             <key>Entitlements</key><dict>\
             <key>application-identifier</key><string>TEAM123456.{app_id}</string>\
             <key>com.apple.developer.team-identifier</key><string>TEAM123456</string>\
             <key>beta-reports-active</key><true/><key>get-task-allow</key><false/>\
             <key>keychain-access-groups</key><array><string>TEAM123456.*</string></array>\
             </dict>{extra}</dict></plist>"
        )
        .into_bytes()
    }

    #[test]
    fn a_state_is_named_as_the_report_and_the_documentation_name_it() {
        let name = |state| serde_json::to_value(state).unwrap();
        assert_eq!(name(SigningState::AdHocSigned), "ad-hoc-signed");
        assert_eq!(name(SigningState::StoreReady), "store-ready");
    }

    #[test]
    fn only_an_apple_distribution_certificate_makes_an_ios_release() {
        use CodeSigningCertificateExtension::{
            AppleDeveloperCertificateSubmission as Distribution, DeveloperIdApplication, IPhoneDeveloper,
        };
        assert_eq!(apple_state(true, &[Distribution], false), SigningState::ReleaseSigned);
        assert_eq!(apple_state(true, &[Distribution], true), SigningState::DevelopmentSigned);
        assert_eq!(apple_state(true, &[IPhoneDeveloper], false), SigningState::DevelopmentSigned);
        assert_eq!(apple_state(true, &[DeveloperIdApplication], false), SigningState::DebugSigned);
        // The extensions are for anyone to write into a certificate of their own.
        assert_eq!(apple_state(false, &[Distribution], false), SigningState::DebugSigned);
    }

    #[test]
    fn a_debug_key_is_one_however_it_was_given_and_no_other_key_is() {
        for name in ["Android Debug", "Scion AdHoc", "Scion Debug"] {
            assert_eq!(android_state(Some(name)), SigningState::DebugSigned, "{name}");
        }
        for name in [Some("Example Ltd"), Some("Debug Ltd"), Some("Example (debug)"), Some("AdHoc Studio"), Some(""), None] {
            assert_eq!(android_state(name), SigningState::ReleaseSigned, "{name:?}");
        }
    }

    #[test]
    fn a_device_profile_is_not_a_store_profile() {
        let gaps = |bytes: &[u8]| profile_gaps(&parse_mobileprovision(bytes).unwrap(), "com.example.app");
        assert_eq!(gaps(&profile("com.example.app", "")), Vec::<String>::new());
        assert!(gaps(&profile("com.example.other", ""))[0].contains("for com.example.app"));
        let devices = "<key>ProvisionedDevices</key><array><string>UDID</string></array>";
        assert!(gaps(&profile("com.example.*", devices))[0].contains("is for devices"));
    }

    #[test]
    fn an_app_is_signed_for_its_profile() {
        let mut notes = Vec::new();
        let xml = app_entitlements(Some(&profile("com.example.*", "")), "com.example.app", &[], SigningState::ReleaseSigned, &mut notes)
            .unwrap()
            .unwrap();
        let entitlements = plist::Value::from_reader_xml(xml.as_bytes()).unwrap().into_dictionary().unwrap();
        let text = |key: &str| entitlements.get(key).and_then(plist::Value::as_string);
        assert_eq!(text("application-identifier"), Some("TEAM123456.com.example.app"));
        assert_eq!(text("com.apple.developer.team-identifier"), Some("TEAM123456"));
        assert_eq!(entitlements.get("get-task-allow").and_then(plist::Value::as_boolean), Some(false));
        // Only what the app asked for: a profile grants more than that.
        assert!(!entitlements.contains_key("keychain-access-groups"));

        let other = app_entitlements(Some(&profile("com.other", "")), "com.example.app", &[], SigningState::ReleaseSigned, &mut notes);
        assert!(other.unwrap_err().contains("com.other"));
        assert_eq!(app_entitlements(None, "com.example.app", &[], SigningState::ReleaseSigned, &mut notes), Ok(None));
    }

    /// `sdk::push` asks for `development` in every build. A package signed with a store profile got it.
    #[test]
    fn the_push_service_follows_from_the_signature_and_not_from_who_asks() {
        let plugins = |asked: Option<&str>| {
            let mut plugin = PluginManifest { name: "push".into(), ..PluginManifest::default() };
            if let Some(service) = asked {
                plugin.ios.entitlements.insert(APS.into(), service.into());
            }
            [plugin]
        };
        let granting = |service: &str| {
            let profile = String::from_utf8(profile("com.example.app", "")).unwrap();
            let grant = format!("<key>beta-reports-active</key><true/><key>{APS}</key><string>{service}</string>");
            profile.replace("<key>beta-reports-active</key><true/>", &grant).into_bytes()
        };
        let signed = |asked: Option<&str>, profile: Option<&[u8]>, signer: SigningState| {
            let mut notes = Vec::new();
            let xml = app_entitlements(profile, "com.example.app", &plugins(asked), signer, &mut notes).unwrap()?;
            let entitlements = plist::Value::from_reader_xml(xml.as_bytes()).unwrap().into_dictionary().unwrap();
            entitlements.get(APS).and_then(plist::Value::as_string).map(str::to_string)
        };
        use SigningState::{AdHocSigned, DevelopmentSigned, ReleaseSigned};
        for asked in ["development", "production"] {
            for service in ["development", "production"] {
                // The profile is what Apple's push service goes by.
                let profile = granting(service);
                assert_eq!(signed(Some(asked), Some(&profile), ReleaseSigned).as_deref(), Some(service), "{asked}");
            }
            for (signer, service) in [(ReleaseSigned, "production"), (DevelopmentSigned, "development"), (AdHocSigned, "development")] {
                assert_eq!(signed(Some(asked), None, signer).as_deref(), Some(service), "{asked}, {signer:?}");
            }
        }
        // An app that did not ask gets none, whatever the profile would grant.
        assert_eq!(signed(None, Some(&granting("production")), ReleaseSigned), None);

        // P5: a profile without push was a line among the notes, and the package was made all the same.
        let refused = |id: &str, asked| refuse_profile_without_push(&profile(id, ""), &plugins(asked));
        let why = refused("com.example.app", Some("development")).unwrap_err();
        assert!(why.starts_with("blocked: ") && why.contains("`Demo`"), "{why}");
        assert!(refused("com.example.*", Some("development")).unwrap_err().contains("an app ID of its own"));
        assert_eq!(refused("com.example.app", None), Ok(()));
        let mut notes = Vec::new();
        let made = app_entitlements(Some(&profile("com.example.app", "")), "com.example.app", &plugins(Some("development")), ReleaseSigned, &mut notes);
        assert!(made.unwrap_err().starts_with("blocked: "));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_state_of_an_app_is_read_from_its_signature() {
        use crate::ship::{IosBundleSpec, IosSigningConfig, generate_ios_release_plist, sign_ios_app_bundle};

        let dir = TempDirGuard::new("signing_state").unwrap();
        let app = dir.path().join("Demo.app");
        fs::create_dir_all(&app).unwrap();
        let spec = IosBundleSpec {
            executable: "demo".into(),
            app_name: "Demo".into(),
            bundle_id: "com.example.app".into(),
            short_version: "1.0.0".into(),
            build_version: "1".into(),
            min_ios_version: "15.0".into(),
        };
        fs::write(app.join("Info.plist"), generate_ios_release_plist(&spec)).unwrap();
        fs::write(app.join("demo"), fs::read("/usr/bin/true").unwrap()).unwrap();

        let bundle_id = spec.bundle_id.clone();
        sign_ios_app_bundle(&app, &IosSigningConfig::AdHoc { bundle_id: bundle_id.clone() }).unwrap();
        let report = inspect_app(&app, &bundle_id).unwrap();
        assert_eq!((report.state, report.certificate), (SigningState::AdHocSigned, None));
        assert!(report.missing.iter().any(|gap| gap.contains("Apple Distribution")));
        assert!(report.missing.iter().any(|gap| gap.contains("provisioning profile")));
        assert!(report.missing.iter().any(|gap| gap.contains("app icon")));

        // A certificate anyone can make, named as Apple names its own.
        let (cert_path, key_path) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
        let made = Command::new("/usr/bin/openssl")
            .args(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2"])
            .args(["-subj", "/CN=Apple Distribution: Example (TEAM123456)"])
            .arg("-keyout")
            .arg(&key_path)
            .arg("-out")
            .arg(&cert_path)
            .output()
            .unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let signing = IosSigningConfig::CertAndKey { cert_path, key_path, bundle_id: bundle_id.clone() };
        sign_ios_app_bundle(&app, &signing).unwrap();
        let report = inspect_app(&app, &bundle_id).unwrap();
        assert_eq!(report.state, SigningState::DebugSigned);
        assert_eq!(report.certificate.as_deref(), Some("Apple Distribution: Example (TEAM123456)"));
    }

    #[test]
    fn the_state_of_a_bundle_is_read_from_its_signature() {
        let (Some(keytool), Some(_)) = (find_jdk_tool("keytool"), find_jdk_tool("jarsigner")) else {
            eprintln!("skipped: no JDK");
            return;
        };
        let dir = TempDirGuard::new("aab_signature").unwrap();
        let bundle = dir.path().join("app.aab");
        let add = |name: &str| {
            fs::write(dir.path().join(name), name).unwrap();
            let zip = Command::new("zip").args(["-q", "app.aab", name]).current_dir(dir.path()).status();
            assert!(zip.unwrap().success());
        };
        let sign = |name: &str, days: &str| {
            let _ = fs::remove_file(&bundle);
            add("one");
            let keystore = dir.path().join(format!("{name}.jks"));
            let made = Command::new(&keytool)
                .args(["-genkeypair", "-storepass", "throwaway", "-alias", "key", "-keyalg", "RSA"])
                .args(["-validity", days, "-dname", &format!("CN={name}"), "-keystore"])
                .arg(&keystore)
                .output()
                .unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stdout));
            let mut opts = ShipOptions::new(ShipPlatform::Android, "demo", dir.path().to_path_buf());
            opts.keystore_path = Some(keystore);
            opts.keystore_alias = Some("key".into());
            opts.keystore_pass = Some(scion_core::Redacted::new("throwaway".to_string()));
            crate::ship::sign_aab(&bundle, &opts).unwrap();
            inspect_android(&bundle, AndroidFormat::Aab)
        };

        let release = sign("Example Ltd", "10000").unwrap();
        assert_eq!(release.state, SigningState::ReleaseSigned);
        assert_eq!(release.certificate.as_deref(), Some("Example Ltd"));
        assert_eq!(release.missing, Vec::<String>::new());
        assert!(release.unproven.iter().any(|gap| gap.contains("upload key")));

        // A file added after signing.
        add("two");
        assert!(inspect_android(&bundle, AndroidFormat::Aab).unwrap_err().contains("not signed as a whole"));

        let expiring = sign("Short Ltd", "30").unwrap();
        assert!(expiring.missing[0].contains("2033"));
        // A debug key given as if it were the release key.
        let debug = sign("Android Debug", "10000").unwrap();
        assert_eq!(debug.state, SigningState::DebugSigned);
        assert!(debug.missing[0].contains("release key"));

        fs::remove_file(&bundle).unwrap();
        add("one");
        assert!(inspect_android(&bundle, AndroidFormat::Aab).is_err());
    }

    #[test]
    fn a_password_is_not_taken_from_the_command_line() {
        let refused = |arg: &str| {
            refuse_secret_arguments(&["--platform".to_string(), arg.to_string(), "hunter2".to_string()])
        };
        for (flag, var) in SECRET_FLAGS {
            let error = refused(flag).unwrap_err();
            assert!(error.contains(var) && !error.contains("hunter2"), "{error}");
            let error = refused(&format!("{flag}=hunter3")).unwrap_err();
            assert!(!error.contains("hunter3"), "{error}");
        }
        assert_eq!(refused("--keystore"), Ok(()));
    }

    #[test]
    fn a_secret_file_may_end_in_a_line_break() {
        let dir = TempDirGuard::new("secret").unwrap();
        let file = dir.path().join("pass");
        fs::write(&file, " a b \r\n").unwrap();
        assert_eq!(read_secret("X_FILE", &file).as_deref(), Ok(" a b "));
        assert!(read_secret("X_FILE", &dir.path().join("absent")).unwrap_err().contains("X_FILE"));
    }
}
