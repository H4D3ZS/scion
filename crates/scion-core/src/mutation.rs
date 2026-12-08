//! Native widget kinds, image sources, declarative transitions, accessibility roles,
//! event types, and the flat `MutationOp` platform diff queue.

use crate::id::{HandlerId, NodeId};

/// Authentic OS widget primitive backed directly by UIKit on iOS and Android Views on Android.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum WidgetKind {
    /// Root screen container with automatic safe-area and IME keyboard inset injection.
    Screen,
    /// General layout container (`VStack`, `HStack`, `ZStack`, `AutoGrid`, `AdaptiveStack`, `Box`).
    View,
    /// Leaf text node measured via native OS typography (`UILabel` / `StaticLayout`).
    Text,
    /// Native tappable control (`UIButton` / `android.widget.Button`).
    Button,
    /// Native single/multiline text input (`UITextField` / `EditText`) with two-way signal binding.
    TextInput,
    /// Native vertical or horizontal scroll container (`UIScrollView` / `ScrollView`).
    ScrollView,
    /// Virtualized list (`UICollectionView` / `RecyclerView`) backed by template pooling.
    LazyList,
    /// Raw GPU leaf surface (`CAMetalLayer` / `SurfaceView`) strictly isolated for `wgpu`.
    MetalSurface,
    /// Native image display view (`UIImageView` on iOS / `ImageView` on Android).
    Image,
}

/// Image payload source for [`WidgetKind::Image`] mounted directly onto native image views.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ImageSource {
    /// Encoded PNG/JPEG/WebP image bytes decoded natively by UIKit (`UIImage`) / Android (`BitmapFactory`).
    Bytes(Vec<u8>),
    /// Bundled asset name or relative resource path.
    Asset(String),
    /// Remote HTTP(S) image URL fetched and cached by the platform image loader.
    Url(String),
}

/// Scaling mode for [`WidgetKind::Image`] content inside its snapped layout frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ContentMode {
    /// Scale proportionally to fill the frame, clipping overflow (`ScaleAspectFill` / `CENTER_CROP`).
    #[default]
    Cover,
    /// Scale proportionally to fit completely inside the frame (`ScaleAspectFit` / `FIT_CENTER`).
    Contain,
    /// Stretch independently along X and Y to fill the frame (`ScaleToFill` / `FIT_XY`).
    Fill,
}

/// Declarative OS-thread animation specification attached to [`MutationOp::SetFrame`] or
/// [`MutationOp::SetVisibility`] for 120fps native transitions.
///
/// - When `spring_damping` and `spring_response` are `Some`, drives a native spring curve
///   (`UISpringTimingParameters` / `ViewPropertyAnimator` spring/decelerate).
/// - Otherwise drives a smooth cubic ease animation for `duration_ms`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TransitionSpec {
    /// Animation duration in milliseconds.
    pub duration_ms: u32,
    /// Optional spring damping ratio (`0.0..=1.0`, e.g., `0.8`).
    pub spring_damping: Option<f32>,
    /// Optional spring response time in seconds (e.g., `0.35`).
    pub spring_response: Option<f32>,
}

impl TransitionSpec {
    /// Creates a standard eased transition lasting `duration_ms` milliseconds.
    #[inline]
    pub const fn ease(duration_ms: u32) -> Self {
        Self {
            duration_ms,
            spring_damping: None,
            spring_response: None,
        }
    }

    /// Creates a spring transition with damping ratio and response time in seconds.
    #[inline]
    pub const fn spring(duration_ms: u32, damping: f32, response: f32) -> Self {
        Self {
            duration_ms,
            spring_damping: Some(damping),
            spring_response: Some(response),
        }
    }
}

/// Semantic accessibility role mapped to iOS `UIAccessibilityTraits` and Android
/// `AccessibilityNodeInfo` / `contentDescription`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum A11yRole {
    /// No explicit accessibility role override.
    #[default]
    None,
    /// Interactive button control.
    Button,
    /// Section or screen heading.
    Header,
    /// Static readable text.
    Text,
    /// Decorative or informational image.
    Image,
    /// Editable text input field.
    Input,
    /// Navigable hyperlink.
    Link,
    /// Tab bar item.
    Tab,
    /// Scrollable collection or list.
    List,
    /// High-priority alert or banner.
    Alert,
}

/// Native UI interaction events dispatched back into Rust from iOS or Android.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum EventKind {
    /// Primary tap / press activation (`TouchUpInside` / `OnClickListener`).
    Tap,
    /// Text content edited (`EditingChanged` / `TextWatcher`).
    TextChanged,
    /// Input focus gained or lost.
    FocusChanged,
    /// Scroll offset changed.
    Scroll,
    /// Keyboard return / submit action.
    Submit,
}

/// Event data delivered by the platform mounter when an OS control fires.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum EventPayload {
    /// No additional payload.
    Empty,
    /// Primary tap / click activation from a native button (`TouchUpInside` / `OnClick`).
    Click,
    /// Updated text value from a `TextInput`.
    Text(String),
    /// Focus state (`true` when focused, `false` on blur).
    Focus(bool),
    /// Current scroll container content offset in logical points.
    Scroll {
        /// Horizontal scroll offset in logical points.
        x: f32,
        /// Vertical scroll offset in logical points.
        y: f32,
    },
}

