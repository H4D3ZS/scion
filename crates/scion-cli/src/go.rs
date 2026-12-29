//! `scion go` and `scion dev --qr` — live `.wasm` LAN previewer: compiles `wasm32-unknown-unknown`,
//! computes a SHA-256 manifest, serves `/<token>/manifest.json`, `app.wasm`, and `events` (SSE
//! live-reload stream) beside it over LAN, and prints a camera-scannable ASCII/Unicode QR code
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
#[derive(Clone)]
pub struct QrServeState {
    /// Current verified manifest.
    pub manifest: QrPreviewManifest,
    /// Compiled `.wasm` binary bytes matching `manifest.sha256`.
    pub wasm: Vec<u8>,
    /// First path segment of every URL served. Only the QR code carries it; anything else is 404.
    pub token: String,
}

/// Without the token, which is all that keeps another machine on the network from the app, and with the
/// size of the binary in place of its bytes.
impl std::fmt::Debug for QrServeState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Not the manifest whole: its two addresses begin with the token.
        f.debug_struct("QrServeState")
            .field("package", &self.manifest.package)
            .field("sha256", &self.manifest.sha256)
            .field("revision", &self.manifest.revision)
            .field("wasm_bytes", &self.wasm.len())
            .field("token", &scion_core::REDACTION_PLACEHOLDER)
            .finish()
    }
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
pub fn preview_deep_link(host: &str, port: u16, token: &str) -> String {
    format!("scion://preview?url=http://{host}:{port}/{token}/manifest.json")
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
    token: &str,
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
        wasm_url: format!("http://{host}:{port}/{token}/app.wasm"),
        events_url: format!("http://{host}:{port}/{token}/events"),
    }
}

/// Starts a lightweight non-blocking LAN HTTP server serving `manifest.json`, `app.wasm`,
/// and `events` (SSE live-reload stream) under the token of `initial_state`. Returns the bound port and shared state handle.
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

    let Ok(token) = state.read().map(|guard| guard.token.clone()) else {
        return;
    };
    let served = clean_path
        .strip_prefix('/')
        .and_then(|path| path.strip_prefix(token.as_str()));

    match served.unwrap_or_default() {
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
/// it with `app.wasm` and `events` under an unguessable path, on `--host` alone when given, and prints the `scion://preview?url=...`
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
    let token = random_token()?;
    let bind = bind_address(host_override, port);
    let placeholder_manifest = build_qr_manifest(pkg, &host, port, &token, 1, &wasm);
    let (actual_port, shared) = spawn_qr_http_server(
        &bind,
        QrServeState {
            manifest: placeholder_manifest,
            wasm: wasm.clone(),
            token: token.clone(),
        },
    )
    .map_err(|e| format!("cannot serve the preview on {bind}: {e}"))?;

    // Ensure manifest URLs reflect the actual bound port (important when `--port 0`).
    let manifest = build_qr_manifest(pkg, &host, actual_port, &token, 1, &wasm);
    if let Ok(mut guard) = shared.write() {
        guard.manifest = manifest.clone();
    }

    let deep_link = preview_deep_link(&host, actual_port, &token);
    println!("Scion Go (`scion dev --qr`) — scan with Scion Go camera:\n");
    println!("{}", render_ascii_qr(&deep_link));
    println!("Deep link : {deep_link}");
    println!("Manifest  : http://{host}:{actual_port}/{token}/manifest.json");
    println!(
        "Wasm      : {} ({} bytes, sha256 {})",
        manifest.wasm_url,
        manifest.wasm_bytes,
        &manifest.sha256[..12]
    );
    println!("Live SSE  : {}", manifest.events_url);

    if once {
        return Ok(());
    }

    if host == "127.0.0.1" {
        println!("Android over USB: adb reverse tcp:{actual_port} tcp:{actual_port}");
    }
    println!("\nServing until Ctrl+C. Run it again to serve an edit.");
    loop {
        thread::sleep(Duration::from_secs(1));
    }
}

