//! `scion api`: search the framework's public API, show one item, and report what each platform
//! supports. Answers come from the index `build.rs` reads out of the framework source.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::OnceLock;

use serde_json::{Value, json};

use crate::api_index::{self, ApiItem, Capability, WIRED};

const USAGE: &str = "usage: scion api search <words> [--limit N] [--json]
       scion api show <item..> [--json]        item: tab_dock, NodeBuilder::on_tap, or a full path; several give a line each
       scion api platforms [name] [--json]     iOS / Android / Web support (name: event, sdk, haptics, ...)
       scion api dump                          the raw index (packaging)";

const DEFAULT_LIMIT: usize = 10;
/// Definitions of one name printed in full before `show` lists them instead.
const MAX_SHOWN: usize = 3;

/// Motion modifiers and their rows in the two tables of `docs/MOTION_PARITY.md`.
const MOTION_ROWS: &[(&str, &str, &str)] = &[
    ("entering", "Entrances", "Entering"),
    ("exiting", "Exits and ghost pool", "Exiting"),
    ("layout_transition", "FLIP layout transitions", "FLIP"),
    ("on_pan_motion", "Pan gestures", "Pan"),
    ("on_scroll_motion", "Scroll-linked motion", "Scroll-linked"),
];

/// The API of the framework sources this CLI was built from.
pub struct ApiIndex {
    /// Public items, by path.
    pub items: Vec<ApiItem>,
    /// Platform support, by area.
    pub capabilities: Vec<Capability>,
}

/// The embedded index. Empty only in a CLI packaged without one.
pub fn index() -> &'static ApiIndex {
    static INDEX: OnceLock<ApiIndex> = OnceLock::new();
    INDEX.get_or_init(|| {
        let (items, capabilities) = api_index::decode(include_str!(concat!(env!("OUT_DIR"), "/api-index.txt")));
        ApiIndex { items, capabilities }
    })
}

/// `cx.tab_bar()` and `NodeBuilder::on_press` as their parent (if any) and name.
fn split_symbol(symbol: &str) -> (Option<&str>, &str) {
    let symbol = symbol.trim().trim_start_matches('.');
    let symbol = symbol.split(['(', '<', '!']).next().unwrap_or(symbol).trim_end_matches("::");
    match symbol.rsplit_once("::").or_else(|| symbol.rsplit_once('.')) {
        Some((parent, name)) => (parent.rsplit("::").next(), name),
        None => (None, symbol),
    }
}

/// Items called exactly `symbol`: a full path, `Type::member`, or a bare name.
#[must_use]
pub fn resolve(symbol: &str) -> Vec<&'static ApiItem> {
    let items = &index().items;
    let symbol = symbol.trim().trim_end_matches("()");
    let exact: Vec<_> = items.iter().filter(|i| i.path == symbol).collect();
    if !exact.is_empty() {
        return exact;
    }
    let (parent, name) = split_symbol(symbol);
    let named: Vec<_> = items.iter().filter(|i| i.name() == name).collect();
    if symbol.contains("::") {
        let suffix = format!("::{symbol}");
        let (own, other): (Vec<_>, Vec<_>) = named.into_iter().partition(|i| i.path.ends_with(&suffix));
        if !own.is_empty() {
            return own;
        }
        // `NodeBuilder::entering` comes from a trait `NodeBuilder` implements.
        let parent = parent.unwrap_or_default().rsplit("::").next().unwrap_or_default();
        let from_trait = |i: &&ApiItem| {
            i.path.rsplit_once("::").is_some_and(|(owner, _)| {
                items.iter().any(|t| t.path == owner && t.implementors.split_whitespace().any(|name| name == parent))
            })
        };
        return other.into_iter().filter(from_trait).collect();
    }
    // `cx.vstack` names a method of whatever `cx` is.
    let methods = |i: &&ApiItem| parent.is_none() || i.kind == "method";
    let mut found: Vec<_> = named.into_iter().filter(methods).collect();
    // A function or type outranks the fields and variants that share its name.
    found.sort_by_key(|i| (matches!(i.kind.as_str(), "field" | "variant"), i.path.len()));
    found
}

