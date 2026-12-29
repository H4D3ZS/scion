//! The byte bridge that lets a sandboxed OTA guest (`wasm32`, run by `wasmi`) use the host app's
//! transport, so guest and native builds run the same `fetch` / `sse` / `ws` code.
//!
//! - Guest: [`BridgeTransport`] encodes each request as a [`Command`] and hands the bytes to the
//!   host (the `scion_host::host_net` import); the host's answers come back through [`deliver`].
//! - Host: [`HostBridge`] runs commands on the registered platform [`Transport`] (`NSURLSession`,
//!   the Android bridge) and queues [`Delivery`]s, which the host passes to the guest on its next
//!   flush.
//!
//! The encoding is little-endian with `u32`-length-prefixed strings and byte strings.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use scion_core::secrets::public_url;

use crate::ws::{EventSink, Message, Socket, SocketEvent};
use crate::{ChunkSink, Done, Method, NetError, Request, Response, Transport, header_names};

/// A guest-to-host instruction. Its `Debug` leaves out what may be secret, as that of [`Request`] does.
#[derive(Clone, PartialEq)]
pub enum Command {
    /// Start `request`; stream its body as chunks when `stream`.
    Start {
        /// Request id, chosen by the guest.
        id: u64,
        /// Deliver the body as [`Delivery::Chunk`]s.
        stream: bool,
        /// The request.
        request: Request,
    },
    /// Cancel request `id`.
    Cancel {
        /// Request id.
        id: u64,
    },
    /// Open a WebSocket. The host never reports [`SocketEvent::Opened`] for it: guests built
    /// before that event existed cannot decode it.
    WsOpen {
        /// Socket id, chosen by the guest.
        id: u64,
        /// `wss://` or `ws://` URL.
        url: String,
    },
    /// Open a WebSocket with handshake headers; the host reports [`SocketEvent::Opened`].
    WsOpenWithHeaders {
        /// Socket id, chosen by the guest.
        id: u64,
        /// `wss://` or `ws://` URL.
        url: String,
        /// Header pairs, in order.
        headers: Vec<(String, String)>,
    },
    /// Send on socket `id`.
    WsSend {
        /// Socket id.
        id: u64,
        /// The message.
        message: Message,
    },
    /// Close socket `id`.
    WsClose {
        /// Socket id.
        id: u64,
    },
}

/// A host-to-guest result. Its `Debug` says how much arrived and not what.
#[derive(Clone, PartialEq)]
pub enum Delivery {
    /// Streamed body bytes of request `id`.
    Chunk {
        /// Request id.
        id: u64,
        /// The bytes.
        bytes: Vec<u8>,
    },
    /// Request `id` finished.
    Done {
        /// Request id.
        id: u64,
        /// Its result.
        result: Result<Response, NetError>,
    },
    /// Something happened on socket `id`.
    Socket {
        /// Socket id.
        id: u64,
        /// What happened.
        event: SocketEvent,
    },
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Start { id, stream, request } => {
                f.debug_struct("Start").field("id", id).field("stream", stream).field("request", request).finish()
            }
            Self::Cancel { id } => f.debug_struct("Cancel").field("id", id).finish(),
            Self::WsOpen { id, url } => {
                f.debug_struct("WsOpen").field("id", id).field("url", &public_url(url)).finish()
            }
            Self::WsOpenWithHeaders { id, url, headers } => f
                .debug_struct("WsOpenWithHeaders")
                .field("id", id)
                .field("url", &public_url(url))
                .field("headers", &header_names(headers))
                .finish(),
            Self::WsSend { id, message } => {
                f.debug_struct("WsSend").field("id", id).field("message", message).finish()
            }
            Self::WsClose { id } => f.debug_struct("WsClose").field("id", id).finish(),
        }
    }
}

