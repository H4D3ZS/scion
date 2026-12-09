//! Store submission audits: ELF page alignment, Android and iOS manifests, Mach-O build versions,
//! and the `scion doctor` / `scion ship` gates built on them.

use std::fs;
use std::path::PathBuf;

use scion_cli::doctor::run_doctor_in;
use scion_cli::plugin::{PluginManifest, parse_plugin_manifest};
use scion_cli::ship::{
    ShipOptions, ShipPlatform, generate_ios_privacy_manifest, generate_ios_privacy_manifest_for,
    run_preflight, store_checks, verify_elf_16kb_alignment,
};
use scion_cli::store_audit::{
    MachoBuild, audit_android_manifest, audit_elf, audit_entitlements, audit_info_plist,
    audit_macho, audit_privacy_manifest, macho_build_versions,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("scion-audit-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn write(&self, path: &str, contents: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
        fs::write(&path, contents).expect("write fixture");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// ---- ELF ----

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;

/// A 64-bit little-endian ELF with one program header per `(type, alignment)`.
fn elf64(segments: &[(u32, u64)]) -> Vec<u8> {
    let mut elf = vec![0u8; 64];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    elf[32..40].copy_from_slice(&64u64.to_le_bytes());
    elf[54..56].copy_from_slice(&56u16.to_le_bytes());
    elf[56..58].copy_from_slice(&(segments.len() as u16).to_le_bytes());
    for (kind, align) in segments {
        let mut header = [0u8; 56];
        header[..4].copy_from_slice(&kind.to_le_bytes());
        header[48..].copy_from_slice(&align.to_le_bytes());
        elf.extend_from_slice(&header);
    }
    elf
}

#[test]
fn elf_passes_only_when_every_loadable_segment_is_16kb_aligned() {
    let aligned = elf64(&[(PT_LOAD, 0x4000), (PT_DYNAMIC, 8), (PT_LOAD, 0x10000)]);
    assert_eq!(verify_elf_16kb_alignment(&aligned), Ok(vec![0x4000, 0x10000]));

    for bad in [0u64, 0x1000, 0x3fff] {
        let elf = elf64(&[(PT_LOAD, 0x4000), (PT_LOAD, bad)]);
        assert!(verify_elf_16kb_alignment(&elf).is_err(), "{bad:#x}");
    }
    assert!(verify_elf_16kb_alignment(&elf64(&[(PT_DYNAMIC, 0x4000)])).is_err());
}

#[test]
fn elf_parser_rejects_malformed_files_without_panicking() {
    let valid = elf64(&[(PT_LOAD, 0x4000), (PT_LOAD, 0x4000)]);
    for len in 0..valid.len() {
        assert!(verify_elf_16kb_alignment(&valid[..len]).is_err(), "cut at {len}");
    }
    // Offsets that overflow when the parser adds to them.
    for offset in [u64::MAX, u64::MAX - 55, u64::MAX - 56, 1 << 63] {
        let mut elf = valid.clone();
        elf[32..40].copy_from_slice(&offset.to_le_bytes());
        assert!(verify_elf_16kb_alignment(&elf).is_err(), "{offset:#x}");
    }
    for index in 0..valid.len() {
        for value in [0, 0x7f, 0xff] {
            let mut elf = valid.clone();
            elf[index] = value;
            let _ = verify_elf_16kb_alignment(&elf);
        }
    }
}

#[test]
fn elf_audit_names_the_library_and_exempts_32_bit() {
    let dir = TempDir::new("elf");
    let bad = dir.write("libbad.so", elf64(&[(PT_LOAD, 0x1000)]));
    let errors = audit_elf(&bad).errors;
    assert!(errors[0].contains("libbad.so") && errors[0].contains("16 KB"), "{errors:?}");

    let mut arm32 = elf64(&[(PT_LOAD, 0x1000)]);
    arm32[4] = 1;
    assert!(audit_elf(&dir.write("lib32.so", arm32)).passed());
    assert!(!audit_elf(&dir.write("text.so", b"not a library")).passed());
    assert!(!audit_elf(&dir.0.join("missing.so")).passed());
}

// ---- Android manifest ----

fn manifest(sdk: &str, components: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?>\n<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\
         {sdk}<application>{components}</application></manifest>"
    )
}

const SDK: &str = r#"<uses-sdk android:minSdkVersion="24" android:targetSdkVersion="36"/>"#;

#[test]
fn every_component_with_an_intent_filter_must_set_exported() {
    let filter = "<intent-filter><action android:name=\"x\"/></intent-filter>";
    for tag in ["activity", "activity-alias", "service", "receiver"] {
        let implicit = format!("<{tag} android:name=\".C\">{filter}</{tag}>");
        let errors = audit_android_manifest(&manifest(SDK, &implicit)).errors;
        assert!(
            errors.len() == 1 && errors[0].contains(tag) && errors[0].contains(".C"),
            "{tag}: {errors:?}"
        );
        for value in ["true", "false"] {
            let explicit =
                format!("<{tag} android:exported=\"{value}\" android:name=\".C\">{filter}</{tag}>");
            assert!(audit_android_manifest(&manifest(SDK, &explicit)).passed(), "{tag}");
        }
    }
}

#[test]
fn exported_is_judged_per_component() {
    let components = r#"
        <!-- <receiver android:name=".Commented"><intent-filter/></receiver> -->
        <service android:name=".NoFilter"><meta-data android:name="m"/></service>
        <activity android:name=".Good" android:exported="true"><intent-filter/></activity>
        <receiver android:name=".Bad"><intent-filter/></receiver>
        <service android:name=".Empty"/>
        <receiver android:name=".Typo" android:exported="yes"><intent-filter/></receiver>"#;
    let errors = audit_android_manifest(&manifest(SDK, components)).errors;
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors[0].contains(".Bad") && errors[1].contains(".Typo"));
}

