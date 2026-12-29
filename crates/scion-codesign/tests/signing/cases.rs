// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Bundles signed the same way every time.
//!
//! The including module brings the signing crate into scope as `codesign`, with its `x509-certificate` as `x509`, so the same cases can be
//! compiled against `apple-codesign` 0.29.0 to record what it produces.

use super::codesign::{
    CodeSignatureFlags, SettingsScope, SigningSettings, UnifiedSigner,
    cryptography::{PrivateKey, parse_pfx_data},
};
use super::x509::CapturedX509Certificate;
use chrono::TimeZone;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// An RSA key with a self-signed certificate. RSA PKCS#1 v1.5 signatures do not vary between runs.
const RSA_P12: &[u8] = include_bytes!("../../src/apple-codesign-testuser.p12");
/// A certificate Apple issued. It takes part in the requirements and the chain; the key is not its
/// own, so a bundle signed with it verifies nowhere.
const APPLE_ISSUED: &[u8] = include_bytes!("../../src/testdata/apple-signed-apple-development.cer");

pub const ENTITLEMENTS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>application-identifier</key><string>TEAM123456.dev.scion.fixture</string>
<key>get-task-allow</key><true/>
<key>keychain-access-groups</key><array><string>TEAM123456.*</string></array>
</dict></plist>"#;

pub fn info_plist(id: &str, executable: &str, kind: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{id}</string>
<key>CFBundleExecutable</key><string>{executable}</string>
<key>CFBundlePackageType</key><string>{kind}</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>CFBundleVersion</key><string>1</string>
</dict></plist>"#
    )
}

/// An app with a localized resource, a plain resource and a framework whose binary holds two
/// architectures and an iOS version old enough to need SHA-1 digests too.
pub fn write_app(dir: &Path) -> PathBuf {
    let app = dir.join("App.app");
    let kit = app.join("Frameworks/Kit.framework");
    fs::create_dir_all(app.join("en.lproj")).unwrap();
    fs::create_dir_all(&kit).unwrap();
    fs::write(app.join("App"), include_bytes!("fixture/App")).unwrap();
    fs::write(
        app.join("Info.plist"),
        info_plist("dev.scion.fixture", "App", "APPL"),
    )
    .unwrap();
    fs::write(
        app.join("en.lproj/Text.strings"),
        "\"hello\" = \"Hello\";\n",
    )
    .unwrap();
    fs::write(app.join("logo.txt"), "logo\n").unwrap();
    fs::write(kit.join("Kit"), include_bytes!("fixture/Kit")).unwrap();
    fs::write(
        kit.join("Info.plist"),
        info_plist("dev.scion.kit", "Kit", "FMWK"),
    )
    .unwrap();
    app
}

pub fn sign(app: &Path, settings: SigningSettings) {
    UnifiedSigner::new(settings)
        .sign_path_in_place(app)
        .unwrap();
}

/// No certificate, as `--allow-adhoc` signs.
pub fn ad_hoc(dir: &Path) -> PathBuf {
    let app = write_app(dir);
    sign(&app, ad_hoc_settings());
    app
}

pub fn ad_hoc_settings() -> SigningSettings<'static> {
    let mut settings = SigningSettings::default();
    settings
        .set_entitlements_xml(SettingsScope::Main, ENTITLEMENTS)
        .unwrap();
    settings
}

fn with_rsa_key(dir: &Path, certificate: Option<CapturedX509Certificate>, flags: bool) -> PathBuf {
    let app = write_app(dir);
    let (own, key) = parse_pfx_data(RSA_P12, "password123").unwrap();
    let mut settings = SigningSettings::default();
    settings.set_signing_key(key.as_key_info_signer(), certificate.unwrap_or(own));
    settings.chain_apple_certificates();
    settings.set_team_id_from_signing_certificate();
    settings.set_signing_time(chrono::Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap());
    settings
        .set_entitlements_xml(SettingsScope::Main, ENTITLEMENTS)
        .unwrap();
    if flags {
        settings.set_code_signature_flags(SettingsScope::Main, CodeSignatureFlags::RUNTIME);
    }
    sign(&app, settings);
    app
}

/// An RSA key from a `.p12`, as a user's own certificate is loaded.
pub fn rsa_p12(dir: &Path) -> PathBuf {
    with_rsa_key(dir, None, false)
}

/// Requirements and chain derived from a certificate Apple issued, with the hardened runtime.
pub fn apple_issued(dir: &Path) -> PathBuf {
    let certificate = CapturedX509Certificate::from_der(APPLE_ISSUED).unwrap();
    with_rsa_key(dir, Some(certificate), true)
}

/// Every file of the bundle, sorted, with the SHA-256 of its content.
pub fn digests(app: &Path) -> Vec<(String, String)> {
    let mut files: Vec<_> = walkdir::WalkDir::new(app)
        .into_iter()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| {
            let name = entry
                .path()
                .strip_prefix(app)
                .unwrap()
                .display()
                .to_string();
            let content = fs::read(entry.path()).unwrap();
            let digest = ring::digest::digest(&ring::digest::SHA256, &content);
            (name, hex::encode(digest))
        })
        .collect();
    files.sort();
    files
}
