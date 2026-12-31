//! Flat arena node definitions, visual styles, layout descriptors, responsive rules,
//! and reactive node patches.

use std::collections::BTreeMap;

use crate::embed::{GestureOwnership, NativeViewSlot, WebViewConfig};
use crate::id::{HandlerId, NodeId};
use crate::media::Rgba;
use crate::control::{A11yState, A11yTree, ControlStyle};
use crate::mutation::{
    A11yRole, ContentMode, EventKind, HapticStyle, ImageSource, ProgressValue, ReturnKeyType,
    SpringSpec, TransitionSpec, WidgetKind,
};

/// GPU compositor transform (translation, scale, rotation, opacity) applied to a node's backing
/// layer on the `DirtyKind::PaintOnly` fast path without re-running layout.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Transform {
    /// Horizontal translation in logical points.
    pub translate_x: f32,
    /// Vertical translation in logical points.
    pub translate_y: f32,
    /// Horizontal scale factor.
    pub scale_x: f32,
    /// Vertical scale factor.
    pub scale_y: f32,
    /// Rotation in radians.
    pub rotation_rad: f32,
    /// Alpha opacity in `0.0..=1.0`.
    pub opacity: f32,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    /// The identity transform (no translation, unit scale, no rotation, fully opaque).
    pub const IDENTITY: Self = Self {
        translate_x: 0.0,
        translate_y: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
        rotation_rad: 0.0,
        opacity: 1.0,
    };
}
use crate::surface::{Corners, Gradient, Shadow, SurfaceStyle};
use crate::viewport::{FluidValue, Insets, LogicalInsets, Orientation, SizeClass, SizeTier, Viewport};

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
    /// Automatically switches between `VStack` (`usable_width < breakpoint_width`) and
    /// `HStack` (`usable_width >= breakpoint_width`) on every viewport resize or rotation.
    AdaptiveStack {
        /// Usable width threshold in logical points where the stack switches to horizontal.
        breakpoint_width: f32,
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

impl From<f32> for Dimension {
    #[inline]
    fn from(px: f32) -> Self {
        Self::Px(px)
    }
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

/// Predicate keying a [`ResponsiveRule`] override against the live [`Viewport`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ResponsiveCondition {
    /// Matches when `viewport.size_class() == class`.
    SizeClass(SizeClass),
    /// Matches when `viewport.size_tier() == tier`.
    SizeTier(SizeTier),
    /// Matches when `viewport.orientation() == orientation`.
    Orientation(Orientation),
}

impl ResponsiveCondition {
    /// Evaluates whether this condition is active for `viewport`.
    #[inline]
    pub fn matches(&self, viewport: &Viewport) -> bool {
        match *self {
            Self::SizeClass(class) => viewport.size_class() == class,
            Self::SizeTier(tier) => viewport.size_tier() == tier,
            Self::Orientation(orientation) => viewport.orientation() == orientation,
        }
    }
}

/// Optional layout, typography, and visibility overrides applied when a [`ResponsiveRule`] matches.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ResponsiveStyle {
    /// Override container arrangement strategy.
    pub container: Option<ContainerKind>,
    /// Override inner padding.
    pub padding: Option<Insets>,
    /// Override gap between children.
    pub gap: Option<f32>,
    /// Override width dimension.
    pub width: Option<Dimension>,
    /// Override height dimension.
    pub height: Option<Dimension>,
    /// Override percentage width (`0.0..=100.0`).
    pub width_pct: Option<f32>,
    /// Override percentage height (`0.0..=100.0`).
    pub height_pct: Option<f32>,
    /// Override minimum width.
    pub min_width: Option<Dimension>,
    /// Override maximum width.
    pub max_width: Option<Dimension>,
    /// Override minimum height.
    pub min_height: Option<Dimension>,
    /// Override maximum height.
    pub max_height: Option<Dimension>,
    /// Override aspect ratio (`width / height`).
    pub aspect_ratio: Option<f32>,
    /// Override flex grow factor.
    pub flex_grow: Option<f32>,
    /// Override flex shrink factor.
    pub flex_shrink: Option<f32>,
    /// Override flex line wrapping.
    pub flex_wrap: Option<bool>,
    /// Override cross-axis alignment.
    pub align_items: Option<Align>,
    /// Override per-child cross-axis alignment.
    pub align_self: Option<Align>,
    /// Override main-axis justification.
    pub justify_content: Option<Justify>,
    /// Override base font size in logical points.
    pub font_size: Option<f32>,
    /// Override fluid font size.
    pub fluid_font_size: Option<FluidValue>,
    /// Override fluid padding.
    pub fluid_padding: Option<FluidValue>,
    /// Override fluid gap.
    pub fluid_gap: Option<FluidValue>,
    /// Override hidden visibility flag.
    pub hidden: Option<bool>,
}

