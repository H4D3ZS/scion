//! Names React Native and Flutter developers already know, as thin aliases over the Scion arena.
//!
//! | You know                                   | Scion                                      |
//! |--------------------------------------------|--------------------------------------------|
//! | Flutter `Row` / `Column` / `Stack`         | [`Row::new`] / [`Column::new`] / [`Stack::new`] |
//! | Flutter `Spacer` / `SizedBox`              | [`Spacer::new`] / [`Spacer::fixed`]        |
//! | RN `Pressable` / `TouchableOpacity`        | [`Pressable::new`] + `.on_tap(..)`         |
//! | RN `ScrollView` / Flutter `SingleChildScrollView` | [`ScrollView::vertical`] / [`ScrollView::horizontal`] |
//! | RN `FlatList` / Flutter `ListView.builder` | [`VirtualList::builder`]                   |
//! | Flutter `GridView.builder`                 | [`VirtualGrid::builder`]                   |
//! | RN `Modal` / Flutter `showDialog`          | [`Modal::new`]                             |
//! | Flutter `showModalBottomSheet`             | [`BottomSheet::new`](crate::components::BottomSheet) |
//!
//! Every constructor returns the same concrete `NodeBuilder` as `cx.vstack(..)`, so all modifiers
//! (`.padding`, `.gap`, `.background`, `.on_tap`, ...) chain on it. There are no widget trees to
//! nest: children are built inside the closure, straight into the flat arena.

// `Row::new(cx, ..)` reads like Flutter's `Row(..)` but returns the arena `NodeBuilder`, not `Self`:
// the structs are only namespaces.
#![allow(clippy::new_ret_no_self)]

use std::rc::Rc;

use scion_core::{
    A11yRole, Align, Dimension, Justify, NodeBuilder, ScrollAxis, Signal, UiContext,
};

use crate::motion::{Kinetic, Spring};
use crate::theme::{Elevated, Elevation, Theme};
use crate::virtualize::{virtual_grid, virtual_list};

/// Flutter's `Row`: children laid out left to right, vertically centered.
///
/// ```
/// # use scion_ui::prelude::*;
/// # Runtime::new().build(|cx| {
/// Row::new(cx, |cx| {
///     cx.text("Total");
///     Spacer::new(cx);
///     cx.text("$42.00");
/// })
/// .gap(8.0);
/// # });
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Row;

impl Row {
    /// A horizontal row of `children`.
    pub fn new<'a>(
        cx: &'a mut UiContext<'_>,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        cx.hstack(children).align_items(Align::Center)
    }
}

/// Flutter's `Column` / a default React Native `View`: children stacked top to bottom.
#[derive(Clone, Copy, Debug)]
pub struct Column;

impl Column {
    /// A vertical column of `children`.
    pub fn new<'a>(
        cx: &'a mut UiContext<'_>,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        cx.vstack(children)
    }
}

/// Flutter's `Stack`: children layered on top of each other, last on top.
#[derive(Clone, Copy, Debug)]
pub struct Stack;

impl Stack {
    /// A stack of overlapping `children`.
    pub fn new<'a>(
        cx: &'a mut UiContext<'_>,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        cx.zstack(children)
    }
}

/// Flutter's `Spacer` (flexible) and `SizedBox` (fixed).
#[derive(Clone, Copy, Debug)]
pub struct Spacer;

impl Spacer {
    /// Takes up all free space along the parent's main axis.
    pub fn new<'a>(cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
        cx.view(|_| {}).flex_grow(1.0).flex_shrink(1.0).min_width(Dimension::Px(0.0))
    }

    /// A fixed `points` x `points` gap.
    pub fn fixed<'a>(cx: &'a mut UiContext<'_>, points: f32) -> NodeBuilder<'a> {
        cx.view(|_| {})
            .width(Dimension::Px(points))
            .height(Dimension::Px(points))
            .flex_shrink(0.0)
    }
}

/// React Native's `Pressable`: any content made tappable, announced as a button, with at least a
/// 44pt hit target. Chain `.on_tap(..)`, and `.touch_feedback(theme)` for a ripple or press.
///
/// ```
/// # use scion_ui::prelude::*;
/// # Runtime::new().build(|cx| {
/// let theme = Theme::shadcn();
/// let liked = cx.use_state(false);
/// Pressable::new(cx, |cx| {
///     Icon::system("heart", 20.0, theme.ink).mount(cx);
/// })
/// .a11y_label("Like")
/// .touch_feedback(theme)
/// .on_tap(move || liked.update(|l| *l = !*l));
/// # });
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Pressable;

