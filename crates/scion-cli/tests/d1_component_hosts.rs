//! What every wire, host and table says of the widget kinds, compared with their rows in
//! `scion_core::component`.
//!
//! What can be called is called: the codecs, and the browser shell's own functions under Node. A phone's
//! mounter cannot run here, so its source is read, which shows that a view, an event or a property is
//! handled and not that it is handled well. That still takes a device.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::Command;

use scion_cli::context_index::{DECLARED, HOSTS};
use scion_cli::context_native::{WIDGETS, index};
use scion_core::component::{Component, Extent, Hosts, Property};
use scion_core::{Capitals, EventKind, Keyboard, MutationOp, NodeId, TextContent, WidgetKind};

const IOS: &str = "crates/scion-ios/src/mounter.rs";
const ANDROID: &str = "templates/android-runner/src/dev/scion/runner/ScionViewMounter.java";
const WEB: &str = "crates/scion-web/src/shell.rs";

fn read(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The part of `source` from `start` up to `end`.
fn section<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let rest = source.split_once(start).unwrap_or_else(|| panic!("no `{start}`")).1;
    rest.split_once(end).unwrap_or_else(|| panic!("no end of `{start}`")).0
}

/// `RichTextInput` as `RICH_TEXT_INPUT`.
fn screaming(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_uppercase() && !out.is_empty() {
            out.push('_');
        }
        out.push(c.to_ascii_uppercase());
    }
    out
}

fn rows() -> impl Iterator<Item = &'static Component> {
    WidgetKind::ALL.iter().map(|kind| kind.component())
}

/// The hosts that honour `property` on at least one component.
fn somewhere(property: Property) -> Hosts {
    rows().map(|row| row.takes(property)).fold(Hosts::NONE, Hosts::and)
}

const EVENTS: [EventKind; 11] = [
    EventKind::Tap,
    EventKind::TextChanged,
    EventKind::FocusChanged,
    EventKind::Scroll,
    EventKind::Submit,
    EventKind::LongPress,
    EventKind::Swipe,
    EventKind::Refresh,
    EventKind::Pan,
    EventKind::Navigation,
    EventKind::ValueChanged,
];

#[test]
fn every_wire_gives_a_kind_its_number() {
    for &kind in WidgetKind::ALL {
        let code = i32::from(kind.code());
        assert_eq!(scion_android::widget_kind_to_code(kind), code, "{kind:?} in scion-android");
        assert_eq!(scion_android::code_to_widget_kind(code), Ok(kind), "{kind:?} read back in scion-android");

        let ops = vec![MutationOp::CreateView { id: NodeId::default(), kind }];
        let bytes = scion_wasm_abi::encode_mutation_ops(&ops);
        let decoded = scion_wasm_abi::decode_mutation_ops(&bytes);
        assert_eq!(decoded, Ok(ops), "a guest that makes a {kind:?} is refused by the host it runs in");
        assert_eq!(scion_wasm_abi::control_measure(kind) & 0xFFFF, code as u32, "{kind:?} in scion-wasm-abi");
    }
    assert!(scion_android::code_to_widget_kind(WidgetKind::ALL.len() as i32).is_err());
}

/// An installed app takes a patch when the fingerprints match, so a kind it does not know has to change
/// the fingerprint. A number is never given to another kind either: old apps still use it.
#[test]
fn the_fingerprint_names_every_kind() {
    let listed: Vec<String> = rows().map(|row| format!("{}={}", row.name, row.kind.code())).collect();
    let released = "Screen=0,View=1,Text=2,Button=3,TextInput=4,ScrollView=5,LazyList=6,MetalSurface=7,Image=8,\
                    ProgressBar=9,Shimmer=10,WebView=11,RichTextInput=12,PlatformView=13,Slider=14,Switch=15,Spinner=16";
    assert!(listed.join(",").starts_with(released), "a new kind goes at the end of `WidgetKind`");
    let source = read("crates/scion-wasm-abi/src/fingerprint.rs");
    let derived = source.contains("WidgetKind::ALL");
    assert!(derived || source.contains(&format!("widgets:{}\\n", listed.join(","))), "{}", listed.join(","));
}

