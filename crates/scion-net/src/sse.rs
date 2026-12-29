//! Server-Sent Events (`text/event-stream`): an incremental parser and an `async` stream.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};

use crate::{NetError, Request, transport};

/// One event. Its `Debug` has the name and how much came with it, not what: a stream carries answers and tokens.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SseEvent {
    /// `event:` name (`"message"` when absent).
    pub event: String,
    /// `data:` lines joined with `\n`.
    pub data: String,
    /// `id:`, if sent.
    pub id: Option<String>,
}

impl std::fmt::Debug for SseEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SseEvent")
            .field("event", &self.event)
            .field("data_len", &self.data.len())
            .field("id_len", &self.id.as_ref().map(String::len))
            .finish()
    }
}

/// Incremental `text/event-stream` parser (WHATWG HTML 9.2.6). Like [`SseEvent`], its `Debug` shows lengths.
#[derive(Default)]
pub struct SseParser {
    /// Bytes of the unfinished last line; decoded per line, so a character split across chunks
    /// stays whole.
    buffer: Vec<u8>,
    event: String,
    data: Vec<String>,
    id: Option<String>,
    /// Whether a comment or a known field arrived: the server really speaks SSE.
    opened: bool,
}

impl std::fmt::Debug for SseParser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SseParser")
            .field("buffer_len", &self.buffer.len())
            .field("data_len", &self.data.iter().map(String::len).sum::<usize>())
            .field("opened", &self.opened)
            .finish_non_exhaustive()
    }
}

impl SseParser {
    /// Feeds bytes; returns every event they completed.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        self.buffer.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(end) = self.buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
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
                self.opened = true;
                continue;
            }
            let (field, value) = line.split_once(':').map_or((line, ""), |(f, v)| (f, v.strip_prefix(' ').unwrap_or(v)));
            match field {
                "event" => self.event = value.to_string(),
                "data" => self.data.push(value.to_string()),
                "id" => self.id = Some(value.to_string()),
                "retry" => {}
                _ => continue,
            }
            self.opened = true;
        }
        out
    }
}

struct State {
    events: VecDeque<SseEvent>,
    opened: bool,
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
    let state = Arc::new(Mutex::new(State {
        events: VecDeque::new(),
        opened: false,
        finished: None,
        waker: None,
    }));
    let (chunks, done) = (Arc::clone(&state), Arc::clone(&state));
    let mut parser = SseParser::default();
    let cancel = transport().start(
        request.header("Accept", "text/event-stream"),
        Some(Box::new(move |bytes| {
            let events = parser.feed(bytes);
            let mut s = chunks.lock().unwrap_or_else(PoisonError::into_inner);
            s.events.extend(events);
            s.opened = parser.opened;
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
    /// Whether the server has sent any event-stream content.
    pub(crate) fn has_opened(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .opened
    }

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

    /// What a log line shows of a stream: that it moved, and nothing that was in it.
    #[test]
    fn an_event_in_a_log_has_its_length_and_not_its_content() {
        let mut parser = SseParser::default();
        let events = parser.feed(b"event: token\nid: s3cret-7\ndata: s3cret answer\n\ndata: s3cret half\nda");
        let shown = format!("{events:?} {events:#?} {parser:?} {parser:#?}");
        assert!(!shown.contains("s3cret") && !shown.contains("answer") && !shown.contains("half"), "{shown}");
        // `Debug` prints bytes as numbers.
        let mut half = SseParser::default();
        assert!(half.feed(b"data: s3cret").is_empty());
        assert!(!format!("{half:?}").contains("100, 97, 116, 97"), "{half:?}");
        assert_eq!(format!("{:?}", events[0]), r#"SseEvent { event: "token", data_len: 13, id_len: Some(8) }"#);
    }

    #[test]
    fn a_character_split_across_chunks_stays_whole() {
        let stream = "data: café 🎉\n\n".as_bytes();
        for split in 0..=stream.len() {
            let mut p = SseParser::default();
            let mut events = p.feed(&stream[..split]);
            events.extend(p.feed(&stream[split..]));
            assert_eq!(
                events,
                vec![SseEvent {
                    event: "message".into(),
                    data: "café 🎉".into(),
                    id: None
                }],
                "split at byte {split}"
            );
        }
    }
}