impl Pressable {
    /// Tappable content.
    pub fn new<'a>(
        cx: &'a mut UiContext<'_>,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        cx.vstack(children)
            .a11y_role(A11yRole::Button)
            .align_items(Align::Center)
            .justify_content(Justify::Center)
            .min_width(Dimension::Px(44.0))
            .min_height(Dimension::Px(44.0))
    }
}

/// React Native's `ScrollView` / Flutter's `SingleChildScrollView`, backed by the native
/// `UIScrollView` / `ScrollView`.
#[derive(Clone, Copy, Debug)]
pub struct ScrollView;

impl ScrollView {
    /// A vertically scrolling container.
    pub fn vertical<'a>(
        cx: &'a mut UiContext<'_>,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        cx.scroll_view(ScrollAxis::Vertical, children)
    }

    /// A horizontally scrolling container.
    pub fn horizontal<'a>(
        cx: &'a mut UiContext<'_>,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        cx.scroll_view(ScrollAxis::Horizontal, children)
    }
}

/// React Native's `FlatList` / Flutter's `ListView.builder`: a recycled list that keeps only the
/// visible rows (plus overscan) mounted, however long `item_count` gets.
///
/// ```
/// # use scion_ui::prelude::*;
/// # Runtime::new().build(|cx| {
/// let names: Vec<String> = (0..1_000).map(|i| format!("Contact {i}")).collect();
/// let len = names.len();
/// VirtualList::builder(move || len, 56.0)
///     .gap(1.0)
///     .build(cx, move |cx, index| {
///         let names = names.clone();
///         cx.reactive_text(move || names.get(index.get()).cloned().unwrap_or_default());
///     });
/// # });
/// ```
#[derive(Clone)]
pub struct VirtualList {
    item_count: Rc<dyn Fn() -> usize>,
    item_extent: f32,
    gap: f32,
    viewport_height: Option<f32>,
}

impl VirtualList {
    /// A list of `item_count()` rows, each `item_extent` points tall. `item_count` is re-read
    /// reactively, so it may read signals.
    pub fn builder(item_count: impl Fn() -> usize + 'static, item_extent: f32) -> Self {
        Self { item_count: Rc::new(item_count), item_extent, gap: 0.0, viewport_height: None }
    }

    /// Space between rows.
    #[must_use]
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// Height of the visible window used to size the recycling pool (defaults to the screen).
    #[must_use]
    pub fn viewport_height(mut self, height: f32) -> Self {
        self.viewport_height = Some(height);
        self
    }

    /// Mounts the list; `item` builds one row and reads its current index from the signal.
    ///
    /// The pool is built up front and spare rows are hidden, so `item` also sees indexes past
    /// `item_count()`: use `items.get(index.get())`, never `items[index.get()]`.
    pub fn build<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        item: impl Fn(&mut UiContext<'_>, Signal<usize>) + 'static,
    ) -> NodeBuilder<'a> {
        let height = self.viewport_height.unwrap_or_else(|| cx.viewport().height);
        let count = self.item_count;
        virtual_list(cx, move || count(), self.item_extent, self.gap, height, item)
    }
}

/// Flutter's `GridView.builder`: a recycled grid of `columns` fixed-height cells.
#[derive(Clone)]
pub struct VirtualGrid {
    list: VirtualList,
    columns: usize,
}

impl VirtualGrid {
    /// A grid of `item_count()` cells in `columns` columns, each row `item_extent` points tall.
    pub fn builder(item_count: impl Fn() -> usize + 'static, columns: usize, item_extent: f32) -> Self {
        Self { list: VirtualList::builder(item_count, item_extent), columns }
    }

    /// Space between rows and columns.
    #[must_use]
    pub fn gap(mut self, gap: f32) -> Self {
        self.list = self.list.gap(gap);
        self
    }

    /// Height of the visible window used to size the recycling pool (defaults to the screen).
    #[must_use]
    pub fn viewport_height(mut self, height: f32) -> Self {
        self.list = self.list.viewport_height(height);
        self
    }

