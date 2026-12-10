//! Minimal RFC 6455 WebSocket codec (std only): the opening handshake and text / ping / close
//! frames, for both the on-device server and the `scion devtools` client.

use std::io::{self, Read, Write};

/// RFC 6455 handshake GUID.
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// Largest frame payload accepted (commands are tiny; this bounds a hostile peer).
pub const MAX_PAYLOAD: usize = 1 << 20;

/// SHA-1 digest (only for the handshake's `Sec-WebSocket-Accept`).
#[must_use]
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in chunk.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (hv, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *hv = hv.wrapping_add(v);
        }
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

/// Standard base64 with padding.
#[must_use]
pub fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `Sec-WebSocket-Accept` for a client `key`.
#[must_use]
pub fn accept_key(key: &str) -> String {
    base64(&sha1(format!("{}{GUID}", key.trim()).as_bytes()))
}

/// A parsed client handshake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handshake {
    /// `Sec-WebSocket-Key`.
    pub key: String,
    /// `Origin`, when a browser sent one.
    pub origin: Option<String>,
    /// Request path, with its query (`/?token=...`).
    pub path: String,
}

/// Parses an HTTP upgrade request; `None` when it is not a WebSocket handshake.
#[must_use]
pub fn parse_handshake(request: &str) -> Option<Handshake> {
    let mut key = None;
    let mut origin = None;
    let mut upgrade = false;
    for line in request.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else { continue };
        match name.trim().to_ascii_lowercase().as_str() {
            "sec-websocket-key" => key = Some(value.trim().to_string()),
            "origin" => origin = Some(value.trim().to_string()),
            "upgrade" => upgrade = value.trim().eq_ignore_ascii_case("websocket"),
            _ => {}
        }
    }
    (upgrade && request.starts_with("GET ")).then_some(())?;
    let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
    Some(Handshake { key: key?, origin, path })
}

/// Whether a browser `Origin` is a loopback page (or absent, for native clients). Rejecting other
/// origins stops arbitrary websites from reaching a developer's device through their browser.
#[must_use]
pub fn origin_allowed(origin: Option<&str>) -> bool {
    let Some(origin) = origin else { return true };
    let host = origin.split("://").nth(1).unwrap_or(origin);
    let host = host.rsplit_once(':').map_or(host, |(h, port)| if port.chars().all(|c| c.is_ascii_digit()) { h } else { host });
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// The server's `101 Switching Protocols` response.
#[must_use]
pub fn handshake_response(key: &str) -> String {
    format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        accept_key(key)
    )
}

/// A decoded frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    /// UTF-8 text.
    Text(String),
    /// Binary payload.
    Binary(Vec<u8>),
    /// Ping with its payload.
    Ping(Vec<u8>),
    /// Pong.
    Pong,
    /// Close.
    Close,
}

