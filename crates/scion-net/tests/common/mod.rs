//! Mock HTTP / WebSocket servers and a flush loop shared by the integration tests.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use scion_core::Runtime;

/// Serves `requests` connections, answering each with `respond(method, path, body)`.
pub fn mock(requests: usize, respond: fn(&str, &str, &str) -> String) -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(requests).flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut parts = line.split_whitespace();
            let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
            let mut len = 0;
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            let mut out = stream;
            let reply = respond(&method, &path, &String::from_utf8_lossy(&body));
            let _ = out.write_all(reply.as_bytes());
        }
    });
    port
}

pub fn json(status: u16, body: &str) -> String {
    format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len())
}

/// Flushes until `done()` or a 5s deadline: what the platform main loop does on each wake.
pub fn run_until(rt: &mut Runtime, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() && Instant::now() < deadline {
        rt.flush_mutations();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(done(), "timed out");
}

/// A WebSocket server that echoes every message of one connection, then closes it (1000) after
/// echoing a text message `"bye"`.
pub fn ws_echo() -> u16 {
    ws_echo_with(|_| {})
}

/// [`ws_echo`] that first passes the handshake request to `on_handshake`.
pub fn ws_echo_with(on_handshake: impl FnOnce(String) + Send + 'static) -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else { return };
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let (mut line, mut head) = (String::new(), String::new());
        while reader.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
            head.push_str(&line);
            line.clear();
        }
        on_handshake(head);
        let mut out = stream;
        out.write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n").unwrap();
        loop {
            let Some((opcode, payload)) = read_client_frame(&mut reader) else { return };
            if opcode == 0x8 {
                return;
            }
            server_frame(&mut out, opcode, &payload);
            if opcode == 0x1 && payload == b"bye" {
                server_frame(&mut out, 0x8, &1000u16.to_be_bytes());
                return;
            }
        }
    });
    port
}

fn read_client_frame(reader: &mut impl Read) -> Option<(u8, Vec<u8>)> {
    let mut head = [0u8; 2];
    reader.read_exact(&mut head).ok()?;
    let len = match head[1] & 0x7f {
        126 => {
            let mut b = [0u8; 2];
            reader.read_exact(&mut b).ok()?;
            usize::from(u16::from_be_bytes(b))
        }
        127 => {
            let mut b = [0u8; 8];
            reader.read_exact(&mut b).ok()?;
            usize::try_from(u64::from_be_bytes(b)).ok()?
        }
        n => usize::from(n),
    };
    let mut mask = [0u8; 4];
    reader.read_exact(&mut mask).ok()?;
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload).ok()?;
    payload.iter_mut().enumerate().for_each(|(i, b)| *b ^= mask[i % 4]);
    Some((head[0] & 0x0f, payload))
}

fn server_frame(out: &mut TcpStream, opcode: u8, payload: &[u8]) {
    let mut frame = vec![0x80 | opcode, u8::try_from(payload.len()).unwrap()];
    frame.extend_from_slice(payload);
    out.write_all(&frame).unwrap();
}

/// A server that accepts one connection and never answers.
pub fn silent() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _held = listener.accept();
        std::thread::sleep(Duration::from_secs(2));
    });
    port
}

/// A request as [`serve`] hands it over.
pub struct Incoming {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Incoming {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// How many requests a [`serve`]d server got, and how many of its connections the client closed.
#[derive(Default)]
pub struct Seen {
    pub requests: AtomicUsize,
    pub closed: AtomicUsize,
}

impl Seen {
    pub fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }

    /// Waits up to a second for the client to close `n` connections.
    pub fn sees_closed(&self, n: usize) -> bool {
        let deadline = Instant::now() + Duration::from_secs(1);
        while self.closed.load(Ordering::SeqCst) < n && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.closed.load(Ordering::SeqCst) == n
    }
}

/// A server that answers each request with `respond`, or never for `None`, until the test ends. It holds every
/// connection until the client lets go.
pub fn serve(respond: impl FnMut(Incoming) -> Option<String> + Send + 'static) -> (u16, Arc<Seen>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (seen, respond) = (Arc::new(Seen::default()), Arc::new(Mutex::new(respond)));
    let counts = Arc::clone(&seen);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (counts, respond) = (Arc::clone(&counts), Arc::clone(&respond));
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let Some(request) = read_request(&mut reader) else { return };
                counts.requests.fetch_add(1, Ordering::SeqCst);
                let reply = (*respond.lock().unwrap())(request);
                if let Some(reply) = reply {
                    let _ = stream.write_all(reply.as_bytes());
                }
                // Nothing more is sent, so this ends when the client closes.
                let _ = reader.read(&mut [0; 1]);
                counts.closed.fetch_add(1, Ordering::SeqCst);
            });
        }
    });
    (port, seen)
}

fn read_request(reader: &mut impl BufRead) -> Option<Incoming> {
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next()?.to_owned(), parts.next()?.to_owned());
    let mut headers = Vec::new();
    loop {
        line.clear();
        reader.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim().split_once(':') else { break };
        headers.push((name.to_owned(), value.trim().to_owned()));
    }
    let mut request = Incoming { method, path, headers, body: String::new() };
    let len = request.header("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut body = vec![0; len];
    reader.read_exact(&mut body).ok()?;
    request.body = String::from_utf8(body).ok()?;
    Some(request)
}
