//! SCION035: what a phone starts the app for with no screen finds its handler. A handler belongs in the function that runs
//! before the app is built, and that function has to run on both phones: `launch = ..` of `android_entry!` says it for
//! Android, and `main.rs` calls it for iOS.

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
#[derive(Default)]
pub(super) struct Launches {
    /// The launch function that each `android_entry!` names, with the crate and the place of it.
    entries: Vec<(String, String, Option<String>)>,
    /// Each `main.rs`, by its crate.
    mains: Vec<(String, String)>,
    /// Handlers in a function that builds screens, or that one calls.
    late: Vec<(String, &'static str)>,
    /// The first handler anywhere else, with the crate and the function it is in.
    early: Option<Early>,
    /// Java and Kotlin that loads a library by itself, by the names it can have, or with the call as it was before it took a
    /// context.
    loads: Vec<(String, Option<Vec<String>>)>,
}

struct Early {
    dir: String,
    place: String,
    handler: &'static str,
    function: String,
}

/// A function of a file, as far as this rule has to know it.
#[derive(Default)]
struct Function {
    name: String,
    head: String,
    body: String,
    handlers: Vec<(usize, &'static str)>,
}

impl Function {
    fn is_screen(&self) -> bool {
        self.head.contains("UiContext") || self.head.contains("Runtime")
    }
}

/// Whether `code` calls the function `name`, and not one whose name ends like it, or a method.
fn calls(code: &str, name: &str) -> bool {
    !name.is_empty()
        && code.match_indices(name).any(|(at, _)| {
            let before = code[..at].chars().next_back();
            code[at + name.len()..].starts_with('(')
                && !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
                && !code[..at].ends_with("fn ")
        })
}

/// The handler that `code` registers, also by its bare name where `imports` has brought it in.
fn handler_in(code: &str, imports: &str) -> Option<&'static str> {
    HANDLERS.iter().copied().find(|handler| {
        let path = handler.trim_end_matches('(');
        let (module, name) = path.rsplit_once("::").unwrap_or_default();
        let is_imported = imports.lines().any(|line| {
            line.contains(path) || line.split_once(&format!("{module}::{{")).is_some_and(|(_, names)| names.contains(name))
        });
        code.contains(*handler) || is_imported && !code.starts_with("use ") && !code.starts_with("pub use ") && calls(code, name)
    })
}

impl Launches {
    pub(super) fn read(&mut self, content: &str, rel: &str) {
        if is_test_path(rel) {
            return;
        }
        let source = production_source(content);
        if let Some(dir) = rel.strip_suffix("src/main.rs") {
            self.mains.push((dir.to_owned(), source.to_owned()));
        }
        let dir = rel.rsplit_once("src/").map_or("", |(dir, _)| dir);
        let lines: Vec<&str> = source.lines().map(code_of).collect();
        let imports: Vec<&str> = lines.iter().copied().filter(|code| code.starts_with("use ") || code.starts_with("pub use ")).collect();
        let imports = imports.join("\n");
        // The head of a function can go over several lines.
        let (mut functions, mut is_open) = (vec![Function::default()], false);
        for (i, code) in lines.iter().copied().enumerate() {
            if code.starts_with("fn ") || code.contains(" fn ") && !code.contains('"') {
                let name = code.split_once("fn ").map_or("", |(_, rest)| rest).split(['(', '<']).next().unwrap_or_default();
                functions.push(Function { name: name.trim().to_owned(), ..Function::default() });
                is_open = true;
            }
            let Some(function) = functions.last_mut() else { continue };
            if is_open {
                function.head.push_str(code);
                is_open = !code.contains('{');
            }
            function.body.push_str(code);
            function.body.push('\n');
            if code.contains("android_entry!(") {
                // Up to its end, which can be some lines below.
                let call = lines[i..].join(" ");
                let args = call.split_once("android_entry!(").map_or("", |(_, rest)| rest).split(';').next().unwrap_or_default();
                let launch = args.split_once("launch").and_then(|(_, rest)| rest.trim_start().strip_prefix('='));
                let name = launch.map(|name| name.trim().trim_end_matches(['(', ')', ',', ' ']).rsplit("::").next().unwrap_or_default().to_owned());
                self.entries.push((dir.to_owned(), format!("{rel}:{}", i + 1), name));
            }
            if let Some(handler) = handler_in(code, &imports) {
                function.handlers.push((i + 1, handler));
            }
        }
        for function in &functions {
            // A helper of the builder's is no better than the builder. One that the start of the app calls too is none.
            let callers = || functions.iter().filter(|other| !std::ptr::eq(*other, function) && calls(&other.body, &function.name));
            let is_late = function.is_screen() || callers().next().is_some() && callers().all(Function::is_screen);
            for (line, handler) in &function.handlers {
                let place = format!("{rel}:{line}");
                if is_late {
                    self.late.push((place, handler));
                } else if self.early.is_none() {
                    self.early = Some(Early { dir: dir.to_owned(), place, handler, function: function.name.clone() });
                }
            }
        }
    }