impl ResponsiveStyle {
    /// Creates an empty [`ResponsiveStyle`] with no overrides.
    #[inline]
    pub const fn new() -> Self {
        Self {
            container: None,
            padding: None,
            gap: None,
            width: None,
            height: None,
            width_pct: None,
            height_pct: None,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            aspect_ratio: None,
            flex_grow: None,
            flex_shrink: None,
            flex_wrap: None,
            align_items: None,
            align_self: None,
            justify_content: None,
            font_size: None,
            fluid_font_size: None,
            fluid_padding: None,
            fluid_gap: None,
            hidden: None,
        }
    }

    /// Overrides container kind (e.g., `ContainerKind::HStack` on landscape).
    #[inline]
    pub fn container(mut self, container: ContainerKind) -> Self {
        self.container = Some(container);
        self
    }

    /// Overrides inner padding insets.
    #[inline]
    pub fn padding(mut self, padding: Insets) -> Self {
        self.padding = Some(padding);
        self
    }

    /// Overrides uniform inner padding on all four edges.
    #[inline]
    pub fn padding_all(self, value: f32) -> Self {
        self.padding(Insets::all(value))
    }

    /// Overrides child gap spacing.
    #[inline]
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = Some(gap);
        self
    }

    /// Overrides explicit width.
    #[inline]
    pub fn width(mut self, width: impl Into<Dimension>) -> Self {
        self.width = Some(width.into());
        self
    }

    /// Overrides explicit height.
    #[inline]
    pub fn height(mut self, height: impl Into<Dimension>) -> Self {
        self.height = Some(height.into());
        self
    }

    /// Overrides width as a percentage of parent width (`0.0..=100.0`).
    #[inline]
    pub fn width_pct(mut self, pct: f32) -> Self {
        self.width_pct = Some(pct);
        self
    }

    /// Overrides height as a percentage of parent height (`0.0..=100.0`).
    #[inline]
    pub fn height_pct(mut self, pct: f32) -> Self {
        self.height_pct = Some(pct);
        self
    }

    /// Overrides minimum width.
    #[inline]
    pub fn min_width(mut self, min_width: impl Into<Dimension>) -> Self {
        self.min_width = Some(min_width.into());
        self
    }

    /// Overrides maximum width.
    #[inline]
    pub fn max_width(mut self, max_width: impl Into<Dimension>) -> Self {
        self.max_width = Some(max_width.into());
        self
    }

    /// Overrides minimum height.
    #[inline]
    pub fn min_height(mut self, min_height: impl Into<Dimension>) -> Self {
        self.min_height = Some(min_height.into());
        self
    }

    /// Overrides maximum height.
    #[inline]
    pub fn max_height(mut self, max_height: impl Into<Dimension>) -> Self {
        self.max_height = Some(max_height.into());
        self
    }

    /// Overrides aspect ratio (`width / height`).
    #[inline]
    pub fn aspect_ratio(mut self, ratio: f32) -> Self {
        self.aspect_ratio = Some(ratio);
        self
    }

    /// Overrides flex grow factor.
    #[inline]
    pub fn flex_grow(mut self, grow: f32) -> Self {
        self.flex_grow = Some(grow);
        self
    }

    /// Overrides flex shrink factor.
    #[inline]
    pub fn flex_shrink(mut self, shrink: f32) -> Self {
        self.flex_shrink = Some(shrink);
        self
    }

    /// Overrides flex line wrapping.
    #[inline]
    pub fn wrap(mut self, wrap: bool) -> Self {
        self.flex_wrap = Some(wrap);
        self
    }

    /// Overrides cross-axis alignment.
    #[inline]
    pub fn align_items(mut self, align: Align) -> Self {
        self.align_items = Some(align);
        self
    }

    /// Overrides self cross-axis alignment.
    #[inline]
    pub fn align_self(mut self, align: Align) -> Self {
        self.align_self = Some(align);
        self
    }

    /// Overrides main-axis justification.
    #[inline]
    pub fn justify_content(mut self, justify: Justify) -> Self {
        self.justify_content = Some(justify);
        self
    }

    /// Overrides base font size in logical points.
    #[inline]
    pub fn font_size(mut self, font_size: f32) -> Self {
        self.font_size = Some(font_size);
        self
    }

    /// Overrides fluid font size.
    #[inline]
    pub fn fluid_font(mut self, min: f32, vw_percent: f32, max: f32) -> Self {
        self.fluid_font_size = Some(FluidValue::new(min, vw_percent, max));
        self
    }

    /// Overrides fluid uniform padding.
    #[inline]
    pub fn fluid_padding(mut self, min: f32, vw_percent: f32, max: f32) -> Self {
        self.fluid_padding = Some(FluidValue::new(min, vw_percent, max));
        self
    }

    /// Overrides fluid child gap.
    #[inline]
    pub fn fluid_gap(mut self, min: f32, vw_percent: f32, max: f32) -> Self {
        self.fluid_gap = Some(FluidValue::new(min, vw_percent, max));
        self
    }

    /// Overrides hidden visibility state.
    #[inline]
    pub fn hidden(mut self, hidden: bool) -> Self {
        self.hidden = Some(hidden);
        self
    }
}

