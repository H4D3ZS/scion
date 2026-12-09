//! `scion::net` inside a `wasmi` guest: commands leave through `host_net`, run on the host
//! transport, and come back through `scion_net_deliver` on the next `pump_net`.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use scion_core::{MutationOp, NodeId, WidgetKind};
use scion_layout::MockTextMeasurer;
use scion_net::Request;
use scion_net::bridge::Command;
use scion_ota::OtaSession;
use scion_wasm_abi::{ABI_VERSION, encode_mutation_ops};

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
