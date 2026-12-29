//! `scion devtools`: connects to a debug app's on-device `DevTools` server and serves the
//! browser dashboard (or a terminal view / JSON summary).
//!
//! - **iOS Simulator:** the simulator shares the Mac's network stack, so the app's loopback
//!   server is reachable at `127.0.0.1:<port>` directly.
//! - **Android device / emulator:** the server listens on the device's loopback, so the host
//!   reaches it through `adb forward tcp:<port> tcp:<port>` (host -> device; `adb reverse` is the
//!   opposite direction and is not what a device-hosted server needs).
//!
//! The dashboard is one self-contained HTML page served from `127.0.0.1:<http-port>`; it opens
//! its own WebSocket to the app, which only accepts loopback origins.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use scion_core::devtools::{FrameSample, FrameStats, json, ws};

/// Default on-device `DevTools` port (matches `scion_core::devtools::DEFAULT_PORT`).
pub const DEVICE_PORT: u16 = 9339;
/// Default dashboard port on the host.
pub const HTTP_PORT: u16 = 9340;
/// The single-page dashboard.
pub const DASHBOARD_HTML: &str = include_str!("devtools_dashboard.html");

/// A connected `DevTools` client: a reader thread turns frames into messages.
pub struct Client {
    stream: TcpStream,
    messages: Receiver<String>,
    /// The app's `hello` message.
    pub hello: String,
}

impl Client {
    /// Connects to `127.0.0.1:port` and waits for the app's `hello`.
    ///
    /// # Errors
    /// When nothing listens on `port` or the handshake fails.
    pub fn connect(port: u16) -> io::Result<Self> {
        Self::connect_to("127.0.0.1", port, "/")
    }

    /// Connects to `host:port` (a LAN device needs `path` = `/?token=<pairing token>`) and waits
    /// for the app's `hello`.
    ///
    /// # Errors
    /// When nothing listens there or the handshake fails.
    pub fn connect_to(host: &str, port: u16, path: &str) -> io::Result<Self> {
        use std::net::ToSocketAddrs;
        let addr = (host, port).to_socket_addrs()?.next().ok_or_else(|| io::Error::other(format!("cannot resolve {host}")))?;
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
        // A suspended app (iOS backgrounds the whole process) accepts but never answers.
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        ws::client_handshake(&mut stream, &format!("{host}:{port}"), path)?;
        stream.set_read_timeout(None)?;
        let mut reader = stream.try_clone()?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(frame) = ws::read_frame(&mut reader) {
                match frame {
                    ws::Frame::Text(text) => {
                        if tx.send(text).is_err() {
                            break;
                        }
                    }
                    ws::Frame::Close => break,
                    _ => {}
                }
            }
        });
        let mut client = Self { stream, messages: rx, hello: String::new() };
        client.hello = client.next_of("hello", Duration::from_secs(3)).ok_or_else(|| io::Error::other("no hello from the app"))?;
        Ok(client)
    }

    /// Sends a command (`{"cmd":"snapshot"}`).
    ///
    /// # Errors
    /// When the connection dropped.
    pub fn send(&mut self, command: &str) -> io::Result<()> {
        let mask = std::array::from_fn(|i| (Instant::now().elapsed().subsec_nanos() as u8).wrapping_add(i as u8 * 61));
        self.stream.write_all(&ws::text(command, Some(mask)))
    }

    /// Sends a binary frame (a `scion dev` hot-reload message).
    ///
    /// # Errors
    /// When the connection dropped.
    pub fn send_binary(&mut self, payload: &[u8]) -> io::Result<()> {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |d| d.subsec_nanos());
        let mask = std::array::from_fn(|i| (seed >> (i * 8)) as u8 ^ 0x5A);
        self.stream.write_all(&ws::encode(0x2, payload, Some(mask)))
    }

    /// The next message within `timeout`.
    pub fn next(&self, timeout: Duration) -> Option<String> {
        self.messages.recv_timeout(timeout).ok()
    }

    /// The next message of `kind` within `timeout`, skipping others.
    pub fn next_of(&self, kind: &str, timeout: Duration) -> Option<String> {
        let deadline = Instant::now() + timeout;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            let message = self.next(left)?;
            if json::get_str(&message, "type").as_deref() == Some(kind) {
                return Some(message);
            }
        }
        None
    }
}

