//! Responsive layout primitives for Project Scion (`scion_ui::responsive`).
//!
//! Provides a three-tier [`Breakpoint`] model (`Compact` `<600pt`, `Medium` `600..839pt`,
//! `Expanded` `>=840pt`), [`ResponsiveExt`] (`cx.responsive(compact, medium, expanded)`),
//! [`ResponsiveGrid`] (equal-column cards with `min_width = 0` and `flex_basis = 0` so nothing
//! overflows even on `320pt` phones), [`PageScaffold`] (safe-area insets, fluid `16`/`20`/`32pt`
//! gutters, centered max-width on `Expanded`, and bottom dock clearance), and [`MasterDetail`]
//! (stacked on `Compact`, split-pane on `Expanded`).

use scion_core::{
    Align, Dimension, EventKind, EventPayload, Insets, KeyboardBehavior, NodeBuilder, ScrollAxis,
    Signal, SizeClass, SpringConfig, UiContext, Viewport, WidthClass,
};

use crate::fit::{Fit, in_room};
use crate::motion::MotionModifiers;
use crate::theme::Theme;

/// Three-tier responsive width breakpoint matching iOS, Android, and tablet/desktop form factors.
///
/// - [`Breakpoint::Compact`]: `< 600pt` (phones, iPhone SE 320pt through Pro Max 430pt).
/// - [`Breakpoint::Medium`]: `600..839pt` (foldables, iPad portrait 768pt, Split View).
/// - [`Breakpoint::Expanded`]: `>= 840pt` (iPad landscape, desktop windows, Stage Manager).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Breakpoint {
    /// Narrow phone viewport (`width < 600pt`).
    Compact,
    /// Medium tablet/foldable viewport (`600pt <= width < 840pt`).
    Medium,
    /// Wide tablet/desktop viewport (`width >= 840pt`).
    Expanded,
}

impl Breakpoint {
    /// Upper bound (exclusive) for [`Breakpoint::Compact`] in logical points.
    pub const COMPACT_MAX_EXCLUSIVE: f32 = 600.0;
    /// Upper bound (exclusive) for [`Breakpoint::Medium`] in logical points.
    pub const MEDIUM_MAX_EXCLUSIVE: f32 = 840.0;
    /// Default horizontal page gutter on [`Breakpoint::Compact`] (`16pt`).
    pub const COMPACT_GUTTER: f32 = 16.0;
    /// Default horizontal page gutter on [`Breakpoint::Medium`] (`20pt`).
    pub const MEDIUM_GUTTER: f32 = 20.0;
    /// Default horizontal page gutter on [`Breakpoint::Expanded`] (`32pt`).
    pub const EXPANDED_GUTTER: f32 = 32.0;

    /// Classifies a logical viewport width in points into a [`Breakpoint`].
    #[must_use]
    #[inline]
    pub fn from_width(width: f32) -> Self {
        if width < Self::COMPACT_MAX_EXCLUSIVE {
            Self::Compact
        } else if width < Self::MEDIUM_MAX_EXCLUSIVE {
            Self::Medium
        } else {
            Self::Expanded
        }
    }

    /// Classifies a [`Viewport`] into a [`Breakpoint`].
    #[must_use]
    #[inline]
    pub fn from_viewport(viewport: &Viewport) -> Self {
        Self::from_width(viewport.width)
    }

    /// Converts a `scion-core` [`SizeClass`] into a [`Breakpoint`].
    #[must_use]
    #[inline]
    pub const fn from_size_class(size_class: SizeClass) -> Self {
        match size_class {
            SizeClass::Compact => Self::Compact,
            SizeClass::Medium => Self::Medium,
            SizeClass::Expanded => Self::Expanded,
        }
    }

    /// Returns the horizontal page gutter in logical points (`16pt` / `20pt` / `32pt`).
    #[must_use]
    #[inline]
    pub const fn gutter(self) -> f32 {
        match self {
            Self::Compact => Self::COMPACT_GUTTER,
            Self::Medium => Self::MEDIUM_GUTTER,
            Self::Expanded => Self::EXPANDED_GUTTER,
        }
    }

    /// Selects one of three values based on this breakpoint.
    #[must_use]
    #[inline]
    pub fn select<T>(self, compact: T, medium: T, expanded: T) -> T {
        match self {
            Self::Compact => compact,
            Self::Medium => medium,
            Self::Expanded => expanded,
        }
    }

