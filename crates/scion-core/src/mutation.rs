//! Native widget kinds, image sources, declarative transitions, accessibility roles,
//! event types, and the flat `MutationOp` platform diff queue.

use crate::embed::{GestureOwnership, NavigationEvent, NativeViewSlot, WebViewConfig};
use crate::id::{HandlerId, NodeId};
use crate::node::ScrollAxis;
use crate::surface::SurfaceStyle;
use crate::control::{A11yState, A11yTree, ControlStyle};
use crate::viewport::Insets;

/// Authentic OS widget primitive backed directly by UIKit on iOS and Android Views on Android.
///
/// Everything else about a kind (its views, events, properties, role and size) is its row in
/// [`crate::component`], and that page says how to add one. A variant's position is its number on the
/// wire, so a new one goes last.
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
    /// Native text input (`UITextField`, or `UITextView` when multiline / `EditText`) with two-way
    /// signal binding.
    TextInput,
    /// Native vertical or horizontal scroll container (`UIScrollView` / `ScrollView`).
    ScrollView,
    /// Virtualized list in a plain scroll container (`UIScrollView` / `ScrollView`). Scion mounts
    /// and reuses the rows itself; `UICollectionView` and `RecyclerView` are not used.
    LazyList,
    /// Raw GPU leaf surface (`CAMetalLayer` / `SurfaceView`) strictly isolated for `wgpu`.
    MetalSurface,
    /// Native image display view (`UIImageView` on iOS / `ImageView` on Android).
    Image,
    /// Native progress indicator (`UIProgressView` / Android `ProgressBar`). Indeterminate progress
    /// is a still bar on iOS.
    ProgressBar,
    /// Loading placeholder, animated by the platform without per-frame Rust work (`CAGradientLayer` on
    /// iOS, `ObjectAnimator` on Android). An empty element on the web.
    Shimmer,
    /// Sandboxed web content (`WKWebView` / `android.webkit.WebView`) restricted to an HTTPS
    /// allowlist. The web host uses a sandboxed `iframe`, which does not enforce the allowlist.
    WebView,
    /// Multi-line text editor (`UITextView` / multi-line `EditText`).
    RichTextInput,
    /// Clipping container for a native view supplied by the platform host.
    PlatformView,
    /// Native slider (`UISlider` / `SeekBar` / `<input type="range">`).
    Slider,
    /// Native on/off switch (`UISwitch` / `android.widget.Switch`).
    Switch,
    /// Native activity indicator (`UIActivityIndicatorView` / circular `ProgressBar`), always turning.
    Spinner,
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

/// Logical font weight for bundled font registration and text styling, mapped to native
/// `UIFont.Weight` / Android `Typeface` styles / CSS `font-weight`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum FontWeight {
    /// Regular / normal weight (numeric `400`).
    #[default]
    Regular,
    /// Medium weight (numeric `500`).
    Medium,
    /// Semi-bold weight (numeric `600`).
    SemiBold,
    /// Bold weight (numeric `700`).
    Bold,
}

impl FontWeight {
    /// Returns the CSS-style numeric weight (`400`, `500`, `600`, or `700`).
    #[inline]
    pub const fn to_numeric(self) -> u16 {
        match self {
            FontWeight::Regular => 400,
            FontWeight::Medium => 500,
            FontWeight::SemiBold => 600,
            FontWeight::Bold => 700,
        }
    }

    /// Maps a numeric CSS weight to the nearest [`FontWeight`] bucket.
    #[inline]
    pub const fn from_numeric(weight: u16) -> Self {
        if weight >= 700 {
            FontWeight::Bold
        } else if weight >= 600 {
            FontWeight::SemiBold
        } else if weight >= 500 {
            FontWeight::Medium
        } else {
            FontWeight::Regular
        }
    }
}

