//! Finding and hiding credentials in text that leaves the app: the `Debug` text of a store in a snapshot,
//! a log in a report. [`Redacted`](crate::Redacted) is the better way, since it knows; this guesses by name
//! and shape, for what nobody wrapped.

use crate::redact::REDACTION_PLACEHOLDER;

/// Ends of names whose value is a credential, as a flag, a variable or a query parameter. Without the signs between
/// the words: `apikey` is `API_KEY`, `api-key`, `api.key` and `GMSApiKey`.
const SECRET_NAMES: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "passphrase",
    "storepass",
    "keypass",
    "apikey",
    "accesskey",
    "accountkey",
    "authkey",
    "encryptionkey",
    "jwtkey",
    "masterkey",
    "privatekey",
    "requirepass",
    "secretkey",
    "secretkeybase",
    "signingkey",
];

/// The short forms in variables and flags. In another case they are ordinary names: `render_pass`, and the `PWD` of
/// a shell is a directory.
const SHORT_NAMES: &[&str] = &["_PASS", "-pass", "_PWD", "_pwd", "-pwd", "Pwd"];

/// Whether the value of a flag, variable or field with this name is a credential.
#[must_use]
pub fn names_a_secret(name: &str) -> bool {
    let ends_with = |secret: &str| {
        let mut letters = name.bytes().rev().filter(|b| !matches!(b, b'_' | b'-' | b'.'));
        secret.bytes().rev().all(|wanted| letters.next().is_some_and(|b| b.eq_ignore_ascii_case(&wanted)))
    };
    SHORT_NAMES.iter().any(|short| name.ends_with(short)) || SECRET_NAMES.iter().any(|secret| ends_with(secret))
}

/// An address as a log may have it: without the query and the fragment, where a ticket can be, and without the
/// user and password that can stand before the host.
///
/// ```
/// use scion_core::secrets::public_url;
/// assert_eq!(public_url("https://ada:pw@api.example.com/me?ticket=s3cret#top"), "https://api.example.com/me");
/// ```
#[must_use]
pub fn public_url(url: &str) -> String {
    let address = url.split(['?', '#']).next().unwrap_or_default();
    let (scheme, rest) = address.split_once("://").map_or(("", address), |(scheme, rest)| (scheme, rest));
    let host_at = rest[..rest.find('/').unwrap_or(rest.len())].rfind('@').map_or(0, |at| at + 1);
    let separator = if scheme.is_empty() { "" } else { "://" };
    format!("{scheme}{separator}{}", &rest[host_at..])
}

/// Whether the text after `password:` is a value, not punctuation, a placeholder or an OS error.
fn starts_with_a_value(rest: &str) -> bool {
    let literal = ["null", "true", "false"].iter().any(|word| {
        rest.strip_prefix(word)
            .is_some_and(|after| !after.starts_with(|c: char| c.is_alphanumeric()))
    });
    // A reference is no value: `${{ secrets.TOKEN }}`, `$(pass show x)`, `{{ token }}`.
    let other = [
        "${",
        "$(",
        "{{",
        "//",
        "\\n",
        "\\r",
        "\\t",
        "No such file",
        "No space left",
        "Permission denied",
        "Operation not permitted",
    ];
    !rest.is_empty()
        && !rest.starts_with(|c: char| c.is_whitespace() || matches!(c, ':' | '<' | '`'))
        && !literal
        && !other.iter().any(|text| rest.starts_with(text))
}

/// Starts of tokens that are recognisable without a label. `eyJ` is a JSON Web Token.
const TOKEN_PREFIXES: &[&str] = &[
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "AKIA",
    "eyJ",
];

/// The same for tokens that may contain dashes.
const DASHED_TOKEN_PREFIXES: &[&str] = &[
    "sk-", "sk_live_", "rk_live_", "xoxa-", "xoxb-", "xoxp-", "xoxr-", "xoxs-", "xapp-", "glpat-", "AIza", "ASIA", "npm_", "hf_",
    "AGE-SECRET-KEY-",
];

/// How a key or a certificate begins in Base64: as PEM that was encoded once more, and as the DER inside of it.
const KEY_PREFIXES: &[&str] = &["LS0tLS1CRUdJTi", "MII", "MIG", "MHcC", "MC4C"];

