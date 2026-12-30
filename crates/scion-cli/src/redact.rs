//! Sensitivity redaction for diagnostic evidence before it is kept or sent anywhere.
//!
//! `redact` is deterministic: the same text gives the same copy and the same counts. It never
//! changes the log it reads; the caller stores the copy together with a [`RedactionRecord`] so the
//! copy is recognisable as one, and the original stays where it was.
//!
//! Credentials are the job of `diagnose::mask_secrets`, which keeps the line length so that compiler
//! carets still line up. This module adds what a log can hold besides credentials: signing
//! credentials and identities, personal information, and home directories that name a person.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod over_lines;

use std::collections::{BTreeMap, HashMap, HashSet};

use scion_core::REDACTION_PLACEHOLDER;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::diagnose::{bare_tokens, mask_secrets, names_a_secret};

/// Identifies this set of rules. Changes when a rule is added, removed or changed.
pub const RULES: &str = "scion-redact-1";

/// What `redact` counted, by category.
pub const CATEGORIES: &[&str] =
    &["credentials", "signing_identities", "signing_arguments", "emails", "phone_numbers", "home_directories"];

/// Command-line flags, environment names and keys whose value is a signing credential or an account
/// identifier that names the developer. Matched as whole words, before ` `, `=` or `:`. Flags that end
/// in `-pass` or `password` are credentials and already masked by `mask_secrets`.
const SIGNING_LABELS: &[&str] = &[
    "--keychain-password",
    "--team-id",
    "--apple-id",
    "--issuer-id",
    "--key-id",
    "--api-key",
    "--api-issuer",
    "team_id",
    "apple_id",
    "issuer_id",
    "key_id",
    "APP_STORE_CONNECT_KEY_ID",
    "APP_STORE_CONNECT_ISSUER_ID",
    "APPLE_TEAM_ID",
];

/// Apple signing identity prefixes: `<prefix>: <name> (<team id>)`.
const IDENTITY_PREFIXES: &[&str] = &[
    "Apple Development",
    "Apple Distribution",
    "iPhone Developer",
    "iPhone Distribution",
    "Developer ID Application",
    "Developer ID Installer",
    "Mac Developer",
    "3rd Party Mac Developer Application",
    "3rd Party Mac Developer Installer",
];

/// Local parts of addresses that are roles, not people.
const ROLE_ADDRESSES: &[&str] = &["git", "noreply", "no-reply", "root"];

/// A redacted copy and what was taken out of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Redaction {
    /// The copy.
    pub text: String,
    /// How many items of each category were redacted. Categories with zero are absent.
    pub counts: BTreeMap<String, usize>,
}

impl Redaction {
    /// Whether anything was redacted.
    #[must_use]
    pub fn changed(&self) -> bool {
        !self.counts.is_empty()
    }

    /// `2 credentials, 1 email`, or an empty string.
    #[must_use]
    pub fn summary(&self) -> String {
        let parts: Vec<String> = self
            .counts
            .iter()
            .map(|(category, n)| {
                format!("{n} {}", if *n == 1 { singular(category) } else { category.replace('_', " ") })
            })
            .collect();
        parts.join(", ")
    }

    fn add(&mut self, category: &str, n: usize) {
        if n > 0 {
            *self.counts.entry(category.to_string()).or_default() += n;
        }
    }
}

fn singular(category: &str) -> String {
    match category {
        "credentials" => "credential".to_string(),
        "signing_identities" => "signing identity".to_string(),
        "signing_arguments" => "signing argument".to_string(),
        "emails" => "email".to_string(),
        "phone_numbers" => "phone number".to_string(),
        "home_directories" => "home directory".to_string(),
        other => other.replace('_', " "),
    }
}

/// Stored beside a redacted copy, so nobody takes the copy for the original.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedactionRecord {
    /// [`RULES`] at the time of writing.
    pub rules: String,
    /// What was taken out, by category.
    pub counts: BTreeMap<String, usize>,
    /// SHA-256 of the unredacted input the copy was made from, when the caller had it whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sha256: Option<String>,
    /// Where the original is. It was not changed.
    pub original: String,
}

impl RedactionRecord {
    /// A record for a copy made from `original`, described in words (a path or `stdin`).
    #[must_use]
    pub fn new(redaction: &Redaction, source_sha256: Option<String>, original: &str) -> Self {
        Self {
            rules: RULES.to_string(),
            counts: redaction.counts.clone(),
            source_sha256,
            original: format!("{original}, unchanged"),
        }
    }
}

/// Redacts `input`. Credentials first (same length), then signing identities and arguments, then
/// addresses, phone numbers and home directories.
#[must_use]
pub fn redact(input: &str) -> Redaction {
    let mut out = Redaction::default();
    let masked = mask_secrets(input);
    out.add("credentials", new_runs(input, &masked));
    let (text, n) = mask_identities(&masked);
    out.add("signing_identities", n);
    let (text, n) = mask_labelled(&text);
    out.add("signing_arguments", n);
    let (text, n) = mask_emails(&text);
    out.add("emails", n);
    let (text, n) = mask_phones(&text);
    out.add("phone_numbers", n);
    let (text, n) = mask_homes(&text);
    out.add("home_directories", n);
    out.text = text;
    out
}

/// Runs of `*` in `after` that are not `*` in `before`. Both have the same length.
fn new_runs(before: &str, after: &str) -> usize {
    let mut runs = 0;
    let mut inside = false;
    for (b, a) in before.chars().zip(after.chars()) {
        let masked = a == '*' && b != '*';
        if masked && !inside {
            runs += 1;
        }
        inside = masked;
    }
    runs
}

fn stars(n: usize) -> String {
    "*".repeat(n)
}