/// Conditional responsive override evaluated automatically whenever [`Viewport`] changes.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ResponsiveRule {
    /// Condition under which `style` applies.
    pub condition: ResponsiveCondition,
    /// Style overrides merged on top of the node's base style.
    pub style: ResponsiveStyle,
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
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ResolvedTextStyle {
    /// Base font size in logical points (scaled by `Viewport::font_scale` during measurement).
    pub font_size: f32,
    /// Numeric font weight (`100..=900`, default `400`).
    pub weight: u16,
    /// Packed `0xRRGGBBAA` color.
    pub color_rgba: u32,
    /// Font family name, or a `scion:` traits list (see [`crate::TEXT_TRAITS_PREFIX`]). `None` is
    /// the native system font.
    pub font_family: Option<String>,
}

impl Default for ResolvedTextStyle {
    fn default() -> Self {
        Self {
            font_size: 16.0,
            weight: 400,
            color_rgba: 0x1111_11FF,
            font_family: None,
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
    /// Container arrangement strategy (`Box`, `VStack`, `HStack`, `ZStack`, `AutoGrid`, `AdaptiveStack`).
    pub container: ContainerKind,
    /// Inner padding in logical points.
    pub padding: Insets,
    /// Reading-direction-relative padding, overriding `padding`'s left and right.
    pub padding_logical: LogicalInsets,
    /// Outer margin in logical points.
    pub margin: Insets,
    /// Reading-direction-relative margin, overriding `margin`'s left and right.
    pub margin_logical: LogicalInsets,
    /// Gap between flex or grid children in logical points.
    pub gap: f32,
    /// Explicit or automatic width.
    pub width: Dimension,
    /// Explicit or automatic height.
    pub height: Dimension,
    /// Optional responsive width percentage (`0.0..=100.0`), taking precedence over `width` when set.
    pub width_pct: Option<f32>,
    /// Optional responsive height percentage (`0.0..=100.0`), taking precedence over `height` when set.
    pub height_pct: Option<f32>,
    /// Minimum width constraint.
    pub min_width: Dimension,
    /// Minimum height constraint.
    pub min_height: Dimension,
    /// Maximum width constraint.
    pub max_width: Dimension,
    /// Maximum height constraint.
    pub max_height: Dimension,
    /// Optional fixed aspect ratio (`width / height`).
    pub aspect_ratio: Option<f32>,
    /// Optional fluid font size resolved smoothly against `Viewport::width`.
    pub fluid_font_size: Option<FluidValue>,
    /// Optional fluid uniform padding resolved smoothly against `Viewport::width`.
    pub fluid_padding: Option<FluidValue>,
    /// Optional fluid child gap resolved smoothly against `Viewport::width`.
    pub fluid_gap: Option<FluidValue>,
    /// Flex grow factor.
    pub flex_grow: f32,
    /// Flex shrink factor (default `1.0`).
    pub flex_shrink: f32,
    /// Whether flex children wrap onto multiple lines (`FlexWrap::Wrap`).
    pub flex_wrap: bool,
    /// Whether the app said `.flex_wrap(false)`: the row stays one line even where a word breaks in it.
    pub never_wraps: bool,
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
            padding_logical: LogicalInsets::default(),
            margin: Insets::ZERO,
            margin_logical: LogicalInsets::default(),
            gap: 0.0,
            width: Dimension::Auto,
            height: Dimension::Auto,
            width_pct: None,
            height_pct: None,
            min_width: Dimension::Auto,
            min_height: Dimension::Auto,
            max_width: Dimension::Auto,
            max_height: Dimension::Auto,
            aspect_ratio: None,
            fluid_font_size: None,
            fluid_padding: None,
            fluid_gap: None,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_wrap: false,
            never_wraps: false,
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
    /// Where this node was given its entrance or exit, which tells it apart from an unrelated node
    /// of the same kind when a rebuild matches old content to new.
    pub motion_site: Option<&'static std::panic::Location<'static>>,
    /// Parent node, or `None` for the root screen.
    pub parent: Option<NodeId>,
    /// Ordered child node IDs.
    pub children: Vec<NodeId>,
    /// Text content for `Text`, `Button`, or `TextInput`.
    pub text: Option<String>,
    /// Placeholder text for `TextInput`.
    pub placeholder: Option<String>,
    /// Native image source and content scaling mode for `WidgetKind::Image`.
    pub image: Option<(ImageSource, ContentMode)>,
    /// Placeholder fill shown on a `WidgetKind::Image` while a remote URL loads or after failure.
    pub placeholder_color: Option<Rgba>,
    /// Bundled fallback asset name shown on a `WidgetKind::Image` when a remote URL fails to load.
    pub fallback_asset: Option<String>,
    /// Native keyboard return-key action for a `WidgetKind::TextInput`.
    pub return_key_type: Option<ReturnKeyType>,
    /// Active pull-to-refresh spinner state for a `ScrollView` / `LazyList`.
    pub refreshing: bool,
    /// Whether this node is a top-level overlay container rendered above the router stack.
    pub is_overlay: bool,
    /// Whether tapping the overlay backdrop dismisses it (only meaningful when `is_overlay`).
    pub overlay_dismiss_on_backdrop: bool,
    /// GPU compositor transform applied without a layout pass (the `DirtyKind::PaintOnly` fast path).
    pub transform: Option<Transform>,
    /// Staggered entrance animation `(index, delay_ms)` for list-item cascades.
    pub entrance_stagger: Option<(usize, u32)>,
    /// Current value for a `WidgetKind::ProgressBar`.
    pub progress: Option<ProgressValue>,
    /// State of a `WidgetKind::Slider`, `Switch` or `Spinner`.
    pub control: Option<ControlStyle>,
    /// Interruptible velocity-retaining spring applied to this node's animations.
    pub spring: Option<SpringSpec>,
    /// Haptic feedback style triggered natively when this node is tapped or its control moves.
    pub haptic: Option<HapticStyle>,
    /// Optional declarative 120fps animation transition for frame and visibility updates.
    pub transition: Option<TransitionSpec>,
    /// Explicit accessibility label (`VoiceOver` / `TalkBack`).
    pub a11y_label: Option<String>,
    /// Semantic accessibility role.
    pub a11y_role: A11yRole,
    /// Spoken accessibility hint.
    pub a11y_hint: Option<String>,
    /// Whether assistive technology announces this node as unavailable.
    pub a11y_disabled: bool,
    /// Checked, selected, expanded and value, as assistive technology announces them.
    pub a11y_state: A11yState,
    /// How assistive technology navigates this node and its descendants (`Auto`, `Group`, `Modal`,
    /// or `Hidden`).
    pub a11y_tree: A11yTree,
    /// Stable identifier for UI tests (`accessibilityIdentifier` on iOS, the node's
    /// resource-id and tag on Android, `data-testid` on the web); never spoken.
    pub test_id: Option<String>,
    /// Typography settings.
    pub text_style: ResolvedTextStyle,
    /// Whether the text is a password, a code, or marked [private](crate::NodeBuilder::private). Set the first time
    /// the field masks it, and not cleared when the user has it shown: [`Self::shown_text`] is what a tool may
    /// repeat.
    pub is_secret: bool,
    /// Everything in it is private, also what is built later.
    pub is_private: bool,
    /// Background color, corner radius, and border settings.
    pub background: BackgroundStyle,
    /// Shadow, gradient and corner choice, for a node that has any.
    pub surface: Option<Box<SurfaceStyle>>,
    /// Visibility and opacity settings.
    pub visibility: VisibilityStyle,
    /// Whether taps, long presses, swipes, pans and submits inside this node are ignored.
    pub inert: bool,
    /// Layout constraints consumed by `scion-layout`.
    pub layout: LayoutStyle,
    /// Responsive overrides keyed by [`SizeClass`], [`SizeTier`], or [`Orientation`].
    pub responsive_rules: Vec<ResponsiveRule>,
    /// Latest DPI-snapped frame computed by `scion-layout`, in screen coordinates.
    pub frame: Option<Frame>,
    /// Latest scrollable content size computed by `scion-layout`.
    pub content_size: Option<Size>,
    /// Total virtualized item count for `WidgetKind::LazyList`.
    pub lazy_item_count: Option<usize>,
    /// Reuse pool template identifier for `WidgetKind::LazyList`.
    pub lazy_template_id: Option<u32>,
    /// Starting URL and navigation policy for `WidgetKind::WebView`.
    pub web_view: Option<WebViewConfig>,
    /// Native view mounted by `WidgetKind::PlatformView`.
    pub platform_slot: Option<NativeViewSlot>,
    /// Creation / update parameters handed to the host's factory for `platform_slot`, as a
    /// serializable string (JSON by convention).
    pub platform_params: String,
    /// Who keeps a touch that begins on the embedded native view.
    pub platform_gestures: GestureOwnership,
    /// Text lines a `WidgetKind::RichTextInput` shows before its content grows it.
    pub min_lines: u16,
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
            motion_site: None,
            parent,
            children: Vec::new(),
            text: None,
            placeholder: None,
            image: None,
            placeholder_color: None,
            fallback_asset: None,
            return_key_type: None,
            refreshing: false,
            is_overlay: false,
            overlay_dismiss_on_backdrop: false,
            transform: None,
            entrance_stagger: None,
            progress: None,
            control: None,
            spring: None,
            haptic: None,
            transition: None,
            a11y_label: None,
            a11y_role: A11yRole::None,
            a11y_hint: None,
            a11y_disabled: false,
            a11y_state: A11yState::default(),
            a11y_tree: A11yTree::Auto,
            test_id: None,
            text_style: ResolvedTextStyle::default(),
            is_secret: false,
            is_private: false,
            background: BackgroundStyle::default(),
            surface: None,
            visibility: VisibilityStyle::default(),
            inert: false,
            layout,
            responsive_rules: Vec::new(),
            frame: None,
            content_size: None,
            lazy_item_count: None,
            lazy_template_id: None,
            web_view: None,
            platform_slot: None,
            platform_params: String::new(),
            platform_gestures: GestureOwnership::ScionFirst,
            min_lines: 1,
            event_handlers: BTreeMap::new(),
        }
    }

