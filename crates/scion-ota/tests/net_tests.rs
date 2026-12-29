//! `scion::net` inside a `wasmi` guest: commands leave through `host_net`, run on the host
//! transport, and come back through `scion_net_deliver` on the next `pump_net`.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use scion_core::{MutationOp, NodeId, WidgetKind};
use scion_layout::MockTextMeasurer;
use scion_net::bridge::{Command, Delivery};
use scion_net::ws::{Message, SocketEvent};
use scion_net::{Method, NetError, Request};
use scion_ota::OtaSession;
use scion_wasm_abi::{ABI_VERSION, NET_BRIDGE_TAGS, encode_mutation_ops, native_abi_fingerprint};

fn wat_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("\\{b:02x}")).collect()
}

/// A guest that sends `command` through `host_net` when its clock advances (logging the status
/// as the level), and logs each delivery batch it receives at level 7.
fn guest(command: &[u8]) -> Vec<u8> {
    let frame = encode_mutation_ops(&[MutationOp::CreateView { id: NodeId::default(), kind: WidgetKind::Screen }]);
    let frame_at = 1 << 16;
    let packed = (frame_at as u64) << 32 | frame.len() as u64;
    wat::parse_str(format!(
        r#"(module
            (import "scion_host" "host_measure_text" (func $measure (param i32 i32 f32 i32 f32) (result i64)))
            (import "scion_host" "host_emit_effect" (func $emit (param i32 i32) (result i32)))
            (import "scion_host" "host_log" (func $log (param i32 i32 i32)))
            (import "scion_host" "host_net" (func $net (param i32 i32) (result i32)))
            (memory (export "memory") 32)
            (data (i32.const 4096) "{command}")
            (data (i32.const {frame_at}) "{frame}")
            (func (export "scion_abi_version") (result i32) (i32.const {ABI_VERSION}))
            (func (export "scion_alloc") (param i32) (result i32) (i32.const 131072))
            (func (export "scion_free") (param i32 i32))
            (func (export "scion_init") (param i32 i32) (result i64) (i64.const {packed}))
            (func (export "scion_dispatch_event") (param i32 i32) (result i64) (i64.const 0))
            (func (export "scion_advance_clock") (param i64) (result i64)
                (call $log (call $net (i32.const 4096) (i32.const {len})) (i32.const 0) (i32.const 0))
                (i64.const 0))
            (func (export "scion_on_viewport") (param i32 i32) (result i64) (i64.const 0))
            (func (export "scion_net_deliver") (param i32 i32) (result i64)
                (call $log (i32.const 7) (local.get 0) (local.get 1))
                (i64.const 0)))"#,
        command = wat_bytes(command),
        frame = wat_bytes(&frame),
        len = command.len(),
    ))
    .unwrap()
}

fn api() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else { return };
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
            line.clear();
        }
        let body = r#"{"name":"Ada"}"#;
        let mut out = stream;
        write!(out, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    });
    port
}

fn start(url: String) -> Vec<u8> {
    Command::Start { id: 1, stream: false, request: Request::get(url) }.encode()
}

