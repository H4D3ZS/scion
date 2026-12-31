//! `scion::net` over `NSURLSession`: system TLS and trust evaluation, HTTP/2, HTTP/3 (negotiated
//! through Alt-Svc), the user's proxy / VPN settings, and `URLSessionWebSocketTask`.
//!
//! One session with a Rust data delegate serves every request. Its callbacks run on the
//! session's serial delegate queue; they fill the awaiting future and wake its task, whose waker
//! dispatches a flush onto the main queue. Nothing polls.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, define_class, msg_send};
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSString, NSURL, NSURLRequest, NSURLSession,
    NSURLSessionConfiguration, NSURLSessionDataDelegate, NSURLSessionDataTask,
    NSURLSessionDelegate, NSURLSessionTask, NSURLSessionTaskDelegate,
    NSURLSessionWebSocketCloseCode, NSURLSessionWebSocketDelegate, NSURLSessionWebSocketMessage,
    NSURLSessionWebSocketMessageType, NSURLSessionWebSocketTask,
};
use scion_core::secrets::public_url;
use scion_net::ws::{EventSink, Message, Socket, SocketEvent};
use scion_net::{ChunkSink, Done, NetError, Request, Response, Transport};

/// `NSURLErrorTimedOut`.
const URL_ERROR_TIMED_OUT: isize = -1001;
/// `NSURLErrorCancelled`.
const URL_ERROR_CANCELLED: isize = -999;
/// The errors that say that there was no connection: `CannotFindHost`, `CannotConnectToHost`, `DNSLookupFailed`,
/// `NotConnectedToInternet`, `InternationalRoamingOff`, `CallIsActive` and `DataNotAllowed`. Not
/// `NetworkConnectionLost` (-1005): there was one.
const URL_ERRORS_UNREACHED: [isize; 7] = [-1003, -1004, -1006, -1009, -1018, -1019, -1020];

struct Pending {
    chunk: Option<ChunkSink>,
    done: Option<Done>,
    body: Vec<u8>,
}

/// In-flight data tasks by `taskIdentifier`. Cancelling removes the entry first, so a cancelled
/// request never reports back.
static PENDING: Mutex<Option<HashMap<usize, Pending>>> = Mutex::new(None);

fn pending<R>(f: impl FnOnce(&mut HashMap<usize, Pending>) -> R) -> R {
    f(PENDING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default())
}

/// Whether a request still waits for its answer. A stream has none to wait for: it brings something as long as it is open.
#[cfg(scion_capture)]
pub(crate) fn is_waiting() -> bool {
    pending(|p| p.values().any(|request| request.chunk.is_none()))
}

/// Sockets whose opening is still to be reported, by `taskIdentifier`.
static OPENING: Mutex<Option<HashMap<usize, SharedSink>>> = Mutex::new(None);

fn opening<R>(f: impl FnOnce(&mut HashMap<usize, SharedSink>) -> R) -> R {
    f(OPENING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default())
}

/// Reports a socket opened by `open_websocket` as open, once.
fn opened(task: &NSURLSessionWebSocketTask) {
    let sink = opening(|o| o.remove(&task.taskIdentifier()));
    if let Some(sink) = sink {
        emit(&sink, SocketEvent::Opened);
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and this class adds no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "ScionNetDelegate"]
    struct ScionNetDelegate;

    unsafe impl NSObjectProtocol for ScionNetDelegate {}

    unsafe impl NSURLSessionDelegate for ScionNetDelegate {}

    unsafe impl NSURLSessionTaskDelegate for ScionNetDelegate {
        #[unsafe(method(URLSession:task:didCompleteWithError:))]
        fn did_complete(
            &self,
            _session: &NSURLSession,
            task: &NSURLSessionTask,
            error: Option<&NSError>,
        ) {
            // A socket that failed its handshake never opens.
            opening(|o| o.remove(&task.taskIdentifier()));
            complete(task, error);
        }
    }

    unsafe impl NSURLSessionWebSocketDelegate for ScionNetDelegate {
        #[unsafe(method(URLSession:webSocketTask:didOpenWithProtocol:))]
        fn did_open(
            &self,
            _session: &NSURLSession,
            task: &NSURLSessionWebSocketTask,
            _protocol: Option<&NSString>,
        ) {
            opened(task);
        }
    }

    unsafe impl NSURLSessionDataDelegate for ScionNetDelegate {
        #[unsafe(method(URLSession:dataTask:didReceiveData:))]
        fn did_receive_data(
            &self,
            _session: &NSURLSession,
            task: &NSURLSessionDataTask,
            data: &NSData,
        ) {
            received(task, data);
        }
    }
);

