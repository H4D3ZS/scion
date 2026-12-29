//! Pure Safe Rust compact little-endian binary wire codec for `Vec<MutationOp>`, `Viewport`,
//! `EventPayload`, `GuestEvent`, and `HostEffectRequest`.

#![forbid(unsafe_code)]

use std::fmt;

use scion_core::{
    A11yRole, A11yState, A11yTree, ContentMode, ControlStyle, Corners, Gradient, GradientShape, Shadow, SurfaceStyle, EventKind, EventPayload, FontWeight, GestureOwnership, HandlerId, HapticStyle, ImageSource,
    Insets, LayoutDirection, MutationOp, NativeViewSlot, NavigationEvent, NavigationPhase, NodeId,
    PanEvent, ProgressValue, ReturnKeyType, ScrollAxis, SwipeDirection, TransitionSpec, Viewport,
    WebViewConfig, WebViewPolicy, WidgetKind, node_id_from_u64, node_id_to_u64,
};

const MAGIC_OPS: [u8; 4] = *b"SCOP";
const MAGIC_VP: [u8; 4] = *b"SCVP";
const MAGIC_EV: [u8; 4] = *b"SCEV";
const MAGIC_FX: [u8; 4] = *b"SCFX";

/// Error returned when decoding malformed or version-mismatched binary ABI payloads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AbiError {
    /// Unexpected leading magic bytes.
    InvalidMagic,
    /// Wire payload was truncated before reading the expected fields.
    UnexpectedEof,
    /// Unknown discriminant tag for an enum variant.
    InvalidTag {
        /// Enum or structure name.
        kind: &'static str,
        /// Unexpected discriminant byte.
        tag: u8,
    },
    /// Invalid UTF-8 bytes in a string field.
    InvalidUtf8,
    /// Trailing unconsumed bytes remained after decoding a message.
    TrailingBytes(usize),
    /// A web view's URL or host allowlist failed validation.
    InvalidWebView,
    /// A mutation op carried a NaN or infinite number, which native views abort on.
    NonFinite,
    /// A batch declared more mutation ops than the decoder was told to accept.
    TooManyOps {
        /// Number of ops the batch declared.
        count: usize,
        /// Most the decoder accepts.
        max: usize,
    },
}

impl fmt::Display for AbiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic => write!(f, "invalid Scion Wasm ABI magic header"),
            Self::UnexpectedEof => write!(f, "unexpected end of Scion Wasm ABI buffer"),
            Self::InvalidTag { kind, tag } => {
                write!(f, "invalid Scion Wasm ABI tag {tag} for {kind}")
            }
            Self::InvalidUtf8 => write!(f, "invalid UTF-8 string in Scion Wasm ABI payload"),
            Self::TrailingBytes(n) => {
                write!(f, "unexpected {n} trailing bytes in Scion Wasm ABI buffer")
            }
            Self::InvalidWebView => write!(f, "invalid web view in Scion Wasm ABI payload"),
            Self::NonFinite => write!(f, "non-finite number in Scion Wasm ABI payload"),
            Self::TooManyOps { count, max } => {
                write!(f, "{count} mutation ops exceed the per-frame cap {max}")
            }
        }
    }
}

impl std::error::Error for AbiError {}

/// Dispatched native UI event passed from host into `scion_dispatch_event`.
#[derive(Clone, Debug, PartialEq)]
pub struct GuestEvent {
    /// Target event handler registered via `MutationOp::BindEvent`.
    pub handler_id: HandlerId,
    /// Native event payload.
    pub payload: EventPayload,
}

/// Sandboxed declarative effect request emitted by a Wasm guest via `host_emit_effect`.
///
/// Guests cannot invoke raw `objc2` or `JNIEnv`; instead they emit typed effect requests
/// handled by the host's `scion-platform` capabilities (e.g. `haptics`, `clipboard`, `router`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HostEffectRequest {
    /// Target capability channel (e.g. `"haptics"`, `"clipboard"`, `"secure_storage"`).
    pub channel: String,
    /// Specific action name within the channel (e.g. `"impact"`, `"set_text"`).
    pub action: String,
    /// Opaque UTF-8 JSON or binary argument payload.
    pub payload: Vec<u8>,
}

/// Capability channel for native AI host effects (`host_emit_effect`), keeping heavy native model
/// weights and Metal/Vulkan inference in the AOT host binary while `scion-ota` `.wasm` patches hot-
/// update prompts, `thinking_budget`, tool schemas, and agent state machines over-the-air.
pub const CHANNEL_AI: &str = "ai";

/// Typed native AI host effect emitted by a `.wasm` guest over [`HostEffectRequest`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostEffectKind {
    /// Streaming chat completion (`channel = "ai"`, `action = "chat_stream"`); payload is a
    /// JSON-encoded `ChatRequest`.
    AiChatStream,
    /// Embedding request (`channel = "ai"`, `action = "embed"`); payload is a JSON string array.
    AiEmbed,
}

impl HostEffectKind {
    /// The capability channel for this effect.
    pub const fn channel(self) -> &'static str {
        CHANNEL_AI
    }

    /// The action name within the channel.
    pub const fn action(self) -> &'static str {
        match self {
            HostEffectKind::AiChatStream => "chat_stream",
            HostEffectKind::AiEmbed => "embed",
        }
    }

    /// Recovers the typed AI effect kind from a decoded [`HostEffectRequest`], if it is one.
    pub fn from_request(req: &HostEffectRequest) -> Option<Self> {
        if req.channel != CHANNEL_AI {
            return None;
        }
        match req.action.as_str() {
            "chat_stream" => Some(HostEffectKind::AiChatStream),
            "embed" => Some(HostEffectKind::AiEmbed),
            _ => None,
        }
    }
}

impl HostEffectRequest {
    /// Builds a typed AI host effect request carrying `payload`.
    pub fn ai(kind: HostEffectKind, payload: Vec<u8>) -> Self {
        Self {
            channel: kind.channel().to_string(),
            action: kind.action().to_string(),
            payload,
        }
    }
}

struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn with_magic(magic: [u8; 4], capacity: usize) -> Self {
        let mut buf = Vec::with_capacity(capacity.max(8));
        buf.extend_from_slice(&magic);
        Self { buf }
    }

    #[inline]
    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    #[inline]
    fn bool(&mut self, v: bool) {
        self.buf.push(u8::from(v));
    }

    #[inline]
    fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    fn node_id(&mut self, id: NodeId) {
        self.u64(node_id_to_u64(id));
    }

    fn bytes(&mut self, data: &[u8]) {
        self.u32(data.len() as u32);
        self.buf.extend_from_slice(data);
    }

    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }

    fn opt_str(&mut self, s: Option<&str>) {
        match s {
            Some(text) => {
                self.u8(1);
                self.str(text);
            }
            None => self.u8(0),
        }
    }

    fn str_list(&mut self, items: &[String]) {
        self.u32(items.len() as u32);
        for item in items {
            self.str(item);
        }
    }

    fn transition(&mut self, t: Option<TransitionSpec>) {
        match t {
            None => self.u8(0),
            Some(spec) => {
                if let (Some(damping), Some(response)) = (spec.spring_damping, spec.spring_response)
                {
                    self.u8(2);
                    self.u32(spec.duration_ms);
                    self.f32(damping);
                    self.f32(response);
                } else {
                    self.u8(1);
                    self.u32(spec.duration_ms);
                }
            }
        }
    }

    fn finish(self) -> Vec<u8> {
        self.buf
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8], expected_magic: [u8; 4]) -> Result<Self, AbiError> {
        if bytes.len() < 4 {
            return Err(AbiError::UnexpectedEof);
        }
        if bytes[..4] != expected_magic {
            return Err(AbiError::InvalidMagic);
        }
        Ok(Self { bytes, pos: 4 })
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], AbiError> {
        let end = self.pos.checked_add(n).ok_or(AbiError::UnexpectedEof)?;
        if end > self.bytes.len() {
            return Err(AbiError::UnexpectedEof);
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, AbiError> {
        Ok(self.take(1)?[0])
    }

    fn bool(&mut self) -> Result<bool, AbiError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            tag => Err(AbiError::InvalidTag { kind: "bool", tag }),
        }
    }

    fn u16(&mut self) -> Result<u16, AbiError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, AbiError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Result<u64, AbiError> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn f32(&mut self) -> Result<f32, AbiError> {
        let b = self.take(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn finite(&mut self) -> Result<f32, AbiError> {
        let v = self.f32()?;
        if v.is_finite() { Ok(v) } else { Err(AbiError::NonFinite) }
    }

    fn node_id(&mut self) -> Result<NodeId, AbiError> {
        Ok(node_id_from_u64(self.u64()?))
    }

    fn bytes(&mut self) -> Result<Vec<u8>, AbiError> {
        let len = self.u32()? as usize;
        Ok(self.take(len)?.to_vec())
    }

    fn str(&mut self) -> Result<String, AbiError> {
        let raw = self.bytes()?;
        String::from_utf8(raw).map_err(|_| AbiError::InvalidUtf8)
    }

    fn opt_str(&mut self) -> Result<Option<String>, AbiError> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.str()?)),
            tag => Err(AbiError::InvalidTag {
                kind: "Option<String>",
                tag,
            }),
        }
    }

    fn str_list(&mut self) -> Result<Vec<String>, AbiError> {
        let count = self.u32()? as usize;
        let mut items = Vec::with_capacity(count.min(64));
        for _ in 0..count {
            items.push(self.str()?);
        }
        Ok(items)
    }

    fn transition(&mut self) -> Result<Option<TransitionSpec>, AbiError> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(TransitionSpec::ease(self.u32()?))),
            2 => {
                let duration_ms = self.u32()?;
                let damping = self.finite()?;
                let response = self.finite()?;
                Ok(Some(TransitionSpec::spring(duration_ms, damping, response)))
            }
            tag => Err(AbiError::InvalidTag {
                kind: "TransitionSpec",
                tag,
            }),
        }
    }

    fn finish(self) -> Result<(), AbiError> {
        if self.pos != self.bytes.len() {
            return Err(AbiError::TrailingBytes(self.bytes.len() - self.pos));
        }
        Ok(())
    }
}

pub(crate) fn widget_kind_to_u8(kind: WidgetKind) -> u8 {
    kind.code()
}

pub(crate) fn widget_kind_from_u8(tag: u8) -> Result<WidgetKind, AbiError> {
    WidgetKind::from_code(tag).ok_or(AbiError::InvalidTag { kind: "WidgetKind", tag })
}

