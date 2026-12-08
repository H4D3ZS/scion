//! Flat arena node definitions, visual styles, layout descriptors, and reactive node patches.

use std::collections::BTreeMap;

use crate::id::{HandlerId, NodeId};
use crate::mutation::{EventKind, WidgetKind};
use crate::viewport::Insets;

/// Concrete layout container strategy mapped 1:1 to `taffy::Style` in `scion-layout`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ContainerKind {
    /// Generic block/flex container.
    #[default]
    Box,
    /// Vertical flex stack (`FlexDirection::Column`).
    VStack,
    /// Horizontal flex stack (`FlexDirection::Row`).
    HStack,
    /// Overlapping stack where children align within the container bounds.
    ZStack,
    /// CSS Grid `repeat(auto-fit, minmax(min_item_width, 1fr))` responsive grid.
    AutoGrid {
        /// Minimum track width in logical points before reflowing column count.
        min_item_width: f32,
    },
}

/// Dimension value for width/height/min/max constraints.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Dimension {
    /// Intrinsic or content-driven size.
    #[default]
    Auto,
    /// Exact size in logical points.
    Px(f32),
    /// Percentage of the parent's available dimension (`0.0..=100.0`).
    Percent(f32),
}

/// Cross-axis alignment inside flex/grid containers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Align {
    /// Stretch children across the cross axis.
    #[default]
    Stretch,
    /// Align children to the start of the cross axis.
    Start,
    /// Center children along the cross axis.
    Center,
    /// Align children to the end of the cross axis.
    End,
}

/// Main-axis distribution inside flex/grid containers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Justify {
    /// Pack items toward the start of the main axis.
    #[default]
    Start,
    /// Center items along the main axis.
    Center,
    /// Pack items toward the end of the main axis.
    End,
    /// Distribute remaining space evenly between items.
    SpaceBetween,
    /// Distribute remaining space evenly around items.
    SpaceAround,
    /// Distribute remaining space equally between items and edges.
    SpaceEvenly,
}

/// Keyboard avoidance policy applied to [`WidgetKind::Screen`] containers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum KeyboardBehavior {
    /// Do not alter bottom padding when the soft keyboard appears.
    #[default]
    None,
    /// Set bottom padding to `safe_insets.bottom.max(viewport.keyboard_height)`.
    PadBottom,
}

/// Scroll direction for [`WidgetKind::ScrollView`] and [`WidgetKind::LazyList`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ScrollAxis {
    /// Vertical scrolling.
    #[default]
    Vertical,
    /// Horizontal scrolling.
    Horizontal,
    /// Bidirectional scrolling.
    Both,
}

/// Computed logical-point rectangle snapped to physical pixels by `scion-layout`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Frame {
    /// Left coordinate relative to parent in logical points.
    pub x: f32,
    /// Top coordinate relative to parent in logical points.
    pub y: f32,
    /// Width in logical points.
    pub width: f32,
    /// Height in logical points.
    pub height: f32,
}

/// Logical-point dimensions (e.g., scrollable content size).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Size {
    /// Width in logical points.
    pub width: f32,
    /// Height in logical points.
    pub height: f32,
}

/// Typography properties emitted via [`crate::MutationOp::SetTextStyle`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TextStyle {
    /// Base font size in logical points (scaled by `Viewport::font_scale` during measurement).
    pub font_size: f32,
    /// Numeric font weight (`100..=900`, default `400`).
    pub weight: u16,
    /// Packed `0xRRGGBBAA` color.
    pub color_rgba: u32,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_size: 16.0,
            weight: 400,
            color_rgba: 0x1111_11FF,
        }
    }
}

/// Surface fill and border properties emitted via [`crate::MutationOp::SetBackground`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BackgroundStyle {
    /// Packed `0xRRGGBBAA` background fill color.
    pub color_rgba: u32,
    /// Corner radius in logical points.
    pub corner_radius: f32,
    /// Border stroke width in logical points.
    pub border_width: f32,
    /// Packed `0xRRGGBBAA` border stroke color.
    pub border_rgba: u32,
}

impl Default for BackgroundStyle {
    fn default() -> Self {
        Self {
            color_rgba: 0x0000_0000,
            corner_radius: 0.0,
            border_width: 0.0,
            border_rgba: 0x0000_0000,
        }
    }
}

