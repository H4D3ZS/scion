//! Theme-switch rebuilds reconcile in place: same tree -> style-only ops, no teardown, no layout.

use scion_core::{Dimension, MutationOp, Runtime};

fn build(rt: &mut Runtime, ink: u32, bg: u32) -> (scion_core::Signal<bool>, scion_core::NodeId) {
    rt.build(|cx| {
        let tab = cx.create_signal(false);
        let mut hidden_label = None;
        cx.screen(|cx| {
            cx.vstack(|cx| {
                cx.text("Visible").text_color(ink).font_size(17.0);
                cx.button("Go").on_tap(|| {});
            })
            .background(bg)
            .padding_all(12.0);
            cx.vstack(|cx| {
                hidden_label = Some(cx.text("Other tab").text_color(ink).id());
            })
            .background(bg)
            .width(Dimension::Percent(100.0))
            .reactive(move |p| p.set_hidden(!tab.get()));
        });
        (tab, hidden_label.expect("label"))
    })
}

#[test]
fn a_theme_swap_patches_styles_in_place_and_skips_layout() {
    let mut old = Runtime::new();
    build(&mut old, 0x1111_11FF, 0xFFFF_FFFF);
    let mounted = old.flush_mutations();
    assert!(mounted.iter().any(|op| matches!(op, MutationOp::CreateView { .. })));
    old.clear_layout_dirty();

    let mut fresh = Runtime::new();
    let (tab, hidden_label) = build(&mut fresh, 0xEEEE_EEFF, 0x0000_00FF);
    assert!(fresh.adopt_mounted_from(&old));
    assert!(!fresh.is_layout_dirty(), "only colors changed: taffy is skipped");
    let ops = fresh.flush_mutations();
    assert!(!ops.is_empty());
    assert!(
        ops.iter().all(|op| matches!(op, MutationOp::SetTextStyle { .. } | MutationOp::SetBackground { .. })),
        "style-only ops: {ops:?}"
    );
    // The hidden tab's label is re-skinned lazily, when the tab is shown.
    let touches = |ops: &[MutationOp], id| ops.iter().any(|op| matches!(op, MutationOp::SetTextStyle { id: i, .. } if *i == id));
    assert!(!touches(&ops, hidden_label));
    tab.set(true);
    let shown = fresh.flush_mutations();
    assert!(touches(&shown, hidden_label), "{shown:?}");
}

#[test]
fn a_different_tree_falls_back_to_a_full_remount() {
    let mut old = Runtime::new();
    build(&mut old, 0x1111_11FF, 0xFFFF_FFFF);
    old.flush_mutations();
    let mut fresh = Runtime::new();
    fresh.build(|cx| {
        cx.screen(|cx| {
            cx.text("Different");
        });
    });
    assert!(!fresh.adopt_mounted_from(&old));
    assert!(fresh.flush_mutations().iter().any(|op| matches!(op, MutationOp::CreateView { .. })));
}

#[test]
fn geometry_changes_still_run_layout() {
    let mut old = Runtime::new();
    build(&mut old, 0x1111_11FF, 0xFFFF_FFFF);
    old.flush_mutations();
    let mut fresh = Runtime::new();
    fresh.build(|cx| {
        let tab = cx.create_signal(false);
        cx.screen(|cx| {
            cx.vstack(|cx| {
                cx.text("Visible").text_color(0x1111_11FF).font_size(22.0);
                cx.button("Go").on_tap(|| {});
            })
            .background(0xFFFF_FFFF)
            .padding_all(12.0);
            cx.vstack(|cx| {
                cx.text("Other tab").text_color(0x1111_11FF);
            })
            .background(0xFFFF_FFFF)
            .width(Dimension::Percent(100.0))
            .reactive(move |p| p.set_hidden(!tab.get()));
        });
    });
    assert!(fresh.adopt_mounted_from(&old));
    assert!(fresh.is_layout_dirty(), "a font size change re-measures");
}

