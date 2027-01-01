//! What comes back: what the user did with a notification, and pushes that show nothing.
//!
//! Both can come with no screen, no runtime and a locked phone, and the system waits for the app to
//! say that it is done. So a handler runs on a thread of its own and is done when it returns, and
//! [`run_response`] and [`run_background`] tell the system once and in time, also when the handler is late. **Nothing can
//! tell it once the process has ended**, which a panic does in a shipped app (`panic = "abort"`): what the user did is
//! then given again by the next process ([`super::kept`]), and a silent push is not.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant, SystemTime};

use super::kept;

/// How long the system waits for the handler of [`super::on_response`]. iOS ends an app after 30 seconds; Android calls
/// one unresponsive that keeps a button of a notification waiting for ten. Nothing is promised to a handler that takes longer:
/// Android freezes the process ten seconds after it stopped waiting, and either system may end it. What it was given is
/// given again then.
pub const HANDLER_MS: u64 = if cfg!(target_os = "android") { 8_000 } else { 25_000 };

/// How long a handler of [`super::on_background_push`] has. Firebase keeps an Android phone awake for 20 seconds.
pub const BACKGROUND_PUSH_MS: u64 = if cfg!(target_os = "android") { 17_000 } else { 25_000 };

/// What the user did with a notification.
#[derive(Clone, PartialEq, Eq)]
pub struct Response {
    /// Names what the user did this once, on this phone or any other. Send it along: a server that has seen it before
    /// has the answer already.
    pub key: String,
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
    /// Whether a handler has begun with it before, in a process that ended. Some of its work may be done.
    pub given_before: bool,
}

/// Without what was typed and what the push said, which are the user's: this ends up in logs.
impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Response")
            .field("key", &self.key)
            .field("id", &self.id)
            .field("action", &self.action)
            .field("typed", &self.text.as_ref().map(|text| Hidden(text.len())))
            .field("payload", &Hidden(self.payload_json.len()))
            .field("given_before", &self.given_before)
            .finish_non_exhaustive()
    }
}

/// Stands for a text in a log, with its length in bytes.
pub(super) struct Hidden(pub(super) usize);

impl std::fmt::Debug for Hidden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{} bytes]", self.0)
    }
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
pub struct BackgroundPush {
    /// The payload as a JSON object.
    pub payload_json: String,
    expired: Arc<AtomicBool>,
}

/// Without what it says.
impl std::fmt::Debug for BackgroundPush {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackgroundPush").field("payload", &Hidden(self.payload_json.len())).field("is_expired", &self.is_expired()).finish()
    }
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
pub fn run_response(mut response: Response, done: impl FnOnce() + Send + 'static) {
    if super::drop_misdirected(&response.payload_json) {
        super::settle(&response.key);
        return done();
    }
    kept::write_down(&mut response);
    let Some(handler) = super::response_handler() else {
        // What was typed waits for whoever listens, however long. Anything else is of no use after some minutes.
        if response.text.is_none() || !kept::wait(&response.key) {
            kept::over(&response.key);
            super::keep_response(response);
        }
        return done();
    };
    kept::begins(&response.key);
    let limit = Duration::from_millis(HANDLER_MS);
    let until = Instant::now() + limit;
    run(limit, (), Arc::default(), move || handle(&handler, response), move |()| after_the_old_ones(until, done));
}

/// Not over if the handler panics: then it is given again.
fn handle(handler: &super::Handler<Response>, response: Response) {
    let key = response.key.clone();
    handler(response);
    kept::over(&key);
}

struct Again {
    /// How many calls of [`run_again`] are at work.
    at_work: usize,
    /// So long the handler that began last holds up the events that come: it has the time of a handler, and no more.
    holds_until: Option<Instant>,
}

/// And what tells the others of an end.
static AGAIN: (Mutex<Again>, Condvar) = (Mutex::new(Again { at_work: 0, holds_until: None }), Condvar::new());

/// What an old answer may take from the others, in milliseconds. Shorter in a test.
static OLD_MS: AtomicU64 = AtomicU64::new(HANDLER_MS);

