//! Server-Sent Events (`text/event-stream`): an incremental parser and an `async` stream.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};

use crate::{NetError, Request, transport};

/// One event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SseEvent {
    /// `event:` name (`"message"` when absent).
    pub event: String,
    /// `data:` lines joined with `\n`.
    pub data: String,
    /// `id:`, if sent.
    pub id: Option<String>,
}

/// Incremental `text/event-stream` parser (WHATWG HTML 9.2.6).
#[derive(Debug, Default)]
pub struct SseParser {
    buffer: String,
    event: String,
    data: Vec<String>,
    id: Option<String>,
}

impl SseParser {
    /// Feeds bytes; returns every event they completed.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        self.buffer.push_str(&String::from_utf8_lossy(bytes));
        let mut out = Vec::new();
        while let Some(end) = self.buffer.find('\n') {
            let line: String = self.buffer.drain(..=end).collect();
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                if !self.data.is_empty() {
                    out.push(SseEvent {
                        event: if self.event.is_empty() { "message".into() } else { std::mem::take(&mut self.event) },
                        data: std::mem::take(&mut self.data).join("\n"),
                        id: self.id.clone(),
                    });
                }
                self.event.clear();
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            let (field, value) = line.split_once(':').map_or((line, ""), |(f, v)| (f, v.strip_prefix(' ').unwrap_or(v)));
            match field {
                "event" => self.event = value.to_string(),
                "data" => self.data.push(value.to_string()),
                "id" => self.id = Some(value.to_string()),
                _ => {}
            }
        }
        out
    }
}

struct State {
    events: VecDeque<SseEvent>,
    finished: Option<Result<(), NetError>>,
    waker: Option<Waker>,
}

/// A live event stream; `next().await` yields events until the server closes it. Dropping it
/// cancels the request.
pub struct SseStream {
    state: Arc<Mutex<State>>,
    cancel: Option<Box<dyn FnOnce() + Send>>,
}

/// Opens `request` as an event stream (`Accept: text/event-stream` is added).
pub fn sse(request: Request) -> SseStream {
    let state = Arc::new(Mutex::new(State { events: VecDeque::new(), finished: None, waker: None }));
    let (chunks, done) = (Arc::clone(&state), Arc::clone(&state));
    let mut parser = SseParser::default();
    let cancel = transport().start(
        request.header("Accept", "text/event-stream"),
        Some(Box::new(move |bytes| {
            let events = parser.feed(bytes);
            let mut s = chunks.lock().unwrap_or_else(PoisonError::into_inner);
            s.events.extend(events);
            if let Some(w) = s.waker.take() {
                w.wake();
            }
        })),
        Box::new(move |result| {
            let mut s = done.lock().unwrap_or_else(PoisonError::into_inner);
            s.finished = Some(result.map(|_| ()));
            if let Some(w) = s.waker.take() {
                w.wake();
            }
        }),
    );
    SseStream { state, cancel: Some(cancel) }
}

impl SseStream {
    /// The next event; `None` once the stream ended cleanly, `Some(Err)` on failure.
    // `stream.next().await`, as with `StreamExt::next`; an `Iterator` would block the UI thread.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Next<'_> {
        Next { stream: self }
    }
}

impl Drop for SseStream {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel();
        }
    }
}

/// Future of [`SseStream::next`].
pub struct Next<'a> {
    stream: &'a mut SseStream,
}

impl Future for Next<'_> {
    type Output = Option<Result<SseEvent, NetError>>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut s = self.stream.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(event) = s.events.pop_front() {
            return Poll::Ready(Some(Ok(event)));
        }
        match s.finished.take() {
            Some(Ok(())) => Poll::Ready(None),
            Some(Err(e)) => Poll::Ready(Some(Err(e))),
            None => {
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
    fn parses_split_chunks_comments_names_and_multiline_data() {
        let mut p = SseParser::default();
        assert!(p.feed(b": hello\nevent: price\nda").is_empty());
        let events = p.feed(b"ta: 1\ndata: 2\nid: 7\n\ndata: plain\r\n\r\n");
        assert_eq!(events, vec![
            SseEvent { event: "price".into(), data: "1\n2".into(), id: Some("7".into()) },
            SseEvent { event: "message".into(), data: "plain".into(), id: Some("7".into()) },
        ]);
    }
}
