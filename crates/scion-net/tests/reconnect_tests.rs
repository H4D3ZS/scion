//! `ReconnectingWebSocket` and `ReconnectingSse` against local mock servers.

use std::future::Future;
use std::pin::pin;
use std::sync::mpsc;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use scion_net::host::HostTransport;
use scion_net::reconnect::{ReconnectPolicy, ReconnectingSse, ReconnectingWebSocket};
use scion_net::ws::Message;
use scion_net::{NetError, Request, Transport};

mod common;
use common::{mock, ws_echo_with};

/// Polls `future` until it is ready, for at most 5 seconds.
fn wait<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Poll::Ready(value) = future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn policy(max_attempts: u32) -> ReconnectPolicy {
    ReconnectPolicy {
        initial_delay_ms: 10,
        max_delay_ms: 1_000,
        max_attempts: Some(max_attempts),
    }
}

#[test]
fn a_refused_websocket_backs_off_gives_up_and_keeps_its_messages() {
    let port = mock(3, |_, _, _| {
        "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".to_string()
    });
    let mut client =
        ReconnectingWebSocket::new(format!("ws://127.0.0.1:{port}/")).with_policy(policy(2));
    client.send_text("before");
    for (tries, delay) in [(1, Some(10)), (2, Some(20)), (3, None)] {
        client.connect().unwrap();
        assert!(!client.is_connected());
        let end = wait(client.socket_mut().unwrap().next());
        assert!(matches!(end, Some(Err(_))), "{end:?}");
        assert_eq!(client.record_disconnect(), delay);
        assert_eq!(client.attempt(), tries);
        assert_eq!(
            client.buffered_outbound_len(),
            1,
            "the message waits for a socket that opens"
        );
    }
}

#[test]
fn headers_with_a_line_break_are_refused() {
    // Nothing listens on port 1, so any other error means the headers were let through.
    for (name, value) in [("X-A", "1\r\nX-B: 2"), ("X-A", "1\n2"), ("X-A\rX-B", "1")] {
        let mut client = ReconnectingWebSocket::new("ws://127.0.0.1:1/")
            .header(name, value)
            .with_policy(policy(1));
        assert!(
            matches!(client.connect(), Err(NetError::Unsupported(_))),
            "{name:?}: {value:?}"
        );

        let headers = [(name.to_string(), value.to_string())];
        let socket = HostTransport.open_websocket("ws://127.0.0.1:1/", &headers, Box::new(|_| {}));
        assert!(
            matches!(socket, Err(NetError::Unsupported(_))),
            "{name:?}: {value:?}"
        );

        let (tx, rx) = mpsc::channel();
        let request = Request::get("http://127.0.0.1:1/").header(name, value);
        let _cancel = HostTransport.start(
            request,
            None,
            Box::new(move |result| tx.send(result).unwrap()),
        );
        let result = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            matches!(result, Err(NetError::Unsupported(_))),
            "{name:?}: {value:?}"
        );
    }
}

#[test]
fn an_opened_websocket_sent_its_headers_and_messages_and_resets_the_backoff() {
    let (heads, handshake) = mpsc::channel();
    let port = ws_echo_with(move |head| heads.send(head).unwrap());
    let mut client = ReconnectingWebSocket::new(format!("ws://127.0.0.1:{port}/"))
        .header("Authorization", "Bearer tok_123")
        .with_policy(policy(5));
    client.send_text("buffered");
    assert_eq!(client.record_disconnect(), Some(10));
    assert_eq!(client.record_disconnect(), Some(20));

    client.connect().unwrap();
    assert_eq!(
        wait(client.socket_mut().unwrap().next()),
        Some(Ok(Message::Text("buffered".into())))
    );
    let head = handshake.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(head.contains("Authorization: Bearer tok_123\r\n"), "{head}");
    assert!(client.is_connected());
    assert_eq!((client.attempt(), client.buffered_outbound_len()), (0, 0));

    client.send_text("bye");
    assert_eq!(
        wait(client.socket_mut().unwrap().next()),
        Some(Ok(Message::Text("bye".into())))
    );
    assert_eq!(wait(client.socket_mut().unwrap().next()), None);
    assert!(!client.is_connected());
    client.send_text("late");
    assert_eq!(
        client.record_disconnect(),
        Some(10),
        "the backoff starts over after a success"
    );
    assert_eq!(
        client.buffered_outbound_len(),
        1,
        "a message sent after the close waits for the next socket"
    );
}

#[test]
fn sse_backoff_resets_only_after_the_server_streams() {
    let down = mock(2, |_, _, _| {
        "HTTP/1.1 503 Down\r\nContent-Length: 5\r\n\r\ndown\n".to_string()
    });
    let mut client = ReconnectingSse::new(Request::get(format!("http://127.0.0.1:{down}/")))
        .with_policy(policy(1));
    for delay in [Some(10), None] {
        client.connect().unwrap();
        assert_eq!(wait(client.stream_mut().unwrap().next()), None);
        assert_eq!(client.record_disconnect(), delay);
    }

    let up = mock(2, |_, _, _| {
        "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\ndata: a\n\n".to_string()
    });
    let mut client = ReconnectingSse::new(Request::get(format!("http://127.0.0.1:{up}/")))
        .with_policy(policy(1));
    for _ in 0..2 {
        client.connect().unwrap();
        assert!(matches!(
            wait(client.stream_mut().unwrap().next()),
            Some(Ok(_))
        ));
        assert_eq!(wait(client.stream_mut().unwrap().next()), None);
        assert_eq!(client.record_disconnect(), Some(10));
    }
}
