//! `scion_native` says what the hosts do. These tests compare it with the hosts.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use scion_cli::context_index::{DECLARED, HOSTS, NativeTag, REFUSED, UNDECLARED, UNKNOWN, UNREAD, build_native, decode, encode};
use scion_cli::context_native::{NOTES, WIDGETS, index, report};
use scion_cli::mcp::McpServer;
use serde_json::{Value, json};

const JAVA: &str = "templates/android-runner/src/dev/scion/runner";

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("workspace root")
}

fn read(path: impl AsRef<Path>) -> String {
    let path = repo().join(path);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Every source under `dir`, joined.
fn sources(dir: &str) -> String {
    let mut out = String::new();
    let mut queue = vec![repo().join(dir)];
    while let Some(dir) = queue.pop() {
        for path in fs::read_dir(dir).expect("source directory").map(|e| e.expect("entry").path()) {
            if path.is_dir() {
                queue.push(path);
            } else if path.extension().is_some_and(|e| e == "rs" || e == "java") {
                out.push_str(&fs::read_to_string(path).expect("source"));
            }
        }
    }
    out
}

fn declared_on(host: &str) -> BTreeSet<&'static str> {
    let host = HOSTS.iter().position(|h| *h == host).expect("host");
    index().0.iter().filter(|t| t.hosts[host].state == DECLARED).map(|t| t.tag.as_str()).collect()
}

#[test]
fn android_is_reported_as_the_host_declares_itself() {
    // The list `nativeInit` passes to `native::declare`, not a copy of it.
    let real: BTreeSet<&str> = scion_android::native::declared().into_iter().collect();
    assert_eq!(declared_on("android"), real);
}

#[test]
fn every_host_declares_in_a_way_the_index_can_follow() {
    for tag in &index().0 {
        for (host, row) in HOSTS.iter().zip(&tag.hosts) {
            assert_ne!(row.state, UNKNOWN, "{host}: teach `context_index` how {} declares its tags", row.source);
            let Some((file, line)) = row.source.rsplit_once(':') else {
                assert_eq!(row.state, UNREAD, "{} on {host}", tag.tag);
                continue;
            };
            assert!(read(file).lines().count() >= line.parse::<usize>().expect("line"), "{}", row.source);
        }
    }
    // scion-ios does not build here, so its list is read a second time, the simple way.
    let ios = read("crates/scion-ios/src/native.rs");
    let list = ios.split_once("pub const DECLARED").and_then(|(_, rest)| rest.split_once("];")).expect("DECLARED").0;
    let named: BTreeSet<&str> =
        index().0.iter().filter(|t| list.contains(&format!("native::{},", t.constant))).map(|t| t.tag.as_str()).collect();
    assert!(!named.is_empty());
    assert_eq!(declared_on("ios"), named);
}

#[test]
fn every_tag_constant_is_indexed() {
    let source = read("crates/scion-core/src/native.rs");
    let constants = source.lines().filter(|line| line.starts_with("pub const ") && line.contains("\"scion:")).count();
    assert_eq!(index().0.len(), constants);
    assert!(index().0.iter().all(|t| !t.is.is_empty() && t.tag.starts_with("scion:")));
}

/// The body of every function called `name` in `code`.
fn bodies<'a>(code: &'a str, name: &str) -> Vec<&'a str> {
    let heads = [format!("fn {name}("), format!("View {name}(")];
    let starts = heads.iter().flat_map(|head| code.match_indices(head.as_str()).map(|(at, _)| at)).collect::<Vec<_>>();
    // Up to the closing brace at the function's own indent.
    starts
        .into_iter()
        .map(|at| {
            let line = code[..at].rfind('\n').map_or(0, |n| n + 1);
            let indent = code[line..].len() - code[line..].trim_start().len();
            let close = format!("\n{}}}", " ".repeat(indent));
            code[at..].split(&close).next().unwrap_or_default()
        })
        .collect()
}

/// `arm`, and the body of each function of `code` that it calls.
fn with_helpers(arm: &str, code: &str) -> String {
    let mut out = arm.to_string();
    for (at, _) in arm.match_indices('(') {
        let name = arm[..at].rsplit(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or_default();
        if !name.is_empty() && name != "new" {
            out.push_str(&bodies(code, name).join("\n"));
        }
    }
    out
}

fn names(code: &str, class: &str) -> bool {
    code.split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| word == class)
}

