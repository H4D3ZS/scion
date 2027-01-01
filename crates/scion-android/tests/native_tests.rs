//! `scion:native:*` requests up to the Java mounter: what is sent, when, and what is refused. The
//! windows and controls themselves are seen on a device.

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use scion_android::native::{
    COMPONENTS, FLAG_DARK, FLAG_ENABLED, FLAG_PERSISTENT, FLAG_VALUE, ITEM_BACK, ITEM_CANCEL, ITEM_DESTRUCTIVE,
    ITEM_ENABLED, ITEM_SELECTED, ITEM_SEPARATED, NativeRequest, declared,
};
use scion_android::pack::{OP_MOTION, OP_NATIVE};
use scion_android::{
    AndroidFramePacker, EventQueue, HOST_TAGS, PackError, PackedBatch, flush_frame_batch, unpack_batch, unpack_requests,
};
use scion_core::native::{self, part};
use scion_core::{EventPayload, NodeId, Runtime, Signal, UiContext, Viewport, node_id_to_u64};
use scion_layout::{LayoutEngine, MockTextMeasurer};
use scion_ui::kit::popover::MenuItem;
use scion_ui::prelude::{
    AlertDialog, CalendarDate, SheetAction, Theme, TimeOfDay, native_action_sheet, native_calendar_picker,
    native_context_menu, native_date_picker, native_dropdown_menu, native_select_picker, native_time_picker,
};

struct App {
    rt: Runtime,
    layout: LayoutEngine,
    events: EventQueue,
    packer: AndroidFramePacker,
}