    /// The text as anyone but the user may see it: a tree dump ends up in logs, screenshots and the
    /// context of an agent. What was typed into a password field is
    /// [`REDACTION_PLACEHOLDER`](crate::REDACTION_PLACEHOLDER), also while the user has it shown.
    #[must_use]
    pub fn shown_text(&self) -> Option<&str> {
        let is_hidden = |text: &str| self.is_secret && !text.is_empty();
        self.text.as_deref().map(|text| if is_hidden(text) { crate::REDACTION_PLACEHOLDER } else { text })
    }

    /// Remembers that the text is a secret once the style masks it or says that the field takes one.
    pub(crate) fn note_masking(&mut self) {
        self.is_secret |= crate::text_traits::takes_a_secret(self.text_style.font_family.as_deref());
    }

    /// Returns `true` if this widget kind displays text by default.
    #[inline]
    pub fn is_text_bearing(&self) -> bool {
        matches!(
            self.kind,
            WidgetKind::Text
                | WidgetKind::Button
                | WidgetKind::TextInput
                | WidgetKind::RichTextInput
        )
    }

    /// Returns `true` if this node depends dynamically on [`Viewport`] changes
    /// (fluid values, `AdaptiveStack`, or `responsive_rules`).
    #[inline]
    pub fn is_viewport_responsive(&self) -> bool {
        !self.responsive_rules.is_empty()
            || self.layout.fluid_font_size.is_some()
            || self.layout.fluid_padding.is_some()
            || self.layout.fluid_gap.is_some()
            || matches!(self.layout.container, ContainerKind::AdaptiveStack { .. })
    }