    /// Returns `true` when this breakpoint is [`Breakpoint::Compact`].
    #[must_use]
    #[inline]
    pub const fn is_compact(self) -> bool {
        matches!(self, Self::Compact)
    }

    /// Returns `true` when this breakpoint is [`Breakpoint::Medium`].
    #[must_use]
    #[inline]
    pub const fn is_medium(self) -> bool {
        matches!(self, Self::Medium)
    }

    /// Returns `true` when this breakpoint is [`Breakpoint::Expanded`].
    #[must_use]
    #[inline]
    pub const fn is_expanded(self) -> bool {
        matches!(self, Self::Expanded)
    }
}

impl From<SizeClass> for Breakpoint {
    #[inline]
    fn from(value: SizeClass) -> Self {
        Self::from_size_class(value)
    }
}

impl From<Breakpoint> for SizeClass {
    #[inline]
    fn from(value: Breakpoint) -> Self {
        match value {
            Breakpoint::Compact => Self::Compact,
            Breakpoint::Medium => Self::Medium,
            Breakpoint::Expanded => Self::Expanded,
        }
    }
}

/// Extension trait adding [`ResponsiveExt::breakpoint`] and
/// [`ResponsiveExt::responsive`] to [`UiContext`] and [`Viewport`].
pub trait ResponsiveExt {
    /// Returns the active [`Breakpoint`] for the current viewport.
    fn breakpoint(&self) -> Breakpoint;

    /// Returns `compact` on `<600pt`, `medium` on `600..839pt`, and `expanded` on `>=840pt`.
    fn responsive<T>(&self, compact: T, medium: T, expanded: T) -> T {
        self.breakpoint().select(compact, medium, expanded)
    }
}

impl ResponsiveExt for Viewport {
    #[inline]
    fn breakpoint(&self) -> Breakpoint {
        Breakpoint::from_viewport(self)
    }
}

impl ResponsiveExt for UiContext<'_> {
    #[inline]
    fn breakpoint(&self) -> Breakpoint {
        Breakpoint::from_viewport(&self.viewport())
    }
}

/// Overflow-safe responsive grid that auto-computes equal columns with `min_width = 0` and
/// `flex_basis = 0` so cards and media tiles never overflow narrow (`320pt`) viewports.
///
/// Two mounting modes are provided:
/// - [`ResponsiveGrid::mount_items`] lays out a slice of items into equal-width flex rows where
///   every cell gets `min_width = 0` and `flex_basis = 0` (exact equal column widths regardless
///   of intrinsic content length, with invisible spacers padding the final partial row).
/// - [`ResponsiveGrid::mount`] mounts an `AutoGrid` container (ideal when children are reactively
///   shown/hidden for live search/filter screens so hidden items leave zero holes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResponsiveGrid {
    min_item_width: f32,
    gap: f32,
    columns_override: Option<(usize, usize, usize)>,
    max_columns: usize,
}

impl Default for ResponsiveGrid {
    fn default() -> Self {
        Self::new()
    }
}

