//! The part of SCION021 that asks Cargo: which sdk modules each app of a project really compiles.
//!
//! The text of a `Cargo.toml` does not say. A feature can come through another crate, and `cargo metadata`
//! merges the features of every app in a workspace. `cargo tree` for one package gives what is built for it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::{CheckDiagnostic, Severity};
use crate::scion_toml::ScionToml;
use crate::sdk_modules::{SdkModule, WAVE1_MODULES};

/// How much there was to compare.
pub(super) struct Compiled {
    pub(super) apps: usize,
    /// Different modules, over all apps.
    pub(super) modules: usize,
}

struct App {
    name: String,
    dir: PathBuf,
}

/// Compares what the apps of the project at `root` compile with what `enabled`, the list in its `scion.toml`,
/// and the `scion.toml` of each app declare.
///
/// # Errors
/// When Cargo cannot say what is compiled, which is not the same as nothing being compiled.
pub(super) fn compare(root: &Path, enabled: &[String], diagnostics: &mut Vec<CheckDiagnostic>) -> Result<Compiled, String> {
    let root = &root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let apps = apps(root)?;
    let mut all = BTreeSet::new();
    let mut unread = Vec::new();
    for app in &apps {
        let compiled = match compiled_modules(root, &app.name) {
            Ok(compiled) => compiled,
            Err(why) => {
                unread.push(why);
                continue;
            }
        };
        let own = if app.dir == *root { Vec::new() } else { ScionToml::load(&app.dir)?.list("sdk.enabled") };
        let file = app.dir.strip_prefix(root).unwrap_or(&app.dir).join("scion.toml").to_string_lossy().replace('\\', "/");
        let mut add = |severity, message| {
            diagnostics.push(CheckDiagnostic { severity, code: "SCION021".to_string(), file: file.clone(), message });
        };
        for module in WAVE1_MODULES.iter().filter(|module| compiled.contains(module.name)) {
            if enabled.iter().chain(&own).any(|name| covers(name, module.name)) {
                continue;
            }
            let (name, feature) = (module.name, module.feature);
            if let Some(missing) = what_a_device_refuses(module) {
                add(Severity::Error, format!(
                    "`{}` compiles `{feature}`, but no [sdk] list enables `{name}`, so the package goes out without \
                     {missing} and the calls fail on a device; run `scion add {name}` in the app, or drop the feature",
                    app.name
                ));
            } else if let Some(missing) = what_a_package_leaves_out(module) {
                add(Severity::Warning, format!(
                    "`{}` compiles `{feature}`, but no [sdk] list enables `{name}`, so the package leaves out {missing}",
                    app.name
                ));
            }
        }
        for name in unused(&own, &compiled) {
            add(Severity::Warning, declared_for_nothing(name, &format!("`{}`", app.name)));
        }
        all.extend(compiled);
    }
    // One list can serve several apps, and is wrong only when none of them needs it.
    if !apps.is_empty() && unread.is_empty() {
        for name in unused(enabled, &all) {
            diagnostics.push(CheckDiagnostic {
                severity: Severity::Warning,
                code: "SCION021".to_string(),
                file: "scion.toml".to_string(),
                message: declared_for_nothing(name, "any app here"),
            });
        }
    }
    if unread.is_empty() { Ok(Compiled { apps: apps.len(), modules: all.len() }) } else { Err(unread.join("; ")) }
}

/// Whether an app that lists `listed` has declared `module` with it.
fn covers(listed: &str, module: &str) -> bool {
    listed == module || crate::sdk_modules::module(listed).is_some_and(|it| it.brings().contains(&module))
}

fn unused<'a>(enabled: &'a [String], compiled: &'a BTreeSet<String>) -> impl Iterator<Item = &'a str> {
    let known = |name: &&String| WAVE1_MODULES.iter().any(|module| module.name == name.as_str());
    enabled.iter().filter(known).filter(|name| !compiled.contains(name.as_str())).map(String::as_str)
}

fn declared_for_nothing(name: &str, app: &str) -> String {
    let feature = WAVE1_MODULES.iter().find(|module| module.name == name).map_or(name, |module| module.feature);
    format!(
        "[sdk] enables `{name}`, but `{feature}` is not compiled into {app}: the package asks for what no code uses, and \
         the module's calls have nothing behind them; add the Cargo feature or remove the module"
    )
}

fn listed<'a>(needs: impl Iterator<Item = &'a str>) -> Option<String> {
    let needs: Vec<&str> = needs.collect();
    (!needs.is_empty()).then(|| needs.join(", "))
}

/// What `module` needs in the package for its calls to work, or `None` when a device lets them through.
fn what_a_device_refuses(module: &SdkModule) -> Option<String> {
    let entitlements = module.ios_entitlements.iter().filter_map(|entitlement| entitlement.split('=').next());
    let texts = module.ios_usage.iter().map(|usage| usage.key);
    let components = (!module.android_components.is_empty()).then_some("its components in the Android manifest");
    listed(module.android_permissions.iter().copied().chain(texts).chain(entitlements).chain(components))
}

