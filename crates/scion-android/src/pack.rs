//! Packed-array JNI wire protocol, parent-relative `FrameResolver`, viewport normalization,
//! and host-testable frame cycle for `scion-android`.
//!
//! This module is 100% safe Rust and compiles on all host platforms so every `MutationOp`
//! variant and frame-packing edge case is covered by unit tests without an Android device.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use scion_core::{
    A11yRole, A11yState, A11yTree, ContentMode, ControlStyle, Corners, Gradient, GradientShape, GradientStop, Shadow, SurfaceStyle, EventKind, EventPayload, FontWeight, Frame, HandlerId, HapticStyle,
    GestureOwnership, ImageSource, Insets, LaunchReason, MutationOp, NativeViewSlot, NavigationDecision, NavigationEvent,
    NavigationPhase, NodeId, PanEvent, ProgressValue, ReturnKeyType, Runtime, ScrollAxis,
    SwipeDirection, TransitionSpec, Viewport, WebViewConfig, WebViewError, WebViewPolicy, WidgetKind,
    node_id_from_i32_pair, node_id_to_i32_pair,
};
use scion_layout::motion::{MotionCommand, MotionKind};
use scion_layout::{LayoutEngine, TextMeasurer};

use crate::entry::FieldEntry;
use crate::native::{self, FLAG_VALUE, NativeChoice, NativeRequest};

/// Opcode tag for [`MutationOp::CreateView`].
pub const OP_CREATE_VIEW: i32 = 1;
/// Opcode tag for [`MutationOp::DestroyView`].
pub const OP_DESTROY_VIEW: i32 = 2;
/// Opcode tag for [`MutationOp::AttachChild`].
pub const OP_ATTACH_CHILD: i32 = 3;
/// Opcode tag for [`MutationOp::DetachChild`].
pub const OP_DETACH_CHILD: i32 = 4;
/// Opcode tag for [`MutationOp::SetFrame`].
pub const OP_SET_FRAME: i32 = 5;
/// Opcode tag for [`MutationOp::SetContentSize`].
pub const OP_SET_CONTENT_SIZE: i32 = 6;
/// Opcode tag for [`MutationOp::SetText`].
pub const OP_SET_TEXT: i32 = 7;
/// Opcode tag for [`MutationOp::SetTextStyle`].
pub const OP_SET_TEXT_STYLE: i32 = 8;
/// Opcode tag for [`MutationOp::SetBackground`].
pub const OP_SET_BACKGROUND: i32 = 9;
/// Opcode tag for [`MutationOp::SetVisibility`].
pub const OP_SET_VISIBILITY: i32 = 10;
/// Opcode tag for [`MutationOp::BindEvent`].
pub const OP_BIND_EVENT: i32 = 11;
/// Opcode tag for [`MutationOp::SetImage`].
pub const OP_SET_IMAGE: i32 = 12;
/// Opcode tag for [`MutationOp::SetAccessibility`].
pub const OP_SET_ACCESSIBILITY: i32 = 13;
/// Opcode tag for [`MutationOp::BindListTemplate`].
pub const OP_BIND_LIST_TEMPLATE: i32 = 14;
/// Opcode tag for [`MutationOp::UpdateListItem`].
pub const OP_UPDATE_LIST_ITEM: i32 = 15;
/// Opcode tag for [`MutationOp::PushRoute`].
pub const OP_PUSH_ROUTE: i32 = 16;
/// Opcode tag for [`MutationOp::PopRoute`].
pub const OP_POP_ROUTE: i32 = 17;
/// Opcode tag for [`MutationOp::PresentSheet`].
pub const OP_PRESENT_SHEET: i32 = 18;
/// Opcode tag for [`MutationOp::DismissSheet`].
pub const OP_DISMISS_SHEET: i32 = 19;
/// Opcode tag for [`MutationOp::RegisterFont`].
pub const OP_REGISTER_FONT: i32 = 20;
/// Opcode tag for [`MutationOp::SetImagePlaceholder`].
pub const OP_SET_IMAGE_PLACEHOLDER: i32 = 21;
/// Opcode tag for [`MutationOp::SetFocus`].
pub const OP_SET_FOCUS: i32 = 22;
/// Opcode tag for [`MutationOp::SetReturnKeyType`].
pub const OP_SET_RETURN_KEY_TYPE: i32 = 23;
/// Opcode tag for [`MutationOp::SetRefreshing`].
pub const OP_SET_REFRESHING: i32 = 24;
/// Opcode tag for [`MutationOp::PresentOverlay`].
pub const OP_PRESENT_OVERLAY: i32 = 25;
/// Opcode tag for [`MutationOp::DismissOverlay`].
pub const OP_DISMISS_OVERLAY: i32 = 26;
/// Opcode tag for [`MutationOp::SetTransform`].
pub const OP_SET_TRANSFORM: i32 = 27;
/// Opcode tag for [`MutationOp::SetProgress`].
pub const OP_SET_PROGRESS: i32 = 28;
/// Opcode tag for [`MutationOp::PerformHaptic`].
pub const OP_PERFORM_HAPTIC: i32 = 29;
/// Opcode tag for [`MutationOp::SetScrollAxis`].
pub const OP_SET_SCROLL_AXIS: i32 = 30;
/// Opcode tag for [`MutationOp::LoadWebView`].
pub const OP_LOAD_WEB_VIEW: i32 = 31;
/// Opcode tag for [`MutationOp::BindPlatformView`].
pub const OP_BIND_PLATFORM_VIEW: i32 = 32;
/// Opcode tag for [`MutationOp::UpdatePlatformView`].
pub const OP_UPDATE_PLATFORM_VIEW: i32 = 33;
/// Opcode tag for [`MutationOp::RetainGhost`].
pub const OP_RETAIN_GHOST: i32 = 34;
/// Opcode tag for [`MutationOp::SetPlaceholder`].
pub const OP_SET_PLACEHOLDER: i32 = 35;
/// Opcode tag for [`MutationOp::SetTextInsets`].
pub const OP_SET_TEXT_INSETS: i32 = 36;
/// Opcode tag for [`MutationOp::SetSurface`].
pub const OP_SET_SURFACE: i32 = 37;
/// Opcode tag for [`MutationOp::SetControl`].
pub const OP_SET_CONTROL: i32 = 38;
/// Opcode tag for [`MutationOp::SetA11yState`].
pub const OP_SET_A11Y_STATE: i32 = 39;
/// Opcode tag for [`MutationOp::SetA11yTree`].
pub const OP_SET_A11Y_TREE: i32 = 40;
/// Opcode tag for [`MutationOp::AnnounceScreen`].
pub const OP_ANNOUNCE_SCREEN: i32 = 41;
/// Opcode tag for a `scion_layout::motion::MotionCommand` (kinetic motion, not a `MutationOp`).
///
/// Non-mutation records live at `64+` so every `MutationOp` opcode (`1..=63`) stays strictly
/// ordered and collision-free as the core protocol grows.
///
/// Layout: `[OP_MOTION, hi, lo, kind, haptic_or_-1, aux_hi, aux_lo, aux2_hi, aux2_lo]` +
/// [`MOTION_FLOATS`] floats. Kinds: 1 pop, 2 roll-text, 3 shake, 4 pulse, 5 stop-pulse,
/// 6 animate, 7 entrance, 8 attach-swipe-row, 9 attach-parallax, 10 gradient-fill,
/// 11 vector-path (`aux_hi` = point count; `2 * count` extra floats follow), 12 arc,
/// 13 shader (`aux` = colors 0/1, `aux2` = color 2 + preset code; floats = speed, intensity),
/// 14 hero morph (`aux` = source node; floats = spring response, damping ratio),
/// 15 touch feedback (`aux` = style code, color), 16 rubber band (`aux_hi` = horizontal;
/// floats = limit, response, damping), 17 predictive back, 18 anchor (`aux` = anchor; float = gap),
/// 19 scroll-to, 20 end back gesture, 21 scroll-to-x, 22 card dismiss gesture (iOS only), 23 page out of a card (`aux` = card,
/// `aux2` = the picture both show; floats = response, damping), 24 the way back.
pub const OP_MOTION: i32 = 64;
/// Fixed float payload width of an [`OP_MOTION`] record.
pub const MOTION_FLOATS: usize = 7;
/// Opcode tag for a node's semantic `tag` (`NodeBuilder::tag`), which no `MutationOp` carries: the
/// iOS mounter reads it off the arena, and Java cannot.
///
/// Layout: `[OP_SET_TAG, hi, lo, string index]`, right after the node's [`OP_CREATE_VIEW`], so the
/// view is what its tag asks for before anything styles, frames or attaches it. Only the
/// [`HOST_TAGS`] are sent. A tag never changes under a mounted view: a rebuild that moves one
/// replaces the tree.
pub const OP_SET_TAG: i32 = 65;

/// Opcode tag for what a `scion:native:*` node shows, once it is mounted and each time that changes.
/// See [`NativeRequest`] for the layout. Four floats follow when it has a value.
pub const OP_NATIVE: i32 = 66;

/// Opcode tag for what is typed in a text field ([`FieldEntry`]), after the frame that made or styled it.
///
/// Layout: `[OP_ENTRY, hi, lo, input type, 1 for a secret, string index of the autofill hint or -1]`.
pub const OP_ENTRY: i32 = 67;

/// The tags the Android mounter acts on. The rest stay in Rust: layout reads `scion:safe-*`,
/// `scion:grid-cols=` and `scion:above-bar`, the core reads `scion:route:` and `scion:hook`, and the
/// others are names for inspection. `scion:live-scroll` needs nothing here, because Android reports
/// every scroll tick of every container; `scion:sheet` has no native sheet to go in.
pub const HOST_TAGS: [&str; 8] = [
    "scion:glass",
    "scion:glass:clear",
    "scion:glass:thin",
    "scion:glass:thick",
    "scion:paged",
    "scion:clip",
    "scion:scroll-reset",
    "scion:native:search",
];

/// Three flat primitive buffers representing an entire frame's [`MutationOp`] delta,
/// flushed across the Android JNI boundary in a single `applyBatch(int[], float[], String[])` call.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackedBatch {
    /// Flat integer command stream (opcode tags, generational `NodeId` high/low pairs,
    /// `HandlerId` high/low pairs, RGBA colors, widget/event/role codes, transition tags,
    /// and string table indices).
    pub opcodes: Vec<i32>,
    /// Flat float payload stream (`x`, `y`, `width`, `height`, `font_size`, `corner_radius`,
    /// `border_width`, `opacity`, spring parameters, and sheet detents).
    pub floats: Vec<f32>,
    /// Deduplicated UTF-8 string table referenced by index in [`Self::opcodes`].
    pub strings: Vec<String>,
    /// Binary blob table (e.g., `RegisterFont` TTF/OTF bytes) referenced by index in
    /// [`Self::opcodes`]; flushed to Android as a `byte[][]` alongside the primitive buffers.
    pub blobs: Vec<Vec<u8>>,
    /// Pictures an op brought with it, each with its slot in [`Self::strings`], which is empty. Java reads such a picture as
    /// base64, and gets it once: it is only written that way when [`StringInterner`] has not sent it before.
    pub pictures: Vec<(usize, Vec<u8>)>,
}

impl PackedBatch {
    /// Returns `true` when no mutation operations were encoded in this batch.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.opcodes.is_empty()
    }

    /// The picture that stands in `slot` of [`Self::strings`].
    #[must_use]
    pub fn picture(&self, slot: usize) -> Option<&[u8]> {
        // They are added as their slots are, in order.
        self.pictures.binary_search_by_key(&slot, |(at, _)| *at).ok().map(|at| self.pictures[at].1.as_slice())
    }
}

/// Errors returned when decoding a malformed [`PackedBatch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackError {
    /// Opcode stream ended unexpectedly before all arguments were read.
    UnexpectedEndOfOpcodes,
    /// Float stream ended unexpectedly before all float operands were read.
    UnexpectedEndOfFloats,
    /// Unknown opcode tag encountered.
    UnknownOpcode(i32),
    /// Unknown [`WidgetKind`] discriminant encountered.
    UnknownWidgetKind(i32),
    /// Unknown [`EventKind`] discriminant encountered.
    UnknownEventKind(i32),
    /// Unknown [`ContentMode`] or [`ImageSource`] discriminant encountered.
    UnknownImageCode(i32),
    /// Unknown [`A11yRole`] discriminant encountered.
    UnknownA11yRole(i32),
    /// Unknown transition encoding mode.
    UnknownTransitionMode(i32),
    /// String table index out of bounds.
    InvalidStringIndex(i32),
    /// Invalid base64 payload in an encoded [`ImageSource::Bytes`].
    InvalidBase64Payload,
    /// Unknown [`FontWeight`] discriminant encountered.
    UnknownFontWeight(i32),
    /// Unknown [`ReturnKeyType`] discriminant encountered.
    UnknownReturnKeyType(i32),
    /// Blob table index out of bounds.
    InvalidBlobIndex(i32),
    /// Unknown [`HapticStyle`] discriminant encountered.
    UnknownHapticStyle(i32),
    /// Unknown [`ProgressValue`] discriminant encountered.
    UnknownProgressValue(i32),
    /// A length/count prefix was negative or otherwise invalid for an array field.
    InvalidLength(i32),
    /// Unknown [`ScrollAxis`] discriminant encountered.
    UnknownScrollAxis(i32),
    /// A web view's URL or host allowlist failed validation.
    InvalidWebView,
}

/// Encodes a [`WidgetKind`] into its compact wire `i32` code.
#[inline]
pub const fn widget_kind_to_code(kind: WidgetKind) -> i32 {
    kind.code() as i32
}

/// Decodes a wire `i32` code back into a [`WidgetKind`].
#[inline]
pub const fn code_to_widget_kind(code: i32) -> Result<WidgetKind, PackError> {
    if code >= 0
        && code <= u8::MAX as i32
        && let Some(kind) = WidgetKind::from_code(code as u8)
    {
        return Ok(kind);
    }
    Err(PackError::UnknownWidgetKind(code))
}

/// Encodes an [`EventKind`] into its compact wire `i32` code.
#[inline]
pub const fn event_kind_to_code(event: EventKind) -> i32 {
    match event {
        EventKind::Tap => 0,
        EventKind::TextChanged => 1,
        EventKind::FocusChanged => 2,
        EventKind::Scroll => 3,
        EventKind::Submit => 4,
        EventKind::LongPress => 5,
        EventKind::Swipe => 6,
        EventKind::Refresh => 7,
        EventKind::Pan => 8,
        EventKind::Navigation => 9,
        EventKind::ValueChanged => 10,
    }
}

/// Decodes a wire `i32` code back into an [`EventKind`].
#[inline]
pub const fn code_to_event_kind(code: i32) -> Result<EventKind, PackError> {
    match code {
        0 => Ok(EventKind::Tap),
        1 => Ok(EventKind::TextChanged),
        2 => Ok(EventKind::FocusChanged),
        3 => Ok(EventKind::Scroll),
        4 => Ok(EventKind::Submit),
        5 => Ok(EventKind::LongPress),
        6 => Ok(EventKind::Swipe),
        7 => Ok(EventKind::Refresh),
        8 => Ok(EventKind::Pan),
        9 => Ok(EventKind::Navigation),
        10 => Ok(EventKind::ValueChanged),
        other => Err(PackError::UnknownEventKind(other)),
    }
}

/// Encodes a [`ContentMode`] into its wire `i32` code.
#[inline]
pub const fn content_mode_to_code(mode: ContentMode) -> i32 {
    match mode {
        ContentMode::Cover => 0,
        ContentMode::Contain => 1,
        ContentMode::Fill => 2,
    }
}

/// Decodes a wire `i32` code back into a [`ContentMode`].
#[inline]
pub const fn code_to_content_mode(code: i32) -> Result<ContentMode, PackError> {
    match code {
        0 => Ok(ContentMode::Cover),
        1 => Ok(ContentMode::Contain),
        2 => Ok(ContentMode::Fill),
        other => Err(PackError::UnknownImageCode(other)),
    }
}