/// `Apple Development: Jane Doe (ABCDE12345)` keeps the prefix only.
fn mask_identities(text: &str) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut n = 0;
    'scan: while !rest.is_empty() {
        for prefix in IDENTITY_PREFIXES {
            if let Some(after) = rest.strip_prefix(prefix).and_then(|r| r.strip_prefix(": ")) {
                // The name runs to the `(TEAMID)` on the same line.
                let line = after.lines().next().unwrap_or_default();
                if let Some(open) = line.find(" (") {
                    let team = &line[open + 2..];
                    let len =
                        team.find(')').filter(|l| *l == 10 && team[..10].bytes().all(|b| b.is_ascii_alphanumeric()));
                    if let Some(len) = len {
                        let whole = open + 2 + len;
                        out.push_str(prefix);
                        out.push_str(": ");
                        out.push_str(&stars(open));
                        out.push_str(" (");
                        out.push_str(&stars(len));
                        rest = &after[whole..];
                        n += 1;
                        continue 'scan;
                    }
                }
            }
        }
        let c = rest.chars().next().unwrap_or_default();
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    (out, n)
}

/// The word after a signing label, and the value in apksigner's `pass:<value>`.
fn mask_labelled(text: &str) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut n = 0;
    let mut previous = "";
    // Whether the line so far is a `security` keychain command, whose `-p`/`-P` is a password.
    let mut keychain_line = false;
    for word in text.split_inclusive(char::is_whitespace) {
        let body = word.trim_end();
        let space = &word[body.len()..];
        let mut masked: Option<String> = None;
        keychain_line |= body.contains("keychain") || body == "import" && previous == "security";
        let password_flag = keychain_line && matches!(previous, "-p" | "-P");
        let after_label = (SIGNING_LABELS.contains(&previous) || password_flag) && is_value(body);
        if after_label {
            masked = Some(stars(body.chars().count()));
        } else if let Some(at) = body.find(['=', ':']) {
            let (label, value) = (&body[..at], &body[at + 1..]);
            let label = label.trim_start_matches(['"', '\'', '-']);
            if SIGNING_LABELS.iter().any(|l| l.trim_start_matches('-') == label) && is_value(value) {
                masked = Some(format!("{}{}", &body[..=at], stars(value.chars().count())));
            }
        }
        if masked.is_none()
            && let Some(at) = body.find("pass:")
            && (at == 0 || !body.as_bytes()[at - 1].is_ascii_alphanumeric())
        {
            let value = &body[at + 5..];
            if is_value(value) {
                masked = Some(format!("{}{}", &body[..at + 5], stars(value.chars().count())));
            }
        }
        if let Some(m) = masked {
            n += 1;
            out.push_str(&m);
        } else {
            out.push_str(body);
        }
        out.push_str(space);
        if !body.is_empty() {
            previous = body;
        }
        if space.contains('\n') {
            keychain_line = false;
        }
    }
    (out, n)
}

/// A real value, not a placeholder, another flag, an indirection or nothing.
fn is_value(value: &str) -> bool {
    let value = value.trim_matches(['"', '\'']);
    !value.is_empty()
        && !value.starts_with(['<', '-', '$', '*', '['])
        && !value.starts_with("env:")
        && !value.starts_with("file:")
        && !value.starts_with("stdin")
        && value.chars().any(|c| c.is_alphanumeric())
}

/// `jane.doe@example.com` becomes `********@example.com`. Role addresses and package specs such as
/// `serde@1.0.0` are left alone.
fn mask_emails(text: &str) -> (String, usize) {
    let local = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-');
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut n = 0;
    for (at, _) in text.match_indices('@') {
        if at < copied {
            continue;
        }
        let start = text[..at].char_indices().rev().take_while(|(_, c)| local(*c)).last().map_or(at, |(i, _)| i);
        let domain_len = text[at + 1..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-')))
            .unwrap_or(text.len() - at - 1);
        let domain = &text[at + 1..at + 1 + domain_len].trim_end_matches('.');
        let tld = domain.rsplit('.').next().unwrap_or_default();
        let dotted = domain.contains('.') && tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic());
        let name = &text[start..at];
        let before_ok = start == 0 || !matches!(bytes[start - 1], b'/' | b':' | b'\\');
        if start < at && dotted && before_ok && !ROLE_ADDRESSES.contains(&name.to_ascii_lowercase().as_str()) {
            out.push_str(&text[copied..start]);
            out.push_str(&stars(name.chars().count()));
            copied = at;
            n += 1;
        }
    }
    out.push_str(&text[copied..]);
    (out, n)
}

/// International numbers (`+` and 10 to 15 digits, with spaces, dots, dashes or parentheses) and
/// North American `(ddd) ddd-dddd`. Digits become `*`, separators stay.
fn mask_phones(text: &str) -> (String, usize) {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut n = 0;
    let mut at = 0;
    while at < bytes.len() {
        if at < copied || !matches!(bytes[at], b'+' | b'(') || (at > 0 && bytes[at - 1].is_ascii_alphanumeric()) {
            at += 1;
            continue;
        }
        let mut end = at + 1;
        let mut digits = 0;
        let mut groups = 0;
        let mut in_group = false;
        while end < bytes.len() {
            match bytes[end] {
                b'0'..=b'9' => {
                    digits += 1;
                    if !in_group {
                        groups += 1;
                    }
                    in_group = true;
                }
                b' ' | b'-' | b'.' | b'(' | b')' => in_group = false,
                _ => break,
            }
            end += 1;
        }
        // Trim trailing separators.
        while end > at + 1 && !bytes[end - 1].is_ascii_digit() {
            end -= 1;
        }
        let span = &text[at..end];
        let international = bytes[at] == b'+' && (10..=15).contains(&digits) && groups <= 5 && !span.contains("..");
        let american =
            bytes[at] == b'(' && digits == 10 && span.len() == 14 && &span[4..6] == ") " && span.as_bytes()[9] == b'-';
        let after_ok = end >= bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if (international || american) && after_ok {
            out.push_str(&text[copied..at]);
            out.extend(span.chars().map(|c| if c.is_ascii_digit() { '*' } else { c }));
            copied = end;
            n += 1;
            at = end;
        } else {
            at += 1;
        }
    }
    out.push_str(&text[copied..]);
    (out, n)
}