impl std::fmt::Debug for Delivery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Chunk { id, bytes } => {
                f.debug_struct("Chunk").field("id", id).field("bytes_len", &bytes.len()).finish()
            }
            Self::Done { id, result } => f.debug_struct("Done").field("id", id).field("result", result).finish(),
            Self::Socket { id, event: SocketEvent::Message(message) } => {
                f.debug_struct("Socket").field("id", id).field("message", message).finish()
            }
            Self::Socket { id, event } => f.debug_struct("Socket").field("id", id).field("event", event).finish(),
        }
    }
}

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.0.extend_from_slice(&u32::try_from(b.len()).unwrap_or(u32::MAX).to_le_bytes());
        self.0.extend_from_slice(b);
    }
    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    fn headers(&mut self, headers: &[(String, String)]) {
        self.u64(headers.len() as u64);
        for (n, v) in headers {
            self.str(n);
            self.str(v);
        }
    }
    fn error(&mut self, e: &NetError) {
        let (tag, msg) = match e {
            NetError::Unsupported(m) => (0, m.as_str()),
            NetError::Transport(m) => (1, m.as_str()),
            NetError::Timeout => (2, ""),
            NetError::Cancelled => (3, ""),
            NetError::Decode(m) => (4, m.as_str()),
            NetError::Unreachable(m) => (5, m.as_str()),
        };
        self.u8(tag);
        self.str(msg);
    }
}

struct Reader<'a>(&'a [u8]);

fn malformed() -> NetError {
    NetError::Decode("malformed bridge message".into())
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], NetError> {
        if self.0.len() < n {
            return Err(malformed());
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }
    fn u8(&mut self) -> Result<u8, NetError> {
        Ok(self.take(1)?[0])
    }
    fn u64(&mut self) -> Result<u64, NetError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().map_err(|_| malformed())?))
    }
    fn bytes(&mut self) -> Result<Vec<u8>, NetError> {
        let len = u32::from_le_bytes(self.take(4)?.try_into().map_err(|_| malformed())?);
        Ok(self.take(len as usize)?.to_vec())
    }
    fn str(&mut self) -> Result<String, NetError> {
        String::from_utf8(self.bytes()?).map_err(|_| malformed())
    }
    fn headers(&mut self) -> Result<Vec<(String, String)>, NetError> {
        let n = self.u64()?;
        // Every header costs at least 8 bytes, so a bogus count fails before it allocates.
        if n > self.0.len() as u64 / 8 {
            return Err(malformed());
        }
        (0..n).map(|_| Ok((self.str()?, self.str()?))).collect()
    }
    fn error(&mut self) -> Result<NetError, NetError> {
        let tag = self.u8()?;
        let msg = self.str()?;
        Ok(match tag {
            0 => NetError::Unsupported(msg),
            1 => NetError::Transport(msg),
            2 => NetError::Timeout,
            3 => NetError::Cancelled,
            4 => NetError::Decode(msg),
            5 => NetError::Unreachable(msg),
            _ => return Err(malformed()),
        })
    }
    fn message(&mut self) -> Result<Message, NetError> {
        match self.u8()? {
            0 => Ok(Message::Text(self.str()?)),
            1 => Ok(Message::Binary(self.bytes()?)),
            _ => Err(malformed()),
        }
    }
}

fn write_message(w: &mut Writer, m: &Message) {
    match m {
        Message::Text(t) => {
            w.u8(0);
            w.str(t);
        }
        Message::Binary(b) => {
            w.u8(1);
            w.bytes(b);
        }
    }
}

const METHODS: [Method; 5] = [Method::Get, Method::Post, Method::Put, Method::Patch, Method::Delete];

impl Command {
    /// Encodes the command.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        match self {
            Self::Start { id, stream, request } => {
                w.u8(1);
                w.u64(*id);
                w.u8(u8::from(*stream));
                w.u8(METHODS.iter().position(|m| *m == request.method).unwrap_or(0) as u8);
                w.str(&request.url);
                w.headers(&request.headers);
                w.bytes(&request.body);
                w.u64(u64::try_from(request.timeout.as_millis()).unwrap_or(u64::MAX));
            }
            Self::Cancel { id } => {
                w.u8(2);
                w.u64(*id);
            }
            Self::WsOpen { id, url } => {
                w.u8(3);
                w.u64(*id);
                w.str(url);
            }
            Self::WsSend { id, message } => {
                w.u8(4);
                w.u64(*id);
                write_message(&mut w, message);
            }
            Self::WsClose { id } => {
                w.u8(5);
                w.u64(*id);
            }
            Self::WsOpenWithHeaders { id, url, headers } => {
                w.u8(6);
                w.u64(*id);
                w.str(url);
                w.headers(headers);
            }
        }
        w.0
    }

    /// Decodes a command.
    ///
    /// # Errors
    /// [`NetError::Decode`] on malformed input.
    pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
        let mut r = Reader(bytes);
        let tag = r.u8()?;
        let id = r.u64()?;
        Ok(match tag {
            1 => {
                let stream = r.u8()? != 0;
                let method = *METHODS.get(r.u8()? as usize).ok_or_else(malformed)?;
                let mut request = Request::new(method, r.str()?);
                request.headers = r.headers()?;
                request.body = r.bytes()?;
                request.timeout = Duration::from_millis(r.u64()?);
                Self::Start { id, stream, request }
            }
            2 => Self::Cancel { id },
            3 => Self::WsOpen { id, url: r.str()? },
            4 => Self::WsSend { id, message: r.message()? },
            5 => Self::WsClose { id },
            6 => Self::WsOpenWithHeaders {
                id,
                url: r.str()?,
                headers: r.headers()?,
            },
            _ => return Err(malformed()),
        })
    }
}

