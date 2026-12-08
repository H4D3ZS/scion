//! Mapping from `scion-core` [`UiNode`] / [`LayoutStyle`] / [`Viewport`] to `taffy::Style`.

use scion_core::{
    Align, ContainerKind, Dimension, Justify, KeyboardBehavior, ScrollAxis, UiNode, Viewport,
    WidgetKind,
};
use taffy::prelude::{
    AlignItems, AlignSelf, Display, FlexDirection, FlexWrap, JustifyContent, LengthPercentageAuto,
    Rect, RepetitionCount, Size, Style, auto, fr, length, line, min_content, minmax, percent,
    repeat,
};
use taffy::{Overflow, Point};

/// Translates a `scion-core` [`UiNode`] and live [`Viewport`] into a `taffy::Style`.
///
/// - `Screen` nodes inject `viewport.safe_insets` into `Style.padding` unless `.ignore_safe_area()`
///   is set, and apply `viewport.safe_insets.bottom.max(viewport.keyboard_height)` when
///   [`KeyboardBehavior::PadBottom`] is enabled.
/// - `AutoGrid` compiles directly to CSS Grid
///   `repeat(RepetitionCount::AutoFit, vec![minmax(length(min_item_width), fr(1.0))])`.
/// - `ZStack` uses single-cell CSS Grid stacking so overlapping children preserve intrinsic sizing.
pub(crate) fn to_taffy_style(
    node: &UiNode,
    viewport: &Viewport,
    parent_kind: Option<WidgetKind>,
    parent_container: Option<ContainerKind>,
) -> Style {
    let layout = &node.layout;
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
        padding: compute_padding(node, viewport),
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
        ContainerKind::ZStack => {
            style.display = Display::Grid;
            style.grid_template_columns = vec![minmax(min_content(), fr(1.0))];
            style.grid_template_rows = vec![minmax(min_content(), fr(1.0))];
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

fn compute_padding(node: &UiNode, viewport: &Viewport) -> Rect<taffy::LengthPercentage> {
    let base = node.layout.padding;
    if node.kind != WidgetKind::Screen {
        return Rect {
            left: length(base.left),
            right: length(base.right),
            top: length(base.top),
            bottom: length(base.bottom),
        };
    }

    let safe_top = if node.layout.ignore_safe_area {
        0.0
    } else {
        viewport.safe_insets.top
    };
    let safe_left = if node.layout.ignore_safe_area {
        0.0
    } else {
        viewport.safe_insets.left
    };
    let safe_right = if node.layout.ignore_safe_area {
        0.0
    } else {
        viewport.safe_insets.right
    };
    let safe_bottom = match (node.layout.ignore_safe_area, node.layout.avoid_keyboard) {
        (true, KeyboardBehavior::None) => 0.0,
        (true, KeyboardBehavior::PadBottom) => viewport.keyboard_height,
        (false, KeyboardBehavior::None) => viewport.safe_insets.bottom,
        (false, KeyboardBehavior::PadBottom) => {
            viewport.safe_insets.bottom.max(viewport.keyboard_height)
        }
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
