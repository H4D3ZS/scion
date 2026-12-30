//! The secrets of a file that a look at one line does not show: a private key, a value that stands below its name or
//! goes on over several lines, and one in an XML element of its own.

use std::ops::Range;

use crate::diagnose::names_a_secret;

use super::{is_program, names_before_signs};

type Ranges = Vec<Range<usize>>;

/// Where `text`, which is the file `path`, holds such secrets: apart from each other and in order.
pub(super) fn find(path: &str, text: &str) -> Ranges {
    let lines = lines(text);
    let mut found = private_keys(text, &lines);
    let extension = path.rsplit_once('.').map(|(_, extension)| extension).unwrap_or_default();
    found.extend(values_over_lines(text, &lines, extension));
    if is_markup(text, extension) {
        found.extend(elements(text));
    }
    found.retain(|range| !range.is_empty());
    found.sort_by_key(|range| range.start);
    let mut apart: Ranges = Vec::with_capacity(found.len());
    for range in found {
        match apart.last_mut() {
            Some(before) if range.start <= before.end => before.end = before.end.max(range.end),
            _ => apart.push(range),
        }
    }
    apart
}

/// Where the lines of `text` are, as [`str::lines`] has them.
pub(super) fn lines(text: &str) -> Ranges {
    let base = text.as_ptr() as usize;
    text.lines().map(|line| line.as_ptr() as usize - base).zip(text.lines()).map(|(at, line)| at..at + line.len()).collect()
}

// --- Private keys ---------------------------------------------------------------------------------

/// What stands behind the first line of a private key, on the same line. `None` if `line` does not begin one that
/// goes on below it.
fn after_key_begins(line: &str) -> Option<&str> {
    let begun = &line[line.find("-----BEGIN ")?..];
    let label = &begun[begun.find("PRIVATE KEY")?..];
    (!label.contains("-----END ")).then(|| label["PRIVATE KEY".len()..].trim_start_matches(" BLOCK").trim_start_matches('-').trim())
}

