use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use scion_cli::ship::{
    AndroidFormat, AndroidReleaseSpec, AscCredentials, IosBundleSpec, ShipOptions, ShipPlatform,
    build_altool_upload_args, build_asc_jwt_unsigned_payload, build_tart_cloud_plan,
    generate_android_release_manifest, generate_ephemeral_xcodeproj, generate_ios_release_plist,
    inspect_zip_entries, package_ipa, run_preflight, run_ship, verify_release_profile,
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
    ] {
        assert!(xml.contains(expected), "missing manifest snippet: {expected}");
    }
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