    /// Resolves this node's effective [`LayoutStyle`] for `viewport`, applying matching
    /// [`ResponsiveRule`]s in registration order and resolving `FluidValue` padding/gap
    /// and `width_pct`/`height_pct`.
    pub fn resolved_layout(&self, viewport: &Viewport) -> LayoutStyle {
        let mut resolved = self.layout;
        for rule in &self.responsive_rules {
            if rule.condition.matches(viewport) {
                apply_responsive_layout(&mut resolved, &rule.style);
            }
        }
        if let Some(pct) = resolved.width_pct {
            resolved.width = Dimension::Percent(pct);
        }
        if let Some(pct) = resolved.height_pct {
            resolved.height = Dimension::Percent(pct);
        }
        if let Some(fluid_pad) = resolved.fluid_padding {
            resolved.padding = Insets::all(fluid_pad.resolve(viewport));
        }
        if let Some(fluid_gap) = resolved.fluid_gap {
            resolved.gap = fluid_gap.resolve(viewport);
        }
        let direction = viewport.direction;
        resolved.padding = resolved.padding_logical.resolve(resolved.padding, direction);
        resolved.margin = resolved.margin_logical.resolve(resolved.margin, direction);
        resolved
    }

    /// Resolves this node's effective base font size (before multiplying by `viewport.font_scale`),
    /// honoring matching [`ResponsiveRule`]s and `fluid_font_size`.
    pub fn resolved_font_size(&self, viewport: &Viewport) -> f32 {
        let mut font_size = self.text_style.font_size;
        let mut fluid = self.layout.fluid_font_size;
        for rule in &self.responsive_rules {
            if rule.condition.matches(viewport) {
                if let Some(f) = rule.style.font_size {
                    font_size = f;
                    fluid = None;
                }
                if let Some(fl) = rule.style.fluid_font_size {
                    fluid = Some(fl);
                }
            }
        }
        if let Some(fl) = fluid {
            fl.resolve(viewport)
        } else {
            font_size
        }
    }

    /// Resolves this node's effective [`ResolvedTextStyle`] for `viewport`.
    #[inline]
    pub fn resolved_text_style(&self, viewport: &Viewport) -> ResolvedTextStyle {
        ResolvedTextStyle {
            font_size: self.resolved_font_size(viewport),
            ..self.text_style.clone()
        }
    }

    /// Resolves this node's effective [`VisibilityStyle`] for `viewport`.
    pub fn resolved_visibility(&self, viewport: &Viewport) -> VisibilityStyle {
        let mut vis = self.visibility;
        for rule in &self.responsive_rules {
            if rule.condition.matches(viewport)
                && let Some(hidden) = rule.style.hidden {
                    vis.hidden = hidden;
                }
        }
        vis
    }
}

