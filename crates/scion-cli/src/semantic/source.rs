//! What can be known about custom Rust without compiling it: where its code is, which signals it
//! reads and changes, and whether it can stand inside generated code.

/// Custom Rust, with comments and the contents of texts blanked in `code`, byte for byte.
#[derive(Debug)]
pub(super) struct Source<'a> {
    rust: &'a str,
    code: String,
}

/// How a name stands in the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Use {
    Read,
    /// `set`, `set_if_changed` or `update`; it takes effect at its closing bracket.
    Write,
    /// Anything else: given to a function, bound to another name. What happens to it is not known.
    Handed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Seen {
    pub(super) how: Use,
    start: usize,
    end: usize,
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The number of `#` of a raw text whose quote comes next, `None` when it is not a raw one.
fn raw_hashes(before: &str) -> Option<usize> {
    let head = before.trim_end_matches('#');
    let hashes = before.len() - head.len();
    let head = head.strip_suffix('r')?;
    let head = head.strip_suffix(['b', 'c']).unwrap_or(head);
    (!head.ends_with(word)).then_some(hashes)
}

/// The length of the comment `rest` starts with; `None` when it never ends.
fn block_comment(rest: &str) -> Option<usize> {
    let (mut depth, mut at) = (0, 0);
    loop {
        if rest[at..].starts_with("/*") {
            depth += 1;
            at += 2;
        } else if rest[at..].starts_with("*/") {
            depth -= 1;
            at += 2;
        } else {
            at += rest[at..].chars().next()?.len_utf8();
        }
        if depth == 0 {
            return Some(at);
        }
    }
}

impl<'a> Source<'a> {
    /// Finds the code in `rust`, or says what it needs to be placed.
    pub(super) fn new(rust: &'a str) -> Result<Self, &'static str> {
        const BRACKETS: &str = "Rust in which every bracket is opened and closed";
        let rust = rust.trim();
        let mut code = String::with_capacity(rust.len());
        let mut open = Vec::new();
        let mut at = 0;
        // Blanks up to `end`, keeping the lines.
        let blank = |code: &mut String, from: usize, end: usize| code.extend(rust[from..end].bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }));
        while let Some(c) = rust[at..].chars().next() {
            let rest = &rust[at..];
            let mut end = at + c.len_utf8();
            if rest.starts_with("//") {
                end = rest.find('\n').map_or(rust.len(), |n| at + n);
                blank(&mut code, at, end);
            } else if rest.starts_with("/*") {
                end = at + block_comment(rest).ok_or("Rust in which every comment is closed")?;
                blank(&mut code, at, end);
            } else if c == '"' {
                let close = if let Some(hashes) = raw_hashes(&code) {
                    rest[1..].find(&format!("\"{}", "#".repeat(hashes))).map(|n| n + 1)
                } else {
                    let mut escaped = false;
                    rest.char_indices().skip(1).find_map(|(i, c)| {
                        let closes = c == '"' && !escaped;
                        escaped = c == '\\' && !escaped;
                        closes.then_some(i)
                    })
                };
                let close = at + close.ok_or("Rust in which every text is closed")?;
                // The lines of the source are indented anew, which would change such a text.
                if rust[at..close].contains('\n') {
                    return Err("texts on one line, with `\\n` for a new line");
                }
                end = close + 1;
                code.push('"');
                blank(&mut code, at + 1, close);
                code.push('"');
            } else if let Some(close) = char_end(rest).filter(|_| c == '\'') {
                end = at + close + 1;
                code.push('\'');
                blank(&mut code, at + 1, end - 1);
                code.push('\'');
            } else {
                match c {
                    '(' => open.push(')'),
                    '[' => open.push(']'),
                    '{' => open.push('}'),
                    ')' | ']' | '}' if open.pop() != Some(c) => return Err(BRACKETS),
                    _ => {}
                }
                if c == '\n' || c.is_ascii() && !c.is_whitespace() || c.is_alphanumeric() {
                    code.push(c);
                } else {
                    blank(&mut code, at, end);
                }
            }
            at = end;
        }
        if open.is_empty() { Ok(Self { rust, code }) } else { Err(BRACKETS) }
    }

    pub(super) fn has(&self, name: &str) -> bool {
        self.words(name).next().is_some()
    }

    /// Where `name` stands as a word of its own, and not as a field or method of something.
    fn words<'s>(&'s self, name: &'s str) -> impl Iterator<Item = usize> + 's {
        self.code.match_indices(name).map(|(at, _)| at).filter(move |at| {
            let before = self.code[..*at].trim_end();
            let member = before.ends_with('.') && !before.ends_with("..");
            !member && !self.code[..*at].ends_with(word) && !self.code[at + name.len()..].starts_with(word)
        })
    }

    /// Where the brackets around `at` close.
    fn scope_end(&self, at: usize) -> usize {
        let mut depth = 0_i32;
        let close = self.code[at..].char_indices().find(|(_, c)| {
            depth += i32::from(matches!(c, '(' | '[' | '{')) - i32::from(matches!(c, ')' | ']' | '}'));
            depth < 0
        });
        close.map_or(self.code.len(), |(i, _)| at + i)
    }

    /// The first `c` after `at` outside inner brackets.
    fn next(&self, at: usize, c: char) -> Option<usize> {
        let mut depth = 0_i32;
        let found = self.code[at..].char_indices().find(|(_, d)| {
            let here = depth == 0 && *d == c;
            depth += i32::from(matches!(d, '(' | '[' | '{')) - i32::from(matches!(d, ')' | ']' | '}'));
            here
        });
        found.map(|(i, _)| at + i)
    }

    /// Where the word at `start` gives its name to something else, as `let` and closure arguments do.
    fn binds(&self, start: usize, end: usize) -> Option<(usize, usize)> {
        let before = self.code[..start].trim_end();
        let before = before.strip_suffix("mut").unwrap_or(before).trim_end().trim_end_matches('&').trim_end();
        if before.ends_with('|') || self.code[end..].trim_start().starts_with('|') {
            return Some((start, self.scope_end(end)));
        }
        let from = before.rfind(['=', ';', '{']).map_or(0, |n| n + 1);
        let pattern = &before[from..];
        let at = pattern.match_indices("let").map(|(at, _)| at).find(|at| !pattern[..*at].ends_with(word) && !pattern[at + 3..].starts_with(word))?;
        let tested = ["if", "while"].iter().any(|w| pattern[..at].trim_end().ends_with(w));
        // In force after its own value, up to the end of the block.
        let level = self.code[from + at..].find('=').map_or(end, |n| from + at + n);
        let body = self.next(level, if tested { '{' } else { ';' })?;
        Some((body, if tested { self.scope_end(body + 1) } else { self.scope_end(level) }))
    }

    /// Every use of signal `name`.
    pub(super) fn uses(&self, name: &str) -> Vec<Seen> {
        let words: Vec<usize> = self.words(name).collect();
        let bound: Vec<(usize, Option<(usize, usize)>)> = words.iter().map(|at| (*at, self.binds(*at, at + name.len()))).collect();
        words
            .into_iter()
            .map(|start| self.seen(start, start + name.len()))
            .filter(|s| s.how != Use::Handed || !bound.iter().any(|(at, b)| b.is_some_and(|(from, to)| *at == s.start || (from..to).contains(&s.start))))
            .collect()
    }

    fn seen(&self, start: usize, end: usize) -> Seen {
        let handed = Seen { how: Use::Handed, start, end };
        let Some(call) = self.code[end..].trim_start().strip_prefix('.').map(str::trim_start) else { return handed };
        let method = &call[..call.find(|c| !word(c)).unwrap_or(call.len())];
        let how = match method {
            "get" | "get_untracked" | "with" | "with_untracked" | "id" => Use::Read,
            "set" | "set_if_changed" | "update" => Use::Write,
            _ => return handed,
        };
        let args = &call[method.len()..];
        match args.find('(') {
            Some(open) => Seen { how, start, end: self.scope_end(self.code.len() - args.len() + open + 1) + 1 },
            None => handed,
        }
    }

    /// Whether what stands at `at` can run at another time than its place says: in a closure other
    /// than the one a signal calls at once.
    fn delayed(&self, at: usize) -> bool {
        let mut depth = 0_i32;
        let mut closure = false;
        for (i, c) in self.code[..at].char_indices().rev() {
            match c {
                ')' | ']' | '}' => depth += 1,
                '(' | '[' | '{' if depth > 0 => depth -= 1,
                '(' if closure => {
                    let method = self.code[..i].trim_end();
                    if !["update", "with", "with_untracked"].iter().any(|m| method.strip_suffix(m).is_some_and(|b| b.trim_end().ends_with('.'))) {
                        return true;
                    }
                    closure = false;
                }
                '[' | '{' | ';' if depth == 0 && closure => return true,
                '|' if depth == 0 => closure = true,
                _ => {}
            }
        }
        closure
    }

    /// Whether `read` can come after `write` has taken effect. Unsure means yes.
    pub(super) fn after(&self, read: Seen, write: Seen) -> bool {
        read.how == Use::Handed
            || write.end <= read.start
            || ["for", "while", "loop", "fn"].iter().any(|w| self.has(w))
            || self.delayed(read.start)
            || self.delayed(write.start)
    }

    /// The code with nothing around its dots, so that `count\n  .set(1)` reads as `count.set(1)`.
    pub(super) fn joined(&self) -> String {
        let parts: Vec<&str> = self.code.split('.').map(str::trim).collect();
        parts.join(".")
    }

    /// Whether the last statement gives no value: it ends in `;` or is a `let`.
    pub(super) fn ends_without_value(&self) -> bool {
        let mut from = 0;
        while let Some(at) = self.next(from, ';') {
            from = at + 1;
        }
        let last = self.code[from..].trim_start();
        last.is_empty() || last.strip_prefix("let").is_some_and(|rest| !rest.starts_with(word))
    }

    /// Whether it is several statements.
    pub(super) fn statements(&self) -> bool {
        self.next(0, ';').is_some_and(|at| !self.code[at..].trim_matches(|c: char| c == ';' || c.is_whitespace()).is_empty())
    }

    /// Whether it is one `name.set(..)` or `name.update(..)`, which has no value.
    pub(super) fn plain_write(&self) -> bool {
        let end = self.code.find(|c| !word(c)).unwrap_or(self.code.len());
        let seen = self.seen(0, end);
        let rest = self.code.get(seen.end..).unwrap_or_default();
        seen.how == Use::Write && !self.joined()[end..].starts_with(".set_if_changed") && rest.trim_matches(|c: char| c == ';' || c.is_whitespace()).is_empty()
    }

    /// The source without a `;` at its end. A comment there goes to the top, where it cannot swallow
    /// what is written after the source.
    pub(super) fn placed(&self) -> String {
        let end = self.code.trim_end_matches(|c: char| c == ';' || c.is_whitespace()).len();
        let rest: String = self.rust[end..].char_indices().filter(|(i, _)| self.code.as_bytes()[end + i] != b';').map(|(_, c)| c).collect();
        let (source, rest) = (&self.rust[..end], rest.trim());
        if rest.is_empty() {
            source.to_string()
        } else if rest.contains("//") {
            format!("{rest}\n{source}")
        } else {
            format!("{source} {rest}")
        }
    }
}

