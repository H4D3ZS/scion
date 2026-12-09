//! WebSockets over the platform transport (`URLSessionWebSocketTask` on iOS).

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};

use crate::{NetError, transport};

/// A message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// UTF-8 text.
    Text(String),
    /// Binary.
    Binary(Vec<u8>),
}

/// What a transport reports about an open socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SocketEvent {
    /// A message arrived.
    Message(Message),
    /// The socket closed (with an error, if it failed).
    Closed(Option<String>),
}

/// Called by a transport, on any thread, for each socket event.
pub type EventSink = Box<dyn FnMut(SocketEvent) + Send>;

/// A transport's open socket.
pub trait Socket: Send {
    /// Sends a message.
    fn send(&self, message: Message);
    /// Closes the socket.
    fn close(&self);
}

struct State {
    inbox: VecDeque<SocketEvent>,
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
    let state = Arc::new(Mutex::new(State { inbox: VecDeque::new(), waker: None }));
    let sink = Arc::clone(&state);
    let socket = transport().websocket(
        url,
        Box::new(move |event| {
            let mut s = sink.lock().unwrap_or_else(PoisonError::into_inner);
            s.inbox.push_back(event);
            if let Some(w) = s.waker.take() {
                w.wake();
            }
        }),
    )?;
    Ok(WebSocket { socket, state })
}

impl WebSocket {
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
            None => {
                s.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}
