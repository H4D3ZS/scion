//! Packed-array JNI wire protocol, parent-relative `FrameResolver`, viewport normalization,
//! and host-testable frame cycle for `scion-android`.
//!
//! This module is 100% safe Rust and compiles on all host platforms so every `MutationOp`
//! variant and frame-packing edge case is covered by unit tests without an Android device.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use scion_core::{
    A11yRole, ContentMode, EventKind, EventPayload, FontWeight, Frame, HandlerId, HapticStyle,
    GestureOwnership, ImageSource, Insets, MutationOp, NativeViewSlot, NavigationDecision, NavigationEvent,
    NavigationPhase, NodeId, PanEvent, ProgressValue, ReturnKeyType, Runtime, ScrollAxis,
    SwipeDirection, TransitionSpec, Viewport, WebViewConfig, WebViewError, WebViewPolicy, WidgetKind,
    node_id_from_i32_pair, node_id_to_i32_pair,
};
use scion_layout::motion::{MotionCommand, MotionKind, Spring};
use scion_layout::{LayoutEngine, TextMeasurer};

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
/// floats = limit, response, damping), 17 predictive back, 18 anchor (`aux` = anchor; float = gap).
pub const OP_MOTION: i32 = 64;
/// Fixed float payload width of an [`OP_MOTION`] record.
pub const MOTION_FLOATS: usize = 7;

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
}

impl PackedBatch {
    /// Returns `true` when no mutation operations were encoded in this batch.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.opcodes.is_empty()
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
    match kind {
        WidgetKind::Screen => 0,
        WidgetKind::View => 1,
        WidgetKind::Text => 2,
        WidgetKind::Button => 3,
        WidgetKind::TextInput => 4,
        WidgetKind::ScrollView => 5,
        WidgetKind::LazyList => 6,
        WidgetKind::MetalSurface => 7,
        WidgetKind::Image => 8,
        WidgetKind::ProgressBar => 9,
        WidgetKind::Shimmer => 10,
        WidgetKind::WebView => 11,
        WidgetKind::RichTextInput => 12,
        WidgetKind::PlatformView => 13,
    }
}

/// Decodes a wire `i32` code back into a [`WidgetKind`].
#[inline]
pub const fn code_to_widget_kind(code: i32) -> Result<WidgetKind, PackError> {
    match code {
        0 => Ok(WidgetKind::Screen),
        1 => Ok(WidgetKind::View),
        2 => Ok(WidgetKind::Text),
        3 => Ok(WidgetKind::Button),
        4 => Ok(WidgetKind::TextInput),
        5 => Ok(WidgetKind::ScrollView),
        6 => Ok(WidgetKind::LazyList),
        7 => Ok(WidgetKind::MetalSurface),
        8 => Ok(WidgetKind::Image),
        9 => Ok(WidgetKind::ProgressBar),
        10 => Ok(WidgetKind::Shimmer),
        11 => Ok(WidgetKind::WebView),
        12 => Ok(WidgetKind::RichTextInput),
        13 => Ok(WidgetKind::PlatformView),
        other => Err(PackError::UnknownWidgetKind(other)),
    }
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
    let mut batch = PackedBatch::default();
    let mut string_index: HashMap<String, i32> = HashMap::new();

    for op in ops {
        encode_op(op, &mut batch, &mut string_index);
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
            let (src_kind, payload) = match source {
                ImageSource::Bytes(bytes) => (0, base64_encode(bytes)),
                ImageSource::Asset(name) => (1, name.clone()),
                ImageSource::Url(url) => (2, url.clone()),
            };
            let sidx = intern_string(&payload, batch, string_table);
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
    }
}

/// Decodes a [`PackedBatch`] back into a `Vec<MutationOp>`, validating stream bounds and tags.
pub fn unpack_batch(batch: &PackedBatch) -> Result<Vec<MutationOp>, PackError> {
    let mut ops = Vec::new();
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
                let payload = read_string(next_i32(&mut oi)?)?;
                let content_mode = code_to_content_mode(next_i32(&mut oi)?)?;
                let source = match src_kind {
                    0 => ImageSource::Bytes(base64_decode(&payload)?),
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
            other => return Err(PackError::UnknownOpcode(other)),
        }
    }

    Ok(ops)
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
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
        let list = self.children_of.entry(parent).or_default();
        if !list.contains(&child) {
            list.push(child);
        }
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

