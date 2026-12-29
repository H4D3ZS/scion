//! What a widget is on each host, for the `scion_native` tool: the native components and tags of
//! `scion_core::native`, and the view behind each `WidgetKind`.
//!
//! The rows come from [`crate::context_index`], which reads the hosts' code, and [`WIDGETS`] from
//! `scion_core::component`. [`NOTES`] is kept by hand; `tests/d2_context_tests.rs` checks both against
//! the code.

use std::sync::{LazyLock, OnceLock};

use scion_core::WidgetKind;
use serde_json::{Map, Value, json};

use crate::api;
use crate::context_index::{self, DECLARED, HOSTS, HostRow, NativeTag, REFUSED, UNDECLARED, UNKNOWN, WidgetSite};

/// Rows an answer spells out before it only names them.
const MAX_ROWS: usize = 5;

/// Said of a component without a native counterpart.
const NOT_NATIVE: &str = "none: scion-ui builds this from cx.* widgets and asks no host for a native one";

/// What builds a widget kind, and the view it is on each host, from its row in
/// [`scion_core::component`].
pub struct Widget {
    /// The `WidgetKind` variant.
    pub kind: &'static str,
    /// The `UiContext` methods that make one.
    pub build_with: String,
    /// UIKit class, and the subclass Scion mounts when there is one.
    pub ios: (&'static str, &'static str),
    /// Android class, and the subclass.
    pub android: (&'static str, &'static str),
    /// HTML element.
    pub web: &'static str,
    /// What the class name does not say.
    pub note: &'static str,
}

/// The view of every widget kind.
pub static WIDGETS: LazyLock<Vec<Widget>> = LazyLock::new(|| {
    let widget = |kind: &WidgetKind| {
        let row = kind.component();
        let names: Vec<&str> = row.calls.iter().filter_map(|call| call.split('(').next()).collect();
        Widget {
            kind: row.name,
            build_with: names.join(" "),
            ios: (row.ios.class, row.ios.own),
            android: (row.android.class, row.android.own),
            web: row.web.class,
            note: row.note,
        }
    };
    WidgetKind::ALL.iter().map(widget).collect()
});

/// What a host does with a tag, where "declared" or "unread" alone would mislead.
pub struct Note {
    /// The tag.
    pub tag: &'static str,
    /// One of [`HOSTS`].
    pub host: &'static str,
    /// The fact.
    pub text: &'static str,
    /// Code the host has for as long as the fact is true.
    pub while_code_has: &'static str,
}

/// Every note.
pub const NOTES: &[Note] = &[
    Note {
        tag: "scion:glass",
        host: "ios",
        text: "UIGlassEffect from iOS 26, UIBlurEffect below",
        while_code_has: "UIGlassEffect::effectWithStyle(",
    },
    Note {
        tag: "scion:glass",
        host: "android",
        text: "a translucent tonal fill; what is behind it is not blurred",
        while_code_has: "glassAlpha(",
    },
    Note {
        tag: "scion:live-scroll",
        host: "android",
        text: "not needed: every scroller reports every tick",
        while_code_has: "setOnScrollChangeListener((v, x, y, ox, oy) -> dispatchScroll(id, x, y))",
    },
];

/// The rows this CLI was built with.
pub fn index() -> &'static (Vec<NativeTag>, Vec<WidgetSite>) {
    static INDEX: OnceLock<(Vec<NativeTag>, Vec<WidgetSite>)> = OnceLock::new();
    INDEX.get_or_init(|| context_index::decode(include_str!(concat!(env!("OUT_DIR"), "/api-index.txt"))))
}