/// Encodes an [`A11yRole`] into its wire `i32` code.
#[inline]
pub const fn a11y_role_to_code(role: A11yRole) -> i32 {
    match role {
        A11yRole::None => 0,
        A11yRole::Button => 1,
        A11yRole::Header => 2,
        A11yRole::Text => 3,
        A11yRole::Image => 4,
        A11yRole::Input => 5,
        A11yRole::Link => 6,
        A11yRole::Tab => 7,
        A11yRole::List => 8,
        A11yRole::Alert => 9,
        A11yRole::Switch => 10,
        A11yRole::Checkbox => 11,
        A11yRole::Radio => 12,
        A11yRole::Slider => 13,
    }
}

/// Decodes a wire `i32` code back into an [`A11yRole`].
#[inline]
pub const fn code_to_a11y_role(code: i32) -> Result<A11yRole, PackError> {
    match code {
        0 => Ok(A11yRole::None),
        1 => Ok(A11yRole::Button),
        2 => Ok(A11yRole::Header),
        3 => Ok(A11yRole::Text),
        4 => Ok(A11yRole::Image),
        5 => Ok(A11yRole::Input),
        6 => Ok(A11yRole::Link),
        7 => Ok(A11yRole::Tab),
        8 => Ok(A11yRole::List),
        9 => Ok(A11yRole::Alert),
        10 => Ok(A11yRole::Switch),
        11 => Ok(A11yRole::Checkbox),
        12 => Ok(A11yRole::Radio),
        13 => Ok(A11yRole::Slider),
        other => Err(PackError::UnknownA11yRole(other)),
    }
}

/// Splits a 64-bit [`HandlerId`] into `(high, low)` 32-bit signed integers.
#[inline]
pub const fn handler_id_to_i32_pair(id: HandlerId) -> (i32, i32) {
    let hi = (id >> 32) as u32 as i32;
    let lo = (id & 0xFFFF_FFFF) as u32 as i32;
    (hi, lo)
}

/// Reconstructs a 64-bit [`HandlerId`] from `(high, low)` 32-bit signed integers.
#[inline]
pub const fn handler_id_from_i32_pair(hi: i32, lo: i32) -> HandlerId {
    ((hi as u32 as u64) << 32) | (lo as u32 as u64)
}

/// Converts Scion's `0xRRGGBBAA` color to Android's `0xAARRGGBB` `ColorInt` (`i32`).
#[inline]
pub const fn rgba_to_android_argb(rgba: u32) -> i32 {
    let argb = ((rgba & 0xFF) << 24) | (rgba >> 8);
    argb as i32
}

/// Converts Android's `0xAARRGGBB` `ColorInt` back to Scion's `0xRRGGBBAA` `u32`.
#[inline]
pub const fn android_argb_to_rgba(argb: i32) -> u32 {
    let raw = argb as u32;
    raw.rotate_left(8)
}

/// Packs a slice of [`MutationOp`]s verbatim into a [`PackedBatch`] without transforming
/// coordinates, deduplicating UTF-8 strings into `strings`.
pub fn pack_raw(ops: &[MutationOp]) -> PackedBatch {
    pack_tagged(ops, |_| None)
}

/// [`pack_raw`], with an [`OP_SET_TAG`] record behind each created view that has a host tag.
fn pack_tagged<'a>(ops: &[MutationOp], tag_of: impl Fn(NodeId) -> Option<&'a str>) -> PackedBatch {
    let mut batch = PackedBatch::default();
    let mut string_index: HashMap<String, i32> = HashMap::new();

    for op in ops {
        encode_op(op, &mut batch, &mut string_index);
        if let MutationOp::CreateView { id, .. } = op
            && let Some(tag) = tag_of(*id).filter(|tag| HOST_TAGS.contains(tag))
        {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let tag = intern_string(tag, &mut batch, &mut string_index);
            batch.opcodes.extend_from_slice(&[OP_SET_TAG, hi, lo, tag]);
        }
    }

    batch
}

fn intern_string(
    text: &str,
    batch: &mut PackedBatch,
    table: &mut HashMap<String, i32>,
) -> i32 {
    if let Some(&idx) = table.get(text) {
        return idx;
    }
    let idx = batch.strings.len() as i32;
    let owned = text.to_owned();
    batch.strings.push(owned.clone());
    table.insert(owned, idx);
    idx
}

/// The slot of a picture, which two cells of a frame that show the same one share.
fn intern_picture(bytes: &[u8], batch: &mut PackedBatch) -> i32 {
    if let Some((slot, _)) = batch.pictures.iter().find(|(_, known)| known == bytes) {
        return *slot as i32;
    }
    let slot = batch.strings.len();
    batch.strings.push(String::new());
    batch.pictures.push((slot, bytes.to_vec()));
    slot as i32
}

/// Interns an optional string, returning `-1` for `None` or the string-table index otherwise.
fn intern_opt_string(
    text: Option<&str>,
    batch: &mut PackedBatch,
    table: &mut HashMap<String, i32>,
) -> i32 {
    match text {
        Some(t) => intern_string(t, batch, table),
        None => -1,
    }
}

/// Appends a binary blob to the batch's blob table and returns its index.
fn intern_blob(bytes: &[u8], batch: &mut PackedBatch) -> i32 {
    let idx = batch.blobs.len() as i32;
    batch.blobs.push(bytes.to_vec());
    idx
}

/// Encodes a [`FontWeight`] into its compact wire `i32` code.
#[inline]
pub const fn font_weight_to_code(weight: FontWeight) -> i32 {
    match weight {
        FontWeight::Regular => 0,
        FontWeight::Medium => 1,
        FontWeight::SemiBold => 2,
        FontWeight::Bold => 3,
    }
}

/// Decodes a wire `i32` code back into a [`FontWeight`].
#[inline]
pub const fn code_to_font_weight(code: i32) -> Result<FontWeight, PackError> {
    match code {
        0 => Ok(FontWeight::Regular),
        1 => Ok(FontWeight::Medium),
        2 => Ok(FontWeight::SemiBold),
        3 => Ok(FontWeight::Bold),
        other => Err(PackError::UnknownFontWeight(other)),
    }
}

/// Encodes a [`HapticStyle`] into its compact wire `i32` code.
#[inline]
pub const fn haptic_style_to_code(style: HapticStyle) -> i32 {
    match style {
        HapticStyle::Light => 0,
        HapticStyle::Medium => 1,
        HapticStyle::Heavy => 2,
        HapticStyle::Selection => 3,
        HapticStyle::Success => 4,
        HapticStyle::Warning => 5,
    }
}

/// Decodes a wire `i32` code back into a [`HapticStyle`].
#[inline]
pub const fn code_to_haptic_style(code: i32) -> Result<HapticStyle, PackError> {
    match code {
        0 => Ok(HapticStyle::Light),
        1 => Ok(HapticStyle::Medium),
        2 => Ok(HapticStyle::Heavy),
        3 => Ok(HapticStyle::Selection),
        4 => Ok(HapticStyle::Success),
        5 => Ok(HapticStyle::Warning),
        other => Err(PackError::UnknownHapticStyle(other)),
    }
}

/// Encodes a [`ReturnKeyType`] into its compact wire `i32` code.
#[inline]
pub const fn return_key_type_to_code(kind: ReturnKeyType) -> i32 {
    match kind {
        ReturnKeyType::Done => 0,
        ReturnKeyType::Next => 1,
        ReturnKeyType::Search => 2,
        ReturnKeyType::Send => 3,
    }
}

/// Decodes a wire `i32` code back into a [`ReturnKeyType`].
#[inline]
pub const fn code_to_return_key_type(code: i32) -> Result<ReturnKeyType, PackError> {
    match code {
        0 => Ok(ReturnKeyType::Done),
        1 => Ok(ReturnKeyType::Next),
        2 => Ok(ReturnKeyType::Search),
        3 => Ok(ReturnKeyType::Send),
        other => Err(PackError::UnknownReturnKeyType(other)),
    }
}

/// Swipe wire code for [`SwipeDirection::Left`] delivered by the Android gesture detector.
pub const SWIPE_LEFT: i32 = 0;
/// Swipe wire code for [`SwipeDirection::Right`].
pub const SWIPE_RIGHT: i32 = 1;
/// Swipe wire code for [`SwipeDirection::Up`].
pub const SWIPE_UP: i32 = 2;
/// Swipe wire code for [`SwipeDirection::Down`].
pub const SWIPE_DOWN: i32 = 3;

/// Encodes a [`SwipeDirection`] into its compact wire `i32` code.
#[inline]
pub const fn swipe_direction_to_code(dir: SwipeDirection) -> i32 {
    match dir {
        SwipeDirection::Left => SWIPE_LEFT,
        SwipeDirection::Right => SWIPE_RIGHT,
        SwipeDirection::Up => SWIPE_UP,
        SwipeDirection::Down => SWIPE_DOWN,
    }
}

/// Decodes a swipe wire `i32` code from the Android gesture detector into a [`SwipeDirection`],
/// saturating any out-of-range code to [`SwipeDirection::Left`] (gesture codes originate in our
/// own trusted Kotlin runner, so a malformed value is clamped rather than surfaced as an error).
#[inline]
pub const fn swipe_direction_from_code(code: i32) -> SwipeDirection {
    match code {
        SWIPE_RIGHT => SwipeDirection::Right,
        SWIPE_UP => SwipeDirection::Up,
        SWIPE_DOWN => SwipeDirection::Down,
        _ => SwipeDirection::Left,
    }
}

/// Pan wire phase for [`PanEvent::Began`] delivered by the Android touch tracker.
pub const PAN_BEGAN: i32 = 0;
/// Pan wire phase for [`PanEvent::Changed`].
pub const PAN_CHANGED: i32 = 1;
/// Pan wire phase for [`PanEvent::Ended`].
pub const PAN_ENDED: i32 = 2;

/// Reconstructs a [`PanEvent`] from the Android touch tracker's wire form: a phase code plus the
/// cumulative translation (`dx`, `dy`) and current/release velocity (`vx`, `vy`) in logical points.
/// `Began`/`Ended` ignore the translation operands; an unknown phase is treated as `Changed`.
#[inline]
pub const fn pan_event_from_wire(phase: i32, dx: f32, dy: f32, vx: f32, vy: f32) -> PanEvent {
    match phase {
        PAN_BEGAN => PanEvent::Began,
        PAN_ENDED => PanEvent::Ended { vx, vy },
        _ => PanEvent::Changed { dx, dy, vx, vy },
    }
}

/// Encodes a [`ScrollAxis`] into its compact wire `i32` code.
#[inline]
pub const fn scroll_axis_to_code(axis: ScrollAxis) -> i32 {
    match axis {
        ScrollAxis::Vertical => 0,
        ScrollAxis::Horizontal => 1,
        ScrollAxis::Both => 2,
    }
}

/// Decodes a wire `i32` code back into a [`ScrollAxis`].
#[inline]
pub const fn code_to_scroll_axis(code: i32) -> Result<ScrollAxis, PackError> {
    match code {
        0 => Ok(ScrollAxis::Vertical),
        1 => Ok(ScrollAxis::Horizontal),
        2 => Ok(ScrollAxis::Both),
        other => Err(PackError::UnknownScrollAxis(other)),
    }
}

/// Rebuilds a [`NavigationEvent`] from `ScionActivity`'s wire form. An unknown phase is treated as
/// [`NavigationPhase::Failed`], so the app never mistakes it for a completed navigation.
pub fn navigation_event_from_wire(phase: i32, url: String) -> NavigationEvent {
    let phase = match phase {
        0 => NavigationPhase::Started,
        1 => NavigationPhase::Finished,
        3 => NavigationPhase::Blocked,
        4 => NavigationPhase::Callback,
        _ => NavigationPhase::Failed,
    };
    NavigationEvent { phase, url }
}

fn encode_transition(transition: Option<TransitionSpec>, batch: &mut PackedBatch) {
    match transition {
        None => {
            batch.opcodes.extend_from_slice(&[0, 0]);
        }
        Some(TransitionSpec {
            duration_ms,
            spring_damping: Some(damping),
            spring_response: Some(response),
        }) => {
            batch.opcodes.extend_from_slice(&[2, duration_ms as i32]);
            batch.floats.extend_from_slice(&[damping, response]);
        }
        Some(TransitionSpec {
            duration_ms,
            spring_damping,
            spring_response,
        }) => {
            if spring_damping.is_some() || spring_response.is_some() {
                batch.opcodes.extend_from_slice(&[2, duration_ms as i32]);
                batch.floats.extend_from_slice(&[
                    spring_damping.unwrap_or(0.85),
                    spring_response.unwrap_or(0.35),
                ]);
            } else {
                batch.opcodes.extend_from_slice(&[1, duration_ms as i32]);
            }
        }
    }
}