impl ResponsiveGrid {
    /// Creates a grid with sensible card defaults (`min_item_width = 150pt`, `gap = 12pt`,
    /// `max_columns = 6`). At `320pt` SE this yields 1 column; at `375pt`/`430pt` phones 2
    /// columns; at `768pt` iPad 4 columns.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            min_item_width: 150.0,
            gap: 12.0,
            columns_override: None,
            max_columns: 6,
        }
    }

    /// Creates a grid that auto-fits as many equal columns of at least `min_item_width` points
    /// as fit inside the available width.
    #[must_use]
    pub const fn with_min_width(min_item_width: f32) -> Self {
        Self {
            min_item_width,
            ..Self::new()
        }
    }

    /// Creates a grid with explicit equal column counts per [`Breakpoint`].
    #[must_use]
    pub const fn columns(compact: usize, medium: usize, expanded: usize) -> Self {
        Self {
            columns_override: Some((compact, medium, expanded)),
            ..Self::new()
        }
    }

    /// Sets the row and column gap in logical points.
    #[must_use]
    pub const fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// Caps the maximum number of auto-computed columns (default `6`).
    #[must_use]
    pub const fn max_columns(mut self, max_columns: usize) -> Self {
        self.max_columns = max_columns;
        self
    }

    /// Computes the number of columns for a given container inner width in logical points
    /// (always `>= 1`).
    #[must_use]
    pub fn resolve_columns(&self, available_width: f32) -> usize {
        if let Some((compact, medium, expanded)) = self.columns_override {
            let cols = Breakpoint::from_width(available_width).select(compact, medium, expanded);
            return cols.max(1);
        }
        Self::fitting(available_width, self.min_item_width, self.gap, self.max_columns)
    }

    fn fitting(available_width: f32, min_item_width: f32, gap: f32, max_columns: usize) -> usize {
        let w = available_width.max(1.0);
        let min_w = min_item_width.max(1.0);
        let g = gap.max(0.0);
        let fit = ((w + g) / (min_w + g)).floor().max(1.0) as usize;
        fit.min(max_columns.max(1))
    }

    /// Computes the column count for the current viewport, accounting for standard page gutters.
    #[must_use]
    pub fn columns_for_viewport(&self, viewport: &Viewport) -> usize {
        if let Some((compact, medium, expanded)) = self.columns_override {
            return Breakpoint::from_viewport(viewport)
                .select(compact, medium, expanded)
                .max(1);
        }
        Self::fitting(Fit::of(*viewport).room(), self.min_cell(viewport), self.gap, self.max_columns)
    }

    /// The least width of a cell in the type size in force. It is given for the usual one, and a card that holds "Court Classic" there
    /// holds up to a third more. Beyond that the card grows with its words, and there are fewer columns.
    fn min_cell(self, viewport: &Viewport) -> f32 {
        self.min_item_width * if viewport.font_scale > 1.34 { viewport.font_scale } else { 1.0 }
    }

    /// The width of one of `columns` cells in `inner` points.
    fn cell_width(self, columns: usize, inner: f32) -> f32 {
        let columns = columns.max(1) as f32;
        ((inner - self.gap.max(0.0) * (columns - 1.0)) / columns).max(1.0)
    }

    /// Mounts a CSS-Grid-backed responsive grid (`AutoGrid`) where hidden children collapse out
    /// of flow cleanly (ideal for live search/filter grids). Every child receives `min_width = 0`
    /// in `scion-layout` so long text or wide artwork never overflows the track.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        let vp = cx.viewport();
        let bp = Breakpoint::from_viewport(&vp);
        let inner = Fit::of(vp).room().max(1.0);
        let effective_min = match self.columns_override {
            Some((compact, medium, expanded)) => {
                let cols = bp.select(compact, medium, expanded).max(1) as f32;
                let total_gap = self.gap.max(0.0) * (cols - 1.0);
                ((inner - total_gap) / cols).floor().max(1.0)
            }
            None => self.min_cell(&vp).max(1.0).min(inner),
        };
        let cell = self.cell_width(self.columns_for_viewport(&vp), inner);
        let builder = cx
            .auto_grid(effective_min, |cx| in_room(cx, cell, children))
            .gap(self.gap)
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0));

        if let Some((c, m, e)) = self.columns_override {
            // Exact equal columns per size class: `repeat(N, minmax(0, 1fr))` via scion-layout.
            let clamp = |n: usize| n.clamp(1, usize::from(u16::MAX)) as u16;
            return builder.tag(scion_layout::GridColumns::new(clamp(c), clamp(m), clamp(e)).tag());
        }
        builder
    }

    /// Mounts `items` into equal-column horizontal rows where every cell has `min_width = 0` and
    /// `flex_basis = 0` (via `flex_grow(1.0)` + `min_width(Dimension::Px(0.0))`), guaranteeing
    /// identical card widths regardless of content length and zero horizontal overflow at every
    /// viewport width.
    pub fn mount_items<'a, T>(
        self,
        cx: &'a mut UiContext<'_>,
        items: &[T],
        mut render_item: impl FnMut(&mut UiContext<'_>, usize, &T),
    ) -> NodeBuilder<'a> {
        let vp = cx.viewport();
        let cols = self.columns_for_viewport(&vp);
        let gap = self.gap;
        let cell = self.cell_width(cols, Fit::of(vp).room());

        cx.vstack(|cx| {
            for (row_idx, chunk) in items.chunks(cols).enumerate() {
                let base_idx = row_idx * cols;
                cx.hstack(|cx| {
                    for (col_idx, item) in chunk.iter().enumerate() {
                        let idx = base_idx + col_idx;
                        cx.vstack(|cx| {
                            in_room(cx, cell, |cx| render_item(cx, idx, item));
                        })
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                    }
                    // Pad trailing partial row with invisible equal-width spacers so cards match
                    // the column width of full rows.
                    for _ in chunk.len()..cols {
                        cx.view(|_| {})
                            .flex_grow(1.0)
                            .min_width(Dimension::Px(0.0));
                    }
                })
                .gap(gap)
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0));
            }
        })
        .gap(gap)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Standard page shell providing automatic safe-area insets, fluid `16pt` / `20pt` / `32pt`
