//! End to end over a real loopback socket: handshake, live frames, snapshot and inspect
//! commands answered on the "UI thread", and slow-frame drilldown.
#![cfg(any(debug_assertions, feature = "devtools"))]

use std::io::Write;
use std::net::TcpStream;
use std::time::{Duration, Instant};

use scion_core::devtools::{self, inspect, json, ws};
use scion_core::{MutationOp, Runtime};

fn read_until(stream: &mut TcpStream, kind: &str, mut on_idle: impl FnMut()) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    stream.set_read_timeout(Some(Duration::from_millis(60))).unwrap();
    while Instant::now() < deadline {
        match ws::read_frame(stream) {
            Ok(ws::Frame::Text(t)) if json::get_str(&t, "type").as_deref() == Some(kind) => return t,
            Ok(_) => {}
            Err(_) => on_idle(),
        }
    }
    panic!("no `{kind}` message");
}

#[test]
fn streams_frames_and_answers_commands() {
    let port = devtools::serve_on(0).expect("bind");
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    ws::client_handshake(&mut stream, &format!("127.0.0.1:{port}"), "/").expect("handshake");
    let hello = read_until(&mut stream, "hello", || {});
    assert_eq!(json::get_u64(&hello, "wire_version"), Some(u64::from(scion_core::WIRE_VERSION)));

    // A frame on time, then a dropped one carrying its op batch.
    devtools::record_ops(&[MutationOp::DestroyView { id: Default::default() }], 12);
    devtools::commit_vsync(1_000, 8_333, 8_300, 64 << 20);
    devtools::set_route("feed");
    devtools::record_span("image_decode", 7_000);
    let late = devtools::commit_vsync(2_000, 8_333, 33_000, 64 << 20);
    let frames = read_until(&mut stream, "frames", || {});
    assert!(frames.contains("\"health\":\"jank\""), "{frames}");

    stream.write_all(&ws::text(&format!("{{\"cmd\":\"jank\",\"frame\":{}}}", late.frame), Some([7, 1, 9, 3]))).unwrap();
    let jank = read_until(&mut stream, "jank", || {});
    assert!(jank.contains("\"route\":\"feed\"") && jank.contains("image_decode"), "{jank}");

    // Snapshot and inspect are answered by the UI-thread pump.
    let mut rt = Runtime::new();
    let label = rt.build(|cx| {
        let mut id = None;
        cx.screen(|cx| id = Some(cx.text("Hello").id()));
        id.expect("label")
    });
    let class = |_| "UILabel".to_string();
    stream.write_all(&ws::text("{\"cmd\":\"snapshot\"}", Some([1, 2, 3, 4]))).unwrap();
    let tree = read_until(&mut stream, "tree", || devtools::pump(&rt, &class));
    assert!(tree.contains("Hello"), "{tree}");
    let cmd = format!("{{\"cmd\":\"inspect\",\"node\":{}}}", inspect::node_key(label));
    stream.write_all(&ws::text(&cmd, Some([5, 6, 7, 8]))).unwrap();
    let node = read_until(&mut stream, "node", || devtools::pump(&rt, &class));
    assert!(node.contains("\"native_class\":\"UILabel\""), "{node}");
    assert_eq!(devtools::selected_node(), Some(label));

    // Flags are applied as soon as the command arrives.
    stream.write_all(&ws::text("{\"cmd\":\"overlay\",\"on\":true}", Some([0, 0, 0, 1]))).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !devtools::overlay_visible() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(devtools::overlay_visible());
}

#[test]
fn rejects_foreign_browser_origins() {
    let port = devtools::serve_on(0).expect("bind");
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        stream,
        "GET / HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nOrigin: https://evil.example\r\n\r\n"
    )
    .unwrap();
    let head = ws::read_http_head(&mut stream).unwrap();
    assert!(head.starts_with("HTTP/1.1 403"), "{head}");
}