impl Delivery {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Chunk { id, bytes } => {
                w.u8(1);
                w.u64(*id);
                w.bytes(bytes);
            }
            Self::Done { id, result } => {
                w.u8(2);
                w.u64(*id);
                match result {
                    Ok(res) => {
                        w.u8(1);
                        w.u64(u64::from(res.status));
                        w.headers(&res.headers);
                        w.bytes(&res.body);
                    }
                    Err(e) => {
                        w.u8(0);
                        w.error(e);
                    }
                }
            }
            Self::Socket { id, event } => {
                w.u8(3);
                w.u64(*id);
                match event {
                    SocketEvent::Message(m) => {
                        w.u8(0);
                        write_message(w, m);
                    }
                    SocketEvent::Closed(None) => w.u8(1),
                    SocketEvent::Closed(Some(reason)) => {
                        w.u8(2);
                        w.str(reason);
                    }
                    SocketEvent::Opened => w.u8(3),
                }
            }
        }
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, NetError> {
        let tag = r.u8()?;
        let id = r.u64()?;
        Ok(match tag {
            1 => Self::Chunk { id, bytes: r.bytes()? },
            2 => {
                let result = if r.u8()? == 1 {
                    let status = u16::try_from(r.u64()?).map_err(|_| malformed())?;
                    Ok(Response { status, headers: r.headers()?, body: r.bytes()? })
                } else {
                    Err(r.error()?)
                };
                Self::Done { id, result }
            }
            3 => {
                let event = match r.u8()? {
                    0 => SocketEvent::Message(r.message()?),
                    1 => SocketEvent::Closed(None),
                    2 => SocketEvent::Closed(Some(r.str()?)),
                    3 => SocketEvent::Opened,
                    _ => return Err(malformed()),
                };
                Self::Socket { id, event }
            }
            _ => return Err(malformed()),
        })
    }

    /// Encodes a batch of deliveries.
    #[must_use]
    pub fn encode_batch(batch: &[Self]) -> Vec<u8> {
        let mut w = Writer::default();
        w.u64(batch.len() as u64);
        for d in batch {
            d.write(&mut w);
        }
        w.0
    }

    /// Decodes a batch of deliveries.
    ///
    /// # Errors
    /// [`NetError::Decode`] on malformed input.
    pub fn decode_batch(bytes: &[u8]) -> Result<Vec<Self>, NetError> {
        let mut r = Reader(bytes);
        let n = r.u64()?;
        if n > bytes.len() as u64 / 9 {
            return Err(malformed());
        }
        (0..n).map(|_| Self::read(&mut r)).collect()
    }
}

// ---------------------------------------------------------------------------------------------
// Guest side
// ---------------------------------------------------------------------------------------------

enum Route {
    Http { chunk: Option<ChunkSink>, done: Done },
    Socket(Option<EventSink>),
}

static ROUTES: Mutex<Option<HashMap<u64, Route>>> = Mutex::new(None);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn routes<R>(f: impl FnOnce(&mut HashMap<u64, Route>) -> R) -> R {
    f(ROUTES.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default())
}

type Send_ = Arc<dyn Fn(&[u8]) + Send + Sync>;

/// The guest's transport: every request becomes a [`Command`] handed to `send` (the host import).
#[derive(Clone)]
pub struct BridgeTransport {
    send: Send_,
}

impl BridgeTransport {
    /// A transport that passes encoded [`Command`]s to `send`.
    pub fn new(send: impl Fn(&[u8]) + Send + Sync + 'static) -> Self {
        Self { send: Arc::new(send) }
    }
}

impl std::fmt::Debug for BridgeTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BridgeTransport")
    }
}

