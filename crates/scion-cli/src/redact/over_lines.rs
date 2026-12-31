//! The secrets of a file that a look at one line does not show: a private key, a value that stands below its name or
//! goes on over several lines, one whose name is a value itself, and one in an XML element of its own.

use std::iter::once;
use std::ops::Range;

use crate::diagnose::names_a_secret;

use super::{FileKind, last_name, names_before_signs};

type Ranges = Vec<Range<usize>>;

/// Where `text`, which is a file of this `kind`, holds such secrets: apart from each other and in order.
pub(super) fn find(kind: &FileKind, text: &str) -> Ranges {
    let lines = lines(text);
    let mut found = private_keys(text, &lines);
    found.extend(values_over_lines(text, &lines, kind));
    if kind.is_yaml() {
        found.extend(named_by_a_value(text, &lines, kind));
    }
    if kind.is_yaml() || kind.extension == "json" {
        found.extend(named_in_braces(text));
    }
    if is_markup(text, kind) {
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
    text.lines().map(|line| (line.as_ptr() as usize - base, line.len())).map(|(at, len)| at..at + len).collect()
}

/// The place behind the character at `at`.
fn next_char(text: &str, at: usize) -> usize {
    at + text[at..].chars().next().map_or(0, char::len_utf8)
}

// --- Private keys ---------------------------------------------------------------------------------

/// What a program can have around a part of a text that it puts together: `"…" +`, `"…" .`, `'…',`, `("…");`.
const JOINTS: [char; 13] = ['"', '\'', '`', '+', '.', ',', '&', ';', '(', ')', '\\', ' ', '\t'];

/// Where the end of a key or certificate is named in `line`: `-----END`, and in the form of SSH2 `---- END`.
fn ends_key(line: &str) -> Option<usize> {
    line.find("-----END ").or_else(|| line.find("---- END "))
}

/// Whether `line` begins a private key that goes on below it, and whether nothing else can: then the first line stands
/// alone, or a string that is put together line by line ends with it. `None` if it begins none.
fn begins_key(line: &str) -> Option<bool> {
    let begun = &line[line.rfind("-----BEGIN ").or_else(|| line.rfind("---- BEGIN "))?..];
    let label = &begun[begun.find("PRIVATE KEY")?..];
    if ends_key(label).is_some() {
        return None;
    }
    let after = label["PRIVATE KEY".len()..].trim_start_matches(" BLOCK").trim_start().trim_start_matches('-').trim();
    let goes_on = after.strip_prefix("\\n").or(after.strip_prefix("\\r\\n"));
    Some(after.is_empty() || goes_on.is_some_and(|rest| rest.trim_matches(JOINTS).is_empty()))
}

fn is_base64(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')
}

/// Whether `line` can be one of the lines between the first and the last of a private key, also where a program
/// quotes it.
fn is_key_body(line: &str) -> bool {
    let inner = line.trim_matches(JOINTS).trim_end_matches("\\n").trim();
    let header = ["Proc-Type:", "DEK-Info:", "Version:", "Comment:", "Hash:"].iter().any(|name| inner.starts_with(name));
    header || line.trim().is_empty() || !inner.is_empty() && inner.chars().all(is_base64)
}

/// The private keys in `lines`. Where the first line stands alone and the last one follows, whatever is in between is
/// a part of it: a comment put there does not uncover the rest.
///
/// Elsewhere the first line is only named, or the key is put together by a program, or cut off. There what looks like
/// a key is taken for one: the lines without a break, and every long piece of Base64, in whatever code it stands.
fn private_keys(text: &str, lines: &[Range<usize>]) -> Ranges {
    enum Key {
        No,
        Whole,
        Perhaps { unbroken: bool, left: usize },
    }
    /// The lines of a key have 64 characters, or 70 or 76, and no word of a program has so many.
    const LONG: usize = 40;
    /// More lines than the longest key has.
    const MOST: usize = 200;
    let mut key = Key::No;
    let mut found = Vec::new();
    for (nth, range) in lines.iter().enumerate() {
        let line = &text[range.clone()];
        let end = ends_key(line);
        match key {
            Key::Whole => found.push(range.start..end.map_or(range.end, |end| range.start + end)),
            Key::Perhaps { ref mut unbroken, ref mut left } if end.is_none() && *left > 0 => {
                *left -= 1;
                *unbroken &= is_key_body(line);
                if *unbroken {
                    found.push(range.clone());
                } else {
                    let pieces = line.split(|c| !is_base64(c)).filter(|piece| piece.len() >= LONG);
                    found.extend(pieces.map(|piece| piece.as_ptr() as usize - text.as_ptr() as usize).map(|at| at..at + line_piece(text, at)));
                }
            }
            _ => {}
        }
        if end.is_some() {
            key = Key::No;
        }
        // Behind the end of a certificate the next thing can begin on the same line.
        let rest = line.rfind("END ").filter(|_| end.is_some()).map_or(line, |end| &line[end..]);
        if !matches!(key, Key::Whole)
            && let Some(alone) = begins_key(rest)
        {
            let ends = || lines[nth + 1..].iter().take(MOST).any(|line| ends_key(&text[line.clone()]).is_some());
            key = if alone && ends() { Key::Whole } else { Key::Perhaps { unbroken: true, left: MOST } };
        }
    }
    found
}

/// How long the piece of Base64 is that begins at `at` in `text`.
fn line_piece(text: &str, at: usize) -> usize {
    text[at..].find(|c| !is_base64(c)).unwrap_or(text.len() - at)
}

// --- Texts in quotes ----------------------------------------------------------------------------------

/// Where the first `quote` in `text` stands that is not escaped, or the end of `text`.
pub(super) fn closing(text: &str, quote: char) -> usize {
    let mut escaped = false;
    let close = text.char_indices().find(|(_, c)| {
        let closes = *c == quote && !escaped;
        escaped = *c == '\\' && !escaped;
        closes
    });
    close.map_or(text.len(), |(at, _)| at)
}

/// The text between the quotes that `text` starts with, up to its end where they are not closed. `None` if it starts
/// with something else.
fn quoted(text: &str, quotes: &[char]) -> Option<Range<usize>> {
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
    let quote = text.chars().next().filter(|c| quotes.contains(c))?;
    Some(1..1 + closing(&text[1..], quote))
}

/// The place behind the line with the word that ends a here-document, `<<EOT`, which `value` begins on the line that
/// ends at `end`. `None` if it begins none.
fn heredoc_end(text: &str, value: &str, end: usize) -> Option<usize> {
    let word = value.strip_prefix("<<")?.trim_start_matches(['<', '-', '~']).trim_start_matches(['"', '\'']);
    let (word, rest) = word.split_at(word.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(word.len()));
    if word.is_empty() || !rest.trim_matches(['"', '\'', ')', ';', ' ']).is_empty() {
        return None;
    }
    let below = lines(&text[end..]);
    let last = below.iter().skip(1).find(|line| text[end..][(*line).clone()].trim() == word);
    Some(last.map_or(text.len(), |line| end + line.start))
}

/// Whether `line`, which begins outside of any quotes, ends between two.
fn ends_in_quotes(line: &str) -> bool {
    let mut escaped = false;
    let quotes = line.chars().filter(|c| {
        let counts = *c == '"' && !escaped;
        escaped = *c == '\\' && !escaped;
        counts
    });
    quotes.count() % 2 == 1
}

/// All that stands between quotes in `line` of `text`. The last of them may end below the line, and `inside` says that
/// the line begins between two.
fn literals(text: &str, line: &Range<usize>, quotes: &[char], inside: bool) -> Ranges {
    let mut found: Ranges = Vec::new();
    let mut at = line.start;
    if inside {
        let end = line.start + closing(&text[line.start..], '"');
        found.push(line.start..end);
        at = next_char(text, end);
    }
    while at < line.end {
        let Some(quote) = text[at..line.end].find(quotes) else { break };
        // `r#"` begins before its quote.
        let before = text[at..at + quote].trim_end_matches('#');
        let raw = if before.ends_with('r') { at + before.len() - 1 } else { at + quote };
        let start = if quoted(&text[raw..], quotes).is_some() { raw } else { at + quote };
        let Some(literal) = quoted(&text[start..], quotes) else { break };
        found.push(start + literal.start..start + literal.end);
        at = next_char(text, start + literal.end);
    }
    found
}

/// Where the bracket stands that closes the list `text` starts with, or the end of `text`. One in a text or in a
/// comment closes nothing.
fn list_end(text: &str, kind: &FileKind) -> usize {
    let comment = if kind.is_program() { "//" } else { " #" };
    let (mut at, mut depth) = (0, 0usize);
    while let Some(c) = text[at..].chars().next() {
        match c {
            _ if text[at..].starts_with(comment) => at += text[at..].find('\n').unwrap_or(0),
            '[' => depth += 1,
            ']' if depth <= 1 => return at,
            ']' => depth -= 1,
            _ if kind.quotes().contains(&c) => at += quoted(&text[at..], kind.quotes()).map_or(0, |literal| literal.end),
            _ => {}
        }
        at = next_char(text, at);
    }
    text.len()
}

/// Whether a line of a program is a comment.
fn is_comment(line: &str) -> bool {
    ["//", "/*", "*"].iter().any(|sign| line.trim_start().starts_with(sign))
}

// --- Values over several lines ----------------------------------------------------------------------

/// How far `line` is indented.
fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Where the first key in a line of YAML stands: behind the signs of the lists that begin in it.
fn key_at(line: &str) -> usize {
    let mut at = indent(line);
    while line[at..].starts_with("- ") {
        at += 1 + indent(&line[at + 1..]);
    }
    at
}

/// Whether a line of YAML is one of a list.
fn is_item(line: &str) -> bool {
    let line = line.trim();
    line == "-" || line.starts_with("- ")
}

/// What is left of a value in YAML without what may stand before it (`!!str`, `&name`) and the comment behind it.
fn plain(value: &str) -> &str {
    let mut value = value;
    while value.starts_with(['!', '&']) {
        value = value.split_once(char::is_whitespace).map_or("", |(_, rest)| rest.trim_start());
    }
    if value.starts_with('#') { "" } else { value.split(" #").next().unwrap_or_default().trim_end() }
}

/// The lines below `nth` that belong to the value of the key at `key` in it.
fn deeper<'a>(text: &'a str, lines: &'a [Range<usize>], nth: usize, key: usize) -> impl Iterator<Item = &'a Range<usize>> {
    let filled = lines[nth + 1..].iter().filter(|line| !text[(*line).clone()].trim().is_empty());
    filled.take_while(move |line| {
        let shown = &text[(*line).clone()];
        indent(shown) > key || indent(shown) == key && is_item(shown)
    })
}

/// What stands below line `nth` of the value that follows the sign at `sign` in it. `in_a_text` says that the sign
/// stands between quotes itself.
fn value_below(text: &str, lines: &[Range<usize>], nth: usize, sign: usize, in_a_text: bool, kind: &FileKind) -> Ranges {
    let (range, quotes) = (&lines[nth], kind.quotes());
    let line = &text[range.clone()];
    let value = line[sign + 1..].trim();
    let start = range.end - line[sign + 1..].trim_start().len();
    let mut found = Vec::new();
    let is_open = |line: &str| line.trim_end().ends_with(['=', ':', '(', '+', '\\']);
    let is_prose = kind.is_program() && is_comment(line);
    if let Some(end) = heredoc_end(text, value, range.end) {
        return once(range.end..end).collect();
    }
    if kind.is_program() && !is_prose && in_a_text && !line.trim_end().ends_with([':', '=']) {
        // The name stands in a text itself, and the value ends with that text, which may be below.
        let end = if ends_in_quotes(line) { range.end + closing(&text[range.end..], '"') } else { range.end };
        return once(range.end..end).collect();
    }
    if let Some(literal) = quoted(&text[start..], quotes).filter(|literal| start + literal.end > range.end && !is_prose) {
        return once(start + literal.start..start + literal.end).collect();
    }
    if value.starts_with('[') {
        let end = start + list_end(&text[start..], kind);
        if end > range.end && !kind.is_program() {
            return once(start + 1..end).collect();
        }
        for next in lines[nth + 1..].iter().take_while(|next| next.start < end) {
            found.extend(literals(text, next, quotes, false));
        }
        // Up to its end the list is read, also if nothing is in it.
        found.push(end..end);
        return found;
    }
    if kind.is_yaml() && line[sign..].starts_with(':') {
        return yaml_below(text, lines, nth, plain(value), kind);
    }
    let below = lines[nth + 1..].iter().filter(|line| !text[(*line).clone()].trim().is_empty());
    if kind.is_program() {
        // An expression that goes on over lines, as formatters break it, or a string that does. Or one in a comment.
        let (mut open, mut inside) = (is_open(line), !is_prose && !in_a_text && ends_in_quotes(line));
        for next in below {
            let shown = &text[next.clone()];
            if open && !inside && !is_prose && is_comment(shown) {
                continue;
            }
            if !open && !inside && !shown.trim_start().starts_with('+') {
                break;
            }
            found.extend(literals(text, next, quotes, inside));
            inside ^= ends_in_quotes(shown);
            open = is_open(shown);
        }
        return found;
    }
    // A word by itself, and neither the bracket that opens a list nor the next name with its value.
    let is_word = |shown: &str| {
        let names = shown.trim_end_matches('=').contains('=');
        shown.starts_with(char::is_alphanumeric) && !shown.contains(char::is_whitespace) && !names
    };
    let mut continued = value == "\\";
    if value.is_empty() && !kind.is_env || continued {
        for next in below {
            let shown = text[next.clone()].trim();
            let start = next.start + indent(&text[next.clone()]);
            match quoted(&text[start..], quotes) {
                Some(literal) => found.push(start + literal.start..start + literal.end),
                None if continued || is_word(shown) => found.push(next.clone()),
                None => {}
            }
            continued &= shown.ends_with('\\');
            if !continued {
                break;
            }
        }
    }
    found
}

/// The same for YAML, where `value` is what follows the key in line `nth`.
fn yaml_below(text: &str, lines: &[Range<usize>], nth: usize, value: &str, kind: &FileKind) -> Ranges {
    let inside = || deeper(text, lines, nth, key_at(&text[lines[nth].clone()]));
    if value.is_empty() {
        // It may as well be a mapping, and then its names say what is in it.
        let first = inside().map(|line| text[line.clone()].trim()).find(|shown| !shown.starts_with('#')).unwrap_or_default();
        let first = first.trim_start_matches("- ").trim_start();
        let behind = quoted(first, kind.quotes()).map_or(first, |literal| &first[next_char(first, literal.end)..]);
        if behind.contains(": ") || behind.ends_with(':') || behind.starts_with('{') {
            return Vec::new();
        }
    } else if value.starts_with('{') {
        return Vec::new();
    }
    inside().cloned().collect()
}

/// The values of secrets that begin or go on below the line with the name.
fn values_over_lines(text: &str, lines: &[Range<usize>], kind: &FileKind) -> Ranges {
    /// A longer line was written by a tool, which goes on in the same line and not below it.
    const LONGEST: usize = 4096;
    let mut found: Ranges = Vec::new();
    let mut hidden_to = 0;
    for (nth, range) in lines.iter().enumerate() {
        if range.start < hidden_to || range.len() > LONGEST {
            continue;
        }
        let line = &text[range.clone()];
        // Most lines of most files end what they say, and are not looked at.
        let goes_on = line.trim_end().ends_with(['=', ':', '(', '+', '\\'])
            || line.contains("<<")
            || lines.get(nth + 1).is_some_and(|next| text[next.clone()].trim_start().starts_with('+'))
            || line.contains('[')
            || kind.quotes().iter().any(|quote| line.matches(*quote).count() % 2 == 1);
        if !goes_on && !kind.is_yaml() {
            continue;
        }
        let signs: Vec<usize> = if kind.is_env { line.find('=').into_iter().collect() } else { names_before_signs(line).collect() };
        for sign in signs {
            for value in value_below(text, lines, nth, sign, ends_in_quotes(&line[..sign]), kind) {
                hidden_to = hidden_to.max(value.end);
                found.push(value);
            }
        }
    }
    found
}

// --- A name that is a value ---------------------------------------------------------------------------

/// Keys whose value is a name, and the key with the value for it.
const NAMING: &[&str] = &["name", "key", "id"];
const VALUE: &str = "value";

/// `- name: DB_PASSWORD` and beside it `value: …`, as the containers of Kubernetes have them, in any order.
fn named_by_a_value(text: &str, lines: &[Range<usize>], kind: &FileKind) -> Ranges {
    /// More lines than one item has between the two.
    const NEAR: usize = 20;
    /// A line `key: …`: where the key stands, the key, where the sign stands, and whether an item of a list begins.
    type Part<'a> = (usize, &'a str, usize, bool);
    let part = |nth: usize| -> Option<Part<'_>> {
        let line = &text[lines[nth].clone()];
        let at = key_at(line);
        let (key, _) = line[at..].split_once(':')?;
        Some((at, key.trim().trim_matches(['"', '\'']), at + key.len(), is_item(line)))
    };
    let mut found = Vec::new();
    for nth in 0..lines.len() {
        let line = &text[lines[nth].clone()];
        let Some((at, key, sign, begins)) = part(nth) else { continue };
        if !NAMING.contains(&key) || !names_a_secret(plain(line[sign + 1..].trim()).trim_matches(['"', '\''])) {
            continue;
        }
        let beside = |other: usize| part(other).filter(|(there, ..)| *there == at);
        let leaves = |other: usize| {
            let shown = &text[lines[other].clone()];
            !shown.trim().is_empty() && key_at(shown) < at
        };
        let next_item = |other: usize| beside(other).is_some_and(|(.., begins)| begins);
        let mut item: Vec<usize> = (nth + 1..lines.len()).take(NEAR).take_while(|other| !leaves(*other) && !next_item(*other)).collect();
        for other in (0..nth).rev().take(NEAR).take_while(|other| !begins && !leaves(*other)) {
            item.push(other);
            if next_item(other) {
                break;
            }
        }
        for other in item {
            if let Some((_, VALUE, sign, _)) = beside(other) {
                found.push(lines[other].start + sign + 1..lines[other].end);
                found.extend(value_below(text, lines, other, sign, false, kind));
            }
        }
    }
    found
}