fn encode_op(
    op: &MutationOp,
    batch: &mut PackedBatch,
    string_table: &mut HashMap<String, i32>,
) {
    match op {
        MutationOp::CreateView { id, kind } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch
                .opcodes
                .extend_from_slice(&[OP_CREATE_VIEW, hi, lo, widget_kind_to_code(*kind)]);
        }
        MutationOp::DestroyView { id } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[OP_DESTROY_VIEW, hi, lo]);
        }
        MutationOp::AttachChild {
            parent,
            child,
            index,
        } => {
            let (phi, plo) = node_id_to_i32_pair(*parent);
            let (chi, clo) = node_id_to_i32_pair(*child);
            batch
                .opcodes
                .extend_from_slice(&[OP_ATTACH_CHILD, phi, plo, chi, clo, *index as i32]);
        }
        MutationOp::DetachChild { parent, child } => {
            let (phi, plo) = node_id_to_i32_pair(*parent);
            let (chi, clo) = node_id_to_i32_pair(*child);
            batch
                .opcodes
                .extend_from_slice(&[OP_DETACH_CHILD, phi, plo, chi, clo]);
        }
        MutationOp::SetFrame {
            id,
            x,
            y,
            width,
            height,
            transition,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[OP_SET_FRAME, hi, lo]);
            batch.floats.extend_from_slice(&[*x, *y, *width, *height]);
            encode_transition(*transition, batch);
        }
        MutationOp::SetContentSize { id, width, height } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch
                .opcodes
                .extend_from_slice(&[OP_SET_CONTENT_SIZE, hi, lo]);
            batch.floats.extend_from_slice(&[*width, *height]);
        }
        MutationOp::SetText { id, text } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let sidx = intern_string(text.as_str(), batch, string_table);
            batch
                .opcodes
                .extend_from_slice(&[OP_SET_TEXT, hi, lo, sidx]);
        }
        MutationOp::SetTextStyle {
            id,
            font_size,
            weight,
            color_rgba,
            font_family,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let family_idx = intern_opt_string(font_family.as_deref(), batch, string_table);
            batch.opcodes.extend_from_slice(&[
                OP_SET_TEXT_STYLE,
                hi,
                lo,
                *weight as i32,
                *color_rgba as i32,
                family_idx,
            ]);
            batch.floats.push(*font_size);
        }
        MutationOp::SetBackground {
            id,
            color_rgba,
            corner_radius,
            border_width,
            border_rgba,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[
                OP_SET_BACKGROUND,
                hi,
                lo,
                *color_rgba as i32,
                *border_rgba as i32,
            ]);
            batch
                .floats
                .extend_from_slice(&[*corner_radius, *border_width]);
        }
        MutationOp::SetVisibility {
            id,
            hidden,
            opacity,
            transition,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[
                OP_SET_VISIBILITY,
                hi,
                lo,
                if *hidden { 1 } else { 0 },
            ]);
            batch.floats.push(*opacity);
            encode_transition(*transition, batch);
        }
        MutationOp::BindEvent {
            id,
            event,
            handler_id,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let (hhi, hlo) = handler_id_to_i32_pair(*handler_id);
            batch.opcodes.extend_from_slice(&[
                OP_BIND_EVENT,
                hi,
                lo,
                event_kind_to_code(*event),
                hhi,
                hlo,
            ]);
        }
        MutationOp::SetImage {
            id,
            source,
            content_mode,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let (src_kind, sidx) = match source {
                ImageSource::Bytes(bytes) => (0, intern_picture(bytes, batch)),
                ImageSource::Asset(name) => (1, intern_string(name, batch, string_table)),
                ImageSource::Url(url) => (2, intern_string(url, batch, string_table)),
            };
            batch.opcodes.extend_from_slice(&[
                OP_SET_IMAGE,
                hi,
                lo,
                src_kind,
                sidx,
                content_mode_to_code(*content_mode),
            ]);
        }
        MutationOp::SetAccessibility {
            id,
            label,
            role,
            hint,
            disabled,
            test_id,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let label_idx = intern_opt_string(label.as_deref(), batch, string_table);
            let hint_idx = intern_opt_string(hint.as_deref(), batch, string_table);
            let test_idx = intern_opt_string(test_id.as_deref(), batch, string_table);
            batch.opcodes.extend_from_slice(&[
                OP_SET_ACCESSIBILITY,
                hi,
                lo,
                label_idx,
                a11y_role_to_code(*role),
                hint_idx,
                i32::from(*disabled),
                test_idx,
            ]);
        }
        MutationOp::BindListTemplate {
            id,
            template_id,
            item_count,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[
                OP_BIND_LIST_TEMPLATE,
                hi,
                lo,
                *template_id as i32,
                *item_count as i32,
            ]);
        }
        MutationOp::UpdateListItem {
            id,
            template_id,
            slot_index,
            item_index,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[
                OP_UPDATE_LIST_ITEM,
                hi,
                lo,
                *template_id as i32,
                *slot_index as i32,
                *item_index as i32,
            ]);
        }
        MutationOp::PushRoute {
            route_id,
            title,
            animated,
        } => {
            let route_idx = intern_string(route_id, batch, string_table);
            let (has_title, title_idx) = match title {
                Some(t) => (1, intern_string(t, batch, string_table)),
                None => (0, -1),
            };
            batch.opcodes.extend_from_slice(&[
                OP_PUSH_ROUTE,
                route_idx,
                has_title,
                title_idx,
                if *animated { 1 } else { 0 },
            ]);
        }
        MutationOp::PopRoute { animated } => {
            batch
                .opcodes
                .extend_from_slice(&[OP_POP_ROUTE, if *animated { 1 } else { 0 }]);
        }
        MutationOp::PresentSheet {
            sheet_id,
            detents,
            animated,
        } => {
            let sheet_idx = intern_string(sheet_id, batch, string_table);
            batch.opcodes.extend_from_slice(&[
                OP_PRESENT_SHEET,
                sheet_idx,
                if *animated { 1 } else { 0 },
                detents.len() as i32,
            ]);
            batch.floats.extend_from_slice(detents);
        }
        MutationOp::DismissSheet { animated } => {
            batch
                .opcodes
                .extend_from_slice(&[OP_DISMISS_SHEET, if *animated { 1 } else { 0 }]);
        }
        MutationOp::RegisterFont {
            family,
            weight,
            bytes,
        } => {
            let family_idx = intern_string(family.as_str(), batch, string_table);
            let blob_idx = intern_blob(bytes, batch);
            batch.opcodes.extend_from_slice(&[
                OP_REGISTER_FONT,
                family_idx,
                font_weight_to_code(*weight),
                blob_idx,
            ]);
        }
        MutationOp::SetImagePlaceholder { id, color_rgba } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch
                .opcodes
                .extend_from_slice(&[OP_SET_IMAGE_PLACEHOLDER, hi, lo, *color_rgba as i32]);
        }
        MutationOp::SetFocus { id } => match id {
            Some(node) => {
                let (hi, lo) = node_id_to_i32_pair(*node);
                batch.opcodes.extend_from_slice(&[OP_SET_FOCUS, 1, hi, lo]);
            }
            None => {
                batch.opcodes.extend_from_slice(&[OP_SET_FOCUS, 0, 0, 0]);
            }
        },
        MutationOp::SetReturnKeyType { id, kind } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[
                OP_SET_RETURN_KEY_TYPE,
                hi,
                lo,
                return_key_type_to_code(*kind),
            ]);
        }
        MutationOp::SetRefreshing { id, refreshing } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[
                OP_SET_REFRESHING,
                hi,
                lo,
                if *refreshing { 1 } else { 0 },
            ]);
        }
        MutationOp::PresentOverlay {
            id,
            dismiss_on_backdrop,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[
                OP_PRESENT_OVERLAY,
                hi,
                lo,
                if *dismiss_on_backdrop { 1 } else { 0 },
            ]);
        }
        MutationOp::DismissOverlay { id } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch
                .opcodes
                .extend_from_slice(&[OP_DISMISS_OVERLAY, hi, lo]);
        }
        MutationOp::SetTransform {
            id,
            translate_x,
            translate_y,
            scale_x,
            scale_y,
            rotation_rad,
            opacity,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[OP_SET_TRANSFORM, hi, lo]);
            batch.floats.extend_from_slice(&[
                *translate_x,
                *translate_y,
                *scale_x,
                *scale_y,
                *rotation_rad,
                *opacity,
            ]);
        }
        MutationOp::SetProgress { id, value } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            match value {
                ProgressValue::Determinate(fraction) => {
                    batch.opcodes.extend_from_slice(&[OP_SET_PROGRESS, hi, lo, 0]);
                    batch.floats.push(*fraction);
                }
                ProgressValue::Indeterminate => {
                    batch.opcodes.extend_from_slice(&[OP_SET_PROGRESS, hi, lo, 1]);
                }
            }
        }
        MutationOp::PerformHaptic { style } => {
            batch
                .opcodes
                .extend_from_slice(&[OP_PERFORM_HAPTIC, haptic_style_to_code(*style)]);
        }
        MutationOp::SetScrollAxis { id, axis } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch
                .opcodes
                .extend_from_slice(&[OP_SET_SCROLL_AXIS, hi, lo, scroll_axis_to_code(*axis)]);
        }
        MutationOp::LoadWebView { id, config } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let url = intern_string(config.url(), batch, string_table);
            batch.opcodes.extend_from_slice(&[OP_LOAD_WEB_VIEW, hi, lo, url]);
            for list in [config.policy().allowed_hosts(), config.policy().callbacks()] {
                batch.opcodes.push(list.len() as i32);
                for item in list {
                    let idx = intern_string(item, batch, string_table);
                    batch.opcodes.push(idx);
                }
            }
        }
        MutationOp::BindPlatformView { id, slot, params, gestures } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let slot = intern_string(slot.name(), batch, string_table);
            let params = intern_string(params, batch, string_table);
            batch
                .opcodes
                .extend_from_slice(&[OP_BIND_PLATFORM_VIEW, hi, lo, slot, params, gestures.code()]);
        }
        MutationOp::UpdatePlatformView { id, params } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let params = intern_string(params, batch, string_table);
            batch
                .opcodes
                .extend_from_slice(&[OP_UPDATE_PLATFORM_VIEW, hi, lo, params]);
        }
        MutationOp::RetainGhost { id, ghost } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let (ghi, glo) = node_id_to_i32_pair(*ghost);
            batch.opcodes.extend_from_slice(&[OP_RETAIN_GHOST, hi, lo, ghi, glo]);
        }
        MutationOp::SetPlaceholder { id, text } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let text_idx = intern_string(text, batch, string_table);
            batch.opcodes.extend_from_slice(&[OP_SET_PLACEHOLDER, hi, lo, text_idx]);
        }
        MutationOp::SetTextInsets { id, insets } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[OP_SET_TEXT_INSETS, hi, lo]);
            batch.floats.extend_from_slice(&[insets.top, insets.bottom, insets.left, insets.right]);
        }
        MutationOp::SetSurface { id, surface } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let stops = surface.gradient.as_ref().map_or(0, |g| g.stops.len());
            batch.opcodes.extend_from_slice(&[
                OP_SET_SURFACE,
                hi,
                lo,
                i32::from(surface.corners.bits()),
                i32::from(surface.shadow.is_some()),
                stops as i32,
            ]);
            if let Some(s) = surface.shadow {
                batch.opcodes.push(s.color_rgba as i32);
                batch.floats.extend_from_slice(&[s.x, s.y, s.blur, s.spread]);
            }
            if let Some(g) = surface.gradient.as_ref().filter(|_| stops > 0) {
                match g.shape {
                    GradientShape::Linear { angle_deg } => {
                        batch.opcodes.push(0);
                        batch.floats.push(angle_deg);
                    }
                    GradientShape::Radial { x, y, radius } => {
                        batch.opcodes.push(1);
                        batch.floats.extend_from_slice(&[x, y, radius]);
                    }
                }
                for stop in &g.stops {
                    batch.opcodes.push(stop.color_rgba as i32);
                    batch.floats.push(stop.position);
                }
            }
        }
        MutationOp::SetControl { id, control } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[
                OP_SET_CONTROL,
                hi,
                lo,
                i32::from(control.enabled),
                control.active_rgba as i32,
                control.track_rgba as i32,
                control.thumb_rgba as i32,
            ]);
            batch.floats.extend_from_slice(&[control.value, control.min, control.max, control.step]);
        }
        MutationOp::SetA11yState { id, state } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let value_idx = intern_opt_string(state.value.as_deref(), batch, string_table);
            batch
                .opcodes
                .extend_from_slice(&[OP_SET_A11Y_STATE, hi, lo, i32::from(state.flags()), value_idx]);
        }
        MutationOp::SetA11yTree { id, tree } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch
                .opcodes
                .extend_from_slice(&[OP_SET_A11Y_TREE, hi, lo, i32::from(tree.code())]);
        }
        MutationOp::AnnounceScreen { id } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[OP_ANNOUNCE_SCREEN, hi, lo]);
        }
    }
}

/// Decodes a [`PackedBatch`] back into a `Vec<MutationOp>`, validating stream bounds and tags.
pub fn unpack_batch(batch: &PackedBatch) -> Result<Vec<MutationOp>, PackError> {
    decode(batch).map(|decoded| decoded.ops)
}

/// The semantic tags in a [`PackedBatch`], by node, in the order the mounter reads them.
pub fn unpack_tags(batch: &PackedBatch) -> Result<Vec<(NodeId, String)>, PackError> {
    decode(batch).map(|decoded| decoded.tags)
}

/// The native requests in a [`PackedBatch`], in the order the mounter reads them.
pub fn unpack_requests(batch: &PackedBatch) -> Result<Vec<NativeRequest>, PackError> {
    decode(batch).map(|decoded| decoded.requests)
}

/// What a [`PackedBatch`] says about text fields, in the order the mounter reads it.
pub fn unpack_entries(batch: &PackedBatch) -> Result<Vec<FieldEntry>, PackError> {
    decode(batch).map(|decoded| decoded.entries)
}

struct Decoded {
    entries: Vec<FieldEntry>,
    ops: Vec<MutationOp>,
    tags: Vec<(NodeId, String)>,
    requests: Vec<NativeRequest>,
}

