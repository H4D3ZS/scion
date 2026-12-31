//! What an app sells, seen from the tools: `scion plugin add store`, SCION031 of `scion check`, and what
//! `scion doctor` says is missing before anybody can buy.
//!
//! The lines of `[store.products]` are read by the crate that the app and its server read them with, so that no tool
//! accepts what the app refuses.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use scion_store_contract::ProductKind;
use scion_store_contract::catalog::Catalog;
use serde_json::Value;

use crate::check::{CheckDiagnostic, Severity};
use crate::doctor::DoctorCheck;
use crate::plugin::table_header;
use crate::release_audit::cargo_metadata;
use crate::scion_toml::ScionToml;

/// The crate an app calls. Its feature of the next name puts the fake store into an optimized build.
pub(crate) const STORE: &str = "scion-plugin-store";
const FAKE_STORE: &str = "fake-store";
/// What a developer asks for.
pub(crate) const STORE_SLUG: &str = "store";
pub(crate) const NO_CHECKOUT: &str = "`store` comes with Scion, and this app has Scion from a registry or from git. Depend on a checkout of it by its path";
/// What `scion plugin info store` says: it is a crate over two plugins, and no entry of the catalogue.
pub(crate) const ABOUT: &str = "\
Purchases and subscriptions over the App Store and Google Play (store)

One Rust API over StoreKit 2 and Google Play Billing, a paywall in every state, and a fake store for tests. No purchase has been made
in a real store yet.

Install:
  scion plugin add store

The recipe, with what goes into scion.toml:
  scion docs --section purchases
";
/// The two plugins with a native half that `scion plugin add store` registers.
pub(crate) const HALVES: [&str; 2] = ["storekit2", "play-billing"];

/// What `scion plugin add store` writes for an app that sells nothing yet.
pub(crate) const FIRST_PRODUCTS: &str = "\
[store.products]
# What you sell, by the ids of App Store Connect and Play Console. The second word is what it opens, or what is counted.
# pro_monthly = \"subscription pro P1M\"
# lifetime = \"unlock pro\"
# coins_100 = \"consumable coins 100\"
";

/// One `scion.toml` of a project that sells something.
struct Shop {
    /// Relative to the project.
    file: String,
    toml: ScionToml,
    catalog: Result<Catalog, String>,
}

/// The directories of the project that can have a `scion.toml`: its root, every package of its workspace, and what is directly in
/// `apps`, `examples` and `crates` for a workspace that Cargo cannot read.
fn places(root: &Path, workspace: Option<&Value>) -> BTreeSet<PathBuf> {
    let mut places = BTreeSet::from([root.to_path_buf()]);
    for group in ["apps", "examples", "crates"] {
        let entries = fs::read_dir(root.join(group)).into_iter().flatten().flatten();
        places.extend(entries.map(|entry| entry.path()).filter(|path| path.is_dir()));
    }
    let manifests = workspace.into_iter().flat_map(packages).filter_map(|package| Path::new(package["manifest_path"].as_str()?).parent().map(Path::to_path_buf));
    // Cargo writes the path without links in it, and the root may have one: `/tmp` of a Mac.
    let real = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    places.extend(manifests.map(|dir| dir.strip_prefix(&real).map_or_else(|_| dir.clone(), |inside| root.join(inside))));
    places.into_iter().map(|place| place.components().collect()).collect()
}

