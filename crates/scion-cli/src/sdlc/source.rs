//! Which source a test ran on: the files of the project as they are in the directory, committed or not, and those of every
//! package beside it that it builds against. A commit is not asked for. The same files are the same source after a squash, on
//! another branch and on another computer.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::SDLC_DIR;
use crate::go::sha256_hex;
use crate::receipts::git;

/// The hash of the project at `root`, and after it, sorted, one of each repository or directory outside that a `path` in a
/// `Cargo.toml` leads to. Records are left out: writing one changes no program.
///
/// # Errors
/// When Git cannot list the files.
pub(crate) fn source(root: &Path) -> Result<Vec<String>, String> {
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let top = |dir: &Path| git(dir, &["rev-parse", "--show-toplevel"]).ok().and_then(|top| Path::new(top.trim_end()).canonicalize().ok());
    let own = top(&root).ok_or("this is no Git repository: `git init`")?;
    let mut project = files(&root)?;
    let mut outside: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut pending = neighbours(&root, &project);
    let mut is_whole = false;
    while let Some(dir) = pending.pop_first() {
        let place = top(&dir).unwrap_or(dir);
        if place == own {
            // It builds against its own repository, outside its directory: then that is what it is made of.
            if !is_whole {
                (is_whole, project) = (true, files(&own)?);
                pending.extend(neighbours(&own, &project));
            }
        } else if let Entry::Vacant(free) = outside.entry(place) {
            let found = files(free.key())?;
            pending.extend(neighbours(free.key(), &found));
            free.insert(digest(&found));
        }
    }
    let mut hashes: Vec<String> = outside.into_values().collect();
    hashes.sort();
    hashes.insert(0, digest(&project));
    Ok(hashes)
}

/// Path and hash of every file below `dir` that Git has or would take.
fn files(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    let listed = git(dir, &["ls-files", "-z", "--cached", "--others", "--exclude-standard"])?;
    let mut found = BTreeMap::new();
    let is_record = |file: &str| [".toml", ".sig", ".md"].iter().any(|end| file.ends_with(end)) && format!("/{file}").contains(&format!("/{SDLC_DIR}/"));
    for file in listed.split('\0').filter(|file| !file.is_empty() && !is_record(file)) {
        let path = dir.join(file);
        let Ok(kind) = fs::symlink_metadata(&path) else { continue };
        let bytes = if kind.is_symlink() {
            fs::read_link(&path).map(|to| to.to_string_lossy().into_owned().into_bytes())
        } else if kind.is_file() {
            fs::read(&path)
        } else {
            // Another repository inside this one. What it has checked out is what counts.
            Ok(git(&path, &["rev-parse", "HEAD"]).unwrap_or_default().into_bytes())
        };
        let bytes = bytes.map_err(|e| format!("{}: {e}", path.display()))?;
        // Git gives Windows other line ends.
        let is_text = !bytes.contains(&0) && bytes.windows(2).any(|pair| pair == b"\r\n");
        let hash = if is_text { sha256_hex(String::from_utf8_lossy(&bytes).replace("\r\n", "\n").as_bytes()) } else { sha256_hex(&bytes) };
        found.insert(file.to_string(), hash);
    }
    Ok(found)
}

fn digest(files: &BTreeMap<String, String>) -> String {
    sha256_hex(files.iter().map(|(file, hash)| format!("{hash} {file}\n")).collect::<String>().as_bytes())
}

/// The directories outside `dir` that a `path` in one of its manifests names.
fn neighbours(dir: &Path, files: &BTreeMap<String, String>) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    for file in files.keys().filter(|file| file.rsplit('/').next() == Some("Cargo.toml") || file.contains(".cargo/config")) {
        let manifest = dir.join(file);
        let source = fs::read_to_string(&manifest).unwrap_or_default();
        // Every quoted text in a line that has the word: `path = ".."` in a table or beside others, and `paths = [".."]`.
        for line in source.lines().filter(|line| line.contains("path")) {
            for named in line.split(['"', '\'']).skip(1).step_by(2) {
                let place = manifest.parent().unwrap_or(dir).join(named);
                if let Some(place) = place.canonicalize().ok().filter(|place| place.is_dir() && !place.starts_with(dir)) {
                    found.insert(place);
                }
            }
        }
    }
    found
}
