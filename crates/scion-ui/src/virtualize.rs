//! Recycled virtual lists and grids (`scion_ui::virtualize`).
//!
//! [`virtual_list`] / [`virtual_grid`] render feeds of any length with a fixed pool of native
//! cells: just enough to cover the viewport plus overscan, built once. Scrolling never creates
//! or destroys views. The pool is a ring buffer over the visible window, so when the window moves
//! by `n` rows only the `n` cells that left it are rebound: their index [`Signal`] changes, the
//! reactive closures inside the cell restyle in place, and the cell moves to its new row (a
//! taffy-computed offset, so geometry stays authoritative and audits see real frames). Memory
//! is flat in the item count and per-scroll work is proportional to rows crossed, not to the
//! dataset.
//!
//! Rows have a fixed extent (`row_height`), which makes the window an O(1) function of the
//! scroll offset (the same contract as `getItemLayout` / fixed-size `RecyclerView` items).
//! Live offsets come from the native scroll view (`scion:live-scroll`): every scroll tick on iOS
//! and Android. Nothing is rebound until a tick moves the window.
//!
//! This runs over the platform's own scroll views (`UIScrollView` / `ScrollView`) on purpose:
//! the Android runner ships without androidx (so no `RecyclerView`), and a `UICollectionView`
//! data source would re-enter the runtime from inside UIKit's layout pass. One recycler keeps
//! both platforms identical and lets the headless gates measure it.

use std::rc::Rc;

use scion_core::{
    Dimension, EventKind, EventPayload, Insets, LayoutStyle, NodeBuilder, ScrollAxis, Signal,
    UiContext,
};

/// Semantic tag asking the mounter for a scroll event on every scroll tick (not just at rest).
pub const LIVE_SCROLL_TAG: &str = "scion:live-scroll";

/// Rows built beyond each edge of the viewport.
pub const OVERSCAN_ROWS: usize = 3;

/// The ring-buffer row shown by pool slot `slot` when the window starts at row `first`.
#[must_use]
pub const fn slot_row(first: usize, slot: usize, pool: usize) -> usize {
    if pool == 0 {
        return 0;
    }
    first + (slot + pool - first % pool) % pool
}

/// First row of the window for a scroll offset `y` (overscan included, clamped at zero).
#[must_use]
pub fn window_start(y: f32, pitch: f32, overscan: usize) -> usize {
    if pitch <= 0.0 || !y.is_finite() {
        return 0;
    }
    ((y.max(0.0) / pitch).floor() as usize).saturating_sub(overscan)
}

/// Pool size for a viewport `height`: visible rows plus overscan on both sides.
#[must_use]
pub fn pool_size(height: f32, pitch: f32, overscan: usize) -> usize {
    if pitch <= 0.0 {
        return 0;
    }
    (height / pitch).ceil() as usize + 1 + 2 * overscan
}

/// Builds slot `slot` (whose current row is the signal) once.
type BuildSlot = Rc<dyn Fn(&mut UiContext<'_>, usize, Signal<usize>)>;
/// Called after slot `slot` is rebound to `row`.
type OnRebind = Rc<dyn Fn(usize, usize)>;

#[allow(clippy::too_many_arguments)]
fn recycler<'a>(
    cx: &'a mut UiContext<'_>,
    rows: Rc<dyn Fn() -> usize>,
    row_height: f32,
    gap: f32,
    pool: usize,
    build_slot: BuildSlot,
    on_rebind: OnRebind,
) -> NodeBuilder<'a> {
    let pitch = row_height + gap;
    let slots: Vec<Signal<usize>> = (0..pool).map(|s| cx.create_signal(s)).collect();
    let content_rows = rows.clone();
    let handler_slots = slots.clone();
    let first = cx.create_signal(0usize);
    cx.scroll_view(ScrollAxis::Vertical, move |cx| {
        let slots = slots.clone();
        let rows_for_height = content_rows.clone();
        cx.zstack(move |cx| {
            for (s, slot) in slots.into_iter().enumerate() {
                let build_slot = build_slot.clone();
                let rows = content_rows.clone();
                cx.view(move |cx| build_slot(cx, s, slot))
                    .reactive(move |patch| {
                        let row = slot.get();
                        patch.set_hidden(row >= rows());
                        patch.set_layout(LayoutStyle {
                            width: Dimension::Percent(100.0),
                            height: Dimension::Px(row_height),
                            margin: Insets { top: row as f32 * pitch, ..Insets::ZERO },
                            ..LayoutStyle::default()
                        });
                    });
            }
        })
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| {
            let n = rows_for_height();
            let height = if n == 0 { 0.0 } else { n as f32 * pitch - gap };
            patch.set_min_height(Dimension::Px(height));
        });
    })
    .tag(LIVE_SCROLL_TAG)
    .on_event(EventKind::Scroll, move |payload| {
        let EventPayload::Scroll { y, .. } = payload else {
            return;
        };
        let start = window_start(y, pitch, OVERSCAN_ROWS);
        if start == first.get_untracked() {
            return;
        }
        first.set(start);
        let n = handler_slots.len();
        for (s, slot) in handler_slots.iter().enumerate() {
            let row = slot_row(start, s, n);
            if slot.get_untracked() != row {
                on_rebind(s, row);
                slot.set(row);
            }
        }
    })
}