impl Transport for BridgeTransport {
    fn start(&self, request: Request, on_chunk: Option<ChunkSink>, done: Done) -> Box<dyn FnOnce() + Send> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let stream = on_chunk.is_some();
        routes(|r| r.insert(id, Route::Http { chunk: on_chunk, done }));
        (self.send)(&Command::Start { id, stream, request }.encode());
        let send = Arc::clone(&self.send);
        Box::new(move || {
            if routes(|r| r.remove(&id)).is_some() {
                send(&Command::Cancel { id }.encode());
            }
        })
    }

    fn websocket(&self, url: &str, events: EventSink) -> Result<Box<dyn Socket>, NetError> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        routes(|r| r.insert(id, Route::Socket(Some(events))));
        (self.send)(&Command::WsOpen { id, url: url.to_string() }.encode());
        Ok(Box::new(BridgeSocket { id, send: Arc::clone(&self.send) }))
    }

    fn open_websocket(
        &self,
        url: &str,
        headers: &[(String, String)],
        events: EventSink,
    ) -> Result<Box<dyn Socket>, NetError> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        routes(|r| r.insert(id, Route::Socket(Some(events))));
        (self.send)(
            &Command::WsOpenWithHeaders {
                id,
                url: url.to_string(),
                headers: headers.to_vec(),
            }
            .encode(),
        );
        Ok(Box::new(BridgeSocket {
            id,
            send: Arc::clone(&self.send),
        }))
    }
}

struct BridgeSocket {
    id: u64,
    send: Send_,
}

impl Socket for BridgeSocket {
    fn send(&self, message: Message) {
        (self.send)(&Command::WsSend { id: self.id, message }.encode());
    }
    fn close(&self) {
        if routes(|r| r.remove(&self.id)).is_some() {
            (self.send)(&Command::WsClose { id: self.id }.encode());
        }
    }
}

/// Routes a batch of host [`Delivery`]s to the guest's pending requests and sockets; returns how
/// many were delivered (ones for cancelled requests are dropped).
///
/// # Errors
/// [`NetError::Decode`] on a malformed batch.
pub fn deliver(batch: &[u8]) -> Result<usize, NetError> {
    let mut delivered = 0;
    for d in Delivery::decode_batch(batch)? {
        // Sinks run outside the lock: they wake tasks, which may start or cancel requests.
        match d {
            Delivery::Chunk { id, bytes } => {
                let taken = routes(|r| match r.get_mut(&id) {
                    Some(Route::Http { chunk, .. }) => chunk.take(),
                    _ => None,
                });
                let Some(mut sink) = taken else { continue };
                sink(&bytes);
                routes(|r| {
                    if let Some(Route::Http { chunk, .. }) = r.get_mut(&id) {
                        *chunk = Some(sink);
                    }
                });
            }
            Delivery::Done { id, result } => {
                let Some(Route::Http { done, .. }) = routes(|r| r.remove(&id)) else { continue };
                done(result);
            }
            Delivery::Socket { id, event } => {
                let closed = matches!(event, SocketEvent::Closed(_));
                let taken = routes(|r| match r.get_mut(&id) {
                    Some(Route::Socket(sink)) => sink.take(),
                    _ => None,
                });
                let Some(mut sink) = taken else { continue };
                sink(event);
                routes(|r| {
                    if closed {
                        r.remove(&id);
                    } else if let Some(Route::Socket(slot)) = r.get_mut(&id) {
                        *slot = Some(sink);
                    }
                });
            }
        }
        delivered += 1;
    }
    Ok(delivered)
}

// ---------------------------------------------------------------------------------------------
// Host side
// ---------------------------------------------------------------------------------------------

type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Outbox {
    queue: Vec<Delivery>,
    wake: Option<Wake>,
}

/// Runs a guest's [`Command`]s on the platform transport and queues the results for it.
#[derive(Default)]
pub struct HostBridge {
    transport: Option<Arc<dyn Transport>>,
    outbox: Arc<Mutex<Outbox>>,
    requests: HashMap<u64, Box<dyn FnOnce() + Send>>,
    sockets: HashMap<u64, Box<dyn Socket>>,
}

impl std::fmt::Debug for HostBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostBridge").field("requests", &self.requests.len()).field("sockets", &self.sockets.len()).finish()
    }
}

