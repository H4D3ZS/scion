//! Mapping from `scion-core` [`UiNode`] / [`LayoutStyle`] / [`Viewport`] to `taffy::Style`.

use scion_core::{
    Align, ContainerKind, Dimension, Justify, KeyboardBehavior, LayoutStyle, ScrollAxis, UiNode,
    Viewport, WidgetKind,
};
use taffy::prelude::{
    AlignItems, AlignSelf, Display, FlexDirection, FlexWrap, JustifyContent, LengthPercentageAuto,
    Rect, RepetitionCount, Size, Style, auto, fr, length, line, minmax, percent, repeat,
};
use taffy::{Direction, Overflow, Point};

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
/// - [`scion_core::LayoutDirection::Rtl`] mirrors rows, grids, and start/end alignment. Safe-area
///   insets stay physical.
pub(crate) fn to_taffy_style(
    node: &UiNode,
    viewport: &Viewport,
    parent_kind: Option<WidgetKind>,
    parent_container: Option<ContainerKind>,
    parent_tag: Option<&str>,
) -> Style {
    let layout = node.resolved_layout(viewport);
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
        padding: compute_padding(node.kind, &layout, viewport, node.tag.as_deref()),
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
    match node.tag.as_deref() {
        Some(SAFE_TOP_TAG) => style.size.height = length(viewport.safe_insets.top),
        Some(SAFE_BOTTOM_TAG) => style.size.height = length(viewport.safe_insets.bottom),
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
    let parent_is_row = match parent_container {
        Some(ContainerKind::HStack) => true,
        Some(ContainerKind::AdaptiveStack { breakpoint_width }) => {
            viewport.usable_width() >= breakpoint_width
        }
        _ => false,
    };
    if parent_is_row
        && (matches!(
            node.kind,
            WidgetKind::Text | WidgetKind::TextInput | WidgetKind::RichTextInput
        ) || layout.flex_grow > 0.0)
        && layout.min_width == Dimension::Auto
    {
        style.min_size.width = length(0.0);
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

fn compute_padding(
    kind: WidgetKind,
    layout: &LayoutStyle,
    viewport: &Viewport,
    tag: Option<&str>,
) -> Rect<taffy::LengthPercentage> {
    let base = leaf_padding(kind, layout, viewport);
    if kind != WidgetKind::Screen {
        return Rect {
            left: length(base.left),
            right: length(base.right),
            top: length(base.top),
            bottom: length(base.bottom),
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
