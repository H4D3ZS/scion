//! Native sliders, switches and spinners, and the state assistive technology announces.

use scion_core::{
    A11yRole, A11yState, A11yTree, ControlStyle, EventKind, EventPayload, HandlerId, MutationOp, NodeId, Runtime,
    SemanticsRole, WidgetKind,
};

fn handler(rt: &Runtime, id: NodeId) -> HandlerId {
    rt.get_node(id).unwrap().event_handlers[&EventKind::ValueChanged]
}

/// The values the ops send to `id`'s native control.
fn sent(ops: &[MutationOp], id: NodeId) -> Vec<f32> {
    ops.iter()
        .filter_map(|op| match op {
            MutationOp::SetControl { id: node, control } if *node == id => Some(control.value),
            _ => None,
        })
        .collect()
}

#[test]
fn a_slider_mounts_with_its_range_and_follows_its_signal() {
    let mut rt = Runtime::new();
    let volume = rt.create_signal(30.0);
    let slider = rt.build(|cx| {
        let mut id = NodeId::default();
        cx.screen(|cx| id = cx.slider(volume, 0.0..=100.0).step(5.0).control_colors(0x00FF_00FF, 0, 0).id());
        id
    });
    let ops = rt.flush_mutations();
    assert!(ops.contains(&MutationOp::CreateView { id: slider, kind: WidgetKind::Slider }));
    let expected = ControlStyle {
        value: 30.0,
        min: 0.0,
        max: 100.0,
        step: 5.0,
        active_rgba: 0x00FF_00FF,
        ..ControlStyle::default()
    };
    assert!(ops.contains(&MutationOp::SetControl { id: slider, control: expected }));
    assert!(rt.get_node(slider).unwrap().is_interactive());
    assert_eq!(rt.get_node(slider).unwrap().semantics().role, Some(SemanticsRole::Slider));

    // The app's value is moved onto a step the slider has, and into its range.
    rt.set_signal(volume, 52.0);
    assert_eq!(sent(&rt.flush_mutations(), slider), [50.0]);
    rt.set_signal(volume, 1000.0);
    assert_eq!(sent(&rt.flush_mutations(), slider), [100.0]);
}

#[test]
fn moving_a_slider_does_not_echo_the_value_back() {
    let mut rt = Runtime::new();
    let volume = rt.create_signal(0.0);
    let slider = rt.build(|cx| {
        let mut id = NodeId::default();
        cx.screen(|cx| id = cx.slider(volume, 0.0..=1.0).id());
        id
    });
    rt.flush_mutations();
    for step in 1..=10_u8 {
        let value = f32::from(step) / 10.0;
        rt.dispatch_event(handler(&rt, slider), EventPayload::Value(value));
        assert_eq!(rt.enter(|| volume.get_untracked()), value);
        // An echo would pull the thumb back under a moving finger.
        assert!(rt.flush_mutations().is_empty());
    }
}

#[test]
fn a_switch_the_app_refuses_to_turn_is_put_back() {
    let mut rt = Runtime::new();
    let on = rt.create_signal(false);
    let asked = rt.create_signal(0);
    let switch = rt.build(|cx| {
        let mut id = NodeId::default();
        cx.screen(|cx| {
            id = cx.switch(on).on_value_changed(move |_| asked.update(|n| *n += 1)).id();
        });
        id
    });
    rt.flush_mutations();
    rt.dispatch_event(handler(&rt, switch), EventPayload::Value(1.0));
    assert_eq!(rt.enter(|| (on.get_untracked(), asked.get_untracked())), (false, 1));
    // The native switch has already moved, so it needs telling even though the app's value is as it was.
    assert_eq!(sent(&rt.flush_mutations(), switch), [0.0]);
    assert!(rt.flush_mutations().is_empty());

    // Accepted, the switch is left alone.
    rt.set_signal(on, true);
    assert_eq!(sent(&rt.flush_mutations(), switch), [1.0]);
}

#[test]
fn a_switch_writes_its_signal_and_can_be_disabled() {
    let mut rt = Runtime::new();
    let on = rt.create_signal(false);
    let locked = rt.create_signal(false);
    let switch = rt.build(|cx| {
        let mut id = NodeId::default();
        cx.screen(|cx| {
            id = cx.switch(on).reactive(move |patch| patch.set_control_enabled(!locked.get())).id();
        });
        id
    });
    rt.flush_mutations();
    rt.dispatch_event(handler(&rt, switch), EventPayload::Value(1.0));
    assert!(rt.enter(|| on.get_untracked()));
    assert!(rt.flush_mutations().is_empty());
    assert_eq!(rt.get_node(switch).unwrap().semantics().role, Some(SemanticsRole::Switch));

    rt.set_signal(locked, true);
    let ops = rt.flush_mutations();
    assert!(
        matches!(ops[..], [MutationOp::SetControl { control: ControlStyle { enabled: false, value: 1.0, .. }, .. }]),
        "{ops:?}"
    );
}

