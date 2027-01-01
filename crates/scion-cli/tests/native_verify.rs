//! `scion verify --native` finds the faults it says it finds.
//!
//! The first tests plant each fault in a tree as the host writes it, beside a near miss. The last ones are ignored by
//! default, because they need a Mac with the target and some minutes to build:
//! `cargo test -p scion-cli --test native_verify -- --ignored`.

use std::path::{Path, PathBuf};
use std::process::Command;

use scion_cli::verify::ViolationKind;
use scion_cli::verify::native::findings::read;
use serde_json::{Value, json};

/// A window of 393x852 with `views` on the screen of the route `home`.
fn window(views: &[Value]) -> Value {
    let route = json!({
        "class": "UIView", "frame": [0, 0, 393, 852],
        "node": { "id": 1, "kind": "View", "tag": "scion:route:home" },
        "children": views,
    });
    json!({ "asked": [393, 852], "window": [393, 852], "tree": { "class": "UIWindow", "frame": [0, 0, 393, 852], "children": [route] } })
}

fn kinds(views: &[Value]) -> Vec<&'static str> {
    read("home on phone-light", Some("home"), &window(views)).violations.iter().map(|v| v.kind.as_str()).collect()
}

const NONE: [&str; 0] = [];

/// A text of 100x20 points at 20,100. `more` is what the host says about the node.
fn text(says: &str, more: Value) -> Value {
    let mut node = json!({ "id": 2, "kind": "Text", "text": says, "font": 17.0, "needs": [90, 20], "apple": [90, 20], "mock": [90, 21] });
    node.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    json!({ "class": "ScionTextView", "frame": [20, 100, 100, 20], "label": says, "node": node })
}

/// A button of `width`x44 at 20,100.
fn button(width: f64, more: Value) -> Value {
    let mut node = json!({ "id": 3, "kind": "Button", "interactive": true, "text": "Pay" });
    node.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    json!({ "class": "ScionButton", "frame": [20, 100, width, 44], "label": "Pay", "node": node })
}

#[test]
fn a_text_that_apple_draws_taller_than_its_frame_is_cut() {
    assert_eq!(kinds(&[text("Balance", json!({}))]), NONE);
    assert_eq!(kinds(&[text("Balance", json!({ "needs": [90, 41] }))]), ["text_truncation"]);
    assert_eq!(kinds(&[text("Balance", json!({ "needs": [90, 20.6] }))]), NONE, "a part of a point is rounding");
}

#[test]
fn an_amount_may_not_be_cut_and_a_name_may() {
    assert_eq!(kinds(&[text("$2,400.00", json!({ "cut": true, "max_lines": 1 }))]), ["value_cut"]);
    assert_eq!(kinds(&[text("A long name of a shop", json!({ "cut": true, "max_lines": 1 }))]), NONE);
}

#[test]
fn a_word_that_the_real_font_breaks_is_named() {
    let found = read("home on phone-light", Some("home"), &window(&[text("Entertainment", json!({ "broken": "Entertainment", "lines": 2 }))]));
    assert_eq!(found.violations.len(), 1);
    assert_eq!(found.violations[0].kind, ViolationKind::WordBroken);
    assert!(found.violations[0].blocks(), "as in the headless audit");
    assert!(found.violations[0].message.contains("`Entertainment`"));
}

#[test]
fn a_control_needs_room_for_a_finger_and_something_to_say() {
    assert_eq!(kinds(&[button(80.0, json!({}))]), NONE);
    assert_eq!(kinds(&[button(24.0, json!({ "touch": [24, 44] }))]), ["touch_target_too_small"]);
    assert_eq!(kinds(&[button(24.0, json!({ "touch": [44, 44] }))]), NONE, "what the host gives around it counts");
    let mut silent = button(80.0, json!({ "text": null }));
    silent.as_object_mut().unwrap().remove("label");
    assert_eq!(kinds(std::slice::from_ref(&silent)), ["missing_a11y_label"]);
    silent["node"]["a11y_hidden"] = json!(true);
    assert_eq!(kinds(&[silent]), NONE);
}

