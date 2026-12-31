//! `scion plugin add store`, SCION031 and what `scion doctor` says about selling.

use std::fs;
use std::path::{Path, PathBuf};

use scion_cli::check::{Severity, run_check};
use scion_cli::doctor::run_doctor_in;
use scion_cli::plugin::{PluginOrigin, add_plugins, discover_app_plugins, discover_plugins};
use scion_plugin::generator::AndroidLanguage;

/// A new app that has Scion from this checkout.
fn app(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("scion_store_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src")).unwrap();
    let scion = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scion").canonicalize().unwrap();
    fs::write(root.join("Cargo.toml"), format!("[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nscion-framework = {{ path = \"{}\" }}\n", scion.display())).unwrap();
    fs::write(root.join("src/lib.rs"), "//! An app.\n").unwrap();
    fs::write(root.join("scion.toml"), "[app]\nbundle_id = \"dev.scion.shop\"\n").unwrap();
    root
}

fn add(root: &Path, slugs: &[&str]) {
    add_plugins(root, slugs, false, AndroidLanguage::Java).unwrap();
}

fn findings(root: &Path) -> Vec<(Severity, String, String)> {
    let found = run_check(root, false).diagnostics.into_iter().filter(|d| d.code == "SCION031");
    found.map(|d| (d.severity, d.file, d.message)).collect()
}

#[test]
fn one_word_adds_both_stores_and_the_crate_over_them() {
    let root = app("add");
    let added = add_plugins(&root, &["store"], false, AndroidLanguage::Java).unwrap();
    let names: Vec<(&str, PluginOrigin)> = added.iter().map(|plugin| (plugin.slug.as_str(), plugin.origin)).collect();
    assert_eq!(names, [("storekit2", PluginOrigin::HandCrafted), ("play-billing", PluginOrigin::HandCrafted)], "the ones that come with Scion");
    let (cargo, toml) = (fs::read_to_string(root.join("Cargo.toml")).unwrap(), fs::read_to_string(root.join("scion.toml")).unwrap());
    for part in ["scion-plugin-store = { path = ", "scion-plugin-storekit2 = { path = ", "scion-plugin-play-billing = { path = "] {
        assert!(cargo.contains(part), "{part} is not in\n{cargo}");
    }
    assert!(toml.contains("[store.products]") && toml.contains("com.android.vending.BILLING"), "{toml}");
    assert!(!root.join(".scion/plugins").exists(), "nothing is generated");
    let plugins = discover_plugins(&root).unwrap();
    assert!(plugins.iter().any(|plugin| plugin.native.iter().any(|phone| phone == "ios")), "the build finds the Swift");
    // Again: nothing changes.
    add(&root, &["store"]);
    assert_eq!((fs::read_to_string(root.join("Cargo.toml")).unwrap(), fs::read_to_string(root.join("scion.toml")).unwrap()), (cargo, toml));
    assert_eq!(findings(&root), []);
    let _ = fs::remove_dir_all(root);
}

/// The screens of a scaffolded app are crates of their own, and the dependency was written only where no screen is.
#[test]
fn a_workspace_gets_the_store_where_every_crate_can_take_it() {
    let root = app("workspace");
    let path = root.join("Cargo.toml");
    let cargo = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("[workspace]\nmembers = []\n\n[workspace.dependencies]\nserde = \"1\"\n\n{cargo}")).unwrap();
    add(&root, &["store"]);
    let cargo = fs::read_to_string(&path).unwrap();
    let (shared, own) = cargo.split_once("[package]").unwrap();
    for name in ["scion-plugin-store", "scion-plugin-storekit2", "scion-plugin-play-billing"] {
        assert!(shared.contains(&format!("{name} = {{ path = ")) && own.contains(&format!("{name}.workspace = true")), "{cargo}");
    }
    assert_eq!(discover_plugins(&root).unwrap().len(), 2);
    add(&root, &["store"]);
    assert_eq!(fs::read_to_string(&path).unwrap(), cargo, "a second time changes nothing");
    let _ = fs::remove_dir_all(root);
}