#[test]
fn a_test_taps_and_types_as_a_person_would() {
    let mut rt = Runtime::new();
    let on = rt.create_signal(true);
    let volume = rt.create_signal(0.0);
    let name = rt.create_signal(String::new());
    let taps = rt.create_signal(0);
    let [switch, slider, field, button, label] = rt.build(|cx| {
        let mut ids = [NodeId::default(); 5];
        cx.screen(|cx| {
            ids = [
                cx.switch(on).id(),
                cx.slider(volume, 0.0..=10.0).step(2.0).id(),
                cx.text_input(name).id(),
                cx.button("Add").on_tap(move || taps.update(|n| *n += 1)).id(),
                cx.text("Label").id(),
            ];
        });
        ids
    });
    rt.flush_mutations();

    assert!(rt.tap(switch) && rt.tap(button));
    assert_eq!(rt.enter(|| (on.get_untracked(), taps.get_untracked())), (false, 1));
    rt.flush_mutations();
    assert!(rt.tap(switch));
    assert!(rt.enter(|| on.get_untracked()));

    assert!(rt.enter_text(slider, "6.6") && rt.enter_text(field, "Ada"));
    assert_eq!(rt.enter(|| (volume.get_untracked(), name.get_untracked())), (6.0, "Ada".to_owned()));
    assert!(!rt.enter_text(slider, "loud") && !rt.enter_text(slider, "inf"));

    // What takes neither says so.
    assert!(!rt.tap(label) && !rt.tap(slider) && !rt.enter_text(switch, "1") && !rt.enter_text(label, "x"));
    assert!(!rt.tap(NodeId::default()));
}

#[test]
fn a_disabled_control_takes_no_input() {
    let mut rt = Runtime::new();
    let on = rt.create_signal(false);
    let volume = rt.create_signal(0.0);
    let (switch, slider) = rt.build(|cx| {
        let switch = cx.switch(on).control_enabled(false).id();
        (switch, cx.slider(volume, 0.0..=10.0).control_enabled(false).id())
    });
    rt.flush_mutations();
    assert!(!rt.tap(switch) && !rt.enter_text(slider, "5"));
    assert_eq!(rt.enter(|| (on.get_untracked(), volume.get_untracked())), (false, 0.0));
}

#[test]
fn a_removed_slider_ignores_a_late_event() {
    let mut rt = Runtime::new();
    let value = rt.create_signal(0.0);
    let slider = rt.build(|cx| {
        let mut id = NodeId::default();
        cx.screen(|cx| id = cx.slider(value, 0.0..=1.0).id());
        id
    });
    rt.flush_mutations();
    let late = handler(&rt, slider);
    rt.remove_node(slider);
    rt.flush_mutations();
    assert!(!rt.dispatch_event(late, EventPayload::Value(0.7)));
    assert_eq!(rt.enter(|| value.get_untracked()), 0.0);
    assert!(rt.flush_mutations().is_empty());
}

#[test]
fn a11y_state_is_sent_when_it_says_something_and_when_it_changes() {
    let mut rt = Runtime::new();
    let agreed = rt.create_signal(false);
    let (checkbox, plain) = rt.build(|cx| {
        let mut ids = (NodeId::default(), NodeId::default());
        cx.screen(|cx| {
            ids.0 = cx
                .view(|_| {})
                .on_tap(move || agreed.update(|on| *on = !*on))
                .a11y_role(A11yRole::Checkbox)
                .a11y_label("I agree")
                .reactive(move |patch| patch.set_a11y_state(A11yState::checked(agreed.get())))
                .id();
            ids.1 = cx.text("Plain").id();
        });
        ids
    });
    let states = |ops: &[MutationOp]| -> Vec<(NodeId, A11yState)> {
        ops.iter()
            .filter_map(|op| match op {
                MutationOp::SetA11yState { id, state } => Some((*id, state.clone())),
                _ => None,
            })
            .collect()
    };
    let mounted = states(&rt.flush_mutations());
    assert_eq!(mounted, [(checkbox, A11yState::checked(false))]);
    assert_eq!(rt.get_node(plain).unwrap().a11y_state, A11yState::default());

    rt.set_signal(agreed, true);
    assert_eq!(rt.flush_mutations(), [MutationOp::SetA11yState { id: checkbox, state: A11yState::checked(true) }]);
    assert!(rt.flush_mutations().is_empty());
}

#[test]
fn a11y_flags_carry_every_combination() {
    let all = [None, Some(false), Some(true)];
    for checked in all {
        for selected in all {
            for expanded in all {
                let state = A11yState { checked, selected, expanded, value: Some("3 of 5".into()) };
                assert_eq!(A11yState::from_flags(state.flags(), state.value.clone()), state);
            }
        }
    }
    assert_eq!(A11yState::default().flags(), 0);
}