/// horizontal gutters across [`Breakpoint::Compact`] / [`Breakpoint::Medium`] /
/// [`Breakpoint::Expanded`], centered max-width reading column on `Expanded`, keyboard avoidance,
/// and bottom dock clearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageScaffold {
    theme: Theme,
    max_content_width: f32,
    gap: f32,
    scrollable: bool,
    dock_clearance: Option<f32>,
    scroll_y: Option<Signal<f32>>,
}

/// The margin [`PageScaffold`] keeps on each side of a window `width` points wide: on phones 16 below 414 points and 20
/// from there (Plus, Pro Max, landscape), which is where the system puts its own titles, but 16 again where the type is so large that a word needs the difference.
pub(crate) fn page_gutter(width: f32, font_scale: f32) -> f32 {
    match Breakpoint::from_width(width) {
        Breakpoint::Compact if width >= 414.0 && font_scale < LARGE_TYPE => Breakpoint::MEDIUM_GUTTER,
        size => size.gutter(),
    }
}

/// The page's margin on both sides of `part`, for the window it is in now.
fn margins(part: NodeBuilder<'_>, initial: f32, compact: f32) {
    part.padding(Insets::symmetric(0.0, initial))
        .on_compact(move |s| s.padding(Insets::symmetric(0.0, compact)))
        .on_medium(|s| s.padding(Insets::symmetric(0.0, Breakpoint::MEDIUM_GUTTER)))
        .on_expanded(|s| s.padding(Insets::symmetric(0.0, Breakpoint::EXPANDED_GUTTER)));
}

/// From here on margins give way to words: a line holds about ten letters on a phone.
pub(crate) const LARGE_TYPE: f32 = 2.0;

impl PageScaffold {
    /// Default centered maximum content width on [`Breakpoint::Expanded`] (`840pt`).
    pub const DEFAULT_MAX_WIDTH: f32 = 840.0;

    /// Creates a new [`PageScaffold`] styled by `theme`.
    #[must_use]
    pub const fn new(theme: Theme) -> Self {
        Self {
            theme,
            max_content_width: Self::DEFAULT_MAX_WIDTH,
            gap: theme.m,
            scrollable: true,
            dock_clearance: None,
            scroll_y: None,
        }
    }

    /// Sets the centered maximum content width applied on [`Breakpoint::Expanded`].
    #[must_use]
    pub const fn max_content_width(mut self, max_width: f32) -> Self {
        self.max_content_width = max_width;
        self
    }