/// The answer about `query`: a tag, a widget kind, the function that builds one, a platform class, or
/// words out of those. Without one, which host mounts what.
///
/// # Errors
/// When nothing is called that.
pub fn report(query: Option<&str>) -> Result<Value, String> {
    let (tags, _) = index();
    if tags.is_empty() {
        return Err("this CLI was packaged without a native index; install it from a framework checkout with \
                    `cargo install --path crates/scion-cli`"
            .to_string());
    }
    let Some(query) = query.map(str::trim).filter(|q| !q.is_empty()) else { return Ok(overview(tags)) };
    let (tags, widgets) = find(tags, query);
    if tags.is_empty() && widgets.is_empty() {
        return drawn(query);
    }
    let mut out = Map::new();
    // A component that scion-ui draws and a host adds something to, such as `tab_dock` and its glass.
    let (used, tags): (Vec<_>, Vec<_>) = tags.into_iter().partition(|t| {
        !t.tag.starts_with("scion:native:") && !names_tag(t, query) && builders(t).any(|name| same(name, query))
    });
    if !used.is_empty() {
        if tags.is_empty() && widgets.is_empty() {
            out.insert("native".into(), json!(NOT_NATIVE));
        }
        out.insert("uses".into(), used.into_iter().map(|tag| hosts_row(tag, json!({ "tag": tag.tag }))).collect());
    }
    if tags.len() + widgets.len() > MAX_ROWS {
        let names = tags.iter().map(|t| t.tag.as_str()).chain(widgets.iter().map(|w| w.kind));
        return Ok(json!({ "ambiguous": names.collect::<Vec<_>>() }));
    }
    if !widgets.is_empty() {
        out.insert("widgets".into(), widgets.into_iter().map(widget_row).collect());
    }
    if !tags.is_empty() {
        if tags.iter().any(|t| t.tag.starts_with("scion:native:") && !t.builders.is_empty()) {
            out.insert(
                "fallback".into(),
                json!("where a host says no, build_with draws scion-ui's own component. Tests, scion verify and scion dev hot reload always get that one"),
            );
        }
        out.insert("native".into(), tags.into_iter().map(tag_row).collect());
    }
    Ok(Value::Object(out))
}

/// Whether two names are the same but for case and separators.
fn same(name: &str, query: &str) -> bool {
    let plain = |text: &str| text.to_lowercase().replace(['-', '_', ' ', '.', ':'], "");
    let query = query.trim_start_matches("cx.").trim_start_matches("native::").trim_end_matches("()");
    plain(name) == plain(query)
}

/// Whether `query` is the tag, with or without options, or its constant.
fn names_tag(tag: &NativeTag, query: &str) -> bool {
    query.strip_prefix(&tag.tag).is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
        || same(&tag.constant, query)
        || tag.tag.rsplit(':').next().is_some_and(|name| same(name, query))
}

/// What a caller may write for the functions that build `tag`: `NativeAppBar` for its `mount`.
fn builders(tag: &NativeTag) -> impl Iterator<Item = &str> {
    tag.builders.iter().filter_map(|b| b.split(' ').next()).map(|path| match path.split_once("::") {
        Some(("NodeBuilder", method)) => method,
        Some((owner, _)) => owner,
        None => path,
    })
}

/// The tags and widgets `query` names exactly, or else those that hold all its words.
fn find(tags: &'static [NativeTag], query: &str) -> (Vec<&'static NativeTag>, Vec<&'static Widget>) {
    let exact_tag = |t: &&NativeTag| {
        names_tag(t, query)
            || t.drawn.iter().any(|name| same(name, query))
            || builders(t).any(|name| same(name, query))
            || t.builders.iter().filter_map(|b| b.split(' ').next()).any(|path| same(path, query))
    };
    let exact_widget = |w: &&Widget| {
        let classes = [w.ios.0, w.ios.1, w.android.0, w.android.1];
        same(w.kind, query) || w.build_with.split(' ').chain(classes).any(|name| !name.is_empty() && same(name, query))
    };
    let found: (Vec<_>, Vec<_>) =
        (tags.iter().filter(exact_tag).collect(), WIDGETS.iter().filter(exact_widget).collect());
    if !found.0.is_empty() || !found.1.is_empty() {
        return found;
    }
    let lower = query.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2 && *w != "native").collect();
    let all = |text: String| !words.is_empty() && words.iter().all(|word| text.to_lowercase().contains(word));
    let names = |t: &NativeTag| builders(t).collect::<Vec<_>>().join(" ");
    (
        tags.iter().filter(|t| all(format!("{} {} {}", t.tag, names(t), t.drawn.join(" ")))).collect(),
        WIDGETS.iter().filter(|w| all(format!("{} {} {} {}", w.kind, w.build_with, w.ios.0, w.android.0))).collect(),
    )
}