/// The one session of the app, for `scion::net` and for pictures. It keeps nothing: Apple's default one has a cookie store
/// and a disk cache for the whole app, so the requests of the next person would carry the cookies of the one before. A
/// server that wants a cookie sends it, and the app sends it back in a header.
pub(crate) fn session() -> &'static NSURLSession {
    static SESSION: OnceLock<Retained<NSURLSession>> = OnceLock::new();
    SESSION.get_or_init(|| {
        let config = NSURLSessionConfiguration::defaultSessionConfiguration();
        config.setHTTPCookieStorage(None);
        config.setHTTPShouldSetCookies(false);
        config.setURLCache(None);
        config.setURLCredentialStorage(None);
        let delegate: Retained<ScionNetDelegate> = {
            let this = ScionNetDelegate::alloc().set_ivars(());
            // SAFETY: plain `-[NSObject init]` on a freshly allocated instance.
            unsafe { msg_send![super(this), init] }
        };
        // SAFETY: the session retains its delegate; a nil queue gives it a private serial queue,
        // which is all the delegate needs (it only touches `Send` state behind a mutex).
        unsafe {
            NSURLSession::sessionWithConfiguration_delegate_delegateQueue(
                &config,
                Some(ProtocolObject::from_ref(&*delegate)),
                None,
            )
        }
    })
}

fn received(task: &NSURLSessionTask, data: &NSData) {
    let id = task.taskIdentifier();
    let bytes = data.to_vec();
    let sink = pending(|p| {
        let entry = p.get_mut(&id)?;
        if entry.chunk.is_none() {
            entry.body.extend_from_slice(&bytes);
        }
        entry.chunk.take()
    });
    // The sink runs outside the lock: it wakes a task, which may start or cancel requests.
    if let Some(mut sink) = sink {
        sink(&bytes);
        pending(|p| {
            if let Some(entry) = p.get_mut(&id) {
                entry.chunk = Some(sink);
            }
        });
    }
}

fn complete(task: &NSURLSessionTask, error: Option<&NSError>) {
    let Some(mut entry) = pending(|p| p.remove(&task.taskIdentifier())) else {
        return;
    };
    let result = match error {
        Some(error) => Err(match map_error(error) {
            NetError::Transport(why) if never_left(task, error) => NetError::Unreachable(why),
            other => other,
        }),
        None => {
            let http = task
                .response()
                .and_then(|r| r.downcast::<NSHTTPURLResponse>().ok());
            let (status, headers) = http.map_or((200, Vec::new()), |http| {
                (
                    u16::try_from(http.statusCode()).unwrap_or(0),
                    headers_of(&http),
                )
            });
            Ok(Response {
                status,
                headers,
                body: std::mem::take(&mut entry.body),
            })
        }
    };
    if let Some(done) = entry.done.take() {
        done(result);
    }
}

fn headers_of(response: &NSHTTPURLResponse) -> Vec<(String, String)> {
    let (keys, values) = response.allHeaderFields().to_vecs();
    keys.iter()
        .zip(&values)
        .filter_map(|(k, v)| {
            Some((
                k.downcast_ref::<NSString>()?
                    .to_string()
                    .to_ascii_lowercase(),
                v.downcast_ref::<NSString>()?.to_string(),
            ))
        })
        .collect()
}

fn map_error(error: &NSError) -> NetError {
    match error.code() {
        URL_ERROR_TIMED_OUT => NetError::Timeout,
        URL_ERROR_CANCELLED => NetError::Cancelled,
        _ => NetError::Transport(error.localizedDescription().to_string()),
    }
}

/// Whether nothing of `task` can have reached a server. A redirect is followed by the session itself, so after
/// one a server has had the request, whatever became of the next connection.
fn never_left(task: &NSURLSessionTask, error: &NSError) -> bool {
    let address = |request: Option<Retained<NSURLRequest>>| {
        let url = request?.URL()?.absoluteString()?.to_string();
        Some(url.trim_end_matches('/').to_owned())
    };
    let first = address(task.originalRequest());
    URL_ERRORS_UNREACHED.contains(&error.code())
        && task.countOfBytesSent() == 0
        && task.countOfBytesReceived() == 0
        && first.is_some()
        && first == address(task.currentRequest())
}

/// The `NSURLSession` transport. Registered by [`install`] at launch.
#[derive(Clone, Copy, Debug, Default)]
pub struct IosTransport;

/// Makes [`IosTransport`] the transport behind `scion::net`.
pub fn install() {
    scion_net::set_transport(Arc::new(IosTransport));
}

impl Transport for IosTransport {
    fn start(
        &self,
        request: Request,
        on_chunk: Option<ChunkSink>,
        done: Done,
    ) -> Box<dyn FnOnce() + Send> {
        let Some(url) = NSURL::URLWithString(&NSString::from_str(&request.url)) else {
            done(Err(NetError::Unsupported(format!(
                "{}: not a valid URL",
                public_url(&request.url)
            ))));
            return Box::new(|| {});
        };
        let ns_request = NSMutableURLRequest::requestWithURL(&url);
        ns_request.setHTTPMethod(&NSString::from_str(request.method.as_str()));
        for (name, value) in &request.headers {
            ns_request.setValue_forHTTPHeaderField(
                Some(&NSString::from_str(value)),
                &NSString::from_str(name),
            );
        }
        if !request.body.is_empty() {
            ns_request.setHTTPBody(Some(&NSData::with_bytes(&request.body)));
        }
        // NSURLRequest's timeout is an idle timeout, matching `Request::timeout`.
        ns_request.setTimeoutInterval(request.timeout.as_secs_f64());
        let task = session().dataTaskWithRequest(&ns_request);
        let id = task.taskIdentifier();
        pending(|p| {
            p.insert(
                id,
                Pending {
                    chunk: on_chunk,
                    done: Some(done),
                    body: Vec::new(),
                },
            )
        });
        task.resume();
        Box::new(move || {
            if pending(|p| p.remove(&id)).is_some() {
                task.cancel();
            }
        })
    }

