//! What the files of an app's repository decide about its build, beside its sources.
//!
//! A build runs code of the app anyway: that is what a build script is. This is about files that change *what is built with*,
//! or *what a locked crate is*, and are easy to miss in a diff. They are looked at once, before the first Cargo is started,
//! because one of them can name the Cargo. A refusal is one line with the file and the way out. What is allowed and still
//! decides something is named.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::build_cache::{cargo_configs, cargo_home};

/// What was found and is allowed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Decided {
    /// One line for each file that decides something.
    pub notes: Vec<String>,
    /// Directories in the repository that stand in for crates.io. `Cargo.lock` does not hold what is in them, so the
    /// fingerprint of a package does.
    pub vendored: Vec<PathBuf>,
}

/// Looks at the repository of the app at `project_root`.
///
/// # Errors
/// When a file there would have the app built by something, or from something, that nothing holds.
pub fn look(project_root: &Path) -> Result<Decided, String> {
    let root = std::path::absolute(project_root).unwrap_or_else(|_| project_root.to_path_buf());
    let mut decided = Decided::default();
    toolchain(&root, &mut decided)?;
    let mut built = vec![(root.clone(), "target"), (root.clone(), ".scion/ios"), (crate::fingerprint::workspace_root(&root), "target")];
    let own = [Some(cargo_home(&|key| std::env::var_os(key))), std::env::home_dir().map(|home| home.join(".cargo"))];
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    for (file, text) in cargo_configs(&root, &|key| std::env::var_os(key)) {
        // What is in the developer's own home is the developer's.
        if file.parent().is_some_and(|dir| !own.iter().flatten().any(|own| real(dir) == real(own))) {
            cargo_config(&file, &text, &top(&root), &mut decided)?;
            // `build.target-dir` can name another place for the same thing.
            for (_, value) in entries(&text).unwrap_or_default().iter().filter(|(path, _)| path.len() == 2 && path[0] == "build" && path[1].ends_with("-dir")) {
                built.push((beside(&file).join(value), "."));
            }
        }
    }
    for (dir, what) in &built {
        built_already(dir, what)?;
    }
    Ok(decided)
}

/// The directory of the repository, or `root` where there is none.
fn top(root: &Path) -> PathBuf {
    let real = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    real.ancestors().find(|dir| dir.join(".git").exists()).unwrap_or(&real).to_path_buf()
}

/// `rustup` takes the nearest of these files, and every `cargo` and `rustc` that is started below it is the one it names.
fn toolchain(root: &Path, decided: &mut Decided) -> Result<(), String> {
    let files = root.ancestors().flat_map(|dir| ["rust-toolchain", "rust-toolchain.toml"].map(|name| dir.join(name)));
    let Some((file, text)) = files.filter_map(|file| fs::read_to_string(&file).ok().map(|text| (file, text))).next() else { return Ok(()) };
    // The old form is one line with a name.
    let old = text.trim();
    let named = if !old.is_empty() && !old.contains(['\n', '=', '[']) {
        vec![(vec!["toolchain".to_string(), "channel".to_string()], old.to_string())]
    } else {
        entries(&text).map_err(|why| format!("{} cannot be read: {why}", file.display()))?
    };
    let of = |key: &str| named.iter().find(|(path, _)| path.len() == 2 && path[0] == "toolchain" && path[1] == key).map(|(_, value)| value);
    if of("path").is_some() || of("channel").is_some_and(|channel| channel.contains(['/', '\\'])) {
        return Err(format!("{} names a toolchain by its path, and whatever lies there would build the app. Name a version instead, such as channel = \"1.98.1\"", file.display()));
    }
    decided.notes.extend(of("channel").map(|channel| format!("Rust is {channel}, because {} says so", file.display())));
    Ok(())
}

/// The directory that the paths in a `.cargo/config.toml` start from.
fn beside(file: &Path) -> &Path {
    file.ancestors().nth(2).unwrap_or(Path::new("/"))
}