#[test]
fn a_control_under_something_else_is_found() {
    assert_eq!(kinds(&[button(80.0, json!({ "touch_reaches": "View `toast`" }))]), ["control_covered"]);
    let behind_a_row = read("home on phone-light", Some("home"), &window(&[button(80.0, json!({ "touch_reaches": "View ``", "comes_free": true }))]));
    assert!(behind_a_row.violations.is_empty());
    assert_eq!(behind_a_row.unreached, 1, "it is not judged, and that is said");

    let mut half = button(80.0, json!({ "touch_reaches": "View ``" }));
    half["seen"] = json!([20, 100, 80, 11]);
    assert_eq!(kinds(std::slice::from_ref(&half)), ["control_covered"], "nothing there scrolls");
    let scroller = json!({ "class": "UIScrollView", "frame": [0, 0, 393, 111], "content": [0, 0, 393, 2000], "children": [half] });
    assert_eq!(kinds(&[scroller]), NONE);
}

#[test]
fn what_no_scrolling_leads_to_is_off_the_screen() {
    let mut far = text("Balance", json!({}));
    far["frame"] = json!([20, 840, 100, 20]);
    assert_eq!(kinds(std::slice::from_ref(&far)), ["off_screen"]);
    let scroller = json!({ "class": "UIScrollView", "frame": [0, 0, 393, 852], "content": [0, 0, 393, 2000], "children": [far] });
    assert_eq!(kinds(&[scroller]), NONE);
}

/// A list scrolls up and down. Nobody gets to what lies beside it.
#[test]
fn a_list_leads_down_and_not_sideways() {
    let scroller = |content: Value, child: &Value| json!({ "class": "UIScrollView", "frame": [0, 0, 393, 852], "content": content, "children": [child] });
    let mut wide = text("Balance", json!({}));
    wide["frame"] = json!([350, 100, 100, 20]);
    assert_eq!(kinds(&[scroller(json!([0, 0, 393, 2000]), &wide)]), ["off_screen"]);
    assert_eq!(kinds(&[scroller(json!([0, 0, 700, 852]), &wide)]), NONE, "a carousel leads there");
    assert_eq!(kinds(&[scroller(json!([0, 0, 420, 852]), &wide)]), ["off_screen"], "and only as far as it goes");
    assert_eq!(kinds(&[scroller(json!([100, 0, 520, 852]), &wide)]), ["off_screen"], "from where it stands");

    // A carousel in a page: sideways in the one, down in the other.
    let mut far = wide.clone();
    far["frame"] = json!([350, 1400, 100, 20]);
    let row = json!({ "class": "UIScrollView", "frame": [0, 1380, 393, 60], "content": [0, 0, 900, 60], "children": [far] });
    assert_eq!(kinds(&[scroller(json!([0, 0, 393, 2000]), &row)]), NONE);
    assert_eq!(kinds(&[row]), ["off_screen"], "without the page nothing leads down");

    // A control that the side of a list cuts does not come out by scrolling down.
    let mut half = button(80.0, json!({ "touch_reaches": "View ``" }));
    half["frame"] = json!([353, 100, 80, 44]);
    half["seen"] = json!([353, 100, 40, 44]);
    assert_eq!(kinds(&[scroller(json!([0, 0, 393, 2000]), &half)]), ["off_screen", "control_covered"]);
}

#[test]
fn what_is_passed_over_is_counted() {
    let all = window(&[
        text("A long name of a shop", json!({ "cut": true, "max_lines": 1 })),
        text("Paid by card", json!({ "rich": true })),
        text("Balance", json!({ "type": [1.35, 3.1] })),
        text("Total", json!({})),
    ]);
    let read = read("home on phone-largest", Some("home"), &all);
    assert!(read.violations.is_empty(), "{:?}", read.violations);
    assert_eq!((read.shortened, read.rich), (1, 1));
    let held: Vec<_> = read.held_back.iter().map(|held| (held.text.as_str(), held.shown, held.asked)).collect();
    assert_eq!(held, [("Balance", 1.35, 3.1)]);
    assert_eq!(kinds(&[text("Paid by card", json!({ "rich": true, "needs": [90, 41] }))]), ["text_truncation"], "it has to fit like any other");
}