/// `/Users/<name>/`, `/home/<name>/` and `C:\Users\<name>\` become `~/` (or `~\`).
fn mask_homes(text: &str) -> (String, usize) {
    let mut out = text.to_string();
    let mut n = 0;
    for (prefix, sep) in [("/Users/", '/'), ("/home/", '/'), (":\\Users\\", '\\')] {
        let mut from = 0;
        while let Some(found) = out[from..].find(prefix) {
            let start = from + found;
            let after = start + prefix.len();
            let Some(name_len) = out[after..].find(sep) else { break };
            let name = &out[after..after + name_len];
            let before_ok = start == 0 || sep == '\\' || !out.as_bytes()[start - 1].is_ascii_alphanumeric();
            let shared = matches!(name, "Shared" | "Public" | "Default");
            if !name.is_empty() && !name.contains(char::is_whitespace) && !shared && before_ok {
                // `C:\Users\x\` keeps the drive letter out: the prefix starts at the colon.
                let from_start = if sep == '\\' { start.saturating_sub(1) } else { start };
                out.replace_range(from_start..after + name_len, "~");
                from = from_start + 1;
                n += 1;
            } else {
                from = after;
            }
        }
    }
    (out, n)
}

// --- What an MCP answer may not hold ------------------------------------------------------------

/// Shortest value of an environment secret that is looked for. Hiding a shorter one, such as `android`,
/// would blank ordinary words.
const SHORTEST_KNOWN_SECRET: usize = 8;

/// The secrets this process was given: the value of each environment variable that is named after one,
/// and the text of the file that its `_FILE` form names.
pub(crate) fn environment_secrets() -> Vec<String> {
    let value_of = |(name, value): (String, String)| match name.strip_suffix("_FILE") {
        Some(name) if names_a_secret(name) => std::fs::read_to_string(value).ok(),
        None if names_a_secret(&name) => Some(value),
        _ => None,
    };
    // `vars` panics on a value that is not Unicode, which no password of ours is.
    let vars = std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)));
    let values = vars.filter_map(value_of).map(|value| value.trim().to_string());
    values.filter(|value| value.chars().count() >= SHORTEST_KNOWN_SECRET).collect()
}

/// Takes each of `secrets` out of every string in `value`.
pub(crate) fn hide_known(value: &mut Value, secrets: &[String]) {
    match value {
        Value::String(text) => {
            for secret in secrets {
                if text.contains(secret.as_str()) {
                    *text = text.replace(secret.as_str(), REDACTION_PLACEHOLDER);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| hide_known(item, secrets)),
        Value::Object(map) => map.values_mut().for_each(|item| hide_known(item, secrets)),
        _ => {}
    }
}

// A `Debug` text without the values that are named after a secret. The rules are the ones an app's own
// snapshots are masked with, so that what `scion mcp` shows of a store is what DevTools shows of it.
pub(crate) use scion_core::secrets::mask_debug;

/// File types that hold a key and nothing else.
const KEY_FILES: &[&str] = &["p8", "p12", "pfx", "pem", "key", "ppk", "jks", "keystore", "mobileprovision"];

/// Whether files with this extension hold only a key.
pub(crate) fn is_key_file(extension: &str) -> bool {
    KEY_FILES.iter().any(|key| extension.eq_ignore_ascii_case(key))
}

/// The name that `text` ends with, without quotes around it: `"password"`, `config["password"]`.
fn last_name(text: &str) -> &str {
    let text = text.trim_end().trim_end_matches(['"', '\'', ']']);
    text.rsplit(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))).next().unwrap_or_default()
}

/// The end of `text`, at most `len` bytes of it: a line can be a whole file long.
fn tail(text: &str, len: usize) -> &str {
    let start = (text.len().saturating_sub(len)..).find(|at| text.is_char_boundary(*at));
    &text[start.unwrap_or(text.len())..]
}

/// Ranges in the order in which they begin, asked for one place after another.
struct Cover<I: Iterator<Item = std::ops::Range<usize>>> {
    ranges: std::iter::Peekable<I>,
    to: usize,
}

impl<I: Iterator<Item = std::ops::Range<usize>>> Cover<I> {
    fn new(ranges: impl IntoIterator<IntoIter = I>) -> Self {
        Self { ranges: ranges.into_iter().peekable(), to: 0 }
    }

    /// Whether one of them holds `at`, which is not before the last place that was asked for.
    fn holds(&mut self, at: usize) -> bool {
        while let Some(range) = self.ranges.next_if(|range| range.start <= at) {
            self.to = self.to.max(range.end);
        }
        at < self.to
    }
}

/// Where the signs are in `line` that give a value to the name of a secret: `=`, `:`, the second of `:=`, and behind
/// a name in quotes the second of `=>`.
fn names_before_signs(line: &str) -> impl Iterator<Item = usize> {
    let signs = line.char_indices().filter(|(_, c)| matches!(c, '=' | ':'));
    signs.filter_map(|(at, sign)| {
        let (left, right) = (&line[..at], &line[at + 1..]);
        if sign == '=' && right.starts_with('>') {
            return (left.trim_end().ends_with(['"', '\'']) && names_a_secret(last_name(left))).then_some(at + 1);
        }
        let left = if sign == '=' { left.strip_suffix(':').unwrap_or(left) } else { left };
        let compares = right.starts_with(['=', '>']) || left.ends_with(['=', '!', '<', '>']);
        let in_a_path = sign == ':' && (right.starts_with(':') || left.ends_with(':'));
        // `API_KEY: &str`: the name stands before the type.
        let before_type = || tail(left, 200).rsplit_once(": ").map_or("", |(name, _)| name);
        let named = names_a_secret(last_name(left)) || (sign == '=' && names_a_secret(last_name(before_type())));
        (named && !compares && !in_a_path).then_some(at)
    })
}