fn decode(batch: &PackedBatch) -> Result<Decoded, PackError> {
    let mut ops = Vec::new();
    let mut tags = Vec::new();
    let mut requests = Vec::new();
    let mut entries = Vec::new();
    let mut oi = 0usize;
    let mut fi = 0usize;

    let next_i32 = |oi: &mut usize| -> Result<i32, PackError> {
        let v = *batch
            .opcodes
            .get(*oi)
            .ok_or(PackError::UnexpectedEndOfOpcodes)?;
        *oi += 1;
        Ok(v)
    };
    let next_len = |oi: &mut usize| -> Result<usize, PackError> {
        let v = next_i32(oi)?;
        usize::try_from(v).map_err(|_| PackError::InvalidLength(v))
    };
    let next_f32 = |fi: &mut usize| -> Result<f32, PackError> {
        let v = *batch
            .floats
            .get(*fi)
            .ok_or(PackError::UnexpectedEndOfFloats)?;
        *fi += 1;
        Ok(v)
    };
    let read_string = |sidx: i32| -> Result<String, PackError> {
        usize::try_from(sidx)
            .ok()
            .and_then(|i| batch.strings.get(i))
            .cloned()
            .ok_or(PackError::InvalidStringIndex(sidx))
    };
    let read_opt_string = |sidx: i32| -> Result<Option<String>, PackError> {
        if sidx < 0 {
            Ok(None)
        } else {
            read_string(sidx).map(Some)
        }
    };
    let read_transition =
        |oi: &mut usize, fi: &mut usize| -> Result<Option<TransitionSpec>, PackError> {
            let mode = next_i32(oi)?;
            let duration_ms = next_i32(oi)? as u32;
            match mode {
                0 => Ok(None),
                1 => Ok(Some(TransitionSpec::ease(duration_ms))),
                2 => {
                    let damping = next_f32(fi)?;
                    let response = next_f32(fi)?;
                    Ok(Some(TransitionSpec::spring(duration_ms, damping, response)))
                }
                other => Err(PackError::UnknownTransitionMode(other)),
            }
        };

    while oi < batch.opcodes.len() {
        let tag = next_i32(&mut oi)?;
        match tag {
            OP_CREATE_VIEW => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let kind = code_to_widget_kind(next_i32(&mut oi)?)?;
                ops.push(MutationOp::CreateView { id, kind });
            }
            OP_DESTROY_VIEW => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                ops.push(MutationOp::DestroyView { id });
            }
            OP_ATTACH_CHILD => {
                let parent = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let child = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let index = next_len(&mut oi)?;
                ops.push(MutationOp::AttachChild {
                    parent,
                    child,
                    index,
                });
            }
            OP_DETACH_CHILD => {
                let parent = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let child = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                ops.push(MutationOp::DetachChild { parent, child });
            }
            OP_SET_FRAME => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let x = next_f32(&mut fi)?;
                let y = next_f32(&mut fi)?;
                let width = next_f32(&mut fi)?;
                let height = next_f32(&mut fi)?;
                let transition = read_transition(&mut oi, &mut fi)?;
                ops.push(MutationOp::SetFrame {
                    id,
                    x,
                    y,
                    width,
                    height,
                    transition,
                });
            }
            OP_SET_CONTENT_SIZE => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let width = next_f32(&mut fi)?;
                let height = next_f32(&mut fi)?;
                ops.push(MutationOp::SetContentSize { id, width, height });
            }
            OP_SET_TEXT => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let text = read_string(next_i32(&mut oi)?)?;
                ops.push(MutationOp::SetText { id, text });
            }
            OP_SET_TEXT_STYLE => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let weight = next_i32(&mut oi)? as u16;
                let color_rgba = next_i32(&mut oi)? as u32;
                let family_idx = next_i32(&mut oi)?;
                let font_family = if family_idx < 0 {
                    None
                } else {
                    Some(read_string(family_idx)?)
                };
                let font_size = next_f32(&mut fi)?;
                ops.push(MutationOp::SetTextStyle {
                    id,
                    font_size,
                    weight,
                    color_rgba,
                    font_family,
                });
            }
            OP_SET_BACKGROUND => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let color_rgba = next_i32(&mut oi)? as u32;
                let border_rgba = next_i32(&mut oi)? as u32;
                let corner_radius = next_f32(&mut fi)?;
                let border_width = next_f32(&mut fi)?;
                ops.push(MutationOp::SetBackground {
                    id,
                    color_rgba,
                    corner_radius,
                    border_width,
                    border_rgba,
                });
            }
            OP_SET_VISIBILITY => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let hidden = next_i32(&mut oi)? != 0;
                let opacity = next_f32(&mut fi)?;
                let transition = read_transition(&mut oi, &mut fi)?;
                ops.push(MutationOp::SetVisibility {
                    id,
                    hidden,
                    opacity,
                    transition,
                });
            }
            OP_BIND_EVENT => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let event = code_to_event_kind(next_i32(&mut oi)?)?;
                let handler_id = handler_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                ops.push(MutationOp::BindEvent {
                    id,
                    event,
                    handler_id,
                });
            }
            OP_SET_IMAGE => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let src_kind = next_i32(&mut oi)?;
                let slot = next_i32(&mut oi)?;
                let payload = read_string(slot)?;
                let content_mode = code_to_content_mode(next_i32(&mut oi)?)?;
                let source = match src_kind {
                    0 => ImageSource::Bytes(match usize::try_from(slot).ok().and_then(|slot| batch.picture(slot)) {
                        Some(bytes) => bytes.to_vec(),
                        None => base64_decode(&payload)?,
                    }),
                    1 => ImageSource::Asset(payload),
                    2 => ImageSource::Url(payload),
                    other => return Err(PackError::UnknownImageCode(other)),
                };
                ops.push(MutationOp::SetImage {
                    id,
                    source,
                    content_mode,
                });
            }
            OP_SET_ACCESSIBILITY => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let label = read_opt_string(next_i32(&mut oi)?)?;
                let role = code_to_a11y_role(next_i32(&mut oi)?)?;
                let hint = read_opt_string(next_i32(&mut oi)?)?;
                let disabled = next_i32(&mut oi)? != 0;
                let test_id = read_opt_string(next_i32(&mut oi)?)?;
                ops.push(MutationOp::SetAccessibility {
                    id,
                    label,
                    role,
                    hint,
                    disabled,
                    test_id,
                });
            }
            OP_BIND_LIST_TEMPLATE => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let template_id = next_i32(&mut oi)? as u32;
                let item_count = next_len(&mut oi)?;
                ops.push(MutationOp::BindListTemplate {
                    id,
                    template_id,
                    item_count,
                });
            }
            OP_UPDATE_LIST_ITEM => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let template_id = next_i32(&mut oi)? as u32;
                let slot_index = next_len(&mut oi)?;
                let item_index = next_len(&mut oi)?;
                ops.push(MutationOp::UpdateListItem {
                    id,
                    template_id,
                    slot_index,
                    item_index,
                });
            }
            OP_PUSH_ROUTE => {
                let route_id = read_string(next_i32(&mut oi)?)?;
                let has_title = next_i32(&mut oi)? != 0;
                let title_idx = next_i32(&mut oi)?;
                let title = if has_title {
                    Some(read_string(title_idx)?)
                } else {
                    None
                };
                let animated = next_i32(&mut oi)? != 0;
                ops.push(MutationOp::PushRoute {
                    route_id,
                    title,
                    animated,
                });
            }
            OP_POP_ROUTE => {
                let animated = next_i32(&mut oi)? != 0;
                ops.push(MutationOp::PopRoute { animated });
            }
            OP_PRESENT_SHEET => {
                let sheet_id = read_string(next_i32(&mut oi)?)?;
                let animated = next_i32(&mut oi)? != 0;
                // Never pre-allocate more than the floats actually present: a malicious `count`
                // (e.g. `i32::MAX`) must not trigger a multi-GiB allocation. Truncated buffers still error cleanly via `next_f32`.
                let count = next_len(&mut oi)?;
                let remaining_floats = batch.floats.len().saturating_sub(fi);
                let mut detents = Vec::with_capacity(count.min(remaining_floats));
                for _ in 0..count {
                    detents.push(next_f32(&mut fi)?);
                }
                ops.push(MutationOp::PresentSheet {
                    sheet_id,
                    detents,
                    animated,
                });
            }
            OP_DISMISS_SHEET => {
                let animated = next_i32(&mut oi)? != 0;
                ops.push(MutationOp::DismissSheet { animated });
            }
            OP_REGISTER_FONT => {
                let family = read_string(next_i32(&mut oi)?)?;
                let weight = code_to_font_weight(next_i32(&mut oi)?)?;
                let blob_idx = next_i32(&mut oi)?;
                let bytes = usize::try_from(blob_idx)
                    .ok()
                    .and_then(|i| batch.blobs.get(i))
                    .cloned()
                    .ok_or(PackError::InvalidBlobIndex(blob_idx))?;
                ops.push(MutationOp::RegisterFont {
                    family,
                    weight,
                    bytes,
                });
            }
            OP_SET_IMAGE_PLACEHOLDER => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let color_rgba = next_i32(&mut oi)? as u32;
                ops.push(MutationOp::SetImagePlaceholder { id, color_rgba });
            }
            OP_SET_FOCUS => {
                let present = next_i32(&mut oi)? != 0;
                let hi = next_i32(&mut oi)?;
                let lo = next_i32(&mut oi)?;
                let id = if present {
                    Some(node_id_from_i32_pair(hi, lo))
                } else {
                    None
                };
                ops.push(MutationOp::SetFocus { id });
            }
            OP_SET_RETURN_KEY_TYPE => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let kind = code_to_return_key_type(next_i32(&mut oi)?)?;
                ops.push(MutationOp::SetReturnKeyType { id, kind });
            }
            OP_SET_REFRESHING => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let refreshing = next_i32(&mut oi)? != 0;
                ops.push(MutationOp::SetRefreshing { id, refreshing });
            }
            OP_PRESENT_OVERLAY => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let dismiss_on_backdrop = next_i32(&mut oi)? != 0;
                ops.push(MutationOp::PresentOverlay {
                    id,
                    dismiss_on_backdrop,
                });
            }
            OP_DISMISS_OVERLAY => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                ops.push(MutationOp::DismissOverlay { id });
            }
            OP_SET_TRANSFORM => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let translate_x = next_f32(&mut fi)?;
                let translate_y = next_f32(&mut fi)?;
                let scale_x = next_f32(&mut fi)?;
                let scale_y = next_f32(&mut fi)?;
                let rotation_rad = next_f32(&mut fi)?;
                let opacity = next_f32(&mut fi)?;
                ops.push(MutationOp::SetTransform {
                    id,
                    translate_x,
                    translate_y,
                    scale_x,
                    scale_y,
                    rotation_rad,
                    opacity,
                });
            }
            OP_SET_PROGRESS => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let value = match next_i32(&mut oi)? {
                    0 => ProgressValue::Determinate(next_f32(&mut fi)?),
                    1 => ProgressValue::Indeterminate,
                    other => return Err(PackError::UnknownProgressValue(other)),
                };
                ops.push(MutationOp::SetProgress { id, value });
            }
            OP_PERFORM_HAPTIC => {
                let style = code_to_haptic_style(next_i32(&mut oi)?)?;
                ops.push(MutationOp::PerformHaptic { style });
            }
            OP_SET_SCROLL_AXIS => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let axis = code_to_scroll_axis(next_i32(&mut oi)?)?;
                ops.push(MutationOp::SetScrollAxis { id, axis });
            }
            OP_LOAD_WEB_VIEW => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let url = read_string(next_i32(&mut oi)?)?;
                let mut lists = [Vec::new(), Vec::new()];
                for list in &mut lists {
                    for _ in 0..next_len(&mut oi)? {
                        list.push(read_string(next_i32(&mut oi)?)?);
                    }
                }
                let [hosts, callbacks] = lists;
                let mut policy =
                    WebViewPolicy::new(hosts).map_err(|_| PackError::InvalidWebView)?;
                for callback in callbacks {
                    policy = policy
                        .with_callback(callback)
                        .map_err(|_| PackError::InvalidWebView)?;
                }
                let config =
                    WebViewConfig::new(url, policy).map_err(|_| PackError::InvalidWebView)?;
                ops.push(MutationOp::LoadWebView { id, config });
            }
            OP_BIND_PLATFORM_VIEW => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let slot = NativeViewSlot::new(read_string(next_i32(&mut oi)?)?);
                let params = read_string(next_i32(&mut oi)?)?;
                let gestures = GestureOwnership::from_code(next_i32(&mut oi)?);
                ops.push(MutationOp::BindPlatformView { id, slot, params, gestures });
            }
            OP_UPDATE_PLATFORM_VIEW => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let params = read_string(next_i32(&mut oi)?)?;
                ops.push(MutationOp::UpdatePlatformView { id, params });
            }
            OP_RETAIN_GHOST => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let ghost = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                ops.push(MutationOp::RetainGhost { id, ghost });
            }
            OP_SET_PLACEHOLDER => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let text = read_string(next_i32(&mut oi)?)?;
                ops.push(MutationOp::SetPlaceholder { id, text });
            }
            OP_SET_TEXT_INSETS => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let insets = Insets {
                    top: next_f32(&mut fi)?,
                    bottom: next_f32(&mut fi)?,
                    left: next_f32(&mut fi)?,
                    right: next_f32(&mut fi)?,
                };
                ops.push(MutationOp::SetTextInsets { id, insets });
            }
            OP_SET_SURFACE => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let corners = Corners::from_bits(next_i32(&mut oi)? as u8);
                let has_shadow = next_i32(&mut oi)? != 0;
                let count = next_len(&mut oi)?;
                let shadow = if has_shadow {
                    Some(Shadow {
                        color_rgba: next_i32(&mut oi)? as u32,
                        x: next_f32(&mut fi)?,
                        y: next_f32(&mut fi)?,
                        blur: next_f32(&mut fi)?,
                        spread: next_f32(&mut fi)?,
                    })
                } else {
                    None
                };
                let gradient = if count > 0 {
                    let shape = if next_i32(&mut oi)? == 0 {
                        GradientShape::Linear { angle_deg: next_f32(&mut fi)? }
                    } else {
                        GradientShape::Radial {
                            x: next_f32(&mut fi)?,
                            y: next_f32(&mut fi)?,
                            radius: next_f32(&mut fi)?,
                        }
                    };
                    let mut stops = Vec::new();
                    for _ in 0..count {
                        stops.push(GradientStop {
                            color_rgba: next_i32(&mut oi)? as u32,
                            position: next_f32(&mut fi)?,
                        });
                    }
                    Some(Gradient { shape, stops })
                } else {
                    None
                };
                let surface = Box::new(SurfaceStyle { shadow, corners, gradient });
                ops.push(MutationOp::SetSurface { id, surface });
            }
            OP_SET_CONTROL => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let control = ControlStyle {
                    enabled: next_i32(&mut oi)? != 0,
                    active_rgba: next_i32(&mut oi)? as u32,
                    track_rgba: next_i32(&mut oi)? as u32,
                    thumb_rgba: next_i32(&mut oi)? as u32,
                    value: next_f32(&mut fi)?,
                    min: next_f32(&mut fi)?,
                    max: next_f32(&mut fi)?,
                    step: next_f32(&mut fi)?,
                };
                ops.push(MutationOp::SetControl { id, control });
            }
            OP_SET_A11Y_STATE => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let flags = next_i32(&mut oi)? as u8;
                let value = read_opt_string(next_i32(&mut oi)?)?;
                ops.push(MutationOp::SetA11yState { id, state: A11yState::from_flags(flags, value) });
            }
            OP_SET_A11Y_TREE => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let tree = A11yTree::from_code(next_i32(&mut oi)? as u8);
                ops.push(MutationOp::SetA11yTree { id, tree });
            }
            OP_ANNOUNCE_SCREEN => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                ops.push(MutationOp::AnnounceScreen { id });
            }
            OP_MOTION => {
                // Motion records ride the same batch but are not mutation ops: skip them.
                let mut ints = [0i32; 8];
                for slot in &mut ints {
                    *slot = next_i32(&mut oi)?;
                }
                let extra = if ints[2] == 11 { 2 * ints[4].max(0) as usize } else { 0 };
                for _ in 0..MOTION_FLOATS + extra {
                    next_f32(&mut fi)?;
                }
            }
            OP_SET_TAG => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                tags.push((id, read_string(next_i32(&mut oi)?)?));
            }
            OP_ENTRY => entries.push(FieldEntry {
                id: node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?),
                input_type: next_i32(&mut oi)?,
                is_secret: next_i32(&mut oi)? != 0,
                hint: read_opt_string(next_i32(&mut oi)?)?,
            }),
            OP_NATIVE => {
                let mut ints = [0i32; 18];
                for slot in &mut ints {
                    *slot = next_i32(&mut oi)?;
                }
                let [hi, lo, component, flags, open, ohi, olo, vhi, vlo, tint, tag, label, hint, title, message, ahi, alo, count] =
                    ints;
                let mut items = Vec::new();
                for _ in 0..usize::try_from(count).map_err(|_| PackError::InvalidLength(count))? {
                    items.push(NativeChoice {
                        label: read_string(next_i32(&mut oi)?)?,
                        spoken: read_string(next_i32(&mut oi)?)?,
                        symbol: read_opt_string(next_i32(&mut oi)?)?,
                        flags: next_i32(&mut oi)?,
                        tap: handler_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?),
                    });
                }
                let mut value = [0.0; 4];
                if flags & FLAG_VALUE != 0 {
                    for part in &mut value {
                        *part = next_f32(&mut fi)?;
                    }
                }
                requests.push(NativeRequest {
                    id: node_id_from_i32_pair(hi, lo),
                    component,
                    flags,
                    open: (open >= 0).then(|| (open != 0, handler_id_from_i32_pair(ohi, olo))),
                    value_handler: handler_id_from_i32_pair(vhi, vlo),
                    value,
                    tint: tint as u32,
                    tag: read_string(tag)?,
                    label: read_opt_string(label)?,
                    hint: read_opt_string(hint)?,
                    title: read_opt_string(title)?,
                    message: read_opt_string(message)?,
                    anchor: ((ahi, alo) != (0, 0)).then(|| node_id_from_i32_pair(ahi, alo)),
                    items,
                });
            }
            other => return Err(PackError::UnknownOpcode(other)),
        }
    }

    Ok(Decoded { entries, ops, tags, requests })
}

/// How many characters [`base64_encode`] writes for `bytes` bytes.
pub(crate) const fn base64_len(bytes: usize) -> usize {
    bytes.div_ceil(3) * 4
}

/// Writes `input` as base64 to the end of `out`.
pub(crate) fn base64_encode(input: &[u8], out: &mut Vec<u8>) {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    out.reserve(base64_len(input.len()));
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.extend_from_slice(&[
            TABLE[((triple >> 18) & 0x3f) as usize],
            TABLE[((triple >> 12) & 0x3f) as usize],
            if chunk.len() > 1 { TABLE[((triple >> 6) & 0x3f) as usize] } else { b'=' },
            if chunk.len() > 2 { TABLE[(triple & 0x3f) as usize] } else { b'=' },
        ]);
    }
}

