//! WebSockets over the platform transport (`URLSessionWebSocketTask` on iOS).

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};

use crate::{NetError, transport};

/// A message. Its `Debug` says how much was sent and not what.
#[derive(Clone, PartialEq, Eq)]
pub enum Message {
    /// UTF-8 text.
    Text(String),
    /// Binary.
    Binary(Vec<u8>),
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => write!(f, "Text({} bytes)", text.len()),
            Self::Binary(bytes) => write!(f, "Binary({} bytes)", bytes.len()),
        }
    }
}

/// What a transport reports about an open socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SocketEvent {
    /// The handshake succeeded. Sent once, before any message, by [`crate::Transport::open_websocket`].
    Opened,
    /// A message arrived.
    Message(Message),
    /// The socket closed (with an error, if it failed).
    Closed(Option<String>),
}

/// Called by a transport, on any thread, for each socket event.
pub type EventSink = Box<dyn FnMut(SocketEvent) + Send>;

/// A transport's open socket.
pub trait Socket: Send {
    /// Sends a message; one sent before the handshake finishes waits for it.
    fn send(&self, message: Message);
    /// Closes the socket.
    fn close(&self);
}

struct State {
    inbox: VecDeque<SocketEvent>,
    opened: bool,
    closed: bool,
    waker: Option<Waker>,
}

/// An open WebSocket; closed when dropped.
pub struct WebSocket {
    socket: Box<dyn Socket>,
    state: Arc<Mutex<State>>,
}

/// Connects to `url` (`wss://` / `ws://`).
///
/// # Errors
/// When the transport has no WebSocket support or the URL is rejected.
pub fn connect(url: &str) -> Result<WebSocket, NetError> {
    let state = new_state();
    let socket = transport().websocket(url, sink(&state))?;
    Ok(WebSocket { socket, state })
}

/// [`connect`] with extra handshake `headers`, on a transport that reports [`SocketEvent::Opened`].
pub(crate) fn connect_with_headers(
    url: &str,
    headers: &[(String, String)],
) -> Result<WebSocket, NetError> {
    crate::host::check_headers(headers)?;
    let state = new_state();
    let socket = transport().open_websocket(url, headers, sink(&state))?;
    Ok(WebSocket { socket, state })
}

fn new_state() -> Arc<Mutex<State>> {
    Arc::new(Mutex::new(State {
        inbox: VecDeque::new(),
        opened: false,
        closed: false,
        waker: None,
    }))
}

fn sink(state: &Arc<Mutex<State>>) -> EventSink {
    let state = Arc::clone(state);
    Box::new(move |event| {
        let mut s = state.lock().unwrap_or_else(PoisonError::into_inner);
        match event {
            SocketEvent::Opened => {
                s.opened = true;
                return;
            }
            SocketEvent::Message(_) => s.opened = true,
            SocketEvent::Closed(_) => s.closed = true,
        }
        s.inbox.push_back(event);
        if let Some(w) = s.waker.take() {
            w.wake();
        }
    })
}

impl WebSocket {
    /// Whether the handshake ever succeeded, even if the socket has closed since.
    pub(crate) fn has_opened(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .opened
    }

    /// Whether the handshake succeeded and the socket has not closed.
    pub(crate) fn is_open(&self) -> bool {
        let s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        s.opened && !s.closed
    }

    /// Sends a message.
    pub(crate) fn send(&self, message: Message) {
        self.socket.send(message);
    }

    /// Sends a text message.
    pub fn send_text(&self, text: impl Into<String>) {
        self.socket.send(Message::Text(text.into()));
    }

    /// Sends a binary message.
    pub fn send_binary(&self, bytes: impl Into<Vec<u8>>) {
        self.socket.send(Message::Binary(bytes.into()));
    }

    /// The next message; `None` once the socket closed cleanly.
    // `stream.next().await`, as with `StreamExt::next`; an `Iterator` would block the UI thread.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> NextMessage<'_> {
        NextMessage { socket: self }
    }
}

impl Drop for WebSocket {
    fn drop(&mut self) {
        self.socket.close();
    }
}

/// Future of [`WebSocket::next`].
pub struct NextMessage<'a> {
    socket: &'a mut WebSocket,
}

impl Future for NextMessage<'_> {
    type Output = Option<Result<Message, NetError>>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut s = self.socket.state.lock().unwrap_or_else(PoisonError::into_inner);
        match s.inbox.pop_front() {
            Some(SocketEvent::Message(m)) => Poll::Ready(Some(Ok(m))),
            Some(SocketEvent::Closed(None)) => Poll::Ready(None),
            Some(SocketEvent::Closed(Some(e))) => Poll::Ready(Some(Err(NetError::Transport(e)))),
            // `Opened` is recorded in the state, never queued.
            Some(SocketEvent::Opened) | None => {
                s.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_in_a_log_has_its_length_and_not_its_content() {
        let messages = [Message::Text("s3cret".into()), Message::Binary(b"s3cret".to_vec())];
        assert_eq!(format!("{messages:?}"), "[Text(6 bytes), Binary(6 bytes)]");
        for message in messages {
            let event = SocketEvent::Message(message);
            let shown = format!("{event:?} {event:#?}");
            assert!(!shown.contains("s3cret") && !shown.contains("115"), "{shown}");
            assert!(shown.contains("6 bytes"), "{shown}");
        }
    }
}
