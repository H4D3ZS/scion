//! Mapping from `scion-core` [`UiNode`] / [`LayoutStyle`] / [`Viewport`] to `taffy::Style`.

use scion_core::component::Extent;
use scion_core::{
    Align, ContainerKind, Dimension, Justify, KeyboardBehavior, LayoutStyle, NodeId, Runtime, ScrollAxis,
    UiNode, Viewport, WidgetKind,
};
use taffy::prelude::{
    AlignItems, AlignSelf, Display, FlexDirection, FlexWrap, JustifyContent, LengthPercentageAuto,
    Rect, RepetitionCount, Size, Style, auto, fr, length, line, minmax, percent, repeat,
};
use taffy::{Direction, Overflow, Point, Position};

use crate::engine::FastMap;
use crate::give_way::Given;

/// Translates a `scion-core` [`UiNode`] and live [`Viewport`] into a `taffy::Style`.
///
/// - Applies [`UiNode::resolved_layout`] (evaluating `ResponsiveRule`s, `FluidValue` padding/gap,
///   and `width_pct`/`height_pct`) before constructing `taffy::Style`.
/// - `Screen` nodes inject all four `viewport.safe_insets` edges (`top`, `bottom`, `left`, `right`)
///   into `Style.padding` unless `.ignore_safe_area()` is set, and apply
///   `viewport.safe_insets.bottom.max(viewport.keyboard_height)` when
///   [`KeyboardBehavior::PadBottom`] is enabled.
/// - `AdaptiveStack { breakpoint_width }` automatically flips between `FlexDirection::Column`
///   (`viewport.usable_width() < breakpoint_width`) and `FlexDirection::Row` (`>= breakpoint_width`).
/// - `AutoGrid` compiles directly to CSS Grid
///   `repeat(RepetitionCount::AutoFit, vec![minmax(length(min_item_width), fr(1.0))])`.
/// - `Text`, `TextInput`, and flex-growing children inside horizontal rows default to
///   `min_width = 0.0` and `flex_shrink = 1.0` so narrow viewports (`320pt`–`360pt`) wrap/shrink
///   cleanly without pushing sibling controls off-screen.
/// - A `Slider` in a row takes the space its siblings leave. A `Switch` or `Spinner` is never
///   stretched: it has one size.
/// - `justify_content` places the children of a `ZStack` across it, `align_items` from top to bottom.
/// - [`scion_core::LayoutDirection::Rtl`] mirrors rows, grids, and start/end alignment. Safe-area
///   insets stay physical.
fn to_taffy_style(
    node: &UiNode,
    edges: &Edges,
    parent_kind: Option<WidgetKind>,
    parent_layout: Option<&LayoutStyle>,
    parent_tag: Option<&str>,
    keeps_words: bool,
) -> Style {
    let Edges { viewport, bar } = edges;
    let layout = node.resolved_layout(viewport);
    let parent_container = parent_layout.map(|parent| parent.container);
    let parent_grid_columns = crate::traits::GridColumns::parse(parent_tag).is_some();
    let mut style = Style {
        size: Size {
            width: map_dimension(layout.width),
            height: map_dimension(layout.height),
        },
        min_size: Size {
            width: map_length_percentage_auto(layout.min_width),
            height: map_length_percentage_auto(layout.min_height),
        },
        max_size: Size {
            width: map_length_percentage_auto(layout.max_width),
            height: map_length_percentage_auto(layout.max_height),
        },
        aspect_ratio: layout.aspect_ratio,
        flex_grow: layout.flex_grow,
        flex_shrink: layout.flex_shrink,
        flex_wrap: if layout.flex_wrap {
            FlexWrap::Wrap
        } else {
            FlexWrap::NoWrap
        },
        align_items: map_align(layout.align_items),
        align_self: layout.align_self.map(map_align_self),
        justify_content: map_justify(layout.justify_content),
        gap: Size {
            width: length(layout.gap),
            height: length(layout.gap),
        },
        padding: compute_padding(node.kind, &layout, viewport, *bar, node.tag.as_deref()),
        margin: Rect {
            left: length(layout.margin.left),
            right: length(layout.margin.right),
            top: length(layout.margin.top),
            bottom: length(layout.margin.bottom),
        },
        // Not inherited by `taffy`, so every node carries it.
        direction: if viewport.direction.is_rtl() {
            Direction::Rtl
        } else {
            Direction::Ltr
        },
        ..Style::default()
    };

    match layout.container {
        ContainerKind::Box | ContainerKind::VStack => {
            style.display = Display::Flex;
            style.flex_direction = FlexDirection::Column;
        }
        ContainerKind::HStack => {
            style.display = Display::Flex;
            style.flex_direction = FlexDirection::Row;
        }
        ContainerKind::AdaptiveStack { breakpoint_width } => {
            style.display = Display::Flex;
            if viewport.usable_width() < breakpoint_width {
                style.flex_direction = FlexDirection::Column;
            } else {
                style.flex_direction = FlexDirection::Row;
            }
        }
        ContainerKind::ZStack => {
            style.display = Display::Grid;
            // A single `minmax(0, 1fr)` cell fills a definite container (so percent-sized
            // children resolve against the ZStack, not its tallest child — the basis for live
            // responsive screens) and still sizes to content when the container is auto.
            style.grid_template_columns = vec![minmax(length(0.0), fr(1.0))];
            style.grid_template_rows = vec![minmax(length(0.0), fr(1.0))];
        }
        ContainerKind::AutoGrid { min_item_width } => {
            style.display = Display::Grid;
            let track_min = min_item_width.max(1.0);
            style.grid_template_columns = vec![repeat(
                RepetitionCount::AutoFit,
                vec![minmax(length(track_min), fr(1.0))],
            )];
        }
    }

    // Safe-area spacers: sized to the live inset at every layout pass (rotation, first mount).
    // They never shrink: a spacer squeezed by a tall sibling would put the status bar back over
    // the first line of the screen, which is the one thing it exists to prevent.
    match node.tag.as_deref() {
        // The conditional strip is zero-height on a screen that already padded the page down:
        // `edges` has taken the top inset out of the viewport this node is styled against.
        Some(SAFE_TOP_TAG | SAFE_TOP_IF_IMMERSIVE_TAG) => {
            style.size.height = length(viewport.safe_insets.top);
            style.min_size.height = length(viewport.safe_insets.top);
            style.flex_shrink = 0.0;
        }
        Some(SAFE_BOTTOM_TAG) => {
            style.size.height = length(viewport.safe_insets.bottom);
            style.min_size.height = length(viewport.safe_insets.bottom);
            style.flex_shrink = 0.0;
        }
        Some(OVER_KEYBOARD_TAG) => {
            style.margin.bottom = length(layout.margin.bottom.max(viewport.keyboard_height + 12.0));
        }
        _ => {}
    }

    // Equal-column responsive grid (`scion:grid-cols=c/m/e` tag): exactly N `minmax(0, 1fr)`
    // tracks for the live size class, so each cell is `(available - gaps) / N` with a zero
    // minimum and content can never push a column past the container edge.
    if let Some(columns) = crate::traits::GridColumns::parse(node.tag.as_deref()) {
        let count = columns.for_viewport(viewport);
        style.display = Display::Grid;
        style.grid_template_columns = vec![repeat(
            RepetitionCount::Count(count),
            vec![minmax(length(0.0), fr(1.0))],
        )];
    }

    // Hidden nodes leave the flow entirely (`display: none`): a filtered-out grid tile must not
    // keep its cell, and a hidden screen must not contribute to scroll content size. Visibility
    // changes are flushed as ops, which already triggers a relayout pass before the next mount.
    if node.resolved_visibility(viewport).hidden {
        style.display = Display::None;
    }

    if matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList) {
        style.overflow = match layout.scroll_axis {
            ScrollAxis::Vertical => Point {
                x: Overflow::Visible,
                y: Overflow::Scroll,
            },
            ScrollAxis::Horizontal => Point {
                x: Overflow::Scroll,
                y: Overflow::Visible,
            },
            ScrollAxis::Both => Point {
                x: Overflow::Scroll,
                y: Overflow::Scroll,
            },
        };
        if layout.scroll_axis == ScrollAxis::Horizontal
            && matches!(layout.container, ContainerKind::VStack | ContainerKind::Box)
        {
            style.flex_direction = FlexDirection::Row;
        }
    }

    // Children of a ZStack overlap in cell (1, 1) while preserving intrinsic sizing.
    if matches!(parent_container, Some(ContainerKind::ZStack)) {
        style.grid_column = line(1);
        style.grid_row = line(1);
    }

    // Overflow-safe horizontal flex rule: default `min_width = 0.0` (and `flex_shrink = 1.0`)
    // on Text, TextInput, and flex-growing children inside horizontal rows so narrow viewports
    // (`320pt`–`360pt`) wrap/shrink cleanly instead of pushing sibling controls off-screen.
    //
    // A row that wraps has another way out: what does not fit goes to the next line. There a text or a growing child keeps
    // its longest word (`keeps_words`), and no word is wider than the row itself. A row that gave way does the same.
    let parent_is_row = is_row(parent_container, viewport);
    let row_wraps = parent_is_row && (keeps_words || parent_layout.is_some_and(|parent| parent.flex_wrap));
    let presses = |min_width: Dimension| {
        min_width == Dimension::Auto || (row_wraps && layout.flex_grow > 0.0 && min_width == Dimension::Px(0.0))
    };
    if parent_is_row
        && (matches!(
            node.kind,
            WidgetKind::Text | WidgetKind::TextInput | WidgetKind::RichTextInput
        ) || layout.flex_grow > 0.0)
        && presses(layout.min_width)
    {
        if row_wraps {
            style.min_size.width = LengthPercentageAuto::auto();
            if layout.max_width == Dimension::Auto {
                style.max_size.width = percent(1.0);
            }
        } else {
            style.min_size.width = length(0.0);
        }
    }

    // Equal-column flex distribution: when a row child explicitly sets `min_width = 0` and
    // `flex_grow > 0` with `width = Auto` (used by `ResponsiveGrid`, `SegmentedControl`, and
    // `MasterDetail`), use `flex_basis = 0` so columns divide available width strictly by
    // `flex_grow` ratio regardless of intrinsic text/content width and never overflow.
    if parent_is_row
        && layout.flex_grow > 0.0
        && layout.min_width == Dimension::Px(0.0)
        && layout.width == Dimension::Auto
    {
        style.flex_basis = length(0.0);
    }

    // Grid items default to `min_width = 0` so long titles or wide artwork inside a card
    // never expand a CSS Grid `1fr` track past the container's right edge.
    let parent_is_grid = matches!(parent_container, Some(ContainerKind::AutoGrid { .. }))
        || parent_grid_columns;
    if parent_is_grid && layout.min_width == Dimension::Auto
    {
        style.min_size.width = length(0.0);
    }

    match node.kind.component().extent {
        Extent::Wide(..) if parent_is_row && layout.flex_grow == 0.0 && layout.width == Dimension::Auto => {
            style.flex_grow = 1.0;
        }
        Extent::Fixed(..) => {
            let align = layout.align_self.or(parent_layout.map(|parent| parent.align_items));
            if let Some(align) = align {
                let fixed = |stretched| if align == Align::Stretch { stretched } else { map_align_self(align) };
                style.align_self = Some(fixed(if parent_is_row { AlignSelf::CENTER } else { AlignSelf::START }));
                // Only a grid reads this one.
                style.justify_self = Some(fixed(AlignSelf::START));
            }
        }
        _ => {}
    }

    // The only column of a ZStack fills it, so its `justify-content` has nothing to move. What it asks for is where the
    // children are across the stack. One without a width of its own is then as wide as its content, as with `align-items`.
    if let Some(parent) = parent_layout.filter(|parent| parent.container == ContainerKind::ZStack) {
        match parent.justify_content {
            Justify::Center => style.justify_self = Some(AlignSelf::CENTER),
            Justify::End => style.justify_self = Some(AlignSelf::END),
            _ => {}
        }
    }

    // Children of a ScrollView or LazyList should keep their natural size along the scroll axis
    // instead of collapsing via CSS default `flex-shrink: 1`.
    if matches!(
        parent_kind,
        Some(WidgetKind::ScrollView | WidgetKind::LazyList)
    ) {
        style.flex_shrink = 0.0;
    }

    style
}