fn base64_decode(input: &str) -> Result<Vec<u8>, PackError> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in input.bytes() {
        if b == b'=' || b.is_ascii_whitespace() {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(PackError::InvalidBase64Payload),
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

/// Converts absolute screen-space [`Frame`]s emitted by `scion-layout` into parent-relative
/// dp frames required by Android `FrameLayout.LayoutParams`.
#[derive(Clone, Debug, Default)]
pub struct FrameResolver {
    parent_of: HashMap<NodeId, NodeId>,
    children_of: HashMap<NodeId, Vec<NodeId>>,
    abs_frames: HashMap<NodeId, Frame>,
}

impl FrameResolver {
    /// Creates an empty [`FrameResolver`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Records `child` under `parent` and returns `child`'s parent-relative frame if already known.
    pub fn attach(&mut self, parent: NodeId, child: NodeId) -> Option<Frame> {
        if let Some(old_parent) = self.parent_of.insert(child, parent)
            && let Some(list) = self.children_of.get_mut(&old_parent) {
                list.retain(|&c| c != child);
            }
        // It is in no list now: every list has the children that say so in `parent_of`. To look for it would be to walk over all of them.
        self.children_of.entry(parent).or_default().push(child);
        self.local_frame(child)
    }

    /// Detaches `child` from `parent`.
    pub fn detach(&mut self, parent: NodeId, child: NodeId) {
        if self.parent_of.get(&child) == Some(&parent) {
            self.parent_of.remove(&child);
        }
        if let Some(list) = self.children_of.get_mut(&parent) {
            list.retain(|&c| c != child);
        }
    }

    /// Removes all hierarchy and frame tracking for a destroyed node.
    pub fn remove(&mut self, id: NodeId) {
        if let Some(parent) = self.parent_of.remove(&id)
            && let Some(list) = self.children_of.get_mut(&parent) {
                list.retain(|&c| c != id);
            }
        if let Some(children) = self.children_of.remove(&id) {
            for child in children {
                self.parent_of.remove(&child);
            }
        }
        self.abs_frames.remove(&id);
    }

    /// Stores `id`'s new screen-space `abs_frame` and returns `(local_frame, direct_child_updates)`.
    pub fn set_abs_frame(&mut self, id: NodeId, abs_frame: Frame) -> (Frame, Vec<(NodeId, Frame)>) {
        self.abs_frames.insert(id, abs_frame);
        let local = self.local_frame(id).unwrap_or(abs_frame);

        let mut child_updates = Vec::new();
        if let Some(children) = self.children_of.get(&id) {
            for &child in children {
                if let Some(child_local) = self.local_frame(child) {
                    child_updates.push((child, child_local));
                }
            }
        }
        (local, child_updates)
    }

    /// Computes `id`'s parent-relative [`Frame`] from stored screen-space frames.
    pub fn local_frame(&self, id: NodeId) -> Option<Frame> {
        let abs = *self.abs_frames.get(&id)?;
        let (px, py) = self
            .parent_of
            .get(&id)
            .and_then(|pid| self.abs_frames.get(pid))
            .map(|pf| (pf.x, pf.y))
            .unwrap_or((0.0, 0.0));
        Some(Frame {
            x: abs.x - px,
            y: abs.y - py,
            width: abs.width,
            height: abs.height,
        })
    }
}

/// A gesture recognizer the Java mounter must attach to a node's native view. Rust decides *that*
/// a view is draggable or scroll-linked; Java only reports raw samples back, so no physics or
/// policy crosses the boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GestureBind {
    /// Attach a drag recognizer to this node's view.
    Pan(NodeId),
    /// Attach the recognizer of a pinch, a turn, a double tap and the drag of what is zoomed in.
    Zoom(NodeId),
    /// Watch this scroll container's offset.
    Scroll(NodeId),
}

/// A layout move to play back: the node, where it was, where it is, and its spring.
pub type PendingFlip = (NodeId, (f32, f32, f32, f32), (f32, f32, f32, f32), scion_core::SpringConfig);

/// A rescued exit to play: the ghost, its preset, and the size and opacity to resolve it against.
pub type PendingGhostExit = (scion_core::GhostId, scion_core::Preset, (f32, f32), f32);

/// Stateful frame packer transforming screen-space [`MutationOp`] deltas into parent-relative
/// Android `FrameLayout` commands packed into a single [`PackedBatch`].
#[derive(Clone, Debug, Default)]
pub struct AndroidFramePacker {
    resolver: FrameResolver,
    /// The parent-relative frame last sent for each node, so a frame the view already has is
    /// not sent again (a parent move re-deriving an unchanged child, a layout pass that lands on
    /// the same snapped rectangle).
    sent_frames: HashMap<NodeId, Frame>,
    /// `Viewport::scale_factor` of the last frame; `None` before the first.
    scale_factor: Option<f32>,
    /// The next frame is the first at a new density: views hold `sent_frames` in the old pixels.
    redensified: bool,
    /// The opacity last sent for each node, which a fade ends at or starts from.
    opacities: HashMap<NodeId, f32>,
    /// Nodes whose staggered entrance already played (replayed when re-shown).
    entered: std::collections::HashSet<NodeId>,
    /// Nodes destroyed by the frame just packed, drained by the host so it can stop any motion
    /// still driving a view that no longer exists.
    destroyed: Vec<NodeId>,
    /// Nodes whose native view was created by the frame just packed, so an entrance preset plays
    /// exactly once per (re-)mount rather than on every flush that touches the node.
    created: Vec<NodeId>,
    /// Nodes in [`Self::created`] with `.with_native_view(..)` hooks, which run once Java has
    /// mounted the frame.
    hooked: Vec<NodeId>,
    /// Mounted `scion:native:*` nodes, with what Java was last told about each.
    requests: Vec<(NodeId, Option<NativeRequest>)>,
    /// Exit presets registered by `.exiting(..)`, consulted when the node is destroyed.
    exits: HashMap<NodeId, scion_core::Preset>,
    /// Springs registered by `.layout_transition(..)`, consulted when the node's frame moves.
    layout_transitions: HashMap<NodeId, scion_core::SpringConfig>,
    /// Ghosts rescued from this flush's teardown: their view stays mounted while the exit plays.
    pending_ghost_exits: Vec<PendingGhostExit>,
    /// FLIP play-backs to launch. The engine inverts them, because it knows the current transform.
    pending_flips: Vec<PendingFlip>,
    /// Pan drivers registered by `.on_pan_motion(..)`, read when a drag sample arrives.
    pan_motions: HashMap<NodeId, scion_core::PanMotionConfig>,
    /// What `.on_zoom_motion(..)` registered, read when fingers move on the view.
    zoom_motions: HashMap<NodeId, scion_core::ZoomMotionConfig>,
    /// Scroll-linked bindings registered by `.on_scroll_motion(..)`, read when the offset moves.
    scroll_motions: HashMap<NodeId, scion_core::ScrollMotionBinding>,
    /// Recognizers Java still has to attach, drained once per frame by the host.
    pending_gesture_binds: Vec<GestureBind>,
    web_policies: WebPolicies,
    /// Mirror of every op packed for the mounter, for `scion dev` in-place reloads.
    #[cfg(scion_hot)]
    pub hot: scion_ota::hot::HotSwap,
}

/// Navigation policies of the mounted web views, readable from the threads that load their pages.
#[derive(Clone, Debug, Default)]
pub struct WebPolicies(Arc<Mutex<HashMap<NodeId, WebViewPolicy>>>);

impl WebPolicies {
    /// Decides a navigation in web view `id`. One that is not mounted may not go anywhere.
    pub fn decide(&self, id: NodeId, url: &str) -> NavigationDecision {
        let policies = self.0.lock().ok();
        policies.as_ref().and_then(|policies| policies.get(&id)).map_or(
            NavigationDecision::Block(WebViewError::NotHttps),
            |policy| policy.decide(url),
        )
    }

    fn set(&self, id: NodeId, policy: Option<WebViewPolicy>) {
        if let Ok(mut policies) = self.0.lock() {
            match policy {
                Some(policy) => policies.insert(id, policy),
                None => policies.remove(&id),
            };
        }
    }
}

impl AndroidFramePacker {
    /// Creates a new [`AndroidFramePacker`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Navigation policies of the web views this packer has mounted, kept up to date as it packs.
    pub fn web_policies(&self) -> WebPolicies {
        self.web_policies.clone()
    }

    /// Registers the exit preset `.exiting(..)` asked for; consulted when `node` is destroyed.
    pub fn register_exit(&mut self, node: NodeId, preset: scion_core::Preset) {
        self.exits.insert(node, preset);
    }

    /// Registers the FLIP spring `.layout_transition(..)` asked for; consulted when `node` moves.
    pub fn register_layout_transition(&mut self, node: NodeId, spring: scion_core::SpringConfig) {
        self.layout_transitions.insert(node, spring);
    }

    /// Whether `node` was asked to animate the moves of its layout.
    #[must_use]
    pub fn has_layout_transition(&self, node: NodeId) -> bool {
        self.layout_transitions.contains_key(&node)
    }

    /// Moves of the layout show at once on `node` from now on, and so does the one that was just packed.
    pub fn drop_layout_transition(&mut self, node: NodeId) {
        self.layout_transitions.remove(&node);
        self.pending_flips.retain(|(moved, ..)| *moved != node);
    }

    /// Registers a velocity-preserving pan driver for `node`.
    pub fn register_pan_motion(&mut self, node: NodeId, config: scion_core::PanMotionConfig) {
        // The builder re-enqueues this on every rebuild. Only report a bind when the recognizer
        // Java must attach actually changed, so a steady UI costs no JNI calls per frame.
        let is_other = self.pan_motions.get(&node).is_none_or(|prev| (prev.axis, prev.start) != (config.axis, config.start));
        self.pan_motions.insert(node, config);
        if is_other {
            self.pending_gesture_binds.push(GestureBind::Pan(node));
        }
    }

    /// The pan driver registered for `node`, if it is draggable.
    #[must_use]
    pub fn pan_motion(&self, node: NodeId) -> Option<&scion_core::PanMotionConfig> {
        self.pan_motions.get(&node)
    }

    /// Lets two fingers zoom `node`.
    pub fn register_zoom_motion(&mut self, node: NodeId, config: scion_core::ZoomMotionConfig) {
        // Java has the words for a screen reader, and whether the view turns and hears a double tap.
        if self.zoom_motions.get(&node) != Some(&config) {
            self.zoom_motions.insert(node, config);
            self.pending_gesture_binds.push(GestureBind::Zoom(node));
        }
    }

    /// How `node` may be zoomed, if it can be.
    #[must_use]
    pub fn zoom_motion(&self, node: NodeId) -> Option<&scion_core::ZoomMotionConfig> {
        self.zoom_motions.get(&node)
    }

    /// Links scroll container `node`'s offset to derived channel animations.
    pub fn register_scroll_motion(&mut self, node: NodeId, binding: scion_core::ScrollMotionBinding) {
        // Java's listener is offset-only, so it needs re-attaching only for a container it is not
        // already watching; a changed mapping is read from here on the next offset report.
        let first = !self.scroll_motions.contains_key(&node);
        self.scroll_motions.insert(node, binding);
        if first {
            self.pending_gesture_binds.push(GestureBind::Scroll(node));
        }
    }

    /// Forgets which views leave and glide in a way of their own: a tree was built again over the same views, and says it anew.
    pub fn forget_transitions(&mut self) {
        self.exits.clear();
        self.layout_transitions.clear();
    }

    /// Takes the gesture recognizers Java must attach for nodes bound since the last call.
    pub fn take_pending_gesture_binds(&mut self) -> Vec<GestureBind> {
        std::mem::take(&mut self.pending_gesture_binds)
    }

    /// Drops every motion registration before a full teardown, so the destroys the host is about
    /// to pack reach Java as real destroys instead of being withheld for exits that no longer have
    /// anything to animate.
    ///
    /// Without this a live rebuild withholds the outgoing tree's destroys, leaving stale native
    /// views mounted underneath the new tree, and a surviving exit can later free a node id the
    /// rebuilt runtime has reissued.
    pub fn reset_motion_for_rebuild(&mut self) {
        self.exits.clear();
        self.layout_transitions.clear();
        self.pan_motions.clear();
        self.zoom_motions.clear();
        self.scroll_motions.clear();
        self.pending_ghost_exits.clear();
        self.pending_flips.clear();
        self.pending_gesture_binds.clear();
    }

    /// The exits and layout transitions registered for the mounted tree.
    #[must_use]
    pub fn motion_registrations(
        &self,
    ) -> (&HashMap<NodeId, scion_core::Preset>, &HashMap<NodeId, scion_core::SpringConfig>) {
        (&self.exits, &self.layout_transitions)
    }

    /// Forgets the frames of ghosts Java is about to free.
    pub fn release_ghosts(&mut self, ghosts: &[scion_core::GhostId]) {
        for ghost in ghosts {
            self.resolver.remove(ghost.0);
            self.sent_frames.remove(&ghost.0);
            self.opacities.remove(&ghost.0);
        }
    }

    /// The scroll-linked binding registered for container `node`, if any.
    #[must_use]
    pub fn scroll_motion(&self, node: NodeId) -> Option<&scion_core::ScrollMotionBinding> {
        self.scroll_motions.get(&node)
    }

    /// Takes the nodes whose view was created by the frames packed since the last call.
    pub fn take_created(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.created)
    }

    /// Takes the nodes whose view was created since the last call and that have
    /// `.with_native_view(..)` hooks waiting for it.
    pub fn take_hooked(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.hooked)
    }

    /// Takes the ghosts rescued from teardown, with the preset and what to resolve it against.
    pub fn take_pending_ghost_exits(&mut self) -> Vec<PendingGhostExit> {
        std::mem::take(&mut self.pending_ghost_exits)
    }

    /// Takes the FLIP play-backs queued by layout moves since the last call.
    pub fn take_pending_flips(&mut self) -> Vec<PendingFlip> {
        std::mem::take(&mut self.pending_flips)
    }

    /// The last frame sent for `node`, used to resolve a preset against the node's own bounds.
    pub fn node_size(&self, node: NodeId) -> Option<(f32, f32)> {
        self.sent_frames.get(&node).map(|f| (f.width, f.height))
    }

    /// The opacity last sent for `node` (opaque until one is).
    #[must_use]
    pub fn node_opacity(&self, node: NodeId) -> f32 {
        self.opacities.get(&node).copied().unwrap_or(1.0)
    }

    /// Takes the nodes destroyed by the frames packed since the last call.
    ///
    /// The host stops the motion engine's tracks for these so physics never keeps integrating —
    /// and the frame clock never stays awake — for a view that no longer exists.
    pub fn take_destroyed(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.destroyed)
    }

    /// Tells the packer the density Java applies the next frame at. After a change that frame is sent
    /// in full, since the same dp are now other pixels.
    fn set_scale_factor(&mut self, scale_factor: f32) {
        self.redensified |= self.scale_factor.replace(scale_factor).is_some_and(|last| last != scale_factor);
    }

    /// Resolves screen-space frames into parent-relative Android dp coordinates and encodes
    /// all operations into one [`PackedBatch`].
    ///
    /// For ops with no arena behind them (a teardown, an interpreted guest frame): views created
    /// here have no tags and no native-view hooks. A frame of `runtime` takes
    /// [`Self::pack_frame_of`].
    pub fn pack_frame(&mut self, ops: &[MutationOp]) -> PackedBatch {
        pack_raw(&self.resolve(ops))
    }

    /// [`Self::pack_frame`] for a frame of `runtime`, whose nodes say what the views created by it
    /// are for: their semantic tags travel with them ([`OP_SET_TAG`]), and the ones with
    /// `.with_native_view(..)` hooks are kept for [`Self::take_hooked`].
    pub fn pack_frame_of(&mut self, ops: &[MutationOp], runtime: &Runtime) -> PackedBatch {
        let resolved = self.resolve(ops);
        let tag_of = |id| runtime.get_node(id).and_then(|node| node.tag.as_deref());
        for op in &resolved {
            let MutationOp::CreateView { id, kind } = op else { continue };
            if runtime.has_native_view_hooks(*id) {
                self.hooked.push(*id);
            }
            if tag_of(*id).is_some_and(|tag| native::accepts(tag, *kind)) {
                self.requests.push((*id, None));
            }
        }
        let mut batch = pack_tagged(&resolved, tag_of);
        crate::entry::append(&mut batch, &resolved, runtime);
        batch
    }

    /// Appends an [`OP_NATIVE`] record for each request that shows something new, and for the owner
    /// of every handler in `ran`: the control on screen has already moved to what the user chose, and
    /// when the app did not take that over nothing changed here to say so.
    fn pack_requests(&mut self, batch: &mut PackedBatch, runtime: &Runtime, ran: &[HandlerId]) {
        for (id, sent) in &mut self.requests {
            let Some(now) = NativeRequest::read(runtime, *id) else { continue };
            if sent.as_ref() != Some(&now) || ran.iter().any(|handler| now.runs(*handler)) {
                now.encode(batch);
                *sent = Some(now);
            }
        }
    }

    fn resolve(&mut self, ops: &[MutationOp]) -> Vec<MutationOp> {
        #[cfg(scion_hot)]
        self.hot.observe(ops);
        let leaving = scion_core::exit::leaving(ops, |id| self.exits.contains_key(&id));
        let mut resolved = Vec::with_capacity(ops.len());
        for op in ops {
            match op {
                MutationOp::AttachChild {
                    parent,
                    child,
                    index,
                } => {
                    resolved.push(MutationOp::AttachChild {
                        parent: *parent,
                        child: *child,
                        index: *index,
                    });
                    if let Some(local) = self.resolver.attach(*parent, *child) {
                        resolved.push(MutationOp::SetFrame {
                            id: *child,
                            x: local.x,
                            y: local.y,
                            width: local.width,
                            height: local.height,
                            transition: None,
                        });
                    }
                }
                MutationOp::CreateView { id, .. } => {
                    self.created.push(*id);
                    resolved.push(op.clone());
                }
                MutationOp::DetachChild { parent, child } => {
                    self.resolver.detach(*parent, *child);
                    if !leaving.contains(child) {
                        resolved.push(op.clone());
                    }
                }
                MutationOp::DestroyView { id } => {
                    self.requests.retain(|(request, _)| request != id);
                    let exit = self.exits.remove(id);
                    let size = self
                        .sent_frames
                        .get(id)
                        .map_or((0.0, 0.0), |f| (f.width, f.height));
                    let opacity = self.opacities.remove(id).unwrap_or(1.0);
                    self.resolver.remove(*id);
                    self.sent_frames.remove(id);
                    self.layout_transitions.remove(id);
                    // A destroyed node's recognizers go with its view: a recycled NodeId must not
                    // inherit a drag, and a queued bind for a view that no longer exists is dropped.
                    self.pan_motions.remove(id);
                    self.zoom_motions.remove(id);
                    self.scroll_motions.remove(id);
                    self.pending_gesture_binds
                        .retain(|bind| !matches!(bind, GestureBind::Pan(n) | GestureBind::Zoom(n) | GestureBind::Scroll(n) if n == id));
                    self.web_policies.set(*id, None);
                    if let Some(preset) = exit {
                        // The view outlives the node: hold it mounted, play the exit on it, and
                        // destroy it only when the engine reports the exit settled. The destroy op
                        // is deliberately not emitted here.
                        self.pending_ghost_exits.push((
                            scion_core::GhostId(*id),
                            preset,
                            size,
                            opacity,
                        ));
                    } else {
                        self.destroyed.push(*id);
                        resolved.push(op.clone());
                    }
                }
                MutationOp::SetFrame {
                    id,
                    x,
                    y,
                    width,
                    height,
                    transition,
                } => {
                    let (local, child_updates) = self.resolver.set_abs_frame(
                        *id,
                        Frame {
                            x: *x,
                            y: *y,
                            width: *width,
                            height: *height,
                        },
                    );
                    resolved.push(MutationOp::SetFrame {
                        id: *id,
                        x: local.x,
                        y: local.y,
                        width: local.width,
                        height: local.height,
                        transition: *transition,
                    });
                    for (cid, cf) in child_updates {
                        resolved.push(MutationOp::SetFrame {
                            id: cid,
                            x: cf.x,
                            y: cf.y,
                            width: cf.width,
                            height: cf.height,
                            transition: *transition,
                        });
                    }
                }
                MutationOp::LoadWebView { id, config } => {
                    self.web_policies.set(*id, Some(config.policy().clone()));
                    resolved.push(op.clone());
                }
                MutationOp::SetVisibility { id, opacity, .. } => {
                    self.opacities.insert(*id, *opacity);
                    resolved.push(op.clone());
                }
                other => resolved.push(other.clone()),
            }
        }
        self.dedup_frames(&mut resolved);
        resolved
    }

    /// Keeps one `SetFrame` per node per frame (the last, where it keeps its place after the
    /// node's `CreateView` / `AttachChild`) and drops frames equal to the one the view already
    /// has. A parent move re-derives every child's local frame; when the child's own `SetFrame`
    /// follows in the same batch, the mounter used to receive both.
    fn dedup_frames(&mut self, ops: &mut Vec<MutationOp>) {
        let mut last_index: HashMap<NodeId, usize> = HashMap::new();
        let mut frame_ops = 0usize;
        for (i, op) in ops.iter().enumerate() {
            if let MutationOp::SetFrame { id, .. } = op {
                last_index.insert(*id, i);
                frame_ops += 1;
            }
        }
        if frame_ops == 0 {
            return;
        }
        let redensified = std::mem::take(&mut self.redensified);
        let mut index = 0usize;
        ops.retain(|op| {
            let i = index;
            index += 1;
            let MutationOp::SetFrame { id, x, y, width, height, .. } = op else {
                return true;
            };
            if last_index.get(id) != Some(&i) {
                return false;
            }
            let frame = Frame { x: *x, y: *y, width: *width, height: *height };
            let previous = self.sent_frames.insert(*id, frame);
            if let Some(pre) = previous
                && pre != frame
                && let Some(spring) = self.layout_transitions.get(id).copied()
            {
                // FLIP: the view is already at its new frame, so the engine inverts the delta and
                // springs it back to identity from where it visually was.
                self.pending_flips.push((
                    *id,
                    (pre.x, pre.y, pre.width, pre.height),
                    (frame.x, frame.y, frame.width, frame.height),
                    spring,
                ));
            }
            redensified || previous != Some(frame)
        });
    }
}