/// The names in the inside of one object, `"name": "a", "value": b`, and where their values are.
fn members(object: &str) -> Vec<(&str, Range<usize>)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(sign) = object[at..].find(':').map(|sign| at + sign) {
        let start = object.len() - object[sign + 1..].trim_start().len();
        let value = match quoted(&object[start..], &['"', '\'']) {
            Some(literal) => start + literal.start..start + literal.end,
            None => start..start + object[start..].find([',', '\n']).unwrap_or(object.len() - start),
        };
        found.push((last_name(&object[at..sign]), value.clone()));
        at = next_char(object, value.end).max(sign + 1);
    }
    found
}

/// `{"name": "DB_PASSWORD", "value": "…"}`, on one line or over several.
fn named_in_braces(text: &str) -> Ranges {
    let mut found = Vec::new();
    for (open, _) in text.match_indices('{') {
        let object = &text[open + 1..];
        let object = &object[..object.find(['{', '}']).unwrap_or(object.len())];
        let members = members(object);
        // A key as JSON (RFC 7517) has the private parts under names of a letter or two.
        if members.iter().any(|(key, _)| *key == "kty") {
            let private = members.iter().filter(|(key, _)| ["d", "p", "q", "dp", "dq", "qi", "k"].contains(key));
            found.extend(private.map(|(_, value)| open + 1 + value.start..open + 1 + value.end));
        }
        if members.iter().any(|(key, value)| NAMING.contains(key) && names_a_secret(object[value.clone()].trim_end())) {
            let values = members.iter().filter(|(key, _)| *key == VALUE);
            found.extend(values.map(|(_, value)| open + 1 + value.start..open + 1 + value.end));
        }
    }
    found
}

