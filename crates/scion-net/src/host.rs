//! The built-in std transport: HTTP/1.1 over `TcpStream` for `http://` URLs and RFC 6455
//! WebSockets for `ws://` URLs, one thread per request or socket. It serves desktop previews and the mock-server tests; device builds register the OS
//! transport (system TLS, HTTP/2 and HTTP/3) instead. On `wasm32` (OTA guests) there are no
//! sockets: the host app's transport serves the guest.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{ChunkSink, Done, NetError, Request, Transport};
#[cfg(not(target_arch = "wasm32"))]
use crate::{Response, ws};

/// The std transport.
#[derive(Clone, Copy, Debug, Default)]
pub struct HostTransport;

impl Transport for HostTransport {
    fn start(&self, request: Request, on_chunk: Option<ChunkSink>, done: Done) -> Box<dyn FnOnce() + Send> {
        let cancelled = Arc::new(AtomicBool::new(false));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let flag = Arc::clone(&cancelled);
            std::thread::spawn(move || {
                let result = run(&request, on_chunk, &flag);
                if !flag.load(Ordering::Relaxed) {
                    done(result);
                }
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (request, on_chunk);
            done(Err(NetError::Unsupported("no host transport inside a wasm guest".into())));
        }
        Box::new(move || cancelled.store(true, Ordering::Relaxed))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn websocket(&self, url: &str, events: ws::EventSink) -> Result<Box<dyn ws::Socket>, NetError> {
        let http = url
            .strip_prefix("ws://")
            .map(|rest| format!("http://{rest}"))
            .ok_or_else(|| NetError::Unsupported(format!("{url}: the host transport speaks plain ws:// only")))?;
        let (authority, path) = split_url(&http)?;
        Ok(Box::new(websocket::HostSocket::connect(authority, path, events)))
    }
}

/// Splits `http://host:port/path` into (`host:port`, `/path`).
pub fn split_url(url: &str) -> Result<(String, String), NetError> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| NetError::Unsupported(format!("{url}: the host transport speaks plain http:// only")))?;
    let (authority, path) = rest.split_once('/').map_or((rest, "/".to_string()), |(a, p)| (a, format!("/{p}")));
    let authority = if authority.contains(':') { authority.to_string() } else { format!("{authority}:80") };
    Ok((authority, path))
}