/// Whether `line` can be one of the lines between the first and the last of a private key, also where a program
/// quotes it.
fn is_key_body(line: &str) -> bool {
    let line = line.trim().trim_matches(['"', '\'', ',', '+', ' ', '\\']).trim_end_matches("\\n");
    let header = ["Proc-Type:", "DEK-Info:", "Version:", "Comment:", "Hash:"].iter().any(|name| line.starts_with(name));
    header || line.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

/// The private keys in `lines`, each from below its first line to its last one, or to the end of the file. Whatever
/// stands in between is a part of it: a comment put there does not uncover the rest.
///
/// A program that names the first line of a key, as this one does, goes on being a program. There only what looks like
/// a key is taken for one: all lines without a break, and long ones anywhere.
fn private_keys(text: &str, lines: &[Range<usize>]) -> Ranges {
    enum Key {
        No,
        Whole,
        Perhaps { unbroken: bool },
    }
    /// The shortest line of a key that no word of a program is.
    const LONG: usize = 40;
    let mut key = Key::No;
    let mut found = Vec::new();
    for range in lines {
        let line = &text[range.clone()];
        let end = line.find("-----END ");
        match key {
            Key::No => {}
            Key::Whole => found.push(range.start..end.map_or(range.end, |end| range.start + end)),
            Key::Perhaps { ref mut unbroken } if end.is_none() => {
                let body = is_key_body(line);
                *unbroken &= body;
                if body && (*unbroken || line.trim().len() >= LONG) {
                    found.push(range.clone());
                }
            }
            Key::Perhaps { .. } => {}
        }
        if end.is_some() {
            key = Key::No;
        } else if !matches!(key, Key::Whole)
            && let Some(after) = after_key_begins(line)
        {
            // Behind a backslash the string goes on, and the key in it.
            let whole = after.is_empty() || after.starts_with('\\');
            key = if whole { Key::Whole } else { Key::Perhaps { unbroken: true } };
        }
    }
    found
}

// --- Values over several lines ----------------------------------------------------------------------

/// How far `line` is indented.
fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The text between the quotes that `text` starts with, up to its end where they are not closed. `None` if it starts
/// with something else. `is_code` says that `'` may not hold a text.
fn quoted(text: &str, is_code: bool) -> Option<Range<usize>> {
    let hashes = text.strip_prefix('r').map(|raw| raw.len() - raw.trim_start_matches('#').len());
    if let Some(hashes) = hashes.filter(|hashes| text[1 + hashes..].starts_with('"')) {
        let start = hashes + 2;
        let close = format!("\"{}", "#".repeat(hashes));
        return Some(start..text[start..].find(&close).map_or(text.len(), |at| start + at));
    }
    for close in ["\"\"\"", "'''"] {
        if let Some(rest) = text.strip_prefix(close) {
            return Some(3..rest.find(close).map_or(text.len(), |at| 3 + at));
        }
    }
    let quote = text.chars().next().filter(|c| matches!(c, '"' | '`') || *c == '\'' && !is_code)?;
    let mut escaped = false;
    let close = text.char_indices().skip(1).find(|(_, c)| {
        let closes = *c == quote && !escaped;
        escaped = *c == '\\' && !escaped;
        closes
    });
    Some(1..close.map_or(text.len(), |(at, _)| at))
}

/// All that stands between quotes in `line`, which begins at `at` in `text`. A literal may end below the line.
fn literals(text: &str, line: &Range<usize>) -> Ranges {
    let mut found: Ranges = Vec::new();
    let mut at = line.start;
    while let Some(quote) = text[at..line.end].find(['"', '`']) {
        // `r#"` begins before its quote.
        let before = text[at..at + quote].trim_end_matches('#');
        let start = if before.ends_with('r') { at + before.len() - 1 } else { at + quote };
        let Some(literal) = quoted(&text[start..], true).or_else(|| quoted(&text[at + quote..], true)) else { break };
        let literal = start + literal.start..start + literal.end;
        at = (literal.end + 1).min(text.len());
        while !text.is_char_boundary(at) {
            at += 1;
        }
        found.push(literal);
        if at >= line.end {
            break;
        }
    }
    found
}

/// Whether `value`, all that stands behind a name in YAML, says that the text is in the lines below: `|`, `>-`, `!!str |2`.
fn is_yaml_block(value: &str) -> bool {
    let mut words = value.split_whitespace().skip_while(|word| word.starts_with(['!', '&']));
    let sign = words.next().unwrap_or_default();
    let is_block = sign.starts_with(['|', '>']) && sign[1..].chars().all(|c| c.is_ascii_digit() || matches!(c, '+' | '-'));
    is_block && words.next().is_none_or(|word| word.starts_with('#'))
}

/// The values of secrets that begin or go on below the line with the name.
fn values_over_lines(text: &str, lines: &[Range<usize>], extension: &str) -> Ranges {
    let is_yaml = matches!(extension, "yaml" | "yml");
    let is_code = is_program(extension);
    let mut found: Ranges = Vec::new();
    for (nth, range) in lines.iter().enumerate() {
        // Inside a value that is found already.
        if found.last().is_some_and(|value| range.start < value.end) {
            continue;
        }
        let line = &text[range.clone()];
        let goes_on = line.trim_end().ends_with(['=', ':', '(', '+', '\\']);
        let may_open = goes_on || is_yaml && line.contains(['|', '>']) || ["\"", "'", "`"].iter().any(|quote| line.matches(quote).count() % 2 == 1);
        if !may_open {
            continue;
        }
        let below = || lines[nth + 1..].iter().filter(|line| !text[(*line).clone()].trim().is_empty());
        for sign in names_before_signs(line) {
            let value = line[sign + 1..].trim();
            let start = range.end - line[sign + 1..].trim_start().len();
            if let Some(literal) = quoted(&text[start..], is_code).filter(|literal| start + literal.end > range.end) {
                found.push(start + literal.start..start + literal.end);
            } else if is_yaml && line[sign..].starts_with(':') && (value.is_empty() || is_yaml_block(value)) {
                let deeper: Vec<_> = below().take_while(|line| indent(&text[(*line).clone()]) > indent(&text[range.clone()])).collect();
                // Without the sign of a block it may as well be a mapping or a list.
                let first = deeper.first().map(|line| text[(*line).clone()].trim()).unwrap_or_default();
                let after_quotes = quoted(first, false).map_or(first, |quoted| &first[(quoted.end + 1).min(first.len())..]);
                let holds_more = after_quotes.contains(": ") || after_quotes.ends_with(':') || first.starts_with(['-', '#', '{', '[']);
                if !value.is_empty() || !holds_more {
                    found.extend(deeper.into_iter().cloned());
                }
            } else if goes_on && is_code {
                // An expression that goes on over lines, as formatters break it.
                for next in below() {
                    found.extend(literals(text, next));
                    if !text[next.clone()].trim_end().ends_with(['=', '(', '+', '\\']) {
                        break;
                    }
                }
            } else if value == "\\" || value.is_empty() {
                let mut continued = value == "\\";
                for next in below() {
                    let shown = text[next.clone()].trim();
                    let start = next.start + indent(&text[next.clone()]);
                    match quoted(&text[start..], false) {
                        Some(literal) => found.push(start + literal.start..start + literal.end),
                        // A word by itself, and not the bracket that opens a list.
                        None if continued || shown.starts_with(char::is_alphanumeric) && !shown.contains(char::is_whitespace) => found.push(next.clone()),
                        None => {}
                    }
                    continued &= shown.ends_with('\\');
                    if !continued {
                        break;
                    }
                }
            }
        }
    }
    found
}

// --- XML ----------------------------------------------------------------------------------------------

fn is_markup(text: &str, extension: &str) -> bool {
    matches!(extension, "xml" | "plist" | "entitlements" | "xcprivacy" | "html" | "svg" | "storyboard" | "xib" | "config" | "resx" | "xaml")
        || text.trim_start().starts_with("<?xml")
}

/// The name of an element or attribute without its namespace.
fn local_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// The end of the tag that starts at `open` in `text`: where its `>` is, which is not one between quotes.
fn tag_end(text: &str, open: usize) -> usize {
    let mut quote = None;
    let end = text[open..].char_indices().find(|(_, c)| {
        match (quote, *c) {
            (None, '"' | '\'') => quote = Some(*c),
            (Some(open), c) if c == open => quote = None,
            (None, '>') => return true,
            _ => {}
        }
        false
    });
    end.map_or(text.len(), |(at, _)| open + at)
}

/// The attributes in `tag`, which starts at `at`: the name of each, and where its value is.
fn attributes(tag: &str, at: usize) -> Vec<(&str, Range<usize>)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(sign) = tag[from..].find('=').map(|sign| from + sign) {
        let name = tag[from..sign].trim_end().rsplit(char::is_whitespace).next().unwrap_or_default();
        let start = tag.len() - tag[sign + 1..].trim_start().len();
        let Some(value) = quoted(&tag[start..], false) else { break };
        found.push((local_name(name), at + start + value.start..at + start + value.end));
        from = (start + value.end + 1).min(tag.len());
        if !tag.is_char_boundary(from) {
            break;
        }
    }
    found
}

