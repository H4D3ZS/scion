//! With which Scion an app is built. An app takes the framework from a directory, and `Cargo.lock` has no checksum of what
//! lies in one: a build used whatever was there. So the app's `scion.lock` names the commit of that checkout and a digest of
//! its files. A build for a store takes no other, `scion dev` says when it is another, and `scion lock` takes it over and shows
//! what came in between.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Beside the app's `Cargo.lock`.
pub const LOCK: &str = "scion.lock";

/// What of a checkout gets into an app or builds it.
const PARTS: [&str; 6] = ["crates", "plugins", "templates", "Cargo.toml", "Cargo.lock", "scion.lock"];

/// A state of the framework.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Framework {
    /// Empty for a checkout that Git knows nothing of.
    pub commit: String,
    /// Of every file in [`PARTS`] as it lies there, with the changes that no commit has.
    pub tree: String,
}

impl Framework {
    /// That of the checkout at `dir`.
    fn at(dir: &Path) -> Result<Self, String> {
        let git = |args: &[&str]| {
            let out = Command::new("git").arg("-C").arg(dir).args(args).output().ok().filter(|out| out.status.success())?;
            Some(String::from_utf8_lossy(&out.stdout).into_owned())
        };
        let listed = git(&[&["ls-files", "-z", "-co", "--exclude-standard", "--"][..], &PARTS].concat()).filter(|files| !files.is_empty());
        let mut files: Vec<String> = match &listed {
            Some(files) => files.split('\0').filter(|file| !file.is_empty()).map(str::to_string).collect(),
            None => {
                let all = PARTS.iter().map(|part| dir.join(part)).filter(|part| part.exists());
                let all = all.map(|part| if part.is_dir() { crate::release_audit::files_under(&part) } else { Ok(vec![part]) }).collect::<Result<Vec<_>, _>>()?;
                all.concat().iter().map(|file| crate::release_audit::relative(file, dir)).filter(|file| !file.contains("/target/")).collect()
            }
        };
        files.sort();
        files.dedup();
        let mut rows = String::new();
        for file in files {
            // One that was deleted and is still in the index is a change like any other.
            let digest = fs::read(dir.join(&file)).map_or_else(|_| "gone".to_string(), |bytes| scion_ota::sha256_hex(&bytes));
            let _ = writeln!(rows, "{file} {digest}");
        }
        let commit = git(&["rev-parse", "HEAD"]).filter(|_| listed.is_some()).unwrap_or_default().trim().to_string();
        Ok(Self { commit, tree: scion_ota::sha256_hex(rows.as_bytes()) })
    }

    fn read(text: &str) -> Option<Self> {
        let found = crate::repository::entries(text).ok()?;
        let of = |key: &str| found.iter().find(|(path, _)| path.len() == 2 && path[0] == "framework" && path[1] == key).map(|(_, value)| value.clone());
        Some(Self { commit: of("commit")?, tree: of("tree_sha256")? })
    }

    fn render(&self) -> String {
        format!(
            "# The Scion that this app is built with. A build for a store takes no other. `scion lock` writes it, and shows what changed.\n\
             [framework]\ncommit = \"{}\"\ntree_sha256 = \"{}\"\n",
            self.commit, self.tree
        )
    }

    /// `1a2b3c4d`, with a word on changes that no commit has.
    fn name(&self, other: &Self) -> String {
        let commit = if self.commit.is_empty() { "without a commit" } else { &self.commit[..self.commit.len().min(8)] };
        let changed = if self.commit == other.commit { format!(" with other files ({})", &self.tree[..8]) } else { String::new() };
        format!("{commit}{changed}")
    }
}

/// What the app at `root` is built with, beside what it says.
struct Found {
    checkout: PathBuf,
    lock: PathBuf,
    now: Framework,
    /// `None` for an app that does not say.
    locked: Option<Framework>,
}

/// `None` for an app that takes the framework from nowhere on this computer, or that is a part of it.
fn find(root: &Path) -> Result<Option<Found>, String> {
    let Some(checkout) = crate::lockfile::framework(root) else { return Ok(None) };
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if real(root).starts_with(real(&checkout)) {
        return Ok(None);
    }
    let lock = crate::fingerprint::workspace_root(root).join(LOCK);
    let locked = fs::read_to_string(&lock).ok().and_then(|text| Framework::read(&text));
    Ok(Some(Found { now: Framework::at(&checkout)?, checkout, lock, locked }))
}

/// One line when the framework is not the one that the app names, and `None` when it is.
///
/// # Errors
/// When the checkout cannot be read.
pub fn difference(root: &Path) -> Result<Option<String>, String> {
    let Some(found) = find(root)? else { return Ok(None) };
    Ok(match &found.locked {
        Some(locked) if *locked == found.now => None,
        Some(locked) => Some(format!(
            "the framework at {} is {}, and {LOCK} names {}: `scion lock` takes this one over and shows what changed",
            found.checkout.display(),
            found.now.name(locked),
            locked.name(&found.now)
        )),
        None => Some(format!("{LOCK} does not say which framework this app is built with: `scion lock` writes it, commit it")),
    })
}

/// What a report says of it: the commit, and the digest of the files.
pub fn built_with(root: &Path) -> Option<String> {
    let found = find(root).ok().flatten()?;
    let commit = if found.now.commit.is_empty() { "without a commit" } else { &found.now.commit };
    Some(format!("built with Scion {commit}, its files {}", found.now.tree))
}

