//! Flat binary motion protocol: one frame of the Rust [`MotionBatch`] serialized little-endian
//! into a single buffer that crosses a platform boundary exactly once per displayed frame.
//!
//! Every host speaks this one protocol. Android hands the buffer to
//! `ScionViewMounter.applyMotion(ByteBuffer, int)` as a direct `ByteBuffer`; the browser reads it
//! out of Wasm linear memory in the `requestAnimationFrame` loop. Because the shape is identical,
//! a motion bug reproduces the same way on both and there is only one encoder to be correct.
//!
//! This is deliberately a *separate* channel from the structural mutation stream. Mutation frames
//! (create / attach / set text) only travel when the tree changes; motion frames are per-vsync
//! property mutations whose shape is fixed, so they encode at a constant stride with no string
//! table, no blob table and no per-property boundary crossing.
//!
//! Layout (all integers little-endian):
//!
//! ```text
//! u32 magic "SCNM"   u16 version = 1   u16 flags = 0
//! u32 frame_count    u32 ghost_count
//! frame_count × {                                            // 44 bytes, fixed stride
//!     i32 node_hi ; i32 node_lo                              // generational NodeId
//!     u32 changed                                            // channel mask, see below
//!     f32 translate_x ; f32 translate_y
//!     f32 scale_x ; f32 scale_y ; f32 rotate_deg
//!     f32 opacity ; f32 corner_radius
//!     u32 color_rgba                                         // canonical Scion 0xRRGGBBAA
//! }
//! ghost_count × { i32 node_hi ; i32 node_lo }                // exits finished this frame
//! ```
//!
//! `changed` mirrors [`crate::motion`]'s channel bits exactly:
//! `1<<0` translate x, `1<<1` translate y, `1<<2` scale x, `1<<3` scale y, `1<<4` rotate,
//! `1<<5` opacity, `1<<6` corner radius, `1<<7` color. A channel whose bit is clear holds its
//! last-applied value and **must be left untouched** by the host, which is why the mask travels
//! rather than being inferred from the values.
//!
//! Colors travel in Scion's canonical `0xRRGGBBAA` order, the same order every mutation op uses,
//! so each host reorders them with the converter it already has (`rgbaToArgb` on Android, the
//! `rgba()` CSS formatter in the browser) rather than the protocol favouring one platform.
//!
//! The module is safe Rust and compiles on every host, so the encoder and the decoders the Java
//! mounter and the browser loader mirror are unit-tested against it together.

use std::fmt;

use crate::id::{node_id_from_i32_pair, node_id_to_i32_pair, NodeId};
use crate::motion::{GhostId, MotionFrame};

/// `"SCNM"` as a little-endian `u32`.
pub const MAGIC: u32 = u32::from_le_bytes(*b"SCNM");
/// Protocol version the Java decoder accepts.
pub const VERSION: u16 = 1;
/// Fixed header size in bytes.
pub const HEADER_BYTES: usize = 16;
/// Fixed per-node record size in bytes.
pub const FRAME_BYTES: usize = 44;
/// Fixed per-ghost record size in bytes.
pub const GHOST_BYTES: usize = 8;

/// Channel bit for `translate_x`, matching [`crate::motion::Channel::TranslateX`].
pub const CH_TRANSLATE_X: u32 = 1 << 0;
/// Channel bit for `translate_y`.
pub const CH_TRANSLATE_Y: u32 = 1 << 1;
/// Channel bit for `scale_x`.
pub const CH_SCALE_X: u32 = 1 << 2;
/// Channel bit for `scale_y`.
pub const CH_SCALE_Y: u32 = 1 << 3;
/// Channel bit for `rotate_deg`.
pub const CH_ROTATE: u32 = 1 << 4;
/// Channel bit for `opacity`.
pub const CH_OPACITY: u32 = 1 << 5;
/// Channel bit for `corner_radius`.
pub const CH_CORNER_RADIUS: u32 = 1 << 6;
/// Channel bit for the packed color.
pub const CH_COLOR: u32 = 1 << 7;

