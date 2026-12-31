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

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use scion_core::{
    A11yRole, Align, Dimension, EventKind, EventPayload, Insets, LayoutStyle, NodeBuilder,
    ScrollAxis, Signal, UiContext,
};

use crate::theme::Theme;
use crate::typography::{TextStyle, Typography};

/// Semantic tag asking the mounter for a scroll event on every scroll tick (not just at rest).
pub const LIVE_SCROLL_TAG: &str = "scion:live-scroll";

/// Rows built beyond each edge of the viewport, on average: most of them are on the side the list moves to.
pub const OVERSCAN_ROWS: usize = 3;

/// Which way a list moves, and so on which side its spare rows are of use: a row that comes into sight has had the more time to
/// be built and to have its picture decoded.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Heading {
    is_down: bool,
    /// The furthest it went that way.
    at: f32,
}

impl Default for Heading {
    /// A list begins at its top, and there is one way to go.
    fn default() -> Self {
        Self { is_down: true, at: 0.0 }
    }
}

impl Heading {
    /// Notes that the list is scrolled to `y`, and answers how many spare rows belong above what is seen. One that turns has to come
    /// back by a row first: a finger that rests is never quite still.
    pub(crate) fn above(&mut self, y: f32, pitch: f32) -> usize {
        if (self.is_down && y >= self.at) || (!self.is_down && y <= self.at) {
            self.at = y;
        } else if (y - self.at).abs() > pitch {
            *self = Self { is_down: y > self.at, at: y };
        }
        if self.is_down { 1 } else { 2 * OVERSCAN_ROWS - 1 }
    }
}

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

