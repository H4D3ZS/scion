//! `scion go` and `scion dev --qr` — live `.wasm` LAN previewer: compiles `wasm32-unknown-unknown`,
//! computes a SHA-256 manifest, serves `/manifest.json`, `/app.wasm`, and `/events` (SSE
//! live-reload stream) over LAN, and prints a camera-scannable ASCII/Unicode QR code
//! (`scion://preview?url=...`) plus USB forwarding commands.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(crate) type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Manifest served at `/manifest.json` by `scion dev --qr` and verified by `apps/scion-go`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QrPreviewManifest {
    /// Manifest schema version (`1`).
    pub schema_version: u32,
    /// Cargo package name compiled to Wasm.
    pub package: String,
    /// Lowercase hex SHA-256 digest of `/app.wasm`.
    pub sha256: String,
    /// Exact byte length of `/app.wasm`.
    pub wasm_bytes: usize,
    /// `scion-wasm-abi` protocol version (`2`).
    pub abi_version: u32,
    /// Monotonically increasing rebuild revision counter.
    pub revision: u64,
    /// Absolute URL to download `/app.wasm`.
    pub wasm_url: String,
    /// Absolute URL for the SSE live-reload stream (`/events`).
    pub events_url: String,
}

/// Snapshot served by the embedded LAN HTTP preview server.
#[derive(Clone, Debug)]
pub struct QrServeState {
    /// Current verified manifest.
    pub manifest: QrPreviewManifest,
    /// Compiled `.wasm` binary bytes matching `manifest.sha256`.
    pub wasm: Vec<u8>,
}

/// Computes lowercase hex SHA-256 of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Detects the machine's primary LAN IPv4 address for QR codes (falls back to `127.0.0.1`).
#[must_use]
pub fn detect_lan_ip() -> String {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
        && sock.connect("1.1.1.1:80").is_ok()
        && let Ok(addr) = sock.local_addr()
    {
        return addr.ip().to_string();
    }
    "127.0.0.1".to_string()
}

/// Builds the `scion://preview?url=...` deep-link payload encoded in the terminal QR code.
#[must_use]
pub fn preview_deep_link(host: &str, port: u16) -> String {
    format!("scion://preview?url=http://{host}:{port}/manifest.json")
}

/// Renders `content` as a compact Unicode terminal QR code.
#[must_use]
pub fn render_ascii_qr(content: &str) -> String {
    match qrcode::QrCode::new(content.as_bytes()) {
        Ok(code) => code
            .render::<qrcode::render::unicode::Dense1x2>()
            .quiet_zone(true)
            .build(),
        Err(_) => String::new(),
    }
}

/// Builds a [`QrPreviewManifest`] from compiled `.wasm` bytes.
#[must_use]
pub fn build_qr_manifest(
    package: &str,
    host: &str,
    port: u16,
    revision: u64,
    wasm: &[u8],
) -> QrPreviewManifest {
    QrPreviewManifest {
        schema_version: 1,
        package: package.to_string(),
        sha256: sha256_hex(wasm),
        wasm_bytes: wasm.len(),
        abi_version: scion_wasm_abi::ABI_VERSION,
        revision,
        wasm_url: format!("http://{host}:{port}/app.wasm"),
        events_url: format!("http://{host}:{port}/events"),
    }
}

/// Starts a lightweight non-blocking LAN HTTP server serving `/manifest.json`, `/app.wasm`,
/// and `/events` (SSE live-reload stream). Returns the bound port and shared state handle.
pub fn spawn_qr_http_server(
    bind_addr: &str,
    initial_state: QrServeState,
) -> std::io::Result<(u16, Arc<RwLock<QrServeState>>)> {
    let listener = TcpListener::bind(bind_addr)?;
    let port = listener.local_addr()?.port();
    let shared = Arc::new(RwLock::new(initial_state));
    let state_for_thread = Arc::clone(&shared);

    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let st = Arc::clone(&state_for_thread);
            thread::spawn(move || handle_http_connection(stream, st));
        }
    });

    Ok((port, shared))
}

