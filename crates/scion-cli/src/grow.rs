//! `scion new screen` and `scion new feature`: more of what `scion new <name>` made.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::scaffold::member_manifest;

/// Tabs a dock has room for on a phone.
const MAX_TABS: usize = 5;

/// What a command added to an app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Added {
    /// New files, relative to the app.
    pub created: Vec<String>,
    /// Files with a line or more added, relative to the app.
    pub changed: Vec<String>,
    /// What is left to do.
    pub next: String,
}

impl fmt::Display for Added {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for file in &self.created {
            writeln!(f, "  + {file}")?;
        }
        for file in &self.changed {
            writeln!(f, "  ~ {file}")?;
        }
        writeln!(f, "{}", self.next)
    }
}

/// Adds the screen `name` and its test to `feature` of the app `dir` is in. Without `feature`, the
/// app has to have only one.
pub fn add_screen(dir: &Path, name: &str, feature: Option<&str>) -> Result<Added, String> {
    let root = app_root(dir)?;
    let name = Name::parse("screen", name)?;
    let features = features(&root);
    let feature = match (feature, features.as_slice()) {
        (Some(feature), _) if features.iter().any(|f| f == feature) => feature,
        (Some(feature), _) => {
            return Err(format!(
                "there is no feature `{feature}` in crates/features (it has {}): `scion new feature \
                 {feature}` makes one",
                features.join(", ")
            ));
        }
        (None, [only]) => only,
        (None, _) => {
            return Err(format!("say which feature the screen is for, with --feature: {}", features.join(", ")));
        }
    };
    let mut plan = Plan::new(root);
    let feature_dir = format!("crates/features/{feature}");
    let lib = library_name(&plan.read(&format!("{feature_dir}/Cargo.toml"))?)
        .unwrap_or_else(|| format!("feature_{}", feature.replace('-', "_")));
    let lib_rs = plan.read(&format!("{feature_dir}/src/lib.rs"))?;
    let registered = with_screen(&lib_rs, &name).ok_or_else(|| {
        format!(
            "{feature_dir}/src/lib.rs has no `pub mod screens {{ .. }}` to add the screen to, as `scion \
             new` writes it: add that first"
        )
    })?;
    plan.create_screen(&feature_dir, &lib, &name);
    plan.change(&format!("{feature_dir}/src/lib.rs"), registered);
    let next = format!(
        "Show it where the app needs it, as `{lib}::{}_screen(cx, theme)`. `cargo test -p {}` runs its test.",
        name.snake,
        lib.replace('_', "-")
    );
    plan.carry_out(next)
}

/// Adds the feature crate `name`, with a screen, its test and a tab, to the app `dir` is in.
pub fn add_feature(dir: &Path, name: &str) -> Result<Added, String> {
    let root = app_root(dir)?;
    let name = Name::parse("feature", name)?;
    let feature_dir = format!("crates/features/{}", name.kebab);
    if root.join(&feature_dir).exists() {
        return Err(format!("{feature_dir} already exists: `scion new screen <name> --feature {}` adds to it", name.kebab));
    }
    let mut plan = Plan::new(root);
    let (package, lib) = (format!("feature-{}", name.kebab), format!("feature_{}", name.snake));

    let manifest = plan.read("Cargo.toml")?;
    let manifest = with_member(&manifest, &feature_dir)
        .and_then(|manifest| {
            with_line(&manifest, "[workspace.dependencies]", &format!("{package} = {{ path = \"{feature_dir}\" }}"))
        })
        .ok_or("Cargo.toml has no `members = [..]` or no [workspace.dependencies], which `scion new` writes")?;
    let shell_manifest = plan.read("crates/app-shell/Cargo.toml")?;
    let shell_manifest = with_line(&shell_manifest, "[dependencies]", &format!("{package}.workspace = true"))
        .ok_or("crates/app-shell/Cargo.toml has no [dependencies]")?;
    let shell = plan.read("crates/app-shell/src/lib.rs")?;
    let tab = with_tab(&shell, &lib, &name)?;

    let feature = include_str!("../templates/workspace/feature.rs").replace("__FEATURE__", &name.kebab);
    let feature = with_screen(&feature, &name).ok_or("the feature template has no `pub mod screens`")?;
    plan.create(format!("{feature_dir}/Cargo.toml"), member_manifest(&package, &lib, "scion.workspace = true\n"));
    plan.create(format!("{feature_dir}/src/lib.rs"), feature);
    plan.create_screen(&feature_dir, &lib, &name);
    plan.change("Cargo.toml", manifest);
    plan.change("crates/app-shell/Cargo.toml", shell_manifest);
    let has_tab = tab.is_some();
    if let Some(shell) = tab {
        plan.change("crates/app-shell/src/lib.rs", shell);
    }
    plan.carry_out(if has_tab {
        format!("It is the `{}` tab. `cargo test -p {package}` runs its test.", name.title)
    } else {
        format!(
            "It has no tab: crates/app-shell/src/lib.rs has {MAX_TABS} already, or is no longer laid out as \
             `scion new` wrote it. Show the screen from there, as `{lib}::{}_screen(cx, theme)`. `cargo test \
             -p {package}` runs its test.",
            name.snake
        )
    })
}