/// Up to `limit` real API paths closest to `symbol`, best first. A symbol that exists comes back as
/// its own path, which answers a missing import.
///
/// Besides spelling, this matches doc comments, so a React Native or Flutter name leads to the
/// Scion item documented as its equivalent.
#[must_use]
pub fn nearest_names(symbol: &str, limit: usize) -> Vec<String> {
    let (parent, name) = split_symbol(symbol);
    let wanted = name.to_lowercase();
    if wanted.is_empty() {
        return Vec::new();
    }
    let wanted_words = words(name);
    let mut scored: Vec<(usize, usize, &str)> = Vec::new();
    for item in &index().items {
        let candidate = item.name().to_lowercase();
        let distance = edit_distance(&wanted, &candidate);
        let longest = wanted.chars().count().max(candidate.chars().count());
        let mut score = if distance * 5 <= longest * 2 { 100 - distance * 100 / longest } else { 0 };
        let shared = words(item.name()).iter().filter(|w| w.len() > 2 && wanted_words.contains(w)).count();
        if shared > 0 {
            score = score.max(30 + 40 * shared / wanted_words.len().max(1));
        }
        if name.len() > 3 && contains_word(&item.docs, name) {
            score = score.max(75);
        }
        if score == 0 {
            continue;
        }
        let owner = item.short_name().split("::").next().unwrap_or_default();
        if parent.is_some_and(|p| p.eq_ignore_ascii_case(owner)) {
            score += 20;
        }
        if matches!(item.kind.as_str(), "field" | "variant" | "module") {
            score = score.saturating_sub(15);
        }
        scored.push((score, item.path.len(), &item.path));
    }
    scored.sort_by_key(|(score, len, path)| (Reverse(*score), *len, *path));
    scored.into_iter().take(limit).map(|(_, _, path)| path.to_string()).collect()
}

/// `VirtualList` and `virtual_list` as `["virtual", "list"]`.
fn words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut fresh = true;
    let mut previous_lower = false;
    for c in name.chars() {
        if !c.is_alphanumeric() {
            fresh = true;
            continue;
        }
        if fresh || (c.is_uppercase() && previous_lower) {
            out.push(String::new());
        }
        fresh = false;
        previous_lower = !c.is_uppercase();
        if let Some(word) = out.last_mut() {
            word.extend(c.to_lowercase());
        }
    }
    out
}

pub(crate) fn contains_word(text: &str, word: &str) -> bool {
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '_');
    text.match_indices(word)
        .any(|(at, _)| edge(text[..at].chars().next_back()) && edge(text[at + word.len()..].chars().next()))
}

pub(crate) fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let substitute = diagonal + usize::from(x != *y);
            diagonal = row[j + 1];
            row[j + 1] = substitute.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// Items matching every word of `query`, best first.
#[must_use]
pub fn search(query: &str) -> Vec<&'static ApiItem> {
    let terms = words(query);
    if terms.is_empty() {
        return Vec::new();
    }
    let joined = terms.join("");
    let mut found: Vec<(usize, &ApiItem)> = Vec::new();
    for item in &index().items {
        let name = item.name().to_lowercase();
        let short = item.short_name().to_lowercase();
        let path = item.path.to_lowercase();
        let docs = item.docs.to_lowercase();
        let signature = item.signature.to_lowercase();
        let mut score = if name.replace('_', "") == joined { 200 } else { 0 };
        let mut all = true;
        for term in &terms {
            let exact = name == *term;
            // "tabs" finds `tab_dock`.
            let term = term.strip_suffix('s').filter(|stem| stem.len() > 2).unwrap_or(term);
            score += if exact {
                100
            } else if name.starts_with(term) {
                60
            } else if name.contains(term) {
                40
            } else if short.contains(term) {
                25
            } else if docs.contains(term) {
                10
            } else if path.contains(term) || signature.contains(term) {
                5
            } else {
                all = false;
                break;
            };
        }
        if !all {
            continue;
        }
        if matches!(item.kind.as_str(), "field" | "variant") {
            score /= 2;
        }
        found.push((score, item));
    }
    found.sort_by_key(|(score, item)| (Reverse(*score), item.path.len(), &item.path));
    found.into_iter().map(|(_, item)| item).collect()
}