/// Why a motion buffer was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MotionWireError {
    /// Fewer bytes than the header or a declared section needs.
    Truncated {
        /// Bytes required at the point of failure.
        needed: usize,
        /// Bytes available.
        available: usize,
    },
    /// The first four bytes are not [`MAGIC`].
    BadMagic(u32),
    /// A version this decoder does not speak.
    UnsupportedVersion(u16),
    /// A declared count whose section cannot fit in the buffer.
    CountTooLarge {
        /// `frames` or `ghosts`.
        section: &'static str,
        /// The declared count.
        count: u32,
    },
    /// Bytes remain after the last ghost record.
    TrailingBytes(usize),
}

impl fmt::Display for MotionWireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { needed, available } => {
                write!(f, "motion frame truncated: needed {needed} bytes, {available} available")
            }
            Self::BadMagic(m) => write!(f, "bad motion magic {m:#010x}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported motion protocol version {v}"),
            Self::CountTooLarge { section, count } => {
                write!(f, "{section} count {count} does not fit in the motion frame")
            }
            Self::TrailingBytes(n) => write!(f, "{n} trailing bytes after the last ghost"),
        }
    }
}

impl std::error::Error for MotionWireError {}

/// One node's decoded motion record, as each platform's applier sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WireMotionFrame {
    /// The node whose view to mutate.
    pub node: NodeId,
    /// Bit mask of the channels that changed this frame.
    pub changed: u32,
    /// `translationX` in points.
    pub translate_x: f32,
    /// `translationY` in points.
    pub translate_y: f32,
    /// `scaleX`.
    pub scale_x: f32,
    /// `scaleY`.
    pub scale_y: f32,
    /// `rotation` in degrees.
    pub rotate_deg: f32,
    /// `alpha`, `0..=1`.
    pub opacity: f32,
    /// Corner radius in points.
    pub corner_radius: f32,
    /// Packed color in Scion's canonical `0xRRGGBBAA` order.
    pub color_rgba: u32,
}

impl WireMotionFrame {
    /// Whether `bit` (one of the `CH_*` constants) changed in this frame.
    #[must_use]
    pub const fn has(&self, bit: u32) -> bool {
        self.changed & bit != 0
    }
}

/// A decoded motion frame: the per-node records plus the ghosts that finished exiting.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WireMotion {
    /// Per-node property mutations for this vsync.
    pub frames: Vec<WireMotionFrame>,
    /// Ghost views whose exit animation completed and may now be released.
    pub completed_ghosts: Vec<GhostId>,
}

/// Encodes `frames` and `completed_ghosts` into `out`, which is cleared first.
///
/// Takes a frame slice rather than the [`MotionBatch`] itself because a host must read the
/// batch and then take the exits that completed during the same step — two borrows the engine
/// cannot hand out at once. `out` is reused across frames by the caller, so a steady-state
/// animation performs no allocation once the buffer has grown to its working size.
pub fn encode_motion(frames: &[MotionFrame], completed_ghosts: &[GhostId], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(HEADER_BYTES + frames.len() * FRAME_BYTES + completed_ghosts.len() * GHOST_BYTES);

    out.extend_from_slice(&MAGIC.to_le_bytes());
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // flags
    out.extend_from_slice(&(frames.len() as u32).to_le_bytes());
    out.extend_from_slice(&(completed_ghosts.len() as u32).to_le_bytes());

    for frame in frames {
        let (hi, lo) = node_id_to_i32_pair(frame.node);
        out.extend_from_slice(&hi.to_le_bytes());
        out.extend_from_slice(&lo.to_le_bytes());
        out.extend_from_slice(&u32::from(frame.changed).to_le_bytes());
        out.extend_from_slice(&frame.translate_x.to_le_bytes());
        out.extend_from_slice(&frame.translate_y.to_le_bytes());
        out.extend_from_slice(&frame.scale_x.to_le_bytes());
        out.extend_from_slice(&frame.scale_y.to_le_bytes());
        out.extend_from_slice(&frame.rotate_deg.to_le_bytes());
        out.extend_from_slice(&frame.opacity.to_le_bytes());
        out.extend_from_slice(&frame.corner_radius.to_le_bytes());
        out.extend_from_slice(&frame.color_rgba.to_le_bytes());
    }

    for ghost in completed_ghosts {
        let (hi, lo) = node_id_to_i32_pair(ghost.0);
        out.extend_from_slice(&hi.to_le_bytes());
        out.extend_from_slice(&lo.to_le_bytes());
    }
}