/// The numbers are written again in Java, and a kind without a `case` is an empty `FrameLayout`.
#[test]
fn the_android_runner_makes_a_view_of_every_kind() {
    let mounter = read(ANDROID);
    let create = section(&mounter, "private void createView(", "\n    }\n");
    for row in rows() {
        let name = format!("KIND_{}", screaming(row.name));
        let constant = format!("private static final int {name} = {};", row.kind.code());
        assert!(mounter.contains(&constant), "ScionViewMounter.java has no `{constant}`");
        assert!(create.contains(&format!("case {name}:")), "createView has no `case {name}`");
    }
    assert_eq!(mounter.matches("static final int KIND_").count(), WidgetKind::ALL.len());
}

/// Runs the functions of the generated loader, not the Rust mounter `dom.rs`: this is what a browser gets.
#[test]
fn the_browser_shell_makes_the_element_of_every_kind() {
    let js = scion_web::generate_web_loader_js("app.wasm", true);
    let make = section(&js, "if (op.op === \"CreateView\") {", "el.dataset.nodeId");
    let controls = section(&js, "function controlElement(", "\n}\n");
    // Constants the two may use.
    let constants: Vec<&str> = js.lines().filter(|line| line.starts_with("const ") && line.ends_with("];")).collect();
    let script = format!(
        "{}\nconst document = {{ createElement: (tag) => ({{ tag, style: {{}}, setAttribute(k, v) {{ this[k] = v; }} }}) }};\n\
         function controlElement({controls}\n}}\n\
         console.log(JSON.stringify([...Array({}).keys()].map((kind) => {{ const op = {{ kind }}; {make} return [el.tag, el.className ?? \"\", el.type ?? el.role ?? \"\"]; }})));",
        constants.join("\n"),
        WidgetKind::ALL.len(),
    );
    let Ok(out) = Command::new("node").args(["-e", &script]).output() else {
        assert!(
            std::env::var_os("SCION_REQUIRE_JVM").is_none(),
            "a gate may not skip this (SCION_REQUIRE_JVM is set), and Node did not run: nothing was compared"
        );
        // On the real stderr: libtest hides what a passing test prints.
        let _ = writeln!(std::io::stderr(), "skipped: the browser shell's elements, because Node did not run");
        return;
    };
    let made: Vec<(String, String, String)> = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}\n{script}", String::from_utf8_lossy(&out.stderr)));
    assert_eq!(made.len(), WidgetKind::ALL.len());
    for (row, (element, class, what)) in rows().zip(made) {
        assert_eq!(element, row.web.class, "{} in the browser shell", row.name);
        assert!(!class.contains("undefined"), "{} has no name in controls.js", row.name);
        if matches!(row.extent, Extent::Fixed(..) | Extent::Wide(..)) {
            assert!(!class.is_empty(), "{} has no class for the stylesheet to draw it by", row.name);
            // What controlElement falls back to is a progress indicator, which nobody can move.
            assert_eq!(what == "progressbar", row.binds.is_none(), "{} is an <{element}> of type or role `{what}`", row.name);
        }
    }
    // The shell says once in the console what does nothing in it.
    let idle: BTreeSet<u8> = rows().filter(|row| !row.works_on.has(Hosts::WEB) && row.works_on != Hosts::NONE).map(|row| row.kind.code()).collect();
    let warned = js.lines().find(|line| line.contains("op.kind") && line.contains("warnUnsupported(op)")).expect("the warning");
    let warned: BTreeSet<u8> = warned.split("op.kind === ").skip(1).filter_map(|rest| rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()).collect();
    assert_eq!(warned, idle, "the kinds that the shell warns of, and those whose row says that they do nothing there");
}

