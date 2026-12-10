//! End-to-end tests for `scion plugin <search|info|add>`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use scion_cli::check::run_check;
use scion_cli::plugin::{
    PluginOrigin, add_plugins, discover_app_plugins, discover_plugins, merge_android_manifest, merge_ios_entitlements,
    merge_ios_plist,
};

/// A scratch app directory, removed on drop.
struct App(PathBuf);

impl App {
    /// Creates an app whose `[dependencies]` holds `dependency`.
    fn new(tag: &str, dependency: &str) -> Self {
        let app = Self(std::env::temp_dir().join(format!("scion_plugin_{tag}_{}", std::process::id())));
        let _ = fs::remove_dir_all(&app.0);
        app.write(
            "Cargo.toml",
            &format!(
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{dependency}\n\n[profile.dev]\ndebug = false\n"
            ),
        );
        app.write("src/lib.rs", "#![forbid(unsafe_code)]\n");
        app
    }

    /// Creates an app that depends on this repository's Scion crates by path.
    fn local(tag: &str) -> Self {
        let path = crates_dir().join("scion-platform");
        Self::new(tag, &format!("scion-platform = {{ path = {path:?} }}"))
    }

    fn write(&self, path: &str, contents: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize().unwrap()
}

fn scion(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scion"))
        .args(args)
        .output()
        .expect("run scion")
}

fn stdout(args: &[&str]) -> String {
    let output = scion(args);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "scion {args:?}: {stderr}");
    String::from_utf8(output.stdout).unwrap()
}

fn stderr_of_failure(args: &[&str]) -> String {
    let output = scion(args);
    assert!(!output.status.success(), "scion {args:?} should fail");
    String::from_utf8(output.stderr).unwrap()
}

/// Parses the TOML subset `scion plugin add` writes, so that duplicate tables or keys (which
/// make a file invalid) fail the test.
fn tables(src: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current = String::new();
    for line in src.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = name.to_string();
            let previous = out.insert(current.clone(), BTreeMap::new());
            assert!(previous.is_none(), "duplicate table [{current}]");
            continue;
        }
        let (key, value) = line.split_once('=').unwrap_or_else(|| panic!("bad line: {line}"));
        let key = key.trim().trim_matches('"').to_string();
        let previous = out
            .get_mut(&current)
            .unwrap_or_else(|| panic!("key outside a table: {line}"))
            .insert(key.clone(), value.trim().to_string());
        assert!(previous.is_none(), "duplicate key {key} in [{current}]");
    }
    out
}

