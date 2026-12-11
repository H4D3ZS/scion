//! Zero-bloat QR scanner bridge (`PlatformView` slot `"scion.qr_scanner"`).
//!
//! - **iOS:** Backed by native `AVCaptureSession` + `AVCaptureMetadataOutput` (zero third-party SDKs).
//! - **Android:** Backed by native `Camera2` grayscale luma frames decoded in pure Rust via `rqrr`
//!   (zero MLKit, zero Google Play Services).

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock, PoisonError};

/// `PlatformView` slot name used by `cx.platform_view(QR_SCANNER_SLOT)`.
pub const QR_SCANNER_SLOT: &str = "scion.qr_scanner";

/// A single decoded QR payload emitted by the native camera pipeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrScanResult {
    /// Decoded UTF-8 QR content (e.g. `scion://preview?url=...` or `tcp://...`).
    pub payload: String,
    /// Monotonic capture timestamp in milliseconds, if supplied by the platform.
    pub timestamp_ms: u64,
}

static QR_QUEUE: OnceLock<Mutex<VecDeque<QrScanResult>>> = OnceLock::new();

fn queue() -> &'static Mutex<VecDeque<QrScanResult>> {
    QR_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()))
}

/// Pushes a scanned QR payload into the process-wide queue (invoked by `scion-ios` / `scion-android`
/// camera callbacks or deterministic desktop tests).
pub fn deliver_scanned_qr(payload: impl Into<String>, timestamp_ms: u64) {
    let mut q = queue().lock().unwrap_or_else(PoisonError::into_inner);
    q.push_back(QrScanResult {
        payload: payload.into(),
        timestamp_ms,
    });
}

/// Drains all scanned QR results accumulated since the previous call.
#[must_use]
pub fn drain_scanned_qr() -> Vec<QrScanResult> {
    let mut q = queue().lock().unwrap_or_else(PoisonError::into_inner);
    q.drain(..).collect()
}

/// Decodes the first QR symbol found in an 8-bit grayscale (`Y`-plane) camera frame using pure-Rust
/// `rqrr` (zero MLKit or Play Services dependencies).
#[must_use]
pub fn decode_qr_luma(width: usize, height: usize, luma: &[u8]) -> Option<String> {
    if width == 0 || height == 0 || luma.len() < width.saturating_mul(height) {
        return None;
    }
    let mut img = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
        luma[y * width + x]
    });
    for grid in img.detect_grids() {
        if let Ok((_meta, content)) = grid.decode()
            && !content.is_empty()
        {
            return Some(content);
        }
    }
    None
}

/// Decodes a grayscale `Y`-plane frame and, if a QR code is present, delivers it straight to
/// [`deliver_scanned_qr`], returning the decoded payload.
#[must_use]
pub fn decode_and_deliver_luma(
    width: usize,
    height: usize,
    luma: &[u8],
    timestamp_ms: u64,
) -> Option<String> {
    let payload = decode_qr_luma(width, height, luma)?;
    deliver_scanned_qr(payload.clone(), timestamp_ms);
    Some(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_blank_frame_returns_none_and_delivery_queue_roundtrips() {
        assert_eq!(decode_qr_luma(0, 0, &[]), None);
        assert_eq!(decode_qr_luma(16, 16, &vec![255u8; 256]), None);

        let _ = drain_scanned_qr();
        deliver_scanned_qr("scion://preview?url=http://192.168.1.5:8787/manifest.json", 42);
        let items = drain_scanned_qr();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].timestamp_ms, 42);
        assert!(items[0].payload.starts_with("scion://preview"));
    }
}