#[cfg(not(target_arch = "wasm32"))]
fn run(request: &Request, mut on_chunk: Option<ChunkSink>, cancelled: &AtomicBool) -> Result<Response, NetError> {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpStream, ToSocketAddrs};

    let (authority, path) = split_url(&request.url)?;
    let addr = authority
        .to_socket_addrs()
        .map_err(|e| NetError::Transport(e.to_string()))?
        .next()
        .ok_or_else(|| NetError::Transport(format!("{authority}: no address")))?;
    let mut stream = TcpStream::connect_timeout(&addr, request.timeout).map_err(map_io)?;
    stream.set_read_timeout(Some(request.timeout)).map_err(map_io)?;
    let host = authority.trim_end_matches(":80");
    let mut head = format!("{} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {}\r\n", request.method.as_str(), request.body.len());
    for (name, value) in &request.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&request.body)).map_err(map_io)?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(map_io)?;
    let status = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).ok_or_else(|| NetError::Transport(format!("bad status line {line:?}")))?;
    let mut headers = Vec::new();
    loop {
        line.clear();
        reader.read_line(&mut line).map_err(map_io)?;
        let l = line.trim_end();
        if l.is_empty() {
            break;
        }
        if let Some((n, v)) = l.split_once(':') {
            headers.push((n.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    let header = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let chunked = header("transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked"));
    let mut body = Vec::new();
    let mut deliver = |bytes: &[u8], body: &mut Vec<u8>| match on_chunk.as_mut() {
        Some(sink) => sink(bytes),
        None => body.extend_from_slice(bytes),
    };
    if chunked {
        loop {
            line.clear();
            reader.read_line(&mut line).map_err(map_io)?;
            let size = usize::from_str_radix(line.trim().split(';').next().unwrap_or("0"), 16).map_err(|e| NetError::Transport(e.to_string()))?;
            if size == 0 {
                break;
            }
            let mut chunk = vec![0u8; size + 2];
            reader.read_exact(&mut chunk).map_err(map_io)?;
            deliver(&chunk[..size], &mut body);
            if cancelled.load(Ordering::Relaxed) {
                return Err(NetError::Cancelled);
            }
        }
    } else if let Some(len) = header("content-length").and_then(|v| v.parse::<usize>().ok()) {
        let mut buf = vec![0u8; len];
        reader.read_exact(&mut buf).map_err(map_io)?;
        deliver(&buf, &mut body);
    } else {
        let mut buf = [0u8; 4096];
        loop {
            let n = reader.read(&mut buf).map_err(map_io)?;
            if n == 0 || cancelled.load(Ordering::Relaxed) {
                break;
            }
            deliver(&buf[..n], &mut body);
        }
    }
    Ok(Response { status, headers, body })
}

#[cfg(not(target_arch = "wasm32"))]
fn map_io(e: std::io::Error) -> NetError {
    match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => NetError::Timeout,
        _ => NetError::Transport(e.to_string()),
    }
}

/// A minimal RFC 6455 client (no extensions) for previews and tests.
#[cfg(not(target_arch = "wasm32"))]
mod websocket {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{Shutdown, TcpStream};
    use std::sync::{Arc, Mutex, PoisonError};

    use crate::ws::{EventSink, Message, Socket, SocketEvent};

    enum Conn {
        Connecting(Vec<Message>),
        Open(TcpStream),
        Closed,
    }

    pub(super) struct HostSocket {
        conn: Arc<Mutex<Conn>>,
    }

    impl HostSocket {
        pub(super) fn connect(authority: String, path: String, mut events: EventSink) -> Self {
            let conn = Arc::new(Mutex::new(Conn::Connecting(Vec::new())));
            let shared = Arc::clone(&conn);
            std::thread::spawn(move || {
                let reason = match handshake(&authority, &path, &shared) {
                    Ok(reader) => read_loop(reader, &shared, &mut events),
                    Err(e) => Some(e),
                };
                let was_open = !matches!(std::mem::replace(&mut *shared.lock().unwrap_or_else(PoisonError::into_inner), Conn::Closed), Conn::Closed);
                if was_open || reason.is_some() {
                    events(SocketEvent::Closed(reason));
                }
            });
            Self { conn }
        }
    }

    fn handshake(authority: &str, path: &str, conn: &Mutex<Conn>) -> Result<BufReader<TcpStream>, String> {
        let mut stream = TcpStream::connect(authority).map_err(|e| e.to_string())?;
        let host = authority.trim_end_matches(":80");
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: c2Npb24tbmV0LWhvc3Qtd3M=\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
        .map_err(|e| e.to_string())?;
        let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|e| e.to_string())?;
        if line.split_whitespace().nth(1) != Some("101") {
            return Err(format!("handshake refused: {}", line.trim()));
        }
        loop {
            line.clear();
            if reader.read_line(&mut line).map_err(|e| e.to_string())? == 0 || line.trim().is_empty() {
                break;
            }
        }
        let mut c = conn.lock().unwrap_or_else(PoisonError::into_inner);
        let Conn::Connecting(queued) = std::mem::replace(&mut *c, Conn::Open(stream.try_clone().map_err(|e| e.to_string())?)) else {
            // Closed before the handshake finished.
            let _ = stream.shutdown(Shutdown::Both);
            *c = Conn::Closed;
            return Err("closed".into());
        };
        for m in queued {
            send_frame(&mut stream, &m)?;
        }
        Ok(reader)
    }

    /// Reads frames until close; returns the failure reason (`None` for a clean 1000/1001 close).
    fn read_loop(mut reader: BufReader<TcpStream>, conn: &Mutex<Conn>, events: &mut EventSink) -> Option<String> {
        let mut partial: Option<(u8, Vec<u8>)> = None;
        loop {
            let mut head = [0u8; 2];
            if reader.read_exact(&mut head).is_err() {
                return matches!(*conn.lock().unwrap_or_else(PoisonError::into_inner), Conn::Open(_)).then(|| "connection lost".to_string());
            }
            let (fin, opcode) = (head[0] & 0x80 != 0, head[0] & 0x0f);
            let len = match head[1] & 0x7f {
                126 => {
                    let mut b = [0u8; 2];
                    if reader.read_exact(&mut b).is_err() {
                        return Some("truncated frame".into());
                    }
                    u64::from(u16::from_be_bytes(b))
                }
                127 => {
                    let mut b = [0u8; 8];
                    if reader.read_exact(&mut b).is_err() {
                        return Some("truncated frame".into());
                    }
                    u64::from_be_bytes(b)
                }
                n => u64::from(n),
            };
            if len > 64 << 20 {
                return Some("frame too large".into());
            }
            let mut payload = vec![0u8; len as usize];
            if reader.read_exact(&mut payload).is_err() {
                return Some("truncated frame".into());
            }
            match opcode {
                0x8 => {
                    let code = payload.get(..2).map(|c| u16::from_be_bytes([c[0], c[1]]));
                    return match code {
                        None | Some(1000 | 1001) => None,
                        Some(code) => Some(format!("closed with code {code}")),
                    };
                }
                0x9 => {
                    if let Conn::Open(s) = &mut *conn.lock().unwrap_or_else(PoisonError::into_inner) {
                        let _ = write_frame(s, 0xA, &payload);
                    }
                }
                0xA => {}
                0x0..=0x2 => {
                    let (kind, mut data) = match (opcode, partial.take()) {
                        (0, Some((kind, mut data))) => {
                            data.extend_from_slice(&payload);
                            (kind, data)
                        }
                        (0, None) => return Some("unexpected continuation".into()),
                        (op, _) => (op, payload),
                    };
                    if !fin {
                        partial = Some((kind, std::mem::take(&mut data)));
                        continue;
                    }
                    let message = if kind == 1 {
                        match String::from_utf8(data) {
                            Ok(text) => Message::Text(text),
                            Err(_) => return Some("invalid UTF-8 text frame".into()),
                        }
                    } else {
                        Message::Binary(data)
                    };
                    events(SocketEvent::Message(message));
                }
                _ => return Some(format!("unknown opcode {opcode}")),
            }
        }
    }

    fn send_frame(stream: &mut TcpStream, message: &Message) -> Result<(), String> {
        match message {
            Message::Text(t) => write_frame(stream, 0x1, t.as_bytes()),
            Message::Binary(b) => write_frame(stream, 0x2, b),
        }
    }

    /// Writes one final, masked client frame.
    fn write_frame(stream: &mut TcpStream, opcode: u8, payload: &[u8]) -> Result<(), String> {
        let mut frame = vec![0x80 | opcode];
        match payload.len() {
            n if n < 126 => frame.push(0x80 | n as u8),
            n if n <= usize::from(u16::MAX) => {
                frame.push(0x80 | 126);
                frame.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                frame.push(0x80 | 127);
                frame.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let mask = nanos.wrapping_mul(0x9E37_79B9).to_le_bytes();
        frame.extend_from_slice(&mask);
        frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        stream.write_all(&frame).map_err(|e| e.to_string())
    }

    impl Socket for HostSocket {
        fn send(&self, message: Message) {
            match &mut *self.conn.lock().unwrap_or_else(PoisonError::into_inner) {
                Conn::Connecting(queue) => queue.push(message),
                Conn::Open(stream) => {
                    let _ = send_frame(stream, &message);
                }
                Conn::Closed => {}
            }
        }

        fn close(&self) {
            let mut conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
            if let Conn::Open(stream) = &mut *conn {
                let _ = write_frame(stream, 0x8, &1000u16.to_be_bytes());
                let _ = stream.shutdown(Shutdown::Both);
            }
            *conn = Conn::Closed;
        }
    }
}