/// Items matching at least half the words of `query`, those with the most words first. For a query
/// that [`search`] finds nothing for: an agent describes what it wants, and one odd word is enough.
fn search_some(query: &str) -> Vec<&'static ApiItem> {
    let terms = words(query);
    let mut hits: BTreeMap<&str, (usize, usize, &'static ApiItem)> = BTreeMap::new();
    for term in &terms {
        for (rank, item) in search(term).into_iter().enumerate() {
            let hit = hits.entry(&item.path).or_insert((0, 0, item));
            hit.0 += 1;
            hit.1 += rank;
        }
    }
    let mut found: Vec<_> = hits.into_values().filter(|(count, ..)| count * 2 >= terms.len()).collect();
    found.sort_by_key(|(count, ranks, item)| (Reverse(*count), *ranks, item.path.len()));
    found.into_iter().map(|(.., item)| item).collect()
}

/// Platform rows that apply to `item`: the events it binds, its SDK module, its motion rows.
#[must_use]
pub fn support(item: &ApiItem) -> Vec<&'static Capability> {
    let events: Vec<&str> = item.events.split_whitespace().collect();
    let module = item.file.strip_prefix("crates/scion-platform/src/sdk/").and_then(|f| f.strip_suffix(".rs"));
    let motion = MOTION_ROWS.iter().find(|row| item.kind == "method" && row.0 == item.name());
    index()
        .capabilities
        .iter()
        .filter(|c| match c.area.as_str() {
            "event" => events.contains(&c.name.as_str()),
            "sdk" => module == Some(c.name.as_str()),
            "motion" => motion.is_some_and(|row| row.1 == c.name),
            "motion-verified" => motion.is_some_and(|row| row.2 == c.name),
            _ => false,
        })
        .collect()
}

fn hosts(c: &Capability) -> [(&'static str, &str); 3] {
    [("iOS", &c.ios), ("Android", &c.android), ("Web", &c.web)]
}

/// Hosts that do not implement `c`.
pub(crate) fn gaps(c: &Capability) -> Vec<&'static str> {
    hosts(c).into_iter().filter(|(_, state)| *state != WIRED).map(|(host, _)| host).collect()
}

pub(crate) fn is_table(c: &Capability) -> bool {
    c.area.starts_with("motion")
}

fn support_line(c: &Capability) -> String {
    let states = hosts(c).map(|(host, state)| format!("{host}: {state}")).join("; ");
    format!("{} {}: {states}", c.area, c.name)
}

/// First sentence of the docs, short enough for one line.
pub(crate) fn summary(item: &ApiItem) -> String {
    let text = item.docs.split("\n\n").next().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let sentence = text.split_once(". ").map_or(text.as_str(), |(first, _)| first).trim_end_matches('.');
    if sentence.chars().count() <= 100 {
        return sentence.to_string();
    }
    sentence.chars().take(97).chain("...".chars()).collect()
}

fn no_index() -> String {
    "this CLI was packaged without an API index; install it from a framework checkout with \
     `cargo install --path crates/scion-cli`"
        .to_string()
}

fn miss(symbol: &str) -> String {
    let near = nearest_names(symbol, 5);
    let mut out = format!("no such API: `{symbol}`");
    // What to write, and then what is there: the one is for the common case, and the other for whoever meant something else.
    if let Some(right) = crate::contracts::instead_of(symbol) {
        let _ = write!(out, "\n{right}");
    }
    // It may be there and be no name of the API: a package that an app adds, or what a command makes.
    if let Some(made) = crate::task_context::made_with(symbol) {
        let _ = write!(out, "\n{made}");
        return out;
    }
    // The type is there and has no such member: it has others, and functions take it. `ToastQueue::mount` is `toast_host`.
    let owner = split_symbol(symbol).0.map(resolve).unwrap_or_default().into_iter().find(|i| matches!(i.kind.as_str(), "struct" | "enum" | "trait"));
    if let Some(owner) = owner {
        let _ = write!(out, "\n{} has: {}", owner.path, members(owner).join(" "));
        let takes = |i: &&ApiItem| i.kind == "fn" && i.path.starts_with("scion::prelude::") && contains_word(&i.signature, owner.name());
        let taking: Vec<&str> = index().items.iter().filter(takes).map(ApiItem::name).take(6).collect();
        if !taking.is_empty() {
            let _ = write!(out, "\nand is given to: {}", taking.join(" "));
        }
        return out;
    }
    if near.is_empty() {
        out.push_str("\nnothing close; try `scion api search <words>`");
    } else {
        out.push_str("\nnearest real names:");
        for path in near {
            let _ = write!(out, "\n  {path}");
        }
    }
    out
}