/// The style of `node` as it stands in the tree, and in `rows` that gave way.
pub(crate) fn taffy_style(runtime: &Runtime, node: &UiNode, viewport: &Viewport, rows: &FastMap<NodeId, Given>) -> Style {
    // An overlay has nothing from the row or the column it was called in: it fills the view it is shown in. In the tree of `taffy`
    // it stays a child of its caller, and takes no room there.
    let shown_in = if node.is_overlay { runtime.shown_in(node.id) } else { None };
    let parent = node.parent.filter(|_| shown_in.is_none()).and_then(|id| runtime.get_node(id));
    let parent_layout = parent.map(|parent| parent.resolved_layout(viewport));
    let given = parent.and_then(|parent| rows.get(&parent.id));
    let mut style = to_taffy_style(
        node,
        &edges(runtime, node, viewport),
        parent.map(|parent| parent.kind),
        parent_layout.as_ref(),
        parent.and_then(|parent| parent.tag.as_deref()),
        given.is_some(),
    );
    // `taffy` gives an absolute node the room of the nearest one above it that is not static, and else that of the root. So the
    // content of a sheet of the system has to say that it is meant.
    if scion_core::native::is_presented(node.tag.as_deref()) {
        style.position = Position::Relative;
    }
    if shown_in.is_some() {
        style.position = Position::Absolute;
        style.inset = taffy::prelude::zero();
        style.size = Size { width: percent(1.0), height: percent(1.0) };
    }
    if rows.get(&node.id).is_some_and(|row| row.lines) {
        style.flex_wrap = FlexWrap::Wrap;
    }
    if given.is_none_or(|row| !row.lines) && button_yields_width(runtime, node, viewport) {
        style.size.width = taffy::prelude::auto();
        // Shrinking is by share of the text's full width: a long draft would crush the label.
        style.flex_shrink = 0.0;
        style.max_size.width = percent(1.0);
    }
    style
}