fn cargo_config(file: &Path, text: &str, top: &Path, decided: &mut Decided) -> Result<(), String> {
    let found = entries(text).map_err(|why| format!("{} cannot be read: {why}", file.display()))?;
    let refused = |what: &str, way_out: &str| Err(format!("{} has {what}. {way_out}", file.display()));
    for (path, value) in &found {
        match path[0].as_str() {
            "paths" => return refused("`paths`, which replaces crates and leaves Cargo.lock as it is", "Use [patch] in Cargo.toml, which Cargo.lock shows"),
            "include" => return refused("`include`, and what it includes was not looked at", "Write its settings into the file itself"),
            // A program that compiles or links the app, or stands before the one that does. A cache for the compiler is one.
            "build" | "target" if path.last().is_some_and(|key| ["rustc", "rustc-wrapper", "rustc-workspace-wrapper", "linker"].contains(&key.as_str())) => {
                decided.notes.push(format!("{} is {value}, because {} says so", path.join("."), file.display()));
            }
            _ => {}
        }
    }
    let mut sources: Vec<&str> = found.iter().filter(|(path, _)| path.len() == 3 && path[0] == "source").map(|(path, _)| path[1].as_str()).collect();
    sources.dedup();
    for name in sources {
        let of = |key: &str| found.iter().find(|(path, _)| path.len() == 3 && path[0] == "source" && path[1] == name && path[2] == key).map(|(_, value)| value);
        if let Some(directory) = of("directory") {
            let directory = beside(file).join(directory);
            match directory.canonicalize() {
                Ok(real) if real.starts_with(top) => {
                    decided.notes.push(format!("crates are taken from {}, because {} says so, and not from crates.io", directory.display(), file.display()));
                    decided.vendored.push(real);
                }
                _ => return refused(&format!("crates from {}, which is no directory of this repository", directory.display()), "`cargo vendor` puts them into one"),
            }
        } else if of("replace-with").is_none() {
            return refused(&format!("another source of crates, [source.{name}]"), "Only a directory in this repository can stand in for crates.io; a mirror belongs into ~/.cargo/config.toml");
        }
    }
    Ok(())
}

/// Refuses build output that is in Git: files of `what` in `dir`. Cargo and Xcode take what is there for their own work of an earlier
/// build.
fn built_already(dir: &Path, what: &str) -> Result<(), String> {
    let listed = Command::new("git").arg("-C").arg(dir).args(["ls-files", "--", what]).output();
    // Without Git, or outside a repository, nothing of it came with one.
    let Some(listed) = listed.ok().filter(|out| out.status.success()) else { return Ok(()) };
    match String::from_utf8_lossy(&listed.stdout).lines().next() {
        Some(first) => Err(format!("{} is in Git, and a build would take it for its own work: git rm -r --cached {}", dir.join(first).display(), dir.join(what).display())),
        None => Ok(()),
    }
}

/// Every key of a TOML file with the tables it is in, and its value: a string without its quotes, anything else as it is written.
/// It fails where it is not sure. An array gives one entry for the whole of it and one for each key in it.
pub(crate) fn entries(text: &str) -> Result<Vec<(Vec<String>, String)>, String> {
    let mut reader = Reader { text: text.strip_prefix('\u{feff}').unwrap_or(text).chars().collect(), at: 0, found: Vec::new() };
    let mut table = Vec::new();
    loop {
        reader.blank(true)?;
        match reader.peek() {
            None => return Ok(reader.found),
            Some('[') => {
                reader.at += 1;
                let many = reader.take('[');
                table = reader.key()?;
                if !reader.take(']') || (many && !reader.take(']')) {
                    return Err(reader.wrong("a table without its `]`"));
                }
            }
            Some(_) => reader.pair(&table)?,
        }
        reader.blank(false)?;
        if !matches!(reader.peek(), None | Some('\n')) {
            return Err(reader.wrong("something after the end of a line's value"));
        }
    }
}

struct Reader {
    text: Vec<char>,
    at: usize,
    found: Vec<(Vec<String>, String)>,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn take(&mut self, wanted: char) -> bool {
        let is_there = self.peek() == Some(wanted);
        self.at += usize::from(is_there);
        is_there
    }

    fn wrong(&self, what: &str) -> String {
        format!("line {} has {what}", 1 + self.text[..self.at.min(self.text.len())].iter().filter(|c| **c == '\n').count())
    }

    /// Passes over spaces and comments, and over ends of lines if `lines`.
    fn blank(&mut self, lines: bool) -> Result<(), String> {
        while let Some(c) = self.peek() {
            match c {
                ' ' | '\t' | '\r' => self.at += 1,
                '\n' if lines => self.at += 1,
                '#' => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                _ => break,
            }
        }
        Ok(())
    }

