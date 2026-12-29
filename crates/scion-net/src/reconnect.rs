//! Reconnecting WebSocket and Server-Sent Events clients with exponential backoff,
//! auth headers, and app lifecycle pause/resume hooks.

use std::collections::VecDeque;

use crate::sse::{self, SseEvent, SseStream};
use crate::ws::{self, Message, WebSocket};
use crate::{NetError, Request};

/// Exponential backoff configuration shared by [`ReconnectingWebSocket`] and [`ReconnectingSse`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReconnectPolicy {
    /// Initial retry delay in milliseconds (default `500`).
    pub initial_delay_ms: u64,
    /// Maximum capped retry delay in milliseconds (default `30_000`).
    pub max_delay_ms: u64,
    /// Optional hard limit on consecutive reconnect attempts (`None` = retry indefinitely).
    pub max_attempts: Option<u32>,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            initial_delay_ms: 500,
            max_delay_ms: 30_000,
            max_attempts: None,
        }
    }
}

impl ReconnectPolicy {
    /// Computes the backoff delay for 1-based `attempt`, or `None` if `max_attempts` is exceeded.
    #[must_use]
    pub fn delay_for_attempt(&self, attempt: u32) -> Option<u64> {
        if let Some(limit) = self.max_attempts
            && attempt > limit
        {
            return None;
        }
        let shift = attempt.saturating_sub(1).min(16);
        let raw = self.initial_delay_ms.saturating_mul(1u64 << shift);
        Some(raw.min(self.max_delay_ms))
    }
}

/// Lifecycle state governing whether reconnects and active streaming are permitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamLifecycle {
    /// App is foregrounded; connections and retries run normally.
    Active,
    /// App is backgrounded; active sockets close cleanly and retries pause until [`StreamLifecycle::Active`].
    Paused,
}

/// Non-blocking reconnecting WebSocket client with auth headers, outbound buffering, and
/// lifecycle pause/resume hooks.
pub struct ReconnectingWebSocket {
    url: String,
    headers: Vec<(String, String)>,
    policy: ReconnectPolicy,
    lifecycle: StreamLifecycle,
    socket: Option<WebSocket>,
    /// Messages not yet accepted by an open socket.
    pending_outbound: VecDeque<Message>,
    /// The current socket has not been seen open yet, so `attempt` and `pending_outbound` still
    /// count it as a try that may fail.
    awaiting_open: bool,
    attempt: u32,
    next_backoff_ms: Option<u64>,
}

