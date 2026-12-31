//! `scion api`, per-command help, and the compact MCP payloads.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use scion_cli::api::{index, nearest_names, platforms_report, resolve, search, search_report, show_lines, show_report, support};
use scion_cli::api_index::{MISSING, WIRED};
use scion_cli::mcp::McpServer;
use scion_cli::sdk_modules::module_names;
use serde_json::{Value, json};

fn checkout() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scion(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scion")).args(args).output().expect("run scion")
}

fn stdout(args: &[&str]) -> String {
    String::from_utf8_lossy(&scion(args).stdout).into_owned()
}

fn stderr(args: &[&str]) -> String {
    String::from_utf8_lossy(&scion(args).stderr).into_owned()
}

/// The index may not claim an item the source lacks: each one's name is on the line it cites.
#[test]
fn every_indexed_item_is_declared_where_the_index_says() {
    let root = checkout();
    let mut files: std::collections::HashMap<&str, Vec<String>> = std::collections::HashMap::new();
    assert!(index().items.len() > 1_000, "{} items", index().items.len());
    for item in &index().items {
        let lines = files.entry(&item.file).or_insert_with(|| {
            let source = fs::read_to_string(root.join(&item.file)).unwrap_or_default();
            source.lines().map(str::to_string).collect()
        });
        let line = lines.get(item.line - 1).map_or("", String::as_str);
        // A re-exported crate or a renamed item is declared under its original name.
        let declared = item.signature.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| !w.is_empty() && line.contains(w));
        assert!(declared, "{} is not at {}:{}: {line}", item.path, item.file, item.line);
        if item.kind == "function" || item.kind == "method" {
            assert!(line.contains("fn "), "{} at {}:{}: {line}", item.path, item.file, item.line);
        }
    }
}

#[test]
fn a_real_name_resolves_with_its_signature_and_example() {
    let items = resolve("NodeBuilder::on_tap");
    assert_eq!(items.len(), 1, "{:?}", items.iter().map(|i| &i.path).collect::<Vec<_>>());
    assert!(items[0].signature.contains("fn on_tap"), "{}", items[0].signature);
    // A trait gives `NodeBuilder` this one; other types do not have it.
    assert_eq!(resolve("NodeBuilder::entering").len(), 1);
    assert!(resolve("Theme::entering").is_empty() && resolve("Signal::entering").is_empty());
    let shown = show_report("tab_dock").unwrap();
    assert!(shown["items"][0]["signature"].as_str().unwrap().contains("fn tab_dock"), "{shown}");
    assert!(shown["items"][0]["example"].is_string(), "{shown}");
    assert!(search("tabs").iter().take(10).any(|i| i.name() == "tab_dock"));
    assert!(search("virtual list").iter().take(3).any(|i| i.name() == "VirtualList"));
}

/// Sessions gave up after "no such API" for a description with one word too many.
#[test]
fn a_description_with_an_odd_word_still_finds_names() {
    let query = "virtual list zzqx";
    assert!(search(query).is_empty());
    let report = search_report(query, 5).unwrap();
    assert!(report["partial"].is_string(), "{report}");
    let paths: Vec<_> = report["results"].as_array().unwrap().iter().filter_map(|i| i["path"].as_str()).collect();
    assert!(paths.iter().any(|path| path.ends_with("VirtualList")), "{paths:?}");
    assert!(search_report("virtual list", 5).unwrap().get("partial").is_none());
    assert!(search_report("zzqx", 5).is_err() && search_report("zzqx wwqy", 5).is_err());
}

/// The theme `Preset` is the prelude's; the motion one needs its path. Docs got this wrong once.
#[test]
fn the_two_presets_are_told_apart() {
    let theme = resolve("scion::prelude::Preset");
    assert!(theme.len() == 1 && theme[0].file.starts_with("crates/scion-ui/"), "{:?}", theme.first().map(|i| &i.file));
    assert!(resolve("scion::prelude::Preset::FadeInUp").is_empty());
    assert_eq!(resolve("scion::motion::Preset::FadeInUp").len(), 1);
}