    /// Sets the vertical gap between body children (default `theme.m`).
    #[must_use]
    pub const fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// Controls whether the main body scrolls vertically (default `true`).
    #[must_use]
    pub const fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = scrollable;
        self
    }

    /// Sets explicit extra bottom clearance inside the body (e.g. `72.0pt` for a floating dock).
    /// When omitted, mounting with a footer automatically adds `theme.l` breathing room above it.
    #[must_use]
    pub const fn dock_clearance(mut self, clearance: f32) -> Self {
        self.dock_clearance = Some(clearance);
        self
    }

    /// Reports the body's vertical scroll offset (in points, from the top) into `scroll_y`, which
    /// is what [`crate::components::large_title_bar`] reads to collapse:
    ///
    /// ```
    /// # use scion_ui::prelude::*;
    /// # fn page(cx: &mut UiContext<'_>, theme: Theme) {
    /// let scroll_y = cx.create_signal(0.0f32);
    /// PageScaffold::new(theme).track_scroll(scroll_y).mount(cx, move |cx| {
    ///     large_title_bar(cx, "Accounts", scroll_y, theme);
    /// });
    /// # }
    /// ```
    ///
    /// The signal is written only when the offset moves at least half a point, so a flick does
    /// not queue a frame per scroll event. Ignored when [`Self::scrollable`] is `false`.
    #[must_use]
    pub const fn track_scroll(mut self, scroll_y: Signal<f32>) -> Self {
        self.scroll_y = Some(scroll_y);
        self
    }

    /// Mounts a screen headed by a collapsing large title, the whole arrangement in one call:
    /// the inline bar is pinned above the body, the display title is the first thing in it, and
    /// the scaffold's own scroll reporting hands one to the other.
    ///
    /// ```
    /// # use scion_ui::prelude::*;
    /// # fn page(cx: &mut UiContext<'_>, theme: Theme) {
    /// PageScaffold::new(theme).mount_with_large_title(cx, "Accounts", |cx| {
    ///     cx.text("One row per account");
    /// });
    /// # }
    /// ```
    ///
    /// Use [`Self::track_scroll`] with [`crate::components::large_title_bar`] instead only when
    /// something else on the screen also has to follow the scroll offset.
    pub fn mount_with_large_title<'a>(
        mut self,
        cx: &'a mut UiContext<'_>,
        title: impl Into<String>,
        body: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let title = title.into();
        let scroll_y = match self.scroll_y {
            Some(existing) => existing,
            None => {
                let created = cx.component_state(0.0f32);
                self.scroll_y = Some(created);
                created
            }
        };
        let pinned = title.clone();
        self.mount_with_header(
            cx,
            move |cx| {
                crate::components::large_title_compact(cx, pinned, scroll_y, theme);
            },
            move |cx| {
                crate::components::large_title_display(cx, title, scroll_y, theme);
                body(cx);
            },
        )
    }

    /// Mounts a full-screen scaffold with scrollable (or static) `body`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        body: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        self.mount_inner(cx, None::<fn(&mut UiContext<'_>)>, body, None::<fn(&mut UiContext<'_>)>)
    }

    /// Mounts a full-screen scaffold with `body` above a pinned full-width `footer`
    /// (such as [`crate::components::tab_dock`] or [`crate::components::sticky_bar`]).
    pub fn mount_with_footer<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        body: impl FnOnce(&mut UiContext<'_>),
        footer: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        self.mount_inner(cx, None::<fn(&mut UiContext<'_>)>, body, Some(footer))
    }

    /// Mounts a full-screen scaffold with a pinned top `header` (such as
    /// [`crate::components::app_bar`]), a responsive `body`, and a pinned bottom `footer`.
    pub fn mount_with_chrome<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        header: impl FnOnce(&mut UiContext<'_>),
        body: impl FnOnce(&mut UiContext<'_>),
        footer: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        self.mount_inner(cx, Some(header), body, Some(footer))
    }

    /// Mounts a full-screen scaffold with a pinned top `header` and a responsive `body`.
    pub fn mount_with_header<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        header: impl FnOnce(&mut UiContext<'_>),
        body: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        self.mount_inner(cx, Some(header), body, None::<fn(&mut UiContext<'_>)>)
    }

    fn mount_inner<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        header: Option<impl FnOnce(&mut UiContext<'_>)>,
        body: impl FnOnce(&mut UiContext<'_>),
        footer: Option<impl FnOnce(&mut UiContext<'_>)>,
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let gap = self.gap;
        let max_w = self.max_content_width;
        let scrollable = self.scrollable;
        let scroll_y = self.scroll_y;
        let has_footer = footer.is_some();
        let clearance = self
            .dock_clearance
            .unwrap_or(if has_footer { theme.l } else { 0.0 });
        let bp = cx.breakpoint();
        let Viewport { width, font_scale, .. } = cx.viewport();
        let compact_gutter = page_gutter(width.min(Breakpoint::COMPACT_MAX_EXCLUSIVE - 1.0), font_scale);
        let initial_gutter = page_gutter(width, font_scale);
        let has_header = header.is_some();
        // Top inset is owned once, by the safe-top spacer above the column: an app bar sits
        // `safe.top + 8`, a bare page starts its first heading at `safe.top + 12` (16 wide).
        let top_for = move |wide: f32| if has_header { 8.0 } else { wide };
        let initial_v_top = top_for(if bp.is_compact() { theme.m } else { theme.l });
        let initial_v_bottom = if has_footer { 0.0 } else { initial_v_top };

        cx.screen(move |cx| {
            cx.vstack(move |cx| {
                cx.view(|_| {}).tag(scion_layout::SAFE_TOP_TAG).width(Dimension::Percent(100.0));
                // Responsive centered content column with a max-width on Expanded viewports. The 16pt / 20pt / 32pt gutters are
                // in what is scrolled and not around it: shadows and strips that scroll sideways would end at them.
                let mut column = cx.vstack(move |cx| {
                    if let Some(render_header) = header {
                        let header = cx
                            .vstack(render_header)
                            .gap(theme.s)
                            .width(Dimension::Percent(100.0))
                            .min_width(Dimension::Px(0.0));
                        margins(header, initial_gutter, compact_gutter);
                    }
                    if scrollable {
                        let mut scroller = cx
                            .scroll_view(ScrollAxis::Vertical, move |cx| {
                                body(cx);
                                if clearance > 0.0 {
                                    cx.view(|_| {})
                                        .height(Dimension::Px(clearance))
                                        .width(Dimension::Percent(100.0));
                                }
                            })
                            .flex_grow(1.0)
                            .gap(gap)
                            .width(Dimension::Percent(100.0))
                            .min_width(Dimension::Px(0.0))
                            .min_height(Dimension::Px(0.0));
                        if let Some(reported) = scroll_y {
                            scroller = scroller.on_event(EventKind::Scroll, move |payload| {
                                let EventPayload::Scroll { y, .. } = payload else {
                                    return;
                                };
                                // Half a point: a collapsing title is drawn from this, and a flick
                                // sends far more events than there are visible positions.
                                if (y - reported.get_untracked()).abs() >= 0.5 {
                                    reported.set(y);
                                }
                            });
                        }
                        margins(scroller, initial_gutter, compact_gutter);
                    } else {
                        let body = cx.vstack(move |cx| {
                            body(cx);
                            if clearance > 0.0 {
                                cx.view(|_| {})
                                    .height(Dimension::Px(clearance))
                                    .width(Dimension::Percent(100.0));
                            }
                        })
                        .flex_grow(1.0)
                        .gap(gap)
                        .width(Dimension::Percent(100.0))
                        .min_width(Dimension::Px(0.0))
                        .min_height(Dimension::Px(0.0));
                        margins(body, initial_gutter, compact_gutter);
                    }
                })
                .flex_grow(1.0)
                .gap(gap)
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0))
                .min_height(Dimension::Px(0.0))
                .padding(Insets {
                    top: initial_v_top,
                    bottom: initial_v_bottom,
                    left: 0.0,
                    right: 0.0,
                })
                .on_compact(move |s| {
                    s.padding(Insets {
                        top: top_for(theme.m),
                        bottom: if has_footer { 0.0 } else { theme.m },
                        left: 0.0,
                        right: 0.0,
                    })
                })
                .on_medium(move |s| {
                    s.padding(Insets {
                        top: top_for(theme.l),
                        bottom: if has_footer { 0.0 } else { theme.l },
                        left: 0.0,
                        right: 0.0,
                    })
                })
                .on_expanded(move |s| {
                    s.padding(Insets {
                        top: top_for(theme.l),
                        bottom: if has_footer { 0.0 } else { theme.l },
                        left: 0.0,
                        right: 0.0,
                    })
                    .max_width(Dimension::Px(max_w))
                });
                if bp.is_expanded() {
                    column = column.max_width(Dimension::Px(max_w));
                }
                let _ = column;

                // Bottom inset, exactly once: a tab dock claims it inside its glass; any other
                // footer (or none) gets a spacer underneath.
                crate::components::reset_safe_bottom_claim();
                if let Some(render_footer) = footer {
                    cx.vstack(render_footer)
                        .width(Dimension::Percent(100.0))
                        .min_width(Dimension::Px(0.0));
                }
                if !crate::components::safe_bottom_claimed() {
                    cx.view(|_| {}).tag(scion_layout::SAFE_BOTTOM_TAG).width(Dimension::Percent(100.0));
                }
            })
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        })
        .tag(scion_layout::SAFE_SIDES_TAG)
        .background(theme.surface)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0))
        .avoid_keyboard(KeyboardBehavior::PadBottom)
    }
}

/// Responsive master-detail layout: stacked vertically on [`Breakpoint::Compact`] (and `Medium`
/// by default), automatically splitting into a side-by-side split-pane on
/// [`Breakpoint::Expanded`] (`>= 840pt`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MasterDetail {
    theme: Theme,
    master_width: f32,
    split_at: f32,
    gap: f32,
    layout_spring: Option<SpringConfig>,
}

/// The modern name for the adaptive list/detail navigation container: a single column that stacks
/// list over detail on [`WidthClass::Compact`] and splits into side-by-side panes on
/// [`WidthClass::Expanded`] and wider. An alias of [`MasterDetail`].
pub type ListDetailPane = MasterDetail;

impl MasterDetail {
    /// Creates a [`MasterDetail`] / [`ListDetailPane`] using `theme` defaults (`320pt` master
    /// column, splitting at `840pt` / [`Breakpoint::Expanded`]) with a snappy FLIP layout
    /// transition when the split engages on resize / rotation.
    #[must_use]
    pub const fn new(theme: Theme) -> Self {
        Self {
            theme,
            master_width: 320.0,
            split_at: Breakpoint::MEDIUM_MAX_EXCLUSIVE,
            gap: theme.l,
            layout_spring: Some(SpringConfig::snappy()),
        }
    }

    /// Sets the FLIP [`SpringConfig`] the panes animate with when the layout changes
    /// (resize / rotation / split engage). Defaults to [`SpringConfig::snappy`].
    #[must_use]
    pub const fn layout_transition(mut self, spring: SpringConfig) -> Self {
        self.layout_spring = Some(spring);
        self
    }

    /// Disables the FLIP layout transition (panes snap instantly to the new layout).
    #[must_use]
    pub const fn no_layout_transition(mut self) -> Self {
        self.layout_spring = None;
        self
    }

    /// Sets the fixed logical width of the master pane when split side-by-side (default `320pt`).
    #[must_use]
    pub const fn master_width(mut self, width: f32) -> Self {
        self.master_width = width;
        self
    }

    /// Sets the usable viewport width threshold where the layout switches from stacked to
    /// side-by-side split-pane (default `840pt`).
    #[must_use]
    pub const fn split_at(mut self, width: f32) -> Self {
        self.split_at = width;
        self
    }

    /// Sets the spacing between the master and detail panes (default `theme.l`).
    #[must_use]
    pub const fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// Mounts the master and detail panes inside an adaptive stack that responds live to
    /// viewport size changes.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        master: impl FnOnce(&mut UiContext<'_>),
        detail: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        let master_w = self.master_width;
        let gap = self.gap;
        let split_on_medium = self.split_at <= Breakpoint::COMPACT_MAX_EXCLUSIVE;
        let layout_spring = self.layout_spring;
        let page = Fit::of(cx.viewport()).room();
        let splits = cx.viewport().usable_width() >= self.split_at;
        let (master_room, detail_room) = if splits { (master_w, page - master_w - gap) } else { (page, page) };

        cx.adaptive_stack(self.split_at, move |cx| {
            let mut master_node = cx
                .vstack(|cx| in_room(cx, master_room, master))
                .gap(self.theme.m)
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0))
                .on_expanded(move |s| s.width(Dimension::Px(master_w)).flex_shrink(0.0));
            if split_on_medium {
                master_node =
                    master_node.on_medium(move |s| s.width(Dimension::Px(master_w)).flex_shrink(0.0));
            }
            // FLIP: the pane springs from its old rect to the new one when the split engages.
            if let Some(spring) = layout_spring {
                master_node = master_node.layout_transition(spring);
            }
            let _ = master_node;

            let mut detail_node = cx
                .vstack(|cx| in_room(cx, detail_room, detail))
                .gap(self.theme.m)
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0))
                .on_expanded(|s| {
                    s.width(Dimension::Auto)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0))
                });
            if split_on_medium {
                detail_node = detail_node.on_medium(|s| {
                    s.width(Dimension::Auto)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0))
                });
            }
            if let Some(spring) = layout_spring {
                detail_node = detail_node.layout_transition(spring);
            }
            let _ = detail_node;
        })
        .gap(gap)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Centers content at a comfortable reading measure with responsive horizontal padding, so forms,
