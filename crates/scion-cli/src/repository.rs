//! What the files of an app's repository decide about its build, beside its sources.
//!
//! A build runs code of the app anyway: that is what a build script is. This is about files that change *what is built with*,
//! or *what a locked crate is*, and are easy to miss in a diff. They are looked at once, before the first Cargo is started,
//! because one of them can name the Cargo. A refusal is one line with the file and the way out. What is allowed and still
//! decides something is named.
//!
//! It is a help for whoever reads a diff, and no protection from somebody who hides something: such a repository cannot be
//! searched to the end.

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
    // Cargo and rustup go up from where the directory is, and not from where a link to it is.
    let root = project_root.canonicalize().unwrap_or_else(|_| project_root.to_path_buf());
    let mut decided = Decided::default();
    toolchain(&root, &mut decided)?;
    let mut built = vec![root.join("target"), root.join(".scion/ios"), crate::fingerprint::workspace_root(&root).join("target")];
    let own = [Some(cargo_home(&|key| std::env::var_os(key))), std::env::home_dir().map(|home| home.join(".cargo"))];
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    for (file, text) in cargo_configs(&root, &|key| std::env::var_os(key)) {
        // What is in the developer's own home is the developer's.
        if file.parent().is_some_and(|dir| !own.iter().flatten().any(|own| real(dir) == real(own))) {
            cargo_config(&file, &text, &top(&root), &mut decided)?;
            // `build.target-dir` can name another place for the same thing.
            for (_, value) in entries(&text).unwrap_or_default().iter().filter(|(path, _)| path.len() == 2 && path[0] == "build" && path[1].ends_with("-dir")) {
                if value.contains('{') {
                    return Err(format!("{} builds into {value}, and only Cargo knows where that is. Write the directory out", file.display()));
                }
                built.push(beside(&file).join(value));
            }
        }
    }
    for dir in &built {
        built_already(dir, &top(&root))?;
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
        // The value of a variable can be a secret, and a list can have more than one line.
        let value = if path[0] == "env" { "set".to_string() } else { value.split_whitespace().collect::<Vec<_>>().join(" ") };
        let is_a_program = |key: &String| ["rustc", "rustc-wrapper", "rustc-workspace-wrapper", "linker", "rustflags", "runner"].contains(&key.as_str());
        match path[0].as_str() {
            "paths" => return refused("`paths`, which replaces crates and leaves Cargo.lock as it is", "Use [patch] in Cargo.toml, which Cargo.lock shows"),
            "include" => return refused("`include`, and what it includes was not looked at", "Write its settings into the file itself"),
            // A program that compiles or links the app, or stands before the one that does. A cache for the compiler is one. Flags and
            // variables can name one too.
            "env" | "build" | "target" if (path[0] == "env" && path.len() == 2) || path.last().is_some_and(is_a_program) => {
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

/// Refuses build output that is in Git: something at `dir` or in it, whatever the case of its letters, which a Mac does not tell apart.
/// Cargo and Xcode take what is there for their own work of an earlier build. A repository inside this one, or a link, can stand at
/// `dir` or before it.
fn built_already(dir: &Path, top: &Path) -> Result<(), String> {
    let listed = |at: &Path, what: &Path| {
        let out = Command::new("git").arg("-C").arg(at).args(["ls-files", "-s", "--"]).arg(format!(":(icase,literal){}", what.display())).output();
        // Without Git, or outside a repository, nothing of it came with one.
        out.ok().filter(|out| out.status.success()).map(|out| String::from_utf8_lossy(&out.stdout).into_owned()).unwrap_or_default()
    };
    let inside = dir.strip_prefix(top).ok();
    let first_of = |lines: String| lines.lines().next().and_then(|line| line.split_once('\t')).map(|(_, file)| file.to_string());
    let mut found = inside.and_then(|inside| first_of(listed(top, inside)));
    // Each directory before it: only a repository of its own or a link is one line of the index with that name.
    for before in inside.into_iter().flat_map(|inside| inside.ancestors().skip(1)).filter(|before| !before.as_os_str().is_empty()) {
        let name = before.display().to_string();
        let whole = listed(top, before).lines().filter(|line| line.starts_with("160000 ") || line.starts_with("120000 ")).find_map(|line| {
            line.split_once('\t').map(|(_, file)| file.to_string()).filter(|file| file.eq_ignore_ascii_case(&name))
        });
        found = found.or(whole);
    }
    // It can lie in another repository than the app.
    let found = found.map(|file| top.join(file)).or_else(|| first_of(listed(dir, Path::new("."))).map(|file| dir.join(file)));
    match found {
        Some(file) => Err(format!("{} is in Git, and a build would take it for its own work: git rm -r --cached {}", file.display(), file.display())),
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
        for file in ["target/debug/deps/libitoa.rlib", "Target/debug/x", ".scion/ios/build/libscion_app.a", ".Scion/iOS/build/x", "out/debug/deps/libitoa.rlib", "OUT/x"] {
            let app = App::new();
            app.write("app/.cargo/config.toml", "[build]\ntarget-dir = \"out\"\n");
            app.write(&format!("app/{file}"), "");
            assert_eq!(app.look(), Ok(Decided::default()), "it is only there");
            app.git(&["add", "-f", file]);
            app.refuses(file, "git rm -r --cached ");
        }
        // A plugin of the app lies in `.scion` too, and is no build output.
        let app = App::new();
        app.write("app/.scion/plugins/scion-plugin-a/src/lib.rs", "");
        app.git(&["add", "-f", ".scion"]);
        assert_eq!(app.look(), Ok(Decided::default()));
        // Another repository in the place of the directory, or before it, and a link.
        for at in [".scion", "target"] {
            let app = App::new();
            app.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{},{at}", "1".repeat(40))]);
            app.refuses(at, "is in Git");
            #[cfg(unix)]
            {
                let app = App::new();
                app.write("app/other/ios/build/x", "");
                std::os::unix::fs::symlink("other", app.0.path().join("app").join(at)).unwrap();
                app.git(&["add", "-f", at]);
                app.refuses(at, "is in Git");
            }
        }
        // Cargo fills this in, and a look for a directory of that name finds none.
        let app = App::new();
        app.write("app/.cargo/config.toml", "[build]\nbuild-dir = \"{workspace-root}/out\"\n");
        app.refuses(".cargo/config.toml", "Write the directory out");
    }

    /// Cargo goes up from the directory itself.
    #[cfg(unix)]
    #[test]
    fn a_link_to_an_app_is_followed() {
        let app = App::new();
        app.write("rust-toolchain.toml", "[toolchain]\npath = \"tc\"\n");
        let elsewhere = TempDirGuard::new("repository_link").unwrap();
        let link = elsewhere.path().join("app");
        std::os::unix::fs::symlink(app.0.path().join("app"), &link).unwrap();
        assert!(look(&link).unwrap_err().contains("by its path"));
    }

    #[test]
    fn a_program_that_compiles_the_app_is_named() {
        let app = App::new();
        app.write("app/.cargo/config.toml", "[build]\nrustc-wrapper = \"sccache\"\njobs = 2\n[target.'cfg(unix)']\nlinker = \"tools/ld\"\n");
        let notes = app.look().unwrap().notes;
        assert!(notes.len() == 2 && notes[0].starts_with("build.rustc-wrapper is sccache, because ") && notes[1].contains("linker is tools/ld"), "{notes:?}");
        app.write("app/.cargo/config.toml", "[build]\nrustflags = [\n  \"-Clinker=tools/ld\",\n]\n[env]\nCC_aarch64_apple_ios = { value = \"tools/cc\", force = true }\nTOKEN = \"secret\"\n");
        let notes = app.look().unwrap().notes;
        assert!(notes.len() == 3 && notes[0].contains("rustflags is [ \"-Clinker=tools/ld\", ]") && notes[1].starts_with("env.CC_aarch64_apple_ios is set"), "{notes:?}");
        assert!(!notes.concat().contains("secret"), "a report is read by others");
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