/// Keeps the rows of `slots` those of the window that starts at `first`. A scroll sets both itself. A tree that is built
/// again with another number of slots finds the list scrolled, and the slots at their start.
fn keep_window(cx: &mut UiContext<'_>, first: Signal<usize>, slots: &[Signal<usize>], on_rebind: &OnRebind) {
    let (slots, on_rebind) = (slots.to_vec(), Rc::clone(on_rebind));
    cx.use_effect(move || {
        let start = first.get();
        for (s, slot) in slots.iter().enumerate() {
            let row = slot_row(start, s, slots.len());
            if slot.get() != row {
                on_rebind(s, row);
                slot.set(row);
            }
        }
    });
}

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
    let slots: Vec<Signal<usize>> = (0..pool).map(|s| cx.component_state(s)).collect();
    let content_rows = rows.clone();
    let handler_slots = slots.clone();
    let first = cx.component_state(0usize);
    let on_start = Rc::clone(&on_rebind);
    let heading = Cell::new(Heading::default());
    cx.scroll_view(ScrollAxis::Vertical, move |cx| {
        let slots = slots.clone();
        let rows_for_height = content_rows.clone();
        cx.zstack(move |cx| {
            keep_window(cx, first, &slots, &on_start);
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
        let mut way = heading.get();
        let start = window_start(y, pitch, way.above(y, pitch));
        heading.set(way);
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
/// restyles when it is recycled onto another item. Spare slots are built and hidden, so `index`
/// can be past `count()`: look items up with `get`.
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
            .map(|s| (0..columns).map(|c| cx.component_state(s * columns + c)).collect())
            .collect(),
    );
    let count: Rc<dyn Fn() -> usize> = Rc::new(count);
    let rows_count = count.clone();
    let cell = Rc::new(cell);
    let build_items = items.clone();
    let build_slot: BuildSlot = Rc::new(move |cx, s, row| {
        let row_items = build_items[s].clone();
        // A tree that is built again with another number of columns has the row of before, and its items at their start.
        let followed = row_items.clone();
        cx.use_effect(move || {
            let row = row.get();
            for (c, index) in followed.iter().enumerate() {
                if index.get() != row * columns + c {
                    index.set(row * columns + c);
                }
            }
        });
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

/// Like [`virtual_list`], adding an infinite-scroll `on_end_reached` callback that fires once
/// whenever the visible window enters the last `threshold` items (re-arming automatically when
/// `count()` increases).
#[allow(clippy::too_many_arguments)]
pub fn virtual_list_with_end_reached<'a>(
    cx: &'a mut UiContext<'_>,
    count: impl Fn() -> usize + 'static,
    row_height: f32,
    gap: f32,
    viewport_height: f32,
    threshold: usize,
    on_end_reached: impl Fn() + 'static,
    cell: impl Fn(&mut UiContext<'_>, Signal<usize>) + 'static,
) -> NodeBuilder<'a> {
    let count: Rc<dyn Fn() -> usize> = Rc::new(count);
    let pitch = row_height + gap;
    let pool = pool_size(viewport_height, pitch, OVERSCAN_ROWS);
    let last_triggered_count = Rc::new(Cell::new(None::<usize>));
    let on_end_reached = Rc::new(on_end_reached);
    let count_for_rebind = Rc::clone(&count);
    let visible_rows = (viewport_height / pitch.max(1.0)).ceil() as usize;

    let check_end = move |row: usize| {
        let total = count_for_rebind();
        if total == 0 {
            return;
        }
        let trigger_at = total.saturating_sub(threshold.max(1) + visible_rows);
        if row >= trigger_at && last_triggered_count.get() != Some(total) {
            last_triggered_count.set(Some(total));
            on_end_reached();
        }
    };

    recycler(
        cx,
        count,
        row_height,
        gap,
        pool,
        Rc::new(move |cx, _, row| cell(cx, row)),
        Rc::new(move |_, row| check_end(row)),
    )
    .height(Dimension::Px(viewport_height))
}

/// Prefix-sum offset table for variable-height virtual lists with O(log N) scroll-offset lookup.
#[derive(Clone, Debug)]
pub struct VariableOffsets {
    heights: Vec<f32>,
    offsets: Vec<f32>,
    gap: f32,
}

impl VariableOffsets {
    /// Builds an offset table from per-item heights (each clamped to `>= 1.0`) and `gap`.
    #[must_use]
    pub fn new(heights: Vec<f32>, gap: f32) -> Self {
        let mut table = Self {
            heights: heights.into_iter().map(|h| h.max(1.0)).collect(),
            offsets: Vec::new(),
            gap: gap.max(0.0),
        };
        table.rebuild();
        table
    }

    fn rebuild(&mut self) {
        self.offsets.clear();
        self.offsets.reserve(self.heights.len() + 1);
        let mut y = 0.0_f32;
        for (i, &h) in self.heights.iter().enumerate() {
            self.offsets.push(y);
            y += h;
            if i + 1 < self.heights.len() {
                y += self.gap;
            }
        }
        self.offsets.push(y);
    }

    /// Number of items in the table.
    #[must_use]
    pub fn len(&self) -> usize {
        self.heights.len()
    }

    /// Whether the table is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
    }

    /// Total content height across all rows and inter-row gaps.
    #[must_use]
    pub fn total_height(&self) -> f32 {
        self.offsets.last().copied().unwrap_or(0.0)
    }

    /// Top Y offset of `row`.
    #[must_use]
    pub fn top(&self, row: usize) -> f32 {
        self.offsets.get(row).copied().unwrap_or_else(|| self.total_height())
    }

    /// Height of `row`.
    #[must_use]
    pub fn height(&self, row: usize) -> f32 {
        self.heights.get(row).copied().unwrap_or(0.0)
    }

    /// Updates the measured height of `row`, returning the delta above `anchor_row` so callers can
    /// preserve scroll position without jumping when an earlier row grows or shrinks.
    pub fn set_height(&mut self, row: usize, height: f32, anchor_row: usize) -> f32 {
        let Some(slot) = self.heights.get_mut(row) else {
            return 0.0;
        };
        let next = height.max(1.0);
        let delta = next - *slot;
        if delta.abs() < 0.5 {
            return 0.0;
        }
        *slot = next;
        self.rebuild();
        if row < anchor_row { delta } else { 0.0 }
    }

    /// Finds the first row whose bottom edge is at or below `y` via binary search.
    #[must_use]
    pub fn row_at_offset(&self, y: f32) -> usize {
        if self.heights.is_empty() || y <= 0.0 || !y.is_finite() {
            return 0;
        }
        let idx = self.offsets[..self.heights.len()]
            .partition_point(|&top| top <= y)
            .saturating_sub(1);
        idx.min(self.heights.len().saturating_sub(1))
    }
}

/// A recycled vertical list supporting heterogeneous per-item heights (`height_of(index)`),
/// prefix-sum O(log N) window lookup, and optional `on_end_reached` infinite scroll.
#[allow(clippy::too_many_arguments)]
pub fn virtual_list_variable<'a>(
    cx: &'a mut UiContext<'_>,
    count: impl Fn() -> usize + 'static,
    height_of: impl Fn(usize) -> f32 + 'static,
    min_row_height: f32,
    gap: f32,
    viewport_height: f32,
    on_end_reached: Option<Rc<dyn Fn()>>,
    cell: impl Fn(&mut UiContext<'_>, Signal<usize>) + 'static,
) -> NodeBuilder<'a> {
    virtual_list_variable_inner(
        cx,
        Rc::new(count),
        Rc::new(height_of),
        min_row_height,
        gap,
        viewport_height,
        on_end_reached,
        None,
        Rc::new(cell),
    )
}

/// [`virtual_list_variable`] that also says how far it is scrolled, in points from the top: for a header of the app's own
/// that stays in place and names what is under it.
#[allow(clippy::too_many_arguments)]
pub fn virtual_list_scrolled<'a>(
    cx: &'a mut UiContext<'_>,
    count: impl Fn() -> usize + 'static,
    height_of: impl Fn(usize) -> f32 + 'static,
    min_row_height: f32,
    viewport_height: f32,
    on_scroll_y: impl Fn(f32) + 'static,
    cell: impl Fn(&mut UiContext<'_>, Signal<usize>) + 'static,
) -> NodeBuilder<'a> {
    let (count, height_of, on_scroll_y, cell) = (Rc::new(count), Rc::new(height_of), Rc::new(on_scroll_y), Rc::new(cell));
    virtual_list_variable_inner(cx, count, height_of, min_row_height, 0.0, viewport_height, None, Some(on_scroll_y), cell)
}

type BuildCell = Rc<dyn Fn(&mut UiContext<'_>, Signal<usize>)>;

#[allow(clippy::too_many_arguments)]
fn virtual_list_variable_inner<'a>(
    cx: &'a mut UiContext<'_>,
    count: Rc<dyn Fn() -> usize>,
    height_of: Rc<dyn Fn(usize) -> f32>,
    min_row_height: f32,
    gap: f32,
    viewport_height: f32,
    on_end_reached: Option<Rc<dyn Fn()>>,
    on_scroll_y: Option<Rc<dyn Fn(f32)>>,
    cell: BuildCell,
) -> NodeBuilder<'a> {
    let min_pitch = (min_row_height.max(16.0)) + gap.max(0.0);
    let pool = pool_size(viewport_height, min_pitch, OVERSCAN_ROWS);
    let build_table = {
        let count = Rc::clone(&count);
        let height_of = Rc::clone(&height_of);
        Rc::new(move || {
            let n = count();
            let heights = (0..n).map(|i| height_of(i)).collect();
            VariableOffsets::new(heights, gap)
        })
    };
    let table = Rc::new(RefCell::new(build_table()));
    let slots: Vec<Signal<usize>> = (0..pool).map(|s| cx.component_state(s)).collect();
    let first = cx.component_state(0usize);
    let last_triggered = Rc::new(Cell::new(None::<usize>));

    let scroll_slots = slots.clone();
    let scroll_table = Rc::clone(&table);
    let scroll_rebuild = Rc::clone(&build_table);
    let body_table = Rc::clone(&table);
    let body_rebuild = Rc::clone(&build_table);

    cx.scroll_view(ScrollAxis::Vertical, move |cx| {
        let slots = slots.clone();
        let row_table = Rc::clone(&body_table);
        let height_table = Rc::clone(&body_table);
        let height_rebuild = Rc::clone(&body_rebuild);
        cx.zstack(move |cx| {
            let nothing: OnRebind = Rc::new(|_, _| {});
            keep_window(cx, first, &slots, &nothing);
            for slot in slots {
                let cell = Rc::clone(&cell);
                let rt = Rc::clone(&row_table);
                cx.view(move |cx| cell(cx, slot))
                    .reactive(move |patch| {
                        let row = slot.get();
                        let tbl = rt.borrow();
                        let hidden = row >= tbl.len();
                        patch.set_hidden(hidden);
                        if !hidden {
                            patch.set_layout(LayoutStyle {
                                width: Dimension::Percent(100.0),
                                height: Dimension::Px(tbl.height(row)),
                                margin: Insets {
                                    top: tbl.top(row),
                                    ..Insets::ZERO
                                },
                                ..LayoutStyle::default()
                            });
                        }
                    });
            }
        })
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| {
            let latest = height_rebuild();
            let total = latest.total_height();
            *height_table.borrow_mut() = latest;
            patch.set_min_height(Dimension::Px(total));
        });
    })
    .tag(LIVE_SCROLL_TAG)
    .height(Dimension::Px(viewport_height))
    .on_event(EventKind::Scroll, move |payload| {
        let EventPayload::Scroll { y, .. } = payload else {
            return;
        };
        if let Some(cb) = &on_scroll_y {
            cb(y);
        }
        let mut tbl = scroll_table.borrow_mut();
        if tbl.len() != count() {
            *tbl = scroll_rebuild();
        }
        let anchor = tbl.row_at_offset(y);
        let start = anchor.saturating_sub(OVERSCAN_ROWS);
        if start == first.get_untracked() {
            return;
        }
        first.set(start);
        let n = scroll_slots.len();
        let total = tbl.len();
        drop(tbl);
        for (s, slot) in scroll_slots.iter().enumerate() {
            let row = slot_row(start, s, n);
            if slot.get_untracked() != row {
                slot.set(row);
            }
        }
        if let Some(cb) = &on_end_reached
            && total > 0
            && start + n >= total.saturating_sub(2)
            && last_triggered.get() != Some(total)
        {
            last_triggered.set(Some(total));
            cb();
        }
    })
}