fn again() -> std::sync::MutexGuard<'static, Again> {
    AGAIN.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One that is at work, from before its thread begins: whoever comes next has to see it.
struct AtWork;

impl AtWork {
    fn begin() -> Self {
        again().at_work += 1;
        Self.handles()
    }

    /// A handler begins.
    fn handles(self) -> Self {
        again().holds_until = Some(Instant::now() + Duration::from_millis(OLD_MS.load(Ordering::Relaxed)));
        self
    }
}

impl Drop for AtWork {
    fn drop(&mut self) {
        again().at_work -= 1;
        AGAIN.1.notify_all();
    }
}

/// Calls `done` once no old answer is being given again, or at `until`. The event that woke the app is over, and with it the
/// time that the system gives: an old answer that began in the same process would stand still in the middle. One whose handler
/// never returns had its time long ago, and must not make every later event late.
fn after_the_old_ones(until: Instant, done: impl FnOnce() + Send + 'static) {
    let mut old = again();
    while old.at_work > 0 {
        let until = old.holds_until.map_or(until, |holds| holds.min(until));
        let Some(left) = until.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) else { break };
        old = AGAIN.1.wait_timeout(old, left).unwrap_or_else(PoisonError::into_inner).0;
    }
    drop(old);
    done();
}

/// Host only: gives the answers that an earlier process did not finish to the app's handler, one after the other, and says
/// once when it has seen them all or a minute has gone by, less what Android wants for itself.
///
/// All, also those that another call is giving at this moment: the backend begins with them as soon as it is there, and the
/// receiver that Android waits for comes after it. Android freezes a process that it waits for no longer after ten seconds.
#[doc(hidden)]
pub fn run_again(done: impl FnOnce() + Send + 'static) {
    let Some(handler) = super::response_handler() else { return done() };
    let mut at_work = AtWork::begin();
    let work = move || {
        while let Some(response) = kept::next() {
            at_work = at_work.handles();
            // One that panics must not cost the others.
            scion_core::crash::guard_mut("a push handler", || (), || handle(&handler, response));
        }
        drop(at_work);
        let mut others = again();
        while others.at_work > 0 {
            others = AGAIN.1.wait(others).unwrap_or_else(PoisonError::into_inner);
        }
    };
    run(Duration::from_secs(50), (), Arc::default(), work, move |()| done());
}

/// Host only: gives a silent push to the app's handler and says once what came of it.
#[doc(hidden)]
pub fn run_background(payload_json: String, done: impl FnOnce(Fetched) + Send + 'static) {
    run_background_within(Duration::from_millis(BACKGROUND_PUSH_MS), payload_json, done);
}