/// Stateful frame packer transforming screen-space [`MutationOp`] deltas into parent-relative
/// Android `FrameLayout` commands packed into a single [`PackedBatch`].
#[derive(Clone, Debug, Default)]
pub struct AndroidFramePacker {
    resolver: FrameResolver,
    /// The parent-relative frame last sent for each node, so a frame the view already has is
    /// not sent again (a parent move re-deriving an unchanged child, a layout pass that lands on
    /// the same snapped rectangle).
    sent_frames: HashMap<NodeId, Frame>,
    /// Nodes whose staggered entrance already played (replayed when re-shown).
    entered: std::collections::HashSet<NodeId>,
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

    /// Resolves screen-space frames into parent-relative Android dp coordinates and encodes
    /// all operations into one [`PackedBatch`].
    pub fn pack_frame(&mut self, ops: &[MutationOp]) -> PackedBatch {
        #[cfg(scion_hot)]
        self.hot.observe(ops);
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
                MutationOp::DetachChild { parent, child } => {
                    self.resolver.detach(*parent, *child);
                    resolved.push(op.clone());
                }
                MutationOp::DestroyView { id } => {
                    self.resolver.remove(*id);
                    self.sent_frames.remove(id);
                    self.web_policies.set(*id, None);
                    resolved.push(op.clone());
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
                other => resolved.push(other.clone()),
            }
        }
        self.dedup_frames(&mut resolved);
        pack_raw(&resolved)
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
            self.sent_frames.insert(*id, frame) != Some(frame)
        });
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
            if runtime.dispatch_event(ev.handler_id, ev.payload) {
                dispatched += 1;
            }
        }
        dispatched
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
            MotionKind::PredictiveBack => 17,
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
                    kind: MotionKind::Entrance {
                        delay_ms: (index as u32).min(24) * delay,
                        offset_y: 12.0,
                        from_scale: 0.97,
                        spring: Spring::gentle(),
                    },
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
        let layout_ops = layout.compute(runtime, measurer);
        ops.extend(layout_ops);
    }
    #[cfg(any(debug_assertions, feature = "devtools"))]
    let _ = timer.stop();
    #[cfg(any(debug_assertions, feature = "devtools"))]
    let timer = StageTimer::start(Stage::WireEncode);
    let mut batch = packer.pack_frame(&ops);
    // Kinetic motion rides the same single JNI crossing, after the frame's ops.
    let mut motions = packer.entrance_motions(&ops, runtime);
    motions.extend(scion_layout::motion::drain());
    pack_motions(&mut batch, &motions);
    #[cfg(any(debug_assertions, feature = "devtools"))]
    {
        let _ = timer.stop();
        scion_core::devtools::record_ops(&ops, runtime.node_count());
        scion_core::devtools::stream_ops(scion_core::devtools::FRAMES.latest_frame() + 1, &ops);
    }
    batch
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
        strings
            .iter()
            .map(|s| {
                let (id, is_new) = self.intern(s);
                let signed = id as i32;
                if is_new { signed } else { -signed - 1 }
            })
            .collect()
    }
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
            blobs: Vec::new(),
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
mod motion_wire_tests {
    use super::*;
    use scion_layout::motion::MotionTransform;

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
        let mutation: Vec<i32> = ops.iter().filter(|(n, _)| n != "OP_MOTION").map(|(_, v)| *v).collect();
        assert!(mutation.windows(2).all(|w| w[0] < w[1]), "mutation opcodes out of order: {ops:?}");
        assert_eq!(mutation.first(), Some(&1));
        assert!(mutation.iter().all(|v| *v < OP_MOTION), "OP_MOTION must sit above every mutation op");
        const { assert!(OP_MOTION >= 64, "motion records live in the reserved 64+ range") };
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