fn push(outbox: &Arc<Mutex<Outbox>>, delivery: Delivery) {
    let wake = {
        let mut o = outbox.lock().unwrap_or_else(PoisonError::into_inner);
        o.queue.push(delivery);
        o.wake.clone()
    };
    if let Some(wake) = wake {
        wake();
    }
}

impl HostBridge {
    /// An idle bridge.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A bridge that runs commands on `transport` instead of [`crate::transport`].
    #[must_use]
    pub fn with_transport(transport: Arc<dyn Transport>) -> Self {
        let mut bridge = Self::default();
        bridge.transport = Some(transport);
        bridge
    }

    fn transport(&self) -> Arc<dyn Transport> {
        self.transport.clone().unwrap_or_else(crate::transport)
    }

    /// Called, on any thread, whenever a delivery is queued: the host wakes its main loop here.
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        self.outbox.lock().unwrap_or_else(PoisonError::into_inner).wake = Some(Arc::new(wake));
    }

    /// Runs one encoded [`Command`] on the platform transport.
    ///
    /// # Errors
    /// [`NetError::Decode`] when `bytes` is not a command.
    pub fn execute(&mut self, bytes: &[u8]) -> Result<(), NetError> {
        match Command::decode(bytes)? {
            Command::Start { id, stream, request } => {
                let on_chunk: Option<ChunkSink> = stream.then(|| {
                    let outbox = Arc::clone(&self.outbox);
                    Box::new(move |b: &[u8]| push(&outbox, Delivery::Chunk { id, bytes: b.to_vec() })) as ChunkSink
                });
                let outbox = Arc::clone(&self.outbox);
                let cancel = self.transport().start(request, on_chunk, Box::new(move |result| push(&outbox, Delivery::Done { id, result })));
                self.requests.insert(id, cancel);
            }
            Command::Cancel { id } => {
                if let Some(cancel) = self.requests.remove(&id) {
                    cancel();
                }
            }
            Command::WsOpen { id, url } => {
                let outbox = Arc::clone(&self.outbox);
                let sink: EventSink = Box::new(move |event| {
                    if event != SocketEvent::Opened {
                        push(&outbox, Delivery::Socket { id, event });
                    }
                });
                let socket = self.transport().websocket(&url, sink);
                self.keep_socket(id, socket);
            }
            Command::WsOpenWithHeaders { id, url, headers } => {
                let outbox = Arc::clone(&self.outbox);
                let sink: EventSink =
                    Box::new(move |event| push(&outbox, Delivery::Socket { id, event }));
                let socket = self.transport().open_websocket(&url, &headers, sink);
                self.keep_socket(id, socket);
            }
            Command::WsSend { id, message } => {
                if let Some(socket) = self.sockets.get(&id) {
                    socket.send(message);
                }
            }
            Command::WsClose { id } => {
                if let Some(socket) = self.sockets.remove(&id) {
                    socket.close();
                }
            }
        }
        Ok(())
    }

    fn keep_socket(&mut self, id: u64, socket: Result<Box<dyn Socket>, NetError>) {
        match socket {
            Ok(socket) => {
                self.sockets.insert(id, socket);
            }
            Err(e) => push(
                &self.outbox,
                Delivery::Socket {
                    id,
                    event: SocketEvent::Closed(Some(e.text())),
                },
            ),
        }
    }

    /// Takes queued deliveries, encoded, up to about `max_bytes` (at least one); `None` when
    /// there are none.
    pub fn take_deliveries(&mut self, max_bytes: usize) -> Option<Vec<u8>> {
        let batch = {
            let mut o = self.outbox.lock().unwrap_or_else(PoisonError::into_inner);
            let mut size = 0;
            let n = o
                .queue
                .iter()
                .take_while(|d| {
                    let first = size == 0;
                    size += match d {
                        Delivery::Chunk { bytes, .. } => bytes.len(),
                        Delivery::Done { result: Ok(r), .. } => r.body.len(),
                        _ => 0,
                    } + 64;
                    first || size <= max_bytes
                })
                .count();
            o.queue.drain(..n).collect::<Vec<_>>()
        };
        if batch.is_empty() {
            return None;
        }
        for d in &batch {
            match d {
                Delivery::Done { id, .. } => {
                    self.requests.remove(id);
                }
                Delivery::Socket { id, event: SocketEvent::Closed(_) } => {
                    self.sockets.remove(id);
                }
                _ => {}
            }
        }
        Some(Delivery::encode_batch(&batch))
    }

    /// Requests and sockets still open.
    #[must_use]
    pub fn open(&self) -> usize {
        self.requests.len() + self.sockets.len()
    }
}

