//! SCION035: what a phone starts the app for with no screen finds its handler. A handler belongs in the function that runs
//! before the app is built, and that function has to run on both phones: `launch = ..` of `android_entry!` says it for
//! Android, and `main.rs` calls it for iOS.

use std::collections::BTreeSet;

use super::{CheckDiagnostic, Severity, code_of, is_test_path, production_source};

/// What the system can start an app for, by how the app says who answers.
const HANDLERS: &[&str] = &[
    "push::on_response(",
    "notifications::on_response(",
    "push::on_background_push(",
    "background_push::on_background_push(",
    "transfers::on_event(",
    "background_tasks::handle(",
    "background::handle(",
];

/// What the files of a project say about the start of the app.
///
/// It reads names and not types, so it knows who calls whom only by name. **Where that is not certain it says nothing**: a
/// warning at a right app costs more than one that is missing.
#[derive(Default)]
pub(super) struct Launches {
    /// The launch function that each `android_entry!` names, with the crate and the place of it.
    entries: Vec<(String, String, Option<String>)>,
    functions: Vec<Function>,
    /// Java and Kotlin that loads a library by itself, by the names it can have, or with the call as it was before it took a
    /// context.
    loads: Vec<(String, Option<Vec<String>>)>,
}

/// A function of the project, from its first line to the next one's.
#[derive(Default)]
struct Function {
    /// The folder of its crate.
    dir: String,
    file: String,
    name: String,
    /// Whether it builds a part of a screen.
    is_screen: bool,
    /// Without comments, its head included.
    code: String,
    handlers: Vec<(usize, &'static str)>,
}

impl Function {
    /// Without its head: that has its own name, which would lead back to all of it.
    fn body(&self) -> &str {
        self.code.split_once('{').map_or("", |(_, body)| body)
    }

    fn is_main(&self) -> bool {
        self.name == "main" && self.file == format!("{}src/main.rs", self.dir)
    }
}

/// The identifiers of `code`, each with its place, and whether it is called there as a function: no method, no macro and not
/// one of a type.
fn words(code: &str) -> impl Iterator<Item = (usize, &str, bool)> {
    let is_part = |c: char| c.is_alphanumeric() || c == '_';
    code.char_indices()
        .filter(move |(at, c)| is_part(*c) && !code[..*at].chars().next_back().is_some_and(is_part))
        .map(move |(at, _)| {
            let word = code[at..].split(|c| !is_part(c)).next().unwrap_or_default();
            let (before, after) = (&code[..at], &code[at + word.len()..]);
            let of_a_type = before.strip_suffix("::").is_some_and(|path| {
                path.rsplit(|c| !is_part(c)).next().is_some_and(|last| last.starts_with(char::is_uppercase))
            });
            let is_called = after.starts_with('(') && !before.ends_with('.') && !before.ends_with("fn ") && !of_a_type;
            (at, word, is_called)
        })
}

/// What the `use` statements of `source` bring in: each path, and the name it has here.
fn imports(source: &str) -> Vec<(String, String)> {
    let code: Vec<&str> = source.lines().map(code_of).collect();
    let code = code.join(" ");
    let mut found = Vec::new();
    for (at, word, _) in words(&code) {
        let starts = matches!(code[..at].trim_end().chars().next_back(), None | Some(';' | '}' | '{' | ')' | ']')) || code[..at].trim_end().ends_with("pub");
        if word == "use" && starts {
            expand("", code[at + 3..].split(';').next().unwrap_or_default(), &mut found);
        }
    }
    found
}

/// Writes out one `use` tree: `a::{b, c as d, e::{self, f}}`.
fn expand(prefix: &str, tree: &str, found: &mut Vec<(String, String)>) {
    let tree = tree.trim();
    if let Some((path, group)) = tree.split_once('{') {
        let group = group.rsplit_once('}').map_or(group, |(inner, _)| inner);
        let (mut depth, mut from) = (0, 0);
        for (at, c) in group.char_indices().chain([(group.len(), ',')]) {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                ',' if depth == 0 => {
                    expand(&format!("{prefix}{}", path.trim()), &group[from..at], found);
                    from = at + 1;
                }
                _ => {}
            }
        }
    } else if !tree.is_empty() {
        let (path, alias) = tree.split_once(" as ").map_or((tree, None), |(path, alias)| (path.trim(), Some(alias.trim())));
        let path = if path == "self" { prefix.trim_end_matches("::").to_owned() } else { format!("{prefix}{path}") };
        let alias = alias.unwrap_or_else(|| path.rsplit("::").next().unwrap_or_default()).to_owned();
        found.push((path, alias));
    }
}