/// Whether a text keeps its longest word, and because of what.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeepsWords {
    /// Its narrowest width is nothing.
    No,
    /// It stands in a row that gave way.
    InGivenRow,
    /// It stands in a row that the app lets wrap.
    InWrappingRow,
}

/// What `node` has its room from: its parent, or for an overlay the view it is shown in.
pub(crate) fn above<'a>(runtime: &'a Runtime, node: &UiNode) -> Option<&'a UiNode> {
    let above = if node.is_overlay { runtime.shown_in(node.id) } else { None };
    runtime.get_node(above.or(node.parent)?)
}

/// Whether `node` stands in a row that wraps or gave way, however deep. Its narrowest width is then that of its longest word.
pub(crate) fn keeps_words(runtime: &Runtime, node: &UiNode, viewport: &Viewport, rows: &FastMap<NodeId, Given>) -> KeepsWords {
    let above = std::iter::successors(above(runtime, node), |node| above(runtime, node));
    let mut keeps = KeepsWords::No;
    for node in above.take_while(|node| node.kind != WidgetKind::Screen) {
        let layout = node.resolved_layout(viewport);
        if layout.flex_wrap && is_row(Some(layout.container), viewport) {
            return KeepsWords::InWrappingRow;
        }
        if rows.contains_key(&node.id) {
            keeps = KeepsWords::InGivenRow;
        }
    }
    keeps
}

