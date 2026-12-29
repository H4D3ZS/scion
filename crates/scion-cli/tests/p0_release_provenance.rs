//! Which release binaries count as evidence for the current source (SCION016), against builds that Cargo
//! really made. They are for this machine: where a binary came from does not depend on what it runs on.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use scion_cli::release_audit::{AuditedBinary, BuiltBinary, unproven};

struct Project {
    dir: PathBuf,
    triple: String,
}

impl Project {
    fn new(name: &str) -> Self {
        let rustc = Command::new("rustc").arg("-vV").output().unwrap();
        let version = String::from_utf8(rustc.stdout).unwrap();
        let triple = version.lines().find_map(|line| line.strip_prefix("host: ")).unwrap().to_string();
        let dir = std::env::temp_dir().join(format!("scion_p0_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let project = Self { dir, triple };
        project.write(
            "Cargo.toml",
            "[package]\nname = \"p0-app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[features]\ndefault = []\nextra = []\n\
             [dependencies]\npart = { path = \"part\" }\n[workspace]\n",
        );
        project.write("part/Cargo.toml", "[package]\nname = \"part\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
        project.write("part/src/lib.rs", "pub const PART: &str = include_str!(\"../part.txt\");\n");
        project.write("part/part.txt", "one");
        project.write(
            "src/main.rs",
            "fn main() {\n    println!(\"{} {}\", part::PART, cfg!(feature = \"extra\"));\n}\n",
        );
        project
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn cargo(&self) -> Command {
        let mut cargo = Command::new("cargo");
        cargo.current_dir(&self.dir).env("CARGO_TARGET_DIR", self.dir.join("target"));
        cargo
    }

    fn build(&self, more: impl FnOnce(&mut Command) -> &mut Command) {
        let mut cargo = self.cargo();
        cargo.args(["build", "--release", "--target", &self.triple]);
        let out = more(&mut cargo).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    fn binary(&self) -> PathBuf {
        self.dir.join("target").join(&self.triple).join("release/p0-app")
    }

    /// Why the binary is not evidence, or nothing when it is.
    fn doubt(&self) -> Option<String> {
        let path = self.binary();
        let bytes = fs::read(&path).unwrap();
        let record = AuditedBinary {
            path: "p0-app".to_string(),
            sha256: scion_cli::plugin::sha256_hex(&bytes),
            size_bytes: bytes.len() as u64,
            findings: Vec::new(),
        };
        let doubt = unproven(&self.dir, &[BuiltBinary { record, found: Vec::new(), path: path.clone() }]).pop();
        assert_eq!(fs::read(&path).unwrap(), bytes, "asking about a binary replaced it");
        let left = fs::read_dir(path.ancestors().nth(2).unwrap()).unwrap().flatten();
        assert!(left.into_iter().all(|entry| !entry.file_name().to_string_lossy().starts_with(".scion")));
        doubt.map(|(_, why)| why)
    }

    /// Upstream Cargo keeps one build of each unit, so there the bytes can be unknown instead.
    fn assert_doubted(&self, because: &str) {
        let why = self.doubt().unwrap_or_else(|| panic!("accepted, though: {because}"));
        assert!(why.contains(because) || why.contains("keeps no build of these bytes"), "{why}");
        assert!(why.contains("cargo build --release"), "{why}");
    }

    /// Marks a file as written now, without changing it.
    fn touch(&self, path: &str) {
        fs::File::options().append(true).open(self.dir.join(path)).unwrap().set_modified(SystemTime::now()).unwrap();
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        // The Cargo fork keeps the units of this project outside it, in a directory named after the package.
        let out = self.cargo().args(["metadata", "--no-deps", "--offline", "--format-version", "1"]).output();
        let metadata: serde_json::Value =
            out.ok().and_then(|out| serde_json::from_slice(&out.stdout).ok()).unwrap_or_default();
        let units = metadata["build_directory"].as_str().map(Path::new);
        let named = |dir: &&Path| dir.file_name().is_some_and(|name| name.to_string_lossy().starts_with("p0-app-"));
        if let Some(units) = units.filter(named) {
            let _ = fs::remove_dir_all(units);
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn what_cargo_built_from_this_source_is_evidence_whatever_the_file_times_say() {
    let project = Project::new("cached");
    project.build(|cargo| cargo);
    assert_eq!(project.doubt(), None, "cold");
    project.build(|cargo| cargo);
    assert_eq!(project.doubt(), None, "warm");

    // A source is touched, or changed and restored, and the binary is deleted: a Cargo that keeps its
    // units by content links the old file back, older than the source.
    project.touch("part/src/lib.rs");
    project.build(|cargo| cargo);
    assert_eq!(project.doubt(), None, "touched");
    project.write("part/part.txt", "two");
    project.write("part/part.txt", "one");
    fs::remove_file(project.binary()).unwrap();
    project.build(|cargo| cargo);
    assert_eq!(project.doubt(), None, "restored");
}

#[test]
fn a_binary_of_an_earlier_source_is_not_evidence() {
    let project = Project::new("stale");
    project.build(|cargo| cargo);
    // A dirty tree is fine as long as it is the tree that was built.
    for (file, text) in [("part/part.txt", "two"), ("src/main.rs", "fn main() {\n    println!(\"{}\", part::PART);\n}\n")] {
        project.write(file, text);
        project.assert_doubted("Cargo would compile");
        // Asking did not build it.
        project.assert_doubted("Cargo would compile");
        project.build(|cargo| cargo);
        assert_eq!(project.doubt(), None, "{file}");
    }
}

#[test]
fn a_binary_that_was_put_there_is_not_evidence() {
    let project = Project::new("swapped");
    project.build(|cargo| cargo);
    let one = fs::read(project.binary()).unwrap();
    project.write("part/part.txt", "two");
    project.build(|cargo| cargo);
    let binary = project.binary();
    let put = |bytes: &[u8]| {
        fs::remove_file(&binary).unwrap();
        fs::write(&binary, bytes).unwrap();
    };

    // Both are newer than every source.
    put(b"another program");
    project.assert_doubted("keeps no build");
    // A build of this project, but of the source as it was.
    put(&one);
    project.assert_doubted("another binary");

    // Written over in place. Where the file is a hard link to Cargo's own copy, this changes that too, and
    // Cargo then calls the wrong bytes up to date.
    fs::remove_file(&binary).unwrap();
    project.build(|cargo| cargo);
    assert_eq!(project.doubt(), None);
    fs::write(&binary, &one).unwrap();
    assert!(project.doubt().is_some());
}

#[test]
fn a_binary_is_compared_with_a_build_of_its_own_features_and_symbols() {
    let project = Project::new("options");
    project.build(|cargo| cargo.args(["--features", "extra"]));
    assert_eq!(project.doubt(), None, "features");
    project.build(|cargo| cargo.arg("--no-default-features"));
    assert_eq!(project.doubt(), None, "no default features");
    project.write("part/part.txt", "two");
    project.assert_doubted("Cargo would compile");

    // As `scion ship` and `scion build --release` build for iOS.
    if cfg!(target_os = "macos") {
        project.build(|cargo| {
            cargo
                .envs(scion_cli::symbols::ios_symbol_env())
                .env("IPHONEOS_DEPLOYMENT_TARGET", scion_cli::store_audit::MIN_IOS_VERSION)
        });
        assert_eq!(project.doubt(), None, "symbols");
    }
}
