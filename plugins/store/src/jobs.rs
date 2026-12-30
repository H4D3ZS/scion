//! The work of the engine that waits for something.
//!
//! It belongs to the engine and not to a screen. When the appearance or the text size changes, the tree of an app is
//! built again and the tasks of the old one end. A purchase must not end with them: its sheet is still open.

use std::cell::RefCell;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

type Job = Pin<Box<dyn Future<Output = ()>>>;

/// Jobs that are polled by whoever runs them, one runner after another.
#[derive(Default)]
pub(crate) struct Jobs {
    waiting: RefCell<Vec<Job>>,
    runner: RefCell<Option<Waker>>,
}

impl Jobs {
    pub(crate) fn push(&self, job: impl Future<Output = ()> + 'static) {
        self.waiting.borrow_mut().push(Box::pin(job));
        self.wake();
    }

    /// Has every job looked at again.
    pub(crate) fn wake(&self) {
        let runner = self.runner.borrow().clone();
        if let Some(runner) = runner {
            runner.wake();
        }
    }

    /// Ends every job.
    pub(crate) fn clear(&self) {
        let jobs = self.waiting.take();
        drop(jobs);
        self.runner.replace(None);
    }

    /// Runs them for ever.
    pub(crate) async fn run(&self) {
        poll_fn(|cx| {
            self.poll(cx);
            Poll::<()>::Pending
        })
        .await;
    }

    fn poll(&self, cx: &mut Context<'_>) {
        self.runner.replace(Some(cx.waker().clone()));
        let mut pending = Vec::new();
        loop {
            // Nothing is borrowed while a job runs: it can push another.
            let jobs = self.waiting.take();
            if jobs.is_empty() {
                break;
            }
            pending.extend(jobs.into_iter().filter_map(|mut job| job.as_mut().poll(cx).is_pending().then_some(job)));
        }
        self.waiting.borrow_mut().extend(pending);
    }
}