/// A name in the three forms it is written in.
struct Name {
    kebab: String,
    snake: String,
    title: String,
}

impl Name {
    fn parse(kind: &str, name: &str) -> Result<Self, String> {
        const KEYWORDS: &str = " abstract as async await become box break const continue crate do dyn else enum \
            extern false final fn for gen if impl in let loop macro match mod move mut override priv pub ref \
            return self static struct super trait true try type typeof unsafe unsized use virtual where while yield ";
        let kebab = name.replace('_', "-");
        let words: Vec<&str> = kebab.split('-').collect();
        let is_word = |word: &&str| {
            !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        };
        if !words.iter().all(is_word) || !kebab.starts_with(|c: char| c.is_ascii_lowercase()) {
            return Err(format!(
                "`{name}` cannot name a {kind}: use lower-case words with hyphens between them, such as trip-notes"
            ));
        }
        if KEYWORDS.contains(&format!(" {kebab} ")) {
            return Err(format!("`{name}` is a word of the Rust language: call the {kind} something else"));
        }
        let title: Vec<String> = words.iter().map(|word| word[..1].to_ascii_uppercase() + &word[1..]).collect();
        Ok(Self { snake: kebab.replace('-', "_"), title: title.join(" "), kebab })
    }
}

/// The app that `dir` is in, if `scion new` made it as a workspace.
fn app_root(dir: &Path) -> Result<PathBuf, String> {
    dir.ancestors()
        .find(|dir| dir.join("crates/app-shell/Cargo.toml").is_file() && dir.join("crates/features").is_dir())
        .map(Path::to_path_buf)
        .ok_or_else(|| {
            format!(
                "{} is not in an app with crates/app-shell and crates/features, which `scion new <name>` makes \
                 from its default template: run this inside one. In an app that is one crate, a screen is a \
                 function in src/lib.rs",
                dir.display()
            )
        })
}

/// The features of the app at `root`, in order.
fn features(root: &Path) -> Vec<String> {
    let mut features: Vec<String> = fs::read_dir(root.join("crates/features"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join("Cargo.toml").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    features.sort();
    features
}

/// Files to write once it is known that all of them can be.
struct Plan {
    root: PathBuf,
    created: Vec<(String, String)>,
    changed: Vec<(String, String)>,
}

impl Plan {
    fn new(root: PathBuf) -> Self {
        Self { root, created: Vec::new(), changed: Vec::new() }
    }

    fn read(&self, file: &str) -> Result<String, String> {
        fs::read_to_string(self.root.join(file)).map_err(|e| format!("cannot read {file}: {e}"))
    }

    fn create(&mut self, file: String, contents: String) {
        self.created.push((file, contents));
    }

    fn change(&mut self, file: &str, contents: String) {
        self.changed.push((file.to_string(), contents));
    }

    fn create_screen(&mut self, feature_dir: &str, lib: &str, name: &Name) {
        let render = |template: &str| {
            template
                .replace("__SCREEN__", &name.snake)
                .replace("__TITLE__", &name.title)
                .replace("__FEATURE_LIB__", lib)
        };
        self.create(
            format!("{feature_dir}/src/screens/{}.rs", name.snake),
            render(include_str!("../templates/workspace/screen.rs")),
        );
        self.create(
            format!("{feature_dir}/tests/{}_screen.rs", name.snake),
            render(include_str!("../templates/workspace/screen_test.rs")),
        );
    }

    fn carry_out(self, mut next: String) -> Result<Added, String> {
        if let Some((file, _)) = self.created.iter().find(|(file, _)| self.root.join(file).exists()) {
            return Err(format!("{file} already exists: nothing was changed"));
        }
        for (file, contents) in self.created.iter().chain(&self.changed) {
            let path = self.root.join(file);
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir).map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
            }
            fs::write(&path, contents).map_err(|e| format!("failed to write {file}: {e}"))?;
        }
        let names = |files: Vec<(String, String)>| files.into_iter().map(|(file, _)| file).collect::<Vec<_>>();
        let mut changed = names(self.changed);
        // A build takes what the lockfile has, and a feature is a crate.
        if changed.iter().any(|file| file.ends_with("Cargo.toml")) {
            next = format!("{}{next}", crate::lockfile::after_a_change(&self.root));
            changed.push("Cargo.lock".to_string());
        }
        Ok(Added { created: names(self.created), changed, next })
    }
}

