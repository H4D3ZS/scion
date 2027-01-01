//! Who attached first: the activity of a screen, or a process that was started without one.

use std::sync::{Mutex, PoisonError};

/// Whether the runner's `ScionPlugins` has been given a `Context`. It forgets its activity when it is given the application, so a
/// process that makes itself ready must not attach after a screen did, and the two can meet on two threads.
pub(crate) struct Attached(Mutex<bool>);

impl Attached {
    pub(crate) const fn nobody() -> Self {
        Self(Mutex::new(false))
    }

    /// `attach` for an activity: each new one takes the place of what was there.
    pub(crate) fn screen<E>(&self, attach: impl FnOnce() -> Result<(), E>) -> Result<(), E> {
        let mut is_attached = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        attach()?;
        *is_attached = true;
        Ok(())
    }

    /// `attach` for the application, unless somebody is attached.
    pub(crate) fn no_screen<E>(&self, attach: impl FnOnce() -> Result<(), E>) -> Result<(), E> {
        let mut is_attached = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !*is_attached {
            attach()?;
            *is_attached = true;
        }
        Ok(())
    }
}

/// Whether a thread counts as the main one, by what Android `said` of it. **Without an answer it does.** The only use of this is to
/// refuse to wait: nothing runs on a thread because of it. A worker that is refused gets an error at once, and can await the call.
/// The main thread, taken for a worker, would wait for an answer that only it can bring, and the app would stand still.
pub(crate) fn counts_as_main<E>(said: Result<bool, E>) -> bool {
    said.unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    /// What `ScionPlugins` holds.
    type Java = Mutex<Option<&'static str>>;

    fn put(java: &Java, what: &'static str) -> Result<(), ()> {
        *java.lock().unwrap() = Some(what);
        Ok(())
    }

    #[test]
    fn a_process_that_becomes_ready_after_its_screen_leaves_the_activity() {
        let (attached, java) = (Attached::nobody(), Java::default());
        attached.screen(|| put(&java, "activity")).unwrap();
        attached.no_screen(|| put(&java, "application")).unwrap();
        assert_eq!(*java.lock().unwrap(), Some("activity"), "every question for a permission would be blocked");
    }

    #[test]
    fn a_screen_that_comes_later_and_the_one_after_it_are_attached() {
        let (attached, java) = (Attached::nobody(), Java::default());
        attached.no_screen(|| put(&java, "application")).unwrap();
        assert_eq!(*java.lock().unwrap(), Some("application"));
        for activity in ["first", "second"] {
            attached.screen(|| put(&java, activity)).unwrap();
            assert_eq!(*java.lock().unwrap(), Some(activity));
        }
    }

    #[test]
    fn a_thread_that_android_says_nothing_about_does_not_wait() {
        assert!(counts_as_main(Ok::<_, ()>(true)));
        assert!(!counts_as_main(Ok::<_, ()>(false)), "a handler on a worker may wait");
        assert!(counts_as_main(Err("no looper")), "the main thread would wait for itself");
    }

    #[test]
    fn what_failed_is_tried_again() {
        let (attached, java) = (Attached::nobody(), Java::default());
        assert_eq!(attached.no_screen(|| Err("no such class")), Err("no such class"));
        attached.no_screen(|| put(&java, "application")).unwrap();
        assert_eq!(*java.lock().unwrap(), Some("application"));
    }

    /// A push wakes the process, and the user opens the app in the same moment.
    #[test]
    fn a_screen_that_comes_while_the_process_attaches_is_the_last() {
        let (attached, java) = (Attached::nobody(), Java::default());
        let (is_in, inside) = mpsc::channel();
        let (go, goes) = mpsc::channel::<()>();
        let (to, held) = (&attached, &java);
        std::thread::scope(|threads| {
            threads.spawn(move || {
                to.no_screen(|| {
                    is_in.send(()).unwrap();
                    // Time for the screen to get in between, if it could.
                    let _ = goes.recv_timeout(Duration::from_millis(200));
                    put(held, "application")
                })
            });
            inside.recv().unwrap();
            attached.screen(|| put(&java, "activity")).unwrap();
            drop(go);
        });
        assert_eq!(*java.lock().unwrap(), Some("activity"));
    }
}