impl App {
    fn new(ui: impl FnOnce(&mut UiContext<'_>)) -> Self {
        let mut rt = Runtime::with_viewport(Viewport { width: 375.0, height: 812.0, ..Viewport::default() });
        rt.build(|cx| {
            cx.screen(ui);
        });
        Self { rt, layout: LayoutEngine::new(), events: EventQueue::new(), packer: AndroidFramePacker::new() }
    }

    fn flush(&mut self) -> PackedBatch {
        let mut measurer = MockTextMeasurer::default();
        flush_frame_batch(&mut self.rt, &mut self.layout, &mut measurer, &mut self.events, &mut self.packer)
    }

    fn requests(&mut self) -> Vec<NativeRequest> {
        unpack_requests(&self.flush()).expect("decodes")
    }
}

#[derive(Clone, Copy)]
struct Alert {
    open: Signal<bool>,
    deleted: Signal<u32>,
    title: Signal<&'static str>,
    node: NodeId,
}

/// An alert, as the contract has `AlertDialog::mount_native` build one. With `stubborn` the app never
/// closes it.
fn alert(stubborn: bool) -> (App, Alert) {
    let out = Rc::new(Cell::new(None));
    let built = Rc::clone(&out);
    let app = App::new(move |cx| {
        let mut alert = Alert {
            open: cx.create_signal(false),
            deleted: cx.create_signal(0),
            title: cx.create_signal("Delete the file?"),
            node: NodeId::default(),
        };
        alert.node = cx
            .view(move |cx| {
                cx.reactive_text(move || alert.title.get().to_string()).tag(part::TITLE).hidden(true);
                cx.text("It cannot be undone.").tag(part::MESSAGE).hidden(true);
                cx.button("Keep").tag("scion:part:item:cancel").hidden(true).on_tap(move || alert.open.set(false));
                cx.button("Delete")
                    .tag("scion:part:item:destructive")
                    .a11y_label("Delete the file")
                    .hidden(true)
                    .on_tap(move || {
                        alert.deleted.update(|n| *n += 1);
                        if !stubborn {
                            alert.open.set(false);
                        }
                    });
                cx.switch(alert.open).tag(part::OPEN).hidden(true);
            })
            .tag("scion:native:alert:persistent")
            .hidden(true)
            .id();
        built.set(Some(alert));
    });
    (app, out.get().expect("built"))
}

#[test]
fn a_request_arrives_whole_and_only_when_it_says_something_new() {
    let (mut app, alert) = alert(false);
    let [request] = &app.requests()[..] else { panic!("one request") };
    assert_eq!(request.component, 1);
    assert_eq!(request.flags, FLAG_PERSISTENT);
    assert_eq!(request.title.as_deref(), Some("Delete the file?"));
    assert_eq!(request.message.as_deref(), Some("It cannot be undone."));
    let [keep, delete] = &request.items[..] else { panic!("{:?}", request.items) };
    assert_eq!((&keep.label[..], keep.flags), ("Keep", ITEM_CANCEL | ITEM_ENABLED));
    assert_eq!((&delete.label[..], delete.flags), ("Delete", ITEM_DESTRUCTIVE | ITEM_ENABLED));
    assert_eq!(delete.spoken, "Delete the file");
    assert!(matches!(request.open, Some((false, handler)) if handler != 0));

    assert_eq!(app.requests(), [], "nothing new");
    alert.title.set("Delete both?");
    alert.open.set(true);
    let [request] = &app.requests()[..] else { panic!("one request") };
    assert_eq!(request.title.as_deref(), Some("Delete both?"));
    assert!(matches!(request.open, Some((true, _))));

    // The user confirms: one handler runs, and Java is told that it is closed.
    app.events.push(request.items[1].tap, EventPayload::Click);
    let [request] = &app.requests()[..] else { panic!("one request") };
    assert_eq!(alert.deleted.get_untracked(), 1);
    assert!(matches!(request.open, Some((false, _))));
}

/// Java has already closed the alert, and nothing in Rust changed to show that it should not have.
#[test]
fn a_request_is_sent_again_when_the_app_does_not_take_the_users_choice_over() {
    let (mut app, alert) = alert(true);
    alert.open.set(true);
    let first = app.requests();
    app.events.push(first[0].items[1].tap, EventPayload::Click);
    assert_eq!(app.requests(), first, "the same again, so that it opens again");
    assert_eq!(alert.deleted.get_untracked(), 1);
    assert_eq!(app.requests(), [], "once");
}

#[test]
fn closing_by_back_or_outside_reaches_the_apps_signal() {
    let (mut app, alert) = alert(false);
    alert.open.set(true);
    let (_, closed) = app.requests()[0].open.expect("presented");
    app.events.push(closed, EventPayload::Value(0.0));
    app.flush();
    assert!(!alert.open.get_untracked());
    assert_eq!(alert.deleted.get_untracked(), 0, "and runs no choice");
}

#[test]
fn a_removed_request_is_not_read_again() {
    let (mut app, alert) = alert(false);
    assert_eq!(app.requests().len(), 1);
    app.rt.remove_node(alert.node);
    app.flush();
    alert.title.set("Gone");
    assert_eq!(app.requests(), []);
}

/// A dialog follows the app's light or dark, so a change of it is news even when no part changed.
#[test]
fn a_value_travels_with_its_range_and_the_apps_appearance() {
    let mut app = App::new(|cx| {
        let day = cx.create_signal(20_000.0);
        cx.view(move |cx| {
            cx.slider(day, 19_000.0..=21_000.0).step(1.0).tag(part::VALUE).hidden(true);
        })
        .tag(native::DATE)
        .a11y_label("Due");
    });
    let [request] = &app.requests()[..] else { panic!("one request") };
    assert_eq!((request.component, request.flags), (6, FLAG_VALUE | FLAG_ENABLED));
    assert_eq!(request.value, [20_000.0, 19_000.0, 21_000.0, 1.0]);
    assert_eq!(request.label.as_deref(), Some("Due"));
    let picked = request.value_handler;
    app.events.push(picked, EventPayload::Value(20_500.0));
    assert_eq!(app.requests()[0].value[0], 20_500.0);

    let viewport = app.rt.viewport();
    app.rt.set_viewport(Viewport { dark_mode: true, width: 380.0, ..viewport });
    assert_eq!(app.requests()[0].flags & FLAG_DARK, FLAG_DARK);
}

#[test]
fn a_menu_knows_its_anchor_and_its_choices() {
    let anchor = Rc::new(Cell::new(NodeId::default()));
    let out = Rc::clone(&anchor);
    let mut app = App::new(move |cx| {
        let node = cx.button("More").id();
        out.set(node);
        cx.view(|cx| {
            cx.button("Copy").tag("scion:part:item:symbol=doc.on.doc").hidden(true).on_tap(|| {});
            cx.button("Move").tag("scion:part:item:separated").hidden(true).reactive(|patch| patch.set_a11y_disabled(true));
        })
        .tag(format!("{}:anchor={}", native::MENU, node_id_to_u64(node)))
        .hidden(true);
    });
    let [request] = &app.requests()[..] else { panic!("one request") };
    assert_eq!((request.component, request.anchor), (3, Some(anchor.get())));
    assert_eq!(request.items[0].symbol.as_deref(), Some("doc.on.doc"));
    assert_eq!(request.items[1].flags, ITEM_SEPARATED, "disabled, in a group of its own");
    assert_eq!(request.items[1].tap, 0);
}

/// Silence is what hid the missing tags. A request that cannot be honoured is on record.
#[test]
fn what_android_cannot_mount_is_refused_and_stays_a_plain_view() {
    let mut app = App::new(|cx| {
        cx.view(|_| {}).tag("scion:native:tab-bar");
        cx.view(|_| {}).tag("scion:native:teleporter");
        cx.view(|_| {}).tag(native::MENU);
        cx.text("Not a view").tag(native::ALERT);
        cx.view(|_| {}).tag(native::SEARCH);
        cx.view(|_| {}).tag(native::SHEET_CONTENT);
        cx.view(|_| {}).tag("scion:safe-top");
        cx.view(|_| {}).tag("card");
    });
    assert_eq!(app.requests(), []);
    let refused: Vec<String> = native::refused().into_iter().map(|(tag, _)| tag).collect();
    assert_eq!(
        refused,
        ["scion:native:tab-bar", "scion:native:teleporter", native::MENU, native::ALERT, native::SEARCH, native::SHEET_CONTENT]
    );
}

#[test]
fn a_request_goes_after_the_frame_and_before_its_motion() {
    let (mut app, _) = alert(false);
    let batch = app.flush();
    let request = batch.opcodes.iter().position(|op| *op == OP_NATIVE).expect("sent");
    let ops = unpack_batch(&batch).expect("the rest still decodes");
    assert!(!ops.is_empty());
    assert!(!batch.opcodes[..request].contains(&OP_MOTION));
}

#[test]
fn a_malformed_request_is_refused() {
    let mut whole = PackedBatch::default();
    let request = {
        let (mut app, _) = alert(false);
        app.requests().remove(0)
    };
    request.encode(&mut whole);
    assert_eq!(unpack_requests(&whole), Ok(vec![request]));
    for length in 1..whole.opcodes.len() {
        let cut = PackedBatch { opcodes: whole.opcodes[..length].to_vec(), ..whole.clone() };
        assert_eq!(unpack_requests(&cut), Err(PackError::UnexpectedEndOfOpcodes), "{length}");
    }
    let mut endless = whole.clone();
    endless.opcodes[18] = i32::MAX;
    assert_eq!(unpack_requests(&endless), Err(PackError::UnexpectedEndOfOpcodes));
    endless.opcodes[18] = -1;
    assert_eq!(unpack_requests(&endless), Err(PackError::InvalidLength(-1)));
    let mut nameless = whole;
    nameless.strings.clear();
    assert!(matches!(unpack_requests(&nameless), Err(PackError::InvalidStringIndex(_))));
}

/// Declaring is a promise that Java keeps, so each side is checked against the other.
#[test]
fn the_runner_mounts_everything_that_is_declared_and_nothing_else_is() {
    let java = |class: &str| {
        let path = format!("../../templates/android-runner/src/dev/scion/runner/{class}.java");
        fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)).expect("a runner source")
    };
    let natives = java("ScionNative");
    let constant = |name: &str, value: i32| {
        let line = format!("static final int {name} = {value};");
        assert!(natives.contains(&line), "ScionNative misses `{line}`");
    };
    for (base, number) in COMPONENTS {
        let name = base.trim_start_matches("scion:native:").replace('-', "_").to_uppercase();
        constant(&name, number);
    }
    for (name, bit) in [
        ("FLAG_VALUE", FLAG_VALUE),
        ("FLAG_PERSISTENT", FLAG_PERSISTENT),
        ("FLAG_ENABLED", FLAG_ENABLED),
        ("FLAG_DARK", FLAG_DARK),
        ("ITEM_CANCEL", ITEM_CANCEL),
        ("ITEM_DESTRUCTIVE", ITEM_DESTRUCTIVE),
        ("ITEM_SEPARATED", ITEM_SEPARATED),
        ("ITEM_BACK", ITEM_BACK),
        ("ITEM_ENABLED", ITEM_ENABLED),
        ("ITEM_SELECTED", ITEM_SELECTED),
    ] {
        constant(name, bit);
    }
    for class in ["AlertDialog.Builder(", "DatePickerDialog(", "TimePickerDialog(", "PopupMenu(", "Spinner(", "CalendarView("] {
        assert!(natives.contains(&format!("new {class}")), "ScionNative never makes a {class}..)");
    }

    native::declare(&declared());
    for (base, _) in COMPONENTS {
        assert!(native::supports(base), "{base}");
    }
    for tag in HOST_TAGS {
        assert!(native::supports(tag), "{tag}");
    }
    for custom in [native::SHEET, native::SEGMENTED, native::STEPPER, native::TAB_BAR, native::NAV_BAR, native::TOOLBAR, native::SHEET_CONTENT] {
        assert!(!native::supports(custom), "{custom} is drawn on Android");
    }
    native::declare(&[]);
    let bridge = fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/jni_bridge.rs")).unwrap();
    let declares = bridge.find("scion_core::native::declare(&crate::native::declared());").expect("declared at launch");
    assert!(declares < bridge.find("scion_core::host::set_props(props);").unwrap(), "before the app is built");

    // A window outlives its views, and leaks the activity unless it is taken down with them.
    let mounter = java("ScionViewMounter");
    assert!(mounter.contains("natives.forget(id);") && mounter.contains("natives.release();"));
}