/// Converts a value into a numeric CSS font weight, letting `.font_weight(...)` accept both a
/// raw `u16` (`.font_weight(700)`) and the [`FontWeight`] enum (`.font_weight(FontWeight::Bold)`).
pub trait IntoFontWeight {
    /// Returns the numeric CSS weight (`100..=900`).
    fn into_weight(self) -> u16;
}

impl IntoFontWeight for u16 {
    #[inline]
    fn into_weight(self) -> u16 {
        self
    }
}

impl IntoFontWeight for FontWeight {
    #[inline]
    fn into_weight(self) -> u16 {
        self.to_numeric()
    }
}

/// Bundled custom font registered via [`crate::Runtime::register_font`] and emitted as
/// [`MutationOp::RegisterFont`] so `.font_family(...)` resolves to it on iOS (CoreText) and Android
/// (`Typeface`) and on the web (`FontFace`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FontAsset {
    /// Font family name referenced by `.font_family(...)`.
    pub family: String,
    /// Weight variant this font data provides.
    pub weight: FontWeight,
    /// Raw TTF/OTF font file bytes.
    pub bytes: Vec<u8>,
}

/// Native keyboard return-key action for a [`WidgetKind::TextInput`], mapped to iOS
/// `UIReturnKeyType` and Android `imeOptions`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ReturnKeyType {
    /// Finish editing (`Done` / `IME_ACTION_DONE`).
    #[default]
    Done,
    /// Advance focus to the next field (`Next` / `IME_ACTION_NEXT`).
    Next,
    /// Execute a search (`Search` / `IME_ACTION_SEARCH`).
    Search,
    /// Send / submit (`Send` / `IME_ACTION_SEND`).
    Send,
}

/// Direction of a recognized swipe gesture delivered via [`EventPayload::Swipe`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SwipeDirection {
    /// Swipe from right to left.
    Left,
    /// Swipe from left to right.
    Right,
    /// Swipe from bottom to top.
    Up,
    /// Swipe from top to bottom.
    Down,
}

/// Progress value for a [`WidgetKind::ProgressBar`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ProgressValue {
    /// Fractional progress in `0.0..=1.0`.
    Determinate(f32),
    /// Indeterminate (spinning) progress.
    #[default]
    Indeterminate,
}

/// Native haptic feedback style mapped to iOS `UIImpactFeedbackGenerator` /
/// `UINotificationFeedbackGenerator` / `UISelectionFeedbackGenerator` and Android
/// `HapticFeedbackConstants`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum HapticStyle {
    /// Light impact.
    Light,
    /// Medium impact.
    Medium,
    /// Heavy impact.
    Heavy,
    /// Selection-changed tick.
    Selection,
    /// Success notification.
    Success,
    /// Warning notification.
    Warning,
}

/// Physical spring parameters for interruptible, velocity-retaining animations.
///
/// When a running spring is retargeted or grabbed mid-flight, its instantaneous velocity is
/// preserved via [`initial_velocity`](SpringSpec::initial_velocity) instead of snapping to zero.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SpringSpec {
    /// Oscillator mass (default `1.0`).
    pub mass: f32,
    /// Spring stiffness / tension.
    pub stiffness: f32,
    /// Damping coefficient.
    pub damping: f32,
    /// Instantaneous velocity carried into the animation (points/second), preserved on retarget.
    pub initial_velocity: f32,
}

impl SpringSpec {
    /// A spring of 0.47 s, the slowest of the three that were called `snappy`.
    ///
    /// Its only consumer was `NodeBuilder::spring`, which never did anything and is deprecated. Use
    /// [`SpringConfig::snappy`](crate::SpringConfig::snappy), the engine default on every host. This
    /// goes when `spring` does.
    #[deprecated(note = "use `SpringConfig::snappy`: this spring's only consumer was the no-op `NodeBuilder::spring`")]
    pub const fn snappy() -> Self {
        Self {
            mass: 1.0,
            stiffness: 180.0,
            damping: 20.0,
            initial_velocity: 0.0,
        }
    }