/// Parses the `frames` array of a `frames` message.
#[must_use]
pub fn parse_frames(message: &str) -> Vec<FrameSample> {
    let Some(start) = message.find("\"frames\":[") else { return Vec::new() };
    message[start + 10..]
        .split("},{")
        .map(|chunk| {
            let get = |k: &str| json::get_u64(chunk, k).unwrap_or(0);
            let u = |k: &str| u32::try_from(get(k)).unwrap_or(u32::MAX);
            FrameSample {
                frame: get("frame"),
                timestamp_us: get("t"),
                budget_us: u("budget_us"),
                actual_dt_us: u("dt_us"),
                rust_state_us: u("rust_us"),
                taffy_layout_us: u("taffy_us"),
                wire_encode_us: u("encode_us"),
                native_mount_us: u("mount_us"),
                mutation_ops: u("ops"),
                native_views: u("views"),
                route: u("route"),
                rss_bytes: get("rss"),
                hw_total_us: u("hw_total_us"),
                hw_layout_us: u("hw_layout_us"),
                hw_draw_us: u("hw_draw_us"),
                hw_sync_us: u("hw_sync_us"),
                active_hz: u16::try_from(get("active_hz")).unwrap_or(0),
                max_hz: u16::try_from(get("max_hz")).unwrap_or(0),
                motion_step_us: u("motion_us"),
                input_latency_us: u("input_us"),
                cpu_permille: u16::try_from(get("cpu_permille")).unwrap_or(u16::MAX),
            }
        })
        .filter(|s| s.frame > 0)
        .collect()
}

/// Streams frames from `client` for `duration` (deduplicated by frame index).
pub fn collect_frames(client: &Client, duration: Duration) -> Vec<FrameSample> {
    let deadline = Instant::now() + duration;
    let mut frames: Vec<FrameSample> = Vec::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let Some(message) = client.next(left) else { break };
        if json::get_str(&message, "type").as_deref() == Some("frames") {
            let last = frames.last().map_or(0, |f| f.frame);
            frames.extend(parse_frames(&message).into_iter().filter(|f| f.frame > last));
        }
    }
    frames
}

/// Runs `adb forward tcp:port tcp:port` when an Android device is attached; returns whether it did.
pub fn forward_android(port: u16) -> bool {
    let Some(adb) = crate::paths::find_adb() else { return false };
    let Ok(out) = Command::new(&adb).arg("devices").output() else { return false };
    let attached = String::from_utf8_lossy(&out.stdout).lines().skip(1).any(|l| l.trim_end().ends_with("\tdevice"));
    attached
        && Command::new(&adb)
            .args(["forward", &format!("tcp:{port}"), &format!("tcp:{port}")])
            .status()
            .is_ok_and(|s| s.success())
}

/// The dashboard HTML wired to the app's WebSocket port.
#[must_use]
pub fn dashboard_html(device_port: u16) -> String {
    DASHBOARD_HTML.replace("__SCION_DEVTOOLS_PORT__", &device_port.to_string())
}

/// Answers one HTTP request on the dashboard server.
fn serve_one(mut stream: TcpStream, page: &str) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let path = request_line.split_whitespace().nth(1).unwrap_or("/");
    let (status, ctype, body) = if path == "/" || path.starts_with("/?") || path == "/index.html" {
        ("200 OK", "text/html; charset=utf-8", page)
    } else {
        ("404 Not Found", "text/plain", "not found")
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

/// Serves the dashboard on `127.0.0.1:http_port` until the process exits.
///
/// # Errors
/// When the port cannot be bound.
pub fn serve_dashboard(http_port: u16, device_port: u16) -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, http_port))?;
    let page = dashboard_html(device_port);
    for stream in listener.incoming().flatten() {
        serve_one(stream, &page);
    }
    Ok(())
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// One status line for the terminal view.
#[must_use]
pub fn status_line(stats: &FrameStats, route: &str) -> String {
    format!(
        "{:>5.1} FPS  drop {:<3}  p50 {:>5.2}ms  p95 {:>5.2}ms  p99 {:>5.2}ms  Rust+Taffy {:>5.0}µs  Mount {:>5.2}ms  {:>4.0}MB  {}",
        stats.fps, stats.dropped, stats.p50_ms, stats.p95_ms, stats.p99_ms, stats.rust_taffy_us,
        stats.native_mount_ms, stats.rss_bytes as f64 / 1_048_576.0, route
    )
}

fn connect_or_explain(port: u16) -> Result<Client, String> {
    Client::connect(port).map_err(|e| {
        format!(
            "no Scion DevTools server on 127.0.0.1:{port} ({e}).\n  - Run a debug build in the iOS Simulator (`scion dev`), or\n  - attach an Android device running a debug build (adb forward is set up automatically), and\n  - make sure the app was not launched with SCION_DEVTOOLS=0."
        )
    })
}