    fn websocket(&self, url: &str, events: EventSink) -> Result<Box<dyn Socket>, NetError> {
        let task = session().webSocketTaskWithURL(&*socket_url(url)?);
        Ok(start_socket(task, Arc::new(Mutex::new(Some(events)))))
    }

    fn open_websocket(
        &self,
        url: &str,
        headers: &[(String, String)],
        events: EventSink,
    ) -> Result<Box<dyn Socket>, NetError> {
        let request = NSMutableURLRequest::requestWithURL(&*socket_url(url)?);
        for (name, value) in headers {
            request.setValue_forHTTPHeaderField(
                Some(&NSString::from_str(value)),
                &NSString::from_str(name),
            );
        }
        let task = session().webSocketTaskWithRequest(&request);
        let sink: SharedSink = Arc::new(Mutex::new(Some(events)));
        opening(|o| o.insert(task.taskIdentifier(), Arc::clone(&sink)));
        Ok(start_socket(task, sink))
    }
}

fn socket_url(url: &str) -> Result<Retained<NSURL>, NetError> {
    NSURL::URLWithString(&NSString::from_str(url))
        .ok_or_else(|| NetError::Unsupported(format!("{}: not a valid URL", public_url(url))))
}

fn start_socket(task: Retained<NSURLSessionWebSocketTask>, sink: SharedSink) -> Box<dyn Socket> {
    receive(task.clone(), Arc::clone(&sink));
    task.resume();
    Box::new(IosSocket { task, sink })
}

type SharedSink = Arc<Mutex<Option<EventSink>>>;

fn emit(sink: &SharedSink, event: SocketEvent) {
    let closed = matches!(event, SocketEvent::Closed(_));
    let mut guard = sink.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(events) = guard.as_mut() {
        events(event);
    }
    if closed {
        *guard = None;
    }
}

/// Arms one `receiveMessage`; each message re-arms it, a failure reports the close.
fn receive(task: Retained<NSURLSessionWebSocketTask>, sink: SharedSink) {
    let next = task.clone();
    let handler = RcBlock::new(
        move |message: *mut NSURLSessionWebSocketMessage, error: *mut NSError| {
            // SAFETY: NSURLSession passes either null or valid objects that outlive this callback.
            let (message, error) = unsafe { (message.as_ref(), error.as_ref()) };
            if let (Some(message), None) = (message, error) {
                let message = if message.r#type() == NSURLSessionWebSocketMessageType::String {
                    Message::Text(message.string().map(|s| s.to_string()).unwrap_or_default())
                } else {
                    Message::Binary(message.data().map(|d| d.to_vec()).unwrap_or_default())
                };
                // The opening comes first, whichever callback the session runs first.
                opened(&next);
                emit(&sink, SocketEvent::Message(message));
                receive(next.clone(), Arc::clone(&sink));
                return;
            }
            opening(|o| o.remove(&next.taskIdentifier()));
            let reason = match next.closeCode() {
                NSURLSessionWebSocketCloseCode::NormalClosure
                | NSURLSessionWebSocketCloseCode::GoingAway => None,
                NSURLSessionWebSocketCloseCode::Invalid => Some(error.map_or_else(
                    || "connection lost".to_string(),
                    |e| map_error(e).text(),
                )),
                code => Some(format!("closed with code {}", code.0)),
            };
            emit(&sink, SocketEvent::Closed(reason));
        },
    );
    // SAFETY: the block is copied by NSURLSession and only touches `Send` data.
    unsafe { task.receiveMessageWithCompletionHandler(&handler) };
}

struct IosSocket {
    task: Retained<NSURLSessionWebSocketTask>,
    sink: SharedSink,
}

impl Socket for IosSocket {
    fn send(&self, message: Message) {
        let message = match message {
            Message::Text(text) => NSURLSessionWebSocketMessage::initWithString(
                NSURLSessionWebSocketMessage::alloc(),
                &NSString::from_str(&text),
            ),
            Message::Binary(bytes) => NSURLSessionWebSocketMessage::initWithData(
                NSURLSessionWebSocketMessage::alloc(),
                &NSData::with_bytes(&bytes),
            ),
        };
        // A failed send also fails the pending receive, which reports the close.
        let ignore = RcBlock::new(|_error: *mut NSError| {});
        // SAFETY: the block is copied by NSURLSession and captures nothing.
        unsafe { self.task.sendMessage_completionHandler(&message, &ignore) };
    }

    fn close(&self) {
        // Closed by the app: no event follows.
        opening(|o| o.remove(&self.task.taskIdentifier()));
        self.sink
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.task
            .cancelWithCloseCode_reason(NSURLSessionWebSocketCloseCode::NormalClosure, None);
    }
}