/// Both ways: an event that a row promises is bound by the host, and one that a host binds is in a row.
#[test]
fn a_host_binds_the_events_that_the_rows_promise_and_no_others() {
    // One that is missing from the list above would not be compared at all.
    let source = read("crates/scion-core/src/mutation.rs");
    let declared = section(&source, "pub enum EventKind {", "\n}\n").lines().filter(|line| line.trim().ends_with(',') && !line.contains("//"));
    assert_eq!(declared.count(), EVENTS.len(), "`EVENTS` is not all of `EventKind`");

    let (ios, android, web) = (read(IOS), read(ANDROID), read(WEB));
    let text_view = read("crates/scion-ios/src/mounter/textview.rs");
    let ios = [section(&ios, "    fn bind_event(", "\n    }\n"), section(&text_view, "fn bind_text_view(", "\n    }\n")].concat();
    let android = section(&android, "private void bindEvent(", "\n    }\n");
    let web = section(&web, "}} else if (op.op === \"BindEvent\") {{", "}} else if (op.op !== \"SetContentSize\")");
    for event in EVENTS.into_iter().filter(|event| !event.is_common()) {
        let promised = rows().map(|row| row.raises(event)).fold(Hosts::NONE, Hosts::and);
        let code = scion_android::event_kind_to_code(event);
        let bound = [
            (Hosts::IOS, "ios", ios.contains(&format!("EventKind::{event:?}"))),
            (Hosts::ANDROID, "android", android.contains(&format!("EVENT_{}", screaming(&format!("{event:?}"))))),
            (Hosts::WEB, "web", web.contains(&format!("op.event === {code})"))),
        ];
        for (host, name, bound) in bound {
            assert_eq!(promised.has(host), bound, "{event:?} on {name}: the rows say {}, the mounter {bound}", promised.has(host));
        }
    }
}

/// The op that sets a property. A new property does not compile without one, or without the name of
/// the text trait that carries it.
const fn sent_as(property: Property) -> &'static str {
    match property {
        Property::Entry => "SetTextStyle",
        Property::Text => "SetText",
        Property::Insets => "SetTextInsets",
        Property::Placeholder => "SetPlaceholder",
        Property::PlaceholderColor => "SetImagePlaceholder",
        Property::ReturnKey => "SetReturnKeyType",
        Property::Image => "SetImage",
        Property::Progress => "SetProgress",
        Property::Control => "SetControl",
        Property::Scrolling => "SetScrollAxis",
        Property::Refreshing => "SetRefreshing",
        Property::Rows => "BindListTemplate",
        Property::Page => "LoadWebView",
        Property::PlatformView => "BindPlatformView",
    }
}

/// An op that a row says a host honours is one that the host does something with.
#[test]
fn a_host_applies_the_properties_that_the_rows_promise() {
    let (ios, android, js) = (read(IOS), read(ANDROID), read(WEB));
    let mut seen = BTreeSet::new();
    for property in rows().flat_map(|row| row.takes).map(|(property, _)| *property) {
        // Any host applies the op, so what tells is the trait in it.
        if property == Property::Entry {
            continue;
        }
        let op = sent_as(property);
        if !seen.insert(op) {
            continue;
        }
        let promised = somewhere(property);
        assert!(!promised.has(Hosts::IOS) || ios.contains(&format!("MutationOp::{op} {{")), "{op} on iOS");
        let case = android.split_once(&format!("case OP_{}: {{", screaming(op))).map_or("", |(_, rest)| rest);
        let applied = !case.is_empty() && !case.split("break;").next().is_some_and(|arm| arm.contains("ignored"));
        assert_eq!(promised.has(Hosts::ANDROID), applied, "{op} on Android");
        assert_eq!(promised.has(Hosts::WEB), js.contains(&format!("op.op === \"{op}\"")), "{op} on the web");
    }
    assert!(seen.len() > 10, "{seen:?}");
    assert_eq!(somewhere(Property::Rows), Hosts::NONE, "a host recycles rows now: give LazyList its due");
}

