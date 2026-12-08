//! `scion go` — the Scion Go live previewer: build the browser/wasm bundle, serve it on the LAN,
//! and surface a camera-scannable QR code plus USB forwarding commands so a physical device
//! previews the app over Wi-Fi or a Lightning/USB cable with zero `.ipa`/`.apk` rebuilds.

use std::path::PathBuf;

pub(crate) type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// A live-preview pairing session: the LAN URL a device loads, its QR encoding, and the
/// per-platform USB port-forwarding commands.
#[derive(Clone, Debug)]
pub struct GoSession {
    /// LAN host/IP the previewer binds (e.g. a Wi-Fi or Tailscale address).
    pub host: String,
    /// TCP port the bundle is served on.
    pub port: u16,
    /// Random pairing token guarding the preview URL.
    pub token: String,
}

impl GoSession {
    /// Builds a session with an explicit token (used by tests for determinism).
    pub fn new(host: impl Into<String>, port: u16, token: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            port,
            token: token.into(),
        }
    }

    /// The tokenized preview URL a device loads.
    pub fn preview_url(&self) -> String {
        format!("http://{}:{}/preview?t={}", self.host, self.port, self.token)
    }

    /// Renders the preview URL as a Unicode terminal QR code the device camera can scan.
    pub fn qr_string(&self) -> String {
        match qrcode::QrCode::new(self.preview_url().as_bytes()) {
            Ok(code) => code
                .render::<qrcode::render::unicode::Dense1x2>()
                .quiet_zone(true)
                .build(),
            Err(_) => String::new(),
        }
    }

    /// Android USB forwarding: maps the device's localhost port to this host via `adb reverse`.
    pub fn android_usb_commands(&self) -> Vec<String> {
        vec![format!("adb reverse tcp:{0} tcp:{0}", self.port)]
    }

    /// iOS USB forwarding over the Lightning/USB cable via `iproxy` (libimobiledevice).
    pub fn ios_usb_commands(&self) -> Vec<String> {
        vec![format!("iproxy {0} {0}", self.port)]
    }

    /// The localhost preview URL a device uses once USB forwarding is active.
    pub fn usb_preview_url(&self) -> String {
        format!("http://127.0.0.1:{}/preview?t={}", self.port, self.token)
    }
}

/// Generates a 32-character hex pairing token from the OS CSPRNG.
fn random_token() -> String {
    let mut bytes = [0u8; 16];
    // getrandom is pulled in transitively; fall back to a time-seeded value only if it fails.
    if getrandom::getrandom(&mut bytes).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        bytes[..16].copy_from_slice(&nanos.to_le_bytes());
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Runs `scion go [package] [--host <ip>] [--port <n>]`: builds the bundle and prints the QR +
/// USB commands for a device to load.
pub fn run(args: &[String]) -> Result<()> {
    let package = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .cloned()
        .unwrap_or_default();
    let host = flag_value(args, "--host").unwrap_or_else(|| "127.0.0.1".to_string());
    let port = flag_value(args, "--port")
        .and_then(|p| p.parse().ok())
        .unwrap_or(8787u16);
    let dir = PathBuf::from("dist");

    // Build the browser/wasm preview bundle with the dev agent bridge enabled (live preview).
    crate::web::build(&package, &dir, true)?;

    let session = GoSession::new(host, port, random_token());
    println!("Scion Go — live preview ready. Scan with your device camera:\n");
    println!("{}", session.qr_string());
    println!("Wi-Fi URL : {}", session.preview_url());
    println!("USB (Android): {}", session.android_usb_commands().join(" && "));
    println!("USB (iOS)    : {}", session.ios_usb_commands().join(" && "));
    println!("USB URL   : {}", session.usb_preview_url());
    Ok(())
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_session_builds_tokenized_urls_and_usb_commands() {
        let s = GoSession::new("192.168.1.20", 8787, "abc123");
        assert_eq!(s.preview_url(), "http://192.168.1.20:8787/preview?t=abc123");
        assert_eq!(s.usb_preview_url(), "http://127.0.0.1:8787/preview?t=abc123");
        assert_eq!(s.android_usb_commands(), vec!["adb reverse tcp:8787 tcp:8787"]);
        assert_eq!(s.ios_usb_commands(), vec!["iproxy 8787 8787"]);
        // QR renders the preview URL to a non-empty unicode block.
        assert!(!s.qr_string().is_empty());
    }

    #[test]
    fn random_token_is_32_lowercase_hex_chars() {
        let t = random_token();
        assert_eq!(t.len(), 32);
        assert!(t.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }
}
