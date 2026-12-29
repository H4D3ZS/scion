//! `scion_core::background` over `BGTaskScheduler`. The system starts the app without a scene for
//! these, so everything here happens in `application:willFinishLaunchingWithOptions:` and touches no
//! runtime. The framework is linked by this module alone, in builds with the `background` feature.

use std::sync::Mutex;

use block2::RcBlock;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, msg_send};
use objc2_foundation::{NSDate, NSError, NSString};
use scion_core::background::{self, TaskKind};

#[link(name = "BackgroundTasks", kind = "framework")]
unsafe extern "C" {}

/// A `BGTask`. The scheduler runs the launch handler on a queue of its own and takes the answer from
/// any thread.
struct Task(Retained<AnyObject>);
// SAFETY: `setTaskCompletedWithSuccess:` may be sent from any thread, and it is all that is sent to
// the task once it has left the launch handler.
unsafe impl Send for Task {}

/// Registers what the app declared with `background::handle`. Nothing happens on a second call: iOS
/// ends an app that registers an identifier twice.
pub(crate) fn install() {
    background::install_scheduler(submit);
    for (identifier, _) in background::seal() {
        let name = NSString::from_str(&identifier);
        let handler = {
            let identifier = identifier.clone();
            RcBlock::new(move |task: *mut AnyObject| {
                // SAFETY: the scheduler passes a live `BGTask`.
                if let Some(task) = unsafe { Retained::retain(task) } {
                    run(&identifier, task);
                }
            })
        };
        // SAFETY: the documented signature; a null queue means one of the scheduler's own, and the
        // block is copied.
        let registered: bool = unsafe {
            let scheduler: Retained<AnyObject> = msg_send![class!(BGTaskScheduler), sharedScheduler];
            msg_send![
                &*scheduler,
                registerForTaskWithIdentifier: &*name,
                usingQueue: std::ptr::null_mut::<AnyObject>(),
                launchHandler: &*handler,
            ]
        };
        if !registered {
            crate::app::log_unsupported_once(&format!(
                "background task `{identifier}`: it is not in BGTaskSchedulerPermittedIdentifiers of the Info.plist"
            ));
        }
    }
}

fn run(identifier: &str, task: Retained<AnyObject>) {
    let done = Mutex::new(Task(task.clone()));
    background::run(
        identifier,
        |expiry| {
            let expired = RcBlock::new(move || expiry.expire());
            // SAFETY: `expirationHandler` is a copied `void (^)(void)` property of `BGTask`. The
            // block reaches the task only through `done`, which is gone once it was called.
            unsafe {
                let _: () = msg_send![&*task, setExpirationHandler: &*expired];
            }
        },
        move |success| {
            let task = done.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
            // SAFETY: sent once, which `background::run` guarantees.
            unsafe {
                let _: () = msg_send![&*task.0, setTaskCompletedWithSuccess: success];
            }
        },
    );
}

/// `submitTaskRequest:error:` is deprecated from iOS 27 in favour of one with a completion handler.
/// It is used all the same: it is the one that every supported version has, and it answers at once.
fn submit(identifier: &str, kind: TaskKind, after_secs: u32) -> Result<(), String> {
    let class: &AnyClass = match kind {
        TaskKind::Refresh => class!(BGAppRefreshTaskRequest),
        TaskKind::Processing => class!(BGProcessingTaskRequest),
    };
    let name = NSString::from_str(identifier);
    let earliest = NSDate::dateWithTimeIntervalSinceNow(f64::from(after_secs));
    // SAFETY: both classes have these initializers and properties, and the scheduler is thread-safe.
    let submitted: Result<(), Retained<NSError>> = unsafe {
        let request: Allocated<AnyObject> = msg_send![class, alloc];
        let request: Retained<AnyObject> = msg_send![request, initWithIdentifier: &*name];
        let _: () = msg_send![&*request, setEarliestBeginDate: &*earliest];
        let scheduler: Retained<AnyObject> = msg_send![class!(BGTaskScheduler), sharedScheduler];
        msg_send![&*scheduler, submitTaskRequest: &*request, error: _]
    };
    // The numbers are BGTaskSchedulerErrorDomain's.
    submitted.map_err(|error| match error.code() {
        1 => "background refresh is off for this app, or this is the Simulator".to_owned(),
        2 => "too many tasks wait already".to_owned(),
        3 => format!("`{identifier}` is not in the app's Info.plist, or the background mode is missing"),
        _ => error.localizedDescription().to_string(),
    })
}