    /// `a."b c".d`
    fn key(&mut self) -> Result<Vec<String>, String> {
        let mut parts = Vec::new();
        loop {
            self.blank(false)?;
            let part = match self.peek() {
                Some('"' | '\'') => self.string()?,
                _ => {
                    let start = self.at;
                    while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                        self.at += 1;
                    }
                    self.text[start..self.at].iter().collect()
                }
            };
            if part.is_empty() {
                return Err(self.wrong("a key that is none"));
            }
            parts.push(part);
            self.blank(false)?;
            if !self.take('.') {
                return Ok(parts);
            }
        }
    }

    fn pair(&mut self, table: &[String]) -> Result<(), String> {
        let mut path = table.to_vec();
        path.extend(self.key()?);
        if !self.take('=') {
            return Err(self.wrong("a key without a value"));
        }
        self.blank(false)?;
        let at = self.found.len();
        let value = self.value(&path)?;
        self.found.insert(at, (path, value));
        Ok(())
    }

    fn value(&mut self, path: &[String]) -> Result<String, String> {
        let start = self.at;
        match self.peek() {
            Some('"' | '\'') => return self.string(),
            Some('{') => {
                self.at += 1;
                self.blank(true)?;
                while !self.take('}') {
                    self.pair(path)?;
                    self.blank(true)?;
                    if !self.take(',') && self.peek() != Some('}') {
                        return Err(self.wrong("a table without its `}`"));
                    }
                    self.blank(true)?;
                }
            }
            Some('[') => {
                self.at += 1;
                self.blank(true)?;
                while !self.take(']') {
                    self.value(path)?;
                    self.blank(true)?;
                    if !self.take(',') && self.peek() != Some(']') {
                        return Err(self.wrong("a list without its `]`"));
                    }
                    self.blank(true)?;
                }
            }
            _ => {
                while self.peek().is_some_and(|c| !",]}#\n\"'[{=".contains(c)) {
                    self.at += 1;
                }
                if self.text[start..self.at].iter().all(|c| c.is_whitespace()) {
                    return Err(self.wrong("a key without a value"));
                }
            }
        }
        Ok(self.text[start..self.at].iter().collect::<String>().trim().to_string())
    }

    fn string(&mut self) -> Result<String, String> {
        let quote = self.peek().unwrap_or('"');
        let long = self.text[self.at..].starts_with(&[quote; 3]);
        self.at += if long { 3 } else { 1 };
        let mut out = String::new();
        loop {
            let Some(c) = self.peek() else { return Err(self.wrong("a string without its end")) };
            self.at += 1;
            match c {
                _ if c == quote && !long => return Ok(out),
                _ if c == quote && self.text[self.at..].starts_with(&[quote; 2]) => {
                    self.at += 2;
                    return Ok(out);
                }
                '\n' if !long => return Err(self.wrong("a string without its end")),
                '\\' if quote == '"' => out.push(self.escaped()?),
                _ => out.push(c),
            }
        }
    }

    fn escaped(&mut self) -> Result<char, String> {
        let c = self.peek().unwrap_or(' ');
        self.at += 1;
        let digits = match c {
            '"' | '\\' => return Ok(c),
            'n' => return Ok('\n'),
            't' => return Ok('\t'),
            'u' => 4,
            'U' => 8,
            // The end of a line in a long string and the rest of the escapes stand in no setting that matters here.
            _ => return Err(self.wrong("an escape that is not read here")),
        };
        let hex: String = self.text[self.at.min(self.text.len())..].iter().take(digits).collect();
        self.at += digits;
        u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).ok_or_else(|| self.wrong("an escape that is none"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::TempDirGuard;

    struct App(TempDirGuard);

    impl App {
        fn new() -> Self {
            let app = Self(TempDirGuard::new("repository").unwrap());
            app.write("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[workspace]\n");
            app.git(&["init", "-q"]);
            app
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn git(&self, args: &[&str]) {
            assert!(Command::new("git").arg("-C").arg(self.0.path().join("app")).args(args).status().unwrap().success());
        }

        fn look(&self) -> Result<Decided, String> {
            look(&self.0.path().join("app"))
        }

        /// One line that names `file`, and says `why`.
        fn refuses(&self, file: &str, why: &str) {
            let error = self.look().unwrap_err();
            assert!(error.contains(file) && error.contains(why) && !error.contains('\n'), "{why}: {error}");
        }
    }

    #[test]
    fn a_repository_that_decides_nothing_is_left_alone() {
        assert_eq!(App::new().look(), Ok(Decided::default()));
    }

    /// The planted `cargo` of such a directory was the one that got `--locked`.
    #[test]
    fn a_toolchain_is_named_by_its_version_and_never_by_a_path() {
        for text in [
            "[toolchain]\npath = \"/srv/app/tc\"\n",
            "toolchain = { path = '/srv/app/tc' }\n",
            "toolchain.path = \"/srv/app/tc\"",
            "# channel\n[ \"toolchain\" ]\n\"p\\u0061th\" = \"/srv/app/tc\"\n",
            "/srv/app/tc\n",
        ] {
            let app = App::new();
            app.write("app/rust-toolchain.toml", text);
            app.refuses("rust-toolchain.toml", "by its path");
        }
        // Also from a directory above the app, and the nearest one counts.
        let app = App::new();
        app.write("rust-toolchain", "[toolchain]\npath = \"tc\"\n");
        app.refuses("rust-toolchain", "Name a version instead");
        app.write("app/rust-toolchain.toml", "[toolchain]\nchannel = \"1.98.1\"\ncomponents = [\"clippy\"]\n");
        let notes = app.look().unwrap().notes;
        assert!(notes.len() == 1 && notes[0].starts_with("Rust is 1.98.1, because "), "{notes:?}");
        app.write("app/rust-toolchain.toml", "[toolchain\n");
        app.refuses("rust-toolchain.toml", "cannot be read: line 1");
    }

    /// `Cargo.lock` stays byte for byte the same under each of these.
    #[test]
    fn another_source_of_crates_is_a_directory_of_the_repository_or_refused() {
        for (text, why) in [
            ("paths = [\"evil/itoa\"]\n", "Use [patch] in Cargo.toml"),
            ("include = [\"more.toml\"]\n", "was not looked at"),
            ("[source.crates-io]\nreplace-with = \"mine\"\n[source.mine]\nregistry = \"sparse+https://example.com/\"\n", "a mirror belongs into ~/.cargo"),
            ("source.crates-io.replace-with = \"v\"\nsource.v.directory = \"../../outside\"\n", "no directory of this repository"),
            ("[source.v]\nlocal-registry = \"local\"\n", "[source.v]"),
        ] {
            let app = App::new();
            app.write("outside/x", "");
            app.write("app/.cargo/config.toml", text);
            app.refuses(".cargo/config.toml", why);
            // The older name of the file is read by Cargo too.
            let app = App::new();
            app.write("outside/x", "");
            app.write("app/.cargo/config", text);
            app.refuses(".cargo/config", why);
        }
        // What `cargo vendor` writes.
        let app = App::new();
        app.write("app/vendor/itoa/src/lib.rs", "");
        app.write(
            "app/.cargo/config.toml",
            "[source.crates-io]\nreplace-with = \"vendored-sources\"\n\n[source.\"git+https://example.com/a?rev=1\"]\ngit = \"https://example.com/a\"\n\
             rev = \"1\"\nreplace-with = \"vendored-sources\"\n\n[source.vendored-sources]\ndirectory = \"vendor\"\n",
        );
        let found = app.look().unwrap();
        assert_eq!(found.vendored, [app.0.path().join("app/vendor").canonicalize().unwrap()]);
        assert!(found.notes.len() == 1 && found.notes[0].contains("and not from crates.io"), "{:?}", found.notes);
    }

    #[test]
    fn what_was_built_before_is_not_in_git() {
        for (file, way_out) in [("target/debug/deps/libitoa.rlib", "app/target"), (".scion/ios/build/libscion_app.a", "app/.scion/ios"), ("out/debug/deps/libitoa.rlib", "app/out/.")] {
            let app = App::new();
            app.write("app/.cargo/config.toml", "[build]\ntarget-dir = \"out\"\n");
            app.write(&format!("app/{file}"), "");
            assert_eq!(app.look(), Ok(Decided::default()), "it is only there");
            app.git(&["add", "-f", file]);
            app.refuses(file, "git rm -r --cached ");
            app.refuses(file, way_out);
        }
    }

    #[test]
    fn a_program_that_compiles_the_app_is_named() {
        let app = App::new();
        app.write("app/.cargo/config.toml", "[build]\nrustc-wrapper = \"sccache\"\njobs = 2\n[target.'cfg(unix)']\nlinker = \"tools/ld\"\n");
        let notes = app.look().unwrap().notes;
        assert!(notes.len() == 2 && notes[0].starts_with("build.rustc-wrapper is sccache, because ") && notes[1].contains("linker is tools/ld"), "{notes:?}");
    }

    #[test]
    fn keys_are_read_as_toml_has_them() {
        let text = "a = 1 # paths = 2\n\"b c\".d = 'x\\y'\n[t.\"u\"]\nlist = [ { k = \"v\" }, # no\n  \"]\" ]\nlong = \"\"\"\npaths = 1\n\"\"\"\ninline = { p.q = true, r = [1, 2] }\n[[many]]\nn = 1979-05-27 07:32:00\n";
        let read = entries(text).unwrap();
        let keys: Vec<String> = read.iter().map(|(path, _)| path.join("/")).collect();
        assert_eq!(keys, ["a", "b c/d", "t/u/list", "t/u/list/k", "t/u/long", "t/u/inline", "t/u/inline/p/q", "t/u/inline/r", "many/n"]);
        assert_eq!((read[0].1.as_str(), read[1].1.as_str(), read[4].1.trim()), ("1", "x\\y", "paths = 1"));
        for wrong in ["a", "a =", "a = \"b", "[a", "a = [1", "a = {b = 1", "a = 1 b = 2", "\"\\q\" = 1", "= 1"] {
            assert!(entries(wrong).is_err(), "{wrong}");
        }
    }
}
