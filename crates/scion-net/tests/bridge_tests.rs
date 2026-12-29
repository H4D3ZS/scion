//! The OTA guest path end to end, without `wasmi`: guest code awaits `fetch` / `sse` / `ws` on a
//! [`BridgeTransport`] (as a `wasm32` guest does), every command crosses as bytes into a
//! [`HostBridge`] running the real host transport, and the host's deliveries come back as bytes.
//! The test binary is its own process, so swapping the global transport affects no other test.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use scion_core::Runtime;
use scion_net::bridge::{BridgeTransport, HostBridge, deliver};
use scion_net::host::HostTransport;
use scion_net::{NetError, Request, fetch, set_transport, sse};
use scion_net::ws::Message;

mod common;
use common::{json, mock, silent, ws_echo};

static WAKES: AtomicUsize = AtomicUsize::new(0);

/// Installs the guest transport and returns the host side.
fn bridge() -> Arc<Mutex<HostBridge>> {
    let host = Arc::new(Mutex::new(HostBridge::with_transport(Arc::new(HostTransport))));
    host.lock().unwrap().set_waker(|| {
        WAKES.fetch_add(1, Ordering::Relaxed);
    });
    let guest_side = Arc::clone(&host);
    set_transport(Arc::new(BridgeTransport::new(move |bytes| guest_side.lock().unwrap().execute(bytes).unwrap())));
    host
}

/// What an iOS / Android host does on each main-loop wake: pass deliveries in, flush the guest.
fn pump_until(rt: &mut Runtime, host: &Mutex<HostBridge>, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !done() && std::time::Instant::now() < deadline {
        rt.flush_mutations();
        let batch = host.lock().unwrap().take_deliveries(1 << 20);
        match batch {
            Some(batch) => {
                deliver(&batch).unwrap();
            }
            None => std::thread::sleep(Duration::from_millis(2)),
        }
    }
    assert!(done(), "timed out");
}

/// One test: the guest transport is process-global, so the scenarios run in order.
#[test]
fn guest_networking_runs_on_the_host_transport() {
    let host = bridge();
    fetch_sse_timeout_and_websocket(&host);
    dropping_a_guest_request_cancels_it_on_the_host(&host);
}

fn fetch_sse_timeout_and_websocket(host: &Mutex<HostBridge>) {
    let api = mock(2, |_, path, _| match path {
        "/me" => json(200, r#"{"name":"Ada"}"#),
        _ => {
            let chunk = |c: &str| format!("{:x}\r\n{c}\r\n", c.len());
            format!(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{}{}0\r\n\r\n",
                chunk("data: a\n\n"),
                chunk("data: b\n\n")
            )
        }
    });
    let (ws, slow) = (ws_echo(), silent());
    let mut rt = Runtime::new();
    let log = rt.build(|cx| {
        let log = cx.use_state(Vec::<String>::new());
        cx.screen(|cx| {
            cx.spawn(async move {
                let res = fetch(Request::get(format!("http://127.0.0.1:{api}/me"))).await.unwrap();
                log.update(|v| v.push(format!("{} {}", res.status, res.text())));
                let mut events = sse(Request::get(format!("http://127.0.0.1:{api}/events")));
                while let Some(event) = events.next().await {
                    log.update(|v| v.push(event.unwrap().data));
                }
                let timed_out = fetch(Request::get(format!("http://127.0.0.1:{slow}/")).timeout(Duration::from_millis(100))).await;
                log.update(|v| v.push(format!("{:?}", timed_out.unwrap_err())));
                let mut socket = scion_net::ws::connect(&format!("ws://127.0.0.1:{ws}/")).unwrap();
                socket.send_text("bye");
                while let Some(message) = socket.next().await {
                    let message = match message.unwrap() {
                        Message::Text(text) => format!("Text({text:?})"),
                        Message::Binary(bytes) => format!("Binary({bytes:?})"),
                    };
                    log.update(|v| v.push(message));
                }
                log.update(|v| v.push("done".into()));
            });
        });
        log
    });
    pump_until(&mut rt, host, || log.with_untracked(|v| v.last().is_some_and(|l| l == "done")));
    assert_eq!(log.get_untracked(), vec![r#"200 {"name":"Ada"}"#, "a", "b", "Timeout", r#"Text("bye")"#, "done"]);
    assert_eq!(host.lock().unwrap().open(), 0, "every request and socket was released");
    assert!(WAKES.load(Ordering::Relaxed) > 0, "deliveries woke the host main loop");
}

fn dropping_a_guest_request_cancels_it_on_the_host(host: &Mutex<HostBridge>) {
    let slow = silent();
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
    assert_eq!(host.lock().unwrap().open(), 1);
    rt.remove_node(section);
    assert_eq!(host.lock().unwrap().open(), 0, "unmount reached the host as a Cancel");
    rt.flush_mutations();
    assert_eq!(result.get_untracked(), None);
}