/// Writes down the framework that the app at `root` uses, and says what changed since the one before.
///
/// # Errors
/// When the checkout cannot be read or the file cannot be written.
pub fn take_over(root: &Path) -> Result<String, String> {
    /// More commits are counted and not listed.
    const SHOWN: usize = 20;
    let Some(found) = find(root)? else { return Ok(String::new()) };
    if found.locked.as_ref() == Some(&found.now) {
        return Ok(String::new());
    }
    fs::write(&found.lock, found.now.render()).map_err(|e| format!("cannot write {}: {e}", found.lock.display()))?;
    let Some(before) = &found.locked else {
        return Ok(format!("{LOCK}: this app is built with the framework {}. Commit it.\n", found.now.name(&Framework { commit: "none".into(), tree: String::new() })));
    };
    let mut said = format!("{LOCK}: the framework was {} and is {}. Commit it.\n", before.name(&found.now), found.now.name(before));
    let range = format!("{}..{}", before.commit, found.now.commit);
    let log = Command::new("git").arg("-C").arg(&found.checkout).args(["log", "--format=%h %s", &range]).output();
    let log = log.ok().filter(|out| out.status.success() && !before.commit.is_empty()).map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
    match log {
        Some(log) => {
            for line in log.lines().take(SHOWN) {
                let _ = writeln!(said, "    {line}");
            }
            let more = log.lines().count().saturating_sub(SHOWN);
            if more > 0 {
                let _ = writeln!(said, "    and {more} more: git -C {} log {range}", found.checkout.display());
            }
            if log.is_empty() && before.commit != found.now.commit {
                said += "    it is an older one: nothing came in between\n";
            }
        }
        None => said += "    the commits in between are not in that checkout\n",
    }
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::TempDirGuard;

    fn git(dir: &Path, args: &[&str]) {
        let args = [&["-c", "user.name=a", "-c", "user.email=a@example.com"], args].concat();
        assert!(Command::new("git").arg("-C").arg(dir).args(args).status().unwrap().success());
    }

    #[test]
    fn an_app_names_its_framework_and_hears_of_another() {
        let dir = TempDirGuard::new("framework_lock").unwrap();
        let write = |path: &str, text: &str| {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("scion/crates/scion-core/Cargo.toml", "[package]\nname = \"scion-core\"\nversion = \"0.1.0\"\n[workspace]\n");
        write("scion/crates/scion-core/src/lib.rs", "");
        write("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[workspace]\n[dependencies]\nscion-core = { path = \"../scion/crates/scion-core\" }\n");
        write("app/src/lib.rs", "");
        let (app, scion) = (dir.path().join("app"), dir.path().join("scion"));
        git(&scion, &["init", "-q"]);
        git(&scion, &["add", "-A"]);
        git(&scion, &["commit", "-qm", "the first"]);
        assert!(difference(&app).unwrap().unwrap().contains("does not say which framework"));
        assert!(take_over(&app).unwrap().starts_with("scion.lock: this app is built with the framework "));
        assert_eq!((difference(&app), take_over(&app)), (Ok(None), Ok(String::new())));
        assert!(built_with(&app).unwrap().starts_with("built with Scion "));

        // A file that somebody changed, one that Git does not know yet, and a commit.
        write("scion/crates/scion-core/src/lib.rs", "// changed\n");
        assert!(difference(&app).unwrap().unwrap().contains(" with other files ("));
        write("scion/crates/scion-core/src/lib.rs", "");
        assert_eq!(difference(&app), Ok(None));
        write("scion/crates/scion-core/src/more.rs", "");
        assert!(difference(&app).unwrap().is_some());
        git(&scion, &["add", "-A"]);
        git(&scion, &["commit", "-qm", "a second one"]);
        let said = difference(&app).unwrap().unwrap();
        assert!(said.contains("scion.lock names") && said.contains("`scion lock` takes this one over") && !said.contains('\n'), "{said}");
        let said = take_over(&app).unwrap();
        assert!(said.contains("the framework was ") && said.contains(" a second one\n") && !said.contains("the first"), "{said}");
        assert_eq!(difference(&app), Ok(None));

        // An app inside the framework is a part of it.
        write("scion/crates/demo/Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n[workspace]\n[dependencies]\nscion-core = { path = \"../scion-core\" }\n");
        write("scion/crates/demo/src/lib.rs", "");
        assert_eq!(difference(&scion.join("crates/demo")), Ok(None));
    }

    /// Without Git it is held by its files.
    #[test]
    fn a_checkout_without_a_commit_is_held_too() {
        let dir = TempDirGuard::new("framework_files").unwrap();
        fs::create_dir_all(dir.path().join("crates/a/target")).unwrap();
        fs::write(dir.path().join("crates/a/lib.rs"), "one").unwrap();
        // The temporary directory itself is in no repository.
        let first = Framework::at(dir.path()).unwrap();
        fs::write(dir.path().join("crates/a/target/x"), "built").unwrap();
        assert_eq!(Framework::at(dir.path()).unwrap(), first);
        fs::write(dir.path().join("crates/a/lib.rs"), "two").unwrap();
        assert_ne!(Framework::at(dir.path()).unwrap(), first);
        assert_eq!(Framework::read(&first.render()), Some(first));
    }
}
