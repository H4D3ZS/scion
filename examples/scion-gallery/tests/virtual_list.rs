//! Recycler gates for `virtual_list` / `virtual_grid`: flat memory (no views created or destroyed
//! while scrolling), exact row placement, per-tick frame time, and a real 1,000-item feed.

mod common;

use std::time::Instant;

use common::{Harness, viewport};
use scion_ui::prelude::*;
use scion_ui::virtualize::{virtual_grid, virtual_list};
use scion_ui::virtualize::{OVERSCAN_ROWS, pool_size};

const ITEMS: usize = 1_000;
const ROW: f32 = 72.0;
const GAP: f32 = 8.0;
const LIST_HEIGHT: f32 = 640.0;

fn feed_cell(cx: &mut UiContext<'_>, index: Signal<usize>, theme: Theme) {
    cx.hstack(move |cx| {
        cx.view(|_| {})
            .width(Dimension::Px(48.0))
            .height(Dimension::Px(48.0))
            .corner_radius(12.0)
            .reactive(move |patch| {
                let hue = [0x1E3A_8AFF, 0x9A34_12FF, 0x0F76_6EFF, 0x6D28_D9FF];
                patch.set_background_color(hue[index.get() % hue.len()]);
            });
        cx.vstack(move |cx| {
            cx.reactive_text(move || format!("Item {}", index.get()))
                .tag("cell-title")
                .text_style(TextStyle::body(theme).weight(700));
            reactive_rich_text(
                cx,
                move || {
                    let i = index.get();
                    vec![
                        Span::new(format!("${}", 20 + i % 80)).bold().tabular(),
                        Span::new(format!(" ${}", 40 + i % 80)).struck().color(theme.ink_muted),
                    ]
                },
                TextStyle::caption(theme),
            );
        })
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
    })
    .align_items(Align::Center)
    .gap(theme.m)
    .padding(Insets::symmetric(theme.m, 0.0))
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
}

fn mount_list(grid: bool) -> (Harness, NodeId) {
    let theme = Preset::Editorial.theme(false);
    let list = std::rc::Rc::new(std::cell::Cell::new(None));
    let slot = list.clone();
    let h = Harness::mount(viewport(375.0, false), theme.surface, |rt| {
        rt.build(|cx| {
            cx.screen(move |cx| {
                let node = if grid {
                    virtual_grid(cx, || ITEMS, 2, ROW, GAP, LIST_HEIGHT, move |cx, i| feed_cell(cx, i, theme))
                } else {
                    virtual_list(cx, || ITEMS, ROW, GAP, LIST_HEIGHT, move |cx, i| feed_cell(cx, i, theme))
                };
                slot.set(Some(node.width(Dimension::Percent(100.0)).id()));
            })
            .background(theme.surface);
        });
    });
    (h, list.get().expect("list"))
}

fn scroll(h: &mut Harness, list: NodeId, y: f32) -> Vec<MutationOp> {
    let handler = h.rt.get_node(list).and_then(|n| n.event_handlers.get(&EventKind::Scroll).copied());
    h.rt.dispatch_event(handler.expect("scroll handler"), EventPayload::Scroll { x: 0.0, y });
    let mut ops = h.rt.flush_mutations();
    ops.extend(h.layout.compute(&mut h.rt, &mut MockTextMeasurer::new()));
    ops
}

/// `(row, frame top)` of every visible cell title, by reading what each recycled cell shows.
fn shown_rows(h: &Harness) -> Vec<(usize, f32)> {
    let mut rows: Vec<(usize, f32)> = h
        .rt
        .nodes()
        .filter(|(id, n)| n.tag.as_deref() == Some("cell-title") && !h.hidden(*id))
        .filter_map(|(id, n)| {
            let row = n.text.as_deref()?.strip_prefix("Item ")?.parse().ok()?;
            Some((row, h.layout.frame(id)?.y))
        })
        .collect();
    rows.sort_unstable_by_key(|r| r.0);
    rows
}

#[test]
fn scrolling_recycles_a_fixed_pool_with_flat_memory() {
    let (mut h, list) = mount_list(false);
    let nodes_at_mount = h.rt.node_count();
    let pitch = ROW + GAP;
    let pool = pool_size(LIST_HEIGHT, pitch, OVERSCAN_ROWS);
    assert!(nodes_at_mount < 40 * pool, "only the pool is built: {nodes_at_mount} nodes");
    let content = h.layout.content_size(list).expect("content size");
    assert!((content.height - (ITEMS as f32 * pitch - GAP)).abs() < 1.0, "{content:?}");

    let bottom = ITEMS as f32 * pitch - LIST_HEIGHT;
    let mut y = 0.0;
    let mut ticks = Vec::new();
    while y <= bottom {
        let t0 = Instant::now();
        let ops = scroll(&mut h, list, y);
        ticks.push(t0.elapsed());
        assert!(
            !ops.iter().any(|op| matches!(op, MutationOp::CreateView { .. } | MutationOp::DestroyView { .. })),
            "no views created or destroyed while scrolling (y = {y})"
        );
        // Every row in the viewport is shown exactly once, at its exact offset from the content top.
        let first = (y / pitch).floor() as usize;
        let last = (((y + LIST_HEIGHT) / pitch).ceil() as usize).min(ITEMS);
        let shown = shown_rows(&h);
        let top = shown.first().map(|(r, f)| f - *r as f32 * pitch).unwrap_or(0.0);
        for row in first..last {
            let hits: Vec<_> = shown.iter().filter(|(r, _)| *r == row).collect();
            assert_eq!(hits.len(), 1, "row {row} at y = {y}: {shown:?}");
            assert!((hits[0].1 - top - row as f32 * pitch).abs() < 0.5, "row {row} placement");
        }
        y += 37.0;
    }
    assert_eq!(h.rt.node_count(), nodes_at_mount, "memory is flat across 1,000 items");

    let mut sorted = ticks.clone();
    sorted.sort_unstable();
    let p50 = sorted[sorted.len() / 2];
    let p95 = sorted[sorted.len() * 95 / 100];
    let mean = ticks.iter().sum::<std::time::Duration>() / ticks.len() as u32;
    eprintln!("virtual_list: {} ticks, mean {mean:?}, p50 {p50:?}, p95 {p95:?}, {nodes_at_mount} nodes", ticks.len());
    // Release builds hold the 0.5ms frame budget; debug builds (opt-level 0) get a loose ceiling.
    let budget = if cfg!(debug_assertions) { 20.0 } else { 0.5 };
    assert!(p50.as_secs_f64() * 1e3 < budget, "p50 {p50:?} over {budget}ms");
}

#[test]
fn grid_recycles_rows_and_hides_the_ragged_tail() {
    let (mut h, list) = mount_list(true);
    let nodes_at_mount = h.rt.node_count();
    let rows = ITEMS.div_ceil(2);
    let pitch = ROW + GAP;
    let ops = scroll(&mut h, list, rows as f32 * pitch);
    assert!(!ops.iter().any(|op| matches!(op, MutationOp::CreateView { .. } | MutationOp::DestroyView { .. })));
    assert_eq!(h.rt.node_count(), nodes_at_mount);
    let shown = shown_rows(&h);
    assert_eq!(shown.last().map(|r| r.0), Some(ITEMS - 1), "last item reachable");
    assert!(shown.iter().all(|(r, _)| *r < ITEMS), "no phantom items past the end");
}
