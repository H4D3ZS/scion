//! The versions a generated package is built with.
//!
//! Without a lockfile Cargo takes the newest version of every crate that day. Those are not the ones the
//! framework is tested with nor the ones an app ships with, and a machine without a network does not have them.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

/// One `[[package]]` of a lockfile.
struct Package {
    name: String,
    version: String,
    /// Its lines up to `dependencies`: name, version, source, checksum.
    about: String,
    /// Name and version of each package it builds against.
    needs: Vec<(String, String)>,
}

impl Package {
    /// Whether Cargo builds this one where `version` of `name` was asked for: it takes one of all compatible versions.
    fn stands_for(&self, name: &str, version: &str) -> bool {
        self.name == name && range(&self.version) == range(version)
    }
}

/// The part of a version that compatible ones have in common: up to its first number that is not 0.
fn range(version: &str) -> &str {
    let mut end = 0;
    for number in version.split(['.', '-', '+']).take(3) {
        end += number.len() + 1;
        if number != "0" {
            break;
        }
    }
    &version[..version.len().min(end - 1)]
}

/// The packages in the text of a lockfile. It names a version it builds against only where it has several.
fn packages(lock: &str) -> Vec<Package> {
    let quoted = |line: &str| line.split('"').nth(1).unwrap_or_default().to_string();
    let field = |block: &str, key: &str| block.lines().find(|line| line.starts_with(key)).map(quoted);
    let blocks = lock.split("\n\n").map(str::trim).filter(|block| block.starts_with("[[package]]"));
    let mut found: Vec<Package> = blocks
        .filter_map(|block| {
            let (about, needs) = block.split_once("\ndependencies = [").unwrap_or((block, ""));
            let needs = needs.lines().filter(|line| line.starts_with(" \"")).map(|line| {
                let need = quoted(line);
                let mut words = need.split(' ').map(str::to_string);
                (words.next().unwrap_or_default(), words.next().unwrap_or_default())
            });
            Some(Package { name: field(block, "name = ")?, version: field(block, "version = ")?, about: about.to_string(), needs: needs.collect() })
        })
        .collect();
    let versions: Vec<_> = found.iter().map(|package| (package.name.clone(), package.version.clone())).collect();
    for (name, version) in found.iter_mut().flat_map(|package| &mut package.needs).filter(|(_, version)| version.is_empty()) {
        *version = versions.iter().find(|(named, _)| named == name).map(|(_, version)| version.clone()).unwrap_or_default();
    }
    found
}

/// The lockfiles `files` as one, or `None` when there is none to read. Of compatible versions of a crate it has that of the
/// first file with one, and everything that builds against the crate names that. Cargo drops what nothing needs.
pub(crate) fn joined(files: &[&Path]) -> Option<String> {
    let mut lock = None;
    let mut chosen: Vec<Package> = Vec::new();
    for text in files.iter().filter_map(|file| fs::read_to_string(file).ok()) {
        let text = text.replace("\r\n", "\n");
        // The comment and the format version stand before the first package.
        let head = text.split("[[package]]").next().unwrap_or_default();
        lock.get_or_insert_with(|| format!("{}\n", head.trim_end()));
        let earlier = chosen.len();
        for package in packages(&text) {
            if !chosen[..earlier].iter().any(|taken| taken.stands_for(&package.name, &package.version)) {
                chosen.push(package);
            }
        }
    }
    let mut lock = lock?;
    for package in &chosen {
        let _ = write!(lock, "\n{}\n", package.about);
        if !package.needs.is_empty() {
            lock.push_str("dependencies = [\n");
            for (name, version) in &package.needs {
                let taken = chosen.iter().find(|taken| taken.stands_for(name, version)).map_or(version, |taken| &taken.version);
                let _ = writeln!(lock, " \"{name} {taken}\",");
            }
            lock.push_str("]\n");
        }
    }
    Some(lock)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `name version` and what it needs, as a lockfile has them, and a patch that nothing uses.
    fn lock(packages: &[(&str, &[&str])]) -> String {
        let block = |(package, needs): &(&str, &[&str])| {
            let (name, version) = package.split_once(' ').unwrap();
            let needs: String = needs.iter().map(|need| format!(" \"{need}\",\n")).collect();
            let needs = if needs.is_empty() { needs } else { format!("dependencies = [\n{needs}]\n") };
            format!("\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n{needs}")
        };
        format!("version = 4\n{}", packages.iter().map(block).collect::<String>())
    }

    #[test]
    fn of_compatible_versions_the_first_file_has_the_one_that_counts() {
        let dir = std::env::temp_dir().join(format!("scion-lockfile-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (app, framework, none) = (dir.join("app.lock"), dir.join("framework.lock"), dir.join("none.lock"));
        // The app has one `rand`, so it does not say which; the framework has two and an older one of the app's.
        let unused = "\n[[patch.unused]]\nname = \"left\"\nversion = \"1.0.0\"\n";
        fs::write(&app, lock(&[("app 0.1.0", &["rand", "serde"]), ("rand 0.10.4", &[]), ("serde 1.0.2", &[])]) + unused).unwrap();
        let cli = lock(&[("cli 0.1.0", &["rand 0.10.1", "rand 0.9.5", "serde"]), ("rand 0.9.5", &["serde"]), ("rand 0.10.1", &[]), ("serde 1.9.0", &[])]);
        fs::write(&framework, cli.replace('\n', "\r\n")).unwrap();
        assert_eq!(
            joined(&[&none, &app, &framework]).unwrap(),
            lock(&[
                ("app 0.1.0", &["rand 0.10.4", "serde 1.0.2"]),
                ("rand 0.10.4", &[]),
                ("serde 1.0.2", &[]),
                ("cli 0.1.0", &["rand 0.10.4", "rand 0.9.5", "serde 1.0.2"]),
                ("rand 0.9.5", &["serde 1.0.2"]),
            ])
        );
        assert_eq!(joined(&[&none]), None);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn compatible_versions_have_a_range_in_common() {
        let ranges = ["1.2.3", "0.22.4", "0.0.3", "0.0.0", "2.0.0-rc.1", "0.4.1+wasi-0.2.4", "12"].map(range);
        assert_eq!(ranges, ["1", "0.22", "0.0.3", "0.0.0", "2", "0.4", "12"]);
    }
}
