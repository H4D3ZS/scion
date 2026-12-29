//! Requests for native components: what a host declares, refuses and reads, and `set_progress`.

use scion_core::native::{self, part};
use scion_core::{
    A11yState, EventPayload, MutationOp, NodeId, ProgressValue, Runtime, Signal, UiContext, node_id_to_u64,
};

// ---- Declaring and refusing ----

#[test]
fn nothing_is_supported_until_a_host_declares_it() {
    native::declare(&[]);
    for tag in [native::ALERT, native::GLASS, native::SEARCH, "scion:native:popover", "", "my-tag"] {
        assert!(!native::supports(tag), "{tag:?}");
    }
}

#[test]
fn a_declared_base_is_supported_whatever_its_options() {
    native::declare(&[native::MENU, native::GLASS]);
    for tag in [native::MENU, "scion:native:menu:anchor=4294967297", native::GLASS, "scion:glass:thin"] {
        assert!(native::supports(tag), "{tag}");
    }
    // Another component whose name starts the same is another component.
    for tag in [native::CONTEXT_MENU, "scion:native:menu-bar", "scion:native", "scion:glassy", "scion:menu"] {
        assert!(!native::supports(tag), "{tag}");
    }
}

#[test]
fn a_later_declaration_replaces_the_earlier_one() {
    native::declare(&[native::ALERT]);
    native::declare(&[native::SELECT]);
    assert!(!native::supports(native::ALERT));
    assert!(native::supports(native::SELECT));
}

#[test]
fn what_one_thread_declares_is_not_another_threads() {
    native::declare(&[native::ALERT]);
    assert!(!std::thread::spawn(|| native::supports(native::ALERT)).join().unwrap());
}

#[test]
fn a_refusal_is_on_record_and_reported_once() {
    std::thread::spawn(|| {
        assert!(native::refused().is_empty());
        assert!(native::refuse("scion:native:menu:anchor=1", "no such class"));
        assert!(!native::refuse("scion:native:menu:anchor=2", "no such class"), "the same menu elsewhere");
        assert!(native::refuse(native::MENU, "no window"), "another reason is news");
        assert!(native::refuse(native::SHEET, "no such class"), "so is another component");
        let expected = [
            (native::MENU.to_owned(), "no such class"),
            (native::MENU.to_owned(), "no window"),
            (native::SHEET.to_owned(), "no such class"),
        ];
        assert_eq!(native::refused(), expected);
    })
    .join()
    .unwrap();
}

// ---- Reading a request ----

fn hidden_item<'a>(cx: &'a mut UiContext<'_>, label: &str, options: &str) -> scion_core::NodeBuilder<'a> {
    cx.button(label).tag(format!("{}{options}", part::ITEM)).hidden(true)
}

#[test]
fn every_part_reaches_the_model() {
    let mut rt = Runtime::new();
    let (picked, open, level) = (rt.create_signal(0), rt.create_signal(true), rt.create_signal(3.0));
    let (anchor, content, request) = rt.build(|cx| {
        let anchor = cx.button("More").id();
        let mut content = NodeId::default();
        let request = cx
            .view(|cx| {
                cx.text("Title").tag(part::TITLE).hidden(true);
                cx.text("Message").tag(part::MESSAGE).hidden(true);
                hidden_item(cx, "Keep", ":cancel").on_tap(move || picked.set(1));
                hidden_item(cx, "Delete", ":destructive:separated:symbol=trash.fill")
                    .a11y_label("Delete the file")
                    .a11y_state(A11yState::selected(true))
                    .on_tap(move || picked.set(2));
                hidden_item(cx, "Back", ":back").reactive(|patch| patch.set_a11y_disabled(true));
                cx.slider(level, 0.0..=10.0).step(1.0).tag(part::VALUE).hidden(true);
                cx.switch(open).tag(part::OPEN).hidden(true);
                content = cx.view(|_| {}).tag(part::CONTENT).id();
                // Not parts: a node of the app's, and a part of a part.
                cx.view(|cx| {
                    hidden_item(cx, "Nested", "");
                });
            })
            .tag(format!("{}:persistent:anchor={}", native::MENU, node_id_to_u64(anchor)))
            .a11y_label("Actions")
            .a11y_hint("Opens a menu")
            .text_color(0x3366_CCFF)
            .id();
        (anchor, content, request)
    });
    rt.flush_mutations();

    let model = native::read(&rt, request).expect("a request");
    assert_eq!(model.label.as_deref(), Some("Actions"));
    assert_eq!(model.hint.as_deref(), Some("Opens a menu"));
    assert_eq!(model.tint, Some(0x3366_CCFF));
    assert_eq!(model.title.as_deref(), Some("Title"));
    assert_eq!(model.message.as_deref(), Some("Message"));
    assert_eq!(model.content, Some(content));
    assert!(model.flag("persistent") && !model.flag("anchor") && !model.flag("persist"));
    assert_eq!(model.option("anchor"), Some(node_id_to_u64(anchor).to_string().as_str()));
    assert_eq!(model.option("detents"), None);

    let labels: Vec<_> = model.items.iter().map(|item| (item.label.as_str(), item.spoken.as_str())).collect();
    assert_eq!(labels, [("Keep", "Keep"), ("Delete", "Delete the file"), ("Back", "Back")]);
    let [keep, delete, back] = &model.items[..] else { unreachable!() };
    assert!(keep.cancel && !keep.destructive && !keep.separated && !keep.back && keep.enabled && !keep.selected);
    assert!(delete.destructive && delete.separated && delete.selected && !delete.cancel);
    assert_eq!((keep.symbol.as_deref(), delete.symbol.as_deref()), (None, Some("trash.fill")));
    assert!(back.back && !back.enabled);
    assert_eq!(back.tap, None);

    let (control, changed) = model.value.expect("a value");
    assert_eq!((control.value, control.min, control.max, control.step), (3.0, 0.0, 10.0, 1.0));
    let (showing, closed) = model.open.expect("an open part");
    assert!(showing);

    // The handlers are the app's own.
    assert!(rt.dispatch_event(delete.tap.unwrap(), EventPayload::Click));
    assert!(rt.dispatch_event(changed.unwrap(), EventPayload::Value(7.0)));
    assert!(rt.dispatch_event(closed.unwrap(), EventPayload::Value(0.0)));
    assert_eq!((picked.get_untracked(), level.get_untracked(), open.get_untracked()), (2, 7.0, false));

    // And the next read is what the app made of it.
    rt.flush_mutations();
    let model = native::read(&rt, request).unwrap();
    assert_eq!(model.value.unwrap().0.value, 7.0);
    assert!(!model.open.unwrap().0);
}