/// The texts in quotes in `line` that a secret is given to without a sign: `keyPassword "…"` in Gradle,
/// `("API_KEY", "…")` in a call, and `"--password", "…"` in a list of arguments.
fn texts_after_names(line: &str) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    let (mut at, mut named, mut in_call) = (0, false, false);
    while let Some(start) = line[at..].find(['"', '\'']).map(|start| at + start) {
        let quote = if line[start..].starts_with('"') { '"' } else { '\'' };
        let len = over_lines::closing(&line[start + 1..], quote);
        if start + 1 + len == line.len() {
            break;
        }
        let (text, before) = (&line[start + 1..start + 1 + len], line[..start].trim_end());
        // Groovy calls without brackets: `resValue 'string', 'api_key', '…'`.
        let after_a_word = before.len() < start && before.ends_with(|c: char| c.is_alphanumeric());
        let by_a_word = after_a_word && names_a_secret(last_name(before));
        // What an app says has spaces: `field("password", "Enter your password")`.
        let by_a_text = named && !text.contains(char::is_whitespace);
        if by_a_word || by_a_text {
            found.push(start + 1..start + 1 + len);
        }
        at = start + len + 2;
        // A list of names, `["token", "secret"]`, gives nothing to any of them.
        in_call = before.ends_with('(') || after_a_word || in_call && before.ends_with(',');
        named = (in_call || text.starts_with('-')) && names_a_secret(text) && line[at..].trim_start().starts_with(',');
    }
    found
}

/// The word behind `-p` or `-P` where that is a password: `security unlock-keychain -p …`, `sshpass -p …`.
fn after_password_flags(line: &str) -> Option<std::ops::Range<usize>> {
    if !line.contains("keychain") && !line.contains("sshpass") {
        return None;
    }
    let flag = [" -p ", " -P "].iter().filter_map(|flag| line.find(flag)).min()? + 4;
    let start = line.len() - line[flag..].trim_start().len();
    let len = line[start..].find(char::is_whitespace).unwrap_or(line.len() - start);
    let is_value = !line[start..].trim_start_matches(['"', '\'']).starts_with('$');
    is_value.then_some(start..start + len)
}

/// Where the values stand that `line` gives to names of secrets with spaces around the sign: `password = ".."`,
/// `const API_KEY: &str = ".."`, `password : ..`. `mask_secrets` looks for the forms of a log, without them.
fn assigned_secrets(line: &str) -> Vec<std::ops::Range<usize>> {
    let value_after = |at: usize| {
        let (left, right) = (&line[..at], &line[at + 1..]);
        let (before, after) = (left.ends_with(char::is_whitespace), right.starts_with(char::is_whitespace));
        let spaced = if line[at..].starts_with(':') { before && after } else { before || after || left.ends_with([':', '=']) };
        let value = right.trim_start();
        let is_value = !value.is_empty() && !value.starts_with(['<', '$']);
        let start = line.len() - value.len();
        (spaced && is_value).then(|| start..start + assigned_len(value))
    };
    let given = names_before_signs(line).filter_map(value_after);
    let mut found: Vec<_> = given.chain(texts_after_names(line)).chain(after_password_flags(line)).collect();
    found.sort_by_key(|value| value.start);
    found
}

/// The length of the value that `text` starts with. A quoted one ends with its quote, if nothing is done with it
/// after that. Any other may hold spaces, and ends with the line.
fn assigned_len(text: &str) -> usize {
    let Some(quote) = text.chars().next().filter(|c| matches!(c, '"' | '\'')) else { return text.len() };
    let mut escaped = false;
    let end = text.char_indices().skip(1).find(|(_, c)| {
        let ends = *c == quote && !escaped;
        escaped = *c == '\\' && !escaped;
        ends
    });
    let ends_there = |rest: &str| rest.is_empty() || rest.starts_with(['#', ',', ';', '}', ']', ')', '/']);
    end.map(|(at, _)| at + 1).filter(|end| ends_there(text[*end..].trim_start())).unwrap_or(text.len())
}

/// `mask_secrets` for a line of a file, with every value that the line [assigns](assigned_secrets) to a secret
/// masked too. As there, one asterisk stands for one character.
fn mask_line_secrets(line: &str) -> String {
    let masked = mask_secrets(line);
    let values = assigned_secrets(line);
    if values.is_empty() {
        return masked;
    }
    let mut values = Cover::new(values);
    let pairs = line.char_indices().zip(masked.chars());
    pairs.map(|((at, c), hidden)| if !values.holds(at) || c.is_whitespace() || matches!(c, '"' | '\'') { hidden } else { '*' }).collect()
}

/// What the name of a file says about what stands in it. A disk may ignore case, so this does.
struct FileKind {
    /// An `.env` file, in which every value is taken for a secret.
    is_env: bool,
    /// A file that is made to hold credentials. Nothing of it is shown.
    is_vault: bool,
    extension: String,
}

