//! Flat binary frame protocol for the Android mounter: one frame's [`PackedBatch`] serialized
//! little-endian into a single buffer that crosses JNI once per frame as a direct `ByteBuffer`
//! (`ScionViewMounter.applyFrame(ByteBuffer, int)`), replacing the five-array
//! `applyBatch(int[], float[], int[], String[], byte[][])` crossing and its per-string JNI
//! allocations.
//!
//! Layout (all integers little-endian):
//!
//! ```text
//! u32 magic "SCNW"   u16 version = 2   u16 flags = 0
//! u32 opcode_count   u32 float_count   u32 string_count   u32 blob_count
//! i32 opcodes[opcode_count]
//! f32 floats[float_count]
//! string_count × { i32 id ; if id >= 0: u32 byte_len, utf8[byte_len] }
//! blob_count   × { u32 byte_len, bytes[byte_len] }
//! ```
//!
//! String slot `i` of the frame carries the id [`StringInterner::encode_table`] produced for it:
//! a non-negative id is new this frame and ships its UTF-8 bytes once; a negative id
//! (`-(id + 1)`) names a string the mounter already cached, so no bytes travel. Blobs
//! (`RegisterFont` bytes) are rare and always inline.
//!
//! The module is safe Rust and compiles on every host so the encoder and the decoder the Java
//! mounter mirrors are unit-tested together.

use std::fmt;

use crate::pack::{PackedBatch, base64_encode, base64_len};

/// `"SCNW"` as a little-endian `u32`.
pub const MAGIC: u32 = u32::from_le_bytes(*b"SCNW");
/// Protocol version the Java decoder accepts. 2 added `OP_SET_TAG` to the opcode stream, which a
/// version 1 mounter can neither read nor skip.
pub const VERSION: u16 = 2;
/// Fixed header size in bytes.
pub const HEADER_BYTES: usize = 24;

/// Why a frame buffer was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireError {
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
        /// `opcodes`, `floats`, `strings` or `blobs`.
        section: &'static str,
        /// The declared count.
        count: u32,
    },
    /// A string slot's bytes are not UTF-8.
    InvalidUtf8 {
        /// Slot index.
        slot: usize,
    },
    /// Bytes remain after the last blob.
    TrailingBytes(usize),
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { needed, available } => {
                write!(f, "frame truncated: needed {needed} bytes, {available} available")
            }
            Self::BadMagic(m) => write!(f, "bad frame magic {m:#010x}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported frame protocol version {v}"),
            Self::CountTooLarge { section, count } => {
                write!(f, "{section} count {count} does not fit in the frame")
            }
            Self::InvalidUtf8 { slot } => write!(f, "string slot {slot} is not UTF-8"),
            Self::TrailingBytes(n) => write!(f, "{n} trailing bytes after the last blob"),
        }
    }
}

impl std::error::Error for WireError {}

/// A decoded frame, as the Java mounter sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WireFrame {
    /// Flat integer command stream.
    pub opcodes: Vec<i32>,
    /// Flat float payload stream.
    pub floats: Vec<f32>,
    /// Per-slot interner id and, for new slots, the text.
    pub strings: Vec<WireString>,
    /// Inline binary blobs.
    pub blobs: Vec<Vec<u8>>,
}

/// One string-table slot on the wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireString {
    /// Interner id: `>= 0` new (text present), `< 0` cached as `-(id + 1)`.
    pub id: i32,
    /// The text, present only for new ids.
    pub text: Option<String>,
}

/// Bytes the encoded frame will take, for pre-sizing buffers.
#[must_use]
pub fn encoded_len(batch: &PackedBatch, string_ids: &[i32]) -> usize {
    let strings: usize = batch
        .strings
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let len = batch.picture(i).map_or(s.len(), |bytes| base64_len(bytes.len()));
            4 + if string_ids.get(i).is_some_and(|id| *id >= 0) { 4 + len } else { 0 }
        })
        .sum();
    let blobs: usize = batch.blobs.iter().map(|b| 4 + b.len()).sum();
    HEADER_BYTES + batch.opcodes.len() * 4 + batch.floats.len() * 4 + strings + blobs
}