impl ReconnectingWebSocket {
    /// Creates a new reconnecting WebSocket client targeting `url`.
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            headers: Vec::new(),
            policy: ReconnectPolicy::default(),
            lifecycle: StreamLifecycle::Active,
            socket: None,
            pending_outbound: VecDeque::new(),
            awaiting_open: false,
            attempt: 0,
            next_backoff_ms: None,
        }
    }

    /// Adds a header (such as `Authorization: Bearer <token>`) to every opening handshake.
    /// [`Self::connect`] fails on a transport that cannot send headers.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Overrides the default [`ReconnectPolicy`].
    #[must_use]
    pub const fn with_policy(mut self, policy: ReconnectPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Returns the configured headers.
    #[must_use]
    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    /// Returns the current lifecycle state.
    #[must_use]
    pub const fn lifecycle(&self) -> StreamLifecycle {
        self.lifecycle
    }

    /// Returns whether the socket finished its handshake and is still open.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.socket.as_ref().is_some_and(WebSocket::is_open)
    }

    /// Whether the current socket opened since [`Self::settle`] last ran.
    fn newly_opened(&self) -> bool {
        self.awaiting_open && self.socket.as_ref().is_some_and(WebSocket::has_opened)
    }

    /// Once the socket has opened, the buffered messages are sent and the backoff starts over.
    fn settle(&mut self) {
        if self.newly_opened() {
            self.pending_outbound.clear();
            self.attempt = 0;
            self.awaiting_open = false;
        }
    }

    /// Returns the consecutive reconnect attempt counter (`0` when connected).
    #[must_use]
    pub fn attempt(&self) -> u32 {
        if self.newly_opened() { 0 } else { self.attempt }
    }

    /// Returns the next scheduled backoff delay in milliseconds, if reconnecting.
    #[must_use]
    pub const fn next_backoff_ms(&self) -> Option<u64> {
        self.next_backoff_ms
    }

    /// Starts opening (or reopening) the underlying WebSocket. `Ok` means the attempt started: a
    /// server that cannot be reached ends the socket, after which [`Self::record_disconnect`]
    /// gives the next delay. Buffered messages go out when the socket opens, and stay buffered
    /// for the next attempt if it does not. An `Err` has already been recorded as a disconnect.
    pub fn connect(&mut self) -> Result<(), NetError> {
        if self.lifecycle == StreamLifecycle::Paused {
            return Err(NetError::Cancelled);
        }
        self.settle();
        self.socket = None;
        self.awaiting_open = false;
        match ws::connect_with_headers(&self.url, &self.headers) {
            Ok(sock) => {
                // The transport holds these until the handshake finishes; `settle` forgets them then.
                for message in &self.pending_outbound {
                    sock.send(message.clone());
                }
                self.socket = Some(sock);
                self.awaiting_open = true;
                self.next_backoff_ms = None;
                Ok(())
            }
            Err(err) => {
                self.record_disconnect();
                Err(err)
            }
        }
    }

    /// Sends text immediately if connected, or queues it to flush automatically upon reconnect.
    pub fn send_text(&mut self, text: impl Into<String>) {
        self.settle();
        let message = Message::Text(text.into());
        match &self.socket {
            Some(sock) if self.awaiting_open => {
                sock.send(message.clone());
                self.pending_outbound.push_back(message);
            }
            Some(sock) if sock.is_open() => sock.send(message),
            _ => self.pending_outbound.push_back(message),
        }
    }

    /// Number of outbound messages buffered until a socket opens.
    #[must_use]
    pub fn buffered_outbound_len(&self) -> usize {
        if self.newly_opened() {
            0
        } else {
            self.pending_outbound.len()
        }
    }

    /// Records a transport drop, closes the dead socket, and computes the next backoff delay.
    pub fn record_disconnect(&mut self) -> Option<u64> {
        self.settle();
        self.socket = None;
        self.awaiting_open = false;
        if self.lifecycle == StreamLifecycle::Paused {
            self.next_backoff_ms = None;
            return None;
        }
        self.attempt = self.attempt.saturating_add(1);
        self.next_backoff_ms = self.policy.delay_for_attempt(self.attempt);
        self.next_backoff_ms
    }

    /// Pauses the connection when the app enters the background.
    pub fn pause(&mut self) {
        self.settle();
        self.lifecycle = StreamLifecycle::Paused;
        self.socket = None;
        self.awaiting_open = false;
        self.next_backoff_ms = None;
    }

    /// Resumes from background, resetting backoff so the next [`Self::connect`] runs immediately.
    pub fn resume(&mut self) {
        self.lifecycle = StreamLifecycle::Active;
        self.attempt = 0;
        self.next_backoff_ms = Some(0);
    }

    /// Mutable access to the open [`WebSocket`] for awaiting [`WebSocket::next`].
    pub fn socket_mut(&mut self) -> Option<&mut WebSocket> {
        self.socket.as_mut()
    }
}

/// Reconnecting Server-Sent Events client preserving auth headers and `Last-Event-ID` across
/// reconnects with lifecycle pause/resume hooks.
pub struct ReconnectingSse {
    base_request: Request,
    policy: ReconnectPolicy,
    lifecycle: StreamLifecycle,
    stream: Option<SseStream>,
    last_event_id: Option<String>,
    attempt: u32,
    next_backoff_ms: Option<u64>,
}

impl ReconnectingSse {
    /// Creates a new reconnecting SSE client from `request` (preserving all auth headers).
    #[must_use]
    pub fn new(request: Request) -> Self {
        Self {
            base_request: request,
            policy: ReconnectPolicy::default(),
            lifecycle: StreamLifecycle::Active,
            stream: None,
            last_event_id: None,
            attempt: 0,
            next_backoff_ms: None,
        }
    }