pub(crate) fn is_row(container: Option<ContainerKind>, viewport: &Viewport) -> bool {
    match container {
        Some(ContainerKind::HStack) => true,
        Some(ContainerKind::AdaptiveStack { breakpoint_width }) => {
            viewport.usable_width() >= breakpoint_width
        }
        _ => false,
    }
}

/// Whether a full-width button gives the row to a growing sibling and takes its label's width.
///
/// `scion_ui`'s `button` is 100% wide. Beside a `flex_grow` input that leaves the input no width.
/// The rule applies only when all of these hold: the node is a `Button` with `width` 100% and no
/// `flex_grow` of its own, its parent is a row that does not wrap, and a visible sibling has
/// `flex_grow > 0` and is a text, a text input or a container of one. A spacer or a container of
/// buttons does not count, and a button in a column is untouched. Such a button does not shrink.
fn button_yields_width(runtime: &Runtime, node: &UiNode, viewport: &Viewport) -> bool {
    if node.kind != WidgetKind::Button {
        return false;
    }
    let layout = node.resolved_layout(viewport);
    if layout.width != Dimension::Percent(100.0) || layout.flex_grow > 0.0 {
        return false;
    }
    let Some(parent) = node.parent.and_then(|id| runtime.get_node(id)) else {
        return false;
    };
    let row = parent.resolved_layout(viewport);
    is_row(Some(row.container), viewport)
        && !row.flex_wrap
        && parent
            .children
            .iter()
            .filter_map(|&id| runtime.get_node(id))
            .any(|sibling| {
                sibling.resolved_layout(viewport).flex_grow > 0.0
                    && !sibling.resolved_visibility(viewport).hidden
                    && holds_text(runtime, sibling)
            })
}