/// The plugins that come with Scion are in `plugins/` of its checkout, where an app has plugins of its own.
#[test]
fn an_app_in_this_checkout_has_only_the_plugins_it_registers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let names = |package: &str| -> Vec<String> { discover_app_plugins(&root, package).unwrap().into_iter().map(|plugin| plugin.name).collect() };
    assert_eq!(names("hello-lippie"), Vec::<String>::new(), "nobody asked for a permission to bill");
    assert_eq!(names("store-paywall"), ["scion-plugin-storekit2", "scion-plugin-play-billing"]);
}

#[test]
fn what_an_app_sells_is_checked_line_by_line() {
    let root = app("lines");
    let path = root.join("scion.toml");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("{text}\n[store.products]\npro = \"subscription pro\"\n")).unwrap();
    let found = findings(&root);
    assert!(matches!(&found[..], [(Severity::Error, file, message)] if file == "scion.toml" && message.contains("pro = ") && message.contains("how long")), "{found:?}");
    // A line that means something, in an app that has no native half for it.
    fs::write(&path, format!("{text}\n[store.products]\npro = \"subscription pro P1M\"\n")).unwrap();
    let found = findings(&root);
    assert!(found.len() == 2 && found.iter().all(|(severity, _, message)| *severity == Severity::Warning && message.contains("scion plugin add store")), "{found:?}");
    add(&root, &["store"]);
    assert_eq!(findings(&root), []);
    let _ = fs::remove_dir_all(root);
}

/// Everything is free in the fake store.
#[test]
fn no_release_has_the_fake_store() {
    let root = app("fake");
    add(&root, &["store"]);
    let path = root.join("Cargo.toml");
    let clean = fs::read_to_string(&path).unwrap();
    let line = clean.lines().find(|line| line.starts_with("scion-plugin-store =")).unwrap().to_owned();
    fs::write(&path, clean.replace(&line, &line.replace(" }", ", features = [\"fake-store\"] }"))).unwrap();
    let found = findings(&root);
    assert!(matches!(&found[..], [(Severity::Error, file, message)] if file.starts_with("Cargo.toml:") && message.contains("fake store")), "{found:?}");
    assert!(!run_check(&root, false).passed, "and the gate of `scion ship` with it");
    // For the tests of the app it is what it is for.
    fs::write(&path, format!("{clean}\n[dev-dependencies]\n{}\n", line.replace(" }", ", features = [\"fake-store\"] }"))).unwrap();
    assert_eq!(findings(&root), []);
    let _ = fs::remove_dir_all(root);
}