/// Where `body` holds a token that needs no label to be recognised.
#[must_use]
pub fn bare_tokens(body: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for prefix in DASHED_TOKEN_PREFIXES {
        let mut scanned = 0;
        for (at, _) in body.match_indices(prefix) {
            // `task-…` contains `sk-…`.
            let inside = body[..at].ends_with(|c: char| c.is_ascii_alphanumeric());
            if at < scanned || inside {
                continue;
            }
            let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
            let len = body[at..].find(|c| !part(c)).unwrap_or(body.len() - at);
            scanned = at + len;
            if len >= 20 && body[at..scanned].contains(|c: char| c.is_ascii_digit()) {
                spans.push((at, scanned));
            }
        }
    }
    for prefix in KEY_PREFIXES {
        let mut scanned = 0;
        for (at, _) in body.match_indices(prefix) {
            let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=');
            if at < scanned || body[..at].ends_with(part) && !body[..at].ends_with('=') {
                continue;
            }
            scanned = at + body[at..].find(|c| !part(c)).unwrap_or(body.len() - at);
            // The shortest key there is has 64 characters, and nobody says `MII` with that many.
            if scanned - at >= 40 {
                spans.push((at, scanned));
            }
        }
    }
    for prefix in TOKEN_PREFIXES {
        let jwt = *prefix == "eyJ";
        let mut scanned = 0;
        for (at, _) in body.match_indices(prefix) {
            if at < scanned {
                continue;
            }
            let part =
                |c: char| c.is_ascii_alphanumeric() || c == '_' || (jwt && matches!(c, '-' | '.'));
            let len = body[at..].find(|c| !part(c)).unwrap_or(body.len() - at);
            scanned = at + len;
            if len >= 20 && (!jwt || body[at..scanned].matches('.').count() >= 2) {
                spans.push((at, scanned));
            }
        }
    }
    spans
}

/// Masks what stands between the first and last line of a PEM private key. Escapes and quotes stay,
/// so that JSON around the key still parses. A key that is cut off ends with its last unbroken line.
fn mask_private_keys(input: &str) -> String {
    const LABEL: &str = "PRIVATE KEY";
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut closed = true;
    while let Some(at) = rest.find(LABEL) {
        let (before, after) = rest.split_at(at);
        let begins = before.rfind("-----BEGIN ").is_some_and(|b| {
            before[b + 11..]
                .chars()
                .all(|c| c.is_ascii_uppercase() || c == ' ')
        });
        let tail = &after[LABEL.len()..];
        let key = tail
            .strip_prefix(" BLOCK")
            .unwrap_or(tail)
            .strip_prefix("-----")
            .filter(|_| begins);
        let Some(key) = key else {
            out.push_str(before);
            out.push_str(LABEL);
            rest = tail;
            continue;
        };
        out.push_str(&rest[..rest.len() - key.len()]);
        let end = if closed { key.find("-----END") } else { None };
        closed = end.is_some();
        let end = end.unwrap_or_else(|| {
            let mut len = 0;
            for line in key.split_inclusive('\n') {
                let text = line.trim();
                if text.contains(char::is_whitespace) || (text.is_empty() && len > 0) {
                    break;
                }
                len += line.len();
            }
            len
        });
        let mut escaped = false;
        for c in key[..end].chars() {
            let keep = escaped || c.is_whitespace() || matches!(c, '"' | '\\');
            out.push(if keep { c } else { '*' });
            escaped = c == '\\' && !escaped;
        }
        rest = &key[end..];
    }
    out.push_str(rest);
    out
}

/// The length of the quoted value that `text` starts with, if it ends on the same line.
fn quoted_len(text: &str) -> Option<usize> {
    let slashes = text.len() - text.trim_start_matches('\\').len();
    let quote = text[slashes..].chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let start = slashes + 1;
    // Not line by line: a file can be one line, with a value at every step of the way.
    text.char_indices().take_while(|(_, c)| *c != '\n').find_map(|(at, c)| {
        let before = text.get(start..at)?;
        let escapes = before.len() - before.trim_end_matches('\\').len();
        (c == quote && escapes == slashes).then_some(at)
    })
}