/// One section inside a [`sectioned_virtual_list`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListSection {
    /// Header title pinned at the top while this section is scrolled through.
    pub title: String,
    /// Number of item rows in this section.
    pub item_count: usize,
}

impl ListSection {
    /// Creates a section with `title` and `item_count` rows.
    #[must_use]
    pub fn new(title: impl Into<String>, item_count: usize) -> Self {
        Self {
            title: title.into(),
            item_count,
        }
    }
}

/// Flattened row address inside a [`sectioned_virtual_list`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionRow {
    /// Section header row for `section`.
    Header {
        /// Zero-based section index.
        section: usize,
    },
    /// Item row `item` inside `section`.
    Item {
        /// Zero-based section index.
        section: usize,
        /// Zero-based item index within `section`.
        item: usize,
    },
}

/// Resolves a flattened row index into either a section header or a `(section, item)` pair.
#[must_use]
pub fn resolve_section_row(sections: &[ListSection], flat_index: usize) -> Option<SectionRow> {
    let mut cursor = 0usize;
    for (s_idx, sec) in sections.iter().enumerate() {
        if flat_index == cursor {
            return Some(SectionRow::Header { section: s_idx });
        }
        cursor += 1;
        if flat_index < cursor + sec.item_count {
            return Some(SectionRow::Item {
                section: s_idx,
                item: flat_index - cursor,
            });
        }
        cursor += sec.item_count;
    }
    None
}

