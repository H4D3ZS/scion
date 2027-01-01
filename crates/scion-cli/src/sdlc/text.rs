//! The syntax of the files in `docs/sdlc/`: that of `scion.toml`, read strictly.

use std::collections::BTreeMap;

use crate::plugin::{parse_toml_scalar, parse_toml_string_array, strip_toml_comment, table_header};

/// The value of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Value {
    Text(String),
    List(Vec<String>),
}

/// The keys of a file or of one of its `[[tables]]`.
pub(super) type Keys = BTreeMap<String, Value>;

pub(super) fn text<'a>(keys: &'a Keys, key: &str) -> Option<&'a str> {
    match keys.get(key)? {
        Value::Text(text) => Some(text.as_str()).filter(|text| !text.trim().is_empty()),
        Value::List(_) => None,
    }
}

pub(super) fn list<'a>(keys: &'a Keys, key: &str) -> Vec<&'a str> {
    match keys.get(key) {
        Some(Value::List(list)) => list.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    }
}

/// What is wrong with the keys at `place`: every one of `must` is there, none is unknown, those in `lists` are lists, the
/// others one text, and nothing is empty. Read as if it were not there, any of these would switch off the rule it is for.
pub(super) fn misuses(place: &str, keys: &Keys, must: &[&str], may: &[&str], lists: &[&str]) -> Vec<String> {
    let mut wrong: Vec<String> = must.iter().filter(|key| !keys.contains_key(**key)).map(|key| format!("{place}needs `{key} = ...`")).collect();
    for (key, value) in keys {
        let key = key.as_str();
        match value {
            _ if !must.contains(&key) && !may.contains(&key) => {
                wrong.push(format!("{place}has no key `{key}`; there are {}", [must, may].concat().join(", ")));
            }
            Value::List(_) if !lists.contains(&key) => wrong.push(format!("{place}`{key}` is one text and not a list")),
            Value::Text(_) if lists.contains(&key) => wrong.push(format!("{place}`{key}` is a list: [\"...\"]")),
            // A title goes into lines and lists, and would write further ones there.
            Value::Text(text) if key != "text" && text.contains('\n') => wrong.push(format!("{place}`{key}` is one line")),
            Value::Text(text) if text.trim().is_empty() => wrong.push(format!("{place}`{key}` is empty: fill it in, or take the line out")),
            _ => {}
        }
    }
    wrong
}

/// Reads the syntax of `scion.toml`, and refuses every line it does not understand: a record that is half read
/// would be half checked. `Err` names the line.
pub(super) fn parse(source: &str) -> Result<(Keys, Vec<(String, Keys)>), String> {
    let (mut keys, mut tables) = (Keys::new(), Vec::<(String, Keys)>::new());
    let mut lines = source.lines().enumerate();
    while let Some((at, line)) = lines.next() {
        let wrong = |why: &str| format!("line {}: {why}", at + 1);
        let bare = strip_toml_comment(line).trim();
        if bare.is_empty() {
            continue;
        }
        if let Some(header) = table_header(line) {
            let name = header.strip_prefix('[').and_then(|name| name.strip_suffix(']'));
            let name = name.ok_or_else(|| wrong(&format!("write [[{header}]], with two brackets: there can be several")))?;
            tables.push((name.trim().to_string(), Keys::new()));
            continue;
        }
        let (key, value) = bare.split_once('=').ok_or_else(|| wrong("neither `key = value` nor [[table]]"))?;
        let (key, mut raw) = (key.trim().to_string(), value.trim().to_string());
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
            return Err(wrong(&format!("`{key}` is not a key")));
        }
        let value = if let Some(first) = line.split_once("\"\"\"").map(|(_, first)| first).filter(|_| raw.starts_with("\"\"\"")) {
            let mut text = first.trim_start().to_string();
            while !text.contains("\"\"\"") {
                let (_, next) = lines.next().ok_or_else(|| wrong("the text never ends: close it with \"\"\""))?;
                text.push('\n');
                text.push_str(next);
            }
            let (text, rest) = text.split_once("\"\"\"").unwrap_or((&text, ""));
            if !strip_toml_comment(rest).trim().is_empty() {
                return Err(wrong("there is something after the text"));
            }
            Value::Text(text.trim().to_string())
        } else if raw.starts_with('[') {
            while !raw.ends_with(']') {
                let (_, next) = lines.next().ok_or_else(|| wrong("the list never ends: close it with ]"))?;
                raw.push(' ');
                raw.push_str(strip_toml_comment(next).trim());
            }
            Value::List(parse_toml_string_array(&raw).map_err(|e| wrong(&e))?)
        } else {
            let is_one = !raw.starts_with('"') || ends_where_it_closes(&raw);
            let scalar = parse_toml_scalar(&raw).ok().filter(|_| is_one && !raw.is_empty());
            Value::Text(scalar.ok_or_else(|| wrong(&format!("`{key}` needs a value like \"text\", 3 or [\"a\", \"b\"]")))?)
        };
        let into = tables.last_mut().map_or(&mut keys, |(_, keys)| keys);
        if into.insert(key.clone(), value).is_some() {
            return Err(wrong(&format!("`{key}` is there twice")));
        }
    }
    Ok((keys, tables))
}

/// Whether the quote that ends `raw` is the one that closes the quote it starts with.
fn ends_where_it_closes(raw: &str) -> bool {
    let mut escaped = false;
    for (at, c) in raw.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return at + 1 == raw.len(),
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_is_not_understood_is_refused_and_named() {
        for (source, why) in [
            ("title: x", "line 1: neither"),
            ("\ntitle = x", "line 2: `title` needs a value"),
            ("title = \"a\" \"b\"", "line 1: `title` needs a value"),
            ("title = ", "line 1: `title` needs a value"),
            ("title = \"a\"\ntitle = \"b\"", "line 2: `title` is there twice"),
            ("[criteria]", "line 1: write [[criteria]]"),
            ("affects = [\"a\"", "line 1: the list never ends"),
            ("why = \"\"\"a\nb", "line 1: the text never ends"),
            ("Title = \"a\"", "line 1: `Title` is not a key"),
        ] {
            assert!(parse(source).unwrap_err().starts_with(why), "{source}: {:?}", parse(source));
        }
    }

    #[test]
    fn a_record_reads_as_it_was_written() {
        let source = "# why\ntitle = \"A \\\"b\\\" # c\" # d\nwhy = \"\"\"\nOne # two\nthree\"\"\"\norder = 3\naffects = [\n  \"a\", # x\n  \"b\",\n]\n\n\
                      [[criteria]]\nid = \"C1\"\n[[criteria]]\nid = 'C2'\n";
        let (keys, tables) = parse(source).unwrap();
        assert_eq!(text(&keys, "title"), Some("A \"b\" # c"));
        assert_eq!(text(&keys, "why"), Some("One # two\nthree"));
        assert_eq!((text(&keys, "order"), list(&keys, "affects")), (Some("3"), vec!["a", "b"]));
        assert_eq!(tables.iter().map(|(_, keys)| text(keys, "id").unwrap()).collect::<Vec<_>>(), ["C1", "C2"]);
    }
}