/// Replaces credentials with asterisks, one per character so that the compiler's carets still line
/// up. Reports quote the log, and end up in terminals, files and an agent's context.
#[must_use]
pub fn mask_secrets(input: &str) -> String {
    let input = &mask_private_keys(input);
    let mut out = String::with_capacity(input.len());
    let mut before = "";
    let mut previous = "";
    let mut line_ended = false;
    let mut offset = 0;
    // The end of a quoted value, which can hold spaces and so go on in the next words.
    let mut quoted_until = 0;
    for word in input.split_inclusive(char::is_whitespace) {
        let body = word.trim_end();
        let rest = &input[offset..];
        let word_start = offset;
        offset += word.len();
        let bearer = previous
            .trim_start_matches(['"', '\''])
            .eq_ignore_ascii_case("bearer")
            && body.len() >= 16;
        let basic = previous
            .len()
            .checked_sub(5)
            .is_some_and(|at| previous.as_bytes()[at..].eq_ignore_ascii_case(b"basic"))
            && [before, previous]
                .iter()
                .any(|text| text.to_ascii_lowercase().contains("authorization"));
        // `--ks-pass env:KS_PASS` and `--ks-pass file:k.txt` name where the value is, not the value.
        let indirection = ["env:", "file:", "stdin"].iter().any(|p| body.starts_with(p));
        let flag =
            previous.starts_with('-') && names_a_secret(previous) && !body.starts_with(['<', '-']) && !indirection;
        let mut spans = bare_tokens(body);
        let quotes = ['"', '\'', '\\'];
        // `**Password:**` in Markdown.
        let labelled = !line_ended
            && previous
                .trim_end_matches('*')
                .strip_suffix(':')
                .is_some_and(|name| names_a_secret(name.trim_end_matches(quotes)))
            && starts_with_a_value(rest);
        if bearer || basic || flag || labelled {
            spans.push((0, body.len()));
        }
        for (at, _) in body.match_indices('=') {
            if names_a_secret(&body[..at]) && !body[at + 1..].starts_with(['=', '<']) {
                spans.push((at + 1, body.len()));
            }
        }
        for (at, _) in body.match_indices(':') {
            if names_a_secret(body[..at].trim_end_matches(quotes))
                && starts_with_a_value(&rest[at + 1..])
            {
                spans.push((at + 1, body.len()));
            }
        }
        for (at, _) in body.match_indices("://") {
            let start = at + 3;
            let authority = body[start..].split(['/', '?', '#', '"', '\'']).next().unwrap_or_default();
            if let Some((user, _)) = authority.rsplit_once('@').filter(|(user, _)| *user != "git") {
                spans.push((start, start + user.len()));
            }
        }
        let goes_on_until = quoted_until;
        // Up to here a value is known to go, with whatever quotes there are inside it.
        let mut closes = 0;
        for (start, end) in &mut spans {
            if let Some(len) = quoted_len(&rest[*start..]) {
                quoted_until = quoted_until.max(word_start + *start + len);
                // What stands behind its last quote is something else.
                *end = (*start + len).min(*end);
                closes = closes.max(*end);
            }
        }
        for (start, end) in &mut spans {
            // A value of nothing but quotes ends where it begins.
            *end = (*end).max(*start);
            *start += body[*start..*end].len() - body[*start..*end].trim_start_matches(['"', '\'', '`', '\\']).len();
        }
        spans.sort_unstable();
        let mut spans = spans.into_iter().peekable();
        let mut masking = 0;
        for (at, c) in word.char_indices() {
            while let Some((_, end)) = spans.next_if(|(start, _)| *start <= at) {
                masking = masking.max(end);
            }
            let quote = matches!(c, '"' | '\'' | '`' | '\\');
            if quote && at >= closes {
                masking = 0;
            }
            let in_quotes = word_start + at < goes_on_until && c != '\n';
            out.push(if (at < masking || in_quotes) && !quote { '*' } else { c });
        }
        // Alignment may put more than one space before a value.
        if !body.is_empty() || word.ends_with('\n') {
            before = previous;
            previous = body;
            line_ended = word.ends_with('\n');
        }
    }
    out
}

/// The length of the string literal that `text` starts with, or 1 when it does not end.
fn literal_len(text: &str) -> usize {
    let mut is_escaped = false;
    for (at, c) in text.char_indices().skip(1) {
        match c {
            '"' if !is_escaped => return at + 1,
            _ => is_escaped = c == '\\' && !is_escaped,
        }
    }
    1
}

/// The length of what `text` starts with: a string or character literal, whose brackets and quotes mean
/// nothing, or one character.
fn token_len(text: &str) -> usize {
    match text.chars().next() {
        Some('"') => literal_len(text),
        Some('\'') => {
            let inner = &text[1..];
            let len = match inner.strip_prefix('\\') {
                // `'\''`, `'\u{301}'`
                Some(escaped) => 1 + escaped.char_indices().skip(1).find(|(_, c)| *c == '\'').map_or(0, |(at, _)| at),
                None => inner.chars().next().map_or(0, char::len_utf8),
            };
            if inner[len..].starts_with('\'') { len + 2 } else { 1 }
        }
        Some(c) => c.len_utf8(),
        None => 0,
    }
}

