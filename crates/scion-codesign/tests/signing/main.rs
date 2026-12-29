// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Signs whole bundles and checks them against `apple-codesign` 0.29.0 and against Apple's
//! `codesign`.

mod cases;
use scion_codesign as codesign;
use x509_certificate as x509;

use std::path::{Path, PathBuf};

/// `<case> <sha256> <file>` for every file `apple-codesign` 0.29.0 left in the signed bundles.
const RECORDED: &str = include_str!("apple-codesign-0.29.0.txt");

fn assert_as_recorded(case: &str, sign: fn(&Path) -> PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let app = sign(dir.path());
    let now: Vec<String> = cases::digests(&app)
        .into_iter()
        .map(|(file, digest)| format!("{case} {digest} {file}"))
        .collect();
    let recorded: Vec<&str> = RECORDED
        .lines()
        .filter(|line| line.split(' ').next() == Some(case))
        .collect();
    assert_eq!(recorded.len(), 8);
    assert_eq!(now, recorded);
}

#[test]
fn ad_hoc_output_is_unchanged() {
    assert_as_recorded("ad_hoc", cases::ad_hoc);
}

#[test]
fn rsa_p12_output_is_unchanged() {
    assert_as_recorded("rsa_p12", cases::rsa_p12);
}

#[test]
fn apple_issued_output_is_unchanged() {
    assert_as_recorded("apple_issued", cases::apple_issued);
}

#[test]
fn signing_again_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let app = cases::ad_hoc(dir.path());
    let first = cases::digests(&app);
    cases::sign(&app, cases::ad_hoc_settings());
    assert_eq!(cases::digests(&app), first);
}

/// `strip` and some linkers leave the load command of a signature without the signature.
#[test]
fn an_empty_signature_is_none() {
    const LC_CODE_SIGNATURE: u32 = 0x1d;
    let dir = tempfile::tempdir().unwrap();
    let mut binary = std::fs::read(cases::ad_hoc(dir.path()).join("App")).unwrap();
    let is_signed = |binary: &[u8]| {
        let file = codesign::MachFile::parse(binary).unwrap();
        let signature = file.nth_macho(0).unwrap().code_signature().unwrap();
        signature.is_some()
    };
    assert!(is_signed(&binary));

    let word = |at: usize| u32::from_le_bytes(binary[at..at + 4].try_into().unwrap());
    let mut command = 32;
    while word(command) != LC_CODE_SIGNATURE {
        command += word(command + 4) as usize;
    }
    binary[command + 12..command + 16].fill(0);
    assert!(!is_signed(&binary));
}

#[cfg(target_os = "macos")]
mod with_apple_codesign {
    use super::*;
    use codesign::{
        create_self_signed_code_signing_certificate, cryptography::InMemoryPrivateKey,
        CertificateProfile, SettingsScope, SigningSettings, UnifiedSigner,
    };
    use x509::{EcdsaCurve, KeyAlgorithm};

