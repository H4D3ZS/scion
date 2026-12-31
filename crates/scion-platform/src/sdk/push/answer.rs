//! One question to the system and its one answer, which comes later and on any thread.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

use scion_core::Failure;

struct State<T> {
    end: Option<Result<T, Failure>>,
    /// Whether somebody has ended it. The first end counts.
    ended: bool,
    also: Option<Box<dyn FnOnce() + Send>>,
    waker: Option<Waker>,
}

type Slot<T> = Arc<Mutex<State<T>>>;

fn lock<T>(slot: &Mutex<State<T>>) -> MutexGuard<'_, State<T>> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The end of a question that the host holds. Dropping it without a word is an answer too:
/// *inconclusive*, so that nobody waits for ever.
pub struct Done<T>(Slot<T>);

impl<T> Done<T> {
    /// Runs `f` as well if the question ends well, and before whoever asked hears of it.
    pub(super) fn and_if_passed(self, f: impl FnOnce() + Send + 'static) -> Self {
        lock(&self.0).also = Some(Box::new(f));
        self
    }

    /// Ends the question.
    pub fn finish(self, end: Result<T, Failure>) {
        self.end(end);
    }

    fn end(&self, end: Result<T, Failure>) {
        let also = {
            let mut state = lock(&self.0);
            if std::mem::replace(&mut state.ended, true) {
                return;
            }
            state.also.take().filter(|_| end.is_ok())
        };
        if let Some(also) = also {
            also();
        }
        let waker = {
            let mut state = lock(&self.0);
            state.end = Some(end);
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Drop for Done<T> {
    fn drop(&mut self) {
        self.end(Err(Failure::Inconclusive("the system let go of the question without an answer".to_owned())));
    }
}

/// What the system answers. Await it in `cx.spawn`, or [`Self::wait`] for it on a thread of your own,
/// as in a background handler.
#[must_use = "the answer may be that it did not work"]
pub struct Answer<T> {
    slot: Slot<T>,
    deadline: Option<(u64, &'static str)>,
    timer: Option<Pin<Box<dyn Future<Output = ()>>>>,
}

impl<T> Answer<T> {
    /// A question without an answer yet, and what ends it.
    pub(super) fn open() -> (Done<T>, Self) {
        let slot = Arc::new(Mutex::new(State { end: None, ended: false, also: None, waker: None }));
        (Done(Arc::clone(&slot)), Self { slot, deadline: None, timer: None })
    }

    /// One that was answered before it was asked.
    pub(super) fn over(end: Result<T, Failure>) -> Self {
        let (done, answer) = Self::open();
        done.finish(end);
        answer
    }

    /// Gives up after `ms`, as [`Failure::Inconclusive`] with `why`: it may still happen.
    pub(super) fn within(mut self, ms: u64, why: &'static str) -> Self {
        self.deadline = Some((ms, why));
        self
    }

    /// Waits on this thread. On the main thread it gives up at once unless the answer is there: the
    /// system may need that thread to give it. Await it in `cx.spawn` there.
    ///
    /// # Errors
    /// With how the question ended if it did not pass.
    pub fn wait(mut self) -> Result<T, Failure> {
        struct Unpark(std::thread::Thread);
        impl Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }

        let on_main = super::provider().is_some_and(|provider| provider.is_main_thread());
        let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
        let until = self.deadline.map(|(ms, _)| Instant::now() + Duration::from_millis(ms));
        loop {
            if let Poll::Ready(end) = self.look(&waker) {
                return end;
            }
            if on_main {
                return Err(Failure::Inconclusive(
                    "the main thread cannot wait for the system's answer; await it in `cx.spawn`".to_owned(),
                ));
            }
            match until.map(|until| until.saturating_duration_since(Instant::now())) {
                None => std::thread::park(),
                Some(Duration::ZERO) => return Err(self.late()),
                Some(left) => std::thread::park_timeout(left),
            }
        }
    }

    /// What is known at once: *inconclusive* with `why` when that is nothing.
    pub(super) fn now(self, why: &str) -> Result<T, Failure> {
        let known = lock(&self.slot).end.take();
        known.unwrap_or_else(|| Err(Failure::Inconclusive(why.to_owned())))
    }

    fn look(&mut self, waker: &Waker) -> Poll<Result<T, Failure>> {
        let mut state = lock(&self.slot);
        if let Some(end) = state.end.take() {
            return Poll::Ready(end);
        }
        state.waker = Some(waker.clone());
        Poll::Pending
    }

    fn late(&self) -> Failure {
        Failure::Inconclusive(self.deadline.map_or("no answer", |(_, why)| why).to_owned())
    }
}

impl<T> Future for Answer<T> {
    type Output = Result<T, Failure>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        if let Poll::Ready(end) = this.look(cx.waker()) {
            return Poll::Ready(end);
        }
        if let Some((ms, _)) = this.deadline {
            let timer = this.timer.get_or_insert_with(|| Box::pin(scion_core::sleep_ms(ms)));
            if timer.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Err(this.late()));
            }
        }
        Poll::Pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_end_counts_and_silence_is_inconclusive() {
        let (done, answer) = Answer::open();
        done.end(Ok(1));
        done.finish(Ok(2));
        assert_eq!(answer.wait(), Ok(1));

        let (done, answer) = Answer::<u8>::open();
        drop(done);
        assert!(matches!(answer.wait(), Err(Failure::Inconclusive(_))));
    }

    #[test]
    fn an_answer_that_does_not_come_ends_at_the_deadline() {
        let (_done, answer) = Answer::<u8>::open();
        assert_eq!(answer.within(5, "Apple said nothing").wait(), Err(Failure::Inconclusive("Apple said nothing".into())));
    }

    #[test]
    fn an_answer_from_another_thread_ends_the_wait() {
        let (done, answer) = Answer::open();
        let system = std::thread::spawn(move || done.finish(Ok("yes")));
        assert_eq!(answer.wait(), Ok("yes"));
        system.join().unwrap();
    }
}