fn brief(item: &ApiItem) -> Value {
    json!({ "path": item.path, "kind": item.kind, "summary": summary(item) })
}

/// The `search` answer. A query nothing matches is an error naming the nearest items.
pub fn search_report(query: &str, limit: usize) -> Result<Value, String> {
    if index().items.is_empty() {
        return Err(no_index());
    }
    let mut found = search(query);
    let partial = found.is_empty();
    if partial && words(query).len() > 1 {
        found = search_some(query);
    }
    if found.is_empty() {
        return Err(miss(query));
    }
    let results: Vec<Value> = found.iter().take(limit).map(|i| brief(i)).collect();
    let mut report = json!({ "total": found.len(), "results": results });
    if let Some(made) = crate::task_context::made_with(query) {
        report["made_with"] = json!(made);
    }
    if partial {
        report["partial"] = json!("nothing matches every word; these match the most");
    }
    Ok(report)
}

/// The `show` answer: every definition of `symbol`, or an error naming the nearest items.
pub fn show_report(symbol: &str) -> Result<Value, String> {
    if index().items.is_empty() {
        return Err(no_index());
    }
    let found = resolve(symbol);
    if found.is_empty() {
        return Err(miss(symbol));
    }
    if found.len() > MAX_SHOWN {
        let matches: Vec<Value> = found.iter().take(DEFAULT_LIMIT).map(|i| brief(i)).collect();
        return Ok(json!({ "total": found.len(), "ambiguous": matches }));
    }
    Ok(json!({ "items": found.into_iter().map(details).collect::<Vec<_>>() }))
}

/// The `show` answer for several items: how each is written and what it does, on one line. Whole answers with their
/// examples are for one item at a time.
pub fn show_lines(symbols: &[&str]) -> Result<String, String> {
    if index().items.is_empty() {
        return Err(no_index());
    }
    let (mut out, mut unknown) = (String::new(), String::new());
    for symbol in symbols {
        let found = resolve(symbol);
        if found.is_empty() {
            let _ = writeln!(unknown, "{}", miss(symbol));
        }
        for item in found.iter().take(MAX_SHOWN) {
            // A variant is written as its enum has it, beside the others.
            let owner = item.path.rsplit_once("::").filter(|_| item.kind == "variant").map(|(owner, _)| owner);
            let shown = owner.and_then(|owner| index().items.iter().find(|i| i.path == owner)).unwrap_or(item);
            let line = crate::task_context::api_line(shown);
            if !out.contains(&line) {
                out.push_str(&line);
            }
        }
        if found.len() > MAX_SHOWN {
            let _ = writeln!(out, "// {} more are called `{symbol}`: `scion api show {symbol}`", found.len() - MAX_SHOWN);
        }
    }
    // What was found is worth reading beside what was not.
    if unknown.is_empty() { Ok(out) } else { Err(format!("{out}{}", unknown.trim_end())) }
}

fn details(item: &ApiItem) -> Value {
    let mut out = json!({
        "path": item.path,
        "kind": item.kind,
        "signature": item.signature,
        "docs": item.docs,
        "source": format!("{}:{}", item.file, item.line),
    });
    if !item.requires.is_empty() {
        out["requires"] = json!(item.requires);
    }
    if let Some(row) = crate::contracts::of(item) {
        out["measured"] = json!(crate::contracts::measured(row));
    }
    let support = support(item);
    if !support.is_empty() {
        out["platforms"] = support.iter().map(|c| json!(support_line(c))).collect();
    }
    let unsupported: Vec<String> = support
        .iter()
        .filter(|c| !is_table(c) && !gaps(c).is_empty())
        .map(|c| format!("{}: {}", c.name, gaps(c).join(", ")))
        .collect();
    if !unsupported.is_empty() {
        out["unsupported_on"] = json!(unsupported);
    }
    if !item.snippet.is_empty() {
        out["example"] = json!(item.snippet);
        out["example_source"] = json!(item.snippet_source);
    }
    let members = members(item);
    if !members.is_empty() {
        out["members"] = json!(members);
    }
    out
}

/// Names of a type's methods, fields and variants.
fn members(item: &ApiItem) -> Vec<&'static str> {
    let prefix = format!("{}::", item.path);
    index()
        .items
        .iter()
        .filter(|i| i.kind != "module" && i.path.strip_prefix(&prefix).is_some_and(|rest| !rest.contains("::")))
        .map(ApiItem::name)
        .collect()
}

