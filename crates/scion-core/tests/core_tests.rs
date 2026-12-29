use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use scion_core::{
    ContainerKind, EventKind, EventPayload, Frame, Insets, KeyboardBehavior, MutationOp, NodeId,
    NodePatch, Runtime, ScrollAxis, Signal, Size, SizeClass, Viewport, WidgetKind, node_id_from_i32_pair,
    node_id_from_u64, node_id_to_i32_pair, node_id_to_u64,
};

/// Looking up the selected row of a list reads one signal inside another's `with`.
#[test]
fn with_closure_may_read_and_write_other_signals() {
    let mut rt = Runtime::new();
    let rows: Signal<Vec<u32>> = rt.create_signal(vec![7, 8]);
    let selected: Signal<Option<u32>> = rt.create_signal(Some(8));
    let reads: Signal<u32> = rt.create_signal(0);
    let mut label = NodeId::default();
    rt.build(|cx| {
        label = cx
            .reactive_text(move || rows.with(|r| format!("{:?}", r.iter().find(|id| Some(**id) == selected.get()))))
            .id();
    });
    assert_eq!(rt.get_node(label).and_then(|n| n.text.clone()).as_deref(), Some("Some(8)"));
    rt.flush_mutations();

    selected.set(Some(9));
    assert!(rt.dirty_nodes().contains(&label), "a read inside with() is tracked");
    rows.with(|r| {
        reads.set(r.len() as u32);
        rows.set(vec![1]);
        assert_eq!(r, &[7, 8], "the closure keeps the value it was given");
    });
    assert_eq!((reads.get(), rows.get()), (2, vec![1]));
}

/// `.reactive(..)` on a `reactive_text` or `text_input` used to drop the text binding.
#[test]
fn a_second_reactive_closure_keeps_the_first() {
    let mut rt = Runtime::new();
    let error: Signal<String> = rt.create_signal(String::new());
    let mut ids = Vec::new();
    rt.build(|cx| {
        let hide = move |patch: &mut NodePatch<'_>| patch.set_hidden(error.with(String::is_empty));
        ids.push(cx.reactive_text(move || error.get()).reactive(hide).id());
        ids.push(cx.text_input(error).reactive(hide).id());
    });
    rt.flush_mutations();
    error.set("Too short".into());
    rt.flush_mutations();
    for id in ids {
        let node = rt.get_node(id).expect("node");
        assert_eq!(node.text.as_deref(), Some("Too short"), "{:?}", node.kind);
        assert!(!node.visibility.hidden);
    }
}

#[test]
fn mutating_signal_i32_marks_only_subscribed_nodes_dirty() {
    let mut rt = Runtime::new();
    let count: Signal<i32> = rt.create_signal(0);
    let other: Signal<i32> = rt.create_signal(100);

    let mut screen_id = NodeId::default();
    let mut static_title_id = NodeId::default();
    let mut count_label_id = NodeId::default();
    let mut other_label_id = NodeId::default();
    let mut button_id = NodeId::default();

    rt.build(|cx| {
        screen_id = cx
            .screen(|cx| {
                static_title_id = cx.text("Hello Lippie").font_size(24.0).id();
                count_label_id = cx
                    .reactive_text(move || format!("Count: {}", count.get()))
                    .font_size(18.0)
                    .id();
                other_label_id = cx
                    .reactive_text(move || format!("Other: {}", other.get()))
                    .id();
                button_id = cx
                    .button("Increment")
                    .on_tap(move || count.update(|v| *v += 1))
                    .id();
            })
            .avoid_keyboard(KeyboardBehavior::PadBottom)
            .id();
    });

    // Initial mount flushes full creation tree.
    let initial_ops = rt.flush_mutations();
    assert!(initial_ops.contains(&MutationOp::CreateView {
        id: screen_id,
        kind: WidgetKind::Screen,
    }));
    assert!(initial_ops.contains(&MutationOp::SetText {
        id: count_label_id,
        text: "Count: 0".to_string(),
    }));
    assert!(rt.dirty_nodes().is_empty());

    // Mutate `count` — ONLY `count_label_id` must be marked dirty!
    count.set(42);

    let dirty = rt.dirty_nodes();
    let expected: BTreeSet<NodeId> = [count_label_id].into_iter().collect();
    assert_eq!(dirty, expected);
    assert!(!rt.is_node_dirty(screen_id));
    assert!(!rt.is_node_dirty(static_title_id));
    assert!(!rt.is_node_dirty(other_label_id));
    assert!(!rt.is_node_dirty(button_id));

    // Flushing emits ONLY the single SetText delta for `count_label_id`.
    let diff_ops = rt.flush_mutations();
    assert_eq!(
        diff_ops,
        vec![MutationOp::SetText {
            id: count_label_id,
            text: "Count: 42".to_string(),
        }]
    );
    assert!(rt.dirty_nodes().is_empty());

    // Second flush with no mutations emits zero ops.
    assert!(rt.flush_mutations().is_empty());
}