/// Why the app was opened, from the `kind` and the texts of `ScionLaunch.java`. An empty text is none.
pub fn launch_reason_from_wire(kind: i32, id: String, button: String, link: String, payload_json: String) -> LaunchReason {
    match kind {
        1 => LaunchReason::Link { url: link },
        2 => LaunchReason::Notification {
            id,
            action: (!button.is_empty()).then_some(button),
            link: (!link.is_empty()).then_some(link),
            payload_json,
        },
        3 => LaunchReason::Restored,
        _ => LaunchReason::User,
    }
}

/// Sanitizes raw Android window/DisplayMetrics inputs into a valid [`Viewport`].
pub fn normalize_viewport(
    width: f32,
    height: f32,
    density: f32,
    font_scale: f32,
    dark_mode: bool,
    safe_insets: Insets,
    keyboard_height: f32,
) -> Viewport {
    let clean_pos = |v: f32, fallback: f32| {
        if v.is_finite() && v > 0.0 { v } else { fallback }
    };
    let clean_non_neg = |v: f32| {
        if v.is_finite() && v > 0.0 { v } else { 0.0 }
    };
    Viewport {
        width: clean_pos(width, 412.0),
        height: clean_pos(height, 915.0),
        scale_factor: clean_pos(density, 2.625),
        font_scale: clean_pos(font_scale, 1.0),
        dark_mode,
        safe_insets: Insets {
            top: clean_non_neg(safe_insets.top),
            bottom: clean_non_neg(safe_insets.bottom),
            left: clean_non_neg(safe_insets.left),
            right: clean_non_neg(safe_insets.right),
        },
        keyboard_height: clean_non_neg(keyboard_height),
        ..Viewport::default()
    }
}

/// The haptic `payload` plays, if the builder of `handler_id`'s node set one with `.haptic(..)`: on
/// a tap, when a switch turns, and when a slider moves from one step to another.
pub fn event_haptic(runtime: &Runtime, handler_id: HandlerId, payload: &EventPayload) -> Option<HapticStyle> {
    let kind = match payload {
        EventPayload::Click => EventKind::Tap,
        EventPayload::Value(_) => EventKind::ValueChanged,
        _ => return None,
    };
    let (_, node) = runtime
        .nodes()
        .find(|(_, node)| node.event_handlers.get(&kind) == Some(&handler_id))?;
    // Without steps there is a new value on every frame of a drag.
    let stepless = node.kind == WidgetKind::Slider && node.control.is_some_and(|control| control.step == 0.0);
    node.haptic.filter(|_| !stepless)
}

/// A native Android widget event queued for dispatch into `scion-core`.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingEvent {
    /// Registered Rust handler ID from `MutationOp::BindEvent`.
    pub handler_id: HandlerId,
    /// Event payload (`EventPayload::Click`, `EventPayload::Text`, etc.).
    pub payload: EventPayload,
}

/// FIFO queue marshaling Android listener callbacks into [`Runtime::dispatch_event`].
#[derive(Clone, Debug, Default)]
pub struct EventQueue {
    events: VecDeque<PendingEvent>,
    /// Handlers run since [`Self::take_ran`].
    ran: Vec<HandlerId>,
}

impl EventQueue {
    /// Creates an empty [`EventQueue`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueues a native Android event.
    pub fn push(&mut self, handler_id: HandlerId, payload: EventPayload) {
        self.events.push_back(PendingEvent {
            handler_id,
            payload,
        });
    }

    /// Returns the number of queued events awaiting dispatch.
    #[inline]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Returns `true` when no events are queued.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Drains events in dispatch order for an interpreted frame.
    pub fn drain_all(&mut self) -> impl Iterator<Item=PendingEvent> + '_ { self.events.drain(..) }

    /// Dispatches all queued events into `runtime`, returning the count handled.
    pub fn flush_into(&mut self, runtime: &mut Runtime) -> usize {
        let mut dispatched = 0;
        while let Some(ev) = self.events.pop_front() {
            self.ran.push(ev.handler_id);
            if runtime.dispatch_event(ev.handler_id, ev.payload) {
                dispatched += 1;
            }
        }
        dispatched
    }

    /// Takes the handlers events were dispatched to since the last call.
    fn take_ran(&mut self) -> Vec<HandlerId> {
        std::mem::take(&mut self.ran)
    }
}

/// Appends one [`OP_MOTION`] record per command to `batch`.
pub fn pack_motions(batch: &mut PackedBatch, commands: &[MotionCommand]) {
    for cmd in commands {
        let (hi, lo) = node_id_to_i32_pair(cmd.node);
        let haptic = cmd.haptic.map_or(-1, haptic_style_to_code);
        let mut aux = (0, 0);
        let mut aux2 = (0, 0);
        let mut f = [0.0f32; MOTION_FLOATS];
        let mut tail: Vec<f32> = Vec::new();
        let kind = match &cmd.kind {
            MotionKind::Pop { peak } => {
                f[0] = *peak;
                1
            }
            MotionKind::RollText { up } => {
                f[0] = if *up { 1.0 } else { 0.0 };
                2
            }
            MotionKind::Shake => 3,
            MotionKind::Pulse { period_ms, delay_ms, min_opacity } => {
                f[0] = *period_ms as f32;
                f[1] = *delay_ms as f32;
                f[2] = *min_opacity;
                4
            }
            MotionKind::StopPulse => 5,
            MotionKind::Animate { to, spring } => {
                f = [
                    to.translate_x,
                    to.translate_y,
                    to.scale,
                    to.rotation_rad,
                    to.opacity,
                    spring.response,
                    spring.damping_ratio,
                ];
                6
            }
            MotionKind::Entrance { delay_ms, offset_y, from_scale, spring } => {
                f[0] = *delay_ms as f32;
                f[1] = *offset_y;
                f[2] = *from_scale;
                f[3] = spring.response;
                f[4] = spring.damping_ratio;
                7
            }
            MotionKind::GradientFill { start, end, angle_deg } => {
                aux = (*start as i32, *end as i32);
                f[0] = *angle_deg;
                10
            }
            MotionKind::VectorPath { points, stroke, width, fill } => {
                aux = (points.len() as i32, *stroke as i32);
                aux2 = (fill.unwrap_or(0) as i32, i32::from(fill.is_some()));
                f[0] = *width;
                tail = points.iter().flat_map(|(x, y)| [*x, *y]).collect();
                11
            }
            MotionKind::Arc { progress, track, color, width } => {
                aux = (*track as i32, *color as i32);
                f[0] = *progress;
                f[1] = *width;
                12
            }
            MotionKind::Shader { preset, colors, speed, intensity } => {
                aux = (colors[0] as i32, colors[1] as i32);
                aux2 = (colors[2] as i32, preset.code());
                f[0] = *speed;
                f[1] = *intensity;
                13
            }
            MotionKind::Hero { from, spring } => {
                aux = node_id_to_i32_pair(*from);
                f[0] = spring.response;
                f[1] = spring.damping_ratio;
                14
            }
            MotionKind::OpenFrom { card, picture, spring } => {
                aux = node_id_to_i32_pair(*card);
                // No picture is the page itself.
                aux2 = node_id_to_i32_pair(picture.unwrap_or(cmd.node));
                f[0] = spring.response;
                f[1] = spring.damping_ratio;
                23
            }
            MotionKind::CloseInto { spring } => {
                f[0] = spring.response;
                f[1] = spring.damping_ratio;
                24
            }
            MotionKind::TouchFeedback { style, color } => {
                aux = (style.code(), *color as i32);
                15
            }
            MotionKind::RubberBand { horizontal, limit, spring } => {
                aux = (i32::from(*horizontal), 0);
                f[0] = *limit;
                f[1] = spring.response;
                f[2] = spring.damping_ratio;
                16
            }
            // A card is pulled down on iOS. Here the system's back gesture closes it, as it does any
            // screen, and the runner has to know that there is one to close.
            // The one of a stack is told when a finger takes it, so that it shows the screen under it.
            MotionKind::BackGesture { .. } | MotionKind::DismissGesture { .. } => {
                aux.0 = 1;
                17
            }
            MotionKind::PredictiveBack => 17,
            MotionKind::EndBackGesture => 20,
            MotionKind::Anchor { anchor, gap } => {
                aux = node_id_to_i32_pair(*anchor);
                f[0] = *gap;
                18
            }
            MotionKind::ScrollTo { y, animated } => {
                f[0] = *y;
                f[1] = if *animated { 1.0 } else { 0.0 };
                19
            }
            MotionKind::ScrollToX { x, animated } => {
                f[0] = *x;
                f[1] = if *animated { 1.0 } else { 0.0 };
                21
            }
            MotionKind::AttachSwipeRow { content, actions_width } => {
                aux = node_id_to_i32_pair(*content);
                f[0] = *actions_width;
                8
            }
            MotionKind::AttachParallax { header, title, header_height } => {
                aux = node_id_to_i32_pair(*header);
                if let Some(t) = title {
                    aux2 = node_id_to_i32_pair(*t);
                    f[1] = 1.0;
                }
                f[0] = *header_height;
                9
            }
        };
        batch
            .opcodes
            .extend_from_slice(&[OP_MOTION, hi, lo, kind, haptic, aux.0, aux.1, aux2.0, aux2.1]);
        batch.floats.extend_from_slice(&f);
        batch.floats.extend_from_slice(&tail);
    }
}

impl AndroidFramePacker {
    /// Entrance commands for nodes that opted into `entrance_stagger` and were just framed for
    /// the first time or re-shown in `ops` (fade + 12pt rise + `0.97 -> 1.0`, gentle spring).
    pub fn entrance_motions(&mut self, ops: &[MutationOp], runtime: &Runtime) -> Vec<MotionCommand> {
        let mut out = Vec::new();
        for op in ops {
            let id = match op {
                MutationOp::SetVisibility { id, hidden: false, .. } => {
                    self.entered.remove(id);
                    *id
                }
                MutationOp::SetFrame { id, .. } => *id,
                _ => continue,
            };
            let Some((index, delay)) = runtime.get_node(id).and_then(|n| n.entrance_stagger) else {
                continue;
            };
            if self.entered.insert(id) {
                out.push(MotionCommand {
                    node: id,
                    kind: scion_layout::motion::staggered_entrance(index, delay),
                    haptic: None,
                });
            }
        }
        out
    }
}

/// Runs one complete deterministic Android frame pass (drain events -> flush core ops ->
/// recompute `taffy` geometry -> pack into 3 primitive arrays).
pub fn flush_frame_batch(
    runtime: &mut Runtime,
    layout: &mut LayoutEngine,
    measurer: &mut impl TextMeasurer,
    events: &mut EventQueue,
    packer: &mut AndroidFramePacker,
) -> PackedBatch {
    flush_frame_batch_with_motion(runtime, layout, measurer, events, packer, None)
}

