//! The Rust half over a native half that the test writes. Tier: host test. Nothing here has drawn a control.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use scion_core::{NodeBuilder, NodeId, Runtime, UiContext, WidgetKind};
use scion_plugin_material_expressive::{ADAPTER, Expressive, LIBRARY, NativeFailure, Outcome, ScriptedNative};
use serde_json::{Value, json};

fn native() -> ScriptedNative {
    ScriptedNative::new().with_table_of(ADAPTER).stays_open("changes")
}

fn shown(rt: &Runtime, id: NodeId) -> Value {
    let node = rt.get_node(id).expect("mounted");
    assert_eq!(node.kind, WidgetKind::PlatformView);
    serde_json::from_str(&node.platform_params).expect("JSON")
}

/// Mounts one control and gives the runtime, its node and the native half.
fn mounted(
    rt: &mut Runtime,
    build: impl FnOnce(&Expressive, &mut UiContext<'_>) -> Result<NodeId, NativeFailure>,
) -> (NodeId, Arc<ScriptedNative>) {
    let (material, native) = Expressive::scripted(0x6750_A4FF, native());
    assert!(material.support().gaps().is_empty(), "both halves have one table: {:?}", material.support().gaps());
    let mut id = None;
    rt.build(|cx| {
        cx.screen(|cx| id = Some(build(&material, cx).expect("mounted")));
    });
    rt.flush_mutations();
    (id.expect("built"), native)
}

fn id(node: NodeBuilder<'_>) -> NodeId {
    node.id()
}

#[test]
fn a_choice_reaches_the_signal_and_the_signal_reaches_the_control() {
    let mut rt = Runtime::new();
    let size = rt.create_signal(1usize);
    let (node, native) = mounted(&mut rt, |m, cx| m.segmented(cx, "Size", &["S", "M", "L"], size).map(id));
    let first = shown(&rt, node);
    assert_eq!((&first["labels"], &first["selected"], &first["label"]), (&json!(["S", "M", "L"]), &json!(1), &json!("Size")));
    assert_eq!(first["look"], json!({ "accent": 0xFF67_50A4_u32, "dark": false, "rtl": false }));

    assert!(native.emit("changes", json!({ "value": 2.0 })));
    rt.flush_mutations();
    rt.flush_mutations();
    assert_eq!(rt.enter(|| size.get_untracked()), 2);
    assert_eq!(shown(&rt, node)["selected"], json!(2));

    size.set(0);
    rt.flush_mutations();
    assert_eq!(shown(&rt, node)["selected"], json!(0));

    for nonsense in [3.0, -1.0] {
        native.emit("changes", json!({ "value": nonsense }));
        rt.flush_mutations();
        assert_eq!(rt.enter(|| size.get_untracked()), 0);
    }
}

/// The control has moved already when it reports. An app that stays where it is has to say so again, or the two differ.
#[test]
fn a_control_that_the_app_overruled_is_told_again() {
    let mut rt = Runtime::new();
    let asked = Rc::new(Cell::new(None));
    let heard = Rc::clone(&asked);
    let tabs = [("house", "Home"), ("magnifyingglass", "Search")];
    let (node, native) = mounted(&mut rt, |m, cx| m.tab_bar(cx, &tabs, || 0, move |index| heard.set(Some(index))).map(id));
    let before = shown(&rt, node);
    assert!(native.emit("changes", json!({ "value": 1.0 })));
    rt.flush_mutations();
    rt.flush_mutations();
    assert_eq!(asked.get(), Some(1));
    let after = shown(&rt, node);
    assert_eq!(after["selected"], json!(0));
    assert_ne!(before, after, "the same words would not be sent");
    for tab in after["tabs"].as_array().expect("tabs") {
        assert!(tab["icon"].as_str().is_some_and(|path| path.starts_with('M')), "{tab}");
    }
}

/// The library ends the app for a value between two steps, and for a range that is not made of them.
#[test]
fn a_slider_is_never_told_what_its_library_would_end_the_app_for() {
    let mut rt = Runtime::new();
    let level = rt.create_signal(3.4f32);
    let (node, half) = mounted(&mut rt, |m, cx| m.slider(cx, "Level", level, 0.0..=10.0, 1.0).map(id));
    assert_eq!(shown(&rt, node)["value"], json!(3.0));
    for (said, expected) in [(99.0, 10.0), (-5.0, 0.0), (f32::NAN, 0.0), (6.6, 7.0)] {
        level.set(said);
        rt.flush_mutations();
        assert_eq!(shown(&rt, node)["value"], json!(expected), "{said}");
    }
    half.emit("changes", json!({ "value": 4.0 }));
    rt.flush_mutations();
    assert_eq!(rt.enter(|| level.get_untracked()), 4.0);

    for (range, step) in [(0.0..=10.0, 3.0), (5.0..=5.0, 1.0), (0.0..=1.0, -0.5), (0.0..=f32::NAN, 0.0)] {
        let mut rt = Runtime::new();
        let level = rt.create_signal(0.0f32);
        let (material, _) = Expressive::scripted(0, native());
        rt.build(|cx| {
            let refused = material.slider(cx, "Level", level, range.clone(), step).map(id);
            assert_eq!(refused.expect_err("refused").code, "bad_range", "{range:?} in steps of {step}");
        });
    }
}

#[test]
fn a_switch_a_bar_and_a_shape_say_what_they_show() {
    let mut rt = Runtime::new();
    let on = rt.create_signal(false);
    let (node, native) = mounted(&mut rt, |m, cx| m.switch(cx, "Wi-Fi", on).map(id));
    assert_eq!(shown(&rt, node)["on"], json!(false));
    native.emit("changes", json!({ "value": 1.0 }));
    rt.flush_mutations();
    assert!(rt.enter(|| on.get_untracked()));

    let mut rt = Runtime::new();
    let done = rt.create_signal(None::<f32>);
    let (node, _) = mounted(&mut rt, |m, cx| m.progress(cx, "Upload", move || done.get()).map(id));
    assert_eq!(shown(&rt, node)["fraction"], Value::Null);
    done.set(Some(1.5));
    rt.flush_mutations();
    assert_eq!(shown(&rt, node)["fraction"], json!(1.0));

    let mut rt = Runtime::new();
    let (node, _) = mounted(&mut rt, |m, cx| m.loading(cx, "Loading").map(id));
    assert_eq!(shown(&rt, node)["label"], json!("Loading"));
}

/// Where there is no native half the app is told, and there is no empty box where a control would be.
#[test]
fn without_the_native_half_nothing_is_mounted() {
    let mut rt = Runtime::new();
    let on = rt.create_signal(false);
    let material = Expressive::new(0);
    rt.build(|cx| {
        cx.screen(|cx| {
            let failure = material.switch(cx, "Wi-Fi", on).map(id).expect_err("there is none on a computer");
            assert_eq!(failure.outcome, Outcome::Blocked);
            assert!(material.tab_bar(cx, &[("house", "Home")], || 0, |_| {}).is_err());
        });
    });
    assert!(rt.nodes().all(|(_, node)| node.kind != WidgetKind::PlatformView));
}

#[test]
fn a_sheet_answers_with_the_choice_or_says_that_there_was_none() {
    let closed = NativeFailure::new(Outcome::NotExecuted, "dismissed", "closed");
    for (native, expected) in [(native().answers("choose", json!({ "index": 1 })), Ok(1)), (native().refuses("choose", closed.clone()), Err(closed))] {
        let (material, native) = Expressive::scripted(0, native);
        let mut rt = Runtime::new();
        let mut reply = None;
        rt.build(|cx| reply = Some(material.choose(cx, "Sort by", &["Name", "Date"])));
        assert_eq!(reply.expect("asked").wait(), expected);
        assert_eq!(native.calls()[0].1["labels"], json!(["Name", "Date"]));
    }
}

/// What makes it cost nothing where it is not asked for: it is a plugin, the library is named in its manifest alone, and the
/// runner that every app carries does not know of it.
#[test]
fn an_app_without_the_plugin_has_nothing_of_it() {
    assert!(include_str!("../scion-plugin.toml").contains(LIBRARY));
    let runner = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates/android-runner/src/dev/scion/runner");
    for entry in std::fs::read_dir(runner).expect("the runner") {
        let path = entry.expect("a source").path();
        let source = std::fs::read_to_string(&path).expect("text");
        for word in ["com.google.android.material", "import androidx", "expressive", "Expressive"] {
            assert!(!source.contains(word), "{} names {word}", path.display());
        }
    }
}