/// `support_line`, and for an SDK module what it does: part of one can be on one platform only.
fn module_line(c: &Capability) -> String {
    let module = crate::sdk_modules::module(&c.name).filter(|_| c.area == "sdk");
    module.map_or_else(|| support_line(c), |module| format!("{}. {}", support_line(c), module.summary))
}

/// The `platforms` answer. Without `name`, only what some platform lacks; with one, the rows of
/// that area, module, event or op.
pub fn platforms_report(name: Option<&str>) -> Result<Value, String> {
    let all = &index().capabilities;
    if all.is_empty() {
        return Err(no_index());
    }
    let Some(name) = name else {
        let missing = |area: &str| -> Vec<String> {
            let mut groups: Vec<(Vec<&str>, Vec<&str>)> = Vec::new();
            for c in all.iter().filter(|c| c.area == area) {
                let gaps = gaps(c);
                match groups.iter_mut().find(|(hosts, _)| *hosts == gaps) {
                    Some((_, names)) => names.push(&c.name),
                    None => groups.push((gaps, vec![&c.name])),
                }
            }
            let line = |(gaps, names): (Vec<&str>, Vec<&str>)| {
                let state = if gaps.is_empty() { "everywhere".into() } else { format!("not on {}", gaps.join(", ")) };
                format!("{state}: {}", names.join(" "))
            };
            groups.into_iter().map(line).collect()
        };
        let unverified: Vec<&str> =
            all.iter().filter(|c| c.area == "motion-verified" && c.android == "not verified").map(|c| c.name.as_str()).collect();
        return Ok(json!({
            "meaning": "read from host source: code exists, not that a device ran it",
            "events": missing("event"),
            "sdk": missing("sdk"),
            "motion_unverified_on_android": unverified,
            "more": "scion api platforms <event|sdk|op|motion|motion-verified|NAME>",
        }));
    };
    let wanted = name.trim().replace('-', "_");
    let same = |s: &str| s.eq_ignore_ascii_case(&wanted) || s.eq_ignore_ascii_case(name.trim());
    let mut rows: Vec<&Capability> = all.iter().filter(|c| same(&c.area) || same(&c.name)).collect();
    // An API item: the rows behind it.
    if rows.is_empty() {
        let items = resolve(name);
        if !items.is_empty() {
            rows = items.iter().flat_map(|i| support(i)).collect();
            rows.dedup();
            if rows.is_empty() {
                return Err(format!(
                    "`{name}` is real, but it binds no event and uses no SDK module or motion row, so there is no per-platform fact about it"
                ));
            }
        }
    }
    if rows.is_empty() {
        let known: Vec<&str> = all.iter().filter(|c| matches!(c.area.as_str(), "event" | "sdk")).map(|c| c.name.as_str()).collect();
        return Err(format!("no capability named `{name}`\nareas: event sdk op motion motion-verified\nnames: {}", known.join(" ")));
    }
    Ok(json!({
        "meaning": format!("`{WIRED}`: host code exists, not that a device ran it"),
        "rows": rows.into_iter().map(module_line).collect::<Vec<_>>(),
    }))
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}