/// Bytes a message with these `(count, record size)` sections takes, or `None` when a 32-bit guest
/// could not hold it.
fn declared_len(header: usize, sections: &[(u32, usize)]) -> Option<usize> {
    let mut len = u32::try_from(header).ok()?;
    for &(count, stride) in sections {
        len = len.checked_add(count.checked_mul(u32::try_from(stride).ok()?)?)?;
    }
    usize::try_from(len).ok()
}

/// Reads a little-endian `u32` at `offset`.
fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    let mut buf = [0u8; 4];
    buf.copy_from_slice(&bytes[offset..offset + 4]);
    u32::from_le_bytes(buf)
}

/// Reads a little-endian `i32` at `offset`.
fn read_i32(bytes: &[u8], offset: usize) -> i32 {
    read_u32(bytes, offset) as i32
}

/// Reads a little-endian `f32` at `offset`.
fn read_f32(bytes: &[u8], offset: usize) -> f32 {
    f32::from_bits(read_u32(bytes, offset))
}

/// Decodes a buffer produced by [`encode_motion`].
///
/// This mirrors the Java decoder exactly; both are exercised by the same unit tests so the two
/// implementations cannot drift apart silently.
///
/// # Errors
///
/// Returns [`MotionWireError`] when the magic, version, declared counts or length do not describe
/// a well-formed frame.
pub fn decode_motion(bytes: &[u8]) -> Result<WireMotion, MotionWireError> {
    if bytes.len() < HEADER_BYTES {
        return Err(MotionWireError::Truncated { needed: HEADER_BYTES, available: bytes.len() });
    }
    let magic = read_u32(bytes, 0);
    if magic != MAGIC {
        return Err(MotionWireError::BadMagic(magic));
    }
    let version = u16::try_from(read_u32(bytes, 4) & 0xFFFF).unwrap_or(u16::MAX);
    if version != VERSION {
        return Err(MotionWireError::UnsupportedVersion(version));
    }
    let frame_count = read_u32(bytes, 8);
    let ghost_count = read_u32(bytes, 12);

    let sections = [(frame_count, FRAME_BYTES), (ghost_count, GHOST_BYTES)];
    let Some(needed) = declared_len(HEADER_BYTES, &sections) else {
        return Err(MotionWireError::CountTooLarge {
            section: "frames",
            count: frame_count,
        });
    };
    if bytes.len() < needed {
        return Err(MotionWireError::Truncated { needed, available: bytes.len() });
    }
    if bytes.len() > needed {
        return Err(MotionWireError::TrailingBytes(bytes.len() - needed));
    }

    let mut frames = Vec::with_capacity(frame_count as usize);
    let mut at = HEADER_BYTES;
    for _ in 0..frame_count {
        frames.push(WireMotionFrame {
            node: node_id_from_i32_pair(read_i32(bytes, at), read_i32(bytes, at + 4)),
            changed: read_u32(bytes, at + 8),
            translate_x: read_f32(bytes, at + 12),
            translate_y: read_f32(bytes, at + 16),
            scale_x: read_f32(bytes, at + 20),
            scale_y: read_f32(bytes, at + 24),
            rotate_deg: read_f32(bytes, at + 28),
            opacity: read_f32(bytes, at + 32),
            corner_radius: read_f32(bytes, at + 36),
            color_rgba: read_u32(bytes, at + 40),
        });
        at += FRAME_BYTES;
    }

    let mut completed_ghosts = Vec::with_capacity(ghost_count as usize);
    for _ in 0..ghost_count {
        completed_ghosts
            .push(GhostId(node_id_from_i32_pair(read_i32(bytes, at), read_i32(bytes, at + 4))));
        at += GHOST_BYTES;
    }

    Ok(WireMotion { frames, completed_ghosts })
}