#[test]
fn add_wires_three_tiers_into_an_app_that_compiles() {
    let app = App::local("e2e");
    app.write("scion.toml", "[links]\nscheme = \"demo\" # keep me\n");
    let dir = app.0.to_str().unwrap();
    let output = stdout(&["plugin", "add", "paymongo", "biometrics", "mapbox", "--dir", dir]);
    for expected in ["+ paymongo: generated", "PAYMONGO_PUBLIC_KEY", "MBXAccessToken", "link a native adapter"] {
        assert!(output.contains(expected), "missing {expected} in:\n{output}");
    }

    let cargo = tables(&app.read("Cargo.toml"));
    let dependencies = &cargo["dependencies"];
    assert_eq!(dependencies.len(), 4);
    assert!(dependencies.contains_key("scion-platform"));
    for slug in ["paymongo", "biometrics", "mapbox"] {
        let name = format!("scion-plugin-{slug}");
        let path = format!(".scion/plugins/{name}");
        assert_eq!(dependencies[&name], format!("{{ path = \"{path}\" }}"));
        assert!(app.0.join(path).join("src/lib.rs").is_file());
    }

    let scion_toml = app.read("scion.toml");
    assert!(scion_toml.starts_with("[links]\nscheme = \"demo\" # keep me\n"));
    let config = tables(&scion_toml);
    assert_eq!(config["plugins.paymongo"]["tier"], "\"A\"");
    assert_eq!(config["plugins.paymongo"]["secrets"], "[\"PAYMONGO_PUBLIC_KEY\"]");
    assert!(config["plugins.biometrics.ios.info_plist"].contains_key("NSFaceIDUsageDescription"));
    assert_eq!(
        config["plugins.biometrics.android"]["permissions"],
        "[\"android.permission.USE_BIOMETRIC\", \"android.permission.USE_FINGERPRINT\"]"
    );
    assert!(config["plugins.mapbox.ios.info_plist"].contains_key("NSLocationWhenInUseUsageDescription"));
    let allowed: Vec<_> = config["ota.allowed_plugins"].iter().collect();
    assert_eq!(allowed.len(), 3);
    assert!(allowed.iter().all(|(_, value)| *value == "true"));

    // The plugins reach the merged Info.plist and AndroidManifest.xml exactly once.
    let plugins = discover_plugins(&app.0).unwrap();
    let plist = merge_ios_plist("<dict>\n</dict>\n", &plugins);
    for key in ["NSFaceIDUsageDescription", "NSLocationWhenInUseUsageDescription", "MBXAccessToken"] {
        assert_eq!(plist.matches(&format!("<key>{key}</key>")).count(), 1, "{key}");
    }
    let manifest = merge_android_manifest("<manifest>\n<application>\n</application>\n</manifest>", &plugins);
    for permission in ["INTERNET", "USE_BIOMETRIC", "ACCESS_FINE_LOCATION"] {
        let name = format!("android.permission.{permission}\"");
        assert_eq!(manifest.matches(&name).count(), 1, "{permission}");
    }

    // Generated crates pass the app's own guardrails.
    let report = run_check(&app.0, false);
    assert!(report.passed, "{:?}", report.diagnostics);

    // Adding again changes nothing.
    let (cargo, scion_toml) = (app.read("Cargo.toml"), app.read("scion.toml"));
    let again = stdout(&["plugin", "add", "mapbox", "paymongo", "mapbox", "--dir", dir]);
    assert!(again.contains("+ mapbox: kept"));
    assert_eq!(app.read("Cargo.toml"), cargo);
    assert_eq!(app.read("scion.toml"), scion_toml);

    // The app compiles and drives all three through their mocks.
    app.write(
        "src/lib.rs",
        r#"#![forbid(unsafe_code)]

#[test]
fn drives_every_tier() {
    use scion_plugin_paymongo::json;

    let (payments, http) = scion_plugin_paymongo::MockPlugin::new()
        .with_response("/payment_methods", 200, &json!({ "id": "pm_1" }))
        .build();
    assert_eq!(payments.create_payment_method(&json!({})).unwrap()["id"], "pm_1");
    assert!(http.recorded_requests()[0].url.ends_with("/payment_methods"));

    let (biometrics, _) = scion_plugin_biometrics::MockPlugin::new()
        .with_response("authenticate", json!({ "ok": true }))
        .build();
    assert_eq!(biometrics.authenticate(&json!({})).unwrap()["ok"], true);

    let (map, native) = scion_plugin_mapbox::MockPlugin::new().build();
    map.set_camera(&json!({ "zoom": 12 })).unwrap();
    assert_eq!(native.recorded_calls()[0].0, "set_camera");
}
"#,
    );
    // Build the versions this repository locks, rather than whatever is newest.
    fs::copy(crates_dir().join("../Cargo.lock"), app.0.join("Cargo.lock")).unwrap();
    let target = app.0.join("target");
    let build = Command::new(env!("CARGO"))
        .args(["test", "--quiet", "--lib"])
        .current_dir(&app.0)
        .env("CARGO_TARGET_DIR", target)
        .env("RUSTC_WRAPPER", "")
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
}

#[test]
fn add_is_all_or_nothing() {
    let app = App::local("atomic");
    let before = app.read("Cargo.toml");
    let dir = app.0.to_str().unwrap();
    let error = stderr_of_failure(&["plugin", "add", "paymongo", "biometric", "--dir", dir]);
    assert!(error.contains("did you mean: biometrics"), "{error}");
    let error = stderr_of_failure(&["plugin", "add", "../../evil", "--dir", dir]);
    assert!(error.contains("no plugin called"), "{error}");
    assert_eq!(app.read("Cargo.toml"), before);
    assert!(!app.0.join(".scion").exists());
    assert!(!app.0.join("scion.toml").exists());

    // An inline allow-list would collide with the table this command writes.
    app.write("scion.toml", "[ota]\nallowed_plugins = [\"x\"]\n");
    let error = stderr_of_failure(&["plugin", "add", "paymongo", "--dir", dir]);
    assert!(error.contains("[ota.allowed_plugins]"), "{error}");
    assert_eq!(app.read("Cargo.toml"), before);

    // Virtual workspaces and missing manifests are not apps.
    app.write("Cargo.toml", "[workspace]\nmembers = []\n");
    assert!(stderr_of_failure(&["plugin", "add", "paymongo", "--dir", dir]).contains("--dir"));
    fs::remove_file(app.0.join("Cargo.toml")).unwrap();
    stderr_of_failure(&["plugin", "add", "paymongo", "--dir", dir]);
    stderr_of_failure(&["plugin", "add"]);
}