impl Drop for HostBridge {
    fn drop(&mut self) {
        for (_, cancel) in self.requests.drain() {
            cancel();
        }
        for (_, socket) in self.sockets.drain() {
            socket.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_and_deliveries_round_trip() {
        let request = Request::patch("https://api.example.com/x").header("A", "1").body(b"hi".to_vec()).timeout(Duration::from_millis(1500));
        for c in [
            Command::Start { id: 7, stream: true, request },
            Command::Cancel { id: 7 },
            Command::WsOpen { id: 8, url: "wss://x/y".into() },
            Command::WsSend { id: 8, message: Message::Binary(vec![0, 1, 2]) },
            Command::WsSend { id: 8, message: Message::Text("hé".into()) },
            Command::WsClose { id: 8 },
            Command::WsOpenWithHeaders {
                id: 9,
                url: "wss://x/y".into(),
                headers: vec![("Authorization".into(), "Bearer t".into())],
            },
        ] {
            assert_eq!(Command::decode(&c.encode()).unwrap(), c);
        }
        let batch = vec![
            Delivery::Chunk {
                id: 1,
                bytes: b"data: 1\n\n".to_vec(),
            },
            Delivery::Done {
                id: 1,
                result: Ok(Response {
                    status: 204,
                    headers: vec![("a".into(), "b".into())],
                    body: vec![],
                }),
            },
            Delivery::Done {
                id: 2,
                result: Err(NetError::Timeout),
            },
            Delivery::Done {
                id: 3,
                result: Err(NetError::Transport("reset".into())),
            },
            Delivery::Done {
                id: 6,
                result: Err(NetError::Unreachable("refused".into())),
            },
            Delivery::Socket {
                id: 4,
                event: SocketEvent::Opened,
            },
            Delivery::Socket {
                id: 4,
                event: SocketEvent::Message(Message::Text("yo".into())),
            },
            Delivery::Socket {
                id: 4,
                event: SocketEvent::Closed(None),
            },
            Delivery::Socket {
                id: 5,
                event: SocketEvent::Closed(Some("1006".into())),
            },
        ];
        assert_eq!(Delivery::decode_batch(&Delivery::encode_batch(&batch)).unwrap(), batch);
    }

    #[test]
    fn a_message_of_the_bridge_in_a_log_has_no_secret_in_it() {
        let secret = || "s3cret".to_owned();
        let headers = || vec![("X-Session".to_owned(), secret())];
        let url = || "wss://ada:s3cret@x.example/y?ticket=s3cret".to_owned();
        let response = Response { status: 200, headers: headers(), body: secret().into_bytes() };
        let commands = [
            Command::Start { id: 1, stream: false, request: Request::get(url()).header("X-Session", "s3cret") },
            Command::WsOpen { id: 1, url: url() },
            Command::WsOpenWithHeaders { id: 1, url: url(), headers: headers() },
            Command::WsSend { id: 1, message: Message::Text(secret()) },
            Command::WsSend { id: 1, message: Message::Binary(secret().into_bytes()) },
        ];
        let deliveries = [
            Delivery::Chunk { id: 1, bytes: secret().into_bytes() },
            Delivery::Done { id: 1, result: Ok(response) },
            Delivery::Socket { id: 1, event: SocketEvent::Message(Message::Text(secret())) },
        ];
        let bytes = format!("{:?}", secret().as_bytes());
        for shown in commands.iter().map(|c| format!("{c:?}")).chain(deliveries.iter().map(|d| format!("{d:?}"))) {
            assert!(!shown.contains("s3cret") && !shown.contains(bytes.trim_matches(['[', ']'])), "{shown}");
        }
    }

    #[test]
    fn malformed_input_is_rejected_not_trusted() {
        assert!(Command::decode(&[]).is_err());
        assert!(Command::decode(&[9, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
        let mut huge = vec![1u8];
        huge.extend_from_slice(&1u64.to_le_bytes());
        huge.extend_from_slice(&[0, 0, 0xff, 0xff, 0xff, 0xff]);
        assert!(Command::decode(&huge).is_err());
        assert!(Delivery::decode_batch(&u64::MAX.to_le_bytes()).is_err());
    }
}
