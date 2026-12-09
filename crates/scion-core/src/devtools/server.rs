//! The on-device `DevTools` WebSocket server (loopback only, debug / `devtools` builds).
//!
//! - An accept thread upgrades each connection (rejecting non-loopback browser origins) and gives
//!   it a reader thread that queues commands.
//! - A streamer thread reads new frames from the lock-free ring every 50ms and broadcasts them,
//!   together with anything the UI thread posted to the outbox. The UI thread never formats
//!   frame JSON and never writes to a socket.
//! - [`super::pump`] runs on the UI thread once per frame and answers the commands that need the
//!   arena (tree snapshots, node inspection).

use std::collections::VecDeque;
use std::io::{self, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use super::frame::{jank_detail, jank_frames, last_events, last_signal_writes};
use super::json;
use super::ring::FRAMES;
use super::stats::FrameStats;
use super::ws::{self, Frame};

/// Default port; override with `SCION_DEVTOOLS_PORT`.
pub const DEFAULT_PORT: u16 = 9339;

/// A command from a `DevTools` client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Send a flat snapshot of the arena.
    Snapshot,
    /// Inspect a node (protocol id) and highlight it on device.
    Inspect(u64),
    /// Turn tap-to-inspect on or off.
    InspectMode(bool),
    /// Show or hide the in-app perf HUD.
    Overlay(bool),
    /// Stream every frame's op batch summary.
    StreamOps(bool),
}

pub(super) struct Shared {
    clients: Mutex<Vec<Arc<Mutex<TcpStream>>>>,
    pub(super) commands: Mutex<VecDeque<Command>>,
    pub(super) outbox: Mutex<VecDeque<String>>,
}

pub(super) static SHARED: Shared = Shared {
    clients: Mutex::new(Vec::new()),
    commands: Mutex::new(VecDeque::new()),
    outbox: Mutex::new(VecDeque::new()),
};

static STARTED: AtomicBool = AtomicBool::new(false);
static PORT: AtomicU16 = AtomicU16::new(0);
/// Connected clients, read by the UI thread to skip work when nobody is watching.
pub(super) static CLIENTS: AtomicU64 = AtomicU64::new(0);

/// Posts a message from any thread to every client (dropped when nobody is connected).
pub fn post(message: String) {
    if CLIENTS.load(Ordering::Relaxed) == 0 {
        return;
    }
    let mut outbox = SHARED.outbox.lock().unwrap_or_else(PoisonError::into_inner);
    if outbox.len() < 256 {
        outbox.push_back(message);
    }
}

/// Whether any client is connected.
#[must_use]
pub fn has_clients() -> bool {
    CLIENTS.load(Ordering::Relaxed) > 0
}

/// The bound port, once [`serve`] succeeded.
#[must_use]
pub fn port() -> Option<u16> {
    match PORT.load(Ordering::Relaxed) {
        0 => None,
        p => Some(p),
    }
}

/// Starts the server once on `127.0.0.1:<port>` (`SCION_DEVTOOLS_PORT`, else
/// [`DEFAULT_PORT`]); later calls return the bound port.
///
/// # Errors
/// When the port cannot be bound.
pub fn serve() -> io::Result<u16> {
    let port = std::env::var("SCION_DEVTOOLS_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT);
    serve_on(port)
}

/// Like [`serve`] on an explicit port (`0` picks a free one).
///
/// # Errors
/// When the port cannot be bound.
pub fn serve_on(port: u16) -> io::Result<u16> {
    if STARTED.swap(true, Ordering::SeqCst) {
        return port_or_err();
    }
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
        Ok(l) => l,
        Err(e) => {
            STARTED.store(false, Ordering::SeqCst);
            return Err(e);
        }
    };
    let bound = listener.local_addr()?.port();
    PORT.store(bound, Ordering::Relaxed);
    thread::Builder::new().name("scion-devtools-accept".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = thread::Builder::new().name("scion-devtools-client".into()).spawn(move || client(stream));
        }
    })?;
    thread::Builder::new().name("scion-devtools-stream".into()).spawn(streamer)?;
    Ok(bound)
}

fn port_or_err() -> io::Result<u16> {
    for _ in 0..50 {
        if let Some(p) = port() {
            return Ok(p);
        }
        thread::sleep(Duration::from_millis(2));
    }
    Err(io::Error::other("devtools server failed to start"))
}