/// The length of the `Debug` value that `text` starts with. It ends before the bracket that closes what
/// holds it, and before a comma if `one_of_several`.
fn value_len(text: &str, one_of_several: bool) -> usize {
    let (mut at, mut depth) = (0, 0usize);
    while let Some(c) = text[at..].chars().next() {
        match c {
            ')' | ']' | '}' if depth == 0 => break,
            ',' if depth == 0 && one_of_several => break,
            ')' | ']' | '}' => depth -= 1,
            '(' | '[' | '{' => depth += 1,
            _ => {}
        }
        at += token_len(&text[at..]);
    }
    at
}

/// The `Debug` text of a header list with the names and without the values, any of which can be a session:
/// `[("Authorization", "..")]`.
fn mask_header_values(list: &str) -> String {
    let mut out = String::with_capacity(list.len());
    // Literals seen in the pair that is open.
    let mut in_pair: Option<usize> = None;
    let mut at = 0;
    while let Some(c) = list[at..].chars().next() {
        let len = token_len(&list[at..]);
        match (c, in_pair) {
            ('"', Some(1)) => out.push_str(REDACTION_PLACEHOLDER),
            _ => out.push_str(&list[at..at + len]),
        }
        in_pair = match (c, in_pair) {
            ('(', _) => Some(0),
            (')', _) => None,
            ('"', Some(seen)) => Some(seen + 1),
            (_, seen) => seen,
        };
        at += len;
    }
    out
}

/// What a request or a response holds besides fields that are named after a secret: every header value, the
/// query of the address, and the body, which `Debug` prints as a list of bytes. `None` for another field.
fn mask_http_field(name: &str, value: &str) -> Option<String> {
    match name {
        "headers" => Some(mask_header_values(value)),
        "body" | "bytes" if value.starts_with('[') && value[1..].starts_with(|c: char| c.is_ascii_digit()) => {
            Some(REDACTION_PLACEHOLDER.to_string())
        }
        "url" if value.starts_with('"') => {
            let end = value.find(['?', '#'])?;
            Some(format!("{}?{REDACTION_PLACEHOLDER}\"", &value[..end]))
        }
        _ => None,
    }
}