#[test]
fn add_prefers_hand_crafted_crates_and_respects_existing_choices() {
    let app = App::local("handcrafted");
    app.write(
        "plugins/nfc/Cargo.toml",
        "[package]\nname = \"my-nfc\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
    );
    app.write(
        "plugins/nfc/scion-plugin.toml",
        "[plugin]\nname = \"my-nfc\"\n[ios.info_plist]\nNFCReaderUsageDescription = \"Custom.\"\n",
    );
    app.write("scion.toml", "[ota.allowed_plugins]\nnfc = false\n");

    let added = add_plugins(&app.0, &["nfc"], false).unwrap();
    assert_eq!(added[0].origin, PluginOrigin::HandCrafted);
    assert_eq!(added[0].crate_name, "my-nfc");
    assert!(!app.0.join(".scion").exists());
    assert!(app.read("Cargo.toml").contains("my-nfc = { path = \"plugins/nfc\" }"));
    let config = tables(&app.read("scion.toml"));
    assert_eq!(config["ota.allowed_plugins"]["nfc"], "false", "an OTA opt-out survives");
    assert_eq!(
        config["plugins.nfc.ios.info_plist"]["NFCReaderUsageDescription"],
        "\"Custom.\""
    );
    let plugins = discover_plugins(&app.0).unwrap();
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0].name, "my-nfc");
}

#[test]
fn scion_toml_overrides_plugin_manifests() {
    let app = App::local("override");
    add_plugins(&app.0, &["hypertrack", "background-audio", "apple-auth", "ar-view", "livekit"], false).unwrap();

    let plugins = discover_plugins(&app.0).unwrap();
    let plist = merge_ios_plist("<dict>\n</dict>\n", &plugins);
    for mode in ["audio", "location"] {
        assert!(plist.contains(&format!("<string>{mode}</string>")), "{plist}");
    }
    assert_eq!(plist.matches("<key>UIBackgroundModes</key>").count(), 1);
    let entitlements = merge_ios_entitlements(&plugins).unwrap();
    assert!(entitlements.contains("<key>com.apple.developer.applesignin</key>\n    <array>"));

    // Dropping a permission and rewording a description in scion.toml takes effect.
    let edited = app
        .read("scion.toml")
        .replace(", \"android.permission.ACCESS_BACKGROUND_LOCATION\"", "")
        .replace("Your location is used to show where you are and what is nearby.", "Reworded.")
        .replace("The camera is used to share your video during calls.", "Support calls.");
    app.write("scion.toml", &edited);
    let plugins = discover_plugins(&app.0).unwrap();
    let manifest = merge_android_manifest("<manifest><application></application></manifest>", &plugins);
    assert!(manifest.contains("ACCESS_FINE_LOCATION"));
    assert!(!manifest.contains("ACCESS_BACKGROUND_LOCATION"));
    let plist = merge_ios_plist("<dict></dict>", &plugins);
    assert!(plist.contains("<string>Reworded.</string>"));
    // LiveKit's reworded text beats AR View's default, although AR View sorts first.
    assert!(plist.contains("<string>Support calls.</string>"), "{plist}");
    assert_eq!(plist.matches("<key>NSCameraUsageDescription</key>").count(), 1);
}

