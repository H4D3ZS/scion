use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use scion_cli::plugin::{
    merge_android_manifest, merge_ios_entitlements, merge_ios_plist, parse_plugin_manifest,
    sha256_hex, verify_cached_plugin_artifact,
};
use scion_cli::sdk::{
    check_android_runner, inspect_sdk_status, verify_sdk_lockfile, write_sdk_lockfile,
};
use scion_cli::ship::{
    ANDROID_16KB_LINK_FLAG, AndroidFormat, AndroidReleaseSpec, AscCredentials, IosBundleSpec,
    ShipOptions, ShipPlatform, append_android_16kb_rustflags, build_altool_upload_args,
    build_asc_jwt_unsigned_payload, build_tart_cloud_plan, generate_android_release_manifest,
    generate_ephemeral_xcodeproj, generate_ios_privacy_manifest, generate_ios_release_plist,
    inspect_zip_entries, package_ipa, run_preflight, run_ship, verify_elf_16kb_alignment,
    verify_release_profile,
};
use serde_json::Value;

fn unique_temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("scion_ship_{prefix}_{nanos}"));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

#[test]
fn ios_release_plist_includes_mandatory_scene_manifest_and_metadata() {
    let spec = IosBundleSpec {
        executable: "hello-lippie".to_string(),
        app_name: "HelloLippie".to_string(),
        bundle_id: "com.scion.hello-lippie".to_string(),
        short_version: "1.2.3".to_string(),
        build_version: "42".to_string(),
        min_ios_version: "15.0".to_string(),
    };
    let plist = generate_ios_release_plist(&spec);
    for expected in [
        "<key>CFBundleExecutable</key>\n    <string>hello-lippie</string>",
        "<key>CFBundleIdentifier</key>\n    <string>com.scion.hello-lippie</string>",
        "<key>CFBundleShortVersionString</key>\n    <string>1.2.3</string>",
        "<key>CFBundleVersion</key>\n    <string>42</string>",
        "<key>DTPlatformName</key>\n    <string>iphoneos</string>",
        "<key>UIApplicationSceneManifest</key>",
        "<key>UIWindowSceneSessionRoleApplication</key>",
        "<string>Default Configuration</string>",
    ] {
        assert!(plist.contains(expected), "missing plist snippet: {expected}");
    }
}

#[test]
fn android_release_manifest_sets_non_debuggable_and_native_lib_metadata() {
    let spec = AndroidReleaseSpec {
        package_id: "com.scion.hello_lippie".to_string(),
        app_label: "HelloLippie".to_string(),
        native_lib: "hello_lippie".to_string(),
        version_name: "1.2.3".to_string(),
        version_code: 42,
    };
    let xml = generate_android_release_manifest(&spec);
    for expected in [
        r#"package="com.scion.hello_lippie""#,
        r#"android:versionCode="42""#,
        r#"android:versionName="1.2.3""#,
        r#"android:debuggable="false""#,
        r#"android:name="dev.scion.runner.ScionActivity""#,
        r#"android:name="scion.native_lib""#,
        r#"android:value="hello_lippie""#,
        r#"android:launchMode="singleTask""#,
    ] {
        assert!(xml.contains(expected), "missing manifest snippet: {expected}");
    }
}

#[test]
fn ship_refuses_a_build_number_it_cannot_use() {
    let tmp = unique_temp_dir("build_number");
    for args in [
        &["--build-number", "abc"][..],
        &["--build-number", "4294967296"],
        &["--build-number", "-1"],
        &["--build-number"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_scion"))
            .args(["ship", "--platform", "android", "--dry-run"])
            .args(args)
            .current_dir(&tmp)
            .output()
            .expect("run scion ship");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr.contains("--build-number expects"),
            "{args:?}: {stderr}"
        );
    }
    let _ = fs::remove_dir_all(&tmp);
}