/// Where the preview server listens: the chosen host, or every interface without one, which USB
/// forwarding to this machine's localhost needs too.
fn bind_address(host_override: Option<&str>, port: u16) -> String {
    format!("{}:{port}", host_override.unwrap_or("0.0.0.0"))
}

/// Generates a 32-character hex pairing token from the OS CSPRNG.
fn random_token() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).map_err(|e| format!("no random pairing token: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Runs `scion go [package] [--dir <project>] [--host <ip>] [--port <n>] [--once]`, which is
/// `scion dev --qr` for the package named first.
pub fn run(args: &[String]) -> Result<()> {
    let project_root = match flag_value(args, "--dir") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::current_dir()?,
    };
    let named = args.first().filter(|a| !a.starts_with('-')).cloned();
    let package =
        crate::ship::resolve_package(&project_root, named.or_else(|| flag_value(args, "--package")));
    let port = match flag_value(args, "--port") {
        Some(port) => port.parse().map_err(|_| format!("--port {port} is not a port"))?,
        None => 8787,
    };
    run_dev_qr(
        &project_root,
        &package,
        flag_value(args, "--host").as_deref(),
        port,
        args.iter().any(|a| a == "--once"),
    )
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
    fn the_preview_listens_on_the_chosen_host_only() {
        assert_eq!(bind_address(Some("127.0.0.1"), 8787), "127.0.0.1:8787");
        assert_eq!(bind_address(None, 8787), "0.0.0.0:8787");
    }

    #[test]
    fn random_token_is_32_lowercase_hex_chars() {
        let t = random_token().unwrap();
        assert_eq!(t.len(), 32);
        assert!(t.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn qr_lan_server_serves_verified_manifest_wasm_and_sse() {
        let fake_wasm = b"\0asm\x01\0\0\0hello-scion-go".to_vec();
        let manifest =
            build_qr_manifest("hello-lippie-wasm", "127.0.0.1", 0, "abc123", 1, &fake_wasm);
        let (port, shared) = spawn_qr_http_server(
            "127.0.0.1:0",
            QrServeState {
                manifest,
                wasm: fake_wasm.clone(),
                token: "abc123".to_string(),
            },
        )
        .expect("spawn qr server");
        shared.write().unwrap().manifest = build_qr_manifest(
            "hello-lippie-wasm",
            "127.0.0.1",
            port,
            "abc123",
            1,
            &fake_wasm,
        );

        // Without the token of the QR code there is nothing to see.
        for path in [
            "/manifest.json",
            "/app.wasm",
            "/events",
            "/abc124/app.wasm",
            "/abc123",
            "/",
        ] {
            let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
            stream
                .write_all(format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes())
                .unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            assert!(response.starts_with("HTTP/1.1 404 "), "{path}: {response}");
        }

        // Fetch /manifest.json
        let mut s1 = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        s1.write_all(b"GET /abc123/manifest.json HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut resp1 = String::new();
        s1.read_to_string(&mut resp1).unwrap();
        let (_, body1) = resp1.split_once("\r\n\r\n").unwrap();
        let parsed: QrPreviewManifest = serde_json::from_str(body1).unwrap();
        assert_eq!(parsed.package, "hello-lippie-wasm");
        assert_eq!(parsed.sha256, sha256_hex(&fake_wasm));
        assert_eq!(parsed.wasm_bytes, fake_wasm.len());
        assert_eq!(
            parsed.wasm_url,
            format!("http://127.0.0.1:{port}/abc123/app.wasm")
        );
        assert_eq!(
            parsed.events_url,
            format!("http://127.0.0.1:{port}/abc123/events")
        );

        // Fetch /app.wasm and verify SHA-256 matches manifest
        let mut s2 = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        s2.write_all(b"GET /abc123/app.wasm HTTP/1.1\r\nHost: localhost\r\n\r\n")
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
        s3.write_all(b"GET /abc123/events HTTP/1.1\r\nHost: localhost\r\n\r\n")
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
