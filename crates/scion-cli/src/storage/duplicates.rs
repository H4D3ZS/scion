//! `scion storage duplicates`: large files that are on disk more than once.
//!
//! It only reports. A model can be somebody's only copy under that name, and Cargo hard-links or
//! rebuilds its own artifacts, so which copy may go is for the user to say.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{Result, cargo_home, usage};
use crate::paths::{home_dir, scion_home};
use crate::ship::format_bytes;

const USAGE: &str = "usage: scion storage duplicates [--min-mb 64] [--json]";
const MIB: u64 = 1024 * 1024;

/// Where the common tools keep model files.
pub(super) fn model_dirs() -> Vec<(&'static str, PathBuf, &'static str)> {
    let home = home_dir();
    let hub = std::env::var_os("HF_HOME")
        .map_or_else(|| home.join(".cache/huggingface"), PathBuf::from);
    let ollama = std::env::var_os("OLLAMA_MODELS")
        .map_or_else(|| home.join(".ollama/models"), PathBuf::from);
    vec![
        ("scion models", scion_home().join("models"), "models"),
        ("hugging face", hub, "models"),
        ("ollama", ollama, "models"),
        ("lm studio", home.join(".lmstudio/models"), "models"),
        ("llama.cpp", home.join("Library/Caches/llama.cpp"), "models"),
    ]
}

/// Files with the same content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Duplicate {
    /// SHA-256 of the content.
    pub sha256: String,
    /// Length of each copy.
    pub bytes: u64,
    /// The copies. Names for one file (hard links) are not copies.
    pub paths: Vec<PathBuf>,
}

/// Finds files of at least `min_bytes` with the same length and hash below `roots`.
fn find(roots: &[PathBuf], min_bytes: u64) -> Vec<Duplicate> {
    let mut by_size: BTreeMap<u64, Vec<PathBuf>> = BTreeMap::new();
    let mut seen = HashSet::new();
    for root in roots {
        usage(root, &[], &mut |path| {
            let Ok(meta) = fs::symlink_metadata(path) else { return };
            if meta.len() >= min_bytes && seen.insert(identity(path, &meta)) {
                by_size.entry(meta.len()).or_default().push(path.to_path_buf());
            }
        });
    }
    let mut out = Vec::new();
    for (bytes, paths) in by_size.into_iter().filter(|(_, paths)| paths.len() > 1) {
        let mut by_hash: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for path in paths {
            // A file that vanished or cannot be read is not known to be a copy.
            if let Ok(hash) = sha256(&path) {
                by_hash.entry(hash).or_default().push(path);
            }
        }
        out.extend(
            by_hash
                .into_iter()
                .filter(|(_, paths)| paths.len() > 1)
                .map(|(sha256, paths)| Duplicate { sha256, bytes, paths }),
        );
    }
    out.sort_by_key(|d| std::cmp::Reverse(d.bytes * (d.paths.len() as u64 - 1)));
    out
}

#[cfg(unix)]
fn identity(_path: &Path, meta: &fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

#[cfg(not(unix))]
fn identity(path: &Path, _meta: &fs::Metadata) -> PathBuf {
    path.to_path_buf()
}

fn sha256(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut chunk = vec![0u8; MIB as usize];
    loop {
        match file.read(&mut chunk)? {
            0 => break,
            n => hasher.update(&chunk[..n]),
        }
    }
    Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Entry point for `scion storage duplicates`.
pub(super) fn run(args: &[String]) -> Result<()> {
    let (mut json, mut min_mb) = (false, 64u64);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--min-mb" => {
                let value = args.next().ok_or("--min-mb needs a value")?;
                min_mb = value.parse().map_err(|_| "--min-mb needs a number")?;
            }
            other => return Err(format!("unexpected argument `{other}`\n{USAGE}").into()),
        }
    }
    let mut roots: Vec<PathBuf> = model_dirs().into_iter().map(|(_, path, _)| path).collect();
    roots.extend([cargo_home().join("targets"), scion_home().join("cache")]);
    let found = find(&roots, min_mb.saturating_mul(MIB).max(1));
    if json {
        println!("{}", serde_json::to_string_pretty(&found)?);
        return Ok(());
    }
    let mut extra = 0u64;
    for duplicate in &found {
        extra += duplicate.bytes * (duplicate.paths.len() as u64 - 1);
        println!(
            "warning: {} copies of {} (sha256 {})",
            duplicate.paths.len(),
            format_bytes(duplicate.bytes),
            &duplicate.sha256[..16]
        );
        for path in &duplicate.paths {
            println!("  {}", path.display());
        }
    }
    println!("{} in extra copies; nothing was deleted", format_bytes(extra));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_equal_content_in_different_files_is_a_duplicate() {
        let dir = std::env::temp_dir().join(format!("scion-duplicates-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("b")).unwrap();
        fs::write(dir.join("one"), b"same content").unwrap();
        fs::write(dir.join("b/two"), b"same content").unwrap();
        fs::write(dir.join("other"), b"same length.").unwrap();
        fs::write(dir.join("small"), b"x").unwrap();
        fs::write(dir.join("b/small"), b"x").unwrap();
        fs::hard_link(dir.join("one"), dir.join("link")).unwrap();
        // The same root twice must not make a file its own copy.
        let found = find(&[dir.clone(), dir.join("b"), dir.join("absent")], 2);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].bytes, found[0].paths.len()), (12, 2), "{found:?}");
        assert!(found[0].paths.contains(&dir.join("b/two")));
        fs::remove_dir_all(&dir).unwrap();
    }
}