fn run_background_within(limit: Duration, payload_json: String, done: impl FnOnce(Fetched) + Send + 'static) {
    if super::drop_misdirected(&payload_json) {
        return done(Fetched::Nothing);
    }
    let Some(handler) = super::background_handler() else {
        return done(Fetched::Nothing);
    };
    let expired = Arc::new(AtomicBool::new(false));
    let push = BackgroundPush { payload_json, expired: Arc::clone(&expired) };
    let until = Instant::now() + limit;
    run(limit, Fetched::Failed, expired, move || handler(push), move |fetched| after_the_old_ones(until, move || done(fetched)));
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
    use crate::sdk::push::{self, tests::{LONG, guard}};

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
        let _guard = guard();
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
        seen.recv_timeout(LONG).unwrap();
        push::reset();
    }

    fn answer(text: Option<&str>) -> Response {
        Response {
            key: String::new(),
            id: "chat-7".to_owned(),
            action: Action::Button("answer".to_owned()),
            text: text.map(str::to_owned),
            link: Some("chat://7".to_owned()),
            payload_json: "{}".to_owned(),
            given_before: false,
        }
    }

    /// Waits until `run` has said that it is done.
    fn until(run: impl FnOnce(Box<dyn FnOnce() + Send>)) {
        let (tell, told) = mpsc::channel();
        run(Box::new(move || tell.send(()).unwrap()));
        told.recv_timeout(Duration::from_secs(10)).expect("the system was told");
    }

    #[test]
    fn an_answer_is_on_disk_until_the_handler_has_returned_and_is_given_again_if_it_has_not() {
        let _guard = guard();
        push::reset();
        let folder = std::env::temp_dir().join(format!("scion-answers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let files = || std::fs::read_dir(&folder).map_or(0, Iterator::count);
        let heard = Arc::new(Mutex::new(Vec::<Response>::new()));
        let listen = |ends: bool| {
            let (heard, folder) = (Arc::clone(&heard), folder.clone());
            push::on_response(move |response| {
                assert!(folder.join(format!("{}.json", response.key)).is_file(), "it is on disk while the handler is at work");
                heard.lock().unwrap().push(response);
                assert!(!ends, "the process ends here");
            });
        };

        // The process ends in the middle, which a panic stands for: what follows does not run.
        kept::another_process(Some(&folder));
        listen(true);
        until(|done| run_response(answer(Some("On my way")), done));
        until(run_again);
        assert_eq!((heard.lock().unwrap().len(), files()), (1, 1), "not again in the same process");
        // The next one is given it, and says that it is not the first time.
        kept::another_process(Some(&folder));
        listen(false);
        until(run_again);
        let said = heard.lock().unwrap().clone();
        assert_eq!(said.iter().map(|it| (it.text.as_deref(), it.given_before)).collect::<Vec<_>>(), [(Some("On my way"), false), (Some("On my way"), true)]);
        assert_eq!((said[0].key == said[1].key, said[0].key.len(), files()), (true, 32, 0));

        // One that nobody hears waits, as long as it takes; a button without a text does not.
        push::reset();
        kept::another_process(Some(&folder));
        until(|done| run_response(answer(Some("At six")), done));
        until(|done| run_response(answer(None), done));
        assert_eq!(files(), 1);
        kept::another_process(Some(&folder));
        listen(false);
        until(run_again);
        assert_eq!((heard.lock().unwrap().last().unwrap().text.as_deref(), files()), (Some("At six"), 0));

        // An answer that ends the app each time ends it five times and no more. It is still there.
        listen(true);
        until(|done| run_response(answer(Some("poison")), done));
        for _ in 0..10 {
            kept::another_process(Some(&folder));
            until(run_again);
        }
        assert_eq!(heard.lock().unwrap().iter().filter(|it| it.text.as_deref() == Some("poison")).count(), 5);
        let left = push::unfinished();
        assert_eq!(left.iter().map(|it| it.text.as_deref()).collect::<Vec<_>>(), [Some("poison")]);
        push::settle(&left[0].key);
        push::settle("../x");
        assert_eq!((push::unfinished().len(), files()), (0, 0));

        // What the runner of Android wrote before Rust was there, and is about to give.
        let key = "7d0f3f6e-2f39-4c0e-8a0b-1c2d3e4f5a6b";
        std::fs::write(
            folder.join(format!("{key}.json")),
            r#"{"what":"button","id":"chat-7","button":"answer","text":"Yes","link":"","payload":"{}","came":1798660073000,"given":0}"#,
        )
        .unwrap();
        kept::another_process(Some(&folder));
        listen(false);
        push::expect(key);
        let before = heard.lock().unwrap().len();
        until(run_again);
        assert_eq!(heard.lock().unwrap().len(), before, "it is on its way already");
        until(|done| run_response(Response { key: key.to_owned(), ..answer(Some("Yes")) }, done));
        assert_eq!((heard.lock().unwrap().len(), files()), (before + 1, 0));

        push::reset();
        kept::another_process(None);
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Seen on the emulator: the receiver's own call found nothing left to give, Android heard at once that the app was done,
    /// and froze it in the middle of the handler.
    #[test]
    fn who_asks_second_waits_for_the_answer_that_is_being_given_again() {
        let _guard = guard();
        let folder = std::env::temp_dir().join(format!("scion-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        push::reset();
        kept::another_process(Some(&folder));
        kept::write_down(&mut answer(Some("On my way")));
        kept::another_process(Some(&folder));

        let (begun, has_begun) = mpsc::channel();
        let (go_on, may_go_on) = mpsc::channel::<()>();
        let may_go_on = Mutex::new(may_go_on);
        push::on_response(move |response| {
            if response.text.is_some() {
                begun.send(()).unwrap();
                let _ = may_go_on.lock().unwrap().recv_timeout(Duration::from_secs(20));
            }
        });
        // As the backend does it when it is installed.
        run_again(|| {});
        has_begun.recv_timeout(Duration::from_secs(20)).expect("the answer is given again");
        let (done, is_done) = mpsc::channel();
        run_again(move || done.send(()).unwrap());
        assert!(is_done.recv_timeout(Duration::from_millis(300)).is_err(), "the system must wait while the handler is at work");
        // Another event comes meanwhile, and its own handler is quick. Its end is the end of the time for the old answer too.
        push::on_background_push(|_| Fetched::New);
        let (tell, told) = mpsc::channel();
        run_background("{}".to_owned(), move |fetched| tell.send(fetched).unwrap());
        assert!(told.recv_timeout(Duration::from_millis(300)).is_err(), "nor does a silent push end the time of the old one");
        // Nor the button of another notification. Its handler waits for nothing: the one above holds the first answer alone.
        let (tell, button) = mpsc::channel();
        run_response(answer(None), move || tell.send(()).unwrap());
        assert!(button.recv_timeout(Duration::from_millis(300)).is_err(), "nor does another button");
        // But each only for its own time. This one has no more than that, and the system hears of it then.
        let (tell, short) = mpsc::channel();
        run_background_within(Duration::from_millis(200), "{}".to_owned(), move |fetched| tell.send(fetched).unwrap());
        assert_eq!(short.recv_timeout(Duration::from_secs(10)), Ok(Fetched::New), "its time is over, and the old one still at work");
        go_on.send(()).unwrap();
        is_done.recv_timeout(Duration::from_secs(20)).expect("and hears of the end");
        assert_eq!(told.recv_timeout(Duration::from_secs(20)), Ok(Fetched::New), "with its own answer");
        button.recv_timeout(Duration::from_secs(20)).expect("and the button's");
        push::reset();
        kept::another_process(None);
        let _ = std::fs::remove_dir_all(folder);
    }

    /// An old answer whose handler never returns made every silent push after it late, by all the time that a push has.
    #[test]
    fn an_old_answer_that_hangs_holds_the_others_up_for_its_own_time_and_no_longer() {
        let _guard = guard();
        let folder = std::env::temp_dir().join(format!("scion-hangs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        kept::another_process(Some(&folder));
        kept::write_down(&mut answer(Some("for ever")));
        kept::another_process(Some(&folder));
        OLD_MS.store(400, Ordering::Relaxed);
        let (begun, has_begun) = mpsc::channel();
        let (ends, may_end) = mpsc::channel::<()>();
        let may_end = Mutex::new(may_end);
        push::on_response(move |_| {
            begun.send(()).unwrap();
            let _ = may_end.lock().unwrap().recv_timeout(LONG);
        });
        push::on_background_push(|_| Fetched::New);
        run_again(|| {});
        has_begun.recv_timeout(LONG).unwrap();
        let took = |times: u32| {
            let began = Instant::now();
            for _ in 0..times {
                let (tell, told) = mpsc::channel();
                run_background_within(LONG, "{}".to_owned(), move |fetched| tell.send(fetched).unwrap());
                assert_eq!(told.recv_timeout(LONG), Ok(Fetched::New));
            }
            began.elapsed()
        };
        assert!(took(1) < LONG / 3, "it had its time");
        let later = took(3);
        OLD_MS.store(HANDLER_MS, Ordering::Relaxed);
        ends.send(()).unwrap();
        assert!(later < LONG / 3, "and not once more for each that comes: {later:?}");
        push::reset();
        kept::another_process(None);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_phone_is_told_before_it_loses_its_patience() {
        // A foreground broadcast of Android's has ten seconds, and a message of Firebase's twenty.
        let limits = if cfg!(target_os = "android") { (10_000, 20_000) } else { (30_000, 30_000) };
        assert!(HANDLER_MS + 1_000 < limits.0 && BACKGROUND_PUSH_MS + 2_000 < limits.1);
    }
}