/// Whether `node` is, or contains, a text or a text input.
fn holds_text(runtime: &Runtime, node: &UiNode) -> bool {
    matches!(
        node.kind,
        WidgetKind::Text | WidgetKind::TextInput | WidgetKind::RichTextInput
    ) || node
        .children
        .iter()
        .filter_map(|&id| runtime.get_node(id))
        .any(|child| holds_text(runtime, child))
}

/// Effective padding for a non-`Screen` node: the authored padding, except that a `Button` with no
/// padding at all gets default content insets (16pt horizontal / 8pt vertical, scaled with Dynamic
/// Type) so a label never touches a pill's rounded edge. Shared by the taffy style mapping and by
/// the leaf text-measurement path, which must lay this padding out *around* the measured text.
pub(crate) fn leaf_padding(
    kind: WidgetKind,
    layout: &LayoutStyle,
    viewport: &Viewport,
) -> scion_core::Insets {
    let base = layout.padding;
    if kind == WidgetKind::Button
        && base.left == 0.0
        && base.right == 0.0
        && base.top == 0.0
        && base.bottom == 0.0
    {
        let scale = viewport.font_scale.max(0.0);
        return scion_core::Insets {
            top: 8.0 * scale,
            bottom: 8.0 * scale,
            left: 16.0 * scale,
            right: 16.0 * scale,
        };
    }
    base
}