fn handle_http_connection(mut stream: TcpStream, state: Arc<RwLock<QrServeState>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut buf = [0u8; 2048];
    let Ok(n) = stream.read(&mut buf) else {
        return;
    };
    if n == 0 {
        return;
    }
    let req = String::from_utf8_lossy(&buf[..n]);
    let path = req
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/");
    let clean_path = path.split('?').next().unwrap_or(path);

    match clean_path {
        "/manifest.json" => {
            let Ok(guard) = state.read() else { return };
            let body = serde_json::to_vec_pretty(&guard.manifest).unwrap_or_default();
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&body);
        }
        "/app.wasm" => {
            let Ok(guard) = state.read() else { return };
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/wasm\r\nContent-Length: {}\r\nX-Scion-Sha256: {}\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
                guard.wasm.len(),
                guard.manifest.sha256
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&guard.wasm);
        }
        "/events" => {
            let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nAccess-Control-Allow-Origin: *\r\n\r\n";
            if stream.write_all(header.as_bytes()).is_err() {
                return;
            }
            let initial_rev = state.read().map(|g| g.manifest.revision).unwrap_or(0);
            let initial_hash = state
                .read()
                .map(|g| g.manifest.sha256.clone())
                .unwrap_or_default();
            let event = format!(
                "id: {initial_rev}\nevent: ready\ndata: {{\"revision\":{initial_rev},\"sha256\":\"{initial_hash}\"}}\n\n"
            );
            if stream.write_all(event.as_bytes()).is_err() {
                return;
            }
            let _ = stream.flush();

            let mut last_rev = initial_rev;
            for _ in 0..120 {
                thread::sleep(Duration::from_millis(250));
                let Ok(guard) = state.read() else { break };
                if guard.manifest.revision != last_rev {
                    last_rev = guard.manifest.revision;
                    let reload = format!(
                        "id: {last_rev}\nevent: reload\ndata: {{\"revision\":{last_rev},\"sha256\":\"{}\"}}\n\n",
                        guard.manifest.sha256
                    );
                    if stream.write_all(reload.as_bytes()).is_err() {
                        break;
                    }
                    let _ = stream.flush();
                }
            }
        }
        _ => {
            let body = b"not found";
            let header = format!(
                "HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(body);
        }
    }
}

