//! `scion::net` over the real `NSURLSession`, awaited on the UI-thread executor. iOS-only: build
//! with `cargo test -p scion-ios --target aarch64-apple-ios-sim --no-run` and run the binary in a
//! booted simulator with `xcrun simctl spawn booted <test-binary>`.
#![cfg(target_os = "ios")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use scion_core::Runtime;
use scion_net::{NetError, Request, fetch, sse};

/// Answers each of `n` connections with `reply(path)` (which says `Connection: close`, so the
/// client never reuses a socket this server is about to drop), keeping it open `hold` afterwards.
fn server(n: usize, hold: Duration, reply: fn(&str) -> Vec<u8>) -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(n).flatten() {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut line, mut path, mut len) = (String::new(), String::new(), 0usize);
                while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                    if path.is_empty() {
                        path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    line.clear();
                }
                let mut body = vec![0; len];
                let _ = reader.read_exact(&mut body);
                let mut out = stream;
                for part in reply(&path).split(|&b| b == b'|') {
                    let _ = out.write_all(part);
                    let _ = out.flush();
                    std::thread::sleep(Duration::from_millis(100));
                }
                std::thread::sleep(hold);
            });
        }
    });
    port
}

fn run_until(rt: &mut Runtime, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() && Instant::now() < deadline {
        rt.flush_mutations();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(done(), "timed out");
}

#[test]
fn nsurlsession_fetch_sse_timeout_cancel_and_https() {
    scion_ios::net::install();
    let api = server(3, Duration::ZERO, |path| match path {
        "/me" => b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nX-Scion: yes\r\nContent-Length: 14\r\n\r\n{\"name\":\"Ada\"}".to_vec(),
        // `|` splits the reply into separately flushed parts.
        "/sse" => b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n\
                    e\r\ndata: tick 1\n\n\r\n|e\r\ndata: tick 2\n\n\r\n|0\r\n\r\n".to_vec(),
        _ => b"HTTP/1.1 201 Created\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_vec(),
    });
    let slow = server(2, Duration::from_secs(5), |_| Vec::new());
    let mut rt = Runtime::new();
    let log = rt.build(|cx| {
        let log = cx.use_state(Vec::<String>::new());
        cx.screen(|cx| {
            cx.spawn(async move {
                let res = fetch(Request::get(format!("http://127.0.0.1:{api}/me"))).await.unwrap();
                log.update(|v| v.push(format!("{} {} {:?}", res.status, res.text(), res.header("X-Scion"))));
                let posted = fetch(Request::post(format!("http://127.0.0.1:{api}/items")).body(b"{}".to_vec())).await.unwrap();
                log.update(|v| v.push(posted.status.to_string()));
                let mut events = sse(Request::get(format!("http://127.0.0.1:{api}/sse")));
                while let Some(event) = events.next().await {
                    log.update(|v| v.push(event.unwrap().data));
                }
                let timed_out = fetch(Request::get(format!("http://127.0.0.1:{slow}/")).timeout(Duration::from_millis(500))).await;
                log.update(|v| v.push(format!("{:?}", timed_out.unwrap_err())));
                let tls = fetch(Request::get("https://example.com/")).await;
                log.update(|v| v.push(match tls {
                    Ok(res) => format!("https {}", res.status),
                    Err(e) => format!("https unavailable: {}", e.text()),
                }));
                log.update(|v| v.push("done".into()));
            });
        });
        log
    });
    run_until(&mut rt, || log.with_untracked(|v| v.last().is_some_and(|l| l == "done")));
    let log = log.get_untracked();
    println!("{log:#?}");
    assert_eq!(&log[..5], [r#"200 {"name":"Ada"} Some("yes")"#, "201", "tick 1", "tick 2", "Timeout"]);
    // Any status proves the TLS round trip; a sandboxed runner may have no internet at all.
    assert!(log[5].starts_with("https "), "{}", log[5]);

    // Unmounting cancels the NSURLSession task; nothing reports back.
    let mut rt = Runtime::new();
    let (section, result) = rt.build(|cx| {
        let result = cx.use_state(None::<Result<u16, NetError>>);
        let mut section = None;
        cx.screen(|cx| {
            section = Some(
                cx.vstack(|cx| {
                    cx.spawn(async move {
                        result.set(Some(fetch(Request::get(format!("http://127.0.0.1:{slow}/"))).await.map(|r| r.status)));
                    });
                })
                .id(),
            );
        });
        (section.unwrap(), result)
    });
    rt.flush_mutations();
    rt.remove_node(section);
    std::thread::sleep(Duration::from_millis(300));
    rt.flush_mutations();
    assert_eq!((rt.live_tasks(), result.get_untracked()), (0, None));
}

#[test]
fn url_session_websocket_echo() {
    scion_ios::net::install();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let (mut line, mut key) = (String::new(), String::new());
        while reader.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("sec-websocket-key:") {
                key = line[line.len() - v.len()..].trim().to_string();
            }
            line.clear();
        }
        let mut out = stream;
        write!(out, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n", accept(&key)).unwrap();
        loop {
            let mut head = [0u8; 2];
            if reader.read_exact(&mut head).is_err() {
                return;
            }
            let len = usize::from(head[1] & 0x7f);
            let mut mask = [0u8; 4];
            reader.read_exact(&mut mask).unwrap();
            let mut payload = vec![0u8; len];
            reader.read_exact(&mut payload).unwrap();
            payload.iter_mut().enumerate().for_each(|(i, b)| *b ^= mask[i % 4]);
            let op = head[0] & 0x0f;
            if op == 0x8 {
                return;
            }
            out.write_all(&[0x80 | op, len as u8]).unwrap();
            out.write_all(&payload).unwrap();
            if payload == b"bye" {
                out.write_all(&[0x88, 2, 0x03, 0xE8]).unwrap();
            }
        }
    });
    let mut rt = Runtime::new();
    let got = rt.build(|cx| {
        let got = cx.use_state(Vec::<String>::new());
        cx.screen(|cx| {
            cx.spawn(async move {
                let mut socket = scion_net::ws::connect(&format!("ws://127.0.0.1:{port}/")).unwrap();
                socket.send_text("hello");
                socket.send_binary(vec![7, 8]);
                socket.send_text("bye");
                while let Some(message) = socket.next().await {
                    got.update(|v| v.push(format!("{:?}", message.unwrap())));
                }
                got.update(|v| v.push("closed".into()));
            });
        });
        got
    });
    run_until(&mut rt, || got.with_untracked(|v| v.last().is_some_and(|l| l == "closed")));
    assert_eq!(got.get_untracked(), vec![r#"Text("hello")"#, "Binary([7, 8])", r#"Text("bye")"#, "closed"]);
}

/// `Sec-WebSocket-Accept` for `key` (SHA-1 + base64, RFC 6455 §4.2.2).
fn accept(key: &str) -> String {
    let mut msg = format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").into_bytes();
    let bit_len = (msg.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    for block in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(block[4 * i..4 * i + 4].try_into().unwrap());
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
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let digest: Vec<u8> = h.iter().flat_map(|x| x.to_be_bytes()).collect();
    const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in digest.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}