#[test]
fn button_tap_event_updates_copy_signal_and_emits_minimal_diff() {
    let mut rt = Runtime::new();
    let count = rt.create_signal(10i32);
    let mut label_id = NodeId::default();
    let mut button_id = NodeId::default();

    rt.build(|cx| {
        cx.screen(|cx| {
            label_id = cx
                .reactive_text(move || format!("Total = {}", count.get()))
                .id();
            button_id = cx
                .button("+1")
                .on_tap(move || count.update(|n| *n += 1))
                .id();
        });
    });

    let mount_ops = rt.flush_mutations();
    let handler_id = mount_ops
        .iter()
        .find_map(|op| match op {
            MutationOp::BindEvent {
                id,
                event: EventKind::Tap,
                handler_id,
            } if *id == button_id => Some(*handler_id),
            _ => None,
        })
        .expect("button should emit BindEvent(Tap)");

    assert!(rt.dispatch_event(handler_id, EventPayload::Empty));
    assert_eq!(rt.dirty_nodes(), [label_id].into_iter().collect());

    let diff = rt.flush_mutations();
    assert_eq!(
        diff,
        vec![MutationOp::SetText {
            id: label_id,
            text: "Total = 11".to_string(),
        }]
    );
}

#[test]
fn dynamic_conditional_signal_subscriptions_retrack_cleanly() {
    let mut rt = Runtime::new();
    let use_a = rt.create_signal(true);
    let a = rt.create_signal(1i32);
    let b = rt.create_signal(2i32);

    let mut label_id = NodeId::default();
    rt.build(|cx| {
        cx.screen(|cx| {
            label_id = cx
                .reactive_text(move || {
                    if use_a.get() {
                        format!("A:{}", a.get())
                    } else {
                        format!("B:{}", b.get())
                    }
                })
                .id();
        });
    });
    let _ = rt.flush_mutations();

    // Initially subscribed to `use_a` and `a`, NOT `b`.
    b.set(20);
    assert!(rt.dirty_nodes().is_empty());

    a.set(10);
    assert_eq!(rt.dirty_nodes(), [label_id].into_iter().collect());
    assert_eq!(
        rt.flush_mutations(),
        vec![MutationOp::SetText {
            id: label_id,
            text: "A:10".to_string(),
        }]
    );

    // Flip `use_a` to false; after flush, `label_id` unsubscribes from `a` and subscribes to `b`.
    use_a.set(false);
    assert_eq!(
        rt.flush_mutations(),
        vec![MutationOp::SetText {
            id: label_id,
            text: "B:20".to_string(),
        }]
    );

    // Mutating `a` must no longer dirty `label_id`.
    a.set(999);
    assert!(rt.dirty_nodes().is_empty());

    // Mutating `b` now dirties `label_id`.
    b.set(25);
    assert_eq!(rt.dirty_nodes(), [label_id].into_iter().collect());
    assert_eq!(
        rt.flush_mutations(),
        vec![MutationOp::SetText {
            id: label_id,
            text: "B:25".to_string(),
        }]
    );
}

