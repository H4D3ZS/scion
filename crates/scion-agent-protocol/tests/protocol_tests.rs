use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use scion_agent_protocol::{
    AgentBackend, ApprovalDecision, AuthKind, ConnectionStatus, DiffLineKind, GitAction,
    HostConnection, MockAgentBackend, PaseoDaemonAdapter, ProtocolKind, T3ServerAdapter,
    ThreadStatus, TurnEvent, parse_unified_diff, reconnect_backoff_ms,
};

/// Minimal RFC 6455 loopback WebSocket test server (accepts one client, pushes `server_frames`,
/// and records every client text frame received until the client closes or `expected_client_frames`
/// have been read).
fn spawn_mock_ws_server(
    server_frames: Vec<String>,
    expected_client_frames: usize,
) -> (u16, mpsc::Receiver<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback ws server");
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));

        // Read HTTP Upgrade request
        let mut req_buf = Vec::new();
        let mut byte = [0u8; 1];
        while !req_buf.ends_with(b"\r\n\r\n") && req_buf.len() < 8192 {
            if stream.read_exact(&mut byte).is_err() {
                return;
            }
            req_buf.push(byte[0]);
        }
        let req_str = String::from_utf8_lossy(&req_buf);
        let ws_key = req_str
            .lines()
            .find_map(|line| {
                let (k, v) = line.split_once(':')?;
                k.eq_ignore_ascii_case("sec-websocket-key")
                    .then(|| v.trim().to_string())
            })
            .unwrap_or_default();

        let accept = ws_accept_key(&ws_key);
        let resp = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        if stream.write_all(resp.as_bytes()).is_err() {
            return;
        }

        // Send scripted server frames
        for frame in server_frames {
            let _ = write_ws_text_frame(&mut stream, frame.as_bytes());
        }

        // Collect expected client text frames
        let mut received = Vec::new();
        while received.len() < expected_client_frames {
            match read_ws_client_frame(&mut stream) {
                Some(text) => received.push(text),
                None => break,
            }
        }
        let _ = tx.send(received);
    });

    (port, rx)
}

fn write_ws_text_frame(stream: &mut impl Write, payload: &[u8]) -> std::io::Result<()> {
    let mut header = vec![0x81u8]; // FIN + text opcode
    if payload.len() < 126 {
        header.push(payload.len() as u8);
    } else if payload.len() <= u16::MAX as usize {
        header.push(126);
        header.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        header.push(127);
        header.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    stream.write_all(&header)?;
    stream.write_all(payload)?;
    stream.flush()
}

fn read_ws_client_frame(stream: &mut impl Read) -> Option<String> {
    let mut head = [0u8; 2];
    stream.read_exact(&mut head).ok()?;
    let opcode = head[0] & 0x0f;
    if opcode == 8 {
        return None;
    }
    let masked = (head[1] & 0x80) != 0;
    let mut len = (head[1] & 0x7f) as u64;
    if len == 126 {
        let mut ext = [0u8; 2];
        stream.read_exact(&mut ext).ok()?;
        len = u64::from(u16::from_be_bytes(ext));
    } else if len == 127 {
        let mut ext = [0u8; 8];
        stream.read_exact(&mut ext).ok()?;
        len = u64::from_be_bytes(ext);
    }
    let mut mask = [0u8; 4];
    if masked {
        stream.read_exact(&mut mask).ok()?;
    }
    let mut payload = vec![0u8; len as usize];
    stream.read_exact(&mut payload).ok()?;
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }
    String::from_utf8(payload).ok()
}