/// `scion new` puts screens into `crates/features/`, and TOML can be written in many ways. Cargo reads all of them.
#[test]
fn the_fake_store_is_found_wherever_and_however_it_is_written() {
    let on = "scion-plugin-store = { version = \"0.1\", features = [\"fake-store\"] }";
    let plain = "scion-plugin-store = \"0.1\"";
    for (dir, tables, of_all, count) in [
        ("crates/home", format!("[dependencies]\n{on}"), "", 1),
        ("crates/features/home", format!("[dependencies]\n{on}"), "", 1),
        ("crates/features/home", "[dependencies]\nscion-plugin-store = { version = '0.1', features = ['fake-store'] }".to_owned(), "", 1),
        ("crates/features/home", "[dependencies.scion-plugin-store]\nversion = \"0.1\"\nfeatures = [\n    \"fake-store\",\n]".to_owned(), "", 1),
        ("crates/features/home", format!("[target.'cfg(unix)'.dependencies]\n{on}"), "", 1),
        ("crates/features/home", format!("[dependencies]\n{plain}\n\n[features]\ndemo = [\"scion-plugin-store/fake-store\"]"), "", 1),
        ("crates/features/home", "[dependencies]\nshop = { package = \"scion-plugin-store\", version = \"0.1\" }\n\n[features]\ndemo = [\"shop/fake-store\"]".to_owned(), "", 1),
        ("crates/features/home", "[dependencies]\nscion-plugin-store.workspace = true".to_owned(), on, 1),
        ("crates/features/home", format!("[dependencies]\n{plain} # not \"fake-store\"\n\n[dev-dependencies]\n{on}"), "", 0),
        ("crates/features/home", "[features]\nfake-store = []".to_owned(), "", 0),
    ] {
        let root = std::env::temp_dir().join(format!("scion_store_fakes_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join(dir).join("src")).unwrap();
        fs::write(root.join("Cargo.toml"), format!("[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\nmembers = [\"{dir}\"]\n\n[workspace.dependencies]\n{of_all}\n")).unwrap();
        for lib in [root.join("src/lib.rs"), root.join(dir).join("src/lib.rs")] {
            fs::write(lib, "//! A part of an app.\n").unwrap();
        }
        fs::write(root.join(dir).join("Cargo.toml"), format!("[package]\nname = \"home\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n{tables}\n")).unwrap();
        let report = run_check(&root, false);
        let found: Vec<_> = report.diagnostics.iter().filter(|d| d.code == "SCION031").collect();
        assert_eq!(found.len(), count, "{dir}\n{tables}\n{found:?}");
        assert!(found.iter().all(|d| d.severity == Severity::Error && d.file.contains("Cargo.toml:")), "{found:?}");
        // What the receipt says is what was found.
        let said = &report.receipt.checks.iter().find(|gate| gate.name == "static_rules").unwrap().detail;
        assert!(said.contains(if count == 0 { "none of 2 package(s) puts the fake store" } else { "the fake store is in a release, 1 time(s)" }), "{said}");
        let _ = fs::remove_dir_all(root);
    }
}

/// Nobody looked, so nobody says that there is none.
#[test]
fn a_workspace_that_cargo_cannot_read_is_not_called_clean() {
    let root = app("unreadable");
    add(&root, &["store"]);
    let path = root.join("Cargo.toml");
    fs::write(&path, fs::read_to_string(&path).unwrap() + "\n[workspace]\nmembers = [\"crates/gone\"]\n").unwrap();
    let report = run_check(&root, false);
    let said = &report.receipt.checks.iter().find(|gate| gate.name == "static_rules").unwrap().detail;
    assert!(said.contains("was not looked at") && findings(&root).iter().any(|(severity, _, message)| *severity == Severity::Warning && message.contains("nobody looked")), "{said}");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn the_doctor_names_what_is_missing_and_what_it_cannot_see() {
    let store = |root: &Path| -> Vec<(String, bool, String)> {
        let checks = run_doctor_in(root).checks.into_iter().filter(|check| check.name.starts_with("store:"));
        checks.filter(|check| ["products", "storekit2", "bundle_id", "app-store-connect", "play-console"].iter().any(|name| check.name == format!("store:{name}"))).map(|check| (check.name, check.ok, check.detail)).collect()
    };
    let root = app("doctor");
    assert_eq!(store(&root), [], "an app that sells nothing hears nothing of it");
    add(&root, &["store"]);
    let text = fs::read_to_string(root.join("scion.toml")).unwrap();
    assert!(store(&root).iter().any(|(name, ok, _)| name == "store:products" && !ok));
    fs::write(root.join("scion.toml"), text.replace("# pro_monthly = \"subscription pro P1M\"", "pro_monthly = \"subscription pro P1M play=pro/monthly\"")).unwrap();
    let said = store(&root);
    let detail = |name: &str| said.iter().find(|(known, ..)| known == name).map(|(_, ok, detail)| (*ok, detail.as_str())).unwrap();
    assert!(detail("store:products").0 && detail("store:storekit2").0 && detail("store:bundle_id").0);
    let apple = detail("store:app-store-connect");
    assert!(!apple.0 && apple.1.contains("cannot be seen") && apple.1.contains("agreement") && apple.1.contains("pro_monthly"), "{apple:?}");
    assert!(detail("store:play-console").1.ends_with("products pro"), "by the id of Play: {:?}", detail("store:play-console"));
    let _ = fs::remove_dir_all(root);
}