/// What a field is for has no op of its own, so a host can drop it without a word. One whose row says
/// that it honours it reads all four items, and uses the platform's name for every choice.
#[test]
fn a_host_that_reads_what_a_field_is_for_knows_every_choice() {
    let keyboards = Keyboard::ALL.map(|it| (it.name(), it.names()));
    let contents = TextContent::ALL.map(|it| (it.name(), it.names()));
    let capitals = Capitals::ALL.map(|it| (it.name(), it.names()));
    let choices = || keyboards.iter().chain(&contents).chain(&capitals);

    let ios = read("crates/scion-ios/src/mounter/entry.rs");
    assert!(read(IOS).contains("self.set_entry(id, font_family);") && ios.contains("TextEntry::parse(font_family)"));
    for (name, names) in choices() {
        assert!(ios.contains(names.ios), "{name}: `{}` is not in entry.rs", names.ios);
    }

    // Rust decides for Android too, where the core knows what is a secret, and Java applies what it is told.
    let android = read("crates/scion-android/src/entry.rs");
    let applies = read(ANDROID).contains("case OP_ENTRY: {") && android.contains("TextEntry::parse(style.font_family.as_deref())");
    let web = [read(WEB), read("crates/scion-web/src/dom.rs")].concat();
    let honoured = somewhere(Property::Entry);
    let decodes = |items: [&str; 4], source: &str| items.iter().filter(|item| source.contains(*item)).count();
    let java = decodes(["entry.keyboard", "entry.content", "entry.capitals", "entry.corrects"], &android);
    assert_eq!(applies, honoured.has(Hosts::ANDROID), "what Rust reads does not reach Android's field");
    let js = decodes(["inputmode", "autocomplete", "autocapitalize", "autocorrect"], &web);
    assert_eq!((java == 4, java > 0), (honoured.has(Hosts::ANDROID), honoured.has(Hosts::ANDROID)), "android reads {java} of 4");
    assert_eq!((js == 4, js > 0), (honoured.has(Hosts::WEB), honoured.has(Hosts::WEB)), "the web sets {js} of 4");
    for (name, names) in choices() {
        for (host, source, called) in [(Hosts::ANDROID, &android, names.android), (Hosts::WEB, &web, names.web)] {
            if honoured.has(host) {
                let called = called.unwrap_or_else(|| panic!("{name} has no name on {host:?}"));
                assert!(source.contains(called), "{name}: {host:?} never says `{called}`");
            }
        }
    }
}

/// The two functions of each phone that every control goes through tell the controls apart by class, and
/// one they do not know falls through: it never moves, or never says that it was moved.
#[test]
fn both_phones_set_and_hear_every_control() {
    let ios = read("crates/scion-ios/src/mounter/control.rs");
    let java = read("templates/android-runner/src/dev/scion/runner/ScionControls.java");
    let (set, heard) = (section(&ios, "fn set_control(", "\n    }\n"), section(&ios, "fn handle_value_changed(", "\n        }\n"));
    let (apply, listen) = (section(&java, "static void apply(", "\n    }\n"), section(&java, "static void listen(", "\n    }\n"));
    for row in rows().filter(|row| row.takes(Property::Control) != Hosts::NONE) {
        let knows = |code: &str, before: &str, view: scion_core::component::View, after: &str| {
            [view.class, view.own].iter().any(|class| !class.is_empty() && code.contains(&format!("{before}{class}{after}")))
        };
        assert!(knows(set, "downcast_ref::<", row.ios, ">()"), "set_control does not know {}", row.name);
        assert!(knows(apply, "view instanceof ", row.android, ")"), "ScionControls.apply does not know {}", row.name);
        if row.raises(EventKind::ValueChanged) != Hosts::NONE {
            assert!(knows(heard, "downcast_ref::<", row.ios, ">()"), "handle_value_changed does not know {}", row.name);
            assert!(knows(listen, "view instanceof ", row.android, ")"), "ScionControls.listen does not know {}", row.name);
        }
    }
}