/// The handler that `code` registers, also by a name that `imports` have given it.
fn handler_in(code: &str, imports: &[(String, String)]) -> Option<&'static str> {
    HANDLERS.iter().copied().find(|handler| {
        let path = handler.trim_end_matches('(');
        let (module, name) = path.rsplit_once("::").unwrap_or_default();
        let is = |full: &str, end: &str| full == end || full.ends_with(&format!("::{end}"));
        code.contains(*handler)
            || imports.iter().any(|(full, alias)| {
                let bare = if is(full, path) { alias } else if is(full, &format!("{module}::*")) { name } else { "" };
                let called = |name: &str| words(code).any(|(at, word, is_called)| is_called && word == name && !code[..at].ends_with("::"));
                !bare.is_empty() && called(bare) || is(full, module) && code.contains(&format!("{alias}::{name}("))
            })
    })
}

impl Launches {
    pub(super) fn read(&mut self, content: &str, rel: &str) {
        if is_test_path(rel) {
            return;
        }
        let source = production_source(content);
        let dir = rel.rsplit_once("src/").map_or("", |(dir, _)| dir);
        let imports = imports(source);
        let of_file = |name: &str| Function { dir: dir.to_owned(), file: rel.to_owned(), name: name.to_owned(), ..Function::default() };
        let (mut functions, mut head, mut entry) = (vec![of_file("")], None::<String>, None::<(usize, String)>);
        for (i, code) in source.lines().map(code_of).enumerate() {
            // An entry is nobody's code. It can go over several lines.
            if entry.is_some() || code.contains("android_entry!(") {
                let (line, text) = entry.get_or_insert((i + 1, String::new()));
                text.push_str(code);
                if !text.contains(';') {
                    continue;
                }
                let args = text.split_once("android_entry!(").map_or("", |(_, args)| args);
                let launch = args.split_once("launch").and_then(|(_, rest)| rest.trim_start().strip_prefix('='));
                let name = launch.map(|name| name.split([')', ',', ';']).next().unwrap_or_default().trim());
                let name = name.map(|name| name.rsplit("::").next().unwrap_or_default().to_owned());
                self.entries.push((dir.to_owned(), format!("{rel}:{line}"), name));
                entry = None;
                continue;
            }
            if code.starts_with("fn ") || code.contains(" fn ") && !code.contains('"') {
                let name = code.split_once("fn ").map_or("", |(_, rest)| rest).split(['(', '<']).next().unwrap_or_default();
                functions.push(of_file(name.trim()));
                head = Some(String::new());
            }
            let Some(function) = functions.last_mut() else { continue };
            if let Some(text) = &mut head {
                // It can go over several lines, too.
                text.push_str(code.split('{').next().unwrap_or_default());
                function.is_screen = text.contains("UiContext") || text.contains("Runtime");
                if code.contains('{') {
                    head = None;
                }
            }
            function.code.push_str(code);
            function.code.push('\n');
            if let Some(handler) = handler_in(code, &imports) {
                function.handlers.push((i + 1, handler));
            }
        }
        self.functions.append(&mut functions);
    }

    /// Reads a Java or Kotlin file: the one of a host app that shows a screen of this project, if it is here at all.
    pub(super) fn read_native(&mut self, content: &str, rel: &str) {
        let texts = |code: &str| code.split('"').skip(1).step_by(2).map(str::to_owned).collect::<Vec<_>>();
        for (i, line) in content.lines().enumerate() {
            let code = code_of(line);
            let place = || format!("{rel}:{}", i + 1);
            if let Some((_, args)) = code.split_once(".loadLibrary(") {
                let mut names = texts(code);
                if names.is_empty() {
                    // By a constant: the line that says what it is. Any other text of the file is another thing.
                    let constant = args.split(')').next().unwrap_or_default().rsplit([',', '.', ' ']).next().unwrap_or_default();
                    let says = |line: &&str| line.split_once('=').is_some_and(|(name, _)| words(name).any(|(_, word, _)| word == constant));
                    names = content.lines().map(code_of).filter(says).flat_map(texts).collect();
                }
                self.loads.push((place(), Some(names)));
            } else if code.contains("loadNativeLibrary(\"") {
                self.loads.push((place(), None));
            }
        }
    }