fn event_kind_to_u8(kind: EventKind) -> u8 {
    match kind {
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

fn event_kind_from_u8(tag: u8) -> Result<EventKind, AbiError> {
    match tag {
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
        _ => Err(AbiError::InvalidTag {
            kind: "EventKind",
            tag,
        }),
    }
}

fn scroll_axis_to_u8(axis: ScrollAxis) -> u8 {
    match axis {
        ScrollAxis::Vertical => 0,
        ScrollAxis::Horizontal => 1,
        ScrollAxis::Both => 2,
    }
}

fn scroll_axis_from_u8(tag: u8) -> Result<ScrollAxis, AbiError> {
    match tag {
        0 => Ok(ScrollAxis::Vertical),
        1 => Ok(ScrollAxis::Horizontal),
        2 => Ok(ScrollAxis::Both),
        _ => Err(AbiError::InvalidTag {
            kind: "ScrollAxis",
            tag,
        }),
    }
}

fn navigation_phase_to_u8(phase: NavigationPhase) -> u8 {
    match phase {
        NavigationPhase::Started => 0,
        NavigationPhase::Finished => 1,
        NavigationPhase::Failed => 2,
        NavigationPhase::Blocked => 3,
        NavigationPhase::Callback => 4,
    }
}

fn navigation_phase_from_u8(tag: u8) -> Result<NavigationPhase, AbiError> {
    match tag {
        0 => Ok(NavigationPhase::Started),
        1 => Ok(NavigationPhase::Finished),
        2 => Ok(NavigationPhase::Failed),
        3 => Ok(NavigationPhase::Blocked),
        4 => Ok(NavigationPhase::Callback),
        _ => Err(AbiError::InvalidTag {
            kind: "NavigationPhase",
            tag,
        }),
    }
}

/// Rebuilds the config through its validating constructors, so a guest cannot smuggle in a URL the
/// host would refuse from native code.
fn read_web_view(r: &mut Reader<'_>) -> Result<WebViewConfig, AbiError> {
    let url = r.str()?;
    let hosts = r.str_list()?;
    let callbacks = r.str_list()?;
    let mut policy = WebViewPolicy::new(hosts).map_err(|_| AbiError::InvalidWebView)?;
    for callback in callbacks {
        policy = policy
            .with_callback(callback)
            .map_err(|_| AbiError::InvalidWebView)?;
    }
    WebViewConfig::new(url, policy).map_err(|_| AbiError::InvalidWebView)
}

fn swipe_direction_to_u8(dir: SwipeDirection) -> u8 {
    match dir {
        SwipeDirection::Left => 0,
        SwipeDirection::Right => 1,
        SwipeDirection::Up => 2,
        SwipeDirection::Down => 3,
    }
}

fn swipe_direction_from_u8(tag: u8) -> Result<SwipeDirection, AbiError> {
    match tag {
        0 => Ok(SwipeDirection::Left),
        1 => Ok(SwipeDirection::Right),
        2 => Ok(SwipeDirection::Up),
        3 => Ok(SwipeDirection::Down),
        _ => Err(AbiError::InvalidTag {
            kind: "SwipeDirection",
            tag,
        }),
    }
}

fn font_weight_to_u8(weight: FontWeight) -> u8 {
    match weight {
        FontWeight::Regular => 0,
        FontWeight::Medium => 1,
        FontWeight::SemiBold => 2,
        FontWeight::Bold => 3,
    }
}

fn font_weight_from_u8(tag: u8) -> Result<FontWeight, AbiError> {
    match tag {
        0 => Ok(FontWeight::Regular),
        1 => Ok(FontWeight::Medium),
        2 => Ok(FontWeight::SemiBold),
        3 => Ok(FontWeight::Bold),
        _ => Err(AbiError::InvalidTag {
            kind: "FontWeight",
            tag,
        }),
    }
}

fn haptic_style_to_u8(style: HapticStyle) -> u8 {
    match style {
        HapticStyle::Light => 0,
        HapticStyle::Medium => 1,
        HapticStyle::Heavy => 2,
        HapticStyle::Selection => 3,
        HapticStyle::Success => 4,
        HapticStyle::Warning => 5,
    }
}

fn haptic_style_from_u8(tag: u8) -> Result<HapticStyle, AbiError> {
    match tag {
        0 => Ok(HapticStyle::Light),
        1 => Ok(HapticStyle::Medium),
        2 => Ok(HapticStyle::Heavy),
        3 => Ok(HapticStyle::Selection),
        4 => Ok(HapticStyle::Success),
        5 => Ok(HapticStyle::Warning),
        _ => Err(AbiError::InvalidTag {
            kind: "HapticStyle",
            tag,
        }),
    }
}

fn write_pan_event(w: &mut Writer, pan: &PanEvent) {
    match pan {
        PanEvent::Began => w.u8(0),
        PanEvent::Changed { dx, dy, vx, vy } => {
            w.u8(1);
            w.f32(*dx);
            w.f32(*dy);
            w.f32(*vx);
            w.f32(*vy);
        }
        PanEvent::Ended { vx, vy } => {
            w.u8(2);
            w.f32(*vx);
            w.f32(*vy);
        }
    }
}

fn read_pan_event(r: &mut Reader<'_>) -> Result<PanEvent, AbiError> {
    match r.u8()? {
        0 => Ok(PanEvent::Began),
        1 => Ok(PanEvent::Changed {
            dx: r.f32()?,
            dy: r.f32()?,
            vx: r.f32()?,
            vy: r.f32()?,
        }),
        2 => Ok(PanEvent::Ended {
            vx: r.f32()?,
            vy: r.f32()?,
        }),
        tag => Err(AbiError::InvalidTag {
            kind: "PanEvent",
            tag,
        }),
    }
}

fn return_key_type_to_u8(kind: ReturnKeyType) -> u8 {
    match kind {
        ReturnKeyType::Done => 0,
        ReturnKeyType::Next => 1,
        ReturnKeyType::Search => 2,
        ReturnKeyType::Send => 3,
    }
}

fn return_key_type_from_u8(tag: u8) -> Result<ReturnKeyType, AbiError> {
    match tag {
        0 => Ok(ReturnKeyType::Done),
        1 => Ok(ReturnKeyType::Next),
        2 => Ok(ReturnKeyType::Search),
        3 => Ok(ReturnKeyType::Send),
        _ => Err(AbiError::InvalidTag {
            kind: "ReturnKeyType",
            tag,
        }),
    }
}

fn content_mode_to_u8(mode: ContentMode) -> u8 {
    match mode {
        ContentMode::Cover => 0,
        ContentMode::Contain => 1,
        ContentMode::Fill => 2,
    }
}

fn content_mode_from_u8(tag: u8) -> Result<ContentMode, AbiError> {
    match tag {
        0 => Ok(ContentMode::Cover),
        1 => Ok(ContentMode::Contain),
        2 => Ok(ContentMode::Fill),
        _ => Err(AbiError::InvalidTag {
            kind: "ContentMode",
            tag,
        }),
    }
}

fn a11y_role_to_u8(role: A11yRole) -> u8 {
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

fn a11y_role_from_u8(tag: u8) -> Result<A11yRole, AbiError> {
    match tag {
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
        _ => Err(AbiError::InvalidTag {
            kind: "A11yRole",
            tag,
        }),
    }
}

/// Encodes a [`Viewport`] into the compact binary wire format (`SCVP`).
pub fn encode_viewport(vp: &Viewport) -> Vec<u8> {
    let mut w = Writer::with_magic(MAGIC_VP, 48);
    w.f32(vp.width);
    w.f32(vp.height);
    w.f32(vp.scale_factor);
    w.f32(vp.font_scale);
    w.bool(vp.dark_mode);
    w.f32(vp.safe_insets.top);
    w.f32(vp.safe_insets.bottom);
    w.f32(vp.safe_insets.left);
    w.f32(vp.safe_insets.right);
    w.f32(vp.keyboard_height);
    w.bool(vp.direction.is_rtl());
    w.finish()
}

/// Decodes a [`Viewport`] from binary bytes encoded by [`encode_viewport`].
pub fn decode_viewport(bytes: &[u8]) -> Result<Viewport, AbiError> {
    let mut r = Reader::new(bytes, MAGIC_VP)?;
    let width = r.f32()?;
    let height = r.f32()?;
    let scale_factor = r.f32()?;
    let font_scale = r.f32()?;
    let dark_mode = r.bool()?;
    let top = r.f32()?;
    let bottom = r.f32()?;
    let left = r.f32()?;
    let right = r.f32()?;
    let keyboard_height = r.f32()?;
    let direction = if r.bool()? {
        LayoutDirection::Rtl
    } else {
        LayoutDirection::Ltr
    };
    r.finish()?;
    Ok(Viewport {
        width,
        height,
        scale_factor,
        font_scale,
        dark_mode,
        safe_insets: Insets {
            top,
            bottom,
            left,
            right,
        },
        keyboard_height,
        direction,
    })
}

fn write_event_payload(w: &mut Writer, payload: &EventPayload) {
    match payload {
        EventPayload::Empty => w.u8(0),
        EventPayload::Click => w.u8(1),
        EventPayload::Text(s) => {
            w.u8(2);
            w.str(s);
        }
        EventPayload::Focus(focused) => {
            w.u8(3);
            w.bool(*focused);
        }
        EventPayload::Scroll { x, y } => {
            w.u8(4);
            w.f32(*x);
            w.f32(*y);
        }
        EventPayload::Swipe(direction) => {
            w.u8(5);
            w.u8(swipe_direction_to_u8(*direction));
        }
        EventPayload::Pan(pan) => {
            w.u8(6);
            write_pan_event(w, pan);
        }
        EventPayload::Navigation(event) => {
            w.u8(7);
            w.u8(navigation_phase_to_u8(event.phase));
            w.str(&event.url);
        }
        EventPayload::Value(value) => {
            w.u8(8);
            w.f32(*value);
        }
    }
}

fn read_event_payload(r: &mut Reader<'_>) -> Result<EventPayload, AbiError> {
    match r.u8()? {
        0 => Ok(EventPayload::Empty),
        1 => Ok(EventPayload::Click),
        2 => Ok(EventPayload::Text(r.str()?)),
        3 => Ok(EventPayload::Focus(r.bool()?)),
        4 => Ok(EventPayload::Scroll {
            x: r.f32()?,
            y: r.f32()?,
        }),
        5 => Ok(EventPayload::Swipe(swipe_direction_from_u8(r.u8()?)?)),
        6 => Ok(EventPayload::Pan(read_pan_event(r)?)),
        7 => Ok(EventPayload::Navigation(NavigationEvent {
            phase: navigation_phase_from_u8(r.u8()?)?,
            url: r.str()?,
        })),
        8 => Ok(EventPayload::Value(r.f32()?)),
        tag => Err(AbiError::InvalidTag {
            kind: "EventPayload",
            tag,
        }),
    }
}

/// Encodes a standalone [`EventPayload`] into binary bytes.
pub fn encode_event_payload(payload: &EventPayload) -> Vec<u8> {
    let mut w = Writer::with_magic(MAGIC_EV, 24);
    w.u8(0); // standalone payload marker
    write_event_payload(&mut w, payload);
    w.finish()
}

/// Decodes a standalone [`EventPayload`] encoded by [`encode_event_payload`].
pub fn decode_event_payload(bytes: &[u8]) -> Result<EventPayload, AbiError> {
    let mut r = Reader::new(bytes, MAGIC_EV)?;
    let kind = r.u8()?;
    if kind != 0 {
        return Err(AbiError::InvalidTag {
            kind: "EventEnvelope",
            tag: kind,
        });
    }
    let payload = read_event_payload(&mut r)?;
    r.finish()?;
    Ok(payload)
}

/// Encodes a [`GuestEvent`] (`handler_id` + `EventPayload`) for `scion_dispatch_event`.
pub fn encode_guest_event(event: &GuestEvent) -> Vec<u8> {
    let mut w = Writer::with_magic(MAGIC_EV, 32);
    w.u8(1); // guest event marker
    w.u64(event.handler_id);
    write_event_payload(&mut w, &event.payload);
    w.finish()
}

/// Decodes a [`GuestEvent`] encoded by [`encode_guest_event`].
pub fn decode_guest_event(bytes: &[u8]) -> Result<GuestEvent, AbiError> {
    let mut r = Reader::new(bytes, MAGIC_EV)?;
    let kind = r.u8()?;
    if kind != 1 {
        return Err(AbiError::InvalidTag {
            kind: "EventEnvelope",
            tag: kind,
        });
    }
    let handler_id = r.u64()?;
    let payload = read_event_payload(&mut r)?;
    r.finish()?;
    Ok(GuestEvent {
        handler_id,
        payload,
    })
}

/// Encodes a [`HostEffectRequest`] for `host_emit_effect`.
pub fn encode_host_effect(effect: &HostEffectRequest) -> Vec<u8> {
    let mut w = Writer::with_magic(
        MAGIC_FX,
        16 + effect.channel.len() + effect.action.len() + effect.payload.len(),
    );
    w.str(&effect.channel);
    w.str(&effect.action);
    w.bytes(&effect.payload);
    w.finish()
}

/// Decodes a [`HostEffectRequest`] encoded by [`encode_host_effect`].
pub fn decode_host_effect(bytes: &[u8]) -> Result<HostEffectRequest, AbiError> {
    let mut r = Reader::new(bytes, MAGIC_FX)?;
    let channel = r.str()?;
    let action = r.str()?;
    let payload = r.bytes()?;
    r.finish()?;
    Ok(HostEffectRequest {
        channel,
        action,
        payload,
    })
}

/// Encodes a batch of [`MutationOp`] instructions into the compact binary wire format (`SCOP`).
pub fn encode_mutation_ops(ops: &[MutationOp]) -> Vec<u8> {
    let mut w = Writer::with_magic(MAGIC_OPS, 8 + ops.len() * 24);
    w.u32(ops.len() as u32);
    for op in ops {
        match op {
            MutationOp::CreateView { id, kind } => {
                w.u8(1);
                w.node_id(*id);
                w.u8(widget_kind_to_u8(*kind));
            }
            MutationOp::DestroyView { id } => {
                w.u8(2);
                w.node_id(*id);
            }
            MutationOp::AttachChild {
                parent,
                child,
                index,
            } => {
                w.u8(3);
                w.node_id(*parent);
                w.node_id(*child);
                w.u32(*index as u32);
            }
            MutationOp::DetachChild { parent, child } => {
                w.u8(4);
                w.node_id(*parent);
                w.node_id(*child);
            }
            MutationOp::SetFrame {
                id,
                x,
                y,
                width,
                height,
                transition,
            } => {
                w.u8(5);
                w.node_id(*id);
                w.f32(*x);
                w.f32(*y);
                w.f32(*width);
                w.f32(*height);
                w.transition(*transition);
            }
            MutationOp::SetContentSize { id, width, height } => {
                w.u8(6);
                w.node_id(*id);
                w.f32(*width);
                w.f32(*height);
            }
            MutationOp::SetText { id, text } => {
                w.u8(7);
                w.node_id(*id);
                w.str(text);
            }
            MutationOp::SetTextStyle {
                id,
                font_size,
                weight,
                color_rgba,
                font_family,
            } => {
                w.u8(8);
                w.node_id(*id);
                w.f32(*font_size);
                w.u16(*weight);
                w.u32(*color_rgba);
                w.opt_str(font_family.as_deref());
            }
            MutationOp::SetBackground {
                id,
                color_rgba,
                corner_radius,
                border_width,
                border_rgba,
            } => {
                w.u8(9);
                w.node_id(*id);
                w.u32(*color_rgba);
                w.f32(*corner_radius);
                w.f32(*border_width);
                w.u32(*border_rgba);
            }
            MutationOp::SetVisibility {
                id,
                hidden,
                opacity,
                transition,
            } => {
                w.u8(10);
                w.node_id(*id);
                w.bool(*hidden);
                w.f32(*opacity);
                w.transition(*transition);
            }
            MutationOp::BindEvent {
                id,
                event,
                handler_id,
            } => {
                w.u8(11);
                w.node_id(*id);
                w.u8(event_kind_to_u8(*event));
                w.u64(*handler_id);
            }
            MutationOp::SetImage {
                id,
                source,
                content_mode,
            } => {
                w.u8(12);
                w.node_id(*id);
                w.u8(content_mode_to_u8(*content_mode));
                match source {
                    ImageSource::Bytes(data) => {
                        w.u8(0);
                        w.bytes(data);
                    }
                    ImageSource::Asset(name) => {
                        w.u8(1);
                        w.str(name);
                    }
                    ImageSource::Url(url) => {
                        w.u8(2);
                        w.str(url);
                    }
                }
            }
            MutationOp::SetAccessibility {
                id,
                label,
                role,
                hint,
                disabled,
                test_id,
            } => {
                w.u8(13);
                w.node_id(*id);
                w.u8(a11y_role_to_u8(*role));
                w.opt_str(label.as_deref());
                w.opt_str(hint.as_deref());
                w.bool(*disabled);
                w.opt_str(test_id.as_deref());
            }
            MutationOp::BindListTemplate {
                id,
                template_id,
                item_count,
            } => {
                w.u8(14);
                w.node_id(*id);
                w.u32(*template_id);
                w.u32(*item_count as u32);
            }
            MutationOp::UpdateListItem {
                id,
                template_id,
                slot_index,
                item_index,
            } => {
                w.u8(15);
                w.node_id(*id);
                w.u32(*template_id);
                w.u32(*slot_index as u32);
                w.u32(*item_index as u32);
            }
            MutationOp::PushRoute {
                route_id,
                title,
                animated,
            } => {
                w.u8(16);
                w.str(route_id);
                w.opt_str(title.as_deref());
                w.bool(*animated);
            }
            MutationOp::PopRoute { animated } => {
                w.u8(17);
                w.bool(*animated);
            }
            MutationOp::PresentSheet {
                sheet_id,
                detents,
                animated,
            } => {
                w.u8(18);
                w.str(sheet_id);
                w.u32(detents.len() as u32);
                for &d in detents {
                    w.f32(d);
                }
                w.bool(*animated);
            }
            MutationOp::DismissSheet { animated } => {
                w.u8(19);
                w.bool(*animated);
            }
            MutationOp::RegisterFont {
                family,
                weight,
                bytes,
            } => {
                w.u8(20);
                w.str(family);
                w.u8(font_weight_to_u8(*weight));
                w.bytes(bytes);
            }
            MutationOp::SetImagePlaceholder { id, color_rgba } => {
                w.u8(21);
                w.node_id(*id);
                w.u32(*color_rgba);
            }
            MutationOp::SetFocus { id } => {
                w.u8(22);
                match id {
                    Some(node) => {
                        w.bool(true);
                        w.node_id(*node);
                    }
                    None => w.bool(false),
                }
            }
            MutationOp::SetReturnKeyType { id, kind } => {
                w.u8(23);
                w.node_id(*id);
                w.u8(return_key_type_to_u8(*kind));
            }
            MutationOp::SetRefreshing { id, refreshing } => {
                w.u8(24);
                w.node_id(*id);
                w.bool(*refreshing);
            }
            MutationOp::PresentOverlay {
                id,
                dismiss_on_backdrop,
            } => {
                w.u8(25);
                w.node_id(*id);
                w.bool(*dismiss_on_backdrop);
            }
            MutationOp::DismissOverlay { id } => {
                w.u8(26);
                w.node_id(*id);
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
                w.u8(27);
                w.node_id(*id);
                w.f32(*translate_x);
                w.f32(*translate_y);
                w.f32(*scale_x);
                w.f32(*scale_y);
                w.f32(*rotation_rad);
                w.f32(*opacity);
            }
            MutationOp::SetProgress { id, value } => {
                w.u8(28);
                w.node_id(*id);
                match value {
                    ProgressValue::Determinate(fraction) => {
                        w.u8(0);
                        w.f32(*fraction);
                    }
                    ProgressValue::Indeterminate => w.u8(1),
                }
            }
            MutationOp::PerformHaptic { style } => {
                w.u8(29);
                w.u8(haptic_style_to_u8(*style));
            }
            MutationOp::SetScrollAxis { id, axis } => {
                w.u8(30);
                w.node_id(*id);
                w.u8(scroll_axis_to_u8(*axis));
            }
            MutationOp::LoadWebView { id, config } => {
                w.u8(31);
                w.node_id(*id);
                w.str(config.url());
                w.str_list(config.policy().allowed_hosts());
                w.str_list(config.policy().callbacks());
            }
            MutationOp::BindPlatformView { id, slot, params, gestures } => {
                w.u8(32);
                w.node_id(*id);
                w.str(slot.name());
                w.str(params);
                w.u8(gestures.code() as u8);
            }
            MutationOp::UpdatePlatformView { id, params } => {
                w.u8(33);
                w.node_id(*id);
                w.str(params);
            }
            MutationOp::RetainGhost { id, ghost } => {
                w.u8(34);
                w.node_id(*id);
                w.node_id(*ghost);
            }
            MutationOp::SetPlaceholder { id, text } => {
                w.u8(35);
                w.node_id(*id);
                w.str(text);
            }
            MutationOp::SetTextInsets { id, insets } => {
                w.u8(36);
                w.node_id(*id);
                w.f32(insets.top);
                w.f32(insets.bottom);
                w.f32(insets.left);
                w.f32(insets.right);
            }
            MutationOp::SetSurface { id, surface } => {
                w.u8(37);
                w.node_id(*id);
                w.u8(surface.corners.bits());
                w.bool(surface.shadow.is_some());
                if let Some(s) = surface.shadow {
                    w.u32(s.color_rgba);
                    w.f32(s.x);
                    w.f32(s.y);
                    w.f32(s.blur);
                    w.f32(s.spread);
                }
                let stops = surface.gradient.as_ref().map_or(&[][..], |g| &g.stops[..]);
                let stops = &stops[..stops.len().min(Gradient::MAX_STOPS)];
                // No stops: no gradient.
                w.u8(stops.len() as u8);
                if let Some(g) = surface.gradient.as_ref().filter(|_| !stops.is_empty()) {
                    match g.shape {
                        GradientShape::Linear { angle_deg } => {
                            w.u8(0);
                            w.f32(angle_deg);
                        }
                        GradientShape::Radial { x, y, radius } => {
                            w.u8(1);
                            w.f32(x);
                            w.f32(y);
                            w.f32(radius);
                        }
                    }
                    for stop in stops {
                        w.u32(stop.color_rgba);
                        w.f32(stop.position);
                    }
                }
            }
            MutationOp::SetControl { id, control } => {
                w.u8(38);
                w.node_id(*id);
                w.f32(control.value);
                w.f32(control.min);
                w.f32(control.max);
                w.f32(control.step);
                w.bool(control.enabled);
                w.u32(control.active_rgba);
                w.u32(control.track_rgba);
                w.u32(control.thumb_rgba);
            }
            MutationOp::SetA11yState { id, state } => {
                w.u8(39);
                w.node_id(*id);
                w.u8(state.flags());
                w.opt_str(state.value.as_deref());
            }
            MutationOp::SetA11yTree { id, tree } => {
                w.u8(40);
                w.node_id(*id);
                w.u8(tree.code());
            }
            MutationOp::AnnounceScreen { id } => {
                w.u8(41);
                w.node_id(*id);
            }
        }
    }
    w.finish()
}

fn read_control(r: &mut Reader<'_>) -> Result<ControlStyle, AbiError> {
    let value = r.finite()?;
    let (min, max) = (r.finite()?, r.finite()?);
    let control = ControlStyle {
        step: r.finite()?.max(0.0),
        enabled: r.bool()?,
        active_rgba: r.u32()?,
        track_rgba: r.u32()?,
        thumb_rgba: r.u32()?,
        // Turns a guest's reversed range, which hosts could not clamp to, into a usable one.
        ..ControlStyle::slider(min..=max)
    };
    Ok(ControlStyle { value: control.snap(value), ..control })
}

fn read_surface(r: &mut Reader<'_>) -> Result<SurfaceStyle, AbiError> {
    let corners = Corners::from_bits(r.u8()?);
    let shadow = if r.bool()? {
        Some(Shadow {
            color_rgba: r.u32()?,
            x: r.finite()?,
            y: r.finite()?,
            blur: r.finite()?,
            spread: r.finite()?,
        })
    } else {
        None
    };
    let count = usize::from(r.u8()?);
    if count == 0 {
        return Ok(SurfaceStyle { shadow, corners, gradient: None });
    }
    let shape = match r.u8()? {
        0 => GradientShape::Linear { angle_deg: r.finite()? },
        1 => GradientShape::Radial { x: r.finite()?, y: r.finite()?, radius: r.finite()? },
        tag => return Err(AbiError::InvalidTag { kind: "GradientShape", tag }),
    };
    let mut stops = Vec::with_capacity(count);
    for _ in 0..count {
        stops.push((r.u32()?, r.finite()?));
    }
    // Puts a guest's stops in range and in order, as the platforms' own gradients require.
    Ok(SurfaceStyle { shadow, corners, gradient: Some(Gradient::with_stops(shape, stops)) })
}

/// Decodes a `Vec<MutationOp>` batch encoded by [`encode_mutation_ops`].
pub fn decode_mutation_ops(bytes: &[u8]) -> Result<Vec<MutationOp>, AbiError> {
    decode_mutation_ops_capped(bytes, usize::MAX)
}

/// Decodes a batch as [`decode_mutation_ops`] does, refusing one of more than `max` ops before
/// decoding any. A decoded op is many times larger than its wire form.
pub fn decode_mutation_ops_capped(bytes: &[u8], max: usize) -> Result<Vec<MutationOp>, AbiError> {
    let mut r = Reader::new(bytes, MAGIC_OPS)?;
    let count = r.u32()? as usize;
    if count > max {
        return Err(AbiError::TooManyOps { count, max });
    }
    let mut ops = Vec::with_capacity(count.min(4096));

    for _ in 0..count {
        let op = match r.u8()? {
            1 => MutationOp::CreateView {
                id: r.node_id()?,
                kind: widget_kind_from_u8(r.u8()?)?,
            },
            2 => MutationOp::DestroyView { id: r.node_id()? },
            3 => MutationOp::AttachChild {
                parent: r.node_id()?,
                child: r.node_id()?,
                index: r.u32()? as usize,
            },
            4 => MutationOp::DetachChild {
                parent: r.node_id()?,
                child: r.node_id()?,
            },
            5 => MutationOp::SetFrame {
                id: r.node_id()?,
                x: r.finite()?,
                y: r.finite()?,
                width: r.finite()?,
                height: r.finite()?,
                transition: r.transition()?,
            },
            6 => MutationOp::SetContentSize {
                id: r.node_id()?,
                width: r.finite()?,
                height: r.finite()?,
            },
            7 => MutationOp::SetText {
                id: r.node_id()?,
                text: r.str()?,
            },
            8 => MutationOp::SetTextStyle {
                id: r.node_id()?,
                font_size: r.finite()?,
                weight: r.u16()?,
                color_rgba: r.u32()?,
                font_family: r.opt_str()?,
            },
            9 => MutationOp::SetBackground {
                id: r.node_id()?,
                color_rgba: r.u32()?,
                corner_radius: r.finite()?,
                border_width: r.finite()?,
                border_rgba: r.u32()?,
            },
            10 => MutationOp::SetVisibility {
                id: r.node_id()?,
                hidden: r.bool()?,
                opacity: r.finite()?,
                transition: r.transition()?,
            },
            11 => MutationOp::BindEvent {
                id: r.node_id()?,
                event: event_kind_from_u8(r.u8()?)?,
                handler_id: r.u64()?,
            },
            12 => {
                let id = r.node_id()?;
                let content_mode = content_mode_from_u8(r.u8()?)?;
                let source = match r.u8()? {
                    0 => ImageSource::Bytes(r.bytes()?),
                    1 => ImageSource::Asset(r.str()?),
                    2 => ImageSource::Url(r.str()?),
                    tag => {
                        return Err(AbiError::InvalidTag {
                            kind: "ImageSource",
                            tag,
                        });
                    }
                };
                MutationOp::SetImage {
                    id,
                    source,
                    content_mode,
                }
            }
            13 => {
                let id = r.node_id()?;
                let role = a11y_role_from_u8(r.u8()?)?;
                let label = r.opt_str()?;
                let hint = r.opt_str()?;
                let disabled = r.bool()?;
                let test_id = r.opt_str()?;
                MutationOp::SetAccessibility {
                    id,
                    label,
                    role,
                    hint,
                    disabled,
                    test_id,
                }
            }
            14 => MutationOp::BindListTemplate {
                id: r.node_id()?,
                template_id: r.u32()?,
                item_count: r.u32()? as usize,
            },
            15 => MutationOp::UpdateListItem {
                id: r.node_id()?,
                template_id: r.u32()?,
                slot_index: r.u32()? as usize,
                item_index: r.u32()? as usize,
            },
            16 => MutationOp::PushRoute {
                route_id: r.str()?,
                title: r.opt_str()?,
                animated: r.bool()?,
            },
            17 => MutationOp::PopRoute {
                animated: r.bool()?,
            },
            18 => {
                let sheet_id = r.str()?;
                let detent_count = r.u32()? as usize;
                let mut detents = Vec::with_capacity(detent_count.min(32));
                for _ in 0..detent_count {
                    detents.push(r.finite()?);
                }
                let animated = r.bool()?;
                MutationOp::PresentSheet {
                    sheet_id,
                    detents,
                    animated,
                }
            }
            19 => MutationOp::DismissSheet {
                animated: r.bool()?,
            },
            20 => MutationOp::RegisterFont {
                family: r.str()?,
                weight: font_weight_from_u8(r.u8()?)?,
                bytes: r.bytes()?,
            },
            21 => MutationOp::SetImagePlaceholder {
                id: r.node_id()?,
                color_rgba: r.u32()?,
            },
            22 => MutationOp::SetFocus {
                id: if r.bool()? {
                    Some(r.node_id()?)
                } else {
                    None
                },
            },
            23 => MutationOp::SetReturnKeyType {
                id: r.node_id()?,
                kind: return_key_type_from_u8(r.u8()?)?,
            },
            24 => MutationOp::SetRefreshing {
                id: r.node_id()?,
                refreshing: r.bool()?,
            },
            25 => MutationOp::PresentOverlay {
                id: r.node_id()?,
                dismiss_on_backdrop: r.bool()?,
            },
            26 => MutationOp::DismissOverlay { id: r.node_id()? },
            27 => MutationOp::SetTransform {
                id: r.node_id()?,
                translate_x: r.finite()?,
                translate_y: r.finite()?,
                scale_x: r.finite()?,
                scale_y: r.finite()?,
                rotation_rad: r.finite()?,
                opacity: r.finite()?,
            },
            28 => {
                let id = r.node_id()?;
                let value = match r.u8()? {
                    0 => ProgressValue::Determinate(r.finite()?),
                    1 => ProgressValue::Indeterminate,
                    tag => {
                        return Err(AbiError::InvalidTag {
                            kind: "ProgressValue",
                            tag,
                        });
                    }
                };
                MutationOp::SetProgress { id, value }
            }
            29 => MutationOp::PerformHaptic {
                style: haptic_style_from_u8(r.u8()?)?,
            },
            30 => MutationOp::SetScrollAxis {
                id: r.node_id()?,
                axis: scroll_axis_from_u8(r.u8()?)?,
            },
            31 => MutationOp::LoadWebView {
                id: r.node_id()?,
                config: read_web_view(&mut r)?,
            },
            32 => MutationOp::BindPlatformView {
                id: r.node_id()?,
                slot: NativeViewSlot::new(r.str()?),
                params: r.str()?,
                gestures: GestureOwnership::from_code(i32::from(r.u8()?)),
            },
            33 => MutationOp::UpdatePlatformView {
                id: r.node_id()?,
                params: r.str()?,
            },
            34 => MutationOp::RetainGhost {
                id: r.node_id()?,
                ghost: r.node_id()?,
            },
            35 => MutationOp::SetPlaceholder {
                id: r.node_id()?,
                text: r.str()?,
            },
            36 => MutationOp::SetTextInsets {
                id: r.node_id()?,
                insets: Insets {
                    top: r.finite()?,
                    bottom: r.finite()?,
                    left: r.finite()?,
                    right: r.finite()?,
                },
            },
            37 => MutationOp::SetSurface {
                id: r.node_id()?,
                surface: Box::new(read_surface(&mut r)?),
            },
            38 => MutationOp::SetControl {
                id: r.node_id()?,
                control: read_control(&mut r)?,
            },
            39 => MutationOp::SetA11yState {
                id: r.node_id()?,
                state: A11yState::from_flags(r.u8()?, r.opt_str()?),
            },
            40 => MutationOp::SetA11yTree {
                id: r.node_id()?,
                tree: A11yTree::from_code(r.u8()?),
            },
            41 => MutationOp::AnnounceScreen { id: r.node_id()? },
            tag => {
                return Err(AbiError::InvalidTag {
                    kind: "MutationOp",
                    tag,
                });
            }
        };
        ops.push(op);
    }

    r.finish()?;
    Ok(ops)
}

#[cfg(test)]
mod adversarial_tests {
    //! Adversarial malformed-input hardening for the binary ABI codec. Every decoder must return
    //! a typed [`AbiError`] rather than panicking, indexing out of bounds, or over-allocating.
    use super::*;
    use scion_core::MutationOp;

    #[test]
    fn empty_and_truncated_headers_error() {
        assert_eq!(decode_mutation_ops(&[]), Err(AbiError::UnexpectedEof));
        assert_eq!(decode_mutation_ops(b"SC"), Err(AbiError::UnexpectedEof));
        assert_eq!(decode_viewport(b"SCV"), Err(AbiError::UnexpectedEof));
    }

    #[test]
    fn wrong_magic_is_rejected() {
        assert_eq!(decode_mutation_ops(b"XXXX\x00\x00\x00\x00"), Err(AbiError::InvalidMagic));
        // A viewport buffer fed to the ops decoder must be rejected by magic, not misparsed.
        let vp = encode_viewport(&Viewport {
            width: 1.0,
            height: 1.0,
            scale_factor: 1.0,
            font_scale: 1.0,
            dark_mode: false,
            safe_insets: Insets { top: 0.0, bottom: 0.0, left: 0.0, right: 0.0 },
            keyboard_height: 0.0,
            direction: LayoutDirection::Ltr,
        });
        assert_eq!(decode_mutation_ops(&vp), Err(AbiError::InvalidMagic));
    }

    #[test]
    fn u32_max_count_does_not_oom_and_errors_with_eof() {
        // SCOP magic + count = u32::MAX, but zero op bytes follow.
        let mut buf = MAGIC_OPS.to_vec();
        buf.extend_from_slice(&u32::MAX.to_le_bytes());
        // Must not try to allocate 4 billion ops; the first op read hits EOF.
        assert_eq!(decode_mutation_ops(&buf), Err(AbiError::UnexpectedEof));
    }

    #[test]
    fn u32_max_string_length_errors_without_allocating() {
        // SCOP + count 1 + opcode SetText(7) + node_id(8 bytes) + string len = u32::MAX.
        let mut buf = MAGIC_OPS.to_vec();
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.push(7);
        buf.extend_from_slice(&0u64.to_le_bytes());
        buf.extend_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decode_mutation_ops(&buf), Err(AbiError::UnexpectedEof));
    }

    #[test]
    fn invalid_utf8_string_is_rejected() {
        // SCOP + count 1 + SetText + node_id + len 2 + invalid UTF-8 bytes.
        let mut buf = MAGIC_OPS.to_vec();
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.push(7);
        buf.extend_from_slice(&0u64.to_le_bytes());
        buf.extend_from_slice(&2u32.to_le_bytes());
        buf.extend_from_slice(&[0xff, 0xfe]);
        assert_eq!(decode_mutation_ops(&buf), Err(AbiError::InvalidUtf8));
    }

    #[test]
    fn unknown_opcode_tag_is_rejected() {
        let mut buf = MAGIC_OPS.to_vec();
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.push(254);
        assert_eq!(
            decode_mutation_ops(&buf),
            Err(AbiError::InvalidTag { kind: "MutationOp", tag: 254 })
        );
    }

    #[test]
    fn unknown_widget_kind_tag_is_rejected() {
        let mut buf = MAGIC_OPS.to_vec();
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.push(1); // CreateView
        buf.extend_from_slice(&0u64.to_le_bytes());
        buf.push(200); // invalid WidgetKind
        assert_eq!(
            decode_mutation_ops(&buf),
            Err(AbiError::InvalidTag { kind: "WidgetKind", tag: 200 })
        );
    }

    #[test]
    fn trailing_garbage_after_valid_ops_is_rejected() {
        let mut buf = encode_mutation_ops(&[MutationOp::PopRoute { animated: true }]);
        buf.push(0xAB);
        buf.push(0xCD);
        assert_eq!(decode_mutation_ops(&buf), Err(AbiError::TrailingBytes(2)));
    }

    #[test]
    fn guest_event_wrong_envelope_marker_is_rejected() {
        // A standalone-payload envelope (marker 0) fed to the guest-event decoder (expects 1).
        let bytes = encode_event_payload(&EventPayload::Click);
        assert!(matches!(
            decode_guest_event(&bytes),
            Err(AbiError::InvalidTag { kind: "EventEnvelope", .. })
        ));
    }

    #[test]
    fn host_effect_truncated_payload_errors() {
        // SCFX magic then a channel length that overruns the buffer.
        let mut buf = MAGIC_FX.to_vec();
        buf.extend_from_slice(&64u32.to_le_bytes());
        buf.extend_from_slice(b"abc");
        assert_eq!(decode_host_effect(&buf), Err(AbiError::UnexpectedEof));
    }

    #[test]
    fn oversized_sheet_detent_count_does_not_oom() {
        // PresentSheet(18): sheet_id "" (len 0) + detent count u32::MAX + no floats.
        let mut buf = MAGIC_OPS.to_vec();
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.push(18);
        buf.extend_from_slice(&0u32.to_le_bytes()); // sheet_id len 0
        buf.extend_from_slice(&u32::MAX.to_le_bytes()); // detent count
        assert_eq!(decode_mutation_ops(&buf), Err(AbiError::UnexpectedEof));
    }

    #[test]
    fn roundtrip_still_succeeds_after_hardening() {
        let ops = vec![
            MutationOp::PopRoute { animated: false },
            MutationOp::SetText { id: scion_core::node_id_from_u64(0), text: "hi".into() },
        ];
        let encoded = encode_mutation_ops(&ops);
        assert_eq!(decode_mutation_ops(&encoded), Ok(ops));
    }
}