    /// Whether Apple's `codesign` accepts the bundle and the framework inside it.
    fn verify(app: &Path) -> Result<(), String> {
        let output = std::process::Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict", "--verbose=2"])
            .arg(app)
            .output()
            .unwrap();
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).into_owned())
        }
    }

    /// What Apple's `codesign` reads from the signature of the bundle.
    fn display(app: &Path, args: &[&str]) -> String {
        let output = std::process::Command::new("/usr/bin/codesign")
            .arg("--display")
            .args(args)
            .arg(app)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8([output.stdout, output.stderr].concat()).unwrap()
    }

    #[test]
    fn accepts_an_ad_hoc_signature() {
        let dir = tempfile::tempdir().unwrap();
        verify(&cases::ad_hoc(dir.path())).unwrap();
    }

    #[test]
    fn accepts_an_rsa_signature() {
        let dir = tempfile::tempdir().unwrap();
        verify(&cases::rsa_p12(dir.path())).unwrap();
    }

    /// ECDSA signatures are random, so this is the only check of a whole signature made with one.
    #[test]
    fn accepts_a_p256_signature() {
        let dir = tempfile::tempdir().unwrap();
        let app = cases::write_app(dir.path());
        let (certificate, pair) = create_self_signed_code_signing_certificate(
            KeyAlgorithm::Ecdsa(EcdsaCurve::Secp256r1),
            CertificateProfile::AppleDevelopment,
            "TEAM123456",
            "Fixture",
            "US",
            chrono::Duration::days(1),
        )
        .unwrap();
        // Through our own key type, which is what loading a `.p12` or a `.p8` gives.
        let key =
            InMemoryPrivateKey::from_pkcs8_der(pair.to_pkcs8_one_asymmetric_key_der()).unwrap();
        let mut settings = SigningSettings::default();
        settings.set_signing_key(&key, certificate);
        UnifiedSigner::new(settings)
            .sign_path_in_place(&app)
            .unwrap();
        verify(&app).unwrap();
    }

    #[test]
    fn rejects_a_bundle_changed_after_signing() {
        let dir = tempfile::tempdir().unwrap();
        let app = cases::rsa_p12(dir.path());
        std::fs::write(app.join("logo.txt"), "other\n").unwrap();
        let error = verify(&app).unwrap_err();
        assert!(
            error.contains("sealed resource is missing or invalid"),
            "{error}"
        );
    }
    #[test]
    fn accepts_an_extension_with_a_framework_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let app = cases::write_app(dir.path());
        let extension = app.join("PlugIns/Share.appex");
        std::fs::create_dir_all(extension.join("Frameworks")).unwrap();
        std::fs::copy(app.join("App"), extension.join("Share")).unwrap();
        std::fs::write(
            extension.join("Info.plist"),
            cases::info_plist("dev.scion.fixture.share", "Share", "XPC!"),
        )
        .unwrap();
        std::fs::rename(
            app.join("Frameworks/Kit.framework"),
            extension.join("Frameworks/Kit.framework"),
        )
        .unwrap();
        cases::sign(&app, cases::ad_hoc_settings());
        verify(&app).unwrap();
        verify(&extension).unwrap();
    }

    #[test]
    fn seals_a_file_that_is_no_code_where_code_is_expected() {
        // Only a bundle in the layout of macOS expects code anywhere.
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Mac.app");
        let contents = app.join("Contents");
        std::fs::create_dir_all(contents.join("MacOS")).unwrap();
        std::fs::create_dir_all(contents.join("Frameworks")).unwrap();
        let phone_app = cases::write_app(dir.path());
        std::fs::copy(phone_app.join("App"), contents.join("MacOS/App")).unwrap();
        std::fs::copy(phone_app.join("Info.plist"), contents.join("Info.plist")).unwrap();
        let note = contents.join("Frameworks/note.txt");
        std::fs::write(&note, "note\n").unwrap();
        cases::sign(&app, cases::ad_hoc_settings());
        verify(&app).unwrap();
        std::fs::write(&note, "other\n").unwrap();
        verify(&app).unwrap_err();
    }

    #[test]
    fn reads_the_identifier_it_was_given() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("program");
        std::fs::copy(cases::write_app(dir.path()).join("App"), &program).unwrap();
        let mut settings = SigningSettings::default();
        settings.set_binary_identifier(SettingsScope::Main, "dev.scion.other");
        cases::sign(&program, settings);
        let shown = display(&program, &["--verbose"]);
        assert!(shown.contains("Identifier=dev.scion.other\n"), "{shown}");
    }

    #[test]
    fn reads_the_requirement_and_entitlements_that_were_signed() {
        let dir = tempfile::tempdir().unwrap();
        let app = cases::apple_issued(dir.path());
        let shown = display(&app, &["--requirements", "-"]);
        let requirement = shown.lines().find(|line| line.contains("designated =>"));
        let requirement = requirement.unwrap_or_else(|| panic!("{shown}"));
        assert!(
            requirement.contains("identifier \"dev.scion.fixture\" and anchor apple generic"),
            "{requirement}"
        );

        // Entitlements are read only from a valid signature, which that key does not make.
        let dir = tempfile::tempdir().unwrap();
        let app = cases::rsa_p12(dir.path());
        let shown = display(&app, &["--entitlements", "-", "--xml"]);
        let xml = &shown[shown.find("<?xml").unwrap()..=shown.rfind("</plist>").unwrap() + 7];
        let plist = |xml: &str| plist::Value::from_reader_xml(xml.as_bytes()).unwrap();
        assert_eq!(plist(xml), plist(cases::ENTITLEMENTS));
    }
}