/// feeds, and long text never stretch edge-to-edge on tablets or desktop web. Below the max width
/// it is full-bleed (minus padding); above it the column is capped and centered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReadableContainer {
    theme: Theme,
    max_width: f32,
    padding: f32,
}

impl ReadableContainer {
    /// Default reading measure: `680pt` wide with `theme.m` horizontal padding.
    #[must_use]
    pub const fn new(theme: Theme) -> Self {
        Self { theme, max_width: 680.0, padding: theme.m }
    }

    /// Sets the maximum content width in logical points (common values `680` / `720`).
    #[must_use]
    pub const fn max_width(mut self, max_width: f32) -> Self {
        self.max_width = max_width;
        self
    }

    /// Sets the horizontal padding applied at every width.
    #[must_use]
    pub const fn padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }

    /// Mounts `body` as a centered, max-width-capped column.
    pub fn mount<'a>(self, cx: &'a mut UiContext<'_>, body: impl FnOnce(&mut UiContext<'_>)) -> NodeBuilder<'a> {
        let max_w = self.max_width;
        let pad = self.padding;
        let gap = self.theme.m;
        let room = Fit::of(cx.viewport()).room().min(max_w) - 2.0 * pad;
        cx.vstack(move |cx| {
            cx.vstack(|cx| in_room(cx, room, body))
                .gap(gap)
                .width(Dimension::Percent(100.0))
                .max_width(Dimension::Px(max_w))
                .min_width(Dimension::Px(0.0))
                .align_self(Align::Center)
                .padding(Insets::symmetric(0.0, pad));
        })
        .width(Dimension::Percent(100.0))
        .align_items(Align::Center)
    }
}