#[test]
fn a_view_that_uikit_put_elsewhere_is_found() {
    let at = |native: Value, moved: bool| text("Balance", json!({ "rust": [20, 100, 100, 20], "native": native, "moved": moved }));
    assert_eq!(kinds(&[at(json!([20, 100, 100, 20]), false)]), NONE);
    assert_eq!(kinds(&[at(json!([20, 100, 60, 20]), false)]), ["native_frame_differs"]);
    assert_eq!(kinds(&[at(json!([20, 140, 100, 20]), true)]), NONE, "motion moved it");
}

#[test]
fn the_route_has_to_be_there_and_hidden_views_are_nobodys_business() {
    let tree = window(&[]);
    let found = read("goals on phone-light", Some("goals"), &tree).violations;
    assert_eq!(found[0].kind, ViolationKind::RouteNotShown);
    let mut hidden = button(10.0, json!({ "touch": [10, 10] }));
    hidden["hidden"] = json!(true);
    assert_eq!(kinds(&[hidden]), NONE);
}

#[test]
fn a_tab_whose_title_uikit_cuts_is_found() {
    let title = json!({ "class": "UITabBarButtonLabel", "frame": [0, 800, 50, 14], "text": "Transactions", "needs": [72, 14], "cut": true });
    assert_eq!(kinds(&[title]), ["text_truncation"]);
}

/// A bar that was given less room than its tabs need stood in 803 pictures, and the audit had nothing to say.
#[test]
fn an_icon_on_its_label_is_found() {
    let tab = |icon: Value, label: Value| {
        json!({ "class": "_UITabButton", "frame": [14, 780, 86, 54], "children": [
            { "class": "UIImageView", "frame": icon },
            { "class": "UITabBarButtonLabel", "frame": label, "text": "Discover", "needs": [46, 13] },
        ] })
    };
    assert_eq!(kinds(&[tab(json!([43, 786, 28, 28]), json!([34, 814, 46, 13]))]), NONE, "below it");
    assert_eq!(kinds(&[tab(json!([20, 792, 20, 20]), json!([48, 795, 46, 15]))]), NONE, "beside it");
    assert_eq!(kinds(&[tab(json!([43, 786, 28, 28]), json!([34, 800, 46, 13]))]), ["icon_on_label"]);
    assert_eq!(kinds(&[tab(json!([43, 786, 28, 28]), json!([48, 795, 20, 13]))]), ["icon_on_label"], "a short one, wholly under it");
    assert_eq!(kinds(&[tab(json!([14, 780, 86, 54]), json!([34, 800, 46, 13]))]), NONE, "a background");
}

/// Whether this computer can show an iOS app. Where it cannot, nothing below is executed, and the gate, which sets
/// `SCION_REQUIRE_IOS`, fails.
fn can_run() -> bool {
    let Err(why) = scion_cli::mac_host::check_target() else { return true };
    assert!(std::env::var_os("SCION_REQUIRE_IOS").is_none(), "SCION_REQUIRE_IOS is set, and nothing was executed: {why}");
    eprintln!("not executed: {why}");
    false
}

/// Strings that only the host in a window on a Mac has, and what looks at it.
const MARKERS: [&str; 3] = ["SCION_MAC_WINDOW", "scion-picture-wanted", "touch_reaches"];

fn hello(release: bool) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut cargo = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cargo.current_dir(&root).args(["build", "-p", "hello-lippie", "--message-format=json", "--target", scion_cli::mac_host::TARGET]);
    if release {
        cargo.arg("--release");
    }
    let out = cargo.output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["target"]["name"] == "hello-lippie")
        .find_map(|line| line["executable"].as_str().map(PathBuf::from))
        .expect("the program")
}