/// `"SCMI"` as a little-endian `u32`: the host → Rust gesture sample batch.
pub const INPUT_MAGIC: u32 = u32::from_le_bytes(*b"SCMI");
/// Fixed header size of a gesture input batch.
pub const INPUT_HEADER_BYTES: usize = 12;
/// Fixed per-sample size of a pan record.
pub const PAN_INPUT_BYTES: usize = 28;
/// Fixed per-sample size of a scroll record.
pub const SCROLL_INPUT_BYTES: usize = 16;

/// `"SCMB"` as a little-endian `u32`: the Rust → host list of recognizers to attach.
pub const BIND_MAGIC: u32 = u32::from_le_bytes(*b"SCMB");
/// Fixed header size of a bind list.
pub const BIND_HEADER_BYTES: usize = 8;
/// Fixed per-record size of a bind.
pub const BIND_BYTES: usize = 12;

/// Gesture samples a host collected since the last frame.
///
/// Hosts that can call Rust directly (iOS, Android) push samples one at a time. A Wasm guest
/// cannot be called with a struct, so a browser batches a frame's samples into this layout and
/// hands over one buffer:
///
/// ```text
/// u32 magic "SCMI"   u32 pan_count   u32 scroll_count
/// pan_count    × { i32 node_hi ; i32 node_lo ; u32 phase ; f32 tx ; f32 ty ; f32 vx ; f32 vy }
/// scroll_count × { i32 node_hi ; i32 node_lo ; f32 x ; f32 y }
/// ```
///
/// `phase` is a [`PanPhase::code`](crate::motion::PanPhase::code): `0` began, `1` changed, `2` ended,
/// `3` cancelled.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MotionInput {
    /// Pan recognizer samples, in the order they were reported.
    pub pans: Vec<crate::motion::PanSample>,
    /// Scroll offsets `(container, x, y)` in points.
    pub scrolls: Vec<(NodeId, f32, f32)>,
}

/// Encodes a gesture input batch into `out`, which is cleared first.
pub fn encode_motion_input(input: &MotionInput, out: &mut Vec<u8>) {
    out.clear();
    out.reserve(
        INPUT_HEADER_BYTES
            + input.pans.len() * PAN_INPUT_BYTES
            + input.scrolls.len() * SCROLL_INPUT_BYTES,
    );
    out.extend_from_slice(&INPUT_MAGIC.to_le_bytes());
    out.extend_from_slice(&(input.pans.len() as u32).to_le_bytes());
    out.extend_from_slice(&(input.scrolls.len() as u32).to_le_bytes());
    for sample in &input.pans {
        let (hi, lo) = node_id_to_i32_pair(sample.node);
        out.extend_from_slice(&hi.to_le_bytes());
        out.extend_from_slice(&lo.to_le_bytes());
        out.extend_from_slice(&sample.phase.code().to_le_bytes());
        out.extend_from_slice(&sample.tx.to_le_bytes());
        out.extend_from_slice(&sample.ty.to_le_bytes());
        out.extend_from_slice(&sample.vx.to_le_bytes());
        out.extend_from_slice(&sample.vy.to_le_bytes());
    }
    for (node, x, y) in &input.scrolls {
        let (hi, lo) = node_id_to_i32_pair(*node);
        out.extend_from_slice(&hi.to_le_bytes());
        out.extend_from_slice(&lo.to_le_bytes());
        out.extend_from_slice(&x.to_le_bytes());
        out.extend_from_slice(&y.to_le_bytes());
    }
}