/// `Screen` tag: inject only the left / right safe-area edges (the page owns top and bottom).
pub const SAFE_SIDES_TAG: &str = "scion:safe-sides";
/// `Screen` tag: inject top / left / right; a bottom bar (tab dock) owns the bottom inset.
pub const SAFE_NO_BOTTOM_TAG: &str = "scion:safe-no-bottom";
/// Spacer tag sized to the live top safe-area inset (status bar / notch / Dynamic Island).
pub const SAFE_TOP_TAG: &str = "scion:safe-top";
/// Spacer tag sized to the live bottom safe-area inset (home indicator).
pub const SAFE_BOTTOM_TAG: &str = "scion:safe-bottom";
/// Tag on what floats at the foot of the window, such as a message: its bottom margin is at least the height of the keyboard and
/// 12 points, so that it is never behind it.
pub const OVER_KEYBOARD_TAG: &str = "scion:over-keyboard";
/// Spacer tag sized to the top inset **only on a screen that does not already keep it clear**.
///
/// A component that pins something to the top edge — the compact bar of a parallax header, a
/// floating toolbar — cannot know which kind of screen it was put on: an immersive one
/// ([`SAFE_SIDES_TAG`]) leaves the status-bar strip to the page, so the bar needs its own, while
/// an ordinary screen has already padded the whole page down and a second strip would push the
/// title into the middle of nowhere. This spacer is the first case and nothing in the second.
pub const SAFE_TOP_IF_IMMERSIVE_TAG: &str = "scion:safe-top-immersive";
/// Tag on a container that ends above a bar, such as a tab dock. The bar owns the bottom edge and
/// moves up with the keyboard, so the screens in the container add neither the bottom inset nor
/// room for the keyboard a second time.
pub const ABOVE_BAR_TAG: &str = "scion:above-bar";
/// Start of the tag on a container whose screens run to the bottom edge **behind** a bar, such as one
/// of glass; the height of the bar in points follows, without the bottom inset. The bar is a visible
/// later sibling that many points tall plus the inset; while there is none, the tag does nothing.
///
/// Each screen in the container leaves the bar's height free once, and the inset is part of it:
///
/// - Where the screen ends in a vertical scroller, the end of what it scrolls is that much further
///   down. Rows pass behind the bar, and the last one can be scrolled clear of it.
/// - Any other screen is padded, so nothing in it is covered.
///
/// With [`KeyboardBehavior::PadBottom`] it is the bar or the keyboard, whichever is taller.
pub const UNDER_BAR_TAG: &str = "scion:under-bar=";
/// A bar that lies over the start of the page beside it, as its last child, so that it is painted last. The page does not
/// end in it: what scrolls beside it is what leaves room for the bottom inset.
pub const OVER_PAGE_TAG: &str = "scion:over-page";

/// What `node` keeps clear of.
pub(crate) struct Edges {
    /// The viewport, without the insets that something else already keeps clear of.
    viewport: Viewport,
    /// Room this node leaves at its bottom for a bar it runs behind, in place of the inset.
    bar: Option<f32>,
}

/// The edges `node` keeps clear of: not the bottom ones above a bar, and not the top one under a
/// screen that has already kept the status-bar strip clear.
pub(crate) fn edges(runtime: &Runtime, node: &UiNode, viewport: &Viewport) -> Edges {
    let whole = Edges { viewport: *viewport, bar: None };
    if node.tag.as_deref() == Some(SAFE_TOP_IF_IMMERSIVE_TAG) && top_is_already_clear(runtime, node, viewport) {
        let safe_insets = scion_core::Insets { top: 0.0, ..viewport.safe_insets };
        return Edges { viewport: Viewport { safe_insets, ..*viewport }, bar: None };
    }
    let scrolls = scrolls_down(node, viewport);
    let keeps_clear = scrolls || node.kind == WidgetKind::Screen || node.tag.as_deref() == Some(SAFE_BOTTOM_TAG);
    let no_bottom = |keyboard_height| {
        let safe_insets = scion_core::Insets { bottom: 0.0, ..viewport.safe_insets };
        Viewport { safe_insets, keyboard_height, ..*viewport }
    };
    // The outermost screen on the way up: the one that leaves room for a bar it runs behind.
    let mut screen = (node.kind == WidgetKind::Screen).then_some(node);
    let mut up = above(runtime, node).filter(|_| keeps_clear);
    while let Some(ancestor) = up {
        let tag = ancestor.tag.as_deref();
        if tag == Some(ABOVE_BAR_TAG) && bar_below(runtime, ancestor, viewport) {
            return Edges { viewport: no_bottom(0.0), bar: None };
        }
        if let Some(height) = under_bar(tag)
            && let Some(screen) = screen
            && bar_below(runtime, ancestor, viewport)
        {
            let bar = height + viewport.safe_insets.bottom;
            let avoids_keyboard = screen.resolved_layout(viewport).avoid_keyboard == KeyboardBehavior::PadBottom;
            let room = if avoids_keyboard { bar.max(viewport.keyboard_height) } else { bar };
            let leaves_room = bottom_scroller(runtime, screen, viewport).unwrap_or(screen.id) == node.id;
            // A screen in the screen has only the keyboard left to avoid, as far as it is above the bar.
            let keyboard = if avoids_keyboard { 0.0 } else { (viewport.keyboard_height - bar).max(0.0) };
            let bar = if leaves_room { Some(room) } else { (node.id == screen.id).then_some(0.0) };
            return Edges { viewport: no_bottom(keyboard), bar };
        }
        if ancestor.kind == WidgetKind::Screen {
            screen = Some(ancestor);
        }
        up = above(runtime, ancestor);
    }
    whole
}