#[test]
fn force_regenerates_but_a_plain_add_keeps_local_edits() {
    let app = App::local("force");
    add_plugins(&app.0, &["haptics"], false).unwrap();
    let lib = ".scion/plugins/scion-plugin-haptics/src/lib.rs";
    let original = app.read(lib);
    app.write(lib, "// edited\n");
    assert_eq!(add_plugins(&app.0, &["haptics"], false).unwrap()[0].origin, PluginOrigin::Existing);
    assert_eq!(app.read(lib), "// edited\n");
    assert_eq!(add_plugins(&app.0, &["haptics"], true).unwrap()[0].origin, PluginOrigin::Generated);
    assert_eq!(app.read(lib), original);
}

#[test]
fn generated_crates_copy_how_the_app_depends_on_scion() {
    let generated = |app: &App, root: &str| {
        add_plugins(&app.0.join(root), &["haptics"], false).unwrap();
        app.read(&format!("{root}.scion/plugins/scion-plugin-haptics/Cargo.toml"))
    };
    let published = App::new("published", "scion-ui = \"0.1\"");
    assert!(generated(&published, "").contains("scion-plugin = { version = \"0.1\" }"));

    let git = App::new("git", "scion-ui = { git = \"https://example.com/scion\", rev = \"abc\" }");
    assert!(generated(&git, "").contains(
        "scion-plugin = { git = \"https://example.com/scion\", rev = \"abc\" }"
    ));

    // A workspace member inheriting a path dependency gets a path relative to its new crate.
    let workspace = App::new("workspace", "");
    workspace.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"apps/demo\"]\n\n[workspace.dependencies]\nscion-ui = { path = \"vendor/scion-ui\" }\n",
    );
    for name in ["scion-ui", "scion-plugin"] {
        workspace.write(&format!("vendor/{name}/Cargo.toml"), "[package]\n");
    }
    workspace.write(
        "apps/demo/Cargo.toml",
        "[package]\nname = \"demo\"\n\n[dependencies]\nscion-ui.workspace = true\n",
    );
    assert!(generated(&workspace, "apps/demo/").contains(
        "scion-plugin = { path = \"../../../../../vendor/scion-plugin\" }"
    ));

    let unknown = App::new("unknown", "serde = \"1\"");
    assert!(add_plugins(&unknown.0, &["haptics"], false).unwrap_err().contains("add `scion`"));
    let umbrella = App::new("umbrella", "scion = \"0.1\"");
    assert!(generated(&umbrella, "").contains("scion-plugin = { version = \"0.1\" }"));
    let broken = App::new("broken", "scion-ui = { path = \"../nowhere/scion-ui\" }");
    assert!(add_plugins(&broken.0, &["haptics"], false).is_err());
}

#[test]
fn workspace_apps_share_generated_crates_and_ship_their_own_plugins() {
    let workspace = App::new("shared", "");
    workspace.write("Cargo.toml", "[workspace]\nresolver = \"2\"\nmembers = [\"apps/*\"]\n");
    let scion = crates_dir().join("scion-platform");
    for name in ["a", "b"] {
        workspace.write(
            &format!("apps/{name}/Cargo.toml"),
            &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nscion-platform = {{ path = {scion:?} }}\n"),
        );
        workspace.write(&format!("apps/{name}/src/lib.rs"), "");
    }
    let app = |name: &str| workspace.0.join("apps").join(name);
    assert_eq!(add_plugins(&app("a"), &["nfc", "ble"], false).unwrap()[0].origin, PluginOrigin::Generated);
    let second = add_plugins(&app("b"), &["nfc"], false).unwrap();
    assert_eq!(second[0].origin, PluginOrigin::Existing);
    assert_eq!(second[0].path, "../a/.scion/plugins/scion-plugin-nfc");

    // Cargo still accepts the workspace.
    let metadata = Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--offline", "--format-version", "1"])
        .current_dir(&workspace.0)
        .output()
        .unwrap();
    assert!(metadata.status.success(), "{}", String::from_utf8_lossy(&metadata.stderr));

    // `scion dev` and `scion ship` run at the workspace root, yet find the packaged app's plugins.
    let plist = |name: &str| {
        let plugins = discover_app_plugins(&workspace.0, name).unwrap();
        merge_ios_plist("<dict></dict>", &plugins)
    };
    assert!(plist("a").contains("NSBluetoothAlwaysUsageDescription"));
    assert!(plist("b").contains("NFCReaderUsageDescription"));
    assert!(!plist("b").contains("NSBluetoothAlwaysUsageDescription"));
}