#[test]
#[ignore = "slow: builds an app for this Mac in release"]
fn a_release_build_has_nothing_of_it() {
    if !can_run() {
        return;
    }
    let found = |program: PathBuf| -> Vec<&str> {
        let program = std::fs::read(program).unwrap();
        MARKERS.into_iter().filter(|m| program.windows(m.len()).any(|w| w == m.as_bytes())).collect()
    };
    assert_eq!(found(hello(false)), MARKERS, "the debug build has it, so the search finds it");
    assert_eq!(found(hello(true)), [""; 0]);
}

/// An app with one screen: a fault of each kind when `faulty`, and the same things done right when not.
fn planted(dir: &Path, faulty: bool, port: u16) {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize().unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"planted\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n[dependencies]\nscion = {{ package = \"scion-framework\", path = {:?} }}\n",
            crates.join("scion").display().to_string()
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("src/lib.rs"),
        format!(
            r##"use scion::prelude::*;
const FAULTY: bool = {faulty};
pub fn build_app(rt: &mut Runtime) {{
    rt.build(|cx| {{
        cx.screen(|cx| {{
            cx.vstack(|cx| {{
                let text = cx.text("Three lines of text in a frame that has room for a single one of them, and no more than that.").width(300.0).tag("low");
                if FAULTY {{ text.height(20.0); }}
                let silent = cx.vstack(|_| {{}}).width(60.0).height(60.0).background(0x336699FF).on_tap(|| {{}}).tag("silent");
                if !FAULTY {{ silent.a11y_label("Refresh"); }}
                let side = if FAULTY {{ 20.0 }} else {{ 48.0 }};
                cx.vstack(|_| {{}}).width(side).height(side).background(0x993366FF).a11y_label("Close").on_tap(|| {{}}).tag("tiny");
                cx.zstack(|cx| {{
                    cx.vstack(|_| {{}}).width(100.0).height(60.0).background(0x669933FF).a11y_label("Below").on_tap(|| {{}}).tag("below");
                    let over = cx.vstack(|_| {{}}).width(100.0).height(60.0).a11y_label("Above").on_tap(|| {{}}).tag("over");
                    if !FAULTY {{ over.hidden(true); }}
                }});
            }}).gap(16.0);
            // A request that nobody answers.
            if FAULTY {{ cx.spawn(async {{ let _ = scion::net::fetch(scion::net::Request::get("http://127.0.0.1:{port}/")).await; }}); }}
        }});
    }});
}}
"##
        ),
    )
    .unwrap();
}

#[test]
#[ignore = "slow: builds an app for this Mac twice and shows it"]
fn planted_faults_are_found_in_uikit() {
    use scion_cli::verify::native::{NativeOptions, verify_native};
    if !can_run() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("scion-planted-{}", std::process::id()));
    let looks = vec!["phone-light".to_string()];
    let stored = dir.join("stored");
    let look = |write_baseline| NativeOptions {
        looks: looks.clone(),
        out: Some(dir.join("out")),
        baseline: Some(stored.clone()),
        write_baseline,
        ..NativeOptions::default()
    };

    planted(&dir, false, 0);
    let right = verify_native(&dir, &look(true)).unwrap();
    assert!(right.passed, "{:#?}", right.violations);
    let again = verify_native(&dir, &look(false)).unwrap();
    assert_eq!(again.baseline.as_ref().map(|b| b.same), Some(1), "two runs give the same picture: {:?}", again.baseline);

    // It takes the connection, and says nothing.
    let silent = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    planted(&dir, true, silent.local_addr().unwrap().port());
    let wrong = verify_native(&dir, &look(false)).unwrap();
    let found = |kind: ViolationKind| -> Vec<&str> {
        wrong.violations.iter().filter(|v| v.kind == kind).filter_map(|v| v.tag.as_deref()).collect()
    };
    assert_eq!(found(ViolationKind::TextTruncation), ["low"]);
    assert_eq!(found(ViolationKind::MissingA11yLabel), ["silent"]);
    assert_eq!(found(ViolationKind::TouchTargetTooSmall), ["tiny"]);
    assert_eq!(found(ViolationKind::ControlCovered), ["below"]);
    assert_eq!(wrong.kinds.get("picture_changed"), Some(&1));
    assert!(wrong.scenarios[0].reason.as_ref().is_some_and(|why| why.contains("still waited")), "{:?}", wrong.scenarios[0]);
    assert!(!wrong.passed);
    let _ = std::fs::remove_dir_all(&dir);
}