/// Decodes a gesture input batch produced by [`encode_motion_input`] or its JavaScript mirror.
///
/// # Errors
///
/// Returns [`MotionWireError`] when the magic or the declared counts do not describe a
/// well-formed batch.
pub fn decode_motion_input(bytes: &[u8]) -> Result<MotionInput, MotionWireError> {
    use crate::motion::{PanPhase, PanSample};
    if bytes.len() < INPUT_HEADER_BYTES {
        return Err(MotionWireError::Truncated {
            needed: INPUT_HEADER_BYTES,
            available: bytes.len(),
        });
    }
    let magic = read_u32(bytes, 0);
    if magic != INPUT_MAGIC {
        return Err(MotionWireError::BadMagic(magic));
    }
    let pan_count = read_u32(bytes, 4);
    let scroll_count = read_u32(bytes, 8);
    let sections = [
        (pan_count, PAN_INPUT_BYTES),
        (scroll_count, SCROLL_INPUT_BYTES),
    ];
    let Some(needed) = declared_len(INPUT_HEADER_BYTES, &sections) else {
        return Err(MotionWireError::CountTooLarge {
            section: "pans",
            count: pan_count,
        });
    };
    if bytes.len() < needed {
        return Err(MotionWireError::Truncated { needed, available: bytes.len() });
    }

    let mut at = INPUT_HEADER_BYTES;
    let mut pans = Vec::with_capacity(pan_count as usize);
    for _ in 0..pan_count {
        pans.push(PanSample {
            node: node_id_from_i32_pair(read_i32(bytes, at), read_i32(bytes, at + 4)),
            phase: PanPhase::from_code(read_u32(bytes, at + 8)),
            tx: read_f32(bytes, at + 12),
            ty: read_f32(bytes, at + 16),
            vx: read_f32(bytes, at + 20),
            vy: read_f32(bytes, at + 24),
        });
        at += PAN_INPUT_BYTES;
    }
    let mut scrolls = Vec::with_capacity(scroll_count as usize);
    for _ in 0..scroll_count {
        scrolls.push((
            node_id_from_i32_pair(read_i32(bytes, at), read_i32(bytes, at + 4)),
            read_f32(bytes, at + 8),
            read_f32(bytes, at + 12),
        ));
        at += SCROLL_INPUT_BYTES;
    }
    Ok(MotionInput { pans, scrolls })
}

/// Encodes the recognizers a host must attach into `out`, which is cleared first.
///
/// ```text
/// u32 magic "SCMB"   u32 count
/// count × { u32 kind ; i32 node_hi ; i32 node_lo }   // kind: 0 pan, 1 scroll, 2 zoom
/// ```
pub fn encode_gesture_binds(binds: &[crate::motion_host::GestureBind], out: &mut Vec<u8>) {
    use crate::motion_host::GestureBind;
    out.clear();
    out.reserve(BIND_HEADER_BYTES + binds.len() * BIND_BYTES);
    out.extend_from_slice(&BIND_MAGIC.to_le_bytes());
    out.extend_from_slice(&(binds.len() as u32).to_le_bytes());
    for bind in binds {
        let (kind, node) = match bind {
            GestureBind::Pan(node) => (0u32, *node),
            GestureBind::Scroll(node) => (1u32, *node),
            GestureBind::Zoom(node) => (2u32, *node),
        };
        let (hi, lo) = node_id_to_i32_pair(node);
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&hi.to_le_bytes());
        out.extend_from_slice(&lo.to_le_bytes());
    }
}