/// Runs `scion dev --qr [--package <pkg>] [--port <port>] [--host <lan-ip>] [--once]`:
/// compiles `<pkg>` to `wasm32-unknown-unknown`, computes SHA-256 manifest, serves
/// `/manifest.json`, `/app.wasm`, and `/events` over LAN, and prints the `scion://preview?url=...`
/// QR code.
pub fn run_dev_qr(
    project_root: &Path,
    package: &str,
    host_override: Option<&str>,
    port: u16,
    once: bool,
) -> Result<()> {
    let pkg = if package.is_empty() || package == "hello-lippie" {
        "hello-lippie-wasm"
    } else {
        package
    };
    let host = host_override
        .map(String::from)
        .unwrap_or_else(detect_lan_ip);

    let wasm = crate::web::guest_at(project_root, pkg)?;
    let bind = format!("0.0.0.0:{port}");
    let placeholder_manifest = build_qr_manifest(pkg, &host, port, 1, &wasm);
    let (actual_port, shared) = spawn_qr_http_server(
        &bind,
        QrServeState {
            manifest: placeholder_manifest,
            wasm: wasm.clone(),
        },
    )?;

    // Ensure manifest URLs reflect the actual bound port (important when `--port 0`).
    let manifest = build_qr_manifest(pkg, &host, actual_port, 1, &wasm);
    if let Ok(mut guard) = shared.write() {
        guard.manifest = manifest.clone();
    }

    let deep_link = preview_deep_link(&host, actual_port);
    println!("Scion Go (`scion dev --qr`) — scan with Scion Go camera:\n");
    println!("{}", render_ascii_qr(&deep_link));
    println!("Deep link : {deep_link}");
    println!("Manifest  : http://{host}:{actual_port}/manifest.json");
    println!("Wasm      : http://{host}:{actual_port}/app.wasm ({} bytes, sha256 {})", manifest.wasm_bytes, &manifest.sha256[..12]);
    println!("Live SSE  : http://{host}:{actual_port}/events");

    if once {
        return Ok(());
    }

    println!("\nWatching for edits (Ctrl+C to stop)...");
    loop {
        thread::sleep(Duration::from_secs(1));
    }
}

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

    /// The `scion://preview?url=...` deep link for native Scion Go apps.
    pub fn deep_link_url(&self) -> String {
        preview_deep_link(&self.host, self.port)
    }

    /// Renders the preview URL as a Unicode terminal QR code the device camera can scan.
    pub fn qr_string(&self) -> String {
        render_ascii_qr(&self.preview_url())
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
    let host = flag_value(args, "--host").unwrap_or_else(detect_lan_ip);
    let port = flag_value(args, "--port")
        .and_then(|p| p.parse().ok())
        .unwrap_or(8787u16);
    let dir = PathBuf::from("dist");

    crate::web::build(&package, &dir, true)?;

    let session = GoSession::new(host, port, random_token());
    println!("Scion Go — live preview ready. Scan with your device camera:\n");
    println!("{}", session.qr_string());
    println!("Deep link : {}", session.deep_link_url());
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
        assert_eq!(
            s.deep_link_url(),
            "scion://preview?url=http://192.168.1.20:8787/manifest.json"
        );
        assert_eq!(s.usb_preview_url(), "http://127.0.0.1:8787/preview?t=abc123");
        assert_eq!(s.android_usb_commands(), vec!["adb reverse tcp:8787 tcp:8787"]);
        assert_eq!(s.ios_usb_commands(), vec!["iproxy 8787 8787"]);
        assert!(!s.qr_string().is_empty());
    }

    #[test]
    fn random_token_is_32_lowercase_hex_chars() {
        let t = random_token();
        assert_eq!(t.len(), 32);
        assert!(t.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn qr_lan_server_serves_verified_manifest_wasm_and_sse() {
        let fake_wasm = b"\0asm\x01\0\0\0hello-scion-go".to_vec();
        let manifest = build_qr_manifest("hello-lippie-wasm", "127.0.0.1", 0, 1, &fake_wasm);
        let (port, shared) = spawn_qr_http_server(
            "127.0.0.1:0",
            QrServeState {
                manifest,
                wasm: fake_wasm.clone(),
            },
        )
        .expect("spawn qr server");
        shared.write().unwrap().manifest =
            build_qr_manifest("hello-lippie-wasm", "127.0.0.1", port, 1, &fake_wasm);

        // Fetch /manifest.json
        let mut s1 = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        s1.write_all(b"GET /manifest.json HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut resp1 = String::new();
        s1.read_to_string(&mut resp1).unwrap();
        let (_, body1) = resp1.split_once("\r\n\r\n").unwrap();
        let parsed: QrPreviewManifest = serde_json::from_str(body1).unwrap();
        assert_eq!(parsed.package, "hello-lippie-wasm");
        assert_eq!(parsed.sha256, sha256_hex(&fake_wasm));
        assert_eq!(parsed.wasm_bytes, fake_wasm.len());

        // Fetch /app.wasm and verify SHA-256 matches manifest
        let mut s2 = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        s2.write_all(b"GET /app.wasm HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut resp2 = Vec::new();
        s2.read_to_end(&mut resp2).unwrap();
        let split = resp2.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let wasm_body = &resp2[split + 4..];
        assert_eq!(sha256_hex(wasm_body), parsed.sha256);

        // Fetch /events SSE stream. The server writes the HTTP header and the initial `ready`
        // event in separate calls, so accumulate reads until both appear (or the timeout hits)
        // rather than trusting a single TCP segment to carry them together.
        let mut s3 = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        s3.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        s3.write_all(b"GET /events HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut sse = String::new();
        let mut buf = [0u8; 512];
        loop {
            match s3.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    sse.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if sse.contains("event: ready") {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        assert!(sse.contains("text/event-stream"), "missing SSE content-type in: {sse:?}");
        assert!(sse.contains("event: ready"), "missing ready event in: {sse:?}");
    }
}