#[test]
fn an_empty_request_reads_as_empty() {
    let mut rt = Runtime::new();
    let request = rt.build(|cx| cx.view(|_| {}).tag(native::TOOLBAR).id());
    let model = native::read(&rt, request).unwrap();
    assert_eq!(model.tint, None, "no color was set");
    assert!(model.items.is_empty() && model.title.is_none() && model.value.is_none() && model.open.is_none());
}

#[test]
fn what_is_not_a_model_request_has_no_model() {
    let mut rt = Runtime::new();
    let query = rt.create_signal(String::new());
    let nodes = rt.build(|cx| {
        let mut nodes = Vec::new();
        cx.screen(|cx| {
            nodes.push(cx.view(|_| {}).id());
            nodes.push(cx.view(|_| {}).tag("checkout").id());
            nodes.push(cx.view(|_| {}).tag(native::GLASS).id());
            nodes.push(cx.view(|_| {}).tag("scion:native:popover").id());
            nodes.push(cx.text_input(query).tag(native::SEARCH).id());
            nodes.push(cx.text("Not a view").tag(native::ALERT).id());
        });
        nodes
    });
    for id in nodes {
        assert_eq!(native::read(&rt, id), None, "{:?}", rt.get_node(id).unwrap().tag);
    }
}

/// The reason hosts must not collect the parts from the ops: a theme switch rebuilds the app, and
/// the core keeps the ops of hidden subtrees back until they are shown, which parts never are.
#[test]
fn a_rebuild_reaches_the_model_although_no_op_says_so() {
    let build = |rt: &mut Runtime, title: &'static str, seen: Signal<&'static str>| {
        rt.build(|cx| {
            let mut request = NodeId::default();
            cx.screen(|cx| {
                request = cx
                    .view(|cx| {
                        cx.text(title).tag(part::TITLE).hidden(true);
                        hidden_item(cx, title, "").on_tap(move || seen.set(title));
                    })
                    .tag(native::ALERT)
                    .hidden(true)
                    .id();
            });
            request
        })
    };
    let mut old = Runtime::new();
    let seen = old.create_signal("");
    build(&mut old, "Before", seen);
    old.flush_mutations();

    let mut fresh = Runtime::new();
    let seen = fresh.create_signal("");
    let request = build(&mut fresh, "After", seen);
    assert!(fresh.adopt_mounted_from(&old));
    let ops = fresh.flush_mutations();
    assert!(!ops.iter().any(|op| matches!(op, MutationOp::SetText { .. })), "the core holds these back: {ops:?}");

    let model = native::read(&fresh, request).unwrap();
    assert_eq!(model.title.as_deref(), Some("After"));
    assert_eq!(model.items[0].label, "After");
    assert!(fresh.dispatch_event(model.items[0].tap.unwrap(), EventPayload::Click));
    assert_eq!(seen.get_untracked(), "After", "and the handler is the new one");
}

// ---- NodePatch::set_progress ----

fn progress_ops(ops: &[MutationOp], bar: NodeId) -> Vec<ProgressValue> {
    let of = |op: &MutationOp| match op {
        MutationOp::SetProgress { id, value } if *id == bar => Some(*value),
        _ => None,
    };
    ops.iter().filter_map(of).collect()
}

#[test]
fn set_progress_moves_a_mounted_bar_and_lays_nothing_out() {
    let mut rt = Runtime::new();
    let done = rt.create_signal(0.25);
    let bar = rt.build(|cx| {
        cx.progress_bar(ProgressValue::Indeterminate)
            .reactive(move |patch| patch.set_progress(ProgressValue::Determinate(done.get())))
            .id()
    });
    assert_eq!(progress_ops(&rt.flush_mutations(), bar), [ProgressValue::Determinate(0.25)], "at mount");
    rt.clear_layout_dirty();

    done.set(0.5);
    assert_eq!(progress_ops(&rt.flush_mutations(), bar), [ProgressValue::Determinate(0.5)]);
    assert_eq!(rt.get_node(bar).unwrap().progress, Some(ProgressValue::Determinate(0.5)));
    assert!(!rt.is_layout_dirty());

    done.set(0.5);
    assert!(progress_ops(&rt.flush_mutations(), bar).is_empty(), "the same value is not sent again");
}

#[test]
fn set_progress_leaves_other_nodes_alone() {
    let mut rt = Runtime::new();
    let label = rt.build(|cx| {
        cx.text("Loading").reactive(|patch| patch.set_progress(ProgressValue::Determinate(0.5))).id()
    });
    assert!(progress_ops(&rt.flush_mutations(), label).is_empty());
    assert_eq!(rt.get_node(label).unwrap().progress, None);
}