fn client(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(head) = ws::read_http_head(&mut stream) else { return };
    let Some(handshake) = ws::parse_handshake(&head) else {
        let _ = stream.write_all(b"HTTP/1.1 426 Upgrade Required\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    if !ws::origin_allowed(handshake.origin.as_deref()) {
        let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    if stream.write_all(ws::handshake_response(&handshake.key).as_bytes()).is_err() {
        return;
    }
    let _ = stream.set_read_timeout(None);
    let _ = stream.set_nodelay(true);
    let Ok(writer) = stream.try_clone() else { return };
    let writer = Arc::new(Mutex::new(writer));
    let hello = super::control::hello_json();
    if lock(&writer).write_all(&ws::text(&hello, None)).is_err() {
        return;
    }
    SHARED.clients.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::clone(&writer));
    CLIENTS.fetch_add(1, Ordering::Relaxed);
    loop {
        match ws::read_frame(&mut stream) {
            Ok(Frame::Text(text)) => handle(&text, &writer),
            Ok(Frame::Ping(payload)) => {
                let _ = lock(&writer).write_all(&ws::encode(0xA, &payload, None));
            }
            Ok(Frame::Close) | Err(_) => break,
            Ok(_) => {}
        }
    }
    let mut clients = SHARED.clients.lock().unwrap_or_else(PoisonError::into_inner);
    clients.retain(|c| !Arc::ptr_eq(c, &writer));
    CLIENTS.store(clients.len() as u64, Ordering::Relaxed);
}

fn lock(writer: &Arc<Mutex<TcpStream>>) -> std::sync::MutexGuard<'_, TcpStream> {
    writer.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Parses a client command; returns it when it needs the UI thread, answers it otherwise.
pub(super) fn parse(text: &str) -> Option<Command> {
    let on = json::get_bool(text, "on").unwrap_or(true);
    match json::get_str(text, "cmd")?.as_str() {
        "snapshot" => Some(Command::Snapshot),
        "inspect" => json::get_u64(text, "node").map(Command::Inspect),
        "inspect_mode" => Some(Command::InspectMode(on)),
        "overlay" => Some(Command::Overlay(on)),
        "stream_ops" => Some(Command::StreamOps(on)),
        _ => None,
    }
}

fn handle(text: &str, writer: &Arc<Mutex<TcpStream>>) {
    let reply = |message: String| {
        let _ = lock(writer).write_all(&ws::text(&message, None));
    };
    match json::get_str(text, "cmd").as_deref() {
        Some("jank") => {
            let detail = json::get_u64(text, "frame").and_then(jank_detail);
            reply(detail.map_or_else(|| "{\"type\":\"jank\",\"missing\":true}".to_string(), |d| json::jank(&d)));
        }
        Some("jank_frames") => {
            let frames: Vec<String> = jank_frames().iter().map(u64::to_string).collect();
            reply(format!("{{\"type\":\"jank_frames\",\"frames\":[{}]}}", frames.join(",")));
        }
        Some("stats") => {
            let window = json::get_u64(text, "frames").unwrap_or(300) as usize;
            reply(format!("{{\"type\":\"stats\",\"stats\":{}}}", json::stats(&FrameStats::from_samples(&FRAMES.recent(window)))));
        }
        _ => {
            if let Some(command) = parse(text) {
                super::control::apply_flag_command(&command);
                SHARED.commands.lock().unwrap_or_else(PoisonError::into_inner).push_back(command);
            }
        }
    }
}

fn streamer() {
    let mut last = FRAMES.latest_frame();
    let mut tick = 0u64;
    loop {
        thread::sleep(Duration::from_millis(50));
        tick += 1;
        if CLIENTS.load(Ordering::Relaxed) == 0 {
            last = FRAMES.latest_frame();
            SHARED.outbox.lock().unwrap_or_else(PoisonError::into_inner).clear();
            continue;
        }
        let mut messages: Vec<String> = Vec::new();
        let frames = FRAMES.since(last);
        if let Some(newest) = frames.last() {
            last = newest.frame;
            let body: Vec<String> = frames.iter().map(json::sample).collect();
            messages.push(format!("{{\"type\":\"frames\",\"frames\":[{}]}}", body.join(",")));
        }
        if tick.is_multiple_of(10) {
            let events: Vec<String> = last_events().iter().map(|(k, n)| format!("[{},{n}]", json::string(k))).collect();
            let signals: Vec<String> = last_signal_writes().iter().map(|(k, n)| format!("[{},{n}]", json::string(k))).collect();
            let stats = FrameStats::from_samples(&FRAMES.recent(120));
            messages.push(format!(
                "{{\"type\":\"activity\",\"events\":[{}],\"signals\":[{}],\"stats\":{},\"wasm\":{}}}",
                events.join(","), signals.join(","), json::stats(&stats), super::control::wasm_json()
            ));
        }
        messages.extend(SHARED.outbox.lock().unwrap_or_else(PoisonError::into_inner).drain(..));
        if messages.is_empty() {
            continue;
        }
        let mut clients = SHARED.clients.lock().unwrap_or_else(PoisonError::into_inner);
        clients.retain(|c| {
            let mut stream = lock(c);
            messages.iter().all(|m| stream.write_all(&ws::text(m, None)).is_ok())
        });
        CLIENTS.store(clients.len() as u64, Ordering::Relaxed);
    }
}