/// What `scion ship` makes is signed and sent. An app named from another directory than its own had the identifier and the assets of
/// that one, and nothing said so.
#[test]
fn a_package_is_not_shipped_or_built_as_the_app_of_another_directory() {
    let tmp = unique_temp_dir("whose_identity");
    let write = |path: &str, text: &str| {
        fs::create_dir_all(tmp.join(path).parent().unwrap()).unwrap();
        fs::write(tmp.join(path), text).unwrap();
    };
    write("Cargo.toml", "[workspace]\nmembers = [\"apps/*\"]\nresolver = \"3\"\n");
    // Put together here: `scion check` takes a whole name in the source for a file that has to be there.
    write(&["assets", "mascot.webp"].join("/"), "of the repository");
    write("apps/travel/Cargo.toml", "[package]\nname = \"travel\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    write("apps/travel/src/lib.rs", "");
    write("apps/travel/scion.toml", "[app]\nbundle_id = \"dev.example.travel\"\n");
    let asked = [
        &["ship", "--platform", "android", "--dry-run", "--static-only", "--ad-hoc"][..],
        &["ship", "--platform", "ios", "--stage", "production", "--dry-run", "--static-only"],
        &["build", "--release", "--platform", "android"],
    ];
    for args in asked {
        let out = Command::new(env!("CARGO_BIN_EXE_scion")).args(args).args(["--package", "travel"]).current_dir(&tmp).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{args:?} went through and says:\n{}", String::from_utf8_lossy(&out.stdout));
        assert!(said.contains("nothing was built: `travel` is described in") && said.contains("apps/travel,"), "{args:?}: {said}");
        assert!(said.contains(tmp.file_name().unwrap().to_str().unwrap()) && said.contains("--dir"), "{args:?}: {said}");
    }
    // From its own directory it is itself.
    let app = ShipOptions::for_app(ShipPlatform::Android, "travel", tmp.join("apps/travel")).unwrap();
    assert_eq!(app.refuse_another_app(), Ok(()));
    assert_eq!(app.resolved_bundle_id(), "dev.example.travel");
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn ipa_zip_packaging_contains_payload_app_and_info_plist() {
    let tmp = unique_temp_dir("ipa_zip");
    let app_dir = tmp.join("Payload").join("HelloLippie.app");
    fs::create_dir_all(&app_dir).unwrap();

    let spec = IosBundleSpec {
        executable: "hello-lippie".to_string(),
        app_name: "HelloLippie".to_string(),
        bundle_id: "com.scion.hello-lippie".to_string(),
        short_version: "0.1.0".to_string(),
        build_version: "1".to_string(),
        min_ios_version: "15.0".to_string(),
    };
    fs::write(app_dir.join("Info.plist"), generate_ios_release_plist(&spec)).unwrap();
    fs::write(app_dir.join("PkgInfo"), b"APPL????").unwrap();
    fs::write(app_dir.join("hello-lippie"), b"mock-macho-bytes").unwrap();

    let out_ipa = tmp.join("out").join("hello-lippie.ipa");
    let size = package_ipa(&tmp, &out_ipa).expect("package .ipa");
    assert!(size > 0);

    let entries = inspect_zip_entries(&out_ipa).expect("inspect .ipa zip entries");
    assert!(
        entries.iter().any(|e| e == "Payload/HelloLippie.app/Info.plist"),
        "entries missing Info.plist: {entries:?}"
    );
    assert!(
        entries.iter().any(|e| e == "Payload/HelloLippie.app/hello-lippie"),
        "entries missing executable: {entries:?}"
    );
    assert!(
        entries.iter().any(|e| e == "Payload/HelloLippie.app/PkgInfo"),
        "entries missing PkgInfo: {entries:?}"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn ship_preflight_enforces_guardrails_and_verifies_release_profile() {
    // 1. Real workspace `[profile.release]` passes size/LTO/strip verification.
    let ws = workspace_root();
    let profile = verify_release_profile(&ws);
    assert!(profile.ok, "workspace profile check failed: {profile:?}");
    assert!(profile.has_opt_level_z);
    assert!(profile.has_lto);
    assert!(profile.has_strip_symbols);

    // 2. Dirty project containing a forbidden `.swift` file fails preflight fast.
    let dirty = unique_temp_dir("dirty_preflight");
    fs::write(
        dirty.join("Cargo.toml"),
        "[package]\nname = \"bad-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::create_dir_all(dirty.join("src")).unwrap();
    fs::write(dirty.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(dirty.join("App.swift"), "import SwiftUI\n").unwrap();

    let mut opts = ShipOptions::new(ShipPlatform::Ios, "bad-app", dirty.clone());
    opts.dry_run = true;
    opts.static_check_only = true;
    let err = run_preflight(&opts).expect_err("expected preflight to fail on .swift file");
    assert!(
        err.contains("scion check failed"),
        "unexpected preflight error: {err}"
    );

    let _ = fs::remove_dir_all(&dirty);
}

#[test]
fn ship_scaffolds_ephemeral_xcodeproj_asc_jwt_and_tart_cloud_plan() {
    let tmp = unique_temp_dir("scaffolds");
    let spec = IosBundleSpec {
        executable: "hello-lippie".to_string(),
        app_name: "HelloLippie".to_string(),
        bundle_id: "com.scion.hello-lippie".to_string(),
        short_version: "0.1.0".to_string(),
        build_version: "7".to_string(),
        min_ios_version: "15.0".to_string(),
    };
    let xcodeproj = generate_ephemeral_xcodeproj(&spec, &tmp).expect("ephemeral xcodeproj");
    let pbx = fs::read_to_string(xcodeproj.join("project.pbxproj")).unwrap();
    assert!(pbx.contains("PBXProject"));
    assert!(pbx.contains("com.scion.hello-lippie"));

    let creds = AscCredentials {
        key_id: "KEY1234567".to_string(),
        issuer_id: "11111111-2222-3333-4444-555555555555".to_string(),
        private_key_path: tmp.join("AuthKey_KEY1234567.p8"),
    };
    let jwt_payload = build_asc_jwt_unsigned_payload(&creds, 1_700_000_000);
    assert_eq!(jwt_payload.split('.').count(), 2);
    let altool_args = build_altool_upload_args(&tmp.join("hello-lippie.ipa"), &creds);
    assert!(altool_args.contains(&"--upload-app".to_string()));
    assert!(altool_args.contains(&"KEY1234567".to_string()));

    let mut cloud_opts = ShipOptions::new(ShipPlatform::Ios, "hello-lippie", workspace_root());
    cloud_opts.cloud = true;
    cloud_opts.tart_image = format!("ghcr.io/a/b@sha256:{}", "a".repeat(64));
    cloud_opts.ad_hoc = true;
    cloud_opts.dry_run = true;
    cloud_opts.static_check_only = true;
    let plan = build_tart_cloud_plan(&cloud_opts);
    assert!(plan.commands.iter().any(|c| c.starts_with("tart clone")));
    assert!(plan.commands.iter().any(|c| c.starts_with("tart run")));
    assert!(plan.commands.iter().any(|c| c.starts_with("tart exec")));
    assert!(plan.cleanup_command.starts_with("tart delete"));

    let report = run_ship(&cloud_opts).expect("cloud dry-run succeeds");
    assert!(report.ok);
    assert!(report.dry_run);
    assert_eq!(report.signing_mode, "cloud:tart");
    assert!(report.cloud_plan.is_some());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn scion_ship_cli_dry_run_outputs_valid_json_for_ios_and_android() {
    let bin = env!("CARGO_BIN_EXE_scion");
    let ws = workspace_root();

    for extra_args in [
        vec!["ship", "--platform", "ios", "--dry-run", "--ad-hoc", "--static-only"],
        vec![
            "ship",
            "--platform",
            "android",
            "--format",
            "apk",
            "--abi",
            "arm64-v8a,armeabi-v7a",
            "--dry-run",
            "--ad-hoc",
            "--static-only",
        ],
        vec![
            "ship",
            "--platform",
            "android",
            "--format",
            "aab",
            "--dry-run",
            "--ad-hoc",
            "--static-only",
        ],
    ] {
        let out = Command::new(bin)
            .args(&extra_args)
            .current_dir(&ws)
            .output()
            .expect("run scion ship --dry-run");
        assert!(
            out.status.success(),
            "scion {:?} failed: stderr={}",
            extra_args,
            String::from_utf8_lossy(&out.stderr)
        );
        let parsed: Value =
            serde_json::from_slice(&out.stdout).expect("valid JSON output from scion ship");
        assert_eq!(parsed["ok"], true);
        assert_eq!(parsed["dry_run"], true);
        assert_eq!(parsed["preflight"]["passed"], true);
        assert_eq!(parsed["preflight"]["verify"]["total_violations"], 0);
        assert_eq!(parsed["preflight"]["release_profile"]["ok"], true);
    }

    // Also confirm non-dry-run Android ship without --keystore or --ad-hoc fails cleanly.
    let mut opts = ShipOptions::new(ShipPlatform::Android, "hello-lippie", ws);
    opts.android_format = AndroidFormat::Apk;
    opts.static_check_only = true;
    let err = run_ship(&opts).expect_err("expected missing keystore error without --ad-hoc");
    assert!(
        err.contains("--keystore") && err.contains("--ad-hoc"),
        "unexpected error: {err}"
    );
}

fn synthetic_elf64_with_pt_load_align(p_align: u64) -> Vec<u8> {
    let mut buf = vec![0u8; 64 + 56];
    // ELF64 little-endian header
    buf[0..4].copy_from_slice(b"\x7fELF");
    buf[4] = 2; // ELFCLASS64
    buf[5] = 1; // ELFDATA2LSB
    buf[6] = 1; // EV_CURRENT
    buf[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff = 64
    buf[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize = 56
    buf[56..58].copy_from_slice(&1u16.to_le_bytes()); // e_phnum = 1

    // Program header #0: PT_LOAD (1)
    let ph = 64;
    buf[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes()); // p_type = PT_LOAD
    buf[ph + 48..ph + 56].copy_from_slice(&p_align.to_le_bytes());
    buf
}

#[test]
fn android_16kb_elf_alignment_checker_and_rustflags_injection() {
    assert_eq!(append_android_16kb_rustflags(None), ANDROID_16KB_LINK_FLAG);
    let combined = append_android_16kb_rustflags(Some("-D warnings"));
    assert!(combined.contains("-D warnings"));
    assert!(combined.contains("max-page-size=16384"));
    // Idempotent: never duplicates the flag.
    assert_eq!(append_android_16kb_rustflags(Some(&combined)), combined);

    let ok_elf = synthetic_elf64_with_pt_load_align(16_384);
    assert_eq!(verify_elf_16kb_alignment(&ok_elf).unwrap(), vec![16_384]);

    let aligned_64k = synthetic_elf64_with_pt_load_align(65_536);
    assert_eq!(
        verify_elf_16kb_alignment(&aligned_64k).unwrap(),
        vec![65_536]
    );

    let bad_4k_elf = synthetic_elf64_with_pt_load_align(4_096);
    let err = verify_elf_16kb_alignment(&bad_4k_elf).expect_err("4KB ELF must be rejected");
    assert!(
        err.contains("16 KB") && err.contains("4096"),
        "unexpected alignment error: {err}"
    );
}

#[test]
fn ios_privacy_manifest_covers_required_categories_and_validates_in_ipa() {
    let privacy = generate_ios_privacy_manifest();
    for required in [
        "<key>NSPrivacyTracking</key>",
        "<false/>",
        "NSPrivacyAccessedAPICategoryFileTimestamp",
        "C617.1",
        "NSPrivacyAccessedAPICategorySystemBootTime",
        "35F9.1",
        "NSPrivacyAccessedAPICategoryDiskSpace",
        "E174.1",
    ] {
        assert!(
            privacy.contains(required),
            "PrivacyInfo.xcprivacy missing {required}"
        );
    }

    let tmp = unique_temp_dir("ipa_privacy");
    let app_dir = tmp.join("Payload").join("HelloLippie.app");
    fs::create_dir_all(&app_dir).unwrap();
    let spec = IosBundleSpec {
        executable: "hello-lippie".to_string(),
        app_name: "HelloLippie".to_string(),
        bundle_id: "com.scion.hello-lippie".to_string(),
        short_version: "0.1.0".to_string(),
        build_version: "1".to_string(),
        min_ios_version: "15.0".to_string(),
    };
    fs::write(app_dir.join("Info.plist"), generate_ios_release_plist(&spec)).unwrap();
    fs::write(app_dir.join("PrivacyInfo.xcprivacy"), &privacy).unwrap();
    fs::write(app_dir.join("PkgInfo"), b"APPL????").unwrap();
    fs::write(app_dir.join("hello-lippie"), b"mock-macho").unwrap();

    let out_ipa = tmp.join("hello-lippie.ipa");
    package_ipa(&tmp, &out_ipa).expect("package ipa with privacy manifest");
    let entries = inspect_zip_entries(&out_ipa).expect("inspect zip");
    assert!(
        entries
            .iter()
            .any(|e| e == "Payload/HelloLippie.app/PrivacyInfo.xcprivacy"),
        "expected PrivacyInfo.xcprivacy in .ipa: {entries:?}"
    );
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn scion_plugin_toml_parses_verifies_sha256_and_merges_ios_and_android_manifests() {
    let toml_src = r#"
[plugin]
name = "scion-camera-auth"
version = "1.2.0"

[ios]
xcframework_url = "https://cdn.scion.dev/plugins/camera-1.2.0.xcframework.zip"
xcframework_sha256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"

[ios.info_plist]
NSCameraUsageDescription = "Take profile photos"
NSFaceIDUsageDescription = "Unlock secure vault"

[ios.entitlements]
aps-environment = "production"

[android]
permissions = [
    "android.permission.CAMERA",
    "android.permission.ACCESS_FINE_LOCATION",
]
activities = [
    "<activity android:name=\"dev.scion.camera.CaptureActivity\" android:exported=\"false\" />",
]
aar_url = "https://cdn.scion.dev/plugins/camera-1.2.0.aar"
aar_sha256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
"#;

    let manifest = parse_plugin_manifest(toml_src).expect("parse scion-plugin.toml");
    assert_eq!(manifest.name, "scion-camera-auth");
    assert_eq!(manifest.version, "1.2.0");
    assert_eq!(
        manifest.ios.info_plist.get("NSCameraUsageDescription").map(String::as_str),
        Some("Take profile photos")
    );
    assert_eq!(manifest.android.permissions.len(), 2);
    assert_eq!(manifest.android.activities.len(), 1);

    // Pure-Rust SHA-256 verification against known FIPS 180-4 test vectors.
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    let tmp = unique_temp_dir("plugin_sha");
    let fake_archive = tmp.join("empty.aar");
    fs::write(&fake_archive, b"").unwrap();
    verify_cached_plugin_artifact(
        &fake_archive,
        manifest.android.aar_sha256.as_deref().unwrap(),
    )
    .expect("matching SHA-256 passes");
    assert!(verify_cached_plugin_artifact(&fake_archive, "0000").is_err());

    // Merge into iOS Info.plist + Entitlements.plist (idempotent).
    let ios_spec = IosBundleSpec {
        executable: "hello-lippie".to_string(),
        app_name: "HelloLippie".to_string(),
        bundle_id: "com.scion.hello-lippie".to_string(),
        short_version: "0.1.0".to_string(),
        build_version: "1".to_string(),
        min_ios_version: "15.0".to_string(),
    };
    let merged_plist = merge_ios_plist(&generate_ios_release_plist(&ios_spec), std::slice::from_ref(&manifest));
    assert!(merged_plist.contains("<key>NSCameraUsageDescription</key>"));
    assert!(merged_plist.contains("<string>Take profile photos</string>"));
    assert!(merged_plist.contains("<key>NSFaceIDUsageDescription</key>"));
    let merged_twice = merge_ios_plist(&merged_plist, std::slice::from_ref(&manifest));
    assert_eq!(merged_plist, merged_twice);

    let ent = merge_ios_entitlements(std::slice::from_ref(&manifest)).expect("entitlements plist");
    assert!(ent.contains("<key>aps-environment</key>"));
    assert!(ent.contains("<string>production</string>"));

    // Merge into AndroidManifest.xml (idempotent).
    let android_spec = AndroidReleaseSpec {
        package_id: "com.scion.hello_lippie".to_string(),
        app_label: "HelloLippie".to_string(),
        native_lib: "hello_lippie".to_string(),
        version_name: "0.1.0".to_string(),
        version_code: 1,
    };
    let merged_xml = merge_android_manifest(
        &generate_android_release_manifest(&android_spec),
        std::slice::from_ref(&manifest),
    );
    assert!(merged_xml.contains(r#"<uses-permission android:name="android.permission.CAMERA" />"#));
    assert!(merged_xml.contains(
        r#"<uses-permission android:name="android.permission.ACCESS_FINE_LOCATION" />"#
    ));
    assert!(merged_xml.contains("dev.scion.camera.CaptureActivity"));
    let merged_xml_twice = merge_android_manifest(&merged_xml, std::slice::from_ref(&manifest));
    assert_eq!(merged_xml, merged_xml_twice);

    // Android 13 and later ignore this one, so it is not declared for them.
    let mut photos = manifest;
    photos.android.permissions = vec![
        "android.permission.READ_EXTERNAL_STORAGE".to_string(),
        "android.permission.WRITE_EXTERNAL_STORAGE".to_string(),
    ];
    let limited = merge_android_manifest(
        "<manifest><application></application></manifest>",
        &[photos],
    );
    assert!(limited.contains(
        r#"<uses-permission android:name="android.permission.READ_EXTERNAL_STORAGE" android:maxSdkVersion="32" />"#
    ), "{limited}");
    assert!(limited.contains(
        r#"<uses-permission android:name="android.permission.WRITE_EXTERNAL_STORAGE" android:maxSdkVersion="28" />"#
    ), "{limited}");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn scion_sdk_lockfile_pins_verifies_and_detects_runner_tampering() {
    let tmp = unique_temp_dir("sdk_lock");
    let ios_dir = tmp.join("templates").join("ios-shell.app");
    let android_dir = tmp.join("templates").join("android-runner");
    fs::create_dir_all(&ios_dir).unwrap();
    fs::create_dir_all(&android_dir).unwrap();
    fs::write(ios_dir.join("Info.plist"), "<plist/>").unwrap();
    fs::write(android_dir.join("ScionActivity.aar"), b"aar-bytes-v1").unwrap();
    fs::write(android_dir.join("classes.dex"), b"dex-bytes-v1").unwrap();

    let status_says = |json: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_scion"));
        command.args(["sdk", "status", "--dir"]).arg(&tmp).args(json.then_some("--json"));
        let out = command.output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
    };

    // Missing lockfile fails `verify_sdk_lockfile`, and `scion sdk status`.
    assert!(verify_sdk_lockfile(&tmp).is_err());
    let (passed, _, why) = status_says(false);
    assert!(!passed && why.contains("missing") && why.contains("scion.lock"), "{why}");

    // Pin creates scion.lock and verify passes.
    let pinned = write_sdk_lockfile(&tmp).expect("write scion.lock");
    assert_eq!(pinned.schema_version, 1);
    let status = inspect_sdk_status(&tmp).expect("inspect sdk status");
    assert!(status.ok);
    assert!(status.lockfile_exists);
    assert_eq!(status.artifacts.len(), 3);
    assert!(verify_sdk_lockfile(&tmp).is_ok());
    assert!(status_says(false).0 && status_says(true).0);

    // Tampering with ScionActivity.aar triggers immediate checksum mismatch.
    fs::write(android_dir.join("ScionActivity.aar"), b"tampered-aar").unwrap();
    let err = verify_sdk_lockfile(&tmp).expect_err("tampered runner must fail verify");
    assert!(err.contains("android_aar"), "unexpected sdk error: {err}");
    for json in [false, true] {
        let (passed, shown, why) = status_says(json);
        assert!(!passed && why.contains("android_aar") && !why.contains("android_dex"), "{why}");
        // What it prints for a reader or a script is still there.
        assert!(shown.contains(if json { "\"ok\": false" } else { "[DIFF] android_aar" }), "{shown}");
    }

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn a_runner_older_than_its_sources_is_refused_until_it_is_rebuilt() {
    let tmp = unique_temp_dir("sdk_stale");
    let write = |path: &str, contents: &str| {
        let path = tmp.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    };
    write("templates/ios-shell.app/Info.plist", "<plist/>");
    write("templates/android-runner/ScionActivity.aar", "aar-1");
    write("templates/android-runner/classes.dex", "dex-1");
    write(
        "templates/android-runner/AndroidManifest.xml",
        "<manifest/>\n",
    );
    write("templates/android-runner/src/b/B.java", "class B {}\n");
    write("templates/android-runner/src/a/A.java", "class A {}\n");

    // The digest scripts/build-android-runner.sh computes for these files.
    let pinned = write_sdk_lockfile(&tmp).unwrap();
    assert_eq!(
        pinned.android_sources_sha256.as_deref(),
        Some("12f3ab96c9b17a13c9d8876235a8ac9f00a1fe1ed306d22ec4f6fdc88e0dc1f1")
    );
    verify_sdk_lockfile(&tmp).unwrap();
    check_android_runner(&tmp).unwrap();

    for (path, changed, original) in [
        (
            "templates/android-runner/src/a/A.java",
            "class A { int x; }\n",
            "class A {}\n",
        ),
        (
            "templates/android-runner/AndroidManifest.xml",
            "<manifest a=\"\"/>\n",
            "<manifest/>\n",
        ),
    ] {
        write(path, changed);
        // Pinning the same binaries again does not vouch for the new sources.
        write_sdk_lockfile(&tmp).unwrap();
        for err in [
            verify_sdk_lockfile(&tmp).unwrap_err(),
            check_android_runner(&tmp).unwrap_err(),
        ] {
            assert!(
                err.contains("scripts/build-android-runner.sh"),
                "{path}: {err}"
            );
        }
        write(path, original);
        verify_sdk_lockfile(&tmp).unwrap();
    }

    // A lockfile from before the sources were pinned says nothing about them.
    let lock = fs::read_to_string(tmp.join("scion.lock")).unwrap();
    let old: String = lock
        .lines()
        .filter(|l| !l.starts_with("android_sources"))
        .map(|l| format!("{l}\n"))
        .collect();
    write("scion.lock", &old);
    assert!(verify_sdk_lockfile(&tmp).is_err() && check_android_runner(&tmp).is_err());

    // Without the sources the pinned binaries still have to be the ones here.
    fs::remove_dir_all(tmp.join("templates/android-runner/src")).unwrap();
    check_android_runner(&tmp).unwrap();
    write("templates/android-runner/classes.dex", "dex-2");
    assert!(check_android_runner(&tmp).is_err());

    let _ = fs::remove_dir_all(&tmp);
}