/// Where the character literal `rest` starts with ends; a lifetime or a label is none.
fn char_end(rest: &str) -> Option<usize> {
    let mut chars = rest.char_indices().skip(1);
    match chars.next()?.1 {
        '\\' => chars.skip(1).find(|(_, c)| *c == '\'').map(|(i, _)| i),
        _ => chars.next().filter(|(_, c)| *c == '\'').map(|(i, _)| i),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(rust: &str) -> Source<'_> {
        Source::new(rust).unwrap_or_else(|e| panic!("{rust}: {e}"))
    }

    fn uses(rust: &str) -> Vec<Use> {
        source(rust).uses("n").into_iter().map(|u| u.how).collect()
    }

    #[test]
    fn texts_and_comments_are_not_code() {
        for rust in ["\"n.set(1)\"", "r#\"n \" n\"#", "br\"n\\\"", "/* n /* n */ n */ 1", "'n'", "'\\''", "1 // n", "\"\\\" n\"", "\"é n\""] {
            let s = source(rust);
            assert_eq!((s.code.len(), s.has("n")), (rust.len(), false), "{rust} {s:?}");
        }
        assert!(source("f::<'a>(n)").has("n"));
    }

    #[test]
    fn what_cannot_stand_in_generated_code_is_found() {
        for rust in ["(1", "1)", "f(1]", "\"a", "/* a", "\"a\nb\"", "1 }; {"] {
            assert!(Source::new(rust).is_err(), "{rust}");
        }
        for rust in ["\")\"", "')'", "1 /* ( */", "1 // (", "\"a\\nb\""] {
            assert!(Source::new(rust).is_ok(), "{rust}");
        }
    }

    #[test]
    fn a_use_is_a_read_a_write_or_not_known() {
        assert_eq!(uses("n.get() + n . with(|v| *v)"), [Use::Read, Use::Read]);
        assert_eq!(uses("n\n    .set(1); n.set_if_changed(2); n.update(|v| *v += 1)"), [Use::Write; 3]);
        assert_eq!(uses("let m = n; f(n); 0..n"), [Use::Handed; 3]);
        assert_eq!(uses("x.n() + an.get() + nn"), []);
        assert_eq!(source("n.set(f(1)) + 2").uses("n")[0].end, "n.set(f(1))".len());
    }

    #[test]
    fn a_name_given_to_something_else_is_not_the_signal() {
        for (rust, want) in [
            ("let n = n.get(); m.set(n + 1)", vec![Use::Read]),
            ("let mut n = 1; f(n)", vec![]),
            ("m.with(|n| n.len())", vec![]),
            ("m.with(|n| n.len()); f(n)", vec![Use::Handed]),
            ("if let Some(n) = n.get() { f(n) }", vec![Use::Read]),
            ("{ let n = 1; f(n) }; f(n)", vec![Use::Handed]),
            ("let a = f(n); let n = 2;", vec![Use::Handed]),
        ] {
            assert_eq!(uses(rust), want, "{rust}");
        }
    }

    #[test]
    fn a_read_is_current_until_the_write_before_it() {
        let stale = |rust: &str| {
            let s = source(rust);
            let writes: Vec<Seen> = s.uses("n").into_iter().filter(|u| u.how != Use::Read).collect();
            s.uses("d").into_iter().any(|r| writes.iter().any(|w| s.after(r, *w)))
        };
        for rust in ["n.set(1); m.set(d.get())", "(0..2).for_each(|_| { m.set(d.get()); n.set(1) })", "for _ in 0..2 { f(d.get()); n.set(1) }", "let f = || d.get(); n.set(1); m.set(f())", "let e = d; n.set(1); m.set(e.get())", "f(n); m.set(d.get())"] {
            assert!(stale(rust), "{rust}");
        }
        for rust in ["m.set(d.get()); n.set(1)", "n.set(d.get())", "m.update(|v| *v = d.get()); n.set(1)", "let d = d.get(); n.set(1); m.set(d)", "n.set(d.get() + 1);"] {
            assert!(!stale(rust), "{rust}");
        }
    }

    #[test]
    fn the_source_keeps_its_text_where_it_is_placed() {
        for (rust, want) in [
            ("a.get() + 1", "a.get() + 1"),
            ("a.set(1);", "a.set(1)"),
            ("a.set(1); b.set(2);", "a.set(1); b.set(2)"),
            ("a + 1 // more", "// more\na + 1"),
            ("a.set(1); // more; still", "// more; still\na.set(1)"),
            ("a.set(1) /* é */;", "a.set(1) /* é */"),
            ("a.set(1); // one\nb.set(2)\n// two\n// three", "// two\n// three\na.set(1); // one\nb.set(2)"),
            ("a.set(\"x; // y\")", "a.set(\"x; // y\")"),
        ] {
            assert_eq!(source(rust).placed(), want, "{rust}");
        }
    }

    #[test]
    fn a_value_is_what_the_last_statement_gives() {
        for rust in ["a.get();", "let a = 1", "let a = 1; let b = a", "a; // b"] {
            assert!(source(rust).ends_without_value(), "{rust}");
        }
        for rust in ["a.get()", "let a = 1; a", "letter", "{ let a = 1; a }", "if a { 1 } else { 2 } // b;"] {
            assert!(!source(rust).ends_without_value(), "{rust}");
        }
    }

    #[test]
    fn statements_and_plain_writes_are_told_apart() {
        for (rust, statements, plain) in [("a.set(1);", false, true), ("a.set(1); b.set(2)", true, false), ("a.set_if_changed(1)", false, false), ("a.update(|n| { *n = 1; })", false, true), ("if x { a.set(1); }", false, false), ("a.get()", false, false)] {
            assert_eq!((source(rust).statements(), source(rust).plain_write()), (statements, plain), "{rust}");
        }
    }
}