    /// Returns a copy retargeted to carry `velocity` (points/second) into the next animation,
    /// so an interrupted/grabbed spring continues from its current speed rather than resetting.
    pub const fn with_velocity(mut self, velocity: f32) -> Self {
        self.initial_velocity = velocity;
        self
    }

    /// Undamped angular frequency `sqrt(stiffness / mass)` (radians/second).
    pub fn angular_frequency(&self) -> f32 {
        (self.stiffness / self.mass.max(f32::EPSILON)).sqrt()
    }

    /// Damping ratio `damping / (2 * sqrt(stiffness * mass))` (`< 1` underdamped, `1` critical).
    pub fn damping_ratio(&self) -> f32 {
        let denom = 2.0 * (self.stiffness * self.mass).max(f32::EPSILON).sqrt();
        self.damping / denom
    }
}

/// Interactive pan gesture phase delivered via [`EventPayload::Pan`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PanEvent {
    /// The pan began at touch-down past the slop threshold.
    Began,
    /// The pan moved; `dx`/`dy` are cumulative translation and `vx`/`vy` the current velocity.
    Changed {
        /// Cumulative horizontal translation in logical points.
        dx: f32,
        /// Cumulative vertical translation in logical points.
        dy: f32,
        /// Current horizontal velocity in points/second.
        vx: f32,
        /// Current vertical velocity in points/second.
        vy: f32,
    },
    /// The pan ended; `vx`/`vy` are the release velocity for momentum / spring hand-off.
    Ended {
        /// Release horizontal velocity in points/second.
        vx: f32,
        /// Release vertical velocity in points/second.
        vy: f32,
    },
}

/// Declarative OS-thread animation specification attached to [`MutationOp::SetFrame`] or
/// [`MutationOp::SetVisibility`] for transitions run by the OS.
///
/// - When `spring_damping` and `spring_response` are `Some`, drives a native spring curve
///   (`UISpringTimingParameters`) on iOS. Android approximates it with an overshoot interpolator
///   and ignores the response; the web host uses a CSS ease.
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
    /// Drawn on/off switch; say which with [`crate::A11yState::checked`]. A native one needs no role.
    Switch,
    /// Checkbox; say whether it is ticked with [`crate::A11yState::checked`].
    Checkbox,
    /// One of a group of radio buttons; say whether it is picked with [`crate::A11yState::checked`].
    Radio,
    /// Slider. Native ones have it already.
    Slider,
}

/// Native UI interaction events dispatched back into Rust.
///
/// Any node can raise the [common](Self::is_common) ones. The others belong to certain components, and
/// not every host sends each: see [`Component::raises`](crate::component::Component::raises).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum EventKind {
    /// Primary tap / press activation (`TouchUpInside` / `OnClickListener`).
    Tap,
    /// Text content edited (`EditingChanged` / `TextWatcher`).
    TextChanged,
    /// Input focus of a text field gained or lost.
    FocusChanged,
    /// Scroll offset changed. iOS sends it when scrolling settles; Android and the web send it while
    /// scrolling.
    Scroll,
    /// Keyboard return / submit action of a single-line field. In a [`WidgetKind::RichTextInput`] return
    /// starts a new line, and only a browser has another way to submit it.
    Submit,
    /// Long-press gesture recognized (`UILongPressGestureRecognizer` / `OnLongClickListener`).
    LongPress,
    /// Directional swipe. Hosts send it only for the system back gesture, not for a swipe on a view.
    Swipe,
    /// Pull-to-refresh triggered on a scroll container (`UIRefreshControl`, iOS only).
    Refresh,
    /// Interactive pan gesture delivering velocity, for a node that has `on_pan_motion` as well.
    Pan,
    /// Web view navigation (`WKNavigationDelegate` / `WebViewClient`).
    Navigation,
    /// A slider was moved (sent while it moves) or a switch flipped, by the user.
    ValueChanged,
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
    /// Direction of a recognized swipe gesture.
    Swipe(SwipeDirection),
    /// Interactive pan gesture phase with cumulative translation and velocity.
    Pan(PanEvent),
    /// Web view navigation.
    Navigation(NavigationEvent),
    /// A slider's new value, or `1.0` / `0.0` for a switch turned on or off.
    Value(f32),
}

