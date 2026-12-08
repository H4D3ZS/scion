//! Native widget kinds, event types, and the flat `MutationOp` platform diff queue.

use crate::id::{HandlerId, NodeId};

/// Authentic OS widget primitive backed directly by UIKit on iOS and Android Views on Android.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum WidgetKind {
    /// Root screen container with automatic safe-area and IME keyboard inset injection.
    Screen,
    /// General layout container (`VStack`, `HStack`, `ZStack`, `AutoGrid`, `Box`).
    View,
    /// Leaf text node measured via native OS typography (`UILabel` / `StaticLayout`).
    Text,
    /// Native tappable control (`UIButton` / `android.widget.Button`).
    Button,
    /// Native single/multiline text input (`UITextField` / `EditText`) with two-way signal binding.
    TextInput,
    /// Native vertical or horizontal scroll container (`UIScrollView` / `ScrollView`).
    ScrollView,
    /// Virtualized list (`UICollectionView` / `RecyclerView`) backed by item count + builder callback.
    LazyList,
    /// Raw GPU leaf surface (`CAMetalLayer` / `SurfaceView`) strictly isolated for `wgpu`.
    MetalSurface,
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

/// Flat frame-diff instruction emitted by `scion-core` and `scion-layout` and consumed
/// by `scion-ios` (direct `objc2` FFI) and `scion-android` (batched packed-array JNI).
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
    /// Sets the DPI-snapped frame rectangle `(x, y, width, height)` in logical points.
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
    /// Updates visibility and opacity of a native view.
    SetVisibility {
        /// Target node.
        id: NodeId,
        /// Whether the native view is hidden.
        hidden: bool,
        /// Alpha opacity in `0.0..=1.0`.
        opacity: f32,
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
}