/// All views of a tree that `keep` wants.
fn views<'a>(view: &'a Value, keep: &dyn Fn(&Value) -> bool, found: &mut Vec<&'a Value>) {
    if view["hidden"] == true {
        return;
    }
    if keep(view) {
        found.push(view);
    }
    for child in view["children"].as_array().into_iter().flatten() {
        views(child, keep, found);
    }
}

/// UIKit's own bars, the appearance of its controls and its sheet, which the host brings in line after a flush. It left
/// them out whenever UIKit had reported a viewport meanwhile that turned out to be the old one, and that is every launch.
#[test]
#[ignore = "slow: builds an app for this Mac and shows it"]
fn what_uikit_draws_is_there_on_the_first_frame() {
    use scion_cli::verify::native::{NativeOptions, verify_native};
    if !can_run() {
        return;
    }
    let out = std::env::temp_dir().join(format!("scion-native-rows-{}", std::process::id()));
    let rows = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native-rows");
    let options = NativeOptions { looks: vec!["phone-light".to_string()], out: Some(out.clone()), ..NativeOptions::default() };
    let report = verify_native(&rows, &options).unwrap();
    let tree = |page: &str| -> Value {
        let file = std::fs::read(out.join(page).join("phone-light.json"));
        let lost = || report.scenarios.iter().find(|scenario| scenario.route == page).and_then(|scenario| scenario.reason.clone());
        serde_json::from_slice(&file.unwrap_or_else(|e| panic!("{page}: {e}: {:?}", lost()))).unwrap()
    };

    let bars = tree("BarsWhite");
    for class in ["UINavigationBar", "UITabBar"] {
        let mut found = Vec::new();
        views(&bars["tree"], &|view| view["class"] == class, &mut found);
        assert_eq!(found.len(), 1, "{class}");
    }

    // In a window that is wide for the system a bar has its icons beside its labels, and a phone's width is no room for that.
    let five = tree("FiveTabs");
    let mut tabs = Vec::new();
    views(&five["tree"], &|view| view["class"] == "_UITabButton", &mut tabs);
    assert!(tabs.len() >= 5, "UIKit's own: {}", tabs.len());
    assert!(tabs.iter().all(|tab| tab["frame"][3].as_f64().unwrap() > 50.0), "each icon stands over its label: {tabs:#?}");
    assert_eq!(report.kinds.get("icon_on_label"), None);

    let dark = tree("DarkApp");
    let mut switches = Vec::new();
    views(&dark["tree"], &|view| view["node"]["kind"] == "Switch", &mut switches);
    assert_eq!(switches.len(), 2);
    assert!(switches.iter().all(|switch| switch["node"]["dark"] == true), "a dark app on a light phone: {switches:#?}");

    // On a Mac it is in a window of its own.
    let sheet = tree("SheetHalf");
    let mut text = Vec::new();
    views(&sheet["sheet"]["tree"], &|view| view["label"] == "A sheet at half height", &mut text);
    assert_eq!(text.len(), 1, "UIKit shows the sheet with its content");

    let task = tree("SlowTask");
    let mut done = Vec::new();
    views(&task["tree"], &|view| view["label"].as_str().is_some_and(|text| text.starts_with("The task is done")), &mut done);
    assert_eq!(done.len(), 1, "the result of a task shows by itself");
    let _ = std::fs::remove_dir_all(&out);
}

