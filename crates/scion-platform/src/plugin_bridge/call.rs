//! One call in flight: where its messages wait, and the futures that read them.

use std::collections::VecDeque;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{Bridge, Flow, Method, NativeFailure, Outcome, lock};

/// What the native half says about a call.
pub(super) enum Message {
    Event(Value),
    End(Result<Value, NativeFailure>),
    /// Not one of the messages there are. The adapter did something, and nobody can say what.
    Broken(NativeFailure),
}

impl Message {
    pub(super) fn is_end(&self) -> bool {
        matches!(self, Self::End(_))
    }
}

/// What a message left behind.
pub(super) enum Heard {
    /// More may come.
    Open,
    /// The native half ended the call.
    Ended,
    /// This half ended it, and the native half does not know.
    Refused,
}

/// Reads one message.
pub(super) fn read(text: &str) -> Message {
    if let Ok(Value::Object(mut message)) = serde_json::from_str(text)
        && message.len() == 1
    {
        if let Some(event) = message.remove("event") {
            return Message::Event(event);
        }
        if let Some(value) = message.remove("passed") {
            return Message::End(Ok(value));
        }
        for outcome in Outcome::ALL {
            if let Some(why) = message.remove(outcome.key()) {
                let word = |key: &str| why[key].as_str().unwrap_or_default().to_owned();
                return Message::End(Err(NativeFailure::new(outcome, word("code"), word("message"))));
            }
        }
    }
    broken("the native half sent something that is no message")
}

fn broken(why: &str) -> Message {
    Message::Broken(NativeFailure::new(Outcome::Inconclusive, "unreadable_reply", why))
}

#[derive(Default)]
struct State {
    events: VecDeque<Value>,
    dropped: u64,
    end: Option<Result<Value, NativeFailure>>,
    waker: Option<Waker>,
}

/// Where the messages of one call wait for its reader.
pub(super) struct Slot {
    /// `None` for a call, which has one answer and no events.
    flow: Option<Flow>,
    state: Mutex<State>,
}

enum Next {
    Event(Value),
    End(Result<Value, NativeFailure>),
    Wait,
}

impl Slot {
    pub(super) fn new(flow: Option<Flow>) -> Self {
        Self { flow, state: Mutex::default() }
    }

    /// Takes `message` and wakes the reader.
    pub(super) fn accept(&self, message: Message) -> Heard {
        let ended = message.is_end();
        let (open, waker) = {
            let mut state = lock(&self.state);
            if state.end.is_some() {
                return Heard::Ended;
            }
            let message = match (message, self.flow) {
                (Message::Event(_), None) => broken("an event for a call, which has one answer"),
                (message, _) => message,
            };
            match message {
                Message::End(end) => state.end = Some(end),
                Message::Broken(failure) => state.end = Some(Err(failure)),
                Message::Event(event) => match self.flow.unwrap_or_default() {
                    Flow::Ordered if state.events.len() >= Flow::KEPT => {
                        let why = format!("{} events waited and nobody read them", Flow::KEPT);
                        state.end = Some(Err(NativeFailure::new(Outcome::Failed, "overflow", why)));
                    }
                    Flow::Ordered => state.events.push_back(event),
                    flow => {
                        let kept = if flow == Flow::Latest { 1 } else { Flow::KEPT };
                        while state.events.len() >= kept {
                            state.events.pop_front();
                            state.dropped += 1;
                        }
                        state.events.push_back(event);
                    }
                },
            }
            (state.end.is_none(), state.waker.take())
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        match (open, ended) {
            (true, _) => Heard::Open,
            (false, true) => Heard::Ended,
            (false, false) => Heard::Refused,
        }
    }

    /// The oldest thing to read. `waker` is told when there is one.
    fn next(&self, waker: &Waker) -> Next {
        let mut state = lock(&self.state);
        if let Some(event) = state.events.pop_front() {
            return Next::Event(event);
        }
        // It stays there: whoever comes late is not to wait for ever.
        if let Some(end) = &state.end {
            return Next::End(end.clone());
        }
        state.waker = Some(waker.clone());
        Next::Wait
    }
}

/// The right to hear about a call. Dropping it before the end tells the native half that nobody waits.
pub(super) struct Ticket {
    bridge: Arc<Bridge>,
    plugin: &'static str,
    id: u64,
}

impl Ticket {
    pub(super) fn new(bridge: Arc<Bridge>, plugin: &'static str, id: u64) -> Self {
        Self { bridge, plugin, id }
    }
}

impl Ticket {
    fn must_not_wait(&self) -> bool {
        self.bridge.host.on_main_thread()
    }
}

fn on_main_thread() -> NativeFailure {
    let why = "the main thread cannot wait for a native answer; await it in `cx.spawn`";
    NativeFailure::new(Outcome::Inconclusive, "main_thread", why)
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.bridge.abandon(self.plugin, self.id);
    }
}