// --- XML ----------------------------------------------------------------------------------------------

fn is_markup(text: &str, kind: &FileKind) -> bool {
    const NAMES: &[&str] = &["xml", "plist", "entitlements", "xcprivacy", "html", "svg", "storyboard", "xib", "config", "resx", "xaml"];
    // A text of no kind can quote some, as a log or an entry of the knowledge base does.
    let quotes_some = matches!(kind.extension.as_str(), "" | "txt" | "md" | "log") && text.contains("</");
    NAMES.contains(&kind.extension.as_str()) || quotes_some || text.trim_start().starts_with("<?xml")
}

/// The name of an element or attribute without its namespace.
fn local_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// The end of the tag that starts at `open` in `text`: where its `>` is. `None` if it is none, as `a < b` in a script.
fn tag_end(text: &str, open: usize) -> Option<usize> {
    let inner = &text[open + 1..];
    if !inner.starts_with(|c: char| c.is_alphabetic() || matches!(c, '_' | '/' | '?' | '!')) {
        return None;
    }
    // An apostrophe is a quote only where a value begins.
    let (mut quote, mut before) = (None, ' ');
    for (at, c) in inner.char_indices() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') if before == '=' => quote = Some(c),
            (None, '>') => return Some(open + 1 + at),
            (None, '<') => return None,
            _ => {}
        }
        if !c.is_whitespace() {
            before = c;
        }
    }
    None
}