#[test]
fn signal_string_is_copy_and_powers_two_way_text_input() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<Signal<String>>();

    let mut rt = Runtime::new();
    let name = rt.create_signal(String::from("Alice"));
    let mut input_id = NodeId::default();
    let mut mirror_id = NodeId::default();

    rt.build(|cx| {
        cx.screen(|cx| {
            input_id = cx.text_input(name).placeholder("Enter name").id();
            mirror_id = cx
                .reactive_text(move || format!("Hello, {}!", name.get()))
                .id();
        });
    });

    let ops = rt.flush_mutations();
    assert!(ops.contains(&MutationOp::SetPlaceholder { id: input_id, text: "Enter name".to_string() }));
    let text_handler = ops
        .iter()
        .find_map(|op| match op {
            MutationOp::BindEvent {
                id,
                event: EventKind::TextChanged,
                handler_id,
            } if *id == input_id => Some(*handler_id),
            _ => None,
        })
        .expect("TextInput should bind TextChanged");

    // Simulate OS editing event flowing from UITextField / EditText into Rust.
    assert!(rt.dispatch_event(text_handler, EventPayload::Text("Lippie".to_string())));
    assert_eq!(rt.get_signal(name), "Lippie");

    let diff = rt.flush_mutations();
    assert!(diff.contains(&MutationOp::SetText {
        id: input_id,
        text: "Lippie".to_string(),
    }));
    assert!(diff.contains(&MutationOp::SetText {
        id: mirror_id,
        text: "Hello, Lippie!".to_string(),
    }));

    // Identical event payload does not re-dirty via `set_if_changed`.
    assert!(rt.dispatch_event(text_handler, EventPayload::Text("Lippie".to_string())));
    assert!(rt.dirty_nodes().is_empty());
}

#[test]
fn virtual_clock_advances_deterministically_with_timers_intervals_and_debounce() {
    let mut rt = Runtime::new();
    let ticks = rt.create_signal(0i32);
    let debounced = rt.create_signal(0i32);
    let mut tick_label = NodeId::default();

    rt.build(|cx| {
        cx.screen(|cx| {
            tick_label = cx
                .reactive_text(move || format!("Ticks: {}", ticks.get()))
                .id();
        });
    });
    let _ = rt.flush_mutations();

    let one_shot = rt.schedule_after(150, move || ticks.update(|t| *t += 10));
    let interval = rt.schedule_interval(100, move || ticks.update(|t| *t += 1));
    let _d1 = rt.schedule_debounce("search", 200, move || debounced.set(1));

    // Advance 100ms: interval fires once (t=100), one_shot still pending (t=150).
    let fired_100 = rt.advance_clock(100);
    assert_eq!(fired_100, vec![interval]);
    assert_eq!(rt.clock().now_ms(), 100);
    assert_eq!(rt.get_signal(ticks), 1);

    // Reset debounce at t=100 -> new deadline t=300; prior debounce timer cancelled.
    let d2 = rt.schedule_debounce("search", 200, move || debounced.set(2));

    // Advance 150ms (to t=250): one_shot fires at t=150, interval fires at t=200.
    let fired_250 = rt.advance_clock(150);
    assert_eq!(fired_250, vec![one_shot, interval]);
    assert_eq!(rt.clock().now_ms(), 250);
    assert_eq!(rt.get_signal(ticks), 12);
    assert_eq!(rt.get_signal(debounced), 0);

    // Advance 50ms (to t=300): interval fires at t=300 and debounce d2 fires at t=300.
    let fired_300 = rt.advance_clock(50);
    assert_eq!(fired_300, vec![interval, d2]);
    assert_eq!(rt.get_signal(ticks), 13);
    assert_eq!(rt.get_signal(debounced), 2);

    // Cancel repeating interval and advance 500ms: nothing fires.
    assert!(rt.cancel_timer(interval));
    assert!(rt.advance_clock(500).is_empty());
    assert_eq!(rt.clock().now_ms(), 800);

    // Verify reactive label reflects the accumulated ticks cleanly.
    let diff = rt.flush_mutations();
    assert_eq!(
        diff,
        vec![MutationOp::SetText {
            id: tick_label,
            text: "Ticks: 13".to_string(),
        }]
    );
}