/// Appends `batch` to `out` in the wire layout. `string_ids` is the parallel table from
/// [`crate::StringInterner::encode_batch`] (a missing entry is treated as new).
pub fn encode_frame(batch: &PackedBatch, string_ids: &[i32], out: &mut Vec<u8>) {
    out.reserve(encoded_len(batch, string_ids));
    out.extend_from_slice(&MAGIC.to_le_bytes());
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(batch.opcodes.len() as u32).to_le_bytes());
    out.extend_from_slice(&(batch.floats.len() as u32).to_le_bytes());
    out.extend_from_slice(&(batch.strings.len() as u32).to_le_bytes());
    out.extend_from_slice(&(batch.blobs.len() as u32).to_le_bytes());
    for op in &batch.opcodes {
        out.extend_from_slice(&op.to_le_bytes());
    }
    for f in &batch.floats {
        out.extend_from_slice(&f.to_le_bytes());
    }
    for (i, s) in batch.strings.iter().enumerate() {
        let id = string_ids.get(i).copied().unwrap_or(i as i32);
        out.extend_from_slice(&id.to_le_bytes());
        if id < 0 {
            continue;
        }
        if let Some(bytes) = batch.picture(i) {
            out.extend_from_slice(&(base64_len(bytes.len()) as u32).to_le_bytes());
            base64_encode(bytes, out);
        } else {
            out.extend_from_slice(&(s.len() as u32).to_le_bytes());
            out.extend_from_slice(s.as_bytes());
        }
    }
    for blob in &batch.blobs {
        out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        out.extend_from_slice(blob);
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], WireError> {
        let available = self.bytes.len() - self.pos;
        if n > available {
            return Err(WireError::Truncated { needed: n, available });
        }
        let out = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    fn u32(&mut self) -> Result<u32, WireError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn i32(&mut self) -> Result<i32, WireError> {
        self.u32().map(|v| v as i32)
    }

    fn u16(&mut self) -> Result<u16, WireError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }
}