fn apply_responsive_layout(target: &mut LayoutStyle, style: &ResponsiveStyle) {
    if let Some(container) = style.container {
        target.container = container;
    }
    if let Some(padding) = style.padding {
        target.padding = padding;
        target.padding_logical = LogicalInsets::default();
        target.fluid_padding = None;
    }
    if let Some(gap) = style.gap {
        target.gap = gap;
        target.fluid_gap = None;
    }
    if let Some(width) = style.width {
        target.width = width;
        target.width_pct = None;
    }
    if let Some(height) = style.height {
        target.height = height;
        target.height_pct = None;
    }
    if let Some(width_pct) = style.width_pct {
        target.width_pct = Some(width_pct);
    }
    if let Some(height_pct) = style.height_pct {
        target.height_pct = Some(height_pct);
    }
    if let Some(min_width) = style.min_width {
        target.min_width = min_width;
    }
    if let Some(max_width) = style.max_width {
        target.max_width = max_width;
    }
    if let Some(min_height) = style.min_height {
        target.min_height = min_height;
    }
    if let Some(max_height) = style.max_height {
        target.max_height = max_height;
    }
    if let Some(aspect_ratio) = style.aspect_ratio {
        target.aspect_ratio = Some(aspect_ratio);
    }
    if let Some(flex_grow) = style.flex_grow {
        target.flex_grow = flex_grow;
    }
    if let Some(flex_shrink) = style.flex_shrink {
        target.flex_shrink = flex_shrink;
    }
    if let Some(flex_wrap) = style.flex_wrap {
        target.flex_wrap = flex_wrap;
        target.never_wraps = !flex_wrap;
    }
    if let Some(align_items) = style.align_items {
        target.align_items = align_items;
    }
    if let Some(align_self) = style.align_self {
        target.align_self = Some(align_self);
    }
    if let Some(justify_content) = style.justify_content {
        target.justify_content = justify_content;
    }
    if let Some(fluid_font_size) = style.fluid_font_size {
        target.fluid_font_size = Some(fluid_font_size);
    }
    if let Some(fluid_padding) = style.fluid_padding {
        target.fluid_padding = Some(fluid_padding);
    }
    if let Some(fluid_gap) = style.fluid_gap {
        target.fluid_gap = Some(fluid_gap);
    }
}

/// Safe mutable patch handle passed into `.reactive(|patch| ...)` node update closures.
///
/// Mutating properties through `NodePatch` tracks whether layout-affecting fields changed
/// without exposing structural arena mutation during reactive evaluation.
pub struct NodePatch<'a> {
    node: &'a mut UiNode,
    viewport: Viewport,
    reads_viewport: bool,
    layout_changed: bool,
}

impl<'a> NodePatch<'a> {
    pub(crate) fn new(node: &'a mut UiNode, viewport: Viewport) -> Self {
        Self {
            node,
            viewport,
            reads_viewport: false,
            layout_changed: false,
        }
    }

    pub(crate) fn reads_viewport(&self) -> bool {
        self.reads_viewport
    }

    pub(crate) fn layout_changed(&self) -> bool {
        self.layout_changed
    }

    /// Returns the [`NodeId`] being patched.
    #[inline]
    pub fn id(&self) -> NodeId {
        self.node.id
    }

    /// The viewport as it is now. A closure that reads it runs again whenever the viewport changes:
    /// the keyboard, a rotation, the text size, light and dark.
    ///
    /// [`UiContext::viewport`](crate::UiContext::viewport) is the same value read once, while the
    /// screen is built. What is computed from that one keeps the size the window had then.
    ///
    /// ```
    /// use scion_core::{Insets, Runtime, Viewport};
    /// let mut rt = Runtime::new();
    /// let bar = rt.build(|cx| {
    ///     cx.view(|_| {})
    ///         .reactive(|patch| {
    ///             let bottom = patch.viewport().keyboard_height;
    ///             patch.set_padding(Insets { bottom, ..Insets::ZERO });
    ///         })
    ///         .id()
    /// });
    /// rt.set_viewport(Viewport { keyboard_height: 336.0, ..rt.viewport() });
    /// rt.flush_mutations();
    /// assert_eq!(rt.get_node(bar).unwrap().layout.padding.bottom, 336.0);
    /// ```
    #[must_use]
    pub fn viewport(&mut self) -> Viewport {
        self.reads_viewport = true;
        self.viewport
    }

    /// Content size of a scroll container from the last layout pass, `None` before the first.
    #[inline]
    #[must_use]
    pub fn content_size(&self) -> Option<Size> {
        self.node.content_size
    }

    /// Where the last layout pass put the node, in screen coordinates; `None` before the first. A
    /// hidden node keeps the frame it had.
    #[inline]
    #[must_use]
    pub fn frame(&self) -> Option<Frame> {
        self.node.frame
    }