/// The height in an [`UNDER_BAR_TAG`]; `None` for any other tag, and for one that names no height.
fn under_bar(tag: Option<&str>) -> Option<f32> {
    let height: f32 = tag?.strip_prefix(UNDER_BAR_TAG)?.parse().ok()?;
    (height.is_finite() && height >= 0.0).then_some(height)
}

/// Whether the content of `node` moves up and down in it.
fn scrolls_down(node: &UiNode, viewport: &Viewport) -> bool {
    matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList)
        && node.resolved_layout(viewport).scroll_axis != ScrollAxis::Horizontal
}

/// The vertical scroller that `screen` ends in: the last visible child of the last visible child, and
/// so on down. Content that stands side by side has no last one, because each of it reaches the
/// bottom, and a [`SAFE_BOTTOM_TAG`] spacer is not content.
fn bottom_scroller(runtime: &Runtime, screen: &UiNode, viewport: &Viewport) -> Option<NodeId> {
    let mut at = screen;
    while !scrolls_down(at, viewport) {
        if matches!(at.kind, WidgetKind::ScrollView | WidgetKind::LazyList) {
            return None;
        }
        let mut shown = at.children.iter().rev().filter_map(|&id| runtime.get_node(id)).filter(|child| {
            !child.is_overlay
                && !matches!(child.tag.as_deref(), Some(SAFE_BOTTOM_TAG | OVER_PAGE_TAG))
                // It lies over the start of the page, and is the last child to be painted over it.
                && !child.tag.as_deref().is_some_and(|tag| tag.starts_with(scion_core::native::NAV_BAR))
                && !child.resolved_visibility(viewport).hidden
        });
        let last = shown.next()?;
        let container = at.resolved_layout(viewport).container;
        let side_by_side = is_row(Some(container), viewport)
            || matches!(container, ContainerKind::AutoGrid { .. })
            || crate::traits::GridColumns::parse(at.tag.as_deref()).is_some();
        if side_by_side && shown.next().is_some() {
            return None;
        }
        at = last;
    }
    Some(at.id)
}

/// Whether some screen above `node` has already padded the page clear of the status bar, which is
/// what makes a [`SAFE_TOP_IF_IMMERSIVE_TAG`] strip unnecessary.
fn top_is_already_clear(runtime: &Runtime, node: &UiNode, viewport: &Viewport) -> bool {
    let mut up = above(runtime, node);
    while let Some(ancestor) = up {
        if ancestor.kind == WidgetKind::Screen {
            let layout = ancestor.resolved_layout(viewport);
            return !layout.ignore_safe_area && ancestor.tag.as_deref() != Some(SAFE_SIDES_TAG);
        }
        up = above(runtime, ancestor);
    }
    false
}

/// Whether a bar really sits below `container`, which is what [`ABOVE_BAR_TAG`] promises, or over the
/// end of it, as [`UNDER_BAR_TAG`] does.
///
/// A tab dock hides itself while an auth gate is closed or a modal route is up, and the container
/// above it keeps its tag through that. A hidden dock owns no bottom edge, so without this the
/// screens in it would drop the bottom inset and run under the home indicator.
fn bar_below(runtime: &Runtime, container: &UiNode, viewport: &Viewport) -> bool {
    let Some(parent) = container.parent.and_then(|id| runtime.get_node(id)) else {
        return false;
    };
    let Some(at) = parent.children.iter().position(|child| *child == container.id) else {
        return false;
    };
    parent.children[at + 1..].iter().any(|id| {
        runtime.get_node(*id).is_some_and(|sibling| !sibling.is_overlay && !sibling.resolved_visibility(viewport).hidden)
    })
}

