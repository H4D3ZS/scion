//! Single-threaded `async` executor on the UI thread (`cx.spawn`).
//!
//! Tasks run on the UI thread between frames, so they read and write `Signal<T>` directly: no
//! `Arc<Mutex<..>>`, no thread pool. A task's `Waker` is `Send`: it queues the task and wakes the
//! platform main loop through the runtime's `MainThreadWaker` (the main dispatch queue on iOS,
//! the `Looper` on Android), and the next flush polls it. Nothing polls on the display link.
//! A task spawned through [`crate::UiContext::spawn`] belongs to the container it was spawned in
//! and is dropped (cancelled) when that container is removed, or the
//! [`keyed`](crate::UiContext::keyed) child it was spawned in.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Wake, Waker};

use crate::id::NodeId;
use crate::scope::Scope;
use crate::signal::enter_scope;
use crate::store::MainThreadWaker;

/// Handle of a spawned task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskId(pub u64);

type Ready = Arc<Mutex<VecDeque<u64>>>;

struct TaskWaker {
    id: u64,
    ready: Ready,
    main: Option<Arc<dyn MainThreadWaker>>,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.ready.lock().unwrap_or_else(PoisonError::into_inner).push_back(self.id);
        if let Some(main) = &self.main {
            main.wake();
        }
    }
}

struct Task {
    future: Pin<Box<dyn Future<Output = ()>>>,
    owner: Option<NodeId>,
    scope: Option<Scope>,
}

/// The executor owned by a `Runtime`.
#[derive(Default)]
pub(crate) struct Executor {
    next: u64,
    tasks: HashMap<u64, Task>,
    ready: Ready,
}

impl Executor {
    pub(crate) fn spawn(
        &mut self,
        owner: Option<NodeId>,
        scope: Option<Scope>,
        future: Pin<Box<dyn Future<Output = ()>>>,
    ) -> TaskId {
        self.next += 1;
        self.tasks.insert(self.next, Task { future, owner, scope });
        self.ready.lock().unwrap_or_else(PoisonError::into_inner).push_back(self.next);
        TaskId(self.next)
    }

    /// Cancels (drops) a task.
    pub(crate) fn cancel(&mut self, id: TaskId) -> bool {
        self.tasks.remove(&id.0).is_some()
    }

    /// Cancels every task owned by `node`.
    pub(crate) fn cancel_owned_by(&mut self, node: NodeId) {
        self.tasks.retain(|_, t| t.owner != Some(node));
    }

    /// Cancels every task whose scope has ended.
    pub(crate) fn cancel_ended(&mut self) {
        self.tasks.retain(|_, t| t.scope.as_ref().is_none_or(Scope::is_live));
    }

    /// Cancels (drops) every task; returns how many were live.
    pub(crate) fn cancel_all(&mut self) -> usize {
        let n = self.tasks.len();
        self.tasks.clear();
        self.ready.lock().unwrap_or_else(PoisonError::into_inner).clear();
        n
    }

    pub(crate) fn live(&self) -> usize {
        self.tasks.len()
    }

    /// Polls every task that was woken, until `is_over`: a task may sign the person out, and the others were theirs.
    /// Returns how many ran.
    pub(crate) fn poll_ready(&mut self, main: Option<Arc<dyn MainThreadWaker>>, is_over: impl Fn() -> bool) -> usize {
        let mut ran = 0;
        loop {
            let ids: Vec<u64> = self.ready.lock().unwrap_or_else(PoisonError::into_inner).drain(..).collect();
            if ids.is_empty() {
                return ran;
            }
            for id in ids {
                if is_over() {
                    return ran;
                }
                let Some(mut task) = self.tasks.remove(&id) else { continue };
                let waker = Waker::from(Arc::new(TaskWaker { id, ready: Arc::clone(&self.ready), main: main.clone() }));
                ran += 1;
                let _scope = task.scope.as_ref().map(enter_scope);
                if task.future.as_mut().poll(&mut Context::from_waker(&waker)).is_pending() {
                    self.tasks.insert(id, task);
                }
            }
        }
    }
}
