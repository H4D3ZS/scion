//! Which source a test ran on: every file of the repository the project is in, as it is in the directory, committed or not, and of
//! every repository beside it that it builds against. Not the part that looks as if it belonged to the project: whoever says that a file
//! does not matter has to be right each time. A commit is not asked for. The same files are the same source after a squash, on another
//! branch and on another computer.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::chain::entry_files;
use super::{Records, STATUS_FILE};
use crate::go::sha256_hex;
use crate::receipts::git;

/// Path and hash of files.
type Files = BTreeMap<String, String>;

/// What is not a part of the source.
#[derive(Default)]
struct Left {
    /// The signed entries and their signatures.
    signed: BTreeSet<PathBuf>,
    /// The records, the entries that are not signed and the page about them, unless the program speaks of them.
    others: BTreeSet<PathBuf>,
}

/// The hash of the repository that the project at `root` is in, and after it, sorted, one of each repository outside that a `path`
/// in a manifest leads to. What was read as a record or an approval is left out, unless the program speaks of it.
///
/// # Errors
/// When a part of it is in no Git repository, or a link leads out of one: nobody else could have that source.
pub(crate) fn source(root: &Path) -> Result<Vec<String>, String> {
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let own = top(&root).ok_or("this is no Git repository: `git init`")?;
    let (signed, drafts): (Vec<_>, Vec<_>) = entry_files(&root).into_iter().partition(|(_, is_signed)| *is_signed);
    // A signature is made after the source it is for. Whoever changes a signed entry has none.
    let mut records = Left { signed: signed.iter().flat_map(|(file, _)| [root.join(file), root.join(format!("{file}.sig"))]).collect(), ..Left::default() };
    let files_of = Records::read(&root).all.into_iter().map(|record| record.file).chain(drafts.into_iter().map(|(file, _)| file)).chain([STATUS_FILE.to_string()]);
    records.others = files_of.map(|file| root.join(file)).collect();
    let mut places: BTreeMap<PathBuf, Files> = BTreeMap::new();
    let mut pending = BTreeSet::from([own.clone()]);
    // The workspace can begin above the repository.
    let is_workspace = |dir: &&Path| fs::read_to_string(dir.join("Cargo.toml")).is_ok_and(|text| text.contains("[workspace"));
    pending.extend(root.ancestors().find(is_workspace).map(Path::to_path_buf));
    while let Some(dir) = pending.pop_first() {
        let place = top(&dir).ok_or_else(|| format!("{} is in no Git repository, so nobody else can have it", dir.display()))?;
        if places.contains_key(&place) {
            continue;
        }
        let found = files(&place, &records)?;
        pending.extend(neighbours(&place, &found));
        places.insert(place, found);
    }
    let digest = |files: &Files| sha256_hex(files.iter().map(|(file, hash)| format!("{hash} {file}\n")).collect::<String>().as_bytes());
    let project = places.remove(&own).unwrap_or_default();
    let mut hashes: Vec<String> = places.values().map(digest).collect();
    hashes.sort();
    hashes.insert(0, digest(&project));
    Ok(hashes)
}

/// The repository that `dir` is in.
fn top(dir: &Path) -> Option<PathBuf> {
    let top = git(dir, &["rev-parse", "--show-toplevel"]).ok()?;
    Path::new(top.trim_end_matches('\n')).canonicalize().ok()
}

/// Every file below the repository `dir` that Git has or would take, and of each repository inside it.
fn files(dir: &Path, records: &Left) -> Result<Files, String> {
    let listed = git(dir, &["ls-files", "-z", "--cached", "--others", "--exclude-standard"])?;
    let (mut found, mut of_records, mut is_named) = (Files::new(), Files::new(), false);
    for file in listed.split('\0').map(|file| file.trim_end_matches('/')).filter(|file| !file.is_empty()) {
        let path = dir.join(file);
        if records.signed.contains(&path) {
            continue;
        }
        let Ok(kind) = fs::symlink_metadata(&path) else { continue };
        if kind.is_dir() {
            // A submodule that was not fetched has no files, and is not the same as one that was.
            let inside = if top(&path).as_deref() == path.canonicalize().ok().as_deref() { files(&path, records)? } else { Files::new() };
            found.insert(format!("{file}/"), inside.len().to_string());
            found.extend(inside.into_iter().map(|(name, hash)| (format!("{file}/{name}"), hash)));
            continue;
        }
        let mut link = String::new();
        if kind.is_symlink() {
            link = fs::read_link(&path).map_err(|e| format!("{file}: {e}"))?.to_string_lossy().into_owned();
            match path.canonicalize() {
                Ok(to) if to.is_dir() && to.starts_with(dir) => {}
                Ok(to) if to.is_dir() => return Err(format!("{file} is a link to a directory outside of the repository, and nobody else has that")),
                _ => {}
            }
        }
        let bytes = if path.is_file() { fs::read(&path).map_err(|e| format!("{file}: {e}"))? } else { Vec::new() };
        // Git gives Windows other line ends.
        let text = if bytes.contains(&0) { None } else { Some(String::from_utf8_lossy(&bytes).replace("\r\n", "\n")) };
        let hash = sha256_hex(text.as_ref().map_or(&bytes[..], |text| text.as_bytes()));
        is_named |= file.ends_with(".rs") && (file.contains("sdlc/") || text.is_some_and(|text| text.contains("sdlc")));
        let into = if records.others.contains(&path) { &mut of_records } else { &mut found };
        into.insert(file.to_string(), format!("{hash} {link}"));
    }
    // A program that speaks of the records can have one in it.
    if is_named {
        found.append(&mut of_records);
    }
    Ok(found)
}

/// The directories outside `dir` that a `path` in one of its manifests names.
fn neighbours(dir: &Path, files: &Files) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    for file in files.keys().filter(|file| file.rsplit('/').next() == Some("Cargo.toml") || file.contains(".cargo/config")) {
        let manifest = dir.join(file);
        // What a `.cargo/config.toml` names is meant from the directory that `.cargo` is in.
        let from = manifest.parent().map(|from| if from.ends_with(".cargo") { from.parent().unwrap_or(from) } else { from }).unwrap_or(dir);
        let source = fs::read_to_string(&manifest).unwrap_or_default();
        // Every quoted text of a manifest that is a directory outside, whatever it is the value of.
        for named in source.split(['"', '\'']).filter(|named| !named.is_empty() && !named.contains('\n')) {
            let place = from.join(named).canonicalize().ok();
            found.extend(place.filter(|place| !place.starts_with(dir) && place.join("Cargo.toml").is_file()));
        }
    }
    found
}