#[test]
fn removing_subtree_emits_detach_and_destroy_and_cleans_up_subscriptions() {
    let mut rt = Runtime::new();
    let sig = rt.create_signal(1i32);
    let mut screen_id = NodeId::default();
    let mut card_id = NodeId::default();
    let mut child_text_id = NodeId::default();

    rt.build(|cx| {
        screen_id = cx
            .screen(|cx| {
                card_id = cx
                    .vstack(|cx| {
                        child_text_id = cx
                            .reactive_text(move || format!("Val {}", sig.get()))
                            .id();
                    })
                    .id();
            })
            .id();
    });
    let _ = rt.flush_mutations();
    assert_eq!(rt.signal_subscribers(sig.id()), vec![child_text_id]);

    assert!(rt.remove_node(card_id));
    assert!(rt.get_node(card_id).is_none());
    assert!(rt.get_node(child_text_id).is_none());
    assert!(rt.signal_subscribers(sig.id()).is_empty());

    let ops = rt.flush_mutations();
    assert_eq!(
        ops,
        vec![
            MutationOp::DetachChild {
                parent: screen_id,
                child: card_id,
            },
            MutationOp::DestroyView { id: child_text_id },
            MutationOp::DestroyView { id: card_id },
        ]
    );

    // Mutating `sig` after subtree removal leaves dirty set completely empty.
    sig.set(2);
    assert!(rt.dirty_nodes().is_empty());
    assert!(rt.flush_mutations().is_empty());
}

#[test]
fn viewport_size_class_snapping_and_keyboard_insets() {
    assert_eq!(SizeClass::from_width(375.0), SizeClass::Compact);
    assert_eq!(SizeClass::from_width(599.9), SizeClass::Compact);
    assert_eq!(SizeClass::from_width(600.0), SizeClass::Medium);
    assert_eq!(SizeClass::from_width(834.0), SizeClass::Medium);
    assert_eq!(SizeClass::from_width(840.0), SizeClass::Expanded);

    let vp_2x = Viewport {
        width: 375.0,
        height: 812.0,
        scale_factor: 2.0,
        font_scale: 1.5,
        dark_mode: true,
        safe_insets: Insets {
            top: 44.0,
            bottom: 34.0,
            left: 0.0,
            right: 0.0,
        },
        keyboard_height: 302.0,
        ..Viewport::default()
    };
    assert_eq!(vp_2x.size_class(), SizeClass::Compact);
    assert_eq!(vp_2x.snap(10.3), 10.5);
    assert_eq!(vp_2x.effective_bottom_inset(false), 34.0);
    assert_eq!(vp_2x.effective_bottom_inset(true), 302.0);

    let vp_3x = Viewport {
        scale_factor: 3.0,
        ..vp_2x
    };
    assert!((vp_3x.snap(10.17) - (31.0 / 3.0)).abs() < 1e-5);
}

#[allow(deprecated)]
#[test]
fn native_view_escape_hatch_lazy_list_metal_surface_and_ffi_id_roundtrip() {
    let mut rt = Runtime::new();
    let invoked = Rc::new(Cell::new(0u32));
    let invoked_clone = Rc::clone(&invoked);

    let mut grid_id = NodeId::default();
    let mut list_id = NodeId::default();
    let mut metal_id = NodeId::default();

    rt.build(|cx| {
        cx.screen(|cx| {
            grid_id = cx
                .auto_grid(160.0, |cx| {
                    cx.scroll_view(ScrollAxis::Vertical, |cx| {
                        cx.text("Card 1");
                    });
                })
                .gap(12.0)
                .id();

            list_id = cx
                .lazy_list(5, |cx, idx| cx.text(format!("Row {idx}")).id())
                .id();

            metal_id = cx
                .metal_surface()
                .with_native_view(move |any_view| {
                    if let Some(tag) = any_view.downcast_mut::<String>() {
                        tag.push_str(":configured");
                        invoked_clone.set(invoked_clone.get() + 1);
                    }
                })
                .id();
        });
    });

    assert_eq!(
        rt.get_node(grid_id).unwrap().layout.container,
        ContainerKind::AutoGrid {
            min_item_width: 160.0
        }
    );
    assert_eq!(rt.get_node(metal_id).unwrap().kind, WidgetKind::MetalSurface);
    assert!(rt.has_native_view_hooks(metal_id));

    let mut mock_native_view = String::from("CAMetalLayer");
    assert_eq!(rt.invoke_native_view_hooks(metal_id, &mut mock_native_view), 1);
    assert_eq!(mock_native_view, "CAMetalLayer:configured");
    assert_eq!(invoked.get(), 1);

    // Virtualized LazyList item materialization on demand.
    let row_2 = rt
        .build_lazy_item(list_id, 2)
        .expect("index 2 should build");
    assert_eq!(rt.get_node(row_2).unwrap().text.as_deref(), Some("Row 2"));
    assert!(rt.build_lazy_item(list_id, 5).is_none());

    // Frame and content size diffing.
    let _ = rt.flush_mutations();
    let frame = Frame {
        x: 0.0,
        y: 47.0,
        width: 375.0,
        height: 200.0,
    };
    let size = Size {
        width: 375.0,
        height: 1200.0,
    };
    assert!(rt.set_frame(list_id, frame));
    assert!(!rt.set_frame(list_id, frame)); // unchanged -> no re-dirty
    assert!(rt.set_content_size(list_id, size));
    let ops = rt.flush_mutations();
    assert_eq!(
        ops,
        vec![
            MutationOp::SetFrame {
                id: list_id,
                x: 0.0,
                y: 47.0,
                width: 375.0,
                height: 200.0,
                transition: None,
            },
            MutationOp::SetContentSize {
                id: list_id,
                width: 375.0,
                height: 1200.0,
            },
        ]
    );

    // Generational NodeId FFI conversions (iOS u64 + Android packed i32 pair).
    assert_eq!(node_id_from_u64(node_id_to_u64(metal_id)), metal_id);
    let (hi, lo) = node_id_to_i32_pair(metal_id);
    assert_eq!(node_id_from_i32_pair(hi, lo), metal_id);
}