/// Encodes one frame; clients must `mask` (RFC 6455 5.3), servers must not.
#[must_use]
pub fn encode(opcode: u8, payload: &[u8], mask: Option<[u8; 4]>) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | (opcode & 0x0F));
    let mask_bit = if mask.is_some() { 0x80 } else { 0 };
    match payload.len() {
        n if n < 126 => out.push(mask_bit | n as u8),
        n if n <= 0xFFFF => {
            out.push(mask_bit | 126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(mask_bit | 127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    match mask {
        Some(key) => {
            out.extend_from_slice(&key);
            let start = out.len();
            out.extend_from_slice(payload);
            apply_mask(&mut out[start..], key);
        }
        None => out.extend_from_slice(payload),
    }
    out
}

/// XORs `data` with the 4-byte `key`, eight bytes at a time (hot-reload frames carry megabytes,
/// and debug builds run this unoptimized).
fn apply_mask(data: &mut [u8], key: [u8; 4]) {
    let wide = u64::from_ne_bytes([key[0], key[1], key[2], key[3], key[0], key[1], key[2], key[3]]);
    let (chunks, rest) = data.as_chunks_mut::<8>();
    for chunk in chunks {
        *chunk = (u64::from_ne_bytes(*chunk) ^ wide).to_ne_bytes();
    }
    for (i, b) in rest.iter_mut().enumerate() {
        *b ^= key[i % 4];
    }
}

/// Encodes a text frame.
#[must_use]
pub fn text(payload: &str, mask: Option<[u8; 4]>) -> Vec<u8> {
    encode(0x1, payload.as_bytes(), mask)
}

/// Reads one frame (unmasking if needed). Fragmented messages are not used by Scion peers and
/// are rejected.
pub fn read_frame(reader: &mut impl Read) -> io::Result<Frame> {
    read_frame_max(reader, MAX_PAYLOAD)
}

/// Like [`read_frame`] with a payload cap of `max` bytes (the device accepts large binary
/// hot-reload frames from `scion dev`).
pub fn read_frame_max(reader: &mut impl Read, max: usize) -> io::Result<Frame> {
    let mut head = [0u8; 2];
    reader.read_exact(&mut head)?;
    let invalid = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    if head[0] & 0x80 == 0 {
        return Err(invalid("fragmented frames are not supported"));
    }
    let opcode = head[0] & 0x0F;
    let masked = head[1] & 0x80 != 0;
    let len = match head[1] & 0x7F {
        126 => {
            let mut b = [0u8; 2];
            reader.read_exact(&mut b)?;
            usize::from(u16::from_be_bytes(b))
        }
        127 => {
            let mut b = [0u8; 8];
            reader.read_exact(&mut b)?;
            usize::try_from(u64::from_be_bytes(b)).map_err(|_| invalid("frame too large"))?
        }
        n => usize::from(n),
    };
    if len > max {
        return Err(invalid("frame too large"));
    }
    let mut key = [0u8; 4];
    if masked {
        reader.read_exact(&mut key)?;
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    if masked {
        apply_mask(&mut payload, key);
    }
    match opcode {
        0x1 => String::from_utf8(payload).map(Frame::Text).map_err(|_| invalid("text frame is not UTF-8")),
        0x2 => Ok(Frame::Binary(payload)),
        0x8 => Ok(Frame::Close),
        0x9 => Ok(Frame::Ping(payload)),
        0xA => Ok(Frame::Pong),
        _ => Err(invalid("unsupported opcode")),
    }
}

/// Client side: sends the upgrade request for `path` on `host` and checks the server's accept key.
pub fn client_handshake(stream: &mut (impl Read + Write), host: &str, path: &str) -> io::Result<()> {
    let nonce: [u8; 16] = std::array::from_fn(|i| {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        (t >> (i % 4 * 8)) as u8 ^ (i as u8).wrapping_mul(97)
    });
    let key = base64(&nonce);
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    )?;
    let response = read_http_head(stream)?;
    let expected = accept_key(&key);
    let ok = response.starts_with("HTTP/1.1 101")
        && response.lines().any(|l| {
            l.split_once(':').is_some_and(|(n, v)| n.trim().eq_ignore_ascii_case("sec-websocket-accept") && v.trim() == expected)
        });
    if ok {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidData, "WebSocket handshake rejected"))
    }
}

/// Reads an HTTP head up to the blank line (max 8 KiB).
pub fn read_http_head(stream: &mut impl Read) -> io::Result<String> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 8 * 1024 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "HTTP head too large"));
        }
        stream.read_exact(&mut byte)?;
        head.push(byte[0]);
    }
    Ok(String::from_utf8_lossy(&head).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_6455_accept_key_and_sha1_vectors() {
        // RFC 6455 section 1.3 example.
        assert_eq!(accept_key("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        let hex: String = sha1(b"abc").iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"Man"), "TWFu");
    }

    #[test]
    fn frames_round_trip_masked_and_unmasked() {
        for len in [0usize, 5, 125, 126, 70_000] {
            let body = "x".repeat(len);
            let masked = text(&body, Some([1, 2, 3, 4]));
            assert_eq!(read_frame(&mut masked.as_slice()).unwrap(), Frame::Text(body.clone()));
            let plain = text(&body, None);
            assert_eq!(read_frame(&mut plain.as_slice()).unwrap(), Frame::Text(body));
        }
        assert_eq!(read_frame(&mut encode(0x8, &[], None).as_slice()).unwrap(), Frame::Close);
    }

    #[test]
    fn handshake_requires_upgrade_and_loopback_origins() {
        let req = "GET / HTTP/1.1\r\nHost: 127.0.0.1:9339\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: abc==\r\nOrigin: http://127.0.0.1:9340\r\n\r\n";
        let hs = parse_handshake(req).expect("handshake");
        assert_eq!(hs.key, "abc==");
        assert!(origin_allowed(hs.origin.as_deref()));
        assert!(origin_allowed(Some("http://localhost:3000")));
        assert!(origin_allowed(None));
        assert!(!origin_allowed(Some("https://evil.example")));
        assert!(!origin_allowed(Some("http://127.0.0.1.evil.example")));
        assert!(parse_handshake("GET / HTTP/1.1\r\nHost: x\r\n\r\n").is_none());
    }
}

#[cfg(test)]
mod mask_tests {
    use super::*;

    #[test]
    fn masked_frames_round_trip_at_every_length() {
        for len in [0usize, 1, 7, 8, 9, 125, 126, 65_536, 70_001] {
            let payload: Vec<u8> = (0..len).map(|i| (i * 31 % 251) as u8).collect();
            let frame = encode(0x2, &payload, Some([0x12, 0x34, 0x56, 0x78]));
            assert_eq!(read_frame_max(&mut frame.as_slice(), 1 << 20).unwrap(), Frame::Binary(payload), "len {len}");
        }
    }
}