/// `scion devtools [--port N] [--http-port N] [--tui | --json [--seconds N] | --snapshot |
/// --inspect <node> | --inspect-mode on|off | --overlay on|off] [--no-open]`.
pub fn run(args: &[String]) -> i32 {
    let port = flag(args, "--port").and_then(|p| p.parse().ok()).unwrap_or(DEVICE_PORT);
    let http_port = flag(args, "--http-port").and_then(|p| p.parse().ok()).unwrap_or(HTTP_PORT);
    if forward_android(port) {
        eprintln!("scion devtools: adb forward tcp:{port} -> device tcp:{port}");
    }
    // One-shot commands: print the app's reply as JSON.
    let one_shot: Option<(String, &str)> = if args.iter().any(|a| a == "--snapshot") {
        Some(("{\"cmd\":\"snapshot\"}".to_string(), "tree"))
    } else if let Some(id) = flag(args, "--inspect") {
        Some((format!("{{\"cmd\":\"inspect\",\"node\":{id}}}"), "node"))
    } else if let Some(on) = flag(args, "--inspect-mode") {
        Some((format!("{{\"cmd\":\"inspect_mode\",\"on\":{}}}", on == "on"), ""))
    } else {
        flag(args, "--overlay").map(|on| (format!("{{\"cmd\":\"overlay\",\"on\":{}}}", on == "on"), ""))
    };
    if let Some((command, reply)) = one_shot {
        return match connect_or_explain(port) {
            Ok(mut client) => {
                if client.send(&command).is_err() {
                    eprintln!("scion devtools: connection dropped");
                    return 1;
                }
                if reply.is_empty() {
                    // Flags apply on arrival; give the socket a moment before closing.
                    std::thread::sleep(Duration::from_millis(150));
                    println!("{{\"ok\":true}}");
                    return 0;
                }
                match client.next_of(reply, Duration::from_secs(3)) {
                    Some(message) => {
                        println!("{message}");
                        0
                    }
                    None => {
                        eprintln!("scion devtools: no `{reply}` reply (is the app in the foreground?)");
                        1
                    }
                }
            }
            Err(e) => {
                eprintln!("scion devtools: {e}");
                1
            }
        };
    }
    if args.iter().any(|a| a == "--json") {
        let seconds: f64 = flag(args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(3.0);
        return match connect_or_explain(port) {
            Ok(client) => {
                let frames = collect_frames(&client, Duration::from_secs_f64(seconds));
                let stats = FrameStats::from_samples(&frames);
                println!("{{\"hello\":{},\"frames\":{},\"stats\":{}}}", client.hello, frames.len(), json::stats(&stats));
                i32::from(frames.is_empty())
            }
            Err(e) => {
                eprintln!("scion devtools: {e}");
                1
            }
        };
    }
    if args.iter().any(|a| a == "--tui") {
        return match connect_or_explain(port) {
            Ok(client) => tui(client),
            Err(e) => {
                eprintln!("scion devtools: {e}");
                1
            }
        };
    }
    match Client::connect(port) {
        Ok(client) => eprintln!("scion devtools: connected: {}", client.hello),
        Err(_) => eprintln!("scion devtools: waiting for an app on 127.0.0.1:{port} (the dashboard reconnects on its own)"),
    }
    let url = format!("http://127.0.0.1:{http_port}/");
    eprintln!("scion devtools: dashboard at {url}");
    if !args.iter().any(|a| a == "--no-open") {
        let _ = Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }).arg(&url).status();
    }
    match serve_dashboard(http_port, port) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("scion devtools: cannot serve the dashboard on {http_port}: {e}");
            1
        }
    }
}

fn tui(mut client: Client) -> i32 {
    eprintln!("scion devtools: {}", client.hello);
    let _ = client.send("{\"cmd\":\"jank_frames\"}");
    let mut window: Vec<FrameSample> = Vec::new();
    let mut seen_jank = std::collections::HashSet::new();
    let mut last_print = Instant::now();
    let mut route = String::new();
    loop {
        let Some(message) = client.next(Duration::from_millis(500)) else {
            if client.messages.try_recv().is_err() && client.send("{\"cmd\":\"stats\"}").is_err() {
                eprintln!("\nscion devtools: app disconnected");
                return 0;
            }
            continue;
        };
        match json::get_str(&message, "type").as_deref() {
            Some("frames") => {
                for f in parse_frames(&message) {
                    if f.dropped() && seen_jank.insert(f.frame) {
                        let _ = client.send(&format!("{{\"cmd\":\"jank\",\"frame\":{}}}", f.frame));
                    }
                    window.push(f);
                }
                let excess = window.len().saturating_sub(120);
                window.drain(..excess);
            }
            Some("jank") => {
                route = json::get_str(&message, "route").unwrap_or_default();
                let ops = json::get_u64(&message, "ops_total").unwrap_or(0);
                let dt = json::get_u64(&message, "dt_us").unwrap_or(0) as f64 / 1000.0;
                let histogram = message.split("\"histogram\":[").nth(1).and_then(|h| h.split("]]").next()).unwrap_or("");
                println!("\n  jank: {dt:.1}ms on `{route}`, {ops} ops [{histogram}]]");
            }
            _ => {}
        }
        if last_print.elapsed() >= Duration::from_millis(500) {
            last_print = Instant::now();
            print!("\r{}", status_line(&FrameStats::from_samples(&window), &route));
            let _ = io::stdout().flush();
        }
    }
}

/// Reads an HTTP response body (tests).
#[doc(hidden)]
pub fn http_get(port: u16, path: &str) -> io::Result<String> {
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")?;
    let mut out = String::new();
    s.read_to_string(&mut out)?;
    Ok(out)
}