/// The `name` in `[lib]` of a manifest.
fn library_name(manifest: &str) -> Option<String> {
    let (_, lib) = manifest.split_once("[lib]")?;
    let line = lib.lines().find(|line| line.trim_start().starts_with("name"))?;
    Some(line.split('"').nth(1)?.to_string())
}

/// `lib_rs`, that of a feature, with the module of a screen and its function.
fn with_screen(lib_rs: &str, name: &Name) -> Option<String> {
    let start = lib_rs.find("pub mod screens {\n")?;
    let end = start + lib_rs[start..].find("\n}")? + 1;
    let (before, after) = lib_rs.split_at(end);
    let Name { snake, title, .. } = name;
    let after = after.trim_end();
    // The exports stand together after an empty line.
    let gap = if after.contains("\npub use screens::") { "\n" } else { "\n\n" };
    Some(format!(
        "{before}    /// The {title} screen.\n    pub mod {snake};\n{after}{gap}pub use screens::{snake}::{snake}_screen;\n"
    ))
}

/// `manifest` with `member` in the list of the workspace.
fn with_member(manifest: &str, member: &str) -> Option<String> {
    let start = manifest.find("\nmembers = [")? + "\nmembers = [".len();
    let end = start + manifest[start..].find(']')?;
    let list = manifest[start..end].trim_end();
    if list.contains("\"crates/features/*\"") {
        return Some(manifest.to_string());
    }
    let (gap, close) = if list.contains('\n') { ("\n    ", ",\n") } else { (" ", "") };
    let list = list.trim_end_matches(',');
    Some(format!("{}{list},{gap}\"{member}\"{close}{}", &manifest[..start], &manifest[end..]))
}

/// `manifest` with `line` at the end of `table`.
fn with_line(manifest: &str, table: &str, line: &str) -> Option<String> {
    let start = manifest.find(&format!("{table}\n"))? + table.len() + 1;
    let end = manifest[start..].find("\n[").map_or(manifest.len(), |end| start + end);
    let (table, after) = manifest.split_at(end);
    Some(format!("{}\n{line}\n{after}", table.trim_end()))
}

