//! A small project in Git for the tests of `docs/sdlc/`, with people who can sign. Their keys are made for one test, in its own
//! temporary folder, and are gone with it.
#![allow(dead_code, reason = "each test file uses a part of it")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use scion_cli::receipts::ReceiptStore;
use scion_cli::sdlc::{Judgement, Line, approval, judge};

pub const STORY: &str = "docs/sdlc/stories/STORY-0001.toml";
pub const REQUIREMENT: &str = "docs/sdlc/requirements/REQ-0001.toml";
pub const RELEASE: &str = "docs/sdlc/releases/REL-0001.toml";

/// A criterion that the test of the app shows.
pub const TESTED: &str = "\n[[criteria]]\nid = \"C1\"\ntext = \"One and one is two\"\ntest = \"lib::adds\"\n";

/// Written once the program ran, which may have built something.
const RAN: &str = "ran";

/// `project/` is an app with one test. The keys and the receipts are beside it.
pub struct Home(pub PathBuf);

pub fn said(line: &Line) -> &str {
    let (Line::Ran(said) | Line::NotRun(said) | Line::Nothing(said) | Line::Open(said)) = line;
    said
}

impl Home {
    /// An app that works as `sdlc` says: the lines below `[sdlc]`.
    pub fn new(sdlc: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("scion-sdlc-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().canonicalize().unwrap().join(name);
        let _ = fs::remove_dir_all(&dir);
        let home = Self(dir);
        fs::create_dir_all(home.root()).unwrap();
        home.git(&["init", "--quiet", "-b", "main"]);
        home.write("Cargo.toml", "[package]\nname = \"adder\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n");
        home.write("Cargo.lock", "version = 4\n\n[[package]]\nname = \"adder\"\nversion = \"0.1.0\"\n");
        home.write("src/lib.rs", "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(1 + 1, 2);\n    }\n}\n");
        home.write(".gitignore", "/target\n");
        if !sdlc.is_empty() {
            home.write("scion.toml", &format!("[app]\nname = \"Adder\"\n\n[sdlc]\n{sdlc}\n"));
        }
        home.commit();
        home
    }

    pub fn root(&self) -> PathBuf {
        self.0.join("project")
    }

    pub fn store(&self) -> ReceiptStore {
        ReceiptStore::at(self.0.join(".scion/receipts"))
    }

    pub fn write(&self, file: &str, text: &str) {
        let path = self.root().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub fn read(&self, file: &str) -> String {
        fs::read_to_string(self.root().join(file)).unwrap()
    }

    pub fn remove(&self, file: &str) {
        fs::remove_file(self.root().join(file)).unwrap();
    }

    pub fn git(&self, args: &[&str]) -> String {
        self.git_in(&self.root(), args)
    }

    pub fn git_in(&self, dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// Commits everything.
    pub fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "--quiet", "--allow-empty", "-m", "x"]);
    }

    /// STORY-0001 in `state`, with `more` lines and the criterion that has a test.
    pub fn story(&self, state: &str, more: &str) {
        self.write(STORY, &format!("title = \"It adds\"\nstate = \"{state}\"\n{more}{TESTED}"));
    }

    pub fn judge(&self) -> Judgement {
        judge(&self.root(), &self.store()).expect("records")
    }

    pub fn next(&self) -> String {
        self.judge().next.unwrap_or_default()
    }

    pub fn findings(&self) -> Vec<String> {
        self.judge().findings.into_iter().map(|found| format!("{}: {}", found.file, found.message)).collect()
    }

    /// Exactly one thing is wrong: in `file`, and `why` is in the message.
    #[track_caller]
    pub fn refuses(&self, file: &str, why: &str) {
        let found = self.findings();
        assert!(found.len() == 1 && found[0].starts_with(&format!("{file}: ")) && found[0].contains(why), "wanted {file}: {why}\n{found:#?}");
    }

    #[track_caller]
    pub fn accepts(&self) {
        assert_eq!(self.findings(), Vec::<String>::new());
    }

    /// Makes a key for `who`, unless there is one, and gives the file of its public half.
    pub fn key(&self, who: &str) -> String {
        let key = self.0.join(who);
        if !key.exists() {
            let made = Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-C", who, "-f"]).arg(&key).status().unwrap();
            assert!(made.success());
        }
        key.with_extension("pub").to_str().unwrap().to_string()
    }

    /// The unsigned entry that `scion knowledge approval` writes for `args`.
    pub fn draft(&self, args: &[&str]) -> Result<String, String> {
        let root = self.root();
        let args: Vec<String> = args.iter().chain(&["--root", root.to_str().unwrap()]).map(ToString::to_string).collect();
        approval(&args).map_err(|e| e.to_string())?;
        let mut unsigned = self.entries().into_iter().filter(|file| !self.root().join(format!("{file}.sig")).exists());
        Ok(unsigned.next_back().expect("a draft"))
    }