/// Like [`flush_frame_batch`], reconciling style/visibility ops against a live [`MotionEngine`] so
/// the engine and active gestures remain the single owner of every animated property.
pub fn flush_frame_batch_with_motion(
    runtime: &mut Runtime,
    layout: &mut LayoutEngine,
    measurer: &mut impl TextMeasurer,
    events: &mut EventQueue,
    packer: &mut AndroidFramePacker,
    mut motion_engine: Option<&mut scion_core::MotionEngine>,
) -> PackedBatch {
    #[cfg(any(debug_assertions, feature = "devtools"))]
    use scion_core::devtools::{Stage, StageTimer};
    #[cfg(any(debug_assertions, feature = "devtools"))]
    let timer = StageTimer::start(Stage::RustState);
    events.flush_into(runtime);
    let mut ops = runtime.flush_mutations();
    #[cfg(any(debug_assertions, feature = "devtools"))]
    let _ = timer.stop();
    #[cfg(any(debug_assertions, feature = "devtools"))]
    let timer = StageTimer::start(Stage::TaffyLayout);
    if runtime.is_layout_dirty() || !ops.is_empty() {
        scion_layout::register_fonts(&ops, measurer);
        let layout_ops = layout.compute(runtime, measurer);
        ops.extend(layout_ops);
    }
    if let Some(engine) = motion_engine.as_deref_mut() {
        engine.reconcile(&mut ops);
    }
    #[cfg(any(debug_assertions, feature = "devtools"))]
    let _ = timer.stop();
    #[cfg(any(debug_assertions, feature = "devtools"))]
    let timer = StageTimer::start(Stage::WireEncode);
    packer.set_scale_factor(runtime.viewport().scale_factor);
    let mut batch = packer.pack_frame_of(&ops, runtime);
    attach_root(&mut batch, &ops, runtime);
    let ran = events.take_ran();
    if !(ops.is_empty() && ran.is_empty()) {
        packer.pack_requests(&mut batch, runtime, &ran);
    }
    // Kinetic motion rides the same single JNI crossing, after the frame's ops.
    let mut motions = packer.entrance_motions(&ops, runtime);
    motions.extend(scion_layout::motion::drain());
    if let Some(engine) = motion_engine {
        motions.retain(|cmd| match cmd.kind {
            // The setting that reduces motion here makes the system's own animators take no time, so
            // the fade that is left of an entrance has to be the engine's.
            MotionKind::Entrance { .. } if scion_layout::motion::reduced_motion() => {
                engine.enter(cmd.node, &scion_core::Preset::FadeIn, (0.0, 0.0));
                false
            }
            MotionKind::Pop { .. }
            | MotionKind::Shake
            | MotionKind::Animate { .. }
            | MotionKind::Entrance { .. } => engine.lend(cmd.node, true, true),
            MotionKind::Pulse { .. } => engine.lend(cmd.node, false, true),
            _ => true,
        });
    }
    pack_motions(&mut batch, &motions);
    #[cfg(any(debug_assertions, feature = "devtools"))]
    {
        let _ = timer.stop();
        scion_core::devtools::record_ops(&ops, runtime.node_count());
        scion_core::devtools::stream_ops(scion_core::devtools::FRAMES.latest_frame() + 1, &ops);
    }
    batch
}

/// Puts a new root in the activity's container, for which the null id stands. Java does that itself
/// for a `Screen`; a root of any other kind has no parent to appear in.
fn attach_root(batch: &mut PackedBatch, ops: &[MutationOp], runtime: &Runtime) {
    let is_new_root = |op: &MutationOp| {
        matches!(op, MutationOp::CreateView { id, kind } if Some(*id) == runtime.root() && *kind != WidgetKind::Screen)
    };
    if let Some(root) = runtime.root()
        && ops.iter().any(is_new_root)
    {
        let (parent_hi, parent_lo) = node_id_to_i32_pair(NodeId::default());
        let (hi, lo) = node_id_to_i32_pair(root);
        // Below any screen built beside it, as the order of creation has it.
        batch.opcodes.extend_from_slice(&[OP_ATTACH_CHILD, parent_hi, parent_lo, hi, lo, 0]);
    }
}

/// Most text [`StringInterner`] remembers, so that text which is never repeated does not pile up.
const MAX_INTERNED_BYTES: usize = 16 << 20;

/// Rough cost of remembering a string, besides its text.
const INTERNED_OVERHEAD: usize = 64;

/// Monotonic, persistent string-interning table for the Android JNI flusher (zero-GC string path).
///
/// `scion-core` emits a fresh per-frame [`PackedBatch::strings`] table whose entries are referenced
/// by *local* slot index from the opcode stream. Re-marshaling the full UTF-8 text of every string
/// every frame — list labels, route titles, and large base64 image payloads — allocates a Java
/// `String` per slot per frame and thrashes the ART garbage collector.
///
/// [`StringInterner`] assigns each distinct string a stable monotonic id the first time it is seen.
/// [`StringInterner::encode_table`] turns a per-frame local table into a parallel `string_ids`
/// stream using a sign-bit sentinel, so the Kotlin side can cache each string by id:
///
/// - a **non-negative** entry `id` means "this slot carries a *new* string — cache it under `id`";
///   the matching `string_values` slot carries the UTF-8 text.
/// - a **negative** entry `-(id + 1)` means "this slot already crossed the boundary — reuse the
///   value cached under `id`"; the matching `string_values` slot is left empty and ignored.
///
/// The Android `ScionViewMounter` keeps the mirror `id -> String` cache (plus an `id -> Bitmap`
/// cache for decoded images keyed by the same id), so a given string — including a base64 image
/// payload — rarely crosses the JNI boundary twice.
///
/// Ids occupy 31 bits (the sign bit is the sentinel). [`StringInterner::reset`] clears the table when a new
/// `ScionActivity` / `ScionViewMounter` pair is created so both sides start empty together.
#[derive(Clone, Debug, Default)]
pub struct StringInterner {
    ids: HashMap<String, u32>,
    /// The pictures sent, under [`fingerprint`]. They are compared whole, so two are never taken for one.
    pictures: HashMap<u64, Vec<(Vec<u8>, u32)>>,
    next: u32,
    bytes: usize,
}

impl StringInterner {
    /// Creates an empty [`StringInterner`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears every interned id, resetting the monotonic counter to zero. Called on `nativeInit`
    /// so the Rust table and the freshly-created Kotlin cache start in lock-step.
    pub fn reset(&mut self) {
        self.ids.clear();
        self.pictures.clear();
        self.next = 0;
        self.bytes = 0;
    }

    /// Returns the number of distinct strings currently interned.
    #[inline]
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Returns `true` when no strings have been interned yet.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Returns `(id, is_new)` for `text`, assigning a fresh monotonic id on first sight.
    pub fn intern(&mut self, text: &str) -> (u32, bool) {
        if let Some(&id) = self.ids.get(text) {
            return (id, false);
        }
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        self.bytes += text.len() + INTERNED_OVERHEAD;
        self.ids.insert(text.to_owned(), id);
        (id, true)
    }

    /// [`Self::intern`] for a picture, which is compared as the bytes it is. Writing it as text first, only to find that it
    /// was sent long ago, was most of what a list of pictures cost.
    fn intern_picture(&mut self, bytes: &[u8]) -> (u32, bool) {
        let known = self.pictures.entry(fingerprint(bytes)).or_default();
        if let Some((_, id)) = known.iter().find(|(sent, _)| sent == bytes) {
            return (*id, false);
        }
        let id = self.next;
        known.push((bytes.to_vec(), id));
        self.next = self.next.wrapping_add(1);
        self.bytes += base64_len(bytes.len()) + INTERNED_OVERHEAD;
        (id, true)
    }

    /// [`Self::encode_table`] for a whole batch, whose pictures stand in slots of its string table.
    pub fn encode_batch(&mut self, batch: &PackedBatch) -> Vec<i32> {
        if self.bytes > MAX_INTERNED_BYTES {
            self.reset();
        }
        let slots = batch.strings.iter().enumerate();
        slots
            .map(|(slot, text)| match batch.picture(slot) {
                Some(bytes) => signed(self.intern_picture(bytes)),
                None => signed(self.intern(text)),
            })
            .collect()
    }

    /// Encodes a per-frame local string table into a parallel `string_ids` stream (see the type
    /// docs for the sentinel contract). Result index `i` corresponds to local slot `i` of
    /// `strings`; a non-negative entry marks a slot whose value must be marshaled this frame.
    ///
    /// A table past [`MAX_INTERNED_BYTES`] starts over. The ids it hands out again arrive marked as
    /// new, so the Kotlin side overwrites the strings they used to name.
    pub fn encode_table(&mut self, strings: &[String]) -> Vec<i32> {
        if self.bytes > MAX_INTERNED_BYTES {
            self.reset();
        }
        strings.iter().map(|text| signed(self.intern(text))).collect()
    }
}

/// An id as it goes over the wire: negative for one that Java has.
const fn signed((id, is_new): (u32, bool)) -> i32 {
    let id = id as i32;
    if is_new { id } else { -id - 1 }
}

/// Tells most pictures apart without reading all of them: the length, and eight bytes from each of nine places.
fn fingerprint(bytes: &[u8]) -> u64 {
    let step = (bytes.len() / 8).max(8);
    let places = bytes.chunks(step).chain(bytes.rchunks(8).take(1));
    places.fold(bytes.len() as u64, |hash, place| {
        let word = place.iter().take(8).fold(0u64, |word, byte| (word << 8) | u64::from(*byte));
        (hash.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95)
    })
}

#[cfg(test)]
mod adversarial_tests {
    //! Adversarial malformed-input hardening for the Android 3-buffer packed-array decoder.
    //! Every decode path must return a typed [`PackError`] (never panic, OOB-index, or OOM).
    use super::*;

    fn batch(opcodes: Vec<i32>, floats: Vec<f32>, strings: Vec<String>) -> PackedBatch {
        PackedBatch {
            opcodes,
            floats,
            strings,
            ..PackedBatch::default()
        }
    }

    #[test]
    fn unknown_opcode_is_rejected() {
        let b = batch(vec![9999], vec![], vec![]);
        assert_eq!(unpack_batch(&b), Err(PackError::UnknownOpcode(9999)));
    }

    #[test]
    fn truncated_opcode_arguments_error_without_panicking() {
        // OP_CREATE_VIEW needs id(hi,lo) + kind = 3 trailing ints; supply only 1.
        let b = batch(vec![OP_CREATE_VIEW, 7], vec![], vec![]);
        assert_eq!(unpack_batch(&b), Err(PackError::UnexpectedEndOfOpcodes));
    }

    #[test]
    fn truncated_float_stream_errors() {
        // OP_SET_FRAME consumes 4 floats + a transition tag; provide the ints but no floats.
        let b = batch(vec![OP_SET_FRAME, 1, 0], vec![], vec![]);
        assert_eq!(unpack_batch(&b), Err(PackError::UnexpectedEndOfFloats));
    }

    #[test]
    fn out_of_bounds_string_index_is_rejected() {
        // OP_SET_TEXT: id(hi,lo) + string index -> index 5 into an empty string table.
        let b = batch(vec![OP_SET_TEXT, 1, 0, 5], vec![], vec![]);
        assert_eq!(unpack_batch(&b), Err(PackError::InvalidStringIndex(5)));
    }

    #[test]
    fn negative_string_index_is_rejected() {
        let b = batch(vec![OP_SET_TEXT, 1, 0, -3], vec![], vec![]);
        assert_eq!(unpack_batch(&b), Err(PackError::InvalidStringIndex(-3)));
    }

    #[test]
    fn overflow_sheet_count_does_not_oom_and_errors_cleanly() {
        // sheet_id index 0, animated=0, detent count = i32::MAX, zero floats available.
        let b = batch(
            vec![OP_PRESENT_SHEET, 0, 0, i32::MAX],
            vec![],
            vec!["s".to_string()],
        );
        // Must not attempt to allocate billions of f32s; must surface a clean EOF error.
        assert_eq!(unpack_batch(&b), Err(PackError::UnexpectedEndOfFloats));
    }

    #[test]
    fn negative_sheet_count_is_rejected() {
        let b = batch(
            vec![OP_PRESENT_SHEET, 0, 0, -1],
            vec![],
            vec!["s".to_string()],
        );
        assert_eq!(unpack_batch(&b), Err(PackError::InvalidLength(-1)));
    }

    #[test]
    fn unknown_widget_kind_is_rejected() {
        let b = batch(vec![OP_CREATE_VIEW, 1, 0, 42], vec![], vec![]);
        assert_eq!(unpack_batch(&b), Err(PackError::UnknownWidgetKind(42)));
    }

    #[test]
    fn unknown_transition_mode_is_rejected() {
        // SET_FRAME id + 4 floats consumed, then transition mode tag = 7 (invalid).
        let b = batch(
            vec![OP_SET_FRAME, 1, 0, 7, 0],
            vec![0.0, 0.0, 0.0, 0.0],
            vec![],
        );
        assert_eq!(unpack_batch(&b), Err(PackError::UnknownTransitionMode(7)));
    }

    #[test]
    fn out_of_bounds_blob_index_is_rejected() {
        // OP_REGISTER_FONT: family idx 0, weight 0, blob idx 9 into empty blob table.
        let b = batch(
            vec![OP_REGISTER_FONT, 0, 0, 9],
            vec![],
            vec!["Inter".to_string()],
        );
        assert_eq!(unpack_batch(&b), Err(PackError::InvalidBlobIndex(9)));
    }

    #[test]
    fn trailing_garbage_opcode_after_valid_op_is_rejected() {
        // A valid DismissSheet (animated=0) followed by an unknown trailing opcode.
        let b = batch(vec![OP_DISMISS_SHEET, 0, 777], vec![], vec![]);
        assert_eq!(unpack_batch(&b), Err(PackError::UnknownOpcode(777)));
    }

    #[test]
    fn empty_batch_decodes_to_no_ops() {
        assert_eq!(unpack_batch(&batch(vec![], vec![], vec![])), Ok(Vec::new()));
    }
}

#[cfg(test)]
mod engine_motion_tests {
    use super::*;
    use scion_core::{Preset, SpringConfig};

    fn node(n: i32) -> NodeId {
        node_id_from_i32_pair(0, n)
    }

    fn frame_op(id: NodeId, x: f32, y: f32) -> MutationOp {
        MutationOp::SetFrame { id, x, y, width: 100.0, height: 40.0, transition: None }
    }

    #[test]
    fn a_created_view_is_reported_once_so_an_entrance_cannot_replay() {
        let mut packer = AndroidFramePacker::new();
        let id = node(1);
        packer.pack_frame(&[MutationOp::CreateView { id, kind: WidgetKind::View }]);
        assert_eq!(packer.take_created(), vec![id]);
        // A later flush that merely re-frames the node must not look like a fresh mount.
        packer.pack_frame(&[frame_op(id, 0.0, 0.0)]);
        assert!(packer.take_created().is_empty());
    }

    #[test]
    fn a_node_with_an_exit_keeps_its_view_mounted_instead_of_being_destroyed() {
        let mut packer = AndroidFramePacker::new();
        let id = node(2);
        packer.pack_frame(&[
            MutationOp::CreateView {
                id,
                kind: WidgetKind::View,
            },
            MutationOp::SetVisibility {
                id,
                hidden: false,
                opacity: 0.5,
                transition: None,
            },
            frame_op(id, 0.0, 0.0),
        ]);
        let _ = packer.take_created();
        assert_eq!(
            packer.node_opacity(id),
            0.5,
            "an entrance fades to the node's own opacity"
        );
        packer.register_exit(id, Preset::FadeOut);

        // As the runtime sends it: out of its parent first.
        let batch = packer.pack_frame(&[MutationOp::DetachChild { parent: node(1), child: id }, MutationOp::DestroyView { id }]);
        let ops = unpack_batch(&batch).expect("decodes");
        assert!(!ops.iter().any(|op| matches!(op, MutationOp::DetachChild { .. })), "nobody sees a view that is nowhere");
        assert!(
            !ops.iter().any(|op| matches!(op, MutationOp::DestroyView { .. })),
            "the view must survive the frame so the exit has something to animate"
        );
        assert!(packer.take_destroyed().is_empty(), "it is not gone yet, so motion is not stopped");

        let pending = packer.take_pending_ghost_exits();
        assert_eq!(pending.len(), 1);
        let (ghost, _, size, opacity) = &pending[0];
        assert_eq!(ghost.0, id);
        assert_eq!(
            *size,
            (100.0, 40.0),
            "the preset resolves against the node's own bounds"
        );
        assert_eq!(*opacity, 0.5, "the exit fades from the node's own opacity");
        assert_eq!(
            packer.node_opacity(id),
            1.0,
            "a recycled id must not inherit the opacity"
        );
    }