fn packages(workspace: &Value) -> impl Iterator<Item = &Value> {
    workspace["packages"].as_array().into_iter().flatten()
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

fn shops(root: &Path, workspace: Option<&Value>) -> Vec<Shop> {
    let shop = |dir: PathBuf| {
        let path = dir.join("scion.toml");
        let text = fs::read_to_string(&path).ok()?;
        let toml = ScionToml::parse(&text);
        // Also a table without a line in it: somebody means to sell.
        let sells = text.lines().any(|line| matches!(table_header(line), Some("store" | "store.products")));
        sells.then(|| Shop { file: relative(root, &path), toml, catalog: Catalog::read(&text).map_err(|e| e.to_string()) })
    };
    places(root, workspace).into_iter().filter_map(shop).collect()
}

/// Each way in which a package of the workspace turns the fake store on for more than its tests, with its manifest. Cargo read them,
/// so it does not matter how they are written, where the package is, or whether the workspace says it for all of them.
fn fake_stores(workspace: &Value) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    for package in packages(workspace).filter(|package| package["name"] != STORE) {
        let (Some(name), Some(manifest)) = (package["name"].as_str(), package["manifest_path"].as_str()) else { continue };
        // A test may have it. Everything else ends up in the app.
        let uses = package["dependencies"].as_array().into_iter().flatten().filter(|used| used["name"] == STORE);
        let mut keys = BTreeSet::from([STORE]);
        for used in uses {
            keys.extend(used["rename"].as_str());
            if used["kind"] != "dev" && used["features"].as_array().is_some_and(|features| features.iter().any(|feature| feature == FAKE_STORE)) {
                found.push((PathBuf::from(manifest), format!("the dependency of `{name}` on {STORE}")));
            }
        }
        for (feature, turns_on) in package["features"].as_object().into_iter().flatten() {
            let is_it = |on: &Value| on.as_str().and_then(|on| on.split_once('/')).is_some_and(|(key, on)| on == FAKE_STORE && keys.contains(key.trim_end_matches('?')));
            if turns_on.as_array().is_some_and(|all| all.iter().any(is_it)) {
                found.push((PathBuf::from(manifest), format!("the feature `{feature}` of `{name}`")));
            }
        }
    }
    found
}

/// `Cargo.toml:12`, the first line that names the feature: in the manifest of the package, or in that of the workspace.
fn place_of(root: &Path, manifest: &Path) -> String {
    let line = |path: &Path| {
        let text = fs::read_to_string(path).ok()?;
        text.lines().position(|line| line.split('#').next().unwrap_or_default().contains(FAKE_STORE)).map(|at| at + 1)
    };
    let real = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let of_all = real.join("Cargo.toml");
    let (path, line) = match (line(manifest), line(&of_all)) {
        (Some(line), _) => (manifest, Some(line)),
        (None, Some(line)) => (of_all.as_path(), Some(line)),
        (None, None) => (manifest, None),
    };
    let file = relative(&real, path);
    line.map_or_else(|| file.clone(), |line| format!("{file}:{line}"))
}

/// SCION031: every line of `[store.products]` means something, the app has the native halves of what it sells, and no
/// app turns the fake store on in a release.
pub(crate) fn check(root: &Path, diagnostics: &mut Vec<CheckDiagnostic>) -> String {
    let mut add = |severity, file: String, message: String| {
        diagnostics.push(CheckDiagnostic { severity, code: "SCION031".to_owned(), file, message });
    };
    let workspace = cargo_metadata(root);
    let fakes = workspace.as_ref().map(fake_stores);
    for (manifest, what) in fakes.iter().flatten() {
        let message = format!(
            "{what} puts the fake store into a release, where everything is free. A debug build has it without the \
             feature; a test that is built with --release turns it on under [dev-dependencies]"
        );
        add(Severity::Error, place_of(root, manifest), message);
    }
    let shops = shops(root, workspace.as_ref());
    if workspace.is_none() && !shops.is_empty() {
        let message = format!("Cargo cannot read this workspace, so nobody looked whether `{FAKE_STORE}` is in a release; `cargo metadata --no-deps` says why");
        add(Severity::Warning, "Cargo.toml".to_owned(), message);
    }
    let mut products = 0;
    for shop in &shops {
        match &shop.catalog {
            Ok(catalog) => products += catalog.lines().len(),
            Err(why) => {
                add(Severity::Error, shop.file.clone(), why.clone());
                continue;
            }
        }
        for half in HALVES.iter().filter(|half| shop.toml.get(&format!("plugins.{half}.crate")).is_none()) {
            let phone = if *half == "storekit2" { "iOS" } else { "Android" };
            let message = format!("the app sells something and does not register `{half}`, so every purchase is blocked on {phone}; run `scion plugin add store`");
            add(Severity::Warning, shop.file.clone(), message);
        }
    }
    // It says what was looked at, and nothing about what was not.
    let fake = match (&fakes, &workspace) {
        (Some(fakes), Some(workspace)) if fakes.is_empty() => format!("none of {} package(s) puts the fake store into a release", packages(workspace).count()),
        (Some(fakes), _) => format!("the fake store is in a release, {} time(s)", fakes.len()),
        _ => "whether the fake store is in a release was not looked at".to_owned(),
    };
    format!("{products} product(s) of {} app(s); {fake} (SCION031)", shops.len())
}