    /// Mounts the grid; `item` builds one cell and reads its current index from the signal.
    pub fn build<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        item: impl Fn(&mut UiContext<'_>, Signal<usize>) + 'static,
    ) -> NodeBuilder<'a> {
        let list = self.list;
        let height = list.viewport_height.unwrap_or_else(|| cx.viewport().height);
        let count = list.item_count;
        virtual_grid(cx, move || count(), self.columns, list.item_extent, list.gap, height, item)
    }
}

/// React Native's `Modal` / Flutter's `showDialog`: a centered card over a scrim, shown while
/// `visible` is `true`. Tapping the backdrop closes it unless [`Modal::dismissible`] is `false`.
///
/// ```
/// # use scion_ui::prelude::*;
/// # Runtime::new().build(|cx| {
/// let theme = Theme::shadcn();
/// let open = cx.use_state(false);
/// cx.button("Show").on_tap(move || open.set(true));
/// Modal::new(theme).mount(cx, open, move |cx| {
///     cx.text("Saved").text_style(TextStyle::title(theme));
///     button(cx, "Done", ButtonVariant::Primary, theme).on_tap(move || open.set(false));
/// });
/// # });
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Modal {
    theme: Theme,
    dismissible: bool,
    max_width: f32,
}

impl Modal {
    /// A modal styled by `theme`.
    #[must_use]
    pub const fn new(theme: Theme) -> Self {
        Self { theme, dismissible: true, max_width: 420.0 }
    }

    /// Whether a backdrop tap closes the modal (default `true`). Android's Back closes it either way: whether there is a button to
    /// close it is not known here. One that has to be answered is `.mount(..).requires_answer()`.
    #[must_use]
    pub const fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    /// Widest the card grows on tablets (default 420pt).
    #[must_use]
    pub const fn max_width(mut self, points: f32) -> Self {
        self.max_width = points;
        self
    }

    /// Mounts the modal, driven by `visible`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        visible: Signal<bool>,
        children: impl FnOnce(&mut UiContext<'_>) + 'static,
    ) -> NodeBuilder<'a> {
        // It may follow something else that comes back, such as the row it was opened for.
        cx.restores_if_it_fits(visible);
        let Self { theme, dismissible, max_width } = self;
        cx.overlay(visible, dismissible, move |cx| {
            cx.vstack(move |cx| {
                cx.vstack(children)
                    .tag("modal-surface")
                    .gap(theme.m)
                    .padding(Theme::inset(theme.l))
                    .elevated(theme, Elevation::Overlay)
                    .width(Dimension::Percent(100.0))
                    .max_width(Dimension::Px(max_width))
                    .entrance(0, 0);
            })
            .align_items(Align::Center)
            .justify_content(Justify::Center)
            .padding(Theme::inset(theme.l))
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        })
        .transition(Spring::landing().transition())
        .a11y_label("Dismiss")
        .background(theme.scrim)
        .width(Dimension::Percent(100.0))
    }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    #[test]
    fn row_and_column_are_flat_arena_containers() {
        let mut rt = Runtime::new();
        rt.build(|cx| {
            Column::new(cx, |cx| {
                Row::new(cx, |cx| {
                    cx.text("a");
                    Spacer::new(cx);
                    cx.text("b");
                });
            });
        });
        assert_eq!(rt.node_count(), 5);
    }

    #[test]
    fn modal_closes_on_backdrop_and_virtual_list_recycles() {
        let mut rt = Runtime::new();
        let open = rt.build(|cx| {
            let theme = Theme::shadcn();
            let open = cx.use_state(true);
            Modal::new(theme).mount(cx, open, move |cx| {
                cx.text("Hi").text_style(TextStyle::body(theme));
            });
            VirtualList::builder(|| 10_000, 44.0).viewport_height(600.0).build(cx, |cx, i| {
                cx.reactive_text(move || i.get().to_string());
            });
            open
        });
        let rows = rt.nodes().filter(|(_, n)| n.text.as_deref().is_some_and(|t| t.parse::<usize>().is_ok())).count();
        assert!(rows < 40, "only the visible window is mounted, got {rows}");
        let backdrop = rt
            .nodes()
            .find(|(_, n)| n.a11y_label.as_deref() == Some("Dismiss"))
            .and_then(|(_, n)| n.event_handlers.get(&EventKind::Tap).copied())
            .expect("backdrop handler");
        rt.dispatch_event(backdrop, EventPayload::Click);
        assert!(!open.get_untracked());
    }
}