    /// Every name that `code` mentions, and what the functions of those names mention. Not through a function that builds screens:
    /// it is named at the start of an app, and runs later.
    fn mentioned(&self, code: &str) -> BTreeSet<String> {
        let mut names: BTreeSet<String> = BTreeSet::new();
        let mut open = vec![code];
        while let Some(code) = open.pop() {
            for (_, word, _) in words(code) {
                if names.insert(word.to_owned()) {
                    open.extend(self.functions.iter().filter(|it| it.name == word && !it.is_screen).map(|it| it.code.as_str()));
                }
            }
        }
        names
    }

    /// What runs in `function` before the app does: `run_app` does not come back. `true` with it when the app runs in there.
    fn before_the_app(&self, function: &Function, depth: usize) -> (String, bool) {
        let body = function.body();
        for (at, word, is_called) in words(body) {
            if !is_called {
                continue;
            }
            if word == "run_app" {
                return (body[..at].to_owned(), true);
            }
            let called = self.functions.iter().filter(|it| it.dir == function.dir && it.name == word && !it.is_screen);
            for other in called.filter(|_| depth < 8) {
                let (before, runs) = self.before_the_app(other, depth + 1);
                if runs {
                    return (format!("{}\n{before}", &body[..at]), true);
                }
            }
        }
        (body.to_owned(), false)
    }

    /// Whether `function` runs while a screen is built, and at no other time: it is one, or whoever calls it in its crate is, over as
    /// many others as it takes.
    fn is_late(&self, function: &Function, at_the_start: &BTreeSet<String>) -> bool {
        if function.is_screen {
            return true;
        }
        if at_the_start.contains(&function.name) {
            return false;
        }
        let of_crate = || self.functions.iter().filter(|it| it.dir == function.dir);
        let mut names = vec![function.name.as_str()];
        let (mut seen, mut is_built) = (BTreeSet::new(), false);
        while let Some(name) = names.pop() {
            // Two functions of one name: nobody can say here which of them is called.
            if !seen.insert(name) {
                continue;
            }
            if name.is_empty() || of_crate().filter(|it| it.name == name).count() != 1 {
                return false;
            }
            let mut callers = of_crate().filter(|it| words(&it.code).any(|(_, word, is_called)| is_called && word == name)).peekable();
            if callers.peek().is_none() {
                // Somebody else calls it, and nobody here knows when.
                return false;
            }
            for caller in callers {
                is_built |= caller.is_screen;
                if !caller.is_screen {
                    names.push(&caller.name);
                }
            }
        }
        is_built
    }