/// Every component through the function an app calls. Undeclared, each builds its drawn form and asks
/// for nothing, which is what a hot-reload guest and the web get.
#[test]
fn the_public_components_ask_for_all_that_android_mounts() {
    let screen = |cx: &mut UiContext<'_>| {
        let theme = Theme::light();
        let open = cx.create_signal(false);
        let choice = cx.create_signal(1usize);
        let day = cx.create_signal(CalendarDate { year: 2026, month: 12, day: 28 });
        let time = cx.create_signal(TimeOfDay { hour: 18, minute: 5 });
        let days = CalendarDate { year: 2026, month: 1, day: 1 }..=CalendarDate { year: 2027, month: 12, day: 31 };
        let rows = [MenuItem::new("Copy"), MenuItem::new("Delete").destructive()];
        let anchor = cx.button("More").id();
        AlertDialog::new("Sure?", "Really?", theme).mount_native(cx, open, || {});
        native_action_sheet(cx, open, "Photo", vec![SheetAction::new("Take", || {})], "Cancel", theme);
        native_dropdown_menu(cx, "More", open, anchor, &rows, theme, |_| {});
        native_context_menu(cx, "More", open, anchor, &rows, theme, |_| {});
        native_select_picker(cx, "Size", &["S", "M", "L"], choice, theme);
        native_date_picker(cx, "Due", day, days.clone(), theme);
        native_time_picker(cx, "At", time, theme);
        native_calendar_picker(cx, "Day", day, days, theme);
    };
    assert_eq!(App::new(screen).requests(), []);

    native::declare(&declared());
    let requests = App::new(screen).requests();
    native::declare(&[]);
    let mounted: Vec<i32> = requests.iter().map(|request| request.component).collect();
    assert_eq!(mounted, COMPONENTS.map(|(_, number)| number));
    assert_eq!(native::refused(), [], "and nothing was refused");
    for request in &requests {
        match request.component {
            1..=4 => assert!(request.open.is_some_and(|(_, handler)| handler != 0), "{request:?}"),
            5 => assert_eq!(request.items.iter().position(|item| item.flags & ITEM_SELECTED != 0), Some(1)),
            _ => assert!(request.value_handler != 0 && request.label.is_some(), "{request:?}"),
        }
        assert!(request.items.iter().all(|item| item.tap != 0), "{request:?}");
        assert_eq!(request.anchor.is_some(), [3, 4].contains(&request.component));
    }
    assert_eq!(requests[5].value[0], 20_815.0, "2026-12-28, in days");
    assert_eq!(requests[6].value[0], (18 * 60 + 5) as f32);
}