#[test]
fn the_widget_table_names_the_views_the_hosts_create() {
    let kinds: Vec<&str> = index().1.iter().map(|s| s.kind.as_str()).collect();
    let listed: Vec<&str> = WIDGETS.iter().map(|w| w.kind).collect();
    assert_eq!(BTreeSet::from_iter(&kinds), BTreeSet::from_iter(&listed), "one row for each WidgetKind");

    let (ios, java) = (sources("crates/scion-ios/src"), sources(JAVA));
    for (widget, site) in WIDGETS.iter().map(|w| (w, index().1.iter().find(|s| s.kind == w.kind).expect("site"))) {
        let kind = widget.kind;
        let from = |host: usize| {
            let (file, line) = site.sources[host].rsplit_once(':').unwrap_or_else(|| panic!("{} has no {kind}", HOSTS[host]));
            let line: usize = line.parse().expect("line");
            read(file).lines().skip(line - 1).collect::<Vec<_>>().join("\n")
        };

        let code = from(0);
        let arm = code.split("\n            WidgetKind::").next().expect("arm");
        let (base, own) = widget.ios;
        let class = if own.is_empty() { base } else { own };
        assert!(names(&with_helpers(arm, &ios), class), "iOS does not make a {class} for {kind}:\n{arm}");
        if !own.is_empty() {
            let head = ios.split(&format!("struct {own};")).next().expect("class");
            let parent = head.rsplit("super(").next().expect("super");
            assert!(parent.starts_with(base), "{own} is not a {base}");
        }

        let code = from(1);
        let arm = code.split("break;").next().expect("case");
        let (base, own) = widget.android;
        let class = if own.is_empty() { base } else { own };
        let made = with_helpers(arm, &java);
        assert!(made.contains(&format!("new {class}(")), "Android does not make a {class} for {kind}:\n{arm}");
        assert!(own.is_empty() || java.contains(&format!("class {own} extends {base} ")), "{own} is not a {base}");

        let element = from(2).split_once("=> \"").and_then(|(_, rest)| rest.split_once('"')).expect("element").0.to_string();
        assert_eq!(element, widget.web, "{kind} on the web");

        for name in widget.build_with.split(' ') {
            let found = scion_cli::api::resolve(&format!("cx.{name}"));
            assert!(found.iter().any(|i| i.path.contains("UiContext::")), "there is no cx.{name} for {kind}");
        }
    }
}

#[test]
fn every_note_is_still_true_of_the_code() {
    for note in NOTES {
        assert!(index().0.iter().any(|t| t.tag == note.tag) && HOSTS.contains(&note.host), "{}", note.tag);
        let mut code = sources(&format!("crates/scion-{}/src", note.host));
        if note.host == "android" {
            code.push_str(&sources(JAVA));
        }
        assert!(code.contains(note.while_code_has), "{} on {}: `{}` may no longer be so", note.tag, note.host, note.text);
    }
    assert!(!sources(JAVA).contains("setRenderEffect("), "Android may blur now: the glass note says that it does not");
}

/// A checkout with one component and two hosts, for what the real one has no case of.
struct Checkout(PathBuf);