#[test]
fn multiple_runtimes_on_same_thread_stay_isolated() {
    let mut rt_a = Runtime::new();
    let sig_a = rt_a.create_signal(1i32);
    let mut node_a = NodeId::default();
    rt_a.build(|cx| {
        node_a = cx.reactive_text(move || format!("A={}", sig_a.get())).id();
    });
    let _ = rt_a.flush_mutations();

    let mut rt_b = Runtime::new();
    let sig_b = rt_b.create_signal(2i32);
    let mut node_b = NodeId::default();
    rt_b.build(|cx| {
        node_b = cx.reactive_text(move || format!("B={}", sig_b.get())).id();
    });
    let _ = rt_b.flush_mutations();

    // Update rt_a explicitly via `enter` while rt_b was created more recently.
    rt_a.enter(|| sig_a.set(10));
    assert_eq!(rt_a.dirty_nodes(), [node_a].into_iter().collect());
    assert!(rt_b.dirty_nodes().is_empty());

    rt_b.set_signal(sig_b, 20);
    assert_eq!(rt_b.dirty_nodes(), [node_b].into_iter().collect());

    assert_eq!(
        rt_a.flush_mutations(),
        vec![MutationOp::SetText {
            id: node_a,
            text: "A=10".to_string(),
        }]
    );
    assert_eq!(
        rt_b.flush_mutations(),
        vec![MutationOp::SetText {
            id: node_b,
            text: "B=20".to_string(),
        }]
    );
}