#[test]
fn add_completes_a_partial_registration_without_duplicating_tables() {
    let app = App::local("partial");
    app.write(
        "scion.toml",
        "[plugins.camera.ios.info_plist]\nNSCameraUsageDescription = \"My text\"\n\n[[other]]\nkey = 1.5\n",
    );
    add_plugins(&app.0, &["camera", "admob"], false).unwrap();
    let src = app.read("scion.toml");
    assert_eq!(src.matches("[plugins.camera.ios.info_plist]").count(), 1);
    assert_eq!(src.matches("[plugins.camera]").count(), 1);
    let plugins = discover_plugins(&app.0).unwrap();
    assert!(merge_ios_plist("<dict></dict>", &plugins).contains("<string>My text</string>"));

    // AdMob crashes at launch without its application ID in the manifest.
    let manifest = merge_android_manifest("<manifest>\n<application>\n</application>\n</manifest>", &plugins);
    assert!(manifest.contains("<meta-data android:name=\"com.google.android.gms.ads.APPLICATION_ID\""));
}

#[test]
fn search_filters_by_query_category_and_tier() {
    let all = stdout(&["plugin", "search"]);
    assert!(all.contains("150 plugin(s)"), "{all}");
    for column in ["SLUG", "TIER", "OVERHEAD", "PLATFORMS", "0 KB", "Native Artifact"] {
        assert!(all.contains(column), "missing {column}");
    }

    let tier_c = stdout(&["plugin", "search", "--category", "payments", "--tier", "c"]);
    assert!(tier_c.contains("stripe") && !tier_c.contains("paymongo") && !tier_c.contains("0 KB"));
    assert!(stdout(&["plugin", "search", "zzzz"]).contains("No plugins match"));

    let json = stdout(&["plugin", "search", "face", "id", "--tier", "B", "--json"]);
    let hits: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(hits[0]["slug"], "biometrics");
    assert_eq!(hits[0]["tier"], "B");
    assert_eq!(hits[0]["overhead"], "0 KB");
    assert_eq!(hits[0]["platforms"]["ios"], true);
    assert_eq!(hits[0]["ios_plist_keys"][0]["key"], "NSFaceIDUsageDescription");
    assert_eq!(stdout(&["plugin", "search", "zzzz", "--json"]).trim(), "[]");

    assert!(stderr_of_failure(&["plugin", "search", "--tier", "d"]).contains("unknown tier"));
    assert!(stderr_of_failure(&["plugin", "search", "--category", "x"]).contains("unknown category"));
    stderr_of_failure(&["plugin"]);
    stderr_of_failure(&["plugin", "bogus"]);
}

#[test]
fn info_shows_everything_needed_to_integrate() {
    let livekit = stdout(&["plugin", "info", "livekit"]);
    for expected in [
        "Tier:       C (Native Artifact)",
        "NSCameraUsageDescription = The camera is used",
        "UIBackgroundModes = [audio]",
        "android.permission.RECORD_AUDIO",
        "io.livekit:livekit-android:",
        "LIVEKIT_ACCESS_TOKEN",
        "scion plugin add livekit",
        "LivekitPlugin::linked()?",
    ] {
        assert!(livekit.contains(expected), "missing {expected} in:\n{livekit}");
    }
    // Empty sections are left out.
    assert!(!stdout(&["plugin", "info", "paymongo"]).contains("Info.plist:"));
    assert!(stderr_of_failure(&["plugin", "info", "nope-nope"]).contains("no plugin called"));
    stderr_of_failure(&["plugin", "info"]);
}

#[test]
fn docs_topic_indexes_every_plugin() {
    let docs = stdout(&["docs", "--llms", "--topic", "plugins"]);
    let catalog = scion_plugin::PluginCatalog::builtin().unwrap();
    for entry in catalog.entries() {
        let item = format!(" {}({})", entry.slug, entry.tier);
        assert!(docs.contains(&item), "missing{item}");
    }
    for expected in ["scion plugin search", "scion plugin info", "scion plugin add", "Tier A", "Tier B", "Tier C"] {
        assert!(docs.contains(expected), "missing {expected}");
    }
}