impl FileKind {
    fn of(path: &str) -> Self {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
        let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_string()).unwrap_or_default();
        const VAULTS: &[&str] = &[
            ".netrc", "_netrc", ".npmrc", ".yarnrc", ".pypirc", ".pgpass", ".my.cnf", ".git-credentials", ".htpasswd", ".dockercfg", ".dockerconfigjson",
            "credentials", "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519",
        ];
        let is_vault = VAULTS.contains(&name.as_str()) || is_key_file(&extension);
        Self { is_env: name.starts_with(".env") || matches!(extension.as_str(), "env" | "tfvars"), is_vault, extension }
    }

    /// Whether it is a program. There a name and a type look like a label and its value.
    fn is_program(&self) -> bool {
        const PROGRAMS: &[&str] = &["rs", "java", "kt", "swift", "m", "h", "js", "ts", "css", "html"];
        PROGRAMS.contains(&self.extension.as_str())
    }

    fn is_yaml(&self) -> bool {
        matches!(self.extension.as_str(), "yaml" | "yml")
    }

    /// What can stand around a text in it. In most programs `'` stands around one character, or before a lifetime.
    fn quotes(&self) -> &'static [char] {
        let one = self.is_program() && !matches!(self.extension.as_str(), "js" | "ts" | "css" | "html");
        if one { &['"'] } else { &['"', '\'', '`'] }
    }
}

/// A line of a file of this `kind` without the credentials in it. In a program a name and a type look like a
/// label and its value (`token: &str`), so there only string literals and recognisable tokens are masked.
fn mask_file_line(kind: &FileKind, line: &str) -> String {
    if kind.is_vault && !line.trim().is_empty() {
        return REDACTION_PLACEHOLDER.to_string();
    }
    if kind.is_env {
        // A value that is commented out is no less one. A sentence is none.
        let is_name = |name: &str| !name.trim().contains(char::is_whitespace);
        let sign = line.find(['=', ':']).filter(|sign| !line.trim_start().starts_with('#') || is_name(line[..*sign].trim_start().trim_start_matches('#')));
        return match sign.filter(|sign| !line[sign + 1..].trim().is_empty()) {
            Some(sign) => format!("{}{REDACTION_PLACEHOLDER}", &line[..=sign]),
            // A comment can hold one too.
            None => mask_line_secrets(line),
        };
    }
    let masked = mask_line_secrets(line);
    if !kind.is_program() {
        return masked;
    }
    let tokens = bare_tokens(line);
    let (mut quote, mut escaped) = (None, false);
    let pairs = line.char_indices().zip(masked.chars());
    pairs
        .map(|((at, c), hidden)| {
            let in_literal = quote.is_some();
            if !escaped && quote.is_none_or(|quote| quote == c) && kind.quotes().contains(&c) {
                quote = if in_literal { None } else { Some(c) };
            }
            escaped = c == '\\' && !escaped;
            let is_token = tokens.iter().any(|(start, end)| (*start..*end).contains(&at));
            if in_literal || is_token { hidden } else { c }
        })
        .collect()
}

/// The lines of a file of this `kind` without `known` secrets and without those that [stand on several](over_lines).
fn lines_without_known<'a>(kind: &FileKind, text: &'a str, known: &'a [String]) -> impl Iterator<Item = String> + use<'a> {
    /// A longer line was written by a tool. It says nothing to a reader, and masking it takes long.
    const LONGEST: usize = 64 * 1024;
    let hidden = if kind.is_vault { Vec::new() } else { over_lines::find(kind, text) };
    over_lines::lines(text).into_iter().map(move |range| {
        let line = &text[range.clone()];
        if line.len() > LONGEST {
            return format!("[a line of {} bytes, not shown]", line.len());
        }
        let first = hidden.partition_point(|part| part.end <= range.start);
        let parts: Vec<_> = hidden[first..].iter().take_while(|part| part.start < range.end).collect();
        if parts.is_empty() {
            return known.iter().fold(line.to_string(), |shown, secret| shown.replace(secret.as_str(), REDACTION_PLACEHOLDER));
        }
        // With asterisks in it, a known secret would no longer be found.
        let known = known.iter().flat_map(|secret| line.match_indices(secret.as_str())).map(|(at, secret)| range.start + at..range.start + at + secret.len());
        let mut parts: Vec<_> = parts.into_iter().cloned().chain(known).collect();
        parts.sort_by_key(|part| part.start);
        let mut parts = Cover::new(parts);
        let shown = |(at, c): (usize, char)| if !parts.holds(range.start + at) || c.is_whitespace() || matches!(c, '"' | '\'') { c } else { '*' };
        line.char_indices().map(shown).collect()
    })
}

/// The text of the file `path` as an agent may see it: every line through [`mask_file_line`], and without
/// private keys, values that stand on several lines and `known` secrets.
pub(crate) fn mask_file(path: &str, text: &str, known: &[String]) -> String {
    let kind = FileKind::of(path);
    let lines = lines_without_known(&kind, text, known).map(|line| mask_file_line(&kind, &line));
    lines.collect::<Vec<_>>().join("\n")
}

/// The lines of [`mask_file`] that contain `query`, with their index. What decides is the masked line. Were it
/// the line in the file, a hit for `password = "h` would say that the password starts with an h.
pub(crate) fn find_in_file(path: &str, text: &str, known: &[String], query: &str) -> Vec<(usize, String)> {
    // Masking puts asterisks over a line, and other text only in `.env` files and in those that hold credentials
    // alone. So a line without the query has it after masking only if the query has an asterisk, and the slow part
    // can be left out.
    let kind = FileKind::of(path);
    let masking_adds_no_hit = !query.contains('*') && !kind.is_env && !kind.is_vault;
    let mut found = Vec::new();
    for (at, line) in lines_without_known(&kind, text, known).enumerate() {
        if masking_adds_no_hit && !line.contains(query) {
            continue;
        }
        let shown = mask_file_line(&kind, &line);
        if shown.contains(query) {
            found.push((at, shown));
        }
    }
    found
}

