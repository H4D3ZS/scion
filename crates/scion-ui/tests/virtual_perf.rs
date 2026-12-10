//! Frame-time gate for the recycler: one scroll tick = event dispatch + reactive flush + taffy
//! layout for a 1,000-item feed. Release builds must hold p50 under 0.5ms; debug builds
//! (opt-level 0) only report and get a loose ceiling.

use std::time::Instant;

use scion_ui::prelude::*;
use scion_ui::virtualize::virtual_list;

#[test]
fn thousand_item_feed_scroll_tick_fits_the_frame_budget() {
    const ITEMS: usize = 1_000;
    let theme = Theme::light();
    let mut rt = Runtime::with_viewport(Viewport { width: 393.0, height: 852.0, scale_factor: 3.0, ..Viewport::default() });
    let list = rt.build(|cx| {
        let mut list = None;
        cx.screen(|cx| {
            list = Some(
                virtual_list(cx, || ITEMS, 72.0, 8.0, 700.0, move |cx, index| {
                    cx.hstack(move |cx| {
                        cx.view(|_| {}).width(Dimension::Px(48.0)).height(Dimension::Px(48.0)).reactive(move |p| {
                            p.set_background_color(0x1E3A_8AFF + (index.get() as u32 % 7) * 0x100);
                        });
                        cx.vstack(move |cx| {
                            cx.reactive_text(move || format!("Item {}", index.get()))
                                .text_style(TextStyle::body(theme).weight(700));
                            reactive_rich_text(
                                cx,
                                move || vec![Span::new(format!("${}", index.get() % 90)).bold(), Span::new(" $99").struck()],
                                TextStyle::caption(theme),
                            );
                        })
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                    })
                    .gap(12.0)
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Percent(100.0));
                })
                .width(Dimension::Percent(100.0))
                .id(),
            );
        });
        list.expect("list")
    });
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let _ = rt.flush_mutations();
    let _ = layout.compute(&mut rt, &mut measurer);
    let handler = rt.get_node(list).and_then(|n| n.event_handlers.get(&EventKind::Scroll).copied()).expect("handler");

    let mut ticks = Vec::new();
    let mut y = 0.0;
    while y < 80.0 * ITEMS as f32 - 700.0 {
        let t0 = Instant::now();
        rt.dispatch_event(handler, EventPayload::Scroll { x: 0.0, y });
        let _ = rt.flush_mutations();
        let _ = layout.compute(&mut rt, &mut measurer);
        ticks.push(t0.elapsed());
        // ~60fps fling covering ~10 rows per second.
        y += 13.0;
    }
    ticks.sort_unstable();
    let p50 = ticks[ticks.len() / 2];
    let p99 = ticks[ticks.len() * 99 / 100];
    eprintln!("scroll tick ({} ticks, {} nodes): p50 {p50:?}, p99 {p99:?}", ticks.len(), rt.node_count());
    let budget_ms = if cfg!(debug_assertions) { 20.0 } else { 0.5 };
    assert!(p50.as_secs_f64() * 1e3 < budget_ms, "p50 {p50:?} over {budget_ms}ms");
}