/// Asks a [`Call`] that somebody waits for to end early.
///
/// The call then ends the way the native half says: `not_executed` if it was in time, `passed` if it
/// was too late, `inconclusive` if it cannot tell. To stop caring about the answer, drop the call.
#[derive(Clone)]
pub struct Stopper(Option<(Weak<Bridge>, &'static str, u64)>);

impl Stopper {
    /// Asks. A call that has ended is left alone.
    pub fn stop(&self) {
        if let Some((bridge, plugin, id)) = &self.0
            && let Some(bridge) = bridge.upgrade()
        {
            bridge.ask_to_stop(plugin, *id);
        }
    }
}

/// A call on its way, and its answer. Await it in `cx.spawn`. Dropping it cancels the call.
#[must_use = "dropping a call cancels it"]
pub struct Call {
    slot: Arc<Slot>,
    ticket: Option<Ticket>,
    deadline_ms: Option<u64>,
    timer: Option<Pin<Box<dyn Future<Output = ()>>>>,
}

impl Call {
    pub(super) fn start(bridge: &Arc<Bridge>, plugin: &'static str, method: &Method, args: &Value) -> Self {
        match bridge.start(plugin, method, args, None) {
            Ok((slot, ticket)) => Self { slot, ticket: Some(ticket), deadline_ms: method.deadline_ms, timer: None },
            Err(failure) => Self::over(failure),
        }
    }

    /// A call that ended before it was sent.
    pub(super) fn over(failure: NativeFailure) -> Self {
        let slot = Slot::new(None);
        slot.accept(Message::End(Err(failure)));
        Self { slot: Arc::new(slot), ticket: None, deadline_ms: None, timer: None }
    }

    /// What ends this call early while somebody waits for it.
    #[must_use]
    pub fn stopper(&self) -> Stopper {
        Stopper(self.ticket.as_ref().map(|ticket| (Arc::downgrade(&ticket.bridge), ticket.plugin, ticket.id)))
    }

    /// Waits for the answer on this thread. On the main one it gives up at once, because the answer may
    /// need that thread: await the call in `cx.spawn` there.
    ///
    /// # Errors
    /// With how the call ended if it did not pass.
    pub fn wait(mut self) -> Result<Value, NativeFailure> {
        let limit = self.deadline_ms.map(Duration::from_millis);
        let slot = Arc::clone(&self.slot);
        if self.ticket.as_ref().is_some_and(Ticket::must_not_wait) {
            return match answer(&slot, Waker::noop()) {
                Poll::Ready(end) => end,
                Poll::Pending => Err(on_main_thread()),
            };
        }
        block_on(limit, |waker| answer(&slot, waker)).unwrap_or_else(|| Err(self.expire()))
    }

    fn expire(&mut self) -> NativeFailure {
        self.ticket = None;
        let after = self.deadline_ms.unwrap_or_default();
        NativeFailure::new(Outcome::Inconclusive, "deadline", format!("no answer within {after} ms; it may have taken effect"))
    }
}

fn answer(slot: &Slot, waker: &Waker) -> Poll<Result<Value, NativeFailure>> {
    match slot.next(waker) {
        Next::End(end) => Poll::Ready(end),
        Next::Event(_) | Next::Wait => Poll::Pending,
    }
}

impl Future for Call {
    type Output = Result<Value, NativeFailure>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        if let Poll::Ready(end) = answer(&this.slot, cx.waker()) {
            this.ticket = None;
            return Poll::Ready(end);
        }
        if let Some(ms) = this.deadline_ms {
            let timer = this.timer.get_or_insert_with(|| Box::pin(scion_core::sleep_ms(ms)));
            if timer.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Err(this.expire()));
            }
        }
        Poll::Pending
    }
}