/// A `Debug` text without the values that are named after a secret: a field (`password: ".."`), a map
/// key, what a variant or a newtype holds (`PasswordChanged(..)`), and every string inside a struct or
/// field with such a word in its name (`TokenArrived { raw: ".." }`). A request or a response keeps its
/// method, address and header names. [`Redacted`](crate::Redacted) hides such values at the source; this
/// is for the store that does not use it.
#[must_use]
pub fn mask_debug(text: &str) -> String {
    let text = mask_secrets(text);
    let is_short_secret = |name: &str| {
        let names = ["pin", "otp", "cvv", "cvc", "passcode", "authorization", "proxy-authorization", "cookie", "set-cookie"];
        names.iter().any(|word| name.eq_ignore_ascii_case(word))
    };
    // `PasswordChanged` and `SetToken` hold what is in them; `tokens: 12` is a count.
    let holds_a_secret = |name: &str| {
        let lower = name.to_lowercase();
        let words = ["password", "passcode", "passphrase", "secret", "token"];
        words.iter().any(|word| lower.contains(word)) || is_short_secret(name.trim_end_matches("Changed"))
    };
    let is_name = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    // Up to here every string is hidden.
    let mut strings_hidden = 0;
    while let Some(c) = text[at..].chars().next() {
        let len = match c {
            c if is_name(c) => text[at..].find(|c| !is_name(c)).unwrap_or(text.len() - at),
            _ => token_len(&text[at..]),
        };
        let word = &text[at..at + len];
        if at < strings_hidden && c == '"' && len > 2 && !text[at + len..].starts_with(": ") {
            out.push_str(REDACTION_PLACEHOLDER);
            at += len;
            continue;
        }
        out.push_str(word);
        at += len;
        let name = word.trim_matches('"');
        let is_field = text[at..].starts_with(": ") && (names_a_secret(name) || is_short_secret(name));
        let is_variant = text[at..].starts_with('(') && c != '"' && holds_a_secret(name);
        if text[at..].starts_with(": ") {
            let value = &text[at + 2..];
            let value = value[..value_len(value, true)].trim_end();
            if let Some(shown) = mask_http_field(name, value) {
                out.push_str(": ");
                out.push_str(&shown);
                at += 2 + value.len();
                continue;
            }
        }
        if is_field || is_variant {
            let start = at + if is_field { 2 } else { 1 };
            out.push_str(&text[at..start]);
            let value = &text[start..start + value_len(&text[start..], is_field)];
            let len = value.trim_end().len();
            if len > 0 {
                out.push_str(REDACTION_PLACEHOLDER);
            }
            at = start + len;
        } else if holds_a_secret(name) && (text[at..].starts_with(": ") || (text[at..].starts_with(" {") && c != '"')) {
            strings_hidden = strings_hidden.max(at + 2 + value_len(&text[at + 2..], true));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
            r#"(PasswordChanged { value: "hunter2" }, "ada")"#,
            r#"State { user: "ada", tokens: ["hunter2", "hunter2"], password_hash: "hunter2" }"#,
            // Neither character opens a literal or a bracket.
            r#"State { user: "ada", quote: '"', pin: "80085" }"#,
            r#"State { user: "ada", keys: ['(', '\'', '\u{301}'], pin: "80085" }"#,
            r#"State { user: "ada", note: "Bearer eyJhbGciOiJIUzI1NiJ9.hunter2.hunter2" }"#,
        ] {
            let shown = mask_debug(text);
            assert!(!shown.contains("hunter2") && !shown.contains("80085") && shown.contains("ada"), "{shown}");
        }
    }

    #[test]
    fn a_name_is_known_however_its_words_are_joined() {
        for name in [
            "token", "API_KEY", "api-key", "api.key", "apiKey", "GMSApiKey", "SECRET_KEY", "secretKey", "SigningKey", "JWT_KEY", "AccountKey",
            "SharedAccessKey", "-storepass", "DB_PASS", "--ks-pass", "SMTP_PWD", "Pwd", "x.y.token",
        ] {
            assert!(names_a_secret(name), "{name}");
        }
        for name in ["tokens", "render_pass", "PWD", "OLDPWD", "key", "public_key", "monkey", "keyboard", "", "_", "password_hint"] {
            assert!(!names_a_secret(name), "{name}");
        }
    }

    #[test]
    fn a_value_is_masked_and_what_stands_around_it_is_not() {
        for (text, wanted) in [
            (r#"{"user":"ada","password":"x\"y","city":"rome"}"#, r#"{"user":"ada","password":"*\"*","city":"rome"}"#),
            (r#"{"password":"","token":"x y","city":"rome"}"#, r#"{"password":"","token":"* *","city":"rome"}"#),
            (r#"{"a":"password","b":{"api.key":"x","c":["d"]}}"#, r#"{"a":"password","b":{"api.key":"*","c":["d"]}}"#),
            (r#"a:"b" password:"x yz" c:"d""#, r#"a:"b" password:"* **" c:"d""#),
            ("**Password:** hunter2, and more", "**Password:** ******** and more"),
            ("GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}", "GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}"),
        ] {
            assert_eq!(mask_secrets(text), wanted);
        }
    }

    #[test]
    fn a_key_in_base64_needs_no_name() {
        let der = format!("MIIEvQIBADANBgkq{}==", "hunter2+/".repeat(5));
        let pem = format!("LS0tLS1CRUdJTi{}", "hunter2".repeat(6));
        for text in [der.clone(), format!("k: {der}"), format!("K=\"{pem}\""), format!("tls.key: {pem} ada"), format!("AGE-SECRET-KEY-1{}", "HUNTER2".repeat(4))] {
            assert!(!mask_secrets(&text).to_lowercase().contains("hunter2"), "{text}");
        }
        for text in ["MIIEvQ is how a key begins", "sha256 MIDDLE", "c0ffee00c0ffee00c0ffee00c0ffee00c0ffee00c0ffee00"] {
            assert_eq!(mask_secrets(text), text);
        }
    }

    #[test]
    fn a_debug_text_without_a_secret_stays_as_it_is() {
        for text in [
            r#"Request { method: Get, url: "https://ada.example/me", headers: ["authorization"], body_len: 12, timeout: 30s }"#,
            r#"Note { body: "text", headers: [] }"#,
            r#"Counter { count: 3, tokens: 12, title: "Reset your password" }"#,
            r#"Form { is_password_shown: true, token_count: 3 }"#,
            "Theme { spinning: true, initial: 'é', it's: 'a }",
            "",
        ] {
            assert_eq!(mask_debug(text), text);
        }
        assert_eq!(mask_debug("S { password: [REDACTED] }"), "S { password: [REDACTED] }");
    }
}