#[test]
fn a_control_never_leaves_its_range() {
    let slider = ControlStyle::slider(10.0..=20.0);
    assert_eq!(slider.value, 10.0);
    assert_eq!([slider.snap(5.0), slider.snap(25.0), slider.snap(13.7)], [10.0, 20.0, 13.7]);
    assert_eq!([slider.snap(f32::NAN), slider.snap(f32::INFINITY)], [10.0, 10.0]);

    // Six does not divide ten: 16 is the last step, and nothing lands between it and the end.
    let stepped = ControlStyle { step: 6.0, ..slider };
    assert_eq!([stepped.snap(12.9), stepped.snap(13.1), stepped.snap(20.0)], [10.0, 16.0, 16.0]);
    let tenths = ControlStyle { step: 0.1, ..ControlStyle::default() };
    assert_eq!([tenths.snap(0.96), tenths.snap(1.0)], [1.0, 1.0]);

    for backwards in [ControlStyle::slider(5.0..=1.0), ControlStyle::slider(0.0..=f32::NAN), ControlStyle::slider(3.0..=3.0)] {
        assert_eq!((backwards.min, backwards.max), (0.0, 1.0));
    }
}

#[test]
fn a11y_tree_group_synthesizes_and_updates_label_and_ignores_hidden_children() {
    let mut rt = Runtime::new();
    let status = rt.create_signal(String::from("Off"));
    let show_extra = rt.create_signal(false);
    let agreed = rt.create_signal(false);
    let (row, decor, overlay) = rt.build(|cx| {
        let mut ids = (NodeId::default(), NodeId::default(), NodeId::default());
        cx.screen(|cx| {
            ids.0 = cx
                .hstack(|cx| {
                    ids.1 = cx.text("Bell icon").a11y_hidden(true).id();
                    cx.vstack(|cx| {
                        cx.text("Notifications");
                        cx.reactive_text(move || status.get());
                        cx.text("Muted").reactive(move |p| p.set_hidden(!show_extra.get()));
                    });
                })
                .a11y_group()
                .a11y_role(A11yRole::Button)
                .reactive(move |p| p.set_a11y_state(A11yState::checked(agreed.get())))
                .on_tap(|| {})
                .id();
            let open = cx.use_state(true);
            ids.2 = cx.overlay(open, true, |cx| {
                cx.text("Sheet content");
            }).id();
        });
        ids
    });

    let ops = rt.flush_mutations();
    assert!(ops.contains(&MutationOp::SetA11yTree { id: row, tree: A11yTree::Group }));
    assert!(ops.contains(&MutationOp::SetA11yTree { id: decor, tree: A11yTree::Hidden }));
    assert!(ops.contains(&MutationOp::SetA11yTree { id: overlay, tree: A11yTree::Modal }));
    assert!(ops.contains(&MutationOp::SetAccessibility {
        id: row,
        label: Some("Notifications, Off".into()),
        role: A11yRole::Button,
        hint: None,
        disabled: false,
        test_id: None,
    }));
    assert_eq!(rt.node_semantics(row).label.as_deref(), Some("Notifications, Off"));
    assert!(rt.is_a11y_hidden(decor));
    assert!(rt.is_inside_a11y_group(decor));
    assert!(!rt.is_inside_a11y_group(row));

    // Updating a child reactive text refreshes the enclosing group's spoken label.
    rt.set_signal(status, String::from("On"));
    let diff = rt.flush_mutations();
    assert!(diff.contains(&MutationOp::SetAccessibility {
        id: row,
        label: Some("Notifications, On".into()),
        role: A11yRole::Button,
        hint: None,
        disabled: false,
        test_id: None,
    }));

    // Showing a hidden child adds it to the group label.
    rt.set_signal(show_extra, true);
    let diff = rt.flush_mutations();
    assert!(diff.contains(&MutationOp::SetAccessibility {
        id: row,
        label: Some("Notifications, On, Muted".into()),
        role: A11yRole::Button,
        hint: None,
        disabled: false,
        test_id: None,
    }));

    // Updating A11yState does not clobber A11yTree::Group.
    rt.set_signal(agreed, true);
    let diff = rt.flush_mutations();
    assert_eq!(diff, [MutationOp::SetA11yState { id: row, state: A11yState::checked(true) }]);
    assert_eq!(rt.get_node(row).unwrap().a11y_tree, A11yTree::Group);
}

#[test]
fn a11y_tree_codes_roundtrip() {
    for tree in [A11yTree::Auto, A11yTree::Group, A11yTree::Modal, A11yTree::Hidden] {
        assert_eq!(A11yTree::from_code(tree.code()), tree);
    }
    assert_eq!(A11yTree::from_code(99), A11yTree::Auto);
}

/// The `test_id` of a search bar or a form field is on the box around it, and text for the box went nowhere.
#[test]
fn text_for_a_box_around_one_field_goes_to_the_field() {
    let mut rt = Runtime::new();
    let text = rt.create_signal(String::new());
    let mut boxes = [NodeId::default(); 2];
    rt.build(|cx| {
        cx.screen(|cx| {
            for (at, fields) in boxes.iter_mut().zip([1, 2]) {
                *at = cx
                    .vstack(move |cx| {
                        for _ in 0..fields {
                            cx.hstack(|cx| {
                                cx.text_input(text);
                            });
                        }
                    })
                    .id();
            }
        });
    });
    rt.flush_mutations();
    assert!(rt.enter_text(boxes[0], "Grace"));
    assert!(!rt.enter_text(boxes[1], "x"), "of two nobody knows which is meant");
    assert_eq!(rt.enter(|| text.get_untracked()), "Grace");
}