/// Version of the `MutationOp` wire encoding shared by the mounters and reported by `DevTools`.
pub const WIRE_VERSION: u32 = 1;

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
    /// optionally animated on the OS render thread via [`TransitionSpec`]. The position is measured
    /// from the root's origin, not the parent's.
    SetFrame {
        /// Target node.
        id: NodeId,
        /// Left coordinate relative to the root in logical points.
        x: f32,
        /// Top coordinate relative to the root in logical points.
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
        /// Registered custom font family name (`None` resolves to the native system font).
        font_family: Option<String>,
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
        /// Spoken description of what activating the node does.
        hint: Option<String>,
        /// Whether the node is announced as unavailable.
        disabled: bool,
        /// Stable UI-test identifier (`accessibilityIdentifier` / Android resource-id and tag /
        /// `data-testid`), kept apart from the spoken label.
        test_id: Option<String>,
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
    /// Tells the host that a route was pushed. It carries no content: iOS and the web ignore it. Render
    /// the screen from the router's current route.
    PushRoute {
        /// Unique route path/identifier.
        route_id: String,
        /// Optional title. Android names its activity after it.
        title: Option<String>,
        /// Whether to animate the native push transition.
        animated: bool,
    },
    /// Tells the host that the top route was popped.
    PopRoute {
        /// Whether to animate the native pop transition.
        animated: bool,
    },
    /// Presents a native sheet on iOS around the node tagged `scion:sheet`, or an empty one without it.
    /// Android and the web ignore it. Use the `BottomSheet` component for a sheet on every host.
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
    /// Registers bundled custom font bytes for `.font_family(...)` on iOS (CoreText) and Android
    /// (`Typeface`). The web host ignores it.
    RegisterFont {
        /// Font family name referenced by [`SetTextStyle::font_family`](MutationOp::SetTextStyle).
        family: String,
        /// Weight variant provided by `bytes`.
        weight: FontWeight,
        /// Raw TTF/OTF font file bytes.
        bytes: Vec<u8>,
    },
    /// Sets a solid placeholder fill shown on a [`WidgetKind::Image`] while a remote URL loads
    /// or after it fails (before any fallback asset resolves). On a text field, the color of its
    /// [`MutationOp::SetPlaceholder`] hint, which iOS leaves as it is on a single-line one.
    SetImagePlaceholder {
        /// Target image or text input node.
        id: NodeId,
        /// Packed `0xRRGGBBAA` placeholder color.
        color_rgba: u32,
    },
    /// Moves native first-responder / input focus to `id`, or clears focus when `None`
    /// (`becomeFirstResponder`/`resignFirstResponder`, `requestFocus`+`InputMethodManager`,
    /// `focus`/`blur` on the web).
    SetFocus {
        /// Node to focus, or `None` to blur the currently focused node.
        id: Option<NodeId>,
    },
    /// Sets the native keyboard return-key action for a [`WidgetKind::TextInput`].
    SetReturnKeyType {
        /// Target text input node.
        id: NodeId,
        /// Return-key action (`Done`, `Next`, `Search`, `Send`).
        kind: ReturnKeyType,
    },
    /// Sets the pull-to-refresh spinner state on a `ScrollView` or `LazyList`
    /// (`UIRefreshControl.beginRefreshing/endRefreshing`, iOS only).
    SetRefreshing {
        /// Target scroll container node.
        id: NodeId,
        /// Whether the refresh spinner is active.
        refreshing: bool,
    },
    /// Presents `id` as a top-level overlay above the active router stack (Toasts, Alerts, Popovers)
    /// without z-index fighting.
    PresentOverlay {
        /// Overlay container node rendered above all base routes.
        id: NodeId,
        /// Whether tapping the backdrop dismisses the overlay.
        dismiss_on_backdrop: bool,
    },
    /// Removes the top-level overlay container `id`.
    DismissOverlay {
        /// Overlay container node to remove.
        id: NodeId,
    },
    /// GPU fast-path compositor update applied directly to the backing layer
    /// (`CALayer` `CATransform3D` + `opacity` on iOS, hardware `RenderNode` properties on Android)
    /// with **no** `taffy` layout pass, `layoutSubviews`, or `requestLayout()`.
    SetTransform {
        /// Target node.
        id: NodeId,
        /// Horizontal translation in logical points.
        translate_x: f32,
        /// Vertical translation in logical points.
        translate_y: f32,
        /// Horizontal scale factor (`1.0` = identity).
        scale_x: f32,
        /// Vertical scale factor (`1.0` = identity).
        scale_y: f32,
        /// Rotation in radians.
        rotation_rad: f32,
        /// Alpha opacity in `0.0..=1.0`.
        opacity: f32,
    },
    /// Updates a [`WidgetKind::ProgressBar`]'s value.
    SetProgress {
        /// Target progress node.
        id: NodeId,
        /// Determinate fraction or indeterminate.
        value: ProgressValue,
    },
    /// Triggers native haptic feedback.
    PerformHaptic {
        /// Feedback style.
        style: HapticStyle,
    },
    /// Sets the scroll direction of a [`WidgetKind::ScrollView`] or [`WidgetKind::LazyList`] that
    /// is not vertical. Emitted before the container is attached or gains children.
    SetScrollAxis {
        /// Target scroll container node.
        id: NodeId,
        /// Scroll direction.
        axis: ScrollAxis,
    },
    /// Loads a [`WidgetKind::WebView`] and installs its navigation policy.
    LoadWebView {
        /// Target web view node.
        id: NodeId,
        /// Starting URL and navigation policy.
        config: WebViewConfig,
    },
    /// Fills a [`WidgetKind::PlatformView`] with the native view registered for `slot`.
    BindPlatformView {
        /// Target platform view node.
        id: NodeId,
        /// Slot naming the host's view factory.
        slot: NativeViewSlot,
        /// Creation parameters for the factory (JSON by convention; empty when none).
        params: String,
        /// Who keeps a touch that begins on the native view.
        gestures: GestureOwnership,
    },
    /// Hands new parameters to the native view mounted by [`MutationOp::BindPlatformView`]
    /// (the host's update handler; the view is not recreated).
    UpdatePlatformView {
        /// Target platform view node.
        id: NodeId,
        /// New parameters (JSON by convention).
        params: String,
    },
    /// Hands the view of departed node `id` over to an exit animation, under the id `ghost`.
    ///
    /// The host keeps the view attached where it is, forgets everything else it holds for `id`
    /// (handlers above all), takes the view out of reach of touch and assistive technology, and
    /// from then on knows it as `ghost`. Later ops place, animate and destroy `ghost` like any
    /// view. No `DestroyView` follows for `id`.
    RetainGhost {
        /// The departed node.
        id: NodeId,
        /// Reserved id the view answers to from now on; never issued to a live node.
        ghost: NodeId,
    },
    /// Sets the hint an empty text field shows. Its color is [`MutationOp::SetImagePlaceholder`]'s.
    SetPlaceholder {
        /// Target text input node.
        id: NodeId,
        /// Hint text.
        text: String,
    },
    /// Insets a text view's text from its frame, which its background fills.
    SetTextInsets {
        /// Target text node.
        id: NodeId,
        /// The node's padding, resolved for this viewport and reading direction.
        insets: Insets,
    },
    /// Sets a box's shadow, gradient and rounded corners; the default takes them away.
    SetSurface {
        /// Target node.
        id: NodeId,
        /// The whole surface, replacing what was sent before.
        surface: Box<SurfaceStyle>,
    },
    /// Sets what a [`WidgetKind::Slider`], [`WidgetKind::Switch`] or [`WidgetKind::Spinner`] shows.
    SetControl {
        /// Target control node.
        id: NodeId,
        /// The whole state, replacing what was sent before.
        control: ControlStyle,
    },
    /// Sets what assistive technology says about the node's state; the default takes it back.
    SetA11yState {
        /// Target node.
        id: NodeId,
        /// The whole state, replacing what was sent before.
        state: A11yState,
    },
    /// Sets how assistive technology navigates the node and its subtree (`Auto`, `Group`, `Modal`,
    /// or `Hidden`).
    SetA11yTree {
        /// Target node.
        id: NodeId,
        /// Tree behavior, replacing what was sent before.
        tree: A11yTree,
    },
    /// Tells assistive technology that the screen has changed and that reading starts again at
    /// this node: a screen pushed, a card presented, or the screen one of those left behind.
    ///
    /// Without it a screen reader keeps its place in a tree that is no longer on screen, which is
    /// how a navigation leaves a blind user stranded. Hosts post it as the platform's own screen
    /// change (`UIAccessibilityScreenChangedNotification`, `TYPE_WINDOW_STATE_CHANGED`).
    AnnounceScreen {
        /// The node reading starts at, usually a screen's root.
        id: NodeId,
    },
}