/// `shell` with the feature's screen in a tab, if it has room for one and is as `scion new` wrote it
/// in the places that matter.
fn with_tab(shell: &str, lib: &str, name: &Name) -> Result<Option<String>, String> {
    const TABS: &str = "const TABS: &[(&str, &str)] = &[\n";
    const LEGACY_DOCK: &str = "            },\n            move |cx| {\n                tab_dock(";
    let Name { snake, title, kebab } = name;
    let Some(start) = shell.find(TABS).map(|start| start + TABS.len()) else { return Ok(None) };
    let Some(end) = shell[start..].find("];").map(|end| start + end) else { return Ok(None) };
    let tabs = &shell[start..end];
    if tabs.contains(&format!("\"{title}\")")) {
        return Err(format!("the app has a tab called {title} already: call the feature something else"));
    }
    if tabs.lines().count() >= MAX_TABS {
        return Ok(None);
    }
    // The last arm of the routes, however far in it stands: that changed with the bar.
    let mut last_arms = shell.lines().filter(|line| line.trim() == "_ => {}");
    if let (Some(last), None) = (last_arms.next(), last_arms.next())
        && shell.contains("RouterHost::new")
    {
        let gap = &last[..last.len() - last.trim_start().len()];
        let arm = format!(
            "{gap}// {title}: the `{kebab}` feature crate.\n{gap}AppRoute::Tab(\"{title}\") => {{\n{gap}    {lib}::{snake}_screen(cx, theme);\n{gap}}}\n"
        );
        let grown = format!("{}    (\"star.fill\", \"{title}\"),\n{}", &shell[..end], &shell[end..]);
        return Ok(Some(grown.replacen(last, &format!("{arm}{last}"), 1)));
    }
    let is_legacy = shell.matches(LEGACY_DOCK).count() == 1 && shell.contains("fn is_on(");
    if !is_legacy {
        return Ok(None);
    }
    let screen = format!(
        "\n                // {title}: the `{kebab}` feature crate.\n                {lib}::{snake}_screen(cx, theme)\n                    \
         .reactive(move |patch| patch.set_hidden(!is_on(active_tab, \"{title}\")));\n"
    );
    let shell = format!("{}    (\"star.fill\", \"{title}\"),\n{}", &shell[..end], &shell[end..]);
    Ok(Some(shell.replacen(LEGACY_DOCK, &format!("{screen}{LEGACY_DOCK}"), 1)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scaffold::scaffold_project;
    use crate::ship::TempDirGuard;

    fn app(label: &str) -> (TempDirGuard, PathBuf) {
        let dir = TempDirGuard::new(label).unwrap();
        let root = scaffold_project(dir.path(), "demo").unwrap().root;
        (dir, root)
    }

    /// Every file of the app with its contents.
    fn snapshot(dir: &Path) -> Vec<(PathBuf, String)> {
        let mut files = Vec::new();
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                files.extend(snapshot(&path));
            } else {
                files.push((path.clone(), fs::read_to_string(&path).unwrap()));
            }
        }
        files.sort();
        files
    }

    #[test]
    fn a_feature_is_a_crate_that_the_workspace_and_the_shell_know() {
        let (_dir, root) = app("grow_feature");
        // From anywhere in the app.
        let added = add_feature(&root.join("crates/features/home/src"), "trip-notes").unwrap();
        assert!(added.next.contains("`Trip Notes` tab"), "{added}");
        for file in &added.created {
            assert!(root.join(file).is_file(), "{file}");
        }
        let read = |file: &str| fs::read_to_string(root.join(file)).unwrap();
        let manifest = read("Cargo.toml");
        assert!(manifest.contains("\"crates/features/home\", \"crates/features/trip-notes\"]"), "{manifest}");
        assert!(manifest.contains("\nfeature-trip-notes = { path = \"crates/features/trip-notes\" }\n\n[package]"));
        assert!(read("crates/app-shell/Cargo.toml").ends_with("feature-trip-notes.workspace = true\n"));
        let shell = read("crates/app-shell/src/lib.rs");
        assert!(shell.contains("(\"star.fill\", \"Trip Notes\"),\n];"), "{shell}");
        assert!(shell.contains("feature_trip_notes::trip_notes_screen(cx, theme)"));

        // The dock takes one more, and the feature after that has no tab.
        assert!(add_feature(&root, "routes").unwrap().next.contains("tab."));
        let sixth = add_feature(&root, "gear").unwrap();
        assert!(sixth.next.contains("has no tab"), "{sixth}");
        assert!(!sixth.changed.iter().any(|file| file.ends_with("lib.rs")));
    }

    #[test]
    fn a_screen_joins_the_one_feature_or_the_one_named() {
        let (_dir, root) = app("grow_screen");
        add_screen(&root, "history", None).unwrap();
        let lib = fs::read_to_string(root.join("crates/features/home/src/lib.rs")).unwrap();
        assert!(lib.contains("    pub mod home;\n    /// The History screen.\n    pub mod history;\n}"), "{lib}");
        assert!(lib.ends_with("pub use screens::home::home_screen;\npub use screens::history::history_screen;\n"));

        add_feature(&root, "routes").unwrap();
        assert!(add_screen(&root, "detail", None).unwrap_err().contains("--feature: home, routes"));
        assert!(add_screen(&root, "detail", Some("maps")).unwrap_err().contains("scion new feature maps"));
        let added = add_screen(&root, "route_detail", Some("routes")).unwrap();
        assert_eq!(added.created[0], "crates/features/routes/src/screens/route_detail.rs");
        let test = fs::read_to_string(root.join(&added.created[1])).unwrap();
        assert!(test.contains("use feature_routes::route_detail_screen;"), "{test}");
    }

    #[test]
    fn what_cannot_be_added_changes_nothing() {
        let (dir, root) = app("grow_refused");
        let before = snapshot(&root);
        let refused = [
            (add_screen(&root, "home", None), "already exists"),
            (add_feature(&root, "home"), "already exists"),
            (add_feature(&root, "explore"), "a tab called Explore"),
            (add_screen(&root, "TripNotes", None), "trip-notes"),
            (add_screen(&root, "../out", None), "cannot name"),
            (add_screen(&root, "match", None), "Rust language"),
            (add_screen(dir.path(), "list", None), "run this inside one"),
            (add_feature(dir.path(), "list"), "run this inside one"),
        ];
        for (result, expected) in refused {
            let error = result.unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
        assert_eq!(before, snapshot(&root));
    }

    #[test]
    fn a_member_list_keeps_its_layout() {
        let one = |list: &str| with_member(&format!("[workspace]\nmembers = [{list}]\n"), "b").unwrap();
        assert_eq!(one("\"a\""), "[workspace]\nmembers = [\"a\", \"b\"]\n");
        assert_eq!(one("\n    \"a\",\n"), "[workspace]\nmembers = [\n    \"a\",\n    \"b\",\n]\n");
        assert!(!one("\"crates/features/*\"").contains("\"b\""));
    }
}