#[test]
fn a_miss_fails_and_names_real_neighbours() {
    for (wrong, right) in [("tab_dok", "tab_dock"), ("NodeBuilder::on_tapp", "on_tap"), ("VirtualLst", "VirtualList")] {
        assert!(resolve(wrong).is_empty());
        let near = nearest_names(wrong, 5);
        assert!(near.iter().any(|path| path.ends_with(right)), "{wrong}: {near:?}");
        assert!(near.iter().all(|path| !resolve(path).is_empty()), "{near:?}");
    }
    let out = scion(&["api", "show", "tab_dok"]);
    assert_eq!(out.status.code(), Some(1));
    let message = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(message.contains("no such API: `tab_dok`") && message.contains("tab_dock"), "{message}");
    let out = scion(&["api", "show", "tab_dok", "--json"]);
    let miss: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(!out.status.success() && !miss["nearest"].as_array().unwrap().is_empty(), "{miss}");
}

#[test]
fn every_sdk_module_and_motion_modifier_has_platform_rows() {
    let rows = &index().capabilities;
    for module in module_names() {
        let report = platforms_report(Some(module)).unwrap_or_else(|err| panic!("{err}")).to_string();
        assert!(report.contains("sdk "), "no sdk row for {module}: {report}");
    }
    for modifier in ["entering", "exiting", "layout_transition", "on_pan_motion", "on_scroll_motion"] {
        let items = resolve(&format!("NodeBuilder::{modifier}"));
        assert_eq!(items.len(), 1, "{modifier}");
        assert_eq!(support(items[0]).len(), 2, "{modifier}: wiring and verification rows");
    }
    for c in rows.iter().filter(|c| c.area == "event" || c.area == "sdk") {
        assert!([&c.ios, &c.android, &c.web].iter().all(|s| *s == WIRED || *s == MISSING), "{c:?}");
    }
    let haptics = platforms_report(Some("haptics")).unwrap().to_string();
    assert!(haptics.contains("Web: unsupported"), "{haptics}");
    // What only one platform has of a module that both have.
    assert!(platforms_report(Some("push")).unwrap().to_string().contains("Android needs the `fcm` plugin"));
    assert!(platforms_report(Some("camera")).unwrap().to_string().contains("video capture on iOS only"));
    // A host that writes a shorter path before `install(` was read as one that has nothing. Three modules looked absent.
    for (module, android) in [("push", "wired"), ("filesystem", "wired"), ("transfers", "wired"), ("app_group", "unsupported")] {
        let row = platforms_report(Some(module)).unwrap().to_string();
        assert!(row.contains(&format!("sdk {module}: iOS: wired; Android: {android}")), "{row}");
    }
    assert!(platforms_report(Some("teleport")).is_err());
}

#[test]
fn help_is_per_command_and_a_typo_gets_a_suggestion() {
    let check = stdout(&["check", "--help"]);
    assert!(check.contains("check [") && !check.contains("doctor"), "{check}");
    assert!(check.len() < stdout(&["--help"]).len() / 4);
    let out = scion(&["verfy"]);
    assert_eq!(out.status.code(), Some(1));
    let message = stderr(&["verfy"]);
    assert!(message.contains("did you mean `scion verify`?") && message.len() < 1_000, "{message}");
    let help = stdout(&["--help"]);
    assert!(help.contains("ui list") && help.contains("api search"));
}

/// `scion build-lock run -- cargo test --help` asks cargo for help, not Scion.
#[test]
fn help_after_a_double_dash_belongs_to_the_command_it_runs() {
    let full = stdout(&["--help"]);
    let ask = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        scion_cli::help::requested(&full, &args)
    };
    assert!(ask(&["build-lock", "--help"]).is_some());
    assert_eq!(ask(&["build-lock", "run", "--", "cargo", "test", "--help"]), None);
}

