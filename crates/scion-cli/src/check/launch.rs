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
    /// Handlers in a function that builds screens.
    late: Vec<(String, &'static str)>,
    /// The first handler anywhere else.
    early: Option<(String, &'static str)>,
    /// Java and Kotlin that loads a library by itself, by its name, or with the call as it was before it took a context.
    loads: Vec<(String, Option<String>)>,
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
        // The head of the function that a line is in, which can go over several lines.
        let (mut head, mut is_open) = (String::new(), false);
        for (i, line) in source.lines().enumerate() {
            let code = code_of(line);
            if code.starts_with("fn ") || code.contains(" fn ") && !code.contains('"') {
                (head, is_open) = (String::new(), true);
            }
            if is_open {
                head.push_str(code);
                is_open = !code.contains('{');
            }
            let place = || format!("{rel}:{}", i + 1);
            if let Some((_, args)) = code.split_once("android_entry!(") {
                let launch = args.split_once("launch").and_then(|(_, rest)| rest.trim_start().strip_prefix('='));
                let name = launch.map(|name| name.trim().trim_end_matches(['(', ')', ';', ' ']).rsplit("::").next().unwrap_or_default().to_owned());
                let dir = rel.rsplit_once("src/").map_or("", |(dir, _)| dir);
                self.entries.push((dir.to_owned(), place(), name));
            }
            let Some(handler) = HANDLERS.iter().copied().find(|handler| code.contains(*handler)) else { continue };
            if head.contains("UiContext") || head.contains("Runtime") {
                self.late.push((place(), handler));
            } else if self.early.is_none() {
                self.early = Some((place(), handler));
            }
        }
    }

    /// Reads a Java or Kotlin file: the one of a host app that shows a screen of this project, if it is here at all.
    pub(super) fn read_native(&mut self, content: &str, rel: &str) {
        for (i, line) in content.lines().enumerate() {
            let code = code_of(line);
            let place = || format!("{rel}:{}", i + 1);
            if let Some((_, name)) = code.split_once("System.loadLibrary(\"") {
                self.loads.push((place(), Some(name.split('"').next().unwrap_or_default().to_owned())));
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
            if name.is_none_or(|name| own.contains(&name)) {
                warn(file, "the app's library is loaded without a word of where the app keeps its files, so what runs before the \
                            app is built finds none of them: write `ScionHost.loadNativeLibrary(context, \"name\")` (the guide \
                            \"Brownfield\", under Android)".to_owned());
            }
        }
        for (dir, file, launch) in &self.entries {
            match (launch, &self.early) {
                (Some(launch), _) => {
                    let main = self.mains.iter().find(|(of, _)| of == dir);
                    let calls = |main: &str| main.lines().any(|line| code_of(line).contains(&format!("{launch}(")));
                    if main.is_some_and(|(_, main)| !calls(main)) {
                        warn(format!("{dir}src/main.rs"), format!(
                            "Android runs `{launch}` before the app is built, and `main.rs`, which is where iOS starts, does not call \
                             it: there no button, push, task or transfer has a handler, and nothing says so. Make `{launch}();` \
                             the first line of `main`"
                        ));
                    }
                }
                (None, Some((_, handler))) => warn(file.clone(), format!(
                    "the app calls `{handler}..)`, and `android_entry!` names no function that runs before the app is built: on \
                     Android it has no handler while the app is closed. Write `android_entry!(build_app, launch = on_launch)`"
                )),
                (None, None) => {}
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

    #[test]
    fn a_host_app_loads_the_library_with_the_call_that_says_where_its_files_are() {
        let entry = ("src/lib.rs", LIB);
        for wrong in ["System.loadLibrary(\"my_app\");", "ScionHost.loadNativeLibrary(\"my_app\")"] {
            assert_eq!(found(&[entry, ("host/Main.kt", wrong)]), ["host/Main.kt:1"], "{wrong}");
        }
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