/// Adaptive navigation chrome that switches by [`WidthClass`]: a bottom tab bar on `Compact`, a
/// vertical navigation rail on `Medium`, and a persistent side drawer/rail on `Expanded` and
/// wider — with automatic safe-area handling. A thin, size-class-driven wrapper over
/// [`crate::adaptive::adaptive_nav`].
#[derive(Clone, Copy, Debug)]
pub struct AdaptiveScaffold {
    theme: Theme,
}

impl AdaptiveScaffold {
    /// Creates an adaptive scaffold using `theme`.
    #[must_use]
    pub const fn new(theme: Theme) -> Self {
        Self { theme }
    }

    /// The navigation chrome placement this scaffold uses for a given viewport width.
    #[must_use]
    pub fn chrome_for(width: f32) -> NavChrome {
        match WidthClass::from_width(width) {
            WidthClass::Compact => NavChrome::BottomBar,
            WidthClass::Medium => NavChrome::Rail,
            WidthClass::Expanded | WidthClass::Large | WidthClass::ExtraLarge => NavChrome::Drawer,
        }
    }

    /// Mounts `content` with adaptive navigation built from `(symbol, label)` `items`, driven by
    /// `is_active` / `on_select`. The chrome placement follows [`WidthClass`] via the underlying
    /// [`crate::adaptive::adaptive_nav`] (bottom dock on `Compact`, rail/drawer when wider).
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        brand: impl Into<String>,
        items: &[(&str, &str)],
        is_active: impl Fn(usize) -> bool + Clone + 'static,
        on_select: impl Fn(usize) + Clone + 'static,
        content: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        crate::adaptive::adaptive_nav(cx, brand, items, self.theme, is_active, on_select, content)
    }
}

