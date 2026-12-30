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