/// The texts of `<password>…</password>`, `<string name="api_key">…</string>` and `<key>password</key><string>…</string>`,
/// and the value in `<add key="Password" value="…"/>`.
fn elements(text: &str) -> Ranges {
    /// Elements that hold nothing, and may stand without a `/`.
    const EMPTY: &[&str] = &["input", "meta", "img", "link", "br", "hr"];
    let mut found = Vec::new();
    // Whether the last element was a `<key>` with the name of a secret.
    let mut named = false;
    let mut at = 0;
    while let Some(open) = text[at..].find('<').map(|open| at + open) {
        if text[open..].starts_with("<!--") {
            // What is commented out is no less a secret.
            at = open + 4;
            continue;
        }
        let close = tag_end(text, open);
        let tag = &text[open + 1..close];
        at = (close + 1).min(text.len());
        if tag.starts_with(['/', '?', '!']) {
            continue;
        }
        let name = local_name(tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or_default());
        let content = at..text[at..].find("</").map_or(text.len(), |end| at + end);
        let holds = !tag.ends_with('/') && !EMPTY.contains(&name);
        let attributes = attributes(tag, open + 1);
        let by_attribute = attributes.iter().any(|(key, value)| matches!(*key, "name" | "key" | "id") && names_a_secret(&text[value.clone()]));
        let below_its_key = std::mem::take(&mut named) && !matches!(name, "key" | "dict" | "array");
        if by_attribute {
            found.extend(attributes.iter().filter(|(key, _)| matches!(*key, "value" | "content" | "text" | "data")).map(|(_, value)| value.clone()));
        }
        // `<string name="forgot_password">Forgot your password?</string>` is what an app says.
        let says = by_attribute && name == "string" && text[content.clone()].trim().contains(char::is_whitespace);
        if holds && !says && (by_attribute || below_its_key || names_a_secret(name)) {
            found.push(content.clone());
        }
        if name == "key" && holds {
            named = names_a_secret(text[content].trim());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::super::mask_file;

    /// Every `hunter2` is a secret, and every `ada` is not.
    #[track_caller]
    fn masked(path: &str, text: &str) {
        let shown = mask_file(path, text, &[]);
        assert!(!shown.contains("hunter2"), "{path}:\n{shown}");
        assert_eq!(shown.matches("ada").count(), text.matches("ada").count(), "{path}:\n{shown}");
        assert_eq!(shown.lines().count(), text.lines().count(), "{path}");
    }

    #[test]
    fn a_line_put_into_a_private_key_does_not_uncover_the_rest() {
        let key = "-----BEGIN PRIVATE KEY-----\n# a note, or a line of any other kind\nMIIhunter2\n\nhunter2==\n-----END PRIVATE KEY-----\nada = 1";
        for path in ["a.txt", "a.toml", "a.rs", "a.md"] {
            masked(path, key);
        }
        masked("a.txt", "-----BEGIN RSA PRIVATE KEY-----\nhunter2\nnot the end\nhunter2");
        masked("a.txt", "ada\n-----BEGIN PGP PRIVATE KEY BLOCK-----\nVersion: 1\n\nhunter2 -----END PGP PRIVATE KEY BLOCK-----\nada");
        masked("A.java", "String K = \"-----BEGIN PRIVATE KEY-----\\n\" +\n    // ours\n    \"hunter2\\n\" +\n    \"-----END PRIVATE KEY-----\"; // ada");
        let long = "hunter2hunter2hunter2hunter2hunter2hunter2";
        masked("a.js", &format!("const k = [\"-----BEGIN PRIVATE KEY-----\",\n  \"hunter2\",\n  // ada\n  \"{long}\",\n  \"-----END PRIVATE KEY-----\"];\nada();"));
        // A program and a text that name the line are not keys.
        for text in ["let first = \"-----BEGIN PRIVATE KEY-----\";\nlet ada = first.len();\nada\n", "Below `-----BEGIN PRIVATE KEY-----` stands the key.\nada, and more"] {
            assert_eq!(mask_file("a.rs", text, &[]), text.trim_end());
        }
    }

    #[test]
    fn a_value_below_its_name_is_masked() {
        for (path, text) in [
            ("a.yaml", "ada:\n  password: |\n    hunter2\n\n    hunter2 more\n  user: ada"),
            ("a.yml", "api_key: >-  # ours\n  hunter2\nuser: ada"),
            ("a.yml", "token: !!str |2\n    hunter2\nuser: ada"),
            ("a.yaml", "password:\n  hunter2\n  hunter2\nuser: ada"),
            ("a.yaml", "- password:\n    \"hunter2: x\"\n- ada"),
            ("a.toml", "password = \"\"\"\nhunter2\nhunter2\"\"\"\nuser = \"ada\""),
            ("a.toml", "api_key = '''hunter2\nhunter2''' # ada"),
            ("a.json", "{\"password\":\n  \"hunter2\",\n \"user\": \"ada\"}"),
            ("key.properties", "storePassword=\\\n  hunter2\\\n  hunter2\nuser=ada"),
            ("notes.txt", "Password:\nhunter2\nand ada"),
            ("a.sh", "PASSWORD=\"hunter2\nhunter2\"\necho ada"),
            ("src/a.rs", "const API_KEY: &str =\n    \"hunter2\";\nlet ada = 1;"),
            ("src/a.rs", "let password = String::from(\n    \"hunter2\",\n);\nlet user = \"ada\";"),
            ("src/a.rs", "let token = r#\"hunter2\n\"hunter2\" \"#; let ada = 1;"),
            ("A.java", "String password =\n    \"hunter2\" +\n    \"hunter2\";\nString user = \"ada\";"),
            ("a.kt", "val apiKey = 1\nval api_key = \"\"\"\n  hunter2\n\"\"\"\nval user = \"ada\""),
            ("a.ts", "const password = `hunter2\n${hunter2}`;\nconst user = `ada`;"),
        ] {
            masked(path, text);
        }
    }

    #[test]
    fn a_value_in_an_element_of_its_own_is_masked() {
        for (path, text) in [
            ("a.plist", "<dict><key>api_key</key>\n  <string>hunter2</string>\n<key>user</key><string>ada</string></dict>"),
            ("a.plist", "<key>password</key><!-- ada --><data>\n  hunter2\n  hunter2\n</data><string>ada</string>"),
            ("strings.xml", "<string name=\"api_key\" translatable=\"false\">hunter2</string>\n<string name=\"user\">ada</string>"),
            ("settings.xml", "<server><id>ada</id><password>hunter2</password></server>"),
            ("settings.xml", "<password><![CDATA[hunter2 <b>]]></password> ada"),
            ("settings.xml", "<!-- <password>hunter2</password> ada -->"),
            ("AndroidManifest.xml", "<meta-data\n  android:name=\"com.example.API_KEY\"\n  android:value=\"hunter2\"/><a>ada</a>"),
            ("web.config", "<add value='hunter2' key='Password'/><add key=\"User\" value=\"ada\"/>"),
        ] {
            masked(path, text);
        }
    }

    #[test]
    fn what_holds_no_secret_stays_as_it_is() {
        for (path, text) in [
            ("a.yaml", "password:\n  type: string\n  minLength: 8\ntokens:\n  - a\n"),
            ("a.yaml", "token:\n  - one\nsecret:\n  # none\n  name: x\n"),
            ("a.json", "{\"password\":\n  {\"type\": \"string\"}}"),
            ("src/a.rs", "match event {\n    Event::Password =>\n        \"shown\",\n}\nuse crate::secret::Token;\nif password ==\n    \"\" {}"),
            ("src/a.rs", "fn sign_in(password: &'static str, token: &'a str) {\n    \"a\";\n}"),
            ("strings.xml", "<string name=\"forgot_password\">Forgot your password?</string>\n<input name=\"password\" type=\"password\"> <b>Sign in</b>"),
            ("a.plist", "<key>password</key><dict><key>type</key><string>text</string></dict>"),
        ] {
            assert_eq!(mask_file(path, text, &[]), text.trim_end_matches('\n'), "{path}");
        }
    }

    #[test]
    fn any_text_is_read_to_its_end() {
        // Cut off at each place, also between two bytes that belong together.
        for (path, text) in [
            ("a.xml", "<a b='é\" c=\"é'><key>é</key><!-- <password>é</password>é"),
            ("a.yaml", "password: |\n  é\né: \"é\npassword: 'é\n"),
            ("a.rs", "let password = r#\"é\"#;\nlet token =\n r##\"é\"#é\"é\n`é"),
            ("a.txt", "-----BEGIN PRIVATE KEY-----é\né\n-----END é"),
        ] {
            for (at, _) in text.char_indices() {
                for part in [&text[..at], &text[at..]] {
                    assert_eq!(mask_file(path, part, &[]).split('\n').count(), part.lines().count().max(1), "{path}: {part:?}");
                }
            }
        }
    }
}