/// Where a host honours something on one kind and not on another, the row says so for as long as the
/// host's code has this. Close the gap, and then the row.
#[test]
fn the_gaps_in_the_rows_are_still_in_the_hosts() {
    let field = WidgetKind::TextInput.component();
    let area = WidgetKind::RichTextInput.component();
    for (gap, path, code) in [
        (!area.takes(Property::ReturnKey).has(Hosts::IOS), IOS, "if let Some(field) = view.downcast_ref::<UITextField>() {\n            let ui_kind"),
        (!area.raises(EventKind::Submit).has(Hosts::IOS), IOS, "Return inserts a line break here, so `Submit` in particular never fires."),
        (!field.takes(Property::Refreshing).has(Hosts::ANDROID), ANDROID, "set_refreshing ignored"),
    ] {
        assert!(gap, "the row says that a host does what `{code}` in {path} says it does not");
        assert!(read(path).contains(code), "{path} no longer has `{code}`: does the host do it now?");
    }
}

/// A host that declares a request has to be able to meet it on some kind, and then an app may write it.
#[test]
fn what_a_host_declares_is_asked_for_by_a_kind() {
    for tag in &index().0 {
        let asks: Vec<&str> = rows().filter(|row| row.asks.contains(&tag.tag.as_str())).map(|row| row.name).collect();
        for (host, row) in HOSTS.iter().zip(&tag.hosts) {
            assert!(row.state != DECLARED || !asks.is_empty(), "{host} declares {}, and no kind may carry it", tag.tag);
        }
    }
}

/// `scion_native` answers from this table, and `d2_context_tests` compares it with what the mounters
/// create, so agreeing with it is agreeing with them.
#[test]
fn the_native_tool_answers_from_the_rows() {
    for row in rows() {
        let widget = WIDGETS.iter().find(|widget| widget.kind == row.name).unwrap_or_else(|| panic!("no row for {}", row.name));
        for (host, (class, own), view) in [("ios", widget.ios, row.ios), ("android", widget.android, row.android)] {
            assert_eq!((class, own), (view.class, view.own), "{} on {host}", row.name);
        }
        assert_eq!(widget.web, row.web.class, "{} on the web", row.name);
        let calls: BTreeSet<&str> = row.calls.iter().filter_map(|call| call.split('(').next()).collect();
        assert!(widget.build_with.split(' ').all(|name| calls.contains(name)), "{}: {} and {calls:?}", row.name, widget.build_with);
    }
    assert_eq!(WIDGETS.len(), WidgetKind::ALL.len());
}

#[test]
fn the_reference_has_every_component() {
    let docs = scion_cli::docs::generate_llms_txt();
    let table = section(&docs, "## Widgets (", "\n## ");
    for row in rows() {
        let kind = |line: &&str| line.replace("\\|", "").split('|').nth(2).is_some_and(|cell| cell.trim().starts_with(&format!("`{}`", row.name)));
        let line = table.lines().find(kind);
        let line = line.unwrap_or_else(|| panic!("{} is not in the reference", row.name));
        if row.works_on == Hosts::NONE {
            assert!(!line.contains(&format!("`cx.{}", row.calls[0])), "the reference recommends {}, which works nowhere", row.name);
        }
    }
}

/// `scion-ios` does not build here. Its sizes come from the rows, or are the same numbers.
#[test]
fn ios_measures_the_sizes_of_the_rows() {
    let measure = read("crates/scion-ios/src/measure.rs");
    let sizes = section(&measure, "fn control_size(", "\n    }\n");
    for row in rows() {
        let (Extent::Fixed(_, (width, height)) | Extent::Wide(_, (width, height))) = row.extent else { continue };
        let arm = format!("WidgetKind::{} => ", row.name);
        let derived = sizes.contains(".component()");
        let own = sizes.split_once(&arm).map(|(_, rest)| rest.starts_with(&format!("({width:?}, {height:?})")) || rest.starts_with("*self."));
        assert!(own.unwrap_or(derived), "{} is {width} by {height} on iOS, and measure.rs says otherwise or nothing", row.name);
    }
}