/// A title in Japanese, Chinese or Thai is one word to whoever looks for spaces. It was cut in its middle, over room for two lines.
#[test]
#[ignore = "slow: builds an app for this Mac and shows it"]
fn a_title_without_spaces_stands_on_two_lines_in_uikit() {
    use scion_cli::verify::native::{NativeOptions, verify_native};
    if !can_run() {
        return;
    }
    let out = std::env::temp_dir().join(format!("scion-native-scripts-{}", std::process::id()));
    let rows = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native-rows");
    let looks = ["phone-light", "phone-light-largest"].map(str::to_string);
    let options = NativeOptions { screen: Some("Scripts".to_string()), looks: looks.to_vec(), out: Some(out.clone()), ..NativeOptions::default() };
    let report = verify_native(&rows, &options).unwrap();
    assert!(report.passed, "{:#?}", report.violations);
    for look in &looks {
        let tree: Value = serde_json::from_slice(&std::fs::read(out.join(format!("Scripts/{look}.json"))).unwrap()).unwrap();
        let mut titles = Vec::new();
        views(&tree["tree"], &|view| view["node"]["tag"] == "title", &mut titles);
        let lines: Vec<_> = titles.iter().map(|view| view["node"]["lines"].as_u64().unwrap()).collect();
        assert!(lines.len() == 3 && lines.iter().all(|lines| *lines > 1), "{look}: {lines:?}");
    }
    let held: Vec<_> = report.held_back.iter().map(|held| (held.text.as_str(), held.shown, held.pictures)).collect();
    assert_eq!(held, [("No larger than this", 1.35, 1)]);
    let _ = std::fs::remove_dir_all(&out);
}

/// The tree that UIKit has of one screen of `native-rows`.
fn shown(page: &str) -> Value {
    use scion_cli::verify::native::{NativeOptions, verify_native};
    let rows = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native-rows");
    let out = std::env::temp_dir().join(format!("scion-native-{page}-{}", std::process::id()));
    let options = NativeOptions { screen: Some(page.to_string()), looks: vec!["phone-light".to_string()], out: Some(out.clone()), ..NativeOptions::default() };
    let report = verify_native(&rows, &options).unwrap();
    let why = report.scenarios.first().and_then(|scenario| scenario.reason.clone());
    let file = std::fs::read(out.join(page).join("phone-light.json")).unwrap_or_else(|e| panic!("{page}: {e}: {why:?}"));
    let _ = std::fs::remove_dir_all(&out);
    serde_json::from_slice(&file).unwrap()
}

/// The one view with this label that Scion mounted and that is no text. The text in a row has the label of the row.
fn control(tree: &Value, label: &str) -> Value {
    let mut found = Vec::new();
    views(&tree["tree"], &|view| view["label"] == label && view["node"].is_object() && view["node"]["kind"] != "Text", &mut found);
    assert_eq!(found.len(), 1, "`{label}`: {found:#?}");
    found[0].clone()
}

fn frame(view: &Value) -> [f64; 4] {
    std::array::from_fn(|at| view["frame"][at].as_f64().unwrap())
}

fn is_near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1.0
}

/// What is under `label` is over the whole window, and lets no touch through to `below`.
fn covers_the_window(tree: &Value, label: &str, below: &str) {
    let (window, veil) = (frame(&tree["tree"]), frame(&control(tree, label)));
    assert!(veil.iter().zip(&window).all(|(a, b)| is_near(*a, *b)), "`{label}` has {veil:?} of {window:?}");
    let below_it = control(tree, below);
    assert!(below_it["node"]["interactive"] == true && below_it["node"]["touch_reaches"].is_string(), "`{below}` can be touched meanwhile");
}

/// A finger on `control` lands on it, and on nothing over it.
fn is_reached(control: &Value) {
    assert!(control["node"]["interactive"] == true, "`{}` was tried", control["label"]);
    assert!(control["node"]["touch_reaches"].is_null(), "a finger on `{}` reaches {}", control["label"], control["node"]["touch_reaches"]);
}