/// Visibility and opacity emitted via [`crate::MutationOp::SetVisibility`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VisibilityStyle {
    /// Whether the native view is hidden.
    pub hidden: bool,
    /// Alpha opacity in `0.0..=1.0`.
    pub opacity: f32,
}

impl Default for VisibilityStyle {
    fn default() -> Self {
        Self {
            hidden: false,
            opacity: 1.0,
        }
    }
}

/// Declarative layout constraints translated into `taffy::Style` by `scion-layout`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LayoutStyle {
    /// Container arrangement strategy (`Box`, `VStack`, `HStack`, `ZStack`, `AutoGrid`).
    pub container: ContainerKind,
    /// Inner padding in logical points.
    pub padding: Insets,
    /// Gap between flex or grid children in logical points.
    pub gap: f32,
    /// Explicit or automatic width.
    pub width: Dimension,
    /// Explicit or automatic height.
    pub height: Dimension,
    /// Minimum width constraint.
    pub min_width: Dimension,
    /// Minimum height constraint.
    pub min_height: Dimension,
    /// Maximum width constraint.
    pub max_width: Dimension,
    /// Maximum height constraint.
    pub max_height: Dimension,
    /// Flex grow factor.
    pub flex_grow: f32,
    /// Flex shrink factor (default `1.0`).
    pub flex_shrink: f32,
    /// Whether flex children wrap onto multiple lines (`FlexWrap::Wrap`).
    pub flex_wrap: bool,
    /// Cross-axis alignment.
    pub align_items: Align,
    /// Optional per-child cross-axis alignment override (`align-self`).
    pub align_self: Option<Align>,
    /// Main-axis justification.
    pub justify_content: Justify,
    /// When `true` on [`WidgetKind::Screen`], disables automatic `Viewport::safe_insets` padding.
    pub ignore_safe_area: bool,
    /// IME keyboard avoidance behavior on [`WidgetKind::Screen`].
    pub avoid_keyboard: KeyboardBehavior,
    /// Scroll axis for [`WidgetKind::ScrollView`] and [`WidgetKind::LazyList`].
    pub scroll_axis: ScrollAxis,
}

impl Default for LayoutStyle {
    fn default() -> Self {
        Self {
            container: ContainerKind::Box,
            padding: Insets::ZERO,
            gap: 0.0,
            width: Dimension::Auto,
            height: Dimension::Auto,
            min_width: Dimension::Auto,
            min_height: Dimension::Auto,
            max_width: Dimension::Auto,
            max_height: Dimension::Auto,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_wrap: false,
            align_items: Align::Stretch,
            align_self: None,
            justify_content: Justify::Start,
            ignore_safe_area: false,
            avoid_keyboard: KeyboardBehavior::None,
            scroll_axis: ScrollAxis::Vertical,
        }
    }
}

/// Concrete UI node stored in the flat `SlotMap<NodeId, UiNode>` arena.
///
/// Project Scion never creates nested generic widget structs; every screen, container,
/// text label, button, input, scroll view, lazy list, and metal surface is a `UiNode`.
#[derive(Clone, Debug, PartialEq)]
pub struct UiNode {
    /// Generational key for this node in the arena.
    pub id: NodeId,
    /// Native OS widget primitive to mount.
    pub kind: WidgetKind,
    /// Optional semantic tag for `scion mcp` and `scion verify` inspection.
    pub tag: Option<String>,
    /// Parent node, or `None` for the root screen.
    pub parent: Option<NodeId>,
    /// Ordered child node IDs.
    pub children: Vec<NodeId>,
    /// Text content for `Text`, `Button`, or `TextInput`.
    pub text: Option<String>,
    /// Placeholder text for `TextInput`.
    pub placeholder: Option<String>,
    /// Typography settings.
    pub text_style: TextStyle,
    /// Background color, corner radius, and border settings.
    pub background: BackgroundStyle,
    /// Visibility and opacity settings.
    pub visibility: VisibilityStyle,
    /// Layout constraints consumed by `scion-layout`.
    pub layout: LayoutStyle,
    /// Latest DPI-snapped frame computed by `scion-layout`.
    pub frame: Option<Frame>,
    /// Latest scrollable content size computed by `scion-layout`.
    pub content_size: Option<Size>,
    /// Total virtualized item count for `WidgetKind::LazyList`.
    pub lazy_item_count: Option<usize>,
    /// Registered native event handlers keyed by [`EventKind`].
    pub event_handlers: BTreeMap<EventKind, HandlerId>,
}