    /// `package` gives the name of the package in a folder of the project.
    pub(super) fn judge(self, package: impl Fn(&str) -> Option<String>, diagnostics: &mut Vec<CheckDiagnostic>) {
        let mut warn = |file: String, message: String| {
            diagnostics.push(CheckDiagnostic { severity: Severity::Warning, code: "SCION035".to_owned(), file, message });
        };
        // What each `main.rs` has run by the time the app runs, by its crate.
        let mains: Vec<(&str, BTreeSet<String>)> = self
            .functions
            .iter()
            .filter(|it| it.is_main())
            .map(|main| (main.dir.as_str(), self.mentioned(&self.before_the_app(main, 0).0)))
            .collect();
        let launches: Vec<&str> = self.entries.iter().filter_map(|(.., launch)| launch.as_deref()).collect();
        let mut at_the_start = self.mentioned(&launches.join(" "));
        at_the_start.extend(mains.iter().flat_map(|(_, names)| names.iter().cloned()));

        let mut early = Vec::new();
        for function in self.functions.iter().filter(|it| !it.handlers.is_empty()) {
            let is_late = self.is_late(function, &at_the_start);
            for (line, handler) in &function.handlers {
                let place = format!("{}:{line}", function.file);
                if is_late {
                    warn(place, format!(
                        "`{handler}..)` is called while a screen is built, and a phone starts the app for it with no screen: the \
                         answer, the push or the end of a transfer finds nobody. Call it in the function that `android_entry!(.., \
                         launch = on_launch)` names and `main.rs` calls first (docs/NOTIFICATIONS.md)"
                    ));
                } else {
                    early.push((function, place, *handler));
                }
            }
        }
        let own: Vec<String> = self.entries.iter().filter_map(|(dir, ..)| Some(package(dir)?.replace('-', "_"))).collect();
        for (file, name) in &self.loads {
            // Another library is none of this.
            if name.as_ref().is_none_or(|names| names.iter().any(|name| own.contains(name))) {
                warn(file.clone(), "the app's library is loaded without a word of where the app keeps its files, so what runs before the \
                            app is built finds none of them: write `ScionHost.loadNativeLibrary(context, \"name\")` (the guide \
                            \"Brownfield\", under Android)".to_owned());
            }
        }
        // A library of the project can be any app's, and another app's handlers are its own.
        let is_app = |dir: &str| mains.iter().any(|(of, _)| *of == dir) || self.entries.iter().any(|(of, ..)| of == dir);
        for (dir, file, launch) in &self.entries {
            if let Some(launch) = launch {
                if mains.iter().any(|(of, names)| of == dir && !names.contains(launch)) {
                    warn(format!("{dir}src/main.rs"), format!(
                        "Android runs `{launch}` before the app is built, and `main.rs`, which is where iOS starts, does not call \
                         it: there no button, push, task or transfer has a handler, and nothing says so. Make `{launch}();` \
                         the first line of `main`, before `run_app`"
                    ));
                }
            } else if let Some((_, _, handler)) = early.iter().find(|(it, ..)| it.dir == *dir || !is_app(&it.dir)) {
                warn(file.clone(), format!(
                    "the app calls `{handler}..)`, and `android_entry!` names no function that runs before the app is built: on \
                     Android it has no handler while the app is closed. Write `android_entry!(build_app, launch = on_launch)`"
                ));
            }
        }
        // An app for iOS alone has no `android_entry!`, and the same start.
        if self.entries.is_empty() {
            let deaf = early.iter().find(|(it, ..)| {
                !it.name.is_empty() && !it.is_main() && mains.iter().any(|(dir, names)| *dir == it.dir && !names.contains(&it.name))
            });
            if let Some((function, place, handler)) = deaf {
                warn(place.clone(), format!(
                    "`{handler}..)` is called in `{}`, and `main.rs` does not call that before `run_app`: no button, push, task or \
                     transfer has a handler, and nothing says so",
                    function.name
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(files: &[(&str, &str)]) -> Vec<String> {
        let (mut launches, mut out) = (Launches::default(), Vec::new());
        for (rel, content) in files {
            if rel.ends_with(".rs") { launches.read(content, rel) } else { launches.read_native(content, rel) }
        }
        launches.judge(|dir| Some(if dir.is_empty() { "my-app" } else { "other" }.to_owned()), &mut out);
        out.into_iter().map(|it| it.file).collect()
    }

    const LIB: &str = "pub fn on_launch() {\n    push::on_response(|_| {});\n}\nscion::android_entry!(build_app, launch = on_launch);\n";
    const MAIN: &str = "fn main() {\n    app::on_launch();\n    scion::run_app(app::build_app);\n}\n";

    #[test]
    fn a_handler_is_there_before_a_screen_on_both_phones() {
        assert_eq!(found(&[("src/lib.rs", LIB), ("src/main.rs", MAIN)]), Vec::<String>::new());
        // iOS starts in `main.rs`, and nobody calls it there. In a comment it is not called.
        let deaf = "fn main() {\n    // app::on_launch();\n    scion::run_app(app::build_app);\n}\n";
        assert_eq!(found(&[("src/lib.rs", LIB), ("src/main.rs", deaf)]), ["src/main.rs"]);
        assert_eq!(found(&[("apps/a/src/lib.rs", LIB), ("apps/a/src/main.rs", deaf), ("apps/b/src/main.rs", MAIN)]), ["apps/a/src/main.rs"]);
        // An app that is a library alone starts in the host app.
        assert_eq!(found(&[("src/lib.rs", LIB)]), Vec::<String>::new());
        // Android is not told of it.
        let untold = LIB.replace(", launch = on_launch", "");
        assert_eq!(found(&[("src/lib.rs", &untold), ("src/main.rs", MAIN)]), ["src/lib.rs:4"]);
        assert_eq!(found(&[("src/lib.rs", "scion::android_entry!(build_app);\n"), ("src/main.rs", deaf)]), Vec::<String>::new());
    }

    /// What a reader of this rule found: one right app that it warned about, and wrong ones that it did not see.
    #[test]
    fn how_it_is_written_makes_no_difference() {
        let none = Vec::<String>::new();
        let lines = LIB.replace("(build_app, launch = on_launch);", "(\n    build_app,\n    launch = on_launch,\n);");
        assert_eq!(found(&[("src/lib.rs", &lines), ("src/main.rs", MAIN)]), none);
        let after = "fn main() {\n    scion::run_app(app::build_app);\n    app::on_launch();\n}\n";
        assert_eq!(found(&[("src/lib.rs", LIB), ("src/main.rs", after)]), ["src/main.rs"], "`run_app` does not come back");
        let helper = "fn listen() {\n    push::on_response(|_| {});\n}\npub fn build_app(rt: &mut Runtime) {\n    listen();\n}\n";
        assert_eq!(found(&[("src/home.rs", helper)]), ["src/home.rs:2"]);
        let shared = format!("{helper}pub fn on_launch() {{\n    listen();\n}}\n");
        assert_eq!(found(&[("src/home.rs", &shared)]), none, "the start of the app calls it too");
        for import in ["use scion::sdk::push::on_response;", "use scion::sdk::push::{self, on_response};"] {
            let bare = format!("{import}\nfn home(cx: &mut UiContext<'_>) {{\n    on_response(|_| {{}});\n}}\n");
            assert_eq!(found(&[("src/home.rs", &bare)]), ["src/home.rs:3"], "{import}");
        }
        let other = "fn home(cx: &mut UiContext<'_>) {\n    survey.on_response(|_| {});\n    on_response(|_| {});\n}\n";
        assert_eq!(found(&[("src/home.rs", other)]), none, "another `on_response`");
        let ios = LIB.replace("scion::android_entry!(build_app, launch = on_launch);\n", "");
        assert_eq!(found(&[("src/lib.rs", &ios), ("src/main.rs", MAIN)]), none);
        let deaf = "fn main() {\n    scion::run_app(app::build_app);\n}\n";
        assert_eq!(found(&[("src/lib.rs", &ios), ("src/main.rs", deaf)]), ["src/lib.rs:2"]);
    }

    /// The cases of a second reader. The first six are right apps, and the rule warned about each.
    #[test]
    fn a_right_app_is_left_alone_and_a_wrong_one_is_found_through_its_helpers() {
        let none = Vec::<String>::new();
        let entry = "scion::android_entry!(build_app, launch = on_launch);\n";
        let helper = "pub fn on_launch() {\n    listen();\n}\nfn listen() {\n    push::on_response(|_| {});\n}\n";
        let alerts = ("src/alerts.rs", "pub fn listen() {\n    push::on_response(|_| {});\n}\n");
        let calls_it = "pub fn on_launch() {\n    alerts::listen();\n}\n";
        assert_eq!(found(&[("src/lib.rs", helper), ("src/main.rs", MAIN)]), none, "a helper, iOS alone");
        assert_eq!(found(&[("src/lib.rs", calls_it), alerts, ("src/main.rs", MAIN)]), none, "in another file");
        assert_eq!(found(&[("src/lib.rs", &format!("{helper}{entry}")), ("src/main.rs", MAIN)]), none);
        let home = "pub fn listen() {\n    push::on_response(|_| {});\n}\npub fn home(cx: &mut UiContext<'_>) {\n    listen();\n}\n";
        let both = format!("pub fn on_launch() {{\n    home::listen();\n}}\n{entry}");
        assert_eq!(found(&[("src/lib.rs", &both), ("src/home.rs", home), ("src/main.rs", MAIN)]), none, "the builder and the start");
        let line = "fn main() { app::on_launch(); scion::run_app(app::build_app); }\n";
        assert_eq!(found(&[("src/lib.rs", LIB), ("src/main.rs", line)]), none, "`main` on one line");
        let above = "fn open() {\n    scion::run_app(app::build_app);\n}\nfn main() {\n    app::on_launch();\n    open();\n}\n";
        assert_eq!(found(&[("src/lib.rs", LIB), ("src/main.rs", above)]), none, "`run_app` above `main`");
        let host = "const val SQL = \"sqlcipher\"\noverride fun onCreate() {\n    System.loadLibrary(SQL)\n    ScionHost.loadNativeLibrary(this, \"my_app\")\n}\n";
        assert_eq!(found(&[("src/lib.rs", LIB), ("src/main.rs", MAIN), ("host/App.kt", host)]), none, "another library");
        // What stands after `run_app` in the function that has it is as late as after it in `main`.
        let after = "fn open() {\n    scion::run_app(app::build_app);\n    app::on_launch();\n}\nfn main() {\n    open();\n}\n";
        assert_eq!(found(&[("src/lib.rs", LIB), ("src/main.rs", after)]), ["src/main.rs"]);
        // The same turned round.
        let late = "fn open() {\n    scion::run_app(app::build_app);\n}\nfn main() {\n    open();\n    app::on_launch();\n}\n";
        assert_eq!(found(&[("src/lib.rs", LIB), ("src/main.rs", late)]), ["src/main.rs"]);
        let inside = "fn open() {\n    app::on_launch();\n    scion::run_app(app::build_app);\n}\nfn main() {\n    open();\n}\n";
        assert_eq!(found(&[("src/lib.rs", LIB), ("src/main.rs", inside)]), none);

        for import in ["use scion::sdk::push::{\n    self, on_response,\n};", "use scion::sdk::push::on_response as answers;", "use scion::sdk::push as note;", "use scion::sdk::push::*;"] {
            for call in ["on_response", "answers", "note::on_response"].into_iter().filter(|call| import.contains(call.split("::").next().unwrap()) || import.contains('*') && *call == "on_response") {
                let screen = format!("{import}\nfn home(cx: &mut UiContext<'_>) {{\n    {call}(|_| {{}});\n}}\n");
                let hits = found(&[("src/home.rs", &screen)]);
                let is_it = !(import.contains(" as ") && call == "on_response");
                assert_eq!(hits.len(), usize::from(is_it), "{import} {call}: {hits:?}");
            }
        }
        let two = "fn a() {\n    push::on_response(|_| {});\n}\nfn b() {\n    a();\n}\npub fn home(cx: &mut UiContext<'_>) {\n    b();\n}\n";
        assert_eq!(found(&[("src/home.rs", two), ("src/main.rs", MAIN)]), ["src/home.rs:2"], "a helper of a helper");
        let screen = ("src/home.rs", "pub fn home(cx: &mut UiContext<'_>) {\n    alerts::listen();\n}\n");
        assert_eq!(found(&[screen, alerts]), ["src/alerts.rs:2"], "a helper in another file");
        // Two of one name: it is not known which one the screen calls, so nothing is said.
        let twin = ("src/other.rs", "pub fn listen() {}\n");
        assert_eq!(found(&[screen, alerts, twin]), none);
        // Two apps in one project. The handlers of one say nothing about the other.
        let plain = "scion::android_entry!(build_app);\n";
        assert_eq!(found(&[("apps/a/src/lib.rs", LIB), ("apps/a/src/main.rs", MAIN), ("apps/b/src/lib.rs", plain), ("apps/b/src/main.rs", "fn main() {\n    scion::run_app(b::build_app);\n}\n")]), none);
    }

    #[test]
    fn a_host_app_loads_the_library_with_the_call_that_says_where_its_files_are() {
        let entry = ("src/lib.rs", LIB);
        for wrong in [
            "System.loadLibrary(\"my_app\");",
            "ScionHost.loadNativeLibrary(\"my_app\")",
            "System.loadLibrary(LIB); const val LIB = \"my_app\"",
            "ReLinker.loadLibrary(context, \"my_app\")",
        ] {
            assert_eq!(found(&[entry, ("host/Main.kt", wrong)]), ["host/Main.kt:1"], "{wrong}");
        }
        assert_eq!(found(&[entry, ("host/Main.kt", "const val LIB = \"my_app\"\n\nSystem.loadLibrary(LIB)")]), ["host/Main.kt:3"]);
        for fine in ["ScionHost.loadNativeLibrary(this, \"my_app\")", "System.loadLibrary(\"sqlcipher\")", "// System.loadLibrary(\"my_app\")"] {
            assert_eq!(found(&[entry, ("host/Main.kt", fine)]), Vec::<String>::new(), "{fine}");
        }
    }

    #[test]
    fn a_handler_that_a_screen_registers_is_too_late() {
        for head in ["fn home(cx: &mut UiContext<'_>) {", "pub fn build_app(rt: &mut Runtime) {", "pub fn home(\n    cx: &mut UiContext<'_>,\n) -> Node {"] {
            let source = format!("{head}\n    transfers::on_event(|_| {{}});\n}}\n");
            assert_eq!(found(&[("src/home.rs", &source)]), [format!("src/home.rs:{}", head.lines().count() + 1)], "{head}");
        }
        // The next function is another one, and these are for an app that is open.
        let after = "fn home(cx: &mut UiContext<'_>) {\n    push::on_message(|_| {});\n}\n\nfn on_launch() {\n    push::on_response(|_| {});\n}\n";
        assert_eq!(found(&[("src/home.rs", after)]), Vec::<String>::new());
        assert_eq!(found(&[("tests/home.rs", "fn a(rt: &mut Runtime) {\n    transfers::on_event(|_| {});\n}\n")]), Vec::<String>::new());
    }
}