/// What is still missing before somebody can buy, as far as a computer can tell, and what only a person can do.
pub(crate) fn doctor(root: &Path) -> Vec<DoctorCheck> {
    let Some(shop) = shops(root, None).into_iter().find(|shop| shop.file == "scion.toml") else { return Vec::new() };
    let line = |name: &str, ok, detail: String, fix: Option<&str>| DoctorCheck { name: format!("store:{name}"), ok, optional: true, detail, fix: fix.map(str::to_owned) };
    let catalog = match &shop.catalog {
        Ok(catalog) => catalog,
        Err(why) => return vec![line("products", false, why.clone(), Some("correct the line in scion.toml"))],
    };
    let mut checks = Vec::new();
    let lines = catalog.lines();
    checks.push(if lines.is_empty() {
        line("products", false, "[store.products] has no product".to_owned(), Some("add one, such as: pro_monthly = \"subscription pro P1M\""))
    } else {
        let ids: Vec<&str> = lines.iter().map(|line| line.id.as_str()).collect();
        line("products", true, format!("{} in scion.toml: {}", lines.len(), ids.join(", ")), None)
    });
    for half in HALVES {
        let has = shop.toml.get(&format!("plugins.{half}.crate")).is_some();
        let detail = if has { "registered" } else { "not registered: its store is blocked in this app" };
        checks.push(line(half, has, detail.to_owned(), (!has).then_some("scion plugin add store")));
    }
    let has_id = shop.toml.get("app.bundle_id").is_some();
    checks.push(line(
        "bundle_id",
        has_id,
        if has_id { "set: both stores know an app by it" } else { "[app] bundle_id is not set, and products belong to one" }.to_owned(),
        (!has_id).then_some("set bundle_id under [app] in scion.toml"),
    ));
    let apple: BTreeSet<&str> = lines.iter().map(|line| line.apple.as_str()).collect();
    let play: BTreeSet<&str> = lines.iter().map(|line| line.play.as_str()).collect();
    let list = |ids: BTreeSet<&str>| ids.into_iter().collect::<Vec<_>>().join(", ");
    // A tool cannot see these without the account of the owner, so it says that and does not guess.
    checks.push(line(
        "app-store-connect",
        false,
        format!("cannot be seen from here. It needs the Paid Apps agreement signed, the App ID with In-App Purchase, and the products {}", list(apple)),
        Some("docs/COMMERCE.md, \"Before the first sale\""),
    ));
    checks.push(line(
        "play-console",
        false,
        format!("cannot be seen from here. It needs a payments profile, one uploaded build with the billing library, and the products {}", list(play)),
        Some("docs/COMMERCE.md, \"Before the first sale\""),
    ));
    if lines.iter().any(|line| line.kind == ProductKind::Consumable) {
        checks.push(line(
            "consumables",
            true,
            "a phone hears late of a refund, and at Play not at all, and forgets what it counted when the app is deleted. A server does not: scion-store-server".to_owned(),
            None,
        ));
    }
    checks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_products_are_ones_the_app_reads() {
        let real: String = FIRST_PRODUCTS.lines().map(|line| line.strip_prefix("# ").filter(|line| line.contains('=')).unwrap_or(line)).fold(String::new(), |all, line| all + line + "\n");
        assert_eq!(Catalog::read(&real).unwrap().lines().len(), 3);
        assert_eq!(Catalog::read(FIRST_PRODUCTS).unwrap().lines().len(), 0);
    }
}