fn lines(value: &Value, key: &str) -> Vec<String> {
    value[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

fn render_briefs(out: &mut String, items: &Value) {
    for item in items.as_array().into_iter().flatten() {
        let _ = writeln!(out, "{} ({})  {}", text(item, "path"), text(item, "kind"), text(item, "summary"));
    }
}

fn render(report: &Value) -> String {
    let mut out = String::new();
    if let Some(results) = report.get("results") {
        if report.get("partial").is_some() {
            let _ = writeln!(out, "{}:", text(report, "partial"));
        }
        if report.get("made_with").is_some() {
            let _ = writeln!(out, "{}", text(report, "made_with"));
        }
        render_briefs(&mut out, results);
        let shown = results.as_array().map_or(0, Vec::len);
        let _ = writeln!(out, "{shown} of {} matches; `scion api show <path>` for one", report["total"]);
    } else if let Some(items) = report.get("ambiguous") {
        let _ = writeln!(out, "{} items share this name; pass a path:", report["total"]);
        render_briefs(&mut out, items);
    } else if let Some(items) = report.get("items") {
        for item in items.as_array().into_iter().flatten() {
            render_item(&mut out, item);
        }
    } else if report.get("rows").is_some() {
        let _ = writeln!(out, "{}", text(report, "meaning"));
        for row in lines(report, "rows") {
            let _ = writeln!(out, "{row}");
        }
    } else {
        let _ = writeln!(out, "{}", text(report, "meaning"));
        for key in ["events", "sdk"] {
            for line in lines(report, key) {
                let _ = writeln!(out, "{key} {line}");
            }
        }
        let _ = writeln!(out, "motion unverified on Android: {}", lines(report, "motion_unverified_on_android").join(", "));
        let _ = writeln!(out, "more: {}", text(report, "more"));
    }
    out
}

fn render_item(out: &mut String, item: &Value) {
    let _ = writeln!(out, "{} ({})\n  {}", text(item, "path"), text(item, "kind"), text(item, "signature"));
    for line in text(item, "docs").lines() {
        let _ = writeln!(out, "  {line}");
    }
    for (key, label) in [("source", "source"), ("requires", "requires"), ("measured", "measured")] {
        if item.get(key).is_some() {
            let _ = writeln!(out, "{label}: {}", text(item, key));
        }
    }
    for (key, label) in [("platforms", "platforms"), ("unsupported_on", "UNSUPPORTED")] {
        for line in lines(item, key) {
            let _ = writeln!(out, "{label}: {line}");
        }
    }
    let members = lines(item, "members");
    if !members.is_empty() {
        let _ = writeln!(out, "members: {}", members.join(" "));
    }
    if item.get("example").is_some() {
        let _ = writeln!(out, "example ({}):\n{}", text(item, "example_source"), text(item, "example"));
    }
    out.push('\n');
}

/// Runs `scion api <args>`.
pub fn run(args: &[String]) -> Result<(), String> {
    let mut words: Vec<&str> = Vec::new();
    let (mut as_json, mut limit) = (false, DEFAULT_LIMIT);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--json" => as_json = true,
            "--limit" => {
                let value = rest.next().and_then(|v| v.parse().ok());
                limit = value.ok_or_else(|| format!("--limit takes a number\n{USAGE}"))?;
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            flag if flag.starts_with("--") => return Err(format!("unknown option `{flag}`\n{USAGE}")),
            word => words.push(word),
        }
    }
    if let ["show", first, second, ref more @ ..] = words[..]
        && !as_json
    {
        print!("{}", show_lines(&[&[first, second], more].concat())?);
        return Ok(());
    }
    let report = match words[..] {
        ["search", ref query @ ..] if !query.is_empty() => search_report(&query.join(" "), limit),
        ["show", item] => show_report(item),
        ["platforms"] => platforms_report(None),
        ["platforms", ref name @ ..] => platforms_report(Some(&name.join(" "))),
        ["dump"] => {
            // As it was built: the rows of `scion_native` follow those of this index.
            print!("{}", include_str!(concat!(env!("OUT_DIR"), "/api-index.txt")));
            return Ok(());
        }
        _ => return Err(USAGE.to_string()),
    };
    match report {
        Ok(report) if as_json => println!("{report}"),
        Ok(report) => print!("{}", render(&report)),
        Err(err) => {
            if as_json {
                println!("{}", json!({ "error": err, "nearest": nearest_names(words[1..].last().unwrap_or(&""), 5) }));
            }
            return Err(err);
        }
    }
    Ok(())
}

/// The MCP `scion_api` tool: `action` is `search`, `show` or `platforms`.
pub fn mcp_tool(args: &Value) -> Result<Value, String> {
    let query = args.get("query").and_then(Value::as_str).map(str::trim).filter(|q| !q.is_empty());
    let limit = args.get("limit").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(DEFAULT_LIMIT);
    match (args.get("action").and_then(Value::as_str).unwrap_or("search"), query) {
        ("platforms", name) => platforms_report(name),
        ("search", Some(query)) => search_report(query, limit),
        ("show", Some(query)) if query.contains(char::is_whitespace) && !query.contains('<') => {
            show_lines(&query.split_whitespace().collect::<Vec<_>>()).map(|lines| json!({ "lines": lines }))
        }
        ("show", Some(query)) => show_report(query),
        ("search" | "show", None) => Err("scion_api requires a string `query`".to_string()),
        (other, _) => Err(format!("unknown action `{other}`: search, show or platforms")),
    }
}
