//! What comes back: what the user did with a notification, and pushes that show nothing.
//!
//! Both can come with no screen, no runtime and a locked phone, and the system waits for the app to
//! say that it is done. So a handler runs on a thread of its own and is done when it returns, and
//! [`run_response`] and [`run_background`] tell the system once, in time, whatever the handler does.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, SystemTime};

/// iOS ends an app that takes longer than 30 seconds, and starts it less often. This is what a
/// handler gets.
pub const HANDLER_MS: u64 = 25_000;

/// What the user did with a notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    /// The id it was scheduled with, or the one the server's push has.
    pub id: String,
    /// What it was.
    pub action: Action,
    /// What was typed into a button with a [`super::Reply`].
    pub text: Option<String>,
    /// Where the notification leads. The router has it already when the app was opened.
    pub link: Option<String>,
    /// The payload as a JSON object.
    pub payload_json: String,
}

/// What the user touched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// The notification itself.
    Open,
    /// Swiped away. Only heard for a [`super::Category`] that asks for it.
    Dismiss,
    /// The [`super::Button`] with this id.
    Button(String),
}

/// A push that shows nothing: a hint that the server has something new.
///
/// **Never the only way to learn it.** The system holds back what comes too often, keeps the newest
/// alone, and gives none to an app that the user closed.
#[derive(Debug)]
pub struct BackgroundPush {
    /// The payload as a JSON object.
    pub payload_json: String,
    expired: Arc<AtomicBool>,
}

impl BackgroundPush {
    /// Whether the time is up. The system has been told so, and may stop the app at any moment.
    #[must_use]
    pub fn is_expired(&self) -> bool {
        self.expired.load(Ordering::Acquire)
    }
}

/// What a [`BackgroundPush`] led to. The system counts it: an app that says the truth is started more
/// often when there is something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fetched {
    /// There was something new, and it is stored.
    New,
    /// Nothing was new.
    Nothing,
    /// It did not work.
    Failed,
}

/// How a notification is shown while the app is on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Present {
    /// Not at all: the screen shows it already.
    Silent,
    /// Only in the list.
    List,
    /// On top of the screen, without a sound.
    Banner,
    /// On top of the screen, with its sound.
    #[default]
    BannerWithSound,
}

/// Runs `work` on a thread of its own and calls `done` once: with what it returns, or with `late`
/// when it takes longer than `limit` or panics.
fn run<T: Copy + Send + 'static>(
    limit: Duration,
    late: T,
    expired: Arc<AtomicBool>,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + Send + 'static,
) {
    let over = Arc::new(Mutex::new(Some(done)));
    let finish = move |end: T| {
        let done = over.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(done) = done {
            done(end);
        }
    };
    let (finished, wait) = mpsc::channel::<()>();
    let in_time = finish.clone();
    let worker = std::thread::Builder::new().name("scion-push".to_owned()).spawn(move || {
        // Dropped at the end, whatever happens, which ends the watch below.
        let _finished = finished;
        in_time(scion_core::crash::guard_mut("a push handler", || late, work));
    });
    let watch = std::thread::Builder::new().name("scion-push-time".to_owned()).spawn({
        let finish = finish.clone();
        move || {
            if wait.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
                expired.store(true, Ordering::Release);
                finish(late);
            }
        }
    });
    if worker.is_err() || watch.is_err() {
        finish(late);
    }
}

/// Host only: gives `response` to the app's handler and says once when it is done.
#[doc(hidden)]
pub fn run_response(response: Response, done: impl FnOnce() + Send + 'static) {
    let Some(handler) = super::response_handler() else {
        super::keep_response(response);
        return done();
    };
    let limit = Duration::from_millis(HANDLER_MS);
    run(limit, (), Arc::default(), move || handler(response), move |()| done());
}

/// Host only: gives a silent push to the app's handler and says once what came of it.
#[doc(hidden)]
pub fn run_background(payload_json: String, done: impl FnOnce(Fetched) + Send + 'static) {
    run_background_within(Duration::from_millis(HANDLER_MS), payload_json, done);
}

fn run_background_within(limit: Duration, payload_json: String, done: impl FnOnce(Fetched) + Send + 'static) {
    let Some(handler) = super::background_handler() else {
        return done(Fetched::Nothing);
    };
    let expired = Arc::new(AtomicBool::new(false));
    let push = BackgroundPush { payload_json, expired: Arc::clone(&expired) };
    run(limit, Fetched::Failed, expired, move || handler(push), done);
}

/// How long something waits for a handler that is not there yet.
pub(super) const KEPT: Duration = Duration::from_secs(5 * 60);

/// The newest thing that came before anybody listened. It waits a few minutes and no longer: an app
/// that listens an hour later must not be sent where the user wanted to go then.
#[derive(Debug)]
pub(super) struct Inbox<T>(Option<(SystemTime, T)>);

impl<T> Inbox<T> {
    pub(super) const fn new() -> Self {
        Self(None)
    }

    pub(super) fn keep(&mut self, now: SystemTime, item: T) {
        self.0 = Some((now, item));
    }

    pub(super) fn take(&mut self, now: SystemTime) -> Option<T> {
        // A clock that was set back says nothing about how old it is.
        self.0.take().filter(|(came, _)| now.duration_since(*came).is_ok_and(|age| age <= KEPT)).map(|(_, item)| item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sdk::push::{self, tests::GUARD};

    #[test]
    fn what_waited_is_the_newest_and_does_not_wait_for_ever() {
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut inbox = Inbox::new();
        inbox.keep(start, "yesterday's order");
        inbox.keep(start, "today's order");
        assert_eq!(inbox.take(start + KEPT), Some("today's order"));
        assert_eq!(inbox.take(start), None, "given once");
        inbox.keep(start, "old");
        assert_eq!(inbox.take(start + KEPT + Duration::from_secs(1)), None);
    }

    #[test]
    fn a_silent_push_is_answered_once_also_when_the_handler_panics_or_is_late() {
        let _guard = GUARD.lock().unwrap_or_else(PoisonError::into_inner);
        let answers = |limit: u64| {
            let (tell, told) = mpsc::channel();
            run_background_within(Duration::from_millis(limit), "{}".to_owned(), move |end| tell.send(end).unwrap());
            told.iter().collect::<Vec<_>>()
        };
        push::reset();
        assert_eq!(answers(1000), [Fetched::Nothing], "nobody listens");
        push::on_background_push(|push| {
            assert_eq!(push.payload_json, "{}");
            Fetched::New
        });
        assert_eq!(answers(1000), [Fetched::New]);
        push::on_background_push(|_| panic!("a bug of the app"));
        assert_eq!(answers(1000), [Fetched::Failed]);
        let (saw, seen) = mpsc::channel();
        let saw = Mutex::new(saw);
        push::on_background_push(move |push| {
            while !push.is_expired() {
                std::thread::yield_now();
            }
            saw.lock().unwrap().send(()).unwrap();
            Fetched::New
        });
        assert_eq!(answers(20), [Fetched::Failed], "too late to count");
        seen.recv().unwrap();
        push::reset();
    }
}
