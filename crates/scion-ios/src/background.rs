//! `scion_core::background` over `BGTaskScheduler`. The system starts the app without a scene for
//! these, so everything here happens in `application:willFinishLaunchingWithOptions:` and touches no
//! runtime. The framework is linked by this module alone, in builds with the `background` feature.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use block2::RcBlock;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, msg_send};
use objc2_foundation::{NSDate, NSError, NSString};
use scion_core::background::{self, CarryOn, Expiry, Said, TaskKind};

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
    background::install_carrier(carry_on);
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
            let task = done.into_inner().unwrap_or_else(PoisonError::into_inner);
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

/// Starts work that the user asked for. iOS 26 shows it and lets it run; before that, or where iOS 26 refuses, it has
/// the half minute that every app gets when it is left.
fn carry_on(work: CarryOn) -> Result<(), String> {
    let work = Arc::new(Mutex::new(Some(work)));
    if AnyClass::get(c"BGContinuedProcessingTaskRequest").is_some() {
        match continued(&work) {
            Ok(()) => return Ok(()),
            Err(why) => crate::app::log_unsupported_once(&format!("work goes on for half a minute at most: {why}")),
        }
    }
    let Some(work) = work.lock().unwrap_or_else(PoisonError::into_inner).take() else {
        return Err("iOS took the work and refused it".to_owned());
    };
    borrowed_time(work);
    Ok(())
}

/// `BGContinuedProcessingTask`. Each run has a number of its own, because iOS ends an app that registers a name twice.
fn continued(work: &Arc<Mutex<Option<CarryOn>>>) -> Result<(), String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let (name, title, subtitle) = {
        let work = work.lock().unwrap_or_else(PoisonError::into_inner);
        let work = work.as_ref().ok_or("the work is gone")?;
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("{}.{}-{number}", work.identifier, std::process::id());
        (NSString::from_str(&name), NSString::from_str(&work.title), NSString::from_str(&work.subtitle))
    };
    let handler = {
        let work = Arc::clone(work);
        RcBlock::new(move |task: *mut AnyObject| {
            // SAFETY: the scheduler passes a live `BGContinuedProcessingTask`.
            let Some(task) = (unsafe { Retained::retain(task) }) else { return };
            if let Some(work) = work.lock().unwrap_or_else(PoisonError::into_inner).take() {
                run_continued(work, task);
            }
        })
    };
    // SAFETY: the documented signatures of iOS 26, whose class is there; the block is copied.
    let submitted: Result<(), Retained<NSError>> = unsafe {
        let scheduler: Retained<AnyObject> = msg_send![class!(BGTaskScheduler), sharedScheduler];
        let registered: bool = msg_send![
            &*scheduler,
            registerForTaskWithIdentifier: &*name,
            usingQueue: std::ptr::null_mut::<AnyObject>(),
            launchHandler: &*handler,
        ];
        if !registered {
            return Err(format!("`{name}` fits no entry of BGTaskSchedulerPermittedIdentifiers"));
        }
        let class = AnyClass::get(c"BGContinuedProcessingTaskRequest").ok_or("needs iOS 26")?;
        let request: Allocated<AnyObject> = msg_send![class, alloc];
        let request: Retained<AnyObject> =
            msg_send![request, initWithIdentifier: &*name, title: &*title, subtitle: &*subtitle];
        // 0 is to fail when it cannot start at once: the user waits for it.
        let _: () = msg_send![&*request, setStrategy: 0_isize];
        msg_send![&*scheduler, submitTaskRequest: &*request, error: _]
    };
    submitted.map_err(|error| error.localizedDescription().to_string())
}

fn run_continued(work: CarryOn, task: Retained<AnyObject>) {
    let (shown, done) = (Mutex::new(Task(task.clone())), Mutex::new(Task(task.clone())));
    let report = move |said: Said<'_>| {
        let task = shown.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: `progress` is an `NSProgress`, whose counts may be set on any thread, and `updateTitle:subtitle:` is
        // the task's own.
        unsafe {
            match said {
                Said::Progress { done, total } => {
                    let progress: Retained<AnyObject> = msg_send![&*task.0, progress];
                    let _: () = msg_send![&*progress, setTotalUnitCount: i64::try_from(total).unwrap_or(i64::MAX)];
                    let _: () = msg_send![&*progress, setCompletedUnitCount: i64::try_from(done).unwrap_or(i64::MAX)];
                }
                Said::Words { title, subtitle } => {
                    let (title, subtitle) = (NSString::from_str(title), NSString::from_str(subtitle));
                    let _: () = msg_send![&*task.0, updateTitle: &*title, subtitle: &*subtitle];
                }
            }
        }
    };
    work.run(
        report,
        |expiry| {
            let expired = RcBlock::new(move || expiry.expire());
            // SAFETY: as in `run` above.
            unsafe {
                let _: () = msg_send![&*task, setExpirationHandler: &*expired];
            }
        },
        move |success| {
            let task = done.into_inner().unwrap_or_else(PoisonError::into_inner);
            // SAFETY: sent once, which `CarryOn::run` guarantees.
            unsafe {
                let _: () = msg_send![&*task.0, setTaskCompletedWithSuccess: success];
            }
        },
    );
}

/// `beginBackgroundTaskWithName:expirationHandler:`, whose name says more than it does: it keeps an app that was left
/// awake for about 30 seconds.
fn borrowed_time(work: CarryOn) {
    use objc2_ui_kit::{UIApplication, UIBackgroundTaskIdentifier};

    let expiry: Arc<Mutex<Option<Expiry>>> = Arc::default();
    let taken: Arc<Mutex<Option<UIBackgroundTaskIdentifier>>> = Arc::default();
    let give_back = {
        let taken = Arc::clone(&taken);
        move || {
            let taken = Arc::clone(&taken);
            dispatch2::DispatchQueue::main().exec_async(move || {
                let taken = taken.lock().unwrap_or_else(PoisonError::into_inner).take();
                if let (Some(id), Some(mtm)) = (taken, objc2::MainThreadMarker::new()) {
                    UIApplication::sharedApplication(mtm).endBackgroundTask(id);
                }
            });
        }
    };
    let (name, stop, hold) = (work.identifier.clone(), Arc::clone(&expiry), Arc::clone(&taken));
    dispatch2::DispatchQueue::main().exec_async(move || {
        let Some(mtm) = objc2::MainThreadMarker::new() else { return };
        let up = RcBlock::new(move || {
            if let Some(expiry) = stop.lock().unwrap_or_else(PoisonError::into_inner).take() {
                expiry.expire();
            }
        });
        let id = UIApplication::sharedApplication(mtm)
            .beginBackgroundTaskWithName_expirationHandler(Some(&NSString::from_str(&name)), Some(&up));
        *hold.lock().unwrap_or_else(PoisonError::into_inner) = Some(id);
    });
    std::thread::spawn(move || {
        // On the main queue after the request for it, also when the work is over at once.
        let keep = Arc::clone(&expiry);
        work.run(|_| {}, move |given| *keep.lock().unwrap_or_else(PoisonError::into_inner) = Some(given), move |_| give_back());
    });
}