impl MutationOp {
    /// The variant's name: what a host says it was applying when a callback came back in.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::CreateView { .. } => "CreateView",
            Self::DestroyView { .. } => "DestroyView",
            Self::AttachChild { .. } => "AttachChild",
            Self::DetachChild { .. } => "DetachChild",
            Self::SetFrame { .. } => "SetFrame",
            Self::SetContentSize { .. } => "SetContentSize",
            Self::SetText { .. } => "SetText",
            Self::SetTextStyle { .. } => "SetTextStyle",
            Self::SetBackground { .. } => "SetBackground",
            Self::SetVisibility { .. } => "SetVisibility",
            Self::BindEvent { .. } => "BindEvent",
            Self::SetImage { .. } => "SetImage",
            Self::SetAccessibility { .. } => "SetAccessibility",
            Self::BindListTemplate { .. } => "BindListTemplate",
            Self::UpdateListItem { .. } => "UpdateListItem",
            Self::PushRoute { .. } => "PushRoute",
            Self::PopRoute { .. } => "PopRoute",
            Self::PresentSheet { .. } => "PresentSheet",
            Self::DismissSheet { .. } => "DismissSheet",
            Self::RegisterFont { .. } => "RegisterFont",
            Self::SetImagePlaceholder { .. } => "SetImagePlaceholder",
            Self::SetFocus { .. } => "SetFocus",
            Self::SetReturnKeyType { .. } => "SetReturnKeyType",
            Self::SetRefreshing { .. } => "SetRefreshing",
            Self::PresentOverlay { .. } => "PresentOverlay",
            Self::DismissOverlay { .. } => "DismissOverlay",
            Self::SetTransform { .. } => "SetTransform",
            Self::SetProgress { .. } => "SetProgress",
            Self::PerformHaptic { .. } => "PerformHaptic",
            Self::SetScrollAxis { .. } => "SetScrollAxis",
            Self::LoadWebView { .. } => "LoadWebView",
            Self::BindPlatformView { .. } => "BindPlatformView",
            Self::UpdatePlatformView { .. } => "UpdatePlatformView",
            Self::RetainGhost { .. } => "RetainGhost",
            Self::SetPlaceholder { .. } => "SetPlaceholder",
            Self::SetTextInsets { .. } => "SetTextInsets",
            Self::SetSurface { .. } => "SetSurface",
            Self::SetControl { .. } => "SetControl",
            Self::SetA11yState { .. } => "SetA11yState",
            Self::SetA11yTree { .. } => "SetA11yTree",
            Self::AnnounceScreen { .. } => "AnnounceScreen",
        }
    }
}