    /// Reads a Java or Kotlin file: the one of a host app that shows a screen of this project, if it is here at all.
    pub(super) fn read_native(&mut self, content: &str, rel: &str) {
        for (i, line) in content.lines().enumerate() {
            let code = code_of(line);
            let place = || format!("{rel}:{}", i + 1);
            let texts = |code: &str| code.split('"').skip(1).step_by(2).map(str::to_owned).collect::<Vec<_>>();
            if code.contains(".loadLibrary(") {
                // By a constant, it is one of the texts of the file.
                let here = texts(code);
                self.loads.push((place(), Some(if here.is_empty() { content.lines().flat_map(|line| texts(code_of(line))).collect() } else { here })));
            } else if code.contains("loadNativeLibrary(\"") {
                self.loads.push((place(), None));
            }
        }
    }

    /// `package` gives the name of the package in a folder of the project.
    pub(super) fn judge(self, package: impl Fn(&str) -> Option<String>, diagnostics: &mut Vec<CheckDiagnostic>) {
        let mut warn = |file: String, message: String| {
            diagnostics.push(CheckDiagnostic { severity: Severity::Warning, code: "SCION035".to_owned(), file, message });
        };
        for (file, handler) in self.late {
            warn(file, format!(
                "`{handler}..)` is called while a screen is built, and a phone starts the app for it with no screen: the answer, \
                 the push or the end of a transfer finds nobody. Call it in the function that `android_entry!(.., launch = \
                 on_launch)` names and `main.rs` calls first (docs/NOTIFICATIONS.md)"
            ));
        }
        let own: Vec<String> = self.entries.iter().filter_map(|(dir, ..)| Some(package(dir)?.replace('-', "_"))).collect();
        for (file, name) in self.loads {
            // Another library is none of this.
            if name.is_none_or(|names| names.iter().any(|name| own.contains(name))) {
                warn(file, "the app's library is loaded without a word of where the app keeps its files, so what runs before the \
                            app is built finds none of them: write `ScionHost.loadNativeLibrary(context, \"name\")` (the guide \
                            \"Brownfield\", under Android)".to_owned());
            }
        }
        for (dir, file, launch) in &self.entries {
            match (launch, &self.early) {
                (Some(launch), _) => {
                    let main = self.mains.iter().find(|(of, _)| of == dir);
                    if main.is_some_and(|(_, main)| !begins_with(main, launch)) {
                        warn(format!("{dir}src/main.rs"), format!(
                            "Android runs `{launch}` before the app is built, and `main.rs`, which is where iOS starts, does not call \
                             it: there no button, push, task or transfer has a handler, and nothing says so. Make `{launch}();` \
                             the first line of `main`, before `run_app`"
                        ));
                    }
                }
                (None, Some(Early { handler, .. })) => warn(file.clone(), format!(
                    "the app calls `{handler}..)`, and `android_entry!` names no function that runs before the app is built: on \
                     Android it has no handler while the app is closed. Write `android_entry!(build_app, launch = on_launch)`"
                )),
                (None, None) => {}
            }
        }
        // An app for iOS alone has no `android_entry!`, and the same start.
        if let (true, Some(early)) = (self.entries.is_empty(), &self.early) {
            let main = self.mains.iter().find(|(of, main)| *of == early.dir && main.contains("run_app("));
            if main.is_some_and(|(_, main)| early.function != "main" && !begins_with(main, &early.function)) {
                warn(early.place.clone(), format!(
                    "`{}..)` is called in `{}`, and `main.rs` does not call that before `run_app`: no button, push, task or transfer \
                     has a handler, and nothing says so",
                    early.handler, early.function
                ));
            }
        }
    }
}

/// Whether `main` calls `launch`, and before the app runs: `run_app` does not come back.
fn begins_with(main: &str, launch: &str) -> bool {
    let lines = || main.lines().map(code_of);
    let call = lines().position(|code| calls(code, launch));
    call.is_some_and(|call| lines().position(|code| code.contains("run_app(")).is_none_or(|run| call < run))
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