/// Decodes a bind list produced by [`encode_gesture_binds`].
///
/// # Errors
///
/// Returns [`MotionWireError`] when the magic or the declared count does not fit the buffer.
pub fn decode_gesture_binds(
    bytes: &[u8],
) -> Result<Vec<crate::motion_host::GestureBind>, MotionWireError> {
    use crate::motion_host::GestureBind;
    if bytes.len() < BIND_HEADER_BYTES {
        return Err(MotionWireError::Truncated {
            needed: BIND_HEADER_BYTES,
            available: bytes.len(),
        });
    }
    let magic = read_u32(bytes, 0);
    if magic != BIND_MAGIC {
        return Err(MotionWireError::BadMagic(magic));
    }
    let count = read_u32(bytes, 4);
    let Some(needed) = declared_len(BIND_HEADER_BYTES, &[(count, BIND_BYTES)]) else {
        return Err(MotionWireError::CountTooLarge {
            section: "binds",
            count,
        });
    };
    if bytes.len() < needed {
        return Err(MotionWireError::Truncated { needed, available: bytes.len() });
    }
    let mut binds = Vec::with_capacity(count as usize);
    let mut at = BIND_HEADER_BYTES;
    for _ in 0..count {
        let node = node_id_from_i32_pair(read_i32(bytes, at + 4), read_i32(bytes, at + 8));
        binds.push(match read_u32(bytes, at) {
            0 => GestureBind::Pan(node),
            2 => GestureBind::Zoom(node),
            _ => GestureBind::Scroll(node),
        });
        at += BIND_BYTES;
    }
    Ok(binds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{Channel, Curve, Driver, MotionEngine, MotionPriority, Timing};

    /// A stable test node id; the protocol only cares about the generational pair, not the tree.
    fn node(n: i32) -> NodeId {
        node_id_from_i32_pair(0, n)
    }

    /// A one-second linear drive, long enough that a mid-flight step is still animating.
    fn linear_one_second() -> Driver {
        Driver::Timing(Timing::new(1.0, Curve::linear()))
    }

    /// Starts one node animating and steps it, yielding a batch with real engine output.
    fn engine_with_one_track() -> (MotionEngine, NodeId) {
        let target = node(7);
        let mut engine = MotionEngine::new();
        engine.start_scalar(
            target,
            Channel::TranslateX,
            0.0,
            0.0,
            100.0,
            linear_one_second(),
            MotionPriority::Standard,
        );
        (engine, target)
    }

    #[test]
    fn a_stepped_batch_round_trips_through_the_wire() {
        let (mut engine, node) = engine_with_one_track();
        let batch = engine.step(0.5);
        let mut buf = Vec::new();
        encode_motion(batch.frames(), &[], &mut buf);

        assert_eq!(buf.len(), HEADER_BYTES + FRAME_BYTES, "one node, fixed stride");
        let decoded = decode_motion(&buf).expect("decodes");
        assert_eq!(decoded.frames.len(), 1);
        let frame = decoded.frames[0];
        assert_eq!(frame.node, node);
        assert!(frame.has(CH_TRANSLATE_X), "the animated channel is flagged");
        assert!(!frame.has(CH_OPACITY), "an untouched channel must not be flagged");
        assert!(frame.translate_x > 0.0, "halfway through a linear timing it has moved");
    }

    #[test]
    fn untouched_channels_keep_their_resting_values() {
        let (mut engine, _) = engine_with_one_track();
        let batch = engine.step(0.25);
        let mut buf = Vec::new();
        encode_motion(batch.frames(), &[], &mut buf);
        let frame = decode_motion(&buf).expect("decodes").frames[0];
        // Scale rests at 1.0 and opacity at 1.0 so a host that ignores the mask still cannot
        // collapse a view to nothing.
        assert_eq!(frame.scale_x, 1.0);
        assert_eq!(frame.scale_y, 1.0);
        assert_eq!(frame.opacity, 1.0);
    }

    #[test]
    fn completed_ghosts_ride_the_same_frame() {
        let ghost = GhostId(node(42));
        let mut buf = Vec::new();
        encode_motion(&[], &[ghost], &mut buf);

        assert_eq!(buf.len(), HEADER_BYTES + GHOST_BYTES);
        let decoded = decode_motion(&buf).expect("decodes");
        assert!(decoded.frames.is_empty(), "a ghost-only frame carries no property records");
        assert_eq!(decoded.completed_ghosts, vec![ghost]);
    }

    #[test]
    fn an_empty_batch_still_encodes_a_valid_header() {
        let mut buf = Vec::new();
        encode_motion(&[], &[], &mut buf);
        assert_eq!(buf.len(), HEADER_BYTES);
        assert_eq!(decode_motion(&buf).expect("decodes"), WireMotion::default());
    }

    #[test]
    fn the_buffer_is_reused_without_reallocating_in_steady_state() {
        let (mut engine, _) = engine_with_one_track();
        let mut buf = Vec::new();
        encode_motion(engine.step(0.1).frames(), &[], &mut buf);
        let capacity = buf.capacity();
        for _ in 0..30 {
            encode_motion(engine.step(0.01).frames(), &[], &mut buf);
        }
        assert_eq!(buf.capacity(), capacity, "steady-state frames must not grow the buffer");
    }

    #[test]
    fn malformed_buffers_are_rejected_rather_than_misread() {
        assert!(matches!(
            decode_motion(&[0u8; 4]),
            Err(MotionWireError::Truncated { needed: HEADER_BYTES, available: 4 })
        ));

        let mut bad_magic = vec![0u8; HEADER_BYTES];
        bad_magic[..4].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        assert!(matches!(decode_motion(&bad_magic), Err(MotionWireError::BadMagic(_))));

        let mut bad_version = Vec::new();
        encode_motion(&[], &[], &mut bad_version);
        bad_version[4..6].copy_from_slice(&99u16.to_le_bytes());
        assert_eq!(decode_motion(&bad_version), Err(MotionWireError::UnsupportedVersion(99)));

        // A frame count that cannot fit must be refused, never used as a length.
        let mut lying_count = Vec::new();
        encode_motion(&[], &[], &mut lying_count);
        lying_count[8..12].copy_from_slice(&1000u32.to_le_bytes());
        assert!(matches!(
            decode_motion(&lying_count),
            Err(MotionWireError::Truncated { .. } | MotionWireError::CountTooLarge { .. })
        ));

        let mut trailing = Vec::new();
        encode_motion(&[], &[], &mut trailing);
        trailing.push(0);
        assert_eq!(decode_motion(&trailing), Err(MotionWireError::TrailingBytes(1)));
    }

    #[test]
    fn channel_bits_match_the_engine_mask_exactly() {
        // The protocol hard-codes the engine's bit assignment; if core ever renumbers a channel
        // this test fails rather than silently animating the wrong property on Android.
        let target = node(3);
        for (channel, bit) in [
            (Channel::TranslateX, CH_TRANSLATE_X),
            (Channel::TranslateY, CH_TRANSLATE_Y),
            (Channel::ScaleX, CH_SCALE_X),
            (Channel::ScaleY, CH_SCALE_Y),
            (Channel::RotateDeg, CH_ROTATE),
            (Channel::Opacity, CH_OPACITY),
            (Channel::CornerRadius, CH_CORNER_RADIUS),
        ] {
            let mut engine = MotionEngine::new();
            engine.start_scalar(
                target,
                channel,
                0.0,
                0.0,
                1.0,
                linear_one_second(),
                MotionPriority::Standard,
            );
            let mut buf = Vec::new();
            encode_motion(engine.step(0.016).frames(), &[], &mut buf);
            let frame = decode_motion(&buf).expect("decodes").frames[0];
            assert_eq!(frame.changed, bit, "{channel:?} must map to bit {bit:#x}");
        }
    }
}

#[cfg(test)]
mod input_tests {
    use super::*;
    use crate::motion::{PanPhase, PanSample};
    use crate::motion_host::GestureBind;

    fn node(n: i32) -> NodeId {
        node_id_from_i32_pair(0, n)
    }

    #[test]
    fn a_gesture_input_batch_round_trips() {
        let input = MotionInput {
            pans: vec![
                PanSample { node: node(1), phase: PanPhase::Began, tx: 0.0, ty: 0.0, vx: 0.0, vy: 0.0 },
                PanSample { node: node(1), phase: PanPhase::Changed, tx: 12.5, ty: -4.0, vx: 0.0, vy: 0.0 },
                PanSample { node: node(1), phase: PanPhase::Ended, tx: 20.0, ty: -6.0, vx: 900.0, vy: -40.0 },
                PanSample { node: node(1), phase: PanPhase::Cancelled, tx: 3.0, ty: 1.0, vx: 0.0, vy: 0.0 },
            ],
            scrolls: vec![(node(2), 0.0, 137.25), (node(3), 8.0, 0.0)],
        };
        let mut bytes = Vec::new();
        encode_motion_input(&input, &mut bytes);
        assert_eq!(
            bytes.len(),
            INPUT_HEADER_BYTES + 4 * PAN_INPUT_BYTES + 2 * SCROLL_INPUT_BYTES,
            "the batch is a fixed stride with no padding"
        );
        assert_eq!(decode_motion_input(&bytes).unwrap(), input);
    }

    #[test]
    fn an_empty_batch_is_just_a_header() {
        let mut bytes = Vec::new();
        encode_motion_input(&MotionInput::default(), &mut bytes);
        assert_eq!(bytes.len(), INPUT_HEADER_BYTES);
        assert_eq!(decode_motion_input(&bytes).unwrap(), MotionInput::default());
    }

    #[test]
    fn a_malformed_input_batch_is_rejected_rather_than_read_past() {
        assert!(matches!(decode_motion_input(&[]), Err(MotionWireError::Truncated { .. })));
        let mut bytes = Vec::new();
        encode_motion_input(&MotionInput::default(), &mut bytes);
        bytes[0] ^= 0xFF;
        assert!(matches!(decode_motion_input(&bytes), Err(MotionWireError::BadMagic(_))));
        // A count the buffer cannot satisfy must not be trusted.
        let mut lying = Vec::new();
        lying.extend_from_slice(&INPUT_MAGIC.to_le_bytes());
        lying.extend_from_slice(&9999u32.to_le_bytes());
        lying.extend_from_slice(&0u32.to_le_bytes());
        assert!(matches!(decode_motion_input(&lying), Err(MotionWireError::Truncated { .. })));
    }

    #[test]
    fn a_bind_list_round_trips() {
        let binds = vec![GestureBind::Pan(node(4)), GestureBind::Scroll(node(5)), GestureBind::Zoom(node(6))];
        let mut bytes = Vec::new();
        encode_gesture_binds(&binds, &mut bytes);
        assert_eq!(bytes.len(), BIND_HEADER_BYTES + 3 * BIND_BYTES);
        assert_eq!(decode_gesture_binds(&bytes).unwrap(), binds);
    }

    #[test]
    fn a_count_that_overflows_a_32_bit_length_is_rejected() {
        let message = |words: &[u32]| {
            words
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect::<Vec<u8>>()
        };
        assert!(matches!(
            decode_motion(&message(&[MAGIC, u32::from(VERSION), 97_612_893, 0])),
            Err(MotionWireError::CountTooLarge {
                section: "frames",
                count: 97_612_893
            })
        ));
        assert!(matches!(
            decode_motion_input(&message(&[INPUT_MAGIC, 153_391_689, 0])),
            Err(MotionWireError::CountTooLarge {
                section: "pans",
                count: 153_391_689
            })
        ));
        assert!(matches!(
            decode_gesture_binds(&message(&[BIND_MAGIC, 357_913_941])),
            Err(MotionWireError::CountTooLarge {
                section: "binds",
                count: 357_913_941
            })
        ));
    }
}
