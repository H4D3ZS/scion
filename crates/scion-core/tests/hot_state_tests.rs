//! Hot-reload state snapshots: keyed signals survive a rebuild into a fresh runtime, changed
//! types fall back to their initial value, and teardown stops everything that could fire.
#![cfg(debug_assertions)]

use scion_core::Runtime;
use scion_core::hot::{HotSnapshot, register_codec};

struct App {
    count: scion_core::Signal<i32>,
    name: scion_core::Signal<String>,
}

fn build(rt: &mut Runtime, label: &str) -> App {
    let count = rt.create_signal(0i32);
    let (name, _) = rt.build(|cx| {
        let name = cx.use_state(String::new());
        cx.screen(|cx| {
            cx.reactive_text(move || format!("Count: {}", count.get()));
            cx.text(label);
        });
        (name, ())
    });
    App { count, name }
}

fn texts(rt: &mut Runtime) -> Vec<String> {
    rt.flush_mutations()
        .into_iter()
        .filter_map(|op| match op {
            scion_core::MutationOp::SetText { text, .. } => Some(text),
            _ => None,
        })
        .collect()
}

#[test]
fn keyed_signals_survive_a_rebuild() {
    let mut old = Runtime::new();
    let app = build(&mut old, "v1");
    old.flush_mutations();
    app.count.set(5);
    app.name.set("Ada".into());
    let snapshot = HotSnapshot::from_bytes(&old.hot_snapshot().to_bytes()).unwrap();
    drop(old);

    let mut fresh = Runtime::new();
    let app = build(&mut fresh, "v2");
    let report = fresh.hot_restore(&snapshot);
    assert_eq!(report.preserved, 2, "{report:?}");
    assert!(report.warnings.is_empty(), "{report:?}");
    let shown = texts(&mut fresh);
    assert!(shown.contains(&"Count: 5".to_string()), "{shown:?}");
    assert!(shown.contains(&"v2".to_string()), "{shown:?}");
    assert_eq!(app.name.get_untracked(), "Ada");
}

#[test]
fn a_changed_type_falls_back_to_the_initial_value() {
    let old = Runtime::new();
    let count = old.create_signal(3i32);
    count.set(9);
    let snapshot = old.hot_snapshot();
    drop(old);

    let fresh_rt = &mut Runtime::new();
    let renamed = fresh_rt.create_signal(String::from("zero"));
    let report = fresh_rt.hot_restore(&snapshot);
    assert_eq!((report.preserved, report.defaulted), (0, 1), "{report:?}");
    assert!(report.warnings[0].contains("type changed i32 -> String"), "{report:?}");
    assert_eq!(renamed.get_untracked(), "zero");
}

#[test]
fn removed_hooks_and_undecodable_values_are_reported() {
    #[derive(Clone, PartialEq, Debug)]
    struct Cart { items: u32 }
    register_codec::<Cart>(|c| format!("items={}", c.items), |raw| raw.strip_prefix("items=")?.parse().ok().map(|items| Cart { items }));

    let old = Runtime::new();
    let cart = old.create_signal(Cart { items: 0 });
    let _gone = old.create_signal(1u8);
    cart.set(Cart { items: 4 });
    let mut snapshot = old.hot_snapshot();
    drop(old);
    // A struct whose fields were renamed no longer decodes.
    for value in snapshot.signals.values_mut() {
        if value.value.starts_with("items=") {
            value.value = "count=4".into();
        }
    }
    let mut fresh = Runtime::new();
    let cart = fresh.create_signal(Cart { items: 0 });
    let report = fresh.hot_restore(&snapshot);
    assert_eq!((report.preserved, report.defaulted, report.unmatched), (0, 1, 1), "{report:?}");
    assert_eq!(cart.get_untracked(), Cart { items: 0 });
    assert_eq!(report.warnings.len(), 2, "{report:?}");
}

#[test]
fn a_new_hook_in_one_component_does_not_shift_another() {
    let build = |rt: &mut Runtime, extra: bool| -> scion_core::Signal<u32> {
        let mut likes = None;
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.vstack(|cx| {
                    if extra {
                        let _ = cx.use_state(0u8);
                    }
                })
                .tag("header");
                cx.vstack(|cx| likes = Some(cx.use_state(0u32))).tag("feed");
            });
        });
        likes.unwrap()
    };
    let mut old = Runtime::new();
    build(&mut old, false).set(12);
    let snapshot = old.hot_snapshot();
    assert!(snapshot.signals.keys().any(|k| k.component == "feed" && k.index == 0), "{snapshot:?}");
    drop(old);

    let mut fresh = Runtime::new();
    let likes = build(&mut fresh, true);
    let report = fresh.hot_restore(&snapshot);
    assert_eq!(likes.get_untracked(), 12, "{report:?}");
    assert!(report.warnings.is_empty(), "{report:?}");
}

#[test]
fn extras_restore_into_the_fresh_runtime() {
    let old = Runtime::new();
    old.register_hot_extra("route", || Some("cart/42".into()), |_, _| Ok(()));
    let snapshot = old.hot_snapshot();
    assert_eq!(snapshot.extras.get("route").map(String::as_str), Some("cart/42"));

    let restored = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let sink = std::rc::Rc::clone(&restored);
    let mut fresh = Runtime::new();
    fresh.register_hot_extra("route", || None, move |_, raw| {
        sink.borrow_mut().push_str(raw);
        Ok(())
    });
    let report = fresh.hot_restore(&snapshot);
    assert_eq!(report.extras, 1);
    assert_eq!(*restored.borrow(), "cart/42");
}

#[test]
fn teardown_cancels_tasks_timers_and_frame_loops() {
    let mut rt = Runtime::new();
    let fired = std::rc::Rc::new(std::cell::Cell::new(0));
    let f = std::rc::Rc::clone(&fired);
    rt.schedule_after(10, move || f.set(f.get() + 1));
    rt.spawn_local(std::future::pending());
    rt.spawn_local(std::future::pending());
    assert_eq!(rt.live_tasks(), 2);
    assert_eq!(rt.hot_teardown(), 2);
    assert_eq!(rt.live_tasks(), 0);
    rt.advance_clock(100);
    assert_eq!(fired.get(), 0, "a cancelled timer fired");
    assert_eq!(rt.clock().pending_count(), 0);
}
