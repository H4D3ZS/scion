//! The on-device `DevTools` server accepts `scion dev` binary hot-reload frames over loopback and
//! queues them for the UI thread.
#![cfg(debug_assertions)]

use std::net::TcpStream;
use std::time::{Duration, Instant};

use scion_core::devtools::{self, ws};
use scion_core::hot::protocol::{HotMessage, HotResult};

#[test]
fn binary_hot_frames_reach_the_ui_queue() {
    devtools::set_hot_reload_supported(true);
    let port = devtools::serve_on(0).expect("bind");
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    ws::client_handshake(&mut stream, &format!("127.0.0.1:{port}"), "/").unwrap();
    let hello = match ws::read_frame(&mut stream).unwrap() {
        ws::Frame::Text(t) => t,
        other => panic!("{other:?}"),
    };
    assert!(hello.contains("\"hot_reload\":true"), "{hello}");

    // Bigger than the 1 MiB command cap: a real guest module.
    let wasm = vec![7u8; 3 << 20];
    let message = HotMessage::ReloadWasm { build_id: 42, wasm };
    use std::io::Write;
    stream.write_all(&ws::encode(0x2, &message.encode(), Some([1, 2, 3, 4]))).unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    let taken = loop {
        let taken = devtools::take_hot();
        if !taken.is_empty() || Instant::now() > deadline {
            break taken;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(taken, vec![message]);

    devtools::post_hot_result(&HotResult { build_id: 42, kind: "reload".into(), ok: true, ..HotResult::default() });
    let deadline = Instant::now() + Duration::from_secs(5);
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    loop {
        assert!(Instant::now() < deadline, "no hot_result");
        if let Ok(ws::Frame::Text(t)) = ws::read_frame(&mut stream)
            && t.contains("\"hot_result\"")
        {
            assert!(t.contains("\"build_id\":42") && t.contains("\"ok\":true"), "{t}");
            break;
        }
    }
}

#[test]
fn pairing_tokens_must_match_exactly() {
    let token = "0123456789abcdef0123";
    assert!(devtools::token_matches("/?token=0123456789abcdef0123", token));
    assert!(devtools::token_matches("/?x=1&token=0123456789abcdef0123", token));
    assert!(!devtools::token_matches("/?token=0123456789abcdef012", token));
    assert!(!devtools::token_matches("/?token=0123456789abcdef0124", token));
    assert!(!devtools::token_matches("/", token));
}