/// Flat frame-diff instruction emitted by `scion-core`, `scion-layout`, and `scion-router`
/// and consumed by `scion-ios` (direct `objc2` FFI) and `scion-android` (batched packed-array JNI).
#[derive(Clone, Debug, PartialEq)]
pub enum MutationOp {
    /// Allocates a native OS view for `id` with the given [`WidgetKind`].
    CreateView {
        /// Arena identifier of the newly created node.
        id: NodeId,
        /// Native widget primitive to instantiate.
        kind: WidgetKind,
    },
    /// Destroys and releases the native OS view for `id`.
    DestroyView {
        /// Arena identifier of the removed node.
        id: NodeId,
    },
    /// Inserts `child` into `parent` at child position `index`.
    AttachChild {
        /// Parent container node.
        parent: NodeId,
        /// Child node being attached.
        child: NodeId,
        /// Zero-based insertion index within `parent`'s children.
        index: usize,
    },
    /// Removes `child` from `parent`'s native subview hierarchy.
    DetachChild {
        /// Parent container node.
        parent: NodeId,
        /// Child node being detached.
        child: NodeId,
    },
    /// Sets the DPI-snapped frame rectangle `(x, y, width, height)` in logical points,
    /// optionally animated on the OS render thread via [`TransitionSpec`].
    SetFrame {
        /// Target node.
        id: NodeId,
        /// Left coordinate relative to parent in logical points.
        x: f32,
        /// Top coordinate relative to parent in logical points.
        y: f32,
        /// Width in logical points.
        width: f32,
        /// Height in logical points.
        height: f32,
        /// Optional declarative 120fps OS-thread animation (`None` = instant snap).
        transition: Option<TransitionSpec>,
    },
    /// Sets the scrollable content size of a `ScrollView` or `LazyList`.
    SetContentSize {
        /// Target scroll container node.
        id: NodeId,
        /// Content width in logical points.
        width: f32,
        /// Content height in logical points.
        height: f32,
    },
    /// Updates the displayed text string of a `Text`, `Button`, or `TextInput` node.
    SetText {
        /// Target node.
        id: NodeId,
        /// UTF-8 text payload.
        text: String,
    },
    /// Updates typography styling for text-bearing nodes.
    SetTextStyle {
        /// Target node.
        id: NodeId,
        /// Base font size in logical points.
        font_size: f32,
        /// Numeric CSS-style font weight (e.g., `400` regular, `600` semibold, `700` bold).
        weight: u16,
        /// Packed `0xRRGGBBAA` color.
        color_rgba: u32,
    },
    /// Updates background fill, corner radius, and border stroke for a native view.
    SetBackground {
        /// Target node.
        id: NodeId,
        /// Packed `0xRRGGBBAA` background fill color.
        color_rgba: u32,
        /// Corner radius in logical points.
        corner_radius: f32,
        /// Border stroke width in logical points.
        border_width: f32,
        /// Packed `0xRRGGBBAA` border color.
        border_rgba: u32,
    },
    /// Updates visibility and opacity of a native view, optionally animated via [`TransitionSpec`].
    SetVisibility {
        /// Target node.
        id: NodeId,
        /// Whether the native view is hidden.
        hidden: bool,
        /// Alpha opacity in `0.0..=1.0`.
        opacity: f32,
        /// Optional declarative 120fps OS-thread opacity transition (`None` = instant).
        transition: Option<TransitionSpec>,
    },
    /// Binds a native OS event on `id` to a Rust callback `handler_id`.
    BindEvent {
        /// Target node.
        id: NodeId,
        /// Kind of native event to observe.
        event: EventKind,
        /// Identifier dispatched back into [`crate::Runtime::dispatch_event`].
        handler_id: HandlerId,
    },
    /// Configures the native image source and scaling mode on a [`WidgetKind::Image`] node.
    SetImage {
        /// Target image node.
        id: NodeId,
        /// Image bytes, asset name, or URL.
        source: ImageSource,
        /// Scaling mode (`Cover`, `Contain`, `Fill`).
        content_mode: ContentMode,
    },
    /// Sets native accessibility label and semantic role (`VoiceOver` / `TalkBack`).
    SetAccessibility {
        /// Target node.
        id: NodeId,
        /// Spoken accessibility label (`accessibilityLabel` / `contentDescription`).
        label: Option<String>,
        /// Semantic accessibility role.
        role: A11yRole,
    },
    /// Registers a reusable native item template pool for a virtualized [`WidgetKind::LazyList`].
    BindListTemplate {
        /// Target `LazyList` node.
        id: NodeId,
        /// Reuse pool template identifier.
        template_id: u32,
        /// Total item count in the virtualized dataset.
        item_count: usize,
    },
    /// Rebinds a pooled native list slot (`slot_index`) to display dataset item `item_index`.
    UpdateListItem {
        /// Target `LazyList` node.
        id: NodeId,
        /// Reuse pool template identifier.
        template_id: u32,
        /// Pooled view slot index being recycled.
        slot_index: usize,
        /// Dataset item index bound into `slot_index`.
        item_index: usize,
    },
    /// Pushes a route onto the native navigation stack (`UINavigationController` / Android back stack).
    PushRoute {
        /// Unique route path/identifier.
        route_id: String,
        /// Optional native navigation bar title.
        title: Option<String>,
        /// Whether to animate the native push transition.
        animated: bool,
    },
    /// Pops the top route from the native navigation stack.
    PopRoute {
        /// Whether to animate the native pop transition.
        animated: bool,
    },
    /// Presents a native modal bottom sheet (`UISheetPresentationController` / Android sheet overlay).
    PresentSheet {
        /// Unique sheet identifier.
        sheet_id: String,
        /// Fractional sheet height detents (e.g., `[0.5, 0.9]`).
        detents: Vec<f32>,
        /// Whether to animate presentation.
        animated: bool,
    },
    /// Dismisses the currently presented native modal bottom sheet.
    DismissSheet {
        /// Whether to animate dismissal.
        animated: bool,
    },
}