/// A recycled virtual list organized into [`ListSection`]s with a sticky section header pinned at
/// the top of the viewport as you scroll through sections.
#[allow(clippy::too_many_arguments)]
pub fn sectioned_virtual_list<'a>(
    cx: &'a mut UiContext<'_>,
    sections: Vec<ListSection>,
    header_height: f32,
    row_height: f32,
    gap: f32,
    viewport_height: f32,
    theme: Theme,
    cell: impl Fn(&mut UiContext<'_>, Signal<Option<SectionRow>>) + 'static,
) -> NodeBuilder<'a> {
    let sections = Rc::new(sections);
    let total_rows: usize = sections.iter().map(|s| 1 + s.item_count).sum();
    let heights: Vec<f32> = (0..total_rows)
        .map(|i| match resolve_section_row(&sections, i) {
            Some(SectionRow::Header { .. }) => header_height,
            _ => row_height,
        })
        .collect();
    let offsets = Rc::new(VariableOffsets::new(heights, gap));
    let sticky_section = cx.component_state(0usize);
    let cell = Rc::new(cell);

    let sticky_sections = Rc::clone(&sections);
    let list_sections = Rc::clone(&sections);
    let scroll_sections = Rc::clone(&sections);
    let scroll_offsets = Rc::clone(&offsets);

    cx.zstack(move |cx| {
        let cell_sections = Rc::clone(&list_sections);
        let height_sections = Rc::clone(&list_sections);
        let on_scroll_y: Rc<dyn Fn(f32)> = Rc::new(move |y| {
            let flat = scroll_offsets.row_at_offset(y);
            if let Some(row) = resolve_section_row(&scroll_sections, flat) {
                let s = match row {
                    SectionRow::Header { section } | SectionRow::Item { section, .. } => section,
                };
                sticky_section.set_if_changed(s);
            }
        });
        virtual_list_variable_inner(
            cx,
            Rc::new(move || total_rows),
            Rc::new(move |i| match resolve_section_row(&height_sections, i) {
                Some(SectionRow::Header { .. }) => header_height,
                _ => row_height,
            }),
            header_height.min(row_height),
            gap,
            viewport_height,
            None,
            Some(on_scroll_y),
            Rc::new(move |cx, flat_idx| {
                let row_sig = cx.use_derived({
                    let secs = Rc::clone(&cell_sections);
                    move || resolve_section_row(&secs, flat_idx.get())
                });
                cell(cx, row_sig);
            }),
        );

        // Sticky current-section header pinned at the top edge.
        if !sticky_sections.is_empty() {
            let titles = Rc::clone(&sticky_sections);
            cx.hstack(move |cx| {
                cx.reactive_text(move || {
                    titles
                        .get(sticky_section.get())
                        .map(|s| s.title.clone())
                        .unwrap_or_default()
                })
                .a11y_role(A11yRole::Header)
                .text_style(TextStyle::label(theme).weight(700).color(theme.ink_secondary));
            })
            .tag("sticky-section-header")
            .align_items(Align::Center)
            .padding(Insets::symmetric(theme.xs, theme.l))
            .height(Dimension::Px(header_height))
            .width(Dimension::Percent(100.0))
            .background(theme.surface)
            .border(theme.hairline_width, theme.hairline);
        }
    })
    .tag("sectioned-virtual-list")
    .width(Dimension::Percent(100.0))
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

    /// With as many on either side, a row had three rows of time to get its picture, and the three above were of no use to anybody.
    #[test]
    fn the_spare_rows_are_on_the_side_the_list_moves_to() {
        const ROW: f32 = 50.0;
        let pool = pool_size(400.0, ROW, OVERSCAN_ROWS);
        let mut heading = Heading::default();
        // How many whole rows are there above and below what is seen.
        let mut spare = |y: f32| {
            let start = window_start(y, ROW, heading.above(y, ROW));
            ((y / ROW).floor() as usize - start, start + pool - ((y + 400.0) / ROW).ceil() as usize)
        };
        for y in [1_000.0, 1_030.0, 1_500.0] {
            let (above, below) = spare(y);
            assert!(above == 1 && below >= 5, "going down at {y}: {above} above and {below} below");
        }
        assert_eq!(spare(1_470.0).0, 1, "a finger that rests is never quite still");
        assert_eq!(spare(1_500.0).0, 1);
        for y in [1_440.0, 1_400.0, 1_449.0, 900.0] {
            let (above, below) = spare(y);
            assert!(above == 5 && below >= 1, "going up at {y}: {above} above and {below} below");
        }
        assert_eq!(spare(980.0).0, 1, "and down again");
    }

    #[test]
    fn window_math() {
        assert_eq!(window_start(0.0, 50.0, 3), 0);
        assert_eq!(window_start(-40.0, 50.0, 3), 0, "rubber-band overscroll");
        assert_eq!(window_start(1_000.0, 50.0, 3), 17);
        assert_eq!(pool_size(800.0, 50.0, 3), 16 + 1 + 6);
        assert_eq!(pool_size(800.0, 0.0, 3), 0);
    }

    #[test]
    fn variable_offsets_binary_search_and_anchor_delta() {
        let mut table = VariableOffsets::new(vec![40.0, 120.0, 60.0, 80.0], 8.0);
        assert_eq!(table.top(0), 0.0);
        assert_eq!(table.top(1), 48.0);
        assert_eq!(table.top(2), 176.0);
        assert_eq!(table.row_at_offset(0.0), 0);
        assert_eq!(table.row_at_offset(47.0), 0);
        assert_eq!(table.row_at_offset(48.0), 1);
        assert_eq!(table.row_at_offset(180.0), 2);
        // Growing an earlier row reports positive anchor shift; growing a later row reports 0.
        assert_eq!(table.set_height(0, 60.0, 2), 20.0);
        assert_eq!(table.set_height(3, 100.0, 2), 0.0);
        assert_eq!(table.top(2), 196.0);
    }

    #[test]
    fn section_row_resolution_maps_headers_and_items() {
        let secs = vec![ListSection::new("A", 2), ListSection::new("B", 1)];
        assert_eq!(resolve_section_row(&secs, 0), Some(SectionRow::Header { section: 0 }));
        assert_eq!(resolve_section_row(&secs, 1), Some(SectionRow::Item { section: 0, item: 0 }));
        assert_eq!(resolve_section_row(&secs, 2), Some(SectionRow::Item { section: 0, item: 1 }));
        assert_eq!(resolve_section_row(&secs, 3), Some(SectionRow::Header { section: 1 }));
        assert_eq!(resolve_section_row(&secs, 4), Some(SectionRow::Item { section: 1, item: 0 }));
        assert_eq!(resolve_section_row(&secs, 5), None);
    }
}