/// A recycled vertical list of `count()` rows, each `row_height` tall with `gap` between them,
/// in a viewport `viewport_height` tall. `cell(cx, index)` builds one cell once; read
/// `index.get()` inside its reactive closures (`reactive_text`, `.reactive(...)`) so the cell
/// restyles when it is recycled onto another item.
pub fn virtual_list<'a>(
    cx: &'a mut UiContext<'_>,
    count: impl Fn() -> usize + 'static,
    row_height: f32,
    gap: f32,
    viewport_height: f32,
    cell: impl Fn(&mut UiContext<'_>, Signal<usize>) + 'static,
) -> NodeBuilder<'a> {
    let pool = pool_size(viewport_height, row_height + gap, OVERSCAN_ROWS);
    recycler(
        cx,
        Rc::new(count),
        row_height,
        gap,
        pool,
        Rc::new(move |cx, _, row| cell(cx, row)),
        Rc::new(|_, _| {}),
    )
    .height(Dimension::Px(viewport_height))
}

/// A recycled grid of `count()` items in `columns` equal columns, each row `row_height` tall
/// (`gap` between rows and columns), in a viewport `viewport_height` tall. Recycling is per
/// row; `cell(cx, index)` builds one item slot once (slots past `count()` are hidden).
pub fn virtual_grid<'a>(
    cx: &'a mut UiContext<'_>,
    count: impl Fn() -> usize + 'static,
    columns: usize,
    row_height: f32,
    gap: f32,
    viewport_height: f32,
    cell: impl Fn(&mut UiContext<'_>, Signal<usize>) + 'static,
) -> NodeBuilder<'a> {
    let columns = columns.max(1);
    let pool = pool_size(viewport_height, row_height + gap, OVERSCAN_ROWS);
    // One index signal per (slot, column), rebound with its row: index = row * columns + col.
    let items: Rc<Vec<Vec<Signal<usize>>>> = Rc::new(
        (0..pool)
            .map(|s| (0..columns).map(|c| cx.create_signal(s * columns + c)).collect())
            .collect(),
    );
    let count: Rc<dyn Fn() -> usize> = Rc::new(count);
    let rows_count = count.clone();
    let cell = Rc::new(cell);
    let build_items = items.clone();
    let build_slot: BuildSlot = Rc::new(move |cx, s, _row| {
        let row_items = build_items[s].clone();
        let cell = cell.clone();
        let count = count.clone();
        cx.hstack(move |cx| {
            for index in row_items {
                let cell = cell.clone();
                let count = count.clone();
                cx.vstack(move |cx| cell(cx, index))
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .height(Dimension::Percent(100.0))
                    .reactive(move |patch| patch.set_hidden(index.get() >= count()));
            }
        })
        .gap(gap)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    });
    let on_rebind: OnRebind = Rc::new(move |s, row| {
        for (c, index) in items[s].iter().enumerate() {
            index.set(row * columns + c);
        }
    });
    recycler(
        cx,
        Rc::new(move || rows_count().div_ceil(columns)),
        row_height,
        gap,
        pool,
        build_slot,
        on_rebind,
    )
    .height(Dimension::Px(viewport_height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_rebinds_only_rows_that_left_the_window() {
        let pool = 8;
        let rows_at = |first| (0..pool).map(|s| slot_row(first, s, pool)).collect::<Vec<_>>();
        let a = rows_at(0);
        assert_eq!(a, (0..8).collect::<Vec<_>>());
        let b = rows_at(3);
        let changed = a.iter().zip(&b).filter(|(x, y)| x != y).count();
        assert_eq!(changed, 3, "moving 3 rows rebinds 3 slots: {a:?} -> {b:?}");
        let mut sorted = b.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (3..11).collect::<Vec<_>>(), "window is contiguous");
    }

    #[test]
    fn window_math() {
        assert_eq!(window_start(0.0, 50.0, 3), 0);
        assert_eq!(window_start(-40.0, 50.0, 3), 0, "rubber-band overscroll");
        assert_eq!(window_start(1_000.0, 50.0, 3), 17);
        assert_eq!(pool_size(800.0, 50.0, 3), 16 + 1 + 6);
        assert_eq!(pool_size(800.0, 0.0, 3), 0);
    }
}