    /// Overrides the reconnect policy.
    #[must_use]
    pub const fn with_policy(mut self, policy: ReconnectPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Returns the most recently observed SSE `id:` field, sent as `Last-Event-ID` on reconnect.
    #[must_use]
    pub fn last_event_id(&self) -> Option<&str> {
        self.last_event_id.as_deref()
    }

    /// Builds the next HTTP request including all auth headers and `Last-Event-ID` if known.
    #[must_use]
    pub fn next_request(&self) -> Request {
        let mut req = self.base_request.clone();
        if let Some(id) = &self.last_event_id {
            req = req.header("Last-Event-ID", id.clone());
        }
        req
    }

    /// Opens (or reopens) the SSE stream immediately.
    pub fn connect(&mut self) -> Result<(), NetError> {
        if self.lifecycle == StreamLifecycle::Paused {
            return Err(NetError::Cancelled);
        }
        let req = self.next_request();
        self.settle();
        self.stream = Some(sse::sse(req));
        self.next_backoff_ms = None;
        Ok(())
    }

    /// Starts the backoff over once the server has really sent event-stream content.
    fn settle(&mut self) {
        if self.stream.as_ref().is_some_and(SseStream::has_opened) {
            self.attempt = 0;
        }
    }

    /// Records an inbound [`SseEvent`] so `Last-Event-ID` stays up to date across reconnects.
    pub fn note_event(&mut self, event: &SseEvent) {
        if let Some(id) = &event.id {
            self.last_event_id = Some(id.clone());
        }
    }

    /// Records a stream drop and returns the next exponential backoff delay.
    pub fn record_disconnect(&mut self) -> Option<u64> {
        self.settle();
        self.stream = None;
        if self.lifecycle == StreamLifecycle::Paused {
            self.next_backoff_ms = None;
            return None;
        }
        self.attempt = self.attempt.saturating_add(1);
        self.next_backoff_ms = self.policy.delay_for_attempt(self.attempt);
        self.next_backoff_ms
    }

    /// Pauses streaming when the app enters the background.
    pub fn pause(&mut self) {
        self.lifecycle = StreamLifecycle::Paused;
        self.stream = None;
        self.next_backoff_ms = None;
    }

    /// Resumes streaming when the app returns to the foreground.
    pub fn resume(&mut self) {
        self.lifecycle = StreamLifecycle::Active;
        self.attempt = 0;
        self.next_backoff_ms = Some(0);
    }

    /// Mutable access to the active [`SseStream`], if connected.
    pub fn stream_mut(&mut self) -> Option<&mut SseStream> {
        self.stream.as_mut()
    }

    /// Returns the next backoff delay in milliseconds, if waiting to reconnect.
    #[must_use]
    pub const fn next_backoff_ms(&self) -> Option<u64> {
        self.next_backoff_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exponential_backoff_caps_and_honors_max_attempts() {
        let policy = ReconnectPolicy {
            initial_delay_ms: 500,
            max_delay_ms: 4_000,
            max_attempts: Some(5),
        };
        assert_eq!(policy.delay_for_attempt(1), Some(500));
        assert_eq!(policy.delay_for_attempt(2), Some(1_000));
        assert_eq!(policy.delay_for_attempt(3), Some(2_000));
        assert_eq!(policy.delay_for_attempt(4), Some(4_000));
        assert_eq!(policy.delay_for_attempt(5), Some(4_000));
        assert_eq!(policy.delay_for_attempt(6), None);
    }

    #[test]
    fn websocket_buffers_outbound_and_pauses_on_lifecycle() {
        let mut client = ReconnectingWebSocket::new("ws://127.0.0.1:9999/ws")
            .header("Authorization", "Bearer tok_123");
        assert_eq!(client.headers().len(), 1);
        client.send_text("hello");
        assert_eq!(client.buffered_outbound_len(), 1);
        assert_eq!(client.record_disconnect(), Some(500));
        assert_eq!(client.record_disconnect(), Some(1_000));

        client.pause();
        assert_eq!(client.lifecycle(), StreamLifecycle::Paused);
        assert_eq!(client.record_disconnect(), None);
        assert!(matches!(client.connect(), Err(NetError::Cancelled)));

        client.resume();
        assert_eq!(client.lifecycle(), StreamLifecycle::Active);
        assert_eq!(client.attempt(), 0);
        assert_eq!(client.next_backoff_ms(), Some(0));
    }

    #[test]
    fn sse_preserves_auth_headers_and_last_event_id() {
        let req = Request::get("http://127.0.0.1:8787/events")
            .header("Authorization", "Bearer secret");
        let mut sse = ReconnectingSse::new(req);
        sse.note_event(&SseEvent {
            event: "reload".into(),
            data: "hash".into(),
            id: Some("evt-42".into()),
        });
        let next = sse.next_request();
        assert!(next.headers.iter().any(|(k, v)| k == "Authorization" && v == "Bearer secret"));
        assert!(next.headers.iter().any(|(k, v)| k == "Last-Event-ID" && v == "evt-42"));
        assert_eq!(sse.record_disconnect(), Some(500));
        sse.pause();
        assert_eq!(sse.record_disconnect(), None);
    }
}