#[test]
fn sdk_levels_must_be_present_supported_and_ordered() {
    let uses = |min: &str, target: &str| {
        let sdk = format!(
            "<uses-sdk android:minSdkVersion=\"{min}\" android:targetSdkVersion=\"{target}\"/>"
        );
        audit_android_manifest(&manifest(&sdk, "")).errors.len()
    };
    assert_eq!(uses("24", "36"), 0);
    assert_eq!(uses("23", "36"), 1);
    assert_eq!(uses("24", "35"), 1);
    assert_eq!(uses("37", "36"), 1);
    assert_eq!(uses("x", "36"), 1);
    assert_eq!(audit_android_manifest(&manifest("<uses-sdk/>", "")).errors.len(), 2);
    assert_eq!(audit_android_manifest(&manifest("", "")).errors.len(), 1);
}

#[test]
fn broken_manifests_fail() {
    for xml in ["", "hello", "<manifest><application></manifest>", "<manifest>", "<other/>"] {
        assert!(!audit_android_manifest(xml).passed(), "{xml:?}");
    }
}

// ---- iOS ----

fn plugin(body: &str) -> PluginManifest {
    parse_plugin_manifest(&format!("[plugin]\nname = \"p\"\n{body}")).expect("plugin manifest")
}

#[test]
fn generated_privacy_manifests_cover_what_they_must() {
    let plain = generate_ios_privacy_manifest();
    assert!(audit_privacy_manifest(&plain, &[]).passed());

    let plugins = [
        plugin("[ios]\nprivacy_api_types = [\"NSPrivacyAccessedAPICategoryActiveKeyboards=54BD.1\"]"),
        plugin("[ios.entitlements]\n\"com.apple.security.application-groups\" = [\"group.a\"]"),
    ];
    // The plain manifest misses what the plugins use; the one generated for them does not.
    let errors = audit_privacy_manifest(&plain, &plugins).errors;
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors[0].contains("ActiveKeyboards") && errors[1].contains("UserDefaults"));
    let complete = generate_ios_privacy_manifest_for(&plugins);
    assert_eq!(audit_privacy_manifest(&complete, &plugins).errors, [] as [&str; 0]);
}

#[test]
fn privacy_audit_rejects_missing_unknown_and_malformed_entries() {
    let plain = generate_ios_privacy_manifest();
    for (broken, expected) in [
        (plain.replace("C617.1", "XXXX.1"), "XXXX.1"),
        (plain.replace("CategoryDiskSpace", "CategoryTypo"), "CategoryTypo"),
        (plain.replace("<string>35F9.1</string>", ""), "SystemBootTime"),
        (plain.replace("</plist>", ""), "property list"),
        (String::new(), "property list"),
        ("<plist version=\"1.0\"><array/></plist>".to_string(), "dictionary"),
    ] {
        let errors = audit_privacy_manifest(&broken, &[]).errors;
        assert!(errors.iter().any(|e| e.contains(expected)), "{expected}: {errors:?}");
    }
    // A typo in a plugin's own declaration is caught, not silently shipped.
    let typo = [plugin("[ios]\nprivacy_api_types = [\"NSPrivacyAccessedAPICategoryTypo=1.1\"]")];
    assert!(!audit_privacy_manifest(&generate_ios_privacy_manifest_for(&typo), &typo).passed());
}

#[test]
fn undeclared_tracking_is_a_warning() {
    let ads = [plugin("[ios.info_plist]\nNSUserTrackingUsageDescription = \"Ads\"")];
    let audit = audit_privacy_manifest(&generate_ios_privacy_manifest_for(&ads), &ads);
    assert!(audit.passed());
    assert_eq!(audit.warnings.len(), 1);
}

