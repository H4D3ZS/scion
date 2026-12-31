//! SCION034: an app that lets somebody in has a way out that leaves nothing behind.

use super::{CheckDiagnostic, Severity, code_of, is_test_path, production_source};

/// What the files of a project say about people who use it.
#[derive(Default)]
pub(super) struct Accounts {
    /// The first place where somebody is let in: the file with its line, and what is there.
    lets_in: Option<(String, &'static str)>,
    signs_out: bool,
}

/// What a sign-in is called where a route or a function is named.
const ROUTES: &[&str] = &["SignIn,", "LogIn,", "Login,"];
const FUNCTIONS: &[&str] = &["fn sign_in", "fn log_in", "fn login"];

impl Accounts {
    pub(super) fn read(&mut self, content: &str, rel: &str) {
        if is_test_path(rel) {
            return;
        }
        // A server has such functions, too, and nobody uses its screens.
        let is_app = ["scion::", "scion_ui::", "scion_core::"].iter().any(|import| content.contains(import));
        for (i, line) in production_source(content).lines().enumerate() {
            let code = code_of(line);
            self.signs_out |= code.contains("signed_out()") && !code.contains(".signed_out()");
            let what = if code.contains(".gate(") {
                "this gate"
            } else if is_app
                && (ROUTES.iter().any(|route| code.contains(route))
                    // A method is a library's: whoever calls it has the gate or the route.
                    || (FUNCTIONS.iter().any(|login| code.contains(login)) && !code.contains("self")))
            {
                "this sign-in"
            } else {
                continue;
            };
            // A gate says it for certain.
            if self.lets_in.as_ref().is_none_or(|(_, before)| *before != "this gate" && what == "this gate") {
                self.lets_in = Some((format!("{rel}:{}", i + 1), what));
            }
        }
    }

    pub(super) fn judge(self, diagnostics: &mut Vec<CheckDiagnostic>) {
        let Some((file, what)) = self.lets_in.filter(|_| !self.signs_out) else { return };
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Warning,
            code: "SCION034".to_owned(),
            file,
            message: format!(
                "{what} lets somebody in, and nothing in the app calls `signed_out()`: what they left (screens, reminders, a \
                 widget, transfers) is there for the next one. In the one place where the app signs somebody out, after it \
                 has deleted what it keeps itself, write `for left in signed_out().left {{ /* say that left.what is still \
                 there: left.why */ }}` (docs/STATE.md)"
            ),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(files: &[(&str, &str)]) -> Vec<String> {
        let (mut accounts, mut out) = (Accounts::default(), Vec::new());
        for (rel, content) in files {
            accounts.read(content, rel);
        }
        accounts.judge(&mut out);
        out.into_iter().map(|it| format!("{} {}", it.file, it.message.split(',').next().unwrap())).collect()
    }

    #[test]
    fn whoever_lets_somebody_in_is_asked_for_the_way_out() {
        let gate = "fn build() {\n    router.gate(signed_in, Screen::Welcome);\n}\n";
        assert_eq!(found(&[("src/lib.rs", gate)]), ["src/lib.rs:2 this gate lets somebody in"]);
        // The gate is what is named, wherever a screen for it is.
        let route = "use scion::prelude::*;\nenum Screen {\n    SignIn,\n}\n";
        assert_eq!(found(&[("crates/a/src/lib.rs", route)]), ["crates/a/src/lib.rs:3 this sign-in lets somebody in"]);
        assert_eq!(found(&[("crates/a/src/lib.rs", route), ("src/lib.rs", gate)]), ["src/lib.rs:2 this gate lets somebody in"]);
        // In another crate of the same app it counts, too.
        let out = "fn leave() {\n    for left in signed_out().left { say(left); }\n}\n";
        assert_eq!(found(&[("src/lib.rs", gate), ("crates/account/src/lib.rs", out)]), Vec::<String>::new());
        // These are none: what a route's fixture is called, a comment, and a test.
        for not in ["RouteFixture::new(Self::Welcome).signed_out(),", "// signed_out()", "#[cfg(test)]\nmod tests { fn a() { signed_out(); } }"] {
            assert_eq!(found(&[("src/lib.rs", gate), ("src/b.rs", not)]).len(), 1, "{not}");
        }
        assert!(found(&[("src/lib.rs", gate), ("tests/a.rs", "signed_out();")]).len() == 1);
        // A server's own.
        assert_eq!(found(&[("src/lib.rs", "impl Account {\n    pub fn sign_in(&self) {}\n}\n")]), Vec::<String>::new());
        assert_eq!(found(&[("src/lib.rs", "use scion::prelude::*;\nfn sign_in(cx: &mut UiContext<'_>) {}\n")]).len(), 1);
        let method = "use scion_core::Signal;\nimpl Store {\n    pub fn sign_in(&self, account: Account) {}\n}\n";
        assert_eq!(found(&[("src/lib.rs", method)]), Vec::<String>::new());
        // An app without anybody.
        assert_eq!(found(&[("src/lib.rs", "fn build() { propagate(gate); }"), ("tests/b.rs", gate)]), Vec::<String>::new());
    }
}