#[test]
fn responsive_viewport_metrics_fluid_values_rules_and_theme_style() {
    use scion_core::{FluidValue, Orientation, SizeTier, ThemeStyle};

    let mini = Viewport {
        width: 320.0,
        height: 568.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets {
            top: 20.0,
            bottom: 0.0,
            left: 0.0,
            right: 0.0,
        },
        keyboard_height: 0.0,
        ..Viewport::default()
    };
    assert_eq!(mini.orientation(), Orientation::Portrait);
    assert_eq!(mini.size_tier(), SizeTier::CompactNarrow);
    assert_eq!(mini.usable_width(), 320.0);
    assert_eq!(mini.usable_height(), 548.0);

    let landscape = Viewport {
        width: 852.0,
        height: 393.0,
        scale_factor: 3.0,
        font_scale: 1.0,
        dark_mode: true,
        safe_insets: Insets {
            top: 0.0,
            bottom: 21.0,
            left: 59.0,
            right: 59.0,
        },
        keyboard_height: 180.0,
        ..Viewport::default()
    };
    assert_eq!(landscape.orientation(), Orientation::Landscape);
    assert_eq!(landscape.size_tier(), SizeTier::Expanded);
    assert_eq!(landscape.usable_width(), 734.0);
    assert_eq!(landscape.usable_height(), 213.0); // 393 - 0 - max(21, 180)

    let fluid = FluidValue::new(16.0, 5.0, 32.0);
    assert_eq!(fluid.resolve(&mini), 16.0); // 320 * 0.05 = 16 -> min clamp
    let medium = Viewport {
        width: 500.0,
        height: 900.0,
        ..mini
    };
    assert_eq!(fluid.resolve(&medium), 25.0); // 500 * 0.05 = 25 -> smooth mid
    assert_eq!(fluid.resolve(&landscape), 32.0); // 852 * 0.05 = 42.6 -> max clamp

    let mut rt = Runtime::with_viewport(mini);
    assert_eq!(rt.theme_style(), ThemeStyle::Unified);
    rt.set_theme_style(ThemeStyle::PlatformNative);
    assert_eq!(rt.theme_style(), ThemeStyle::PlatformNative);

    let mut heading_id = NodeId::default();
    let mut sidebar_id = NodeId::default();
    rt.build(|cx| {
        cx.screen(|cx| {
            heading_id = cx
                .text("Fluid Heading")
                .fluid_font(16.0, 5.0, 32.0)
                .id();
            sidebar_id = cx
                .view(|_| {})
                .on_compact(|s| s.hidden(true))
                .on_landscape(|s| s.hidden(false))
                .id();
        });
    });

    let _ = rt.flush_mutations();
    assert_eq!(
        rt.get_node(heading_id).unwrap().resolved_font_size(&mini),
        16.0
    );
    assert!(rt.get_node(sidebar_id).unwrap().resolved_visibility(&mini).hidden);

    // Resize to landscape: responsive nodes are automatically marked dirty and emit deltas.
    rt.set_viewport(landscape);
    assert!(rt.is_node_dirty(heading_id));
    assert!(rt.is_node_dirty(sidebar_id));

    let ops = rt.flush_mutations();
    assert!(ops.contains(&MutationOp::SetTextStyle {
        id: heading_id,
        font_size: 32.0,
        weight: 400,
        color_rgba: 0x1111_11FF,
        font_family: None,
    }));
    assert!(ops.contains(&MutationOp::SetVisibility {
        id: sidebar_id,
        hidden: false,
        opacity: 1.0,
        transition: None,
    }));
}

#[test]
fn a_new_font_scale_sends_every_text_style_again() {
    let mut rt = Runtime::new();
    let mut texts = Vec::new();
    let mut hidden = NodeId::default();
    let shown = rt.create_signal(false);
    rt.build(|cx| {
        cx.screen(|cx| {
            texts.push(cx.text("Title").font_size(20.0).id());
            texts.push(cx.button("Go").id());
            cx.view(|cx| hidden = cx.text("Later").id())
                .reactive(move |node| node.set_hidden(!shown.get()));
        });
    });
    let _ = rt.flush_mutations();
    let styled = |ops: &[MutationOp]| -> Vec<NodeId> {
        ops.iter()
            .filter_map(|op| match op {
                MutationOp::SetTextStyle { id, .. } => Some(*id),
                _ => None,
            })
            .collect()
    };

    let larger = Viewport { font_scale: 1.35, ..rt.viewport() };
    rt.set_viewport(larger);
    let mut sent = styled(&rt.flush_mutations());
    shown.set(true);
    sent.extend(styled(&rt.flush_mutations()));
    sent.sort_unstable();
    let mut expected = vec![texts[0], texts[1], hidden];
    expected.sort_unstable();
    assert_eq!(sent, expected);

    // Any other viewport change leaves the styles alone.
    rt.set_viewport(Viewport { keyboard_height: 300.0, ..larger });
    assert!(styled(&rt.flush_mutations()).is_empty());
}