/// The attributes in `tag`, which starts at `at`: the name of each, and where its value is.
fn attributes(tag: &str, at: usize) -> Vec<(&str, Range<usize>)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(sign) = tag[from..].find('=').map(|sign| from + sign) {
        let name = tag[from..sign].trim_end().rsplit(char::is_whitespace).next().unwrap_or_default();
        let start = tag.len() - tag[sign + 1..].trim_start().len();
        from = sign + 1;
        if let Some(value) = quoted(&tag[start..], &['"', '\'']) {
            found.push((local_name(name), at + start + value.start..at + start + value.end));
            from = next_char(tag, start + value.end);
        }
    }
    found
}

/// The texts of `<password>…</password>`, `<string name="api_key">…</string>` and `<key>password</key><string>…</string>`,
/// and the value in `<add key="Password" value="…"/>`.
fn elements(text: &str) -> Ranges {
    /// Elements that hold nothing, and may stand without a `/`.
    const EMPTY: &[&str] = &["input", "meta", "img", "link", "br", "hr"];
    /// Attributes that hold what a name in another one is for.
    const VALUES: &[&str] = &[VALUE, "content", "text", "data"];
    const RAW: &str = "<![CDATA[";
    let find = |from: usize, what: &str| text[from..].find(what).map_or(text.len(), |at| from + at);
    let mut found: Ranges = Vec::new();
    // Whether the last element was a `<key>` with the name of a secret.
    let mut named = false;
    let mut at = 0;
    while let Some(open) = text[at..].find('<').map(|open| at + open) {
        if text[open..].starts_with(RAW) {
            at = find(open + RAW.len(), "]]>");
            continue;
        }
        // What is commented out is no less a secret, so a comment is looked into.
        let end = if text[open..].starts_with("<!--") { None } else { tag_end(text, open) };
        let Some(close) = end else {
            at = open + 1;
            continue;
        };
        let tag = &text[open + 1..close];
        at = close + 1;
        if tag.starts_with(['/', '?', '!']) {
            continue;
        }
        let name = local_name(tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or_default());
        let attributes = attributes(tag, open + 1);
        // .NET writes a key as an element with one for each of its numbers.
        let by_name = names_a_secret(name) || name == "RSAKeyValue";
        let by_attribute = attributes.iter().any(|(key, value)| NAMING.contains(key) && names_a_secret(&text[value.clone()]));
        let below_its_key = std::mem::take(&mut named) && !matches!(name, "key" | "dict");
        if by_attribute || by_name {
            found.extend(attributes.iter().filter(|(key, _)| VALUES.contains(key)).map(|(_, value)| value.clone()));
        }
        // The end is looked for only where it is wanted: a file can have a million elements without one.
        let is_wanted = name == "key" || by_attribute || by_name || below_its_key;
        if !is_wanted || tag.ends_with('/') || EMPTY.contains(&name) {
            continue;
        }
        let content = at..find(at, match name {
            "array" => "</array",
            "RSAKeyValue" => "</RSAKeyValue",
            _ => "</",
        });
        if name == "key" {
            named = names_a_secret(text[content.clone()].trim());
        }
        // `<string name="forgot_password">Forgot your password?</string>` is what an app says.
        let says = by_attribute && name == "string" && text[content.clone()].trim().contains(char::is_whitespace);
        if !says && (by_attribute || by_name || below_its_key) {
            at = content.end;
            found.push(content);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::super::{FileKind, mask_file};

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
        // Cut off: what looks like a key is hidden, and what does not is not.
        let long = "hunter2hunter2hunter2hunter2hunter2hunter2";
        masked("a.txt", &format!("-----BEGIN RSA PRIVATE KEY-----\nhunter2\nada, not the end\n{long}\nada"));
        masked("a.txt", "---- BEGIN SSH2 ENCRYPTED PRIVATE KEY ----\nComment: \"x\"\nhunter2\n---- END SSH2 ENCRYPTED PRIVATE KEY ----\nada");
        masked("a.txt", "ada\n-----BEGIN PGP PRIVATE KEY BLOCK-----\nVersion: 1\n\nhunter2 -----END PGP PRIVATE KEY BLOCK-----\nada");
        masked("A.java", "String K = \"-----BEGIN PRIVATE KEY-----\\n\" +\n    // ours\n    \"hunter2\\n\" +\n    \"-----END PRIVATE KEY-----\"; // ada");
        // `cat certificate key` where the first has no line break at its end, and two keys in the same way.
        for between in ["CERTIFICATE", "PRIVATE KEY"] {
            masked("a.txt", &format!("ada\n-----END {between}----------BEGIN PRIVATE KEY-----\nhunter2\n# x y\nhunter2\n-----END PRIVATE KEY-----\nada"));
        }
        // However a program puts it together.
        for (path, before, after) in [
            ("a.php", "    \"", "\\n\" ."),
            ("A.java", "sb.append(\"", "\\n\");"),
            ("a.sh", "echo '", "' >> key"),
            ("a.py", "    '", "\\n'"),
            ("a.vb", "    \"", "\" & vbLf & _"),
        ] {
            let (first, last) = ("-----BEGIN PRIVATE KEY-----", "-----END PRIVATE KEY-----");
            masked(path, &format!("ada\n{before}{first}{after}\n{before}{long}{after}\n{before}{long}{after}\n{before}{last}{after}\nada"));
        }
        masked("a.js", &format!("const k = [\"-----BEGIN PRIVATE KEY-----\",\n  \"hunter2\",\n  // ada\n  \"{long}\",\n  \"-----END PRIVATE KEY-----\"];\nada();"));
        // A program and a text that name the line are not keys.
        for text in [
            "let first = \"-----BEGIN PRIVATE KEY-----\";\nlet ada = first.len();\nada\n",
            "Below `-----BEGIN PRIVATE KEY-----` stands the key.\nada, and more",
            "/// The first line of a key:\n/// -----BEGIN PRIVATE KEY-----\nlet ada = 1;\n",
        ] {
            assert_eq!(mask_file("a.rs", text, &[]), text.trim_end());
        }
        // One that holds a key on one line, whole or cut off, is masked there and nowhere else.
        masked("a.rs", "let key = \"-----BEGIN PRIVATE KEY-----\\nhunter2\\n\";\nlet ada = \"ada\";\nada();");
        masked("a.rs", "f(\"password = \\\"hunter2\\\"\\n\\\n   hunter2\");\nlet ada = \"ada\";\nada();");
    }

    /// Whoever searches this crate still finds what stands in it.
    #[test]
    fn the_sources_of_this_crate_stay_readable() {
        /// More than the longest secret over several lines that a test here has in plain text.
        const SOME: usize = 12;
        let mut dirs: Vec<_> = ["src", "tests"].map(|dir| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(dir)).into();
        let mut hidden = Vec::new();
        while let Some(dir) = dirs.pop() {
            for path in std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()) {
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else { continue };
                let name = path.display().to_string();
                let parts = super::find(&FileKind::of(&name), &text);
                let in_a_part = |line: &std::ops::Range<usize>| parts.iter().any(|part| part.start < line.end && line.start < part.end);
                let lines: Vec<_> = super::lines(&text).iter().enumerate().filter(|(_, line)| in_a_part(line)).map(|(nth, _)| nth + 1).collect();
                if lines.len() > SOME {
                    hidden.push(format!("{name}: {} lines: {:?}", lines.len(), &lines[..SOME]));
                }
            }
        }
        assert!(hidden.is_empty(), "{hidden:#?}");
    }

    #[test]
    fn a_value_below_its_name_is_masked() {
        for (path, text) in [
            ("a.yaml", "ada:\n  password: |\n    hunter2\n\n    hunter2 more\n  user: ada"),
            ("a.yml", "api_key: >-  # ours\n  hunter2\nuser: ada"),
            ("a.yml", "token: !!str |2\n    hunter2\nuser: ada"),
            ("a.yaml", "password:\n  hunter2\n  hunter2\nuser: ada"),
            ("a.yaml", "- password:\n    \"hunter2: x\"\n- ada"),
            ("a.yaml", "password: # ours\n  # and a note\n  hunter2\nuser: ada"),
            ("a.yaml", "password: &p\n  hunter2\nuser: ada"),
            ("a.yaml", "password: hunter2\n  hunter2 more\nuser: ada"),
            ("a.yaml", "a:\n  token:\n  - hunter2\n  - \"hunter2\"\n  user: ada"),
            ("a.yaml", "- password: hunter2\n  user: ada\n- ada"),
            ("a.toml", "password = \"\"\"\nhunter2\nhunter2\"\"\"\nuser = \"ada\""),
            ("a.toml", "api_key = '''hunter2\nhunter2''' # ada"),
            ("a.toml", "token = [\n  \"hunter2\", # one ] of them\n  \"hunter2\",\n]\nuser = \"ada\""),
            ("a.json", "{\"password\":\n  \"hunter2\",\n \"user\": \"ada\"}"),
            ("a.json", "{\"token\": [\n  \"hunter2\"\n], \"user\": \"ada\"}"),
            ("key.properties", "storePassword=\\\n  hunter2\\\n  hunter2\nuser=ada"),
            ("notes.txt", "Password:\nhunter2\nand ada"),
            ("a.sh", "PASSWORD=\"hunter2\nhunter2\"\necho ada"),
            (".env", "ANYTHING=\"hunter2\nhunter2\"\n# ada"),
            ("a.tf", "db_password = <<-EOT\n  hunter2\n  hunter2\nEOT\nuser = \"ada\""),
            ("a.sh", "PASSWORD=$(cat <<'X'\nada\nX\n)\nAPI_KEY=<<X\nhunter2\nX\nada"),
            ("src/a.rs", "const API_KEY: &str =\n    \"hunter2\";\nlet ada = 1;"),
            ("src/a.rs", "let password = String::from(\n    \"hunter2\",\n);\nlet user = \"ada\";"),
            ("src/a.rs", "let token = r#\"hunter2\n\"hunter2\" \"#; let ada = 1;"),
            ("src/a.rs", "let token = [\n    \"hunter2\",\n    \"hunter2\",\n];\nlet user = \"ada\";"),
            ("src/a.rs", "let password =\n    // ours, by ada\n    \"hunter2\";\nlet user = \"ada\";"),
            ("src/a.rs", "// let password =\n//     \"hunter2\";\nlet user = \"ada\";"),
            // Prose with half a pair of quotes: what follows is no part of it.
            ("src/a.rs", "/// A hit for `password = \"h` says how it begins.\nlet ada = 1;\nlet b = \"ada\";"),
            // A text in a text, which ends on its line.
            ("src/a.rs", "let test = (\"a.toml\", \"token = [\\n  \\\"hunter2\\\"\");\nlet b = \"ada\";"),
            ("src/a.rs", "let body = r#\"{\"password\":\n  \"hunter2\", \"user\":\n  ada}\"#;"),
            ("A.java", "String password =\n    \"hunter2\" +\n    \"hunter2\";\nString user = \"ada\";"),
            ("A.java", "String password = \"hunter2\"\n    + \"hunter2\"\n    + \"hunter2\";\nString user = \"ada\";"),
            ("a.kt", "val apiKey = 1\nval api_key = \"\"\"\n  hunter2\n\"\"\"\nval user = \"ada\""),
            ("a.ts", "const password = `hunter2\n${hunter2}`;\nconst user = `ada`;"),
            ("a.js", "const password = 'hunter2'; // don't\nconst user = 'ada';"),
            ("a.ts", "login({ user: 'ada', password: 'hunter2' }, 'ada');"),
        ] {
            masked(path, text);
        }
    }

    #[test]
    fn a_value_beside_its_name_is_masked() {
        for (path, text) in [
            ("a.yaml", "env:\n  - name: DB_PASSWORD\n    value: hunter2\n  - name: USER\n    value: ada"),
            ("a.yaml", "env:\n- value: hunter2\n  name: \"DB_PASSWORD\"\n- name: USER\n  value: ada"),
            ("a.yaml", "- name: API_KEY\n  value: |\n    hunter2\n    hunter2\n- name: ada"),
            ("a.yaml", "- name: API_KEY\n  from:\n    value: ada\n\n  # ours\n  value: \"hunter2\"\nada: 1"),
            ("a.yaml", "env: [{name: API_KEY, value: hunter2}, {name: USER, value: ada}]"),
            ("a.json", "[{\"name\": \"API_KEY\", \"value\": \"hunter2\"}, {\"name\": \"USER\", \"value\": \"ada\"}]"),
            ("a.json", "{\"kty\": \"RSA\", \"kid\": \"ada\", \"d\": \"hunter2\",\n  \"p\": \"hunter2\"}"),
            ("a.json", "{\"user\":\"ada\",\"password\":\"hunter2\",\"city\":\"ada\"}"),
            ("a.json", "[{\n  \"value\": \"hunter2\",\n  \"name\": \"API_KEY\"\n}, {\n  \"value\": \"ada\",\n  \"name\": \"USER\"\n}]"),
        ] {
            masked(path, text);
        }
    }

    /// A disk that ignores case has one file for all the ways to write its name.
    #[test]
    fn the_case_of_a_name_changes_no_rule() {
        for (path, text) in [
            ("a.YAML", "password: |\n  hunter2\nuser: ada"),
            ("S.Xml", "<password>hunter2</password> ada"),
            (".ENV", "ANYTHING=hunter2\n# ada"),
            ("A.RS", "let password = \"hunter2\"; // ada"),
        ] {
            masked(path, text);
        }
    }

    #[test]
    fn a_value_in_an_element_of_its_own_is_masked() {
        for (path, text) in [
            ("a.plist", "<dict><key>api_key</key>\n  <string>hunter2</string>\n<key>user</key><string>ada</string></dict>"),
            ("a.plist", "<key>password</key><!-- ada --><data>\n  hunter2\n  hunter2\n</data><string>ada</string>"),
            ("a.plist", "<key>token</key><array>\n<string>hunter2</string>\n<string>hunter2</string>\n</array><string>ada</string>"),
            ("strings.xml", "<string name=\"api_key\" translatable=\"false\">hunter2</string>\n<string name=\"user\">ada</string>"),
            ("settings.xml", "<server><id>ada</id><password>hunter2</password></server>"),
            ("settings.xml", "<password><![CDATA[hunter2 <b>]]></password> ada"),
            ("settings.xml", "<!-- <password>hunter2</password> ada -->"),
            ("settings.xml", "<a><![CDATA[Don't <b]]></a><!-- can't --><password>hunter2</password> ada"),
            ("settings.xml", "<password value=\"hunter2\"/><user value=\"ada\"/>"),
            ("a.xml", "<RSAKeyValue><Modulus>hunter2</Modulus><D>hunter2</D></RSAKeyValue><a>ada</a>"),
            ("a.html", "<script>if (a<b && c) { /* don't */ }</script><password>hunter2</password> ada"),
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
            ("a.yaml", "secret:\n  # none\n  name: x\nsecrets:\n  - name: y\n    value: z\n"),
            ("a.yaml", "- name: password\n  in: query\n- name: user\n  value: ada\n"),
            ("a.json", "{\"password\":\n  {\"type\": \"string\"}}"),
            ("a.properties", "password=\nuser=ada\ntoken:\nuser=ada"),
            ("src/a.rs", "match event {\n    Event::Password =>\n        \"shown\",\n}\nuse crate::secret::Token;\nif password ==\n    \"\" {}"),
            ("src/a.rs", "fn sign_in(password: &'static str, token: &'a str) {\n    \"a\";\n}"),
            ("strings.xml", "<string name=\"forgot_password\">Forgot your password?</string>\n<input name=\"password\" type=\"password\"> <b>Sign in</b>"),
            ("a.plist", "<key>password</key><dict><key>type</key><string>text</string></dict>"),
        ] {
            assert_eq!(mask_file(path, text, &[]), text.trim_end_matches('\n'), "{path}");
        }
        assert_eq!(mask_file(".env", "TOKEN=\nUSER=ada\n", &[]), "TOKEN=\nUSER=[REDACTED]");
    }

    /// Each element used to look for the end of the next one, to the end of the file: eight times the text took sixty-four
    /// times as long. Compared with itself, because a number of seconds says more about what else the machine does.
    #[test]
    fn a_long_file_takes_a_short_time() {
        let read = |path: &str, text: &str| {
            let started = std::time::Instant::now();
            assert!(super::find(&FileKind::of(path), text).is_empty(), "{path}");
            assert!(!mask_file(path, text, &[]).is_empty(), "{path}");
            started.elapsed()
        };
        for (path, one) in [
            ("a.xml", "<row a='1' b=\"2\"/>\n"),
            ("a.xml", "<a b=\"<"),
            ("a.json", "{\"name\": \"a\"},\n"),
            ("a.yaml", "- name: a\n  value: b\n"),
            ("a.rs", "let a = [\n"),
            // All on one line, as a tool writes it, and with half a pair of quotes at every step.
            ("a.js", "a={b:\"c\"};"),
            ("a.js", "token:'"),
            // A list that nobody closes.
            ("a.rs", "password=[\n"),
        ] {
            let long = one.repeat(1_000_000 / one.len());
            let short = &long[..one.len() * (125_000 / one.len())];
            // The quickest of some tries: what else runs on the machine can only make one slower.
            let quickest = |text: &str, tries: usize| (0..tries).map(|_| read(path, text)).min().unwrap().as_secs_f64();
            let judged = |tries: usize| {
                let (whole, eighth) = (quickest(&long, tries), quickest(short, tries).max(1e-4));
                (whole < 10.0 && whole < 24.0 * eighth, format!("{whole:.2} s for 1 MB and {eighth:.3} s for an eighth of it"))
            };
            let (mut good, mut took) = judged(1);
            if !good {
                (good, took) = judged(3);
            }
            assert!(good, "{path} {one:?}: {took}");
        }
        // A line as long as is shown, with a value at every step.
        let long = "token:\"hunter2\",".repeat(3_000);
        masked("a.js", &long);
        assert!(!mask_file("a.js", &long.repeat(20), &[]).contains("hunter2"));
    }

    #[test]
    fn any_text_is_read_to_its_end() {
        // Cut off at each place, also between two bytes that belong together.
        for (path, text) in [
            ("a.xml", "<a b='é\" c=\"é'><key>é</key><!-- <password>é</password>é"),
            ("a.yaml", "password: |\n  é\né: \"é\npassword: 'é\n"),
            ("a.yaml", "- name: \"é_TOKEN\"\n  value: [é,\n  'é\n- {name: é_TOKEN, value: é}"),
            ("a.toml", "token = [\n'é', \"é\n]é]"),
            ("a.rs", "let password = r#\"é\"#;\nlet token =\n r##\"é\"#é\"é\n`é"),
            ("a.js", "let token = 'é\né'\n+ `é"),
            ("a.txt", "-----BEGIN PRIVATE KEY-----é\né\n-----END é"),
            (".env", "É=\"é\né"),
        ] {
            for (at, _) in text.char_indices() {
                for part in [&text[..at], &text[at..]] {
                    assert_eq!(mask_file(path, part, &[]).split('\n').count(), part.lines().count().max(1), "{path}: {part:?}");
                }
            }
        }
    }
}