    /// Java has the words for a screen reader, and whether a view turns or hears a double tap.
    #[test]
    fn a_zoom_that_is_set_up_otherwise_is_bound_again() {
        let (mut packer, config) = (AndroidFramePacker::new(), scion_core::ZoomMotionConfig::new());
        packer.register_zoom_motion(node(3), config.clone());
        assert_eq!(packer.take_pending_gesture_binds().len(), 1);
        packer.register_zoom_motion(node(3), config.clone());
        assert!(packer.take_pending_gesture_binds().is_empty(), "nothing is new");
        packer.register_zoom_motion(node(3), config.actions("Näher", "Zurück"));
        assert_eq!(packer.take_pending_gesture_binds().len(), 1, "other words");
    }

    #[test]
    fn a_node_without_an_exit_is_destroyed_and_reported_for_motion_teardown() {
        let mut packer = AndroidFramePacker::new();
        let id = node(3);
        packer.pack_frame(&[MutationOp::CreateView { id, kind: WidgetKind::View }]);
        let batch = packer.pack_frame(&[MutationOp::DestroyView { id }]);
        let ops = unpack_batch(&batch).expect("decodes");
        assert!(ops.iter().any(|op| matches!(op, MutationOp::DestroyView { .. })));
        assert_eq!(packer.take_destroyed(), vec![id]);
        assert!(packer.take_pending_ghost_exits().is_empty());
    }

    #[test]
    fn a_moved_node_with_a_layout_transition_queues_an_inverted_flip() {
        let mut packer = AndroidFramePacker::new();
        let id = node(4);
        packer.pack_frame(&[
            MutationOp::CreateView { id, kind: WidgetKind::View },
            frame_op(id, 0.0, 0.0),
        ]);
        packer.register_layout_transition(id, SpringConfig::default());
        assert!(packer.take_pending_flips().is_empty(), "registering alone animates nothing");

        packer.pack_frame(&[frame_op(id, 0.0, 60.0)]);
        let flips = packer.take_pending_flips();
        assert_eq!(flips.len(), 1, "the move queues exactly one play-back");
        let (flipped, pre, post, _) = flips[0];
        assert_eq!(flipped, id);
        let inverted = scion_core::MotionEngine::new().flip_from_pose(id, pre, post);
        // The view is already at y=60, so the inversion puts it visually back at y=0.
        assert!(inverted.translate_y < 0.0, "inverted delta, got {}", inverted.translate_y);
    }

    #[test]
    fn a_ghost_is_placed_under_its_new_parent_and_forgotten_once_released() {
        let (id, root, ghost) = (node(7), node(8), node(9));
        let mut packer = AndroidFramePacker::new();
        packer.pack_frame(&[
            MutationOp::CreateView { id, kind: WidgetKind::View },
            frame_op(id, 10.0, 30.0),
        ]);
        packer.register_exit(id, Preset::FadeOut);
        // What a rebuild packs: registrations go first, so nothing is withheld for them.
        packer.reset_motion_for_rebuild();
        let retained = MutationOp::RetainGhost { id, ghost };
        let teardown = packer.pack_frame(std::slice::from_ref(&retained));
        assert_eq!(unpack_batch(&teardown).expect("decodes"), vec![retained]);
        assert!(packer.take_pending_ghost_exits().is_empty(), "the pool owns this exit");

        // The next tree gets a fresh packer, then the ghost is placed in it.
        let mut packer = AndroidFramePacker::new();
        packer.pack_frame(&[
            MutationOp::CreateView { id: root, kind: WidgetKind::View },
            frame_op(root, 4.0, 20.0),
        ]);
        let placed = packer.pack_frame(&[
            MutationOp::AttachChild { parent: root, child: ghost, index: 0 },
            frame_op(ghost, 10.0, 30.0),
        ]);
        let ops = unpack_batch(&placed).expect("decodes");
        assert!(ops.contains(&frame_op(ghost, 6.0, 10.0)), "parent-relative: {ops:?}");

        packer.release_ghosts(&[scion_core::GhostId(ghost)]);
        let moved = packer.pack_frame(&[frame_op(root, 4.0, 50.0)]);
        assert_eq!(unpack_batch(&moved).expect("decodes"), vec![frame_op(root, 4.0, 50.0)]);
    }

    #[test]
    fn a_resized_node_inverts_about_the_centre_android_scales_from() {
        let mut packer = AndroidFramePacker::new();
        let id = node(4);
        let sized = |height| MutationOp::SetFrame { id, x: 0.0, y: 0.0, width: 100.0, height, transition: None };
        packer.pack_frame(&[MutationOp::CreateView { id, kind: WidgetKind::View }, sized(60.0)]);
        packer.register_layout_transition(id, SpringConfig::default());
        packer.pack_frame(&[sized(160.0)]);
        let (_, pre, post, _) = packer.take_pending_flips()[0];
        let inverted = scion_core::MotionEngine::new().flip_from_pose(id, pre, post);
        let top = 80.0 + inverted.translate_y - 80.0 * inverted.scale_y;
        assert!(top.abs() < 1e-3, "the top edge never moved in layout, but it shows at {top}");
    }

    #[test]
    fn a_node_that_did_not_move_queues_no_flip() {
        let mut packer = AndroidFramePacker::new();
        let id = node(5);
        packer.pack_frame(&[
            MutationOp::CreateView { id, kind: WidgetKind::View },
            frame_op(id, 10.0, 10.0),
        ]);
        packer.register_layout_transition(id, SpringConfig::default());
        packer.pack_frame(&[frame_op(id, 10.0, 10.0)]);
        assert!(packer.take_pending_flips().is_empty(), "an unchanged frame is not a transition");
    }

    #[test]
    fn destroying_a_node_forgets_the_policies_registered_for_it() {
        let mut packer = AndroidFramePacker::new();
        let id = node(6);
        packer.pack_frame(&[
            MutationOp::CreateView { id, kind: WidgetKind::View },
            frame_op(id, 0.0, 0.0),
        ]);
        packer.register_layout_transition(id, SpringConfig::default());
        packer.pack_frame(&[MutationOp::DestroyView { id }]);
        let _ = packer.take_pending_flips();

        // A recycled slot must not inherit the dead node's FLIP spring.
        packer.pack_frame(&[
            MutationOp::CreateView { id, kind: WidgetKind::View },
            frame_op(id, 0.0, 0.0),
        ]);
        packer.pack_frame(&[frame_op(id, 0.0, 99.0)]);
        assert!(packer.take_pending_flips().is_empty(), "the policy died with the node");
    }
}

#[cfg(test)]
mod motion_wire_tests {
    use super::*;
    use scion_layout::motion::{MotionTransform, Spring};

    #[test]
    fn motion_records_have_fixed_width_and_are_skipped_by_unpack() {
        let id = node_id_from_i32_pair(1, 7);
        let mut batch = pack_raw(&[MutationOp::PerformHaptic { style: HapticStyle::Light }]);
        pack_motions(
            &mut batch,
            &[
                MotionCommand { node: id, kind: MotionKind::Pop { peak: 1.32 }, haptic: Some(HapticStyle::Medium) },
                MotionCommand {
                    node: id,
                    kind: MotionKind::Animate { to: MotionTransform::IDENTITY, spring: Spring::bouncy() },
                    haptic: None,
                },
                MotionCommand {
                    node: id,
                    kind: MotionKind::AttachParallax { header: id, title: Some(id), header_height: 220.0 },
                    haptic: None,
                },
                MotionCommand {
                    node: id,
                    kind: MotionKind::VectorPath {
                        points: vec![(0.0, 1.0), (0.5, 0.2), (1.0, 0.6)],
                        stroke: 0x0F76_6EFF,
                        width: 2.0,
                        fill: None,
                    },
                    haptic: None,
                },
            ],
        );
        assert_eq!(batch.floats.len(), 4 * MOTION_FLOATS + 6);
        let decoded = unpack_batch(&batch).expect("decodes");
        assert_eq!(decoded, vec![MutationOp::PerformHaptic { style: HapticStyle::Light }]);
    }

    /// `ANIMATOR_DURATION_SCALE` of 0 is how Android asks for less motion, and with it an animator of the
    /// runner is over as it starts. What is left of an entrance has to be stepped by the engine.
    #[test]
    fn a_staggered_entrance_is_the_runners_until_motion_is_reduced() {
        for reduced in [false, true] {
            scion_layout::motion::set_reduced_motion(reduced);
            let mut rt = Runtime::new();
            let mut tile = NodeId::default();
            rt.build(|cx| {
                cx.screen(|cx| tile = cx.view(|_| {}).height(40.0).entrance_stagger(2, 50).id());
            });
            let mut engine = scion_core::MotionEngine::new();
            engine.set_system_reduce_motion(reduced);
            let batch = flush_frame_batch_with_motion(
                &mut rt,
                &mut LayoutEngine::new(),
                &mut scion_layout::MockTextMeasurer::new(),
                &mut EventQueue::default(),
                &mut AndroidFramePacker::new(),
                Some(&mut engine),
            );
            scion_layout::motion::set_reduced_motion(false);
            let (hi, lo) = node_id_to_i32_pair(tile);
            let sent = batch.opcodes.windows(4).any(|op| op == [OP_MOTION, hi, lo, 7]);
            assert_eq!((sent, engine.is_idle()), (!reduced, !reduced));
            if reduced {
                engine.step(1.0 / 60.0);
                let first = *engine.pose(tile).unwrap();
                assert!(first.opacity > 0.0 && first.opacity < 0.5 && first.translate_y == 0.0, "{first:?}");
            }
        }
    }

    /// The runner did nothing with a card's own gesture, so with a card on top it had nothing to go
    /// back to, gave Back to the system, and the app closed with the card still open.
    #[test]
    fn back_is_the_way_out_of_a_card_as_of_any_screen() {
        let node = node_id_from_i32_pair(3, 5);
        let record = |kind| {
            let mut batch = PackedBatch::default();
            pack_motions(&mut batch, &[MotionCommand { node, kind, haptic: None }]);
            batch.opcodes
        };
        assert_eq!(
            record(MotionKind::DismissGesture { beneath: Some(node) }),
            record(MotionKind::BackGesture { beneath: Some(node) })
        );
    }

    #[test]
    fn hero_record_carries_source_and_spring() {
        let (to, from) = (node_id_from_i32_pair(3, 5), node_id_from_i32_pair(7, 11));
        let mut batch = PackedBatch::default();
        pack_motions(
            &mut batch,
            &[MotionCommand { node: to, kind: MotionKind::Hero { from, spring: Spring::sheet() }, haptic: None }],
        );
        assert_eq!(batch.opcodes, vec![OP_MOTION, 3, 5, 14, -1, 7, 11, 0, 0]);
        assert_eq!(&batch.floats[..2], &[Spring::sheet().response, Spring::sheet().damping_ratio]);
        assert_eq!(unpack_batch(&batch).expect("decodes"), vec![]);
    }

    #[test]
    fn a_page_knows_the_card_it_came_from_and_its_picture() {
        let (page, card, picture) = (node_id_from_i32_pair(3, 5), node_id_from_i32_pair(7, 11), node_id_from_i32_pair(9, 13));
        let spring = Spring::sheet();
        let mut batch = PackedBatch::default();
        let command = |kind| MotionCommand { node: page, kind, haptic: None };
        pack_motions(
            &mut batch,
            &[
                command(MotionKind::OpenFrom { card, picture: Some(picture), spring }),
                command(MotionKind::OpenFrom { card, picture: None, spring }),
                command(MotionKind::CloseInto { spring }),
            ],
        );
        assert_eq!(batch.opcodes[..9], [OP_MOTION, 3, 5, 23, -1, 7, 11, 9, 13]);
        assert_eq!(batch.opcodes[9..18], [OP_MOTION, 3, 5, 23, -1, 7, 11, 3, 5]);
        assert_eq!(batch.opcodes[18..], [OP_MOTION, 3, 5, 24, -1, 0, 0, 0, 0]);
        assert_eq!(&batch.floats[..2], &[spring.response, spring.damping_ratio]);
    }

    #[test]
    fn shader_record_carries_full_palette_and_preset() {
        use scion_layout::motion::ShaderPreset;
        let id = node_id_from_i32_pair(3, 9);
        let mut batch = PackedBatch::default();
        pack_motions(
            &mut batch,
            &[MotionCommand {
                node: id,
                kind: MotionKind::Shader {
                    preset: ShaderPreset::SpecularFoil,
                    colors: [0xFF00_80FF, 0x1020_30FF, 0xFFFF_FF80],
                    speed: 0.5,
                    intensity: 0.8,
                },
                haptic: None,
            }],
        );
        // [OP_MOTION, hi, lo, kind, haptic, c0, c1, c2, preset]
        assert_eq!(
            batch.opcodes,
            vec![
                OP_MOTION,
                3,
                9,
                13,
                -1,
                0xFF00_80FF_u32 as i32,
                0x1020_30FF,
                0xFFFF_FF80_u32 as i32,
                ShaderPreset::SpecularFoil.code(),
            ]
        );
        assert_eq!(&batch.floats[..2], &[0.5, 0.8]);
        assert_eq!(batch.floats.len(), MOTION_FLOATS);
        assert_eq!(unpack_batch(&batch).expect("decodes"), vec![]);
    }
}

#[cfg(test)]
mod opcode_contract_tests {
    use super::*;

    /// `(name, value)` for every `pub const OP_*` in this file.
    fn rust_opcodes() -> Vec<(String, i32)> {
        let src = include_str!("pack.rs");
        src.lines()
            .filter_map(|l| l.trim().strip_prefix("pub const OP_"))
            .filter_map(|rest| {
                let (name, value) = rest.split_once(": i32 = ")?;
                Some((format!("OP_{name}"), value.trim_end_matches(';').parse().ok()?))
            })
            .collect()
    }

    #[test]
    fn mutation_opcodes_are_unique_strictly_ordered_and_below_motion() {
        let ops = rust_opcodes();
        assert!(ops.len() >= 33, "found only {} opcodes", ops.len());
        let values: Vec<i32> = ops.iter().map(|(_, v)| *v).collect();
        let mut sorted = values.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), values.len(), "duplicate opcode ids: {ops:?}");
        let beside = ["OP_MOTION", "OP_SET_TAG", "OP_NATIVE", "OP_ENTRY"];
        let mutation: Vec<i32> = ops.iter().filter(|(n, _)| !beside.contains(&&n[..])).map(|(_, v)| *v).collect();
        assert!(mutation.windows(2).all(|w| w[0] < w[1]), "mutation opcodes out of order: {ops:?}");
        assert_eq!(mutation.first(), Some(&1));
        assert!(mutation.iter().all(|v| *v < 64), "64+ is for records that are not mutation ops");
        const { assert!(OP_MOTION >= 64 && OP_SET_TAG >= 64 && OP_NATIVE >= 64 && OP_ENTRY >= 64, "they live in the reserved 64+ range") };
    }

    #[test]
    fn java_mounter_opcodes_match_rust() {
        let java = include_str!("../../../templates/android-runner/src/dev/scion/runner/ScionViewMounter.java");
        let java_ops: std::collections::BTreeMap<String, i32> = java
            .lines()
            .filter_map(|l| l.trim().strip_prefix("private static final int OP_"))
            .filter_map(|rest| {
                let (name, value) = rest.split_once(" = ")?;
                Some((format!("OP_{name}"), value.trim_end_matches(';').parse().ok()?))
            })
            .collect();
        for (name, value) in rust_opcodes() {
            assert_eq!(java_ops.get(&name), Some(&value), "{name} differs between Rust and Java");
        }
        assert_eq!(java_ops.len(), rust_opcodes().len(), "Java declares extra opcodes: {java_ops:?}");
    }
}