#[test]
fn a_new_density_sends_everything_the_platform_turned_into_pixels_again() {
    let mut rt = Runtime::new();
    let mut card = NodeId::default();
    rt.build(|cx| {
        cx.screen(|cx| {
            card = cx.view(|cx| { cx.text("Title"); }).background(0xFF00_00FF).id();
        });
    });
    let _ = rt.flush_mutations();
    let denser = Viewport { scale_factor: rt.viewport().scale_factor + 0.5, ..rt.viewport() };
    rt.set_viewport(denser);
    let ops = rt.flush_mutations();
    // The plain screen has no style of its own, so nothing is sent for it.
    assert_eq!(ops.iter().filter(|op| matches!(op, MutationOp::SetTextStyle { .. })).count(), 1, "{ops:?}");
    assert!(matches!(
        ops.iter().filter(|op| matches!(op, MutationOp::SetBackground { .. })).collect::<Vec<_>>()[..],
        [MutationOp::SetBackground { id, .. }] if *id == card
    ));
    assert!(rt.flush_mutations().is_empty());
}

#[test]
fn an_extra_text_changed_callback_keeps_the_binding() {
    let mut rt = Runtime::new();
    let name = rt.create_signal(String::new());
    let seen = rt.create_signal(String::new());
    let input = rt.build(|cx| {
        let mut id = NodeId::default();
        cx.screen(|cx| {
            id = cx
                .text_input(name)
                .on_text_changed(move |t| seen.set(t))
                .id();
        });
        id
    });
    let handler = rt
        .flush_mutations()
        .iter()
        .find_map(|op| match op {
            MutationOp::BindEvent {
                id,
                event: EventKind::TextChanged,
                handler_id,
            } if *id == input => Some(*handler_id),
            _ => None,
        })
        .expect("TextChanged handler");
    assert!(rt.dispatch_event(handler, EventPayload::Text("Ada".to_string())));
    assert_eq!(rt.get_signal(seen), "Ada");
    assert_eq!(rt.get_signal(name), "Ada", "the binding still updates");
}

#[test]
fn a_second_text_changed_callback_replaces_the_first() {
    let mut rt = Runtime::new();
    let name = rt.create_signal(String::new());
    let calls = Rc::new(Cell::new((0, 0)));
    let (first, second) = (Rc::clone(&calls), Rc::clone(&calls));
    let input = rt.build(|cx| {
        cx.text_input(name)
            .on_text_changed(move |_| first.set((first.get().0 + 1, first.get().1)))
            .on_text_changed(move |_| second.set((second.get().0, second.get().1 + 1)))
            .id()
    });
    let handler = rt
        .get_node(input)
        .and_then(|n| n.event_handlers.get(&EventKind::TextChanged).copied())
        .expect("handler");
    assert!(rt.dispatch_event(handler, EventPayload::Text("Ada".to_string())));
    assert_eq!(calls.get(), (0, 1));
    assert_eq!(rt.get_signal(name), "Ada");
}

#[test]
fn clearing_a_percentage_width_returns_to_auto() {
    let mut rt = Runtime::new();
    let half = rt.create_signal(true);
    let view = rt.build(|cx| {
        cx.view(|_| {})
            .reactive(move |p| p.set_width_pct(half.get().then_some(50.0)))
            .id()
    });
    half.set(false);
    let _ = rt.flush_mutations();
    assert_eq!(
        rt.get_node(view).unwrap().layout.width,
        scion_core::Dimension::Auto
    );
}

#[test]
fn a_screen_announcement_names_a_live_node_and_only_the_last_one_asked_for() {
    let mut rt = Runtime::new();
    let (first, second) = rt.build(|cx| {
        let first = cx.view(|_| {}).id();
        let second = cx.view(|_| {}).id();
        (first, second)
    });
    let _ = rt.flush_mutations();

    scion_core::announce_screen(first);
    scion_core::announce_screen(second);
    let ops = rt.flush_mutations();
    assert_eq!(
        ops.iter().filter(|op| matches!(op, MutationOp::AnnounceScreen { .. })).collect::<Vec<_>>(),
        vec![&MutationOp::AnnounceScreen { id: second }],
        "one screen is read, the one asked for last"
    );
    assert!(rt.flush_mutations().is_empty(), "and only once");

    // A screen that left before the flush is never named to a host that no longer has it.
    rt.remove_node(second);
    scion_core::announce_screen(second);
    let ops = rt.flush_mutations();
    assert!(!ops.iter().any(|op| matches!(op, MutationOp::AnnounceScreen { .. })));
}