fn info_plist(changes: &[(&str, &str)]) -> String {
    let mut keys = vec![
        ("CFBundleIdentifier", "com.example.my-app"),
        ("CFBundleExecutable", "my-app"),
        ("CFBundleShortVersionString", "1.2.3"),
        ("CFBundleVersion", "42"),
        ("MinimumOSVersion", "15.0"),
    ];
    for (key, value) in changes {
        keys.retain(|(k, _)| k != key);
        keys.push((key, value));
    }
    let body: String = keys
        .iter()
        .map(|(k, v)| format!("<key>{k}</key><string>{v}</string>"))
        .collect();
    format!("<plist version=\"1.0\"><dict>{body}</dict></plist>")
}

#[test]
fn info_plist_identifiers_and_versions_are_checked() {
    assert_eq!(audit_info_plist(&info_plist(&[])).errors, [] as [&str; 0]);
    for change in [
        ("CFBundleIdentifier", "com.example.my_app"),
        ("CFBundleIdentifier", "myapp"),
        ("CFBundleIdentifier", "com..app"),
        ("CFBundleIdentifier", "com.example.*"),
        ("CFBundleExecutable", ""),
        ("CFBundleShortVersionString", "1.2.3-beta"),
        ("CFBundleVersion", "1.2.3.4"),
        ("MinimumOSVersion", "12.4"),
        ("MinimumOSVersion", "latest"),
        ("NSCameraUsageDescription", "  "),
    ] {
        let errors = audit_info_plist(&info_plist(&[change])).errors;
        assert!(errors.len() == 1 && errors[0].contains(change.0), "{change:?}: {errors:?}");
    }
    assert!(!audit_info_plist("<plist><dict>").passed());
}

#[test]
fn entitlements_must_be_a_well_formed_property_list() {
    let wrap = |body: &str| format!("<plist version=\"1.0\"><dict>{body}</dict></plist>");
    for good in [
        "<key>aps-environment</key><string>production</string>",
        "<key>com.apple.developer.healthkit</key><true/>",
        "<key>com.apple.security.application-groups</key><array><string>group.a</string></array>",
        "",
    ] {
        assert!(audit_entitlements(&wrap(good)).passed(), "{good}");
    }
    for bad in [
        "<key>aps-environment</key><string></string>",
        "<key>com.apple.security.application-groups</key><array/>",
        "<key>has space</key><true/>",
        "<key>aps-environment</key>",
        "<string>no key</string>",
        "<key>a</key><true>",
    ] {
        assert!(!audit_entitlements(&wrap(bad)).passed(), "{bad}");
    }
}

// ---- Mach-O ----

const IOS: u32 = 2;
const IOS_SIMULATOR: u32 = 7;

/// A 64-bit Mach-O with an unrelated load command, then `LC_BUILD_VERSION` when `build` is given.
fn macho(build: Option<(u32, (u32, u32, u32))>) -> Vec<u8> {
    let mut out = vec![0u8; 32];
    out[..4].copy_from_slice(&0xfeed_facfu32.to_le_bytes());
    out[16..20].copy_from_slice(&(1 + u32::from(build.is_some())).to_le_bytes());
    let mut words = vec![0x1b, 24, 0, 0, 0, 0]; // LC_UUID
    if let Some((platform, (major, minor, patch))) = build {
        words.extend([0x32, 24, platform, major << 16 | minor << 8 | patch, 0, 0]);
    }
    out.extend(words.into_iter().flat_map(u32::to_le_bytes));
    out
}

fn fat(slices: &[Vec<u8>]) -> Vec<u8> {
    let be = |value: usize| (value as u32).to_be_bytes();
    let mut out = [0xcafe_babeu32.to_be_bytes(), be(slices.len())].concat();
    let mut offset = 8 + 20 * slices.len();
    for slice in slices {
        out.extend([be(0), be(0), be(offset), be(slice.len()), be(0)].concat());
        offset += slice.len();
    }
    out.extend(slices.concat());
    out
}

#[test]
fn macho_must_be_built_for_devices_no_newer_than_the_minimum_os() {
    let device = macho(Some((IOS, (13, 2, 1))));
    assert_eq!(
        macho_build_versions(&device),
        Ok(vec![Some(MachoBuild {
            platform: IOS,
            min_os: (13, 2, 1),
        })])
    );
    assert!(audit_macho(&device, "15.0").passed());
    assert!(audit_macho(&device, "13.2.1").passed());
    assert!(!audit_macho(&device, "13.2").passed());
    assert!(!audit_macho(&device, "").passed());
    assert!(!audit_macho(&macho(Some((IOS_SIMULATOR, (13, 0, 0)))), "15.0").passed());
    assert!(!audit_macho(&macho(None), "15.0").passed());

    // Every architecture counts.
    assert!(audit_macho(&fat(&[device.clone(), device.clone()]), "15.0").passed());
    assert!(!audit_macho(&fat(&[device, macho(None)]), "15.0").passed());
}