impl Checkout {
    fn new(name: &str, ios: &str, android: &str) -> Self {
        let root = std::env::temp_dir().join(format!("scion-d2-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let checkout = Self(root);
        let write = |path: &str, text: &str| {
            let path = checkout.0.join(path);
            fs::create_dir_all(path.parent().expect("parent")).expect("directory");
            fs::write(path, text).expect("write");
        };
        write(
            "crates/scion-core/src/native.rs",
            "/// A menu. It opens.\npub const MENU: &str = \"scion:native:menu\";\n/// A [`Glass`](x).\npub const GLASS: &str = \"scion:glass\";\n",
        );
        write("crates/scion-core/src/mutation.rs", "pub enum WidgetKind {\n    /// Root.\n    Screen,\n    RichText,\n}\n");
        write("crates/scion-ios/src/lib.rs", ios);
        write("crates/scion-ios/src/mounter.rs", "fn create_view() {\n    match kind {\n        WidgetKind::Screen => {}\n    }\n}\n");
        write("crates/scion-android/src/lib.rs", android);
        write(&format!("{JAVA}/ScionViewMounter.java"), "void createView(int kind) {\n    case KIND_RICH_TEXT:\n}\n");
        write("crates/scion-web/src/dom.rs", "");
        write(
            "crates/scion-ui/src/lib.rs",
            "pub fn menu_drawn() {}\npub fn native_menu() {\n    helper(native::MENU);\n}\nfn helper(base: &str) {\n    if !native::supports(base) {\n        return menu_drawn();\n    }\n}\n",
        );
        checkout
    }

    fn tags(&self) -> Vec<NativeTag> {
        let (tags, sites) = build_native(&self.0).expect("index");
        assert_eq!(decode(&encode(&tags, &sites)), (tags.clone(), sites));
        tags
    }
}

impl Drop for Checkout {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_index_tells_declaring_from_acting_on_from_refusing() {
    let ios = "const TAG_GLASS: &str = \"scion:glass\";\n// \"scion:native:menu\"\nfn mount(tag: &str) {\n    if tag == TAG_GLASS {\n        blur();\n    }\n}\n";
    let android = "use scion_core::native;\nconst LIST: [&str; 1] = [native::MENU];\nfn declared() -> Vec<&'static str> {\n    LIST.to_vec()\n}\nfn boot() {\n    scion_core::native::declare(&crate::declared());\n}\nfn accepts(tag: &str) {\n    if tag == \"scion:glass\" {\n        refuse(tag, \"no material\");\n    }\n}\n";
    let checkout = Checkout::new("states", ios, android);
    let tags = checkout.tags();
    let row = |tag: usize, host: usize| {
        let row = &tags[tag].hosts[host];
        (row.state.as_str(), row.why.as_str(), row.source.as_str())
    };
    assert_eq!((tags[0].is.as_str(), tags[1].is.as_str()), ("A menu", "A `Glass`"));
    // A comment is not code, and an alias of the tag is the tag.
    assert_eq!(row(0, 0), (UNREAD, "", ""));
    assert_eq!(row(1, 0), (UNDECLARED, "", "crates/scion-ios/src/lib.rs:4"));
    assert_eq!(row(0, 1), (DECLARED, "", "crates/scion-android/src/lib.rs:2"));
    assert_eq!(row(1, 1), (REFUSED, "no material", "crates/scion-android/src/lib.rs:10"));
    assert_eq!(row(1, 2), (UNREAD, "", ""));
    assert_eq!(tags[0].builders, ["native_menu crates/scion-ui/src/lib.rs:2"]);
    assert_eq!(tags[0].drawn, ["menu_drawn"]);
}

#[test]
fn a_declaration_the_index_cannot_follow_is_unknown_and_not_no() {
    let checkout = Checkout::new("unknown", "fn boot(list: &[&str]) {\n    native::declare(list);\n}\n", "");
    for tag in checkout.tags() {
        assert_eq!((tag.hosts[0].state.as_str(), tag.hosts[0].source.as_str()), (UNKNOWN, "crates/scion-ios/src/lib.rs:2"));
        assert_eq!(tag.hosts[1].state, UNREAD);
    }
}

fn call(tool: &str, arguments: Value) -> Result<String, String> {
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": arguments } });
    let answer = McpServer::new_hello_lippie().handle_request(&request).expect("answer");
    let text = answer["result"]["content"][0]["text"].as_str().expect("text").to_string();
    if answer["result"]["isError"] == json!(true) { Err(text) } else { Ok(text) }
}

#[test]
fn a_question_is_answered_in_the_words_an_agent_would_use() {
    let native = |query: &str| -> Value { serde_json::from_str(&call("scion_native", json!({ "query": query })).unwrap()).unwrap() };
    for query in ["menu", "MENU", "native::MENU", "scion:native:menu", "scion:native:menu:anchor=7"] {
        assert_eq!(native(query)["native"][0]["tag"], "scion:native:menu", "{query}");
    }
    for query in ["Switch", "cx.switch", "UISwitch", "ScionSwitch"] {
        assert_eq!(native(query)["widgets"][0]["widget"], "Switch", "{query}");
    }
    let glass = native("scion:glass");
    let on = |host: &str| glass["native"][0][host].as_str().unwrap().to_string();
    assert!(on("ios").starts_with("yes, crates/scion-ios/") && on("android").contains("not blurred"), "{glass}");
    assert_eq!(on("web"), "no");
    // A component no host is asked for says so, and says what a host adds to it.
    let accordion = native("accordion");
    assert!(accordion["native"].as_str().unwrap().starts_with("none"), "{accordion}");
    assert_eq!(accordion["uses"][0]["tag"], "scion:clip");
    assert!(call("scion_native", json!({ "query": "hologram" })).unwrap_err().contains("RichTextInput"));
}

#[test]
fn answers_stay_small() {
    assert!(report(None).unwrap().to_string().len() < 1_200);
    for tag in &index().0 {
        let size = report(Some(&tag.tag)).unwrap().to_string().len();
        assert!(size < 1_500, "{}: {size} bytes", tag.tag);
    }
    for widget in WIDGETS.iter() {
        let size = report(Some(widget.kind)).unwrap().to_string().len();
        assert!(size < 1_500, "{}: {size} bytes", widget.kind);
    }
}