    /// Sets the node's text payload.
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.node.text.as_deref() != Some(text.as_str()) {
            self.node.text = Some(text);
            self.layout_changed = true;
        }
    }

    /// Replaces an `Image` node's source and content mode (recycled list cells swap photos in
    /// place). Emits `SetImage` on the next flush; layout is unaffected because image frames come
    /// from their own constraints, not the source.
    pub fn set_image(&mut self, source: ImageSource, mode: ContentMode) {
        let next = Some((source, mode));
        if self.node.image != next {
            self.node.image = next;
        }
    }

    /// Sets the resolved typography (size, weight, color, family). `scion_ui`'s theme
    /// `TextStyle` converts into it, so `patch.set_text_style(TextStyle::title(theme))` works.
    ///
    /// The node's typeface, line height, letter spacing, alignment and line limit stay unless the
    /// new style sets them.
    pub fn set_text_style(&mut self, style: impl Into<ResolvedTextStyle>) {
        let mut style = style.into();
        style.font_family =
            crate::text_traits::restyle(self.node.text_style.font_family.as_deref(), style.font_family.take());
        if self.node.text_style != style {
            if (self.node.text_style.font_size - style.font_size).abs() > f32::EPSILON
                || self.node.text_style.weight != style.weight
                || self.node.text_style.font_family != style.font_family
            {
                self.layout_changed = true;
            }
            self.node.text_style = style;
            self.node.note_masking();
        }
    }

    /// Replaces the parameters of an embedded native view (`cx.platform_view_with`); the host's
    /// update handler receives them on the next flush (`MutationOp::UpdatePlatformView`).
    pub fn set_platform_params(&mut self, params: impl Into<String>) {
        let params = params.into();
        if self.node.platform_params != params {
            self.node.platform_params = params;
        }
    }

    /// Sets the spoken accessibility label.
    pub fn set_a11y_label(&mut self, label: impl Into<String>) {
        self.node.a11y_label = Some(label.into());
    }

    /// Sets whether assistive technology announces the node as unavailable.
    pub fn set_a11y_disabled(&mut self, disabled: bool) {
        self.node.a11y_disabled = disabled;
    }

    /// Sets what assistive technology says about the node's state (checked, selected, open).
    pub fn set_a11y_state(&mut self, state: A11yState) {
        self.node.a11y_state = state;
    }

    /// Sets how assistive technology navigates this node and its children.
    pub fn set_a11y_tree(&mut self, tree: A11yTree) {
        self.node.a11y_tree = tree;
    }

    /// Marks this node and its descendants as silent decoration (`true`) or back to default (`false`).
    pub fn set_a11y_hidden(&mut self, hidden: bool) {
        self.node.a11y_tree = if hidden { A11yTree::Hidden } else { A11yTree::Auto };
    }

    /// Moves a slider to `value` (snapped to its range and step), or turns a switch on with `1.0`.
    pub fn set_control_value(&mut self, value: f32) {
        if let Some(control) = &mut self.node.control {
            control.value = control.snap(value);
        }
    }

    /// Sets whether a slider or switch can be used.
    pub fn set_control_enabled(&mut self, enabled: bool) {
        if let Some(control) = &mut self.node.control {
            control.enabled = enabled;
        }
    }

    /// Recolors a slider, switch or spinner (packed `0xRRGGBBAA`; `0` for the platform's own).
    pub fn set_control_colors(&mut self, active: u32, track: u32, thumb: u32) {
        if let Some(control) = &mut self.node.control {
            (control.active_rgba, control.track_rgba, control.thumb_rgba) = (active, track, thumb);
        }
    }

    /// Moves a progress bar to `value`. Nodes of another kind have no progress to move.
    pub fn set_progress(&mut self, value: ProgressValue) {
        if let Some(progress) = &mut self.node.progress {
            *progress = value;
        }
    }

    /// Navigates a `WebView` node to a new URL and policy.
    pub fn set_web_view(&mut self, config: WebViewConfig) {
        self.node.web_view = Some(config);
    }

    /// Sets the pull-to-refresh spinner state on a `ScrollView` / `LazyList`.
    pub fn set_refreshing(&mut self, refreshing: bool) {
        self.node.refreshing = refreshing;
    }

    /// Sets font size in logical points.
    pub fn set_font_size(&mut self, font_size: f32) {
        if (self.node.text_style.font_size - font_size).abs() > f32::EPSILON {
            self.node.text_style.font_size = font_size;
            self.layout_changed = true;
        }
    }

    /// Limits the text to `lines` lines, ending in an ellipsis; `0` shows every line.
    pub fn set_max_lines(&mut self, lines: u16) {
        let family = crate::text_traits::set(self.node.text_style.font_family.as_deref(), "lines", &lines.to_string());
        if self.node.text_style.font_family != family {
            self.node.text_style.font_family = family;
            self.layout_changed = true;
        }
    }

    /// Sets fluid font size resolved smoothly against viewport width.
    pub fn set_fluid_font_size(&mut self, fluid: Option<FluidValue>) {
        if self.node.layout.fluid_font_size != fluid {
            self.node.layout.fluid_font_size = fluid;
            self.layout_changed = true;
        }
    }

    /// Sets the padding.
    pub fn set_padding(&mut self, padding: Insets) {
        if self.node.layout.padding != padding {
            self.node.layout.padding = padding;
            self.layout_changed = true;
        }
    }

    /// Sets fluid uniform padding resolved smoothly against viewport width.
    pub fn set_fluid_padding(&mut self, fluid: Option<FluidValue>) {
        if self.node.layout.fluid_padding != fluid {
            self.node.layout.fluid_padding = fluid;
            self.layout_changed = true;
        }
    }

    /// Sets fluid gap resolved smoothly against viewport width.
    pub fn set_fluid_gap(&mut self, fluid: Option<FluidValue>) {
        if self.node.layout.fluid_gap != fluid {
            self.node.layout.fluid_gap = fluid;
            self.layout_changed = true;
        }
    }

    /// Sets percentage width (`0.0..=100.0`).
    pub fn set_width_pct(&mut self, width_pct: Option<f32>) {
        let previous = self.node.layout.width_pct;
        if previous != width_pct {
            self.node.layout.width_pct = width_pct;
            if let Some(p) = width_pct {
                self.node.layout.width = Dimension::Percent(p);
            } else if previous.map(Dimension::Percent) == Some(self.node.layout.width) {
                self.node.layout.width = Dimension::Auto;
            }
            self.layout_changed = true;
        }
    }

    /// Sets percentage height (`0.0..=100.0`).
    pub fn set_height_pct(&mut self, height_pct: Option<f32>) {
        let previous = self.node.layout.height_pct;
        if previous != height_pct {
            self.node.layout.height_pct = height_pct;
            if let Some(p) = height_pct {
                self.node.layout.height = Dimension::Percent(p);
            } else if previous.map(Dimension::Percent) == Some(self.node.layout.height) {
                self.node.layout.height = Dimension::Auto;
            }
            self.layout_changed = true;
        }
    }

    /// Sets minimum width constraint.
    pub fn set_min_width(&mut self, min_width: impl Into<Dimension>) {
        let next = min_width.into();
        if self.node.layout.min_width != next {
            self.node.layout.min_width = next;
            self.layout_changed = true;
        }
    }

    /// Sets maximum width constraint.
    pub fn set_max_width(&mut self, max_width: impl Into<Dimension>) {
        let next = max_width.into();
        if self.node.layout.max_width != next {
            self.node.layout.max_width = next;
            self.layout_changed = true;
        }
    }

    /// Sets minimum height constraint.
    pub fn set_min_height(&mut self, min_height: impl Into<Dimension>) {
        let next = min_height.into();
        if self.node.layout.min_height != next {
            self.node.layout.min_height = next;
            self.layout_changed = true;
        }
    }

    /// Sets maximum height constraint.
    pub fn set_max_height(&mut self, max_height: impl Into<Dimension>) {
        let next = max_height.into();
        if self.node.layout.max_height != next {
            self.node.layout.max_height = next;
            self.layout_changed = true;
        }
    }

    /// Sets aspect ratio (`width / height`).
    pub fn set_aspect_ratio(&mut self, ratio: Option<f32>) {
        if self.node.layout.aspect_ratio != ratio {
            self.node.layout.aspect_ratio = ratio;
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

    /// Sets the drop shadow ([`Shadow::NONE`] for none at all).
    pub fn set_shadow(&mut self, shadow: Shadow) {
        self.node.surface.get_or_insert_default().shadow = Some(shadow);
    }

    /// Sets the gradient painted over the fill; `None` removes it.
    pub fn set_gradient(&mut self, gradient: Option<Gradient>) {
        self.node.surface.get_or_insert_default().gradient = gradient;
    }

    /// Sets which corners the corner radius applies to.
    pub fn set_corners(&mut self, corners: Corners) {
        self.node.surface.get_or_insert_default().corners = corners;
    }

    /// Sets hidden flag.
    pub fn set_hidden(&mut self, hidden: bool) {
        if self.node.visibility.hidden != hidden {
            self.node.visibility.hidden = hidden;
            self.layout_changed = true;
        }
    }

    /// Takes the node and everything inside it out of use, or puts it back; see
    /// [`NodeBuilder::inert`](crate::NodeBuilder::inert).
    pub fn set_inert(&mut self, inert: bool) {
        self.node.inert = inert;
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
    #[deprecated(note = "it counts the rows of `lazy_list`, which shows nothing; use `scion_ui::virtual_list`")]
    pub fn set_lazy_item_count(&mut self, count: usize) {
        if self.node.lazy_item_count != Some(count) {
            self.node.lazy_item_count = Some(count);
            self.layout_changed = true;
        }
    }
}
