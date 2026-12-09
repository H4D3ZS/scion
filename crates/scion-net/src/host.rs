//! The built-in std transport: HTTP/1.1 over `TcpStream` for `http://` URLs, one thread per
//! request. It serves desktop previews and the mock-server tests; device builds register the OS
//! transport (system TLS, HTTP/2 and HTTP/3) instead. On `wasm32` (OTA guests) there are no
//! sockets: the host app's transport serves the guest.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{ChunkSink, Done, NetError, Request, Response, Transport};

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