/// What Scion draws over a page is over all of it, and a finger finds it there. Its place is computed for every platform alike, and
/// that is tested without UIKit. Here it is the view: in front of the page, as large as the window, and not cut off by the view of the
/// page it was called in. This is a Mac and not an iPhone.
#[test]
#[ignore = "slow: builds an app for this Mac and shows it"]
fn a_drawn_sheet_lies_over_its_page_in_uikit() {
    if !can_run() {
        return;
    }
    let sheet = shown("DrawnSheet");
    covers_the_window(&sheet, "Dismiss sheet", "On the page");
    let answer = control(&sheet, "Show results");
    is_reached(&answer);
    let (at, window, foot) = (frame(&answer), frame(&sheet["tree"]), sheet["insets"][1].as_f64().unwrap());
    assert!(at[1] > window[3] / 2.0 && at[1] + at[3] <= window[3] - foot, "its button is at {at:?}, over the lowest {foot} points of {window:?}");
}

/// The same for a menu that is called in the middle of a column. It has to lie over what comes next, and not push it down.
#[test]
#[ignore = "slow: builds an app for this Mac and shows it"]
fn a_drawn_menu_lies_over_its_page_in_uikit() {
    if !can_run() {
        return;
    }
    let menu = shown("DrawnMenu");
    covers_the_window(&menu, "Dismiss menu", "After it");
    let (from, after) = (frame(&control(&menu, "Options")), frame(&control(&menu, "After it")));
    assert!(is_near(after[1], from[1] + from[3] + 16.0), "the menu pushed down what comes after it: {from:?}, {after:?}");
    let item = control(&menu, "Edit");
    is_reached(&item);
    let at = frame(&item);
    assert!(at[1] >= from[1] + from[3] && at[1] < after[1] + after[3], "it opens below its button and over what comes next: {at:?}");
}

/// The program is linked as the app is, so a screen over a plugin shows what it shows on a phone.
#[test]
#[ignore = "slow: builds an app with a plugin for this Mac and shows it"]
fn a_plugin_of_the_app_has_its_native_half() {
    use scion_cli::verify::native::{NativeOptions, verify_native};
    if !can_run() {
        return;
    }
    let out = std::env::temp_dir().join(format!("scion-native-plugin-{}", std::process::id()));
    let probe = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugin-probe");
    let options = NativeOptions { looks: vec!["phone-light".to_string()], out: Some(out.clone()), ..NativeOptions::default() };
    verify_native(&probe, &options).unwrap();
    let tree: Value = serde_json::from_slice(&std::fs::read(out.join("launch/phone-light.json")).unwrap()).unwrap();
    let mut says = Vec::new();
    views(&tree["tree"], &|view| view["node"]["text"].as_str().is_some_and(|text| text.contains("linked, 0 gaps")), &mut says);
    assert_eq!(says.len(), 1, "the plugin is there: {tree}");
    let _ = std::fs::remove_dir_all(&out);
}

/// The scene opens as wide as the screen and shrinks, and the title bar gets its inset later than the window. The app
/// was built for 1440 points once, and its status bar was 100 high.
#[test]
#[ignore = "slow: builds an app for this Mac and shows it"]
fn an_app_in_a_window_is_built_for_the_size_and_insets_of_the_phone() {
    use scion_cli::mac_host::{Running, Window, screenshot, stage};
    if !can_run() {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let bundle = stage(&root, "hello-lippie", &hello(false)).unwrap();
    let dir = std::env::temp_dir().join(format!("scion-window-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let app = Running::start(&bundle, Window::parse("small").unwrap(), &[("SCION_DEVTOOLS", "0".to_string())], None).unwrap();
    // Until the window is on the screen and has settled.
    std::thread::sleep(std::time::Duration::from_secs(3));
    screenshot(&dir.join("app.png")).unwrap();
    assert!(app.is_running());
    drop(app);
    let tree: Value = serde_json::from_slice(&std::fs::read(dir.join("app.json")).unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let number = |value: &Value| value.as_f64().unwrap();
    assert_eq!([number(&tree["built_for"][0]), number(&tree["built_for"][1])], [375.0, 667.0]);
    // A Mac draws the window at 0.77 of its size and rounds it to whole points of its own.
    assert!((number(&tree["window"][0]) - 375.0).abs() <= 2.0, "{}", tree["window"]);
    // The title bar takes 41 points, and the phone's status bar 20.
    assert!(number(&tree["insets"][0]) <= 42.0, "{}", tree["insets"]);
}