#[test]
fn off_screen_content_restyles_over_later_frames() {
    let page = |rt: &mut Runtime, ink: u32| {
        rt.build(|cx| {
            cx.screen(|cx| {
                for i in 0..120 {
                    cx.text(format!("Row {i}")).text_color(ink);
                }
            });
        });
    };
    let mut old = Runtime::new();
    page(&mut old, 0x1111_11FF);
    old.flush_mutations();
    // Rows 0..9 on screen, the rest below the fold (absolute frames as layout stores them).
    let ids: Vec<_> = old.nodes().map(|(id, _)| id).collect();
    for (i, id) in ids.iter().enumerate() {
        let y = if i == 0 { 0.0 } else { (i - 1) as f32 * 100.0 };
        let h = if i == 0 { 12_000.0 } else { 20.0 };
        old.sync_layout_frame(*id, scion_core::Frame { x: 0.0, y, width: 300.0, height: h });
    }
    old.set_viewport(scion_core::Viewport { width: 300.0, height: 1_000.0, ..scion_core::Viewport::default() });
    let mut fresh = Runtime::with_viewport(old.viewport());
    page(&mut fresh, 0xEEEE_EEFF);
    assert!(fresh.adopt_mounted_from(&old));
    let first = fresh.flush_mutations().len();
    assert!(first <= 12, "only the first screen restyles in the switch frame ({first} ops)");
    let mut total = first;
    let mut frames = 1;
    while fresh.pending_restyles() > 0 {
        total += fresh.flush_mutations().len();
        frames += 1;
    }
    assert_eq!(total, 120, "every row restyles exactly once");
    assert!(frames > 2, "spread over {frames} frames");
}

#[test]
fn on_appear_runs_for_an_adopted_tree() {
    use std::{cell::Cell, rc::Rc};
    let count = Rc::new(Cell::new(0));
    let make = |rt: &mut Runtime| {
        let c = Rc::clone(&count);
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.text("Loading");
            })
            .on_appear(move || c.set(c.get() + 1));
        });
    };
    let mut old = Runtime::new();
    make(&mut old);
    let _ = old.flush_mutations();
    assert_eq!(count.get(), 1);

    let mut fresh = Runtime::new();
    make(&mut fresh);
    assert!(fresh.adopt_mounted_from(&old));
    let _ = fresh.flush_mutations();
    assert_eq!(count.get(), 2, "the fresh screen loads its data");
}

#[test]
fn focus_order_survives_an_adopted_rebuild() {
    let make = |rt: &mut Runtime| {
        rt.build(|cx| {
            let text = cx.create_signal(String::new());
            let mut id = scion_core::NodeId::default();
            cx.screen(|cx| id = cx.text_input(text).id());
            id
        })
    };
    let mut old = Runtime::new();
    make(&mut old);
    let _ = old.flush_mutations();
    let mut fresh = Runtime::new();
    let input = make(&mut fresh);
    assert!(fresh.adopt_mounted_from(&old));
    let _ = fresh.flush_mutations();
    assert_eq!(fresh.focus_next(), Some(input));
}

#[test]
fn focused_input_stays_focused_after_an_adopted_rebuild() {
    let make = |rt: &mut Runtime| {
        rt.build(|cx| {
            let text = cx.create_signal(String::new());
            cx.text_input(text).id()
        })
    };
    let mut old = Runtime::new();
    let input = make(&mut old);
    let _ = old.flush_mutations();
    old.focus(input);
    let mut fresh = Runtime::new();
    make(&mut fresh);
    assert!(fresh.adopt_mounted_from(&old));
    assert_eq!(fresh.focused_node(), Some(input));
}

#[test]
fn a_changed_placeholder_remounts() {
    let make = |rt: &mut Runtime, hint: &str| {
        rt.build(|cx| {
            let text = cx.create_signal(String::new());
            cx.text_input(text).placeholder(hint);
        });
    };
    let mut old = Runtime::new();
    make(&mut old, "Name");
    let _ = old.flush_mutations();
    let mut fresh = Runtime::new();
    make(&mut fresh, "Nombre");
    assert!(
        !fresh.adopt_mounted_from(&old),
        "the placeholder is sent only when a field mounts"
    );
}
