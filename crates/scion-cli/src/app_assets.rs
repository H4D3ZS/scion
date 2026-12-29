//! The files under the app's `assets/`, which every package carries.
//!
//! One naming rule holds everywhere: an asset is called by its path from the project's directory,
//! `assets/logo.png`. In an iOS app it is the file `<App>.app/assets/logo.png`, where `UIImage`
//! looks for that name, and in an Android package the entry `assets/assets/logo.png`, where
//! `AssetManager` does.

use std::fs;
use std::path::Path;

use crate::store_audit::Audit;
use crate::xcode::write_file;

/// The directory of assets in a project, and the first part of the name of each.
pub(crate) const DIR: &str = "assets";

/// Code, and what assets are drawn in, which an app never opens.
const SOURCES: [&str; 25] = [
    "rs", "toml", "lock", "swift", "kt", "kts", "java", "c", "cc", "cpp", "h", "hpp", "m", "mm", "py", "sh",
    "psd", "ai", "sketch", "fig", "xd", "xcf", "afdesign", "blend", "aep",
];

/// Whether a file or directory called `file` stays out of packages.
fn is_left_out(file: &str) -> bool {
    let extension = file.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase());
    file.starts_with('.') || extension.is_some_and(|extension| SOURCES.contains(&extension.as_str()))
}

/// The names of the assets the app at `project_root` is packaged with, in order.
pub fn list(project_root: &Path) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    let dir = project_root.join(DIR);
    if dir.is_dir() {
        collect(&dir, DIR, &mut names)?;
    }
    names.sort();
    Ok(names)
}

fn collect(dir: &Path, name: &str, names: &mut Vec<String>) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("cannot read {}: {e}", dir.display());
    for entry in fs::read_dir(dir).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        let file = entry.file_name();
        let file = file
            .to_str()
            .ok_or_else(|| format!("rename {}: the name of an asset must be UTF-8", entry.path().display()))?;
        if is_left_out(file) {
            continue;
        }
        let name = format!("{name}/{file}");
        // A linked directory could lead out of the project, or back into itself.
        if entry.file_type().map_err(fail)?.is_dir() {
            collect(&entry.path(), &name, names)?;
        } else if entry.path().is_file() {
            names.push(name);
        }
    }
    Ok(())
}

/// Copies the assets of the app at `project_root` into `dir`, each under its name.
pub(crate) fn copy_to(project_root: &Path, dir: &Path) -> Result<(), String> {
    for name in list(project_root)? {
        let from = project_root.join(&name);
        let bytes = fs::read(&from).map_err(|e| format!("cannot read {}: {e}", from.display()))?;
        write_file(&dir.join(&name), &bytes)?;
    }
    Ok(())
}

/// Checks that every asset of the app at `project_root` is under `dir` of its unpacked package.
pub(crate) fn audit(project_root: &Path, dir: &Path) -> Result<Audit, String> {
    let mut audit = Audit::default();
    for name in list(project_root)? {
        if !dir.join(&name).is_file() {
            audit.errors.push(format!("the asset `{name}` is not in the package"));
        }
    }
    Ok(audit)
}

/// Why an app made from `project_root` would not find the asset `name`, which its code asks for.
/// `assets` is what [`list`] returns.
pub(crate) fn problem(project_root: &Path, assets: &[String], name: &str) -> Option<String> {
    if assets.iter().any(|asset| asset == name) {
        return None;
    }
    let prefixed = format!("{DIR}/{name}");
    if assets.contains(&prefixed) {
        return Some(format!(
            "asset '{name}' is packaged as '{prefixed}': an asset is named by its path from the project's directory"
        ));
    }
    if let Some(asset) = assets.iter().find(|asset| asset.eq_ignore_ascii_case(name)) {
        return Some(format!("asset '{name}' is packaged as '{asset}': phones tell upper case from lower case"));
    }
    let path = project_root.join(name);
    Some(if !name.starts_with(&format!("{DIR}/")) {
        format!("referenced asset '{name}' is not packaged: put it in {DIR}/ and call it '{prefixed}'")
    } else if path.exists() {
        format!("referenced asset '{name}' is not packaged: hidden files, linked directories and source files stay out of an app")
    } else {
        format!("referenced asset '{name}' does not exist at {}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::TempDirGuard;

    fn project(files: &[&str]) -> TempDirGuard {
        let dir = TempDirGuard::new("app_assets").unwrap();
        for file in files {
            write_file(&dir.path().join(DIR).join(file), file.as_bytes()).unwrap();
        }
        dir
    }

    fn named(file: &str) -> String {
        format!("{DIR}/{file}")
    }

    #[test]
    fn hidden_files_and_sources_stay_out() {
        let app = project(&["logo.png", "fonts/inter.ttf", ".DS_Store", ".git/config", "logo.PSD", "gen.rs"]);
        let assets = list(app.path()).unwrap();
        assert_eq!(assets, [named("fonts/inter.ttf"), named("logo.png")]);

        let package = TempDirGuard::new("app_assets").unwrap();
        copy_to(app.path(), package.path()).unwrap();
        assert_eq!(list(package.path()).unwrap(), assets);
        assert!(!package.path().join(named(".DS_Store")).exists());
        assert!(audit(app.path(), package.path()).unwrap().errors.is_empty());

        fs::remove_file(package.path().join(named("logo.png"))).unwrap();
        let missing = audit(app.path(), package.path()).unwrap().errors;
        assert_eq!(missing, [format!("the asset `{}` is not in the package", named("logo.png"))]);
    }

    #[test]
    fn an_app_without_assets_has_none() {
        let app = TempDirGuard::new("app_assets").unwrap();
        assert!(list(app.path()).unwrap().is_empty());
        copy_to(app.path(), app.path()).unwrap();
        assert!(!app.path().join(DIR).exists());
    }

    #[test]
    fn a_name_no_package_answers_to_is_explained() {
        let app = project(&["logo.png", "logo.psd"]);
        let assets = list(app.path()).unwrap();
        let problem = |name: &str| problem(app.path(), &assets, name);
        assert_eq!(problem(&named("logo.png")), None);
        for (name, why) in [
            ("logo.png".to_string(), "named by its path"),
            (named("Logo.png"), "upper case"),
            ("hero.png".to_string(), "put it in assets/"),
            (named("logo.psd"), "stay out"),
            (named("hero.png"), "does not exist"),
        ] {
            let found = problem(&name).unwrap();
            assert!(found.contains(why), "{name}: {found}");
        }
    }
}