/// The answer for something that is in the API and has no native request.
fn drawn(query: &str) -> Result<Value, String> {
    let component = |i: &&crate::api_index::ApiItem| {
        i.file.starts_with("crates/scion-ui/") && matches!(i.kind.as_str(), "fn" | "struct" | "method")
    };
    let item = api::resolve(query).into_iter().find(component);
    let Some(item) = item else {
        let kinds: Vec<&str> = WIDGETS.iter().map(|w| w.kind).collect();
        return Err(format!(
            "no native component, tag or widget called `{query}`; call this without a query for the tags. Widgets: {}",
            kinds.join(" ")
        ));
    };
    Ok(json!({
        "component": item.short_name(),
        "source": format!("{}:{}", item.file, item.line),
        "native": NOT_NATIVE,
    }))
}

fn host_state(tag: &str, host: &str, row: &HostRow) -> String {
    let HostRow { why, source, .. } = row;
    let state = match row.state.as_str() {
        DECLARED => format!("yes, {source}"),
        UNDECLARED => format!("acts on it but does not declare it, so native::supports is false; {source}"),
        REFUSED => format!("refused: {why}; {source}"),
        UNKNOWN => format!("unknown, read {source}"),
        _ => "no".to_string(),
    };
    match NOTES.iter().find(|note| note.tag == tag && note.host == host) {
        Some(note) => format!("{state}; {}", note.text),
        None => state,
    }
}

/// `out` with what each host does with `tag`.
fn hosts_row(tag: &NativeTag, mut out: Value) -> Value {
    for (host, row) in HOSTS.iter().zip(&tag.hosts) {
        out[*host] = json!(host_state(&tag.tag, host, row));
    }
    out
}

fn tag_row(tag: &NativeTag) -> Value {
    let mut out = hosts_row(tag, json!({ "tag": tag.tag, "constant": format!("native::{}", tag.constant), "is": tag.is }));
    for (key, names) in [("build_with", &tag.builders), ("otherwise_draws", &tag.drawn)] {
        if !names.is_empty() {
            out[key] = json!(names);
        }
    }
    if tag.builders.is_empty() {
        out["build_with"] = json!("nothing in scion-ui asks for it yet");
    }
    out
}

fn widget_row(widget: &Widget) -> Value {
    let site = index().1.iter().find(|site| site.kind == widget.kind);
    let at = |host: usize| site.map_or("", |site| site.sources[host].as_str());
    let class = |(base, own): (&str, &str)| if own.is_empty() { base.to_string() } else { format!("{base} ({own})") };
    let mut out = json!({
        "widget": widget.kind,
        "build_with": widget.build_with.split(' ').map(|name| format!("cx.{name}")).collect::<Vec<_>>().join(" "),
        "ios": format!("{}, {}", class(widget.ios), at(0)),
        "android": format!("{}, {}", class(widget.android), at(1)),
        "web": format!("<{}>, {}", widget.web, at(2)),
    });
    if !widget.note.is_empty() {
        out["note"] = json!(widget.note);
    }
    out
}

/// The tags grouped by the hosts that declare them, and what else a host does with one.
fn overview(tags: &[NativeTag]) -> Value {
    let mut declared: Map<String, Value> = Map::new();
    let mut other = Vec::new();
    for tag in tags {
        let on: Vec<&str> =
            HOSTS.iter().zip(&tag.hosts).filter(|(_, row)| row.state == DECLARED).map(|(host, _)| *host).collect();
        let group = if on.is_empty() { "nowhere".to_string() } else { on.join(" ") };
        if let Some(list) = declared.entry(group).or_insert_with(|| json!([])).as_array_mut() {
            list.push(json!(tag.tag));
        }
        for (host, row) in HOSTS.iter().zip(&tag.hosts) {
            if [UNDECLARED, REFUSED, UNKNOWN].contains(&row.state.as_str()) {
                other.push(format!("{} {host}: {}", tag.tag, host_state(&tag.tag, host, row)));
            }
        }
    }
    json!({
        "declared_on": declared,
        "otherwise": other,
        "widgets": WIDGETS.iter().map(|w| w.kind).collect::<Vec<_>>().join(" "),
        "more": "query: a tag, widget, builder or platform class",
    })
}