#[test]
fn docs_rejects_flags_it_would_ignore() {
    let out = scion(&["docs", "--llms", "--search", "motion"]);
    assert!(!out.status.success() && out.stdout.is_empty());
    assert!(stderr(&["docs", "--llms", "--search"]).contains("--topic"));
    assert!(stdout(&["docs", "--llms", "--topic", "testing"]).contains("dispatch_event(handler"));
    assert!(stdout(&["docs", "--llms", "--topic", "motion"]).contains("Spring::landing"));
}

#[test]
fn event_tools_return_only_what_changed_unless_asked_for_the_tree() {
    let mut server = McpServer::new_hello_lippie();
    let mut call = |name: &str, arguments: Value| {
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
        server.handle_request(&request).unwrap()["result"].clone()
    };
    let tree = call("inspect_tree", json!({}));
    let nodes = tree["structuredContent"]["nodes"].as_array().unwrap().len();
    let tap = call("tap_node", json!({ "tag": "increment_button" }));
    let changed = tap["structuredContent"]["changed"].as_array().unwrap();
    assert!(!changed.is_empty() && changed.len() < nodes, "{} of {nodes}", changed.len());
    assert!(tap["structuredContent"].get("tree").is_none());
    let label = changed.iter().find(|n| n["tag"] == "counter_label").unwrap();
    assert_eq!(label["text"], "Welcome, Lippie! Taps: 1");
    assert!(label.get("kind").is_none(), "unchanged fields stay out: {label}");
    let full = call("tap_node", json!({ "tag": "increment_button", "tree": true }));
    assert_eq!(full["structuredContent"]["tree"]["nodes"].as_array().unwrap().len(), nodes);
    let miss = call("scion_api", json!({ "action": "show", "query": "tab_dok" }));
    assert_eq!(miss["isError"], true);
    assert!(miss["content"][0]["text"].as_str().unwrap().contains("tab_dock"), "{miss}");
}

/// Ten names took ten questions.
#[test]
fn several_names_get_a_line_each_and_one_that_is_not_there_hides_none() {
    let lines = show_lines(&["ChartBar::new", "NodeBuilder::max_lines"]).unwrap();
    assert_eq!(lines.lines().count(), 2, "{lines}");
    assert!(lines.contains("ChartBar::new(label: impl Into<String>, value: f32) -> Self"), "{lines}");
    let error = show_lines(&["bar_chart", "swipeable_row"]).unwrap_err();
    assert!(error.contains("bar_chart<'a>(") && error.contains("no such API: `swipeable_row`") && error.contains("swipe_action_row"), "{error}");
}

/// The nearest names of `ToastQueue::mount` were five other types that have a `mount`.
#[test]
fn a_member_that_is_not_there_brings_those_that_are() {
    let error = show_report("ToastQueue::mount").unwrap_err();
    assert!(error.contains("ToastQueue has: ") && error.contains(" create ") && error.contains("toast_host"), "{error}");
    assert!(show_report("NotAType::mount").unwrap_err().contains("nearest real names"));
}

/// A paywall is no name of the API, and Scion has one.
#[test]
fn a_name_that_a_package_has_leads_to_the_package() {
    assert!(show_report("paywall").unwrap_err().contains("scion plugin add store"));
    assert!(search_report("home screen widget", 5).unwrap()["made_with"].as_str().unwrap().contains("--kind widget"));
    assert!(search_report("virtual list", 5).unwrap().get("made_with").is_none());
}

/// Every module that calls back fails with one type. It was listed below the first of them, and needed that one's feature.
#[test]
fn the_error_of_the_phone_has_one_path() {
    let found = resolve("SdkError");
    assert_eq!(found.iter().map(|i| i.path.as_str()).collect::<Vec<_>>(), ["scion::sdk::SdkError"]);
}