fn compute_padding(
    kind: WidgetKind,
    layout: &LayoutStyle,
    viewport: &Viewport,
    bar: Option<f32>,
    tag: Option<&str>,
) -> Rect<taffy::LengthPercentage> {
    let base = leaf_padding(kind, layout, viewport);
    if kind != WidgetKind::Screen {
        return Rect {
            left: length(base.left),
            right: length(base.right),
            top: length(base.top),
            bottom: length(base.bottom + bar.unwrap_or(0.0)),
        };
    }

    let owns_top = tag != Some(SAFE_SIDES_TAG);
    let owns_bottom = !matches!(tag, Some(SAFE_SIDES_TAG | SAFE_NO_BOTTOM_TAG));
    let safe_top = if layout.ignore_safe_area || !owns_top {
        0.0
    } else {
        viewport.safe_insets.top
    };
    let safe_left = if layout.ignore_safe_area {
        0.0
    } else {
        viewport.safe_insets.left
    };
    let safe_right = if layout.ignore_safe_area {
        0.0
    } else {
        viewport.safe_insets.right
    };
    let safe_bottom = match (layout.ignore_safe_area, layout.avoid_keyboard) {
        // The bar covers the page whoever owns the edge.
        _ if bar.is_some() => bar.unwrap_or(0.0),
        (true, KeyboardBehavior::None) => 0.0,
        (true, KeyboardBehavior::PadBottom) => viewport.keyboard_height,
        (false, KeyboardBehavior::None) if owns_bottom => viewport.safe_insets.bottom,
        (false, KeyboardBehavior::None) => 0.0,
        (false, KeyboardBehavior::PadBottom) if owns_bottom => {
            viewport.safe_insets.bottom.max(viewport.keyboard_height)
        }
        // The bottom bar owns the inset; only the keyboard still lifts the content.
        (false, KeyboardBehavior::PadBottom) => viewport.keyboard_height,
    };

    Rect {
        left: length(base.left + safe_left),
        right: length(base.right + safe_right),
        top: length(base.top + safe_top),
        bottom: length(base.bottom + safe_bottom),
    }
}

fn map_dimension(dim: Dimension) -> taffy::Dimension {
    match dim {
        Dimension::Auto => auto(),
        Dimension::Px(v) => length(v),
        Dimension::Percent(p) => percent(p / 100.0),
    }
}

fn map_length_percentage_auto(dim: Dimension) -> LengthPercentageAuto {
    match dim {
        Dimension::Auto => auto(),
        Dimension::Px(v) => length(v),
        Dimension::Percent(p) => percent(p / 100.0),
    }
}

fn map_align(align: Align) -> AlignItems {
    match align {
        Align::Stretch => AlignItems::STRETCH,
        Align::Start => AlignItems::START,
        Align::Center => AlignItems::CENTER,
        Align::End => AlignItems::END,
    }
}

fn map_align_self(align: Align) -> AlignSelf {
    match align {
        Align::Stretch => AlignSelf::STRETCH,
        Align::Start => AlignSelf::START,
        Align::Center => AlignSelf::CENTER,
        Align::End => AlignSelf::END,
    }
}

fn map_justify(justify: Justify) -> JustifyContent {
    match justify {
        Justify::Start => JustifyContent::START,
        Justify::Center => JustifyContent::CENTER,
        Justify::End => JustifyContent::END,
        Justify::SpaceBetween => JustifyContent::SPACE_BETWEEN,
        Justify::SpaceAround => JustifyContent::SPACE_AROUND,
        Justify::SpaceEvenly => JustifyContent::SPACE_EVENLY,
    }
}
