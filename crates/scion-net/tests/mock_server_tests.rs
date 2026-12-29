//! `scion::net` against a local mock server, awaited on the Scion UI-thread executor.

use std::net::TcpListener;
use std::time::Duration;

use scion_core::Runtime;
use scion_net::{NetError, Request, fetch, sse};
use scion_net::ws::Message;

mod common;
use common::{json, mock, run_until, ws_echo};

#[derive(serde::Deserialize)]
struct User {
    name: String,
}

#[test]
fn get_post_errors_and_json_through_the_ui_executor() {
    let port = mock(3, |method, path, body| match (method, path) {
        ("GET", "/me") => json(200, r#"{"name":"Ada"}"#),
        ("POST", "/echo") => json(201, body),
        _ => json(404, "{}"),
    });
    let mut rt = Runtime::new();
    let (name, echoed, missing) = rt.build(|cx| {
        let name = cx.use_state(String::new());
        let echoed = cx.use_state(0u16);
        let missing = cx.use_state(0u16);
        cx.screen(|cx| {
            cx.spawn(async move {
                let me: User = fetch(Request::get(format!("http://127.0.0.1:{port}/me"))).await.unwrap().json().unwrap();
                name.set(me.name);
                let post = Request::post(format!("http://127.0.0.1:{port}/echo")).json(&serde_json::json!({"x": 1})).unwrap();
                let res = fetch(post).await.unwrap();
                assert_eq!(res.json::<serde_json::Value>().unwrap()["x"], 1);
                echoed.set(res.status);
                missing.set(fetch(Request::delete(format!("http://127.0.0.1:{port}/nope"))).await.unwrap().status);
            });
        });
        (name, echoed, missing)
    });
    run_until(&mut rt, || missing.get_untracked() != 0);
    assert_eq!((name.get_untracked().as_str(), echoed.get_untracked(), missing.get_untracked()), ("Ada", 201, 404));
    assert_eq!(rt.live_tasks(), 0);
}

#[test]
fn server_sent_events_stream_in_order() {
    let port = mock(1, |_, _, _| {
        let chunk = |c: &str| format!("{:x}\r\n{c}\r\n", c.len());
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n{}{}0\r\n\r\n",
            chunk("data: tick 1\n\n"),
            chunk("event: done\ndata: tick 2\n\n")
        )
    });
    let mut rt = Runtime::new();
    let seen = rt.build(|cx| {
        let seen = cx.use_state(Vec::<String>::new());
        cx.screen(|cx| {
            cx.spawn(async move {
                let mut stream = sse(Request::get(format!("http://127.0.0.1:{port}/events")));
                while let Some(event) = stream.next().await {
                    let event = event.unwrap();
                    seen.update(|v| v.push(format!("{}:{}", event.event, event.data)));
                }
            });
        });
        seen
    });
    run_until(&mut rt, || seen.with_untracked(Vec::len) == 2);
    assert_eq!(seen.get_untracked(), vec!["message:tick 1".to_string(), "done:tick 2".to_string()]);
}

#[test]
fn unmounting_the_owner_cancels_the_request() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _held = listener.accept();
        std::thread::sleep(Duration::from_secs(2));
    });
    let mut rt = Runtime::new();
    let (section, result) = rt.build(|cx| {
        let result = cx.use_state(None::<Result<u16, NetError>>);
        let mut section = None;
        cx.screen(|cx| {
            section = Some(cx.vstack(|cx| {
                cx.spawn(async move {
                    result.set(Some(fetch(Request::get(format!("http://127.0.0.1:{port}/slow"))).await.map(|r| r.status)));
                });
            }).id());
        });
        (section.unwrap(), result)
    });
    rt.flush_mutations();
    assert_eq!(rt.live_tasks(), 1);
    rt.remove_node(section);
    assert_eq!(rt.live_tasks(), 0, "the task died with its view");
    rt.flush_mutations();
    assert_eq!(result.get_untracked(), None);
}

#[test]
fn timeouts_and_non_http_urls_fail_cleanly() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _held = listener.accept();
        std::thread::sleep(Duration::from_secs(2));
    });
    let mut rt = Runtime::new();
    let out = rt.build(|cx| {
        let out = cx.use_state(Vec::<NetError>::new());
        cx.screen(|cx| {
            cx.spawn(async move {
                let slow = Request::get(format!("http://127.0.0.1:{port}/")).timeout(Duration::from_millis(150));
                let timed_out = fetch(slow).await.unwrap_err();
                out.update(|v| v.push(timed_out));
                let https = fetch(Request::get("https://example.com/")).await.unwrap_err();
                out.update(|v| v.push(https));
            });
        });
        out
    });
    run_until(&mut rt, || out.with_untracked(Vec::len) == 2);
    let errors = out.get_untracked();
    assert_eq!(errors[0], NetError::Timeout);
    assert!(matches!(errors[1], NetError::Unsupported(_)));
}

#[test]
fn websocket_echo_round_trip() {
    let port = ws_echo();
    let mut rt = Runtime::new();
    let got = rt.build(|cx| {
        let got = cx.use_state(Vec::<String>::new());
        cx.screen(|cx| {
            cx.spawn(async move {
                let mut socket = scion_net::ws::connect(&format!("ws://127.0.0.1:{port}/chat")).unwrap();
                socket.send_text("hello");
                socket.send_binary(vec![1, 2, 3]);
                socket.send_text("bye");
                while let Some(message) = socket.next().await {
                    let message = match message.unwrap() {
                        Message::Text(text) => format!("Text({text:?})"),
                        Message::Binary(bytes) => format!("Binary({bytes:?})"),
                    };
                    got.update(|v| v.push(message));
                }
                got.update(|v| v.push("closed".into()));
            });
        });
        got
    });
    run_until(&mut rt, || got.with_untracked(|v| v.last().is_some_and(|l| l == "closed")));
    assert_eq!(got.get_untracked(), vec![r#"Text("hello")"#, "Binary([1, 2, 3])", r#"Text("bye")"#, "closed"]);
}