/// A [`Call`] whose answer has a type.
#[must_use = "dropping a call cancels it"]
pub struct Reply<T> {
    call: Call,
    read: fn(Value) -> Result<T, NativeFailure>,
}

impl<T> Reply<T> {
    pub(super) fn new(call: Call, read: fn(Value) -> Result<T, NativeFailure>) -> Self {
        Self { call, read }
    }

    /// See [`Call::stopper`].
    #[must_use]
    pub fn stopper(&self) -> Stopper {
        self.call.stopper()
    }

    /// See [`Call::wait`].
    ///
    /// # Errors
    /// With how the call ended if it did not pass.
    pub fn wait(self) -> Result<T, NativeFailure> {
        let read = self.read;
        self.call.wait().and_then(read)
    }
}

impl<T> Future for Reply<T> {
    type Output = Result<T, NativeFailure>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        Pin::new(&mut this.call).poll(cx).map(|end| end.and_then(this.read))
    }
}

/// The events of a stream. Dropping it ends the stream.
#[must_use = "dropping it ends the stream"]
pub struct Events<T> {
    slot: Arc<Slot>,
    ticket: Option<Ticket>,
    read: fn(Value) -> Result<T, NativeFailure>,
    over: bool,
}

impl<T> Events<T> {
    pub(super) fn start(
        bridge: &Arc<Bridge>,
        plugin: &'static str,
        method: &Method,
        args: &Value,
        read: fn(Value) -> Result<T, NativeFailure>,
    ) -> Self {
        match bridge.start(plugin, method, args, Some(method.flow)) {
            Ok((slot, ticket)) => Self { slot, ticket: Some(ticket), read, over: false },
            Err(failure) => Self::over(failure, read),
        }
    }

    pub(super) fn over(failure: NativeFailure, read: fn(Value) -> Result<T, NativeFailure>) -> Self {
        let slot = Slot::new(Some(Flow::Ordered));
        slot.accept(Message::End(Err(failure)));
        Self { slot: Arc::new(slot), ticket: None, read, over: false }
    }

    /// The next event. `None` once the native half ended the stream; an error is the last thing that
    /// comes, and says why there is no more.
    pub async fn next(&mut self) -> Option<Result<T, NativeFailure>> {
        poll_fn(|cx| self.poll_next(cx.waker())).await
    }

    /// Waits for the next event on this thread. On the main one the stream ends if none is there yet.
    pub fn wait_next(&mut self) -> Option<Result<T, NativeFailure>> {
        if self.ticket.as_ref().is_some_and(Ticket::must_not_wait) {
            return match self.poll_next(Waker::noop()) {
                Poll::Ready(next) => next,
                Poll::Pending => {
                    self.over = true;
                    self.ticket = None;
                    Some(Err(on_main_thread()))
                }
            };
        }
        block_on(None, |waker| self.poll_next(waker)).flatten()
    }

    /// How many events made room for newer ones.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        lock(&self.slot.state).dropped
    }

    fn poll_next(&mut self, waker: &Waker) -> Poll<Option<Result<T, NativeFailure>>> {
        if self.over {
            return Poll::Ready(None);
        }
        let next = match self.slot.next(waker) {
            Next::Wait => return Poll::Pending,
            Next::Event(event) => match (self.read)(event) {
                Ok(event) => return Poll::Ready(Some(Ok(event))),
                Err(failure) => Some(Err(failure)),
            },
            Next::End(Ok(_)) => None,
            Next::End(Err(failure)) => Some(Err(failure)),
        };
        self.over = true;
        self.ticket = None;
        Poll::Ready(next)
    }
}

struct Unpark(std::thread::Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Polls on this thread until there is a value, or `None` after `limit`.
fn block_on<T>(limit: Option<Duration>, mut poll: impl FnMut(&Waker) -> Poll<T>) -> Option<T> {
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let until = limit.map(|limit| Instant::now() + limit);
    loop {
        if let Poll::Ready(value) = poll(&waker) {
            return Some(value);
        }
        match until.map(|until| until.saturating_duration_since(Instant::now())) {
            None => std::thread::park(),
            Some(Duration::ZERO) => return None,
            Some(left) => std::thread::park_timeout(left),
        }
    }
}