impl UiNode {
    /// Constructs a new `UiNode` with default styles and empty children.
    pub(crate) fn new(id: NodeId, kind: WidgetKind, parent: Option<NodeId>) -> Self {
        let mut layout = LayoutStyle::default();
        if kind == WidgetKind::Screen {
            layout.container = ContainerKind::VStack;
            layout.width = Dimension::Percent(100.0);
            layout.height = Dimension::Percent(100.0);
        }
        Self {
            id,
            kind,
            tag: None,
            parent,
            children: Vec::new(),
            text: None,
            placeholder: None,
            text_style: TextStyle::default(),
            background: BackgroundStyle::default(),
            visibility: VisibilityStyle::default(),
            layout,
            frame: None,
            content_size: None,
            lazy_item_count: None,
            event_handlers: BTreeMap::new(),
        }
    }

    /// Returns `true` if this widget kind displays text by default.
    #[inline]
    pub fn is_text_bearing(&self) -> bool {
        matches!(
            self.kind,
            WidgetKind::Text | WidgetKind::Button | WidgetKind::TextInput
        )
    }
}

/// Safe mutable patch handle passed into `.reactive(|patch| ...)` node update closures.
///
/// Mutating properties through `NodePatch` tracks whether layout-affecting fields changed
/// without exposing structural arena mutation during reactive evaluation.
pub struct NodePatch<'a> {
    node: &'a mut UiNode,
    layout_changed: bool,
}

impl<'a> NodePatch<'a> {
    pub(crate) fn new(node: &'a mut UiNode) -> Self {
        Self {
            node,
            layout_changed: false,
        }
    }

    pub(crate) fn layout_changed(&self) -> bool {
        self.layout_changed
    }

    /// Returns the [`NodeId`] being patched.
    #[inline]
    pub fn id(&self) -> NodeId {
        self.node.id
    }

    /// Sets the node's text payload.
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.node.text.as_deref() != Some(text.as_str()) {
            self.node.text = Some(text);
            self.layout_changed = true;
        }
    }

    /// Sets typography style.
    pub fn set_text_style(&mut self, style: TextStyle) {
        if self.node.text_style != style {
            if (self.node.text_style.font_size - style.font_size).abs() > f32::EPSILON
                || self.node.text_style.weight != style.weight
            {
                self.layout_changed = true;
            }
            self.node.text_style = style;
        }
    }

    /// Sets font size in logical points.
    pub fn set_font_size(&mut self, font_size: f32) {
        if (self.node.text_style.font_size - font_size).abs() > f32::EPSILON {
            self.node.text_style.font_size = font_size;
            self.layout_changed = true;
        }
    }

    /// Sets text color (`0xRRGGBBAA`).
    pub fn set_text_color(&mut self, color_rgba: u32) {
        self.node.text_style.color_rgba = color_rgba;
    }

    /// Sets background fill color (`0xRRGGBBAA`).
    pub fn set_background_color(&mut self, color_rgba: u32) {
        self.node.background.color_rgba = color_rgba;
    }

    /// Sets the complete background style.
    pub fn set_background(&mut self, background: BackgroundStyle) {
        self.node.background = background;
    }

    /// Sets hidden flag.
    pub fn set_hidden(&mut self, hidden: bool) {
        if self.node.visibility.hidden != hidden {
            self.node.visibility.hidden = hidden;
            self.layout_changed = true;
        }
    }

    /// Sets view opacity in `0.0..=1.0`.
    pub fn set_opacity(&mut self, opacity: f32) {
        self.node.visibility.opacity = opacity;
    }

    /// Replaces the layout style and marks layout dirty if changed.
    pub fn set_layout(&mut self, layout: LayoutStyle) {
        if self.node.layout != layout {
            self.node.layout = layout;
            self.layout_changed = true;
        }
    }

    /// Updates the virtualized item count for a `LazyList` node.
    pub fn set_lazy_item_count(&mut self, count: usize) {
        if self.node.lazy_item_count != Some(count) {
            self.node.lazy_item_count = Some(count);
            self.layout_changed = true;
        }
    }
}