    /// The entries, by file.
    pub fn entries(&self) -> Vec<String> {
        let files = fs::read_dir(self.root().join("docs/sdlc/approvals")).into_iter().flatten().flatten();
        let mut files: Vec<String> = files.map(|file| format!("docs/sdlc/approvals/{}", file.file_name().to_string_lossy())).filter(|file| file.ends_with(".toml")).collect();
        files.sort();
        files
    }

    /// Signs `file` with the key of `who`, for `what`.
    pub fn sign_for(&self, what: &str, file: &str, who: &str) {
        self.key(who);
        let _ = fs::remove_file(self.root().join(format!("{file}.sig")));
        let out = Command::new("ssh-keygen").args(["-Y", "sign", "-n", what, "-f"]).arg(self.0.join(who)).arg(self.root().join(file)).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    pub fn sign(&self, file: &str, who: &str) {
        self.sign_for("scion-approval", file, who);
    }

    /// Writes what `args` ask for, lets `who` sign it, and gives the file.
    #[track_caller]
    pub fn signed(&self, args: &[&str], who: &str) -> String {
        let file = self.draft(&[args, &["--by", who]].concat()).unwrap();
        self.sign(&file, who);
        file
    }

    #[track_caller]
    pub fn approve(&self, id: &str, who: &str) -> String {
        self.signed(&[id], who)
    }

    #[track_caller]
    pub fn reject(&self, id: &str, who: &str) -> String {
        self.signed(&[id, "--reject", "--because", "no"], who)
    }

    /// A list that `who` writes by hand, with nobody else in it, to come after the entries `after`.
    pub fn forge_list(&self, who: &str, after: &str) {
        let key = fs::read_to_string(self.key(who)).unwrap().split(' ').take(2).collect::<Vec<_>>().join(" ");
        let file = format!("docs/sdlc/approvals/{who}.toml");
        self.write(&file, &format!("about = \"approvers\"\ndecision = \"approve\"\nby = \"{who}\"\nafter = [{after}]\napprovers = [\"{who} {key}\"]\n"));
        self.sign(&file, who);
    }

    /// The list of approvers, with `who` alone in it.
    #[track_caller]
    pub fn first_list(&self, who: &str) -> String {
        self.add(who, who)
    }

    /// Lets `by` sign a list that has `who` as well.
    #[track_caller]
    pub fn add(&self, who: &str, by: &str) -> String {
        self.signed(&["approvers", "--add", who, "--key", &self.key(who)], by)
    }

    #[track_caller]
    pub fn take_off(&self, who: &str, by: &str) -> String {
        self.signed(&["approvers", "--remove", who], by)
    }

    /// Runs the program with a home of its own, and gives whether it succeeded and all it said.
    pub fn scion(&self, args: &[&str], env: &[(&str, &str)]) -> (bool, String) {
        fs::write(self.0.join(RAN), "").unwrap();
        let real = PathBuf::from(std::env::var_os("HOME").unwrap());
        let keep = |name: &str, dir: &str| std::env::var_os(name).unwrap_or_else(|| real.join(dir).into());
        let out = Command::new(env!("CARGO_BIN_EXE_scion"))
            .args(args)
            .current_dir(self.root())
            .env("CARGO_HOME", keep("CARGO_HOME", ".cargo"))
            .env("RUSTUP_HOME", keep("RUSTUP_HOME", ".rustup"))
            .env("CARGO_TARGET_DIR", self.0.join("target"))
            .env("HOME", &self.0)
            .envs(env.iter().copied())
            .output()
            .unwrap();
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }

    /// Runs the tests of `named`, as a person does.
    pub fn receipt(&self, named: &str) -> (bool, String) {
        self.receipt_with(named, &[])
    }

    pub fn receipt_with(&self, named: &str, env: &[(&str, &str)]) -> (bool, String) {
        self.scion(&["knowledge", "receipt", named], env)
    }
}

impl Home {
    /// Cargo can keep what it built outside of the project, whatever it was told, and says where. That directory is of this project alone.
    fn drop_build_files(&self) {
        let out = Command::new("cargo").args(["metadata", "--no-deps", "--offline", "--format-version", "1"]).current_dir(self.root()).output();
        let said: serde_json::Value = out.ok().and_then(|out| serde_json::from_slice(&out.stdout).ok()).unwrap_or_default();
        let Some(dir) = said["build_directory"].as_str().map(PathBuf::from) else { return };
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        if ["adder-", "inner-", "project-"].iter().any(|own| name.starts_with(own)) {
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        if self.0.join(RAN).exists() {
            self.drop_build_files();
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}