/// What a store asks about, or a call can do less without, though it does work.
fn what_a_package_leaves_out(module: &SdkModule) -> Option<String> {
    let queries = (!module.android_queries.is_empty()).then_some("its <queries> in the Android manifest");
    listed(module.privacy_apis.iter().map(|api| api.category).chain(queries))
}

/// The apps of the project at `root`: its root package, or, in a workspace without one, every member that is
/// built into a program or a loadable library. Each has to depend on Scion itself.
fn apps(root: &Path) -> Result<Vec<App>, String> {
    let out = cargo(root, &["metadata", "--no-deps", "--offline", "--format-version", "1"])?;
    let metadata: serde_json::Value = serde_json::from_str(&out).map_err(|e| format!("cargo metadata: {e}"))?;
    let mut found = Vec::new();
    let mut root_is_a_package = false;
    for package in metadata["packages"].as_array().into_iter().flatten() {
        let Some(dir) = package["manifest_path"].as_str().and_then(|path| Path::new(path).parent()) else { continue };
        let is_root = dir == root;
        root_is_a_package |= is_root;
        let uses_scion = package["dependencies"].as_array().into_iter().flatten().any(|dependency| {
            dependency["kind"].is_null() && matches!(dependency["name"].as_str(), Some("scion" | "scion-framework" | "scion-ui"))
        });
        let is_built = package["targets"].as_array().into_iter().flatten().any(|target| {
            target["kind"].as_array().into_iter().flatten().any(|kind| kind == "bin" || kind == "cdylib")
        });
        if uses_scion && (is_root || is_built) {
            let name = package["name"].as_str().unwrap_or_default().to_string();
            found.push((is_root, App { name, dir: dir.to_path_buf() }));
        }
    }
    Ok(found.into_iter().filter(|(is_root, _)| *is_root || !root_is_a_package).map(|(_, app)| app).collect())
}

/// The sdk modules whose code is in `package`, for whichever phone needs them.
fn compiled_modules(root: &Path, package: &str) -> Result<BTreeSet<String>, String> {
    let args = [
        "tree", "--package", package, "--edges", "normal", "--target", "all", "--prefix", "none", "--format", "{p}|{f}",
        "--offline",
    ];
    let out = cargo(root, &args)
        .map_err(|e| format!("which sdk features `{package}` compiles is not known: {e}; run `cargo fetch` once, and check again"))?;
    Ok(modules_in(&out))
}

/// Reads the lines of `scion-platform`, which holds the code of every module: `scion-platform v0.1.0 (/path)|a,b`.
/// Cargo marks one it has listed before with ` (*)`.
fn modules_in(tree: &str) -> BTreeSet<String> {
    let features: BTreeSet<&str> = tree
        .lines()
        .filter(|line| line.starts_with("scion-platform v"))
        .filter_map(|line| line.trim_end().trim_end_matches(" (*)").rsplit_once('|'))
        .flat_map(|(_, features)| features.split(','))
        .collect();
    WAVE1_MODULES.iter().filter(|module| features.contains(module.feature)).map(|module| module.name.to_string()).collect()
}

fn cargo(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = crate::lockfile::cargo().args(args).current_dir(root).output().map_err(|e| format!("cargo: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let first = stderr.lines().find(|line| !line.trim().is_empty()).unwrap_or("it failed without a word").trim();
    Err(format!("cargo {}: {first}", args[0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_features_of_the_platform_crate_are_read_and_those_of_others_are_not() {
        let tree = "scion-remote v0.1.0 (/s/apps/scion-remote)|\nscion-ui v0.1.0 (/s/crates/scion-ui)|sdk-push\n\
                    scion-platform v0.1.0 (/s/crates/scion-platform)|default,sdk-browser,sdk-camera\n\
                    scion-platform v0.1.0 (/s/crates/scion-platform)|default,sdk-filesystem (*)\n\
                    scion-platform-extras v1.0.0|sdk-audio\n";
        assert_eq!(modules_in(tree).into_iter().collect::<Vec<_>>(), ["browser", "camera", "filesystem"]);
        assert!(modules_in("app v0.1.0|\n").is_empty());
    }

    #[test]
    fn what_a_device_refuses_is_said_and_what_it_allows_is_not() {
        let module = |name: &str| WAVE1_MODULES.iter().find(|module| module.name == name).expect("a module");
        assert!(what_a_device_refuses(module("camera")).is_some_and(|needs| needs.contains("android.permission.CAMERA")));
        assert!(covers("push", "notifications") && covers("background-push", "push") && covers("push", "push"));
        assert!(!covers("notifications", "push"), "the entitlement would be missing");
        assert!(what_a_device_refuses(module("push")).is_some_and(|needs| needs.contains("aps-environment")));
        assert!(what_a_device_refuses(module("background-tasks")).is_some_and(|needs| needs.contains("its components in the Android manifest")));
        assert_eq!(what_a_device_refuses(module("clipboard")), None);
    }
}