#[test]
fn a_guest_fetch_runs_on_the_host_transport_and_is_delivered_back() {
    let wasm = guest(&start(format!("http://127.0.0.1:{}/me", api())));
    let mut session = OtaSession::instantiate(&wasm, Box::new(MockTextMeasurer::new())).unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&wakes);
    session.set_net_waker(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    });
    session.init(&scion_core::Viewport::default()).unwrap();
    session.advance_clock(1).unwrap();
    assert_eq!(session.logs()[0].0, 0, "host_net accepted the command");
    assert_eq!(session.open_net_requests(), 1);

    let deadline = Instant::now() + Duration::from_secs(5);
    while !session.logs().iter().any(|(level, _)| *level == 7) && Instant::now() < deadline {
        session.pump_net().unwrap();
        std::thread::sleep(Duration::from_millis(2));
    }
    let delivered = session.logs().iter().find(|(level, _)| *level == 7).expect("delivered").1.clone();
    assert!(delivered.contains(r#"{"name":"Ada"}"#), "{delivered:?}");
    assert_eq!(session.open_net_requests(), 0);
    assert!(wakes.load(Ordering::Relaxed) >= 1, "the result woke the host main loop");
}

#[test]
fn networking_can_be_disabled_per_guest_and_bad_commands_are_refused() {
    let wasm = guest(&start("http://127.0.0.1:9/".into()));
    let mut off = OtaSession::instantiate(&wasm, Box::new(MockTextMeasurer::new())).unwrap().with_network(false);
    off.init(&scion_core::Viewport::default()).unwrap();
    off.advance_clock(1).unwrap();
    assert_eq!(off.logs()[0].0, (-4i32) as u32);

    let mut garbage = OtaSession::instantiate(&guest(&[0xEE; 9]), Box::new(MockTextMeasurer::new())).unwrap();
    garbage.init(&scion_core::Viewport::default()).unwrap();
    garbage.advance_clock(1).unwrap();
    assert_eq!(garbage.logs()[0].0, (-3i32) as u32);
    assert_eq!(garbage.open_net_requests(), 0);
}

/// Lists `name=tag` for each tag that `decode` accepts. The names come from exhaustive matches, so
/// a new variant does not compile until it has one.
fn tags(decode: impl Fn(u8) -> Option<&'static str>) -> String {
    let known = (0..=u8::MAX).filter_map(|tag| decode(tag).map(|name| format!("{name}={tag}")));
    known.collect::<Vec<_>>().join(",")
}

/// Decodes a message that starts with `head` and is otherwise zeros, which read as empty fields.
fn command(head: &[u8]) -> Option<Command> {
    Command::decode(&[head, &[0; 64]].concat()).ok()
}

fn delivery(head: &[u8]) -> Option<Delivery> {
    let batch = [&1u64.to_le_bytes(), head, &[0; 64]].concat();
    Delivery::decode_batch(&batch).ok()?.pop()
}

#[test]
fn the_abi_fingerprint_covers_every_tag_of_the_network_bridge() {
    let id = [0u8; 8];
    let commands = tags(|tag| {
        Some(match command(&[tag])? {
            Command::Start { .. } => "Start",
            Command::Cancel { .. } => "Cancel",
            Command::WsOpen { .. } => "WsOpen",
            Command::WsSend { .. } => "WsSend",
            Command::WsClose { .. } => "WsClose",
            Command::WsOpenWithHeaders { .. } => "WsOpenWithHeaders",
        })
    });
    let methods = tags(|tag| match command(&[&[1], &id[..], &[0, tag]].concat())? {
        Command::Start { request, .. } => Some(match request.method {
            Method::Get => "Get",
            Method::Post => "Post",
            Method::Put => "Put",
            Method::Patch => "Patch",
            Method::Delete => "Delete",
        }),
        _ => None,
    });
    let deliveries = tags(|tag| {
        Some(match delivery(&[tag])? {
            Delivery::Chunk { .. } => "Chunk",
            Delivery::Done { .. } => "Done",
            Delivery::Socket { .. } => "Socket",
        })
    });
    // The decoder reads every result tag but 1 as an error; the encoder writes 0.
    let results = tags(|tag| match delivery(&[&[2], &id[..], &[tag]].concat())? {
        Delivery::Done { result, .. } if tag < 2 => Some(if result.is_ok() { "Ok" } else { "Err" }),
        _ => None,
    });
    let errors = tags(|tag| match delivery(&[&[2], &id[..], &[0, tag]].concat())? {
        Delivery::Done { result, .. } => Some(match result.err()? {
            NetError::Unsupported(_) => "Unsupported",
            NetError::Transport(_) => "Transport",
            NetError::Timeout => "Timeout",
            NetError::Cancelled => "Cancelled",
            NetError::Decode(_) => "Decode",
            NetError::Unreachable(_) => "Unreachable",
        }),
        _ => None,
    });
    let events = tags(|tag| match delivery(&[&[3], &id[..], &[tag]].concat())? {
        Delivery::Socket { event, .. } => Some(match event {
            SocketEvent::Message(_) => "Message",
            SocketEvent::Closed(None) => "Closed",
            SocketEvent::Closed(Some(_)) => "ClosedWithReason",
            SocketEvent::Opened => "Opened",
        }),
        _ => None,
    });
    let messages = tags(|tag| match delivery(&[&[3], &id[..], &[0, tag]].concat())? {
        Delivery::Socket { event: SocketEvent::Message(message), .. } => Some(match message {
            Message::Text(_) => "Text",
            Message::Binary(_) => "Binary",
        }),
        _ => None,
    });
    // The fingerprint from before it covered the tags.
    let before = "2191dc2fdf4ddbd4a16093f740e1782b0ba521507e3882efb200857de79bdf19";
    assert_ne!(native_abi_fingerprint(), before);
    // On a difference, change `NET_BRIDGE_TAGS`, not this test: apps built before the change must
    // refuse patches built after it.
    assert_eq!(
        NET_BRIDGE_TAGS,
        format!(
            "command:{commands};method:{methods};delivery:{deliveries};result:{results};\
             error:{errors};event:{events};message:{messages}"
        )
    );
}