#[test]
fn macho_parser_rejects_malformed_files_without_panicking() {
    for valid in [macho(Some((IOS, (15, 0, 0)))), fat(&[macho(Some((IOS, (15, 0, 0))))])] {
        for len in 0..valid.len() - 8 {
            assert!(!audit_macho(&valid[..len], "15.0").passed(), "cut at {len}");
        }
        for index in 0..valid.len() {
            for value in [0, 0x7f, 0xff] {
                let mut bytes = valid.clone();
                bytes[index] = value;
                let _ = macho_build_versions(&bytes);
            }
        }
    }
    // A zero-length load command must not loop forever.
    let mut stuck = macho(None);
    stuck[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    stuck[36..40].fill(0);
    assert!(macho_build_versions(&stuck).is_err());
}

// ---- Gates ----

fn app(dir: &TempDir) {
    dir.write("Cargo.toml", "[package]\nname = \"demo\"\n[dependencies]\nscion-ui = \"0.1\"\n");
    dir.write("src/lib.rs", "");
}

#[test]
fn doctor_audits_the_project_it_is_pointed_at() {
    let dir = TempDir::new("doctor");
    app(&dir);
    let store = |dir: &TempDir| {
        let report = run_doctor_in(&dir.0);
        report
            .checks
            .into_iter()
            .filter(|check| check.name.starts_with("store:"))
            .collect::<Vec<_>>()
    };
    let checks = store(&dir);
    assert_eq!(checks.len(), 4);
    assert!(checks.iter().all(|check| check.ok), "{checks:?}");

    // Files that never ship in an app.
    for path in [".venv/lib/x86_64/ext.so", "tools/python.so", "target/arm64-v8a/lib.so"] {
        dir.write(path, b"not an Android library");
    }
    assert!(run_doctor_in(&dir.0).checks.iter().all(|c| c.ok || !c.name.starts_with("store:")));

    dir.write("jniLibs/arm64-v8a/libvendor.so", elf64(&[(PT_LOAD, 0x1000)]));
    let failed: Vec<_> = store(&dir).into_iter().filter(|check| !check.ok).collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].name, "store:android-16kb-pages");
    assert!(failed[0].detail.contains("libvendor.so"));
    assert!(!failed[0].optional);
    assert!(!run_doctor_in(&dir.0).all_ok);
}

#[test]
fn doctor_outside_a_project_checks_only_the_toolchain() {
    let dir = TempDir::new("empty");
    let report = run_doctor_in(&dir.0);
    assert!(report.checks.iter().all(|check| !check.name.starts_with("store:")));
}

#[test]
fn underscored_crate_names_get_a_valid_bundle_identifier() {
    let dir = TempDir::new("underscore");
    dir.write("Cargo.toml", "[package]\nname = \"my_app\"\n");
    let opts = ShipOptions::new(ShipPlatform::Ios, "my_app", dir.0.clone());
    assert_eq!(opts.resolved_bundle_id(), "com.scion.my-app");
    assert!(store_checks(&opts).expect("no plugins").iter().all(|check| check.ok));
}

#[test]
fn doctor_audits_plugins_as_they_will_ship() {
    let dir = TempDir::new("plugins");
    app(&dir);
    dir.write(
        "plugins/push/scion-plugin.toml",
        "[plugin]\nname = \"push\"\n[ios.entitlements]\naps-environment = \"\"\n[android]\n\
         activities = ['<receiver android:name=\".Push\"><intent-filter/></receiver>']\n",
    );
    let failing = |platform| {
        let opts = ShipOptions::new(platform, "demo", dir.0.clone());
        let checks = store_checks(&opts).expect("plugins parse");
        let failed = checks.into_iter().filter(|c| !c.ok);
        failed.map(|c| c.name).collect::<Vec<_>>()
    };
    assert_eq!(failing(ShipPlatform::Android), ["store:android-manifest"]);
    assert_eq!(failing(ShipPlatform::Ios), ["store:ios-entitlements"]);
}

#[test]
fn ship_preflight_stops_on_a_store_violation() {
    let dir = TempDir::new("ship");
    app(&dir);
    let mut opts = ShipOptions::new(ShipPlatform::Ios, "demo", dir.0.clone());
    opts.dry_run = true;
    opts.static_check_only = true;
    opts.bundle_id = Some("bad_id".into());
    let error = run_preflight(&opts).expect_err("invalid bundle identifier");
    assert!(error.contains("store:ios-info-plist") && error.contains("bad_id"), "{error}");
}