/// Where [`AdaptiveScaffold`] places its navigation chrome for the current [`WidthClass`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavChrome {
    /// Bottom tab bar (Compact phones).
    BottomBar,
    /// Vertical navigation rail (Medium foldables / Split View).
    Rail,
    /// Persistent side drawer / rail (Expanded tablets and wider).
    Drawer,
}

#[cfg(test)]
mod adaptive_layout_tests {
    use super::*;

    #[test]
    fn adaptive_scaffold_chrome_follows_width_class() {
        assert_eq!(AdaptiveScaffold::chrome_for(375.0), NavChrome::BottomBar);
        assert_eq!(AdaptiveScaffold::chrome_for(700.0), NavChrome::Rail);
        assert_eq!(AdaptiveScaffold::chrome_for(1024.0), NavChrome::Drawer);
        assert_eq!(AdaptiveScaffold::chrome_for(1600.0), NavChrome::Drawer);
    }

    #[test]
    fn list_detail_pane_defaults_carry_a_layout_transition() {
        let ld = ListDetailPane::new(Theme::light());
        assert!(ld.layout_spring.is_some());
        assert!(ld.no_layout_transition().layout_spring.is_none());
    }

    #[test]
    fn window_size_class_is_reachable_for_scaffold() {
        // Smoke: the scaffold's classification matches the core engine.
        let wsc = scion_core::WindowSizeClass::from_size(1024.0, 768.0);
        assert_eq!(wsc.width, WidthClass::Expanded);
    }
}