/// Whether [`mask_file`] would show more of a line of `old` once the file is `new`. What hides a line can be another
/// one, such as the first of a private key, and that one can be changed by somebody who does not know the secret.
pub(crate) fn uncovers(path: &str, old: &str, new: &str, known: &[String]) -> bool {
    let (was, is) = (mask_file(path, old, known), mask_file(path, new, known));
    let mut shown_as: HashMap<&str, HashSet<&str>> = HashMap::new();
    // A carriage return at the end belongs to the line or to its end, as what stands behind it changes.
    for (line, shown) in old.lines().zip(was.lines()) {
        shown_as.entry(line.trim_end_matches('\r')).or_default().insert(shown.trim_end_matches('\r'));
    }
    // What could be read of the same line anywhere before is no secret.
    let is_new = |line: &str, shown: &str| shown_as.get(line).is_some_and(|before| before.iter().all(|before| shows_more(line, before, shown)));
    new.lines().zip(is.lines()).any(|(line, shown)| is_new(line.trim_end_matches('\r'), shown.trim_end_matches('\r')))
}

/// Whether `shown` has a character of `line` that is hidden in `before`. Masking puts an asterisk in the place of
/// each. Where it put a word instead, any other text counts.
fn shows_more(line: &str, before: &str, shown: &str) -> bool {
    let len = |text: &str| text.chars().count();
    if before == shown || len(before) != len(line) || len(shown) != len(line) {
        return before != shown;
    }
    line.chars().zip(before.chars()).zip(shown.chars()).any(|((c, before), shown)| before != c && shown == c)
}