#[test]
fn every_generated_ios_plist_unlocks_promotion_once() {
    use scion_cli::plugin::{PROMOTION_PLIST_KEY, ensure_promotion_key, merge_ios_plist};
    let bare = "<plist version=\"1.0\">\n<dict>\n    <key>CFBundleName</key>\n    <string>x</string>\n</dict>\n</plist>\n";
    let once = ensure_promotion_key(bare);
    assert!(once.contains(&format!("<key>{PROMOTION_PLIST_KEY}</key>\n    <true/>\n</dict>")), "{once}");
    assert_eq!(ensure_promotion_key(&once), once, "idempotent");
    let merged = merge_ios_plist(bare, &[]);
    assert_eq!(merged.matches(PROMOTION_PLIST_KEY).count(), 1);
    let release = scion_cli::ship::generate_ios_release_plist(&scion_cli::ship::IosBundleSpec {
        executable: "app".into(),
        app_name: "App".into(),
        bundle_id: "com.example.app".into(),
        short_version: "1.0".into(),
        build_version: "1".into(),
        min_ios_version: "15.0".into(),
    });
    assert_eq!(merge_ios_plist(&release, &[]).matches(PROMOTION_PLIST_KEY).count(), 1);
    let shell = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../templates/ios-shell.app/Info.plist")).unwrap();
    assert!(shell.contains(PROMOTION_PLIST_KEY));
}

/// `scion plugin new` scaffolds the typed contract: a generated Rust API, a Swift adapter whose
/// SDK methods are `async throws`, a Kotlin adapter whose methods are `suspend fun`, the
/// complete bridges, and the app registrations.
#[test]
fn plugin_new_scaffolds_typed_swift_and_kotlin_adapters() {
    let app = App::local("new");
    let out = scion(&["plugin", "new", "payments", "--dir", app.0.to_str().unwrap(), "--methods", "pay,refund", "--streams", "status", "--ios-frameworks", "PassKit"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("plugins/scion-plugin-payments"), "{stdout}");

    let lib = app.read("plugins/scion-plugin-payments/src/lib.rs");
    for api in ["pub fn pay(&self, args: &Value)", "pub fn refund(&self, args: &Value)", "pub fn status(&self, args: &Value, on_event", "pub struct MockPlugin", "pub const SLUG: &str = \"payments\""] {
        assert!(lib.contains(api), "lib.rs misses `{api}`:\n{lib}");
    }
    let swift = app.read("plugins/scion-plugin-payments/ios/PaymentsPlugin.swift");
    for api in ["import PassKit", "public func pay(_ args: [String: Any]) async throws -> [String: Any]", "public func refund(_ args: [String: Any]) async throws", "AsyncThrowingStream<[String: Any], Error>", "@_cdecl(\"scion_plugin_payments_invoke\")", "case \"status\":"] {
        assert!(swift.contains(api), "Swift adapter misses `{api}`:\n{swift}");
    }
    let kotlin = app.read("plugins/scion-plugin-payments/android/PaymentsPlugin.kt");
    for api in ["suspend fun pay(args: JSONObject): JSONObject", "suspend fun refund(args: JSONObject)", "fun status(args: JSONObject): Flow<JSONObject>", "object PaymentsBridge", "fun invoke(method: String, argsJson: String, callback: Callback)"] {
        assert!(kotlin.contains(api), "Kotlin adapter misses `{api}`:\n{kotlin}");
    }
    assert!(app.read("plugins/scion-plugin-payments/README.md").contains("docs/NATIVE_PLUGINS.md"));
    assert!(app.read("Cargo.toml").contains("scion-plugin-payments = { path = \"plugins/scion-plugin-payments\" }"));
    let scion_toml = app.read("scion.toml");
    assert!(scion_toml.contains("[plugins.payments]") && scion_toml.contains("payments = true"), "{scion_toml}");

    // Names that would not be valid Rust / wire identifiers are refused with a reason.
    let bad = scion(&["plugin", "new", "Payments", "--dir", app.0.to_str().unwrap(), "--methods", "pay"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("lowercase-kebab"));
    let none = scion(&["plugin", "new", "wallet", "--dir", app.0.to_str().unwrap()]);
    assert!(!none.status.success());
    assert!(String::from_utf8_lossy(&none.stderr).contains("at least one method"));
}