/// Decodes a frame produced by [`encode_frame`], the reference for the Java decoder; every
/// malformed shape is an error, never a panic or an out-of-bounds read.
///
/// # Errors
/// See [`WireError`].
pub fn decode_frame(bytes: &[u8]) -> Result<WireFrame, WireError> {
    let mut r = Reader { bytes, pos: 0 };
    let magic = r.u32()?;
    if magic != MAGIC {
        return Err(WireError::BadMagic(magic));
    }
    let version = r.u16()?;
    if version != VERSION {
        return Err(WireError::UnsupportedVersion(version));
    }
    let _flags = r.u16()?;
    let opcode_count = r.u32()?;
    let float_count = r.u32()?;
    let string_count = r.u32()?;
    let blob_count = r.u32()?;

    // Every count names at least one more byte per element (4 for the primitive sections, 4 for
    // a string id, 4 for a blob length), so a count past the remaining bytes is bogus.
    let fits = |count: u32, bytes_each: usize, section: &'static str, r: &Reader<'_>| {
        if (count as usize).checked_mul(bytes_each).is_none_or(|n| n > r.remaining()) {
            Err(WireError::CountTooLarge { section, count })
        } else {
            Ok(())
        }
    };
    fits(opcode_count, 4, "opcodes", &r)?;
    let opcodes = r
        .take(opcode_count as usize * 4)?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| i32::from_le_bytes(c))
        .collect();
    fits(float_count, 4, "floats", &r)?;
    let floats = r
        .take(float_count as usize * 4)?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| f32::from_le_bytes(c))
        .collect();
    fits(string_count, 4, "strings", &r)?;
    let mut strings = Vec::with_capacity(string_count as usize);
    for slot in 0..string_count as usize {
        let id = r.i32()?;
        let text = if id >= 0 {
            let len = r.u32()? as usize;
            let raw = r.take(len)?;
            Some(String::from_utf8(raw.to_vec()).map_err(|_| WireError::InvalidUtf8 { slot })?)
        } else {
            None
        };
        strings.push(WireString { id, text });
    }
    fits(blob_count, 4, "blobs", &r)?;
    let mut blobs = Vec::with_capacity(blob_count as usize);
    for _ in 0..blob_count {
        let len = r.u32()? as usize;
        blobs.push(r.take(len)?.to_vec());
    }
    if r.remaining() > 0 {
        return Err(WireError::TrailingBytes(r.remaining()));
    }
    Ok(WireFrame { opcodes, floats, strings, blobs })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::StringInterner;

    fn sample() -> PackedBatch {
        PackedBatch {
            opcodes: vec![1, 2, -3, i32::MAX, i32::MIN],
            floats: vec![0.0, 1.5, -2.25, f32::MAX],
            strings: vec!["Hello".to_string(), "wörld".to_string(), "Hello".to_string()],
            blobs: vec![vec![1, 2, 3], Vec::new()],
            pictures: Vec::new(),
        }
    }

    /// A picture crosses once, as the text Java decodes. A cell that shows it again costs its number and nothing of its size.
    #[test]
    fn a_picture_is_written_as_text_only_when_java_does_not_have_it() {
        use scion_core::{ContentMode, ImageSource, MutationOp, node_id_from_i32_pair};
        let show = |node, seed: u8| MutationOp::SetImage {
            id: node_id_from_i32_pair(0, node),
            source: ImageSource::Bytes((0..70_001u32).map(|i| (i * 7) as u8 ^ seed).collect()),
            content_mode: ContentMode::Cover,
        };
        let mut interner = StringInterner::new();
        let mut send = |ops: &[MutationOp]| {
            let batch = crate::pack::pack_raw(ops);
            assert_eq!(crate::pack::unpack_batch(&batch).as_deref(), Ok(ops));
            let ids = interner.encode_batch(&batch);
            let mut out = Vec::new();
            encode_frame(&batch, &ids, &mut out);
            assert_eq!(out.len(), encoded_len(&batch, &ids));
            (ids, out)
        };
        let (ids, out) = send(&[show(1, 0), show(2, 0), show(3, 9)]);
        assert_eq!(ids, [0, 1], "two cells with one picture share it");
        let first = decode_frame(&out).unwrap().strings[0].text.clone().unwrap();
        assert_eq!((first.len(), &first[..8], &first[first.len() - 4..]), (93_336, "AAcOFRwj", "CRA="));
        let (ids, out) = send(&[show(4, 9), show(1, 0)]);
        assert_eq!(ids, [-2, -1]);
        assert!(out.len() < 100, "{} bytes", out.len());
        // The same length, and one byte that differs where nothing looks at first.
        let MutationOp::SetImage { source: ImageSource::Bytes(mut other), id, content_mode } = show(5, 0) else { unreachable!() };
        other[4_321] ^= 1;
        assert_eq!(send(&[MutationOp::SetImage { source: ImageSource::Bytes(other), id, content_mode }]).0, [2]);
    }

    #[test]
    fn roundtrips_with_new_and_cached_strings() {
        let batch = sample();
        let mut interner = StringInterner::new();
        let ids = interner.encode_table(&batch.strings);
        let mut out = Vec::new();
        encode_frame(&batch, &ids, &mut out);
        assert_eq!(out.len(), encoded_len(&batch, &ids));
        let frame = decode_frame(&out).unwrap();
        assert_eq!(frame.opcodes, batch.opcodes);
        assert_eq!(frame.floats, batch.floats);
        assert_eq!(frame.blobs, batch.blobs);
        assert_eq!(frame.strings.len(), 3);
        assert_eq!(frame.strings[0].text.as_deref(), Some("Hello"));
        assert_eq!(frame.strings[1].text.as_deref(), Some("wörld"));

        // The next frame reuses both strings: ids negative, no text bytes.
        let ids2 = interner.encode_table(&batch.strings);
        let mut out2 = Vec::new();
        encode_frame(&batch, &ids2, &mut out2);
        let frame2 = decode_frame(&out2).unwrap();
        assert!(frame2.strings.iter().all(|s| s.id < 0 && s.text.is_none()));
        assert!(out2.len() < out.len());
    }

    #[test]
    fn empty_batch_is_a_bare_header() {
        let mut out = Vec::new();
        encode_frame(&PackedBatch::default(), &[], &mut out);
        assert_eq!(out.len(), HEADER_BYTES);
        assert_eq!(decode_frame(&out).unwrap(), WireFrame::default());
    }

    #[test]
    fn rejects_malformed_buffers_without_panicking() {
        let batch = sample();
        let ids: Vec<i32> = (0..3).collect();
        let mut good = Vec::new();
        encode_frame(&batch, &ids, &mut good);

        assert!(matches!(decode_frame(&[]), Err(WireError::Truncated { .. })));
        assert!(matches!(decode_frame(&good[..HEADER_BYTES - 1]), Err(WireError::Truncated { .. })));

        let mut bad_magic = good.clone();
        bad_magic[0] = b'X';
        assert!(matches!(decode_frame(&bad_magic), Err(WireError::BadMagic(_))));

        let mut bad_version = good.clone();
        bad_version[4] = 9;
        assert_eq!(decode_frame(&bad_version), Err(WireError::UnsupportedVersion(9)));

        let mut huge_ops = good.clone();
        huge_ops[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(decode_frame(&huge_ops), Err(WireError::CountTooLarge { section: "opcodes", .. })));

        let mut huge_strings = good.clone();
        huge_strings[16..20].copy_from_slice(&1_000_000u32.to_le_bytes());
        assert!(matches!(decode_frame(&huge_strings), Err(WireError::CountTooLarge { section: "strings", .. })));

        // A string length that runs past the end.
        let string_len_at = HEADER_BYTES + batch.opcodes.len() * 4 + batch.floats.len() * 4 + 4;
        let mut long_string = good.clone();
        long_string[string_len_at..string_len_at + 4].copy_from_slice(&5_000u32.to_le_bytes());
        assert!(matches!(decode_frame(&long_string), Err(WireError::Truncated { .. })));

        // Invalid UTF-8 inside a string slot.
        let mut bad_utf8 = good.clone();
        bad_utf8[string_len_at + 4] = 0xFF;
        assert_eq!(decode_frame(&bad_utf8), Err(WireError::InvalidUtf8 { slot: 0 }));

        // Every truncation point fails cleanly.
        for cut in 0..good.len() {
            assert!(decode_frame(&good[..cut]).is_err(), "cut at {cut} decoded");
        }
        let mut trailing = good.clone();
        trailing.push(0);
        assert_eq!(decode_frame(&trailing), Err(WireError::TrailingBytes(1)));
    }
}