/// Takes the credentials and `known` secrets out of every string in `value`, as [`mask_file`] takes them out of a
/// file, and every string that is given to the name of one, also in a list.
pub(crate) fn mask_value(value: &mut Value, known: &[String]) {
    fn mask(value: &mut Value, known: &[String], named: bool) {
        match value {
            Value::String(text) if named => *text = REDACTION_PLACEHOLDER.to_string(),
            Value::String(text) => {
                let end = if text.ends_with('\n') { "\n" } else { "" };
                *text = mask_file("", text, known) + end;
            }
            Value::Array(items) => items.iter_mut().for_each(|item| mask(item, known, named)),
            Value::Object(map) => {
                // `{"name": "API_KEY", "value": ".."}`
                let given = ["name", "key", "id"].iter().any(|key| map.get(*key).and_then(Value::as_str).is_some_and(names_a_secret));
                map.iter_mut().for_each(|(key, item)| mask(item, known, named || names_a_secret(key) || given && key == "value"));
            }
            _ => {}
        }
    }
    mask(value, known, false);
    hide_known(value, known);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask_file_line(path: &str, line: &str) -> String {
        super::mask_file_line(&FileKind::of(path), line)
    }

    #[test]
    fn a_debug_text_keeps_no_value_named_after_a_secret() {
        for text in [
            r#"State { user: "ada", password: "hunter2" }"#,
            r#"State { user: "ada", password: Some("hunter2, \"hunter2\" )") }"#,
            r#"PasswordChanged("hunter2", "hunter2") ada"#,
            r#"Signed { by: "ada", access_token: Token { raw: "hunter2" } }"#,
            r#"{"user": "ada", "password": "hunter2"}"#,
            r#"State { user: "ada", pin: 80085, otp: "hunter2" }"#,
            r#"{"user": "ada", "Cookie": "hunter2"}"#,
            r#"Request { method: Get, url: "https://ada.example/me?ticket=hunter2", headers: [], body: [] }"#,
            r#"Request { url: "https://ada.example", headers: [("X-Own", "hunter2"), ("Accept", "hunter2)")], body: [80085, 8] }"#,
        ] {
            let shown = mask_debug(text);
            assert!(!shown.contains("hunter2") && !shown.contains("80085") && shown.contains("ada"), "{shown}");
        }
        for text in [
            // As `scion_net::Request` prints itself once it hides its values.
            r#"Request { method: Get, url: "https://ada.example/me", headers: ["authorization"], body_len: 12, timeout: 30s }"#,
            r#"Note { body: "text", headers: [] }"#,
            r#"Counter { count: 3, tokens: 12, title: "Reset your password" }"#,
            "Theme { spinning: true }",
            "",
        ] {
            assert_eq!(mask_debug(text), text);
        }
        assert_eq!(mask_debug("S { password: [REDACTED] }"), "S { password: [REDACTED] }");
    }

    #[test]
    fn a_line_of_a_program_loses_its_credentials_and_not_its_types() {
        let token = format!("ghp_{}", "hunter2".repeat(5));
        for (path, line) in [
            (".env", "ANYTHING=hunter2".to_string()),
            (".env", "ANYTHING: hunter2".to_string()),
            (".env", "# ANYTHING=hunter2".to_string()),
            ("prod.env", "export ANYTHING=hunter2".to_string()),
            ("prod.tfvars", "region = \"hunter2\"".to_string()),
            (".netrc", "machine x login ada password hunter2".to_string()),
            ("home/.npmrc", "//registry.example.com/:_auth=hunter2".to_string()),
            (".pgpass", "db:5432:app:ada:hunter2".to_string()),
            ("app/build.gradle", "        keyPassword \"hunter2\"".to_string()),
            ("app/build.gradle", "        storePassword 'hunter2'".to_string()),
            ("app/build.gradle", "buildConfigField(\"String\", \"API_KEY\", \"hunter2\")".to_string()),
            ("app/build.gradle", "buildConfigField 'String', 'API_KEY', '\"hunter2\"'".to_string()),
            ("A.kt", "buildConfigField(\"String\", \"API_KEY\", \"\\\"hunter2\\\"\")".to_string()),
            ("ci.sh", "security unlock-keychain -p hunter2 login.keychain".to_string()),
            ("ci.sh", "sshpass -p 'hunter2' ssh x".to_string()),
            ("compose.yml", "  SECRET_KEY_BASE: hunter2".to_string()),
            ("a.py", "config[\"password\"] = \"hunter2\"".to_string()),
            ("a.py", "password := \"hunter2\"".to_string()),
            ("a.go", "\tapiKey := \"hunter2\"".to_string()),
            ("a.php", "    'password' => 'hunter2',".to_string()),
            ("a.php", "define('DB_PASSWORD', 'hunter2');".to_string()),
            ("a.rs", "unsafe { std::env::set_var(\"API_KEY\", \"hunter2\") };".to_string()),
            ("a.json", "[\"--password\", \"hunter2\"]".to_string()),
            ("a.config", "\"Server=db;User=ada;Pwd=hunter2;\"".to_string()),
            ("README.md", "**Password:** hunter2".to_string()),
            ("a.swift", "let secretKey = \"hunter2\"".to_string()),
            ("a.kt", "val apiKey: String = \"hunter2\"".to_string()),
            ("android/key.properties", "storePassword=hunter2".to_string()),
            ("src/a.rs", r#"let config = Config { password: "hunter2" };"#.to_string()),
            ("src/a.rs", format!("// {token}")),
            ("settings.toml", r#"password = "hunter2 \"hunter2" # the old one"#.to_string()),
            ("settings.toml", r#""api_key" = 'hunter2'"#.to_string()),
            ("key.properties", "storePassword = hunter2 hunter2".to_string()),
            ("settings.toml", r#"a = { token = "", password = "hunter2" }"#.to_string()),
            ("a.yaml", "password : hunter2".to_string()),
            ("src/a.rs", r#"let password = "hunter2";"#.to_string()),
            ("src/a.rs", r#"const API_KEY: &str = "hunter2";"#.to_string()),
            ("src/a.rs", r#"let token: String = String::from("hunter2");"#.to_string()),
            ("A.java", r#"private String keystorePassword = "hunter2";"#.to_string()),
        ] {
            let shown = mask_file_line(path, &line);
            assert!(!shown.contains("hunter2"), "{path}: {shown}");
        }
        for line in [
            "fn sign_in(password: &str, token: String) {",
            r#"cx.text_input(password).tag("password")"#,
            "let token = session.token();",
            r#"if password == "" { return }"#,
            r#"let tokens = ["a", "b"];"#,
            r#"let token = ""; let title = "Sign in";"#,
            r#"cx.text_field("password", "Enter your password")"#,
            r#"for name in ["token", "secret", "password"] {"#,
            r#""password" => "shown","#.trim_start_matches('"').trim_start_matches("password"),
            r#"Some(password) => "shown","#,
        ] {
            assert_eq!(mask_file_line("src/a.rs", line), line);
        }
    }

    /// What is searched is what is shown, whatever the shortcut in `find_in_file` leaves out.
    #[test]
    fn a_line_is_found_by_what_is_shown_of_it() {
        let known = ["correct-horse-battery".to_string()];
        let text = "a = 1\npassword = \"hunter2\"\nnote correct-horse-battery\nurl https://ada:hunter2@x.example/\n\
                    -----BEGIN PRIVATE KEY-----\nMIIhunter2\nhunter2==\n-----END PRIVATE KEY-----\nafter = hunter3";
        for path in ["a.toml", "a.rs", "a.txt", ".env", "x/.env.local"] {
            let shown = mask_file(path, text, &known);
            assert_eq!(shown.lines().count(), text.lines().count(), "{path}");
            assert!(!shown.contains("MII") && !shown.contains("correct-horse"), "{path}: {shown}");
            // In a program an address outside a literal is not looked at.
            assert!(path == "a.rs" || !shown.contains("hunter2"), "{path}: {shown}");
            for query in ["a", "password", "password = \"h", "hunter2", "MII", "*", "\"***", "REDACTED", "=[", "correct", "horse", "ada", "after", "KEY"] {
                let wanted: Vec<(usize, String)> =
                    shown.lines().enumerate().filter(|(_, line)| line.contains(query)).map(|(at, line)| (at, line.to_string())).collect();
                assert_eq!(find_in_file(path, text, &known, query), wanted, "{path}: {query}");
            }
        }
        // What stands after the value is not a part of it.
        let shown = mask_file_line("a.toml", r#"password = "hunter2" # rotate in May"#);
        assert_eq!(shown, r#"password = "*******" # rotate in May"#);
        // A program that only names the first line of a key goes on being a program.
        let code = "let first = \"-----BEGIN PRIVATE KEY-----\";\nlet next = first.len();";
        assert_eq!(mask_file("a.rs", code, &[]), code);
    }

    #[test]
    fn a_value_in_json_is_masked_as_a_line_of_a_file_is() {
        let mut value = serde_json::json!({
            "password": ["hunter2"], "api_key": {"v": "hunter2"}, "title": "ada",
            "env": [{"name": "API_KEY", "value": "hunter2"}, {"name": "USER", "value": "ada"}],
            "symptoms": ["password = \"hunter2\"", "ada <password>hunter2</password>\n", "-----BEGIN PRIVATE KEY-----\nhunter2\n-----END PRIVATE KEY-----"],
        });
        mask_value(&mut value, &[]);
        let shown = value.to_string();
        assert!(!shown.contains("hunter2") && shown.matches("ada").count() == 3, "{shown}");
        assert!(shown.contains("</password>\\n"), "a text keeps its last line break: {shown}");
    }

    #[test]
    fn a_change_uncovers_a_line_only_if_more_of_it_is_shown() {
        let uncovers = |old: &str, new: &str| super::uncovers("a.yaml", old, new, &[]);
        let block = "password: |\n  a b\nuser: x\n";
        assert!(uncovers(block, "note: |\n  a b\nuser: x\n"));
        assert!(!uncovers(block, "token: >\n  a b\nuser: x\n"));
        assert!(!uncovers(block, "password: |\n  a c\nuser: y\n"));
        // The same line could be read elsewhere.
        assert!(!uncovers("password: |\n  a b\nnote: |\n  a b\n", "note: |\n  a b\n"));
        // Masked in part before, and as a whole after it.
        let part = "note: |\n  ada token=hunter2\n";
        assert!(!uncovers(part, "secret: |\n  ada token=hunter2\n"));
        assert!(uncovers("secret: |\n  ada token=hunter2\n", part));
    }

    #[test]
    fn representative_sensitive_formats_are_redacted() {
        let cases: &[(&str, &str, &str)] = &[
            ("AKIAHUNTER2ABCDEFGH2 rejected", "credentials", "AKIA"),
            ("apksigner --ks-pass pass:hunter2 --key-pass pass:hunter2 app.apk", "credentials", "hunter2"),
            ("keytool -storepass hunter2 -keypass hunter2", "credentials", "hunter2"),
            ("apksigner --ks-pass pass:hunter2 --key-pass stdin app.apk", "credentials", "hunter2"),
            ("storePassword=hunter2\nkeyPassword=hunter2", "credentials", "hunter2"),
            ("xcrun altool --apple-id jane@example.com --team-id ABCDE12345", "signing_arguments", "ABCDE12345"),
            ("APP_STORE_CONNECT_KEY_ID=ABC123DEF4", "signing_arguments", "ABC123DEF4"),
            ("security unlock-keychain -p hunter2 login.keychain", "signing_arguments", "hunter2"),
            (
                "security import dist.p12 -k login.keychain -P hunter2 -T /usr/bin/codesign",
                "signing_arguments",
                "hunter2",
            ),
            ("identity \"Apple Development: Juan Dela Cruz (ABCDE12345)\"", "signing_identities", "Juan"),
            ("Developer ID Application: Example Co (Z9Y8X7W6V5)", "signing_identities", "Example Co"),
            ("author jane.doe+scion@example.co.uk failed", "emails", "jane.doe"),
            ("call +63 912 345 6789 now", "phone_numbers", "912"),
            ("tel (555) 123-4567", "phone_numbers", "555"),
            ("read /Users/janedoe/Desktop/app/src/main.rs:1:1", "home_directories", "janedoe"),
            ("read /home/janedoe/app/Cargo.toml", "home_directories", "janedoe"),
            ("read C:\\Users\\janedoe\\app\\Cargo.toml", "home_directories", "janedoe"),
        ];
        for (input, category, gone) in cases {
            let r = redact(input);
            assert!(r.counts.get(*category).is_some_and(|n| *n >= 1), "{input}: {:?}\n{}", r.counts, r.text);
            assert!(!r.text.contains(gone), "{input} -> {}", r.text);
        }
        assert_eq!(redact("read /Users/janedoe/Desktop/x").text, "read ~/Desktop/x");
        assert_eq!(redact("jane@example.com").text, "****@example.com");
        assert_eq!(redact("+63 912 345 6789").text, "+** *** *** ****");
    }

    #[test]
    fn ordinary_log_text_is_not_redacted() {
        for text in [
            "package `serde@1.0.219` is not in the lockfile",
            "git@github.com:org/repo.git",
            "ssh deploy@10.0.0.12:/srv/app",
            "sha256 c7381a55e32135f25d857383b23cb7f3bcb5be1a6e0f1321a6ffd1216b010719",
            "undefined: _ZN4core3fmt9Formatter9write_str17h0123456789abcdefE",
            "(at 0x7ffee4c0) finished in 1.52s on 2026-12-25T20:49:01Z",
            "version 1.2.3+20261225 built; 12 345 bytes; expected (3) got (4)",
            "--ks-pass env:KS_PASS --key-pass file:/tmp/k --team-id <id> --apple-id $APPLE_ID",
            "Apple Development: no identity found",
            "/Users/Shared/cache and /Users/ and C:\\Users\\Public\\x",
            "the keychain-password flag needs a value",
            "panicked at crates/scion-core/src/lib.rs:12:5",
            "ssh -p 2222 farm.local and adb -P 5037 devices",
        ] {
            let r = redact(text);
            assert_eq!(r.text, text, "{:?}", r.counts);
            assert!(!r.changed(), "{text}: {:?}", r.counts);
        }
    }

    #[test]
    fn redaction_is_deterministic_and_counted() {
        let input = "Authorization: Bearer hunter2hunter2hunter2hunter2\n--team-id ABCDE12345 jane@example.com +1 212 555 0100 /Users/jane/x";
        let a = redact(input);
        let b = redact(input);
        assert_eq!(a, b);
        assert_eq!(a.counts["credentials"], 1);
        assert_eq!(a.counts["signing_arguments"], 1);
        assert_eq!(a.counts["emails"], 1);
        assert_eq!(a.counts["phone_numbers"], 1);
        assert_eq!(a.counts["home_directories"], 1);
        assert_eq!(a.summary(), "1 credential, 1 email, 1 home directory, 1 phone number, 1 signing argument");
        assert!(a.text.ends_with("~/x"), "{}", a.text);
        let record = RedactionRecord::new(&a, Some("abc".to_string()), "fail.log");
        assert_eq!(record.rules, RULES);
        assert_eq!(record.original, "fail.log, unchanged");
        assert_eq!(record.counts, a.counts);
    }

    #[test]
    fn credentials_keep_their_length_so_carets_still_line_up() {
        let input = "  |  let t = \"ghp_hunter2hunter2hunter2hunter2hunter2\";\n  |            ^^^^";
        let r = redact(input);
        assert_eq!(r.text.len(), input.len());
        assert_eq!(r.counts["credentials"], 1);
    }
}