/// Pure-Rust SHA-1 + Base64 for RFC 6455 test server handshake (no external crate needed).
fn ws_accept_key(key: &str) -> String {
    let mut data = key.as_bytes().to_vec();
    data.extend_from_slice(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    let digest = sha1(&data);
    base64_encode(&digest)
}

fn sha1(input: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let bit_len = (input.len() as u64) * 8;
    let mut msg = input.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn poll_once_text(sock: &mut scion_net::ws::WebSocket) -> Option<scion_net::ws::Message> {
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    // `Waker::noop()` gives a safe no-op waker for deterministic non-blocking test polling, so
    // the test stays 100% safe Rust (SCION006).
    let mut cx = Context::from_waker(Waker::noop());

    for _ in 0..100 {
        let mut fut = sock.next();
        if let Poll::Ready(Some(Ok(msg))) = Pin::new(&mut fut).poll(&mut cx) {
            return Some(msg);
        }
        thread::sleep(Duration::from_millis(10));
    }
    None
}

#[test]
fn pairing_url_auto_detects_t3_paseo_tailscale_and_offers() {
    // T3-compatible HTTP pairing URL with bearer token
    let t3 = HostConnection::parse_pairing_input("http://192.168.1.40:3773/?token=tok_secret")
        .expect("parse t3 url");
    assert_eq!(t3.protocol, ProtocolKind::T3Server);
    assert_eq!(t3.ws_url, "ws://192.168.1.40:3773/ws");
    assert_eq!(t3.authorization_header().as_deref(), Some("Bearer tok_secret"));
    assert!(!t3.is_tailscale);

    // Paseo-compatible direct tcp:// Tailscale URI
    let paseo = HostConnection::parse_pairing_input("tcp://100.64.22.9:6767?ssl=true&password=pass")
        .expect("parse paseo tcp");
    assert_eq!(paseo.protocol, ProtocolKind::PaseoDaemon);
    assert_eq!(paseo.ws_url, "wss://100.64.22.9:6767/ws");
    assert_eq!(paseo.auth, AuthKind::Password("pass".into()));
    assert!(paseo.is_tailscale);

    // Paseo-compatible #offer=<base64url> JSON v2
    let offer_json = r#"{"v":2,"serverId":"srv-mac","daemonPublicKeyB64":"PUBKEY123","relay":{"endpoint":"relay.example.com:443","useTls":true}}"#;
    let b64 = base64_encode(offer_json.as_bytes())
        .replace('+', "-")
        .replace('/', "_")
        .replace('=', "");
    let offer_conn = HostConnection::parse_pairing_input(&format!("https://app.example.com/#offer={b64}"))
        .expect("parse offer");
    assert_eq!(offer_conn.protocol, ProtocolKind::PaseoDaemon);
    assert!(offer_conn.ws_url.contains("serverId=srv-mac&role=client&v=2"));
    assert!(matches!(offer_conn.auth, AuthKind::RelayOffer { .. }));

    // Scion universal deep-link pairing
    let scion_link = HostConnection::parse_pairing_input(
        "scion://connect?protocol=t3&url=https%3A%2F%2Fdev.tail123.ts.net%3A3773&token=abc&name=Studio",
    )
    .expect("parse scion deep link");
    assert_eq!(scion_link.protocol, ProtocolKind::T3Server);
    assert_eq!(scion_link.name, "Studio");
    assert!(scion_link.is_tailscale);
    assert_eq!(scion_link.authorization_header().as_deref(), Some("Bearer abc"));

    // Bare host:6767 auto-detects Paseo
    let bare = HostConnection::parse_pairing_input("100.88.1.4:6767").expect("parse bare");
    assert_eq!(bare.protocol, ProtocolKind::PaseoDaemon);
    assert!(bare.is_tailscale);
}

#[test]
fn t3_adapter_live_websocket_streaming_approvals_diff_and_reconnect() {
    let server_frames = vec![
        r#"{"event":"shell.snapshot","payload":{"workspaces":[{"id":"ws-1","name":"scion","cwd":"/work/scion","branch":"feat/cockpit","isWorktree":true,"dirtyFiles":1}],"threads":[{"id":"th-1","workspaceId":"ws-1","title":"Build cockpit","status":"running","unreadCount":1}]}}"#.to_string(),
        r#"{"event":"turn.delta","payload":{"threadId":"th-1","turnId":"turn-1","delta":"Streaming **Markdown** ~15 MB"}}"#.to_string(),
        r#"{"event":"approval.requested","payload":{"approvalId":"ap-1","threadId":"th-1","tool":"shell","description":"Run cargo test","command":"cargo test -p scion-core"}}"#.to_string(),
        r#"{"event":"diff.result","payload":{"unifiedDiff":"diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,2 +1,3 @@\n fn a() {}\n+fn b() {}\n"}}"#.to_string(),
    ];
    let (port, client_rx) = spawn_mock_ws_server(server_frames, 3);

    let conn = HostConnection::parse_pairing_input(&format!("ws://127.0.0.1:{port}/ws?token=t1"))
        .expect("parse loopback t3");
    let mut adapter = T3ServerAdapter::new(conn);
    adapter.connect().expect("connect to loopback t3 server");
    assert_eq!(adapter.host().status, ConnectionStatus::Connected);

    // Drain all 4 scripted frames from live WebSocket
    for _ in 0..4 {
        let msg = poll_once_text(adapter.socket_mut().expect("open socket")).expect("server frame");
        scion_agent_protocol::t3::handle_socket_message(&mut adapter, msg).expect("ingest frame");
    }

    assert_eq!(adapter.workspaces().len(), 1);
    assert_eq!(adapter.threads()[0].status, ThreadStatus::NeedsApproval);
    let events = adapter.drain_events();
    assert!(events.iter().any(|e| matches!(e, TurnEvent::AssistantDelta { delta, .. } if delta.contains("~15 MB"))));
    assert!(events.iter().any(|e| matches!(e, TurnEvent::ApprovalRequested(r) if r.id == "ap-1")));

    // Send approval ack over the live socket
    adapter
        .decide_approval("th-1", "ap-1", ApprovalDecision::ApproveOnce)
        .expect("decide approval");
    assert_eq!(adapter.threads()[0].status, ThreadStatus::Running);

    // Verify diff parsed from wire
    let diffs = adapter.fetch_diff("th-1", None).expect("fetch diff");
    assert_eq!(diffs.len(), 1);
    assert_eq!(diffs[0].additions, 1);

    // Verify client actually transmitted frames over loopback TCP
    let sent = client_rx.recv_timeout(Duration::from_secs(2)).expect("client frames");
    assert!(sent.iter().any(|f| f.contains("server.probe")));
    assert!(sent.iter().any(|f| f.contains("orchestration.subscribeShell")));
    assert!(sent.iter().any(|f| f.contains("respondApproval")));

    // Verify exponential backoff reconnect progression
    assert_eq!(adapter.schedule_reconnect("eof"), 500);
    assert_eq!(adapter.schedule_reconnect("eof"), 1_000);
    assert_eq!(adapter.schedule_reconnect("eof"), 2_000);
    assert_eq!(reconnect_backoff_ms(10), 30_000);
}

#[test]
fn paseo_adapter_live_websocket_workspaces_timeline_and_permissions() {
    let server_frames = vec![
        r#"{"type":"fetch_workspaces_response","payload":{"workspaces":[{"id":"ws-p","title":"scion-remote","cwd":"/src/scion","branch":"main","isWorktree":true,"dirtyFiles":2}]}}"#.to_string(),
        r#"{"type":"fetch_agents_response","payload":{"agents":[{"id":"ag-1","workspaceId":"ws-p","title":"Audit JNI","status":"running","unreadCount":1}]}}"#.to_string(),
        r#"{"type":"timeline","payload":{"agentId":"ag-1","turnId":"t-1","item":{"type":"assistant_message","text":"Checking ByteBuffer layout"}}}"#.to_string(),
        r#"{"type":"permission_requested","payload":{"permissionId":"perm-7","agentId":"ag-1","toolName":"shell","description":"Run gradlew","command":"./gradlew test"}}"#.to_string(),
    ];
    let (port, client_rx) = spawn_mock_ws_server(server_frames, 4);

    let conn = HostConnection::parse_pairing_input(&format!("tcp://127.0.0.1:{port}?password=pw42"))
        .expect("parse loopback paseo");
    let mut adapter = PaseoDaemonAdapter::new(conn);
    adapter.connect().expect("connect to loopback paseo daemon");

    for _ in 0..4 {
        let msg = poll_once_text(adapter.socket_mut().expect("open socket")).expect("server frame");
        scion_agent_protocol::paseo::handle_socket_message(&mut adapter, msg).expect("ingest frame");
    }

    assert_eq!(adapter.workspaces().len(), 1);
    assert_eq!(adapter.threads()[0].status, ThreadStatus::NeedsApproval);
    adapter
        .decide_approval("ag-1", "perm-7", ApprovalDecision::Deny)
        .expect("deny permission");

    let sent = client_rx.recv_timeout(Duration::from_secs(2)).expect("client frames");
    assert!(sent.iter().any(|f| f.contains("authenticate_request")));
    assert!(sent.iter().any(|f| f.contains("fetch_workspaces_request")));
    assert!(sent.iter().any(|f| f.contains("respond_permission_request")));
}

#[test]
fn mock_backend_and_unified_diff_parser_work_end_to_end() {
    let mut mock = MockAgentBackend::new();
    assert!(!mock.workspaces().is_empty());
    assert!(mock.threads().len() >= 4);

    // Approve pending request
    mock.decide_approval("th-markdown", "apr-1", ApprovalDecision::ApproveOnce)
        .expect("approve");
    let th = mock.threads().into_iter().find(|t| t.id == "th-markdown").unwrap();
    assert_eq!(th.status, ThreadStatus::Ready);

    // Send a new turn & roll back to checkpoint
    let _ = mock.send_message("th-markdown", "Verify APK size").expect("send");
    let restored = mock
        .rollback_to_checkpoint("th-markdown", "cp-2")
        .expect("rollback");
    assert!(restored.contains("release audit"));

    // Run git action
    let res = mock
        .run_git_action("ws-scion", GitAction::CommitPushPr, Some("feat: cockpit"))
        .expect("git action");
    assert!(res.pr_url.is_some());

    // Unified diff parser check
    let parsed = parse_unified_diff(
        "diff --git a/foo.rs b/foo.rs\n--- a/foo.rs\n+++ b/foo.rs\n@@ -10,2 +10,3 @@ fn demo()\n keep\n-old\n+new1\n+new2\n",
    );
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].additions, 2);
    assert_eq!(parsed[0].deletions, 1);
    assert_eq!(parsed[0].hunks[0].lines[2].kind, DiffLineKind::Added);
    assert_eq!(parsed[0].hunks[0].lines[2].new_line, Some(11));
}

/// A connection is printed whenever one fails. What it authenticates with is not.
#[test]
fn an_authentication_prints_which_kind_it_is_and_not_what_it_holds() {
    let secret = "hunter2-correct-horse".to_string();
    for (auth, kind) in [
        (AuthKind::BearerToken(secret.clone()), "BearerToken"),
        (AuthKind::WsTicket(secret.clone()), "WsTicket"),
        (AuthKind::Password(secret.clone()), "Password"),
        (AuthKind::RelayOffer { server_id: "srv".into(), daemon_public_key_b64: "cHVibGlj".into(), password: Some(secret.clone()) }, "RelayOffer"),
    ] {
        let text = format!("{auth:?}\n{auth:#?}");
        assert!(!text.contains("hunter2") && text.contains("[REDACTED]") && text.contains(kind), "{text}");
    }
    assert_eq!(format!("{:?}", AuthKind::None), "None");
    // The wire format is unchanged: the daemon has to read it.
    let wire = serde_json::to_string(&AuthKind::Password(secret)).unwrap();
    assert!(wire.contains("hunter2-correct-horse"), "{wire}");
}

